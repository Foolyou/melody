use super::*;
use crate::link::Link;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::ClientOptions,
    time::timeout,
};
use zeroize::Zeroizing;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    server: Endpoint,
    managers: Vec<Registration>,
}
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Registration {
    Local { label: String, allow_folders: bool },
    Remote { link: Box<Link> },
}
impl Enrollment {
    fn validate(&self) -> Result<()> {
        self.server.validate()?;
        ensure!(!self.managers.is_empty(), "empty registration");
        let mut spaces = std::collections::BTreeSet::new();
        for manager in &self.managers {
            match manager {
                Registration::Local {
                    label,
                    allow_folders,
                } => {
                    crate::domain::valid_text(label, 100)?;
                    ensure!(
                        *allow_folders && spaces.insert(""),
                        "invalid local registration"
                    );
                }
                Registration::Remote { link } => {
                    ensure!(
                        spaces.insert(&link.space)
                            && link.server.is_none()
                            && link.lan.is_none()
                            && link.ipc.is_none()
                            && crate::transport::un64(&link.space)?.len() == 16
                            && crate::transport::un64(&link.mailbox)?.len() == 32,
                        "invalid manager link"
                    );
                }
            }
        }
        Ok(())
    }
}

fn pipe_name(id: &str) -> Result<String> {
    ensure!(
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid setup pipe"
    );
    Ok(format!(r"\\.\pipe\Melody-setup-{id}"))
}
impl Instance {
    pub fn prepared() -> Option<String> {
        use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
        let mut args = std::env::args_os().skip(1);
        if args.next()? != "--connect-managers" {
            return None;
        }
        let id = args.next()?.into_string().ok()?;
        let name: Vec<_> = pipe_name(&id).ok()?.encode_utf16().chain([0]).collect();
        (args.next().is_none() && unsafe { WaitNamedPipeW(name.as_ptr(), 1) } != 0).then_some(id)
    }
    pub async fn enroll(&self, sdk: &mut Sdk, id: &str) -> Result<()> {
        let mut pipe = ClientOptions::new().open(pipe_name(id)?)?;
        crate::pipe::verify_owner(&pipe)?;
        let mut bytes = Zeroizing::new(Vec::new());
        let owner = sdk.id();
        timeout(Duration::from_secs(45), async {
            pipe.write_all(owner.as_bytes()).await?;
            let size = pipe.read_u32().await? as usize;
            ensure!((1..=1048576).contains(&size), "invalid enrollment");
            bytes.resize(size, 0);
            pipe.read_exact(&mut bytes).await?;
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        let offer: Enrollment = serde_json::from_slice(&bytes).context("invalid enrollment")?;
        offer.validate()?;
        let mut selected = sdk.current().ok().map(|c| c.view.id.clone());
        let mut results = Vec::new();
        for entry in offer.managers {
            let result = match self.register(sdk, entry, &offer.server).await {
                Ok(()) => {
                    selected.get_or_insert_with(|| sdk.book.selected.clone());
                    verify(sdk).await
                }
                Err(_) => serde_json::json!({"added":false}),
            };
            results.push(result);
        }
        let report = serde_json::to_vec(&results)?;
        let _ = timeout(Duration::from_secs(3), pipe.write_all(&report)).await;
        if let Some(space) = selected
            && space != sdk.book.selected
        {
            sdk.select(&space)?;
        }
        ensure!(
            results.iter().all(|result| result["added"] == true),
            "manager enrollment incomplete"
        );
        Ok(())
    }
    async fn register(&self, sdk: &mut Sdk, entry: Registration, server: &Endpoint) -> Result<()> {
        match entry {
            Registration::Local { label, .. } => {
                self.configure_folders(sdk, server.clone(), label)?;
                self.start("manager").await?;
            }
            Registration::Remote { link } => {
                let mut attempts = 0;
                loop {
                    match sdk.connect_manager_at(*link.clone(), server.clone()).await {
                        Ok(()) => break,
                        Err(error) if attempts >= 4 || crate::link::trust_error(&error) => {
                            return Err(error);
                        }
                        Err(_) => {
                            attempts += 1;
                            sleep(Duration::from_millis(700)).await;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
async fn verify(sdk: &mut Sdk) -> serde_json::Value {
    for _ in 0..4 {
        match sdk.probe_manager().await {
            Ok((path, node)) => {
                let caps = node.usable();
                return serde_json::json!({"added":true,"verified":true,"path":path,"codex":caps.contains("codex"),"folders":caps.contains("project:open")});
            }
            Err(e) if crate::link::trust_error(&e) => break,
            Err(_) => sleep(Duration::from_millis(650)).await,
        }
    }
    serde_json::json!({"added":true,"verified":false})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::id,
        security::Device,
        transport::{b64, random},
    };

    fn remote() -> Registration {
        Registration::Remote {
            link: Box::new(Link {
                space: id(),
                peer: Device::from_seed(&random()).public().clone(),
                mailbox: b64(random::<32>()),
                server: None,
                ipc: None,
                lan: None,
            }),
        }
    }
    fn local(label: &str) -> Registration {
        Registration::Local {
            label: label.into(),
            allow_folders: true,
        }
    }
    #[test]
    fn registration_does_not_require_a_local_manager_or_a_specific_inventory() -> Result<()> {
        let server = Identity::create()?.endpoint("example.invalid:443".into());
        for managers in [
            vec![remote()],
            vec![local("Solo")],
            vec![remote(), local("Alto"), remote(), remote()],
        ] {
            Enrollment {
                server: server.clone(),
                managers,
            }
            .validate()?;
        }
        let Registration::Remote { link } = remote() else {
            unreachable!()
        };
        let mut substituted = link.clone();
        substituted.server = Some(server.clone());
        for managers in [
            vec![],
            vec![local("Alpha"), local("Beta")],
            vec![
                Registration::Remote { link: link.clone() },
                Registration::Remote { link },
            ],
            vec![Registration::Remote { link: substituted }],
            vec![Registration::Local {
                label: "Alpha".into(),
                allow_folders: false,
            }],
        ] {
            assert!(
                Enrollment {
                    server: server.clone(),
                    managers
                }
                .validate()
                .is_err()
            );
        }
        assert!(pipe_name("../example").is_err());
        Ok(())
    }
}
