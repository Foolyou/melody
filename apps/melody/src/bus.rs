use anyhow::{Context, Result, ensure};
use melody_engine::{
    domain::{Action, Grant, View},
    link::{Candidate, Invitation},
    sdk::{Delivery, Edit, Sdk},
    store::Store,
    transport::now,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use zeroize::Zeroizing;

pub enum Event {
    Unlock(Zeroizing<String>),
    Lock,
    Pair(Zeroizing<String>),
    Cancel,
    Allow(Candidate, Option<Box<Grant>>),
    #[cfg(windows)]
    Discover(String),
    #[cfg(windows)]
    Attach(String, melody_engine::link::NativeThread),
    Invite,
    ClearInvite,
    Choose(String),
    Retry,
    DismissRejected,
    CacheDays(u64),
    Earlier,
    Submit(Action),
    Draft(String, Edit),
    Load(String),
    #[cfg(windows)]
    Enroll(String),
    #[cfg(windows)]
    Setup {
        projects: Vec<PathBuf>,
        sample: bool,
        lan: bool,
    },
    #[cfg(windows)]
    Service(&'static str, bool),
    #[cfg(windows)]
    Startup(&'static str, bool),
    #[cfg(windows)]
    Arrange(melody_engine::layout::Layout),
    #[cfg(windows)]
    CloseWindow,
    Refresh,
}
#[derive(Clone)]
pub struct Waiting {
    pub id: String,
    pub title: String,
    pub state: melody_engine::domain::State,
    pub project: String,
    pub node: String,
}
#[derive(Clone)]
pub struct Space {
    pub id: String,
    pub label: String,
    pub trusted: bool,
    pub verified: bool,
    pub waiting: Vec<Waiting>,
    pub requests: usize,
    pub projects: BTreeMap<String, String>,
    pub titles: BTreeMap<String, String>,
}
impl Space {
    pub fn count(&self) -> usize {
        self.waiting.len() + self.requests
    }
}
#[derive(Default, Clone)]
pub struct Snapshot {
    #[cfg(windows)]
    pub layout: Arc<melody_engine::layout::Layout>,
    pub revision: u64,
    pub(super) generation: u64,
    pub exists: bool,
    pub unlocked: bool,
    access_until: Option<u64>,
    pub busy: bool,
    pub online: bool,
    pub synced: u64,
    pub state: &'static str,
    pub route: String,
    pub view: Option<Arc<View>>,
    rendered_from: u64,
    pub previews: Arc<BTreeMap<String, melody_engine::domain::Message>>,
    pub spaces: Vec<Space>,
    pub device: String,
    pub invite: Option<(Zeroizing<String>, u64)>,
    pub pending: Vec<Candidate>,
    #[cfg(windows)]
    pub discovered: Option<(String, Vec<melody_engine::link::NativeThread>)>,
    pub waiting: bool,
    #[cfg(windows)]
    pub server: bool,
    #[cfg(windows)]
    pub manager: bool,
    #[cfg(windows)]
    pub startup: [melody_engine::workstation::Startup; 2],
    pub cache_days: u64,
    pub partial: bool,
    pub local_pending: usize,
    pub staged: usize,
    pub uncertain: usize,
    pub rejected: usize,
    pub trust_failure: bool,
    pub problem: &'static str,
    pub local: BTreeMap<String, Edit>,
    pub loaded: Option<(String, String)>,
    pub sent: Option<(String, String, String)>,
    pub created: Option<String>,
}
fn checksum_label(id: &str) -> String {
    melody_engine::domain::checksum(id.as_bytes())
        .chars()
        .take(5)
        .collect()
}
impl Snapshot {
    pub fn message_count(&self, sid: &str) -> usize {
        self.view
            .as_ref()
            .and_then(|v| v.sessions.get(sid))
            .map_or(0, |s| {
                s.messages.len() + usize::from(self.previews.contains_key(sid))
            })
    }
    pub fn message(&self, sid: &str, index: usize) -> Option<&melody_engine::domain::Message> {
        let session = self.view.as_ref()?.sessions.get(sid)?;
        if index == session.messages.len() {
            self.previews.get(sid)
        } else {
            session.messages.get(index)
        }
    }
    pub fn label(&self, id: &str) -> String {
        self.spaces
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.label.clone())
            .unwrap_or_default()
    }
    pub fn count(&self) -> usize {
        self.spaces.iter().map(Space::count).sum()
    }
}
fn trust_problem(err: &anyhow::Error) -> &'static str {
    for cause in err.chain() {
        let kind = cause.to_string().to_lowercase();
        if kind.contains("certificate") {
            return "TLS";
        }
        if kind.contains("checkpoint") {
            return "Snapshot";
        }
        if kind.contains("unconfirmed or rejected response") {
            return "Response";
        }
        if kind.contains("welcome") {
            return "Handshake";
        }
        if kind.contains("signature") {
            return "Signature";
        }
        if kind.contains("ipc") {
            return "IPC";
        }
        if kind.contains("identity mismatch") {
            return "Identity";
        }
    }
    "Channel"
}
struct QueuedEvent {
    window: u64,
    generation: u64,
    space: Option<String>,
    event: Event,
    finished: Option<std::sync::mpsc::SyncSender<bool>>,
}
impl QueuedEvent {
    fn local_write(&self) -> bool {
        #[cfg(windows)]
        if matches!(self.event, Event::Arrange(_)) {
            return true;
        }
        matches!(self.event, Event::Draft(..))
    }
    fn system(generation: u64, event: Event) -> Self {
        Self {
            window: 0,
            generation,
            event,
            finished: None,
            space: None,
        }
    }
    fn for_view(snapshot: &Snapshot, event: Event) -> Self {
        Self {
            window: 0,
            generation: snapshot.generation,
            space: snapshot.view.as_ref().map(|v| v.id.clone()),
            event,
            finished: None,
        }
    }
    fn current(&self, generation: u64, space: Option<&str>) -> bool {
        self.generation == generation
            && (matches!(self.event, Event::Lock | Event::Refresh)
                || self.space.as_deref() == space)
    }
}
pub struct Bus {
    view: Mutex<BTreeMap<u64, Arc<Snapshot>>>,
    queue: UnboundedSender<QueuedEvent>,
    epoch: AtomicU64,
    active: AtomicU64,
    cancel: tokio::sync::watch::Sender<u64>,
}
impl Bus {
    #[cfg(all(test, windows))]
    pub fn preview(mut state: Snapshot) -> &'static Bus {
        state.unlocked = true;
        state.exists = true;
        Box::leak(Box::new(Self::channel(state).0))
    }
    #[cfg(all(test, windows))]
    pub fn preview_update(&self, f: impl FnOnce(&mut Snapshot)) {
        let mut frames = self.view.lock().unwrap();
        let frame = Arc::make_mut(frames.get_mut(&0).unwrap());
        f(frame);
        frame.revision += 1;
    }
    fn channel(
        initial: Snapshot,
    ) -> (
        Self,
        tokio::sync::mpsc::UnboundedReceiver<QueuedEvent>,
        tokio::sync::watch::Receiver<u64>,
    ) {
        let (queue, rx) = unbounded_channel();
        let (cancel, cancelled) = tokio::sync::watch::channel(0);
        let bus = Self {
            view: Mutex::new(BTreeMap::from([(0, Arc::new(initial))])),
            queue,
            epoch: AtomicU64::new(0),
            active: AtomicU64::new(now()),
            cancel,
        };
        (bus, rx, cancelled)
    }
    pub fn init(base: PathBuf) -> &'static Self {
        static INSTANCE: OnceLock<Arc<Bus>> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let task = Worker::new(base);
            let (bus, rx, cancelled) = Self::channel(task.ui.clone());
            let shared = Arc::new(bus);
            let worker = shared.clone();
            std::thread::Builder::new()
                .name("melody-client".into())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .expect("client runtime");
                    runtime.block_on(async move {
                        let guard = worker.clone();
                        tokio::spawn(async move {
                            let mut timer = tokio::time::interval(Duration::from_millis(300));
                            #[cfg(target_os = "android")]
                            let mut network = crate::network::Network::default();
                            loop {
                                timer.tick().await;
                                let s = guard.snapshot();
                                #[cfg(target_os = "android")]
                                if s.unlocked {
                                    network.poll();
                                }
                                if s.unlocked
                                    && (s.access_until.is_some_and(|t| t <= now())
                                        || crate::privacy::screen_locked())
                                {
                                    guard.lock();
                                }
                            }
                        });
                        worker.run(task, rx, cancelled).await;
                    });
                })
                .expect("SDK worker");
            shared
        })
    }
    async fn run(
        &self,
        mut task: Worker,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<QueuedEvent>,
        mut cancelled: tokio::sync::watch::Receiver<u64>,
    ) {
        let mut epoch = 0;
        let mut next_refresh = tokio::time::Instant::now();
        let mut failed_write = false;
        loop {
            let queued = tokio::select! {
                biased;
                msg=rx.recv()=>match msg {Some(q)=>q,None=>break},
                _=tokio::time::sleep_until(next_refresh)=>QueuedEvent::system(epoch,Event::Refresh)
            };
            if matches!(queued.event, Event::Lock) {
                task.reset();
                epoch = queued.generation;
                cancelled.borrow_and_update();
                if failed_write {
                    task.ui.state = "本机改动未能全部保存 · Some local changes could not be saved";
                }
                self.publish(epoch, &task);
                if let Some(done) = queued.finished {
                    let _ = done.send(!failed_write);
                }
                failed_write = false;
                continue;
            }
            let local = queued.local_write();
            if queued.generation != epoch || (!local && self.epoch.load(Ordering::Acquire) != epoch)
            {
                continue;
            }
            #[cfg(windows)]
            if matches!(queued.event, Event::CloseWindow) {
                task.remove_window(queued.window);
                self.publish(epoch, &task);
                continue;
            }
            let slot = if matches!(queued.event, Event::Refresh) {
                task.refresh_window()
            } else {
                queued.window
            };
            task.activate(slot);
            if !queued.current(
                epoch,
                task.sdk
                    .as_ref()
                    .map(|s| s.book.selected.as_str())
                    .filter(|s| !s.is_empty()),
            ) {
                continue;
            }
            let event = queued.event;
            let refresh = matches!(event, Event::Refresh);
            if refresh {
                let running = task.ui.online
                    && task.ui.view.as_ref().is_some_and(|v| {
                        v.sessions.values().any(|s| {
                            matches!(
                                s.state,
                                melody_engine::domain::State::Running
                                    | melody_engine::domain::State::Queued
                            )
                        })
                    });
                next_refresh = tokio::time::Instant::now()
                    + Duration::from_millis(if running { 22 } else { 300 });
                if task.sdk.is_none() {
                    continue;
                }
            }
            let pairing = matches!(event, Event::Pair(_));
            let unlocking = matches!(event, Event::Unlock(_));
            let quiet = local || refresh || matches!(event, Event::Load(_));
            if !quiet {
                task.ui.busy = true;
                self.publish(epoch, &task);
            }
            let result = if local {
                let written = task.process(event).await;
                failed_write |= written.is_err();
                written
            } else {
                if *cancelled.borrow_and_update() != epoch {
                    continue;
                }
                tokio::select! {
                    biased;
                    _=cancelled.changed()=>continue,
                    outcome=task.process(event)=>outcome,
                }
            };
            if epoch != self.epoch.load(Ordering::Acquire) {
                continue;
            }
            task.ui.busy = false;
            let changed = match result {
                Ok(v) => v,
                Err(err) => {
                    let reason = err.to_string();
                    if reason == "device authorization unavailable" {
                        self.lock();
                        continue;
                    }
                    let local_key_error = unlocking
                        && matches!(
                            reason.as_str(),
                            "incorrect password or damaged database" | "device key unavailable"
                        );
                    let failed_trust = !local_key_error && melody_engine::link::trust_error(&err);
                    let invalid = !pairing && failed_trust;
                    if pairing && let Some(sdk) = task.sdk.as_mut() {
                        sdk.cancel_join();
                    }
                    let status = match reason.as_str() {
                        _ if pairing && failed_trust => {
                            "邀请校验失败，未加入 · Invitation rejected"
                        }
                        _ if invalid => "身份或记录异常，已阻断 · Trust check failed",
                        "incorrect password or damaged database" | "unlock required" => {
                            "请检查主密码和本机数据 · Check password"
                        }
                        "device key unavailable" => "无法访问本机设备密钥 · Device key unavailable",
                        "cannot create private file"
                        | "cannot set database key"
                        | "SQLCipher unavailable" => {
                            "无法使用本机加密存储 · Device storage unavailable"
                        }
                        "use at least ten characters" => {
                            "主密码至少 10 个字符 · Use 10 or more characters"
                        }
                        "history unavailable" | "cannot link history" => {
                            "请核对本机 Codex 登录和会话版本 · Check Codex or refresh the list"
                        }
                        "missing project" => "找不到项目目录 · Folder not found",
                        "invitation unavailable" | "invitation expired" | "invalid invitation" => {
                            "邀请不可用，请重新获取 · Invitation expired"
                        }
                        "operation rejected; refresh before retry" => {
                            "目标或授权已变，已保留原输入 · Refresh required"
                        }
                        "untrusted checkpoint" | "manager identity mismatch" => {
                            "身份或记录异常，已阻断 · Trust check failed"
                        }
                        "service did not start" => "服务未启动，请检查端口和权限 · Start failed",
                        "private network unavailable" => "未找到局域网 · LAN unavailable",
                        "server confirmation unavailable" => {
                            "Server 离线，敏感操作已阻止 · Server offline"
                        }
                        "already initialized" => "已有同名实例 · Instance already exists",
                        _ if refresh => "连接中断，正在核对 · Reconnecting",
                        _ => "操作待核对，请检查连接与权限 · Check connection",
                    };
                    let changed = task.ui.state != status || task.ui.online;
                    task.ui.state = status;
                    if invalid {
                        task.ui.trust_failure = true;
                        task.ui.problem = trust_problem(&err);
                    }
                    if refresh || invalid {
                        task.ui.online = false;
                    }
                    changed
                }
            };
            if task
                .sdk
                .as_ref()
                .and_then(|sdk| sdk.access_until())
                .is_some_and(|deadline| deadline <= now())
            {
                self.lock();
                continue;
            }
            if changed || !quiet {
                task.project_all();
                self.publish(epoch, &task);
            }
        }
    }
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.frame(0)
    }
    pub fn frame(&self, window: u64) -> Arc<Snapshot> {
        let frames = self.view.lock().unwrap();
        frames.get(&window).unwrap_or(&frames[&0]).clone()
    }
    fn publish(&self, epoch: u64, task: &Worker) {
        let mut old = self.view.lock().unwrap();
        if self.epoch.load(Ordering::Acquire) != epoch {
            return;
        }
        let revision = old[&0].revision + 1;
        old.clear();
        let mut update = |slot: u64, ui: &Snapshot| {
            let mut model = ui.clone();
            model.revision = revision;
            model.generation = epoch;
            model.busy = task.ui.busy;
            old.insert(slot, Arc::new(model));
        };
        update(task.front, &task.ui);
        for (slot, peer) in &task.others {
            update(*slot, &peer.ui);
        }
    }
    pub fn send(&self, slot: u64, snapshot: &Snapshot, event: Event) {
        #[cfg(windows)]
        let passive = matches!(event, Event::Arrange(_) | Event::CloseWindow);
        #[cfg(not(windows))]
        let passive = false;
        if !passive {
            self.touch();
        }
        let mut job = QueuedEvent::for_view(snapshot, event);
        job.window = slot;
        let _ = self.queue.send(job);
    }
    pub fn lock(&self) {
        self.retire(None);
    }
    #[cfg(windows)]
    pub fn prepare_quit(&self) -> bool {
        let (finished, wait) = std::sync::mpsc::sync_channel(1);
        self.retire(Some(finished));
        wait.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
    }
    fn retire(&self, finished: Option<std::sync::mpsc::SyncSender<bool>>) {
        let mut frames = self.view.lock().unwrap();
        let epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.cancel.send_replace(epoch);
        let revision = frames[&0].revision + 1;
        let exists = frames[&0].exists;
        frames.clear();
        frames.insert(
            0,
            Arc::new(Snapshot {
                revision,
                generation: epoch,
                exists,
                ..Default::default()
            }),
        );
        let mut barrier = QueuedEvent::system(epoch, Event::Lock);
        barrier.finished = finished;
        let _ = self.queue.send(barrier);
    }
    pub fn touch(&self) {
        self.active.store(now(), Ordering::Release)
    }
    pub fn idle(&self) -> u64 {
        now().saturating_sub(self.active.load(Ordering::Acquire))
    }
}

#[derive(Default)]
struct Peer {
    ui: Snapshot,
    last_delivery: u64,
    earlier: Option<View>,
    due: BTreeMap<String, std::time::Instant>,
}

struct Worker {
    front: u64,
    others: BTreeMap<u64, Peer>,
    cursor: u64,
    sdk: Option<Sdk>,
    ui: Snapshot,
    base: PathBuf,
    #[cfg(windows)]
    last_check: u64,
    last_delivery: u64,
    earlier: Option<View>,
    due: BTreeMap<String, std::time::Instant>,
}
impl Worker {
    fn new(base: PathBuf) -> Self {
        let ui = Snapshot {
            exists: Store::exists(&base.join("client/default")),
            ..Default::default()
        };
        Self {
            front: 0,
            others: BTreeMap::new(),
            cursor: 0,
            sdk: None,
            ui,
            base,
            #[cfg(windows)]
            last_check: 0,
            last_delivery: 0,
            earlier: None,
            due: BTreeMap::new(),
        }
    }
    fn reset(&mut self) {
        *self = Self::new(self.base.clone());
    }
    fn refresh_window(&mut self) -> u64 {
        let slots = || {
            self.others
                .keys()
                .copied()
                .chain(std::iter::once(self.front))
        };
        self.cursor = slots()
            .filter(|id| *id > self.cursor)
            .min()
            .unwrap_or_default();
        self.cursor
    }
    #[cfg(windows)]
    fn remove_window(&mut self, id: u64) {
        if id == 0 {
            return;
        }
        if self.front == id {
            self.activate(0);
        }
        self.others.remove(&id);
    }
    fn activate(&mut self, slot: u64) {
        if self.front == slot {
            return;
        }
        let mut next = self.others.remove(&slot).unwrap_or_else(|| {
            let initial = self.others.get(&0).map_or(&self.ui, |peer| &peer.ui);
            let ui = Snapshot {
                invite: None,
                created: None,
                sent: None,
                loaded: None,
                local: BTreeMap::new(),
                #[cfg(windows)]
                discovered: None,
                ..initial.clone()
            };
            Peer {
                ui,
                ..Peer::default()
            }
        });
        #[cfg(windows)]
        {
            next.ui.layout = self.ui.layout.clone();
            next.ui.startup = self.ui.startup;
            next.ui.server = self.ui.server;
            next.ui.manager = self.ui.manager;
        }
        if let (Some(sdk), Some(view)) = (&mut self.sdk, &next.ui.view)
            && view.id != sdk.book.selected
            && sdk.focus(&view.id).is_err()
        {
            next.ui = Snapshot {
                exists: true,
                #[cfg(windows)]
                layout: self.ui.layout.clone(),
                ..Default::default()
            };
            next.earlier = None;
            next.due.clear();
        }
        std::mem::swap(&mut self.ui, &mut next.ui);
        std::mem::swap(&mut self.last_delivery, &mut next.last_delivery);
        std::mem::swap(&mut self.earlier, &mut next.earlier);
        std::mem::swap(&mut self.due, &mut next.due);
        self.others.insert(self.front, next);
        self.front = slot;
    }
    fn project_all(&mut self) {
        self.project();
        let front = self.front;
        let peers: Vec<u64> = self.others.keys().copied().collect();
        for key in peers {
            self.activate(key);
            self.project();
        }
        self.activate(front);
    }
    fn project(&mut self) {
        if let Some(sdk) = self.sdk.as_ref() {
            if self.ui.view.as_ref().map(|v| &v.id) != Some(&sdk.book.selected) {
                self.earlier = None;
                self.ui.invite = None;
                self.ui.local.clear();
                self.ui.loaded = None;
                self.ui.created = None;
                self.ui.sent = None;
                self.due.clear();
                self.last_delivery = 0;
                #[cfg(windows)]
                {
                    self.ui.discovered = None;
                }
            }
            self.ui.unlocked = true;
            self.ui.access_until = sdk.access_until();
            self.ui.cache_days = sdk.days();
            self.ui.exists = true;
            self.ui.device = sdk.id();
            self.ui.waiting = sdk.joining();
            self.ui.route = sdk.route();
            self.ui.spaces = sdk
                .book
                .spaces
                .values()
                .filter_map(|cache| {
                    let v = &cache.view;
                    let permission = v.grant(&self.ui.device, now()).ok()?;
                    let active = v.id == sdk.book.selected;
                    let trusted = !sdk.blocked(&v.id) && (!active || !self.ui.trust_failure);
                    let verified = trusted
                        && if active {
                            self.ui.online
                        } else {
                            sdk.verified(&v.id)
                        };
                    let conflict = sdk
                        .book
                        .spaces
                        .values()
                        .filter(|other| other.view.name == v.name)
                        .count()
                        > 1;
                    let label = if conflict {
                        let project = v
                            .projects
                            .values()
                            .filter(|p| permission.may_project(&p.id))
                            .map(|p| p.name.as_str())
                            .min();
                        let short = checksum_label(&v.id);
                        format!("{} · {}", project.unwrap_or(&v.name), short)
                    } else {
                        v.name.clone()
                    };
                    let waiting = v
                        .ordered(true)
                        .into_iter()
                        .filter(|s| permission.allows(s))
                        .filter_map(|s| {
                            Some(Waiting {
                                id: s.id.clone(),
                                title: s.title.clone(),
                                state: s.state,
                                project: v.projects.get(&s.project)?.name.clone(),
                                node: v.nodes.get(&s.node)?.name.clone(),
                            })
                        })
                        .collect();
                    let titles = v
                        .sessions
                        .values()
                        .filter(|s| permission.allows(s))
                        .map(|s| (s.id.clone(), s.title.clone()))
                        .collect();
                    let projects = v
                        .projects
                        .values()
                        .filter(|p| permission.may_project(&p.id))
                        .map(|p| (p.id.clone(), p.name.clone()))
                        .collect();
                    Some(Space {
                        projects,
                        id: v.id.clone(),
                        label,
                        trusted,
                        verified,
                        waiting,
                        titles,
                        requests: if permission.admin() {
                            cache.pending.len()
                        } else {
                            0
                        },
                    })
                })
                .collect();
            if let Ok(c) = sdk.current() {
                self.ui.previews = if self.ui.online && !self.ui.trust_failure {
                    Arc::new(c.previews())
                } else {
                    Default::default()
                };
                let partial = c.history_from > 0 && self.earlier.is_none();
                if self.ui.rendered_from != c.history_from
                    || self.ui.partial != partial
                    || self.ui.view.as_ref().is_none_or(|v| {
                        v.id != c.view.id
                            || v.epoch != c.view.epoch
                            || v.revision != c.view.revision
                    })
                {
                    self.ui.rendered_from = c.history_from;
                    let mut display = c.view.clone();
                    self.ui.partial = c.history_from > 0;
                    self.earlier = self.earlier.take().filter(|v| {
                        v.id == display.id && v.epoch == display.epoch && self.ui.partial
                    });
                    if let Some(history) = &mut self.earlier {
                        history
                            .sessions
                            .retain(|id, _| display.sessions.contains_key(id));
                        for (key, s) in &mut display.sessions {
                            if let Some(older) = history.sessions.get(key) {
                                let first = s.messages.first().map_or(u64::MAX, |m| m.seq);
                                let mut stored: Vec<_> = older
                                    .messages
                                    .iter()
                                    .filter(|m| m.time < c.history_from && m.seq < first)
                                    .cloned()
                                    .collect();
                                stored.append(&mut s.messages);
                                s.messages = stored;
                            }
                        }
                        self.ui.partial = false;
                    }
                    self.ui.view = Some(Arc::new(display));
                }
                self.ui.pending = c.pending.clone();
                self.ui.synced = c.last_verified;
                let count = |kind| c.outbox.iter().filter(|q| q.status == kind).count();
                self.ui.local_pending = count(Delivery::Local);
                self.ui.staged = count(Delivery::Staged);
                self.ui.uncertain = count(Delivery::Unconfirmed);
                self.ui.rejected = count(Delivery::Rejected);
                self.ui
                    .local
                    .retain(|id, _| c.view.sessions.contains_key(id));
                self.due.retain(|id, _| c.view.sessions.contains_key(id));
            } else {
                self.earlier = None;
                self.ui.view = None;
                self.ui.previews = Default::default();
                self.ui.pending.clear();
                self.ui.local.clear();
                self.ui.loaded = None;
                self.due.clear();
            }
        }
    }
    async fn process(&mut self, event: Event) -> Result<bool> {
        if matches!(event, Event::Lock) {
            self.reset();
            return Ok(true);
        }
        if let Event::Unlock(pass) = event {
            let dir = self.base.join("client/default");
            ensure!(self.sdk.is_none(), "unlocked");
            let unlocked = if Store::exists(&dir) {
                Sdk::open(&dir, &pass)?
            } else {
                Sdk::create(&dir, &pass)?
            };
            #[cfg(windows)]
            {
                self.ui.layout = Arc::new(unlocked.desktop_layout()?);
            }
            self.sdk = Some(unlocked);
            self.ui.state = "";
            self.ui.exists = true;
            return Ok(true);
        }
        let sdk = self.sdk.as_mut().context("unlock required")?;
        #[cfg(windows)]
        let instance = melody_engine::workstation::Instance::new(self.base.clone(), "default")?;
        let mut changed = true;
        match event {
            Event::Unlock(_) | Event::Lock => unreachable!(),
            #[cfg(windows)]
            Event::CloseWindow => unreachable!(),
            #[cfg(windows)]
            Event::Arrange(layout) => {
                sdk.save_desktop_layout(layout.clone())?;
                self.ui.layout = Arc::new(layout);
                changed = false;
            }
            #[cfg(windows)]
            Event::Enroll(id) => {
                instance.enroll(sdk, &id).await?;
                self.last_check = 0;
                self.ui.state = "已导入工作区 · Workspaces imported";
            }
            #[cfg(windows)]
            Event::Setup {
                projects,
                sample,
                lan,
            } => {
                let projects = if sample {
                    vec![
                        ("Alpha".into(), "sample/alpha".into()),
                        ("Beta".into(), "sample/beta".into()),
                    ]
                } else {
                    ensure!(!projects.is_empty(), "missing project");
                    projects
                        .into_iter()
                        .map(|p| {
                            (
                                p.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                                p,
                            )
                        })
                        .collect()
                };
                instance
                    .create_local(
                        sdk,
                        projects,
                        if sample {
                            "演示工作区"
                        } else {
                            "Workspace"
                        }
                        .into(),
                        sample,
                        lan,
                    )
                    .await?;
                self.ui.state = "工作站已创建 · Ready";
            }
            #[cfg(windows)]
            Event::Service(role, start) => {
                if start {
                    instance.start(role).await?
                } else {
                    instance.stop(role).await?
                }
                self.last_check = 0;
                self.ui.state = "服务状态已更新 · Service updated";
            }
            #[cfg(windows)]
            Event::Startup(role, enable) => {
                instance.autostart(role, enable)?;
                self.ui.startup = [instance.startup("server"), instance.startup("manager")];
                self.ui.state = "启动设置已更新 · Startup updated";
            }
            Event::Invite => {
                let Invitation { code, until, .. } = sdk.invite().await?;
                self.ui.invite = Some((code, until));
                self.ui.state = "";
            }
            Event::ClearInvite => self.ui.invite = None,
            Event::Pair(code) => {
                let device = match std::env::consts::OS {
                    "windows" => "Windows",
                    "android" => "Android",
                    "ios" => "iPhone",
                    _ => "Melody",
                };
                let done = sdk.begin_join(&code, device).await?;
                if done {
                    self.ui.trust_failure = false;
                    self.ui.problem = "";
                    self.ui.online = true;
                    self.ui.invite = None;
                }
                self.ui.state = if done {
                    "已连接 · Joined"
                } else {
                    "请在可信设备上核对指纹 · Verify on trusted device"
                };
            }
            Event::Cancel => {
                sdk.cancel_join();
                self.ui.state = "";
                self.ui.invite = None;
            }
            #[cfg(windows)]
            Event::Discover(project) => {
                self.ui.discovered = None;
                let threads = sdk.discover(&project).await?;
                self.ui.discovered = Some((project, threads));
                self.ui.state = "";
            }
            #[cfg(windows)]
            Event::Attach(project, card) => {
                let sid = sdk.adopt(&project, &card).await?;
                self.ui.discovered = None;
                self.ui.created = Some(sid);
                self.ui.state = "已关联原会话 · Original thread linked";
            }
            Event::Allow(request, grant) => {
                sdk.respond(&request, grant.map(|g| *g)).await?;
                self.ui.invite = None;
                self.ui.state = "已处理 · Updated";
            }
            Event::Choose(id) => {
                sdk.select(&id)?;
                self.ui.online = false;
                self.ui.trust_failure = sdk.blocked(&id);
                self.ui.problem = if self.ui.trust_failure { "Channel" } else { "" };
                self.ui.state = "";
            }
            Event::Submit(a) => {
                let local = a.may_queue() && !self.ui.online;
                let (receipt, created) = if local {
                    (sdk.enqueue(a.clone())?, None)
                } else {
                    let result = sdk.execute(a.clone()).await?;
                    (result.command, Some(result.object))
                };
                let ack_read = matches!(a, Action::Read { .. });
                if let Action::Send { session, text, .. } = a {
                    let mut saved = sdk.draft(&session)?;
                    if saved.body == text {
                        saved.body.clear();
                        saved.changed = true;
                        sdk.save_draft(&session, &saved)?;
                        self.ui.local.insert(session.clone(), saved);
                        self.due.insert(session.clone(), std::time::Instant::now());
                    }
                    self.ui.sent = Some((
                        session,
                        melody_engine::domain::checksum(text.as_bytes()),
                        receipt,
                    ));
                } else if let Action::Create { .. } | Action::OpenProject { .. } = a {
                    self.ui.created = created;
                }
                if local {
                    self.last_delivery = 0;
                    self.ui.state = "仅在本机排队 · Queued locally";
                } else {
                    self.ui.state = if ack_read {
                        ""
                    } else {
                        "执行端已签收 · Accepted"
                    };
                    sdk.sync(false).await?;
                }
            }
            Event::Load(id) => {
                let edit = sdk.draft(&id)?;
                if edit.changed {
                    self.due.insert(id.clone(), std::time::Instant::now());
                }
                self.ui.loaded = Some((id.clone(), melody_engine::domain::id()));
                self.ui.local.insert(id, edit);
            }
            Event::Draft(sid, edit) => {
                sdk.save_draft(&sid, &edit)?;
                self.due.insert(
                    sid.clone(),
                    std::time::Instant::now() + Duration::from_millis(550),
                );
                self.ui.local.insert(sid, edit);
                changed = false;
            }
            Event::CacheDays(days) => {
                self.earlier = None;
                sdk.set_days(days)?;
                self.ui.state = "本机缓存周期已更新 · Cache preference saved";
                if self.ui.online && sdk.current().is_ok() {
                    sdk.sync(true).await?;
                }
            }
            Event::Earlier => {
                self.earlier = Some(Box::pin(sdk.earlier()).await?);
                self.ui.state = "较早消息仅在本次解锁期间可用 · Loaded until lock";
                sdk.sync(false).await?;
            }
            Event::DismissRejected => {
                sdk.dismiss_rejections()?;
                self.ui.state = "";
            }
            Event::Retry => {
                self.ui.trust_failure = false;
                sdk.connection()?.disconnect();
                sdk.sync(true).await?;
                sdk.reconcile().await?;
                self.ui.online = true;
                self.ui.state = "连接已恢复 · Connected";
            }
            Event::Refresh => {
                changed = false;
                if self
                    .ui
                    .invite
                    .as_ref()
                    .is_some_and(|(_, exp)| *exp <= now())
                {
                    self.ui.invite = None;
                    changed = true;
                }
                #[cfg(windows)]
                if now() > self.last_check + 3 {
                    let running = instance.ping("manager").await;
                    let server = instance.ping("server").await;
                    let startup = [instance.startup("server"), instance.startup("manager")];
                    changed |= self.ui.manager != running
                        || self.ui.server != server
                        || self.ui.startup != startup;
                    self.ui.startup = startup;
                    self.ui.manager = running;
                    self.ui.server = server;
                    self.last_check = now();
                }
                let visible: Vec<_> = self
                    .others
                    .values()
                    .filter_map(|p| p.ui.view.as_ref().map(|v| v.id.clone()))
                    .collect();
                changed |= sdk.follow_hidden(&visible).await?;
                if sdk.joining() {
                    match sdk.poll_join().await {
                        Ok(true) => {
                            self.ui.online = true;
                            self.ui.trust_failure = false;
                            self.ui.problem = "";
                            self.ui.state = "已连接 · Joined";
                            changed = true;
                        }
                        Ok(false) => {}
                        Err(err) => {
                            let notice = if melody_engine::link::trust_error(&err) {
                                sdk.cancel_join();
                                "邀请校验失败，未加入 · Invitation rejected"
                            } else if !sdk.joining() {
                                "邀请不可用，请重新获取 · Invitation expired"
                            } else {
                                "正在重新核对邀请 · Checking invitation"
                            };
                            changed |= self.ui.state != notice;
                            self.ui.state = notice;
                        }
                    }
                }
                if sdk.current().is_ok() {
                    if self.ui.trust_failure {
                        return Ok(changed);
                    }
                    let live_before = self.ui.online;
                    let before = sdk.route();
                    let review = now() >= self.last_delivery.saturating_add(4);
                    let ready = |sdk: &Sdk, status: Delivery| {
                        sdk.current()
                            .is_ok_and(|c| c.outbox.iter().any(|q| q.status == status))
                    };
                    if !live_before && review && ready(sdk, Delivery::Local) {
                        self.last_delivery = now();
                        match sdk.stage_pending().await {
                            Ok(n) if n > 0 => {
                                self.ui.state = "Server 已暂存，等待执行端确认 · Staged";
                                return Ok(true);
                            }
                            Err(err) if melody_engine::link::trust_error(&err) => return Err(err),
                            _ => {}
                        }
                    }
                    changed |= sdk.sync(false).await?;
                    changed |= before != sdk.route();
                    if !live_before {
                        self.ui.online = true;
                        self.ui.state = "";
                        changed = true;
                    }
                    if (!live_before || review)
                        && sdk
                            .current()?
                            .outbox
                            .iter()
                            .any(|q| q.status != Delivery::Rejected)
                    {
                        self.last_delivery = now();
                        let reconciled = sdk.reconcile().await?;
                        if reconciled > 0 {
                            self.ui.state = "执行端已签收 · Accepted";
                            sdk.sync(false).await?;
                        }
                        changed = true;
                    }
                    if let Some(sid) = self
                        .due
                        .iter()
                        .find(|(_, at)| std::time::Instant::now() >= **at)
                        .map(|(id, _)| id.clone())
                    {
                        self.due.remove(&sid);
                        if let Some(edit) = self.ui.local.get_mut(&sid) {
                            if let Err(error) = sdk.publish_draft(&sid, edit).await {
                                self.due.insert(
                                    sid,
                                    std::time::Instant::now() + Duration::from_secs(5),
                                );
                                return Err(error);
                            }
                            changed = true;
                        }
                    }
                }
            }
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    async fn two_windows_keep_their_own_space_and_editor_through_sync_and_reopen() -> Result<()> {
        use melody_engine::{
            domain::{Grant, Session, id},
            layout::{Destination, Layout, Pane},
            link::Link,
        };
        let root = tempfile::tempdir()?;
        let mut task = Worker::new(root.path().into());
        let secret = Zeroizing::new(id());
        task.process(Event::Unlock(secret.clone())).await?;
        let mut tabs = vec![];
        for name in ["First", "Second"] {
            let sdk = task.sdk.as_mut().unwrap();
            let mut view = View::empty(name);
            view.devices
                .insert(sdk.id(), Grant::owner(sdk.id(), "Fixture".into()));
            let project = view.project(name, "workspace");
            let mut s = Session::new(&project, "local", "Example", now());
            s.id = "same".into();
            view.sessions.insert(s.id.clone(), s);
            tabs.push(Destination::session(&view.id, "same"));
            sdk.trust_local(
                Link {
                    space: view.id.clone(),
                    peer: sdk.device.public().clone(),
                    mailbox: id(),
                    ipc: None,
                    lan: None,
                    server: None,
                },
                view,
            )?;
        }
        task.project_all();
        let mut layout = Layout::default();
        for (slot, key) in tabs.iter().enumerate() {
            task.activate(slot as u64);
            task.process(Event::Choose(key.space.clone())).await?;
            task.project_all();
            let mut edit = Edit::empty(&task.ui.view.as_ref().unwrap().sessions["same"]);
            edit.body = format!("editor {slot}");
            edit.changed = true;
            task.process(Event::Draft("same".into(), edit)).await?;
            let mut pane = Pane::new(slot as u8);
            pane.tabs = tabs.clone();
            pane.active = Some(key.clone());
            pane.positions.push((key.clone(), slot + 3));
            layout.windows.push(pane);
        }
        task.process(Event::Arrange(layout.clone())).await?;
        for slot in [1, 0, 1, 0] {
            task.activate(slot);
            task.project_all();
            let key = &tabs[slot as usize];
            assert_eq!(task.ui.view.as_ref().unwrap().id, key.space);
            assert_eq!(task.ui.local["same"].body, format!("editor {slot}"));
            assert_eq!(
                task.sdk.as_ref().unwrap().draft("same")?.body,
                format!("editor {slot}")
            );
        }
        let (bus, events, cancelled) = Bus::channel(task.ui.clone());
        bus.publish(0, &task);
        let days = task.sdk.as_ref().unwrap().days();
        let first = bus.snapshot();
        let second = bus.frame(1);
        let update = |state: &Snapshot, body: &str| {
            let mut edit = Edit::empty(&state.view.as_ref().unwrap().sessions["same"]);
            edit.body = body.into();
            edit.changed = true;
            Event::Draft("same".into(), edit)
        };
        layout.windows[0].sidebar = 345;
        bus.send(0, &first, Event::Arrange(layout.clone()));
        bus.send(0, &first, update(&first, "last input"));
        bus.send(1, &second, update(&second, "secondary input"));
        bus.send(1, &first, update(&first, "wrong window"));
        bus.send(
            0,
            &first,
            Event::Submit(Action::Read {
                session: "same".into(),
                seq: 1,
            }),
        );
        bus.send(0, &first, Event::CacheDays(days + 1));
        let (sent, done) = std::sync::mpsc::sync_channel(1);
        bus.retire(Some(sent));
        bus.send(0, &first, update(&first, "stale"));
        assert!(!bus.snapshot().unlocked && bus.frame(1).view.is_none());
        tokio::select! {
            _=bus.run(task, events, cancelled)=>anyhow::bail!("worker stopped"),
            saved=tokio::task::spawn_blocking(move || done.recv_timeout(Duration::from_secs(2)))=>ensure!(saved??),
        }
        assert!(!bus.snapshot().unlocked && bus.frame(1).view.is_none());
        let mut task = Worker::new(root.path().into());
        task.process(Event::Unlock(secret)).await?;
        let sdk = task.sdk.as_mut().unwrap();
        assert_eq!(sdk.days(), days);
        for (tab, expected) in tabs.iter().zip(["last input", "secondary input"]) {
            sdk.focus(&tab.space)?;
            assert_eq!(sdk.draft("same")?.body, expected);
            assert!(sdk.current()?.outbox.is_empty());
        }
        assert_eq!(*task.ui.layout, layout);
        task.sdk
            .as_mut()
            .unwrap()
            .book
            .spaces
            .remove(&tabs[1].space);
        let restored = task.sdk.as_ref().unwrap().desktop_layout()?;
        assert!(restored.windows.iter().all(|w| w.tabs == [tabs[0].clone()]));
        assert!(restored.windows[1].positions.is_empty());
        Ok(())
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn quit_keeps_the_screen_locked_if_a_local_write_fails() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut task = Worker::new(root.path().into());
        task.process(Event::Unlock(Zeroizing::new(melody_engine::domain::id())))
            .await?;
        task.project_all();
        let (bus, events, cancelled) = Bus::channel(task.ui.clone());
        let edit = Edit {
            body: "discarded".into(),
            target: Default::default(),
            changed: true,
        };
        bus.send(0, &bus.snapshot(), Event::Draft("missing".into(), edit));
        let bus = Arc::new(bus);
        let close = bus.clone();
        let on_quit = tokio::task::spawn_blocking(move || close.prepare_quit());
        tokio::select! {
            _=bus.run(task,events,cancelled)=>anyhow::bail!("worker stopped"),
            result=on_quit=>ensure!(!result?),
        }
        let locked = bus.snapshot();
        assert!(!locked.unlocked && locked.view.is_none() && locked.local.is_empty());
        assert!(locked.state.contains("not be saved"));
        Ok(())
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn wrong_master_password_stays_locked_without_reporting_a_remote_trust_failure()
    -> Result<()> {
        let root = tempfile::tempdir()?;
        let password = Zeroizing::new(melody_engine::domain::id());
        let mut task = Worker::new(root.path().into());
        task.process(Event::Unlock(password.clone())).await?;
        task.reset();
        let (bus, events, cancelled) = Bus::channel(task.ui.clone());
        let send = |secret| bus.send(0, &bus.snapshot(), Event::Unlock(secret));
        send(Zeroizing::new(melody_engine::domain::id()));
        let exercise = async {
            loop {
                let blocked = bus.snapshot();
                if !blocked.busy && !blocked.state.is_empty() {
                    assert!(blocked.exists && !blocked.unlocked);
                    assert!(!blocked.trust_failure);
                    assert!(blocked.state.ends_with("Check password"));
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            send(password);
            while !bus.snapshot().unlocked {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(!bus.snapshot().trust_failure);
        };
        tokio::select! {
            _ = bus.run(task, events, cancelled) => anyhow::bail!("worker stopped"),
            result = tokio::time::timeout(Duration::from_secs(25), exercise) => result?,
        }
        Ok(())
    }
    #[test]
    fn locking_during_setup_preserves_the_vault_state_and_discards_pending_work() {
        for exists in [false, true] {
            let (bus, _, _) = Bus::channel(Snapshot {
                exists,
                busy: true,
                ..Default::default()
            });
            let before = bus.snapshot();
            bus.lock();
            let locked = bus.snapshot();
            assert_eq!(locked.exists, exists);
            assert!(!locked.unlocked && !locked.busy);
            assert_ne!(locked.generation, before.generation);
        }
    }
    #[test]
    fn pending_ui_actions_are_bound_to_the_rendered_generation_and_space() {
        let v = View::empty("Example");
        let key = v.id.clone();
        let snapshot = Snapshot {
            generation: 2,
            view: Some(Arc::new(v)),
            ..Default::default()
        };
        let queued = QueuedEvent::for_view(&snapshot, Event::Invite);
        assert!(!queued.local_write());
        assert!(!QueuedEvent::for_view(&snapshot, Event::Retry).local_write());
        assert!(
            !QueuedEvent::for_view(
                &snapshot,
                Event::Allow(
                    Candidate {
                        id: String::new(),
                        name: String::new(),
                        request: String::new(),
                        expires: 0
                    },
                    None
                )
            )
            .local_write()
        );
        assert!(queued.current(2, Some(&key)));
        assert!(!queued.current(3, Some(&key)));
        assert!(!queued.current(2, None));
        assert!(!queued.current(2, Some("another")));
        assert!(!QueuedEvent::system(2, Event::Refresh).current(3, Some(&key)));
        assert!(QueuedEvent::system(3, Event::Lock).current(3, Some("another")));
    }
}

#[cfg(all(windows, test))]
mod stream;
