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
    transport::{Endpoint, Identity, Listener, Mailbox, Op, Service, StreamService},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn delayed_mailbox() -> Result<Service> {
    let delay = Arc::new(AtomicBool::new(false));
    let mailbox = Mailbox::open(":memory:")?.service();
    Ok(StreamService::new(move |request| {
        let service = mailbox.clone();
        let arm = delay.clone();
        async move {
            if request.op() == Op::Ping && request.route == receipts::HOLD {
                arm.store(true, Ordering::SeqCst);
                return Ok(request.response());
            }
            let stall = request.op() == Op::Post
                && request.wait_ms != 0
                && arm.swap(false, Ordering::SeqCst);
            let reply = service.dispatch(request).await?;
            if stall {
                tokio::time::sleep(Duration::from_millis(3200)).await;
            }
            Ok(reply)
        }
    }))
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
        let broker = Listener::bind("127.0.0.1:0".parse()?, &identity, delayed_mailbox()?).await?;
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
    let private = std::env::var("MELODY_QA_LAN").is_ok_and(|v| v == "1");
    let bind = if private {
        anyhow::ensure!(
            std::env::var_os("MELODY_QA_AVD").is_some() && local.is_some(),
            "only the isolated emulator test can bind the private adapter"
        );
        let ip = melody_engine::workstation::local_network()?;
        anyhow::ensure!(ip.is_private(), "require a private adapter");
        println!("emulator via private host adapter");
        ip
    } else {
        std::net::Ipv4Addr::LOCALHOST
    };
    let direct = Listener::bind((bind, 0).into(), &identity, service.clone()).await?;
    link.lan = Some(identity.endpoint(direct.address.to_string()));
    let key = link.mailbox.clone();
    let relay = tokio::spawn(async move { relay_service(&target, &key, service).await });
    if std::env::var_os("MELODY_QA_AVD").is_some() {
        tokio::time::timeout(
            Duration::from_secs(180),
            emulator::run(&actor, link, local.is_some(), private),
        )
        .await??;
    } else {
        client.trust_local(link, actor.lock().unwrap().ledger.view.clone())?;
        let peer = client.connection()?;
        receipts::measure(peer, Route::Local, 20).await?;
        println!("loopback direct");
        receipts::network(peer).await?;
        if local.is_some() {
            receipts::recovery(peer).await?;
        }
    }
    ipc.abort();
    relay.abort();
    drop(local);
    Ok(())
}
