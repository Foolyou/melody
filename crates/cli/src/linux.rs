use super::*;
use melody_engine::linux::Manager as Host;
use std::io::{IsTerminal, Read};
use zeroize::Zeroizing;

#[derive(Subcommand)]
pub enum Manager {
    #[command(about = "Initialize from a trusted owner and pinned endpoint on standard input")]
    Init {
        #[arg(long, required=true, action=clap::ArgAction::SetTrue)]
        allow_folders: bool,
        #[arg(long)]
        out: PathBuf,
    },
    Export {
        #[arg(long)]
        out: PathBuf,
    },
    Run,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Bootstrap {
    label: Option<String>,
    owner: String,
    server: Endpoint,
}
pub async fn work(c: &Config, action: Manager) -> Result<()> {
    let (link, out) = match action {
        Manager::Init { allow_folders, out } => {
            ensure!(
                allow_folders && !io::stdin().is_terminal() && !out.try_exists()?,
                "private setup input required"
            );
            let mut bytes = Zeroizing::new(Vec::new());
            io::stdin().lock().take(65537).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 65536, "invalid setup input");
            let setup: Bootstrap = serde_json::from_slice(&bytes).context("invalid setup input")?;
            (
                Host::initialize(
                    &c.base,
                    &c.instance,
                    setup.label.as_deref().unwrap_or(&c.instance),
                    &setup.owner,
                    setup.server,
                )?,
                out,
            )
        }
        Manager::Export { out } => (Host::open(&c.base, &c.instance)?.link(), out),
        Manager::Run => return Host::open(&c.base, &c.instance)?.run().await,
    };
    write_private(&out, &Zeroizing::new(serde_json::to_vec(&link)?))?;
    c.print(
        "Manager link exported",
        "已导出执行端连接信息",
        json!({"state":"exported"}),
    );
    Ok(())
}
