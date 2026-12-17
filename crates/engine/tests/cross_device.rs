use anyhow::Result;
use melody_engine::{
    domain::{Action, Role, State, id},
    link::{Client, Invitation, Reply, Request, relay_service},
    sdk::Sdk,
    security::{Device, Recovery, random},
    station::{Setup, Station},
    store::Store,
    transport::{Identity, Listener, Mailbox, Mode, now},
};
use std::sync::{Arc, Mutex};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn trusted_onboarding_is_scoped_and_revocable() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let server = Identity::create()?;
    let dbfile = dir.join("server.sqlite");
    let broker = Listener::bind(
        "127.0.0.1:0".parse()?,
        &server,
        Mailbox::open(&dbfile)?.service(),
    )
    .await?;
    let target = server.endpoint(broker.address.to_string());
    let mut owner = Sdk::create(&dir.join("desktop"), &id())?;
    let pass = id();
    let mut mobile = Sdk::create(&dir.join("mobile"), &pass)?;
    let setup = Setup {
        root: dir.into(),
        instance: "test".into(),
        label: "Local".into(),
        projects: vec![
            ("Alpha".into(), "fiction/a".into()),
            ("Beta".into(), "fiction/b".into()),
        ],
        relay: Some(target.clone()),
        lan: None,
        synthetic: true,
    };
    let mut station = Station::create(
        Store::create(&dir.join("manager"), &id())?,
        setup,
        &owner.id(),
    )?;
    station.set_node(true, ["codex".into()].into())?;
    let master = Arc::new(Mutex::new(station));
    let rpc = Station::service(&master)?;
    let identity = master.lock().unwrap().identity().clone();
    let direct = Listener::bind("127.0.0.1:0".parse()?, &identity, rpc.clone()).await?;
    master.lock().unwrap().set_lan(direct.address.to_string())?;
    let mut link = master.lock().unwrap().route();
    link.ipc = None;
    let route = link.mailbox.clone();
    let forward = tokio::spawn(async move { relay_service(&target, &route, rpc).await });
    owner.trust_local(link.clone(), master.lock().unwrap().ledger.view.clone())?;
    let invite = owner.invite().await?;
    let damaged = invite.code.replacen("M2 ", "M1 ", 1);
    assert!(Invitation::resolve(&damaged).await.is_err());
    let mut tampered = invite.code.to_string();
    let n = tampered.rfind(' ').unwrap() + 1;
    let patch = if &tampered[n..n + 1] == "B" { "A" } else { "B" };
    tampered.replace_range(n..n + 1, patch);
    assert!(Invitation::resolve(&tampered).await.is_err());
    let mut guest = Client::new(link.clone(), Arc::new(Device::from_seed(&random())));
    guest.force_relay = true;
    assert!(matches!(
        guest
            .call(Request::Sync(melody_engine::replica::Probe::start(0)))
            .await?,
        Reply::Denied
    ));
    let preview = mobile.inspect_invitation(&invite.code, "Android").await?;
    assert_eq!(preview.manager, link.peer.id());
    assert_eq!(preview.space, link.space);
    assert_eq!(preview.expires, invite.until);
    assert!(!mobile.joining());
    assert!(mobile.poll_join().await.is_err());
    assert!(mobile.confirm_join(&id()).await.is_err());
    owner.sync(false).await?;
    assert!(owner.current()?.pending.is_empty());
    assert!(!mobile.confirm_join(&preview.id).await?);
    assert!(mobile.invitation_preview().is_none());
    assert!(mobile.confirm_join(&preview.id).await.is_err());
    assert!(!mobile.poll_join().await?);
    assert!(matches!(
        guest
            .call(Request::Join {
                proof: invite.proof.clone(),
                name: "impostor".into()
            })
            .await?,
        Reply::Denied
    ));
    owner.sync(false).await?;
    assert_eq!(owner.current()?.pending[0].id, mobile.id());
    let candidate = owner.current()?.pending[0].clone();
    let view = &owner.current()?.view;
    let mut access = candidate.grant(view, Role::Operator, now() + 3600);
    access
        .projects
        .retain(|key| view.projects[key].name == "Alpha");
    let mut stale = candidate.clone();
    stale.request = id();
    assert!(matches!(
        owner
            .connection()?
            .call(Request::Admission {
                candidate: stale,
                grant: Some(Box::new(access.clone()))
            })
            .await?,
        Reply::Expired
    ));
    let mut invalid = access.clone();
    invalid.capabilities = None;
    assert!(owner.respond(&candidate, Some(invalid)).await.is_err());
    let mut expired = access.clone();
    expired.until = now() - 1;
    assert!(owner.respond(&candidate, Some(expired)).await.is_err());
    let mut foreign = access.clone();
    foreign.projects.insert(id());
    assert!(owner.respond(&candidate, Some(foreign)).await.is_err());
    assert!(!mobile.poll_join().await?);
    owner.respond(&candidate, Some(access)).await?;
    assert!(mobile.poll_join().await?);
    assert!(mobile.current()?.origin == melody_engine::sdk::Origin::Invitation);
    assert!(owner.current()?.origin == melody_engine::sdk::Origin::Workstation);
    assert_eq!(mobile.current()?.view.projects.len(), 1);
    assert!(
        mobile
            .current()?
            .view
            .sessions
            .values()
            .all(|s| s.title != "Beta")
    );
    let unauthorized = owner
        .current()?
        .view
        .sessions
        .values()
        .find(|s| s.title == "Beta")
        .unwrap()
        .id
        .clone();
    assert!(
        mobile
            .execute(Action::Send {
                session: unauthorized,
                text: "sample".into(),
                generation: 0,
                turn: None
            })
            .await
            .is_err()
    );
    assert!(!owner.sync(false).await?);
    assert!(matches!(
        mobile
            .connection()?
            .call(Request::Join {
                proof: id(),
                name: "duplicate".into()
            })
            .await?,
        Reply::Expired
    ));
    assert!(matches!(
        guest
            .call(Request::Join {
                proof: invite.proof.clone(),
                name: "again".into()
            })
            .await?,
        Reply::Expired
    ));
    let sid = mobile
        .current()?
        .view
        .sessions
        .values()
        .find(|s| s.title == "Alpha")
        .unwrap()
        .id
        .clone();
    let mut edit = mobile.draft(&sid)?;
    edit.body = "one fictional note".into();
    edit.changed = true;
    mobile.save_draft(&sid, &edit)?;
    let mut other = owner.draft(&sid)?;
    other.body = "independent note".into();
    other.changed = true;
    owner.save_draft(&sid, &other)?;
    owner.publish_draft(&sid, &mut other).await?;
    mobile.publish_draft(&sid, &mut edit).await?;
    owner.sync(false).await?;
    assert_eq!(owner.current()?.view.sessions[&sid].drafts.len(), 2);
    assert_eq!(owner.draft(&sid)?.body, other.body);
    edit.body.clear();
    edit.changed = true;
    mobile.publish_draft(&sid, &mut edit).await?;
    assert_eq!(mobile.current()?.view.sessions[&sid].drafts.len(), 1);
    assert_eq!(
        mobile.current()?.view.sessions[&sid].drafts[0].body,
        other.body
    );
    mobile.connection()?.disconnect();
    mobile.connection()?.force_relay = true;
    mobile.connection()?.mode = Mode::Wss;
    mobile.sync(true).await?;
    let canary = "fictional evidence record redwood 52081";
    let receipt = mobile
        .execute(Action::Send {
            session: sid.clone(),
            text: canary.into(),
            generation: 0,
            turn: None,
        })
        .await?;
    assert!(mobile.route().contains("Server"));
    let check = mobile
        .connection()?
        .call(Request::Lookup(receipt.command.clone()))
        .await?;
    assert!(matches!(check,Reply::Recorded(r) if r.command==receipt.command));
    owner.sync(false).await?;
    assert_eq!(owner.current()?.view.sessions[&sid].messages.len(), 1);
    {
        let mut m = master.lock().unwrap();
        let v = &mut m.ledger.view;
        v.transition(&receipt.object, State::Running, "", None, now())?;
        let s = v.sessions.get_mut(&sid).unwrap();
        s.turn = Some("turn".into());
        s.decide(
            "turn",
            "sample only".into(),
            "report".into(),
            v.epoch,
            now(),
        )?;
        m.changed()?;
    }
    mobile.sync(false).await?;
    let a = mobile.current()?.view.sessions[&sid]
        .approval
        .clone()
        .unwrap();
    let decide = Action::Decide {
        session: sid.clone(),
        approval: a.id.clone(),
        fingerprint: a.fingerprint(),
        allow: true,
    };
    let ack = mobile.execute(decide.clone()).await?;
    {
        let reloaded = Sdk::open(&dir.join("mobile"), &pass)?;
        let [record] = reloaded.current()?.decisions.as_slice() else {
            panic!("expected one decision receipt")
        };
        assert_eq!(record.receipt.command, ack.command);
        assert_eq!(record.receipt.object, sid);
        assert!(record.allowed);
        assert_eq!(record.approval.detail, a.detail);
        assert_eq!(record.approval.fingerprint(), a.fingerprint());
    }
    assert!(owner.execute(decide).await.is_err());
    assert_eq!(master.lock().unwrap().ledger.pending.len(), 1);
    let recovery = Recovery::generate();
    let mark = owner.configure_backup(&recovery).await?;
    let history = Sdk::restore_snapshot(&link, &recovery, &mark).await?;
    assert!(history.devices.is_empty() && history.jobs.is_empty());
    assert_eq!(history.sessions[&sid].state, State::Unconfirmed);
    assert!(
        Sdk::restore_snapshot(&link, &Recovery::generate(), &mark)
            .await
            .is_err()
    );
    assert!(
        Sdk::restore_snapshot(&link, &recovery, "stale")
            .await
            .is_err()
    );
    for file in std::fs::read_dir(dir)? {
        let path = file?.path();
        if path.is_file() {
            assert!(
                !std::fs::read(path)?
                    .windows(canary.len())
                    .any(|s| s == canary.as_bytes())
            );
        }
    }
    owner
        .execute(Action::Revoke {
            device: mobile.id(),
        })
        .await?;
    assert!(mobile.sync(false).await.is_err());
    assert!(mobile.current().is_err());
    drop(mobile);
    assert!(Sdk::open(&dir.join("mobile"), &pass)?.current().is_err());
    owner.sync(false).await?;
    forward.abort();
    drop(broker);
    let attempt = owner
        .execute(Action::Archive {
            session: sid.clone(),
            archived: true,
        })
        .await;
    assert_eq!(
        attempt.unwrap_err().to_string(),
        "server confirmation unavailable"
    );
    owner
        .execute(Action::Read {
            session: sid.clone(),
            seq: 1,
        })
        .await?;
    assert!(!master.lock().unwrap().ledger.view.sessions[&sid].archived);
    Ok(())
}
