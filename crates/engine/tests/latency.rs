#![cfg(windows)]
use anyhow::{Result, ensure};
use melody_engine::{
    domain::id,
    link::{Client, Reply, Request, Route, relay_service},
    pipe::Pipe,
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{Endpoint, Identity, Listener, Mailbox, Mode},
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

fn percentiles(name: &str, mut data: Vec<Duration>) {
    data.sort_unstable();
    let at = |n: usize| data[(n * data.len()).div_ceil(100) - 1];
    println!(
        "{name} n={} P50 {:?} P95 {:?} max {:?}",
        data.len(),
        at(50),
        at(95),
        at(100)
    );
}

async fn verify(peer: &mut Client, expected: Route) -> Result<()> {
    let receipt = peer.call(Request::Lookup(id())).await?;
    ensure!(matches!(receipt, Reply::Missing), "unexpected receipt");
    ensure!(peer.route() == Some(expected), "unexpected transport");
    Ok(())
}

async fn measure(peer: &mut Client, expected: Route, reconnect: usize) -> Result<()> {
    peer.disconnect();
    let mut connection = vec![];
    for _ in 0..reconnect {
        peer.disconnect();
        let start = Instant::now();
        verify(peer, expected).await?;
        connection.push(start.elapsed());
    }
    let label = peer.description();
    percentiles(&format!("{label} first authenticated request"), connection);
    let mut warm = vec![];
    for _ in 0..100 {
        let start = Instant::now();
        verify(peer, expected).await?;
        warm.push(start.elapsed());
    }
    percentiles(&format!("{label} warm receipt lookup"), warm);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "performance measurements use an optional private endpoint and a release build"]
async fn measure_authenticated_receipt_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut client = Sdk::create(&dir.path().join("client"), &id())?;
    let mut local = None;
    let target: Endpoint = if let Some(path) = std::env::var_os("MELODY_QA_ENDPOINT") {
        println!("isolated external server");
        serde_json::from_slice(&std::fs::read(path)?)?
    } else {
        println!("loopback server");
        let identity = Identity::create()?;
        let broker = Listener::bind(
            "127.0.0.1:0".parse()?,
            &identity,
            Mailbox::open(":memory:")?.service(),
        )
        .await?;
        let target = identity.endpoint(broker.address.to_string());
        local = Some(broker);
        target
    };
    target.validate()?;
    let setup = Setup {
        root: dir.path().into(),
        instance: "sample".into(),
        label: "Example".into(),
        projects: vec![("Rehearsal".into(), "sample".into())],
        relay: Some(target.clone()),
        lan: None,
        synthetic: true,
    };
    let station = Station::create(
        Store::create(&dir.path().join("manager"), &id())?,
        setup,
        &client.id(),
    )?;
    let mut link = station.route();
    let pipe = Pipe::bind(link.ipc.as_deref().unwrap())?;
    let identity = station.identity().clone();
    let actor = Arc::new(Mutex::new(station));
    let service = Station::service(&actor)?;
    let ipc = tokio::spawn(pipe.run(String::new(), service.clone()));
    let direct = Listener::bind("127.0.0.1:0".parse()?, &identity, service.clone()).await?;
    link.lan = Some(identity.endpoint(direct.address.to_string()));
    let key = link.mailbox.clone();
    let relay = tokio::spawn(async move { relay_service(&target, &key, service).await });
    client.trust_local(link, actor.lock().unwrap().ledger.view.clone())?;
    let peer = client.connection()?;
    measure(peer, Route::Local, 20).await?;
    peer.link.ipc = None;
    println!("loopback direct");
    measure(peer, Route::Direct, 20).await?;
    peer.mode = Mode::Wss;
    measure(peer, Route::Direct, 20).await?;
    peer.force_relay = true;
    measure(peer, Route::Server, 20).await?;
    peer.mode = Mode::Auto;
    measure(peer, Route::Server, 20).await?;
    ipc.abort();
    relay.abort();
    drop(local);
    Ok(())
}
