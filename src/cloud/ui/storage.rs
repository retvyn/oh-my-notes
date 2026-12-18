use crate::app::Workspace;
use crate::design::{
    Badge, Button, ButtonSize, Checkbox, Field, FieldSize, Notice, Pointer as _, Segment, Segmented, Spinner, StatusDot, color, geo,
};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{group, row, settings_primary_lh, settings_primary_px, settings_secondary_lh, settings_secondary_px, switch, tr};
use crate::shared_store::{FileTaskGuard, SharedStore};
use fdl_core::remote::dropbox::DropboxClient;
use fdl_core::remote::gdrive::GoogleDriveClient;
use fdl_core::remote::oauth::{self, OAuthAppConfig, OAuthProvider};
use fdl_core::remote::onedrive::OneDriveClient;
use fdl_core::remote::s3::S3Config;
use fdl_core::remote::storage_sync::{
    self, BackendConfig, BackendId, BackendState, ConflictStrategy, DropboxConfig, EncryptionMode, ExportSelection,
    GlobalSyncSettings, GoogleDriveConfig, MultiSyncConfig, MultiSyncReport, OAuthTokenSet, OneDriveConfig,
    SECRET_OAUTH_CLIENT_SECRET, SecretStore, SettingsImportPreview, SyncDirection, SyncError, SyncOutcome, SyncProfile,
    SyncRunOptions, SyncSummary,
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

#[derive(Clone, PartialEq, Eq)]
enum Feedback {
    Ok(String),
    Err(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageStatusSnapshot {
    pub any_syncing: bool,
    pub any_error: bool,
    pub any_protect_aborted: bool,
    pub latest_success_at: Option<u64>,
    pub enabled_count: usize,
    pub first_error: Option<String>,
}

struct GlobalFields {
    enc_passphrase: Entity<TextField>,
    protect_pct: Entity<TextField>,
    _subs: Vec<Subscription>,
}

struct EditorFields {
    name: Entity<TextField>,
    s3_endpoint: Entity<TextField>,
    s3_bucket: Entity<TextField>,
    s3_region: Entity<TextField>,
    s3_prefix: Entity<TextField>,
    s3_access_key: Entity<TextField>,
    s3_secret_key: Entity<TextField>,
    dav_url: Entity<TextField>,
    dav_path: Entity<TextField>,
    dav_user: Entity<TextField>,
    dav_pass: Entity<TextField>,
    oauth_client_id: Entity<TextField>,
    oauth_client_secret: Entity<TextField>,
    oauth_remote_path: Entity<TextField>,
    onedrive_tenant: Entity<TextField>,
    dropbox_port: Entity<TextField>,
    oauth_manual_code: Entity<TextField>,
    oauth_manual_token: Entity<TextField>,
    _subs: Vec<Subscription>,
}

struct EditorDraft {
    is_new: bool,
    profile: SyncProfile,
    oauth_client_secret: String,
    oauth_connected: bool,
    oauth_busy: bool,
    oauth_cancel: Option<Arc<AtomicBool>>,
    oauth_manual_verifier: Option<String>,
    oauth_status: Option<Feedback>,
    show_manual_oauth: bool,
    fields: Option<EditorFields>,
}

struct TransferFields {
    bundle_passphrase: Entity<TextField>,
    import_input: Entity<TextField>,
    _subs: Vec<Subscription>,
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
    fields: Option<TransferFields>,
}

impl Default for TransferState {
    fn default() -> Self {
        Self {
            open: false,
            excluded_backends: BTreeSet::new(),
            include_sync_options: true,
            include_encryption_settings: true,
            include_secrets: false,
            include_status_bar: true,
            qr_uri: None,
            import_preview: None,
            feedback: None,
            fields: None,
        }
    }
}

struct State {
    config: MultiSyncConfig,
    global_passphrase: String,
    saved_passphrase: String,
    global_fields: Option<GlobalFields>,
    passphrase_feedback: Option<Feedback>,
    states: BTreeMap<BackendId, BackendState>,
    last_outcomes: BTreeMap<BackendId, Result<SyncOutcome, SyncError>>,
    busy_sync: bool,
    busy_backends: BTreeSet<BackendId>,
    busy_test: Option<BackendId>,
    notice: Option<Feedback>,
    auto_gen: u64,
    last_auto_tick_at: BTreeMap<BackendId, u64>,
    save_gen: u64,
    pending_resync: bool,
    backoff_until: BTreeMap<BackendId, u64>,
    consecutive_failures: BTreeMap<BackendId, u32>,
    editor: Option<EditorDraft>,
    transfer: TransferState,
}

impl Global for State {}

fn secrets() -> SecretStore {
    SecretStore::system()
}

fn library_dir(cx: &App) -> PathBuf {
    cx.try_global::<SharedStore>()
        .and_then(|s| s.primary_top().map(|p| p.2))
        .unwrap_or_else(crate::store::Store::active_dir)
}

pub fn init(cx: &mut App) {
    let config = if cfg!(test) || crate::selftest::active() {
        MultiSyncConfig::default()
    } else {
        MultiSyncConfig::load()
    };
    let saved_passphrase = if cfg!(test) || crate::selftest::active() {
        String::new()
    } else {
        secrets().get_global_passphrase().ok().flatten().unwrap_or_default()
    };
    let dir = library_dir(cx);
    let states = if cfg!(test) || crate::selftest::active() {
        BTreeMap::new()
    } else {
        let state_root = storage_sync::vault_state_dir(&dir);
        storage_sync::load_all_backend_states(&state_root, &dir, &config)
    };
    cx.set_global(State {
        config,
        global_passphrase: saved_passphrase.clone(),
        saved_passphrase,
        global_fields: None,
        passphrase_feedback: None,
        states,
        last_outcomes: BTreeMap::new(),
        busy_sync: false,
        busy_backends: BTreeSet::new(),
        busy_test: None,
        notice: None,
        auto_gen: 0,
        last_auto_tick_at: BTreeMap::new(),
        save_gen: 0,
        pending_resync: false,
        backoff_until: BTreeMap::new(),
        consecutive_failures: BTreeMap::new(),
        editor: None,
        transfer: TransferState::default(),
    });
    reschedule_auto_sync(cx);
}

fn ensure_state(cx: &mut App) {
    if !cx.has_global::<State>() {
        init(cx);
    }
}

pub fn select_cloudflare(_cx: &mut App) {}

pub fn show_status_bar_enabled(cx: &App) -> bool {
    cx.try_global::<State>().is_none_or(|s| s.config.settings.show_status_bar)
}

fn provider_badge_label(backend: &BackendConfig) -> &'static str {
    match backend {
        BackendConfig::S3(_) => "S3",
        BackendConfig::WebDav(_) => "WebDAV",
        BackendConfig::GoogleDrive(_) => "Google Drive",
        BackendConfig::OneDrive(_) => "OneDrive",
        BackendConfig::Dropbox(_) => "Dropbox",
    }
}

fn display_profile_name(p: &SyncProfile) -> String {
    if p.name.trim().is_empty() {
        provider_badge_label(&p.backend).to_string()
    } else {
        p.name.trim().to_string()
    }
}

fn build_status_snapshot(
    config: &MultiSyncConfig,
    states: &BTreeMap<BackendId, BackendState>,
    last_outcomes: &BTreeMap<BackendId, Result<SyncOutcome, SyncError>>,
    busy_backends: &BTreeSet<BackendId>,
) -> Option<StorageStatusSnapshot> {
    if !config.settings.show_status_bar {
        return None;
    }
    let enabled: Vec<&SyncProfile> = config.enabled_profiles();
    if enabled.is_empty() {
        return None;
    }
    let mut any_syncing = false;
    let mut any_error = false;
    let mut any_protect_aborted = false;
    let mut latest_success_at: Option<u64> = None;
    let mut first_error: Option<String> = None;
    let enabled_count = enabled.len();
    for p in enabled {
        let st = states.get(&p.id);
        let syncing = busy_backends.contains(&p.id);
        let protect_aborted = matches!(last_outcomes.get(&p.id), Some(Err(SyncError::ProtectAborted { .. })));
        let last_error = match last_outcomes.get(&p.id) {
            Some(Err(e)) => Some(format_sync_error(e)),
            Some(Ok(_)) => None,
            None => st.and_then(|s| s.last_error.clone()),
        };
        let last_success_at = st.and_then(|s| s.last_success_at);
        if let Some(ts) = last_success_at {
            latest_success_at = Some(latest_success_at.map_or(ts, |prev| prev.max(ts)));
        }
        any_syncing |= syncing;
        any_error |= last_error.is_some();
        any_protect_aborted |= protect_aborted;
        if first_error.is_none() && let Some(err) = last_error {
            first_error = Some(format!("{} · {err}", display_profile_name(p)));
        }
    }
    Some(StorageStatusSnapshot {
        any_syncing,
        any_error,
        any_protect_aborted,
        latest_success_at,
        enabled_count,
        first_error,
    })
}

pub fn status_snapshot(cx: &App) -> Option<StorageStatusSnapshot> {
    let s = cx.try_global::<State>()?;
    build_status_snapshot(&s.config, &s.states, &s.last_outcomes, &s.busy_backends)
}

fn backoff_secs(failures: u32) -> u64 {
    match failures {
        0 => 0,
        1 => 30,
        2 => 120,
        _ => 300,
    }
}

fn due_auto_sync_ids(
    config: &MultiSyncConfig,
    last_tick: &BTreeMap<BackendId, u64>,
    backoff_until: &BTreeMap<BackendId, u64>,
    now_secs: u64,
) -> Vec<BackendId> {
    if config.settings.auto_sync_mins == 0 {
        return Vec::new();
    }
    let interval = u64::from(config.settings.auto_sync_mins).saturating_mul(60);
    config
        .enabled_profiles()
        .into_iter()
        .filter(|p| {
            if p.validate().is_err() {
                return false;
            }
            if backoff_until.get(&p.id).is_some_and(|&until| now_secs < until) {
                return false;
            }
            let prev = last_tick.get(&p.id).copied().unwrap_or(0);
            now_secs.saturating_sub(prev) >= interval
        })
        .map(|p| p.id.clone())
        .collect()
}

fn sync_on_save_targets(
    config: &MultiSyncConfig,
    backoff_until: &BTreeMap<BackendId, u64>,
    now_secs: u64,
) -> Option<(u64, Vec<BackendId>)> {
    if !config.settings.sync_on_save {
        return None;
    }
    let mut ids = Vec::new();
    for p in config.enabled_profiles() {
        if p.validate().is_err() {
            continue;
        }
        if backoff_until.get(&p.id).is_some_and(|&until| now_secs < until) {
            continue;
        }
        ids.push(p.id.clone());
    }
    if ids.is_empty() {
        return None;
    }
    Some((config.settings.sync_on_save_delay_secs.clamp(1, 300), ids))
}

pub fn notify_saved(file: &Path, cx: &mut App) {
    if cfg!(test) || crate::selftest::active() {
        return;
    }
    let Some(s) = cx.try_global::<State>() else { return };
    if !s.config.settings.sync_on_save || s.config.enabled_profiles().is_empty() {
        return;
    }
    let dir = library_dir(cx);
    if !s.config.matches_vault(&dir) {
        return;
    }
    if !file.starts_with(&dir) {
        let canon_dir = dir.canonicalize().ok();
        let canon_file = file.canonicalize().ok();
        if !matches!((canon_dir, canon_file), (Some(d), Some(f)) if f.starts_with(&d)) {
            return;
        }
    }
    let now_secs = crate::time::now();
    let Some((delay_secs, _)) = sync_on_save_targets(&s.config, &s.backoff_until, now_secs) else {
        return;
    };
    if s.busy_sync {
        cx.update_global::<State, _>(|s, _| {
            s.pending_resync = true;
        });
        return;
    }
    schedule_save_sync(delay_secs, cx);
}

fn schedule_save_sync(delay_secs: u64, cx: &mut App) {
    let epoch = cx.update_global::<State, _>(|s, _| {
        s.save_gen = s.save_gen.wrapping_add(1);
        s.save_gen
    });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(delay_secs.max(1))).await;
        cx.update(|cx| {
            let Some(s) = cx.try_global::<State>() else { return };
            if s.save_gen != epoch || s.busy_sync {
                return;
            }
            let dir = library_dir(cx);
            if !s.config.matches_vault(&dir) {
                return;
            }
            let now_secs = crate::time::now();
            let Some((_, ids)) = sync_on_save_targets(&s.config, &s.backoff_until, now_secs) else {
                return;
            };
            start_sync(None, Some(ids), false, true, cx);
        });
    }).detach();
}

fn has_any_auto_sync(cfg: &MultiSyncConfig) -> bool {
    cfg.settings.auto_sync_mins > 0 && cfg.enabled_profiles().iter().any(|p| p.validate().is_ok())
}

fn reschedule_auto_sync(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let (epoch, any_auto) = cx.update_global::<State, _>(|s, _| {
        s.auto_gen = s.auto_gen.wrapping_add(1);
        (s.auto_gen, has_any_auto_sync(&s.config))
    });
    if cfg!(test) || crate::selftest::active() || !any_auto {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(60)).await;
            let keep_going = cx.update(|cx| {
                let Some(s) = cx.try_global::<State>() else { return false };
                if s.auto_gen != epoch || !has_any_auto_sync(&s.config) {
                    return false;
                }
                if s.busy_sync {
                    return true;
                }
                let dir = library_dir(cx);
                if !s.config.matches_vault(&dir) {
                    return true;
                }
                let now_secs = crate::time::now();
                let due = due_auto_sync_ids(&s.config, &s.last_auto_tick_at, &s.backoff_until, now_secs);
                if !due.is_empty() {
                    start_sync(None, Some(due), false, true, cx);
                }
                true
            });
            if !keep_going { break }
        }
    }).detach();
}

fn flush_open_editors(active: Option<&mut Window>, cx: &mut App) -> bool {
    crate::table::flush_all(cx);
    let mut workspaces: Vec<Entity<Workspace>> = Vec::new();
    let active_id = active.as_ref().map(|w| w.window_handle().window_id());
    if let Some(window) = active
        && let Some(ws) = window.root::<Workspace>().flatten()
    {
        workspaces.push(ws);
    }
    for w in cx.windows() {
        if Some(w.window_id()) == active_id { continue; }
        if let Some(h) = w.downcast::<Workspace>()
            && let Ok(ws) = h.update(cx, |_, _, cx| cx.entity())
        {
            workspaces.push(ws);
        }
    }
    let mut ok = true;
    for ws in &workspaces {
        ok &= ws.update(cx, |ws, cx| ws.flush_all_unsaved(cx));
    }
    if ok {
        for ws in &workspaces {
            ws.update(cx, |ws, cx| ws.settle_tree_writes(cx));
        }
    }
    ok
}

fn try_acquire_file_task(cx: &App) -> Result<Option<FileTaskGuard>, ()> {
    match cx.try_global::<SharedStore>() {
        Some(store) => store.begin_file_task().map(Some).ok_or(()),
        None => Ok(None),
    }
}

fn refresh_workspaces(cx: &mut App) {
    crate::disk_poll::poke();
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>() {
            let _ = h.update(cx, |ws, window, cx| {
                if !ws.store.file_task_busy() && !ws.store.loading() && !ws.tree_writes_pending() {
                    let keys: Vec<String> = ws.store.top_keys_dirs().into_iter().map(|(k, _)| k).collect();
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
    if o.merged > 0 {
        let merged = crate::localized_format!("合并 {}", "Merged {}", o.merged);
        if o.summary.uploaded == 0 && o.summary.downloaded == 0 && o.summary.deleted_local == 0 && o.summary.deleted_remote == 0 && o.summary.conflicts == 0 {
            return merged;
        }
        return format!("{base} · {merged}");
    }
    base
}

fn format_sync_error(e: &SyncError) -> String {
    match e {
        SyncError::ProtectAborted { side, affected, total, percent, threshold, deletes, overwrites } => {
            let side_txt = match side {
                storage_sync::ProtectSide::Local => tr("本地", "local"),
                storage_sync::ProtectSide::Remote => tr("远端", "remote"),
            };
            crate::localized_format!(
                "已中止：将影响 {}/{} 个{}文件（{}% ≥ {}% 阈值；删除 {}、覆盖 {}）",
                "Aborted: would affect {}/{} {} files ({}% >= {}% limit; {} delete, {} overwrite)",
                affected, total, side_txt, percent, threshold, deletes, overwrites
            )
        }
        SyncError::AuthRequired(m) => crate::localized_format!("需要重新授权：{}", "Authorization required: {}", m),
        SyncError::EncryptionMismatch(m) => crate::localized_format!("加密错误：{}", "Encryption error: {}", m),
        SyncError::ConfigInvalid(m) => crate::localized_format!("配置无效：{}", "Invalid configuration: {}", m),
        SyncError::Cancelled => tr("已取消同步", "Sync cancelled").to_string(),
        SyncError::Backend(m) | SyncError::Local(m) => m.clone(),
    }
}

pub fn sync_all_now(window: &mut Window, cx: &mut App) {
    start_sync(Some(window), None, false, false, cx);
}

pub fn sync_single_now(id: &str, override_protect: bool, window: &mut Window, cx: &mut App) {
    start_sync(Some(window), Some(vec![id.to_string()]), override_protect, false, cx);
}

fn start_sync(
    active_window: Option<&mut Window>,
    only_backends: Option<Vec<BackendId>>,
    override_protect: bool,
    background: bool,
    cx: &mut App,
) {
    ensure_state(cx);
    if cx.global::<State>().busy_sync {
        return;
    }
    flush_global_passphrase_if_needed(cx);
    let dir = library_dir(cx);
    let mut cfg = cx.global::<State>().config.clone();
    let targets: Vec<BackendId> = match &only_backends {
        Some(ids) => cfg
            .profiles
            .iter()
            .filter(|p| ids.contains(&p.id) && (p.enabled || !background))
            .map(|p| p.id.clone())
            .collect(),
        None => cfg.enabled_profiles().into_iter().map(|p| p.id.clone()).collect(),
    };
    if targets.is_empty() {
        if !background {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Err(tr("没有已启用的存储后端", "No enabled storage backends").to_string()));
            });
            cx.refresh_windows();
        }
        return;
    }
    if background && !cfg.matches_vault(&dir) {
        return;
    }
    if !background && cfg.vault_path.trim().is_empty() {
        cfg.vault_path = dir.display().to_string();
        let _ = cfg.save();
        cx.update_global::<State, _>(|s, _| {
            s.config.vault_path = cfg.vault_path.clone();
        });
    }
    if cx.try_global::<SharedStore>().is_some_and(|s| s.file_task_busy()) {
        if !background {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Err(tr("当前正在执行其他文件操作，请稍后再同步", "Another file operation is in progress. Please try syncing again shortly.").to_string()));
            });
            cx.refresh_windows();
        }
        return;
    }
    if !flush_open_editors(active_window, cx) {
        if !background {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Err(tr("部分文档尚未保存，请先保存后再同步", "Some open documents could not be saved. Save them before syncing.").to_string()));
            });
            cx.refresh_windows();
        }
        return;
    }
    let Ok(guard) = try_acquire_file_task(cx) else {
        if !background {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Err(tr("当前正在执行其他文件操作，请稍后再同步", "Another file operation is in progress. Please try syncing again shortly.").to_string()));
            });
            cx.refresh_windows();
        }
        return;
    };
    let mut run_cfg = cfg.clone();
    if let Some(ids) = &only_backends {
        for p in &mut run_cfg.profiles {
            if ids.contains(&p.id) {
                p.enabled = true;
            }
        }
    }
    let now_secs = crate::time::now();
    cx.update_global::<State, _>(|s, _| {
        s.busy_sync = true;
        s.busy_backends = targets.iter().cloned().collect();
        if !background {
            s.notice = None;
            for id in &targets {
                s.backoff_until.remove(id);
                s.consecutive_failures.remove(id);
            }
        }
        for id in &targets {
            s.last_auto_tick_at.insert(id.clone(), now_secs);
        }
    });
    cx.refresh_windows();
    let sec = secrets();
    let state_root = storage_sync::vault_state_dir(&dir);
    let opts = SyncRunOptions {
        override_protect,
        only_backends: Some(targets),
        max_passes: 2,
    };
    let task = cx.background_executor().spawn(async move {
        let _guard = guard;
        let report = storage_sync::sync_multi(&dir, &state_root, &run_cfg, &sec, &opts);
        let states = storage_sync::load_all_backend_states(&state_root, &dir, &cfg);
        (report, states)
    });
    cx.spawn(async move |cx| {
        let (report, states) = task.await;
        cx.update(|cx| apply_multi_report(report, states, background, cx));
    }).detach();
}

fn apply_multi_report(
    report: MultiSyncReport,
    states: BTreeMap<BackendId, BackendState>,
    background: bool,
    cx: &mut App,
) {
    if !cx.has_global::<State>() { return }
    let needs_refresh = report.any_local_mutated();
    let now_secs = crate::time::now();
    let mut follow_up_delay: Option<u64> = None;
    cx.update_global::<State, _>(|s, _| {
        s.busy_sync = false;
        s.busy_backends.clear();
        s.states = states;
        for r in &report.results {
            match &r.outcome {
                Ok(_) => {
                    s.consecutive_failures.remove(&r.backend_id);
                    s.backoff_until.remove(&r.backend_id);
                }
                Err(_) => {
                    let fails = s.consecutive_failures.entry(r.backend_id.clone()).or_insert(0);
                    *fails = fails.saturating_add(1);
                    s.backoff_until.insert(r.backend_id.clone(), now_secs.saturating_add(backoff_secs(*fails)));
                }
            }
            s.last_outcomes.insert(r.backend_id.clone(), r.outcome.clone());
        }
        if !background {
            if report.all_ok() && !report.results.is_empty() {
                if report.results.len() == 1 && let Ok(o) = &report.results[0].outcome {
                    s.notice = Some(Feedback::Ok(format_outcome(o)));
                } else {
                    s.notice = Some(Feedback::Ok(crate::localized_count!(
                        report.results.len(),
                        "{} 个存储后端已完成同步",
                        "{} storage backend synced",
                        "{} storage backends synced",
                        report.results.len()
                    )));
                }
            } else if !report.results.is_empty() {
                let failed = report.results.iter().filter(|r| r.outcome.is_err()).count();
                s.notice = Some(Feedback::Err(crate::localized_count!(
                    failed,
                    "{} 个存储后端同步失败，请查看下方详情",
                    "{} storage backend failed; see details below",
                    "{} storage backends failed; see details below",
                    failed
                )));
            }
        }
        if s.pending_resync {
            s.pending_resync = false;
            if let Some((delay, _)) = sync_on_save_targets(&s.config, &s.backoff_until, now_secs) {
                follow_up_delay = Some(delay);
            }
        }
    });
    if needs_refresh {
        refresh_workspaces(cx);
    }
    if let Some(delay) = follow_up_delay {
        schedule_save_sync(delay, cx);
    }
    cx.refresh_windows();
}

fn persist_config(cx: &mut App) -> Result<(), String> {
    let dir = library_dir(cx);
    let mut cfg = cx.global::<State>().config.clone();
    if cfg.vault_path.trim().is_empty() {
        cfg.vault_path = dir.display().to_string();
    }
    cfg.save()?;
    let state_root = storage_sync::vault_state_dir(&dir);
    let states = storage_sync::load_all_backend_states(&state_root, &dir, &cfg);
    cx.update_global::<State, _>(|s, _| {
        s.config = cfg;
        s.states = states;
    });
    reschedule_auto_sync(cx);
    Ok(())
}

fn update_vault_path_to_current(cx: &mut App) {
    ensure_state(cx);
    let dir = library_dir(cx);
    cx.update_global::<State, _>(|s, _| {
        s.config.vault_path = dir.display().to_string();
    });
    match persist_config(cx) {
        Ok(()) => {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Ok(tr("已更新同步目录为当前文档库", "Updated sync directory to the active library").to_string()));
            });
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)));
            });
        }
    }
    cx.refresh_windows();
}

fn update_global_settings(cx: &mut App, f: impl FnOnce(&mut GlobalSyncSettings)) {
    ensure_state(cx);
    cx.update_global::<State, _>(|s, _| {
        f(&mut s.config.settings);
    });
    if let Err(e) = persist_config(cx) {
        cx.update_global::<State, _>(|s, _| {
            s.notice = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)));
        });
    }
    cx.refresh_windows();
}

fn flush_global_passphrase_if_needed(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let pending = {
        let s = cx.global::<State>();
        if s.config.settings.encryption.mode == EncryptionMode::OmnE2ee
            && !s.global_passphrase.trim().is_empty()
            && s.global_passphrase != s.saved_passphrase
        {
            Some(s.global_passphrase.clone())
        } else {
            None
        }
    };
    if let Some(pw) = pending
        && secrets().set_global_passphrase(&pw).is_ok()
    {
        cx.update_global::<State, _>(|s, _| {
            s.saved_passphrase = pw;
        });
    }
}

fn save_global_passphrase(cx: &mut App) {
    ensure_state(cx);
    let pw = {
        let s = cx.global::<State>();
        s.global_fields
            .as_ref()
            .map(|f| f.enc_passphrase.read(cx).text.clone())
            .unwrap_or_else(|| s.global_passphrase.clone())
    };
    if pw.trim().is_empty() {
        cx.update_global::<State, _>(|s, _| {
            s.passphrase_feedback = Some(Feedback::Err(
                tr("开启端到端加密需要设置加密口令", "Set an encryption passphrase to enable end-to-end encryption").to_string(),
            ));
        });
        cx.refresh_windows();
        return;
    }
    match secrets().set_global_passphrase(&pw) {
        Ok(()) => {
            cx.update_global::<State, _>(|s, _| {
                s.global_passphrase = pw.clone();
                s.saved_passphrase = pw;
                s.passphrase_feedback = Some(Feedback::Ok(tr("加密口令已保存", "Encryption passphrase saved").to_string()));
            });
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                s.passphrase_feedback = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)));
            });
        }
    }
    cx.refresh_windows();
}

fn ensure_global_fields(cx: &mut Context<Workspace>) {
    if cx.global::<State>().global_fields.is_some() { return }
    let (pw, pct) = {
        let s = cx.global::<State>();
        (s.global_passphrase.clone(), s.config.settings.protect_modify_percentage.to_string())
    };
    let enc_passphrase = make_field("设置端到端加密口令", &pw, false, true, cx);
    let protect_pct = make_field("50", &pct, true, false, cx);
    let subs = vec![
        App::subscribe(cx, &enc_passphrase, |ent, ev: &TextFieldEvent, cx| {
            match ev {
                TextFieldEvent::Changed => {
                    let text = ent.read(cx).text.clone();
                    cx.update_global::<State, _>(|s, _| {
                        s.global_passphrase = text;
                        s.passphrase_feedback = None;
                    });
                    cx.refresh_windows();
                }
                TextFieldEvent::Submit => save_global_passphrase(cx),
                _ => {}
            }
        }),
        App::subscribe(cx, &protect_pct, |ent, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) {
                let raw = ent.read(cx).text.trim().to_string();
                if let Ok(pct) = raw.parse::<u8>()
                    && (1..=100).contains(&pct)
                    && cx.global::<State>().config.settings.protect_modify_percentage != pct
                {
                    update_global_settings(cx, |gs| gs.protect_modify_percentage = pct);
                }
            }
        }),
    ];
    cx.update_global::<State, _>(|s, _| {
        s.global_fields = Some(GlobalFields {
            enc_passphrase,
            protect_pct,
            _subs: subs,
        });
    });
}

fn sync_global_fields_from_state(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let pw = secrets().get_global_passphrase().ok().flatten().unwrap_or_default();
    let (pct_str, fields) = cx.update_global::<State, _>(|s, _| {
        s.global_passphrase = pw.clone();
        s.saved_passphrase = pw.clone();
        s.passphrase_feedback = None;
        let pct_str = s.config.settings.protect_modify_percentage.to_string();
        let f = s.global_fields.as_ref().map(|g| (g.enc_passphrase.clone(), g.protect_pct.clone()));
        (pct_str, f)
    });
    if let Some((f_pw, f_pct)) = fields {
        f_pw.update(cx, |tf, cx| tf.set_text(&pw, cx));
        f_pct.update(cx, |tf, cx| tf.set_text(&pct_str, cx));
    }
}

fn toggle_profile_enabled(id: &str, cx: &mut App) {
    ensure_state(cx);
    cx.update_global::<State, _>(|s, _| {
        if let Some(p) = s.config.profile_mut(id) {
            p.enabled = !p.enabled;
        }
    });
    if let Err(e) = persist_config(cx) {
        cx.update_global::<State, _>(|s, _| {
            s.notice = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)));
        });
    }
    cx.refresh_windows();
}

fn delete_profile(id: &str, cx: &mut App) {
    ensure_state(cx);
    let sec = secrets();
    let dir = library_dir(cx);
    let state_path = storage_sync::backend_state_path(&storage_sync::vault_state_dir(&dir), id);
    let _ = std::fs::remove_file(state_path);
    cx.update_global::<State, _>(|s, _| {
        let _ = s.config.remove_profile(id, &sec);
        s.states.remove(id);
        s.last_outcomes.remove(id);
        s.backoff_until.remove(id);
        s.consecutive_failures.remove(id);
        s.transfer.excluded_backends.remove(id);
        if s.editor.as_ref().is_some_and(|e| e.profile.id == id)
            && let Some(ed) = s.editor.take()
            && let Some(c) = ed.oauth_cancel
        {
            c.store(true, Ordering::SeqCst);
        }
    });
    if let Err(e) = persist_config(cx) {
        cx.update_global::<State, _>(|s, _| {
            s.notice = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)));
        });
    }
    cx.refresh_windows();
}

fn test_profile_by_id(id: &str, cx: &mut App) {
    ensure_state(cx);
    if cx.global::<State>().busy_test.is_some() { return }
    let Some(profile) = cx.global::<State>().config.profile(id).cloned() else { return };
    run_profile_test(profile, None, false, cx);
}

fn run_profile_test(
    profile: SyncProfile,
    temp_client_secret: Option<String>,
    from_editor: bool,
    cx: &mut App,
) {
    flush_global_passphrase_if_needed(cx);
    let id = profile.id.clone();
    let settings = cx.global::<State>().config.settings.clone();
    let sec = secrets();
    if let Some(cs) = temp_client_secret.as_deref().filter(|s| !s.is_empty()) {
        let _ = sec.set(&id, SECRET_OAUTH_CLIENT_SECRET, cs);
    }
    cx.update_global::<State, _>(|s, _| {
        s.busy_test = Some(id.clone());
        if from_editor && let Some(ed) = &mut s.editor {
            ed.oauth_status = None;
        } else {
            s.notice = None;
        }
    });
    cx.refresh_windows();
    let task = cx.background_executor().spawn(async move {
        storage_sync::test_profile(&profile, &settings, &sec)
    });
    cx.spawn(async move |cx| {
        let res = task.await;
        cx.update(|cx| {
            if !cx.has_global::<State>() { return }
            cx.update_global::<State, _>(|s, _| {
                s.busy_test = None;
                let fb = match res {
                    Ok(()) => Feedback::Ok(tr("连接成功", "Connection succeeded").to_string()),
                    Err(e) => Feedback::Err(crate::localized_format!("连接失败：{}", "Connection failed: {}", e)),
                };
                if from_editor && let Some(ed) = &mut s.editor {
                    ed.oauth_status = Some(fb);
                } else {
                    s.notice = Some(fb);
                }
            });
            cx.refresh_windows();
        });
    }).detach();
}

fn open_new_editor(kind: BackendConfig, cx: &mut App) {
    ensure_state(cx);
    let default_name = match &kind {
        BackendConfig::S3(_) => "S3",
        BackendConfig::WebDav(_) => "WebDAV",
        BackendConfig::GoogleDrive(_) => "Google Drive",
        BackendConfig::OneDrive(_) => "OneDrive",
        BackendConfig::Dropbox(_) => "Dropbox",
    };
    let profile = SyncProfile::new(default_name, kind);
    cx.update_global::<State, _>(|s, _| {
        if let Some(prev) = s.editor.take() && let Some(c) = prev.oauth_cancel {
            c.store(true, Ordering::SeqCst);
        }
        s.editor = Some(EditorDraft {
            is_new: true,
            profile,
            oauth_client_secret: String::new(),
            oauth_connected: false,
            oauth_busy: false,
            oauth_cancel: None,
            oauth_manual_verifier: None,
            oauth_status: None,
            show_manual_oauth: false,
            fields: None,
        });
        s.notice = None;
    });
    cx.refresh_windows();
}

fn open_edit_editor(id: &str, cx: &mut App) {
    ensure_state(cx);
    let Some(profile) = cx.global::<State>().config.profile(id).cloned() else { return };
    let sec = secrets();
    let oauth_client_secret = sec.get(id, SECRET_OAUTH_CLIENT_SECRET).ok().flatten().unwrap_or_default();
    let oauth_connected = sec.get_oauth_tokens(id).ok().flatten().is_some();
    cx.update_global::<State, _>(|s, _| {
        if let Some(prev) = s.editor.take() && let Some(c) = prev.oauth_cancel {
            c.store(true, Ordering::SeqCst);
        }
        s.editor = Some(EditorDraft {
            is_new: false,
            profile,
            oauth_client_secret,
            oauth_connected,
            oauth_busy: false,
            oauth_cancel: None,
            oauth_manual_verifier: None,
            oauth_status: None,
            show_manual_oauth: false,
            fields: None,
        });
        s.notice = None;
    });
    cx.refresh_windows();
}

fn close_editor(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let cleanup_id = cx.update_global::<State, _>(|s, _| {
        let ed = s.editor.take()?;
        if let Some(c) = ed.oauth_cancel {
            c.store(true, Ordering::SeqCst);
        }
        ed.is_new.then_some(ed.profile.id)
    });
    if let Some(id) = cleanup_id {
        let _ = secrets().delete_backend(&id);
    }
    cx.refresh_windows();
}

fn make_field(placeholder: &'static str, initial: &str, mono: bool, masked: bool, cx: &mut Context<Workspace>) -> Entity<TextField> {
    let val = initial.to_string();
    cx.new(|cx| {
        let mut f = TextField::new(placeholder, cx);
        f.mono = mono;
        f.masked = masked;
        if !val.is_empty() { f.set_text(&val, cx); }
        f
    })
}

fn ensure_editor_fields(cx: &mut Context<Workspace>) {
    let needs = cx.global::<State>().editor.as_ref().is_some_and(|e| e.fields.is_none());
    if !needs { return }
    let (p, cs) = {
        let ed = cx.global::<State>().editor.as_ref().unwrap();
        (ed.profile.clone(), ed.oauth_client_secret.clone())
    };
    let (s3, dav, gd, od, db) = match &p.backend {
        BackendConfig::S3(c) => (c.clone(), WebDavConfig::default(), GoogleDriveConfig::default(), OneDriveConfig::default(), DropboxConfig::default()),
        BackendConfig::WebDav(c) => (S3Config::default(), c.clone(), GoogleDriveConfig::default(), OneDriveConfig::default(), DropboxConfig::default()),
        BackendConfig::GoogleDrive(c) => (S3Config::default(), WebDavConfig::default(), c.clone(), OneDriveConfig::default(), DropboxConfig::default()),
        BackendConfig::OneDrive(c) => (S3Config::default(), WebDavConfig::default(), GoogleDriveConfig::default(), c.clone(), DropboxConfig::default()),
        BackendConfig::Dropbox(c) => (S3Config::default(), WebDavConfig::default(), GoogleDriveConfig::default(), OneDriveConfig::default(), c.clone()),
    };
    let (oauth_cid, oauth_rpath) = match &p.backend {
        BackendConfig::GoogleDrive(c) => (c.client_id.as_str(), c.remote_path.as_str()),
        BackendConfig::OneDrive(c) => (c.client_id.as_str(), c.remote_path.as_str()),
        BackendConfig::Dropbox(c) => (c.client_id.as_str(), c.remote_path.as_str()),
        _ => ("", ""),
    };
    let name = make_field("例如：主力 R2 / 公司盘", &p.name, false, false, cx);
    let s3_endpoint = make_field("https://s3.amazonaws.com", &s3.endpoint, true, false, cx);
    let s3_bucket = make_field("my-notes-bucket", &s3.bucket, true, false, cx);
    let s3_region = make_field("us-east-1", &s3.region, true, false, cx);
    let s3_prefix = make_field("oh-my-notes/", &s3.prefix, true, false, cx);
    let s3_access_key = make_field("AKIA…", &s3.access_key, true, false, cx);
    let s3_secret_key = make_field("••••••••", &s3.secret_key, true, true, cx);
    let dav_url = make_field("https://dav.example.com/dav/", &dav.url, true, false, cx);
    let dav_path = make_field("OhMyNotes", &dav.remote_path, true, false, cx);
    let dav_user = make_field("用户名", &dav.username, false, false, cx);
    let dav_pass = make_field("••••••••", &dav.password, false, true, cx);
    let oauth_client_id = make_field("Client ID / App Key", oauth_cid, true, false, cx);
    let oauth_client_secret = make_field("可选（仅机密客户端需要）", &cs, true, true, cx);
    let oauth_remote_path = make_field("OhMyNotes", oauth_rpath, true, false, cx);
    let onedrive_tenant = make_field("common", &od.tenant, true, false, cx);
    let dropbox_port_str = if db.redirect_port == 0 { "0".to_string() } else { db.redirect_port.to_string() };
    let dropbox_port = make_field("53682", &dropbox_port_str, true, false, cx);
    let oauth_manual_code = make_field("粘贴浏览器返回的授权码", "", true, false, cx);
    let oauth_manual_token = make_field("粘贴 Refresh Token 或 Access Token", "", true, true, cx);
    let _ = gd;
    let all = [
        &name, &s3_endpoint, &s3_bucket, &s3_region, &s3_prefix, &s3_access_key, &s3_secret_key,
        &dav_url, &dav_path, &dav_user, &dav_pass,
        &oauth_client_id, &oauth_client_secret, &oauth_remote_path, &onedrive_tenant, &dropbox_port,
        &oauth_manual_code, &oauth_manual_token,
    ];
    let subs: Vec<Subscription> = all.iter().map(|ent| {
        App::subscribe(cx, *ent, |_, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) {
                sync_editor_fields_to_draft(cx);
                cx.refresh_windows();
            }
        })
    }).collect();
    cx.update_global::<State, _>(|s, _| {
        if let Some(ed) = &mut s.editor {
            ed.fields = Some(EditorFields {
                name, s3_endpoint, s3_bucket, s3_region, s3_prefix, s3_access_key, s3_secret_key,
                dav_url, dav_path, dav_user, dav_pass,
                oauth_client_id, oauth_client_secret, oauth_remote_path, onedrive_tenant, dropbox_port,
                oauth_manual_code, oauth_manual_token,
                _subs: subs,
            });
        }
    });
}

fn sync_editor_fields_to_draft(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let snap = {
        let s = cx.global::<State>();
        let Some(ed) = &s.editor else { return };
        let Some(f) = &ed.fields else { return };
        (
            f.name.read(cx).text.trim().to_string(),
            f.s3_endpoint.read(cx).text.trim().to_string(),
            f.s3_bucket.read(cx).text.trim().to_string(),
            f.s3_region.read(cx).text.trim().to_string(),
            f.s3_prefix.read(cx).text.trim().to_string(),
            f.s3_access_key.read(cx).text.trim().to_string(),
            f.s3_secret_key.read(cx).text.trim().to_string(),
            f.dav_url.read(cx).text.trim().to_string(),
            f.dav_path.read(cx).text.trim().to_string(),
            f.dav_user.read(cx).text.trim().to_string(),
            f.dav_pass.read(cx).text.clone(),
            f.oauth_client_id.read(cx).text.trim().to_string(),
            f.oauth_client_secret.read(cx).text.trim().to_string(),
            f.oauth_remote_path.read(cx).text.trim().to_string(),
            f.onedrive_tenant.read(cx).text.trim().to_string(),
            f.dropbox_port.read(cx).text.trim().to_string(),
        )
    };
    cx.update_global::<State, _>(|s, _| {
        let Some(ed) = &mut s.editor else { return };
        ed.profile.name = snap.0;
        match &mut ed.profile.backend {
            BackendConfig::S3(c) => {
                c.endpoint = snap.1;
                c.bucket = snap.2;
                c.region = snap.3;
                c.prefix = snap.4;
                c.access_key = snap.5;
                c.secret_key = snap.6;
            }
            BackendConfig::WebDav(c) => {
                c.url = snap.7;
                c.remote_path = snap.8;
                c.username = snap.9;
                c.password = snap.10;
            }
            BackendConfig::GoogleDrive(c) => {
                c.client_id = snap.11;
                c.remote_path = snap.13;
            }
            BackendConfig::OneDrive(c) => {
                c.client_id = snap.11;
                c.remote_path = snap.13;
                c.tenant = snap.14;
            }
            BackendConfig::Dropbox(c) => {
                c.client_id = snap.11;
                c.remote_path = snap.13;
                if let Ok(port) = snap.15.parse::<u16>() {
                    c.redirect_port = port;
                }
            }
        }
        ed.oauth_client_secret = snap.12;
    });
}

fn save_editor(cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let data = {
        let s = cx.global::<State>();
        let Some(ed) = &s.editor else { return };
        (ed.profile.clone(), ed.oauth_client_secret.clone())
    };
    let (mut profile, client_secret) = data;
    if profile.name.trim().is_empty() {
        profile.name = provider_badge_label(&profile.backend).to_string();
    }
    if let Err(e) = profile.validate() {
        cx.update_global::<State, _>(|s, _| {
            if let Some(ed) = &mut s.editor {
                ed.oauth_status = Some(Feedback::Err(e));
            }
        });
        cx.refresh_windows();
        return;
    }
    let sec = secrets();
    if let Err(e) = sec.set(&profile.id, SECRET_OAUTH_CLIENT_SECRET, &client_secret) {
        cx.update_global::<State, _>(|s, _| {
            if let Some(ed) = &mut s.editor {
                ed.oauth_status = Some(Feedback::Err(e));
            }
        });
        cx.refresh_windows();
        return;
    }
    cx.update_global::<State, _>(|s, _| {
        s.config.upsert_profile(profile);
        if let Some(ed) = s.editor.take() && let Some(c) = ed.oauth_cancel {
            c.store(true, Ordering::SeqCst);
        }
    });
    match persist_config(cx) {
        Ok(()) => {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Ok(tr("存储后端已保存", "Storage backend saved").to_string()));
            });
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                s.notice = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)));
            });
        }
    }
    cx.refresh_windows();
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
    if crate::devtools::scripted() {
        eprintln!("devtools: open {url}");
    } else {
        cx.open_url(url);
    }
}

fn fetch_oauth_email(profile: &SyncProfile, sec: &SecretStore) -> Option<String> {
    match &profile.backend {
        BackendConfig::GoogleDrive(c) => GoogleDriveClient::new(&profile.id, c.clone(), sec.clone()).ok().and_then(|cl| cl.fetch_account_email().ok().flatten()),
        BackendConfig::OneDrive(c) => OneDriveClient::new(&profile.id, c.clone(), sec.clone()).ok().and_then(|cl| cl.fetch_account_email().ok().flatten()),
        BackendConfig::Dropbox(c) => DropboxClient::new(&profile.id, c.clone(), sec.clone()).ok().and_then(|cl| cl.fetch_account_email().ok().flatten()),
        _ => None,
    }
}

fn start_oauth_connect(cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let (profile, client_secret) = {
        let s = cx.global::<State>();
        let Some(ed) = &s.editor else { return };
        if ed.oauth_busy { return }
        (ed.profile.clone(), ed.oauth_client_secret.clone())
    };
    let Some((provider, app)) = editor_oauth_app(&profile, &client_secret) else { return };
    if app.client_id.trim().is_empty() {
        cx.update_global::<State, _>(|s, _| {
            if let Some(ed) = &mut s.editor {
                ed.oauth_status = Some(Feedback::Err(tr("请先填写 OAuth Client ID / App Key", "Enter an OAuth Client ID / App Key first").to_string()));
            }
        });
        cx.refresh_windows();
        return;
    }
    let force_manual = matches!(&profile.backend, BackendConfig::Dropbox(c) if c.redirect_port == 0);
    if force_manual {
        start_manual_oauth_url(cx);
        return;
    }
    let session = match oauth::start_loopback_session(provider, &app) {
        Ok(sess) => sess,
        Err(e) => {
            if provider == OAuthProvider::Dropbox {
                start_manual_oauth_url(cx);
                return;
            }
            cx.update_global::<State, _>(|s, _| {
                if let Some(ed) = &mut s.editor {
                    ed.oauth_status = Some(Feedback::Err(e));
                }
            });
            cx.refresh_windows();
            return;
        }
    };
    let auth_url = session.authorize_url.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    cx.update_global::<State, _>(|s, _| {
        if let Some(ed) = &mut s.editor {
            ed.oauth_busy = true;
            ed.oauth_cancel = Some(cancel.clone());
            ed.oauth_status = Some(Feedback::Ok(tr("已在浏览器中打开授权页面，等待回调…", "Opened sign-in in your browser, waiting for callback…").to_string()));
        }
    });
    cx.refresh_windows();
    open_browser_url(&auth_url, cx);
    let sec = secrets();
    let backend_id = profile.id.clone();
    let task = cx.background_executor().spawn(async move {
        let code = session.wait_for_code(180, &cancel)?;
        let tokens = oauth::exchange_code(provider, &app, &code, &session.code_verifier, Some(&session.redirect_uri))?;
        if !client_secret.trim().is_empty() {
            let _ = sec.set(&backend_id, SECRET_OAUTH_CLIENT_SECRET, client_secret.trim());
        }
        sec.set_oauth_tokens(&backend_id, &tokens)?;
        let email = fetch_oauth_email(&profile, &sec);
        Ok::<Option<String>, String>(email)
    });
    cx.spawn(async move |cx| {
        let res = task.await;
        cx.update(|cx| finish_oauth_connect(res, cx));
    }).detach();
}

fn start_manual_oauth_url(cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let (profile, client_secret) = {
        let s = cx.global::<State>();
        let Some(ed) = &s.editor else { return };
        (ed.profile.clone(), ed.oauth_client_secret.clone())
    };
    let Some((provider, app)) = editor_oauth_app(&profile, &client_secret) else { return };
    match oauth::build_manual_authorize_url(provider, &app) {
        Ok(sess) => {
            let url = sess.authorize_url.clone();
            cx.update_global::<State, _>(|s, _| {
                if let Some(ed) = &mut s.editor {
                    ed.show_manual_oauth = true;
                    ed.oauth_manual_verifier = Some(sess.code_verifier);
                    ed.oauth_status = Some(Feedback::Ok(tr("已打开手动授权链接，请将授权码粘贴到下方并兑换令牌", "Opened manual sign-in link; paste the authorization code below").to_string()));
                }
            });
            open_browser_url(&url, cx);
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                if let Some(ed) = &mut s.editor {
                    ed.oauth_status = Some(Feedback::Err(e));
                }
            });
        }
    }
    cx.refresh_windows();
}

fn exchange_manual_oauth_code(cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let (profile, client_secret, verifier, code) = {
        let s = cx.global::<State>();
        let Some(ed) = &s.editor else { return };
        let code = ed.fields.as_ref().map(|f| f.oauth_manual_code.read(cx).text.trim().to_string()).unwrap_or_default();
        (ed.profile.clone(), ed.oauth_client_secret.clone(), ed.oauth_manual_verifier.clone().unwrap_or_default(), code)
    };
    let Some((provider, app)) = editor_oauth_app(&profile, &client_secret) else { return };
    if code.is_empty() {
        cx.update_global::<State, _>(|s, _| {
            if let Some(ed) = &mut s.editor {
                ed.oauth_status = Some(Feedback::Err(tr("请先粘贴授权码", "Paste the authorization code first").to_string()));
            }
        });
        cx.refresh_windows();
        return;
    }
    cx.update_global::<State, _>(|s, _| {
        if let Some(ed) = &mut s.editor {
            ed.oauth_busy = true;
            ed.oauth_status = None;
        }
    });
    cx.refresh_windows();
    let sec = secrets();
    let backend_id = profile.id.clone();
    let task = cx.background_executor().spawn(async move {
        let tokens = oauth::exchange_code(provider, &app, &code, &verifier, None)?;
        if !client_secret.trim().is_empty() {
            let _ = sec.set(&backend_id, SECRET_OAUTH_CLIENT_SECRET, client_secret.trim());
        }
        sec.set_oauth_tokens(&backend_id, &tokens)?;
        let email = fetch_oauth_email(&profile, &sec);
        Ok::<Option<String>, String>(email)
    });
    cx.spawn(async move |cx| {
        let res = task.await;
        cx.update(|cx| finish_oauth_connect(res, cx));
    }).detach();
}

fn save_manual_oauth_token(as_refresh: bool, cx: &mut App) {
    ensure_state(cx);
    sync_editor_fields_to_draft(cx);
    let (profile, client_secret, raw_token) = {
        let s = cx.global::<State>();
        let Some(ed) = &s.editor else { return };
        let tok = ed.fields.as_ref().map(|f| f.oauth_manual_token.read(cx).text.trim().to_string()).unwrap_or_default();
        (ed.profile.clone(), ed.oauth_client_secret.clone(), tok)
    };
    if raw_token.is_empty() {
        cx.update_global::<State, _>(|s, _| {
            if let Some(ed) = &mut s.editor {
                ed.oauth_status = Some(Feedback::Err(tr("请先粘贴令牌", "Paste a token first").to_string()));
            }
        });
        cx.refresh_windows();
        return;
    }
    let tokens = if as_refresh {
        OAuthTokenSet {
            access_token: String::new(),
            refresh_token: raw_token,
            expires_at: 0,
            token_type: "Bearer".to_string(),
            scope: String::new(),
        }
    } else {
        OAuthTokenSet {
            access_token: raw_token,
            refresh_token: String::new(),
            expires_at: 0,
            token_type: "Bearer".to_string(),
            scope: String::new(),
        }
    };
    let sec = secrets();
    if !client_secret.trim().is_empty() {
        let _ = sec.set(&profile.id, SECRET_OAUTH_CLIENT_SECRET, client_secret.trim());
    }
    if let Err(e) = sec.set_oauth_tokens(&profile.id, &tokens) {
        cx.update_global::<State, _>(|s, _| {
            if let Some(ed) = &mut s.editor {
                ed.oauth_status = Some(Feedback::Err(e));
            }
        });
        cx.refresh_windows();
        return;
    }
    cx.update_global::<State, _>(|s, _| {
        if let Some(ed) = &mut s.editor {
            ed.oauth_connected = true;
            ed.oauth_status = Some(Feedback::Ok(tr("令牌已保存到系统钥匙串", "Token saved to keychain").to_string()));
        }
    });
    cx.refresh_windows();
}

fn finish_oauth_connect(res: Result<Option<String>, String>, cx: &mut App) {
    if !cx.has_global::<State>() { return }
    cx.update_global::<State, _>(|s, _| {
        let Some(ed) = &mut s.editor else { return };
        ed.oauth_busy = false;
        ed.oauth_cancel = None;
        match res {
            Ok(email) => {
                ed.oauth_connected = true;
                if let Some(em) = &email {
                    match &mut ed.profile.backend {
                        BackendConfig::GoogleDrive(c) => c.account_email = em.clone(),
                        BackendConfig::OneDrive(c) => c.account_email = em.clone(),
                        BackendConfig::Dropbox(c) => c.account_email = em.clone(),
                        _ => {}
                    }
                }
                let msg = match email {
                    Some(em) => crate::localized_format!("已连接：{}", "Connected: {}", em),
                    None => tr("授权成功", "Connected").to_string(),
                };
                ed.oauth_status = Some(Feedback::Ok(msg));
            }
            Err(e) => {
                ed.oauth_status = Some(Feedback::Err(e));
            }
        }
    });
    cx.refresh_windows();
}

fn cancel_oauth_connect(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    cx.update_global::<State, _>(|s, _| {
        if let Some(ed) = &mut s.editor {
            if let Some(c) = ed.oauth_cancel.take() {
                c.store(true, Ordering::SeqCst);
            }
            ed.oauth_busy = false;
        }
    });
    cx.refresh_windows();
}

fn disconnect_oauth(cx: &mut App) {
    if !cx.has_global::<State>() { return }
    let id = cx.global::<State>().editor.as_ref().map(|e| e.profile.id.clone());
    let Some(id) = id else { return };
    let _ = secrets().delete(&id, storage_sync::SECRET_OAUTH_TOKENS);
    cx.update_global::<State, _>(|s, _| {
        if let Some(ed) = &mut s.editor {
            ed.oauth_connected = false;
            match &mut ed.profile.backend {
                BackendConfig::GoogleDrive(c) => { c.account_email.clear(); c.root_folder_id.clear(); }
                BackendConfig::OneDrive(c) => c.account_email.clear(),
                BackendConfig::Dropbox(c) => c.account_email.clear(),
                _ => {}
            }
            ed.oauth_status = Some(Feedback::Ok(tr("已断开授权", "Disconnected").to_string()));
        }
    });
    cx.refresh_windows();
}

fn ensure_transfer_fields(cx: &mut Context<Workspace>) {
    let needs = cx.global::<State>().transfer.fields.is_none();
    if !needs { return }
    let bundle_passphrase = make_field("可选：用于加密/解密迁移配置包", "", false, true, cx);
    let import_input = make_field("粘贴 JSON 配置或 ohmynotes://sync-import?… 链接", "", true, false, cx);
    let subs = vec![
        App::subscribe(cx, &bundle_passphrase, |_, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) { cx.refresh_windows(); }
        }),
        App::subscribe(cx, &import_input, |_, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Changed) { cx.refresh_windows(); }
        }),
    ];
    cx.update_global::<State, _>(|s, _| {
        s.transfer.fields = Some(TransferFields {
            bundle_passphrase,
            import_input,
            _subs: subs,
        });
    });
}

fn current_export_selection(cx: &App) -> ExportSelection {
    let s = cx.global::<State>();
    let pass = s
        .transfer
        .fields
        .as_ref()
        .map(|f| f.bundle_passphrase.read(cx).text.clone())
        .filter(|p| !p.is_empty());
    let backend_ids: Vec<BackendId> = s
        .config
        .profiles
        .iter()
        .filter(|p| !s.transfer.excluded_backends.contains(&p.id))
        .map(|p| p.id.clone())
        .collect();
    let include_backends = !backend_ids.is_empty();
    ExportSelection {
        backend_ids,
        include_backends,
        include_sync_options: s.transfer.include_sync_options,
        include_encryption_settings: s.transfer.include_encryption_settings,
        include_secrets: s.transfer.include_secrets,
        include_status_bar: s.transfer.include_status_bar,
        encrypt_bundle_passphrase: pass,
    }
}

fn copy_export_json(cx: &mut App) {
    ensure_state(cx);
    let sel = current_export_selection(cx);
    let cfg = cx.global::<State>().config.clone();
    match storage_sync::export_partial_json(&cfg, &secrets(), &sel) {
        Ok(json) => {
            cx.write_to_clipboard(ClipboardItem::new_string(json));
            cx.update_global::<State, _>(|s, _| {
                s.transfer.qr_uri = None;
                s.transfer.feedback = Some(Feedback::Ok(tr("已复制 JSON 配置到剪贴板", "Copied JSON settings to clipboard").to_string()));
            });
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                s.transfer.feedback = Some(Feedback::Err(e));
            });
        }
    }
    cx.refresh_windows();
}

fn copy_export_uri(show_qr: bool, cx: &mut App) {
    ensure_state(cx);
    let sel = current_export_selection(cx);
    let cfg = cx.global::<State>().config.clone();
    match storage_sync::export_partial_uri(&cfg, &secrets(), &sel) {
        Ok(uri) => {
            cx.write_to_clipboard(ClipboardItem::new_string(uri.clone()));
            cx.update_global::<State, _>(|s, _| {
                if show_qr {
                    if uri.len() <= QR_MAX_BYTES {
                        s.transfer.qr_uri = Some(uri);
                        s.transfer.feedback = Some(Feedback::Ok(tr("已生成二维码并复制导入链接", "QR code ready and import link copied").to_string()));
                    } else {
                        s.transfer.qr_uri = None;
                        s.transfer.feedback = Some(Feedback::Err(tr("配置内容超出二维码容量，已复制导入链接，请直接粘贴导入", "Payload exceeds QR code capacity; import link copied to clipboard instead").to_string()));
                    }
                } else {
                    s.transfer.qr_uri = None;
                    s.transfer.feedback = Some(Feedback::Ok(tr("已复制导入链接到剪贴板", "Copied import link to clipboard").to_string()));
                }
            });
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                s.transfer.feedback = Some(Feedback::Err(e));
            });
        }
    }
    cx.refresh_windows();
}

fn preview_import(cx: &mut App) {
    ensure_state(cx);
    let (raw, pass) = {
        let s = cx.global::<State>();
        let Some(f) = &s.transfer.fields else { return };
        (
            f.import_input.read(cx).text.clone(),
            f.bundle_passphrase.read(cx).text.clone(),
        )
    };
    let pass_opt = (!pass.is_empty()).then_some(pass.as_str());
    match storage_sync::parse_import_payload(&raw, pass_opt) {
        Ok(preview) => {
            cx.update_global::<State, _>(|s, _| {
                s.transfer.import_preview = Some(preview);
                s.transfer.feedback = None;
            });
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                s.transfer.import_preview = None;
                s.transfer.feedback = Some(Feedback::Err(e));
            });
        }
    }
    cx.refresh_windows();
}

fn apply_import_preview(cx: &mut App) {
    ensure_state(cx);
    let Some(preview) = cx.global::<State>().transfer.import_preview.clone() else { return };
    let mut cfg = cx.global::<State>().config.clone();
    let sec = secrets();
    match storage_sync::apply_import(&mut cfg, &sec, &preview) {
        Ok(report) => {
            cx.update_global::<State, _>(|s, _| {
                s.config = cfg;
                s.transfer.import_preview = None;
                s.transfer.feedback = Some(Feedback::Ok(crate::localized_format!(
                    "已导入：新增 {} 个、更新 {} 个，保留 {} 项本地凭据",
                    "Imported: {} added, {} updated, {} local secret(s) preserved",
                    report.added, report.updated, report.preserved_secrets
                )));
            });
            if let Err(e) = persist_config(cx) {
                cx.update_global::<State, _>(|s, _| {
                    s.transfer.feedback = Some(Feedback::Err(crate::localized_format!("保存失败：{}", "Save failed: {}", e)));
                });
            }
            sync_global_fields_from_state(cx);
        }
        Err(e) => {
            cx.update_global::<State, _>(|s, _| {
                s.transfer.feedback = Some(Feedback::Err(e));
            });
        }
    }
    cx.refresh_windows();
}

fn field_control(id: &'static str, ent: Entity<TextField>, w: f32) -> Field {
    Field::new(id).sized(FieldSize::Sm).w(px(w)).child(div().flex_1().min_w_0().child(ent))
}

fn auto_sync_label(mins: u32) -> &'static str {
    match mins {
        5 => tr("5 分钟", "5 min"),
        15 => tr("15 分钟", "15 min"),
        30 => tr("30 分钟", "30 min"),
        60 => tr("60 分钟", "60 min"),
        _ => tr("关闭", "Off"),
    }
}

fn save_delay_label(secs: u64) -> &'static str {
    match secs {
        3 => tr("3 秒", "3 s"),
        5 => tr("5 秒", "5 s"),
        10 => tr("10 秒", "10 s"),
        30 => tr("30 秒", "30 s"),
        _ => tr("5 秒", "5 s"),
    }
}

fn direction_label(d: SyncDirection) -> &'static str {
    match d {
        SyncDirection::Bidirectional => tr("双向同步", "Bidirectional"),
        SyncDirection::IncrementalPushOnly => tr("仅增量上传", "Push only"),
        SyncDirection::IncrementalPullOnly => tr("仅增量下载", "Pull only"),
        SyncDirection::IncrementalPushAndDelete => tr("上传并同步删除", "Push + delete"),
        SyncDirection::IncrementalPullAndDelete => tr("下载并同步删除", "Pull + delete"),
    }
}

fn conflict_label(c: ConflictStrategy) -> &'static str {
    match c {
        ConflictStrategy::SmartMerge => tr("智能合并", "Smart merge"),
        ConflictStrategy::KeepBoth => tr("保留双方副本", "Keep both"),
        ConflictStrategy::KeepNewer => tr("保留较新版本", "Keep newer"),
        ConflictStrategy::KeepLarger => tr("保留较大文件", "Keep larger"),
        ConflictStrategy::KeepLocal => tr("优先本地", "Keep local"),
        ConflictStrategy::KeepRemote => tr("优先远端", "Keep remote"),
    }
}

pub fn format_hhmm(secs: u64) -> String {
    let (_, _, _, h, mi) = fdl_core::time::civil(secs);
    format!("{h:02}:{mi:02}")
}

pub(crate) fn format_sync_time_at(secs: u64, now_secs: u64) -> String {
    let (y, mo, d, h, mi) = fdl_core::time::civil(secs);
    let (ny, nmo, nd, _, _) = fdl_core::time::civil(now_secs);
    if (y, mo, d) == (ny, nmo, nd) {
        format!("{h:02}:{mi:02}")
    } else {
        format!("{mo:02}-{d:02} {h:02}:{mi:02}")
    }
}

fn render_profile_row(
    idx: usize,
    profile: &SyncProfile,
    state: Option<&BackendState>,
    last_outcome: Option<&Result<SyncOutcome, SyncError>>,
    syncing: bool,
    testing: bool,
    any_syncing: bool,
) -> AnyElement {
    let g = geo();
    let id = profile.id.clone();
    let name = display_profile_name(profile);
    let kind_badge = provider_badge_label(&profile.backend);
    let protect_aborted = matches!(last_outcome, Some(Err(SyncError::ProtectAborted { .. })));

    let (lead, status_text, is_err): (Option<AnyElement>, String, bool) = if syncing {
        (Some(Spinner::new(12.).id(("storage-row-spin", idx)).into_any_element()), tr("正在同步…", "Syncing…").to_string(), false)
    } else if testing {
        (Some(Spinner::new(12.).id(("storage-test-spin", idx)).into_any_element()), tr("正在测试连接…", "Testing connection…").to_string(), false)
    } else if let Some(Err(err)) = last_outcome {
        let dot_c = if protect_aborted { color::warning() } else { color::destructive() };
        (Some(StatusDot::new().color(dot_c).into_any_element()), format_sync_error(err), true)
    } else if let Some(st) = state && let Some(err) = &st.last_error {
        (Some(StatusDot::new().color(color::destructive()).into_any_element()), err.clone(), true)
    } else if let Some(ts) = state.and_then(|s| s.last_success_at) {
        let summary = match last_outcome {
            Some(Ok(o)) => Some(format_outcome(o)),
            _ => state.and_then(|s| s.last_summary.as_ref()).map(format_summary),
        };
        let when = format!("{} ({})", format_hhmm(ts), super::ago(ts.saturating_mul(1000)));
        let msg = match summary {
            Some(sum) => crate::localized_format!("上次同步 {} · {}", "Last synced {} · {}", when, sum),
            None => crate::localized_format!("上次同步 {}", "Last synced {}", when),
        };
        (Some(StatusDot::new().color(color::success()).into_any_element()), msg, false)
    } else {
        let msg = if profile.enabled {
            tr("尚未同步", "Not synced yet").to_string()
        } else {
            tr("已停用", "Disabled").to_string()
        };
        (Some(StatusDot::new().color(color::muted_foreground()).into_any_element()), msg, false)
    };

    let id_tog = id.clone();
    let id_sync = id.clone();
    let id_ovr = id.clone();
    let id_test = id.clone();
    let id_edit = id.clone();
    let id_del = id.clone();
    let sec_lh = settings_secondary_lh();

    div()
        .w_full()
        .px(px(g.item_px))
        .py(px(g.item_py))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    switch(SharedString::from(format!("storage-en-{idx}")), profile.enabled)
                        .on_click(move |_, _, cx| toggle_profile_enabled(&id_tog, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(settings_primary_px()))
                                        .line_height(px(settings_primary_lh()))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color::foreground())
                                        .child(crate::ui::ui_text(name)),
                                )
                                .child(Badge::new(kind_badge)),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap(px(6.))
                                .text_size(px(settings_secondary_px()))
                                .line_height(px(sec_lh))
                                .text_color(if is_err { color::destructive() } else { color::muted_foreground() })
                                .children(lead.map(|l| div().h(px(sec_lh)).flex().items_center().child(l)))
                                .child(div().flex_1().min_w_0().child(crate::ui::ui_para(SharedString::from(status_text)))),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            Button::outline(("storage-sync-one", idx))
                                .sized(ButtonSize::Xs)
                                .label(tr("同步", "Sync"))
                                .disabled(any_syncing || testing)
                                .on_click(move |_, window, cx| sync_single_now(&id_sync, false, window, cx)),
                        )
                        .child(
                            Button::outline(("storage-test-one", idx))
                                .sized(ButtonSize::Xs)
                                .label(tr("测试", "Test"))
                                .disabled(any_syncing || testing)
                                .on_click(move |_, _, cx| test_profile_by_id(&id_test, cx)),
                        )
                        .child(
                            Button::ghost(("storage-edit-one", idx))
                                .sized(ButtonSize::Xs)
                                .icon("pen-line")
                                .on_click(move |_, _, cx| open_edit_editor(&id_edit, cx)),
                        )
                        .child(
                            Button::ghost(("storage-del-one", idx))
                                .sized(ButtonSize::Xs)
                                .icon("bin")
                                .on_click(move |_, _, cx| delete_profile(&id_del, cx)),
                        ),
                ),
        )
        .when(protect_aborted, |d| {
            d.child(
                div()
                    .w_full()
                    .pl(px(42.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::outline(("storage-override-protect", idx))
                            .sized(ButtonSize::Xs)
                            .label(tr("确认并执行本次同步", "Override Once & Sync"))
                            .disabled(any_syncing)
                            .on_click(move |_, window, cx| sync_single_now(&id_ovr, true, window, cx)),
                    ),
            )
        })
        .into_any_element()
}

fn render_editor(cx: &mut Context<Workspace>) -> Option<Div> {
    cx.global::<State>().editor.as_ref()?;
    ensure_editor_fields(cx);
    let g = geo();
    let (
        is_new,
        profile,
        oauth_connected,
        oauth_busy,
        oauth_status,
        show_manual_oauth,
        testing,
        f_name,
        f_s3,
        f_dav,
        f_oauth,
    ) = {
        let s = cx.global::<State>();
        let ed = s.editor.as_ref().unwrap();
        let f = ed.fields.as_ref().unwrap();
        (
            ed.is_new,
            ed.profile.clone(),
            ed.oauth_connected,
            ed.oauth_busy,
            ed.oauth_status.clone(),
            ed.show_manual_oauth,
            s.busy_test.as_deref() == Some(ed.profile.id.as_str()),
            f.name.clone(),
            (
                f.s3_endpoint.clone(), f.s3_bucket.clone(), f.s3_region.clone(),
                f.s3_prefix.clone(), f.s3_access_key.clone(), f.s3_secret_key.clone(),
            ),
            (f.dav_url.clone(), f.dav_path.clone(), f.dav_user.clone(), f.dav_pass.clone()),
            (
                f.oauth_client_id.clone(), f.oauth_client_secret.clone(), f.oauth_remote_path.clone(),
                f.onedrive_tenant.clone(), f.dropbox_port.clone(),
                f.oauth_manual_code.clone(), f.oauth_manual_token.clone(),
            ),
        )
    };

    let mut conn_rows: Vec<AnyElement> = vec![
        row(tr("后端名称", "Backend name"), Some(tr("用于区分多个同时启用的同步目标。", "Label used to distinguish simultaneous sync backends.").into()),
            field_control("ed-name", f_name, 260.)).into_any_element(),
        row(tr("启用此后端", "Enable backend"), None,
            switch("ed-enabled", profile.enabled).on_click(|_, _, cx| {
                cx.update_global::<State, _>(|s, _| if let Some(ed) = &mut s.editor { ed.profile.enabled = !ed.profile.enabled; });
                cx.refresh_windows();
            })).into_any_element(),
    ];

    match &profile.backend {
        BackendConfig::S3(c) => {
            let path_style = c.path_style;
            conn_rows.extend([
                row(tr("服务端点 URL", "Endpoint URL"), Some(tr("支持 AWS S3、Cloudflare R2、MinIO、阿里云 OSS、Backblaze B2 等。", "HTTP(S) endpoint URL for AWS S3, Cloudflare R2, MinIO, OSS, or B2.").into()),
                    field_control("ed-s3-ep", f_s3.0, 260.)).into_any_element(),
                row(tr("存储桶", "Bucket"), None, field_control("ed-s3-bucket", f_s3.1, 260.)).into_any_element(),
                row(tr("区域", "Region"), Some(tr("留空默认 us-east-1；R2 可填 auto。", "Defaults to us-east-1 when empty; use auto for Cloudflare R2.").into()),
                    field_control("ed-s3-region", f_s3.2, 260.)).into_any_element(),
                row(tr("路径前缀（可选）", "Prefix (optional)"), None, field_control("ed-s3-prefix", f_s3.3, 260.)).into_any_element(),
                row("Access Key ID", None, field_control("ed-s3-ak", f_s3.4, 260.)).into_any_element(),
                row("Secret Access Key", Some(tr("保存于系统钥匙串，不写入明文配置文件。", "Stored in the OS keychain, never written in plain text.").into()),
                    field_control("ed-s3-sk", f_s3.5, 260.)).into_any_element(),
                row(tr("路径风格 URL", "Path-style URLs"), None,
                    switch("ed-s3-ps", path_style).on_click(|_, _, cx| {
                        cx.update_global::<State, _>(|s, _| if let Some(ed) = &mut s.editor && let BackendConfig::S3(c) = &mut ed.profile.backend { c.path_style = !c.path_style; });
                        cx.refresh_windows();
                    })).into_any_element(),
            ]);
        }
        BackendConfig::WebDav(_) => {
            conn_rows.extend([
                row(tr("服务器地址", "Server URL"), Some(tr("Nextcloud、坚果云或 NAS 提供的 WebDAV 地址。", "WebDAV endpoint URL from Nextcloud, Nutstore, or your NAS.").into()),
                    field_control("ed-dav-url", f_dav.0, 260.)).into_any_element(),
                row(tr("远端目录", "Remote path"), None, field_control("ed-dav-path", f_dav.1, 260.)).into_any_element(),
                row(tr("用户名", "Username"), None, field_control("ed-dav-user", f_dav.2, 260.)).into_any_element(),
                row(tr("密码", "Password"), Some(tr("保存于系统钥匙串；建议使用应用专用密码。", "Stored in the OS keychain; an app-specific password is recommended.").into()),
                    field_control("ed-dav-pass", f_dav.3, 260.)).into_any_element(),
            ]);
        }
        BackendConfig::GoogleDrive(c) => {
            let use_app_data = c.use_app_data;
            let email = c.account_email.clone();
            conn_rows.extend([
                row("Google OAuth Client ID", Some(tr("使用你自己的 Google Cloud 桌面应用 Client ID（本地直连 OAuth2 + PKCE，无需中转服务器）。", "Your own Google Cloud Desktop OAuth Client ID (direct local OAuth2 + PKCE, no relay server).").into()),
                    field_control("ed-oauth-cid", f_oauth.0, 260.)).into_any_element(),
                row("Client Secret", Some(tr("Google 桌面应用 OAuth 客户端通常需要填写；保存于系统钥匙串。", "Usually required by Google Desktop OAuth clients; stored in keychain.").into()),
                    field_control("ed-oauth-cs", f_oauth.1, 260.)).into_any_element(),
                row(tr("远端目录", "Remote path"), None, field_control("ed-oauth-path", f_oauth.2, 260.)).into_any_element(),
                row(tr("使用隐藏应用数据区 (appDataFolder)", "Use hidden appDataFolder"), Some(tr("开启后数据存放在 Google Drive 隐藏应用空间，不在“我的云端硬盘”显示。", "Stores files in Google Drive’s hidden appDataFolder instead of My Drive.").into()),
                    switch("ed-gd-appdata", use_app_data).on_click(|_, _, cx| {
                        cx.update_global::<State, _>(|s, _| if let Some(ed) = &mut s.editor && let BackendConfig::GoogleDrive(c) = &mut ed.profile.backend { c.use_app_data = !c.use_app_data; c.root_folder_id.clear(); });
                        cx.refresh_windows();
                    })).into_any_element(),
                render_oauth_controls(oauth_connected, oauth_busy, &email, show_manual_oauth, f_oauth.5, f_oauth.6),
            ]);
        }
        BackendConfig::OneDrive(c) => {
            let use_app_folder = c.use_app_folder;
            let email = c.account_email.clone();
            conn_rows.extend([
                row("Microsoft Client ID", Some(tr("填写 Microsoft Entra ID 公共客户端应用 ID（启用 http://localhost 重定向 URI）。", "Microsoft Entra ID public client Application ID with http://localhost redirect URI.").into()),
                    field_control("ed-oauth-cid", f_oauth.0, 260.)).into_any_element(),
                row(tr("租户 (Tenant)", "Tenant"), Some(tr("个人与工作账号填 common，仅个人账号填 consumers。", "Use common for personal & work accounts, or consumers for personal only.").into()),
                    field_control("ed-od-tenant", f_oauth.3, 260.)).into_any_element(),
                row(tr("远端目录", "Remote path"), None, field_control("ed-oauth-path", f_oauth.2, 260.)).into_any_element(),
                row(tr("使用应用专用目录 (AppFolder)", "Use AppFolder"), Some(tr("开启后仅申请应用专用目录权限，隔离性更强。", "Restricts access to the dedicated OneDrive AppFolder.").into()),
                    switch("ed-od-appfolder", use_app_folder).on_click(|_, _, cx| {
                        cx.update_global::<State, _>(|s, _| if let Some(ed) = &mut s.editor && let BackendConfig::OneDrive(c) = &mut ed.profile.backend { c.use_app_folder = !c.use_app_folder; });
                        cx.refresh_windows();
                    })).into_any_element(),
                render_oauth_controls(oauth_connected, oauth_busy, &email, show_manual_oauth, f_oauth.5, f_oauth.6),
            ]);
        }
        BackendConfig::Dropbox(c) => {
            let email = c.account_email.clone();
            conn_rows.extend([
                row("Dropbox App Key", Some(tr("在 Dropbox App Console 注册的应用 Key（配置 http://127.0.0.1:53682/callback 或使用手动授权码）。", "Dropbox App Key (register http://127.0.0.1:53682/callback or use manual authorization code).").into()),
                    field_control("ed-oauth-cid", f_oauth.0, 260.)).into_any_element(),
                row(tr("远端目录（可选）", "Remote path (optional)"), None, field_control("ed-oauth-path", f_oauth.2, 260.)).into_any_element(),
                row(tr("回调端口", "Callback port"), Some(tr("默认 53682；填 0 时直接使用手动授权码流程。", "Defaults to 53682; set to 0 to always use manual code paste.").into()),
                    field_control("ed-db-port", f_oauth.4, 120.)).into_any_element(),
                render_oauth_controls(oauth_connected, oauth_busy, &email, show_manual_oauth, f_oauth.5, f_oauth.6),
            ]);
        }
    }

    let sec_lh = settings_secondary_lh();
    let footer = div()
        .w_full()
        .px(px(g.item_px))
        .py(px(g.item_py))
        .flex()
        .flex_col()
        .gap(px(10.))
        .when_some(oauth_status, |d, fb| {
            let (dot_c, txt_c, msg) = match fb {
                Feedback::Ok(m) => (color::success(), color::foreground(), m),
                Feedback::Err(m) => (color::destructive(), color::destructive(), m),
            };
            d.child(
                div().w_full().flex().items_start().gap(px(8.))
                    .child(div().h(px(sec_lh)).flex().items_center().child(StatusDot::new().color(dot_c)))
                    .child(div().flex_1().min_w_0().text_size(px(settings_secondary_px())).line_height(px(sec_lh)).text_color(txt_c).child(crate::ui::ui_para(SharedString::from(msg)))),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::primary("ed-save")
                        .sized(ButtonSize::Sm)
                        .label(tr("保存后端", "Save Backend"))
                        .disabled(oauth_busy)
                        .on_click(|_, _, cx| save_editor(cx)),
                )
                .child(
                    Button::outline("ed-test")
                        .sized(ButtonSize::Sm)
                        .label(if testing { tr("正在测试…", "Testing…") } else { tr("测试连接", "Test Connection") })
                        .disabled(oauth_busy || testing)
                        .on_click(|_, _, cx| {
                            sync_editor_fields_to_draft(cx);
                            let data = cx.global::<State>().editor.as_ref().map(|ed| {
                                (ed.profile.clone(), ed.oauth_client_secret.clone())
                            });
                            if let Some((p, cs)) = data {
                                run_profile_test(p, Some(cs), true, cx);
                            }
                        }),
                )
                .child(
                    Button::ghost("ed-cancel")
                        .sized(ButtonSize::Sm)
                        .label(tr("取消", "Cancel"))
                        .on_click(|_, _, cx| close_editor(cx)),
                )
                .when(testing || oauth_busy, |d| d.child(Spinner::new(14.).id("ed-busy-spin"))),
        );

    conn_rows.push(footer.into_any_element());

    let title = if is_new {
        tr("添加存储后端", "Add storage backend")
    } else {
        tr("编辑存储后端", "Edit storage backend")
    };
    Some(group("sync-storage-editor", Some(title), conn_rows))
}

fn render_global_settings(cx: &mut Context<Workspace>) -> Div {
    ensure_global_fields(cx);
    let g = geo();
    let (settings, global_passphrase, saved_passphrase, passphrase_feedback, f_enc_pw, f_protect) = {
        let s = cx.global::<State>();
        let f = s.global_fields.as_ref().unwrap();
        (
            s.config.settings.clone(),
            s.global_passphrase.clone(),
            s.saved_passphrase.clone(),
            s.passphrase_feedback.clone(),
            f.enc_passphrase.clone(),
            f.protect_pct.clone(),
        )
    };

    let dir_buttons = div().flex().flex_wrap().gap(px(6.)).children(
        [
            SyncDirection::Bidirectional,
            SyncDirection::IncrementalPushOnly,
            SyncDirection::IncrementalPullOnly,
            SyncDirection::IncrementalPushAndDelete,
            SyncDirection::IncrementalPullAndDelete,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, d)| {
            Button::outline(("gl-dir", i))
                .sized(ButtonSize::Xs)
                .label(direction_label(d))
                .selected(settings.direction == d)
                .on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.direction = d))
        }),
    );

    let conflict_buttons = div().flex().flex_wrap().gap(px(6.)).children(
        [
            ConflictStrategy::SmartMerge,
            ConflictStrategy::KeepBoth,
            ConflictStrategy::KeepNewer,
            ConflictStrategy::KeepLarger,
            ConflictStrategy::KeepLocal,
            ConflictStrategy::KeepRemote,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            Button::outline(("gl-conflict", i))
                .sized(ButtonSize::Xs)
                .label(conflict_label(c))
                .selected(settings.conflict == c)
                .on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.conflict = c))
        }),
    );

    let protect_control = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .children(PROTECT_PRESETS.into_iter().enumerate().map(|(i, pct)| {
            Button::outline(("gl-protect-preset", i))
                .sized(ButtonSize::Xs)
                .label(format!("{pct}%"))
                .selected(settings.protect_modify_percentage == pct)
                .on_click(move |_, _, cx| {
                    update_global_settings(cx, |gs| gs.protect_modify_percentage = pct);
                    let field = cx.global::<State>().global_fields.as_ref().map(|f| f.protect_pct.clone());
                    if let Some(f) = field {
                        f.update(cx, |tf, cx| tf.set_text(&pct.to_string(), cx));
                    }
                })
        }))
        .child(field_control("gl-protect-pct", f_protect, 64.));

    let enc_seg = Segmented::new().named("gl-enc-mode").children([
        Segment::new("gl-enc-none", tr("不加密", "None"))
            .selected(settings.encryption.mode == EncryptionMode::None)
            .on_click(|_, _, cx| update_global_settings(cx, |gs| gs.encryption.mode = EncryptionMode::None)),
        Segment::new("gl-enc-e2ee", tr("端到端加密", "E2EE (XChaCha20)"))
            .selected(settings.encryption.mode == EncryptionMode::OmnE2ee)
            .on_click(|_, _, cx| update_global_settings(cx, |gs| gs.encryption.mode = EncryptionMode::OmnE2ee)),
    ]);

    let save_delay_seg = Segmented::new().named("gl-save-delay").children(SAVE_DELAY_SECS.into_iter().enumerate().map(|(i, sec)| {
        Segment::new(("gl-save-del", i), save_delay_label(sec))
            .selected(settings.sync_on_save_delay_secs == sec)
            .on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.sync_on_save_delay_secs = sec))
    }));

    let auto_seg = Segmented::new().named("gl-auto-sync").children(AUTO_SYNC_MINS.into_iter().enumerate().map(|(i, m)| {
        Segment::new(("gl-auto", i), auto_sync_label(m))
            .selected(settings.auto_sync_mins == m)
            .on_click(move |_, _, cx| update_global_settings(cx, |gs| gs.auto_sync_mins = m))
    }));

    let mut rows: Vec<AnyElement> = vec![
        div()
            .w_full()
            .px(px(g.item_px))
            .py(px(g.item_py))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(settings_primary_px())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("同步方向", "Sync direction")))
            .child(dir_buttons)
            .into_any_element(),
        div()
            .w_full()
            .px(px(g.item_px))
            .py(px(g.item_py))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(settings_primary_px())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("冲突处理策略", "Conflict resolution")))
            .child(conflict_buttons)
            .into_any_element(),
        row(
            tr("大范围变更保护阈值 (%)", "Protect modify percentage (%)"),
            Some(tr("单次同步修改或删除比例达到阈值时自动中止（1–100%，默认 50%），防止误删扩散。", "Aborts sync when deletions or overwrites reach this percentage (1–100%, default 50%).").into()),
            protect_control,
        ).into_any_element(),
        row(
            tr("使用准确的文件修改时间", "Accurate file modification time"),
            Some(tr("上传与下载时保留精确的毫秒级修改时间，提高「保留较新版本」判断准确度。", "Preserves exact file mtime on upload and download for accurate newer-wins comparisons.").into()),
            switch("gl-accurate-mtime", settings.accurate_mtime).on_click(|_, _, cx| {
                update_global_settings(cx, |gs| gs.accurate_mtime = !gs.accurate_mtime);
            }),
        ).into_any_element(),
        row(
            tr("远端加密方式", "Encryption"),
            Some(tr("客户端使用 Argon2id + XChaCha20-Poly1305 加密后再上传，远端无法读取明文。", "Client-side Argon2id + XChaCha20-Poly1305 AEAD encryption before upload.").into()),
            enc_seg,
        ).into_any_element(),
    ];

    if settings.encryption.mode == EncryptionMode::OmnE2ee {
        let pw_dirty = global_passphrase != saved_passphrase;
        let pw_has_saved = !saved_passphrase.is_empty();
        let sec_lh = settings_secondary_lh();
        let pw_control = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(field_control("gl-enc-pw", f_enc_pw, 200.))
            .child(
                Button::outline("gl-enc-pw-save")
                    .sized(ButtonSize::Sm)
                    .label(tr("保存", "Save"))
                    .disabled(global_passphrase.trim().is_empty() || (!pw_dirty && pw_has_saved))
                    .on_click(|_, _, cx| save_global_passphrase(cx)),
            );
        rows.push(
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(row(
                    tr("加密口令", "Encryption passphrase"),
                    Some(tr("仅保存在系统钥匙串。忘记口令将无法解密远端备份，请妥善保管。", "Stored only in the OS keychain. Keep it safe — lost passphrases cannot be recovered.").into()),
                    pw_control,
                ))
                .when_some(passphrase_feedback, |d, fb| {
                    let (dot_c, txt_c, msg) = match fb {
                        Feedback::Ok(m) => (color::success(), color::muted_foreground(), m),
                        Feedback::Err(m) => (color::destructive(), color::destructive(), m),
                    };
                    d.child(
                        div()
                            .w_full()
                            .px(px(g.item_px))
                            .pb(px(g.item_py))
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .child(div().h(px(sec_lh)).flex().items_center().child(StatusDot::new().color(dot_c)))
                            .child(div().flex_1().min_w_0().text_size(px(settings_secondary_px())).line_height(px(sec_lh)).text_color(txt_c).child(crate::ui::ui_para(SharedString::from(msg)))),
                    )
                })
                .into_any_element(),
        );
        rows.push(
            row(
                tr("加密文件名与目录路径", "Encrypt filenames and paths"),
                Some(tr("开启后远端对象路径也会被加密，不暴露笔记标题。", "Also encrypts remote file and folder names so note titles stay private.").into()),
                switch("gl-enc-names", settings.encryption.encrypt_filenames).on_click(|_, _, cx| {
                    update_global_settings(cx, |gs| gs.encryption.encrypt_filenames = !gs.encryption.encrypt_filenames);
                }),
            ).into_any_element(),
        );
    }

    rows.push(
        row(
            tr("保存时自动同步", "Sync on save"),
            Some(tr("保存文档后合并去抖并自动触发后台同步。", "Debounces saves and syncs automatically in the background.").into()),
            switch("gl-sync-save", settings.sync_on_save).on_click(|_, _, cx| {
                update_global_settings(cx, |gs| gs.sync_on_save = !gs.sync_on_save);
            }),
        ).into_any_element(),
    );
    if settings.sync_on_save {
        rows.push(
            row(tr("保存后延迟同步", "Sync-on-save delay"), None, save_delay_seg).into_any_element(),
        );
    }
    rows.push(
        row(tr("定时自动同步", "Auto-sync interval"), None, auto_seg).into_any_element(),
    );
    rows.push(
        row(
            tr("同步 `_` 开头的文件与文件夹", "Sync `_`-prefixed files and folders"),
            Some(tr("关闭后将跳过名称以下划线开头的笔记与文件夹，且不会删除已排除的项目。", "When off, skips files and folders starting with `_` without deleting excluded items.").into()),
            switch("gl-underscore", settings.sync_underscore_items).on_click(|_, _, cx| {
                update_global_settings(cx, |gs| gs.sync_underscore_items = !gs.sync_underscore_items);
            }),
        ).into_any_element(),
    );
    rows.push(
        row(
            tr("在文档顶栏显示上次同步时间", "Show last sync time in document header"),
            Some(tr("在编辑文档时于顶栏路径下方显示同步状态与上次成功同步时间，点击可查看历史记录。", "Shows sync status and last successful sync time below the document breadcrumb; click to view version history.").into()),
            switch("gl-show-status-bar", settings.show_status_bar).on_click(|_, _, cx| {
                update_global_settings(cx, |gs| gs.show_status_bar = !gs.show_status_bar);
            }),
        ).into_any_element(),
    );

    group("sync-storage-global-settings", Some(tr("通用同步设置", "Sync settings")), rows)
}

fn render_oauth_controls(
    connected: bool,
    busy: bool,
    email: &str,
    show_manual: bool,
    f_code: Entity<TextField>,
    f_token: Entity<TextField>,
) -> AnyElement {
    let g = geo();
    let status_badge = if connected {
        if email.is_empty() {
            Badge::new(tr("已授权", "Authorized"))
        } else {
            Badge::new(format!("{} · {email}", tr("已连接", "Connected")))
        }
    } else {
        Badge::outline(tr("未连接", "Not connected"))
    };
    div()
        .w_full()
        .px(px(g.item_px))
        .py(px(g.item_py))
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div().flex().items_center().gap(px(8.))
                        .child(div().text_size(px(settings_primary_px())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("账号授权", "Account authorization")))
                        .child(status_badge),
                )
                .child(
                    div().flex().flex_wrap().items_center().gap(px(6.))
                        .when(!busy, |d| {
                            d.child(
                                Button::primary("ed-oauth-connect")
                                    .sized(ButtonSize::Xs)
                                    .icon("globe")
                                    .label(if connected { tr("重新授权", "Reconnect") } else { tr("在浏览器中连接", "Connect in Browser") })
                                    .on_click(|_, _, cx| start_oauth_connect(cx)),
                            )
                        })
                        .when(busy, |d| {
                            d.child(
                                Button::outline("ed-oauth-cancel")
                                    .sized(ButtonSize::Xs)
                                    .label(tr("取消授权", "Cancel"))
                                    .on_click(|_, _, cx| cancel_oauth_connect(cx)),
                            )
                        })
                        .when(connected && !busy, |d| {
                            d.child(
                                Button::outline("ed-oauth-disconnect")
                                    .sized(ButtonSize::Xs)
                                    .label(tr("断开", "Disconnect"))
                                    .on_click(|_, _, cx| disconnect_oauth(cx)),
                            )
                        })
                        .child(
                            Button::ghost("ed-oauth-manual-toggle")
                                .sized(ButtonSize::Xs)
                                .label(if show_manual { tr("收起手动方式", "Hide Manual") } else { tr("手动授权 / 令牌", "Manual Code / Token") })
                                .on_click(|_, _, cx| {
                                    cx.update_global::<State, _>(|s, _| if let Some(ed) = &mut s.editor { ed.show_manual_oauth = !ed.show_manual_oauth; });
                                    cx.refresh_windows();
                                }),
                        ),
                ),
        )
        .when(show_manual, |d| {
            d.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div().flex().flex_wrap().items_center().gap(px(6.))
                            .child(
                                Button::outline("ed-oauth-manual-open")
                                    .sized(ButtonSize::Xs)
                                    .label(tr("打开手动授权链接", "Open Manual Auth URL"))
                                    .on_click(|_, _, cx| start_manual_oauth_url(cx)),
                            )
                            .child(field_control("ed-oauth-code", f_code, 200.))
                            .child(
                                Button::outline("ed-oauth-exchange")
                                    .sized(ButtonSize::Xs)
                                    .label(tr("兑换授权码", "Exchange Code"))
                                    .disabled(busy)
                                    .on_click(|_, _, cx| exchange_manual_oauth_code(cx)),
                            ),
                    )
                    .child(
                        div().flex().flex_wrap().items_center().gap(px(6.))
                            .child(field_control("ed-oauth-tok", f_token, 260.))
                            .child(
                                Button::outline("ed-oauth-save-rt")
                                    .sized(ButtonSize::Xs)
                                    .label(tr("保存为 Refresh Token", "Save Refresh Token"))
                                    .on_click(|_, _, cx| save_manual_oauth_token(true, cx)),
                            )
                            .child(
                                Button::outline("ed-oauth-save-at")
                                    .sized(ButtonSize::Xs)
                                    .label(tr("保存为 Access Token", "Save Access Token"))
                                    .on_click(|_, _, cx| save_manual_oauth_token(false, cx)),
                            ),
                    ),
            )
        })
        .into_any_element()
}

fn render_transfer(cx: &mut Context<Workspace>) -> Div {
    let g = geo();
    let open = cx.global::<State>().transfer.open;
    let header_row = row(
        tr("导入与导出部分同步设置", "Import & export partial sync settings"),
        Some(tr("按需导出选定后端与选项为 JSON、链接或二维码；默认自动脱敏，且永不导出 OAuth 令牌。", "Export selected backends and options as JSON, URI, or QR code. Secrets are redacted by default and OAuth tokens are never exported.").into()),
        Button::outline("storage-transfer-toggle")
            .sized(ButtonSize::Sm)
            .label(if open { tr("收起", "Hide") } else { tr("展开…", "Open…") })
            .on_click(|_, _, cx| {
                cx.update_global::<State, _>(|s, _| { s.transfer.open = !s.transfer.open; });
                cx.refresh_windows();
            }),
    ).into_any_element();

    if !open {
        return group("sync-storage-transfer", Some(tr("配置迁移", "Settings transfer")), vec![header_row]);
    }
    ensure_transfer_fields(cx);
    let (
        profiles,
        excluded,
        inc_opts,
        inc_enc,
        inc_sec,
        inc_sb,
        qr_uri,
        preview,
        feedback,
        f_pass,
        f_import,
    ) = {
        let s = cx.global::<State>();
        let t = &s.transfer;
        let f = t.fields.as_ref().unwrap();
        (
            s.config.profiles.clone(),
            t.excluded_backends.clone(),
            t.include_sync_options,
            t.include_encryption_settings,
            t.include_secrets,
            t.include_status_bar,
            t.qr_uri.clone(),
            t.import_preview.clone(),
            t.feedback.clone(),
            f.bundle_passphrase.clone(),
            f.import_input.clone(),
        )
    };

    let mut rows: Vec<AnyElement> = vec![header_row];

    if !profiles.is_empty() {
        let backend_checks = div().w_full().flex().flex_wrap().gap(px(10.)).children(
            profiles.iter().enumerate().map(|(i, p)| {
                let is_on = !excluded.contains(&p.id);
                let pid = p.id.clone();
                div()
                    .id(("tr-bk", i))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_control()
                    .child(Checkbox::new(is_on))
                    .child(div().text_size(px(settings_secondary_px())).text_color(color::foreground()).child(display_profile_name(p)))
                    .on_click(move |_, _, cx| {
                        cx.update_global::<State, _>(|s, _| {
                            if !s.transfer.excluded_backends.remove(&pid) {
                                s.transfer.excluded_backends.insert(pid.clone());
                            }
                        });
                        cx.refresh_windows();
                    })
            }),
        );
        rows.push(
            div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(8.))
                .child(div().text_size(px(settings_primary_px())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("选择要导出的后端", "Select backends to export")))
                .child(backend_checks)
                .into_any_element(),
        );
    }

    let opt_toggle = |id: &'static str, label: &'static str, on: bool, f: fn(&mut TransferState)| {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_control()
            .child(Checkbox::new(on))
            .child(div().text_size(px(settings_secondary_px())).text_color(color::foreground()).child(label))
            .on_click(move |_, _, cx| {
                cx.update_global::<State, _>(|s, _| f(&mut s.transfer));
                cx.refresh_windows();
            })
    };

    rows.push(
        div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(8.))
            .child(
                div().flex().flex_wrap().gap(px(12.))
                    .child(opt_toggle("tr-opt-sync", tr("同步选项", "Sync options"), inc_opts, |t| t.include_sync_options = !t.include_sync_options))
                    .child(opt_toggle("tr-opt-enc", tr("加密设置", "Encryption settings"), inc_enc, |t| t.include_encryption_settings = !t.include_encryption_settings))
                    .child(opt_toggle("tr-opt-sb", tr("顶栏同步状态显示", "Header sync status"), inc_sb, |t| t.include_status_bar = !t.include_status_bar))
                    .child(opt_toggle("tr-opt-sec", tr("包含密钥与密码", "Include credentials"), inc_sec, |t| t.include_secrets = !t.include_secrets)),
            )
            .when(inc_sec, |d| {
                d.child(Notice::new(tr("警告：导出内容将包含 S3/WebDAV 凭据及加密口令（OAuth 令牌永不导出）。建议同时设置下方迁移口令加密保护。", "Warning: Export includes S3/WebDAV secrets and encryption passphrases (OAuth tokens are never exported). Set a transfer passphrase below to encrypt the bundle.")).plain())
            })
            .into_any_element(),
    );

    rows.push(
        row(
            tr("迁移包口令（可选）", "Transfer passphrase (optional)"),
            Some(tr("设置后将用 XChaCha20-Poly1305 加密导出结果；导入加密包时也在此输入口令。", "Encrypts exported JSON/URI with XChaCha20-Poly1305; also used to decrypt imported bundles.").into()),
            field_control("tr-bundle-pass", f_pass, 240.),
        ).into_any_element(),
    );

    rows.push(
        div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(10.))
            .child(
                div().flex().flex_wrap().items_center().gap(px(8.))
                    .child(Button::outline("tr-export-json").sized(ButtonSize::Sm).icon("copy").label(tr("复制 JSON", "Copy JSON")).on_click(|_, _, cx| copy_export_json(cx)))
                    .child(Button::outline("tr-export-uri").sized(ButtonSize::Sm).icon("share").label(tr("复制导入链接", "Copy Import Link")).on_click(|_, _, cx| copy_export_uri(false, cx)))
                    .child(Button::outline("tr-export-qr").sized(ButtonSize::Sm).label(tr("显示二维码", "Show QR Code")).on_click(|_, _, cx| copy_export_uri(true, cx))),
            )
            .when_some(qr_uri, |d, uri| {
                d.child(
                    div().flex().flex_col().items_start().gap(px(8.))
                        .child(super::e2ee::qr(&uri))
                        .child(Button::ghost("tr-hide-qr").sized(ButtonSize::Xs).label(tr("隐藏二维码", "Hide QR Code")).on_click(|_, _, cx| {
                            cx.update_global::<State, _>(|s, _| { s.transfer.qr_uri = None; });
                            cx.refresh_windows();
                        })),
                )
            })
            .into_any_element(),
    );

    rows.push(
        div().w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_col().gap(px(8.))
            .child(div().text_size(px(settings_primary_px())).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("导入配置", "Import settings")))
            .child(
                div().w_full().flex().items_center().gap(px(8.))
                    .child(div().flex_1().min_w_0().child(Field::new("tr-import-input").sized(FieldSize::Sm).w_full().child(div().flex_1().min_w_0().child(f_import))))
                    .child(Button::outline("tr-preview").sized(ButtonSize::Sm).label(tr("预览导入", "Preview")).on_click(|_, _, cx| preview_import(cx))),
            )
            .when_some(preview, |d, pv| {
                let names: Vec<String> = pv.profiles.iter().map(|p| format!("{} ({})", if p.name.is_empty() { p.backend.kind_name() } else { p.name.as_str() }, p.backend.kind_name())).collect();
                let target_desc = if names.is_empty() {
                    tr("通用同步设置", "Sync settings").to_string()
                } else {
                    names.join("、")
                };
                let desc = crate::localized_format!(
                    "将导入 {} 个后端：{}。含凭据：{} · 已加密：{}。现有同名后端若未包含凭据将自动保留原钥匙串密钥。",
                    "{} backend(s): {}. Includes secrets: {} · Encrypted: {}. Existing keychain secrets are preserved when redacted.",
                    pv.profiles.len(),
                    target_desc,
                    if pv.includes_secrets { tr("是", "Yes") } else { tr("否", "No") },
                    if pv.was_encrypted { tr("是", "Yes") } else { tr("否", "No") }
                );
                d.child(
                    Notice::new(desc)
                        .title(tr("确认导入配置", "Confirm import"))
                        .action(Button::primary("tr-apply-import").sized(ButtonSize::Sm).label(tr("确认导入", "Apply Import")).on_click(|_, _, cx| apply_import_preview(cx)))
                        .action(Button::ghost("tr-cancel-import").sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(|_, _, cx| {
                            cx.update_global::<State, _>(|s, _| { s.transfer.import_preview = None; });
                            cx.refresh_windows();
                        })),
                )
            })
            .when_some(feedback, |d, fb| {
                let sec_lh = settings_secondary_lh();
                let (dot_c, txt_c, msg) = match fb {
                    Feedback::Ok(m) => (color::success(), color::foreground(), m),
                    Feedback::Err(m) => (color::destructive(), color::destructive(), m),
                };
                d.child(
                    div().w_full().flex().items_start().gap(px(8.))
                        .child(div().h(px(sec_lh)).flex().items_center().child(StatusDot::new().color(dot_c)))
                        .child(div().flex_1().min_w_0().text_size(px(settings_secondary_px())).line_height(px(sec_lh)).text_color(txt_c).child(crate::ui::ui_para(SharedString::from(msg)))),
                )
            })
            .into_any_element(),
    );

    group("sync-storage-transfer", Some(tr("配置迁移", "Settings transfer")), rows)
}

pub fn render_storage_page(cx: &mut Context<Workspace>) -> Div {
    ensure_state(cx);
    let g = geo();
    let dir = library_dir(cx);
    let (config, states, last_outcomes, busy_sync, busy_backends, busy_test, notice) = {
        let s = cx.global::<State>();
        (
            s.config.clone(),
            s.states.clone(),
            s.last_outcomes.clone(),
            s.busy_sync,
            s.busy_backends.clone(),
            s.busy_test.clone(),
            s.notice.clone(),
        )
    };
    let enabled_count = config.enabled_profiles().len();
    let vault_mismatch = enabled_count > 0 && !config.matches_vault(&dir);

    let add_bar = div()
        .w_full()
        .px(px(g.item_px))
        .py(px(g.item_py))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(
                    Button::primary("storage-sync-all")
                        .sized(ButtonSize::Sm)
                        .label(if busy_sync { tr("正在同步…", "Syncing…") } else { tr("全部同步", "Sync All") })
                        .disabled(busy_sync || enabled_count == 0)
                        .on_click(|_, window, cx| sync_all_now(window, cx)),
                )
                .when(busy_sync, |d| d.child(Spinner::new(14.).id("storage-sync-all-spin"))),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(Button::outline("add-bk-s3").sized(ButtonSize::Xs).icon("plus").label("S3").on_click(|_, _, cx| open_new_editor(BackendConfig::S3(S3Config::default()), cx)))
                .child(Button::outline("add-bk-dav").sized(ButtonSize::Xs).icon("plus").label("WebDAV").on_click(|_, _, cx| open_new_editor(BackendConfig::WebDav(WebDavConfig::default()), cx)))
                .child(Button::outline("add-bk-gd").sized(ButtonSize::Xs).icon("plus").label("Google Drive").on_click(|_, _, cx| open_new_editor(BackendConfig::GoogleDrive(GoogleDriveConfig::default()), cx)))
                .child(Button::outline("add-bk-od").sized(ButtonSize::Xs).icon("plus").label("OneDrive").on_click(|_, _, cx| open_new_editor(BackendConfig::OneDrive(OneDriveConfig::default()), cx)))
                .child(Button::outline("add-bk-db").sized(ButtonSize::Xs).icon("plus").label("Dropbox").on_click(|_, _, cx| open_new_editor(BackendConfig::Dropbox(DropboxConfig::default()), cx))),
        );

    let mut list_rows: Vec<AnyElement> = vec![add_bar.into_any_element()];
    if config.profiles.is_empty() {
        list_rows.push(
            div()
                .w_full()
                .px(px(g.item_px))
                .py(px(g.item_py))
                .text_size(px(settings_secondary_px()))
                .line_height(px(settings_secondary_lh()))
                .text_color(color::muted_foreground())
                .child(crate::ui::ui_para(SharedString::from(tr(
                    "尚未添加存储后端。可同时启用 S3、WebDAV、Google Drive、OneDrive 与 Dropbox 多个后端同步同一文档库，并可与下方自建 Cloudflare 同步并存。",
                    "No storage backends configured yet. Enable multiple S3, WebDAV, Google Drive, OneDrive, and Dropbox backends simultaneously alongside self-hosted Cloudflare sync below.",
                ))))
                .into_any_element(),
        );
    } else {
        for (i, p) in config.profiles.iter().enumerate() {
            list_rows.push(render_profile_row(
                i,
                p,
                states.get(&p.id),
                last_outcomes.get(&p.id),
                busy_backends.contains(&p.id),
                busy_test.as_deref() == Some(p.id.as_str()),
                busy_sync,
            ));
        }
    }

    let editor = render_editor(cx);
    let global_settings = render_global_settings(cx);
    let transfer = render_transfer(cx);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(g.section_gap))
        .when(vault_mismatch, |d| {
            d.child(
                Notice::new(tr(
                    "当前文档库与已配置的同步目录不同，已暂停自动同步；确认后可更新为当前文档库。",
                    "The active library differs from the configured sync directory. Auto-sync is paused until updated.",
                ))
                .action(
                    Button::outline("storage-fix-vault")
                        .sized(ButtonSize::Sm)
                        .label(tr("更新为当前文档库", "Use Current Library"))
                        .on_click(|_, _, cx| update_vault_path_to_current(cx)),
                ),
            )
        })
        .when_some(notice, |d, fb| {
            let text = match fb {
                Feedback::Ok(m) | Feedback::Err(m) => m,
            };
            d.child(
                Notice::new(text).action(
                    Button::ghost("storage-dismiss-notice")
                        .sized(ButtonSize::Sm)
                        .label(tr("知道了", "OK"))
                        .on_click(|_, _, cx| {
                            cx.update_global::<State, _>(|s, _| { s.notice = None; });
                            cx.refresh_windows();
                        }),
                ),
            )
        })
        .child(group("sync-storage-backends", Some(tr("存储后端", "Storage backends")), list_rows))
        .children(editor)
        .child(global_settings)
        .child(transfer)
}

#[cfg(test)]
mod tests {
    use super::{
        backoff_secs, build_status_snapshot, due_auto_sync_ids, format_hhmm, format_outcome, format_summary,
        has_any_auto_sync, sync_on_save_targets,
    };
    use fdl_core::remote::s3::S3Config;
    use fdl_core::remote::storage_sync::{
        BackendConfig, BackendState, GlobalSyncSettings, MULTI_CONFIG_VERSION, MultiSyncConfig, ProtectSide, SyncError,
        SyncOutcome, SyncProfile, SyncSummary,
    };
    use fdl_core::remote::webdav::WebDavConfig;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn summary_and_outcome_format_deltas() {
        assert_eq!(format_summary(&SyncSummary::default()), "Already up to date");
        let s = SyncSummary { uploaded: 2, downloaded: 1, deleted_local: 0, deleted_remote: 1, conflicts: 1, unchanged: 5 };
        assert_eq!(format_summary(&s), "Uploaded 2 · Downloaded 1 · Deleted remotely 1 · Conflicts 1");
        let o = SyncOutcome { summary: SyncSummary::default(), merged: 3, skipped: 0, local_mutated: true, remote_mutated: true };
        assert_eq!(format_outcome(&o), "Merged 3");
    }

    #[test]
    fn sync_on_save_and_auto_sync_respect_global_settings_and_per_backend_backoff() {
        let mut s3 = S3Config::default();
        s3.endpoint = "https://s3.example.com".into();
        s3.bucket = "notes".into();
        s3.access_key = "ak".into();
        s3.secret_key = "sk".into();
        let mut p1 = SyncProfile::new("S3", BackendConfig::S3(s3));
        p1.id = "b1".into();

        let mut dav = WebDavConfig::default();
        dav.url = "https://dav.example.com/dav".into();
        let mut p2 = SyncProfile::new("DAV", BackendConfig::WebDav(dav));
        p2.id = "b2".into();

        let mut p3 = SyncProfile::new("Off", BackendConfig::WebDav(WebDavConfig {
            url: "https://off.example.com/dav".into(),
            ..Default::default()
        }));
        p3.id = "b3".into();
        p3.enabled = false;

        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: String::new(),
            settings: GlobalSyncSettings {
                auto_sync_mins: 5,
                sync_on_save: true,
                sync_on_save_delay_secs: 10,
                ..Default::default()
            },
            profiles: vec![p1, p2, p3],
        };
        assert!(has_any_auto_sync(&cfg));
        let mut backoff = BTreeMap::new();
        assert_eq!(sync_on_save_targets(&cfg, &backoff, 1000), Some((10, vec!["b1".into(), "b2".into()])));
        backoff.insert("b2".into(), 1000 + backoff_secs(1));
        assert_eq!(sync_on_save_targets(&cfg, &backoff, 1010), Some((10, vec!["b1".into()])));

        let mut ticks = BTreeMap::new();
        ticks.insert("b1".into(), 1000);
        ticks.insert("b2".into(), 1000);
        assert!(due_auto_sync_ids(&cfg, &ticks, &backoff, 1200).is_empty());
        assert_eq!(due_auto_sync_ids(&cfg, &ticks, &backoff, 1300), vec!["b1".to_string(), "b2".to_string()]);
        backoff.insert("b1".into(), 1400);
        assert_eq!(due_auto_sync_ids(&cfg, &ticks, &backoff, 1350), vec!["b2".to_string()]);

        cfg.settings.sync_on_save = false;
        assert_eq!(sync_on_save_targets(&cfg, &BTreeMap::new(), 2000), None);
        cfg.settings.auto_sync_mins = 0;
        assert!(!has_any_auto_sync(&cfg));
        assert!(due_auto_sync_ids(&cfg, &ticks, &BTreeMap::new(), 2000).is_empty());
    }

    #[test]
    fn status_snapshot_aggregates_multiple_backends_and_protect_state() {
        let p1 = SyncProfile { id: "a".into(), name: "R2".into(), enabled: true, ..Default::default() };
        let p2 = SyncProfile { id: "b".into(), name: "Drive".into(), enabled: true, backend: BackendConfig::GoogleDrive(Default::default()) };
        let p3 = SyncProfile { id: "c".into(), name: "Off".into(), enabled: false, ..Default::default() };
        let mut cfg = MultiSyncConfig {
            version: MULTI_CONFIG_VERSION,
            vault_path: String::new(),
            settings: GlobalSyncSettings { show_status_bar: false, ..Default::default() },
            profiles: vec![p1, p2, p3],
        };
        let mut states = BTreeMap::new();
        states.insert("a".into(), BackendState { last_success_at: Some(1_700_000_000), ..Default::default() });
        states.insert("b".into(), BackendState { last_success_at: Some(1_700_000_500), ..Default::default() });
        let mut outcomes = BTreeMap::new();
        outcomes.insert("b".into(), Err(SyncError::ProtectAborted { side: ProtectSide::Local, affected: 8, total: 10, percent: 80, threshold: 50, deletes: 8, overwrites: 0 }));
        let busy = BTreeSet::new();

        assert!(build_status_snapshot(&cfg, &states, &outcomes, &busy).is_none());
        cfg.settings.show_status_bar = true;
        let snap = build_status_snapshot(&cfg, &states, &outcomes, &busy).unwrap();
        assert_eq!(snap.enabled_count, 2);
        assert_eq!(snap.latest_success_at, Some(1_700_000_500));
        assert!(snap.any_error);
        assert!(snap.any_protect_aborted);
        assert!(!snap.any_syncing);
        let t = fdl_core::time::local_to_unix(2026, 12, 5, 9, 7) as u64;
        assert_eq!(format_hhmm(t), "09:07");
        let same_day = fdl_core::time::local_to_unix(2026, 12, 5, 18, 0) as u64;
        let next_day = fdl_core::time::local_to_unix(2026, 12, 6, 8, 0) as u64;
        assert_eq!(super::format_sync_time_at(t, same_day), "09:07");
        assert_eq!(super::format_sync_time_at(t, next_day), "12-05 09:07");
    }
}
