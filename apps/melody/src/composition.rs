use super::*;
use melody_engine::domain::{Grant, Node, Role, View as Book, valid_text};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Manager,
    Project,
}

#[derive(Clone, Copy)]
struct Form {
    app: Ui,
    manager: Signal<String>,
    project: Signal<String>,
    bot: Signal<Option<String>>,
    folder: Signal<bool>,
    directory: Signal<String>,
    picker: Signal<Option<Picker>>,
    review: Signal<Option<Opening>>,
    bot_name: Signal<String>,
    background: Signal<String>,
    more: Signal<bool>,
}

#[derive(Clone, PartialEq)]
struct Opening {
    space: String,
    epoch: u64,
    manager: String,
    device_label: String,
    directory: String,
    name: String,
}

fn eligible(v: &Book, grant: &Grant, node: &Node) -> bool {
    !v.verifiers.contains_key(&node.id)
        && grant.may_node(&node.id)
        && (node.configured("codex") && (grant.admin() || node.capabilities.contains("codex"))
            || can_open(grant, node))
}

fn can_open(grant: &Grant, node: &Node) -> bool {
    grant.admin() && node.usable().contains("project:open")
}

fn is_windows(platform: &str) -> bool {
    platform
        .split_whitespace()
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("windows"))
}

fn local_path(platform: &str, path: &str) -> bool {
    if valid_text(path, 8192).is_err() || path.chars().any(char::is_control) {
        return false;
    }
    let parts: Vec<_> = if is_windows(platform) {
        let b = path.as_bytes();
        if b.len() < 4
            || !b[0].is_ascii_alphabetic()
            || b[1] != b':'
            || !matches!(b[2], b'/' | b'\\')
            || path[3..].contains(['<', '>', ':', '"', '|', '?', '*'])
        {
            return false;
        }
        path[3..].split(['\\', '/']).collect()
    } else {
        if path.starts_with("//") {
            return false;
        }
        let Some(tail) = path.strip_prefix('/') else {
            return false;
        };
        tail.split('/').collect()
    };
    parts.iter().any(|p| !p.is_empty()) && !parts.iter().any(|p| matches!(*p, "." | ".."))
}

fn machine(a: Ui, node: &Node, online: bool) -> String {
    format!(
        "{} · {} · {}",
        node.name,
        node.platform,
        if online && node.current(now()) {
            a.t("在线", "Online")
        } else {
            a.t("离线", "Offline")
        }
    )
}

pub(super) fn compose(a: Ui, v: &Book, device: &str) -> View {
    let Ok(grant) = v.grant(device, now()) else {
        return view().child(help(
            a.t("授权已失效，请重新接入。", "Access expired. Connect again."),
        ));
    };
    if grant.role == Role::Viewer || !grant.permits("codex") {
        return view().child(help(a.t(
            "当前设备没有新建 Codex 会话的权限",
            "This device cannot start Codex sessions",
        )));
    }
    let desired = a.new_bot.get();
    let assigned = v.bots.get(&desired);
    if !desired.is_empty() && assigned.is_none() {
        return view().child(help(a.t("此 Bot 不再可用", "Bot no longer available")));
    }
    let target = a.nav.draft_project.get();
    let active = a.selected.get_untracked();
    let suggested = v.sessions.get(&active);
    let mut projects: Vec<_> = v
        .projects
        .values()
        .filter(|p| grant.may_project(&p.id))
        .collect();
    projects.sort_by_key(|p| (&p.name, &p.id));
    let project = assigned
        .map(|b| b.project.clone())
        .or_else(|| (!target.is_empty()).then_some(target))
        .or_else(|| suggested.map(|s| s.project.clone()))
        .or_else(|| projects.first().map(|p| p.id.clone()))
        .unwrap_or_default();
    let Some(node) = v
        .nodes
        .values()
        .filter(|n| eligible(v, grant, n) && assigned.is_none_or(|b| b.execution.compatible(&n.id)))
        .min_by_key(|n| {
            (
                !n.current(now()),
                !suggested.is_some_and(|s| s.node == n.id),
                !n.preferred,
                &n.name,
                &n.id,
            )
        })
    else {
        return view()
            .child(help(a.t(
                "没有可用的执行端，请检查设备权限与 Codex 配置。",
                "No eligible manager. Check permissions and Codex settings.",
            )))
            .child(button(
                a.t("连接与设备", "Connections"),
                false,
                move || a.open_section(Section::Overview, ""),
            ));
    };
    let form = Form {
        app: a,
        manager: signal(node.id.clone()),
        project: signal(project),
        bot: signal(assigned.map(|b| b.id.clone())),
        folder: signal(projects.is_empty() && can_open(grant, node)),
        directory: signal(String::new()),
        picker: signal(None),
        review: signal(None),
        bot_name: signal(String::new()),
        background: signal(String::new()),
        more: signal(false),
    };
    view().child(dynamic(move || {
        if let Some(review) = form.review.get() {
            return form.confirm(review);
        }
        let state = a.status.get();
        let Some(v) = state.view.as_ref() else {
            return view();
        };
        let Ok(grant) = v.grant(&state.device, now()) else {
            return view().child(help(a.t("请重新接入", "Reconnect to continue")));
        };
        let node = form.manager.get();
        let Some(node) = v.nodes.get(&node).filter(|n| eligible(v, grant, n)) else {
            return view().child(help(a.t(
                "执行端权限已变化，请重新选择。",
                "Manager access changed. Start again.",
            )));
        };
        let mut list: Vec<_> = v
            .nodes
            .values()
            .filter(|n| eligible(v, grant, n))
            .map(|n| (n.id.clone(), machine(a, n, state.online)))
            .collect();
        list.sort_by(|a, b| a.1.cmp(&b.1));
        let mut content =
            panel().child(form.select(Picker::Manager, a.t("执行电脑", "Run on"), list));
        let folder = form.folder.get();
        let allowed = can_open(grant, node);
        if allowed || folder {
            content = content.child(
                row()
                    .gap_1()
                    .bg(palette().tint)
                    .p_1()
                    .rounded(px(9.))
                    .child(segment(
                        Icon::Folder,
                        a.t("已有项目", "Projects"),
                        !folder,
                        move || form.mode(false),
                    ))
                    .child(segment(
                        Icon::FolderAdd,
                        a.t("打开目录", "Folder"),
                        folder,
                        move || form.mode(true),
                    )),
            );
        }
        if folder {
            if !allowed {
                return content.child(help(a.t(
                    "当前电脑未授权打开目录。",
                    "This computer does not allow new folders.",
                )));
            }
            content = content
                .child(field(
                    a,
                    form.directory,
                    a.t("目标电脑上的绝对路径", "Absolute folder path on target"),
                    FieldKind::Text,
                ))
                .child(field(
                    a,
                    a.query,
                    a.t("项目和首条会话名称", "Project and first session name"),
                    FieldKind::Text,
                ))
                .child(help(a.t(
                    "选择已存在的本地目录。执行端将检查目录身份和访问权。",
                    "Use an existing local folder. The manager verifies its identity and access.",
                )));
        } else {
            let Some(project) = v
                .projects
                .get(&form.project.get())
                .filter(|p| grant.may_project(&p.id))
            else {
                return content.child(help(a.t(
                    "没有可用项目。请先打开目录或向所有者申请项目授权。",
                    "No project available. Open a folder or request project access.",
                )));
            };
            let mut choices: Vec<_> = v
                .projects
                .values()
                .filter(|p| grant.may_project(&p.id))
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect();
            choices.sort_by(|a, b| a.1.cmp(&b.1));
            content = content.child(form.select(Picker::Project, a.t("项目", "Project"), choices));
            if !project.directory.is_empty() {
                content = content.child(help(project.directory.clone()));
            }
            content = content.child(field(a, a.query, a.t("会话名称", "Title"), FieldKind::Text));
            let chosen = form.bot.get();
            let mut options = row().flex_wrap().child(tab(
                a.t("独立会话", "Independent"),
                chosen.is_none(),
                move || form.bot.set(None),
            ));
            for b in v.bots.values().filter(|b| b.project == project.id) {
                let id = b.id.clone();
                options = options.child(tab(&b.name, chosen.as_ref() == Some(&id), move || {
                    form.bot.set(Some(id.clone()))
                }));
            }
            content = content.child(options);
            let bot = chosen.as_ref().and_then(|id| v.bots.get(id));
            if chosen.is_some()
                && !bot.is_some_and(|b| b.project == project.id && b.execution.compatible(&node.id))
            {
                return content.child(help(a.t(
                    "此 Bot 与执行电脑不匹配，请更换选择。",
                    "Choose a compatible bot or manager.",
                )));
            }
            let config = bot.map(|b| b.execution.clone()).unwrap_or_default();
            content = content.child(
                row()
                    .bg(palette().base)
                    .rounded(px(9.))
                    .p_3()
                    .child(icon(Icon::Info, 16., palette().soft))
                    .child(
                        help(if !node.ready(&config.needs(), now()) {
                            a.t(
                                "可创建会话。执行条件尚未满足，暂不能发送任务。",
                                "You can create a session, but execution is currently unavailable.",
                            )
                        } else if chosen.is_none() {
                            a.t(
                                "独立保存，之后可关联 Bot。创建时不会发送任务。",
                                "Saved independently. Link a bot later. No task will run.",
                            )
                        } else {
                            a.t(
                                "关联所选 Bot，创建时不会发送任务。",
                                "Linked to the selected bot. No task will run.",
                            )
                        })
                        .flex_1(),
                    ),
            );
        }
        if state.trust_failure || !state.online || state.syncing {
            return content.child(workspace::connection(a, &state));
        }
        content = content.child(hairline()).child(
            row()
                .flex_wrap()
                .justify_end()
                .child(button(a.t("取消", "Cancel"), false, move || {
                    a.back();
                }))
                .child(command(
                    if folder { Icon::Right } else { Icon::Add },
                    if folder {
                        a.t("核对目录", "Review folder")
                    } else {
                        a.t("创建会话", "Create session")
                    },
                    true,
                    move || form.submit(),
                )),
        );
        if !folder && grant.admin() {
            content = content.child(advanced(form, &form.project.get()));
        }
        content
    }))
}

impl Form {
    fn mode(self, folder: bool) {
        self.app.alert.set(String::new());
        self.picker.set(None);
        self.folder.set(folder);
    }
    fn select(self, picker: Picker, label: &str, choices: Vec<(String, String)>) -> View {
        let selected = match picker {
            Picker::Manager => self.manager,
            Picker::Project => self.project,
        };
        let active = selected.get();
        let expanded = self.picker.get() == Some(picker);
        let name = choices
            .iter()
            .find(|(id, _)| *id == active)
            .map(|(_, name)| name.as_str())
            .unwrap_or_default();
        let p = palette();
        let mut line = view().gap_1().child(help(label.to_string()));
        let symbol = match picker {
            Picker::Manager => Icon::Monitor,
            Picker::Project => Icon::Folder,
        };
        if choices.len() == 1 {
            return line.child(
                row()
                    .py_2()
                    .child(icon(symbol, 17., p.soft))
                    .child(body(name.to_string()).flex_1()),
            );
        }
        line = line.child(
            interactive(&format!("{label} · {name}"), false, move || {
                self.picker.set((!expanded).then_some(picker))
            })
            .flex_row()
            .items_center()
            .min_h(px(46.))
            .px_3()
            .gap_2()
            .border_1()
            .border_color(p.edge)
            .child(icon(symbol, 17., p.soft))
            .child(body(name.to_string()).flex_1())
            .child(icon(Icon::Down, 16., p.soft)),
        );
        if expanded {
            for (id, name) in choices {
                line = line.child(nav(symbol, &name, id == active, move || {
                    if selected.get_untracked() != id {
                        self.review.set(None);
                        match picker {
                            Picker::Project => {
                                self.bot.set(None);
                                self.bot_name.set(String::new());
                                self.background.set(String::new());
                                self.more.set(false);
                            }
                            Picker::Manager => self.directory.set(String::new()),
                        }
                    }
                    selected.set(id.clone());
                    self.picker.set(None);
                    self.app.alert.set(String::new());
                }));
            }
        }
        line
    }
    fn request(self) -> Result<Opening, &'static str> {
        let a = self.app;
        let state = a.frame();
        let path = self.directory.get_untracked();
        let name = a.query.get_untracked();
        let invalid = a.t(
            "执行端或授权已变化，请重新核对。",
            "Manager or access changed. Review again.",
        );
        let v = state.view.as_ref().ok_or(invalid)?;
        let grant = v.grant(&state.device, now()).map_err(|_| invalid)?;
        let node = v.nodes.get(&self.manager.get_untracked()).ok_or(invalid)?;
        if !state.online
            || state.trust_failure
            || state.syncing
            || !node.current(now())
            || !can_open(grant, node)
            || !eligible(v, grant, node)
        {
            return Err(invalid);
        }
        if !local_path(&node.platform, &path) {
            return Err(if is_windows(&node.platform) {
                a.t(r"请填写目标电脑上的 Windows 绝对路径，例如 D:\Studio\Player。不能使用盘符根目录或网络路径。",r"Enter a Windows folder such as D:\Studio\Player, excluding the drive root or network shares.")
            } else {
                a.t("请填写目标电脑上以 / 开头的目录，例如 /srv/studio/player。不能使用相对路径或根目录。","Enter a folder starting with / such as /srv/studio/player. Do not use the root or a relative path.")
            });
        }
        if valid_text(&name, 160).is_err() {
            return Err(a.t(
                "请填写项目名称，最多 160 字节。",
                "Enter a project name up to 160 bytes.",
            ));
        }
        Ok(Opening {
            space: v.id.clone(),
            epoch: v.epoch,
            manager: node.id.clone(),
            device_label: format!(
                "{}  /  {} · {}",
                state.label(&v.id),
                node.name,
                node.platform
            ),
            directory: path,
            name,
        })
    }
    fn submit(self) {
        let a = self.app;
        let state = a.frame();
        if state.busy || !state.online || state.trust_failure || state.syncing {
            return;
        }
        if self.folder.get_untracked() {
            match self.request() {
                Ok(request) => {
                    a.alert.set(String::new());
                    self.review.set(Some(request));
                }
                Err(reason) => a.alert.set(reason.into()),
            }
            return;
        }
        let title = a.query.get_untracked();
        if valid_text(&title, 240).is_err() {
            a.alert.set(
                a.t(
                    "请填写会话名称，最多 240 字节。",
                    "Enter a title up to 240 bytes.",
                )
                .into(),
            );
            return;
        }
        let project = self.project.get_untracked();
        let node = self.manager.get_untracked();
        let bot = self.bot.get_untracked();
        if !state.view.as_ref().is_some_and(|v| {
            v.grant(&state.device, now()).is_ok_and(|g| {
                g.role != Role::Viewer
                    && g.permits("codex")
                    && g.may_project(&project)
                    && v.projects.contains_key(&project)
                    && v.nodes.get(&node).is_some_and(|n| eligible(v, g, n))
            }) && bot.as_ref().is_none_or(|id| {
                v.bots
                    .get(id)
                    .is_some_and(|b| b.project == project && b.execution.compatible(&node))
            })
        }) {
            a.alert.set(
                a.t(
                    "目标已变化，请重新核对。",
                    "Target changed. Review your selection.",
                )
                .into(),
            );
            return;
        }
        a.send(Event::Submit(Action::Create {
            project,
            node,
            title,
            bot,
        }));
    }
    fn confirm(self, request: Opening) -> View {
        let a = self.app;
        let p = palette();
        let mut form = panel().child(heading(a.t("授权并打开目录", "Authorize folder")));
        for (label, text) in [
            (
                a.t("工作区与执行电脑", "Workspace and computer"),
                &request.device_label,
            ),
            (a.t("工作目录", "Folder"), &request.directory),
            (
                a.t("项目、Bot 与首条会话", "Project, bot and first session"),
                &request.name,
            ),
        ] {
            form = form.child(view().gap_1().child(help(label)).child(body(text.clone())));
        }
        form.child(row().bg(p.amber_bg).p_3().rounded(px(10.)).child(icon(Icon::FolderAdd,18.,p.amber))
          .child(help(a.t("将此目录加入当前工作区，创建同名项目、Bot 和会话。执行端核验通过后才会生效。不会发送任务。","Adds this folder to the workspace and creates a project, bot and session after the manager verifies it. No task will run.")).flex_1().text_color(p.amber)))
        .child(row().flex_wrap().justify_end().child(button(a.t("返回修改","Edit"),false,move||self.review.set(None)))
        .child(command(Icon::Check,a.t("授权并创建","Authorize and create"),true,move||{
            if a.frame().busy || self.review.get_untracked().as_ref()!=Some(&request){return;}
            self.review.set(None);
            if self.request().as_ref()!=Ok(&request){
                a.alert.set(a.t("目标或授权已变化。请重新核对目录。","Target or access changed. Review folder again.").into());
                return;
            }
            a.send(Event::Submit(Action::OpenProject{node:request.manager.clone(),directory:request.directory.clone(),name:request.name.clone()}));
        })))
    }
}

fn advanced(form: Form, project: &str) -> View {
    let project = project.to_owned();
    let Form {
        app: a,
        bot_name: name,
        background,
        more,
        ..
    } = form;
    let group = view().gap_2().child(link(
        a.t("添加项目 Bot", "Add project bot"),
        move || more.update(|b| *b = !*b),
    ));
    #[cfg(windows)]
    let group = if a.status.get_untracked().route == "IPC" {
        group.child(native_picker(a, &project))
    } else {
        group
    };
    group.child(dynamic(move || {
        if !more.get() {
            return view();
        }
        let key = project.clone();
        view()
            .gap_2()
            .child(field(a, name, a.t("Bot 名称", "Bot name"), FieldKind::Text))
            .child(field(
                a,
                background,
                a.t("背景", "Background"),
                FieldKind::Text,
            ))
            .child(button(a.t("创建 Bot", "Create bot"), false, move || {
                if name.get_untracked().trim().is_empty() {
                    a.alert
                        .set(a.t("请输入 Bot 名称", "Enter a bot name").into());
                    return;
                }
                a.send(Event::Submit(Action::NewBot {
                    project: key.clone(),
                    name: name.get_untracked(),
                    background: background.get_untracked(),
                }));
                more.set(false);
            }))
    }))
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
            let Some(v) = &snapshot.view else { return list };
            let Some(project) = v.projects.get(&scope) else { return list };
            if !snapshot.online || snapshot.trust_failure || snapshot.syncing {
                return list.child(help(a.t("连接验证通过后可关联。","Connect and verify to link threads.")));
            }
            for item in threads {
                let review = Review {
                    key: format!("link/{}/{}/{}/{}",v.id,scope,item.id,item.version),
                    target: format!("{} / {} / {}", v.name,project.name,item.title),
                    effect: a.t("确认后有权查看此项目的设备也能阅读这条 Codex 会话的文字。原客户端占用时只能查看。",
                        "Linking shares the thread text with devices authorized for this project. Threads held by the original app remain read-only."),
                    confirm: a.t("确认关联原会话","Confirm link"),
                };
                let pick = item.clone();
                let directory = scope.clone();
                list = list.child(review.show(a,&item.title,move||a.send(Event::Attach(directory.clone(),pick.clone()))));
            }
            list
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_for_the_remote_os_before_review() {
        for path in [r"Z:\Example", "Z:/Example/Studio", r"d:\Test folder"] {
            assert!(local_path("windows x86_64", path));
            assert!(!local_path("linux x86_64", path));
        }
        for path in ["/sample", "/sample/studio one"] {
            assert!(local_path("linux x86_64", path));
            assert!(!local_path("Windows", path));
        }
        for path in [
            r"Z:\",
            r"Z:folder",
            r"\\example.invalid\share",
            r"\\?\Z:\sample",
            r"Z:\test\..\other",
            r"Z:\file:stream",
        ] {
            assert!(!local_path("Windows", path));
        }
        for path in [
            "/",
            "///",
            "//example.invalid/share",
            "./sample",
            "../example",
            "/sample/../other",
            "/sample\nbad",
            "~/example",
        ] {
            assert!(!local_path("linux", path));
        }
    }
}
