use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use fdl_core::local_backup::{
    self, BackupSpaceInput, BackupTrigger, LocalBackupEntry, LocalRestoreOptions,
};
use fdl_core::remote::cloud::local as cloud_local;
use fdl_core::remote::proxy;
use fdl_core::remote::s3::S3Config;
use fdl_core::remote::storage_sync::{
    self, BackendConfig, BackendState, ConflictStrategy, EncryptionConfig, EncryptionMode,
    ExportSelection, GlobalSyncSettings, MultiSyncConfig, RemoteHistoryVersion, SecretStore,
    SyncDirection, SyncProfile, SyncRunOptions, SyncSummary,
};
use fdl_core::remote::webdav::WebDavConfig;
use fdl_core::store::{self, Store, device, set_device_name};
use serde::{Deserialize, Serialize};

use crate::bridge::{BridgeError, BridgeResult};

const PROXY_FILE: &str = "android-sync-proxy.txt";
const CLOUD_LINK_KEY: &str = "android-main";
pub const STORAGE_VERSION_PREFIX: &str = "storage:";

static REMOTE_HISTORY_CACHE: OnceLock<Mutex<HashMap<String, Vec<RemoteHistoryVersion>>>> =
    OnceLock::new();

fn remote_history_cache() -> &'static Mutex<HashMap<String, Vec<RemoteHistoryVersion>>> {
    REMOTE_HISTORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreSettingsDto {
    pub device_id: String,
    pub device_name: String,
    pub local_history: bool,
    pub history_retention_days: u32,
    pub history_files: usize,
    pub history_bytes: u64,
    pub trash_days: u64,
    pub sync_proxy: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCoreSettingsInput {
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub local_history: Option<bool>,
    #[serde(default)]
    pub history_retention_days: Option<u32>,
    #[serde(default)]
    pub trash_days: Option<u64>,
    #[serde(default)]
    pub sync_proxy: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalSyncSettingsDto {
    pub direction: SyncDirection,
    pub conflict: ConflictStrategy,
    pub encryption_mode: EncryptionMode,
    pub encrypt_filenames: bool,
    pub has_passphrase: bool,
    pub protect_modify_percentage: u8,
    pub accurate_mtime: bool,
    pub sync_underscore_items: bool,
    pub auto_sync_mins: u32,
    pub sync_on_save: bool,
    pub sync_on_save_delay_secs: u64,
    pub show_status_bar: bool,
    pub prefer_remote_history: bool,
    pub local_history_keep_count: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct S3ProfileViewDto {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub path_style: bool,
    pub has_access_key: bool,
    pub has_secret_key: bool,
    pub access_key_preview: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavProfileViewDto {
    pub url: String,
    pub remote_path: String,
    pub username: String,
    pub has_password: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthProfileViewDto {
    pub account_email: String,
    pub remote_path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummaryDto {
    pub uploaded: usize,
    pub downloaded: usize,
    pub deleted_local: usize,
    pub deleted_remote: usize,
    pub conflicts: usize,
    pub unchanged: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendStateDto {
    pub synced_file_count: usize,
    pub last_success_at: Option<u64>,
    pub last_error: Option<String>,
    pub last_error_at: Option<u64>,
    pub last_summary: Option<SyncSummaryDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProfileDto {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s3: Option<S3ProfileViewDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webdav: Option<WebDavProfileViewDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthProfileViewDto>,
    pub state: BackendStateDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncStatusDto {
    pub connected: bool,
    pub server_url: String,
    pub user_name: String,
    pub user_email: String,
    pub linked_library_id: Option<String>,
    pub e2ee_enabled: bool,
    pub e2ee_locked: bool,
    pub sync_paused: bool,
    pub conflicts_count: usize,
    pub known_servers: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOverviewDto {
    pub settings: GlobalSyncSettingsDto,
    pub profiles: Vec<SyncProfileDto>,
    pub cloud: CloudSyncStatusDto,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSyncProfileInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub kind: String,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub bucket: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub path_style: Option<bool>,
    #[serde(default)]
    pub access_key: Option<String>,
    #[serde(default)]
    pub secret_key: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub remote_path: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateGlobalSyncInput {
    #[serde(default)]
    pub direction: Option<SyncDirection>,
    #[serde(default)]
    pub conflict: Option<ConflictStrategy>,
    #[serde(default)]
    pub encryption_mode: Option<EncryptionMode>,
    #[serde(default)]
    pub encrypt_filenames: Option<bool>,
    #[serde(default)]
    pub passphrase: Option<String>,
    #[serde(default)]
    pub clear_passphrase: bool,
    #[serde(default)]
    pub protect_modify_percentage: Option<u8>,
    #[serde(default)]
    pub accurate_mtime: Option<bool>,
    #[serde(default)]
    pub sync_underscore_items: Option<bool>,
    #[serde(default)]
    pub auto_sync_mins: Option<u32>,
    #[serde(default)]
    pub sync_on_save: Option<bool>,
    #[serde(default)]
    pub sync_on_save_delay_secs: Option<u64>,
    #[serde(default)]
    pub show_status_bar: Option<bool>,
    #[serde(default)]
    pub prefer_remote_history: Option<bool>,
    #[serde(default)]
    pub local_history_keep_count: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionDto {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendRunItemDto {
    pub backend_id: String,
    pub backend_name: String,
    pub ok: bool,
    pub uploaded: usize,
    pub downloaded: usize,
    pub deleted_local: usize,
    pub deleted_remote: usize,
    pub merged: usize,
    pub conflicts: usize,
    pub unchanged: usize,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRunResultDto {
    pub all_ok: bool,
    pub local_mutated: bool,
    pub passes: usize,
    pub results: Vec<BackendRunItemDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportBundleDto {
    pub uri: String,
    pub json: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBundleResultDto {
    pub added: usize,
    pub updated: usize,
    pub preserved_secrets: usize,
    pub updated_global_settings: bool,
    pub was_encrypted: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncRunDto {
    pub uploaded: usize,
    pub downloaded: usize,
    pub merged: usize,
    pub conflicts: usize,
    pub local_mutated: bool,
    pub status: CloudSyncStatusDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBackupDto {
    pub file_name: String,
    pub path: String,
    pub archive_bytes: u64,
    pub created_at: u64,
    pub file_count: usize,
    pub total_bytes: u64,
    pub valid: bool,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreBackupResultDto {
    pub total_files: usize,
    pub config_files_restored: usize,
}

pub fn proxy_file(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("config").join(PROXY_FILE)
}

pub fn load_proxy(app_data_dir: &Path) -> String {
    std::fs::read_to_string(proxy_file(app_data_dir))
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn apply_saved_proxy(app_data_dir: &Path) {
    let p = load_proxy(app_data_dir);
    proxy::set_override((!p.is_empty() && proxy::valid(&p)).then_some(p));
}

pub fn save_proxy(app_data_dir: &Path, raw: &str) -> BridgeResult<String> {
    let clean = raw.trim().to_string();
    let path = proxy_file(app_data_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| BridgeError::new("io_error", e.to_string()))?;
    }
    if clean.is_empty() {
        let _ = std::fs::remove_file(&path);
        proxy::set_override(None);
    } else {
        if !proxy::valid(&clean) {
            return Err(BridgeError::new(
                "invalid_arg",
                format!("Invalid proxy URL: {clean}"),
            ));
        }
        store::write_atomic(&path, clean.as_bytes())
            .map_err(|e| BridgeError::new("io_error", e.to_string()))?;
        proxy::set_override(Some(clean.clone()));
    }
    Ok(clean)
}

pub fn get_core_settings(store: &Store, app_data_dir: &Path) -> CoreSettingsDto {
    let dev = device();
    let s = store.settings();
    let (history_files, history_bytes) = store.history_usage();
    CoreSettingsDto {
        device_id: dev.id,
        device_name: dev.name,
        local_history: s.keeps_history(),
        history_retention_days: s.history_retention_days(),
        history_files,
        history_bytes,
        trash_days: s.trash_days(),
        sync_proxy: load_proxy(app_data_dir),
    }
}

pub fn update_core_settings(
    store: &Store,
    app_data_dir: &Path,
    input: UpdateCoreSettingsInput,
) -> BridgeResult<CoreSettingsDto> {
    if let Some(name) = input.device_name {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            set_device_name(trimmed);
        }
    }
    if let Some(proxy_val) = input.sync_proxy {
        save_proxy(app_data_dir, &proxy_val)?;
    }
    let mut settings = store.settings();
    let mut dirty = false;
    if let Some(on) = input.local_history {
        settings.set_keeps_history(on);
        dirty = true;
    }
    if let Some(days) = input.history_retention_days {
        settings.set_history_retention_days(days);
        dirty = true;
    }
    if let Some(days) = input.trash_days {
        settings.set_trash_days(days);
        dirty = true;
    }
    if dirty {
        store
            .save_settings(&settings)
            .map_err(BridgeError::from_anyhow)?;
    }
    Ok(get_core_settings(store, app_data_dir))
}

pub fn clear_history(store: &Store, app_data_dir: &Path) -> BridgeResult<CoreSettingsDto> {
    store.clear_history().map_err(BridgeError::from_anyhow)?;
    Ok(get_core_settings(store, app_data_dir))
}

fn sync_config_paths(app_data_dir: &Path) -> (PathBuf, PathBuf) {
    let config_path = app_data_dir
        .join("config")
        .join("settings")
        .join("storage-sync.json");
    let secrets_path = app_data_dir
        .join("local")
        .join("storage-sync")
        .join("secrets.json");
    (config_path, secrets_path)
}

fn sync_paths(library_dir: &Path, app_data_dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let (config_path, secrets_path) = sync_config_paths(app_data_dir);
    let state_root = storage_sync::vault_state_dir(library_dir);
    (config_path, secrets_path, state_root)
}

fn try_load_sync_cfg(app_data_dir: &Path) -> BridgeResult<(MultiSyncConfig, SecretStore, PathBuf)> {
    let (config_path, secrets_path) = sync_config_paths(app_data_dir);
    let secrets = SecretStore::file_only(secrets_path);
    let cfg = MultiSyncConfig::try_load_from(&config_path, &secrets)
        .map_err(|e| BridgeError::new("config_invalid", e))?;
    Ok((cfg, secrets, config_path))
}

fn try_load_sync_cfg_with_state(
    library_dir: &Path,
    app_data_dir: &Path,
) -> BridgeResult<(MultiSyncConfig, SecretStore, PathBuf, PathBuf)> {
    let (config_path, secrets_path, state_root) = sync_paths(library_dir, app_data_dir);
    let secrets = SecretStore::file_only(secrets_path);
    let cfg = MultiSyncConfig::try_load_from(&config_path, &secrets)
        .map_err(|e| BridgeError::new("config_invalid", e))?;
    Ok((cfg, secrets, config_path, state_root))
}

fn load_sync_cfg_with_state(
    library_dir: &Path,
    app_data_dir: &Path,
) -> (MultiSyncConfig, SecretStore, PathBuf, PathBuf) {
    let (config_path, secrets_path, state_root) = sync_paths(library_dir, app_data_dir);
    let secrets = SecretStore::file_only(secrets_path);
    let cfg = MultiSyncConfig::load_from(&config_path, &secrets);
    (cfg, secrets, config_path, state_root)
}

fn norm_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

fn norm_rel(raw: &str) -> &str {
    raw.trim().trim_matches('/')
}

fn same_profile_target(p: &SyncProfile, input: &SaveSyncProfileInput) -> bool {
    match (&p.backend, input.kind.as_str()) {
        (BackendConfig::WebDav(w), "webdav") => {
            norm_url(&w.url)
                .eq_ignore_ascii_case(norm_url(input.url.as_deref().unwrap_or_default()))
                && norm_rel(&w.remote_path)
                    == norm_rel(input.remote_path.as_deref().unwrap_or_default())
                && w.username.trim() == input.username.as_deref().unwrap_or_default().trim()
        }
        (BackendConfig::S3(s), "s3") => {
            norm_url(&s.endpoint)
                .eq_ignore_ascii_case(norm_url(input.endpoint.as_deref().unwrap_or_default()))
                && s.bucket.trim() == input.bucket.as_deref().unwrap_or_default().trim()
                && norm_rel(&s.prefix) == norm_rel(input.prefix.as_deref().unwrap_or_default())
        }
        _ => false,
    }
}

fn mask_key(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 6 {
        return "••••".to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 2..].iter().collect();
    format!("{head}••••{tail}")
}

fn map_summary(s: &SyncSummary) -> SyncSummaryDto {
    SyncSummaryDto {
        uploaded: s.uploaded,
        downloaded: s.downloaded,
        deleted_local: s.deleted_local,
        deleted_remote: s.deleted_remote,
        conflicts: s.conflicts,
        unchanged: s.unchanged,
    }
}

fn map_state(st: &BackendState) -> BackendStateDto {
    BackendStateDto {
        synced_file_count: st.files.len(),
        last_success_at: st.last_success_at,
        last_error: st.last_error.clone(),
        last_error_at: st.last_error_at,
        last_summary: st.last_summary.as_ref().map(map_summary),
    }
}

fn map_profile(p: &SyncProfile, st: &BackendState) -> SyncProfileDto {
    let (s3, webdav, oauth) = match &p.backend {
        BackendConfig::S3(c) => (
            Some(S3ProfileViewDto {
                endpoint: c.endpoint.clone(),
                bucket: c.bucket.clone(),
                region: c.region.clone(),
                prefix: c.prefix.clone(),
                path_style: c.path_style,
                has_access_key: !c.access_key.trim().is_empty(),
                has_secret_key: !c.secret_key.trim().is_empty(),
                access_key_preview: mask_key(&c.access_key),
            }),
            None,
            None,
        ),
        BackendConfig::WebDav(c) => (
            None,
            Some(WebDavProfileViewDto {
                url: c.url.clone(),
                remote_path: c.remote_path.clone(),
                username: c.username.clone(),
                has_password: !c.password.is_empty(),
            }),
            None,
        ),
        BackendConfig::GoogleDrive(c) => (
            None,
            None,
            Some(OAuthProfileViewDto {
                account_email: c.account_email.clone(),
                remote_path: c.remote_path.clone(),
            }),
        ),
        BackendConfig::OneDrive(c) => (
            None,
            None,
            Some(OAuthProfileViewDto {
                account_email: c.account_email.clone(),
                remote_path: c.remote_path.clone(),
            }),
        ),
        BackendConfig::Dropbox(c) => (
            None,
            None,
            Some(OAuthProfileViewDto {
                account_email: c.account_email.clone(),
                remote_path: c.remote_path.clone(),
            }),
        ),
    };
    SyncProfileDto {
        id: p.id.clone(),
        name: p.name.clone(),
        enabled: p.enabled,
        kind: p.backend.kind_name().to_string(),
        s3,
        webdav,
        oauth,
        state: map_state(st),
    }
}

fn cloud_home(app_data_dir: &Path) -> cloud_local::Home {
    let data = app_data_dir.join("local");
    let base = cloud_local::selected(&data).unwrap_or_else(cloud_local::official_base);
    cloud_local::Home::at(&data, &base)
}

pub fn cloud_status(app_data_dir: &Path) -> CloudSyncStatusDto {
    let data = app_data_dir.join("local");
    let home = cloud_home(app_data_dir);
    let cfg = home.load();
    let has_token = home.token().is_some();
    let connected = has_token && !home.base.trim().is_empty() && cfg.user.is_some();
    let user_name = cfg
        .user
        .as_ref()
        .map(|u| u.name.clone())
        .unwrap_or_default();
    let user_email = cfg
        .user
        .as_ref()
        .map(|u| u.email.clone())
        .unwrap_or_default();
    let linked = cfg
        .link(CLOUD_LINK_KEY)
        .or_else(|| cfg.folders.first());
    let linked_library_id = linked.map(|l| l.library.clone());
    let e2ee_enabled = linked
        .map(|l| home.is_encrypted(&l.library))
        .unwrap_or(false)
        || !cfg.encrypted.is_empty();
    let e2ee_locked = e2ee_enabled && home.device_keys().is_none();
    let sync_paused = cloud_local::switched_off(&data);
    let conflicts_count = linked
        .map(|l| home.conflicts(&l.key))
        .unwrap_or(0);
    CloudSyncStatusDto {
        connected,
        server_url: home.base.clone(),
        user_name,
        user_email,
        linked_library_id,
        e2ee_enabled,
        e2ee_locked,
        sync_paused,
        conflicts_count,
        known_servers: cloud_local::known_servers(&data),
    }
}

pub fn sync_get_overview(library_dir: &Path, app_data_dir: &Path) -> SyncOverviewDto {
    let (cfg, secrets, _, state_root) = load_sync_cfg_with_state(library_dir, app_data_dir);
    let states = storage_sync::load_all_backend_states(&state_root, library_dir, &cfg);
    let has_passphrase = secrets.get_global_passphrase().ok().flatten().is_some();
    let settings = GlobalSyncSettingsDto {
        direction: cfg.settings.direction,
        conflict: cfg.settings.conflict,
        encryption_mode: cfg.settings.encryption.mode,
        encrypt_filenames: cfg.settings.encryption.encrypt_filenames,
        has_passphrase,
        protect_modify_percentage: cfg.settings.protect_modify_percentage,
        accurate_mtime: cfg.settings.accurate_mtime,
        sync_underscore_items: cfg.settings.sync_underscore_items,
        auto_sync_mins: cfg.settings.auto_sync_mins,
        sync_on_save: cfg.settings.sync_on_save,
        sync_on_save_delay_secs: cfg.settings.sync_on_save_delay_secs,
        show_status_bar: cfg.settings.show_status_bar,
        prefer_remote_history: cfg.settings.prefer_remote_history,
        local_history_keep_count: cfg.settings.local_history_keep_count,
    };
    let profiles = cfg
        .profiles
        .iter()
        .map(|p| {
            let st = states.get(&p.id).cloned().unwrap_or_default();
            map_profile(p, &st)
        })
        .collect();
    SyncOverviewDto {
        settings,
        profiles,
        cloud: cloud_status(app_data_dir),
    }
}

pub fn sync_save_profile(
    library_dir: &Path,
    app_data_dir: &Path,
    input: SaveSyncProfileInput,
) -> BridgeResult<SyncOverviewDto> {
    let (mut cfg, secrets, config_path) = try_load_sync_cfg(app_data_dir)?;
    cfg.vault_path = library_dir.to_string_lossy().into_owned();
    let explicit_id = input
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let existing = match explicit_id {
        Some(id) => cfg.profile(id).cloned(),
        None => cfg
            .profiles
            .iter()
            .find(|p| same_profile_target(p, &input))
            .cloned(),
    };
    let id = explicit_id
        .map(str::to_string)
        .or_else(|| existing.as_ref().map(|p| p.id.clone()))
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    let name = input.name.trim();
    let profile_name = if name.is_empty() {
        match input.kind.as_str() {
            "webdav" => "WebDAV".to_string(),
            _ => "S3".to_string(),
        }
    } else {
        name.to_string()
    };

    let backend = match input.kind.as_str() {
        "webdav" => {
            let old_pw = existing.as_ref().and_then(|p| match &p.backend {
                BackendConfig::WebDav(w) if !w.password.is_empty() => Some(w.password.clone()),
                _ => None,
            });
            let pw_in = input.password.unwrap_or_default();
            let password = if pw_in.is_empty() {
                old_pw.unwrap_or_default()
            } else {
                pw_in
            };
            BackendConfig::WebDav(WebDavConfig {
                url: input.url.unwrap_or_default().trim().to_string(),
                remote_path: input.remote_path.unwrap_or_default().trim().to_string(),
                username: input.username.unwrap_or_default().trim().to_string(),
                password,
            })
        }
        "s3" => {
            let (old_ak, old_sk) = existing
                .as_ref()
                .and_then(|p| match &p.backend {
                    BackendConfig::S3(s) => Some((
                        (!s.access_key.is_empty()).then(|| s.access_key.clone()),
                        (!s.secret_key.is_empty()).then(|| s.secret_key.clone()),
                    )),
                    _ => None,
                })
                .unwrap_or((None, None));
            let ak_in = input.access_key.unwrap_or_default();
            let sk_in = input.secret_key.unwrap_or_default();
            BackendConfig::S3(S3Config {
                endpoint: input.endpoint.unwrap_or_default().trim().to_string(),
                bucket: input.bucket.unwrap_or_default().trim().to_string(),
                region: input.region.unwrap_or_default().trim().to_string(),
                prefix: input.prefix.unwrap_or_default().trim().to_string(),
                access_key: if ak_in.trim().is_empty() {
                    old_ak.unwrap_or_default()
                } else {
                    ak_in.trim().to_string()
                },
                secret_key: if sk_in.trim().is_empty() {
                    old_sk.unwrap_or_default()
                } else {
                    sk_in.trim().to_string()
                },
                path_style: input.path_style.unwrap_or(false),
            })
        }
        other => {
            return Err(BridgeError::new(
                "invalid_arg",
                format!("Unsupported sync profile kind: {other}"),
            ));
        }
    };

    let profile = SyncProfile {
        id,
        name: profile_name,
        enabled: input.enabled,
        backend,
    };
    profile
        .validate()
        .map_err(|e| BridgeError::new("invalid_arg", e))?;
    cfg.upsert_profile(profile);
    cfg.save_to(&config_path, &secrets)
        .map_err(|e| BridgeError::new("io_error", e))?;
    Ok(sync_get_overview(library_dir, app_data_dir))
}

pub fn sync_toggle_profile(
    library_dir: &Path,
    app_data_dir: &Path,
    id: &str,
    enabled: bool,
) -> BridgeResult<SyncOverviewDto> {
    let (mut cfg, secrets, config_path) = try_load_sync_cfg(app_data_dir)?;
    let profile = cfg
        .profile_mut(id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Sync profile {id} not found")))?;
    profile.enabled = enabled;
    cfg.save_to(&config_path, &secrets)
        .map_err(|e| BridgeError::new("io_error", e))?;
    Ok(sync_get_overview(library_dir, app_data_dir))
}

pub fn sync_delete_profile(
    library_dir: &Path,
    app_data_dir: &Path,
    id: &str,
) -> BridgeResult<SyncOverviewDto> {
    let (mut cfg, secrets, config_path) = try_load_sync_cfg(app_data_dir)?;
    cfg.remove_profile(id, &secrets)
        .map_err(|e| BridgeError::new("io_error", e))?;
    cfg.save_to(&config_path, &secrets)
        .map_err(|e| BridgeError::new("io_error", e))?;
    Ok(sync_get_overview(library_dir, app_data_dir))
}

pub fn sync_update_global_settings(
    library_dir: &Path,
    app_data_dir: &Path,
    input: UpdateGlobalSyncInput,
) -> BridgeResult<SyncOverviewDto> {
    let (mut cfg, secrets, config_path) = try_load_sync_cfg(app_data_dir)?;
    cfg.vault_path = library_dir.to_string_lossy().into_owned();
    let s: &mut GlobalSyncSettings = &mut cfg.settings;
    if let Some(d) = input.direction {
        s.direction = d;
    }
    if let Some(c) = input.conflict {
        s.conflict = c;
    }
    if let Some(mode) = input.encryption_mode {
        s.encryption = EncryptionConfig {
            mode,
            encrypt_filenames: input
                .encrypt_filenames
                .unwrap_or(s.encryption.encrypt_filenames),
        };
    } else if let Some(ef) = input.encrypt_filenames {
        s.encryption.encrypt_filenames = ef;
    }
    if input.clear_passphrase {
        secrets
            .delete_global_passphrase()
            .map_err(|e| BridgeError::new("io_error", e))?;
    } else if let Some(pw) = input.passphrase
        && !pw.is_empty()
    {
        secrets
            .set_global_passphrase(&pw)
            .map_err(|e| BridgeError::new("io_error", e))?;
    }
    if let Some(pct) = input.protect_modify_percentage {
        s.protect_modify_percentage = pct.clamp(1, 100);
    }
    if let Some(v) = input.accurate_mtime {
        s.accurate_mtime = v;
    }
    if let Some(v) = input.sync_underscore_items {
        s.sync_underscore_items = v;
    }
    if let Some(v) = input.auto_sync_mins {
        s.auto_sync_mins = v;
    }
    if let Some(v) = input.sync_on_save {
        s.sync_on_save = v;
    }
    if let Some(v) = input.sync_on_save_delay_secs {
        s.sync_on_save_delay_secs = v.max(1);
    }
    if let Some(v) = input.show_status_bar {
        s.show_status_bar = v;
    }
    if let Some(v) = input.prefer_remote_history {
        s.prefer_remote_history = v;
    }
    if let Some(v) = input.local_history_keep_count {
        s.local_history_keep_count = v.max(1);
    }
    if s.prefer_remote_history && s.local_history_keep_count == 0 {
        s.local_history_keep_count = storage_sync::DEFAULT_LOCAL_HISTORY_KEEP_COUNT;
    }
    s.validate()
        .map_err(|e| BridgeError::new("invalid_arg", e))?;
    cfg.save_to(&config_path, &secrets)
        .map_err(|e| BridgeError::new("io_error", e))?;
    Ok(sync_get_overview(library_dir, app_data_dir))
}

pub fn sync_test_profile(app_data_dir: &Path, id: &str) -> BridgeResult<TestConnectionDto> {
    let (cfg, secrets, _) = try_load_sync_cfg(app_data_dir)?;
    let profile = cfg
        .profile(id)
        .ok_or_else(|| BridgeError::new("not_found", format!("Sync profile {id} not found")))?;
    match storage_sync::test_profile(profile, &cfg.settings, &secrets) {
        Ok(()) => Ok(TestConnectionDto {
            ok: true,
            message: "Connection verified".to_string(),
        }),
        Err(e) => Ok(TestConnectionDto {
            ok: false,
            message: e,
        }),
    }
}

pub fn sync_run_now(
    library_dir: &Path,
    app_data_dir: &Path,
    only_backends: Option<Vec<String>>,
    override_protect: bool,
) -> BridgeResult<SyncRunResultDto> {
    let (cfg, secrets, _, state_root) = try_load_sync_cfg_with_state(library_dir, app_data_dir)?;
    if cfg.enabled_profiles().is_empty() {
        return Err(BridgeError::new(
            "invalid_arg",
            "No enabled sync backends configured",
        ));
    }
    let opts = SyncRunOptions {
        override_protect,
        only_backends,
        max_passes: 2,
        ..Default::default()
    };
    let report = storage_sync::sync_multi(library_dir, &state_root, &cfg, &secrets, &opts);
    let all_ok = report.all_ok();
    let local_mutated = report.any_local_mutated();
    let passes = report.passes;
    let results = report
        .results
        .into_iter()
        .map(|r| match r.outcome {
            Ok(o) => BackendRunItemDto {
                backend_id: r.backend_id,
                backend_name: r.backend_name,
                ok: true,
                uploaded: o.summary.uploaded,
                downloaded: o.summary.downloaded,
                deleted_local: o.summary.deleted_local,
                deleted_remote: o.summary.deleted_remote,
                merged: o.merged,
                conflicts: o.summary.conflicts,
                unchanged: o.summary.unchanged,
                error: None,
            },
            Err(e) => BackendRunItemDto {
                backend_id: r.backend_id,
                backend_name: r.backend_name,
                ok: false,
                uploaded: 0,
                downloaded: 0,
                deleted_local: 0,
                deleted_remote: 0,
                merged: 0,
                conflicts: 0,
                unchanged: 0,
                error: Some(e.to_string()),
            },
        })
        .collect();
    Ok(SyncRunResultDto {
        all_ok,
        local_mutated,
        passes,
        results,
    })
}

pub fn sync_export_bundle(
    app_data_dir: &Path,
    include_secrets: bool,
    passphrase: Option<&str>,
) -> BridgeResult<ExportBundleDto> {
    let (cfg, secrets, _) = try_load_sync_cfg(app_data_dir)?;
    let sel = ExportSelection {
        backend_ids: Vec::new(),
        include_backends: true,
        include_sync_options: true,
        include_encryption_settings: true,
        include_status_bar: true,
        include_secrets,
        encrypt_bundle_passphrase: passphrase
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    };
    let json = storage_sync::export_partial_json(&cfg, &secrets, &sel)
        .map_err(|e| BridgeError::new("internal", e))?;
    let uri = storage_sync::export_partial_uri(&cfg, &secrets, &sel)
        .map_err(|e| BridgeError::new("internal", e))?;
    Ok(ExportBundleDto { uri, json })
}

pub fn sync_import_bundle(
    library_dir: &Path,
    app_data_dir: &Path,
    payload: &str,
    passphrase: Option<&str>,
) -> BridgeResult<ImportBundleResultDto> {
    let (mut cfg, secrets, config_path) = try_load_sync_cfg(app_data_dir)?;
    cfg.vault_path = library_dir.to_string_lossy().into_owned();
    let preview = storage_sync::parse_import_payload(payload, passphrase)
        .map_err(|e| BridgeError::new("invalid_arg", e))?;
    let report = storage_sync::apply_import(&mut cfg, &secrets, &preview)
        .map_err(|e| BridgeError::new("internal", e))?;
    cfg.save_to(&config_path, &secrets)
        .map_err(|e| BridgeError::new("io_error", e))?;
    Ok(ImportBundleResultDto {
        added: report.added,
        updated: report.updated,
        preserved_secrets: report.preserved_secrets,
        updated_global_settings: report.updated_global_settings,
        was_encrypted: preview.was_encrypted,
    })
}

pub fn list_remote_versions(
    library_dir: &Path,
    app_data_dir: &Path,
    doc_id: &str,
    doc_rel: &str,
) -> BridgeResult<Vec<RemoteHistoryVersion>> {
    let (cfg, secrets, _) = try_load_sync_cfg(app_data_dir)?;
    if !cfg.settings.prefer_remote_history || cfg.enabled_profiles().is_empty() {
        return Ok(Vec::new());
    }
    let list = storage_sync::list_storage_history_versions(
        library_dir,
        &cfg,
        &secrets,
        doc_id,
        doc_rel,
    )
    .map_err(|e| BridgeError::new("network", e))?;
    if let Ok(mut cache) = remote_history_cache().lock() {
        cache.insert(doc_id.to_string(), list.clone());
    }
    Ok(list)
}

pub fn fetch_remote_version_bytes(
    library_dir: &Path,
    app_data_dir: &Path,
    doc_id: &str,
    doc_rel: &str,
    remote_id: &str,
) -> BridgeResult<Vec<u8>> {
    let (cfg, secrets, _) = try_load_sync_cfg(app_data_dir)?;
    let cached = remote_history_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(doc_id).and_then(|list| list.iter().find(|v| v.id == remote_id).cloned()));
    let target = match cached {
        Some(v) => v,
        None => {
            let fresh = storage_sync::list_storage_history_versions(
                library_dir,
                &cfg,
                &secrets,
                doc_id,
                doc_rel,
            )
            .map_err(|e| BridgeError::new("network", e))?;
            if let Ok(mut cache) = remote_history_cache().lock() {
                cache.insert(doc_id.to_string(), fresh.clone());
            }
            fresh
                .into_iter()
                .find(|v| v.id == remote_id)
                .ok_or_else(|| BridgeError::new("not_found", format!("Remote version {remote_id} not found")))?
        }
    };
    storage_sync::fetch_storage_history_bytes(library_dir, &cfg, &secrets, &target)
        .map_err(|e| BridgeError::new("network", e))
}

pub fn cloud_connect(
    library_dir: &Path,
    app_data_dir: &Path,
    pairing_input: &str,
) -> BridgeResult<CloudSyncStatusDto> {
    let conn = cloud_local::Connection::parse(pairing_input).ok_or_else(|| {
        BridgeError::new(
            "invalid_arg",
            "Enter a valid pairing link (https://server/pair#secret or ohmynotes://...)",
        )
    })?;
    let data = app_data_dir.join("local");
    let proxy_val = load_proxy(app_data_dir);
    let http = cloud_local::http_for(
        &conn.base,
        (!proxy_val.is_empty()).then_some(proxy_val.as_str()),
    );
    let home = cloud_local::Home::at(&data, &conn.base);
    cloud_local::connect_in(&home, http.clone(), &conn, "android")
        .map_err(|e| BridgeError::new("network", e.to_string()))?;
    cloud_local::select(&data, Some(&conn.base))
        .map_err(|e| BridgeError::new("io_error", e.to_string()))?;

    let api = home.api(http, "android");
    let libs = api
        .libraries()
        .map_err(|e| BridgeError::new("network", e.to_string()))?;
    let lib = if let Some(first) = libs.into_iter().next() {
        first
    } else {
        cloud_local::create_library(&home, &api, "Oh My Notes")
            .map_err(|e| BridgeError::new("network", e.to_string()))?
    };
    let lib_id = lib.id.clone();
    let is_enc = lib.encrypted();
    let link = cloud_local::Link {
        key: CLOUD_LINK_KEY.to_string(),
        path: library_dir.to_path_buf(),
        library: lib_id.clone(),
        merge: true,
        paused: false,
        apart: false,
    };
    home.update(|c| {
        c.folders.retain(|f| f.key != CLOUD_LINK_KEY);
        c.folders.push(link);
        if is_enc {
            c.encrypted.insert(lib_id);
        }
    })
    .map_err(|e| BridgeError::new("io_error", e.to_string()))?;

    Ok(cloud_status(app_data_dir))
}

pub fn cloud_unlock_e2ee(app_data_dir: &Path, password: &str) -> BridgeResult<CloudSyncStatusDto> {
    let pw = password.trim();
    if pw.is_empty() {
        return Err(BridgeError::new(
            "invalid_arg",
            "Recovery password must not be empty",
        ));
    }
    let home = cloud_home(app_data_dir);
    let proxy_val = load_proxy(app_data_dir);
    let http = cloud_local::http_for(
        &home.base,
        (!proxy_val.is_empty()).then_some(proxy_val.as_str()),
    );
    let api = home.api(http, "android");
    let dev = home
        .device()
        .map_err(|e| BridgeError::new("io_error", e.to_string()))?;
    home.recover_with_password(&api, &dev, pw)
        .map_err(|e| BridgeError::new("locked", e.to_string()))?;
    Ok(cloud_status(app_data_dir))
}

pub fn cloud_sync_now(
    library_dir: &Path,
    app_data_dir: &Path,
) -> BridgeResult<CloudSyncRunDto> {
    let home = cloud_home(app_data_dir);
    let token = home
        .token()
        .ok_or_else(|| BridgeError::new("auth", "Not connected to a sync server"))?;
    let cfg = home.load();
    let user = cfg
        .user
        .as_ref()
        .ok_or_else(|| BridgeError::new("auth", "Not signed in to a sync server"))?;
    let mut link = cfg
        .link(CLOUD_LINK_KEY)
        .or_else(|| cfg.folders.first())
        .cloned()
        .ok_or_else(|| BridgeError::new("invalid_arg", "No linked cloud library"))?;
    link.path = library_dir.to_path_buf();
    let proxy_val = load_proxy(app_data_dir);
    let http = cloud_local::http_for(
        &home.base,
        (!proxy_val.is_empty()).then_some(proxy_val.as_str()),
    );
    let dev = home
        .device()
        .map_err(|e| BridgeError::new("io_error", e.to_string()))?;
    let run = cloud_local::Run {
        home: &home,
        http,
        token,
        user: user.id.clone(),
        device: dev,
        app: cloud_local::app_header("android"),
        stop: None,
    };
    let (_done, outcome) =
        cloud_local::sync_folder(&run, &link, &|| false, &|_, _, _, _| {})
            .map_err(|e| BridgeError::new("network", e.to_string()))?;
    let local_mutated = !outcome.downloaded.is_empty() || !outcome.merged.is_empty();
    Ok(CloudSyncRunDto {
        uploaded: outcome.uploaded.len(),
        downloaded: outcome.downloaded.len(),
        merged: outcome.merged.len(),
        conflicts: outcome.conflicts.len(),
        local_mutated,
        status: cloud_status(app_data_dir),
    })
}

pub fn cloud_sign_out(app_data_dir: &Path) -> BridgeResult<CloudSyncStatusDto> {
    let data = app_data_dir.join("local");
    let home = cloud_home(app_data_dir);
    let proxy_val = load_proxy(app_data_dir);
    let http = cloud_local::http_for(
        &home.base,
        (!proxy_val.is_empty()).then_some(proxy_val.as_str()),
    );
    let _ = cloud_local::sign_out(&home, http, "android");
    let _ = cloud_local::select(&data, None);
    Ok(cloud_status(app_data_dir))
}

fn backup_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("backups")
}

fn map_backup_entry(e: LocalBackupEntry) -> LocalBackupDto {
    LocalBackupDto {
        file_name: e.file_name,
        path: e.path.to_string_lossy().into_owned(),
        archive_bytes: e.archive_bytes,
        created_at: e.created_at,
        file_count: e.file_count,
        total_bytes: e.total_bytes,
        valid: e.valid,
        error: e.error,
    }
}

pub fn backup_list(app_data_dir: &Path) -> BridgeResult<Vec<LocalBackupDto>> {
    let dir = backup_dir(app_data_dir);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let list = local_backup::list_backups(&dir).map_err(BridgeError::from_anyhow)?;
    Ok(list.into_iter().map(map_backup_entry).collect())
}

pub fn backup_create(library_dir: &Path, app_data_dir: &Path) -> BridgeResult<LocalBackupDto> {
    let dir = backup_dir(app_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| BridgeError::new("io_error", e.to_string()))?;
    let spaces = vec![BackupSpaceInput {
        key: "library".to_string(),
        name: "Oh My Notes".to_string(),
        path: library_dir.to_path_buf(),
    }];
    let rep = local_backup::create_backup(
        &dir,
        &spaces,
        BackupTrigger::Manual,
        Some(12),
        env!("CARGO_PKG_VERSION"),
    )
    .map_err(BridgeError::from_anyhow)?;
    Ok(LocalBackupDto {
        file_name: rep.file_name,
        path: rep.path.to_string_lossy().into_owned(),
        archive_bytes: rep.archive_bytes,
        created_at: rep.created_at,
        file_count: rep.file_count,
        total_bytes: rep.total_bytes,
        valid: true,
        error: None,
    })
}

pub fn backup_delete(app_data_dir: &Path, file_name: &str) -> BridgeResult<Vec<LocalBackupDto>> {
    let dir = backup_dir(app_data_dir);
    local_backup::delete_backup(&dir, file_name).map_err(BridgeError::from_anyhow)?;
    backup_list(app_data_dir)
}

pub fn backup_restore(
    library_dir: &Path,
    app_data_dir: &Path,
    file_name: &str,
) -> BridgeResult<RestoreBackupResultDto> {
    if !local_backup::is_backup_filename(file_name) {
        return Err(BridgeError::new("invalid_arg", "Invalid backup file name"));
    }
    let dir = backup_dir(app_data_dir);
    let archive_path = dir.join(file_name);
    let spaces = vec![BackupSpaceInput {
        key: "library".to_string(),
        name: "Oh My Notes".to_string(),
        path: library_dir.to_path_buf(),
    }];
    let rep = local_backup::restore_backup(
        &archive_path,
        &spaces,
        Some(&dir),
        LocalRestoreOptions {
            restore_config: false,
            create_safety_backup: true,
        },
        env!("CARGO_PKG_VERSION"),
    )
    .map_err(BridgeError::from_anyhow)?;
    Ok(RestoreBackupResultDto {
        total_files: rep.total_files,
        config_files_restored: rep.config_files_restored,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_profile_and_bundle_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("library");
        let app = dir.path().join("app_data");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        let ov = sync_save_profile(
            &lib,
            &app,
            SaveSyncProfileInput {
                id: None,
                name: "Nutstore".to_string(),
                enabled: true,
                kind: "webdav".to_string(),
                endpoint: None,
                bucket: None,
                region: None,
                prefix: None,
                path_style: None,
                access_key: None,
                secret_key: None,
                url: Some("https://dav.jianguoyun.com/dav/".to_string()),
                remote_path: Some("OhMyNotes".to_string()),
                username: Some("alice@example.com".to_string()),
                password: Some("secret-app-pw".to_string()),
            },
        )
        .unwrap();
        assert_eq!(ov.profiles.len(), 1);
        assert_eq!(ov.profiles[0].kind, "webdav");
        assert!(ov.profiles[0].webdav.as_ref().unwrap().has_password);

        let ov2 = sync_update_global_settings(
            &lib,
            &app,
            UpdateGlobalSyncInput {
                direction: Some(SyncDirection::Bidirectional),
                conflict: Some(ConflictStrategy::SmartMerge),
                encryption_mode: Some(EncryptionMode::OmnE2ee),
                encrypt_filenames: Some(true),
                passphrase: Some("my-vault-pass".to_string()),
                clear_passphrase: false,
                protect_modify_percentage: Some(40),
                accurate_mtime: Some(true),
                sync_underscore_items: Some(true),
                auto_sync_mins: Some(15),
                sync_on_save: Some(true),
                sync_on_save_delay_secs: Some(5),
                show_status_bar: Some(true),
                prefer_remote_history: Some(true),
                local_history_keep_count: Some(5),
            },
        )
        .unwrap();
        assert_eq!(ov2.settings.encryption_mode, EncryptionMode::OmnE2ee);
        assert!(ov2.settings.has_passphrase);
        assert_eq!(ov2.settings.auto_sync_mins, 15);
        assert!(ov2.settings.prefer_remote_history);
        assert_eq!(ov2.settings.local_history_keep_count, 5);
        let settings_json = serde_json::to_value(&ov2.settings).unwrap();
        assert_eq!(settings_json["direction"], "bidirectional");
        assert_eq!(settings_json["conflict"], "smart_merge");
        assert_eq!(settings_json["encryptionMode"], "omn_e2ee");

        let exported = sync_export_bundle(&app, true, Some("bundle-key")).unwrap();
        assert!(exported.uri.starts_with("ohmynotes://sync-import?"));

        let app2 = dir.path().join("app_data_2");
        std::fs::create_dir_all(&app2).unwrap();
        let imported =
            sync_import_bundle(&lib, &app2, &exported.uri, Some("bundle-key")).unwrap();
        assert_eq!(imported.added, 1);
        assert!(imported.was_encrypted);
        let ov3 = sync_get_overview(&lib, &app2);
        assert_eq!(ov3.profiles.len(), 1);
        assert_eq!(ov3.settings.encryption_mode, EncryptionMode::OmnE2ee);
        assert!(ov3.settings.has_passphrase);
    }

    #[test]
    fn sync_save_profile_deduplicates_identical_target_without_id() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("library");
        let app = dir.path().join("app_data");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        let mk_input = |name: &str, url: &str, pw: Option<&str>| SaveSyncProfileInput {
            id: None,
            name: name.to_string(),
            enabled: true,
            kind: "webdav".to_string(),
            endpoint: None,
            bucket: None,
            region: None,
            prefix: None,
            path_style: None,
            access_key: None,
            secret_key: None,
            url: Some(url.to_string()),
            remote_path: Some("OhMyNotes".to_string()),
            username: Some("alice@example.com".to_string()),
            password: pw.map(str::to_string),
        };

        let first = sync_save_profile(
            &lib,
            &app,
            mk_input("Nutstore", "https://dav.jianguoyun.com/dav/", Some("pw-1")),
        )
        .unwrap();
        assert_eq!(first.profiles.len(), 1);
        let first_id = first.profiles[0].id.clone();

        let dup = sync_save_profile(
            &lib,
            &app,
            mk_input("Nutstore Retry", "https://dav.jianguoyun.com/dav", None),
        )
        .unwrap();
        assert_eq!(dup.profiles.len(), 1);
        assert_eq!(dup.profiles[0].id, first_id);
        assert_eq!(dup.profiles[0].name, "Nutstore Retry");
        assert!(dup.profiles[0].webdav.as_ref().unwrap().has_password);

        let distinct = sync_save_profile(
            &lib,
            &app,
            SaveSyncProfileInput {
                id: None,
                name: "Backup S3".to_string(),
                enabled: true,
                kind: "s3".to_string(),
                endpoint: Some("https://s3.example.com".to_string()),
                bucket: Some("notes".to_string()),
                region: Some("us-east-1".to_string()),
                prefix: Some("vault".to_string()),
                path_style: Some(true),
                access_key: Some("AKIA123456".to_string()),
                secret_key: Some("SECRET123456".to_string()),
                url: None,
                remote_path: None,
                username: None,
                password: None,
            },
        )
        .unwrap();
        assert_eq!(distinct.profiles.len(), 2);
    }

    #[test]
    fn save_proxy_validates_url_with_core_proxy_validator() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app_data");
        std::fs::create_dir_all(&app).unwrap();

        let bad = save_proxy(&app, "not-a-valid-proxy").unwrap_err();
        assert_eq!(bad.code, "invalid_arg");
        let bad_scheme = save_proxy(&app, "ftp://127.0.0.1:21").unwrap_err();
        assert_eq!(bad_scheme.code, "invalid_arg");

        let ok = save_proxy(&app, "http://127.0.0.1:7890").unwrap();
        assert_eq!(ok, "http://127.0.0.1:7890");
        assert_eq!(load_proxy(&app), "http://127.0.0.1:7890");

        let cleared = save_proxy(&app, "   ").unwrap();
        assert!(cleared.is_empty());
        assert!(load_proxy(&app).is_empty());
    }

    #[test]
    fn backup_create_list_delete_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("library");
        let app = dir.path().join("app_data");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(lib.join("hello.md"), b"# Hello\nWorld\n").unwrap();

        let created = backup_create(&lib, &app).unwrap();
        assert!(created.valid);
        assert!(created.file_count >= 1);
        assert!(Path::new(&created.path).is_file());

        let listed = backup_list(&app).unwrap();
        assert_eq!(listed.len(), 1);

        let after_del = backup_delete(&app, &created.file_name).unwrap();
        assert!(after_del.is_empty());
    }

    #[test]
    fn corrupt_sync_config_fails_loudly_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("library");
        let app = dir.path().join("app_data");
        std::fs::create_dir_all(&lib).unwrap();
        let (cfg_path, _) = sync_config_paths(&app);
        std::fs::create_dir_all(cfg_path.parent().unwrap()).unwrap();
        std::fs::write(&cfg_path, b"{not json").unwrap();

        let err = sync_run_now(&lib, &app, None, false).unwrap_err();
        assert_eq!(err.code, "config_invalid");
        assert_eq!(std::fs::read(&cfg_path).unwrap(), b"{not json");
    }

    #[test]
    fn remote_storage_history_lists_and_fetches_trimmed_versions_on_android() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let dav_files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let df_bg = dav_files.clone();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = stop.clone();
        listener.set_nonblocking(true).unwrap();
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(std::sync::atomic::Ordering::SeqCst) {
                let Ok((mut s, _)) = listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                };
                let _ = s.set_nonblocking(false);
                let mut buf = vec![0u8; 65536];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first = req.lines().next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("").to_string();
                let rel = target.trim_start_matches("/dav/").trim_start_matches('/').to_string();
                let resp = match method {
                    "PROPFIND" => {
                        let files = df_bg.lock().unwrap();
                        let dir = rel.trim_matches('/');
                        let base_href = if dir.is_empty() { "/dav/".to_string() } else { format!("/dav/{dir}/") };
                        let mut xml = format!(
                            "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>{base_href}</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
                        );
                        let mut subdirs = std::collections::BTreeSet::new();
                        for (k, v) in files.iter() {
                            let rest = if dir.is_empty() {
                                Some(k.as_str())
                            } else {
                                k.strip_prefix(&format!("{dir}/"))
                            };
                            let Some(rest) = rest else { continue };
                            if let Some((sub, _)) = rest.split_once('/') {
                                let child_href = if dir.is_empty() {
                                    format!("/dav/{sub}/")
                                } else {
                                    format!("/dav/{dir}/{sub}/")
                                };
                                subdirs.insert(child_href);
                            } else {
                                xml.push_str(&format!(
                                    "<d:response><d:href>/dav/{k}</d:href><d:propstat><d:prop><d:getetag>\"et-{}\"</d:getetag><d:getcontentlength>{}</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                                    v.len(),
                                    v.len()
                                ));
                            }
                        }
                        for sh in subdirs {
                            xml.push_str(&format!(
                                "<d:response><d:href>{sh}</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
                            ));
                        }
                        xml.push_str("</d:multistatus>");
                        format!(
                            "HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}",
                            xml.len()
                        )
                    }
                    "GET" => {
                        if let Some(body) = df_bg.lock().unwrap().get(&rel).cloned() {
                            let mut hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                            .into_bytes();
                            hdr.extend_from_slice(&body);
                            let _ = s.write_all(&hdr);
                            let _ = s.flush();
                            continue;
                        } else {
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                        }
                    }
                    _ => "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                };
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("library");
        let app = dir.path().join("app_data");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::create_dir_all(&app).unwrap();

        sync_save_profile(
            &lib,
            &app,
            SaveSyncProfileInput {
                id: None,
                name: "Local DAV".into(),
                enabled: true,
                kind: "webdav".into(),
                endpoint: None,
                bucket: None,
                region: None,
                prefix: None,
                path_style: None,
                access_key: None,
                secret_key: None,
                url: Some(format!("http://127.0.0.1:{port}/dav")),
                remote_path: Some(String::new()),
                username: Some("u".into()),
                password: Some("p".into()),
            },
        )
        .unwrap();
        sync_update_global_settings(
            &lib,
            &app,
            UpdateGlobalSyncInput {
                direction: None,
                conflict: None,
                encryption_mode: None,
                encrypt_filenames: None,
                passphrase: None,
                clear_passphrase: false,
                protect_modify_percentage: None,
                accurate_mtime: None,
                sync_underscore_items: None,
                auto_sync_mins: None,
                sync_on_save: None,
                sync_on_save_delay_secs: None,
                show_status_bar: None,
                prefer_remote_history: Some(true),
                local_history_keep_count: Some(1),
            },
        )
        .unwrap();

        let snap_rel = format!(
            "{}/history/doc-1/1700000000000-01.md",
            fdl_core::store::INTERNAL
        );
        dav_files
            .lock()
            .unwrap()
            .insert(snap_rel, b"# Old Remote Snapshot\n\nRestored from WebDAV.\n".to_vec());

        let list = list_remote_versions(&lib, &app, "doc-1", "note.md").unwrap();
        assert_eq!(list.len(), 1);
        assert!(!list[0].local_available);
        let bytes = fetch_remote_version_bytes(&lib, &app, "doc-1", "note.md", &list[0].id).unwrap();
        assert_eq!(bytes, b"# Old Remote Snapshot\n\nRestored from WebDAV.\n");

        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = handle.join();
    }
}
