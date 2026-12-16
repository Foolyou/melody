use crate::{
    domain::{View, id},
    link::{Candidate, Client, Reply, Request},
    security::{Device, DualSignature, Public},
    transport::{b64, digest, now},
    wire::VERSION,
};
use anyhow::{Context, Result, ensure};
use prost::Message;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
use zeroize::Zeroizing;

pub mod live;

const PAGE: usize = 384 * 1024;
const MAX_BYTES: usize = 128 * 1024 * 1024;
const VALIDITY: u64 = 180;
const TOPIC: &str = "melody/projection/2";

#[derive(Clone, Serialize, Deserialize)]
pub struct Probe {
    pub since: u64,
    pub epoch: u64,
    pub from: u64,
    pub previous: String,
    pub challenge: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Vec<live::Cursor>>,
}
impl Probe {
    pub fn start(from: u64) -> Self {
        Self {
            since: 0,
            epoch: 0,
            from,
            previous: String::new(),
            challenge: id(),
            live: None,
        }
    }
}

#[derive(Clone, PartialEq, Message)]
struct Statement {
    #[prost(uint32, tag = "1")]
    version: u32,
    #[prost(string, tag = "2")]
    space: String,
    #[prost(string, tag = "3")]
    audience: String,
    #[prost(uint64, tag = "4")]
    epoch: u64,
    #[prost(uint64, tag = "5")]
    revision: u64,
    #[prost(uint64, tag = "6")]
    from: u64,
    #[prost(string, tag = "7")]
    challenge: String,
    #[prost(string, tag = "8")]
    previous: String,
    #[prost(string, tag = "9")]
    root: String,
    #[prost(string, tag = "10")]
    payload: String,
    #[prost(uint64, tag = "11")]
    bytes: u64,
    #[prost(uint64, tag = "12")]
    issued: u64,
}
#[derive(prost::Message, Clone, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Transfer {
    #[prost(bytes = "vec", required, tag = "1")]
    statement: Vec<u8>,
    #[prost(bytes = "vec", required, tag = "2")]
    signature: Vec<u8>,
    #[prost(bytes = "vec", required, tag = "3")]
    first: Vec<u8>,
}

pub(crate) struct Delta {
    pub(crate) view: View,
    pub(crate) retained: Map<String, usize>,
    pub(crate) jobs: Set<String>,
    pub(crate) pending: Vec<Candidate>,
}
pub(crate) fn hash<T: Serialize + ?Sized>(value: &T) -> Result<[u8; 32]> {
    let mut h = blake3::Hasher::new();
    serde_json::to_writer(&mut h, value)?;
    Ok(*h.finalize().as_bytes())
}
pub(crate) fn root_matches(view: &View, root: &str) -> Result<bool> {
    if b64(hash(view)?) == root {
        return Ok(true);
    }
    let View {
        id,
        name,
        revision,
        epoch,
        primary_bot,
        retention_days,
        retention_version,
        projects,
        nodes,
        verifiers,
        bots,
        sessions,
        devices,
        jobs,
        removed,
        protected,
        protected_at,
    } = view;
    if *protected || *protected_at != 0 {
        return Ok(false);
    }
    use serde::ser::SerializeMap;
    let mut digest = blake3::Hasher::new();
    let mut serializer = serde_json::Serializer::new(&mut digest);
    let mut legacy = serde::Serializer::serialize_map(&mut serializer, Some(15))?;
    legacy.serialize_entry("id", id)?;
    legacy.serialize_entry("name", name)?;
    legacy.serialize_entry("revision", revision)?;
    legacy.serialize_entry("epoch", epoch)?;
    legacy.serialize_entry("primary_bot", primary_bot)?;
    legacy.serialize_entry("retention_days", retention_days)?;
    legacy.serialize_entry("retention_version", retention_version)?;
    legacy.serialize_entry("projects", projects)?;
    legacy.serialize_entry("nodes", nodes)?;
    legacy.serialize_entry("verifiers", verifiers)?;
    legacy.serialize_entry("bots", bots)?;
    legacy.serialize_entry("sessions", sessions)?;
    legacy.serialize_entry("devices", devices)?;
    legacy.serialize_entry("jobs", jobs)?;
    legacy.serialize_entry("removed", removed)?;
    legacy.end()?;
    Ok(b64(digest.finalize().as_bytes()) == root)
}
fn message_hash(m: &crate::domain::Message) -> Result<[u8; 32]> {
    let mut h = blake3::Hasher::new();
    serde_json::to_writer(&mut h, &(&m.id, m.seq, m.time, &m.author, &m.device))?;
    h.update(m.body.as_bytes());
    Ok(*h.finalize().as_bytes())
}
struct Index {
    root: String,
    from: u64,
    epoch: u64,
    revision: u64,
    rows: Map<String, Vec<[u8; 32]>>,
    jobs: Map<String, [u8; 32]>,
}
impl Index {
    fn matches(&self, probe: &Probe) -> bool {
        self.epoch == probe.epoch
            && self.revision == probe.since
            && self.from == probe.from
            && self.root == probe.previous
    }
    fn new(view: &View, from: u64) -> Result<Self> {
        let mut rows = Map::new();
        for (id, s) in &view.sessions {
            rows.insert(
                id.clone(),
                s.messages
                    .iter()
                    .map(message_hash)
                    .collect::<Result<Vec<_>>>()?,
            );
        }
        let mut jobs = Map::new();
        for (id, j) in &view.jobs {
            jobs.insert(id.clone(), hash(j)?);
        }
        Ok(Self {
            root: b64(hash(view)?),
            from,
            epoch: view.epoch,
            revision: view.revision,
            rows,
            jobs,
        })
    }
    fn delta(&self, mut view: View, old: Option<&Self>, pending: Vec<Candidate>) -> Delta {
        let mut retained = Map::new();
        let mut jobs = Set::new();
        if let Some(base) = old {
            for (sid, session) in &mut view.sessions {
                if let Some(previous) = base.rows.get(sid) {
                    let keep = self.rows[sid]
                        .iter()
                        .zip(previous)
                        .take_while(|(a, b)| a == b)
                        .count();
                    if keep > 0 {
                        session.messages.drain(..keep);
                        retained.insert(sid.clone(), keep);
                    }
                }
            }
            view.jobs.retain(|key, _| {
                if base.jobs.get(key) == self.jobs.get(key) {
                    jobs.insert(key.clone());
                    false
                } else {
                    true
                }
            });
        }
        Delta {
            view,
            retained,
            jobs,
            pending,
        }
    }
}
struct Pages {
    id: String,
    epoch: u64,
    expires: u64,
    raw: Zeroizing<Vec<u8>>,
}
#[derive(Default)]
pub(crate) struct Publisher {
    pub(crate) streams: live::Streams,
    indexes: Map<String, Index>,
    pages: Map<String, Pages>,
}
impl Publisher {
    pub fn publish(
        &mut self,
        view: &View,
        actor: &str,
        probe: Probe,
        pending: Vec<Candidate>,
        signer: &Device,
        at: u64,
    ) -> Result<Reply> {
        if probe.since > view.revision
            || probe.epoch > view.epoch
            || probe.from > at.saturating_add(90)
            || probe.challenge.len() != 22
            || probe.previous.len() > 43
        {
            return Ok(Reply::Conflict);
        }
        self.pages
            .retain(|_, p| p.epoch == view.epoch && p.expires > at);
        self.indexes.retain(|_, i| i.epoch == view.epoch);
        let old = self.indexes.get(actor).filter(|i| i.matches(&probe));
        if probe.since == view.revision
            && let Some(current) = old
        {
            return self.preview(view, actor, &probe, current, signer, at);
        }
        let mut projection = view.for_device(actor, at)?;
        projection.trim_cache(probe.from);
        let index = Index::new(&projection, probe.from)?;
        let patch = index.delta(projection, old, pending);
        let raw = crate::wire::projection(patch);
        ensure!(raw.len() <= MAX_BYTES, "history transfer exceeds limit");
        let statement = Statement {
            version: VERSION,
            space: view.id.clone(),
            audience: actor.to_owned(),
            epoch: view.epoch,
            revision: view.revision,
            from: probe.from,
            challenge: probe.challenge,
            previous: old.map(|i| i.root.clone()).unwrap_or_default(),
            root: index.root.clone(),
            payload: digest(&*raw),
            bytes: raw.len() as u64,
            issued: at,
        };
        let encoded = statement.encode_to_vec();
        let answer = Transfer {
            signature: signer.sign(TOPIC, &encoded).encode_to_vec(),
            statement: encoded,
            first: raw[..PAGE.min(raw.len())].to_vec(),
        };
        self.pages.remove(actor);
        if raw.len() > PAGE {
            ensure!(
                self.pages.values().map(|p| p.raw.len()).sum::<usize>() + raw.len()
                    <= MAX_BYTES * 2,
                "history server busy"
            );
            self.pages.insert(
                actor.into(),
                Pages {
                    id: statement.payload,
                    epoch: view.epoch,
                    expires: at + VALIDITY,
                    raw,
                },
            );
        }
        if self.indexes.len() >= 32 {
            self.indexes.clear();
        }
        self.indexes.insert(actor.into(), index);
        Ok(Reply::Transfer(answer))
    }
    pub fn part(&mut self, actor: &str, epoch: u64, payload: &str, offset: u64, at: u64) -> Reply {
        self.pages.retain(|_, p| p.epoch == epoch && p.expires > at);
        let Some(p) = self.pages.get(actor) else {
            return Reply::Expired;
        };
        if p.id != payload
            || offset == 0
            || offset >= p.raw.len() as u64
            || !offset.is_multiple_of(PAGE as u64)
        {
            return Reply::Conflict;
        }
        let start = offset as usize;
        Reply::Page(p.raw[start..(start + PAGE).min(p.raw.len())].to_vec())
    }
}

pub(crate) struct Verified {
    pub view: View,
    pub pending: Vec<Candidate>,
    pub root: String,
}
pub(crate) enum Update {
    Live(Box<live::Batch>),
    Revoked,
    Unchanged,
    Received(Box<Verified>),
}

impl Transfer {
    fn header(
        &self,
        probe: &Probe,
        peer: &Public,
        space: &str,
        actor: &str,
        at: u64,
    ) -> Result<Statement> {
        let sig: DualSignature = crate::wire::decode(&self.signature)?;
        peer.verify(TOPIC, &self.statement, &sig)?;
        let s: Statement = crate::wire::decode(&self.statement)?;
        ensure!(
            s.version == VERSION
                && s.space == space
                && s.audience == actor
                && s.issued <= at + 60
                && at <= s.issued.saturating_add(VALIDITY)
                && s.from == probe.from
                && s.challenge == probe.challenge
                && s.epoch >= probe.epoch
                && s.revision >= probe.since
                && (s.previous.is_empty()
                    || (s.previous == probe.previous && s.epoch == probe.epoch))
                && s.bytes > 0
                && s.bytes <= MAX_BYTES as u64,
            "untrusted checkpoint"
        );
        Ok(s)
    }
}
impl Statement {
    fn restore(&self, raw: &[u8], old: Option<&View>, at: u64) -> Result<Verified> {
        ensure!(
            at <= self.issued.saturating_add(VALIDITY)
                && raw.len() as u64 == self.bytes
                && digest(raw) == self.payload,
            "untrusted checkpoint"
        );
        let Delta {
            mut view,
            retained,
            jobs,
            pending,
        } = crate::wire::read_projection(raw)?;
        if !self.previous.is_empty() {
            let base = old.context("incremental base missing")?;
            ensure!(
                base.id == self.space && base.epoch == self.epoch && base.revision < self.revision,
                "untrusted checkpoint"
            );
            for (key, count) in retained {
                let earlier = base
                    .sessions
                    .get(&key)
                    .and_then(|s| s.messages.get(..count))
                    .context("unknown prefix")?;
                let s = view.sessions.get_mut(&key).context("session removed")?;
                let mut prior = earlier.to_vec();
                prior.append(&mut s.messages);
                s.messages = prior;
            }
            for key in jobs {
                let job = base.jobs.get(&key).context("missing job")?.clone();
                ensure!(view.jobs.insert(key, job).is_none(), "repeated job");
            }
        } else {
            ensure!(
                retained.is_empty() && jobs.is_empty(),
                "invalid full history"
            );
        }
        ensure!(
            view.id == self.space
                && view.revision == self.revision
                && view.epoch == self.epoch
                && root_matches(&view, &self.root)?,
            "untrusted checkpoint"
        );
        view.grant(&self.audience, at)?;
        Ok(Verified {
            view,
            pending,
            root: self.root.clone(),
        })
    }
}

pub(crate) enum Packet {
    Live(Box<live::Batch>),
    Revoked,
    Unchanged,
    Snapshot(Box<SignedBytes>),
}
pub(crate) struct SignedBytes {
    statement: Statement,
    bytes: Zeroizing<Vec<u8>>,
}
impl Packet {
    pub(crate) fn open(self, old: Option<&View>) -> Result<Update> {
        match self {
            Self::Revoked => Ok(Update::Revoked),
            Self::Live(data) => Ok(Update::Live(data)),
            Self::Unchanged if old.is_some() => Ok(Update::Unchanged),
            Self::Unchanged => anyhow::bail!("untrusted checkpoint"),
            Self::Snapshot(data) => {
                let verified = data
                    .statement
                    .restore(&data.bytes, old, now())
                    .context("untrusted checkpoint")?;
                Ok(Update::Received(Box::new(verified)))
            }
        }
    }
}
impl Client {
    pub(crate) async fn fetch(
        &mut self,
        probe: Probe,
        actor: &str,
        old: Option<&View>,
    ) -> Result<Update> {
        let answer = self.receive(probe, actor).await.and_then(|p| p.open(old));
        if let Err(e) = &answer
            && crate::link::trust_error(e)
        {
            self.fail(e);
        }
        answer
    }
    pub(crate) async fn receive(&mut self, probe: Probe, actor: &str) -> Result<Packet> {
        let received = self.call(Request::Sync(probe.clone())).await?;
        let transfer = match received {
            Reply::Unchanged if !probe.previous.is_empty() => {
                return Ok(Packet::Unchanged);
            }
            Reply::Denied => return Ok(Packet::Revoked),
            Reply::Live(signed) => {
                return Ok(Packet::Live(
                    signed
                        .verify(&probe, &self.link.peer, &self.link.space, actor, now())
                        .context("untrusted checkpoint")?,
                ));
            }
            Reply::Transfer(t) => t,
            _ => anyhow::bail!("untrusted checkpoint"),
        };
        let statement = transfer
            .header(&probe, &self.link.peer, &self.link.space, actor, now())
            .context("untrusted checkpoint")?;
        let mut bytes = Zeroizing::new(transfer.first);
        let total = statement.bytes as usize;
        ensure!(bytes.len() == total.min(PAGE), "untrusted checkpoint");
        while bytes.len() < total {
            let request = Request::Part {
                payload: statement.payload.clone(),
                offset: bytes.len() as u64,
            };
            match self.call(request).await? {
                Reply::Page(data) => {
                    let fragment = Zeroizing::new(data);
                    ensure!(
                        fragment.len() == (total - bytes.len()).min(PAGE),
                        "untrusted checkpoint"
                    );
                    bytes.extend_from_slice(&fragment);
                }
                Reply::Denied => return Ok(Packet::Revoked),
                Reply::Expired => anyhow::bail!("transfer expired"),
                _ => anyhow::bail!("untrusted checkpoint"),
            }
        }
        Ok(Packet::Snapshot(Box::new(SignedBytes { statement, bytes })))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::Grant, security::random};

    #[test]
    fn missing_reordered_and_cross_scope_pages_fail_verification() -> Result<()> {
        let at = now();
        let signer = Device::from_seed(&random());
        let actor = id();
        let mut v = View::empty("Test");
        v.devices
            .insert(actor.clone(), Grant::owner(actor.clone(), "Reader".into()));
        let project = v.project("Rehearsal", "sample");
        let bot = v.bot("Rehearsal", &project)?;
        v.bots.get_mut(&bot).unwrap().decisions = (0..224)
            .map(|i| format!("{i} {}", "ab".repeat(2048)))
            .collect();
        let probe = Probe::start(0);
        let mut publisher = Publisher::default();
        let Reply::Transfer(transfer) =
            publisher.publish(&v, &actor, probe.clone(), vec![], &signer, at)?
        else {
            unreachable!()
        };
        let s = transfer.header(&probe, signer.public(), &v.id, &actor, at)?;
        assert!(s.bytes > 2 * PAGE as u64);
        assert!(s.restore(&transfer.first, None, at).is_err());
        let page = PAGE as u64;
        for (who, epoch, payload, start) in [
            (actor.as_str(), v.epoch, s.payload.as_str(), 1),
            (actor.as_str(), v.epoch, "another", page),
            ("other", v.epoch, s.payload.as_str(), page),
        ] {
            assert!(matches!(
                publisher.part(who, epoch, payload, start, at),
                Reply::Expired | Reply::Conflict
            ));
        }
        let Reply::Page(second) = publisher.part(&actor, v.epoch, &s.payload, page, at) else {
            unreachable!()
        };
        let Reply::Page(third) = publisher.part(&actor, v.epoch, &s.payload, 2 * page, at) else {
            unreachable!()
        };
        let mut wrong = transfer.first.clone();
        wrong.extend(&third);
        wrong.extend(&second);
        assert!(s.restore(&wrong, None, at).is_err());
        let mut full = transfer.first;
        full.extend(second);
        full.extend(third);
        assert_eq!(
            s.restore(&full, None, at)?.view.bots[&bot].decisions.len(),
            224
        );
        assert!(matches!(
            publisher.part(&actor, v.epoch + 1, &s.payload, page, at),
            Reply::Expired
        ));
        Ok(())
    }

    #[test]
    fn previous_schema_authenticates_only_unprotected_snapshots_with_identical_content()
    -> Result<()> {
        let mut view = View::empty("Sample");
        let json = serde_json::to_string(&view)?;
        let old = json.replacen(",\"protected\":false,\"protected_at\":0", "", 1);
        assert_ne!(json, old);
        let root = b64(blake3::hash(old.as_bytes()).as_bytes());
        assert!(root_matches(&view, &root)?);
        view.protected = true;
        assert!(!root_matches(&view, &root)?);
        view.protected = false;
        view.protected_at = 1;
        assert!(!root_matches(&view, &root)?);
        view.protected_at = 0;
        view.name.push('!');
        assert!(!root_matches(&view, &root)?);
        assert!(root_matches(&view, &b64(hash(&view)?))?);
        Ok(())
    }

    #[test]
    fn signed_state_requires_the_same_actor_challenge_scope_and_bytes() -> Result<()> {
        let signer = Device::from_seed(&random());
        let other = Device::from_seed(&random());
        let actor = other.public().id();
        let mut view = View::empty("Sample");
        view.revision = 7;
        view.devices
            .insert(actor.clone(), Grant::owner(actor.clone(), "Test".into()));
        let probe = Probe::start(0);
        let mut publisher = Publisher::default();
        let Reply::Transfer(t) =
            publisher.publish(&view, &actor, probe.clone(), vec![], &signer, now())?
        else {
            unreachable!()
        };
        let valid = t.header(&probe, signer.public(), &view.id, &actor, now())?;
        let mut data = t.first.clone();
        valid.restore(&data, None, now())?;
        data[0] ^= 1;
        assert!(valid.restore(&data, None, now()).is_err());
        for invalid in [
            Probe::start(0),
            Probe {
                epoch: view.epoch + 1,
                ..probe.clone()
            },
            Probe {
                since: 8,
                ..probe.clone()
            },
            Probe {
                from: 1,
                ..probe.clone()
            },
        ] {
            assert!(
                t.header(&invalid, signer.public(), &view.id, &actor, now())
                    .is_err()
            );
        }
        assert!(
            t.header(&probe, other.public(), &view.id, &actor, now())
                .is_err()
        );
        assert!(
            t.header(&probe, signer.public(), &view.id, &id(), now())
                .is_err()
        );
        assert!(
            t.header(&probe, signer.public(), &id(), &actor, now())
                .is_err()
        );
        assert!(
            t.header(
                &probe,
                signer.public(),
                &view.id,
                &actor,
                now() + VALIDITY + 1
            )
            .is_err()
        );
        let mut bad = t.clone();
        *bad.signature.last_mut().unwrap() ^= 1;
        assert!(
            bad.header(&probe, signer.public(), &view.id, &actor, now())
                .is_err()
        );
        let second = Probe {
            since: view.revision,
            epoch: view.epoch,
            previous: valid.root,
            ..Probe::start(0)
        };
        view.revision += 1;
        let Reply::Transfer(t) =
            publisher.publish(&view, &actor, second.clone(), vec![], &signer, now())?
        else {
            unreachable!()
        };
        let valid = t.header(&second, signer.public(), &view.id, &actor, now())?;
        assert!(valid.restore(&t.first, Some(&view), now()).is_err());
        Ok(())
    }
}
