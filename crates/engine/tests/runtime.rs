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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a disposable desktop fixture with an APRICOT response in its own folder"]
async fn native_desktop_fixture() -> Result<()> {
    let path = std::env::var_os("MELODY_NATIVE_FIXTURE").context("fixture path required")?;
    let dir = std::path::PathBuf::from(path).canonicalize()?;
    ensure!(
        dir.file_name()
            .is_some_and(|name| name == "melody-qa-native-fixture"),
        "isolate the desktop fixture"
    );
    let mut c = Codex::start(&dir).await?;
    ensure!(c.ready().await?, "login required");
    let list = c.list(&dir).await?;
    ensure!(
        list.len() == 1,
        "expected one disposable desktop thread, found {}",
        list.len()
    );
    let thread = list[0]["id"].as_str().context("missing id")?;
    ensure!(
        list[0]["preview"]
            .as_str()
            .is_some_and(|v| v.contains("Synthetic desktop connectivity fixture only")),
        "unrecognized fixture"
    );
    println!("Found one scoped desktop fixture");
    let record = c.read_thread(&dir, thread).await?;
    let turns = record["turns"].as_array().context("missing turns")?;
    ensure!(
        turns
            .iter()
            .any(|t| t["items"].as_array().is_some_and(|items| items
                .iter()
                .any(|i| i["type"] == "agentMessage" && i["text"] == "APRICOT"))),
        "missing fixture response"
    );
    println!("Original response visible · {} turn(s)", turns.len());
    if let Ok(turn) = std::env::var("MELODY_NATIVE_TURN") {
        ensure!(
            turn.len() == 36 && turn.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'),
            "invalid fixture turn"
        );
        let known = turns.iter().any(|t| t["id"] == turn);
        let live = turns
            .iter()
            .any(|t| t["id"] == turn && t["status"] == "inProgress");
        println!("Desktop-running turn in history={known}, inProgress={live}");
        let result = c
            .steer(
                thread,
                &turn,
                "Fixture stop marker. Reply only MELON. No tools.",
            )
            .await;
        match result {
            Ok(_) => println!("Steer accepted"),
            Err(err) => println!("Steer refused: {err}"),
        }
        return Ok(());
    }
    if std::env::var_os("MELODY_NATIVE_RESUME").is_none() {
        return Ok(());
    }
    ensure!(
        turns.len() == 1 && turns[0]["status"] == "completed",
        "fixture already used or still active"
    );
    let resumed = c.open(&dir, Some(thread), None).await?;
    ensure!(resumed == thread, "thread changed");
    println!("Original thread resumed");
    let id=c.run(thread,"Repeat the previous fruit word, followed by the number 47. No explanation. Do not read files or use tools.").await?;
    let answer = timeout(Duration::from_secs(90), finish(&mut c, thread, &id)).await??;
    ensure!(
        answer.contains("APRICOT") && answer.contains("47"),
        "missing context"
    );
    println!("Context and follow-up retained");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires local Codex; plans a synthetic project goal"]
async fn codex_proposes_a_bound_dag() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let list=timeout(Duration::from_secs(100),Codex::suggest(dir.path(),"This is a synthetic text exercise only. No tools.",
        "Make exactly three tasks. Write the name of a green fruit and independently name an orange fruit, then combine both results. No tools or files.")).await??;
    ensure!(
        list.len() == 3
            && list[0].depends_on.is_empty()
            && list[1].depends_on.is_empty()
            && list[2].depends_on.len() == 2
            && list[2].depends_on.contains(&0)
            && list[2].depends_on.contains(&1),
        "unexpected dependency graph"
    );
    Ok(())
}
