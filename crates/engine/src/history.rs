use crate::{
    domain::{Ledger, Message, View},
    sdk::Cache,
    store::Store,
};
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
use zeroize::Zeroizing;

const PAGE_BYTES: usize = 96 * 1024;
type Manifest = Map<String, Vec<String>>;

pub(crate) trait History: Clone + Serialize + DeserializeOwned {
    fn snapshot(&mut self) -> &mut View;
}
impl History for Cache {
    fn snapshot(&mut self) -> &mut View {
        &mut self.view
    }
}
impl History for Ledger {
    fn snapshot(&mut self) -> &mut View {
        &mut self.view
    }
}
fn index(book: &str) -> String {
    format!("manifest/{book}")
}
fn part(book: &str, digest: &str) -> String {
    format!("page/{book}/{digest}")
}
fn references(manifest: &Manifest) -> Set<&String> {
    manifest.values().flatten().collect()
}

impl Store {
    pub(crate) fn set_book<T: History>(&self, book: &str, model: &T) -> Result<()> {
        self.atomic(|db| {
            let mut state = model.clone();
            let view = state.snapshot();
            let prior: Manifest = db.get(&index(book))?.unwrap_or_default();
            let previous = references(&prior);
            let mut next = Manifest::new();
            for (sid, session) in &mut view.sessions {
                if session.messages.is_empty() {
                    continue;
                }
                let entries = std::mem::take(&mut session.messages);
                let mut pieces = entries.as_slice();
                let mut pages = vec![];
                while !pieces.is_empty() {
                    let mut count = 0;
                    let mut size = 0;
                    for m in pieces {
                        if count > 0 && size + m.body.len() + 144 > PAGE_BYTES {
                            break;
                        }
                        count += 1;
                        size += m.body.len() + 144;
                    }
                    let (messages, tail) = pieces.split_at(count);
                    let digest = melody_transport::b64(crate::replica::hash(messages)?);
                    if !previous.contains(&digest) {
                        let raw = Zeroizing::new(serde_json::to_vec(messages)?);
                        db.set_bytes(&part(book, &digest), &raw)?;
                    }
                    pages.push(digest);
                    pieces = tail;
                }
                next.insert(sid.clone(), pages);
            }
            if prior != next {
                let keep = references(&next);
                for digest in previous.difference(&keep) {
                    db.clear(&part(book, digest))?;
                }
                if next.is_empty() {
                    db.clear(&index(book))?;
                } else {
                    db.set(&index(book), &next)?;
                }
            }
            db.set(book, &state)
        })
    }
    pub(crate) fn get_book<T: History>(&self, book: &str) -> Result<Option<T>> {
        self.atomic(|db| {
            let Some(mut value) = db.get::<T>(book)? else {
                return Ok(None);
            };
            let Some(manifest) = db.get::<Manifest>(&index(book))? else {
                return Ok(Some(value));
            };
            let view = value.snapshot();
            for (sid, pages) in manifest {
                let session = view
                    .sessions
                    .get_mut(&sid)
                    .context("untrusted checkpoint")?;
                ensure!(session.messages.is_empty(), "mixed history");
                for digest in pages {
                    let raw = db
                        .bytes(&part(book, &digest))?
                        .context("missing history page")?;
                    ensure!(
                        melody_transport::digest(&*raw) == digest,
                        "untrusted checkpoint"
                    );
                    let messages: Vec<Message> = serde_json::from_slice(&raw)?;
                    for m in messages {
                        ensure!(
                            session
                                .messages
                                .last()
                                .is_none_or(|prior| prior.seq < m.seq),
                            "history order mismatch"
                        );
                        session.messages.push(m);
                    }
                }
            }
            Ok(Some(value))
        })
    }
    pub(crate) fn clear_book(&self, book: &str) -> Result<()> {
        self.atomic(|db| {
            if let Some(manifest) = db.get::<Manifest>(&index(book))? {
                for digest in references(&manifest) {
                    db.clear(&part(book, digest))?;
                }
                db.clear(&index(book))?;
            }
            db.clear(book)
        })
    }
}
