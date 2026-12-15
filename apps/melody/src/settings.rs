use super::*;
use nsh_core::element::ImageSrc;
use qrcode::QrCode;

pub(super) fn setup(a: Ui) -> View {
    let mut content = view()
        .w_full()
        .max_w(px(540.))
        .gap_4()
        .p_5()
        .child(brand())
        .child(title(a.t("接入工作区", "Connect your workspace")));
    #[cfg(windows)]
    {
        content = content.child(
            panel()
                .child(title(a.t("创建工作站", "Create a workstation")))
                .child(help(a.t(
                    "由此电脑运行 Manager 和 Server。每行一个已授权的项目目录。",
                    "Run Manager and Server here. Enter one approved project folder per line.",
                )))
                .child(
                    nsh_core::element::input()
                        .w_full()
                        .min_h(px(80.))
                        .p_3()
                        .text_size(px(15.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(palette().soft)
                        .text_color(palette().ink)
                        .multiline(true)
                        .placeholder(a.t("粘贴项目目录", "Paste project folder"))
                        .placeholder_color(palette().soft)
                        .value(move || a.folder.get())
                        .on_change(move |v: &str| {
                            a.folder.set(v.into());
                            a.bus.touch()
                        }),
                )
                .child(dynamic(move || {
                    tab(
                        if a.lan.get() {
                            a.t("✓ 允许局域网接入", "✓ LAN access enabled")
                        } else {
                            a.t("仅本机 · 点击开启局域网", "Local only · Enable LAN")
                        },
                        a.lan.get(),
                        move || a.lan.update(|v| *v = !*v),
                    )
                }))
                .child(help(a.t(
                    "开启后可在同一网络上配对手机，服务不会设为自启。",
                    "Enable LAN to pair a phone on this network. Autostart stays off.",
                )))
                .child(button(
                    a.t("创建工作站", "Create workstation"),
                    true,
                    move || {
                        let projects = a
                            .folder
                            .get_untracked()
                            .lines()
                            .map(str::trim)
                            .filter(|p| !p.is_empty())
                            .map(std::path::PathBuf::from)
                            .collect();
                        a.send(Event::Setup {
                            projects,
                            sample: false,
                            lan: a.lan.get_untracked(),
                        });
                    },
                ))
                .child(link(
                    a.t("用两个虚构项目体验", "Try two sample projects"),
                    move || {
                        a.send(Event::Setup {
                            projects: vec![],
                            sample: true,
                            lan: a.lan.get_untracked(),
                        })
                    },
                )),
        );
    }
    content = content
        .child(
            panel()
                .child(body(a.t("已有工作站", "Existing workstation")))
                .child(help(a.t(
                    "在可信设备的管理页选择「添加设备」，核对新设备的指纹。",
                    "Choose Add device on a trusted client, then verify the new fingerprint.",
                )))
                .child(button(
                    a.t("连接已有工作站", "Join workspace"),
                    !cfg!(windows),
                    move || a.go(Page::Pair),
                )),
        )
        .child(notice(a))
        .child(
            row()
                .child(link(a.t("锁定", "Lock"), move || a.lock()))
                .child(link(a.t("管理", "Manage"), move || a.go(Page::Manage))),
        );
    view().flex_1().child(
        scroll()
            .flex_1()
            .child(view().w_full().pt_5().items_center().child(content)),
    )
}
pub(super) fn page(a: Ui, page: Page) -> View {
    let caption = match page {
        Page::Pair => a.t("连接工作站", "Pair device"),
        Page::Manage => a.t("设备与服务", "Devices & services"),
        _ => a.t("设置", "Settings"),
    };
    let mut bar = row().px_4().py_3();
    if page == Page::Pair || a.status.with_untracked(|m| m.view.is_none()) {
        bar = bar.child(link(a.t("返回", "Back"), move || {
            a.send(Event::Cancel);
            a.code.set(String::new());
            a.go(Page::Workspace);
        }));
    }
    bar = bar.child(title(caption));
    let inner = view()
        .w_full()
        .max_w(px(780.))
        .p_4()
        .gap_4()
        .child(notice(a));
    let inner = match page {
        Page::Pair => inner.child(pair(a)),
        Page::Manage => inner.child(dynamic(move || devices(a, a.status.get()))),
        _ => inner.child(preferences(a)),
    };
    view().flex_1().child(bar).child(
        scroll()
            .flex_1()
            .child(view().w_full().items_center().child(inner)),
    )
}
fn pair(a: Ui) -> View {
    let mut card = panel()
        .child(sub(a.t("设备指纹", "Device fingerprint")))
        .child(title(
            a.bus.snapshot().device.chars().take(12).collect::<String>(),
        ))
        .child(help(a.t(
            "请核对上方指纹，只在自己信任的设备上确认。",
            "Check this fingerprint before confirming on your trusted device.",
        )));
    #[cfg(target_os = "android")]
    {
        card = card.child(super::camera::scanner(a));
    }
    card = card
        .child(field(
            a,
            a.code,
            a.t("一次性邀请码", "Single-use invitation"),
            true,
        ))
        .child(link(
            a.t("粘贴邀请码", "Paste invitation"),
            move || {
                drop(spawn(async move {
                    let code = clipboard_text().await;
                    a.code.set(code.trim().to_owned());
                }));
            },
        ))
        .child(dynamic(move || {
            let s = a.status.get();
            if s.waiting {
                button(a.t("取消等待", "Cancel request"), false, move || {
                    a.send(Event::Cancel)
                })
            } else {
                button(a.t("请求加入", "Request access"), true, move || {
                    if !a.bus.snapshot().busy {
                        a.send(Event::Pair(Zeroizing::new(a.code.get_untracked())))
                    }
                })
            }
        }));
    card
}
fn qr(code: &str) -> View {
    let Ok(q) = QrCode::new(code.as_bytes()) else {
        return view();
    };
    let grid = q.width();
    let side = (grid + 8) * 6;
    let mut pixels = vec![255u8; side * side * 4];
    for y in 0..grid {
        for x in 0..grid {
            if q[(x, y)] == qrcode::Color::Dark {
                for j in 0..6 {
                    for i in 0..6 {
                        let at = (((y + 4) * 6 + j) * side + (x + 4) * 6 + i) * 4;
                        pixels[at..at + 3].fill(0);
                    }
                }
            }
        }
    }
    let source = ImageSrc::rgba(side as u32, side as u32, pixels);
    view()
        .items_center()
        .child(image(source).w(px(222.)).h(px(222.)))
}
fn devices(a: Ui, s: Arc<Snapshot>) -> View {
    let mut column = view().w_full().gap_3();
    #[cfg(windows)]
    {
        use melody_engine::workstation::Startup;
        let mut local = panel().child(sub(a.t("本机服务", "Local services")));
        for (kind, label, running, startup) in [
            ("server", "Server", s.server, s.startup[0]),
            ("manager", "Manager", s.manager, s.startup[1]),
        ] {
            if startup == Startup::Absent {
                local = local.child(help(format!(
                    "{}  ·  {}",
                    label,
                    a.t("未在本机配置", "Not configured locally")
                )));
                continue;
            }
            let line = row()
                .justify_between()
                .child(body(format!(
                    "{}  ·  {}",
                    label,
                    if running {
                        a.t("运行中", "Running")
                    } else {
                        a.t("已停止", "Stopped")
                    }
                )))
                .child(button(
                    if running {
                        a.t("停止", "Stop")
                    } else {
                        a.t("启动", "Start")
                    },
                    false,
                    move || {
                        if running && a.confirmation.get_untracked() != kind {
                            a.confirmation.set(kind.into());
                            a.alert.set(
                                a.t("再次点击停止以确认。", "Select Stop again to confirm.")
                                    .into(),
                            );
                            return;
                        }
                        a.send(Event::Service(kind, !running))
                    },
                ));
            local = local.child(line);
            if startup == Startup::Conflict {
                local = local.child(help(a.t(
                    "自启项冲突，请检查本机设置。",
                    "Conflicting startup entry. Check local settings.",
                )));
                continue;
            }
            let enabled = startup == Startup::Enabled;
            local = local.child(
                row()
                    .child(help(if enabled {
                        a.t("登录自启已开启", "Starts at login")
                    } else {
                        a.t("登录自启已关闭", "Startup disabled")
                    }))
                    .child(link(
                        if enabled {
                            a.t("关闭自启", "Disable startup")
                        } else {
                            a.t("登录时启动", "Enable startup")
                        },
                        move || a.send(Event::Startup(kind, !enabled)),
                    )),
            );
        }
        column = column.child(local.child(help(a.t(
            "停止服务需再次点击确认。退出应用后，独立服务保持运行。",
            "Tap twice to stop a service. Services keep running after exit.",
        ))));
    }
    column = column.child(
        panel()
            .child(sub(a.t("连接", "Connection")))
            .child(body(if s.online {
                s.route.clone()
            } else {
                a.t("正在核对连接", "Checking connection").into()
            }))
            .child(help(format!(
                "{}  ·  {}",
                a.t("本机指纹", "This device"),
                s.device.chars().take(12).collect::<String>()
            )))
            .child(
                row()
                    .child(button(a.t("重新连接", "Reconnect"), false, move || {
                        a.send(Event::Retry)
                    }))
                    .child(link(
                        a.t("连接其他工作站", "Join another"),
                        move || a.go(Page::Pair),
                    )),
            ),
    );
    if let Some(v) = s.view.as_ref() {
        for node in v.nodes.values() {
            column = column.child(
                panel()
                    .child(sub(node.name.clone()))
                    .child(body(format!(
                        "{}  ·  {}",
                        node.platform,
                        if node.available {
                            a.t("可用", "Available")
                        } else {
                            a.t("未就绪", "Not ready")
                        }
                    )))
                    .child(help(
                        node.capabilities
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )),
            );
        }
        if v.devices.get(&s.device).is_some_and(|g| g.admin()) {
            for c in &s.pending {
                use melody_engine::domain::Role;
                let (allow, viewer, deny, owner) =
                    (c.id.clone(), c.id.clone(), c.id.clone(), c.id.clone());
                column=column.child(panel().child(sub(a.t("新设备请求","New device request")))
                    .child(title(format!("{}  ·  {}",c.name,c.id.chars().take(12).collect::<String>())))
                    .child(help(a.t("请先在两端核对指纹。操作员可处理现有项目和审批，不可管理设备。","Compare fingerprints first. Operators can work and approve in current projects but cannot manage devices.")))
                    .child(button(a.t("授予操作权限","Allow work and approvals"),true,move||a.send(Event::Allow(allow.clone(),Role::Operator,true))))
                    .child(row()
                        .child(button(a.t("仅查看","Read only"),false,move||a.send(Event::Allow(viewer.clone(),Role::Viewer,true))))
                        .child(link(a.t("拒绝","Deny"),move||a.send(Event::Allow(deny.clone(),Role::Viewer,false)))))
                    .child(dynamic(move||{
                        let key=owner.clone();
                        let yes=a.confirmation.get()==format!("owner/{key}");
                        let mut section=view().gap_2();
                        if yes {
                            section=section.child(help(a.t("管理员还可访问今后的项目、管理设备和恢复权限。仅授予你自己的可信设备。","Owners can also access future projects, administer devices and manage recovery. Grant only to a trusted personal device.")));
                        }
                        section.child(link(if yes{a.t("确认授予管理员权限","Confirm owner access")}else{a.t("更多权限","More permissions")},move||{
                            if yes{a.send(Event::Allow(key.clone(),Role::Owner,true))}else{a.confirmation.set(format!("owner/{key}"))}
                        }))
                    })));
            }
            let mut list = panel().child(sub(a.t("已授权设备", "Paired devices")));
            for dev in v.devices.values() {
                let key = dev.device.clone();
                let mut line = row().justify_between().child(body(format!(
                    "{} · {}",
                    dev.name,
                    key.chars().take(8).collect::<String>()
                )));
                if key != s.device {
                    line = line.child(dynamic(move || {
                        let target = key.clone();
                        let confirm = a.confirmation.get() == target;
                        link(
                            if confirm {
                                a.t("确认撤销", "Confirm")
                            } else {
                                a.t("撤销", "Revoke")
                            },
                            move || {
                                if confirm {
                                    a.send(Event::Submit(Action::Revoke {
                                        device: target.clone(),
                                    }))
                                } else {
                                    a.confirmation.set(target.clone())
                                }
                            },
                        )
                    }));
                }
                list = list.child(line);
            }
            if let Some((code, expires)) = &s.invite
                && *expires > now()
            {
                let value = code.clone();
                list = list
                    .child(qr(code))
                    .child(help(a.t(
                        "5 分钟内有效。请保密，仅可使用一次。",
                        "Private, single-use code. Valid for five minutes.",
                    )))
                    .child(button(
                        a.t("复制邀请码", "Copy invitation"),
                        true,
                        move || {
                            drop(set_clipboard_text(value.to_string()));
                        },
                    ))
                    .child(link(a.t("隐藏邀请码", "Hide invitation"), move || {
                        a.send(Event::ClearInvite)
                    }));
            } else {
                list = list.child(button(a.t("添加设备", "Add device"), true, move || {
                    a.send(Event::Invite)
                }));
            }
            column = column.child(list);
        }
    }
    column
}
fn history_controls(a: Ui) -> View {
    let s = a.status.get();
    let mut ranges = row();
    for (days, caption) in [
        (30, a.t("30 天", "30d")),
        (90, a.t("90 天", "90d")),
        (365, a.t("一年", "1y")),
        (0, a.t("全部", "All")),
    ] {
        ranges = ranges.child(tab(caption, s.cache_days == days, move || {
            a.send(Event::CacheDays(days))
        }));
    }
    let mut card = panel()
        .child(sub(a.t("本机历史缓存", "History on this device")))
        .child(ranges)
        .child(help(a.t(
            "仅影响本机。可在搜索时临时载入更早的消息。",
            "Only on this device. Load older messages from Search until lock.",
        )));
    if let Some(v) = &s.view
        && v.grant(&s.device, now()).is_ok_and(|g| g.admin())
    {
        card=card.child(sub(a.t("加密备份","Encrypted backup"))).child(help(if !v.protected {
            a.t("未设置恢复凭据。若设备全部丢失，可能无法恢复。请在原工作站运行 melody backup --out，指定一个新的离线文件。","Recovery is not set up. Losing all devices may prevent recovery. On the original workstation, run melody backup --out with a new offline file path.")
        }else if v.protected_at==0 {
            a.t("恢复凭据已设置，当前备份尚未确认。","Recovery is configured. Waiting for a confirmed backup.")
        }else{
            a.t("自动加密备份已开启。恢复时需核对原 Manager。","Automatic encrypted backups are on. The original Manager must verify recovery.")
        }));
        if v.protected_at > 0 {
            card = card.child(help(format!(
                "{} · {} s",
                a.t("上次确认距今", "Last confirmed"),
                now().saturating_sub(v.protected_at)
            )));
        }
        card=card.child(sub(format!("{} · {}",v.name,a.t("已归档会话保留期","Archived conversations"))))
            .child(help(a.t("到期后会从整个工作区删除。保留有草稿或未决任务的会话。","Expired conversations are deleted across this space. Pending work and drafts are kept.")));
        if s.online {
            let mut options = row();
            for (days, caption) in [
                (0, a.t("永久", "Keep")),
                (30, a.t("30 天", "30d")),
                (90, a.t("90 天", "90d")),
                (365, a.t("一年", "1y")),
            ] {
                let key = format!("expire/{}/{days}", v.id);
                let active = v.retention_days == days;
                options = options.child(tab(caption, active, move || {
                    if !active {
                        a.confirmation.set(key.clone());
                    }
                }));
            }
            card = card.child(options);
            for days in [0, 30, 90, 365] {
                if a.confirmation.get() == format!("expire/{}/{days}", v.id) {
                    let version = v.retention_version;
                    let caption = if days == 0 {
                        a.t("确认永久保留", "Confirm no expiry").to_string()
                    } else {
                        format!(
                            "{} {days} {}",
                            a.t("确认保留", "Confirm"),
                            a.t("天后删除", "days then delete")
                        )
                    };
                    card = card.child(button(&caption, true, move || {
                        a.send(Event::Submit(Action::Retention { days, version }))
                    }));
                }
            }
        } else {
            card = card.child(help(a.t("联网后可修改", "Connect to change retention")));
        }
    }
    card
}
fn preferences(a: Ui) -> View {
    let mut result = view().gap_4().child(
        panel()
            .child(sub(a.t("外观", "Appearance")))
            .child(link(a.t("English", "简体中文"), move || {
                a.zh.update(|z| *z = !*z)
            }))
            .child(help(a.t("界面密度", "Density")))
            .child(dynamic(move || {
                let mut choices = row();
                for (n, label) in [
                    a.t("紧凑", "Tight"),
                    a.t("标准", "Normal"),
                    a.t("舒适", "Roomy"),
                ]
                .into_iter()
                .enumerate()
                {
                    choices = choices.child(tab(label, a.density.get() == n as u8, move || {
                        a.density.set(n as u8)
                    }));
                }
                choices
            })),
    );
    if !narrow() {
        result = result.child(
            panel().child(sub(a.t("侧栏宽度", "Sidebar width"))).child(
                row()
                    .child(link("240", move || a.side.set(240.)))
                    .child(link("286", move || a.side.set(286.)))
                    .child(link("340", move || a.side.set(340.))),
            ),
        );
    }
    result.child(dynamic(move || history_controls(a))).child(
        panel()
            .child(sub(a.t("隐私与安全", "Privacy & security")))
            .child(help(if cfg!(windows) {
                a.t(
                    "空闲 15 分钟后锁定全部窗口。",
                    "All windows lock after 15 minutes idle.",
                )
            } else {
                a.t(
                    "进入后台立即遮挡，5 分钟后锁定。",
                    "Hide on background. Lock after five minutes.",
                )
            }))
            .child(button(a.t("立即锁定", "Lock now"), true, move || {
                a.lock()
            })),
    )
}
