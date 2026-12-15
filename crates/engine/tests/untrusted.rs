use anyhow::Result;
use melody_engine::{
    domain::{Action, Role, id},
    link::{Invitation, Route, relay_service},
    sdk::{Delivery, Sdk},
    station::{Setup, Station},
    store::Store,
    transport::{Frame, Identity, Listener, Mailbox, Mode, Op, StreamService, digest},
};
use std::sync::{Arc, Mutex};

#[derive(Default)]
enum Fault {
    #[default]
    None,
    Offer,
    WrongConfirmation,
    Damaged,
    Substituted,
    Repeated,
}
#[derive(Default)]
struct Scenario {
    next: Fault,
    mailbox: String,
    previous: Vec<u8>,
    observed: Vec<Vec<u8>>,
    request: Vec<u8>,
}
impl Scenario {
    fn forward(&mut self, frame: &Frame, reply: &mut Frame) {
        if !frame.data.is_empty() {
            self.observed.push(frame.data.clone());
        }
        if frame.op() == Op::Post && frame.route == self.mailbox {
            self.request.clone_from(&frame.data);
            if matches!(self.next, Fault::WrongConfirmation) {
                reply.id = digest("different message");
                self.next = Fault::None;
            }
        }
        if frame.op() == Op::Locate && matches!(self.next, Fault::Offer) && !reply.data.is_empty() {
            reply.data[0] ^= 1;
            self.next = Fault::None;
        }
        let combined = frame.op() == Op::Post && frame.route == self.mailbox && frame.wait_ms > 0;
        let separate = frame.op() == Op::Receive && frame.route != self.mailbox;
        if !(combined || separate) || reply.status != 200 {
            return;
        }
        match self.next {
            Fault::Damaged | Fault::Substituted | Fault::Repeated => {
                if matches!(self.next, Fault::Repeated) {
                    reply.data.clone_from(&self.previous);
                } else {
                    reply.data[0] ^= 1;
                }
                if !matches!(self.next, Fault::Damaged) {
                    if combined {
                        reply.reply_digest = digest(&reply.data);
                    } else {
                        reply.id = digest(&reply.data);
                    }
                }
                self.next = Fault::None;
            }
            _ => self.previous.clone_from(&reply.data),
        }
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn server_cannot_rewrite_pairing_or_replay_operations_and_signed_state() -> Result<()> {
    exercise_untrusted(false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn separate_acknowledgements_do_not_bypass_integrity_checks() -> Result<()> {
    exercise_untrusted(true).await
}
async fn exercise_untrusted(legacy: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path();
    let id_server = Identity::create()?;
    let state = Arc::new(Mutex::new(Scenario::default()));
    let mailbox = Mailbox::open(path.join("queue.sqlite"))?;
    let service = {
        let state = state.clone();
        StreamService::new(move |mut frame| {
            if legacy && frame.op() == Op::Post {
                frame.wait_ms = 0;
                frame.ack_route.clear();
            }
            let state = state.clone();
            let db = mailbox.clone();
            async move {
                let mut reply = db.exchange(frame.clone()).await?;
                state.lock().unwrap().forward(&frame, &mut reply);
                Ok(reply)
            }
        })
    };
    let listener = Listener::bind("127.0.0.1:0".parse()?, &id_server, service).await?;
    let target = id_server.endpoint(listener.address.to_string());
    let mut owner = Sdk::create(&path.join("owner"), &id())?;
    let mut guest = Sdk::create(&path.join("guest"), &id())?;
    let setup = Setup {
        root: path.into(),
        instance: "test".into(),
        label: "Synthetic workbook".into(),
        projects: vec![(
            "Synthetic canyon project".into(),
            "fiction/blue-canyon".into(),
        )],
        relay: Some(target.clone()),
        lan: None,
        synthetic: true,
    };
    let mut station = Station::create(
        Store::create(&path.join("manager"), &id())?,
        setup,
        &owner.id(),
    )?;
    station.set_node(true, ["codex".into()].into())?;
    let mut link = station.route();
    link.ipc = None;
    let key = link.mailbox.clone();
    state.lock().unwrap().mailbox.clone_from(&key);
    let actor = Arc::new(Mutex::new(station));
    let direct = Station::service(&actor)?;
    let service = direct.clone();
    let runner = tokio::spawn(async move { relay_service(&target, &key, service).await });
    owner.trust_local(link, actor.lock().unwrap().ledger.view.clone())?;
    let invite = owner.invite().await?;
    state.lock().unwrap().next = Fault::Offer;
    assert!(Invitation::resolve(&invite.code).await.is_err());
    assert!(!guest.begin_join(&invite.code, "Fictional handset").await?);
    owner.sync(false).await?;
    owner.authorize(&guest.id(), Role::Operator, true).await?;
    assert!(guest.poll_join().await?);
    assert_eq!(guest.connection()?.route(), Some(Route::Server));
    let sid = guest
        .current()?
        .view
        .sessions
        .values()
        .find(|s| s.title == "Synthetic canyon project")
        .unwrap()
        .id
        .clone();
    let sample = "fictional plan canary Indigo Mill 90234";
    let send = Action::Send {
        session: sid.clone(),
        text: sample.into(),
        generation: 0,
        turn: None,
    };
    state.lock().unwrap().next = Fault::Substituted;
    assert!(guest.execute(send).await.is_err());
    assert_eq!(guest.current()?.outbox[0].status, Delivery::Unconfirmed);
    assert!(guest.connection()?.blocked());
    assert!(guest.sync(false).await.is_err());
    let mut replay = Frame::new(Op::Direct, "");
    replay.data.clone_from(&state.lock().unwrap().request);
    assert!(direct.dispatch(replay).await.is_err());
    assert_eq!(actor.lock().unwrap().ledger.view.jobs.len(), 1);
    guest.connection()?.disconnect();
    guest.connection()?.mode = Mode::Wss;
    assert_eq!(guest.reconcile().await?, 1);
    assert_eq!(guest.reconcile().await?, 0);
    guest.sync(false).await?;
    assert_eq!(guest.current()?.view.sessions[&sid].messages.len(), 1);
    for fault in [Fault::WrongConfirmation, Fault::Damaged, Fault::Repeated] {
        let old = guest.current()?.view.revision;
        state.lock().unwrap().next = fault;
        assert!(guest.sync(true).await.is_err());
        assert!(guest.connection()?.blocked());
        assert_eq!(guest.current()?.view.revision, old);
        guest.connection()?.disconnect();
        guest.sync(true).await?;
    }
    owner.sync(false).await?;
    owner.execute(Action::Revoke { device: guest.id() }).await?;
    state.lock().unwrap().next = Fault::Repeated;
    assert!(guest.sync(true).await.is_err());
    assert!(guest.connection()?.blocked());
    assert!(
        guest
            .execute(Action::Archive {
                session: sid,
                archived: true
            })
            .await
            .is_err()
    );
    guest.connection()?.disconnect();
    assert!(guest.sync(false).await.is_err());
    assert!(guest.current().is_err());
    assert_eq!(actor.lock().unwrap().ledger.view.jobs.len(), 1);
    let mut payloads = std::mem::take(&mut state.lock().unwrap().observed);
    assert!(payloads.len() > 10);
    for entry in std::fs::read_dir(path)? {
        let file = entry?.path();
        if file.is_file() {
            payloads.push(std::fs::read(file)?);
        }
    }
    for needle in [
        sample,
        "Synthetic canyon project",
        "fiction/blue-canyon",
        "Fictional handset",
        invite.code.as_str(),
        invite.proof.as_str(),
    ] {
        assert!(
            !payloads
                .iter()
                .any(|p| p.windows(needle.len()).any(|w| w == needle.as_bytes()))
        );
    }
    runner.abort();
    Ok(())
}
