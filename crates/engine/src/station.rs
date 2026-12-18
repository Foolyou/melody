mod folders;
use crate::{
    domain::*,
    link::{Candidate, Link, Reply, Request, WorkerRequest, rpc_service},
    security::{Device, Key},
    store::Store,
    transport::{
        Channel, Endpoint, Frame, Identity, Mailbox, Mode, Op, Service, StreamService, b64, now,
        random,
    },
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
pub struct Setup {
    pub root: PathBuf,
    pub instance: String,
    pub label: String,
    pub projects: Vec<(String, PathBuf)>,
    pub relay: Option<Endpoint>,
    pub lan: Option<String>,
    pub synthetic: bool,
}
impl Setup {
    pub fn pipe(&self) -> String {
        format!(
            "manager-{}-{}",
            self.instance,
            &checksum(self.root.to_string_lossy().as_bytes())[..12]
        )
    }
}
#[derive(Serialize, Deserialize)]
struct Profile {
    identity: Identity,
    seed: [u8; 32],
    setup: Setup,
    node: String,
    mailbox: String,
    #[serde(default)]
    founder: String,
    #[serde(default)]
    allow_folders: bool,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Event {
    revision: u64,
    device: String,
    object: String,
    hash: String,
    at: u64,
}
struct Ticket {
    expires: u64,
    requested: Option<Candidate>,
    issuer: String,
    epoch: u64,
}
pub struct Station {
    #[cfg(windows)]
    pub(crate) monitor: Option<crate::monitor::Lease>,
    pub ledger: Ledger,
    profile: Profile,
    pub(crate) store: Store,
    pub(crate) authority: Option<crate::recovery::Authority>,
    pub(crate) backup_gate: Arc<tokio::sync::Mutex<()>>,
    pub id: Arc<Device>,
    invites: Map<String, Ticket>,
    approvals: Map<String, (String, u64)>,
    pub online: bool,
    publisher: crate::replica::Publisher,
}
pub type Shared = Arc<Mutex<Station>>;
impl Station {
    pub fn create(store: Store, setup: Setup, owner: &str) -> Result<Self> {
        Self::initialize(store, setup, owner, false)
    }
    pub fn initialize(
        store: Store,
        setup: Setup,
        owner: &str,
        allow_folders: bool,
    ) -> Result<Self> {
        ensure!(
            !allow_folders
                || (!setup.synthetic && setup.relay.is_some() && setup.projects.is_empty()),
            "external manager required"
        );
        ensure!(
            store.get::<Profile>("profile")?.is_none(),
            "already initialized"
        );
        valid_text(&setup.label, 100)?;
        let seed: Key = Zeroizing::new(random());
        let id = Arc::new(Device::from_seed(&seed));
        let mut v = View::empty(&setup.label);
        v.devices
            .insert(owner.into(), Grant::owner(owner.into(), "Owner".into()));
        let node = id.public().id();
        v.nodes.insert(
            node.clone(),
            Node {
                id: node.clone(),
                name: if allow_folders {
                    setup.label.clone()
                } else {
                    setup.instance.clone()
                },
                platform: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
                available: false,
                preferred: true,
                capabilities: Set::new(),
                last_seen: 0,
                resources: Default::default(),
                agent_issue: None,
            },
        );
        for (label, path) in &setup.projects {
            valid_text(label, 160)?;
            let directory = if setup.synthetic {
                path.clone()
            } else {
                ensure!(path.is_dir(), "project directory missing");
                path.canonicalize()?
            };
            v.open_project(&node, label, &directory.to_string_lossy(), now())?;
        }
        if let Some(project) = v.projects.keys().next().cloned() {
            let bot = v.bot("Melody", &project)?;
            v.primary_bot = Some(bot.clone());
            let mut main = Session::new(&project, &node, "Melody", now());
            main.bot = Some(bot.clone());
            v.bots.get_mut(&bot).unwrap().main = Some(main.id.clone());
            v.sessions.insert(main.id.clone(), main);
        }
        v.revision = 1;
        let profile = Profile {
            identity: Identity::create()?,
            seed: *seed,
            setup,
            node,
            mailbox: b64(random::<32>()),
            founder: owner.into(),
            allow_folders,
        };
        let ledger = Ledger::new(v);
        store.transaction(|db| {
            db.set("profile", &profile)?;
            db.set_book("ledger", &ledger)
        })?;
        Ok(Self {
            ledger,
            profile,
            authority: None,
            backup_gate: Default::default(),
            store,
            id,
            invites: Map::new(),
            approvals: Map::new(),
            online: true,
            publisher: Default::default(),
            #[cfg(windows)]
            monitor: None,
        })
    }
    pub fn resume(store: Store) -> Result<Self> {
        let profile: Profile = store.get("profile")?.context("instance not initialized")?;
        let id = Arc::new(Device::from_seed(&profile.seed));
        ensure!(
            id.public().id() == profile.node,
            "station identity inconsistent"
        );
        let mut ledger: Ledger = store.get_book("ledger")?.context("missing ledger")?;
        ledger.view.recover_uncertain(now());
        ledger.pending.clear();
        ledger.view.revision += 1;
        store.set_book("ledger", &ledger)?;
        Ok(Self {
            profile,
            authority: store.get("recovery")?,
            backup_gate: Default::default(),
            store,
            ledger,
            id,
            invites: Map::new(),
            approvals: Map::new(),
            online: true,
            publisher: Default::default(),
            #[cfg(windows)]
            monitor: None,
        })
    }
    pub(crate) fn founder(&self) -> &str {
        if !self.profile.founder.is_empty() {
            return &self.profile.founder;
        }
        self.ledger
            .view
            .devices
            .values()
            .find(|g| g.admin() && g.until == u64::MAX)
            .map(|g| g.device.as_str())
            .unwrap_or("")
    }
    pub(crate) fn invalidate(&mut self) {
        self.invites.clear();
        self.approvals.clear();
        #[cfg(windows)]
        {
            self.monitor = None;
        }
        self.publisher = Default::default();
    }
    pub fn setup(&self) -> &Setup {
        &self.profile.setup
    }
    pub fn identity(&self) -> &Identity {
        &self.profile.identity
    }
    pub fn node(&self) -> &str {
        &self.profile.node
    }
    pub fn route(&self) -> Link {
        Link {
            space: self.ledger.view.id.clone(),
            peer: self.id.public().clone(),
            mailbox: self.profile.mailbox.clone(),
            ipc: cfg!(windows).then(|| self.profile.setup.pipe()),
            lan: self
                .profile
                .setup
                .lan
                .clone()
                .map(|s| self.profile.identity.endpoint(s)),
            server: self.profile.setup.relay.clone(),
        }
    }
    pub fn set_lan(&mut self, addr: String) -> Result<()> {
        self.profile.identity.endpoint(addr.clone()).validate()?;
        self.profile.setup.lan = Some(addr);
        self.store.set("profile", &self.profile)
    }
    pub fn set_node(&mut self, available: bool, capabilities: Set<String>) -> Result<()> {
        self.set_health(available, capabilities, None)
    }
    pub(crate) fn set_health(
        &mut self,
        available: bool,
        mut capabilities: Set<String>,
        issue: Option<AgentIssue>,
    ) -> Result<()> {
        if self.profile.allow_folders {
            capabilities.insert("project:open".into());
        } else {
            capabilities.remove("project:open");
        }
        let node = self
            .ledger
            .view
            .nodes
            .get_mut(&self.profile.node)
            .context("node unavailable")?;
        let changed = node.available != available
            || node.capabilities != capabilities
            || node.agent_issue != issue
            || now().saturating_sub(node.last_seen) >= 20;
        node.available = available;
        node.agent_issue = issue;
        node.capabilities = capabilities;
        if changed {
            node.last_seen = now();
            self.ledger.view.expire_workers(now());
            self.changed()?;
        }
        Ok(())
    }
    pub fn preview(&mut self, sid: &str, turn: &str, item: &str, text: &str) -> Result<()> {
        let session = self
            .ledger
            .view
            .sessions
            .get(sid)
            .context("missing session")?;
        self.publisher.streams.append(session, turn, item, text)
    }
    pub fn changed(&mut self) -> Result<()> {
        self.publisher.streams.retain(&self.ledger.view);
        self.ledger.view.revision += 1;
        self.save()
    }
    pub fn save(&self) -> Result<()> {
        self.store.set_book("ledger", &self.ledger)
    }
    pub fn service(shared: &Shared) -> Result<Service> {
        Self::endpoint(shared, false)
    }
    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) async fn run_manager(state: Shared, service: Service) -> Result<()> {
        let link = state
            .lock()
            .map_err(|_| anyhow::anyhow!("manager unavailable"))?
            .route();
        let worker = async move {
            if let Some(endpoint) = link.server {
                let mut backoff = 200;
                loop {
                    let _ =
                        crate::link::relay_service(&endpoint, &link.mailbox, service.clone()).await;
                    tokio::time::sleep(std::time::Duration::from_millis(backoff)).await;
                    backoff = (backoff * 2).min(2000);
                }
            }
            std::future::pending::<()>().await;
        };
        tokio::select! {
            _=Box::pin(crate::recovery::periodic(state.clone()))=>anyhow::bail!("backup stopped"),
            result=crate::runner::run(state)=>result,
            _=worker=>anyhow::bail!("relay failure"),
        }
    }
    #[cfg(windows)]
    pub(crate) fn local_service(shared: &Shared) -> Result<Service> {
        Self::endpoint(shared, true)
    }
    fn endpoint(shared: &Shared, local: bool) -> Result<Service> {
        let locked = shared
            .lock()
            .map_err(|_| anyhow::anyhow!("instance unavailable"))?;
        let manager = shared.clone();
        let relay = locked.profile.setup.relay.clone();
        let checker = tokio::sync::Mutex::new(None::<Channel>);
        let direct = rpc_service(
            locked.ledger.view.id.clone(),
            locked.id.clone(),
            move |actor, req| {
                if let Some(endpoint) = &relay
                    && req.needs_server()
                {
                    let live = tokio::runtime::Handle::current()
                        .block_on(server_online(&checker, endpoint));
                    if !live {
                        return Ok(Reply::Offline);
                    }
                }
                if matches!(&req,Request::Recovery(kind) if matches!(kind.as_ref(),crate::recovery::Change::Backup))
                {
                    return Ok(tokio::runtime::Handle::current()
                        .block_on(crate::recovery::save(&manager, Some(actor)))
                        .map(Reply::BackedUp)
                        .unwrap_or(Reply::Denied));
                }
                if let Request::Native { project, selection } = req {
                    #[cfg(windows)]
                    if local {
                        let result = tokio::runtime::Handle::current()
                            .block_on(crate::native::access(&manager, actor, &project, selection));
                        return Ok(result.unwrap_or(Reply::Denied));
                    }
                    let _ = (project, selection, local);
                    return Ok(Reply::Denied);
                }
                let mut s = manager
                    .lock()
                    .map_err(|_| anyhow::anyhow!("instance unavailable"))?;
                #[cfg(windows)]
                if let Request::Monitor(op) = req {
                    if !local {
                        return Ok(Reply::Denied);
                    }
                    return Ok(s.observe(actor, op, now()).unwrap_or(Reply::Denied));
                }
                s.handle(actor, req)
            },
        );
        let mailbox = Mailbox::open(":memory:")?;
        Ok(StreamService::new(move |frame| {
            let rpc = direct.clone();
            let offers = mailbox.clone();
            async move {
                match frame.op() {
                    Op::Direct => rpc.dispatch(frame).await,
                    Op::Locate | Op::Publish => offers.exchange(frame).await,
                    Op::Ping => Ok(frame.response()),
                    _ => anyhow::bail!("unsupported manager operation"),
                }
            }
        }))
    }
    fn bind_project(
        &self,
        next: &mut View,
        id: &str,
        node: &str,
        directory: &str,
    ) -> Result<(String, String)> {
        ensure!(
            self.profile.allow_folders && node == self.node(),
            "folder selection disabled"
        );
        let input = Path::new(directory);
        ensure!(input.is_absolute(), "absolute project directory required");
        #[cfg(windows)]
        ensure!(
            matches!(input.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_))),
            "local directory required"
        );
        let path = input.canonicalize()?;
        #[cfg(any(target_os = "linux", windows))]
        ensure!(
            dunce::simplified(&path) == input,
            "direct directory required"
        );
        let data = self.setup().root.canonicalize()?;
        ensure!(
            path.is_dir()
                && path.parent().is_some()
                && !path.starts_with(&data)
                && !data.starts_with(&path),
            "invalid project directory"
        );
        #[cfg(windows)]
        ensure!(
            matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::VerbatimDisk(_) | std::path::Prefix::Disk(_))),
            "local directory required"
        );
        ensure!(
            !self
                .ledger
                .view
                .projects
                .values()
                .any(|p| Path::new(&p.directory) == path),
            "project exists"
        );
        let project = next
            .sessions
            .get(id)
            .context("session missing")?
            .project
            .clone();
        next.projects
            .get_mut(&project)
            .context("project missing")?
            .directory = path.to_str().context("invalid directory")?.into();
        if next.primary_bot.is_none() {
            let bot = next.bot("Melody", &project)?;
            let mut session = Session::new(&project, node, "Melody", now());
            session.bot = Some(bot.clone());
            next.bots.get_mut(&bot).unwrap().main = Some(session.id.clone());
            next.primary_bot = Some(bot);
            next.sessions.insert(session.id.clone(), session);
        }
        Ok((project, folders::identity(&path)?))
    }
    fn commit(&mut self, actor: &str, cmd: &Command) -> Result<Option<Receipt>> {
        let mut next = self.ledger.clone();
        let at = now();
        let Ok(receipt) = next.apply(actor, cmd, at, self.online) else {
            if !self.ledger.refused(actor, &cmd.id) {
                self.ledger.refuse(actor, &cmd.id, at);
                self.save()?;
            }
            return Ok(None);
        };
        if next.view.revision == self.ledger.view.revision {
            return Ok(Some(receipt));
        }
        let binding = if let Action::OpenProject {
            node, directory, ..
        } = &cmd.action
        {
            let Ok(binding) = self.bind_project(&mut next.view, &receipt.object, node, directory)
            else {
                self.ledger.refuse(actor, &cmd.id, at);
                self.save()?;
                return Ok(None);
            };
            Some(binding)
        } else {
            None
        };
        let event = Event {
            revision: receipt.version,
            device: actor.into(),
            object: receipt.object.clone(),
            hash: checksum(&serde_json::to_vec(cmd)?),
            at: receipt.when,
        };
        self.store.transaction(|tx| {
            if let Some((project, fingerprint)) = binding {
                tx.set(&format!("folder/{project}"), &fingerprint)?;
            }
            tx.set_book("ledger", &next)?;
            tx.event(&next.view.id, next.view.revision, &event)?;
            tx.compact(&next.view.id, next.view.revision.saturating_sub(1000))
        })?;
        self.ledger = next;
        self.publisher.streams.retain(&self.ledger.view);
        if matches!(cmd.action, Action::Revoke { .. }) {
            self.invalidate();
        }
        Ok(Some(receipt))
    }
    fn worker(&mut self, actor: &str, request: WorkerRequest, at: u64) -> Result<Reply> {
        let Some(_) = self
            .ledger
            .view
            .verifiers
            .get(actor)
            .filter(|p| p.until > at)
        else {
            return Ok(Reply::Denied);
        };
        let view = &mut self.ledger.view;
        let node = view.nodes.get_mut(actor).context("verifier missing")?;
        let ready = match &request {
            WorkerRequest::Poll { installed, .. } => *installed,
            _ => node.available,
        };
        let changed = node.available != ready || at >= node.last_seen + 3;
        node.available = ready;
        if changed {
            node.last_seen = at;
            self.changed()?;
        }
        if !ready {
            return Ok(Reply::Unchanged);
        }
        if let WorkerRequest::Poll { active, .. } = request {
            let v = &mut self.ledger.view;
            let abandoned = v
                .jobs
                .values()
                .filter(|j| {
                    j.node == actor && j.state == State::Running && active.as_ref() != Some(&j.id)
                })
                .map(|j| j.id.clone())
                .collect::<Vec<_>>();
            for key in &abandoned {
                v.transition(
                    key,
                    State::Unconfirmed,
                    "缺少执行记录 · Missing execution record",
                    None,
                    at,
                )?;
            }
            if !abandoned.is_empty() {
                self.save()?;
            }
            if active.is_some() {
                return Ok(Reply::Unchanged);
            }
            let view = &self.ledger.view;
            let Some(key) = view.runnable(actor, at).into_iter().next() else {
                return Ok(Reply::Unchanged);
            };
            return Ok(Reply::Offer(view.assignment(&key, at)?));
        }
        let mut next = self.ledger.clone();
        let v = &mut next.view;
        match request {
            WorkerRequest::Start(task) => {
                ensure!(self.online, "live authority required");
                v.confirm_assignment(actor, &task, at)?;
                v.transition(&task.job, State::Running, "", None, at)?;
            }
            WorkerRequest::Unavailable(task) => {
                v.confirm_assignment(actor, &task, at)?;
                v.transition(
                    &task.job,
                    State::Blocked,
                    "版本或工具不可用 · Commit or tool unavailable",
                    None,
                    at,
                )?;
            }
            WorkerRequest::Report(result) => v.report(actor, &result, at)?,
            WorkerRequest::Poll { .. } => unreachable!(),
        }
        self.store.set_book("ledger", &next)?;
        self.ledger = next;
        Ok(Reply::Ok)
    }
    pub fn handle(&mut self, actor: &str, request: Request) -> Result<Reply> {
        let at = now();
        if let Request::Worker(worker) = request {
            return Ok(self.worker(actor, worker, at).unwrap_or(Reply::Denied));
        }
        if let Request::Recovery(change) = request {
            return Ok(self.recovery(actor, *change).unwrap_or(Reply::Denied));
        }
        let previous = self.invites.len();
        self.invites
            .retain(|_, t| t.expires > at && t.epoch == self.ledger.view.epoch);
        if previous != self.invites.len() {
            self.changed()?;
        }
        let view = &self.ledger.view;
        self.approvals.retain(|_, (_, until)| *until > at);
        if let Request::Join { proof, name } = request {
            if view.grant(actor, at).is_ok() {
                return Ok(
                    if self
                        .approvals
                        .get(&proof)
                        .is_some_and(|(target, _)| target == actor)
                    {
                        Reply::Joined
                    } else {
                        Reply::Expired
                    },
                );
            }
            if !self.online {
                return Ok(Reply::Denied);
            }
            let Some(ticket) = self.invites.get_mut(&proof) else {
                return Ok(Reply::Expired);
            };
            if let Some(p) = &ticket.requested {
                return Ok(if p.id == actor {
                    Reply::Pending
                } else {
                    Reply::Denied
                });
            }
            valid_text(&name, 100)?;
            ticket.requested = Some(Candidate {
                request: id(),
                id: actor.into(),
                name,
                expires: ticket.expires,
            });
            self.changed()?;
            return Ok(Reply::Pending);
        }
        let Ok(g) = view.grant(actor, at) else {
            return Ok(Reply::Denied);
        };
        match request {
            #[cfg(windows)]
            Request::Monitor(_) => Ok(Reply::Denied),
            Request::Native { .. } => Ok(Reply::Denied),
            Request::Worker(_) | Request::Join { .. } => unreachable!(),
            Request::Invite { proof, until } => {
                if !g.admin()
                    || !self.online
                    || until <= at
                    || until > at + 630
                    || proof.len() != 43
                    || self.invites.len() >= 32
                    || self.invites.contains_key(&proof)
                {
                    return Ok(Reply::Denied);
                }
                self.invites.insert(
                    proof,
                    Ticket {
                        expires: until,
                        issuer: actor.into(),
                        requested: None,
                        epoch: view.epoch,
                    },
                );
                Ok(Reply::Ok)
            }
            Request::Admission { candidate, grant } => {
                if !g.admin() || !self.online || candidate.request.is_empty() {
                    return Ok(Reply::Denied);
                }
                let Some((key, ticket)) = self
                    .invites
                    .iter()
                    .find(|(_, t)| t.requested.as_ref() == Some(&candidate))
                else {
                    return Ok(Reply::Expired);
                };
                if !view.grant(&ticket.issuer, at).is_ok_and(|g| g.admin()) {
                    return Ok(Reply::Denied);
                }
                let key = key.clone();
                if let Some(grant) = grant {
                    if grant.device != candidate.id
                        || grant.name != candidate.name
                        || grant.until > at + 90 * 86400 + 30
                        || grant.until <= at
                        || (grant.admin()
                            && !(grant.projects.is_empty()
                                && grant.nodes.is_empty()
                                && grant.capabilities.is_none()))
                        || (!grant.admin()
                            && (grant.projects.is_empty()
                                || grant.nodes.is_empty()
                                || grant.capabilities.is_none()))
                    {
                        return Ok(Reply::Denied);
                    }
                    let cmd = Command::new(view, Action::Grant { grant: *grant }, at);
                    if self.commit(actor, &cmd)?.is_none() {
                        return Ok(Reply::Denied);
                    }
                    self.approvals
                        .insert(key.clone(), (candidate.id, candidate.expires));
                } else {
                    self.changed()?;
                }
                self.invites.remove(&key);
                Ok(Reply::Ok)
            }
            Request::Part { payload, offset } => {
                Ok(self.publisher.part(actor, view.epoch, &payload, offset, at))
            }
            Request::Sync(probe) => {
                let pending = if g.admin() {
                    self.invites
                        .values()
                        .filter_map(|t| t.requested.clone())
                        .collect()
                } else {
                    vec![]
                };
                self.publisher
                    .publish(view, actor, probe, pending, &self.id, at)
            }
            Request::Inspect {
                command,
                epoch,
                expires,
            } => {
                if let Some(receipt) = self.ledger.receipt(actor, &command, at)? {
                    return Ok(Reply::Recorded(receipt));
                }
                if self.ledger.refused(actor, &command) {
                    return Ok(Reply::Conflict);
                }
                if (expires <= at || view.epoch != epoch) && at < expires.saturating_add(604800) {
                    return Ok(Reply::Expired);
                }
                Ok(Reply::Missing)
            }
            Request::Lookup(key) => Ok(if self.ledger.refused(actor, &key) {
                Reply::Conflict
            } else {
                self.ledger
                    .receipt(actor, &key, at)?
                    .map(Reply::Recorded)
                    .unwrap_or(Reply::Missing)
            }),
            Request::Execute(cmd) => {
                if matches!(cmd.action, Action::Grant { .. }) {
                    return Ok(Reply::Denied);
                }
                Ok(self
                    .commit(actor, &cmd)?
                    .map(Reply::Recorded)
                    .unwrap_or(Reply::Conflict))
            }
            Request::Recovery(_) => unreachable!(),
        }
    }
}
async fn server_online(checker: &tokio::sync::Mutex<Option<Channel>>, endpoint: &Endpoint) -> bool {
    use tokio::time::{Duration, timeout};
    let mut slot = checker.lock().await;
    if let Some(mut warm) = slot.take() {
        match timeout(
            Duration::from_millis(550),
            warm.send(Frame::new(Op::Ping, "")),
        )
        .await
        {
            Ok(Ok(frame)) if frame.status == 200 => {
                *slot = Some(warm);
                return true;
            }
            Ok(Ok(_)) => return false,
            Ok(Err(error)) if crate::link::trust_error(&error) => return false,
            _ => {}
        }
    }
    let attempt = timeout(Duration::from_millis(1700), async {
        let mut channel = Channel::connect(endpoint, Mode::Auto).await?;
        let valid = channel.send(Frame::new(Op::Ping, "")).await?.status == 200;
        Ok::<_, anyhow::Error>((channel, valid))
    })
    .await;
    if let Ok(Ok((ready, true))) = attempt {
        *slot = Some(ready);
        return true;
    }
    false
}

pub fn project_directory(dir: &Path) -> Result<PathBuf> {
    ensure!(dir.is_dir(), "missing directory");
    Ok(dir.canonicalize()?)
}
