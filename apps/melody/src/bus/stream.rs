use super::*;
use crate::{IntoElement, app_window, component, desktop, px, size, surface_on};
use melody_engine::{
    domain::{State, id},
    link::relay_service,
    station::{Setup, Station},
    transport::{Identity, Listener, Mailbox, Mode},
};
use nsh_core::{
    element::Root,
    platform::{Idiom, Os},
};
use nsh_engine::EngineConfig;
use nsh_testing::Headless;
use std::time::Instant;

static UI: OnceLock<Bus> = OnceLock::new();

#[component]
fn TestStream() -> impl IntoElement {
    desktop::managed(
        app_window()
            .id("main")
            .title("Melody")
            .default_size(size(px(1260.), px(800.)))
            .content(|| surface_on(UI.get().unwrap(), 0)),
    )
}

fn summarize(label: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let n = times.len();
    let value = |percent: usize| times[(percent * n).div_ceil(100) - 1].as_secs_f64() * 1000.;
    println!(
        "{label} ms n={n} P50={:.2} P95={:.2} max={:.2}",
        value(50),
        value(95),
        value(100)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measure release NSH live updates with a real system clock"]
async fn active_refresh() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut client = Worker::new(root.path().into());
    client.process(Event::Unlock(Zeroizing::new(id()))).await?;
    let sdk = client.sdk.as_mut().unwrap();
    let identity = Identity::create()?;
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        Mailbox::open(":memory:")?.service(),
    )
    .await?;
    let target = identity.endpoint(broker.address.to_string());
    let mut station = Station::create(
        Store::create(&root.path().join("manager"), &id())?,
        Setup {
            root: root.path().into(),
            instance: "sample".into(),
            label: "Sample".into(),
            projects: vec![("Studio".into(), "studio".into())],
            relay: Some(target.clone()),
            lan: None,
            synthetic: true,
        },
        &sdk.id(),
    )?;
    let history = std::env::var("MELODY_QA_HISTORY_MIB")
        .unwrap_or_else(|_| "0".into())
        .parse::<usize>()?;
    ensure!(history <= 32);
    println!("history {history} MiB");
    let older = station
        .ledger
        .view
        .sessions
        .values_mut()
        .find(|s| s.title == "Melody")
        .unwrap();
    for _ in 0..history * 16 {
        older.add(
            melody_engine::domain::Author::Agent,
            "x".repeat(64 * 1024),
            "test",
            now(),
        );
    }
    let session = station
        .ledger
        .view
        .sessions
        .values_mut()
        .find(|s| s.title == "Studio")
        .unwrap();
    let sid = session.id.clone();
    session.title = "Overture".into();
    session.state = State::Running;
    station.changed()?;
    let mut link = station.route();
    link.ipc = None;
    let key = link.mailbox.clone();
    sdk.trust_local(link, station.ledger.view.clone())?;
    let actor = Arc::new(Mutex::new(station));
    let service = Station::service(&actor)?;
    let relay = tokio::spawn(async move { relay_service(&target, &key, service).await });
    sdk.connection()?.mode = Mode::Wss;
    client.process(Event::Refresh).await?;
    client.project_all();
    ensure!(
        client.ui.online && client.ui.route == "Server · Wss",
        "unexpected route"
    );
    let (bus, rx, cancelled) = Bus::channel(client.ui.clone());
    let bus = UI.get_or_init(|| bus);
    let runtime = tokio::spawn(bus.run(client, rx, cancelled));
    let mut config = EngineConfig::new(Root::of::<TestStream>());
    config.viewport = size(px(1260.), px(800.));
    config.environment.os = Os::Windows;
    config.environment.idiom = Idiom::Desktop;
    let mut app = Headless::start(config)?;
    app.wait_for("Overture").map_err(anyhow::Error::msg)?;
    app.press("Overture >> nth=0").map_err(anyhow::Error::msg)?;
    app.wait_for("id:composer").map_err(anyhow::Error::msg)?;
    const COUNT: usize = 400;
    let item = id();
    let origin = Instant::now();
    let source = tokio::spawn(async move {
        let mut samples = Vec::new();
        let mut timer = tokio::time::interval(Duration::from_millis(8));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        for _ in 0..COUNT {
            timer.tick().await;
            let mut station = actor.lock().unwrap();
            let v = &mut station.ledger.view;
            samples.push(origin.elapsed());
            v.sessions
                .get_mut(&sid)
                .unwrap()
                .append_stream(&item, "♪", now());
            v.revision += 1;
        }
        samples
    });
    let updates = std::cell::RefCell::new(Vec::<(usize, Duration)>::new());
    app.wait_until("complete output", Duration::from_secs(10), |screen| {
        let count = screen
            .texts()
            .into_iter()
            .filter(|s| s.starts_with('♪'))
            .map(|s| s.chars().count())
            .max()
            .unwrap_or(0);
        let mut samples = updates.borrow_mut();
        if count > 0 && samples.last().is_none_or(|s| s.0 != count) {
            samples.push((count, origin.elapsed()));
        }
        count == COUNT
    })
    .map_err(|_| anyhow::anyhow!("incomplete output"))?;
    let source = source.await?;
    let samples = updates.into_inner();
    runtime.abort();
    let _ = runtime.await;
    relay.abort();
    ensure!(samples.windows(2).all(|w| w[0].0 < w[1].0));
    let intervals: Vec<_> = samples.windows(2).map(|w| w[1].1 - w[0].1).collect();
    ensure!(samples.len() > 1, "no visible intermediate results");
    summarize(
        "Manager input",
        source.windows(2).map(|w| w[1] - w[0]).collect(),
    );
    summarize(
        "Last delta to NSH",
        samples.iter().map(|(n, t)| *t - source[n - 1]).collect(),
    );
    summarize("NSH visible interval", intervals.clone());
    ensure!(
        intervals.iter().all(|t| *t <= Duration::from_millis(50)),
        "refresh gap above 50 ms"
    );
    Ok(())
}
