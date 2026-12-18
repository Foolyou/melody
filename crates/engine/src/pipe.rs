use anyhow::{Context, Result, ensure};
use melody_transport::{Frame, LIMIT, Service, VERSION};
use prost::Message;
use std::{mem::size_of, os::windows::io::AsRawHandle, ptr::null_mut, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    time::timeout,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetSecurityInfo, SE_KERNEL_OBJECT,
        },
        GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY,
        TOKEN_USER, TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

fn user() -> Result<String> {
    unsafe {
        let mut token = null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0,
            "missing user token"
        );
        let mut data = [0usize; 128];
        let mut n = 0;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            data.as_mut_ptr().cast(),
            std::mem::size_of_val(&data) as u32,
            &mut n,
        );
        CloseHandle(token);
        ensure!(ok != 0, "missing user SID");
        let user = &*data.as_ptr().cast::<TOKEN_USER>();
        sid_string(user.User.Sid)
    }
}
fn sid_string(value: PSID) -> Result<String> {
    unsafe {
        let mut sid = null_mut();
        ensure!(
            ConvertSidToStringSidW(value, &mut sid) != 0,
            "invalid user SID"
        );
        let mut len = 0;
        while *sid.add(len) != 0 {
            len += 1;
        }
        let result = String::from_utf16(std::slice::from_raw_parts(sid, len));
        LocalFree(sid.cast());
        Ok(result?)
    }
}
pub(crate) fn verify_owner(handle: &impl AsRawHandle) -> Result<()> {
    unsafe {
        let mut owner = null_mut();
        let mut descriptor = null_mut();
        ensure!(
            GetSecurityInfo(
                handle.as_raw_handle(),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor
            ) == 0,
            "missing pipe owner"
        );
        let actual = if owner.is_null() {
            None
        } else {
            sid_string(owner).ok()
        };
        LocalFree(descriptor);
        ensure!(
            actual.context("missing pipe owner")? == user()?,
            "invalid pipe owner"
        );
        Ok(())
    }
}
pub fn name(id: &str) -> Result<String> {
    ensure!(
        id.len() <= 128
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
        "invalid IPC id"
    );
    let scope = melody_domain::checksum(user()?.as_bytes());
    Ok(format!(r"\\.\pipe\Melody-{scope}-{id}"))
}
fn create(pipe: &str, first: bool) -> Result<NamedPipeServer> {
    let sid = user()?;
    let sddl: Vec<_> = format!("O:{sid}D:P(A;;GA;;;{sid})")
        .encode_utf16()
        .chain([0])
        .collect();
    unsafe {
        let mut desc = null_mut();
        ensure!(
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut desc,
                null_mut()
            ) != 0,
            "no security descriptor"
        );
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: desc,
            bInheritHandle: 0,
        };
        let instance = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                pipe,
                (&mut attrs as *mut SECURITY_ATTRIBUTES).cast(),
            );
        LocalFree(desc);
        Ok(instance?)
    }
}
async fn serve_one(mut conn: NamedPipeServer, svc: Service, key: String) -> Result<()> {
    let size = conn.read_u32().await? as usize;
    ensure!(size <= LIMIT, "oversized IPC request");
    let mut raw = vec![0; size];
    conn.read_exact(&mut raw).await?;
    let reply = svc.handle(&raw, &key).await?;
    conn.write_u32(reply.len() as u32).await?;
    conn.write_all(&reply).await?;
    let _ = conn.read_u8().await;
    Ok(())
}

pub struct Pipe {
    path: String,
    server: NamedPipeServer,
}
impl Pipe {
    pub fn bind(id: &str) -> Result<Self> {
        let path = name(id)?;
        let server = create(&path, true)?;
        Ok(Self { path, server })
    }
    pub async fn run(mut self, key: String, svc: Service) -> Result<()> {
        let capacity = std::sync::Arc::new(tokio::sync::Semaphore::new(64));
        loop {
            self.server.connect().await?;
            let next = create(&self.path, false)?;
            let active = std::mem::replace(&mut self.server, next);
            let Ok(permit) = capacity.clone().try_acquire_owned() else {
                continue;
            };
            let (key, svc) = (key.clone(), svc.clone());
            tokio::spawn(async move {
                let _permit = permit;
                let _ = timeout(Duration::from_secs(25), serve_one(active, svc, key)).await;
            });
        }
    }
}
pub async fn call(id: &str, frame: Frame) -> Result<Frame> {
    timeout(Duration::from_secs(6), async {
        let path = name(id)?;
        let mut attempt = 0;
        let mut conn = loop {
            match ClientOptions::new().open(&path) {
                Ok(c) => break c,
                Err(e) if e.raw_os_error() == Some(231) && attempt < 4 => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(15)).await;
                }
                _ => anyhow::bail!("service not running"),
            }
        };
        verify_owner(&conn)?;
        let raw = frame.encode_to_vec();
        ensure!(raw.len() <= LIMIT, "oversized IPC request");
        conn.write_u32(raw.len() as u32).await?;
        conn.write_all(&raw).await?;
        let size = conn.read_u32().await? as usize;
        ensure!(size <= LIMIT, "oversized IPC response");
        let mut response = vec![0; size];
        conn.read_exact(&mut response).await?;
        let _ = conn.write_u8(1).await;
        let reply = Frame::decode(response.as_slice())?;
        ensure!(
            reply.version == VERSION && reply.op == frame.op && (200..300).contains(&reply.status),
            "IPC rejected"
        );
        Ok(reply)
    })
    .await
    .context("IPC timed out")?
}
#[cfg(test)]
mod tests {
    use super::*;
    use melody_transport::{Op, StreamService};
    #[tokio::test]
    async fn local_calls_are_isolated() -> Result<()> {
        let id = melody_domain::id();
        let server = Pipe::bind(&id)?;
        assert!(Pipe::bind(&id).is_err());
        let job = tokio::spawn(server.run(
            String::new(),
            StreamService::new(|r| async move { Ok(r.response()) }),
        ));
        let mut times = vec![];
        for _ in 0..100 {
            let start = std::time::Instant::now();
            call(&id, Frame::new(Op::Ping, "")).await?;
            times.push(start.elapsed());
        }
        times.sort();
        println!("IPC n=100 p95={:?}", times[94]);
        assert!(call("missing", Frame::new(Op::Ping, "")).await.is_err());
        job.abort();
        Ok(())
    }
}
