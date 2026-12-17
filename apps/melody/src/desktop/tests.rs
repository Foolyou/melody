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
        trusted: true,
        verified: true,
        waiting: vec![],
        requests: 0,
        projects: BTreeMap::from([(project, "Rehearsal".into())]),
        titles: v
            .sessions
            .values()
            .map(|s| (s.id.clone(), s.title.clone()))
            .collect(),
    }];
    first.view = Some(Arc::new(v));
    first.online = true;
    first
}

#[component]
fn TestWorkspace() -> impl IntoElement {
    let bus = Bus::preview(screen_data());
    managed(
        app_window()
            .id("main")
            .title("Melody")
            .default_size(size(px(1260.), px(800.)))
            .content(move || surface_on(bus, 0)),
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
    app.compose(input, "")?;
    app.wait_for("Send")?;
    assert_eq!(app.screen().input_text(input)?, Some("one\u{2006}two "));
    app.compose(input, "ni")?;
    app.wait_for("Finish typing")?;
    app.type_text(input, "你")?;
    app.wait_for("Send")?;
    assert_eq!(app.screen().input_text(input)?, Some("one\u{2006}two 你"));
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
    app.wait_for("Configure resources")?;
    app.scroll("Connection", px(320.))?;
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
