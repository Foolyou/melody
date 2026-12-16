use crate::{Endpoint, Frame, LIMIT, Op, VERSION, b64, random, un64, write_private};
use anyhow::{Context, Result, ensure};
use futures_util::{SinkExt, StreamExt, stream::FuturesUnordered};
use prost::Message;
use quinn::{
    Endpoint as Quic,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use rustls::{
    ClientConfig, RootCertStore, ServerConfig,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName},
};
use serde::{Deserialize, Serialize};
use std::{fs, future::Future, net::SocketAddr, pin::Pin, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message as WebMessage, protocol::WebSocketConfig},
};
const NAME: &str = "melody.local";
const HANDSHAKE: Duration = Duration::from_secs(5);
const AUTO_PROBE: Duration = Duration::from_millis(180);
const IDLE: Duration = Duration::from_secs(65);
const ALPN: &[u8] = b"melody/1";

#[derive(Serialize, Deserialize, Clone)]
pub struct Identity {
    certificate: String,
    private_key: String,
    access: String,
}
impl Identity {
    pub fn create() -> Result<Self> {
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(vec![NAME.to_owned()])?;
        Ok(Self {
            certificate: b64(cert.der()),
            private_key: b64(signing_key.serialize_der()),
            access: b64(random::<32>()),
        })
    }
    pub fn init(dir: &std::path::Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let id = Self::create()?;
        write_private(&dir.join("listener.key"), &serde_json::to_vec(&id)?)?;
        Ok(id)
    }
    pub fn load(dir: &std::path::Path) -> Result<Self> {
        Ok(serde_json::from_slice(
            &fs::read(dir.join("listener.key")).context("instance not initialized")?,
        )?)
    }
    pub fn endpoint(&self, address: String) -> Endpoint {
        Endpoint {
            address,
            certificate: self.certificate.clone(),
            access: self.access.clone(),
        }
    }
    fn tls(&self) -> Result<ServerConfig> {
        let key = PrivatePkcs8KeyDer::from(un64(&self.private_key)?);
        let cert = CertificateDer::from(un64(&self.certificate)?);
        Ok(ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())?)
    }
}
#[allow(
    deprecated,
    reason = "outer TLS transport uses ring, payloads require independent X-Wing and dual signatures"
)]
pub(crate) fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
fn client_tls(dst: &Endpoint) -> Result<ClientConfig> {
    let certificate = un64(&dst.certificate)?;
    if certificate.len() == 32 {
        let verifier = crate::pin::Pinned(certificate.try_into().expect("checked length"));
        return Ok(ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth());
    }
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(un64(&dst.certificate)?))?;
    Ok(ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth())
}
fn ws_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_frame_size(Some(LIMIT))
        .max_message_size(Some(LIMIT))
}
fn transport() -> Arc<quinn::TransportConfig> {
    let mut cfg = quinn::TransportConfig::default();
    cfg.max_concurrent_uni_streams(0u8.into())
        .max_concurrent_bidi_streams(4u8.into())
        .keep_alive_interval(Some(Duration::from_secs(12)))
        .max_idle_timeout(Some(
            quinn::IdleTimeout::try_from(IDLE).expect("fixed timeout"),
        ));
    Arc::new(cfg)
}
type Call = Pin<Box<dyn Future<Output = Result<Frame>> + Send>>;
pub type Service = Arc<StreamService>;
pub struct StreamService(Box<dyn Fn(Frame) -> Call + Send + Sync>);
impl StreamService {
    pub fn new<F, U>(f: F) -> Service
    where
        F: Fn(Frame) -> U + Send + Sync + 'static,
        U: Future<Output = Result<Frame>> + Send + 'static,
    {
        Arc::new(Self(Box::new(move |req| Box::pin(f(req)))))
    }
    pub async fn dispatch(&self, req: Frame) -> Result<Frame> {
        (self.0)(req).await
    }
    pub async fn handle(&self, bytes: &[u8], access: &str) -> Result<Vec<u8>> {
        ensure!(bytes.len() <= LIMIT, "request too large");
        let mut frame = Frame::decode(bytes)?;
        ensure!(
            frame.version == VERSION
                && (bool::from(frame.access.as_bytes().ct_eq(access.as_bytes()))
                    || (frame.op() == Op::Locate
                        && frame.access == frame.route
                        && frame.route.len() == 43)),
            "peer rejected"
        );
        frame.access.clear();
        let response = timeout(Duration::from_secs(25), self.dispatch(frame))
            .await?
            .unwrap_or_else(|_| Frame::failure(400));
        ensure!(response.encoded_len() <= LIMIT, "response too large");
        Ok(response.encode_to_vec())
    }
}
pub struct Listener {
    pub address: SocketAddr,
    tasks: Vec<JoinHandle<()>>,
    close: Quic,
    lifetime: tokio::sync::watch::Sender<bool>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.lifetime.send_replace(true);
        self.close.close(0u32.into(), b"closed");
        for task in &self.tasks {
            task.abort()
        }
    }
}
async fn bind_pair(bind: SocketAddr) -> Result<(TcpListener, std::net::UdpSocket)> {
    for attempt in 0..16 {
        let tcp = TcpListener::bind(bind).await?;
        match std::net::UdpSocket::bind(tcp.local_addr()?) {
            Ok(udp) => return Ok((tcp, udp)),
            Err(e)
                if bind.port() == 0
                    && attempt < 15
                    && matches!(
                        e.kind(),
                        std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
                    ) =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
    anyhow::bail!("no joint endpoint")
}
fn quic_server(socket: std::net::UdpSocket, id: &Identity) -> Result<Quic> {
    let mut qtls = id.tls()?;
    qtls.alpn_protocols = vec![ALPN.to_vec()];
    let mut cfg = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(qtls)?));
    cfg.transport_config(transport());
    Ok(Quic::new(
        Default::default(),
        Some(cfg),
        socket,
        Arc::new(quinn::TokioRuntime),
    )?)
}
impl Listener {
    pub async fn bind(bind: SocketAddr, id: &Identity, svc: Service) -> Result<Self> {
        let (socket, udp) = bind_pair(bind).await?;
        let address = socket.local_addr()?;
        let tls = tokio_rustls::TlsAcceptor::from(Arc::new(id.tls()?));
        let quic = quic_server(udp, id)?;
        let close = quic.clone();
        let (lifetime, done) = tokio::sync::watch::channel(false);
        let mut tasks = vec![];
        let service = svc.clone();
        let auth = id.access.clone();
        tasks.push(tokio::spawn(async move {
            let cap = Arc::new(Semaphore::new(128));
            while let Ok((stream, _)) = socket.accept().await {
                let Ok(guard) = cap.clone().try_acquire_owned() else {
                    continue;
                };
                let (tls, service, auth, mut done) =
                    (tls.clone(), service.clone(), auth.clone(), done.clone());
                tokio::spawn(async move {
                    let _permit = guard;
                    tokio::select! {
                        _=done.changed()=>{},
                        _=handle_web(stream,tls,service,auth)=>{}
                    }
                });
            }
        }));
        let auth = id.access.clone();
        tasks.push(tokio::spawn(async move {
            let cap = Arc::new(Semaphore::new(128));
            while let Some(incoming) = quic.accept().await {
                let Ok(guard) = cap.clone().try_acquire_owned() else {
                    incoming.refuse();
                    continue;
                };
                let (svc, auth) = (svc.clone(), auth.clone());
                tokio::spawn(async move {
                    let _permit = guard;
                    let Ok(Ok(conn)) = timeout(HANDSHAKE, incoming).await else {
                        return;
                    };
                    while let Ok(Ok((mut send, mut recv))) = timeout(IDLE, conn.accept_bi()).await {
                        let Ok(Ok(raw)) = timeout(HANDSHAKE, recv.read_to_end(LIMIT)).await else {
                            break;
                        };
                        let Ok(reply) = svc.handle(&raw, &auth).await else {
                            break;
                        };
                        if timeout(HANDSHAKE, send.write_all(&reply)).await.is_err()
                            || send.finish().is_err()
                        {
                            break;
                        }
                    }
                });
            }
        }));
        Ok(Self {
            address,
            tasks,
            close,
            lifetime,
        })
    }
    pub fn healthy(&self) -> bool {
        self.tasks.iter().all(|t| !t.is_finished())
    }
}
async fn handle_web(
    stream: TcpStream,
    tls: tokio_rustls::TlsAcceptor,
    service: Service,
    auth: String,
) -> Result<()> {
    stream.set_nodelay(true)?;
    let tls = timeout(HANDSHAKE, tls.accept(stream)).await??;
    let mut ws = timeout(
        HANDSHAKE,
        tokio_tungstenite::accept_async_with_config(tls, Some(ws_config())),
    )
    .await??;
    loop {
        match timeout(IDLE, ws.next()).await?.context("closed")?? {
            WebMessage::Binary(b) => {
                let reply = service.handle(&b, &auth).await?;
                timeout(HANDSHAKE, ws.send(WebMessage::binary(reply))).await??;
            }
            WebMessage::Ping(_) => ws.flush().await?,
            _ => break,
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Path {
    Quic,
    Wss,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Quic,
    Wss,
}
type WebSocket = WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>>;
enum Connection {
    Quic(Quic, quinn::Connection),
    Web(Box<WebSocket>),
}
type Network = tokio::sync::watch::Receiver<bool>;
static ROUTE: std::sync::LazyLock<tokio::sync::watch::Sender<bool>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel(true).0);

pub fn network_changed(available: bool) {
    ROUTE.send_replace(available);
}

async fn on_network<T>(route: &mut Network, io: impl Future<Output = Result<T>>) -> Result<T> {
    ensure!(!route.has_changed()?, "network changed");
    tokio::select! {
        biased;
        result=io=>result,
        _=route.changed()=>anyhow::bail!("network changed"),
    }
}

pub struct Channel {
    io: Connection,
    route: Network,
    access: String,
    valid: bool,
}
impl Channel {
    pub fn path(&self) -> Path {
        match self.io {
            Connection::Quic(..) => Path::Quic,
            Connection::Web(_) => Path::Wss,
        }
    }
    pub async fn connect(target: &Endpoint, mode: Mode) -> Result<Self> {
        Box::pin(Self::connect_on(target, mode, ROUTE.subscribe())).await
    }
    async fn connect_on(target: &Endpoint, mode: Mode, mut route: Network) -> Result<Self> {
        if !*route.borrow_and_update() {
            let _ = timeout(Duration::from_millis(480), route.wait_for(|ready| *ready)).await;
        }
        let io = on_network(&mut route, Self::dial(target, mode)).await?;
        Ok(Self {
            io,
            route,
            access: target.access.clone(),
            valid: true,
        })
    }
    async fn dial(target: &Endpoint, mode: Mode) -> Result<Connection> {
        target.validate()?;
        let addrs: Vec<_> = timeout(HANDSHAKE, tokio::net::lookup_host(&target.address))
            .await??
            .collect();
        ensure!(!addrs.is_empty(), "no address");
        let mut probes = FuturesUnordered::new();
        if mode != Mode::Wss {
            let until = tokio::time::Instant::now() + 2 * AUTO_PROBE;
            for &addr in &addrs {
                if mode == Mode::Quic {
                    if let Some(conn) = Self::quic(target, addr).await? {
                        return Ok(conn);
                    }
                    continue;
                }
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                probes.push(Self::quic(target, addr));
                if let Ok(ready) =
                    timeout(left.min(AUTO_PROBE), Self::first_quic(&mut probes)).await
                    && let Some(conn) = ready?
                {
                    return Ok(conn);
                }
            }
        }
        ensure!(mode != Mode::Quic, "QUIC unavailable");
        let web = Self::web(target, &addrs);
        tokio::pin!(web);
        let result = tokio::select! {
            biased;
            ready = Self::first_quic(&mut probes) => return match ready? {
                Some(conn) => Ok(conn),
                None => web.await,
            },
            result = &mut web => result,
        };
        if let Err(error) = &result
            && let Some(cause) = error.downcast_ref::<std::io::Error>()
            && matches!(
                cause.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::NetworkUnreachable
                    | std::io::ErrorKind::HostUnreachable
            )
            && let Some(conn) = Self::first_quic(&mut probes).await?
        {
            return Ok(conn);
        }
        result
    }
    async fn first_quic(
        probes: &mut FuturesUnordered<impl Future<Output = Result<Option<Connection>>>>,
    ) -> Result<Option<Connection>> {
        while let Some(result) = probes.next().await {
            if let Some(conn) = result? {
                return Ok(Some(conn));
            }
        }
        Ok(None)
    }
    async fn quic(target: &Endpoint, addr: SocketAddr) -> Result<Option<Connection>> {
        let bind = if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let Ok(mut endpoint) = Quic::client(bind.parse()?) else {
            return Ok(None);
        };
        let mut tls = client_tls(target)?;
        tls.alpn_protocols = vec![ALPN.to_vec()];
        let mut cfg = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
        cfg.transport_config(transport());
        endpoint.set_default_client_config(cfg);
        let attempt = endpoint.connect(addr, NAME)?;
        match timeout(HANDSHAKE, attempt).await {
            Ok(Ok(conn)) => Ok(Some(Connection::Quic(endpoint, conn))),
            Ok(Err(quinn::ConnectionError::TransportError(e))) => {
                anyhow::bail!("QUIC handshake rejected: {}", e.code)
            }
            _ => Ok(None),
        }
    }
    async fn web(target: &Endpoint, addrs: &[SocketAddr]) -> Result<Connection> {
        let socket = timeout(HANDSHAKE, TcpStream::connect(addrs)).await??;
        socket.set_nodelay(true)?;
        let connector = tokio_rustls::TlsConnector::from(Arc::new(client_tls(target)?));
        let stream = timeout(
            HANDSHAKE,
            connector.connect(ServerName::try_from(NAME)?, socket),
        )
        .await??;
        let uri = format!("wss://{}/v1", target.address);
        let (ws, _) = timeout(
            HANDSHAKE,
            tokio_tungstenite::client_async_with_config(uri, stream, Some(ws_config())),
        )
        .await??;
        Ok(Connection::Web(Box::new(ws)))
    }
    pub async fn send(&mut self, mut frame: Frame) -> Result<Frame> {
        ensure!(self.valid, "stale connection");
        self.valid = false;
        frame.access.clone_from(&self.access);
        ensure!(frame.encoded_len() <= LIMIT, "packet too large");
        let raw = frame.encode_to_vec();
        let limit = Duration::from_millis(4500 + frame.wait_ms.min(15000) as u64);
        let exchange = async {
            match &mut self.io {
                Connection::Quic(endpoint, conn) => {
                    let _keepalive = endpoint;
                    let (mut send, mut recv) = conn.open_bi().await?;
                    send.write_all(&raw).await?;
                    send.finish()?;
                    Ok::<_, anyhow::Error>(recv.read_to_end(LIMIT).await?)
                }
                Connection::Web(ws) => {
                    ws.send(WebMessage::binary(raw)).await?;
                    match ws.next().await.context("disconnected")?? {
                        WebMessage::Binary(b) => Ok(b.to_vec()),
                        _ => anyhow::bail!("invalid reply"),
                    }
                }
            }
        };
        let data = timeout(limit, on_network(&mut self.route, exchange)).await??;
        let answer = Frame::decode(data.as_slice())?;
        ensure!(
            answer.version == VERSION
                && answer.op == frame.op
                && answer.route == frame.route
                && (200..300).contains(&answer.status),
            "unconfirmed or rejected response"
        );
        self.valid = true;
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mailbox;
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Instant,
    };

    #[tokio::test]
    async fn route_change_releases_a_stuck_dial_and_never_replays_an_interrupted_write()
    -> Result<()> {
        let (signal, _) = tokio::sync::watch::channel(true);
        let id = Identity::create()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = id.endpoint(listener.local_addr()?.to_string());
        let dial = async {
            let (socket, _) = listener.accept().await?;
            signal.send_replace(true);
            Ok::<_, anyhow::Error>(socket)
        };
        let connect = Channel::connect_on(&target, Mode::Wss, signal.subscribe());
        let (failed, tcp) = timeout(Duration::from_secs(2), async {
            tokio::join!(connect, dial)
        })
        .await?;
        assert!(failed.is_err_and(|e| e.to_string() == "network changed"));
        drop(tcp?);
        for mode in [Mode::Wss, Mode::Quic] {
            let delivered = Arc::new(AtomicUsize::new(0));
            let arrived = Arc::new(tokio::sync::Notify::new());
            let count = delivered.clone();
            let notify = arrived.clone();
            let service = StreamService::new(move |frame| {
                let count = count.clone();
                let notify = notify.clone();
                async move {
                    if frame.op() == Op::Post {
                        count.fetch_add(1, Ordering::SeqCst);
                        notify.notify_one();
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                    Ok(frame.response())
                }
            });
            let live = Listener::bind("127.0.0.1:0".parse()?, &id, service).await?;
            let endpoint = id.endpoint(live.address.to_string());
            let mut channel = Channel::connect_on(&endpoint, mode, signal.subscribe()).await?;
            let frame = Frame::post("test", vec![1], crate::now() + 30);
            let write = channel.send(frame.clone());
            let switch = async {
                arrived.notified().await;
                signal.send_replace(true);
            };
            let (result, _) = timeout(Duration::from_secs(2), async {
                tokio::join!(write, switch)
            })
            .await?;
            assert!(result.is_err_and(|e| e.to_string() == "network changed"));
            assert!(channel.send(frame).await.is_err());
            signal.send_replace(false);
            let reconnect = Channel::connect_on(&endpoint, mode, signal.subscribe());
            tokio::pin!(reconnect);
            assert!(
                timeout(Duration::from_millis(60), &mut reconnect)
                    .await
                    .is_err()
            );
            signal.send_replace(true);
            let mut next = timeout(Duration::from_secs(1), reconnect).await??;
            assert_eq!(next.send(Frame::new(Op::Ping, "")).await?.status, 200);
            assert_eq!(delivered.load(Ordering::SeqCst), 1);
        }
        Ok(())
    }

    #[tokio::test]
    async fn auto_keeps_delayed_quic_while_web_handshake_stalls() -> Result<()> {
        for valid in [true, false] {
            let (tcp, udp) = bind_pair("127.0.0.1:0".parse()?).await?;
            let trusted = Identity::create()?;
            let target = trusted.endpoint(tcp.local_addr()?.to_string());
            let id = if valid { trusted } else { Identity::create()? };
            let server = quic_server(udp, &id)?;
            let accept = async {
                let incoming = server.accept().await.context("missing QUIC attempt")?;
                let (_stalled, _) = tcp.accept().await?;
                Ok::<_, anyhow::Error>(incoming.await)
            };
            let (response, remote) = timeout(Duration::from_secs(3), async {
                tokio::join!(Channel::connect(&target, Mode::Auto), accept)
            })
            .await?;
            if valid {
                assert_eq!(response?.path(), Path::Quic);
                remote??;
            } else {
                assert!(response.is_err_and(|e| e.to_string().contains("QUIC handshake rejected")));
                assert!(remote?.is_err());
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn auto_keeps_pending_quic_when_tcp_is_refused() -> Result<()> {
        let (tcp, udp) = bind_pair("127.0.0.1:0".parse()?).await?;
        let id = Identity::create()?;
        let target = id.endpoint(tcp.local_addr()?.to_string());
        drop(tcp);
        let server = quic_server(udp, &id)?;
        let accept = async {
            let incoming = server.accept().await.context("missing QUIC attempt")?;
            tokio::time::sleep(AUTO_PROBE + Duration::from_millis(80)).await;
            Ok::<_, anyhow::Error>(incoming.await?)
        };
        let (client, remote) = timeout(Duration::from_secs(3), async {
            tokio::join!(Channel::connect(&target, Mode::Auto), accept)
        })
        .await?;
        assert_eq!(client?.path(), Path::Quic);
        remote?;
        Ok(())
    }

    #[tokio::test]
    async fn auto_rejects_an_untrusted_web_handshake_even_with_quic_pending() -> Result<()> {
        let (tcp, _silent) = bind_pair("127.0.0.1:0".parse()?).await?;
        let target = Identity::create()?.endpoint(tcp.local_addr()?.to_string());
        let tls = tokio_rustls::TlsAcceptor::from(Arc::new(Identity::create()?.tls()?));
        let reject = async {
            let (stream, _) = tcp.accept().await?;
            ensure!(tls.accept(stream).await.is_err());
            Ok::<_, anyhow::Error>(())
        };
        let (client, remote) = timeout(Duration::from_secs(3), async {
            tokio::join!(Channel::connect(&target, Mode::Auto), reject)
        })
        .await?;
        remote?;
        assert!(client.is_err_and(|e| e.to_string().to_lowercase().contains("certificate")));
        Ok(())
    }

    #[tokio::test]
    async fn auto_uses_wss_for_silent_udp_but_not_for_a_changed_quic_identity() -> Result<()> {
        let (socket, silent) = bind_pair("127.0.0.1:0".parse()?).await?;
        let addr = socket.local_addr()?;
        let id = Identity::create()?;
        let target = id.endpoint(addr.to_string());
        let attempts = Arc::new(AtomicUsize::new(0));
        let web = {
            let attempts = attempts.clone();
            let service = Mailbox::open(":memory:")?.service();
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(id.tls()?));
            let access = id.access.clone();
            tokio::spawn(async move {
                while let Ok((tcp, _)) = socket.accept().await {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    tokio::spawn(handle_web(
                        tcp,
                        tls.clone(),
                        service.clone(),
                        access.clone(),
                    ));
                }
            })
        };

        let started = Instant::now();
        let mut wss = Channel::connect(&target, Mode::Auto)
            .await
            .context("auto connect")?;
        assert_eq!(wss.path(), Path::Wss);
        assert_eq!(wss.send(Frame::new(Op::Ping, "")).await?.status, 200);
        println!("UDP silent, pinned WSS ping in {:?}", started.elapsed());
        drop(wss);
        let impostor = quic_server(silent, &Identity::create()?).context("test identity")?;
        let bad = tokio::spawn(async move {
            while let Some(incoming) = impostor.accept().await {
                tokio::spawn(async move {
                    let _ = incoming.await;
                });
            }
        });
        let rejected = Channel::connect(&target, Mode::Auto).await;
        assert!(rejected.is_err_and(|e| e.to_string().contains("QUIC handshake rejected")));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        let mut positive = Channel::connect(&target, Mode::Wss).await?;
        assert_eq!(positive.send(Frame::new(Op::Ping, "")).await?.status, 200);
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        web.abort();
        bad.abort();
        Ok(())
    }
}
