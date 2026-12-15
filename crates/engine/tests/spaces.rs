use anyhow::Result;
use melody_engine::{
    domain::{State, id},
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{Identity, Listener, Mailbox},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_views_and_trust_failures_stay_with_their_space() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut sdk = Sdk::create(&root.path().join("client"), &id())?;
    let server = Identity::create()?;
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &server,
        Mailbox::open(":memory:")?.service(),
    )
    .await?;
    let endpoint = server.endpoint(broker.address.to_string());
    let mut spaces = vec![];
    let mut listeners = vec![];
    let mut managers = vec![];
    for name in ["First", "Second", "Third"] {
        let setup = Setup {
            root: root.path().into(),
            instance: name.into(),
            label: "Workspace".into(),
            projects: vec![("Project".into(), "sample".into())],
            relay: Some(endpoint.clone()),
            lan: None,
            synthetic: true,
        };
        let station = Station::create(
            Store::create(&root.path().join(name), &id())?,
            setup,
            &sdk.id(),
        )?;
        let identity = station.identity().clone();
        let actor = Arc::new(Mutex::new(station));
        let listener =
            Listener::bind("127.0.0.1:0".parse()?, &identity, Station::service(&actor)?).await?;
        let mut link = actor.lock().unwrap().route();
        link.ipc = None;
        let peer = if name == "Second" {
            Identity::create()?
        } else {
            identity
        };
        link.lan = Some(peer.endpoint(listener.address.to_string()));
        spaces.push(link.space.clone());
        sdk.trust_local(link, actor.lock().unwrap().ledger.view.clone())?;
        listeners.push(listener);
        managers.push(actor);
    }
    sdk.sync(false).await?;
    let before = sdk.current()?.view.revision;
    {
        let mut m = managers[0].lock().unwrap();
        let session = m
            .ledger
            .view
            .sessions
            .values_mut()
            .find(|s| s.title == "Project")
            .unwrap();
        session.state = State::Input;
        m.changed()?;
    }
    tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            sdk.follow_others().await?;
            if sdk.verified(&spaces[0]) && sdk.blocked(&spaces[1]) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        anyhow::Ok(())
    })
    .await??;
    assert_eq!(sdk.book.selected, spaces[2]);
    assert_eq!(sdk.current()?.view.revision, before);
    assert!(sdk.current()?.view.ordered(true).is_empty());
    assert!(!sdk.blocked(&spaces[2]));
    assert!(!sdk.verified(&spaces[1]));
    assert_eq!(sdk.book.spaces[&spaces[0]].view.ordered(true).len(), 1);
    sdk.select(&spaces[1])?;
    assert!(sdk.sync(false).await.is_err());
    sdk.select(&spaces[0])?;
    sdk.sync(false).await?;
    assert_eq!(sdk.current()?.view.ordered(true)[0].state, State::Input);
    assert!(sdk.current()?.view.revision > before);
    Ok(())
}
