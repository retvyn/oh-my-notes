use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Read};
use std::ops::Deref;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use web_time::Instant;
pub use zeroize::{Zeroize, Zeroizing};

pub const ENVELOPE_MAGIC_LINE: &str = "OMN-ENCRYPTED-V1";
pub const ENVELOPE_VERSION: u32 = 1;
pub const ENCRYPTED_EXT: &str = "omne";
pub const FOLDER_MANIFEST_FILE: &str = ".omn-vault.json";
pub const MAX_ENVELOPE_BYTES: usize = 128 * 1024 * 1024;
pub const DEFAULT_IDLE_LOCK_SECS: u64 = 15 * 60;

const ALG_XCHACHA20POLY1305: &str = "xchacha20poly1305";
const KDF_ARGON2ID: &str = "argon2id";
const MAX_HEADER_BYTES: usize = 8 * 1024;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
pub(crate) const KEY_LEN: usize = 32;
const CHECK_LEN: usize = 32;
const TAG_LEN: usize = 16;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    pub fn new(s: impl Into<String>) -> Self {
        Self(Zeroizing::new(s.into()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl Deref for SecretString {
    type Target = str;

    fn deref(&self) -> &str {
        self.0.as_str()
    }
}

impl From<String> for SecretString {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

impl From<&str> for SecretString {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

impl PartialEq for SecretString {
    fn eq(&self, other: &Self) -> bool {
        ct_eq(self.0.as_bytes(), other.0.as_bytes())
    }
}

impl Eq for SecretString {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoError {
    EmptyPassword,
    WeakKdfParams(String),
    NotEncrypted,
    AlreadyEncrypted,
    UnsupportedVersion(u32),
    MalformedEnvelope(String),
    WrongPassword,
    TamperedOrCorrupted(String),
    ContextMismatch { expected: String, actual: String },
    Locked(String),
    FolderManifestMissing(PathBuf),
    InvalidPath(String),
    Io(String),
    CryptoFailure(String),
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CryptoError::EmptyPassword => write!(f, "密码不能为空"),
            CryptoError::WeakKdfParams(msg) => write!(f, "密钥派生参数不符合安全要求：{msg}"),
            CryptoError::NotEncrypted => write!(f, "该文档未加密"),
            CryptoError::AlreadyEncrypted => write!(f, "该文档已处于加密状态"),
            CryptoError::UnsupportedVersion(v) => write!(f, "不支持的加密格式版本：v{v}"),
            CryptoError::MalformedEnvelope(msg) => write!(f, "加密文件格式损坏：{msg}"),
            CryptoError::WrongPassword => write!(f, "密码不正确"),
            CryptoError::TamperedOrCorrupted(msg) => write!(f, "密文校验失败，文件可能已被篡改或损坏：{msg}"),
            CryptoError::ContextMismatch { expected, actual } => {
                write!(f, "文档身份校验不匹配（期望 {expected}，实际 {actual}）")
            }
            CryptoError::Locked(scope) => write!(f, "「{scope}」尚未解锁"),
            CryptoError::FolderManifestMissing(p) => write!(f, "缺少加密文件夹清单：{}", p.display()),
            CryptoError::InvalidPath(msg) => write!(f, "非法路径：{msg}"),
            CryptoError::Io(msg) => write!(f, "文件读写失败：{msg}"),
            CryptoError::CryptoFailure(msg) => write!(f, "加密操作失败：{msg}"),
        }
    }
}

impl std::error::Error for CryptoError {}

impl From<std::io::Error> for CryptoError {
    fn from(e: std::io::Error) -> Self {
        CryptoError::Io(e.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_kib: 65_536,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

impl KdfParams {
    #[cfg(test)]
    pub fn fast_for_test() -> Self {
        Self {
            m_kib: 4096,
            t_cost: 1,
            p_cost: 1,
        }
    }

    pub fn validate(&self) -> Result<(), CryptoError> {
        let min_m = if cfg!(test) { 1024 } else { 16 * 1024 };
        let max_m = 1024 * 1024;
        let min_t = if cfg!(test) { 1 } else { 2 };
        let max_t = 32;
        if self.m_kib < min_m || self.m_kib > max_m {
            return Err(CryptoError::WeakKdfParams(format!(
                "memory cost {} KiB outside [{}..={}]",
                self.m_kib, min_m, max_m
            )));
        }
        if self.t_cost < min_t || self.t_cost > max_t {
            return Err(CryptoError::WeakKdfParams(format!(
                "time cost {} outside [{}..={}]",
                self.t_cost, min_t, max_t
            )));
        }
        if self.p_cost == 0 || self.p_cost > 16 {
            return Err(CryptoError::WeakKdfParams(format!(
                "parallelism {} outside [1..=16]",
                self.p_cost
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfMeta {
    pub name: String,
    pub m: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfMeta {
    fn from_params(params: KdfParams) -> Self {
        Self {
            name: KDF_ARGON2ID.to_string(),
            m: params.m_kib,
            t: params.t_cost,
            p: params.p_cost,
        }
    }

    fn to_params(&self) -> Result<KdfParams, CryptoError> {
        if self.name != KDF_ARGON2ID {
            return Err(CryptoError::MalformedEnvelope(format!("unsupported KDF '{}'", self.name)));
        }
        let params = KdfParams {
            m_kib: self.m,
            t_cost: self.t,
            p_cost: self.p,
        };
        params.validate()?;
        Ok(params)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvelopeMode {
    Standalone,
    Folder,
}

impl EnvelopeMode {
    fn as_str(self) -> &'static str {
        match self {
            EnvelopeMode::Standalone => "standalone",
            EnvelopeMode::Folder => "folder",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocContext {
    pub doc_id: String,
    pub rel_path: String,
    pub orig_ext: String,
}

impl DocContext {
    pub fn new(doc_id: impl Into<String>, rel_path: impl Into<String>, orig_ext: impl Into<String>) -> Self {
        Self {
            doc_id: doc_id.into(),
            rel_path: normalize_rel(&rel_path.into()),
            orig_ext: orig_ext.into().trim_start_matches('.').to_ascii_lowercase(),
        }
    }

    pub fn for_path(doc_id: impl Into<String>, rel_path: impl Into<String>) -> Self {
        let rel = normalize_rel(&rel_path.into());
        let ext = Path::new(&rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("md")
            .to_ascii_lowercase();
        Self {
            doc_id: doc_id.into(),
            rel_path: rel,
            orig_ext: ext,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvelopeHeader {
    pub v: u32,
    pub mode: EnvelopeMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    pub alg: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfMeta>,
    pub salt: String,
    pub nonce: String,
    pub doc_id: String,
    pub rel: String,
    pub orig_ext: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvelopeInfo {
    pub version: u32,
    pub mode: EnvelopeMode,
    pub folder_id: Option<String>,
    pub doc_id: String,
    pub rel: String,
    pub orig_ext: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderVaultManifest {
    pub v: u32,
    pub folder_id: String,
    pub alg: String,
    pub kdf: KdfMeta,
    pub salt: String,
    pub nonce: String,
    pub wrapped_key: String,
    pub check: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderOpReport {
    pub processed_files: Vec<PathBuf>,
    pub skipped_files: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyScope {
    Document(String),
    Folder(String),
}

struct CachedKey {
    key: Zeroizing<[u8; KEY_LEN]>,
    last_used: Instant,
    idle_timeout: Option<Duration>,
}

pub struct SessionKeyCache {
    keys: HashMap<KeyScope, CachedKey>,
    default_idle_timeout: Option<Duration>,
}

impl Default for SessionKeyCache {
    fn default() -> Self {
        Self::new(Some(Duration::from_secs(DEFAULT_IDLE_LOCK_SECS)))
    }
}

impl SessionKeyCache {
    pub fn new(default_idle_timeout: Option<Duration>) -> Self {
        Self {
            keys: HashMap::new(),
            default_idle_timeout,
        }
    }

    pub fn unlock_document(&mut self, doc_id: impl Into<String>, key: Zeroizing<[u8; KEY_LEN]>) {
        self.insert_at(KeyScope::Document(doc_id.into()), key, None, Instant::now());
    }

    pub fn unlock_folder(&mut self, folder_id: impl Into<String>, fmk: Zeroizing<[u8; KEY_LEN]>) {
        self.insert_at(KeyScope::Folder(folder_id.into()), fmk, None, Instant::now());
    }

    pub fn insert_at(
        &mut self,
        scope: KeyScope,
        key: Zeroizing<[u8; KEY_LEN]>,
        idle_timeout: Option<Duration>,
        now: Instant,
    ) {
        self.keys.insert(
            scope,
            CachedKey {
                key,
                last_used: now,
                idle_timeout,
            },
        );
    }

    fn is_entry_expired(&self, entry: &CachedKey, now: Instant) -> bool {
        let Some(limit) = entry.idle_timeout.or(self.default_idle_timeout) else {
            return false;
        };
        now.checked_duration_since(entry.last_used)
            .is_some_and(|elapsed| elapsed >= limit)
    }

    pub fn get(&mut self, scope: &KeyScope) -> Option<&[u8; KEY_LEN]> {
        self.get_at(scope, Instant::now())
    }

    pub fn get_at(&mut self, scope: &KeyScope, now: Instant) -> Option<&[u8; KEY_LEN]> {
        let expired = self.keys.get(scope).is_some_and(|e| self.is_entry_expired(e, now));
        if expired {
            self.keys.remove(scope);
            return None;
        }
        let entry = self.keys.get_mut(scope)?;
        entry.last_used = now;
        Some(&entry.key)
    }

    pub fn is_unlocked(&mut self, scope: &KeyScope) -> bool {
        self.is_unlocked_at(scope, Instant::now())
    }

    pub fn is_unlocked_at(&mut self, scope: &KeyScope, now: Instant) -> bool {
        let expired = self.keys.get(scope).is_some_and(|e| self.is_entry_expired(e, now));
        if expired {
            self.keys.remove(scope);
            return false;
        }
        self.keys.contains_key(scope)
    }

    pub fn lock(&mut self, scope: &KeyScope) -> bool {
        self.keys.remove(scope).is_some()
    }

    pub fn lock_all(&mut self) -> usize {
        let n = self.keys.len();
        self.keys.clear();
        n
    }

    pub fn has_expired(&self) -> bool {
        self.has_expired_at(Instant::now())
    }

    pub fn has_expired_at(&self, now: Instant) -> bool {
        self.keys.values().any(|entry| self.is_entry_expired(entry, now))
    }

    pub fn evict_expired(&mut self) -> usize {
        self.evict_expired_at(Instant::now())
    }

    pub fn evict_expired_at(&mut self, now: Instant) -> usize {
        let before = self.keys.len();
        let default_timeout = self.default_idle_timeout;
        self.keys.retain(|_, entry| {
            let Some(limit) = entry.idle_timeout.or(default_timeout) else {
                return true;
            };
            !now.checked_duration_since(entry.last_used)
                .is_some_and(|elapsed| elapsed >= limit)
        });
        before - self.keys.len()
    }

    pub fn unlocked_count(&self) -> usize {
        self.keys.len()
    }
}

impl Drop for SessionKeyCache {
    fn drop(&mut self) {
        self.keys.clear();
    }
}

impl fmt::Debug for SessionKeyCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionKeyCache")
            .field("unlocked_count", &self.keys.len())
            .field("default_idle_timeout", &self.default_idle_timeout)
            .finish()
    }
}

pub struct SharedKeyCache {
    inner: Mutex<SessionKeyCache>,
}

impl Default for SharedKeyCache {
    fn default() -> Self {
        Self::new(Some(Duration::from_secs(DEFAULT_IDLE_LOCK_SECS)))
    }
}

impl SharedKeyCache {
    pub fn new(default_idle_timeout: Option<Duration>) -> Self {
        Self {
            inner: Mutex::new(SessionKeyCache::new(default_idle_timeout)),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut SessionKeyCache) -> R) -> R {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    pub fn lock_all(&self) -> usize {
        self.with(|c| c.lock_all())
    }
}

pub fn normalize_rel(rel: &str) -> String {
    rel.replace('\\', "/").trim_start_matches('/').to_string()
}

pub fn is_encrypted_bytes(bytes: &[u8]) -> bool {
    let magic = ENVELOPE_MAGIC_LINE.as_bytes();
    if bytes.len() <= magic.len() || !bytes.starts_with(magic) {
        return false;
    }
    matches!(bytes[magic.len()], b'\n' | b'\r')
}

pub fn is_encrypted_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ENCRYPTED_EXT))
}

pub fn is_encrypted_file(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut prefix = [0u8; 32];
    let Ok(n) = f.read(&mut prefix) else {
        return false;
    };
    is_encrypted_bytes(&prefix[..n])
}

pub fn is_folder_encrypted(dir: &Path) -> bool {
    dir.join(FOLDER_MANIFEST_FILE).is_file()
}

pub fn find_enclosing_vault(root: &Path, target: &Path) -> Option<PathBuf> {
    let mut cur = if target.is_dir() {
        Some(target)
    } else {
        target.parent()
    };
    while let Some(dir) = cur {
        if is_folder_encrypted(dir) {
            return Some(dir.to_path_buf());
        }
        if dir == root {
            break;
        }
        cur = dir.parent();
    }
    None
}

pub fn safe_search_text(bytes: &[u8]) -> Option<&str> {
    if is_encrypted_bytes(bytes) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

fn header_to_info(header: EnvelopeHeader) -> EnvelopeInfo {
    EnvelopeInfo {
        version: header.v,
        mode: header.mode,
        folder_id: header.folder_id,
        doc_id: header.doc_id,
        rel: header.rel,
        orig_ext: header.orig_ext,
    }
}

pub fn inspect_envelope(bytes: &[u8]) -> Result<EnvelopeInfo, CryptoError> {
    if bytes.len() > MAX_ENVELOPE_BYTES {
        return Err(CryptoError::MalformedEnvelope("envelope exceeds maximum size".into()));
    }
    parse_envelope_header(bytes).map(header_to_info)
}

pub fn inspect_file(path: &Path) -> Result<Option<EnvelopeInfo>, CryptoError> {
    let Ok(file) = std::fs::File::open(path) else {
        return Ok(None);
    };
    let mut reader = BufReader::with_capacity(1024, file.take(MAX_HEADER_BYTES as u64));
    let (fast, buf_len) = {
        let buf = match reader.fill_buf() {
            Ok(b) if is_encrypted_bytes(b) => b,
            _ => return Ok(None),
        };
        let after_magic_idx = ENVELOPE_MAGIC_LINE.len()
            + if buf[ENVELOPE_MAGIC_LINE.len()..].starts_with(b"\r\n") { 2 } else { 1 };
        if buf.get(after_magic_idx..).is_some_and(|rest| rest.contains(&b'\n')) {
            (Some(parse_envelope_header(buf).map(header_to_info)), 0)
        } else {
            (None, buf.len())
        }
    };
    if let Some(res) = fast {
        return res.map(Some);
    }
    let mut prefix = Vec::with_capacity(buf_len.saturating_mul(2));
    reader.read_to_end(&mut prefix)?;
    parse_envelope_header(&prefix).map(header_to_info).map(Some)
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn random_bytes<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| CryptoError::CryptoFailure(format!("CSPRNG failed: {e}")))?;
    Ok(buf)
}

fn decode_fixed<const N: usize>(b64: &str, field: &str) -> Result<[u8; N], CryptoError> {
    let raw = URL_SAFE_NO_PAD
        .decode(b64)
        .map_err(|_| CryptoError::MalformedEnvelope(format!("invalid base64 in '{field}'")))?;
    raw.try_into()
        .map_err(|_| CryptoError::MalformedEnvelope(format!("unexpected length for '{field}'")))
}

fn derive_argon2_master(password: &str, salt: &[u8; SALT_LEN], params: KdfParams) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    if password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    params.validate()?;
    let ap = argon2::Params::new(params.m_kib, params.t_cost, params.p_cost, Some(KEY_LEN))
        .map_err(|e| CryptoError::WeakKdfParams(e.to_string()))?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, ap);
    let mut master = Zeroizing::new([0u8; KEY_LEN]);
    a.hash_password_into(password.as_bytes(), salt, &mut *master)
        .map_err(|e| CryptoError::CryptoFailure(format!("Argon2id failed: {e}")))?;
    Ok(master)
}

fn derive_key_and_check(
    password: &str,
    salt: &[u8; SALT_LEN],
    params: KdfParams,
    key_info: &[u8],
    check_info: &[u8],
    verify_parts: &[&[u8]],
) -> Result<(Zeroizing<[u8; KEY_LEN]>, [u8; CHECK_LEN]), CryptoError> {
    let master = derive_argon2_master(password, salt, params)?;
    let hk = Hkdf::<Sha256>::new(Some(salt), &*master);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    let mut check_key = Zeroizing::new([0u8; KEY_LEN]);
    hk.expand(key_info, &mut *key)
        .map_err(|_| CryptoError::CryptoFailure("HKDF key expand failed".into()))?;
    hk.expand(check_info, &mut *check_key)
        .map_err(|_| CryptoError::CryptoFailure("HKDF check expand failed".into()))?;
    let mut mac = <HmacSha256 as Mac>::new_from_slice(&*check_key)
        .map_err(|_| CryptoError::CryptoFailure("HMAC init failed".into()))?;
    for part in verify_parts {
        mac.update(part);
    }
    let tag: [u8; CHECK_LEN] = mac.finalize().into_bytes().into();
    Ok((key, tag))
}

fn derive_standalone_keys(
    password: &str,
    salt: &[u8; SALT_LEN],
    params: KdfParams,
) -> Result<(Zeroizing<[u8; KEY_LEN]>, [u8; CHECK_LEN]), CryptoError> {
    derive_key_and_check(
        password,
        salt,
        params,
        b"ohmynotes/doc-crypto/v1/standalone/content",
        b"ohmynotes/doc-crypto/v1/standalone/check",
        &[b"ohmynotes/doc-crypto/v1/standalone/verify"],
    )
}

fn derive_folder_kek(
    password: &str,
    salt: &[u8; SALT_LEN],
    params: KdfParams,
    folder_id: &str,
) -> Result<(Zeroizing<[u8; KEY_LEN]>, [u8; CHECK_LEN]), CryptoError> {
    derive_key_and_check(
        password,
        salt,
        params,
        b"ohmynotes/doc-crypto/v1/folder/kek",
        b"ohmynotes/doc-crypto/v1/folder/check",
        &[b"ohmynotes/doc-crypto/v1/folder/verify\0", folder_id.as_bytes()],
    )
}

fn derive_folder_file_key(
    fmk: &[u8; KEY_LEN],
    file_salt: &[u8; SALT_LEN],
    folder_id: &str,
    doc_id: &str,
) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    let hk = Hkdf::<Sha256>::new(Some(file_salt), fmk);
    let mut info = Vec::with_capacity(48 + folder_id.len() + doc_id.len());
    info.extend_from_slice(b"ohmynotes/doc-crypto/v1/folder/file\0");
    push_lp(&mut info, folder_id.as_bytes());
    push_lp(&mut info, doc_id.as_bytes());
    let mut file_key = Zeroizing::new([0u8; KEY_LEN]);
    hk.expand(&info, &mut *file_key)
        .map_err(|_| CryptoError::CryptoFailure("HKDF file key expand failed".into()))?;
    Ok(file_key)
}

fn push_lp(buf: &mut Vec<u8>, data: &[u8]) {
    buf.extend_from_slice(&(data.len() as u64).to_le_bytes());
    buf.extend_from_slice(data);
}

fn build_envelope_aad(header: &EnvelopeHeader, header_json: &[u8]) -> Vec<u8> {
    let rel = normalize_rel(&header.rel);
    let folder_id = header.folder_id.as_deref().unwrap_or("");
    let mut aad = Vec::with_capacity(64 + folder_id.len() + header.doc_id.len() + rel.len() + header.orig_ext.len() + header_json.len());
    aad.extend_from_slice(b"OMN-ENCRYPTED-V1\0");
    push_lp(&mut aad, header.mode.as_str().as_bytes());
    push_lp(&mut aad, folder_id.as_bytes());
    push_lp(&mut aad, header.doc_id.as_bytes());
    push_lp(&mut aad, rel.as_bytes());
    push_lp(&mut aad, header.orig_ext.as_bytes());
    push_lp(&mut aad, header_json);
    aad
}

fn build_vault_aad(folder_id: &str, alg: &str, kdf: &KdfMeta, salt_b64: &str, check_b64: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(128 + folder_id.len() + salt_b64.len() + check_b64.len());
    aad.extend_from_slice(b"OMN-VAULT-V1\0");
    push_lp(&mut aad, folder_id.as_bytes());
    push_lp(&mut aad, alg.as_bytes());
    push_lp(&mut aad, kdf.name.as_bytes());
    aad.extend_from_slice(&kdf.m.to_le_bytes());
    aad.extend_from_slice(&kdf.t.to_le_bytes());
    aad.extend_from_slice(&kdf.p.to_le_bytes());
    push_lp(&mut aad, salt_b64.as_bytes());
    push_lp(&mut aad, check_b64.as_bytes());
    aad
}

fn serialize_envelope(header: &EnvelopeHeader, key: &[u8; KEY_LEN], nonce: &[u8; NONCE_LEN], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let header_json = serde_json::to_vec(header)
        .map_err(|e| CryptoError::CryptoFailure(format!("header serialization failed: {e}")))?;
    let aad = build_envelope_aad(header, &header_json);
    let cipher = XChaCha20Poly1305::new(key.into());
    let ct = cipher
        .encrypt(nonce.into(), Payload { msg: plaintext, aad: &aad })
        .map_err(|_| CryptoError::CryptoFailure("AEAD encryption failed".into()))?;
    let encoded = URL_SAFE_NO_PAD.encode(&ct);
    let mut out = Vec::with_capacity(ENVELOPE_MAGIC_LINE.len() + 2 + header_json.len() + encoded.len() + 1);
    out.extend_from_slice(ENVELOPE_MAGIC_LINE.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(&header_json);
    out.push(b'\n');
    out.extend_from_slice(encoded.as_bytes());
    out.push(b'\n');
    Ok(out)
}

fn split_envelope_header(bytes: &[u8]) -> Result<(EnvelopeHeader, &[u8], &[u8]), CryptoError> {
    if !is_encrypted_bytes(bytes) {
        return Err(CryptoError::NotEncrypted);
    }
    let after_magic = &bytes[ENVELOPE_MAGIC_LINE.len()..];
    let after_magic = after_magic
        .strip_prefix(b"\r\n")
        .or_else(|| after_magic.strip_prefix(b"\n"))
        .ok_or_else(|| CryptoError::MalformedEnvelope("missing newline after magic".into()))?;
    let nl = after_magic
        .iter()
        .position(|&b| b == b'\n')
        .ok_or_else(|| CryptoError::MalformedEnvelope("missing header line terminator".into()))?;
    let mut header_raw = &after_magic[..nl];
    if let Some(stripped) = header_raw.strip_suffix(b"\r") {
        header_raw = stripped;
    }
    let header: EnvelopeHeader = serde_json::from_slice(header_raw)
        .map_err(|e| CryptoError::MalformedEnvelope(format!("invalid header JSON: {e}")))?;
    if header.v != ENVELOPE_VERSION {
        return Err(CryptoError::UnsupportedVersion(header.v));
    }
    if header.alg != ALG_XCHACHA20POLY1305 {
        return Err(CryptoError::MalformedEnvelope(format!("unsupported cipher '{}'", header.alg)));
    }
    Ok((header, header_raw, &after_magic[nl + 1..]))
}

pub fn parse_envelope_header(prefix: &[u8]) -> Result<EnvelopeHeader, CryptoError> {
    split_envelope_header(prefix).map(|(header, _, _)| header)
}

fn parse_envelope(bytes: &[u8]) -> Result<(EnvelopeHeader, Vec<u8>, Vec<u8>), CryptoError> {
    if bytes.len() > MAX_ENVELOPE_BYTES {
        return Err(CryptoError::MalformedEnvelope("envelope exceeds maximum size".into()));
    }
    let (header, header_raw, body_raw) = split_envelope_header(bytes)?;
    let trimmed = body_raw.trim_ascii();
    if trimmed.is_empty() {
        return Err(CryptoError::MalformedEnvelope("empty ciphertext body".into()));
    }
    let ct = if !trimmed.iter().any(u8::is_ascii_whitespace) {
        URL_SAFE_NO_PAD
            .decode(trimmed)
            .map_err(|_| CryptoError::MalformedEnvelope("invalid base64 ciphertext".into()))?
    } else {
        let body_clean: Vec<u8> = trimmed
            .iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        URL_SAFE_NO_PAD
            .decode(&body_clean)
            .map_err(|_| CryptoError::MalformedEnvelope("invalid base64 ciphertext".into()))?
    };
    if ct.len() < TAG_LEN {
        return Err(CryptoError::TamperedOrCorrupted("ciphertext shorter than AEAD tag".into()));
    }
    Ok((header, header_raw.to_vec(), ct))
}

fn verify_expected_context(header: &EnvelopeHeader, expected_ctx: Option<&DocContext>) -> Result<(), CryptoError> {
    let Some(ctx) = expected_ctx else {
        return Ok(());
    };
    if header.doc_id != ctx.doc_id {
        return Err(CryptoError::ContextMismatch {
            expected: format!("doc_id={}", ctx.doc_id),
            actual: format!("doc_id={}", header.doc_id),
        });
    }
    let expected_rel = normalize_rel(&ctx.rel_path);
    let actual_rel = normalize_rel(&header.rel);
    if !expected_rel.is_empty() && actual_rel != expected_rel {
        return Err(CryptoError::ContextMismatch {
            expected: format!("rel={expected_rel}"),
            actual: format!("rel={actual_rel}"),
        });
    }
    Ok(())
}

pub fn encrypt_bytes(
    plaintext: &[u8],
    password: &str,
    ctx: &DocContext,
    params: KdfParams,
) -> Result<(Vec<u8>, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    let salt = random_bytes::<SALT_LEN>()?;
    let nonce = random_bytes::<NONCE_LEN>()?;
    let (content_key, check_tag) = derive_standalone_keys(password, &salt, params)?;
    let header = EnvelopeHeader {
        v: ENVELOPE_VERSION,
        mode: EnvelopeMode::Standalone,
        folder_id: None,
        alg: ALG_XCHACHA20POLY1305.to_string(),
        kdf: Some(KdfMeta::from_params(params)),
        salt: URL_SAFE_NO_PAD.encode(salt),
        nonce: URL_SAFE_NO_PAD.encode(nonce),
        doc_id: ctx.doc_id.clone(),
        rel: normalize_rel(&ctx.rel_path),
        orig_ext: ctx.orig_ext.clone(),
        check: Some(URL_SAFE_NO_PAD.encode(check_tag)),
    };
    let sealed = serialize_envelope(&header, &content_key, &nonce, plaintext)?;
    Ok((sealed, content_key))
}

pub fn unlock_standalone_bytes(
    envelope: &[u8],
    password: &str,
    expected_ctx: Option<&DocContext>,
) -> Result<(Zeroizing<Vec<u8>>, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    if password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    let (header, header_raw, ct) = parse_envelope(envelope)?;
    if header.mode != EnvelopeMode::Standalone {
        return Err(CryptoError::MalformedEnvelope("expected standalone encrypted envelope".into()));
    }
    verify_expected_context(&header, expected_ctx)?;
    let kdf = header
        .kdf
        .as_ref()
        .ok_or_else(|| CryptoError::MalformedEnvelope("missing KDF metadata".into()))?;
    let params = kdf.to_params()?;
    let salt = decode_fixed::<SALT_LEN>(&header.salt, "salt")?;
    let nonce = decode_fixed::<NONCE_LEN>(&header.nonce, "nonce")?;
    let (content_key, computed_check) = derive_standalone_keys(password, &salt, params)?;
    if let Some(stored_check_b64) = &header.check {
        let stored_check = decode_fixed::<CHECK_LEN>(stored_check_b64, "check")?;
        if !ct_eq(&computed_check, &stored_check) {
            return Err(CryptoError::WrongPassword);
        }
    }
    let aad = build_envelope_aad(&header, &header_raw);
    let cipher = XChaCha20Poly1305::new((&*content_key).into());
    let plain = cipher
        .decrypt((&nonce).into(), Payload { msg: &ct, aad: &aad })
        .map_err(|_| {
            if header.check.is_some() {
                CryptoError::TamperedOrCorrupted("AEAD tag verification failed".into())
            } else {
                CryptoError::WrongPassword
            }
        })?;
    Ok((Zeroizing::new(plain), content_key))
}

pub fn decrypt_bytes(
    envelope: &[u8],
    password: &str,
    expected_ctx: Option<&DocContext>,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let (plain, _) = unlock_standalone_bytes(envelope, password, expected_ctx)?;
    Ok(plain)
}

pub fn decrypt_bytes_with_key(
    envelope: &[u8],
    doc_key: &[u8; KEY_LEN],
    expected_ctx: Option<&DocContext>,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let (header, header_raw, ct) = parse_envelope(envelope)?;
    if header.mode != EnvelopeMode::Standalone {
        return Err(CryptoError::MalformedEnvelope("expected standalone encrypted envelope".into()));
    }
    verify_expected_context(&header, expected_ctx)?;
    let nonce = decode_fixed::<NONCE_LEN>(&header.nonce, "nonce")?;
    let aad = build_envelope_aad(&header, &header_raw);
    let cipher = XChaCha20Poly1305::new(doc_key.into());
    let plain = cipher
        .decrypt((&nonce).into(), Payload { msg: &ct, aad: &aad })
        .map_err(|_| CryptoError::TamperedOrCorrupted("AEAD tag verification failed with cached key".into()))?;
    Ok(Zeroizing::new(plain))
}

pub fn reencrypt_standalone_with_key(
    existing_envelope: &[u8],
    new_plaintext: &[u8],
    doc_key: &[u8; KEY_LEN],
    ctx: &DocContext,
) -> Result<Vec<u8>, CryptoError> {
    let (old_header, _, _) = parse_envelope(existing_envelope)?;
    if old_header.mode != EnvelopeMode::Standalone {
        return Err(CryptoError::MalformedEnvelope("expected standalone encrypted envelope".into()));
    }
    let _verified = decrypt_bytes_with_key(existing_envelope, doc_key, None)?;
    let nonce = random_bytes::<NONCE_LEN>()?;
    let next_header = EnvelopeHeader {
        v: ENVELOPE_VERSION,
        mode: EnvelopeMode::Standalone,
        folder_id: None,
        alg: ALG_XCHACHA20POLY1305.to_string(),
        kdf: old_header.kdf,
        salt: old_header.salt,
        nonce: URL_SAFE_NO_PAD.encode(nonce),
        doc_id: ctx.doc_id.clone(),
        rel: normalize_rel(&ctx.rel_path),
        orig_ext: ctx.orig_ext.clone(),
        check: old_header.check,
    };
    serialize_envelope(&next_header, doc_key, &nonce, new_plaintext)
}

pub fn verify_envelope_password(envelope: &[u8], password: &str) -> Result<bool, CryptoError> {
    match unlock_standalone_bytes(envelope, password, None) {
        Ok(_) => Ok(true),
        Err(CryptoError::WrongPassword) => Ok(false),
        Err(e) => Err(e),
    }
}

pub fn change_envelope_password(
    envelope: &[u8],
    old_password: &str,
    new_password: &str,
    expected_ctx: Option<&DocContext>,
    params: KdfParams,
) -> Result<(Vec<u8>, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    if new_password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    let (header, _, _) = parse_envelope(envelope)?;
    let (plain, _) = unlock_standalone_bytes(envelope, old_password, expected_ctx)?;
    let ctx = expected_ctx.cloned().unwrap_or(DocContext {
        doc_id: header.doc_id,
        rel_path: header.rel,
        orig_ext: header.orig_ext,
    });
    encrypt_bytes(&plain, new_password, &ctx, params)
}

pub fn check_no_nested_vault(folder_dir: &Path, top_dir: Option<&Path>) -> Result<(), CryptoError> {
    if top_dir.is_none_or(|root| folder_dir != root) {
        let mut anc = folder_dir.parent();
        while let Some(dir) = anc {
            if is_folder_encrypted(dir) {
                return Err(CryptoError::CryptoFailure(format!(
                    "不能在已加密的文件夹内嵌套加密：{}",
                    dir.display()
                )));
            }
            if top_dir.is_some_and(|root| dir == root) {
                break;
            }
            anc = dir.parent();
        }
    }
    fn has_descendant_vault(dir: &Path) -> Result<Option<PathBuf>, CryptoError> {
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let ft = entry.file_type()?;
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let path = entry.path();
            if is_folder_encrypted(&path) {
                return Ok(Some(path));
            }
            if let Some(found) = has_descendant_vault(&path)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }
    if let Some(sub) = has_descendant_vault(folder_dir)? {
        return Err(CryptoError::CryptoFailure(format!(
            "子文件夹已加密，不能嵌套加密：{}",
            sub.display()
        )));
    }
    Ok(())
}

pub fn create_folder_vault(
    folder_dir: &Path,
    folder_id: &str,
    password: &str,
    params: KdfParams,
) -> Result<(FolderVaultManifest, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    if password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    check_no_nested_vault(folder_dir, None)?;
    if !folder_dir.exists() {
        std::fs::create_dir_all(folder_dir)?;
    }
    let fmk = Zeroizing::new(random_bytes::<KEY_LEN>()?);
    let manifest = wrap_folder_key(folder_id, &fmk, password, params)?;
    let manifest_path = folder_dir.join(FOLDER_MANIFEST_FILE);
    let bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| CryptoError::CryptoFailure(format!("manifest serialization failed: {e}")))?;
    crate::store::write_atomic(&manifest_path, &bytes).map_err(|e| CryptoError::Io(e.to_string()))?;
    Ok((manifest, fmk))
}

fn wrap_folder_key(
    folder_id: &str,
    fmk: &[u8; KEY_LEN],
    password: &str,
    params: KdfParams,
) -> Result<FolderVaultManifest, CryptoError> {
    let salt = random_bytes::<SALT_LEN>()?;
    let nonce = random_bytes::<NONCE_LEN>()?;
    let (kek, check_tag) = derive_folder_kek(password, &salt, params, folder_id)?;
    let kdf = KdfMeta::from_params(params);
    let salt_b64 = URL_SAFE_NO_PAD.encode(salt);
    let check_b64 = URL_SAFE_NO_PAD.encode(check_tag);
    let aad = build_vault_aad(folder_id, ALG_XCHACHA20POLY1305, &kdf, &salt_b64, &check_b64);
    let cipher = XChaCha20Poly1305::new((&*kek).into());
    let wrapped = cipher
        .encrypt((&nonce).into(), Payload { msg: fmk, aad: &aad })
        .map_err(|_| CryptoError::CryptoFailure("failed to wrap folder master key".into()))?;
    Ok(FolderVaultManifest {
        v: ENVELOPE_VERSION,
        folder_id: folder_id.to_string(),
        alg: ALG_XCHACHA20POLY1305.to_string(),
        kdf,
        salt: salt_b64,
        nonce: URL_SAFE_NO_PAD.encode(nonce),
        wrapped_key: URL_SAFE_NO_PAD.encode(wrapped),
        check: check_b64,
    })
}

pub fn read_folder_manifest(folder_dir: &Path) -> Result<FolderVaultManifest, CryptoError> {
    let manifest_path = folder_dir.join(FOLDER_MANIFEST_FILE);
    if !manifest_path.is_file() {
        return Err(CryptoError::FolderManifestMissing(manifest_path));
    }
    let raw = std::fs::read(&manifest_path)?;
    let manifest: FolderVaultManifest = serde_json::from_slice(&raw)
        .map_err(|e| CryptoError::MalformedEnvelope(format!("invalid folder vault manifest: {e}")))?;
    if manifest.v != ENVELOPE_VERSION {
        return Err(CryptoError::UnsupportedVersion(manifest.v));
    }
    if manifest.alg != ALG_XCHACHA20POLY1305 {
        return Err(CryptoError::MalformedEnvelope(format!("unsupported cipher '{}'", manifest.alg)));
    }
    Ok(manifest)
}

pub fn unlock_folder_vault(
    folder_dir: &Path,
    password: &str,
) -> Result<(FolderVaultManifest, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    if password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    let manifest = read_folder_manifest(folder_dir)?;
    let params = manifest.kdf.to_params()?;
    let salt = decode_fixed::<SALT_LEN>(&manifest.salt, "salt")?;
    let nonce = decode_fixed::<NONCE_LEN>(&manifest.nonce, "nonce")?;
    let stored_check = decode_fixed::<CHECK_LEN>(&manifest.check, "check")?;
    let (kek, computed_check) = derive_folder_kek(password, &salt, params, &manifest.folder_id)?;
    if !ct_eq(&computed_check, &stored_check) {
        return Err(CryptoError::WrongPassword);
    }
    let wrapped = URL_SAFE_NO_PAD
        .decode(&manifest.wrapped_key)
        .map_err(|_| CryptoError::MalformedEnvelope("invalid base64 in 'wrapped_key'".into()))?;
    let aad = build_vault_aad(&manifest.folder_id, &manifest.alg, &manifest.kdf, &manifest.salt, &manifest.check);
    let cipher = XChaCha20Poly1305::new((&*kek).into());
    let raw_fmk = Zeroizing::new(
        cipher
            .decrypt((&nonce).into(), Payload { msg: &wrapped, aad: &aad })
            .map_err(|_| CryptoError::TamperedOrCorrupted("folder vault key unwrap failed".into()))?,
    );
    if raw_fmk.len() != KEY_LEN {
        return Err(CryptoError::TamperedOrCorrupted(
            "unwrapped folder key has wrong length".into(),
        ));
    }
    let mut fmk = Zeroizing::new([0u8; KEY_LEN]);
    fmk.copy_from_slice(&raw_fmk);
    Ok((manifest, fmk))
}

pub fn verify_folder_password(folder_dir: &Path, password: &str) -> Result<bool, CryptoError> {
    match unlock_folder_vault(folder_dir, password) {
        Ok(_) => Ok(true),
        Err(CryptoError::WrongPassword) => Ok(false),
        Err(e) => Err(e),
    }
}

pub fn encrypt_folder_doc_bytes(
    plaintext: &[u8],
    folder_id: &str,
    fmk: &[u8; KEY_LEN],
    ctx: &DocContext,
) -> Result<Vec<u8>, CryptoError> {
    let file_salt = random_bytes::<SALT_LEN>()?;
    let nonce = random_bytes::<NONCE_LEN>()?;
    let file_key = derive_folder_file_key(fmk, &file_salt, folder_id, &ctx.doc_id)?;
    let header = EnvelopeHeader {
        v: ENVELOPE_VERSION,
        mode: EnvelopeMode::Folder,
        folder_id: Some(folder_id.to_string()),
        alg: ALG_XCHACHA20POLY1305.to_string(),
        kdf: None,
        salt: URL_SAFE_NO_PAD.encode(file_salt),
        nonce: URL_SAFE_NO_PAD.encode(nonce),
        doc_id: ctx.doc_id.clone(),
        rel: normalize_rel(&ctx.rel_path),
        orig_ext: ctx.orig_ext.clone(),
        check: None,
    };
    serialize_envelope(&header, &file_key, &nonce, plaintext)
}

pub fn decrypt_folder_doc_bytes(
    envelope: &[u8],
    folder_id: &str,
    fmk: &[u8; KEY_LEN],
    expected_ctx: Option<&DocContext>,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let (header, header_raw, ct) = parse_envelope(envelope)?;
    if header.mode != EnvelopeMode::Folder {
        return Err(CryptoError::MalformedEnvelope("expected folder-encrypted envelope".into()));
    }
    let actual_fid = header.folder_id.as_deref().unwrap_or("");
    if actual_fid != folder_id {
        return Err(CryptoError::ContextMismatch {
            expected: format!("folder_id={folder_id}"),
            actual: format!("folder_id={actual_fid}"),
        });
    }
    verify_expected_context(&header, expected_ctx)?;
    let file_salt = decode_fixed::<SALT_LEN>(&header.salt, "salt")?;
    let nonce = decode_fixed::<NONCE_LEN>(&header.nonce, "nonce")?;
    let file_key = derive_folder_file_key(fmk, &file_salt, folder_id, &header.doc_id)?;
    let aad = build_envelope_aad(&header, &header_raw);
    let cipher = XChaCha20Poly1305::new((&*file_key).into());
    let plain = cipher
        .decrypt((&nonce).into(), Payload { msg: &ct, aad: &aad })
        .map_err(|_| CryptoError::TamperedOrCorrupted("folder document AEAD verification failed".into()))?;
    Ok(Zeroizing::new(plain))
}

fn read_bounded_envelope(path: &Path) -> Result<Vec<u8>, CryptoError> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_ENVELOPE_BYTES as u64 {
        return Err(CryptoError::MalformedEnvelope(
            "file exceeds maximum encrypted envelope size".into(),
        ));
    }
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(MAX_ENVELOPE_BYTES));
    file.take(MAX_ENVELOPE_BYTES as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > MAX_ENVELOPE_BYTES {
        return Err(CryptoError::MalformedEnvelope(
            "file exceeds maximum encrypted envelope size".into(),
        ));
    }
    Ok(buf)
}

pub fn encrypt_file_atomic(
    path: &Path,
    password: &str,
    ctx: &DocContext,
    params: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    let plain = Zeroizing::new(std::fs::read(path)?);
    if is_encrypted_bytes(&plain) {
        return Err(CryptoError::AlreadyEncrypted);
    }
    let (sealed, key) = encrypt_bytes(&plain, password, ctx, params)?;
    crate::store::write_atomic(path, &sealed).map_err(|e| CryptoError::Io(e.to_string()))?;
    Ok(key)
}

pub fn decrypt_file_to_memory(
    path: &Path,
    password: &str,
    expected_ctx: Option<&DocContext>,
) -> Result<(Zeroizing<Vec<u8>>, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    let sealed = read_bounded_envelope(path)?;
    unlock_standalone_bytes(&sealed, password, expected_ctx)
}

pub fn decrypt_file_permanently_atomic(
    path: &Path,
    password: &str,
    expected_ctx: Option<&DocContext>,
) -> Result<(), CryptoError> {
    let sealed = read_bounded_envelope(path)?;
    let (plain, _) = unlock_standalone_bytes(&sealed, password, expected_ctx)?;
    crate::store::write_atomic(path, &plain).map_err(|e| CryptoError::Io(e.to_string()))
}

pub fn save_encrypted_file_atomic(
    path: &Path,
    plaintext: &[u8],
    cached_key: &[u8; KEY_LEN],
    ctx: &DocContext,
) -> Result<(), CryptoError> {
    let existing = read_bounded_envelope(path)?;
    let sealed = reencrypt_standalone_with_key(&existing, plaintext, cached_key, ctx)?;
    crate::store::write_atomic(path, &sealed).map_err(|e| CryptoError::Io(e.to_string()))
}

pub fn change_file_password_atomic(
    path: &Path,
    old_password: &str,
    new_password: &str,
    expected_ctx: Option<&DocContext>,
    params: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    let existing = read_bounded_envelope(path)?;
    let (sealed, new_key) = change_envelope_password(&existing, old_password, new_password, expected_ctx, params)?;
    crate::store::write_atomic(path, &sealed).map_err(|e| CryptoError::Io(e.to_string()))?;
    Ok(new_key)
}

pub fn rebind_file_context_atomic(
    path: &Path,
    cached_key: &[u8; KEY_LEN],
    old_ctx: &DocContext,
    new_ctx: &DocContext,
) -> Result<(), CryptoError> {
    let existing = read_bounded_envelope(path)?;
    let plain = decrypt_bytes_with_key(&existing, cached_key, Some(old_ctx))?;
    let resealed = reencrypt_standalone_with_key(&existing, &plain, cached_key, new_ctx)?;
    crate::store::write_atomic(path, &resealed).map_err(|e| CryptoError::Io(e.to_string()))
}

pub fn rebind_folder_file_context_atomic(
    path: &Path,
    folder_id: &str,
    fmk: &[u8; KEY_LEN],
    old_ctx: &DocContext,
    new_ctx: &DocContext,
) -> Result<(), CryptoError> {
    let existing = read_bounded_envelope(path)?;
    let plain = decrypt_folder_doc_bytes(&existing, folder_id, fmk, Some(old_ctx))?;
    let resealed = encrypt_folder_doc_bytes(&plain, folder_id, fmk, new_ctx)?;
    crate::store::write_atomic(path, &resealed).map_err(|e| CryptoError::Io(e.to_string()))
}

fn is_encryptable_note_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    ext.eq_ignore_ascii_case("md")
        || ext.eq_ignore_ascii_case("markdown")
        || ext.eq_ignore_ascii_case("mdown")
        || ext.eq_ignore_ascii_case("mdx")
        || ext.eq_ignore_ascii_case("xml")
        || ext.eq_ignore_ascii_case("excalidraw")
        || ext.eq_ignore_ascii_case(ENCRYPTED_EXT)
}

pub fn is_sync_conflict_rel(orig_rel: &str, current_rel: &str) -> bool {
    let orig = normalize_rel(orig_rel);
    let cur = normalize_rel(current_rel);
    let has_marker = cur.contains(" (conflict ") || cur.contains("（冲突 ") || cur.contains(".conflict-");
    if !has_marker {
        return false;
    }
    let (orig_dir, orig_file) = orig.rsplit_once('/').unwrap_or(("", orig.as_str()));
    let (cur_dir, cur_file) = cur.rsplit_once('/').unwrap_or(("", cur.as_str()));
    if orig_dir != cur_dir {
        return false;
    }
    let (orig_stem, orig_ext) = orig_file.rsplit_once('.').unwrap_or((orig_file, ""));
    let (cur_stem, cur_ext) = cur_file.rsplit_once('.').unwrap_or((cur_file, ""));
    if !orig_ext.eq_ignore_ascii_case(cur_ext) {
        return false;
    }
    cur_stem.starts_with(orig_stem)
        && matches!(
            cur_stem.get(orig_stem.len()..),
            Some(rest) if rest.starts_with(" (conflict ") || rest.starts_with("（冲突 ") || rest.starts_with(".conflict-")
        )
}

fn collect_note_files(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, String)>) -> Result<(), CryptoError> {
    let rd = std::fs::read_dir(dir)?;
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            collect_note_files(root, &path, out)?;
        } else if ft.is_file() && is_encryptable_note_file(&path) {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| CryptoError::InvalidPath(path.display().to_string()))?;
            out.push((path.clone(), normalize_rel(&rel.to_string_lossy())));
        }
    }
    Ok(())
}

fn validate_safe_rel(rel: &str) -> Result<PathBuf, CryptoError> {
    let normalized = normalize_rel(rel);
    if normalized.is_empty() {
        return Err(CryptoError::InvalidPath("empty relative path".into()));
    }
    let p = Path::new(&normalized);
    if p.is_absolute() {
        return Err(CryptoError::InvalidPath("absolute path rejected".into()));
    }
    for comp in p.components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err(CryptoError::InvalidPath(format!("unsafe path component in '{rel}'"))),
        }
    }
    Ok(p.to_path_buf())
}

pub fn encrypt_folder_recursive(
    folder_dir: &Path,
    folder_id: &str,
    password: &str,
    params: KdfParams,
) -> Result<(FolderOpReport, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    check_no_nested_vault(folder_dir, None)?;
    let mut files = Vec::new();
    collect_note_files(folder_dir, folder_dir, &mut files)?;
    for (path, _) in &files {
        if crate::lock::lock_flag(path) {
            return Err(CryptoError::Io(format!("file is locked: {}", path.display())));
        }
    }
    let (manifest, fmk) = if is_folder_encrypted(folder_dir) {
        unlock_folder_vault(folder_dir, password)?
    } else {
        create_folder_vault(folder_dir, folder_id, password, params)?
    };
    let mut report = FolderOpReport::default();
    for (path, rel) in files {
        let raw = Zeroizing::new(std::fs::read(&path)?);
        if is_encrypted_bytes(&raw) {
            report.skipped_files.push(path);
            continue;
        }
        let ctx = DocContext::for_path(&rel, &rel);
        let sealed = encrypt_folder_doc_bytes(&raw, &manifest.folder_id, &fmk, &ctx)?;
        crate::store::write_atomic(&path, &sealed).map_err(|e| CryptoError::Io(e.to_string()))?;
        report.processed_files.push(path);
    }
    Ok((report, fmk))
}

pub fn encrypt_new_file_in_unlocked_folder(
    folder_dir: &Path,
    folder_id: &str,
    rel_in_folder: &str,
    doc_id: &str,
    plaintext: &[u8],
    cache: &mut SessionKeyCache,
) -> Result<PathBuf, CryptoError> {
    let safe_rel = validate_safe_rel(rel_in_folder)?;
    let fmk = *cache
        .get(&KeyScope::Folder(folder_id.to_string()))
        .ok_or_else(|| CryptoError::Locked(folder_id.to_string()))?;
    let fmk = Zeroizing::new(fmk);
    let rel_str = normalize_rel(&safe_rel.to_string_lossy());
    let ctx = DocContext::for_path(doc_id, &rel_str);
    let sealed = encrypt_folder_doc_bytes(plaintext, folder_id, &fmk, &ctx)?;
    let target = folder_dir.join(&safe_rel);
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        std::fs::create_dir_all(parent)?;
    }
    crate::store::write_atomic(&target, &sealed).map_err(|e| CryptoError::Io(e.to_string()))?;
    Ok(target)
}

pub fn decrypt_folder_recursive_permanently(
    folder_dir: &Path,
    password: &str,
) -> Result<FolderOpReport, CryptoError> {
    let (manifest, fmk) = unlock_folder_vault(folder_dir, password)?;
    let mut files = Vec::new();
    collect_note_files(folder_dir, folder_dir, &mut files)?;
    for (path, _) in &files {
        if crate::lock::lock_flag(path) {
            return Err(CryptoError::Io(format!("file is locked: {}", path.display())));
        }
    }
    let mut report = FolderOpReport::default();
    let mut decrypted_plan: Vec<(PathBuf, Zeroizing<Vec<u8>>)> = Vec::new();
    for (path, rel) in files {
        let raw = read_bounded_envelope(&path)?;
        if !is_encrypted_bytes(&raw) {
            report.skipped_files.push(path);
            continue;
        }
        let info = inspect_envelope(&raw)?;
        if info.mode != EnvelopeMode::Folder || info.folder_id.as_deref() != Some(manifest.folder_id.as_str()) {
            report.skipped_files.push(path);
            continue;
        }
        let expected = DocContext::new(&info.doc_id, &rel, &info.orig_ext);
        let plain = match decrypt_folder_doc_bytes(&raw, &manifest.folder_id, &fmk, Some(&expected)) {
            Ok(plain) => plain,
            Err(CryptoError::ContextMismatch { .. }) if is_sync_conflict_rel(&info.rel, &rel) => {
                let stored_ctx = DocContext::new(&info.doc_id, &info.rel, &info.orig_ext);
                decrypt_folder_doc_bytes(&raw, &manifest.folder_id, &fmk, Some(&stored_ctx))?
            }
            Err(e) => return Err(e),
        };
        decrypted_plan.push((path, plain));
    }
    for (path, plain) in decrypted_plan {
        crate::store::write_atomic(&path, &plain).map_err(|e| CryptoError::Io(e.to_string()))?;
        report.processed_files.push(path);
    }
    let manifest_path = folder_dir.join(FOLDER_MANIFEST_FILE);
    if manifest_path.exists() {
        std::fs::remove_file(&manifest_path)?;
    }
    Ok(report)
}

pub fn change_folder_password(
    folder_dir: &Path,
    old_password: &str,
    new_password: &str,
    params: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    if new_password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    let (manifest, fmk) = unlock_folder_vault(folder_dir, old_password)?;
    let next = wrap_folder_key(&manifest.folder_id, &fmk, new_password, params)?;
    let bytes = serde_json::to_vec_pretty(&next)
        .map_err(|e| CryptoError::CryptoFailure(format!("manifest serialization failed: {e}")))?;
    crate::store::write_atomic(&folder_dir.join(FOLDER_MANIFEST_FILE), &bytes)
        .map_err(|e| CryptoError::Io(e.to_string()))?;
    Ok(fmk)
}

pub fn rotate_folder_master_key(
    folder_dir: &Path,
    old_password: &str,
    new_password: &str,
    params: KdfParams,
) -> Result<(FolderOpReport, Zeroizing<[u8; KEY_LEN]>), CryptoError> {
    if new_password.is_empty() {
        return Err(CryptoError::EmptyPassword);
    }
    let (manifest, old_fmk) = unlock_folder_vault(folder_dir, old_password)?;
    let new_fmk = Zeroizing::new(random_bytes::<KEY_LEN>()?);
    let next_manifest = wrap_folder_key(&manifest.folder_id, &new_fmk, new_password, params)?;
    let next_manifest_bytes = serde_json::to_vec_pretty(&next_manifest)
        .map_err(|e| CryptoError::CryptoFailure(format!("manifest serialization failed: {e}")))?;

    let mut files = Vec::new();
    collect_note_files(folder_dir, folder_dir, &mut files)?;
    let mut staged: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut report = FolderOpReport::default();

    for (path, rel) in files {
        let raw = read_bounded_envelope(&path)?;
        if !is_encrypted_bytes(&raw) {
            report.skipped_files.push(path);
            continue;
        }
        let info = inspect_envelope(&raw)?;
        if info.mode != EnvelopeMode::Folder || info.folder_id.as_deref() != Some(manifest.folder_id.as_str()) {
            report.skipped_files.push(path);
            continue;
        }
        let ctx = DocContext::new(&info.doc_id, &rel, &info.orig_ext);
        let plain = decrypt_folder_doc_bytes(&raw, &manifest.folder_id, &old_fmk, Some(&ctx))?;
        let resealed = encrypt_folder_doc_bytes(&plain, &manifest.folder_id, &new_fmk, &ctx)?;
        staged.push((path, resealed));
    }

    let rotating_path = folder_dir.join(".omn-vault.rotating.json");
    crate::store::write_atomic(&rotating_path, &next_manifest_bytes)
        .map_err(|e| CryptoError::Io(e.to_string()))?;
    for (path, resealed) in staged {
        crate::store::write_atomic(&path, &resealed).map_err(|e| CryptoError::Io(e.to_string()))?;
        report.processed_files.push(path);
    }
    crate::store::write_atomic(&folder_dir.join(FOLDER_MANIFEST_FILE), &next_manifest_bytes)
        .map_err(|e| CryptoError::Io(e.to_string()))?;
    let _ = std::fs::remove_file(&rotating_path);
    Ok((report, new_fmk))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_kdf() -> KdfParams {
        KdfParams::fast_for_test()
    }

    #[test]
    fn standalone_encrypt_decrypt_roundtrip_md_and_xml() {
        for (ext, body) in [
            ("md", "# Secret Note\n\nAccount: alice@example.com\n"),
            ("xml", "<?xml version=\"1.0\"?><document><title>机密</title><p>敏感内容</p></document>"),
        ] {
            let ctx = DocContext::new("doc-42", format!("Private/Secret.{ext}"), ext);
            let (sealed, cached_key) = encrypt_bytes(body.as_bytes(), "correct-horse-battery", &ctx, test_kdf()).unwrap();
            assert!(is_encrypted_bytes(&sealed));
            assert!(safe_search_text(&sealed).is_none());
            assert!(!String::from_utf8_lossy(&sealed).contains("alice@example.com"));
            assert!(!String::from_utf8_lossy(&sealed).contains("敏感内容"));

            let info = inspect_envelope(&sealed).unwrap();
            assert_eq!(info.version, ENVELOPE_VERSION);
            assert_eq!(info.mode, EnvelopeMode::Standalone);
            assert_eq!(info.doc_id, "doc-42");
            assert_eq!(info.rel, format!("Private/Secret.{ext}"));
            assert_eq!(info.orig_ext, ext);

            let plain = decrypt_bytes(&sealed, "correct-horse-battery", Some(&ctx)).unwrap();
            assert_eq!(plain.as_slice(), body.as_bytes());

            let plain_cached = decrypt_bytes_with_key(&sealed, &cached_key, Some(&ctx)).unwrap();
            assert_eq!(plain_cached.as_slice(), body.as_bytes());

            assert!(verify_envelope_password(&sealed, "correct-horse-battery").unwrap());
            assert!(!verify_envelope_password(&sealed, "wrong-password").unwrap());
        }
    }

    #[test]
    fn wrong_password_returns_clean_wrong_password_error() {
        let ctx = DocContext::for_path("id-1", "Diary.md");
        let (sealed, _) = encrypt_bytes(b"my diary", "right-secret-123", &ctx, test_kdf()).unwrap();
        let err = decrypt_bytes(&sealed, "wrong-secret-123", Some(&ctx)).unwrap_err();
        assert_eq!(err, CryptoError::WrongPassword);
        assert_eq!(
            decrypt_bytes(&sealed, "", Some(&ctx)).unwrap_err(),
            CryptoError::EmptyPassword
        );
    }

    #[test]
    fn tampered_ciphertext_header_and_context_swap_are_rejected() {
        let ctx = DocContext::for_path("doc-a", "Work/Contract.md");
        let (sealed, _) = encrypt_bytes(b"signed contract", "pass-9999", &ctx, test_kdf()).unwrap();

        let mut tampered_ct = sealed.clone();
        let last_non_ws = tampered_ct.iter().rposition(|b| !b.is_ascii_whitespace()).unwrap();
        tampered_ct[last_non_ws] = if tampered_ct[last_non_ws] == b'A' { b'B' } else { b'A' };
        let err = decrypt_bytes(&tampered_ct, "pass-9999", Some(&ctx)).unwrap_err();
        assert!(matches!(err, CryptoError::TamperedOrCorrupted(_) | CryptoError::MalformedEnvelope(_)));

        let header_tampered = String::from_utf8(sealed.clone())
            .unwrap()
            .replace("\"orig_ext\":\"md\"", "\"orig_ext\":\"xml\"")
            .into_bytes();
        let err_hdr = decrypt_bytes(&header_tampered, "pass-9999", Some(&ctx)).unwrap_err();
        assert!(matches!(err_hdr, CryptoError::TamperedOrCorrupted(_)));

        let swapped_ctx = DocContext::for_path("doc-b", "Work/Other.md");
        let err_swap = decrypt_bytes(&sealed, "pass-9999", Some(&swapped_ctx)).unwrap_err();
        assert!(matches!(err_swap, CryptoError::ContextMismatch { .. }));
    }

    #[test]
    fn atomic_file_encrypt_save_change_password_and_decrypt_roundtrip() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-file");
        let p = dir.join("Secret.md");
        std::fs::write(&p, "# Top Secret\nv1").unwrap();
        let ctx = DocContext::for_path("doc-secret", "Secret.md");

        let key1 = encrypt_file_atomic(&p, "old-pass-1234", &ctx, test_kdf()).unwrap();
        assert!(is_encrypted_file(&p));
        assert_eq!(
            encrypt_file_atomic(&p, "old-pass-1234", &ctx, test_kdf()).unwrap_err(),
            CryptoError::AlreadyEncrypted
        );

        save_encrypted_file_atomic(&p, b"# Top Secret\nv2 updated", &key1, &ctx).unwrap();
        let (plain, _) = decrypt_file_to_memory(&p, "old-pass-1234", Some(&ctx)).unwrap();
        assert_eq!(plain.as_slice(), b"# Top Secret\nv2 updated");

        let key2 = change_file_password_atomic(&p, "old-pass-1234", "new-pass-5678", Some(&ctx), test_kdf()).unwrap();
        assert_eq!(
            decrypt_file_to_memory(&p, "old-pass-1234", Some(&ctx)).unwrap_err(),
            CryptoError::WrongPassword
        );
        let (plain2, _) = decrypt_file_to_memory(&p, "new-pass-5678", Some(&ctx)).unwrap();
        assert_eq!(plain2.as_slice(), b"# Top Secret\nv2 updated");

        save_encrypted_file_atomic(&p, b"# Top Secret\nv3", &key2, &ctx).unwrap();
        decrypt_file_permanently_atomic(&p, "new-pass-5678", Some(&ctx)).unwrap();
        assert!(!is_encrypted_file(&p));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "# Top Secret\nv3");
    }

    #[test]
    fn reencrypt_and_save_reject_stale_cached_key_after_external_rekey() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-stale-key");
        let p = dir.join("Synced.md");
        std::fs::write(&p, "# Synced v1").unwrap();
        let ctx = DocContext::for_path("doc-sync", "Synced.md");

        let stale_key = encrypt_file_atomic(&p, "pass-device-a", &ctx, test_kdf()).unwrap();
        let _new_key = change_file_password_atomic(
            &p,
            "pass-device-a",
            "pass-device-b",
            Some(&ctx),
            test_kdf(),
        )
        .unwrap();

        let err = save_encrypted_file_atomic(&p, b"# Overwrite with stale key", &stale_key, &ctx)
            .unwrap_err();
        assert!(matches!(err, CryptoError::TamperedOrCorrupted(_)));

        let raw_on_disk = std::fs::read(&p).unwrap();
        let err_mem = reencrypt_standalone_with_key(&raw_on_disk, b"# Stale", &stale_key, &ctx)
            .unwrap_err();
        assert!(matches!(err_mem, CryptoError::TamperedOrCorrupted(_)));

        let (plain, _) = decrypt_file_to_memory(&p, "pass-device-b", Some(&ctx)).unwrap();
        assert_eq!(plain.as_slice(), b"# Synced v1");
    }

    #[test]
    fn folder_encryption_new_notes_password_rotation_and_permanent_decrypt() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-folder");
        let vault = dir.join("Private");
        let sub = vault.join("2026");
        std::fs::create_dir_all(&sub).unwrap();
        let f1 = vault.join("Keys.md");
        let f2 = sub.join("Bank.xml");
        std::fs::write(&f1, "# Keys\nssh-key").unwrap();
        std::fs::write(&f2, "<document><title>Bank</title></document>").unwrap();

        let (report, fmk) = encrypt_folder_recursive(&vault, "vault-1", "folder-pass-1", test_kdf()).unwrap();
        assert_eq!(report.processed_files.len(), 2);
        assert!(is_folder_encrypted(&vault));
        assert_eq!(find_enclosing_vault(dir.path(), &f2), Some(vault.clone()));
        assert!(is_encrypted_file(&f1));
        assert!(is_encrypted_file(&f2));
        assert!(!std::fs::read_to_string(&f1).unwrap().contains("ssh-key"));

        assert!(verify_folder_password(&vault, "folder-pass-1").unwrap());
        assert!(!verify_folder_password(&vault, "wrong-folder-pass").unwrap());

        let mut cache = SessionKeyCache::new(None);
        assert!(matches!(
            encrypt_new_file_in_unlocked_folder(&vault, "vault-1", "New.md", "New.md", b"# New", &mut cache),
            Err(CryptoError::Locked(_))
        ));

        cache.unlock_folder("vault-1", fmk);
        let new_file = encrypt_new_file_in_unlocked_folder(
            &vault,
            "vault-1",
            "2026/Added.md",
            "2026/Added.md",
            b"# Added while unlocked",
            &mut cache,
        )
        .unwrap();
        assert!(is_encrypted_file(&new_file));

        assert!(matches!(
            encrypt_new_file_in_unlocked_folder(&vault, "vault-1", "../escape.md", "x", b"bad", &mut cache),
            Err(CryptoError::InvalidPath(_))
        ));

        let ctx_added = DocContext::for_path("2026/Added.md", "2026/Added.md");
        let cached_fmk = *cache.get(&KeyScope::Folder("vault-1".into())).unwrap();
        let dec_added = decrypt_folder_doc_bytes(
            &std::fs::read(&new_file).unwrap(),
            "vault-1",
            &cached_fmk,
            Some(&ctx_added),
        )
        .unwrap();
        assert_eq!(dec_added.as_slice(), b"# Added while unlocked");

        change_folder_password(&vault, "folder-pass-1", "folder-pass-2", test_kdf()).unwrap();
        assert!(!verify_folder_password(&vault, "folder-pass-1").unwrap());
        assert!(verify_folder_password(&vault, "folder-pass-2").unwrap());

        let (rot_report, rotated_fmk) =
            rotate_folder_master_key(&vault, "folder-pass-2", "folder-pass-3", test_kdf()).unwrap();
        assert_eq!(rot_report.processed_files.len(), 3);
        cache.unlock_folder("vault-1", rotated_fmk);
        let cached_rot_fmk = *cache.get(&KeyScope::Folder("vault-1".into())).unwrap();
        let dec_after_rot = decrypt_folder_doc_bytes(
            &std::fs::read(&new_file).unwrap(),
            "vault-1",
            &cached_rot_fmk,
            Some(&ctx_added),
        )
        .unwrap();
        assert_eq!(dec_after_rot.as_slice(), b"# Added while unlocked");

        let dec_report = decrypt_folder_recursive_permanently(&vault, "folder-pass-3").unwrap();
        assert_eq!(dec_report.processed_files.len(), 3);
        assert!(!is_folder_encrypted(&vault));
        assert!(!is_encrypted_file(&f1));
        assert!(!is_encrypted_file(&f2));
        assert!(!is_encrypted_file(&new_file));
        assert_eq!(std::fs::read_to_string(&f1).unwrap(), "# Keys\nssh-key");
        assert_eq!(std::fs::read_to_string(&new_file).unwrap(), "# Added while unlocked");
    }

    #[test]
    fn session_key_cache_locks_explicitly_and_expires_on_idle_timeout() {
        let t0 = Instant::now();
        let mut cache = SessionKeyCache::new(Some(Duration::from_secs(60)));
        let scope_doc = KeyScope::Document("doc-1".into());
        let scope_folder = KeyScope::Folder("folder-1".into());

        cache.insert_at(scope_doc.clone(), Zeroizing::new([7u8; KEY_LEN]), None, t0);
        cache.insert_at(scope_folder.clone(), Zeroizing::new([9u8; KEY_LEN]), None, t0);
        assert_eq!(cache.unlocked_count(), 2);

        let t30 = t0 + Duration::from_secs(30);
        assert_eq!(cache.get_at(&scope_doc, t30), Some(&[7u8; KEY_LEN]));

        let t70 = t0 + Duration::from_secs(70);
        assert!(!cache.is_unlocked_at(&scope_folder, t70), "folder timed out after 60s idle");
        assert!(cache.is_unlocked_at(&scope_doc, t70), "doc refreshed last_used at t=30s");

        let t100 = t0 + Duration::from_secs(100);
        assert_eq!(cache.evict_expired_at(t100), 1);
        assert_eq!(cache.unlocked_count(), 0);

        cache.unlock_document("doc-2", Zeroizing::new([3u8; KEY_LEN]));
        assert_eq!(cache.lock_all(), 1);
        assert_eq!(cache.unlocked_count(), 0);
    }

    #[test]
    fn secret_string_redacts_debug_and_validates_kdf_bounds() {
        let s = SecretString::new("super-secret-password");
        assert_eq!(format!("{s:?}"), "SecretString([REDACTED])");
        assert_eq!(s, SecretString::new("super-secret-password"));
        assert_ne!(s, SecretString::new("other"));

        let bad = KdfParams { m_kib: 128, t_cost: 1, p_cost: 1 };
        assert!(matches!(bad.validate(), Err(CryptoError::WeakKdfParams(_))));
        let bad_p = KdfParams { m_kib: 4096, t_cost: 1, p_cost: 0 };
        assert!(matches!(bad_p.validate(), Err(CryptoError::WeakKdfParams(_))));
    }

    #[test]
    fn empty_document_and_crlf_line_endings_roundtrip() {
        let ctx = DocContext::for_path("empty-doc", "Empty.md");
        let (sealed, _) = encrypt_bytes(b"", "empty-pass-123", &ctx, test_kdf()).unwrap();
        let crlf = String::from_utf8(sealed).unwrap().replace('\n', "\r\n").into_bytes();
        assert!(is_encrypted_bytes(&crlf));
        let plain = decrypt_bytes(&crlf, "empty-pass-123", Some(&ctx)).unwrap();
        assert!(plain.is_empty());
    }

    #[test]
    fn rebind_context_updates_aad_after_rename_for_standalone_and_folder() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-rebind");
        let p1 = dir.join("Old.md");
        let p2 = dir.join("New.md");
        std::fs::write(&p1, "# Renamed Note").unwrap();

        let old_ctx = DocContext::for_path("doc-r", "Old.md");
        let new_ctx = DocContext::for_path("doc-r", "New.md");
        let key = encrypt_file_atomic(&p1, "rename-pass-9", &old_ctx, test_kdf()).unwrap();
        std::fs::rename(&p1, &p2).unwrap();
        assert!(matches!(
            decrypt_file_to_memory(&p2, "rename-pass-9", Some(&new_ctx)),
            Err(CryptoError::ContextMismatch { .. })
        ));
        rebind_file_context_atomic(&p2, &key, &old_ctx, &new_ctx).unwrap();
        let (plain, _) = decrypt_file_to_memory(&p2, "rename-pass-9", Some(&new_ctx)).unwrap();
        assert_eq!(plain.as_slice(), b"# Renamed Note");

        let vault = dir.join("Vault");
        std::fs::create_dir_all(&vault).unwrap();
        let (_, fmk) = create_folder_vault(&vault, "vf1", "vault-pass-9", test_kdf()).unwrap();
        let fp1 = vault.join("A.md");
        let fp2 = vault.join("B.md");
        let f_old = DocContext::for_path("A.md", "A.md");
        let f_new = DocContext::for_path("B.md", "B.md");
        let sealed = encrypt_folder_doc_bytes(b"# Folder Note", "vf1", &fmk, &f_old).unwrap();
        crate::store::write_atomic(&fp1, &sealed).unwrap();
        std::fs::rename(&fp1, &fp2).unwrap();
        rebind_folder_file_context_atomic(&fp2, "vf1", &fmk, &f_old, &f_new).unwrap();
        let dec = decrypt_folder_doc_bytes(&std::fs::read(&fp2).unwrap(), "vf1", &fmk, Some(&f_new)).unwrap();
        assert_eq!(dec.as_slice(), b"# Folder Note");
    }

    #[test]
    fn shared_key_cache_works_across_threads_and_wipes_on_lock_all() {
        let cache = std::sync::Arc::new(SharedKeyCache::new(None));
        let c2 = cache.clone();
        std::thread::spawn(move || {
            c2.with(|c| c.unlock_document("d-thread", Zeroizing::new([42u8; KEY_LEN])));
        })
        .join()
        .unwrap();
        let got = cache.with(|c| c.get(&KeyScope::Document("d-thread".into())).copied());
        assert_eq!(got, Some([42u8; KEY_LEN]));
        assert_eq!(cache.lock_all(), 1);
        assert_eq!(cache.with(|c| c.unlocked_count()), 0);
    }

    #[test]
    fn folder_operations_preserve_unrelated_standalone_encrypted_files() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-mixed");
        let vault = dir.join("Mixed");
        std::fs::create_dir_all(&vault).unwrap();
        let plain_note = vault.join("FolderNote.md");
        let standalone_note = vault.join("OwnSecret.md");
        std::fs::write(&plain_note, "# Folder plain").unwrap();
        std::fs::write(&standalone_note, "# Own standalone secret").unwrap();

        let standalone_ctx = DocContext::for_path("own-1", "OwnSecret.md");
        encrypt_file_atomic(&standalone_note, "standalone-only-pass", &standalone_ctx, test_kdf()).unwrap();

        let (enc_rep, _) = encrypt_folder_recursive(&vault, "mix-1", "folder-pass-x", test_kdf()).unwrap();
        assert_eq!(enc_rep.processed_files.len(), 1);
        assert_eq!(enc_rep.skipped_files.len(), 1);

        let dec_rep = decrypt_folder_recursive_permanently(&vault, "folder-pass-x").unwrap();
        assert_eq!(dec_rep.processed_files.len(), 1);
        assert_eq!(dec_rep.skipped_files.len(), 1);
        assert_eq!(std::fs::read_to_string(&plain_note).unwrap(), "# Folder plain");
        assert!(is_encrypted_file(&standalone_note));
        let (own_plain, _) = decrypt_file_to_memory(&standalone_note, "standalone-only-pass", Some(&standalone_ctx)).unwrap();
        assert_eq!(own_plain.as_slice(), b"# Own standalone secret");
    }

    #[test]
    fn folder_encryption_covers_excalidraw_and_cache_reports_expiry() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-board-expiry");
        let vault = dir.join("BoardVault");
        std::fs::create_dir_all(&vault).unwrap();
        let board = vault.join("Canvas.excalidraw");
        let raw_board = r#"{"type":"excalidraw","elements":[{"id":"1","text":"SECRET_BOARD"}]}"#;
        std::fs::write(&board, raw_board).unwrap();

        let (enc_rep, _) = encrypt_folder_recursive(&vault, "bv-1", "board-vault-pass", test_kdf()).unwrap();
        assert_eq!(enc_rep.processed_files.len(), 1);
        assert!(is_encrypted_file(&board));
        assert!(!String::from_utf8_lossy(&std::fs::read(&board).unwrap()).contains("SECRET_BOARD"));

        let dec_rep = decrypt_folder_recursive_permanently(&vault, "board-vault-pass").unwrap();
        assert_eq!(dec_rep.processed_files.len(), 1);
        assert_eq!(std::fs::read_to_string(&board).unwrap(), raw_board);

        let now = std::time::Instant::now();
        let mut cache = SessionKeyCache::new(Some(std::time::Duration::from_secs(30)));
        cache.unlock_document("d-exp", Zeroizing::new([7u8; KEY_LEN]));
        assert!(!cache.has_expired_at(now));
        assert!(cache.has_expired_at(now + std::time::Duration::from_secs(31)));
        assert_eq!(cache.evict_expired_at(now + std::time::Duration::from_secs(31)), 1);
        assert!(!cache.has_expired_at(now + std::time::Duration::from_secs(32)));
    }

    #[test]
    fn folder_decrypt_covers_markdown_extensions_conflict_copies_and_is_all_or_nothing() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-r2-folder-dec");
        let vault = dir.join("Vault");
        std::fs::create_dir_all(&vault).unwrap();
        let mdx = vault.join("Guide.mdx");
        let markdown = vault.join("Long.markdown");
        std::fs::write(&mdx, "# MDX secret").unwrap();
        std::fs::write(&markdown, "# Markdown secret").unwrap();

        let (enc_rep, _) = encrypt_folder_recursive(&vault, "vf-ext", "vault-pass-ext", test_kdf()).unwrap();
        assert_eq!(enc_rep.processed_files.len(), 2);
        assert!(is_encrypted_file(&mdx) && is_encrypted_file(&markdown));

        let conflict = vault.join("Guide (conflict · iPad · 11-22 14.30).mdx");
        std::fs::copy(&mdx, &conflict).unwrap();

        let bogus = vault.join("Tampered.md");
        std::fs::copy(&mdx, &bogus).unwrap();
        assert!(decrypt_folder_recursive_permanently(&vault, "vault-pass-ext").is_err());
        assert!(is_encrypted_file(&mdx), "failed decrypt must not partially decrypt earlier files");
        assert!(is_encrypted_file(&markdown));
        assert!(is_folder_encrypted(&vault), "manifest must remain on failure");
        std::fs::remove_file(&bogus).unwrap();

        let dec_rep = decrypt_folder_recursive_permanently(&vault, "vault-pass-ext").unwrap();
        assert_eq!(dec_rep.processed_files.len(), 3);
        assert!(!is_folder_encrypted(&vault));
        assert_eq!(std::fs::read_to_string(&mdx).unwrap(), "# MDX secret");
        assert_eq!(std::fs::read_to_string(&markdown).unwrap(), "# Markdown secret");
        assert_eq!(std::fs::read_to_string(&conflict).unwrap(), "# MDX secret");
    }

    #[test]
    fn nested_folder_vaults_are_rejected_in_both_directions() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-no-nest");
        let outer = dir.join("Outer");
        let inner = outer.join("Inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(outer.join("Top.md"), "# Top").unwrap();
        std::fs::write(inner.join("Sub.md"), "# Sub").unwrap();

        encrypt_folder_recursive(&outer, "v-outer", "outer-pass-1", test_kdf()).unwrap();
        assert!(encrypt_folder_recursive(&inner, "v-inner", "inner-pass-1", test_kdf()).is_err());
        assert!(create_folder_vault(&inner, "v-inner", "inner-pass-1", test_kdf()).is_err());
        assert!(!is_folder_encrypted(&inner));

        decrypt_folder_recursive_permanently(&outer, "outer-pass-1").unwrap();
        encrypt_folder_recursive(&inner, "v-inner", "inner-pass-1", test_kdf()).unwrap();
        assert!(encrypt_folder_recursive(&outer, "v-outer", "outer-pass-1", test_kdf()).is_err());
        assert!(create_folder_vault(&outer, "v-outer", "outer-pass-1", test_kdf()).is_err());
        assert!(!is_folder_encrypted(&outer));
    }

    #[test]
    fn header_only_inspect_does_not_decode_ciphertext_body() {
        let dir = crate::vfs::TestDir::new("fdl-crypto-hdr-only");
        let ctx = DocContext::new("doc-hdr", "Big/Note.md", "md");
        let (sealed, _) = encrypt_bytes(b"hello", "hdr-pass-123", &ctx, test_kdf()).unwrap();
        let header_end = sealed
            .iter()
            .enumerate()
            .filter(|(_, b)| **b == b'\n')
            .nth(1)
            .map(|(i, _)| i + 1)
            .unwrap();
        let mut fake_body = sealed[..header_end].to_vec();
        fake_body.extend_from_slice(b"!!!NOT_BASE64_BODY!!!\n");

        let info_mem = inspect_envelope(&fake_body).unwrap();
        assert_eq!(info_mem.doc_id, "doc-hdr");
        assert_eq!(info_mem.rel, "Big/Note.md");

        let p = dir.join("Note.md");
        std::fs::write(&p, &fake_body).unwrap();
        let info_file = inspect_file(&p).unwrap().unwrap();
        assert_eq!(info_file, info_mem);
    }
}
