use anyhow::{Context, Result, ensure};
use melody_engine::{
    domain::{Action, Role, View},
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
    Allow(String, Role, bool),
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
    Setup {
        projects: Vec<PathBuf>,
        sample: bool,
        lan: bool,
    },
    #[cfg(windows)]
    Service(&'static str, bool),
    #[cfg(windows)]
    Startup(&'static str, bool),
    Refresh,
}
#[derive(Default, Clone)]
pub struct Snapshot {
    pub revision: u64,
    pub exists: bool,
    pub unlocked: bool,
    access_until: Option<u64>,
    pub busy: bool,
    pub online: bool,
    pub synced: u64,
    pub state: &'static str,
    pub route: String,
    pub view: Option<Arc<View>>,
    pub spaces: Vec<(String, String, usize)>,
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
    pub local: BTreeMap<String, Edit>,
    pub loaded: Option<(String, String)>,
    pub sent: Option<(String, String, String)>,
    pub created: Option<String>,
}
pub struct Bus {
    view: Mutex<Arc<Snapshot>>,
    queue: UnboundedSender<(u64, Event)>,
    epoch: AtomicU64,
    active: AtomicU64,
    cancel: tokio::sync::watch::Sender<u64>,
}
impl Bus {
    pub fn init(base: PathBuf) -> &'static Self {
        static INSTANCE: OnceLock<Bus> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let (tx, mut rx) = unbounded_channel::<(u64, Event)>();
            let mut task = Worker::new(base);
            let initial = task.ui.clone();
            let (cancel,mut cancelled)=tokio::sync::watch::channel(0u64);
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
                        tokio::spawn(async {
                            let mut timer=tokio::time::interval(Duration::from_millis(300));
                            loop{
                                timer.tick().await;
                                if let Some(bus)=INSTANCE.get() {
                                    let s=bus.snapshot();
                                    if s.unlocked && (s.access_until.is_some_and(|t|t<=now()) || crate::privacy::screen_locked()){
                                        bus.send(Event::Lock);
                                    }
                                }
                            }
                        });
                        let mut epoch = 0;
                        let mut next_refresh=tokio::time::Instant::now();
                        loop {
                            let event = tokio::select! {
                                biased;
                                msg=rx.recv()=>msg,
                                _=tokio::time::sleep_until(next_refresh)=>Some((epoch,Event::Refresh))
                            };
                            let Some((generation, event)) = event else {
                                break;
                            };
                            let Some(bus) = INSTANCE.get() else { continue };
                            if generation != bus.epoch.load(Ordering::Acquire) {
                                continue;
                            }
                            if generation != epoch {
                                task.reset();
                                epoch = generation;
                            }
                            if matches!(event, Event::Refresh) {
                                let running=task.ui.online && task.ui.view.as_ref().is_some_and(|v|v.sessions.values().any(|s|matches!(s.state,melody_engine::domain::State::Running | melody_engine::domain::State::Queued)));
                                next_refresh=tokio::time::Instant::now()+Duration::from_millis(if running{22}else{300});
                                if task.sdk.is_none(){ continue; }
                            }
                            let refresh = matches!(event, Event::Refresh);
                            let quiet = matches!(
                                event,
                                Event::Refresh | Event::Draft(..) | Event::Load(..)
                            );
                            if !quiet {
                                task.ui.busy = true;
                                bus.publish(epoch, &mut task.ui);
                            }
                            if *cancelled.borrow_and_update()!=epoch {task.reset();continue;}
                            let result=tokio::select!{
                                biased;
                                _=cancelled.changed()=>{task.reset();continue;}
                                outcome=task.process(event)=>outcome,
                            };
                            if epoch != bus.epoch.load(Ordering::Acquire) {
                                task.reset();
                                continue;
                            }
                            task.ui.busy = false;
                            let changed = match result {
                                Ok(v) => v,
                                Err(err) => {
                                    if err.to_string()=="device authorization unavailable" {
                                        bus.send(Event::Lock);
                                        continue;
                                    }
                                    let invalid = melody_engine::link::trust_error(&err);
                                    let status = match err.to_string().as_str() {
                                        _ if invalid => "身份或记录异常，已阻断 · Trust check failed",
                                        "incorrect password or damaged database"
                                        | "unlock required" => {
                                            "请检查主密码和本机数据 · Check password"
                                        }
                                        "use at least ten characters" => {
                                            "主密码至少 10 个字符 · Use 10 or more characters"
                                        }
                                        "history unavailable" | "cannot link history" => "请核对本机 Codex 登录和会话版本 · Check Codex or refresh the list",
                                        "missing project" => "找不到项目目录 · Folder not found",
                                        "invitation unavailable"
                                        | "invitation expired"
                                        | "invalid invitation" => {
                                            "邀请不可用，请重新获取 · Invitation expired"
                                        }
                                        "operation rejected; refresh before retry" => {
                                            "目标或授权已变，已保留原输入 · Refresh required"
                                        }
                                        "untrusted checkpoint" | "manager identity mismatch" => {
                                            "身份或记录异常，已阻断 · Trust check failed"
                                        }
                                        "service did not start" => {
                                            "服务未启动，请检查端口和权限 · Start failed"
                                        }
                                        "private network unavailable" => {
                                            "未找到局域网 · LAN unavailable"
                                        }
                                        "server confirmation unavailable" => {
                                            "Server 离线，敏感操作已阻止 · Server offline"
                                        }
                                        "already initialized" => {
                                            "已有同名实例 · Instance already exists"
                                        }
                                        _ if refresh => "连接中断，正在核对 · Reconnecting",
                                        _ => "操作待核对，请检查连接与权限 · Check connection",
                                    };
                                    let changed = task.ui.state != status || task.ui.online;
                                    task.ui.state = status;
                                    if invalid { task.ui.trust_failure = true; }
                                    if refresh || invalid {
                                        task.ui.online = false;
                                    }
                                    changed
                                }
                            };
                            if task.sdk.as_ref().and_then(|sdk|sdk.access_until()).is_some_and(|deadline|deadline<=now()) {bus.send(Event::Lock);continue;}
                            if changed || !quiet {
                                task.project();
                                bus.publish(epoch, &mut task.ui);
                            }
                        }
                    });
                })
                .expect("SDK worker");
            Self {
                view: Mutex::new(Arc::new(initial)),
                queue: tx,
                epoch: AtomicU64::new(0),
                active: AtomicU64::new(now()),
                cancel,
            }
        })
    }
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.view.lock().unwrap().clone()
    }
    fn publish(&self, epoch: u64, model: &mut Snapshot) {
        let mut old = self.view.lock().unwrap();
        if self.epoch.load(Ordering::Acquire) == epoch {
            model.revision = old.revision + 1;
            *old = Arc::new(model.clone());
        }
    }
    pub fn send(&self, event: Event) {
        self.touch();
        if matches!(event, Event::Lock) {
            let epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
            self.cancel.send_replace(epoch);
            self.publish(
                epoch,
                &mut Snapshot {
                    exists: true,
                    ..Default::default()
                },
            );
            let _ = self.queue.send((epoch, Event::Lock));
            return;
        }
        let _ = self.queue.send((self.epoch.load(Ordering::Acquire), event));
    }
    pub fn touch(&self) {
        self.active.store(now(), Ordering::Release)
    }
    pub fn idle(&self) -> u64 {
        now().saturating_sub(self.active.load(Ordering::Acquire))
    }
}

struct Worker {
    sdk: Option<Sdk>,
    ui: Snapshot,
    base: PathBuf,
    #[cfg(windows)]
    last_check: u64,
    slow_tick: u64,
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
            sdk: None,
            ui,
            base,
            #[cfg(windows)]
            last_check: 0,
            slow_tick: 0,
            last_delivery: 0,
            earlier: None,
            due: BTreeMap::new(),
        }
    }
    fn reset(&mut self) {
        *self = Self::new(self.base.clone());
    }
    fn project(&mut self) {
        if let Some(sdk) = self.sdk.as_ref() {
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
                .map(|c| {
                    (
                        c.view.id.clone(),
                        c.view.name.clone(),
                        c.view.ordered(true).len(),
                    )
                })
                .collect();
            if let Ok(c) = sdk.current() {
                let mut display = c.view.clone();
                self.ui.partial = c.history_from > 0;
                self.earlier = self
                    .earlier
                    .take()
                    .filter(|v| v.id == display.id && v.epoch == display.epoch && self.ui.partial);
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
            self.sdk = Some(if Store::exists(&dir) {
                Sdk::open(&dir, &pass)?
            } else {
                Sdk::create(&dir, &pass)?
            });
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
                let done = sdk
                    .begin_join(&code, if cfg!(windows) { "Windows" } else { "Android" })
                    .await?;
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
            Event::Allow(device, role, yes) => {
                sdk.authorize(&device, role, yes).await?;
                self.ui.invite = None;
                self.ui.state = "已处理 · Updated";
            }
            Event::Choose(id) => {
                self.earlier = None;
                sdk.select(&id)?;
                #[cfg(windows)]
                {
                    self.ui.discovered = None;
                }
                self.ui.invite = None;
                self.ui.local.clear();
                self.ui.loaded = None;
                self.due.clear();
                self.ui.online = false;
                self.ui.trust_failure = false;
                self.last_delivery = 0;
                self.ui.created = None;
                self.ui.sent = None;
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
                } else if let Action::Create { .. } = a {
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
                if sdk.joining() && sdk.poll_join().await? {
                    self.ui.state = "已连接 · Joined";
                    changed = true;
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
                    if now() > self.slow_tick + 8 {
                        self.slow_tick = now();
                        let others: Vec<_> = sdk
                            .book
                            .spaces
                            .keys()
                            .filter(|id| *id != &sdk.book.selected)
                            .cloned()
                            .collect();
                        for id in others {
                            let update = sdk.sync_space(&id, false).await;
                            changed |=
                                update.unwrap_or(false) || !sdk.book.spaces.contains_key(&id);
                        }
                    }
                }
            }
        }
        Ok(changed)
    }
}
