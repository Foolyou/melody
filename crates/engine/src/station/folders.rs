use super::*;

#[cfg(unix)]
pub(super) fn identity(path: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let info = path.symlink_metadata()?;
    ensure!(info.is_dir(), "invalid directory");
    let birth = info
        .created()
        .ok()
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|v| v.as_nanos());
    Ok(checksum(&serde_json::to_vec(&(
        info.dev(),
        info.ino(),
        birth,
    ))?))
}

#[cfg(windows)]
pub(super) fn identity(path: &Path) -> Result<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        GetFileInformationByHandle,
    };
    let file = std::fs::File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    ensure!(
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0
            && info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
                == FILE_ATTRIBUTE_DIRECTORY,
        "cannot verify project directory"
    );
    Ok(checksum(&serde_json::to_vec(&(
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime,
    ))?))
}

#[cfg(any(windows, target_os = "linux"))]
impl Station {
    pub(crate) fn checked_folder(&self, project: &str) -> Result<PathBuf> {
        let path = Path::new(
            &self
                .ledger
                .view
                .projects
                .get(project)
                .context("unknown project")?
                .directory,
        );
        ensure!(
            path.is_dir() && dunce::canonicalize(path)? == dunce::simplified(path),
            "project directory changed"
        );
        if self.profile.allow_folders {
            let saved = self
                .store
                .get::<String>(&format!("folder/{project}"))?
                .context("unverified directory")?;
            ensure!(identity(path)? == saved, "project directory changed");
        }
        Ok(path.to_path_buf())
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use std::fs;

    fn project_fixture() -> Result<tempfile::TempDir> {
        let root = dunce::canonicalize(std::env::temp_dir())?;
        Ok(tempfile::tempdir_in(root)?)
    }

    fn configured(root: &Path, owner: &str, enabled: bool) -> Result<Station> {
        let mut s = Station::initialize(
            Store::create(&root.join("data"), &id())?,
            Setup {
                root: root.join("data"),
                instance: "alpha".into(),
                label: "Alpha".into(),
                projects: vec![],
                relay: Some(Identity::create()?.endpoint("example.invalid:443".into())),
                lan: None,
                synthetic: false,
            },
            owner,
            enabled,
        )?;
        s.set_node(true, Set::from(["codex".into(), "project:open".into()]))?;
        Ok(s)
    }
    fn open(s: &Station, path: &Path) -> Command {
        Command::new(
            &s.ledger.view,
            Action::OpenProject {
                node: s.node().into(),
                directory: path.to_string_lossy().into_owned(),
                name: "Alto".into(),
            },
            now(),
        )
    }

    #[test]
    fn only_a_live_owner_may_bind_a_new_folder_on_an_opted_in_manager() -> Result<()> {
        let base = project_fixture()?;
        let path = base.path().join("work");
        fs::create_dir(&path)?;
        let owner = id();
        let mut disabled = configured(&base.path().join("off"), &owner, false)?;
        let other = open(&disabled, &path);
        assert!(disabled.commit(&owner, &other)?.is_none());
        assert!(
            !disabled.ledger.view.nodes[disabled.node()]
                .capabilities
                .contains("project:open")
        );
        let mut s = configured(base.path(), &owner, true)?;
        let member = id();
        let mut grant = Grant::owner(member.clone(), "Second".into());
        grant.role = Role::Operator;
        grant.nodes.insert(s.node().into());
        s.ledger.view.devices.insert(member.clone(), grant);
        let denied = open(&s, &path);
        assert!(denied.action.sensitive() && !denied.action.may_queue());
        assert!(s.commit(&member, &denied)?.is_none());
        s.online = false;
        assert!(s.commit(&owner, &open(&s, &path))?.is_none());
        s.online = true;
        for dir in [
            base.path(),
            &base.path().join("data"),
            Path::new("relative"),
            &base.path().join("missing"),
            &path.join("..").join("work"),
        ] {
            let cmd = open(&s, dir);
            assert!(s.commit(&owner, &cmd)?.is_none());
        }
        assert!(s.ledger.view.projects.is_empty());
        let request = open(&s, &path);
        let receipt = s
            .commit(&owner, &request)?
            .context("valid folder refused")?;
        let project = s.ledger.view.sessions[&receipt.object].project.clone();
        assert!(s.checked_folder(&project).is_ok());
        assert!(s.ledger.view.primary_bot.is_some());
        assert_eq!(s.commit(&owner, &request)?.unwrap().object, receipt.object);
        assert!(s.commit(&owner, &open(&s, &path))?.is_none());
        assert_eq!(s.ledger.view.projects.len(), 1);
        s.ledger
            .view
            .devices
            .get_mut(&member)
            .unwrap()
            .projects
            .insert(project.clone());
        assert!(
            s.ledger.view.for_device(&member, now())?.projects[&project]
                .directory
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn replacement_cannot_reuse_an_authorized_project_path() -> Result<()> {
        let base = project_fixture()?;
        let path = base.path().join("work");
        fs::create_dir(&path)?;
        let owner = id();
        let mut s = configured(base.path(), &owner, true)?;
        let cmd = open(&s, &path);
        let receipt = s.commit(&owner, &cmd)?.context("project missing")?;
        let project = s.ledger.view.sessions[&receipt.object].project.clone();
        fs::write(path.join("note"), "sample")?;
        assert!(s.checked_folder(&project).is_ok());
        let s = Station::resume(s.store)?;
        assert!(s.checked_folder(&project).is_ok());
        fs::rename(&path, base.path().join("original"))?;
        assert!(s.checked_folder(&project).is_err());
        fs::create_dir(&path)?;
        assert!(s.checked_folder(&project).is_err());
        #[cfg(unix)]
        {
            fs::remove_dir(&path)?;
            std::os::unix::fs::symlink(base.path().join("original"), &path)?;
            assert!(s.checked_folder(&project).is_err());
        }
        Ok(())
    }
}
