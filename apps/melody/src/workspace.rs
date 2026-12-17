use super::*;
use melody_engine::domain::{Author, Session, State, View as Book};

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
                        &format!("{}   {}", a.t("收件箱", "Inbox"), s.count()),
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
    for space in &s.spaces {
        let id = space.id.clone();
        let selected = s.view.as_ref().is_some_and(|v| v.id == id);
        let mut label = space.label.clone();
        if space.count() > 0 {
            label.push_str(&format!("  ·  {}", space.count()));
        }
        if !space.trusted {
            label.push_str(a.t("  ·  已阻断", "  ·  Blocked"));
        } else if !space.verified && !selected {
            label.push_str(a.t("  ·  待核对", "  ·  Checking"));
        }
        result = result.child(tab(&label, selected, move || {
            if !selected {
                a.pending.set(None);
                a.send(Event::Choose(id.clone()));
            }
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
        .accessibility_state(nsh_core::AccessibilityState {
            selected: active,
            ..Default::default()
        })
        .focusable(true)
        .hover(move |v| v.bg(p.tint))
        .focus_visible(move |s| {
            s.bg(p.tint)
                .outline(px(2.))
                .outline_offset(px(-2.))
                .outline_color(p.accent)
        })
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
    let mut group = view().gap_1().child(
        row()
            .child(tab(
                a.t("项目", "Projects"),
                !a.timeline.get(),
                move || a.timeline.set(false),
            ))
            .child(tab(
                a.t("时间线", "Timeline"),
                a.timeline.get(),
                move || a.timeline.set(true),
            )),
    );
    let lead = v.primary_bot.as_ref().and_then(|id| v.bots.get(id));
    let pinned = lead
        .and_then(|bot| bot.main.as_ref())
        .and_then(|key| v.sessions.get(key))
        .filter(|s| !s.archived || s.state.waiting());
    let state = a.status.get();
    let grant = v.grant(&state.device, now()).ok();
    group = group.child(view().px_3().pt_3().child(sub(a.t("主 Bot", "Lead bot"))));
    if let Some(bot) = lead {
        if let Some(main) = pinned {
            group = group.child(session_row(a, main, &bot.name));
        } else {
            group = group.child(help(format!(
                "{} · {}",
                bot.name,
                a.t("未设置主会话", "No main session")
            )));
        }
        if grant
            .is_some_and(|g| g.role != melody_engine::domain::Role::Viewer && g.permits("codex"))
        {
            let id = bot.id.clone();
            group = group.child(link(
                a.t("新建主 Bot 会话", "Start lead conversation"),
                move || a.new_for(&id),
            ));
        }
    } else {
        group = group.child(help(if grant.is_some_and(|g| g.admin()) {
            a.t(
                "可从会话详情指定主 Bot",
                "Choose a lead bot in session details",
            )
        } else {
            a.t("暂无可用的主 Bot", "No lead bot available")
        }));
    }
    let rows = v.ordered(false);
    if a.timeline.get() {
        for session in rows {
            if pinned.is_none_or(|main| main.id != session.id) {
                group = group.child(session_row(a, session, &v.projects[&session.project].name));
            }
        }
        return group;
    }
    for project in v.projects.values() {
        let item = Destination {
            space: v.id.clone(),
            focus: TabFocus::Project(project.id.clone()),
        };
        let mut entries = view().gap_1().child(
            view()
                .pt_2()
                .items_start()
                .child(link(&project.name, move || a.follow(item.clone()))),
        );
        for s in &rows {
            if s.project == project.id
                && s.bot.is_some()
                && pinned.is_none_or(|main| main.id != s.id)
            {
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
                        .child(link(a.t("返回", "Back"), move || a.go(Page::Workspace)))
                        .child(title(p.name.clone())),
                )
                .child(help(snapshot.label(&v.id)));
            for session in v.ordered(false).into_iter().filter(|s| s.project == key) {
                content = content.child(session_row(a, session, ""));
            }
            content.child(notice(a))
        })))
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
    if a.compact.get() && id.is_empty() {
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
    let root = view().flex_1();
    let mut panes = view()
        .flex_1()
        .flex_row()
        .child(conversation(a, &id, false));
    let split = a.split.get();
    if !a.compact.get() && !split.is_empty() && id != split {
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
fn connection(a: Ui, s: &Snapshot) -> View {
    let line = if s.trust_failure {
        format!(
            "{} · {}",
            a.t(
                "信任校验未通过。请核对可信设备后重连。",
                "Trust check failed. Verify your device before retrying."
            ),
            s.problem
        )
    } else if s.online {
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
    if !s.online && (s.synced != 0 || s.trust_failure) {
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
        let incomplete = s.spaces.iter().any(|space| !space.verified);
        if incomplete {
            content = content.child(help(a.t(
                "部分工作区仍待核对，离线条目可能有更新。",
                "Some spaces are still syncing. Offline items may have changed.",
            )));
        }
        for space in s.spaces.iter().filter(|space| space.id != v.id) {
            if space.requests > 0 {
                let target = Destination {
                    space: space.id.clone(),
                    focus: TabFocus::Manage,
                };
                content = content.child(button(
                    &format!("{}  ·  {}", space.label, a.t("核对设备", "Verify device")),
                    false,
                    move || a.follow(target.clone()),
                ));
            }
            for pending in &space.waiting {
                let target = Destination {
                    space: space.id.clone(),
                    focus: TabFocus::Session(pending.id.clone()),
                };
                content = content.child(
                    panel()
                        .child(sub(format!("{}  /  {}", space.label, pending.project)))
                        .child(body(pending.title.clone()))
                        .child(help(format!(
                            "{}  ·  {}",
                            pending.node,
                            pending.state.label(a.zh.get())
                        )))
                        .child(button(
                            a.t("进入原会话", "Open session"),
                            false,
                            move || a.follow(target.clone()),
                        )),
                );
            }
        }
        if (!v.protected || v.protected_at == 0)
            && v.grant(&s.device, now()).is_ok_and(|g| g.admin())
        {
            content = content.child(link(
                a.t("恢复与备份尚未确认", "Check recovery and backup"),
                move || a.go(Page::Settings),
            ));
        }
        if !s.pending.is_empty() {
            content = content.child(button(
                a.t("核对新设备", "Verify device"),
                true,
                move || a.go(Page::Manage),
            ));
        }
        if s.count() == 0
            && !incomplete
            && s.online
            && s.uncertain + s.local_pending + s.rejected + s.staged == 0
        {
            content = content.child(
                panel()
                    .child(sub(a.t("所有工作区暂无待办", "No pending requests")))
                    .child(help(a.t(
                        "等待输入和授权的会话都会出现在这里。",
                        "Requests for input and approval appear here.",
                    ))),
            );
        }
        for session in waiting {
            let project = &v.projects[&session.project].name;
            let mut card = panel()
                .child(sub(format!("{}  /  {}", s.label(&v.id), project)))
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
        } else if !a.compact.get() {
            content = content.child(button(
                a.t("新建独立会话", "Start a session"),
                true,
                move || a.go(Page::Compose),
            ));
        }
    }
    view().w_full().items_center().child(content)
}
fn bubble(a: Ui, author: Author, live: bool, contents: impl Fn() -> String + 'static) -> View {
    let p = palette();
    let who = match author {
        Author::Agent if live => a.t("Codex · 生成中", "Codex · Live"),
        Author::Agent => "Codex",
        Author::User => a.t("你", "You"),
        Author::System => a.t("执行记录", "Activity"),
    };
    let mut area = view().w_full().items_start().px_4().py_2();
    let mut inner = view().gap_1().max_w(px(860.));
    if author == Author::User {
        area = area.items_end();
        inner = inner.bg(p.tint).rounded(px(14.)).p_3();
    }
    let contents = if author == Author::System {
        text(contents).text_size(px(14.)).text_color(p.soft)
    } else {
        text(contents).text_size(px(16.)).text_color(p.ink)
    };
    area.child(inner.selectable(true).child(sub(who)).child(contents))
}
fn conversation(a: Ui, id: &str, secondary: bool) -> View {
    let sid = id.to_string();
    let key = id.to_string();
    let k = id.to_string();
    let count = move || a.status.with(|st| st.message_count(&sid));
    #[cfg(windows)]
    let current = nsh_core::element::untracked(&count);
    let feed_id = key.clone();
    let feed = list(count, move |at| {
        let session = key.clone();
        let marker = computed(move || {
            let index = at.index();
            a.status.with(|state| {
                state
                    .message(&session, index)
                    .map(|m| (m.id.clone(), m.author.clone(), m.seq == 0))
            })
        });
        let session = key.clone();
        view().child(dynamic(move || {
            let Some((message, author, live)) = marker.get() else {
                return view();
            };
            let id = session.clone();
            #[cfg(windows)]
            let copy_id = message.clone();
            let row = bubble(a, author, live, move || {
                let index = at.index();
                a.status.with(|st| {
                    st.message(&id, index)
                        .filter(|m| m.id == message)
                        .map(|m| m.body.clone())
                        .unwrap_or_default()
                })
            });
            #[cfg(windows)]
            let row = desktop::message_menu(a, row, session.clone(), copy_id);
            row
        }))
    })
    .key_at(move |i| {
        a.status
            .with(|st| st.message(&feed_id, i).map(|m| m.id.clone()))
    })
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
        .child(planning::summary(a, id))
        .child(dynamic(move || decision(a, &k)))
        .child(notice(a));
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
    let mut line = row()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(palette().line);
    if a.compact.get() {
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
    if !a.compact.get() {
        let second = s.id.clone();
        line = line.child(link(a.t("分屏", "Split"), move || {
            if !a.split.get_untracked().is_empty() {
                a.split.set(String::new());
                return;
            }
            let tabs = a.tabs.get_untracked();
            let other = tabs
                .iter()
                .find(|key| {
                    key.session_id().is_some_and(|id| id != second)
                        && a.frame().view.as_ref().is_some_and(|v| v.id == key.space)
                })
                .and_then(|s| s.session_id().map(str::to_owned))
                .or_else(|| {
                    a.frame()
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
            line = line.child(link(a.t("独立窗口", "Window"), move || {
                desktop::detach_active(a)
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
        if snap.online
            && approval.expires > now()
            && !snap.busy
            && book.devices.get(&snap.device).is_some_and(|g| {
                g.role != melody_engine::domain::Role::Viewer && g.permits("codex")
            })
        {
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
        && book
            .grant(&snap.device, now())
            .is_ok_and(|g| g.role != melody_engine::domain::Role::Viewer && g.permits("codex"))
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
    let commit = session.clone();
    let composing = signal(false);
    let pending = stored(None::<Zeroizing<String>>);
    let initial = stored(None::<Target>);
    let generation = a.frame().generation;
    let p = palette();
    let input = text_input(a.t("输入消息或补充要求", "Write a message"))
        .flex_1()
        .min_h(px(46.))
        .max_h(px(128.))
        .rounded(px(12.))
        .multiline(true)
        .bg(p.field)
        .border_1()
        .border_color(p.soft)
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
    let send = move || {
        if composing.get_untracked() {
            return;
        }
        let snapshot = a.frame();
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
        .child(
            row()
                .px_3()
                .pb_3()
                .pt_1()
                .child(input)
                .child(dynamic(move || {
                    if composing.get() {
                        view().px_2().child(help(a.t("请先选词", "Finish typing")))
                    } else {
                        button(a.t("发送", "Send"), true, send.clone())
                    }
                })),
        )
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
                    let mut results = view().gap_2().child(older_history(a));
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
            if let Some(session) = v.sessions.get(&a.selected.get()) {
                content = content.child(planning::details(a, v, session, &snapshot.device));
            }
        }
        _ => {
            content = content.child(planning::compose(a, v, &snapshot.device));
        }
    }
    view().flex_1().child(
        form_scroll()
            .flex_1()
            .child(view().items_center().w_full().child(content)),
    )
}
