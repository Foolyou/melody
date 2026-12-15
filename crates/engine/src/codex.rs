use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::VecDeque, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

#[derive(Debug)]
pub struct Occupied;
impl std::fmt::Display for Occupied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("original thread is owned by a different runtime")
    }
}
impl std::error::Error for Occupied {}

pub struct Codex {
    _child: Child,
    input: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    ids: u64,
    queued: VecDeque<Value>,
}
impl Codex {
    pub async fn start(dir: &Path) -> Result<Self> {
        let executable = std::env::var_os("MELODY_CODEX_BIN").map(std::path::PathBuf::from);
        if let Some(path) = &executable {
            ensure!(
                path.is_absolute() && path.is_file(),
                "invalid Codex installation"
            );
        }
        let mut cmd = Command::new(executable.unwrap_or_else(|| "codex.exe".into()));
        for name in [
            "CODEX_APP_TOOLS_PIPE_PATH",
            "CODEX_APP_RUNTIME_CLI_PATH",
            "CODEX_WINDOWS_REGISTERED_CORE",
            "CODEX_WINDOWS_SANDBOX_PACKAGE_FAMILY",
            "CODEX_THREAD_ID",
            "CODEX_SESSION_ID",
            "CODEX_TOOL_CALL_ID",
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
            "CODEX_CI",
        ] {
            cmd.env_remove(name);
        }
        cmd.args(["app-server", "--stdio"])
            .current_dir(dunce::simplified(dir))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut child = cmd.spawn().context("Codex unavailable")?;
        let input = child.stdin.take().context("no input")?;
        let lines = BufReader::new(child.stdout.take().context("no output")?).lines();
        let mut this = Self {
            _child: child,
            input,
            lines,
            ids: 0,
            queued: VecDeque::new(),
        };
        this.request("initialize",json!({"clientInfo":{"name":"melody","title":"Melody","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":false}})).await?;
        this.write(json!({"method":"initialized"})).await?;
        Ok(this)
    }
    async fn write(&mut self, msg: Value) -> Result<()> {
        let mut data = serde_json::to_vec(&msg)?;
        data.push(b'\n');
        timeout(Duration::from_secs(5), self.input.write_all(&data)).await??;
        self.input.flush().await?;
        Ok(())
    }
    pub async fn reply(&mut self, id: Value, result: Value) -> Result<()> {
        self.write(json!({"id":id,"result":result})).await
    }
    pub async fn refuse(&mut self, id: Value) -> Result<()> {
        self.write(json!({"id":id,"error":{"code":-32601,"message":"Unsupported interaction"}}))
            .await
    }
    async fn read(&mut self) -> Result<Value> {
        let line = self
            .lines
            .next_line()
            .await?
            .context("runtime disconnected")?;
        ensure!(line.len() <= 16 * 1024 * 1024, "runtime frame too large");
        Ok(serde_json::from_str(&line)?)
    }
    pub async fn next(&mut self) -> Result<Value> {
        if let Some(m) = self.queued.pop_front() {
            Ok(m)
        } else {
            self.read().await
        }
    }
    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.ids += 1;
        let id = self.ids;
        self.write(json!({"id":id,"method":method,"params":params}))
            .await?;
        timeout(Duration::from_secs(25), async {
            loop {
                let msg = self.read().await?;
                if msg.get("method").is_none() && msg["id"].as_u64() == Some(id) {
                    if msg.get("error").is_some() {
                        let note = msg["error"]["message"]
                            .as_str()
                            .unwrap_or_default()
                            .to_ascii_lowercase();
                        if method == "thread/resume"
                            && note.contains("already")
                            && note.contains("active")
                        {
                            return Err(Occupied.into());
                        }
                        anyhow::bail!("Codex rejected {method}")
                    }
                    return msg.get("result").cloned().context("missing result");
                }
                ensure!(self.queued.len() < 4096, "runtime queue full");
                self.queued.push_back(msg);
            }
        })
        .await?
    }
    pub async fn ready(&mut self) -> Result<bool> {
        let result = self
            .request("account/read", json!({"refreshToken":false}))
            .await?;
        Ok(!result["account"].is_null() || result["requiresOpenaiAuth"] == false)
    }
    pub async fn list(&mut self, dir: &Path) -> Result<Vec<Value>> {
        let result = self
            .request(
                "thread/list",
                json!({"cwd":[dunce::simplified(dir),dir],"limit":50,"archived":false,"currentAccountOnly":true,"modelProviders":[],"useStateDbOnly":true,"sourceKinds":["vscode","cli","appServer"]}),
            )
            .await?;
        Ok(result["data"]
            .as_array()
            .context("no thread list")?
            .iter()
            .filter(|t| belongs(t, dir))
            .cloned()
            .collect())
    }
    pub async fn read_thread(&mut self, dir: &Path, thread: &str) -> Result<Value> {
        let out = self
            .request(
                "thread/read",
                json!({"threadId":thread,"includeTurns":true}),
            )
            .await?;
        ensure!(
            out["thread"]["id"] == thread && belongs(&out["thread"], dir),
            "unexpected thread"
        );
        Ok(out["thread"].clone())
    }
    pub async fn open(
        &mut self,
        dir: &Path,
        existing: Option<&str>,
        instructions: Option<&str>,
    ) -> Result<String> {
        let mut args = json!({"cwd":dunce::simplified(dir),"sandbox":"workspace-write","approvalPolicy":"untrusted","approvalsReviewer":"user"});
        if let Some(instructions) = instructions {
            args["developerInstructions"] = instructions.into();
        }
        let action = if let Some(id) = existing {
            let thread = self.read_thread(dir, id).await?;
            if thread["status"]["type"] == "active"
                || thread["turns"]
                    .as_array()
                    .is_some_and(|turns| turns.iter().any(|turn| turn["status"] == "inProgress"))
            {
                return Err(Occupied.into());
            }
            args["threadId"] = id.into();
            "thread/resume"
        } else {
            "thread/start"
        };
        let out = self.request(action, args).await?;
        ensure!(belongs(&out["thread"], dir), "incorrect runtime directory");
        ensure!(
            out["approvalPolicy"] == "untrusted"
                && out["approvalsReviewer"] == "user"
                && matches!(
                    out["sandbox"]["type"].as_str(),
                    Some("workspaceWrite" | "readOnly")
                )
                && out["sandbox"]["networkAccess"] != true,
            "unexpected execution policy"
        );
        let id = out["thread"]["id"]
            .as_str()
            .context("no thread")?
            .to_owned();
        ensure!(
            existing.is_none_or(|expected| expected == id),
            "thread changed"
        );
        Ok(id)
    }
    pub async fn run(&mut self, thread: &str, text: &str) -> Result<String> {
        let out = self
            .request(
                "turn/start",
                json!({"threadId":thread,"input":[{"type":"text","text":text}]}),
            )
            .await?;
        Ok(out["turn"]["id"].as_str().context("no turn")?.to_owned())
    }
    pub async fn steer(&mut self, thread: &str, turn: &str, text: &str) -> Result<()> {
        let out=self.request("turn/steer",json!({"threadId":thread,"expectedTurnId":turn,"input":[{"type":"text","text":text}]})).await?;
        ensure!(out["turnId"] == turn, "unexpected turn");
        Ok(())
    }
    pub async fn interrupt(&mut self, thread: &str, turn: &str) -> Result<()> {
        self.request("turn/interrupt", json!({"threadId":thread,"turnId":turn}))
            .await?;
        Ok(())
    }
}
pub fn belongs(t: &Value, dir: &Path) -> bool {
    let Some(folder) = t["cwd"].as_str() else {
        return false;
    };
    std::fs::canonicalize(folder)
        .is_ok_and(|p| std::fs::canonicalize(dir).is_ok_and(|allowed| p == allowed))
}
