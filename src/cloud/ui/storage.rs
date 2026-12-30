use crate::app::Workspace;
use crate::design::{
    Badge, Button, ButtonSize, Checkbox, Dialog, DialogFocus, Field, FieldSize, Notice, Pointer as _, Segment, Segmented, Spinner, StatusDot, color, geo, icon, scrim,
};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{group, row, settings_primary_lh, settings_primary_px, settings_secondary_lh, settings_secondary_px, switch, tr};
use crate::shared_store::SharedStore;
use fdl_core::remote::dropbox::DropboxClient;
use fdl_core::remote::gdrive::{self, DriveFolderInfo, DriveTargetKind, GoogleDriveClient, SharedDriveInfo};
use fdl_core::remote::oauth::{self, OAuthAppConfig, OAuthProvider};
use fdl_core::remote::onedrive::OneDriveClient;
use fdl_core::remote::s3::S3Config;
use fdl_core::remote::storage_sync::{
    self, BackendConfig, BackendId, BackendState, ConflictStrategy, DropboxConfig, EncryptionMode, ExportSelection,
    GlobalSyncSettings, GoogleDriveConfig, MultiSyncConfig, MultiSyncReport, OAuthTokenSet, OneDriveConfig,
    RemoteHistoryVersion, SECRET_OAUTH_CLIENT_SECRET, SecretStore, SettingsImportPreview, SyncDirection, SyncError,
    SyncOutcome, SyncProfile, SyncProgress, SyncRunOptions, SyncSummary,
};
use fdl_core::remote::webdav::WebDavConfig;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const AUTO_SYNC_MINS: [u32; 5] = [0, 5, 15, 30, 60];
const SAVE_DELAY_SECS: [u64; 4] = [3, 5, 10, 30];
const PROTECT_PRESETS: [u8; 4] = [20, 50, 75, 100];
const QR_MAX_BYTES: usize = 2200;
const SPACE_BINDINGS_FILE: &str = "storage-sync-spaces.json";
const SPACE_BINDINGS_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct RemoteSpaceBinding {
    remote_folder: String,
    original_name: String,
    connection_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct SpaceBinding {
    space_id: String,
    local_path: String,
    state_key: String,
    #[serde(default)]
    remote_folders: BTreeMap<BackendId, RemoteSpaceBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct SpaceBindings {
    version: u32,
    spaces: BTreeMap<String, SpaceBinding>,
}

impl Default for SpaceBindings {
    fn default() -> Self {
        Self { version: SPACE_BINDINGS_VERSION, spaces: BTreeMap::new() }
    }
}

fn backend_connection_key(backend: &BackendConfig) -> String {
    match backend {
        BackendConfig::S3(c) => format!("s3|{}|{}", c.endpoint.trim().trim_end_matches('/'), c.bucket.trim()),
        BackendConfig::WebDav(c) => format!("webdav|{}", c.url.trim().trim_end_matches('/')),
        BackendConfig::GoogleDrive(c) => format!("gdrive|{}|{}|{}", c.account_email.trim(), c.drive_id.trim(), c.use_app_data),
        BackendConfig::OneDrive(c) => format!("onedrive|{}|{}|{}", c.account_email.trim(), c.effective_tenant(), c.use_app_folder),
        BackendConfig::Dropbox(c) => format!("dropbox|{}", c.account_email.trim()),
    }
}

fn backend_remote_folder(backend: &BackendConfig) -> String {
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

fn apply_backend_remote_folder(backend: &mut BackendConfig, folder: &str) {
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
    !a.is_empty() && fdl_core::vault::canonical(Path::new(a)) == fdl_core::vault::canonical(b)
}

fn short_space_suffix(space_id: &str) -> String {
    let clean: String = space_id.chars().filter(|c| c.is_ascii_alphanumeric()).take(6).collect();
    if clean.is_empty() { "space".to_string() } else { clean }
}

impl SpaceBindings {
    fn file_path() -> PathBuf {
        fdl_core::store::Store::settings_dir().join(SPACE_BINDINGS_FILE)
    }

    fn load() -> Self {
        Self::load_from(&Self::file_path())
    }

    fn load_from(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<SpaceBindings>(&b).ok())
            .map(|mut b| { b.version = SPACE_BINDINGS_VERSION; b })
            .unwrap_or_default()
    }

    fn save(&self) -> Result<(), String> {
        self.save_to(&Self::file_path())
    }

    fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| format!("create space bindings dir: {e}"))?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| format!("serialize space bindings: {e}"))?;
        fdl_core::remote::write_atomic(path, &bytes).map_err(|e| format!("save space bindings: {e}"))
    }

    fn reconcile_space(&mut self, cfg: &mut MultiSyncConfig, space_id: &str, dir: &Path) -> (String, bool, bool) {
        let dir_str = dir.display().to_string();
        if let Some(existing) = self.spaces.get_mut(space_id) {
            let mut bindings_changed = false;
            let mut cfg_changed = false;
            if existing.state_key.trim().is_empty() {
                existing.state_key = fdl_core::store::library_key(dir);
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
        let state_key = fdl_core::store::library_key(dir);
        self.spaces.insert(space_id.to_string(), SpaceBinding {
            space_id: space_id.to_string(),
            local_path: dir_str,
            state_key: state_key.clone(),
            remote_folders: BTreeMap::new(),
        });
        (state_key, true, false)
    }

    fn sync_profile_bindings(&mut self, space_id: &str, space_name: &str, dir: &Path, profiles: &[SyncProfile]) -> bool {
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
                state_key: fdl_core::store::library_key(dir),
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
                    if configured != prev.remote_folder {
                        if configured.is_empty() {
                            entry.remote_folders.remove(&p.id);
                        } else {
                            entry.remote_folders.insert(p.id.clone(), RemoteSpaceBinding {
                                remote_folder: configured,
                                original_name: space_name.to_string(),
                                connection_key: conn,
                            });
                        }
                        changed = true;
                    }
                }
                _ => {
                    let has_existing_root_state = configured.is_empty() && had_spaces && {
                        let root_state_dir = storage_sync::vault_state_dir(dir);
                        storage_sync::backend_state_path(&root_state_dir, &p.id).is_file()
                    };
                    let candidate = if !configured.is_empty() || has_existing_root_state {
                        configured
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

    fn effective_remote_folder(&self, space_id: &str, current_name: &str, profile: &SyncProfile) -> String {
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

    fn apply_to_run_config(&self, space_id: &str, current_name: &str, run_cfg: &mut MultiSyncConfig) {
        for p in &mut run_cfg.profiles {
            let folder = self.effective_remote_folder(space_id, current_name, p);
            if !folder.is_empty() {
                apply_backend_remote_folder(&mut p.backend, &folder);
            }
        }
    }

    fn retained_remote_label(&self, space_id: &str, current_name: &str, profile: &SyncProfile) -> Option<String> {
        let conn = backend_connection_key(&profile.backend);
        let rb = self.spaces.get(space_id)?.remote_folders.get(&profile.id)?;
        if rb.connection_key != conn || rb.remote_folder.is_empty() { return None }
        let renamed = !rb.original_name.is_empty() && rb.original_name != current_name;
        renamed.then(|| rb.remote_folder.clone())
    }

    fn state_dir(&self, space_id: Option<&str>, dir: &Path) -> PathBuf {
        if let Some(sid) = space_id
            && let Some(b) = self.spaces.get(sid)
            && !b.state_key.trim().is_empty()
        {
            return fdl_core::store::local_data_dir().join("storage-sync").join(&b.state_key);
        }
        storage_sync::vault_state_dir(dir)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Feedback { Ok(String), Err(String) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageStatusSnapshot {
    pub any_syncing: bool,
    pub any_error: bool,
    pub any_protect_aborted: bool,
    pub latest_success_at: Option<u64>,
    pub enabled_count: usize,
    pub first_error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GoogleDriveSpace { #[default] MyDrive, SharedDrive, AppData }

fn gdrive_space_from_config(c: &GoogleDriveConfig) -> GoogleDriveSpace {
    if c.use_app_data { GoogleDriveSpace::AppData }
    else if !c.drive_id.trim().is_empty() { GoogleDriveSpace::SharedDrive }
    else { GoogleDriveSpace::MyDrive }
}

fn gdrive_needs_reauth(space: GoogleDriveSpace, connected: bool, token_scope: &str) -> bool {
    if !connected || token_scope.trim().is_empty() { return false; }
    match space {
        GoogleDriveSpace::AppData => !oauth::google_drive_token_has_appdata_scope(token_scope),
        GoogleDriveSpace::MyDrive | GoogleDriveSpace::SharedDrive => !oauth::google_drive_token_has_full_scope(token_scope),
    }
}

fn non_empty_or<'a>(primary: &'a str, fallback: &'a str) -> &'a str {
    let p = primary.trim();
    if p.is_empty() { fallback.trim() } else { p }
}

fn format_gdrive_target_summary(space: GoogleDriveSpace, c: &GoogleDriveConfig) -> String {
    let head = match space {
        GoogleDriveSpace::AppData => return tr("隐藏应用区 (appDataFolder)", "App Data (appDataFolder)").to_string(),
        GoogleDriveSpace::MyDrive => tr("我的云端硬盘", "My Drive").to_string(),
        GoogleDriveSpace::SharedDrive => {
            let prefix = tr("共享盘", "Shared Drive");
            if c.drive_id.trim().is_empty() { return format!("{prefix} · {}", tr("尚未选择", "Not selected")); }
            format!("{prefix} · {}", non_empty_or(&c.drive_name, &c.drive_id))
        }
    };
    let mut parts = vec![head];
    if !c.root_folder_id.trim().is_empty() { parts.push(non_empty_or(&c.folder_name, &c.root_folder_id).to_string()); }
    let sub = c.normalized_remote_path();
    if !sub.is_empty() { parts.push(sub); }
    parts.join(" / ")
}

#[derive(Clone, Debug)]
struct BrowserCrumb { id: String, name: String }

#[derive(Clone, Default)]
struct FolderBrowserState {
    backend_id: BackendId,
    drive_id: Option<String>,
    breadcrumbs: Vec<BrowserCrumb>,
    folders: Vec<DriveFolderInfo>,
    loading: bool,
    error: Option<String>,
    creating: bool,
    creating_busy: bool,
    new_folder_field: Option<Entity<TextField>>,
    req_gen: u64,
}

impl FolderBrowserState {
    fn cancel_creating(&mut self) {
        self.creating = false;
        self.creating_busy = false;
        self.new_folder_field = None;
    }
}

struct FieldSpec {
    id: &'static str,
    title: (&'static str, &'static str),
    desc: Option<(&'static str, &'static str)>,
    placeholder: (&'static str, &'static str),
    width: f32,
    mono: bool,
    masked: bool,
    trim: bool,
    render_inline: bool,
    get: fn(&EditorDraft) -> String,
    set: fn(&mut EditorDraft, String),
}

const S3_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        id: "ed-s3-ep",
        title: ("服务端点 URL", "Endpoint URL"),
        desc: Some(("支持 AWS S3、Cloudflare R2、MinIO、阿里云 OSS、Backblaze B2 等。", "HTTP(S) endpoint URL for AWS S3, Cloudflare R2, MinIO, OSS, or B2.")),
        placeholder: ("https://s3.amazonaws.com", "https://s3.amazonaws.com"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::S3(c) => c.endpoint.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::S3(c) = &mut ed.profile.backend { c.endpoint = v; },
    },
    FieldSpec {
        id: "ed-s3-bucket",
        title: ("存储桶", "Bucket"),
        desc: None,
        placeholder: ("my-notes-bucket", "my-notes-bucket"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::S3(c) => c.bucket.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::S3(c) = &mut ed.profile.backend { c.bucket = v; },
    },
    FieldSpec {
        id: "ed-s3-region",
        title: ("区域", "Region"),
        desc: Some(("留空默认 us-east-1；R2 可填 auto。", "Defaults to us-east-1 when empty; use auto for Cloudflare R2.")),
        placeholder: ("us-east-1", "us-east-1"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::S3(c) => c.region.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::S3(c) = &mut ed.profile.backend { c.region = v; },
    },
    FieldSpec {
        id: "ed-s3-prefix",
        title: ("路径前缀（可选）", "Prefix (optional)"),
        desc: None,
        placeholder: ("oh-my-notes/", "oh-my-notes/"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::S3(c) => c.prefix.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::S3(c) = &mut ed.profile.backend { c.prefix = v; },
    },
    FieldSpec {
        id: "ed-s3-ak",
        title: ("Access Key ID", "Access Key ID"),
        desc: None,
        placeholder: ("AKIA…", "AKIA…"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::S3(c) => c.access_key.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::S3(c) = &mut ed.profile.backend { c.access_key = v; },
    },
    FieldSpec {
        id: "ed-s3-sk",
        title: ("Secret Access Key", "Secret Access Key"),
        desc: Some(("保存于系统钥匙串，不写入明文配置文件。", "Stored in the OS keychain, never written in plain text.")),
        placeholder: ("••••••••", "••••••••"),
        width: 260., mono: true, masked: true, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::S3(c) => c.secret_key.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::S3(c) = &mut ed.profile.backend { c.secret_key = v; },
    },
];

const WEBDAV_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        id: "ed-dav-url",
        title: ("服务器地址", "Server URL"),
        desc: Some(("Nextcloud、坚果云或 NAS 提供的 WebDAV 地址。", "WebDAV endpoint URL from Nextcloud, Nutstore, or your NAS.")),
        placeholder: ("https://dav.example.com/dav/", "https://dav.example.com/dav/"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::WebDav(c) => c.url.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::WebDav(c) = &mut ed.profile.backend { c.url = v; },
    },
    FieldSpec {
        id: "ed-dav-path",
        title: ("远端目录", "Remote path"),
        desc: None,
        placeholder: ("OhMyNotes", "OhMyNotes"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::WebDav(c) => c.remote_path.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::WebDav(c) = &mut ed.profile.backend { c.remote_path = v; },
    },
    FieldSpec {
        id: "ed-dav-user",
        title: ("用户名", "Username"),
        desc: None,
        placeholder: ("用户名", "用户名"),
        width: 260., mono: false, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::WebDav(c) => c.username.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::WebDav(c) = &mut ed.profile.backend { c.username = v; },
    },
    FieldSpec {
        id: "ed-dav-pass",
        title: ("密码", "Password"),
        desc: Some(("保存于系统钥匙串；建议使用应用专用密码。", "Stored in the OS keychain; an app-specific password is recommended.")),
        placeholder: ("••••••••", "••••••••"),
        width: 260., mono: false, masked: true, trim: false, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::WebDav(c) => c.password.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::WebDav(c) = &mut ed.profile.backend { c.password = v; },
    },
];

const GDRIVE_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        id: "ed-oauth-cid",
        title: ("Google OAuth Client ID", "Google OAuth Client ID"),
        desc: Some(("使用你自己的 Google Cloud 桌面应用 Client ID（本地直连 OAuth2 + PKCE，无需中转服务器）。", "Your own Google Cloud Desktop OAuth Client ID (direct local OAuth2 + PKCE, no relay server).")),
        placeholder: ("Client ID / App Key", "Client ID / App Key"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::GoogleDrive(c) => c.client_id.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend { c.client_id = v; },
    },
    FieldSpec {
        id: "ed-oauth-cs",
        title: ("Client Secret", "Client Secret"),
        desc: Some(("Google 桌面应用 OAuth 客户端通常需要填写；保存于系统钥匙串。", "Usually required by Google Desktop OAuth clients; stored in keychain.")),
        placeholder: ("可选（仅机密客户端需要）", "可选（仅机密客户端需要）"),
        width: 260., mono: true, masked: true, trim: true, render_inline: true,
        get: |ed| ed.oauth_client_secret.clone(),
        set: |ed, v| ed.oauth_client_secret = v,
    },
    FieldSpec {
        id: "ed-oauth-path",
        title: ("远端目录", "Remote path"),
        desc: None,
        placeholder: ("例如 OhMyNotes（共享盘/已选目录可留空）", "e.g. OhMyNotes (optional for Shared Drive)"),
        width: 220., mono: true, masked: false, trim: true, render_inline: false,
        get: |ed| match &ed.profile.backend { BackendConfig::GoogleDrive(c) => c.remote_path.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend { c.remote_path = v; },
    },
];

const ONEDRIVE_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        id: "ed-oauth-cid",
        title: ("Microsoft Client ID", "Microsoft Client ID"),
        desc: Some(("填写 Microsoft Entra ID 公共客户端应用 ID（启用 http://localhost 重定向 URI）。", "Microsoft Entra ID public client Application ID with http://localhost redirect URI.")),
        placeholder: ("Client ID / App Key", "Client ID / App Key"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::OneDrive(c) => c.client_id.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::OneDrive(c) = &mut ed.profile.backend { c.client_id = v; },
    },
    FieldSpec {
        id: "ed-od-tenant",
        title: ("租户 (Tenant)", "Tenant"),
        desc: Some(("个人与工作账号填 common，仅个人账号填 consumers。", "Use common for personal & work accounts, or consumers for personal only.")),
        placeholder: ("common", "common"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::OneDrive(c) => c.tenant.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::OneDrive(c) = &mut ed.profile.backend { c.tenant = v; },
    },
    FieldSpec {
        id: "ed-oauth-path",
        title: ("远端目录", "Remote path"),
        desc: None,
        placeholder: ("OhMyNotes", "OhMyNotes"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::OneDrive(c) => c.remote_path.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::OneDrive(c) = &mut ed.profile.backend { c.remote_path = v; },
    },
];

const DROPBOX_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        id: "ed-oauth-cid",
        title: ("Dropbox App Key", "Dropbox App Key"),
        desc: Some(("在 Dropbox App Console 注册的应用 Key（配置 http://127.0.0.1:53682/callback 或使用手动授权码）。", "Dropbox App Key (register http://127.0.0.1:53682/callback or use manual authorization code).")),
        placeholder: ("Client ID / App Key", "Client ID / App Key"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::Dropbox(c) => c.client_id.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::Dropbox(c) = &mut ed.profile.backend { c.client_id = v; },
    },
    FieldSpec {
        id: "ed-oauth-path",
        title: ("远端目录（可选）", "Remote path (optional)"),
        desc: None,
        placeholder: ("OhMyNotes", "OhMyNotes"),
        width: 260., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::Dropbox(c) => c.remote_path.clone(), _ => String::new() },
        set: |ed, v| if let BackendConfig::Dropbox(c) = &mut ed.profile.backend { c.remote_path = v; },
    },
    FieldSpec {
        id: "ed-db-port",
        title: ("回调端口", "Callback port"),
        desc: Some(("默认 53682；填 0 时直接使用手动授权码流程。", "Defaults to 53682; set to 0 to always use manual code paste.")),
        placeholder: ("53682", "53682"),
        width: 120., mono: true, masked: false, trim: true, render_inline: true,
        get: |ed| match &ed.profile.backend { BackendConfig::Dropbox(c) => c.redirect_port.to_string(), _ => String::new() },
        set: |ed, v| if let BackendConfig::Dropbox(c) = &mut ed.profile.backend && let Ok(p) = v.parse::<u16>() { c.redirect_port = p; },
    },
];

fn provider_field_specs(backend: &BackendConfig) -> &'static [FieldSpec] {
    match backend {
        BackendConfig::S3(_) => S3_FIELDS,
        BackendConfig::WebDav(_) => WEBDAV_FIELDS,
        BackendConfig::GoogleDrive(_) => GDRIVE_FIELDS,
        BackendConfig::OneDrive(_) => ONEDRIVE_FIELDS,
        BackendConfig::Dropbox(_) => DROPBOX_FIELDS,
    }
}

#[derive(Clone)]
struct OAuthAuxFields {
    code: Entity<TextField>,
    token: Entity<TextField>,
    gd_link: Option<Entity<TextField>>,
}

#[derive(Clone)]
struct EditorFields {
    name: Entity<TextField>,
    entries: Vec<Entity<TextField>>,
    oauth: Option<OAuthAuxFields>,
}

#[derive(Clone, Default)]
struct GDriveDraft {
    space: GoogleDriveSpace,
    drives: Vec<SharedDriveInfo>,
    drives_loaded: bool,
    drives_loading: bool,
    drives_error: Option<String>,
    drives_gen: u64,
    link_busy: bool,
    link_status: Option<Feedback>,
}

impl GDriveDraft {
    fn reset_drives(&mut self) {
        self.drives.clear();
        self.drives_loaded = false;
        self.drives_loading = false;
        self.drives_error = None;
        self.drives_gen = self.drives_gen.wrapping_add(1);
        self.link_busy = false;
        self.link_status = None;
    }

    fn upsert_drive(&mut self, id: String, name: String) -> String {
        if let Some(ex) = self.drives.iter_mut().find(|d| d.id == id) {
            if name.is_empty() && !ex.name.is_empty() { return ex.name.clone(); }
            if !name.is_empty() && ex.name.is_empty() { ex.name = name.clone(); }
            return name;
        }
        self.drives.push(SharedDriveInfo { id, name: name.clone() });
        self.drives.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
        name
    }
}

#[derive(Default)]
struct EditorDraft {
    is_new: bool,
    profile: SyncProfile,
    oauth_client_secret: String,
    oauth_connected: bool,
    oauth_token_scope: String,
    oauth_busy: bool,
    oauth_cancel: Option<Arc<AtomicBool>>,
    oauth_manual_verifier: Option<String>,
    oauth_status: Option<Feedback>,
    show_manual_oauth: bool,
    gd: GDriveDraft,
    fields: Option<EditorFields>,
    _subs: Vec<Subscription>,
}

impl EditorDraft {
    fn new(is_new: bool, profile: SyncProfile, oauth_client_secret: String, oauth_connected: bool, oauth_token_scope: String) -> Self {
        let space = match &profile.backend { BackendConfig::GoogleDrive(c) => gdrive_space_from_config(c), _ => GoogleDriveSpace::MyDrive };
        Self { is_new, profile, oauth_client_secret, oauth_connected, oauth_token_scope, gd: GDriveDraft { space, ..Default::default() }, ..Default::default() }
    }

    fn cancel_oauth(&mut self) {
        if let Some(c) = self.oauth_cancel.take() { c.store(true, Ordering::SeqCst); }
        self.oauth_busy = false;
    }

    fn should_autoload_drives(&self) -> bool {
        matches!(self.profile.backend, BackendConfig::GoogleDrive(_))
            && self.gd.space == GoogleDriveSpace::SharedDrive
            && self.oauth_connected
            && !gdrive_needs_reauth(self.gd.space, true, &self.oauth_token_scope)
    }

    fn field_by_id(&self, id: &str) -> Option<&Entity<TextField>> {
        let fields = self.fields.as_ref()?;
        let idx = provider_field_specs(&self.profile.backend).iter().position(|s| s.id == id)?;
        fields.entries.get(idx)
    }

    fn oauth_fields(&self) -> Option<(&Entity<TextField>, &Entity<TextField>, Option<&Entity<TextField>>, &Entity<TextField>)> {
        let oauth = self.fields.as_ref()?.oauth.as_ref()?;
        let path = self.field_by_id("ed-oauth-path")?;
        Some((&oauth.code, &oauth.token, oauth.gd_link.as_ref(), path))
    }
}

struct TransferState {
    open: bool,
    excluded_backends: BTreeSet<BackendId>,
    include_sync_options: bool,
    include_encryption_settings: bool,
    include_secrets: bool,
    include_status_bar: bool,
    qr_uri: Option<String>,
    import_preview: Option<SettingsImportPreview>,
    feedback: Option<Feedback>,
    fields: Option<(Entity<TextField>, Entity<TextField>)>,
    _subs: Vec<Subscription>,
}

impl Default for TransferState {
    fn default() -> Self {
        Self {
            open: false, excluded_backends: BTreeSet::new(), include_sync_options: true, include_encryption_settings: true,
            include_secrets: false, include_status_bar: true, qr_uri: None, import_preview: None, feedback: None, fields: None, _subs: Vec::new(),
        }
    }
}

#[derive(Default)]
struct State {
    config: MultiSyncConfig,
    bindings: SpaceBindings,
    global_passphrase: String,
    saved_passphrase: String,
    global_fields: Option<(Entity<TextField>, Entity<TextField>)>,
    _global_subs: Vec<Subscription>,
    passphrase_feedback: Option<Feedback>,
    states: BTreeMap<BackendId, BackendState>,
    last_outcomes: BTreeMap<BackendId, Result<SyncOutcome, SyncError>>,
    busy_sync: bool,
    busy_backends: BTreeSet<BackendId>,
    sync_cancel: Option<Arc<AtomicBool>>,
    sync_progress: BTreeMap<BackendId, (usize, usize)>,
    busy_test: Option<BackendId>,
    notice: Option<Feedback>,
    auto_gen: u64,
    last_auto_tick_at: BTreeMap<BackendId, u64>,
    save_gen: u64,
    pending_resync: bool,
    backoff_until: BTreeMap<BackendId, u64>,
    consecutive_failures: BTreeMap<BackendId, u32>,
    editor: Option<EditorDraft>,
    gdrive_browser: Option<FolderBrowserState>,
    _browser_sub: Option<Subscription>,
    transfer: TransferState,
}

impl Global for State {}

fn secrets() -> SecretStore { SecretStore::system() }

fn active_space(cx: &App) -> (Option<String>, String, PathBuf) {
    if let Some((key, name, dir)) = cx.try_global::<SharedStore>().and_then(|s| s.primary_top()) {
        return (Some(key), name, dir);
    }
    let dir = crate::store::Store::active_dir();
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    (None, name, dir)
}

fn library_dir(cx: &App) -> PathBuf {
    active_space(cx).2
}

fn update_state(cx: &mut App, f: impl FnOnce(&mut State)) {
    if !cx.has_global::<State>() { return }
    cx.update_global::<State, _>(|s, _| f(s));
    cx.refresh_windows();
}

fn spawn_bg<T: Send + 'static>(cx: &mut App, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T, &mut App) + 'static) {
    let task = cx.background_executor().spawn(async move { work() });
    cx.spawn(async move |cx| {
        let res = task.await;
        cx.update(|cx| if cx.has_global::<State>() { done(res, cx); });
    }).detach();
}

fn clear_gdrive_location(c: &mut GoogleDriveConfig, clear_drive: bool) {
    if clear_drive { c.drive_id.clear(); c.drive_name.clear(); }
    c.root_folder_id.clear();
    c.folder_name.clear();
}

fn set_account_email(backend: &mut BackendConfig, email: Option<String>) {
    let val = email.unwrap_or_default();
    match backend {
        BackendConfig::GoogleDrive(c) => c.account_email = val,
        BackendConfig::OneDrive(c) => c.account_email = val,
        BackendConfig::Dropbox(c) => c.account_email = val,
        _ => {}
    }
}

pub fn init(cx: &mut App) {
    let test_mode = cfg!(test) || crate::selftest::active();
    let mut config = if test_mode { MultiSyncConfig::default() } else { MultiSyncConfig::load() };
    let mut bindings = if test_mode { SpaceBindings::default() } else { SpaceBindings::load() };
    let saved_passphrase = if test_mode { String::new() } else { secrets().get_global_passphrase().ok().flatten().unwrap_or_default() };
    let (space_id, space_name, dir) = active_space(cx);
    if !test_mode {
        let mut b_changed = false;
        let mut cfg_changed = false;
        if let Some(store) = cx.try_global::<crate::shared_store::SharedStore>() {
            for (k, _, p, err) in store.top_folders() {
                if err.is_none() {
                    let (_, bc, cc) = bindings.reconcile_space(&mut config, &k, &p);
                    b_changed |= bc;
                    cfg_changed |= cc;
                }
            }
        }
        if let Some(sid) = space_id.as_deref() {
            let (_, bc, cc) = bindings.reconcile_space(&mut config, sid, &dir);
            b_changed |= bc;
            cfg_changed |= cc;
            b_changed |= bindings.sync_profile_bindings(sid, &space_name, &dir, &config.profiles);
        }
        if cfg_changed { let _ = config.save(); }
        if b_changed { let _ = bindings.save(); }
    }
    let state_root = bindings.state_dir(space_id.as_deref(), &dir);
    let states = if test_mode { BTreeMap::new() } else { storage_sync::load_all_backend_states(&state_root, &dir, &config) };
    cx.set_global(State { config, bindings, global_passphrase: saved_passphrase.clone(), saved_passphrase, states, ..Default::default() });
    cx.on_app_quit(|cx| {
        if let Some(s) = cx.try_global::<State>()
            && let Some(cancel) = &s.sync_cancel
        {
            cancel.store(true, Ordering::SeqCst);
        }
        async {}
    })
    .detach();
    reschedule_auto_sync(cx);
}

pub fn notify_space_moved(key: &str, new_path: &Path, cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let test_mode = cfg!(test) || crate::selftest::active();
    let active_key = active_space(cx).0;
    let is_active = active_key.as_deref() == Some(key);
    let (cfg_to_save, bindings_to_save, reload) = cx.update_global::<State, _>(|s, _| {
        let (_, b_changed, cfg_changed) = s.bindings.reconcile_space(&mut s.config, key, new_path);
        let state_root = s.bindings.state_dir(Some(key), new_path);
        let reload = (!test_mode && is_active && (b_changed || cfg_changed)).then(|| (state_root, new_path.to_path_buf(), s.config.clone()));
        (cfg_changed.then(|| s.config.clone()), b_changed.then(|| s.bindings.clone()), reload)
    });
    if !test_mode {
        if let Some(cfg) = cfg_to_save { let _ = cfg.save(); }
        if let Some(b) = bindings_to_save { let _ = b.save(); }
        if let Some((state_root, dir, cfg)) = reload {
            let states = storage_sync::load_all_backend_states(&state_root, &dir, &cfg);
            cx.update_global::<State, _>(|s, _| s.states = states);
        }
    }
    cx.refresh_windows();
}

fn ensure_state(cx: &mut App) { if !cx.has_global::<State>() { init(cx); } }
pub fn select_cloudflare(_cx: &mut App) {}
pub fn show_status_bar_enabled(cx: &App) -> bool { cx.try_global::<State>().is_none_or(|s| s.config.settings.show_status_bar) }
pub fn prefer_remote_history(cx: &App) -> bool { cx.try_global::<State>().is_some_and(|s| s.config.settings.prefer_remote_history) }
pub fn has_enabled_storage_backends(cx: &App) -> bool { cx.try_global::<State>().is_some_and(|s| !s.config.enabled_profiles().is_empty()) }

fn effective_run_config_for_space(space_id: Option<&str>, space_name: &str, dir: &Path, cx: &App) -> Option<MultiSyncConfig> {
    let s = cx.try_global::<State>()?;
    if s.config.enabled_profiles().is_empty() || !s.config.matches_vault(dir) {
        return None;
    }
    let mut run_cfg = s.config.clone();
    if let Some(sid) = space_id {
        s.bindings.apply_to_run_config(sid, space_name, &mut run_cfg);
    }
    Some(run_cfg)
}

fn spawn_io_task<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    cx: &mut App,
) -> Task<Result<T, String>> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<T, String>>();
    let sem = Arc::new(async_lock::Semaphore::new(0));
    let sem_done = sem.clone();
    let spawn_res = std::thread::Builder::new().name(name.into()).spawn(move || {
        let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
            Ok(v) => v,
            Err(payload) => Err(panic_payload_message(payload)),
        };
        let _ = tx.send(res);
        sem_done.add_permits(1);
    });
    if let Err(e) = spawn_res {
        return Task::ready(Err(format!("spawn {name}: {e}")));
    }
    cx.spawn(async move |_| {
        sem.acquire().await.forget();
        rx.try_recv().unwrap_or_else(|_| Err(format!("{name} worker exited unexpectedly")))
    })
}

pub fn load_storage_history(
    space_id: Option<String>,
    space_name: String,
    dir: PathBuf,
    doc_id: String,
    doc_rel: String,
    cx: &mut App,
) -> Task<Result<Vec<RemoteHistoryVersion>, String>> {
    ensure_state(cx);
    let Some(run_cfg) = effective_run_config_for_space(space_id.as_deref(), &space_name, &dir, cx) else {
        return Task::ready(Ok(Vec::new()));
    };
    let sec = secrets();
    spawn_io_task(
        "storage-history-list",
        move || storage_sync::list_storage_history_versions(&dir, &run_cfg, &sec, &doc_id, &doc_rel),
        cx,
    )
}

pub fn fetch_storage_history_bytes(
    space_id: Option<String>,
    space_name: String,
    dir: PathBuf,
    version: RemoteHistoryVersion,
    cx: &mut App,
) -> Task<Result<Vec<u8>, String>> {
    ensure_state(cx);
    let Some(run_cfg) = effective_run_config_for_space(space_id.as_deref(), &space_name, &dir, cx) else {
        return Task::ready(Err(tr("未配置可用的存储后端", "No storage backend available").to_string()));
    };
    let sec = secrets();
    spawn_io_task(
        "storage-history-get",
        move || storage_sync::fetch_storage_history_bytes(&dir, &run_cfg, &sec, &version),
        cx,
    )
}

fn panic_payload_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unexpected internal error".to_string())
}

fn provider_badge_label(backend: &BackendConfig) -> &'static str {
    match backend {
        BackendConfig::S3(_) => "S3", BackendConfig::WebDav(_) => "WebDAV",
        BackendConfig::GoogleDrive(_) => "Google Drive", BackendConfig::OneDrive(_) => "OneDrive", BackendConfig::Dropbox(_) => "Dropbox",
    }
}

fn display_profile_name(p: &SyncProfile) -> String { non_empty_or(&p.name, provider_badge_label(&p.backend)).to_string() }

fn build_status_snapshot(
    config: &MultiSyncConfig,
    states: &BTreeMap<BackendId, BackendState>,
    last_outcomes: &BTreeMap<BackendId, Result<SyncOutcome, SyncError>>,
    busy_backends: &BTreeSet<BackendId>,
) -> Option<StorageStatusSnapshot> {
    if !config.settings.show_status_bar { return None; }
    let enabled = config.enabled_profiles();
    if enabled.is_empty() { return None; }
    let (mut any_syncing, mut any_error, mut any_protect_aborted) = (false, false, false);
    let (mut latest_success_at, mut first_error) = (None::<u64>, None::<String>);
    for p in &enabled {
        let st = states.get(&p.id);
        let last_error = match last_outcomes.get(&p.id) {
            Some(Err(SyncError::Cancelled)) => None,
            Some(Err(e)) => Some(format_sync_error(e)),
            Some(Ok(_)) => None,
            None => st.and_then(|s| s.last_error.clone()),
        };
        if let Some(ts) = st.and_then(|s| s.last_success_at) { latest_success_at = Some(latest_success_at.map_or(ts, |prev| prev.max(ts))); }
        any_syncing |= busy_backends.contains(&p.id);
        any_error |= last_error.is_some();
        any_protect_aborted |= matches!(last_outcomes.get(&p.id), Some(Err(SyncError::ProtectAborted { .. })));
        if first_error.is_none() && let Some(err) = last_error { first_error = Some(format!("{} · {err}", display_profile_name(p))); }
    }
    Some(StorageStatusSnapshot { any_syncing, any_error, any_protect_aborted, latest_success_at, enabled_count: enabled.len(), first_error })
}

pub fn status_snapshot(cx: &App) -> Option<StorageStatusSnapshot> {
    let s = cx.try_global::<State>()?;
    build_status_snapshot(&s.config, &s.states, &s.last_outcomes, &s.busy_backends)
}

fn backoff_secs(failures: u32) -> u64 { match failures { 0 => 0, 1 => 30, 2 => 120, _ => 300 } }

fn ready_profiles<'a>(config: &'a MultiSyncConfig, backoff: &'a BTreeMap<BackendId, u64>, now_secs: u64) -> impl Iterator<Item = &'a SyncProfile> {
    config.enabled_profiles().into_iter().filter(move |p| p.validate().is_ok() && !backoff.get(&p.id).is_some_and(|&u| now_secs < u))
}

fn due_auto_sync_ids(config: &MultiSyncConfig, last_tick: &BTreeMap<BackendId, u64>, backoff: &BTreeMap<BackendId, u64>, now_secs: u64) -> Vec<BackendId> {
    if config.settings.auto_sync_mins == 0 { return Vec::new(); }
    let interval = u64::from(config.settings.auto_sync_mins).saturating_mul(60);
    ready_profiles(config, backoff, now_secs).filter(|p| now_secs.saturating_sub(last_tick.get(&p.id).copied().unwrap_or(0)) >= interval).map(|p| p.id.clone()).collect()
}

fn sync_on_save_targets(config: &MultiSyncConfig, backoff: &BTreeMap<BackendId, u64>, now_secs: u64) -> Option<(u64, Vec<BackendId>)> {
    if !config.settings.sync_on_save { return None; }
    let ids: Vec<_> = ready_profiles(config, backoff, now_secs).map(|p| p.id.clone()).collect();
    (!ids.is_empty()).then(|| (config.settings.sync_on_save_delay_secs.clamp(1, 300), ids))
}

pub fn notify_saved(file: &Path, cx: &mut App) {
    if cfg!(test) || crate::selftest::active() { return }
    let Some(s) = cx.try_global::<State>() else { return };
    if !s.config.settings.sync_on_save || s.config.enabled_profiles().is_empty() { return }
    let dir = library_dir(cx);
    if !s.config.matches_vault(&dir) { return }
    if !file.starts_with(&dir) && !matches!((dir.canonicalize().ok(), file.canonicalize().ok()), (Some(d), Some(f)) if f.starts_with(&d)) { return }
    let Some((delay_secs, _)) = sync_on_save_targets(&s.config, &s.backoff_until, crate::time::now()) else { return };
    if s.busy_sync { cx.update_global::<State, _>(|s, _| s.pending_resync = true); return; }
    schedule_save_sync(delay_secs, cx);
}

fn schedule_save_sync(delay_secs: u64, cx: &mut App) {
    let epoch = cx.update_global::<State, _>(|s, _| { s.save_gen = s.save_gen.wrapping_add(1); s.save_gen });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(delay_secs.max(1))).await;
        cx.update(|cx| {
            let Some(s) = cx.try_global::<State>() else { return };
            if s.save_gen != epoch || s.busy_sync || !s.config.matches_vault(&library_dir(cx)) { return }
            if let Some((_, ids)) = sync_on_save_targets(&s.config, &s.backoff_until, crate::time::now()) { start_sync(None, Some(ids), false, true, cx); }
        });
    }).detach();
}

fn has_any_auto_sync(cfg: &MultiSyncConfig) -> bool {
    cfg.settings.auto_sync_mins > 0 && cfg.enabled_profiles().iter().any(|p| p.validate().is_ok())
}

fn reschedule_auto_sync(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let (epoch, any_auto) = cx.update_global::<State, _>(|s, _| { s.auto_gen = s.auto_gen.wrapping_add(1); (s.auto_gen, has_any_auto_sync(&s.config)) });
    if cfg!(test) || crate::selftest::active() || !any_auto { return }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(60)).await;
            let keep = cx.update(|cx| {
                let Some(s) = cx.try_global::<State>() else { return false };
                if s.auto_gen != epoch || !has_any_auto_sync(&s.config) { return false; }
                if !s.busy_sync && s.config.matches_vault(&library_dir(cx)) {
                    let due = due_auto_sync_ids(&s.config, &s.last_auto_tick_at, &s.backoff_until, crate::time::now());
                    if !due.is_empty() { start_sync(None, Some(due), false, true, cx); }
                }
                true
            });
            if !keep { break }
        }
    }).detach();
}

fn flush_open_editors(active: Option<&mut Window>, cx: &mut App) -> bool {
    crate::table::flush_all(cx);
    let mut workspaces = Vec::new();
    let active_id = active.as_ref().map(|w| w.window_handle().window_id());
    if let Some(w) = active && let Some(ws) = w.root::<Workspace>().flatten() { workspaces.push(ws); }
    for w in cx.windows() {
        if Some(w.window_id()) == active_id { continue; }
        if let Some(h) = w.downcast::<Workspace>() && let Ok(ws) = h.update(cx, |_, _, cx| cx.entity()) { workspaces.push(ws); }
    }
    let mut ok = true;
    for ws in &workspaces { ok &= ws.update(cx, |ws, cx| ws.flush_all_unsaved(cx)); }
    if ok { for ws in &workspaces { ws.update(cx, |ws, cx| ws.settle_tree_writes(cx)); } }
    ok
}

fn refresh_workspaces(cx: &mut App) {
    crate::disk_poll::poke();
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>() {
            let _ = h.update(cx, |ws, window, cx| {
                if !ws.store.file_task_busy() && !ws.store.loading() && !ws.tree_writes_pending() {
                    let keys = ws.store.top_keys_dirs().into_iter().map(|(k, _)| k).collect();
                    ws.relist(keys, cx);
                    ws.refresh_external(Some(window.window_handle().window_id()), cx);
                }
                cx.notify();
            });
        }
    }
}

fn format_summary(s: &SyncSummary) -> String {
    if s.uploaded == 0 && s.downloaded == 0 && s.deleted_local == 0 && s.deleted_remote == 0 && s.conflicts == 0 {
        return tr("已是最新状态", "Already up to date").to_string();
    }
    let mut parts = Vec::new();
    if s.uploaded > 0 { parts.push(crate::localized_format!("上传 {}", "Uploaded {}", s.uploaded)); }
    if s.downloaded > 0 { parts.push(crate::localized_format!("下载 {}", "Downloaded {}", s.downloaded)); }
    if s.deleted_local > 0 { parts.push(crate::localized_format!("本地删除 {}", "Deleted locally {}", s.deleted_local)); }
    if s.deleted_remote > 0 { parts.push(crate::localized_format!("远端删除 {}", "Deleted remotely {}", s.deleted_remote)); }
    if s.conflicts > 0 { parts.push(crate::localized_format!("冲突副本 {}", "Conflicts {}", s.conflicts)); }
    parts.join(" · ")
}

fn format_outcome(o: &SyncOutcome) -> String {
    let base = format_summary(&o.summary);
    if o.merged == 0 { return base; }
    let merged = crate::localized_format!("合并 {}", "Merged {}", o.merged);
    if o.summary.uploaded == 0 && o.summary.downloaded == 0 && o.summary.deleted_local == 0 && o.summary.deleted_remote == 0 && o.summary.conflicts == 0 { merged } else { format!("{base} · {merged}") }
}

fn format_sync_error(e: &SyncError) -> String {
    match e {
        SyncError::ProtectAborted { side, affected, total, percent, threshold, deletes, overwrites } => {
            let side_txt = match side { storage_sync::ProtectSide::Local => tr("本地", "local"), storage_sync::ProtectSide::Remote => tr("远端", "remote") };
            crate::localized_format!("已中止：将影响 {}/{} 个{}文件（{}% ≥ {}% 阈值；删除 {}、覆盖 {}）", "Aborted: would affect {}/{} {} files ({}% >= {}% limit; {} delete, {} overwrite)", affected, total, side_txt, percent, threshold, deletes, overwrites)
        }
        SyncError::AuthRequired(m) => crate::localized_format!("需要重新授权：{}", "Authorization required: {}", m),
        SyncError::EncryptionMismatch(m) => crate::localized_format!("加密错误：{}", "Encryption error: {}", m),
        SyncError::ConfigInvalid(m) => crate::localized_format!("配置无效：{}", "Invalid configuration: {}", m),
        SyncError::Cancelled => tr("已取消同步", "Sync cancelled").to_string(),
        SyncError::Backend(m) | SyncError::Local(m) => m.clone(),
    }
}

pub fn sync_all_now(window: &mut Window, cx: &mut App) { start_sync(Some(window), None, false, false, cx); }
pub fn sync_single_now(id: &str, override_protect: bool, window: &mut Window, cx: &mut App) { start_sync(Some(window), Some(vec![id.to_string()]), override_protect, false, cx); }

pub fn cancel_sync(cx: &mut App) {
    update_state(cx, |s| {
        if let Some(cancel) = &s.sync_cancel {
            cancel.store(true, Ordering::SeqCst);
        }
    });
}

enum SyncWorkerMsg {
    Progress(SyncProgress),
    Done(Result<MultiSyncReport, String>),
}

fn start_sync(active_window: Option<&mut Window>, only_backends: Option<Vec<BackendId>>, override_protect: bool, background: bool, cx: &mut App) {
    ensure_state(cx);
    if cx.global::<State>().busy_sync { return }
    flush_global_passphrase_if_needed(cx);
    let (space_id, space_name, dir) = active_space(cx);
    let mut cfg = cx.global::<State>().config.clone();
    let mut bindings = cx.global::<State>().bindings.clone();
    if let Some(sid) = space_id.as_deref() {
        let (_, mut b_changed, cfg_changed) = bindings.reconcile_space(&mut cfg, sid, &dir);
        b_changed |= bindings.sync_profile_bindings(sid, &space_name, &dir, &cfg.profiles);
        if cfg_changed || b_changed {
            cx.update_global::<State, _>(|s, _| {
                if cfg_changed { s.config.vault_path = cfg.vault_path.clone(); }
                s.bindings = bindings.clone();
            });
            if !cfg!(test) && !crate::selftest::active() {
                if cfg_changed { let _ = cfg.save(); }
                if b_changed { let _ = bindings.save(); }
            }
        }
    }
    let targets: Vec<BackendId> = match &only_backends {
        Some(ids) => cfg.profiles.iter().filter(|p| ids.contains(&p.id) && (p.enabled || !background)).map(|p| p.id.clone()).collect(),
        None => cfg.enabled_profiles().into_iter().map(|p| p.id.clone()).collect(),
    };
    let fail = |msg: &'static str, cx: &mut App| { if !background { update_state(cx, |s| s.notice = Some(Feedback::Err(msg.to_string()))); } };
    if targets.is_empty() { return fail(tr("没有已启用的存储后端", "No enabled storage backends"), cx); }
    if background && !cfg.matches_vault(&dir) { return }
    if !background && cfg.vault_path.trim().is_empty() {
        cfg.vault_path = dir.display().to_string();
        let _ = cfg.save();
        cx.update_global::<State, _>(|s, _| s.config.vault_path = cfg.vault_path.clone());
    }
    let busy_msg = tr("当前正在执行其他文件操作，请稍后再同步", "Another file operation is in progress. Please try syncing again shortly.");
    if cx.try_global::<SharedStore>().is_some_and(|s| s.file_task_busy()) { return fail(busy_msg, cx); }
    if !flush_open_editors(active_window, cx) { return fail(tr("部分文档尚未保存，请先保存后再同步", "Some open documents could not be saved. Save them before syncing."), cx); }
    let mut run_cfg = cfg.clone();
    if let Some(sid) = space_id.as_deref() {
        bindings.apply_to_run_config(sid, &space_name, &mut run_cfg);
    }
    if let Some(ids) = &only_backends { for p in &mut run_cfg.profiles { if ids.contains(&p.id) { p.enabled = true; } } }
    let cancel = Arc::new(AtomicBool::new(false));
    let now_secs = crate::time::now();
    update_state(cx, |s| {
        s.busy_sync = true;
        s.busy_backends = targets.iter().cloned().collect();
        s.sync_cancel = Some(cancel.clone());
        s.sync_progress.clear();
        s.save_gen = s.save_gen.wrapping_add(1);
        if !background {
            s.notice = None;
            for id in &targets { s.backoff_until.remove(id); s.consecutive_failures.remove(id); }
        }
        for id in &targets { s.last_auto_tick_at.insert(id.clone(), now_secs); }
    });
    let (sec, state_root) = (secrets(), bindings.state_dir(space_id.as_deref(), &dir));
    let (tx, rx) = std::sync::mpsc::channel::<SyncWorkerMsg>();
    let sem = Arc::new(async_lock::Semaphore::new(0));
    let last_emit = Arc::new(std::sync::Mutex::new(std::collections::HashMap::<BackendId, std::time::Instant>::new()));
    let tx_prog = tx.clone();
    let sem_prog = sem.clone();
    let progress: Arc<dyn Fn(SyncProgress) + Send + Sync> = Arc::new(move |p: SyncProgress| {
        let emit = p.done == 0 || p.done >= p.total || {
            let mut map = last_emit.lock().unwrap_or_else(|e| e.into_inner());
            let now = std::time::Instant::now();
            match map.get(&p.backend_id) {
                Some(prev) if now.duration_since(*prev) < Duration::from_millis(100) => false,
                _ => { map.insert(p.backend_id.clone(), now); true }
            }
        };
        if emit && tx_prog.send(SyncWorkerMsg::Progress(p)).is_ok() {
            sem_prog.add_permits(1);
        }
    });
    let opts = SyncRunOptions {
        override_protect,
        only_backends: Some(targets),
        max_passes: 2,
        cancel: Some(cancel),
        progress: Some(progress),
    };
    let synced_dir = dir.clone();
    let sem_done = sem.clone();
    let spawn_res = std::thread::Builder::new().name("storage-sync".into()).spawn(move || {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            storage_sync::sync_multi(&dir, &state_root, &run_cfg, &sec, &opts)
        }));
        let msg = match res {
            Ok(v) => SyncWorkerMsg::Done(Ok(v)),
            Err(payload) => SyncWorkerMsg::Done(Err(panic_payload_message(payload))),
        };
        let _ = tx.send(msg);
        sem_done.add_permits(1);
    });
    if let Err(e) = spawn_res {
        update_state(cx, |s| {
            s.busy_sync = false;
            s.busy_backends.clear();
            s.sync_cancel = None;
            s.sync_progress.clear();
            if !background {
                s.notice = Some(Feedback::Err(crate::localized_format!("无法启动同步线程：{}", "Could not start sync thread: {}", e)));
            }
        });
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            sem.acquire().await.forget();
            let mut batch_progress = Vec::new();
            let mut done_res = None;
            loop {
                match rx.try_recv() {
                    Ok(SyncWorkerMsg::Progress(p)) => batch_progress.push(p),
                    Ok(SyncWorkerMsg::Done(res)) => {
                        done_res = Some(res);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        done_res = Some(Err("sync worker exited unexpectedly".to_string()));
                        break;
                    }
                }
            }
            if !batch_progress.is_empty() {
                cx.update(|cx| {
                    if !cx.has_global::<State>() { return }
                    cx.update_global::<State, _>(|s, _| {
                        for p in batch_progress {
                            s.sync_progress.insert(p.backend_id, (p.done, p.total));
                        }
                    });
                    cx.refresh_windows();
                });
            }
            if let Some(res) = done_res {
                cx.update(|cx| {
                    if !cx.has_global::<State>() { return }
                    match res {
                        Ok(report) => apply_multi_report(report, &synced_dir, background, cx),
                        Err(err) => apply_sync_crash(err, background, cx),
                    }
                });
                break;
            }
        }
    }).detach();
}

fn apply_sync_crash(err: String, background: bool, cx: &mut App) {
    let mut follow_up = None;
    let now_secs = crate::time::now();
    cx.update_global::<State, _>(|s, _| {
        s.busy_sync = false;
        s.busy_backends.clear();
        s.sync_cancel = None;
        s.sync_progress.clear();
        if !background {
            s.notice = Some(Feedback::Err(crate::localized_format!("同步异常中止：{}", "Sync aborted unexpectedly: {}", err)));
        }
        if s.pending_resync {
            s.pending_resync = false;
            follow_up = sync_on_save_targets(&s.config, &s.backoff_until, now_secs).map(|(d, _)| d);
        }
    });
    if let Some(delay) = follow_up { schedule_save_sync(delay, cx); }
    cx.refresh_windows();
}

fn apply_multi_report(report: MultiSyncReport, synced_dir: &Path, background: bool, cx: &mut App) {
    let (needs_refresh, now_secs, mut follow_up) = (report.any_local_mutated(), crate::time::now(), None);
    let (cur_space_id, _, cur_dir) = active_space(cx);
    let same_space = fdl_core::vault::canonical(&cur_dir) == fdl_core::vault::canonical(synced_dir);
    let (cur_state_root, cur_cfg) = {
        let s = cx.global::<State>();
        (s.bindings.state_dir(cur_space_id.as_deref(), &cur_dir), s.config.clone())
    };
    let fresh_states = if cfg!(test) || crate::selftest::active() {
        BTreeMap::new()
    } else {
        storage_sync::load_all_backend_states(&cur_state_root, &cur_dir, &cur_cfg)
    };
    let any_cancelled = report.results.iter().any(|r| matches!(&r.outcome, Err(SyncError::Cancelled)));
    cx.update_global::<State, _>(|s, _| {
        s.busy_sync = false;
        s.busy_backends.clear();
        s.sync_cancel = None;
        s.sync_progress.clear();
        s.states = fresh_states;
        if same_space {
            for r in &report.results {
                if s.config.profile(&r.backend_id).is_none() {
                    continue;
                }
                match &r.outcome {
                    Ok(_) => { s.consecutive_failures.remove(&r.backend_id); s.backoff_until.remove(&r.backend_id); }
                    Err(SyncError::Cancelled) => {}
                    Err(_) => {
                        let f = s.consecutive_failures.entry(r.backend_id.clone()).or_insert(0);
                        *f = f.saturating_add(1);
                        s.backoff_until.insert(r.backend_id.clone(), now_secs.saturating_add(backoff_secs(*f)));
                    }
                }
                s.last_outcomes.insert(r.backend_id.clone(), r.outcome.clone());
            }
            if !background && !report.results.is_empty() {
                let non_cancel_failed = report.results.iter().filter(|r| matches!(&r.outcome, Err(e) if !matches!(e, SyncError::Cancelled))).count();
                s.notice = Some(if report.all_ok() {
                    Feedback::Ok(if report.results.len() == 1 && let Ok(o) = &report.results[0].outcome {
                        format_outcome(o)
                    } else {
                        crate::localized_count!(report.results.len(), "{} 个存储后端已完成同步", "{} storage backend synced", "{} storage backends synced", report.results.len())
                    })
                } else if non_cancel_failed == 0 && any_cancelled {
                    Feedback::Ok(tr("已取消同步", "Sync cancelled").to_string())
                } else {
                    Feedback::Err(crate::localized_count!(non_cancel_failed, "{} 个存储后端同步失败，请查看下方详情", "{} storage backend failed; see details below", "{} storage backends failed; see details below", non_cancel_failed))
                });
            }
        }
        if s.pending_resync {
            s.pending_resync = false;
            if !any_cancelled {
                follow_up = sync_on_save_targets(&s.config, &s.backoff_until, now_secs).map(|(d, _)| d);
            }
        }
    });
    if needs_refresh { refresh_workspaces(cx); }
    if let Some(delay) = follow_up { schedule_save_sync(delay, cx); }
    cx.refresh_windows();
}

fn persist_config(cx: &mut App) -> Result<(), String> {
    let (space_id, space_name, dir) = active_space(cx);
    let mut cfg = cx.global::<State>().config.clone();
    let mut bindings = cx.global::<State>().bindings.clone();
    if cfg.vault_path.trim().is_empty() { cfg.vault_path = dir.display().to_string(); }
    if let Some(sid) = space_id.as_deref() {
        let (_, mut b_changed, _) = bindings.reconcile_space(&mut cfg, sid, &dir);
        b_changed |= bindings.sync_profile_bindings(sid, &space_name, &dir, &cfg.profiles);
        if b_changed && !cfg!(test) && !crate::selftest::active() {
            let _ = bindings.save();
        }
    }
    cfg.save()?;
    let state_root = bindings.state_dir(space_id.as_deref(), &dir);
    let states = storage_sync::load_all_backend_states(&state_root, &dir, &cfg);
    cx.update_global::<State, _>(|s, _| { s.config = cfg; s.bindings = bindings; s.states = states; });
    reschedule_auto_sync(cx);
    Ok(())
}

fn run_persist(cx: &mut App, ok_msg: Option<&'static str>) {
    match persist_config(cx) {
        Ok(()) => if let Some(m) = ok_msg { update_state(cx, |s| s.notice = Some(Feedback::Ok(m.to_string()))); } else { cx.refresh_windows(); },
        Err(e) => update_state(cx, |s| s.notice = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)))),
    }
}

fn update_global_settings(cx: &mut App, f: impl FnOnce(&mut GlobalSyncSettings)) {
    ensure_state(cx);
    cx.update_global::<State, _>(|s, _| f(&mut s.config.settings));
    run_persist(cx, None);
}

fn flush_global_passphrase_if_needed(cx: &mut App) {
    let Some(pw) = cx.try_global::<State>().and_then(|s| {
        (s.config.settings.encryption.mode == EncryptionMode::OmnE2ee && !s.global_passphrase.trim().is_empty() && s.global_passphrase != s.saved_passphrase)
            .then(|| s.global_passphrase.clone())
    }) else { return };
    if secrets().set_global_passphrase(&pw).is_ok() { cx.update_global::<State, _>(|s, _| s.saved_passphrase = pw); }
}

fn save_global_passphrase(cx: &mut App) {
    ensure_state(cx);
    let pw = {
        let s = cx.global::<State>();
        s.global_fields.as_ref().map(|(f, _)| f.read(cx).text.clone()).unwrap_or_else(|| s.global_passphrase.clone())
    };
    if pw.trim().is_empty() {
        return update_state(cx, |s| s.passphrase_feedback = Some(Feedback::Err(tr("开启端到端加密需要设置加密口令", "Set an encryption passphrase to enable end-to-end encryption").to_string())));
    }
    match secrets().set_global_passphrase(&pw) {
        Ok(()) => update_state(cx, |s| { s.global_passphrase = pw.clone(); s.saved_passphrase = pw; s.passphrase_feedback = Some(Feedback::Ok(tr("加密口令已保存", "Encryption passphrase saved").to_string())); }),
        Err(e) => update_state(cx, |s| s.passphrase_feedback = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)))),
    }
}

fn ensure_global_fields(cx: &mut Context<Workspace>) {
    if cx.global::<State>().global_fields.is_some() { return }
    let (pw, pct) = { let s = cx.global::<State>(); (s.global_passphrase.clone(), s.config.settings.protect_modify_percentage.to_string()) };
    let enc_pw = make_field("设置端到端加密口令", &pw, false, true, cx);
    let protect_pct = make_field("50", &pct, true, false, cx);
    let subs = vec![
        App::subscribe(cx, &enc_pw, |ent, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Changed => { let t = ent.read(cx).text.clone(); update_state(cx, |s| { s.global_passphrase = t; s.passphrase_feedback = None; }); }
            TextFieldEvent::Submit => save_global_passphrase(cx),
            _ => {}
        }),
        App::subscribe(cx, &protect_pct, |ent, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) && let Ok(p) = ent.read(cx).text.trim().parse::<u8>() && (1..=100).contains(&p) && cx.global::<State>().config.settings.protect_modify_percentage != p {
                update_global_settings(cx, |gs| gs.protect_modify_percentage = p);
            }
        }),
    ];
    cx.update_global::<State, _>(|s, _| { s.global_fields = Some((enc_pw, protect_pct)); s._global_subs = subs; });
}

fn sync_global_fields_from_state(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let pw = secrets().get_global_passphrase().ok().flatten().unwrap_or_default();
    let (pct_str, fields) = cx.update_global::<State, _>(|s, _| {
        s.global_passphrase = pw.clone();
        s.saved_passphrase = pw.clone();
        s.passphrase_feedback = None;
        (s.config.settings.protect_modify_percentage.to_string(), s.global_fields.clone())
    });
    if let Some((f_pw, f_pct)) = fields {
        f_pw.update(cx, |tf, cx| tf.set_text(&pw, cx));
        f_pct.update(cx, |tf, cx| tf.set_text(&pct_str, cx));
    }
}

fn delete_profile(id: &str, cx: &mut App) {
    ensure_state(cx);
    if cx.global::<State>().busy_sync { return }
    let sec = secrets();
    let (space_id, _, dir) = active_space(cx);
    let state_root = cx.global::<State>().bindings.state_dir(space_id.as_deref(), &dir);
    let _ = std::fs::remove_file(storage_sync::backend_state_path(&state_root, id));
    cx.update_global::<State, _>(|s, _| {
        let _ = s.config.remove_profile(id, &sec);
        s.states.remove(id); s.last_outcomes.remove(id); s.backoff_until.remove(id);
        s.consecutive_failures.remove(id); s.transfer.excluded_backends.remove(id);
        if s.editor.as_ref().is_some_and(|e| e.profile.id == id) && let Some(mut ed) = s.editor.take() { ed.cancel_oauth(); }
        if s.gdrive_browser.as_ref().is_some_and(|b| b.backend_id == id) { s.gdrive_browser = None; s._browser_sub = None; }
    });
    run_persist(cx, None);
}

fn run_profile_test(profile: SyncProfile, temp_cs: Option<String>, from_editor: bool, cx: &mut App) {
    flush_global_passphrase_if_needed(cx);
    let (id, settings, sec) = (profile.id.clone(), cx.global::<State>().config.settings.clone(), secrets());
    if let Some(cs) = temp_cs.as_deref().filter(|s| !s.is_empty()) { let _ = sec.set(&id, SECRET_OAUTH_CLIENT_SECRET, cs); }
    update_state(cx, |s| {
        s.busy_test = Some(id);
        if from_editor && let Some(ed) = &mut s.editor { ed.oauth_status = None; } else { s.notice = None; }
    });
    spawn_bg(
        cx,
        move || match std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || storage_sync::test_profile(&profile, &settings, &sec))) {
            Ok(res) => res,
            Err(payload) => Err(panic_payload_message(payload)),
        },
        move |res, cx| {
        let fb = match res {
            Ok(()) => Feedback::Ok(tr("连接成功", "Connection succeeded").to_string()),
            Err(e) => Feedback::Err(crate::localized_format!("连接失败：{}", "Connection failed: {}", e)),
        };
        update_state(cx, |s| {
            s.busy_test = None;
            if from_editor && let Some(ed) = &mut s.editor { ed.oauth_status = Some(fb); } else { s.notice = Some(fb); }
        });
    });
}

fn open_editor(draft: EditorDraft, cx: &mut App) {
    let autoload = draft.should_autoload_drives();
    update_state(cx, |s| {
        if let Some(mut prev) = s.editor.take() { prev.cancel_oauth(); }
        s.gdrive_browser = None; s._browser_sub = None; s.editor = Some(draft); s.notice = None;
    });
    if autoload { load_gdrive_shared_drives(cx); }
}

fn open_edit_editor(id: &str, cx: &mut App) {
    ensure_state(cx);
    if cx.global::<State>().busy_sync { return }
    let Some(profile) = cx.global::<State>().config.profile(id).cloned() else { return };
    let sec = secrets();
    let cs = sec.get(id, SECRET_OAUTH_CLIENT_SECRET).ok().flatten().unwrap_or_default();
    let tok = sec.get_oauth_tokens(id).ok().flatten();
    open_editor(EditorDraft::new(false, profile, cs, tok.is_some(), tok.map(|t| t.scope).unwrap_or_default()), cx);
}

fn close_editor(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let cleanup_id = cx.update_global::<State, _>(|s, _| {
        s.gdrive_browser = None; s._browser_sub = None;
        let mut ed = s.editor.take()?;
        ed.cancel_oauth();
        ed.is_new.then_some(ed.profile.id)
    });
    if let Some(id) = cleanup_id { let _ = secrets().delete_backend(&id); }
    cx.refresh_windows();
}

fn make_field(placeholder: &'static str, initial: &str, mono: bool, masked: bool, cx: &mut Context<Workspace>) -> Entity<TextField> {
    let val = initial.to_string();
    cx.new(|cx| { let mut f = TextField::new(placeholder, cx); f.mono = mono; f.masked = masked; if !val.is_empty() { f.set_text(&val, cx); } f })
}

fn draft_field(ph: &'static str, init: &str, mono: bool, masked: bool, subs: &mut Vec<Subscription>, cx: &mut Context<Workspace>) -> Entity<TextField> {
    let f = make_field(ph, init, mono, masked, cx);
    subs.push(App::subscribe(cx, &f, |_, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { sync_editor_fields_to_draft(cx); cx.refresh_windows(); }));
    f
}

fn ensure_editor_fields(cx: &mut Context<Workspace>) {
    if !cx.global::<State>().editor.as_ref().is_some_and(|e| e.fields.is_none()) { return }
    let (name_init, specs, inits, is_oauth, is_gdrive) = {
        let ed = cx.global::<State>().editor.as_ref().unwrap();
        let specs = provider_field_specs(&ed.profile.backend);
        let inits: Vec<String> = specs.iter().map(|s| (s.get)(ed)).collect();
        let is_oauth = matches!(ed.profile.backend, BackendConfig::GoogleDrive(_) | BackendConfig::OneDrive(_) | BackendConfig::Dropbox(_));
        let is_gdrive = matches!(ed.profile.backend, BackendConfig::GoogleDrive(_));
        (ed.profile.name.clone(), specs, inits, is_oauth, is_gdrive)
    };
    let mut subs = Vec::new();
    let name = draft_field("例如：主力 R2 / 公司盘", &name_init, false, false, &mut subs, cx);
    let entries: Vec<Entity<TextField>> = specs
        .iter()
        .zip(inits)
        .map(|(spec, val)| draft_field(tr(spec.placeholder.0, spec.placeholder.1), &val, spec.mono, spec.masked, &mut subs, cx))
        .collect();
    let oauth = is_oauth.then(|| {
        let gd_link = is_gdrive.then(|| {
            let link = make_field(tr("粘贴 Google Drive 共享盘或文件夹链接 / ID", "Paste Google Drive Shared Drive or folder URL / ID"), "", true, false, cx);
            subs.push(App::subscribe(cx, &link, |_, ev: &TextFieldEvent, cx| match ev {
                TextFieldEvent::Changed => update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.gd.link_status = None; }),
                TextFieldEvent::Submit => resolve_gdrive_target_link(cx),
                _ => {}
            }));
            link
        });
        OAuthAuxFields {
            code: draft_field(tr("粘贴浏览器返回的授权码", "Paste authorization code from browser"), "", true, false, &mut subs, cx),
            token: draft_field(tr("粘贴 Refresh Token 或 Access Token", "Paste Refresh Token or Access Token"), "", true, true, &mut subs, cx),
            gd_link,
        }
    });
    cx.update_global::<State, _>(|s, _| if let Some(ed) = &mut s.editor { ed.fields = Some(EditorFields { name, entries, oauth }); ed._subs = subs; });
}

fn read_trim(ent: &Entity<TextField>, cx: &App) -> String { ent.read(cx).text.trim().to_string() }

fn sync_editor_fields_to_draft(cx: &mut App) {
    let Some((fields, specs)) = cx.try_global::<State>().and_then(|s| {
        let ed = s.editor.as_ref()?;
        Some((ed.fields.clone()?, provider_field_specs(&ed.profile.backend)))
    }) else { return };
    let name = read_trim(&fields.name, cx);
    let vals: Vec<String> = specs
        .iter()
        .zip(&fields.entries)
        .map(|(spec, ent)| if spec.trim { read_trim(ent, cx) } else { ent.read(cx).text.clone() })
        .collect();
    cx.update_global::<State, _>(|s, _| {
        let Some(ed) = &mut s.editor else { return };
        ed.profile.name = name;
        for (spec, val) in specs.iter().zip(vals) {
            (spec.set)(ed, val);
        }
    });
}

fn validate_editor_gdrive_space(ed: &EditorDraft) -> Result<(), String> {
    if let BackendConfig::GoogleDrive(c) = &ed.profile.backend && ed.gd.space == GoogleDriveSpace::SharedDrive && c.drive_id.trim().is_empty() && c.root_folder_id.trim().is_empty() {
        return Err(tr("请先选择一个共享盘，或粘贴共享盘 / 文件夹链接", "Select a Shared Drive or paste a Shared Drive / folder link first").to_string());
    }
    Ok(())
}

fn set_editor_err(e: String, cx: &mut App) { update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.oauth_status = Some(Feedback::Err(e)); }); }

fn save_editor(cx: &mut App) {
    ensure_state(cx);
    if cx.global::<State>().busy_sync && cx.global::<State>().editor.as_ref().is_some_and(|e| !e.is_new) {
        return;
    }
    sync_editor_fields_to_draft(cx);
    let data = {
        let Some(ed) = &cx.global::<State>().editor else { return };
        validate_editor_gdrive_space(ed).map(|()| (ed.profile.clone(), ed.oauth_client_secret.clone()))
    };
    let (mut profile, client_secret) = match data { Ok(v) => v, Err(e) => return set_editor_err(e, cx) };
    if profile.name.trim().is_empty() { profile.name = provider_badge_label(&profile.backend).to_string(); }
    if let Err(e) = profile.validate() { return set_editor_err(e, cx); }
    if let Err(e) = secrets().set(&profile.id, SECRET_OAUTH_CLIENT_SECRET, &client_secret) { return set_editor_err(e, cx); }
    cx.update_global::<State, _>(|s, _| {
        s.gdrive_browser = None; s._browser_sub = None;
        s.config.upsert_profile(profile);
        if let Some(mut ed) = s.editor.take() { ed.cancel_oauth(); }
    });
    run_persist(cx, Some(tr("存储后端已保存", "Storage backend saved")));
}

fn editor_oauth_app(profile: &SyncProfile, client_secret: &str) -> Option<(OAuthProvider, OAuthAppConfig)> {
    let cs = (!client_secret.trim().is_empty()).then(|| client_secret.trim().to_string());
    match &profile.backend {
        BackendConfig::GoogleDrive(c) => Some((OAuthProvider::GoogleDrive, OAuthAppConfig::for_google_drive(c, cs))),
        BackendConfig::OneDrive(c) => Some((OAuthProvider::OneDrive, OAuthAppConfig::for_onedrive(c))),
        BackendConfig::Dropbox(c) => Some((OAuthProvider::Dropbox, OAuthAppConfig::for_dropbox(c, cs))),
        _ => None,
    }
}

fn open_browser_url(url: &str, cx: &mut App) {
    if crate::devtools::scripted() { eprintln!("devtools: open {url}"); } else { cx.open_url(url); }
}

fn fetch_oauth_email(profile: &SyncProfile, sec: &SecretStore) -> Option<String> {
    match &profile.backend {
        BackendConfig::GoogleDrive(c) => GoogleDriveClient::new(&profile.id, c.clone(), sec.clone()).ok()?.fetch_account_email().ok().flatten(),
        BackendConfig::OneDrive(c) => OneDriveClient::new(&profile.id, c.clone(), sec.clone()).ok()?.fetch_account_email().ok().flatten(),
        BackendConfig::Dropbox(c) => DropboxClient::new(&profile.id, c.clone(), sec.clone()).ok()?.fetch_account_email().ok().flatten(),
        _ => None,
    }
}

fn spawn_oauth_exchange(profile: SyncProfile, client_secret: String, work: impl FnOnce() -> Result<OAuthTokenSet, String> + Send + 'static, cx: &mut App) {
    let (sec, id, done_id) = (secrets(), profile.id.clone(), profile.id.clone());
    spawn_bg(
        cx,
        move || {
            let tokens = work()?;
            if !client_secret.trim().is_empty() { let _ = sec.set(&id, SECRET_OAUTH_CLIENT_SECRET, client_secret.trim()); }
            sec.set_oauth_tokens(&id, &tokens)?;
            Ok::<Option<String>, String>(fetch_oauth_email(&profile, &sec))
        },
        move |res, cx| finish_oauth_connect(done_id, res, cx),
    );
}

fn start_oauth_connect(cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let (profile, client_secret) = {
        let Some(ed) = &cx.global::<State>().editor else { return };
        if ed.oauth_busy { return }
        (ed.profile.clone(), ed.oauth_client_secret.clone())
    };
    let Some((provider, app)) = editor_oauth_app(&profile, &client_secret) else { return };
    if app.client_id.trim().is_empty() { return set_editor_err(tr("请先填写 OAuth Client ID / App Key", "Enter an OAuth Client ID / App Key first").to_string(), cx); }
    if matches!(&profile.backend, BackendConfig::Dropbox(c) if c.redirect_port == 0) { return start_manual_oauth_url(cx); }
    let session = match oauth::start_loopback_session(provider, &app) {
        Ok(sess) => sess,
        Err(e) => if provider == OAuthProvider::Dropbox { return start_manual_oauth_url(cx); } else { return set_editor_err(e, cx); },
    };
    let (auth_url, cancel) = (session.authorize_url.clone(), Arc::new(AtomicBool::new(false)));
    update_state(cx, |s| if let Some(ed) = &mut s.editor {
        ed.oauth_busy = true;
        ed.oauth_cancel = Some(cancel.clone());
        ed.oauth_status = Some(Feedback::Ok(tr("已在浏览器中打开授权页面，等待回调…", "Opened sign-in in your browser, waiting for callback…").to_string()));
    });
    open_browser_url(&auth_url, cx);
    spawn_oauth_exchange(profile, client_secret, move || {
        let code = session.wait_for_code(180, &cancel)?;
        oauth::exchange_code(provider, &app, &code, &session.code_verifier, Some(&session.redirect_uri))
    }, cx);
}

fn start_manual_oauth_url(cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let Some((profile, cs)) = cx.global::<State>().editor.as_ref().map(|e| (e.profile.clone(), e.oauth_client_secret.clone())) else { return };
    let Some((provider, app)) = editor_oauth_app(&profile, &cs) else { return };
    match oauth::build_manual_authorize_url(provider, &app) {
        Ok(sess) => {
            update_state(cx, |s| if let Some(ed) = &mut s.editor {
                ed.show_manual_oauth = true;
                ed.oauth_manual_verifier = Some(sess.code_verifier);
                ed.oauth_status = Some(Feedback::Ok(tr("已打开手动授权链接，请将授权码粘贴到下方并兑换令牌", "Opened manual sign-in link; paste the authorization code below").to_string()));
            });
            open_browser_url(&sess.authorize_url, cx);
        }
        Err(e) => set_editor_err(e, cx),
    }
}

fn exchange_manual_oauth_code(cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let (profile, cs, verifier, code) = {
        let Some(ed) = &cx.global::<State>().editor else { return };
        (ed.profile.clone(), ed.oauth_client_secret.clone(), ed.oauth_manual_verifier.clone().unwrap_or_default(), ed.oauth_fields().map(|(c, _, _, _)| read_trim(c, cx)).unwrap_or_default())
    };
    let Some((provider, app)) = editor_oauth_app(&profile, &cs) else { return };
    if code.is_empty() { return set_editor_err(tr("请先粘贴授权码", "Paste the authorization code first").to_string(), cx); }
    update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.oauth_busy = true; ed.oauth_status = None; });
    spawn_oauth_exchange(profile, cs, move || oauth::exchange_code(provider, &app, &code, &verifier, None), cx);
}

fn save_manual_oauth_token(as_refresh: bool, cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let (profile, cs, raw) = {
        let Some(ed) = &cx.global::<State>().editor else { return };
        (ed.profile.clone(), ed.oauth_client_secret.clone(), ed.oauth_fields().map(|(_, t, _, _)| read_trim(t, cx)).unwrap_or_default())
    };
    if raw.is_empty() { return set_editor_err(tr("请先粘贴令牌", "Paste a token first").to_string(), cx); }
    let tokens = OAuthTokenSet {
        access_token: if as_refresh { String::new() } else { raw.clone() },
        refresh_token: if as_refresh { raw } else { String::new() },
        expires_at: 0, token_type: "Bearer".to_string(), scope: String::new(),
    };
    let sec = secrets();
    if !cs.trim().is_empty() { let _ = sec.set(&profile.id, SECRET_OAUTH_CLIENT_SECRET, cs.trim()); }
    if let Err(e) = sec.set_oauth_tokens(&profile.id, &tokens) { return set_editor_err(e, cx); }
    let load = cx.update_global::<State, _>(|s, _| {
        let Some(ed) = &mut s.editor else { return false };
        ed.oauth_connected = true; ed.oauth_token_scope.clear(); ed.gd.drives_loaded = false; ed.gd.drives_error = None;
        ed.oauth_status = Some(Feedback::Ok(tr("令牌已保存到系统钥匙串", "Token saved to keychain").to_string()));
        ed.should_autoload_drives()
    });
    if load { load_gdrive_shared_drives(cx); }
    cx.refresh_windows();
}

fn finish_oauth_connect(backend_id: BackendId, res: Result<Option<String>, String>, cx: &mut App) {
    if !cx.global::<State>().editor.as_ref().is_some_and(|ed| ed.profile.id == backend_id) { return }
    let scope = secrets().get_oauth_tokens(&backend_id).ok().flatten().map(|t| t.scope).unwrap_or_default();
    let load = cx.update_global::<State, _>(|s, _| {
        let Some(ed) = &mut s.editor else { return false };
        if ed.profile.id != backend_id { return false; }
        ed.cancel_oauth();
        match res {
            Ok(email) => {
                ed.oauth_connected = true; ed.oauth_token_scope = scope; ed.gd.drives_loaded = false; ed.gd.drives_error = None;
                if let Some(em) = &email { set_account_email(&mut ed.profile.backend, Some(em.clone())); }
                let msg = email.map_or_else(|| tr("授权成功", "Connected").to_string(), |em| crate::localized_format!("已连接：{}", "Connected: {}", em));
                ed.oauth_status = Some(Feedback::Ok(msg));
                ed.should_autoload_drives()
            }
            Err(e) => { ed.oauth_status = Some(Feedback::Err(e)); false }
        }
    });
    if load { load_gdrive_shared_drives(cx); }
    cx.refresh_windows();
}

fn disconnect_oauth(cx: &mut App) {
    let Some(id) = cx.try_global::<State>().and_then(|s| s.editor.as_ref().map(|e| e.profile.id.clone())) else { return };
    let _ = secrets().delete(&id, storage_sync::SECRET_OAUTH_TOKENS);
    update_state(cx, |s| {
        s.gdrive_browser = None; s._browser_sub = None;
        if let Some(ed) = &mut s.editor {
            ed.oauth_connected = false; ed.oauth_token_scope.clear(); ed.gd.reset_drives();
            set_account_email(&mut ed.profile.backend, None);
            if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend { clear_gdrive_location(c, true); }
            ed.oauth_status = Some(Feedback::Ok(tr("已断开授权", "Disconnected").to_string()));
        }
    });
}

fn make_editor_gdrive_client(cx: &mut App) -> Result<(BackendId, GoogleDriveClient), String> {
    sync_editor_fields_to_draft(cx);
    let (profile, cs) = {
        let ed = cx.global::<State>().editor.as_ref().ok_or_else(|| tr("编辑器未打开", "Editor is not open").to_string())?;
        (ed.profile.clone(), ed.oauth_client_secret.clone())
    };
    let BackendConfig::GoogleDrive(cfg) = profile.backend else { return Err("Active backend is not Google Drive".to_string()); };
    let sec = secrets();
    if !cs.trim().is_empty() { let _ = sec.set(&profile.id, SECRET_OAUTH_CLIENT_SECRET, cs.trim()); }
    Ok((profile.id.clone(), GoogleDriveClient::new(&profile.id, cfg, sec)?))
}

fn select_gdrive_space(next: GoogleDriveSpace, cx: &mut App) {
    ensure_state(cx);
    let load = cx.update_global::<State, _>(|s, _| {
        let Some(ed) = &mut s.editor else { return false };
        if ed.gd.space == next { return false; }
        ed.gd.space = next; ed.gd.link_status = None; s.gdrive_browser = None; s._browser_sub = None;
        if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend {
            c.use_app_data = next == GoogleDriveSpace::AppData;
            match next {
                GoogleDriveSpace::MyDrive | GoogleDriveSpace::AppData => clear_gdrive_location(c, true),
                GoogleDriveSpace::SharedDrive if c.drive_id.trim().is_empty() => clear_gdrive_location(c, false),
                GoogleDriveSpace::SharedDrive => {}
            }
        }
        ed.should_autoload_drives() && !ed.gd.drives_loaded && !ed.gd.drives_loading
    });
    if load { load_gdrive_shared_drives(cx); }
    cx.refresh_windows();
}

fn load_gdrive_shared_drives(cx: &mut App) {
    ensure_state(cx);
    if !cx.global::<State>().editor.as_ref().is_some_and(|ed| ed.oauth_connected) { return }
    let (backend_id, client) = match make_editor_gdrive_client(cx) {
        Ok(v) => v,
        Err(e) => return update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.gd.drives_loading = false; ed.gd.drives_error = Some(e); }),
    };
    let seq = cx.update_global::<State, _>(|s, _| {
        let Some(ed) = &mut s.editor else { return 0 };
        ed.gd.drives_gen = ed.gd.drives_gen.wrapping_add(1);
        ed.gd.drives_loading = true; ed.gd.drives_error = None;
        ed.gd.drives_gen
    });
    cx.refresh_windows();
    spawn_bg(cx, move || client.list_shared_drives(), move |res, cx| {
        update_state(cx, |s| {
            let Some(ed) = &mut s.editor else { return };
            if ed.profile.id != backend_id || ed.gd.drives_gen != seq { return }
            ed.gd.drives_loading = false;
            match res {
                Ok(drives) => {
                    if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend && !c.drive_id.trim().is_empty()
                        && let Some(m) = drives.iter().find(|d| d.id == c.drive_id && !d.name.is_empty())
                    { c.drive_name = m.name.clone(); }
                    ed.gd.drives = drives; ed.gd.drives_loaded = true; ed.gd.drives_error = None;
                }
                Err(e) => ed.gd.drives_error = Some(e),
            }
        });
    });
}

fn resolve_gdrive_target_link(cx: &mut App) {
    ensure_state(cx);
    let (raw, connected, busy) = {
        let Some(ed) = &cx.global::<State>().editor else { return };
        (ed.oauth_fields().and_then(|(_, _, l, _)| l).map(|f| read_trim(f, cx)).unwrap_or_default(), ed.oauth_connected, ed.gd.link_busy)
    };
    if busy { return }
    let set_err = |msg: String, cx: &mut App| update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.gd.link_status = Some(Feedback::Err(msg)); });
    if !connected { return set_err(tr("请先在上方连接 Google 账号", "Connect your Google account above first").to_string(), cx); }
    if raw.is_empty() { return set_err(tr("请先粘贴共享盘或文件夹链接 / ID", "Paste a Shared Drive or folder link / ID first").to_string(), cx); }
    if gdrive::parse_drive_id_or_url(&raw).is_none() {
        return set_err(tr("无法识别此链接或 ID，请粘贴 Google Drive 文件夹或共享盘链接", "Could not recognize this link or ID. Paste a Google Drive folder or Shared Drive URL.").to_string(), cx);
    }
    let (backend_id, client) = match make_editor_gdrive_client(cx) { Ok(v) => v, Err(e) => return set_err(e, cx) };
    update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.gd.link_busy = true; ed.gd.link_status = None; });
    spawn_bg(cx, move || client.inspect_target(&raw), move |res, cx| {
        let clear = cx.update_global::<State, _>(|s, _| {
            let Some(ed) = &mut s.editor else { return None };
            if ed.profile.id != backend_id { return None; }
            ed.gd.link_busy = false;
            match res {
                Ok(info) => {
                    let msg = match info.kind {
                        DriveTargetKind::SharedDrive => {
                            ed.gd.space = GoogleDriveSpace::SharedDrive;
                            ed.gd.upsert_drive(info.id.clone(), info.name.clone());
                            if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend {
                                c.use_app_data = false; (c.drive_id, c.drive_name) = (info.id.clone(), info.name.clone());
                                clear_gdrive_location(c, false); c.remote_path.clear();
                            }
                            crate::localized_format!("已定位共享盘：{}", "Resolved Shared Drive: {}", info.name)
                        }
                        DriveTargetKind::Folder => {
                            let dname = info.drive_id.as_ref().map(|did| ed.gd.upsert_drive(did.clone(), info.drive_name.clone().unwrap_or_default())).unwrap_or_default();
                            if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend {
                                c.use_app_data = false;
                                if let Some(did) = info.drive_id { ed.gd.space = GoogleDriveSpace::SharedDrive; (c.drive_id, c.drive_name) = (did, dname); }
                                else { ed.gd.space = GoogleDriveSpace::MyDrive; clear_gdrive_location(c, true); }
                                (c.root_folder_id, c.folder_name) = (info.id.clone(), info.name.clone());
                                c.remote_path.clear();
                            }
                            crate::localized_format!("已定位文件夹：{}", "Resolved folder: {}", info.name)
                        }
                    };
                    ed.gd.link_status = Some(Feedback::Ok(msg));
                    ed.oauth_fields().and_then(|(_, _, link, path)| Some((path.clone(), link?.clone())))
                }
                Err(e) => { ed.gd.link_status = Some(Feedback::Err(e)); None }
            }
        });
        if let Some((path_f, link_f)) = clear {
            path_f.update(cx, |tf, cx| tf.set_text("", cx));
            link_f.update(cx, |tf, cx| tf.set_text("", cx));
        }
        cx.refresh_windows();
    });
}

pub fn folder_browser_open(cx: &App) -> bool { cx.try_global::<State>().is_some_and(|s| s.gdrive_browser.is_some()) }

pub fn close_folder_browser(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    if cx.update_global::<State, _>(|s, _| { s._browser_sub = None; s.gdrive_browser.take().is_some() }) { cx.refresh_windows(); }
}

pub fn dismiss_folder_browser_escape(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let changed = cx.update_global::<State, _>(|s, _| {
        let Some(b) = &mut s.gdrive_browser else { return false };
        if b.creating { b.cancel_creating(); s._browser_sub = None; } else { s.gdrive_browser = None; s._browser_sub = None; }
        true
    });
    if changed { cx.refresh_windows(); }
}

fn open_folder_browser(cx: &mut App) {
    ensure_state(cx);
    let init = {
        let Some(ed) = &cx.global::<State>().editor else { return };
        if !ed.oauth_connected || ed.gd.space == GoogleDriveSpace::AppData { return }
        let BackendConfig::GoogleDrive(c) = &ed.profile.backend else { return };
        if ed.gd.space == GoogleDriveSpace::SharedDrive {
            let did = c.drive_id.trim();
            if did.is_empty() { return }
            (ed.profile.id.clone(), Some(did.to_string()), BrowserCrumb { id: did.to_string(), name: non_empty_or(&c.drive_name, tr("共享盘", "Shared Drive")).to_string() })
        } else {
            (ed.profile.id.clone(), None, BrowserCrumb { id: "root".to_string(), name: tr("我的云端硬盘", "My Drive").to_string() })
        }
    };
    cx.update_global::<State, _>(|s, _| {
        s._browser_sub = None;
        s.gdrive_browser = Some(FolderBrowserState { backend_id: init.0, drive_id: init.1, breadcrumbs: vec![init.2], loading: true, ..Default::default() });
    });
    load_browser_folders(cx);
}

fn browser_gdrive_client(backend_id: &str, req_seq: u64, cx: &mut App) -> Option<GoogleDriveClient> {
    match make_editor_gdrive_client(cx) {
        Ok((id, cl)) if id == backend_id => Some(cl),
        Ok(_) => None,
        Err(e) => {
            update_state(cx, |s| if let Some(b) = &mut s.gdrive_browser && b.req_gen == req_seq { b.loading = false; b.error = Some(e); });
            None
        }
    }
}

fn load_browser_folders(cx: &mut App) {
    ensure_state(cx);
    let Some((backend_id, parent_id, drive_id, seq)) = cx.update_global::<State, _>(|s, _| {
        let b = s.gdrive_browser.as_mut()?;
        let pid = b.breadcrumbs.last()?.id.clone();
        b.req_gen = b.req_gen.wrapping_add(1); b.loading = true; b.error = None;
        Some((b.backend_id.clone(), pid, b.drive_id.clone(), b.req_gen))
    }) else { return };
    let Some(client) = browser_gdrive_client(&backend_id, seq, cx) else { return };
    cx.refresh_windows();
    spawn_bg(cx, move || client.list_child_folders(&parent_id, drive_id.as_deref()), move |res, cx| {
        update_state(cx, |s| {
            let Some(b) = &mut s.gdrive_browser else { return };
            if b.backend_id != backend_id || b.req_gen != seq { return }
            b.loading = false;
            match res { Ok(folders) => { b.folders = folders; b.error = None; } Err(e) => b.error = Some(e) }
        });
    });
}

fn browser_move(cx: &mut App, f: impl FnOnce(&mut FolderBrowserState) -> bool) {
    if cx.try_global::<State>().is_none() { return }
    let ok = cx.update_global::<State, _>(|s, _| {
        let Some(b) = &mut s.gdrive_browser else { return false };
        if !f(b) { return false; }
        b.cancel_creating(); s._browser_sub = None; true
    });
    if ok { load_browser_folders(cx); }
}

fn ensure_browser_new_folder_field(cx: &mut Context<Workspace>) {
    if !cx.global::<State>().gdrive_browser.as_ref().is_some_and(|b| b.creating && b.new_folder_field.is_none()) { return }
    let field = make_field(tr("输入新文件夹名称", "Enter new folder name"), "", false, false, cx);
    let sub = App::subscribe(cx, &field, |_, ev: &TextFieldEvent, cx| match ev {
        TextFieldEvent::Changed => cx.refresh_windows(),
        TextFieldEvent::Submit => submit_browser_new_folder(cx),
        _ => {}
    });
    cx.update_global::<State, _>(|s, _| { if let Some(b) = &mut s.gdrive_browser { b.new_folder_field = Some(field); } s._browser_sub = Some(sub); });
}

fn submit_browser_new_folder(cx: &mut App) {
    ensure_state(cx);
    let (backend_id, parent_id, name, req_gen) = {
        let Some(b) = &cx.global::<State>().gdrive_browser else { return };
        if b.creating_busy { return }
        let Some(pid) = b.breadcrumbs.last().map(|c| c.id.clone()) else { return };
        (b.backend_id.clone(), pid, b.new_folder_field.as_ref().map(|f| read_trim(f, cx)).unwrap_or_default(), b.req_gen)
    };
    if name.is_empty() { return update_state(cx, |s| if let Some(b) = &mut s.gdrive_browser { b.error = Some(tr("请输入文件夹名称", "Enter a folder name").to_string()); }); }
    let Some(client) = browser_gdrive_client(&backend_id, req_gen, cx) else { return };
    update_state(cx, |s| if let Some(b) = &mut s.gdrive_browser { b.creating_busy = true; b.error = None; });
    spawn_bg(cx, move || client.create_child_folder(&parent_id, &name), move |res, cx| {
        let entered = cx.update_global::<State, _>(|s, _| {
            let Some(b) = &mut s.gdrive_browser else { return false };
            if b.backend_id != backend_id || b.req_gen != req_gen { return false; }
            b.creating_busy = false;
            match res {
                Ok(folder) => {
                    b.cancel_creating(); s._browser_sub = None;
                    b.breadcrumbs.push(BrowserCrumb { id: folder.id, name: folder.name });
                    b.folders.clear(); b.error = None; true
                }
                Err(e) => { b.error = Some(e); false }
            }
        });
        if entered { load_browser_folders(cx); } else { cx.refresh_windows(); }
    });
}

fn confirm_folder_browser_selection(cx: &mut App) {
    ensure_state(cx);
    let path_field = cx.update_global::<State, _>(|s, _| {
        s._browser_sub = None;
        let browser = s.gdrive_browser.take()?;
        let ed = s.editor.as_mut()?;
        if ed.profile.id != browser.backend_id { return None; }
        let mut clear_path = false;
        if let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend {
            if browser.breadcrumbs.len() <= 1 {
                clear_gdrive_location(c, false);
                if browser.drive_id.is_some() { c.remote_path.clear(); clear_path = true; }
            } else {
                c.root_folder_id = browser.breadcrumbs.last().unwrap().id.clone();
                c.folder_name = browser.breadcrumbs[1..].iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(" / ");
                c.remote_path.clear(); clear_path = true;
            }
            ed.gd.link_status = None; ed.oauth_status = None;
        }
        clear_path.then(|| ed.oauth_fields().map(|(_, _, _, p)| p.clone())).flatten()
    });
    if let Some(f) = path_field { f.update(cx, |tf, cx| tf.set_text("", cx)); }
    cx.refresh_windows();
}

fn ensure_transfer_fields(cx: &mut Context<Workspace>) {
    if cx.global::<State>().transfer.fields.is_some() { return }
    let pass = make_field("可选：用于加密/解密迁移配置包", "", false, true, cx);
    let import = make_field("粘贴 JSON 配置或 ohmynotes://sync-import?… 链接", "", true, false, cx);
    let subs = [&pass, &import].into_iter().map(|e| App::subscribe(cx, e, |_, ev: &TextFieldEvent, cx| if matches!(ev, TextFieldEvent::Changed) { cx.refresh_windows(); })).collect();
    cx.update_global::<State, _>(|s, _| { s.transfer.fields = Some((pass, import)); s.transfer._subs = subs; });
}

fn current_export_selection(cx: &App) -> ExportSelection {
    let s = cx.global::<State>();
    let pass = s.transfer.fields.as_ref().map(|(p, _)| p.read(cx).text.clone()).filter(|p| !p.is_empty());
    let backend_ids: Vec<_> = s.config.profiles.iter().filter(|p| !s.transfer.excluded_backends.contains(&p.id)).map(|p| p.id.clone()).collect();
    ExportSelection {
        include_backends: !backend_ids.is_empty(), backend_ids,
        include_sync_options: s.transfer.include_sync_options, include_encryption_settings: s.transfer.include_encryption_settings,
        include_secrets: s.transfer.include_secrets, include_status_bar: s.transfer.include_status_bar, encrypt_bundle_passphrase: pass,
    }
}

fn run_export(uri_mode: Option<bool>, cx: &mut App) {
    ensure_state(cx);
    let (sel, cfg) = (current_export_selection(cx), cx.global::<State>().config.clone());
    let res = if uri_mode.is_some() { storage_sync::export_partial_uri(&cfg, &secrets(), &sel) } else { storage_sync::export_partial_json(&cfg, &secrets(), &sel) };
    match res {
        Ok(text) => {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            update_state(cx, |s| match uri_mode {
                None => { s.transfer.qr_uri = None; s.transfer.feedback = Some(Feedback::Ok(tr("已复制 JSON 配置到剪贴板", "Copied JSON settings to clipboard").to_string())); }
                Some(false) => { s.transfer.qr_uri = None; s.transfer.feedback = Some(Feedback::Ok(tr("已复制导入链接到剪贴板", "Copied import link to clipboard").to_string())); }
                Some(true) if text.len() <= QR_MAX_BYTES => { s.transfer.qr_uri = Some(text); s.transfer.feedback = Some(Feedback::Ok(tr("已生成二维码并复制导入链接", "QR code ready and import link copied").to_string())); }
                Some(true) => { s.transfer.qr_uri = None; s.transfer.feedback = Some(Feedback::Err(tr("配置内容超出二维码容量，已复制导入链接，请直接粘贴导入", "Payload exceeds QR code capacity; import link copied to clipboard instead").to_string())); }
            });
        }
        Err(e) => update_state(cx, |s| s.transfer.feedback = Some(Feedback::Err(e))),
    }
}

fn preview_import(cx: &mut App) {
    ensure_state(cx);
    let (raw, pass) = {
        let Some((p, i)) = &cx.global::<State>().transfer.fields else { return };
        (i.read(cx).text.clone(), p.read(cx).text.clone())
    };
    match storage_sync::parse_import_payload(&raw, (!pass.is_empty()).then_some(pass.as_str())) {
        Ok(preview) => update_state(cx, |s| { s.transfer.import_preview = Some(preview); s.transfer.feedback = None; }),
        Err(e) => update_state(cx, |s| { s.transfer.import_preview = None; s.transfer.feedback = Some(Feedback::Err(e)); }),
    }
}

fn apply_import_preview(cx: &mut App) {
    ensure_state(cx);
    let Some(preview) = cx.global::<State>().transfer.import_preview.clone() else { return };
    let mut cfg = cx.global::<State>().config.clone();
    match storage_sync::apply_import(&mut cfg, &secrets(), &preview) {
        Ok(rep) => {
            cx.update_global::<State, _>(|s, _| {
                s.config = cfg; s.transfer.import_preview = None;
                s.transfer.feedback = Some(Feedback::Ok(crate::localized_format!("已导入：新增 {} 个、更新 {} 个，保留 {} 项本地凭据", "Imported: {} added, {} updated, {} local secret(s) preserved", rep.added, rep.updated, rep.preserved_secrets)));
            });
            if let Err(e) = persist_config(cx) {
                cx.update_global::<State, _>(|s, _| s.transfer.feedback = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e))));
            }
            sync_global_fields_from_state(cx);
            cx.refresh_windows();
        }
        Err(e) => update_state(cx, |s| s.transfer.feedback = Some(Feedback::Err(e))),
    }
}

fn field_control(id: &'static str, ent: Entity<TextField>, w: f32) -> Field {
    Field::new(id).sized(FieldSize::Sm).w(px(w)).child(div().flex_1().min_w_0().child(ent))
}

fn field_flex(id: &'static str, ent: Entity<TextField>) -> Div {
    div().flex_1().min_w_0().child(Field::new(id).sized(FieldSize::Sm).w_full().child(div().flex_1().min_w_0().child(ent)))
}

fn item_col(gap: f32) -> Div { let g = geo(); div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(gap)) }
fn primary_title(text: &'static str) -> Div { div().text_size(px(settings_primary_px())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(text) }
fn muted_para(text: &'static str) -> Div { div().text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::muted_foreground()).child(crate::ui::ui_para(SharedString::from(text))) }

fn status_line(dot: Hsla, text_color: Hsla, msg: impl Into<SharedString>, gap: f32) -> Div {
    let sec_lh = settings_secondary_lh();
    div().w_full().flex().items_start().gap(px(gap))
        .child(div().h(px(sec_lh)).flex().items_center().child(StatusDot::new().color(dot)))
        .child(div().flex_1().min_w_0().text_size(px(settings_secondary_px())).line_height(px(sec_lh)).text_color(text_color).child(crate::ui::ui_para(msg.into())))
}

fn feedback_line(fb: &Feedback, ok_muted: bool, gap: f32) -> Div {
    match fb {
        Feedback::Ok(m) => status_line(color::success(), if ok_muted { color::muted_foreground() } else { color::foreground() }, m.clone(), gap),
        Feedback::Err(m) => status_line(color::destructive(), color::destructive(), m.clone(), gap),
    }
}

fn text_row(title: &'static str, desc: Option<&'static str>, id: &'static str, ent: Entity<TextField>, w: f32) -> AnyElement {
    row(title, desc.map(Into::into), field_control(id, ent, w)).into_any_element()
}

fn switch_row(title: &'static str, desc: Option<&'static str>, id: &'static str, on: bool, on_click: impl Fn(&mut App) + 'static) -> AnyElement {
    row(title, desc.map(Into::into), switch(id, on).on_click(move |_, _, cx| on_click(cx))).into_any_element()
}

fn check_item(id: impl Into<ElementId>, checked: bool, label: impl IntoElement, on_click: impl Fn(&mut App) + 'static) -> Stateful<Div> {
    div().id(id).flex().items_center().gap(px(6.)).cursor_control().child(Checkbox::new(checked))
        .child(div().text_size(px(settings_secondary_px())).text_color(color::foreground()).child(label))
        .on_click(move |_, _, cx| on_click(cx))
}

fn reauth_btn(id: &'static str, disabled: bool) -> Button {
    Button::primary(id).sized(ButtonSize::Xs).icon("globe").label(tr("重新授权", "Reconnect")).disabled(disabled).on_click(|_, _, cx| start_oauth_connect(cx))
}

fn auto_sync_label(mins: u32) -> &'static str { match mins { 5 => tr("5 分钟", "5 min"), 15 => tr("15 分钟", "15 min"), 30 => tr("30 分钟", "30 min"), 60 => tr("60 分钟", "60 min"), _ => tr("关闭", "Off") } }
fn save_delay_label(secs: u64) -> &'static str { match secs { 3 => tr("3 秒", "3 s"), 5 => tr("5 秒", "5 s"), 10 => tr("10 秒", "10 s"), 30 => tr("30 秒", "30 s"), _ => tr("5 秒", "5 s") } }
fn local_history_keep_label(count: u32) -> &'static str {
    match count {
        1 => tr("1 份", "1"),
        3 => tr("3 份", "3"),
        5 => tr("5 份", "5"),
        10 => tr("10 份", "10"),
        20 => tr("20 份", "20"),
        50 => tr("50 份", "50"),
        _ => tr("10 份", "10"),
    }
}

fn direction_label(d: SyncDirection) -> &'static str {
    match d {
        SyncDirection::Bidirectional => tr("双向同步", "Bidirectional"), SyncDirection::IncrementalPushOnly => tr("仅增量上传", "Push only"),
        SyncDirection::IncrementalPullOnly => tr("仅增量下载", "Pull only"), SyncDirection::IncrementalPushAndDelete => tr("上传并同步删除", "Push + delete"),
        SyncDirection::IncrementalPullAndDelete => tr("下载并同步删除", "Pull + delete"),
    }
}

fn conflict_label(c: ConflictStrategy) -> &'static str {
    match c {
        ConflictStrategy::SmartMerge => tr("智能合并", "Smart merge"), ConflictStrategy::KeepBoth => tr("保留双方副本", "Keep both"),
        ConflictStrategy::KeepNewer => tr("保留较新版本", "Keep newer"), ConflictStrategy::KeepLarger => tr("保留较大文件", "Keep larger"),
        ConflictStrategy::KeepLocal => tr("优先本地", "Keep local"), ConflictStrategy::KeepRemote => tr("优先远端", "Keep remote"),
    }
}

pub fn format_hhmm(secs: u64) -> String { let (_, _, _, h, mi) = fdl_core::time::civil(secs); format!("{h:02}:{mi:02}") }

pub(crate) fn format_sync_time_at(secs: u64, now_secs: u64) -> String {
    let ((y, mo, d, h, mi), (ny, nmo, nd, _, _)) = (fdl_core::time::civil(secs), fdl_core::time::civil(now_secs));
    if (y, mo, d) == (ny, nmo, nd) { format!("{h:02}:{mi:02}") } else { format!("{mo:02}-{d:02} {h:02}:{mi:02}") }
}

fn sync_progress_percent(done: usize, total: usize) -> u8 {
    if total == 0 {
        return 0;
    }
    ((done.min(total) as u64).saturating_mul(100) / (total as u64)).min(100) as u8
}

fn format_sync_progress(done: usize, total: usize) -> String {
    let done = done.min(total);
    let pct = sync_progress_percent(done, total);
    crate::localized_format!("正在同步… {}/{} ({}%)", "Syncing… {}/{} ({}%)", done, total, pct)
}

fn aggregate_sync_progress(busy_backends: &BTreeSet<BackendId>, progress: &BTreeMap<BackendId, (usize, usize)>) -> Option<(usize, usize)> {
    let (mut done, mut total, mut reported) = (0usize, 0usize, 0usize);
    for id in busy_backends {
        if let Some(&(d, t)) = progress.get(id) {
            reported += 1;
            done = done.saturating_add(d.min(t));
            total = total.saturating_add(t);
        }
    }
    if total == 0 || (done >= total && reported < busy_backends.len()) {
        return None;
    }
    Some((done, total))
}

#[allow(clippy::too_many_arguments)]
fn render_profile_row(idx: usize, profile: &SyncProfile, state: Option<&BackendState>, last_outcome: Option<&Result<SyncOutcome, SyncError>>, retained_remote: Option<String>, progress: Option<(usize, usize)>, syncing: bool, cancelling: bool, testing: bool, any_syncing: bool) -> AnyElement {
    let id = profile.id.clone();
    let sub_badge = match &profile.backend {
        BackendConfig::GoogleDrive(c) if c.use_app_data => Some(tr("隐藏应用区", "App Data").to_string()),
        BackendConfig::GoogleDrive(c) if c.is_shared_drive() => Some(if c.drive_name.trim().is_empty() { tr("共享盘", "Shared Drive").to_string() } else { format!("{} · {}", tr("共享盘", "Shared Drive"), c.drive_name.trim()) }),
        _ => None,
    };
    let retained_badge = retained_remote.map(|f| crate::localized_format!("原远端目录：{}", "Remote: {}", f));
    let protect_aborted = matches!(last_outcome, Some(Err(SyncError::ProtectAborted { .. })));
    let (lead, status_text, is_err): (AnyElement, String, bool) = if syncing {
        let label = if cancelling {
            tr("正在取消…", "Cancelling…").to_string()
        } else if let Some((done, total)) = progress && total > 0 {
            format_sync_progress(done, total)
        } else {
            tr("正在同步…", "Syncing…").to_string()
        };
        (Spinner::new(12.).id(("storage-row-spin", idx)).into_any_element(), label, false)
    } else if testing {
        (Spinner::new(12.).id(("storage-test-spin", idx)).into_any_element(), tr("正在测试连接…", "Testing connection…").to_string(), false)
    } else if let Some(Err(SyncError::Cancelled)) = last_outcome {
        (StatusDot::new().color(color::muted_foreground()).into_any_element(), tr("已取消同步", "Sync cancelled").to_string(), false)
    } else if let Some(Err(err)) = last_outcome {
        (StatusDot::new().color(if protect_aborted { color::warning() } else { color::destructive() }).into_any_element(), format_sync_error(err), true)
    } else if let Some(err) = state.and_then(|s| s.last_error.as_ref()) {
        (StatusDot::new().color(color::destructive()).into_any_element(), err.clone(), true)
    } else if let Some(ts) = state.and_then(|s| s.last_success_at) {
        let sum = match last_outcome { Some(Ok(o)) => Some(format_outcome(o)), _ => state.and_then(|s| s.last_summary.as_ref()).map(format_summary) };
        let when = format!("{} ({})", format_hhmm(ts), super::ago(ts.saturating_mul(1000)));
        let msg = sum.map_or_else(|| crate::localized_format!("上次同步 {}", "Last synced {}", when), |sm| crate::localized_format!("上次同步 {} · {}", "Last synced {} · {}", when, sm));
        (StatusDot::new().color(color::success()).into_any_element(), msg, false)
    } else {
        (StatusDot::new().color(color::muted_foreground()).into_any_element(), if profile.enabled { tr("尚未同步", "Not synced yet") } else { tr("已停用", "Disabled") }.to_string(), false)
    };
    let (id_tog, id_sync, id_ovr, id_test, id_edit, id_del) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id);
    let sec_lh = settings_secondary_lh();
    item_col(8.)
        .child(
            div().w_full().flex().items_center().gap(px(10.))
                .child(switch(SharedString::from(format!("storage-en-{idx}")), profile.enabled).when(any_syncing, |d| d.opacity(0.5)).when(!any_syncing, |d| d.on_click(move |_, _, cx| {
                    ensure_state(cx);
                    if cx.global::<State>().busy_sync { return }
                    cx.update_global::<State, _>(|s, _| if let Some(p) = s.config.profile_mut(&id_tog) { p.enabled = !p.enabled; });
                    run_persist(cx, None);
                })))
                .child(
                    div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                        .child(
                            div().w_full().flex().flex_wrap().items_center().gap(px(6.))
                                .child(div().min_w_0().truncate().text_size(px(settings_primary_px())).line_height(px(settings_primary_lh())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(crate::ui::ui_text(display_profile_name(profile))))
                                .child(Badge::new(provider_badge_label(&profile.backend)))
                                .when_some(sub_badge, |d, sb| d.child(Badge::outline(sb)))
                                .when_some(retained_badge, |d, rb| d.child(Badge::outline(rb))),
                        )
                        .child(
                            div().w_full().flex().items_start().gap(px(6.)).text_size(px(settings_secondary_px())).line_height(px(sec_lh))
                                .text_color(if is_err { color::destructive() } else { color::muted_foreground() })
                                .child(div().h(px(sec_lh)).flex().items_center().child(lead))
                                .child(div().flex_1().min_w_0().child(crate::ui::ui_para(SharedString::from(status_text)))),
                        ),
                )
                .child(
                    div().flex_none().flex().items_center().gap(px(6.))
                        .child(Button::outline(("storage-sync-one", idx)).sized(ButtonSize::Xs).label(tr("同步", "Sync")).disabled(any_syncing || testing).on_click(move |_, w, cx| sync_single_now(&id_sync, false, w, cx)))
                        .child(Button::outline(("storage-test-one", idx)).sized(ButtonSize::Xs).label(tr("测试", "Test")).disabled(any_syncing || testing).on_click(move |_, _, cx| {
                            ensure_state(cx);
                            if cx.global::<State>().busy_test.is_none() && let Some(p) = cx.global::<State>().config.profile(&id_test).cloned() { run_profile_test(p, None, false, cx); }
                        }))
                        .child(Button::ghost(("storage-edit-one", idx)).sized(ButtonSize::Xs).icon("pen-line").disabled(any_syncing).on_click(move |_, _, cx| open_edit_editor(&id_edit, cx)))
                        .child(Button::ghost(("storage-del-one", idx)).sized(ButtonSize::Xs).icon("bin").disabled(any_syncing).on_click(move |_, _, cx| delete_profile(&id_del, cx))),
                ),
        )
        .when(protect_aborted, |d| d.child(div().w_full().pl(px(42.)).flex().items_center().gap(px(8.)).child(
            Button::outline(("storage-override-protect", idx)).sized(ButtonSize::Xs).label(tr("确认并执行本次同步", "Override Once & Sync")).disabled(any_syncing).on_click(move |_, w, cx| sync_single_now(&id_ovr, true, w, cx)),
        )))
        .into_any_element()
}

fn render_editor(cx: &mut Context<Workspace>) -> Option<Div> {
    cx.global::<State>().editor.as_ref()?;
    ensure_editor_fields(cx);
    let (is_new, profile, connected, scope, busy, status, show_manual, gd, testing, fields) = {
        let s = cx.global::<State>();
        let ed = s.editor.as_ref()?;
        (ed.is_new, ed.profile.clone(), ed.oauth_connected, ed.oauth_token_scope.clone(), ed.oauth_busy, ed.oauth_status.clone(), ed.show_manual_oauth, ed.gd.clone(), s.busy_test.as_deref() == Some(ed.profile.id.as_str()), ed.fields.clone()?)
    };

    let mut conn_rows: Vec<AnyElement> = vec![
        text_row(tr("后端名称", "Backend name"), Some(tr("用于区分多个同时启用的同步目标。", "Label used to distinguish simultaneous sync backends.")), "ed-name", fields.name, 260.),
        switch_row(tr("启用此后端", "Enable backend"), None, "ed-enabled", profile.enabled, |cx| update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.profile.enabled = !ed.profile.enabled; })),
    ];
    let specs = provider_field_specs(&profile.backend);
    for (spec, ent) in specs.iter().zip(&fields.entries) {
        if spec.render_inline {
            conn_rows.push(text_row(tr(spec.title.0, spec.title.1), spec.desc.map(|(zh, en)| tr(zh, en)), spec.id, ent.clone(), spec.width));
        }
    }
    match &profile.backend {
        BackendConfig::S3(c) => conn_rows.push(switch_row(tr("路径风格 URL", "Path-style URLs"), None, "ed-s3-ps", c.path_style, |cx| update_state(cx, |s| if let Some(ed) = &mut s.editor && let BackendConfig::S3(c) = &mut ed.profile.backend { c.path_style = !c.path_style; }))),
        BackendConfig::WebDav(_) => {}
        BackendConfig::GoogleDrive(c) => {
            if let (Some(oauth), Some(path_ent)) = (&fields.oauth, specs.iter().position(|s| s.id == "ed-oauth-path").and_then(|i| fields.entries.get(i)))
                && let Some(gd_link) = &oauth.gd_link
            {
                conn_rows.extend(render_gdrive_editor_rows(c, &gd, connected, &scope, busy, show_manual, path_ent.clone(), oauth.code.clone(), oauth.token.clone(), gd_link.clone()));
            }
        }
        BackendConfig::OneDrive(c) => {
            conn_rows.push(switch_row(tr("使用应用专用目录 (AppFolder)", "Use AppFolder"), Some(tr("开启后仅申请应用专用目录权限，隔离性更强。", "Restricts access to the dedicated OneDrive AppFolder.")), "ed-od-appfolder", c.use_app_folder, |cx| update_state(cx, |s| if let Some(ed) = &mut s.editor && let BackendConfig::OneDrive(c) = &mut ed.profile.backend { c.use_app_folder = !c.use_app_folder; })));
            if let Some(oauth) = &fields.oauth {
                conn_rows.push(render_oauth_controls(connected, busy, &c.account_email, show_manual, oauth.code.clone(), oauth.token.clone()));
            }
        }
        BackendConfig::Dropbox(c) => {
            if let Some(oauth) = &fields.oauth {
                conn_rows.push(render_oauth_controls(connected, busy, &c.account_email, show_manual, oauth.code.clone(), oauth.token.clone()));
            }
        }
    }

    conn_rows.push(
        item_col(10.)
            .when_some(status, |d, fb| d.child(feedback_line(&fb, false, 8.)))
            .child(
                div().flex().flex_wrap().items_center().gap(px(8.))
                    .child(Button::primary("ed-save").sized(ButtonSize::Sm).label(tr("保存后端", "Save Backend")).disabled(busy).on_click(|_, _, cx| save_editor(cx)))
                    .child(
                        Button::outline("ed-test").sized(ButtonSize::Sm).label(if testing { tr("正在测试…", "Testing…") } else { tr("测试连接", "Test Connection") }).disabled(busy || testing)
                            .on_click(|_, _, cx| {
                                sync_editor_fields_to_draft(cx);
                                match cx.global::<State>().editor.as_ref().map(|ed| validate_editor_gdrive_space(ed).map(|()| (ed.profile.clone(), ed.oauth_client_secret.clone()))) {
                                    Some(Ok((p, cs))) => run_profile_test(p, Some(cs), true, cx),
                                    Some(Err(e)) => set_editor_err(e, cx),
                                    None => {}
                                }
                            }),
                    )
                    .child(Button::ghost("ed-cancel").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(|_, _, cx| close_editor(cx)))
                    .when(testing || busy, |d| d.child(Spinner::new(14.).id("ed-busy-spin"))),
            )
            .into_any_element(),
    );
    let title = if is_new { tr("添加存储后端", "Add storage backend") } else { tr("编辑存储后端", "Edit storage backend") };
    Some(group("sync-storage-editor", Some(title), conn_rows))
}

fn render_global_settings(cx: &mut Context<Workspace>) -> Div {
    ensure_global_fields(cx);
    let g = geo();
    let (settings, pw, saved_pw, pw_fb, (f_pw, f_pct)) = {
        let s = cx.global::<State>();
        (s.config.settings.clone(), s.global_passphrase.clone(), s.saved_passphrase.clone(), s.passphrase_feedback.clone(), s.global_fields.clone().unwrap())
    };
    let dir_btns = div().flex().flex_wrap().gap(px(6.)).children(
        [SyncDirection::Bidirectional, SyncDirection::IncrementalPushOnly, SyncDirection::IncrementalPullOnly, SyncDirection::IncrementalPushAndDelete, SyncDirection::IncrementalPullAndDelete]
            .into_iter().enumerate().map(|(i, d)| Button::outline(("gl-dir", i)).sized(ButtonSize::Xs).label(direction_label(d)).selected(settings.direction == d).on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.direction = d))),
    );
    let conf_btns = div().flex().flex_wrap().gap(px(6.)).children(
        [ConflictStrategy::SmartMerge, ConflictStrategy::KeepBoth, ConflictStrategy::KeepNewer, ConflictStrategy::KeepLarger, ConflictStrategy::KeepLocal, ConflictStrategy::KeepRemote]
            .into_iter().enumerate().map(|(i, c)| Button::outline(("gl-conflict", i)).sized(ButtonSize::Xs).label(conflict_label(c)).selected(settings.conflict == c).on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.conflict = c))),
    );
    let protect_ctl = div().flex().flex_wrap().items_center().gap(px(6.))
        .children(PROTECT_PRESETS.into_iter().enumerate().map(|(i, pct)| {
            Button::outline(("gl-protect-preset", i)).sized(ButtonSize::Xs).label(format!("{pct}%")).selected(settings.protect_modify_percentage == pct).on_click(move |_, _, cx| {
                update_global_settings(cx, |gs| gs.protect_modify_percentage = pct);
                if let Some((_, pf)) = cx.global::<State>().global_fields.clone() { pf.update(cx, |tf, cx| tf.set_text(&pct.to_string(), cx)); }
            })
        }))
        .child(field_control("gl-protect-pct", f_pct, 64.));
    let enc_seg = Segmented::new().named("gl-enc-mode").children([
        Segment::new("gl-enc-none", tr("不加密", "None")).selected(settings.encryption.mode == EncryptionMode::None).on_click(|_, _, cx| update_global_settings(cx, |gs| gs.encryption.mode = EncryptionMode::None)),
        Segment::new("gl-enc-e2ee", tr("端到端加密", "E2EE (XChaCha20)")).selected(settings.encryption.mode == EncryptionMode::OmnE2ee).on_click(|_, _, cx| update_global_settings(cx, |gs| gs.encryption.mode = EncryptionMode::OmnE2ee)),
    ]);
    let save_delay_seg = Segmented::new().named("gl-save-delay").children(SAVE_DELAY_SECS.into_iter().enumerate().map(|(i, s)| {
        Segment::new(("gl-save-del", i), save_delay_label(s)).selected(settings.sync_on_save_delay_secs == s).on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.sync_on_save_delay_secs = s))
    }));
    let auto_seg = Segmented::new().named("gl-auto-sync").children(AUTO_SYNC_MINS.into_iter().enumerate().map(|(i, m)| {
        Segment::new(("gl-auto", i), auto_sync_label(m)).selected(settings.auto_sync_mins == m).on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.auto_sync_mins = m))
    }));

    let mut rows: Vec<AnyElement> = vec![
        item_col(8.).child(primary_title(tr("同步方向", "Sync direction"))).child(dir_btns).into_any_element(),
        item_col(8.).child(primary_title(tr("冲突处理策略", "Conflict resolution"))).child(conf_btns).into_any_element(),
        row(tr("大范围变更保护阈值 (%)", "Protect modify percentage (%)"), Some(tr("单次同步修改或删除比例达到阈值时自动中止（1–100%，默认 50%），防止误删扩散。", "Aborts sync when deletions or overwrites reach this percentage (1–100%, default 50%).").into()), protect_ctl).into_any_element(),
        switch_row(tr("使用准确的文件修改时间", "Accurate file modification time"), Some(tr("上传与下载时保留精确的毫秒级修改时间，提高「保留较新版本」判断准确度。", "Preserves exact file mtime on upload and download for accurate newer-wins comparisons.")), "gl-accurate-mtime", settings.accurate_mtime, |cx| update_global_settings(cx, |gs| gs.accurate_mtime = !gs.accurate_mtime)),
        row(tr("远端加密方式", "Encryption"), Some(tr("客户端使用 Argon2id + XChaCha20-Poly1305 加密后再上传，远端无法读取明文。", "Client-side Argon2id + XChaCha20-Poly1305 AEAD encryption before upload.").into()), enc_seg).into_any_element(),
    ];
    if settings.encryption.mode == EncryptionMode::OmnE2ee {
        let pw_ctl = div().flex().items_center().gap(px(6.)).child(field_control("gl-enc-pw", f_pw, 200.))
            .child(Button::outline("gl-enc-pw-save").sized(ButtonSize::Sm).label(tr("保存", "Save")).disabled(pw.trim().is_empty() || (pw == saved_pw && !saved_pw.is_empty())).on_click(|_, _, cx| save_global_passphrase(cx)));
        rows.push(
            div().w_full().flex().flex_col()
                .child(row(tr("加密口令", "Encryption passphrase"), Some(tr("仅保存在系统钥匙串。忘记口令将无法解密远端备份，请妥善保管。", "Stored only in the OS keychain. Keep it safe — lost passphrases cannot be recovered.").into()), pw_ctl))
                .when_some(pw_fb, |d, fb| d.child(div().w_full().px(px(g.item_px)).pb(px(g.item_py)).child(feedback_line(&fb, true, 6.))))
                .into_any_element(),
        );
        rows.push(switch_row(tr("加密文件名与目录路径", "Encrypt filenames and paths"), Some(tr("开启后远端对象路径也会被加密，不暴露笔记标题。", "Also encrypts remote file and folder names so note titles stay private.")), "gl-enc-names", settings.encryption.encrypt_filenames, |cx| update_global_settings(cx, |gs| gs.encryption.encrypt_filenames = !gs.encryption.encrypt_filenames)));
    }
    rows.push(switch_row(tr("保存时自动同步", "Sync on save"), Some(tr("保存文档后合并去抖并自动触发后台同步。", "Debounces saves and syncs automatically in the background.")), "gl-sync-save", settings.sync_on_save, |cx| update_global_settings(cx, |gs| gs.sync_on_save = !gs.sync_on_save)));
    if settings.sync_on_save { rows.push(row(tr("保存后延迟同步", "Sync-on-save delay"), None, save_delay_seg).into_any_element()); }
    rows.push(row(tr("定时自动同步", "Auto-sync interval"), None, auto_seg).into_any_element());
    rows.push(switch_row(
        tr("历史版本优先使用存储后端", "Prioritize storage backend for version history"),
        Some(tr("开启后，历史版本优先上传至存储后端并在查看历史时优先从存储后端读取；上传成功后自动按下方份数裁剪本地旧历史副本。", "Uploads version history to configured storage backends and reads remote history first; trims older local copies to the retention count below after upload succeeds.")),
        "gl-prefer-remote-history",
        settings.prefer_remote_history,
        |cx| update_global_settings(cx, |gs| {
            gs.prefer_remote_history = !gs.prefer_remote_history;
            if gs.prefer_remote_history && gs.local_history_keep_count == 0 {
                gs.local_history_keep_count = storage_sync::DEFAULT_LOCAL_HISTORY_KEEP_COUNT;
            }
        }),
    ));
    if settings.prefer_remote_history {
        let keep_seg = Segmented::new().named("gl-local-history-keep").children(
            storage_sync::LOCAL_HISTORY_KEEP_COUNTS.into_iter().enumerate().map(|(i, n)| {
                Segment::new(("gl-hist-keep", i), local_history_keep_label(n))
                    .selected(settings.local_history_keep_count == n)
                    .on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.local_history_keep_count = n))
            }),
        );
        rows.push(
            row(
                tr("本地历史版本保留份数", "Local history copies to keep"),
                Some(tr("网络中断无法连接存储后端时，仍可查看每个文档最近保留的本地历史版本。", "Recent local history copies kept per document for offline viewing if the storage backend is unreachable.").into()),
                keep_seg,
            )
            .into_any_element(),
        );
    }
    rows.push(switch_row(tr("同步 `_` 开头的文件与文件夹", "Sync `_`-prefixed files and folders"), Some(tr("关闭后将跳过名称以下划线开头的笔记与文件夹，且不会删除已排除的项目。", "When off, skips files and folders starting with `_` without deleting excluded items.")), "gl-underscore", settings.sync_underscore_items, |cx| update_global_settings(cx, |gs| gs.sync_underscore_items = !gs.sync_underscore_items)));
    rows.push(switch_row(tr("在文档顶栏显示上次同步时间", "Show last sync time in document header"), Some(tr("在编辑文档时于顶栏路径下方显示同步状态与上次成功同步时间，点击可查看历史记录。", "Shows sync status and last successful sync time below the document breadcrumb; click to view version history.")), "gl-show-status-bar", settings.show_status_bar, |cx| update_global_settings(cx, |gs| gs.show_status_bar = !gs.show_status_bar)));
    group("sync-storage-global-settings", Some(tr("通用同步设置", "Sync settings")), rows)
}

#[allow(clippy::too_many_arguments)]
fn render_gdrive_editor_rows(
    c: &GoogleDriveConfig, gd: &GDriveDraft, connected: bool, token_scope: &str, oauth_busy: bool, show_manual: bool,
    f_path: Entity<TextField>, f_code: Entity<TextField>, f_token: Entity<TextField>, f_link: Entity<TextField>,
) -> Vec<AnyElement> {
    let g = geo();
    let (space, needs_reauth) = (gd.space, gdrive_needs_reauth(gd.space, connected, token_scope));
    let mut rows = vec![render_oauth_controls(connected, oauth_busy, &c.account_email, show_manual, f_code, f_token)];
    if needs_reauth {
        let msg = if space == GoogleDriveSpace::AppData {
            tr("当前授权令牌未包含 appDataFolder 权限，请点击「重新授权」以访问隐藏应用区。", "Current OAuth token does not include appDataFolder scope. Click Reconnect to authorize App Data access.")
        } else {
            tr("当前授权令牌权限不足（旧版 drive.file 或应用区令牌无法访问共享盘与浏览目录），请点击「重新授权」获取完整 Google Drive 权限。", "Current OAuth token lacks full Drive scope (older drive.file or App Data tokens cannot list Shared Drives or browse folders). Click Reconnect to re-authorize.")
        };
        rows.push(item_col(0.).child(Notice::new(msg).action(reauth_btn("ed-gd-reauth-scope", oauth_busy))).into_any_element());
    }

    let space_desc = match space {
        GoogleDriveSpace::MyDrive => tr("同步到「我的云端硬盘」中的指定目录，可配合目录浏览器选择已有文件夹。", "Syncs to a folder in My Drive. Use Browse to pick an existing folder."),
        GoogleDriveSpace::SharedDrive => tr("同步到 Google Workspace 共享盘（Shared Drives），支持选择共享盘及子目录。", "Syncs to a Google Workspace Shared Drive, with optional subfolder selection."),
        GoogleDriveSpace::AppData => tr("开启后数据存放在 Google Drive 隐藏应用空间，不在“我的云端硬盘”显示。", "Stores files in Google Drive’s hidden appDataFolder instead of My Drive."),
    };
    let space_seg = Segmented::new().named("ed-gd-space").children([
        Segment::new("ed-gd-space-my", tr("我的云端硬盘", "My Drive")).selected(space == GoogleDriveSpace::MyDrive).on_click(|_, _, cx| select_gdrive_space(GoogleDriveSpace::MyDrive, cx)),
        Segment::new("ed-gd-space-shared", tr("共享盘", "Shared Drive")).selected(space == GoogleDriveSpace::SharedDrive).on_click(|_, _, cx| select_gdrive_space(GoogleDriveSpace::SharedDrive, cx)),
        Segment::new("ed-gd-space-appdata", tr("隐藏应用区", "App Data")).selected(space == GoogleDriveSpace::AppData).on_click(|_, _, cx| select_gdrive_space(GoogleDriveSpace::AppData, cx)),
    ]);
    rows.push(row(tr("存储空间", "Storage location"), Some(space_desc.into()), space_seg).into_any_element());

    if space == GoogleDriveSpace::SharedDrive {
        let mut picker = item_col(10.).child(
            div().w_full().flex().flex_wrap().items_center().justify_between().gap(px(8.))
                .child(div().flex().items_center().gap(px(8.)).child(primary_title(tr("选择共享盘", "Select Shared Drive"))).when(gd.drives_loaded && !gd.drives.is_empty(), |d| d.child(Badge::outline(gd.drives.len().to_string()))))
                .child(
                    div().flex().items_center().gap(px(6.)).when(gd.drives_loading, |d| d.child(Spinner::new(13.).id("ed-gd-drives-spin")))
                        .child(Button::outline("ed-gd-drives-refresh").sized(ButtonSize::Xs).label(if gd.drives_loading { tr("加载中…", "Loading…") } else { tr("刷新", "Refresh") }).disabled(!connected || gd.drives_loading || needs_reauth).on_click(|_, _, cx| load_gdrive_shared_drives(cx))),
                ),
        );
        let scope_msg = tr("无法读取共享盘列表：当前授权令牌缺少完整的 Google Drive 访问权限。请点击「重新授权」后重试。", "Cannot list Shared Drives: your current OAuth token lacks full Google Drive scope. Reconnect to grant access.");
        if !connected {
            picker = picker.child(muted_para(tr("请先在上方连接 Google 账号，连接后会自动加载可用的共享盘列表。", "Connect your Google account above to automatically load available Shared Drives.")));
        } else if needs_reauth && gd.drives.is_empty() {
            picker = picker.child(muted_para(scope_msg));
        } else if gd.drives_loading && gd.drives.is_empty() {
            picker = picker.child(div().w_full().py(px(12.)).flex().items_center().gap(px(8.)).text_size(px(settings_secondary_px())).text_color(color::muted_foreground()).child(Spinner::new(14.).id("ed-gd-drives-load-spin")).child(tr("正在获取共享盘列表…", "Loading Shared Drives…")));
        } else if let Some(err) = gd.drives_error.as_deref() {
            if gdrive::is_insufficient_scope_error(err) {
                if !needs_reauth { picker = picker.child(Notice::new(scope_msg).action(reauth_btn("ed-gd-err-reauth", oauth_busy))); }
            } else {
                picker = picker.child(status_line(color::destructive(), color::destructive(), err.to_string(), 8.));
            }
        } else if gd.drives.is_empty() {
            picker = picker.child(Notice::new(tr("未找到任何共享盘。请确认当前 Google 账号已加入 Google Workspace 共享盘，或直接在下方粘贴共享盘 / 文件夹链接。", "No Shared Drives found for this account. Make sure your account belongs to a Google Workspace Shared Drive, or paste a direct Shared Drive / folder link below.")));
        } else {
            let sel = c.drive_id.trim();
            picker = picker.child(
                div().id("ed-gd-drives-list").w_full().max_h(px(184.)).overflow_y_scroll().rounded(px(g.field_r)).border_1().border_color(color::border()).bg(color::card()).p(px(4.)).flex().flex_col().gap(px(2.))
                    .children(gd.drives.iter().enumerate().map(|(idx, d)| {
                        let (is_sel, did, dname) = (sel == d.id, d.id.clone(), d.name.clone());
                        div().id(("ed-gd-drive-item", idx)).w_full().px(px(10.)).py(px(7.)).rounded(px(g.menu_row_r)).cursor_control().flex().items_center().gap(px(8.))
                            .when(is_sel, |el| el.bg(color::accent())).when(!is_sel, |el| el.hover(|s| s.bg(color::accent_hover())))
                            .child(icon("server", 14., if is_sel { color::foreground() } else { color::muted_foreground() }))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(settings_primary_px())).font_weight(if is_sel { FontWeight::MEDIUM } else { FontWeight::NORMAL }).text_color(color::foreground()).child(crate::ui::ui_text(non_empty_or(&d.name, &d.id).to_string())))
                            .when(is_sel, |el| el.child(icon("check", 14., color::primary())))
                            .on_click(move |_, _, cx| {
                                ensure_state(cx);
                                let (id, name) = (did.clone(), dname.clone());
                                update_state(cx, |s| {
                                    s.gdrive_browser = None; s._browser_sub = None;
                                    if let Some(ed) = &mut s.editor && let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend {
                                        let changed = c.drive_id != id;
                                        ed.gd.space = GoogleDriveSpace::SharedDrive; c.use_app_data = false; (c.drive_id, c.drive_name) = (id, name);
                                        if changed { clear_gdrive_location(c, false); }
                                        ed.gd.link_status = None; ed.oauth_status = None;
                                    }
                                });
                            })
                    })),
            );
        }
        rows.push(picker.into_any_element());
    }

    if space != GoogleDriveSpace::AppData {
        let can_browse = connected && !needs_reauth && (space == GoogleDriveSpace::MyDrive || !c.drive_id.trim().is_empty());
        let has_folder = !c.root_folder_id.trim().is_empty();
        rows.push(
            item_col(6.)
                .child(muted_para(tr("也可直接粘贴 Google Drive 共享盘或文件夹链接（drive.google.com/drive/folders/…）或原始 ID：", "Or paste a Google Drive Shared Drive / folder link (drive.google.com/drive/folders/…) or raw ID:")))
                .child(
                    div().w_full().flex().items_center().gap(px(8.)).child(field_flex("ed-gd-link-field", f_link))
                        .child(Button::outline("ed-gd-link-apply").sized(ButtonSize::Sm).icon("ft-link").label(if gd.link_busy { tr("解析中…", "Resolving…") } else { tr("解析并应用", "Resolve & Apply") }).disabled(!connected || gd.link_busy || needs_reauth).on_click(|_, _, cx| resolve_gdrive_target_link(cx)))
                        .when(gd.link_busy, |d| d.child(Spinner::new(14.).id("ed-gd-link-spin"))),
                )
                .when_some(gd.link_status.as_ref(), |d, fb| d.child(feedback_line(fb, false, 6.)))
                .into_any_element(),
        );
        if has_folder {
            let ctl = div().flex().flex_wrap().items_center().gap(px(6.))
                .child(Badge::new(non_empty_or(&c.folder_name, &c.root_folder_id).to_string()))
                .child(Button::outline("ed-gd-browse-change").sized(ButtonSize::Xs).icon("folder-open").label(tr("更改目录…", "Change…")).disabled(!can_browse).on_click(|_, _, cx| open_folder_browser(cx)))
                .child(Button::ghost("ed-gd-clear-folder").sized(ButtonSize::Xs).label(tr("清除", "Clear")).on_click(|_, _, cx| update_state(cx, |s| if let Some(ed) = &mut s.editor && let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend { clear_gdrive_location(c, false); })));
            rows.push(row(tr("已选目录", "Selected folder"), Some(tr("直接同步到此云端文件夹；如需嵌套，可在下方填写可选子目录。", "Syncs directly into this folder; optionally add a subfolder path below.").into()), ctl).into_any_element());
        }
        let (path_title, path_desc) = if has_folder {
            (tr("子目录（可选）", "Subfolder (optional)"), tr("留空则直接同步到上方已选目录。", "Leave empty to sync directly into the selected folder above."))
        } else if space == GoogleDriveSpace::SharedDrive {
            (tr("远端目录（可选）", "Remote path (optional)"), tr("留空将直接同步到所选共享盘根目录；也可填写子目录（如 OhMyNotes）或点击「选择目录…」浏览。", "Leave empty to sync directly into the Shared Drive root, enter a subpath (e.g. OhMyNotes), or click Browse…"))
        } else {
            (tr("远端目录", "Remote path"), tr("留空默认同步到 OhMyNotes 目录；已连接时可点击「选择目录…」浏览已有文件夹。", "Defaults to OhMyNotes when empty; click Browse… when connected to choose an existing folder."))
        };
        let path_ctl = div().flex().flex_wrap().items_center().gap(px(6.)).child(field_control("ed-oauth-path", f_path, 220.))
            .when(!has_folder, |d| d.child(Button::outline("ed-gd-browse").sized(ButtonSize::Sm).icon("folder-open").label(tr("选择目录…", "Browse…")).disabled(!can_browse).on_click(|_, _, cx| open_folder_browser(cx))));
        rows.push(row(path_title, Some(path_desc.into()), path_ctl).into_any_element());

        let missing = space == GoogleDriveSpace::SharedDrive && c.drive_id.trim().is_empty();
        rows.push(
            item_col(0.).child(
                div().w_full().px(px(12.)).py(px(8.)).rounded(px(g.field_r)).border_1().border_color(color::border()).bg(color::muted_half()).flex().items_center().gap(px(8.))
                    .child(icon(if space == GoogleDriveSpace::SharedDrive { "server" } else { "folder" }, 14., if missing { color::warning() } else { color::muted_foreground() }))
                    .child(div().flex_none().text_size(px(settings_secondary_px())).text_color(color::muted_foreground()).child(tr("同步目标", "Destination")))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(settings_secondary_px())).font_weight(FontWeight::MEDIUM).text_color(if missing { color::muted_foreground() } else { color::foreground() }).child(crate::ui::ui_text(format_gdrive_target_summary(space, c)))),
            ).into_any_element(),
        );
    }
    rows
}

pub fn render_folder_browser(dialog_focus: &DialogFocus, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    if !folder_browser_open(cx) { return None; }
    ensure_browser_new_folder_field(cx);
    let g = geo();
    let b = cx.global::<State>().gdrive_browser.clone()?;
    let path_label = b.breadcrumbs.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" / ");
    let select_hint = if b.breadcrumbs.len() <= 1 && b.drive_id.is_none() { tr("使用默认目录", "Use Default Root") } else { tr("选择当前目录", "Select Current Folder") };

    let crumb_bar = div().w_full().flex().items_center().justify_between().gap(px(8.))
        .child(
            div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(4.))
                .when(b.breadcrumbs.len() > 1, |d| {
                    let parent = b.breadcrumbs.len().saturating_sub(2);
                    d.child(Button::ghost("gd-br-up").sized(ButtonSize::Xs).icon("arrow-left").on_click(move |_, _, cx| browser_move(cx, |br| { br.breadcrumbs.truncate(parent + 1); true })))
                })
                .children(b.breadcrumbs.iter().enumerate().map(|(i, c)| {
                    let is_last = i + 1 == b.breadcrumbs.len();
                    div().flex().items_center().gap(px(4.)).when(i > 0, |d| d.child(icon("chevron-right", 12., color::muted_foreground())))
                        .child(
                            div().id(("gd-br-crumb", i)).px(px(6.)).py(px(3.)).rounded(px(g.menu_row_r)).text_size(px(settings_secondary_px()))
                                .font_weight(if is_last { FontWeight::MEDIUM } else { FontWeight::NORMAL }).text_color(if is_last { color::foreground() } else { color::muted_foreground() })
                                .when(!is_last, |d| d.cursor_control().hover(|s| s.bg(color::accent_hover()).text_color(color::foreground())).on_click(move |_, _, cx| browser_move(cx, |br| if i + 1 < br.breadcrumbs.len() { br.breadcrumbs.truncate(i + 1); true } else { false })))
                                .child(crate::ui::ui_text(c.name.clone())),
                        )
                })),
        )
        .child(Button::outline("gd-br-refresh").sized(ButtonSize::Xs).label(tr("刷新", "Refresh")).disabled(b.loading).on_click(|_, _, cx| load_browser_folders(cx)));

    let list_body = div().id("gd-br-list").w_full().h(px(260.)).overflow_y_scroll().rounded(px(g.field_r)).border_1().border_color(color::border()).bg(color::card()).p(px(6.)).flex().flex_col().gap(px(2.))
        .when(b.loading, |d| d.child(div().w_full().h_full().flex().items_center().justify_center().gap(px(8.)).text_size(px(settings_secondary_px())).text_color(color::muted_foreground()).child(Spinner::new(14.).id("gd-br-spin")).child(tr("正在加载文件夹…", "Loading folders…"))))
        .when(!b.loading && b.error.is_some(), |d| {
            let err = b.error.clone().unwrap_or_default();
            if gdrive::is_insufficient_scope_error(&err) {
                d.child(div().p(px(8.)).child(
                    Notice::new(tr("无法浏览云端目录：当前授权令牌缺少完整的 Google Drive 权限，请关闭窗口后重新授权。", "Cannot browse folders: current OAuth token lacks full Drive scope. Close and reconnect to re-authorize."))
                        .action(Button::primary("gd-br-reauth").sized(ButtonSize::Xs).label(tr("立即重新授权", "Reconnect Now")).on_click(|_, _, cx| { close_folder_browser(cx); start_oauth_connect(cx); })),
                ))
            } else {
                d.child(div().w_full().p(px(10.)).flex().flex_col().gap(px(8.))
                    .child(div().text_size(px(settings_secondary_px())).line_height(px(settings_secondary_lh())).text_color(color::destructive()).child(crate::ui::ui_para(SharedString::from(err))))
                    .child(div().child(Button::outline("gd-br-retry").sized(ButtonSize::Xs).label(tr("重试", "Retry")).on_click(|_, _, cx| load_browser_folders(cx)))))
            }
        })
        .when(!b.loading && b.error.is_none() && b.folders.is_empty(), |d| d.child(
            div().w_full().h_full().flex().flex_col().items_center().justify_center().gap(px(6.)).px(px(16.))
                .child(icon("folder", 22., color::muted_foreground()))
                .child(div().text_size(px(settings_primary_px())).text_color(color::muted_foreground()).child(tr("此目录下没有子文件夹", "No subfolders in this folder")))
                .child(div().text_size(px(settings_secondary_px())).text_color(color::muted_foreground()).child(tr("可直接选择当前目录，或点击下方「新建文件夹」。", "Select this folder now or create a new subfolder below."))),
        ))
        .when(!b.loading && b.error.is_none() && !b.folders.is_empty(), |d| d.children(b.folders.into_iter().enumerate().map(|(i, f)| {
            let (fid, fname) = (f.id.clone(), f.name.clone());
            div().id(("gd-br-item", i)).w_full().px(px(10.)).py(px(8.)).rounded(px(g.menu_row_r)).cursor_control().flex().items_center().gap(px(8.)).hover(|s| s.bg(color::accent_hover()))
                .child(icon("folder", 15., color::muted_foreground()))
                .child(div().flex_1().min_w_0().truncate().text_size(px(settings_primary_px())).text_color(color::foreground()).child(crate::ui::ui_text(f.name)))
                .child(icon("chevron-right", 13., color::muted_foreground()))
                .on_click(move |_, _, cx| { let (id, name) = (fid.clone(), fname.clone()); browser_move(cx, |br| { br.breadcrumbs.push(BrowserCrumb { id, name }); true }); })
        })));

    let new_bar = b.creating.then(|| {
        div().w_full().flex().items_center().gap(px(8.)).when_some(b.new_folder_field, |d, f| d.child(field_flex("gd-br-new-input", f)))
            .child(Button::primary("gd-br-new-ok").sized(ButtonSize::Sm).label(if b.creating_busy { tr("创建中…", "Creating…") } else { tr("创建", "Create") }).disabled(b.creating_busy).on_click(|_, _, cx| submit_browser_new_folder(cx)))
            .child(Button::ghost("gd-br-new-cancel").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).disabled(b.creating_busy).on_click(|_, _, cx| update_state(cx, |s| { s._browser_sub = None; if let Some(br) = &mut s.gdrive_browser { br.cancel_creating(); } })))
            .when(b.creating_busy, |d| d.child(Spinner::new(14.).id("gd-br-new-spin")))
    });

    let footer = div().w_full().flex().flex_wrap().items_center().justify_between().gap(px(8.))
        .child(Button::outline("gd-br-new-btn").sized(ButtonSize::Sm).icon("folder-plus").label(tr("新建文件夹", "New Folder")).disabled(b.loading || b.creating || b.creating_busy).on_click(|_, _, cx| update_state(cx, |s| if let Some(br) = &mut s.gdrive_browser { br.creating = true; br.error = None; })))
        .child(
            div().flex().items_center().gap(px(8.))
                .child(Button::outline("gd-br-cancel").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(|_, _, cx| close_folder_browser(cx)))
                .child(Button::primary("gd-br-select").sized(ButtonSize::Sm).label(select_hint).autofocus().disabled(b.loading || b.creating_busy).on_click(|_, _, cx| confirm_folder_browser_selection(cx))),
        );

    let dialog = Dialog::new("gdrive-folder-browser")
        .keys(dialog_focus, |_, cx| dismiss_folder_browser_escape(cx), None::<fn(&mut Window, &mut App)>).w(px(540.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .closable(|_, _, cx| close_folder_browser(cx))
        .title(tr("选择 Google Drive 目录", "Choose Google Drive folder"))
        .description(crate::localized_format!("当前位置：{}", "Current path: {}", path_label))
        .child(div().w_full().flex().flex_col().gap(px(10.)).child(crumb_bar).child(list_body).children(new_bar))
        .footer(footer);

    Some(deferred(scrim().id("gdrive-folder-browser-mask").on_mouse_down(MouseButton::Left, |_, _, cx| { cx.stop_propagation(); close_folder_browser(cx); }).child(dialog)).with_priority(3).into_any_element())
}

fn render_oauth_controls(connected: bool, busy: bool, email: &str, show_manual: bool, f_code: Entity<TextField>, f_token: Entity<TextField>) -> AnyElement {
    let badge = if !connected { Badge::outline(tr("未连接", "Not connected")) }
        else if email.is_empty() { Badge::new(tr("已授权", "Authorized")) }
        else { Badge::new(format!("{} · {email}", tr("已连接", "Connected"))) };
    item_col(10.)
        .child(
            div().w_full().flex().flex_wrap().items_center().justify_between().gap(px(8.))
                .child(div().flex().items_center().gap(px(8.)).child(primary_title(tr("账号授权", "Account authorization"))).child(badge))
                .child(
                    div().flex().flex_wrap().items_center().gap(px(6.))
                        .when(!busy, |d| d.child(Button::primary("ed-oauth-connect").sized(ButtonSize::Xs).icon("globe").label(if connected { tr("重新授权", "Reconnect") } else { tr("在浏览器中连接", "Connect in Browser") }).on_click(|_, _, cx| start_oauth_connect(cx))))
                        .when(busy, |d| d.child(Button::outline("ed-oauth-cancel").sized(ButtonSize::Xs).label(tr("取消授权", "Cancel")).on_click(|_, _, cx| update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.cancel_oauth(); }))))
                        .when(connected && !busy, |d| d.child(Button::outline("ed-oauth-disconnect").sized(ButtonSize::Xs).label(tr("断开", "Disconnect")).on_click(|_, _, cx| disconnect_oauth(cx))))
                        .child(Button::ghost("ed-oauth-manual-toggle").sized(ButtonSize::Xs).label(if show_manual { tr("收起手动方式", "Hide Manual") } else { tr("手动授权 / 令牌", "Manual Code / Token") }).on_click(|_, _, cx| update_state(cx, |s| if let Some(ed) = &mut s.editor { ed.show_manual_oauth = !ed.show_manual_oauth; }))),
                ),
        )
        .when(show_manual, |d| d.child(
            div().w_full().flex().flex_col().gap(px(8.))
                .child(div().flex().flex_wrap().items_center().gap(px(6.)).child(Button::outline("ed-oauth-manual-open").sized(ButtonSize::Xs).label(tr("打开手动授权链接", "Open Manual Auth URL")).on_click(|_, _, cx| start_manual_oauth_url(cx))).child(field_control("ed-oauth-code", f_code, 200.)).child(Button::outline("ed-oauth-exchange").sized(ButtonSize::Xs).label(tr("兑换授权码", "Exchange Code")).disabled(busy).on_click(|_, _, cx| exchange_manual_oauth_code(cx))))
                .child(div().flex().flex_wrap().items_center().gap(px(6.)).child(field_control("ed-oauth-tok", f_token, 260.)).child(Button::outline("ed-oauth-save-rt").sized(ButtonSize::Xs).label(tr("保存为 Refresh Token", "Save Refresh Token")).on_click(|_, _, cx| save_manual_oauth_token(true, cx))).child(Button::outline("ed-oauth-save-at").sized(ButtonSize::Xs).label(tr("保存为 Access Token", "Save Access Token")).on_click(|_, _, cx| save_manual_oauth_token(false, cx)))),
        ))
        .into_any_element()
}

fn render_transfer(cx: &mut Context<Workspace>) -> Div {
    let open = cx.global::<State>().transfer.open;
    let header_row = row(
        tr("导入与导出部分同步设置", "Import & export partial sync settings"),
        Some(tr("按需导出选定后端与选项为 JSON、链接或二维码；默认自动脱敏，且永不导出 OAuth 令牌。", "Export selected backends and options as JSON, URI, or QR code. Secrets are redacted by default and OAuth tokens are never exported.").into()),
        Button::outline("storage-transfer-toggle").sized(ButtonSize::Sm).label(if open { tr("收起", "Hide") } else { tr("展开…", "Open…") }).on_click(|_, _, cx| update_state(cx, |s| s.transfer.open = !s.transfer.open)),
    ).into_any_element();
    if !open { return group("sync-storage-transfer", Some(tr("配置迁移", "Settings transfer")), vec![header_row]); }
    ensure_transfer_fields(cx);
    let (profiles, excluded, inc_opts, inc_enc, inc_sec, inc_sb, qr_uri, preview, feedback, (f_pass, f_import)) = {
        let s = cx.global::<State>();
        let t = &s.transfer;
        (s.config.profiles.clone(), t.excluded_backends.clone(), t.include_sync_options, t.include_encryption_settings, t.include_secrets, t.include_status_bar, t.qr_uri.clone(), t.import_preview.clone(), t.feedback.clone(), t.fields.clone().unwrap())
    };
    let mut rows = vec![header_row];
    if !profiles.is_empty() {
        let checks = div().w_full().flex().flex_wrap().gap(px(10.)).children(profiles.iter().enumerate().map(|(i, p)| {
            let pid = p.id.clone();
            check_item(("tr-bk", i), !excluded.contains(&p.id), display_profile_name(p), move |cx| {
                let id = pid.clone();
                update_state(cx, |s| if !s.transfer.excluded_backends.remove(&id) { s.transfer.excluded_backends.insert(id); });
            })
        }));
        rows.push(item_col(8.).child(primary_title(tr("选择要导出的后端", "Select backends to export"))).child(checks).into_any_element());
    }
    let opt = |id: &'static str, label: &'static str, on: bool, f: fn(&mut TransferState)| check_item(id, on, label, move |cx| update_state(cx, |s| f(&mut s.transfer)));
    rows.push(
        item_col(8.)
            .child(div().flex().flex_wrap().gap(px(12.))
                .child(opt("tr-opt-sync", tr("同步选项", "Sync options"), inc_opts, |t| t.include_sync_options = !t.include_sync_options))
                .child(opt("tr-opt-enc", tr("加密设置", "Encryption settings"), inc_enc, |t| t.include_encryption_settings = !t.include_encryption_settings))
                .child(opt("tr-opt-sb", tr("顶栏同步状态显示", "Header sync status"), inc_sb, |t| t.include_status_bar = !t.include_status_bar))
                .child(opt("tr-opt-sec", tr("包含密钥与密码", "Include credentials"), inc_sec, |t| t.include_secrets = !t.include_secrets)))
            .when(inc_sec, |d| d.child(Notice::new(tr("警告：导出内容将包含 S3/WebDAV 凭据及加密口令（OAuth 令牌永不导出）。建议同时设置下方迁移口令加密保护。", "Warning: Export includes S3/WebDAV secrets and encryption passphrases (OAuth tokens are never exported). Set a transfer passphrase below to encrypt the bundle.")).plain()))
            .into_any_element(),
    );
    rows.push(text_row(tr("迁移包口令（可选）", "Transfer passphrase (optional)"), Some(tr("设置后将用 XChaCha20-Poly1305 加密导出结果；导入加密包时也在此输入口令。", "Encrypts exported JSON/URI with XChaCha20-Poly1305; also used to decrypt imported bundles.")), "tr-bundle-pass", f_pass, 240.));
    rows.push(
        item_col(10.)
            .child(div().flex().flex_wrap().items_center().gap(px(8.))
                .child(Button::outline("tr-export-json").sized(ButtonSize::Sm).icon("copy").label(tr("复制 JSON", "Copy JSON")).on_click(|_, _, cx| run_export(None, cx)))
                .child(Button::outline("tr-export-uri").sized(ButtonSize::Sm).icon("share").label(tr("复制导入链接", "Copy Import Link")).on_click(|_, _, cx| run_export(Some(false), cx)))
                .child(Button::outline("tr-export-qr").sized(ButtonSize::Sm).label(tr("显示二维码", "Show QR Code")).on_click(|_, _, cx| run_export(Some(true), cx))))
            .when_some(qr_uri, |d, uri| d.child(div().flex().flex_col().items_start().gap(px(8.)).child(super::e2ee::qr(&uri)).child(Button::ghost("tr-hide-qr").sized(ButtonSize::Xs).label(tr("隐藏二维码", "Hide QR Code")).on_click(|_, _, cx| update_state(cx, |s| s.transfer.qr_uri = None)))))
            .into_any_element(),
    );
    rows.push(
        item_col(8.)
            .child(primary_title(tr("导入配置", "Import settings")))
            .child(div().w_full().flex().items_center().gap(px(8.)).child(field_flex("tr-import-input", f_import)).child(Button::outline("tr-preview").sized(ButtonSize::Sm).label(tr("预览导入", "Preview")).on_click(|_, _, cx| preview_import(cx))))
            .when_some(preview, |d, pv| {
                let names: Vec<_> = pv.profiles.iter().map(|p| format!("{} ({})", if p.name.is_empty() { p.backend.kind_name() } else { p.name.as_str() }, p.backend.kind_name())).collect();
                let target_desc = if names.is_empty() { tr("通用同步设置", "Sync settings").to_string() } else { names.join("、") };
                let yn = |b: bool| if b { tr("是", "Yes") } else { tr("否", "No") };
                let desc = crate::localized_format!("将导入 {} 个后端：{}。含凭据：{} · 已加密：{}。现有同名后端若未包含凭据将自动保留原钥匙串密钥。", "{} backend(s): {}. Includes secrets: {} · Encrypted: {}. Existing keychain secrets are preserved when redacted.", pv.profiles.len(), target_desc, yn(pv.includes_secrets), yn(pv.was_encrypted));
                d.child(Notice::new(desc).title(tr("确认导入配置", "Confirm import"))
                    .action(Button::primary("tr-apply-import").sized(ButtonSize::Sm).label(tr("确认导入", "Apply Import")).on_click(|_, _, cx| apply_import_preview(cx)))
                    .action(Button::ghost("tr-cancel-import").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(|_, _, cx| update_state(cx, |s| s.transfer.import_preview = None))))
            })
            .when_some(feedback, |d, fb| d.child(feedback_line(&fb, false, 8.)))
            .into_any_element(),
    );
    group("sync-storage-transfer", Some(tr("配置迁移", "Settings transfer")), rows)
}

pub fn render_storage_page(cx: &mut Context<Workspace>) -> Div {
    ensure_state(cx);
    let g = geo();
    let (space_id, space_name, dir) = active_space(cx);
    let (config, bindings, states, last_outcomes, busy_sync, busy_backends, sync_progress, sync_cancelling, busy_test, notice) = {
        let s = cx.global::<State>();
        let cancelling = s.sync_cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed));
        (s.config.clone(), s.bindings.clone(), s.states.clone(), s.last_outcomes.clone(), s.busy_sync, s.busy_backends.clone(), s.sync_progress.clone(), cancelling, s.busy_test.clone(), s.notice.clone())
    };
    let enabled_count = config.enabled_profiles().len();
    let vault_mismatch = enabled_count > 0 && !config.matches_vault(&dir);
    let add_btn = |id: &'static str, label: &'static str, make: fn() -> BackendConfig| {
        Button::outline(id).sized(ButtonSize::Xs).icon("plus").label(label).on_click(move |_, _, cx| {
            ensure_state(cx);
            let kind = make();
            open_editor(EditorDraft::new(true, SyncProfile::new(provider_badge_label(&kind), kind), String::new(), false, String::new()), cx);
        })
    };
    let agg_progress = if busy_sync && !sync_cancelling {
        aggregate_sync_progress(&busy_backends, &sync_progress)
            .map(|(done, total)| format!("{done}/{total} ({}%)", sync_progress_percent(done, total)))
    } else {
        None
    };
    let add_bar = div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_wrap().items_center().justify_between().gap(px(8.))
        .child(div().flex().flex_wrap().items_center().gap(px(6.))
            .child(Button::primary("storage-sync-all").sized(ButtonSize::Sm).label(if busy_sync { tr("正在同步…", "Syncing…") } else { tr("全部同步", "Sync All") }).disabled(busy_sync || enabled_count == 0).on_click(|_, w, cx| sync_all_now(w, cx)))
            .when(busy_sync, |d| {
                d.child(Spinner::new(14.).id("storage-sync-all-spin"))
                    .when_some(agg_progress, |d, text| {
                        d.child(div().text_size(px(settings_secondary_px())).text_color(color::muted_foreground()).child(text))
                    })
                    .child(
                        Button::outline("storage-sync-cancel")
                            .sized(ButtonSize::Sm)
                            .label(if sync_cancelling { tr("正在取消…", "Cancelling…") } else { tr("取消", "Cancel") })
                            .disabled(sync_cancelling)
                            .on_click(|_, _, cx| cancel_sync(cx)),
                    )
            }))
        .child(div().flex().flex_wrap().items_center().gap(px(6.))
            .child(add_btn("add-bk-s3", "S3", || BackendConfig::S3(S3Config::default())))
            .child(add_btn("add-bk-dav", "WebDAV", || BackendConfig::WebDav(WebDavConfig::default())))
            .child(add_btn("add-bk-gd", "Google Drive", || BackendConfig::GoogleDrive(GoogleDriveConfig::default())))
            .child(add_btn("add-bk-od", "OneDrive", || BackendConfig::OneDrive(OneDriveConfig::default())))
            .child(add_btn("add-bk-db", "Dropbox", || BackendConfig::Dropbox(DropboxConfig::default()))));

    let mut list_rows = vec![add_bar.into_any_element()];
    if config.profiles.is_empty() {
        list_rows.push(item_col(0.).child(muted_para(tr("尚未添加存储后端。可同时启用 S3、WebDAV、Google Drive、OneDrive 与 Dropbox 多个后端同步同一文档库，并可与下方自建 Cloudflare 同步并存。", "No storage backends configured yet. Enable multiple S3, WebDAV, Google Drive, OneDrive, and Dropbox backends simultaneously alongside self-hosted Cloudflare sync below."))).into_any_element());
    } else {
        for (i, p) in config.profiles.iter().enumerate() {
            let retained = space_id.as_deref().and_then(|sid| bindings.retained_remote_label(sid, &space_name, p));
            list_rows.push(render_profile_row(i, p, states.get(&p.id), last_outcomes.get(&p.id), retained, sync_progress.get(&p.id).copied(), busy_backends.contains(&p.id), sync_cancelling, busy_test.as_deref() == Some(p.id.as_str()), busy_sync));
        }
    }
    let (editor, global_settings, transfer) = (render_editor(cx), render_global_settings(cx), render_transfer(cx));
    div().w_full().flex().flex_col().gap(px(g.section_gap))
        .when(vault_mismatch, |d| d.child(
            Notice::new(tr("当前文档库与已配置的同步目录不同，已暂停自动同步；确认后可更新为当前文档库。", "The active library differs from the configured sync directory. Auto-sync is paused until updated."))
                .action(Button::outline("storage-fix-vault").sized(ButtonSize::Sm).label(tr("更新为当前文档库", "Use Current Library")).on_click(|_, _, cx| {
                    ensure_state(cx);
                    let dir = library_dir(cx);
                    cx.update_global::<State, _>(|s, _| s.config.vault_path = dir.display().to_string());
                    run_persist(cx, Some(tr("已更新同步目录为当前文档库", "Updated sync directory to the active library")));
                })),
        ))
        .when_some(notice, |d, fb| {
            let (Feedback::Ok(text) | Feedback::Err(text)) = fb;
            d.child(Notice::new(text).action(Button::ghost("storage-dismiss-notice").sized(ButtonSize::Sm).label(tr("知道了", "OK")).on_click(|_, _, cx| update_state(cx, |s| s.notice = None))))
        })
        .child(group("sync-storage-backends", Some(tr("存储后端", "Storage backends")), list_rows))
        .children(editor).child(global_settings).child(transfer)
}

#[cfg(test)]
mod tests {
    use super::{
        aggregate_sync_progress, backoff_secs, build_status_snapshot, due_auto_sync_ids,
        format_gdrive_target_summary, format_hhmm, format_outcome, format_summary,
        format_sync_progress, format_sync_time_at, gdrive_needs_reauth, gdrive_space_from_config,
        has_any_auto_sync, sync_on_save_targets, sync_progress_percent, GoogleDriveSpace,
    };
    use fdl_core::remote::s3::S3Config;
    use fdl_core::remote::storage_sync::{
        BackendConfig, BackendState, GlobalSyncSettings, GoogleDriveConfig, MultiSyncConfig,
        ProtectSide, SyncError, SyncOutcome, SyncProfile, SyncSummary, MULTI_CONFIG_VERSION,
    };
    use fdl_core::remote::webdav::WebDavConfig;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn summary_outcome_status_snapshot_and_time_formatting() {
        assert_eq!(format_summary(&SyncSummary::default()), "Already up to date");
        assert_eq!(format_summary(&SyncSummary { uploaded: 2, downloaded: 1, deleted_local: 0, deleted_remote: 1, conflicts: 1, unchanged: 5 }), "Uploaded 2 · Downloaded 1 · Deleted remotely 1 · Conflicts 1");
        assert_eq!(format_outcome(&SyncOutcome { summary: SyncSummary::default(), merged: 3, skipped: 0, local_mutated: true, remote_mutated: true }), "Merged 3");

        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION, vault_path: String::new(),
            settings: GlobalSyncSettings { show_status_bar: false, ..Default::default() },
            profiles: vec![
                SyncProfile { id: "a".into(), name: "R2".into(), enabled: true, ..Default::default() },
                SyncProfile { id: "b".into(), name: "Drive".into(), enabled: true, backend: BackendConfig::GoogleDrive(Default::default()) },
                SyncProfile { id: "c".into(), name: "Off".into(), enabled: false, ..Default::default() },
            ],
        };
        let states = BTreeMap::from([("a".into(), BackendState { last_success_at: Some(1_700_000_000), ..Default::default() }), ("b".into(), BackendState { last_success_at: Some(1_700_000_500), ..Default::default() })]);
        let outcomes = BTreeMap::from([("b".into(), Err(SyncError::ProtectAborted { side: ProtectSide::Local, affected: 8, total: 10, percent: 80, threshold: 50, deletes: 8, overwrites: 0 }))]);
        assert!(build_status_snapshot(&cfg, &states, &outcomes, &BTreeSet::new()).is_none());
        cfg.settings.show_status_bar = true;
        let snap = build_status_snapshot(&cfg, &states, &outcomes, &BTreeSet::new()).unwrap();
        assert_eq!((snap.enabled_count, snap.latest_success_at, snap.any_error, snap.any_protect_aborted, snap.any_syncing), (2, Some(1_700_000_500), true, true, false));
        let cancelled_outcomes = BTreeMap::from([("b".into(), Err(SyncError::Cancelled))]);
        let snap_cancel = build_status_snapshot(&cfg, &states, &cancelled_outcomes, &BTreeSet::new()).unwrap();
        assert!(!snap_cancel.any_error && !snap_cancel.any_protect_aborted);
        assert_eq!(sync_progress_percent(0, 10), 0);
        assert_eq!(sync_progress_percent(3, 10), 30);
        assert_eq!(sync_progress_percent(12, 10), 100);
        assert_eq!(format_sync_progress(3, 10), "Syncing… 3/10 (30%)");
        let busy = BTreeSet::from(["a".to_string(), "b".to_string()]);
        let prog = BTreeMap::from([("a".to_string(), (3, 10)), ("b".to_string(), (2, 10))]);
        assert_eq!(aggregate_sync_progress(&busy, &prog), Some((5, 20)));
        let partial_done = BTreeMap::from([("a".to_string(), (10, 10))]);
        assert_eq!(aggregate_sync_progress(&busy, &partial_done), None);
        let t = fdl_core::time::local_to_unix(2026, 12, 5, 9, 7) as u64;
        assert_eq!((format_hhmm(t).as_str(), format_sync_time_at(t, fdl_core::time::local_to_unix(2026, 12, 5, 18, 0) as u64).as_str(), format_sync_time_at(t, fdl_core::time::local_to_unix(2026, 12, 6, 8, 0) as u64).as_str()), ("09:07", "09:07", "12-05 09:07"));
    }

    #[test]
    fn scheduling_respects_global_flags_validation_and_per_backend_backoff() {
        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION, vault_path: String::new(),
            settings: GlobalSyncSettings { auto_sync_mins: 5, sync_on_save: true, sync_on_save_delay_secs: 10, ..Default::default() },
            profiles: vec![
                SyncProfile { id: "b1".into(), name: "S3".into(), enabled: true, backend: BackendConfig::S3(S3Config { endpoint: "https://s3.example.com".into(), bucket: "notes".into(), access_key: "ak".into(), secret_key: "sk".into(), ..Default::default() }) },
                SyncProfile { id: "b2".into(), name: "DAV".into(), enabled: true, backend: BackendConfig::WebDav(WebDavConfig { url: "https://dav.example.com/dav".into(), ..Default::default() }) },
                SyncProfile { id: "b3".into(), name: "Off".into(), enabled: false, backend: BackendConfig::WebDav(WebDavConfig { url: "https://off.example.com/dav".into(), ..Default::default() }) },
            ],
        };
        assert!(has_any_auto_sync(&cfg));
        let mut backoff = BTreeMap::new();
        assert_eq!(sync_on_save_targets(&cfg, &backoff, 1000), Some((10, vec!["b1".into(), "b2".into()])));
        backoff.insert("b2".into(), 1000 + backoff_secs(1));
        assert_eq!(sync_on_save_targets(&cfg, &backoff, 1010), Some((10, vec!["b1".into()])));
        let ticks = BTreeMap::from([("b1".into(), 1000), ("b2".into(), 1000)]);
        assert!(due_auto_sync_ids(&cfg, &ticks, &backoff, 1200).is_empty());
        assert_eq!(due_auto_sync_ids(&cfg, &ticks, &backoff, 1300), vec!["b1", "b2"]);
        backoff.insert("b1".into(), 1400);
        assert_eq!(due_auto_sync_ids(&cfg, &ticks, &backoff, 1350), vec!["b2"]);
        cfg.settings.sync_on_save = false;
        cfg.settings.auto_sync_mins = 0;
        assert!(sync_on_save_targets(&cfg, &BTreeMap::new(), 2000).is_none() && !has_any_auto_sync(&cfg) && due_auto_sync_ids(&cfg, &ticks, &BTreeMap::new(), 2000).is_empty());
    }

    #[test]
    fn gdrive_space_summary_and_scope_reauth_cover_all_modes() {
        let def = GoogleDriveConfig::default();
        assert_eq!((gdrive_space_from_config(&def), format_gdrive_target_summary(GoogleDriveSpace::MyDrive, &def).as_str()), (GoogleDriveSpace::MyDrive, "My Drive / OhMyNotes"));
        assert_eq!(format_gdrive_target_summary(GoogleDriveSpace::MyDrive, &GoogleDriveConfig { root_folder_id: "fld-1".into(), folder_name: "Work / Notes".into(), ..Default::default() }), "My Drive / Work / Notes");
        assert_eq!(format_gdrive_target_summary(GoogleDriveSpace::SharedDrive, &def), "Shared Drive · Not selected");
        let sd = GoogleDriveConfig { drive_id: "0AD1".into(), drive_name: "Team Wiki".into(), ..Default::default() };
        assert_eq!((gdrive_space_from_config(&sd), format_gdrive_target_summary(GoogleDriveSpace::SharedDrive, &sd).as_str()), (GoogleDriveSpace::SharedDrive, "Shared Drive · Team Wiki"));
        assert_eq!(format_gdrive_target_summary(GoogleDriveSpace::SharedDrive, &GoogleDriveConfig { remote_path: "OhMyNotes".into(), ..sd }), "Shared Drive · Team Wiki / OhMyNotes");
        let ad = GoogleDriveConfig { use_app_data: true, ..Default::default() };
        assert_eq!((gdrive_space_from_config(&ad), format_gdrive_target_summary(GoogleDriveSpace::AppData, &ad).as_str()), (GoogleDriveSpace::AppData, "App Data (appDataFolder)"));
        assert!(!gdrive_needs_reauth(GoogleDriveSpace::SharedDrive, false, "https://www.googleapis.com/auth/drive.file"));
        assert!(!gdrive_needs_reauth(GoogleDriveSpace::SharedDrive, true, ""));
        assert!(gdrive_needs_reauth(GoogleDriveSpace::SharedDrive, true, "https://www.googleapis.com/auth/drive.file"));
        assert!(!gdrive_needs_reauth(GoogleDriveSpace::SharedDrive, true, "https://www.googleapis.com/auth/drive"));
        assert!(gdrive_needs_reauth(GoogleDriveSpace::AppData, true, "https://www.googleapis.com/auth/drive"));
        assert!(!gdrive_needs_reauth(GoogleDriveSpace::AppData, true, "https://www.googleapis.com/auth/drive.appdata"));
    }

    #[test]
    fn renamed_space_retains_stable_state_key_vault_path_and_remote_folder_binding() {
        use super::SpaceBindings;
        let dir = fdl_core::vfs::TestDir::new("omn-space-bindings");
        let old_dir = dir.join("Notes");
        let renamed_dir = dir.join("Research");
        let other_dir = dir.join("Other");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&renamed_dir).unwrap();
        std::fs::create_dir_all(&other_dir).unwrap();

        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: old_dir.display().to_string(),
            profiles: vec![
                SyncProfile {
                    id: "s3-1".into(),
                    name: "R2".into(),
                    enabled: true,
                    backend: BackendConfig::S3(S3Config { endpoint: "https://r2.example.com".into(), bucket: "vault".into(), ..Default::default() }),
                },
                SyncProfile {
                    id: "dav-1".into(),
                    name: "DAV".into(),
                    enabled: true,
                    backend: BackendConfig::WebDav(WebDavConfig { url: "https://dav.example.com/dav".into(), ..Default::default() }),
                },
            ],
            ..Default::default()
        };

        let mut bindings = SpaceBindings::default();
        let (key_before, _, _) = bindings.reconcile_space(&mut cfg, "sp-alpha123", &old_dir);
        assert!(bindings.sync_profile_bindings("sp-alpha123", "Notes", &old_dir, &cfg.profiles));
        assert_eq!(bindings.effective_remote_folder("sp-alpha123", "Notes", &cfg.profiles[0]), "Notes");
        assert_eq!(bindings.effective_remote_folder("sp-alpha123", "Notes", &cfg.profiles[1]), "Notes");

        let file = dir.join("bindings.json");
        bindings.save_to(&file).unwrap();
        let mut reloaded = SpaceBindings::load_from(&file);

        let (key_after, b_changed, cfg_changed) = reloaded.reconcile_space(&mut cfg, "sp-alpha123", &renamed_dir);
        assert!(b_changed && cfg_changed);
        assert_eq!(key_after, key_before, "state_key must stay stable across local folder rename");
        assert!(cfg.matches_vault(&renamed_dir), "vault_path must follow the renamed space automatically");

        assert_eq!(reloaded.effective_remote_folder("sp-alpha123", "Research", &cfg.profiles[0]), "Notes");
        assert_eq!(reloaded.retained_remote_label("sp-alpha123", "Research", &cfg.profiles[0]).as_deref(), Some("Notes"));
        let mut run_cfg = cfg.clone();
        reloaded.apply_to_run_config("sp-alpha123", "Research", &mut run_cfg);
        assert!(matches!(&run_cfg.profiles[0].backend, BackendConfig::S3(c) if c.prefix == "Notes/"));
        assert!(matches!(&run_cfg.profiles[1].backend, BackendConfig::WebDav(c) if c.remote_path == "Notes"));

        assert_eq!(reloaded.effective_remote_folder("sp-beta999", "Notes", &cfg.profiles[0]), "Notes-spbeta");

        if let BackendConfig::WebDav(c) = &mut cfg.profiles[1].backend { c.remote_path = "CustomArchive".into(); }
        assert_eq!(reloaded.effective_remote_folder("sp-alpha123", "Research", &cfg.profiles[1]), "CustomArchive");

        if let BackendConfig::S3(c) = &mut cfg.profiles[0].backend { c.bucket = "other-bucket".into(); }
        assert_eq!(reloaded.effective_remote_folder("sp-alpha123", "Research", &cfg.profiles[0]), "Research");
        assert_eq!(reloaded.retained_remote_label("sp-alpha123", "Research", &cfg.profiles[0]), None);
    }
}
