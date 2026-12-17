use super::*;
use melody_engine::domain::{Check, Job, Session, State, Step, View as Book, valid_commit};

fn grouped<'a>(v: &'a Book, sid: &str) -> Vec<&'a Job> {
    let mut items: Vec<_> = v
        .jobs
        .values()
        .filter(|j| j.parent.as_deref() == Some(sid) && v.sessions.contains_key(&j.session))
        .collect();
    items.sort_by_key(|j| {
        (
            std::cmp::Reverse(j.created),
            &j.group,
            j.dependencies.len(),
            &j.id,
        )
    });
    items
}
fn progress(a: Ui, jobs: &[&Job], v: &Book) -> String {
    let counts = |state: State| jobs.iter().filter(|job| job.state == state).count();
    let mut values = vec![format!(
        "{} / {} {}",
        counts(State::Complete),
        jobs.len(),
        a.t("已完成", "done")
    )];
    let waits = jobs
        .iter()
        .filter(|job| {
            v.sessions[&job.session].state.waiting()
                && v.sessions[&job.session].current_job.as_ref() == Some(&job.id)
        })
        .count();
    if waits > 0 {
        values.push(format!("{} {}", waits, a.t("待处理", "pending")));
    }
    for state in [
        State::Failed,
        State::Blocked,
        State::Unconfirmed,
        State::Stopped,
    ] {
        let n = counts(state);
        if n > 0 {
            values.push(format!("{} {}", n, state.label(a.zh.get())))
        }
    }
    values.join("  ·  ")
}
pub(super) fn summary(a: Ui, sid: &str) -> View {
    let id = sid.to_string();
    view().child(dynamic(move || {
        let state = a.status.get();
        let Some(v) = &state.view else { return view() };
        let Some(s) = v.sessions.get(&id) else {
            return view();
        };
        let work = grouped(v, &id);
        let mut line = view();
        if !work.is_empty() {
            let title = format!(
                "{}  ·  {}  ›",
                a.t("子任务", "Tasks"),
                progress(a, &work, v)
            );
            line = line.child(link(&title, move || a.go(Page::Plans)));
        }
        if let Some(job) = s.current_job.as_ref().and_then(|key| v.jobs.get(key)) {
            if let Some(parent) = &job.parent {
                let target = parent.clone();
                line = line.child(link(
                    a.t("回到发起会话", "Open parent conversation"),
                    move || a.open(&target),
                ));
            }
            if job.state == State::Blocked {
                line = line.child(retry(a, job, &state));
            }
            if job.state == State::Queued && !job.dependencies.is_empty() {
                line = line.child(help(a.t("等待前置步骤完成", "Waiting for prerequisites")));
            }
        }
        if s.native {
            line = line.child(help(a.t(
                "原生 Codex 会话 · 原客户端占用时只能查看",
                "Codex history · Read only while held by the original app",
            )));
        }
        line.px_3()
    }))
}
fn retry(a: Ui, job: &Job, state: &Snapshot) -> View {
    let mut row = view().gap_1().py_1().child(help(job.reason.clone()));
    if job.actor == state.device && state.online {
        let key = job.id.clone();
        let version = job.target.clone();
        let label = if valid_commit(&version) {
            format!("{}  {}", a.t("补做原版本", "Retry commit"), &version[..12])
        } else {
            a.t("重试未执行的任务", "Retry unstarted work").into()
        };
        row = row.child(link(&label, move || {
            a.send(Event::Submit(Action::Retry {
                job: key.clone(),
                target: version.clone(),
            }))
        }));
    }
    row
}
fn reports(a: Ui, sid: &str) -> View {
    let id = sid.to_string();
    view().child(dynamic(move || {
        let snapshot = a.status.get();
        let Some(v) = &snapshot.view else {
            return view();
        };
        let items = grouped(v, &id);
        let mut content = view().gap_2();
        for batch in items.chunk_by(|a, b| a.group == b.group) {
            let mut block = panel().child(sub(progress(a, batch, v)));
            if valid_commit(&batch[0].target) {
                block = block.child(view().selectable(true).child(body(batch[0].target.clone())));
            }
            for j in batch {
                let s = &v.sessions[&j.session];
                let target = s.id.clone();
                let who = s
                    .bot
                    .as_ref()
                    .and_then(|id| v.bots.get(id))
                    .map_or("Codex", |b| b.name.as_str());
                let status = if s.current_job.as_ref() == Some(&j.id) {
                    s.state
                } else {
                    j.state
                };
                let mut card = view()
                    .gap_1()
                    .border_t_1()
                    .border_color(palette().line)
                    .pt_2()
                    .child(sub(format!(
                        "{}  ·  {}  ·  {}",
                        v.projects[&s.project].name, who, v.nodes[&j.node].name
                    )))
                    .child(body(j.prompt.chars().take(170).collect::<String>()))
                    .child(help(status.label(a.zh.get())));
                if let Some(result) = &j.evidence {
                    card = card.child(help(format!(
                        "{}  ·  {}",
                        result.task.check.path(),
                        result.finding.description()
                    )));
                } else if let Some(summary) = &j.summary {
                    card = card.child(help(summary.chars().take(190).collect::<String>()));
                }
                if let Some(hash) = &j.artifact {
                    card = card.child(view().selectable(true).child(help(format!(
                        "{}  {}",
                        a.t("记录摘要", "Record digest"),
                        hash
                    ))));
                }
                if j.state == State::Blocked {
                    card = card.child(retry(a, j, &snapshot));
                } else if !j.reason.is_empty() && j.evidence.is_none() {
                    card = card.child(help(j.reason.clone()));
                }
                block = block.child(
                    card.child(link(a.t("查看执行会话", "View session"), move || {
                        a.open(&target)
                    })),
                );
            }
            content = content.child(block);
        }
        content
    }))
}
fn delegation(a: Ui, v: &Book, s: &Session) -> View {
    if s.bot == v.primary_bot {
        return delegation::lead(a, v, s);
    }
    let goal = signal(String::new());
    let parent = s.id.clone();
    let target = parent.clone();
    let step = Step {
        project: s.project.clone(),
        bot: s.bot.clone(),
        node: Some(s.node.clone()),
        required: Default::default(),
        goal: String::new(),
        depends_on: vec![],
    };
    panel()
        .child(sub(a.t("任务调度", "Delegate work")))
        .child(field(a, goal, a.t("要完成的目标", "Goal"), false))
        .child(help(a.t(
            "Codex 读取目标、项目背景和已确认决定，先给出方案供你核对。",
            "Codex proposes steps using this goal, bot background and confirmed decisions.",
        )))
        .child(button(
            a.t("让 Bot 拆解目标", "Ask bot to plan"),
            true,
            move || {
                let text = goal.get_untracked();
                if text.trim().is_empty() {
                    a.alert.set(a.t("请填写目标", "Enter a goal").into());
                    return;
                }
                a.send(Event::Submit(Action::Propose {
                    session: target.clone(),
                    goal: text,
                }));
                a.page.set(Page::Workspace);
            },
        ))
        .child(button(
            a.t("直接新建子任务", "Run as one task"),
            false,
            move || {
                let text = goal.get_untracked();
                if text.trim().is_empty() {
                    a.alert.set(a.t("请填写目标", "Enter a goal").into());
                    return;
                }
                a.send(Event::Submit(Action::Plan {
                    parent: parent.clone(),
                    version: melody_engine::domain::id(),
                    steps: vec![Step {
                        goal: text,
                        ..step.clone()
                    }],
                }));
                a.page.set(Page::Workspace);
            },
        ))
}
fn checks(a: Ui, v: &Book, s: &Session) -> View {
    let version = signal(String::new());
    let target = signal(None::<String>);
    let mut block=panel().child(sub(a.t("同版本检查","Verify a Git commit")))
        .child(help(a.t("从已授权的提交读取文档、清单及锁文件，不读取未提交的改动。","Checks the README, manifest and lockfile at one authorized commit. Uncommitted changes are excluded.")))
        .child(field(a,version,a.t("完整 Git 提交号","Full commit hash"),false));
    let mut select = view().gap_1().child(dynamic(move || {
        tab(
            a.t("自动匹配执行环境", "Select by capability"),
            target.get().is_none(),
            move || target.set(None),
        )
    }));
    for n in v.nodes.values().filter(|n| {
        v.verifiers
            .get(&n.id)
            .is_none_or(|p| p.projects.contains(&s.project) && p.until > now())
    }) {
        let node = n.id.clone();
        let name = n.name.clone();
        select = select.child(dynamic(move || {
            let key = node.clone();
            tab(&name, target.get().as_ref() == Some(&node), move || {
                target.set(Some(key.clone()))
            })
        }));
    }
    block = block.child(select);
    let mut flags = vec![];
    for check in Check::ALL {
        let enabled = signal(true);
        flags.push((check, enabled));
        block = block.child(dynamic(move || {
            let on = enabled.get();
            tab(
                &format!("{}  {}", if on { "✓" } else { "○" }, check.path()),
                on,
                move || enabled.set(!on),
            )
        }));
    }
    let (parent, project, bot) = (s.id.clone(), s.project.clone(), s.bot.clone());
    block.child(button(
        a.t("检查此版本", "Verify revision"),
        true,
        move || {
            let version = version.get_untracked().trim().to_ascii_lowercase();
            let selected = target.get_untracked();
            let steps: Vec<_> = flags
                .iter()
                .filter(|(_, s)| s.get_untracked())
                .map(|(c, _)| c.step(&project, bot.clone(), selected.clone()))
                .collect();
            if !valid_commit(&version) || steps.is_empty() {
                a.alert.set(
                    a.t(
                        "请选择检查并输入完整提交号",
                        "Choose checks and enter the full commit",
                    )
                    .into(),
                );
                return;
            }
            a.send(Event::Submit(Action::Plan {
                parent: parent.clone(),
                version,
                steps,
            }));
        },
    ))
}
fn command(a: Ui, label: &str, action: Action) -> View {
    link(label, move || {
        a.send(Event::Submit(action.clone()));
        a.page.set(Page::Workspace);
    })
}
fn bot_controls(a: Ui, v: &Book, s: &Session, owner: bool) -> View {
    let mut section = panel().child(sub(a.t("所属 Bot", "Conversation bot")));
    let sid = s.id.clone();
    for b in v.bots.values().filter(|b| b.project == s.project) {
        if s.bot.as_ref() == Some(&b.id) {
            let is_main = b.main.as_ref() == Some(&sid);
            section = section
                .child(body(b.name.clone()))
                .child(command(
                    a,
                    if is_main {
                        a.t("取消主会话", "Unset main conversation")
                    } else {
                        a.t("设为主会话", "Make main conversation")
                    },
                    Action::Main {
                        bot: b.id.clone(),
                        session: (!is_main).then(|| sid.clone()),
                    },
                ))
                .child(command(
                    a,
                    a.t("改为独立会话", "Detach bot"),
                    Action::Associate {
                        session: sid.clone(),
                        bot: None,
                    },
                ));
        } else {
            section = section.child(command(
                a,
                &format!("{} · {}", a.t("关联", "Link"), b.name),
                Action::Associate {
                    session: sid.clone(),
                    bot: Some(b.id.clone()),
                },
            ));
        }
    }
    let mut content = view().gap_3().child(section);
    if let Some(b) = s.bot.as_ref().and_then(|key| v.bots.get(key)) {
        let mut config = panel().child(sub(a.t("背景和已确认决定", "Background and decisions")));
        if !b.background.is_empty() {
            config = config.child(body(b.background.clone()))
        }
        for d in &b.decisions {
            config = config.child(body(format!("• {d}")))
        }
        let version = b.version;
        let bot = b.id.clone();
        let decision = signal(String::new());
        config = config
            .child(field(
                a,
                decision,
                a.t("记录已确认的决定", "Add a confirmed decision"),
                false,
            ))
            .child(button(
                a.t("保存决定", "Save decision"),
                false,
                move || {
                    let text = decision.get_untracked();
                    if text.trim().is_empty() {
                        return;
                    }
                    a.send(Event::Submit(Action::Remember {
                        bot: bot.clone(),
                        version,
                        decision: text,
                    }));
                    a.page.set(Page::Workspace);
                },
            ));
        if owner {
            let lead = v.primary_bot.as_ref() == Some(&b.id);
            let name = signal(b.name.clone());
            let background = signal(b.background.clone());
            let bot = b.id.clone();
            config = config
                .child(command(
                    a,
                    if lead {
                        a.t("取消 Space 主 Bot", "Unset lead bot")
                    } else {
                        a.t("设为 Space 主 Bot", "Make lead bot")
                    },
                    Action::Primary {
                        bot: (!lead).then(|| b.id.clone()),
                    },
                ))
                .child(field(a, name, a.t("Bot 名称", "Bot name"), false))
                .child(field(
                    a,
                    background,
                    a.t("项目背景", "Project background"),
                    false,
                ))
                .child(button(
                    a.t("保存配置", "Save configuration"),
                    false,
                    move || {
                        a.send(Event::Submit(Action::ConfigureBot {
                            bot: bot.clone(),
                            version,
                            name: name.get_untracked(),
                            background: background.get_untracked(),
                        }));
                        a.page.set(Page::Workspace);
                    },
                ));
        }
        content = content
            .child(config)
            .child(delegation::policy(a, v, b, owner));
    }
    content
}

pub(super) fn details(a: Ui, v: &Book, s: &Session, device: &str) -> View {
    let mut content = view()
        .gap_3()
        .child(title(s.title.clone()))
        .child(help(format!(
            "{}  /  {}  /  {}",
            v.name, v.projects[&s.project].name, v.nodes[&s.node].name
        )))
        .child(reports(a, &s.id));
    let id = s.id.clone();
    content=content.child(dynamic(move||{
        let snapshot=a.status.get();
        let Some(v)=&snapshot.view else{return view()};
        let Some(s)=v.sessions.get(&id) else{return view()};
        if !snapshot.online || snapshot.trust_failure {
            return view().child(help(a.t("可查看已缓存的历史，执行状态待核对","Cached history available. Execution status unconfirmed.")));
        }
        let Some(node)=v.nodes.get(&s.node) else{return view()};
        let Some(bot)=s.bot.as_ref().and_then(|k|v.bots.get(k)) else{return view()};
        if !bot.execution.compatible(&s.node) {
            let bot=bot.id.clone();
            return view().gap_1().child(help(a.t("此会话的设备与 Bot 执行条件不符，历史仍可查看","History available. This session uses a different device from the bot settings.")))
                .child(link(a.t("在指定设备新建","Start on the required device"),move||a.new_for(&bot)));
        }
        view().child(help(node.unavailable(&bot.execution.needs(),now()).unwrap_or(a.t("设备在线，Codex 可用","Online · Codex available"))))
    }));
    let Ok(grant) = v.grant(device, now()) else {
        return content;
    };
    if grant.role == melody_engine::domain::Role::Viewer {
        return content;
    }
    if !v.verifiers.contains_key(&s.node) {
        if s.bot.is_some() && !s.archived {
            if grant.permits("codex") {
                content = content.child(delegation(a, v, s));
            }
            if v.nodes
                .values()
                .any(|n| n.capabilities.iter().any(|c| c.starts_with("verify:")))
            {
                content = content.child(checks(a, v, s));
            }
        }
        content = content.child(bot_controls(a, v, s, grant.admin()));
    }
    content = content.child(command(
        a,
        if s.archived {
            a.t("恢复会话", "Restore conversation")
        } else {
            a.t("归档会话", "Archive conversation")
        },
        Action::Archive {
            session: s.id.clone(),
            archived: !s.archived,
        },
    ));
    if grant.admin() && s.archived && v.can_remove(&s.id) {
        let id = s.id.clone();
        let prompt = format!("delete/{}", s.id);
        let yes = a.confirmation.get() == prompt;
        content = content
            .child(help(a.t(
                "删除后所有已连接设备都会移除此会话。外部 Codex 记录不受影响。",
                "Delete from synced devices. Original Codex data is retained.",
            )))
            .child(button(
                if yes {
                    a.t("确认从工作区删除", "Confirm deletion from space")
                } else {
                    a.t("删除已归档会话", "Delete archived conversation")
                },
                false,
                move || {
                    if yes {
                        a.send(Event::Submit(Action::Delete {
                            session: id.clone(),
                        }));
                        a.go(Page::Workspace);
                    } else {
                        a.confirmation.set(prompt.clone());
                    }
                },
            ));
    }
    content
}
pub(super) fn compose(a: Ui, v: &Book, device: &str) -> View {
    let Ok(grant) = v.grant(device, now()) else {
        return view();
    };
    let admin = grant.admin();
    if grant.role == melody_engine::domain::Role::Viewer || !grant.permits("codex") {
        return view().child(help(a.t(
            "当前设备没有新建 Codex 会话的权限",
            "This device cannot start Codex sessions",
        )));
    }
    let desired = a.new_bot.get();
    let assigned = v.bots.get(&desired);
    let mut content = view()
        .gap_3()
        .child(field(a, a.query, a.t("会话名称", "Title"), false));
    if admin && assigned.is_none() {
        for node in v
            .nodes
            .values()
            .filter(|n| n.usable().contains("project:open") && !v.verifiers.contains_key(&n.id))
        {
            let directory = signal(String::new());
            let id = node.id.clone();
            let label = format!("{} · {}", a.t("打开工作目录", "Open folder"), node.platform);
            content = content.child(panel()
                .child(help(a.t("首次打开时，会话名称也用作项目名称。请输入目标电脑上已有目录的绝对路径。","Enter an existing absolute path on the selected computer. The session title also names the new project.")))
                .child(field(a, directory, a.t("工作目录绝对路径","Absolute folder path"),false))
                .child(button(&label, true, move || {
                    let name = a.query.get_untracked();
                    let path = directory.get_untracked();
                    if name.trim().is_empty() || path.trim().is_empty() {
                        a.alert.set(a.t("请填写会话名称和工作目录","Enter a title and folder").into());
                        return;
                    }
                    let state = a.status.get_untracked();
                    if !state.online || state.trust_failure || !state.view.as_ref().and_then(|v| v.nodes.get(&id)).is_some_and(|n|n.current(now())) {
                        a.alert.set(a.t("请先连接目标电脑","Connect to the target computer first").into());
                        return;
                    }
                    a.send(Event::Submit(Action::OpenProject {node:id.clone(), directory:path, name}))
                })));
        }
    }
    for p in v
        .projects
        .values()
        .filter(|p| assigned.is_none_or(|bot| bot.project == p.id))
    {
        let bot = signal(assigned.map(|bot| bot.id.clone()));
        let mut group = panel().child(sub(p.name.clone())).child(dynamic(move || {
            tab(
                a.t("独立会话", "Independent"),
                bot.get().is_none(),
                move || bot.set(None),
            )
        }));
        for b in v.bots.values().filter(|b| b.project == p.id) {
            let id = b.id.clone();
            let name = b.name.clone();
            group = group.child(dynamic(move || {
                let key = id.clone();
                tab(&name, bot.get().as_ref() == Some(&id), move || {
                    bot.set(Some(key.clone()))
                })
            }));
        }
        for node in v
            .nodes
            .values()
            .filter(|n| !v.verifiers.contains_key(&n.id))
        {
            let device = node.id.clone();
            let project = p.id.clone();
            group = group.child(dynamic(move || {
                let state = a.status.get();
                let Some(v) = state.view.as_ref() else {
                    return view();
                };
                let Some(node) = v.nodes.get(&device) else {
                    return view();
                };
                if !node.configured("codex") || !admin && !node.capabilities.contains("codex") {
                    return view();
                }
                let chosen = bot.get();
                let config = chosen
                    .as_ref()
                    .and_then(|id| v.bots.get(id))
                    .map(|b| b.execution.clone())
                    .unwrap_or_default();
                if !config.compatible(&device) {
                    return view();
                }
                let label = format!("{} · Codex · {}", a.t("创建", "Create"), node.name);
                let mut line = view().gap_1();
                if !state.online || state.trust_failure || !node.ready(&config.needs(), now()) {
                    line = line.child(help(a.t(
                        "可建会话，暂不能执行",
                        "Create a session now. Execution is unavailable.",
                    )));
                }
                let project = project.clone();
                let device = device.clone();
                line.child(button(&label, true, move || {
                    let title = a.query.get_untracked();
                    if title.trim().is_empty() {
                        a.alert.set(a.t("请填写会话名称", "Enter a title").into());
                        return;
                    }
                    a.send(Event::Submit(Action::Create {
                        project: project.clone(),
                        node: device.clone(),
                        title,
                        bot: chosen.clone(),
                    }))
                }))
            }));
        }
        if admin {
            let project = p.id.clone();
            let name = signal(String::new());
            let background = signal(String::new());
            let more = signal(false);
            group = group
                .child(link(
                    a.t("添加项目 Bot", "Add project bot"),
                    move || more.update(|b| *b = !*b),
                ))
                .child(dynamic(move || {
                    if !more.get() {
                        return view();
                    }
                    let key = project.clone();
                    view()
                        .gap_2()
                        .child(field(a, name, a.t("Bot 名称", "Bot name"), false))
                        .child(field(a, background, a.t("背景", "Background"), false))
                        .child(button(a.t("创建 Bot", "Create bot"), false, move || {
                            if name.get_untracked().trim().is_empty() {
                                return;
                            }
                            a.send(Event::Submit(Action::NewBot {
                                project: key.clone(),
                                name: name.get_untracked(),
                                background: background.get_untracked(),
                            }));
                            a.page.set(Page::Workspace);
                        }))
                }));
            #[cfg(windows)]
            if a.status.get_untracked().route == "IPC" {
                group = group.child(native_picker(a, &p.id));
            }
        }
        content = content.child(group);
    }
    content
}
#[cfg(windows)]
fn native_picker(a: Ui, project: &str) -> View {
    let id = project.to_string();
    let scope = id.clone();
    view().gap_2().child(link(a.t("查看此目录的 Codex 会话","Find local Codex threads"),move||a.send(Event::Discover(id.clone()))))
        .child(dynamic(move||{
            let snapshot=a.status.get();
            let mut list=view().gap_1();
            let Some((_,threads))=snapshot.discovered.as_ref().filter(|(p,_)|p==&scope) else {return list};
            if threads.is_empty(){return list.child(help(a.t("没有匹配的本机会话","No matching conversations")))}
            list=list.child(help(a.t("确认后对本项目已授权的设备开放该会话文字。原客户端占用时只能查看。","Linking shares text with authorized project devices. Threads held by the original app remain read-only.")));
            for item in threads {
                let item=item.clone();let project=scope.clone();let key=format!("link/{}",item.id);
                let confirm=a.confirmation.get()==key;
                let title=if confirm{a.t("确认关联原会话","Confirm link").to_string()}else{item.title.clone()};
                list=list.child(button(&title,confirm,move||{
                    if confirm {a.send(Event::Attach(project.clone(),item.clone()));}else{a.confirmation.set(key.clone());}
                }));
            }
            list
        }))
}
