use super::*;
use melody_engine::{
    domain::{Grant, Role, View as Book},
    link::Candidate,
};
use std::collections::BTreeSet;

const DAY: u64 = 86400;

#[derive(Clone)]
pub(super) struct Form {
    request: String,
    access: Grant,
    duration: u64,
    review: bool,
}

fn toggle(
    a: Ui,
    form: &Form,
    label: &str,
    key: &str,
    group: fn(&mut Grant) -> &mut BTreeSet<String>,
) -> View {
    let mut next = form.clone();
    let values = group(&mut next.access);
    let selected = values.remove(key);
    if !selected {
        values.insert(key.to_owned());
    }
    let state = if selected {
        a.t("已选", "Included")
    } else {
        a.t("未选", "Excluded")
    };
    tab(&format!("{label} · {state}"), selected, move || {
        a.bus.touch();
        a.confirmation.set(String::new());
        a.access.set(Some(next.clone()));
    })
}

fn initial(v: &Book, c: &Candidate) -> Form {
    let mut access = c.grant(v, Role::Viewer, 0);
    access.projects.clear();
    if access.nodes.len() != 1 {
        access.nodes.clear();
    }
    access.capabilities = Some(BTreeSet::new());
    Form {
        request: c.request.clone(),
        access,
        duration: DAY,
        review: false,
    }
}

fn choices(a: Ui, v: &Book, form: &Form) -> View {
    let mut roles = row().flex_wrap();
    for (role, label) in [
        (Role::Viewer, a.t("仅查看", "Read only")),
        (Role::Operator, a.t("操作员", "Operator")),
        (Role::Owner, a.t("管理员", "Owner")),
    ] {
        let mut next = form.clone();
        next.access.role = role.clone();
        let enabled = role == Role::Operator && v.grantable(&form.access.nodes).contains("codex");
        next.access.capabilities = Some(if enabled {
            BTreeSet::from(["codex".to_owned()])
        } else {
            BTreeSet::new()
        });
        roles = roles.child(tab(label, form.access.role == role, move || {
            a.bus.touch();
            a.access.set(Some(next.clone()));
        }));
    }
    let mut list = view()
        .gap_2()
        .child(heading(a.t("角色", "Role")))
        .child(roles);
    if form.access.admin() {
        list=list.child(help(a.t("管理员可访问此工作区现在和未来的全部项目、管理设备、打开目录与恢复权限。仅授予本人可信设备。","Owners can access all current and future projects, manage devices, open folders and handle recovery. Use only for your trusted devices.")).text_color(palette().danger));
    } else {
        list = list
            .child(help(if form.access.role == Role::Viewer {
                a.t(
                    "可查看所选项目和会话，不能执行或审批。",
                    "May read selected projects and sessions, without running or approving work.",
                )
            } else {
                a.t(
                    "仅在所选项目、执行端和能力范围内操作和审批。",
                    "Work and approve within the selected projects, Managers and capabilities.",
                )
            }))
            .child(heading(a.t("项目", "Projects")));
        if v.projects.is_empty() {
            list = list.child(help(a.t(
                "此工作区还没有项目。可先在可信设备上打开项目。",
                "Open a project on your trusted device first.",
            )));
        }
        for project in v.projects.values() {
            list = list.child(toggle(a, form, &project.name, &project.id, |g| {
                &mut g.projects
            }));
        }
        list = list.child(heading(a.t("执行端", "Managers")));
        for node in v.nodes.values() {
            list = list.child(toggle(a, form, &node.name, &node.id, |g| &mut g.nodes));
        }
        if form.access.role == Role::Operator {
            list = list.child(heading(a.t("可用能力", "Capabilities")));
            for key in v.grantable(&form.access.nodes) {
                list = list.child(toggle(a, form, &key, &key, |g| {
                    g.capabilities.as_mut().unwrap()
                }));
            }
        }
    }
    let mut times = row().flex_wrap();
    for (duration, label) in [
        (3600, a.t("1 小时", "1 hour")),
        (DAY, a.t("1 天", "1 day")),
        (7 * DAY, a.t("7 天", "7 days")),
        (90 * DAY, a.t("90 天", "90 days")),
    ] {
        let mut next = form.clone();
        next.duration = duration;
        times = times.child(tab(label, form.duration == duration, move || {
            a.bus.touch();
            a.access.set(Some(next.clone()));
        }));
    }
    list.child(heading(a.t("有效期", "Duration"))).child(times)
}

pub(super) fn summary(a: Ui, v: &Book, access: &Grant) -> View {
    let role = match access.role {
        Role::Owner => a.t("管理员", "Owner"),
        Role::Operator => a.t("操作员", "Operator"),
        Role::Viewer => a.t("仅查看", "Read only"),
    };
    let left = access.until.saturating_sub(now());
    let until = if access.until == u64::MAX {
        a.t("长期有效", "No expiry").to_owned()
    } else if left == 0 {
        a.t("已过期", "Expired").to_owned()
    } else if left > DAY {
        format!(
            "{} {}",
            left.div_ceil(DAY),
            a.t("天内到期", "days or less left")
        )
    } else if left >= 3600 {
        format!(
            "{} {}",
            left.div_ceil(3600),
            a.t("小时内到期", "h or less left")
        )
    } else {
        format!("{} {}", left.div_ceil(60), a.t("分钟内到期", "min left"))
    };
    let mut column = view().gap_1().child(heading(format!("{role} · {until}")));
    if access.admin() {
        return column.child(help(a.t(
            "全部项目和执行端，包括后续新增项目。可管理设备与恢复权限。",
            "All current and future projects, Managers, devices and recovery.",
        )));
    }
    let projects = access
        .projects
        .iter()
        .filter_map(|id| v.projects.get(id).map(|p| p.name.as_str()))
        .collect::<Vec<_>>()
        .join("、");
    let nodes = access
        .nodes
        .iter()
        .filter_map(|id| v.nodes.get(id).map(|n| n.name.as_str()))
        .collect::<Vec<_>>()
        .join("、");
    column = column
        .child(help(format!("{} · {projects}", a.t("项目", "Projects"))))
        .child(help(format!("{} · {nodes}", a.t("执行端", "Managers"))));
    if access.role == Role::Operator {
        if let Some(caps) = &access.capabilities {
            let names = caps.iter().cloned().collect::<Vec<_>>().join(" · ");
            column = column.child(help(format!("{} · {names}", a.t("能力", "Capabilities"))));
        }
        if !access.permits("codex") {
            column = column.child(help(a.t("无 Codex 操作权限。", "No Codex operations.")));
        }
    }
    column
}

pub(super) fn request(a: Ui, v: &Book, c: &Candidate, owner: &Grant, online: bool) -> View {
    let mut card = panel()
        .child(heading(a.t("新设备请求", "New device request")))
        .child(title(c.name.clone()))
        .child(view().selectable(true).child(body(c.id.clone())))
        .child(help(a.t(
            "请在新设备上比对完整公钥指纹。如果请求不是你发起的，拒绝本次申请。",
            "Compare the full public fingerprint on the new device. Deny any unexpected request.",
        )));
    if !online || c.expires <= now() || c.request.is_empty() {
        return card.child(help(a.t(
            "连接不可用或邀请已失效。请重新核对。",
            "Offline or expired. Review the invitation again.",
        )));
    }
    let Some(form) = a.access.get().filter(|value| value.request == c.request) else {
        let start = initial(v, c);
        let candidate = c.clone();
        return card.child(
            row()
                .flex_wrap()
                .child(button(a.t("拒绝", "Deny"), false, move || {
                    a.send(Event::Allow(candidate.clone(), None))
                }))
                .child(button(
                    a.t("指纹一致，选择权限", "Matched · choose access"),
                    true,
                    move || a.access.set(Some(start.clone())),
                )),
        );
    };
    if form.review {
        if form.access.until <= now()
            || form.access.until > owner.until
            || !form.access.admin()
                && (!form
                    .access
                    .projects
                    .iter()
                    .all(|id| v.projects.contains_key(id))
                    || !form.access.nodes.iter().all(|id| v.nodes.contains_key(id))
                    || !form
                        .access
                        .capabilities
                        .as_ref()
                        .is_some_and(|caps| caps.is_subset(&v.grantable(&form.access.nodes))))
        {
            return card
                .child(help(a.t(
                    "可授权范围已变，请重新选择。",
                    "Available permissions changed. Review again.",
                )))
                .child(button(
                    a.t("重新选择", "Start over"),
                    false,
                    move || a.access.set(None),
                ));
        }
        let candidate = c.clone();
        let grant = form.access.clone();
        let mut edit = form.clone();
        if edit.access.admin() {
            edit.access.capabilities = Some(BTreeSet::new());
        }
        edit.review = false;
        return card.child(summary(a, v, &grant)).child(
            row()
                .flex_wrap()
                .child(button(
                    a.t("修改权限", "Edit access"),
                    false,
                    move || a.access.set(Some(edit.clone())),
                ))
                .child(button(
                    if grant.admin() {
                        a.t("确认授予管理员权限", "Confirm owner access")
                    } else {
                        a.t("确认授权", "Grant access")
                    },
                    true,
                    move || {
                        if !a.frame().busy && candidate.expires > now() {
                            a.send(Event::Allow(
                                candidate.clone(),
                                Some(Box::new(grant.clone())),
                            ));
                        }
                    },
                )),
        );
    }
    card = card.child(choices(a, v, &form));
    let mut review = form.clone();
    let expires = owner.until.min(now() + form.duration);
    if form.access.admin() {
        review.access = c.grant(v, Role::Owner, expires);
    } else {
        review.access.until = expires;
        let available = v.grantable(&form.access.nodes);
        if let Some(selection) = review.access.capabilities.as_mut() {
            selection.retain(|key| available.contains(key));
        }
    }
    review.review = true;
    if expires < now() + form.duration {
        card = card.child(help(a.t(
            "有效期以你剩余的授权时间为限。",
            "Limited to your remaining access.",
        )));
    }
    if !review.access.admin()
        && (review.access.projects.is_empty() || review.access.nodes.is_empty())
    {
        card = card.child(help(a.t(
            "请选择至少一个项目和一个执行端。",
            "Choose a project and a Manager.",
        )));
    } else {
        card = card.child(button(
            a.t("核对授权范围", "Review grant"),
            true,
            move || a.access.set(Some(review.clone())),
        ));
    }
    card.child(link(a.t("取消", "Cancel"), move || a.access.set(None)))
}
