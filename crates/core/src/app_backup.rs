use crate::vfs::PathExt as _;
use crate::zip_io::{self, ZipArchive};
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;
pub const MANIFEST_FILE: &str = "manifest.json";

const SETTINGS_JSON_FILES: &[&str] = &["preferences.json", "shortcuts.json", "settings.json", "emoji.json", "folder-views.json"];
const SETTINGS_OTHER_FILES: &[&str] = &["spelling-words.txt", "board-library.excalidrawlib"];
const BEFORE_IMPORT_PREFIX: &str = "before-import-";
const BEFORE_IMPORT_SUFFIX: &str = ".zip";
const BEFORE_IMPORT_KEEP: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema_version: u32,
    pub app_version: String,
    pub exported_at: u64,
    pub platform: String,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportReport { pub path: PathBuf, pub files: usize, pub themes: usize, pub folders: usize }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BundleSummary {
    pub app_version: String,
    pub exported_at: u64,
    pub platform: String,
    pub has_preferences: bool,
    pub has_shortcuts: bool,
    pub has_layout: bool,
    pub has_emoji: bool,
    pub has_folder_views: bool,
    pub has_spelling_words: bool,
    pub has_board_library: bool,
    pub has_avatar: bool,
    pub theme_count: usize,
    pub folder_count: usize,
    pub existing_folders: usize,
    pub missing_folders: usize,
    pub file_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportOptions { pub include_folders: bool }
impl Default for ImportOptions { fn default() -> Self { Self { include_folders: true } } }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport { pub files_restored: usize, pub themes_restored: usize, pub folders_restored: bool, pub backup_path: Option<PathBuf> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigKind { SettingsJson, SettingsText, Avatar, Theme, FoldersJson }

pub(crate) struct CollectedConfig { pub items: Vec<(String, Vec<u8>, u64)>, pub themes: usize, pub folders: usize }

pub fn default_export_filename() -> String {
    let (y, m, d, ..) = crate::time::civil(crate::time::now());
    format!("oh-my-notes-app-data-{y:04}-{m:02}-{d:02}.zip")
}

pub(crate) fn is_avatar_file(name: &str) -> bool { zip_io::is_safe_leaf(name) && name.starts_with("avatar-") && name.ends_with(".png") }
pub(crate) fn is_theme_file(name: &str) -> bool { zip_io::is_safe_leaf(name) && name.ends_with(".css") }
pub(crate) fn has_existing_config(settings_dir: &Path, folders_file: &Path) -> bool {
    SETTINGS_JSON_FILES.iter().any(|n| settings_dir.join(n).fs_is_file()) || folders_file.fs_is_file()
}

pub(crate) fn classify_config_path(rel: &str) -> Option<ConfigKind> {
    if rel == "folders.json" { return Some(ConfigKind::FoldersJson) }
    let leaf = rel.strip_prefix("settings/")?;
    if SETTINGS_JSON_FILES.contains(&leaf) { Some(ConfigKind::SettingsJson) }
    else if SETTINGS_OTHER_FILES.contains(&leaf) { Some(ConfigKind::SettingsText) }
    else if is_avatar_file(leaf) { Some(ConfigKind::Avatar) }
    else if let Some(theme) = leaf.strip_prefix("themes/") && is_theme_file(theme) { Some(ConfigKind::Theme) }
    else { None }
}

pub(crate) fn validate_config_bytes(display_key: &str, rel: &str, kind: ConfigKind, bytes: &[u8]) -> Result<()> {
    match kind {
        ConfigKind::SettingsJson | ConfigKind::FoldersJson => {
            let _: serde_json::Value = serde_json::from_slice(bytes).with_context(|| format!("备份中的 {display_key} JSON 格式无效"))?;
        }
        ConfigKind::SettingsText => {
            let text = std::str::from_utf8(bytes).with_context(|| format!("备份中的 {display_key} 不是有效的 UTF-8 文本"))?;
            if rel == "settings/board-library.excalidrawlib" {
                let _: serde_json::Value = serde_json::from_str(text).with_context(|| format!("备份中的 {display_key} JSON 格式无效"))?;
            }
        }
        ConfigKind::Theme => { let _ = std::str::from_utf8(bytes).with_context(|| format!("备份中的主题 {display_key} 不是有效的 UTF-8 文本"))?; }
        ConfigKind::Avatar => {}
    }
    Ok(())
}

pub(crate) fn sanitize_folders_json(bytes: &[u8]) -> Result<(Vec<u8>, usize)> {
    let mut val: serde_json::Value = serde_json::from_slice(bytes).context("folders.json 格式无效")?;
    let mut count = 0usize;
    if let Some(arr) = val.get_mut("folders").and_then(serde_json::Value::as_array_mut) {
        count = arr.len();
        for item in arr { if let Some(obj) = item.as_object_mut() { obj.remove("bookmark"); } }
    }
    Ok((serde_json::to_vec_pretty(&val)?, count))
}

fn count_folders_in_json(bytes: &[u8]) -> Result<(usize, usize, usize)> {
    let val: serde_json::Value = serde_json::from_slice(bytes).context("folders.json 格式无效")?;
    let Some(arr) = val.get("folders").and_then(serde_json::Value::as_array) else { return Ok((0, 0, 0)) };
    let (mut existing, mut missing) = (0, 0);
    for item in arr {
        let Some(p) = item.get("path").and_then(serde_json::Value::as_str) else { continue };
        if Path::new(p).fs_is_dir() { existing += 1; } else { missing += 1; }
    }
    Ok((arr.len(), existing, missing))
}

pub(crate) fn collect_config(settings_dir: &Path, folders_file: &Path, max_bytes: u64, now: u64) -> Result<CollectedConfig> {
    let (mut items, mut themes, mut folders) = (Vec::new(), 0usize, 0usize);
    let mut push = |rel: String, path: &Path| -> Result<()> {
        if path.fs_is_file() {
            items.push((rel, crate::store::read_bounded(path, max_bytes)?, crate::vfs::file_times(path).map_or(now, |(_, m)| m)));
        }
        Ok(())
    };
    for name in SETTINGS_JSON_FILES.iter().chain(SETTINGS_OTHER_FILES.iter()) { push(format!("settings/{name}"), &settings_dir.join(name))?; }
    if let Some(avatar) = crate::vfs::read(settings_dir.join("preferences.json")).ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("profile_avatar")?.as_str().map(|s| s.trim().to_string()))
        .filter(|n| is_avatar_file(n))
    {
        push(format!("settings/{avatar}"), &settings_dir.join(&avatar))?;
    }
    if let Ok(rd) = crate::vfs::read_dir(settings_dir.join("themes")) {
        let mut theme_files: Vec<(String, PathBuf)> = rd.flatten().filter_map(|e| {
            let (p, n) = (e.path(), e.file_name().to_string_lossy().into_owned());
            (p.fs_is_file() && is_theme_file(&n)).then_some((n, p))
        }).collect();
        theme_files.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, p) in theme_files { push(format!("settings/themes/{name}"), &p)?; themes += 1; }
    }
    if folders_file.fs_is_file() {
        let raw = crate::store::read_bounded(folders_file, max_bytes)?;
        if let Ok((clean, count)) = sanitize_folders_json(&raw) {
            items.push(("folders.json".into(), clean, crate::vfs::file_times(folders_file).map_or(now, |(_, m)| m)));
            folders = count;
        }
    }
    Ok(CollectedConfig { items, themes, folders })
}

pub(crate) fn apply_config_entries(
    entries: &BTreeMap<String, (ConfigKind, Vec<u8>)>,
    settings_dir: &Path,
    folders_file: &Path,
    include_folders: bool,
    transform_prefs: impl Fn(&[u8]) -> Result<Vec<u8>>,
    transform_folders: impl Fn(&[u8]) -> Result<Vec<u8>>,
) -> Result<(usize, usize, bool)> {
    crate::vfs::create_dir_all(settings_dir)?;
    let incoming_avatar = entries.iter().find_map(|(k, (kind, _))| (*kind == ConfigKind::Avatar).then(|| k.strip_prefix("settings/").unwrap_or(k)));
    if let Some(keep) = incoming_avatar && let Ok(rd) = crate::vfs::read_dir(settings_dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if is_avatar_file(&n) && n != keep { let _ = crate::vfs::remove_file(e.path()); }
        }
    }
    let (mut files_restored, mut themes_restored, mut folders_restored) = (0, 0, false);
    for (key, (kind, bytes)) in entries {
        match kind {
            ConfigKind::FoldersJson => {
                if !include_folders { continue; }
                let out = transform_folders(bytes)?;
                if let Some(p) = folders_file.parent() { crate::vfs::create_dir_all(p)?; }
                crate::store::write_atomic(folders_file, &out)?;
                folders_restored = true;
                files_restored += 1;
            }
            ConfigKind::Theme => {
                let dir = settings_dir.join("themes");
                crate::vfs::create_dir_all(&dir)?;
                crate::store::write_atomic(&dir.join(key.strip_prefix("settings/themes/").unwrap_or(key)), bytes)?;
                themes_restored += 1;
                files_restored += 1;
            }
            ConfigKind::SettingsJson if key == "settings/preferences.json" => {
                crate::store::write_atomic(&settings_dir.join("preferences.json"), &transform_prefs(bytes)?)?;
                files_restored += 1;
            }
            ConfigKind::SettingsJson | ConfigKind::SettingsText | ConfigKind::Avatar => {
                crate::store::write_atomic(&settings_dir.join(key.strip_prefix("settings/").unwrap_or(key)), bytes)?;
                files_restored += 1;
            }
        }
    }
    Ok((files_restored, themes_restored, folders_restored))
}

pub fn export_bundle_from(settings_dir: &Path, folders_file: &Path, out: &Path, app_version: &str) -> Result<ExportReport> {
    let now = crate::time::now();
    let cfg = collect_config(settings_dir, folders_file, MAX_BUNDLE_BYTES, now)?;
    let manifest_bytes = serde_json::to_vec_pretty(&Manifest {
        schema_version: SCHEMA_VERSION, app_version: app_version.into(), exported_at: now,
        platform: std::env::consts::OS.into(), files: cfg.items.iter().map(|(k, _, _)| k.clone()).collect(),
    })?;
    let zip = zip_io::pack_bytes(|z| {
        z.add_stored_bytes(MANIFEST_FILE, &manifest_bytes, now)?;
        for (k, v, mtime) in &cfg.items { z.add_bytes(k, v, *mtime)?; }
        Ok(())
    })?;
    if let Some(parent) = out.parent() { crate::vfs::create_dir_all(parent)?; }
    crate::store::write_atomic(out, &zip)?;
    Ok(ExportReport { path: out.to_path_buf(), files: cfg.items.len(), themes: cfg.themes, folders: cfg.folders })
}

fn parse_bundle(bundle: &Path) -> Result<(BundleSummary, BTreeMap<String, (ConfigKind, Vec<u8>)>)> {
    let raw = crate::store::read_bounded(bundle, MAX_BUNDLE_BYTES).with_context(|| format!("读取备份文件失败：{}", bundle.display()))?;
    let mut arc = ZipArchive::open(std::io::Cursor::new(raw.as_slice()), raw.len() as u64).map_err(|e| anyhow::anyhow!("备份文件格式无效：{e}"))?;
    let (mut manifest_entry, mut raw_entries) = (None, Vec::new());
    for entry in arc.entries.clone() {
        if entry.is_dir || entry.is_symlink { continue; }
        let Ok(key) = zip_io::validate_safe_rel_path(&entry.name) else { continue };
        if key == MANIFEST_FILE { manifest_entry = Some(entry); }
        else if let Some(kind) = classify_config_path(&key) { raw_entries.push((key, kind, entry)); }
    }
    let m_entry = manifest_entry.ok_or_else(|| anyhow::anyhow!("这不是有效的 Oh My Notes 应用数据备份（缺少 manifest.json）"))?;
    let manifest: Manifest = serde_json::from_slice(&arc.read_entry_bytes(&m_entry, MAX_BUNDLE_BYTES)?).context("备份清单 manifest.json 已损坏")?;
    anyhow::ensure!(
        manifest.schema_version >= 1 && manifest.schema_version <= SCHEMA_VERSION,
        "此备份由更新版本的 Oh My Notes 导出（schema {}），请先升级应用", manifest.schema_version
    );
    let mut summary = BundleSummary { app_version: manifest.app_version, exported_at: manifest.exported_at, platform: manifest.platform, ..Default::default() };
    let mut entries = BTreeMap::new();
    for (key, kind, entry) in raw_entries {
        let bytes = arc.read_entry_bytes(&entry, MAX_BUNDLE_BYTES)?;
        validate_config_bytes(&key, &key, kind, &bytes)?;
        match kind {
            ConfigKind::SettingsJson => match key.as_str() {
                "settings/preferences.json" => summary.has_preferences = true,
                "settings/shortcuts.json" => summary.has_shortcuts = true,
                "settings/settings.json" => summary.has_layout = true,
                "settings/emoji.json" => summary.has_emoji = true,
                "settings/folder-views.json" => summary.has_folder_views = true,
                _ => {}
            },
            ConfigKind::SettingsText => {
                if key == "settings/board-library.excalidrawlib" { summary.has_board_library = true; }
                else if key == "settings/spelling-words.txt" { summary.has_spelling_words = true; }
            }
            ConfigKind::Avatar => summary.has_avatar = true,
            ConfigKind::Theme => summary.theme_count += 1,
            ConfigKind::FoldersJson => { (summary.folder_count, summary.existing_folders, summary.missing_folders) = count_folders_in_json(&bytes)?; }
        }
        entries.insert(key, (kind, bytes));
    }
    summary.file_count = entries.len();
    anyhow::ensure!(!entries.is_empty(), "备份文件中没有可恢复的应用数据");
    Ok((summary, entries))
}

pub fn inspect_bundle(bundle: &Path) -> Result<BundleSummary> { Ok(parse_bundle(bundle)?.0) }

fn before_import_filename(ts: u64, seq: u32) -> String {
    if seq <= 1 {
        format!("{BEFORE_IMPORT_PREFIX}{ts}{BEFORE_IMPORT_SUFFIX}")
    } else {
        format!("{BEFORE_IMPORT_PREFIX}{ts}-{seq}{BEFORE_IMPORT_SUFFIX}")
    }
}

fn parse_before_import_key(name: &str) -> Option<(u64, u32)> {
    if !zip_io::is_safe_leaf(name) { return None }
    let stem = name.strip_prefix(BEFORE_IMPORT_PREFIX)?.strip_suffix(BEFORE_IMPORT_SUFFIX)?;
    if let Some((ts_str, seq_str)) = stem.split_once('-') {
        let ts = ts_str.parse::<u64>().ok()?;
        let seq = seq_str.parse::<u32>().ok()?;
        Some((ts, seq))
    } else {
        let ts = stem.parse::<u64>().ok()?;
        Some((ts, 1))
    }
}

fn next_before_import_path(bdir: &Path, ts: u64) -> Result<PathBuf> {
    let mut max_seq = 0u32;
    if let Ok(rd) = crate::vfs::read_dir(bdir) {
        for entry in rd.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            if let Some((file_ts, seq)) = parse_before_import_key(&name)
                && file_ts == ts
            {
                max_seq = max_seq.max(seq);
            }
        }
    }
    let start = max_seq.saturating_add(1).max(1);
    (start..=9_999u32)
        .map(|seq| bdir.join(before_import_filename(ts, seq)))
        .find(|p| !p.fs_exists())
        .ok_or_else(|| anyhow::anyhow!("同一秒内已存在过多导入前备份文件"))
}

fn prune_before_import_backups(bdir: &Path, keep: usize) {
    let Ok(rd) = crate::vfs::read_dir(bdir) else { return };
    let mut items: Vec<((u64, u32), PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            if ft.is_symlink() || !ft.is_file() { return None }
            let name = e.file_name().to_str()?.to_string();
            let key = parse_before_import_key(&name)?;
            Some((key, e.path()))
        })
        .collect();
    if items.len() <= keep { return }
    items.sort_by_key(|item| std::cmp::Reverse(item.0));
    for (_, path) in items.into_iter().skip(keep) {
        let _ = crate::vfs::remove_file(path);
    }
}

pub fn import_bundle_into(
    bundle: &Path, settings_dir: &Path, folders_file: &Path, backup_dir: Option<&Path>, opts: ImportOptions, app_version: &str,
) -> Result<ImportReport> {
    let (_, entries) = parse_bundle(bundle)?;
    let backup_path = if let Some(bdir) = backup_dir && has_existing_config(settings_dir, folders_file) {
        crate::vfs::create_dir_all(bdir)?;
        let path = next_before_import_path(bdir, crate::time::now())?;
        let _ = export_bundle_from(settings_dir, folders_file, &path, app_version)?;
        prune_before_import_backups(bdir, BEFORE_IMPORT_KEEP);
        Some(path)
    } else { None };
    let (files_restored, themes_restored, folders_restored) = apply_config_entries(
        &entries, settings_dir, folders_file, opts.include_folders, |b| Ok(b.to_vec()), |b| Ok(sanitize_folders_json(b)?.0),
    )?;
    Ok(ImportReport { files_restored, themes_restored, folders_restored, backup_path })
}

pub fn export_bundle(out: &Path, app_version: &str) -> Result<ExportReport> {
    export_bundle_from(&crate::store::Store::settings_dir(), &crate::top_folders::TopFolders::list_file(), out, app_version)
}

pub fn import_bundle(bundle: &Path, opts: ImportOptions, app_version: &str) -> Result<ImportReport> {
    let backup_dir = crate::store::Store::app_data_dir().join("backups");
    import_bundle_into(bundle, &crate::store::Store::settings_dir(), &crate::top_folders::TopFolders::list_file(), Some(&backup_dir), opts, app_version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_test(items: &[(&str, &[u8])]) -> Vec<u8> {
        zip_io::pack_bytes(|z| { for (k, v) in items { z.add_bytes(k, v, 1_700_000_000)?; } Ok(()) }).unwrap()
    }

    #[test]
    fn export_and_import_roundtrip_excludes_secrets_and_creates_safety_backup() {
        let wrap = crate::vfs::TestDir::new("omn-app-backup");
        let (src_settings, src_folders, existing_vault) = (wrap.join("src/settings"), wrap.join("src/folders.json"), wrap.join("vault-a"));
        std::fs::create_dir_all(&existing_vault).unwrap();
        std::fs::create_dir_all(src_settings.join("themes")).unwrap();
        for (rel, body) in [
            ("preferences.json", br#"{"language":"zh","profile_avatar":"avatar-1.png"}"#.as_slice()),
            ("shortcuts.json", br#"{"workspace::NewDoc":"cmd-shift-n"}"#),
            ("settings.json", br#"{"sidebar_width":280.0}"#), ("emoji.json", br#"{"last":"cat"}"#), ("folder-views.json", b"{}"),
            ("spelling-words.txt", b"ohmynotes\n"), ("board-library.excalidrawlib", br#"{"type":"excalidrawlib","version":2,"libraryItems":[]}"#),
            ("avatar-1.png", b"\x89PNG\r\n\x1a\nfake"), ("themes/nord.css", b":root { --theme-name: \"Nord\"; }\n"),
            ("storage-sync.json", br#"{"s3":{"secret_access_key":"SUPER_SECRET"}}"#),
        ] { std::fs::write(src_settings.join(rel), body).unwrap(); }
        std::fs::write(&src_folders, serde_json::to_vec_pretty(&serde_json::json!({
            "v": 1, "active_space": "k1",
            "folders": [{ "key": "k1", "path": existing_vault, "bookmark": "opaque-macos-blob", "space_name": "Work" }, { "key": "k2", "path": wrap.join("vault-missing"), "space_name": "Archive" }]
        })).unwrap()).unwrap();

        let bundle = wrap.join("export.zip");
        let exp = export_bundle_from(&src_settings, &src_folders, &bundle, "0.0.1").unwrap();
        assert_eq!((exp.files, exp.themes, exp.folders), (10, 1, 2));
        assert!(!ZipArchive::open_file(&bundle).unwrap().entries.iter().any(|e| e.name.contains("storage-sync") || e.name.contains("device.json")));

        let s = inspect_bundle(&bundle).unwrap();
        assert!(s.has_preferences && s.has_shortcuts && s.has_layout && s.has_emoji && s.has_folder_views && s.has_spelling_words && s.has_board_library && s.has_avatar);
        assert_eq!((s.theme_count, s.folder_count, s.existing_folders, s.missing_folders), (1, 2, 1, 1));

        let (dst_settings, dst_folders, backup_dir) = (wrap.join("dst/settings"), wrap.join("dst/folders.json"), wrap.join("dst/backups"));
        std::fs::create_dir_all(&dst_settings).unwrap();
        std::fs::write(dst_settings.join("preferences.json"), r#"{"language":"en"}"#).unwrap();
        std::fs::write(dst_settings.join("storage-sync.json"), r#"{"keep":"my-own-secret"}"#).unwrap();
        std::fs::write(dst_settings.join("avatar-old.png"), b"old").unwrap();

        let imp = import_bundle_into(&bundle, &dst_settings, &dst_folders, Some(&backup_dir), ImportOptions { include_folders: true }, "0.0.1").unwrap();
        assert_eq!((imp.files_restored, imp.themes_restored, imp.folders_restored), (10, 1, true));
        assert!(imp.backup_path.as_ref().is_some_and(|p| p.is_file()));
        assert_eq!(std::fs::read_to_string(dst_settings.join("storage-sync.json")).unwrap(), r#"{"keep":"my-own-secret"}"#);
        assert!(!dst_settings.join("avatar-old.png").exists() && dst_settings.join("avatar-1.png").is_file());
        let folders_txt = std::fs::read_to_string(&dst_folders).unwrap();
        assert!(folders_txt.contains("\"space_name\": \"Work\"") && !folders_txt.contains("opaque-macos-blob"));
    }

    #[test]
    fn import_rejects_corrupt_future_and_respects_skip_folders() {
        let wrap = crate::vfs::TestDir::new("omn-app-backup-bad");
        let (dst_settings, dst_folders) = (wrap.join("dst/settings"), wrap.join("dst/folders.json"));
        std::fs::create_dir_all(&dst_settings).unwrap();
        std::fs::write(dst_settings.join("preferences.json"), r#"{"language":"en"}"#).unwrap();

        let corrupt = wrap.join("corrupt.zip");
        std::fs::write(&corrupt, pack_test(&[
            (MANIFEST_FILE, br#"{"schema_version":1,"app_version":"0.0.1","exported_at":1,"platform":"macos","files":["settings/preferences.json"]}"#),
            ("settings/preferences.json", b"{bad-json"),
        ])).unwrap();
        assert!(import_bundle_into(&corrupt, &dst_settings, &dst_folders, None, ImportOptions::default(), "0.0.1").is_err());
        assert_eq!(std::fs::read_to_string(dst_settings.join("preferences.json")).unwrap(), r#"{"language":"en"}"#);

        let future = wrap.join("future.zip");
        std::fs::write(&future, pack_test(&[(MANIFEST_FILE, br#"{"schema_version":99,"app_version":"9.0.0","exported_at":1,"platform":"macos","files":[]}"#)])).unwrap();
        assert!(inspect_bundle(&future).is_err());

        let skip_folders = wrap.join("skip.zip");
        std::fs::write(&skip_folders, pack_test(&[
            (MANIFEST_FILE, br#"{"schema_version":1,"app_version":"0.0.1","exported_at":1,"platform":"macos","files":["settings/preferences.json","folders.json"]}"#),
            ("settings/preferences.json", br#"{"language":"ja"}"#),
            ("folders.json", br#"{"v":1,"folders":[{"key":"k1","path":"/tmp/x"}]}"#),
        ])).unwrap();
        let rep = import_bundle_into(&skip_folders, &dst_settings, &dst_folders, None, ImportOptions { include_folders: false }, "0.0.1").unwrap();
        assert!(!rep.folders_restored && !dst_folders.exists());
        assert_eq!(std::fs::read_to_string(dst_settings.join("preferences.json")).unwrap(), r#"{"language":"ja"}"#);
    }

    #[test]
    fn before_import_backups_handle_same_second_collisions_and_prune_to_five() {
        let wrap = crate::vfs::TestDir::new("omn-app-backup-cap");
        let (dst_settings, dst_folders, backup_dir) = (wrap.join("dst/settings"), wrap.join("dst/folders.json"), wrap.join("dst/backups"));
        std::fs::create_dir_all(&dst_settings).unwrap();
        std::fs::create_dir_all(&backup_dir).unwrap();
        std::fs::write(dst_settings.join("preferences.json"), r#"{"language":"en"}"#).unwrap();
        std::fs::write(backup_dir.join("keep-other.zip"), b"other").unwrap();

        let bundle = wrap.join("in.zip");
        std::fs::write(&bundle, pack_test(&[
            (MANIFEST_FILE, br#"{"schema_version":1,"app_version":"0.0.1","exported_at":1,"platform":"macos","files":["settings/preferences.json"]}"#),
            ("settings/preferences.json", br#"{"language":"zh"}"#),
        ])).unwrap();

        let mut created = Vec::new();
        for _ in 0..7 {
            let rep = import_bundle_into(&bundle, &dst_settings, &dst_folders, Some(&backup_dir), ImportOptions { include_folders: false }, "0.0.1").unwrap();
            let p = rep.backup_path.expect("safety backup path");
            assert!(p.is_file());
            created.push(p);
        }
        let unique: std::collections::HashSet<_> = created.iter().collect();
        assert_eq!(unique.len(), 7);
        let remaining: Vec<_> = std::fs::read_dir(&backup_dir).unwrap().flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.starts_with(BEFORE_IMPORT_PREFIX) && n.ends_with(BEFORE_IMPORT_SUFFIX))
            .collect();
        assert_eq!(remaining.len(), BEFORE_IMPORT_KEEP);
        assert!(created[6].is_file());
        assert!(!created[0].exists());
        assert!(!created[1].exists());
        assert!(backup_dir.join("keep-other.zip").is_file());
    }
}
