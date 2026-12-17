use anyhow::Result;
use melody_engine::{
    domain::{Action, Role, id},
    link::relay_service,
    sdk::{Delivery, Edit, Sdk},
    station::{Setup, Station},
    store::Store,
    transport::{Frame, Identity, Listener, Mailbox, Op, now},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[test]
fn locked_or_offline_devices_drop_only_expired_content() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let password = id();
    let dir = root.join("reader");
    let mut sdk = Sdk::create(&dir, &password)?;
    let actor = sdk.id();
    for name in ["persist", "expire"] {
        let setup = Setup {
            root: root.to_owned(),
            instance: name.into(),
            label: name.into(),
            synthetic: true,
            projects: vec![(name.into(), "sample".into())],
            relay: None,
            lan: None,
        };
        let owner = Station::create(Store::create(&root.join(name), &id())?, setup, &actor)?;
        sdk.trust_local(owner.route(), owner.ledger.view.clone())?;
    }
    let expired = sdk.book.selected.clone();
    let session = sdk.current()?.view.sessions.values().next().unwrap();
    let sid = session.id.clone();
    let mut draft = Edit::empty(session);
    draft.body = "Marshland".into();
    sdk.save_draft(&sid, &draft)?;
    sdk.book
        .spaces
        .get_mut(&expired)
        .unwrap()
        .view
        .devices
        .get_mut(&actor)
        .unwrap()
        .until = now();
    sdk.set_days(30)?;
    assert!(sdk.current().is_err());
    assert!(sdk.draft(&sid).is_err());
    assert!(sdk.select(&expired).is_err());
    assert!(sdk.connection().is_err());
    drop(sdk);
    for _ in 0..2 {
        let reopened = Sdk::open(&dir, &password)?;
        assert_eq!(reopened.book.spaces.len(), 1);
        assert_eq!(reopened.current()?.view.name, "persist");
        assert!(!reopened.book.spaces.contains_key(&expired));
        drop(reopened);
        let db = Store::open(&dir, &password)?;
        assert!(db.get::<Edit>(&format!("draft/{expired}/{sid}"))?.is_none());
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_posts_are_opaque_rechecked_and_recover_original_receipts() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let manager_pass = id();
    let phone_pass = id();
    let mut owner = Sdk::create(&dir.join("desktop"), &id())?;
    let mut phone = Sdk::create(&dir.join("mobile"), &phone_pass)?;
    let server = Identity::create()?;
    let mailbox = Mailbox::open(dir.join("server.db"))?;
    let broker = Listener::bind("127.0.0.1:0".parse()?, &server, mailbox.service()).await?;
    let target = server.endpoint(broker.address.to_string());
    let setup = Setup {
        root: dir.into(),
        instance: "private".into(),
        label: "Work".into(),
        synthetic: true,
        projects: vec![("Forest".into(), "alpha".into())],
        lan: None,
        relay: Some(target.clone()),
    };
    let station = Station::create(
        Store::create(&dir.join("manager"), &manager_pass)?,
        setup,
        &owner.id(),
    )?;
    let shared = Arc::new(Mutex::new(station));
    let identity = shared.lock().unwrap().identity().clone();
    let local = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        Station::service(&shared)?,
    )
    .await?;
    shared.lock().unwrap().set_lan(local.address.to_string())?;
    let mut link = shared.lock().unwrap().route();
    link.ipc = None;
    owner.trust_local(link.clone(), shared.lock().unwrap().ledger.view.clone())?;
    let offer = owner.invite().await?;
    assert!(!phone.begin_join(&offer.code, "Phone").await?);
    owner.sync(false).await?;
    owner.authorize(&phone.id(), Role::Operator, true).await?;
    assert!(phone.poll_join().await?);
    let sid = phone
        .current()?
        .view
        .sessions
        .values()
        .find(|s| s.title == "Forest")
        .unwrap()
        .id
        .clone();
    assert!(
        phone
            .enqueue(Action::Archive {
                session: sid.clone(),
                archived: true
            })
            .is_err()
    );
    drop(local);
    drop(shared);
    let note = "Dry cedar sentinel green 420191";
    let action = Action::Send {
        session: sid.clone(),
        text: note.into(),
        generation: 0,
        turn: None,
    };
    let first = phone.enqueue(action.clone())?;
    assert_eq!(phone.current()?.outbox[0].status, Delivery::Local);
    let second = phone.enqueue(action.clone())?;
    assert_eq!(phone.check_receipts().await?, 0);
    assert_eq!(phone.current()?.outbox.len(), 2);
    assert!(
        phone
            .current()?
            .outbox
            .iter()
            .all(|q| q.status == Delivery::Local)
    );
    assert_eq!(phone.stage_pending().await?, 2);
    assert_eq!(phone.stage_pending().await?, 0);
    drop(phone);
    let mut phone = Sdk::open(&dir.join("mobile"), &phone_pass)?;
    assert!(
        phone
            .current()?
            .outbox
            .iter()
            .all(|q| q.status == Delivery::Staged)
    );
    let fetch = Frame::new(Op::Receive, &link.mailbox);
    let message = mailbox.exchange(fetch.clone()).await?;
    assert_eq!(message.status, 200);
    assert!(
        !message
            .data
            .windows(note.len())
            .any(|w| w == note.as_bytes())
    );
    let mut wrong = message.data.clone();
    *wrong.last_mut().unwrap() ^= 2;
    let mut corrupt = Frame::new(Op::Direct, "");
    corrupt.data = wrong;
    let resume = Station::resume(Store::open(&dir.join("manager"), &manager_pass)?)?;
    let shared = Arc::new(Mutex::new(resume));
    let rpc = Station::service(&shared)?;
    assert!(rpc.dispatch(corrupt).await.is_err());
    let route = link.mailbox.clone();
    let handler = rpc.clone();
    let forward = tokio::spawn(async move { relay_service(&target, &route, handler).await });
    let drained = || async {
        tokio::time::timeout(Duration::from_secs(6), async {
            loop {
                if mailbox.exchange(fetch.clone()).await?.status == 204 {
                    return Ok::<_, anyhow::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await?
    };
    drained().await?;
    mailbox
        .exchange(Frame::post(&link.mailbox, message.data, now() + 60))
        .await?;
    drained().await?;
    phone.connection()?.force_relay = true;
    owner.connection()?.force_relay = true;
    phone.sync(false).await?;
    assert_eq!(phone.reconcile().await?, 1);
    assert_eq!(phone.reconcile().await?, 0);
    assert_eq!(phone.current()?.outbox.len(), 1);
    assert_eq!(phone.current()?.outbox[0].cmd.id, second);
    assert_eq!(phone.current()?.outbox[0].status, Delivery::Rejected);
    phone.dismiss_rejections()?;
    assert!(phone.current()?.outbox.is_empty());
    assert_eq!(phone.current()?.view.sessions[&sid].messages.len(), 1);
    assert!(
        shared
            .lock()
            .unwrap()
            .ledger
            .receipt(&phone.id(), &first, now())?
            .is_some()
    );
    forward.abort();
    let _ = forward.await;
    let dead = phone.enqueue(Action::Create {
        project: phone.current()?.view.sessions[&sid].project.clone(),
        node: phone.current()?.view.sessions[&sid].node.clone(),
        title: "No duplicate".into(),
        bot: None,
    })?;
    assert_eq!(phone.stage_pending().await?, 1);
    {
        let mut m = shared.lock().unwrap();
        let revoke = melody_engine::domain::Command::new(
            &m.ledger.view,
            Action::Revoke { device: phone.id() },
            now(),
        );
        m.handle(&owner.id(), melody_engine::link::Request::Execute(revoke))?;
    }
    let target = link.server.clone().unwrap();
    let route = link.mailbox.clone();
    let forward = tokio::spawn(async move { relay_service(&target, &route, rpc).await });
    drained().await?;
    assert!(phone.sync(false).await.is_err());
    assert!(phone.current().is_err());
    assert!(
        shared
            .lock()
            .unwrap()
            .ledger
            .receipt(&phone.id(), &dead, now())
            .is_err()
    );
    assert!(
        !shared
            .lock()
            .unwrap()
            .ledger
            .view
            .sessions
            .values()
            .any(|s| s.title == "No duplicate")
    );
    forward.abort();
    Ok(())
}

#[test]
fn independent_process_caches_preserve_all_pending_commands_and_cannot_restore_expired_access()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let password = id();
    let dir = temp.path().join("client");
    let mut ui = Sdk::create(&dir, &password)?;
    let actor = ui.id();
    let manager = Station::create(
        Store::create(&temp.path().join("manager"), &id())?,
        Setup {
            root: temp.path().into(),
            instance: "station".into(),
            label: "Example".into(),
            synthetic: true,
            projects: vec![("Sample".into(), "sample".into())],
            relay: None,
            lan: None,
        },
        &actor,
    )?;
    ui.trust_local(manager.route(), manager.ledger.view.clone())?;
    let space = ui.book.selected.clone();
    let sid = ui.current()?.view.sessions.keys().next().unwrap().clone();
    let action = |body: &str| Action::Send {
        session: sid.clone(),
        text: body.into(),
        generation: 0,
        turn: None,
    };
    let mut cli = Sdk::open(&dir, &password)?;
    let first = ui.enqueue(action("First document"))?;
    let second = cli.enqueue(action("Second document"))?;
    ui.select(&space)?;
    let mut audit = Sdk::open(&dir, &password)?;
    let queued: Vec<_> = audit
        .current()?
        .outbox
        .iter()
        .map(|item| item.cmd.id.clone())
        .collect();
    assert_eq!(queued, [first, second]);
    let gate = std::sync::Barrier::new(2);
    std::thread::scope(|pool| -> Result<()> {
        let left = pool.spawn(|| {
            gate.wait();
            ui.enqueue(action("One"))
        });
        let right = pool.spawn(|| {
            gate.wait();
            cli.enqueue(action("Two"))
        });
        let a = left.join().unwrap()?;
        let b = right.join().unwrap()?;
        let all = Sdk::open(&dir, &password)?;
        let pending = &all.current()?.outbox;
        assert_eq!(pending.len(), 4);
        assert!(pending.iter().any(|q| q.cmd.id == a));
        assert!(pending.iter().any(|q| q.cmd.id == b));
        Ok(())
    })?;
    let old = Edit::empty(&cli.current()?.view.sessions[&sid]);
    audit
        .book
        .spaces
        .get_mut(&space)
        .unwrap()
        .view
        .devices
        .get_mut(&actor)
        .unwrap()
        .until = now();
    audit.set_days(30)?;
    assert!(audit.purge_expired()?);
    assert!(cli.enqueue(action("No longer authorized")).is_err());
    assert!(cli.save_draft(&sid, &old).is_err());
    assert!(cli.draft(&sid).is_err());
    assert!(ui.select(&space).is_err());
    assert!(ui.set_days(7).is_err());
    assert!(Sdk::open(&dir, &password)?.book.spaces.is_empty());
    Ok(())
}
