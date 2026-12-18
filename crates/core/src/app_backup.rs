use crate::vfs::PathExt as _;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;
pub const MANIFEST_FILE: &str = "manifest.json";

const SETTINGS_JSON_FILES: &[&str] = &[
    "preferences.json",
    "shortcuts.json",
    "settings.json",
    "emoji.json",
    "folder-views.json",
];

const SETTINGS_OTHER_FILES: &[&str] = &[
    "spelling-words.txt",
    "board-library.excalidrawlib",
];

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
pub struct ExportReport {
    pub path: PathBuf,
    pub files: usize,
    pub themes: usize,
    pub folders: usize,
}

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
pub struct ImportOptions {
    pub include_folders: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self { include_folders: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub files_restored: usize,
    pub themes_restored: usize,
    pub folders_restored: bool,
    pub backup_path: Option<PathBuf>,
}

pub fn default_export_filename() -> String {
    let (y, m, d, ..) = crate::time::civil(crate::time::now());
    format!("oh-my-notes-app-data-{y:04}-{m:02}-{d:02}.zip")
}

fn is_safe_leaf(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && name != ".."
}

fn is_avatar_file(name: &str) -> bool {
    is_safe_leaf(name) && name.starts_with("avatar-") && name.ends_with(".png")
}

fn is_theme_file(name: &str) -> bool {
    is_safe_leaf(name) && name.ends_with(".css")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryKind {
    SettingsJson,
    SettingsText,
    Avatar,
    Theme,
    FoldersJson,
}

fn classify_bundle_path(rel: &str) -> Option<EntryKind> {
    if rel == "folders.json" {
        return Some(EntryKind::FoldersJson);
    }
    if let Some(leaf) = rel.strip_prefix("settings/") {
        if SETTINGS_JSON_FILES.contains(&leaf) {
            return Some(EntryKind::SettingsJson);
        }
        if SETTINGS_OTHER_FILES.contains(&leaf) {
            return Some(EntryKind::SettingsText);
        }
        if is_avatar_file(leaf) {
            return Some(EntryKind::Avatar);
        }
        if let Some(theme) = leaf.strip_prefix("themes/") && is_theme_file(theme) {
            return Some(EntryKind::Theme);
        }
    }
    None
}

fn sanitize_folders_json(bytes: &[u8]) -> Result<(Vec<u8>, usize)> {
    let mut val: serde_json::Value = serde_json::from_slice(bytes).context("folders.json 格式无效")?;
    let mut count = 0usize;
    if let Some(arr) = val.get_mut("folders").and_then(serde_json::Value::as_array_mut) {
        count = arr.len();
        for item in arr {
            if let Some(obj) = item.as_object_mut() {
                obj.remove("bookmark");
            }
        }
    }
    let out = serde_json::to_vec_pretty(&val)?;
    Ok((out, count))
}

fn count_folders_in_json(bytes: &[u8]) -> Result<(usize, usize, usize)> {
    let val: serde_json::Value = serde_json::from_slice(bytes).context("folders.json 格式无效")?;
    let Some(arr) = val.get("folders").and_then(serde_json::Value::as_array) else {
        return Ok((0, 0, 0));
    };
    let mut existing = 0usize;
    let mut missing = 0usize;
    for item in arr {
        let Some(p) = item.get("path").and_then(serde_json::Value::as_str) else { continue };
        if Path::new(p).fs_is_dir() { existing += 1; } else { missing += 1; }
    }
    Ok((arr.len(), existing, missing))
}

fn referenced_avatar(settings_dir: &Path) -> Option<String> {
    let bytes = crate::vfs::read(settings_dir.join("preferences.json")).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let name = val.get("profile_avatar")?.as_str()?.trim().to_string();
    is_avatar_file(&name).then_some(name)
}

pub fn export_bundle_from(
    settings_dir: &Path,
    folders_file: &Path,
    out: &Path,
    app_version: &str,
) -> Result<ExportReport> {
    let mut items: Vec<(String, Vec<u8>)> = vec![];
    let mut themes = 0usize;
    let mut folders = 0usize;

    for name in SETTINGS_JSON_FILES.iter().chain(SETTINGS_OTHER_FILES.iter()) {
        let p = settings_dir.join(name);
        if p.fs_is_file() {
            let bytes = crate::store::read_bounded(&p, MAX_BUNDLE_BYTES)?;
            items.push((format!("settings/{name}"), bytes));
        }
    }

    if let Some(avatar) = referenced_avatar(settings_dir) {
        let p = settings_dir.join(&avatar);
        if p.fs_is_file() {
            let bytes = crate::store::read_bounded(&p, MAX_BUNDLE_BYTES)?;
            items.push((format!("settings/{avatar}"), bytes));
        }
    }

    let themes_dir = settings_dir.join("themes");
    if let Ok(rd) = crate::vfs::read_dir(&themes_dir) {
        let mut theme_files: Vec<(String, PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                (p.fs_is_file() && is_theme_file(&name)).then_some((name, p))
            })
            .collect();
        theme_files.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, p) in theme_files {
            let bytes = crate::store::read_bounded(&p, MAX_BUNDLE_BYTES)?;
            items.push((format!("settings/themes/{name}"), bytes));
            themes += 1;
        }
    }

    if folders_file.fs_is_file() {
        let raw = crate::store::read_bounded(folders_file, MAX_BUNDLE_BYTES)?;
        if let Ok((clean, count)) = sanitize_folders_json(&raw) {
            items.push(("folders.json".into(), clean));
            folders = count;
        }
    }

    let manifest = Manifest {
        schema_version: SCHEMA_VERSION,
        app_version: app_version.to_string(),
        exported_at: crate::time::now(),
        platform: std::env::consts::OS.to_string(),
        files: items.iter().map(|(k, _)| k.clone()).collect(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    let mut pack_list: Vec<(&str, &[u8])> = Vec::with_capacity(items.len() + 1);
    pack_list.push((MANIFEST_FILE, &manifest_bytes));
    for (k, v) in &items {
        pack_list.push((k.as_str(), v.as_slice()));
    }
    let zip = crate::siyuan::zip::pack(&pack_list);
    if let Some(parent) = out.parent() {
        crate::vfs::create_dir_all(parent)?;
    }
    crate::store::write_atomic(out, &zip)?;

    Ok(ExportReport {
        path: out.to_path_buf(),
        files: items.len(),
        themes,
        folders,
    })
}

struct ParsedBundle {
    summary: BundleSummary,
    entries: BTreeMap<String, (EntryKind, Vec<u8>)>,
}

fn parse_bundle(bundle: &Path) -> Result<ParsedBundle> {
    let raw = crate::store::read_bounded(bundle, MAX_BUNDLE_BYTES)
        .with_context(|| format!("读取备份文件失败：{}", bundle.display()))?;
    let unpacked = crate::siyuan::zip::files(&raw).map_err(|e| anyhow::anyhow!("备份文件格式无效：{e}"))?;

    let mut map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (rel, bytes) in unpacked {
        if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
            continue;
        }
        let key = rel.to_string_lossy().replace('\\', "/");
        map.insert(key, bytes);
    }

    let manifest_bytes = map
        .get(MANIFEST_FILE)
        .ok_or_else(|| anyhow::anyhow!("这不是有效的 Oh My Notes 应用数据备份（缺少 manifest.json）"))?;
    let manifest: Manifest = serde_json::from_slice(manifest_bytes)
        .context("备份清单 manifest.json 已损坏")?;
    anyhow::ensure!(
        manifest.schema_version >= 1 && manifest.schema_version <= SCHEMA_VERSION,
        "此备份由更新版本的 Oh My Notes 导出（schema {}），请先升级应用",
        manifest.schema_version
    );

    let mut summary = BundleSummary {
        app_version: manifest.app_version,
        exported_at: manifest.exported_at,
        platform: manifest.platform,
        ..Default::default()
    };
    let mut entries: BTreeMap<String, (EntryKind, Vec<u8>)> = BTreeMap::new();

    for (key, bytes) in map {
        if key == MANIFEST_FILE { continue; }
        let Some(kind) = classify_bundle_path(&key) else { continue };
        match kind {
            EntryKind::SettingsJson => {
                let _: serde_json::Value = serde_json::from_slice(&bytes)
                    .with_context(|| format!("备份中的 {key} JSON 格式无效"))?;
                match key.as_str() {
                    "settings/preferences.json" => summary.has_preferences = true,
                    "settings/shortcuts.json" => summary.has_shortcuts = true,
                    "settings/settings.json" => summary.has_layout = true,
                    "settings/emoji.json" => summary.has_emoji = true,
                    "settings/folder-views.json" => summary.has_folder_views = true,
                    _ => {}
                }
            }
            EntryKind::SettingsText => {
                let text = std::str::from_utf8(&bytes)
                    .with_context(|| format!("备份中的 {key} 不是有效的 UTF-8 文本"))?;
                if key == "settings/board-library.excalidrawlib" {
                    let _: serde_json::Value = serde_json::from_str(text)
                        .with_context(|| format!("备份中的 {key} JSON 格式无效"))?;
                    summary.has_board_library = true;
                } else if key == "settings/spelling-words.txt" {
                    summary.has_spelling_words = true;
                }
            }
            EntryKind::Avatar => {
                summary.has_avatar = true;
            }
            EntryKind::Theme => {
                let _ = std::str::from_utf8(&bytes)
                    .with_context(|| format!("备份中的主题 {key} 不是有效的 UTF-8 文本"))?;
                summary.theme_count += 1;
            }
            EntryKind::FoldersJson => {
                let (total, existing, missing) = count_folders_in_json(&bytes)?;
                summary.folder_count = total;
                summary.existing_folders = existing;
                summary.missing_folders = missing;
            }
        }
        entries.insert(key, (kind, bytes));
    }

    summary.file_count = entries.len();
    anyhow::ensure!(!entries.is_empty(), "备份文件中没有可恢复的应用数据");

    Ok(ParsedBundle { summary, entries })
}

pub fn inspect_bundle(bundle: &Path) -> Result<BundleSummary> {
    Ok(parse_bundle(bundle)?.summary)
}

pub fn import_bundle_into(
    bundle: &Path,
    settings_dir: &Path,
    folders_file: &Path,
    backup_dir: Option<&Path>,
    opts: ImportOptions,
    app_version: &str,
) -> Result<ImportReport> {
    let parsed = parse_bundle(bundle)?;

    let backup_path = if let Some(bdir) = backup_dir {
        let has_existing = SETTINGS_JSON_FILES.iter().any(|n| settings_dir.join(n).fs_is_file())
            || folders_file.fs_is_file();
        if has_existing {
            crate::vfs::create_dir_all(bdir)?;
            let path = bdir.join(format!("before-import-{}.zip", crate::time::now()));
            let _ = export_bundle_from(settings_dir, folders_file, &path, app_version)?;
            Some(path)
        } else {
            None
        }
    } else {
        None
    };

    crate::vfs::create_dir_all(settings_dir)?;

    let incoming_avatar = parsed.entries.iter().find_map(|(k, (kind, _))| {
        (*kind == EntryKind::Avatar).then(|| k.strip_prefix("settings/").unwrap_or(k).to_string())
    });
    if let Some(keep) = &incoming_avatar && let Ok(rd) = crate::vfs::read_dir(settings_dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if is_avatar_file(&n) && n != *keep {
                let _ = crate::vfs::remove_file(e.path());
            }
        }
    }

    let mut files_restored = 0usize;
    let mut themes_restored = 0usize;
    let mut folders_restored = false;

    for (key, (kind, bytes)) in &parsed.entries {
        match kind {
            EntryKind::FoldersJson => {
                if !opts.include_folders { continue; }
                let (clean, _) = sanitize_folders_json(bytes)?;
                if let Some(p) = folders_file.parent() {
                    crate::vfs::create_dir_all(p)?;
                }
                crate::store::write_atomic(folders_file, &clean)?;
                folders_restored = true;
                files_restored += 1;
            }
            EntryKind::Theme => {
                let leaf = key.strip_prefix("settings/themes/").unwrap_or(key);
                let dir = settings_dir.join("themes");
                crate::vfs::create_dir_all(&dir)?;
                crate::store::write_atomic(&dir.join(leaf), bytes)?;
                themes_restored += 1;
                files_restored += 1;
            }
            EntryKind::SettingsJson | EntryKind::SettingsText | EntryKind::Avatar => {
                let leaf = key.strip_prefix("settings/").unwrap_or(key);
                crate::store::write_atomic(&settings_dir.join(leaf), bytes)?;
                files_restored += 1;
            }
        }
    }

    Ok(ImportReport {
        files_restored,
        themes_restored,
        folders_restored,
        backup_path,
    })
}

pub fn export_bundle(out: &Path, app_version: &str) -> Result<ExportReport> {
    export_bundle_from(
        &crate::store::Store::settings_dir(),
        &crate::top_folders::TopFolders::list_file(),
        out,
        app_version,
    )
}

pub fn import_bundle(bundle: &Path, opts: ImportOptions, app_version: &str) -> Result<ImportReport> {
    let settings_dir = crate::store::Store::settings_dir();
    let folders_file = crate::top_folders::TopFolders::list_file();
    let backup_dir = crate::store::Store::app_data_dir().join("backups");
    import_bundle_into(bundle, &settings_dir, &folders_file, Some(&backup_dir), opts, app_version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_and_import_roundtrip_excludes_secrets_and_creates_safety_backup() {
        let wrap = crate::vfs::TestDir::new("omn-app-backup");
        let src_settings = wrap.join("src/settings");
        let src_folders = wrap.join("src/folders.json");
        let existing_vault = wrap.join("vault-a");
        let missing_vault = wrap.join("vault-missing");
        std::fs::create_dir_all(&existing_vault).unwrap();
        std::fs::create_dir_all(src_settings.join("themes")).unwrap();

        std::fs::write(src_settings.join("preferences.json"), r#"{"language":"zh","profile_avatar":"avatar-1.png"}"#).unwrap();
        std::fs::write(src_settings.join("shortcuts.json"), r#"{"workspace::NewDoc":"cmd-shift-n"}"#).unwrap();
        std::fs::write(src_settings.join("settings.json"), r#"{"sidebar_width":280.0}"#).unwrap();
        std::fs::write(src_settings.join("emoji.json"), r#"{"last":"cat"}"#).unwrap();
        std::fs::write(src_settings.join("folder-views.json"), r#"{}"#).unwrap();
        std::fs::write(src_settings.join("spelling-words.txt"), "ohmynotes\n").unwrap();
        std::fs::write(src_settings.join("board-library.excalidrawlib"), r#"{"type":"excalidrawlib","version":2,"libraryItems":[]}"#).unwrap();
        std::fs::write(src_settings.join("avatar-1.png"), b"\x89PNG\r\n\x1a\nfake").unwrap();
        std::fs::write(src_settings.join("themes/nord.css"), ":root { --theme-name: \"Nord\"; }\n").unwrap();
        std::fs::write(src_settings.join("storage-sync.json"), r#"{"s3":{"secret_access_key":"SUPER_SECRET"}}"#).unwrap();
        std::fs::write(
            &src_folders,
            serde_json::to_vec_pretty(&serde_json::json!({
                "v": 1,
                "active_space": "k1",
                "folders": [
                    { "key": "k1", "path": existing_vault, "bookmark": "opaque-macos-blob", "space_name": "Work", "space_color": "brand-2" },
                    { "key": "k2", "path": missing_vault, "space_name": "Archive" }
                ],
                "favorites": [{ "folder_key": "k1", "doc_id": "d1", "title": "Home" }]
            })).unwrap(),
        ).unwrap();

        let bundle = wrap.join("export.zip");
        let exp = export_bundle_from(&src_settings, &src_folders, &bundle, "0.0.1").unwrap();
        assert_eq!(exp.themes, 1);
        assert_eq!(exp.folders, 2);
        assert_eq!(exp.files, 10);

        let raw_zip = std::fs::read(&bundle).unwrap();
        let names: Vec<String> = crate::siyuan::zip::files(&raw_zip).unwrap().into_iter().map(|(p, _)| p.to_string_lossy().replace('\\', "/")).collect();
        assert!(!names.iter().any(|n| n.contains("storage-sync")), "secrets must never be exported: {names:?}");
        assert!(!names.iter().any(|n| n.contains("device.json")), "device identity must never be exported");

        let summary = inspect_bundle(&bundle).unwrap();
        assert!(summary.has_preferences && summary.has_shortcuts && summary.has_layout && summary.has_emoji && summary.has_folder_views && summary.has_spelling_words && summary.has_board_library && summary.has_avatar);
        assert_eq!((summary.theme_count, summary.folder_count, summary.existing_folders, summary.missing_folders), (1, 2, 1, 1));

        let dst_settings = wrap.join("dst/settings");
        let dst_folders = wrap.join("dst/folders.json");
        let backup_dir = wrap.join("dst/backups");
        std::fs::create_dir_all(&dst_settings).unwrap();
        std::fs::write(dst_settings.join("preferences.json"), r#"{"language":"en"}"#).unwrap();
        std::fs::write(dst_settings.join("storage-sync.json"), r#"{"keep":"my-own-secret"}"#).unwrap();
        std::fs::write(dst_settings.join("avatar-old.png"), b"old").unwrap();

        let imp = import_bundle_into(&bundle, &dst_settings, &dst_folders, Some(&backup_dir), ImportOptions { include_folders: true }, "0.0.1").unwrap();
        assert_eq!(imp.files_restored, 10);
        assert_eq!(imp.themes_restored, 1);
        assert!(imp.folders_restored);
        assert!(imp.backup_path.as_ref().is_some_and(|p| p.is_file()));

        assert_eq!(std::fs::read_to_string(dst_settings.join("storage-sync.json")).unwrap(), r#"{"keep":"my-own-secret"}"#);
        assert!(!dst_settings.join("avatar-old.png").exists());
        assert!(dst_settings.join("avatar-1.png").is_file());
        assert!(dst_settings.join("themes/nord.css").is_file());
        let restored_folders = std::fs::read_to_string(&dst_folders).unwrap();
        assert!(restored_folders.contains("\"space_name\": \"Work\""));
        assert!(!restored_folders.contains("opaque-macos-blob"));
    }

    #[test]
    fn import_rejects_corrupt_or_untrusted_bundles_without_modifying_existing_config() {
        let wrap = crate::vfs::TestDir::new("omn-app-backup-bad");
        let dst_settings = wrap.join("dst/settings");
        let dst_folders = wrap.join("dst/folders.json");
        std::fs::create_dir_all(&dst_settings).unwrap();
        std::fs::write(dst_settings.join("preferences.json"), r#"{"language":"en"}"#).unwrap();

        let corrupt_zip = wrap.join("corrupt.zip");
        let zip = crate::siyuan::zip::pack(&[
            (MANIFEST_FILE, br#"{"schema_version":1,"app_version":"0.0.1","exported_at":1,"platform":"macos","files":["settings/preferences.json"]}"#),
            ("settings/preferences.json", b"{not-valid-json"),
        ]);
        std::fs::write(&corrupt_zip, zip).unwrap();
        assert!(import_bundle_into(&corrupt_zip, &dst_settings, &dst_folders, None, ImportOptions::default(), "0.0.1").is_err());
        assert_eq!(std::fs::read_to_string(dst_settings.join("preferences.json")).unwrap(), r#"{"language":"en"}"#);

        let future_zip = wrap.join("future.zip");
        let zip2 = crate::siyuan::zip::pack(&[
            (MANIFEST_FILE, br#"{"schema_version":99,"app_version":"9.0.0","exported_at":1,"platform":"macos","files":[]}"#),
        ]);
        std::fs::write(&future_zip, zip2).unwrap();
        assert!(inspect_bundle(&future_zip).is_err());

        let skip_folders_zip = wrap.join("skip-folders.zip");
        let zip3 = crate::siyuan::zip::pack(&[
            (MANIFEST_FILE, br#"{"schema_version":1,"app_version":"0.0.1","exported_at":1,"platform":"macos","files":["settings/preferences.json","folders.json"]}"#),
            ("settings/preferences.json", br#"{"language":"ja"}"#),
            ("folders.json", br#"{"v":1,"folders":[{"key":"k1","path":"/tmp/x"}]}"#),
        ]);
        std::fs::write(&skip_folders_zip, zip3).unwrap();
        let rep = import_bundle_into(&skip_folders_zip, &dst_settings, &dst_folders, None, ImportOptions { include_folders: false }, "0.0.1").unwrap();
        assert!(!rep.folders_restored && !dst_folders.exists());
        assert_eq!(std::fs::read_to_string(dst_settings.join("preferences.json")).unwrap(), r#"{"language":"ja"}"#);
    }
}
