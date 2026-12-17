use super::{Key, derive, lock, random, unlock};
use anyhow::{Result, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use bip39::{Language, Mnemonic};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[derive(Serialize, Deserialize)]
pub struct VaultHeader {
    version: u32,
    salt: [u8; 16],
    iterations: u32,
    wrapped: Vec<u8>,
}
impl VaultHeader {
    pub fn validate_password(password: &str) -> Result<()> {
        ensure!(
            password.chars().count() >= 10 && password.len() <= 1024,
            "use at least ten characters"
        );
        Ok(())
    }
    pub fn protect(password: &str, key: &[u8; 32]) -> Result<Self> {
        Self::validate_password(password)?;
        let mut this = Self {
            version: 1,
            salt: random(),
            iterations: 3,
            wrapped: vec![],
        };
        let start = std::time::Instant::now();
        let initial = this.kdf(password)?;
        let ms = start.elapsed().as_millis().max(1);
        let cost = (1200 / ms).clamp(3, 8) as u32;
        let wrap = if cost == 3 {
            initial
        } else {
            this.iterations = cost;
            this.kdf(password)?
        };
        this.wrapped = lock(&wrap, b"melody/database/v1", key)?;
        Ok(this)
    }
    fn kdf(&self, password: &str) -> Result<Key> {
        ensure!(
            self.version == 1 && (3..=8).contains(&self.iterations) && password.len() <= 1024,
            "untrusted vault parameters"
        );
        let params = Params::new(65536, self.iterations, 1, Some(32))
            .map_err(|_| anyhow::anyhow!("invalid parameters"))?;
        let mut key = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), &self.salt, &mut *key)
            .map_err(|_| anyhow::anyhow!("password protection unavailable"))?;
        Ok(key)
    }
    pub fn unwrap(&self, password: &str) -> Result<Key> {
        let raw = unlock(&*self.kdf(password)?, b"melody/database/v1", &self.wrapped)?;
        Ok(Zeroizing::new(raw.as_slice().try_into()?))
    }
}
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Recovery(Key);
impl Recovery {
    pub fn generate() -> Self {
        Self(Zeroizing::new(random()))
    }
    pub fn words(&self) -> Zeroizing<String> {
        Zeroizing::new(
            Mnemonic::from_entropy(self.0.as_ref())
                .expect("fixed entropy")
                .to_string(),
        )
    }
    pub fn grouped(&self) -> Zeroizing<String> {
        let mut text = Zeroizing::new(String::from("MR1"));
        for part in self.0.chunks(4) {
            text.push('-');
            for byte in part {
                use std::fmt::Write;
                write!(text, "{byte:02X}").expect("string write");
            }
        }
        text
    }
    pub fn parse(s: &str) -> Result<Self> {
        let s = s.trim();
        let mut bytes = Zeroizing::new([0; 32]);
        if let Some(grouped) = s.strip_prefix("MR1-") {
            let raw = Zeroizing::new(grouped.replace('-', ""));
            ensure!(raw.len() == 64 && raw.is_ascii(), "invalid recovery code");
            for (i, v) in bytes.iter_mut().enumerate() {
                *v = u8::from_str_radix(&raw[2 * i..2 * i + 2], 16)?;
            }
        } else {
            let mnemonic = Mnemonic::parse_in_normalized(Language::English, s)
                .map_err(|_| anyhow::anyhow!("invalid recovery phrase"))?;
            ensure!(mnemonic.word_count() == 24, "24 words required");
            bytes.copy_from_slice(&Zeroizing::new(mnemonic.to_entropy()));
        }
        Ok(Self(bytes))
    }
    pub fn backup_key(&self, space: &str) -> Key {
        derive(self.0.as_ref(), format!("backup/{space}").as_bytes())
    }
    pub fn root_seed(&self) -> Key {
        derive(self.0.as_ref(), b"identity-root/v1")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_and_separation() -> Result<()> {
        let original = Recovery::generate();
        let words = original.words();
        assert_eq!(words.split_whitespace().count(), 24);
        let parsed = Recovery::parse(&words)?;
        let grouped = Recovery::parse(&original.grouped())?;
        assert!(*parsed.root_seed() == *grouped.root_seed());
        assert!(*parsed.backup_key("alpha") != *parsed.backup_key("beta"));
        assert!(*parsed.backup_key("alpha") != *parsed.root_seed());
        assert!(Recovery::parse("bad words").is_err());
        Ok(())
    }
}
