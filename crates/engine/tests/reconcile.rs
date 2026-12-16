use anyhow::Result;
use melody_engine::{
    domain::{Action, Check, Command, Evidence, Finding, Permit, State, id},
    link::{Reply, Request, WorkerRequest as Work},
    security::{Device, random},
    station::{Setup, Station},
    store::Store,
    transport::now,
};

#[test]
fn reconcile_a_missing_worker_reply_without_starting_again() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let pass = id();
    let owner = id();
    let mut station = Station::create(
        Store::create(dir, &pass)?,
        Setup {
            root: dir.into(),
            instance: "desk".into(),
            label: "Trial".into(),
            synthetic: true,
            projects: vec![("Sample".into(), "example".into())],
            lan: None,
            relay: None,
        },
        &owner,
    )?;
    let worker = Device::from_seed(&random()).public().id();
    let parent = station
        .ledger
        .view
        .sessions
        .values()
        .find(|s| s.title == "Sample")
        .unwrap()
        .clone();
    let permit = Permit {
        node: worker.clone(),
        name: "Verifier".into(),
        projects: [parent.project.clone()].into(),
        checks: [Check::Manifest].into(),
        until: now() + 600,
    };
    let enroll = Command::new(&station.ledger.view, Action::Register { permit }, now());
    assert!(matches!(
        station.handle(&owner, Request::Execute(enroll))?,
        Reply::Recorded(_)
    ));
    let poll = |active| {
        Request::Worker(Work::Poll {
            installed: true,
            active,
        })
    };
    assert!(matches!(
        station.handle(&worker, poll(None))?,
        Reply::Unchanged
    ));
    assert!(matches!(
        station.handle(
            &worker,
            Request::Sync(melody_engine::replica::Probe::start(0))
        )?,
        Reply::Denied
    ));
    let submit = Command::new(
        &station.ledger.view,
        Action::Plan {
            parent: parent.id,
            version: "a".repeat(40),
            steps: vec![Check::Manifest.step(&parent.project, parent.bot, Some(worker.clone()))],
        },
        now(),
    );
    assert!(matches!(
        station.handle(&owner, Request::Execute(submit))?,
        Reply::Recorded(_)
    ));
    let Reply::Offer(offer) = station.handle(&worker, poll(None))? else {
        panic!("missing assignment")
    };
    let start = |task| Request::Worker(Work::Start(task));
    let mut invalid = offer.clone();
    invalid.project = id();
    assert!(matches!(
        station.handle(&worker, start(invalid))?,
        Reply::Denied
    ));
    assert!(matches!(
        station.handle(&owner, start(offer.clone()))?,
        Reply::Denied
    ));
    assert!(matches!(
        station.handle(&worker, start(offer.clone()))?,
        Reply::Ok
    ));
    assert!(matches!(
        station.handle(&worker, start(offer.clone()))?,
        Reply::Denied
    ));
    let key = &offer.job;
    assert!(station.ledger.view.expire_workers(now() + 12));
    assert_eq!(station.ledger.view.jobs[key].state, State::Unconfirmed);
    station.save()?;
    drop(station);
    let mut station = Station::resume(Store::open(dir, &pass)?)?;
    assert!(matches!(
        station.handle(&worker, poll(Some(key.clone())))?,
        Reply::Unchanged
    ));
    assert!(matches!(
        station.handle(&worker, start(offer.clone()))?,
        Reply::Denied
    ));
    let offer_time = now();
    let report = |finding| {
        Request::Worker(Work::Report(Evidence {
            task: offer.clone(),
            finding,
            blob: Some("e".repeat(40)),
            finished: offer_time,
        }))
    };
    let reply = report(Finding::Pass);
    assert!(matches!(station.handle(&worker, reply.clone())?, Reply::Ok));
    let revision = station.ledger.view.revision;
    assert!(matches!(station.handle(&worker, reply)?, Reply::Ok));
    assert!(matches!(
        station.handle(&worker, report(Finding::Invalid))?,
        Reply::Denied
    ));
    assert_eq!(station.ledger.view.revision, revision);
    assert_eq!(station.ledger.view.jobs[key].state, State::Complete);
    assert!(matches!(
        station.handle(&worker, poll(None))?,
        Reply::Unchanged
    ));
    Ok(())
}
