#![cfg(all(windows, feature = "workstation"))]
use anyhow::{Context, Result, ensure};
use melody_engine::{domain::*, sdk::Sdk, verifier::head, workstation::Instance};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tokio::time::sleep;
use zeroize::Zeroizing;

struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
async fn start(i: &Instance) -> Result<Service> {
    let mut child = Service(
        Command::new(env!("CARGO_BIN_EXE_melody"))
            .arg("--home")
            .arg(&i.root)
            .args(["--instance", &i.name, "manager", "run"])
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?,
    );
    let start = Instant::now();
    while !i.ping("manager").await {
        if let Some(exit) = child.0.try_wait()? {
            use std::io::Read;
            let mut output = String::new();
            child
                .0
                .stderr
                .take()
                .unwrap()
                .take(8192)
                .read_to_string(&mut output)?;
            let reason = [
                "already initialized",
                "untrusted checkpoint",
                "incorrect password",
                "unavailable",
                "stack overflow",
                "panicked",
                "operation failed",
                "invalid instance",
            ]
            .into_iter()
            .find(|s| output.contains(s))
            .unwrap_or("no diagnostic");
            anyhow::bail!(
                "{} Manager exited before readiness ({exit}, {reason})",
                i.name
            );
        }
        ensure!(
            start.elapsed() < Duration::from_secs(20),
            "{} Manager readiness timeout",
            i.name
        );
        sleep(Duration::from_millis(70)).await;
    }
    Ok(child)
}
fn git(path: &Path, args: &[&str]) -> Result<()> {
    let ok = Command::new("git")
        .args([
            "-c",
            "core.hooksPath=NUL",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture.invalid",
        ])
        .args(args)
        .current_dir(path)
        .creation_flags(0x08000000)
        .output()?;
    ensure!(ok.status.success(), "fixture setup failed");
    Ok(())
}
fn fixture(root: &Path) -> Result<(PathBuf, PathBuf)> {
    let a = root.join("source");
    fs::create_dir(&a)?;
    git(&a, &["init", "-q"])?;
    fs::write(a.join("README.md"), "Synthetic workspace")?;
    fs::write(a.join("Cargo.toml"), "[workspace]\n")?;
    git(&a, &["add", "README.md", "Cargo.toml"])?;
    git(&a, &["commit", "-qm", "Synthetic revision"])?;
    git(root, &["clone", "-q", "--no-hardlinks", "source", "mirror"])?;
    let b = root.join("mirror");
    fs::write(b.join("Cargo.toml"), "INTENTIONALLY INVALID")?;
    fs::write(b.join("Cargo.lock"), "uncommitted data")?;
    Ok((a, b))
}
async fn until(s: &mut Sdk, tag: &str, test: impl Fn(&View) -> bool) -> Result<()> {
    let since = Instant::now();
    loop {
        s.sync(false).await?;
        if test(&s.current()?.view) {
            return Ok(());
        }
        ensure!(since.elapsed() < Duration::from_secs(32), "timeout: {tag}");
        sleep(Duration::from_millis(130)).await;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_windows_instances_pin_checks_and_retry_only_missing_work() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (source, mirror) = fixture(temp.path())?;
    let commit = head(&source).await?;
    let root = temp.path().join("state");
    let manager = Instance::new(root.clone(), "desk")?;
    let verifier = Instance::new(root, "review")?;
    let password = Zeroizing::new(format!("{}{}", id(), id()));
    let mut s = Sdk::create(&manager.dir("client"), &password)?;
    let extra = temp.path().join("other");
    fs::create_dir(&extra)?;
    manager.configure(
        &mut s,
        vec![("Project".into(), source), ("Other".into(), extra)],
        "Lab".into(),
        None,
        None,
        false,
    )?;
    let primary = start(&manager).await?;
    until(&mut s, "readme availability", |v| {
        v.nodes
            .values()
            .any(|n| n.available && n.capabilities.contains(Check::Readme.capability()))
    })
    .await?;
    let view = &s.current()?.view;
    let parent = view
        .sessions
        .values()
        .find(|x| x.title == "Project")
        .unwrap()
        .clone();
    let other = view
        .sessions
        .values()
        .find(|x| x.title == "Other")
        .unwrap()
        .clone();
    let project = parent.project.clone();
    let key = verifier
        .enroll_verifier(
            &mut s,
            BTreeMap::from([(project.clone(), mirror.clone())]),
            BTreeSet::from([Check::Manifest, Check::Lockfile]),
        )
        .await?;
    ensure!(
        key != parent.node && verifier.dir("manager") != manager.dir("manager"),
        "duplicate authority"
    );
    let second = start(&verifier).await?;
    until(&mut s, "worker enrollment", |v| {
        v.nodes.get(&key).is_some_and(|n| n.available)
    })
    .await?;
    let plan = |items: Vec<Step>| Action::Plan {
        parent: parent.id.clone(),
        version: commit.clone(),
        steps: items,
    };
    let check = |c: Check| c.step(&project, parent.bot.clone(), None);
    ensure!(
        s.execute(Action::Plan {
            parent: other.id,
            version: commit.clone(),
            steps: vec![Check::Manifest.step(&other.project, other.bot, Some(key.clone()))]
        })
        .await
        .is_err(),
        "scope escalation"
    );
    ensure!(
        s.execute(plan(vec![Check::Readme.step(
            &project,
            None,
            Some(key.clone())
        )]))
        .await
        .is_err(),
        "ungranted capability"
    );
    ensure!(
        s.execute(Action::Create {
            project: project.clone(),
            node: key.clone(),
            title: "No shell".into(),
            bot: None
        })
        .await
        .is_err(),
        "worker granted a runtime"
    );
    let mut lockfile = check(Check::Lockfile);
    lockfile.depends_on = vec![1];
    let id = s
        .execute(plan(vec![
            check(Check::Readme),
            check(Check::Manifest),
            lockfile,
        ]))
        .await?
        .object;
    until(&mut s, "first checks", |v| {
        v.jobs
            .values()
            .filter(|j| j.group == id && !j.state.busy())
            .count()
            == 3
    })
    .await?;
    let first = s
        .current()?
        .view
        .jobs
        .values()
        .filter(|j| j.group == id)
        .collect::<Vec<_>>();
    for j in &first {
        let evidence = j.evidence.as_ref().context("missing evidence")?;
        ensure!(
            j.target == commit
                && evidence.task.commit == commit
                && j.artifact.as_ref() == Some(&evidence.digest()),
            "checkout changed"
        );
        match evidence.task.check {
            Check::Readme => ensure!(
                j.node == parent.node && j.state == State::Complete,
                "primary failed"
            ),
            Check::Manifest => ensure!(
                j.node == key && j.state == State::Complete,
                "manifest failed"
            ),
            Check::Lockfile => ensure!(
                j.node == key && j.state == State::Failed && evidence.finding == Finding::Missing,
                "missing file reported success"
            ),
        }
    }
    let first: Vec<_> = first
        .into_iter()
        .map(|j| (j.id.clone(), j.artifact.clone()))
        .collect();
    verifier.stop("manager").await?;
    drop(second);
    until(&mut s, "offline", |v| !v.nodes[&key].available).await?;
    let offline = s
        .execute(plan(vec![check(Check::Readme), check(Check::Manifest)]))
        .await?
        .object;
    until(&mut s, "independent local work", |v| {
        v.jobs
            .values()
            .filter(|j| j.group == offline && !j.state.busy())
            .count()
            == 2
    })
    .await?;
    let view = &s.current()?.view;
    ensure!(
        view.jobs
            .values()
            .any(|j| j.group == offline && j.node == parent.node && j.state == State::Complete),
        "local work blocked"
    );
    let missing = view
        .jobs
        .values()
        .find(|j| j.group == offline && j.node == key && j.state == State::Blocked)
        .context("expected unstarted work")?
        .id
        .clone();
    let second = start(&verifier).await?;
    until(&mut s, "worker returns", |v| v.nodes[&key].available).await?;
    let retry = |target: String| Action::Retry {
        job: missing.clone(),
        target,
    };
    ensure!(
        s.execute(retry("0".repeat(40))).await.is_err(),
        "different version accepted"
    );
    s.execute(retry(commit.clone())).await?;
    until(&mut s, "same revision retry", |v| {
        v.jobs[&missing].state == State::Complete
    })
    .await?;
    ensure!(
        s.execute(retry(commit.clone())).await.is_err(),
        "duplicate completed check"
    );
    for (k, proof) in first {
        ensure!(
            s.current()?.view.jobs[&k].artifact == proof,
            "history changed"
        )
    }
    s.execute(Action::DisableVerifier { node: key.clone() })
        .await?;
    ensure!(
        s.execute(plan(vec![Check::Manifest.step(
            &project,
            None,
            Some(key.clone())
        )]))
        .await
        .is_err(),
        "disabled verifier reused"
    );
    verifier.stop("manager").await?;
    manager.stop("manager").await?;
    drop((primary, second));
    drop(s);
    let primary = start(&manager).await?;
    let mut reopened = Sdk::open(&manager.dir("client"), &password)?;
    reopened.sync(true).await?;
    ensure!(
        reopened.current()?.view.jobs[&missing].state == State::Complete,
        "history missing"
    );
    manager.stop("manager").await?;
    drop(primary);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "requires the isolated projectless desktop APRICOT fixture"]
async fn local_native_discovery_requires_confirmation_and_preserves_thread() -> Result<()> {
    let source = std::fs::canonicalize(
        std::env::var_os("MELODY_NATIVE_FIXTURE").context("fixture required")?,
    )?;
    ensure!(
        source
            .file_name()
            .is_some_and(|n| n == "melody-qa-native-fixture"),
        "wrong folder"
    );
    let temp = tempfile::tempdir()?;
    let manager = Instance::new(temp.path().join("state"), "desktop")?;
    let mut s = Sdk::create(&manager.dir("client"), &id())?;
    let other = temp.path().join("separate");
    fs::create_dir(&other)?;
    manager.configure(
        &mut s,
        vec![("Desktop".into(), source), ("Other".into(), other)],
        "Test".into(),
        None,
        None,
        false,
    )?;
    let service = start(&manager).await?;
    s.sync(true).await?;
    let initial = &s.current()?.view;
    let project = initial
        .projects
        .values()
        .find(|p| p.name == "Desktop")
        .unwrap()
        .id
        .clone();
    let separate = initial
        .projects
        .values()
        .find(|p| p.name == "Other")
        .unwrap()
        .id
        .clone();
    let count = initial.sessions.len();
    let list = s.discover(&project).await?;
    ensure!(list.len() == 1, "only one synthetic thread expected");
    let card = &list[0];
    let mut forged = card.clone();
    forged.version = id();
    ensure!(
        s.adopt(&project, &forged).await.is_err(),
        "incorrect thread version accepted"
    );
    ensure!(
        s.adopt(&separate, card).await.is_err(),
        "cross-project history imported"
    );
    s.sync(true).await?;
    ensure!(
        s.current()?.view.sessions.len() == count,
        "unexpected session created"
    );
    let sid = s.adopt(&project, card).await?;
    ensure!(s.adopt(&project, card).await? == sid, "thread duplicated");
    let v = &s.current()?.view;
    let session = &v.sessions[&sid];
    ensure!(
        session.native
            && session.thread.as_ref() == Some(&card.id)
            && v.sessions.len() == count + 1,
        "missing original link"
    );
    ensure!(
        session
            .messages
            .iter()
            .any(|m| m.author == Author::Agent && m.body == "APRICOT"),
        "missing scoped text"
    );
    ensure!(
        session
            .messages
            .iter()
            .all(|m| matches!(m.author, Author::Agent | Author::User)),
        "unexpected tool import"
    );
    println!(
        "Native fixture linked once, scoped text available. Invalid project and version rejected."
    );
    manager.stop("manager").await?;
    drop(service);
    Ok(())
}
