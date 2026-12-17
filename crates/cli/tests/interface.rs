use serde_json::Value;
use std::process::{Command, Output, Stdio};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_melody"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn invalid_input_is_never_echoed() {
    for args in [
        vec!["--json", "server", "unknown-canary"],
        vec!["--json", "--lang", "unknown-canary"],
        vec!["--json", "--instance", "unknown-canary!", "server", "init"],
    ] {
        let output = cli(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "input");
        assert!(!error.to_string().contains("unknown-canary"));
    }
}

#[test]
fn shells_and_localized_commands() {
    for shell in ["powershell", "bash", "zsh", "fish"] {
        let out = cli(&["completions", shell]);
        assert!(out.status.success());
        assert!(String::from_utf8(out.stdout).unwrap().contains("melody"));
    }
    let out = cli(&["--lang", "zh", "server", "invalid"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("输入"));
}

#[test]
#[cfg(all(windows, feature = "workstation"))]
fn locked_status_and_scripts_are_separate() {
    let path = tempfile::tempdir().unwrap();
    let home = path.path().to_str().unwrap();
    let out = cli(&["--json", "--home", home, "status"]);
    assert!(out.status.success() && out.stderr.is_empty());
    let state: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(state["client"], "locked");
    assert_eq!(state["manager"], false);
    assert_eq!(state["server"], false);
    for action in ["grant", "status"] {
        let mut args = vec!["--json", "--home", home, "monitor", action];
        if action == "grant" {
            args.push("fiction");
        }
        let err = cli(&args);
        assert_eq!(err.status.code(), Some(3));
        assert!(err.stdout.is_empty());
    }
}

#[cfg(all(target_os = "linux", feature = "workstation"))]
#[test]
fn linux_manager_requires_explicit_opt_in_and_a_private_service_credential() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_str().unwrap();
    let rejected = cli(&[
        "--json", "--home", home, "manager", "init", "--out", "unused",
    ]);
    assert_eq!(rejected.status.code(), Some(2));
    let missing = Command::new(env!("CARGO_BIN_EXE_melody"))
        .env_remove("CREDENTIALS_DIRECTORY")
        .args(["--json", "--home", home, "manager", "run"])
        .output()
        .unwrap();
    assert!(!missing.status.success() && missing.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&missing.stderr).contains(home));
    assert!(dir.path().read_dir().unwrap().next().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_probe_separates_peer_rejection_from_offline() -> anyhow::Result<()> {
    use melody_transport::{Identity, Listener, Mailbox, b64, random, write_private};

    let dir = tempfile::tempdir()?;
    let identity = Identity::create()?;
    let server = Listener::bind(
        "127.0.0.1:0".parse()?,
        &identity,
        Mailbox::open(":memory:")?.service(),
    )
    .await?;
    let target = identity.endpoint(server.address.to_string());
    let good = dir.path().join("verified");
    let bad = dir.path().join("mismatched");
    write_private(&good, &serde_json::to_vec(&target)?)?;
    let mut other = target.clone();
    other.certificate = b64(random::<32>());
    write_private(&bad, &serde_json::to_vec(&other)?)?;
    let run = |path: &std::path::Path, mode: &str| {
        cli(&[
            "--lang",
            "zh",
            "--json",
            "server",
            "probe",
            "--endpoint",
            path.to_str().unwrap(),
            "--mode",
            mode,
            "--samples",
            "1",
        ])
    };
    let failure = |out: Output, status: i32, code: &str| {
        assert_eq!(out.status.code(), Some(status));
        assert!(out.stdout.is_empty());
        let text = std::str::from_utf8(&out.stderr).unwrap();
        for sensitive in [
            &target.access,
            &target.address,
            &target.certificate,
            &other.certificate,
        ] {
            assert!(!text.contains(sensitive));
        }
        let data: Value = serde_json::from_str(text).unwrap();
        assert_eq!(data["code"], code);
        assert!(data["error"].as_str().is_some_and(|e| !e.is_ascii()));
    };
    for mode in ["wss", "quic", "auto"] {
        assert!(run(&good, mode).status.success());
        failure(run(&bad, mode), 3, "untrusted");
        assert!(run(&good, mode).status.success());
    }
    drop(server);
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
    failure(run(&good, "wss"), 4, "unavailable");
    Ok(())
}
