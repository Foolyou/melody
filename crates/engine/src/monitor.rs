use crate::{
    domain::State,
    link::{Client, Link, Reply, Request},
    sdk::Sdk,
    security::Device,
    station::Station,
    store::{atomic_write, protect},
    transport::{now, random},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

const MAX_SECONDS: u64 = 900;

#[derive(Clone, Serialize, Deserialize)]
pub enum Operation {
    Grant {
        session: String,
        recipient: String,
        until: u64,
        epoch: u64,
    },
    Read,
    Revoke,
}

pub(crate) struct Lease {
    actor: String,
    issuer: String,
    session: String,
    epoch: u64,
    until: u64,
    deadline: Instant,
}
impl Station {
    pub(crate) fn observe(&mut self, actor: &str, op: Operation, at: u64) -> Result<Reply> {
        let v = &self.ledger.view;
        match op {
            Operation::Grant {
                session,
                recipient,
                until,
                epoch,
            } => {
                let issuer = v.grant(actor, at)?;
                ensure!(
                    self.online
                        && issuer.admin()
                        && epoch == v.epoch
                        && until <= issuer.until
                        && until > at
                        && until - at <= MAX_SECONDS
                        && recipient.len() == 43
                        && !v.devices.contains_key(&recipient)
                        && v.sessions.contains_key(&session),
                    "operation not allowed"
                );
                self.monitor = Some(Lease {
                    actor: recipient,
                    issuer: actor.into(),
                    session,
                    epoch,
                    until,
                    deadline: Instant::now() + Duration::from_secs(until - at),
                });
                Ok(Reply::Ok)
            }
            Operation::Read => {
                let lease = self.monitor.as_ref().context("monitor unavailable")?;
                ensure!(
                    lease.actor == actor
                        && lease.until > at
                        && lease.deadline > Instant::now()
                        && lease.epoch == v.epoch
                        && self.online
                        && v.grant(&lease.issuer, at)?.admin(),
                    "monitor unavailable"
                );
                let target = v
                    .sessions
                    .get(&lease.session)
                    .context("monitor unavailable")?;
                Ok(Reply::Observed(target.state, lease.until))
            }
            Operation::Revoke => {
                ensure!(v.grant(actor, at)?.admin(), "operation not allowed");
                self.monitor = None;
                Ok(Reply::Ok)
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Pass {
    seed: [u8; 32],
    link: Link,
    until: u64,
}
impl Drop for Pass {
    fn drop(&mut self) {
        self.seed.zeroize();
    }
}

fn local(mut link: Link) -> Result<Link> {
    ensure!(link.ipc.is_some(), "local instance required");
    link.server = None;
    link.lan = None;
    link.mailbox.clear();
    Ok(link)
}

impl Sdk {
    async fn change_monitor(&self, link: Link, op: Operation) -> Result<()> {
        let mut client = Client::new(link, self.device.clone());
        ensure!(
            matches!(client.call(Request::Monitor(op)).await?, Reply::Ok),
            "operation not allowed"
        );
        Ok(())
    }
    pub async fn grant_monitor(&self, dir: &Path, session: &str, seconds: u64) -> Result<u64> {
        ensure!((1..=MAX_SECONDS).contains(&seconds), "invalid duration");
        let current = self.current()?;
        let at = now();
        let owner = current.view.grant(&self.id(), at)?;
        ensure!(
            owner.admin() && current.view.sessions.contains_key(session),
            "operation not allowed"
        );
        let pass = Pass {
            seed: random(),
            link: local(current.link.clone())?,
            until: owner.until.min(at + seconds),
        };
        let plain = Zeroizing::new(serde_json::to_vec(&pass)?);
        let sealed = protect(&plain, true)?;
        let recipient = Device::from_seed(&pass.seed).public().id();
        self.change_monitor(
            pass.link.clone(),
            Operation::Grant {
                session: session.into(),
                recipient,
                until: pass.until,
                epoch: current.view.epoch,
            },
        )
        .await?;
        if let Err(err) = atomic_write(&dir.join("monitor.sealed"), &sealed) {
            let _ = self
                .change_monitor(pass.link.clone(), Operation::Revoke)
                .await;
            return Err(err);
        }
        Ok(pass.until)
    }
    pub async fn revoke_monitor(&self, dir: &Path) -> Result<()> {
        let link = local(self.current()?.link.clone())?;
        self.change_monitor(link.clone(), Operation::Revoke).await?;
        if let Ok(pass) = open_pass(dir)
            && pass.link.space == link.space
        {
            fs::remove_file(dir.join("monitor.sealed"))?;
        }
        Ok(())
    }
}
fn open_pass(dir: &Path) -> Result<Pass> {
    let file = dir.join("monitor.sealed");
    ensure!(file.metadata()?.len() <= 64 * 1024, "monitor unavailable");
    let plain = protect(&fs::read(file)?, false)?;
    Ok(serde_json::from_slice(&plain)?)
}
pub async fn status(dir: &Path) -> Result<(State, u64)> {
    let pass = open_pass(dir).context("monitor unavailable")?;
    ensure!(pass.until > now(), "monitor unavailable");
    let identity = Arc::new(Device::from_seed(&pass.seed));
    let mut client = Client::new(local(pass.link.clone())?, identity);
    let Reply::Observed(state, until) = client.call(Request::Monitor(Operation::Read)).await?
    else {
        anyhow::bail!("monitor unavailable")
    };
    ensure!(until == pass.until && until > now(), "monitor unavailable");
    Ok((state, until))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Action, Command, id},
        pipe::Pipe,
        replica::Probe,
        station::Setup,
        store::Store,
        transport::Listener,
    };
    use std::sync::Mutex;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn observer_cannot_fetch_history_make_decisions_or_use_the_network() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let client = folder.path().join("client");
        let mut owner = Sdk::create(&client, &id())?;
        let profile = Setup {
            root: folder.path().to_owned(),
            instance: "studio".into(),
            projects: vec![("May".into(), "garden".into())],
            synthetic: true,
            label: "Studio".into(),
            relay: None,
            lan: None,
        };
        let manager = Station::create(
            Store::create(&folder.path().join("manager"), &id())?,
            profile,
            &owner.id(),
        )?;
        let route = manager.route();
        let identity = manager.identity().clone();
        let v = manager.ledger.view.clone();
        let session = v.sessions.keys().next().unwrap().clone();
        owner.trust_local(route.clone(), v.clone())?;
        let shared = Arc::new(Mutex::new(manager));
        let pipe = Pipe::bind(route.ipc.as_ref().unwrap())?;
        let service = Station::local_service(&shared)?;
        let runner = tokio::spawn(pipe.run(String::new(), service));
        assert!(owner.grant_monitor(&client, &session, 901).await.is_err());
        owner.grant_monitor(&client, &session, 120).await?;
        assert_eq!(status(&client).await?.0, State::Idle);
        let pass = open_pass(&client)?;
        assert!(pass.link.lan.is_none() && pass.link.server.is_none());
        let sealed = fs::read(client.join("monitor.sealed"))?;
        assert!(!sealed.windows(32).any(|s| s == pass.seed));
        let key = Arc::new(Device::from_seed(&pass.seed));
        let mut local = Client::new(pass.link.clone(), key.clone());
        for request in [
            Request::Sync(Probe::start(0)),
            Request::Invite {
                proof: id(),
                until: now() + 50,
            },
            Request::Execute(Command::new(
                &v,
                Action::Decide {
                    session: session.clone(),
                    approval: id(),
                    fingerprint: id(),
                    allow: true,
                },
                now(),
            )),
            Request::Monitor(Operation::Revoke),
        ] {
            assert!(matches!(local.call(request).await?, Reply::Denied));
        }
        let listener = Listener::bind(
            "127.0.0.1:0".parse()?,
            &identity,
            Station::service(&shared)?,
        )
        .await?;
        let mut lan = route;
        lan.ipc = None;
        lan.lan = Some(identity.endpoint(listener.address.to_string()));
        let mut other = Client::new(lan, key);
        assert!(matches!(
            other.call(Request::Monitor(Operation::Read)).await?,
            Reply::Denied
        ));
        assert!(matches!(
            local.call(Request::Monitor(Operation::Read)).await?,
            Reply::Observed(..)
        ));
        shared.lock().unwrap().ledger.view.epoch += 1;
        assert!(matches!(
            local.call(Request::Monitor(Operation::Read)).await?,
            Reply::Denied
        ));
        owner.revoke_monitor(&client).await?;
        assert!(status(&client).await.is_err());
        runner.abort();
        Ok(())
    }
}
