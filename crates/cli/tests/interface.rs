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
#[cfg(feature = "workstation")]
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
