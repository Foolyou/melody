use anyhow::Result;
use melody_engine::{
    domain::{checksum, id},
    link::{Reply, Request, Route, relay_service},
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{Identity, Listener, Mailbox, Mode, Op, StreamService, now},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refresh_reconnects_without_changing_the_trust_root() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let server = Identity::create()?;
    let pause = Arc::new(AtomicUsize::new(0));
    let posts = Arc::new(AtomicUsize::new(0));
    let stall = pause.clone();
    let counter = posts.clone();
    let mailbox = Mailbox::open(":memory:")?.service();
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &server,
        StreamService::new(move |frame| {
            let inner = mailbox.clone();
            let ms = if frame.op() == Op::Post && frame.wait_ms > 0 {
                counter.fetch_add(1, Ordering::SeqCst);
                stall.swap(0, Ordering::SeqCst)
            } else {
                0
            };
            async move {
                let reply = inner.dispatch(frame).await?;
                if ms > 0 {
                    tokio::time::sleep(Duration::from_millis(ms as u64)).await;
                }
                Ok(reply)
            }
        }),
    )
    .await?;
    let target = server.endpoint(broker.address.to_string());
    let mut client = Sdk::create(&dir.path().join("client"), &id())?;
    let setup = Setup {
        root: dir.path().into(),
        instance: "test".into(),
        label: "Test".into(),
        projects: vec![("Example".into(), "example".into())],
        relay: Some(target.clone()),
        lan: None,
        synthetic: true,
    };
    let station = Station::create(
        Store::create(&dir.path().join("station"), &id())?,
        setup,
        &client.id(),
    )?;
    let master = Arc::new(Mutex::new(station));
    let identity = master.lock().unwrap().identity().clone();
    let service = Station::service(&master)?;
    let handler = service.clone();
    let behavior = Arc::new(AtomicUsize::new(0));
    let flag = behavior.clone();
    let direct = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        StreamService::new(move |f| {
            let rpc = handler.clone();
            let simulate = flag.swap(0, Ordering::SeqCst);
            async move {
                let mut reply = rpc.dispatch(f).await?;
                if simulate == 1 {
                    tokio::time::sleep(Duration::from_millis(1800)).await;
                }
                if simulate == 2 {
                    reply.data[0] ^= 1;
                }
                Ok(reply)
            }
        }),
    )
    .await?;
    let mut link = master.lock().unwrap().route();
    link.ipc = Some(id());
    link.lan = Some(identity.endpoint(direct.address.to_string()));
    let tunnel = service.clone();
    let key = link.mailbox.clone();
    let task = tokio::spawn(async move { relay_service(&target, &key, tunnel).await });
    client.trust_local(link.clone(), master.lock().unwrap().ledger.view.clone())?;
    client.sync(true).await?;
    assert_eq!(client.connection()?.route(), Some(Route::Direct));
    behavior.store(1, Ordering::SeqCst);
    let started = Instant::now();
    client.sync(false).await?;
    println!("stalled direct read recovery {:?}", started.elapsed());
    assert_eq!(client.connection()?.route(), Some(Route::Direct));
    behavior.store(2, Ordering::SeqCst);
    assert!(client.sync(true).await.is_err());
    assert!(client.connection()?.blocked());
    assert!(client.sync(true).await.is_err());
    let peer = client.connection()?;
    peer.disconnect();
    peer.link.ipc = None;
    let wrong = Identity::create()?.endpoint(direct.address.to_string());
    for mode in [Mode::Wss, Mode::Auto] {
        let peer = client.connection()?;
        peer.link.lan = Some(wrong.clone());
        peer.mode = mode;
        assert!(client.sync(false).await.is_err());
        assert!(client.connection()?.blocked());
        client.connection()?.disconnect();
    }
    client.connection()?.link.lan = link.lan;
    client.sync(false).await?;
    drop(direct);
    let started = Instant::now();
    client.sync(false).await?;
    assert_eq!(client.connection()?.route(), Some(Route::Server));
    println!(
        "loss of direct route to encrypted forwarding {:?}",
        started.elapsed()
    );
    let next = Listener::bind("127.0.0.1:0".parse()?, &identity, service).await?;
    client.connection()?.link.lan = Some(identity.endpoint(next.address.to_string()));
    tokio::time::sleep(Duration::from_secs(16)).await;
    assert!(matches!(
        client.connection()?.call(Request::Lookup(id())).await?,
        Reply::Missing
    ));
    assert_eq!(client.connection()?.route(), Some(Route::Direct));
    let peer = client.connection()?;
    peer.force_relay = true;
    peer.mode = Mode::Wss;
    peer.disconnect();
    assert!(matches!(
        peer.call(Request::Lookup(id())).await?,
        Reply::Missing
    ));
    assert_eq!(peer.route(), Some(Route::Server));
    pause.store(3200, Ordering::SeqCst);
    let recovered = Instant::now();
    assert!(matches!(
        peer.call(Request::Lookup(id())).await?,
        Reply::Missing
    ));
    println!("stalled server read recovery {:?}", recovered.elapsed());
    assert!(recovered.elapsed() < Duration::from_secs(2));
    assert_eq!(peer.route(), Some(Route::Server));
    let before = posts.load(Ordering::SeqCst);
    pause.store(1350, Ordering::SeqCst);
    let invitation = Request::Invite {
        proof: checksum(id().as_bytes()),
        until: now() + 60,
    };
    assert!(matches!(peer.call(invitation).await?, Reply::Ok));
    assert_eq!(posts.load(Ordering::SeqCst), before + 1);
    task.abort();
    Ok(())
}
