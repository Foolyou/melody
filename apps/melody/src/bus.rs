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
    ConfirmJoin(String),
    Search(Zeroizing<String>),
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
    CheckReceipts,
    DismissRejected,
    CacheDays(u64),
    Earlier,
    Submit(Action),
    QueueMessage(Action),
    Draft(String, Edit),
    Load(String),
    #[cfg(windows)]
    Inspect(String),
    #[cfg(windows)]
    Manual(String, Zeroizing<String>, Zeroizing<String>),
    #[cfg(windows)]
    Enroll(String, Vec<bool>),
    #[cfg(windows)]
    ClearEnrollment,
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
    Compare(Option<melody_engine::layout::Destination>),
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
    pub updated: u64,
    pub excerpt: String,
}

#[derive(Clone, Default)]
pub struct Connection {
    pub origin: melody_engine::sdk::Origin,
    pub server: String,
    pub fingerprint: String,
    pub peer: String,
    pub machine: String,
    pub platform: String,
    pub local: bool,
    pub syncing: bool,
    pub last_seen: u64,
}

pub(super) fn decision_record(
    m: &melody_engine::domain::Message,
    book: &View,
    device: &str,
) -> Option<(bool, bool)> {
    if m.author != melody_engine::domain::Author::System
        || m.device.is_empty()
        || book.nodes.contains_key(&m.device)
    {
        return None;
    }
    let allowed = match m.body.split_once(" · ")?.0 {
        "Approved once" => true,
        "Denied" => false,
        _ => return None,
    };
    Some((allowed, m.device == device))
}

#[derive(Clone)]
pub struct SessionLabel {
    pub name: String,
    project: String,
    pub state: melody_engine::domain::State,
}
impl From<&melody_engine::domain::Session> for SessionLabel {
    fn from(session: &melody_engine::domain::Session) -> Self {
        Self {
            name: session.title.clone(),
            project: session.project.clone(),
            state: session.state,
        }
    }
}

#[derive(Clone, Default)]
pub struct Space {
    pub id: String,
    pub label: String,
    pub trusted: bool,
    pub verified: bool,
    pub connection: Connection,
    pub waiting: Vec<Waiting>,
    pub recent: Vec<Waiting>,
    pub requests: usize,
    pub projects: BTreeMap<String, String>,
    pub titles: BTreeMap<String, SessionLabel>,
}
impl Space {
    pub fn project_for(&self, item: &SessionLabel) -> &str {
        self.projects.get(&item.project).map_or("", String::as_str)
    }
    pub fn count(&self) -> usize {
        self.waiting.len() + self.requests
    }
}
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum DecisionState {
    Accepted,
    Unknown,
    Rejected,
}

#[derive(Default, Clone)]
pub struct Snapshot {
    #[cfg(windows)]
    pub layout: Arc<melody_engine::layout::Layout>,
    #[cfg(windows)]
    pub comparison: Option<Arc<super::comparison::ReadOnly>>,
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
    pub review: Option<melody_engine::sdk::JoinPreview>,
    pub search: Option<(String, Vec<melody_engine::layout::Destination>)>,
    pub syncing: bool,
    #[cfg(windows)]
    pub enrollment: Option<melody_engine::workstation::EnrollmentPreview>,
    #[cfg(windows)]
    pub enrolled: Vec<melody_engine::workstation::EnrollmentOutcome>,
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
    pub decisions: BTreeMap<String, DecisionState>,
    pub receipts: Arc<Vec<melody_engine::sdk::DecisionReceipt>>,
    pub sending: BTreeMap<String, Delivery>,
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
    pub fn preview(state: Snapshot) -> &'static Bus {
        Self::preview_events(state).0
    }
    #[cfg(all(test, windows))]
    pub fn preview_events(mut state: Snapshot) -> (&'static Bus, impl Fn() -> Vec<Event>) {
        state.unlocked = true;
        state.exists = true;
        let (bus, rx, _) = Self::channel(state);
        let receiver = Mutex::new(rx);
        (Box::leak(Box::new(bus)), move || {
            let mut rx = receiver.lock().unwrap();
            let mut items = vec![];
            while let Ok(q) = rx.try_recv() {
                items.push(q.event);
            }
            items
        })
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
            let pairing = matches!(event, Event::Pair(_) | Event::ConfirmJoin(_));
            #[cfg(windows)]
            let reviewing = matches!(
                event,
                Event::Inspect(_) | Event::Manual(..) | Event::Enroll(..)
            );
            #[cfg(not(windows))]
            let reviewing = false;
            let searching = matches!(event, Event::Search(_));
            let unlocking = matches!(event, Event::Unlock(_));
            let quiet = local || refresh || searching || matches!(event, Event::Load(_));
            #[cfg(windows)]
            let quiet = quiet || matches!(event, Event::Compare(_));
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
                    let invalid = !pairing && !reviewing && failed_trust;
                    if pairing
                        && task.join_owner == Some(slot)
                        && let Some(sdk) = task.sdk.as_mut()
                    {
                        task.join_owner = None;
                        sdk.cancel_join();
                    }
                    let status = match reason.as_str() {
                        _ if pairing && failed_trust => {
                            "邀请校验失败，未加入 · Invitation rejected"
                        }
                        _ if reviewing && failed_trust => {
                            "接入材料身份校验失败 · Could not verify new credentials"
                        }
                        _ if invalid => "身份或记录异常，已阻断 · Trust check failed",
                        "server address mismatch" => {
                            "服务器地址与凭据不一致，未连接 · Server address does not match credentials"
                        }
                        "invalid server material" => {
                            "无法读取服务器凭据 · Invalid server credentials"
                        }
                        "invalid manager link" | "invalid enrollment" => {
                            "请核对执行端连接材料 · Check Manager credentials"
                        }
                        "enrollment expired" => {
                            "导入已过期，请重新核对 · Review the configuration again"
                        }
                        "already joined" => "此工作区已接入 · Already connected",
                        "invitation already in progress" => {
                            "请先完成或取消正在处理的邀请 · Another invitation is in progress"
                        }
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
                        "invalid invitation" => "邀请码无效，请核对后重试 · Invalid invitation",
                        "invitation unavailable" => {
                            "邀请不可用，请重新获取 · Invitation unavailable"
                        }
                        "invitation expired" => "邀请已过期，请重新获取 · Invitation expired",
                        "decision pending" => {
                            "此请求已提交，请先核对回执 · Check the pending receipt"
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
                    let changed = task.ui.state != status || task.ui.online || task.ui.syncing;
                    task.ui.state = status;
                    if invalid {
                        task.ui.trust_failure = true;
                        task.ui.problem = trust_problem(&err);
                    }
                    if refresh || invalid {
                        task.ui.syncing = false;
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
    #[cfg(windows)]
    proposal: Option<(u64, melody_engine::workstation::PreparedEnrollment)>,
    join_owner: Option<u64>,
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
            #[cfg(windows)]
            proposal: None,
            join_owner: None,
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
        if self
            .proposal
            .as_ref()
            .is_some_and(|(owner, _)| *owner == id)
        {
            self.proposal = None;
        }
        if self.join_owner == Some(id) {
            self.join_owner = None;
            if let Some(sdk) = self.sdk.as_mut() {
                sdk.cancel_join();
            }
        }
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
                #[cfg(windows)]
                comparison: None,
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
                self.ui.decisions.clear();
                self.ui.receipts = Default::default();
                self.ui.sending.clear();
                self.ui.sent = None;
                self.due.clear();
                self.last_delivery = 0;
                #[cfg(windows)]
                {
                    self.ui.discovered = None;
                    self.ui.comparison = None;
                }
            }
            self.ui.unlocked = true;
            self.ui.access_until = sdk.access_until();
            self.ui.cache_days = sdk.days();
            self.ui.exists = true;
            self.ui.device = sdk.id();
            self.ui.waiting = self.join_owner == Some(self.front) && sdk.joining();
            self.ui.review = sdk
                .invitation_preview()
                .filter(|_| self.join_owner == Some(self.front))
                .cloned();
            #[cfg(windows)]
            if self.ui.enrolled.is_empty() {
                self.ui.enrollment = self
                    .proposal
                    .as_ref()
                    .filter(|(owner, _)| *owner == self.front)
                    .map(|(_, plan)| plan.preview.clone());
            }
            self.ui.route = sdk.route();
            self.ui.spaces = sdk
                .book
                .spaces
                .values()
                .filter_map(|cache| {
                    let v = &cache.view;
                    let permission = v.grant(&self.ui.device, now()).ok()?;
                    let active = v.id == sdk.book.selected;
                    let visible = self
                        .others
                        .values()
                        .map(|other| &other.ui)
                        .find(|other| other.view.as_ref().is_some_and(|view| view.id == v.id));
                    let trusted = !sdk.blocked(&v.id)
                        && (!active || !self.ui.trust_failure)
                        && !visible.is_some_and(|other| other.trust_failure);
                    let live = if active {
                        (!self.ui.syncing).then_some(self.ui.online)
                    } else if let Some(other) = visible {
                        (!other.syncing).then_some(other.online)
                    } else {
                        sdk.background_status(&v.id)
                    };
                    let verified = trusted && live == Some(true);
                    let endpoint = cache.link.server.as_ref().or(cache.link.lan.as_ref());
                    let peer = cache.link.peer.id();
                    let machine = v.nodes.get(&peer);
                    let connection = Connection {
                        origin: cache.origin,
                        server: endpoint.map(|e| e.address.clone()).unwrap_or_default(),
                        fingerprint: endpoint
                            .and_then(|e| melody_engine::transport::un64(&e.certificate).ok())
                            .map(melody_engine::transport::digest)
                            .unwrap_or_default(),
                        machine: machine.map(|n| n.name.clone()).unwrap_or_default(),
                        platform: machine.map(|n| n.platform.clone()).unwrap_or_default(),
                        local: cache.link.ipc.is_some(),
                        peer,
                        syncing: trusted && live.is_none(),
                        last_seen: cache.last_verified,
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
                    let (waiting, recent) = v
                        .ordered(false)
                        .into_iter()
                        .filter(|s| {
                            permission.allows(s)
                                && (s.state.waiting()
                                    || s.messages
                                        .iter()
                                        .rev()
                                        .find_map(|m| {
                                            if decision_record(m, v, &self.ui.device).is_some() {
                                                return Some(true);
                                            }
                                            (m.author == melody_engine::domain::Author::User)
                                                .then_some(m.device == "client")
                                        })
                                        .unwrap_or(false))
                        })
                        .filter_map(|s| {
                            let text = s
                                .approval
                                .as_ref()
                                .map(|ap| ap.action.as_str())
                                .or_else(|| s.messages.last().map(|m| m.body.as_str()))
                                .unwrap_or_default();
                            Some(Waiting {
                                id: s.id.clone(),
                                title: s.title.clone(),
                                state: s.state,
                                project: v.projects.get(&s.project)?.name.clone(),
                                node: v.nodes.get(&s.node)?.name.clone(),
                                updated: s.updated,
                                excerpt: text.chars().take(112).collect(),
                            })
                        })
                        .partition::<Vec<_>, _>(|row| row.state.waiting());
                    let titles = v
                        .sessions
                        .values()
                        .filter(|s| permission.allows(s))
                        .map(|s| (s.id.clone(), SessionLabel::from(s)))
                        .collect();
                    let projects = v
                        .projects
                        .values()
                        .filter(|p| permission.may_project(&p.id))
                        .map(|p| (p.id.clone(), p.name.clone()))
                        .collect();
                    Some(Space {
                        connection,
                        projects,
                        id: v.id.clone(),
                        label,
                        trusted,
                        verified,
                        waiting,
                        recent: recent.into_iter().take(100).collect(),
                        titles,
                        requests: if permission.admin() {
                            cache.pending.len()
                        } else {
                            0
                        },
                    })
                })
                .collect();
            #[cfg(windows)]
            if let Some(old) = &self.ui.comparison {
                self.ui.comparison = super::comparison::load(sdk, &old.target, Some(old));
            }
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
                if self.ui.receipts.len() != c.decisions.len()
                    || !self
                        .ui
                        .receipts
                        .iter()
                        .zip(&c.decisions)
                        .all(|(a, b)| a.receipt.command == b.receipt.command)
                {
                    self.ui.receipts = Arc::new(c.decisions.clone());
                }
                self.ui.decisions.retain(|id, status| {
                    *status == DecisionState::Accepted
                        && c.view
                            .sessions
                            .values()
                            .any(|s| s.approval.as_ref().is_some_and(|ap| ap.id == *id))
                });
                self.ui.sending.clear();
                for item in &c.outbox {
                    match &item.cmd.action {
                        Action::Decide { approval, .. } => {
                            self.ui.decisions.insert(
                                approval.clone(),
                                if item.status == Delivery::Rejected {
                                    DecisionState::Rejected
                                } else {
                                    DecisionState::Unknown
                                },
                            );
                        }
                        Action::Send { session, .. } => {
                            self.ui.sending.insert(session.clone(), item.status);
                        }
                        _ => {}
                    }
                }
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
            self.ui.syncing = self.sdk.as_ref().is_some_and(|sdk| sdk.current().is_ok());
            self.ui.exists = true;
            return Ok(true);
        }
        let sdk = self.sdk.as_mut().context("unlock required")?;
        #[cfg(windows)]
        let instance = melody_engine::workstation::Instance::new(self.base.clone(), "default")?;
        let mut changed = true;
        let explicitly_queued = matches!(event, Event::QueueMessage(_));
        match event {
            Event::Unlock(_) | Event::Lock => unreachable!(),
            #[cfg(windows)]
            Event::CloseWindow => unreachable!(),
            #[cfg(windows)]
            Event::Compare(target) => {
                self.ui.comparison =
                    target.and_then(|key| super::comparison::load(sdk, &key, None));
            }
            #[cfg(windows)]
            Event::Arrange(layout) => {
                sdk.save_desktop_layout(layout.clone())?;
                self.ui.layout = Arc::new(layout);
                changed = false;
            }
            #[cfg(windows)]
            Event::Inspect(id) => {
                ensure!(self.proposal.is_none(), "enrollment in progress");
                let proposal = instance.review_enrollment(sdk, &id).await?;
                self.ui.enrolled.clear();
                self.proposal = Some((self.front, proposal));
                self.ui.state = "";
            }
            #[cfg(windows)]
            Event::Manual(address, endpoint, link) => {
                ensure!(self.proposal.is_none(), "enrollment in progress");
                let proposal = instance.manual_enrollment(sdk, &address, &endpoint, &link)?;
                self.ui.enrolled.clear();
                self.proposal = Some((self.front, proposal));
                self.ui.state = "";
            }
            #[cfg(windows)]
            Event::Enroll(id, selected) => {
                ensure!(
                    self.proposal
                        .as_ref()
                        .is_some_and(|(owner, plan)| *owner == self.front && plan.preview.id == id),
                    "enrollment expired"
                );
                let (_, plan) = self.proposal.take().context("enrollment expired")?;
                let had_workspace = sdk.current().is_ok();
                self.ui.enrolled = instance.apply_enrollment(sdk, plan, &id, &selected).await?;
                if !had_workspace && sdk.current().is_ok() {
                    self.ui.syncing = true;
                }
                self.last_check = 0;
                self.ui.state = "";
            }
            #[cfg(windows)]
            Event::ClearEnrollment => {
                if self
                    .proposal
                    .as_ref()
                    .is_some_and(|(owner, _)| *owner == self.front)
                {
                    self.proposal = None;
                }
                self.ui.enrolled.clear();
                self.ui.enrollment = None;
                self.ui.state = "";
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
                sdk.inspect_invitation(&code, device).await?;
                self.join_owner = Some(self.front);
                self.ui.state = "";
            }
            Event::ConfirmJoin(id) => {
                ensure!(self.join_owner == Some(self.front), "invalid invitation");
                let done = sdk.confirm_join(&id).await?;
                if done {
                    self.join_owner = None;
                    self.ui.syncing = false;
                }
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
                if self.join_owner == Some(self.front) {
                    sdk.cancel_join();
                    self.join_owner = None;
                }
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
                self.ui.syncing = !self.ui.trust_failure;
                self.ui.problem = if self.ui.trust_failure { "Channel" } else { "" };
                self.ui.state = "";
            }
            Event::Submit(a) | Event::QueueMessage(a) => {
                if let Action::Decide {
                    session,
                    approval,
                    fingerprint,
                    ..
                } = &a
                {
                    let view = &sdk.current()?.view;
                    ensure!(
                        self.ui.online
                            && !self.ui.trust_failure
                            && !self.ui.syncing
                            && !self.ui.decisions.contains_key(approval)
                            && view
                                .sessions
                                .get(session)
                                .and_then(|s| s.pending_approval(view.epoch, now()))
                                .is_some_and(
                                    |ap| ap.id == *approval && ap.fingerprint() == *fingerprint
                                ),
                        "operation rejected; refresh before retry"
                    );
                }
                if let Action::Send { session, .. } = &a {
                    ensure!(
                        !self.ui.trust_failure
                            && !self.ui.syncing
                            && (self.ui.online || explicitly_queued)
                            && !self
                                .ui
                                .sending
                                .get(session)
                                .is_some_and(|s| *s == Delivery::Unconfirmed),
                        "operation rejected; refresh before retry"
                    );
                }
                let local = a.may_queue() && (!self.ui.online || explicitly_queued);
                let (receipt, created) = if local {
                    (sdk.enqueue(a.clone())?, None)
                } else {
                    let result = sdk.execute(a.clone()).await?;
                    (result.command, Some(result.object))
                };
                if let Action::Decide { approval, .. } = &a {
                    self.ui
                        .decisions
                        .insert(approval.clone(), DecisionState::Accepted);
                }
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
            Event::Search(query) => {
                use melody_engine::layout::Destination;
                let mut results = Vec::new();
                let device = sdk.id();
                let term = query.trim().to_lowercase();
                if !term.is_empty() {
                    for cache in sdk.book.spaces.values() {
                        let view = self
                            .ui
                            .view
                            .as_deref()
                            .filter(|v| {
                                v.id == cache.view.id
                                    && v.epoch == cache.view.epoch
                                    && v.revision == cache.view.revision
                            })
                            .unwrap_or(&cache.view);
                        let Ok(grant) = cache.view.grant(&device, now()) else {
                            continue;
                        };
                        for row in view.sessions.values().filter(|s| grant.allows(s)) {
                            if row.title.to_lowercase().contains(&term)
                                || view
                                    .projects
                                    .get(&row.project)
                                    .is_some_and(|p| p.name.to_lowercase().contains(&term))
                                || row
                                    .messages
                                    .iter()
                                    .any(|m| m.body.to_lowercase().contains(&term))
                            {
                                results.push((
                                    std::cmp::Reverse(row.updated),
                                    Destination::session(&view.id, &row.id),
                                ));
                            }
                        }
                    }
                }
                results.sort_unstable();
                self.ui.search = Some((
                    melody_engine::domain::checksum(query.as_bytes()),
                    results.into_iter().take(100).map(|(_, d)| d).collect(),
                ));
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
            Event::CheckReceipts => {
                ensure!(
                    !self.ui.trust_failure && !sdk.blocked(&sdk.book.selected),
                    "trust check failed"
                );
                sdk.check_receipts().await?;
                sdk.sync(false).await?;
                self.ui.state = if sdk
                    .current()?
                    .outbox
                    .iter()
                    .any(|q| q.status == Delivery::Unconfirmed)
                {
                    "仍在等待原请求的回执 · Still waiting for confirmation"
                } else {
                    "已重新核对，未重复发送 · Checked without resending"
                };
            }
            Event::Retry => {
                sdk.connection()?.disconnect();
                sdk.sync(true).await?;
                sdk.reconcile().await?;
                self.ui.online = true;
                self.ui.syncing = false;
                self.ui.trust_failure = false;
                self.ui.problem = "";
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
                #[cfg(windows)]
                if self
                    .proposal
                    .as_ref()
                    .is_some_and(|(_, plan)| plan.preview.expires <= now())
                {
                    self.proposal = None;
                    self.ui.state = "导入已过期，请重新核对 · Review the configuration again";
                    changed = true;
                }
                if sdk.invitation_preview().is_some_and(|p| p.expires <= now()) {
                    sdk.cancel_join();
                    self.join_owner = None;
                    self.ui.state = "邀请已过期，请重新获取 · Invitation expired";
                    changed = true;
                }
                if sdk.joining() && self.join_owner == Some(self.front) {
                    match sdk.poll_join().await {
                        Ok(true) => {
                            self.join_owner = None;
                            self.ui.syncing = false;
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
                                "邀请不可用，请重新获取 · Invitation unavailable"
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
                    if !live_before || self.ui.syncing {
                        self.ui.syncing = false;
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
            view.nodes.insert(
                "local".into(),
                melody_engine::domain::Node {
                    id: "local".into(),
                    name: name.into(),
                    platform: "Windows".into(),
                    available: true,
                    preferred: true,
                    last_seen: now(),
                    capabilities: Default::default(),
                    resources: Default::default(),
                    agent_issue: None,
                },
            );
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
            let remote = &tabs[1 - slot];
            task.process(Event::Compare(Some(remote.clone()))).await?;
            task.project_all();
            assert_eq!(&task.ui.comparison.as_ref().unwrap().target, remote);
            assert_eq!(&task.sdk.as_ref().unwrap().book.selected, &key.space);
            pane.split = Some(remote.clone());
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
