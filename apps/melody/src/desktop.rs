use super::*;
#[cfg(test)]
mod tests;
use melody_engine::layout::{Layout, Pane};
use nsh_core::{
    desktop::{CloseReason, WindowAttributes},
    element::{
        desktop::{self as native, MenuItem, Window, WindowRef},
        global,
    },
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone)]
struct Member {
    ui: Ui,
    handle: WindowRef,
}

#[derive(Clone)]
struct Transfer {
    pane: Pane,
    source: Option<(u64, Destination)>,
}

#[derive(Clone, Default)]
struct Windows {
    live: BTreeMap<u8, Member>,
    opening: BTreeMap<u8, Transfer>,
    exit_on_close: bool,
    saved: Option<Layout>,
}

fn windows() -> Signal<Windows> {
    global::<Windows>()
}

pub(super) fn id(slot: u8) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if slot == 0 {
        0
    } else {
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
}

pub(super) fn compact() -> Memo<bool> {
    let handle = native::current_window();
    computed(move || {
        handle
            .state()
            .map(|state| state.content_bounds.size.width)
            .unwrap_or_else(|| window().width)
            < px(780.)
    })
}

pub(super) fn managed(w: Window) -> Window {
    let mut attrs = WindowAttributes::default();
    attrs.close_on_press = Some(false);
    attrs.close_on_escape = Some(false);
    w.attributes(attrs)
}

fn tray_ready() -> bool {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, RECT},
        UI::{
            Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect},
            WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId},
        },
    };
    unsafe extern "system" fn check(hwnd: HWND, result: LPARAM) -> i32 {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == std::process::id() {
            let icon = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: 1,
                ..Default::default()
            };
            let mut area = RECT::default();
            if unsafe { Shell_NotifyIconGetRect(&icon, &mut area) } == 0 {
                unsafe {
                    *(result as *mut bool) = true;
                }
                return 0;
            }
        }
        1
    }
    let mut found = false;
    unsafe {
        EnumWindows(Some(check), (&mut found as *mut bool) as isize);
    }
    found
}

fn show_main() {
    if let Some(main) = member(0) {
        main.handle.show();
        main.handle.focus();
    }
}

fn member(slot: u8) -> Option<Member> {
    windows().with_untracked(|all| all.live.get(&slot).cloned())
}

fn quit() {
    save();
    if let Some(main) = member(0)
        && !main.ui.bus.prepare_quit()
    {
        main.ui.alert.set(
            main.ui
                .t(
                    "无法确认本机改动已保存，请解锁后核对。",
                    "Could not confirm local changes. Unlock to review.",
                )
                .into(),
        );
        show_main();
        return;
    }
    native::quit();
}
fn close(a: Ui, reason: CloseReason) {
    let Some(win) = member(a.slot) else {
        return;
    };
    if matches!(reason, CloseReason::System) {
        win.handle.close();
        return;
    }
    let visible = windows().with_untracked(|all| {
        all.live
            .values()
            .filter(|w| w.ui.slot != a.slot)
            .any(|w| w.handle.state().is_some_and(|s| s.visible || s.minimized))
    });
    if !visible && (windows().with_untracked(|all| all.exit_on_close) || !tray_ready()) {
        quit();
    } else if a.slot == 0 || !visible {
        save();
        win.handle.hide();
    } else {
        win.handle.close();
    }
}

fn active(a: Ui) -> Option<Destination> {
    let space = a
        .status
        .with_untracked(|s| s.view.as_ref().map(|v| v.id.clone()))?;
    let focus = match a.page.get_untracked() {
        Page::Workspace if !a.selected.get_untracked().is_empty() => {
            TabFocus::Session(a.selected.get_untracked())
        }
        Page::Project => TabFocus::Project(a.project.get_untracked()),
        Page::Manage => TabFocus::Manage,
        _ => return None,
    };
    Some(Destination { space, focus })
}

fn collect(a: Ui) -> Pane {
    let mut pane = Pane::new(a.slot);
    pane.sidebar = a.side.get_untracked() as u16;
    pane.collapsed = a.collapsed.get_untracked();
    pane.timeline = a.timeline.get_untracked();
    pane.tabs = a.tabs.get_untracked();
    pane.active = active(a);
    pane.split = a.split.get_untracked();
    pane.positions = a.positions.get_untracked().into_iter().collect();
    a.status
        .with_untracked(|snapshot| pane.tidy(|key| permitted(snapshot, key)));
    pane
}

pub(super) fn save() {
    let registry = windows();
    let Some(primary) = member(0) else {
        return;
    };
    let state = primary.ui.status.get_untracked();
    if !state.unlocked || !primary.ui.bus.snapshot().unlocked {
        return;
    }
    let Some(layout) = registry.with_untracked(|all| {
        if !all.opening.is_empty()
            || all.live.values().any(|win| {
                !win.ui.status.with_untracked(|s| s.unlocked)
                    || win.ui.pending.get_untracked().is_some()
            })
        {
            return None;
        }
        let layout = Layout {
            windows: all.live.values().map(|win| collect(win.ui)).collect(),
            exit_on_close: all.exit_on_close,
        };
        (all.saved.as_ref() != Some(&layout)).then_some(layout)
    }) else {
        return;
    };
    registry.update(|all| all.saved = Some(layout.clone()));
    primary.ui.bus.send(0, &state, Event::Arrange(layout));
}

pub(super) fn reset(a: Ui) {
    a.positions.set(Default::default());
    if a.slot == 0 {
        windows().update(|all| {
            all.opening.clear();
            all.saved = None;
        });
    }
}
fn restore(a: Ui, mut pane: Pane) {
    a.status
        .with_untracked(|s| pane.tidy(|item| permitted(s, item)));
    a.side.set(pane.sidebar as f32);
    a.collapsed.set(pane.collapsed);
    a.timeline.set(pane.timeline);
    a.tabs.set(pane.tabs);
    a.positions.set(pane.positions.into_iter().collect());
    if let Some(target) = pane.active {
        a.apply_navigation(Navigation {
            target,
            read: false,
            split: pane.split,
        });
    }
}

pub(super) fn resume(a: Ui, layout: &Layout) {
    if a.slot == 0 {
        windows().update(|all| {
            all.exit_on_close = layout.exit_on_close;
            all.saved = Some(layout.clone());
        });
        for pane in &layout.windows {
            if pane.slot != 0 && member(pane.slot).is_none() {
                open(a, pane.clone(), None);
            }
        }
    }
    if let Some(pane) = layout.windows.iter().find(|p| p.slot == a.slot) {
        restore(a, pane.clone());
    }
}

fn open(a: Ui, pane: Pane, source: Option<(u64, Destination)>) {
    let slot = pane.slot;
    windows().update(|all| {
        all.opening.insert(slot, Transfer { pane, source });
    });
    let new = app_window()
        .id(format!("pane-{slot}"))
        .title("Melody")
        .default_size(size(px(980.), px(720.)))
        .restore_bounds(true)
        .content(move || surface_on(a.bus, slot));
    if native::open_window(managed(new)).is_none() {
        windows().update(|all| {
            all.opening.remove(&slot);
        });
        a.alert.set(
            a.t(
                "无法新建窗口，已保留原标签。",
                "Couldn’t open a window. The tab stayed here.",
            )
            .into(),
        );
    }
}

fn close_tab(a: Ui, key: &Destination) {
    let index = a
        .tabs
        .with_untracked(|items| items.iter().position(|item| item == key));
    let Some(index) = index else {
        return;
    };
    a.tabs.update(|items| {
        items.remove(index);
    });
    a.positions.update(|positions| {
        positions.remove(key);
    });
    a.nav.last.update(|last| {
        if key
            .session_id()
            .is_some_and(|id| last.get(&key.space).is_some_and(|s| s == id))
        {
            last.remove(&key.space);
        }
    });
    if a.split.get_untracked().as_ref() == Some(key) {
        a.split.set(None);
    }
    if Some(key) == active(a).as_ref() {
        let next = a
            .tabs
            .with_untracked(|items| items.get(index).or(items.last()).cloned());
        if let Some(next) = next {
            a.nav.source.set(None);
            a.navigate(next, false);
        } else {
            a.selected.set(String::new());
            a.split.set(None);
            a.message.set(String::new());
            a.anchor.set(None);
            a.go(Page::Workspace);
        }
    }
}

fn detach(a: Ui, key: Destination, moving: bool) {
    let Some(slot) = windows().with_untracked(|all| {
        (1..Layout::LIMIT).find(|i| !all.live.contains_key(i) && !all.opening.contains_key(i))
    }) else {
        a.alert
            .set(a.t("请先关闭一个窗口。", "Close a window first.").into());
        return;
    };
    let mut pane = Pane::new(slot);
    pane.tabs.push(key.clone());
    pane.active = Some(key.clone());
    if let Some(mark) = a.positions.with_untracked(|m| m.get(&key).copied()) {
        pane.positions.push((key.clone(), mark));
    }
    open(a, pane, moving.then_some((a.window_id, key)));
}

pub(super) fn detach_active(a: Ui) {
    if let Some(key) = active(a) {
        detach(a, key, true);
    }
}

fn transfer(a: Ui, other: Member, key: Destination) {
    if !other
        .ui
        .status
        .with_untracked(|s| s.unlocked && permitted(s, &key))
    {
        return;
    }
    if let Some(index) = a.positions.with_untracked(|items| items.get(&key).copied()) {
        other.ui.positions.update(|items| {
            items.entry(key.clone()).or_insert(index);
        });
    }
    other.ui.navigate(key.clone(), false);
    close_tab(a, &key);
    other.handle.show();
    other.handle.focus();
}

fn dragged(a: Ui, key: &Destination, e: &PanEvent) {
    if e.cancelled || !a.frame().unlocked {
        return;
    }
    let Some(source) = member(a.slot).and_then(|s| s.handle.state()) else {
        return;
    };
    let point = source.content_bounds.origin + e.origin + e.translation;
    if source.bounds.contains(&point) {
        let steps = (e.translation.x.0 / 174.).round() as isize;
        a.tabs.update(|items| {
            if let Some(i) = items.iter().position(|item| item == key) {
                let j = i.saturating_add_signed(steps).min(items.len() - 1);
                let item = items.remove(i);
                items.insert(j, item);
            }
        });
        return;
    }
    let target = windows().with_untracked(|all| {
        all.live
            .values()
            .find(|w| {
                w.ui.slot != a.slot
                    && w.handle
                        .state()
                        .is_some_and(|s| s.visible && !s.minimized && s.bounds.contains(&point))
            })
            .cloned()
    });
    if let Some(other) = target {
        transfer(a, other, key.clone());
    } else {
        detach(a, key.clone(), true);
    }
}

fn cycle(a: Ui, reverse: bool) {
    let items = a.tabs.get_untracked();
    let len = items.len();
    if len == 0 {
        return;
    }
    let current = active(a);
    let index = items
        .iter()
        .position(|t| Some(t) == current.as_ref())
        .map_or(0, |i| {
            if reverse {
                (i + len - 1) % len
            } else {
                (i + 1) % len
            }
        });
    a.nav.source.set(None);
    a.follow(items[index].clone());
}

pub(super) fn mount(a: Ui) {
    let handle = native::current_window();
    handle.on_close_press(move |reason| close(a, reason));
    let registry = windows();
    let mut seed = None;
    registry.update(|all| {
        all.live.insert(a.slot, Member { ui: a, handle });
        seed = all.opening.remove(&a.slot);
    });
    if let Some(Transfer { pane, source }) = seed
        && a.frame().unlocked
    {
        restore(a, pane);
        if let Some((id, key)) = source
            && a.tabs.with_untracked(|items| items.contains(&key))
            && let Some(from) = registry
                .with_untracked(|all| all.live.values().find(|w| w.ui.window_id == id).cloned())
        {
            close_tab(from.ui, &key);
        }
    }
    cleanup(move || {
        registry.update(|all| {
            all.live.remove(&a.slot);
        });
        if a.slot != 0 {
            a.bus.send(a.window_id, &a.frame(), Event::CloseWindow);
        }
    });
    if a.slot == 0 {
        let _save = set_interval(Duration::from_millis(350), save);
        effect(move || {
            native::set_tray(
                native::tray()
                    .tooltip("Melody")
                    .menu([
                        MenuItem::new(a.t("打开 Melody", "Open Melody")).on_select(show_main),
                        MenuItem::new(a.t("管理", "Manage")).on_select(move || {
                            show_main();
                            if a.frame().unlocked {
                                a.go(Page::Manage);
                            }
                        }),
                        MenuItem::new(a.t("锁定全部窗口", "Lock all windows"))
                            .on_select(move || a.lock()),
                        MenuItem::new(a.t("退出界面，保留服务", "Quit app, keep services"))
                            .on_select(quit),
                    ])
                    .on_click(|_| show_main()),
            );
        });
    }
    on_key("ctrl+b", move |_| {
        if a.frame().unlocked {
            a.collapsed.update(|b| *b = !*b);
        }
    });
    on_key("ctrl+shift+n", move |_| {
        if let Some(key) = active(a) {
            detach(a, key, false);
        }
    });
    on_key("ctrl+w", move |_| {
        if let Some(key) = active(a) {
            close_tab(a, &key);
        } else {
            close(a, CloseReason::Shortcut);
        }
    });
    on_key("ctrl+tab", move |_| cycle(a, false));
    on_key("ctrl+shift+tab", move |_| cycle(a, true));
    on_key("ctrl+shift+m", move |_| {
        if let Some(key) = active(a) {
            let next = windows().with_untracked(|all| {
                all.live
                    .values()
                    .cycle()
                    .skip_while(|w| w.ui.slot != a.slot)
                    .nth(1)
                    .cloned()
            });
            if let Some(win) = next
                && win.ui.slot != a.slot
            {
                transfer(a, win, key);
            } else {
                detach(a, key, true);
            }
        }
    });
}
pub(super) fn divider(a: Ui) -> View {
    let accent = palette().accent;
    view()
        .w(px(6.))
        .border_r_1()
        .border_color(palette().line)
        .bg(palette().base)
        .flex_shrink_0()
        .cursor(Cursor::ColResize)
        .hover(move |s| s.bg(accent))
        .label(a.t("拖动调整侧栏宽度", "Drag to resize sidebar"))
        .on_pan_end(move |e: &PanEvent| {
            if !e.cancelled {
                let width = a.side.get_untracked() + e.translation.x.0;
                a.side.set(width.round().clamp(214., 480.));
                a.bus.touch();
            }
        })
}

pub(super) fn strip(a: Ui) -> View {
    let p = palette();
    let page = a.page.get();
    let mut bar = row()
        .px_2()
        .gap_1()
        .min_h(px(52.))
        .border_b_1()
        .border_color(p.line)
        .bg(p.bar);
    if a.collapsed.get() {
        bar = bar.child(tool(
            Icon::Expand,
            a.t("展开侧栏", "Sidebar"),
            move || a.collapsed.set(false),
        ));
    }
    let state = a.status.get();
    let selected = a.selected.get();
    let _ = a.project.get();
    let current = active(a);
    if matches!(page, Page::Inbox | Page::Settings | Page::Find) {
        let back = state
            .view
            .as_ref()
            .and_then(|v| {
                v.sessions
                    .get(&selected)
                    .map(|s| format!("{} · {}", state.label(&v.id), s.title))
            })
            .unwrap_or_else(|| a.t("工作区", "Workspace").into());
        let label = format!("{} {}", a.t("回到", "Back to"), back);
        return bar.child(
            view().flex_1().items_start().child(
                interactive(&label, false, move || a.home())
                    .flex_row()
                    .px_3()
                    .items_center()
                    .gap_2()
                    .bg(p.field)
                    .border_1()
                    .border_color(p.edge)
                    .child(icon(Icon::Back, 16., p.ink))
                    .child(help(label).text_color(p.ink).truncate().flex_shrink(1.)),
            ),
        );
    }
    let mut list = row()
        .gap_1()
        .role(AccessibilityRole::Tablist)
        .label(a.t("打开的文档", "Open documents"));
    for (index, target) in a.tabs.get().into_iter().enumerate() {
        let Some(space) = state.spaces.iter().find(|s| s.id == target.space) else {
            continue;
        };
        let (symbol, title) = match &target.focus {
            TabFocus::Session(id) => (
                Icon::Message,
                space.titles.get(id).map(|item| item.name.clone()),
            ),
            TabFocus::Project(id) => (
                Icon::Folder,
                space
                    .projects
                    .get(id)
                    .map(|name| format!("{} / {name}", a.t("项目", "Project"))),
            ),
            TabFocus::Manage => (Icon::Network, Some(a.t("连接与设备", "Connections").into())),
        };
        let Some(title) = title else { continue };
        let label = if state.spaces.len() > 1 {
            format!("{} · {title}", space.label)
        } else {
            title.clone()
        };
        let shown = if state.view.as_ref().is_some_and(|v| v.id == space.id) {
            title
        } else {
            label.clone()
        };
        let active = current.as_ref() == Some(&target);
        let close = target.clone();
        let pick = target.clone();
        let close_label = format!("{} {label}", a.t("关闭", "Close"));
        let color = if active { p.ink } else { p.soft };
        let mut tab = view()
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(px(9.))
            .border_1()
            .border_color(if active { p.edge } else { p.line })
            .bg(if active { p.field } else { p.tint });
        if active {
            tab = tab.child(view().h(px(3.)).bg(p.accent).mx_2());
        }
        list = list.child(
            tab.child(
                row()
                    .gap_0()
                    .child(
                        interactive(&label, active, move || {
                            a.nav.source.set(None);
                            a.follow(pick.clone());
                        })
                        .role(AccessibilityRole::Tab)
                        .test_id(&format!("tab-{index}"))
                        .on_pan_end(move |e: &PanEvent| dragged(a, &target, e))
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .pl_3()
                        .pr_1()
                        .max_w(px(196.))
                        .min_h(px(if active { 34. } else { 37. }))
                        .child(icon(symbol, 15., color))
                        .child(
                            text(shown)
                                .text_size(px(14.))
                                .truncate()
                                .flex_shrink(1.)
                                .text_color(color)
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                }),
                        ),
                    )
                    .child(
                        tool(Icon::Close, &close_label, move || close_tab(a, &close))
                            .w(px(30.))
                            .min_h(px(30.)),
                    ),
            ),
        );
    }
    list = list.child(tool(Icon::Add, a.t("新建会话", "New"), move || {
        a.go(Page::Compose)
    }));
    bar = bar.child(scroll().horizontal().flex_1().child(list));
    if a.collapsed.get() {
        bar = bar.child(tool(Icon::Search, a.t("搜索", "Find"), move || {
            a.go(Page::Find)
        }));
    }
    if current.is_some() {
        if page == Page::Workspace {
            bar = bar.child(tool(
                Icon::Split,
                if a.split.get().is_none() && !a.nav.menu.get() {
                    a.t("分屏对照", "Split")
                } else {
                    a.t("结束分屏", "Close split")
                },
                move || split(a),
            ));
        }
        bar = bar.child(tool(
            Icon::Window,
            a.t("移到新窗口", "Detach"),
            move || detach_active(a),
        ));
    }
    bar
}

fn split(a: Ui) {
    if a.split.get_untracked().is_some() || a.nav.menu.get_untracked() {
        a.nav.menu.set(false);
        a.split.set(None);
        return;
    }
    let snapshot = a.frame();
    let Some(v) = &snapshot.view else { return };
    let selected = a.selected.get_untracked();
    let tabs = a.tabs.get_untracked();
    let other = tabs
        .iter()
        .filter(|d| d.space == v.id)
        .filter_map(|d| d.session_id())
        .find(|id| *id != selected && v.sessions.contains_key(*id))
        .or_else(|| {
            v.ordered(false)
                .into_iter()
                .find(|s| s.id != selected)
                .map(|s| s.id.as_str())
        });
    if let Some(other) = other {
        a.split.set(Some(Destination::session(&v.id, other)));
    } else if snapshot
        .spaces
        .iter()
        .any(|s| s.id != v.id && !s.titles.is_empty())
    {
        a.nav.menu.set(true);
    } else {
        a.alert.set(
            a.t(
                "此工作区没有其他会话可供对照。",
                "No other session to compare in this workspace.",
            )
            .into(),
        );
    }
}

pub(super) fn preferences(a: Ui) -> View {
    panel().child(sub(a.t("桌面窗口","Desktop windows")))
        .child(help(a.t("Ctrl+K 搜索，Ctrl+N 新建会话，Ctrl+Enter 发送，Ctrl+L 锁定。拖动标签更换顺序或移至其他窗口。Ctrl+B 收起侧栏，Ctrl+Tab 切换标签，Ctrl+Shift+N 在新窗口打开副本，Ctrl+Shift+M 移动标签。","Ctrl+K searches. Ctrl+N starts a session. Ctrl+Enter sends. Ctrl+L locks. Drag tabs to reorder or move between windows. Ctrl+B toggles the sidebar. Ctrl+Tab switches tabs. Ctrl+Shift+N opens a copy. Ctrl+Shift+M moves a tab.")))
        .child(dynamic(move ||{
            let exit=windows().with(|all|all.exit_on_close);
            let label=if exit {a.t("关闭末窗时退出界面","Quit on last close")}else{a.t("关闭末窗时收至托盘","Minimize to tray on last close")};
            button(label,!exit,move || {
                windows().update(|all|all.exit_on_close = !exit);
                save();
            })
        }))
        .child(link(a.t("退出界面，保留服务","Quit app, keep services"),quit))
}
pub(super) fn message_menu(a: Ui, row: View, session: String, message: String) -> View {
    row.on_context_menu(move |e: &nsh_core::ContextMenuEvent| {
        let snapshot = a.frame();
        let Some(view) = snapshot.view.as_ref() else {
            return;
        };
        let space = view.id.clone();
        let generation = snapshot.generation;
        let key = session.clone();
        let id = message.clone();
        let copy = MenuItem::new(a.t("复制消息", "Copy message")).on_select(move || {
            let current = a.frame();
            if current.unlocked
                && current.generation == generation
                && let Some(view) = current.view.as_ref().filter(|v| v.id == space)
                && let Ok(permission) = view.grant(&current.device, now())
                && let Some(s) = view.sessions.get(&key).filter(|s| permission.allows(s))
                && let Some(m) = s
                    .messages
                    .iter()
                    .chain(current.previews.get(&key))
                    .find(|m| m.id == id)
            {
                drop(nsh_core::element::set_clipboard_text(m.body.clone()));
                a.bus.touch();
            }
        });
        drop(native::popup_menu_at(vec![copy], e.page_position));
    })
}
