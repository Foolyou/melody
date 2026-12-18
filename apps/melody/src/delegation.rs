use super::*;
use melody_engine::domain::{Delegation, Recipient, Session, View as Book};

#[derive(Clone)]
struct Choice {
    id: String,
    name: String,
    bots: Vec<(String, String)>,
    enabled: Signal<bool>,
    bot: Signal<Option<String>>,
    node: Signal<Option<String>>,
    note: Signal<String>,
}
impl Choice {
    fn options(&self, a: Ui, nodes: &[(String, String)]) -> View {
        let name = self.name.clone();
        let enabled = self.enabled;
        let bot = self.bot;
        let node = self.node;
        let note = self.note;
        let bots = self.bots.clone();
        let nodes = nodes.to_vec();
        view().child(dynamic(move || {
            let on = enabled.get();
            let mut row = view().gap_2().child(tab(
                &format!("{}  {}", if on { "✓" } else { "○" }, name),
                on,
                move || {
                    a.bus.touch();
                    enabled.set(!on)
                },
            ));
            if !on {
                return row;
            }
            row = row.child(help(a.t("接收方", "Send to"))).child(choice(
                a,
                bot,
                None,
                a.t("直接使用 Codex", "Codex directly"),
            ));
            for (id, label) in &bots {
                row = row.child(choice(a, bot, Some(id), label));
            }
            row = row.child(help(a.t("执行设备", "Run on"))).child(choice(
                a,
                node,
                None,
                a.t(
                    "按 Bot 配置和可用性选择",
                    "Use bot settings and availability",
                ),
            ));
            for (id, label) in &nodes {
                row = row.child(choice(a, node, Some(id), label));
            }
            row.child(field(
                a,
                note,
                a.t("仅发给这个项目的补充说明", "Notes for this project only"),
                FieldKind::Text,
            ))
        }))
    }
    fn instruction(&self) -> Recipient {
        Recipient {
            project: self.id.clone(),
            bot: self.bot.get_untracked(),
            node: self.node.get_untracked(),
            note: self.note.get_untracked(),
        }
    }
}

fn choice(a: Ui, selected: Signal<Option<String>>, id: Option<&String>, name: &str) -> View {
    let value = id.cloned();
    let title = name.to_owned();
    view().child(dynamic(move || {
        let id = value.clone();
        tab(&title, selected.get() == value, move || {
            a.bus.touch();
            selected.set(id.clone())
        })
    }))
}

#[derive(Clone)]
struct Review {
    request: Delegation,
    digest: String,
    labels: Vec<(String, String, String)>,
}
impl Review {
    fn create(a: Ui, request: Delegation) -> Option<Self> {
        let snapshot = a.frame();
        if !snapshot.online || snapshot.trust_failure {
            return None;
        }
        let v = snapshot.view.as_ref()?;
        let result = request.preview(v, &snapshot.device, now()).ok()?;
        let mut labels = Vec::new();
        for step in result.steps {
            let project = &v.projects.get(&step.project)?.name;
            let who = step
                .bot
                .as_ref()
                .and_then(|b| v.bots.get(b))
                .map_or("Codex", |b| b.name.as_str());
            let node = v.nodes.get(step.node.as_ref()?)?;
            let title = format!("{project}  ·  {who}  ·  {}", node.name);
            let status = node
                .unavailable(&step.required, now())
                .unwrap_or(a.t("可以执行", "Ready"));
            labels.push((title, status.into(), step.goal));
        }
        Some(Self {
            request,
            digest: result.digest,
            labels,
        })
    }
    fn panel(self, a: Ui, review: Signal<Option<Review>>) -> View {
        let mut pane = view()
            .gap_2()
            .child(sub(a.t("逐项核对收件内容", "Review each delivery")));
        for (label, state, goal) in &self.labels {
            pane = pane.child(
                view()
                    .gap_1()
                    .child(body(label.clone()))
                    .child(help(state.clone()))
                    .child(view().selectable(true).child(body(goal.clone()))),
            );
        }
        pane.child(link(a.t("返回修改", "Edit assignments"), move || {
            review.set(None)
        }))
        .child(button(
            a.t("确认分派", "Confirm delegation"),
            true,
            move || {
                if !Self::create(a, self.request.clone())
                    .is_some_and(|current| current.digest == self.digest)
                {
                    a.alert.set(
                        a.t(
                            "设备或授权已变化，请重新预览",
                            "A device or permission changed. Review again.",
                        )
                        .into(),
                    );
                    review.set(None);
                    return;
                }
                a.send(Event::Submit(Action::Delegate {
                    request: self.request.clone(),
                    reviewed: self.digest.clone(),
                }));
                a.page.set(Page::Workspace);
            },
        ))
    }
}

pub(super) fn lead(a: Ui, v: &Book, s: &Session) -> View {
    let mut choices = Vec::new();
    for project in v.projects.values() {
        let mut bots = v
            .bots
            .values()
            .filter(|b| b.project == project.id && Some(&b.id) != v.primary_bot.as_ref())
            .map(|b| (b.id.clone(), b.name.clone()))
            .collect::<Vec<_>>();
        bots.sort_by(|lhs, rhs| lhs.1.cmp(&rhs.1));
        let initial = if bots.len() == 1 {
            Some(bots[0].0.clone())
        } else {
            None
        };
        choices.push(Choice {
            id: project.id.clone(),
            name: project.name.clone(),
            bots,
            enabled: signal(false),
            node: signal(None),
            bot: signal(initial),
            note: signal(String::new()),
        });
    }
    choices.sort_by(|a, b| a.name.cmp(&b.name));
    let nodes = v
        .nodes
        .values()
        .filter(|n| !v.verifiers.contains_key(&n.id) && n.configured("codex"))
        .map(|n| (n.id.clone(), n.name.clone()))
        .collect::<Vec<_>>();
    let common = signal(String::new());
    let parent = s.id.clone();
    let review: Signal<Option<Review>> = signal_with(None, SignalEquals::Never);
    panel()
        .child(sub(a.t("委派给项目", "Delegate to projects")))
        .child(dynamic(move || {
            if let Some(summary) = review.get() {
                return summary.panel(a, review);
            }
            let mut form = view()
                .gap_2()
                .child(help(a.t(
                    "共同目标会发给所有选中的项目。各项目只会收到自己的补充说明。",
                    "Selected projects receive the shared goal and their own notes.",
                )))
                .child(field(
                    a,
                    common,
                    a.t("共同目标（可选）", "Shared goal (optional)"),
                    FieldKind::Text,
                ));
            for choice in &choices {
                form = form.child(choice.options(a, &nodes));
            }
            let targets = choices.clone();
            let parent = parent.clone();
            form.child(button(
                a.t("预览分派", "Review assignments"),
                true,
                move || {
                    let request = Delegation {
                        parent: parent.clone(),
                        common: common.get_untracked().trim().to_owned(),
                        recipients: targets
                            .iter()
                            .filter(|t| t.enabled.get_untracked())
                            .map(Choice::instruction)
                            .collect(),
                    };
                    if request.recipients.is_empty()
                        || request.common.is_empty()
                            && request.recipients.iter().any(|r| r.note.trim().is_empty())
                    {
                        a.alert.set(
                            a.t(
                                "请至少选择一个项目，并为每个项目提供目标",
                                "Select projects and provide a goal for each",
                            )
                            .into(),
                        );
                        return;
                    }
                    if let Some(result) = Review::create(a, request) {
                        a.alert.set(String::new());
                        review.set(Some(result));
                    } else {
                        a.alert.set(
                            a.t(
                                "请核对连接、设备和 Bot 的执行条件",
                                "Check the connection, selected devices and bot requirements",
                            )
                            .into(),
                        );
                    }
                },
            ))
        }))
}

pub(super) fn policy(a: Ui, v: &Book, bot: &melody_engine::domain::Bot, owner: bool) -> View {
    let mut form = panel().child(sub(a.t("Codex 执行条件", "Codex execution requirements")));
    let pinned = bot.execution.node.as_ref().and_then(|key| v.nodes.get(key));
    let label = pinned.map_or(a.t("按可用性调度", "Automatic selection"), |n| {
        n.name.as_str()
    });
    let needs = bot.execution.needs();
    form = form
        .child(body(label.to_owned()))
        .child(help(needs.iter().cloned().collect::<Vec<_>>().join(" · ")));
    if !owner {
        return form;
    }
    let nodes = v
        .nodes
        .values()
        .filter(|n| !v.verifiers.contains_key(&n.id))
        .map(|n| (n.id.clone(), n.name.clone()))
        .collect::<Vec<_>>();
    let mut keys = v.execution_choices(None);
    keys.extend(bot.execution.required.clone());
    let selected = signal(bot.execution.node.clone());
    let required = signal(bot.execution.required.clone());
    let previous = bot.execution.clone();
    let version = bot.version;
    let id = bot.id.clone();
    let editing = signal(false);
    form.child(dynamic(move||{
        if !editing.get(){
            return view().child(link(a.t("编辑执行条件","Edit requirements"),move||editing.set(true)));
        }
        let mut choices=view().gap_2()
            .child(help(a.t("执行任务时必须在同一台设备上满足全部条件。已有会话不会自动迁移。","All requirements must be met on one device. Existing sessions remain on their original device.")))
            .child(choice(a,selected,None,a.t("自动选择设备","Choose automatically")));
        for (key,label) in &nodes {
            choices=choices.child(choice(a,selected,Some(key),label));
        }
        if !keys.is_empty(){
            choices=choices.child(sub(a.t("除 Codex 外还需要","Also require")));
        }
        for key in &keys {
            let name=key.clone();
            choices=choices.child(dynamic(move ||{
                let on=required.with(|s|s.contains(&name));
                let key=name.clone();
                tab(&format!("{}  {}", if on{"✓"}else{"○"},name),on,move||{
                    a.bus.touch();
                    let mut items=required.get_untracked();
                    if !items.remove(&key) {
                        items.insert(key.clone());
                    }
                    required.set(items);
                })
            }));
        }
        let before=previous.clone();
        let bot=id.clone();
        choices.child(link(a.t("取消修改","Cancel edit"),move||{
            selected.set(before.node.clone());required.set(before.required.clone());editing.set(false)
        })).child(button(a.t("保存执行条件","Save requirements"),true,move||{
            let execution=melody_engine::domain::Execution{node:selected.get_untracked(),required:required.get_untracked()};
            let state=a.frame();
            let Some(v)=state.view.as_ref().filter(|_|state.online && !state.trust_failure) else {
                a.alert.set(a.t("请先恢复连接","Reconnect to save settings").into());
                return;
            };
            if !execution.required.is_subset(&v.execution_choices(execution.node.as_deref())) {
                a.alert.set(a.t("所选设备缺少指定能力","The selected device lacks a required capability").into());
                return;
            }
            if v.sessions.values().any(|s| s.bot.as_ref()==Some(&bot) && s.state.busy()) {
                a.alert.set(a.t("请先等待关联任务结束或核对状态","Wait for active work to finish or reconcile it first").into());
                return;
            }
            a.send(Event::Submit(Action::SetExecution{bot:bot.clone(),version,execution}));
            a.page.set(Page::Workspace);
        }))
    }))
}
