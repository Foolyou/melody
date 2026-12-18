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
        change: impl FnOnce(&mut Cache) -> Result<()>,
    ) -> Result<()> {
        (self.outbox, self.decisions) = db.write(|db| {
            let mut state = self.header(db)?;
            ensure!(
                state.view.epoch == self.view.epoch,
                "workspace changed, refresh before retry"
            );
            change(&mut state)?;
            state.trim_decisions();
            ensure!(
                state.outbox.iter().all(|q| q
                    .cmd
                    .action
                    .subject()
                    .is_none_or(|id| state.view.sessions.contains_key(id))),
                "session no longer available"
            );
            db.set(&cached(&self.link.space), &state)?;
            Ok((state.outbox, state.decisions))
        })?;
        Ok(())
    }

    fn append(&mut self, db: &Store, cmd: Command, status: Delivery) -> Result<()> {
        self.change_queue(db, |state| {
            let queue = &mut state.outbox;
            ensure!(
                !queue.iter().any(|q| q.cmd.id == cmd.id),
                "repeated command"
            );
            let review = if let Action::Decide {
                session,
                approval,
                fingerprint,
                ..
            } = &cmd.action
            {
                let expected = state
                    .view
                    .sessions
                    .get(session)
                    .and_then(|s| s.pending_approval(state.view.epoch, now()))
                    .filter(|a| a.id == *approval && a.fingerprint() == *fingerprint)
                    .context("operation rejected; refresh before retry")?;
                let duplicate = queue.iter().any(|item| {
                    item.status != Delivery::Rejected
                        && matches!(&item.cmd.action,Action::Decide{approval:id,..} if id==approval)
                }) || state
                    .decisions
                    .iter()
                    .any(|record| record.approval.id == *approval);
                ensure!(!duplicate, "decision pending");
                Some(Box::new(expected.clone()))
            } else {
                None
            };
            queue.push(Queued {
                cmd,
                status,
                review,
            });
            Ok(())
        })
    }

    fn recorded(&mut self, db: &Store, receipt: &Receipt, from: Delivery) -> Result<()> {
        self.change_queue(db, |state| {
            let queue = &mut state.outbox;
            let Some(index) = queue.iter().position(|q| q.cmd.id == receipt.command) else {
                return Ok(());
            };
            ensure!(queue[index].status == from, "delivery status changed");
            let item = queue.remove(index);
            if let Action::Decide {
                session,
                approval,
                fingerprint,
                allow,
            } = item.cmd.action
            {
                ensure!(session == receipt.object, "wrong receipt");
                if let Some(review) = item.review {
                    ensure!(
                        review.id == approval && review.fingerprint() == fingerprint,
                        "approval mismatch"
                    );
                    state.decisions.push(DecisionReceipt {
                        receipt: receipt.clone(),
                        approval: *review,
                        allowed: allow,
                    });
                }
            }
            Ok(())
        })
    }

    fn transition(&mut self, db: &Store, id: &str, from: Delivery, to: Delivery) -> Result<()> {
        self.change_queue(db, |state| {
            let item = state
                .outbox
                .iter_mut()
                .find(|q| q.cmd.id == id)
                .context("command no longer pending")?;
            ensure!(item.status == from, "delivery status changed");
            item.status = to;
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
            cache.recorded(&self.store, &receipt, Delivery::Unconfirmed)?;
            Ok(receipt)
        } else {
            cache.transition(&self.store, &id, Delivery::Unconfirmed, Delivery::Rejected)?;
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
        cache.change_queue(&self.store, |state| {
            state.outbox.retain(|q| q.status != Delivery::Rejected);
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
                cache.transition(&self.store, id, Delivery::Local, Delivery::Rejected)?;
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
            cache.transition(&self.store, id, Delivery::Local, Delivery::Unconfirmed)?;
            let result = channel.as_mut().context("offline")?.send(message).await?;
            ensure!(
                result.status == 202 && result.id == expected,
                "unconfirmed or rejected response"
            );
            cache.transition(&self.store, id, Delivery::Unconfirmed, Delivery::Staged)?;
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
                            cache.recorded(&self.store, &r, item.status)?;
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
                        .transition(&self.store, &id, Delivery::Local, Delivery::Unconfirmed)?;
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
            cache.transition(&self.store, &id, item.status, Delivery::Rejected)?;
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::station::{Setup, Station};

    #[test]
    fn unresolved_approval_is_reserved_in_the_same_write_as_the_command() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut ui = Sdk::create(&temp.path().join("app"), &id())?;
        let manager = Station::create(
            Store::create(&temp.path().join("station"), &id())?,
            Setup {
                root: temp.path().into(),
                instance: "station".into(),
                label: "Example".into(),
                synthetic: true,
                projects: vec![("Sample".into(), "sample".into())],
                relay: None,
                lan: None,
            },
            &ui.id(),
        )?;
        let mut view = manager.ledger.view.clone();
        let at = now();
        let session = view.sessions.values_mut().next().unwrap();
        session.turn = Some("turn".into());
        let request = session.decide("turn", "sample".into(), "example".into(), view.epoch, at)?;
        let key = session.id.clone();
        let approval = session.pending_approval(view.epoch, at).unwrap();
        let fingerprint = approval.fingerprint();
        assert!(
            session
                .pending_approval(view.epoch, approval.expires)
                .is_none()
        );
        assert!(session.pending_approval(view.epoch + 1, at).is_none());
        ui.trust_local(manager.route(), view)?;
        let mut first = ui.current()?.clone();
        let mut other = first.clone();
        let decide = |fingerprint: String, allow| {
            Command::new(
                &ui.current().unwrap().view,
                Action::Decide {
                    session: key.clone(),
                    approval: request.clone(),
                    fingerprint,
                    allow,
                },
                at,
            )
        };
        assert!(
            first
                .append(&ui.store, decide(id(), true), Delivery::Unconfirmed)
                .is_err()
        );
        let selected = decide(fingerprint.clone(), false);
        first.append(&ui.store, selected.clone(), Delivery::Unconfirmed)?;
        for allow in [false, true] {
            assert!(
                other
                    .append(
                        &ui.store,
                        decide(fingerprint.clone(), allow),
                        Delivery::Unconfirmed
                    )
                    .is_err()
            );
        }
        let durable = other.header(&ui.store)?;
        assert_eq!(durable.outbox.len(), 1);
        assert_eq!(durable.outbox[0].cmd.id, selected.id);
        let mut receipt = Receipt {
            command: selected.id,
            object: id(),
            version: 2,
            when: at,
        };
        assert!(
            other
                .recorded(&ui.store, &receipt, Delivery::Unconfirmed)
                .is_err()
        );
        assert_eq!(other.header(&ui.store)?.outbox.len(), 1);
        receipt.object = key.clone();
        other.recorded(&ui.store, &receipt, Delivery::Unconfirmed)?;
        assert!(
            first
                .append(
                    &ui.store,
                    decide(fingerprint.clone(), true),
                    Delivery::Unconfirmed
                )
                .is_err()
        );
        let mut stored = first.header(&ui.store)?;
        assert!(stored.outbox.is_empty());
        assert_eq!(stored.decisions.len(), 1);
        let record = &stored.decisions[0];
        assert!(!record.allowed);
        assert_eq!(record.approval.fingerprint(), fingerprint);
        assert_eq!(record.receipt.command, receipt.command);
        stored.decisions = (1..=105)
            .map(|version| {
                let mut item = record.clone();
                item.receipt.version = version;
                item.receipt.command = id();
                item
            })
            .collect();
        stored.trim_decisions();
        assert_eq!(stored.decisions.len(), 100);
        assert_eq!(stored.decisions[0].receipt.version, 105);
        assert_eq!(stored.decisions[99].receipt.version, 6);
        let mut rotated = first.header(&ui.store)?;
        rotated.view.epoch += 1;
        rotated.trim_decisions();
        assert!(rotated.decisions.is_empty());
        stored.history_from = at + 1;
        stored.trim_decisions();
        assert!(stored.decisions.is_empty());
        let mut revoked = first.header(&ui.store)?;
        revoked.view.sessions.clear();
        revoked.trim_decisions();
        assert!(revoked.decisions.is_empty());
        Ok(())
    }
}
