use super::*;
use nsh_core::element::ImageSrc;
use qrcode::QrCode;

fn entry(symbol: Icon, label: &str, hint: &str, press: impl Fn() + 'static) -> View {
    let p = palette();
    interactive(label, false, press)
        .min_h(px(76.))
        .flex_row()
        .items_center()
        .gap_3()
        .p_3()
        .rounded(px(12.))
        .bg(p.field)
        .border_1()
        .border_color(p.line)
        .child(workspace::tile(symbol, p.ink, p.bar))
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(heading(label))
                .child(help(hint)),
        )
        .child(icon(Icon::Right, 17., p.soft))
}

fn datum(label: &str, value: &str) -> View {
    view()
        .gap_1()
        .selectable(true)
        .child(small(label))
        .child(heading(value).text_size(px(15.)))
}
fn identity(a: Ui, device: &str) -> View {
    let fingerprint = device.to_owned();
    panel()
        .child(datum(
            a.t("此设备的公钥指纹", "This device’s public fingerprint"),
            device,
        ))
        .child(help(a.t(
            "请在发出邀请的设备上核对指纹。",
            "Compare this fingerprint on the inviting device.",
        )))
        .child(view().items_start().child(command(
            Icon::Copy,
            a.t("复制公钥指纹", "Copy fingerprint"),
            false,
            move || {
                drop(set_clipboard_text(fingerprint.clone()));
                a.alert
                    .set(a.t("已复制公钥指纹。", "Fingerprint copied.").into());
            },
        )))
}

#[cfg(windows)]
fn local_setup(a: Ui) -> View {
    let p = palette();
    panel()
        .child(title(a.t("创建本机工作站", "Create a workstation")))
        .child(help(a.t(
            "在这台电脑上创建服务器与执行端。每行填写一个已授权的项目目录。",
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
                .border_color(p.soft)
                .focus_visible(move |s| {
                    s.outline(px(2.))
                        .outline_offset(px(1.))
                        .outline_color(p.accent)
                })
                .text_color(p.ink)
                .multiline(true)
                .label(a.t("项目目录，每行一个", "Project folders, one per line"))
                .placeholder(a.t("粘贴项目目录", "Paste project folder"))
                .placeholder_color(p.soft)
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
        ))
}
#[cfg(windows)]
fn prepared_manager(a: Ui) -> Option<View> {
    let id = melody_engine::workstation::Instance::prepared()?;
    Some(panel().child(heading(a.t("本机部署工具提供了接入清单","Pending deployment on this computer")))
    .child(help(a.t("查看时将向本机部署工具提供此设备的公钥指纹。确认后才注册所选工作区。仅继续你本人发起的部署。","Review shares your public fingerprint with the local deployment tool. Only selected workspaces are registered after confirmation. Continue only if you initiated it.")))
    .child(command(Icon::Shield,a.t("核对待接入清单","Review workspaces"),true,move||{
        if !a.frame().busy { a.send(Event::Inspect(id.clone())); }
    })))
}

fn methods(a: Ui) -> View {
    let mut content=view().gap_3()
        .child(title(a.t("接入工作区","Connect a workspace")))
        .child(help(a.t("工作区保存项目和会话。服务器转发消息，执行端在目标电脑上运行任务。",
            "A workspace holds projects and sessions. The server routes messages. The Manager runs work on its computer.")));
    #[cfg(windows)]
    if let Some(prepared) = prepared_manager(a) {
        content = content.child(prepared);
    }
    content = content.child(entry(
        Icon::Scan,
        a.t("连接已有工作站", "Join workspace"),
        a.t(
            "使用可信设备发出的一次性邀请，核对后加入。",
            "Use a single-use invitation from a trusted device.",
        ),
        move || a.go(Page::Pair),
    ));
    #[cfg(windows)]
    {
        content = content
            .child(entry(
                Icon::Server,
                a.t("手动连接执行端", "Connect a Manager"),
                a.t(
                    "填写服务器地址，选择服务器接入文件和执行端连接文件。",
                    "Enter the server address and select trusted server and Manager files.",
                ),
                move || {
                    a.alert.set(String::new());
                    a.nav.setup.set(Setup::Manual);
                },
            ))
            .child(entry(
                Icon::Monitor,
                a.t("创建本机工作站", "Create a workstation"),
                a.t(
                    "第一次在本机运行服务器和执行端，或体验示例项目。",
                    "Start the server and Manager here, or try sample projects.",
                ),
                move || {
                    a.alert.set(String::new());
                    a.nav.setup.set(Setup::Local);
                },
            ));
    }
    content
}

pub(super) fn setup(a: Ui) -> View {
    let has_workspace = a.status.with_untracked(|s| s.view.is_some());
    #[cfg(windows)]
    let reviewed = computed(move || {
        a.status.with(|s| {
            s.enrollment
                .as_ref()
                .map(|p| (p.id.clone(), s.enrolled.clone()))
        })
    });
    let form = dynamic(move || {
        let mode = a.nav.setup.get();
        #[cfg(windows)]
        let review = reviewed.get();
        #[cfg(not(windows))]
        let review = None::<()>;
        let mut bar = row().justify_between();
        if mode != Setup::Methods || review.is_some() || has_workspace {
            bar = bar.child(tool(Icon::Back, a.t("返回", "Back"), move || {
                a.back();
            }));
        }
        bar = bar
            .child(brand())
            .child(tool(Icon::Lock, a.t("锁定", "Lock"), move || a.lock()));
        let mut body = view()
            .w_full()
            .max_w(px(620.))
            .p(px(if a.compact.get() { 16. } else { 28. }))
            .gap_4()
            .child(bar);
        #[cfg(windows)]
        if review.is_some() {
            let state = a.status.get_untracked();
            if let Some(plan) = &state.enrollment {
                return body
                    .child(enrollment(a, plan, &state.enrolled))
                    .child(notice(a));
            }
        }
        body = body.child(match mode {
            Setup::Methods => methods(a),
            #[cfg(windows)]
            Setup::Local => local_setup(a),
            #[cfg(windows)]
            Setup::Manual | Setup::Target => manual(a, mode),
        });
        if mode == Setup::Methods {
            body = body.child(link(a.t("连接与设备", "Manage"), move || {
                a.go(Page::Manage)
            }));
        }
        body.child(notice(a))
    });
    view().flex_1().bg(palette().field).child(
        form_scroll().flex_1().child(
            view()
                .w_full()
                .items_center()
                .pt(px(if a.compact.get() { 6. } else { 30. }))
                .child(form),
        ),
    )
}
#[cfg(windows)]
fn file_picker(a: Ui, server: bool) -> View {
    use nsh_core::picker::{FilePickRequest, PickedStatus};
    let value = if server {
        a.nav.credentials
    } else {
        a.nav.manager
    };
    let label = if server {
        a.t("服务器接入文件", "Server credentials")
    } else {
        a.t("执行端连接文件", "Manager link")
    };
    let expected = if server { Setup::Manual } else { Setup::Target };
    let max = if server { 16384 } else { 65536 };
    let loaded = computed(move || value.with(|s| !s.is_empty()));
    view().child(dynamic(move || {
        let caption = if loaded.get() {
            a.t("已选择，可重新选择", "Selected · choose another file")
        } else {
            a.t(
                "选择受信渠道提供的文件",
                "Select a file from a trusted source",
            )
        };
        entry(
            if loaded.get() { Icon::Check } else { Icon::Key },
            label,
            caption,
            move || {
                let generation = a.frame().generation;
                a.invitation.read(
                    pick_files(FilePickRequest::default().max_size(max)),
                    move |files| {
                        if a.page.get_untracked() != Page::Setup
                            || a.nav.setup.get_untracked() != expected
                            || a.frame().generation != generation
                            || !a.frame().unlocked
                        {
                            return;
                        }
                        let Some(file) = files.first() else { return };
                        let raw = std::str::from_utf8(file.data.bytes()).ok().map(str::trim);
                        if files.len() != 1
                            || file.status != PickedStatus::Read
                            || raw.is_none_or(str::is_empty)
                        {
                            value.set(Zeroizing::new(String::new()));
                            a.alert.set(
                                a.t(
                                    "无法读取此文件，请检查格式和大小。",
                                    "Check the file format and size.",
                                )
                                .into(),
                            );
                            return;
                        }
                        value.set(Zeroizing::new(raw.unwrap_or_default().to_owned()));
                        a.alert.set(String::new());
                    },
                );
            },
        )
    }))
}

#[cfg(windows)]
fn manual(a: Ui, mode: Setup) -> View {
    use melody_engine::workstation::Instance;
    let mut form = view()
        .gap_4()
        .child(title(a.t("手动连接执行端", "Connect a Manager")));
    if mode == Setup::Manual {
        form=form.child(help(a.t("先核对服务器，再选择执行端。地址必须与受信接入文件中的地址和端口完全一致。",
            "Match the server address and port to the trusted credentials, then choose the Manager.")))
            .child(field(a,a.nav.server,a.t("服务器地址和端口","Server address and port"),FieldKind::ServerAddress))
            .child(small(a.t("例如 edge.example.invalid:443","Example edge.example.invalid:443")))
            .child(file_picker(a,true))
            .child(command(Icon::Shield,a.t("核对服务器","Review server"),true,move||{
                let address=a.nav.server.get_untracked();
                let cred=a.nav.credentials.get_untracked();
                if address.trim().is_empty() || cred.is_empty(){
                    a.alert.set(a.t("请填写地址并选择服务器接入文件。","Enter an address and select the server file.").into());
                }else if Instance::server_fingerprint(&address,&cred).is_ok(){
                    a.alert.set(String::new());
                    a.nav.setup.set(Setup::Target);
                }else{
                    a.alert.set(a.t("地址或凭据无法匹配。请核对主机、端口和接入文件。","Check the host, port and server credentials.").into());
                }
            }));
    } else {
        let server = a.nav.server.get_untracked();
        let fingerprint = Instance::server_fingerprint(&server, &a.nav.credentials.get_untracked())
            .unwrap_or_default();
        form=form.child(panel().child(datum(a.t("服务器","Server"),&server)).child(datum(a.t("服务器证书指纹","Server certificate fingerprint"),&fingerprint)))
            .child(help(a.t("使用目标电脑导出的连接文件。该执行端须已向下方公钥授权。","Use a link exported by the target Manager. It must already authorize the public identity below.")))
            .child(file_picker(a,false))
            .child(command(Icon::Right,a.t("预览执行端","Review Manager"),true,move||{
                if a.frame().busy{return}
                let link=a.nav.manager.get_untracked();
                if link.is_empty() {a.alert.set(a.t("请选择执行端连接文件。","Select the Manager file.").into());return}
                a.send(Event::Manual(a.nav.server.get_untracked(),a.nav.credentials.get_untracked(),link));
            }))
            .child(identity(a,&a.frame().device));
    }
    form.child(link(a.t("取消接入", "Cancel setup"), move || {
        a.exit_setup()
    }))
}

#[cfg(windows)]
fn enrollment(
    a: Ui,
    plan: &melody_engine::workstation::EnrollmentPreview,
    outcomes: &[melody_engine::workstation::EnrollmentOutcome],
) -> View {
    use melody_engine::workstation::EnrollmentOutcome;
    let finished = !outcomes.is_empty();
    let p = palette();
    let mut pane = view()
        .gap_3()
        .child(title(if finished {
            a.t("接入结果", "Connection results")
        } else {
            a.t("核对工作区", "Review workspaces")
        }))
        .child(help(if plan.manual {
            a.t(
                "来源 · 手动选择的连接文件",
                "Source · manually selected files",
            )
        } else {
            a.t("来源 · 本机部署工具", "Source · local deployment tool")
        }))
        .child(
            panel()
                .child(datum(a.t("服务器", "Server"), &plan.server))
                .child(datum(
                    a.t("服务器证书指纹", "Server certificate fingerprint"),
                    &plan.fingerprint,
                )),
        );
    if !finished {
        pane=pane.child(help(a.t("逐项选择要接入的工作区。请通过可信渠道核对身份，远程执行端的名称将在连接后显示。","Select workspaces individually. Compare identities via a trusted channel. Remote names appear after verification.")));
    }
    let checks = signal(vec![false; plan.items.len()]);
    for (index, item) in plan.items.iter().enumerate() {
        let label = if item.local {
            item.label.clone()
        } else if item.label.is_empty() {
            format!(
                "{} · {}",
                a.t("远程执行端", "Remote Manager"),
                item.peer.chars().take(12).collect::<String>()
            )
        } else {
            item.label.clone()
        };
        let mut card = panel().gap_2();
        if let Some(result) = outcomes.get(index) {
            let (caption, color) = match result {
                EnrollmentOutcome::Added => (
                    a.t("已接入，执行端已验证", "Connected and verified"),
                    p.accent,
                ),
                EnrollmentOutcome::NotVerified => (
                    a.t("已保存，连接尚未验证", "Saved · connection not verified"),
                    p.amber,
                ),
                EnrollmentOutcome::Skipped => (a.t("已跳过", "Skipped"), p.soft),
                EnrollmentOutcome::Failed => (
                    a.t(
                        "接入失败，请核对身份和授权",
                        "Not added · check identity and access",
                    ),
                    p.danger,
                ),
            };
            card = card
                .child(heading(label))
                .child(help(caption).text_color(color));
        } else if item.known {
            card = card.child(heading(label)).child(help(a.t(
                "已有配置，保留原工作区。",
                "Already configured. The current workspace will be kept.",
            )));
        } else {
            card = card.child(dynamic(move || {
                let yes = checks.with(|v| v[index]);
                interactive(&label, yes, move || checks.update(|v| v[index] = !v[index]))
                    .role(AccessibilityRole::Checkbox)
                    .test_id(&format!("include-{index}"))
                    .accessibility_state(nsh_core::AccessibilityState {
                        checked: Some(if yes {
                            nsh_core::Checked::True
                        } else {
                            nsh_core::Checked::False
                        }),
                        ..Default::default()
                    })
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(icon(
                        if yes { Icon::Check } else { Icon::Stop },
                        20.,
                        if yes { p.accent } else { p.edge },
                    ))
                    .child(heading(label.clone()).flex_1())
            }));
        }
        if item.local {
            card=card.child(help(a.t("将在本机创建并启动执行端。管理员可按需打开目录，当前不授权任何目录。","Creates and starts a local Manager. Owners may open folders later. No folders are granted now.")));
        } else {
            card = card
                .child(datum(a.t("工作区标识", "Workspace ID"), &item.space))
                .child(datum(
                    a.t("执行端公钥指纹", "Manager fingerprint"),
                    &item.peer,
                ))
                .child(help(a.t(
                    "此设备须已获该工作区管理员授权。验证后会同步获准的项目与历史。连接文件没有目录清单，接入不会打开新目录。",
                    "This device needs owner access. Authorized projects and history sync after verification. The file lists no folders. Connecting opens no new folders.",
                )));
        }
        pane = pane.child(card);
    }
    if finished {
        return pane.child(command(
            Icon::Check,
            a.t("完成", "Done"),
            true,
            move || {
                if a.frame().view.is_some() {
                    a.home();
                } else {
                    a.exit_setup();
                }
            },
        ));
    }
    let key = plan.id.clone();
    pane.child(dynamic(move || {
        let chosen = checks.get();
        let n = chosen.iter().filter(|b| **b).count();
        if n == 0 {
            return view().child(help(a.t("尚未选择工作区。", "No workspaces selected.")));
        }
        let token = key.clone();
        let label = format!("{} ({n})", a.t("确认接入所选工作区", "Connect selected"));
        command(Icon::Check, &label, true, move || {
            if !a.frame().busy {
                a.nav.clear_secrets();
                a.send(Event::Enroll(token.clone(), chosen.clone()));
            }
        })
        .test_id("apply-enrollment")
    }))
    .child(link(a.t("取消接入", "Cancel setup"), move || {
        a.exit_setup()
    }))
}
pub(super) fn page(a: Ui, page: Page) -> View {
    let section = a.nav.section.get();
    let compact = a.compact.get();
    let caption = match page {
        Page::Pair => a.t("加入工作区", "Join a workspace"),
        Page::Manage => match section {
            Section::Server => a.t("服务器身份", "Server identity"),
            Section::Manager => a.t("执行端详情", "Manager details"),
            Section::Invite => a.t("邀请设备", "Invite device"),
            Section::Storage => a.t("历史与备份", "History & backup"),
            _ => a.t("连接与设备", "Connections"),
        },
        _ => a.t("设置", "Settings"),
    };
    let mut bar = row().flex_wrap();
    if page == Page::Pair
        || !section.root()
        || a.status.with_untracked(|s| s.view.is_none())
        || (page == Page::Manage && a.nav.source.get().is_some())
    {
        bar = bar.child(
            tool(Icon::Back, a.t("返回", "Back"), move || {
                a.back();
            })
            .test_id("settings-back"),
        );
    }
    bar = bar.child(title(caption).flex_1().min_w(px(115.)));
    if page == Page::Manage && section == Section::Overview {
        bar = bar.child(command(
            Icon::Add,
            if compact {
                a.t("接入", "Connect")
            } else {
                a.t("接入工作区", "Connect workspace")
            },
            true,
            move || a.go(Page::Setup),
        ));
    }
    let mut inner = view()
        .w_full()
        .max_w(px(if page == Page::Pair { 590. } else { 920. }))
        .p(px(if compact { 16. } else { 30. }))
        .gap_3()
        .child(bar)
        .child(notice(a));
    if page == Page::Manage && section.root() {
        let mut tabs = row()
            .gap_2()
            .flex_wrap()
            .role(AccessibilityRole::Tablist)
            .label(a.t("管理范围", "Manage connections"));
        for (section, label) in [
            (Section::Overview, a.t("工作区与服务器", "Workspaces")),
            (Section::Clients, a.t("已授权设备", "Devices")),
            #[cfg(windows)]
            (Section::Services, a.t("本机服务", "Services")),
        ] {
            tabs = tabs.child(
                tab(label, a.nav.section.get() == section, move || {
                    a.open_section(section, "")
                })
                .role(AccessibilityRole::Tab),
            );
        }
        inner = inner.child(tabs).child(hairline());
    }
    inner = match page {
        Page::Pair => inner.child(pair(a)),
        Page::Manage => inner.child(dynamic(move || devices(a, a.status.get()))),
        _ => inner.child(preferences(a)),
    };
    view().flex_1().child(
        form_scroll()
            .flex_1()
            .child(view().w_full().items_center().child(inner)),
    )
}
fn normalized_server(value: &str) -> String {
    let mut normalized = String::with_capacity(value.len());
    let mut chars = value.trim().chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, '。' | '．' | '：') {
            normalized.push(if c == '：' { ':' } else { '.' });
            chars.next_if_eq(&' ');
        } else {
            normalized.push(c);
        }
    }
    normalized
}

fn edit_server(a: Ui) {
    if a.frame().busy {
        return;
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    dismiss_keyboard();
    a.invitation.cancel();
    a.scanner.set(0);
    a.alert.set(String::new());
    a.nav.server_draft.set(a.nav.server.get_untracked());
    a.nav.editing_server.set(true);
}

fn apply_server(a: Ui) {
    if !a.nav.editing_server.get_untracked() || a.frame().busy {
        return;
    }
    let address = normalized_server(&a.nav.server_draft.get_untracked());
    if melody_engine::transport::Endpoint::validate_address(&address).is_err() {
        a.alert.set(
            a.t(
                "请填写服务器地址和端口，不含协议或路径。",
                "Enter the server and port without a scheme or path.",
            )
            .into(),
        );
        return;
    }
    a.nav.server.set(address);
    a.close_server_editor();
}

fn server_editor(a: Ui) -> View {
    view()
        .gap_3()
        .child(heading(a.t("指定服务器地址", "Specify server address")))
        .child(help(a.t(
            "仅接受地址和端口相符的邀请。此时不会连接。",
            "Only accept invitations matching this server and port. Applying the address won’t connect.",
        )))
        .child(form_field(
            a, a.nav.server_draft,
            a.t("服务器地址和端口", "Server address and port"),
            FieldKind::ServerAddress, Some(move || apply_server(a)),
        ))
        .child(dynamic(move || {
            let typed = a.nav.server_draft.get();
            let address = normalized_server(&typed);
            if typed != address && melody_engine::transport::Endpoint::validate_address(&address).is_ok() {
                datum(a.t("将使用此地址", "Address to apply"), &address)
            } else {
                view().child(small(a.t("例如 edge.example.invalid:443", "Example edge.example.invalid:443")))
            }
        }))
        .child(command(Icon::Check, a.t("应用地址", "Apply address"), true, move || apply_server(a)))
        .child(link(a.t("取消", "Cancel"), move || a.close_server_editor()))
}

fn server_constraint(a: Ui) -> View {
    view().child(dynamic(move || {
        let address = a.nav.server.get();
        if address.is_empty() {
            return link(
                a.t("指定服务器地址", "Specify server address"),
                move || edit_server(a),
            );
        }
        panel()
            .child(datum(
                a.t("仅接受此服务器的邀请", "Only accept invitations from"),
                &address,
            ))
            .child(command(
                Icon::Server,
                a.t("修改地址", "Edit address"),
                false,
                move || edit_server(a),
            ))
            .child(link(
                a.t("使用邀请中的地址", "Use invitation address"),
                move || {
                    if !a.frame().busy {
                        a.nav.server.set(String::new());
                        a.alert.set(String::new());
                    }
                },
            ))
    }))
}

fn pair(a: Ui) -> View {
    let phase = computed(move || {
        a.status
            .with(|s| (s.review.as_ref().map(|v| v.id.clone()), s.waiting))
    });
    view().gap_3().child(dynamic(move||{
        let (review,waiting)=phase.get();
        let state=a.status.get_untracked();
        let mut card=view().gap_3();
        if waiting {
            return card.child(title(a.t("等待可信设备确认","Waiting for approval")))
                .child(help(a.t("在原设备打开「连接与设备」，核对下方指纹，再选择项目、权限和有效期。","Open Connections on the trusted device. Compare the fingerprint, then choose projects, access and duration.")))
                .child(identity(a,&state.device))
                .child(button(a.t("停止等待","Stop waiting"),false,move||a.send(Event::Cancel)));
        }
        if review.is_some() && let Some(preview)=state.review.as_ref() {
            let key=preview.id.clone();
            return card.child(heading(a.t("核对邀请来源","Review the invitation")))
                .child(help(a.t("请与发出邀请的设备核对以下身份。确认后才会向执行端发送加入请求。","Compare these identities on the inviting device before requesting access.")))
                .child(panel().child(datum(a.t("服务器","Server"),&preview.server))
                    .child(datum(a.t("证书指纹","Certificate fingerprint"),&preview.fingerprint))
                    .child(datum(a.t("工作区标识","Workspace ID"),&preview.space))
                    .child(datum(a.t("执行端指纹","Manager fingerprint"),&preview.manager)))
                .child(command(Icon::Shield,a.t("确认并请求加入","Request access"),true,move||{
                    if !a.frame().busy {a.send(Event::ConfirmJoin(key.clone()))}
                }).test_id("confirm-join"))
                .child(link(a.t("放弃此邀请","Discard invitation"),move||a.send(Event::Cancel)));
        }
        if a.nav.editing_server.get() {
            return server_editor(a);
        }
        card=card.child(help(a.t("在可信设备的「连接与设备」里选择「邀请设备」。邀请码已包含服务器地址。","Choose Invite device in Connections on a trusted device. The invitation includes the server address.")));
    #[cfg(target_os = "android")]
    {
        card = card.child(super::camera::scanner(a));
    }
    #[cfg(target_os = "ios")]
    {
        card = card.child(super::ios::scanner(a));
    }
    card = card
        .child(field(
            a,
            a.code,
            a.t("一次性邀请码", "Single-use invitation"),
            FieldKind::Invitation,
        ))
        .child(link(
            a.t("粘贴邀请码", "Paste invitation"),
            move || {
                let generation = a.bus.snapshot().generation;
                a.invitation.read(
                    async { Zeroizing::new(clipboard_text().await) },
                    move |code| {
                        let current = a.bus.snapshot();
                        if current.unlocked
                            && current.generation == generation
                            && a.page.get_untracked() == Page::Pair
                        {
                            a.alert.set(String::new());
                            if code.trim().len() <= 512 {
                                a.code.set(code.trim().to_owned());
                            } else {
                                a.alert.set(a.t("邀请码过长", "Invitation too long").into());
                            }
                        }
                    },
                );
            },
        ))

        .child(command(Icon::Shield,a.t("核对邀请","Review invitation"),true,move||{
            if !a.frame().busy && !a.nav.editing_server.get_untracked() {
                #[cfg(target_os="ios")]
                dismiss_keyboard();
                a.invitation.cancel();
                let code=Zeroizing::new(a.code.get_untracked());
                let address=a.nav.server.get_untracked();
                if !address.trim().is_empty() && code.split_whitespace().nth(1)!=Some(address.trim()) {
                    a.alert.set(a.t("服务器地址与邀请不符，未发起连接。","The invitation does not match this server. No connection was made.").into());
                    return;
                }
                a.send(Event::Pair(code));
            }
        }));
        card.child(server_constraint(a))
    }))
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
fn origin(a: Ui, origin: melody_engine::sdk::Origin) -> &'static str {
    use melody_engine::sdk::Origin;
    match origin {
        Origin::Unrecorded => a.t("接入来源未记录", "Source not recorded"),
        Origin::Workstation => a.t("本机工作站创建", "Local workstation"),
        Origin::Manager => a.t("执行端配置导入", "Manager configuration"),
        Origin::Invitation => a.t("可信设备邀请", "Trusted device invitation"),
        Origin::Recovery => a.t("从恢复凭据接入", "Recovery"),
    }
}
fn shared_address(s: &Snapshot, info: &bus::Connection) -> bool {
    !info.server.is_empty()
        && s.spaces.iter().any(|space| {
            let other = &space.connection;
            other.server == info.server && other.fingerprint != info.fingerprint
        })
}
fn connection_group(a: Ui, s: &Snapshot) -> View {
    let p = palette();
    let mut column = view().gap_4();
    if s.spaces.is_empty() {
        return column
            .child(help(a.t(
                "还没有工作区。可通过邀请加入或接入已有配置。",
                "Connect using an invitation or an existing configuration.",
            )))
            .child(identity(a, &s.device));
    }
    let mut hosts = std::collections::BTreeMap::<(&str, &str), Vec<&bus::Space>>::new();
    for space in &s.spaces {
        let info = &space.connection;
        hosts
            .entry((&info.server, &info.fingerprint))
            .or_default()
            .push(space);
    }
    for ((address, _), spaces) in hosts {
        let first = spaces
            .iter()
            .find(|space| s.view.as_ref().is_some_and(|v| v.id == space.id))
            .unwrap_or(&spaces[0])
            .id
            .clone();
        let mut group = panel()
            .bg(p.base)
            .child(
                row()
                    .flex_wrap()
                    .child(icon(Icon::Cloud, 20., p.ink))
                    .child(heading(a.t("服务器", "Server")).flex_1())
                    .child(link(a.t("查看身份", "Review identity"), move || {
                        a.open_section(Section::Server, &first)
                    })),
            )
            .child(body(if address.is_empty() {
                a.t("本机通道", "Local channel")
            } else {
                address
            }))
            .child(help(a.t(
                "服务器转发加密消息。以下工作区中的执行端负责运行任务。",
                "The server routes encrypted messages. Managers run work in the workspaces below.",
            )));
        if shared_address(s, &spaces[0].connection) {
            group = group.child(
                row()
                    .items_start()
                    .child(icon(Icon::Alert, 18., p.amber))
                    .child(
                    help(a.t(
                        "同一地址记录了不同服务器身份。请分别核对指纹。",
                        "Multiple identities recorded at this address. Review each fingerprint.",
                    ))
                    .flex_1()
                    .text_color(p.amber),
                ),
            );
        }
        for space in spaces {
            let ctx = &space.connection;
            let (status, color) = workspace::presence(a, space);
            let id = space.id.clone();
            let label = format!("{} · {}", space.label, a.t("执行端详情", "Manager details"));
            let subtitle = if ctx.local {
                a.t("本机", "Local")
            } else {
                a.t("远程", "Remote")
            };
            let mut title = row()
                .gap_2()
                .flex_wrap()
                .child(heading(space.label.clone()))
                .child(small(format!("{} · {subtitle}", ctx.platform)));
            if ctx.platform.is_empty() {
                title = row().child(heading(space.label.clone()));
            }
            let count = space.projects.len();
            let hint = format!(
                "{} · {} {}",
                origin(a, ctx.origin),
                count,
                a.t("个项目", "projects")
            );
            let info = view().flex_1().gap_1().child(title).child(small(hint));
            let mut line =
                interactive(&label, false, move || a.open_section(Section::Manager, &id))
                    .test_id(&format!("manager-{}", space.id))
                    .p_3()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .border_1()
                    .border_color(p.line)
                    .bg(p.field);
            if !a.compact.get() {
                line = line.child(workspace::tile(
                    workspace::machine_icon(space),
                    p.ink,
                    p.bar,
                ));
            }
            line = line
                .child(info)
                .child(small(status).text_color(color))
                .child(icon(Icon::Right, 15., p.soft));
            group = group.child(line);
        }
        column = column.child(group);
    }
    if let Some(v) = s.view.as_ref()
        && v.grant(&s.device, now()).is_ok_and(|g| g.admin())
    {
        if !s.pending.is_empty() {
            column = column.child(command(
                Icon::Phone,
                a.t("核对新设备请求", "Review device requests"),
                true,
                move || a.open_section(Section::Clients, ""),
            ));
        }
        column = column.child(entry(
            Icon::PersonAdd,
            a.t("邀请设备", "Invite device"),
            &format!(
                "{} · {}",
                s.label(&v.id),
                a.t(
                    "在手机或另一台电脑上继续，按项目授权。",
                    "Continue on another device with project-level access."
                )
            ),
            move || a.open_section(Section::Invite, ""),
        ));
    }
    column
}

fn inspect(a: Ui, s: &Snapshot, section: Section) -> View {
    let requested = a.nav.inspecting.get();
    let chosen = if requested.is_empty() {
        s.view.as_ref().map(|v| v.id.as_str()).unwrap_or_default()
    } else {
        &requested
    };
    let Some(space) = s.spaces.iter().find(|w| w.id == chosen) else {
        return view().child(help(a.t(
            "此工作区已不可用。",
            "This workspace is no longer available.",
        )));
    };
    let info = &space.connection;
    let (state, ink) = workspace::presence(a, space);
    let active = s.view.as_ref().is_some_and(|v| v.id == chosen);
    let mut body = view().gap_3().child(
        row()
            .flex_wrap()
            .child(heading(space.label.clone()))
            .child(small(state).text_color(ink)),
    );
    let mut card = panel();
    if section == Section::Server {
        if info.server.is_empty() {
            card = card.child(help(a.t(
                "此工作区只记录了本机通道。",
                "Only a local connection is recorded for this workspace.",
            )));
        } else {
            card = card
                .child(datum(a.t("地址和端口", "Address and port"), &info.server))
                .child(datum(
                    a.t("服务器证书指纹", "Certificate fingerprint"),
                    &info.fingerprint,
                ));
        }
        card=card.child(datum(a.t("接入来源","Source"),origin(a,info.origin)))
            .child(help(a.t("地址用于定位服务，身份由可信接入材料固定。若来源有误，请停止操作并在可信设备上核对。","Credentials pin the server identity. Stop and compare with a trusted device if anything is unexpected.")));
        if active {
            card = card.child(workspace::connection(a, s));
            if s.online {
                card = card.child(command(
                    Icon::Retry,
                    a.t("重新核对连接", "Recheck connection"),
                    false,
                    move || a.send(Event::Retry),
                ));
            }
        }
        return body.child(card);
    }
    if !info.machine.is_empty() {
        card = card.child(datum(a.t("执行电脑", "Computer"), &info.machine));
    }
    card = card
        .child(datum(a.t("工作区标识", "Workspace ID"), &space.id))
        .child(datum(
            a.t("执行端公钥指纹", "Manager fingerprint"),
            &info.peer,
        ))
        .child(datum(a.t("接入来源", "Source"), origin(a, info.origin)));
    let key = space.id.clone();
    card = card.child(command(
        Icon::Cloud,
        a.t("核对服务器", "Review server"),
        false,
        move || a.open_section(Section::Server, &key),
    ));
    body = body.child(card);
    if active {
        if let Some(v) = &s.view {
            if !s.trust_failure
                && space.trusted
                && v.grant(&s.device, now()).is_ok_and(|g| g.admin())
            {
                body = body.child(project_folders(a, v));
            }
            for node in v.nodes.values() {
                body = body.child(resources::card(a, s, node));
            }
        }
    } else {
        let id = space.id.clone();
        body = body
            .child(help(a.t(
                "正在查看其他工作区，当前会话的执行目标未变。",
                "Viewing another workspace. The current session target has not changed.",
            )))
            .child(command(
                Icon::Workspace,
                a.t("切到此工作区", "Switch workspace"),
                true,
                move || a.choose(&id),
            ));
    }
    body
}

fn project_folders(a: Ui, v: &melody_engine::domain::View) -> View {
    let expanded = a.nav.expanded.get();
    let mut folders=panel()
        .child(heading(a.t("工作区项目目录","Workspace folders")))
        .child(help(a.t("仅显示本工作区已登记的项目，不代表执行端上所有可访问的位置。","These are the projects registered in this workspace. Managers may have access to other locations.")));
    if v.projects.is_empty() {
        return folders.child(help(
            a.t("尚未登记项目目录。", "No project folders registered."),
        ));
    }
    folders = folders.child(view().items_start().child(button(
        if expanded {
            a.t("隐藏目录", "Hide paths")
        } else {
            a.t("显示目录", "Show paths")
        },
        false,
        move || a.nav.expanded.set(!expanded),
    )));
    if expanded {
        let mut projects: Vec<_> = v.projects.values().collect();
        projects.sort_by_key(|project| (&project.name, &project.id));
        for project in projects {
            folders = folders.child(datum(
                &project.name,
                if project.directory.is_empty() {
                    a.t("未记录", "Not recorded")
                } else {
                    &project.directory
                },
            ));
        }
    }
    folders
}

fn devices(a: Ui, s: Arc<Snapshot>) -> View {
    match a.nav.section.get() {
        Section::Server | Section::Manager => inspect(a, &s, a.nav.section.get()),
        Section::Clients => clients(a, &s),
        Section::Invite => invite(a, &s),
        #[cfg(windows)]
        Section::Services => services(a, &s),
        Section::Storage => history_controls(a),
        Section::Overview => connection_group(a, &s),
    }
}

fn invite(a: Ui, s: &Snapshot) -> View {
    let Some(v) = &s.view else { return view() };
    let pane = view().gap_3().child(heading(s.label(&v.id)));
    if !s.online || s.trust_failure || !v.grant(&s.device, now()).is_ok_and(|g| g.admin()) {
        return pane.child(help(a.t(
            "需要此工作区的在线管理员授权。",
            "Connect as a workspace owner to invite devices.",
        )));
    }
    if !s.pending.is_empty() {
        return pane
            .child(help(a.t(
                "已收到加入请求。先核对设备和权限。",
                "A device is requesting access. Review its identity and permissions.",
            )))
            .child(command(
                Icon::Shield,
                a.t("核对设备", "Review device"),
                true,
                move || {
                    a.send(Event::ClearInvite);
                    a.open_section(Section::Clients, "");
                },
            ));
    }
    let Some((code, expires)) = s.invite.as_ref().filter(|(_, until)| *until > now()) else {
        return pane.child(panel().child(heading(a.t("在另一台设备上继续","Continue on another device")))
            .child(help(a.t("在新设备上选择「连接已有工作站」。扫码后回到这里，核对指纹并授权。生成邀请本身不会授予项目权限。",
            "Choose Join workspace on the new device, then scan the code. Return here to check the fingerprint and set access. The code alone grants no project access.")))
            .child(command(Icon::Scan,a.t("生成一次性邀请","Create invitation"),true,move||{
                if !a.frame().busy {a.send(Event::Invite)}
            })));
    };
    let value = code.clone();
    let expires = *expires;
    let space = v.id.clone();
    pane.child(
        panel()
            .child(qr(code))
            .child(help(a.t(
                "5 分钟内有效，仅可使用一次。请勿分享截图。",
                "Private one-use code. Valid for five minutes. Keep screenshots private.",
            )))
            .child(command(
                Icon::Copy,
                a.t("复制邀请码", "Copy invitation"),
                false,
                move || {
                    let current = a.frame();
                    if current.unlocked
                        && current.view.as_ref().is_some_and(|v| v.id == space)
                        && current.invite.as_ref().is_some_and(|(code, expiry)| {
                            *expiry == expires && *expiry > now() && *code == value
                        })
                    {
                        drop(set_clipboard_text(value.to_string()));
                        a.alert.set(
                            a.t(
                                "已复制。用完请清除剪贴板。",
                                "Copied. Clear the clipboard after use.",
                            )
                            .into(),
                        );
                    }
                },
            ))
            .child(link(a.t("隐藏邀请码", "Hide invitation"), move || {
                a.send(Event::ClearInvite)
            })),
    )
}
fn visible_scope(a: Ui, v: &melody_engine::domain::View, id: &str) -> View {
    let open = a.nav.inspecting.with(|who| who == id);
    let selected = id.to_string();
    let mut panel = view().gap_2().items_start().child(button(
        if open {
            a.t("收起可见范围", "Hide visible scope")
        } else {
            a.t("可见范围", "Visible scope")
        },
        false,
        move || {
            a.confirmation.set(String::new());
            a.nav.inspecting.set(if open {
                String::new()
            } else {
                selected.clone()
            });
        },
    ));
    if !open {
        return panel;
    }
    let Ok(visible) = v.for_device(id, now()) else {
        return panel.child(help(a.t("当前授权已过期。", "This grant has expired.")));
    };
    panel = panel.child(help(a.t(
        "按当前授权计算，包含已归档的会话。其他工作区需要分别授权。",
        "Current access includes archived sessions. Other workspaces need separate grants.",
    )));
    if visible.sessions.is_empty() {
        return panel.child(help(a.t(
            "此设备看不到任何会话。",
            "This device has no visible sessions.",
        )));
    }
    let mut rows = visible
        .sessions
        .values()
        .filter_map(|s| {
            Some((
                &visible.projects.get(&s.project)?.name,
                &visible.nodes.get(&s.node)?.name,
                &s.title,
                s.archived,
            ))
        })
        .collect::<Vec<_>>();
    rows.sort_unstable();
    let mut previous = None;
    for (project, node, title, archived) in rows {
        if previous != Some((project, node)) {
            panel = panel.child(heading(format!("{project} · {node}")));
            previous = Some((project, node));
        }
        let label = if archived {
            format!("{title} · {}", a.t("已归档", "Archived"))
        } else {
            title.clone()
        };
        panel = panel.child(body(label));
    }
    panel
}

fn clients(a: Ui, s: &Snapshot) -> View {
    let mut content = view().gap_3();
    let Some(v) = &s.view else {
        return content.child(identity(a, &s.device));
    };
    let Ok(owner) = v.grant(&s.device, now()) else {
        return content;
    };
    let live = s.online && !s.trust_failure && !s.busy;
    content = content.child(heading(s.label(&v.id))).child(help(a.t(
        "授权只适用于此工作区。切换工作区可查看其他授权。",
        "Device access applies to this workspace. Switch workspaces to review other grants.",
    )));
    if owner.admin() {
        for c in &s.pending {
            content = content.child(access::request(
                a,
                v,
                c,
                owner,
                s.online && !s.trust_failure,
            ));
        }
        content = content.child(command(
            Icon::PersonAdd,
            a.t("邀请设备", "Invite device"),
            false,
            move || a.open_section(Section::Invite, ""),
        ));
    }
    for grant in v
        .devices
        .values()
        .filter(|grant| grant.device == s.device || owner.admin())
    {
        let same = grant.device == s.device;
        let id = grant.device.clone();
        let name = if same {
            format!("{} · {}", grant.name, a.t("此设备", "This device"))
        } else {
            grant.name.clone()
        };
        let mut card = panel()
            .child(
                row()
                    .child(icon(Icon::Phone, 18., palette().soft))
                    .child(heading(name)),
            )
            .child(datum(a.t("公钥指纹", "Fingerprint"), &id))
            .child(access::summary(a, v, grant));
        if !same && owner.admin() {
            card = card.child(visible_scope(a, v, &id));
            if !live || s.syncing {
                card = card.child(help(a.t(
                    "连接验证通过后可撤销。",
                    "Connect and verify to revoke access.",
                )));
            } else {
                let review = Review {
                    key: format!("revoke/{}/{id}/{}",v.id,v.epoch),
                    target: format!("{} · {}",s.label(&v.id), grant.name),
                    effect: a.t("撤销会阻止此设备继续访问本工作区，已获取的内容无法收回。运行中的任务需单独核对。",
                        "This blocks future access to this workspace. Already downloaded data cannot be recalled. Check running tasks separately."),
                    confirm: a.t("确认撤销","Confirm revocation"),
                };
                card =
                    card.child(review.show(a, a.t("撤销访问", "Revoke access"), move || {
                        a.send(Event::Submit(Action::Revoke { device: id.clone() }))
                    }));
            }
        }
        content = content.child(card);
    }
    content
}
#[cfg(windows)]
fn services(a: Ui, s: &Snapshot) -> View {
    use melody_engine::workstation::Startup;
    let column = view().gap_3().child(help(a.t(
        "以下操作仅影响这台电脑。退出客户端后服务继续运行。",
        "These controls affect this computer only. Services keep running after exit.",
    )));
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
        let line = row().justify_between().child(body(format!(
            "{}  ·  {}",
            label,
            if running {
                a.t("运行中", "Running")
            } else {
                a.t("已停止", "Stopped")
            }
        )));
        if running {
            let review = Review {
                key: format!("service/{kind}/{startup:?}"),
                target: format!("{} · {label}", a.t("本机服务", "Local services")),
                effect: if kind == "server" {
                    a.t("停止本机 Server 会中断通过它连接的设备。不会关闭登录自启。",
                        "Stopping the local Server disconnects devices using it. Startup settings are unchanged.")
                } else {
                    a.t("停止本机 Manager 会中断它正在处理的任务。已完成的操作不会撤回。登录自启设置不变。",
                        "Stopping the local Manager interrupts its tasks. Completed actions remain. Startup settings are unchanged.")
                },
                confirm: if kind == "server" {
                    a.t("确认停止 Server", "Stop local Server")
                } else {
                    a.t("确认停止 Manager", "Stop local Manager")
                },
            };
            local = local.child(line).child(review.show(
                a,
                if kind == "server" {
                    a.t("停止 Server", "Stop Server")
                } else {
                    a.t("停止 Manager", "Stop Manager")
                },
                move || a.send(Event::Service(kind, false)),
            ));
        } else {
            local = local.child(line.child(button(a.t("启动", "Start"), false, move || {
                a.send(Event::Service(kind, true))
            })));
        }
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
    column.child(local)
}
fn history_controls(a: Ui) -> View {
    let s = a.status.get();
    let mut ranges = row().flex_wrap();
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
                "{} · {}",
                a.t("上次确认", "Last confirmed"),
                workspace::ago(a, v.protected_at)
            )));
        }
        card=card.child(sub(format!("{} · {}",v.name,a.t("已归档会话保留期","Archived conversations"))))
            .child(help(a.t("到期后会从整个工作区删除。保留有草稿或未决任务的会话。","Expired conversations are deleted across this space. Pending work and drafts are kept.")));
        if s.online && !s.trust_failure && !s.syncing {
            let mut options = row().flex_wrap();
            for (days, caption) in [
                (0, a.t("永久", "Keep")),
                (30, a.t("30 天", "30d")),
                (90, a.t("90 天", "90d")),
                (365, a.t("一年", "1y")),
            ] {
                let key = format!("expire/{}/{days}/{}", v.id, v.retention_version);
                let active = v.retention_days == days;
                options = options.child(tab(caption, active, move || {
                    if !active {
                        a.confirmation.set(key.clone());
                    }
                }));
            }
            card = card.child(options);
            for days in [0, 30, 90, 365] {
                let key = format!("expire/{}/{days}/{}", v.id, v.retention_version);
                if a.confirmation.get() == key {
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
                    card = card.child(
                        row()
                            .flex_wrap()
                            .child(button(a.t("取消", "Cancel"), false, move || {
                                a.confirmation.set(String::new())
                            }))
                            .child(button(&caption, true, move || {
                                if a.take_review(&key) {
                                    a.send(Event::Submit(Action::Retention { days, version }))
                                }
                            })),
                    );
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
            .child(help(a.t("颜色主题", "Color scheme")))
            .child(dynamic(move || {
                let mut choices = row()
                    .role(AccessibilityRole::Tablist)
                    .label(a.t("颜色主题", "Color scheme"))
                    .flex_wrap();
                for (scheme, title) in [
                    (Appearance::System, a.t("跟随系统", "System")),
                    (Appearance::Light, a.t("浅色", "Light")),
                    (Appearance::Dark, a.t("深色", "Dark")),
                ] {
                    choices = choices.child(
                        tab(title, a.appearance.get() == scheme, move || {
                            a.appearance.set(scheme);
                            set_color_scheme(scheme);
                        })
                        .role(AccessibilityRole::Tab),
                    );
                }
                choices
            }))
            .child(help(a.t("界面密度", "Density")))
            .child(dynamic(move || {
                let mut choices = row().flex_wrap();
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
    if !a.compact.get() {
        result = result.child(
            panel().child(sub(a.t("侧栏宽度", "Sidebar width"))).child(
                row()
                    .child(link("240", move || a.side.set(240.)))
                    .child(link("298", move || a.side.set(298.)))
                    .child(link("340", move || a.side.set(340.))),
            ),
        );
    }
    #[cfg(windows)]
    {
        result = result.child(desktop::preferences(a));
    }
    result
        .child(entry(
            Icon::History,
            a.t("历史与备份", "History and backup"),
            a.t(
                "管理本机加密缓存与工作区保留期。",
                "Manage encrypted history and workspace retention.",
            ),
            move || a.open_section(Section::Storage, ""),
        ))
        .child(view().child(dynamic(move || {
            if a.nav.expanded.get() {
                view()
                    .gap_2()
                    .child(link(
                        a.t("收起图标许可", "Hide icon license"),
                        move || a.nav.expanded.set(false),
                    ))
                    .child(small(include_str!("../assets/Lucide-LICENSE.txt")))
            } else {
                link(
                    a.t("图标许可 · Lucide", "Icon license · Lucide"),
                    move || a.nav.expanded.set(true),
                )
            }
        })))
        .child(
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

#[cfg(test)]
mod tests {
    use super::normalized_server;
    use melody_engine::transport::Endpoint;

    #[test]
    fn server_input_only_removes_a_single_space_after_ime_punctuation() {
        let host = "demo.example.invalid:443";
        assert_eq!(normalized_server("demo。 example．invalid： 443"), host);
        assert_eq!(normalized_server(host), host);
        for invalid in [
            "demo。  example.invalid:443",
            "demo. example.invalid:443",
            "demo.example.in valid:443",
            "demo.example.invalid: 443",
            "demo.example.invalid：\t443",
            "demo.example.invalid:443/other",
        ] {
            assert!(Endpoint::validate_address(&normalized_server(invalid)).is_err());
        }
    }
}
