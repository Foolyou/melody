use crate::{Frame, LIMIT, Op, Service, StreamService, digest, now};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

pub struct Mailbox {
    db: Mutex<Connection>,
    changed: Notify,
}
impl Mailbox {
    pub fn open(path: impl AsRef<Path>) -> Result<Arc<Self>> {
        let db = Connection::open(path)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS queue(seq INTEGER PRIMARY KEY, route TEXT NOT NULL, id TEXT NOT NULL, payload BLOB NOT NULL, expiry INTEGER NOT NULL, UNIQUE(route,id));
            CREATE INDEX IF NOT EXISTS delivery ON queue(route,seq);
            CREATE INDEX IF NOT EXISTS expiry ON queue(expiry);
            CREATE TABLE IF NOT EXISTS offers(route TEXT PRIMARY KEY, payload BLOB NOT NULL, expiry INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS snapshots(route TEXT PRIMARY KEY, payload BLOB NOT NULL);")?;
        Ok(Arc::new(Self {
            db: Mutex::new(db),
            changed: Notify::new(),
        }))
    }
    fn perform(&self, req: &Frame, consume: bool) -> Result<Frame> {
        let mut reply = req.response();
        if req.op() == Op::Ping {
            return Ok(reply);
        }
        ensure!(
            req.route.len() == 43
                && req
                    .route
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
            "invalid route"
        );
        let db = self
            .db
            .lock()
            .map_err(|_| anyhow::anyhow!("database unavailable"))?;
        let clock = now();
        db.execute("DELETE FROM queue WHERE expiry<=?1", [clock as i64])?;
        match req.op() {
            Op::Publish => {
                ensure!(
                    req.expires > clock
                        && req.expires <= clock + 600
                        && !req.data.is_empty()
                        && req.data.len() <= 65536,
                    "invalid offer"
                );
                db.execute("DELETE FROM offers WHERE expiry<=?1", [clock as i64])?;
                ensure!(
                    db.query_row("SELECT count(*) FROM offers", [], |r| r.get::<_, i64>(0))? < 128,
                    "invitation quota"
                );
                db.execute(
                    "INSERT INTO offers VALUES(?1,?2,?3)",
                    params![req.route, req.data, req.expires as i64],
                )?;
            }
            Op::Locate => {
                reply.data = db
                    .query_row(
                        "SELECT payload FROM offers WHERE route=?1 AND expiry>?2",
                        params![req.route, clock as i64],
                        |r| r.get(0),
                    )
                    .optional()?
                    .context("invitation unavailable")?;
            }
            Op::Post => {
                ensure!(
                    req.expires > clock
                        && req.expires <= clock + 86400 * 7
                        && req.id == digest(&req.data)
                        && !req.data.is_empty()
                        && req.data.len() < LIMIT - 1024,
                    "bad message"
                );
                let (count, size): (i64, i64) = db.query_row(
                    "SELECT count(*),coalesce(sum(length(payload)),0) FROM queue",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                ensure!(
                    count < 16384 && size < 128 * 1024 * 1024,
                    "queue capacity reached"
                );
                let transaction=db.unchecked_transaction()?;
                if !req.ack_route.is_empty(){
                    ensure!(req.wait_ms==0 && req.ack_route.len()==43 && transaction.execute(
                        "DELETE FROM queue WHERE route=?1 AND id=?2",params![req.ack_route,req.route]
                    )?==1,"unknown original delivery");
                    reply.ack_route.clone_from(&req.ack_route);
                }
                transaction.execute(
                    "INSERT OR IGNORE INTO queue(route,id,payload,expiry) VALUES (?1,?2,?3,?4)",
                    params![req.route, req.id, req.data, req.expires as i64],
                )?;
                transaction.commit()?;
                reply.status = 202;
                self.changed.notify_waiters();
            }
            Op::Receive => {
                if let Some((id, data, expires)) = db
                    .query_row(
                        if consume{
                            "DELETE FROM queue WHERE seq=(SELECT seq FROM queue WHERE route=?1 ORDER BY seq LIMIT 1) RETURNING id,payload,expiry"
                        }else{
                            "SELECT id,payload,expiry FROM queue WHERE route=?1 ORDER BY seq LIMIT 1"
                        },
                        [&req.route],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64)),
                    )
                    .optional()?
                {
                    reply.id = id;
                    reply.data = data;
                    reply.expires = expires;
                } else {
                    reply.status = 204;
                }
            }
            Op::Ack => {
                ensure!(req.id.len() == 43, "invalid ack");
                db.execute(
                    "DELETE FROM queue WHERE route=?1 AND id=?2",
                    params![req.route, req.id],
                )?;
            }
            Op::Save => {
                ensure!(
                    !req.data.is_empty()
                        && req.data.len() < LIMIT - 1024
                        && req.route == digest(&req.data),
                    "invalid snapshot"
                );
                let total: i64 = db.query_row(
                    "SELECT coalesce(sum(length(payload)),0) FROM snapshots WHERE route!=?1",
                    [&req.route],
                    |r| r.get(0),
                )?;
                ensure!(
                    total + req.data.len() as i64 <= 256 * 1024 * 1024,
                    "snapshot quota reached"
                );
                db.execute("INSERT INTO snapshots(route,payload) VALUES (?1,?2) ON CONFLICT(route) DO NOTHING",params![req.route,req.data])?;
            }
            Op::Discard => {
                db.execute("DELETE FROM snapshots WHERE route=?1", [&req.route])?;
            }
            Op::Load => {
                reply.data = db
                    .query_row(
                        "SELECT payload FROM snapshots WHERE route=?1",
                        [&req.route],
                        |r| r.get(0),
                    )
                    .optional()?
                    .unwrap_or_default();
                if reply.data.is_empty() {
                    reply.status = 204;
                }
            }
            _ => anyhow::bail!("unsupported operation"),
        }
        Ok(reply)
    }
    pub async fn exchange(self: &Arc<Self>, req: Frame) -> Result<Frame> {
        let deadline =
            tokio::time::Instant::now() + Duration::from_millis(req.wait_ms.min(15000).into());
        let mut req = Arc::new(req);
        let mut posted = None;
        loop {
            let changed = self.changed.notified();
            let db = self.clone();
            let request = req.clone();
            let consume = posted.is_some();
            let reply =
                tokio::task::spawn_blocking(move || db.perform(&request, consume)).await??;
            if req.op() == Op::Post && req.wait_ms != 0 && reply.status == 202 {
                req = Arc::new(Frame::new(Op::Receive, &req.id));
                posted = Some(reply);
                continue;
            }
            if reply.status == 204
                && req.op() == Op::Receive
                && tokio::time::timeout_at(deadline, changed).await.is_ok()
            {
                continue;
            }
            if let Some(mut delivery) = posted {
                delivery.status = reply.status;
                delivery.reply_digest = reply.id;
                delivery.data = reply.data;
                return Ok(delivery);
            }
            return Ok(reply);
        }
    }
    pub fn service(self: &Arc<Self>) -> Service {
        let shared = self.clone();
        StreamService::new(move |f| {
            let db = shared.clone();
            async move { db.exchange(f).await }
        })
    }
}
