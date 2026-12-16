use super::*;

impl Cache {
    pub(super) fn header(&self, db: &Store) -> Result<Self> {
        let state = db
            .get::<Self>(&cached(&self.link.space))?
            .context("device authorization unavailable")?;
        ensure!(
            state.view.id == self.link.space && state.link.peer == self.link.peer,
            "workspace identity changed"
        );
        Ok(state)
    }

    fn change_queue(
        &mut self,
        db: &Store,
        change: impl FnOnce(&mut Vec<Queued>) -> Result<()>,
    ) -> Result<()> {
        self.outbox = db.write(|db| {
            let mut state = self.header(db)?;
            ensure!(
                state.view.epoch == self.view.epoch,
                "workspace changed, refresh before retry"
            );
            change(&mut state.outbox)?;
            ensure!(
                state.outbox.iter().all(|q| q
                    .cmd
                    .action
                    .subject()
                    .is_none_or(|id| state.view.sessions.contains_key(id))),
                "session no longer available"
            );
            db.set(&cached(&self.link.space), &state)?;
            Ok(state.outbox)
        })?;
        Ok(())
    }

    fn append(&mut self, db: &Store, cmd: Command, status: Delivery) -> Result<()> {
        self.change_queue(db, |queue| {
            ensure!(
                !queue.iter().any(|q| q.cmd.id == cmd.id),
                "repeated command"
            );
            queue.push(Queued { cmd, status });
            Ok(())
        })
    }

    fn transition(
        &mut self,
        db: &Store,
        id: &str,
        from: Delivery,
        to: Option<Delivery>,
    ) -> Result<()> {
        self.change_queue(db, |queue| {
            let position = queue.iter().position(|q| q.cmd.id == id);
            let Some(index) = position else {
                ensure!(to.is_none(), "command no longer pending");
                return Ok(());
            };
            ensure!(queue[index].status == from, "delivery status changed");
            if let Some(state) = to {
                queue[index].status = state;
            } else {
                queue.remove(index);
            }
            Ok(())
        })
    }
}

impl Sdk {
    pub fn enqueue(&mut self, action: Action) -> Result<String> {
        let actor = self.id();
        let cache = self
            .book
            .spaces
            .get_mut(&self.book.selected)
            .context("unknown space")?;
        let grant = cache.view.grant(&actor, now())?;
        ensure!(action.allowed_by(grant), "outside grant");
        ensure!(action.may_queue(), "live confirmation required");
        let cmd = Command::new(&cache.view, action, now());
        let id = cmd.id.clone();
        cache.append(&self.store, cmd, Delivery::Local)?;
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
        let cache = self.book.spaces.get_mut(&key).context("missing cache")?;
        cache.append(&self.store, cmd.clone(), Delivery::Unconfirmed)?;
        self.dispatch(&key, cmd).await
    }

    async fn dispatch(&mut self, key: &str, cmd: Command) -> Result<Receipt> {
        let client = self.clients.get_mut(key).context("unavailable")?;
        let cache = self.book.spaces.get_mut(key).context("missing cache")?;
        let id = cmd.id.clone();
        let result = client
            .call(Request::Execute(cmd))
            .await
            .context("delivery unconfirmed")?;
        if let Reply::Recorded(receipt) = result {
            ensure!(receipt.command == id, "wrong receipt");
            cache.transition(&self.store, &id, Delivery::Unconfirmed, None)?;
            Ok(receipt)
        } else {
            cache.transition(
                &self.store,
                &id,
                Delivery::Unconfirmed,
                Some(Delivery::Rejected),
            )?;
            if matches!(result, Reply::Offline) {
                anyhow::bail!("server confirmation unavailable")
            }
            anyhow::bail!("operation rejected; refresh before retry")
        }
    }

    pub fn dismiss_rejections(&mut self) -> Result<()> {
        let cache = self
            .book
            .spaces
            .get_mut(&self.book.selected)
            .context("unknown space")?;
        cache.change_queue(&self.store, |queue| {
            queue.retain(|q| q.status != Delivery::Rejected);
            Ok(())
        })
    }

    pub async fn stage_pending(&mut self) -> Result<usize> {
        let actor = self.id();
        let key = &self.book.selected;
        let client = self.clients.get_mut(key).context("unavailable")?;
        let cache = self.book.spaces.get_mut(key).context("unknown space")?;
        cache.view.grant(&actor, now())?;
        cache.outbox = cache.header(&self.store)?.outbox;
        let mut channel = None;
        let mut count = 0;
        for item in cache.outbox.clone() {
            if item.status != Delivery::Local {
                continue;
            }
            let id = &item.cmd.id;
            if item.cmd.expires <= now() || item.cmd.epoch != cache.view.epoch {
                cache.transition(&self.store, id, Delivery::Local, Some(Delivery::Rejected))?;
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
            cache.transition(
                &self.store,
                id,
                Delivery::Local,
                Some(Delivery::Unconfirmed),
            )?;
            let result = channel.as_mut().context("offline")?.send(message).await?;
            ensure!(
                result.status == 202 && result.id == expected,
                "unconfirmed or rejected response"
            );
            cache.transition(
                &self.store,
                id,
                Delivery::Unconfirmed,
                Some(Delivery::Staged),
            )?;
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
        let pending = self.current()?.header(&self.store)?.outbox;
        self.book
            .spaces
            .get_mut(&key)
            .context("missing cache")?
            .outbox = pending.clone();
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
                            cache.transition(&self.store, &id, item.status, None)?;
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
                    self.book
                        .spaces
                        .get_mut(&key)
                        .context("missing cache")?
                        .transition(
                            &self.store,
                            &id,
                            Delivery::Local,
                            Some(Delivery::Unconfirmed),
                        )?;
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
            cache.transition(&self.store, &id, item.status, Some(Delivery::Rejected))?;
        }
        Ok(count)
    }
}
