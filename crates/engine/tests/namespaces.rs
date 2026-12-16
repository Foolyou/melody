#![cfg(target_os = "linux")]

use anyhow::{Result, ensure};
use melody_engine::{
    domain::{Action, Check, Command, Permit, id},
    link::{Client, Link, Reply, Request, WorkerRequest},
    security::{Device, random},
    station::{Setup, Station},
    store::Store,
    transport::{Listener, now},
};
use std::{
    io::{BufRead, BufReader, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    process::{Child, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

async fn probe() -> Result<()> {
    ensure!(std::process::id() == 1, "separate PID namespace required");
    let mut lines = std::io::stdin().lines();
    let link: Link = serde_json::from_str(&lines.next().unwrap()?)?;
    let device = Arc::new(Device::from_seed(&random()));
    let mut pipe = std::fs::File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    writeln!(pipe, "{}", device.public().id())?;
    let mut client = Client::new(link, device);
    for input in lines {
        let installed = match input?.as_str() {
            "poll" => true,
            "missing" => false,
            "disconnect" => {
                client.disconnect();
                writeln!(pipe, "closed")?;
                continue;
            }
            _ => anyhow::bail!("unexpected test request"),
        };
        let response = client
            .call(Request::Worker(WorkerRequest::Poll {
                installed,
                active: None,
            }))
            .await?;
        let status = match response {
            Reply::Denied => "denied",
            Reply::Unchanged => "accepted",
            _ => "unexpected",
        };
        writeln!(pipe, "{status}")?;
    }
    Ok(())
}

struct Probe {
    id: String,
    pipe: BufReader<UnixStream>,
    process: Child,
}

impl Probe {
    fn spawn(link: &Link) -> Result<Self> {
        let (socket, child) = UnixStream::pair()?;
        socket.set_read_timeout(Some(Duration::from_secs(15)))?;
        let mut pipe = BufReader::new(socket);
        let process = std::process::Command::new("unshare")
            .args([
                "--user",
                "--map-root-user",
                "--pid",
                "--fork",
                "--mount-proc",
                "--ipc",
                "--uts",
                "--kill-child",
            ])
            .arg(std::env::current_exe()?)
            .args([
                "--exact",
                "independent_worker_disconnects",
                "--ignored",
                "--nocapture",
            ])
            .env_clear()
            .env("MELODY_NS_PROBE", "1")
            .stdin(Stdio::from(OwnedFd::from(child)))
            .stdout(Stdio::null())
            .spawn()?;
        writeln!(pipe.get_mut(), "{}", serde_json::to_string(link)?)?;
        let mut node = Self {
            id: String::new(),
            pipe,
            process,
        };
        node.pipe.read_line(&mut node.id)?;
        node.id = node.id.trim().into();
        ensure!(node.id.len() == 43, "worker did not start");
        Ok(node)
    }
    fn send(&mut self, instruction: &str, expected: &str) -> Result<()> {
        writeln!(self.pipe.get_mut(), "{instruction}")?;
        let mut status = String::new();
        self.pipe.read_line(&mut status)?;
        ensure!(status.trim() == expected, "unexpected worker response");
        Ok(())
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Linux with unprivileged user, PID and mount namespaces"]
async fn independent_worker_disconnects() -> Result<()> {
    if std::env::var_os("MELODY_NS_PROBE").is_some() {
        return probe().await;
    }
    let temp = tempfile::tempdir()?;
    let setup = Setup {
        root: temp.path().into(),
        instance: "authority".into(),
        label: "Test".into(),
        projects: vec![("Test".into(), "synthetic/demo".into())],
        relay: None,
        lan: None,
        synthetic: true,
    };
    let owner = id();
    let station = Station::create(Store::create(temp.path(), &id())?, setup, &owner)?;
    let identity = station.identity().clone();
    let master = Arc::new(Mutex::new(station));
    let listener = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        Station::service(&master)?,
    )
    .await?;
    master
        .lock()
        .unwrap()
        .set_lan(listener.address.to_string())?;
    let mut link = master.lock().unwrap().route();
    link.ipc = None;
    let mut a = Probe::spawn(&link)?;
    let mut b = Probe::spawn(&link)?;
    assert!(a.id != b.id);
    for (node, label, check) in [
        (&mut a, "First", Check::Readme),
        (&mut b, "Second", Check::Manifest),
    ] {
        node.send("poll", "denied")?;
        let mut station = master.lock().unwrap();
        let permit = Permit {
            node: node.id.clone(),
            name: label.into(),
            projects: station.ledger.view.projects.keys().cloned().collect(),
            checks: [check].into(),
            until: now() + 120,
        };
        let cmd = Command::new(&station.ledger.view, Action::Register { permit }, now());
        station.ledger.apply(&owner, &cmd, now(), true)?;
    }
    a.send("poll", "accepted")?;
    b.send("poll", "accepted")?;
    a.send("disconnect", "closed")?;
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(3100)).await;
        b.send("poll", "accepted")?;
    }
    {
        let mut station = master.lock().unwrap();
        let v = &mut station.ledger.view;
        v.expire_workers(now());
        assert!(!v.nodes[&a.id].available && v.nodes[&b.id].available);
    }
    a.send("poll", "accepted")?;
    b.send("missing", "accepted")?;
    let station = master.lock().unwrap();
    let v = &station.ledger.view;
    assert!(v.nodes[&a.id].available && !v.nodes[&b.id].available);
    assert!(
        v.nodes[&a.id]
            .capabilities
            .contains(Check::Readme.capability())
    );
    assert!(
        !v.nodes[&a.id]
            .capabilities
            .contains(Check::Manifest.capability())
    );
    assert!(
        v.nodes[&b.id]
            .capabilities
            .contains(Check::Manifest.capability())
    );
    Ok(())
}
