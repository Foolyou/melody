mod vault;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as URL};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use hkdf::Hkdf;
use ml_dsa::{Keypair, MlDsa65, Signer, Verifier};
use prost::Message;
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
pub use vault::{Recovery, VaultHeader};
use x_wing::{Decapsulator, Encapsulate, KeyExport, TryDecapsulate};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const SUITE: &[u8] = b"melody/v1/XWing-Ed25519-MLDSA65-HKDF-SHA256-XChaCha20Poly1305";
pub type Key = Zeroizing<[u8; 32]>;
pub fn random<const N: usize>() -> [u8; N] {
    let mut x = [0; N];
    OsRng.fill_bytes(&mut x);
    x
}
pub fn derive(secret: &[u8], label: &[u8]) -> Key {
    let mut result = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(SUITE), secret)
        .expand(label, &mut *result)
        .expect("fixed output");
    result
}
pub fn lock(key: &[u8; 32], domain: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let nonce = random::<24>();
    let mut out = nonce.to_vec();
    out.extend(
        XChaCha20Poly1305::new(key.into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: data,
                    aad: domain,
                },
            )
            .map_err(|_| anyhow::anyhow!("encryption failed"))?,
    );
    Ok(out)
}
pub fn unlock(key: &[u8; 32], domain: &[u8], data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(data.len() >= 40, "truncated ciphertext");
    Ok(Zeroizing::new(
        XChaCha20Poly1305::new(key.into())
            .decrypt(
                XNonce::from_slice(&data[..24]),
                Payload {
                    msg: &data[24..],
                    aad: domain,
                },
            )
            .map_err(|_| anyhow::anyhow!("authentication failed"))?,
    ))
}

#[derive(Clone, PartialEq, Eq, Message, Serialize, Deserialize)]
#[prost(skip_debug)]
pub struct Public {
    #[prost(bytes = "vec", tag = "1")]
    classical: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    post_quantum: Vec<u8>,
    #[prost(bytes = "vec", tag = "3")]
    kem: Vec<u8>,
}
impl Public {
    pub fn id(&self) -> String {
        fingerprint(&self.encode_to_vec())
    }
    pub fn short(&self) -> String {
        self.id().chars().take(12).collect()
    }
    pub fn encryption_key(&self) -> &[u8] {
        &self.kem
    }
    pub fn verify(&self, topic: &str, data: &[u8], sig: &DualSignature) -> Result<()> {
        ensure!(
            self.kem.len() == x_wing::ENCAPSULATION_KEY_SIZE,
            "invalid recipient"
        );
        let msg = Zeroizing::new(transcript(topic, self, data));
        let ed = ed25519_dalek::VerifyingKey::from_bytes(self.classical.as_slice().try_into()?)?;
        ed.verify_strict(&msg, &ed25519_dalek::Signature::from_slice(&sig.ed)?)?;
        let raw = ml_dsa::EncodedVerifyingKey::<MlDsa65>::try_from(self.post_quantum.as_slice())
            .map_err(|_| anyhow::anyhow!("bad key"))?;
        let pq = ml_dsa::VerifyingKey::<MlDsa65>::decode(&raw);
        let signature = ml_dsa::Signature::<MlDsa65>::try_from(sig.pq.as_slice())
            .map_err(|_| anyhow::anyhow!("bad signature"))?;
        pq.verify(&msg, &signature)
            .map_err(|_| anyhow::anyhow!("signature rejected"))
    }
}
fn fingerprint(bytes: &[u8]) -> String {
    URL.encode(blake3::hash(bytes).as_bytes())
}
fn transcript(topic: &str, sender: &Public, data: &[u8]) -> Vec<u8> {
    let mut result = SUITE.to_vec();
    for field in [topic.as_bytes(), &sender.encode_to_vec(), data] {
        result.extend_from_slice(&(field.len() as u64).to_be_bytes());
        result.extend_from_slice(field);
    }
    result
}
#[derive(Clone, PartialEq, Eq, Message, Serialize, Deserialize)]
pub struct DualSignature {
    #[prost(bytes = "vec", tag = "1")]
    ed: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pq: Vec<u8>,
}
pub struct Device {
    ed: ed25519_dalek::SigningKey,
    pq: ml_dsa::SigningKey<MlDsa65>,
    exchange: Exchange,
    public: Public,
}
impl Device {
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let ed = ed25519_dalek::SigningKey::from_bytes(&derive(seed, b"device:ed"));
        let pq = ml_dsa::SigningKey::<MlDsa65>::from_seed(&(*derive(seed, b"device:pq")).into());
        let exchange = Exchange::from_key(derive(seed, b"device:kem"));
        let public = Public {
            classical: ed.verifying_key().to_bytes().to_vec(),
            post_quantum: pq.verifying_key().encode().to_vec(),
            kem: exchange.public(),
        };
        Self {
            ed,
            pq,
            exchange,
            public,
        }
    }
    pub fn public(&self) -> &Public {
        &self.public
    }
    pub fn sign(&self, topic: &str, data: &[u8]) -> DualSignature {
        let msg = Zeroizing::new(transcript(topic, &self.public, data));
        let ed = ed25519_dalek::Signer::sign(&self.ed, &msg)
            .to_bytes()
            .to_vec();
        let pq = self.pq.sign(&msg).encode().to_vec();
        DualSignature { ed, pq }
    }
    pub fn seal(&self, recipient: &[u8], topic: &str, data: &[u8]) -> Result<Vec<u8>> {
        let public = x_wing::EncapsulationKey::try_from(recipient)
            .map_err(|_| anyhow::anyhow!("invalid hybrid key"))?;
        let (ct, mut secret) = public.encapsulate();
        let context = associated(topic, recipient, &ct);
        let key = derive(&secret, &context);
        secret.zeroize();
        let inner = SignedPayload {
            sender: Some(self.public.clone()),
            data: data.to_vec(),
            signature: Some(self.sign(&fingerprint(&context), data)),
        };
        let bytes = Zeroizing::new(inner.encode_to_vec());
        let encrypted = lock(&key, &context, &bytes)?;
        Ok(Envelope {
            version: 1,
            kem: ct.to_vec(),
            encrypted,
        }
        .encode_to_vec())
    }
    pub fn open(&self, topic: &str, wire: &[u8]) -> Result<(Public, Zeroizing<Vec<u8>>)> {
        self.exchange.open(topic, wire)
    }
}
fn associated(topic: &str, recipient: &[u8], ciphertext: &[u8]) -> Vec<u8> {
    [SUITE, recipient, ciphertext, topic.as_bytes()].concat()
}
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Exchange {
    seed: Key,
}
impl Exchange {
    pub fn ephemeral() -> Self {
        Self::from_key(Zeroizing::new(random()))
    }
    pub fn from_key(seed: Key) -> Self {
        Self { seed }
    }
    fn private(&self) -> x_wing::DecapsulationKeyRejectNonContrib {
        (*self.seed).into()
    }
    pub fn public(&self) -> Vec<u8> {
        self.private().encapsulation_key().to_bytes().to_vec()
    }
    pub fn open(&self, topic: &str, wire: &[u8]) -> Result<(Public, Zeroizing<Vec<u8>>)> {
        ensure!(wire.len() <= 8 * 1024 * 1024, "oversized message");
        let packet = Envelope::decode(wire)?;
        ensure!(
            packet.version == 1 && packet.encode_to_vec() == wire,
            "unrecognized envelope"
        );
        let ciphertext = x_wing::Ciphertext::try_from(packet.kem.as_slice())
            .map_err(|_| anyhow::anyhow!("invalid encapsulation"))?;
        let sk = self.private();
        let mut shared = sk
            .try_decapsulate(&ciphertext)
            .map_err(|_| anyhow::anyhow!("rejected encapsulation"))?;
        let aad = associated(topic, &sk.encapsulation_key().to_bytes(), &packet.kem);
        let key = derive(&shared, &aad);
        shared.zeroize();
        let raw = unlock(&key, &aad, &packet.encrypted)?;
        let mut inner = SignedPayload::decode(raw.as_slice())?;
        ensure!(
            Zeroizing::new(inner.encode_to_vec()).as_slice() == raw.as_slice(),
            "noncanonical signature envelope"
        );
        let sender = inner.sender.take().context("no sender")?;
        let data = Zeroizing::new(std::mem::take(&mut inner.data));
        sender.verify(
            &fingerprint(&aad),
            &data,
            &inner.signature.take().context("unsigned payload")?,
        )?;
        Ok((sender, data))
    }
}
#[derive(Clone, PartialEq, Message)]
struct Envelope {
    #[prost(uint32, tag = "1")]
    version: u32,
    #[prost(bytes = "vec", tag = "2")]
    kem: Vec<u8>,
    #[prost(bytes = "vec", tag = "3")]
    encrypted: Vec<u8>,
}
#[derive(Clone, PartialEq, Message)]
#[prost(skip_debug)]
struct SignedPayload {
    #[prost(message, optional, tag = "1")]
    sender: Option<Public>,
    #[prost(bytes = "vec", tag = "2")]
    data: Vec<u8>,
    #[prost(message, optional, tag = "3")]
    signature: Option<DualSignature>,
}
impl Drop for SignedPayload {
    fn drop(&mut self) {
        self.data.zeroize();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_algorithms_are_required() {
        let alice = Device::from_seed(&random());
        let data = b"one synthetic decision";
        let sig = alice.sign("decision", data);
        let key = alice.public();
        key.verify("decision", data, &sig).unwrap();
        for mut bad in [sig.clone(), sig.clone()].into_iter().enumerate() {
            if bad.0 == 0 {
                bad.1.pq.clear()
            } else {
                bad.1.ed.clear()
            }
            assert!(key.verify("decision", data, &bad.1).is_err());
        }
        assert!(key.verify("grant", data, &sig).is_err());
        assert!(key.verify("decision", b"changed", &sig).is_err());
    }
    #[test]
    fn hybrid_envelope_binds_topic_and_target() -> Result<()> {
        let alice = Device::from_seed(&random());
        let bob = Exchange::ephemeral();
        let raw = b"Synthetic material 92317";
        let msg = alice.seal(&bob.public(), "reply:1", raw)?;
        assert!(!msg.windows(raw.len()).any(|s| s == raw));
        let (verified, clear) = bob.open("reply:1", &msg)?;
        assert!(verified == *alice.public());
        assert_eq!(*clear, raw);
        assert!(alice.open("reply:1", &msg).is_err());
        assert!(bob.open("reply:2", &msg).is_err());
        for i in [0, 5, 950, msg.len() - 1] {
            let mut corrupt = msg.clone();
            corrupt[i] ^= 1;
            assert!(bob.open("reply:1", &corrupt).is_err());
        }
        Ok(())
    }
}
