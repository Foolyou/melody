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

fn choices(a: Ui, v: &Book, form: &Form) -> View {
    let mut list = view().gap_1().child(sub(a.t("项目", "Projects")));
    for project in v.projects.values() {
        list = list.child(toggle(a, form, &project.name, &project.id, |g| {
            &mut g.projects
        }));
    }
    list = list.child(sub(a.t("执行设备", "Execution devices")));
    for node in v.nodes.values() {
        list = list.child(toggle(a, form, &node.name, &node.id, |g| &mut g.nodes));
    }
    list = list.child(sub(a.t("可用能力", "Capabilities")));
    let available = v.grantable(&form.access.nodes);
    for key in &available {
        list = list.child(toggle(a, form, key, key, |g| {
            g.capabilities.as_mut().unwrap()
        }));
    }
    list = list.child(sub(a.t("有效期", "Duration")));
    for (duration, label) in [
        (3600, a.t("1 小时", "1 hour")),
        (DAY, a.t("1 天", "1 day")),
        (7 * DAY, a.t("7 天", "7 days")),
        (90 * DAY, a.t("90 天", "90 days")),
    ] {
        let mut next = form.clone();
        next.duration = duration;
        let caption = if duration == form.duration {
            format!("{} · {}", label, a.t("已选", "Selected"))
        } else {
            label.to_owned()
        };
        list = list.child(tab(&caption, duration == form.duration, move || {
            a.bus.touch();
            a.access.set(Some(next.clone()));
        }));
    }
    list
}

fn allow(a: Ui, c: &Candidate, g: Grant, primary: bool, label: &str) -> View {
    let candidate = c.clone();
    button(label, primary, move || {
        a.send(Event::Allow(candidate.clone(), Some(Box::new(g.clone()))));
    })
}

pub(super) fn request(a: Ui, v: &Book, c: &Candidate, owner: &Grant, online: bool) -> View {
    let mut section=panel().child(sub(a.t("新设备请求","New device request")))
        .child(title(format!("{}  ·  {}",c.name,c.id.chars().take(12).collect::<String>())))
        .child(help(a.t("先在另一台设备上核对指纹。操作员可以处理授权范围内的工作和审批，不能管理设备。","Compare fingerprints first. Operators can work and approve within scope. They cannot manage devices.")));
    if !online || c.expires <= now() || c.request.is_empty() {
        return section.child(help(a.t(
            "请检查连接、邀请和工作站版本。",
            "Check your connection, invitation and workstation version.",
        )));
    }
    let editing = a.access.get().filter(|value| value.request == c.request);
    let custom = editing.is_some();
    let form = editing.unwrap_or_else(|| Form {
        request: c.request.clone(),
        access: c.grant(v, Role::Operator, 0),
        duration: 90 * DAY,
    });
    let mut access = form.access.clone();
    access.until = owner.until.min(now() + form.duration);
    let caps = v.grantable(&access.nodes);
    let chosen = access.capabilities.as_mut().unwrap();
    chosen.retain(|k| caps.contains(k));
    let duration = access.until.saturating_sub(now()).div_ceil(60);
    let duration = if duration == 1440 {
        a.t("1 天", "1 day").to_owned()
    } else if duration.is_multiple_of(1440) {
        format!("{} {}", duration / 1440, a.t("天", "days"))
    } else {
        format!("{} {}", duration, a.t("分钟", "min"))
    };
    section = section.child(body(format!(
        "{} {} · {} {} · {} {} · {duration}",
        access.projects.len(),
        if access.projects.len() == 1 {
            a.t("个项目", "project")
        } else {
            a.t("个项目", "projects")
        },
        access.nodes.len(),
        if access.nodes.len() == 1 {
            a.t("台设备", "device")
        } else {
            a.t("台设备", "devices")
        },
        chosen.len(),
        if chosen.len() == 1 {
            a.t("项能力", "capability")
        } else {
            a.t("项能力", "capabilities")
        }
    )));
    if owner.until < now() + form.duration {
        section = section.child(help(a.t(
            "已按你的剩余授权时间缩短有效期。",
            "Access will end when your own permission expires.",
        )));
    }
    if custom {
        section = section.child(choices(a, v, &form)).child(link(
            a.t("还原当前全部范围", "Reset to all current resources"),
            move || a.access.set(None),
        ));
    } else {
        section = section.child(link(
            a.t("限制范围与时长", "Limit access and duration"),
            move || {
                a.confirmation.set(String::new());
                a.access.set(Some(form.clone()));
            },
        ));
    }
    if access.projects.is_empty() || access.nodes.is_empty() {
        section = section.child(help(a.t(
            "至少选择一个项目和一台设备。",
            "Choose a project and an execution device.",
        )));
    } else {
        if !access.permits("codex") {
            section = section.child(help(a.t(
                "未开放 Codex，无法发送指令或处理 Codex 审批。",
                "Codex messages and approvals are unavailable.",
            )));
        }
        section = section.child(allow(
            a,
            c,
            access.clone(),
            true,
            a.t("授予操作权限", "Allow work and approvals"),
        ));
        access.role = Role::Viewer;
        section = section.child(allow(
            a,
            c,
            access.clone(),
            false,
            a.t("仅查看", "Read only"),
        ));
    }
    let deny = c.clone();
    section = section.child(link(a.t("拒绝", "Deny"), move || {
        a.send(Event::Allow(deny.clone(), None))
    }));
    if custom {
        return section;
    }
    let key = format!("owner/{}", c.request);
    if a.confirmation.get() == key {
        section=section.child(help(a.t("管理员还可访问今后的项目、管理设备和恢复权限。仅授予你自己的可信设备。","Owners can also access future projects, administer devices and manage recovery. Grant only to a trusted personal device.")))
            .child(allow(a,c,c.grant(v,Role::Owner,access.until),false,a.t("确认授予管理员权限","Confirm owner access")));
    } else {
        section = section.child(link(a.t("更多权限", "More permissions"), move || {
            a.confirmation.set(key.clone())
        }));
    }
    section
}
