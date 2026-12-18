use super::*;
use bus::Space;
use melody_engine::domain::{Author, Session, State, View as Book};

pub(super) fn sidebar(a: Ui) -> View {
    let p = palette();
    let page = a.page.get();
    let mut find = nav(
        Icon::Search,
        a.t("搜索", "Find"),
        page == Page::Find,
        move || a.go(Page::Find),
    );
    if a.side.get() >= 244. {
        find = find.child(
            view()
                .px_1()
                .py(px(1.))
                .rounded(px(4.))
                .border_1()
                .border_color(p.line)
                .bg(p.field)
                .child(small("Ctrl K")),
        );
    }
    view()
        .flex_1()
        .gap_2()
        .child(view().gap_1().child(find).child(dynamic(move || {
            let n = a.status.with(|s| s.count());
            let label = a.t("收件箱", "Inbox");
            let mut inbox = nav(Icon::Inbox, label, page == Page::Inbox, move || {
                a.go(Page::Inbox)
            });
            if n > 0 {
                inbox = inbox.label(format!("{label} {n}")).child(counter(n));
            }
            inbox
        })))
        .child(hairline())
        .child(scroll().flex_1().child(dynamic(move || {
            let snapshot = a.status.get();
            if matches!(
                page,
                Page::Inbox | Page::Manage | Page::Settings | Page::Find
            ) {
                return spaces(a, &snapshot, false);
            }
            let mut column = view().gap_2().child(workspace_picker(a, &snapshot));
            if let Some(v) = snapshot.view.as_ref() {
                column = column.child(grouped(a, v));
            }
            column
        })))
}

fn workspace_picker(a: Ui, s: &Snapshot) -> View {
    let mut list = view().gap_2().child(
        row()
            .justify_between()
            .pl_1()
            .child(small(a.t("工作区", "Workspace")).font_weight(FontWeight::SEMIBOLD))
            .child(
                interactive(
                    a.t("接入工作区", "Connect workspace"),
                    false,
                    move || a.go(Page::Setup),
                )
                .flex_row()
                .gap_1()
                .items_center()
                .px_2()
                .child(icon(Icon::Add, 16., palette().accent))
                .child(
                    heading(a.t("接入", "Connect"))
                        .text_color(palette().accent)
                        .text_size(px(14.)),
                ),
            ),
    );
    if let Some(space) = s
        .view
        .as_ref()
        .and_then(|v| s.spaces.iter().find(|w| w.id == v.id))
    {
        let p = palette();
        let (status, color) = presence(a, space);
        let details = [
            status,
            space.connection.platform.as_str(),
            if space.connection.local {
                a.t("本机", "Local")
            } else {
                ""
            },
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let expanded = a.nav.switcher.get();
        let label = format!(
            "{} · {} · {}",
            a.t("切换工作区", "Switch workspace"),
            space.label,
            details
        );
        list = list.child(
            interactive(&label, false, move || a.nav.switcher.update(|v| *v = !*v))
                .test_id("workspace-switcher")
                .accessibility_state(nsh_core::AccessibilityState {
                    expanded: Some(expanded),
                    has_popup: true,
                    ..Default::default()
                })
                .flex_row()
                .items_center()
                .gap_2()
                .p_2()
                .border_1()
                .border_color(if expanded { p.accent } else { p.edge })
                .bg(p.field)
                .rounded(px(10.))
                .child(tile(machine_icon(space), p.ink, p.bar))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap_1()
                        .child(heading(space.label.clone()).text_size(px(16.)).truncate())
                        .child(
                            row()
                                .gap_1()
                                .child(view().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(color))
                                .child(small(details).flex_1().truncate()),
                        ),
                )
                .child(icon(Icon::Switch, 16., p.soft)),
        );
        if expanded {
            list = list.child(spaces(a, s, true));
        }
    }
    if s.view.as_ref().is_some_and(|v| {
        !v.grant(&s.device, now()).is_ok_and(|grant| {
            grant.role != melody_engine::domain::Role::Viewer && grant.permits("codex")
        })
    }) {
        return list.child(help(a.t(
            "只读访问，无法新建会话。",
            "Read-only access. New sessions unavailable.",
        )));
    }
    list.child(
        command(
            Icon::Compose,
            a.t("新会话", "New session"),
            true,
            move || a.go(Page::Compose),
        )
        .test_id("new-session"),
    )
}

pub(super) fn tile(symbol: Icon, color: Hsla, bg: Hsla) -> View {
    view()
        .flex_shrink_0()
        .w(px(36.))
        .h(px(36.))
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .bg(bg)
        .child(icon(symbol, 19., color))
}

pub(super) fn presence(a: Ui, space: &Space) -> (&'static str, Hsla) {
    let p = palette();
    if !space.trusted {
        (a.t("已阻断", "Blocked"), p.danger)
    } else if space.verified {
        (a.t("在线", "Online"), p.accent)
    } else if space.connection.syncing {
        if space.connection.last_seen != 0 && now().saturating_sub(space.connection.last_seen) < 12
        {
            (a.t("刚刚在线", "Just online"), p.soft)
        } else {
            (a.t("连接中", "Connecting"), p.soft)
        }
    } else {
        (a.t("离线", "Offline"), p.soft)
    }
}

pub(super) fn machine_icon(space: &Space) -> Icon {
    if space
        .connection
        .platform
        .split_whitespace()
        .next()
        .is_some_and(|platform| platform.eq_ignore_ascii_case("linux"))
    {
        Icon::Server
    } else {
        Icon::Monitor
    }
}

fn spaces(a: Ui, s: &Snapshot, picker: bool) -> View {
    let p = palette();
    let mut list = if picker {
        view()
            .p_1()
            .bg(p.field)
            .border_1()
            .border_color(p.edge)
            .gap_1()
            .rounded(px(10.))
    } else {
        view()
            .gap_2()
            .pt_3()
            .child(nav(
                Icon::Workspace,
                a.t("工作区", "Workspace"),
                false,
                move || a.home(),
            ))
            .child(
                view().pl_3().child(
                    small(a.t("已接入的工作区", "Connected workspaces"))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
            )
    };
    for space in &s.spaces {
        let id = space.id.clone();
        let active = picker && s.view.as_ref().is_some_and(|v| v.id == id);
        let (status, color) = presence(a, space);
        let label = format!("{} · {status}", space.label);
        let mut item = interactive(&label, active, move || a.choose(&id))
            .px_2()
            .py_1()
            .flex_row()
            .gap_2()
            .items_center()
            .child(icon(machine_icon(space), 17., p.soft))
            .child(heading(space.label.clone()).flex_1().truncate())
            .child(small(status).text_color(color));
        if active {
            item = item.bg(p.tint).child(icon(Icon::Check, 16., p.accent));
        }
        if space.count() > 0 {
            item = item.child(counter(space.count()));
        }
        list = list.child(item);
    }
    list.child(nav(
        Icon::Add,
        a.t("接入工作区", "Connect workspace"),
        false,
        move || a.go(Page::Setup),
    ))
}

fn state_symbol(state: State) -> Icon {
    match state {
        State::Approval => Icon::Approval,
        State::Input => Icon::Reply,
        State::Running => Icon::Running,
        State::Queued => Icon::Clock,
        State::Complete => Icon::Done,
        State::Failed | State::Blocked | State::Unconfirmed => Icon::Alert,
        State::Stopped => Icon::Ban,
        State::Idle => Icon::Message,
    }
}
fn tone(state: State) -> (Hsla, Hsla) {
    let p = palette();
    match state {
        State::Approval | State::Unconfirmed => (p.amber, p.amber_bg),
        State::Failed | State::Blocked => (p.danger, p.tint),
        State::Input => (p.info, p.info_bg),
        State::Running | State::Complete => (p.accent, p.base),
        _ => (p.soft, p.base),
    }
}
fn state_name(a: Ui, state: State) -> &'static str {
    match state {
        State::Approval => a.t("待审批", "Approval"),
        State::Input => a.t("待回复", "Reply"),
        other => other.label(a.zh.get()),
    }
}
fn badge(a: Ui, state: State) -> View {
    let (color, bg) = tone(state);
    row()
        .gap_1()
        .rounded(px(6.))
        .bg(bg)
        .px_2()
        .py_1()
        .child(icon(state_symbol(state), 14., color))
        .child(
            small(state_name(a, state))
                .text_color(color)
                .font_weight(FontWeight::SEMIBOLD),
        )
}
fn session_row(a: Ui, s: &Session, project: &str) -> View {
    let key = s.id.clone();
    let active = a.page.get() == Page::Workspace && a.selected.get() == key;
    let p = palette();
    let line = [
        project,
        if s.bot.is_none() {
            a.t("独立会话", "Independent")
        } else {
            ""
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let label = format!("{}  {}  {}", s.title, line, state_name(a, s.state));
    let mut cell = interactive(&label, active, move || {
        if a.page.get_untracked() == Page::Project {
            a.nav.source.set(Some(Page::Project));
        } else {
            a.nav.source.set(None);
        }
        a.open(&key)
    })
    .flex_row()
    .items_center()
    .gap_2()
    .pr_2()
    .py_1()
    .min_h(px(if a.compact.get() {
        [48., 52., 64.][a.density.get().min(2) as usize]
    } else {
        [34., 40., 48.][a.density.get().min(2) as usize]
    }));
    if active {
        cell = cell
            .bg(p.tint)
            .child(view().w(px(3.)).h(px(20.)).rounded(px(2.)).bg(p.accent));
    } else {
        cell = cell.pl(px(11.));
    }
    let mut text_column = view().flex_1().min_w(px(0.)).gap_1().child(
        body(s.title.clone())
            .font_weight(if active || s.unread() {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_size(px(if a.compact.get() { 16. } else { 14. }))
            .truncate(),
    );
    if !line.is_empty() {
        text_column = text_column.child(small(line).truncate());
    }
    cell = cell.child(text_column);
    if s.unread() {
        cell = cell.child(
            view()
                .w(px(7.))
                .h(px(7.))
                .rounded(px(4.))
                .bg(p.info)
                .label(a.t("未读", "Unread")),
        );
    }
    if s.state != State::Idle && s.state != State::Complete {
        if a.compact.get() {
            cell = cell.child(badge(a, s.state));
        } else {
            cell = cell.child(icon(state_symbol(s.state), 16., tone(s.state).0));
        }
    }
    cell
}
fn grouped(a: Ui, v: &Book) -> View {
    let p = palette();
    let lead = v.primary_bot.as_ref().and_then(|id| v.bots.get(id));
    let archived = a.nav.archived.get();
    let pinned = lead
        .and_then(|bot| bot.main.as_ref())
        .and_then(|key| v.sessions.get(key))
        .filter(|s| !s.archived || s.state.waiting());
    let state = a.status.get_untracked();
    let grant = v.grant(&state.device, now()).ok();
    let mut group = view().gap_2().pt_2();
    if let Some(main) = pinned {
        let key = main.id.clone();
        let active = a.page.get() == Page::Workspace && a.selected.get() == key;
        let label = format!("{} · {}", a.t("主 Bot", "Lead bot"), main.title);
        let mut head = interactive(&label, active, move || {
            a.nav.source.set(None);
            a.open(&key)
        })
        .px_2()
        .py_2()
        .flex_row()
        .items_center()
        .gap_2()
        .child(icon(Icon::Bot, 18., p.soft))
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(heading(a.t("主 Bot", "Lead bot")))
                .child(small(main.title.clone()).truncate()),
        )
        .child(icon(Icon::Pin, 15., p.soft));
        if active {
            head = head.bg(p.tint);
        }
        if let Some(bot) = lead
            && grant.is_some_and(|g| {
                g.role != melody_engine::domain::Role::Viewer && g.permits("codex")
            })
        {
            let bot_id = bot.id.clone();
            group = group.child(row().gap_1().child(head.flex_1()).child(tool(
                Icon::Add,
                a.t("新建主 Bot 会话", "Start lead conversation"),
                move || a.new_for(&bot_id),
            )));
        } else {
            group = group.child(head);
        }
    } else if let Some(bot) = lead {
        let id = bot.id.clone();
        if grant
            .is_some_and(|g| g.role != melody_engine::domain::Role::Viewer && g.permits("codex"))
        {
            group = group.child(nav(
                Icon::Bot,
                a.t("新建主 Bot 会话", "Start lead conversation"),
                false,
                move || a.new_for(&id),
            ));
        } else {
            group = group.child(help(a.t("主 Bot 还没有主会话", "No lead conversation yet")));
        }
    } else if grant.is_some_and(|g| g.admin()) && !v.sessions.is_empty() {
        group = group.child(
            row()
                .px_2()
                .py_1()
                .child(icon(Icon::Bot, 17., p.soft))
                .child(
                    small(a.t(
                        "在会话详情中指定主 Bot",
                        "Set a lead bot in session details",
                    ))
                    .flex_1(),
                ),
        );
    }
    group = group.child(
        row()
            .pl_1()
            .justify_between()
            .child(
                small(if archived {
                    a.t("已归档会话", "Archived sessions")
                } else {
                    a.t("会话", "Sessions")
                })
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(tool(
                if archived { Icon::Back } else { Icon::Archive },
                if archived {
                    a.t("返回会话", "Back to sessions")
                } else {
                    a.t("查看归档", "View archive")
                },
                move || a.nav.archived.update(|v| *v = !*v),
            )),
    );
    if archived {
        let mut archived: Vec<_> = v
            .sessions
            .values()
            .filter(|s| s.archived && !s.state.waiting())
            .collect();
        archived.sort_by_key(|s| std::cmp::Reverse(s.updated));
        if archived.is_empty() {
            return group.child(help(a.t("暂无归档会话", "No archived sessions")));
        }
        for session in archived {
            group = group.child(session_row(a, session, &v.projects[&session.project].name));
        }
        return group;
    }
    let by_time = a.timeline.get();
    group = group.child(
        row()
            .gap_1()
            .bg(p.tint)
            .rounded(px(9.))
            .p_1()
            .role(AccessibilityRole::Tablist)
            .label(a.t("会话排列", "Session order"))
            .child(segment(
                Icon::Folders,
                a.t("项目", "Projects"),
                !by_time,
                move || a.timeline.set(false),
            ))
            .child(segment(
                Icon::History,
                a.t("时间线", "Timeline"),
                by_time,
                move || a.timeline.set(true),
            )),
    );
    let rows: Vec<_> = v
        .ordered(false)
        .into_iter()
        .filter(|s| pinned.is_none_or(|key| key.id != s.id))
        .collect();
    if by_time {
        if rows.is_empty() {
            group = group.child(help(a.t("没有其他会话", "No other sessions")));
        }
        for session in rows {
            group = group.child(session_row(a, session, &v.projects[&session.project].name));
        }
        return group;
    }
    if v.projects.is_empty() {
        return group.child(
            view()
                .p_2()
                .child(help(a.t("暂无已授权项目", "No authorized projects"))),
        );
    }
    let mut by_project = std::collections::BTreeMap::<&str, Vec<&Session>>::new();
    for s in rows {
        by_project.entry(&s.project).or_default().push(s);
    }
    let mut projects = v.projects.values().collect::<Vec<_>>();
    projects.sort_by_key(|p| {
        (
            std::cmp::Reverse(
                by_project
                    .get(p.id.as_str())
                    .and_then(|rows| rows.first().map(|s| s.updated)),
            ),
            p.name.as_str(),
        )
    });
    for project in projects {
        let item = Destination {
            space: v.id.clone(),
            focus: TabFocus::Project(project.id.clone()),
        };
        let key = (v.id.clone(), project.id.clone());
        let collapsed = a.nav.folded.with(|set| set.contains(&key));
        let title = format!(
            "{} {}",
            if collapsed {
                a.t("展开", "Expand")
            } else {
                a.t("折叠", "Collapse")
            },
            project.name
        );
        let toggle = tool(
            if collapsed { Icon::Right } else { Icon::Down },
            &title,
            move || {
                a.nav.folded.update(|set| {
                    if !set.remove(&key) {
                        set.insert(key.clone());
                    }
                })
            },
        )
        .accessibility_state(nsh_core::AccessibilityState {
            expanded: Some(!collapsed),
            ..Default::default()
        });
        let active = a.page.get() == Page::Project && a.project.get() == project.id;
        let id = project.id.clone();
        let mut header = row().gap_0().child(toggle).child(
            interactive(&project.name, active, move || {
                a.nav.source.set(None);
                a.follow(item.clone())
            })
            .flex_1()
            .min_w(px(0.))
            .flex_row()
            .gap_1()
            .items_center()
            .child(icon(
                if collapsed {
                    Icon::Folder
                } else {
                    Icon::FolderOpen
                },
                16.,
                p.soft,
            ))
            .child(
                heading(project.name.clone())
                    .text_size(px(14.))
                    .flex_1()
                    .truncate(),
            ),
        );
        if grant
            .is_some_and(|g| g.role != melody_engine::domain::Role::Viewer && g.permits("codex"))
        {
            header = header.child(tool(
                Icon::Add,
                &format!("{} · {}", a.t("新会话", "New session"), project.name),
                move || a.start_in(&id),
            ));
        }
        if active {
            header = header.bg(p.tint).rounded(px(8.));
        }
        let mut entries = view().gap_1().child(header);
        if !collapsed && let Some(rows) = by_project.get(project.id.as_str()) {
            let mut list = view().gap_1().pl_3();
            for s in rows {
                list = list.child(session_row(a, s, ""));
            }
            entries = entries.child(list);
        }
        group = group.child(entries);
    }
    group
}

pub(super) fn project(a: Ui) -> View {
    view()
        .flex_1()
        .child(scroll().flex_1().child(dynamic(move || {
            let snapshot = a.status.get();
            let Some(v) = &snapshot.view else {
                return view();
            };
            let key = a.project.get();
            let Some(p) = v.projects.get(&key) else {
                return view();
            };
            let mut content = view()
                .p_4()
                .gap_2()
                .max_w(px(800.))
                .child(
                    row()
                        .child(link(a.t("返回", "Back"), move || {
                            a.back();
                        }))
                        .child(title(p.name.clone())),
                )
                .child(help(snapshot.label(&v.id)));
            let target = key.clone();
            if v.grant(&snapshot.device, now()).is_ok_and(|g| {
                g.role != melody_engine::domain::Role::Viewer
                    && g.permits("codex")
                    && g.may_project(&target)
            }) {
                content = content.child(view().items_start().child(command(
                    Icon::Compose,
                    a.t("在此项目新建会话", "New session here"),
                    true,
                    move || a.start_in(&target),
                )));
            }
            for session in v.ordered(false).into_iter().filter(|s| s.project == key) {
                content = content.child(session_row(a, session, ""));
            }
            content.child(notice(a))
        })))
}
pub(super) fn main(a: Ui) -> View {
    if a.page.get() == Page::Inbox {
        return view().flex_1().child(
            scroll().flex_1().child(
                view()
                    .w_full()
                    .items_center()
                    .child(dynamic(move || inbox(a, a.status.get()))),
            ),
        );
    }
    let id = a.selected.get();
    if id.is_empty() {
        if a.compact.get() {
            return view()
                .flex_1()
                .child(
                    row()
                        .px_4()
                        .py_2()
                        .justify_between()
                        .child(brand())
                        .child(tool(Icon::Search, a.t("搜索", "Find"), move || {
                            a.go(Page::Find)
                        })),
                )
                .child(hairline())
                .child(scroll().flex_1().child(dynamic(move || {
                    let snapshot = a.status.get();
                    let mut content = view()
                        .px_4()
                        .pb_4()
                        .gap_2()
                        .child(workspace_picker(a, &snapshot));
                    if !snapshot.online && !snapshot.syncing
                        || snapshot.trust_failure
                        || needs_attention(&snapshot)
                    {
                        content = content.child(connection(a, &snapshot));
                    }
                    if let Some(v) = &snapshot.view {
                        content = content.child(grouped(a, v));
                    }
                    content
                })));
        }
        return view().flex_1().child(
            scroll().flex_1().child(
                view()
                    .items_center()
                    .w_full()
                    .child(dynamic(move || home(a, &a.status.get()))),
            ),
        );
    }
    let panes = view()
        .flex_1()
        .flex_row()
        .child(conversation(a, &id, false));
    #[cfg(windows)]
    let panes = if !a.compact.get() && (a.split.with(|split| split.is_some()) || a.nav.menu.get()) {
        panes.child(
            view()
                .flex_1()
                .min_w(px(0.))
                .border_l_1()
                .border_color(palette().line)
                .child(comparison::pane(a)),
        )
    } else {
        panes
    };
    panes
}

fn home(a: Ui, s: &Snapshot) -> View {
    let Some(v) = &s.view else { return view() };
    let p = palette();
    let mut content = view()
        .w_full()
        .max_w(px(820.))
        .pt_8()
        .px_6()
        .gap_4()
        .child(
            row()
                .gap_3()
                .child(tile(Icon::Monitor, p.ink, p.bar))
                .child(title(s.label(&v.id)).flex_1().truncate())
                .child(command(
                    Icon::Network,
                    a.t("连接详情", "Connection"),
                    false,
                    move || a.go(Page::Manage),
                )),
        )
        .child(connection(a, s))
        .child(hairline());
    if !v.protected && v.grant(&s.device, now()).is_ok_and(|g| g.admin()) {
        content = content.child(nav(
            Icon::Key,
            a.t("恢复与备份尚未确认", "Check recovery and backup"),
            false,
            move || a.go(Page::Settings),
        ));
    }
    let rows = v.ordered(false);
    if rows.is_empty() {
        let can_open = v.grant(&s.device, now()).is_ok_and(|g| g.admin())
            && v.nodes
                .values()
                .any(|n| n.usable().contains("project:open"));
        let mut blank = view()
            .py_8()
            .gap_3()
            .items_center()
            .child(icon(Icon::FolderOpen, 34., p.soft))
            .child(title(a.t("还没有会话", "No sessions yet")));
        if can_open || !v.projects.is_empty() {
            blank=blank.child(help(if can_open {a.t("选择项目或打开工作目录，创建后再发第一条消息。","Choose a project or folder. Send your first message after creating the session.")}
            else{a.t("在已授权的项目中开始工作。","Start in an authorized project.")}))
                .child(command(Icon::Compose,a.t("新建会话","Start a session"),true,move||a.go(Page::Compose)));
        } else {
            blank = blank.child(help(a.t(
                "请在可信设备上为此设备授权一个项目。",
                "Grant access to a project on a trusted device.",
            )));
        }
        content = content.child(blank);
    } else {
        let mut recent = view()
            .gap_2()
            .child(heading(a.t("接着上次的工作", "Continue working")));
        for item in rows.into_iter().take(4) {
            let title = format!("{}  /  {}", v.projects[&item.project].name, item.title);
            let id = item.id.clone();
            recent = recent.child(
                nav(Icon::History, &title, false, move || a.open(&id))
                    .child(small(ago(a, item.updated))),
            );
        }
        content = content.child(recent);
    }
    content.child(notice(a))
}

fn needs_attention(s: &Snapshot) -> bool {
    s.local_pending + s.staged + s.uncertain + s.rejected > 0
}
pub(super) fn connection(a: Ui, s: &Snapshot) -> View {
    let line = if s.trust_failure {
        format!(
            "{} · {}",
            a.t(
                "信任校验未通过。请核对可信设备后重连。",
                "Trust check failed. Verify your device before retrying."
            ),
            s.problem
        )
    } else if s.syncing {
        a.t("正在连接工作区…", "Connecting to workspace…").into()
    } else if s.online {
        format!("{}  ·  {}", a.t("已连接", "Connected"), s.route)
    } else if s.synced == 0 {
        a.t("正在核对连接与待办…", "Checking for updates…").into()
    } else {
        format!(
            "{} · {}",
            a.t("离线，上次同步", "Offline, last sync"),
            ago(a, s.synced)
        )
    };
    let mut v = view().gap_1().child(help(line));
    if s.trust_failure {
        let id = s.view.as_ref().map(|v| v.id.clone()).unwrap_or_default();
        if a.page.get() == Page::Manage && a.nav.section.get() == Section::Server {
            v = v
                .child(help(a.t(
                    "只会使用已固定的可信身份重新验证，不能跳过检查。",
                    "Recheck against the pinned identity. No bypass.",
                )))
                .child(button(
                    a.t("复验原身份", "Recheck original identity"),
                    false,
                    move || a.send(Event::Retry),
                ));
        } else {
            v = v.child(command(
                Icon::Shield,
                a.t("核对身份", "Review identity"),
                false,
                move || a.open_section(Section::Server, &id),
            ));
        }
    } else if !s.online && !s.syncing {
        v = v.child(button(a.t("重新连接", "Reconnect"), false, move || {
            a.send(Event::Retry)
        }))
    }
    for (count, label) in [
        (s.local_pending, a.t("仅本机排队", "Queued locally")),
        (
            s.staged,
            a.t("Server 已暂存，等待执行端签收", "Staged · awaiting Manager"),
        ),
        (
            s.uncertain,
            a.t(
                "结果待核对，不会自动重发",
                "Awaiting confirmation · no automatic resend",
            ),
        ),
        (s.rejected, a.t("已拒绝或过期", "Rejected or expired")),
    ] {
        if count > 0 {
            v = v.child(sub(format!("{label}  ·  {count}")));
        }
    }
    if s.rejected > 0 {
        v = v.child(link(
            a.t("清除拒绝记录", "Dismiss rejected"),
            move || a.send(Event::DismissRejected),
        ));
    }
    v
}
pub(super) fn ago(a: Ui, time: u64) -> String {
    let seconds = now().saturating_sub(time);
    if time == 0 {
        String::new()
    } else if seconds < 60 {
        a.t("刚刚", "Now").into()
    } else if seconds < 3600 {
        format!("{}{}", seconds / 60, a.t(" 分钟前", "m ago"))
    } else if seconds < 86400 {
        format!("{}{}", seconds / 3600, a.t(" 小时前", "h ago"))
    } else {
        format!("{}{}", seconds / 86400, a.t(" 天前", "d ago"))
    }
}

fn inbox(a: Ui, s: Arc<Snapshot>) -> View {
    let p = palette();
    let compact = a.compact.get();
    let filter = a.nav.filter.get();
    let wanted = a.nav.scope.get();
    let scope = s.spaces.iter().find(|space| space.id == wanted);
    let missing = !wanted.is_empty() && scope.is_none();
    let source = scope.map_or_else(
        || {
            if missing {
                a.t("工作区不可用", "Unavailable workspace")
            } else {
                a.t("所有工作区", "All workspaces")
            }
        },
        |space| space.label.as_str(),
    );
    let mut content = view()
        .w_full()
        .max_w(px(950.))
        .gap_4()
        .p(px(if compact { 16. } else { 32. }))
        .child(
            row()
                .justify_between()
                .child(title(a.t("收件箱", "Inbox")))
                .child(tool(Icon::Search, a.t("搜索", "Find"), move || {
                    a.go(Page::Find)
                })),
        )
        .child(help(a.t(
            "汇总各工作区的待办。选择一条记录，回到它所在的会话。",
            "Choose a request to open the original conversation in its workspace.",
        )));
    let mut filters = row()
        .gap_1()
        .role(AccessibilityRole::Tablist)
        .label(a.t("待办类型", "Filter requests"));
    for (kind, label) in [
        (Filter::All, a.t("全部待办", "All")),
        (Filter::Approval, a.t("待审批", "Approvals")),
        (Filter::Input, a.t("待回复", "Replies")),
        (Filter::History, a.t("已处理", "Handled")),
    ] {
        filters = filters.child(
            tab(label, kind == filter, move || a.nav.filter.set(kind))
                .role(AccessibilityRole::Tab)
                .min_h(px(if compact { 48. } else { 36. })),
        );
    }
    let choose = interactive(source, false, move || {
        a.nav.scopes.update(|open| *open = !*open)
    })
    .test_id("inbox-scope")
    .flex_row()
    .px_3()
    .gap_2()
    .items_center()
    .border_1()
    .border_color(p.edge)
    .bg(p.field)
    .child(heading(source).flex_shrink(1.).truncate())
    .child(icon(Icon::Down, 16., p.soft));
    if compact {
        content = content
            .child(scroll().horizontal().child(filters))
            .child(view().items_start().child(choose));
    } else {
        content = content.child(
            row()
                .flex_wrap()
                .justify_between()
                .child(filters)
                .child(choose),
        );
    }
    if a.nav.scopes.get() {
        let mut choices = view()
            .gap_1()
            .border_1()
            .border_color(p.edge)
            .rounded(px(10.))
            .p_1()
            .child(nav(
                Icon::Workspace,
                a.t("所有工作区", "All workspaces"),
                wanted.is_empty(),
                move || {
                    a.nav.scope.set(String::new());
                    a.nav.scopes.set(false)
                },
            ));
        for space in &s.spaces {
            let id = space.id.clone();
            choices = choices.child(nav(
                machine_icon(space),
                &space.label,
                space.id == wanted,
                move || {
                    a.nav.scope.set(id.clone());
                    a.nav.scopes.set(false)
                },
            ));
        }
        content = content.child(choices);
    }
    if missing {
        return content.child(help(a.t(
            "原工作区的访问权限已失效。请选择其他工作区。",
            "Access to this workspace has ended. Choose another.",
        )));
    }
    let mut rows = Vec::new();
    let mut devices = Vec::new();
    let mut issues = Vec::new();
    for space in s
        .spaces
        .iter()
        .filter(|space| scope.is_none_or(|s| s.id == space.id))
    {
        if !space.trusted || !space.verified && !space.connection.syncing {
            issues.push(space);
        }
        if filter == Filter::All && space.requests > 0 {
            devices.push(space);
        }
        let list = if filter == Filter::History {
            &space.recent
        } else {
            &space.waiting
        };
        for item in list.iter().filter(|i| match filter {
            Filter::Approval => i.state == State::Approval,
            Filter::Input => i.state == State::Input,
            Filter::History | Filter::All => true,
        }) {
            rows.push((space, item));
        }
    }
    for space in issues {
        let id = space.id.clone();
        let message = if space.trusted {
            a.t("离线，仅显示上次同步内容", "Offline · cached requests")
        } else {
            a.t(
                "身份异常，操作已阻断",
                "Trust check failed · actions blocked",
            )
        };
        content = content.child(nav(
            Icon::Alert,
            &format!("{} · {message}", space.label),
            false,
            move || {
                a.nav.source.set(Some(Page::Inbox));
                a.open_section(Section::Server, &id)
            },
        ));
    }
    rows.sort_by_key(|(_, r)| std::cmp::Reverse(r.updated));
    let n = rows.len() + devices.len();
    let mut list = view()
        .rounded(px(12.))
        .border_1()
        .border_color(p.line)
        .overflow_hidden();
    if n == 0 {
        let checking = s
            .spaces
            .iter()
            .filter(|space| scope.is_none_or(|s| s.id == space.id))
            .any(|w| !w.verified);
        let empty = if checking {
            a.t(
                "已缓存的记录中没有匹配项，连接后再核对。",
                "No matching cached items. Check again when connected.",
            )
        } else if filter == Filter::All {
            a.t("所有待办已处理", "You're all caught up")
        } else {
            a.t("此筛选条件下暂无记录", "No matching requests")
        };
        list = list.child(
            view()
                .py_8()
                .px_4()
                .gap_3()
                .items_center()
                .child(icon(Icon::Inbox, 26., p.soft))
                .child(help(empty)),
        );
    }
    for space in devices {
        let target = Destination {
            space: space.id.clone(),
            focus: TabFocus::Manage,
        };
        let label = format!(
            "{} · {} ({})",
            space.label,
            a.t("核对新设备", "Verify device"),
            space.requests
        );
        list = list
            .child(nav(Icon::Phone, &label, false, move || {
                a.visit(target.clone())
            }))
            .child(hairline());
    }
    for (idx, (space, item)) in rows.into_iter().enumerate() {
        if idx > 0 {
            list = list.child(hairline());
        }
        let target = Destination::session(&space.id, &item.id);
        let source = format!("{} · {}", space.label, item.project);
        let label = format!("{source} · {} · {}", item.title, state_name(a, item.state));
        let mut cell = interactive(&label, false, move || a.visit(target.clone()))
            .flex_row()
            .items_center()
            .gap_3()
            .p(px(if compact { 12. } else { 18. }));
        let (ink, bg) = tone(item.state);
        if !compact {
            cell = cell.child(tile(state_symbol(item.state), ink, bg));
        }
        let mut words = view()
            .flex_1()
            .min_w(px(0.))
            .gap_1()
            .child(heading(item.title.clone()));
        if !item.excerpt.is_empty() {
            words = words.child(help(
                item.excerpt
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            ));
        }
        let src = if item.node.is_empty() || item.node == space.label {
            source
        } else {
            format!("{source} · {}", item.node)
        };
        words = words.child(
            row()
                .gap_1()
                .child(icon(machine_icon(space), 14., p.soft))
                .child(small(src).flex_1().truncate()),
        );
        cell = cell.child(words).child(
            view()
                .items_end()
                .gap_2()
                .child(
                    small(state_name(a, item.state))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .bg(bg)
                        .px_2()
                        .py_1()
                        .rounded(px(6.)),
                )
                .child(small(ago(a, item.updated))),
        );
        if !compact {
            cell = cell.child(icon(Icon::Right, 16., p.soft));
        }
        list = list.child(cell);
    }
    content
        .child(heading(format!(
            "{}  ·  {n}",
            if filter == Filter::History {
                a.t("最近处理", "Recently handled")
            } else {
                a.t("等待你处理", "Needs your attention")
            }
        )))
        .child(list)
        .child(notice(a))
}
pub(super) fn bubble(
    a: Ui,
    author: Author,
    live: bool,
    when: u64,
    verdict: Option<(bool, bool)>,
    contents: impl Fn() -> String + 'static,
) -> View {
    let p = palette();
    let compact = narrow_pane(a);
    let is_user = author == Author::User;
    let is_record = author == Author::System;
    let mut line = view().w_full().py_3();
    if is_user {
        line = line.items_end();
    }
    let mut words = view()
        .gap_2()
        .max_w(px(if is_user { 670. } else { 800. }))
        .min_w(px(0.))
        .selectable(true);
    if is_user {
        words = words.bg(p.bar).px_4().py_3().rounded(px(15.));
    } else if is_record {
        words = words
            .bg(p.base)
            .p_3()
            .border_1()
            .border_color(p.line)
            .rounded(px(10.))
            .child(
                row()
                    .child(icon(Icon::History, 15., p.soft))
                    .flex_wrap()
                    .child(small(match verdict {
                        Some((true, true)) => a.t("本机已批准一次", "Approved here once"),
                        Some((false, true)) => a.t("本机已拒绝", "Denied here"),
                        Some((true, false)) => {
                            a.t("其他设备已批准一次", "Approved once on another device")
                        }
                        Some((false, false)) => a.t("其他设备已拒绝", "Denied on another device"),
                        None => a.t("执行记录", "Activity"),
                    }))
                    .child(small(ago(a, when))),
            );
    } else {
        let mut head = row();
        if !compact {
            head = head.child(
                tile(Icon::Audio, p.accent, p.base)
                    .w(px(30.))
                    .h(px(30.))
                    .border_1()
                    .border_color(p.line),
            );
        }
        words = words.child(head.child(heading("Codex")).child(small(if live {
            a.t("生成中", "Writing").to_owned()
        } else {
            ago(a, when)
        })));
    }
    let mut message = text(move || {
        let raw = contents();
        if verdict.is_some()
            && let Some((_, action)) = raw.split_once(" · ")
        {
            return action.to_string();
        }
        raw
    })
    .line_height(nsh_core::LineHeight::Multiple(1.65))
    .text_size(px(if is_record { 14. } else { 16. }))
    .text_color(if is_record { p.soft } else { p.ink });
    if !compact && !is_user && !is_record {
        message = message.ml(px(38.));
    }
    words = words.child(message);
    if is_user {
        line = line.pl(px(if compact { 14. } else { 35. }));
    }
    flow_width(a, line.child(words))
}

fn narrow_pane(a: Ui) -> bool {
    a.compact.get()
        || a.split.get().is_some()
        || window().width.0 - if a.collapsed.get() { 0. } else { a.side.get() } < 575.
}
fn flow_width(a: Ui, inner: View) -> View {
    view()
        .w_full()
        .items_center()
        .px(px(if narrow_pane(a) { 15. } else { 24. }))
        .child(inner.max_w(px(820.)).w_full())
}
pub(super) fn conversation(a: Ui, id: &str, secondary: bool) -> View {
    let sid = id.to_string();
    let key = id.to_string();
    let count = move || {
        a.status.with(|st| {
            let n = st.message_count(&sid);
            let extra = n == 0
                || st
                    .view
                    .as_ref()
                    .and_then(|v| v.sessions.get(&sid))
                    .is_some_and(|s| {
                        s.approval.is_some()
                            || matches!(s.state, State::Unconfirmed | State::Running | State::Input)
                    });
            n + usize::from(extra)
        })
    };
    #[cfg(windows)]
    let current = nsh_core::element::untracked(&count);
    let deadline_id = key.clone();
    let expired = computed(move || {
        a.status.with(|st| {
            st.view
                .as_ref()
                .and_then(|v| v.sessions.get(&deadline_id))
                .and_then(|s| s.approval.as_ref())
                .is_some_and(|ap| ap.expires <= a.second.get())
        })
    });
    let feed_id = key.clone();
    let feed = list(count, move |at| {
        let session = key.clone();
        let marker = computed(move || {
            let index = at.index();
            let previous = index.checked_sub(1);
            a.status.with(|state| {
                state.message(&session, index).map(|m| {
                    (
                        m.id.clone(),
                        m.author.clone(),
                        m.seq == 0,
                        m.time,
                        previous
                            .and_then(|i| state.message(&session, i))
                            .is_none_or(|before| m.time.saturating_sub(before.time) >= 900),
                        state
                            .view
                            .as_ref()
                            .and_then(|v| bus::decision_record(m, v, &state.device)),
                    )
                })
            })
        });
        let session = key.clone();
        view().child(dynamic(move || {
            let Some((message, author, live, when, separated, verdict)) = marker.get() else {
                let s = a.status.get();
                if s.message_count(&session) == 0
                    && s.view
                        .as_ref()
                        .and_then(|v| v.sessions.get(&session))
                        .is_some_and(|s| s.state == State::Idle)
                {
                    return view().py_6().items_center().child(help(a.t(
                        "会话已创建，发送消息后开始工作。",
                        "Session created. Send a message to start.",
                    )));
                }
                return decision(a, &session, secondary, expired.get());
            };
            let id = session.clone();
            #[cfg(windows)]
            let copy_id = message.clone();
            let row = bubble(a, author, live, when, verdict, move || {
                let index = at.index();
                a.status.with(|st| {
                    st.message(&id, index)
                        .filter(|m| m.id == message)
                        .map(|m| m.body.clone())
                        .unwrap_or_default()
                })
            });
            let row = if separated && when > 0 && !live && !narrow_pane(a) {
                view()
                    .child(
                        view().items_center().pt_5().pb_2().child(
                            self::row()
                                .gap_3()
                                .child(hairline().w(px(58.)))
                                .child(small(ago(a, when)))
                                .child(hairline().w(px(58.))),
                        ),
                    )
                    .child(row)
            } else {
                row
            };
            #[cfg(windows)]
            let row = desktop::message_menu(a, row, session.clone(), copy_id);
            row
        }))
    })
    .key_at(move |i| {
        a.status
            .with(|st| st.message(&feed_id, i).map(|m| m.id.clone()))
    })
    .follow_end(px(72.))
    .follow_end_animated(false)
    .flex_1();
    #[cfg(not(windows))]
    let feed = feed.initial_scroll_at_end();
    #[cfg(windows)]
    let feed = {
        let key = a
            .frame()
            .view
            .as_ref()
            .map(|v| Destination::session(&v.id, id));
        let start = key.as_ref().and_then(|dest| {
            a.positions
                .with_untracked(|positions| positions.get(dest).copied())
        });
        let list = match start {
            Some(index) if index < current => feed.initial_scroll_index(index),
            _ => feed.initial_scroll_at_end(),
        };
        list.on_viewable_items_change(move |e: &nsh_core::element::ViewableItems| {
            let (Some(key), Some((first, last))) = (&key, e.viewable) else {
                return;
            };
            if !a.status.with_untracked(|s| s.unlocked && permitted(s, key)) {
                return;
            }
            let count = a
                .status
                .with_untracked(|s| key.session_id().map_or(0, |id| s.message_count(id)));
            if count == 0 {
                return;
            }
            a.positions.update(|items| {
                if last + 1 >= count {
                    items.remove(key);
                } else {
                    items.insert(key.clone(), first);
                }
            });
        })
    };
    let selected = id.to_string();
    let caption = id.to_string();
    let mut column = view()
        .flex_1()
        .child(dynamic(move || header(a, &caption, secondary)))
        .child(dynamic(move || older_history(a)))
        .child(feed)
        .child(if secondary {
            view()
        } else {
            planning::summary(a, id)
        })
        .child(if secondary {
            view()
        } else {
            flow_width(a, notice(a))
        });
    if secondary {
        column = column.child(link(
            a.t("在主栏打开", "Open in main pane"),
            move || a.open(&selected),
        ));
    } else {
        let snap = a.status.get_untracked();
        let writable = snap.view.as_ref().is_some_and(|v| {
            v.devices.get(&snap.device).is_some_and(|g| {
                g.role != melody_engine::domain::Role::Viewer && g.permits("codex")
            }) && v
                .sessions
                .get(id)
                .is_some_and(|s| !v.verifiers.contains_key(&s.node))
        });
        if writable {
            column = column.child(composer(a, id));
        } else {
            column = column.child(
                view()
                    .p_3()
                    .child(help(a.t("只读记录", "Read-only record"))),
            )
        };
    }
    column
}
fn older_history(a: Ui) -> View {
    let snap = a.status.get();
    if !snap.partial {
        return view();
    }
    if !snap.online || snap.busy {
        return view().child(help(
            a.t("较早消息未缓存", "Earlier messages are not cached"),
        ));
    }
    link(
        a.t("临时载入较早消息", "Load older messages until lock"),
        move || a.send(Event::Earlier),
    )
}
fn header(a: Ui, id: &str, secondary: bool) -> View {
    let snap = a.status.get();
    let Some(v) = &snap.view else { return view() };
    let Some(s) = v.sessions.get(id) else {
        return view().child(help(a.t("会话不可用", "Session unavailable")));
    };
    let compact = a.compact.get();
    let p = palette();
    let mut line = row()
        .gap_2()
        .px(px(if compact { 6. } else { 18. }))
        .py_2()
        .min_h(px(if compact { 64. } else { 66. }));
    let source = a.nav.source.get();
    if !secondary && (compact || source.is_some()) {
        let label = match source {
            Some(Page::Inbox) => a.t("返回收件箱", "Back to inbox"),
            Some(Page::Find) => a.t("返回搜索结果", "Back to results"),
            _ => a.t("返回", "Back"),
        };
        line = line.child(
            tool(Icon::Back, label, move || {
                a.back();
            })
            .test_id("back-origin"),
        );
    }
    let workspace = snap.label(&v.id);
    let node = &v.nodes[&s.node].name;
    let context = if *node == workspace {
        workspace
    } else {
        format!("{workspace} · {node}")
    };
    let project = &v.projects[&s.project].name;
    if compact || secondary || a.split.get().is_some() {
        line = line.child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap_1()
                .child(heading(s.title.clone()).text_size(px(16.)).truncate())
                .child(small(format!("{context} · {project}")).truncate()),
        );
    } else {
        line = line.child(
            row()
                .flex_1()
                .min_w(px(0.))
                .child(icon(Icon::Monitor, 17., p.soft))
                .child(help(context).flex_shrink(1.).truncate())
                .child(small("/"))
                .child(heading(project.clone()).flex_shrink(1.).truncate()),
        );
        if s.state != State::Idle {
            line = line.child(badge(a, s.state));
        }
    }
    if secondary {
        #[cfg(windows)]
        {
            line = line.child(comparison::picker_button(a));
        }
        line = line.child(tool(
            Icon::Close,
            a.t("关闭对照", "Close comparison"),
            move || a.split.set(None),
        ));
    } else {
        line = line.child(
            tool(Icon::More, a.t("会话详情", "Details"), move || {
                a.go(Page::Plans)
            })
            .test_id("session-details"),
        );
    }
    let mut header = view().child(line).child(hairline());
    if !secondary && s.approval.is_none() && snap.receipts.iter().any(|r| r.receipt.object == id) {
        header = header.child(
            row()
                .px_3()
                .flex_wrap()
                .justify_between()
                .child(small(
                    a.t("本会话有审批回执", "Decision receipts available"),
                ))
                .child(link(a.t("查看回执", "View receipts"), move || {
                    a.go(Page::Receipts)
                })),
        );
    }
    if !snap.online || snap.trust_failure || needs_attention(&snap) {
        header = header.child(view().bg(p.base).px_3().py_1().child(connection(a, &snap)));
    }
    header
}

fn command_text(detail: String) -> Text {
    let words = body(detail).text_size(px(15.));
    #[cfg(windows)]
    let words = words.font_family("Consolas");
    #[cfg(target_os = "ios")]
    let words = words.font_family("Menlo");
    words
}

fn receipt_history(a: Ui) -> View {
    let snap = a.status.get();
    let Some(v) = snap.view.as_ref() else {
        return view();
    };
    let key = a.selected.get();
    let Some(s) = v.sessions.get(&key).filter(|session| {
        v.grant(&snap.device, now())
            .is_ok_and(|g| g.allows(session))
    }) else {
        return view();
    };
    let space = snap.label(&v.id);
    let node = &v.nodes[&s.node].name;
    let label = if *node == space {
        space
    } else {
        format!("{space} · {node}")
    };
    let mut content=view().gap_3()
        .child(heading(s.title.clone()))
        .child(help(format!("{label} · {}",v.projects[&s.project].name)))
        .child(help(a.t("回执只证明执行端已签收该次决定。执行结果请回原会话查看。本机加密保留最近 100 条审批回执，受历史期限和授权范围限制。","The receipt confirms the decision was received. Check the conversation for execution results. Up to 100 receipts are retained in the encrypted local cache, subject to access and retention.")));
    for record in snap.receipts.iter().filter(|r| r.receipt.object == key) {
        let receipt = &record.receipt;
        let approval = &record.approval;
        let action = if record.allowed {
            a.t("批准一次", "Allowed once")
        } else {
            a.t("已拒绝", "Denied")
        };
        let first = row()
            .flex_wrap()
            .child(icon(Icon::Shield, 18., palette().accent))
            .child(heading(action))
            .child(small(ago(a, receipt.when)));
        let mut card = panel()
            .child(first)
            .child(body(approval.action.clone()))
            .child(
                view()
                    .p_3()
                    .rounded(px(9.))
                    .bg(palette().base)
                    .selectable(true)
                    .child(command_text(approval.detail.clone())),
            );
        for (label, value) in [
            (a.t("原请求编号", "Original request"), approval.id.clone()),
            (a.t("请求指纹", "Fingerprint"), approval.fingerprint()),
            (a.t("签收编号", "Command receipt"), receipt.command.clone()),
        ] {
            card = card.child(
                view()
                    .gap_1()
                    .selectable(true)
                    .child(small(label))
                    .child(body(value)),
            );
        }
        content = content.child(card);
    }
    content
}
fn actionable(snapshot: &Snapshot, s: &Session) -> bool {
    snapshot.online
        && !snapshot.syncing
        && !snapshot.trust_failure
        && !snapshot.busy
        && snapshot.view.as_ref().is_some_and(|v| {
            v.grant(&snapshot.device, now()).is_ok_and(|g| {
                g.role != melody_engine::domain::Role::Viewer && g.permits("codex") && g.allows(s)
            }) && !v.verifiers.contains_key(&s.node)
        })
}

fn submit_decision(a: Ui, space: &str, action: &Action) {
    let Action::Decide {
        session,
        approval,
        fingerprint,
        allow,
    } = action
    else {
        return;
    };
    if a.page.get_untracked() != Page::Workspace
        || a.selected.get_untracked() != *session
        || a.confirmation.get_untracked() != format!("decision:{fingerprint}:{allow}")
    {
        return;
    }
    let snapshot = a.frame();
    let Some(v) = snapshot.view.as_ref().filter(|b| b.id == space) else {
        return;
    };
    let valid = !snapshot.decisions.contains_key(approval)
        && v.sessions
            .get(session)
            .filter(|s| actionable(&snapshot, s))
            .and_then(|s| s.pending_approval(v.epoch, now()))
            .is_some_and(|request| {
                request.id == *approval && request.fingerprint() == *fingerprint
            });
    if !valid {
        a.confirmation.set(String::new());
        a.alert.set(
            a.t(
                "审批或权限已变化，请重新核对。",
                "Request or access changed. Review again.",
            )
            .into(),
        );
        return;
    }
    if !allow {
        a.append_draft(session, &a.note.get_untracked());
    }
    a.nav.expanded.set(false);
    a.send(Event::Submit(action.clone()));
}

fn decision(a: Ui, sid: &str, secondary: bool, expired: bool) -> View {
    let snap = a.status.get();
    let Some(book) = &snap.view else {
        return view();
    };
    let Some(s) = book.sessions.get(sid) else {
        return view();
    };
    let p = palette();
    let compact = narrow_pane(a);
    let mut section = view().gap_2().pb_3();
    if !compact {
        section = section.pl(px(38.));
    }
    if let Some(approval) = &s.approval {
        let fingerprint = approval.fingerprint();
        let project = &book.projects[&s.project];
        let node = &book.nodes[&s.node];
        let until = approval.expires;
        let valid = s.pending_approval(book.epoch, now()).is_some();
        let deadline = text(move || {
            let remaining = until.saturating_sub(a.second.get());
            if !valid || remaining == 0 {
                return a.t("请求已失效", "Request expired").to_owned();
            }
            let mins = remaining / 60;
            let secs = remaining % 60;
            format!(
                "{} · {}",
                state_name(a, State::Approval),
                if a.zh.get() {
                    format!("剩余 {mins}:{secs:02}")
                } else {
                    format!("{mins}:{secs:02} left")
                }
            )
        })
        .text_size(px(13.))
        .text_color(p.soft);
        let mut card = panel().border_color(p.edge).gap_3();
        let detail = view()
            .gap_2()
            .bg(p.base)
            .rounded(px(9.))
            .border_1()
            .border_color(p.line)
            .p_3()
            .child(
                row()
                    .items_start()
                    .child(icon(Icon::Terminal, 16., p.soft))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .selectable(true)
                            .child(command_text(approval.detail.clone())),
                    ),
            )
            .child(
                row()
                    .items_start()
                    .child(icon(Icon::Monitor, 15., p.soft))
                    .child(help(format!("{} · {}", node.name, project.name)).flex_1()),
            );
        card = card
            .child(
                row()
                    .items_start()
                    .child(tile(Icon::Approval, p.amber, p.amber_bg))
                    .child(
                        view()
                            .flex_1()
                            .gap_1()
                            .child(heading(approval.action.clone()).text_size(px(16.)))
                            .child(deadline),
                    ),
            )
            .child(detail);
        let expanded = a.nav.expanded.get();
        let answer = [true, false]
            .into_iter()
            .find(|allow| a.confirmation.get() == format!("decision:{fingerprint}:{allow}"));
        if expanded || answer.is_some() {
            let mut facts = view().gap_1().child(help(a.t(
                "决定仅适用于上面的请求，不授予后续权限。",
                "This decision applies to this request only.",
            )));
            let caution=match approval.action.as_str(){
                "Codex · 执行命令"=>a.t("命令可能修改文件或访问网络。执行范围取决于执行端的权限。","Commands may write files or access the network with the manager’s permissions."),
                "确认调度 · Review plan"=>a.t("批准后将按上面的顺序调度任务。请逐项核对。","Approval schedules the listed work. Check each step."),
                _=>a.t("请核对实际操作。影响范围不清楚时请拒绝。","Verify the action. Deny if its effects are unclear."),
            };
            facts = facts.child(help(caution).text_color(p.amber));
            if !project.directory.is_empty()
                && book.grant(&snap.device, now()).is_ok_and(|g| g.admin())
            {
                facts = facts.child(help(format!(
                    "{} · {}",
                    a.t("项目目录", "Project folder"),
                    project.directory
                )));
            }
            facts = facts.child(small(format!(
                "{} · {}",
                a.t("请求指纹", "Request fingerprint"),
                &fingerprint[..12]
            )));
            card = card.child(facts);
        }
        let status = snap.decisions.get(&approval.id);
        if secondary {
            card = card.child(help(a.t(
                "对照栏只读，请在主栏核对。",
                "Compare only. Open in the main pane to decide.",
            )));
        } else if snap.trust_failure {
            card = card.child(
                help(a.t(
                    "身份校验失败，操作已阻断。",
                    "Trust check failed. Actions blocked.",
                ))
                .text_color(p.danger),
            );
        } else if let Some(status) = status {
            let hint = match status {
                bus::DecisionState::Accepted => a.t(
                    "已签收，正在同步执行状态。",
                    "Decision received. Syncing status.",
                ),
                bus::DecisionState::Unknown => a.t(
                    "回执未知，不会重复提交。请核对原请求。",
                    "Receipt unknown. Check the original request before continuing.",
                ),
                bus::DecisionState::Rejected => a.t(
                    "请求已被拒绝或失效，请刷新后核对。",
                    "Decision rejected or expired. Refresh to review.",
                ),
            };
            card = card.child(help(hint)).child(button(
                a.t("核对回执", "Check receipt"),
                false,
                move || a.send(Event::CheckReceipts),
            ));
        } else if expired || s.pending_approval(book.epoch, now()).is_none() {
            card = card.child(
                help(a.t(
                    "本次请求已失效，请等待新的请求。",
                    "This request is no longer valid. Wait for a new request.",
                ))
                .text_color(p.danger),
            );
            if !s.archived
                && book.grant(&snap.device, now()).is_ok_and(|g| {
                    g.role != melody_engine::domain::Role::Viewer
                        && g.permits("codex")
                        && g.allows(s)
                })
                && !book.verifiers.contains_key(&s.node)
            {
                let session = s.id.clone();
                let destination = book.id.clone();
                card = card.child(view().items_start().child(button(
                    a.t("起草重新申请", "Draft a new request"),
                    false,
                    move || {
                        let text = a.t(
                            "请重新核对操作内容和范围，再发起一次新的审批。",
                            "Please verify the action and its scope, then request a new approval.",
                        );
                        if !a.message.with_untracked(|body| body.ends_with(text))
                            && a.frame().view.as_ref().is_some_and(|v| v.id == destination)
                        {
                            a.append_draft(&session, text)
                        }
                    },
                )));
            }
        } else if !actionable(&snap, s) {
            card = card.child(help(if snap.trust_failure {
                a.t(
                    "身份校验失败，已阻断审批。",
                    "Trust check failed. Approval blocked.",
                )
            } else if !snap.online {
                a.t("离线时无法审批。", "Reconnect to review this request.")
            } else if snap.busy {
                a.t("正在等待执行端签收…", "Waiting for the executor…")
            } else {
                a.t(
                    "当前设备没有审批权限。",
                    "This device cannot approve requests.",
                )
            }));
        } else if let Some(allow) = answer {
            let space = book.id.clone();
            let action = Action::Decide {
                session: s.id.clone(),
                approval: approval.id.clone(),
                fingerprint,
                allow,
            };
            let label = if allow {
                a.t("确认批准一次", "Confirm once")
            } else {
                a.t("确认拒绝", "Confirm denial")
            };
            card = card.child(heading(if allow {
                a.t("确认仅批准本次请求？", "Allow this request once?")
            } else {
                a.t("确认拒绝本次请求？", "Deny this request?")
            }));
            if !allow {
                card = card
                    .child(field(
                        a,
                        a.note,
                        a.t(
                            "拒绝原因或下一步要求（可选）",
                            "Reason or next step (optional)",
                        ),
                        FieldKind::Text,
                    ))
                    .child(small(a.t(
                        "确认后追加到本会话草稿，不会自动发送。",
                        "Added to this draft on confirmation. Never sent automatically.",
                    )));
            }
            card = card.child(
                row()
                    .flex_wrap()
                    .justify_end()
                    .child(button(a.t("取消", "Cancel"), false, move || {
                        a.confirmation.set(String::new())
                    }))
                    .child(
                        button(label, true, move || submit_decision(a, &space, &action))
                            .test_id("confirm-decision"),
                    ),
            );
        } else {
            let yes = format!("decision:{fingerprint}:true");
            let no = format!("decision:{fingerprint}:false");
            let mut actions = row().gap_2().flex_wrap().justify_end();
            if compact {
                card = card.child(view().items_start().child(scope_link(a, expanded)));
            } else {
                actions =
                    actions.child(view().flex_1().items_start().child(scope_link(a, expanded)));
            }
            let mut deny = button(a.t("拒绝", "Deny"), false, move || {
                a.note.set(String::new());
                a.confirmation.set(no.clone())
            })
            .min_w(px(78.));
            let mut approve = command(
                Icon::Check,
                a.t("仅批准本次", "Allow once"),
                true,
                move || a.confirmation.set(yes.clone()),
            )
            .min_h(px(44.));
            if compact {
                deny = deny.flex_1();
                approve = approve.flex_1();
            }
            card = card.child(
                actions
                    .child(deny.test_id("deny-once"))
                    .child(approve.test_id("allow-once")),
            );
        }
        section = section.child(card);
    } else if s.state == State::Unconfirmed && (secondary || snap.trust_failure) {
        section = section.child(help(a.t("尚无执行结果", "Result not confirmed")));
    } else if s.state == State::Unconfirmed {
        section = section.child(
            panel()
                .child(heading(a.t("等待执行结果", "Awaiting execution status")))
                .child(help(a.t(
                    "暂时没有最终回执。核对原请求，不重复执行。",
                    "No final receipt yet. Check the original request without repeating it.",
                )))
                .child(command(
                    Icon::Retry,
                    a.t("核对结果", "Check status"),
                    false,
                    move || a.send(Event::CheckReceipts),
                )),
        );
    } else if !secondary
        && matches!(s.state, State::Running | State::Input)
        && let Some(turn) = &s.turn
    {
        let mut line = row().flex_wrap().child(badge(a, s.state));
        let marker = format!("stop:{turn}");
        if actionable(&snap, s) {
            if a.confirmation.get() == marker {
                section = section.child(help(format!(
                    "{} · {} · {}",
                    book.projects[&s.project].name,
                    s.title,
                    a.t(
                        "停止当前轮次不会撤回已完成的操作。",
                        "Stopping this turn will not undo completed actions."
                    )
                )));
                let action = Action::Stop {
                    session: s.id.clone(),
                    turn: turn.clone(),
                };
                line = line
                    .child(link(a.t("取消", "Cancel"), move || {
                        a.confirmation.set(String::new())
                    }))
                    .child(button(
                        a.t("确认停止本轮", "Stop this turn"),
                        false,
                        move || a.send(Event::Submit(action.clone())),
                    ));
            } else {
                line = line.child(link(a.t("请求停止", "Request stop"), move || {
                    a.confirmation.set(marker.clone())
                }));
            }
        }
        section = section.child(line);
    }
    flow_width(a, section)
}
fn scope_link(a: Ui, expanded: bool) -> View {
    let label = if expanded {
        a.t("收起权限范围", "Hide scope")
    } else {
        a.t("查看权限范围", "Review scope")
    };
    interactive(label, false, move || a.nav.expanded.update(|v| *v = !*v))
        .flex_row()
        .items_center()
        .gap_1()
        .child(icon(Icon::Info, 16., palette().soft))
        .child(help(label))
}
fn draft_actions(a: Ui, sid: &str) -> View {
    let snap = a.status.get();
    let Some(s) = snap.view.as_ref().and_then(|v| v.sessions.get(sid)) else {
        return view();
    };
    let mut column = view().px_3().gap_1();
    let target = Target::at(s);
    if a.anchor.get().is_some_and(|t| t != target) && !a.message.get().is_empty() {
        let key = sid.to_string();
        let caption = if s.turn.is_some() {
            a.t("改为补充当前轮次", "Target current turn")
        } else {
            a.t("改为新消息", "Start a new turn")
        };
        column = column.child(
            view()
                .gap_1()
                .p_2()
                .bg(palette().tint)
                .rounded(px(10.))
                .child(body(a.t(
                    "原轮次已变化，草稿未发送。",
                    "The turn changed. Your draft has not been sent.",
                )))
                .child(button(caption, false, move || {
                    a.edit(&key, a.message.get_untracked(), Some(target.clone()))
                })),
        );
    }
    for d in s
        .drafts
        .iter()
        .filter(|d| d.device != snap.device && d.body != a.message.get())
    {
        let key = sid.to_string();
        let text = d.body.clone();
        let anchor = d.target.clone();
        let title = snap
            .view
            .as_ref()
            .and_then(|v| v.devices.get(&d.device))
            .map(|g| g.name.as_str())
            .unwrap_or_else(|| a.t("另一台设备", "Other device"));
        let use_both = !a.message.get().is_empty();
        let preview = text.chars().take(56).collect::<String>();
        let label = if use_both {
            a.t("追加到本机草稿", "Append to draft")
        } else {
            a.t("使用草稿", "Use draft")
        };
        column = column.child(
            view()
                .gap_1()
                .p_1()
                .child(help(format!(
                    "{} · {}  {}",
                    title,
                    a.t("草稿", "Draft"),
                    preview
                )))
                .child(link(label, move || {
                    let mut local = a.message.get_untracked();
                    let update = if local.is_empty() {
                        Some(anchor.clone())
                    } else {
                        local.push('\n');
                        a.anchor.get_untracked()
                    };
                    local.push_str(&text);
                    a.edit(&key, local, update);
                })),
        );
    }
    column
}
fn composer(a: Ui, id: &str) -> View {
    let pointer = id.to_string();
    let session = id.to_owned();
    let draft = session.clone();
    let commit = session.clone();
    let composing = signal(false);
    let pending = stored(None::<Zeroizing<String>>);
    let initial = stored(None::<Target>);
    let generation = a.frame().generation;
    let p = palette();
    let input = text_input(a.t("给 Codex 发送消息…", "Write a message"))
        .w_full()
        .min_h(px(46.))
        .max_h(px(128.))
        .rounded(px(12.))
        .multiline(true)
        .bg(p.field)
        .focus_visible(move |s| {
            s.outline(px(2.))
                .outline_offset(px(1.))
                .outline_color(p.accent)
        })
        .text_color(p.ink)
        .text_size(px(16.))
        .px_3()
        .py_2()
        .test_id("composer")
        .placeholder_color(p.soft)
        .value(move || a.message.get())
        .on_composition_change(move |event: &Composition| {
            if event.composing {
                a.bus.touch();
                if !composing.get_untracked() {
                    initial.replace(
                        a.anchor
                            .get_untracked()
                            .or_else(|| a.current_target(&commit)),
                    );
                }
            }
            composing.set(event.composing);
            if !event.composing {
                let target = initial.replace(None);
                if let (Some(text), Some(target)) = (pending.replace(None), target)
                    && a.frame().generation == generation
                    && a.selected.get_untracked() == commit
                    && text.as_str() != a.message.get_untracked()
                {
                    a.edit(&commit, text.to_string(), Some(target));
                }
            }
        })
        .on_change(move |s: &str| {
            if composing.get_untracked() {
                pending.replace(Some(Zeroizing::new(s.to_owned())));
            } else {
                a.edit(&draft, s.into(), a.anchor.get_untracked());
            }
        });
    let send = move |queued: bool| {
        if composing.get_untracked()
            || !a.confirmation.with_untracked(|k| {
                if queued {
                    k == "queue"
                } else {
                    !matches!(k.as_str(), "queue" | "keep-draft")
                }
            })
            || a.page.get_untracked() != Page::Workspace
            || a.selected.get_untracked() != session
        {
            return;
        }
        let snapshot = a.frame();
        let Some(v) = snapshot.view.as_ref() else {
            return;
        };
        let Some(s) = v.sessions.get(&session) else {
            return;
        };
        if snapshot.busy
            || snapshot.trust_failure
            || snapshot.syncing
            || snapshot.online == queued
            || (queued && s.turn.is_some())
            || s.archived
            || snapshot.generation != generation
            || snapshot.sending.get(&session) == Some(&melody_engine::sdk::Delivery::Unconfirmed)
            || v.verifiers.contains_key(&s.node)
            || !v.grant(&snapshot.device, now()).is_ok_and(|g| {
                g.role != melody_engine::domain::Role::Viewer && g.permits("codex") && g.allows(s)
            })
        {
            return;
        }
        let text = a.message.get_untracked();
        if text.trim().is_empty()
            || s.state.busy() && !matches!(s.state, State::Input | State::Running)
        {
            return;
        }
        if a.anchor.get_untracked().is_none_or(|t| t != Target::at(s)) {
            a.alert.set(
                a.t("请先确认新的发送目标。", "Confirm the new turn first.")
                    .into(),
            );
            return;
        }
        let request = Action::Send {
            session: session.clone(),
            text,
            generation: s.generation,
            turn: s.turn.clone(),
        };
        a.send(if queued {
            Event::QueueMessage(request)
        } else {
            Event::Submit(request)
        });
    };
    #[cfg(windows)]
    {
        let send = send.clone();
        on_key_with(
            "ctrl+enter",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                if a.confirmation.get_untracked().is_empty()
                    && !a.nav.menu.get_untracked()
                    && !a.nav.switcher.get_untracked()
                {
                    send(false);
                }
            },
        );
    }
    let id = id.to_owned();
    let action_id = id.clone();
    let status_id = id.clone();
    let editor = view()
        .gap_1()
        .border_1()
        .border_color(p.edge)
        .rounded(px(14.))
        .bg(p.field)
        .p_1()
        .child(input)
        .child(dynamic(move || {
            use melody_engine::sdk::Delivery;
            let snap = a.status.get();
            let Some(v) = &snap.view else { return view() };
            let Some(s) = v.sessions.get(&action_id) else {
                return view();
            };
            let text = a.message.get();
            let delivery = snap.sending.get(&action_id);
            let blocked = snap.trust_failure
                || snap.busy
                || snap.syncing
                || s.archived
                || delivery == Some(&Delivery::Unconfirmed)
                || s.state.busy() && !matches!(s.state, State::Input | State::Running)
                || (!snap.online && s.turn.is_some())
                || a.anchor.get().is_some_and(|t| t != Target::at(s));
            let disabled = blocked || text.trim().is_empty();
            let mut bottom = row()
                .pl_2()
                .pr_1()
                .pb_1()
                .child(icon(Icon::Folder, 15., p.soft))
                .child(
                    small(v.projects[&s.project].name.clone())
                        .flex_1()
                        .truncate(),
                );
            let queue = a.confirmation.get();
            if matches!(queue.as_str(), "queue" | "keep-draft") {
                let keep = button(a.t("保留草稿", "Keep draft"), false, move || {
                    a.confirmation.set(String::new())
                });
                if !composing.get() && !disabled && !snap.online && queue == "queue" {
                    let send = send.clone();
                    let confirm = button(a.t("确认排队", "Confirm queue"), true, move || {
                        send(true)
                    });
                    if narrow_pane(a) {
                        return view()
                            .gap_1()
                            .p_1()
                            .child(bottom)
                            .child(row().child(confirm.flex_1()).child(keep.flex_1()));
                    }
                    bottom = bottom.child(confirm);
                }
                bottom = bottom.child(keep.min_w(px(132.)));
            } else if composing.get() {
                bottom = bottom.child(help(a.t("请先选词", "Finish typing")));
            } else if disabled {
                let label = if blocked {
                    a.t("暂不可发送", "Unavailable")
                } else {
                    a.t("发送", "Send")
                };
                bottom = bottom.child(
                    view()
                        .min_h(px(target_size()))
                        .w(px(target_size()))
                        .rounded(px(8.))
                        .bg(p.tint)
                        .items_center()
                        .justify_center()
                        .role(AccessibilityRole::Button)
                        .label(label)
                        .accessibility_state(nsh_core::AccessibilityState {
                            disabled: true,
                            ..Default::default()
                        })
                        .child(icon(Icon::Send, 17., p.soft)),
                );
            } else if !snap.online {
                bottom = bottom.child(button(
                    a.t("离线排队", "Queue offline"),
                    false,
                    move || a.confirmation.set("queue".into()),
                ));
            } else {
                let send = send.clone();
                bottom = bottom.child(
                    interactive(a.t("发送", "Send"), false, move || send(false))
                        .test_id("send-message")
                        .w(px(target_size()))
                        .items_center()
                        .justify_center()
                        .bg(p.accent)
                        .hover(move |v| v.bg(p.hover))
                        .active(move |v| v.bg(p.pressed))
                        .focus_visible(move |v| {
                            v.bg(p.accent)
                                .outline(px(2.))
                                .outline_offset(px(-3.))
                                .outline_color(p.base)
                        })
                        .child(icon(Icon::Send, 18., p.field)),
                );
            }
            bottom
        }));
    let compact = narrow_pane(a);
    flow_width(
        a,
        view()
            .pt_1()
            .pb(px(if compact { 6. } else { 18. }))
            .gap_1()
            .child(dynamic(move || draft_actions(a, &pointer)))
            .child(dynamic(move || {
                use melody_engine::sdk::Delivery;
                let snap = a.status.get();
                let Some(s) = snap.view.as_ref().and_then(|v| v.sessions.get(&status_id)) else {
                    return view();
                };
                let hint = if snap.trust_failure {
                    a.t(
                        "身份异常，不能发送。",
                        "Trust check failed. Sending blocked.",
                    )
                } else if s.archived {
                    a.t(
                        "已归档。恢复会话后可发送。",
                        "Restore the archived session to send.",
                    )
                } else if snap.sending.get(&status_id) == Some(&Delivery::Unconfirmed) {
                    a.t(
                        "该消息尚无回执，请先核对。",
                        "No receipt yet. Check before retrying.",
                    )
                } else if s.state == State::Approval {
                    a.t(
                        "可先写草稿，处理审批后再发送。",
                        "Write a draft while approval is pending.",
                    )
                } else if s.state == State::Unconfirmed || s.state == State::Queued {
                    a.t(
                        "等待执行端更新，草稿不会自动发送。",
                        "Waiting for an update. Drafts are not sent automatically.",
                    )
                } else if snap.syncing {
                    a.t("连接完成后可发送。", "Connect to send.")
                } else if a.confirmation.get() == "keep-draft" {
                    a.t(
                        "连接状态已变化，已取消排队。草稿未发送。",
                        "Connection changed. Queue request cancelled. Your draft is unsent.",
                    )
                } else if !snap.online && a.confirmation.get() == "queue" {
                    a.t(
                        "排队后将在恢复连接时提交。",
                        "Queued messages are delivered after reconnection.",
                    )
                } else if !snap.online {
                    a.t(
                        "离线，草稿不会自动发送。",
                        "Offline. Drafts will not be sent automatically.",
                    )
                } else if s.state == State::Running {
                    a.t(
                        "发送将补充到当前轮次。",
                        "Sends an update to the current turn.",
                    )
                } else {
                    ""
                };
                if hint.is_empty() {
                    return view();
                }
                view().px_1().child(small(hint))
            }))
            .child(editor),
    )
}
fn search(a: Ui) -> View {
    let p = palette();
    let placeholder = a.t(
        "搜索会话、项目或已缓存的消息",
        "Search sessions, projects or cached messages",
    );
    let cached = computed(move || a.status.with(|s| s.partial));
    effect(move || {
        let query = a.nav.search.get();
        let _ = cached.get();
        if !query.trim().is_empty() {
            drop(set_timeout(Duration::from_millis(160), move || {
                if a.page.get_untracked() == Page::Find
                    && a.nav.search.get_untracked() == query
                    && a.frame().unlocked
                {
                    a.send(Event::Search(Zeroizing::new(query)));
                }
            }));
        }
    });
    view()
        .gap_3()
        .child(
            row()
                .border_1()
                .border_color(p.edge)
                .rounded(px(10.))
                .px_3()
                .child(icon(Icon::Search, 19., p.soft))
                .child(
                    text_input(placeholder)
                        .auto_focus(true)
                        .test_id("global-search")
                        .flex_1()
                        .min_w(px(0.))
                        .min_h(px(48.))
                        .py_2()
                        .text_size(px(16.))
                        .text_color(p.ink)
                        .placeholder_color(p.soft)
                        .auto_correct(false)
                        .focus_visible(move |s| {
                            s.outline(px(2.))
                                .outline_offset(px(-2.))
                                .outline_color(p.accent)
                        })
                        .value(move || a.nav.search.get())
                        .on_change(move |value: &str| {
                            a.bus.touch();
                            a.nav.search.set(value.to_owned());
                        }),
                )
                .child(tool(
                    Icon::Close,
                    a.t("清空搜索", "Clear search"),
                    move || a.nav.search.set(String::new()),
                )),
        )
        .child(help(a.t(
            "仅搜索这台设备上已缓存、当前获准访问的内容。其他历史记录可能尚未缓存。",
            "Only authorized history cached here is searched. Older messages may be missing.",
        )))
        .child(dynamic(move || {
            let snap = a.status.get();
            let query = a.nav.search.get();
            let mut results = view().gap_2().child(older_history(a));
            if query.trim().is_empty() {
                return results;
            }
            let hash = checksum(query.as_bytes());
            let Some((_, hits)) = snap.search.as_ref().filter(|(key, _)| *key == hash) else {
                return results.child(help(a.t("正在搜索…", "Searching…")));
            };
            let mut count = 0;
            for hit in hits.iter().filter(|d| permitted(&snap, d)) {
                let Some(space) = snap.spaces.iter().find(|s| s.id == hit.space) else {
                    continue;
                };
                let Some(item) = hit.session_id().and_then(|id| space.titles.get(id)) else {
                    continue;
                };
                count += 1;
                let label = format!(
                    "{} · {} · {}",
                    space.label,
                    space.project_for(item),
                    item.name
                );
                let target = hit.clone();
                results = results
                    .child(
                        interactive(&label, false, move || a.visit(target.clone()))
                            .p_3()
                            .flex_row()
                            .gap_3()
                            .items_center()
                            .child(icon(Icon::Message, 17., p.soft))
                            .child(
                                view()
                                    .flex_1()
                                    .gap_1()
                                    .child(heading(item.name.clone()))
                                    .child(small(format!(
                                        "{} · {} · {}",
                                        space.label,
                                        space.project_for(item),
                                        state_name(a, item.state)
                                    ))),
                            )
                            .child(icon(Icon::Right, 16., p.soft)),
                    )
                    .child(hairline());
            }
            if count == 0 {
                results = results.child(help(a.t(
                    "当前缓存没有匹配的会话。",
                    "No matching sessions in the local cache.",
                )));
            } else if hits.len() == 100 {
                results = results.child(help(a.t(
                    "只显示最近 100 条。可添加关键词缩小范围。",
                    "Showing the 100 most recent matches. Refine the query for more.",
                )));
            }
            results
        }))
}

pub(super) fn edit(a: Ui, page: Page) -> View {
    let snapshot = a.status.get_untracked();
    let Some(v) = &snapshot.view else {
        return view();
    };
    let mut content = view()
        .p_4()
        .gap_3()
        .w_full()
        .max_w(px(if page == Page::Compose { 590. } else { 800. }))
        .child(
            row()
                .child(tool(Icon::Back, a.t("返回", "Back"), move || {
                    a.back();
                }))
                .child(title(match page {
                    Page::Find => a.t("搜索", "Search"),
                    Page::Plans => a.t("会话详情", "Session details"),
                    Page::Receipts => a.t("审批回执", "Decision receipts"),
                    _ => a.t("新会话", "New session"),
                })),
        )
        .child(notice(a));
    match page {
        Page::Find => {
            content = content.child(search(a));
        }
        Page::Receipts => {
            content = content.child(dynamic(move || receipt_history(a)));
        }
        Page::Plans => {
            if let Some(session) = v.sessions.get(&a.selected.get()) {
                content = content.child(planning::details(a, v, session, &snapshot.device));
            }
        }
        _ => {
            content = content.child(composition::compose(a, v, &snapshot.device));
        }
    }
    view().flex_1().child(
        form_scroll()
            .flex_1()
            .child(view().items_center().w_full().child(content)),
    )
}
