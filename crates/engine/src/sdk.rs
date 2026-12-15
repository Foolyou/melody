use crate::{
    domain::*,
    link::{Candidate, Client, Invitation, Link, Reply, Request},
    replica::{Packet, Probe, Update},
    security::Device,
    store::Store,
    transport::{now, random},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use zeroize::Zeroizing;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub body: String,
    pub target: Target,
    pub changed: bool,
}
impl Edit {
    pub fn empty(session: &Session) -> Self {
        Self {
            target: Target::at(session),
            ..Self::default()
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Cache {
    pub link: Link,
    pub view: View,
    pub last_verified: u64,
    pub history_from: u64,
    #[serde(default)]
    checkpoint: String,
    pub pending: Vec<Candidate>,
    pub outbox: Vec<Queued>,
    #[serde(skip)]
    streams: crate::replica::live::Streams,
}
impl Cache {
    pub fn previews(&self) -> BTreeMap<String, Message> {
        self.streams.rows(&self.view)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Queued {
    pub cmd: Command,
    pub status: Delivery,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delivery {
    Local,
    Staged,
    Unconfirmed,
    Rejected,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Notebook {
    pub selected: String,
    pub spaces: BTreeMap<String, Cache>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Index {
    selected: String,
    spaces: Vec<String>,
}
struct PendingJoin {
    proof: Zeroizing<String>,
    deadline: u64,
    name: String,
    client: Client,
}
pub struct Sdk {
    store: Store,
    pub device: Arc<Device>,
    pub book: Notebook,
    clients: BTreeMap<String, Client>,
    background: BTreeMap<String, Watch>,
    join: Option<PendingJoin>,
    days: u64,
}
type Fetch = tokio::task::JoinHandle<(Client, u64, Result<Packet>)>;
#[derive(Default)]
struct Watch {
    active: Option<Fetch>,
    next: u64,
    available: bool,
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(handle) = self.active.take() {
            handle.abort();
        }
    }
}
fn cached(id: &str) -> String {
    format!("space/{id}")
}
fn secret(bytes: &[u8], _protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    #[cfg(windows)]
    return crate::store::protect(bytes, _protect);
    #[cfg(target_os = "android")]
    return crate::android::protect(bytes, _protect);
    #[cfg(not(any(windows, target_os = "android")))]
    Ok(Zeroizing::new(bytes.to_vec()))
}
impl Sdk {
    pub fn create(dir: &Path, password: &str) -> Result<Self> {
        let seed = Zeroizing::new(random::<32>());
        let wrapped = secret(&seed[..], true)?;
        let store = Store::create(dir, password)?;
        store.set("identity", &*wrapped)?;
        Self::load(store)
    }
    pub fn open(dir: &Path, password: &str) -> Result<Self> {
        Self::load(Store::open(dir, password)?)
    }
    fn load(store: Store) -> Result<Self> {
        let protected = Zeroizing::new(
            store
                .get::<Vec<u8>>("identity")?
                .context("device unavailable")?,
        );
        #[cfg(target_os = "android")]
        let protected = if protected.len() == 32 && !store.get::<bool>("keystore")?.unwrap_or(false)
        {
            let wrapped = secret(&protected, true)?;
            store.transaction(|db| {
                db.set("identity", &*wrapped)?;
                db.set("keystore", &true)
            })?;
            wrapped
        } else {
            protected
        };
        let seed = secret(&protected, false)?;
        #[cfg(target_os = "android")]
        store.set("keystore", &true)?;
        let device = Arc::new(Device::from_seed(seed.as_slice().try_into()?));
        let index = store.get::<Index>("index")?.unwrap_or_default();
        let mut book = Notebook {
            selected: index.selected,
            ..Default::default()
        };
        let mut clients = BTreeMap::new();
        for key in index.spaces {
            let cache: Cache = store.get_book(&cached(&key))?.context("missing cache")?;
            ensure!(
                cache.view.id == key && cache.link.space == key,
                "wrong cache"
            );
            clients.insert(key.clone(), Client::new(cache.link.clone(), device.clone()));
            book.spaces.insert(key, cache);
        }
        let days = store
            .get::<u64>("days")?
            .unwrap_or(if cfg!(target_os = "android") { 90 } else { 0 });
        let mut value = Self {
            store,
            device,
            book,
            clients,
            background: Default::default(),
            join: None,
            days,
        };
        value.purge_expired()?;
        Ok(value)
    }
    pub fn access_until(&self) -> Option<u64> {
        let id = self.id();
        self.book
            .spaces
            .values()
            .map(|cache| cache.view.devices.get(&id).map_or(0, |g| g.until))
            .min()
    }
    pub fn purge_expired(&mut self) -> Result<bool> {
        let actor = self.id();
        let at = now();
        let expired: Vec<String> = self
            .book
            .spaces
            .iter()
            .filter(|(_, c)| c.view.grant(&actor, at).is_err())
            .map(|(key, _)| key.clone())
            .collect();
        for key in &expired {
            self.remove_access(key)?;
        }
        Ok(!expired.is_empty())
    }
    fn remove_access(&mut self, key: &str) -> Result<()> {
        let cache = self.book.spaces.remove(key).context("unknown space")?;
        self.clients.remove(key);
        self.background.remove(key);
        if self.book.selected == key {
            self.book.selected = self.book.spaces.keys().next().cloned().unwrap_or_default();
        }
        self.store.transaction(|db| {
            for sid in cache.view.sessions.keys() {
                db.clear(&format!("draft/{key}/{sid}"))?;
            }
            db.clear_book(&cached(key))?;
            db.clear(&format!("backup/{key}"))?;
            let mut index = db.get::<Index>("index")?.unwrap_or_default();
            index.spaces.retain(|k| k != key);
            if index.selected == key {
                index.selected = index.spaces.first().cloned().unwrap_or_default();
            }
            db.set("index", &index)
        })
    }
    pub fn desktop_layout(&self) -> Result<crate::layout::Layout> {
        let mut layout = self
            .store
            .get::<crate::layout::Layout>("desktop/layout")?
            .unwrap_or_default();
        layout.prune(&self.book, &self.id());
        Ok(layout)
    }
    pub fn save_desktop_layout(&self, mut layout: crate::layout::Layout) -> Result<()> {
        layout.prune(&self.book, &self.id());
        self.store.set("desktop/layout", &layout)
    }
    pub fn change_password(&self, old: &str, new: &str) -> Result<()> {
        self.store.rotate(old, new)
    }
    pub fn id(&self) -> String {
        self.device.public().id()
    }
    pub fn current(&self) -> Result<&Cache> {
        let cache = self
            .book
            .spaces
            .get(&self.book.selected)
            .context("choose a space")?;
        cache.view.grant(&self.id(), now())?;
        Ok(cache)
    }
    pub fn route(&self) -> String {
        self.clients
            .get(&self.book.selected)
            .map(Client::description)
            .unwrap_or_default()
    }
    pub fn select(&mut self, space: &str) -> Result<()> {
        self.focus(space)?;
        self.persist()
    }
    pub fn focus(&mut self, space: &str) -> Result<()> {
        self.book
            .spaces
            .get(space)
            .context("unknown space")?
            .view
            .grant(&self.id(), now())?;
        self.background.remove(space);
        self.book.selected = space.into();
        Ok(())
    }
    pub fn connection(&mut self) -> Result<&mut Client> {
        self.current()?;
        self.clients
            .get_mut(&self.book.selected)
            .context("not connected")
    }
    pub fn trust_local(&mut self, link: Link, view: View) -> Result<()> {
        ensure!(
            link.space == view.id && view.grant(&self.id(), now())?.admin(),
            "setup rejected"
        );
        self.insert(
            Client::new(link, self.device.clone()),
            view,
            vec![],
            String::new(),
        )
    }
    pub(crate) fn insert(
        &mut self,
        client: Client,
        view: View,
        pending: Vec<Candidate>,
        checkpoint: String,
    ) -> Result<()> {
        let key = client.link.space.clone();
        ensure!(
            view.id == key && !self.book.spaces.contains_key(&key),
            "existing space or identity mismatch"
        );
        view.grant(&self.id(), now())?;
        let previous = std::mem::replace(&mut self.book.selected, key.clone());
        let mut cache = Cache {
            view,
            link: client.link.clone(),
            pending,
            last_verified: now(),
            history_from: self.cutoff(),
            checkpoint,
            outbox: vec![],
            streams: Default::default(),
        };
        cache.view.trim_cache(cache.history_from);
        self.book.spaces.insert(key.clone(), cache);
        self.clients.insert(key.clone(), client);
        if let Err(err) = self.persist() {
            self.clients.remove(&key);
            self.book.spaces.remove(&key);
            self.book.selected = previous;
            return Err(err);
        }
        Ok(())
    }
    pub fn set_days(&mut self, days: u64) -> Result<()> {
        ensure!(days <= 36500, "invalid range");
        self.store.set("days", &days)?;
        self.days = days;
        self.background.clear();
        let cutoff = self.cutoff();
        for cache in self.book.spaces.values_mut() {
            cache.view.trim_cache(cutoff);
            cache.history_from = cache.history_from.max(cutoff);
            cache.checkpoint.clear();
        }
        self.persist()
    }
    pub(crate) fn cutoff(&self) -> u64 {
        if self.days == 0 {
            0
        } else {
            (now() / 86400).saturating_sub(self.days - 1) * 86400
        }
    }
    fn persist(&self) -> Result<()> {
        let index = Index {
            selected: self.book.selected.clone(),
            spaces: self.book.spaces.keys().cloned().collect(),
        };
        self.store.transaction(|db| {
            db.set("index", &index)?;
            for (key, cache) in &self.book.spaces {
                db.set_book(&cached(key), cache)?;
            }
            Ok(())
        })
    }
    fn draft_key(&self, session: &str) -> Result<String> {
        ensure!(
            self.current()?.view.sessions.contains_key(session),
            "invalid session"
        );
        Ok(format!("draft/{}/{session}", self.book.selected))
    }
    pub fn save_draft(&self, session: &str, edit: &Edit) -> Result<()> {
        ensure!(edit.body.len() <= 65536, "draft too large");
        let key = self.draft_key(session)?;
        self.store.set(&key, edit)
    }
    pub fn draft(&self, session: &str) -> Result<Edit> {
        let key = self.draft_key(session)?;
        let s = &self.current()?.view.sessions[session];
        if let Some(saved) = self.store.get::<Edit>(&key)? {
            return Ok(saved);
        }
        let who = self.id();
        if let Some(d) = s.drafts.iter().find(|d| d.device == who) {
            return Ok(Edit {
                body: d.body.clone(),
                target: d.target.clone(),
                changed: false,
            });
        }
        Ok(Edit::empty(s))
    }
    pub async fn publish_draft(&mut self, session: &str, edit: &mut Edit) -> Result<()> {
        if !edit.changed {
            return Ok(());
        }
        let who = self.id();
        let Some(s) = self.current()?.view.sessions.get(session) else {
            return Ok(());
        };
        let existing = s.drafts.iter().find(|d| d.device == who);
        let base = existing.map_or(0, |d| d.version);
        let same = existing.map_or_else(
            || edit.body.is_empty(),
            |d| d.body == edit.body && d.target == edit.target,
        );
        if !same {
            self.execute(Action::Draft {
                session: session.into(),
                base,
                body: edit.body.clone(),
                target: edit.target.clone(),
            })
            .await?;
            self.sync(false).await?;
        }
        edit.changed = false;
        self.finish_edit(session, edit)
    }
    pub fn finish_edit(&self, session: &str, edit: &Edit) -> Result<()> {
        if edit.body.is_empty() {
            self.store.clear(&self.draft_key(session)?)
        } else {
            self.save_draft(session, edit)
        }
    }
    pub async fn invite(&mut self) -> Result<Invitation> {
        let invitation = Invitation::publish(&self.current()?.link, 300).await?;
        let result = self
            .connection()?
            .call(Request::Invite {
                proof: invitation.proof.clone(),
                until: invitation.until,
            })
            .await?;
        ensure!(matches!(result, Reply::Ok), "operation not allowed");
        Ok(invitation)
    }
    pub async fn begin_join(&mut self, code: &str, name: &str) -> Result<bool> {
        valid_text(name, 100)?;
        let (link, proof, deadline) = Invitation::resolve(code).await?;
        ensure!(
            !self.book.spaces.contains_key(&link.space),
            "already joined"
        );
        self.join = Some(PendingJoin {
            proof: Zeroizing::new(proof),
            deadline,
            name: name.into(),
            client: Client::new(link, self.device.clone()),
        });
        self.poll_join().await
    }
    pub fn joining(&self) -> bool {
        self.join.is_some()
    }
    pub fn cancel_join(&mut self) {
        self.join = None;
    }
    pub async fn poll_join(&mut self) -> Result<bool> {
        let actor = self.id();
        let cutoff = self.cutoff();
        let join = self.join.as_mut().context("not joining")?;
        if join.deadline <= now() {
            self.join = None;
            anyhow::bail!("invitation expired");
        }
        match join
            .client
            .call(Request::Join {
                proof: join.proof.to_string(),
                name: join.name.clone(),
            })
            .await?
        {
            Reply::Pending => Ok(false),
            Reply::Offline => anyhow::bail!("server confirmation unavailable"),
            Reply::Joined => {
                if let Update::Received(state) =
                    Box::pin(join.client.fetch(Probe::start(cutoff), &actor, None)).await?
                {
                    let join = self.join.take().unwrap();
                    self.insert(join.client, state.view, state.pending, state.root)?;
                    Ok(true)
                } else {
                    anyhow::bail!("permission denied")
                }
            }
            _ => {
                self.join = None;
                anyhow::bail!("invitation unavailable")
            }
        }
    }
    pub async fn authorize(&mut self, id: &str, role: Role, allow: bool) -> Result<()> {
        let cache = self.current()?;
        let mut matching = cache
            .pending
            .iter()
            .filter(|c| c.id == id && c.expires > now());
        let candidate = matching.next().context("not pending")?.clone();
        ensure!(matching.next().is_none(), "ambiguous request");
        let until = cache
            .view
            .grant(&self.id(), now())?
            .until
            .min(now() + 90 * 86400);
        let grant = allow.then(|| candidate.grant(&cache.view, role, until));
        self.respond(&candidate, grant).await
    }
    pub async fn respond(&mut self, candidate: &Candidate, grant: Option<Grant>) -> Result<()> {
        ensure!(
            !candidate.request.is_empty()
                && self.current()?.pending.contains(candidate)
                && candidate.expires > now(),
            "not pending"
        );
        let reply = self
            .connection()?
            .call(Request::Admission {
                candidate: candidate.clone(),
                grant: grant.map(Box::new),
            })
            .await?;
        ensure!(
            !matches!(reply, Reply::Offline),
            "server confirmation unavailable"
        );
        ensure!(matches!(reply, Reply::Ok), "request unavailable");
        self.sync(true).await?;
        Ok(())
    }
    pub fn verified(&self, key: &str) -> bool {
        self.background
            .get(key)
            .is_some_and(|watch| watch.available)
    }
    pub fn blocked(&self, key: &str) -> bool {
        self.clients.get(key).is_some_and(Client::blocked)
    }
    pub async fn follow_others(&mut self) -> Result<bool> {
        self.follow_hidden(&[]).await
    }
    pub async fn follow_hidden(&mut self, visible: &[String]) -> Result<bool> {
        let mut changed = false;
        let at = now();
        let cutoff = self.cutoff();
        let ids: Vec<_> = self
            .book
            .spaces
            .keys()
            .filter(|k| **k != self.book.selected && !visible.contains(k))
            .cloned()
            .collect();
        for key in ids {
            let watch = self.background.entry(key.clone()).or_default();
            if let Some(handle) = &watch.active {
                if !handle.is_finished() {
                    continue;
                }
                let handle = watch.active.take().unwrap();
                let previous = watch.available;
                watch.available = false;
                watch.next = at + 3;
                if let Ok((client, from, packet)) = handle.await {
                    self.clients.insert(key.clone(), client);
                    let result = packet
                        .and_then(|p| {
                            if from != cutoff && !matches!(p, Packet::Revoked) {
                                anyhow::bail!("history window changed");
                            }
                            p.open(self.book.spaces.get(&key).map(|c| &c.view))
                        })
                        .and_then(|update| self.apply_update(&key, cutoff, update));
                    match result {
                        Ok(updated) => {
                            changed |= updated || !previous;
                            if let Some(watch) = self.background.get_mut(&key) {
                                watch.available = true;
                            }
                        }
                        Err(_) if !self.book.spaces.contains_key(&key) => changed = true,
                        Err(err) if crate::link::trust_error(&err) => {
                            if let Some(client) = self.clients.get_mut(&key) {
                                client.fail(&err);
                            }
                            changed = true;
                        }
                        Err(_) => changed |= previous,
                    }
                } else {
                    changed |= previous;
                }
                continue;
            }
            if watch.next > at || self.blocked(&key) {
                continue;
            }
            let c = self.book.spaces.get(&key).context("unknown space")?;
            let actor = self.id();
            c.view.grant(&actor, at)?;
            let mut probe = Probe::start(cutoff);
            probe.since = c.view.revision;
            probe.epoch = c.view.epoch;
            if c.history_from == cutoff {
                probe.previous.clone_from(&c.checkpoint);
            }
            let mut peer = self
                .clients
                .insert(
                    key.clone(),
                    Client::new(c.link.clone(), self.device.clone()),
                )
                .context("unknown space")?;
            self.background.get_mut(&key).unwrap().active = Some(tokio::spawn(async move {
                let answer = Box::pin(peer.receive(probe, &actor)).await;
                (peer, cutoff, answer)
            }));
        }
        Ok(changed)
    }
    pub async fn sync(&mut self, full: bool) -> Result<bool> {
        let key = self.book.selected.clone();
        self.sync_space(&key, full).await
    }
    pub async fn sync_space(&mut self, key: &str, full: bool) -> Result<bool> {
        let actor = self.id();
        if self
            .book
            .spaces
            .get(key)
            .is_some_and(|c| c.view.grant(&actor, now()).is_err())
        {
            self.remove_access(key)?;
            anyhow::bail!("device authorization unavailable");
        }
        self.background.remove(key);
        let cutoff = self.cutoff();
        let peer = self.clients.get_mut(key).context("unknown space")?;
        let cache = self.book.spaces.get(key).context("unknown space")?;
        let mut probe = Probe::start(cutoff);
        probe.since = cache.view.revision;
        probe.epoch = cache.view.epoch;
        if !full && cache.history_from == cutoff {
            probe.previous.clone_from(&cache.checkpoint);
            probe.live = Some(cache.streams.cursors());
        }
        let answer = Box::pin(peer.fetch(probe, &actor, Some(&cache.view))).await?;
        let result = self.apply_update(key, cutoff, answer);
        if let Err(err) = &result
            && crate::link::trust_error(err)
            && let Some(client) = self.clients.get_mut(key)
        {
            client.fail(err);
        }
        result
    }
    fn apply_update(&mut self, key: &str, cutoff: u64, answer: Update) -> Result<bool> {
        let actor = self.id();
        let cache = self.book.spaces.get(key).context("unknown space")?;
        match answer {
            Update::Live(batch) => {
                let target = self.book.spaces.get_mut(key).context("unknown space")?;
                target
                    .streams
                    .apply(&target.view, &target.checkpoint, &batch, &actor, now())
                    .context("untrusted checkpoint")?;
                target.last_verified = now();
                Ok(true)
            }
            Update::Received(state) => {
                let crate::replica::Verified {
                    view,
                    pending,
                    root,
                } = *state;
                if cache.view.revision == view.revision
                    && cache.history_from == cutoff
                    && !cache.checkpoint.is_empty()
                {
                    ensure!(
                        cache.checkpoint == root
                            || crate::replica::root_matches(&view, &cache.checkpoint)?,
                        "untrusted checkpoint"
                    );
                }
                let deleted: Vec<_> = cache
                    .view
                    .sessions
                    .keys()
                    .filter(|id| !view.sessions.contains_key(*id))
                    .cloned()
                    .collect();
                let target = self.book.spaces.get_mut(key).unwrap();
                target.outbox.retain(|q| {
                    q.cmd
                        .action
                        .subject()
                        .is_none_or(|sid| view.sessions.contains_key(sid))
                });
                if target.view.epoch != view.epoch {
                    target.streams = Default::default();
                } else {
                    target.streams.retain(&view);
                }
                target.view = view;
                target.history_from = cutoff;
                target.checkpoint = root;
                target.pending = pending;
                target.last_verified = now();
                self.store.transaction(|db| {
                    for sid in deleted {
                        db.clear(&format!("draft/{key}/{sid}"))?;
                    }
                    db.set_book(&cached(key), target)
                })?;
                Ok(true)
            }
            Update::Unchanged => {
                cache.view.grant(&actor, now())?;
                self.book.spaces.get_mut(key).unwrap().last_verified = now();
                Ok(false)
            }
            Update::Revoked => {
                self.remove_access(key)?;
                anyhow::bail!("device authorization unavailable")
            }
        }
    }
    pub async fn earlier(&mut self) -> Result<View> {
        let actor = self.id();
        let cache = self.current()?;
        let mut probe = Probe::start(0);
        probe.since = cache.view.revision;
        probe.epoch = cache.view.epoch;
        let Update::Received(full) =
            Box::pin(self.connection()?.fetch(probe, &actor, None)).await?
        else {
            anyhow::bail!("device authorization unavailable")
        };
        ensure!(
            full.view.epoch == self.current()?.view.epoch,
            "authorization changed"
        );
        Ok(full.view)
    }
    pub fn days(&self) -> u64 {
        self.days
    }
    pub fn enqueue(&mut self, action: Action) -> Result<String> {
        let key = self.book.selected.clone();
        let actor = self.id();
        let cache = self.book.spaces.get_mut(&key).context("unknown space")?;
        let grant = cache.view.grant(&actor, now())?;
        ensure!(action.allowed_by(grant), "outside grant");
        ensure!(action.may_queue(), "live confirmation required");
        let cmd = Command::new(&cache.view, action, now());
        let id = cmd.id.clone();
        cache.outbox.push(Queued {
            cmd,
            status: Delivery::Local,
        });
        self.store.set_book(&cached(&key), cache)?;
        Ok(id)
    }
    pub async fn execute(&mut self, action: Action) -> Result<Receipt> {
        ensure!(!self.connection()?.blocked(), "trust check failed");
        ensure!(
            action.allowed_by(self.current()?.view.grant(&self.id(), now())?),
            "outside grant"
        );
        let cmd = Command::new(&self.current()?.view, action, now());
        let key = self.book.selected.clone();
        let cache = self.book.spaces.get_mut(&key).unwrap();
        cache.outbox.push(Queued {
            cmd: cmd.clone(),
            status: Delivery::Unconfirmed,
        });
        self.store.set_book(&cached(&key), cache)?;
        self.dispatch(&key, cmd).await
    }
    async fn dispatch(&mut self, key: &str, cmd: Command) -> Result<Receipt> {
        let client = self.clients.get_mut(key).context("unavailable")?;
        let cache = self.book.spaces.get_mut(key).context("missing cache")?;
        let op = cache
            .outbox
            .iter_mut()
            .find(|x| x.cmd.id == cmd.id)
            .context("unknown request")?;
        op.status = Delivery::Unconfirmed;
        self.store.set_book(&cached(key), cache)?;
        let id = cmd.id.clone();
        let result = client
            .call(Request::Execute(cmd))
            .await
            .context("delivery unconfirmed")?;
        if let Reply::Recorded(receipt) = result {
            ensure!(receipt.command == id, "wrong receipt");
            cache.outbox.retain(|q| q.cmd.id != id);
            self.store.set_book(&cached(key), cache)?;
            Ok(receipt)
        } else {
            cache
                .outbox
                .iter_mut()
                .find(|q| q.cmd.id == id)
                .unwrap()
                .status = Delivery::Rejected;
            self.store.set_book(&cached(key), cache)?;
            if matches!(result, Reply::Offline) {
                anyhow::bail!("server confirmation unavailable")
            }
            anyhow::bail!("operation rejected; refresh before retry")
        }
    }
    pub fn dismiss_rejections(&mut self) -> Result<()> {
        let key = self.book.selected.clone();
        let cache = self.book.spaces.get_mut(&key).context("unknown space")?;
        cache.outbox.retain(|q| q.status != Delivery::Rejected);
        self.store.set_book(&cached(&key), cache)
    }
    pub async fn stage_pending(&mut self) -> Result<usize> {
        let key = self.book.selected.clone();
        let actor = self.id();
        let client = self.clients.get_mut(&key).context("unavailable")?;
        let cache = self.book.spaces.get_mut(&key).context("unknown space")?;
        cache.view.grant(&actor, now())?;
        let mut channel = None;
        let mut count = 0;
        for index in 0..cache.outbox.len() {
            let item = &cache.outbox[index];
            if item.status != Delivery::Local {
                continue;
            }
            if item.cmd.expires <= now() || item.cmd.epoch != cache.view.epoch {
                cache.outbox[index].status = Delivery::Rejected;
                self.store.set_book(&cached(&key), cache)?;
                continue;
            }
            if client.link.server.is_none() {
                break;
            }
            if channel.is_none() {
                channel = Some(client.mailbox().await?);
            }
            let message = client.mail(&item.cmd)?;
            let expected = message.id.clone();
            cache.outbox[index].status = Delivery::Unconfirmed;
            self.store.set_book(&cached(&key), cache)?;
            let result = channel.as_mut().context("offline")?.send(message).await?;
            ensure!(
                result.status == 202 && result.id == expected,
                "unconfirmed or rejected response"
            );
            cache.outbox[index].status = Delivery::Staged;
            self.store.set_book(&cached(&key), cache)?;
            count += 1;
        }
        Ok(count)
    }
    pub async fn reconcile(&mut self) -> Result<usize> {
        self.reconcile_pending(true).await
    }
    pub async fn check_receipts(&mut self) -> Result<usize> {
        self.reconcile_pending(false).await
    }
    async fn reconcile_pending(&mut self, submit: bool) -> Result<usize> {
        let key = self.book.selected.clone();
        let pending = self.current()?.outbox.clone();
        let mut count = 0;
        for item in pending {
            let id = item.cmd.id.clone();
            let expired = item.cmd.expires <= now() || item.cmd.epoch != self.current()?.view.epoch;
            match item.status {
                Delivery::Rejected => continue,
                Delivery::Unconfirmed | Delivery::Staged => {
                    let answer = self
                        .connection()?
                        .call(Request::Inspect {
                            command: id.clone(),
                            epoch: item.cmd.epoch,
                            expires: item.cmd.expires,
                        })
                        .await?;
                    match answer {
                        Reply::Recorded(r) if r.command == id => {
                            let cache = self.book.spaces.get_mut(&key).unwrap();
                            cache.outbox.retain(|q| q.cmd.id != id);
                            self.store.set_book(&cached(&key), cache)?;
                            count += 1;
                            continue;
                        }
                        Reply::Conflict | Reply::Expired => {}
                        Reply::Missing => continue,
                        Reply::Denied => anyhow::bail!("device authorization unavailable"),
                        _ => anyhow::bail!("wrong receipt"),
                    }
                }
                Delivery::Local if !submit => continue,
                Delivery::Local if !expired => {
                    let result = self.dispatch(&key, item.cmd).await;
                    if let Err(err) = result {
                        if !self
                            .current()?
                            .outbox
                            .iter()
                            .any(|q| q.cmd.id == id && q.status == Delivery::Rejected)
                        {
                            return Err(err);
                        }
                    } else {
                        count += 1;
                    }
                    continue;
                }
                Delivery::Local => {}
            }
            let cache = self.book.spaces.get_mut(&key).unwrap();
            cache
                .outbox
                .iter_mut()
                .find(|q| q.cmd.id == id)
                .context("missing command")?
                .status = Delivery::Rejected;
            self.store.set_book(&cached(&key), cache)?;
        }
        Ok(count)
    }
}
