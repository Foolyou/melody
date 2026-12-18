use crate::domain::{Assignment, Evidence};
use crate::wire::{self, VERSION};
use crate::{
    domain::{self, Command, Grant, Receipt, Role},
    replica::{Probe, Transfer},
    security::{Device, Exchange, Key, Public, derive, lock, unlock},
    transport::{
        Channel, Endpoint, Frame, Mode, Op, Service, StreamService, b64, digest, now, random, un64,
    },
};
use anyhow::{Context, Result, ensure};
use prost::Message;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap as Map,
    sync::{Arc, Mutex},
    time::Duration,
};
use zeroize::Zeroizing;

#[derive(prost::Message, Clone, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Link {
    #[prost(string, required, tag = "1")]
    pub space: String,
    #[prost(message, required, tag = "2")]
    pub peer: Public,
    #[prost(string, required, tag = "3")]
    pub mailbox: String,
    #[prost(string, optional, tag = "4")]
    pub ipc: Option<String>,
    #[prost(message, optional, tag = "5")]
    pub lan: Option<Endpoint>,
    #[prost(message, optional, tag = "6")]
    pub server: Option<Endpoint>,
}
#[derive(prost::Message, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[prost(skip_debug)]
pub struct Candidate {
    #[prost(string, required, tag = "1")]
    #[serde(default)]
    pub request: String,
    #[prost(string, required, tag = "2")]
    pub id: String,
    #[prost(string, required, tag = "3")]
    pub name: String,
    #[prost(uint64, required, tag = "4")]
    pub expires: u64,
}
impl Candidate {
    pub fn grant(&self, view: &domain::View, role: Role, until: u64) -> Grant {
        let mut grant = Grant::owner(self.id.clone(), self.name.clone());
        grant.role = role;
        grant.until = until;
        if !grant.admin() {
            grant.projects = view.projects.keys().cloned().collect();
            grant.nodes = view.nodes.keys().cloned().collect();
            grant.capabilities = Some(view.grantable(&grant.nodes));
        }
        grant
    }
}
#[derive(Serialize, Deserialize, Clone)]
pub enum WorkerRequest {
    Poll {
        installed: bool,
        active: Option<String>,
    },
    Start(Assignment),
    Unavailable(Assignment),
    Report(Evidence),
}
#[derive(prost::Message, Serialize, Deserialize, Clone)]
#[prost(skip_debug)]
pub struct NativeThread {
    #[prost(string, required, tag = "1")]
    pub id: String,
    #[prost(string, required, tag = "2")]
    pub title: String,
    #[prost(uint64, required, tag = "3")]
    pub updated: u64,
    #[prost(string, required, tag = "4")]
    pub version: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub enum Request {
    #[cfg(windows)]
    Monitor(crate::monitor::Operation),
    Native {
        project: String,
        selection: Option<(String, String)>,
    },
    Worker(WorkerRequest),
    Join {
        proof: String,
        name: String,
    },
    Invite {
        proof: String,
        until: u64,
    },
    Admission {
        candidate: Candidate,
        grant: Option<Box<Grant>>,
    },
    Sync(Probe),
    Part {
        payload: String,
        offset: u64,
    },
    Execute(Command),
    Lookup(String),
    Inspect {
        command: String,
        epoch: u64,
        expires: u64,
    },
    Recovery(Box<crate::recovery::Change>),
}
impl Request {
    pub fn needs_server(&self) -> bool {
        match self {
            Self::Sync(_)
            | Self::Part { .. }
            | Self::Lookup(_)
            | Self::Inspect { .. }
            | Self::Worker(
                WorkerRequest::Poll { .. }
                | WorkerRequest::Report(_)
                | WorkerRequest::Unavailable(_),
            ) => false,
            #[cfg(windows)]
            Self::Monitor(op) => matches!(op, crate::monitor::Operation::Grant { .. }),
            Self::Execute(cmd) => cmd.action.sensitive(),
            _ => true,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub enum Reply {
    #[cfg(windows)]
    Observed(crate::domain::State, u64),
    NativeList(Vec<NativeThread>),
    Attached(String),
    Offer(Assignment),
    Offline,
    Joined,
    Pending,
    Denied,
    Conflict,
    Expired,
    Ok,
    Unchanged,
    Transfer(Transfer),
    Live(Box<crate::replica::live::Signed>),
    Page(Vec<u8>),
    Recorded(Receipt),
    Missing,
    Witness(Box<crate::recovery::Evidence>),
    BackedUp(String),
}
#[derive(prost::Message, Serialize, Deserialize)]
#[prost(skip_debug)]
struct Offer {
    #[prost(uint32, required, tag = "3")]
    version: u32,
    #[prost(message, required, tag = "1")]
    link: Link,
    #[prost(uint64, required, tag = "2")]
    until: u64,
}
pub struct Invitation {
    pub code: Zeroizing<String>,
    pub proof: String,
    pub until: u64,
}
impl Invitation {
    pub async fn publish(link: &Link, ttl: u64) -> Result<Self> {
        ensure!((30..=600).contains(&ttl), "invalid duration");
        let mut public = link.clone();
        public.ipc = None;
        let dst = public
            .server
            .as_ref()
            .or(public.lan.as_ref())
            .context("no pairing endpoint")?
            .clone();
        let pin = *blake3::hash(&un64(&dst.certificate)?).as_bytes();
        let secret = Zeroizing::new(random::<32>());
        let proof = b64(*derive(&*secret, b"joining-device"));
        let until = now() + ttl;
        let route = b64(*derive(&*secret, b"invitation-index"));
        let data = crate::wire::encode(&Offer {
            link: public,
            until,
            version: VERSION,
        });
        let mut frame = Frame::new(Op::Publish, &route);
        frame.expires = until;
        frame.data = lock(&secret, route.as_bytes(), &data)?;
        Channel::connect(&dst, Mode::Auto)
            .await?
            .send(frame)
            .await?;
        let material = Zeroizing::new([&pin[..], &secret[..]].concat());
        Ok(Self {
            code: Zeroizing::new(format!("M2 {} {}", dst.address, b64(material.as_slice()))),
            proof,
            until,
        })
    }
    pub fn valid(code: &str) -> bool {
        if code.len() > 512 {
            return false;
        }
        let mut parts = code.split_whitespace();
        let (Some("M2"), Some(host), Some(data), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        if data.len() != 86
            || !un64(data)
                .map(Zeroizing::new)
                .is_ok_and(|raw| raw.len() == 64)
        {
            return false;
        }
        Endpoint {
            certificate: String::new(),
            address: host.into(),
            access: b64([0; 32]),
        }
        .validate()
        .is_ok()
    }
    pub async fn resolve(code: &str) -> Result<(Link, String, u64)> {
        ensure!(Self::valid(code), "invalid invitation");
        let fields: Vec<_> = code.split_whitespace().collect();
        let bytes = Zeroizing::new(un64(fields[2])?);
        ensure!(bytes.len() == 64, "invalid invitation");
        let secret: &[u8; 32] = bytes[32..].try_into()?;
        let route = b64(*derive(secret, b"invitation-index"));
        let dst = Endpoint {
            certificate: b64(&bytes[..32]),
            address: fields[1].into(),
            access: route.clone(),
        };
        let packet = Channel::connect(&dst, Mode::Auto)
            .await?
            .send(Frame::new(Op::Locate, &route))
            .await?;
        let raw = unlock(secret, route.as_bytes(), &packet.data)?;
        let offer: Offer = crate::wire::decode(&raw).context("invalid invitation")?;
        ensure!(offer.version == VERSION, "invalid invitation");
        ensure!(
            offer.until > now() && offer.until <= now() + 630 && offer.link.ipc.is_none(),
            "expired invitation"
        );
        let actual = offer
            .link
            .server
            .as_ref()
            .or(offer.link.lan.as_ref())
            .context("bad invitation")?;
        ensure!(
            actual.address == dst.address && digest(un64(&actual.certificate)?) == dst.certificate,
            "substituted endpoint"
        );
        Ok((
            offer.link,
            b64(*derive(secret, b"joining-device")),
            offer.until,
        ))
    }
}

#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
struct Packet {
    #[prost(uint32, tag = "1")]
    version: u32,
    #[prost(string, tag = "2")]
    channel: String,
    #[prost(uint64, tag = "3")]
    seq: u64,
    #[prost(bytes = "vec", tag = "4")]
    data: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
struct Hello {
    #[prost(string, tag = "1")]
    space: String,
    #[prost(uint64, tag = "2")]
    issued: u64,
    #[prost(bytes = "vec", tag = "3")]
    reply_key: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    nonce: Vec<u8>,
}
#[derive(Clone, PartialEq, Message, zeroize::ZeroizeOnDrop)]
#[prost(skip_debug)]
struct Welcome {
    #[prost(string, tag = "1")]
    channel: String,
    #[prost(uint64, tag = "2")]
    expires: u64,
    #[prost(bytes = "vec", tag = "3")]
    entropy: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    nonce: Vec<u8>,
}
struct SessionKey {
    id: String,
    peer: String,
    up: Key,
    down: Key,
    seq: u64,
    until: u64,
}
impl SessionKey {
    fn establish(w: &Welcome, peer: &str, space: &str) -> Result<Self> {
        ensure!(
            w.entropy.len() == 32 && w.channel.len() == 22 && w.nonce.len() == 32,
            "invalid handshake"
        );
        let info = format!("melody/channel/2/{space}/{}/{}", w.channel, b64(&w.nonce));
        Ok(Self {
            id: w.channel.clone(),
            peer: peer.into(),
            up: derive(&w.entropy, format!("{info}/request").as_bytes()),
            down: derive(&w.entropy, format!("{info}/response").as_bytes()),
            seq: 0,
            until: w.expires,
        })
    }
    fn aad(&self, seq: u64) -> Vec<u8> {
        format!("melody/2/{}/{}", self.id, seq).into_bytes()
    }
}
type Channels = Arc<Mutex<Map<String, SessionKey>>>;
pub fn rpc_service<F>(space: String, identity: Arc<Device>, handler: F) -> Service
where
    F: Fn(&str, Request) -> Result<Reply> + Send + Sync + 'static,
{
    let handler = Arc::new(handler);
    let channels: Channels = Arc::default();
    StreamService::new(move |frame| {
        let (sessions, space, manager, handle) = (
            channels.clone(),
            space.clone(),
            identity.clone(),
            handler.clone(),
        );
        async move {
            tokio::task::spawn_blocking(move || {
                ensure!(frame.op() == Op::Direct, "unsupported operation");
                let packet: Packet = wire::decode(&frame.data)?;
                ensure!(packet.version == VERSION, "invalid packet");
                let mut reply = frame.response();
                if packet.channel == "offline" {
                    ensure!(
                        packet.seq == 0 && packet.data.len() <= 512 * 1024,
                        "bad offline envelope"
                    );
                    let (peer, bytes) = manager.open("offline/2", &packet.data)?;
                    let command = wire::read_command(&bytes)?;
                    ensure!(
                        command.space == space && command.action.may_queue(),
                        "invalid offline command"
                    );
                    reply.status = match handle(&peer.id(), Request::Execute(command)) {
                        Ok(
                            Reply::Recorded(_) | Reply::Denied | Reply::Conflict | Reply::Expired,
                        ) => 204,
                        _ => 503,
                    };
                    return Ok(reply);
                } else if packet.channel.is_empty() {
                    ensure!(
                        packet.seq == 0 && packet.data.len() < 32768,
                        "invalid hello"
                    );
                    let (peer, body) = manager.open("hello/2", &packet.data)?;
                    let hello: Hello = wire::decode(&body)?;
                    ensure!(
                        hello.space == space
                            && now().abs_diff(hello.issued) <= 60
                            && hello.nonce.len() == 32,
                        "stale handshake"
                    );
                    let w = Welcome {
                        channel: domain::id(),
                        expires: now() + 300,
                        entropy: random::<32>().to_vec(),
                        nonce: hello.nonce,
                    };
                    let session = SessionKey::establish(&w, &peer.id(), &space)?;
                    reply.data = manager.seal(&hello.reply_key, "welcome/2", &wire::encode(&w))?;
                    let mut all = sessions
                        .lock()
                        .map_err(|_| anyhow::anyhow!("session state unavailable"))?;
                    all.retain(|_, s| s.until > now());
                    ensure!(all.len() < 512, "session limit");
                    all.insert(session.id.clone(), session);
                } else {
                    let (peer, raw, down, aad) = {
                        let mut all = sessions
                            .lock()
                            .map_err(|_| anyhow::anyhow!("session state unavailable"))?;
                        let Some(s) = all.get_mut(&packet.channel) else {
                            reply.status = 204;
                            return Ok(reply);
                        };
                        ensure!(
                            s.until > now() && packet.seq == s.seq + 1,
                            "expired or replayed packet"
                        );
                        let aad = s.aad(packet.seq);
                        let body = unlock(&s.up, &aad, &packet.data)?;
                        s.seq = packet.seq;
                        (s.peer.clone(), body, s.down.clone(), aad)
                    };
                    let request = wire::read_request(&raw)?;
                    let answer = handle(&peer, request)?;
                    let bytes = wire::reply(answer);
                    reply.data = lock(&down, &aad, &bytes)?;
                }
                Ok(reply)
            })
            .await?
        }
    })
}
struct RouteCheck {
    route: Route,
    target: Endpoint,
    mode: Mode,
    task: tokio::task::JoinHandle<Result<Channel>>,
}

impl Drop for RouteCheck {
    fn drop(&mut self) {
        self.task.abort()
    }
}

impl RouteCheck {
    fn start(route: Route, target: &Endpoint, mode: Mode, budget: u64) -> Self {
        let endpoint = target.clone();
        let task = tokio::spawn(async move {
            tokio::time::timeout(
                Duration::from_millis(budget),
                Channel::connect(&endpoint, mode),
            )
            .await?
        });
        Self {
            route,
            target: target.clone(),
            mode,
            task,
        }
    }
}

pub struct Client {
    pub link: Link,
    device: Arc<Device>,
    session: Option<SessionKey>,
    socket: Option<Channel>,
    path: Option<Route>,
    retry_direct: u64,
    retry_quic: u64,
    retry_local: u64,
    checked_lan: Option<Endpoint>,
    probing: Option<RouteCheck>,
    blocked: bool,
    pub force_relay: bool,
    pub mode: Mode,
}
#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub enum Route {
    Local,
    Direct,
    Server,
}
impl Client {
    pub fn new(link: Link, device: Arc<Device>) -> Self {
        Self {
            link,
            device,
            session: None,
            socket: None,
            path: None,
            retry_direct: 0,
            retry_quic: 0,
            retry_local: 0,
            checked_lan: None,
            probing: None,
            blocked: false,
            force_relay: false,
            mode: Mode::Auto,
        }
    }
    pub fn route(&self) -> Option<Route> {
        self.path
    }
    pub fn description(&self) -> String {
        match (self.path, self.socket.as_ref()) {
            (Some(Route::Local), _) => "IPC".into(),
            (Some(p), Some(s)) => format!("{p:?} · {:?}", s.path()),
            _ => "Offline".into(),
        }
    }
    fn reset_transport(&mut self) {
        self.probing = None;
        self.checked_lan = None;
        self.path = None;
        self.socket = None;
        self.session = None;
    }
    pub fn disconnect(&mut self) {
        self.reset_transport();
        self.retry_local = 0;
        self.retry_direct = 0;
        self.retry_quic = 0;
        self.blocked = false;
    }
    pub fn blocked(&self) -> bool {
        self.blocked
    }
    pub(crate) fn fail(&mut self, error: &anyhow::Error) {
        if trust_error(error) {
            self.blocked = true;
        } else if self.path == Some(Route::Local)
            && (self.link.lan.is_some() || self.link.server.is_some())
        {
            self.retry_local = now() + 5;
        }
        self.reset_transport();
    }
    fn prefer_local(&self) -> bool {
        cfg!(windows) && !self.force_relay && self.link.ipc.is_some() && self.retry_local <= now()
    }
    fn switch(&mut self, route: Route, socket: Channel) {
        self.probing = None;
        self.checked_lan = self.link.lan.clone();
        self.session = None;
        self.retry_quic = now() + 30;
        self.socket = Some(socket);
        self.path = Some(route);
    }
    fn endpoint(&self, route: Route) -> Option<&Endpoint> {
        match route {
            Route::Direct => self.link.lan.as_ref(),
            Route::Server => self.link.server.as_ref(),
            Route::Local => None,
        }
    }
    async fn update_route(&mut self) -> Result<()> {
        let Some(check) = self.probing.as_ref() else {
            return Ok(());
        };
        if self.endpoint(check.route) != Some(&check.target)
            || check.route == Route::Direct && self.force_relay
            || self.mode != Mode::Auto && self.mode != check.mode
        {
            self.probing = None;
            return Ok(());
        }
        if check.task.is_finished() {
            let check = self.probing.as_mut().unwrap();
            let route = check.route;
            let result = (&mut check.task).await;
            self.probing = None;
            match result {
                Ok(Ok(socket)) => self.switch(route, socket),
                Ok(Err(error)) if trust_error(&error) => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
    async fn choose(&mut self) -> Result<()> {
        ensure!(!self.blocked, "trust check failed");
        if self.force_relay && self.path.is_some_and(|p| p != Route::Server) {
            self.reset_transport();
        }
        if self.prefer_local() && self.path != Some(Route::Local) {
            self.reset_transport();
            self.path = Some(Route::Local);
        }
        if self.path == Some(Route::Local) {
            return Ok(());
        }
        self.update_route().await?;
        if self.probing.is_some() {
            return Ok(());
        }
        if !self.force_relay
            && self.path != Some(Route::Direct)
            && self.retry_direct <= now()
            && let Some(lan) = &self.link.lan
        {
            if self.path == Some(Route::Server) && self.checked_lan.as_ref() == Some(lan) {
                self.probing = Some(RouteCheck::start(Route::Direct, lan, self.mode, 1200));
                self.retry_direct = now() + 15;
                return Ok(());
            }
            self.checked_lan = Some(lan.clone());
            match tokio::time::timeout(
                Duration::from_millis(1200),
                Channel::connect(lan, self.mode),
            )
            .await
            {
                Ok(Ok(socket)) => {
                    self.switch(Route::Direct, socket);
                    return Ok(());
                }
                Ok(Err(error)) if trust_error(&error) => return Err(error),
                _ => self.retry_direct = now() + 15,
            }
        }
        if let Some(route) = self.path {
            if self.mode == Mode::Auto
                && self.retry_quic <= now()
                && self
                    .socket
                    .as_ref()
                    .is_some_and(|c| c.path() == crate::transport::Path::Wss)
                && let Some(target) = self.endpoint(route)
            {
                self.probing = Some(RouteCheck::start(route, target, Mode::Quic, 300));
                self.retry_quic = now() + 30;
            }
            return Ok(());
        }
        let endpoint = self.link.server.as_ref().context("manager unavailable")?;
        let socket = Channel::connect(endpoint, self.mode).await?;
        self.switch(Route::Server, socket);
        Ok(())
    }
    pub(crate) async fn mailbox(&mut self) -> Result<Channel> {
        ensure!(!self.blocked, "trust check failed");
        let endpoint = self.link.server.as_ref().context("no Server configured")?;
        let connection = Channel::connect(endpoint, self.mode).await;
        if let Err(e) = &connection
            && trust_error(e)
        {
            self.fail(e);
        }
        connection
    }
    pub(crate) fn mail(&self, command: &Command) -> Result<Frame> {
        ensure!(
            !self.blocked && command.space == self.link.space && command.action.may_queue(),
            "live confirmation required"
        );
        let raw = wire::command(command.clone());
        let packet = Packet {
            version: VERSION,
            channel: "offline".into(),
            seq: 0,
            data: self
                .device
                .seal(self.link.peer.encryption_key(), "offline/2", &raw)?,
        };
        ensure!(packet.data.len() <= 512 * 1024, "offline request too large");
        Ok(Frame::post(
            &self.link.mailbox,
            packet.encode_to_vec(),
            command.expires,
        ))
    }
    async fn transmit(&mut self, packet: Packet) -> Result<Vec<u8>> {
        let data = packet.encode_to_vec();
        let mut frame = Frame::new(Op::Direct, "");
        frame.data = data;
        #[cfg(windows)]
        if self.path == Some(Route::Local) {
            let response =
                crate::pipe::call(self.link.ipc.as_ref().context("no pipe")?, frame).await?;
            ensure!(response.status != 204, "expired channel");
            return Ok(response.data);
        }
        let conn = self.socket.as_mut().context("connection absent")?;
        if self.path == Some(Route::Direct) {
            let response = conn.send(frame).await?;
            ensure!(response.status != 204, "expired channel");
            return Ok(response.data);
        }
        let mut send = Frame::post(&self.link.mailbox, frame.data, now() + 35);
        send.wait_ms = 4000;
        let id = send.id.clone();
        let submitted = conn.send(send).await?;
        ensure!(submitted.id == id, "unconfirmed or rejected response");
        if submitted.status == 200 {
            ensure!(
                !submitted.data.is_empty() && submitted.reply_digest == digest(&submitted.data),
                "unconfirmed or rejected response"
            );
            return Ok(submitted.data);
        }
        ensure!(submitted.status != 204, "manager receipt pending");
        ensure!(submitted.status == 202, "unconfirmed or rejected response");
        let mut read = Frame::new(Op::Receive, id);
        read.wait_ms = 4000;
        let response = conn.send(read).await?;
        ensure!(response.status != 204, "manager receipt pending");
        ensure!(
            response.status == 200 && response.id == digest(&response.data),
            "unconfirmed or rejected response"
        );
        let ack = response.ack();
        conn.send(ack).await?;
        Ok(response.data)
    }
    async fn handshake(&mut self) -> Result<()> {
        let ephemeral = Exchange::ephemeral();
        let hello = Hello {
            space: self.link.space.clone(),
            issued: now(),
            reply_key: ephemeral.public(),
            nonce: random::<32>().to_vec(),
        };
        let data = self.device.seal(
            self.link.peer.encryption_key(),
            "hello/2",
            &wire::encode(&hello),
        )?;
        let response = self
            .transmit(Packet {
                version: VERSION,
                data,
                ..Default::default()
            })
            .await?;
        let (from, bytes) = ephemeral
            .open("welcome/2", &response)
            .context("trust check failed")?;
        ensure!(from == self.link.peer, "manager identity mismatch");
        let welcome: Welcome = wire::decode(&bytes).context("trust check failed")?;
        ensure!(
            welcome.nonce == hello.nonce && (now() + 1..=now() + 365).contains(&welcome.expires),
            "stale welcome"
        );
        self.session = Some(SessionKey::establish(
            &welcome,
            &from.id(),
            &self.link.space,
        )?);
        Ok(())
    }
    async fn perform(&mut self, request: &[u8]) -> Result<Reply> {
        let s = self.session.as_mut().context("no session")?;
        s.seq += 1;
        let aad = s.aad(s.seq);
        let down = s.down.clone();
        let data = lock(&s.up, &aad, request)?;
        let packet = Packet {
            version: VERSION,
            channel: s.id.clone(),
            seq: s.seq,
            data,
        };
        let answer = self.transmit(packet).await?;
        let reply = unlock(&down, &aad, &answer).context("trust check failed")?;
        wire::read_reply(&reply).context("trust check failed")
    }
    async fn prepare(&mut self) -> Result<()> {
        self.choose().await?;
        if self.session.as_ref().is_none_or(|s| s.until <= now() + 5) {
            self.handshake().await?;
        }
        Ok(())
    }
    pub async fn call(&mut self, request: Request) -> Result<Reply> {
        let read = matches!(
            request,
            Request::Sync(_) | Request::Part { .. } | Request::Lookup(_) | Request::Inspect { .. }
        );
        let bulk = matches!(request, Request::Part { .. })
            || matches!(&request, Request::Sync(probe) if probe.previous.is_empty());
        let request = wire::request(request);
        let mut attempted = false;
        loop {
            if let Err(error) = self.prepare().await {
                let route = self.path;
                self.fail(&error);
                if self.blocked || attempted || route.is_none() || route == Some(Route::Server) {
                    return Err(error);
                }
                if route == Some(Route::Direct) && self.link.server.is_some() {
                    self.retry_direct = now() + 15;
                }
                attempted = true;
                continue;
            }
            let result = if read && !attempted && !(bulk && self.path == Some(Route::Server)) {
                match tokio::time::timeout(Duration::from_millis(900), self.perform(&request)).await
                {
                    Ok(r) => r,
                    Err(_) => Err(anyhow::anyhow!("read timed out")),
                }
            } else {
                self.perform(&request).await
            };
            match result {
                Ok(reply) => return Ok(reply),
                Err(error) => {
                    self.fail(&error);
                    if !read || self.blocked || attempted {
                        return Err(error);
                    }
                    attempted = true;
                }
            }
        }
    }
}
pub fn trust_error(e: &anyhow::Error) -> bool {
    e.chain().any(|error| {
        let message = error.to_string().to_lowercase();
        message.contains("certificate")
            || message.contains("trust check failed")
            || message.contains("ipc rejected")
            || message.contains("invalid handshake")
            || message.contains("invalid reply")
            || message.contains("untrusted checkpoint")
            || message.contains("identity mismatch")
            || message.contains("handshake rejected")
            || message.contains("peer incompatible")
            || message.contains("signature")
            || message.contains("authentication failed")
            || message.contains("wrong space")
            || message.contains("encapsulation")
            || message.contains("stale welcome")
            || message.contains("unconfirmed or rejected response")
    })
}
pub async fn relay_service(endpoint: &Endpoint, route: &str, svc: Service) -> Result<()> {
    let mut conn = Channel::connect(endpoint, Mode::Auto).await?;
    loop {
        let mut receive = Frame::new(Op::Receive, route);
        receive.wait_ms = 3000;
        let frame = conn.send(receive).await?;
        if frame.status == 204 {
            continue;
        }
        if frame.id == digest(&frame.data) {
            let mut direct = Frame::new(Op::Direct, "");
            direct.data.clone_from(&frame.data);
            if let Ok(reply) = svc.dispatch(direct).await {
                ensure!(reply.status != 503, "delivery not persisted");
                if reply.status == 200 {
                    let mut answer = Frame::post(&frame.id, reply.data, now() + 60);
                    answer.ack_route.clone_from(&frame.route);
                    let expected = answer.id.clone();
                    let posted = conn.send(answer).await?;
                    ensure!(
                        posted.status == 202 && posted.id == expected,
                        "unconfirmed or rejected response"
                    );
                    if posted.ack_route == frame.route {
                        continue;
                    }
                    ensure!(
                        posted.ack_route.is_empty(),
                        "unconfirmed or rejected response"
                    );
                }
            }
        }
        conn.send(frame.ack()).await?;
    }
}

#[cfg(test)]
mod recheck;
