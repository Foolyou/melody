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
#[derive(Clone)]
pub struct EnrollmentItem {
    pub label: String,
    pub peer: String,
    pub space: String,
    pub local: bool,
    pub known: bool,
}

#[derive(Clone)]
pub struct EnrollmentPreview {
    pub id: String,
    pub server: String,
    pub fingerprint: String,
    pub items: Vec<EnrollmentItem>,
    pub expires: u64,
    pub manual: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EnrollmentOutcome {
    Skipped,
    Added,
    NotVerified,
    Failed,
}

pub struct PreparedEnrollment {
    owner: String,
    offer: Enrollment,
    pipe: Option<tokio::net::windows::named_pipe::NamedPipeClient>,
    pub preview: EnrollmentPreview,
}

impl PreparedEnrollment {
    fn review(
        instance: &Instance,
        sdk: &Sdk,
        offer: Enrollment,
        pipe: Option<tokio::net::windows::named_pipe::NamedPipeClient>,
    ) -> Result<Self> {
        offer.validate()?;
        let certificate = crate::transport::un64(&offer.server.certificate)?;
        ensure!(certificate.len() >= 32, "invalid server material");
        let items = offer
            .managers
            .iter()
            .map(|entry| match entry {
                Registration::Local { label, .. } => EnrollmentItem {
                    label: label.clone(),
                    peer: String::new(),
                    space: String::new(),
                    local: true,
                    known: instance.dir("manager").exists(),
                },
                Registration::Remote { link } => EnrollmentItem {
                    label: sdk
                        .book
                        .spaces
                        .get(&link.space)
                        .map(|c| c.view.name.clone())
                        .unwrap_or_default(),
                    peer: link.peer.id(),
                    space: link.space.clone(),
                    local: false,
                    known: sdk.book.spaces.contains_key(&link.space),
                },
            })
            .collect();
        let preview = EnrollmentPreview {
            id: crate::domain::id(),
            server: offer.server.address.clone(),
            fingerprint: crate::transport::digest(certificate),
            items,
            manual: pipe.is_none(),
            expires: crate::transport::now() + 300,
        };
        Ok(Self {
            owner: sdk.id(),
            offer,
            pipe,
            preview,
        })
    }
    fn validate_selection(&self, sdk: &Sdk, id: &str, selected: &[bool]) -> Result<()> {
        ensure!(
            self.owner == sdk.id()
                && self.preview.id == id
                && self.preview.expires > crate::transport::now(),
            "enrollment expired"
        );
        ensure!(
            selected.len() == self.preview.items.len()
                && selected.iter().any(|v| *v)
                && self
                    .preview
                    .items
                    .iter()
                    .zip(selected)
                    .all(|(row, selected)| !*selected || !row.known),
            "invalid enrollment selection"
        );
        Ok(())
    }
}

impl Instance {
    fn read_server(address: &str, endpoint: &str) -> Result<Endpoint> {
        ensure!(endpoint.len() <= 16384, "invalid server material");
        let server: Endpoint = serde_json::from_str(endpoint).context("invalid server material")?;
        server.validate()?;
        ensure!(server.address == address.trim(), "server address mismatch");
        ensure!(
            crate::transport::un64(&server.certificate)?.len() >= 32,
            "invalid server material"
        );
        Ok(server)
    }
    pub fn server_fingerprint(address: &str, endpoint: &str) -> Result<String> {
        let server = Self::read_server(address, endpoint)?;
        Ok(crate::transport::digest(crate::transport::un64(
            &server.certificate,
        )?))
    }
    pub fn manual_enrollment(
        &self,
        sdk: &Sdk,
        address: &str,
        endpoint: &str,
        manager: &str,
    ) -> Result<PreparedEnrollment> {
        ensure!(
            endpoint.len() <= 16384 && manager.len() <= 65536,
            "invalid enrollment"
        );
        let server = Self::read_server(address, endpoint)?;
        let link = serde_json::from_str(manager).context("invalid manager link")?;
        PreparedEnrollment::review(
            self,
            sdk,
            Enrollment {
                server,
                managers: vec![Registration::Remote { link }],
            },
            None,
        )
    }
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
    pub async fn review_enrollment(&self, sdk: &mut Sdk, id: &str) -> Result<PreparedEnrollment> {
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
        PreparedEnrollment::review(self, sdk, offer, Some(pipe))
    }
    pub async fn enroll(&self, sdk: &mut Sdk, id: &str) -> Result<()> {
        let plan = self.review_enrollment(sdk, id).await?;
        let key = plan.preview.id.clone();
        let selected = vec![true; plan.preview.items.len()];
        let results = self.apply_enrollment(sdk, plan, &key, &selected).await?;
        ensure!(
            results.iter().all(|result| matches!(
                result,
                EnrollmentOutcome::Added | EnrollmentOutcome::NotVerified
            )),
            "manager enrollment incomplete"
        );
        Ok(())
    }
    pub async fn apply_enrollment(
        &self,
        sdk: &mut Sdk,
        plan: PreparedEnrollment,
        id: &str,
        choices: &[bool],
    ) -> Result<Vec<EnrollmentOutcome>> {
        plan.validate_selection(sdk, id, choices)?;
        let PreparedEnrollment {
            mut pipe, offer, ..
        } = plan;
        let mut selected = sdk.current().ok().map(|c| c.view.id.clone());
        let mut results = Vec::new();
        let mut outcomes = Vec::new();
        for (entry, selected_item) in offer.managers.into_iter().zip(choices) {
            if !selected_item {
                results.push(serde_json::json!({"added":false,"skipped":true}));
                outcomes.push(EnrollmentOutcome::Skipped);
                continue;
            }
            let space = sdk.book.selected.clone();
            let result = match self.register(sdk, entry, &offer.server).await {
                Ok(()) => {
                    selected.get_or_insert_with(|| sdk.book.selected.clone());
                    verify(sdk).await
                }
                Err(_) if space != sdk.book.selected => {
                    selected.get_or_insert_with(|| sdk.book.selected.clone());
                    serde_json::json!({"added":true,"verified":false})
                }
                Err(_) => serde_json::json!({"added":false}),
            };
            outcomes.push(if result["added"] != true {
                EnrollmentOutcome::Failed
            } else if result["verified"] == true {
                EnrollmentOutcome::Added
            } else {
                EnrollmentOutcome::NotVerified
            });
            results.push(result);
        }
        if let Some(ref mut channel) = pipe {
            let report = serde_json::to_vec(&results)?;
            let _ = timeout(Duration::from_secs(3), channel.write_all(&report)).await;
        }
        if let Some(space) = selected
            && space != sdk.book.selected
        {
            sdk.select(&space)?;
        }
        Ok(outcomes)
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
    fn review_is_read_only_and_the_confirmation_is_bound_to_the_proposal() -> Result<()> {
        let storage = tempfile::tempdir()?;
        let instance = Instance::new(storage.path().to_owned(), "sample")?;
        let sdk = Sdk::create(&storage.path().join("client"), &b64(random::<24>()))?;
        let server = Identity::create()?.endpoint("sample.invalid:443".into());
        let Registration::Remote { link } = remote() else {
            unreachable!()
        };
        let address = &server.address;
        let endpoint = serde_json::to_string(&server)?;
        let manager = serde_json::to_string(&link)?;
        assert!(
            instance
                .manual_enrollment(&sdk, "other.invalid:443", &endpoint, &manager)
                .is_err()
        );
        let mut proposal = instance.manual_enrollment(&sdk, address, &endpoint, &manager)?;
        assert_eq!(proposal.preview.server, *address);
        assert_eq!(proposal.preview.items[0].peer, link.peer.id());
        let key = &proposal.preview.id;
        assert!(proposal.validate_selection(&sdk, &id(), &[true]).is_err());
        assert!(proposal.validate_selection(&sdk, key, &[false]).is_err());
        assert!(
            proposal
                .validate_selection(&sdk, key, &[true, true])
                .is_err()
        );
        proposal.validate_selection(&sdk, key, &[true])?;
        proposal.preview.expires = 0;
        assert!(proposal.validate_selection(&sdk, key, &[true]).is_err());
        let offer = Enrollment {
            server,
            managers: vec![local("Sample"), remote()],
        };
        let plan = PreparedEnrollment::review(&instance, &sdk, offer, None)?;
        plan.validate_selection(&sdk, &plan.preview.id, &[false, true])?;
        assert!(sdk.book.spaces.is_empty());
        assert!(!instance.dir("manager").exists());
        Ok(())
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
