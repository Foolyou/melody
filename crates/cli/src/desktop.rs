mod recovery;
use super::*;
use clap::ValueEnum;
use melody_engine::{
    domain::{Action, Check, Role, State},
    sdk::Sdk,
    transport::now,
    workstation::Instance,
};
use std::io::{BufRead, IsTerminal, Write};
use zeroize::Zeroizing;
#[derive(Subcommand)]
pub enum Control {
    #[command(hide = true)]
    Supervise,
    Logs,
    Start,
    Stop,
    Status,
    Restart,
    Autostart {
        #[arg(value_enum)]
        switch: Switch,
    },
}
#[derive(Clone, ValueEnum)]
pub enum Switch {
    On,
    Off,
}
#[derive(Subcommand)]
pub enum Work {
    #[command(hide = true)]
    UnregisterInstallation,
    #[command(about = "Short-lived read-only local session status")]
    Monitor {
        #[command(subcommand)]
        action: Monitor,
    },
    Init {
        #[arg(long)]
        project: Vec<PathBuf>,
        #[arg(long)]
        demo: bool,
        #[arg(long)]
        lan: bool,
        #[arg(long)]
        endpoint: Option<PathBuf>,
        #[arg(long, requires="endpoint", conflicts_with_all=["demo","lan","project"])]
        allow_folders: bool,
    },
    #[command(about = "Import Manager links from standard input or a trusted local setup pipe")]
    ConnectManager {
        #[arg(long)]
        pipe: Option<String>,
    },
    #[command(about = "Verify a fresh signed response from this Manager via its Server")]
    ProbeManager,
    #[command(about = "Open a new project by absolute directory on the selected Manager")]
    OpenProject,
    Status,
    Manager {
        #[command(subcommand)]
        action: Manager,
    },
    Invite,
    Pair,
    Spaces,
    UseSpace,
    Devices,
    Confirm {
        #[arg(long)]
        deny: bool,
        #[arg(long, conflicts_with = "deny")]
        read_only: bool,
        #[arg(long,conflicts_with_all=["deny","read_only","project","node","capability"])]
        owner: bool,
        #[arg(long, conflicts_with = "deny")]
        project: Vec<String>,
        #[arg(long, conflicts_with = "deny")]
        node: Vec<String>,
        #[arg(long, conflicts_with = "deny")]
        capability: Vec<String>,
        #[arg(long,conflicts_with="deny",value_parser=clap::value_parser!(u64).range(1..=129600))]
        minutes: Option<u64>,
    },
    Revoke,
    Sessions,
    Receipts,
    Attach {
        #[arg(long)]
        project: String,
    },
    Create {
        #[arg(long)]
        project: String,
        #[arg(long)]
        node: String,
    },
    Send {
        session: String,
    },
    History {
        session: String,
    },
    Tasks,
    Nodes,
    #[command(about = "Set a node preference and space capabilities, with owner confirmation")]
    Resources {
        node: String,
        #[arg(long, value_enum)]
        preferred: Option<Switch>,
        #[arg(long)]
        enable: Vec<String>,
        #[arg(long)]
        disable: Vec<String>,
        #[arg(long, conflicts_with = "forget")]
        declare: bool,
        #[arg(long)]
        forget: bool,
    },
    Verify {
        session: String,
        #[arg(long)]
        commit: String,
        #[arg(long="check", value_parser=check_name)]
        checks: Vec<Check>,
        #[arg(long)]
        node: Option<String>,
    },
    Retry {
        job: String,
        #[arg(long)]
        commit: String,
    },
    Decide {
        session: String,
        #[arg(long)]
        deny: bool,
    },
    StopTurn {
        session: String,
    },
    Backup {
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        reuse_seed: bool,
    },
    Recover {
        #[arg(long)]
        card: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        identity_only: bool,
        #[arg(long)]
        reuse_new_seed: bool,
    },
    ChangePassword,
    Diagnose,
}
#[derive(Subcommand)]
pub enum Monitor {
    Grant {
        session: String,
        #[arg(long,default_value_t=900,value_parser=clap::value_parser!(u64).range(1..=900))]
        seconds: u64,
    },
    Status,
    Revoke,
}
#[derive(Subcommand)]
pub enum Manager {
    Run,
    Enroll {
        name: String,
        #[arg(long)]
        project: String,
        #[arg(long)]
        checkout: PathBuf,
        #[arg(long="check", required=true, value_parser=check_name)]
        checks: Vec<Check>,
    },
    Disable {
        node: String,
    },
    #[command(flatten)]
    Control(Control),
}
fn check_name(name: &str) -> Result<Check, String> {
    Check::parse(&format!("verify:{name}"))
        .map_err(|_| "choose readme, manifest or lockfile".into())
}
fn instance(config: &Config) -> Result<Instance> {
    Instance::new(config.base.clone(), &config.instance)
}
pub async fn serve_control(config: &Config, role: &str, listener: &Listener) -> Result<()> {
    let local = instance(config)?;
    tokio::select! {
        result=local.watch(role)=>result,
        _=async{while listener.healthy(){tokio::time::sleep(std::time::Duration::from_secs(1)).await;}}=>anyhow::bail!("listener stopped"),
    }
}
pub async fn control(c: &Config, role: &str, op: Control) -> Result<()> {
    let local = instance(c)?;
    match op {
        Control::Supervise => return local.supervise(role).await,
        Control::Logs => {
            c.print(
                "Service events",
                "服务事件",
                json!({"role":role,"events":local.logs(role)?}),
            );
            return Ok(());
        }
        Control::Start => local.start(role).await?,
        Control::Stop => local.stop(role).await?,
        Control::Restart => {
            local.stop(role).await?;
            local.start(role).await?;
        }
        Control::Status => {}
        Control::Autostart { switch } => local.autostart(role, matches!(switch, Switch::On))?,
    }
    c.print(
        "Service",
        "服务",
        json!({"role":role,"running":local.ping(role).await,"managed":local.managed(role).await,"autostart":local.startup_enabled(role)?}),
    );
    Ok(())
}
async fn status(c: &Config) -> Result<()> {
    let i = instance(c)?;
    c.print("Local services","本机服务",json!({"server":i.ping("server").await,"manager":i.ping("manager").await,"client":"locked"}));
    Ok(())
}
fn read(c: &Config, english: &str, chinese: &str, hide: bool) -> Result<Zeroizing<String>> {
    if c.interactive {
        eprint!("{} ", if c.zh { chinese } else { english });
        io::stderr().flush()?;
        if hide {
            return Ok(Zeroizing::new(rpassword::read_password()?));
        }
    } else {
        ensure!(!io::stdin().is_terminal(), "interactive input required");
    }
    let mut line = Zeroizing::new(String::new());
    ensure!(
        io::stdin().lock().read_line(&mut line)? > 0,
        "interactive input required"
    );
    while line.ends_with(['\r', '\n']) {
        line.pop();
    }
    Ok(line)
}
fn password(c: &Config) -> Result<Zeroizing<String>> {
    read(c, "Master password", "主密码", true)
}
fn client(c: &Config, dir: &Path) -> Result<Sdk> {
    let pass = password(c)?;
    if c.interactive {
        ensure!(
            *pass == *read(c, "Confirm password", "确认主密码", true)?,
            "password mismatch"
        );
    }
    if melody_engine::store::Store::exists(dir) {
        Sdk::open(dir, &pass)
    } else {
        Sdk::create(dir, &pass)
    }
}
fn confirm(c: &Config) -> Result<()> {
    ensure!(c.interactive, "interactive input required");
    ensure!(
        read(c, "Type YES to confirm", "输入 YES 确认", false)?.as_str() == "YES",
        "operation not allowed"
    );
    Ok(())
}
pub async fn start(c: &Config) -> Result<()> {
    if !c.interactive || melody_engine::store::Store::exists(&instance(c)?.dir("client")) {
        return status(c).await;
    }
    let choice = read(
        c,
        "1 Create workstation · 2 Connect · 3 Local demo",
        "1 创建工作站 · 2 连接已有工作站 · 3 本机演示",
        false,
    )?;
    match choice.as_str() {
        "1" => {
            let dir = read(c, "Project folder", "项目目录", false)?;
            work(
                c,
                Work::Init {
                    project: vec![PathBuf::from(dir.as_str())],
                    demo: false,
                    lan: false,
                    endpoint: None,
                    allow_folders: false,
                },
            )
            .await
        }
        "2" => work(c, Work::Pair).await,
        "3" => {
            work(
                c,
                Work::Init {
                    project: vec![],
                    demo: true,
                    lan: false,
                    endpoint: None,
                    allow_folders: false,
                },
            )
            .await
        }
        _ => status(c).await,
    }
}
fn show_code(code: &str) -> Result<()> {
    use qrcode::{QrCode, render::unicode};
    ensure!(io::stdout().is_terminal(), "interactive input required");
    let symbol = QrCode::new(code.as_bytes())?
        .render::<unicode::Dense1x2>()
        .quiet_zone(true)
        .build();
    println!("{symbol}\n{code}");
    Ok(())
}
pub async fn work(c: &Config, cmd: Work) -> Result<()> {
    let i = instance(c)?;
    let dir = i.dir("client");
    match cmd {
        Work::Monitor {
            action: Monitor::Status,
        } => {
            let (state, until) = melody_engine::monitor::status(&dir).await?;
            c.print(
                "Session status",
                "会话状态",
                json!({"state":state,"expires":until}),
            );
            return Ok(());
        }
        Work::Monitor { .. } => ensure!(c.interactive, "interactive input required"),
        Work::UnregisterInstallation => return Instance::unregister_installation(),
        Work::Status | Work::Diagnose => return status(c).await,
        Work::Manager {
            action: Manager::Control(op),
        } => return control(c, "manager", op).await,
        Work::Manager {
            action: Manager::Run,
        } => return i.run().await,
        Work::ConnectManager { pipe: Some(pipe) } => {
            let mut sdk = client(c, &dir)?;
            i.enroll(&mut sdk, &pipe).await?;
            return status(c).await;
        }
        Work::Init {
            project,
            demo,
            lan,
            endpoint: path,
            allow_folders,
        } => {
            ensure!(
                (demo || allow_folders) == project.is_empty(),
                "invalid projects"
            );
            let projects = if demo {
                vec![
                    ("Project Alpha".into(), "sample/alpha".into()),
                    ("Project Beta".into(), "sample/beta".into()),
                ]
            } else {
                ensure!(project.iter().all(|p| p.is_dir()), "missing project");
                project
                    .iter()
                    .enumerate()
                    .map(|(k, p)| (format!("Project {}", k + 1), p.clone()))
                    .collect()
            };
            let external = path.as_deref().map(endpoint).transpose()?;
            let mut sdk = client(c, &dir)?;
            if let Some(server) = external {
                ensure!(!lan, "configure one path at a time");
                if allow_folders {
                    i.configure_folders(&mut sdk, server, i.name.clone())?;
                } else {
                    i.configure(
                        &mut sdk,
                        projects,
                        "Workspace".into(),
                        Some(server),
                        None,
                        demo,
                    )?;
                }
                i.start("manager").await?;
            } else {
                i.create_local(&mut sdk, projects, "Workspace".into(), demo, lan)
                    .await?;
            }
            return status(c).await;
        }
        Work::Recover {
            card,
            out,
            identity_only,
            reuse_new_seed,
        } => {
            return Box::pin(recovery::restore(
                c,
                &dir,
                card,
                out,
                identity_only,
                reuse_new_seed,
            ))
            .await;
        }
        Work::Pair => {
            ensure!(c.interactive, "interactive input required");
            let pass = password(c)?;
            let mut sdk = if melody_engine::store::Store::exists(&dir) {
                Sdk::open(&dir, &pass)?
            } else {
                Sdk::create(&dir, &pass)?
            };
            let code = read(c, "Invitation", "邀请码", true)?;
            let mut joined = sdk.begin_join(&code, "Melody CLI").await?;
            eprintln!("{}", sdk.device.public().short());
            while !joined {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                joined = sdk.poll_join().await?;
            }
            c.print("Connected", "已连接", json!({"state":"joined"}));
            return Ok(());
        }
        _ => {}
    }
    let old = password(c)?;
    let mut sdk = Sdk::open(&dir, &old)?;
    if matches!(cmd, Work::ProbeManager) {
        let (path, node) = sdk.probe_manager().await?;
        let caps = node.usable();
        c.print("Manager verified","已验证执行端",json!({"state":"connected","path":path,"codex":caps.contains("codex"),"folders":caps.contains("project:open")}));
        return Ok(());
    }
    if matches!(cmd, Work::ConnectManager { pipe: None }) {
        ensure!(!io::stdin().is_terminal(), "private setup input required");
        let line = read(c, "Manager link", "执行端连接信息", true)?;
        ensure!(line.len() <= 65536, "invalid manager link");
        let link = serde_json::from_str(&line).context("invalid manager link")?;
        sdk.connect_manager(link).await?;
        c.print(
            "Manager verified",
            "已验证执行端",
            json!({"state":"connected"}),
        );
        return Ok(());
    }
    if matches!(cmd, Work::ChangePassword) {
        let next = read(c, "New password", "新主密码", true)?;
        ensure!(
            *next == *read(c, "Confirm password", "确认密码", true)?,
            "password mismatch"
        );
        return sdk.change_password(&old, &next);
    }
    if matches!(cmd, Work::Spaces) {
        let spaces:Vec<_>=sdk.book.spaces.values().map(|cache|json!({"space":cache.view.id,"name":cache.view.name,"selected":sdk.book.selected==cache.view.id,"last_verified":cache.last_verified})).collect();
        c.print("Workspaces", "工作区", json!({"spaces":spaces}));
        return Ok(());
    }
    if matches!(cmd, Work::UseSpace) {
        let id = read(c, "Space ID", "工作区标识", false)?;
        sdk.select(&id)?;
        c.print(
            "Workspace selected",
            "工作区已切换",
            json!({"state":"selected"}),
        );
        return Ok(());
    }
    sdk.sync(true).await?;
    if matches!(cmd, Work::Receipts) {
        let confirmed = sdk.check_receipts().await?;
        let outstanding = sdk
            .current()?
            .outbox
            .iter()
            .map(|item| json!({"id":item.cmd.id,"status":item.status,"expires":item.cmd.expires}))
            .collect::<Vec<_>>();
        c.print(
            "Delivery receipts",
            "投递回执",
            json!({"confirmed":confirmed,"outstanding":outstanding}),
        );
        return Ok(());
    }
    let current = sdk.current()?;
    let v = &current.view;
    let action = match cmd {
        Work::Monitor {
            action: Monitor::Grant { session, seconds },
        } => {
            let s = v.sessions.get(&session).context("unknown session")?;
            eprintln!(
                "{}",
                json!({"space":v.name,"session":s.title,"scope":"read_state","seconds":seconds})
            );
            eprintln!(
                "{}",
                if c.zh {
                    "此 Windows 用户的脚本可读取该会话状态，取代本 Space 旧的脚本授权。"
                } else {
                    "Scripts under this Windows user can read this session's state. This replaces the previous monitor in this space."
                }
            );
            confirm(c)?;
            let until = sdk.grant_monitor(&dir, &session, seconds).await?;
            c.print(
                "Monitor enabled",
                "脚本授权已生效",
                json!({"expires":until}),
            );
            return Ok(());
        }
        Work::Monitor {
            action: Monitor::Revoke,
        } => {
            eprintln!("{}", json!({"space":v.name,"operation":"revoke_monitor"}));
            confirm(c)?;
            sdk.revoke_monitor(&dir).await?;
            c.print("Monitor revoked", "脚本授权已撤销", Value::Null);
            return Ok(());
        }
        Work::Invite => {
            ensure!(c.interactive, "interactive input required");
            let ticket = sdk.invite().await?;
            return show_code(&ticket.code);
        }
        Work::Devices => {
            c.print(
                "Devices",
                "设备",
                json!({"current":sdk.id(),"paired":v.devices,"requests":current.pending}),
            );
            return Ok(());
        }
        Work::Confirm {
            deny,
            read_only,
            owner,
            project,
            node,
            capability,
            minutes,
        } => {
            ensure!(
                c.interactive && current.pending.len() == 1,
                "exactly one pending request required"
            );
            let candidate = current.pending[0].clone();
            let grant = if deny {
                None
            } else {
                let until = v
                    .grant(&sdk.id(), now())?
                    .until
                    .min(now() + minutes.unwrap_or(90 * 1440) * 60);
                let mut g = candidate.grant(
                    v,
                    if owner {
                        Role::Owner
                    } else if read_only {
                        Role::Viewer
                    } else {
                        Role::Operator
                    },
                    until,
                );
                if !project.is_empty() {
                    g.projects = project.into_iter().collect();
                }
                if !node.is_empty() {
                    g.nodes = node.into_iter().collect();
                }
                if !owner {
                    let available = v.grantable(&g.nodes);
                    g.capabilities = Some(if capability.is_empty() {
                        available.clone()
                    } else {
                        capability.into_iter().collect()
                    });
                    ensure!(
                        g.nodes.iter().all(|k| v.nodes.contains_key(k))
                            && g.projects.iter().all(|k| v.projects.contains_key(k))
                            && g.capabilities
                                .as_ref()
                                .is_some_and(|caps| caps.is_subset(&available)),
                        "unknown scope"
                    );
                }
                Some(g)
            };
            eprintln!("{} · {}", json!(candidate.name), &candidate.id[..12]);
            if let Some(g) = &grant {
                let project_names = g
                    .projects
                    .iter()
                    .map(|k| &v.projects[k].name)
                    .collect::<Vec<_>>();
                let node_names = g.nodes.iter().map(|k| &v.nodes[k].name).collect::<Vec<_>>();
                eprintln!(
                    "{}",
                    json!({"projects":project_names,"nodes":node_names,"capabilities":g.capabilities,"role":g.role,"expires":g.until})
                );
            } else {
                eprintln!("{}", if c.zh { "拒绝请求" } else { "Deny request" });
            }
            if owner {
                eprintln!(
                    "{}",
                    if c.zh {
                        "管理员权限包含未来项目、设备管理和恢复权限。请在两端核对指纹。"
                    } else {
                        "Owner access includes future projects, device management and recovery. Compare fingerprints on both devices."
                    }
                );
                ensure!(
                    read(
                        c,
                        "Type OWNER to grant administrator access",
                        "输入 OWNER 授予管理员权限",
                        false
                    )?
                    .as_str()
                        == "OWNER",
                    "operation not allowed"
                );
            }
            confirm(c)?;
            return sdk.respond(&candidate, grant).await;
        }
        Work::Revoke => {
            let key = read(c, "Device ID", "设备标识", false)?;
            confirm(c)?;
            Action::Revoke {
                device: key.to_string(),
            }
        }
        Work::Attach { project } => {
            ensure!(c.interactive, "interactive input required");
            let list = sdk.discover(&project).await?;
            ensure!(!list.is_empty(), "no eligible session");
            for (i, t) in list.iter().enumerate() {
                eprintln!("{}  {}", i + 1, t.title);
            }
            let index = read(c, "Select a thread", "选择原会话", false)?.parse::<usize>()?;
            let card = list
                .get(index.checked_sub(1).context("invalid selection")?)
                .context("invalid selection")?;
            eprintln!(
                "{}",
                if c.zh {
                    "所选对话的文字将对本项目已授权设备可见。原客户端占用时只能查看。"
                } else {
                    "Authorized project devices can read this text. Active desktop threads may be read-only."
                }
            );
            confirm(c)?;
            let session = sdk.adopt(&project, card).await?;
            c.print(
                "Linked original session",
                "已关联原会话",
                json!({"session":session}),
            );
            return Ok(());
        }
        Work::Sessions => {
            let list:Vec<_>=v.ordered(false).into_iter().map(|s|json!({"id":s.id,"project":s.project,"node":s.node,"title":s.title,"state":s.state,"unread":s.unread()})).collect();
            c.print(
                "Sessions",
                "会话",
                json!({"sessions":list,"path":sdk.route()}),
            );
            return Ok(());
        }
        Work::OpenProject => Action::OpenProject {
            node: current.link.peer.id(),
            name: read(c, "Project name", "项目名称", false)?.to_string(),
            directory: read(c, "Absolute folder path", "工作目录绝对路径", false)?.to_string(),
        },
        Work::Create { project, node } => Action::Create {
            project,
            node,
            title: read(c, "Title", "会话名称", false)?.to_string(),
            bot: None,
        },
        Work::Manager {
            action:
                Manager::Enroll {
                    name,
                    project,
                    checkout,
                    checks,
                },
        } => {
            ensure!(c.interactive, "local confirmation required");
            let item = v.projects.get(&project).context("unknown project")?;
            let worker = Instance::new(i.root, &name)?;
            eprintln!(
                "{}",
                json!({"project":item.name,"manager":name,"read_only":checks,"duration_days":30})
            );
            confirm(c)?;
            let id = worker
                .enroll_verifier(
                    &mut sdk,
                    [(project, checkout)].into(),
                    checks.into_iter().collect(),
                )
                .await?;
            worker.start("manager").await?;
            c.print(
                "Verifier enrolled",
                "已授权只读检查",
                json!({"id":id,"instance":name}),
            );
            return Ok(());
        }
        Work::Manager {
            action: Manager::Disable { node },
        } => {
            let permit = v.verifiers.get(&node).context("unknown manager")?;
            eprintln!("{}", json!({"revoke":permit.name}));
            confirm(c)?;
            Action::DisableVerifier { node }
        }
        Work::Resources {
            node,
            preferred,
            enable,
            disable,
            declare,
            forget,
        } => {
            ensure!(
                v.grant(&sdk.id(), now())?.admin() && c.interactive,
                "owner confirmation required"
            );
            let n = v.nodes.get(&node).context("unknown node")?;
            let mut resources = n.resources.clone();
            ensure!(
                enable.iter().all(|k| !disable.contains(k)
                    && (n.capabilities.contains(k) || resources.disabled.contains(k))),
                "invalid capability"
            );
            for key in enable {
                resources.disabled.remove(&key);
            }
            ensure!(
                disable
                    .iter()
                    .all(|k| n.capabilities.contains(k) || k == "codex"),
                "unknown capability"
            );
            resources.disabled.extend(disable);
            if declare || forget {
                let label = read(
                    c,
                    "Resource label (no secrets)",
                    "资源标签（请勿填入凭据）",
                    false,
                )?;
                ensure!(
                    melody_engine::domain::Resources::valid_label(&label),
                    "invalid label"
                );
                if declare {
                    resources.declared.insert(label.to_string());
                } else {
                    resources.declared.remove(label.as_str());
                }
            }
            let preferred = preferred.map_or(n.preferred, |v| matches!(v, Switch::On));
            ensure!(
                resources != n.resources || preferred != n.preferred,
                "configuration unchanged"
            );
            eprintln!(
                "{}",
                json!({"space":v.name,"node":n.name,"preferred":preferred,"settings":resources,"discovered":n.capabilities})
            );
            confirm(c)?;
            Action::ConfigureNode {
                node,
                resources,
                preferred,
            }
        }
        Work::Nodes => {
            let projects: Vec<_> = v
                .projects
                .values()
                .map(|p| json!({"id":p.id,"name":p.name}))
                .collect();
            c.print(
                "Execution environments",
                "执行环境",
                json!({"nodes":v.nodes,"permits":v.verifiers,"projects":projects}),
            );
            return Ok(());
        }
        Work::Verify {
            session,
            commit,
            checks,
            node,
        } => {
            let parent = v.sessions.get(&session).context("unknown session")?;
            let checks = if checks.is_empty() {
                Check::ALL.to_vec()
            } else {
                checks
            };
            let mut seen = std::collections::BTreeSet::new();
            let steps = checks
                .into_iter()
                .filter(|c| seen.insert(*c))
                .map(|check| check.step(&parent.project, parent.bot.clone(), node.clone()))
                .collect();
            Action::Plan {
                parent: session,
                version: commit,
                steps,
            }
        }
        Work::Retry { job, commit } => Action::Retry {
            job,
            target: commit,
        },
        Work::Tasks => {
            let jobs: Vec<_> = v
                .jobs
                .values()
                .map(|j| json!({"id":j.id,"group":j.group,"parent":j.parent,"node":j.node,"session":j.session,"state":j.state,"reason":j.reason,"version":j.target,"artifact":j.artifact,"evidence":j.evidence}))
                .collect();
            c.print("Tasks", "任务", json!({"jobs":jobs}));
            return Ok(());
        }
        Work::History { session } => {
            let s = v.sessions.get(&session).context("unknown session")?;
            c.print(
                "Messages",
                "消息",
                json!({"messages":s.messages,"state":s.state,"approval":s.approval}),
            );
            return Ok(());
        }
        Work::Send { session } => {
            let s = v.sessions.get(&session).context("unknown session")?;
            Action::Send {
                session,
                text: read(c, "Message", "消息", false)?.to_string(),
                generation: s.generation,
                turn: s.turn.clone(),
            }
        }
        Work::Decide { session, deny } => {
            let s = v.sessions.get(&session).context("unknown session")?;
            let a = s.approval.as_ref().context("no approval")?;
            ensure!(
                s.state == State::Approval && a.expires > now() && c.interactive,
                "interactive input required"
            );
            eprintln!(
                "{}",
                json!({"space":v.name,"project":v.projects[&s.project].name,"node":v.nodes[&s.node].name,"request":a,"approve":!deny})
            );
            confirm(c)?;
            Action::Decide {
                session,
                approval: a.id.clone(),
                fingerprint: a.fingerprint(),
                allow: !deny,
            }
        }
        Work::StopTurn { session } => {
            let turn = v
                .sessions
                .get(&session)
                .and_then(|s| s.turn.clone())
                .context("no turn")?;
            Action::Stop { session, turn }
        }
        Work::Backup { out, reuse_seed } => {
            return Box::pin(recovery::enable(c, &mut sdk, out, reuse_seed)).await;
        }
        _ => anyhow::bail!("unsupported command"),
    };
    let receipt = sdk.execute(action).await?;
    c.print(
        "Accepted by Manager",
        "执行端已签收",
        serde_json::to_value(receipt)?,
    );
    Ok(())
}
