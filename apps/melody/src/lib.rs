mod access;
mod bus;
#[cfg(target_os = "android")]
mod camera;
mod controls;
mod planning;
mod privacy;
mod settings;
mod workspace;
use bus::{Bus, Event, Snapshot};
use controls::*;
use melody_engine::{
    domain::{Action, Target, checksum},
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
    app_window()
        .id("main")
        .title("Melody")
        .default_size(size(px(1160.0), px(790.0)))
        .restore_bounds(true)
        .content(|| surface(None))
}
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Workspace,
    Inbox,
    Manage,
    Settings,
    Pair,
    Compose,
    Setup,
    Find,
    Plans,
}
#[derive(Clone, PartialEq, Eq)]
struct Destination {
    space: String,
    session: String,
}
#[derive(Clone, Copy)]
struct Ui {
    bus: &'static Bus,
    status: Signal<Arc<Snapshot>>,
    page: Signal<Page>,
    zh: Signal<bool>,
    selected: Signal<String>,
    tabs: Signal<Vec<Destination>>,
    pending: Signal<Option<Destination>>,
    timeline: Signal<bool>,
    split: Signal<String>,
    side: Signal<f32>,
    message: Signal<String>,
    anchor: Signal<Option<Target>>,
    confirmation: Signal<String>,
    access: Signal<Option<access::Form>>,
    query: Signal<String>,
    code: Signal<String>,
    scanner: Signal<u8>,
    pin: Signal<String>,
    confirm: Signal<String>,
    alert: Signal<String>,
    folder: Signal<String>,
    #[cfg(windows)]
    lan: Signal<bool>,
    density: Signal<u8>,
}
impl Ui {
    fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        if self.zh.get() { zh } else { en }
    }
    fn send(self, event: Event) {
        self.alert.set(String::new());
        self.confirmation.set(String::new());
        self.status.with_untracked(|s| self.bus.send(s, event));
    }
    fn edit(self, id: &str, text: String, target: Option<Target>) {
        self.bus.touch();
        let Some(target) = target.or_else(|| {
            self.bus
                .snapshot()
                .view
                .as_ref()
                .and_then(|v| v.sessions.get(id))
                .map(Target::at)
        }) else {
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
    fn follow(self, target: Destination) {
        if self
            .status
            .with_untracked(|s| s.view.as_ref().is_some_and(|v| v.id == target.space))
        {
            if target.session.is_empty() {
                self.go(Page::Manage);
            } else {
                self.open(&target.session);
            }
        } else {
            self.pending.set(Some(target.clone()));
            self.send(Event::Choose(target.space));
        }
    }
    fn open(self, id: &str) {
        self.bus.touch();
        let Some(space) = self
            .bus
            .snapshot()
            .view
            .as_ref()
            .filter(|v| v.sessions.contains_key(id))
            .map(|v| v.id.clone())
        else {
            return;
        };
        let key = Destination {
            space,
            session: id.into(),
        };
        self.selected.set(id.to_owned());
        self.page.set(Page::Workspace);
        self.message.set(String::new());
        self.anchor.set(None);
        self.tabs.update(|items| {
            if !items.contains(&key) {
                items.push(key);
            }
        });
        self.send(Event::Load(id.into()));
        if let Some(s) = self
            .bus
            .snapshot()
            .view
            .as_ref()
            .and_then(|v| v.sessions.get(id))
            && s.unread()
            && let Some(m) = s.messages.last()
        {
            self.send(Event::Submit(Action::Read {
                session: id.into(),
                seq: m.seq,
            }));
        }
    }
    fn go(self, p: Page) {
        self.bus.touch();
        if p != self.page.get_untracked() {
            self.query.set(String::new());
            self.confirmation.set(String::new());
        }
        if p != Page::Pair {
            self.scanner.set(0);
            self.code.set(String::new());
        }
        self.page.set(p);
        self.alert.set(String::new());
        if p == Page::Workspace && narrow() {
            self.selected.set(String::new());
        }
    }
    fn erase(self) {
        for s in [
            self.pin,
            self.confirm,
            self.message,
            self.confirmation,
            self.code,
            self.query,
            self.folder,
            self.alert,
            self.selected,
            self.split,
        ] {
            s.set(String::new());
        }
        self.anchor.set(None);
        self.access.set(None);
        self.scanner.set(0);
        self.page.set(Page::Workspace);
    }
    fn lock(self) {
        if !self.bus.snapshot().unlocked {
            return;
        }
        self.bus.lock();
        self.tabs.set(vec![]);
        self.pending.set(None);
        self.erase();
        self.status.set(self.bus.snapshot());
    }
    fn back(self) -> bool {
        if self.page.get_untracked() != Page::Workspace {
            if self.page.get_untracked() == Page::Pair {
                self.send(Event::Cancel);
                self.code.set(String::new());
            }
            self.go(Page::Workspace);
            return true;
        }
        if !self.selected.get_untracked().is_empty() {
            self.selected.set(String::new());
            return true;
        }
        false
    }
    fn tick(self) {
        let next = self.bus.snapshot();
        let last = self.status.get_untracked();
        if last.revision == next.revision {
            return;
        }
        let switched = next.view.as_ref().map(|v| &v.id) != last.view.as_ref().map(|v| &v.id);
        if !next.unlocked {
            self.tabs.set(vec![]);
            self.pending.set(None);
        } else if self.tabs.with_untracked(|tabs| {
            tabs.iter().any(|target| {
                !next.spaces.iter().any(|space| {
                    space.id == target.space && space.titles.contains_key(&target.session)
                })
            })
        }) {
            self.tabs.update(|tabs| {
                tabs.retain(|target| {
                    next.spaces.iter().any(|space| {
                        space.id == target.space && space.titles.contains_key(&target.session)
                    })
                })
            });
        }
        if (!next.unlocked && last.unlocked) || switched {
            self.erase();
        }
        if switched && let Some(target) = self.pending.get_untracked() {
            self.pending.set(None);
            if next.view.as_ref().is_some_and(|v| v.id == target.space) {
                self.status.set(next);
                self.follow(target);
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
fn narrow() -> bool {
    cfg!(target_os = "android") || window().width < px(780.)
}
fn surface(start: Option<String>) -> impl IntoElement {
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
    let bus = Bus::init(base);
    let app = Ui {
        bus,
        status: signal_with(bus.snapshot(), SignalEquals::Never),
        page: signal(Page::Workspace),
        zh: signal(locale().language() == "zh"),
        selected: signal(start.clone().unwrap_or_default()),
        tabs: signal(
            start
                .into_iter()
                .filter_map(|session| {
                    bus.snapshot().view.as_ref().map(|v| Destination {
                        space: v.id.clone(),
                        session,
                    })
                })
                .collect(),
        ),
        pending: signal(None),
        timeline: signal(false),
        split: signal(String::new()),
        side: signal(286.),
        message: signal(String::new()),
        anchor: signal(None),
        confirmation: signal(String::new()),
        access: signal_with(None, SignalEquals::Never),
        query: signal(String::new()),
        code: signal(String::new()),
        scanner: signal(0),
        pin: signal(String::new()),
        confirm: signal(String::new()),
        alert: signal(String::new()),
        folder: signal(String::new()),
        #[cfg(windows)]
        lan: signal(false),
        density: signal(1),
    };
    #[cfg(target_os = "android")]
    camera::permission(app);
    let code_started = signal(0u64);
    effect(move || {
        if app.code.get().is_empty() {
            code_started.set(0)
        } else if code_started.get_untracked() == 0 {
            code_started.set(now())
        }
    });
    let hidden = signal(0u64);
    let _refresh = set_interval(Duration::from_millis(16), move || {
        app.tick();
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
            if (!cfg!(target_os = "android") && bus.idle() >= 900)
                || (inactive != 0 && now().saturating_sub(inactive) >= 300)
            {
                app.lock();
            }
        }
    });
    if cfg!(target_os = "android") {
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
        on_back_press(move || app.back());
    }
    on_key("ctrl+l", move |_| app.lock());
    on_key("ctrl+k", move |_| app.go(Page::Find));
    on_key("escape", move |_| {
        app.back();
    });
    let open = computed(move || app.status.with(|m| m.unlocked));
    let obscured =
        computed(move || cfg!(target_os = "android") && lifecycle() != Lifecycle::Active);
    view()
        .flex_1()
        .bg(move || palette().base)
        .p_safe_area()
        .child(dynamic(move || {
            if obscured.get() {
                return view()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .child(brand());
            }
            if !open.get() {
                return unlock(app);
            }
            view().flex_1().child(dynamic(move || frame(app)))
        }))
}
fn unlock(a: Ui) -> View {
    let exists = a.status.get_untracked().exists;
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
        .child(field(a, a.pin, a.t("主密码", "Master password"), true));
    if !exists {
        panel = panel.child(field(
            a,
            a.confirm,
            a.t("再次输入主密码", "Repeat password"),
            true,
        ));
    }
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
        a.send(Event::Unlock(pass));
        a.pin.set(String::new());
        a.confirm.set(String::new());
    };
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
        scroll()
            .flex_1()
            .child(view().w_full().items_center().pt_12().child(panel)),
    )
}
fn notice(a: Ui) -> View {
    view().child(dynamic(move || {
        let s = a.status.get();
        let hint = a.alert.get();
        if !hint.is_empty() {
            return help(hint).text_color(palette().danger);
        }
        help(if s.busy {
            a.t("正在处理…", "Working…").into()
        } else {
            let parts = s.state.split_once(" · ");
            parts.map_or_else(
                || s.state.into(),
                |(zh, en)| {
                    if a.zh.get() {
                        zh.to_owned()
                    } else {
                        en.to_owned()
                    }
                },
            )
        })
    }))
}
fn frame(a: Ui) -> View {
    let page = a.page.get();
    let compact = narrow();
    let has_workspace = a.status.with_untracked(|m| m.view.is_some());
    if page == Page::Setup
        || !has_workspace && !matches!(page, Page::Pair | Page::Manage | Page::Settings)
    {
        return settings::setup(a);
    }
    let main = match page {
        Page::Pair | Page::Manage | Page::Settings => settings::page(a, page),
        Page::Compose | Page::Plans | Page::Find => workspace::edit(a, page),
        _ => workspace::main(a),
    };
    if compact {
        let root = view().flex_1().child(main);
        if (page == Page::Workspace && !a.selected.get().is_empty())
            || matches!(page, Page::Compose | Page::Pair | Page::Plans)
        {
            root
        } else {
            root.child(navigation(a, true))
        }
    } else {
        let mut root = view().flex_1().flex_row();
        if a.side.get() > 0.0 {
            root = root.child(
                view()
                    .w(px(a.side.get()))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(palette().line)
                    .child(
                        view()
                            .px_3()
                            .pt_3()
                            .pb_2()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(brand())
                            .child(link("«", move || a.side.set(0.))),
                    )
                    .child(navigation(a, false))
                    .child(workspace::sidebar(a))
                    .child(view().p_3().child(link(a.t("设置", "Settings"), move || {
                        a.go(Page::Settings)
                    }))),
            );
        } else {
            root = root.child(view().py_3().child(link("»", move || a.side.set(286.))))
        }
        root.child(main)
    }
}
fn navigation(a: Ui, mobile: bool) -> View {
    let p = palette();
    let items = if mobile {
        vec![
            (Page::Workspace, a.t("工作区", "Work")),
            (Page::Inbox, a.t("收件箱", "Inbox")),
            (Page::Manage, a.t("管理", "Manage")),
            (Page::Settings, a.t("我的", "Me")),
        ]
    } else {
        vec![
            (Page::Workspace, a.t("工作区", "Workspace")),
            (Page::Manage, a.t("管理", "Manage")),
        ]
    };
    let mut row = view().flex_row().px_2().py_2().gap_1().border_color(p.line);
    if mobile {
        row = row.border_t_1();
    }
    for (target, label) in items {
        let selected = a.page.get() == target;
        row = row.child(
            view()
                .flex_1()
                .child(tab(label, selected, move || a.go(target))),
        );
    }
    row
}
