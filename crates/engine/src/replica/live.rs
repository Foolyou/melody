use super::*;
use crate::domain::{Author, Message as ChatMessage, Session, State};
use zeroize::Zeroize;

const TOPIC: &str = "melody/preview/2";
const LIMIT: usize = 256 * 1024;
const MAX_ITEMS: usize = 64;

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Cursor {
    #[prost(string, tag = "1")]
    session: String,
    #[prost(uint64, tag = "2")]
    length: u64,
    #[prost(string, tag = "3")]
    digest: String,
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[prost(skip_debug)]
struct Chunk {
    #[prost(string, tag = "1")]
    session: String,
    #[prost(string, tag = "2")]
    turn: String,
    #[prost(string, tag = "3")]
    item: String,
    #[prost(uint64, tag = "4")]
    offset: u64,
    #[prost(string, tag = "5")]
    text: String,
    #[prost(string, tag = "6")]
    digest: String,
}

impl Drop for Chunk {
    fn drop(&mut self) {
        self.text.zeroize()
    }
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[prost(skip_debug)]
pub(crate) struct Batch {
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
    #[prost(string, tag = "6")]
    root: String,
    #[prost(string, tag = "7")]
    challenge: String,
    #[prost(uint64, tag = "8")]
    issued: u64,
    #[prost(message, repeated, tag = "9")]
    chunks: Vec<Chunk>,
}

#[derive(Clone, PartialEq, Message, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Signed {
    #[prost(message, required, tag = "1")]
    batch: Batch,
    #[prost(message, required, tag = "2")]
    signature: DualSignature,
}

#[derive(Clone)]
struct Preview {
    turn: String,
    item: String,
    body: Zeroizing<String>,
    full: bool,
}
impl Preview {
    fn current(&self, s: &Session) -> bool {
        s.turn.as_ref() == Some(&self.turn)
            && s.state == State::Running
            && !s.messages.iter().any(|m| m.id == self.item)
    }
    fn digest(&self, length: usize) -> Option<String> {
        Some(b64(hash(&(
            &self.turn,
            &self.item,
            self.body.get(..length)?,
        ))
        .ok()?))
    }
    fn cursor(&self, session: &str) -> Cursor {
        Cursor {
            session: session.into(),
            length: self.body.len() as u64,
            digest: self.digest(self.body.len()).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Streams(Map<String, Preview>);

impl Streams {
    pub(crate) fn append(
        &mut self,
        s: &Session,
        turn: &str,
        item: &str,
        delta: &str,
    ) -> Result<()> {
        ensure!(
            s.turn.as_deref() == Some(turn) && s.state == State::Running,
            "stale stream"
        );
        ensure!(
            !item.is_empty() && item.len() <= 256 && !turn.is_empty() && turn.len() <= 256,
            "invalid stream"
        );
        if delta.is_empty() || s.messages.iter().any(|m| m.id == item) {
            return Ok(());
        }
        if self
            .0
            .get(&s.id)
            .is_some_and(|p| p.turn != turn || p.item != item)
        {
            self.0.remove(&s.id);
        }
        if self.0.len() >= MAX_ITEMS && !self.0.contains_key(&s.id) {
            return Ok(());
        }
        let preview = self.0.entry(s.id.clone()).or_insert_with(|| Preview {
            turn: turn.into(),
            item: item.into(),
            body: Zeroizing::new(String::new()),
            full: false,
        });
        if preview.full {
            return Ok(());
        }
        let mut limit = delta.len().min(LIMIT.saturating_sub(preview.body.len()));
        while !delta.is_char_boundary(limit) {
            limit -= 1;
        }
        preview.full = limit < delta.len();
        preview.body.push_str(&delta[..limit]);
        Ok(())
    }
    pub(crate) fn retain(&mut self, view: &View) {
        self.0
            .retain(|id, p| view.sessions.get(id).is_some_and(|s| p.current(s)));
    }
    pub(crate) fn rows(&self, view: &View) -> Map<String, ChatMessage> {
        self.0
            .iter()
            .filter_map(|(sid, p)| {
                let s = view.sessions.get(sid).filter(|s| p.current(s))?;
                Some((
                    sid.clone(),
                    ChatMessage {
                        id: p.item.clone(),
                        seq: 0,
                        time: s.updated,
                        author: Author::Agent,
                        body: p.body.to_string(),
                        device: "codex".into(),
                    },
                ))
            })
            .collect()
    }
    pub(crate) fn cursors(&self) -> Vec<Cursor> {
        self.0.iter().map(|(sid, p)| p.cursor(sid)).collect()
    }
    pub(crate) fn apply(
        &mut self,
        view: &View,
        root: &str,
        batch: &Batch,
        actor: &str,
        at: u64,
    ) -> Result<()> {
        let grant = view.grant(actor, at)?;
        ensure!(
            batch.space == view.id
                && batch.audience == actor
                && batch.epoch == view.epoch
                && batch.revision == view.revision
                && batch.root == root
                && batch.issued.abs_diff(at) <= 60
        );
        let mut next = Map::new();
        let mut left = LIMIT;
        for change in &batch.chunks {
            let s = view
                .sessions
                .get(&change.session)
                .context("missing session")?;
            ensure!(
                grant.allows(s)
                    && !change.item.is_empty()
                    && change.item.len() <= 256
                    && !next.contains_key(&s.id)
            );
            let mut preview = Preview {
                turn: change.turn.clone(),
                item: change.item.clone(),
                body: Zeroizing::new(String::new()),
                full: false,
            };
            ensure!(preview.current(s));
            if change.offset != 0 {
                let old = self.0.get(&s.id).context("unknown stream")?;
                ensure!(
                    old.item == change.item
                        && old.turn == change.turn
                        && change.offset == old.body.len() as u64
                );
                preview.body.clone_from(&old.body);
            }
            preview.body.push_str(&change.text);
            ensure!(
                preview.body.len() <= left
                    && preview.digest(preview.body.len()).as_ref() == Some(&change.digest)
            );
            left -= preview.body.len();
            next.insert(s.id.clone(), preview);
        }
        self.0 = next;
        Ok(())
    }
}

impl Publisher {
    pub(super) fn preview(
        &self,
        view: &View,
        actor: &str,
        probe: &Probe,
        old: &Index,
        signer: &Device,
        at: u64,
    ) -> Result<Reply> {
        let Some(cursors) = &probe.live else {
            return Ok(Reply::Unchanged);
        };
        ensure!(cursors.len() <= MAX_ITEMS, "invalid stream count");
        let grant = view.grant(actor, at)?;
        let mut left = LIMIT;
        let mut chunks = vec![];
        let mut changed = false;
        for (sid, p) in &self.streams.0 {
            if !old.rows.contains_key(sid)
                || !view
                    .sessions
                    .get(sid)
                    .is_some_and(|s| grant.allows(s) && p.current(s))
                || p.body.len() > left
            {
                continue;
            }
            left -= p.body.len();
            let start = cursors
                .iter()
                .find(|c| &c.session == sid)
                .and_then(|c| {
                    let length = usize::try_from(c.length).ok()?;
                    (p.digest(length)? == c.digest).then_some(length)
                })
                .unwrap_or(0);
            changed |= start != p.body.len();
            chunks.push(Chunk {
                session: sid.clone(),
                turn: p.turn.clone(),
                item: p.item.clone(),
                offset: start as u64,
                text: p.body[start..].into(),
                digest: p.cursor(sid).digest,
            });
        }
        if !changed && chunks.len() == cursors.len() {
            return Ok(Reply::Unchanged);
        }
        let batch = Batch {
            version: VERSION,
            space: view.id.clone(),
            audience: actor.into(),
            epoch: view.epoch,
            revision: view.revision,
            root: old.root.clone(),
            challenge: probe.challenge.clone(),
            issued: at,
            chunks,
        };
        let signature = signer.sign(TOPIC, &Zeroizing::new(batch.encode_to_vec()));
        Ok(Reply::Live(Box::new(Signed { batch, signature })))
    }
}

impl Signed {
    pub(super) fn verify(
        self,
        probe: &Probe,
        signer: &Public,
        space: &str,
        actor: &str,
        at: u64,
    ) -> Result<Box<Batch>> {
        let b = self.batch;
        ensure!(
            probe.live.is_some()
                && b.version == VERSION
                && b.space == space
                && b.audience == actor
                && b.epoch == probe.epoch
                && b.revision == probe.since
                && !probe.previous.is_empty()
                && b.root == probe.previous
                && b.issued.abs_diff(at) <= 60
                && b.challenge == probe.challenge
                && b.chunks.len() <= MAX_ITEMS
        );
        signer.verify(TOPIC, &Zeroizing::new(b.encode_to_vec()), &self.signature)?;
        Ok(Box::new(b))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Grant, id},
        security::random,
    };

    #[test]
    fn preview_limit_preserves_the_utf8_prefix() {
        let mut s = Session::new("project", "studio", "Live", now());
        s.state = State::Running;
        s.turn = Some("t".into());
        let mut streams = Streams::default();
        let prefix = "a".repeat(LIMIT - 1);
        streams.append(&s, "t", "i", &prefix).unwrap();
        streams.append(&s, "t", "i", "蓝").unwrap();
        streams.append(&s, "t", "i", "A").unwrap();
        assert_eq!(streams.0[&s.id].body.as_str(), prefix.as_str());
        s.state = State::Unconfirmed;
        assert!(!streams.0[&s.id].current(&s));
    }

    #[test]
    fn preview_is_bound_to_the_prior_history_reader_and_turn() -> Result<()> {
        let signer = Device::from_seed(&random());
        let actor = id();
        let at = now();
        let mut v = View::empty("Sample");
        v.devices
            .insert(actor.clone(), Grant::owner(actor.clone(), "Client".into()));
        let mut s = Session::new("project", "studio", "Preview", at);
        let sid = s.id.clone();
        s.turn = Some("one".into());
        s.state = State::Running;
        v.sessions.insert(sid.clone(), s);
        let mut producer = Publisher::default();
        let mut consumer = Streams::default();
        let index = Index::new(&v, 0)?;
        let probe = Probe {
            since: v.revision,
            epoch: v.epoch,
            previous: index.root.clone(),
            live: Some(vec![]),
            ..Probe::start(0)
        };
        producer
            .streams
            .append(&v.sessions[&sid], "one", "item", "乐")?;
        let Reply::Live(packet) = producer.preview(&v, &actor, &probe, &index, &signer, at)? else {
            unreachable!()
        };
        let check =
            |p: Signed, r: &Probe, who: &str, t: u64| p.verify(r, signer.public(), &v.id, who, t);
        let mut altered = packet.clone();
        altered.batch.chunks[0].text.push_str("modified");
        assert!(check(*altered, &probe, &actor, at).is_err());
        assert!(check(*packet.clone(), &probe, "other", at).is_err());
        assert!(check(*packet.clone(), &probe, &actor, at + 61).is_err());
        for bad in [
            Probe {
                challenge: id(),
                ..probe.clone()
            },
            Probe {
                previous: id(),
                ..probe.clone()
            },
            Probe {
                since: v.revision + 1,
                ..probe.clone()
            },
            Probe {
                epoch: v.epoch + 1,
                ..probe.clone()
            },
        ] {
            assert!(check(*packet.clone(), &bad, &actor, at).is_err())
        }
        let valid = check(*packet, &probe, &actor, at)?;
        consumer.apply(&v, &index.root, &valid, &actor, at)?;
        let mut after = Probe {
            live: Some(consumer.cursors()),
            challenge: id(),
            ..probe
        };
        assert!(matches!(
            producer.preview(&v, &actor, &after, &index, &signer, at)?,
            Reply::Unchanged
        ));
        producer
            .streams
            .append(&v.sessions[&sid], "one", "item", "章")?;
        let Reply::Live(second) = producer.preview(&v, &actor, &after, &index, &signer, at)? else {
            unreachable!()
        };
        let suffix = check(*second, &after, &actor, at)?;
        let delta = &suffix.chunks[0];
        assert_eq!(delta.offset, 3);
        assert_eq!(delta.text, "章");
        assert!(
            Streams::default()
                .apply(&v, &index.root, &suffix, &actor, at)
                .is_err()
        );
        consumer.apply(&v, &index.root, &suffix, &actor, at)?;
        assert!(
            consumer
                .apply(&v, &index.root, &suffix, &actor, at)
                .is_err()
        );
        assert_eq!(consumer.rows(&v)[&sid].body, "乐章");
        after.live.as_mut().unwrap()[0].digest = id();
        let Reply::Live(full) = producer.preview(&v, &actor, &after, &index, &signer, at)? else {
            unreachable!()
        };
        assert_eq!(full.batch.chunks[0].offset, 0);
        let mut hidden = Index::new(&v, 0)?;
        hidden.rows.clear();
        after.live = Some(vec![]);
        assert!(matches!(
            producer.preview(&v, &actor, &after, &hidden, &signer, at)?,
            Reply::Unchanged
        ));
        v.sessions.get_mut(&sid).unwrap().turn = Some("two".into());
        assert!(consumer.apply(&v, &index.root, &valid, &actor, at).is_err());
        assert!(
            producer
                .streams
                .append(&v.sessions[&sid], "one", "item", "late")
                .is_err()
        );
        assert!(consumer.rows(&v).is_empty());
        v.devices.clear();
        assert!(
            producer
                .preview(&v, &actor, &after, &index, &signer, at)
                .is_err()
        );
        Ok(())
    }
}
