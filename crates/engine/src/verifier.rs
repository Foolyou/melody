use crate::{domain::*, transport::now};
#[cfg(windows)]
use crate::{
    link::{Client, Link, Reply, Request, WorkerRequest},
    sdk::Sdk,
    security::Device,
    store::Store,
    transport::random,
    workstation::Instance,
};
use anyhow::{Context, Result, ensure};
#[cfg(windows)]
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    sync::Arc,
};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
#[cfg(windows)]
use tokio::time::sleep;
use tokio::{io::AsyncReadExt, process::Command, time::timeout};
#[cfg(windows)]
use zeroize::Zeroize;
use zeroize::Zeroizing;

fn git() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    return Some(PathBuf::from("/usr/bin/git"))
        .filter(|p| p.is_file())
        .context("Git is unavailable");
    #[cfg(windows)]
    std::env::split_paths(&std::env::var_os("PATH").context("Git is unavailable")?)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("git.exe"))
        .find(|p| p.is_file())
        .context("Git is unavailable")
}

pub fn installed() -> bool {
    git().is_ok()
}
async fn query(dir: &Path, args: &[&str], limit: u64) -> Result<Vec<u8>> {
    let git = git()?;
    ensure!(dir.is_dir() && !git.starts_with(dir), "invalid checkout");
    let mut cmd = Command::new(git);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    cmd.current_dir(dir)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .args([
            "--no-pager",
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.allow=never",
            "-c",
            &format!("core.hooksPath={null}"),
            "-c",
            "log.showSignature=false",
        ])
        .args(args);
    for (name, _) in std::env::vars_os() {
        let key = name.to_string_lossy();
        if key.to_ascii_uppercase().starts_with("GIT_")
            || key.to_ascii_uppercase().starts_with("SSH_")
        {
            cmd.env_remove(name);
        }
    }
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null)
        .env_remove("CREDENTIALS_DIRECTORY")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "");
    timeout(Duration::from_secs(4), async {
        let mut child = cmd.spawn()?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .context("missing stream")?
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .await?;
        ensure!(
            bytes.len() as u64 <= limit && child.wait().await?.success(),
            "Git query failed"
        );
        Ok(bytes)
    })
    .await?
}
pub async fn head(dir: &Path) -> Result<String> {
    let root = query(dir, &["rev-parse", "--show-toplevel"], 32768).await?;
    let root = PathBuf::from(std::str::from_utf8(&root)?.trim_end());
    ensure!(
        root.canonicalize()? == dir.canonicalize()?,
        "expected checkout root"
    );
    let bytes = query(dir, &["rev-parse", "--verify", "HEAD^{commit}"], 80).await?;
    let id = std::str::from_utf8(&bytes)?.trim().to_string();
    ensure!(valid_commit(&id), "invalid commit");
    Ok(id)
}
pub async fn available(dir: &Path, task: &Assignment) -> bool {
    valid_commit(&task.commit) && head(dir).await.is_ok_and(|commit| commit == task.commit)
}

fn classify(check: Check, content: &[u8]) -> Finding {
    let Ok(text) = std::str::from_utf8(content) else {
        return Finding::Invalid;
    };
    if text.trim().is_empty() {
        return Finding::Empty;
    }
    if text.contains('\0') {
        return Finding::Invalid;
    }
    let valid = match check {
        Check::Readme => true,
        Check::Manifest => text.parse::<toml::Table>().is_ok_and(|doc| {
            doc.get("package")
                .is_some_and(|v| v.get("name").is_some_and(toml::Value::is_str))
                || doc.get("workspace").is_some_and(toml::Value::is_table)
        }),
        Check::Lockfile => text.parse::<toml::Table>().is_ok_and(|doc| {
            doc.get("package")
                .and_then(toml::Value::as_array)
                .is_some_and(|packages| {
                    !packages.is_empty()
                        && packages.iter().all(|entry| {
                            ["name", "version"]
                                .iter()
                                .all(|k| entry.get(*k).is_some_and(toml::Value::is_str))
                        })
                })
        }),
    };
    if valid {
        Finding::Pass
    } else {
        Finding::Invalid
    }
}
async fn inspect(dir: &Path, task: &Assignment) -> Result<(Finding, Option<String>)> {
    ensure!(available(dir, task).await, "checkout changed");
    let entry = query(
        dir,
        &["ls-tree", "-z", &task.commit, "--", task.check.path()],
        256,
    )
    .await?;
    if entry.is_empty() {
        return Ok((Finding::Missing, None));
    }
    let item = std::str::from_utf8(&entry)?.trim_end_matches('\0');
    let (metadata, path) = item.split_once('\t').context("missing file entry")?;
    let fields = metadata.split_whitespace().collect::<Vec<_>>();
    ensure!(
        path == task.check.path() && fields.len() == 3 && valid_commit(fields[2]),
        "unexpected tree entry"
    );
    let blob = fields[2];
    if !matches!(fields[0], "100644" | "100755") || fields[1] != "blob" {
        return Ok((Finding::Invalid, Some(blob.into())));
    }
    let data = Zeroizing::new(query(dir, &["cat-file", "blob", blob], 2 * 1024 * 1024).await?);
    Ok((classify(task.check, &data), Some(blob.into())))
}
pub async fn verify(dir: &Path, task: Assignment) -> Evidence {
    let (finding, blob) = inspect(dir, &task)
        .await
        .unwrap_or((Finding::Inconclusive, None));
    Evidence {
        task,
        finding,
        blob,
        finished: now(),
    }
}

#[cfg(windows)]
#[derive(Serialize, Deserialize)]
pub(crate) struct Worker {
    link: Link,
    instance: String,
    permit: Permit,
    checkouts: Map<String, PathBuf>,
    seed: [u8; 32],
}
#[cfg(windows)]
impl Drop for Worker {
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}
#[cfg(windows)]
impl Instance {
    pub async fn enroll_verifier(
        &self,
        sdk: &mut Sdk,
        checkouts: Map<String, PathBuf>,
        checks: Set<Check>,
    ) -> Result<String> {
        sdk.sync(true).await?;
        let cache = sdk.current()?;
        let view = &cache.view;
        ensure!(
            view.grant(&sdk.id(), now())?.admin() && cache.link.ipc.is_some(),
            "local owner required"
        );
        ensure!(
            !self.dir("manager").exists(),
            "instance already provisioned"
        );
        let mut roots = Map::new();
        for (key, dir) in checkouts {
            let project = view.projects.get(&key).context("project not authorized")?;
            let dir = dunce::canonicalize(dir)?;
            let main = dunce::canonicalize(&project.directory)?;
            ensure!(
                !dir.starts_with(&main)
                    && !main.starts_with(&dir)
                    && !dir.starts_with(&self.root)
                    && !self.root.starts_with(&dir),
                "use an independent checkout"
            );
            head(&dir).await?;
            roots.insert(key, dir);
        }
        let seed = Zeroizing::new(random());
        let permit = Permit {
            node: Device::from_seed(&seed).public().id(),
            name: self.name.clone(),
            projects: roots.keys().cloned().collect(),
            checks,
            until: now() + 30 * 86400,
        };
        permit.validate(view, now())?;
        let mut link = cache.link.clone();
        link.server = None;
        link.lan = None;
        link.mailbox.clear();
        let worker = Worker {
            link,
            instance: self.name.clone(),
            permit: permit.clone(),
            checkouts: roots,
            seed: *seed,
        };
        {
            let store = Store::service(&self.dir("manager"), true)?;
            store.set("worker", &worker)?;
        }
        let record = sdk.execute(Action::Register { permit }).await?;
        Ok(record.object)
    }
}

#[cfg(windows)]
#[derive(Serialize, Deserialize)]
enum LocalRun {
    Starting(Assignment),
    Completed(Evidence),
}
#[cfg(windows)]
impl Worker {
    fn accepts(&self, task: &Assignment) -> bool {
        self.link.space == task.space
            && task.node == self.permit.node
            && task.job.len() == 22
            && valid_commit(&task.commit)
            && self.permit.allows(&task.project, task.check, now())
            && self.checkouts.contains_key(&task.project)
    }
    pub(crate) async fn run(self, store: Store, instance: &str) -> Result<()> {
        let id = Arc::new(Device::from_seed(&self.seed));
        ensure!(
            instance == self.instance
                && self.permit.node == id.public().id()
                && self.link.ipc.is_some(),
            "worker identity changed"
        );
        let mut client = Client::new(self.link.clone(), id);
        let mut backoff = 350;
        loop {
            match Box::pin(self.tick(&mut client, &store)).await {
                Ok(true) => backoff = 50,
                Ok(false) => backoff = 900,
                Err(_) => {
                    client.disconnect();
                    backoff = (backoff * 2).min(3500);
                }
            }
            sleep(Duration::from_millis(backoff)).await;
        }
    }

    async fn tick(&self, client: &mut Client, store: &Store) -> Result<bool> {
        let installed = git().is_ok() && self.permit.until > now();
        let active = store.get::<String>("active")?;
        let next = client
            .call(Request::Worker(WorkerRequest::Poll {
                installed,
                active: active.clone(),
            }))
            .await?;
        ensure!(!matches!(next, Reply::Denied), "worker unavailable");
        if let Some(job) = active {
            let key = format!("run/{job}");
            let Some(run) = store.get::<LocalRun>(&key)? else {
                anyhow::bail!("worker journal incomplete")
            };
            let result = match run {
                LocalRun::Starting(task) => Evidence {
                    task,
                    finding: Finding::Inconclusive,
                    blob: None,
                    finished: now(),
                },
                LocalRun::Completed(result) => result,
            };
            ensure!(
                result.task.job == job && self.accepts(&result.task),
                "invalid pending report"
            );
            let response = client
                .call(Request::Worker(WorkerRequest::Report(result)))
                .await?;
            ensure!(
                matches!(response, Reply::Ok | Reply::Denied),
                "report not acknowledged"
            );
            store.clear("active")?;
            return Ok(true);
        }
        let Reply::Offer(task) = next else {
            return Ok(false);
        };
        ensure!(installed && self.accepts(&task), "out of scope");
        let path = &self.checkouts[&task.project];
        let key = format!("run/{}", task.job);
        if let Some(run) = store.get::<LocalRun>(&key)? {
            match run {
                LocalRun::Completed(result) if result.task == task => {
                    client
                        .call(Request::Worker(WorkerRequest::Report(result)))
                        .await?;
                }
                _ => {
                    client
                        .call(Request::Worker(WorkerRequest::Unavailable(task)))
                        .await?;
                }
            }
            return Ok(false);
        }
        if !available(path, &task).await {
            client
                .call(Request::Worker(WorkerRequest::Unavailable(task)))
                .await?;
            return Ok(false);
        }
        let ok = client
            .call(Request::Worker(WorkerRequest::Start(task.clone())))
            .await?;
        ensure!(
            matches!(ok, Reply::Ok) && self.accepts(&task),
            "start not confirmed"
        );
        store.transaction(|tx| {
            tx.set(&key, &LocalRun::Starting(task.clone()))?;
            tx.set("active", &task.job)
        })?;
        let result = verify(path, task).await;
        store.set(&key, &LocalRun::Completed(result))?;
        Ok(true)
    }
}
