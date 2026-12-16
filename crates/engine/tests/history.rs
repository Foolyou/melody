use anyhow::Result;
use melody_engine::{
    domain::{Action, Author, id},
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{LIMIT, Listener, StreamService, now},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn paged_projection_keeps_history_catches_up_and_purges_removed_sessions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let password = id();
    let app = dir.path().join("mobile");
    let mut mobile = Sdk::create(&app, &password)?;
    let setup = Setup {
        root: dir.path().into(),
        instance: "test".into(),
        label: "Archive".into(),
        synthetic: true,
        projects: vec![("Maple".into(), "maple".into())],
        lan: None,
        relay: None,
    };
    let mut station = Station::create(
        Store::create(&dir.path().join("manager"), &id())?,
        setup,
        &mobile.id(),
    )?;
    let identity = station.identity().clone();
    let sid = station
        .ledger
        .view
        .sessions
        .values()
        .find(|s| s.title == "Maple")
        .unwrap()
        .id
        .clone();
    let old = now() - 100 * 86400;
    let session = station.ledger.view.sessions.get_mut(&sid).unwrap();
    for i in 0..80 {
        session.add(
            Author::Agent,
            format!("row-{i} {}", "s".repeat(56000)),
            "test",
            old + i,
        );
    }
    session.add(Author::Agent, "latest".into(), "test", now());
    let shared = Arc::new(Mutex::new(station));
    let service = Station::service(&shared)?;
    let bytes = Arc::new(AtomicUsize::new(0));
    let meter = bytes.clone();
    let direct = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        StreamService::new(move |frame| {
            let service = service.clone();
            let meter = meter.clone();
            async move {
                let reply = service.dispatch(frame).await?;
                assert!(reply.data.len() < LIMIT);
                meter.fetch_add(reply.data.len(), Ordering::SeqCst);
                Ok(reply)
            }
        }),
    )
    .await?;
    let mut link = shared.lock().unwrap().route();
    link.ipc = None;
    link.lan = Some(identity.endpoint(direct.address.to_string()));
    mobile.set_days(90)?;
    mobile.trust_local(link, shared.lock().unwrap().ledger.view.clone())?;
    mobile.sync(true).await?;
    assert_eq!(mobile.current()?.view.sessions[&sid].messages.len(), 1);
    assert!(mobile.current()?.view.search("row-60").is_empty());
    assert!(mobile.current()?.history_from > 0);
    {
        let earlier = mobile.earlier().await?;
        assert_eq!(earlier.sessions[&sid].messages.len(), 81);
        assert_eq!(mobile.current()?.view.sessions[&sid].messages.len(), 1);
    }
    mobile.set_days(0)?;
    assert!(mobile.current()?.history_from > 0);
    bytes.store(0, Ordering::SeqCst);
    mobile.sync(false).await?;
    let full = bytes.swap(0, Ordering::SeqCst);
    assert!(full > LIMIT);
    assert_eq!(mobile.current()?.view.sessions[&sid].messages.len(), 81);
    assert_eq!(mobile.current()?.history_from, 0);
    assert_eq!(mobile.current()?.view.search("row-60").len(), 1);
    {
        let mut m = shared.lock().unwrap();
        let s = m.ledger.view.sessions.get_mut(&sid).unwrap();
        s.messages.last_mut().unwrap().body.push_str(" update");
        s.add(Author::Agent, "red oak".into(), "test", now());
        m.changed()?;
    }
    let start = Instant::now();
    mobile.sync(false).await?;
    let incremental = bytes.swap(0, Ordering::SeqCst);
    println!(
        "encrypted replies in bytes: full={full}, delta={incremental}, application time {:?}",
        start.elapsed()
    );
    assert!(incremental < 28000);
    assert_eq!(
        mobile.current()?.view.sessions[&sid].messages[80].body,
        "latest update"
    );
    assert_eq!(
        mobile.current()?.view.sessions[&sid].messages[81].body,
        "red oak"
    );
    assert!(!mobile.sync(false).await?);
    if !cfg!(debug_assertions) {
        let mut times = vec![];
        for i in 0..32 {
            {
                let mut m = shared.lock().unwrap();
                let s = m.ledger.view.sessions.get_mut(&sid).unwrap();
                s.messages.last_mut().unwrap().body.push_str(" x");
                m.ledger.view.revision += 1;
            }
            let t = Instant::now();
            assert!(mobile.sync(false).await?);
            if i >= 2 {
                times.push(t.elapsed());
            }
        }
        times.sort();
        println!(
            "4.48 MB history warm updates n=30 p50={:?} p95={:?} max={:?}",
            times[14], times[28], times[29]
        );
    }
    let mut draft = mobile.draft(&sid)?;
    draft.body = "amber rehearsal".into();
    mobile.save_draft(&sid, &draft)?;
    mobile
        .execute(Action::Delete {
            session: sid.clone(),
        })
        .await?;
    mobile.sync(false).await?;
    assert!(mobile.draft(&sid).is_err());
    assert!(mobile.current()?.view.search("row-60").is_empty());
    drop(mobile);
    let opened = Sdk::open(&app, &password)?;
    assert!(opened.current()?.view.removed.contains(&sid));
    assert!(!opened.current()?.view.sessions.contains_key(&sid));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn live_text_is_scoped_and_not_durable_until_the_completed_item() -> Result<()> {
    use melody_engine::domain::State;
    let dir = tempfile::tempdir()?;
    let password = id();
    let path = dir.path().join("client");
    let mut client = Sdk::create(&path, &password)?;
    let mut station = Station::create(
        Store::create(&dir.path().join("manager"), &id())?,
        Setup {
            root: dir.path().into(),
            instance: "test".into(),
            label: "Test".into(),
            projects: vec![("Rehearsal".into(), "demo".into())],
            synthetic: true,
            lan: None,
            relay: None,
        },
        &client.id(),
    )?;
    let session = station
        .ledger
        .view
        .sessions
        .values_mut()
        .find(|s| s.title == "Rehearsal")
        .unwrap();
    let sid = session.id.clone();
    session.state = State::Running;
    session.turn = Some("one".into());
    station.changed()?;
    let version = station.ledger.view.revision;
    let identity = station.identity().clone();
    let mut link = station.route();
    link.ipc = None;
    let actor = Arc::new(Mutex::new(station));
    let direct =
        Listener::bind("127.0.0.1:0".parse()?, &identity, Station::service(&actor)?).await?;
    link.lan = Some(identity.endpoint(direct.address.to_string()));
    client.trust_local(link, actor.lock().unwrap().ledger.view.clone())?;
    client.sync(true).await?;
    actor.lock().unwrap().preview(&sid, "one", "item", "Pre")?;
    assert!(client.sync(false).await?);
    assert!(!client.sync(false).await?);
    assert_eq!(client.current()?.previews()[&sid].body, "Pre");
    client.connection()?.disconnect();
    actor.lock().unwrap().preview(&sid, "one", "item", "view")?;
    assert!(client.sync(false).await?);
    assert_eq!(client.current()?.previews()[&sid].body, "Preview");
    assert_eq!(client.current()?.view.revision, version);
    assert!(client.current()?.view.sessions[&sid].messages.is_empty());
    let space = client.current()?.view.id.clone();
    client.select(&space)?;
    drop(client);
    let mut client = Sdk::open(&path, &password)?;
    assert!(client.current()?.previews().is_empty());
    assert!(client.current()?.view.sessions[&sid].messages.is_empty());
    client.sync(false).await?;
    assert_eq!(client.current()?.previews()[&sid].body, "Preview");
    {
        let mut locked = actor.lock().unwrap();
        let session = locked.ledger.view.sessions.get_mut(&sid).unwrap();
        assert_eq!(session.messages.len(), 0);
        session.append_stream("item", "Complete", now());
        session.state = State::Complete;
        session.turn = None;
        locked.changed()?;
        assert!(locked.preview(&sid, "one", "item", "late").is_err());
    }
    assert!(client.sync(false).await?);
    assert!(client.current()?.previews().is_empty());
    assert!(!client.sync(false).await?);
    drop(client);
    let restored = Sdk::open(&path, &password)?;
    let messages = &restored.current()?.view.sessions[&sid].messages;
    assert_eq!(messages.len(), 1);
    assert_eq!(
        (&messages[0].id[..], &messages[0].body[..]),
        ("item", "Complete")
    );
    Ok(())
}
