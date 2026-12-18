mod capabilities;
pub use capabilities::*;
mod command;
mod delegation;
pub use delegation::*;
mod jobs;
mod planner;
pub use planner::*;
mod verification;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
pub use command::*;
pub use jobs::*;
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
pub use verification::*;

pub fn id() -> String {
    let mut raw = [0; 16];
    OsRng.fill_bytes(&mut raw);
    URL_SAFE_NO_PAD.encode(raw)
}
pub fn checksum(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(blake3::hash(data).as_bytes())
}
pub fn valid_text(s: &str, max: usize) -> Result<()> {
    ensure!(
        !s.trim().is_empty()
            && s.len() <= max
            && !s
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r')),
        "invalid text"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Idle,
    Queued,
    Running,
    Input,
    Approval,
    Complete,
    Failed,
    Blocked,
    Unconfirmed,
    Stopped,
}
impl State {
    pub fn busy(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Running | Self::Input | Self::Approval | Self::Unconfirmed
        )
    }
    pub fn waiting(self) -> bool {
        matches!(self, Self::Input | Self::Approval)
    }
    pub fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Self::Idle => ("空闲", "Idle"),
            Self::Queued => ("已签收", "Accepted"),
            Self::Running => ("执行中", "Running"),
            Self::Input => ("等待输入", "Needs input"),
            Self::Approval => ("等待授权", "Needs approval"),
            Self::Complete => ("已完成", "Done"),
            Self::Failed => ("执行失败", "Failed"),
            Self::Blocked => ("尚未执行", "Blocked"),
            Self::Unconfirmed => ("结果待确认", "Unconfirmed"),
            Self::Stopped => ("已停止", "Stopped"),
        };
        if zh { cn } else { en }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Owner,
    Operator,
    Viewer,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Grant {
    pub device: String,
    pub name: String,
    pub role: Role,
    pub projects: Set<String>,
    pub nodes: Set<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Set<String>>,
    pub until: u64,
}
impl Grant {
    pub fn owner(device: String, name: String) -> Self {
        Self {
            device,
            name,
            role: Role::Owner,
            projects: Set::new(),
            nodes: Set::new(),
            capabilities: None,
            until: u64::MAX,
        }
    }
    pub fn admin(&self) -> bool {
        self.role == Role::Owner
    }
    pub fn may_project(&self, project: &str) -> bool {
        self.admin() || self.projects.contains(project)
    }
    pub fn may_node(&self, node: &str) -> bool {
        self.admin() || self.nodes.contains(node)
    }
    pub fn allows(&self, s: &Session) -> bool {
        self.may_project(&s.project) && self.may_node(&s.node)
    }
    pub fn permits(&self, capability: &str) -> bool {
        self.admin()
            || self
                .capabilities
                .as_ref()
                .is_none_or(|caps| caps.contains(capability))
    }
    pub fn permits_all(&self, required: &Set<String>) -> bool {
        required.iter().all(|cap| self.permits(cap))
    }
    pub fn subset_of(&self, other: &Grant) -> bool {
        self.until <= other.until
            && (other.admin()
                || (!self.admin()
                    && (other.role == Role::Operator || self.role == Role::Viewer)
                    && (other.capabilities.is_none()
                        || self
                            .capabilities
                            .as_ref()
                            .is_some_and(|caps| other.permits_all(caps)))
                    && self.nodes.is_subset(&other.nodes)
                    && self.projects.is_subset(&other.projects)))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub directory: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bot {
    pub id: String,
    pub project: String,
    pub name: String,
    pub background: String,
    pub decisions: Vec<String>,
    #[serde(default, skip_serializing_if = "Execution::empty")]
    pub execution: Execution,
    pub main: Option<String>,
    pub version: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub available: bool,
    pub capabilities: Set<String>,
    pub preferred: bool,
    pub last_seen: u64,
    #[serde(default, skip_serializing_if = "Resources::empty")]
    pub resources: Resources,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_issue: Option<AgentIssue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Author {
    User,
    Agent,
    System,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub seq: u64,
    pub time: u64,
    pub author: Author,
    pub body: String,
    pub device: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub generation: u64,
    pub turn: Option<String>,
}
impl Target {
    pub fn at(s: &Session) -> Self {
        Self {
            generation: s.generation,
            turn: s.turn.clone(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub target: Target,
    pub version: u64,
    pub device: String,
    pub body: String,
    pub time: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub turn: String,
    pub action: String,
    pub detail: String,
    pub expires: u64,
    pub issued: u64,
    pub epoch: u64,
}
impl Approval {
    pub fn fingerprint(&self) -> String {
        checksum(&serde_json::to_vec(self).expect("serializable approval"))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub project: String,
    pub node: String,
    pub title: String,
    pub bot: Option<String>,
    pub manually_assigned: bool,
    pub thread: Option<String>,
    #[serde(default)]
    pub native: bool,
    pub turn: Option<String>,
    pub state: State,
    pub approval: Option<Approval>,
    pub messages: Vec<Message>,
    pub drafts: Vec<Draft>,
    pub read: u64,
    pub updated: u64,
    pub archived: bool,
    pub current_job: Option<String>,
    pub generation: u64,
}
impl Session {
    pub fn new(project: &str, node: &str, title: &str, at: u64) -> Self {
        Self {
            id: id(),
            project: project.to_string(),
            node: node.to_string(),
            title: title.to_string(),
            bot: None,
            manually_assigned: false,
            thread: None,
            native: false,
            turn: None,
            state: State::Idle,
            approval: None,
            messages: vec![],
            drafts: vec![],
            read: 0,
            updated: at,
            archived: false,
            current_job: None,
            generation: 0,
        }
    }
    pub fn add(&mut self, author: Author, body: String, device: &str, at: u64) {
        let seq = self.messages.last().map(|m| m.seq + 1).unwrap_or(1);
        self.messages.push(Message {
            id: id(),
            seq,
            time: at,
            author,
            body,
            device: device.into(),
        });
        self.updated = at;
    }
    pub fn pending_approval(&self, epoch: u64, at: u64) -> Option<&Approval> {
        self.approval.as_ref().filter(|a| {
            self.state == State::Approval
                && self.turn.as_ref() == Some(&a.turn)
                && a.epoch == epoch
                && a.expires > at
        })
    }
    pub fn unread(&self) -> bool {
        self.messages
            .iter()
            .any(|m| m.seq > self.read && m.author != Author::User)
    }
    pub fn append_stream(&mut self, item: &str, delta: &str, at: u64) {
        if let Some(last) = self
            .messages
            .last_mut()
            .filter(|m| m.id == item && m.author == Author::Agent)
        {
            last.body.push_str(delta);
        } else {
            self.add(Author::Agent, delta.into(), "codex", at);
            self.messages.last_mut().unwrap().id = item.into();
        }
        self.updated = at;
    }
    pub fn decide(
        &mut self,
        turn: &str,
        detail: String,
        action: String,
        epoch: u64,
        at: u64,
    ) -> Result<String> {
        ensure!(
            self.turn.as_deref() == Some(turn) && self.approval.is_none(),
            "no matching active turn"
        );
        let key = id();
        self.approval = Some(Approval {
            id: key.clone(),
            turn: turn.to_owned(),
            action,
            detail,
            expires: at + 600,
            issued: at,
            epoch,
        });
        self.state = State::Approval;
        self.updated = at;
        Ok(key)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub epoch: u64,
    pub primary_bot: Option<String>,
    #[serde(default)]
    pub retention_days: u64,
    #[serde(default)]
    pub retention_version: u64,
    #[serde(default)]
    pub protected: bool,
    #[serde(default)]
    pub protected_at: u64,
    pub projects: Map<String, Project>,
    pub nodes: Map<String, Node>,
    #[serde(default)]
    pub verifiers: Map<String, Permit>,
    pub bots: Map<String, Bot>,
    pub sessions: Map<String, Session>,
    pub devices: Map<String, Grant>,
    pub jobs: Map<String, Job>,
    pub removed: Set<String>,
}
impl View {
    pub fn empty(name: &str) -> Self {
        Self {
            id: id(),
            name: name.into(),
            revision: 0,
            epoch: 1,
            primary_bot: None,
            retention_days: 0,
            retention_version: 0,
            protected: false,
            protected_at: 0,
            projects: Map::new(),
            nodes: Map::new(),
            verifiers: Map::new(),
            bots: Map::new(),
            sessions: Map::new(),
            devices: Map::new(),
            jobs: Map::new(),
            removed: Set::new(),
        }
    }
    pub fn project(&mut self, name: &str, directory: &str) -> String {
        let id = id();
        self.projects.insert(
            id.clone(),
            Project {
                id: id.clone(),
                name: name.into(),
                directory: directory.into(),
            },
        );
        id
    }
    pub fn open_project(
        &mut self,
        node: &str,
        name: &str,
        directory: &str,
        at: u64,
    ) -> Result<String> {
        ensure!(self.nodes.contains_key(node), "unknown node");
        let project = self.project(name, directory);
        let bot = self.bot(name, &project)?;
        let mut session = Session::new(&project, node, name, at);
        session.bot = Some(bot.clone());
        self.bots.get_mut(&bot).unwrap().main = Some(session.id.clone());
        let id = session.id.clone();
        self.sessions.insert(id.clone(), session);
        Ok(id)
    }
    pub fn bot(&mut self, name: &str, project: &str) -> Result<String> {
        ensure!(self.projects.contains_key(project), "unknown project");
        let id = id();
        self.bots.insert(
            id.clone(),
            Bot {
                id: id.clone(),
                name: name.into(),
                project: project.into(),
                background: String::new(),
                decisions: vec![],
                execution: Execution::default(),
                main: None,
                version: 1,
            },
        );
        Ok(id)
    }
    pub fn grantable(&self, nodes: &Set<String>) -> Set<String> {
        let mut caps = Set::new();
        for node in self.nodes.values().filter(|n| nodes.contains(&n.id)) {
            caps.extend(node.usable());
            if !self.verifiers.contains_key(&node.id) && node.configured("codex") {
                caps.insert("codex".into());
            }
        }
        caps
    }
    pub(crate) fn can_access(&self, grant: &Grant, sid: &str) -> bool {
        self.sessions.get(sid).is_some_and(|s| {
            grant.allows(s)
                && s.bot
                    .as_ref()
                    .is_none_or(|b| self.bots.get(b).is_some_and(|b| b.execution.visible(grant)))
        }) && (grant.admin()
            || self
                .jobs
                .values()
                .filter(|j| j.session == sid)
                .all(|j| grant.permits_all(&j.required)))
    }
    pub fn for_device(&self, device: &str, now: u64) -> Result<Self> {
        let grant = self.grant(device, now)?;
        let mut out = self.clone();
        out.devices.retain(|k, _| grant.admin() || k == device);
        out.nodes.retain(|k, _| grant.may_node(k));
        out.projects.retain(|k, _| grant.may_project(k));
        out.sessions.retain(|_, s| grant.allows(s));
        out.verifiers.retain(|id, permit| {
            permit.projects.retain(|k| grant.may_project(k));
            permit
                .checks
                .retain(|check| grant.permits(check.capability()));
            grant.may_node(id) && !permit.projects.is_empty() && !permit.checks.is_empty()
        });
        out.nodes.retain(|id, node| {
            node.capabilities.retain(|c| grant.permits(c));
            if !grant.admin() {
                node.capabilities
                    .retain(|c| !node.resources.disabled.contains(c));
                node.resources = Resources::default();
                if !grant.permits("codex") {
                    node.agent_issue = None;
                }
            }
            !self.verifiers.contains_key(id) || out.verifiers.contains_key(id)
        });
        let restricted: Set<_> = self
            .jobs
            .values()
            .filter(|j| !grant.permits_all(&j.required))
            .map(|j| &j.session)
            .collect();
        out.sessions.retain(|_, session| {
            out.nodes.contains_key(&session.node)
                && !restricted.contains(&session.id)
                && session
                    .bot
                    .as_ref()
                    .is_none_or(|b| self.bots.get(b).is_some_and(|b| b.execution.visible(grant)))
        });
        if !grant.admin() {
            for project in out.projects.values_mut() {
                project.directory.clear();
            }
        }
        out.jobs.retain(|_, job| {
            out.sessions.contains_key(&job.session) && grant.permits_all(&job.required)
        });
        let jobs: Set<_> = out.jobs.keys().cloned().collect();
        for job in out.jobs.values_mut() {
            job.dependencies.retain(|key| jobs.contains(key));
            job.parent = job
                .parent
                .take()
                .filter(|key| out.sessions.contains_key(key));
        }
        out.bots
            .retain(|_, b| grant.may_project(&b.project) && b.execution.visible(grant));
        for bot in out.bots.values_mut() {
            bot.main = bot.main.take().filter(|id| out.sessions.contains_key(id));
        }
        out.primary_bot = out
            .primary_bot
            .take()
            .filter(|key| out.bots.contains_key(key));
        if !grant.admin() {
            out.removed.clear();
        }
        Ok(out)
    }
    pub fn grant(&self, device: &str, now: u64) -> Result<&Grant> {
        self.devices
            .get(device)
            .filter(|g| g.until > now)
            .context("device authorization unavailable")
    }
    pub fn ordered(&self, inbox: bool) -> Vec<&Session> {
        let mut list: Vec<_> = self
            .sessions
            .values()
            .filter(|s| (!s.archived || s.state.waiting()) && (!inbox || s.state.waiting()))
            .collect();
        list.sort_by_key(|s| (std::cmp::Reverse(s.updated), &s.id));
        list
    }
    pub fn search(&self, query: &str) -> Vec<&Session> {
        let query = query.to_lowercase();
        self.sessions
            .values()
            .filter(|s| {
                s.title.to_lowercase().contains(&query)
                    || s.messages
                        .iter()
                        .any(|m| m.body.to_lowercase().contains(&query))
            })
            .collect()
    }
    pub fn associate(&mut self, session: &str) -> Result<()> {
        let entry = self.sessions.get_mut(session).context("unknown session")?;
        if !entry.manually_assigned {
            let dir = &self
                .projects
                .get(&entry.project)
                .context("unknown project")?
                .directory;
            let variants: Vec<_> = self
                .bots
                .values()
                .filter(|b| {
                    self.projects
                        .get(&b.project)
                        .is_some_and(|p| p.directory == *dir)
                })
                .collect();
            entry.bot = if variants.len() == 1 && variants[0].project == entry.project {
                Some(variants[0].id.clone())
            } else {
                None
            };
        }
        Ok(())
    }
    pub fn trim_cache(&mut self, cutoff: u64) {
        if cutoff > 0 {
            for s in self.sessions.values_mut() {
                s.messages.retain(|m| m.time >= cutoff);
            }
            for job in self
                .jobs
                .values_mut()
                .filter(|j| j.created < cutoff && !j.state.busy() && j.state != State::Blocked)
            {
                job.prompt.clear();
                job.artifact = None;
                job.summary = None;
                job.proposal = None;
            }
        }
    }
}
