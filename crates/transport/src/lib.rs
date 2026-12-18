mod mailbox;
mod net;
mod pin;

pub use mailbox::Mailbox;
pub use net::{Channel, Identity, Listener, Mode, Path, Service, StreamService, network_changed};

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as URL};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LIMIT: usize = 4 * 1024 * 1024;
pub const VERSION: u32 = 1;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn random<const N: usize>() -> [u8; N] {
    let mut data = [0; N];
    OsRng.fill_bytes(&mut data);
    data
}
pub fn b64(data: impl AsRef<[u8]>) -> String {
    URL.encode(data)
}
pub fn un64(data: &str) -> Result<Vec<u8>> {
    URL.decode(data).context("invalid encoded data")
}
pub fn digest(data: impl AsRef<[u8]>) -> String {
    b64(blake3::hash(data.as_ref()).as_bytes())
}

#[derive(prost::Message, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[prost(skip_debug)]
pub struct Endpoint {
    #[prost(string, required, tag = "1")]
    pub address: String,
    #[prost(string, required, tag = "2")]
    pub certificate: String,
    #[prost(string, required, tag = "3")]
    pub access: String,
}

impl Endpoint {
    pub fn validate_address(address: &str) -> Result<()> {
        ensure!(
            address.len() <= 260
                && address
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b)),
            "invalid endpoint"
        );
        ensure!(
            address.rsplit_once(':').is_some_and(
                |(host, port)| !host.is_empty() && port.parse::<u16>().is_ok_and(|x| x != 0)
            ),
            "port required"
        );
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        Self::validate_address(&self.address)?;
        ensure!(
            self.certificate.len() < 8192 && un64(&self.access)?.len() == 32,
            "invalid endpoint credentials"
        );
        Ok(())
    }
}
#[derive(Clone, Copy, PartialEq, Eq, prost::Enumeration, Debug)]
#[repr(i32)]
pub enum Op {
    Invalid = 0,
    Post = 1,
    Receive = 2,
    Ack = 3,
    Save = 4,
    Load = 5,
    Direct = 6,
    Ping = 7,
    Publish = 8,
    Locate = 9,
    Discard = 10,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Frame {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(enumeration = "Op", tag = "2")]
    pub op: i32,
    #[prost(string, tag = "3")]
    pub access: String,
    #[prost(string, tag = "4")]
    pub route: String,
    #[prost(string, tag = "5")]
    pub id: String,
    #[prost(bytes = "vec", tag = "6")]
    pub data: Vec<u8>,
    #[prost(uint64, tag = "7")]
    pub expires: u64,
    #[prost(uint32, tag = "8")]
    pub wait_ms: u32,
    #[prost(uint32, tag = "9")]
    pub status: u32,
    #[prost(string, tag = "10")]
    pub reply_digest: String,
    #[prost(string, tag = "11")]
    pub ack_route: String,
}
impl Frame {
    pub fn new(op: Op, route: impl Into<String>) -> Self {
        Self {
            version: VERSION,
            op: op as i32,
            route: route.into(),
            ..Default::default()
        }
    }
    pub fn post(route: &str, data: Vec<u8>, expires: u64) -> Self {
        Self {
            id: digest(&data),
            data,
            expires,
            ..Self::new(Op::Post, route)
        }
    }
    pub fn ack(&self) -> Self {
        Self {
            id: self.id.clone(),
            ..Self::new(Op::Ack, self.route.clone())
        }
    }
    pub fn response(&self) -> Self {
        Self {
            status: 200,
            id: self.id.clone(),
            ..Self::new(self.op(), self.route.clone())
        }
    }
    pub fn failure(status: u32) -> Self {
        Self {
            status,
            ..Self::new(Op::Invalid, "")
        }
    }
}

pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::{fs::OpenOptions, io::Write};
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).context("cannot create private file")?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
