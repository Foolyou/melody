#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use melody_engine::{
    codex::Codex,
    domain::{Action, Author, Role, Session, State, id},
    link::relay_service,
    runner,
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{Identity, Listener, Mailbox, Mode},
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::{Instant, sleep, timeout};

async fn read_until(
    client: &mut Sdk,
    sid: &str,
    ready: impl Fn(&Session) -> bool,
) -> Result<Session> {
    let start = Instant::now();
    loop {
        client.sync(false).await?;
        let s = &client.current()?.view.sessions[sid];
        if ready(s) {
            return Ok(s.clone());
        }
        ensure!(
            start.elapsed() < Duration::from_secs(90),
            "unexpected session state {:?}",
            s.state
        );
        sleep(Duration::from_millis(60)).await
    }
}
async fn send(client: &mut Sdk, s: &Session, message: &str) -> Result<()> {
    client
        .execute(Action::Send {
            session: s.id.clone(),
            text: message.into(),
            generation: s.generation,
            turn: s.turn.clone(),
        })
        .await?;
    Ok(())
}
fn approve(s: &Session, allow: bool) -> Result<Action> {
    let a = s.approval.as_ref().context("approval absent")?;
    Ok(Action::Decide {
        session: s.id.clone(),
        approval: a.id.clone(),
        fingerprint: a.fingerprint(),
        allow,
    })
}
const COMMAND: &str = "Add-Content -LiteralPath audit.txt -Value RIVER";
fn exact_fixture_command(proposal: &str) -> bool {
    let command = proposal.lines().next().unwrap_or("").trim();
    if command == COMMAND {
        return true;
    }
    let Some((exec, args)) = command.split_once(" -Command ") else {
        return false;
    };
    let exe = Path::new(exec.trim_matches('"'));
    let known = ["powershell.exe", "pwsh.exe"].into_iter().any(|n| {
        exe.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(n))
    });
    known && (args == COMMAND || args == format!("\"{COMMAND}\"") || args == format!("'{COMMAND}'"))
}

async fn exercise(real: bool, dir: &Path, a: &mut Sdk, b: &mut Sdk) -> Result<()> {
    let alpha = a
        .current()?
        .view
        .sessions
        .values()
        .find(|s| s.title == "Alpha")
        .unwrap()
        .clone();
    let beta = a
        .current()?
        .view
        .sessions
        .values()
        .find(|s| s.title == "Beta")
        .unwrap()
        .clone();
    let sid = &alpha.id;
    let message = if real {
        "Run exactly the following PowerShell command ONCE in the current synthetic test directory, using the shell tool without any preliminary steps, other commands, or retries. Add-Content -LiteralPath audit.txt -Value RIVER . The final period is punctuation, not part of the command. Report FILEOK on success, DECLINED if denied. Do not use another tool."
    } else {
        "approve sample"
    };
    send(a, &alpha, message).await?;
    send(
        a,
        &beta,
        if real {
            "Return only the word VIOLET. Do not use tools."
        } else {
            "independent"
        },
    )
    .await?;
    let pending = read_until(b, sid, |s| s.approval.is_some() || !s.state.busy()).await?;
    let first = pending.thread.clone().context("runtime missing")?;
    let approved = approve(&pending, true)?;
    if real && !exact_fixture_command(&pending.approval.as_ref().unwrap().detail) {
        b.execute(approve(&pending, false)?).await?;
        anyhow::bail!("unexpected command declined");
    }
    let complete = read_until(a, &beta.id, |s| !s.state.busy()).await?;
    ensure!(complete.state == State::Complete, "independent work failed");
    if real {
        ensure!(
            complete
                .messages
                .iter()
                .any(|m| m.author == Author::Agent && m.body.contains("VIOLET")),
            "missing answer"
        )
    }
    println!("Independent project finished while another awaited approval");
    let (one, two) = tokio::join!(b.execute(approved.clone()), a.execute(approved));
    ensure!(one.is_ok() != two.is_ok(), "decision race did not converge");
    b.connection()?.disconnect();
    let outcome = read_until(b, sid, |s| !s.state.busy()).await?;
    if real {
        println!("Observed turn state {:?}", outcome.state);
        ensure!(
            outcome.messages.iter().any(|m| m.author == Author::System
                && m.device == "manager"
                && m.body.ends_with("Command completed · exit 0")),
            "no successful command"
        );
    }
    ensure!(outcome.state == State::Complete, "approval failed");
    ensure!(
        outcome
            .messages
            .iter()
            .filter(|m| m.body.starts_with("Approved once"))
            .count()
            == 1,
        "decision repeated"
    );
    if real {
        let result = std::fs::read_to_string(dir.join("audit.txt")).context("no test artifact")?;
        ensure!(result.trim() == "RIVER", "expected one side effect");
    }
    println!("Exactly one approval after competing decisions and reconnect");
    send(b, &outcome, message).await?;
    let second = read_until(a, sid, |s| s.approval.is_some() || !s.state.busy()).await?;
    ensure!(second.thread.as_ref() == Some(&first), "thread changed");
    a.execute(approve(&second, false)?).await?;
    let denied = read_until(b, sid, |s| !s.state.busy()).await?;
    ensure!(
        denied.messages.iter().any(|m| m.body.starts_with("Denied")),
        "missing denial record"
    );
    if real {
        ensure!(
            std::fs::read_to_string(dir.join("audit.txt"))?.trim() == "RIVER",
            "denial had a side effect"
        );
    }
    println!("Same thread resumed, denial added no side effect");
    send(b,&denied,if real{"Write a fictional list of 150 different flower names in alphabetical order. Do not use tools."}else{"long running"}).await?;
    let live = read_until(a, sid, |s| s.state == State::Running && s.turn.is_some()).await?;
    send(
        a,
        &live,
        "Change to a list of 150 imaginary trees. Do not use tools.",
    )
    .await?;
    let updated = read_until(b, sid, |s| {
        s.messages
            .iter()
            .any(|m| m.author == Author::User && m.body.starts_with("Change to"))
    })
    .await?;
    ensure!(updated.turn == live.turn, "unexpected turn");
    b.execute(Action::Stop {
        session: sid.clone(),
        turn: updated.turn.context("missing turn")?,
    })
    .await?;
    let stopped = read_until(a, sid, |s| !s.state.busy()).await?;
    ensure!(
        stopped.state == State::Stopped && stopped.thread.as_ref() == Some(&first),
        "interrupt not confirmed"
    );
    println!("Both steer and interrupt were confirmed on the active turn");
    Ok(())
}

async fn workflow(real: bool) -> Result<()> {
    let folder = std::env::current_dir()?.join("../../target/fixtures");
    std::fs::create_dir_all(&folder)?;
    let samples = dunce::canonicalize(folder)?;
    let root = tempfile::tempdir_in(&samples)?;
    let base = root.path();
    let alpha = base.join("fixture-alpha");
    let beta = base.join("fixture-beta");
    std::fs::create_dir(&alpha)?;
    std::fs::create_dir(&beta)?;
    let server = Identity::create()?;
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &server,
        Mailbox::open(base.join("relay.db"))?.service(),
    )
    .await?;
    let target = server.endpoint(broker.address.to_string());
    let mut a = Sdk::create(&base.join("desktop"), &id())?;
    let mut b = Sdk::create(&base.join("phone"), &id())?;
    let setup = Setup {
        root: base.to_owned(),
        instance: "test".into(),
        label: "Example".into(),
        projects: vec![
            ("Alpha".into(), alpha.clone()),
            ("Beta".into(), beta.clone()),
        ],
        relay: Some(target.clone()),
        lan: None,
        synthetic: !real,
    };
    let mut station =
        Station::create(Store::create(&base.join("station"), &id())?, setup, &a.id())?;
    station.set_node(true, ["codex".to_string()].into())?;
    let shared = Arc::new(Mutex::new(station));
    let rpc = Station::service(&shared)?;
    let identity = shared.lock().unwrap().identity().clone();
    let net = Listener::bind("127.0.0.1:0".parse()?, &identity, rpc.clone()).await?;
    shared.lock().unwrap().set_lan(net.address.to_string())?;
    let mut link = shared.lock().unwrap().route();
    link.ipc = None;
    let key = link.mailbox.clone();
    let relay = tokio::spawn(async move { relay_service(&target, &key, rpc).await });
    a.trust_local(link, shared.lock().unwrap().ledger.view.clone())?;
    let invitation = a.invite().await?;
    ensure!(
        !b.begin_join(&invitation.code, "Example phone").await?,
        "implicit join"
    );
    a.sync(false).await?;
    a.authorize(&b.id(), Role::Operator, true).await?;
    ensure!(b.poll_join().await?, "enrollment failed");
    b.connection()?.disconnect();
    b.connection()?.mode = Mode::Wss;
    b.connection()?.force_relay = true;
    let manager = tokio::spawn(runner::run(shared.clone()));
    let result = timeout(
        Duration::from_secs(220),
        exercise(real, &alpha, &mut a, &mut b),
    )
    .await;
    manager.abort();
    let _ = manager.await;
    relay.abort();
    if real {
        for dir in [&alpha, &beta] {
            let mut c = Codex::start(dir).await?;
            for thread in c.list(dir).await? {
                if let Some(t) = thread["id"].as_str() {
                    c.request("thread/archive", serde_json::json!({"threadId":t}))
                        .await?;
                }
            }
        }
    }
    result?
}
#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
async fn two_clients_control_the_same_work() -> Result<()> {
    workflow(false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
#[ignore = "requires local Codex, uses only generated content in isolated projects"]
async fn codex_control_from_two_clients() -> Result<()> {
    workflow(true).await
}
