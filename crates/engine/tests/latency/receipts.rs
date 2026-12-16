use anyhow::{Result, ensure};
use melody_engine::{
    domain::id,
    link::{Client, Reply, Request, Route},
    transport::{Channel, Endpoint, Frame, Mode, Op, Path},
};
use std::{
    collections::BTreeSet,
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

pub async fn measure(peer: &mut Client, expected: Route, reconnect: usize) -> Result<()> {
    measure_path(peer, expected, reconnect, None).await
}

pub async fn external_server(peer: &mut Client, protocol: Path) -> Result<()> {
    ensure!(peer.link.ipc.is_none() && peer.link.lan.is_none() && peer.link.server.is_some());
    peer.force_relay = true;
    let forced = match protocol {
        Path::Quic => Mode::Quic,
        Path::Wss => Mode::Wss,
    };
    for mode in [Mode::Auto, forced] {
        peer.mode = mode;
        measure_path(peer, Route::Server, 20, Some(protocol)).await?;
    }
    Ok(())
}

async fn measure_path(
    peer: &mut Client,
    expected: Route,
    reconnect: usize,
    protocol: Option<Path>,
) -> Result<()> {
    let mut paths = BTreeSet::new();
    let mut connection = vec![];
    for _ in 0..reconnect {
        peer.disconnect();
        let start = Instant::now();
        verify(peer, expected).await?;
        connection.push(start.elapsed());
        let active = peer.description();
        if let Some(required) = protocol {
            ensure!(
                active == format!("{expected:?} · {required:?}"),
                "unexpected server protocol"
            );
        }
        paths.insert(active);
    }
    let label = format!(
        "{:?}/{}",
        peer.mode,
        paths.into_iter().collect::<Vec<_>>().join(" + ")
    );
    percentiles(&format!("{label} first authenticated request"), connection);
    let path = peer.description();
    let mut warm = vec![];
    for _ in 0..100 {
        let start = Instant::now();
        verify(peer, expected).await?;
        warm.push(start.elapsed());
        ensure!(path == peer.description(), "warm protocol changed");
    }
    percentiles(&format!("{:?}/{path} warm receipt lookup", peer.mode), warm);
    Ok(())
}

async fn transport_times(target: &Endpoint, label: &str, mode: Mode) -> Result<()> {
    let mut sessions = vec![];
    let mut paths = BTreeSet::new();
    let mut pings = vec![];
    for n in 0..20 {
        let start = Instant::now();
        let mut channel = Channel::connect(target, mode).await?;
        sessions.push(start.elapsed());
        paths.insert(format!("{:?}", channel.path()));
        if n == 19 {
            for _ in 0..100 {
                let start = Instant::now();
                let ping = channel.send(Frame::new(Op::Ping, "")).await?;
                pings.push(start.elapsed());
                ensure!(ping.status == 200);
            }
            percentiles(
                &format!(
                    "{mode:?}/{label} · {:?} warm transport ping",
                    channel.path()
                ),
                pings,
            );
            break;
        }
    }
    let protocols = paths.into_iter().collect::<Vec<_>>().join(" + ");
    percentiles(
        &format!("{mode:?}/{label} · {protocols} transport open"),
        sessions,
    );
    Ok(())
}

pub async fn network(peer: &mut Client) -> Result<()> {
    peer.link.ipc = None;
    for mode in [Mode::Auto, Mode::Wss] {
        transport_times(peer.link.lan.as_ref().unwrap(), "Direct", mode).await?;
        transport_times(peer.link.server.as_ref().unwrap(), "Server", mode).await?;
    }
    measure(peer, Route::Direct, 20).await?;
    peer.mode = Mode::Wss;
    measure(peer, Route::Direct, 20).await?;
    peer.force_relay = true;
    measure(peer, Route::Server, 20).await?;
    peer.mode = Mode::Auto;
    measure(peer, Route::Server, 20).await
}

pub const HOLD: &str = "hold-next-receipt";

pub async fn recovery(peer: &mut Client) -> Result<()> {
    peer.force_relay = true;
    for mode in [Mode::Auto, Mode::Wss] {
        let mut control = Channel::connect(peer.link.server.as_ref().unwrap(), mode).await?;
        peer.mode = mode;
        peer.disconnect();
        verify(peer, Route::Server).await?;
        let path = peer.description();
        let mut reconnect = vec![];
        for _ in 0..20 {
            let armed = control.send(Frame::new(Op::Ping, HOLD)).await?;
            ensure!(armed.status == 200);
            let start = Instant::now();
            verify(peer, Route::Server).await?;
            let total = start.elapsed();
            ensure!(
                total >= Duration::from_millis(850) && path == peer.description(),
                "stalled route not exercised"
            );
            reconnect.push(total);
        }
        percentiles(
            &format!("{mode:?}/{path} stalled receipt recovery"),
            reconnect,
        );
    }
    Ok(())
}
