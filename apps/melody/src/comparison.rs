use super::*;
use melody_engine::{
    domain::{Message, State},
    sdk::Sdk,
};

pub(super) struct ReadOnly {
    pub target: Destination,
    position: (u64, u64, u64),
    node: String,
    state: State,
    messages: Vec<Message>,
    truncated: bool,
}

pub(super) fn load(
    sdk: &Sdk,
    target: &Destination,
    existing: Option<&Arc<ReadOnly>>,
) -> Option<Arc<ReadOnly>> {
    let cache = sdk.book.spaces.get(&target.space)?;
    read(&cache.view, &sdk.id(), cache.history_from, target, existing)
}

pub(super) fn read(
    v: &melody_engine::domain::View,
    device: &str,
    history_from: u64,
    target: &Destination,
    existing: Option<&Arc<ReadOnly>>,
) -> Option<Arc<ReadOnly>> {
    if v.id != target.space {
        return None;
    }
    let id = target.session_id()?;
    let grant = v.grant(device, now()).ok()?;
    let s = v.sessions.get(id).filter(|s| grant.allows(s))?;
    v.projects.get(&s.project)?;
    let position = (v.epoch, v.revision, history_from);
    if let Some(prior) = existing.filter(|p| p.target == *target && p.position == position) {
        return Some(prior.clone());
    }
    let start = s.messages.len().saturating_sub(100);
    Some(Arc::new(ReadOnly {
        target: target.clone(),
        position,
        node: v.nodes.get(&s.node)?.name.clone(),
        state: s.state,
        messages: s.messages[start..].to_vec(),
        truncated: start > 0,
    }))
}

pub(super) fn picker_button(a: Ui) -> View {
    tool(
        Icon::Switch,
        a.t("更换对照会话", "Change comparison"),
        move || a.nav.menu.set(true),
    )
    .test_id("pick-comparison")
}

pub(super) fn pane(a: Ui) -> View {
    if a.nav.menu.get() {
        return picker(a);
    }
    let Some(target) = a.split.get() else {
        return view();
    };
    let Some(id) = target.session_id() else {
        return view();
    };
    if a.status
        .with_untracked(|s| s.view.as_ref().is_some_and(|v| v.id == target.space))
    {
        return workspace::conversation(a, id, true);
    }
    let lookup = target.clone();
    let focus = target.clone();
    let history = computed(move || {
        a.status.with(|s| {
            s.comparison
                .as_ref()
                .filter(|c| c.target == lookup && permitted(s, &lookup))
                .map(|c| c.position)
        })
    });
    let header_key = target.clone();
    view()
        .flex_1()
        .child(dynamic(move || {
            let state = a.status.get();
            let Some(space) = state.spaces.iter().find(|s| s.id == header_key.space) else {
                return view();
            };
            let Some(title) = header_key
                .session_id()
                .and_then(|sid| space.titles.get(sid))
            else {
                return view();
            };
            let mut head = row()
                .p_3()
                .min_h(px(66.))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .child(heading(title.name.clone()).truncate())
                        .child(
                            small(format!("{} · {}", space.label, space.project_for(title)))
                                .truncate(),
                        ),
                )
                .child(picker_button(a))
                .child(tool(
                    Icon::Close,
                    a.t("关闭对照", "Close comparison"),
                    move || a.split.set(None),
                ));
            head = head.border_b_1().border_color(palette().line);
            head
        }))
        .child(dynamic(move || {
            let Some(pos) = history.get() else {
                return view()
                    .flex_1()
                    .p_4()
                    .child(help(a.t("核对访问范围…", "Checking access…")));
            };
            let snapshot = a.status.get_untracked();
            let Some(preview) = snapshot
                .comparison
                .as_ref()
                .filter(|c| c.target == target && c.position == pos)
                .cloned()
            else {
                return view();
            };
            let len = preview.messages.len();
            let mut body = view().flex_1().child(
                view()
                    .gap_1()
                    .p_3()
                    .bg(palette().base)
                    .child(help(if preview.node == snapshot.label(&target.space) {
                        preview.state.label(a.zh.get()).to_string()
                    } else {
                        format!("{} · {}", preview.node, preview.state.label(a.zh.get()))
                    }))
                    .child(small(if preview.truncated {
                        a.t(
                            "只读对照 · 最近 100 条已缓存消息",
                            "Read only · latest 100 cached messages",
                        )
                    } else {
                        a.t(
                            "只读对照 · 来自本机缓存",
                            "Read only · cached on this device",
                        )
                    })),
            );
            if len == 0 {
                return body.child(
                    view()
                        .flex_1()
                        .p_4()
                        .child(help(a.t("暂无已缓存的消息。", "No cached messages."))),
                );
            }
            let feed = preview.clone();
            body = body.child(
                list(
                    move || len,
                    move |at| {
                        let preview = feed.clone();
                        view().child(dynamic(move || {
                            let Some(m) = preview.messages.get(at.index()) else {
                                return view();
                            };
                            let text = m.body.clone();
                            workspace::bubble(a, m.author.clone(), false, m.time, None, move || {
                                text.clone()
                            })
                        }))
                    },
                )
                .initial_scroll_at_end()
                .flex_1(),
            );
            body
        }))
        .child(view().p_3().child(command(
            Icon::Right,
            a.t("在主栏打开", "Open in main pane"),
            false,
            move || {
                let state = a.frame();
                if !permitted(&state, &focus) {
                    a.split.set(None);
                    return;
                }
                let Some(v) = &state.view else { return };
                let previous = Destination::session(&v.id, &a.selected.get_untracked());
                a.nav.source.set(None);
                a.apply_navigation(Navigation {
                    target: focus.clone(),
                    read: true,
                    split: Some(previous),
                });
            },
        )))
}

fn picker(a: Ui) -> View {
    let p = palette();
    let state = a.status.get();
    let mut list = view().gap_2().p_3();
    let selected = a.selected.get();
    let current = state.view.as_ref().map(|v| &v.id);
    for space in &state.spaces {
        let mut items: Vec<_> = space
            .titles
            .iter()
            .filter(|(id, _)| Some(&space.id) != current || **id != selected)
            .collect();
        if items.is_empty() {
            continue;
        }
        items.sort_by_key(|(id, item)| (space.project_for(item), &item.name, *id));
        list = list.child(heading(space.label.clone()));
        for (id, title) in items {
            let key = Destination::session(&space.id, id);
            let label = format!(
                "{} · {} · {}",
                space.label,
                space.project_for(title),
                title.name
            );
            let active = a.split.with(|other| other.as_ref() == Some(&key));
            list = list.child(
                interactive(&label, active, move || {
                    if permitted(&a.frame(), &key) {
                        a.split.set(Some(key.clone()));
                    }
                    a.nav.menu.set(false);
                })
                .flex_row()
                .gap_2()
                .items_center()
                .py_2()
                .px_2()
                .child(icon(
                    if active { Icon::Check } else { Icon::Message },
                    16.,
                    p.soft,
                ))
                .child(
                    view()
                        .flex_1()
                        .gap_1()
                        .child(body(title.name.clone()))
                        .child(small(format!(
                            "{} · {}",
                            space.project_for(title),
                            title.state.label(a.zh.get())
                        ))),
                ),
            );
        }
    }
    view()
        .flex_1()
        .child(
            row()
                .p_3()
                .min_h(px(66.))
                .child(heading(a.t("选择只读对照", "Compare read-only")).flex_1())
                .child(tool(Icon::Close, a.t("取消", "Cancel"), move || {
                    a.nav.menu.set(false)
                })),
        )
        .child(hairline())
        .child(scroll().flex_1().child(list))
}
