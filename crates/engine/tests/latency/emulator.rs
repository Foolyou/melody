use anyhow::{Context, Result, ensure};
use melody_engine::{
    domain::{Grant, Role},
    link::Link,
    station::Station,
    transport::{Endpoint, now},
};
use std::{
    env,
    net::{Ipv4Addr, SocketAddrV4},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};

fn map_host(endpoint: &mut Endpoint, gateway: Ipv4Addr) -> Result<()> {
    let mut addr = endpoint.address.parse::<SocketAddrV4>()?;
    ensure!(addr.ip().is_loopback());
    addr.set_ip(gateway);
    endpoint.address = addr.to_string();
    Ok(())
}

pub async fn run(
    actor: &Arc<Mutex<Station>>,
    mut link: Link,
    local: bool,
    private: bool,
) -> Result<()> {
    let serial = env::var("ANDROID_SERIAL")?;
    let avd = env::var("MELODY_QA_AVD")?;
    let gateway: Ipv4Addr = env::var("MELODY_QA_GATEWAY")?.parse()?;
    ensure!(
        serial
            .strip_prefix("emulator-")
            .and_then(|s| s.parse::<u16>().ok())
            .is_some()
            && !avd.is_empty()
            && gateway.is_private(),
        "require a named emulator with a private gateway"
    );
    let adb = || {
        let mut cmd = Command::new("adb");
        cmd.args(["-s", &serial, "shell", "-T"]).kill_on_drop(true);
        cmd
    };
    let probe = adb()
        .args(["getprop", "ro.boot.qemu.avd_name"])
        .output()
        .await?;
    ensure!(
        probe.status.success() && std::str::from_utf8(&probe.stdout)?.trim() == avd,
        "wrong virtual device"
    );
    let mut child = adb()
        .arg("/data/local/tmp/melody-receipts")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().context("missing output")?).lines();
    let key = timeout(Duration::from_secs(10), lines.next_line())
        .await??
        .context("missing test identity")?;
    ensure!(
        key.len() == 43
            && key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
    );
    let mut grant = Grant::owner(key.clone(), "Probe".into());
    grant.role = Role::Viewer;
    grant.until = now() + 240;
    actor.lock().unwrap().ledger.view.devices.insert(key, grant);
    link.ipc = None;
    let direct = link.lan.as_mut().context("direct path required")?;
    if private {
        ensure!(direct.address.parse::<SocketAddrV4>()?.ip().is_private());
    } else {
        map_host(direct, gateway)?;
    }
    if local {
        map_host(link.server.as_mut().context("server required")?, gateway)?;
    }
    let mut input = child.stdin.take().context("missing input")?;
    let mut route = zeroize::Zeroizing::new(serde_json::to_vec(&(&link, local))?);
    route.push(b'\n');
    input.write_all(&route).await?;
    input.flush().await?;
    let mut results = 0;
    while let Some(line) = lines.next_line().await? {
        ensure!(
            line.len() < 200 && line.contains(" n=") && line.contains(" P95 "),
            "unexpected test output"
        );
        println!("guest {line}");
        results += 1;
    }
    ensure!(
        child.wait().await?.success() && results == if local { 18 } else { 16 },
        "incomplete test"
    );
    Ok(())
}
