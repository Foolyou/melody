mod outbox;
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
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    #[default]
    Unrecorded,
    Workstation,
    Manager,
    Invitation,
    Recovery,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Cache {
    #[serde(default)]
    pub origin: Origin,
    pub link: Link,
    pub view: View,
    pub last_verified: u64,
    pub history_from: u64,
    #[serde(default)]
    checkpoint: String,
    pub pending: Vec<Candidate>,
    pub outbox: Vec<Queued>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DecisionReceipt>,
    #[serde(skip)]
    streams: crate::replica::live::Streams,
}
impl Cache {
    fn trim_decisions(&mut self) {
        self.decisions.retain(|r| {
            r.approval.epoch == self.view.epoch
                && r.receipt.when >= self.history_from
                && self.view.sessions.contains_key(&r.receipt.object)
        });
        self.decisions
            .sort_by_key(|r| std::cmp::Reverse((r.receipt.version, r.receipt.when)));
        self.decisions.truncate(100);
        for entry in &mut self.outbox {
            if entry.cmd.epoch != self.view.epoch
                || entry.cmd.issued < self.history_from
                || entry.status == Delivery::Rejected
            {
                entry.review = None;
            }
        }
    }
    pub fn previews(&self) -> BTreeMap<String, Message> {
        self.streams.rows(&self.view)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Queued {
    pub cmd: Command,
    pub status: Delivery,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review: Option<Box<Approval>>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct DecisionReceipt {
    pub receipt: Receipt,
    pub approval: Approval,
    pub allowed: bool,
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
#[derive(Clone)]
pub struct JoinPreview {
    pub id: String,
    pub server: String,
    pub fingerprint: String,
    pub manager: String,
    pub space: String,
    pub expires: u64,
}

struct PendingJoin {
    review: Option<JoinPreview>,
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
    #[cfg(target_os = "ios")]
    return crate::ios::protect(bytes, _protect).context("device key unavailable");
    #[cfg(not(any(windows, target_os = "android", target_os = "ios")))]
    Ok(Zeroizing::new(bytes.to_vec()))
}
impl Sdk {
    pub fn create(dir: &Path, password: &str) -> Result<Self> {
        melody_security::VaultHeader::validate_password(password)?;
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
        let days = Self::storage_days(&store)?;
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
        let previous = self.book.selected.clone();
        self.focus(space)?;
        if let Err(error) = self.store.write(|db| {
            let mut index = db.get::<Index>("index")?.context("unknown space")?;
            ensure!(
                index.spaces.iter().any(|id| id == space),
                "device authorization unavailable"
            );
            let cache = self.current()?.header(db)?;
            cache.view.grant(&self.id(), now())?;
            index.selected = space.into();
            db.set("index", &index)?;
            Ok(())
        }) {
            self.book.selected = previous;
            return Err(error);
        }
        Ok(())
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
            Origin::Workstation,
        )
    }
    #[cfg(any(windows, target_os = "linux"))]
    pub async fn probe_manager(&mut self) -> Result<(String, Node)> {
        let existing = self.current()?;
        ensure!(existing.link.server.is_some(), "external server required");
        let mut client = Client::new(existing.link.clone(), self.device.clone());
        client.force_relay = true;
        let actor = self.id();
        let Update::Received(state) =
            Box::pin(client.fetch(Probe::start(now()), &actor, None)).await?
        else {
            anyhow::bail!("manager not verified")
        };
        state.view.grant(&actor, now())?;
        ensure!(
            state.view.id == existing.view.id
                && state.view.epoch >= existing.view.epoch
                && state.view.revision >= existing.view.revision
                && client.route() == Some(crate::link::Route::Server),
            "manager not verified"
        );
        let node = state
            .view
            .nodes
            .get(&client.link.peer.id())
            .context("manager not authorized")?;
        ensure!(node.current(now()), "manager unavailable");
        Ok((client.description(), node.clone()))
    }
    #[cfg(any(windows, target_os = "linux"))]
    pub async fn connect_manager(&mut self, link: Link) -> Result<()> {
        let current = self.current()?;
        ensure!(
            current.view.grant(&self.id(), now())?.admin(),
            "trusted space required"
        );
        let endpoint = current
            .link
            .server
            .clone()
            .context("external server required")?;
        self.connect_manager_at(link, endpoint).await
    }
    #[cfg(any(windows, target_os = "linux"))]
    pub async fn connect_manager_at(
        &mut self,
        mut link: Link,
        endpoint: crate::transport::Endpoint,
    ) -> Result<()> {
        endpoint.validate()?;
        let actor = self.id();
        ensure!(
            link.ipc.is_none()
                && link.lan.is_none()
                && link.server.is_none()
                && crate::transport::un64(&link.space)?.len() == 16
                && crate::transport::un64(&link.mailbox)?.len() == 32
                && !self.book.spaces.contains_key(&link.space),
            "invalid manager link"
        );
        link.server = Some(endpoint);
        let mut client = Client::new(link, self.device.clone());
        let Update::Received(state) =
            Box::pin(client.fetch(Probe::start(self.cutoff()), &actor, None)).await?
        else {
            anyhow::bail!("manager not verified")
        };
        ensure!(
            state.view.grant(&actor, now())?.admin()
                && state.view.nodes.contains_key(&client.link.peer.id()),
            "setup rejected"
        );
        self.insert(
            client,
            state.view,
            state.pending,
            state.root,
            Origin::Manager,
        )
    }
    pub(crate) fn insert(
        &mut self,
        client: Client,
        view: View,
        pending: Vec<Candidate>,
        checkpoint: String,
        origin: Origin,
    ) -> Result<()> {
        let key = client.link.space.clone();
        ensure!(
            view.id == key && !self.book.spaces.contains_key(&key),
            "existing space or identity mismatch"
        );
        view.grant(&self.id(), now())?;
        let mut cache = Cache {
            origin,
            view,
            link: client.link.clone(),
            pending,
            last_verified: now(),
            history_from: self.cutoff(),
            checkpoint,
            outbox: vec![],
            decisions: vec![],
            streams: Default::default(),
        };
        cache.view.trim_cache(cache.history_from);
        self.store.write(|db| {
            let mut index = db.get::<Index>("index")?.unwrap_or_default();
            ensure!(!index.spaces.contains(&key), "space already present");
            db.set_book(&cached(&key), &cache)?;
            index.spaces.push(key.clone());
            index.spaces.sort();
            index.selected.clone_from(&key);
            db.set("index", &index)
        })?;
        self.book.selected.clone_from(&key);
        self.book.spaces.insert(key.clone(), cache);
        self.clients.insert(key, client);
        Ok(())
    }
    fn storage_days(db: &Store) -> Result<u64> {
        Ok(db.get::<u64>("days")?.unwrap_or(
            if cfg!(any(target_os = "android", target_os = "ios")) {
                90
            } else {
                0
            },
        ))
    }
    pub fn set_days(&mut self, days: u64) -> Result<()> {
        ensure!(days <= 36500, "invalid range");
        let cutoff = Self::since(days);
        let mut spaces = self.book.spaces.clone();
        self.store.write(|db| {
            let index = db.get::<Index>("index")?.unwrap_or_default();
            ensure!(
                spaces.keys().eq(index.spaces.iter()),
                "workspace membership changed"
            );
            for (key, cache) in &mut spaces {
                let saved = cache.header(db)?;
                saved.view.grant(&self.id(), now())?;
                ensure!(
                    saved.view.epoch == cache.view.epoch
                        && saved.view.revision == cache.view.revision,
                    "workspace changed, refresh before retry"
                );
                cache.outbox = saved.outbox;
                cache.decisions = saved.decisions;
                cache.view.trim_cache(cutoff);
                cache.history_from = cache.history_from.max(cutoff);
                cache.trim_decisions();
                cache.checkpoint.clear();
                db.set_book(&cached(key), cache)?;
            }
            db.set("days", &days)
        })?;
        self.book.spaces = spaces;
        self.days = days;
        self.background.clear();
        Ok(())
    }
    pub(crate) fn cutoff(&self) -> u64 {
        Self::since(self.days)
    }
    fn since(days: u64) -> u64 {
        if days == 0 {
            0
        } else {
            (now() / 86400).saturating_sub(days - 1) * 86400
        }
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
        self.store.write(|db| {
            let saved = self.current()?.header(db)?;
            saved.view.grant(&self.id(), now())?;
            ensure!(
                saved.view.sessions.contains_key(session),
                "session unavailable"
            );
            db.set(&key, edit)
        })
    }
    pub fn draft(&self, session: &str) -> Result<Edit> {
        let key = self.draft_key(session)?;
        self.store.atomic(|db| {
            let who = self.id();
            let saved = self.current()?.header(db)?;
            saved.view.grant(&who, now())?;
            let s = saved
                .view
                .sessions
                .get(session)
                .context("session unavailable")?;
            if let Some(local) = db.get::<Edit>(&key)? {
                return Ok(local);
            }
            if let Some(d) = s.drafts.iter().find(|d| d.device == who) {
                return Ok(Edit {
                    body: d.body.clone(),
                    target: d.target.clone(),
                    changed: false,
                });
            }
            Ok(Edit::empty(s))
        })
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
    pub async fn inspect_invitation(&mut self, code: &str, name: &str) -> Result<JoinPreview> {
        valid_text(name, 100)?;
        ensure!(self.join.is_none(), "invitation already in progress");
        let (link, proof, deadline) = Invitation::resolve(code).await?;
        ensure!(
            !self.book.spaces.contains_key(&link.space),
            "already joined"
        );
        let endpoint = link
            .server
            .as_ref()
            .or(link.lan.as_ref())
            .context("invalid invitation")?;
        let preview = JoinPreview {
            id: id(),
            server: endpoint.address.clone(),
            fingerprint: crate::transport::digest(crate::transport::un64(&endpoint.certificate)?),
            manager: link.peer.id(),
            space: link.space.clone(),
            expires: deadline,
        };
        self.join = Some(PendingJoin {
            review: Some(preview.clone()),
            proof: Zeroizing::new(proof),
            deadline,
            name: name.into(),
            client: Client::new(link, self.device.clone()),
        });
        Ok(preview)
    }
    pub fn invitation_preview(&self) -> Option<&JoinPreview> {
        self.join.as_ref()?.review.as_ref()
    }
    pub async fn confirm_join(&mut self, id: &str) -> Result<bool> {
        let pending = self.join.as_mut().context("not joining")?;
        ensure!(
            pending
                .review
                .as_ref()
                .is_some_and(|review| review.id == id),
            "invalid invitation"
        );
        pending.review = None;
        self.poll_join().await
    }
    pub async fn begin_join(&mut self, code: &str, name: &str) -> Result<bool> {
        let preview = self.inspect_invitation(code, name).await?;
        self.confirm_join(&preview.id).await
    }
    pub fn joining(&self) -> bool {
        self.join.as_ref().is_some_and(|join| join.review.is_none())
    }
    pub fn cancel_join(&mut self) {
        self.join = None;
    }
    pub async fn poll_join(&mut self) -> Result<bool> {
        let actor = self.id();
        let cutoff = self.cutoff();
        let join = self.join.as_mut().context("not joining")?;
        ensure!(join.review.is_none(), "invitation not confirmed");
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
                    self.insert(
                        join.client,
                        state.view,
                        state.pending,
                        state.root,
                        Origin::Invitation,
                    )?;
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
    pub fn background_status(&self, key: &str) -> Option<bool> {
        self.background
            .get(key)
            .filter(|watch| watch.next != 0)
            .map(|watch| watch.available)
    }
    pub fn verified(&self, key: &str) -> bool {
        self.background_status(key) == Some(true)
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
                changed |= watch.next == 0;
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
                let mut next = Cache {
                    origin: cache.origin,
                    link: cache.link.clone(),
                    view,
                    pending,
                    last_verified: now(),
                    checkpoint: root,
                    history_from: cutoff,
                    outbox: vec![],
                    decisions: vec![],
                    streams: Default::default(),
                };
                self.store.write(|db| {
                    let saved = cache.header(db)?;
                    ensure!(
                        Self::storage_days(db)? == self.days,
                        "local retention settings changed"
                    );
                    ensure!(
                        saved.view.epoch <= next.view.epoch
                            && saved.view.revision <= next.view.revision,
                        "newer local checkpoint available"
                    );
                    if saved.view.revision == next.view.revision
                        && saved.history_from == cutoff
                        && !saved.checkpoint.is_empty()
                    {
                        ensure!(
                            saved.checkpoint == next.checkpoint
                                || crate::replica::root_matches(&next.view, &saved.checkpoint)?,
                            "untrusted checkpoint"
                        );
                    }
                    for sid in saved.view.sessions.keys() {
                        if !next.view.sessions.contains_key(sid) {
                            db.clear(&format!("draft/{key}/{sid}"))?;
                        }
                    }
                    next.outbox = saved.outbox;
                    next.decisions = saved.decisions;
                    next.trim_decisions();
                    next.outbox.retain(|q| {
                        q.cmd
                            .action
                            .subject()
                            .is_none_or(|sid| next.view.sessions.contains_key(sid))
                    });
                    db.set_book(&cached(key), &next)
                })?;
                let target = self.book.spaces.get_mut(key).context("missing cache")?;
                if target.view.epoch == next.view.epoch {
                    next.streams = std::mem::take(&mut target.streams);
                    next.streams.retain(&next.view);
                }
                *target = next;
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
}
