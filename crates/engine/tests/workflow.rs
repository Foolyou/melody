#![cfg(windows)]

#[path = "workflow/delegation.rs"]
mod delegation;
use anyhow::{Context, Result, ensure};
use melody_engine::{
    codex::Codex,
    domain::{Action, Author, Role, Session, State, id},
    link::relay_service,
    runner,
    sdk::{Delivery, Sdk},
    station::{Setup, Station},
    store::Store,
    transport::{Identity, Listener, Mailbox, Mode, Op, StreamService},
};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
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
fn exact_fixture_command(proposal: &str, dir: &Path) -> bool {
    if proposal.lines().count() != 3
        || proposal
            .lines()
            .last()
            .and_then(|cwd| dunce::canonicalize(cwd).ok())
            .is_none_or(|actual| {
                !actual
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&dir.to_string_lossy())
            })
    {
        eprintln!("test approval scope not matched");
        return false;
    }
    let command = proposal.lines().next().unwrap_or("").trim();
    if command == COMMAND {
        return true;
    }
    let Some((exec, args)) = command.split_once(" -Command ") else {
        return false;
    };
    let exe = Path::new(exec.trim_matches('"'));
    if !exe.is_absolute()
        || !exe.is_file()
        || !exe.file_name().is_some_and(|s| {
            ["pwsh.exe", "powershell.exe"]
                .iter()
                .any(|n| s.eq_ignore_ascii_case(n))
        })
    {
        return false;
    }
    let Some(root) = std::env::var_os("SystemRoot") else {
        return false;
    };
    const VERIFY: &str = "$s=Get-AuthenticodeSignature -LiteralPath $env:MELODY_TEST_BINARY -ErrorAction Stop; if($s.Status -ne 'Valid' -or !$s.SignerCertificate.Subject.Contains('O=Microsoft Corporation')) { exit 1 }";
    let powershell = Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let known = std::process::Command::new(powershell)
        .args([
            "-NoLogo",
            "-NonInteractive",
            "-NoProfile",
            "-Command",
            VERIFY,
        ])
        .env("MELODY_TEST_BINARY", exe)
        .env_remove("PSModulePath")
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|out| out.status.success());
    if !known {
        eprintln!("test PowerShell publisher not matched");
    }
    known && (args == COMMAND || args == format!("\"{COMMAND}\"") || args == format!("'{COMMAND}'"))
}

async fn exercise(
    real: bool,
    dir: &Path,
    a: &mut Sdk,
    b: &mut Sdk,
    fault: Arc<DropReceipt>,
    manager: &Arc<Mutex<Station>>,
) -> Result<()> {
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
    if real && !exact_fixture_command(&pending.approval.as_ref().unwrap().detail, dir) {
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
    a.sync(false).await?;
    fault.armed.store(true, Ordering::Release);
    tokio::select! {
        _ = fault.applied.notified() => {},
        _ = a.execute(approved.clone()) => anyhow::bail!("receipt was not dropped"),
        _ = sleep(Duration::from_secs(5)) => anyhow::bail!("missing commit"),
    }
    a.connection()?.disconnect();
    let op = a
        .current()?
        .outbox
        .iter()
        .find(|item| item.status == Delivery::Unconfirmed)
        .context("unknown result hidden")?
        .cmd
        .id
        .clone();
    ensure!(
        b.execute(approved).await.is_err(),
        "competing decision succeeded"
    );
    ensure!(
        a.reconcile().await? == 1 && a.reconcile().await? == 0,
        "lost receipt was not reconciled once"
    );
    ensure!(
        !a.current()?.outbox.iter().any(|q| q.cmd.id == op),
        "receipt still pending"
    );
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
    let decline = approve(&second, false)?;
    let (one, two) = tokio::join!(a.execute(decline.clone()), b.execute(decline));
    ensure!(
        one.is_ok() != two.is_ok(),
        "simultaneous decisions did not converge"
    );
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
    send(a, &stopped, message).await?;
    let waiting = read_until(b, sid, |s| s.approval.is_some() || !s.state.busy()).await?;
    let decision = approve(&waiting, true)?;
    if real && !exact_fixture_command(&waiting.approval.as_ref().unwrap().detail, dir) {
        b.execute(approve(&waiting, false)?).await?;
        anyhow::bail!("unexpected command declined");
    }
    {
        let mut worker = manager.lock().unwrap();
        let at = melody_engine::transport::now();
        let command = melody_engine::domain::Command::new(&worker.ledger.view, decision, at);
        let actor = b.id();
        let receipt = worker.ledger.apply(&actor, &command, at, true)?;
        ensure!(
            worker.ledger.pending.contains_key(&receipt.command),
            "approval not accepted"
        );
        worker.ledger.view.devices.get_mut(&actor).unwrap().until = at;
        worker.changed()?;
    }
    let result = read_until(a, sid, |s| !s.state.busy()).await?;
    ensure!(
        result
            .messages
            .iter()
            .any(|m| m.author == Author::System && m.body.ends_with("Intervention skipped.")),
        "expired control not refused"
    );
    if real {
        ensure!(
            std::fs::read_to_string(dir.join("audit.txt"))?.trim() == "RIVER",
            "expired approval had a side effect"
        );
    } else {
        ensure!(result.state == State::Stopped, "expired control executed");
    }
    println!("Intervention expired after acceptance and caused no extra write");
    Ok(())
}

#[derive(Default)]
struct DropReceipt {
    armed: AtomicBool,
    applied: tokio::sync::Notify,
}

async fn workflow(real: bool, schedule: bool) -> Result<()> {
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
    let password = zeroize::Zeroizing::new(id());
    let mut station = Station::create(
        Store::create(&base.join("station"), &password)?,
        setup,
        &a.id(),
    )?;
    station.set_node(true, ["codex".to_string(), "windows".to_string()].into())?;
    let shared = Arc::new(Mutex::new(station));
    let rpc = Station::service(&shared)?;
    let identity = shared.lock().unwrap().identity().clone();
    let fault = Arc::new(DropReceipt::default());
    let controlled = {
        let service = rpc.clone();
        let fault = fault.clone();
        StreamService::new(move |f| {
            let fault = fault.clone();
            let service = service.clone();
            async move {
                let interrupt = f.op() == Op::Direct && fault.armed.swap(false, Ordering::AcqRel);
                let result = service.dispatch(f).await?;
                if interrupt {
                    fault.applied.notify_one();
                    std::future::pending::<()>().await;
                }
                Ok(result)
            }
        })
    };
    let net = Listener::bind("127.0.0.1:0".parse()?, &identity, controlled).await?;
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
    let result = timeout(Duration::from_secs(260), async {
        if schedule {
            delegation::exercise(real, &mut a, &mut b, &shared, base, &password).await
        } else {
            exercise(real, &alpha, &mut a, &mut b, fault, &shared).await
        }
    })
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
    workflow(false, false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
#[ignore = "requires local Codex, uses only generated content in isolated projects"]
async fn codex_control_from_two_clients() -> Result<()> {
    workflow(true, false).await
}
