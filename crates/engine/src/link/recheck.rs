use super::*;
use crate::transport::{Identity, Listener, Mailbox};
use std::time::Instant;
use tokio::net::{TcpListener, UdpSocket};

#[tokio::test]
async fn silent_alternate_routes_do_not_hold_the_current_transport() -> Result<()> {
    let identity = Identity::create()?;
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        Mailbox::open(":memory:")?.service(),
    )
    .await?;
    let endpoint = identity.endpoint(broker.address.to_string());
    let waiting = TcpListener::bind("127.0.0.1:0").await?;
    let silent = UdpSocket::bind(waiting.local_addr()?).await?;
    let candidate = identity.endpoint(silent.local_addr()?.to_string());
    let device = Arc::new(Device::from_seed(&random()));
    let mut peer = Client::new(
        Link {
            space: domain::id(),
            peer: device.public().clone(),
            mailbox: domain::id(),
            ipc: None,
            lan: Some(candidate.clone()),
            server: Some(endpoint.clone()),
        },
        device,
    );
    peer.switch(Route::Server, Channel::connect(&endpoint, Mode::Wss).await?);
    let start = Instant::now();
    peer.choose().await?;
    let elapsed = start.elapsed();
    println!("running connection during LAN recheck {elapsed:?}");
    assert_eq!(peer.route(), Some(Route::Server));
    assert_eq!(
        peer.socket
            .as_mut()
            .unwrap()
            .send(Frame::new(Op::Ping, ""))
            .await?
            .status,
        200
    );
    assert!(elapsed < Duration::from_millis(180));
    tokio::time::timeout(Duration::from_secs(1), waiting.accept()).await??;
    peer.disconnect();
    peer.link.lan = None;
    peer.link.server = Some(candidate);
    peer.switch(Route::Server, Channel::connect(&endpoint, Mode::Wss).await?);
    peer.retry_quic = 0;
    let start = Instant::now();
    peer.choose().await?;
    let elapsed = start.elapsed();
    println!("running connection during QUIC recheck {elapsed:?}");
    assert!(elapsed < Duration::from_millis(180));
    assert_eq!(peer.description(), "Server · Wss");
    assert_eq!(
        peer.socket
            .as_mut()
            .unwrap()
            .send(Frame::new(Op::Ping, ""))
            .await?
            .status,
        200
    );
    Ok(())
}

async fn wait_for_probe(peer: &Client) -> Result<()> {
    let probe = peer.probing.as_ref().context("no probe")?;
    tokio::time::timeout(Duration::from_secs(2), async {
        while !probe.task.is_finished() {
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn apply_only_the_current_route_after_checking_transport_and_peer() -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let device = Arc::new(Device::from_seed(&random()));
    let manager = Arc::new(Device::from_seed(&random()));
    let identity = Identity::create()?;
    let server = Identity::create()?;
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &server,
        Mailbox::open(":memory:")?.service(),
    )
    .await?;
    let endpoint = server.endpoint(broker.address.to_string());
    let actor = device.public().id();
    let space = domain::id();
    let n = Arc::new(AtomicUsize::new(0));
    let received = n.clone();
    let service = rpc_service(space.clone(), manager.clone(), move |peer, request| {
        ensure!(peer == actor && matches!(request, Request::Lookup(_)));
        received.fetch_add(1, Ordering::Relaxed);
        Ok(Reply::Missing)
    });
    let direct = Listener::bind("127.0.0.1:0".parse()?, &identity, service).await?;
    let lan = identity.endpoint(direct.address.to_string());
    let mut peer = Client::new(
        Link {
            space,
            peer: manager.public().clone(),
            mailbox: domain::id(),
            ipc: None,
            lan: Some(lan.clone()),
            server: Some(endpoint.clone()),
        },
        device,
    );
    for mode in [Mode::Auto, Mode::Wss] {
        peer.disconnect();
        peer.mode = mode;
        peer.link.lan = Some(lan.clone());
        peer.switch(Route::Server, Channel::connect(&endpoint, Mode::Wss).await?);
        peer.choose().await?;
        wait_for_probe(&peer).await?;
        peer.force_relay = true;
        peer.choose().await?;
        assert_eq!(peer.route(), Some(Route::Server));
        assert!(peer.probing.is_none());
        peer.force_relay = false;
        peer.retry_direct = 0;
        peer.choose().await?;
        wait_for_probe(&peer).await?;
        let before = n.load(Ordering::Relaxed);
        assert!(matches!(
            peer.call(Request::Lookup(domain::id())).await?,
            Reply::Missing
        ));
        assert_eq!(peer.route(), Some(Route::Direct));
        assert_eq!(n.load(Ordering::Relaxed), before + 1);

        peer.disconnect();
        peer.link.lan = Some(server.endpoint(direct.address.to_string()));
        peer.switch(Route::Server, Channel::connect(&endpoint, Mode::Wss).await?);
        peer.choose().await?;
        wait_for_probe(&peer).await?;
        assert!(peer.call(Request::Lookup(domain::id())).await.is_err());
        assert!(peer.blocked());
        assert!(peer.call(Request::Lookup(domain::id())).await.is_err());
        assert_eq!(n.load(Ordering::Relaxed), before + 1);
    }
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn ipc_only_reads_reconnect_once_without_retrying_writes_or_trust_failures() -> Result<()> {
    let device = Arc::new(Device::from_seed(&random()));
    let manager = Arc::new(Device::from_seed(&random()));
    let actor = device.public().id();
    let space = domain::id();
    let ipc = domain::id();
    let service = rpc_service(space.clone(), manager.clone(), move |peer, request| {
        ensure!(peer == actor && matches!(request, Request::Lookup(_)));
        Ok(Reply::Missing)
    });
    let pipe = crate::pipe::Pipe::bind(&ipc)?;
    let task = tokio::spawn(pipe.run(String::new(), service));
    let mut client = Client::new(
        Link {
            space,
            peer: manager.public().clone(),
            mailbox: domain::id(),
            ipc: Some(ipc),
            lan: None,
            server: None,
        },
        device,
    );
    client.prepare().await?;
    client.session.as_mut().unwrap().id = domain::id();
    assert!(matches!(
        client.call(Request::Lookup(domain::id())).await?,
        Reply::Missing
    ));
    assert_eq!(client.route(), Some(Route::Local));

    client.session.as_mut().unwrap().id = domain::id();
    let write = Request::Join {
        proof: domain::id(),
        name: "Sample".into(),
    };
    let err = client.call(write).await.err().context("unexpected write")?;
    assert_eq!(err.to_string(), "expired channel");

    client.prepare().await?;
    client.link.server = Some(Identity::create()?.endpoint("example.invalid:443".into()));
    client.fail(&anyhow::anyhow!("read timed out"));
    assert!(!client.prefer_local());
    client.disconnect();
    client.prepare().await?;
    client.fail(&anyhow::anyhow!("IPC rejected"));
    assert!(client.blocked());
    assert!(client.call(Request::Lookup(domain::id())).await.is_err());
    task.abort();
    Ok(())
}
