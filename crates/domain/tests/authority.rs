use anyhow::Result;
use melody_domain::*;
use std::collections::BTreeSet as Set;

fn workspace() -> (Ledger, String, String, String) {
    let mut v = View::empty("Synthetic workspace");
    v.devices.insert(
        "desktop".into(),
        Grant::owner("desktop".into(), "Desk".into()),
    );
    v.devices.insert(
        "mobile".into(),
        Grant::owner("mobile".into(), "Handset".into()),
    );
    let a = v.project("Alpha", "test/alpha");
    let b = v.project("Beta", "test/beta");
    for (id, tool) in [("one", "lint"), ("two", "build")] {
        v.nodes.insert(
            id.into(),
            Node {
                id: id.into(),
                name: id.into(),
                platform: "Windows".into(),
                available: true,
                last_seen: 100,
                resources: Default::default(),
                agent_issue: None,
                preferred: id == "one",
                capabilities: Set::from(["codex".into(), tool.into()]),
            },
        );
    }
    let s = Session::new(&a, "one", "Synthetic", 100);
    let sid = s.id.clone();
    v.sessions.insert(sid.clone(), s);
    (Ledger::new(v), sid, a, b)
}
fn run(l: &mut Ledger, action: Action) -> Result<String> {
    let cmd = Command::new(&l.view, action, 100);
    Ok(l.apply("desktop", &cmd, 100, true)?.object)
}
#[test]
fn automatic_expiry_requires_owner_opt_in_and_skips_pending_work() -> Result<()> {
    let (mut ledger, key, _, _) = workspace();
    run(
        &mut ledger,
        Action::Archive {
            session: key.clone(),
            archived: true,
        },
    )?;
    assert_eq!(ledger.view.expire_history(100 * 86400), 0);
    let change = Action::Retention {
        days: 30,
        version: 0,
    };
    run(&mut ledger, change.clone())?;
    assert!(run(&mut ledger, change).is_err());
    assert_eq!(ledger.view.expire_history(29 * 86400), 0);
    ledger.view.sessions.get_mut(&key).unwrap().state = State::Unconfirmed;
    assert_eq!(ledger.view.expire_history(31 * 86400), 0);
    ledger.view.sessions.get_mut(&key).unwrap().state = State::Complete;
    assert_eq!(ledger.view.expire_history(31 * 86400), 1);
    assert!(!ledger.view.sessions.contains_key(&key));
    assert!(ledger.view.removed.contains(&key));
    Ok(())
}
#[test]
fn simultaneous_decisions_are_consumed_once_and_retries_keep_receipt() -> Result<()> {
    for first in [false, true] {
        let (mut l, sid, _, _) = workspace();
        let s = l.view.sessions.get_mut(&sid).unwrap();
        s.turn = Some("original".into());
        s.decide(
            "original",
            "Write only one sample".into(),
            "report".into(),
            1,
            100,
        )?;
        let approval = s.approval.clone().unwrap();
        let action = |allow| Action::Decide {
            session: sid.clone(),
            approval: approval.id.clone(),
            fingerprint: approval.fingerprint(),
            allow,
        };
        let cmd = Command::new(&l.view, action(first), 100);
        assert!(l.apply("mobile", &cmd, 101, false).is_err());
        let mut modified = cmd.clone();
        if let Action::Decide { fingerprint, .. } = &mut modified.action {
            *fingerprint = "other".into();
        }
        assert!(l.apply("mobile", &modified, 101, true).is_err());
        let receipt = l.apply("mobile", &cmd, 101, true)?;
        let mut restored: Ledger = serde_json::from_slice(&serde_json::to_vec(&l)?)?;
        assert!(run(&mut restored, action(!first)).is_err());
        assert_eq!(
            restored.apply("mobile", &cmd, 200, true)?.version,
            receipt.version
        );
        assert!(restored.apply("desktop", &cmd, 101, true).is_err());
        assert_eq!(restored.pending.len(), 1);
        assert_eq!(
            restored
                .pending
                .values()
                .filter(|e| matches!(e, Effect::Respond { allow: true, .. }))
                .count(),
            usize::from(first)
        );
    }
    Ok(())
}
#[test]
fn approval_authority_must_still_hold_when_the_worker_consumes_it() -> Result<()> {
    let (mut ledger, session, _, _) = workspace();
    ledger.view.devices.get_mut("mobile").unwrap().until = 107;
    let key = run(
        &mut ledger,
        Action::Send {
            session: session.clone(),
            text: "Please approve report".into(),
            generation: 0,
            turn: None,
        },
    )?;
    ledger
        .view
        .transition(&key, State::Running, "", None, 101)?;
    let s = ledger.view.sessions.get_mut(&session).unwrap();
    s.turn = Some("first".into());
    s.decide("first", "Test report only".into(), "report".into(), 1, 102)?;
    let a = s.approval.clone().unwrap();
    let decision = Action::Decide {
        session,
        approval: a.id.clone(),
        fingerprint: a.fingerprint(),
        allow: true,
    };
    let cmd = Command::new(&ledger.view, decision, 103);
    let receipt = ledger.apply("mobile", &cmd, 104, true)?;
    let mut restored: Ledger = serde_json::from_slice(&serde_json::to_vec(&ledger)?)?;
    let job = restored.view.jobs[&key].clone();
    restored.check_control(&receipt.command, &job, 106)?;
    assert!(restored.check_control(&receipt.command, &job, 107).is_err());
    restored.view.devices.get_mut("mobile").unwrap().until = 300;
    assert!(
        restored
            .check_control(&receipt.command, &job, cmd.expires)
            .is_err()
    );
    let mut stale = job.clone();
    stale.id = id();
    assert!(
        restored
            .check_control(&receipt.command, &stale, 105)
            .is_err()
    );
    restored.view.devices.remove("mobile");
    assert!(restored.check_control(&receipt.command, &job, 105).is_err());
    Ok(())
}

#[test]
fn visibility_and_delegation_are_bounded_by_each_grant() -> Result<()> {
    let (mut l, sid, a, b) = workspace();
    let viewer = Grant {
        device: "viewer".into(),
        name: "limited".into(),
        role: Role::Viewer,
        projects: Set::from([b.clone()]),
        nodes: Set::from(["one".into()]),
        capabilities: Some(Set::from(["codex".into()])),
        until: 130,
    };
    run(&mut l, Action::Grant { grant: viewer })?;
    let v = l.view.for_device("viewer", 101)?;
    assert!(
        !v.projects.contains_key(&a)
            && !v.sessions.contains_key(&sid)
            && !v.nodes.contains_key("two")
    );
    assert!(l.view.for_device("viewer", 130).is_err());
    let send = Command::new(
        &v,
        Action::Send {
            session: sid.clone(),
            text: "test".into(),
            generation: 0,
            turn: None,
        },
        100,
    );
    assert!(l.apply("viewer", &send, 101, true).is_err());
    let mut wrong = send.clone();
    wrong.space = id();
    assert!(l.apply("mobile", &wrong, 101, true).is_err());
    run(
        &mut l,
        Action::Revoke {
            device: "mobile".into(),
        },
    )?;
    assert!(l.apply("mobile", &send, 101, true).is_err());
    assert!(l.apply("desktop", &send, 101, true).is_err());
    Ok(())
}
#[test]
fn capability_grants_limit_discovery_delegation_and_final_execution() -> Result<()> {
    let (mut ledger, sid, project, other) = workspace();
    let bot = ledger.view.bot("Lead", &project)?;
    ledger.view.sessions.get_mut(&sid).unwrap().bot = Some(bot);
    let grant = Grant {
        device: "limited".into(),
        name: "Test".into(),
        role: Role::Operator,
        projects: Set::from([project.clone()]),
        nodes: Set::from(["one".into()]),
        capabilities: Some(Set::from(["codex".into()])),
        until: 160,
    };
    run(
        &mut ledger,
        Action::Grant {
            grant: grant.clone(),
        },
    )?;
    let filtered = ledger.view.for_device("limited", 101)?;
    assert_eq!(
        filtered.nodes["one"].capabilities,
        Set::from(["codex".into()])
    );
    assert!(
        ledger
            .view
            .select_node(&grant, &other, None, &Set::new(), 101)
            .is_err()
    );
    assert!(
        ledger
            .view
            .select_node(&grant, &project, Some("two"), &Set::new(), 101)
            .is_err()
    );
    let mut step = Step {
        project,
        goal: "Test".into(),
        required: Set::from(["lint".into()]),
        bot: None,
        node: Some("one".into()),
        depends_on: vec![],
    };
    let plan = |step| Action::Plan {
        parent: sid.clone(),
        version: "sample".into(),
        steps: vec![step],
    };
    let disallowed = Command::new(&filtered, plan(step.clone()), 101);
    assert!(ledger.apply("limited", &disallowed, 101, true).is_err());
    assert_eq!(ledger.view.sessions.len(), 1);
    step.required.clear();
    let allowed = Command::new(&filtered, plan(step), 101);
    ledger.apply("limited", &allowed, 101, true)?;
    let key = ledger.view.runnable("one", 101)[0].clone();
    assert!(ledger.view.check_job(&ledger.view.jobs[&key], 101).is_ok());
    assert!(ledger.view.check_job(&ledger.view.jobs[&key], 160).is_err());
    ledger.view.devices.get_mut("limited").unwrap().capabilities = Some(Set::new());
    assert!(ledger.view.check_job(&ledger.view.jobs[&key], 102).is_err());
    assert!(ledger.view.runnable("one", 102).is_empty());
    assert!(ledger.view.for_device("limited", 102)?.jobs.is_empty());
    Ok(())
}

#[test]
fn drafts_conflict_and_main_session_switch_is_explicit() -> Result<()> {
    let (mut l, sid, a, b) = workspace();
    let bot = l.view.bot("Alpha", &a)?;
    l.view.associate(&sid)?;
    assert_eq!(l.view.sessions[&sid].bot.as_ref(), Some(&bot));
    let other = l.view.bot("Other", &a)?;
    l.view.associate(&sid)?;
    assert!(l.view.sessions[&sid].bot.is_none());
    run(
        &mut l,
        Action::Associate {
            session: sid.clone(),
            bot: Some(other.clone()),
        },
    )?;
    l.view.associate(&sid)?;
    assert_eq!(l.view.sessions[&sid].bot.as_ref(), Some(&other));
    assert!(l.view.bots[&other].main.is_none());
    run(
        &mut l,
        Action::Main {
            bot: other.clone(),
            session: Some(sid.clone()),
        },
    )?;
    let bbot = l.view.bot("Beta", &b)?;
    assert!(
        run(
            &mut l,
            Action::Associate {
                session: sid.clone(),
                bot: Some(bbot)
            }
        )
        .is_err()
    );
    for device in ["mobile", "desktop"] {
        let cmd = Command::new(
            &l.view,
            Action::Draft {
                session: sid.clone(),
                body: device.into(),
                target: Default::default(),
                base: 0,
            },
            100,
        );
        l.apply(device, &cmd, 101, true)?;
    }
    assert_eq!(l.view.sessions[&sid].drafts.len(), 2);
    let job = run(
        &mut l,
        Action::Send {
            session: sid.clone(),
            text: "first".into(),
            generation: 0,
            turn: None,
        },
    )?;
    l.view.transition(&job, State::Running, "", None, 102)?;
    l.view.sessions.get_mut(&sid).unwrap().turn = Some("t2".into());
    assert!(
        run(
            &mut l,
            Action::Send {
                session: sid.clone(),
                text: "steer".into(),
                generation: 1,
                turn: Some("t1".into())
            }
        )
        .is_err()
    );
    run(
        &mut l,
        Action::Main {
            bot: other,
            session: None,
        },
    )?;
    assert_eq!(l.view.sessions[&sid].state, State::Running);
    l.view.recover_uncertain(110);
    assert_eq!(l.view.sessions[&sid].state, State::Unconfirmed);
    assert!(l.view.runnable("one", 111).is_empty());
    Ok(())
}
#[test]
fn parallel_jobs_recheck_locality_dependencies_and_version() -> Result<()> {
    let (mut l, sid, a, b) = workspace();
    let bot = l.view.bot("Orchestrator", &a)?;
    run(
        &mut l,
        Action::Associate {
            session: sid.clone(),
            bot: Some(bot.clone()),
        },
    )?;
    let step = |project: &str, req: &str, depends: Vec<usize>| Step {
        project: project.into(),
        goal: "Verify sample".into(),
        bot: None,
        node: None,
        required: Set::from([req.into()]),
        depends_on: depends,
    };
    let plan = Action::Plan {
        parent: sid,
        version: "v1".into(),
        steps: vec![
            step(&a, "lint", vec![]),
            step(&b, "build", vec![]),
            step(&b, "build", vec![0, 1]),
        ],
    };
    assert!(run(&mut l, plan.clone()).is_err());
    assert!(l.view.jobs.is_empty());
    run(&mut l, Action::Primary { bot: Some(bot) })?;
    l.view.nodes.get_mut("two").unwrap().available = false;
    run(&mut l, plan)?;
    let first = l.view.runnable("one", 101).pop().unwrap();
    assert!(l.view.runnable("two", 101).is_empty());
    l.view.transition(&first, State::Running, "", None, 101)?;
    l.view
        .transition(&first, State::Complete, "", Some("hash".into()), 102)?;
    l.view.nodes.get_mut("two").unwrap().available = true;
    let ids: Vec<_> = l
        .view
        .jobs
        .values()
        .filter(|j| j.state == State::Blocked)
        .map(|j| j.id.clone())
        .collect();
    assert_eq!(ids.len(), 2);
    for job in ids {
        assert!(
            run(
                &mut l,
                Action::Retry {
                    job: job.clone(),
                    target: "v2".into()
                }
            )
            .is_err()
        );
        run(
            &mut l,
            Action::Retry {
                job,
                target: "v1".into(),
            },
        )?;
    }
    let allowed = l.view.runnable("two", 103);
    assert_eq!(allowed.len(), 1);
    l.view
        .transition(&allowed[0], State::Running, "", None, 103)?;
    l.view
        .transition(&allowed[0], State::Complete, "", None, 104)?;
    assert_eq!(l.view.runnable("two", 105).len(), 1);
    assert!(
        run(
            &mut l,
            Action::Retry {
                job: first,
                target: "v1".into()
            }
        )
        .is_err()
    );
    let needs = Set::from(["lint".into(), "build".into()]);
    assert!(l.view.nodes.values().all(|n| !n.ready(&needs, 105)));
    Ok(())
}

#[test]
fn proposed_steps_cannot_broaden_a_project_or_execute_before_consent() -> Result<()> {
    let (mut ledger, sid, project, _) = workspace();
    let bot = ledger.view.bot("Fixture", &project)?;
    ledger.view.sessions.get_mut(&sid).unwrap().bot = Some(bot.clone());
    let plan = run(
        &mut ledger,
        Action::Propose {
            session: sid.clone(),
            goal: "Combine two results".into(),
        },
    )?;
    let v = &mut ledger.view;
    v.transition(&plan, State::Running, "", None, 100)?;
    v.sessions.get_mut(&sid).unwrap().turn = Some(plan.clone());
    let part = |goal: &str, depends_on| Part {
        goal: goal.into(),
        depends_on,
    };
    assert!(
        v.publish_plan(&plan, vec![part("cycle", vec![0])], 100)
            .is_err()
    );
    v.publish_plan(
        &plan,
        vec![
            part("one", vec![]),
            part("two", vec![]),
            part("both", vec![0, 1]),
        ],
        100,
    )?;
    assert_eq!(v.jobs.len(), 1);
    let request = v.sessions[&sid].approval.clone().unwrap();
    let action = Action::Decide {
        session: sid.clone(),
        approval: request.id.clone(),
        fingerprint: request.fingerprint(),
        allow: true,
    };
    let mut rejected = ledger.clone();
    run(
        &mut rejected,
        Action::Decide {
            session: sid.clone(),
            approval: request.id.clone(),
            fingerprint: request.fingerprint(),
            allow: false,
        },
    )?;
    assert_eq!(rejected.view.jobs.len(), 1);
    assert_eq!(rejected.view.sessions[&sid].state, State::Stopped);
    let mut changed = ledger.clone();
    run(
        &mut changed,
        Action::Remember {
            bot: bot.clone(),
            version: 1,
            decision: "New constraints".into(),
        },
    )?;
    assert!(run(&mut changed, action.clone()).is_err());
    assert_eq!(changed.view.jobs.len(), 1);
    run(&mut ledger, action.clone())?;
    assert!(run(&mut ledger, action).is_err());
    let v = &mut ledger.view;
    let ready = v.runnable("one", 101);
    assert_eq!(ready.len(), 2);
    for key in &ready {
        let job = v.jobs[key].clone();
        let session = &v.sessions[&job.session];
        assert_eq!(session.bot.as_ref(), Some(&bot));
        assert_eq!(session.project, project);
        assert_eq!(session.node, "one");
        v.transition(key, State::Running, "", None, 101)?;
        v.sessions.get_mut(&job.session).unwrap().add(
            Author::Agent,
            format!("fact-{}", job.prompt),
            "codex",
            102,
        );
        v.transition(key, State::Complete, "", None, 102)?;
        v.sessions.get_mut(&job.session).unwrap().add(
            Author::Agent,
            "Later message".into(),
            "codex",
            102,
        );
    }
    let keys = v.runnable("one", 102);
    assert_eq!(keys.len(), 1);
    let prompt = v.prompt_for(&v.jobs[&keys[0]], 102)?;
    assert!(
        prompt.contains("fact-one")
            && prompt.contains("fact-two")
            && !prompt.contains("Later message")
    );
    Ok(())
}

fn queue_direct(ledger: &mut Ledger, id: &str) -> Result<String> {
    let s = &ledger.view.sessions[id];
    let submit = Action::Send {
        session: id.into(),
        text: "Synthetic request".into(),
        generation: s.generation,
        turn: None,
    };
    run(ledger, submit)
}
fn update_resources(ledger: &Ledger, id: &str, disable: &[&str], preferred: bool) -> Action {
    let mut resources = ledger.view.nodes[id].resources.clone();
    resources.disabled = disable.iter().map(|x| x.to_string()).collect();
    resources.declared.insert("simulator".into());
    Action::ConfigureNode {
        node: id.into(),
        resources,
        preferred,
    }
}

#[test]
fn only_a_live_owner_can_edit_preferences_and_declarations_do_not_grant_tools() -> Result<()> {
    let (mut ledger, sid, project, _) = workspace();
    let guest = Grant {
        device: "guest".into(),
        name: "Guest".into(),
        role: Role::Operator,
        projects: Set::from([project.clone()]),
        nodes: Set::from(["one".into(), "two".into()]),
        capabilities: Some(Set::from(["codex".into(), "lint".into()])),
        until: 180,
    };
    run(
        &mut ledger,
        Action::Grant {
            grant: guest.clone(),
        },
    )?;
    let edit = update_resources(&ledger, "two", &[], true);
    assert!(edit.sensitive() && !edit.may_queue());
    let cmd = Command::new(&ledger.view, edit.clone(), 100);
    assert!(ledger.apply("guest", &cmd, 101, true).is_err());
    assert!(ledger.apply("desktop", &cmd, 101, false).is_err());
    let stale = update_resources(&ledger, "one", &[], true);
    run(&mut ledger, edit.clone())?;
    assert!(run(&mut ledger, edit).is_err());
    assert!(run(&mut ledger, stale).is_err());
    let codex = Set::from(["codex".into()]);
    assert_eq!(
        ledger
            .view
            .select_node(&guest, &project, None, &codex, 101)?,
        "two"
    );
    assert_eq!(
        ledger
            .view
            .select_node(&guest, &project, Some("one"), &codex, 101)?,
        "one"
    );
    let job = queue_direct(&mut ledger, &sid)?;
    let edit = update_resources(&ledger, "one", &["lint", "codex"], false);
    run(&mut ledger, edit)?;
    let j = &ledger.view.jobs[&job];
    assert_eq!(j.node, "one");
    assert_eq!(j.state, State::Blocked);
    assert!(j.reason.contains("disabled"));
    assert!(ledger.view.runnable("two", 101).is_empty());
    let filtered = ledger.view.for_device("guest", 101)?;
    assert!(filtered.nodes["one"].capabilities.is_empty());
    assert_eq!(filtered.nodes["two"].resources, Resources::default());
    assert!(ledger.view.grantable(&Set::from(["one".into()])).is_empty());
    assert!(
        ledger.view.nodes["two"]
            .unavailable(&Set::from(["simulator".into()]), 101)
            .unwrap()
            .contains("not verified")
    );
    assert!(!ledger.view.nodes["two"].ready(&Set::from(["build".into(), "lint".into()]), 101));
    for label in [
        "",
        "codex",
        "windows",
        "verify:readme",
        "../other",
        "A",
        "1",
        "a b",
    ] {
        assert!(!Resources::valid_label(label));
    }
    Ok(())
}

#[test]
fn worker_preflight_blocks_unstarted_work_and_protects_in_progress_runs() -> Result<()> {
    for (issue, available, at, reason) in [
        (Some(AgentIssue::SignIn), true, 102, "Sign in"),
        (Some(AgentIssue::Missing), true, 102, "could not start"),
        (Some(AgentIssue::Unknown), true, 102, "status unknown"),
        (None, true, 161, "Stale"),
        (None, false, 102, "offline"),
    ] {
        let (mut ledger, sid, _, _) = workspace();
        let job = queue_direct(&mut ledger, &sid)?;
        let node = ledger.view.nodes.get_mut("one").unwrap();
        node.available = available;
        node.agent_issue = issue;
        assert!(ledger.view.runnable("one", at).is_empty());
        assert!(ledger.view.expire_workers(at));
        let j = &ledger.view.jobs[&job];
        assert_eq!(j.state, State::Blocked);
        assert!(j.reason.contains(reason));
        assert_eq!(ledger.view.nodes["two"].agent_issue, None);
        assert!(ledger.view.nodes["two"].available);
    }
    let (mut l, sid, _, _) = workspace();
    let job = queue_direct(&mut l, &sid)?;
    l.view.transition(&job, State::Running, "", None, 101)?;
    let edit = update_resources(&l, "one", &["codex"], false);
    assert!(run(&mut l, edit).is_err());
    assert_eq!(l.view.jobs[&job].state, State::Running);
    assert!(l.view.nodes["one"].configured("codex"));
    Ok(())
}

#[test]
fn bot_policy_applies_to_direct_work_planning_and_delegation_without_leaking_history() -> Result<()>
{
    let (mut l, sid, project, other) = workspace();
    let lead = l.view.bot("Lead", &project)?;
    let reviewer = l.view.bot("Review", &other)?;
    run(
        &mut l,
        Action::Primary {
            bot: Some(lead.clone()),
        },
    )?;
    l.view.sessions.get_mut(&sid).unwrap().bot = Some(lead);
    let guest = Grant {
        device: "viewer".into(),
        name: "Restricted".into(),
        role: Role::Operator,
        projects: [project.clone(), other.clone()].into(),
        nodes: ["one".into(), "two".into()].into(),
        capabilities: Some(["codex".into()].into()),
        until: 180,
    };
    run(
        &mut l,
        Action::Grant {
            grant: guest.clone(),
        },
    )?;
    let configure = Action::SetExecution {
        bot: reviewer.clone(),
        version: 1,
        execution: Execution {
            node: Some("two".into()),
            required: ["build".into()].into(),
        },
    };
    let cmd = Command::new(&l.view, configure.clone(), 100);
    assert!(l.apply(&guest.device, &cmd, 101, true).is_err());
    run(&mut l, configure.clone())?;
    assert!(run(&mut l, configure).is_err());
    let create = |node: &str| Action::Create {
        project: other.clone(),
        node: node.into(),
        bot: Some(reviewer.clone()),
        title: "Review".into(),
    };
    assert!(run(&mut l, create("one")).is_err());
    let own = run(&mut l, create("two"))?;
    let hidden = l.view.for_device("viewer", 100)?;
    assert!(!hidden.sessions.contains_key(&own));
    assert!(!hidden.bots.contains_key(&reviewer));
    let plan = |node| Action::Plan {
        parent: sid.clone(),
        version: "request".into(),
        steps: vec![Step {
            project: other.clone(),
            bot: Some(reviewer.clone()),
            node,
            required: Set::new(),
            goal: "Review".into(),
            depends_on: vec![],
        }],
    };
    let forbidden = Command::new(&l.view, plan(None), 100);
    assert!(l.apply(&guest.device, &forbidden, 100, true).is_err());
    assert!(run(&mut l, plan(Some("one".into()))).is_err());
    run(&mut l, plan(None))?;
    let job = queue_direct(&mut l, &own)?;
    let expected = Set::from(["codex".into(), "build".into()]);
    assert_eq!(l.view.runnable("two", 101).len(), 2);
    assert!(
        l.view
            .jobs
            .values()
            .all(|j| j.required == expected && j.node == "two")
    );
    assert!(
        run(
            &mut l,
            Action::Associate {
                session: own.clone(),
                bot: None
            }
        )
        .is_err()
    );
    let reset = Action::SetExecution {
        bot: reviewer.clone(),
        version: 2,
        execution: Execution::default(),
    };
    assert!(run(&mut l, reset.clone()).is_err());
    for key in l.view.runnable("two", 101) {
        l.view.transition(&key, State::Running, "", None, 101)?;
        l.view.transition(&key, State::Complete, "", None, 102)?;
    }
    run(&mut l, reset)?;
    let planner = run(
        &mut l,
        Action::Propose {
            session: own.clone(),
            goal: "Plan".into(),
        },
    )?;
    assert_ne!(job, planner);
    assert_eq!(l.view.jobs[&planner].required, Set::from(["codex".into()]));
    assert!(
        !l.view
            .for_device("viewer", 103)?
            .sessions
            .contains_key(&own)
    );
    let denied = Command::new(
        &l.view,
        Action::Read {
            session: own,
            seq: 1,
        },
        103,
    );
    assert!(l.apply("viewer", &denied, 103, true).is_err());
    Ok(())
}

#[test]
fn lead_review_is_recipient_specific_bound_to_the_author_and_rechecked() -> Result<()> {
    let (mut l, parent, alpha, beta) = workspace();
    let lead = l.view.bot("Coordinator", &alpha)?;
    let left = l.view.bot("Review", &alpha)?;
    let right = l.view.bot("Build", &beta)?;
    l.view.primary_bot = Some(lead.clone());
    l.view.sessions.get_mut(&parent).unwrap().bot = Some(lead);
    let viewer = Grant {
        device: "guest".into(),
        name: "Reviewer".into(),
        role: Role::Operator,
        projects: [alpha.clone(), beta.clone()].into(),
        nodes: ["one".into()].into(),
        capabilities: Some(["codex".into()].into()),
        until: 200,
    };
    run(&mut l, Action::Grant { grant: viewer })?;
    let update = update_resources(&l, "one", &[], true);
    run(&mut l, update)?;
    let request = Delegation {
        parent: parent.clone(),
        common: "Check the next release".into(),
        recipients: vec![
            Recipient {
                project: alpha.clone(),
                bot: Some(left),
                node: None,
                note: "ALTO".into(),
            },
            Recipient {
                project: beta.clone(),
                bot: Some(right.clone()),
                node: Some("one".into()),
                note: "BASS".into(),
            },
        ],
    };
    let client = l.view.for_device("guest", 100)?;
    let preview = request.preview(&client, "guest", 100)?;
    let action = |r, token| Action::Delegate {
        request: r,
        reviewed: token,
    };
    let submit = |l: &mut Ledger, req, token| {
        let cmd = Command::new(&l.view, action(req, token), 101);
        l.apply("guest", &cmd, 101, true)
    };
    assert!(!action(request.clone(), preview.digest.clone()).may_queue());
    assert!(run(&mut l, action(request.clone(), preview.digest.clone())).is_err());
    let mut mismatch = request.clone();
    mismatch.recipients[0].note = "Changed".into();
    assert!(submit(&mut l, mismatch, preview.digest.clone()).is_err());
    let mut mismatch = request.clone();
    mismatch.recipients[0].node = Some("two".into());
    assert!(mismatch.preview(&l.view, "guest", 101).is_err());
    let mut mismatch = request.clone();
    mismatch.recipients[0].bot = Some(right.clone());
    assert!(mismatch.preview(&l.view, "guest", 101).is_err());
    let mut later = client.clone();
    later.id = id();
    assert_ne!(
        request.preview(&later, "guest", 101)?.digest,
        preview.digest
    );
    run(
        &mut l,
        Action::ConfigureBot {
            bot: right,
            version: 1,
            name: "Test".into(),
            background: "BETA CONTEXT".into(),
        },
    )?;
    assert!(submit(&mut l, request.clone(), preview.digest).is_err());
    assert!(l.view.jobs.is_empty());
    let preview = request.preview(&l.view.for_device("guest", 102)?, "guest", 102)?;
    let group = submit(&mut l, request, preview.digest)?.object;
    assert_eq!(l.view.runnable("one", 102).len(), 2);
    for job in l.view.jobs.values() {
        assert_eq!(job.group, group);
        assert_eq!(job.actor, "guest");
        assert_eq!(job.parent.as_ref(), Some(&parent));
        let s = &l.view.sessions[&job.session];
        let expected = if s.project == alpha { "ALTO" } else { "BASS" };
        assert_eq!(s.messages.len(), 1);
        assert_eq!(
            l.view.prompt_for(job, 102)?,
            format!("Check the next release\n\n{expected}")
        );
    }
    let guest = l.view.devices.get_mut("guest").unwrap();
    guest.projects.remove(&beta);
    assert!(
        l.view
            .for_device("guest", 103)?
            .jobs
            .values()
            .all(|job| job.prompt.ends_with("ALTO"))
    );
    assert_eq!(l.view.runnable("one", 103).len(), 1);
    Ok(())
}
