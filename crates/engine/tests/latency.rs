#![cfg(windows)]
#[path = "latency/emulator.rs"]
mod emulator;
#[path = "latency/receipts.rs"]
mod receipts;
use anyhow::Result;
use melody_engine::{
    domain::id,
    link::{Route, relay_service},
    pipe::Pipe,
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{Endpoint, Identity, Listener, Mailbox},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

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
    if std::env::var_os("MELODY_QA_AVD").is_some() {
        tokio::time::timeout(
            Duration::from_secs(180),
            emulator::run(&actor, link, local.is_some()),
        )
        .await??;
    } else {
        client.trust_local(link, actor.lock().unwrap().ledger.view.clone())?;
        let peer = client.connection()?;
        receipts::measure(peer, Route::Local, 20).await?;
        println!("loopback direct");
        receipts::network(peer).await?;
    }
    ipc.abort();
    relay.abort();
    drop(local);
    Ok(())
}
