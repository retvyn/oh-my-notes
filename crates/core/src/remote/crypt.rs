use super::storage_sync::{RemoteBackend, RemoteObject, hex_lower};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use zeroize::Zeroizing;

const MAX_KDF_CACHE: usize = 64;
static KDF_CACHE: LazyLock<Mutex<HashMap<[u8; 32], DerivedKeys>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn kdf_cache_key(passphrase: &str, salt: &[u8], params: KdfParams) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"omn-e2ee-v1-kdf-cache\0");
    h.update((passphrase.len() as u64).to_le_bytes());
    h.update(passphrase.as_bytes());
    h.update((salt.len() as u64).to_le_bytes());
    h.update(salt);
    h.update(params.m_kib.to_le_bytes());
    h.update(params.t_cost.to_le_bytes());
    h.update(params.p_cost.to_le_bytes());
    h.finalize().into()
}

fn is_not_found_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("http 404")
        || lower.contains("not_found")
        || lower.contains("not found")
        || lower.contains("nosuchkey")
        || lower.contains("itemnotfound")
        || lower.contains("missing ")
}

pub const CRYPT_HEADER_KEY: &str = ".omn-crypt.json";
const CONTENT_MAGIC: &[u8; 6] = b"OMNE1\0";
const PATH_AAD_PREFIX: &[u8; 6] = b"OMNP1\0";
const BUNDLE_FORMAT: &str = "ohmynote-sync-config-encrypted";
const BUNDLE_AAD: &[u8] = b"OMNB1\0ohmynote-sync-config";
const SEG_PREFIX: &str = "e_";
const DEFAULT_CHUNK_SIZE: u32 = 64 * 1024;
const MAX_ENCODED_SEG_LEN: usize = 255;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self { m_kib: 65_536, t_cost: 3, p_cost: 1 }
    }
}

impl KdfParams {
    #[cfg(test)]
    pub fn fast_for_test() -> Self {
        Self { m_kib: 8 * 1024, t_cost: 1, p_cost: 1 }
    }

    fn validate(&self) -> Result<(), String> {
        let min_m = if cfg!(test) { 1024 } else { 16 * 1024 };
        let min_t = if cfg!(test) { 1 } else { 2 };
        if self.m_kib < min_m || self.t_cost < min_t || self.p_cost == 0 || self.p_cost > 16 {
            return Err("encryption KDF parameters out of allowed bounds".to_string());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CryptHeader {
    v: u32,
    alg: String,
    kdf: String,
    m: u32,
    t: u32,
    p: u32,
    salt: String,
    encrypt_filenames: bool,
    check: String,
}

#[derive(Clone)]
struct DerivedKeys {
    content: Zeroizing<[u8; 32]>,
    name: Zeroizing<[u8; 32]>,
    check_hex: String,
    encrypt_filenames: bool,
}

impl DerivedKeys {
    fn derive(passphrase: &str, salt: &[u8], params: KdfParams, encrypt_filenames: bool) -> Result<Self, String> {
        if passphrase.is_empty() {
            return Err("encryption passphrase must not be empty".to_string());
        }
        if salt.len() < 16 {
            return Err("encryption salt is too short".to_string());
        }
        params.validate()?;
        let cache_key = kdf_cache_key(passphrase, salt, params);
        if let Some(cached) = KDF_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(&cache_key).cloned() {
            return Ok(Self { encrypt_filenames, ..cached });
        }
        let ap = argon2::Params::new(params.m_kib, params.t_cost, params.p_cost, Some(32))
            .map_err(|e| format!("invalid Argon2id params: {e}"))?;
        let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, ap);
        let mut master = Zeroizing::new([0u8; 32]);
        a.hash_password_into(passphrase.as_bytes(), salt, &mut *master)
            .map_err(|e| format!("Argon2id derivation failed: {e}"))?;
        let hk = Hkdf::<Sha256>::new(Some(salt), &*master);
        let mut content = Zeroizing::new([0u8; 32]);
        let mut name = Zeroizing::new([0u8; 32]);
        let mut check_key = Zeroizing::new([0u8; 32]);
        hk.expand(b"ohmynote/storage-e2ee/v1/content", &mut *content)
            .map_err(|_| "HKDF content key expand failed".to_string())?;
        hk.expand(b"ohmynote/storage-e2ee/v1/name", &mut *name)
            .map_err(|_| "HKDF name key expand failed".to_string())?;
        hk.expand(b"ohmynote/storage-e2ee/v1/check", &mut *check_key)
            .map_err(|_| "HKDF check key expand failed".to_string())?;
        let mut mac = <HmacSha256 as Mac>::new_from_slice(&*check_key).expect("HMAC key");
        mac.update(b"omn-e2ee-v1-check");
        let check_hex = hex_lower(&mac.finalize().into_bytes());
        let derived = Self { content, name, check_hex, encrypt_filenames };
        {
            let mut cache = KDF_CACHE.lock().unwrap_or_else(|e| e.into_inner());
            if cache.len() >= MAX_KDF_CACHE {
                cache.clear();
            }
            cache.insert(cache_key, derived.clone());
        }
        Ok(derived)
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() { return false; }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| format!("random bytes failed: {e}"))?;
    Ok(buf)
}

fn chunk_nonce(base: &[u8; 24], index: u64) -> [u8; 24] {
    let mut out = *base;
    let idx = index.to_le_bytes();
    for i in 0..8 {
        out[16 + i] ^= idx[i];
    }
    out
}

fn chunk_aad(rel_path: &str, index: u64, is_final: bool) -> Vec<u8> {
    let mut aad = Vec::with_capacity(CONTENT_MAGIC.len() + rel_path.len() + 9);
    aad.extend_from_slice(CONTENT_MAGIC);
    aad.extend_from_slice(rel_path.as_bytes());
    aad.extend_from_slice(&index.to_le_bytes());
    aad.push(u8::from(is_final));
    aad
}

fn encrypt_content_with_chunk(key: &[u8; 32], rel_path: &str, plain: &[u8], chunk_size: u32) -> Result<Vec<u8>, String> {
    let cs = chunk_size.max(1024) as usize;
    let base_nonce = random_bytes::<24>()?;
    let cipher = XChaCha20Poly1305::new(key.into());
    let total_chunks = if plain.is_empty() { 1 } else { plain.len().div_ceil(cs) };
    let mut out = Vec::with_capacity(CONTENT_MAGIC.len() + 4 + 24 + plain.len() + total_chunks * 20);
    out.extend_from_slice(CONTENT_MAGIC);
    out.extend_from_slice(&(cs as u32).to_be_bytes());
    out.extend_from_slice(&base_nonce);
    for idx in 0..total_chunks {
        let start = idx * cs;
        let end = (start + cs).min(plain.len());
        let slice = if plain.is_empty() { &[][..] } else { &plain[start..end] };
        let is_final = idx + 1 == total_chunks;
        let nonce = chunk_nonce(&base_nonce, idx as u64);
        let aad = chunk_aad(rel_path, idx as u64, is_final);
        let ct = cipher
            .encrypt((&nonce).into(), Payload { msg: slice, aad: &aad })
            .map_err(|_| format!("encrypt content failed for '{rel_path}'"))?;
        let len = u32::try_from(ct.len()).map_err(|_| "encrypted chunk exceeds u32 length".to_string())?;
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&ct);
    }
    Ok(out)
}

fn decrypt_content(key: &[u8; 32], rel_path: &str, sealed: &[u8]) -> Result<Vec<u8>, String> {
    let header_len = CONTENT_MAGIC.len() + 4 + 24;
    if sealed.len() < header_len || &sealed[..CONTENT_MAGIC.len()] != CONTENT_MAGIC {
        return Err(format!("invalid encrypted file header for '{rel_path}'"));
    }
    let _chunk_size = u32::from_be_bytes(sealed[6..10].try_into().expect("4 bytes"));
    let base_nonce: [u8; 24] = sealed[10..34].try_into().expect("24 bytes");
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut pos = header_len;
    let mut idx = 0u64;
    let mut plain = Vec::with_capacity(sealed.len().saturating_sub(header_len));
    while pos < sealed.len() {
        if pos + 4 > sealed.len() {
            return Err(format!("truncated encrypted frame length for '{rel_path}'"));
        }
        let ct_len = u32::from_be_bytes(sealed[pos..pos + 4].try_into().expect("4 bytes")) as usize;
        pos += 4;
        if ct_len < 16 || pos + ct_len > sealed.len() {
            return Err(format!("truncated encrypted frame for '{rel_path}'"));
        }
        let ct = &sealed[pos..pos + ct_len];
        pos += ct_len;
        let is_final = pos == sealed.len();
        let nonce = chunk_nonce(&base_nonce, idx);
        let aad = chunk_aad(rel_path, idx, is_final);
        let chunk = cipher
            .decrypt((&nonce).into(), Payload { msg: ct, aad: &aad })
            .map_err(|_| format!("decryption failed for '{rel_path}': wrong passphrase or tampered data"))?;
        plain.extend_from_slice(&chunk);
        idx += 1;
    }
    if idx == 0 {
        return Err(format!("empty encrypted payload for '{rel_path}'"));
    }
    Ok(plain)
}

fn seg_siv_nonce(name_key: &[u8; 32], parent: &str, seg: &str) -> [u8; 24] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(name_key).expect("HMAC key");
    mac.update(b"seg\0");
    mac.update(&(parent.len() as u64).to_le_bytes());
    mac.update(parent.as_bytes());
    mac.update(&(seg.len() as u64).to_le_bytes());
    mac.update(seg.as_bytes());
    let digest = mac.finalize().into_bytes();
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&digest[..24]);
    nonce
}

fn seg_aad(parent: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(PATH_AAD_PREFIX.len() + parent.len());
    aad.extend_from_slice(PATH_AAD_PREFIX);
    aad.extend_from_slice(parent.as_bytes());
    aad
}

fn encrypt_rel_path(name_key: &[u8; 32], rel_path: &str) -> Result<String, String> {
    let clean = rel_path.trim_start_matches('/');
    if clean.is_empty() {
        return Err("path must not be empty".to_string());
    }
    let cipher = XChaCha20Poly1305::new(name_key.into());
    let mut parent = String::new();
    let mut encoded_segs = Vec::new();
    for seg in clean.split('/') {
        let nonce = seg_siv_nonce(name_key, &parent, seg);
        let aad = seg_aad(&parent);
        let ct = cipher
            .encrypt((&nonce).into(), Payload { msg: seg.as_bytes(), aad: &aad })
            .map_err(|_| format!("encrypt path segment failed for '{rel_path}'"))?;
        let mut raw = Vec::with_capacity(24 + ct.len());
        raw.extend_from_slice(&nonce);
        raw.extend_from_slice(&ct);
        let enc = format!("{SEG_PREFIX}{}", URL_SAFE_NO_PAD.encode(&raw));
        if enc.len() > MAX_ENCODED_SEG_LEN {
            return Err(format!("filename segment too long for encrypted sync: '{seg}'"));
        }
        encoded_segs.push(enc);
        if !parent.is_empty() { parent.push('/'); }
        parent.push_str(seg);
    }
    Ok(encoded_segs.join("/"))
}

fn decrypt_rel_path(name_key: &[u8; 32], enc_path: &str) -> Result<String, String> {
    let clean = enc_path.trim_start_matches('/');
    if clean.is_empty() {
        return Err("encrypted path must not be empty".to_string());
    }
    let cipher = XChaCha20Poly1305::new(name_key.into());
    let mut parent = String::new();
    for seg in clean.split('/') {
        let Some(b64) = seg.strip_prefix(SEG_PREFIX) else {
            return Err(format!("unencrypted path segment '{seg}'"));
        };
        let raw = URL_SAFE_NO_PAD
            .decode(b64)
            .map_err(|_| format!("invalid base64 path segment '{seg}'"))?;
        if raw.len() < 24 + 16 {
            return Err(format!("truncated encrypted path segment '{seg}'"));
        }
        let (nonce, ct) = raw.split_at(24);
        let aad = seg_aad(&parent);
        let plain_bytes = cipher
            .decrypt(nonce.into(), Payload { msg: ct, aad: &aad })
            .map_err(|_| "failed to decrypt remote filename: wrong passphrase or tampered path".to_string())?;
        let plain_seg = String::from_utf8(plain_bytes)
            .map_err(|_| "decrypted filename is not valid UTF-8".to_string())?;
        let expected_nonce = seg_siv_nonce(name_key, &parent, &plain_seg);
        if !ct_eq(nonce, &expected_nonce) {
            return Err("decrypted filename SIV mismatch".to_string());
        }
        if !parent.is_empty() { parent.push('/'); }
        parent.push_str(&plain_seg);
    }
    Ok(parent)
}

pub struct EncryptedBackend<B: RemoteBackend> {
    inner: B,
    passphrase: Zeroizing<String>,
    encrypt_filenames: bool,
    kdf_params: KdfParams,
    keys: Mutex<Option<DerivedKeys>>,
}

impl<B: RemoteBackend> EncryptedBackend<B> {
    pub fn new(inner: B, passphrase: impl Into<String>, encrypt_filenames: bool) -> Result<Self, String> {
        Self::with_params(inner, passphrase, encrypt_filenames, KdfParams::default())
    }

    pub fn with_params(inner: B, passphrase: impl Into<String>, encrypt_filenames: bool, kdf_params: KdfParams) -> Result<Self, String> {
        let pass = passphrase.into();
        if pass.is_empty() {
            return Err("encryption passphrase must not be empty".to_string());
        }
        kdf_params.validate()?;
        Ok(Self {
            inner,
            passphrase: Zeroizing::new(pass),
            encrypt_filenames,
            kdf_params,
            keys: Mutex::new(None),
        })
    }

    pub fn inner(&self) -> &B {
        &self.inner
    }

    fn verify_header(&self, header_bytes: &[u8]) -> Result<DerivedKeys, String> {
        let h: CryptHeader = serde_json::from_slice(header_bytes)
            .map_err(|e| format!("invalid remote encryption header {CRYPT_HEADER_KEY}: {e}"))?;
        if h.v != 1 || h.alg != "omn-e2ee-v1" || h.kdf != "argon2id" {
            return Err(format!("unsupported remote encryption format: v={} alg={} kdf={}", h.v, h.alg, h.kdf));
        }
        if h.encrypt_filenames != self.encrypt_filenames {
            return Err(format!(
                "encryption mismatch: remote encrypt_filenames={} differs from local setting {}",
                h.encrypt_filenames, self.encrypt_filenames
            ));
        }
        let salt = URL_SAFE_NO_PAD
            .decode(&h.salt)
            .map_err(|_| format!("corrupted salt in {CRYPT_HEADER_KEY}"))?;
        let params = KdfParams { m_kib: h.m, t_cost: h.t, p_cost: h.p };
        let derived = DerivedKeys::derive(&self.passphrase, &salt, params, h.encrypt_filenames)?;
        if !ct_eq(derived.check_hex.as_bytes(), h.check.as_bytes()) {
            return Err("encryption mismatch: wrong passphrase for this remote vault".to_string());
        }
        Ok(derived)
    }

    fn ensure_keys(&self, allow_init: bool) -> Result<DerivedKeys, String> {
        if let Some(k) = self.keys.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Ok(k);
        }
        match self.inner.get_object(CRYPT_HEADER_KEY) {
            Ok(bytes) => {
                let derived = self.verify_header(&bytes)?;
                *self.keys.lock().unwrap_or_else(|e| e.into_inner()) = Some(derived.clone());
                return Ok(derived);
            }
            Err(e) if !is_not_found_error(&e) => return Err(e),
            Err(_) => {}
        }
        let objects = self.inner.list_objects()?;
        let has_header = objects.iter().any(|o| o.key.trim_start_matches('/') == CRYPT_HEADER_KEY);
        let derived = if has_header {
            let bytes = self.inner.get_object(CRYPT_HEADER_KEY)?;
            self.verify_header(&bytes)?
        } else {
            let non_header = objects.iter().any(|o| o.key.trim_start_matches('/') != CRYPT_HEADER_KEY);
            if non_header {
                return Err(format!(
                    "encryption mismatch: remote already contains unencrypted files without {CRYPT_HEADER_KEY}"
                ));
            }
            let salt = random_bytes::<16>()?;
            let derived = DerivedKeys::derive(&self.passphrase, &salt, self.kdf_params, self.encrypt_filenames)?;
            if allow_init {
                let header = CryptHeader {
                    v: 1,
                    alg: "omn-e2ee-v1".to_string(),
                    kdf: "argon2id".to_string(),
                    m: self.kdf_params.m_kib,
                    t: self.kdf_params.t_cost,
                    p: self.kdf_params.p_cost,
                    salt: URL_SAFE_NO_PAD.encode(salt),
                    encrypt_filenames: self.encrypt_filenames,
                    check: derived.check_hex.clone(),
                };
                let bytes = serde_json::to_vec_pretty(&header)
                    .map_err(|e| format!("serialize encryption header: {e}"))?;
                self.inner.put_object(CRYPT_HEADER_KEY, &bytes)?;
                let canonical_bytes = self.inner.get_object(CRYPT_HEADER_KEY)?;
                self.verify_header(&canonical_bytes)?
            } else {
                derived
            }
        };
        if allow_init || has_header {
            *self.keys.lock().unwrap_or_else(|e| e.into_inner()) = Some(derived.clone());
        }
        Ok(derived)
    }

    fn remote_key_for(&self, keys: &DerivedKeys, rel_path: &str) -> Result<String, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean == CRYPT_HEADER_KEY {
            return Err(format!("reserved encryption header path: {CRYPT_HEADER_KEY}"));
        }
        if keys.encrypt_filenames {
            encrypt_rel_path(&keys.name, clean)
        } else {
            Ok(clean.to_string())
        }
    }
}

fn looks_like_encrypted_seg(seg: &str) -> bool {
    let Some(b64) = seg.strip_prefix(SEG_PREFIX) else {
        return false;
    };
    b64.len() >= 55
        && b64.len() <= MAX_ENCODED_SEG_LEN - SEG_PREFIX.len()
        && b64.len() % 4 != 1
        && b64.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl<B: RemoteBackend> RemoteBackend for EncryptedBackend<B> {
    fn test_connection(&self) -> Result<(), String> {
        self.inner.test_connection()?;
        let _ = self.ensure_keys(false)?;
        Ok(())
    }

    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        let keys = self.ensure_keys(true)?;
        let raw = self.inner.list_objects()?;
        let mut out = Vec::with_capacity(raw.len());
        for obj in raw {
            let k = obj.key.trim_start_matches('/');
            if k == CRYPT_HEADER_KEY { continue; }
            let plain_key = if keys.encrypt_filenames {
                match decrypt_rel_path(&keys.name, k) {
                    Ok(p) => p,
                    Err(e) if k.split('/').all(looks_like_encrypted_seg) => {
                        return Err(format!("encrypted filename list failed for '{k}': {e}"));
                    }
                    Err(_) => continue,
                }
            } else {
                k.to_string()
            };
            out.push(RemoteObject {
                key: plain_key,
                etag: obj.etag,
                size: obj.size,
                mtime_ms: obj.mtime_ms,
            });
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(out)
    }

    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let keys = self.ensure_keys(true)?;
        let clean = rel_path.trim_start_matches('/');
        let remote_key = self.remote_key_for(&keys, clean)?;
        let sealed = self.inner.get_object(&remote_key)?;
        decrypt_content(&keys.content, clean, &sealed)
    }

    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
    }

    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let keys = self.ensure_keys(true)?;
        let clean = rel_path.trim_start_matches('/');
        let remote_key = self.remote_key_for(&keys, clean)?;
        let sealed = encrypt_content_with_chunk(&keys.content, clean, bytes, DEFAULT_CHUNK_SIZE)?;
        self.inner.put_object_with_mtime(&remote_key, &sealed, mtime_ms)
    }

    fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        let keys = self.ensure_keys(true)?;
        let clean = rel_path.trim_start_matches('/');
        let remote_key = self.remote_key_for(&keys, clean)?;
        self.inner.delete_object(&remote_key)
    }

    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        let keys = self.ensure_keys(true)?;
        let clean = rel_path.trim_start_matches('/');
        let remote_key = self.remote_key_for(&keys, clean)?;
        self.inner.head_mtime(&remote_key)
    }

    fn remote_content_matches(&self, _obj: &RemoteObject, _local_bytes: &[u8], _local_sha256: &str) -> Option<bool> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SealedBundle {
    format: String,
    v: u32,
    m: u32,
    t: u32,
    p: u32,
    salt: String,
    nonce: String,
    ciphertext: String,
}

pub fn seal_bundle(passphrase: &str, plain: &[u8]) -> Result<String, String> {
    let params = if cfg!(test) { KdfParams { m_kib: 8 * 1024, t_cost: 1, p_cost: 1 } } else { KdfParams::default() };
    seal_bundle_with_params(passphrase, plain, params)
}

fn seal_bundle_with_params(passphrase: &str, plain: &[u8], params: KdfParams) -> Result<String, String> {
    let salt = random_bytes::<16>()?;
    let derived = DerivedKeys::derive(passphrase, &salt, params, false)?;
    let nonce = random_bytes::<24>()?;
    let cipher = XChaCha20Poly1305::new((&*derived.content).into());
    let ct = cipher
        .encrypt((&nonce).into(), Payload { msg: plain, aad: BUNDLE_AAD })
        .map_err(|_| "failed to encrypt settings bundle".to_string())?;
    let env = SealedBundle {
        format: BUNDLE_FORMAT.to_string(),
        v: 1,
        m: params.m_kib,
        t: params.t_cost,
        p: params.p_cost,
        salt: URL_SAFE_NO_PAD.encode(salt),
        nonce: URL_SAFE_NO_PAD.encode(nonce),
        ciphertext: URL_SAFE_NO_PAD.encode(ct),
    };
    serde_json::to_string_pretty(&env).map_err(|e| format!("serialize encrypted bundle: {e}"))
}

pub fn is_sealed_bundle(raw: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("format")?.as_str().map(|s| s == BUNDLE_FORMAT))
        .unwrap_or(false)
}

pub fn open_bundle(passphrase: &str, envelope_json: &str) -> Result<Vec<u8>, String> {
    let env: SealedBundle = serde_json::from_str(envelope_json)
        .map_err(|e| format!("invalid encrypted bundle envelope: {e}"))?;
    if env.format != BUNDLE_FORMAT || env.v != 1 {
        return Err("unsupported encrypted settings bundle version".to_string());
    }
    let salt = URL_SAFE_NO_PAD.decode(&env.salt).map_err(|_| "invalid bundle salt".to_string())?;
    let nonce_vec = URL_SAFE_NO_PAD.decode(&env.nonce).map_err(|_| "invalid bundle nonce".to_string())?;
    let nonce: [u8; 24] = nonce_vec.as_slice().try_into().map_err(|_| "invalid bundle nonce length".to_string())?;
    let ct = URL_SAFE_NO_PAD.decode(&env.ciphertext).map_err(|_| "invalid bundle ciphertext".to_string())?;
    let params = KdfParams { m_kib: env.m, t_cost: env.t, p_cost: env.p };
    let derived = DerivedKeys::derive(passphrase, &salt, params, false)?;
    let cipher = XChaCha20Poly1305::new((&*derived.content).into());
    cipher
        .decrypt((&nonce).into(), Payload { msg: &ct, aad: BUNDLE_AAD })
        .map_err(|_| "could not decrypt settings bundle: wrong passphrase or corrupted data".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct MemBackend {
        files: Arc<Mutex<BTreeMap<String, (Vec<u8>, Option<u64>, u64)>>>,
        ver: Arc<Mutex<u64>>,
    }

    impl RemoteBackend for MemBackend {
        fn test_connection(&self) -> Result<(), String> { Ok(()) }
        fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
            Ok(self
                .files
                .lock()
                .unwrap()
                .iter()
                .map(|(k, (b, m, v))| RemoteObject {
                    key: k.clone(),
                    etag: format!("e-{v}"),
                    size: b.len() as u64,
                    mtime_ms: *m,
                })
                .collect())
        }
        fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
            self.files.lock().unwrap().get(rel_path).map(|(b, _, _)| b.clone()).ok_or_else(|| format!("missing {rel_path}"))
        }
        fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
            self.put_object_with_mtime(rel_path, bytes, None)
        }
        fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
            let mut v = self.ver.lock().unwrap();
            *v += 1;
            let ver = *v;
            self.files.lock().unwrap().insert(rel_path.to_string(), (bytes.to_vec(), mtime_ms, ver));
            Ok(Some(format!("e-{ver}")))
        }
        fn delete_object(&self, rel_path: &str) -> Result<(), String> {
            self.files.lock().unwrap().remove(rel_path);
            Ok(())
        }
        fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
            Ok(self.files.lock().unwrap().get(rel_path).and_then(|(_, m, _)| *m))
        }
    }

    #[test]
    fn round_trip_content_empty_small_and_multichunk() {
        let key = [0x42u8; 32];
        for data in [vec![], b"hello world".to_vec(), vec![0xAB; 200_000]] {
            let sealed = encrypt_content_with_chunk(&key, "notes/中文.md", &data, 4096).unwrap();
            assert_ne!(sealed, data);
            let opened = decrypt_content(&key, "notes/中文.md", &sealed).unwrap();
            assert_eq!(opened, data);
            assert!(decrypt_content(&key, "notes/other.md", &sealed).is_err());
            let mut tampered = sealed.clone();
            let last = tampered.len() - 1;
            tampered[last] ^= 1;
            assert!(decrypt_content(&key, "notes/中文.md", &tampered).is_err());
        }
    }

    #[test]
    fn path_encryption_preserves_hierarchy_and_context_binds_parent() {
        let key = [0x11u8; 32];
        let a = encrypt_rel_path(&key, "folder/中文 笔记.md").unwrap();
        let b = encrypt_rel_path(&key, "folder/中文 笔记.md").unwrap();
        let c = encrypt_rel_path(&key, "other/中文 笔记.md").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.split('/').count(), 2);
        assert_ne!(a.split('/').nth(1), c.split('/').nth(1));
        assert!(!a.contains("中文"));
        assert_eq!(decrypt_rel_path(&key, &a).unwrap(), "folder/中文 笔记.md");
        assert_eq!(decrypt_rel_path(&key, &c).unwrap(), "other/中文 笔记.md");
    }

    #[test]
    fn encrypted_backend_lifecycle_wrong_passphrase_and_unencrypted_guard() {
        let raw = MemBackend::default();
        let enc_a = EncryptedBackend::with_params(raw.clone(), "correct-horse-battery", true, KdfParams::fast_for_test()).unwrap();
        enc_a.test_connection().unwrap();
        assert!(raw.files.lock().unwrap().is_empty());

        enc_a.put_object_with_mtime("工作/周报.md", b"secret body", Some(1_700_000_000_123)).unwrap();
        let raw_keys: Vec<String> = raw.files.lock().unwrap().keys().cloned().collect();
        assert!(raw_keys.contains(&CRYPT_HEADER_KEY.to_string()));
        assert!(!raw_keys.iter().any(|k| k.contains("周报")));
        assert_eq!(enc_a.head_mtime("工作/周报.md").unwrap(), Some(1_700_000_000_123));

        let enc_b = EncryptedBackend::with_params(raw.clone(), "correct-horse-battery", true, KdfParams::fast_for_test()).unwrap();
        let listed = enc_b.list_objects().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "工作/周报.md");
        assert_eq!(listed[0].mtime_ms, Some(1_700_000_000_123));
        assert_eq!(enc_b.get_object("工作/周报.md").unwrap(), b"secret body");

        let wrong_pass = EncryptedBackend::with_params(raw.clone(), "wrong-passphrase", true, KdfParams::fast_for_test()).unwrap();
        assert!(wrong_pass.list_objects().unwrap_err().contains("wrong passphrase"));

        let wrong_mode = EncryptedBackend::with_params(raw.clone(), "correct-horse-battery", false, KdfParams::fast_for_test()).unwrap();
        assert!(wrong_mode.list_objects().unwrap_err().contains("encrypt_filenames"));

        enc_b.delete_object("工作/周报.md").unwrap();
        assert!(enc_a.list_objects().unwrap().is_empty());

        let dirty = MemBackend::default();
        dirty.put_object("plain.md", b"already here").unwrap();
        let guarded = EncryptedBackend::with_params(dirty, "some-passphrase", true, KdfParams::fast_for_test()).unwrap();
        assert!(guarded.list_objects().unwrap_err().contains("unencrypted"));
    }

    #[test]
    fn settings_bundle_seal_and_open() {
        let payload = br#"{"format":"ohmynote-sync-config","version":1}"#;
        let sealed = seal_bundle("bundle-pass-123", payload).unwrap();
        assert!(is_sealed_bundle(&sealed));
        assert!(!sealed.contains("ohmynote-sync-config\""));
        assert_eq!(open_bundle("bundle-pass-123", &sealed).unwrap(), payload);
        assert!(open_bundle("wrong-pass", &sealed).is_err());
    }

    #[test]
    fn ensure_keys_fetches_header_directly_caches_kdf_and_adopts_canonical_manifest() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[derive(Clone)]
        struct CountingRaceBackend {
            inner: MemBackend,
            list_calls: Arc<AtomicUsize>,
            override_header: Arc<Mutex<Option<Vec<u8>>>>,
        }

        impl RemoteBackend for CountingRaceBackend {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
                self.list_calls.fetch_add(1, Ordering::SeqCst);
                self.inner.list_objects()
            }
            fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel_path) }
            fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                if rel_path == CRYPT_HEADER_KEY
                    && let Some(winner) = self.override_header.lock().unwrap().take()
                {
                    return self.inner.put_object(rel_path, &winner);
                }
                self.inner.put_object(rel_path, bytes)
            }
            fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                if rel_path == CRYPT_HEADER_KEY
                    && let Some(winner) = self.override_header.lock().unwrap().take()
                {
                    return self.inner.put_object_with_mtime(rel_path, &winner, mtime_ms);
                }
                self.inner.put_object_with_mtime(rel_path, bytes, mtime_ms)
            }
            fn delete_object(&self, rel_path: &str) -> Result<(), String> { self.inner.delete_object(rel_path) }
            fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { self.inner.head_mtime(rel_path) }
        }

        let winner_raw = MemBackend::default();
        let winner_enc = EncryptedBackend::with_params(winner_raw.clone(), "race-pass", true, KdfParams::fast_for_test()).unwrap();
        winner_enc.put_object("seed.md", b"winner").unwrap();
        let winner_header = winner_raw.get_object(CRYPT_HEADER_KEY).unwrap();

        let shared = CountingRaceBackend {
            inner: MemBackend::default(),
            list_calls: Arc::new(AtomicUsize::new(0)),
            override_header: Arc::new(Mutex::new(Some(winner_header.clone()))),
        };
        let dev_a = EncryptedBackend::with_params(shared.clone(), "race-pass", true, KdfParams::fast_for_test()).unwrap();
        dev_a.put_object("a.md", b"from a").unwrap();
        assert_eq!(shared.inner.get_object(CRYPT_HEADER_KEY).unwrap(), winner_header);

        let dev_b = EncryptedBackend::with_params(shared.clone(), "race-pass", true, KdfParams::fast_for_test()).unwrap();
        shared.list_calls.store(0, Ordering::SeqCst);
        let listed = dev_b.list_objects().unwrap();
        assert_eq!(shared.list_calls.load(Ordering::SeqCst), 1);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "a.md");
        assert_eq!(dev_b.get_object("a.md").unwrap(), b"from a");
    }

    #[test]
    fn list_objects_ignores_ordinary_e_prefixed_files_but_rejects_corrupted_encrypted_segments() {
        let raw = MemBackend::default();
        let enc = EncryptedBackend::with_params(raw.clone(), "list-pass", true, KdfParams::fast_for_test()).unwrap();
        enc.put_object("real.md", b"secret").unwrap();
        raw.put_object("e_book.pdf", b"ordinary user file").unwrap();
        raw.put_object("e_notes.md", b"plain note").unwrap();
        let listed = enc.list_objects().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "real.md");

        let fake_enc_seg = format!("{SEG_PREFIX}{}", "A".repeat(60));
        raw.put_object(&fake_enc_seg, b"corrupted").unwrap();
        assert!(enc.list_objects().is_err());
    }
}
