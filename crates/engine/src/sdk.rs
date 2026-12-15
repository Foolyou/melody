use crate::{
    domain::*,
    link::{Candidate, Client, Invitation, Link, Reply, Request},
    replica::{Probe, Update},
    security::{Device, Recovery, lock, unlock},
    store::Store,
    transport::{Channel, Frame, Mode, Op, digest, now, random},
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
    join: Option<PendingJoin>,
    days: u64,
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
        Ok(Self {
            store,
            device,
            book,
            clients,
            join: None,
            days,
        })
    }
    pub fn change_password(&self, old: &str, new: &str) -> Result<()> {
        self.store.rotate(old, new)
    }
    pub fn id(&self) -> String {
        self.device.public().id()
    }
    pub fn current(&self) -> Result<&Cache> {
        self.book
            .spaces
            .get(&self.book.selected)
            .context("choose a space")
    }
    pub fn route(&self) -> String {
        self.clients
            .get(&self.book.selected)
            .map(Client::description)
            .unwrap_or_default()
    }
    pub fn select(&mut self, space: &str) -> Result<()> {
        ensure!(self.book.spaces.contains_key(space), "unknown space");
        self.book.selected = space.into();
        self.persist()
    }
    pub fn connection(&mut self) -> Result<&mut Client> {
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
    fn insert(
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
        self.book.selected = key.clone();
        let mut cache = Cache {
            view,
            link: client.link.clone(),
            pending,
            last_verified: now(),
            history_from: self.cutoff(),
            checkpoint,
            outbox: vec![],
        };
        cache.view.trim_cache(cache.history_from);
        self.book.spaces.insert(key.clone(), cache);
        self.clients.insert(key, client);
        self.persist()
    }
    pub fn set_days(&mut self, days: u64) -> Result<()> {
        ensure!(days <= 36500, "invalid range");
        self.store.set("days", &days)?;
        self.days = days;
        let cutoff = self.cutoff();
        for cache in self.book.spaces.values_mut() {
            cache.view.trim_cache(cutoff);
            cache.history_from = cache.history_from.max(cutoff);
            cache.checkpoint.clear();
        }
        self.persist()
    }
    fn cutoff(&self) -> u64 {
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
        ensure!(
            self.current()?
                .pending
                .iter()
                .any(|r| r.id == id && r.expires > now()),
            "not pending"
        );
        let reply = self
            .connection()?
            .call(Request::Authorize {
                id: id.into(),
                role,
                allow,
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
    pub async fn sync(&mut self, full: bool) -> Result<bool> {
        let key = self.book.selected.clone();
        self.sync_space(&key, full).await
    }
    pub async fn sync_space(&mut self, key: &str, full: bool) -> Result<bool> {
        let actor = self.id();
        let cutoff = self.cutoff();
        let peer = self.clients.get_mut(key).context("unknown space")?;
        let cache = self.book.spaces.get(key).context("unknown space")?;
        let mut probe = Probe::start(cutoff);
        probe.since = cache.view.revision;
        probe.epoch = cache.view.epoch;
        if !full && cache.history_from == cutoff {
            probe.previous.clone_from(&cache.checkpoint);
        }
        let answer = Box::pin(peer.fetch(probe, &actor, Some(&cache.view))).await?;
        match answer {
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
                    ensure!(cache.checkpoint == root, "untrusted checkpoint");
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
                for sid in cache.view.sessions.keys() {
                    self.store.clear(&format!("draft/{key}/{sid}"))?;
                }
                self.book.spaces.remove(key);
                self.clients.remove(key);
                if self.book.selected == key {
                    self.book.selected =
                        self.book.spaces.keys().next().cloned().unwrap_or_default();
                }
                self.store.clear_book(&cached(key))?;
                self.store.clear(&format!("backup/{key}"))?;
                self.persist()?;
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
        ensure!(
            grant.role != Role::Viewer || matches!(action, Action::Read { .. }),
            "read only"
        );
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
        self.current()?.view.grant(&self.id(), now())?;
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
        let result = client.call(Request::Execute(cmd)).await?;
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
    pub async fn configure_backup(&mut self, recovery: &Recovery) -> Result<String> {
        let space = &self.book.selected;
        ensure!(
            self.current()?.view.grant(&self.id(), now())?.admin(),
            "owner required"
        );
        let key = recovery.backup_key(space);
        self.store.set(&format!("backup/{space}"), &*key)?;
        self.backup().await
    }
    pub async fn backup(&mut self) -> Result<String> {
        let space = self.book.selected.clone();
        let key = Zeroizing::new(
            self.store
                .get::<[u8; 32]>(&format!("backup/{space}"))?
                .context("backup not configured")?,
        );
        self.sync(true).await?;
        let cache = self.current()?;
        ensure!(
            cache.view.grant(&self.id(), now())?.admin() && cache.history_from == 0,
            "complete history required"
        );
        let endpoint = cache.link.server.as_ref().context("no backup server")?;
        let route = digest(&key[..]);
        let raw = Zeroizing::new(serde_json::to_vec(&cache.view)?);
        let mut req = Frame::new(Op::Save, &route);
        req.data = lock(&key, space.as_bytes(), &raw)?;
        let mark = digest(&req.data);
        Channel::connect(endpoint, Mode::Auto)
            .await?
            .send(req)
            .await?;
        self.store.set(&format!("mark/{space}"), &mark)?;
        Ok(mark)
    }
    pub async fn restore_snapshot(link: &Link, recovery: &Recovery, mark: &str) -> Result<View> {
        let key = recovery.backup_key(&link.space);
        let endpoint = link.server.as_ref().context("no backup server")?;
        let frame = Frame::new(Op::Load, digest(&key[..]));
        let reply = Channel::connect(endpoint, Mode::Auto)
            .await?
            .send(frame)
            .await?;
        ensure!(digest(&reply.data) == mark, "untrusted checkpoint");
        let data = unlock(&key, link.space.as_bytes(), &reply.data)?;
        let mut view: View = serde_json::from_slice(&data)?;
        ensure!(view.id == link.space, "wrong space");
        view.devices.clear();
        view.jobs.clear();
        view.epoch += 1;
        for s in view.sessions.values_mut() {
            if s.state.busy() {
                s.state = State::Unconfirmed;
            }
            s.current_job = None;
            s.approval = None;
            s.turn = None;
        }
        Ok(view)
    }
}
