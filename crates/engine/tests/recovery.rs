use anyhow::{Result, ensure};
use melody_engine::{
    domain::{Action, Author, Role, id},
    recovery::{open_card, seal_card},
    sdk::Sdk,
    security::Recovery,
    station::{Setup, Station},
    store::Store,
    transport::{Frame, Identity, Listener, Mailbox, Op, StreamService, now},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recovery_requires_fresh_manager_witness_and_rotates_personal_spaces_independently()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let base = tmp.path();
    let mut old = Sdk::create(&base.join("creator"), &id())?;
    let fresh_pass = id();
    let mut replacement = Sdk::create(&base.join("replacement"), &fresh_pass)?;
    let mut delegated = Sdk::create(&base.join("other"), &id())?;
    let seed = Recovery::generate();
    let next = Recovery::generate();
    let server = Identity::create()?;
    let mailbox = Mailbox::open(base.join("cloud.sqlite"))?;
    let corrupt = Arc::new(AtomicBool::new(false));
    let lose_receipt = Arc::new(AtomicBool::new(false));
    let orphan = Arc::new(Mutex::new(None));
    let service = {
        let (cloud, bad, drop_ack, lost) = (
            mailbox.clone(),
            corrupt.clone(),
            lose_receipt.clone(),
            orphan.clone(),
        );
        StreamService::new(move |msg| {
            let (cloud, bad, drop_ack, lost) =
                (cloud.clone(), bad.clone(), drop_ack.clone(), lost.clone());
            async move {
                let op = msg.op();
                let key = msg.route.clone();
                let mut reply = cloud.exchange(msg).await?;
                if op == Op::Save && drop_ack.swap(false, Ordering::SeqCst) {
                    *lost.lock().unwrap() = Some(key);
                    reply.status = 503;
                }
                if op == Op::Load
                    && bad.load(Ordering::SeqCst)
                    && let Some(last) = reply.data.last_mut()
                {
                    *last ^= 1;
                }
                Ok(reply)
            }
        })
    };
    let broker = Listener::bind("127.0.0.1:0".parse()?, &server, service).await?;
    let target = server.endpoint(broker.address.to_string());
    let mut listeners = vec![];
    let mut records = vec![];
    for name in ["Meadow", "Sunlit"] {
        let setup = Setup {
            root: base.into(),
            instance: name.into(),
            label: name.into(),
            synthetic: true,
            lan: None,
            relay: Some(target.clone()),
            projects: vec![(name.into(), "sample".into())],
        };
        let mut station =
            Station::create(Store::create(&base.join(name), &id())?, setup, &old.id())?;
        let sid = station
            .ledger
            .view
            .sessions
            .values()
            .find(|s| s.title == name)
            .unwrap()
            .id
            .clone();
        let s = station.ledger.view.sessions.get_mut(&sid).unwrap();
        s.add(Author::Agent, format!("Only {name}"), "test", now());
        s.turn = Some("fiction".into());
        s.decide("fiction", "check only".into(), "verify".into(), 1, now())?;
        let shared = Arc::new(Mutex::new(station));
        let identity = shared.lock().unwrap().identity().clone();
        let local = Listener::bind(
            "127.0.0.1:0".parse()?,
            &identity,
            Station::service(&shared)?,
        )
        .await?;
        shared.lock().unwrap().set_lan(local.address.to_string())?;
        let mut link = shared.lock().unwrap().route();
        link.ipc = None;
        old.trust_local(link.clone(), shared.lock().unwrap().ledger.view.clone())?;
        listeners.push(local);
        let card = seal_card(&link, &seed)?;
        assert!(open_card(&card, &next).is_err());
        assert!(!card.windows(name.len()).any(|w| w == name.as_bytes()));
        let invitation = old.invite().await?;
        assert!(!delegated.begin_join(&invitation.code, "Additional").await?);
        old.sync(false).await?;
        old.authorize(&delegated.id(), Role::Owner, true).await?;
        assert!(delegated.poll_join().await?);
        assert!(delegated.configure_backup(&next).await.is_err());
        let initial = old.configure_backup(&seed).await?;
        let view = Sdk::restore_snapshot(&link, &seed, &initial).await?;
        assert!(view.jobs.is_empty() && view.devices.is_empty());
        assert!(view.sessions[&sid].approval.is_none());
        assert_eq!(view.sessions[&sid].messages[0].body, format!("Only {name}"));
        let original = mailbox.exchange(Frame::new(Op::Load, &initial)).await?;
        assert!(
            !original
                .data
                .windows(name.len())
                .any(|w| w == name.as_bytes())
        );
        old.execute(Action::Read {
            session: sid.clone(),
            seq: 1,
        })
        .await?;
        assert!(Sdk::restore_snapshot(&link, &seed, &initial).await.is_err());
        lose_receipt.store(true, Ordering::SeqCst);
        assert!(old.backup().await.is_err());
        let partial = orphan.lock().unwrap().take().unwrap();
        assert_eq!(
            mailbox
                .exchange(Frame::new(Op::Load, &partial))
                .await?
                .status,
            200
        );
        assert_eq!(
            mailbox
                .exchange(Frame::new(Op::Load, &initial))
                .await?
                .status,
            200
        );
        let mark = old.backup().await?;
        assert_eq!(
            mailbox
                .exchange(Frame::new(Op::Load, &partial))
                .await?
                .status,
            204
        );
        assert_ne!(initial, mark);
        assert_eq!(
            mailbox
                .exchange(Frame::new(Op::Load, &initial))
                .await?
                .status,
            204
        );
        let mut replay = Frame::new(Op::Save, &initial);
        replay.data = original.data;
        mailbox.exchange(replay).await?;
        assert!(Sdk::restore_snapshot(&link, &seed, &initial).await.is_err());
        records.push((link, card, mark, sid));
    }
    assert_ne!(
        *seed.backup_key(&records[0].0.space),
        *seed.backup_key(&records[1].0.space)
    );
    assert!(
        Sdk::restore_snapshot(&records[1].0, &seed, &records[0].2)
            .await
            .is_err()
    );
    for (i, (link, card, mark, sid)) in records.iter().enumerate() {
        let route = open_card(card, &seed)?;
        let original = mailbox.exchange(Frame::new(Op::Load, mark)).await?;
        let mut altered = Frame::new(Op::Save, mark);
        altered.data = original.data.clone();
        *altered.data.last_mut().unwrap() ^= 1;
        assert!(mailbox.exchange(altered).await.is_err());
        corrupt.store(true, Ordering::SeqCst);
        assert!(
            Box::pin(replacement.recover(route.clone(), &seed, &next, true))
                .await
                .is_err()
        );
        corrupt.store(false, Ordering::SeqCst);
        if i == 1 {
            mailbox.exchange(Frame::new(Op::Discard, mark)).await?;
            assert!(
                Box::pin(replacement.recover(route.clone(), &seed, &next, false))
                    .await
                    .is_err()
            );
        } else {
            let mut restore = Frame::new(Op::Save, mark);
            restore.data = original.data;
            mailbox.exchange(restore).await?;
        }
        assert!(
            Box::pin(replacement.recover(route.clone(), &seed, &seed, true))
                .await
                .is_err()
        );
        let restored = Box::pin(replacement.recover(route, &seed, &next, i == 1)).await?;
        assert_eq!(restored, i == 0);
        assert!(replacement.current()?.view.sessions[sid].approval.is_none());
        assert_eq!(replacement.current()?.view.devices.len(), 1);
        assert!(
            replacement
                .current()?
                .view
                .devices
                .contains_key(&replacement.id())
        );
        assert!(Sdk::restore_snapshot(link, &seed, mark).await.is_err());
        assert!(old.sync_space(&link.space, false).await.is_err());
        assert!(delegated.sync_space(&link.space, false).await.is_err());
        assert!(!old.book.spaces.contains_key(&link.space));
        assert!(!delegated.book.spaces.contains_key(&link.space));
        if i == 0 {
            ensure!(
                Sdk::restore_snapshot(&records[1].0, &seed, &records[1].2)
                    .await
                    .is_ok(),
                "unrelated space changed"
            )
        }
        let rotated = replacement.backup().await?;
        assert!(Sdk::restore_snapshot(link, &next, &rotated).await.is_ok());
    }
    let head = replacement.backup().await?;
    drop(listeners);
    drop(broker);
    assert!(
        Sdk::restore_snapshot(&records[1].0, &next, &head)
            .await
            .is_err()
    );
    drop(replacement);
    let replacement = Sdk::open(&base.join("replacement"), &fresh_pass)?;
    assert_eq!(replacement.book.spaces.len(), 2);
    Ok(())
}
