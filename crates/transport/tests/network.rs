use anyhow::Result;
use melody_transport::{Channel, Frame, Identity, Listener, Mailbox, Mode, Op, Path, digest, now};
use std::time::{Duration, Instant};
#[tokio::test]
async fn encrypted_channels_pin_identity_and_deliver_after_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mail.sqlite");
    let id = Identity::init(dir.path())?;
    assert!(Identity::init(dir.path()).is_err());
    let listener =
        Listener::bind("127.0.0.1:0".parse()?, &id, Mailbox::open(&path)?.service()).await?;
    let target = id.endpoint(listener.address.to_string());
    let route = digest("synthetic address");
    let envelope = Frame::post(&route, vec![0x42; 8290], now() + 60);
    let mut socket = Channel::connect(&target, Mode::Auto).await?;
    assert_eq!(socket.path(), Path::Quic);
    for _ in 0..2 {
        assert_eq!(socket.send(envelope.clone()).await?.status, 202);
    }
    let mut reader = Channel::connect(&target, Mode::Wss).await?;
    assert_eq!(reader.path(), Path::Wss);
    let receive = Frame::new(Op::Receive, &route);
    let message = reader.send(receive.clone()).await?;
    assert_eq!(message.data, envelope.data);
    let fake = Identity::create()?.endpoint(target.address.clone());
    for mode in [Mode::Quic, Mode::Wss, Mode::Auto] {
        assert!(Channel::connect(&fake, mode).await.is_err());
    }
    let mut wrong = target.clone();
    wrong.access = fake.access;
    let mut bad = Channel::connect(&wrong, Mode::Wss).await?;
    assert!(bad.send(receive.clone()).await.is_err());
    drop(listener);
    drop(reader);
    drop(socket);
    let reopened = Identity::load(dir.path())?;
    let server = Listener::bind(
        "127.0.0.1:0".parse()?,
        &reopened,
        Mailbox::open(&path)?.service(),
    )
    .await?;
    let host = reopened.endpoint(server.address.to_string());
    let mut peer = Channel::connect(&host, Mode::Wss).await?;
    assert_eq!(peer.send(receive.clone()).await?, message);
    peer.send(message.ack()).await?;
    assert_eq!(peer.send(receive.clone()).await?.status, 204);
    for mode in [Mode::Wss, Mode::Quic] {
        let mut conn = Channel::connect(&host, mode).await?;
        let mut elapsed = vec![];
        for i in 0..105 {
            let start = Instant::now();
            conn.send(Frame::new(Op::Ping, "")).await?;
            if i >= 5 {
                elapsed.push(start.elapsed());
            }
        }
        elapsed.sort();
        println!(
            "local {mode:?} warm n=100 p50={:?} p95={:?}",
            elapsed[49], elapsed[94]
        );
    }
    let mut reader = Channel::connect(&host, Mode::Quic).await?;
    let wait = Frame {
        wait_ms: 2000,
        ..receive.clone()
    };
    let handle = tokio::spawn(async move { reader.send(wait).await });
    tokio::time::sleep(Duration::from_millis(40)).await;
    peer.send(envelope).await?;
    assert_eq!(handle.await??, message);
    Ok(())
}

#[tokio::test]
async fn invalid_messages_do_not_enter_queue() -> Result<()> {
    let db = Mailbox::open(":memory:")?;
    let a = digest("a");
    let b = digest("b");
    assert!(
        db.exchange(Frame::post(&a, vec![1], now() - 1))
            .await
            .is_err()
    );
    assert!(
        db.exchange(Frame::post("", vec![1], now() + 60))
            .await
            .is_err()
    );
    let mut req = Frame::post(&a, vec![1], now() + 60);
    req.data.push(1);
    assert!(db.exchange(req).await.is_err());
    db.exchange(Frame::post(&a, vec![1], now() + 60)).await?;
    assert_eq!(db.exchange(Frame::new(Op::Receive, b)).await?.status, 204);
    let mut backup = Frame::new(Op::Save, &a);
    backup.data = vec![0x51; 1024];
    assert!(db.exchange(backup.clone()).await.is_err());
    let snapshot = digest(&backup.data);
    backup.route = snapshot.clone();
    db.exchange(backup.clone()).await?;
    let mut corrupt = backup.clone();
    corrupt.data[0] ^= 1;
    assert!(db.exchange(corrupt).await.is_err());
    assert_eq!(
        db.exchange(Frame::new(Op::Load, &snapshot)).await?.data,
        backup.data
    );
    Ok(())
}

#[tokio::test]
async fn live_replies_consume_only_the_matching_delivery_and_leave_offline_work_durable()
-> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("delivery.sqlite");
    let server = Mailbox::open(&path)?;
    let route = digest("fixture");
    let mut posting = Frame::post(&route, b"live".to_vec(), now() + 60);
    posting.wait_ms = 2500;
    let mut read = Frame::new(Op::Receive, route.clone());
    read.wait_ms = 2000;
    let relay = server.clone();
    let original = posting.clone();
    let pending = tokio::spawn(async move { relay.exchange(original).await });
    let first = server.exchange(read.clone()).await?;
    assert_eq!(first.id, posting.id);
    let queued = Frame::post(&route, b"queued".to_vec(), now() + 60);
    assert_eq!(server.exchange(queued.clone()).await?.status, 202);
    let mut answer = Frame::post(&posting.id, b"sealed response".to_vec(), now() + 60);
    answer.ack_route = digest("another route");
    assert!(server.exchange(answer.clone()).await.is_err());
    assert_eq!(server.exchange(read.clone()).await?.id, posting.id);
    assert_eq!(
        server
            .exchange(Frame::new(Op::Receive, &posting.id))
            .await?
            .status,
        204
    );
    answer.ack_route = route.clone();
    let confirmed = server.exchange(answer.clone()).await?;
    assert_eq!(confirmed.ack_route, route);
    let reply = pending.await??;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.id, posting.id);
    assert_eq!(reply.reply_digest, digest(&reply.data));
    assert_eq!(reply.data, answer.data);
    assert!(server.exchange(answer).await.is_err());
    assert_eq!(
        server
            .exchange(Frame::new(Op::Receive, &posting.id))
            .await?
            .status,
        204
    );
    drop(server);
    let reopened = Mailbox::open(path)?;
    assert_eq!(reopened.exchange(read).await?.id, queued.id);
    let mut request = Frame::post(&route, b"timeout".to_vec(), now() + 60);
    request.wait_ms = 20;
    let timeout = reopened.exchange(request.clone()).await?;
    assert_eq!(timeout.status, 204);
    assert_eq!(timeout.id, request.id);
    reopened.exchange(queued.ack()).await?;
    assert_eq!(
        reopened.exchange(Frame::new(Op::Receive, &route)).await?.id,
        request.id
    );
    Ok(())
}
