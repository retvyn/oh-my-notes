use super::crypt::{self, CRYPT_HEADER_KEY, EncryptedBackend};
use super::dropbox::DropboxClient;
use super::gdrive::GoogleDriveClient;
use super::onedrive::OneDriveClient;
use super::s3::{S3Client, S3Config};
use super::webdav::{WebDavClient, WebDavConfig};
use super::safe_path;
use super::ureq_http::extract_host_from_authority;
pub(crate) use super::ureq_http::{HTTP_CANCELLED, HttpPool, HttpResp, HttpResponseMeta, HttpStreamResp, current_http_cancel, is_http_cancelled, with_http_cancel};
use crate::merge_file::{FileMerge, Kind, merge_file};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

const CONFIG_FILE: &str = "storage-sync.json";
const STATE_FILE: &str = "storage-sync-state.json";
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
const STORAGE_KEYCHAIN_SERVICE: &str = "app.ohmynotes.storage-sync";
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
const LEGACY_STORAGE_KEYCHAIN_SERVICE: &str = "app.ohmynote.storage-sync";

pub const GLOBAL_SECRET_ID: &str = "__global__";
pub const SECRET_S3_ACCESS_KEY: &str = "s3_access_key";
pub const SECRET_S3_SECRET_KEY: &str = "s3_secret_key";
pub const SECRET_WEBDAV_PASSWORD: &str = "webdav_password";
pub const SECRET_OAUTH_CLIENT_SECRET: &str = "oauth_client_secret";
pub const SECRET_OAUTH_TOKENS: &str = "oauth_tokens";
pub const SECRET_ENCRYPTION_PASSPHRASE: &str = "encryption_passphrase";

pub const ALL_SECRET_FIELDS: [&str; 6] = [
    SECRET_S3_ACCESS_KEY,
    SECRET_S3_SECRET_KEY,
    SECRET_WEBDAV_PASSWORD,
    SECRET_OAUTH_CLIENT_SECRET,
    SECRET_OAUTH_TOKENS,
    SECRET_ENCRYPTION_PASSPHRASE,
];

pub type BackendId = String;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OAuthTokenSet {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64,
    pub token_type: String,
    pub scope: String,
}

impl OAuthTokenSet {
    pub fn is_empty(&self) -> bool {
        self.access_token.trim().is_empty() && self.refresh_token.trim().is_empty()
    }

    pub fn is_expired(&self, now_secs: u64, skew_secs: u64) -> bool {
        if self.access_token.trim().is_empty() { return true; }
        self.expires_at > 0 && now_secs.saturating_add(skew_secs) >= self.expires_at
    }
}

fn validate_remote_rel_path(raw: &str, label: &str) -> Result<(), String> {
    if raw.contains('\\') {
        return Err(format!("{label} remote path must use '/' separators"));
    }
    for seg in raw.trim().split('/').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            return Err(format!("{label} remote path must not contain '.' or '..' segments"));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GoogleDriveConfig {
    pub client_id: String,
    pub remote_path: String,
    pub use_app_data: bool,
    pub account_email: String,
    pub root_folder_id: String,
    pub drive_id: String,
    pub drive_name: String,
    pub folder_name: String,
}

fn effective_env_client_id(own: &str, primary: Option<&str>, legacy: Option<&str>) -> String {
    let own = own.trim();
    if !own.is_empty() { return own.to_string(); }
    primary.or(legacy).unwrap_or("").trim().to_string()
}

fn validate_id_token(raw: &str, label: &str) -> Result<(), String> {
    if raw.trim().chars().any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#')) {
        return Err(format!("{label} contains invalid characters"));
    }
    Ok(())
}

fn write_json_file<T: Serialize>(path: &Path, val: &T, label: &str, mode_0600: bool) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {label} dir {}: {e}", parent.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(val).map_err(|e| format!("serialize {label}: {e}"))?;
    crate::store::write_atomic(path, &bytes).map_err(|e| format!("save {label}: {e}"))?;
    #[cfg(unix)]
    if mode_0600 {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = mode_0600;
    Ok(())
}

impl GoogleDriveConfig {
    pub fn effective_client_id(&self) -> String {
        effective_env_client_id(&self.client_id, option_env!("OH_MY_NOTES_GDRIVE_CLIENT_ID"), option_env!("OH_MY_NOTE_GDRIVE_CLIENT_ID"))
    }

    pub fn effective_drive_id(&self) -> Option<&str> {
        (!self.use_app_data).then(|| self.drive_id.trim()).filter(|s| !s.is_empty())
    }

    pub fn effective_root_folder_id(&self) -> Option<&str> {
        (!self.use_app_data).then(|| self.root_folder_id.trim()).filter(|s| !s.is_empty())
    }

    pub fn is_shared_drive(&self) -> bool { self.effective_drive_id().is_some() }

    pub fn has_explicit_folder(&self) -> bool { self.effective_root_folder_id().is_some() }

    pub fn normalized_remote_path(&self) -> String {
        let p = self.remote_path.trim().trim_matches('/');
        if !p.is_empty() {
            p.to_string()
        } else if self.effective_drive_id().is_none() && self.effective_root_folder_id().is_none() {
            "OhMyNotes".to_string()
        } else {
            String::new()
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_remote_rel_path(&self.remote_path, "Google Drive")?;
        validate_id_token(&self.drive_id, "Google Drive Shared Drive ID")?;
        validate_id_token(&self.root_folder_id, "Google Drive folder ID")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OneDriveConfig {
    pub client_id: String,
    pub tenant: String,
    pub remote_path: String,
    pub use_app_folder: bool,
    pub account_email: String,
}

impl Default for OneDriveConfig {
    fn default() -> Self {
        Self { client_id: String::new(), tenant: String::new(), remote_path: "OhMyNotes".to_string(), use_app_folder: true, account_email: String::new() }
    }
}

impl OneDriveConfig {
    pub fn effective_client_id(&self) -> String {
        effective_env_client_id(&self.client_id, option_env!("OH_MY_NOTES_ONEDRIVE_CLIENT_ID"), option_env!("OH_MY_NOTE_ONEDRIVE_CLIENT_ID"))
    }

    pub fn effective_tenant(&self) -> String {
        let t = self.tenant.trim();
        if t.is_empty() { "common".to_string() } else { t.to_string() }
    }

    pub fn normalized_remote_path(&self) -> String { self.remote_path.trim().trim_matches('/').to_string() }

    pub fn validate(&self) -> Result<(), String> {
        validate_remote_rel_path(&self.remote_path, "OneDrive")?;
        validate_id_token(&self.tenant, "OneDrive tenant")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DropboxConfig {
    pub client_id: String,
    pub remote_path: String,
    pub redirect_port: u16,
    pub account_email: String,
}

impl Default for DropboxConfig {
    fn default() -> Self {
        Self { client_id: String::new(), remote_path: String::new(), redirect_port: 53682, account_email: String::new() }
    }
}

impl DropboxConfig {
    pub fn effective_client_id(&self) -> String {
        effective_env_client_id(&self.client_id, option_env!("OH_MY_NOTES_DROPBOX_CLIENT_ID"), option_env!("OH_MY_NOTE_DROPBOX_CLIENT_ID"))
    }

    pub fn normalized_remote_path(&self) -> String {
        let p = self.remote_path.trim().trim_matches('/');
        if p.is_empty() { String::new() } else { format!("/{p}") }
    }

    pub fn validate(&self) -> Result<(), String> { validate_remote_rel_path(&self.remote_path, "Dropbox") }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncDirection {
    #[default]
    Bidirectional,
    IncrementalPushOnly,
    IncrementalPullOnly,
    IncrementalPushAndDelete,
    IncrementalPullAndDelete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictStrategy {
    #[default]
    SmartMerge,
    KeepBoth,
    KeepNewer,
    KeepLarger,
    KeepLocal,
    KeepRemote,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncryptionMode {
    #[default]
    None,
    OmnE2ee,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncryptionConfig {
    pub mode: EncryptionMode,
    pub encrypt_filenames: bool,
}

impl Default for EncryptionConfig {
    fn default() -> Self {
        Self {
            mode: EncryptionMode::None,
            encrypt_filenames: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BackendConfig {
    S3(S3Config),
    WebDav(WebDavConfig),
    GoogleDrive(GoogleDriveConfig),
    OneDrive(OneDriveConfig),
    Dropbox(DropboxConfig),
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self::S3(S3Config::default())
    }
}

impl BackendConfig {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::S3(_) => "s3",
            Self::WebDav(_) => "webdav",
            Self::GoogleDrive(_) => "google_drive",
            Self::OneDrive(_) => "one_drive",
            Self::Dropbox(_) => "dropbox",
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::S3(c) => c.validate(),
            Self::WebDav(c) => c.validate(),
            Self::GoogleDrive(c) => c.validate(),
            Self::OneDrive(c) => c.validate(),
            Self::Dropbox(c) => c.validate(),
        }
    }
}

pub const MULTI_CONFIG_VERSION: u32 = 3;
pub const DEFAULT_LOCAL_HISTORY_KEEP_COUNT: u32 = 10;
pub const LOCAL_HISTORY_KEEP_COUNTS: [u32; 6] = [1, 3, 5, 10, 20, 50];

fn default_local_history_keep_count() -> u32 {
    DEFAULT_LOCAL_HISTORY_KEEP_COUNT
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlobalSyncSettings {
    pub direction: SyncDirection,
    pub conflict: ConflictStrategy,
    pub encryption: EncryptionConfig,
    pub protect_modify_percentage: u8,
    pub accurate_mtime: bool,
    pub sync_underscore_items: bool,
    pub auto_sync_mins: u32,
    pub sync_on_save: bool,
    pub sync_on_save_delay_secs: u64,
    pub show_status_bar: bool,
    #[serde(default)]
    pub prefer_remote_history: bool,
    #[serde(default = "default_local_history_keep_count")]
    pub local_history_keep_count: u32,
}

impl Default for GlobalSyncSettings {
    fn default() -> Self {
        Self {
            direction: SyncDirection::Bidirectional,
            conflict: ConflictStrategy::SmartMerge,
            encryption: EncryptionConfig::default(),
            protect_modify_percentage: 50,
            accurate_mtime: true,
            sync_underscore_items: true,
            auto_sync_mins: 0,
            sync_on_save: false,
            sync_on_save_delay_secs: 5,
            show_status_bar: true,
            prefer_remote_history: false,
            local_history_keep_count: DEFAULT_LOCAL_HISTORY_KEEP_COUNT,
        }
    }
}

impl GlobalSyncSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.protect_modify_percentage == 0 || self.protect_modify_percentage > 100 {
            return Err("protect_modify_percentage must be between 1 and 100".to_string());
        }
        if self.prefer_remote_history && self.local_history_keep_count == 0 {
            return Err("local_history_keep_count must be at least 1 when remote history is enabled".to_string());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncProfile {
    pub id: BackendId,
    pub name: String,
    pub enabled: bool,
    pub backend: BackendConfig,
}

impl Default for SyncProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            backend: BackendConfig::default(),
        }
    }
}

impl SyncProfile {
    pub fn new(name: impl Into<String>, backend: BackendConfig) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            enabled: true,
            backend,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("sync backend id must not be empty".to_string());
        }
        self.backend.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MultiSyncConfig {
    pub version: u32,
    pub vault_path: String,
    pub settings: GlobalSyncSettings,
    pub profiles: Vec<SyncProfile>,
}

impl Default for MultiSyncConfig {
    fn default() -> Self {
        Self {
            version: MULTI_CONFIG_VERSION,
            vault_path: String::new(),
            settings: GlobalSyncSettings::default(),
            profiles: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectSide {
    Local,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SyncError {
    ProtectAborted {
        side: ProtectSide,
        affected: usize,
        total: usize,
        percent: u8,
        threshold: u8,
        deletes: usize,
        overwrites: usize,
    },
    AuthRequired(String),
    EncryptionMismatch(String),
    ConfigInvalid(String),
    Cancelled,
    Backend(String),
    Local(String),
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProtectAborted { side, affected, total, percent, threshold, deletes, overwrites } => {
                let side_name = match side { ProtectSide::Local => "local", ProtectSide::Remote => "remote" };
                write!(f, "sync aborted by safety guard: {affected}/{total} {side_name} files ({percent}% >= {threshold}% limit; {deletes} delete, {overwrites} overwrite)")
            }
            Self::AuthRequired(m) => write!(f, "authentication required: {m}"),
            Self::EncryptionMismatch(m) => write!(f, "encryption error: {m}"),
            Self::ConfigInvalid(m) => write!(f, "invalid configuration: {m}"),
            Self::Cancelled => write!(f, "sync cancelled"),
            Self::Backend(m) => write!(f, "{m}"),
            Self::Local(m) => write!(f, "local error: {m}"),
        }
    }
}

impl std::error::Error for SyncError {}

impl From<SyncError> for String {
    fn from(e: SyncError) -> Self {
        e.to_string()
    }
}

#[derive(Clone)]
enum SecretKind {
    Keychain { fallback: PathBuf, lock: Arc<Mutex<()>> },
    FileOnly { file: PathBuf, lock: Arc<Mutex<()>> },
    Memory(Arc<Mutex<BTreeMap<String, String>>>),
}

#[derive(Clone)]
pub struct SecretStore {
    kind: SecretKind,
}

impl SecretStore {
    pub fn system() -> Self {
        let fallback = crate::store::local_data_dir().join("storage-sync").join("secrets.json");
        let isolated = cfg!(test)
            || crate::app_dirs::home_env().is_some()
            || crate::app_dirs::portable().is_some();
        if isolated {
            Self::file_only(fallback)
        } else {
            Self { kind: SecretKind::Keychain { fallback, lock: Arc::new(Mutex::new(())) } }
        }
    }

    pub fn file_only(file: PathBuf) -> Self {
        Self { kind: SecretKind::FileOnly { file, lock: Arc::new(Mutex::new(())) } }
    }

    pub fn memory() -> Self {
        Self { kind: SecretKind::Memory(Arc::new(Mutex::new(BTreeMap::new()))) }
    }

    fn account_key(backend_id: &str, field: &str) -> String {
        format!("{backend_id}/{field}")
    }

    fn try_read_file_map(path: &Path) -> Result<BTreeMap<String, String>, String> {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b)
                .map_err(|e| format!("parse secrets file {}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(format!("read secrets file {}: {e}", path.display())),
        }
    }

    fn write_file_map(path: &Path, map: &BTreeMap<String, String>) -> Result<(), String> {
        write_json_file(path, map, "secrets", true)
    }

    fn update_file_map(path: &Path, lock: &Mutex<()>, require_exists: bool, f: impl FnOnce(&mut BTreeMap<String, String>) -> bool) -> Result<(), String> {
        let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
        if require_exists && !path.exists() { return Ok(()); }
        let mut map = Self::try_read_file_map(path)?;
        if f(&mut map) {
            Self::write_file_map(path, &map)?;
        }
        Ok(())
    }

    #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
    fn keychain_entry(acct: &str) -> Option<keyring::Entry> {
        keyring::Entry::new(STORAGE_KEYCHAIN_SERVICE, acct).ok()
    }

    #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
    fn legacy_keychain_entry(acct: &str) -> Option<keyring::Entry> {
        keyring::Entry::new(LEGACY_STORAGE_KEYCHAIN_SERVICE, acct).ok()
    }

    pub fn get(&self, backend_id: &str, field: &str) -> Result<Option<String>, String> {
        let acct = Self::account_key(backend_id, field);
        match &self.kind {
            SecretKind::Memory(m) => Ok(m.lock().unwrap_or_else(|e| e.into_inner()).get(&acct).filter(|v| !v.is_empty()).cloned()),
            SecretKind::FileOnly { file, lock } => {
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                Ok(Self::try_read_file_map(file)?.get(&acct).filter(|v| !v.is_empty()).cloned())
            }
            SecretKind::Keychain { fallback, lock } => {
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                for entry in [Self::keychain_entry(&acct), Self::legacy_keychain_entry(&acct)].into_iter().flatten() {
                    if let Ok(val) = entry.get_password() && !val.is_empty() { return Ok(Some(val)); }
                }
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                Ok(Self::try_read_file_map(fallback)?.get(&acct).filter(|v| !v.is_empty()).cloned())
            }
        }
    }

    pub fn set(&self, backend_id: &str, field: &str, value: &str) -> Result<(), String> {
        if value.is_empty() { return self.delete(backend_id, field); }
        let acct = Self::account_key(backend_id, field);
        match &self.kind {
            SecretKind::Memory(m) => { m.lock().unwrap_or_else(|e| e.into_inner()).insert(acct, value.to_string()); Ok(()) }
            SecretKind::FileOnly { file, lock } => Self::update_file_map(file, lock, false, |m| { m.insert(acct, value.to_string()); true }),
            SecretKind::Keychain { fallback, lock } => {
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                if let Some(entry) = Self::keychain_entry(&acct) && entry.set_password(value).is_ok() {
                    let _ = Self::update_file_map(fallback, lock, true, |m| m.remove(&acct).is_some());
                    return Ok(());
                }
                Self::update_file_map(fallback, lock, false, |m| { m.insert(acct, value.to_string()); true })
            }
        }
    }

    pub fn delete(&self, backend_id: &str, field: &str) -> Result<(), String> {
        let acct = Self::account_key(backend_id, field);
        match &self.kind {
            SecretKind::Memory(m) => { m.lock().unwrap_or_else(|e| e.into_inner()).remove(&acct); Ok(()) }
            SecretKind::FileOnly { file, lock } => Self::update_file_map(file, lock, true, |m| m.remove(&acct).is_some()),
            SecretKind::Keychain { fallback, lock } => {
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                for entry in [Self::keychain_entry(&acct), Self::legacy_keychain_entry(&acct)].into_iter().flatten() {
                    let _ = entry.delete_credential();
                }
                Self::update_file_map(fallback, lock, true, |m| m.remove(&acct).is_some())
            }
        }
    }

    pub fn delete_backend(&self, backend_id: &str) -> Result<(), String> {
        for field in ALL_SECRET_FIELDS {
            self.delete(backend_id, field)?;
        }
        Ok(())
    }

    pub fn get_oauth_tokens(&self, backend_id: &str) -> Result<Option<OAuthTokenSet>, String> {
        let Some(raw) = self.get(backend_id, SECRET_OAUTH_TOKENS)? else { return Ok(None) };
        let parsed: OAuthTokenSet = serde_json::from_str(&raw).map_err(|e| format!("parse stored OAuth tokens: {e}"))?;
        if parsed.is_empty() { Ok(None) } else { Ok(Some(parsed)) }
    }

    pub fn set_oauth_tokens(&self, backend_id: &str, tokens: &OAuthTokenSet) -> Result<(), String> {
        if tokens.is_empty() {
            return self.delete(backend_id, SECRET_OAUTH_TOKENS);
        }
        let raw = serde_json::to_string(tokens).map_err(|e| format!("serialize OAuth tokens: {e}"))?;
        self.set(backend_id, SECRET_OAUTH_TOKENS, &raw)
    }

    pub fn get_global_passphrase(&self) -> Result<Option<String>, String> {
        self.get(GLOBAL_SECRET_ID, SECRET_ENCRYPTION_PASSPHRASE)
    }

    pub fn set_global_passphrase(&self, value: &str) -> Result<(), String> {
        self.set(GLOBAL_SECRET_ID, SECRET_ENCRYPTION_PASSPHRASE, value)
    }

    pub fn delete_global_passphrase(&self) -> Result<(), String> {
        self.delete(GLOBAL_SECRET_ID, SECRET_ENCRYPTION_PASSPHRASE)
    }

    pub fn resolve_global_passphrase(&self, legacy_backend_id: Option<&str>) -> Result<Option<String>, String> {
        if let Some(pw) = self.get_global_passphrase()? {
            return Ok(Some(pw));
        }
        if let Some(id) = legacy_backend_id
            && let Some(pw) = self.get(id, SECRET_ENCRYPTION_PASSPHRASE)?
        {
            let _ = self.set_global_passphrase(&pw);
            return Ok(Some(pw));
        }
        Ok(None)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageProvider {
    #[default]
    Cloudflare,
    S3,
    WebDav,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSyncConfig {
    pub provider: StorageProvider,
    pub s3: S3Config,
    pub webdav: WebDavConfig,
    pub auto_sync_mins: u32,
    #[serde(default)]
    pub vault_path: String,
}

impl StorageSyncConfig {
    pub fn config_path() -> PathBuf {
        crate::store::Store::settings_dir().join(CONFIG_FILE)
    }

    pub fn load() -> Self {
        Self::load_from(&Self::config_path())
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        write_json_file(path, self, "storage sync config", true)
    }

    pub fn validate_active(&self) -> Result<(), String> {
        match self.provider {
            StorageProvider::Cloudflare => Ok(()),
            StorageProvider::S3 => self.s3.validate(),
            StorageProvider::WebDav => self.webdav.validate(),
        }
    }

    pub fn matches_vault(&self, dir: &Path) -> bool {
        let bound = self.vault_path.trim();
        if bound.is_empty() { return true; }
        crate::vault::canonical(Path::new(bound)) == crate::vault::canonical(dir)
    }
}

pub const PRECONDITION_FAILED_MARKER: &str = "precondition failed:";
const SYNC_CONCURRENCY: usize = 6;
const MAX_PHASE2_PREFETCH_BUDGET_BYTES: u64 = 128 * 1024 * 1024;
const REMOTE_DELTA_CACHE_VERSION: u32 = 1;

pub fn is_precondition_failed_error(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    low.contains(PRECONDITION_FAILED_MARKER) || low.contains("http 412")
}

pub fn is_weak_size_only_etag(etag: &str) -> bool {
    etag.starts_with("sz:")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeltaChange {
    Upsert(RemoteObject),
    Delete(String),
    DeletePrefix(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeltaListing {
    Full {
        objects: Vec<RemoteObject>,
        cursor: String,
    },
    Changes {
        changes: Vec<DeltaChange>,
        cursor: String,
    },
    Reset,
    Unsupported,
    UnsupportedPermanent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteObject {
    pub key: String,
    pub etag: String,
    pub size: u64,
    pub mtime_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteDirListing {
    pub dir_exists: bool,
    pub files: Vec<RemoteObject>,
    pub subdirs: Vec<String>,
}

pub trait RemoteBackend: Send + Sync {
    fn test_connection(&self) -> Result<(), String>;
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String>;
    fn supports_shallow_dir_listing(&self) -> bool {
        false
    }
    fn list_dir_shallow(&self, _rel_dir: &str) -> Option<Result<RemoteDirListing, String>> {
        None
    }
    fn list_dirs_shallow(&self, rel_dirs: &[String]) -> Option<Result<HashMap<String, RemoteDirListing>, String>> {
        if !self.supports_shallow_dir_listing() {
            return None;
        }
        if rel_dirs.len() <= 1 {
            let mut out = HashMap::with_capacity(rel_dirs.len());
            for d in rel_dirs {
                let res = self.list_dir_shallow(d)?;
                match res {
                    Ok(listing) => {
                        out.insert(d.clone(), listing);
                    }
                    Err(e) => return Some(Err(e)),
                }
            }
            return Some(Ok(out));
        }
        let workers = rel_dirs.len().min(SYNC_CONCURRENCY);
        let next_idx = AtomicUsize::new(0);
        let aborted = AtomicBool::new(false);
        let cancel_arc = current_http_cancel();
        let out: Mutex<HashMap<String, RemoteDirListing>> = Mutex::new(HashMap::with_capacity(rel_dirs.len()));
        let first_err: Mutex<Option<Option<String>>> = Mutex::new(None);
        std::thread::scope(|s| {
            for _ in 0..workers {
                let cancel_clone = cancel_arc.clone();
                let next_idx = &next_idx;
                let aborted = &aborted;
                let out = &out;
                let first_err = &first_err;
                s.spawn(move || {
                    with_http_cancel(cancel_clone, || {
                        loop {
                            if aborted.load(Ordering::Relaxed) || is_http_cancelled() {
                                break;
                            }
                            let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                            if idx >= rel_dirs.len() {
                                break;
                            }
                            let d = &rel_dirs[idx];
                            match self.list_dir_shallow(d) {
                                Some(Ok(listing)) => {
                                    out.lock().unwrap_or_else(|e| e.into_inner()).insert(d.clone(), listing);
                                }
                                Some(Err(e)) => {
                                    aborted.store(true, Ordering::Relaxed);
                                    let mut fe = first_err.lock().unwrap_or_else(|e| e.into_inner());
                                    if fe.is_none() {
                                        *fe = Some(Some(e));
                                    }
                                    break;
                                }
                                None => {
                                    aborted.store(true, Ordering::Relaxed);
                                    let mut fe = first_err.lock().unwrap_or_else(|e| e.into_inner());
                                    if fe.is_none() {
                                        *fe = Some(None);
                                    }
                                    break;
                                }
                            }
                        }
                    });
                });
            }
        });
        if let Some(err_opt) = first_err.into_inner().unwrap_or_else(|e| e.into_inner()) {
            return err_opt.map(Err);
        }
        if is_http_cancelled() {
            return Some(Err(HTTP_CANCELLED.to_string()));
        }
        Some(Ok(out.into_inner().unwrap_or_else(|e| e.into_inner())))
    }
    fn supports_delta_sync(&self) -> bool {
        false
    }
    fn uses_snapshot_delta_init(&self) -> bool {
        false
    }
    fn case_insensitive_paths(&self) -> bool {
        false
    }
    fn list_changes(&self, _cursor: Option<&str>) -> Result<DeltaListing, String> {
        Ok(DeltaListing::Unsupported)
    }
    fn begin_delta_snapshot(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn finish_delta_snapshot(&self, _token: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String>;
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        let bytes = self.get_object(rel_path)?;
        if let Some(parent) = dest_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create download dir {}: {e}", parent.display()))?;
        }
        std::fs::write(dest_path, &bytes)
            .map_err(|e| format!("write download temp file {}: {e}", dest_path.display()))?;
        Ok(bytes.len() as u64)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String>;
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], _mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.put_object(rel_path, bytes)
    }
    fn put_object_with_mtime_if_match(
        &self,
        rel_path: &str,
        bytes: &[u8],
        mtime_ms: Option<u64>,
        _expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, mtime_ms)
    }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let bytes = std::fs::read(src_path)
            .map_err(|e| format!("read upload file {}: {e}", src_path.display()))?;
        self.put_object_with_mtime(rel_path, &bytes, mtime_ms)
    }
    fn put_object_from_file_if_match(
        &self,
        rel_path: &str,
        src_path: &Path,
        mtime_ms: Option<u64>,
        _expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        self.put_object_from_file(rel_path, src_path, mtime_ms)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String>;
    fn delete_object_if_match(&self, rel_path: &str, _expected_etag: Option<&str>) -> Result<(), String> {
        self.delete_object(rel_path)
    }
    fn head_mtime(&self, _rel_path: &str) -> Result<Option<u64>, String> {
        Ok(None)
    }
    fn remote_content_matches(&self, _obj: &RemoteObject, _local_bytes: &[u8], _local_sha256: &str) -> Option<bool> {
        None
    }
    fn remote_content_matches_file(&self, obj: &RemoteObject, local_path: &Path, local_size: u64, local_sha256: &str) -> Option<bool> {
        if obj.size != local_size {
            return Some(false);
        }
        if local_size <= MAX_BASE_SNAPSHOT_BYTES as u64
            && let Ok(bytes) = std::fs::read(local_path)
        {
            return self.remote_content_matches(obj, &bytes, local_sha256);
        }
        None
    }
    fn remote_size_compatible(&self, obj: &RemoteObject, local_size: u64) -> bool {
        obj.size == local_size
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncedFile {
    pub local_sha256: String,
    pub remote_etag: String,
    #[serde(default)]
    pub local_size: u64,
    #[serde(default)]
    pub local_mtime_ms: u64,
    #[serde(default)]
    pub remote_mtime_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSummary {
    pub uploaded: usize,
    pub downloaded: usize,
    pub deleted_local: usize,
    pub deleted_remote: usize,
    pub conflicts: usize,
    pub unchanged: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncOutcome {
    pub summary: SyncSummary,
    pub merged: usize,
    pub skipped: usize,
    pub local_mutated: bool,
    pub remote_mutated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BackendState {
    pub files: BTreeMap<String, SyncedFile>,
    pub last_success_at: Option<u64>,
    pub last_error: Option<String>,
    pub last_error_at: Option<u64>,
    pub last_summary: Option<SyncSummary>,
    pub remote_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub offloaded_history: BTreeSet<String>,
}

pub fn state_path(library_dir: &Path) -> PathBuf {
    library_dir.join(crate::store::INTERNAL).join(STATE_FILE)
}

const SYNC_IMPORT_URI_PREFIX: &str = "ohmynotes://sync-import?";
const EXPORT_BUNDLE_FORMAT: &str = "ohmynote-sync-config";
const EXPORT_BUNDLE_VERSION: u32 = 2;
const PROTECT_MIN_TOTAL: usize = 10;
const PROTECT_MIN_AFFECTED: usize = 5;
const MAX_BASE_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
const LEGACY_S3_ID: &str = "legacy-s3";
const LEGACY_WEBDAV_ID: &str = "legacy-webdav";
pub const SPACE_BINDINGS_FILE: &str = "storage-sync-spaces.json";
const SPACE_BINDINGS_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteSpaceBinding {
    pub remote_folder: String,
    pub original_name: String,
    pub connection_key: String,
    #[serde(default)]
    pub configured_folder: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceBinding {
    pub space_id: String,
    pub local_path: String,
    pub state_key: String,
    #[serde(default)]
    pub remote_folders: BTreeMap<BackendId, RemoteSpaceBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpaceBindings {
    pub version: u32,
    pub spaces: BTreeMap<String, SpaceBinding>,
}

impl Default for SpaceBindings {
    fn default() -> Self {
        Self { version: SPACE_BINDINGS_VERSION, spaces: BTreeMap::new() }
    }
}

pub fn backend_connection_key(backend: &BackendConfig) -> String {
    match backend {
        BackendConfig::S3(c) => format!("s3|{}|{}", c.endpoint.trim().trim_end_matches('/'), c.bucket.trim()),
        BackendConfig::WebDav(c) => format!("webdav|{}", c.url.trim().trim_end_matches('/')),
        BackendConfig::GoogleDrive(c) => format!("gdrive|{}|{}|{}", c.account_email.trim(), c.drive_id.trim(), c.use_app_data),
        BackendConfig::OneDrive(c) => format!("onedrive|{}|{}|{}", c.account_email.trim(), c.effective_tenant(), c.use_app_folder),
        BackendConfig::Dropbox(c) => format!("dropbox|{}", c.account_email.trim()),
    }
}

pub fn backend_remote_folder(backend: &BackendConfig) -> String {
    match backend {
        BackendConfig::S3(c) => c.prefix.trim().trim_matches('/').to_string(),
        BackendConfig::WebDav(c) => c.remote_path.trim().trim_matches('/').to_string(),
        BackendConfig::GoogleDrive(c) => {
            if c.use_app_data {
                "appDataFolder".to_string()
            } else if !c.root_folder_id.trim().is_empty() {
                let sub = c.remote_path.trim().trim_matches('/');
                if sub.is_empty() { format!("id:{}", c.root_folder_id.trim()) } else { format!("id:{}/{}", c.root_folder_id.trim(), sub) }
            } else {
                c.normalized_remote_path()
            }
        }
        BackendConfig::OneDrive(c) => c.normalized_remote_path(),
        BackendConfig::Dropbox(c) => c.remote_path.trim().trim_matches('/').to_string(),
    }
}

pub fn apply_backend_remote_folder(backend: &mut BackendConfig, folder: &str) {
    let trimmed = folder.trim().trim_matches('/');
    match backend {
        BackendConfig::S3(c) => {
            if c.prefix.trim().trim_matches('/').is_empty() && !trimmed.is_empty() {
                c.prefix = format!("{trimmed}/");
            }
        }
        BackendConfig::WebDav(c) => {
            if c.remote_path.trim().trim_matches('/').is_empty() && !trimmed.is_empty() {
                c.remote_path = trimmed.to_string();
            }
        }
        BackendConfig::GoogleDrive(c) => {
            if !c.use_app_data && c.root_folder_id.trim().is_empty() && c.remote_path.trim().is_empty() && !trimmed.is_empty() && !trimmed.starts_with("id:") {
                c.remote_path = trimmed.to_string();
            }
        }
        BackendConfig::OneDrive(c) => {
            if c.remote_path.trim().is_empty() && !trimmed.is_empty() {
                c.remote_path = trimmed.to_string();
            }
        }
        BackendConfig::Dropbox(c) => {
            if c.remote_path.trim().is_empty() && !trimmed.is_empty() {
                c.remote_path = trimmed.to_string();
            }
        }
    }
}

fn same_vault_path(a: &str, b: &Path) -> bool {
    let a = a.trim();
    !a.is_empty() && crate::vault::canonical(Path::new(a)) == crate::vault::canonical(b)
}

fn short_space_suffix(space_id: &str) -> String {
    let clean: String = space_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(6).collect();
    if clean.is_empty() { "space".to_string() } else { clean }
}

impl SpaceBindings {
    pub fn file_path() -> PathBuf {
        crate::store::Store::settings_dir().join(SPACE_BINDINGS_FILE)
    }

    pub fn load() -> Self {
        Self::load_from(&Self::file_path())
    }

    pub fn try_load_from(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice::<SpaceBindings>(&b)
                .map(|mut bindings| { bindings.version = SPACE_BINDINGS_VERSION; bindings })
                .map_err(|e| format!("parse space bindings {}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("read space bindings {}: {e}", path.display())),
        }
    }

    pub fn load_from(path: &Path) -> Self {
        Self::try_load_from(path).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::file_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| format!("create space bindings dir: {e}"))?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| format!("serialize space bindings: {e}"))?;
        crate::remote::write_atomic(path, &bytes).map_err(|e| format!("save space bindings: {e}"))
    }

    pub fn find_space_id_for_dir(&self, dir: &Path) -> Option<String> {
        self.spaces
            .iter()
            .find(|(_, b)| same_vault_path(&b.local_path, dir))
            .map(|(sid, _)| sid.clone())
    }

    pub fn reconcile_space(&mut self, cfg: &mut MultiSyncConfig, space_id: &str, dir: &Path) -> (String, bool, bool) {
        let dir_str = dir.display().to_string();
        if let Some(existing) = self.spaces.get_mut(space_id) {
            let mut bindings_changed = false;
            let mut cfg_changed = false;
            if existing.state_key.trim().is_empty() {
                existing.state_key = crate::store::library_key(dir);
                bindings_changed = true;
            }
            if !same_vault_path(&existing.local_path, dir) {
                if !existing.local_path.is_empty() && same_vault_path(&cfg.vault_path, Path::new(&existing.local_path)) {
                    cfg.vault_path = dir_str.clone();
                    cfg_changed = true;
                }
                existing.local_path = dir_str;
                bindings_changed = true;
            }
            return (existing.state_key.clone(), bindings_changed, cfg_changed);
        }
        let state_key = crate::store::library_key(dir);
        self.spaces.insert(space_id.to_string(), SpaceBinding {
            space_id: space_id.to_string(),
            local_path: dir_str,
            state_key: state_key.clone(),
            remote_folders: BTreeMap::new(),
        });
        (state_key, true, false)
    }

    pub fn sync_profile_bindings(&mut self, space_id: &str, space_name: &str, dir: &Path, profiles: &[SyncProfile]) -> bool {
        let mut changed = false;
        let had_spaces = !self.spaces.is_empty();
        let active_ids: BTreeSet<&str> = profiles.iter().map(|p| p.id.as_str()).collect();
        let reserved: BTreeMap<BackendId, BTreeSet<String>> = {
            let mut map: BTreeMap<BackendId, BTreeSet<String>> = BTreeMap::new();
            for (sid, b) in &self.spaces {
                if sid == space_id { continue }
                for (bid, rb) in &b.remote_folders {
                    if !rb.remote_folder.is_empty() {
                        map.entry(bid.clone()).or_default().insert(rb.remote_folder.clone());
                    }
                }
            }
            map
        };
        let entry = self.spaces.entry(space_id.to_string()).or_insert_with(|| {
            changed = true;
            SpaceBinding {
                space_id: space_id.to_string(),
                local_path: dir.display().to_string(),
                state_key: crate::store::library_key(dir),
                remote_folders: BTreeMap::new(),
            }
        });
        let before_len = entry.remote_folders.len();
        entry.remote_folders.retain(|bid, _| active_ids.contains(bid.as_str()));
        changed |= entry.remote_folders.len() != before_len;

        for p in profiles {
            let conn = backend_connection_key(&p.backend);
            let configured = backend_remote_folder(&p.backend);
            let existing = entry.remote_folders.get(&p.id).cloned();
            match existing {
                Some(prev) if prev.connection_key == conn => {
                    if configured.is_empty() {
                        if !prev.configured_folder.is_empty() {
                            let base = space_name.trim();
                            let candidate = if base.is_empty() {
                                String::new()
                            } else if reserved.get(&p.id).is_some_and(|set| set.contains(base)) {
                                format!("{base}-{}", short_space_suffix(space_id))
                            } else {
                                base.to_string()
                            };
                            if candidate.is_empty() {
                                entry.remote_folders.remove(&p.id);
                            } else {
                                entry.remote_folders.insert(p.id.clone(), RemoteSpaceBinding {
                                    remote_folder: candidate,
                                    original_name: space_name.to_string(),
                                    connection_key: conn,
                                    configured_folder: String::new(),
                                });
                            }
                            changed = true;
                        }
                    } else if configured != prev.remote_folder || configured != prev.configured_folder {
                        entry.remote_folders.insert(p.id.clone(), RemoteSpaceBinding {
                            remote_folder: configured.clone(),
                            original_name: space_name.to_string(),
                            connection_key: conn,
                            configured_folder: configured,
                        });
                        changed = true;
                    }
                }
                _ => {
                    let has_existing_root_state = configured.is_empty() && had_spaces && {
                        let root_state_dir = vault_state_dir(dir);
                        backend_state_path(&root_state_dir, &p.id).is_file()
                    };
                    let candidate = if !configured.is_empty() || has_existing_root_state {
                        configured.clone()
                    } else {
                        let base = space_name.trim();
                        if base.is_empty() {
                            String::new()
                        } else if reserved.get(&p.id).is_some_and(|set| set.contains(base)) {
                            format!("{base}-{}", short_space_suffix(space_id))
                        } else {
                            base.to_string()
                        }
                    };
                    if !candidate.is_empty() {
                        entry.remote_folders.insert(p.id.clone(), RemoteSpaceBinding {
                            remote_folder: candidate,
                            original_name: space_name.to_string(),
                            connection_key: conn,
                            configured_folder: configured,
                        });
                        changed = true;
                    } else if existing.is_some() {
                        entry.remote_folders.remove(&p.id);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    pub fn effective_remote_folder(&self, space_id: &str, current_name: &str, profile: &SyncProfile) -> String {
        let conn = backend_connection_key(&profile.backend);
        let configured = backend_remote_folder(&profile.backend);
        if let Some(prev) = self.spaces.get(space_id).and_then(|s| s.remote_folders.get(&profile.id))
            && prev.connection_key == conn
            && !prev.remote_folder.is_empty()
        {
            if !configured.is_empty() && configured != prev.remote_folder {
                return configured;
            }
            return prev.remote_folder.clone();
        }
        if !configured.is_empty() {
            return configured;
        }
        let base = current_name.trim();
        if base.is_empty() {
            return String::new();
        }
        let taken = self.spaces.iter().any(|(sid, s)| {
            sid != space_id
                && s.remote_folders
                    .get(&profile.id)
                    .is_some_and(|rb| rb.connection_key == conn && rb.remote_folder == base)
        });
        if taken { format!("{base}-{}", short_space_suffix(space_id)) } else { base.to_string() }
    }

    pub fn apply_to_run_config(&self, space_id: &str, current_name: &str, run_cfg: &mut MultiSyncConfig) {
        for p in &mut run_cfg.profiles {
            let folder = self.effective_remote_folder(space_id, current_name, p);
            if !folder.is_empty() {
                apply_backend_remote_folder(&mut p.backend, &folder);
            }
        }
    }

    pub fn retained_remote_label(&self, space_id: &str, current_name: &str, profile: &SyncProfile) -> Option<String> {
        let conn = backend_connection_key(&profile.backend);
        let rb = self.spaces.get(space_id)?.remote_folders.get(&profile.id)?;
        if rb.connection_key != conn || rb.remote_folder.is_empty() { return None }
        let renamed = !rb.original_name.is_empty() && rb.original_name != current_name;
        renamed.then(|| rb.remote_folder.clone())
    }

    pub fn state_dir(&self, space_id: Option<&str>, dir: &Path) -> PathBuf {
        if let Some(sid) = space_id
            && let Some(b) = self.spaces.get(sid)
            && !b.state_key.trim().is_empty()
        {
            return crate::store::local_data_dir().join("storage-sync").join(b.state_key.trim());
        }
        vault_state_dir(dir)
    }

    pub fn resolve_for_library_dir(&self, dir: &Path, run_cfg: &mut MultiSyncConfig) -> PathBuf {
        let bound_id = self.find_space_id_for_dir(dir);
        let (top_id, top_name) = crate::top_folders::TopFolders::find_space_for_dir(dir)
            .map(|(id, name)| (Some(id), Some(name)))
            .unwrap_or((None, None));
        let space_id = bound_id.or(top_id);
        let dir_name = top_name
            .filter(|n| !n.trim().is_empty())
            .or_else(|| dir.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .unwrap_or_default();
        let state_dir = self.state_dir(space_id.as_deref(), dir);
        if let Some(ref sid) = space_id {
            for p in &mut run_cfg.profiles {
                let configured = backend_remote_folder(&p.backend);
                if !configured.is_empty() {
                    continue;
                }
                let has_binding = self
                    .spaces
                    .get(sid)
                    .and_then(|s| s.remote_folders.get(&p.id))
                    .is_some_and(|rb| !rb.remote_folder.is_empty());
                let has_root_state = !has_binding
                    && backend_state_path(&vault_state_dir(dir), &p.id).is_file();
                if has_root_state {
                    continue;
                }
                let folder = self.effective_remote_folder(sid, &dir_name, p);
                if !folder.is_empty() {
                    apply_backend_remote_folder(&mut p.backend, &folder);
                }
            }
        }
        state_dir
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct LegacyV2Profile {
    enabled: Option<bool>,
    direction: Option<SyncDirection>,
    conflict: Option<ConflictStrategy>,
    encryption: Option<EncryptionConfig>,
    protect_modify_percentage: Option<u8>,
    accurate_mtime: Option<bool>,
    sync_underscore_items: Option<bool>,
    auto_sync_mins: Option<u32>,
    sync_on_save: Option<bool>,
    sync_on_save_delay_secs: Option<u64>,
}

impl MultiSyncConfig {
    pub fn config_path() -> PathBuf {
        crate::store::Store::settings_dir().join(CONFIG_FILE)
    }

    pub fn load() -> Self {
        let secrets = SecretStore::system();
        Self::load_from(&Self::config_path(), &secrets)
    }

    pub fn try_load() -> Result<Self, String> {
        let secrets = SecretStore::system();
        Self::try_load_from(&Self::config_path(), &secrets)
    }

    pub fn load_from(path: &Path, secrets: &SecretStore) -> Self {
        Self::try_load_from(path, secrets).unwrap_or_default()
    }

    pub fn try_load_from(path: &Path, secrets: &SecretStore) -> Result<Self, String> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("read storage sync config {}: {e}", path.display())),
        };
        let val: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("corrupted storage sync config {}: {e}", path.display()))?;
        let is_multi = val.get("version").and_then(|v| v.as_u64()).is_some_and(|v| v >= 2)
            || val.get("profiles").is_some();
        let mut cfg = if is_multi {
            let has_global = val.get("settings").is_some();
            let mut parsed = serde_json::from_value::<MultiSyncConfig>(val.clone())
                .map_err(|e| format!("invalid storage sync config {}: {e}", path.display()))?;
            if !has_global {
                Self::migrate_v2_settings(&val, &mut parsed);
            }
            parsed
        } else {
            let v1 = serde_json::from_value::<StorageSyncConfig>(val)
                .map_err(|e| format!("invalid legacy storage sync config {}: {e}", path.display()))?;
            Self::from_v1(&v1)
        };
        cfg.version = MULTI_CONFIG_VERSION;
        cfg.hydrate_secrets(secrets);
        Ok(cfg)
    }

    fn migrate_v2_settings(val: &serde_json::Value, cfg: &mut MultiSyncConfig) {
        if let Some(sb) = val.get("show_status_bar").and_then(|v| v.as_bool()) {
            cfg.settings.show_status_bar = sb;
        }
        let Some(raw_profiles) = val.get("profiles") else { return };
        let Ok(legacy) = serde_json::from_value::<Vec<LegacyV2Profile>>(raw_profiles.clone()) else { return };
        let src = legacy
            .iter()
            .find(|p| p.enabled.unwrap_or(true))
            .or_else(|| legacy.first());
        let Some(src) = src else { return };
        let def = GlobalSyncSettings::default();
        if let Some(d) = src.direction && d != def.direction {
            cfg.settings.direction = d;
        }
        if let Some(c) = src.conflict && c != def.conflict {
            cfg.settings.conflict = c;
        }
        if let Some(ref e) = src.encryption && *e != def.encryption {
            cfg.settings.encryption = e.clone();
        }
        if let Some(p) = src.protect_modify_percentage && (1..=100).contains(&p) && p != def.protect_modify_percentage {
            cfg.settings.protect_modify_percentage = p;
        }
        if let Some(m) = src.accurate_mtime && m != def.accurate_mtime {
            cfg.settings.accurate_mtime = m;
        }
        if let Some(u) = src.sync_underscore_items && u != def.sync_underscore_items {
            cfg.settings.sync_underscore_items = u;
        }
        if let Some(a) = src.auto_sync_mins && a != def.auto_sync_mins {
            cfg.settings.auto_sync_mins = a;
        }
        if let Some(s) = src.sync_on_save && s != def.sync_on_save {
            cfg.settings.sync_on_save = s;
        }
        if let Some(d) = src.sync_on_save_delay_secs && d > 0 && d != def.sync_on_save_delay_secs {
            cfg.settings.sync_on_save_delay_secs = d;
        }
    }

    fn from_v1(v1: &StorageSyncConfig) -> Self {
        let mut profiles = Vec::new();
        let has_s3 = !v1.s3.endpoint.trim().is_empty()
            || !v1.s3.bucket.trim().is_empty()
            || v1.provider == StorageProvider::S3;
        if has_s3 {
            profiles.push(SyncProfile {
                id: LEGACY_S3_ID.to_string(),
                name: "S3".to_string(),
                enabled: v1.provider == StorageProvider::S3,
                backend: BackendConfig::S3(v1.s3.clone()),
            });
        }
        let has_dav = !v1.webdav.url.trim().is_empty() || v1.provider == StorageProvider::WebDav;
        if has_dav {
            profiles.push(SyncProfile {
                id: LEGACY_WEBDAV_ID.to_string(),
                name: "WebDAV".to_string(),
                enabled: v1.provider == StorageProvider::WebDav,
                backend: BackendConfig::WebDav(v1.webdav.clone()),
            });
        }
        Self {
            version: MULTI_CONFIG_VERSION,
            vault_path: v1.vault_path.clone(),
            settings: GlobalSyncSettings {
                auto_sync_mins: v1.auto_sync_mins,
                ..Default::default()
            },
            profiles,
        }
    }

    fn hydrate_secrets(&mut self, secrets: &SecretStore) {
        for p in &mut self.profiles {
            if p.id.trim().is_empty() {
                p.id = uuid::Uuid::new_v4().to_string();
            }
            match &mut p.backend {
                BackendConfig::S3(c) => {
                    if c.access_key.is_empty() {
                        if let Ok(Some(v)) = secrets.get(&p.id, SECRET_S3_ACCESS_KEY) {
                            c.access_key = v;
                        }
                    } else {
                        let _ = secrets.set(&p.id, SECRET_S3_ACCESS_KEY, &c.access_key);
                    }
                    if c.secret_key.is_empty() {
                        if let Ok(Some(v)) = secrets.get(&p.id, SECRET_S3_SECRET_KEY) {
                            c.secret_key = v;
                        }
                    } else {
                        let _ = secrets.set(&p.id, SECRET_S3_SECRET_KEY, &c.secret_key);
                    }
                }
                BackendConfig::WebDav(c) => {
                    if c.password.is_empty() {
                        if let Ok(Some(v)) = secrets.get(&p.id, SECRET_WEBDAV_PASSWORD) {
                            c.password = v;
                        }
                    } else {
                        let _ = secrets.set(&p.id, SECRET_WEBDAV_PASSWORD, &c.password);
                    }
                }
                BackendConfig::GoogleDrive(_) | BackendConfig::OneDrive(_) | BackendConfig::Dropbox(_) => {}
            }
        }
        if secrets.get_global_passphrase().ok().flatten().is_none() {
            let ordered = self
                .profiles
                .iter()
                .filter(|p| p.enabled)
                .chain(self.profiles.iter().filter(|p| !p.enabled));
            for p in ordered {
                if let Ok(Some(pw)) = secrets.get(&p.id, SECRET_ENCRYPTION_PASSPHRASE) {
                    let _ = secrets.set_global_passphrase(&pw);
                    break;
                }
            }
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let secrets = SecretStore::system();
        self.save_to(&Self::config_path(), &secrets)
    }

    pub fn save_to(&self, path: &Path, secrets: &SecretStore) -> Result<(), String> {
        let mut sanitized = self.clone();
        sanitized.version = MULTI_CONFIG_VERSION;
        for p in &mut sanitized.profiles {
            if p.id.trim().is_empty() {
                p.id = uuid::Uuid::new_v4().to_string();
            }
            match &mut p.backend {
                BackendConfig::S3(c) => {
                    if !c.access_key.is_empty() {
                        secrets.set(&p.id, SECRET_S3_ACCESS_KEY, &c.access_key)?;
                    }
                    if !c.secret_key.is_empty() {
                        secrets.set(&p.id, SECRET_S3_SECRET_KEY, &c.secret_key)?;
                    }
                    c.access_key.clear();
                    c.secret_key.clear();
                }
                BackendConfig::WebDav(c) => {
                    if !c.password.is_empty() {
                        secrets.set(&p.id, SECRET_WEBDAV_PASSWORD, &c.password)?;
                    }
                    c.password.clear();
                }
                BackendConfig::GoogleDrive(_) | BackendConfig::OneDrive(_) | BackendConfig::Dropbox(_) => {}
            }
        }
        write_json_file(path, &sanitized, "multi sync config", true)
    }

    pub fn matches_vault(&self, dir: &Path) -> bool {
        let bound = self.vault_path.trim();
        if bound.is_empty() { return true; }
        crate::vault::canonical(Path::new(bound)) == crate::vault::canonical(dir)
    }

    pub fn enabled_profiles(&self) -> Vec<&SyncProfile> {
        self.profiles.iter().filter(|p| p.enabled).collect()
    }

    pub fn profile(&self, id: &str) -> Option<&SyncProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn profile_mut(&mut self, id: &str) -> Option<&mut SyncProfile> {
        self.profiles.iter_mut().find(|p| p.id == id)
    }

    pub fn upsert_profile(&mut self, mut profile: SyncProfile) {
        if profile.id.trim().is_empty() {
            profile.id = uuid::Uuid::new_v4().to_string();
        }
        if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile;
        } else {
            self.profiles.push(profile);
        }
    }

    pub fn remove_profile(&mut self, id: &str, secrets: &SecretStore) -> Result<bool, String> {
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        if self.profiles.len() < before {
            secrets.delete_backend(id)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

pub fn vault_state_dir(library_dir: &Path) -> PathBuf {
    let key = crate::store::library_key(library_dir);
    crate::store::local_data_dir().join("storage-sync").join(key)
}

fn safe_id_filename(backend_id: &str) -> String {
    let cleaned: String = backend_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' })
        .collect();
    if cleaned.is_empty() { "default".to_string() } else { cleaned }
}

pub fn backend_state_path(state_root: &Path, backend_id: &str) -> PathBuf {
    state_root.join("backends").join(format!("{}.json", safe_id_filename(backend_id)))
}

fn remote_delta_cache_path(state_root: &Path, backend_id: &str) -> PathBuf {
    state_root.join("backends").join(format!("{}.remote-cache.json", safe_id_filename(backend_id)))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct RemoteDeltaCache {
    version: u32,
    target_fingerprint: String,
    encryption_sig: String,
    cursor: Option<String>,
    delta_unsupported: bool,
    entries: BTreeMap<String, RemoteObject>,
}

fn encryption_signature(cfg: &EncryptionConfig) -> String {
    match cfg.mode {
        EncryptionMode::None => "none".to_string(),
        EncryptionMode::OmnE2ee => format!("e2ee:{}", cfg.encrypt_filenames),
    }
}

fn load_remote_delta_cache(state_root: &Path, backend_id: &str) -> Option<RemoteDeltaCache> {
    let path = remote_delta_cache_path(state_root, backend_id);
    let bytes = std::fs::read(&path).ok()?;
    let cache: RemoteDeltaCache = serde_json::from_slice(&bytes).ok()?;
    (cache.version == REMOTE_DELTA_CACHE_VERSION).then_some(cache)
}

fn save_remote_delta_cache(state_root: &Path, backend_id: &str, cache: &RemoteDeltaCache) {
    let _ = write_json_file(&remote_delta_cache_path(state_root, backend_id), cache, "remote delta cache", false);
}

fn clear_remote_delta_cache(state_root: &Path, backend_id: &str) {
    let _ = std::fs::remove_file(remote_delta_cache_path(state_root, backend_id));
}

fn apply_delta_changes(
    entries: &mut BTreeMap<String, RemoteObject>,
    changes: Vec<DeltaChange>,
    case_insensitive: bool,
) -> bool {
    let mut saw_crypt_header = false;
    for ch in changes {
        match ch {
            DeltaChange::Upsert(obj) => {
                let key = obj.key.trim_start_matches('/').to_string();
                if key == CRYPT_HEADER_KEY {
                    saw_crypt_header = true;
                    continue;
                }
                if key.is_empty() {
                    continue;
                }
                if case_insensitive && !entries.contains_key(&key) {
                    let lower = key.to_lowercase();
                    let stale: Vec<String> = entries
                        .keys()
                        .filter(|k| k.to_lowercase() == lower)
                        .cloned()
                        .collect();
                    for k in stale {
                        entries.remove(&k);
                    }
                }
                let mut etag = normalize_etag(&obj.etag);
                if etag.is_empty() {
                    etag = format!("sz:{}", obj.size);
                }
                entries.insert(key.clone(), RemoteObject { key, etag, size: obj.size, mtime_ms: obj.mtime_ms });
            }
            DeltaChange::Delete(raw_key) => {
                let key = raw_key.trim_start_matches('/');
                if entries.remove(key).is_none() && case_insensitive {
                    let lower = key.to_lowercase();
                    let matched: Vec<String> = entries.keys().filter(|k| k.to_lowercase() == lower).cloned().collect();
                    for k in matched {
                        entries.remove(&k);
                    }
                }
            }
            DeltaChange::DeletePrefix(raw_prefix) => {
                let pref = raw_prefix.trim_start_matches('/');
                let pref_slash = if pref.ends_with('/') { pref.to_string() } else { format!("{pref}/") };
                if case_insensitive {
                    let pref_lower = pref_slash.to_lowercase();
                    entries.retain(|k, _| !k.starts_with(&pref_slash) && !k.to_lowercase().starts_with(&pref_lower));
                } else {
                    entries.retain(|k, _| !k.starts_with(&pref_slash));
                }
            }
        }
    }
    saw_crypt_header
}

fn bases_dir(state_root: &Path) -> PathBuf {
    state_root.join("bases")
}

pub fn load_backend_state(state_root: &Path, library_dir: &Path, backend_id: &str) -> BackendState {
    try_load_backend_state(state_root, library_dir, backend_id).unwrap_or_default()
}

pub fn try_load_backend_state(state_root: &Path, library_dir: &Path, backend_id: &str) -> Result<BackendState, String> {
    let path = backend_state_path(state_root, backend_id);
    match std::fs::read(&path) {
        Ok(bytes) => {
            return serde_json::from_slice::<BackendState>(&bytes)
                .map_err(|e| format!("corrupted backend sync state {}: {e}", path.display()));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("read backend sync state {}: {e}", path.display())),
    }
    if matches!(backend_id, LEGACY_S3_ID | LEGACY_WEBDAV_ID) {
        let legacy_path = state_path(library_dir);
        match std::fs::read(&legacy_path) {
            Ok(bytes) => {
                let legacy: HashMap<String, SyncedFile> = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("corrupted legacy sync state {}: {e}", legacy_path.display()))?;
                if !legacy.is_empty() {
                    return Ok(BackendState {
                        files: legacy.into_iter().collect(),
                        ..Default::default()
                    });
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("read legacy sync state {}: {e}", legacy_path.display())),
        }
    }
    Ok(BackendState::default())
}

pub fn save_backend_state(state_root: &Path, backend_id: &str, state: &BackendState) -> Result<(), String> {
    write_json_file(&backend_state_path(state_root, backend_id), state, "backend state", false)
}

pub fn load_all_backend_states(state_root: &Path, library_dir: &Path, cfg: &MultiSyncConfig) -> BTreeMap<BackendId, BackendState> {
    cfg.profiles
        .iter()
        .map(|p| {
            let st = match try_load_backend_state(state_root, library_dir, &p.id) {
                Ok(s) => s,
                Err(e) => BackendState {
                    last_error: Some(e),
                    ..Default::default()
                },
            };
            (p.id.clone(), st)
        })
        .collect()
}

fn save_base(state_root: &Path, rel: &str, sha256: &str, bytes: &[u8]) {
    if Kind::of_name(rel) == Kind::Other || bytes.len() > MAX_BASE_SNAPSHOT_BYTES || sha256.len() != 64 {
        return;
    }
    let dir = bases_dir(state_root);
    let path = dir.join(sha256);
    if path.exists() { return; }
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = crate::store::write_atomic(&path, bytes);
    }
}

fn save_base_from_file(state_root: &Path, rel: &str, sha256: &str, src_path: &Path, size: u64) {
    if Kind::of_name(rel) == Kind::Other || size > MAX_BASE_SNAPSHOT_BYTES as u64 || sha256.len() != 64 {
        return;
    }
    let dir = bases_dir(state_root);
    let path = dir.join(sha256);
    if path.exists() { return; }
    if let Ok(bytes) = std::fs::read(src_path) && bytes.len() <= MAX_BASE_SNAPSHOT_BYTES && std::fs::create_dir_all(&dir).is_ok() {
        let _ = crate::store::write_atomic(&path, &bytes);
    }
}

fn load_base(state_root: &Path, sha256: &str) -> Option<Vec<u8>> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = bases_dir(state_root).join(sha256);
    let bytes = std::fs::read(&path).ok()?;
    (sha256_hex(&bytes) == sha256).then_some(bytes)
}

pub fn gc_bases(state_root: &Path) {
    let bdir = bases_dir(state_root);
    let Ok(entries) = std::fs::read_dir(&bdir) else { return };
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    if let Ok(states) = std::fs::read_dir(state_root.join("backends")) {
        for e in states.flatten() {
            if let Ok(bytes) = std::fs::read(e.path())
                && let Ok(st) = serde_json::from_slice::<BackendState>(&bytes)
            {
                for f in st.files.values() {
                    if !f.local_sha256.is_empty() {
                        wanted.insert(f.local_sha256.clone());
                    }
                }
            }
        }
    }
    for e in entries.flatten() {
        if let Some(name) = e.file_name().to_str()
            && !wanted.contains(name)
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalEntry {
    pub sha256: String,
    pub size: u64,
    pub mtime_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncOpKind {
    Upload { overwrite: bool },
    Download { overwrite: bool },
    DeleteLocal,
    DeleteRemote,
    Conflict,
    Unchanged,
    Skip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedOp {
    pub rel: String,
    pub kind: SyncOpKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncPlan {
    pub ops: Vec<PlannedOp>,
    pub local_count: usize,
    pub remote_count: usize,
    pub prev_count: usize,
}

pub fn is_history_rel(rel: &str) -> bool {
    let prefix = format!("{}/", crate::store::INTERNAL);
    let Some(rest) = rel.strip_prefix(&prefix) else { return false };
    rest.starts_with("objects/") || rest.starts_with("history/")
}

fn is_immutable_object_rel(rel: &str) -> bool {
    let prefix = format!("{}/objects/", crate::store::INTERNAL);
    let Some(rest) = rel.strip_prefix(&prefix) else { return false };
    let Some((dir, name)) = rest.split_once('/') else { return false };
    !name.contains('/') && is_hex_len(dir, 2) && is_hex_len(name, 38)
}

pub fn profile_target_fingerprint(profile: &SyncProfile) -> String {
    let raw = match &profile.backend {
        BackendConfig::S3(c) => format!(
            "s3|{}|{}|{}|{}",
            c.endpoint.trim().trim_end_matches('/'),
            c.bucket.trim(),
            c.normalized_prefix(),
            c.path_style
        ),
        BackendConfig::WebDav(c) => format!(
            "webdav|{}|{}|{}",
            c.url.trim().trim_end_matches('/'),
            c.username.trim(),
            c.normalized_remote_segments().join("/")
        ),
        BackendConfig::GoogleDrive(c) => format!(
            "gdrive|{}|{}|{}|{}|{}",
            c.account_email.trim(),
            c.use_app_data,
            c.drive_id.trim(),
            c.root_folder_id.trim(),
            c.normalized_remote_path()
        ),
        BackendConfig::OneDrive(c) => format!(
            "onedrive|{}|{}|{}|{}",
            c.account_email.trim(),
            c.effective_tenant(),
            c.use_app_folder,
            c.normalized_remote_path()
        ),
        BackendConfig::Dropbox(c) => format!(
            "dropbox|{}|{}",
            c.account_email.trim(),
            c.normalized_remote_path()
        ),
    };
    sha256_hex(raw.as_bytes())
}

pub fn plan_sync(
    local_files: &BTreeMap<String, LocalEntry>,
    remote_files: &BTreeMap<String, RemoteObject>,
    prev_state: &BTreeMap<String, SyncedFile>,
    direction: SyncDirection,
) -> SyncPlan {
    plan_sync_with_options(local_files, remote_files, prev_state, direction, false, &BTreeSet::new())
}

pub fn plan_sync_with_options(
    local_files: &BTreeMap<String, LocalEntry>,
    remote_files: &BTreeMap<String, RemoteObject>,
    prev_state: &BTreeMap<String, SyncedFile>,
    direction: SyncDirection,
    prefer_remote_history: bool,
    offloaded_history: &BTreeSet<String>,
) -> SyncPlan {
    plan_sync_full(
        local_files,
        remote_files,
        prev_state,
        direction,
        prefer_remote_history,
        offloaded_history,
        &BTreeSet::new(),
    )
}

fn plan_sync_full(
    local_files: &BTreeMap<String, LocalEntry>,
    remote_files: &BTreeMap<String, RemoteObject>,
    prev_state: &BTreeMap<String, SyncedFile>,
    direction: SyncDirection,
    prefer_remote_history: bool,
    offloaded_history: &BTreeSet<String>,
    placeholders: &BTreeSet<String>,
) -> SyncPlan {
    let mut all_keys: BTreeSet<&String> = BTreeSet::new();
    all_keys.extend(local_files.keys());
    all_keys.extend(remote_files.keys());
    all_keys.extend(prev_state.keys());

    let mut ops = Vec::with_capacity(all_keys.len());
    for rel in all_keys {
        let local = local_files.get(rel);
        let remote = remote_files.get(rel);
        let prev = prev_state.get(rel);
        let is_hist = is_history_rel(rel);
        let is_offloaded = is_hist && offloaded_history.contains(rel);

        let kind = if local.is_none() && placeholders.contains(rel) {
            SyncOpKind::Skip
        } else if is_hist && local.is_none() && remote.is_some() && (prefer_remote_history || is_offloaded) {
            let push_only = matches!(direction, SyncDirection::IncrementalPushOnly | SyncDirection::IncrementalPushAndDelete);
            if push_only || (prefer_remote_history && (prev.is_some() || is_offloaded)) {
                SyncOpKind::Skip
            } else {
                SyncOpKind::Download { overwrite: false }
            }
        } else if is_immutable_object_rel(rel) && local.is_some() && remote.is_some() {
            SyncOpKind::Unchanged
        } else {
            let etag_reliable_match = |r: &RemoteObject, p: &SyncedFile| -> bool {
                !is_weak_size_only_etag(&r.etag)
                    && !is_weak_size_only_etag(&p.remote_etag)
                    && etag_matches(&r.etag, &p.remote_etag)
            };
            match direction {
                SyncDirection::Bidirectional => match (local, remote, prev) {
                    (Some(_), None, None) => SyncOpKind::Upload { overwrite: false },
                    (None, Some(_), None) => SyncOpKind::Download { overwrite: false },
                    (None, None, Some(_)) | (None, None, None) => SyncOpKind::Skip,
                    (Some(l), None, Some(p)) => {
                        if l.sha256 == p.local_sha256 {
                            SyncOpKind::DeleteLocal
                        } else {
                            SyncOpKind::Upload { overwrite: false }
                        }
                    }
                    (None, Some(r), Some(p)) => {
                        if etag_reliable_match(r, p) {
                            SyncOpKind::DeleteRemote
                        } else {
                            SyncOpKind::Download { overwrite: false }
                        }
                    }
                    (Some(l), Some(r), Some(p)) => {
                        let lc = l.sha256 != p.local_sha256;
                        let rc = !etag_reliable_match(r, p);
                        match (lc, rc) {
                            (false, false) => SyncOpKind::Unchanged,
                            (true, false) => SyncOpKind::Upload { overwrite: true },
                            (false, true) => SyncOpKind::Download { overwrite: true },
                            (true, true) => SyncOpKind::Conflict,
                        }
                    }
                    (Some(_), Some(_), None) => SyncOpKind::Conflict,
                },
                SyncDirection::IncrementalPushOnly | SyncDirection::IncrementalPushAndDelete => {
                    let delete = direction == SyncDirection::IncrementalPushAndDelete;
                    match (local, remote, prev) {
                        (Some(_), None, _) => SyncOpKind::Upload { overwrite: false },
                        (None, Some(_), _) if delete => SyncOpKind::DeleteRemote,
                        (Some(l), Some(r), Some(p)) if l.sha256 == p.local_sha256 && etag_reliable_match(r, p) => SyncOpKind::Unchanged,
                        (Some(_), Some(_), _) => SyncOpKind::Upload { overwrite: true },
                        _ => SyncOpKind::Skip,
                    }
                }
                SyncDirection::IncrementalPullOnly | SyncDirection::IncrementalPullAndDelete => {
                    let delete = direction == SyncDirection::IncrementalPullAndDelete;
                    match (local, remote, prev) {
                        (None, Some(_), _) => SyncOpKind::Download { overwrite: false },
                        (Some(_), None, _) if delete => SyncOpKind::DeleteLocal,
                        (Some(l), Some(r), Some(p)) if l.sha256 == p.local_sha256 && etag_reliable_match(r, p) => SyncOpKind::Unchanged,
                        (Some(_), Some(_), _) => SyncOpKind::Download { overwrite: true },
                        _ => SyncOpKind::Skip,
                    }
                }
            }
        };

        ops.push(PlannedOp { rel: rel.clone(), kind });
    }

    SyncPlan {
        ops,
        local_count: local_files.len(),
        remote_count: remote_files.len(),
        prev_count: prev_state.len(),
    }
}

pub fn check_protect_threshold(plan: &SyncPlan, threshold: u8, override_protect: bool) -> Result<(), SyncError> {
    if override_protect || threshold >= 100 {
        return Ok(());
    }
    let mut local_deletes = 0usize;
    let mut local_overwrites = 0usize;
    let mut remote_deletes = 0usize;
    let mut remote_overwrites = 0usize;
    for op in &plan.ops {
        match op.kind {
            SyncOpKind::DeleteLocal => local_deletes += 1,
            SyncOpKind::Download { overwrite: true } => local_overwrites += 1,
            SyncOpKind::DeleteRemote => remote_deletes += 1,
            SyncOpKind::Upload { overwrite: true } => remote_overwrites += 1,
            SyncOpKind::Conflict => {
                local_overwrites += 1;
                remote_overwrites += 1;
            }
            SyncOpKind::Upload { overwrite: false }
            | SyncOpKind::Download { overwrite: false }
            | SyncOpKind::Unchanged
            | SyncOpKind::Skip => {}
        }
    }
    if plan.prev_count == 0
        && (plan.local_count == 0 || plan.remote_count == 0)
        && local_deletes == 0
        && local_overwrites == 0
        && remote_deletes == 0
        && remote_overwrites == 0
    {
        return Ok(());
    }
    let local_affected = local_deletes + local_overwrites;
    if plan.local_count >= PROTECT_MIN_TOTAL && local_affected >= PROTECT_MIN_AFFECTED {
        let pct = ((local_affected * 100) / plan.local_count).min(100) as u8;
        if pct >= threshold {
            return Err(SyncError::ProtectAborted {
                side: ProtectSide::Local,
                affected: local_affected,
                total: plan.local_count,
                percent: pct,
                threshold,
                deletes: local_deletes,
                overwrites: local_overwrites,
            });
        }
    }
    let remote_affected = remote_deletes + remote_overwrites;
    if plan.remote_count >= PROTECT_MIN_TOTAL && remote_affected >= PROTECT_MIN_AFFECTED {
        let pct = ((remote_affected * 100) / plan.remote_count).min(100) as u8;
        if pct >= threshold {
            return Err(SyncError::ProtectAborted {
                side: ProtectSide::Remote,
                affected: remote_affected,
                total: plan.remote_count,
                percent: pct,
                threshold,
                deletes: remote_deletes,
                overwrites: remote_overwrites,
            });
        }
    }
    Ok(())
}

fn snapshot_before_overwrite(library_dir: &Path, rel: &str, existing_bytes: &[u8]) {
    if existing_bytes.len() <= MAX_BASE_SNAPSHOT_BYTES
        && crate::objects::recording(library_dir)
        && crate::objects::recorded(rel)
    {
        crate::objects::before_sync(library_dir, rel, existing_bytes);
    }
}

fn snapshot_before_overwrite_file(library_dir: &Path, rel: &str, path: &Path) {
    if !crate::objects::recording(library_dir) || !crate::objects::recorded(rel) {
        return;
    }
    let Ok(meta) = std::fs::metadata(path) else { return };
    if meta.len() > MAX_BASE_SNAPSHOT_BYTES as u64 {
        return;
    }
    if let Ok(bytes) = std::fs::read(path) && bytes.len() <= MAX_BASE_SNAPSHOT_BYTES {
        crate::objects::before_sync(library_dir, rel, &bytes);
    }
}

fn commit_temp_file_timed(
    root: &Path,
    rel: &str,
    tmp: TempFileGuard,
    mtime_ms: Option<u64>,
    accurate_mtime: bool,
) -> Result<u64, String> {
    let dest = rel_to_path(root, rel)?;
    if crate::lock::lock_flag(&dest) {
        return Err(format!("write {rel}: file is locked"));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    let src = tmp.path();
    let moved: Result<(), String> = match std::fs::rename(src, &dest) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            #[cfg(windows)]
            let retry = if dest.exists() {
                let _ = std::fs::remove_file(&dest);
                std::fs::rename(src, &dest)
            } else {
                Err(rename_err)
            };
            #[cfg(not(windows))]
            let retry: std::io::Result<()> = Err(rename_err);
            match retry {
                Ok(()) => Ok(()),
                Err(_) => {
                    std::fs::copy(src, &dest).map_err(|e| format!("write {rel}: {e}"))?;
                    let _ = std::fs::remove_file(src);
                    Ok(())
                }
            }
        }
    };
    moved?;
    crate::local_backup::remove_sqlite_sidecars(&dest);
    let _ = tmp.disarm();
    if accurate_mtime && let Some(ms) = mtime_ms && ms > 0 {
        let _ = crate::vfs::set_modified_ms(&dest, ms);
    }
    Ok(crate::vfs::modified_ms(&dest).unwrap_or_else(crate::time::now_ms))
}

fn write_local_file_timed(root: &Path, rel: &str, bytes: &[u8], mtime_ms: Option<u64>, accurate_mtime: bool) -> Result<u64, String> {
    write_local_file(root, rel, bytes)?;
    let path = rel_to_path(root, rel)?;
    if accurate_mtime && let Some(ms) = mtime_ms && ms > 0 {
        let _ = crate::vfs::set_modified_ms(&path, ms);
    }
    Ok(crate::vfs::modified_ms(&path).unwrap_or_else(crate::time::now_ms))
}

fn upload_bytes_timed(
    backend: &dyn RemoteBackend,
    rel: &str,
    bytes: &[u8],
    mtime_ms: u64,
    accurate_mtime: bool,
) -> Result<Option<String>, String> {
    let m = if accurate_mtime && mtime_ms > 0 { Some(mtime_ms) } else { None };
    backend.put_object_with_mtime(rel, bytes, m)
}

fn upload_file_timed(
    backend: &dyn RemoteBackend,
    rel: &str,
    src_path: &Path,
    mtime_ms: u64,
    accurate_mtime: bool,
) -> Result<Option<String>, String> {
    let m = if accurate_mtime && mtime_ms > 0 { Some(mtime_ms) } else { None };
    backend.put_object_from_file(rel, src_path, m)
}

fn resolve_remote_mtime(backend: &dyn RemoteBackend, rel: &str, obj: &RemoteObject, accurate_mtime: bool) -> Option<u64> {
    if accurate_mtime
        && let Ok(Some(hm)) = backend.head_mtime(rel)
    {
        return Some(hm);
    }
    obj.mtime_ms
}

fn sync_path_tier(rel: &str) -> u8 {
    let clean = rel.trim_matches('/');
    if clean == crate::store::INTERNAL || clean.starts_with(&format!("{}/", crate::store::INTERNAL)) {
        2
    } else if clean == ".assets" || clean.starts_with(".assets/") {
        1
    } else {
        0
    }
}

fn dir_parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(p, _)| p)
}

fn dir_depth(dir: &str) -> usize {
    if dir.is_empty() { 0 } else { dir.split('/').count() }
}

fn register_ancestor_dirs(rel: &str, child_dirs: &mut HashMap<String, BTreeSet<String>>) {
    let mut cur = dir_parent(rel);
    while !cur.is_empty() {
        let parent = dir_parent(cur);
        child_dirs.entry(parent.to_string()).or_default().insert(cur.to_string());
        cur = parent;
    }
}

#[derive(Clone, Debug)]
struct LocalMeta {
    size: u64,
    mtime_ms: u64,
    precomputed_sha256: Option<String>,
}

struct LocalTreeMeta {
    files_by_dir: HashMap<String, BTreeMap<String, LocalMeta>>,
    subdirs_by_dir: HashMap<String, BTreeSet<String>>,
    placeholders: BTreeSet<String>,
    total_files: usize,
    est_work_by_dir: HashMap<String, usize>,
    total_est_work: usize,
    dirty_dirs: HashSet<String>,
    max_remote_deletes: usize,
    max_remote_overwrites: usize,
}

fn prepare_sqlite_snapshots(
    root: &Path,
    snap_dir: &Path,
    sync_underscore: bool,
    cancel: Option<&AtomicBool>,
) -> Result<HashMap<String, TempFileGuard>, SyncError> {
    let mut out = HashMap::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir_path, dir_rel)) = stack.pop() {
        check_cancelled(cancel)?;
        let entries = std::fs::read_dir(&dir_path)
            .map_err(|e| SyncError::Local(format!("read dir {}: {e}", dir_path.display())))?;
        for entry in entries {
            let entry = entry.map_err(|e| SyncError::Local(format!("read dir entry in {}: {e}", dir_path.display())))?;
            let ft = entry
                .file_type()
                .map_err(|e| SyncError::Local(format!("file type {}: {e}", entry.path().display())))?;
            if ft.is_symlink() { continue; }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            let rel = if dir_rel.is_empty() { name.clone() } else { format!("{dir_rel}/{name}") };
            if ft.is_dir() {
                if !should_skip_dir_with(&rel, sync_underscore) {
                    stack.push((entry.path(), rel));
                }
            } else if ft.is_file()
                && is_syncable_rel_with(&rel, sync_underscore)
                && Path::new(&name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("sqlite"))
                && crate::table::sqlite::has_active_wal_or_journal(&entry.path())
            {
                let snap = crate::table::sqlite::checkpoint_or_snapshot_sqlite(&entry.path(), snap_dir)
                    .map_err(|e| SyncError::Local(format!("sqlite {rel} has unmerged WAL and could not be snapshotted: {e}")))?;
                if let Some(tmp_path) = snap {
                    out.insert(rel, TempFileGuard::from_existing(tmp_path));
                }
            }
        }
    }
    Ok(out)
}

fn scan_local_tree_meta(
    root: &Path,
    prev: &BTreeMap<String, SyncedFile>,
    offloaded_history: &BTreeSet<String>,
    sqlite_snapshots: &HashMap<String, TempFileGuard>,
    direction: SyncDirection,
    sync_underscore: bool,
    cancel: Option<&AtomicBool>,
) -> Result<LocalTreeMeta, SyncError> {
    let now_ms = crate::time::now_ms();
    let can_push = matches!(
        direction,
        SyncDirection::Bidirectional | SyncDirection::IncrementalPushOnly | SyncDirection::IncrementalPushAndDelete
    );
    let can_del_remote = matches!(direction, SyncDirection::Bidirectional | SyncDirection::IncrementalPushAndDelete);

    let mut files_by_dir: HashMap<String, BTreeMap<String, LocalMeta>> = HashMap::new();
    let mut subdirs_by_dir: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut placeholders: BTreeSet<String> = BTreeSet::new();
    let mut est_work_by_dir: HashMap<String, usize> = HashMap::new();
    let mut dirty_dirs: HashSet<String> = HashSet::new();
    let mut total_files = 0usize;
    let mut total_est_work = 0usize;
    let mut max_remote_overwrites = 0usize;
    let mut recent_checked = 0usize;

    let mark_dirty_chain = |dir: &str, dirty: &mut HashSet<String>| {
        let mut cur = dir;
        loop {
            if !dirty.insert(cur.to_string()) {
                break;
            }
            if cur.is_empty() {
                break;
            }
            cur = dir_parent(cur);
        }
    };

    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir_path, dir_rel)) = stack.pop() {
        check_cancelled(cancel)?;
        let entries = std::fs::read_dir(&dir_path)
            .map_err(|e| SyncError::Local(format!("read dir {}: {e}", dir_path.display())))?;
        for entry in entries {
            let entry = entry.map_err(|e| SyncError::Local(format!("read dir entry in {}: {e}", dir_path.display())))?;
            let ft = entry
                .file_type()
                .map_err(|e| SyncError::Local(format!("file type {}: {e}", entry.path().display())))?;
            if ft.is_symlink() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            let rel = if dir_rel.is_empty() { name } else { format!("{dir_rel}/{name}") };
            if ft.is_dir() {
                if !should_skip_dir_with(&rel, sync_underscore) {
                    subdirs_by_dir.entry(dir_rel.clone()).or_default().insert(rel.clone());
                    stack.push((entry.path(), rel));
                }
            } else if ft.is_file() {
                if let Some(real_rel) = super::engine::placeholder(&rel) {
                    if is_syncable_rel_with(&real_rel, sync_underscore) {
                        placeholders.insert(real_rel);
                    }
                    continue;
                }
                if !is_syncable_rel_with(&rel, sync_underscore) {
                    continue;
                }
                let live_meta = entry
                    .metadata()
                    .map_err(|e| SyncError::Local(format!("stat local file {rel}: {e}")))?;
                let mtime_ms = live_meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                let (size, mut precomputed_sha256) = if let Some(snap) = sqlite_snapshots.get(&rel) {
                    let (sha, snap_sz) = sha256_file(snap.path())
                        .map_err(|e| SyncError::Local(format!("read sqlite snapshot {rel}: {e}")))?;
                    (snap_sz, Some(sha))
                } else {
                    (live_meta.len(), None)
                };
                let changed_or_new = match prev.get(&rel) {
                    Some(p) => {
                        let unchanged = if let Some(ref snap_sha) = precomputed_sha256 {
                            *snap_sha == p.local_sha256
                        } else {
                            let same_stat = p.local_size == size
                                && p.local_mtime_ms == mtime_ms
                                && mtime_ms > 0
                                && !p.local_sha256.is_empty();
                            if same_stat && now_ms.saturating_sub(mtime_ms) > 2_000 {
                                precomputed_sha256 = Some(p.local_sha256.clone());
                                true
                            } else if same_stat && size <= 4 * 1024 * 1024 && recent_checked < 64 {
                                recent_checked += 1;
                                match sha256_file(&entry.path()) {
                                    Ok((sha, _)) => {
                                        let eq = sha == p.local_sha256;
                                        precomputed_sha256 = Some(sha);
                                        eq
                                    }
                                    Err(_) => false,
                                }
                            } else {
                                false
                            }
                        };
                        if !unchanged {
                            max_remote_overwrites += 1;
                            true
                        } else {
                            false
                        }
                    }
                    None => {
                        max_remote_overwrites += 1;
                        true
                    }
                };
                if changed_or_new && can_push {
                    *est_work_by_dir.entry(dir_rel.clone()).or_insert(0) += 1;
                    total_est_work += 1;
                    mark_dirty_chain(&dir_rel, &mut dirty_dirs);
                }
                files_by_dir
                    .entry(dir_rel.clone())
                    .or_default()
                    .insert(rel, LocalMeta { size, mtime_ms, precomputed_sha256 });
                total_files += 1;
            }
        }
    }

    placeholders.retain(|rel| {
        let parent = dir_parent(rel);
        !files_by_dir.get(parent).is_some_and(|m| m.contains_key(rel))
    });

    let mut max_remote_deletes = 0usize;
    for k in prev.keys() {
        if !is_syncable_rel_with(k, sync_underscore)
            || offloaded_history.contains(k)
            || placeholders.contains(k)
        {
            continue;
        }
        let parent = dir_parent(k);
        let exists_locally = files_by_dir.get(parent).is_some_and(|m| m.contains_key(k));
        if !exists_locally {
            max_remote_deletes += 1;
            if can_del_remote {
                *est_work_by_dir.entry(parent.to_string()).or_insert(0) += 1;
                total_est_work += 1;
                mark_dirty_chain(parent, &mut dirty_dirs);
            }
        }
    }

    Ok(LocalTreeMeta {
        files_by_dir,
        subdirs_by_dir,
        placeholders,
        total_files,
        est_work_by_dir,
        total_est_work,
        dirty_dirs,
        max_remote_deletes,
        max_remote_overwrites,
    })
}

fn materialize_local_dir_entries(
    library_dir: &Path,
    metas: Option<&BTreeMap<String, LocalMeta>>,
    prev: &BTreeMap<String, SyncedFile>,
    sqlite_snapshots: &HashMap<String, TempFileGuard>,
    now_ms: u64,
    cancel: Option<&AtomicBool>,
) -> Result<BTreeMap<String, LocalEntry>, SyncError> {
    let mut out = BTreeMap::new();
    let Some(metas) = metas else { return Ok(out) };
    for (rel, m) in metas {
        check_cancelled(cancel)?;
        let sha256 = if let Some(sha) = &m.precomputed_sha256 {
            sha.clone()
        } else if let Some(snap) = sqlite_snapshots.get(rel) {
            match sha256_file_cancellable(snap.path(), cancel)? {
                Some((sha, _)) => sha,
                None => continue,
            }
        } else {
            let cached = prev.get(rel).filter(|p| {
                p.local_size == m.size
                    && p.local_mtime_ms == m.mtime_ms
                    && m.mtime_ms > 0
                    && now_ms.saturating_sub(m.mtime_ms) > 2_000
                    && !p.local_sha256.is_empty()
            });
            match cached {
                Some(p) => p.local_sha256.clone(),
                None => {
                    let path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                    match sha256_file_cancellable(&path, cancel)? {
                        Some((sha, _)) => sha,
                        None => continue,
                    }
                }
            }
        };
        out.insert(rel.clone(), LocalEntry { sha256, size: m.size, mtime_ms: m.mtime_ms });
    }
    Ok(out)
}

fn scan_local_files_fast(
    root: &Path,
    prev: &BTreeMap<String, SyncedFile>,
    sqlite_snapshots: &HashMap<String, TempFileGuard>,
    sync_underscore: bool,
) -> Result<(BTreeMap<String, LocalEntry>, BTreeSet<String>), String> {
    let now_ms = crate::time::now_ms();
    let mut out = BTreeMap::new();
    let mut placeholders = BTreeSet::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("read dir {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read dir entry in {}: {e}", dir.display()))?;
            let ft = entry.file_type().map_err(|e| format!("file type {}: {e}", entry.path().display()))?;
            if ft.is_symlink() { continue; }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            if ft.is_dir() {
                if !should_skip_dir_with(&rel, sync_underscore) {
                    stack.push((entry.path(), rel));
                }
            } else if ft.is_file() {
                if let Some(real_rel) = super::engine::placeholder(&rel) {
                    if is_syncable_rel_with(&real_rel, sync_underscore) {
                        placeholders.insert(real_rel);
                    }
                    continue;
                }
                if !is_syncable_rel_with(&rel, sync_underscore) {
                    continue;
                }
                let meta = entry.metadata().map_err(|e| format!("stat local file {rel}: {e}"))?;
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                let (sha256, size) = if let Some(snap) = sqlite_snapshots.get(&rel) {
                    sha256_file(snap.path())
                        .map_err(|e| format!("read sqlite snapshot {rel}: {e}"))?
                } else {
                    let size = meta.len();
                    let cached = prev.get(&rel).filter(|p| {
                        p.local_size == size
                            && p.local_mtime_ms == mtime_ms
                            && mtime_ms > 0
                            && now_ms.saturating_sub(mtime_ms) > 2_000
                            && !p.local_sha256.is_empty()
                    });
                    let sha = match cached {
                        Some(p) => p.local_sha256.clone(),
                        None => sha256_file(&entry.path())
                            .map_err(|e| format!("read local file {rel}: {e}"))?
                            .0,
                    };
                    (sha, size)
                };
                out.insert(rel, LocalEntry { sha256, size, mtime_ms });
            }
        }
    }
    placeholders.retain(|rel| !out.contains_key(rel));
    Ok((out, placeholders))
}

static IN_PROC_SYNC_LOCKS: LazyLock<(Mutex<BTreeSet<PathBuf>>, Condvar)> =
    LazyLock::new(|| (Mutex::new(BTreeSet::new()), Condvar::new()));

struct SyncLockGuard {
    key: PathBuf,
    file: Option<std::fs::File>,
}

impl SyncLockGuard {
    fn acquire(state_root: &Path) -> Result<Self, SyncError> {
        Self::acquire_cancellable(state_root, None)
    }

    fn acquire_cancellable(state_root: &Path, cancel: Option<&AtomicBool>) -> Result<Self, SyncError> {
        const LOCK_TIMEOUT: Duration = Duration::from_secs(60);
        let deadline = Instant::now() + LOCK_TIMEOUT;
        std::fs::create_dir_all(state_root)
            .map_err(|e| SyncError::Local(format!("create sync state dir {}: {e}", state_root.display())))?;
        let key = crate::vault::canonical(state_root);
        {
            let (lock, cvar) = &*IN_PROC_SYNC_LOCKS;
            let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !held.insert(key.clone()) {
                if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
                    return Err(SyncError::Cancelled);
                }
                if Instant::now() >= deadline {
                    return Err(SyncError::Local("timed out waiting for another sync to finish".to_string()));
                }
                let (next, _) = cvar.wait_timeout(held, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner());
                held = next;
            }
        }
        let release_mem = || {
            let (lock, cvar) = &*IN_PROC_SYNC_LOCKS;
            lock.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
            cvar.notify_all();
        };
        let lock_path = state_root.join("storage-sync.lock");
        let file = match std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
        {
            Ok(f) => f,
            Err(e) => {
                release_mem();
                return Err(SyncError::Local(format!("acquire sync lock {}: {e}", lock_path.display())));
            }
        };
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self { key, file: Some(file) }),
                Err(std::fs::TryLockError::WouldBlock) => {
                    if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
                        release_mem();
                        return Err(SyncError::Cancelled);
                    }
                    if Instant::now() >= deadline {
                        release_mem();
                        return Err(SyncError::Local(format!(
                            "timed out waiting for sync lock {}",
                            lock_path.display()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(std::fs::TryLockError::Error(e)) => {
                    release_mem();
                    return Err(SyncError::Local(format!("acquire sync lock {}: {e}", lock_path.display())));
                }
            }
        }
    }
}

impl Drop for SyncLockGuard {
    fn drop(&mut self) {
        let _ = self.file.take();
        let (lock, cvar) = &*IN_PROC_SYNC_LOCKS;
        lock.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.key);
        cvar.notify_all();
    }
}

fn outcome_had_changes(o: &SyncOutcome) -> bool {
    o.summary.uploaded > 0
        || o.summary.downloaded > 0
        || o.summary.deleted_local > 0
        || o.summary.deleted_remote > 0
        || o.summary.conflicts > 0
        || o.merged > 0
}

fn normalize_lf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> Result<(), SyncError> {
    if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) || is_http_cancelled() {
        Err(SyncError::Cancelled)
    } else {
        Ok(())
    }
}

pub fn sync_profile_with_backend(
    library_dir: &Path,
    state_root: &Path,
    profile: &SyncProfile,
    settings: &GlobalSyncSettings,
    backend: &dyn RemoteBackend,
    override_protect: bool,
) -> Result<SyncOutcome, SyncError> {
    let _lock = SyncLockGuard::acquire(state_root)?;
    sync_profile_with_backend_unlocked(
        library_dir,
        state_root,
        profile,
        settings,
        backend,
        override_protect,
        None,
        None,
    )
    .0
}

fn check_plaintext_vs_encrypted_remote(settings: &GlobalSyncSettings, has_crypt_header: bool) -> Result<(), SyncError> {
    if settings.encryption.mode == EncryptionMode::None && has_crypt_header {
        return Err(SyncError::EncryptionMismatch(format!(
            "encryption mismatch: remote vault is encrypted ({CRYPT_HEADER_KEY} exists) while local encryption is disabled"
        )));
    }
    Ok(())
}

fn upload_file_timed_if_match(
    backend: &dyn RemoteBackend,
    rel: &str,
    src_path: &Path,
    mtime_ms: u64,
    accurate_mtime: bool,
    expected_etag: Option<&str>,
) -> Result<Option<String>, String> {
    let m = if accurate_mtime && mtime_ms > 0 { Some(mtime_ms) } else { None };
    backend.put_object_from_file_if_match(rel, src_path, m, expected_etag)
}

#[allow(clippy::too_many_arguments)]
fn sync_profile_with_backend_unlocked(
    library_dir: &Path,
    state_root: &Path,
    profile: &SyncProfile,
    settings: &GlobalSyncSettings,
    backend: &dyn RemoteBackend,
    override_protect: bool,
    cancel: Option<&AtomicBool>,
    progress: Option<&(dyn Fn(SyncProgress) + Send + Sync)>,
) -> (Result<SyncOutcome, SyncError>, bool) {
    if let Err(e) = check_cancelled(cancel) {
        return (Err(e), false);
    }
    if !library_dir.is_dir() {
        return (
            Err(SyncError::Local(format!("library directory does not exist: {}", library_dir.display()))),
            false,
        );
    }
    if let Err(e) = settings.validate() {
        return (Err(SyncError::ConfigInvalid(e)), false);
    }
    crate::writers::flush(library_dir);
    crate::table::sqlite::checkpoint_wal_dir(library_dir);

    let mut bstate = match try_load_backend_state(state_root, library_dir, &profile.id) {
        Ok(s) => s,
        Err(e) => return (Err(SyncError::Local(e)), false),
    };
    let cur_fp = profile_target_fingerprint(profile);
    let enc_sig = encryption_signature(&settings.encryption);
    let mut target_changed = false;
    if let Some(ref prev_fp) = bstate.target_fingerprint && prev_fp != &cur_fp {
        bstate.files.clear();
        bstate.offloaded_history.clear();
        bstate.remote_cursor = None;
        clear_remote_delta_cache(state_root, &profile.id);
        target_changed = true;
    }
    let prev_state = bstate.files.clone();
    let mut offloaded_history = bstate.offloaded_history.clone();
    let sync_underscore = settings.sync_underscore_items;
    let allow_remote_writes = !matches!(
        settings.direction,
        SyncDirection::IncrementalPullOnly | SyncDirection::IncrementalPullAndDelete
    );
    let record_err = |bstate: &mut BackendState, e: SyncError, save_progress: bool| -> SyncError {
        if matches!(e, SyncError::EncryptionMismatch(_)) {
            bstate.last_error = Some(e.to_string());
            bstate.last_error_at = Some(crate::time::now());
            let _ = save_backend_state(state_root, &profile.id, bstate);
            return e;
        }
        bstate.target_fingerprint = Some(cur_fp.clone());
        if matches!(e, SyncError::Cancelled) {
            if save_progress {
                let _ = save_backend_state(state_root, &profile.id, bstate);
            }
            return e;
        }
        bstate.last_error = Some(e.to_string());
        bstate.last_error_at = Some(crate::time::now());
        let _ = save_backend_state(state_root, &profile.id, bstate);
        e
    };

    let p2_tmp_dir = state_root.join("tmp");
    let sqlite_snapshots = match prepare_sqlite_snapshots(library_dir, &p2_tmp_dir, sync_underscore, cancel) {
        Ok(s) => s,
        Err(e) => return (Err(record_err(&mut bstate, e, false)), false),
    };

    let mut next_files: BTreeMap<String, SyncedFile> = prev_state
        .iter()
        .filter(|(k, _)| is_syncable_rel_with(k, sync_underscore))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut state_dirty = target_changed || next_files.len() != prev_state.len();
    let mut outcome = SyncOutcome::default();
    let mut missing_etag_uploads: Vec<(String, String, u64, u64, Option<u64>)> = Vec::new();
    let mut prefetched_remote: HashMap<String, (TempFileGuard, String, u64)> = HashMap::new();
    let mut updated_delta_cursor: Option<String> = None;

    let download_to_temp = |rel: &str, tmp_dir: &Path| -> Result<(TempFileGuard, String, u64), SyncError> {
        let tmp = TempFileGuard::in_dir(tmp_dir, "dl").map_err(SyncError::Local)?;
        backend.get_object_to_file(rel, tmp.path()).map_err(classify_backend_error)?;
        let Some((sha, size)) = sha256_file_cancellable(tmp.path(), cancel)? else {
            return Err(SyncError::Local(format!("downloaded temp file missing for {rel}")));
        };
        Ok((tmp, sha, size))
    };

    let record_upload = |rel: String,
                         sha: String,
                         size: u64,
                         local_mtime_ms: u64,
                         remote_mtime_ms: Option<u64>,
                         etag_opt: Option<String>,
                         next: &mut BTreeMap<String, SyncedFile>,
                         missing: &mut Vec<(String, String, u64, u64, Option<u64>)>| {
        if let Some(e) = etag_opt.map(|v| normalize_etag(&v)).filter(|v| !v.is_empty()) {
            next.insert(rel, SyncedFile {
                local_sha256: sha,
                remote_etag: e,
                local_size: size,
                local_mtime_ms,
                remote_mtime_ms,
            });
        } else {
            next.insert(rel.clone(), SyncedFile {
                local_sha256: sha.clone(),
                remote_etag: format!("sz:{size}"),
                local_size: size,
                local_mtime_ms,
                remote_mtime_ms,
            });
            missing.push((rel, sha, size, local_mtime_ms, remote_mtime_ms));
        }
    };

    let apply_keep_both = |rel: &str,
                           local_sha: &str,
                           local_mtime: u64,
                           local_bytes: &[u8],
                           r: &RemoteObject,
                           remote_bytes: &[u8],
                           remote_sha: &str,
                           write_primary: Option<&[u8]>,
                           outcome: &mut SyncOutcome,
                           next_files: &mut BTreeMap<String, SyncedFile>,
                           missing: &mut Vec<(String, String, u64, u64, Option<u64>)>,
                           state_dirty: &mut bool|
     -> Result<(), SyncError> {
        let crel = write_conflict_copy(library_dir, rel, remote_bytes).map_err(SyncError::Local)?;
        let cmtime = rel_to_path(library_dir, &crel)
            .ok()
            .and_then(|p| crate::vfs::modified_ms(&p))
            .unwrap_or_else(crate::time::now_ms);
        let (primary_bytes, primary_sha, primary_mtime) = match write_primary {
            Some(pb) if pb != local_bytes => {
                snapshot_before_overwrite(library_dir, rel, local_bytes);
                let m = write_local_file_timed(library_dir, rel, pb, None, false).map_err(SyncError::Local)?;
                outcome.local_mutated = true;
                (pb.to_vec(), sha256_hex(pb), m)
            }
            _ => (local_bytes.to_vec(), local_sha.to_string(), local_mtime),
        };
        outcome.summary.conflicts += 1;
        outcome.local_mutated = true;
        let restore_prev = |next_files: &mut BTreeMap<String, SyncedFile>| {
            match prev_state.get(rel) {
                Some(p) => { next_files.insert(rel.to_string(), p.clone()); }
                None => { next_files.remove(rel); }
            }
        };
        match upload_bytes_timed(backend, &crel, remote_bytes, cmtime, settings.accurate_mtime) {
            Ok(etag) => {
                outcome.summary.uploaded += 1;
                outcome.remote_mutated = true;
                save_base(state_root, &crel, remote_sha, remote_bytes);
                record_upload(
                    crel,
                    remote_sha.to_string(),
                    remote_bytes.len() as u64,
                    cmtime,
                    r.mtime_ms,
                    etag,
                    next_files,
                    missing,
                );
                *state_dirty = true;
            }
            Err(e) => {
                restore_prev(next_files);
                return Err(classify_backend_error(e));
            }
        }
        match upload_bytes_timed(backend, rel, &primary_bytes, primary_mtime, settings.accurate_mtime) {
            Ok(etag) => {
                outcome.summary.uploaded += 1;
                outcome.remote_mutated = true;
                save_base(state_root, rel, &primary_sha, &primary_bytes);
                record_upload(
                    rel.to_string(),
                    primary_sha,
                    primary_bytes.len() as u64,
                    primary_mtime,
                    Some(primary_mtime),
                    etag,
                    next_files,
                    missing,
                );
                *state_dirty = true;
                Ok(())
            }
            Err(e) => {
                restore_prev(next_files);
                Err(classify_backend_error(e))
            }
        }
    };

    let resolve_conflict = |rel: &str,
                            local_bytes: &[u8],
                            local_sha: &str,
                            local_size: u64,
                            local_mtime: u64,
                            r: &RemoteObject,
                            remote_bytes: &[u8],
                            remote_sha: &str,
                            prev: Option<&SyncedFile>,
                            outcome: &mut SyncOutcome,
                            next_files: &mut BTreeMap<String, SyncedFile>,
                            missing: &mut Vec<(String, String, u64, u64, Option<u64>)>,
                            state_dirty: &mut bool|
     -> Result<(), SyncError> {
        if remote_sha == local_sha {
            outcome.summary.unchanged += 1;
            save_base(state_root, rel, remote_sha, remote_bytes);
            next_files.insert(rel.to_string(), SyncedFile {
                local_sha256: local_sha.to_string(),
                remote_etag: r.etag.clone(),
                local_size,
                local_mtime_ms: local_mtime,
                remote_mtime_ms: r.mtime_ms,
            });
            return Ok(());
        }
        let push_local_win = |outcome: &mut SyncOutcome, next_files: &mut BTreeMap<String, SyncedFile>, missing: &mut Vec<(String, String, u64, u64, Option<u64>)>| -> Result<(), SyncError> {
            let etag = upload_bytes_timed(backend, rel, local_bytes, local_mtime, settings.accurate_mtime).map_err(classify_backend_error)?;
            save_base(state_root, rel, local_sha, local_bytes);
            outcome.summary.uploaded += 1;
            outcome.remote_mutated = true;
            record_upload(rel.to_string(), local_sha.to_string(), local_size, local_mtime, Some(local_mtime), etag, next_files, missing);
            Ok(())
        };
        let pull_remote_win = |rmtime: Option<u64>, outcome: &mut SyncOutcome, next_files: &mut BTreeMap<String, SyncedFile>| -> Result<(), SyncError> {
            snapshot_before_overwrite(library_dir, rel, local_bytes);
            let lmtime = write_local_file_timed(library_dir, rel, remote_bytes, rmtime, settings.accurate_mtime).map_err(SyncError::Local)?;
            save_base(state_root, rel, remote_sha, remote_bytes);
            outcome.summary.downloaded += 1;
            outcome.local_mutated = true;
            next_files.insert(rel.to_string(), SyncedFile {
                local_sha256: remote_sha.to_string(),
                remote_etag: r.etag.clone(),
                local_size: remote_bytes.len() as u64,
                local_mtime_ms: lmtime,
                remote_mtime_ms: rmtime,
            });
            Ok(())
        };
        let is_vault_manifest = rel == crate::doc_crypto::FOLDER_MANIFEST_FILE
            || rel.ends_with(&format!("/{}", crate::doc_crypto::FOLDER_MANIFEST_FILE));
        if is_vault_manifest {
            return apply_keep_both(rel, local_sha, local_mtime, local_bytes, r, remote_bytes, remote_sha, None, outcome, next_files, missing, state_dirty);
        }
        match settings.conflict {
            ConflictStrategy::SmartMerge => {
                let kind = Kind::of_name(rel);
                if kind != Kind::Other {
                    if !crate::doc_crypto::is_encrypted_bytes(local_bytes)
                        && !crate::doc_crypto::is_encrypted_bytes(remote_bytes)
                        && normalize_lf(local_bytes) == normalize_lf(remote_bytes)
                    {
                        let etag = upload_bytes_timed(backend, rel, local_bytes, local_mtime, settings.accurate_mtime).map_err(classify_backend_error)?;
                        save_base(state_root, rel, local_sha, local_bytes);
                        outcome.remote_mutated = true;
                        record_upload(rel.to_string(), local_sha.to_string(), local_size, local_mtime, Some(local_mtime), etag, next_files, missing);
                        outcome.merged += 1;
                        return Ok(());
                    }
                    let base_bytes = prev.and_then(|p| load_base(state_root, &p.local_sha256));
                    match merge_file(base_bytes.as_deref(), local_bytes, remote_bytes, kind) {
                        FileMerge::Clean(merged) => {
                            let msha = sha256_hex(&merged);
                            let lmtime = if merged != local_bytes {
                                snapshot_before_overwrite(library_dir, rel, local_bytes);
                                outcome.local_mutated = true;
                                write_local_file_timed(library_dir, rel, &merged, None, false).map_err(SyncError::Local)?
                            } else {
                                local_mtime
                            };
                            save_base(state_root, rel, &msha, &merged);
                            if merged != remote_bytes {
                                let etag = upload_bytes_timed(backend, rel, &merged, lmtime, settings.accurate_mtime).map_err(classify_backend_error)?;
                                outcome.remote_mutated = true;
                                record_upload(rel.to_string(), msha, merged.len() as u64, lmtime, Some(lmtime), etag, next_files, missing);
                            } else {
                                next_files.insert(rel.to_string(), SyncedFile {
                                    local_sha256: msha,
                                    remote_etag: r.etag.clone(),
                                    local_size: merged.len() as u64,
                                    local_mtime_ms: lmtime,
                                    remote_mtime_ms: r.mtime_ms,
                                });
                            }
                            outcome.merged += 1;
                            Ok(())
                        }
                        FileMerge::Conflicts { merged, regions, .. } => {
                            let write_primary = (!regions.is_empty()).then_some(merged.as_slice());
                            apply_keep_both(rel, local_sha, local_mtime, local_bytes, r, remote_bytes, remote_sha, write_primary, outcome, next_files, missing, state_dirty)
                        }
                    }
                } else {
                    apply_keep_both(rel, local_sha, local_mtime, local_bytes, r, remote_bytes, remote_sha, None, outcome, next_files, missing, state_dirty)
                }
            }
            ConflictStrategy::KeepBoth => {
                apply_keep_both(rel, local_sha, local_mtime, local_bytes, r, remote_bytes, remote_sha, None, outcome, next_files, missing, state_dirty)
            }
            ConflictStrategy::KeepNewer => {
                let rm = resolve_remote_mtime(backend, rel, r, settings.accurate_mtime);
                match rm {
                    Some(rt) if rt > local_mtime => pull_remote_win(Some(rt), outcome, next_files),
                    Some(rt) if local_mtime > rt => push_local_win(outcome, next_files, missing),
                    _ => apply_keep_both(rel, local_sha, local_mtime, local_bytes, r, remote_bytes, remote_sha, None, outcome, next_files, missing, state_dirty),
                }
            }
            ConflictStrategy::KeepLarger => {
                if local_bytes.len() > remote_bytes.len() {
                    push_local_win(outcome, next_files, missing)
                } else if remote_bytes.len() > local_bytes.len() {
                    pull_remote_win(r.mtime_ms, outcome, next_files)
                } else {
                    let rm = resolve_remote_mtime(backend, rel, r, settings.accurate_mtime);
                    match rm {
                        Some(rt) if rt > local_mtime => pull_remote_win(rm, outcome, next_files),
                        Some(rt) if local_mtime > rt => push_local_win(outcome, next_files, missing),
                        _ => apply_keep_both(rel, local_sha, local_mtime, local_bytes, r, remote_bytes, remote_sha, None, outcome, next_files, missing, state_dirty),
                    }
                }
            }
            ConflictStrategy::KeepLocal => push_local_win(outcome, next_files, missing),
            ConflictStrategy::KeepRemote => pull_remote_win(r.mtime_ms, outcome, next_files),
        }
    };

    #[allow(clippy::too_many_arguments)]
    let apply_keep_both_files = |rel: &str,
                                 local_path: &Path,
                                 local_sha: &str,
                                 local_size: u64,
                                 local_mtime: u64,
                                 r: &RemoteObject,
                                 remote_tmp: TempFileGuard,
                                 remote_sha: &str,
                                 remote_size: u64,
                                 outcome: &mut SyncOutcome,
                                 next_files: &mut BTreeMap<String, SyncedFile>,
                                 missing: &mut Vec<(String, String, u64, u64, Option<u64>)>,
                                 state_dirty: &mut bool|
     -> Result<(), SyncError> {
        let crel = write_conflict_copy_from_temp(library_dir, rel, remote_tmp, remote_sha, remote_size)
            .map_err(SyncError::Local)?;
        let cpath = rel_to_path(library_dir, &crel).map_err(SyncError::Local)?;
        let cmtime = crate::vfs::modified_ms(&cpath).unwrap_or_else(crate::time::now_ms);
        outcome.summary.conflicts += 1;
        outcome.local_mutated = true;
        let restore_prev = |next_files: &mut BTreeMap<String, SyncedFile>| {
            match prev_state.get(rel) {
                Some(p) => { next_files.insert(rel.to_string(), p.clone()); }
                None => { next_files.remove(rel); }
            }
        };
        match upload_file_timed(backend, &crel, &cpath, cmtime, settings.accurate_mtime) {
            Ok(etag) => {
                outcome.summary.uploaded += 1;
                outcome.remote_mutated = true;
                save_base_from_file(state_root, &crel, remote_sha, &cpath, remote_size);
                record_upload(
                    crel,
                    remote_sha.to_string(),
                    remote_size,
                    cmtime,
                    r.mtime_ms,
                    etag,
                    next_files,
                    missing,
                );
                *state_dirty = true;
            }
            Err(e) => {
                restore_prev(next_files);
                return Err(classify_backend_error(e));
            }
        }
        match upload_file_timed(backend, rel, local_path, local_mtime, settings.accurate_mtime) {
            Ok(etag) => {
                outcome.summary.uploaded += 1;
                outcome.remote_mutated = true;
                save_base_from_file(state_root, rel, local_sha, local_path, local_size);
                record_upload(
                    rel.to_string(),
                    local_sha.to_string(),
                    local_size,
                    local_mtime,
                    Some(local_mtime),
                    etag,
                    next_files,
                    missing,
                );
                *state_dirty = true;
                Ok(())
            }
            Err(e) => {
                restore_prev(next_files);
                Err(classify_backend_error(e))
            }
        }
    };

    #[allow(clippy::too_many_arguments)]
    let resolve_conflict_files = |rel: &str,
                                  local_path: &Path,
                                  local_sha: &str,
                                  local_size: u64,
                                  local_mtime: u64,
                                  r: &RemoteObject,
                                  remote_tmp: TempFileGuard,
                                  remote_sha: &str,
                                  remote_size: u64,
                                  prev: Option<&SyncedFile>,
                                  outcome: &mut SyncOutcome,
                                  next_files: &mut BTreeMap<String, SyncedFile>,
                                  missing: &mut Vec<(String, String, u64, u64, Option<u64>)>,
                                  state_dirty: &mut bool|
     -> Result<(), SyncError> {
        if remote_sha == local_sha {
            outcome.summary.unchanged += 1;
            save_base_from_file(state_root, rel, remote_sha, local_path, local_size);
            next_files.insert(rel.to_string(), SyncedFile {
                local_sha256: local_sha.to_string(),
                remote_etag: r.etag.clone(),
                local_size,
                local_mtime_ms: local_mtime,
                remote_mtime_ms: r.mtime_ms,
            });
            return Ok(());
        }
        let is_vault_manifest = rel == crate::doc_crypto::FOLDER_MANIFEST_FILE
            || rel.ends_with(&format!("/{}", crate::doc_crypto::FOLDER_MANIFEST_FILE));
        let can_text_merge = settings.conflict == ConflictStrategy::SmartMerge
            && !is_vault_manifest
            && Kind::of_name(rel) != Kind::Other
            && local_size <= MAX_BASE_SNAPSHOT_BYTES as u64
            && remote_size <= MAX_BASE_SNAPSHOT_BYTES as u64;
        if can_text_merge {
            let local_bytes = std::fs::read(local_path).map_err(|e| SyncError::Local(format!("read {rel}: {e}")))?;
            let remote_bytes = std::fs::read(remote_tmp.path()).map_err(|e| SyncError::Local(format!("read temp {rel}: {e}")))?;
            drop(remote_tmp);
            return resolve_conflict(
                rel,
                &local_bytes,
                local_sha,
                local_size,
                local_mtime,
                r,
                &remote_bytes,
                remote_sha,
                prev,
                outcome,
                next_files,
                missing,
                state_dirty,
            );
        }
        let push_local_win = |outcome: &mut SyncOutcome, next_files: &mut BTreeMap<String, SyncedFile>, missing: &mut Vec<(String, String, u64, u64, Option<u64>)>| -> Result<(), SyncError> {
            let etag = upload_file_timed(backend, rel, local_path, local_mtime, settings.accurate_mtime).map_err(classify_backend_error)?;
            save_base_from_file(state_root, rel, local_sha, local_path, local_size);
            outcome.summary.uploaded += 1;
            outcome.remote_mutated = true;
            record_upload(rel.to_string(), local_sha.to_string(), local_size, local_mtime, Some(local_mtime), etag, next_files, missing);
            Ok(())
        };
        let pull_remote_win = |remote_tmp: TempFileGuard, rmtime: Option<u64>, outcome: &mut SyncOutcome, next_files: &mut BTreeMap<String, SyncedFile>| -> Result<(), SyncError> {
            snapshot_before_overwrite_file(library_dir, rel, local_path);
            let lmtime = commit_temp_file_timed(library_dir, rel, remote_tmp, rmtime, settings.accurate_mtime).map_err(SyncError::Local)?;
            save_base_from_file(state_root, rel, remote_sha, local_path, remote_size);
            outcome.summary.downloaded += 1;
            outcome.local_mutated = true;
            next_files.insert(rel.to_string(), SyncedFile {
                local_sha256: remote_sha.to_string(),
                remote_etag: r.etag.clone(),
                local_size: remote_size,
                local_mtime_ms: lmtime,
                remote_mtime_ms: rmtime,
            });
            Ok(())
        };
        if is_vault_manifest {
            return apply_keep_both_files(rel, local_path, local_sha, local_size, local_mtime, r, remote_tmp, remote_sha, remote_size, outcome, next_files, missing, state_dirty);
        }
        match settings.conflict {
            ConflictStrategy::SmartMerge | ConflictStrategy::KeepBoth => {
                apply_keep_both_files(rel, local_path, local_sha, local_size, local_mtime, r, remote_tmp, remote_sha, remote_size, outcome, next_files, missing, state_dirty)
            }
            ConflictStrategy::KeepNewer => {
                let rm = resolve_remote_mtime(backend, rel, r, settings.accurate_mtime);
                match rm {
                    Some(rt) if rt > local_mtime => pull_remote_win(remote_tmp, Some(rt), outcome, next_files),
                    Some(rt) if local_mtime > rt => push_local_win(outcome, next_files, missing),
                    _ => apply_keep_both_files(rel, local_path, local_sha, local_size, local_mtime, r, remote_tmp, remote_sha, remote_size, outcome, next_files, missing, state_dirty),
                }
            }
            ConflictStrategy::KeepLarger => {
                if local_size > remote_size {
                    push_local_win(outcome, next_files, missing)
                } else if remote_size > local_size {
                    pull_remote_win(remote_tmp, r.mtime_ms, outcome, next_files)
                } else {
                    let rm = resolve_remote_mtime(backend, rel, r, settings.accurate_mtime);
                    match rm {
                        Some(rt) if rt > local_mtime => pull_remote_win(remote_tmp, rm, outcome, next_files),
                        Some(rt) if local_mtime > rt => push_local_win(outcome, next_files, missing),
                        _ => apply_keep_both_files(rel, local_path, local_sha, local_size, local_mtime, r, remote_tmp, remote_sha, remote_size, outcome, next_files, missing, state_dirty),
                    }
                }
            }
            ConflictStrategy::KeepLocal => push_local_win(outcome, next_files, missing),
            ConflictStrategy::KeepRemote => pull_remote_win(remote_tmp, r.mtime_ms, outcome, next_files),
        }
    };

    let mut mutated_since_ckpt = 0usize;
    let mut last_ckpt = Instant::now();
    let checkpoint_state = |next: &BTreeMap<String, SyncedFile>, offloaded: &BTreeSet<String>| {
        let mut snap = bstate.clone();
        snap.files = next.clone();
        snap.target_fingerprint = Some(cur_fp.clone());
        snap.offloaded_history = offloaded.clone();
        let _ = save_backend_state(state_root, &profile.id, &snap);
    };

    let mut done_work = 0usize;
    let emit_progress = |done: usize, total: usize| {
        if let Some(cb) = progress {
            cb(SyncProgress { backend_id: profile.id.clone(), done, total });
        }
    };

    let resolve_pull_only_mid_sync_conflict = |rel: &str,
                                               remote_tmp: TempFileGuard,
                                               remote_sha: &str,
                                               remote_size: u64,
                                               outcome: &mut SyncOutcome,
                                               next_files: &mut BTreeMap<String, SyncedFile>,
                                               state_dirty: &mut bool|
     -> Result<(), SyncError> {
        let _ = write_conflict_copy_from_temp(library_dir, rel, remote_tmp, remote_sha, remote_size)
            .map_err(SyncError::Local)?;
        outcome.summary.conflicts += 1;
        outcome.local_mutated = true;
        match prev_state.get(rel) {
            Some(p) => { next_files.insert(rel.to_string(), p.clone()); }
            None => { next_files.remove(rel); }
        }
        *state_dirty = true;
        Ok(())
    };

    #[allow(clippy::too_many_arguments)]
    let execute_single_op = |op: &PlannedOp,
                             local: Option<&LocalEntry>,
                             remote: Option<&RemoteObject>,
                             prev: Option<&SyncedFile>,
                             placeholders: &BTreeSet<String>,
                             outcome: &mut SyncOutcome,
                             next_files: &mut BTreeMap<String, SyncedFile>,
                             offloaded_history: &mut BTreeSet<String>,
                             missing_etag_uploads: &mut Vec<(String, String, u64, u64, Option<u64>)>,
                             prefetched_remote: &mut HashMap<String, (TempFileGuard, String, u64)>,
                             state_dirty: &mut bool,
                             mutated_since_ckpt: &mut usize|
     -> Result<(), SyncError> {
        let rel = &op.rel;
        match op.kind {
            SyncOpKind::Skip => {
                if local.is_none()
                    && remote.is_none()
                    && !placeholders.contains(rel)
                    && next_files.remove(rel).is_some()
                {
                    *state_dirty = true;
                }
                outcome.skipped += 1;
            }
            SyncOpKind::Unchanged => {
                if let (Some(l), Some(r)) = (local, remote) {
                    outcome.summary.unchanged += 1;
                    next_files.insert(rel.clone(), SyncedFile {
                        local_sha256: l.sha256.clone(),
                        remote_etag: r.etag.clone(),
                        local_size: l.size,
                        local_mtime_ms: l.mtime_ms,
                        remote_mtime_ms: r.mtime_ms.or_else(|| prev.and_then(|p| p.remote_mtime_ms)),
                    });
                }
            }
            SyncOpKind::Upload { overwrite } => {
                let Some(l) = local else { return Ok(()) };
                let live_path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                let read_path = sqlite_snapshots.get(rel).map(|g| g.path()).unwrap_or(live_path.as_path());
                let Some((actual_sha, actual_size)) = sha256_file_cancellable(read_path, cancel)? else {
                    outcome.skipped += 1;
                    return Ok(());
                };
                let actual_mtime = crate::vfs::modified_ms(&live_path).unwrap_or(l.mtime_ms);
                let expected_etag = if overwrite && settings.direction == SyncDirection::Bidirectional {
                    remote.map(|r| r.etag.as_str()).filter(|e| !e.is_empty() && !is_weak_size_only_etag(e))
                } else {
                    None
                };
                match upload_file_timed_if_match(backend, rel, read_path, actual_mtime, settings.accurate_mtime, expected_etag) {
                    Ok(etag) => {
                        save_base_from_file(state_root, rel, &actual_sha, read_path, actual_size);
                        outcome.summary.uploaded += 1;
                        outcome.remote_mutated = true;
                        record_upload(
                            rel.clone(),
                            actual_sha,
                            actual_size,
                            actual_mtime,
                            settings.accurate_mtime.then_some(actual_mtime),
                            etag,
                            next_files,
                            missing_etag_uploads,
                        );
                        offloaded_history.remove(rel);
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                    }
                    Err(e) if expected_etag.is_some() && is_precondition_failed_error(&e) => {
                        let tmp_dir = live_path.parent().unwrap_or(library_dir);
                        let (remote_tmp, remote_sha, remote_size) = download_to_temp(rel, tmp_dir)?;
                        let fresh_rmtime = backend.head_mtime(rel).ok().flatten();
                        let fresh_r = RemoteObject {
                            key: rel.clone(),
                            etag: String::new(),
                            size: remote_size,
                            mtime_ms: fresh_rmtime,
                        };
                        resolve_conflict_files(
                            rel,
                            read_path,
                            &actual_sha,
                            actual_size,
                            actual_mtime,
                            &fresh_r,
                            remote_tmp,
                            &remote_sha,
                            remote_size,
                            prev,
                            outcome,
                            next_files,
                            missing_etag_uploads,
                            state_dirty,
                        )?;
                        if let Some(entry) = next_files.get(rel).cloned()
                            && (entry.remote_etag.is_empty() || is_weak_size_only_etag(&entry.remote_etag))
                            && !missing_etag_uploads.iter().any(|(k, ..)| k == rel)
                        {
                            missing_etag_uploads.push((
                                rel.clone(),
                                entry.local_sha256,
                                entry.local_size,
                                entry.local_mtime_ms,
                                entry.remote_mtime_ms,
                            ));
                        }
                        offloaded_history.remove(rel);
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                    }
                    Err(e) => return Err(classify_backend_error(e)),
                }
            }
            SyncOpKind::Download { overwrite } => {
                let Some(r) = remote else { return Ok(()) };
                let path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                let tmp_dir = path.parent().unwrap_or(library_dir);
                let (remote_tmp, remote_sha, remote_size) = match prefetched_remote.remove(rel) {
                    Some(v) => v,
                    None => download_to_temp(rel, tmp_dir)?,
                };
                if let Some((disk_sha, disk_size)) = sha256_file_cancellable(&path, cancel)? {
                    if disk_sha == remote_sha {
                        let disk_mtime = crate::vfs::modified_ms(&path).unwrap_or_else(|| local.map_or(0, |l| l.mtime_ms));
                        outcome.summary.unchanged += 1;
                        save_base_from_file(state_root, rel, &remote_sha, &path, disk_size);
                        next_files.insert(rel.clone(), SyncedFile {
                            local_sha256: remote_sha,
                            remote_etag: r.etag.clone(),
                            local_size: disk_size,
                            local_mtime_ms: disk_mtime,
                            remote_mtime_ms: r.mtime_ms,
                        });
                        offloaded_history.remove(rel);
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                        return Ok(());
                    }
                    let edited_mid_sync = local.is_none_or(|l| disk_sha != l.sha256);
                    if edited_mid_sync {
                        if !allow_remote_writes {
                            resolve_pull_only_mid_sync_conflict(
                                rel,
                                remote_tmp,
                                &remote_sha,
                                remote_size,
                                outcome,
                                next_files,
                                state_dirty,
                            )?;
                        } else {
                            let disk_mtime = crate::vfs::modified_ms(&path).unwrap_or_else(crate::time::now_ms);
                            resolve_conflict_files(
                                rel,
                                &path,
                                &disk_sha,
                                disk_size,
                                disk_mtime,
                                r,
                                remote_tmp,
                                &remote_sha,
                                remote_size,
                                prev,
                                outcome,
                                next_files,
                                missing_etag_uploads,
                                state_dirty,
                            )?;
                        }
                        offloaded_history.remove(rel);
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                        return Ok(());
                    }
                    if overwrite {
                        snapshot_before_overwrite_file(library_dir, rel, &path);
                    }
                }
                let lmtime = commit_temp_file_timed(library_dir, rel, remote_tmp, r.mtime_ms, settings.accurate_mtime)
                    .map_err(SyncError::Local)?;
                save_base_from_file(state_root, rel, &remote_sha, &path, remote_size);
                outcome.summary.downloaded += 1;
                outcome.local_mutated = true;
                next_files.insert(rel.clone(), SyncedFile {
                    local_sha256: remote_sha,
                    remote_etag: r.etag.clone(),
                    local_size: remote_size,
                    local_mtime_ms: lmtime,
                    remote_mtime_ms: r.mtime_ms,
                });
                offloaded_history.remove(rel);
                *state_dirty = true;
                *mutated_since_ckpt += 1;
            }
            SyncOpKind::DeleteLocal => {
                if let Ok(path) = rel_to_path(library_dir, rel)
                    && let Some((old_sha, _)) = sha256_file_cancellable(&path, cancel)?
                {
                    let modified_locally = prev.is_some_and(|p| old_sha != p.local_sha256)
                        || local.is_some_and(|l| old_sha != l.sha256);
                    if modified_locally {
                        outcome.skipped += 1;
                        return Ok(());
                    }
                    snapshot_before_overwrite_file(library_dir, rel, &path);
                }
                delete_local_file(library_dir, rel).map_err(SyncError::Local)?;
                outcome.summary.deleted_local += 1;
                outcome.local_mutated = true;
                next_files.remove(rel);
                *state_dirty = true;
                *mutated_since_ckpt += 1;
            }
            SyncOpKind::DeleteRemote => {
                let expected_etag = if settings.direction == SyncDirection::Bidirectional {
                    remote.map(|r| r.etag.as_str()).filter(|e| !e.is_empty() && !is_weak_size_only_etag(e))
                } else {
                    None
                };
                match backend.delete_object_if_match(rel, expected_etag) {
                    Ok(()) => {
                        outcome.summary.deleted_remote += 1;
                        outcome.remote_mutated = true;
                        next_files.remove(rel);
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                    }
                    Err(e) if expected_etag.is_some() && is_precondition_failed_error(&e) => {
                        let path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                        let tmp_dir = path.parent().unwrap_or(library_dir);
                        let (remote_tmp, remote_sha, remote_size) = download_to_temp(rel, tmp_dir)?;
                        let rmtime = backend.head_mtime(rel).ok().flatten();
                        let lmtime = commit_temp_file_timed(library_dir, rel, remote_tmp, rmtime, settings.accurate_mtime)
                            .map_err(SyncError::Local)?;
                        save_base_from_file(state_root, rel, &remote_sha, &path, remote_size);
                        outcome.summary.downloaded += 1;
                        outcome.local_mutated = true;
                        record_upload(
                            rel.clone(),
                            remote_sha,
                            remote_size,
                            lmtime,
                            rmtime,
                            None,
                            next_files,
                            missing_etag_uploads,
                        );
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                    }
                    Err(e) => return Err(classify_backend_error(e)),
                }
            }
            SyncOpKind::Conflict => {
                let (Some(l), Some(r)) = (local, remote) else { return Ok(()) };
                let live_path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                let read_path = sqlite_snapshots.get(rel).map(|g| g.path()).unwrap_or(live_path.as_path());
                let Some((actual_local_sha, actual_local_size)) = sha256_file_cancellable(read_path, cancel)? else {
                    outcome.skipped += 1;
                    return Ok(());
                };
                let actual_local_mtime = crate::vfs::modified_ms(&live_path).unwrap_or(l.mtime_ms);
                let is_vault_manifest = rel == crate::doc_crypto::FOLDER_MANIFEST_FILE
                    || rel.ends_with(&format!("/{}", crate::doc_crypto::FOLDER_MANIFEST_FILE));
                if !prefetched_remote.contains_key(rel)
                    && !is_vault_manifest
                    && settings.conflict == ConflictStrategy::KeepLocal
                {
                    if backend.remote_content_matches_file(r, read_path, actual_local_size, &actual_local_sha) == Some(true) {
                        outcome.summary.unchanged += 1;
                        save_base_from_file(state_root, rel, &actual_local_sha, read_path, actual_local_size);
                        next_files.insert(rel.clone(), SyncedFile {
                            local_sha256: actual_local_sha,
                            remote_etag: r.etag.clone(),
                            local_size: actual_local_size,
                            local_mtime_ms: actual_local_mtime,
                            remote_mtime_ms: r.mtime_ms,
                        });
                        offloaded_history.remove(rel);
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                        return Ok(());
                    }
                    let etag = upload_file_timed(backend, rel, read_path, actual_local_mtime, settings.accurate_mtime)
                        .map_err(classify_backend_error)?;
                    save_base_from_file(state_root, rel, &actual_local_sha, read_path, actual_local_size);
                    outcome.summary.uploaded += 1;
                    outcome.remote_mutated = true;
                    record_upload(
                        rel.clone(),
                        actual_local_sha,
                        actual_local_size,
                        actual_local_mtime,
                        Some(actual_local_mtime),
                        etag,
                        next_files,
                        missing_etag_uploads,
                    );
                    offloaded_history.remove(rel);
                    *state_dirty = true;
                    *mutated_since_ckpt += 1;
                    return Ok(());
                }
                let tmp_dir = live_path.parent().unwrap_or(library_dir);
                let (remote_tmp, remote_sha, remote_size) = match prefetched_remote.remove(rel) {
                    Some(v) => v,
                    None => download_to_temp(rel, tmp_dir)?,
                };
                resolve_conflict_files(
                    rel,
                    read_path,
                    &actual_local_sha,
                    actual_local_size,
                    actual_local_mtime,
                    r,
                    remote_tmp,
                    &remote_sha,
                    remote_size,
                    prev,
                    outcome,
                    next_files,
                    missing_etag_uploads,
                    state_dirty,
                )?;
                offloaded_history.remove(rel);
                *state_dirty = true;
                *mutated_since_ckpt += 1;
            }
        }
        Ok(())
    };

    struct WorkItem {
        op: PlannedOp,
        local: Option<LocalEntry>,
        remote: Option<RemoteObject>,
        prefetched: Option<(TempFileGuard, String, u64)>,
    }

    enum FollowUpKind {
        Conflict,
        MidSyncDownload,
        Redownload,
    }

    enum WorkerDone {
        Uploaded { rel: String, sha: String, size: u64, mtime_ms: u64, etag: Option<String> },
        Downloaded { rel: String, sha: String, size: u64, lmtime: u64, remote_etag: String, remote_mtime: Option<u64> },
        UnchangedAfterDownload { rel: String, sha: String, size: u64, lmtime: u64, remote_etag: String, remote_mtime: Option<u64> },
        DeletedRemote { rel: String },
        Skipped,
        FollowUp {
            kind: FollowUpKind,
            op: PlannedOp,
            local: Option<LocalEntry>,
            remote: Option<RemoteObject>,
            prefetched: Option<(TempFileGuard, String, u64)>,
        },
    }

    #[allow(clippy::too_many_arguments)]
    let execute_batch = |items: Vec<(PlannedOp, Option<LocalEntry>, Option<RemoteObject>)>,
                         placeholders: &BTreeSet<String>,
                         total_for_progress: usize,
                         done_work: &mut usize,
                         outcome: &mut SyncOutcome,
                         next_files: &mut BTreeMap<String, SyncedFile>,
                         offloaded_history: &mut BTreeSet<String>,
                         missing_etag_uploads: &mut Vec<(String, String, u64, u64, Option<u64>)>,
                         prefetched_remote: &mut HashMap<String, (TempFileGuard, String, u64)>,
                         state_dirty: &mut bool,
                         mutated_since_ckpt: &mut usize,
                         last_ckpt: &mut Instant|
     -> Result<(), SyncError> {
        let mut parallel_items: Vec<WorkItem> = Vec::new();
        let mut serial_items: Vec<(PlannedOp, Option<LocalEntry>, Option<RemoteObject>)> = Vec::new();

        for (op, local, remote) in items {
            check_cancelled(cancel)?;
            match op.kind {
                SyncOpKind::Unchanged | SyncOpKind::Skip => {
                    execute_single_op(
                        &op,
                        local.as_ref(),
                        remote.as_ref(),
                        prev_state.get(&op.rel),
                        placeholders,
                        outcome,
                        next_files,
                        offloaded_history,
                        missing_etag_uploads,
                        prefetched_remote,
                        state_dirty,
                        mutated_since_ckpt,
                    )?;
                }
                SyncOpKind::Upload { .. } | SyncOpKind::Download { .. } | SyncOpKind::DeleteRemote => {
                    let pref = prefetched_remote.remove(&op.rel);
                    parallel_items.push(WorkItem { op, local, remote, prefetched: pref });
                }
                SyncOpKind::Conflict | SyncOpKind::DeleteLocal => {
                    serial_items.push((op, local, remote));
                }
            }
        }

        if parallel_items.len() <= 1 {
            for item in parallel_items {
                check_cancelled(cancel)?;
                if let Some(p) = item.prefetched {
                    prefetched_remote.insert(item.op.rel.clone(), p);
                }
                execute_single_op(
                    &item.op,
                    item.local.as_ref(),
                    item.remote.as_ref(),
                    prev_state.get(&item.op.rel),
                    placeholders,
                    outcome,
                    next_files,
                    offloaded_history,
                    missing_etag_uploads,
                    prefetched_remote,
                    state_dirty,
                    mutated_since_ckpt,
                )?;
                *done_work += 1;
                emit_progress(*done_work, total_for_progress.max(*done_work));
                if *state_dirty && (*mutated_since_ckpt >= 5 || last_ckpt.elapsed() >= Duration::from_secs(2)) {
                    checkpoint_state(next_files, offloaded_history);
                    *mutated_since_ckpt = 0;
                    *last_ckpt = Instant::now();
                }
            }
        } else {
            let workers = parallel_items.len().min(SYNC_CONCURRENCY);
            let queue_items: Mutex<Vec<Option<WorkItem>>> = Mutex::new(parallel_items.into_iter().map(Some).collect());
            let next_idx = AtomicUsize::new(0);
            let total_parallel = queue_items.lock().unwrap_or_else(|e| e.into_inner()).len();
            let stop_workers = AtomicBool::new(false);
            let cancel_arc = current_http_cancel();
            struct SharedExec<'a> {
                outcome: &'a mut SyncOutcome,
                next_files: &'a mut BTreeMap<String, SyncedFile>,
                offloaded_history: &'a mut BTreeSet<String>,
                missing_etag_uploads: &'a mut Vec<(String, String, u64, u64, Option<u64>)>,
                state_dirty: &'a mut bool,
                mutated_since_ckpt: &'a mut usize,
                last_ckpt: &'a mut Instant,
                done_work: &'a mut usize,
                follow_up: Vec<(FollowUpKind, PlannedOp, Option<LocalEntry>, Option<RemoteObject>, Option<(TempFileGuard, String, u64)>)>,
                first_err: Option<SyncError>,
            }
            let shared = Mutex::new(SharedExec {
                outcome,
                next_files,
                offloaded_history,
                missing_etag_uploads,
                state_dirty,
                mutated_since_ckpt,
                last_ckpt,
                done_work,
                follow_up: Vec::new(),
                first_err: None,
            });
            std::thread::scope(|s| {
                for _ in 0..workers {
                    let cancel_clone = cancel_arc.clone();
                    let queue_items = &queue_items;
                    let next_idx = &next_idx;
                    let stop_workers = &stop_workers;
                    let shared = &shared;
                    let sqlite_snapshots = &sqlite_snapshots;
                    s.spawn(move || {
                        with_http_cancel(cancel_clone, || {
                            loop {
                                if stop_workers.load(Ordering::Relaxed) || check_cancelled(cancel).is_err() {
                                    break;
                                }
                                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                                if idx >= total_parallel {
                                    break;
                                }
                                let Some(item) = queue_items.lock().unwrap_or_else(|e| e.into_inner())[idx].take() else {
                                    continue;
                                };
                                let rel = item.op.rel.clone();
                                let res: Result<WorkerDone, SyncError> = match item.op.kind {
                                    SyncOpKind::Upload { overwrite } => {
                                        (|| -> Result<WorkerDone, SyncError> {
                                            let Some(ref l) = item.local else { return Ok(WorkerDone::Skipped) };
                                            let live_path = rel_to_path(library_dir, &rel).map_err(SyncError::Local)?;
                                            let read_path = sqlite_snapshots.get(&rel).map(|g| g.path()).unwrap_or(live_path.as_path());
                                            let Some((actual_sha, actual_size)) = sha256_file_cancellable(read_path, cancel)? else {
                                                return Ok(WorkerDone::Skipped);
                                            };
                                            let actual_mtime = crate::vfs::modified_ms(&live_path).unwrap_or(l.mtime_ms);
                                            let expected_etag = if overwrite && settings.direction == SyncDirection::Bidirectional {
                                                item.remote.as_ref().map(|r| r.etag.as_str()).filter(|e| !e.is_empty() && !is_weak_size_only_etag(e))
                                            } else {
                                                None
                                            };
                                            check_cancelled(cancel)?;
                                            match upload_file_timed_if_match(backend, &rel, read_path, actual_mtime, settings.accurate_mtime, expected_etag) {
                                                Ok(etag) => {
                                                    save_base_from_file(state_root, &rel, &actual_sha, read_path, actual_size);
                                                    Ok(WorkerDone::Uploaded { rel, sha: actual_sha, size: actual_size, mtime_ms: actual_mtime, etag })
                                                }
                                                Err(e) if expected_etag.is_some() && is_precondition_failed_error(&e) => {
                                                    Ok(WorkerDone::FollowUp {
                                                        kind: FollowUpKind::Conflict,
                                                        op: item.op,
                                                        local: item.local,
                                                        remote: item.remote,
                                                        prefetched: None,
                                                    })
                                                }
                                                Err(e) => Err(classify_backend_error(e)),
                                            }
                                        })()
                                    }
                                    SyncOpKind::Download { overwrite } => {
                                        (|| -> Result<WorkerDone, SyncError> {
                                            let Some(ref r) = item.remote else { return Ok(WorkerDone::Skipped) };
                                            let path = rel_to_path(library_dir, &rel).map_err(SyncError::Local)?;
                                            let tmp_dir = path.parent().unwrap_or(library_dir);
                                            check_cancelled(cancel)?;
                                            let (remote_tmp, remote_sha, remote_size) = match item.prefetched {
                                                Some(v) => v,
                                                None => download_to_temp(&rel, tmp_dir)?,
                                            };
                                            if let Some((disk_sha, disk_size)) = sha256_file_cancellable(&path, cancel)? {
                                                if disk_sha == remote_sha {
                                                    let disk_mtime = crate::vfs::modified_ms(&path).unwrap_or_else(|| item.local.as_ref().map_or(0, |l| l.mtime_ms));
                                                    save_base_from_file(state_root, &rel, &remote_sha, &path, disk_size);
                                                    return Ok(WorkerDone::UnchangedAfterDownload {
                                                        rel,
                                                        sha: remote_sha,
                                                        size: disk_size,
                                                        lmtime: disk_mtime,
                                                        remote_etag: r.etag.clone(),
                                                        remote_mtime: r.mtime_ms,
                                                    });
                                                }
                                                let edited_mid_sync = item.local.as_ref().is_none_or(|l| disk_sha != l.sha256);
                                                if edited_mid_sync {
                                                    return Ok(WorkerDone::FollowUp {
                                                        kind: FollowUpKind::MidSyncDownload,
                                                        op: item.op,
                                                        local: item.local,
                                                        remote: item.remote,
                                                        prefetched: Some((remote_tmp, remote_sha, remote_size)),
                                                    });
                                                }
                                                if overwrite {
                                                    snapshot_before_overwrite_file(library_dir, &rel, &path);
                                                }
                                            }
                                            check_cancelled(cancel)?;
                                            let lmtime = commit_temp_file_timed(library_dir, &rel, remote_tmp, r.mtime_ms, settings.accurate_mtime)
                                                .map_err(SyncError::Local)?;
                                            save_base_from_file(state_root, &rel, &remote_sha, &path, remote_size);
                                            Ok(WorkerDone::Downloaded {
                                                rel,
                                                sha: remote_sha,
                                                size: remote_size,
                                                lmtime,
                                                remote_etag: r.etag.clone(),
                                                remote_mtime: r.mtime_ms,
                                            })
                                        })()
                                    }
                                    SyncOpKind::DeleteRemote => {
                                        (|| -> Result<WorkerDone, SyncError> {
                                            let expected_etag = if settings.direction == SyncDirection::Bidirectional {
                                                item.remote.as_ref().map(|r| r.etag.as_str()).filter(|e| !e.is_empty() && !is_weak_size_only_etag(e))
                                            } else {
                                                None
                                            };
                                            check_cancelled(cancel)?;
                                            match backend.delete_object_if_match(&rel, expected_etag) {
                                                Ok(()) => Ok(WorkerDone::DeletedRemote { rel }),
                                                Err(e) if expected_etag.is_some() && is_precondition_failed_error(&e) => {
                                                    Ok(WorkerDone::FollowUp {
                                                        kind: FollowUpKind::Redownload,
                                                        op: item.op,
                                                        local: item.local,
                                                        remote: item.remote,
                                                        prefetched: None,
                                                    })
                                                }
                                                Err(e) => Err(classify_backend_error(e)),
                                            }
                                        })()
                                    }
                                    _ => Ok(WorkerDone::Skipped),
                                };
                                let mut sh = shared.lock().unwrap_or_else(|e| e.into_inner());
                                let sh = &mut *sh;
                                match res {
                                    Ok(WorkerDone::Uploaded { rel, sha, size, mtime_ms, etag }) => {
                                        sh.outcome.summary.uploaded += 1;
                                        sh.outcome.remote_mutated = true;
                                        record_upload(
                                            rel.clone(),
                                            sha,
                                            size,
                                            mtime_ms,
                                            settings.accurate_mtime.then_some(mtime_ms),
                                            etag,
                                            sh.next_files,
                                            sh.missing_etag_uploads,
                                        );
                                        sh.offloaded_history.remove(&rel);
                                        *sh.state_dirty = true;
                                        *sh.mutated_since_ckpt += 1;
                                        *sh.done_work += 1;
                                        emit_progress(*sh.done_work, total_for_progress.max(*sh.done_work));
                                    }
                                    Ok(WorkerDone::Downloaded { rel, sha, size, lmtime, remote_etag, remote_mtime }) => {
                                        sh.outcome.summary.downloaded += 1;
                                        sh.outcome.local_mutated = true;
                                        sh.next_files.insert(rel.clone(), SyncedFile {
                                            local_sha256: sha,
                                            remote_etag,
                                            local_size: size,
                                            local_mtime_ms: lmtime,
                                            remote_mtime_ms: remote_mtime,
                                        });
                                        sh.offloaded_history.remove(&rel);
                                        *sh.state_dirty = true;
                                        *sh.mutated_since_ckpt += 1;
                                        *sh.done_work += 1;
                                        emit_progress(*sh.done_work, total_for_progress.max(*sh.done_work));
                                    }
                                    Ok(WorkerDone::UnchangedAfterDownload { rel, sha, size, lmtime, remote_etag, remote_mtime }) => {
                                        sh.outcome.summary.unchanged += 1;
                                        sh.next_files.insert(rel.clone(), SyncedFile {
                                            local_sha256: sha,
                                            remote_etag,
                                            local_size: size,
                                            local_mtime_ms: lmtime,
                                            remote_mtime_ms: remote_mtime,
                                        });
                                        sh.offloaded_history.remove(&rel);
                                        *sh.state_dirty = true;
                                        *sh.mutated_since_ckpt += 1;
                                        *sh.done_work += 1;
                                        emit_progress(*sh.done_work, total_for_progress.max(*sh.done_work));
                                    }
                                    Ok(WorkerDone::DeletedRemote { rel }) => {
                                        sh.outcome.summary.deleted_remote += 1;
                                        sh.outcome.remote_mutated = true;
                                        sh.next_files.remove(&rel);
                                        *sh.state_dirty = true;
                                        *sh.mutated_since_ckpt += 1;
                                        *sh.done_work += 1;
                                        emit_progress(*sh.done_work, total_for_progress.max(*sh.done_work));
                                    }
                                    Ok(WorkerDone::Skipped) => {
                                        sh.outcome.skipped += 1;
                                        *sh.done_work += 1;
                                        emit_progress(*sh.done_work, total_for_progress.max(*sh.done_work));
                                    }
                                    Ok(WorkerDone::FollowUp { kind, op, local, remote, prefetched }) => {
                                        sh.follow_up.push((kind, op, local, remote, prefetched));
                                    }
                                    Err(e) => {
                                        stop_workers.store(true, Ordering::Relaxed);
                                        if sh.first_err.is_none() {
                                            sh.first_err = Some(e);
                                        }
                                    }
                                }
                                if *sh.state_dirty && (*sh.mutated_since_ckpt >= 5 || sh.last_ckpt.elapsed() >= Duration::from_secs(2)) {
                                    checkpoint_state(sh.next_files, sh.offloaded_history);
                                    *sh.mutated_since_ckpt = 0;
                                    *sh.last_ckpt = Instant::now();
                                }
                            }
                        });
                    });
                }
            });
            let sh = shared.into_inner().unwrap_or_else(|e| e.into_inner());
            if let Some(e) = sh.first_err {
                return Err(e);
            }
            check_cancelled(cancel)?;
            for (kind, op, local, remote, pref) in sh.follow_up {
                match kind {
                    FollowUpKind::Conflict => {
                        let rel = &op.rel;
                        let live_path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                        let read_path = sqlite_snapshots.get(rel).map(|g| g.path()).unwrap_or(live_path.as_path());
                        if let Some((actual_sha, actual_size)) = sha256_file_cancellable(read_path, cancel)? {
                            let actual_mtime = crate::vfs::modified_ms(&live_path)
                                .unwrap_or_else(|| local.as_ref().map_or(0, |l| l.mtime_ms));
                            let tmp_dir = live_path.parent().unwrap_or(library_dir);
                            let (remote_tmp, remote_sha, remote_size) = download_to_temp(rel, tmp_dir)?;
                            let fresh_rmtime = backend.head_mtime(rel).ok().flatten();
                            let fresh_r = RemoteObject {
                                key: rel.clone(),
                                etag: String::new(),
                                size: remote_size,
                                mtime_ms: fresh_rmtime,
                            };
                            resolve_conflict_files(
                                rel,
                                read_path,
                                &actual_sha,
                                actual_size,
                                actual_mtime,
                                &fresh_r,
                                remote_tmp,
                                &remote_sha,
                                remote_size,
                                prev_state.get(rel),
                                outcome,
                                next_files,
                                missing_etag_uploads,
                                state_dirty,
                            )?;
                            if let Some(entry) = next_files.get(rel).cloned()
                                && (entry.remote_etag.is_empty() || is_weak_size_only_etag(&entry.remote_etag))
                                && !missing_etag_uploads.iter().any(|(k, ..)| k == rel)
                            {
                                missing_etag_uploads.push((
                                    rel.clone(),
                                    entry.local_sha256,
                                    entry.local_size,
                                    entry.local_mtime_ms,
                                    entry.remote_mtime_ms,
                                ));
                            }
                            offloaded_history.remove(rel);
                            *state_dirty = true;
                            *mutated_since_ckpt += 1;
                        } else {
                            outcome.skipped += 1;
                        }
                        *done_work += 1;
                        emit_progress(*done_work, total_for_progress.max(*done_work));
                        if *state_dirty && (*mutated_since_ckpt >= 5 || last_ckpt.elapsed() >= Duration::from_secs(2)) {
                            checkpoint_state(next_files, offloaded_history);
                            *mutated_since_ckpt = 0;
                            *last_ckpt = Instant::now();
                        }
                    }
                    FollowUpKind::MidSyncDownload => {
                        if let Some(p) = pref {
                            prefetched_remote.insert(op.rel.clone(), p);
                        }
                        serial_items.push((op, local, remote));
                    }
                    FollowUpKind::Redownload => {
                        let rel = &op.rel;
                        let path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                        let tmp_dir = path.parent().unwrap_or(library_dir);
                        let (remote_tmp, remote_sha, remote_size) = download_to_temp(rel, tmp_dir)?;
                        let rmtime = backend.head_mtime(rel).ok().flatten();
                        let lmtime = commit_temp_file_timed(library_dir, rel, remote_tmp, rmtime, settings.accurate_mtime)
                            .map_err(SyncError::Local)?;
                        save_base_from_file(state_root, rel, &remote_sha, &path, remote_size);
                        outcome.summary.downloaded += 1;
                        outcome.local_mutated = true;
                        record_upload(
                            rel.clone(),
                            remote_sha,
                            remote_size,
                            lmtime,
                            rmtime,
                            None,
                            next_files,
                            missing_etag_uploads,
                        );
                        *state_dirty = true;
                        *mutated_since_ckpt += 1;
                        *done_work += 1;
                        emit_progress(*done_work, total_for_progress.max(*done_work));
                    }
                }
            }
        }

        for (op, local, remote) in serial_items {
            check_cancelled(cancel)?;
            let is_work = !matches!(op.kind, SyncOpKind::Unchanged | SyncOpKind::Skip);
            execute_single_op(
                &op,
                local.as_ref(),
                remote.as_ref(),
                prev_state.get(&op.rel),
                placeholders,
                outcome,
                next_files,
                offloaded_history,
                missing_etag_uploads,
                prefetched_remote,
                state_dirty,
                mutated_since_ckpt,
            )?;
            if is_work {
                *done_work += 1;
                emit_progress(*done_work, total_for_progress.max(*done_work));
            }
            if *state_dirty && (*mutated_since_ckpt >= 5 || last_ckpt.elapsed() >= Duration::from_secs(2)) {
                checkpoint_state(next_files, offloaded_history);
                *mutated_since_ckpt = 0;
                *last_ckpt = Instant::now();
            }
        }
        Ok(())
    };

    let reconcile_weak_size_etags = |ops: &mut [PlannedOp],
                                     local_map: &BTreeMap<String, LocalEntry>,
                                     remote_map: &BTreeMap<String, RemoteObject>,
                                     prefetched_remote: &mut HashMap<String, (TempFileGuard, String, u64)>|
     -> Result<(), SyncError> {
        let mut prefetch_budget_used: u64 = prefetched_remote.values().map(|(_, _, sz)| *sz).sum();
        for op in ops.iter_mut() {
            check_cancelled(cancel)?;
            if matches!(op.kind, SyncOpKind::Skip) || is_immutable_object_rel(&op.rel) {
                continue;
            }
            let (Some(r), Some(p)) = (remote_map.get(&op.rel), prev_state.get(&op.rel)) else {
                continue;
            };
            if !is_weak_size_only_etag(&r.etag) && !is_weak_size_only_etag(&p.remote_etag) {
                continue;
            }
            let (tmp, remote_sha, remote_size) = download_to_temp(&op.rel, &p2_tmp_dir)?;
            let remote_unchanged = remote_sha == p.local_sha256;
            let local = local_map.get(&op.rel);
            if remote_unchanged {
                let lc = local.is_some_and(|l| l.sha256 != p.local_sha256);
                match settings.direction {
                    SyncDirection::Bidirectional => {
                        op.kind = match local {
                            Some(_) if !lc => SyncOpKind::Unchanged,
                            Some(_) => SyncOpKind::Upload { overwrite: true },
                            None => SyncOpKind::DeleteRemote,
                        };
                    }
                    SyncDirection::IncrementalPushOnly => {
                        op.kind = match local {
                            Some(_) if !lc => SyncOpKind::Unchanged,
                            Some(_) => SyncOpKind::Upload { overwrite: true },
                            None => SyncOpKind::Skip,
                        };
                    }
                    SyncDirection::IncrementalPushAndDelete => {
                        op.kind = match local {
                            Some(_) if !lc => SyncOpKind::Unchanged,
                            Some(_) => SyncOpKind::Upload { overwrite: true },
                            None => SyncOpKind::DeleteRemote,
                        };
                    }
                    SyncDirection::IncrementalPullOnly | SyncDirection::IncrementalPullAndDelete => {
                        if local.is_some() && !lc {
                            op.kind = SyncOpKind::Unchanged;
                        } else if local.is_some()
                            && prefetch_budget_used.saturating_add(remote_size) <= MAX_PHASE2_PREFETCH_BUDGET_BYTES
                        {
                            prefetch_budget_used = prefetch_budget_used.saturating_add(remote_size);
                            prefetched_remote.insert(op.rel.clone(), (tmp, remote_sha, remote_size));
                        }
                    }
                }
            } else if let Some(l) = local && l.sha256 == remote_sha {
                op.kind = SyncOpKind::Unchanged;
            } else if matches!(op.kind, SyncOpKind::Download { .. } | SyncOpKind::Conflict)
                && prefetch_budget_used.saturating_add(remote_size) <= MAX_PHASE2_PREFETCH_BUDGET_BYTES
            {
                prefetch_budget_used = prefetch_budget_used.saturating_add(remote_size);
                prefetched_remote.insert(op.rel.clone(), (tmp, remote_sha, remote_size));
            }
        }
        Ok(())
    };

    let existing_delta_cache = load_remote_delta_cache(state_root, &profile.id)
        .filter(|c| c.target_fingerprint == cur_fp && c.encryption_sig == enc_sig);
    let mut preloaded_remote: Option<BTreeMap<String, RemoteObject>> = None;
    let mut delta_unsupported_flag = existing_delta_cache.as_ref().is_some_and(|c| c.delta_unsupported);

    let delta_attempt: Result<(), SyncError> = (|| {
        if !backend.supports_delta_sync() || delta_unsupported_flag {
            return Ok(());
        }
        if let Some(mut cache) = existing_delta_cache.clone()
            && let Some(cursor) = cache.cursor.clone()
        {
            match backend.list_changes(Some(&cursor)).map_err(classify_backend_error)? {
                DeltaListing::Changes { changes, cursor: next_cursor } => {
                    let saw_crypt = apply_delta_changes(&mut cache.entries, changes, backend.case_insensitive_paths());
                    check_plaintext_vs_encrypted_remote(settings, saw_crypt)?;
                    cache.cursor = Some(next_cursor.clone());
                    save_remote_delta_cache(state_root, &profile.id, &cache);
                    updated_delta_cursor = Some(next_cursor);
                    preloaded_remote = Some(
                        cache
                            .entries
                            .into_iter()
                            .filter(|(k, _)| is_syncable_rel_with(k, sync_underscore))
                            .collect(),
                    );
                    return Ok(());
                }
                DeltaListing::Full { objects, cursor: next_cursor } => {
                    let has_crypt = objects.iter().any(|o| o.key.trim_start_matches('/') == CRYPT_HEADER_KEY);
                    check_plaintext_vs_encrypted_remote(settings, has_crypt)?;
                    let mut raw_entries = BTreeMap::new();
                    for obj in objects {
                        let key = obj.key.trim_start_matches('/').to_string();
                        if key.is_empty() || key == CRYPT_HEADER_KEY { continue; }
                        let mut etag = normalize_etag(&obj.etag);
                        if etag.is_empty() { etag = format!("sz:{}", obj.size); }
                        raw_entries.insert(key.clone(), RemoteObject { key, etag, size: obj.size, mtime_ms: obj.mtime_ms });
                    }
                    let new_cache = RemoteDeltaCache {
                        version: REMOTE_DELTA_CACHE_VERSION,
                        target_fingerprint: cur_fp.clone(),
                        encryption_sig: enc_sig.clone(),
                        cursor: Some(next_cursor.clone()),
                        delta_unsupported: false,
                        entries: raw_entries.clone(),
                    };
                    save_remote_delta_cache(state_root, &profile.id, &new_cache);
                    updated_delta_cursor = Some(next_cursor);
                    preloaded_remote = Some(
                        raw_entries
                            .into_iter()
                            .filter(|(k, _)| is_syncable_rel_with(k, sync_underscore))
                            .collect(),
                    );
                    return Ok(());
                }
                DeltaListing::Reset => {
                    clear_remote_delta_cache(state_root, &profile.id);
                }
                DeltaListing::Unsupported => {
                    clear_remote_delta_cache(state_root, &profile.id);
                    return Ok(());
                }
                DeltaListing::UnsupportedPermanent => {
                    delta_unsupported_flag = true;
                    let new_cache = RemoteDeltaCache {
                        version: REMOTE_DELTA_CACHE_VERSION,
                        target_fingerprint: cur_fp.clone(),
                        encryption_sig: enc_sig.clone(),
                        cursor: None,
                        delta_unsupported: true,
                        entries: BTreeMap::new(),
                    };
                    save_remote_delta_cache(state_root, &profile.id, &new_cache);
                    return Ok(());
                }
            }
        }
        if backend.uses_snapshot_delta_init() {
            return Ok(());
        }
        match backend.list_changes(None).map_err(classify_backend_error)? {
            DeltaListing::Full { objects, cursor: next_cursor } => {
                let has_crypt = objects.iter().any(|o| o.key.trim_start_matches('/') == CRYPT_HEADER_KEY);
                check_plaintext_vs_encrypted_remote(settings, has_crypt)?;
                let mut raw_entries = BTreeMap::new();
                for obj in objects {
                    let key = obj.key.trim_start_matches('/').to_string();
                    if key.is_empty() || key == CRYPT_HEADER_KEY { continue; }
                    let mut etag = normalize_etag(&obj.etag);
                    if etag.is_empty() { etag = format!("sz:{}", obj.size); }
                    raw_entries.insert(key.clone(), RemoteObject { key, etag, size: obj.size, mtime_ms: obj.mtime_ms });
                }
                let new_cache = RemoteDeltaCache {
                    version: REMOTE_DELTA_CACHE_VERSION,
                    target_fingerprint: cur_fp.clone(),
                    encryption_sig: enc_sig.clone(),
                    cursor: Some(next_cursor.clone()),
                    delta_unsupported: false,
                    entries: raw_entries.clone(),
                };
                save_remote_delta_cache(state_root, &profile.id, &new_cache);
                updated_delta_cursor = Some(next_cursor);
                preloaded_remote = Some(
                    raw_entries
                        .into_iter()
                        .filter(|(k, _)| is_syncable_rel_with(k, sync_underscore))
                        .collect(),
                );
            }
            DeltaListing::UnsupportedPermanent => {
                delta_unsupported_flag = true;
                let new_cache = RemoteDeltaCache {
                    version: REMOTE_DELTA_CACHE_VERSION,
                    target_fingerprint: cur_fp.clone(),
                    encryption_sig: enc_sig.clone(),
                    cursor: None,
                    delta_unsupported: true,
                    entries: BTreeMap::new(),
                };
                save_remote_delta_cache(state_root, &profile.id, &new_cache);
            }
            DeltaListing::Unsupported | DeltaListing::Changes { .. } | DeltaListing::Reset => {}
        }
        Ok(())
    })();

    let streaming_mode = preloaded_remote.is_none() && backend.supports_shallow_dir_listing();
    let loop_res: Result<(), SyncError> = if let Err(e) = delta_attempt {
        Err(e)
    } else if streaming_mode {
        (|| -> Result<(), SyncError> {
            let snapshot_token = if backend.supports_delta_sync() && !delta_unsupported_flag {
                backend.begin_delta_snapshot().ok().flatten()
            } else {
                None
            };
            let mut snapshot_entries: BTreeMap<String, RemoteObject> = BTreeMap::new();
            let now_ms = crate::time::now_ms();
            let tree_meta = scan_local_tree_meta(
                library_dir,
                &prev_state,
                &offloaded_history,
                &sqlite_snapshots,
                settings.direction,
                sync_underscore,
                cancel,
            )?;
            let mut remaining_est_work = tree_meta.total_est_work;
            let mut discovered_work = 0usize;
            if remaining_est_work > 0 {
                emit_progress(0, remaining_est_work);
            }

            let mut prev_by_dir: HashMap<String, Vec<String>> = HashMap::new();
            let mut prev_child_dirs: HashMap<String, BTreeSet<String>> = HashMap::new();
            for k in prev_state.keys() {
                if !is_syncable_rel_with(k, sync_underscore) { continue; }
                prev_by_dir.entry(dir_parent(k).to_string()).or_default().push(k.clone());
                register_ancestor_dirs(k, &mut prev_child_dirs);
            }
            let mut offloaded_by_dir: HashMap<String, Vec<String>> = HashMap::new();
            for k in &offloaded_history {
                offloaded_by_dir.entry(dir_parent(k).to_string()).or_default().push(k.clone());
                register_ancestor_dirs(k, &mut prev_child_dirs);
            }

            let mut queue: BTreeSet<(u8, u8, usize, String)> = BTreeSet::new();
            let mut queued_dirs: HashSet<String> = HashSet::new();
            let mut remote_absent_dirs: HashSet<String> = HashSet::new();
            let enqueue_dir = |dir: String, queue: &mut BTreeSet<(u8, u8, usize, String)>, queued: &mut HashSet<String>| {
                if !dir.is_empty() && should_skip_dir_with(&dir, sync_underscore) {
                    return;
                }
                if queued.insert(dir.clone()) {
                    let tier = sync_path_tier(&dir);
                    let dirty_prio = if tree_meta.dirty_dirs.contains(&dir) { 0 } else { 1 };
                    let depth = dir_depth(&dir);
                    queue.insert((tier, dirty_prio, depth, dir));
                }
            };
            enqueue_dir(String::new(), &mut queue, &mut queued_dirs);

            let protect_disabled = override_protect || settings.protect_modify_percentage >= 100;
            let max_remote_affected = tree_meta.max_remote_deletes.saturating_add(tree_meta.max_remote_overwrites);
            let remote_overwrite_can_eager = |remote_seen: usize| -> bool {
                protect_disabled
                    || (settings.direction == SyncDirection::Bidirectional
                        && (max_remote_affected < PROTECT_MIN_AFFECTED
                            || (remote_seen >= PROTECT_MIN_TOTAL
                                && max_remote_affected.saturating_mul(100) / remote_seen
                                    < settings.protect_modify_percentage as usize)))
            };
            let eager_download_overwrite_safe = protect_disabled || tree_meta.total_files < PROTECT_MIN_TOTAL;

            struct DeferredOp {
                op: PlannedOp,
                local: Option<LocalEntry>,
                remote: Option<RemoteObject>,
            }
            let mut deferred_ops: Vec<DeferredOp> = Vec::new();
            let mut eager_guarded_ops: Vec<PlannedOp> = Vec::new();
            let mut total_remote_count = 0usize;
            let obj_bucket_prefix = format!("{}/{}/", crate::store::INTERNAL, crate::objects::DIR);

            while let Some(first) = queue.pop_first() {
                check_cancelled(cancel)?;
                let first_tier = first.0;
                let first_depth = first.2;
                let mut batch_dirs = vec![first.3];
                if batch_dirs[0].starts_with(&obj_bucket_prefix) {
                    while batch_dirs.len() < 20
                        && let Some(peek) = queue.first()
                        && peek.3.starts_with(&obj_bucket_prefix)
                    {
                        let next = queue.pop_first().unwrap();
                        batch_dirs.push(next.3);
                    }
                } else if !batch_dirs[0].is_empty() {
                    while batch_dirs.len() < SYNC_CONCURRENCY
                        && let Some(peek) = queue.first()
                        && peek.0 == first_tier
                        && peek.2 == first_depth
                        && !peek.3.starts_with(&obj_bucket_prefix)
                    {
                        let next = queue.pop_first().unwrap();
                        batch_dirs.push(next.3);
                    }
                }

                let mut query_remote: Vec<String> = Vec::new();
                for d in &batch_dirs {
                    let parent_absent = !d.is_empty() && remote_absent_dirs.contains(dir_parent(d));
                    if parent_absent {
                        remote_absent_dirs.insert(d.clone());
                    } else {
                        query_remote.push(d.clone());
                    }
                }

                let mut listed_map = if query_remote.is_empty() {
                    HashMap::new()
                } else {
                    match backend.list_dirs_shallow(&query_remote) {
                        Some(Ok(m)) => m,
                        Some(Err(e)) => return Err(classify_backend_error(e)),
                        None => HashMap::new(),
                    }
                };
                check_cancelled(cancel)?;

                for dir in batch_dirs {
                    check_cancelled(cancel)?;
                    let listing = listed_map.remove(&dir).unwrap_or_default();
                    if dir.is_empty() {
                        let has_crypt = listing.files.iter().any(|o| o.key.trim_start_matches('/') == CRYPT_HEADER_KEY);
                        check_plaintext_vs_encrypted_remote(settings, has_crypt)?;
                    }
                    if !listing.dir_exists {
                        remote_absent_dirs.insert(dir.clone());
                    }

                    if let Some(subs) = tree_meta.subdirs_by_dir.get(&dir) {
                        for sub in subs {
                            enqueue_dir(sub.clone(), &mut queue, &mut queued_dirs);
                        }
                    }
                    for sub in listing.subdirs {
                        enqueue_dir(sub, &mut queue, &mut queued_dirs);
                    }
                    if let Some(subs) = prev_child_dirs.get(&dir) {
                        for sub in subs {
                            enqueue_dir(sub.clone(), &mut queue, &mut queued_dirs);
                        }
                    }

                    let mut dir_remote: BTreeMap<String, RemoteObject> = BTreeMap::new();
                    for obj in listing.files {
                        let key = obj.key.trim_start_matches('/').to_string();
                        if key == CRYPT_HEADER_KEY || key.is_empty() { continue; }
                        let mut etag = normalize_etag(&obj.etag);
                        if etag.is_empty() {
                            etag = format!("sz:{}", obj.size);
                        }
                        let norm = RemoteObject { key: key.clone(), etag, size: obj.size, mtime_ms: obj.mtime_ms };
                        if snapshot_token.is_some() {
                            snapshot_entries.insert(key.clone(), norm.clone());
                        }
                        if !is_syncable_rel_with(&key, sync_underscore) { continue; }
                        dir_remote.insert(key, norm);
                    }
                    total_remote_count += dir_remote.len();

                    let mut dir_local = materialize_local_dir_entries(
                        library_dir,
                        tree_meta.files_by_dir.get(&dir),
                        &prev_state,
                        &sqlite_snapshots,
                        now_ms,
                        cancel,
                    )?;

                    if let Some(off_keys) = offloaded_by_dir.get(&dir) {
                        for k in off_keys {
                            if (!dir_remote.contains_key(k) || dir_local.contains_key(k)) && offloaded_history.remove(k) {
                                state_dirty = true;
                            }
                        }
                    }

                    let mut dir_prev: BTreeMap<String, SyncedFile> = BTreeMap::new();
                    if let Some(pkeys) = prev_by_dir.get(&dir) {
                        for k in pkeys {
                            if let Some(v) = prev_state.get(k) {
                                dir_prev.insert(k.clone(), v.clone());
                            }
                        }
                    }

                    let mut dir_plan = plan_sync_full(
                        &dir_local,
                        &dir_remote,
                        &dir_prev,
                        settings.direction,
                        settings.prefer_remote_history,
                        &offloaded_history,
                        &tree_meta.placeholders,
                    );

                    reconcile_weak_size_etags(&mut dir_plan.ops, &dir_local, &dir_remote, &mut prefetched_remote)?;

                    for op in &mut dir_plan.ops {
                        check_cancelled(cancel)?;
                        let candidate = matches!(op.kind, SyncOpKind::Conflict)
                            || (matches!(op.kind, SyncOpKind::Download { overwrite: true })
                                && prev_state.get(&op.rel).is_some_and(|p| is_weak_size_only_etag(&p.remote_etag)));
                        if !candidate { continue; }
                        let (Some(_), Some(r)) = (dir_local.get(&op.rel), dir_remote.get(&op.rel)) else { continue };
                        if let Ok(live_path) = rel_to_path(library_dir, &op.rel) {
                            let read_path = sqlite_snapshots.get(&op.rel).map(|g| g.path()).unwrap_or(live_path.as_path());
                            if let Some((actual_sha, actual_size)) = sha256_file_cancellable(read_path, cancel)?
                                && backend.remote_content_matches_file(r, read_path, actual_size, &actual_sha) == Some(true)
                            {
                                op.kind = SyncOpKind::Unchanged;
                                let actual_mtime = crate::vfs::modified_ms(&live_path)
                                    .unwrap_or_else(|| dir_local[&op.rel].mtime_ms);
                                dir_local.insert(op.rel.clone(), LocalEntry {
                                    sha256: actual_sha.clone(),
                                    size: actual_size,
                                    mtime_ms: actual_mtime,
                                });
                                next_files.insert(op.rel.clone(), SyncedFile {
                                    local_sha256: actual_sha.clone(),
                                    remote_etag: r.etag.clone(),
                                    local_size: actual_size,
                                    local_mtime_ms: actual_mtime,
                                    remote_mtime_ms: r.mtime_ms.or_else(|| prev_state.get(&op.rel).and_then(|p| p.remote_mtime_ms)),
                                });
                                save_base_from_file(state_root, &op.rel, &actual_sha, read_path, actual_size);
                                state_dirty = true;
                            }
                        }
                    }

                    let dir_est = tree_meta.est_work_by_dir.get(&dir).copied().unwrap_or(0);
                    remaining_est_work = remaining_est_work.saturating_sub(dir_est);
                    let dir_work = dir_plan
                        .ops
                        .iter()
                        .filter(|op| !matches!(op.kind, SyncOpKind::Unchanged | SyncOpKind::Skip))
                        .count();
                    discovered_work += dir_work;
                    let reported_total = (discovered_work + remaining_est_work).max(done_work);
                    if reported_total > 0 {
                        emit_progress(done_work, reported_total);
                    }

                    let mut immediate_items = Vec::new();
                    for op in dir_plan.ops {
                        check_cancelled(cancel)?;
                        let is_immediate = match op.kind {
                            SyncOpKind::Unchanged
                            | SyncOpKind::Skip
                            | SyncOpKind::Upload { overwrite: false }
                            | SyncOpKind::Download { overwrite: false } => true,
                            SyncOpKind::Upload { overwrite: true } => remote_overwrite_can_eager(total_remote_count),
                            SyncOpKind::Download { overwrite: true } => eager_download_overwrite_safe,
                            SyncOpKind::DeleteLocal | SyncOpKind::DeleteRemote | SyncOpKind::Conflict => protect_disabled,
                        };
                        if !is_immediate {
                            deferred_ops.push(DeferredOp {
                                local: dir_local.get(&op.rel).cloned(),
                                remote: dir_remote.get(&op.rel).cloned(),
                                op,
                            });
                            continue;
                        }
                        if matches!(op.kind, SyncOpKind::Upload { overwrite: true } | SyncOpKind::Download { overwrite: true }) {
                            eager_guarded_ops.push(op.clone());
                        }
                        let loc = dir_local.get(&op.rel).cloned();
                        let rem = dir_remote.get(&op.rel).cloned();
                        immediate_items.push((op, loc, rem));
                    }
                    let cur_total = (discovered_work + remaining_est_work).max(done_work);
                    execute_batch(
                        immediate_items,
                        &tree_meta.placeholders,
                        cur_total,
                        &mut done_work,
                        &mut outcome,
                        &mut next_files,
                        &mut offloaded_history,
                        &mut missing_etag_uploads,
                        &mut prefetched_remote,
                        &mut state_dirty,
                        &mut mutated_since_ckpt,
                        &mut last_ckpt,
                    )?;
                }
            }

            if let Some(tok) = snapshot_token
                && let Ok(Some(final_cursor)) = backend.finish_delta_snapshot(&tok)
            {
                let new_cache = RemoteDeltaCache {
                    version: REMOTE_DELTA_CACHE_VERSION,
                    target_fingerprint: cur_fp.clone(),
                    encryption_sig: enc_sig.clone(),
                    cursor: Some(final_cursor.clone()),
                    delta_unsupported: false,
                    entries: snapshot_entries,
                };
                save_remote_delta_cache(state_root, &profile.id, &new_cache);
                updated_delta_cursor = Some(final_cursor);
            }

            if !deferred_ops.is_empty() {
                let build_check_plan = |deferred: &[DeferredOp]| -> SyncPlan {
                    let mut ops = Vec::with_capacity(deferred.len() + eager_guarded_ops.len());
                    ops.extend(eager_guarded_ops.iter().cloned());
                    ops.extend(deferred.iter().map(|d| d.op.clone()));
                    SyncPlan {
                        ops,
                        local_count: tree_meta.total_files,
                        remote_count: total_remote_count,
                        prev_count: prev_state.len(),
                    }
                };
                if check_protect_threshold(&build_check_plan(&deferred_ops), settings.protect_modify_percentage, override_protect).is_err() {
                    let mut prefetch_budget_used = 0u64;
                    let mut verified_indices: HashSet<usize> = HashSet::new();
                    for idx in 0..deferred_ops.len() {
                        check_cancelled(cancel)?;
                        let phase2_candidate = (deferred_ops[idx].op.kind == SyncOpKind::Conflict
                            && !prev_state.contains_key(&deferred_ops[idx].op.rel))
                            || (matches!(deferred_ops[idx].op.kind, SyncOpKind::Download { overwrite: true })
                                && prev_state.get(&deferred_ops[idx].op.rel).is_some_and(|p| is_weak_size_only_etag(&p.remote_etag)));
                        if !phase2_candidate {
                            continue;
                        }
                        let (Some(l), Some(r)) = (deferred_ops[idx].local.as_ref(), deferred_ops[idx].remote.as_ref()) else { continue };
                        if !backend.remote_size_compatible(r, l.size) {
                            continue;
                        }
                        let rel = deferred_ops[idx].op.rel.clone();
                        let r_clone = r.clone();
                        let l_clone = l.clone();
                        let (remote_tmp, remote_sha, remote_size) = match prefetched_remote.remove(&rel) {
                            Some(v) => v,
                            None => download_to_temp(&rel, &p2_tmp_dir)?,
                        };
                        let disk_info = rel_to_path(library_dir, &rel)
                            .ok()
                            .and_then(|live_p| {
                                let read_p = sqlite_snapshots.get(&rel).map(|g| g.path()).unwrap_or(live_p.as_path());
                                let (sha, sz) = sha256_file(read_p).ok()?;
                                let m = crate::vfs::modified_ms(&live_p).unwrap_or(l_clone.mtime_ms);
                                Some((sha, sz, m))
                            });
                        let (local_sha, local_size, local_mtime) = disk_info
                            .clone()
                            .unwrap_or_else(|| (l_clone.sha256.clone(), l_clone.size, l_clone.mtime_ms));
                        verified_indices.insert(idx);
                        if remote_sha == local_sha {
                            deferred_ops[idx].op.kind = SyncOpKind::Unchanged;
                            discovered_work = discovered_work.saturating_sub(1);
                            if let Some((sha, size, mtime_ms)) = disk_info {
                                deferred_ops[idx].local = Some(LocalEntry { sha256: sha, size, mtime_ms });
                            }
                            next_files.insert(rel.clone(), SyncedFile {
                                local_sha256: local_sha,
                                remote_etag: r_clone.etag.clone(),
                                local_size,
                                local_mtime_ms: local_mtime,
                                remote_mtime_ms: r_clone.mtime_ms.or_else(|| prev_state.get(&rel).and_then(|p| p.remote_mtime_ms)),
                            });
                            save_base_from_file(state_root, &rel, &remote_sha, remote_tmp.path(), remote_size);
                            state_dirty = true;
                        } else {
                            if prefetch_budget_used.saturating_add(remote_size) <= MAX_PHASE2_PREFETCH_BUDGET_BYTES {
                                prefetch_budget_used = prefetch_budget_used.saturating_add(remote_size);
                                prefetched_remote.insert(rel, (remote_tmp, remote_sha, remote_size));
                            }
                            let optimistic_ops: Vec<PlannedOp> = eager_guarded_ops
                                .iter()
                                .cloned()
                                .chain(deferred_ops.iter().enumerate().map(|(j, d)| {
                                    let is_rem_cand = j > idx
                                        && !verified_indices.contains(&j)
                                        && ((d.op.kind == SyncOpKind::Conflict && !prev_state.contains_key(&d.op.rel))
                                            || (matches!(d.op.kind, SyncOpKind::Download { overwrite: true })
                                                && prev_state.get(&d.op.rel).is_some_and(|p| is_weak_size_only_etag(&p.remote_etag))))
                                        && d.local.as_ref().zip(d.remote.as_ref()).is_some_and(|(dl, dr)| backend.remote_size_compatible(dr, dl.size));
                                    if is_rem_cand {
                                        PlannedOp { rel: d.op.rel.clone(), kind: SyncOpKind::Unchanged }
                                    } else {
                                        d.op.clone()
                                    }
                                }))
                                .collect();
                            let optimistic = SyncPlan {
                                ops: optimistic_ops,
                                local_count: tree_meta.total_files,
                                remote_count: total_remote_count,
                                prev_count: prev_state.len(),
                            };
                            if check_protect_threshold(&optimistic, settings.protect_modify_percentage, override_protect).is_err() {
                                break;
                            }
                        }
                    }
                    check_protect_threshold(&build_check_plan(&deferred_ops), settings.protect_modify_percentage, override_protect)?;
                }

                let deferred_batch: Vec<_> = deferred_ops
                    .into_iter()
                    .map(|d| (d.op, d.local, d.remote))
                    .collect();
                execute_batch(
                    deferred_batch,
                    &tree_meta.placeholders,
                    discovered_work.max(done_work),
                    &mut done_work,
                    &mut outcome,
                    &mut next_files,
                    &mut offloaded_history,
                    &mut missing_etag_uploads,
                    &mut prefetched_remote,
                    &mut state_dirty,
                    &mut mutated_since_ckpt,
                    &mut last_ckpt,
                )?;
            }

            if discovered_work > 0 && done_work < discovered_work {
                emit_progress(discovered_work, discovered_work);
            }
            Ok(())
        })()
    } else {
        (|| -> Result<(), SyncError> {
            let (mut local_files, placeholders) = scan_local_files_fast(library_dir, &prev_state, &sqlite_snapshots, sync_underscore)
                .map_err(SyncError::Local)?;
            check_cancelled(cancel)?;
            let mut snapshot_token = None;
            let remote_files: BTreeMap<String, RemoteObject> = match preloaded_remote {
                Some(m) => m,
                None => {
                    if backend.supports_delta_sync() && !delta_unsupported_flag {
                        snapshot_token = backend.begin_delta_snapshot().ok().flatten();
                    }
                    let remote_list = backend.list_objects().map_err(classify_backend_error)?;
                    check_cancelled(cancel)?;
                    let has_crypt = remote_list.iter().any(|o| o.key.trim_start_matches('/') == CRYPT_HEADER_KEY);
                    check_plaintext_vs_encrypted_remote(settings, has_crypt)?;
                    let mut all_raw = BTreeMap::new();
                    let mut map: BTreeMap<String, RemoteObject> = BTreeMap::new();
                    for obj in remote_list {
                        let key = obj.key.trim_start_matches('/').to_string();
                        if key.is_empty() || key == CRYPT_HEADER_KEY { continue; }
                        let mut etag = normalize_etag(&obj.etag);
                        if etag.is_empty() {
                            etag = format!("sz:{}", obj.size);
                        }
                        let norm = RemoteObject { key: key.clone(), etag, size: obj.size, mtime_ms: obj.mtime_ms };
                        if snapshot_token.is_some() {
                            all_raw.insert(key.clone(), norm.clone());
                        }
                        if !is_syncable_rel_with(&key, sync_underscore) { continue; }
                        map.insert(key, norm);
                    }
                    if let Some(tok) = snapshot_token.take()
                        && let Ok(Some(final_cursor)) = backend.finish_delta_snapshot(&tok)
                    {
                        let new_cache = RemoteDeltaCache {
                            version: REMOTE_DELTA_CACHE_VERSION,
                            target_fingerprint: cur_fp.clone(),
                            encryption_sig: enc_sig.clone(),
                            cursor: Some(final_cursor.clone()),
                            delta_unsupported: false,
                            entries: all_raw,
                        };
                        save_remote_delta_cache(state_root, &profile.id, &new_cache);
                        updated_delta_cursor = Some(final_cursor);
                    }
                    map
                }
            };
            let offloaded_before = offloaded_history.len();
            offloaded_history.retain(|k| remote_files.contains_key(k) && !local_files.contains_key(k));
            if offloaded_history.len() != offloaded_before {
                state_dirty = true;
            }

            let mut plan = plan_sync_full(
                &local_files,
                &remote_files,
                &prev_state,
                settings.direction,
                settings.prefer_remote_history,
                &offloaded_history,
                &placeholders,
            );
            plan.ops.sort_by(|a, b| sync_path_tier(&a.rel).cmp(&sync_path_tier(&b.rel)).then_with(|| a.rel.cmp(&b.rel)));

            reconcile_weak_size_etags(&mut plan.ops, &local_files, &remote_files, &mut prefetched_remote)?;

            for op in &mut plan.ops {
                check_cancelled(cancel)?;
                let candidate = matches!(op.kind, SyncOpKind::Conflict)
                    || (matches!(op.kind, SyncOpKind::Download { overwrite: true })
                        && prev_state.get(&op.rel).is_some_and(|p| is_weak_size_only_etag(&p.remote_etag)));
                if !candidate { continue; }
                let (Some(_), Some(r)) = (local_files.get(&op.rel), remote_files.get(&op.rel)) else { continue };
                if let Ok(live_path) = rel_to_path(library_dir, &op.rel) {
                    let read_path = sqlite_snapshots.get(&op.rel).map(|g| g.path()).unwrap_or(live_path.as_path());
                    if let Some((actual_sha, actual_size)) = sha256_file_cancellable(read_path, cancel)?
                        && backend.remote_content_matches_file(r, read_path, actual_size, &actual_sha) == Some(true)
                    {
                        op.kind = SyncOpKind::Unchanged;
                        let actual_mtime = crate::vfs::modified_ms(&live_path).unwrap_or_else(|| local_files[&op.rel].mtime_ms);
                        local_files.insert(op.rel.clone(), LocalEntry {
                            sha256: actual_sha.clone(),
                            size: actual_size,
                            mtime_ms: actual_mtime,
                        });
                        next_files.insert(op.rel.clone(), SyncedFile {
                            local_sha256: actual_sha.clone(),
                            remote_etag: r.etag.clone(),
                            local_size: actual_size,
                            local_mtime_ms: actual_mtime,
                            remote_mtime_ms: r.mtime_ms.or_else(|| prev_state.get(&op.rel).and_then(|p| p.remote_mtime_ms)),
                        });
                        save_base_from_file(state_root, &op.rel, &actual_sha, read_path, actual_size);
                        state_dirty = true;
                    }
                }
            }

            if check_protect_threshold(&plan, settings.protect_modify_percentage, override_protect).is_err() {
                let mut prefetch_budget_used = 0u64;
                let mut verified_indices: HashSet<usize> = HashSet::new();
                for idx in 0..plan.ops.len() {
                    check_cancelled(cancel)?;
                    let phase2_candidate = (plan.ops[idx].kind == SyncOpKind::Conflict
                        && !prev_state.contains_key(&plan.ops[idx].rel))
                        || (matches!(plan.ops[idx].kind, SyncOpKind::Download { overwrite: true })
                            && prev_state.get(&plan.ops[idx].rel).is_some_and(|p| is_weak_size_only_etag(&p.remote_etag)));
                    if !phase2_candidate {
                        continue;
                    }
                    let rel = plan.ops[idx].rel.clone();
                    let (Some(l), Some(r)) = (local_files.get(&rel).cloned(), remote_files.get(&rel)) else { continue };
                    if !backend.remote_size_compatible(r, l.size) {
                        continue;
                    }
                    let (remote_tmp, remote_sha, remote_size) = match prefetched_remote.remove(&rel) {
                        Some(v) => v,
                        None => download_to_temp(&rel, &p2_tmp_dir)?,
                    };
                    let disk_info = rel_to_path(library_dir, &rel)
                        .ok()
                        .and_then(|live_p| {
                            let read_p = sqlite_snapshots.get(&rel).map(|g| g.path()).unwrap_or(live_p.as_path());
                            let (sha, sz) = sha256_file(read_p).ok()?;
                            let m = crate::vfs::modified_ms(&live_p).unwrap_or(l.mtime_ms);
                            Some((sha, sz, m))
                        });
                    let (local_sha, local_size, local_mtime) = disk_info
                        .clone()
                        .unwrap_or_else(|| (l.sha256.clone(), l.size, l.mtime_ms));
                    verified_indices.insert(idx);
                    if remote_sha == local_sha {
                        plan.ops[idx].kind = SyncOpKind::Unchanged;
                        if let Some((sha, size, mtime_ms)) = disk_info {
                            local_files.insert(rel.clone(), LocalEntry { sha256: sha, size, mtime_ms });
                        }
                        next_files.insert(rel.clone(), SyncedFile {
                            local_sha256: local_sha,
                            remote_etag: r.etag.clone(),
                            local_size,
                            local_mtime_ms: local_mtime,
                            remote_mtime_ms: r.mtime_ms.or_else(|| prev_state.get(&rel).and_then(|p| p.remote_mtime_ms)),
                        });
                        save_base_from_file(state_root, &rel, &remote_sha, remote_tmp.path(), remote_size);
                        state_dirty = true;
                    } else {
                        if prefetch_budget_used.saturating_add(remote_size) <= MAX_PHASE2_PREFETCH_BUDGET_BYTES {
                            prefetch_budget_used = prefetch_budget_used.saturating_add(remote_size);
                            prefetched_remote.insert(rel, (remote_tmp, remote_sha, remote_size));
                        }
                        let optimistic_ops: Vec<PlannedOp> = plan
                            .ops
                            .iter()
                            .enumerate()
                            .map(|(j, op)| {
                                let is_rem_cand = j > idx
                                    && !verified_indices.contains(&j)
                                    && ((op.kind == SyncOpKind::Conflict && !prev_state.contains_key(&op.rel))
                                        || (matches!(op.kind, SyncOpKind::Download { overwrite: true })
                                            && prev_state.get(&op.rel).is_some_and(|p| is_weak_size_only_etag(&p.remote_etag))))
                                    && local_files.get(&op.rel).zip(remote_files.get(&op.rel)).is_some_and(|(dl, dr)| backend.remote_size_compatible(dr, dl.size));
                                if is_rem_cand {
                                    PlannedOp { rel: op.rel.clone(), kind: SyncOpKind::Unchanged }
                                } else {
                                    op.clone()
                                }
                            })
                            .collect();
                        let optimistic = SyncPlan {
                            ops: optimistic_ops,
                            local_count: plan.local_count,
                            remote_count: plan.remote_count,
                            prev_count: plan.prev_count,
                        };
                        if check_protect_threshold(&optimistic, settings.protect_modify_percentage, override_protect).is_err() {
                            break;
                        }
                    }
                }
                check_protect_threshold(&plan, settings.protect_modify_percentage, override_protect)?;
            }

            let total_work = plan
                .ops
                .iter()
                .filter(|op| !matches!(op.kind, SyncOpKind::Unchanged | SyncOpKind::Skip))
                .count();
            emit_progress(0, total_work);

            let batch_items: Vec<_> = plan
                .ops
                .into_iter()
                .map(|op| {
                    let loc = local_files.get(&op.rel).cloned();
                    let rem = remote_files.get(&op.rel).cloned();
                    (op, loc, rem)
                })
                .collect();
            execute_batch(
                batch_items,
                &placeholders,
                total_work,
                &mut done_work,
                &mut outcome,
                &mut next_files,
                &mut offloaded_history,
                &mut missing_etag_uploads,
                &mut prefetched_remote,
                &mut state_dirty,
                &mut mutated_since_ckpt,
                &mut last_ckpt,
            )?;
            Ok(())
        })()
    };

    let refresh_missing = |missing: &[(String, String, u64, u64, Option<u64>)], state: &mut BTreeMap<String, SyncedFile>| -> Result<(), String> {
        if missing.is_empty() { return Ok(()); }
        let mut refreshed: HashMap<String, (String, Option<u64>)> = if backend.supports_shallow_dir_listing() {
            let dirs: Vec<String> = missing
                .iter()
                .map(|(rel, ..)| dir_parent(rel).to_string())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let listed = match backend.list_dirs_shallow(&dirs) {
                Some(Ok(m)) => m,
                Some(Err(e)) => return Err(e),
                None => HashMap::new(),
            };
            listed
                .into_values()
                .flat_map(|l| l.files.into_iter())
                .map(|o| {
                    let k = o.key.trim_start_matches('/').to_string();
                    let mut e = normalize_etag(&o.etag);
                    if e.is_empty() { e = format!("sz:{}", o.size); }
                    (k, (e, o.mtime_ms))
                })
                .collect()
        } else {
            backend
                .list_objects()?
                .into_iter()
                .map(|o| {
                    let k = o.key.trim_start_matches('/').to_string();
                    let mut e = normalize_etag(&o.etag);
                    if e.is_empty() {
                        e = format!("sz:{}", o.size);
                    }
                    (k, (e, o.mtime_ms))
                })
                .collect()
        };
        for (rel, local_sha, size, local_mtime_ms, fallback_rmtime) in missing {
            let (remote_etag, rmtime) = refreshed
                .remove(rel)
                .map(|(e, m)| (if e.is_empty() { format!("sz:{size}") } else { e }, m.or(*fallback_rmtime)))
                .unwrap_or_else(|| (format!("sz:{size}"), *fallback_rmtime));
            state.insert(rel.clone(), SyncedFile {
                local_sha256: local_sha.clone(),
                remote_etag,
                local_size: *size,
                local_mtime_ms: *local_mtime_ms,
                remote_mtime_ms: rmtime,
            });
        }
        Ok(())
    };

    let now_secs = crate::time::now();
    let local_mutated = outcome.local_mutated;
    match loop_res {
        Ok(()) => {
            if let Err(e) = refresh_missing(&missing_etag_uploads, &mut next_files) {
                let err = classify_backend_error(e);
                if state_dirty {
                    bstate.files = next_files;
                    bstate.offloaded_history = offloaded_history;
                }
                return (Err(record_err(&mut bstate, err, state_dirty)), local_mutated);
            }
            let cursor_changed = updated_delta_cursor.is_some()
                && bstate.remote_cursor.as_deref() != updated_delta_cursor.as_deref();
            let needs_save = outcome_had_changes(&outcome)
                || state_dirty
                || cursor_changed
                || bstate.files != next_files
                || bstate.target_fingerprint.as_deref() != Some(cur_fp.as_str())
                || bstate.offloaded_history != offloaded_history
                || bstate.last_error.is_some()
                || bstate.last_success_at.is_none();
            if needs_save {
                bstate.files = next_files;
                bstate.target_fingerprint = Some(cur_fp);
                bstate.offloaded_history = offloaded_history;
                if let Some(cur) = updated_delta_cursor {
                    bstate.remote_cursor = Some(cur);
                }
                bstate.last_success_at = Some(now_secs);
                bstate.last_error = None;
                bstate.last_error_at = None;
                bstate.last_summary = Some(outcome.summary.clone());
                if let Err(e) = save_backend_state(state_root, &profile.id, &bstate) {
                    return (Err(SyncError::Local(e)), local_mutated);
                }
            }
            (Ok(outcome), local_mutated)
        }
        Err(e) => {
            if !missing_etag_uploads.is_empty() && !matches!(e, SyncError::Cancelled | SyncError::EncryptionMismatch(_)) {
                let _ = refresh_missing(&missing_etag_uploads, &mut next_files);
            }
            if state_dirty && !matches!(e, SyncError::EncryptionMismatch(_)) {
                bstate.files = next_files;
                bstate.offloaded_history = offloaded_history;
            }
            (Err(record_err(&mut bstate, e, state_dirty)), local_mutated)
        }
    }
}

fn classify_backend_error(msg: String) -> SyncError {
    let lower = msg.to_ascii_lowercase();
    if lower == HTTP_CANCELLED || lower.contains(HTTP_CANCELLED) {
        SyncError::Cancelled
    } else if lower.contains("encryption mismatch") || lower.contains("wrong passphrase") || lower.contains("decryption failed") {
        SyncError::EncryptionMismatch(msg)
    } else if lower.contains("http 401")
        || lower.contains("authentication")
        || lower.contains("not signed in")
        || lower.contains("insufficientpermissions")
        || lower.contains("insufficient permission")
        || (lower.contains("oauth") && lower.contains("expired"))
    {
        SyncError::AuthRequired(msg)
    } else {
        SyncError::Backend(msg)
    }
}

fn build_concrete_backend(
    profile: &SyncProfile,
    settings: &GlobalSyncSettings,
    secrets: &SecretStore,
) -> Result<Box<dyn RemoteBackend>, SyncError> {
    profile.validate().map_err(SyncError::ConfigInvalid)?;
    settings.validate().map_err(SyncError::ConfigInvalid)?;
    let raw: Box<dyn RemoteBackend> = match &profile.backend {
        BackendConfig::S3(cfg) => {
            let mut c = cfg.clone();
            if c.access_key.is_empty() && let Ok(Some(v)) = secrets.get(&profile.id, SECRET_S3_ACCESS_KEY) {
                c.access_key = v;
            }
            if c.secret_key.is_empty() && let Ok(Some(v)) = secrets.get(&profile.id, SECRET_S3_SECRET_KEY) {
                c.secret_key = v;
            }
            Box::new(S3Client::new(c).map_err(SyncError::ConfigInvalid)?)
        }
        BackendConfig::WebDav(cfg) => {
            let mut c = cfg.clone();
            if c.password.is_empty() && let Ok(Some(v)) = secrets.get(&profile.id, SECRET_WEBDAV_PASSWORD) {
                c.password = v;
            }
            Box::new(WebDavClient::new(c).map_err(SyncError::ConfigInvalid)?)
        }
        BackendConfig::GoogleDrive(cfg) => {
            Box::new(GoogleDriveClient::new(&profile.id, cfg.clone(), secrets.clone()).map_err(SyncError::ConfigInvalid)?)
        }
        BackendConfig::OneDrive(cfg) => {
            Box::new(OneDriveClient::new(&profile.id, cfg.clone(), secrets.clone()).map_err(SyncError::ConfigInvalid)?)
        }
        BackendConfig::Dropbox(cfg) => {
            Box::new(DropboxClient::new(&profile.id, cfg.clone(), secrets.clone()).map_err(SyncError::ConfigInvalid)?)
        }
    };
    match settings.encryption.mode {
        EncryptionMode::None => Ok(raw),
        EncryptionMode::OmnE2ee => {
            let pass = secrets
                .resolve_global_passphrase(Some(&profile.id))
                .map_err(SyncError::Local)?
                .filter(|s| !s.is_empty())
                .ok_or_else(|| SyncError::EncryptionMismatch("missing encryption passphrase in keychain".to_string()))?;
            let wrapped = EncryptedBackend::new(BoxedBackend(raw), pass, settings.encryption.encrypt_filenames)
                .map_err(SyncError::EncryptionMismatch)?;
            Ok(Box::new(wrapped))
        }
    }
}

struct BoxedBackend(Box<dyn RemoteBackend>);

impl RemoteBackend for BoxedBackend {
    fn test_connection(&self) -> Result<(), String> { self.0.test_connection() }
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.0.list_objects() }
    fn supports_shallow_dir_listing(&self) -> bool { self.0.supports_shallow_dir_listing() }
    fn list_dir_shallow(&self, rel_dir: &str) -> Option<Result<RemoteDirListing, String>> { self.0.list_dir_shallow(rel_dir) }
    fn list_dirs_shallow(&self, rel_dirs: &[String]) -> Option<Result<HashMap<String, RemoteDirListing>, String>> {
        self.0.list_dirs_shallow(rel_dirs)
    }
    fn supports_delta_sync(&self) -> bool { self.0.supports_delta_sync() }
    fn uses_snapshot_delta_init(&self) -> bool { self.0.uses_snapshot_delta_init() }
    fn case_insensitive_paths(&self) -> bool { self.0.case_insensitive_paths() }
    fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> { self.0.list_changes(cursor) }
    fn begin_delta_snapshot(&self) -> Result<Option<String>, String> { self.0.begin_delta_snapshot() }
    fn finish_delta_snapshot(&self, token: &str) -> Result<Option<String>, String> { self.0.finish_delta_snapshot(token) }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { self.0.get_object(rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        self.0.get_object_to_file(rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { self.0.put_object(rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.0.put_object_with_mtime(rel_path, bytes, mtime_ms)
    }
    fn put_object_with_mtime_if_match(
        &self,
        rel_path: &str,
        bytes: &[u8],
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        self.0.put_object_with_mtime_if_match(rel_path, bytes, mtime_ms, expected_etag)
    }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.0.put_object_from_file(rel_path, src_path, mtime_ms)
    }
    fn put_object_from_file_if_match(
        &self,
        rel_path: &str,
        src_path: &Path,
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        self.0.put_object_from_file_if_match(rel_path, src_path, mtime_ms, expected_etag)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { self.0.delete_object(rel_path) }
    fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        self.0.delete_object_if_match(rel_path, expected_etag)
    }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { self.0.head_mtime(rel_path) }
    fn remote_content_matches(&self, obj: &RemoteObject, local_bytes: &[u8], local_sha256: &str) -> Option<bool> {
        self.0.remote_content_matches(obj, local_bytes, local_sha256)
    }
    fn remote_content_matches_file(&self, obj: &RemoteObject, local_path: &Path, local_size: u64, local_sha256: &str) -> Option<bool> {
        self.0.remote_content_matches_file(obj, local_path, local_size, local_sha256)
    }
    fn remote_size_compatible(&self, obj: &RemoteObject, local_size: u64) -> bool {
        self.0.remote_size_compatible(obj, local_size)
    }
}

pub fn test_profile(profile: &SyncProfile, settings: &GlobalSyncSettings, secrets: &SecretStore) -> Result<(), String> {
    let backend = build_concrete_backend(profile, settings, secrets).map_err(|e| e.to_string())?;
    backend.test_connection()?;
    if settings.encryption.mode == EncryptionMode::None {
        let has_crypt = if let Some(Ok(root)) = backend.list_dir_shallow("") {
            root.files.iter().any(|o| o.key.trim_start_matches('/') == CRYPT_HEADER_KEY)
        } else {
            backend.get_object(CRYPT_HEADER_KEY).is_ok()
        };
        if has_crypt {
            return Err(format!(
                "encryption mismatch: remote vault is encrypted ({CRYPT_HEADER_KEY} exists) while local encryption is disabled"
            ));
        }
    }
    Ok(())
}

pub fn sync_profile(
    library_dir: &Path,
    state_root: &Path,
    profile: &SyncProfile,
    settings: &GlobalSyncSettings,
    secrets: &SecretStore,
    override_protect: bool,
) -> Result<SyncOutcome, SyncError> {
    let backend = build_concrete_backend(profile, settings, secrets)?;
    let _lock = SyncLockGuard::acquire(state_root)?;
    let (res, _) = sync_profile_with_backend_unlocked(
        library_dir,
        state_root,
        profile,
        settings,
        &*backend,
        override_protect,
        None,
        None,
    );
    if res.as_ref().is_ok_and(outcome_had_changes) {
        gc_bases(state_root);
    }
    res
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncProgress {
    pub backend_id: BackendId,
    pub done: usize,
    pub total: usize,
}

#[derive(Clone)]
pub struct SyncRunOptions {
    pub override_protect: bool,
    pub only_backends: Option<Vec<BackendId>>,
    pub max_passes: usize,
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<Arc<dyn Fn(SyncProgress) + Send + Sync>>,
}

impl std::fmt::Debug for SyncRunOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncRunOptions")
            .field("override_protect", &self.override_protect)
            .field("only_backends", &self.only_backends)
            .field("max_passes", &self.max_passes)
            .field("has_cancel", &self.cancel.is_some())
            .field("has_progress", &self.progress.is_some())
            .finish()
    }
}

impl Default for SyncRunOptions {
    fn default() -> Self {
        Self {
            override_protect: false,
            only_backends: None,
            max_passes: 2,
            cancel: None,
            progress: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendSyncResult {
    pub backend_id: BackendId,
    pub backend_name: String,
    pub outcome: Result<SyncOutcome, SyncError>,
    #[serde(default)]
    pub local_mutated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiSyncReport {
    pub results: Vec<BackendSyncResult>,
    pub passes: usize,
}

impl MultiSyncReport {
    pub fn any_local_mutated(&self) -> bool {
        self.results
            .iter()
            .any(|r| r.local_mutated || r.outcome.as_ref().is_ok_and(|o| o.local_mutated))
    }

    pub fn all_ok(&self) -> bool {
        self.results.iter().all(|r| r.outcome.is_ok())
    }
}

fn merge_outcomes(a: &mut SyncOutcome, b: &SyncOutcome) {
    a.summary.uploaded += b.summary.uploaded;
    a.summary.downloaded += b.summary.downloaded;
    a.summary.deleted_local += b.summary.deleted_local;
    a.summary.deleted_remote += b.summary.deleted_remote;
    a.summary.conflicts += b.summary.conflicts;
    a.summary.unchanged = b.summary.unchanged;
    a.merged += b.merged;
    a.skipped += b.skipped;
    a.local_mutated |= b.local_mutated;
    a.remote_mutated |= b.remote_mutated;
}

pub fn sync_multi_with_factory<F>(
    library_dir: &Path,
    state_root: &Path,
    config: &MultiSyncConfig,
    opts: &SyncRunOptions,
    mut factory: F,
) -> MultiSyncReport
where
    F: FnMut(&SyncProfile) -> Result<Box<dyn RemoteBackend>, SyncError>,
{
    let targets: Vec<&SyncProfile> = config
        .profiles
        .iter()
        .filter(|p| {
            p.enabled
                && opts.only_backends.as_ref().is_none_or(|only| only.iter().any(|id| id == &p.id))
        })
        .collect();
    if targets.is_empty() {
        return MultiSyncReport::default();
    }

    let cancel_ref = opts.cancel.as_deref();
    let progress_ref = opts.progress.as_deref();
    let _lock = match SyncLockGuard::acquire_cancellable(state_root, cancel_ref) {
        Ok(g) => g,
        Err(e) => {
            return MultiSyncReport {
                results: targets
                    .into_iter()
                    .map(|p| BackendSyncResult {
                        backend_id: p.id.clone(),
                        backend_name: p.name.clone(),
                        outcome: Err(e.clone()),
                        local_mutated: false,
                    })
                    .collect(),
                passes: 0,
            };
        }
    };

    with_http_cancel(opts.cancel.clone(), || {
        let mut report = MultiSyncReport { results: Vec::with_capacity(targets.len()), passes: 1 };
        let mut last_mutator: Option<usize> = None;

        for (idx, profile) in targets.iter().enumerate() {
            if check_cancelled(cancel_ref).is_err() {
                report.results.push(BackendSyncResult {
                    backend_id: profile.id.clone(),
                    backend_name: profile.name.clone(),
                    outcome: Err(SyncError::Cancelled),
                    local_mutated: false,
                });
                continue;
            }
            let (res, mutated) = match factory(profile) {
                Ok(backend) => sync_profile_with_backend_unlocked(
                    library_dir,
                    state_root,
                    profile,
                    &config.settings,
                    &*backend,
                    opts.override_protect,
                    cancel_ref,
                    progress_ref,
                ),
                Err(e) => {
                    if !matches!(e, SyncError::Cancelled)
                        && let Ok(mut st) = try_load_backend_state(state_root, library_dir, &profile.id)
                    {
                        st.last_error = Some(e.to_string());
                        st.last_error_at = Some(crate::time::now());
                        let _ = save_backend_state(state_root, &profile.id, &st);
                    }
                    (Err(e), false)
                }
            };
            if mutated {
                last_mutator = Some(idx);
            }
            report.results.push(BackendSyncResult {
                backend_id: profile.id.clone(),
                backend_name: profile.name.clone(),
                outcome: res,
                local_mutated: mutated,
            });
        }

        let max_passes = opts.max_passes.max(1);
        if max_passes >= 2
            && check_cancelled(cancel_ref).is_ok()
            && !matches!(config.settings.direction, SyncDirection::IncrementalPullOnly | SyncDirection::IncrementalPullAndDelete)
            && let Some(mut_idx) = last_mutator
            && mut_idx > 0
        {
            let mut ran_second = false;
            for idx in 0..mut_idx {
                if check_cancelled(cancel_ref).is_err() { break; }
                if report.results[idx].outcome.is_err() { continue; }
                let profile = targets[idx];
                ran_second = true;
                let (res2, mutated2) = match factory(profile) {
                    Ok(backend) => sync_profile_with_backend_unlocked(
                        library_dir,
                        state_root,
                        profile,
                        &config.settings,
                        &*backend,
                        opts.override_protect,
                        cancel_ref,
                        progress_ref,
                    ),
                    Err(e) => (Err(e), false),
                };
                report.results[idx].local_mutated |= mutated2;
                match (&mut report.results[idx].outcome, res2) {
                    (Ok(first), Ok(second)) => merge_outcomes(first, &second),
                    (slot, Err(e)) => *slot = Err(e),
                    _ => {}
                }
            }
            if ran_second {
                report.passes = 2;
            }
        }

        if config.settings.prefer_remote_history
            && report.all_ok()
            && check_cancelled(cancel_ref).is_ok()
            && !matches!(config.settings.direction, SyncDirection::IncrementalPullOnly | SyncDirection::IncrementalPullAndDelete)
        {
            let all_enabled: Vec<&SyncProfile> = config.enabled_profiles();
            if !all_enabled.is_empty() {
                let mut confirmed: Option<BTreeSet<String>> = None;
                let mut states_by_id: Vec<(BackendId, BackendState)> = Vec::with_capacity(all_enabled.len());
                let mut all_targets_current = true;
                for p in &all_enabled {
                    let st = load_backend_state(state_root, library_dir, &p.id);
                    let expected_fp = profile_target_fingerprint(p);
                    if st.target_fingerprint.as_deref() != Some(expected_fp.as_str()) {
                        all_targets_current = false;
                        break;
                    }
                    let mut keys: BTreeSet<String> = st.files.keys().filter(|k| is_history_rel(k)).cloned().collect();
                    keys.extend(st.offloaded_history.iter().cloned());
                    confirmed = Some(match confirmed {
                        None => keys,
                        Some(prev) => prev.intersection(&keys).cloned().collect(),
                    });
                    states_by_id.push((p.id.clone(), st));
                }
                if all_targets_current && let Some(confirmed_set) = confirmed && !confirmed_set.is_empty() {
                    let keep = config.settings.local_history_keep_count.max(1) as usize;
                    let newly_offloaded = trim_local_history_after_upload(library_dir, keep, &confirmed_set);
                    if !newly_offloaded.is_empty() {
                        for (pid, mut st) in states_by_id {
                            st.offloaded_history.extend(newly_offloaded.iter().cloned());
                            let _ = save_backend_state(state_root, &pid, &st);
                        }
                    }
                }
            }
        }

        if report.results.iter().any(|r| r.outcome.as_ref().is_ok_and(outcome_had_changes)) {
            gc_bases(state_root);
        }
        report
    })
}

pub fn trim_local_history_after_upload(
    library_dir: &Path,
    keep_count: usize,
    confirmed_remote: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut offloaded = BTreeSet::new();
    let keep = keep_count.max(1);
    let omn_dir = library_dir.join(crate::store::INTERNAL);
    if !omn_dir.is_dir() {
        return offloaded;
    }

    let objects_dir = omn_dir.join(crate::objects::DIR);
    if objects_dir.is_dir() {
        let d = crate::store::device();
        let o = crate::objects::Objects::at(library_dir, &omn_dir, &d.id, &d.label());
        let fetch = |s: &str| o.tree(s).map_err(|e| crate::remote::Error::Other(e.to_string()));
        let mut protected: HashSet<String> = HashSet::new();
        let heads = o.heads();
        let hidden = o.hidden();
        for csha in heads.iter().filter_map(|(_, h)| h.head.clone()).chain(heads.iter().flat_map(|(_, h)| h.names.keys().cloned())) {
            if let Some(c) = o.commit(&csha) {
                let mut items = vec![];
                let _ = crate::remote::cloud::object::walk(&c.tree, "", &fetch, &mut items);
                protected.extend(items.into_iter().map(|(_, i)| i.sha));
            }
        }
        for (_, h) in &heads {
            for p in &h.pending {
                if let Ok(b) = crate::vfs::read(library_dir.join(p)) {
                    protected.insert(crate::sync_base::blob_sha(&b));
                }
            }
        }
        let mut by_path: BTreeMap<String, Vec<(u64, String)>> = BTreeMap::new();
        for (cid, c) in o.log() {
            let parent = c.parent.as_ref().and_then(|s| o.commit(s)).map(|p| p.tree);
            let mut out = vec![];
            if crate::remote::cloud::object::diff(parent.as_deref(), Some(&c.tree), "", &fetch, &mut out).is_err() {
                continue;
            }
            for (p, _, new) in out {
                if let Some(i) = new && !hidden.contains(&crate::objects::version_key(&cid, &p)) {
                    by_path.entry(p).or_default().push((c.time, i.sha));
                }
            }
        }
        for (rel_path, vs) in by_path.iter_mut() {
            vs.sort_by_key(|v| std::cmp::Reverse(v.0));
            let live_sha = crate::vfs::read(library_dir.join(rel_path))
                .ok()
                .map(|b| crate::sync_base::blob_sha(&b));
            if let Some(ref lsha) = live_sha {
                protected.insert(lsha.clone());
            }
            let mut distinct_kept = 0usize;
            let mut last_sha: Option<&str> = None;
            let mut first_entry = true;
            for (_, sha) in vs.iter() {
                if last_sha == Some(sha.as_str()) {
                    continue;
                }
                last_sha = Some(sha.as_str());
                let is_first = std::mem::take(&mut first_entry);
                if is_first && live_sha.as_deref() == Some(sha.as_str()) {
                    protected.insert(sha.clone());
                    continue;
                }
                if distinct_kept < keep {
                    protected.insert(sha.clone());
                    distinct_kept += 1;
                }
            }
        }
        if let Ok(buckets) = std::fs::read_dir(&objects_dir) {
            for bucket in buckets.flatten() {
                let bname = bucket.file_name().to_string_lossy().into_owned();
                if !is_hex_len(&bname, 2) || !bucket.path().is_dir() {
                    continue;
                }
                let Ok(files) = std::fs::read_dir(bucket.path()) else { continue };
                for f in files.flatten() {
                    let fname = f.file_name().to_string_lossy().into_owned();
                    if !is_hex_len(&fname, 38) {
                        continue;
                    }
                    let sha = format!("{bname}{fname}");
                    if protected.contains(&sha) {
                        continue;
                    }
                    let rel = format!("{}/{}/{bname}/{fname}", crate::store::INTERNAL, crate::objects::DIR);
                    if !confirmed_remote.contains(&rel) {
                        continue;
                    }
                    if matches!(o.get(&sha), Some((crate::remote::cloud::object::Kind::Blob, _)))
                        && std::fs::remove_file(f.path()).is_ok()
                    {
                        offloaded.insert(rel);
                    }
                }
            }
        }
    }

    let hist_dir = omn_dir.join("history");
    if let Ok(dirs) = std::fs::read_dir(&hist_dir) {
        for d in dirs.flatten() {
            if !d.path().is_dir() { continue; }
            let doc_id = d.file_name().to_string_lossy().into_owned();
            let versions = crate::versions::list(&omn_dir, &doc_id, false);
            let mut unnamed_kept = 0usize;
            for v in &versions {
                if v.label.is_some() {
                    continue;
                }
                if unnamed_kept < keep {
                    unnamed_kept += 1;
                    continue;
                }
                let rel = format!("{}/history/{doc_id}/{}", crate::store::INTERNAL, v.name);
                if !confirmed_remote.contains(&rel) {
                    continue;
                }
                let file_path = d.path().join(&v.name);
                if std::fs::remove_file(&file_path).is_ok() {
                    offloaded.insert(rel);
                }
            }
        }
    }

    offloaded
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteHistorySource {
    ObjectBlob { commit: String, sha: String, path: String },
    LegacySnapshot { rel: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteHistoryVersion {
    pub id: String,
    pub ms: u64,
    pub size: u64,
    pub label: Option<String>,
    pub backend_id: BackendId,
    pub backend_name: String,
    pub device_name: String,
    pub source: RemoteHistorySource,
    pub local_available: bool,
}

fn decode_object_raw(compressed: &[u8], expected_sha: &str) -> Result<(crate::remote::cloud::object::Kind, Vec<u8>), String> {
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(compressed)
        .map_err(|_| format!("corrupted remote object {expected_sha}"))?;
    let nul = raw.iter().position(|&b| b == 0).ok_or_else(|| format!("malformed remote object {expected_sha}"))?;
    let header = std::str::from_utf8(&raw[..nul]).map_err(|_| format!("invalid header in remote object {expected_sha}"))?;
    let (kind_str, len_str) = header.split_once(' ').ok_or_else(|| format!("invalid header in remote object {expected_sha}"))?;
    let kind = crate::remote::cloud::object::Kind::parse(kind_str).ok_or_else(|| format!("unknown kind in remote object {expected_sha}"))?;
    let payload = raw[nul + 1..].to_vec();
    let expected_len: usize = len_str.parse().map_err(|_| format!("invalid length in remote object {expected_sha}"))?;
    if expected_len != payload.len() || crate::remote::cloud::object::object_sha(kind, &payload) != expected_sha {
        return Err(format!("checksum mismatch for remote object {expected_sha}"));
    }
    Ok((kind, payload))
}

pub fn list_storage_history_versions(
    library_dir: &Path,
    config: &MultiSyncConfig,
    secrets: &SecretStore,
    doc_id: &str,
    doc_rel: &str,
) -> Result<Vec<RemoteHistoryVersion>, String> {
    let enabled = config.enabled_profiles();
    if enabled.is_empty() {
        return Err("no enabled storage backend".to_string());
    }
    let mut last_err = String::new();
    let mut any_ok = false;
    for profile in enabled {
        let backend = match build_concrete_backend(profile, &config.settings, secrets) {
            Ok(b) => b,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        match list_storage_history_from_backend(library_dir, profile, &*backend, doc_id, doc_rel) {
            Ok(list) if !list.is_empty() => return Ok(list),
            Ok(_) => any_ok = true,
            Err(e) => last_err = e,
        }
    }
    if any_ok {
        return Ok(Vec::new());
    }
    Err(if last_err.is_empty() { "could not reach storage backend".to_string() } else { last_err })
}

pub fn list_storage_history_from_backend(
    library_dir: &Path,
    profile: &SyncProfile,
    backend: &dyn RemoteBackend,
    doc_id: &str,
    doc_rel: &str,
) -> Result<Vec<RemoteHistoryVersion>, String> {
    let remote_objs = backend.list_objects()?;
    let remote_map: HashMap<String, RemoteObject> = remote_objs
        .into_iter()
        .map(|o| (o.key.trim_start_matches('/').to_string(), o))
        .collect();
    let backend_name = if profile.name.trim().is_empty() {
        profile.backend.kind_name().to_string()
    } else {
        profile.name.clone()
    };
    let omn_dir = library_dir.join(crate::store::INTERNAL);
    let mut out: Vec<RemoteHistoryVersion> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut imported_legacy: HashSet<String> = HashSet::new();

    if omn_dir.join(crate::objects::DIR).is_dir() && !doc_rel.is_empty() {
        let d = crate::store::device();
        let o = crate::objects::Objects::at(library_dir, &omn_dir, &d.id, &d.label());
        imported_legacy = o.imported();
        let names = o.names();
        for v in o.versions_of(doc_rel) {
            let Some(sha) = v.sha else { continue };
            if sha.len() != 40 { continue; }
            let obj_rel = format!("{}/{}/{}/{}", crate::store::INTERNAL, crate::objects::DIR, &sha[..2], &sha[2..]);
            if !remote_map.contains_key(&obj_rel) {
                continue;
            }
            let id = format!("obj:{}:{}", v.commit, sha);
            if !seen_ids.insert(id.clone()) { continue; }
            let local_available = o.readable(&sha, &v.path);
            out.push(RemoteHistoryVersion {
                id,
                ms: v.time,
                size: v.size,
                label: names.get(&v.commit).cloned(),
                backend_id: profile.id.clone(),
                backend_name: backend_name.clone(),
                device_name: v.device_name,
                source: RemoteHistorySource::ObjectBlob { commit: v.commit, sha, path: v.path },
                local_available,
            });
        }
    }

    let legacy_prefix = format!("{}/history/{doc_id}/", crate::store::INTERNAL);
    for (rel, obj) in &remote_map {
        let Some(fname) = rel.strip_prefix(&legacy_prefix) else { continue };
        if fname.contains('/') || fname.ends_with(".name") { continue; }
        if imported_legacy.contains(&format!("{doc_id}/{fname}")) { continue; }
        let Some(ms) = crate::versions::stamp(fname) else { continue };
        if !(fname.ends_with(".xml") || fname.ends_with(".md") || fname.ends_with(".sqlite")) {
            continue;
        }
        let id = format!("snap:{fname}");
        if !seen_ids.insert(id.clone()) { continue; }
        let label_rel = format!("{rel}.name");
        let label = if remote_map.contains_key(&label_rel) {
            backend.get_object(&label_rel).ok().and_then(|b| {
                let s = String::from_utf8(b).ok()?;
                let l = s.lines().next().unwrap_or("").trim().to_string();
                (!l.is_empty()).then_some(l)
            })
        } else {
            None
        };
        let local_available = rel_to_path(library_dir, rel).is_ok_and(|p| p.is_file());
        out.push(RemoteHistoryVersion {
            id,
            ms,
            size: obj.size,
            label,
            backend_id: profile.id.clone(),
            backend_name: backend_name.clone(),
            device_name: String::new(),
            source: RemoteHistorySource::LegacySnapshot { rel: rel.clone() },
            local_available,
        });
    }

    out.sort_by(|a, b| b.ms.cmp(&a.ms).then(b.id.cmp(&a.id)));
    Ok(out)
}

pub fn fetch_storage_history_bytes(
    library_dir: &Path,
    config: &MultiSyncConfig,
    secrets: &SecretStore,
    version: &RemoteHistoryVersion,
) -> Result<Vec<u8>, String> {
    let local_fallback = || -> Option<Vec<u8>> {
        match &version.source {
            RemoteHistorySource::ObjectBlob { sha, path, .. } => {
                let omn_dir = library_dir.join(crate::store::INTERNAL);
                let d = crate::store::device();
                let o = crate::objects::Objects::at(library_dir, &omn_dir, &d.id, &d.label());
                o.blob(sha, Some(path))
            }
            RemoteHistorySource::LegacySnapshot { rel } => {
                let p = rel_to_path(library_dir, rel).ok()?;
                std::fs::read(p).ok()
            }
        }
    };

    if matches!(version.source, RemoteHistorySource::ObjectBlob { .. })
        && let Some(local) = local_fallback()
    {
        return Ok(local);
    }

    let remote_try = (|| -> Result<Vec<u8>, String> {
        let profile = config
            .profile(&version.backend_id)
            .ok_or_else(|| "storage backend no longer configured".to_string())?;
        let backend = build_concrete_backend(profile, &config.settings, secrets).map_err(|e| e.to_string())?;
        fetch_storage_history_bytes_from_backend(&*backend, version)
    })();

    match remote_try {
        Ok(bytes) => Ok(bytes),
        Err(remote_err) => {
            if let Some(local) = local_fallback() {
                Ok(local)
            } else {
                Err(remote_err)
            }
        }
    }
}

pub fn fetch_storage_history_bytes_from_backend(
    backend: &dyn RemoteBackend,
    version: &RemoteHistoryVersion,
) -> Result<Vec<u8>, String> {
    match &version.source {
        RemoteHistorySource::ObjectBlob { sha, .. } => {
            if sha.len() != 40 {
                return Err(format!("invalid object sha: {sha}"));
            }
            let rel = format!("{}/{}/{}/{}", crate::store::INTERNAL, crate::objects::DIR, &sha[..2], &sha[2..]);
            let raw = backend.get_object(&rel)?;
            let (kind, bytes) = decode_object_raw(&raw, sha)?;
            if kind != crate::remote::cloud::object::Kind::Blob {
                return Err(format!("remote object {sha} is not a file blob"));
            }
            Ok(bytes)
        }
        RemoteHistorySource::LegacySnapshot { rel } => backend.get_object(rel),
    }
}

pub fn sync_multi(
    library_dir: &Path,
    state_root: &Path,
    config: &MultiSyncConfig,
    secrets: &SecretStore,
    opts: &SyncRunOptions,
) -> MultiSyncReport {
    sync_multi_with_factory(library_dir, state_root, config, opts, |p| build_concrete_backend(p, &config.settings, secrets))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSelection {
    pub backend_ids: Vec<BackendId>,
    pub include_backends: bool,
    pub include_sync_options: bool,
    pub include_encryption_settings: bool,
    pub include_secrets: bool,
    pub include_status_bar: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encrypt_bundle_passphrase: Option<String>,
}

impl Default for ExportSelection {
    fn default() -> Self {
        Self {
            backend_ids: Vec::new(),
            include_backends: true,
            include_sync_options: true,
            include_encryption_settings: true,
            include_secrets: false,
            include_status_bar: true,
            encrypt_bundle_passphrase: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportedSecrets {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub s3_access_key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub s3_secret_key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub webdav_password: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub oauth_client_secret: String,
}

impl ExportedSecrets {
    pub fn is_empty(&self) -> bool {
        self.s3_access_key.is_empty()
            && self.s3_secret_key.is_empty()
            && self.webdav_password.is_empty()
            && self.oauth_client_secret.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportedGlobalSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<SyncDirection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<ConflictStrategy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption: Option<EncryptionConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protect_modify_percentage: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accurate_mtime: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_underscore_items: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_sync_mins: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_on_save: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_on_save_delay_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_status_bar: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefer_remote_history: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_history_keep_count: Option<u32>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub encryption_passphrase: String,
}

impl ExportedGlobalSettings {
    pub fn is_empty(&self) -> bool {
        self.direction.is_none()
            && self.conflict.is_none()
            && self.encryption.is_none()
            && self.protect_modify_percentage.is_none()
            && self.accurate_mtime.is_none()
            && self.sync_underscore_items.is_none()
            && self.auto_sync_mins.is_none()
            && self.sync_on_save.is_none()
            && self.sync_on_save_delay_secs.is_none()
            && self.show_status_bar.is_none()
            && self.prefer_remote_history.is_none()
            && self.local_history_keep_count.is_none()
            && self.encryption_passphrase.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportedProfile {
    pub id: BackendId,
    pub name: String,
    pub enabled: bool,
    pub backend: BackendConfig,
    #[serde(skip_serializing_if = "ExportedSecrets::is_empty")]
    pub secrets: ExportedSecrets,
}

impl Default for ExportedProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            backend: BackendConfig::default(),
            secrets: ExportedSecrets::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsExportBundle {
    pub format: String,
    pub version: u32,
    pub exported_at: u64,
    pub includes_secrets: bool,
    #[serde(skip_serializing_if = "ExportedGlobalSettings::is_empty")]
    pub settings: ExportedGlobalSettings,
    pub profiles: Vec<ExportedProfile>,
}

impl Default for SettingsExportBundle {
    fn default() -> Self {
        Self {
            format: EXPORT_BUNDLE_FORMAT.to_string(),
            version: EXPORT_BUNDLE_VERSION,
            exported_at: 0,
            includes_secrets: false,
            settings: ExportedGlobalSettings::default(),
            profiles: Vec::new(),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct LegacyV1ExportedSecrets {
    s3_access_key: String,
    s3_secret_key: String,
    webdav_password: String,
    oauth_client_secret: String,
    encryption_passphrase: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct LegacyV1ExportedProfile {
    id: BackendId,
    name: String,
    enabled: bool,
    backend: BackendConfig,
    direction: Option<SyncDirection>,
    conflict: Option<ConflictStrategy>,
    encryption: Option<EncryptionConfig>,
    protect_modify_percentage: Option<u8>,
    accurate_mtime: Option<bool>,
    sync_underscore_items: Option<bool>,
    auto_sync_mins: Option<u32>,
    sync_on_save: Option<bool>,
    sync_on_save_delay_secs: Option<u64>,
    secrets: LegacyV1ExportedSecrets,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct LegacyV1ExportBundle {
    format: String,
    version: u32,
    exported_at: u64,
    includes_secrets: bool,
    show_status_bar: Option<bool>,
    profiles: Vec<LegacyV1ExportedProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsImportPreview {
    pub exported_at: u64,
    pub includes_secrets: bool,
    pub was_encrypted: bool,
    pub settings: ExportedGlobalSettings,
    pub profiles: Vec<ExportedProfile>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    pub updated_global_settings: bool,
    pub preserved_secrets: usize,
}

fn sanitize_backend_for_export(backend: &BackendConfig) -> BackendConfig {
    let mut b = backend.clone();
    match &mut b {
        BackendConfig::S3(c) => {
            c.access_key.clear();
            c.secret_key.clear();
        }
        BackendConfig::WebDav(c) => {
            c.password.clear();
        }
        BackendConfig::GoogleDrive(c) => {
            if c.use_app_data {
                c.root_folder_id.clear();
                c.folder_name.clear();
                c.drive_id.clear();
                c.drive_name.clear();
            }
        }
        BackendConfig::OneDrive(_) | BackendConfig::Dropbox(_) => {}
    }
    b
}

pub fn export_partial_json(
    cfg: &MultiSyncConfig,
    secrets: &SecretStore,
    sel: &ExportSelection,
) -> Result<String, String> {
    let mut profiles = Vec::new();
    if sel.include_backends {
        for p in &cfg.profiles {
            if !sel.backend_ids.is_empty() && !sel.backend_ids.iter().any(|id| id == &p.id) {
                continue;
            }
            let mut exported_secrets = ExportedSecrets::default();
            if sel.include_secrets {
                match &p.backend {
                    BackendConfig::S3(c) => {
                        exported_secrets.s3_access_key = if !c.access_key.is_empty() {
                            c.access_key.clone()
                        } else {
                            secrets.get(&p.id, SECRET_S3_ACCESS_KEY)?.unwrap_or_default()
                        };
                        exported_secrets.s3_secret_key = if !c.secret_key.is_empty() {
                            c.secret_key.clone()
                        } else {
                            secrets.get(&p.id, SECRET_S3_SECRET_KEY)?.unwrap_or_default()
                        };
                    }
                    BackendConfig::WebDav(c) => {
                        exported_secrets.webdav_password = if !c.password.is_empty() {
                            c.password.clone()
                        } else {
                            secrets.get(&p.id, SECRET_WEBDAV_PASSWORD)?.unwrap_or_default()
                        };
                    }
                    BackendConfig::GoogleDrive(_) | BackendConfig::OneDrive(_) | BackendConfig::Dropbox(_) => {
                        exported_secrets.oauth_client_secret = secrets
                            .get(&p.id, SECRET_OAUTH_CLIENT_SECRET)?
                            .unwrap_or_default();
                    }
                }
            }
            profiles.push(ExportedProfile {
                id: p.id.clone(),
                name: p.name.clone(),
                enabled: p.enabled,
                backend: sanitize_backend_for_export(&p.backend),
                secrets: exported_secrets,
            });
        }
    }
    let first_legacy_id = cfg
        .profiles
        .iter()
        .find(|p| p.enabled)
        .or_else(|| cfg.profiles.first())
        .map(|p| p.id.as_str());
    let global_passphrase = if sel.include_secrets && sel.include_encryption_settings {
        secrets.resolve_global_passphrase(first_legacy_id)?.unwrap_or_default()
    } else {
        String::new()
    };
    let gs = &cfg.settings;
    let exported_settings = ExportedGlobalSettings {
        direction: sel.include_sync_options.then_some(gs.direction),
        conflict: sel.include_sync_options.then_some(gs.conflict),
        encryption: sel.include_encryption_settings.then(|| gs.encryption.clone()),
        protect_modify_percentage: sel.include_sync_options.then_some(gs.protect_modify_percentage),
        accurate_mtime: sel.include_sync_options.then_some(gs.accurate_mtime),
        sync_underscore_items: sel.include_sync_options.then_some(gs.sync_underscore_items),
        auto_sync_mins: sel.include_sync_options.then_some(gs.auto_sync_mins),
        sync_on_save: sel.include_sync_options.then_some(gs.sync_on_save),
        sync_on_save_delay_secs: sel.include_sync_options.then_some(gs.sync_on_save_delay_secs),
        show_status_bar: sel.include_status_bar.then_some(gs.show_status_bar),
        prefer_remote_history: sel.include_sync_options.then_some(gs.prefer_remote_history),
        local_history_keep_count: sel.include_sync_options.then_some(gs.local_history_keep_count),
        encryption_passphrase: global_passphrase,
    };
    let has_any_secret = !exported_settings.encryption_passphrase.is_empty()
        || profiles.iter().any(|p| !p.secrets.is_empty());
    let bundle = SettingsExportBundle {
        format: EXPORT_BUNDLE_FORMAT.to_string(),
        version: EXPORT_BUNDLE_VERSION,
        exported_at: crate::time::now(),
        includes_secrets: sel.include_secrets && has_any_secret,
        settings: exported_settings,
        profiles,
    };
    let json = serde_json::to_string_pretty(&bundle).map_err(|e| format!("serialize export bundle: {e}"))?;
    if let Some(pass) = sel.encrypt_bundle_passphrase.as_deref().filter(|s| !s.is_empty()) {
        crypt::seal_bundle(pass, json.as_bytes())
    } else {
        Ok(json)
    }
}

pub fn export_partial_uri(
    cfg: &MultiSyncConfig,
    secrets: &SecretStore,
    sel: &ExportSelection,
) -> Result<String, String> {
    let json = export_partial_json(cfg, secrets, sel)?;
    let deflated = miniz_oxide::deflate::compress_to_vec_zlib(json.as_bytes(), 6);
    let encoded = URL_SAFE_NO_PAD.encode(deflated);
    Ok(format!("{SYNC_IMPORT_URI_PREFIX}v=1&d={encoded}"))
}

pub fn parse_import_payload(input: &str, bundle_passphrase: Option<&str>) -> Result<SettingsImportPreview, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("import payload must not be empty".to_string());
    }
    let raw_json = if let Some(query) = trimmed
        .split_once("://")
        .filter(|(scheme, _)| crate::app_url::is_scheme(scheme))
        .and_then(|(_, rest)| rest.strip_prefix("sync-import?"))
    {
        let data = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("d="))
            .ok_or_else(|| "missing 'd' parameter in sync import URI".to_string())?;
        let compressed = URL_SAFE_NO_PAD
            .decode(data.trim())
            .map_err(|_| "invalid base64url payload in sync import URI".to_string())?;
        let decompressed = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, 2 * 1024 * 1024)
            .map_err(|_| "failed to decompress sync import URI payload".to_string())?;
        String::from_utf8(decompressed).map_err(|_| "sync import URI payload is not valid UTF-8".to_string())?
    } else {
        trimmed.to_string()
    };

    let (json_text, was_encrypted) = if crypt::is_sealed_bundle(&raw_json) {
        let pass = bundle_passphrase
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "encrypted settings bundle requires a passphrase".to_string())?;
        let plain = crypt::open_bundle(pass, &raw_json)?;
        let s = String::from_utf8(plain).map_err(|_| "decrypted bundle is not valid UTF-8".to_string())?;
        (s, true)
    } else {
        (raw_json, false)
    };

    let val: serde_json::Value = serde_json::from_str(&json_text)
        .map_err(|e| format!("invalid sync settings JSON: {e}"))?;
    let format = val.get("format").and_then(|v| v.as_str()).unwrap_or("");
    let version = val.get("version").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    if format != EXPORT_BUNDLE_FORMAT || !matches!(version, 1 | 2) {
        return Err(format!("unsupported sync settings format '{format}' v{version}"));
    }

    let bundle = if version == 1 && val.get("settings").is_none() {
        let legacy: LegacyV1ExportBundle = serde_json::from_value(val)
            .map_err(|e| format!("invalid sync settings JSON: {e}"))?;
        let src = legacy
            .profiles
            .iter()
            .find(|p| p.enabled)
            .or_else(|| legacy.profiles.first());
        let mut settings = ExportedGlobalSettings {
            show_status_bar: legacy.show_status_bar,
            ..Default::default()
        };
        if let Some(p) = src {
            settings.direction = p.direction;
            settings.conflict = p.conflict;
            settings.encryption = p.encryption.clone();
            settings.protect_modify_percentage = p.protect_modify_percentage;
            settings.accurate_mtime = p.accurate_mtime;
            settings.sync_underscore_items = p.sync_underscore_items;
            settings.auto_sync_mins = p.auto_sync_mins;
            settings.sync_on_save = p.sync_on_save;
            settings.sync_on_save_delay_secs = p.sync_on_save_delay_secs;
        }
        if let Some(pw) = src
            .filter(|p| !p.secrets.encryption_passphrase.is_empty())
            .map(|p| p.secrets.encryption_passphrase.clone())
            .or_else(|| {
                legacy
                    .profiles
                    .iter()
                    .find(|p| !p.secrets.encryption_passphrase.is_empty())
                    .map(|p| p.secrets.encryption_passphrase.clone())
            })
        {
            settings.encryption_passphrase = pw;
        }
        let profiles = legacy
            .profiles
            .into_iter()
            .map(|p| ExportedProfile {
                id: p.id,
                name: p.name,
                enabled: p.enabled,
                backend: p.backend,
                secrets: ExportedSecrets {
                    s3_access_key: p.secrets.s3_access_key,
                    s3_secret_key: p.secrets.s3_secret_key,
                    webdav_password: p.secrets.webdav_password,
                    oauth_client_secret: p.secrets.oauth_client_secret,
                },
            })
            .collect();
        SettingsExportBundle {
            format: legacy.format,
            version: EXPORT_BUNDLE_VERSION,
            exported_at: legacy.exported_at,
            includes_secrets: legacy.includes_secrets,
            settings,
            profiles,
        }
    } else {
        serde_json::from_value::<SettingsExportBundle>(val)
            .map_err(|e| format!("invalid sync settings JSON: {e}"))?
    };

    if let Some(pct) = bundle.settings.protect_modify_percentage && (pct == 0 || pct > 100) {
        return Err("imported protect_modify_percentage must be between 1 and 100".to_string());
    }
    for p in &bundle.profiles {
        match &p.backend {
            BackendConfig::S3(c) => {
                if !c.endpoint.trim().is_empty() {
                    parse_url_origin(&c.endpoint).map_err(|e| format!("invalid imported S3 endpoint: {e}"))?;
                }
                for seg in c.prefix.trim().split('/').filter(|s| !s.is_empty()) {
                    if seg == "." || seg == ".." {
                        return Err("imported S3 prefix contains invalid segment".to_string());
                    }
                }
            }
            BackendConfig::WebDav(c) => {
                if !c.url.trim().is_empty() {
                    c.validate()?;
                }
            }
            BackendConfig::GoogleDrive(c) => c.validate()?,
            BackendConfig::OneDrive(c) => c.validate()?,
            BackendConfig::Dropbox(c) => c.validate()?,
        }
    }

    Ok(SettingsImportPreview {
        exported_at: bundle.exported_at,
        includes_secrets: bundle.includes_secrets,
        was_encrypted,
        settings: bundle.settings,
        profiles: bundle.profiles,
    })
}

pub fn apply_import(
    current: &mut MultiSyncConfig,
    secrets: &SecretStore,
    preview: &SettingsImportPreview,
) -> Result<ImportReport, String> {
    let mut report = ImportReport::default();
    let s = &preview.settings;
    if !s.is_empty() {
        report.updated_global_settings = true;
    }
    if let Some(d) = s.direction { current.settings.direction = d; }
    if let Some(c) = s.conflict { current.settings.conflict = c; }
    if let Some(ref e) = s.encryption { current.settings.encryption = e.clone(); }
    if let Some(p) = s.protect_modify_percentage { current.settings.protect_modify_percentage = p; }
    if let Some(m) = s.accurate_mtime { current.settings.accurate_mtime = m; }
    if let Some(u) = s.sync_underscore_items { current.settings.sync_underscore_items = u; }
    if let Some(a) = s.auto_sync_mins { current.settings.auto_sync_mins = a; }
    if let Some(v) = s.sync_on_save { current.settings.sync_on_save = v; }
    if let Some(d) = s.sync_on_save_delay_secs && d > 0 { current.settings.sync_on_save_delay_secs = d; }
    if let Some(sb) = s.show_status_bar { current.settings.show_status_bar = sb; }
    if let Some(prh) = s.prefer_remote_history { current.settings.prefer_remote_history = prh; }
    if let Some(keep) = s.local_history_keep_count && keep > 0 { current.settings.local_history_keep_count = keep; }
    if current.settings.prefer_remote_history && current.settings.local_history_keep_count == 0 {
        current.settings.local_history_keep_count = DEFAULT_LOCAL_HISTORY_KEEP_COUNT;
    }
    if !s.encryption_passphrase.is_empty() {
        secrets.set_global_passphrase(&s.encryption_passphrase)?;
    } else if s.encryption.is_some() && secrets.get_global_passphrase()?.is_some() {
        report.preserved_secrets += 1;
    }

    for imp in &preview.profiles {
        let id = if imp.id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            imp.id.clone()
        };
        let existing_idx = current.profiles.iter().position(|p| p.id == id);
        let mut target = match existing_idx {
            Some(i) => {
                report.updated += 1;
                current.profiles[i].clone()
            }
            None => {
                report.added += 1;
                SyncProfile { id: id.clone(), ..Default::default() }
            }
        };
        target.id = id.clone();
        if !imp.name.trim().is_empty() {
            target.name = imp.name.clone();
        }
        target.enabled = imp.enabled;

        let resolve_secret = |dst: &mut String, imp_val: &str, old_val: Option<&str>, field: &str, rep: &mut ImportReport| -> Result<(), String> {
            if !imp_val.is_empty() {
                *dst = imp_val.to_string();
                secrets.set(&id, field, dst)?;
            } else if let Some(ov) = old_val.filter(|s| !s.is_empty()) {
                *dst = ov.to_string();
                rep.preserved_secrets += 1;
            } else if old_val.is_some() && let Ok(Some(v)) = secrets.get(&id, field) {
                *dst = v;
                rep.preserved_secrets += 1;
            }
            Ok(())
        };
        let mut new_backend = sanitize_backend_for_export(&imp.backend);
        match (&mut new_backend, &target.backend) {
            (BackendConfig::S3(nb), old) => {
                let (old_ak, old_sk) = match old {
                    BackendConfig::S3(o) => (Some(o.access_key.as_str()), Some(o.secret_key.as_str())),
                    _ => (None, None),
                };
                resolve_secret(&mut nb.access_key, &imp.secrets.s3_access_key, old_ak, SECRET_S3_ACCESS_KEY, &mut report)?;
                resolve_secret(&mut nb.secret_key, &imp.secrets.s3_secret_key, old_sk, SECRET_S3_SECRET_KEY, &mut report)?;
            }
            (BackendConfig::WebDav(nb), old) => {
                let old_pw = match old { BackendConfig::WebDav(o) => Some(o.password.as_str()), _ => None };
                resolve_secret(&mut nb.password, &imp.secrets.webdav_password, old_pw, SECRET_WEBDAV_PASSWORD, &mut report)?;
            }
            (BackendConfig::GoogleDrive(_) | BackendConfig::OneDrive(_) | BackendConfig::Dropbox(_), _) => {
                if !imp.secrets.oauth_client_secret.is_empty() {
                    secrets.set(&id, SECRET_OAUTH_CLIENT_SECRET, &imp.secrets.oauth_client_secret)?;
                } else if secrets.get(&id, SECRET_OAUTH_CLIENT_SECRET)?.is_some() {
                    report.preserved_secrets += 1;
                }
            }
        }
        target.backend = new_backend;

        if let Some(i) = existing_idx {
            current.profiles[i] = target;
        } else {
            current.profiles.push(target);
        }
    }
    Ok(report)
}

pub fn is_syncable_rel_with(rel: &str, sync_underscore: bool) -> bool {
    if !safe_path(rel) || rel == CRYPT_HEADER_KEY || super::engine::placeholder(rel).is_some() { return false; }
    let mut iter = rel.split('/');
    let first = iter.next().unwrap_or("");
    let second = iter.next();
    let third = iter.next();
    let mut last = third.or(second).unwrap_or(first);
    let mut count = 1 + usize::from(second.is_some()) + usize::from(third.is_some());
    if first == ".git" || second == Some(".git") || third == Some(".git") { return false; }
    for seg in iter {
        if seg == ".git" { return false; }
        last = seg;
        count += 1;
    }
    if first == crate::store::INTERNAL {
        match second {
            Some("local" | "cache" | "history-trash" | "moving" | "removed-assets") => return false,
            Some(s) if s.starts_with("before-folders-") => return false,
            Some(STATE_FILE | CONFIG_FILE | "migration.json" | "migration.json.rejected") if count == 2 => return false,
            Some("trash") if matches!(third, Some("index.json" | "index.json.v5")) => return false,
            _ => {}
        }
    } else if first == ".assets" {
        if second == Some("thumbs") { return false; }
    } else if rel.split('/').any(|seg| crate::shown::skips_name(seg) || (!sync_underscore && seg.starts_with('_'))) {
        return false;
    }
    if matches!(last, ".DS_Store" | "Thumbs.db" | "desktop.ini") { return false; }
    ![".lock", ".tmp", ".bak", ".sqlite-journal", ".sqlite-wal", ".sqlite-shm", ".single"].iter().any(|s| last.ends_with(s))
}

pub fn should_skip_dir_with(rel_dir: &str, sync_underscore: bool) -> bool {
    let mut iter = rel_dir.split('/');
    let first = iter.next().unwrap_or("");
    let second = iter.next();
    if first == ".git" || second == Some(".git") || iter.any(|s| s == ".git") { return true; }
    if first == crate::store::INTERNAL {
        return matches!(second, Some("local" | "cache" | "history-trash" | "moving" | "removed-assets"))
            || second.is_some_and(|s| s.starts_with("before-folders-"));
    }
    if first == ".assets" { return second == Some("thumbs"); }
    rel_dir.split('/').any(|seg| crate::shown::skips_name(seg) || (!sync_underscore && seg.starts_with('_')))
}

fn rel_to_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    if !safe_path(rel) {
        return Err(format!("unsafe relative path: {rel}"));
    }
    let mut p = root.to_path_buf();
    for seg in rel.split('/') {
        p.push(seg);
    }
    Ok(p)
}

fn write_local_file(root: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let path = rel_to_path(root, rel)?;
    if crate::lock::lock_flag(&path) {
        return Err(format!("write {rel}: file is locked"));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    crate::store::write_atomic(&path, bytes).map_err(|e| format!("write {rel}: {e}"))?;
    crate::local_backup::remove_sqlite_sidecars(&path);
    Ok(())
}

fn delete_local_file(root: &Path, rel: &str) -> Result<(), String> {
    let path = rel_to_path(root, rel)?;
    if crate::lock::lock_flag(&path) {
        return Err(format!("delete {rel}: file is locked"));
    }
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("delete {rel}: {e}")),
    }
    crate::local_backup::remove_sqlite_sidecars(&path);
    let internal = root.join(crate::store::INTERNAL);
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir == root || dir == internal { break; }
        if std::fs::remove_dir(dir).is_err() { break; }
        cur = dir.parent();
    }
    Ok(())
}

fn write_conflict_copy(root: &Path, rel: &str, remote_bytes: &[u8]) -> Result<String, String> {
    let (dir, name) = match rel.rsplit_once('/') {
        Some((d, n)) => (Some(d), n),
        None => (None, rel),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (name, None),
    };
    let target_sha = sha256_hex(remote_bytes);
    let parent_dir = match dir {
        Some(d) => rel_to_path(root, d)?,
        None => root.to_path_buf(),
    };
    let prefix = format!("{stem}.conflict-");
    let suffix = ext.map(|e| format!(".{e}"));
    if let Ok(entries) = std::fs::read_dir(&parent_dir) {
        let mut siblings: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|fname| {
                let Some(rest) = fname.strip_prefix(&prefix) else { return false };
                match &suffix {
                    Some(suf) => rest.strip_suffix(suf.as_str()).is_some_and(|mid| !mid.is_empty()),
                    None => !rest.is_empty(),
                }
            })
            .collect();
        siblings.sort();
        for fname in siblings {
            if let Ok(existing) = std::fs::read(parent_dir.join(&fname)) && sha256_hex(&existing) == target_sha {
                let crel = match dir {
                    Some(d) => format!("{d}/{fname}"),
                    None => fname,
                };
                return Ok(crel);
            }
        }
    }
    let hash8 = &target_sha[..8];
    let mut attempt = 0usize;
    loop {
        let tag = if attempt == 0 {
            format!(".conflict-{hash8}")
        } else {
            format!(".conflict-{hash8}-{}", attempt + 1)
        };
        let cname = match ext {
            Some(e) => format!("{stem}{tag}.{e}"),
            None => format!("{stem}{tag}"),
        };
        let crel = match dir {
            Some(d) => format!("{d}/{cname}"),
            None => cname,
        };
        let full = rel_to_path(root, &crel)?;
        if !full.exists() {
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
            }
            crate::store::write_atomic(&full, remote_bytes).map_err(|e| format!("write conflict copy {crel}: {e}"))?;
            return Ok(crel);
        }
        attempt += 1;
    }
}

fn write_conflict_copy_from_temp(
    root: &Path,
    rel: &str,
    remote_tmp: TempFileGuard,
    target_sha: &str,
    remote_size: u64,
) -> Result<String, String> {
    let (dir, name) = match rel.rsplit_once('/') {
        Some((d, n)) => (Some(d), n),
        None => (None, rel),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (name, None),
    };
    let parent_dir = match dir {
        Some(d) => rel_to_path(root, d)?,
        None => root.to_path_buf(),
    };
    let prefix = format!("{stem}.conflict-");
    let suffix = ext.map(|e| format!(".{e}"));
    if let Ok(entries) = std::fs::read_dir(&parent_dir) {
        let mut siblings: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|fname| {
                let Some(rest) = fname.strip_prefix(&prefix) else { return false };
                match &suffix {
                    Some(suf) => rest.strip_suffix(suf.as_str()).is_some_and(|mid| !mid.is_empty()),
                    None => !rest.is_empty(),
                }
            })
            .collect();
        siblings.sort();
        for fname in siblings {
            let candidate = parent_dir.join(&fname);
            if let Ok(meta) = std::fs::metadata(&candidate)
                && meta.len() == remote_size
                && let Ok((sha, _)) = sha256_file(&candidate)
                && sha == target_sha
            {
                let crel = match dir {
                    Some(d) => format!("{d}/{fname}"),
                    None => fname,
                };
                return Ok(crel);
            }
        }
    }
    let hash8 = &target_sha[..8];
    let mut attempt = 0usize;
    loop {
        let tag = if attempt == 0 {
            format!(".conflict-{hash8}")
        } else {
            format!(".conflict-{hash8}-{}", attempt + 1)
        };
        let cname = match ext {
            Some(e) => format!("{stem}{tag}.{e}"),
            None => format!("{stem}{tag}"),
        };
        let crel = match dir {
            Some(d) => format!("{d}/{cname}"),
            None => cname,
        };
        let full = rel_to_path(root, &crel)?;
        if !full.exists() {
            commit_temp_file_timed(root, &crel, remote_tmp, None, false)?;
            return Ok(crel);
        }
        attempt += 1;
    }
}

fn etag_matches(a: &str, b: &str) -> bool {
    let (na, nb) = (normalize_etag(a), normalize_etag(b));
    !na.is_empty() && !nb.is_empty() && na == nb
}

pub(crate) fn normalize_etag(raw: &str) -> String {
    let s = raw.trim();
    let s = s.strip_prefix("W/").or_else(|| s.strip_prefix("w/")).unwrap_or(s).trim();
    s.trim_matches('"').to_string()
}

pub(crate) struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileGuard {
    pub(crate) fn in_dir(dir: &Path, tag: &str) -> Result<Self, String> {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("create temp dir {}: {e}", dir.display()))?;
        let name = format!(".omn-sync-{tag}-{}.tmp", uuid::Uuid::new_v4());
        Ok(Self { path: dir.join(name), armed: true })
    }

    pub(crate) fn from_existing(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn disarm(mut self) -> PathBuf {
        self.armed = false;
        self.path.clone()
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    hex_lower(&Sha256::digest(data))
}

pub(crate) fn sha256_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hex_lower(&hasher.finalize()), total))
}

fn sha256_file_cancellable(path: &Path, cancel: Option<&AtomicBool>) -> Result<Option<(String, u64)>, SyncError> {
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(SyncError::Local(format!("read local file {}: {e}", path.display()))),
    };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        check_cancelled(cancel)?;
        let n = file
            .read(&mut buf)
            .map_err(|e| SyncError::Local(format!("read local file {}: {e}", path.display())))?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok(Some((hex_lower(&hasher.finalize()), total)))
}

pub(crate) fn sha1_hex(data: &[u8]) -> String {
    hex_lower(&sha1_smol::Sha1::from(data).digest().bytes())
}

pub(crate) fn sha1_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha1_smol::Sha1::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hex_lower(&hasher.digest().bytes()), total))
}

pub(crate) fn is_hex_len(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

struct Md5Hasher {
    a0: u32,
    b0: u32,
    c0: u32,
    d0: u32,
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Md5Hasher {
    fn new() -> Self {
        Self {
            a0: 0x6745_2301,
            b0: 0xefcd_ab89,
            c0: 0x98ba_dcfe,
            d0: 0x1032_5476,
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        const S: [u32; 64] = [
            7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
            5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20,
            4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
            6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
        ];
        const K: [u32; 64] = [
            0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
            0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
            0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
            0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
            0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
            0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
            0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
            0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
        ];
        let mut m = [0u32; 16];
        for (i, w) in block.as_chunks::<4>().0.iter().enumerate() {
            m[i] = u32::from_le_bytes(*w);
        }
        let (mut a, mut b, mut c, mut d) = (self.a0, self.b0, self.c0, self.d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        self.a0 = self.a0.wrapping_add(a);
        self.b0 = self.b0.wrapping_add(b);
        self.c0 = self.c0.wrapping_add(c);
        self.d0 = self.d0.wrapping_add(d);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = need.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        let (chunks, rem) = data.as_chunks::<64>();
        for block in chunks {
            self.compress(block);
        }
        if !rem.is_empty() {
            self.buf[..rem.len()].copy_from_slice(rem);
            self.buf_len = rem.len();
        }
    }

    fn finalize(mut self) -> [u8; 16] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_le_bytes());
        let block = self.buf;
        self.compress(&block);
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&self.a0.to_le_bytes());
        out[4..8].copy_from_slice(&self.b0.to_le_bytes());
        out[8..12].copy_from_slice(&self.c0.to_le_bytes());
        out[12..16].copy_from_slice(&self.d0.to_le_bytes());
        out
    }
}

pub(crate) fn md5_bytes(data: &[u8]) -> [u8; 16] {
    let mut h = Md5Hasher::new();
    h.update(data);
    h.finalize()
}

pub(crate) fn md5_hex(data: &[u8]) -> String {
    hex_lower(&md5_bytes(data))
}

pub(crate) fn md5_file(path: &Path) -> std::io::Result<(String, [u8; 16], u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Md5Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    let raw = hasher.finalize();
    Ok((hex_lower(&raw), raw, total))
}

pub(crate) fn sha256_and_md5_file_range(path: &Path, offset: u64, len: u64) -> std::io::Result<(String, String, [u8; 16])> {
    let mut file = std::fs::File::open(path)?;
    if offset > 0 {
        file.seek(SeekFrom::Start(offset))?;
    }
    let mut sha = Sha256::new();
    let mut md5 = Md5Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let max = (buf.len() as u64).min(remaining) as usize;
        let n = file.read(&mut buf[..max])?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "local file truncated while hashing upload slice",
            ));
        }
        sha.update(&buf[..n]);
        md5.update(&buf[..n]);
        remaining -= n as u64;
    }
    let md5_raw = md5.finalize();
    Ok((hex_lower(&sha.finalize()), hex_lower(&md5_raw), md5_raw))
}

pub(crate) fn dropbox_content_hash(data: &[u8]) -> String {
    const BLOCK: usize = 4 * 1024 * 1024;
    let mut overall = Sha256::new();
    for chunk in data.chunks(BLOCK) {
        overall.update(Sha256::digest(chunk));
    }
    hex_lower(&overall.finalize())
}

pub(crate) fn dropbox_content_hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    const BLOCK: usize = 4 * 1024 * 1024;
    let mut file = std::fs::File::open(path)?;
    let mut overall = Sha256::new();
    let mut block_hasher = Sha256::new();
    let mut block_len = 0usize;
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        total += n as u64;
        let mut slice = &buf[..n];
        while !slice.is_empty() {
            let take = (BLOCK - block_len).min(slice.len());
            block_hasher.update(&slice[..take]);
            block_len += take;
            slice = &slice[take..];
            if block_len == BLOCK {
                let done = std::mem::replace(&mut block_hasher, Sha256::new());
                overall.update(done.finalize());
                block_len = 0;
            }
        }
    }
    if block_len > 0 {
        overall.update(block_hasher.finalize());
    }
    Ok((hex_lower(&overall.finalize()), total))
}

pub(crate) fn s3_multipart_etag_file(path: &Path, part_size: u64) -> std::io::Result<(String, u32)> {
    let mut file = std::fs::File::open(path)?;
    let mut overall = Md5Hasher::new();
    let mut part = Md5Hasher::new();
    let mut part_written = 0u64;
    let mut part_count = 0u32;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        let mut slice = &buf[..n];
        while !slice.is_empty() {
            let take = ((part_size - part_written) as usize).min(slice.len());
            part.update(&slice[..take]);
            part_written += take as u64;
            slice = &slice[take..];
            if part_written == part_size {
                let done = std::mem::replace(&mut part, Md5Hasher::new());
                overall.update(&done.finalize());
                part_count += 1;
                part_written = 0;
            }
        }
    }
    if part_written > 0 || part_count == 0 {
        overall.update(&part.finalize());
        part_count += 1;
    }
    Ok((format!("{}-{part_count}", hex_lower(&overall.finalize())), part_count))
}

pub(crate) fn quickxorhash_bytes(data: &[u8]) -> String {
    let mut acc = [0u8; 20];
    let mut shift = 0usize;
    for &b in data {
        let byte_idx = shift / 8;
        let bit_off = shift % 8;
        acc[byte_idx] ^= b << bit_off;
        if bit_off > 0 {
            acc[(byte_idx + 1) % 20] ^= b >> (8 - bit_off);
        }
        shift = (shift + 11) % 160;
    }
    let len_bytes = (data.len() as u64).to_le_bytes();
    for i in 0..8 {
        acc[12 + i] ^= len_bytes[i];
    }
    base64::engine::general_purpose::STANDARD.encode(acc)
}

pub(crate) fn quickxorhash_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut acc = [0u8; 20];
    let mut shift = 0usize;
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        total += n as u64;
        for &b in &buf[..n] {
            let byte_idx = shift / 8;
            let bit_off = shift % 8;
            acc[byte_idx] ^= b << bit_off;
            if bit_off > 0 {
                acc[(byte_idx + 1) % 20] ^= b >> (8 - bit_off);
            }
            shift = (shift + 11) % 160;
        }
    }
    let len_bytes = total.to_le_bytes();
    for i in 0..8 {
        acc[12 + i] ^= len_bytes[i];
    }
    Ok((base64::engine::general_purpose::STANDARD.encode(acc), total))
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn utc_parts(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let clamped = secs.min((i64::MAX - 86_400) as u64);
    let shifted = (clamped as i64).wrapping_sub(crate::time::local_offset()) as u64;
    let (y, m, d, h, mi) = crate::time::civil(shifted);
    (y, m, d, h, mi, (clamped % 60) as u32)
}

pub(crate) fn encode_uri_segment(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

pub(crate) fn encode_uri_path(path: &str) -> String {
    path.split('/').map(encode_uri_segment).collect::<Vec<_>>().join("/")
}

pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(hi), Some(lo)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn parse_url_origin(raw: &str) -> Result<(String, String, String), String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("URL must not be empty".to_string());
    }
    if s.chars().any(char::is_whitespace) {
        return Err("URL must not contain whitespace".to_string());
    }
    let Some((scheme_raw, rest)) = s.split_once("://") else {
        return Err("URL must start with http:// or https://".to_string());
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!("unsupported URL scheme: {scheme}"));
    }
    if rest.contains('?') || rest.contains('#') {
        return Err("URL must not contain query or fragment".to_string());
    }
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.starts_with(':') || authority.ends_with(':') {
        return Err("URL has an invalid host".to_string());
    }
    let host_part = extract_host_from_authority(authority);
    if host_part.is_empty() {
        return Err("URL host must not be empty".to_string());
    }
    Ok((scheme, authority.to_string(), path.trim_end_matches('/').to_string()))
}

pub(crate) fn format_rfc3339_ms(ms: u64) -> String {
    let secs = ms / 1000;
    let sub = ms % 1000;
    let (y, m, d, h, mi, s) = utc_parts(secs);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{sub:03}Z")
}

pub(crate) fn format_rfc3339_secs(secs: u64) -> String {
    let (y, m, d, h, mi, s) = utc_parts(secs);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

pub(crate) fn parse_rfc3339_ms(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.len() < 19 { return None; }
    let (date, rest) = s.split_once(['T', 't', ' '])?;
    let mut dp = date.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: u32 = dp.next()?.parse().ok()?;
    let d: u32 = dp.next()?.parse().ok()?;
    if dp.next().is_some() || !(1..=12).contains(&m) || d == 0 || d > crate::time::days_in_month(y, m) {
        return None;
    }
    let tz_pos = rest.find(['Z', 'z', '+', '-'])?;
    let (time_part, tz_part) = (&rest[..tz_pos], &rest[tz_pos..]);
    let (hms, frac) = match time_part.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (time_part, None),
    };
    let mut tp = hms.split(':');
    let h: u32 = tp.next()?.parse().ok()?;
    let mi: u32 = tp.next()?.parse().ok()?;
    let sec: u32 = tp.next()?.parse().ok()?;
    if tp.next().is_some() || h > 23 || mi > 59 || sec > 60 { return None; }
    let sub_ms: u64 = match frac {
        None => 0,
        Some(f) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) { return None; }
            let mut val = 0u64;
            for (i, b) in f.bytes().take(3).enumerate() {
                let mult = match i { 0 => 100, 1 => 10, _ => 1 };
                val += u64::from(b - b'0') * mult;
            }
            val
        }
    };
    let tz_off: i64 = if tz_part.eq_ignore_ascii_case("Z") {
        0
    } else {
        let sign = match tz_part.as_bytes().first().copied()? {
            b'+' => 1i64,
            b'-' => -1i64,
            _ => return None,
        };
        let z = &tz_part[1..];
        let (zh, zm): (u32, u32) = match z.split_once(':') {
            Some((a, b)) if a.len() == 2 && b.len() == 2 => (a.parse().ok()?, b.parse().ok()?),
            None if z.len() == 4 => (z[..2].parse().ok()?, z[2..].parse().ok()?),
            _ => return None,
        };
        if zh > 14 || zm > 59 { return None; }
        sign * (i64::from(zh) * 3600 + i64::from(zm) * 60)
    };
    let sec_clamped = sec.min(59);
    let epoch = crate::time::days_from_civil(y, m, d) * 86_400
        + i64::from(h) * 3600
        + i64::from(mi) * 60
        + i64::from(sec_clamped)
        - tz_off;
    let secs = u64::try_from(epoch).ok()?;
    Some(secs.saturating_mul(1000).saturating_add(sub_ms))
}

pub(crate) fn parse_http_date_ms(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() { return None; }
    let body = s.split_once(',').map_or(s, |(_, r)| r.trim());
    let parts: Vec<&str> = body.split_whitespace().collect();
    if parts.len() < 5 {
        return parse_rfc3339_ms(s);
    }
    let d: u32 = parts[0].parse().ok()?;
    let m: u32 = match parts[1].to_ascii_lowercase().as_str() {
        "jan" => 1, "feb" => 2, "mar" => 3, "apr" => 4,
        "may" => 5, "jun" => 6, "jul" => 7, "aug" => 8,
        "sep" => 9, "oct" => 10, "nov" => 11, "dec" => 12,
        _ => return None,
    };
    let y: i64 = parts[2].parse().ok()?;
    if d == 0 || d > crate::time::days_in_month(y, m) { return None; }
    let mut tp = parts[3].split(':');
    let h: u32 = tp.next()?.parse().ok()?;
    let mi: u32 = tp.next()?.parse().ok()?;
    let sec: u32 = tp.next()?.parse().ok()?;
    if tp.next().is_some() || h > 23 || mi > 59 || sec > 60 { return None; }
    let epoch = crate::time::days_from_civil(y, m, d) * 86_400
        + i64::from(h) * 3600
        + i64::from(mi) * 60
        + i64::from(sec.min(59));
    let secs = u64::try_from(epoch).ok()?;
    Some(secs.saturating_mul(1000))
}

pub(crate) fn json_escape_ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for ch in json.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

pub(crate) fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", encode_uri_segment(k), encode_uri_segment(v)))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TmpDir(PathBuf);
    impl TmpDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("omn-sync-{tag}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path { &self.0 }
        fn write(&self, rel: &str, bytes: &[u8]) {
            let full = self.0.join(rel);
            if let Some(d) = full.parent() { std::fs::create_dir_all(d).unwrap(); }
            std::fs::write(full, bytes).unwrap();
        }
    }
    impl Drop for TmpDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[derive(Clone, Default)]
    struct TestRemote {
        files: Arc<Mutex<BTreeMap<String, (Vec<u8>, Option<u64>, u64)>>>,
        ver: Arc<Mutex<u64>>,
        fail_list: Arc<Mutex<Option<String>>>,
        head_calls: Arc<Mutex<usize>>,
    }

    impl TestRemote {
        fn insert(&self, key: &str, bytes: &[u8], mtime_ms: Option<u64>) {
            let mut v = self.ver.lock().unwrap();
            *v += 1;
            self.files.lock().unwrap().insert(key.into(), (bytes.to_vec(), mtime_ms, *v));
        }
        fn remove(&self, key: &str) { self.files.lock().unwrap().remove(key); }
        fn read(&self, key: &str) -> Option<Vec<u8>> { self.files.lock().unwrap().get(key).map(|(b, _, _)| b.clone()) }
        fn mtime(&self, key: &str) -> Option<u64> { self.files.lock().unwrap().get(key).and_then(|(_, m, _)| *m) }
    }

    impl RemoteBackend for TestRemote {
        fn test_connection(&self) -> Result<(), String> { Ok(()) }
        fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
            if let Some(err) = self.fail_list.lock().unwrap().clone() { return Err(err); }
            Ok(self.files.lock().unwrap().iter().map(|(k, (b, m, v))| RemoteObject {
                key: k.clone(), etag: format!("e-{v}"), size: b.len() as u64, mtime_ms: *m,
            }).collect())
        }
        fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
            self.files.lock().unwrap().get(rel).map(|(b, _, _)| b.clone()).ok_or_else(|| format!("missing {rel}"))
        }
        fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> { self.put_object_with_mtime(rel, bytes, None) }
        fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
            let mut v = self.ver.lock().unwrap();
            *v += 1;
            self.files.lock().unwrap().insert(rel.into(), (bytes.to_vec(), mtime_ms, *v));
            Ok(Some(format!("e-{v}")))
        }
        fn delete_object(&self, rel: &str) -> Result<(), String> { self.files.lock().unwrap().remove(rel); Ok(()) }
        fn head_mtime(&self, rel: &str) -> Result<Option<u64>, String> {
            *self.head_calls.lock().unwrap() += 1;
            Ok(self.files.lock().unwrap().get(rel).and_then(|(_, m, _)| *m))
        }
    }

    #[test]
    fn codec_dates_uri_and_path_safety_invariants() {
        assert_eq!(utc_parts(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc_parts(1_709_251_199), (2024, 2, 29, 23, 59, 59));
        let ms = 1_765_897_200_456u64;
        assert_eq!(parse_rfc3339_ms(&format_rfc3339_ms(ms)), Some(ms));
        assert_eq!(format_rfc3339_secs(1_369_353_600), "2013-05-24T00:00:00Z");
        assert_eq!(parse_rfc3339_ms("2026-12-16T23:00:00+08:00"), parse_rfc3339_ms("2026-12-16T15:00:00Z"));
        assert_eq!(parse_http_date_ms("Wed, 16 Dec 2026 15:00:00 GMT"), parse_rfc3339_ms("2026-12-16T15:00:00Z"));

        let raw = "文件夹/会议 纪要+100%#a.md";
        assert_eq!(percent_decode(&encode_uri_path(raw)), raw);
        let esc = json_escape_ascii(r#"{"path":"/笔记/📝.md"}"#);
        assert!(esc.is_ascii() && serde_json::from_str::<serde_json::Value>(&esc).unwrap()["path"] == "/笔记/📝.md");
        assert_eq!(form_encode(&[("grant_type", "refresh_token"), ("scope", "a b")]), "grant_type=refresh_token&scope=a%20b");

        for ok in ["notes/hello.md", "中文/笔记.xml", ".ohmynote/meta/doc.json"] {
            assert!(is_syncable_rel_with(ok, true), "should sync {ok}");
        }
        for skip in [
            ".ohmynote/local/state.json", ".ohmynote/cache/index.bin", ".ohmynote/storage-sync-state.json",
            ".ohmynote/storage-sync.json", ".git/HEAD", "sub/.DS_Store", "Thumbs.db", "notes/a.tmp",
            "notes/a.lock", ".ohmynote/meta/doc.json.bak", "tables/db.sqlite-wal", "tables/db.sqlite-shm",
            "../escape.md", CRYPT_HEADER_KEY,
        ] {
            assert!(!is_syncable_rel_with(skip, true), "must skip {skip}");
        }
        assert!(should_skip_dir_with("_drafts", false) && !should_skip_dir_with("_drafts", true));
        assert!(should_skip_dir_with(".assets/thumbs", true) && should_skip_dir_with(".git/objects", true));
    }

    #[test]
    fn secrets_isolation_and_config_v1_v2_migration_never_leak_plaintext() {
        let tmp = TmpDir::new("sec-mig");
        let secrets = SecretStore::file_only(tmp.path().join("secrets.json"));
        let tok = OAuthTokenSet { access_token: "at".into(), refresh_token: "rt".into(), expires_at: 2000, token_type: "Bearer".into(), scope: "drive".into() };
        assert!(!tok.is_expired(1900, 60) && tok.is_expired(1950, 60));
        secrets.set_oauth_tokens("b1", &tok).unwrap();
        assert_eq!(secrets.get_oauth_tokens("b1").unwrap(), Some(tok));
        secrets.delete_backend("b1").unwrap();
        assert_eq!(secrets.get_oauth_tokens("b1").unwrap(), None);

        let v1_path = tmp.path().join("v1.json");
        StorageSyncConfig {
            provider: StorageProvider::S3,
            s3: S3Config { endpoint: "https://s3.example.com".into(), bucket: "notes".into(), region: "us-east-1".into(), prefix: "v".into(), access_key: "AK_OLD".into(), secret_key: "SK_OLD".into(), path_style: true },
            webdav: WebDavConfig { url: "https://dav.example.com/dav".into(), remote_path: "OhMyNotes".into(), username: "alice".into(), password: "PW_OLD".into() },
            auto_sync_mins: 15,
            vault_path: tmp.path().display().to_string(),
        }.save_to(&v1_path).unwrap();
        let migrated = MultiSyncConfig::load_from(&v1_path, &secrets);
        assert_eq!((migrated.version, migrated.settings.auto_sync_mins, migrated.profiles.len()), (MULTI_CONFIG_VERSION, 15, 2));
        migrated.save_to(&v1_path, &secrets).unwrap();
        let disk = std::fs::read_to_string(&v1_path).unwrap();
        assert!(!disk.contains("SK_OLD") && !disk.contains("PW_OLD") && !disk.contains("AK_OLD"));
        assert_eq!(MultiSyncConfig::load_from(&v1_path, &secrets), migrated);

        let v2_path = tmp.path().join("v2.json");
        let s2 = SecretStore::memory();
        s2.set("p-enabled", SECRET_ENCRYPTION_PASSPHRASE, "LEGACY_PASS_42").unwrap();
        std::fs::write(&v2_path, serde_json::json!({
            "version": 2, "vault_path": tmp.path().display().to_string(), "show_status_bar": false,
            "profiles": [
                { "id": "p-off", "name": "Off", "enabled": false, "backend": { "type": "web_dav", "url": "https://dav.example.com/dav" }, "direction": "incremental_pull_only" },
                { "id": "p-enabled", "name": "On", "enabled": true, "backend": { "type": "s3", "endpoint": "https://s3.example.com", "bucket": "b" }, "direction": "incremental_push_only", "conflict": "keep_newer", "encryption": { "mode": "omn_e2ee", "encrypt_filenames": false }, "protect_modify_percentage": 35, "auto_sync_mins": 30, "sync_on_save": true, "sync_on_save_delay_secs": 10 }
            ]
        }).to_string()).unwrap();
        let m2 = MultiSyncConfig::load_from(&v2_path, &s2);
        assert_eq!((m2.settings.show_status_bar, m2.settings.direction, m2.settings.conflict, m2.settings.protect_modify_percentage), (false, SyncDirection::IncrementalPushOnly, ConflictStrategy::KeepNewer, 35));
        assert_eq!(s2.get_global_passphrase().unwrap().as_deref(), Some("LEGACY_PASS_42"));
        s2.delete_backend("p-enabled").unwrap();
        assert_eq!(s2.get_global_passphrase().unwrap().as_deref(), Some("LEGACY_PASS_42"));
    }

    #[test]
    fn partial_state_saved_when_refresh_missing_fails_after_upload() {
        struct FailSecondList { lists: AtomicUsize, uploaded: Mutex<Vec<String>> }
        impl RemoteBackend for FailSecondList {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
                if self.lists.fetch_add(1, Ordering::SeqCst) == 0 { Ok(Vec::new()) } else { Err("transient refresh error".into()) }
            }
            fn get_object(&self, _: &str) -> Result<Vec<u8>, String> { Err("not found".into()) }
            fn put_object(&self, rel: &str, _: &[u8]) -> Result<Option<String>, String> { self.uploaded.lock().unwrap().push(rel.into()); Ok(None) }
            fn delete_object(&self, _: &str) -> Result<(), String> { Ok(()) }
        }
        let (tmp, st) = (TmpDir::new("partial"), TmpDir::new("partial-st"));
        tmp.write("note.md", b"hello partial state");
        let backend = FailSecondList { lists: AtomicUsize::new(0), uploaded: Mutex::new(Vec::new()) };
        let profile = SyncProfile::new("p", BackendConfig::default());
        let settings = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };
        let err = sync_profile_with_backend(tmp.path(), st.path(), &profile, &settings, &backend, false).unwrap_err();
        assert!(err.to_string().contains("transient refresh error"), "{err}");
        let entry = load_backend_state(st.path(), tmp.path(), &profile.id).files.remove("note.md").expect("partial state must persist");
        assert_eq!(entry.local_sha256, sha256_hex(b"hello partial state"));
    }

    #[test]
    fn conflict_retry_is_idempotent_preserves_prev_state_and_noop_skips_state_write() {
        #[derive(Clone, Default)]
        struct FaultPutRemote {
            inner: TestRemote,
            fail_key: Arc<Mutex<Option<String>>>,
        }
        impl RemoteBackend for FaultPutRemote {
            fn test_connection(&self) -> Result<(), String> { self.inner.test_connection() }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel) }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.put_object_with_mtime(rel, bytes, None)
            }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                if self.fail_key.lock().unwrap().as_deref() == Some(rel) {
                    return Err(format!("injected fail on {rel}"));
                }
                self.inner.put_object_with_mtime(rel, bytes, mtime_ms)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
            fn head_mtime(&self, rel: &str) -> Result<Option<u64>, String> { self.inner.head_mtime(rel) }
        }

        let (va, sa) = (TmpDir::new("c208-v"), TmpDir::new("c208-s"));
        let remote = FaultPutRemote::default();
        let profile = SyncProfile { id: "p-idemp".into(), name: "P".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { conflict: ConflictStrategy::KeepBoth, protect_modify_percentage: 100, accurate_mtime: false, ..Default::default() };

        va.write("doc.md", b"base");
        sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        let state_file = backend_state_path(sa.path(), &profile.id);
        let old_ms = 1_700_000_000_000u64;
        crate::vfs::set_modified_ms(&state_file, old_ms).unwrap();
        let noop = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(noop.summary.unchanged, 1);
        assert_eq!(crate::vfs::modified_ms(&state_file).unwrap() / 1000, old_ms / 1000);

        let base_state = load_backend_state(sa.path(), va.path(), &profile.id);
        let base_entry = base_state.files.get("doc.md").cloned().unwrap();
        let prev_success_at = base_state.last_success_at;
        va.write("doc.md", b"local edit");
        remote.inner.insert("doc.md", b"remote edit", None);
        *remote.fail_key.lock().unwrap() = Some("doc.md".into());

        let r1 = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false);
        assert!(matches!(r1, Err(SyncError::Backend(ref m)) if m.contains("injected fail on doc.md")), "got {r1:?}");
        let st1 = load_backend_state(sa.path(), va.path(), &profile.id);
        assert_eq!(st1.files.get("doc.md"), Some(&base_entry));
        assert!(st1.last_error.is_some());
        assert_eq!(st1.last_success_at, prev_success_at);

        let r2 = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false);
        assert!(matches!(r2, Err(SyncError::Backend(ref m)) if m.contains("injected fail on doc.md")), "got {r2:?}");
        let conflicts: Vec<String> = std::fs::read_dir(va.path())
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.starts_with("doc.conflict-") && n.ends_with(".md"))
            .collect();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0], format!("doc.conflict-{}.md", &sha256_hex(b"remote edit")[..8]));

        *remote.fail_key.lock().unwrap() = None;
        let r3 = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(r3.summary.conflicts, 1);
        assert_eq!(remote.inner.read("doc.md").as_deref(), Some(b"local edit".as_slice()));
        assert!(load_backend_state(sa.path(), va.path(), &profile.id).last_error.is_none());
        let conflicts_after: Vec<String> = std::fs::read_dir(va.path())
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.starts_with("doc.conflict-") && n.ends_with(".md"))
            .collect();
        assert_eq!(conflicts_after.len(), 1);
    }

    #[test]
    fn sync_lock_serializes_concurrent_runs_on_same_state_root() {
        let state = TmpDir::new("lock-st");
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..4 {
                let st = state.path();
                let (a, m) = (active.clone(), max_active.clone());
                s.spawn(move || {
                    let _g = SyncLockGuard::acquire(st).unwrap();
                    let cur = a.fetch_add(1, Ordering::SeqCst) + 1;
                    m.fetch_max(cur, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    a.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert_eq!(max_active.load(Ordering::SeqCst), 1);
        assert!(state.path().join("storage-sync.lock").is_file());
    }

    #[test]
    fn underscore_exclusion_accurate_mtime_and_all_sync_directions() {
        let (va, vb, sa, sb) = (TmpDir::new("u-a"), TmpDir::new("u-b"), TmpDir::new("u-sa"), TmpDir::new("u-sb"));
        let remote = TestRemote::default();
        va.write("dated.md", b"content");
        va.write("_drafts/wip.md", b"secret");
        va.write(".assets/thumbs/t.png", b"thumb");
        let fixed_ms = 1_700_000_000_000u64;
        crate::vfs::set_modified_ms(&va.path().join("dated.md"), fixed_ms).unwrap();

        let profile = SyncProfile::new("m", BackendConfig::default());
        let mut settings = GlobalSyncSettings { sync_underscore_items: false, accurate_mtime: true, protect_modify_percentage: 100, ..Default::default() };
        let out = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!((out.summary.uploaded, remote.mtime("dated.md")), (1, Some(fixed_ms)));
        assert!(remote.read("_drafts/wip.md").is_none() && remote.read(".assets/thumbs/t.png").is_none());

        remote.insert("_remote_only.md", b"r", None);
        let out2 = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!((out2.summary.downloaded, out2.summary.deleted_remote), (0, 0));
        assert!(remote.read("_remote_only.md").is_some() && va.path().join("_drafts/wip.md").exists());

        sync_profile_with_backend(vb.path(), sb.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(crate::vfs::modified_ms(&vb.path().join("dated.md")).unwrap() / 1000, fixed_ms / 1000);

        let (dv, ds) = (TmpDir::new("dir-v"), TmpDir::new("dir-s"));
        let dr = TestRemote::default();
        dv.write("local.md", b"local");
        dr.insert("remote.md", b"remote", None);
        settings.sync_underscore_items = true;
        settings.direction = SyncDirection::IncrementalPushOnly;
        let p_push = SyncProfile::new("p1", BackendConfig::default());
        assert_eq!(sync_profile_with_backend(dv.path(), ds.path(), &p_push, &settings, &dr, false).unwrap().summary.uploaded, 1);
        assert!(!dv.path().join("remote.md").exists() && dr.read("remote.md").is_some());

        settings.direction = SyncDirection::IncrementalPushAndDelete;
        assert_eq!(sync_profile_with_backend(dv.path(), ds.path(), &SyncProfile::new("p2", BackendConfig::default()), &settings, &dr, false).unwrap().summary.deleted_remote, 1);
        assert!(dr.read("remote.md").is_none());

        dr.insert("cloud.md", b"cloud", None);
        settings.direction = SyncDirection::IncrementalPullOnly;
        assert_eq!(sync_profile_with_backend(dv.path(), ds.path(), &SyncProfile::new("p3", BackendConfig::default()), &settings, &dr, false).unwrap().summary.downloaded, 1);
        assert!(dv.path().join("local.md").exists() && dv.path().join("cloud.md").exists());

        dv.write("extra.md", b"extra");
        settings.direction = SyncDirection::IncrementalPullAndDelete;
        assert_eq!(sync_profile_with_backend(dv.path(), ds.path(), &SyncProfile::new("p4", BackendConfig::default()), &settings, &dr, false).unwrap().summary.deleted_local, 1);
        assert!(!dv.path().join("extra.md").exists());
    }

    #[test]
    fn conflict_strategies_and_protect_modify_percentage_guard() {
        let (va, vb, sa, sb) = (TmpDir::new("c-a"), TmpDir::new("c-b"), TmpDir::new("c-sa"), TmpDir::new("c-sb"));
        let remote = TestRemote::default();
        let base_md = "# Title\n\nFirst paragraph.\n\nMiddle paragraph.\n\nLast paragraph.\n";
        va.write("doc.md", base_md.as_bytes());
        let profile = SyncProfile::new("c", BackendConfig::default());
        let mut settings = GlobalSyncSettings { conflict: ConflictStrategy::SmartMerge, protect_modify_percentage: 100, ..Default::default() };

        sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        sync_profile_with_backend(vb.path(), sb.path(), &profile, &settings, &remote, false).unwrap();
        va.write("doc.md", base_md.replace("First paragraph.", "Edited A.").as_bytes());
        vb.write("doc.md", base_md.replace("Last paragraph.", "Edited B.").as_bytes());
        sync_profile_with_backend(vb.path(), sb.path(), &profile, &settings, &remote, false).unwrap();
        let merged = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!((merged.merged, merged.summary.conflicts), (1, 0));
        let txt = std::fs::read_to_string(va.path().join("doc.md")).unwrap();
        assert!(txt.contains("Edited A.") && txt.contains("Edited B.") && remote.read("doc.md").unwrap() == txt.as_bytes());

        settings.conflict = ConflictStrategy::KeepNewer;
        va.write("ts.md", b"old local");
        crate::vfs::set_modified_ms(&va.path().join("ts.md"), 1_700_000_000_000).unwrap();
        remote.insert("ts.md", b"new remote", Some(1_700_000_100_000));
        *remote.head_calls.lock().unwrap() = 0;
        assert_eq!(sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap().summary.downloaded, 1);
        assert_eq!((*remote.head_calls.lock().unwrap(), std::fs::read(va.path().join("ts.md")).unwrap()), (1, b"new remote".to_vec()));

        settings.conflict = ConflictStrategy::KeepLarger;
        va.write("sz.md", b"much longer local");
        remote.insert("sz.md", b"tiny", None);
        sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(remote.read("sz.md").unwrap(), b"much longer local");

        settings.conflict = ConflictStrategy::KeepLocal;
        va.write("kl.md", b"mine");
        remote.insert("kl.md", b"theirs", None);
        sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(remote.read("kl.md").unwrap(), b"mine");

        settings.conflict = ConflictStrategy::KeepRemote;
        va.write("kr.md", b"mine");
        remote.insert("kr.md", b"theirs", None);
        sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(std::fs::read(va.path().join("kr.md")).unwrap(), b"theirs");

        let (pv, ps) = (TmpDir::new("prot-v"), TmpDir::new("prot-s"));
        let pr = TestRemote::default();
        for i in 0..12 { pv.write(&format!("n{i}.md"), format!("note {i}").as_bytes()); }
        let p_guard = SyncProfile::new("guard", BackendConfig::default());
        let gs = GlobalSyncSettings { protect_modify_percentage: 50, ..Default::default() };
        assert_eq!(sync_profile_with_backend(pv.path(), ps.path(), &p_guard, &gs, &pr, false).unwrap().summary.uploaded, 12);
        for i in 0..8 { pr.remove(&format!("n{i}.md")); }
        assert!(matches!(
            sync_profile_with_backend(pv.path(), ps.path(), &p_guard, &gs, &pr, false),
            Err(SyncError::ProtectAborted { side: ProtectSide::Local, affected: 8, total: 12, percent: 66, threshold: 50, deletes: 8, .. })
        ));
        assert!(pv.path().join("n0.md").exists());
        assert_eq!(sync_profile_with_backend(pv.path(), ps.path(), &p_guard, &gs, &pr, true).unwrap().summary.deleted_local, 8);
        assert!(!pv.path().join("n0.md").exists() && pv.path().join("n11.md").exists());
    }

    #[test]
    fn multi_backend_isolates_failures_cascades_and_enforces_e2ee() {
        let (vault, state) = (TmpDir::new("m-v"), TmpDir::new("m-s"));
        vault.write("a.md", b"initial local");
        let (r1, r2, r3) = (TestRemote::default(), TestRemote::default(), TestRemote::default());
        r2.insert("from_b.md", b"plain from b", None);
        *r3.fail_list.lock().unwrap() = Some("network offline".into());
        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.path().display().to_string(),
            settings: GlobalSyncSettings { encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: true }, protect_modify_percentage: 100, ..Default::default() },
            profiles: vec![
                SyncProfile { id: "b-s3".into(), name: "S3".into(), enabled: true, backend: BackendConfig::default() },
                SyncProfile { id: "b-gd".into(), name: "GD".into(), enabled: true, backend: BackendConfig::GoogleDrive(Default::default()) },
                SyncProfile { id: "b-off".into(), name: "Off".into(), enabled: true, backend: BackendConfig::WebDav(Default::default()) },
            ],
        };
        let report = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |p| match p.id.as_str() {
            "b-s3" => Ok(Box::new(EncryptedBackend::with_params(r1.clone(), "vault-pw", true, crypt::KdfParams::fast_for_test()).map_err(SyncError::EncryptionMismatch)?)),
            "b-gd" => Ok(Box::new(r2.clone())),
            "b-off" => Ok(Box::new(r3.clone())),
            _ => Err(SyncError::ConfigInvalid("unknown".into())),
        });
        assert_eq!((report.passes, report.results.len()), (2, 3));
        assert!(report.results[0].outcome.is_ok() && report.results[1].outcome.is_ok() && report.results[2].outcome.is_err());
        assert_eq!(std::fs::read(vault.path().join("from_b.md")).unwrap(), b"plain from b");
        let reader = EncryptedBackend::with_params(r1.clone(), "vault-pw", true, crypt::KdfParams::fast_for_test()).unwrap();
        assert_eq!((reader.get_object("a.md").unwrap(), reader.get_object("from_b.md").unwrap()), (b"initial local".to_vec(), b"plain from b".to_vec()));
        assert!(r1.read("a.md").is_none());
    }

    #[test]
    fn partial_export_import_redaction_encryption_legacy_v1_and_gdrive_shared_drive_config() {
        let secrets = SecretStore::memory();
        secrets.set("p-s3", SECRET_S3_ACCESS_KEY, "AK_SECRET").unwrap();
        secrets.set("p-s3", SECRET_S3_SECRET_KEY, "SK_TOP_SECRET").unwrap();
        secrets.set_global_passphrase("E2EE_PASS").unwrap();
        secrets.set_oauth_tokens("p-gd", &OAuthTokenSet { access_token: "OAUTH_NEVER".into(), refresh_token: "REFRESH_NEVER".into(), expires_at: 9999, ..Default::default() }).unwrap();

        let shared_gd = GoogleDriveConfig { client_id: "gd-cid".into(), drive_id: "0ADrive123".into(), drive_name: "Wiki".into(), root_folder_id: "fld-sub".into(), folder_name: "Docs".into(), remote_path: "OhMyNotes".into(), ..Default::default() };
        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: String::new(),
            settings: GlobalSyncSettings { direction: SyncDirection::IncrementalPushOnly, conflict: ConflictStrategy::KeepNewer, encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: true }, protect_modify_percentage: 40, sync_on_save: true, sync_on_save_delay_secs: 10, show_status_bar: true, ..Default::default() },
            profiles: vec![
                SyncProfile { id: "p-s3".into(), name: "R2".into(), enabled: true, backend: BackendConfig::S3(S3Config { endpoint: "https://r2.example.com".into(), bucket: "notes".into(), region: "auto".into(), prefix: "omn".into(), access_key: "AK_SECRET".into(), secret_key: "SK_TOP_SECRET".into(), path_style: false }) },
                SyncProfile { id: "p-gd".into(), name: "Drive".into(), enabled: true, backend: BackendConfig::GoogleDrive(shared_gd) },
            ],
        };

        let redacted = export_partial_json(&cfg, &secrets, &ExportSelection::default()).unwrap();
        for forbidden in ["SK_TOP_SECRET", "AK_SECRET", "E2EE_PASS", "OAUTH_NEVER", "REFRESH_NEVER"] {
            assert!(!redacted.contains(forbidden), "leaked {forbidden}");
        }
        let with_sec = export_partial_json(&cfg, &secrets, &ExportSelection { include_secrets: true, ..Default::default() }).unwrap();
        assert!(with_sec.contains("SK_TOP_SECRET") && with_sec.contains("E2EE_PASS") && !with_sec.contains("OAUTH_NEVER") && !with_sec.contains("REFRESH_NEVER"));

        let uri = export_partial_uri(&cfg, &secrets, &ExportSelection { backend_ids: vec!["p-s3".into()], include_secrets: true, encrypt_bundle_passphrase: Some("pw-99".into()), ..Default::default() }).unwrap();
        assert!(parse_import_payload(&uri, None).is_err() && parse_import_payload(&uri, Some("wrong")).is_err());
        let pv = parse_import_payload(&uri, Some("pw-99")).unwrap();
        let pv_legacy_scheme = parse_import_payload(&uri.replacen("ohmynotes://", "ohmynote://", 1), Some("pw-99")).unwrap();
        assert!(pv.was_encrypted && pv.profiles[0].secrets.s3_secret_key == "SK_TOP_SECRET" && pv_legacy_scheme.profiles.len() == 1);

        let mut target = cfg.clone();
        target.settings.protect_modify_percentage = 80;
        let rep = apply_import(&mut target, &secrets, &parse_import_payload(&redacted, None).unwrap()).unwrap();
        assert!(rep.updated == 2 && rep.updated_global_settings && rep.preserved_secrets >= 3 && target.settings.protect_modify_percentage == 40);
        match &target.profiles[1].backend {
            BackendConfig::GoogleDrive(gd) => assert_eq!((gd.drive_id.as_str(), gd.drive_name.as_str(), gd.root_folder_id.as_str(), gd.folder_name.as_str()), ("0ADrive123", "Wiki", "fld-sub", "Docs")),
            other => panic!("expected GoogleDrive, got {other:?}"),
        }

        let legacy_v1 = serde_json::json!({
            "format": "ohmynote-sync-config", "version": 1, "exported_at": 100, "includes_secrets": true, "show_status_bar": false,
            "profiles": [{ "id": "p-l", "name": "Old", "enabled": true, "backend": { "type": "s3", "endpoint": "https://s3.example.com", "bucket": "b" }, "direction": "incremental_pull_only", "conflict": "keep_larger", "protect_modify_percentage": 25, "secrets": { "encryption_passphrase": "V1_PW" } }]
        });
        let dst_sec = SecretStore::memory();
        let mut dst_cfg = MultiSyncConfig::default();
        apply_import(&mut dst_cfg, &dst_sec, &parse_import_payload(&legacy_v1.to_string(), None).unwrap()).unwrap();
        assert_eq!((dst_cfg.settings.direction, dst_sec.get_global_passphrase().unwrap().as_deref()), (SyncDirection::IncrementalPullOnly, Some("V1_PW")));

        let legacy_gd: GoogleDriveConfig = serde_json::from_str(r#"{"client_id":"c","remote_path":"","use_app_data":false}"#).unwrap();
        assert_eq!((legacy_gd.is_shared_drive(), legacy_gd.has_explicit_folder(), legacy_gd.normalized_remote_path().as_str()), (false, false, "OhMyNotes"));
        let sd_root = GoogleDriveConfig { drive_id: "0AD".into(), ..Default::default() };
        assert_eq!((sd_root.is_shared_drive(), sd_root.normalized_remote_path().as_str()), (true, ""));
        let app_data = GoogleDriveConfig { use_app_data: true, drive_id: "0AD".into(), root_folder_id: "f1".into(), ..Default::default() };
        assert_eq!((app_data.effective_drive_id(), app_data.effective_root_folder_id(), app_data.normalized_remote_path().as_str()), (None, None, "OhMyNotes"));
        assert!(GoogleDriveConfig { drive_id: "bad/id".into(), ..Default::default() }.validate().is_err());
        assert!(GoogleDriveConfig { root_folder_id: "bad id".into(), ..Default::default() }.validate().is_err());
        assert!(matches!(classify_backend_error("HTTP 403 insufficientPermissions".into()), SyncError::AuthRequired(_)));
    }

    #[test]
    fn md5_sha1_and_dropbox_content_hash_match_spec_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
        assert_eq!(md5_hex(b"abcdefghijklmnopqrstuvwxyz"), "c3fcd3d76192e4007dfb496cca67e13b");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            dropbox_content_hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let sample = b"hello dropbox content hash";
        let expected_single = sha256_hex(&Sha256::digest(sample));
        assert_eq!(dropbox_content_hash(sample), expected_single);
        let big = vec![b'a'; 4 * 1024 * 1024 + 17];
        let mut concat = Vec::with_capacity(64);
        concat.extend_from_slice(&Sha256::digest(&big[..4 * 1024 * 1024]));
        concat.extend_from_slice(&Sha256::digest(&big[4 * 1024 * 1024..]));
        assert_eq!(dropbox_content_hash(&big), sha256_hex(&concat));
    }

    #[test]
    fn interrupted_upload_recovery_avoids_false_conflicts_and_protect_abort() {
        #[derive(Clone, Default)]
        struct HashAwareRemote {
            inner: TestRemote,
            get_calls: Arc<AtomicUsize>,
            use_md5_match: bool,
        }
        impl RemoteBackend for HashAwareRemote {
            fn test_connection(&self) -> Result<(), String> { self.inner.test_connection() }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
                Ok(self
                    .inner
                    .files
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(k, (b, m, v))| RemoteObject {
                        key: k.clone(),
                        etag: if self.use_md5_match { md5_hex(b) } else { format!("opaque-{v}") },
                        size: b.len() as u64,
                        mtime_ms: *m,
                    })
                    .collect())
            }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
                self.get_calls.fetch_add(1, Ordering::SeqCst);
                self.inner.get_object(rel)
            }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.put_object_with_mtime(rel, bytes, None)
            }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                let res = self.inner.put_object_with_mtime(rel, bytes, mtime_ms)?;
                if self.use_md5_match {
                    Ok(Some(md5_hex(bytes)))
                } else {
                    Ok(res)
                }
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
            fn remote_content_matches(&self, remote: &RemoteObject, local_bytes: &[u8], _local_sha256: &str) -> Option<bool> {
                if self.use_md5_match && is_hex_len(&remote.etag, 32) {
                    Some(remote.etag.eq_ignore_ascii_case(&md5_hex(local_bytes)))
                } else {
                    None
                }
            }
        }

        let (v1, s1) = (TmpDir::new("int-md5-v"), TmpDir::new("int-md5-s"));
        let r1 = HashAwareRemote { use_md5_match: true, ..Default::default() };
        for i in 0..12 {
            let name = format!("doc{i:02}.md");
            let body = format!("body for {name}");
            v1.write(&name, body.as_bytes());
            r1.inner.insert(&name, body.as_bytes(), None);
        }
        let profile = SyncProfile { id: "p-int".into(), name: "S3".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { conflict: ConflictStrategy::SmartMerge, protect_modify_percentage: 20, ..Default::default() };
        let out1 = sync_profile_with_backend(v1.path(), s1.path(), &profile, &settings, &r1, false).unwrap();
        assert_eq!((out1.summary.unchanged, out1.summary.conflicts, out1.summary.uploaded, out1.summary.downloaded), (12, 0, 0, 0));
        assert_eq!(r1.get_calls.load(Ordering::SeqCst), 0, "Phase 1 hash match must require zero downloads");

        let (v2, s2) = (TmpDir::new("int-op-v"), TmpDir::new("int-op-s"));
        let r2 = HashAwareRemote { use_md5_match: false, ..Default::default() };
        for i in 0..12 {
            let name = format!("doc{i:02}.md");
            let body = format!("opaque body {name}");
            v2.write(&name, body.as_bytes());
            r2.inner.insert(&name, body.as_bytes(), None);
        }
        let out2 = sync_profile_with_backend(v2.path(), s2.path(), &profile, &settings, &r2, false).unwrap();
        assert_eq!((out2.summary.unchanged, out2.summary.conflicts, out2.summary.uploaded, out2.summary.downloaded), (12, 0, 0, 0));
        let conflict_files: Vec<_> = std::fs::read_dir(v2.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".conflict-"))
            .collect();
        assert!(conflict_files.is_empty(), "must not emit false conflict copies");
    }

    #[test]
    fn smart_merge_crlf_snapshot_and_concurrent_local_edit_guards() {
        let (va, sa) = (TmpDir::new("sm-crlf-v"), TmpDir::new("sm-crlf-s"));
        let remote = TestRemote::default();
        let profile = SyncProfile { id: "p-sm".into(), name: "SM".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { conflict: ConflictStrategy::SmartMerge, protect_modify_percentage: 100, ..Default::default() };

        va.write("crlf.md", b"# Title\n\nLine one.\n\nLine two.\n");
        sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        va.write("crlf.md", b"# Title\r\n\r\nLine one.\r\n\r\nLine two.\r\n");
        remote.insert("crlf.md", b"# Title\n\nLine one.\n\nLine two.\n", None);
        let out = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.conflicts, 0, "CRLF-only delta must not create false conflict");

        let base = "# Doc\n\nShared paragraph.\n";
        va.write("overlap.md", base.as_bytes());
        sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        va.write("overlap.md", b"# Doc\n\nLocal overlapping edit.\n");
        remote.insert("overlap.md", b"# Doc\n\nRemote overlapping edit.\n", None);
        let out_ov = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out_ov.summary.conflicts, 1);
        let conflict_files: Vec<_> = std::fs::read_dir(va.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("overlap.conflict-"))
            .collect();
        assert_eq!(conflict_files.len(), 1, "must keep remote copy in conflict file");

        struct MutatingDownloadRemote {
            inner: TestRemote,
            vault: PathBuf,
            mutate_on_get: Mutex<Option<(String, Vec<u8>)>>,
            mutate_on_list: Mutex<Option<(String, Vec<u8>)>>,
        }
        impl RemoteBackend for MutatingDownloadRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
                if let Some((rel, bytes)) = self.mutate_on_list.lock().unwrap().take() {
                    std::fs::write(self.vault.join(rel), bytes).unwrap();
                }
                self.inner.list_objects()
            }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
                if let Some((target, bytes)) = self.mutate_on_get.lock().unwrap().take() {
                    std::fs::write(self.vault.join(target), bytes).unwrap();
                }
                self.inner.get_object(rel)
            }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.inner.put_object(rel, bytes)
            }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                self.inner.put_object_with_mtime(rel, bytes, mtime_ms)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
        }

        let (vc, sc) = (TmpDir::new("conc-v"), TmpDir::new("conc-s"));
        let mr = MutatingDownloadRemote {
            inner: TestRemote::default(),
            vault: vc.path().to_path_buf(),
            mutate_on_get: Mutex::new(None),
            mutate_on_list: Mutex::new(None),
        };
        vc.write("dl.md", b"# H\n\nbase\n");
        vc.write("del.md", b"keep me if edited");
        sync_profile_with_backend(vc.path(), sc.path(), &profile, &settings, &mr, false).unwrap();

        mr.inner.insert("dl.md", b"# H\n\nremote change\n", None);
        mr.inner.remove("del.md");
        *mr.mutate_on_get.lock().unwrap() = Some(("dl.md".into(), b"# H\n\nbrand new local typing\n".to_vec()));
        *mr.mutate_on_list.lock().unwrap() = Some(("del.md".into(), b"user just edited before delete".to_vec()));

        let out_c = sync_profile_with_backend(vc.path(), sc.path(), &profile, &settings, &mr, false).unwrap();
        assert!(vc.path().join("del.md").is_file(), "DeleteLocal must abort if local file changed concurrently");
        assert_eq!(std::fs::read(vc.path().join("del.md")).unwrap(), b"user just edited before delete");
        assert_eq!(out_c.summary.deleted_local, 0);
        let dl_now = std::fs::read_to_string(vc.path().join("dl.md")).unwrap();
        assert!(
            dl_now.contains("brand new local typing"),
            "concurrent local edit during Download must not be silently overwritten, got: {dl_now:?}"
        );
    }

    #[test]
    fn target_fingerprint_change_preserves_local_originals() {
        let (vault, state) = (TmpDir::new("fp-v"), TmpDir::new("fp-s"));
        for i in 0..5 {
            vault.write(&format!("orig{i}.md"), format!("important original {i}").as_bytes());
        }
        let remote_a = TestRemote::default();
        let mut profile = SyncProfile {
            id: "p-fp".into(),
            name: "R2".into(),
            enabled: true,
            backend: BackendConfig::S3(S3Config {
                endpoint: "https://r2.example.com".into(),
                bucket: "notes".into(),
                prefix: "folder-a".into(),
                access_key: "ak".into(),
                secret_key: "sk".into(),
                ..Default::default()
            }),
        };
        let settings = GlobalSyncSettings { protect_modify_percentage: 50, ..Default::default() };
        let out1 = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote_a, false).unwrap();
        assert_eq!(out1.summary.uploaded, 5);

        if let BackendConfig::S3(c) = &mut profile.backend {
            c.prefix = "folder-b".into();
        }
        let remote_b = TestRemote::default();
        let out2 = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote_b, false).unwrap();
        assert_eq!((out2.summary.deleted_local, out2.summary.uploaded), (0, 5));
        for i in 0..5 {
            let rel = format!("orig{i}.md");
            assert_eq!(std::fs::read(vault.path().join(&rel)).unwrap(), format!("important original {i}").as_bytes());
            assert_eq!(remote_b.read(&rel).unwrap(), format!("important original {i}").as_bytes());
        }
    }

    #[test]
    fn prefer_remote_history_trims_local_preserves_remote_and_supports_offline_fallback() {
        let (vault, state) = (TmpDir::new("hist-v"), TmpDir::new("hist-s"));
        let omn_dir = vault.path().join(crate::store::INTERNAL);
        std::fs::create_dir_all(&omn_dir).unwrap();

        let o = crate::objects::Objects::at(vault.path(), &omn_dir, "dev1", "Mac");
        let mut blob_shas = Vec::new();
        for i in 1..=5u64 {
            let body = format!("<doc>version {i}</doc>");
            vault.write("note.xml", body.as_bytes());
            let csha = o
                .record(
                    &[("note.xml".to_string(), Some(body.as_bytes().to_vec()))],
                    &|_| format!("save v{i}"),
                    1_700_000_000_000 + i * 600_000,
                )
                .unwrap()
                .unwrap();
            o.seal().unwrap();
            let c = o.commit(&csha).unwrap();
            let item = o.item_at(&c.tree, "note.xml").unwrap();
            blob_shas.push(item.sha);
        }

        for i in 1..=4u64 {
            let ms = 1_700_000_000_000 + i * 60_000;
            vault.write(
                &format!("{}/history/doc-legacy/{ms}-v{i}.xml", crate::store::INTERNAL),
                format!("<doc>legacy {i}</doc>").as_bytes(),
            );
        }

        let remote = TestRemote::default();
        let profile = SyncProfile { id: "bk-hist".into(), name: "R2".into(), enabled: true, backend: BackendConfig::default() };
        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.path().display().to_string(),
            settings: GlobalSyncSettings {
                prefer_remote_history: true,
                local_history_keep_count: 2,
                protect_modify_percentage: 100,
                ..Default::default()
            },
            profiles: vec![profile.clone()],
        };

        let rep1 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(remote.clone()))
        });
        assert!(rep1.all_ok(), "{:?}", rep1.results);

        assert_eq!(std::fs::read(vault.path().join("note.xml")).unwrap(), b"<doc>version 5</doc>");

        for sha in &blob_shas {
            let rel = format!("{}/{}/{}/{}", crate::store::INTERNAL, crate::objects::DIR, &sha[..2], &sha[2..]);
            assert!(remote.read(&rel).is_some(), "remote must have blob {rel}");
        }
        for i in 1..=4u64 {
            let ms = 1_700_000_000_000 + i * 60_000;
            let rel = format!("{}/history/doc-legacy/{ms}-v{i}.xml", crate::store::INTERNAL);
            assert!(remote.read(&rel).is_some(), "remote must have legacy snapshot {rel}");
        }

        assert!(o.has(&blob_shas[4]), "live head v5 must stay local");
        assert!(o.has(&blob_shas[3]), "recent history v4 must stay local");
        assert!(o.has(&blob_shas[2]), "recent history v3 must stay local");
        assert!(!o.has(&blob_shas[1]), "older v2 should be trimmed locally after upload");
        assert!(!o.has(&blob_shas[0]), "oldest v1 should be trimmed locally after upload");

        let kept_legacy = crate::versions::list(&omn_dir, "doc-legacy", false);
        assert_eq!(kept_legacy.len(), 2, "legacy local history must keep exact count=2");

        let rep2 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(remote.clone()))
        });
        assert!(rep2.all_ok());
        let o2 = rep2.results[0].outcome.as_ref().unwrap();
        assert_eq!((o2.summary.deleted_remote, o2.summary.downloaded), (0, 0));
        for sha in &blob_shas {
            let rel = format!("{}/{}/{}/{}", crate::store::INTERNAL, crate::objects::DIR, &sha[..2], &sha[2..]);
            assert!(remote.read(&rel).is_some(), "second sync must preserve remote blob {rel}");
        }

        let listed = list_storage_history_from_backend(vault.path(), &profile, &remote, "doc-obj", "note.xml").unwrap();
        assert_eq!(listed.len(), 5);
        assert!(listed.iter().filter(|v| v.local_available).count() == 3);
        assert!(listed.iter().filter(|v| !v.local_available).count() == 2);

        let oldest = listed.last().unwrap();
        assert!(!oldest.local_available);
        let fetched_old = fetch_storage_history_bytes_from_backend(&remote, oldest).unwrap();
        assert_eq!(fetched_old, b"<doc>version 1</doc>");

        let kept_ver = listed.iter().find(|v| v.local_available).unwrap();
        let offline_cfg = MultiSyncConfig { profiles: vec![], ..cfg.clone() };
        let offline_bytes = fetch_storage_history_bytes(vault.path(), &offline_cfg, &SecretStore::memory(), kept_ver).unwrap();
        assert!(!offline_bytes.is_empty());
        assert!(fetch_storage_history_bytes(vault.path(), &offline_cfg, &SecretStore::memory(), oldest).is_err());

        cfg.settings.prefer_remote_history = false;
        let rep3 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(remote.clone()))
        });
        assert!(rep3.all_ok());
        assert_eq!(rep3.results[0].outcome.as_ref().unwrap().summary.deleted_remote, 0);
        for sha in &blob_shas {
            let rel = format!("{}/{}/{}/{}", crate::store::INTERNAL, crate::objects::DIR, &sha[..2], &sha[2..]);
            assert!(remote.read(&rel).is_some(), "disabling prefer_remote_history must not delete remote history");
        }

        cfg.settings.prefer_remote_history = true;
        cfg.settings.local_history_keep_count = 20;
        let sec = SecretStore::memory();
        let exported = export_partial_json(&cfg, &sec, &ExportSelection::default()).unwrap();
        let mut imported_cfg = MultiSyncConfig::default();
        apply_import(&mut imported_cfg, &sec, &parse_import_payload(&exported, None).unwrap()).unwrap();
        assert!(imported_cfg.settings.prefer_remote_history);
        assert_eq!(imported_cfg.settings.local_history_keep_count, 20);
    }

    #[test]
    fn multi_backend_stale_target_fingerprint_blocks_premature_history_trim() {
        let (vault, state) = (TmpDir::new("stale-fp-v"), TmpDir::new("stale-fp-s"));
        let omn_dir = vault.path().join(crate::store::INTERNAL);
        std::fs::create_dir_all(&omn_dir).unwrap();
        for i in 1..=4u64 {
            let ms = 1_700_000_000_000 + i * 60_000;
            vault.write(
                &format!("{}/history/doc-x/{ms}-v{i}.xml", crate::store::INTERNAL),
                format!("<doc>{i}</doc>").as_bytes(),
            );
        }
        let r_a = TestRemote::default();
        let r_b1 = TestRemote::default();
        let p_a = SyncProfile {
            id: "bk-a".into(),
            name: "A".into(),
            enabled: true,
            backend: BackendConfig::S3(S3Config { endpoint: "https://a.example.com".into(), bucket: "a".into(), prefix: "p1".into(), ..Default::default() }),
        };
        let mut p_b = SyncProfile {
            id: "bk-b".into(),
            name: "B".into(),
            enabled: true,
            backend: BackendConfig::S3(S3Config { endpoint: "https://b.example.com".into(), bucket: "b".into(), prefix: "old".into(), ..Default::default() }),
        };
        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.path().display().to_string(),
            settings: GlobalSyncSettings {
                prefer_remote_history: false,
                local_history_keep_count: 1,
                protect_modify_percentage: 100,
                ..Default::default()
            },
            profiles: vec![p_a.clone(), p_b.clone()],
        };
        let rep0 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |p| {
            Ok(Box::new(if p.id == "bk-a" { r_a.clone() } else { r_b1.clone() }))
        });
        assert!(rep0.all_ok());

        if let BackendConfig::S3(c) = &mut p_b.backend {
            c.prefix = "brand-new-empty".into();
        }
        cfg.profiles[1] = p_b;
        cfg.settings.prefer_remote_history = true;
        let opts_a_only = SyncRunOptions { only_backends: Some(vec!["bk-a".into()]), ..Default::default() };
        let rep1 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &opts_a_only, |_| Ok(Box::new(r_a.clone())));
        assert!(rep1.all_ok());
        assert_eq!(
            crate::versions::list(&omn_dir, "doc-x", false).len(),
            4,
            "local history must NOT be trimmed when another enabled backend target changed and has not synced yet"
        );
    }

    #[test]
    fn cooperative_cancel_aborts_sync_and_persists_completed_progress() {
        struct CancelAfterTwo {
            inner: TestRemote,
            puts: AtomicUsize,
            cancel: Arc<AtomicBool>,
        }
        impl RemoteBackend for CancelAfterTwo {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel) }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.put_object_with_mtime(rel, bytes, None)
            }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                let n = self.puts.fetch_add(1, Ordering::SeqCst) + 1;
                if n >= 2 {
                    self.cancel.store(true, Ordering::SeqCst);
                }
                self.inner.put_object_with_mtime(rel, bytes, mtime_ms)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
        }

        let (vault, state) = (TmpDir::new("cancel-v"), TmpDir::new("cancel-s"));
        let total = 24usize;
        for i in 0..total {
            vault.write(&format!("f{i:02}.md"), format!("content {i}").as_bytes());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let backend = Arc::new(CancelAfterTwo {
            inner: TestRemote::default(),
            puts: AtomicUsize::new(0),
            cancel: cancel.clone(),
        });
        let progress_events = Arc::new(Mutex::new(Vec::new()));
        let pe = progress_events.clone();
        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.path().display().to_string(),
            settings: GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() },
            profiles: vec![SyncProfile { id: "bk-c".into(), name: "C".into(), enabled: true, backend: BackendConfig::default() }],
        };
        let opts = SyncRunOptions {
            cancel: Some(cancel.clone()),
            progress: Some(Arc::new(move |p| pe.lock().unwrap().push((p.done, p.total)))),
            ..Default::default()
        };
        struct SharedRef(Arc<CancelAfterTwo>);
        impl RemoteBackend for SharedRef {
            fn test_connection(&self) -> Result<(), String> { self.0.test_connection() }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.0.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.0.get_object(rel) }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> { self.0.put_object(rel, bytes) }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { self.0.put_object_with_mtime(rel, bytes, mtime_ms) }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.0.delete_object(rel) }
        }

        let rep = sync_multi_with_factory(vault.path(), state.path(), &cfg, &opts, |_| Ok(Box::new(SharedRef(backend.clone()))));
        assert!(matches!(rep.results[0].outcome, Err(SyncError::Cancelled)));
        let done_puts = backend.puts.load(Ordering::SeqCst);
        assert!(
            (2..total).contains(&done_puts),
            "must stop promptly after cancel flag is raised (done_puts={done_puts}, total={total})"
        );
        assert!(!progress_events.lock().unwrap().is_empty(), "progress callback should emit updates");

        let saved = load_backend_state(state.path(), vault.path(), "bk-c");
        assert_eq!(saved.files.len(), done_puts);
        assert!(saved.last_error.is_none(), "cancelling sync must not persist a failure error on disk");

        cancel.store(false, Ordering::SeqCst);
        let rep2 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(SharedRef(backend.clone())))
        });
        assert!(rep2.all_ok());
        let o2 = rep2.results[0].outcome.as_ref().unwrap();
        assert_eq!((o2.summary.uploaded, o2.summary.unchanged, o2.summary.conflicts), (total - done_puts, done_puts, 0));
    }

    #[test]
    fn webdav_username_change_resets_target_fingerprint_and_preserves_locals() {
        let (vault, state) = (TmpDir::new("dav-user-v"), TmpDir::new("dav-user-s"));
        for i in 0..4 {
            vault.write(&format!("doc{i}.md"), format!("original {i}").as_bytes());
        }
        let remote_alice = TestRemote::default();
        let mut profile = SyncProfile {
            id: "p-dav-user".into(),
            name: "Nutstore".into(),
            enabled: true,
            backend: BackendConfig::WebDav(WebDavConfig {
                url: "https://dav.example.com/dav/".into(),
                remote_path: "OhMyNotes".into(),
                username: "alice@example.com".into(),
                password: "pw1".into(),
            }),
        };
        let settings = GlobalSyncSettings { protect_modify_percentage: 50, ..Default::default() };
        let out1 = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote_alice, false).unwrap();
        assert_eq!(out1.summary.uploaded, 4);

        if let BackendConfig::WebDav(c) = &mut profile.backend {
            c.username = "bob@example.com".into();
        }
        let remote_bob = TestRemote::default();
        let out2 = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote_bob, false).unwrap();
        assert_eq!((out2.summary.deleted_local, out2.summary.uploaded), (0, 4));
        for i in 0..4 {
            assert_eq!(remote_bob.read(&format!("doc{i}.md")).unwrap(), format!("original {i}").as_bytes());
        }
    }

    #[test]
    fn phase2_reconciles_sz_placeholder_etags_and_persists_progress_on_protect_abort() {
        let (vault, state) = (TmpDir::new("sz-rec-v"), TmpDir::new("sz-rec-s"));
        let remote = TestRemote::default();
        let profile = SyncProfile { id: "p-sz".into(), name: "DAV".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 50, ..Default::default() };

        let mut prev = BackendState {
            target_fingerprint: Some(profile_target_fingerprint(&profile)),
            ..Default::default()
        };
        for i in 0..12 {
            let rel = format!("f{i:02}.md");
            let body = format!("same content {i}");
            vault.write(&rel, body.as_bytes());
            remote.insert(&rel, body.as_bytes(), None);
            let mtime = crate::vfs::modified_ms(&vault.path().join(&rel)).unwrap_or(0);
            prev.files.insert(rel, SyncedFile {
                local_sha256: sha256_hex(body.as_bytes()),
                remote_etag: format!("sz:{}", body.len()),
                local_size: body.len() as u64,
                local_mtime_ms: mtime,
                remote_mtime_ms: None,
            });
        }
        save_backend_state(state.path(), &profile.id, &prev).unwrap();

        let out = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!((out.summary.unchanged, out.summary.downloaded, out.summary.conflicts), (12, 0, 0));

        let (v2, s2) = (TmpDir::new("p2-persist-v"), TmpDir::new("p2-persist-s"));
        let r2 = TestRemote::default();
        for i in 0..4 {
            let rel = format!("same{i}.md");
            let body = format!("identical {i}");
            v2.write(&rel, body.as_bytes());
            r2.insert(&rel, body.as_bytes(), None);
        }
        for i in 0..8 {
            let rel = format!("diff{i}.md");
            v2.write(&rel, format!("local {i}").as_bytes());
            r2.insert(&rel, format!("remote {i}").as_bytes(), None);
        }
        let err = sync_profile_with_backend(v2.path(), s2.path(), &profile, &settings, &r2, false).unwrap_err();
        assert!(matches!(err, SyncError::ProtectAborted { .. }), "expected ProtectAborted, got {err:?}");
        let saved = load_backend_state(s2.path(), v2.path(), &profile.id);
        for i in 0..4 {
            assert!(saved.files.contains_key(&format!("same{i}.md")));
        }
        assert!(!saved.files.contains_key("diff0.md"));
    }

    #[test]
    fn named_legacy_history_protected_offloaded_cleared_on_redownload_and_e2ee_history_works() {
        let (vault, state) = (TmpDir::new("hist-edge-v"), TmpDir::new("hist-edge-s"));
        let omn_dir = vault.path().join(crate::store::INTERNAL);
        std::fs::create_dir_all(&omn_dir).unwrap();

        for i in 1..=4u64 {
            let ms = 1_700_000_000_000 + i * 60_000;
            let name = format!("{ms}-s{i}.xml");
            vault.write(
                &format!("{}/history/doc-named/{name}", crate::store::INTERNAL),
                format!("<doc>v{i}</doc>").as_bytes(),
            );
            if i == 1 {
                crate::versions::set_label(&omn_dir, "doc-named", &name, Some("Milestone 1"), false).unwrap();
            }
        }
        let remote = TestRemote::default();
        let profile = SyncProfile { id: "bk-e".into(), name: "R2".into(), enabled: true, backend: BackendConfig::default() };
        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.path().display().to_string(),
            settings: GlobalSyncSettings {
                prefer_remote_history: true,
                local_history_keep_count: 1,
                protect_modify_percentage: 100,
                ..Default::default()
            },
            profiles: vec![profile.clone()],
        };

        let rep1 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(remote.clone()))
        });
        assert!(rep1.all_ok());
        let kept = crate::versions::list(&omn_dir, "doc-named", false);
        assert_eq!(kept.len(), 2, "must keep 1 newest unnamed + 1 named legacy version");
        assert!(kept.iter().any(|v| v.label.as_deref() == Some("Milestone 1")));

        cfg.settings.prefer_remote_history = false;
        let rep2 = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(remote.clone()))
        });
        assert!(rep2.all_ok());
        let st_after = load_backend_state(state.path(), vault.path(), "bk-e");
        assert!(st_after.offloaded_history.is_empty(), "re-downloaded history must be cleared from offloaded_history immediately");
        assert_eq!(crate::versions::list(&omn_dir, "doc-named", false).len(), 4);

        let (ev, es) = (TmpDir::new("e2ee-hist-v"), TmpDir::new("e2ee-hist-s"));
        let eomn = ev.path().join(crate::store::INTERNAL);
        std::fs::create_dir_all(&eomn).unwrap();
        let eo = crate::objects::Objects::at(ev.path(), &eomn, "dev-e", "Mac");
        for i in 1..=3u64 {
            let body = format!("<doc>secret {i}</doc>");
            ev.write("sec.xml", body.as_bytes());
            eo.record(&[("sec.xml".to_string(), Some(body.as_bytes().to_vec()))], &|_| format!("v{i}"), 1_700_000_000_000 + i * 600_000).unwrap();
            eo.seal().unwrap();
        }
        let raw_remote = TestRemote::default();
        let enc_factory = || {
            super::super::crypt::EncryptedBackend::with_params(
                raw_remote.clone(),
                "pass-hist-123",
                true,
                super::super::crypt::KdfParams::fast_for_test(),
            )
            .unwrap()
        };
        let ecfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: ev.path().display().to_string(),
            settings: GlobalSyncSettings {
                prefer_remote_history: true,
                local_history_keep_count: 1,
                protect_modify_percentage: 100,
                ..Default::default()
            },
            profiles: vec![profile.clone()],
        };
        let erep = sync_multi_with_factory(ev.path(), es.path(), &ecfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(enc_factory()))
        });
        assert!(erep.all_ok());
        let listed = list_storage_history_from_backend(ev.path(), &profile, &enc_factory(), "doc-s", "sec.xml").unwrap();
        assert_eq!(listed.len(), 3);
        let oldest = listed.last().unwrap();
        assert!(!oldest.local_available);
        assert_eq!(fetch_storage_history_bytes_from_backend(&enc_factory(), oldest).unwrap(), b"<doc>secret 1</doc>");

        let mut import_target = MultiSyncConfig::default();
        import_target.settings.local_history_keep_count = 0;
        let preview = SettingsImportPreview {
            exported_at: 0,
            includes_secrets: false,
            was_encrypted: false,
            settings: ExportedGlobalSettings {
                prefer_remote_history: Some(true),
                ..Default::default()
            },
            profiles: Vec::new(),
        };
        apply_import(&mut import_target, &SecretStore::memory(), &preview).unwrap();
        assert!(import_target.settings.prefer_remote_history);
        assert_eq!(import_target.settings.local_history_keep_count, DEFAULT_LOCAL_HISTORY_KEEP_COUNT);
    }

    #[derive(Clone, Default)]
    struct HierarchicalRemote {
        inner: TestRemote,
        events: Arc<Mutex<Vec<String>>>,
    }
    impl HierarchicalRemote {
        fn take_events(&self) -> Vec<String> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }
    impl RemoteBackend for HierarchicalRemote {
        fn test_connection(&self) -> Result<(), String> { Ok(()) }
        fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
        fn supports_shallow_dir_listing(&self) -> bool { true }
        fn list_dir_shallow(&self, rel_dir: &str) -> Option<Result<RemoteDirListing, String>> {
            let dir = rel_dir.trim_matches('/').to_string();
            self.events.lock().unwrap().push(format!("list:{dir}"));
            let map = self.inner.files.lock().unwrap();
            let mut dir_exists = dir.is_empty() && !map.is_empty();
            let mut files = Vec::new();
            let mut subdirs: BTreeSet<String> = BTreeSet::new();
            for (k, (b, m, v)) in map.iter() {
                let rest = if dir.is_empty() {
                    Some(k.as_str())
                } else {
                    k.strip_prefix(&format!("{dir}/"))
                };
                let Some(rest) = rest else { continue };
                dir_exists = true;
                if let Some((child_dir, _)) = rest.split_once('/') {
                    let full_sub = if dir.is_empty() {
                        child_dir.to_string()
                    } else {
                        format!("{dir}/{child_dir}")
                    };
                    subdirs.insert(full_sub);
                } else {
                    files.push(RemoteObject {
                        key: k.clone(),
                        etag: format!("e-{v}"),
                        size: b.len() as u64,
                        mtime_ms: *m,
                    });
                }
            }
            files.sort_by(|a, b| a.key.cmp(&b.key));
            Some(Ok(RemoteDirListing {
                dir_exists,
                files,
                subdirs: subdirs.into_iter().collect(),
            }))
        }
        fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel) }
        fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
            self.put_object_with_mtime(rel, bytes, None)
        }
        fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
            self.events.lock().unwrap().push(format!("put:{rel}"));
            self.inner.put_object_with_mtime(rel, bytes, mtime_ms)
        }
        fn delete_object(&self, rel: &str) -> Result<(), String> {
            self.events.lock().unwrap().push(format!("del:{rel}"));
            self.inner.delete_object(rel)
        }
    }

    #[test]
    fn streaming_dir_sync_uploads_user_docs_before_listing_history_and_preserves_protect_atomicity() {

        let (vault, state) = (TmpDir::new("stream-v"), TmpDir::new("stream-s"));
        vault.write("root.md", b"root note");
        vault.write("work/spec.md", b"work note");
        vault.write(".assets/pic.png", b"png-bytes");
        for i in 0..12u8 {
            vault.write(
                &format!("{}/objects/{i:02x}/{}", crate::store::INTERNAL, "a".repeat(38)),
                format!("blob-{i}").as_bytes(),
            );
        }

        let remote = HierarchicalRemote::default();
        let profile = SyncProfile { id: "bk-stream".into(), name: "Drive".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 50, ..Default::default() };

        let progress_log = Arc::new(Mutex::new(Vec::<(usize, usize)>::new()));
        let pl = progress_log.clone();
        let cb: Arc<dyn Fn(SyncProgress) + Send + Sync> = Arc::new(move |p| pl.lock().unwrap().push((p.done, p.total)));

        let out1 = sync_profile_with_backend_unlocked(
            vault.path(),
            state.path(),
            &profile,
            &settings,
            &remote,
            false,
            None,
            Some(&*cb),
        )
        .0
        .unwrap();
        assert_eq!(out1.summary.uploaded, 15);
        let ev1 = remote.take_events();
        let idx = |name: &str| ev1.iter().position(|e| e == name).unwrap_or_else(|| panic!("missing {name} in {ev1:?}"));
        assert!(idx("put:root.md") < idx("put:work/spec.md"), "root doc must upload before subdirs: {ev1:?}");
        assert!(idx("put:work/spec.md") < idx("put:.assets/pic.png"), "user folder doc must upload before .assets: {ev1:?}");
        let history_puts: Vec<usize> = ev1.iter().enumerate().filter(|(_, e)| e.starts_with("put:.ohmynote/")).map(|(i, _)| i).collect();
        assert_eq!(history_puts.len(), 12);
        assert!(idx("put:.assets/pic.png") < *history_puts.iter().min().unwrap(), "assets must upload before .ohmynote history: {ev1:?}");
        let list_calls: Vec<&String> = ev1.iter().filter(|e| e.starts_with("list:")).collect();
        assert_eq!(list_calls, vec!["list:"], "empty remote root (dir_exists=false) must skip all nested remote list calls");
        let prog = progress_log.lock().unwrap();
        assert!(prog.iter().all(|(d, t)| d <= t), "progress done must never exceed total: {prog:?}");
        assert_eq!(prog.last().copied(), Some((15, 15)));

        vault.write("work/spec.md", b"work note updated v2");
        let out2 = sync_profile_with_backend_unlocked(
            vault.path(),
            state.path(),
            &profile,
            &settings,
            &remote,
            false,
            None,
            None,
        )
        .0
        .unwrap();
        assert_eq!(out2.summary.uploaded, 1);
        let ev2 = remote.take_events();
        let put_spec = ev2.iter().position(|e| e == "put:work/spec.md").expect("must upload edited spec.md");
        let list_omn = ev2.iter().position(|e| e == "list:.ohmynote").expect("must eventually list .ohmynote");
        assert!(put_spec < list_omn, "edited user doc must upload BEFORE listing .ohmynote history: {ev2:?}");

        remote.inner.files.lock().unwrap().clear();
        let err = sync_profile_with_backend_unlocked(
            vault.path(),
            state.path(),
            &profile,
            &settings,
            &remote,
            false,
            None,
            None,
        )
        .0
        .unwrap_err();
        assert!(matches!(err, SyncError::ProtectAborted { side: ProtectSide::Local, .. }), "got {err:?}");
        assert!(vault.path().join("root.md").is_file(), "ProtectAborted must not delete root.md");
        assert!(vault.path().join("work/spec.md").is_file(), "ProtectAborted must not delete work/spec.md");
    }

    #[test]
    fn streaming_file_hashers_match_in_memory_vectors_across_boundaries() {
        let dir = TmpDir::new("stream-hash");
        let sizes = [0usize, 13, 55, 56, 57, 63, 64, 65, 65_543, 4 * 1024 * 1024 + 17];
        for (i, &sz) in sizes.iter().enumerate() {
            let data: Vec<u8> = (0..sz).map(|b| ((b.wrapping_mul(131) + i) % 256) as u8).collect();
            let p = dir.path().join(format!("sample-{i}.bin"));
            std::fs::write(&p, &data).unwrap();
            let (f_sha256, f_sz) = sha256_file(&p).unwrap();
            assert_eq!(f_sz, sz as u64);
            assert_eq!(f_sha256, sha256_hex(&data), "sha256 mismatch at size {sz}");
            let (f_md5, f_md5_raw, f_md5_sz) = md5_file(&p).unwrap();
            assert_eq!(f_md5_sz, sz as u64);
            assert_eq!(f_md5, md5_hex(&data), "md5 hex mismatch at size {sz}");
            assert_eq!(f_md5_raw, md5_bytes(&data), "md5 bytes mismatch at size {sz}");
            let (f_sha1, f_sha1_sz) = sha1_file(&p).unwrap();
            assert_eq!(f_sha1_sz, sz as u64);
            assert_eq!(f_sha1, sha1_hex(&data), "sha1 mismatch at size {sz}");
            let (f_dbx, f_dbx_sz) = dropbox_content_hash_file(&p).unwrap();
            assert_eq!(f_dbx_sz, sz as u64);
            assert_eq!(f_dbx, dropbox_content_hash(&data), "dropbox content_hash mismatch at size {sz}");
            if sz >= 100 {
                let (r_sha, r_md5, r_md5_raw) = sha256_and_md5_file_range(&p, 17, 73).unwrap();
                let slice = &data[17..90];
                assert_eq!(r_sha, sha256_hex(slice));
                assert_eq!(r_md5, md5_hex(slice));
                assert_eq!(r_md5_raw, md5_bytes(slice));
            }
            let (f_qxh, f_qxh_sz) = quickxorhash_file(&p).unwrap();
            assert_eq!(f_qxh_sz, sz as u64);
            assert_eq!(f_qxh, quickxorhash_bytes(&data), "quickxorhash mismatch at size {sz}");
        }
        assert_eq!(quickxorhash_bytes(b""), "AAAAAAAAAAAAAAAAAAAAAAAAAAA=");
        assert_eq!(quickxorhash_bytes(b"a"), "YQAAAAAAAAAAAAAAAQAAAAAAAAA=");

        let mp_path = dir.path().join("mp-sample.bin");
        let mp_data: Vec<u8> = (0..180_000).map(|i| (i % 239) as u8).collect();
        std::fs::write(&mp_path, &mp_data).unwrap();
        let (mp_etag, mp_parts) = s3_multipart_etag_file(&mp_path, 64 * 1024).unwrap();
        let mut concat_md5 = Vec::new();
        for chunk in mp_data.chunks(64 * 1024) {
            concat_md5.extend_from_slice(&md5_bytes(chunk));
        }
        assert_eq!(mp_parts, 3);
        assert_eq!(mp_etag, format!("{}-3", md5_hex(&concat_md5)));
    }

    #[test]
    fn review_01_plaintext_rejects_encrypted_remote_and_preserves_state() {
        let (vault, state) = (TmpDir::new("r01-v"), TmpDir::new("r01-s"));
        vault.write("a.md", b"hello");
        let remote = TestRemote::default();
        let profile = SyncProfile { id: "p-r01".into(), name: "R01".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };
        sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        let before = load_backend_state(state.path(), vault.path(), &profile.id).files;
        assert_eq!(before.len(), 1);

        remote.insert(CRYPT_HEADER_KEY, b"{\"version\":1}", None);
        let err = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap_err();
        assert!(matches!(err, SyncError::EncryptionMismatch(_)), "got {err:?}");
        assert_eq!(load_backend_state(state.path(), vault.path(), &profile.id).files, before);

        let stream_remote = HierarchicalRemote::default();
        stream_remote.inner.insert(CRYPT_HEADER_KEY, b"{\"version\":1}", None);
        let err_s = sync_profile_with_backend_unlocked(vault.path(), state.path(), &profile, &settings, &stream_remote, false, None, None).0.unwrap_err();
        assert!(matches!(err_s, SyncError::EncryptionMismatch(_)), "got {err_s:?}");
        assert_eq!(load_backend_state(state.path(), vault.path(), &profile.id).files, before);
    }

    #[test]
    fn review_02_protect_threshold_blocks_empty_target_wipe_in_pull_and_push_delete() {
        let (vault, state) = (TmpDir::new("r02-v"), TmpDir::new("r02-s"));
        for i in 0..12 {
            vault.write(&format!("doc{i:02}.md"), format!("body {i}").as_bytes());
        }
        let remote = TestRemote::default();
        let profile = SyncProfile { id: "p-r02".into(), name: "R02".into(), enabled: true, backend: BackendConfig::default() };
        let pull_del = GlobalSyncSettings {
            direction: SyncDirection::IncrementalPullAndDelete,
            protect_modify_percentage: 50,
            ..Default::default()
        };
        let err = sync_profile_with_backend(vault.path(), state.path(), &profile, &pull_del, &remote, false).unwrap_err();
        assert!(matches!(err, SyncError::ProtectAborted { side: ProtectSide::Local, .. }), "got {err:?}");
        assert!(vault.path().join("doc00.md").is_file());

        let (v_empty, s_empty) = (TmpDir::new("r02-ve"), TmpDir::new("r02-se"));
        for i in 0..12 {
            remote.insert(&format!("r{i:02}.md"), format!("remote {i}").as_bytes(), None);
        }
        let push_del = GlobalSyncSettings {
            direction: SyncDirection::IncrementalPushAndDelete,
            protect_modify_percentage: 50,
            ..Default::default()
        };
        let err2 = sync_profile_with_backend(v_empty.path(), s_empty.path(), &profile, &push_del, &remote, false).unwrap_err();
        assert!(matches!(err2, SyncError::ProtectAborted { side: ProtectSide::Remote, .. }), "got {err2:?}");
        assert_eq!(remote.list_objects().unwrap().len(), 12);
    }

    #[test]
    fn review_03_streaming_push_only_defers_overwrites_until_protect_check() {
        let (vault, state) = (TmpDir::new("r03-v"), TmpDir::new("r03-s"));
        for i in 0..10 {
            vault.write(&format!("notes/n{i:02}.md"), format!("v1-{i}").as_bytes());
        }
        let remote = HierarchicalRemote::default();
        let profile = SyncProfile { id: "p-r03".into(), name: "R03".into(), enabled: true, backend: BackendConfig::default() };
        let seed_settings = GlobalSyncSettings { protect_modify_percentage: 50, ..Default::default() };
        sync_profile_with_backend_unlocked(vault.path(), state.path(), &profile, &seed_settings, &remote, false, None, None).0.unwrap();
        let _ = remote.take_events();

        for i in 0..6 {
            let rel = format!("notes/n{i:02}.md");
            vault.write(&rel, format!("local-v2-{i}").as_bytes());
            remote.inner.insert(&rel, format!("remote-v2-{i}").as_bytes(), None);
        }
        let push_only = GlobalSyncSettings {
            direction: SyncDirection::IncrementalPushOnly,
            protect_modify_percentage: 50,
            ..Default::default()
        };
        let err = sync_profile_with_backend_unlocked(vault.path(), state.path(), &profile, &push_only, &remote, false, None, None).0.unwrap_err();
        assert!(matches!(err, SyncError::ProtectAborted { side: ProtectSide::Remote, .. }), "got {err:?}");
        let evs = remote.take_events();
        assert!(!evs.iter().any(|e| e.starts_with("put:")), "must not overwrite any remote file before protect check: {evs:?}");
        assert_eq!(remote.inner.files.lock().unwrap().get("notes/n00.md").unwrap().0, b"remote-v2-0");
    }

    #[test]
    fn review_04_precondition_failed_upload_and_delete_divert_to_conflict_and_redownload() {
        struct RacingRemote {
            inner: TestRemote,
            race_on_put: Mutex<Option<(String, Vec<u8>)>>,
            race_on_del: Mutex<Option<(String, Vec<u8>)>>,
        }
        impl RemoteBackend for RacingRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel) }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> { self.inner.put_object(rel, bytes) }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                self.inner.put_object_with_mtime(rel, bytes, mtime_ms)
            }
            fn put_object_with_mtime_if_match(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
                if expected_etag.is_some()
                    && let Some((target, concurrent)) = self.race_on_put.lock().unwrap().take()
                {
                    if target == rel {
                        self.inner.insert(rel, &concurrent, None);
                        return Err(format!("{PRECONDITION_FAILED_MARKER} concurrent put on {rel}"));
                    }
                    *self.race_on_put.lock().unwrap() = Some((target, concurrent));
                }
                self.inner.put_object_with_mtime(rel, bytes, mtime_ms)
            }
            fn put_object_from_file_if_match(&self, rel: &str, src: &Path, mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
                let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
                self.put_object_with_mtime_if_match(rel, &bytes, mtime_ms, expected_etag)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
            fn delete_object_if_match(&self, rel: &str, expected_etag: Option<&str>) -> Result<(), String> {
                if expected_etag.is_some()
                    && let Some((target, concurrent)) = self.race_on_del.lock().unwrap().take()
                {
                    if target == rel {
                        self.inner.insert(rel, &concurrent, None);
                        return Err(format!("{PRECONDITION_FAILED_MARKER} concurrent del on {rel}"));
                    }
                    *self.race_on_del.lock().unwrap() = Some((target, concurrent));
                }
                self.inner.delete_object(rel)
            }
        }

        let (vault, state) = (TmpDir::new("r04-v"), TmpDir::new("r04-s"));
        vault.write("a.md", b"v1");
        vault.write("b.md", b"v1-b");
        let remote = RacingRemote {
            inner: TestRemote::default(),
            race_on_put: Mutex::new(None),
            race_on_del: Mutex::new(None),
        };
        let profile = SyncProfile { id: "p-r04".into(), name: "R04".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { conflict: ConflictStrategy::KeepBoth, protect_modify_percentage: 100, ..Default::default() };
        sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();

        vault.write("a.md", b"local-edit");
        std::fs::remove_file(vault.path().join("b.md")).unwrap();
        *remote.race_on_put.lock().unwrap() = Some(("a.md".into(), b"remote-concurrent-a".to_vec()));
        *remote.race_on_del.lock().unwrap() = Some(("b.md".into(), b"remote-concurrent-b".to_vec()));

        let out = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.conflicts, 1);
        assert_eq!(out.summary.deleted_remote, 0);
        assert_eq!(out.summary.downloaded, 1);
        assert_eq!(std::fs::read(vault.path().join("b.md")).unwrap(), b"remote-concurrent-b");
        let conflict_files: Vec<String> = std::fs::read_dir(vault.path())
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.starts_with("a.conflict-"))
            .collect();
        assert_eq!(conflict_files.len(), 1);
        assert_eq!(std::fs::read(vault.path().join(&conflict_files[0])).unwrap(), b"remote-concurrent-a");
    }

    #[test]
    fn review_05_weak_size_etag_equal_length_remote_edit_detected_and_not_deleted() {
        struct WeakSizeRemote {
            files: Mutex<BTreeMap<String, Vec<u8>>>,
        }
        impl RemoteBackend for WeakSizeRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
                Ok(self
                    .files
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| RemoteObject {
                        key: k.clone(),
                        etag: format!("sz:{}", v.len()),
                        size: v.len() as u64,
                        mtime_ms: None,
                    })
                    .collect())
            }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
                self.files.lock().unwrap().get(rel).cloned().ok_or_else(|| "missing".into())
            }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.files.lock().unwrap().insert(rel.to_string(), bytes.to_vec());
                Ok(None)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> {
                self.files.lock().unwrap().remove(rel);
                Ok(())
            }
        }

        let (vault, state) = (TmpDir::new("r05-v"), TmpDir::new("r05-s"));
        vault.write("a.md", b"abc");
        vault.write("b.md", b"123");
        let remote = WeakSizeRemote { files: Mutex::new(BTreeMap::new()) };
        let profile = SyncProfile { id: "p-r05".into(), name: "R05".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };
        sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();

        remote.files.lock().unwrap().insert("a.md".into(), b"xyz".to_vec());
        remote.files.lock().unwrap().insert("b.md".into(), b"999".to_vec());
        std::fs::remove_file(vault.path().join("b.md")).unwrap();

        let out = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.downloaded, 2);
        assert_eq!(out.summary.deleted_remote, 0);
        assert_eq!(std::fs::read(vault.path().join("a.md")).unwrap(), b"xyz");
        assert_eq!(std::fs::read(vault.path().join("b.md")).unwrap(), b"999");
        assert_eq!(remote.files.lock().unwrap().get("b.md").unwrap(), b"999");
    }

    #[test]
    fn review_06_icloud_placeholder_ignored_and_preserves_remote_and_state() {
        let (vault, state) = (TmpDir::new("r06-v"), TmpDir::new("r06-s"));
        vault.write("note.md", b"important");
        let remote = TestRemote::default();
        let profile = SyncProfile { id: "p-r06".into(), name: "R06".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };
        sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        let before = load_backend_state(state.path(), vault.path(), &profile.id).files.get("note.md").cloned().unwrap();

        std::fs::remove_file(vault.path().join("note.md")).unwrap();
        vault.write(".note.md.icloud", b"icloud-stub");

        let out = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.uploaded, 0);
        assert_eq!(out.summary.deleted_remote, 0);
        assert_eq!(remote.read("note.md").as_deref(), Some(b"important".as_slice()));
        assert!(remote.read(".note.md.icloud").is_none());
        assert_eq!(load_backend_state(state.path(), vault.path(), &profile.id).files.get("note.md"), Some(&before));
    }

    #[test]
    fn review_07_pull_only_mid_sync_local_edit_never_writes_remote() {
        struct MidEditRemote {
            inner: TestRemote,
            edit_on_get: Mutex<Option<(PathBuf, Vec<u8>)>>,
            writes: AtomicUsize,
            deletes: AtomicUsize,
        }
        impl RemoteBackend for MidEditRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
                if let Some((path, data)) = self.edit_on_get.lock().unwrap().take() {
                    std::fs::write(&path, &data).unwrap();
                }
                self.inner.get_object(rel)
            }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.writes.fetch_add(1, Ordering::SeqCst);
                self.inner.put_object(rel, bytes)
            }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                self.writes.fetch_add(1, Ordering::SeqCst);
                self.inner.put_object_with_mtime(rel, bytes, mtime_ms)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> {
                self.deletes.fetch_add(1, Ordering::SeqCst);
                self.inner.delete_object(rel)
            }
        }

        for dir_mode in [SyncDirection::IncrementalPullOnly, SyncDirection::IncrementalPullAndDelete] {
            for strategy in [ConflictStrategy::KeepBoth, ConflictStrategy::KeepLocal] {
                let (vault, state) = (TmpDir::new("r07-v"), TmpDir::new("r07-s"));
                vault.write("doc.md", b"v1");
                let remote = MidEditRemote {
                    inner: TestRemote::default(),
                    edit_on_get: Mutex::new(None),
                    writes: AtomicUsize::new(0),
                    deletes: AtomicUsize::new(0),
                };
                let profile = SyncProfile { id: "p-r07".into(), name: "R07".into(), enabled: true, backend: BackendConfig::default() };
                let seed = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };
                sync_profile_with_backend(vault.path(), state.path(), &profile, &seed, &remote, false).unwrap();

                remote.writes.store(0, Ordering::SeqCst);
                remote.deletes.store(0, Ordering::SeqCst);
                remote.inner.insert("doc.md", b"remote-v2", None);
                *remote.edit_on_get.lock().unwrap() = Some((vault.path().join("doc.md"), b"local-mid-sync-edit".to_vec()));

                let pull_settings = GlobalSyncSettings {
                    direction: dir_mode,
                    conflict: strategy,
                    protect_modify_percentage: 100,
                    ..Default::default()
                };
                let out = sync_profile_with_backend(vault.path(), state.path(), &profile, &pull_settings, &remote, false).unwrap();
                assert_eq!(remote.writes.load(Ordering::SeqCst), 0, "pull-only must NEVER write remote ({dir_mode:?}, {strategy:?})");
                assert_eq!(remote.deletes.load(Ordering::SeqCst), 0, "pull-only must NEVER delete remote ({dir_mode:?}, {strategy:?})");
                assert_eq!(out.summary.conflicts, 1);
                assert_eq!(std::fs::read(vault.path().join("doc.md")).unwrap(), b"local-mid-sync-edit");
                assert_eq!(remote.inner.read("doc.md").as_deref(), Some(b"remote-v2".as_slice()));
                if strategy == ConflictStrategy::KeepBoth {
                    let cfiles: Vec<_> = std::fs::read_dir(vault.path())
                        .unwrap()
                        .flatten()
                        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("doc.conflict-")))
                        .collect();
                    assert_eq!(cfiles.len(), 1);
                    assert_eq!(std::fs::read(cfiles[0].path()).unwrap(), b"remote-v2");
                }
            }
        }
    }

    #[test]
    fn review_11_space_bindings_preserves_autobound_folder_across_rename_and_rebind() {
        let dir = TmpDir::new("r11-v");
        let mut bindings = SpaceBindings::default();
        let profile = SyncProfile {
            id: "p-s3".into(),
            name: "S3".into(),
            enabled: true,
            backend: BackendConfig::S3(S3Config {
                endpoint: "https://s3.example.com".into(),
                bucket: "vault".into(),
                prefix: String::new(),
                ..Default::default()
            }),
        };
        assert!(bindings.sync_profile_bindings("sp-1", "Notes", dir.path(), std::slice::from_ref(&profile)));
        assert_eq!(bindings.effective_remote_folder("sp-1", "Notes", &profile), "Notes");

        assert!(!bindings.sync_profile_bindings("sp-1", "Research", dir.path(), std::slice::from_ref(&profile)));
        assert_eq!(bindings.effective_remote_folder("sp-1", "Research", &profile), "Notes");
        assert_eq!(bindings.retained_remote_label("sp-1", "Research", &profile).as_deref(), Some("Notes"));

        assert!(!bindings.sync_profile_bindings("sp-1", "Research", dir.path(), std::slice::from_ref(&profile)));
        assert_eq!(bindings.effective_remote_folder("sp-1", "Research", &profile), "Notes");

        let mut explicit_profile = profile.clone();
        apply_backend_remote_folder(&mut explicit_profile.backend, "CustomDir");
        assert!(bindings.sync_profile_bindings("sp-1", "Research", dir.path(), std::slice::from_ref(&explicit_profile)));
        assert_eq!(bindings.effective_remote_folder("sp-1", "Research", &explicit_profile), "CustomDir");

        assert!(bindings.sync_profile_bindings("sp-1", "Research", dir.path(), std::slice::from_ref(&profile)));
        assert_eq!(bindings.effective_remote_folder("sp-1", "Research", &profile), "Research");
    }

    #[test]
    fn review_12_storage_sync_active_wal_sqlite_uploads_wal_commit_and_errors_on_exclusive_lock() {
        let (vault, state) = (TmpDir::new("r12-v"), TmpDir::new("r12-s"));
        let db_path = vault.path().join("tables/data.sqlite");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE items(v TEXT); INSERT INTO items VALUES ('v1');").unwrap();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");

        let reader = rusqlite::Connection::open(&db_path).unwrap();
        reader.execute_batch("BEGIN DEFERRED; SELECT count(*) FROM items;").unwrap();
        conn.execute("INSERT INTO items VALUES ('wal-only-row');", []).unwrap();
        assert!(db_path.with_file_name("data.sqlite-wal").metadata().map(|m| m.len()).unwrap_or(0) > 0);

        let remote = TestRemote::default();
        let profile = SyncProfile { id: "p-r12".into(), name: "R12".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };
        sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();

        let uploaded = remote.read("tables/data.sqlite").expect("sqlite must upload");
        let check_dir = TmpDir::new("r12-check");
        let check_db = check_dir.path().join("restored.sqlite");
        std::fs::write(&check_db, &uploaded).unwrap();
        let c2 = rusqlite::Connection::open(&check_db).unwrap();
        let rows: Vec<String> = c2
            .prepare("SELECT v FROM items ORDER BY v")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(rows, vec!["v1".to_string(), "wal-only-row".to_string()]);
        drop(reader);
        drop(conn);

        let locker = rusqlite::Connection::open(&db_path).unwrap();
        locker.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; INSERT INTO items VALUES ('locked-row'); COMMIT;").unwrap();
        assert!(db_path.with_file_name("data.sqlite-wal").metadata().map(|m| m.len()).unwrap_or(0) > 0);
        let err = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap_err();
        assert!(matches!(err, SyncError::Local(_)), "locked active-WAL sqlite must error instead of uploading stale bytes: {err:?}");
        let _ = locker.execute_batch("PRAGMA locking_mode=NORMAL; SELECT count(*) FROM items;");
    }

    #[test]
    fn review_14_phase2_streaming_verifies_files_over_16mib_without_protect_abort() {
        let (vault, state) = (TmpDir::new("r14-v"), TmpDir::new("r14-s"));
        let remote = TestRemote::default();
        let big = vec![0x5Au8; 17 * 1024 * 1024];
        for i in 0..10 {
            let rel = format!("big{i:02}.bin");
            vault.write(&rel, &big);
            remote.insert(&rel, &big, None);
        }
        let profile = SyncProfile { id: "p-r14".into(), name: "R14".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 50, ..Default::default() };
        let out = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.unchanged, 10);
        assert_eq!(out.summary.conflicts, 0);
        assert_eq!(out.summary.uploaded, 0);
        assert_eq!(out.summary.downloaded, 0);
    }

    #[test]
    fn review_15_partial_error_and_cancel_report_local_mutated_true() {
        struct FailSecondGet {
            inner: TestRemote,
            gets: AtomicUsize,
        }
        impl RemoteBackend for FailSecondGet {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
                if self.gets.fetch_add(1, Ordering::SeqCst) >= 1 {
                    return Err("boom on second get".into());
                }
                self.inner.get_object(rel)
            }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> { self.inner.put_object(rel, bytes) }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
        }

        let (vault, state) = (TmpDir::new("r15-v"), TmpDir::new("r15-s"));
        let inner = TestRemote::default();
        inner.insert("a.md", b"alpha", None);
        inner.insert("b.md", b"beta", None);
        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.path().display().to_string(),
            settings: GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() },
            profiles: vec![SyncProfile { id: "p-r15".into(), name: "R15".into(), enabled: true, backend: BackendConfig::default() }],
        };
        let rep = sync_multi_with_factory(vault.path(), state.path(), &cfg, &SyncRunOptions::default(), |_| {
            Ok(Box::new(FailSecondGet { inner: inner.clone(), gets: AtomicUsize::new(0) }))
        });
        assert!(!rep.all_ok());
        assert!(rep.results[0].local_mutated);
        assert!(rep.any_local_mutated());
    }

    #[test]
    fn review_19_corrupted_config_and_state_fail_loudly_without_overwriting() {
        let dir = TmpDir::new("r19-cfg");
        let cfg_path = dir.path().join("storage-sync.json");
        std::fs::write(&cfg_path, b"{not valid json").unwrap();
        let secrets = SecretStore::memory();
        assert!(MultiSyncConfig::try_load_from(&cfg_path, &secrets).is_err());
        assert_eq!(std::fs::read(&cfg_path).unwrap(), b"{not valid json");

        let (vault, state) = (TmpDir::new("r19-v"), TmpDir::new("r19-s"));
        vault.write("a.md", b"hello");
        let profile = SyncProfile { id: "p-r19".into(), name: "R19".into(), enabled: true, backend: BackendConfig::default() };
        let st_path = backend_state_path(state.path(), &profile.id);
        std::fs::create_dir_all(st_path.parent().unwrap()).unwrap();
        std::fs::write(&st_path, b"{corrupt state").unwrap();
        let remote = TestRemote::default();
        let err = sync_profile_with_backend(vault.path(), state.path(), &profile, &GlobalSyncSettings::default(), &remote, false).unwrap_err();
        assert!(matches!(err, SyncError::Local(_)), "got {err:?}");
        assert_eq!(std::fs::read(&st_path).unwrap(), b"{corrupt state");
    }

    #[test]
    fn delta_sync_repeat_sync_uses_single_change_request_handles_upsert_delete_and_reset() {
        struct MockDeltaRemote {
            inner: TestRemote,
            list_calls: AtomicUsize,
            delta_calls: AtomicUsize,
            changelog: Mutex<Vec<Vec<DeltaChange>>>,
            force_reset: AtomicBool,
        }
        impl MockDeltaRemote {
            fn push_change(&self, ch: DeltaChange) {
                self.changelog.lock().unwrap().push(vec![ch]);
            }
        }
        impl RemoteBackend for MockDeltaRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
                self.list_calls.fetch_add(1, Ordering::SeqCst);
                self.inner.list_objects()
            }
            fn supports_delta_sync(&self) -> bool { true }
            fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
                self.delta_calls.fetch_add(1, Ordering::SeqCst);
                let log = self.changelog.lock().unwrap();
                match cursor {
                    None => Ok(DeltaListing::Full {
                        objects: self.inner.list_objects()?,
                        cursor: log.len().to_string(),
                    }),
                    Some(tok) => {
                        if self.force_reset.swap(false, Ordering::SeqCst) {
                            return Ok(DeltaListing::Reset);
                        }
                        let idx: usize = tok.parse().unwrap_or(usize::MAX);
                        if idx > log.len() {
                            return Ok(DeltaListing::Reset);
                        }
                        let mut changes = Vec::new();
                        for batch in &log[idx..] {
                            changes.extend(batch.iter().cloned());
                        }
                        Ok(DeltaListing::Changes { changes, cursor: log.len().to_string() })
                    }
                }
            }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel) }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                let etag = self.inner.put_object(rel, bytes)?;
                self.push_change(DeltaChange::Upsert(RemoteObject {
                    key: rel.to_string(),
                    etag: etag.clone().unwrap_or_default(),
                    size: bytes.len() as u64,
                    mtime_ms: None,
                }));
                Ok(etag)
            }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                let etag = self.inner.put_object_with_mtime(rel, bytes, mtime_ms)?;
                self.push_change(DeltaChange::Upsert(RemoteObject {
                    key: rel.to_string(),
                    etag: etag.clone().unwrap_or_default(),
                    size: bytes.len() as u64,
                    mtime_ms,
                }));
                Ok(etag)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> {
                self.inner.delete_object(rel)?;
                self.push_change(DeltaChange::Delete(rel.to_string()));
                Ok(())
            }
        }

        let (vault, state) = (TmpDir::new("delta-v"), TmpDir::new("delta-s"));
        let remote = MockDeltaRemote {
            inner: TestRemote::default(),
            list_calls: AtomicUsize::new(0),
            delta_calls: AtomicUsize::new(0),
            changelog: Mutex::new(Vec::new()),
            force_reset: AtomicBool::new(false),
        };
        for d in 0..10 {
            for f in 0..5 {
                let rel = format!("dir{d}/doc{f}.md");
                remote.inner.insert(&rel, format!("init-{d}-{f}").as_bytes(), None);
            }
        }
        let profile = SyncProfile { id: "p-delta".into(), name: "Delta".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };

        let out1 = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out1.summary.downloaded, 50);
        assert_eq!(remote.list_calls.load(Ordering::SeqCst), 0);
        assert_eq!(remote.delta_calls.load(Ordering::SeqCst), 1);

        remote.delta_calls.store(0, Ordering::SeqCst);
        let etag_edit = remote.inner.put_object("dir3/doc2.md", b"updated-remote").unwrap().unwrap();
        remote.push_change(DeltaChange::Upsert(RemoteObject {
            key: "dir3/doc2.md".into(),
            etag: etag_edit,
            size: 14,
            mtime_ms: None,
        }));
        remote.inner.delete_object("dir7/doc4.md").unwrap();
        remote.push_change(DeltaChange::Delete("dir7/doc4.md".into()));

        let out2 = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(remote.delta_calls.load(Ordering::SeqCst), 1, "repeat sync must take exactly 1 delta request");
        assert_eq!(remote.list_calls.load(Ordering::SeqCst), 0);
        assert_eq!(out2.summary.downloaded, 1);
        assert_eq!(out2.summary.deleted_local, 1);
        assert_eq!(out2.summary.unchanged, 48);
        assert_eq!(std::fs::read(vault.path().join("dir3/doc2.md")).unwrap(), b"updated-remote");
        assert!(!vault.path().join("dir7/doc4.md").exists());

        remote.delta_calls.store(0, Ordering::SeqCst);
        remote.force_reset.store(true, Ordering::SeqCst);
        let out3 = sync_profile_with_backend(vault.path(), state.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out3.summary.unchanged, 49);
        assert_eq!(remote.delta_calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn parallel_sync_executes_uploads_and_downloads_concurrently() {
        struct ConcurrencyProbeRemote {
            inner: TestRemote,
            in_flight_put: AtomicUsize,
            max_put: AtomicUsize,
            in_flight_get: AtomicUsize,
            max_get: AtomicUsize,
        }
        impl RemoteBackend for ConcurrencyProbeRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
                let cur = self.in_flight_get.fetch_add(1, Ordering::SeqCst) + 1;
                self.max_get.fetch_max(cur, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(30));
                let res = self.inner.get_object(rel);
                self.in_flight_get.fetch_sub(1, Ordering::SeqCst);
                res
            }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.put_object_with_mtime(rel, bytes, None)
            }
            fn put_object_with_mtime(&self, rel: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
                let cur = self.in_flight_put.fetch_add(1, Ordering::SeqCst) + 1;
                self.max_put.fetch_max(cur, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(30));
                let res = self.inner.put_object_with_mtime(rel, bytes, mtime_ms);
                self.in_flight_put.fetch_sub(1, Ordering::SeqCst);
                res
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
        }

        let (va, sa) = (TmpDir::new("par-a"), TmpDir::new("par-sa"));
        let (vb, sb) = (TmpDir::new("par-b"), TmpDir::new("par-sb"));
        for i in 0..8 {
            va.write(&format!("f{i}.md"), format!("payload {i}").as_bytes());
        }
        let remote = ConcurrencyProbeRemote {
            inner: TestRemote::default(),
            in_flight_put: AtomicUsize::new(0),
            max_put: AtomicUsize::new(0),
            in_flight_get: AtomicUsize::new(0),
            max_get: AtomicUsize::new(0),
        };
        let profile = SyncProfile { id: "p-par".into(), name: "Par".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings { protect_modify_percentage: 100, ..Default::default() };

        let up = sync_profile_with_backend(va.path(), sa.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(up.summary.uploaded, 8);
        assert!(remote.max_put.load(Ordering::SeqCst) >= 2, "expected concurrent uploads, got max={}", remote.max_put.load(Ordering::SeqCst));

        let dl = sync_profile_with_backend(vb.path(), sb.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(dl.summary.downloaded, 8);
        assert!(remote.max_get.load(Ordering::SeqCst) >= 2, "expected concurrent downloads, got max={}", remote.max_get.load(Ordering::SeqCst));
    }

    #[test]
    fn delta_case_sensitivity_permanent_unsupported_and_e2ee_corrupted_delete_reset() {
        let mut entries = BTreeMap::new();
        entries.insert("Dir/a.md".into(), RemoteObject { key: "Dir/a.md".into(), etag: "e1".into(), size: 1, mtime_ms: None });
        entries.insert("dir/keep.md".into(), RemoteObject { key: "dir/keep.md".into(), etag: "e2".into(), size: 1, mtime_ms: None });
        apply_delta_changes(&mut entries, vec![DeltaChange::DeletePrefix("Dir/".into())], false);
        assert!(!entries.contains_key("Dir/a.md"));
        assert!(entries.contains_key("dir/keep.md"));

        apply_delta_changes(&mut entries, vec![DeltaChange::DeletePrefix("DIR/".into())], true);
        assert!(entries.is_empty());

        struct PermanentUnsupRemote {
            inner: TestRemote,
            delta_calls: AtomicUsize,
        }
        impl RemoteBackend for PermanentUnsupRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn supports_delta_sync(&self) -> bool { true }
            fn list_changes(&self, _cursor: Option<&str>) -> Result<DeltaListing, String> {
                self.delta_calls.fetch_add(1, Ordering::SeqCst);
                Ok(DeltaListing::UnsupportedPermanent)
            }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel) }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> { self.inner.put_object(rel, bytes) }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
        }

        let (v, s) = (TmpDir::new("perm-unsup-v"), TmpDir::new("perm-unsup-s"));
        v.write("a.md", b"hello");
        let remote = PermanentUnsupRemote { inner: TestRemote::default(), delta_calls: AtomicUsize::new(0) };
        let profile = SyncProfile { id: "p-perm".into(), name: "Perm".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings::default();
        sync_profile_with_backend(v.path(), s.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(remote.delta_calls.load(Ordering::SeqCst), 1);
        sync_profile_with_backend(v.path(), s.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(remote.delta_calls.load(Ordering::SeqCst), 1);

        struct LowercaseDeleteRemote {
            inner: TestRemote,
            enc_key: Mutex<String>,
        }
        impl RemoteBackend for LowercaseDeleteRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn supports_delta_sync(&self) -> bool { true }
            fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
                if cursor.is_none() {
                    Ok(DeltaListing::Full { objects: self.inner.list_objects()?, cursor: "c1".into() })
                } else {
                    let lowered = self.enc_key.lock().unwrap().to_lowercase();
                    Ok(DeltaListing::Changes { changes: vec![DeltaChange::Delete(lowered)], cursor: "c2".into() })
                }
            }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> { self.inner.get_object(rel) }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                if rel != CRYPT_HEADER_KEY {
                    *self.enc_key.lock().unwrap() = rel.to_string();
                }
                self.inner.put_object(rel, bytes)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
        }

        let raw = LowercaseDeleteRemote { inner: TestRemote::default(), enc_key: Mutex::new(String::new()) };
        let enc = EncryptedBackend::new(raw, "pass-123", true).unwrap();
        enc.put_object("Secret.md", b"classified").unwrap();
        let DeltaListing::Full { cursor, .. } = enc.list_changes(None).unwrap() else {
            panic!("expected Full");
        };
        assert!(matches!(enc.list_changes(Some(&cursor)).unwrap(), DeltaListing::Reset));
    }

    #[test]
    fn parallel_upload_precondition_conflict_keep_remote_refreshes_strong_etag() {
        struct RaceRemote {
            inner: TestRemote,
            fail_first_cond_put: AtomicBool,
            gets: AtomicUsize,
        }
        impl RemoteBackend for RaceRemote {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { self.inner.list_objects() }
            fn get_object(&self, rel: &str) -> Result<Vec<u8>, String> {
                self.gets.fetch_add(1, Ordering::SeqCst);
                self.inner.get_object(rel)
            }
            fn put_object(&self, rel: &str, bytes: &[u8]) -> Result<Option<String>, String> {
                self.inner.put_object(rel, bytes)
            }
            fn put_object_from_file_if_match(
                &self,
                rel: &str,
                src: &Path,
                mtime: Option<u64>,
                expected_etag: Option<&str>,
            ) -> Result<Option<String>, String> {
                if rel == "a.md"
                    && expected_etag.is_some()
                    && self.fail_first_cond_put.swap(false, Ordering::SeqCst)
                {
                    self.inner.put_object("a.md", b"device-b-winner")?;
                    return Err(format!("{PRECONDITION_FAILED_MARKER} concurrent update (HTTP 412)"));
                }
                let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
                self.inner.put_object_with_mtime(rel, &bytes, mtime)
            }
            fn delete_object(&self, rel: &str) -> Result<(), String> { self.inner.delete_object(rel) }
        }

        let (v, s) = (TmpDir::new("par-precond-v"), TmpDir::new("par-precond-s"));
        v.write("a.md", b"v1");
        v.write("b.md", b"v1");
        let remote = RaceRemote {
            inner: TestRemote::default(),
            fail_first_cond_put: AtomicBool::new(false),
            gets: AtomicUsize::new(0),
        };
        let profile = SyncProfile { id: "p-race".into(), name: "Race".into(), enabled: true, backend: BackendConfig::default() };
        let settings = GlobalSyncSettings {
            conflict: ConflictStrategy::KeepRemote,
            ..Default::default()
        };
        sync_profile_with_backend(v.path(), s.path(), &profile, &settings, &remote, false).unwrap();

        v.write("a.md", b"device-a-edit");
        v.write("b.md", b"device-a-edit-b");
        remote.fail_first_cond_put.store(true, Ordering::SeqCst);
        let out = sync_profile_with_backend(v.path(), s.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.downloaded, 1);
        assert_eq!(out.summary.uploaded, 1);
        assert_eq!(std::fs::read(v.path().join("a.md")).unwrap(), b"device-b-winner");

        let saved = try_load_backend_state(s.path(), v.path(), &profile.id).unwrap();
        let etag = &saved.files["a.md"].remote_etag;
        assert!(!etag.is_empty() && !is_weak_size_only_etag(etag), "expected refreshed strong ETag, got {etag:?}");

        let gets_before = remote.gets.load(Ordering::SeqCst);
        let out2 = sync_profile_with_backend(v.path(), s.path(), &profile, &settings, &remote, false).unwrap();
        assert_eq!(out2.summary.unchanged, 2);
        assert_eq!(out2.summary.downloaded, 0);
        assert_eq!(remote.gets.load(Ordering::SeqCst), gets_before);
    }
}
