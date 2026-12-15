use super::*;
use melody_engine::domain::{Author, Message, Session, State, Step, View as Book};
use std::collections::BTreeSet;

pub(super) fn sidebar(a: Ui) -> View {
    view().flex_1().child(dynamic(move || {
        let s = a.status.get();
        if let Some(v) = s.view.as_ref() {
            let mut content = view().gap_1().p_2().child(spaces(a, &s));
            if a.page.get() == Page::Manage {
                content = content.child(sub(a.t("管理", "Management"))).child(body(
                    a.t("查看设备、服务和授权", "Devices, services and access"),
                ));
            } else {
                content = content
                    .child(tab(
                        &format!("{}   {}", a.t("收件箱", "Inbox"), v.ordered(true).len()),
                        a.page.get() == Page::Inbox,
                        move || a.go(Page::Inbox),
                    ))
                    .child(grouped(a, v));
            }
            view()
                .flex_1()
                .child(scroll().flex_1().child(content))
                .child(
                    view()
                        .px_3()
                        .child(link(a.t("＋ 新会话", "＋ New session"), move || {
                            a.go(Page::Compose)
                        })),
                )
        } else {
            view().flex_1()
        }
    }))
}
fn spaces(a: Ui, s: &Snapshot) -> View {
    let mut result = view().gap_1();
    for (key, name, n) in &s.spaces {
        let id = key.clone();
        let selected = s.view.as_ref().is_some_and(|v| v.id == id);
        result = result.child(tab(&format!("{}  ·  {}", name, n), selected, move || {
            a.send(Event::Choose(id.clone()))
        }));
    }
    result
}
fn session_row(a: Ui, s: &Session, project: &str) -> View {
    let key = s.id.clone();
    let active = a.selected.get() == key;
    let p = palette();
    let title = if s.unread() {
        format!("●  {}", s.title)
    } else {
        s.title.clone()
    };
    let line = format!(
        "{}{}{}",
        project,
        if project.is_empty() { "" } else { "  ·  " },
        s.state.label(a.zh.get())
    );
    let label = format!("{title}  {line}");
    let mut cell = view()
        .rounded(px(10.))
        .px_3()
        .gap_1()
        .cursor_pointer()
        .bg(if active { p.tint } else { p.base })
        .role(AccessibilityRole::Button)
        .label(label)
        .focusable(true)
        .hover(move |v| v.bg(p.tint))
        .on_press(move || a.open(&key));
    cell = match a.density.get() {
        0 => cell.py_1(),
        2 => cell.py_4(),
        _ => cell.py_2(),
    };
    cell.child(
        body(title)
            .font_weight(if active {
                FontWeight::BOLD
            } else {
                FontWeight::MEDIUM
            })
            .truncate(),
    )
    .child(if s.state.waiting() {
        sub(line)
    } else {
        help(line)
    })
}
fn grouped(a: Ui, v: &Book) -> View {
    let mut group = view().gap_1();
    if let Some(bot) = v.primary_bot.as_ref().and_then(|id| v.bots.get(id)) {
        group = group.child(view().px_3().pt_3().child(sub(a.t("主 Bot", "Lead bot"))));
        if let Some(main) = bot.main.as_ref().and_then(|id| v.sessions.get(id)) {
            group = group.child(session_row(a, main, ""));
        } else {
            group = group.child(help(a.t("未设置主会话", "No main session")));
        }
    }
    let rows = v.ordered(false);
    for project in v.projects.values() {
        let mut entries = view()
            .gap_1()
            .child(view().px_3().pt_4().child(sub(project.name.clone())));
        for s in &rows {
            if s.project == project.id && s.bot.is_some() && s.bot != v.primary_bot {
                entries = entries.child(session_row(a, s, ""));
            }
        }
        group = group.child(entries);
    }
    let standalone: Vec<_> = rows.into_iter().filter(|s| s.bot.is_none()).collect();
    if !standalone.is_empty() {
        group = group.child(
            view()
                .px_3()
                .pt_4()
                .child(sub(a.t("独立会话", "Independent"))),
        );
        for s in standalone {
            group = group.child(session_row(a, s, &v.projects[&s.project].name));
        }
    }
    group
}
pub(super) fn main(a: Ui) -> View {
    if a.page.get() == Page::Inbox {
        return view().flex_1().child(
            scroll()
                .flex_1()
                .child(dynamic(move || inbox(a, a.status.get()))),
        );
    }
    let id = a.selected.get();
    if narrow() && id.is_empty() {
        return view()
            .flex_1()
            .child(
                row().p_4().justify_between().child(brand()).child(
                    row()
                        .child(link(a.t("搜索", "Find"), move || a.go(Page::Find)))
                        .child(button(a.t("新建", "New"), true, move || {
                            a.go(Page::Compose)
                        })),
                ),
            )
            .child(scroll().flex_1().child(dynamic(move || {
                let snapshot = a.status.get();
                let mut column = view()
                    .p_3()
                    .gap_1()
                    .child(spaces(a, &snapshot))
                    .child(connection(a, &snapshot));
                if let Some(v) = &snapshot.view {
                    column = column.child(grouped(a, v));
                }
                column
            })));
    }
    if id.is_empty() {
        return view().flex_1().child(
            scroll()
                .flex_1()
                .child(dynamic(move || inbox(a, a.status.get()))),
        );
    }
    let mut root = view().flex_1();
    if !narrow() {
        root = root.child(tabs(a));
    }
    let mut panes = view()
        .flex_1()
        .flex_row()
        .child(conversation(a, &id, false));
    let split = a.split.get();
    if !narrow() && !split.is_empty() && id != split {
        panes = panes.child(
            view()
                .flex_1()
                .border_l_1()
                .border_color(palette().line)
                .child(conversation(a, &split, true)),
        );
    }
    root.child(panes)
}
fn tabs(a: Ui) -> View {
    let mut tabs = row()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(palette().line);
    let current = a.selected.get();
    let state = a.status.get_untracked();
    let items = a.tabs.get();
    if let Some(v) = state.view.as_ref() {
        for id in items.iter().rev().take(4).rev() {
            if let Some(s) = v.sessions.get(id) {
                let sid = id.clone();
                let close = id.clone();
                tabs = tabs.child(
                    row()
                        .flex_1()
                        .child(view().flex_1().child(tab(
                            &s.title.chars().take(14).collect::<String>(),
                            *id == current,
                            move || a.open(&sid),
                        )))
                        .child(link("×", move || {
                            a.tabs.update(|ids| ids.retain(|x| x != &close));
                            if a.selected.get_untracked() == close {
                                if let Some(next) = a.tabs.get_untracked().last() {
                                    a.open(next)
                                } else {
                                    a.selected.set(String::new())
                                }
                            }
                        })),
                );
            }
        }
    }
    tabs.child(link("＋", move || a.go(Page::Compose)))
        .child(link(a.t("搜索", "Find"), move || a.go(Page::Find)))
}
fn connection(a: Ui, s: &Snapshot) -> View {
    let line = if s.online {
        format!("{}  ·  {}", a.t("已连接", "Connected"), s.route)
    } else if s.synced == 0 {
        a.t("正在核对连接与待办…", "Checking for updates…").into()
    } else {
        format!(
            "{}  ·  {} s",
            a.t("离线，上次同步距今", "Offline, last sync"),
            now().saturating_sub(s.synced)
        )
    };
    let mut v = view().gap_1().child(help(line));
    if !s.online && s.synced != 0 {
        v = v.child(button(a.t("重新连接", "Reconnect"), false, move || {
            a.send(Event::Retry)
        }))
    }
    if s.outbox > 0 {
        v = v.child(sub(format!(
            "{}  ·  {}",
            a.t("待核对操作", "Unresolved"),
            s.outbox
        )));
    }
    v
}
fn inbox(a: Ui, s: Arc<Snapshot>) -> View {
    let mut content = view()
        .w_full()
        .max_w(px(880.))
        .p_5()
        .gap_4()
        .child(
            row()
                .justify_between()
                .child(title(a.t("收件箱", "Inbox")))
                .child(link(a.t("搜索", "Find"), move || a.go(Page::Find))),
        )
        .child(connection(a, &s));
    if let Some(v) = s.view.as_ref() {
        content = content.child(spaces(a, &s));
        let waiting = v.ordered(true);
        if !s.pending.is_empty() {
            content = content.child(button(
                a.t("核对新设备", "Verify device"),
                true,
                move || a.go(Page::Manage),
            ));
        }
        if waiting.is_empty() && s.pending.is_empty() && s.online {
            content = content.child(
                panel()
                    .child(sub(a.t("当前工作区没有待办", "Nothing pending here")))
                    .child(help(a.t(
                        "等待输入和授权的会话都会出现在这里。",
                        "Requests for input and approval appear here.",
                    ))),
            );
        }
        for session in waiting {
            let project = &v.projects[&session.project].name;
            let mut card = panel()
                .child(sub(format!("{}  /  {}", v.name, project)))
                .child(session_row(a, session, &v.nodes[&session.node].name));
            if let Some(ap) = session.approval.as_ref() {
                card = card.child(body(ap.action.clone()));
            }
            let id = session.id.clone();
            content = content.child(card.child(button(
                a.t("查看并处理", "Review request"),
                true,
                move || a.open(&id),
            )));
        }
        let active: Vec<_> = v
            .ordered(false)
            .into_iter()
            .filter(|s| !s.state.waiting() && s.state != State::Idle)
            .collect();
        if !active.is_empty() {
            content = content.child(sub(a.t("最近动态", "Recent activity")));
            for s in active {
                content = content.child(session_row(a, s, &v.projects[&s.project].name));
            }
        } else if !narrow() {
            content = content.child(button(
                a.t("新建独立会话", "Start a session"),
                true,
                move || a.go(Page::Compose),
            ));
        }
    }
    view().w_full().items_center().child(content)
}
fn bubble(a: Ui, m: &Message) -> View {
    let p = palette();
    let who = match m.author {
        Author::Agent => "Codex",
        Author::User => a.t("你", "You"),
        Author::System => a.t("执行记录", "Activity"),
    };
    let mut area = view().w_full().items_start().px_4().py_2();
    let mut inner = view().gap_1().max_w(px(860.));
    if m.author == Author::User {
        area = area.items_end();
        inner = inner.bg(p.tint).rounded(px(14.)).p_3();
    }
    let contents = if m.author == Author::System {
        help(m.body.clone())
    } else {
        body(m.body.clone())
    };
    area.child(inner.selectable(true).child(sub(who)).child(contents))
}
fn conversation(a: Ui, id: &str, secondary: bool) -> View {
    let sid = id.to_string();
    let key = id.to_string();
    let k = id.to_string();
    let count = move || {
        a.status.with(|st| {
            st.view
                .as_ref()
                .and_then(|v| v.sessions.get(&sid))
                .map_or(0, |s| s.messages.len())
        })
    };
    let feed = list(count, move |at| {
        let key = key.clone();
        view().child(dynamic(move || {
            let index = at.index();
            a.status.with(|st| {
                st.view
                    .as_ref()
                    .and_then(|v| v.sessions.get(&key))
                    .and_then(|s| s.messages.get(index))
                    .map(|m| bubble(a, m))
                    .unwrap_or_else(view)
            })
        }))
    })
    .initial_scroll_at_end()
    .flex_1();
    let selected = id.to_string();
    let caption = id.to_string();
    let mut column = view()
        .flex_1()
        .child(dynamic(move || header(a, &caption, secondary)))
        .child(feed)
        .child(dynamic(move || decision(a, &k)))
        .child(notice(a));
    if secondary {
        column = column.child(link(
            a.t("在主栏打开", "Open in main pane"),
            move || a.open(&selected),
        ));
    } else {
        column = column.child(composer(a, id));
    }
    column
}
fn header(a: Ui, id: &str, secondary: bool) -> View {
    let snap = a.status.get();
    let Some(v) = &snap.view else { return view() };
    let Some(s) = v.sessions.get(id) else {
        return view().child(help(a.t("会话不可用", "Session unavailable")));
    };
    let mut line = row()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(palette().line);
    if narrow() {
        line = line.child(link("‹", move || a.go(Page::Workspace)));
    }
    line = line.child(
        view()
            .flex_1()
            .gap_1()
            .child(
                body(s.title.clone())
                    .font_weight(FontWeight::BOLD)
                    .truncate(),
            )
            .child(help(format!(
                "{}  ·  {}  ·  {}",
                v.projects[&s.project].name,
                v.nodes[&s.node].name,
                s.state.label(a.zh.get())
            ))),
    );
    if !snap.online {
        line = line.child(link(a.t("重连", "Retry"), move || a.send(Event::Retry)));
    }
    if secondary {
        return line.child(link("×", move || a.split.set(String::new())));
    }
    if !narrow() {
        let second = s.id.clone();
        line = line.child(link(a.t("分屏", "Split"), move || {
            if !a.split.get_untracked().is_empty() {
                a.split.set(String::new());
                return;
            }
            let tabs = a.tabs.get_untracked();
            let other = tabs
                .iter()
                .find(|key| *key != &second)
                .cloned()
                .or_else(|| {
                    a.bus
                        .snapshot()
                        .view
                        .as_ref()?
                        .sessions
                        .keys()
                        .find(|key| *key != &second)
                        .cloned()
                });
            if let Some(other) = other {
                a.split.set(other);
            }
        }));
        #[cfg(windows)]
        {
            let sid = s.id.clone();
            line = line.child(link(a.t("独立窗口", "Window"), move || {
                let item = sid.clone();
                let _ = nsh_core::element::desktop::open_window(
                    app_window()
                        .id(melody_engine::domain::id())
                        .title("Melody")
                        .default_size(size(px(880.), px(690.)))
                        .content(move || surface(Some(item.clone()))),
                );
            }));
        }
    }
    line.child(link(a.t("详情", "Details"), move || a.go(Page::Plans)))
}
fn decision(a: Ui, sid: &str) -> View {
    let snap = a.status.get();
    let Some(book) = &snap.view else {
        return view();
    };
    let Some(s) = book.sessions.get(sid) else {
        return view();
    };
    if let Some(approval) = &s.approval {
        let build = |allow| Action::Decide {
            session: s.id.clone(),
            approval: approval.id.clone(),
            fingerprint: approval.fingerprint(),
            allow,
        };
        let (yes, no) = (build(true), build(false));
        let mut detail = panel()
            .child(sub(format!(
                "{}  /  {}  /  {}",
                book.name, book.projects[&s.project].name, book.nodes[&s.node].name
            )))
            .child(body(approval.action.clone()))
            .child(
                scroll()
                    .max_h(px(158.))
                    .child(view().selectable(true).child(body(approval.detail.clone()))),
            );
        if snap.online && approval.expires > now() && !snap.busy {
            detail = detail.child(
                row()
                    .child(button(
                        a.t("仅批准本次", "Allow once"),
                        true,
                        move || a.send(Event::Submit(yes.clone())),
                    ))
                    .child(button(a.t("拒绝", "Deny"), false, move || {
                        a.send(Event::Submit(no.clone()))
                    })),
            );
        } else {
            detail = detail.child(help(a.t("正在核对请求有效性", "Checking request")));
        }
        return view().px_3().child(detail);
    }
    let mut line = view();
    if s.state == State::Unconfirmed {
        line = line.px_4().py_2().child(sub(a.t(
            "结果待确认，不会自动重试",
            "Result unknown. No automatic retry.",
        )));
    }
    if matches!(s.state, State::Running | State::Input)
        && let Some(turn) = &s.turn
    {
        let action = Action::Stop {
            session: s.id.clone(),
            turn: turn.clone(),
        };
        line = line.child(link(a.t("请求停止", "Request stop"), move || {
            a.send(Event::Submit(action.clone()))
        }));
    }
    line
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
    let p = palette();
    let input = nsh_core::element::input()
        .flex_1()
        .min_h(px(46.))
        .max_h(px(128.))
        .rounded(px(12.))
        .multiline(true)
        .bg(p.field)
        .border_1()
        .border_color(p.soft)
        .text_color(p.ink)
        .text_size(px(16.))
        .px_3()
        .py_2()
        .placeholder(a.t("输入消息或补充要求", "Write a message"))
        .placeholder_color(p.soft)
        .value(move || a.message.get())
        .on_change(move |s: &str| {
            a.edit(&draft, s.into(), a.anchor.get_untracked());
        });
    let send = move || {
        let snapshot = a.bus.snapshot();
        if snapshot.busy {
            return;
        }
        let Some(s) = snapshot
            .view
            .as_ref()
            .and_then(|v| v.sessions.get(&session))
        else {
            return;
        };
        let text = a.message.get_untracked();
        if text.trim().is_empty() {
            return;
        }
        if s.state.busy() && !matches!(s.state, State::Input | State::Running) {
            a.alert.set(
                a.t("请先核对当前请求", "Check the active request first")
                    .into(),
            );
            return;
        }
        if a.anchor.get_untracked().is_none_or(|t| t != Target::at(s)) {
            a.alert.set(
                a.t("请先确认新的发送目标。", "Confirm the new turn first.")
                    .into(),
            );
            return;
        }
        a.send(Event::Submit(Action::Send {
            session: session.clone(),
            text,
            generation: s.generation,
            turn: s.turn.clone(),
        }));
    };
    view()
        .child(dynamic(move || draft_actions(a, &pointer)))
        .child(row().px_3().pb_3().pt_1().child(input).child(button(
            a.t("发送", "Send"),
            true,
            send,
        )))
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
        .max_w(px(800.))
        .child(
            row()
                .child(link(a.t("返回", "Back"), move || {
                    a.page.set(Page::Workspace)
                }))
                .child(title(match page {
                    Page::Find => a.t("搜索", "Search"),
                    Page::Plans => a.t("会话详情", "Session details"),
                    _ => a.t("新会话", "New session"),
                })),
        )
        .child(notice(a));
    match page {
        Page::Find => {
            content = content
                .child(field(
                    a,
                    a.query,
                    a.t("搜索已缓存的消息", "Search cached history"),
                    false,
                ))
                .child(help(a.t(
                    "仅显示本机已缓存且有权访问的内容。",
                    "Results reflect authorized local history only.",
                )))
                .child(dynamic(move || {
                    let query = a.query.get();
                    let snapshot = a.status.get();
                    let mut results = view().gap_2();
                    if let Some(v) = &snapshot.view {
                        for s in v.search(&query) {
                            results =
                                results.child(session_row(a, s, &v.projects[&s.project].name));
                        }
                    }
                    results
                }));
        }
        Page::Plans => {
            if let Some(session) = v.sessions.get(&a.selected.get_untracked()) {
                let sid = session.id.clone();
                content = content
                    .child(title(session.title.clone()))
                    .child(help(format!(
                        "{}  ·  {}",
                        v.name, v.projects[&session.project].name
                    )));
                for bot in v.bots.values().filter(|b| b.project == session.project) {
                    let action = if session.bot.as_ref() == Some(&bot.id) {
                        Action::Main {
                            bot: bot.id.clone(),
                            session: Some(sid.clone()),
                        }
                    } else {
                        Action::Associate {
                            session: sid.clone(),
                            bot: Some(bot.id.clone()),
                        }
                    };
                    let label = if matches!(action, Action::Main { .. }) {
                        a.t("设为主会话", "Make main")
                    } else {
                        a.t("关联", "Associate")
                    };
                    content = content.child(button(
                        &format!("{} · {}", bot.name, label),
                        false,
                        move || a.send(Event::Submit(action.clone())),
                    ));
                }
                if session.bot.is_some() {
                    let mut goals = Vec::new();
                    for project in v
                        .projects
                        .values()
                        .filter(|p| session.bot == v.primary_bot || p.id == session.project)
                    {
                        let bot = v.bots.values().find(|b| {
                            b.project == project.id && Some(&b.id) != v.primary_bot.as_ref()
                        });
                        goals.push(Step {
                            project: project.id.clone(),
                            node: None,
                            bot: bot.map(|b| b.id.clone()),
                            required: BTreeSet::new(),
                            goal: String::new(),
                            depends_on: vec![],
                        });
                    }
                    let parent = sid.clone();
                    content = content.child(
                        panel()
                            .child(sub(a.t("项目调度", "Project delegation")))
                            .child(help(
                                goals
                                    .iter()
                                    .map(|x| v.projects[&x.project].name.clone())
                                    .collect::<Vec<_>>()
                                    .join(" · "),
                            ))
                            .child(field(
                                a,
                                a.query,
                                a.t("为以上各项目指定同一目标", "Goal for each project above"),
                                false,
                            ))
                            .child(button(
                                a.t("分派到各项目", "Delegate to projects"),
                                true,
                                move || {
                                    let mut steps = goals.clone();
                                    for step in &mut steps {
                                        step.goal = a.query.get_untracked();
                                    }
                                    a.send(Event::Submit(Action::Plan {
                                        parent: parent.clone(),
                                        version: "current".into(),
                                        steps,
                                    }));
                                },
                            )),
                    );
                }
                for job in v.jobs.values().filter(|j| j.parent.as_ref() == Some(&sid)) {
                    if let Some(child) = v.sessions.get(&job.session) {
                        content =
                            content.child(session_row(a, child, &v.projects[&child.project].name));
                    }
                }
                let arch = Action::Archive {
                    session: sid.clone(),
                    archived: !session.archived,
                };
                content = content.child(link(
                    a.t("归档 / 恢复", "Archive / restore"),
                    move || a.send(Event::Submit(arch.clone())),
                ));
            }
        }
        _ => {
            content = content
                .child(field(a, a.query, a.t("会话名称", "Title"), false))
                .child(sub(
                    a.t("选择项目和执行设备", "Project and execution device")
                ));
            for p in v.projects.values() {
                for node in v.nodes.values() {
                    let project = p.id.clone();
                    let device = node.id.clone();
                    content = content.child(button(
                        &format!("{}  ·  {}", p.name, node.name),
                        false,
                        move || {
                            let title = a.query.get_untracked();
                            if title.trim().is_empty() {
                                a.alert.set(a.t("请输入名称", "Enter a title").into());
                                return;
                            }
                            a.send(Event::Submit(Action::Create {
                                project: project.clone(),
                                node: device.clone(),
                                title,
                                bot: None,
                            }));
                        },
                    ));
                }
            }
        }
    }
    view().flex_1().child(
        scroll()
            .flex_1()
            .child(view().items_center().w_full().child(content)),
    )
}
