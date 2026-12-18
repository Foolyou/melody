use crate::{
    domain::{Grant, State, View, id},
    link::{Client, Link, Reply, Request},
    replica::{Probe, Update},
    sdk::Sdk,
    security::{Device, DualSignature, Public, Recovery, derive, lock, unlock},
    station::{Shared, Station},
    transport::{Channel, Frame, Mode, Op, b64, digest, now, random},
};
use anyhow::{Context, Result, ensure};
use prost::Message;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    sync::{Arc, MutexGuard},
};
use zeroize::{Zeroize, Zeroizing};

const ARCHIVE: &str = "melody/backup/2";
const HEAD: &str = "melody/recovery/witness/1";
const ROTATE: &str = "melody/recovery/successor/1";
const CARD: &[u8] = b"melody/recovery/card/1";
const CHUNK: usize = 1024 * 1024;
const MAX_CHUNKS: usize = 96;

fn control_key(seed: &Recovery, space: &str) -> Device {
    Device::from_seed(&derive(
        &*seed.root_seed(),
        format!("control/{space}").as_bytes(),
    ))
}
fn vault_key(seed: &Recovery, space: &str) -> Device {
    Device::from_seed(&seed.backup_key(space))
}
#[derive(prost::Message, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[prost(skip_debug)]
pub struct Keys {
    #[prost(message, required, tag = "1")]
    control: Public,
    #[prost(message, required, tag = "2")]
    vault: Public,
}
impl Keys {
    fn from(seed: &Recovery, space: &str) -> Self {
        Self {
            control: control_key(seed, space).public().clone(),
            vault: vault_key(seed, space).public().clone(),
        }
    }
}
#[derive(prost::Message, Clone, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Enrollment {
    #[prost(message, required, tag = "1")]
    keys: Keys,
    #[prost(string, required, tag = "2")]
    manager: String,
    #[prost(string, required, tag = "3")]
    space: String,
    #[prost(string, required, tag = "4")]
    owner: String,
    #[prost(message, required, tag = "5")]
    signature: DualSignature,
}
impl Enrollment {
    fn new(seed: &Recovery, link: &Link, device: &str) -> Result<Self> {
        let keys = Keys::from(seed, &link.space);
        let manager = link.peer.id();
        let body = serde_json::to_vec(&(&manager, &link.space, device, &keys))?;
        let signature = control_key(seed, &link.space).sign("melody/recovery/register/1", &body);
        Ok(Self {
            keys,
            manager,
            space: link.space.clone(),
            owner: device.into(),
            signature,
        })
    }
    fn verify(&self, manager: &Device, space: &str, owner: &str) -> Result<()> {
        ensure!(
            self.manager == manager.public().id()
                && self.space == space
                && self.owner == owner
                && self.keys.control != self.keys.vault
                && self.keys.control.id() != owner
                && self.keys.vault.id() != owner,
            "invalid recovery binding"
        );
        let body = serde_json::to_vec(&(&self.manager, space, owner, &self.keys))?;
        self.keys
            .control
            .verify("melody/recovery/register/1", &body, &self.signature)?;
        manager.seal(
            self.keys.vault.encryption_key(),
            "melody/recovery/probe/1",
            &[],
        )?;
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Authority {
    owner: String,
    keys: Keys,
    generation: u64,
    retired: BTreeSet<String>,
    latest: Option<Published>,
    garbage: Vec<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Published {
    mark: String,
    segments: Vec<String>,
    content: String,
    epoch: u64,
    revision: u64,
    time: u64,
}
#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
pub struct Witness {
    #[prost(string, tag = "1")]
    space: String,
    #[prost(string, tag = "2")]
    issuer: String,
    #[prost(string, tag = "3")]
    custodian: String,
    #[prost(string, tag = "4")]
    control: String,
    #[prost(uint64, tag = "5")]
    epoch: u64,
    #[prost(uint64, tag = "6")]
    generation: u64,
    #[prost(string, tag = "7")]
    challenge: String,
    #[prost(string, tag = "8")]
    mark: String,
    #[prost(uint64, tag = "9")]
    revision: u64,
    #[prost(uint64, tag = "10")]
    expires: u64,
}
#[derive(prost::Message, Clone, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Evidence {
    #[prost(message, required, tag = "1")]
    state: Witness,
    #[prost(message, required, tag = "2")]
    signature: DualSignature,
}
impl Evidence {
    fn verify(&self, link: &Link, actor: &str, challenge: &str) -> Result<()> {
        let s = &self.state;
        link.peer
            .verify(HEAD, &s.encode_to_vec(), &self.signature)
            .context("untrusted checkpoint")?;
        ensure!(
            s.space == link.space
                && s.issuer == link.peer.id()
                && s.control == actor
                && s.challenge == challenge
                && (now()..=now() + 90).contains(&s.expires)
                && s.generation > 0,
            "untrusted checkpoint"
        );
        Ok(())
    }
}
#[derive(prost::Message, Clone, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Claim {
    #[prost(message, required, tag = "1")]
    proof: Evidence,
    #[prost(message, required, tag = "2")]
    successor: Enrollment,
    #[prost(message, required, tag = "3")]
    device: Public,
    #[prost(message, required, tag = "4")]
    signature: DualSignature,
}
impl Claim {
    fn bytes(proof: &Evidence, next: &Enrollment) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(proof.state.encode_to_vec(), next))?)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Change {
    Enroll(Box<Enrollment>),
    Challenge(String),
    Rotate(Box<Claim>),
    Backup,
}

impl Station {
    pub(crate) fn recovery(&mut self, actor: &str, change: Change) -> Result<Reply> {
        ensure!(self.online, "server confirmation unavailable");
        let space = self.ledger.view.id.clone();
        match change {
            Change::Enroll(binding) => {
                ensure!(
                    self.setup().relay.is_some()
                        && self.founder() == actor
                        && self.ledger.view.grant(actor, now())?.admin(),
                    "not a personal space"
                );
                binding.verify(&self.id, &space, actor)?;
                if let Some(current) = &self.authority {
                    ensure!(
                        current.keys == binding.keys && current.owner == actor,
                        "recovery already enabled"
                    );
                    return Ok(Reply::Ok);
                }
                let authority = Authority {
                    owner: actor.into(),
                    keys: binding.keys,
                    generation: 1,
                    retired: BTreeSet::new(),
                    latest: None,
                    garbage: vec![],
                };
                let mut ledger = self.ledger.clone();
                ledger.view.protected = true;
                ledger.view.revision += 1;
                self.store.transaction(|db| {
                    db.set("recovery", &authority)?;
                    db.set_book("ledger", &ledger)
                })?;
                self.ledger = ledger;
                self.authority = Some(authority);
                Ok(Reply::Ok)
            }
            Change::Challenge(challenge) => {
                let authority = self.authority.as_ref().context("recovery unavailable")?;
                ensure!(
                    actor == authority.keys.control.id() && challenge.len() == 22,
                    "recovery unavailable"
                );
                let view = &self.ledger.view;
                let latest = current(authority, view)?;
                let state = Witness {
                    space,
                    issuer: self.id.public().id(),
                    custodian: authority.owner.clone(),
                    control: actor.into(),
                    epoch: view.epoch,
                    generation: authority.generation,
                    challenge,
                    mark: latest.map(|p| p.mark.clone()).unwrap_or_default(),
                    revision: latest.map_or(0, |p| p.revision),
                    expires: now() + 75,
                };
                let signature = self.id.sign(HEAD, &state.encode_to_vec());
                Ok(Reply::Witness(Box::new(Evidence { state, signature })))
            }
            Change::Rotate(claim) => {
                let mut authority = self.authority.clone().context("recovery unavailable")?;
                ensure!(actor == authority.keys.control.id(), "recovery unavailable");
                let state = &claim.proof.state;
                claim.proof.verify(&self.route(), actor, &state.challenge)?;
                let view = &self.ledger.view;
                let latest = current(&authority, view)?;
                ensure!(
                    state.epoch == view.epoch
                        && state.generation == authority.generation
                        && state.custodian == authority.owner
                        && state.mark == latest.map_or("", |p| p.mark.as_str()),
                    "untrusted checkpoint"
                );
                let next_id = claim.device.id();
                ensure!(
                    !view.devices.contains_key(&next_id)
                        && !view.nodes.contains_key(&next_id)
                        && next_id != actor
                        && next_id != authority.owner,
                    "new device required"
                );
                claim.successor.verify(&self.id, &space, &next_id)?;
                claim.device.verify(
                    ROTATE,
                    &Claim::bytes(&claim.proof, &claim.successor)?,
                    &claim.signature,
                )?;
                authority.retired.insert(actor.into());
                authority.retired.insert(authority.keys.vault.id());
                authority.retired.extend(view.devices.keys().cloned());
                ensure!(
                    !authority
                        .retired
                        .contains(&claim.successor.keys.control.id())
                        && !authority.retired.contains(&claim.successor.keys.vault.id())
                        && !authority.retired.contains(&next_id),
                    "fresh credentials required"
                );
                authority.generation += 1;
                authority.keys = claim.successor.keys;
                authority.owner.clone_from(&next_id);
                if let Some(old) = authority.latest.take() {
                    authority.garbage.extend(old.segments);
                    authority.garbage.push(old.mark);
                }
                let mut ledger = self.ledger.clone();
                ledger.pending.clear();
                let v = &mut ledger.view;
                v.epoch += 1;
                v.revision += 1;
                v.protected_at = 0;
                v.devices.clear();
                v.devices.insert(
                    next_id.clone(),
                    Grant::owner(next_id, "Recovered device".into()),
                );
                for permit in v.verifiers.values_mut() {
                    permit.until = 0;
                }
                v.expire_workers(now());
                v.recover_uncertain(now());
                for job in v.jobs.values_mut() {
                    if job.state == State::Queued {
                        job.state = State::Blocked;
                        job.reason = "authorization rotated".into();
                    }
                }
                for s in v.sessions.values_mut() {
                    if s.state.busy() || s.approval.is_some() {
                        s.state = State::Unconfirmed;
                    }
                    s.approval = None;
                    s.turn = None;
                }
                self.store.transaction(|db| {
                    db.set("recovery", &authority)?;
                    db.set_book("ledger", &ledger)
                })?;
                self.authority = Some(authority);
                self.ledger = ledger;
                self.invalidate();
                Ok(Reply::Ok)
            }
            Change::Backup => anyhow::bail!("online backup required"),
        }
    }
}

#[derive(Clone, PartialEq, Message)]
struct Manifest {
    #[prost(string, tag = "1")]
    space: String,
    #[prost(uint64, tag = "2")]
    epoch: u64,
    #[prost(uint64, tag = "3")]
    revision: u64,
    #[prost(string, tag = "4")]
    digest: String,
    #[prost(bytes = "vec", tag = "5")]
    secret: Vec<u8>,
    #[prost(string, repeated, tag = "6")]
    segments: Vec<String>,
    #[prost(uint64, tag = "7")]
    generation: u64,
}
impl Drop for Manifest {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}
#[derive(Serialize, Deserialize)]
struct Backup {
    view: View,
    events: Vec<crate::station::Event>,
}
fn history(v: &View) -> View {
    let mut view = v.clone();
    view.devices.clear();
    view.verifiers.clear();
    view.jobs.clear();
    view.protected_at = 0;
    view.revision = 0;
    for p in view.projects.values_mut() {
        p.directory.clear();
    }
    for n in view.nodes.values_mut() {
        n.last_seen = 0;
        n.available = false;
        n.capabilities.clear();
    }
    for s in view.sessions.values_mut() {
        if s.state.busy() {
            s.state = State::Unconfirmed;
        }
        s.current_job = None;
        s.turn = None;
        s.thread = None;
        s.native = false;
        s.approval = None;
    }
    view
}
fn current<'a>(authority: &'a Authority, v: &View) -> Result<Option<&'a Published>> {
    let Some(head) = authority.latest.as_ref().filter(|p| p.epoch == v.epoch) else {
        return Ok(None);
    };
    if head.revision + 1 == v.revision || head.content == b64(crate::replica::hash(&history(v))?) {
        Ok(Some(head))
    } else {
        Ok(None)
    }
}
fn scope(space: &str, epoch: u64, revision: u64, index: usize) -> Vec<u8> {
    format!("melody/archive/2/{space}/{epoch}/{revision}/{index}").into_bytes()
}
#[derive(Debug)]
struct MissingArchive;
impl std::fmt::Display for MissingArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("current archive missing")
    }
}
impl std::error::Error for MissingArchive {}
async fn download(channel: &mut Channel, mark: &str) -> Result<Vec<u8>> {
    let reply = channel.send(Frame::new(Op::Load, mark)).await?;
    if reply.status == 204 && reply.data.is_empty() {
        return Err(MissingArchive.into());
    }
    ensure!(
        reply.status == 200 && !reply.data.is_empty() && digest(&reply.data) == mark,
        "backup missing or altered"
    );
    Ok(reply.data)
}
async fn upload(
    channel: &mut Channel,
    station: &Shared,
    generation: u64,
    epoch: u64,
    bytes: Vec<u8>,
) -> Result<String> {
    let key = digest(&bytes);
    {
        let mut manager = guard(station)?;
        let mut next = manager.authority.clone().context("recovery unavailable")?;
        ensure!(
            manager.online
                && next.generation == generation
                && manager.ledger.view.epoch == epoch
                && manager.ledger.view.grant(&next.owner, now())?.admin(),
            "authorization changed"
        );
        ensure!(
            next.garbage.len() <= MAX_CHUNKS
                && next
                    .latest
                    .as_ref()
                    .is_none_or(|head| head.mark != key && !head.segments.contains(&key)),
            "unreleased backup segments"
        );
        next.garbage.push(key.clone());
        manager.store.set("recovery", &next)?;
        manager.authority = Some(next);
    }
    let mut req = Frame::new(Op::Save, &key);
    req.data = bytes;
    let returned = channel.send(req).await?;
    ensure!(returned.status == 200, "backup not confirmed");
    download(channel, &key).await?;
    Ok(key)
}
fn guard(station: &Shared) -> Result<MutexGuard<'_, Station>> {
    station
        .lock()
        .map_err(|_| anyhow::anyhow!("instance unavailable"))
}
async fn cleanup(station: &Shared, channel: &mut Channel) -> Result<()> {
    let garbage = guard(station)?
        .authority
        .as_ref()
        .context("recovery unavailable")?
        .garbage
        .clone();
    if garbage.is_empty() {
        return Ok(());
    }
    for key in &garbage {
        let receipt = channel.send(Frame::new(Op::Discard, key)).await?;
        ensure!(receipt.status == 200, "backup release not confirmed");
    }
    let mut manager = guard(station)?;
    let mut auth = manager.authority.clone().context("recovery unavailable")?;
    auth.garbage.retain(|key| !garbage.contains(key));
    manager.store.set("recovery", &auth)?;
    manager.authority = Some(auth);
    Ok(())
}
pub(crate) async fn save(station: &Shared, actor: Option<&str>) -> Result<String> {
    let gate = guard(station)?.backup_gate.clone();
    let _guard = gate.lock().await;
    let (endpoint, device, authority, body, revision) = {
        let manager = guard(station)?;
        let v = &manager.ledger.view;
        let authority = manager
            .authority
            .as_ref()
            .context("backup not configured")?;
        if let Some(actor) = actor {
            ensure!(
                v.grant(actor, now())?.admin() && authority.owner == actor,
                "owner required"
            )
        }
        let endpoint = manager.setup().relay.clone().context("no backup server")?;
        ensure!(
            manager.online && v.grant(&authority.owner, now())?.admin(),
            "owner required"
        );
        let latest = current(authority, v)?;
        if actor.is_none()
            && authority.garbage.is_empty()
            && let Some(head) = latest
        {
            return Ok(head.mark.clone());
        }
        let body = if actor.is_none() && latest.is_some() {
            None
        } else {
            let start = v.revision.saturating_sub(500);
            let events = manager.store.after(&v.id, start)?;
            Some(Backup {
                view: history(v),
                events,
            })
        };
        (
            endpoint,
            manager.id.clone(),
            authority.clone(),
            body,
            v.revision,
        )
    };
    let mut channel = Channel::connect(&endpoint, Mode::Auto).await?;
    cleanup(station, &mut channel).await?;
    let Some(body) = body else {
        return Ok(authority.latest.context("backup missing")?.mark);
    };
    let content = b64(crate::replica::hash(&body.view)?);
    let space = body.view.id.clone();
    let epoch = body.view.epoch;
    let plain = Zeroizing::new(serde_json::to_vec(&body)?);
    ensure!(plain.len() <= MAX_CHUNKS * CHUNK, "backup size limit");
    let secret = Zeroizing::new(random::<32>());
    let mut header = Manifest {
        space: space.clone(),
        epoch,
        revision,
        digest: digest(&*plain),
        secret: secret.to_vec(),
        segments: Vec::new(),
        generation: authority.generation,
    };
    for (index, part) in plain.chunks(CHUNK).enumerate() {
        let encrypted = lock(&secret, &scope(&space, epoch, revision, index), part)?;
        header.segments.push(
            upload(
                &mut channel,
                station,
                authority.generation,
                epoch,
                encrypted,
            )
            .await?,
        );
    }
    let sealed = device.seal(
        authority.keys.vault.encryption_key(),
        ARCHIVE,
        &Zeroizing::new(header.encode_to_vec()),
    )?;
    let mark = upload(&mut channel, station, authority.generation, epoch, sealed).await?;
    {
        let mut manager = guard(station)?;
        let mut next = manager.authority.clone().context("recovery unavailable")?;
        ensure!(
            manager.online
                && next.generation == authority.generation
                && manager.ledger.view.epoch == epoch
                && manager.ledger.view.grant(&next.owner, now())?.admin(),
            "authorization changed"
        );
        next.garbage
            .retain(|key| *key != mark && !header.segments.contains(key));
        if let Some(last) = next.latest.take() {
            next.garbage.extend(last.segments);
            next.garbage.push(last.mark);
        }
        let time = now();
        next.latest = Some(Published {
            mark: mark.clone(),
            segments: std::mem::take(&mut header.segments),
            content,
            epoch,
            revision,
            time,
        });
        let mut ledger = manager.ledger.clone();
        ledger.view.protected_at = time;
        ledger.view.revision += 1;
        manager.store.transaction(|db| {
            db.set("recovery", &next)?;
            db.set_book("ledger", &ledger)
        })?;
        manager.ledger = ledger;
        manager.authority = Some(next);
    }
    let _ = cleanup(station, &mut channel).await;
    Ok(mark)
}
#[cfg(any(windows, target_os = "linux"))]
pub(crate) async fn periodic(station: Shared) {
    loop {
        if guard(&station).is_ok_and(|m| m.authority.is_some()) {
            let _ = Box::pin(save(&station, None)).await;
        }
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
    }
}
async fn read_archive(link: &Link, seed: &Recovery, head: &Witness) -> Result<View> {
    let endpoint = link.server.as_ref().context("no backup server")?;
    let mut channel = Channel::connect(endpoint, Mode::Auto).await?;
    let bytes = download(&mut channel, &head.mark).await?;
    let vault = vault_key(seed, &link.space);
    let (issuer, raw) = vault.open(ARCHIVE, &bytes)?;
    ensure!(issuer == link.peer, "manager identity mismatch");
    let header = Manifest::decode(raw.as_slice())?;
    ensure!(
        header.space == link.space
            && header.epoch == head.epoch
            && header.revision == head.revision
            && header.generation == head.generation
            && !header.segments.is_empty()
            && header.segments.len() <= MAX_CHUNKS,
        "untrusted checkpoint"
    );
    let key = Zeroizing::new(<[u8; 32]>::try_from(header.secret.as_slice())?);
    let mut data = Zeroizing::new(Vec::new());
    for (index, part) in header.segments.iter().enumerate() {
        let blob = download(&mut channel, part).await?;
        ensure!(blob.len() <= CHUNK + 64, "invalid segment");
        data.extend_from_slice(&unlock(
            &key,
            &scope(&link.space, header.epoch, header.revision, index),
            &blob,
        )?);
    }
    ensure!(
        now() <= head.expires && digest(&*data) == header.digest,
        "untrusted checkpoint"
    );
    let mut archive: Backup = serde_json::from_slice(&data)?;
    ensure!(
        archive.view.id == link.space
            && archive.view.epoch == head.epoch
            && archive.view.devices.is_empty()
            && archive.view.jobs.is_empty()
            && archive.view.verifiers.is_empty()
            && archive
                .view
                .sessions
                .values()
                .all(|s| s.approval.is_none() && s.turn.is_none() && s.current_job.is_none()),
        "invalid archive"
    );
    archive.view.revision = head.revision;
    Ok(archive.view)
}

async fn witness(link: &Link, seed: &Recovery) -> Result<(Client, Evidence)> {
    let identity = Arc::new(control_key(seed, &link.space));
    let actor = identity.public().id();
    let mut client = Client::new(link.clone(), identity);
    let nonce = id();
    let Reply::Witness(proof) = client
        .call(Request::Recovery(Box::new(Change::Challenge(
            nonce.clone(),
        ))))
        .await?
    else {
        anyhow::bail!("recovery unavailable");
    };
    proof.verify(link, &actor, &nonce)?;
    Ok((client, *proof))
}

pub fn seal_card(link: &Link, seed: &Recovery) -> Result<Zeroizing<Vec<u8>>> {
    let mut route = link.clone();
    route.ipc = None;
    let raw = Zeroizing::new(serde_json::to_vec(&route)?);
    Ok(Zeroizing::new(lock(
        &derive(&*seed.root_seed(), CARD),
        CARD,
        &raw,
    )?))
}
pub fn open_card(card: &[u8], seed: &Recovery) -> Result<Link> {
    ensure!(card.len() <= 128 * 1024, "invalid recovery card");
    let raw = unlock(&derive(&*seed.root_seed(), CARD), CARD, card)?;
    let link: Link = serde_json::from_slice(&raw)?;
    ensure!(
        link.ipc.is_none() && link.space.len() == 22 && link.mailbox.len() == 43,
        "invalid recovery card"
    );
    link.server.as_ref().context("server missing")?.validate()?;
    if let Some(lan) = &link.lan {
        lan.validate()?;
    }
    Ok(link)
}
impl Sdk {
    pub async fn configure_backup(&mut self, seed: &Recovery) -> Result<String> {
        let owner = self.id();
        let view = &self.current()?.view;
        ensure!(view.grant(&owner, now())?.admin(), "owner required");
        let binding = Enrollment::new(seed, &self.current()?.link, &owner)?;
        let answer = self
            .connection()?
            .call(Request::Recovery(Box::new(Change::Enroll(Box::new(
                binding,
            )))))
            .await?;
        ensure!(matches!(answer, Reply::Ok), "recovery enrollment rejected");
        self.backup().await
    }
    pub async fn backup(&mut self) -> Result<String> {
        let response = self
            .connection()?
            .call(Request::Recovery(Box::new(Change::Backup)))
            .await?;
        let Reply::BackedUp(mark) = response else {
            anyhow::bail!("backup not confirmed")
        };
        ensure!(mark.len() == 43, "untrusted checkpoint");
        self.sync(false).await?;
        Ok(mark)
    }
    pub async fn restore_snapshot(link: &Link, recovery: &Recovery, mark: &str) -> Result<View> {
        let (_, proof) = witness(link, recovery).await?;
        ensure!(
            mark.len() == 43 && proof.state.mark == mark,
            "untrusted checkpoint"
        );
        read_archive(link, recovery, &proof.state).await
    }
    pub async fn recover(
        &mut self,
        link: Link,
        prior: &Recovery,
        next: &Recovery,
        allow_missing: bool,
    ) -> Result<bool> {
        ensure!(
            !self.book.spaces.contains_key(&link.space),
            "already joined"
        );
        let (mut root, proof) = witness(&link, prior).await?;
        let backed_up = if !proof.state.mark.is_empty() {
            let archived = read_archive(&link, prior, &proof.state).await;
            if let Err(error) = archived {
                if !allow_missing || !error.is::<MissingArchive>() {
                    return Err(error);
                }
                false
            } else {
                true
            }
        } else {
            ensure!(allow_missing, "current archive missing");
            false
        };
        let successor = Enrollment::new(next, &link, &self.id())?;
        ensure!(
            proof.state.control != successor.keys.control.id(),
            "fresh credentials required"
        );
        let device = self.device.public().clone();
        let signature = self.device.sign(ROTATE, &Claim::bytes(&proof, &successor)?);
        let prior_epoch = proof.state.epoch;
        let claim = Claim {
            proof,
            successor,
            device,
            signature,
        };
        let rotation = root
            .call(Request::Recovery(Box::new(Change::Rotate(Box::new(claim)))))
            .await;
        match rotation {
            Ok(Reply::Ok) => {}
            Ok(_) => anyhow::bail!("recovery rejected"),
            Err(err) if crate::link::trust_error(&err) => return Err(err),
            Err(_) => {}
        }
        let mut peer = Client::new(link, self.device.clone());
        let Update::Received(snapshot) =
            Box::pin(peer.fetch(Probe::start(self.cutoff()), &self.id(), None)).await?
        else {
            anyhow::bail!("recovery not confirmed")
        };
        ensure!(
            snapshot.view.epoch > prior_epoch
                && snapshot.view.grant(&self.id(), now())?.admin()
                && snapshot.view.devices.len() == 1,
            "recovery not confirmed"
        );
        self.insert(
            peer,
            snapshot.view,
            snapshot.pending,
            snapshot.root,
            crate::sdk::Origin::Recovery,
        )?;
        Ok(backed_up)
    }
}
