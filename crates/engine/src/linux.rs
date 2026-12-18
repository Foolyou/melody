use crate::{
    link::Link,
    security::Key,
    station::{Setup, Station},
    store::Store,
    transport::{Endpoint, un64, write_private},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

fn credential(dir: &Path) -> Result<Key> {
    let path = dir.join("melody.key");
    let meta = fs::symlink_metadata(&path)?;
    ensure!(
        dir.is_absolute() && meta.is_file() && meta.mode() & 0o077 == 0 && meta.len() == 32,
        "invalid service credential"
    );
    let mut key = Zeroizing::new([0u8; 32]);
    File::open(path)?.read_exact(&mut key[..])?;
    Ok(key)
}
fn service_key() -> Result<Key> {
    let dir = std::env::var_os("CREDENTIALS_DIRECTORY").context("systemd credential required")?;
    credential(Path::new(&dir))
}
fn route(station: &Station) -> Link {
    let mut link = station.route();
    link.server = None;
    link
}
pub struct Manager {
    station: Station,
    lock: File,
}
impl Manager {
    fn directory(root: &Path, name: &str) -> Result<std::path::PathBuf> {
        ensure!(
            root.is_absolute()
                && !name.is_empty()
                && name.len() <= 32
                && name.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'-' | b'_')),
            "invalid instance"
        );
        Ok(root.join("manager").join(name))
    }
    pub fn initialize(
        root: &Path,
        name: &str,
        label: &str,
        owner: &str,
        server: Endpoint,
    ) -> Result<Link> {
        Self::create(root, name, label, owner, server, &service_key()?)
    }
    fn create(
        root: &Path,
        name: &str,
        label: &str,
        owner: &str,
        server: Endpoint,
        key: &Key,
    ) -> Result<Link> {
        server.validate()?;
        ensure!(un64(owner)?.len() == 32, "invalid owner");
        let parent = root.join("manager");
        let dest = Self::directory(root, name)?;
        ensure!(!dest.try_exists()?, "already initialized");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&parent)?;
        let stage = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(&parent)?;
        write_private(&stage.path().join("vault.sqlite"), &[])?;
        let station = Station::initialize(
            Store::keyed(stage.path(), key)?,
            Setup {
                root: root.into(),
                instance: name.into(),
                label: label.into(),
                projects: vec![],
                relay: Some(server),
                lan: None,
                synthetic: false,
            },
            owner,
            true,
        )?;
        let link = route(&station);
        drop(station);
        fs::rename(stage.path(), dest)?;
        Ok(link)
    }
    pub fn open(root: &Path, name: &str) -> Result<Self> {
        Self::resume(root, name, &service_key()?)
    }
    fn resume(root: &Path, name: &str, key: &Key) -> Result<Self> {
        let dir = Self::directory(root, name)?;
        ensure!(
            dir.join("vault.sqlite").is_file()
                && fs::symlink_metadata(&dir)?.is_dir()
                && dir.metadata()?.mode() & 0o077 == 0,
            "invalid instance directory"
        );
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .mode(0o600)
            .create(true)
            .truncate(false)
            .open(dir.join("running"))?;
        lock.try_lock().context("instance active")?;
        let station = Station::resume(Store::keyed(&dir, key)?)?;
        let setup = station.setup();
        ensure!(
            setup.root == root
                && setup.instance == name
                && setup.relay.is_some()
                && setup.lan.is_none()
                && !setup.synthetic,
            "instance identity mismatch"
        );
        Ok(Self { station, lock })
    }
    pub fn link(&self) -> Link {
        route(&self.station)
    }
    pub async fn run(self) -> Result<()> {
        let _lock = self.lock;
        let state = Arc::new(Mutex::new(self.station));
        let service = Station::service(&state)?;
        Station::run_manager(state, service).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{Identity, b64, random};

    #[test]
    fn service_credential_must_be_private_and_exactly_one_key() -> Result<()> {
        let root = tempfile::tempdir()?;
        assert!(credential(root.path()).is_err());
        let key = root.path().join("melody.key");
        write_private(&key, &random::<32>())?;
        assert!(credential(root.path()).is_ok());
        fs::set_permissions(&key, fs::Permissions::from_mode(0o640))?;
        assert!(credential(root.path()).is_err());
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600))?;
        fs::write(&key, random::<31>())?;
        assert!(credential(root.path()).is_err());
        fs::write(&key, random::<33>())?;
        assert!(credential(root.path()).is_err());
        Ok(())
    }
    #[test]
    fn single_manager_persists_identity_and_does_not_export_server_access() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let key = Zeroizing::new(random::<32>());
        let owner = b64(random::<32>());
        let server = Identity::create()?.endpoint("example.invalid:443".into());
        assert!(Manager::create(root, "../bad", "Alto", &owner, server.clone(), &key).is_err());
        assert!(Manager::create(root, "node", "Alto", "short", server.clone(), &key).is_err());
        let link = Manager::create(root, "node", "Alto", &owner, server.clone(), &key)?;
        let instance = Manager::directory(root, "node")?;
        assert_eq!(root.join("manager").metadata()?.mode() & 0o777, 0o700);
        assert_eq!(instance.metadata()?.mode() & 0o777, 0o700);
        assert_eq!(
            instance.join("vault.sqlite").metadata()?.mode() & 0o777,
            0o600
        );
        fs::set_permissions(&instance, fs::Permissions::from_mode(0o750))?;
        assert!(Manager::resume(root, "node", &key).is_err());
        fs::set_permissions(&instance, fs::Permissions::from_mode(0o700))?;
        assert!(link.server.is_none() && link.ipc.is_none() && link.lan.is_none());
        assert!(!serde_json::to_string(&link)?.contains(&server.access));
        assert!(Manager::create(root, "node", "Other", &owner, server, &key).is_err());
        assert!(Manager::resume(root, "node", &Zeroizing::new(random::<32>())).is_err());
        let manager = Manager::resume(root, "node", &key)?;
        assert_eq!(manager.station.ledger.view.name, "Alto");
        assert!(serde_json::to_vec(&manager.link())? == serde_json::to_vec(&link)?);
        assert!(Manager::resume(root, "node", &key).is_err());
        drop(manager);
        assert!(
            serde_json::to_vec(&Manager::resume(root, "node", &key)?.link())?
                == serde_json::to_vec(&link)?
        );
        Ok(())
    }
}
