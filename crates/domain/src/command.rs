use super::*;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Action {
    OpenProject {
        node: String,
        directory: String,
        name: String,
    },
    Create {
        project: String,
        node: String,
        title: String,
        bot: Option<String>,
    },
    Send {
        session: String,
        text: String,
        generation: u64,
        turn: Option<String>,
    },
    Stop {
        session: String,
        turn: String,
    },
    Decide {
        session: String,
        approval: String,
        fingerprint: String,
        allow: bool,
    },
    Read {
        session: String,
        seq: u64,
    },
    Draft {
        session: String,
        target: Target,
        base: u64,
        body: String,
    },
    Associate {
        session: String,
        bot: Option<String>,
    },
    Main {
        bot: String,
        session: Option<String>,
    },
    SetExecution {
        bot: String,
        version: u64,
        execution: Execution,
    },
    ConfigureBot {
        bot: String,
        version: u64,
        background: String,
        name: String,
    },
    Remember {
        bot: String,
        version: u64,
        decision: String,
    },
    Primary {
        bot: Option<String>,
    },
    NewBot {
        project: String,
        name: String,
        background: String,
    },
    Archive {
        session: String,
        archived: bool,
    },
    Delete {
        session: String,
    },
    Retention {
        days: u64,
        version: u64,
    },
    Propose {
        session: String,
        goal: String,
    },
    Delegate {
        request: Delegation,
        reviewed: String,
    },
    Plan {
        parent: String,
        version: String,
        steps: Vec<Step>,
    },
    Retry {
        job: String,
        target: String,
    },
    ConfigureNode {
        node: String,
        resources: Resources,
        preferred: bool,
    },
    Register {
        permit: Permit,
    },
    DisableVerifier {
        node: String,
    },
    Grant {
        grant: Grant,
    },
    Revoke {
        device: String,
    },
}
impl View {
    pub fn can_remove(&self, session: &str) -> bool {
        let Some(s) = self.sessions.get(session) else {
            return false;
        };
        if s.state.busy() || s.approval.is_some() || s.turn.is_some() {
            return false;
        }
        let own: Set<_> = self
            .jobs
            .values()
            .filter(|j| j.session == session)
            .map(|j| &j.id)
            .collect();
        !self.jobs.values().any(|job| {
            (job.state.busy() || job.state == State::Blocked)
                && (job.session == session
                    || job.parent.as_deref() == Some(session)
                    || job.dependencies.iter().any(|dep| own.contains(dep)))
        })
    }
    fn erase(&mut self, session: &str) {
        self.sessions.remove(session);
        self.removed.insert(session.into());
        self.jobs.retain(|_, j| j.session != session);
        let kept: Set<_> = self.jobs.keys().cloned().collect();
        for job in self.jobs.values_mut() {
            job.dependencies.retain(|id| kept.contains(id));
            if job.parent.as_deref() == Some(session) {
                job.parent = None;
            }
        }
        for bot in self.bots.values_mut() {
            if bot.main.as_deref() == Some(session) {
                bot.main = None;
            }
        }
    }
    pub fn expire_history(&mut self, at: u64) -> usize {
        if self.retention_days == 0 {
            return 0;
        }
        let limit = at.saturating_sub(self.retention_days.saturating_mul(86400));
        let removed: Vec<_> = self
            .sessions
            .values()
            .filter(|s| {
                s.archived && s.updated <= limit && s.drafts.is_empty() && self.can_remove(&s.id)
            })
            .map(|s| s.id.clone())
            .collect();
        for id in &removed {
            self.erase(id);
        }
        if !removed.is_empty() {
            self.revision += 1;
        }
        removed.len()
    }
}
impl Action {
    pub fn subject(&self) -> Option<&str> {
        match self {
            Self::Send { session, .. }
            | Self::Stop { session, .. }
            | Self::Decide { session, .. }
            | Self::Read { session, .. }
            | Self::Draft { session, .. }
            | Self::Associate { session, .. }
            | Self::Archive { session, .. }
            | Self::Delete { session }
            | Self::Propose { session, .. } => Some(session),
            Self::Plan { parent, .. } => Some(parent),
            Self::Delegate { request, .. } => Some(&request.parent),
            Self::Main { session, .. } => session.as_deref(),
            _ => None,
        }
    }
}
impl Action {
    pub fn allowed_by(&self, grant: &Grant) -> bool {
        if grant.role == Role::Viewer {
            return matches!(self, Self::Read { .. });
        }
        match self {
            Self::OpenProject { .. } | Self::ConfigureNode { .. } | Self::SetExecution { .. } => {
                grant.admin()
            }
            Self::Create { project, node, .. } => {
                grant.may_project(project) && grant.may_node(node) && grant.permits("codex")
            }
            Self::Send { .. }
            | Self::Delegate { .. }
            | Self::Propose { .. }
            | Self::Decide { .. }
            | Self::Stop { .. } => grant.permits("codex"),
            _ => true,
        }
    }
    pub fn sensitive(&self) -> bool {
        !matches!(
            self,
            Self::Read { .. }
                | Self::Draft { .. }
                | Self::Create { .. }
                | Self::Send { turn: None, .. }
        )
    }
    pub fn may_queue(&self) -> bool {
        !self.sensitive()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub space: String,
    pub epoch: u64,
    pub issued: u64,
    pub expires: u64,
    pub action: Action,
}
impl Command {
    pub fn new(view: &View, action: Action, at: u64) -> Self {
        let ttl = if action.sensitive() { 60 } else { 86400 };
        Self {
            id: id(),
            space: view.id.clone(),
            epoch: view.epoch,
            issued: at,
            expires: at + ttl,
            action,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub command: String,
    pub object: String,
    pub version: u64,
    pub when: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Effect {
    Steer {
        session: String,
        turn: String,
        text: String,
    },
    Stop {
        session: String,
        turn: String,
    },
    Respond {
        session: String,
        approval: String,
        allow: bool,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Record {
    actor: String,
    digest: String,
    receipt: Receipt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    controlled_job: Option<String>,
    expires: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ledger {
    pub view: View,
    history: Map<String, Record>,
    #[serde(default)]
    refusals: Map<String, u64>,
    pub pending: Map<String, Effect>,
}
impl Ledger {
    pub fn new(view: View) -> Self {
        Self {
            view,
            history: Map::new(),
            refusals: Map::new(),
            pending: Map::new(),
        }
    }
    fn refusal_id(actor: &str, cmd: &str) -> String {
        checksum(format!("{actor}/{cmd}").as_bytes())
    }
    pub fn refused(&self, actor: &str, cmd: &str) -> bool {
        self.refusals.contains_key(&Self::refusal_id(actor, cmd))
    }
    pub fn refuse(&mut self, actor: &str, cmd: &str, at: u64) {
        self.refusals.retain(|_, expires| *expires > at);
        if cmd.len() == 22 && !self.history.contains_key(cmd) {
            self.refusals
                .entry(Self::refusal_id(actor, cmd))
                .or_insert(at + 8 * 86400);
        }
    }
    pub fn receipt(&self, actor: &str, cmd: &str, at: u64) -> Result<Option<Receipt>> {
        self.view.grant(actor, at)?;
        Ok(self
            .history
            .get(cmd)
            .filter(|r| r.actor == actor)
            .map(|r| r.receipt.clone()))
    }
    pub fn check_control(&self, command: &str, job: &Job, at: u64) -> Result<()> {
        let entry = self.history.get(command).context("unknown control")?;
        let access = self.view.grant(&entry.actor, at)?;
        ensure!(
            entry.controlled_job.as_ref() == Some(&job.id)
                && entry.receipt.object == job.session
                && entry.expires > at
                && access.role != Role::Viewer
                && access.permits("codex")
                && access.permits_all(&job.required)
                && self
                    .view
                    .sessions
                    .get(&job.session)
                    .is_some_and(|s| access.allows(s)),
            "control authorization expired"
        );
        self.view.check_job(job, at)
    }
    pub fn apply(&mut self, actor: &str, cmd: &Command, at: u64, live: bool) -> Result<Receipt> {
        ensure!(
            cmd.space == self.view.id && cmd.id.len() == 22,
            "wrong space or request"
        );
        let grant = self.view.grant(actor, at)?.clone();
        ensure!(!self.refused(actor, &cmd.id), "request previously rejected");
        let digest = checksum(&serde_json::to_vec(cmd)?);
        if let Some(prior) = self.history.get(&cmd.id) {
            ensure!(
                prior.actor == actor && prior.digest == digest,
                "request collision"
            );
            return Ok(prior.receipt.clone());
        }
        ensure!(
            cmd.epoch == self.view.epoch
                && cmd.issued <= at + 30
                && at < cmd.expires
                && cmd.issued < cmd.expires
                && cmd.expires - cmd.issued <= if cmd.action.sensitive() { 60 } else { 86400 },
            "authorization changed or request expired"
        );
        ensure!(live || cmd.action.may_queue(), "live confirmation required");
        ensure!(cmd.action.allowed_by(&grant), "outside grant");
        let mut next = self.view.clone();
        let (object, effect) = next.execute(&grant, &cmd.action, at)?;
        next.revision += 1;
        let receipt = Receipt {
            command: cmd.id.clone(),
            object,
            version: next.revision,
            when: at,
        };
        self.view = next;
        let controlled_job = effect.and_then(|effect| {
            self.pending.insert(cmd.id.clone(), effect);
            self.view.sessions.get(&receipt.object)?.current_job.clone()
        });
        self.history
            .retain(|_, r| r.expires.saturating_add(604800) > at);
        self.history.insert(
            cmd.id.clone(),
            Record {
                actor: actor.into(),
                digest,
                receipt: receipt.clone(),
                controlled_job,
                expires: cmd.expires,
            },
        );
        Ok(receipt)
    }
}
impl View {
    fn valid_capabilities(&self, grant: &Grant) -> bool {
        grant
            .capabilities
            .as_ref()
            .is_none_or(|caps| !grant.admin() && caps.is_subset(&self.grantable(&grant.nodes)))
    }
    fn editable(&mut self, grant: &Grant, sid: &str) -> Result<&mut Session> {
        ensure!(self.can_access(grant, sid), "session unavailable");
        self.sessions.get_mut(sid).context("session unavailable")
    }
    fn execute(&mut self, g: &Grant, action: &Action, at: u64) -> Result<(String, Option<Effect>)> {
        let actor = &g.device;
        let epoch = self.epoch;
        let mut effect = None;
        let result = match action {
            Action::OpenProject {
                node,
                directory,
                name,
            } => {
                valid_text(name, 160)?;
                valid_text(directory, 8192)?;
                let target = self.nodes.get(node).context("unknown node")?;
                ensure!(
                    g.admin()
                        && target.current(at)
                        && target.usable().contains("project:open")
                        && !self.verifiers.contains_key(node),
                    "project access unavailable"
                );
                self.open_project(node, name, directory, at)?
            }
            Action::Create {
                project,
                node,
                title,
                bot,
            } => {
                valid_text(title, 240)?;
                ensure!(
                    g.may_project(project)
                        && g.may_node(node)
                        && self.projects.contains_key(project)
                        && self.nodes.contains_key(node)
                        && !self.verifiers.contains_key(node),
                    "project or node outside grant"
                );
                if let Some(b) = bot {
                    ensure!(
                        self.bots.get(b).is_some_and(|x| &x.project == project),
                        "invalid bot"
                    );
                }
                self.execution(bot.as_deref(), g, Some(node))?;
                let mut s = Session::new(project, node, title, at);
                s.bot = bot.clone();
                let id = s.id.clone();
                self.sessions.insert(id.clone(), s);
                id
            }
            Action::Send {
                session,
                text,
                generation,
                turn,
            } => {
                valid_text(text, 65536)?;
                ensure!(
                    !self
                        .sessions
                        .get(session)
                        .and_then(|s| s.current_job.as_ref())
                        .and_then(|k| self.jobs.get(k))
                        .is_some_and(|j| j.proposal.is_some() && j.state.busy()),
                    "previous plan still active"
                );
                if let Some(s) = self.sessions.get(session) {
                    ensure!(
                        !self.verifiers.contains_key(&s.node),
                        "read-only verification endpoint"
                    );
                }
                let original = self.sessions.get(session).context("missing session")?;
                let execution = self.execution(original.bot.as_deref(), g, Some(&original.node))?;
                let s = self.editable(g, session)?;
                ensure!(
                    !s.archived && s.generation == *generation && s.turn == *turn,
                    "turn changed; keep draft"
                );
                s.drafts.retain(|d| &d.device != actor || &d.body != text);
                if let Some(t) = turn {
                    ensure!(
                        matches!(s.state, State::Running | State::Input),
                        "active turn unavailable"
                    );
                    effect = Some(Effect::Steer {
                        session: session.clone(),
                        turn: t.clone(),
                        text: text.clone(),
                    });
                    session.clone()
                } else {
                    ensure!(!s.state.busy(), "execution already pending");
                    let mut job = Job::direct(s, actor, epoch, text.clone(), at);
                    job.required = execution.needs();
                    s.add(Author::User, text.clone(), actor, at);
                    s.current_job = Some(job.id.clone());
                    s.generation += 1;
                    let node = s.node.clone();
                    if let Some(reason) = self
                        .nodes
                        .get(&node)
                        .context("missing node")?
                        .unavailable(&job.required, at)
                    {
                        job.state = State::Blocked;
                        job.reason = reason.into();
                    }
                    self.sessions.get_mut(session).unwrap().state = job.state;
                    let id = job.id.clone();
                    self.jobs.insert(id.clone(), job);
                    id
                }
            }
            Action::Stop { session, turn } => {
                let s = self.editable(g, session)?;
                ensure!(
                    s.turn.as_ref() == Some(turn)
                        && matches!(s.state, State::Input | State::Running | State::Approval),
                    "inactive turn"
                );
                s.approval = None;
                s.state = State::Unconfirmed;
                s.add(Author::System, "Stop requested".into(), actor, at);
                if let Some(key) = s.current_job.clone().filter(|key| {
                    self.jobs
                        .get(key)
                        .is_some_and(|j| j.proposal.is_some() && j.state == State::Approval)
                }) {
                    self.transition(&key, State::Stopped, "未调度 · Plan cancelled", None, at)?;
                    return Ok((session.clone(), None));
                }
                effect = Some(Effect::Stop {
                    session: session.clone(),
                    turn: turn.clone(),
                });
                session.clone()
            }
            Action::Decide {
                session,
                approval,
                fingerprint,
                allow,
            } => {
                let s = self.editable(g, session)?;
                let a = s.approval.as_ref().context("already handled")?;
                ensure!(
                    s.state == State::Approval
                        && &a.id == approval
                        && a.epoch == epoch
                        && a.expires > at
                        && a.fingerprint() == *fingerprint
                        && s.turn.as_ref() == Some(&a.turn),
                    "approval mismatch"
                );
                let verdict = if *allow { "Approved once" } else { "Denied" };
                s.add(
                    Author::System,
                    format!("{verdict} · {}", a.action),
                    actor,
                    at,
                );
                s.approval = None;
                s.state = State::Unconfirmed;
                let planning = s.current_job.clone();
                if let Some(key) =
                    planning.filter(|id| self.jobs.get(id).is_some_and(|j| j.proposal.is_some()))
                {
                    self.decide_plan(&key, g, *allow, at)?;
                    return Ok((session.clone(), None));
                }
                effect = Some(Effect::Respond {
                    session: session.clone(),
                    approval: approval.clone(),
                    allow: *allow,
                });
                session.clone()
            }
            Action::Read { session, seq } => {
                let s = self.editable(g, session)?;
                s.read = s
                    .read
                    .max((*seq).min(s.messages.last().map_or(0, |m| m.seq)));
                session.clone()
            }
            Action::Draft {
                session,
                target,
                base,
                body,
            } => {
                ensure!(body.len() <= 65536, "draft too large");
                let revision = self.revision + 1;
                let s = self.editable(g, session)?;
                ensure!(
                    s.drafts
                        .iter()
                        .find(|d| &d.device == actor)
                        .map_or(0, |d| d.version)
                        == *base,
                    "draft changed"
                );
                ensure!(
                    target.generation <= s.generation
                        && target.turn.as_ref().is_none_or(|v| v.len() <= 128),
                    "invalid draft target"
                );
                s.drafts.retain(|d| &d.device != actor);
                if !body.is_empty() {
                    s.drafts.push(Draft {
                        target: target.clone(),
                        device: actor.clone(),
                        body: body.clone(),
                        version: revision,
                        time: at,
                    });
                }
                session.clone()
            }
            Action::Associate { session, bot } => {
                let target = self.editable(g, session)?;
                ensure!(!target.state.busy(), "session in use");
                let project = target.project.clone();
                let node = target.node.clone();
                self.execution(bot.as_deref(), g, Some(&node))?;
                if let Some(b) = bot {
                    ensure!(
                        self.bots.get(b).is_some_and(|x| x.project == project),
                        "wrong project"
                    );
                }
                for b in self.bots.values_mut() {
                    if b.main.as_ref() == Some(session) && bot.as_ref() != Some(&b.id) {
                        b.main = None;
                    }
                }
                let s = self.editable(g, session)?;
                s.bot = bot.clone();
                s.manually_assigned = true;
                session.clone()
            }
            Action::Main { bot, session } => {
                if let Some(s) = session {
                    ensure!(
                        self.editable(g, s)?.bot.as_ref() == Some(bot),
                        "not associated"
                    );
                }
                let b = self
                    .bots
                    .get_mut(bot)
                    .filter(|b| g.may_project(&b.project) && b.execution.visible(g))
                    .context("bot unavailable")?;
                b.main = session.clone();
                b.version += 1;
                bot.clone()
            }
            Action::NewBot {
                project,
                name,
                background,
            } => {
                valid_text(name, 160)?;
                ensure!(g.admin() && background.len() <= 8192, "admin required");
                let id = self.bot(name, project)?;
                self.bots.get_mut(&id).unwrap().background = background.clone();
                id
            }
            Action::SetExecution {
                bot,
                version,
                execution,
            } => {
                ensure!(g.admin(), "owner required");
                self.set_execution(bot, *version, execution)?
            }
            Action::ConfigureBot {
                bot,
                version,
                background,
                name,
            } => {
                ensure!(g.admin() && background.len() <= 8192, "owner required");
                valid_text(name, 160)?;
                let entry = self.bots.get_mut(bot).context("unknown bot")?;
                ensure!(entry.version == *version, "configuration changed");
                entry.name = name.clone();
                entry.background = background.clone();
                entry.version += 1;
                bot.clone()
            }
            Action::Remember {
                bot,
                version,
                decision,
            } => {
                valid_text(decision, 4096)?;
                let b = self
                    .bots
                    .get_mut(bot)
                    .filter(|b| g.may_project(&b.project) && b.execution.visible(g))
                    .context("unknown bot")?;
                ensure!(b.version == *version, "check current version");
                b.decisions.push(decision.clone());
                b.version += 1;
                bot.clone()
            }
            Action::Primary { bot } => {
                ensure!(
                    g.admin() && bot.as_ref().is_none_or(|id| self.bots.contains_key(id)),
                    "not authorized"
                );
                self.primary_bot = bot.clone();
                self.id.clone()
            }
            Action::Archive { session, archived } => {
                let s = self.editable(g, session)?;
                s.archived = *archived;
                s.updated = at;
                session.clone()
            }
            Action::Delete { session } => {
                ensure!(
                    g.admin() && self.can_remove(session),
                    "cannot remove session"
                );
                self.erase(session);
                session.clone()
            }
            Action::Retention { days, version } => {
                ensure!(
                    g.admin() && self.retention_version == *version && *days <= 36500,
                    "check current version"
                );
                self.retention_days = *days;
                self.retention_version += 1;
                self.id.clone()
            }
            Action::Propose { session, goal } => self.request_plan(g, session, goal, at)?,
            Action::Delegate { request, reviewed } => {
                let preview = request.preview(self, actor, at)?;
                ensure!(&preview.digest == reviewed, "review changed");
                self.plan(g, &request.parent, &id(), &preview.steps, at)?
            }
            Action::Plan {
                parent,
                version,
                steps,
            } => self.plan(g, parent, version, steps, at)?,
            Action::Retry { job, target } => {
                let j = self.jobs.get(job).context("unknown job")?;
                ensure!(
                    j.state == State::Blocked && j.target == *target && &j.actor == actor,
                    "not an unstarted check"
                );
                self.check_job(j, at)?;
                ensure!(
                    j.dependencies.iter().all(|k| self
                        .jobs
                        .get(k)
                        .is_some_and(|prior| prior.target == *target
                            && !matches!(prior.state, State::Failed | State::Stopped))),
                    "dependency failed"
                );
                self.transition(job, State::Queued, "", None, at)?;
                job.clone()
            }
            Action::ConfigureNode {
                node,
                resources,
                preferred,
            } => {
                ensure!(g.admin(), "owner required");
                self.configure_node(node, resources, *preferred, at)?
            }
            Action::Register { permit } => {
                ensure!(g.admin(), "owner required");
                self.register(permit.clone(), at)?
            }
            Action::DisableVerifier { node } => {
                ensure!(g.admin(), "owner required");
                self.verifiers
                    .get_mut(node)
                    .context("unknown verifier")?
                    .until = at;
                self.nodes
                    .get_mut(node)
                    .context("unknown verifier")?
                    .available = false;
                self.expire_workers(at);
                node.clone()
            }
            Action::Grant { grant } => {
                ensure!(
                    g.admin()
                        && grant.subset_of(g)
                        && grant.until > at
                        && !self.devices.contains_key(&grant.device)
                        && !self.nodes.contains_key(&grant.device),
                    "denied"
                );
                valid_text(&grant.name, 120)?;
                ensure!(
                    grant.projects.iter().all(|p| self.projects.contains_key(p))
                        && grant.nodes.iter().all(|n| self.nodes.contains_key(n))
                        && self.valid_capabilities(grant),
                    "unknown scope"
                );
                self.devices.insert(grant.device.clone(), grant.clone());
                grant.device.clone()
            }
            Action::Revoke { device } => {
                ensure!(
                    g.admin() && device != actor && self.devices.remove(device).is_some(),
                    "denied"
                );
                self.epoch += 1;
                for s in self.sessions.values_mut() {
                    if s.approval.take().is_some() {
                        s.state = State::Unconfirmed;
                    }
                }
                device.clone()
            }
        };
        Ok((result, effect))
    }
}
