use anyhow::Result;
use melody_engine::{
    domain::{Action, id},
    link::Route,
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{Identity, Listener, Op, StreamService},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stalled_liveness_probe_is_renewed_before_consuming_an_approval() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let identity = Identity::create()?;
    let hits = Arc::new(AtomicUsize::new(0));
    let count = hits.clone();
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        StreamService::new(move |f| {
            let n = count.fetch_add(1, Ordering::Relaxed);
            async move {
                assert!(f.op() == Op::Ping);
                if n == 1 {
                    tokio::time::sleep(Duration::from_millis(1100)).await;
                }
                Ok(f.response())
            }
        }),
    )
    .await?;
    let mut sdk = Sdk::create(&tmp.path().join("desktop"), &id())?;
    let setup = Setup {
        root: tmp.path().into(),
        instance: "primary".into(),
        label: "Work".into(),
        synthetic: true,
        projects: vec![("Sample".into(), "alpha".into())],
        lan: None,
        relay: Some(identity.endpoint(broker.address.to_string())),
    };
    let mut station = Station::create(
        Store::create(&tmp.path().join("manager"), &id())?,
        setup,
        &sdk.id(),
    )?;
    let sid = station.ledger.view.sessions.keys().next().unwrap().clone();
    let s = station.ledger.view.sessions.get_mut(&sid).unwrap();
    s.turn = Some("active".into());
    s.decide(
        "active",
        "Check sample".into(),
        "Review".into(),
        1,
        melody_transport::now(),
    )?;
    let a = s.approval.clone().unwrap();
    let shared = Arc::new(Mutex::new(station));
    let manager = shared.lock().unwrap().identity().clone();
    let peer = Listener::bind("127.0.0.1:0".parse()?, &manager, Station::service(&shared)?).await?;
    let mut link = shared.lock().unwrap().route();
    link.ipc = None;
    link.lan = Some(manager.endpoint(peer.address.to_string()));
    sdk.trust_local(link, shared.lock().unwrap().ledger.view.clone())?;
    sdk.execute(Action::Primary { bot: None }).await?;
    let action = Action::Decide {
        session: sid,
        approval: a.id.clone(),
        fingerprint: a.fingerprint(),
        allow: true,
    };
    let receipt = sdk.execute(action.clone()).await?;
    assert_eq!(hits.load(Ordering::Relaxed), 3);
    assert_eq!(sdk.connection()?.route(), Some(Route::Direct));
    assert!(sdk.execute(action).await.is_err());
    let s = shared.lock().unwrap();
    assert_eq!(s.ledger.pending.len(), 1);
    assert!(s.ledger.pending.contains_key(&receipt.command));
    Ok(())
}
