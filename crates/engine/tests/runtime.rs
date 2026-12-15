#![cfg(windows)]
use anyhow::{Context, Result, ensure};
use melody_engine::codex::Codex;
use std::time::Duration;
use tokio::time::timeout;

async fn finish(server: &mut Codex, thread: &str, turn: &str) -> Result<String> {
    let mut text = String::new();
    loop {
        let notification = server.next().await?;
        if let Some(id) = notification.get("id") {
            server.refuse(id.clone()).await?;
            continue;
        }
        let params = &notification["params"];
        if params["threadId"] != thread {
            continue;
        }
        match notification["method"].as_str() {
            Some("item/agentMessage/delta") if params["turnId"] == turn => {
                text.push_str(params["delta"].as_str().unwrap_or_default())
            }
            Some("turn/completed") if params["turn"]["id"] == turn => {
                ensure!(
                    params["turn"]["status"] == "completed",
                    "runtime did not finish"
                );
                return Ok(text);
            }
            _ => {}
        }
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires signed in local Codex and sends two synthetic prompts"]
async fn new_and_resumed_task_stay_on_the_same_thread() -> Result<()> {
    let project = tempfile::tempdir()?;
    let dir = project.path();
    let thread;
    {
        let mut server = Codex::start(dir).await?;
        ensure!(server.ready().await?, "no account");
        println!("Runtime connected");
        thread = server.open(dir, None, None).await?;
        println!("New thread created");
        let turn = server
            .run(
                &thread,
                "Connectivity test. Reply with only the word TANGERINE. Do not use tools.",
            )
            .await?;
        let text = timeout(Duration::from_secs(90), finish(&mut server, &thread, &turn)).await??;
        ensure!(text.contains("TANGERINE"), "unexpected reply");
        println!("First response completed");
    }
    let mut server = Codex::start(dir).await?;
    let found = server.list(dir).await?;
    ensure!(
        found.iter().any(|t| t["id"] == thread),
        "cannot discover thread"
    );
    let transcript = server.read_thread(dir, &thread).await?;
    ensure!(
        !transcript["turns"]
            .as_array()
            .context("no turns")?
            .is_empty(),
        "missing turn"
    );
    let resumed = server.open(dir, Some(&thread), None).await?;
    ensure!(resumed == thread, "different thread");
    let turn = server
        .run(
            &thread,
            "Repeat the single fruit word from the previous response. Do not use tools.",
        )
        .await?;
    let text = timeout(Duration::from_secs(90), finish(&mut server, &thread, &turn)).await??;
    ensure!(text.contains("TANGERINE"), "context lost");
    println!("Resume and retained context verified");
    server
        .request("thread/archive", serde_json::json!({"threadId":thread}))
        .await?;
    Ok(())
}
