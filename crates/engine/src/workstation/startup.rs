use super::Instance;
use crate::domain::checksum;
use anyhow::{Context, Result, ensure};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
    System::Registry::{
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW,
        RegEnumValueW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
    },
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn prefix() -> Result<String> {
    let path = Instance::executable()?;
    let raw = path.to_str().context("invalid path")?.to_lowercase();
    Ok(format!("Melody-{}-", &checksum(raw.as_bytes())[..16]))
}

fn value(name: &str) -> Result<Option<String>> {
    let mut buffer = [0u16; 512];
    let mut length = size_of_val(&buffer) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut length,
        )
    };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    ensure!(
        result == ERROR_SUCCESS && length >= 2 && length.is_multiple_of(2),
        "startup entry unavailable"
    );
    Ok(Some(String::from_utf16(
        &buffer[..length as usize / 2 - 1],
    )?))
}
fn remove(name: &str) -> Result<()> {
    let result =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(name).as_ptr()) };
    ensure!(
        matches!(result, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND),
        "startup update denied"
    );
    Ok(())
}
fn entries() -> Result<Vec<String>> {
    let start = prefix()?;
    unsafe {
        let mut key = null_mut();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        );
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(vec![]);
        }
        ensure!(status == ERROR_SUCCESS, "startup entries unavailable");
        let mut found = Vec::new();
        let mut name = vec![0u16; 16384];
        for i in 0.. {
            let mut size = name.len() as u32;
            let status = RegEnumValueW(
                key,
                i,
                name.as_mut_ptr(),
                &mut size,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status != ERROR_SUCCESS {
                RegCloseKey(key);
                anyhow::bail!("startup entries unavailable");
            }
            if let Ok(s) = String::from_utf16(&name[..size as usize])
                && s.starts_with(&start)
            {
                found.push(s);
            }
        }
        RegCloseKey(key);
        Ok(found)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Startup {
    #[default]
    Absent,
    Disabled,
    Enabled,
    Conflict,
}
impl Instance {
    pub fn startup(&self, role: &str) -> Startup {
        if self.initialized(role).is_err() {
            return Startup::Absent;
        }
        match self.startup_enabled(role) {
            Ok(true) => Startup::Enabled,
            Ok(false) => Startup::Disabled,
            Err(_) => Startup::Conflict,
        }
    }
    fn login(&self, role: &str) -> Result<(String, String)> {
        let name = format!("{}{}", prefix()?, self.control(role));
        let line = super::command_line(&Self::executable()?, self.args(role, "supervise")?)?;
        Ok((name, line))
    }
    pub fn startup_enabled(&self, role: &str) -> Result<bool> {
        let (name, line) = self.login(role)?;
        match value(&name)? {
            None => Ok(false),
            Some(existing) if existing == line => Ok(true),
            _ => anyhow::bail!("startup entry conflict"),
        }
    }
    pub fn autostart(&self, role: &str, enable: bool) -> Result<()> {
        if self.startup_enabled(role)? == enable {
            return Ok(());
        }
        let (name, line) = self.login(role)?;
        if enable {
            self.initialized(role)?;
            let data = wide(&line);
            ensure!(data.len() <= 260, "startup path too long");
            let result = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    wide(RUN).as_ptr(),
                    wide(&name).as_ptr(),
                    REG_SZ,
                    data.as_ptr().cast(),
                    size_of_val(&data[..]) as u32,
                )
            };
            ensure!(result == ERROR_SUCCESS, "startup update denied");
        } else {
            remove(&name)?
        }
        ensure!(
            self.startup_enabled(role)? == enable,
            "startup update denied"
        );
        Ok(())
    }
    pub fn unregister_installation() -> Result<()> {
        let exe = Self::executable()?;
        let head = format!("\"{}\" \"--home\" \"", exe.display());
        for name in entries()? {
            let Some(line) = value(&name)? else { continue };
            let Some(text) = line.strip_prefix(&head) else {
                continue;
            };
            let Some((path, tail)) = text.split_once("\" \"--instance\" \"") else {
                continue;
            };
            let Some((instance, _)) = tail.split_once('"') else {
                continue;
            };
            let Ok(scope) = Self::new(path.into(), instance) else {
                continue;
            };
            for role in ["server", "manager"] {
                let (expected, command) = scope.login(role)?;
                if expected == name && command == line {
                    scope.autostart(role, false)?;
                }
            }
        }
        Ok(())
    }
}
