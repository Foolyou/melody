use super::*;
use melody_engine::domain::Node;
#[cfg(windows)]
use melody_engine::domain::Resources;
use std::collections::BTreeSet;

fn names(values: &BTreeSet<String>) -> String {
    values.iter().cloned().collect::<Vec<_>>().join(" · ")
}

pub(super) fn card(a: Ui, s: &Snapshot, node: &Node) -> View {
    let current = s.online && !s.trust_failure && node.current(now());
    let state = if s.trust_failure {
        a.t("身份异常，已阻断", "Blocked by identity check")
    } else if s.syncing {
        a.t("连接中", "Connecting")
    } else if current {
        a.t("在线", "Online")
    } else if !s.online {
        a.t(
            "工作区离线，显示上次同步的配置",
            "Workspace offline, showing cached configuration",
        )
    } else if !node.available {
        a.t("离线", "Offline")
    } else {
        a.t("最近未响应", "Not responding")
    };
    let mut card = panel()
        .child(sub(node.name.clone()))
        .child(body(format!("{}  ·  {state}", node.platform)));
    if s.view
        .as_ref()
        .is_some_and(|v| v.grant(&s.device, now()).is_ok_and(|g| g.admin()))
    {
        card=card.child(help(if node.usable().contains("project:open") {
            a.t("管理员可在新建会话时选择目录，每次打开前需确认。","Owners can select a folder when starting a session. Each new folder requires confirmation.")
        }else{
            a.t("此执行端未开放选择新目录的能力。","This Manager does not allow new folders.")
        }));
    }
    if node.preferred {
        card = card.child(help(a.t("优先执行设备", "Preferred when eligible")));
    }
    for (title, values) in [
        (a.t("已检测", "Detected"), &node.capabilities),
        (
            a.t("工作区已停用", "Disabled here"),
            &node.resources.disabled,
        ),
        (a.t("手动登记", "Declared"), &node.resources.declared),
    ] {
        if !values.is_empty() {
            card = card.child(help(format!("{title}  ·  {}", names(values))));
        }
    }
    if let Some(issue) = node.agent_issue
        && current
    {
        card = card.child(help(issue.message()));
    }
    #[cfg(windows)]
    if let Some(v) = &s.view
        && s.online
        && !s.trust_failure
        && v.grant(&s.device, now()).is_ok_and(|g| g.admin())
    {
        let form = a.resource.get();
        if let Some(f) = form.filter(|f| f.node == node.id && f.space == v.id) {
            return card.child(editor(a, node, f, !v.verifiers.contains_key(&node.id)));
        }
        let initial = Form {
            node: node.id.clone(),
            space: v.id.clone(),
            resources: node.resources.clone(),
            preferred: node.preferred,
        };
        card = card.child(link(
            a.t("配置能力", "Configure resources"),
            move || {
                clear(a);
                initial.edit(a)
            },
        ));
    }
    card
}

#[cfg(windows)]
#[derive(Clone)]
pub(super) struct Form {
    node: String,
    space: String,
    resources: Resources,
    preferred: bool,
}

#[cfg(windows)]
pub(super) fn clear(a: Ui) {
    a.resource.set(None);
    a.label.set(String::new());
}

#[cfg(windows)]
impl Form {
    fn edit(&self, a: Ui) {
        a.bus.touch();
        a.alert.set(String::new());
        a.confirmation.set(String::new());
        a.resource.set(Some(self.clone()));
    }
}

#[cfg(windows)]
fn editor(a: Ui, node: &Node, form: Form, agent: bool) -> View {
    let mut block = view().w_full().gap_2();
    if node.resources.version != form.resources.version {
        return block
            .child(body(a.t(
                "配置已变化，请重新打开",
                "Settings changed. Reopen to edit.",
            )))
            .child(link(a.t("关闭", "Close"), move || clear(a)));
    }
    let mut next = form.clone();
    next.preferred = !next.preferred;
    block = block.child(tab(
        a.t("满足条件时优先使用", "Prefer when eligible"),
        form.preferred,
        move || next.edit(a),
    ));
    let mut keys: BTreeSet<_> = node
        .capabilities
        .union(&node.resources.disabled)
        .cloned()
        .collect();
    if agent {
        keys.insert("codex".into());
    }
    for key in keys {
        let mut update = form.clone();
        let enabled = update.resources.disabled.insert(key.clone());
        if !enabled {
            update.resources.disabled.remove(&key);
        }
        let state = if enabled {
            a.t("允许", "Enabled")
        } else {
            a.t("停用", "Disabled")
        };
        block = block.child(tab(&format!("{key}  ·  {state}"), enabled, move || {
            update.edit(a)
        }));
    }
    block = block.child(help(a.t(
        "手动登记只供参考。调度时仍要核对设备上实际可用的能力。",
        "Declarations are hints. Scheduling requires a verified resource on this device.",
    )));
    for name in &form.resources.declared {
        let mut update = form.clone();
        update.resources.declared.remove(name);
        block = block.child(link(
            &format!("{}  ·  {name}", a.t("移除", "Remove")),
            move || update.edit(a),
        ));
    }
    let edit = form.clone();
    block = block
        .child(field(a, a.label, a.t("资源标签（勿填凭据）", "Resource label (no secrets)"), FieldKind::Text))
        .child(link(a.t("添加标签", "Add label"), move || {
            let mut update = edit.clone();
            let label = a.label.get_untracked().trim().to_owned();
            if !Resources::valid_label(&label) || update.resources.declared.len() >= 24 {
                a.alert.set(a.t("最多 24 项，小写字母开头，可用数字和短横线，限 32 字符，避开保留名", "Up to 24 labels. Start with a lowercase letter, then lowercase letters, digits or hyphens. Max 32. Avoid reserved names.").into());
                return;
            }
            update.resources.declared.insert(label);
            a.label.set(String::new());
            update.edit(a);
        }));
    let mut buttons = row().child(link(a.t("取消", "Cancel"), move || {
        clear(a);
        a.confirmation.set(String::new());
    }));
    if form.resources != node.resources || form.preferred != node.preferred {
        let key = format!(
            "resources/{}/{}/{}",
            form.space, form.node, node.resources.version
        );
        let ready = a.confirmation.get() == key;
        let validate = move || {
            if a.label.get_untracked().trim().is_empty() {
                return true;
            }
            a.alert.set(
                a.t("请先添加或清空标签", "Add or clear the pending label first")
                    .into(),
            );
            false
        };
        if ready {
            let subject = format!("{} · {}", a.status.get().label(&form.space), node.name);
            return block.child(buttons).child(panel()
                .child(heading(subject))
                .child(help(a.t("更改仅影响当前工作区。排队中且不再满足条件的任务会暂停。", "Applies to this space. Queued work that loses a required capability will be blocked.")))
                .child(button(a.t("确认应用", "Confirm changes"),true,move||{
                    if !validate() || !a.take_review(&key) {return;}
                    clear(a);
                    a.send(Event::Submit(Action::ConfigureNode {
                        node: form.node.clone(),
                        resources: form.resources.clone(),
                        preferred: form.preferred,
                    }));
                })));
        }
        buttons = buttons.child(button(
            a.t("保存配置", "Save settings"),
            true,
            move || {
                if validate() {
                    a.confirmation.set(key.clone());
                }
            },
        ));
    }
    block.child(buttons)
}
