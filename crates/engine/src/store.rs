use anyhow::{Context, Result, ensure};
use melody_security::{Key, VaultHeader, random};
use melody_transport::write_private;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub struct Store {
    db: Connection,
    dir: PathBuf,
}
impl Store {
    pub fn exists(dir: &Path) -> bool {
        dir.join("vault.header").is_file()
    }
    pub fn create(dir: &Path, password: &str) -> Result<Self> {
        ensure!(
            !Self::exists(dir) && !dir.join("vault.sqlite").exists(),
            "already initialized"
        );
        fs::create_dir_all(dir)?;
        let key = Zeroizing::new(random());
        let header = VaultHeader::protect(password, &key)?;
        write_private(&dir.join("vault.header"), &serde_json::to_vec(&header)?)?;
        let store = Self::keyed(dir, &key)?;
        store.set("proof", &melody_domain::id())?;
        Ok(store)
    }
    fn password_key(dir: &Path, password: &str) -> Result<Key> {
        let header: VaultHeader = serde_json::from_slice(
            &fs::read(dir.join("vault.header")).context("unlock required")?,
        )?;
        header
            .unwrap(password)
            .context("incorrect password or damaged database")
    }
    pub fn open(dir: &Path, password: &str) -> Result<Self> {
        ensure!(dir.join("vault.sqlite").is_file(), "database missing");
        let store = Self::keyed(dir, &Self::password_key(dir, password)?)?;
        ensure!(
            store.get::<String>("proof")?.is_some(),
            "incorrect password or damaged database"
        );
        Ok(store)
    }
    pub fn rotate(&self, old: &str, new: &str) -> Result<()> {
        let key = Self::password_key(&self.dir, old)?;
        let probe = Self::keyed(&self.dir, &key)?;
        ensure!(probe.get::<String>("proof")?.is_some(), "invalid vault");
        drop(probe);
        let next = VaultHeader::protect(new, &key)?;
        atomic_write(&self.dir.join("vault.header"), &serde_json::to_vec(&next)?)
    }
    #[cfg(windows)]
    pub fn service(dir: &Path, create: bool) -> Result<Self> {
        let wrapped = dir.join("service.key");
        if create {
            ensure!(
                !wrapped.exists() && !dir.join("vault.sqlite").exists(),
                "already initialized"
            );
            fs::create_dir_all(dir)?;
            let key = Zeroizing::new(random::<32>());
            write_private(&wrapped, &protect(&key[..], true)?)?;
        } else {
            ensure!(
                dir.join("vault.sqlite").is_file(),
                "instance not initialized"
            );
        }
        let bytes = protect(
            &fs::read(wrapped).context("instance not initialized")?,
            false,
        )?;
        let key = Zeroizing::new(bytes.as_slice().try_into()?);
        Self::keyed(dir, &key)
    }
    pub(crate) fn keyed(dir: &Path, key: &Key) -> Result<Self> {
        let db = Connection::open(dir.join("vault.sqlite"))?;
        let code = unsafe { rusqlite::ffi::sqlite3_key(db.handle(), key.as_ptr().cast(), 32) };
        ensure!(code == rusqlite::ffi::SQLITE_OK, "cannot set database key");
        let cipher: String = db.query_row("PRAGMA cipher_version", [], |row| row.get(0))?;
        ensure!(!cipher.is_empty(), "SQLCipher unavailable");
        db.execute_batch("PRAGMA cipher_memory_security=ON;
            PRAGMA temp_store=MEMORY; PRAGMA secure_delete=ON; PRAGMA trusted_schema=OFF;
            PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS kv(name TEXT PRIMARY KEY NOT NULL,value BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS events(space TEXT NOT NULL, version INTEGER NOT NULL, value BLOB NOT NULL, PRIMARY KEY(space,version));").context("incorrect password or damaged database")?;
        Ok(Self {
            db,
            dir: dir.into(),
        })
    }
    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let raw = Zeroizing::new(serde_json::to_vec(value)?);
        self.set_bytes(key, &raw)
    }
    pub(crate) fn set_bytes(&self, key: &str, raw: &[u8]) -> Result<()> {
        self.db.execute(
            "INSERT INTO kv VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
            params![key, raw],
        )?;
        Ok(())
    }
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.bytes(key)?
            .map(|v| Ok(serde_json::from_slice(&v)?))
            .transpose()
    }
    pub(crate) fn bytes(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let bytes: Option<Vec<u8>> = self
            .db
            .query_row("SELECT value FROM kv WHERE name=?1", [key], |r| r.get(0))
            .optional()?;
        Ok(bytes.map(Zeroizing::new))
    }
    pub fn clear(&self, key: &str) -> Result<()> {
        self.db.execute("DELETE FROM kv WHERE name=?1", [key])?;
        Ok(())
    }
    pub fn event<T: Serialize>(&self, space: &str, version: u64, value: &T) -> Result<()> {
        let data = Zeroizing::new(serde_json::to_vec(value)?);
        self.db.execute(
            "INSERT INTO events VALUES (?1,?2,?3)",
            params![space, i64::try_from(version)?, &*data],
        )?;
        Ok(())
    }
    pub fn after<T: DeserializeOwned>(&self, space: &str, version: u64) -> Result<Vec<T>> {
        let mut q = self.db.prepare(
            "SELECT value FROM events WHERE space=?1 AND version>?2 ORDER BY version LIMIT 500",
        )?;
        let rows = q.query_map(params![space, i64::try_from(version)?], |row| {
            row.get::<_, Vec<u8>>(0)
        })?;
        rows.map(|r| Ok(serde_json::from_slice(&Zeroizing::new(r?))?))
            .collect()
    }
    pub fn compact(&self, space: &str, through: u64) -> Result<()> {
        self.db.execute(
            "DELETE FROM events WHERE space=?1 AND version<=?2",
            params![space, i64::try_from(through)?],
        )?;
        Ok(())
    }
    pub(crate) fn atomic<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        if self.db.is_autocommit() {
            self.transaction(f)
        } else {
            f(self)
        }
    }
    pub(crate) fn write<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.db,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let output = f(self)?;
        tx.commit()?;
        Ok(output)
    }
    pub fn transaction<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let tx = self.db.unchecked_transaction()?;
        let output = f(self)?;
        tx.commit()?;
        Ok(output)
    }
}
pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension(melody_domain::id());
    write_private(&tmp, data)?;
    fs::rename(tmp, path)?;
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn protect(data: &[u8], seal: bool) -> Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        ensure!(
            ok != 0 && !output.pbData.is_null(),
            "device credential unavailable"
        );
        let raw = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let value = Zeroizing::new(raw.to_vec());
        raw.zeroize();
        LocalFree(output.pbData.cast());
        Ok(value)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn check(dir: &Path, canary: &[u8]) -> Result<()> {
        for file in fs::read_dir(dir)? {
            let bytes = fs::read(file?.path())?;
            assert!(!bytes.windows(canary.len()).any(|x| x == canary));
        }
        Ok(())
    }
    #[test]
    fn disk_and_journal_hide_canary_and_rotation_keeps_data() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path();
        let canary = "fictional test project quartz draft 94025";
        let pass = melody_domain::id();
        let next = melody_domain::id();
        let db = Store::create(path, &pass)?;
        db.transaction(|t| {
            t.set("data", &canary)?;
            t.event("project", 1, &canary)
        })?;
        assert!(
            db.transaction(|t| {
                t.set("data", &"replace")?;
                anyhow::bail!("cancel")
            })
            .map(|_: ()| ())
            .is_err()
        );
        check(path, canary.as_bytes())?;
        db.rotate(&pass, &next)?;
        drop(db);
        assert!(Store::open(path, &pass).is_err());
        let restored = Store::open(path, &next)?;
        assert_eq!(restored.get::<String>("data")?.as_deref(), Some(canary));
        assert_eq!(restored.after::<String>("project", 0)?, [canary]);
        restored.compact("project", 1)?;
        assert!(restored.after::<String>("project", 0)?.is_empty());
        drop(restored);
        check(path, canary.as_bytes())?;
        let file = path.join("vault.sqlite");
        let mut raw = fs::read(&file)?;
        raw[99] ^= 1;
        fs::write(file, raw)?;
        assert!(Store::open(path, &next).is_err());
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn user_managed_key_does_not_unlock_client() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = Store::service(dir.path(), true)?;
        s.set("session", &"fictional entry")?;
        drop(s);
        assert!(Store::open(dir.path(), "").is_err());
        assert!(
            Store::service(dir.path(), false)?
                .get::<String>("session")?
                .is_some()
        );
        Ok(())
    }
}
