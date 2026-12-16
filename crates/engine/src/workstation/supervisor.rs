use super::Instance;
use crate::transport::{Frame, Op, now};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    Started,
    Exited,
    Stopped,
    Retry,
    Limit,
}

#[derive(Serialize, Deserialize)]
pub struct ServiceEvent {
    at: u64,
    event: Event,
}

impl Instance {
    pub(super) fn initialized(&self, role: &str) -> Result<()> {
        let key = match role {
            "server" => "listener.key",
            "manager" => "service.key",
            _ => anyhow::bail!("unsupported role"),
        };
        ensure!(
            self.dir(role).join(key).is_file(),
            "instance not initialized"
        );
        Ok(())
    }
    pub fn logs(&self, role: &str) -> Result<VecDeque<ServiceEvent>> {
        self.initialized(role)?;
        let file = self.dir(role).join("lifecycle.json");
        if !file.try_exists()? {
            return Ok(VecDeque::new());
        }
        ensure!(file.metadata()?.len() <= 16384, "invalid service log");
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    }
    fn record(&self, role: &str, event: Event) {
        let mut log = self.logs(role).unwrap_or_default();
        log.push_back(ServiceEvent { at: now(), event });
        while log.len() > 48 {
            log.pop_front();
        }
        if let Ok(bytes) = serde_json::to_vec(&log) {
            let _ = crate::store::atomic_write(&self.dir(role).join("lifecycle.json"), &bytes);
        }
    }
    pub async fn managed(&self, role: &str) -> bool {
        self.ping(&format!("guard-{role}")).await
    }
    async fn signal(&self, role: &str) -> Result<()> {
        crate::pipe::call(&self.control(role), Frame::new(Op::Direct, "stop")).await?;
        Ok(())
    }
    pub async fn stop(&self, role: &str) -> Result<()> {
        if self.managed(role).await {
            self.signal(&format!("guard-{role}")).await?;
        } else if self.ping(role).await {
            self.signal(role).await?;
        } else {
            return Ok(());
        }
        for _ in 0..80 {
            sleep(Duration::from_millis(100)).await;
            if !self.managed(role).await && !self.ping(role).await {
                sleep(Duration::from_millis(250)).await;
                if !self.managed(role).await && !self.ping(role).await {
                    return Ok(());
                }
            }
        }
        anyhow::bail!("service still running")
    }
    pub async fn start(&self, role: &str) -> Result<()> {
        self.initialized(role)?;
        if self.ping(role).await {
            return Ok(());
        }
        if !self.managed(role).await {
            super::spawn_detached(&Self::executable()?, self.args(role, "supervise")?)?;
        }
        for _ in 0..75 {
            sleep(Duration::from_millis(100)).await;
            if self.ping(role).await {
                return Ok(());
            }
        }
        anyhow::bail!("service did not start")
    }
    pub async fn supervise(&self, role: &str) -> Result<()> {
        unsafe {
            windows_sys::Win32::System::Console::FreeConsole();
        }
        self.initialized(role)?;
        if self.ping(role).await {
            return Ok(());
        }
        let scope = format!("guard-{role}");
        let control = self.watch(&scope);
        tokio::pin!(control);
        let mut failures = VecDeque::new();
        loop {
            let mut child = tokio::select! {
                biased;
                result=&mut control=>return result,
                _=std::future::ready(())=>{
                    Command::new(Self::executable()?)
                        .args(self.args(role,"run")?)
                        .creation_flags(0x08000000)
                        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                        .kill_on_drop(true).spawn()?
                },
            };
            self.record(role, Event::Started);
            let status = tokio::select! {
                result=&mut control=>{
                    let _=timeout(Duration::from_secs(5),async {
                        loop{
                            if child.try_wait()?.is_some()||self.signal(role).await.is_ok(){break;}
                            sleep(Duration::from_millis(80)).await;
                        }
                        child.wait().await
                    }).await;
                    if child.try_wait()?.is_none(){child.kill().await?;}
                    self.record(role,Event::Stopped);
                    return result;
                },
                exit=child.wait()=>exit?,
            };
            self.record(role, Event::Exited);
            if status.success() {
                return Ok(());
            }
            let current = Instant::now();
            failures.retain(|t| current.duration_since(*t) < Duration::from_secs(60));
            if failures.len() >= 4 {
                self.record(role, Event::Limit);
                anyhow::bail!("restart limit reached");
            }
            let delay = Duration::from_millis(250 << failures.len());
            failures.push_back(current);
            self.record(role, Event::Retry);
            tokio::select! {
                result=&mut control=>{self.record(role,Event::Stopped);return result;},
                _=sleep(delay)=>{}
            }
            if self.ping(role).await {
                return Ok(());
            }
        }
    }
}
