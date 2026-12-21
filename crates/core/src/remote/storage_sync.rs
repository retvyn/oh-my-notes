use super::crypt::{self, CRYPT_HEADER_KEY, EncryptedBackend};
use super::dropbox::DropboxClient;
use super::gdrive::GoogleDriveClient;
use super::onedrive::OneDriveClient;
use super::s3::{S3Client, S3Config};
use super::webdav::{WebDavClient, WebDavConfig};
use super::{proxy, safe_path};
use crate::merge_file::{FileMerge, Kind, merge_file};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_HTTP_BODY: u64 = 110 * 1024 * 1024;
const CONFIG_FILE: &str = "storage-sync.json";
const STATE_FILE: &str = "storage-sync-state.json";
const STORAGE_KEYCHAIN_SERVICE: &str = "app.ohmynotes.storage-sync";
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

impl GoogleDriveConfig {
    pub fn effective_client_id(&self) -> String {
        let own = self.client_id.trim();
        if !own.is_empty() {
            return own.to_string();
        }
        option_env!("OH_MY_NOTES_GDRIVE_CLIENT_ID")
            .or(option_env!("OH_MY_NOTE_GDRIVE_CLIENT_ID"))
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub fn effective_drive_id(&self) -> Option<&str> {
        (!self.use_app_data)
            .then(|| self.drive_id.trim())
            .filter(|s| !s.is_empty())
    }

    pub fn effective_root_folder_id(&self) -> Option<&str> {
        (!self.use_app_data)
            .then(|| self.root_folder_id.trim())
            .filter(|s| !s.is_empty())
    }

    pub fn is_shared_drive(&self) -> bool {
        self.effective_drive_id().is_some()
    }

    pub fn has_explicit_folder(&self) -> bool {
        self.effective_root_folder_id().is_some()
    }

    pub fn normalized_remote_path(&self) -> String {
        let p = self.remote_path.trim().trim_matches('/');
        if p.is_empty() {
            if self.effective_drive_id().is_none() && self.effective_root_folder_id().is_none() {
                "OhMyNotes".to_string()
            } else {
                String::new()
            }
        } else {
            p.to_string()
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_remote_rel_path(&self.remote_path, "Google Drive")?;
        let did = self.drive_id.trim();
        if did.chars().any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#')) {
            return Err("Google Drive Shared Drive ID contains invalid characters".to_string());
        }
        let rid = self.root_folder_id.trim();
        if rid.chars().any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#')) {
            return Err("Google Drive folder ID contains invalid characters".to_string());
        }
        Ok(())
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
        Self {
            client_id: String::new(),
            tenant: String::new(),
            remote_path: "OhMyNotes".to_string(),
            use_app_folder: true,
            account_email: String::new(),
        }
    }
}

impl OneDriveConfig {
    pub fn effective_client_id(&self) -> String {
        let own = self.client_id.trim();
        if !own.is_empty() {
            return own.to_string();
        }
        option_env!("OH_MY_NOTES_ONEDRIVE_CLIENT_ID")
            .or(option_env!("OH_MY_NOTE_ONEDRIVE_CLIENT_ID"))
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub fn effective_tenant(&self) -> String {
        let t = self.tenant.trim();
        if t.is_empty() { "common".to_string() } else { t.to_string() }
    }

    pub fn normalized_remote_path(&self) -> String {
        self.remote_path.trim().trim_matches('/').to_string()
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_remote_rel_path(&self.remote_path, "OneDrive")?;
        let t = self.tenant.trim();
        if t.chars().any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#')) {
            return Err("OneDrive tenant contains invalid characters".to_string());
        }
        Ok(())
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
        Self {
            client_id: String::new(),
            remote_path: String::new(),
            redirect_port: 53682,
            account_email: String::new(),
        }
    }
}

impl DropboxConfig {
    pub fn effective_client_id(&self) -> String {
        let own = self.client_id.trim();
        if !own.is_empty() {
            return own.to_string();
        }
        option_env!("OH_MY_NOTES_DROPBOX_CLIENT_ID")
            .or(option_env!("OH_MY_NOTE_DROPBOX_CLIENT_ID"))
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub fn normalized_remote_path(&self) -> String {
        let p = self.remote_path.trim().trim_matches('/');
        if p.is_empty() { String::new() } else { format!("/{p}") }
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_remote_rel_path(&self.remote_path, "Dropbox")
    }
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
        }
    }
}

impl GlobalSyncSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.protect_modify_percentage == 0 || self.protect_modify_percentage > 100 {
            return Err("protect_modify_percentage must be between 1 and 100".to_string());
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

    fn read_file_map(path: &Path) -> BTreeMap<String, String> {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write_file_map(path: &Path, map: &BTreeMap<String, String>) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create secrets dir {}: {e}", parent.display()))?;
        }
        let bytes = serde_json::to_vec_pretty(map).map_err(|e| format!("serialize secrets: {e}"))?;
        crate::store::write_atomic(path, &bytes).map_err(|e| format!("write secrets {}: {e}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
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
            SecretKind::Memory(m) => {
                let g = m.lock().unwrap_or_else(|e| e.into_inner());
                Ok(g.get(&acct).filter(|v| !v.is_empty()).cloned())
            }
            SecretKind::FileOnly { file, lock } => {
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                Ok(Self::read_file_map(file).get(&acct).filter(|v| !v.is_empty()).cloned())
            }
            SecretKind::Keychain { fallback, lock } => {
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                if let Some(entry) = Self::keychain_entry(&acct)
                    && let Ok(val) = entry.get_password()
                    && !val.is_empty()
                {
                    return Ok(Some(val));
                }
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                if let Some(entry) = Self::legacy_keychain_entry(&acct)
                    && let Ok(val) = entry.get_password()
                    && !val.is_empty()
                {
                    return Ok(Some(val));
                }
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                Ok(Self::read_file_map(fallback).get(&acct).filter(|v| !v.is_empty()).cloned())
            }
        }
    }

    pub fn set(&self, backend_id: &str, field: &str, value: &str) -> Result<(), String> {
        if value.is_empty() {
            return self.delete(backend_id, field);
        }
        let acct = Self::account_key(backend_id, field);
        match &self.kind {
            SecretKind::Memory(m) => {
                m.lock().unwrap_or_else(|e| e.into_inner()).insert(acct, value.to_string());
                Ok(())
            }
            SecretKind::FileOnly { file, lock } => {
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                let mut map = Self::read_file_map(file);
                map.insert(acct, value.to_string());
                Self::write_file_map(file, &map)
            }
            SecretKind::Keychain { fallback, lock } => {
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                if let Some(entry) = Self::keychain_entry(&acct)
                    && entry.set_password(value).is_ok()
                {
                    let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if fallback.exists() {
                        let mut map = Self::read_file_map(fallback);
                        if map.remove(&acct).is_some() {
                            let _ = Self::write_file_map(fallback, &map);
                        }
                    }
                    return Ok(());
                }
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                let mut map = Self::read_file_map(fallback);
                map.insert(acct, value.to_string());
                Self::write_file_map(fallback, &map)
            }
        }
    }

    pub fn delete(&self, backend_id: &str, field: &str) -> Result<(), String> {
        let acct = Self::account_key(backend_id, field);
        match &self.kind {
            SecretKind::Memory(m) => {
                m.lock().unwrap_or_else(|e| e.into_inner()).remove(&acct);
                Ok(())
            }
            SecretKind::FileOnly { file, lock } => {
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                if !file.exists() { return Ok(()); }
                let mut map = Self::read_file_map(file);
                if map.remove(&acct).is_some() {
                    Self::write_file_map(file, &map)?;
                }
                Ok(())
            }
            SecretKind::Keychain { fallback, lock } => {
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                if let Some(entry) = Self::keychain_entry(&acct) {
                    let _ = entry.delete_credential();
                }
                #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
                if let Some(entry) = Self::legacy_keychain_entry(&acct) {
                    let _ = entry.delete_credential();
                }
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                if fallback.exists() {
                    let mut map = Self::read_file_map(fallback);
                    if map.remove(&acct).is_some() {
                        Self::write_file_map(fallback, &map)?;
                    }
                }
                Ok(())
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
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create config dir {}: {e}", parent.display()))?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| format!("serialize storage sync config: {e}"))?;
        crate::store::write_atomic(path, &bytes).map_err(|e| format!("save storage sync config: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteObject {
    pub key: String,
    pub etag: String,
    pub size: u64,
    pub mtime_ms: Option<u64>,
}

pub trait RemoteBackend {
    fn test_connection(&self) -> Result<(), String>;
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String>;
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String>;
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String>;
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], _mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.put_object(rel_path, bytes)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String>;
    fn head_mtime(&self, _rel_path: &str) -> Result<Option<u64>, String> {
        Ok(None)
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
}

pub fn state_path(library_dir: &Path) -> PathBuf {
    library_dir.join(crate::store::INTERNAL).join(STATE_FILE)
}

pub fn test_s3(cfg: &S3Config) -> Result<(), String> {
    S3Client::new(cfg.clone())?.test_connection()
}

pub fn test_webdav(cfg: &WebDavConfig) -> Result<(), String> {
    WebDavClient::new(cfg.clone())?.test_connection()
}

const SYNC_IMPORT_URI_PREFIX: &str = "ohmynotes://sync-import?";
const EXPORT_BUNDLE_FORMAT: &str = "ohmynote-sync-config";
const EXPORT_BUNDLE_VERSION: u32 = 2;
const PROTECT_MIN_TOTAL: usize = 10;
const PROTECT_MIN_AFFECTED: usize = 5;
const MAX_BASE_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;
const LEGACY_S3_ID: &str = "legacy-s3";
const LEGACY_WEBDAV_ID: &str = "legacy-webdav";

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

    pub fn load_from(path: &Path, secrets: &SecretStore) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return Self::default();
        };
        let is_multi = val.get("version").and_then(|v| v.as_u64()).is_some_and(|v| v >= 2)
            || val.get("profiles").is_some();
        let mut cfg = if is_multi {
            let has_global = val.get("settings").is_some();
            let mut parsed = serde_json::from_value::<MultiSyncConfig>(val.clone()).unwrap_or_default();
            if !has_global {
                Self::migrate_v2_settings(&val, &mut parsed);
            }
            parsed
        } else {
            let v1 = serde_json::from_value::<StorageSyncConfig>(val).unwrap_or_default();
            Self::from_v1(&v1)
        };
        cfg.version = MULTI_CONFIG_VERSION;
        cfg.hydrate_secrets(secrets);
        cfg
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
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create config dir {}: {e}", parent.display()))?;
        }
        let bytes = serde_json::to_vec_pretty(&sanitized).map_err(|e| format!("serialize multi sync config: {e}"))?;
        crate::store::write_atomic(path, &bytes).map_err(|e| format!("save multi sync config: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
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

fn bases_dir(state_root: &Path) -> PathBuf {
    state_root.join("bases")
}

pub fn load_backend_state(state_root: &Path, library_dir: &Path, backend_id: &str) -> BackendState {
    let path = backend_state_path(state_root, backend_id);
    if let Ok(bytes) = std::fs::read(&path)
        && let Ok(st) = serde_json::from_slice::<BackendState>(&bytes)
    {
        return st;
    }
    if matches!(backend_id, LEGACY_S3_ID | LEGACY_WEBDAV_ID) {
        let legacy = load_state(library_dir);
        if !legacy.is_empty() {
            return BackendState {
                files: legacy.into_iter().collect(),
                ..Default::default()
            };
        }
    }
    BackendState::default()
}

pub fn save_backend_state(state_root: &Path, backend_id: &str, state: &BackendState) -> Result<(), String> {
    let path = backend_state_path(state_root, backend_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create backend state dir {}: {e}", parent.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("serialize backend state: {e}"))?;
    crate::store::write_atomic(&path, &bytes).map_err(|e| format!("save backend state: {e}"))
}

pub fn load_all_backend_states(state_root: &Path, library_dir: &Path, cfg: &MultiSyncConfig) -> BTreeMap<BackendId, BackendState> {
    cfg.profiles
        .iter()
        .map(|p| (p.id.clone(), load_backend_state(state_root, library_dir, &p.id)))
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

pub fn plan_sync(
    local_files: &BTreeMap<String, LocalEntry>,
    remote_files: &BTreeMap<String, RemoteObject>,
    prev_state: &BTreeMap<String, SyncedFile>,
    direction: SyncDirection,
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

        let kind = match direction {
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
                    if etag_matches(&r.etag, &p.remote_etag) {
                        SyncOpKind::DeleteRemote
                    } else {
                        SyncOpKind::Download { overwrite: false }
                    }
                }
                (Some(l), Some(r), Some(p)) => {
                    let lc = l.sha256 != p.local_sha256;
                    let rc = !etag_matches(&r.etag, &p.remote_etag);
                    match (lc, rc) {
                        (false, false) => SyncOpKind::Unchanged,
                        (true, false) => SyncOpKind::Upload { overwrite: true },
                        (false, true) => SyncOpKind::Download { overwrite: true },
                        (true, true) => SyncOpKind::Conflict,
                    }
                }
                (Some(_), Some(_), None) => SyncOpKind::Conflict,
            },
            SyncDirection::IncrementalPushOnly => match (local, remote, prev) {
                (Some(_), None, _) => SyncOpKind::Upload { overwrite: false },
                (Some(l), Some(r), Some(p)) => {
                    let lc = l.sha256 != p.local_sha256;
                    let rc = !etag_matches(&r.etag, &p.remote_etag);
                    if lc || rc {
                        SyncOpKind::Upload { overwrite: true }
                    } else {
                        SyncOpKind::Unchanged
                    }
                }
                (Some(_), Some(_), None) => SyncOpKind::Upload { overwrite: true },
                (None, _, _) => SyncOpKind::Skip,
            },
            SyncDirection::IncrementalPushAndDelete => match (local, remote, prev) {
                (Some(_), None, _) => SyncOpKind::Upload { overwrite: false },
                (None, Some(_), _) => SyncOpKind::DeleteRemote,
                (Some(l), Some(r), Some(p)) => {
                    let lc = l.sha256 != p.local_sha256;
                    let rc = !etag_matches(&r.etag, &p.remote_etag);
                    if lc || rc {
                        SyncOpKind::Upload { overwrite: true }
                    } else {
                        SyncOpKind::Unchanged
                    }
                }
                (Some(_), Some(_), None) => SyncOpKind::Upload { overwrite: true },
                (None, None, _) => SyncOpKind::Skip,
            },
            SyncDirection::IncrementalPullOnly => match (local, remote, prev) {
                (None, Some(_), _) => SyncOpKind::Download { overwrite: false },
                (Some(l), Some(r), Some(p)) => {
                    let lc = l.sha256 != p.local_sha256;
                    let rc = !etag_matches(&r.etag, &p.remote_etag);
                    if lc || rc {
                        SyncOpKind::Download { overwrite: true }
                    } else {
                        SyncOpKind::Unchanged
                    }
                }
                (Some(_), Some(_), None) => SyncOpKind::Download { overwrite: true },
                (_, None, _) => SyncOpKind::Skip,
            },
            SyncDirection::IncrementalPullAndDelete => match (local, remote, prev) {
                (None, Some(_), _) => SyncOpKind::Download { overwrite: false },
                (Some(_), None, _) => SyncOpKind::DeleteLocal,
                (Some(l), Some(r), Some(p)) => {
                    let lc = l.sha256 != p.local_sha256;
                    let rc = !etag_matches(&r.etag, &p.remote_etag);
                    if lc || rc {
                        SyncOpKind::Download { overwrite: true }
                    } else {
                        SyncOpKind::Unchanged
                    }
                }
                (Some(_), Some(_), None) => SyncOpKind::Download { overwrite: true },
                (None, None, _) => SyncOpKind::Skip,
            },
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
    if plan.prev_count == 0 && (plan.local_count == 0 || plan.remote_count == 0) {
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
    if crate::objects::recording(library_dir) && crate::objects::recorded(rel) {
        crate::objects::before_sync(library_dir, rel, existing_bytes);
    }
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

fn resolve_remote_mtime(backend: &dyn RemoteBackend, rel: &str, obj: &RemoteObject, accurate_mtime: bool) -> Option<u64> {
    if accurate_mtime
        && let Ok(Some(hm)) = backend.head_mtime(rel)
    {
        return Some(hm);
    }
    obj.mtime_ms
}

fn scan_local_files_fast(
    root: &Path,
    prev: &BTreeMap<String, SyncedFile>,
    sync_underscore: bool,
) -> Result<BTreeMap<String, LocalEntry>, String> {
    let now_ms = crate::time::now_ms();
    let mut out = BTreeMap::new();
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
            } else if ft.is_file() && is_syncable_rel_with(&rel, sync_underscore) {
                let meta = entry.metadata().map_err(|e| format!("stat local file {rel}: {e}"))?;
                let size = meta.len();
                let mtime_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                let cached = prev.get(&rel).filter(|p| {
                    p.local_size == size
                        && p.local_mtime_ms == mtime_ms
                        && mtime_ms > 0
                        && now_ms.saturating_sub(mtime_ms) > 2_000
                        && !p.local_sha256.is_empty()
                });
                let sha256 = match cached {
                    Some(p) => p.local_sha256.clone(),
                    None => {
                        let bytes = std::fs::read(entry.path()).map_err(|e| format!("read local file {rel}: {e}"))?;
                        sha256_hex(&bytes)
                    }
                };
                out.insert(rel, LocalEntry { sha256, size, mtime_ms });
            }
        }
    }
    Ok(out)
}

pub fn sync_profile_with_backend(
    library_dir: &Path,
    state_root: &Path,
    profile: &SyncProfile,
    settings: &GlobalSyncSettings,
    backend: &dyn RemoteBackend,
    override_protect: bool,
) -> Result<SyncOutcome, SyncError> {
    if !library_dir.is_dir() {
        return Err(SyncError::Local(format!("library directory does not exist: {}", library_dir.display())));
    }
    settings.validate().map_err(SyncError::ConfigInvalid)?;
    crate::writers::flush(library_dir);
    crate::table::sqlite::checkpoint_wal_dir(library_dir);

    let mut bstate = load_backend_state(state_root, library_dir, &profile.id);
    let prev_state = bstate.files.clone();
    let sync_underscore = settings.sync_underscore_items;
    let record_err = |bstate: &mut BackendState, e: SyncError| -> SyncError {
        bstate.last_error = Some(e.to_string());
        bstate.last_error_at = Some(crate::time::now());
        let _ = save_backend_state(state_root, &profile.id, bstate);
        e
    };
    let local_files = match scan_local_files_fast(library_dir, &prev_state, sync_underscore) {
        Ok(f) => f,
        Err(e) => return Err(record_err(&mut bstate, SyncError::Local(e))),
    };
    let remote_list = match backend.list_objects() {
        Ok(list) => list,
        Err(e) => return Err(record_err(&mut bstate, classify_backend_error(e))),
    };
    let mut remote_files: BTreeMap<String, RemoteObject> = BTreeMap::new();
    for obj in remote_list {
        let key = obj.key.trim_start_matches('/').to_string();
        if !is_syncable_rel_with(&key, sync_underscore) { continue; }
        let mut etag = normalize_etag(&obj.etag);
        if etag.is_empty() {
            etag = format!("sz:{}", obj.size);
        }
        remote_files.insert(key.clone(), RemoteObject { key, etag, size: obj.size, mtime_ms: obj.mtime_ms });
    }

    let plan = plan_sync(&local_files, &remote_files, &prev_state, settings.direction);
    if let Err(e) = check_protect_threshold(&plan, settings.protect_modify_percentage, override_protect) {
        return Err(record_err(&mut bstate, e));
    }

    let mut outcome = SyncOutcome::default();
    let mut next_files: BTreeMap<String, SyncedFile> = prev_state
        .iter()
        .filter(|(k, _)| is_syncable_rel_with(k, sync_underscore))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut state_dirty = next_files.len() != prev_state.len();
    let mut missing_etag_uploads: Vec<(String, String, u64, u64, Option<u64>)> = Vec::new();
    let conflict_ts = format_conflict_ts(crate::time::now());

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
                           local: &LocalEntry,
                           local_bytes: &[u8],
                           r: &RemoteObject,
                           remote_bytes: &[u8],
                           remote_sha: &str,
                           write_primary: Option<&[u8]>,
                           outcome: &mut SyncOutcome,
                           next_files: &mut BTreeMap<String, SyncedFile>,
                           missing: &mut Vec<(String, String, u64, u64, Option<u64>)>|
     -> Result<(), SyncError> {
        let (primary_bytes, primary_sha, primary_mtime) = match write_primary {
            Some(pb) if pb != local_bytes => {
                let m = write_local_file_timed(library_dir, rel, pb, None, false).map_err(SyncError::Local)?;
                outcome.local_mutated = true;
                (pb.to_vec(), sha256_hex(pb), m)
            }
            _ => (local_bytes.to_vec(), local.sha256.clone(), local.mtime_ms),
        };
        let crel = write_conflict_copy(library_dir, rel, &conflict_ts, remote_bytes).map_err(SyncError::Local)?;
        let cmtime = rel_to_path(library_dir, &crel)
            .ok()
            .and_then(|p| crate::vfs::modified_ms(&p))
            .unwrap_or_else(crate::time::now_ms);
        outcome.summary.conflicts += 1;
        outcome.local_mutated = true;
        let conflict_uploaded = match upload_bytes_timed(backend, &crel, remote_bytes, cmtime, settings.accurate_mtime) {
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
                true
            }
            Err(_) => false,
        };
        if conflict_uploaded {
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
                }
                Err(_) => {
                    next_files.insert(rel.to_string(), SyncedFile {
                        local_sha256: remote_sha.to_string(),
                        remote_etag: r.etag.clone(),
                        local_size: remote_bytes.len() as u64,
                        local_mtime_ms: local.mtime_ms,
                        remote_mtime_ms: r.mtime_ms,
                    });
                }
            }
        } else {
            next_files.insert(rel.to_string(), SyncedFile {
                local_sha256: remote_sha.to_string(),
                remote_etag: r.etag.clone(),
                local_size: remote_bytes.len() as u64,
                local_mtime_ms: local.mtime_ms,
                remote_mtime_ms: r.mtime_ms,
            });
        }
        Ok(())
    };

    let loop_res: Result<(), SyncError> = (|| {
        for op in &plan.ops {
            let rel = &op.rel;
            let local = local_files.get(rel);
            let remote = remote_files.get(rel);
            let prev = prev_state.get(rel);
            match op.kind {
                SyncOpKind::Skip => {
                    if local.is_none() && remote.is_none() && next_files.remove(rel).is_some() {
                        state_dirty = true;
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
                            remote_mtime_ms: r.mtime_ms,
                        });
                    }
                }
                SyncOpKind::Upload { .. } => {
                    let Some(l) = local else { continue };
                    let path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                    let bytes = std::fs::read(&path).map_err(|e| SyncError::Local(format!("read {rel}: {e}")))?;
                    let etag = upload_bytes_timed(backend, rel, &bytes, l.mtime_ms, settings.accurate_mtime)
                        .map_err(classify_backend_error)?;
                    save_base(state_root, rel, &l.sha256, &bytes);
                    outcome.summary.uploaded += 1;
                    outcome.remote_mutated = true;
                    record_upload(
                        rel.clone(),
                        l.sha256.clone(),
                        l.size,
                        l.mtime_ms,
                        Some(l.mtime_ms),
                        etag,
                        &mut next_files,
                        &mut missing_etag_uploads,
                    );
                    state_dirty = true;
                }
                SyncOpKind::Download { overwrite } => {
                    let Some(r) = remote else { continue };
                    let bytes = backend.get_object(rel).map_err(classify_backend_error)?;
                    let remote_sha = sha256_hex(&bytes);
                    if let Some(l) = local && l.sha256 == remote_sha {
                        outcome.summary.unchanged += 1;
                        save_base(state_root, rel, &remote_sha, &bytes);
                        next_files.insert(rel.clone(), SyncedFile {
                            local_sha256: remote_sha,
                            remote_etag: r.etag.clone(),
                            local_size: l.size,
                            local_mtime_ms: l.mtime_ms,
                            remote_mtime_ms: r.mtime_ms,
                        });
                        state_dirty = true;
                        continue;
                    }
                    if overwrite && let Ok(path) = rel_to_path(library_dir, rel) && let Ok(old) = std::fs::read(&path) {
                        snapshot_before_overwrite(library_dir, rel, &old);
                    }
                    let lmtime = write_local_file_timed(library_dir, rel, &bytes, r.mtime_ms, settings.accurate_mtime)
                        .map_err(SyncError::Local)?;
                    save_base(state_root, rel, &remote_sha, &bytes);
                    outcome.summary.downloaded += 1;
                    outcome.local_mutated = true;
                    next_files.insert(rel.clone(), SyncedFile {
                        local_sha256: remote_sha,
                        remote_etag: r.etag.clone(),
                        local_size: bytes.len() as u64,
                        local_mtime_ms: lmtime,
                        remote_mtime_ms: r.mtime_ms,
                    });
                    state_dirty = true;
                }
                SyncOpKind::DeleteLocal => {
                    if let Ok(path) = rel_to_path(library_dir, rel) && let Ok(old) = std::fs::read(&path) {
                        snapshot_before_overwrite(library_dir, rel, &old);
                    }
                    delete_local_file(library_dir, rel).map_err(SyncError::Local)?;
                    outcome.summary.deleted_local += 1;
                    outcome.local_mutated = true;
                    next_files.remove(rel);
                    state_dirty = true;
                }
                SyncOpKind::DeleteRemote => {
                    backend.delete_object(rel).map_err(classify_backend_error)?;
                    outcome.summary.deleted_remote += 1;
                    outcome.remote_mutated = true;
                    next_files.remove(rel);
                    state_dirty = true;
                }
                SyncOpKind::Conflict => {
                    let (Some(l), Some(r)) = (local, remote) else { continue };
                    let remote_bytes = backend.get_object(rel).map_err(classify_backend_error)?;
                    let remote_sha = sha256_hex(&remote_bytes);
                    if remote_sha == l.sha256 {
                        outcome.summary.unchanged += 1;
                        save_base(state_root, rel, &remote_sha, &remote_bytes);
                        next_files.insert(rel.clone(), SyncedFile {
                            local_sha256: l.sha256.clone(),
                            remote_etag: r.etag.clone(),
                            local_size: l.size,
                            local_mtime_ms: l.mtime_ms,
                            remote_mtime_ms: r.mtime_ms,
                        });
                        state_dirty = true;
                        continue;
                    }
                    let path = rel_to_path(library_dir, rel).map_err(SyncError::Local)?;
                    let local_bytes = std::fs::read(&path).map_err(|e| SyncError::Local(format!("read {rel}: {e}")))?;
                    match settings.conflict {
                        ConflictStrategy::SmartMerge => {
                            let kind = Kind::of_name(rel);
                            let base_bytes = if kind != Kind::Other {
                                prev.and_then(|p| load_base(state_root, &p.local_sha256))
                            } else {
                                None
                            };
                            if kind != Kind::Other {
                                match merge_file(base_bytes.as_deref(), &local_bytes, &remote_bytes, kind) {
                                    FileMerge::Clean(merged) => {
                                        let msha = sha256_hex(&merged);
                                        let lmtime = if merged != local_bytes {
                                            snapshot_before_overwrite(library_dir, rel, &local_bytes);
                                            let t = write_local_file_timed(library_dir, rel, &merged, None, false)
                                                .map_err(SyncError::Local)?;
                                            outcome.local_mutated = true;
                                            t
                                        } else {
                                            l.mtime_ms
                                        };
                                        save_base(state_root, rel, &msha, &merged);
                                        if merged != remote_bytes {
                                            let etag = upload_bytes_timed(backend, rel, &merged, lmtime, settings.accurate_mtime)
                                                .map_err(classify_backend_error)?;
                                            outcome.remote_mutated = true;
                                            record_upload(
                                                rel.clone(),
                                                msha,
                                                merged.len() as u64,
                                                lmtime,
                                                Some(lmtime),
                                                etag,
                                                &mut next_files,
                                                &mut missing_etag_uploads,
                                            );
                                        } else {
                                            next_files.insert(rel.clone(), SyncedFile {
                                                local_sha256: msha,
                                                remote_etag: r.etag.clone(),
                                                local_size: merged.len() as u64,
                                                local_mtime_ms: lmtime,
                                                remote_mtime_ms: r.mtime_ms,
                                            });
                                        }
                                        outcome.merged += 1;
                                    }
                                    FileMerge::Conflicts { merged, .. } => {
                                        apply_keep_both(
                                            rel, l, &local_bytes, r, &remote_bytes, &remote_sha,
                                            Some(&merged), &mut outcome, &mut next_files, &mut missing_etag_uploads,
                                        )?;
                                    }
                                }
                            } else {
                                apply_keep_both(
                                    rel, l, &local_bytes, r, &remote_bytes, &remote_sha,
                                    None, &mut outcome, &mut next_files, &mut missing_etag_uploads,
                                )?;
                            }
                        }
                        ConflictStrategy::KeepBoth => {
                            apply_keep_both(
                                rel, l, &local_bytes, r, &remote_bytes, &remote_sha,
                                None, &mut outcome, &mut next_files, &mut missing_etag_uploads,
                            )?;
                        }
                        ConflictStrategy::KeepNewer => {
                            let rm = resolve_remote_mtime(backend, rel, r, settings.accurate_mtime);
                            match rm {
                                Some(rt) if rt > l.mtime_ms => {
                                    snapshot_before_overwrite(library_dir, rel, &local_bytes);
                                    let lmtime = write_local_file_timed(library_dir, rel, &remote_bytes, Some(rt), settings.accurate_mtime)
                                        .map_err(SyncError::Local)?;
                                    save_base(state_root, rel, &remote_sha, &remote_bytes);
                                    outcome.summary.downloaded += 1;
                                    outcome.local_mutated = true;
                                    next_files.insert(rel.clone(), SyncedFile {
                                        local_sha256: remote_sha,
                                        remote_etag: r.etag.clone(),
                                        local_size: remote_bytes.len() as u64,
                                        local_mtime_ms: lmtime,
                                        remote_mtime_ms: Some(rt),
                                    });
                                }
                                Some(rt) if l.mtime_ms > rt => {
                                    let etag = upload_bytes_timed(backend, rel, &local_bytes, l.mtime_ms, settings.accurate_mtime)
                                        .map_err(classify_backend_error)?;
                                    save_base(state_root, rel, &l.sha256, &local_bytes);
                                    outcome.summary.uploaded += 1;
                                    outcome.remote_mutated = true;
                                    record_upload(
                                        rel.clone(),
                                        l.sha256.clone(),
                                        l.size,
                                        l.mtime_ms,
                                        Some(l.mtime_ms),
                                        etag,
                                        &mut next_files,
                                        &mut missing_etag_uploads,
                                    );
                                }
                                _ => {
                                    apply_keep_both(
                                        rel, l, &local_bytes, r, &remote_bytes, &remote_sha,
                                        None, &mut outcome, &mut next_files, &mut missing_etag_uploads,
                                    )?;
                                }
                            }
                        }
                        ConflictStrategy::KeepLarger => {
                            if local_bytes.len() > remote_bytes.len() {
                                let etag = upload_bytes_timed(backend, rel, &local_bytes, l.mtime_ms, settings.accurate_mtime)
                                    .map_err(classify_backend_error)?;
                                save_base(state_root, rel, &l.sha256, &local_bytes);
                                outcome.summary.uploaded += 1;
                                outcome.remote_mutated = true;
                                record_upload(
                                    rel.clone(),
                                    l.sha256.clone(),
                                    l.size,
                                    l.mtime_ms,
                                    Some(l.mtime_ms),
                                    etag,
                                    &mut next_files,
                                    &mut missing_etag_uploads,
                                );
                            } else if remote_bytes.len() > local_bytes.len() {
                                snapshot_before_overwrite(library_dir, rel, &local_bytes);
                                let lmtime = write_local_file_timed(library_dir, rel, &remote_bytes, r.mtime_ms, settings.accurate_mtime)
                                    .map_err(SyncError::Local)?;
                                save_base(state_root, rel, &remote_sha, &remote_bytes);
                                outcome.summary.downloaded += 1;
                                outcome.local_mutated = true;
                                next_files.insert(rel.clone(), SyncedFile {
                                    local_sha256: remote_sha,
                                    remote_etag: r.etag.clone(),
                                    local_size: remote_bytes.len() as u64,
                                    local_mtime_ms: lmtime,
                                    remote_mtime_ms: r.mtime_ms,
                                });
                            } else {
                                let rm = resolve_remote_mtime(backend, rel, r, settings.accurate_mtime);
                                if rm.is_some_and(|rt| rt > l.mtime_ms) {
                                    snapshot_before_overwrite(library_dir, rel, &local_bytes);
                                    let lmtime = write_local_file_timed(library_dir, rel, &remote_bytes, rm, settings.accurate_mtime)
                                        .map_err(SyncError::Local)?;
                                    save_base(state_root, rel, &remote_sha, &remote_bytes);
                                    outcome.summary.downloaded += 1;
                                    outcome.local_mutated = true;
                                    next_files.insert(rel.clone(), SyncedFile {
                                        local_sha256: remote_sha,
                                        remote_etag: r.etag.clone(),
                                        local_size: remote_bytes.len() as u64,
                                        local_mtime_ms: lmtime,
                                        remote_mtime_ms: rm,
                                    });
                                } else if rm.is_some_and(|rt| l.mtime_ms > rt) {
                                    let etag = upload_bytes_timed(backend, rel, &local_bytes, l.mtime_ms, settings.accurate_mtime)
                                        .map_err(classify_backend_error)?;
                                    save_base(state_root, rel, &l.sha256, &local_bytes);
                                    outcome.summary.uploaded += 1;
                                    outcome.remote_mutated = true;
                                    record_upload(
                                        rel.clone(),
                                        l.sha256.clone(),
                                        l.size,
                                        l.mtime_ms,
                                        Some(l.mtime_ms),
                                        etag,
                                        &mut next_files,
                                        &mut missing_etag_uploads,
                                    );
                                } else {
                                    apply_keep_both(
                                        rel, l, &local_bytes, r, &remote_bytes, &remote_sha,
                                        None, &mut outcome, &mut next_files, &mut missing_etag_uploads,
                                    )?;
                                }
                            }
                        }
                        ConflictStrategy::KeepLocal => {
                            let etag = upload_bytes_timed(backend, rel, &local_bytes, l.mtime_ms, settings.accurate_mtime)
                                .map_err(classify_backend_error)?;
                            save_base(state_root, rel, &l.sha256, &local_bytes);
                            outcome.summary.uploaded += 1;
                            outcome.remote_mutated = true;
                            record_upload(
                                rel.clone(),
                                l.sha256.clone(),
                                l.size,
                                l.mtime_ms,
                                Some(l.mtime_ms),
                                etag,
                                &mut next_files,
                                &mut missing_etag_uploads,
                            );
                        }
                        ConflictStrategy::KeepRemote => {
                            snapshot_before_overwrite(library_dir, rel, &local_bytes);
                            let lmtime = write_local_file_timed(library_dir, rel, &remote_bytes, r.mtime_ms, settings.accurate_mtime)
                                .map_err(SyncError::Local)?;
                            save_base(state_root, rel, &remote_sha, &remote_bytes);
                            outcome.summary.downloaded += 1;
                            outcome.local_mutated = true;
                            next_files.insert(rel.clone(), SyncedFile {
                                local_sha256: remote_sha,
                                remote_etag: r.etag.clone(),
                                local_size: remote_bytes.len() as u64,
                                local_mtime_ms: lmtime,
                                remote_mtime_ms: r.mtime_ms,
                            });
                        }
                    }
                    state_dirty = true;
                }
            }
        }
        Ok(())
    })();

    let refresh_missing = |missing: &[(String, String, u64, u64, Option<u64>)], state: &mut BTreeMap<String, SyncedFile>| -> Result<(), String> {
        if missing.is_empty() { return Ok(()); }
        let mut refreshed: HashMap<String, (String, Option<u64>)> = backend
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
            .collect();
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
    match loop_res {
        Ok(()) => {
            if let Err(e) = refresh_missing(&missing_etag_uploads, &mut next_files) {
                let err = classify_backend_error(e);
                if state_dirty {
                    bstate.files = next_files;
                }
                return Err(record_err(&mut bstate, err));
            }
            bstate.files = next_files;
            bstate.last_success_at = Some(now_secs);
            bstate.last_error = None;
            bstate.last_error_at = None;
            bstate.last_summary = Some(outcome.summary.clone());
            save_backend_state(state_root, &profile.id, &bstate).map_err(SyncError::Local)?;
            Ok(outcome)
        }
        Err(e) => {
            if !missing_etag_uploads.is_empty() {
                let _ = refresh_missing(&missing_etag_uploads, &mut next_files);
            }
            if state_dirty {
                bstate.files = next_files;
            }
            Err(record_err(&mut bstate, e))
        }
    }
}

fn classify_backend_error(msg: String) -> SyncError {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("encryption mismatch") || lower.contains("wrong passphrase") || lower.contains("decryption failed") {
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
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { self.0.get_object(rel_path) }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { self.0.put_object(rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.0.put_object_with_mtime(rel_path, bytes, mtime_ms)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { self.0.delete_object(rel_path) }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { self.0.head_mtime(rel_path) }
}

pub fn test_profile(profile: &SyncProfile, settings: &GlobalSyncSettings, secrets: &SecretStore) -> Result<(), String> {
    let backend = build_concrete_backend(profile, settings, secrets).map_err(|e| e.to_string())?;
    backend.test_connection()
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
    let res = sync_profile_with_backend(library_dir, state_root, profile, settings, &*backend, override_protect);
    gc_bases(state_root);
    res
}

#[derive(Clone, Debug)]
pub struct SyncRunOptions {
    pub override_protect: bool,
    pub only_backends: Option<Vec<BackendId>>,
    pub max_passes: usize,
}

impl Default for SyncRunOptions {
    fn default() -> Self {
        Self {
            override_protect: false,
            only_backends: None,
            max_passes: 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendSyncResult {
    pub backend_id: BackendId,
    pub backend_name: String,
    pub outcome: Result<SyncOutcome, SyncError>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiSyncReport {
    pub results: Vec<BackendSyncResult>,
    pub passes: usize,
}

impl MultiSyncReport {
    pub fn any_local_mutated(&self) -> bool {
        self.results.iter().any(|r| r.outcome.as_ref().is_ok_and(|o| o.local_mutated))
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

    let mut report = MultiSyncReport { results: Vec::with_capacity(targets.len()), passes: 1 };
    let mut last_mutator: Option<usize> = None;

    for (idx, profile) in targets.iter().enumerate() {
        let res = match factory(profile) {
            Ok(backend) => sync_profile_with_backend(
                library_dir,
                state_root,
                profile,
                &config.settings,
                &*backend,
                opts.override_protect,
            ),
            Err(e) => {
                let mut st = load_backend_state(state_root, library_dir, &profile.id);
                st.last_error = Some(e.to_string());
                st.last_error_at = Some(crate::time::now());
                let _ = save_backend_state(state_root, &profile.id, &st);
                Err(e)
            }
        };
        if res.as_ref().is_ok_and(|o| o.local_mutated) {
            last_mutator = Some(idx);
        }
        report.results.push(BackendSyncResult {
            backend_id: profile.id.clone(),
            backend_name: profile.name.clone(),
            outcome: res,
        });
    }

    let max_passes = opts.max_passes.max(1);
    if max_passes >= 2
        && !matches!(config.settings.direction, SyncDirection::IncrementalPullOnly | SyncDirection::IncrementalPullAndDelete)
        && let Some(mut_idx) = last_mutator
        && mut_idx > 0
    {
        let mut ran_second = false;
        for idx in 0..mut_idx {
            if report.results[idx].outcome.is_err() { continue; }
            let profile = targets[idx];
            ran_second = true;
            let res2 = match factory(profile) {
                Ok(backend) => sync_profile_with_backend(
                    library_dir,
                    state_root,
                    profile,
                    &config.settings,
                    &*backend,
                    opts.override_protect,
                ),
                Err(e) => Err(e),
            };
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

    gc_bases(state_root);
    report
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

        let mut new_backend = sanitize_backend_for_export(&imp.backend);
        match (&mut new_backend, &target.backend) {
            (BackendConfig::S3(nb), BackendConfig::S3(old)) => {
                if !imp.secrets.s3_access_key.is_empty() {
                    nb.access_key = imp.secrets.s3_access_key.clone();
                    secrets.set(&id, SECRET_S3_ACCESS_KEY, &nb.access_key)?;
                } else if !old.access_key.is_empty() {
                    nb.access_key = old.access_key.clone();
                    report.preserved_secrets += 1;
                } else if let Ok(Some(v)) = secrets.get(&id, SECRET_S3_ACCESS_KEY) {
                    nb.access_key = v;
                    report.preserved_secrets += 1;
                }
                if !imp.secrets.s3_secret_key.is_empty() {
                    nb.secret_key = imp.secrets.s3_secret_key.clone();
                    secrets.set(&id, SECRET_S3_SECRET_KEY, &nb.secret_key)?;
                } else if !old.secret_key.is_empty() {
                    nb.secret_key = old.secret_key.clone();
                    report.preserved_secrets += 1;
                } else if let Ok(Some(v)) = secrets.get(&id, SECRET_S3_SECRET_KEY) {
                    nb.secret_key = v;
                    report.preserved_secrets += 1;
                }
            }
            (BackendConfig::S3(nb), _) => {
                if !imp.secrets.s3_access_key.is_empty() {
                    nb.access_key = imp.secrets.s3_access_key.clone();
                    secrets.set(&id, SECRET_S3_ACCESS_KEY, &nb.access_key)?;
                }
                if !imp.secrets.s3_secret_key.is_empty() {
                    nb.secret_key = imp.secrets.s3_secret_key.clone();
                    secrets.set(&id, SECRET_S3_SECRET_KEY, &nb.secret_key)?;
                }
            }
            (BackendConfig::WebDav(nb), BackendConfig::WebDav(old)) => {
                if !imp.secrets.webdav_password.is_empty() {
                    nb.password = imp.secrets.webdav_password.clone();
                    secrets.set(&id, SECRET_WEBDAV_PASSWORD, &nb.password)?;
                } else if !old.password.is_empty() {
                    nb.password = old.password.clone();
                    report.preserved_secrets += 1;
                } else if let Ok(Some(v)) = secrets.get(&id, SECRET_WEBDAV_PASSWORD) {
                    nb.password = v;
                    report.preserved_secrets += 1;
                }
            }
            (BackendConfig::WebDav(nb), _) => {
                if !imp.secrets.webdav_password.is_empty() {
                    nb.password = imp.secrets.webdav_password.clone();
                    secrets.set(&id, SECRET_WEBDAV_PASSWORD, &nb.password)?;
                }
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

pub fn sync_with_config(library_dir: &Path, cfg: &StorageSyncConfig) -> Result<SyncSummary, String> {
    match cfg.provider {
        StorageProvider::S3 => {
            let client = S3Client::new(cfg.s3.clone())?;
            sync_library(library_dir, &client)
        }
        StorageProvider::WebDav => {
            let client = WebDavClient::new(cfg.webdav.clone())?;
            sync_library(library_dir, &client)
        }
        StorageProvider::Cloudflare => Err("Cloudflare sync uses the built-in cloud sync engine".to_string()),
    }
}

pub fn sync_library(library_dir: &Path, backend: &dyn RemoteBackend) -> Result<SyncSummary, String> {
    if !library_dir.is_dir() {
        return Err(format!("library directory does not exist: {}", library_dir.display()));
    }
    crate::writers::flush(library_dir);
    crate::table::sqlite::checkpoint_wal_dir(library_dir);
    let prev_state = load_state(library_dir);
    let local_files = scan_local_files(library_dir)?;
    let remote_list = backend.list_objects()?;
    let mut remote_files: BTreeMap<String, RemoteObject> = BTreeMap::new();
    for obj in remote_list {
        let key = obj.key.trim_start_matches('/').to_string();
        if !is_syncable_rel(&key) { continue; }
        let mut etag = normalize_etag(&obj.etag);
        if etag.is_empty() {
            etag = format!("sz:{}", obj.size);
        }
        remote_files.insert(key.clone(), RemoteObject { key, etag, size: obj.size, mtime_ms: obj.mtime_ms });
    }

    let mut all_keys: BTreeSet<String> = BTreeSet::new();
    all_keys.extend(local_files.keys().cloned());
    all_keys.extend(remote_files.keys().cloned());
    all_keys.extend(prev_state.keys().cloned());

    let mut summary = SyncSummary::default();
    let mut next_state: BTreeMap<String, SyncedFile> = prev_state
        .iter()
        .filter(|(k, _)| is_syncable_rel(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut state_dirty = next_state.len() != prev_state.len();
    let mut missing_etag_uploads: Vec<(String, String, u64)> = Vec::new();
    let conflict_ts = format_conflict_ts(crate::time::now());

    let record_upload = |rel: String,
                         sha: String,
                         size: u64,
                         etag_opt: Option<String>,
                         next_state: &mut BTreeMap<String, SyncedFile>,
                         missing: &mut Vec<(String, String, u64)>| {
        if let Some(e) = etag_opt.map(|v| normalize_etag(&v)).filter(|v| !v.is_empty()) {
            next_state.insert(rel, SyncedFile { local_sha256: sha, remote_etag: e, local_size: size, ..Default::default() });
        } else {
            next_state.insert(rel.clone(), SyncedFile { local_sha256: sha.clone(), remote_etag: format!("sz:{size}"), local_size: size, ..Default::default() });
            missing.push((rel, sha, size));
        }
    };

    let loop_res: Result<(), String> = (|| {
        for rel in all_keys {
            if !is_syncable_rel(&rel) {
                if next_state.remove(&rel).is_some() {
                    state_dirty = true;
                }
                continue;
            }
            let local = local_files.get(&rel);
            let remote = remote_files.get(&rel);
            let prev = prev_state.get(&rel);

            match (local, remote, prev) {
                (Some((local_sha, local_size)), None, None) => {
                    let etag = upload_file(library_dir, backend, &rel)?;
                    summary.uploaded += 1;
                    record_upload(rel, local_sha.clone(), *local_size, etag, &mut next_state, &mut missing_etag_uploads);
                    state_dirty = true;
                }
                (None, Some(r), None) => {
                    let bytes = backend.get_object(&rel)?;
                    write_local_file(library_dir, &rel, &bytes)?;
                    summary.downloaded += 1;
                    next_state.insert(rel, SyncedFile { local_sha256: sha256_hex(&bytes), remote_etag: r.etag.clone(), local_size: bytes.len() as u64, ..Default::default() });
                    state_dirty = true;
                }
                (None, None, Some(_)) => {
                    if next_state.remove(&rel).is_some() {
                        state_dirty = true;
                    }
                }
                (None, None, None) => {}
                (Some((local_sha, local_size)), None, Some(p)) => {
                    if local_sha == &p.local_sha256 {
                        delete_local_file(library_dir, &rel)?;
                        summary.deleted_local += 1;
                        next_state.remove(&rel);
                        state_dirty = true;
                    } else {
                        let etag = upload_file(library_dir, backend, &rel)?;
                        summary.uploaded += 1;
                        record_upload(rel, local_sha.clone(), *local_size, etag, &mut next_state, &mut missing_etag_uploads);
                        state_dirty = true;
                    }
                }
                (None, Some(r), Some(p)) => {
                    if etag_matches(&r.etag, &p.remote_etag) {
                        backend.delete_object(&rel)?;
                        summary.deleted_remote += 1;
                        next_state.remove(&rel);
                        state_dirty = true;
                    } else {
                        let bytes = backend.get_object(&rel)?;
                        write_local_file(library_dir, &rel, &bytes)?;
                        summary.downloaded += 1;
                        next_state.insert(rel, SyncedFile { local_sha256: sha256_hex(&bytes), remote_etag: r.etag.clone(), local_size: bytes.len() as u64, ..Default::default() });
                        state_dirty = true;
                    }
                }
                (Some((local_sha, local_size)), Some(r), Some(p)) => {
                    let local_changed = local_sha != &p.local_sha256;
                    let remote_changed = !etag_matches(&r.etag, &p.remote_etag);
                    match (local_changed, remote_changed) {
                        (false, false) => {
                            summary.unchanged += 1;
                            next_state.insert(rel, SyncedFile { local_sha256: local_sha.clone(), remote_etag: r.etag.clone(), local_size: *local_size, ..Default::default() });
                        }
                        (true, false) => {
                            let etag = upload_file(library_dir, backend, &rel)?;
                            summary.uploaded += 1;
                            record_upload(rel, local_sha.clone(), *local_size, etag, &mut next_state, &mut missing_etag_uploads);
                            state_dirty = true;
                        }
                        (false, true) => {
                            let bytes = backend.get_object(&rel)?;
                            let remote_sha = sha256_hex(&bytes);
                            if remote_sha == *local_sha {
                                summary.unchanged += 1;
                            } else {
                                write_local_file(library_dir, &rel, &bytes)?;
                                summary.downloaded += 1;
                            }
                            next_state.insert(rel, SyncedFile { local_sha256: remote_sha, remote_etag: r.etag.clone(), local_size: bytes.len() as u64, ..Default::default() });
                            state_dirty = true;
                        }
                        (true, true) => {
                            let bytes = backend.get_object(&rel)?;
                            let remote_sha = sha256_hex(&bytes);
                            if remote_sha == *local_sha {
                                summary.unchanged += 1;
                                next_state.insert(rel, SyncedFile { local_sha256: local_sha.clone(), remote_etag: r.etag.clone(), local_size: *local_size, ..Default::default() });
                            } else {
                                let crel = write_conflict_copy(library_dir, &rel, &conflict_ts, &bytes)?;
                                summary.conflicts += 1;
                                let conflict_uploaded = match backend.put_object(&crel, &bytes) {
                                    Ok(etag) => {
                                        summary.uploaded += 1;
                                        record_upload(crel, remote_sha.clone(), bytes.len() as u64, etag, &mut next_state, &mut missing_etag_uploads);
                                        true
                                    }
                                    Err(_) => false,
                                };
                                if conflict_uploaded {
                                    match upload_file(library_dir, backend, &rel) {
                                        Ok(etag) => {
                                            summary.uploaded += 1;
                                            record_upload(rel, local_sha.clone(), *local_size, etag, &mut next_state, &mut missing_etag_uploads);
                                        }
                                        Err(_) => {
                                            next_state.insert(rel, SyncedFile { local_sha256: remote_sha, remote_etag: r.etag.clone(), local_size: bytes.len() as u64, ..Default::default() });
                                        }
                                    }
                                } else {
                                    next_state.insert(rel, SyncedFile { local_sha256: remote_sha, remote_etag: r.etag.clone(), local_size: bytes.len() as u64, ..Default::default() });
                                }
                            }
                            state_dirty = true;
                        }
                    }
                }
                (Some((local_sha, local_size)), Some(r), None) => {
                    let bytes = backend.get_object(&rel)?;
                    let remote_sha = sha256_hex(&bytes);
                    if remote_sha == *local_sha {
                        summary.unchanged += 1;
                        next_state.insert(rel, SyncedFile { local_sha256: local_sha.clone(), remote_etag: r.etag.clone(), local_size: *local_size, ..Default::default() });
                    } else {
                        let crel = write_conflict_copy(library_dir, &rel, &conflict_ts, &bytes)?;
                        summary.conflicts += 1;
                        let conflict_uploaded = match backend.put_object(&crel, &bytes) {
                            Ok(etag) => {
                                summary.uploaded += 1;
                                record_upload(crel, remote_sha.clone(), bytes.len() as u64, etag, &mut next_state, &mut missing_etag_uploads);
                                true
                            }
                            Err(_) => false,
                        };
                        if conflict_uploaded {
                            match upload_file(library_dir, backend, &rel) {
                                Ok(etag) => {
                                    summary.uploaded += 1;
                                    record_upload(rel, local_sha.clone(), *local_size, etag, &mut next_state, &mut missing_etag_uploads);
                                }
                                Err(_) => {
                                    next_state.insert(rel, SyncedFile { local_sha256: remote_sha, remote_etag: r.etag.clone(), local_size: bytes.len() as u64, ..Default::default() });
                                }
                            }
                        } else {
                            next_state.insert(rel, SyncedFile { local_sha256: remote_sha, remote_etag: r.etag.clone(), local_size: bytes.len() as u64, ..Default::default() });
                        }
                    }
                    state_dirty = true;
                }
            }
        }
        Ok(())
    })();

    let refresh_missing = |missing: &[(String, String, u64)], state: &mut BTreeMap<String, SyncedFile>| -> Result<(), String> {
        if missing.is_empty() { return Ok(()); }
        let mut refreshed: HashMap<String, String> = backend
            .list_objects()?
            .into_iter()
            .map(|o| {
                let k = o.key.trim_start_matches('/').to_string();
                let mut e = normalize_etag(&o.etag);
                if e.is_empty() {
                    e = format!("sz:{}", o.size);
                }
                (k, e)
            })
            .collect();
        for (rel, local_sha, size) in missing {
            let remote_etag = refreshed
                .remove(rel)
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| format!("sz:{size}"));
            state.insert(rel.clone(), SyncedFile { local_sha256: local_sha.clone(), remote_etag, local_size: *size, ..Default::default() });
        }
        Ok(())
    };

    match loop_res {
        Ok(()) => {
            if let Err(e) = refresh_missing(&missing_etag_uploads, &mut next_state) {
                if state_dirty {
                    let _ = save_state(library_dir, &next_state);
                }
                return Err(e);
            }
            save_state(library_dir, &next_state)?;
            Ok(summary)
        }
        Err(e) => {
            if !missing_etag_uploads.is_empty() {
                let _ = refresh_missing(&missing_etag_uploads, &mut next_state);
            }
            if state_dirty {
                let _ = save_state(library_dir, &next_state);
            }
            Err(e)
        }
    }
}

fn load_state(library_dir: &Path) -> HashMap<String, SyncedFile> {
    std::fs::read(state_path(library_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_state(library_dir: &Path, state: &BTreeMap<String, SyncedFile>) -> Result<(), String> {
    let path = state_path(library_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create state dir {}: {e}", parent.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("serialize sync state: {e}"))?;
    crate::store::write_atomic(&path, &bytes).map_err(|e| format!("save sync state: {e}"))
}

fn is_syncable_rel(rel: &str) -> bool {
    is_syncable_rel_with(rel, true)
}

pub fn is_syncable_rel_with(rel: &str, sync_underscore: bool) -> bool {
    if !safe_path(rel) { return false; }
    if rel == CRYPT_HEADER_KEY { return false; }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.contains(&".git") { return false; }
    let in_internal = parts.first() == Some(&crate::store::INTERNAL);
    let in_assets = parts.first() == Some(&".assets");
    if in_internal {
        match parts.get(1).copied() {
            Some("local" | "cache" | "history-trash" | "moving" | "removed-assets") => return false,
            Some(s) if s.starts_with("before-folders-") => return false,
            Some(STATE_FILE | CONFIG_FILE | "migration.json" | "migration.json.rejected") if parts.len() == 2 => return false,
            Some("trash") if matches!(parts.get(2).copied(), Some("index.json" | "index.json.v5")) => return false,
            _ => {}
        }
    } else if in_assets {
        if parts.get(1).copied() == Some("thumbs") { return false; }
    } else {
        for seg in &parts {
            if crate::shown::skips_name(seg) { return false; }
            if !sync_underscore && seg.starts_with('_') { return false; }
        }
    }
    let name = parts[parts.len() - 1];
    if matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") { return false; }
    if [".lock", ".tmp", ".bak", ".sqlite-journal", ".sqlite-wal", ".sqlite-shm", ".single"].iter().any(|s| name.ends_with(s)) {
        return false;
    }
    true
}

fn should_skip_dir(rel_dir: &str) -> bool {
    should_skip_dir_with(rel_dir, true)
}

pub fn should_skip_dir_with(rel_dir: &str, sync_underscore: bool) -> bool {
    let parts: Vec<&str> = rel_dir.split('/').collect();
    if parts.contains(&".git") { return true; }
    let in_internal = parts.first() == Some(&crate::store::INTERNAL);
    let in_assets = parts.first() == Some(&".assets");
    if in_internal {
        return matches!(
            parts.get(1).copied(),
            Some("local" | "cache" | "history-trash" | "moving" | "removed-assets")
        ) || parts.get(1).is_some_and(|s| s.starts_with("before-folders-"));
    }
    if in_assets {
        return parts.get(1).copied() == Some("thumbs");
    }
    parts.iter().any(|seg| crate::shown::skips_name(seg) || (!sync_underscore && seg.starts_with('_')))
}

fn scan_local_files(root: &Path) -> Result<BTreeMap<String, (String, u64)>, String> {
    let mut out = BTreeMap::new();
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
                if !should_skip_dir(&rel) {
                    stack.push((entry.path(), rel));
                }
            } else if ft.is_file() && is_syncable_rel(&rel) {
                let bytes = std::fs::read(entry.path()).map_err(|e| format!("read local file {rel}: {e}"))?;
                let len = bytes.len() as u64;
                out.insert(rel, (sha256_hex(&bytes), len));
            }
        }
    }
    Ok(out)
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

fn upload_file(root: &Path, backend: &dyn RemoteBackend, rel: &str) -> Result<Option<String>, String> {
    let path = rel_to_path(root, rel)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("read {rel}: {e}"))?;
    backend.put_object(rel, &bytes)
}

fn write_local_file(root: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let path = rel_to_path(root, rel)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    crate::store::write_atomic(&path, bytes).map_err(|e| format!("write {rel}: {e}"))
}

fn delete_local_file(root: &Path, rel: &str) -> Result<(), String> {
    let path = rel_to_path(root, rel)?;
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("delete {rel}: {e}")),
    }
    let internal = root.join(crate::store::INTERNAL);
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir == root || dir == internal { break; }
        if std::fs::remove_dir(dir).is_err() { break; }
        cur = dir.parent();
    }
    Ok(())
}

fn write_conflict_copy(root: &Path, rel: &str, ts: &str, remote_bytes: &[u8]) -> Result<String, String> {
    let (dir, name) = match rel.rsplit_once('/') {
        Some((d, n)) => (Some(d), n),
        None => (None, rel),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (name, None),
    };
    let mut attempt = 0usize;
    loop {
        let suffix = if attempt == 0 {
            format!(".conflict-{ts}")
        } else {
            format!(".conflict-{ts}-{}", attempt + 1)
        };
        let cname = match ext {
            Some(e) => format!("{stem}{suffix}.{e}"),
            None => format!("{stem}{suffix}"),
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

fn format_conflict_ts(secs: u64) -> String {
    let (y, m, d, h, mi, s) = utc_parts(secs);
    format!("{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}")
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

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    hex_lower(&Sha256::digest(data))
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
    let t = secs as i64;
    let days = t.div_euclid(86_400);
    let rem = t.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32)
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

fn extract_host_from_authority(authority: &str) -> &str {
    let no_user = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(rest) = no_user.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        no_user.split(':').next().unwrap_or("")
    }
}

fn should_bypass_proxy(host: &str, bypass_list: &str) -> bool {
    let h = host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    if h == "localhost" || h == "127.0.0.1" || h == "::1" || h.starts_with("127.") {
        return true;
    }
    for entry in bypass_list.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let e = entry.trim_start_matches(['*', '.']).to_ascii_lowercase();
        if e.is_empty() { continue; }
        if e == "*" || h == e || h.ends_with(&format!(".{e}")) {
            return true;
        }
    }
    false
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

#[derive(Clone, Debug)]
pub(crate) struct HttpResp {
    pub status: u16,
    pub etag: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResp {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Default)]
pub(crate) struct HttpPool {
    agents: Arc<Mutex<HashMap<(Option<String>, bool), ureq::Agent>>>,
}

impl HttpPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn agent(&self, way: &Option<String>, follow_redirects: bool) -> Result<ureq::Agent, String> {
        let key = (way.clone(), follow_redirects);
        let mut guard = self.agents.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = guard.get(&key) {
            return Ok(a.clone());
        }
        let p = match way {
            Some(url) => Some(ureq::Proxy::new(url).map_err(|e| format!("invalid proxy {url}: {e}"))?),
            None => None,
        };
        let mut builder = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .proxy(p)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .timeout_per_write(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(300)))
            .max_idle_age(Duration::from_secs(55))
            .user_agent(concat!("Oh My Notes/", env!("CARGO_PKG_VERSION")));
        if !follow_redirects {
            builder = builder.max_redirects(0).max_redirects_will_error(false);
        }
        let agent: ureq::Agent = builder.build().into();
        guard.insert(key, agent.clone());
        Ok(agent)
    }

    pub(crate) fn send(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<HttpResp, String> {
        self.send_inner(method, url, headers, body, true)
    }

    pub(crate) fn send_no_redirect(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<HttpResp, String> {
        self.send_inner(method, url, headers, body, false)
    }

    fn send_inner(&self, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>, follow_redirects: bool) -> Result<HttpResp, String> {
        let host = url
            .split_once("://")
            .map_or("", |(_, rest)| rest.split(['/', '?']).next().unwrap_or(rest));
        let host_only = extract_host_from_authority(host);
        let ways = if should_bypass_proxy(host_only, "") {
            vec![None]
        } else {
            let route = proxy::route();
            if should_bypass_proxy(host_only, &route.bypass) {
                vec![None]
            } else {
                route.ways()
            }
        };

        let mut errs: Vec<String> = Vec::new();
        for way in ways {
            let agent = match self.agent(&way, follow_redirects) {
                Ok(a) => a,
                Err(e) => {
                    errs.push(e);
                    continue;
                }
            };
            let mut res = send_once(&agent, method, url, headers, body);
            for _ in 0..2 {
                if !is_stale_conn(&res) { break; }
                res = send_once(&agent, method, url, headers, body);
            }
            match res {
                Ok(resp) => return Ok(resp),
                Err((msg, true)) => {
                    errs.push(match &way {
                        Some(p) => format!("{p}: {msg}"),
                        None => msg,
                    });
                }
                Err((msg, false)) => return Err(format!("{host}: {msg}")),
            }
        }
        Err(format!("{host}: {}", errs.join("; ")))
    }
}

fn send_once(agent: &ureq::Agent, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<HttpResp, (String, bool)> {
    let m = ureq::http::Method::from_bytes(method.as_bytes()).map_err(|e| (format!("invalid method {method}: {e}"), false))?;
    let mut b = ureq::http::Request::builder().method(m).uri(url);
    let mut has_len = false;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("content-length") { has_len = true; }
        b = b.header(*k, *v);
    }
    let call_res = match body {
        Some(bytes) => {
            if !has_len {
                b = b.header("Content-Length", bytes.len().to_string());
            }
            let mut cursor = std::io::Cursor::new(bytes);
            let req = b.body(ureq::SendBody::from_reader(&mut cursor)).map_err(|e| (e.to_string(), false))?;
            agent.run(req)
        }
        None => {
            let req = b.body(()).map_err(|e| (e.to_string(), false))?;
            agent.run(req)
        }
    };
    let mut resp = call_res.map_err(|e| {
        let retry_next_way = is_connect_error(&e);
        (e.to_string(), retry_next_way)
    })?;
    let status = resp.status().as_u16();
    let resp_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let etag = resp_headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("etag"))
        .map(|(_, v)| normalize_etag(v))
        .filter(|s| !s.is_empty());
    let mut out = Vec::new();
    let mut reader = resp.body_mut().with_config().limit(MAX_HTTP_BODY).reader();
    let mut buf = [0u8; 32 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err((e.to_string(), false)),
        }
    }
    Ok(HttpResp { status, etag, headers: resp_headers, body: out })
}

fn is_connect_error(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::*;
    match e {
        ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::ConnectProxyFailed(_) | ureq::Error::InvalidProxyUrl => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Connect | ureq::Timeout::Resolve),
        ureq::Error::Io(io) => matches!(
            io.kind(),
            ConnectionRefused | ConnectionReset | ConnectionAborted | TimedOut | AddrNotAvailable | NotConnected | HostUnreachable | NetworkUnreachable | PermissionDenied
        ),
        _ => false,
    }
}

fn is_stale_conn(res: &Result<HttpResp, (String, bool)>) -> bool {
    matches!(res, Err((m, _)) if m.contains("end of file") || m.contains("reset") || m.contains("broken pipe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_parts_matches_known_timestamps() {
        assert_eq!(utc_parts(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(utc_parts(1_369_353_600), (2013, 5, 24, 0, 0, 0));
        assert_eq!(utc_parts(1_709_251_199), (2024, 2, 29, 23, 59, 59));
    }

    #[test]
    fn uri_encode_and_decode_cjk_and_spaces() {
        let raw = "文件夹/会议 纪要+100%#a.md";
        let enc = encode_uri_path(raw);
        assert_eq!(enc, "%E6%96%87%E4%BB%B6%E5%A4%B9/%E4%BC%9A%E8%AE%AE%20%E7%BA%AA%E8%A6%81%2B100%25%23a.md");
        assert_eq!(percent_decode(&enc), raw);
    }

    #[test]
    fn skip_rules_exclude_transient_and_secrets() {
        assert!(is_syncable_rel("notes/hello.md"));
        assert!(is_syncable_rel("中文/笔记.xml"));
        assert!(is_syncable_rel(".ohmynote/meta/doc.json"));
        assert!(!is_syncable_rel(".ohmynote/local/state.json"));
        assert!(!is_syncable_rel(".ohmynote/cache/index.bin"));
        assert!(!is_syncable_rel(".ohmynote/storage-sync-state.json"));
        assert!(!is_syncable_rel(".ohmynote/storage-sync.json"));
        assert!(!is_syncable_rel(".git/HEAD"));
        assert!(!is_syncable_rel("sub/.DS_Store"));
        assert!(!is_syncable_rel("Thumbs.db"));
        assert!(!is_syncable_rel("notes/a.tmp"));
        assert!(!is_syncable_rel("notes/a.lock"));
        assert!(!is_syncable_rel(".ohmynote/meta/doc.json.bak"));
        assert!(!is_syncable_rel("tables/db.sqlite-wal"));
        assert!(!is_syncable_rel("tables/db.sqlite-shm"));
        assert!(!is_syncable_rel("../escape.md"));
    }

    #[test]
    fn config_round_trip_in_temp_dir() {
        let tmp = std::env::temp_dir().join(format!("omn-storage-cfg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let path = tmp.join("storage-sync.json");
        let cfg = StorageSyncConfig {
            provider: StorageProvider::S3,
            s3: S3Config {
                endpoint: "https://s3.amazonaws.com".into(),
                bucket: "notes".into(),
                region: "us-east-1".into(),
                prefix: "vault".into(),
                access_key: "AKIAEXAMPLE".into(),
                secret_key: "SECRET".into(),
                path_style: true,
            },
            webdav: WebDavConfig::default(),
            auto_sync_mins: 15,
            vault_path: tmp.to_string_lossy().into_owned(),
        };
        cfg.save_to(&path).unwrap();
        let loaded = StorageSyncConfig::load_from(&path);
        assert_eq!(loaded, cfg);
        assert!(loaded.validate_active().is_ok());
        assert!(loaded.matches_vault(&tmp));
        assert!(!loaded.matches_vault(&std::env::temp_dir()));
        let legacy: StorageSyncConfig = serde_json::from_str(r#"{"provider":"s3","auto_sync_mins":5}"#).unwrap();
        assert!(legacy.vault_path.is_empty());
        assert!(legacy.matches_vault(&tmp));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn partial_state_is_saved_when_refresh_missing_fails_after_upload() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct FailSecondList {
            lists: AtomicUsize,
            uploaded: Mutex<Vec<String>>,
        }
        impl RemoteBackend for FailSecondList {
            fn test_connection(&self) -> Result<(), String> { Ok(()) }
            fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
                if self.lists.fetch_add(1, Ordering::SeqCst) == 0 {
                    Ok(Vec::new())
                } else {
                    Err("transient refresh error".into())
                }
            }
            fn get_object(&self, _: &str) -> Result<Vec<u8>, String> { Err("not found".into()) }
            fn put_object(&self, rel: &str, _: &[u8]) -> Result<Option<String>, String> {
                self.uploaded.lock().unwrap().push(rel.to_string());
                Ok(None)
            }
            fn delete_object(&self, _: &str) -> Result<(), String> { Ok(()) }
        }
        let tmp = std::env::temp_dir().join(format!("omn-storage-partial-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("note.md"), b"hello partial state").unwrap();
        let backend = FailSecondList { lists: AtomicUsize::new(0), uploaded: Mutex::new(Vec::new()) };
        let err = sync_library(&tmp, &backend).unwrap_err();
        assert!(err.contains("transient refresh error"), "{err}");
        assert_eq!(*backend.uploaded.lock().unwrap(), vec!["note.md".to_string()]);
        let saved = load_state(&tmp);
        let entry = saved.get("note.md").expect("partial sync state must be persisted");
        assert_eq!(entry.local_sha256, sha256_hex(b"hello partial state"));
        assert_eq!(entry.remote_etag, format!("sz:{}", b"hello partial state".len()));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[derive(Clone, Default)]
    struct TestRemote {
        files: Arc<Mutex<BTreeMap<String, (Vec<u8>, Option<u64>, u64)>>>,
        ver: Arc<Mutex<u64>>,
        fail_list: Arc<Mutex<Option<String>>>,
        head_calls: Arc<Mutex<usize>>,
        head_override: Arc<Mutex<HashMap<String, u64>>>,
    }

    impl TestRemote {
        fn insert(&self, key: &str, bytes: &[u8], mtime_ms: Option<u64>) {
            let mut v = self.ver.lock().unwrap();
            *v += 1;
            let ver = *v;
            self.files.lock().unwrap().insert(key.to_string(), (bytes.to_vec(), mtime_ms, ver));
        }
        fn remove(&self, key: &str) {
            self.files.lock().unwrap().remove(key);
        }
        fn read(&self, key: &str) -> Option<Vec<u8>> {
            self.files.lock().unwrap().get(key).map(|(b, _, _)| b.clone())
        }
        fn mtime(&self, key: &str) -> Option<u64> {
            self.files.lock().unwrap().get(key).and_then(|(_, m, _)| *m)
        }
    }

    impl RemoteBackend for TestRemote {
        fn test_connection(&self) -> Result<(), String> { Ok(()) }
        fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
            if let Some(err) = self.fail_list.lock().unwrap().clone() {
                return Err(err);
            }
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
            self.files
                .lock()
                .unwrap()
                .get(rel_path)
                .map(|(b, _, _)| b.clone())
                .ok_or_else(|| format!("missing {rel_path}"))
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
            *self.head_calls.lock().unwrap() += 1;
            if let Some(&m) = self.head_override.lock().unwrap().get(rel_path) {
                return Ok(Some(m));
            }
            Ok(self.files.lock().unwrap().get(rel_path).and_then(|(_, m, _)| *m))
        }
    }

    fn mk_tmp(prefix: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write_f(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        if let Some(d) = p.parent() { std::fs::create_dir_all(d).unwrap(); }
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn rfc3339_http_date_json_escape_and_form_encode_work() {
        let ms = 1_765_897_200_456u64;
        let formatted = format_rfc3339_ms(ms);
        assert_eq!(parse_rfc3339_ms(&formatted), Some(ms));
        assert_eq!(format_rfc3339_secs(1_369_353_600), "2013-05-24T00:00:00Z");
        assert_eq!(parse_rfc3339_ms("2026-12-16T23:00:00+08:00"), parse_rfc3339_ms("2026-12-16T15:00:00Z"));
        assert_eq!(parse_http_date_ms("Wed, 16 Dec 2026 15:00:00 GMT"), parse_rfc3339_ms("2026-12-16T15:00:00Z"));
        let esc = json_escape_ascii(r#"{"path":"/笔记/📝.md"}"#);
        assert!(esc.is_ascii());
        let parsed: serde_json::Value = serde_json::from_str(&esc).unwrap();
        assert_eq!(parsed["path"], "/笔记/📝.md");
        assert_eq!(form_encode(&[("grant_type", "refresh_token"), ("scope", "a b")]), "grant_type=refresh_token&scope=a%20b");
    }

    #[test]
    fn secret_store_memory_and_file_round_trip() {
        let mem = SecretStore::memory();
        mem.set("b1", SECRET_S3_SECRET_KEY, "super-secret").unwrap();
        assert_eq!(mem.get("b1", SECRET_S3_SECRET_KEY).unwrap().as_deref(), Some("super-secret"));
        let tok = OAuthTokenSet {
            access_token: "at".into(),
            refresh_token: "rt".into(),
            expires_at: 2000,
            token_type: "Bearer".into(),
            scope: "drive.file".into(),
        };
        assert!(!tok.is_expired(1900, 60));
        assert!(tok.is_expired(1950, 60));
        mem.set_oauth_tokens("b1", &tok).unwrap();
        assert_eq!(mem.get_oauth_tokens("b1").unwrap(), Some(tok.clone()));
        mem.delete_backend("b1").unwrap();
        assert_eq!(mem.get("b1", SECRET_S3_SECRET_KEY).unwrap(), None);
        assert_eq!(mem.get_oauth_tokens("b1").unwrap(), None);

        let tmp = mk_tmp("omn-secrets-file");
        let sf = SecretStore::file_only(tmp.join("secrets.json"));
        sf.set_oauth_tokens("b2", &tok).unwrap();
        assert_eq!(sf.get_oauth_tokens("b2").unwrap(), Some(tok));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn multi_config_migrates_v1_strips_secrets_and_hydrates() {
        let tmp = mk_tmp("omn-v1-migrate");
        let cfg_path = tmp.join("storage-sync.json");
        let secrets = SecretStore::file_only(tmp.join("secrets.json"));
        let v1 = StorageSyncConfig {
            provider: StorageProvider::S3,
            s3: S3Config {
                endpoint: "https://s3.example.com".into(),
                bucket: "notes".into(),
                region: "us-east-1".into(),
                prefix: "v".into(),
                access_key: "AK_OLD".into(),
                secret_key: "SK_OLD".into(),
                path_style: true,
            },
            webdav: WebDavConfig {
                url: "https://dav.example.com/dav".into(),
                remote_path: "OhMyNotes".into(),
                username: "alice".into(),
                password: "PW_OLD".into(),
            },
            auto_sync_mins: 15,
            vault_path: tmp.display().to_string(),
        };
        v1.save_to(&cfg_path).unwrap();
        let migrated = MultiSyncConfig::load_from(&cfg_path, &secrets);
        assert_eq!(migrated.version, MULTI_CONFIG_VERSION);
        assert_eq!(migrated.settings.auto_sync_mins, 15);
        assert_eq!(migrated.profiles.len(), 2);
        assert!(migrated.profiles[0].enabled);
        assert!(!migrated.profiles[1].enabled);
        migrated.save_to(&cfg_path, &secrets).unwrap();
        let on_disk = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(!on_disk.contains("SK_OLD"));
        assert!(!on_disk.contains("PW_OLD"));
        assert!(!on_disk.contains("AK_OLD"));
        let reloaded = MultiSyncConfig::load_from(&cfg_path, &secrets);
        assert_eq!(reloaded, migrated);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn multi_config_migrates_v2_per_profile_settings_and_passphrase_to_global() {
        let tmp = mk_tmp("omn-v2-migrate");
        let cfg_path = tmp.join("storage-sync.json");
        let secrets = SecretStore::file_only(tmp.join("secrets.json"));
        secrets.set("p-enabled", SECRET_ENCRYPTION_PASSPHRASE, "LEGACY_PASS_42").unwrap();
        let v2_json = serde_json::json!({
            "version": 2,
            "vault_path": tmp.display().to_string(),
            "show_status_bar": false,
            "profiles": [
                {
                    "id": "p-disabled",
                    "name": "Disabled DAV",
                    "enabled": false,
                    "backend": { "type": "web_dav", "url": "https://dav.example.com/dav", "remote_path": "OhMyNotes", "username": "u", "password": "" },
                    "direction": "incremental_pull_only",
                    "conflict": "keep_remote"
                },
                {
                    "id": "p-enabled",
                    "name": "Primary S3",
                    "enabled": true,
                    "backend": { "type": "s3", "endpoint": "https://s3.example.com", "bucket": "b", "region": "auto", "prefix": "", "access_key": "", "secret_key": "", "path_style": true },
                    "direction": "incremental_push_only",
                    "conflict": "keep_newer",
                    "encryption": { "mode": "omn_e2ee", "encrypt_filenames": false },
                    "protect_modify_percentage": 35,
                    "accurate_mtime": false,
                    "sync_underscore_items": false,
                    "auto_sync_mins": 30,
                    "sync_on_save": true,
                    "sync_on_save_delay_secs": 10
                }
            ]
        });
        std::fs::write(&cfg_path, serde_json::to_vec_pretty(&v2_json).unwrap()).unwrap();

        let migrated = MultiSyncConfig::load_from(&cfg_path, &secrets);
        assert_eq!(migrated.version, MULTI_CONFIG_VERSION);
        assert_eq!(migrated.profiles.len(), 2);
        assert!(!migrated.settings.show_status_bar);
        assert_eq!(migrated.settings.direction, SyncDirection::IncrementalPushOnly);
        assert_eq!(migrated.settings.conflict, ConflictStrategy::KeepNewer);
        assert_eq!(migrated.settings.encryption, EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: false });
        assert_eq!(migrated.settings.protect_modify_percentage, 35);
        assert!(!migrated.settings.accurate_mtime);
        assert!(!migrated.settings.sync_underscore_items);
        assert_eq!(migrated.settings.auto_sync_mins, 30);
        assert!(migrated.settings.sync_on_save);
        assert_eq!(migrated.settings.sync_on_save_delay_secs, 10);
        assert_eq!(secrets.get_global_passphrase().unwrap().as_deref(), Some("LEGACY_PASS_42"));

        migrated.save_to(&cfg_path, &secrets).unwrap();
        let reloaded = MultiSyncConfig::load_from(&cfg_path, &secrets);
        assert_eq!(reloaded, migrated);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn secret_store_resolves_legacy_passphrase_and_migrates_to_global() {
        let mem = SecretStore::memory();
        mem.set("b-old", SECRET_ENCRYPTION_PASSPHRASE, "OLD_KEY").unwrap();
        assert_eq!(mem.get_global_passphrase().unwrap(), None);
        assert_eq!(mem.resolve_global_passphrase(Some("b-old")).unwrap().as_deref(), Some("OLD_KEY"));
        assert_eq!(mem.get_global_passphrase().unwrap().as_deref(), Some("OLD_KEY"));
        mem.delete_backend("b-old").unwrap();
        assert_eq!(mem.get_global_passphrase().unwrap().as_deref(), Some("OLD_KEY"));
    }

    #[test]
    fn underscore_filter_never_deletes_excluded_files() {
        let vault = mk_tmp("omn-underscore-vault");
        let state = mk_tmp("omn-underscore-state");
        let remote = TestRemote::default();
        write_f(&vault, "note.md", b"hello");
        write_f(&vault, "_drafts/wip.md", b"secret draft");
        write_f(&vault, "_scratch.md", b"scratch");
        write_f(&vault, "node_modules/pkg/a.md", b"ignored");
        write_f(&vault, ".assets/thumbs/t.png", b"thumb");

        let profile = SyncProfile::new("test", BackendConfig::default());
        let mut settings = GlobalSyncSettings {
            sync_underscore_items: false,
            protect_modify_percentage: 100,
            ..Default::default()
        };
        let out = sync_profile_with_backend(&vault, &state, &profile, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.uploaded, 1);
        assert!(remote.read("note.md").is_some());
        assert!(remote.read("_drafts/wip.md").is_none());
        assert!(remote.read("_scratch.md").is_none());
        assert!(remote.read("node_modules/pkg/a.md").is_none());
        assert!(remote.read(".assets/thumbs/t.png").is_none());

        remote.insert("_remote_only.md", b"remote underscore", None);
        let out2 = sync_profile_with_backend(&vault, &state, &profile, &settings, &remote, false).unwrap();
        assert_eq!(out2.summary.downloaded, 0);
        assert_eq!(out2.summary.deleted_remote, 0);
        assert!(remote.read("_remote_only.md").is_some());
        assert!(vault.join("_drafts/wip.md").exists());

        settings.sync_underscore_items = true;
        let out3 = sync_profile_with_backend(&vault, &state, &profile, &settings, &remote, false).unwrap();
        assert_eq!(out3.summary.uploaded, 2);
        assert_eq!(out3.summary.downloaded, 1);
        assert!(remote.read("_drafts/wip.md").is_some());
        assert!(vault.join("_remote_only.md").exists());
        let _ = std::fs::remove_dir_all(&vault);
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn accurate_mtime_preserved_on_upload_and_download() {
        let va = mk_tmp("omn-mtime-a");
        let vb = mk_tmp("omn-mtime-b");
        let sa = mk_tmp("omn-mtime-sa");
        let sb = mk_tmp("omn-mtime-sb");
        let remote = TestRemote::default();
        write_f(&va, "dated.md", b"content");
        let fixed_ms = 1_700_000_000_000u64;
        crate::vfs::set_modified_ms(&va.join("dated.md"), fixed_ms).unwrap();

        let profile = SyncProfile::new("m", BackendConfig::default());
        let settings = GlobalSyncSettings {
            accurate_mtime: true,
            protect_modify_percentage: 100,
            ..Default::default()
        };
        sync_profile_with_backend(&va, &sa, &profile, &settings, &remote, false).unwrap();
        assert_eq!(remote.mtime("dated.md"), Some(fixed_ms));

        sync_profile_with_backend(&vb, &sb, &profile, &settings, &remote, false).unwrap();
        let dl_ms = crate::vfs::modified_ms(&vb.join("dated.md")).unwrap();
        assert_eq!(dl_ms / 1000, fixed_ms / 1000);
        let _ = std::fs::remove_dir_all(&va);
        let _ = std::fs::remove_dir_all(&vb);
        let _ = std::fs::remove_dir_all(&sa);
        let _ = std::fs::remove_dir_all(&sb);
    }

    #[test]
    fn smart_merge_keep_newer_keep_larger_keep_local_and_keep_remote() {
        let va = mk_tmp("omn-conf-a");
        let vb = mk_tmp("omn-conf-b");
        let sa = mk_tmp("omn-conf-sa");
        let sb = mk_tmp("omn-conf-sb");
        let remote = TestRemote::default();
        let base_md = "# Title\n\nFirst paragraph.\n\nMiddle paragraph.\n\nLast paragraph.\n";
        write_f(&va, "doc.md", base_md.as_bytes());
        let profile = SyncProfile::new("c", BackendConfig::default());
        let mut settings = GlobalSyncSettings {
            conflict: ConflictStrategy::SmartMerge,
            protect_modify_percentage: 100,
            ..Default::default()
        };

        sync_profile_with_backend(&va, &sa, &profile, &settings, &remote, false).unwrap();
        sync_profile_with_backend(&vb, &sb, &profile, &settings, &remote, false).unwrap();

        let edit_a = base_md.replace("First paragraph.", "First paragraph edited by A.");
        let edit_b = base_md.replace("Last paragraph.", "Last paragraph edited by B.");
        write_f(&va, "doc.md", edit_a.as_bytes());
        write_f(&vb, "doc.md", edit_b.as_bytes());
        sync_profile_with_backend(&vb, &sb, &profile, &settings, &remote, false).unwrap();
        let merged_out = sync_profile_with_backend(&va, &sa, &profile, &settings, &remote, false).unwrap();
        assert_eq!(merged_out.merged, 1);
        assert_eq!(merged_out.summary.conflicts, 0);
        let merged_text = std::fs::read_to_string(va.join("doc.md")).unwrap();
        assert!(merged_text.contains("edited by A.") && merged_text.contains("edited by B."));
        assert_eq!(remote.read("doc.md").unwrap(), merged_text.as_bytes());

        settings.conflict = ConflictStrategy::KeepNewer;
        write_f(&va, "ts.md", b"old local");
        crate::vfs::set_modified_ms(&va.join("ts.md"), 1_700_000_000_000).unwrap();
        remote.insert("ts.md", b"new remote", Some(1_700_000_100_000));
        *remote.head_calls.lock().unwrap() = 0;
        let out_newer = sync_profile_with_backend(&va, &sa, &profile, &settings, &remote, false).unwrap();
        assert_eq!(out_newer.summary.downloaded, 1);
        assert_eq!(*remote.head_calls.lock().unwrap(), 1);
        assert_eq!(std::fs::read(va.join("ts.md")).unwrap(), b"new remote");

        settings.conflict = ConflictStrategy::KeepLarger;
        write_f(&va, "sz.md", b"much much longer local content");
        remote.insert("sz.md", b"tiny", None);
        let out_larger = sync_profile_with_backend(&va, &sa, &profile, &settings, &remote, false).unwrap();
        assert_eq!(out_larger.summary.uploaded, 1);
        assert_eq!(remote.read("sz.md").unwrap(), b"much much longer local content");

        settings.conflict = ConflictStrategy::KeepLocal;
        write_f(&va, "kl.md", b"mine");
        remote.insert("kl.md", b"theirs", None);
        sync_profile_with_backend(&va, &sa, &profile, &settings, &remote, false).unwrap();
        assert_eq!(remote.read("kl.md").unwrap(), b"mine");

        settings.conflict = ConflictStrategy::KeepRemote;
        write_f(&va, "kr.md", b"mine");
        remote.insert("kr.md", b"theirs", None);
        sync_profile_with_backend(&va, &sa, &profile, &settings, &remote, false).unwrap();
        assert_eq!(std::fs::read(va.join("kr.md")).unwrap(), b"theirs");

        let _ = std::fs::remove_dir_all(&va);
        let _ = std::fs::remove_dir_all(&vb);
        let _ = std::fs::remove_dir_all(&sa);
        let _ = std::fs::remove_dir_all(&sb);
    }

    #[test]
    fn protect_modify_percentage_aborts_mass_delete_and_allows_override() {
        let vault = mk_tmp("omn-protect-vault");
        let state = mk_tmp("omn-protect-state");
        let remote = TestRemote::default();
        for i in 0..12 {
            write_f(&vault, &format!("n{i}.md"), format!("note {i}").as_bytes());
        }
        let profile = SyncProfile::new("guard", BackendConfig::default());
        let settings = GlobalSyncSettings {
            protect_modify_percentage: 50,
            ..Default::default()
        };

        let first = sync_profile_with_backend(&vault, &state, &profile, &settings, &remote, false).unwrap();
        assert_eq!(first.summary.uploaded, 12);

        for i in 0..8 {
            remote.remove(&format!("n{i}.md"));
        }
        let aborted = sync_profile_with_backend(&vault, &state, &profile, &settings, &remote, false).unwrap_err();
        match aborted {
            SyncError::ProtectAborted { side, affected, total, percent, threshold, deletes, .. } => {
                assert_eq!(side, ProtectSide::Local);
                assert_eq!(affected, 8);
                assert_eq!(total, 12);
                assert_eq!(percent, 66);
                assert_eq!(threshold, 50);
                assert_eq!(deletes, 8);
            }
            other => panic!("expected ProtectAborted, got {other:?}"),
        }
        for i in 0..12 {
            assert!(vault.join(format!("n{i}.md")).exists());
        }

        let overridden = sync_profile_with_backend(&vault, &state, &profile, &settings, &remote, true).unwrap();
        assert_eq!(overridden.summary.deleted_local, 8);
        assert!(!vault.join("n0.md").exists());
        assert!(vault.join("n11.md").exists());
        let _ = std::fs::remove_dir_all(&vault);
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn sync_directions_enforce_one_way_invariants() {
        let vault = mk_tmp("omn-dir-vault");
        let state = mk_tmp("omn-dir-state");
        let remote = TestRemote::default();
        write_f(&vault, "local.md", b"local");
        remote.insert("remote.md", b"remote", None);

        let push_only = SyncProfile::new("push", BackendConfig::default());
        let mut settings = GlobalSyncSettings {
            direction: SyncDirection::IncrementalPushOnly,
            protect_modify_percentage: 100,
            ..Default::default()
        };
        let out = sync_profile_with_backend(&vault, &state, &push_only, &settings, &remote, false).unwrap();
        assert_eq!(out.summary.uploaded, 1);
        assert_eq!(out.summary.downloaded, 0);
        assert_eq!(out.summary.deleted_remote, 0);
        assert!(!vault.join("remote.md").exists());
        assert!(remote.read("remote.md").is_some());

        let mut push_del = push_only.clone();
        push_del.id = "push-del".into();
        settings.direction = SyncDirection::IncrementalPushAndDelete;
        let out_pd = sync_profile_with_backend(&vault, &state, &push_del, &settings, &remote, false).unwrap();
        assert_eq!(out_pd.summary.deleted_remote, 1);
        assert!(remote.read("remote.md").is_none());

        remote.insert("from_cloud.md", b"cloud", None);
        let pull_only = SyncProfile::new("pull", BackendConfig::default());
        settings.direction = SyncDirection::IncrementalPullOnly;
        let out_po = sync_profile_with_backend(&vault, &state, &pull_only, &settings, &remote, false).unwrap();
        assert_eq!(out_po.summary.downloaded, 1);
        assert_eq!(out_po.summary.uploaded, 0);
        assert_eq!(out_po.summary.deleted_local, 0);
        assert!(vault.join("local.md").exists());
        assert!(vault.join("from_cloud.md").exists());

        write_f(&vault, "extra_local.md", b"extra");
        let mut pull_del = pull_only.clone();
        pull_del.id = "pull-del".into();
        settings.direction = SyncDirection::IncrementalPullAndDelete;
        let out_pld = sync_profile_with_backend(&vault, &state, &pull_del, &settings, &remote, false).unwrap();
        assert_eq!(out_pld.summary.deleted_local, 1);
        assert!(!vault.join("extra_local.md").exists());

        let _ = std::fs::remove_dir_all(&vault);
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn multi_backend_simultaneous_sync_isolates_failures_cascades_and_supports_e2ee() {
        let vault = mk_tmp("omn-multi-vault");
        let state = mk_tmp("omn-multi-state");
        write_f(&vault, "a.md", b"initial local");

        let r1 = TestRemote::default();
        let r2_raw = TestRemote::default();
        let r3 = TestRemote::default();
        r2_raw.insert("from_b.md", b"plain from b", None);
        *r3.fail_list.lock().unwrap() = Some("network offline".into());

        let p1 = SyncProfile {
            id: "b-s3".into(),
            name: "S3 Encrypted".into(),
            enabled: true,
            backend: BackendConfig::default(),
        };
        let p2 = SyncProfile {
            id: "b-gdrive".into(),
            name: "Drive".into(),
            enabled: true,
            backend: BackendConfig::GoogleDrive(GoogleDriveConfig::default()),
        };
        let p3 = SyncProfile {
            id: "b-offline".into(),
            name: "Offline DAV".into(),
            enabled: true,
            backend: BackendConfig::WebDav(WebDavConfig::default()),
        };
        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: vault.display().to_string(),
            settings: GlobalSyncSettings {
                encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: true },
                protect_modify_percentage: 100,
                ..Default::default()
            },
            profiles: vec![p1.clone(), p2.clone(), p3.clone()],
        };

        let report = sync_multi_with_factory(&vault, &state, &cfg, &SyncRunOptions::default(), |p| {
            match p.id.as_str() {
                "b-s3" => {
                    let enc = EncryptedBackend::with_params(r1.clone(), "vault-secret-1", true, crypt::KdfParams::fast_for_test())
                        .map_err(SyncError::EncryptionMismatch)?;
                    Ok(Box::new(enc))
                }
                "b-gdrive" => Ok(Box::new(r2_raw.clone())),
                "b-offline" => Ok(Box::new(r3.clone())),
                _ => Err(SyncError::ConfigInvalid("unknown".into())),
            }
        });

        assert_eq!(report.passes, 2);
        assert_eq!(report.results.len(), 3);
        assert!(report.results[0].outcome.is_ok());
        assert!(report.results[1].outcome.is_ok());
        assert!(report.results[2].outcome.is_err());

        assert_eq!(std::fs::read(vault.join("from_b.md")).unwrap(), b"plain from b");
        assert_eq!(r2_raw.read("a.md").unwrap(), b"initial local");
        let r1_enc_reader = EncryptedBackend::with_params(r1.clone(), "vault-secret-1", true, crypt::KdfParams::fast_for_test()).unwrap();
        assert_eq!(r1_enc_reader.get_object("a.md").unwrap(), b"initial local");
        assert_eq!(r1_enc_reader.get_object("from_b.md").unwrap(), b"plain from b");

        let states = load_all_backend_states(&state, &vault, &cfg);
        assert!(states["b-s3"].last_success_at.is_some() && states["b-s3"].last_error.is_none());
        assert!(states["b-gdrive"].last_success_at.is_some());
        assert!(states["b-offline"].last_success_at.is_none() && states["b-offline"].last_error.is_some());

        let _ = std::fs::remove_dir_all(&vault);
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn partial_import_export_redacts_secrets_supports_uri_encrypted_and_preserves_local_keys() {
        let secrets = SecretStore::memory();
        let s3_id = "p-s3".to_string();
        let gd_id = "p-gd".to_string();
        secrets.set(&s3_id, SECRET_S3_ACCESS_KEY, "AK_SECRET").unwrap();
        secrets.set(&s3_id, SECRET_S3_SECRET_KEY, "SK_TOP_SECRET").unwrap();
        secrets.set_global_passphrase("E2EE_PASS").unwrap();
        secrets.set_oauth_tokens(&gd_id, &OAuthTokenSet {
            access_token: "OAUTH_ACCESS_NEVER_EXPORT".into(),
            refresh_token: "OAUTH_REFRESH_NEVER_EXPORT".into(),
            expires_at: 9999,
            ..Default::default()
        }).unwrap();

        let cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: String::new(),
            settings: GlobalSyncSettings {
                direction: SyncDirection::IncrementalPushOnly,
                conflict: ConflictStrategy::KeepNewer,
                encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: true },
                protect_modify_percentage: 40,
                sync_on_save: true,
                sync_on_save_delay_secs: 10,
                show_status_bar: true,
                ..Default::default()
            },
            profiles: vec![
                SyncProfile {
                    id: s3_id.clone(),
                    name: "Work R2".into(),
                    enabled: true,
                    backend: BackendConfig::S3(S3Config {
                        endpoint: "https://r2.example.com".into(),
                        bucket: "notes".into(),
                        region: "auto".into(),
                        prefix: "omn".into(),
                        access_key: "AK_SECRET".into(),
                        secret_key: "SK_TOP_SECRET".into(),
                        path_style: false,
                    }),
                },
                SyncProfile {
                    id: gd_id.clone(),
                    name: "My Drive".into(),
                    enabled: true,
                    backend: BackendConfig::GoogleDrive(GoogleDriveConfig {
                        client_id: "gd-client-id".into(),
                        remote_path: "OhMyNotes".into(),
                        ..Default::default()
                    }),
                },
            ],
        };

        let redacted = export_partial_json(&cfg, &secrets, &ExportSelection::default()).unwrap();
        assert!(!redacted.contains("SK_TOP_SECRET"));
        assert!(!redacted.contains("AK_SECRET"));
        assert!(!redacted.contains("E2EE_PASS"));
        assert!(!redacted.contains("OAUTH_ACCESS_NEVER_EXPORT"));
        assert!(!redacted.contains("OAUTH_REFRESH_NEVER_EXPORT"));

        let with_secrets = export_partial_json(&cfg, &secrets, &ExportSelection {
            include_secrets: true,
            ..Default::default()
        }).unwrap();
        assert!(with_secrets.contains("SK_TOP_SECRET"));
        assert!(with_secrets.contains("E2EE_PASS"));
        assert!(!with_secrets.contains("OAUTH_ACCESS_NEVER_EXPORT"));
        assert!(!with_secrets.contains("OAUTH_REFRESH_NEVER_EXPORT"));

        let global_only = export_partial_json(&cfg, &secrets, &ExportSelection {
            include_backends: false,
            include_sync_options: true,
            include_encryption_settings: false,
            include_status_bar: false,
            include_secrets: false,
            ..Default::default()
        }).unwrap();
        let pv_global = parse_import_payload(&global_only, None).unwrap();
        assert!(pv_global.profiles.is_empty());
        assert_eq!(pv_global.settings.direction, Some(SyncDirection::IncrementalPushOnly));
        assert_eq!(pv_global.settings.encryption, None);
        assert_eq!(pv_global.settings.show_status_bar, None);

        let uri = export_partial_uri(&cfg, &secrets, &ExportSelection {
            backend_ids: vec![s3_id.clone()],
            include_secrets: true,
            encrypt_bundle_passphrase: Some("transfer-pw-99".into()),
            ..Default::default()
        }).unwrap();
        assert!(uri.starts_with(SYNC_IMPORT_URI_PREFIX));
        assert!(parse_import_payload(&uri, None).is_err());
        assert!(parse_import_payload(&uri, Some("wrong")).is_err());
        let preview_enc = parse_import_payload(&uri, Some("transfer-pw-99")).unwrap();
        let legacy_uri = uri.replacen("ohmynotes://", "ohmynote://", 1);
        let preview_legacy = parse_import_payload(&legacy_uri, Some("transfer-pw-99")).unwrap();
        assert_eq!(preview_legacy.profiles.len(), 1);
        assert!(preview_enc.was_encrypted);
        assert_eq!(preview_enc.profiles.len(), 1);
        assert_eq!(preview_enc.profiles[0].secrets.s3_secret_key, "SK_TOP_SECRET");
        assert_eq!(preview_enc.settings.encryption_passphrase, "E2EE_PASS");

        let preview_redacted = parse_import_payload(&redacted, None).unwrap();
        let mut target = cfg.clone();
        target.settings.protect_modify_percentage = 80;
        let rep = apply_import(&mut target, &secrets, &preview_redacted).unwrap();
        assert_eq!(rep.updated, 2);
        assert!(rep.updated_global_settings);
        assert!(rep.preserved_secrets >= 3);
        assert_eq!(target.settings.protect_modify_percentage, 40);
        assert_eq!(secrets.get_global_passphrase().unwrap().as_deref(), Some("E2EE_PASS"));
        if let BackendConfig::S3(ref s) = target.profiles[0].backend {
            assert_eq!(s.secret_key, "SK_TOP_SECRET");
        } else {
            panic!("expected S3");
        }

        let legacy_v1 = serde_json::json!({
            "format": "ohmynote-sync-config",
            "version": 1,
            "exported_at": 100,
            "includes_secrets": true,
            "show_status_bar": false,
            "profiles": [
                {
                    "id": "p-legacy",
                    "name": "Old S3",
                    "enabled": true,
                    "backend": { "type": "s3", "endpoint": "https://s3.example.com", "bucket": "old", "region": "auto", "prefix": "", "access_key": "", "secret_key": "", "path_style": true },
                    "direction": "incremental_pull_only",
                    "conflict": "keep_larger",
                    "protect_modify_percentage": 25,
                    "encryption": { "mode": "omn_e2ee", "encrypt_filenames": false },
                    "secrets": { "encryption_passphrase": "LEGACY_BUNDLE_PW" }
                }
            ]
        });
        let pv_v1 = parse_import_payload(&legacy_v1.to_string(), None).unwrap();
        assert_eq!(pv_v1.settings.direction, Some(SyncDirection::IncrementalPullOnly));
        assert_eq!(pv_v1.settings.conflict, Some(ConflictStrategy::KeepLarger));
        assert_eq!(pv_v1.settings.protect_modify_percentage, Some(25));
        assert_eq!(pv_v1.settings.show_status_bar, Some(false));
        assert_eq!(pv_v1.settings.encryption_passphrase, "LEGACY_BUNDLE_PW");
        let dst_sec = SecretStore::memory();
        let mut dst_cfg = MultiSyncConfig::default();
        let rep_v1 = apply_import(&mut dst_cfg, &dst_sec, &pv_v1).unwrap();
        assert_eq!(rep_v1.added, 1);
        assert!(rep_v1.updated_global_settings);
        assert_eq!(dst_cfg.settings.direction, SyncDirection::IncrementalPullOnly);
        assert_eq!(dst_sec.get_global_passphrase().unwrap().as_deref(), Some("LEGACY_BUNDLE_PW"));
    }

    #[test]
    fn gdrive_config_backward_compat_normalization_validation_and_export() {
        let legacy_json = r#"{"client_id":"cid-1","remote_path":"","use_app_data":false,"account_email":"a@b.com","root_folder_id":""}"#;
        let legacy: GoogleDriveConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(legacy.client_id, "cid-1");
        assert!(legacy.drive_id.is_empty());
        assert!(legacy.drive_name.is_empty());
        assert!(legacy.folder_name.is_empty());
        assert!(!legacy.is_shared_drive());
        assert!(!legacy.has_explicit_folder());
        assert_eq!(legacy.normalized_remote_path(), "OhMyNotes");
        assert!(legacy.validate().is_ok());

        let my_drive_custom = GoogleDriveConfig {
            remote_path: "/Notes/Work/".into(),
            ..Default::default()
        };
        assert_eq!(my_drive_custom.normalized_remote_path(), "Notes/Work");

        let my_drive_folder = GoogleDriveConfig {
            root_folder_id: "fld-123".into(),
            folder_name: "Team Notes".into(),
            remote_path: String::new(),
            ..Default::default()
        };
        assert!(my_drive_folder.has_explicit_folder());
        assert!(!my_drive_folder.is_shared_drive());
        assert_eq!(my_drive_folder.normalized_remote_path(), "");

        let my_drive_folder_sub = GoogleDriveConfig {
            root_folder_id: "fld-123".into(),
            remote_path: "Sub".into(),
            ..Default::default()
        };
        assert_eq!(my_drive_folder_sub.normalized_remote_path(), "Sub");

        let shared_root = GoogleDriveConfig {
            drive_id: "0ADrive123".into(),
            drive_name: "Company Wiki".into(),
            remote_path: String::new(),
            ..Default::default()
        };
        assert!(shared_root.is_shared_drive());
        assert_eq!(shared_root.effective_drive_id(), Some("0ADrive123"));
        assert_eq!(shared_root.normalized_remote_path(), "");
        assert!(shared_root.validate().is_ok());

        let shared_sub = GoogleDriveConfig {
            drive_id: "0ADrive123".into(),
            drive_name: "Company Wiki".into(),
            root_folder_id: "fld-sub".into(),
            folder_name: "Docs".into(),
            remote_path: "OhMyNotes".into(),
            ..Default::default()
        };
        assert_eq!(shared_sub.normalized_remote_path(), "OhMyNotes");

        let bad_drive = GoogleDriveConfig {
            drive_id: "bad/id".into(),
            ..Default::default()
        };
        assert!(bad_drive.validate().is_err());
        let bad_folder = GoogleDriveConfig {
            root_folder_id: "bad id".into(),
            ..Default::default()
        };
        assert!(bad_folder.validate().is_err());

        let app_data = GoogleDriveConfig {
            use_app_data: true,
            drive_id: "0ADrive123".into(),
            root_folder_id: "fld-sub".into(),
            ..Default::default()
        };
        assert!(!app_data.is_shared_drive());
        assert!(!app_data.has_explicit_folder());
        assert_eq!(app_data.effective_drive_id(), None);
        assert_eq!(app_data.effective_root_folder_id(), None);
        assert_eq!(app_data.normalized_remote_path(), "OhMyNotes");

        assert!(matches!(
            classify_backend_error("Google Drive list shared drives failed (HTTP 403 insufficientPermissions): Insufficient Permission".into()),
            SyncError::AuthRequired(_)
        ));

        let secrets = SecretStore::memory();
        let mut src_cfg = MultiSyncConfig::default();
        src_cfg.profiles.push(SyncProfile {
            id: "gd-shared".into(),
            name: "Team Drive".into(),
            enabled: true,
            backend: BackendConfig::GoogleDrive(shared_sub.clone()),
        });
        let exported = export_partial_json(&src_cfg, &secrets, &ExportSelection::default()).unwrap();
        let pv = parse_import_payload(&exported, None).unwrap();
        let mut dst_cfg = MultiSyncConfig::default();
        apply_import(&mut dst_cfg, &secrets, &pv).unwrap();
        assert_eq!(dst_cfg.profiles.len(), 1);
        match &dst_cfg.profiles[0].backend {
            BackendConfig::GoogleDrive(gd) => {
                assert_eq!(gd.drive_id, "0ADrive123");
                assert_eq!(gd.drive_name, "Company Wiki");
                assert_eq!(gd.root_folder_id, "fld-sub");
                assert_eq!(gd.folder_name, "Docs");
                assert_eq!(gd.remote_path, "OhMyNotes");
            }
            other => panic!("expected GoogleDrive, got {other:?}"),
        }
    }
}
