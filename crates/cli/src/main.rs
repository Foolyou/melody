use anyhow::{Context, Result, ensure};
use clap::{CommandFactory, Parser, Subcommand};
use melody_transport::{
    Channel, Endpoint, Frame, Identity, Listener, Mailbox, Mode, Op, write_private,
};
use serde_json::{Value, json};
use std::{
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[cfg(all(windows, feature = "workstation"))]
mod desktop;
#[cfg(all(target_os = "linux", feature = "workstation"))]
mod linux;
mod output;

#[derive(Parser)]
#[command(
    name = "melody",
    version,
    about = "Melody · Personal work across devices"
)]
struct Args {
    #[arg(long, global = true, default_value = "default")]
    instance: String,
    #[arg(long, global = true)]
    home: Option<PathBuf>,
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    non_interactive: bool,
    #[arg(long,global=true,value_parser=["zh","en"])]
    lang: Option<String>,
    #[command(subcommand)]
    command: Option<Commands>,
}
#[derive(Subcommand)]
enum Commands {
    #[cfg(all(target_os = "linux", feature = "workstation"))]
    Manager {
        #[command(subcommand)]
        action: linux::Manager,
    },
    Server {
        #[command(subcommand)]
        action: Server,
    },
    Completions {
        shell: clap_complete::Shell,
    },
    #[cfg(all(windows, feature = "workstation"))]
    #[command(flatten)]
    Work(desktop::Work),
}
#[derive(Subcommand)]
enum Server {
    Init,
    Run {
        #[arg(long, default_value = "127.0.0.1:443")]
        bind: SocketAddr,
    },
    Export {
        #[arg(long)]
        address: String,
        #[arg(long)]
        out: PathBuf,
    },
    Probe {
        #[arg(long)]
        endpoint: PathBuf,
        #[arg(long,default_value_t=5,value_parser=clap::value_parser!(u32).range(1..1001))]
        samples: u32,
        #[arg(long,value_parser=["auto","quic","wss"],default_value="auto")]
        mode: String,
    },
    #[cfg(all(windows, feature = "workstation"))]
    #[command(flatten)]
    Control(desktop::Control),
}
pub(crate) struct Config {
    pub base: PathBuf,
    pub instance: String,
    pub json: bool,
    #[cfg(all(windows, feature = "workstation"))]
    pub interactive: bool,
    pub zh: bool,
}
impl Config {
    pub fn dir(&self, role: &str) -> PathBuf {
        self.base.join(role).join(&self.instance)
    }
    pub fn print(&self, english: &str, chinese: &str, data: Value) {
        if self.json {
            println!("{data}")
        } else {
            println!("{}", if self.zh { chinese } else { english });
            if data != Value::Null {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&data).expect("serializable status")
                );
            }
        }
    }
}
fn endpoint(path: &Path) -> Result<Endpoint> {
    let target: Endpoint =
        serde_json::from_slice(&std::fs::read(path).context("endpoint unavailable")?)
            .context("invalid endpoint")?;
    target.validate()?;
    Ok(target)
}
fn probe_error(error: anyhow::Error) -> anyhow::Error {
    let rejected = error.chain().any(|cause| {
        cause
            .downcast_ref::<io::Error>()
            .is_some_and(|io| io.kind() == io::ErrorKind::InvalidData)
            || cause.to_string().starts_with("QUIC handshake rejected:")
    });
    error.context(if rejected {
        "trust check failed"
    } else {
        "endpoint unavailable"
    })
}
async fn server(config: &Config, action: Server) -> Result<()> {
    let dir = config.dir("server");
    match action {
        Server::Init => {
            Identity::init(&dir)?;
            config.print(
                "Server initialized",
                "服务端已初始化",
                json!({"state":"initialized"}),
            );
        }
        Server::Export { address, out } => {
            let target = Identity::load(&dir)?.endpoint(address);
            target.validate()?;
            write_private(&out, &serde_json::to_vec(&target)?)?;
            config.print(
                "Keep the connection file private",
                "连接文件已生成，请妥善保管",
                json!({"state":"exported"}),
            );
        }
        Server::Run { bind } => {
            let id = Identity::load(&dir)?;
            let db = Mailbox::open(dir.join("delivery.sqlite"))?;
            let listener = Listener::bind(bind, &id, db.service()).await?;
            config.print(
                "Server ready",
                "服务端已就绪",
                json!({"state":"ready","port":listener.address.port(),"transports":["quic","wss"]}),
            );
            #[cfg(all(windows, feature = "workstation"))]
            desktop::serve_control(config, "server", &listener).await?;
            #[cfg(not(all(windows, feature = "workstation")))]
            while listener.healthy() {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        }
        Server::Probe {
            endpoint: path,
            samples,
            mode,
        } => {
            let target = endpoint(&path)?;
            let mut conn = Channel::connect(
                &target,
                match mode.as_str() {
                    "quic" => Mode::Quic,
                    "wss" => Mode::Wss,
                    _ => Mode::Auto,
                },
            )
            .await
            .map_err(probe_error)?;
            let mut times = Vec::new();
            for i in 0..samples + 3 {
                let t = std::time::Instant::now();
                conn.send(Frame::new(Op::Ping, "")).await?;
                if i >= 3 {
                    times.push(t.elapsed().as_micros());
                }
            }
            times.sort_unstable();
            config.print("Connected","连接正常",json!({"state":"connected","path":conn.path(),"n":samples,"p50_us":times[(samples*50).div_ceil(100) as usize-1],"p95_us":times[(samples*95).div_ceil(100) as usize-1]}));
        }
        #[cfg(all(windows, feature = "workstation"))]
        Server::Control(cmd) => desktop::control(config, "server", cmd).await?,
    }
    Ok(())
}

async fn launch(args: Args, zh: bool) -> Result<()> {
    #[cfg(all(windows, feature = "workstation"))]
    use io::IsTerminal;
    ensure!(
        !args.instance.is_empty()
            && args.instance.len() <= 32
            && args
                .instance
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'),
        "invalid instance"
    );
    let base = args
        .home
        .or_else(|| std::env::var_os("MELODY_HOME").map(PathBuf::from))
        .or_else(|| dirs::data_local_dir().map(|p| p.join("Melody")))
        .context("no data directory")?;
    let config = Config {
        base: std::path::absolute(base)?,
        instance: args.instance,
        json: args.json,
        #[cfg(all(windows, feature = "workstation"))]
        interactive: !args.non_interactive && io::stdin().is_terminal() && !args.json,
        zh,
    };
    match args.command {
        #[cfg(all(target_os = "linux", feature = "workstation"))]
        Some(Commands::Manager { action }) => linux::work(&config, action).await?,
        Some(Commands::Server { action }) => server(&config, action).await?,
        Some(Commands::Completions { shell }) => {
            clap_complete::generate(shell, &mut Args::command(), "melody", &mut io::stdout())
        }
        #[cfg(all(windows, feature = "workstation"))]
        Some(Commands::Work(cmd)) => desktop::work(&config, cmd).await?,
        #[cfg(all(windows, feature = "workstation"))]
        None => desktop::start(&config).await?,
        #[cfg(not(all(windows, feature = "workstation")))]
        None => Args::command().print_help()?,
    }
    Ok(())
}
#[tokio::main(worker_threads = 4)]
async fn main() -> ExitCode {
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(e) if !e.use_stderr() => {
            let _ = e.print();
            return ExitCode::SUCCESS;
        }
        Err(_) => return output::parse_error(),
    };
    let json = args.json;
    let zh = output::chinese(args.lang.as_deref());
    match Box::pin(launch(args, zh)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => output::failure(&err.to_string(), json, zh),
    }
}
