use anyhow::{Context, Result, ensure};
use melody_engine::{
    domain::{Grant, Role},
    link::Link,
    station::Station,
    transport::{Endpoint, Path, now},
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

pub async fn emulator(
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
    run(
        actor,
        link,
        local,
        None,
        adb().arg("/data/local/tmp/melody-receipts"),
    )
    .await
}

pub async fn usb(actor: &Arc<Mutex<Station>>, link: Link, protocol: Path) -> Result<()> {
    let serial = env::var("ANDROID_SERIAL")?;
    let hash = env::var("MELODY_QA_USB")?;
    ensure!(
        !serial.is_empty()
            && !serial.starts_with("emulator-")
            && serial
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
            && hash.len() == 64
            && hash.bytes().all(|c| c.is_ascii_hexdigit()),
        "explicit USB handset and probe digest required"
    );
    let usb = Command::new("adb")
        .args(["-d", "get-serialno"])
        .output()
        .await?;
    ensure!(
        usb.status.success() && std::str::from_utf8(&usb.stdout)?.trim() == serial,
        "wrong USB device"
    );
    let adb = || {
        let mut cmd = Command::new("adb");
        cmd.args(["-s", &serial, "shell", "-T"]).kill_on_drop(true);
        cmd
    };
    for property in ["ro.kernel.qemu", "ro.boot.qemu", "ro.product.cpu.abi"] {
        let check = adb().args(["getprop", property]).output().await?;
        let value = std::str::from_utf8(&check.stdout)?.trim();
        ensure!(
            check.status.success()
                && match property {
                    "ro.product.cpu.abi" => value == "arm64-v8a",
                    _ => matches!(value, "" | "0"),
                },
            "expected an ARM64 handset"
        );
    }
    let exe = format!("/data/local/tmp/melody-receipts-{hash}");
    let copy = adb().args(["sha256sum", &exe]).output().await?;
    ensure!(
        copy.status.success()
            && std::str::from_utf8(&copy.stdout)?.starts_with(&format!("{hash} ")),
        "probe mismatch"
    );
    ensure!(link.ipc.is_none() && link.lan.is_none() && link.server.is_some());
    run(actor, link, false, Some(protocol), adb().arg(exe)).await
}

async fn run(
    actor: &Arc<Mutex<Station>>,
    link: Link,
    local: bool,
    protocol: Option<Path>,
    command: &mut Command,
) -> Result<()> {
    let mut child = command
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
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
    let mut input = child.stdin.take().context("missing input")?;
    let mut route = zeroize::Zeroizing::new(serde_json::to_vec(&(&link, local, protocol))?);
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
    let output = child.wait_with_output().await?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let reason = [
            "unexpected server protocol",
            "warm protocol changed",
            "unexpected transport",
            "unexpected receipt",
            "manager receipt pending",
            "read timed out",
            "deadline has elapsed",
            "QUIC unavailable",
            "network changed",
            "Connection refused",
            "unconfirmed or rejected response",
        ]
        .into_iter()
        .find(|label| detail.contains(label))
        .unwrap_or("probe exited");
        anyhow::bail!("Android stopped after {results} measurements: {reason}");
    }
    let expected = if protocol.is_some() {
        4
    } else if local {
        18
    } else {
        16
    };
    ensure!(results == expected, "incomplete test");
    Ok(())
}
