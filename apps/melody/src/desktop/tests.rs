use super::*;
use melody_engine::domain::{Author, Grant, Node, Session, View as Ledger};
use nsh_core::{
    element::Root,
    platform::{ColorScheme, Idiom, Os},
};
use nsh_engine::EngineConfig;
use nsh_testing::Headless;

fn screen_data() -> Snapshot {
    let mut v = Ledger::empty("Studio");
    let project = v.project("Rehearsal", "demo");
    let actor = "operator".to_string();
    let node = "workstation".to_string();
    v.devices
        .insert(actor.clone(), Grant::owner(actor.clone(), "Test".into()));
    v.nodes.insert(
        node.clone(),
        Node {
            id: node.clone(),
            name: "Test station".into(),
            platform: "Windows".into(),
            available: true,
            capabilities: ["codex".to_string()].into_iter().collect(),
            preferred: true,
            last_seen: now(),
            resources: Default::default(),
            agent_issue: None,
        },
    );
    let lead = v.bot("Director", &project).unwrap();
    v.primary_bot = Some(lead.clone());
    for title in ["Alto", "Bass"] {
        let mut s = Session::new(&project, &node, title, now());
        s.bot = Some(lead.clone());
        if title == "Alto" {
            v.bots.get_mut(&lead).unwrap().main = Some(s.id.clone());
        }
        for i in 0..200 {
            s.add(Author::User, format!("{title} 第 {i} 段"), &actor, now());
        }
        v.sessions.insert(s.id.clone(), s);
    }
    let mut first = Snapshot::default();
    first.device = actor;
    first.spaces = vec![bus::Space {
        id: v.id.clone(),
        label: "Studio".into(),
        connection: Default::default(),
        trusted: true,
        verified: true,
        waiting: vec![],
        recent: vec![],
        requests: 0,
        projects: BTreeMap::from([(project, "Rehearsal".into())]),
        titles: v
            .sessions
            .values()
            .map(|s| (s.id.clone(), bus::SessionLabel::from(s)))
            .collect(),
    }];
    first.view = Some(Arc::new(v));
    first.online = true;
    first
}

#[component]
fn TestWorkspace() -> impl IntoElement {
    let mut state = screen_data();
    state.manager = true;
    state.startup[1] = melody_engine::workstation::Startup::Enabled;
    let (bus, events) = Bus::preview_events(state);
    let events = Arc::new(events);
    managed(
        app_window()
            .id("main")
            .title("Melody")
            .default_size(size(px(1260.), px(800.)))
            .content(move || {
                let events = events.clone();
                on_key("ctrl+o", move |_| {
                    bus.preview_update(|s| s.online = !s.online)
                });
                on_key("ctrl+i", move |_| {
                    bus.preview_update(|s| s.manager = !s.manager)
                });
                on_key("ctrl+j", move |_| {
                    let sent = events()
                        .into_iter()
                        .filter(|event| {
                            matches!(
                                event,
                                Event::Submit(Action::Send { .. })
                                    | Event::QueueMessage(_)
                                    | Event::Service(_, _)
                            )
                        })
                        .count();
                    bus.preview_update(|s| {
                        s.state = match sent {
                            0 => "No submissions",
                            1 => "Sent once",
                            _ => "Duplicate",
                        }
                    });
                });
                surface_on(bus, 0)
            }),
    )
}

fn workspace_in(scheme: ColorScheme) -> Result<Headless, String> {
    let mut config = EngineConfig::new(Root::of::<TestWorkspace>());
    config.environment.color_scheme = scheme;
    config.viewport = size(px(1260.), px(800.));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for("Rehearsal")?;
    Ok(app)
}

fn workspace() -> Result<Headless, String> {
    workspace_in(ColorScheme::Light)
}

#[test]
fn tab_focus_and_enter_collapse_in_both_themes() -> Result<(), String> {
    let mut normal = vec![];
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let mut app = workspace_in(scheme)?;
        let selector = "id:hide-sidebar";
        app.wait_for(selector)?;
        let background = |app: &Headless| -> Result<_, String> {
            Ok(app.screen().view_style(selector)?.unwrap().background_color)
        };
        let base = background(&app)?;
        app.press_key("tab")?;
        app.wait(Duration::from_millis(30))?;
        assert_ne!(background(&app)?, base);
        normal.push(base);
        app.press_key("enter")?;
        app.wait_for("Sidebar")?;
        app.wait_for_gone(selector, Duration::from_secs(1))?;
    }
    assert_ne!(normal[0], normal[1]);
    Ok(())
}

#[component]
fn PairingPrompt() -> impl IntoElement {
    app_window().id("main").content(|| {
        let input = InvitationInput::new();
        let shown = signal(false);
        let status = signal("Empty");
        let reply = stored(None::<tokio::sync::oneshot::Sender<()>>);
        view()
            .flex_1()
            .child(dynamic(move || title(status.get())))
            .child(dynamic(move || {
                if shown.get() {
                    return view()
                        .child(button("Leave", false, move || input.cancel()))
                        .child(button("Respond", false, move || {
                            let _ = reply.replace(None).unwrap().send(());
                            shown.set(false);
                        }));
                }
                button("Request", false, move || {
                    let (send, receive) = tokio::sync::oneshot::channel();
                    reply.replace(Some(send));
                    shown.set(true);
                    input.read(receive, move |_| status.set("Delivered"));
                })
            }))
    })
}

#[test]
fn pairing_response_survives_a_rebuilt_form_but_not_cancellation() -> Result<(), String> {
    let mut app = Headless::start(EngineConfig::new(Root::of::<PairingPrompt>()))
        .map_err(|e| e.to_string())?;
    app.wait_for("Request")?;
    app.press("Request")?;
    app.wait_for("Leave")?;
    app.press("Leave")?;
    app.press("Respond")?;
    app.wait_for("Request")?;
    app.wait(Duration::from_millis(75))?;
    assert!(app.screen().texts().contains(&"Empty"));
    app.press("Request")?;
    app.wait_for("Respond")?;
    app.press("Respond")?;
    app.wait_for("Delivered")
}

#[component]
fn TestJoin() -> impl IntoElement {
    let bus = Bus::preview(Snapshot::default());
    managed(app_window().id("main").content(move || surface_on(bus, 0)))
}

#[test]
fn invitation_and_server_editor_are_exclusive_and_keep_the_applied_constraint() -> Result<(), String>
{
    let mut config = EngineConfig::new(Root::of::<TestJoin>());
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    config.viewport = size(px(840.), px(860.));
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    let code = "label:Single-use invitation";
    let host = "label:Server address and port";
    let conflict = "The invitation does not match this server. No connection was made.";
    let timeout = Duration::from_secs(1);
    app.wait_for("Join workspace")?;
    app.press("Join workspace")?;
    app.wait_for(code)?;
    app.type_text(code, "invalid")?;
    app.press("Specify server address")?;
    app.wait_for(host)?;
    app.wait_for_gone(code, timeout)?;
    app.wait_for_gone("Review invitation", timeout)?;
    app.press("Apply address")?;
    app.wait_for("Enter the server and port without a scheme or path.")?;
    app.type_text(host, "demo。 invalid：443")?;
    app.wait_for("demo.invalid:443")?;
    app.press("Apply address")?;
    app.wait_for_gone(host, timeout)?;
    app.wait_for("Edit address")?;
    app.press("Edit address")?;
    app.wait_for(host)?;
    assert_eq!(app.screen().input_text(host)?, Some("demo.invalid:443"));
    app.type_text(host, "1")?;
    app.press("Cancel")?;
    app.wait_for("demo.invalid:443")?;
    app.press("Review invitation")?;
    app.wait_for(conflict)?;
    app.press("Use invitation address")?;
    app.wait_for_gone(conflict, timeout)?;
    app.wait_for("Specify server address")?;
    assert_eq!(app.screen().input_text(code)?, Some("invalid"));
    app.press("Specify server address")?;
    app.wait_for(host)?;
    app.press("id:settings-back")?;
    app.wait_for(code)?;
    assert_eq!(app.screen().input_text(code)?, Some("invalid"));
    app.press("id:settings-back")?;
    app.wait_for("Join workspace")?;
    app.press("Join workspace")?;
    app.wait_for(code)?;
    assert_eq!(app.screen().input_text(code)?, Some(""));
    app.wait_for("Specify server address")
}

#[test]
fn sidebar_project_and_window_shortcuts() -> Result<(), String> {
    let mut app = workspace()?;
    app.press("Rehearsal")?;
    app.wait_for("Detach")?;
    app.press_key("ctrl+b")?;
    app.wait_for("Sidebar")?;
    app.press("Sidebar")?;
    app.wait_for("Hide")?;
    app.press_key("ctrl+shift+n")?;
    app.wait(Duration::from_millis(100))?;
    let ids = app.window_ids()?;
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"pane-1".to_owned()));
    app.press_key("ctrl+l")?;
    app.wait_for("Unlock")?;
    app.wait_for_gone("Rehearsal", Duration::from_secs(2))?;
    Ok(())
}

#[test]
fn marked_text_must_be_confirmed_before_sending() -> Result<(), String> {
    let mut app = workspace()?;
    let input = "id:composer";
    app.press("Alto")?;
    app.wait_for(input)?;
    app.type_text(input, "one\u{2006}two ")?;
    app.compose(input, "ni\u{2006}hao")?;
    app.wait_for("Finish typing")?;
    assert!(!app.screen().texts().contains(&"Send"));
    app.press_key("ctrl+enter")?;
    app.press_key("ctrl+j")?;
    app.wait_for("No submissions")?;
    app.compose(input, "")?;
    app.wait_for("Send")?;
    assert_eq!(app.screen().input_text(input)?, Some("one\u{2006}two "));
    app.compose(input, "ni")?;
    app.wait_for("Finish typing")?;
    app.type_text(input, "你")?;
    app.wait_for("Send")?;
    assert_eq!(app.screen().input_text(input)?, Some("one\u{2006}two 你"));
    app.press_key("ctrl+enter")?;
    app.press_key("ctrl+j")?;
    app.wait_for("Sent once")?;
    Ok(())
}

#[test]
fn theme_overrides_system_and_returns_to_device_preference() -> Result<(), String> {
    let mut app = workspace()?;
    app.press("label:Settings")?;
    app.wait_for("label:Dark")?;
    let background = |app: &Headless| -> Result<_, String> {
        Ok(app
            .screen()
            .view_style("id:hide-sidebar")?
            .unwrap()
            .background_color)
    };
    let base = background(&app)?;
    app.press("label:Dark")?;
    app.wait(Duration::from_millis(100))?;
    assert!(app.screen().selected("label:Dark")?);
    assert_ne!(base, background(&app)?);
    app.press("label:System")?;
    app.wait(Duration::from_millis(100))?;
    assert_eq!(base, background(&app)?);
    Ok(())
}

#[test]
fn chinese_draft_split_and_keyboard_transfer() -> Result<(), String> {
    let mut app = workspace()?;
    app.press("Alto")?;
    app.wait_for("id:composer")?;
    app.type_text("id:composer", "草稿甲：继续检查")?;
    assert_eq!(
        app.screen().input_text("id:composer")?,
        Some("草稿甲：继续检查")
    );
    app.press("Split")?;
    app.wait_for("Open in main pane")?;
    app.wait_for("Alto 第 199 段")?;
    assert!(app.screen().in_selectable_view("Alto 第 199 段")?);
    app.wait_for("Bass 第 199 段")?;
    app.right_click("Alto 第 199 段")?;
    app.choose_menu_item("Copy message")?;
    assert_eq!(app.screen().clipboard(), Some("Alto 第 199 段"));
    app.press("Open in main pane")?;
    app.wait_for_gone("草稿甲：继续检查", Duration::from_secs(1))?;
    app.press_key("ctrl+shift+m")?;
    app.wait(Duration::from_millis(100))?;
    assert_eq!(app.window_ids()?.len(), 2);
    app.press_key("ctrl+shift+m")?;
    app.wait(Duration::from_millis(100))?;
    assert_eq!(app.window_ids()?.len(), 2);
    app.press_window_close("pane-1")?;
    app.wait(Duration::from_millis(80))?;
    assert_eq!(app.window_ids()?, ["main"]);
    app.wait_for("Alto 第 199 段")?;
    app.wait_for("Bass 第 199 段")?;
    Ok(())
}

#[test]
fn sidebar_drag_and_tab_detach() -> Result<(), String> {
    let mut app = workspace()?;
    let selector = "Drag to resize sidebar";
    let original = app.screen().layout(selector)?.unwrap().bounds.origin.x.0;
    app.drag(selector, point(px(85.), px(0.)), Default::default())?;
    let resized = app.screen().layout(selector)?.unwrap().bounds.origin.x.0;
    assert!((resized - original - 85.0).abs() < 2.0);
    app.press("Manage")?;
    app.wait_for("Detach")?;
    app.drag("id:tab-0", point(px(0.), px(-130.)), Default::default())?;
    app.wait(Duration::from_millis(100))?;
    assert_eq!(app.window_ids()?.len(), 2);
    Ok(())
}

#[test]
fn owner_resource_change_requires_confirmation_and_discards_unsubmitted_edits() -> Result<(), String>
{
    let mut app = workspace()?;
    app.press("Manage")?;
    app.wait_for("Workspaces")?;
    app.press("label:Studio · Manager details")?;
    app.wait_for("Configure resources")?;
    app.press("Configure resources")?;
    app.wait_for("codex  ·  Enabled")?;
    app.press("codex  ·  Enabled")?;
    app.wait_for("codex  ·  Disabled")?;
    app.scroll("Test station", px(300.))?;
    app.press("Save settings")?;
    app.wait_for("Confirm changes")?;
    app.press("Cancel")?;
    app.press("Configure resources")?;
    app.wait_for("codex  ·  Enabled")?;
    app.wait_for_gone("Confirm changes", Duration::from_secs(1))?;
    Ok(())
}

#[test]
fn pinned_lead_keeps_other_sessions_visible_and_preselects_the_right_bot() -> Result<(), String> {
    let mut app = workspace()?;
    assert!(app.screen().selected("label:Projects")?);
    for mode in ["Timeline", "Projects"] {
        app.press(mode)?;
        app.wait_for("Bass")?;
        app.wait_for("Alto")?;
        assert_eq!(app.screen().count("Alto")?, 1);
    }
    app.press("Start lead conversation")?;
    app.wait_for("Independent")?;
    assert!(!app.screen().selected("label:Independent")?);
    assert!(app.screen().selected("label:Director")?);
    Ok(())
}

#[test]
fn review_keeps_private_notes_and_only_selected_projects() -> Result<(), String> {
    let mut app = workspace()?;
    app.press("Alto")?;
    app.wait_for("Details")?;
    app.press("Details")?;
    app.wait_for("Delegate to projects")?;
    let common = "label:Shared goal (optional)";
    let note = "label:Notes for this project only";
    app.type_text(common, "Release")?;
    app.press("○  Rehearsal")?;
    app.wait_for("Codex directly")?;
    app.scroll("Delegate to projects", px(326.))?;
    app.type_text(note, "ALTO")?;
    app.press("Review assignments")?;
    app.wait_for("Review each delivery")?;
    app.wait_for("Release\n\nALTO")?;
    app.press("Edit assignments")?;
    app.wait_for(note)?;
    assert_eq!(app.screen().input_text(note)?, Some("ALTO"));
    assert_eq!(app.screen().input_text(common)?, Some("Release"));
    app.press("✓  Rehearsal")?;
    app.wait_for_gone(note, Duration::from_secs(1))?;
    Ok(())
}

#[component]
fn RestoreAcrossSpaces() -> impl IntoElement {
    let mut start = screen_data();
    let mut next = screen_data();
    let other = next.view.take().unwrap();
    next.spaces[0].label = "Second".into();
    start.spaces.extend(next.spaces);
    let bus = Bus::preview(start);
    managed(
        app_window()
            .id("main")
            .title("Melody")
            .default_size(size(px(1260.), px(800.)))
            .content(move || {
                for (shortcut, revoke) in [("ctrl+r", false), ("ctrl+t", true)] {
                    let other = other.clone();
                    on_key(shortcut, move |_| {
                        let key = |title: &str| {
                            let session =
                                other.sessions.values().find(|s| s.title == title).unwrap();
                            Destination::session(&other.id, &session.id)
                        };
                        let mut pane = Pane::new(0);
                        pane.tabs = vec![key("Alto"), key("Bass")];
                        pane.active = Some(key("Alto"));
                        pane.split = Some(key("Bass"));
                        restore(member(0).unwrap().ui, pane);
                        bus.preview_update(|state| {
                            let mut current = other.clone();
                            if revoke {
                                let right = key("Bass").session_id().unwrap().to_owned();
                                state
                                    .spaces
                                    .iter_mut()
                                    .find(|s| s.id == other.id)
                                    .unwrap()
                                    .titles
                                    .remove(&right);
                                Arc::make_mut(&mut current).sessions.remove(&right);
                            }
                            state.view = Some(current);
                        });
                    });
                }
                surface_on(bus, 0)
            }),
    )
}

fn delayed_workspace() -> Result<Headless, String> {
    let mut config = EngineConfig::new(Root::of::<RestoreAcrossSpaces>());
    config.viewport = size(px(1260.), px(800.));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for("Rehearsal")?;
    Ok(app)
}

#[test]
fn revoked_secondary_session_stays_closed_after_changing_space() -> Result<(), String> {
    let mut app = delayed_workspace()?;
    app.press_key("ctrl+t")?;
    app.wait_for("Alto 第 199 段")?;
    app.wait_for_gone("Open in main pane", Duration::from_millis(200))?;
    app.wait_for_gone("Bass 第 199 段", Duration::from_millis(200))?;
    Ok(())
}

#[test]
fn restore_split_after_changing_space() -> Result<(), String> {
    let mut app = delayed_workspace()?;
    app.press_key("ctrl+r")?;
    app.wait_for("Alto 第 199 段")?;
    app.wait_for("Open in main pane")?;
    app.wait_for("Bass 第 199 段")?;
    Ok(())
}

#[test]
fn secondary_width_does_not_change_primary_navigation() -> Result<(), String> {
    let mut app = workspace()?;
    app.press("Rehearsal")?;
    app.wait_for("Detach")?;
    app.press_key("ctrl+shift+n")?;
    app.wait(Duration::from_millis(100))?;
    assert_eq!(app.window_ids()?.len(), 2);
    app.set_viewport(size(px(530.), px(760.)))?;
    assert!(app.window_state("main")?.unwrap().content_bounds.size.width > px(780.));
    assert!(
        app.window_state("pane-1")?
            .unwrap()
            .content_bounds
            .size
            .width
            < px(780.)
    );
    app.wait_for("Me")?;
    app.wait_for("id:hide-sidebar")?;
    app.set_viewport(size(px(1040.), px(760.)))?;
    app.wait_for_gone("Me", Duration::from_secs(1))?;
    app.wait_for("Detach")?;
    Ok(())
}

#[test]
fn compact_window_restores_tabs_split_and_draft_at_large_text() -> Result<(), String> {
    let mut config = EngineConfig::new(Root::of::<TestWorkspace>());
    config.viewport = size(px(1260.), px(800.));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    config.environment.font_scale = 1.4;
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for("Alto")?;
    app.press("Alto")?;
    app.wait_for("id:composer")?;
    app.type_text("id:composer", "进度核对")?;
    app.press("Split")?;
    app.wait_for("Open in main pane")?;
    app.set_viewport(size(px(490.), px(780.)))?;
    app.wait_for_gone("Open in main pane", Duration::from_secs(1))?;
    app.wait_for_gone("Hide", Duration::from_secs(1))?;
    app.wait_for("id:composer")?;
    assert_eq!(app.screen().input_text("id:composer")?, Some("进度核对"));
    app.set_viewport(size(px(1300.), px(820.)))?;
    app.wait_for("Hide")?;
    app.wait_for("Open in main pane")?;
    assert_eq!(app.screen().input_text("id:composer")?, Some("进度核对"));
    app.press_key("ctrl+b")?;
    app.wait_for("Sidebar")?;
    app.press("Sidebar")?;
    app.wait_for("Hide")?;
    Ok(())
}

#[component]
fn StreamingWorkspace() -> impl IntoElement {
    let bus = Bus::preview(screen_data());
    managed(
        app_window()
            .id("main")
            .title("Melody")
            .default_size(size(px(1260.), px(800.)))
            .content(move || {
                let remaining = signal(0u8);
                on_key("ctrl+j", move |_| remaining.set(10));
                let _feed = set_interval(Duration::from_millis(32), move || {
                    let steps = remaining.get_untracked();
                    if steps == 0 {
                        return;
                    }
                    bus.preview_update(|state| {
                        let view = Arc::make_mut(state.view.as_mut().unwrap());
                        let session = view
                            .sessions
                            .values_mut()
                            .find(|s| s.title == "Alto")
                            .unwrap();
                        let message = session.messages.last_mut().unwrap();
                        message.author = Author::Agent;
                        message.body = format!("Reply segment {}", 11 - steps);
                    });
                    remaining.set(steps - 1);
                });
                surface_on(bus, 0)
            }),
    )
}

#[test]
fn context_copy_keeps_the_selected_message_during_streaming() -> Result<(), String> {
    let mut config = EngineConfig::new(Root::of::<StreamingWorkspace>());
    config.viewport = size(px(1260.), px(800.));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for("Alto")?;
    app.press("Alto")?;
    app.wait_for("Alto 第 198 段")?;
    app.press_key("ctrl+j")?;
    app.wait_for_gone("Alto 第 199 段", Duration::from_secs(2))?;
    app.right_click("Alto 第 198 段")?;
    app.wait_for("Reply segment 10")?;
    app.choose_menu_item("Copy message")?;
    assert_eq!(app.screen().clipboard(), Some("Alto 第 198 段"));
    assert!(app.screen().in_selectable_view("Reply segment 10")?);
    Ok(())
}

#[component]
fn MultiWorkspace() -> impl IntoElement {
    use melody_engine::domain::State;
    let mut first = screen_data();
    let mut second = screen_data();
    let sid;
    let other;
    {
        let v = Arc::make_mut(second.view.as_mut().unwrap());
        v.name = "Remote".into();
        let s = v.sessions.values_mut().find(|s| s.title == "Alto").unwrap();
        s.turn = Some("sample".into());
        s.messages.clear();
        s.decide(
            "sample",
            "test playback".into(),
            "Review command".into(),
            v.epoch,
            now(),
        )
        .unwrap();
        sid = s.id.clone();
        let space = &mut second.spaces[0];
        space.label = v.name.clone();
        space.waiting.push(bus::Waiting {
            id: s.id.clone(),
            title: s.title.clone(),
            node: "Station".into(),
            project: "Rehearsal".into(),
            state: State::Approval,
            updated: now(),
            excerpt: "Review command".into(),
        });
        other = second.view.take().unwrap();
    }
    first.spaces.extend(second.spaces);
    let v = Arc::make_mut(first.view.as_mut().unwrap());
    v.nodes
        .values_mut()
        .next()
        .unwrap()
        .capabilities
        .insert("project:open".into());
    let mut viewer = Grant::owner("viewer".into(), "Test reader".into());
    viewer.role = melody_engine::domain::Role::Viewer;
    viewer
        .projects
        .insert(v.projects.keys().next().unwrap().clone());
    viewer.nodes.insert("workstation".into());
    v.devices.insert(viewer.device.clone(), viewer);
    first.pending.push(melody_engine::link::Candidate {
        id: melody_engine::domain::id(),
        request: melody_engine::domain::id(),
        name: "Guest".into(),
        expires: now() + 240,
    });
    first.search = Some((
        checksum(b"Alto"),
        vec![Destination::session(&other.id, &sid)],
    ));
    for space in &mut first.spaces {
        space.connection.server = "example.invalid:443".into();
        space.connection.fingerprint = space.label.clone();
    }
    let bus = Bus::preview(first);
    managed(
        app_window()
            .id("main")
            .title("Melody")
            .default_size(size(px(1260.), px(800.)))
            .content(move || {
                let remote = other.clone();
                let session = sid.clone();
                on_key("ctrl+g", move |_| {
                    bus.preview_update(|state| {
                        state.comparison = comparison::read(
                            &remote,
                            &state.device,
                            0,
                            &Destination::session(&remote.id, &session),
                            None,
                        );
                    })
                });
                on_key("ctrl+d", move |_| {
                    bus.preview_update(|state| {
                        state.spaces.truncate(1);
                        state.comparison = None;
                    })
                });
                let other = other.clone();
                on_key("ctrl+r", move |_| {
                    bus.preview_update(|state| {
                        state.view = Some(other.clone());
                        state.pending.clear();
                    })
                });
                on_key("ctrl+t", move |_| {
                    bus.preview_update(|state| {
                        let v = Arc::make_mut(state.view.as_mut().unwrap());
                        let session = v.sessions.values_mut().find(|s| s.title == "Alto").unwrap();
                        if let Some(ap) = session.approval.take() {
                            session.add(
                                Author::System,
                                format!("Denied · {}", ap.action),
                                "remote-client",
                                now(),
                            );
                            session.state = State::Unconfirmed;
                        }
                        state.spaces[1].waiting.clear();
                    })
                });
                on_key("ctrl+e", move |_| {
                    bus.preview_update(|state| {
                        let v = Arc::make_mut(state.view.as_mut().unwrap());
                        v.epoch += 1;
                        for s in v.sessions.values_mut() {
                            if let Some(ap) = &mut s.approval {
                                ap.expires = now();
                            }
                        }
                    })
                });
                on_key("ctrl+u", move |_| {
                    bus.preview_update(|state| {
                        if let Some(ap) = state
                            .view
                            .as_ref()
                            .unwrap()
                            .sessions
                            .values()
                            .find_map(|s| s.approval.as_ref())
                        {
                            state
                                .decisions
                                .insert(ap.id.clone(), bus::DecisionState::Unknown);
                        }
                    })
                });
                surface_on(bus, 0)
            }),
    )
}

fn multi() -> Result<Headless, String> {
    let mut config = EngineConfig::new(Root::of::<MultiWorkspace>());
    config.viewport = size(px(1260.), px(800.));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for("Rehearsal")?;
    Ok(app)
}

#[test]
fn cross_workspace_comparison_is_read_only_and_revocation_preserves_active_draft()
-> Result<(), String> {
    let mut app = multi()?;
    app.press("Alto")?;
    app.wait_for("id:composer")?;
    app.type_text("id:composer", "Keep this in Studio")?;
    app.press("Split")?;
    app.wait_for("id:pick-comparison")?;
    app.press("id:pick-comparison")?;
    app.wait_for("label:Remote · Rehearsal · Alto")?;
    app.press("label:Remote · Rehearsal · Alto")?;
    app.press_key("ctrl+g")?;
    app.wait_for("Read only · cached on this device")?;
    app.wait_for("No cached messages.")?;
    assert_eq!(
        app.screen().input_text("id:composer")?,
        Some("Keep this in Studio")
    );
    app.press_key("ctrl+d")?;
    app.wait_for_gone("id:pick-comparison", Duration::from_secs(1))?;
    assert_eq!(
        app.screen().input_text("id:composer")?,
        Some("Keep this in Studio")
    );
    Ok(())
}

fn review_waiting(app: &mut Headless) -> Result<(), String> {
    app.press("label:Inbox 1")?;
    app.wait_for("Approvals")?;
    app.press("label:Approvals")?;
    app.press("label:Remote · Rehearsal · Alto · Approval")?;
    app.press_key("ctrl+r")?;
    app.wait_for("id:allow-once")?;
    app.press("id:allow-once")?;
    app.wait_for("id:confirm-decision")
}

#[test]
fn global_review_returns_to_filter_and_closes_on_another_devices_verdict() -> Result<(), String> {
    let mut app = multi()?;
    review_waiting(&mut app)?;
    app.press("Cancel")?;
    app.wait_for_gone("id:confirm-decision", Duration::from_secs(1))?;
    app.press("id:deny-once")?;
    app.wait_for("Confirm denial")?;
    app.press_key("ctrl+t")?;
    app.wait_for("Denied on another device")?;
    app.wait_for("Awaiting execution status")?;
    app.wait_for_gone("id:confirm-decision", Duration::from_secs(1))?;
    app.press("id:back-origin")?;
    app.wait_for("No matching requests")?;
    assert!(app.screen().selected("label:Approvals")?);
    Ok(())
}

#[test]
fn denial_note_and_new_request_never_overwrite_the_draft() -> Result<(), String> {
    let mut app = multi()?;
    review_waiting(&mut app)?;
    app.press("Cancel")?;
    app.type_text("id:composer", "Earlier draft")?;
    app.press("id:deny-once")?;
    let note = "label:Reason or next step (optional)";
    app.wait_for(note)?;
    app.type_text(note, "Not now")?;
    app.press("Cancel")?;
    app.press("id:deny-once")?;
    app.wait_for(note)?;
    assert_eq!(app.screen().input_text(note)?, Some(""));
    app.type_text(note, "Check playback first")?;
    app.press("id:confirm-decision")?;
    app.wait(Duration::from_millis(60))?;
    assert_eq!(
        app.screen().input_text("id:composer")?,
        Some("Earlier draft\nCheck playback first")
    );
    app.press_key("ctrl+e")?;
    app.wait_for("Draft a new request")?;
    app.press("Draft a new request")?;
    let t = app.screen().input_text("id:composer")?.unwrap();
    assert!(t.starts_with("Earlier draft\nCheck playback first\n") && t.ends_with("new approval."));
    Ok(())
}

#[test]
fn expiry_and_uncertain_delivery_remove_the_confirmation_action() -> Result<(), String> {
    for (change, notice) in [
        (
            "ctrl+e",
            "This request is no longer valid. Wait for a new request.",
        ),
        ("ctrl+u", "Check receipt"),
    ] {
        let mut app = multi()?;
        review_waiting(&mut app)?;
        app.press_key(change)?;
        app.wait_for(notice)?;
        app.wait_for_gone("id:confirm-decision", Duration::from_secs(1))?;
        app.wait_for_gone("id:allow-once", Duration::from_secs(1))?;
    }
    Ok(())
}

#[test]
fn search_keeps_query_on_return_and_lock_hides_it() -> Result<(), String> {
    let mut app = multi()?;
    app.press_key("ctrl+k")?;
    app.wait_for("id:global-search")?;
    app.type_text("id:global-search", "Alto")?;
    app.wait_for("label:Remote · Rehearsal · Alto")?;
    app.press("label:Remote · Rehearsal · Alto")?;
    app.press_key("ctrl+r")?;
    app.wait_for("id:back-origin")?;
    app.press("id:back-origin")?;
    app.wait_for("id:global-search")?;
    assert_eq!(app.screen().input_text("id:global-search")?, Some("Alto"));
    app.press_key("ctrl+l")?;
    app.wait_for("Unlock")?;
    app.wait_for_gone("id:global-search", Duration::from_secs(1))?;
    Ok(())
}

#[test]
fn inspect_without_switching_and_start_with_a_narrow_grant() -> Result<(), String> {
    let mut app = multi()?;
    app.press("Manage")?;
    app.wait_for("Multiple identities recorded at this address. Review each fingerprint.")?;
    app.press("label:Studio · Manager details")?;
    app.wait_for("Show paths")?;
    app.wait_for_gone("demo", Duration::from_secs(1))?;
    app.press("Show paths")?;
    app.wait_for("demo")?;
    app.press("id:settings-back")?;
    app.press("label:Remote · Manager details")?;
    app.wait_for("Switch workspace")?;
    app.wait_for_gone("demo", Duration::from_secs(1))?;
    app.wait_for_gone("Show paths", Duration::from_secs(1))?;
    app.press("id:settings-back")?;
    app.press("label:Devices")?;
    app.wait_for("Visible scope")?;
    app.press("Visible scope")?;
    app.wait_for("Rehearsal · Test station")?;
    app.press("Hide visible scope")?;
    app.wait_for("Matched · choose access")?;
    app.press("Matched · choose access")?;
    app.wait_for("Choose a project and a Manager.")?;
    assert!(app.screen().selected("label:Read only")?);
    assert!(app.screen().selected("label:1 day")?);
    app.wait_for_gone("Review grant", Duration::from_secs(1))?;
    app.press("label:Rehearsal · Excluded")?;
    app.wait_for("Review grant")?;
    app.press("Review grant")?;
    app.wait_for("Grant access")?;
    app.press("Edit access")?;
    app.wait_for_gone("Grant access", Duration::from_secs(1))?;
    Ok(())
}

#[test]
fn folder_review_rechecks_the_workspace_when_access_changes() -> Result<(), String> {
    let mut app = multi()?;
    app.press("label:New session · Rehearsal")?;
    app.wait_for("label:Folder")?;
    app.press("label:Folder")?;
    app.type_text("label:Project and first session name", "Test folder")?;
    app.type_text("label:Absolute folder path on target", r"F:\Example\Demo")?;
    app.press("Review folder")?;
    app.wait_for("Authorize and create")?;
    app.press("Edit")?;
    app.wait_for("Review folder")?;
    assert_eq!(
        app.screen()
            .input_text("label:Project and first session name")?,
        Some("Test folder")
    );
    app.press("Review folder")?;
    app.wait_for("Authorize and create")?;
    app.press_key("ctrl+e")?;
    app.wait(Duration::from_millis(50))?;
    app.press("Authorize and create")?;
    app.wait_for("Target or access changed. Review folder again.")?;
    Ok(())
}

#[component]
fn PhoneWorkspace() -> impl IntoElement {
    let mut state = screen_data();
    {
        let v = Arc::make_mut(state.view.as_mut().unwrap());
        let s = v.sessions.values_mut().find(|s| s.title == "Alto").unwrap();
        s.turn = Some("demo".into());
        s.messages.clear();
        s.decide(
            "demo",
            "cargo test playback".into(),
            "Review command".into(),
            v.epoch,
            now(),
        )
        .unwrap();
        state.spaces[0].waiting.push(bus::Waiting {
            id: s.id.clone(),
            title: s.title.clone(),
            project: "Rehearsal".into(),
            node: "Test station".into(),
            state: s.state,
            updated: now(),
            excerpt: "Test only".into(),
        });
    }
    let bus = Bus::preview(state);
    managed(
        app_window()
            .id("main")
            .title("Melody")
            .default_size(size(px(390.), px(844.)))
            .content(move || surface_on(bus, 0)),
    )
}
fn narrow(width: f32, font: f32) -> Result<Headless, String> {
    let mut config = EngineConfig::new(Root::of::<PhoneWorkspace>());
    config.viewport = size(px(width), px(844.));
    config.environment.os = Os::Ios;
    config.environment.idiom = Idiom::Phone;
    config.environment.font_scale = font;
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for("label:Work")?;
    Ok(app)
}
#[test]
fn shared_phone_inbox_approval_returns_to_exact_filter() -> Result<(), String> {
    let mut app = narrow(390., 1.)?;
    app.press("label:Inbox")?;
    app.wait_for("label:Approvals")?;
    app.press("label:Approvals")?;
    app.press("label:Studio · Rehearsal · Alto · Approval")?;
    app.wait_for("id:allow-once")?;
    app.wait_for_gone("label:Navigation", Duration::from_secs(1))?;
    app.press("id:deny-once")?;
    app.wait_for("label:Reason or next step (optional)")?;
    app.type_text(
        "label:Reason or next step (optional)",
        "Keep this in the draft",
    )?;
    app.press("id:confirm-decision")?;
    app.wait(Duration::from_millis(70))?;
    assert_eq!(
        app.screen().input_text("id:composer")?,
        Some("Keep this in the draft")
    );
    app.press("id:back-origin")?;
    app.wait_for("label:Approvals")?;
    assert!(app.screen().selected("label:Approvals")?);
    assert!(app.screen().selected("label:Inbox")?);
    Ok(())
}

#[test]
fn shared_phone_roots_and_back() -> Result<(), String> {
    for (width, font) in [(390., 1.), (320., 1.3)] {
        let mut app = narrow(width, font)?;
        app.press("label:Devices")?;
        app.wait_for("label:Workspaces")?;
        app.press("label:Me")?;
        app.wait_for("label:Dark")?;
        app.press("label:Dark")?;
        app.press("label:Work")?;
        app.wait_for("Alto")?;
        app.press("Alto")?;
        app.wait_for("id:composer")?;
        app.press("id:back-origin")?;
        app.wait_for("label:Work")?;
        assert!(app.screen().selected("label:Work")?);
        app.press("label:Find")?;
        app.wait_for("id:global-search")?;
        app.press("label:Back")?;
        app.wait_for("label:Work")?;
    }
    Ok(())
}

#[test]
fn lost_connection_needs_explicit_queue_and_recovery_keeps_the_draft() -> Result<(), String> {
    let mut app = workspace()?;
    app.press("Alto")?;
    app.wait_for("id:composer")?;
    app.type_text("id:composer", "Hand off")?;
    app.press_key("ctrl+o")?;
    app.wait_for("Queue offline")?;
    let original = app.screen().layout("label:Queue offline")?.unwrap().bounds;
    app.press("Queue offline")?;
    app.wait_for("Confirm queue")?;
    let confirm = app.screen().layout("label:Confirm queue")?.unwrap().bounds;
    assert!(confirm.origin.x.0 + confirm.size.width.0 <= original.origin.x.0);
    app.press_key("ctrl+o")?;
    app.wait_for("Connection changed. Queue request cancelled. Your draft is unsent.")?;
    app.wait_for_gone("Confirm queue", Duration::from_secs(1))?;
    app.press_key("ctrl+enter")?;
    app.press_key("ctrl+j")?;
    app.wait_for("No submissions")?;
    assert_eq!(app.screen().input_text("id:composer")?, Some("Hand off"));
    app.press("Keep draft")?;
    app.press_key("ctrl+o")?;
    app.wait_for("Queue offline")?;
    app.press("Queue offline")?;
    app.press("Confirm queue")?;
    app.press_key("ctrl+j")?;
    app.wait_for("Sent once")?;
    Ok(())
}

#[test]
fn local_stop_must_move_to_confirmation_and_cannot_survive_a_restart() -> Result<(), String> {
    let mut app = workspace()?;
    app.press("Manage")?;
    app.wait_for("Services")?;
    app.press("Services")?;
    app.wait_for("Stop Manager")?;
    let stop = app.screen().layout("label:Stop Manager")?.unwrap().bounds;
    app.press("Stop Manager")?;
    app.wait_for("Stop local Manager")?;
    let confirm = app
        .screen()
        .layout("label:Stop local Manager")?
        .unwrap()
        .bounds;
    let cancel = app.screen().layout("label:Cancel")?.unwrap().bounds;
    assert_eq!(cancel, stop);
    assert!(confirm.origin.y.0 >= stop.origin.y.0 + stop.size.height.0);
    app.press("Cancel")?;
    app.press_key("ctrl+j")?;
    app.wait_for("No submissions")?;
    app.press("Stop Manager")?;
    app.press_key("ctrl+i")?;
    app.wait_for("Start")?;
    app.press_key("ctrl+i")?;
    app.wait_for("Stop Manager")?;
    app.wait_for_gone("Stop local Manager", Duration::from_secs(1))?;
    app.press("Stop Manager")?;
    app.press("Stop local Manager")?;
    app.press_key("ctrl+j")?;
    app.wait_for("Sent once")?;
    Ok(())
}

#[test]
fn revocation_review_requires_a_fresh_grant_epoch() -> Result<(), String> {
    let mut app = multi()?;
    app.press("Manage")?;
    app.wait_for("label:Devices")?;
    app.press("label:Devices")?;
    app.wait_for("Revoke access")?;
    let old = app.screen().layout("label:Revoke access")?.unwrap().bounds;
    app.press("Revoke access")?;
    app.wait_for("Confirm revocation")?;
    let confirm = app
        .screen()
        .layout("label:Confirm revocation")?
        .unwrap()
        .bounds;
    assert!(confirm.origin.y.0 >= old.origin.y.0 + old.size.height.0);
    app.press_key("ctrl+e")?;
    app.wait_for("Revoke access")?;
    app.wait_for_gone("Confirm revocation", Duration::from_secs(1))?;
    Ok(())
}
