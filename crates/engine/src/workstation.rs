mod enrollment;
pub use enrollment::{EnrollmentItem, EnrollmentOutcome, EnrollmentPreview, PreparedEnrollment};
mod startup;
mod supervisor;
use crate::{
    domain::checksum,
    pipe::Pipe,
    sdk::Sdk,
    station::{Setup, Station},
    store::Store,
    transport::{Endpoint, Frame, Identity, Listener, Op, StreamService, write_private},
};
use anyhow::{Context, Result, ensure};
pub use startup::Startup;
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
pub use supervisor::ServiceEvent;
use tokio::{sync::Notify, time::sleep};

#[derive(Clone)]
pub struct Instance {
    pub root: PathBuf,
    pub name: String,
}
impl Instance {
    pub fn new(root: PathBuf, name: &str) -> Result<Self> {
        ensure!(
            !name.is_empty()
                && name.len() <= 32
                && name.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || b == b'-'
                    || b == b'_'),
            "invalid instance"
        );
        Ok(Self {
            root,
            name: name.to_string(),
        })
    }
    pub fn dir(&self, role: &str) -> PathBuf {
        self.root.join(role).join(&self.name)
    }
    fn control(&self, role: &str) -> String {
        format!(
            "{}-{}-{}-control",
            role,
            self.name,
            &checksum(self.root.to_string_lossy().as_bytes())[..12]
        )
    }
    pub async fn ping(&self, role: &str) -> bool {
        crate::pipe::call(&self.control(role), Frame::new(Op::Ping, ""))
            .await
            .is_ok()
    }
    pub async fn watch(&self, role: &str) -> Result<()> {
        let pipe = Pipe::bind(&self.control(role))?;
        let stop = Arc::new(Notify::new());
        let trigger = stop.clone();
        let ops = StreamService::new(move |frame| {
            let trigger = trigger.clone();
            async move {
                match frame.op() {
                    Op::Ping => {}
                    Op::Direct if frame.route == "stop" => trigger.notify_one(),
                    _ => anyhow::bail!("invalid management action"),
                }
                Ok(frame.response())
            }
        });
        tokio::select! {
            result=pipe.run(String::new(),ops)=>result,
            _=stop.notified()=>{sleep(Duration::from_millis(120)).await;Ok(())}
        }
    }
    pub fn server_address(&self) -> Result<SocketAddr> {
        let file = self.dir("server").join("bind");
        if file.exists() {
            return Ok(fs::read_to_string(file)?.trim().parse()?);
        }
        Ok((Ipv4Addr::LOCALHOST, 443).into())
    }
    fn args(&self, role: &str, action: &str) -> Result<Vec<String>> {
        ensure!(matches!(role, "server" | "manager"), "unsupported role");
        let mut args = vec![
            "--home".into(),
            self.root.to_str().context("invalid path")?.into(),
            "--instance".into(),
            self.name.clone(),
            role.into(),
            action.into(),
        ];
        if role == "server" && action == "run" {
            args.extend(["--bind".into(), self.server_address()?.to_string()]);
        }
        Ok(args)
    }
    fn executable() -> Result<PathBuf> {
        let exe = std::env::current_exe()?.with_file_name("melody.exe");
        ensure!(exe.is_file(), "CLI missing");
        Ok(exe)
    }
    pub fn configure(
        &self,
        sdk: &mut Sdk,
        projects: Vec<(String, PathBuf)>,
        label: String,
        server: Option<Endpoint>,
        lan: Option<String>,
        synthetic: bool,
    ) -> Result<()> {
        self.install(
            sdk,
            Setup {
                root: self.root.clone(),
                instance: self.name.clone(),
                label,
                projects,
                relay: server,
                lan,
                synthetic,
            },
            false,
        )
    }
    pub fn configure_folders(&self, sdk: &mut Sdk, server: Endpoint, label: String) -> Result<()> {
        server.validate()?;
        self.install(
            sdk,
            Setup {
                root: self.root.clone(),
                instance: self.name.clone(),
                label,
                projects: vec![],
                relay: Some(server),
                lan: None,
                synthetic: false,
            },
            true,
        )
    }
    fn install(&self, sdk: &mut Sdk, profile: Setup, allow_folders: bool) -> Result<()> {
        let destination = self.dir("manager");
        ensure!(!destination.try_exists()?, "already initialized");
        fs::create_dir_all(self.root.join("manager"))?;
        let stage = tempfile::tempdir_in(self.root.join("manager"))?;
        let store = Store::service(stage.path(), true)?;
        let manager = Station::initialize(store, profile, &sdk.id(), allow_folders)?;
        let route = manager.route();
        let view = manager.ledger.view.clone();
        drop(manager);
        fs::rename(stage.path(), &destination)?;
        if let Err(err) = sdk.trust_local(route, view) {
            fs::rename(destination, stage.path())?;
            return Err(err);
        }
        Ok(())
    }
    pub async fn create_local(
        &self,
        sdk: &mut Sdk,
        projects: Vec<(String, PathBuf)>,
        label: String,
        synthetic: bool,
        network: bool,
    ) -> Result<()> {
        ensure!(
            !self.dir("server").exists() && !self.dir("manager").exists(),
            "already initialized"
        );
        ensure!(
            projects.iter().all(|(_, p)| synthetic || p.is_dir()),
            "missing project"
        );
        let host = if network {
            local_network()?
        } else {
            Ipv4Addr::LOCALHOST
        };
        let addr = free_port(host)?;
        let peer = loop {
            let peer = free_port(host)?;
            if peer != addr {
                break peer;
            }
        };
        fs::create_dir_all(self.root.join("server"))?;
        let stage = tempfile::tempdir_in(self.root.join("server"))?;
        let identity = Identity::init(stage.path())?;
        write_private(&stage.path().join("bind"), addr.to_string().as_bytes())?;
        let destination = self.dir("server");
        fs::rename(stage.path(), &destination)?;
        if let Err(err) = self.configure(
            sdk,
            projects,
            label,
            Some(identity.endpoint(addr.to_string())),
            Some(peer.to_string()),
            synthetic,
        ) {
            fs::rename(destination, stage.path())?;
            return Err(err);
        }
        self.start("server").await?;
        if let Err(err) = self.start("manager").await {
            self.stop("server").await?;
            return Err(err);
        }
        Ok(())
    }
    pub fn open(&self) -> Result<Station> {
        let store = Store::service(&self.dir("manager"), false)?;
        let station = Station::resume(store)?;
        ensure!(
            station.setup().root == self.root && station.setup().instance == self.name,
            "instance identity mismatch"
        );
        Ok(station)
    }
    pub async fn run(&self) -> Result<()> {
        let lock_path = self.dir("manager").join("running");
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock.try_lock().context("instance active")?;
        let store = Store::service(&self.dir("manager"), false)?;
        if let Some(worker) = store.get::<crate::verifier::Worker>("worker")? {
            return tokio::select! {
                result=self.watch("manager")=>result,
                result=Box::pin(worker.run(store, &self.name))=>result,
            };
        }
        let station = Station::resume(store)?;
        ensure!(
            station.setup().root == self.root && station.setup().instance == self.name,
            "instance identity mismatch"
        );
        let link = station.route();
        let identity = station.identity().clone();
        let pipe = Pipe::bind(&station.setup().pipe())?;
        let state = Arc::new(Mutex::new(station));
        let service = Station::service(&state)?;
        let local = Station::local_service(&state)?;
        let _listener = if let Some(lan) = link.lan {
            let addr: SocketAddr = lan.address.parse()?;
            ensure!(
                matches!(addr.ip(),std::net::IpAddr::V4(ip) if ip.is_private()||ip.is_loopback()),
                "invalid instance address"
            );
            Some(Listener::bind(addr, &identity, service.clone()).await?)
        } else {
            None
        };
        tokio::select! {
            result=self.watch("manager")=>result,
            result=pipe.run(String::new(),local)=>result,
            result=Station::run_manager(state,service)=>result,
        }
    }
}
fn command_line(exe: &std::path::Path, args: Vec<String>) -> Result<String> {
    let mut command = format!("\"{}\"", exe.display());
    for arg in args {
        ensure!(
            !arg.contains(['"', '\0']) && !arg.ends_with('\\'),
            "invalid service argument"
        );
        command.push_str(&format!(" \"{arg}\""));
    }
    Ok(command)
}
fn spawn_detached(exe: &std::path::Path, args: Vec<String>) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW},
    };
    let app: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let command = command_line(exe, args)?;
    let mut line: Vec<_> = command.encode_utf16().chain([0]).collect();
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    unsafe {
        ensure!(
            CreateProcessW(
                app.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_NO_WINDOW,
                null(),
                null(),
                &startup,
                &mut info
            ) != 0,
            "service did not start"
        );
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
    }
    Ok(())
}
pub fn local_network() -> Result<Ipv4Addr> {
    use windows_sys::Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR},
        NetworkManagement::{
            IpHelper::{
                GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IF_TYPE_ETHERNET_CSMACD,
                IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH,
            },
            Ndis::IfOperStatusUp,
        },
        Networking::WinSock::{AF_INET, SOCKADDR_IN},
    };
    let mut size = 15 * 1024u32;
    for _ in 0..3 {
        ensure!(
            size > 0 && size <= 8 * 1024 * 1024,
            "invalid adapter response"
        );
        let count = (size as usize).div_ceil(std::mem::size_of::<IP_ADAPTER_ADDRESSES_LH>());
        let mut buffer = vec![IP_ADAPTER_ADDRESSES_LH::default(); count];
        let mut adapter = buffer.as_mut_ptr();
        let rc = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET),
                GAA_FLAG_INCLUDE_GATEWAYS,
                std::ptr::null(),
                adapter,
                &mut size,
            )
        };
        if rc == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        ensure!(rc == NO_ERROR, "private network unavailable");
        let mut candidates = Vec::new();
        while let Some(current) = unsafe { adapter.as_ref() } {
            adapter = current.Next;
            if current.OperStatus != IfOperStatusUp
                || !matches!(current.IfType, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
                || current.FirstGatewayAddress.is_null()
            {
                continue;
            }
            let mut item = current.FirstUnicastAddress;
            while let Some(address) = unsafe { item.as_ref() } {
                item = address.Next;
                let socket = address.Address;
                if socket.iSockaddrLength < std::mem::size_of::<SOCKADDR_IN>() as i32 {
                    continue;
                }
                let Some(raw) = (unsafe { socket.lpSockaddr.cast::<SOCKADDR_IN>().as_ref() })
                else {
                    continue;
                };
                if raw.sin_family != AF_INET {
                    continue;
                }
                let ip = Ipv4Addr::from(unsafe { raw.sin_addr.S_un.S_addr }.to_ne_bytes());
                if ip.is_private() {
                    candidates.push((current.Ipv4Metric, ip));
                }
            }
        }
        return candidates
            .into_iter()
            .min()
            .map(|(_, ip)| ip)
            .context("private network unavailable");
    }
    anyhow::bail!("private network unavailable")
}
fn free_port(ip: Ipv4Addr) -> Result<SocketAddr> {
    for _ in 0..8 {
        let bound = TcpListener::bind((ip, 0))?;
        let local = bound.local_addr()?;
        if UdpSocket::bind(local).is_ok() {
            return Ok(local);
        }
    }
    anyhow::bail!("ports unavailable")
}
