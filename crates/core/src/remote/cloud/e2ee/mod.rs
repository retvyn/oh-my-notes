pub mod account;
pub mod keys;
pub mod log;
pub mod pair;
pub mod recovery;
pub mod vault;
pub mod xwing;

#[cfg(test)]
mod tests;

use zeroize::Zeroizing;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn fail<T>(why: &str) -> Result<T> { Err(Error(why.into())) }

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system's random generator");
    b
}

pub type Secret = Zeroizing<[u8; 32]>;

pub fn secret() -> Secret { Zeroizing::new(random::<32>()) }

pub(crate) struct Os;
impl rand_core::RngCore for Os {
    fn next_u32(&mut self) -> u32 { u32::from_le_bytes(random()) }
    fn next_u64(&mut self) -> u64 { u64::from_le_bytes(random()) }
    fn fill_bytes(&mut self, d: &mut [u8]) { getrandom::fill(d).expect("the system's random generator") }
    fn try_fill_bytes(&mut self, d: &mut [u8]) -> std::result::Result<(), rand_core::Error> { self.fill_bytes(d); Ok(()) }
}
impl rand_core::CryptoRng for Os {}

pub(crate) fn hkdf<const N: usize>(ikm: &[u8], salt: &[u8], info: &[u8]) -> Zeroizing<[u8; N]> {
    let mut out = Zeroizing::new([0u8; N]);
    hkdf::Hkdf::<sha2::Sha256>::new(Some(salt), ikm).expand(info, &mut *out).expect("an HKDF length");
    out
}

pub fn seal(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::{Aead, Payload}};
    let nonce = random::<24>();
    let ct = XChaCha20Poly1305::new(key.into()).encrypt((&nonce).into(), Payload { msg: plain, aad }).expect("XChaCha20-Poly1305 seals");
    let mut out = Vec::with_capacity(24 + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

pub fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::{Aead, Payload}};
    if sealed.len() < 24 + 16 { return fail("too short to be sealed") }
    let (nonce, ct) = sealed.split_at(24);
    XChaCha20Poly1305::new(key.into()).decrypt(nonce.into(), Payload { msg: ct, aad }).map(Zeroizing::new).map_err(|_| Error("doesn't open: changed, or another key".into()))
}

pub(crate) fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

pub(crate) fn unhex(s: &str) -> Result<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) { return fail("bad hex") }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| Error("bad hex".into()))).collect()
}

#[cfg(test)]
mod unhex_tests {
    use super::unhex;

    #[test]
    fn unhex_rejects_non_ascii_without_panicking() {
        assert!(unhex("你好").is_err());
        assert!(unhex("aé").is_err());
        assert_eq!(unhex("deadbeef").unwrap(), vec![0xde, 0xad, 0xbe, 0xef]);
    }
}

pub(crate) mod b64 {
    use base64::{Engine, engine::general_purpose::STANDARD};
    pub fn enc(b: &[u8]) -> String { STANDARD.encode(b) }
    pub fn dec(s: &str) -> super::Result<Vec<u8>> { STANDARD.decode(s).map_err(|_| super::Error("bad base64".into())) }
    pub mod serde_bytes {
        use serde::{Deserialize, Deserializer, Serializer};
        pub fn serialize<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&super::enc(b)) }
        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
            super::dec(&String::deserialize(d)?).map_err(serde::de::Error::custom)
        }
    }
}
