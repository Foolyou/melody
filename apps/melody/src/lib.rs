mod access;
mod bus;
#[cfg(target_os = "android")]
mod camera;
#[cfg(windows)]
mod comparison;
mod composition;
mod controls;
mod delegation;
mod icons;
mod navigation;
use icons::{Icon, icon};
use navigation::{Filter, Section, Setup};
#[cfg(windows)]
mod desktop;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "android")]
mod network;
mod planning;
mod privacy;
mod resources;
mod settings;
mod workspace;
use bus::{Bus, Event, Snapshot};
use controls::*;
use melody_engine::{
    domain::{Action, Target, checksum},
    layout::{Destination, Focus as TabFocus},
    sdk::Edit,
    transport::now,
};
use nsh_core::{element::desktop::window as app_window, platform::Lifecycle, prelude::*};
use std::{sync::Arc, time::Duration};
use zeroize::Zeroizing;

#[native_module("melody/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let main = app_window()
        .id("main")
        .title("Melody")
        .default_size(size(px(1160.0), px(790.0)))
        .restore_bounds(true)
        .content(surface);
    #[cfg(windows)]
    let main = desktop::managed(main);
    main
}
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Workspace,
    Project,
    Inbox,
    Manage,
    Settings,
    Pair,
    Compose,
    Setup,
    Find,
    Plans,
    Receipts,
}
fn permitted(state: &Snapshot, target: &Destination) -> bool {
    state.spaces.iter().any(|space| {
        space.id == target.space
            && match &target.focus {
                TabFocus::Manage => true,
                TabFocus::Project(id) => space.projects.contains_key(id),
                TabFocus::Session(id) => space.titles.contains_key(id),
            }
    })
}
#[derive(Clone, PartialEq, Eq)]
struct Navigation {
    target: Destination,
    read: bool,
    split: Option<Destination>,
}
#[derive(Clone, Copy)]
struct InvitationInput {
    owner: Owner,
    revision: Stored<u64>,
}

impl InvitationInput {
    fn new() -> Self {
        Self {
            owner: Owner::current(),
            revision: stored(0),
        }
    }

    fn cancel(self) {
        self.revision.with(|n| *n = n.wrapping_add(1));
    }

    fn read<T: 'static>(
        self,
        source: impl Future<Output = T> + 'static,
        apply: impl FnOnce(T) + 'static,
    ) {
        self.cancel();
        let revision = self.revision.get();
        self.owner.run(|| {
            drop(spawn(async move {
                let result = source.await;
                if self.revision.get() == revision {
                    apply(result);
                }
            }))
        });
    }
}

#[derive(Clone, Copy)]
struct Ui {
    bus: &'static Bus,
    nav: navigation::Controls,
    window_id: u64,
    #[cfg(windows)]
    slot: u8,
    #[cfg(windows)]
    positions: Signal<std::collections::BTreeMap<Destination, usize>>,
    project: Signal<String>,
    new_bot: Signal<String>,
    collapsed: Signal<bool>,
    compact: Memo<bool>,
    second: Signal<u64>,
    status: Signal<Arc<Snapshot>>,
    page: Signal<Page>,
    zh: Signal<bool>,
    selected: Signal<String>,
    tabs: Signal<Vec<Destination>>,
    pending: Signal<Option<Navigation>>,
    timeline: Signal<bool>,
    split: Signal<Option<Destination>>,
    side: Signal<f32>,
    message: Signal<String>,
    anchor: Signal<Option<Target>>,
    confirmation: Signal<String>,
    access: Signal<Option<access::Form>>,
    #[cfg(windows)]
    resource: Signal<Option<resources::Form>>,
    #[cfg(windows)]
    label: Signal<String>,
    query: Signal<String>,
    code: Signal<String>,
    invitation: InvitationInput,
    scanner: Signal<u8>,
    pin: Signal<String>,
    confirm: Signal<String>,
    alert: Signal<String>,
    folder: Signal<String>,
    #[cfg(windows)]
    lan: Signal<bool>,
    density: Signal<u8>,
    appearance: Signal<Appearance>,
    note: Signal<String>,
}
impl Ui {
    fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        if self.zh.get() { zh } else { en }
    }
    fn frame(self) -> Arc<Snapshot> {
        self.bus.frame(self.window_id)
    }
    fn send(self, event: Event) {
        self.alert.set(String::new());
        self.confirmation.set(String::new());
        self.status
            .with_untracked(|s| self.bus.send(self.window_id, s, event));
    }
    fn take_review(self, key: &str) -> bool {
        if !self.confirmation.with_untracked(|k| k == key) {
            return false;
        }
        self.confirmation.set(String::new());
        let current = self.frame();
        let shown = self.status.get_untracked();
        let snapshot_key =
            |s: &Snapshot| s.view.as_ref().map(|v| (v.id.clone(), v.epoch, v.revision));
        let mut ready = current.unlocked
            && !current.busy
            && shown.generation == current.generation
            && shown.device == current.device
            && snapshot_key(&shown) == snapshot_key(&current);
        #[cfg(windows)]
        if key.starts_with("service/") {
            return ready
                && shown.server == current.server
                && shown.manager == current.manager
                && shown.startup == current.startup;
        }
        ready &= current.online
            && !current.trust_failure
            && !current.syncing
            && current
                .view
                .as_ref()
                .is_some_and(|v| v.grant(&current.device, now()).is_ok());
        if !ready {
            self.alert.set(
                self.t("状态已变化，请重新核对。", "State changed. Review again.")
                    .into(),
            );
        }
        ready
    }
    fn current_target(self, id: &str) -> Option<Target> {
        self.frame().view.as_ref()?.sessions.get(id).map(Target::at)
    }
    fn edit(self, id: &str, text: String, target: Option<Target>) {
        self.bus.touch();
        let Some(target) = target.or_else(|| self.current_target(id)) else {
            return;
        };
        self.message.set(text.clone());
        self.anchor.set(if text.is_empty() {
            None
        } else {
            Some(target.clone())
        });
        self.send(Event::Draft(
            id.into(),
            Edit {
                body: text,
                target,
                changed: true,
            },
        ));
    }
    fn append_draft(self, session: &str, extra: &str) {
        let extra = extra.trim();
        if extra.is_empty() || self.selected.get_untracked() != session {
            return;
        }
        let mut original = self.message.get_untracked();
        if !original.is_empty() && !original.ends_with('\n') {
            original.push('\n');
        }
        original.push_str(extra);
        self.edit(session, original, self.anchor.get_untracked());
    }
    fn follow(self, target: Destination) {
        self.navigate(target, true);
    }
    fn navigate(self, target: Destination, read: bool) {
        self.apply_navigation(Navigation {
            target,
            read,
            split: None,
        });
    }
    fn apply_navigation(self, navigation: Navigation) {
        let Navigation {
            target,
            read,
            split,
        } = navigation;
        if !self.status.with_untracked(|s| permitted(s, &target)) {
            return;
        }
        if !self
            .status
            .with_untracked(|s| s.view.as_ref().is_some_and(|v| v.id == target.space))
        {
            let space = target.space.clone();
            self.pending.set(Some(Navigation {
                target,
                read,
                split,
            }));
            self.send(Event::Choose(space));
            return;
        }
        self.pending.set(None);
        match target.focus {
            TabFocus::Manage => {
                self.go(Page::Manage);
                if self.nav.source.get_untracked() == Some(Page::Inbox) {
                    self.nav.section.set(Section::Clients);
                }
            }
            TabFocus::Project(ref id) => {
                self.go(Page::Project);
                self.project.set(id.clone());
                self.remember(target);
            }
            TabFocus::Session(id) => {
                self.show_session(&id, read);
                if let Some(other) = split
                    && other.session_id().is_some()
                    && other != Destination::session(&target.space, &id)
                    && self.selected.get_untracked() == id
                    && self.status.with_untracked(|s| permitted(s, &other))
                {
                    self.split.set(Some(other));
                }
            }
        }
    }
    fn remember(self, key: Destination) {
        if cfg!(windows) && !self.tabs.with_untracked(|items| items.contains(&key)) {
            self.tabs.update(|items| items.push(key));
        }
    }
    fn open(self, id: &str) {
        self.show_session(id, true);
    }
    fn show_session(self, id: &str, read: bool) {
        let Some(space) = self
            .frame()
            .view
            .as_ref()
            .filter(|v| v.sessions.contains_key(id))
            .map(|v| v.id.clone())
        else {
            return;
        };
        let key = Destination::session(&space, id);
        if self.split.get_untracked().as_ref() == Some(&key) {
            let previous = self.selected.get_untracked();
            self.split.set(
                (!previous.is_empty() && previous != id)
                    .then(|| Destination::session(&space, &previous)),
            );
        }
        self.confirmation.set(String::new());
        self.access.set(None);
        #[cfg(windows)]
        resources::clear(self);
        match self.page.get_untracked() {
            Page::Pair => self.leave_pair(),
            Page::Setup => self.exit_setup(),
            Page::Manage if self.nav.section.get_untracked() == Section::Invite => {
                self.send(Event::ClearInvite)
            }
            _ => {}
        }
        self.nav.dismiss();
        self.nav.last.update(|last| {
            last.insert(space.clone(), id.to_owned());
        });
        self.selected.set(id.to_owned());
        self.page.set(Page::Workspace);
        self.message.set(String::new());
        self.anchor.set(None);
        self.remember(key);
        self.send(Event::Load(id.into()));
        if read
            && let Some(s) = self.frame().view.as_ref().and_then(|v| v.sessions.get(id))
            && s.unread()
            && let Some(m) = s.messages.last()
        {
            self.send(Event::Submit(Action::Read {
                session: id.into(),
                seq: m.seq,
            }));
        }
    }
    fn new_for(self, bot: &str) {
        self.go(Page::Compose);
        self.new_bot.set(bot.to_owned());
    }
    fn go(self, p: Page) {
        self.bus.touch();
        self.nav.dismiss();
        if p != Page::Compose {
            self.nav.draft_project.set(String::new());
        }
        let previous = self.page.get_untracked();
        if p != previous {
            if previous == Page::Pair {
                self.leave_pair();
            }
            if previous == Page::Setup {
                self.exit_setup();
            }
            if previous == Page::Manage && self.nav.section.get_untracked() == Section::Invite {
                self.send(Event::ClearInvite);
            }
            if p != Page::Manage {
                self.nav.section.set(Section::Overview);
                self.nav.inspecting.set(String::new());
            }
            if matches!(
                p,
                Page::Inbox | Page::Find | Page::Settings | Page::Setup | Page::Compose
            ) {
                self.nav.source.set(None);
            }
        }
        self.new_bot.set(String::new());
        if p != self.page.get_untracked() {
            self.query.set(String::new());
            self.confirmation.set(String::new());
        }
        if p != Page::Pair {
            self.invitation.cancel();
            self.scanner.set(0);
            self.code.set(String::new());
        }
        if p == Page::Manage
            && let Some(v) = &self.frame().view
        {
            self.remember(Destination {
                space: v.id.clone(),
                focus: TabFocus::Manage,
            });
        }
        if p != Page::Manage {
            self.access.set(None);
            #[cfg(windows)]
            resources::clear(self);
        }
        self.page.set(p);
        self.alert.set(String::new());
        if p == Page::Workspace && self.compact.get() {
            self.selected.set(String::new());
        }
    }
    fn erase(self) {
        self.invitation.cancel();
        for s in [
            self.pin,
            self.confirm,
            self.message,
            self.confirmation,
            self.note,
            self.code,
            self.query,
            self.folder,
            self.alert,
            self.selected,
            self.project,
            self.new_bot,
        ] {
            s.set(String::new());
        }
        self.split.set(None);
        self.anchor.set(None);
        self.access.set(None);
        #[cfg(windows)]
        resources::clear(self);
        self.scanner.set(0);
        self.page.set(Page::Workspace);
    }
    fn lock(self) {
        if !self.bus.snapshot().unlocked {
            return;
        }
        #[cfg(windows)]
        desktop::save();
        self.nav.clear();
        self.bus.lock();
        self.tabs.set(vec![]);
        self.pending.set(None);
        self.erase();
        #[cfg(windows)]
        desktop::reset(self);
        self.status.set(self.frame());
    }
    fn tick(self) {
        let next = self.frame();
        let last = self.status.get_untracked();
        if last.revision == next.revision {
            return;
        }
        let switched = next.view.as_ref().map(|v| &v.id) != last.view.as_ref().map(|v| &v.id);
        if next.trust_failure != last.trust_failure
            || next.online != last.online
            || next.view.as_ref().map(|v| v.epoch) != last.view.as_ref().map(|v| v.epoch)
        {
            self.confirmation.update(|key| match key.as_str() {
                "queue" | "keep-draft" => *key = "keep-draft".into(),
                _ => key.clear(),
            });
        }
        #[cfg(windows)]
        if (next.manager != last.manager
            || next.server != last.server
            || next.startup != last.startup)
            && self
                .confirmation
                .with_untracked(|key| key.starts_with("service/"))
        {
            self.confirmation.set(String::new());
        }
        if !next.unlocked {
            self.nav.clear();
            self.tabs.set(vec![]);
            self.pending.set(None);
            #[cfg(windows)]
            desktop::reset(self);
        } else {
            if self
                .tabs
                .with_untracked(|items| items.iter().any(|tab| !permitted(&next, tab)))
            {
                self.tabs
                    .update(|items| items.retain(|tab| permitted(&next, tab)));
            }
            if !switched && let Some(v) = next.view.as_ref() {
                let key = self.selected.get_untracked();
                let split = self.split.get_untracked();
                if !key.is_empty() && !v.sessions.contains_key(&key)
                    || (self.page.get_untracked() == Page::Project
                        && !v.projects.contains_key(&self.project.get_untracked()))
                {
                    self.erase();
                } else if split.as_ref().is_some_and(|right| {
                    !permitted(&next, right)
                        || (right.space == v.id
                            && right
                                .session_id()
                                .is_none_or(|sid| !v.sessions.contains_key(sid)))
                }) {
                    self.split.set(None);
                }
            }
        }
        if (!next.unlocked && (last.unlocked || last.generation != next.generation)) || switched {
            self.erase();
            self.nav.clear_secrets();
            self.nav.dismiss();
            self.nav.draft_project.set(String::new());
            self.nav.section.set(Section::Overview);
            self.nav.inspecting.set(String::new());
            self.nav.archived.set(false);
            self.nav.setup.set(Setup::Methods);
            #[cfg(windows)]
            if next.unlocked
                && next.enrollment.is_some()
                && !next.enrolled.is_empty()
                && last.enrolled.is_empty()
            {
                self.page.set(Page::Setup);
            }
        }
        if next.review.is_some() || next.waiting {
            self.code.set(String::new());
            self.nav.clear_secrets();
        }
        if switched && let Some(navigation) = self.pending.get_untracked() {
            self.pending.set(None);
            if next
                .view
                .as_ref()
                .is_some_and(|v| v.id == navigation.target.space)
            {
                self.status.set(next);
                self.apply_navigation(navigation);
                return;
            }
        }
        if next.unlocked && !last.unlocked {
            self.pin.set(String::new());
            self.confirm.set(String::new());
            self.page.set(if next.view.is_none() {
                Page::Setup
            } else if next.count() > 0 {
                Page::Inbox
            } else {
                Page::Workspace
            });
        }
        #[cfg(windows)]
        if next.unlocked && !last.unlocked {
            self.status.set(next.clone());
            desktop::resume(self, &next.layout);
            return;
        }
        if next.sent != last.sent
            && let Some((session, hash, _)) = &next.sent
            && session == &self.selected.get_untracked()
            && *hash == checksum(self.message.get_untracked().as_bytes())
        {
            self.message.set(String::new());
            self.anchor.set(None);
        }
        let id = self.selected.get_untracked();
        if next.loaded != last.loaded
            && next.loaded.as_ref().is_some_and(|(sid, _)| sid == &id)
            && self.message.get_untracked().is_empty()
            && let Some(edit) = next.local.get(&id)
            && !edit.body.is_empty()
        {
            self.message.set(edit.body.clone());
            self.anchor.set(Some(edit.target.clone()));
        }
        if next.created != last.created
            && let Some(s) = &next.created
        {
            self.status.set(next.clone());
            self.open(s);
            return;
        }
        self.status.set(next);
    }
}
#[cfg(target_os = "ios")]
fn surface() -> impl IntoElement {
    surface_on(ios::bus(), 0)
}

#[cfg(not(target_os = "ios"))]
fn surface() -> impl IntoElement {
    #[cfg(windows)]
    let base = std::env::var_os("MELODY_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(
                std::env::var_os("LOCALAPPDATA").expect("local data unavailable"),
            )
            .join("Melody")
        });
    #[cfg(not(windows))]
    let base = data_dir().expect("native storage required").join("Melody");
    surface_on(Bus::init(base), 0)
}
fn surface_on(bus: &'static Bus, slot: u8) -> impl IntoElement {
    #[cfg(not(windows))]
    let _ = slot;
    #[cfg(windows)]
    let window_id = desktop::id(slot);
    #[cfg(not(windows))]
    let window_id = 0;
    let app = Ui {
        bus,
        nav: navigation::Controls::new(),
        window_id,
        #[cfg(windows)]
        slot,
        #[cfg(windows)]
        positions: signal(std::collections::BTreeMap::new()),
        status: signal_with(bus.frame(window_id), SignalEquals::Never),
        page: signal(Page::Workspace),
        zh: signal(locale().language() == "zh"),
        selected: signal(String::new()),
        project: signal(String::new()),
        new_bot: signal(String::new()),
        collapsed: signal(false),
        second: signal(now()),
        #[cfg(windows)]
        compact: desktop::compact(),
        #[cfg(not(windows))]
        compact: computed(|| {
            cfg!(any(target_os = "ios", target_os = "android")) || window().width < px(780.)
        }),
        tabs: signal(Vec::new()),
        pending: signal(None),
        timeline: signal(false),
        split: signal(None),
        side: signal(298.),
        message: signal(String::new()),
        anchor: signal(None),
        confirmation: signal(String::new()),
        access: signal_with(None, SignalEquals::Never),
        #[cfg(windows)]
        resource: signal_with(None, SignalEquals::Never),
        #[cfg(windows)]
        label: signal(String::new()),
        query: signal(String::new()),
        code: signal(String::new()),
        invitation: InvitationInput::new(),
        scanner: signal(0),
        pin: signal(String::new()),
        confirm: signal(String::new()),
        alert: signal(String::new()),
        folder: signal(String::new()),
        #[cfg(windows)]
        lan: signal(false),
        density: signal(1),
        appearance: signal(Appearance::System),
        note: signal(String::new()),
    };
    effect(move || {
        let reviewing = app
            .confirmation
            .with(|key| key.starts_with("decision:") && key.ends_with(":false"));
        if !reviewing && !app.note.get_untracked().is_empty() {
            app.note.set(String::new());
        }
    });
    #[cfg(windows)]
    desktop::mount(app);
    #[cfg(windows)]
    effect(move || {
        let target = app.split.get();
        if app.status.with_untracked(|s| s.unlocked) {
            let remote = target.filter(|d| {
                app.status
                    .with_untracked(|s| s.view.as_ref().is_some_and(|v| v.id != d.space))
            });
            if remote.is_some() || app.status.with_untracked(|s| s.comparison.is_some()) {
                app.status.with_untracked(|snap| {
                    app.bus.send(app.window_id, snap, Event::Compare(remote))
                });
            }
        }
    });
    #[cfg(target_os = "android")]
    camera::permission(app);
    let code_started = signal(0u64);
    effect(move || {
        app.invitation.cancel();
        if app.code.get().is_empty() {
            code_started.set(0)
        } else if code_started.get_untracked() == 0 {
            code_started.set(now())
        }
    });
    #[cfg(windows)]
    let picked_at = signal(0u64);
    #[cfg(windows)]
    effect(move || {
        if app.nav.credentials.with(|v| v.is_empty()) && app.nav.manager.with(|v| v.is_empty()) {
            picked_at.set(0)
        } else if picked_at.get_untracked() == 0 {
            picked_at.set(now())
        }
    });
    let hidden = signal(0u64);
    let _clock = set_interval(Duration::from_secs(1), move || app.second.set(now()));
    let _refresh = set_interval(Duration::from_millis(16), move || {
        app.tick();
        #[cfg(target_os = "ios")]
        ios::uncover(app);
        #[cfg(windows)]
        if picked_at.get_untracked() != 0 && now().saturating_sub(picked_at.get_untracked()) >= 300
        {
            app.exit_setup();
            app.alert.set(
                app.t(
                    "接入材料已过期，请重新选择文件。",
                    "Review time expired. Select files again.",
                )
                .into(),
            );
        }
        let entered = code_started.get_untracked();
        if entered != 0 && now().saturating_sub(entered) >= 300 {
            app.code.set(String::new());
            app.send(Event::Cancel);
            app.alert.set(
                app.t("请重新获取邀请码。", "Request a new invitation.")
                    .into(),
            );
        }
        if app.bus.snapshot().unlocked {
            let inactive = hidden.get_untracked();
            if (!cfg!(any(target_os = "ios", target_os = "android")) && bus.idle() >= 900)
                || (inactive != 0 && now().saturating_sub(inactive) >= 300)
            {
                app.lock();
            }
        }
    });
    if cfg!(any(target_os = "ios", target_os = "android")) {
        effect(move || {
            if lifecycle() == Lifecycle::Active {
                #[cfg(target_os = "android")]
                privacy::secure_task();
                let at = hidden.get_untracked();
                if at > 0 && now().saturating_sub(at) >= 300 {
                    app.lock();
                }
                hidden.set(0);
            } else if hidden.get_untracked() == 0 {
                hidden.set(now());
            }
        });
        #[cfg(target_os = "android")]
        on_back_press(move || app.back());
    }
    on_key("ctrl+l", move |_| app.lock());
    on_key("ctrl+k", move |_| {
        if app
            .status
            .with_untracked(|s| s.unlocked && s.view.is_some())
        {
            app.go(Page::Find);
        }
    });
    on_key("ctrl+n", move |_| {
        if app
            .status
            .with_untracked(|s| s.unlocked && s.view.is_some())
        {
            app.go(Page::Compose);
        }
    });
    on_key("escape", move |_| {
        app.back();
    });
    let open = computed(move || app.status.with(|m| m.unlocked));
    let exists = computed(move || app.status.with(|m| m.exists));
    let obscured = computed(move || {
        cfg!(any(target_os = "ios", target_os = "android")) && lifecycle() != Lifecycle::Active
    });
    let surface = view().flex_1().bg(move || palette().field).p_safe_area();
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let surface = surface.pb(|| px(safe_area().bottom.0.max(keyboard_height().0)));
    surface.child(dynamic(move || {
        if obscured.get() {
            return view()
                .flex_1()
                .justify_center()
                .items_center()
                .child(brand());
        }
        if !open.get() {
            return unlock(app, exists.get());
        }
        view().flex_1().child(dynamic(move || frame(app)))
    }))
}
fn unlock(a: Ui, exists: bool) -> View {
    let submit = move || {
        let pass = Zeroizing::new(a.pin.get_untracked());
        if !exists && *pass != a.confirm.get_untracked() {
            a.alert
                .set(a.t("两次密码不一致", "Passwords differ").into());
            return;
        }
        if a.bus.snapshot().busy {
            return;
        }
        #[cfg(target_os = "ios")]
        dismiss_keyboard();
        a.send(Event::Unlock(pass));
        a.pin.set(String::new());
        a.confirm.set(String::new());
    };
    let mut panel = view().w_full().max_w(px(400.)).gap_3().p_5();
    panel = panel
        .child(brand())
        .child(title(if exists {
            a.t("欢迎回来", "Welcome back")
        } else {
            a.t("创建本机主密码", "Create a master password")
        }))
        .child(help(if exists {
            a.t(
                "解锁此设备上的加密工作区。",
                "Unlock this device’s workspace.",
            )
        } else {
            a.t(
                "至少 10 个字符。请保存好主密码，应用不会自动解锁。",
                "Use at least 10 characters. Save it safely. This app never unlocks automatically.",
            )
        }))
        .child(form_field(
            a,
            a.pin,
            a.t("主密码", "Master password"),
            FieldKind::MasterPassword,
            exists.then_some(submit),
        ));
    if !exists {
        panel = panel.child(form_field(
            a,
            a.confirm,
            a.t("再次输入主密码", "Repeat password"),
            FieldKind::MasterPassword,
            Some(submit),
        ));
    }
    panel = panel
        .child(button(
            if exists {
                a.t("解锁", "Unlock")
            } else {
                a.t("创建并继续", "Create and continue")
            },
            true,
            submit,
        ))
        .child(notice(a))
        .child(link(a.t("English", "简体中文"), move || {
            a.zh.update(|v| *v = !*v)
        }));
    view().flex_1().child(
        form_scroll()
            .flex_1()
            .child(view().w_full().items_center().pt_12().child(panel)),
    )
}
fn notice(a: Ui) -> View {
    let state = computed(move || a.status.with(|s| (s.state, s.busy)));
    view().child(dynamic(move || {
        let (message, busy) = state.get();
        let alert = a.alert.get();
        let p = palette();
        let (text, ink, symbol) = if !alert.is_empty() {
            (alert, p.danger, Icon::Alert)
        } else if busy {
            (a.t("正在处理…", "Working…").into(), p.soft, Icon::Clock)
        } else if message.is_empty() || a.nav.editing_server.get() {
            return view();
        } else {
            let text = message
                .split_once(" · ")
                .map_or(message, |(zh, en)| if a.zh.get() { zh } else { en });
            (text.to_owned(), p.soft, Icon::Info)
        };
        row()
            .items_start()
            .child(icon(symbol, 16., ink))
            .child(help(text).text_color(ink).flex_1())
    }))
}
fn frame(a: Ui) -> View {
    let page = a.page.get();
    let compact = a.compact.get();
    let has_workspace = a.status.with_untracked(|m| m.view.is_some());
    if page == Page::Setup
        || !has_workspace && !matches!(page, Page::Pair | Page::Manage | Page::Settings)
    {
        return settings::setup(a);
    }
    let main = match page {
        Page::Pair | Page::Manage | Page::Settings => settings::page(a, page),
        Page::Compose | Page::Plans | Page::Receipts | Page::Find => workspace::edit(a, page),
        Page::Project => workspace::project(a),
        _ => workspace::main(a),
    };
    if compact {
        let root = view().flex_1().child(main);
        if (page == Page::Workspace && !a.selected.get().is_empty())
            || matches!(
                page,
                Page::Compose | Page::Pair | Page::Plans | Page::Receipts | Page::Find
            )
            || page == Page::Manage && !a.nav.section.get().root()
        {
            root
        } else {
            root.child(navigation_bar(a))
        }
    } else {
        let mut root = view().flex_1().flex_row();
        if !a.collapsed.get() {
            root = root.child(
                view()
                    .w(px(a.side.get()))
                    .flex_shrink_0()
                    .bg(palette().base)
                    .px_3()
                    .pb_3()
                    .pt_3()
                    .gap_2()
                    .child(
                        row().justify_between().pl_2().child(brand()).child(
                            tool(Icon::Collapse, a.t("收起侧栏", "Hide"), move || {
                                a.collapsed.set(true)
                            })
                            .bg(palette().base)
                            .test_id("hide-sidebar"),
                        ),
                    )
                    .child(workspace::sidebar(a))
                    .child(hairline())
                    .child(nav(
                        Icon::Network,
                        a.t("连接与设备", "Manage"),
                        page == Page::Manage,
                        move || a.go(Page::Manage),
                    ))
                    .child(
                        row()
                            .child(
                                nav(
                                    Icon::Settings,
                                    a.t("设置", "Settings"),
                                    page == Page::Settings,
                                    move || a.go(Page::Settings),
                                )
                                .flex_1(),
                            )
                            .child(tool(
                                Icon::Lock,
                                a.t("锁定全部窗口", "Lock all windows"),
                                move || a.lock(),
                            )),
                    ),
            );
            #[cfg(windows)]
            {
                root = root.child(desktop::divider(a));
            }
        }
        #[cfg(windows)]
        let main = view()
            .flex_1()
            .min_w(px(0.))
            .child(dynamic(move || desktop::strip(a)))
            .child(main);
        root.child(main)
    }
}
fn navigation_bar(a: Ui) -> View {
    let p = palette();
    let mut strip = view()
        .flex_row()
        .px_1()
        .pb_1()
        .border_t_1()
        .border_color(p.line)
        .bg(p.field)
        .role(AccessibilityRole::Tablist)
        .label(a.t("主导航", "Navigation"));
    for (dest, symbol, label) in [
        (Page::Workspace, Icon::Workspace, a.t("工作区", "Work")),
        (Page::Inbox, Icon::Inbox, a.t("收件箱", "Inbox")),
        (Page::Manage, Icon::Network, a.t("设备", "Devices")),
        (Page::Settings, Icon::Settings, a.t("我的", "Me")),
    ] {
        let active = a.page.get() == dest;
        let color = if active { p.accent } else { p.soft };
        strip = strip.child(
            interactive(label, active, move || {
                if dest == Page::Workspace {
                    a.home()
                } else {
                    a.go(dest)
                }
            })
            .role(AccessibilityRole::Tab)
            .flex_1()
            .items_center()
            .gap_1()
            .min_h(px(60.))
            .child(view().w(px(38.)).h(px(3.)).rounded(px(2.)).bg(if active {
                p.accent
            } else {
                p.field
            }))
            .child(dynamic(move || {
                let mut cell = row().gap_1().child(icon(symbol, 21., color));
                if dest == Page::Inbox {
                    let count = a.status.with(|s| s.count());
                    if count > 0 {
                        cell = cell.child(counter(count));
                    }
                }
                cell
            }))
            .child(small(label).text_color(color).font_weight(if active {
                FontWeight::BOLD
            } else {
                FontWeight::MEDIUM
            })),
        );
    }
    strip
}
