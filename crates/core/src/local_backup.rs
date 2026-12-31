use crate::app_backup::{
    ConfigKind, apply_config_entries, classify_config_path, collect_config, has_existing_config, validate_config_bytes,
};
use crate::vfs::PathExt as _;
use crate::zip_io::{self, ZipArchive, ZipEntry};
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;
pub const MANIFEST_KIND: &str = "local_full_backup";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const BACKUP_PREFIX: &str = "oh-my-notes-backup-";
pub const BACKUP_SUFFIX: &str = ".zip";

const TEMP_PREFIX: &str = ".oh-my-notes-backup-";
const TEMP_SUFFIX: &str = ".tmp";
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CONFIG_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_TOTAL_RESTORE_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const SAFETY_BACKUP_KEEP: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupTrigger { Manual, Auto }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSpaceMeta {
    pub index: usize,
    #[serde(default)]
    pub key: String,
    pub name: String,
    pub original_path: PathBuf,
    pub archive_prefix: String,
    pub file_count: usize,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalBackupManifest {
    pub schema_version: u32,
    pub kind: String,
    pub app_version: String,
    pub created_at: u64,
    pub trigger: BackupTrigger,
    pub platform: String,
    #[serde(default)]
    pub spaces: Vec<BackupSpaceMeta>,
    #[serde(default)]
    pub config_files: Vec<String>,
    pub total_files: usize,
    pub total_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct BackupSpaceInput { pub key: String, pub name: String, pub path: PathBuf }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateBackupReport {
    pub path: PathBuf, pub file_name: String, pub created_at: u64, pub trigger: BackupTrigger,
    pub space_count: usize, pub file_count: usize, pub total_bytes: u64, pub archive_bytes: u64, pub pruned_files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalBackupEntry {
    pub file_name: String, pub path: PathBuf, pub archive_bytes: u64, pub created_at: u64,
    pub trigger: Option<BackupTrigger>, pub app_version: String, pub platform: String,
    pub space_count: usize, pub space_names: Vec<String>, pub file_count: usize,
    pub total_bytes: u64, pub has_config: bool, pub valid: bool, pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalRestoreOptions { pub restore_config: bool, pub create_safety_backup: bool }
impl Default for LocalRestoreOptions { fn default() -> Self { Self { restore_config: true, create_safety_backup: true } } }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredSpaceOutcome { pub name: String, pub original_path: PathBuf, pub restored_path: PathBuf, pub file_count: usize, pub relocated: bool }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalRestoreReport {
    pub spaces: Vec<RestoredSpaceOutcome>, pub total_files: usize, pub config_files_restored: usize,
    pub folders_restored: bool, pub safety_backup_path: Option<PathBuf>,
}

pub fn is_backup_filename(name: &str) -> bool {
    zip_io::is_safe_leaf(name) && name.starts_with(BACKUP_PREFIX) && name.ends_with(BACKUP_SUFFIX) && name.len() > BACKUP_PREFIX.len() + BACKUP_SUFFIX.len()
}

fn canonical_or_plain(p: &Path) -> PathBuf {
    crate::top_folders::plain(p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf()))
}

pub fn backup_filename_for(secs: u64, seq: u32) -> String {
    let (y, m, d, h, mi) = crate::time::civil(secs);
    let s = ((secs as i64 + crate::time::local_offset()).rem_euclid(60)) as u32;
    if seq <= 1 { format!("{BACKUP_PREFIX}{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}{BACKUP_SUFFIX}") }
    else { format!("{BACKUP_PREFIX}{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}-{seq}{BACKUP_SUFFIX}") }
}

fn next_unique_backup_filename(backup_dir: &Path, secs: u64) -> Result<String> {
    let base_name = backup_filename_for(secs, 1);
    let base_key = backup_name_sort_key(&base_name).0;
    let mut max_seq = 0u32;
    if let Ok(rd) = std::fs::read_dir(backup_dir) {
        for entry in rd.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            if !is_backup_filename(&name) { continue }
            let (stem_head, seq) = backup_name_sort_key(&name);
            if stem_head == base_key {
                max_seq = max_seq.max(seq);
            }
        }
    }
    let start = max_seq.saturating_add(1).max(1);
    (start..=9_999u32).map(|seq| backup_filename_for(secs, seq)).find(|n| !backup_dir.join(n).exists())
        .ok_or_else(|| anyhow::anyhow!("备份目录中同一秒内已存在过多备份文件"))
}

struct BackupLockGuard(std::fs::File);

impl Drop for BackupLockGuard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn acquire_backup_lock(backup_dir: &Path) -> Result<BackupLockGuard> {
    std::fs::create_dir_all(backup_dir).with_context(|| format!("创建备份目录失败：{}", backup_dir.display()))?;
    let lock_path = backup_dir.join(".backup.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("打开备份锁文件失败：{}", lock_path.display()))?;
    file.lock().with_context(|| format!("获取备份锁失败：{}", lock_path.display()))?;
    Ok(BackupLockGuard(file))
}

fn backup_name_sort_key(name: &str) -> (String, u32) {
    let stem = name.strip_prefix(BACKUP_PREFIX).and_then(|s| s.strip_suffix(BACKUP_SUFFIX)).unwrap_or(name);
    if stem.len() > 16 && let Some((head, tail)) = stem.rsplit_once('-')
        && head.len() == 15 && head.as_bytes()[8] == b'-' && let Ok(seq) = tail.parse::<u32>()
    {
        return (head.to_string(), seq);
    }
    (stem.to_string(), 1)
}

fn is_junk_file(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini" | "Icon\r" | ".localized" | ".lock")
        || name.starts_with("._") || name.starts_with(".~lock.")
        || (name.starts_with('.') && name.ends_with(".icloud"))
        || (name.starts_with(TEMP_PREFIX) && name.ends_with(TEMP_SUFFIX))
        || [".sqlite-journal", ".sqlite-wal", ".sqlite-shm", "-wal", "-shm", "-journal"].iter().any(|s| name.ends_with(s))
        || name.ends_with(".lock")
}

fn is_skipped_space_dir(rel_parts: &[&str], name: &str) -> bool {
    matches!(name, ".git" | ".hg" | ".svn" | ".Trash" | ".Trashes" | ".fseventsd" | ".Spotlight-V100" | ".TemporaryItems" | "$RECYCLE.BIN" | "System Volume Information")
        || (rel_parts.first() == Some(&crate::store::INTERNAL) && rel_parts.get(1).copied().is_some_and(|sub| {
            matches!(sub, "local" | "cache" | "history-trash" | "moving" | "removed-assets") || sub.starts_with("before-folders-")
        }))
        || (rel_parts.first() == Some(&crate::store::ASSETS) && rel_parts.get(1).copied() == Some("thumbs"))
}

fn is_skipped_internal_file(rel_parts: &[&str]) -> bool {
    rel_parts.first() == Some(&crate::store::INTERNAL) && match rel_parts.get(1).copied() {
        Some("storage-sync.json" | "storage-sync-state.json" | "migration.json" | "migration.json.rejected") if rel_parts.len() == 2 => true,
        Some("local" | "cache" | "history-trash" | "moving" | "removed-assets") => true,
        Some(s) if s.starts_with("before-folders-") => true,
        _ => false,
    }
}

fn checkpoint_or_snapshot_sqlite(path: &Path, temp_files: &mut Vec<PathBuf>) -> Result<Option<PathBuf>> {
    let snap = crate::table::sqlite::checkpoint_or_snapshot_sqlite(path, &crate::vfs::temp_dir())?;
    if let Some(ref tmp) = snap {
        temp_files.push(tmp.clone());
    }
    Ok(snap)
}

struct TempGuard(Vec<PathBuf>);
impl Drop for TempGuard { fn drop(&mut self) { for p in &self.0 { let _ = std::fs::remove_file(p); } } }

fn mtime_secs(meta: &std::fs::Metadata, fallback: u64) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(fallback, |d| d.as_secs())
}

fn walk_space_files(
    space_canon: &Path, dir: &Path, rel_prefix: &str, backup_dir_canon: &Path, other_space_canons: &[PathBuf],
    now: u64, temp_files: &mut Vec<PathBuf>, out: &mut Vec<(String, PathBuf, u64, u64)>,
) -> Result<()> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("读取目录失败：{}", dir.display())),
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    let dir_is_backup_root = dir == backup_dir_canon;
    let sidecar_bases: HashSet<String> = entries.iter().filter_map(|e| {
        let n = e.file_name();
        let base = n.to_str()?.strip_suffix("-wal").or_else(|| n.to_str()?.strip_suffix("-journal"))?;
        Path::new(base).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("sqlite")).then(|| base.to_string())
    }).collect();

    for entry in entries {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() { continue; }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        let path = entry.path();
        let rel = if rel_prefix.is_empty() { name.clone() } else { format!("{rel_prefix}/{name}") };
        let rel_parts: Vec<&str> = rel.split('/').collect();
        if ft.is_dir() {
            if is_skipped_space_dir(&rel_parts, &name) || path == backup_dir_canon || other_space_canons.iter().any(|o| *o != space_canon && path == *o) { continue; }
            walk_space_files(space_canon, &path, &rel, backup_dir_canon, other_space_canons, now, temp_files, out)?;
        } else if ft.is_file() {
            if is_junk_file(&name) || is_skipped_internal_file(&rel_parts) || (dir_is_backup_root && is_backup_filename(&name)) { continue; }
            let src_path = if sidecar_bases.contains(&name) {
                checkpoint_or_snapshot_sqlite(&path, temp_files)?.unwrap_or_else(|| path.clone())
            } else {
                path.clone()
            };
            let meta = if src_path == path { entry.metadata() } else { std::fs::metadata(&src_path) }
                .with_context(|| format!("读取文件信息失败：{}", src_path.display()))?;
            let modified = if src_path == path { mtime_secs(&meta, now) } else { std::fs::metadata(&path).map_or(now, |m| mtime_secs(&m, now)) };
            out.push((rel, src_path, meta.len(), modified));
        }
    }
    Ok(())
}

fn parse_manifest_bytes(bytes: &[u8]) -> Result<LocalBackupManifest> {
    let manifest: LocalBackupManifest = serde_json::from_slice(bytes).context("备份清单 manifest.json 格式无效")?;
    anyhow::ensure!(manifest.kind == MANIFEST_KIND, "不支持的备份类型：{}", manifest.kind);
    anyhow::ensure!(
        manifest.schema_version >= 1 && manifest.schema_version <= SCHEMA_VERSION,
        "此备份由更新版本的 Oh My Notes 创建（schema {}），请先升级应用", manifest.schema_version
    );
    Ok(manifest)
}

pub fn create_backup_from(
    backup_dir: &Path, spaces: &[BackupSpaceInput], settings_dir: &Path, folders_file: &Path,
    trigger: BackupTrigger, max_count: Option<usize>, app_version: &str,
) -> Result<CreateBackupReport> {
    let _lock = acquire_backup_lock(backup_dir)?;
    let (backup_dir_canon, now) = (canonical_or_plain(backup_dir), crate::time::now());
    let (mut valid_spaces, mut seen) = (Vec::new(), HashSet::new());
    for sp in spaces {
        if !sp.path.is_dir() { continue; }
        let canon = canonical_or_plain(&sp.path);
        if canon != backup_dir_canon && seen.insert(canon.clone()) { valid_spaces.push((sp, canon)); }
    }
    let all_space_canons: Vec<PathBuf> = valid_spaces.iter().map(|(_, c)| c.clone()).collect();
    let (mut temp_guard, mut space_items, mut spaces_meta, mut total_files, mut total_bytes) = (TempGuard(Vec::new()), Vec::new(), Vec::new(), 0usize, 0u64);

    for (idx, (sp, space_canon)) in valid_spaces.iter().enumerate() {
        let mut files = Vec::new();
        walk_space_files(space_canon, space_canon, "", &backup_dir_canon, &all_space_canons, now, &mut temp_guard.0, &mut files)?;
        let prefix = format!("spaces/{idx}");
        let mut space_bytes = 0u64;
        for (rel, src_path, size, modified) in files {
            space_bytes = space_bytes.saturating_add(size);
            space_items.push((format!("{prefix}/{rel}"), src_path, size, modified));
        }
        let space_files = space_items.len() - total_files;
        total_files += space_files;
        total_bytes = total_bytes.saturating_add(space_bytes);
        spaces_meta.push(BackupSpaceMeta { index: idx, key: sp.key.clone(), name: sp.name.clone(), original_path: sp.path.clone(), archive_prefix: prefix, file_count: space_files, total_bytes: space_bytes });
    }

    let cfg = collect_config(settings_dir, folders_file, MAX_CONFIG_FILE_BYTES, now)?;
    let config_files: Vec<String> = cfg.items.iter().map(|(rel, _, _)| format!("config/{rel}")).collect();
    total_files += config_files.len();
    total_bytes = total_bytes.saturating_add(cfg.items.iter().map(|(_, b, _)| b.len() as u64).sum());
    anyhow::ensure!(!spaces_meta.is_empty() || !config_files.is_empty(), "没有可备份的笔记空间或应用配置");

    let manifest_bytes = serde_json::to_vec_pretty(&LocalBackupManifest {
        schema_version: SCHEMA_VERSION, kind: MANIFEST_KIND.into(), app_version: app_version.into(),
        created_at: now, trigger, platform: std::env::consts::OS.into(),
        spaces: spaces_meta.clone(), config_files, total_files, total_bytes,
    })?;
    let file_name = next_unique_backup_filename(backup_dir, now)?;
    let out_path = backup_dir.join(&file_name);
    let archive_bytes = zip_io::write_atomic(&out_path, TEMP_PREFIX, TEMP_SUFFIX, |z| {
        z.add_stored_bytes(MANIFEST_FILE, &manifest_bytes, now)?;
        for (name, p, size, modified) in &space_items { z.add_file(name, p, *size, *modified)?; }
        for (rel, bytes, modified) in &cfg.items { z.add_bytes(&format!("config/{rel}"), bytes, *modified)?; }
        Ok(())
    })?;
    drop(temp_guard);

    let pruned_files = match max_count.filter(|&n| n > 0) {
        Some(limit) => prune_backups_unlocked(backup_dir, limit).unwrap_or_default(),
        None => Vec::new(),
    };
    Ok(CreateBackupReport { path: out_path, file_name, created_at: now, trigger, space_count: spaces_meta.len(), file_count: total_files, total_bytes, archive_bytes, pruned_files })
}

pub fn create_backup(backup_dir: &Path, spaces: &[BackupSpaceInput], trigger: BackupTrigger, max_count: Option<usize>, app_version: &str) -> Result<CreateBackupReport> {
    create_backup_from(backup_dir, spaces, &crate::store::Store::settings_dir(), &crate::top_folders::TopFolders::list_file(), trigger, max_count, app_version)
}

pub fn list_backups(backup_dir: &Path) -> Result<Vec<LocalBackupEntry>> {
    if !backup_dir.exists() { return Ok(Vec::new()) }
    let rd = std::fs::read_dir(backup_dir).with_context(|| format!("读取备份目录失败：{}", backup_dir.display()))?;
    let mut entries = Vec::new();
    for item in rd.flatten() {
        let Ok(ft) = item.file_type() else { continue };
        if ft.is_symlink() || !ft.is_file() { continue; }
        let Some(file_name) = item.file_name().to_str().map(str::to_string) else { continue };
        if !is_backup_filename(&file_name) { continue; }
        let path = item.path();
        let (archive_bytes, fallback_time, parsed) = match std::fs::File::open(&path) {
            Ok(mut file) => {
                let meta = file.metadata().ok();
                let (len, fallback) = (meta.as_ref().map_or(0, std::fs::Metadata::len), meta.as_ref().map_or(0, |m| mtime_secs(m, 0)));
                let res = zip_io::read_named_entry(&mut file, len, MANIFEST_FILE, MAX_MANIFEST_BYTES).and_then(|found| {
                    let (entry, bytes) = found.ok_or_else(|| anyhow::anyhow!("不是有效的 Oh My Notes 本地备份（缺少 manifest.json）"))?;
                    anyhow::ensure!(!entry.is_symlink, "manifest.json 不能是符号链接");
                    parse_manifest_bytes(&bytes)
                });
                (len, fallback, res)
            }
            Err(err) => (0, 0, Err(anyhow::Error::from(err))),
        };
        entries.push(match parsed {
            Ok(m) => LocalBackupEntry {
                file_name, path, archive_bytes, created_at: m.created_at, trigger: Some(m.trigger),
                app_version: m.app_version, platform: m.platform, space_count: m.spaces.len(),
                space_names: m.spaces.into_iter().map(|s| s.name).collect(), file_count: m.total_files,
                total_bytes: m.total_bytes, has_config: !m.config_files.is_empty(), valid: true, error: None,
            },
            Err(err) => LocalBackupEntry {
                file_name, path, archive_bytes, created_at: fallback_time, trigger: None,
                app_version: String::new(), platform: String::new(), space_count: 0, space_names: Vec::new(),
                file_count: 0, total_bytes: 0, has_config: false, valid: false, error: Some(err.to_string()),
            },
        });
    }
    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| backup_name_sort_key(&b.file_name).cmp(&backup_name_sort_key(&a.file_name))));
    Ok(entries)
}

fn prune_backups_unlocked(backup_dir: &Path, limit: usize) -> Result<Vec<String>> {
    let mut valid: Vec<_> = list_backups(backup_dir)?.into_iter().filter(|e| e.valid).collect();
    if valid.len() <= limit { return Ok(Vec::new()) }
    valid.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| backup_name_sort_key(&a.file_name).cmp(&backup_name_sort_key(&b.file_name))));
    let excess = valid.len() - limit;
    Ok(valid.into_iter().take(excess).filter_map(|e| delete_backup(backup_dir, &e.file_name).ok().map(|()| e.file_name)).collect())
}

pub fn prune_backups(backup_dir: &Path, max_count: Option<usize>) -> Result<Vec<String>> {
    let Some(limit) = max_count.filter(|&n| n > 0) else { return Ok(Vec::new()) };
    if !backup_dir.exists() { return Ok(Vec::new()) }
    let _lock = acquire_backup_lock(backup_dir)?;
    prune_backups_unlocked(backup_dir, limit)
}

pub fn delete_backup(backup_dir: &Path, file_name: &str) -> Result<()> {
    anyhow::ensure!(is_backup_filename(file_name), "无效的备份文件名：{file_name}");
    let target = backup_dir.join(file_name);
    let sym = std::fs::symlink_metadata(&target).with_context(|| format!("找不到备份文件：{file_name}"))?;
    anyhow::ensure!(!sym.file_type().is_symlink(), "拒绝删除符号链接");
    anyhow::ensure!(sym.file_type().is_file(), "目标不是常规备份文件");
    let parent_canon = target.parent().map(canonical_or_plain).ok_or_else(|| anyhow::anyhow!("无法解析备份文件父目录"))?;
    anyhow::ensure!(parent_canon == canonical_or_plain(backup_dir), "备份路径超出备份目录范围");
    std::fs::remove_file(&target).with_context(|| format!("删除备份文件失败：{file_name}"))?;
    Ok(())
}

fn validate_space_archive_prefix(raw: &str) -> Result<String> {
    let clean = zip_io::validate_safe_rel_path(raw)?;
    let rest = clean.strip_prefix("spaces/").ok_or_else(|| anyhow::anyhow!("备份清单包含无效的空间归档前缀：{raw}"))?;
    anyhow::ensure!(!rest.is_empty() && !rest.contains('/'), "备份清单包含无效的空间归档前缀：{raw}");
    Ok(clean)
}

fn is_safe_in_place_restore_dir(orig: &Path, current_spaces: &[BackupSpaceInput]) -> bool {
    if !orig.is_absolute() || orig.parent().is_none() {
        return false;
    }
    if orig.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    let orig_canon = canonical_or_plain(orig);
    let configured_match = current_spaces.iter().any(|s| canonical_or_plain(&s.path) == orig_canon);
    if configured_match {
        return orig.is_dir() || (!orig.exists() && orig.parent().is_some_and(Path::is_dir));
    }
    if orig_canon.parent().is_none() {
        return false;
    }
    let forbidden_broad = [
        dirs::home_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::download_dir(),
        dirs::picture_dir(),
        dirs::config_dir(),
        dirs::data_dir(),
        dirs::data_local_dir(),
    ];
    if forbidden_broad.into_iter().flatten().any(|d| canonical_or_plain(&d) == orig_canon) {
        return false;
    }
    #[cfg(unix)]
    if orig_canon.starts_with("/System")
        || orig_canon.starts_with("/Library")
        || orig_canon.starts_with("/etc")
        || orig_canon.starts_with("/usr")
        || orig_canon.starts_with("/bin")
        || orig_canon.starts_with("/sbin")
        || dirs::home_dir().is_some_and(|h| {
            let hc = canonical_or_plain(&h);
            orig_canon.starts_with(hc.join("Library"))
                || orig_canon
                    .strip_prefix(&hc)
                    .ok()
                    .and_then(|r| r.components().next())
                    .and_then(|c| c.as_os_str().to_str())
                    .is_some_and(|s| s.starts_with('.'))
        })
    {
        return false;
    }
    if orig.is_dir() {
        let has_marker = orig.join(crate::store::INTERNAL).is_dir();
        let is_empty = std::fs::read_dir(orig).map(|mut rd| rd.next().is_none()).unwrap_or(false);
        return has_marker || is_empty;
    }
    !orig.exists() && orig.parent().is_some_and(Path::is_dir)
}

fn ensure_no_symlink_components(base: &Path, rel: &str) -> Result<()> {
    let mut cur = base.to_path_buf();
    for seg in rel.split('/') {
        if seg.is_empty() { continue; }
        cur.push(seg);
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            anyhow::ensure!(
                !meta.file_type().is_symlink(),
                "拒绝通过符号链接路径恢复文件：{}",
                cur.display()
            );
        }
    }
    Ok(())
}

fn resolve_space_restore_target(space: &BackupSpaceMeta, current_spaces: &[BackupSpaceInput], default_parent: &Path, claimed: &HashSet<PathBuf>) -> (PathBuf, bool) {
    let orig = &space.original_path;
    if is_safe_in_place_restore_dir(orig, current_spaces) && !claimed.contains(&canonical_or_plain(orig)) {
        return (orig.clone(), false);
    }
    let wanted = space.name.trim();
    if !wanted.is_empty() {
        let matches: Vec<_> = current_spaces.iter().filter(|s| {
            s.path.is_dir() && !claimed.contains(&canonical_or_plain(&s.path))
                && (s.name.eq_ignore_ascii_case(wanted) || s.path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(wanted)))
        }).collect();
        if matches.len() == 1 { return (matches[0].path.clone(), true); }
    }
    let clean = crate::store::file_name_for(wanted);
    let stem = if clean.is_empty() { "Restored-Space".into() } else { format!("Restored-{clean}") };
    let (mut candidate, mut seq) = (default_parent.join(&stem), 2u32);
    while claimed.contains(&canonical_or_plain(&candidate))
        || (candidate.exists() && std::fs::read_dir(&candidate).map(|mut rd| rd.next().is_some()).unwrap_or(true))
    {
        candidate = default_parent.join(format!("{stem}-{seq}"));
        seq += 1;
    }
    (candidate, true)
}

pub fn remove_sqlite_sidecars(path: &Path) {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sqlite")) { return }
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut s = path.as_os_str().to_os_string();
        s.push(suffix);
        let _ = std::fs::remove_file(Path::new(&s));
    }
}

fn sqlite_sidecar_base(name: &str) -> Option<&str> {
    ["-wal", "-shm", "-journal"].iter().find_map(|suf| {
        let base = name.strip_suffix(suf)?;
        Path::new(base).extension().is_some_and(|e| e.eq_ignore_ascii_case("sqlite")).then_some(base)
    })
}

fn clean_stale_space_entries(
    dir: &Path, rel_prefix: &str, restored_files: &HashSet<String>, preserved_dirs: &[PathBuf], preserved_files: &[PathBuf], preserve_root_zips: bool,
) -> Result<bool> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e).with_context(|| format!("清理目录失败：{}", dir.display())),
    };
    let mut empty = true;
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { empty = false; continue; };
        let path = entry.path();
        if ft.is_symlink() { empty = false; continue; }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { empty = false; continue; };
        let rel = if rel_prefix.is_empty() { name.clone() } else { format!("{rel_prefix}/{name}") };
        let rel_parts: Vec<&str> = rel.split('/').collect();
        if ft.is_dir() {
            if is_skipped_space_dir(&rel_parts, &name) || preserved_dirs.iter().any(|p| path == *p || path.starts_with(p)) { empty = false; continue; }
            let keep_dir = preserved_dirs.iter().any(|p| p.starts_with(&path));
            let child_empty = clean_stale_space_entries(&path, &rel, restored_files, preserved_dirs, preserved_files, false)?;
            if keep_dir || !child_empty || std::fs::remove_dir(&path).is_err() { empty = false; }
        } else if ft.is_file() {
            if preserved_files.contains(&path) || (rel_prefix.is_empty() && preserve_root_zips && is_backup_filename(&name)) { empty = false; continue; }
            if let Some(base) = sqlite_sidecar_base(&name) {
                let base_rel = if rel_prefix.is_empty() { base.to_string() } else { format!("{rel_prefix}/{base}") };
                if !restored_files.contains(&base_rel) { let _ = std::fs::remove_file(&path); } else { empty = false; }
                continue;
            }
            if is_skipped_internal_file(&rel_parts) || is_junk_file(&name) || restored_files.contains(&rel) { empty = false; }
            else { let _ = std::fs::remove_file(&path); remove_sqlite_sidecars(&path); }
        } else { empty = false; }
    }
    Ok(empty)
}

fn merge_preserved_local_backup_prefs(incoming_bytes: &[u8], existing_prefs_path: &Path, current_backup_dir: Option<&Path>) -> Result<Vec<u8>> {
    let mut incoming: serde_json::Value = serde_json::from_slice(incoming_bytes).context("preferences.json 格式无效")?;
    let existing = crate::vfs::read(existing_prefs_path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let incoming_dir = incoming.get("local_backup_dir").and_then(serde_json::Value::as_str).map(str::trim).unwrap_or("");
    if (incoming_dir.is_empty() || !Path::new(incoming_dir).is_dir()) && let Some(obj) = incoming.as_object_mut() {
        let preserved = existing.as_ref().and_then(|e| e.get("local_backup_dir")?.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
            .or_else(|| current_backup_dir.filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_string_lossy().into_owned()));
        if let Some(dir) = preserved {
            obj.insert("local_backup_dir".into(), serde_json::Value::String(dir));
            if let Some(ex) = existing.as_ref() {
                for key in ["local_backup_interval_hours", "local_backup_max_count", "local_backup_last_at"] {
                    if let Some(val) = ex.get(key) { obj.insert(key.into(), val.clone()); }
                }
            }
        }
    }
    Ok(serde_json::to_vec_pretty(&incoming)?)
}

fn rewrite_folders_json(bytes: &[u8], by_key: &HashMap<String, PathBuf>, by_orig: &HashMap<PathBuf, PathBuf>) -> Result<Vec<u8>> {
    let mut val: serde_json::Value = serde_json::from_slice(bytes).context("folders.json 格式无效")?;
    if let Some(arr) = val.get_mut("folders").and_then(serde_json::Value::as_array_mut) {
        for item in arr {
            let Some(obj) = item.as_object_mut() else { continue };
            obj.remove("bookmark");
            let hit = obj.get("key").and_then(serde_json::Value::as_str).and_then(|k| by_key.get(k))
                .or_else(|| obj.get("path").and_then(serde_json::Value::as_str).and_then(|p| by_orig.get(Path::new(p))));
            if let Some(target) = hit { obj.insert("path".into(), serde_json::Value::String(target.to_string_lossy().into_owned())); }
        }
    }
    Ok(serde_json::to_vec_pretty(&val)?)
}

#[allow(clippy::too_many_arguments)]
pub fn restore_backup_into(
    archive_path: &Path, settings_dir: &Path, folders_file: &Path, current_spaces: &[BackupSpaceInput],
    default_restore_parent: &Path, safety_backup_dir: Option<&Path>, current_backup_dir: Option<&Path>,
    opts: LocalRestoreOptions, app_version: &str,
) -> Result<LocalRestoreReport> {
    let mut zip = ZipArchive::open_file(archive_path)?;
    let manifest_entry = zip.entries.iter().find(|e| !e.is_dir && e.name == MANIFEST_FILE).cloned()
        .ok_or_else(|| anyhow::anyhow!("不是有效的 Oh My Notes 本地备份（缺少 manifest.json）"))?;
    anyhow::ensure!(!manifest_entry.is_symlink, "manifest.json 不能是符号链接");
    let manifest = parse_manifest_bytes(&zip.read_entry_bytes(&manifest_entry, MAX_MANIFEST_BYTES)?)?;

    let (mut validated, mut seen_names, mut declared_total): (Vec<(String, ZipEntry)>, HashSet<String>, u64) = (Vec::with_capacity(zip.entries.len()), HashSet::new(), 0);
    for entry in zip.entries.clone() {
        anyhow::ensure!(!entry.is_symlink, "备份包含不安全的符号链接：{}", entry.name);
        let clean = zip_io::validate_safe_rel_path(&entry.name)?;
        if entry.is_dir { continue; }
        anyhow::ensure!(seen_names.insert(clean.clone()), "备份包含重复文件条目：{clean}");
        anyhow::ensure!(entry.uncompressed_size <= MAX_SINGLE_FILE_BYTES, "备份文件条目过大：{clean}");
        declared_total = declared_total.checked_add(entry.uncompressed_size).ok_or_else(|| anyhow::anyhow!("备份总解压体积超出限制"))?;
        anyhow::ensure!(declared_total <= MAX_TOTAL_RESTORE_BYTES, "备份总解压体积超出安全限制");
        validated.push((clean, entry));
    }

    let mut config_entries: BTreeMap<String, (ConfigKind, Vec<u8>)> = BTreeMap::new();
    if opts.restore_config {
        for (clean, entry) in &validated {
            if let Some(rel) = clean.strip_prefix("config/") && let Some(kind) = classify_config_path(rel) {
                let bytes = zip.read_entry_bytes(entry, MAX_CONFIG_FILE_BYTES)?;
                validate_config_bytes(clean, rel, kind, &bytes)?;
                config_entries.insert(rel.to_string(), (kind, bytes));
            }
        }
    }

    let (mut claimed, mut seen_prefixes, mut resolved_spaces, mut by_key, mut by_orig) = (HashSet::new(), HashSet::new(), Vec::new(), HashMap::new(), HashMap::new());
    for sp in &manifest.spaces {
        let clean_prefix = validate_space_archive_prefix(&sp.archive_prefix)?;
        anyhow::ensure!(seen_prefixes.insert(clean_prefix.clone()), "备份清单包含重复的空间归档前缀：{clean_prefix}");
        let (target, relocated) = resolve_space_restore_target(sp, current_spaces, default_restore_parent, &claimed);
        claimed.insert(canonical_or_plain(&target));
        if !sp.key.is_empty() { by_key.insert(sp.key.clone(), target.clone()); }
        by_orig.insert(sp.original_path.clone(), target.clone());
        resolved_spaces.push((sp.clone(), clean_prefix, target, relocated));
    }

    let safety_backup_path = if opts.create_safety_backup && let Some(sdir) = safety_backup_dir
        && (current_spaces.iter().any(|s| s.path.is_dir()) || has_existing_config(settings_dir, folders_file))
    {
        let rep = create_backup_from(sdir, current_spaces, settings_dir, folders_file, BackupTrigger::Auto, Some(SAFETY_BACKUP_KEEP), app_version)
            .context("创建恢复前安全备份失败，已中止恢复以保护现有数据")?;
        Some(rep.path)
    } else { None };

    let archive_canon = canonical_or_plain(archive_path);
    let backup_dir_canon = current_backup_dir.filter(|p| !p.as_os_str().is_empty()).map(canonical_or_plain);
    let all_targets: Vec<PathBuf> = resolved_spaces.iter().map(|(_, _, t, _)| canonical_or_plain(t)).collect();
    let (mut outcomes, mut total_files, mut extracted_bytes) = (Vec::with_capacity(resolved_spaces.len()), 0usize, 0u64);

    for (sp, clean_prefix, target, relocated) in &resolved_spaces {
        if target.is_dir() {
            crate::writers::flush(target);
            crate::objects::close(target);
            crate::objects::settle(target);
        }
        std::fs::create_dir_all(target).with_context(|| format!("创建目标空间目录失败：{}", target.display()))?;
        let (target_canon, prefix) = (canonical_or_plain(target), format!("{clean_prefix}/"));
        let (mut restored_rel, mut space_files) = (HashSet::new(), 0usize);
        for (clean, entry) in &validated {
            let Some(rel) = clean.strip_prefix(&prefix) else { continue };
            let rel_clean = zip_io::validate_safe_rel_path(rel)?;
            ensure_no_symlink_components(target, &rel_clean)?;
            let dest = target.join(&rel_clean);
            let n = zip.extract_entry_to_file(entry, &dest, MAX_SINGLE_FILE_BYTES.min(MAX_TOTAL_RESTORE_BYTES.saturating_sub(extracted_bytes)))?;
            extracted_bytes = extracted_bytes.saturating_add(n);
            remove_sqlite_sidecars(&dest);
            restored_rel.insert(rel_clean);
            space_files += 1;
        }
        let (mut preserved_dirs, mut preserve_root_zips) = (Vec::new(), false);
        if let Some(bd) = &backup_dir_canon {
            if *bd == target_canon { preserve_root_zips = true; } else if bd.starts_with(&target_canon) { preserved_dirs.push(bd.clone()); }
        }
        for other in &all_targets { if *other != target_canon && other.starts_with(&target_canon) { preserved_dirs.push(other.clone()); } }
        clean_stale_space_entries(&target_canon, "", &restored_rel, &preserved_dirs, std::slice::from_ref(&archive_canon), preserve_root_zips)?;
        total_files += space_files;
        outcomes.push(RestoredSpaceOutcome { name: sp.name.clone(), original_path: sp.original_path.clone(), restored_path: target.clone(), file_count: space_files, relocated: *relocated });
    }

    let (config_files_restored, folders_restored) = if opts.restore_config && !config_entries.is_empty() {
        let prefs_target = settings_dir.join("preferences.json");
        let (files, _, folders) = apply_config_entries(
            &config_entries, settings_dir, folders_file, true,
            |b| merge_preserved_local_backup_prefs(b, &prefs_target, current_backup_dir),
            |b| rewrite_folders_json(b, &by_key, &by_orig),
        )?;
        (files, folders)
    } else { (0, false) };

    Ok(LocalRestoreReport { spaces: outcomes, total_files, config_files_restored, folders_restored, safety_backup_path })
}

pub fn restore_backup(archive_path: &Path, current_spaces: &[BackupSpaceInput], current_backup_dir: Option<&Path>, opts: LocalRestoreOptions, app_version: &str) -> Result<LocalRestoreReport> {
    #[cfg(test)]
    let default_parent = crate::store::Store::app_data_dir().join("restored-spaces");
    #[cfg(not(test))]
    let default_parent = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(crate::store::Store::app_data_dir).join("Oh My Notes Restored");
    let safety_dir = crate::store::Store::app_data_dir().join("local-backup-pre-restore");
    restore_backup_into(archive_path, &crate::store::Store::settings_dir(), &crate::top_folders::TopFolders::list_file(), current_spaces, &default_parent, Some(&safety_dir), current_backup_dir, opts, app_version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_space(dir: &Path, doc_name: &str, body: &str) {
        for sub in [".ohmynote/meta", ".ohmynote/local", ".ohmynote/cache", ".assets/thumbs", ".git", "sub"] { std::fs::create_dir_all(dir.join(sub)).unwrap(); }
        for (rel, data) in [
            (".ohmynote/format.json", br#"{"format":5,"id":"lib1"}"#.as_slice()), (".ohmynote/meta/pins.json", br#"{"pinned":true}"#),
            (".ohmynote/local/view.json", br#"{"skip":true}"#), (".ohmynote/cache/c.bin", b"cache"), (".ohmynote/storage-sync.json", br#"{"secret":"nope"}"#),
            (".assets/pic.png", b"\x89PNG\r\n\x1a\npicture"), (".assets/thumbs/pic.png", b"thumb"), (".git/HEAD", b"ref: refs/heads/main\n"),
            (".DS_Store", b"junk"), ("._apple", b"junk"), ("sub/board.excalidraw", br#"{"type":"excalidraw","elements":[]}"#),
        ] { std::fs::write(dir.join(rel), data).unwrap(); }
        std::fs::write(dir.join(doc_name), body).unwrap();
    }

    fn seed_settings(settings_dir: &Path, folders_file: &Path, spaces: &[BackupSpaceInput], backup_dir: &Path) {
        std::fs::create_dir_all(settings_dir.join("themes")).unwrap();
        std::fs::write(settings_dir.join("preferences.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "language": "zh", "profile_avatar": "avatar-1.png", "local_backup_dir": backup_dir, "local_backup_interval_hours": 12, "local_backup_max_count": 10
        })).unwrap()).unwrap();
        for (rel, data) in [
            ("shortcuts.json", br#"{"workspace::NewDoc":"cmd-n"}"#.as_slice()), ("settings.json", br#"{"sidebar_width":260.0}"#),
            ("emoji.json", br#"{"last":"cat"}"#), ("folder-views.json", b"{}"), ("spelling-words.txt", b"ohmynotes\n"),
            ("board-library.excalidrawlib", br#"{"libraryItems":[]}"#), ("avatar-1.png", b"\x89PNG\r\n\x1a\nava"),
            ("themes/nord.css", b":root { --theme-name: \"Nord\"; }\n"), ("storage-sync.json", br#"{"s3":{"secret_access_key":"TOP_SECRET"}}"#),
        ] { std::fs::write(settings_dir.join(rel), data).unwrap(); }
        let folders_arr: Vec<_> = spaces.iter().map(|s| serde_json::json!({ "key": s.key, "path": s.path, "bookmark": "macos-opaque", "space_name": s.name })).collect();
        std::fs::write(folders_file, serde_json::to_vec_pretty(&serde_json::json!({ "v": 1, "active_space": spaces.first().map(|s| s.key.as_str()), "folders": folders_arr })).unwrap()).unwrap();
    }

    #[test]
    fn full_backup_restore_roundtrip_filters_secrets_junk_and_respects_options() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-full");
        let (space_a, space_b, settings_dir, folders_file, backup_dir) = (wrap.join("Work"), wrap.join("Personal"), wrap.join("app/settings"), wrap.join("app/folders.json"), wrap.join("icloud-backups"));
        seed_space(&space_a, "note-a.md", "# Work v1\n");
        seed_space(&space_b, "note-b.md", "# Personal v1\n");
        let spaces = vec![BackupSpaceInput { key: "k1".into(), name: "Work".into(), path: space_a.clone() }, BackupSpaceInput { key: "k2".into(), name: "Personal".into(), path: space_b.clone() }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let report = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        assert!(report.path.is_file() && is_backup_filename(&report.file_name) && report.space_count == 2 && report.pruned_files.is_empty());
        let zip = ZipArchive::open_file(&report.path).unwrap();
        let names: Vec<&str> = zip.entries.iter().map(|e| e.name.as_str()).collect();
        for req in [MANIFEST_FILE, "spaces/0/note-a.md", "spaces/0/.assets/pic.png", "spaces/0/.ohmynote/meta/pins.json", "spaces/1/note-b.md", "config/settings/preferences.json", "config/settings/themes/nord.css", "config/folders.json"] {
            assert!(names.contains(&req), "missing {req}");
        }
        for bad in ["storage-sync", ".DS_Store", ".git", ".ohmynote/local", ".ohmynote/cache", ".assets/thumbs"] {
            assert!(!names.iter().any(|n| n.contains(bad)), "forbidden {bad}");
        }
        let listed = list_backups(&backup_dir).unwrap();
        assert!(listed.len() == 1 && listed[0].valid && listed[0].trigger == Some(BackupTrigger::Manual) && listed[0].space_names == vec!["Work", "Personal"]);

        std::fs::write(space_a.join("note-a.md"), "# Work v2\n").unwrap();
        std::fs::write(space_a.join("stale.md"), "vanish").unwrap();
        std::fs::write(settings_dir.join("preferences.json"), r#"{"language":"ja"}"#).unwrap();
        let no_cfg = restore_backup_into(&report.path, &settings_dir, &folders_file, &spaces, &wrap.join("fb"), None, Some(&backup_dir), LocalRestoreOptions { restore_config: false, create_safety_backup: false }, "0.0.5").unwrap();
        assert!(!no_cfg.folders_restored && no_cfg.config_files_restored == 0 && no_cfg.safety_backup_path.is_none() && !space_a.join("stale.md").exists());
        assert_eq!(std::fs::read_to_string(space_a.join("note-a.md")).unwrap(), "# Work v1\n");
        assert_eq!(std::fs::read_to_string(settings_dir.join("preferences.json")).unwrap(), r#"{"language":"ja"}"#);

        std::fs::write(space_a.join("note-a.md"), "# Work v3\n").unwrap();
        let restored = restore_backup_into(&report.path, &settings_dir, &folders_file, &spaces, &wrap.join("fb"), Some(&wrap.join("safety")), Some(&backup_dir), LocalRestoreOptions::default(), "0.0.5").unwrap();
        assert!(restored.spaces.len() == 2 && !restored.spaces[0].relocated && restored.folders_restored && restored.safety_backup_path.as_ref().is_some_and(|p| p.is_file()));
        assert_eq!(std::fs::read_to_string(settings_dir.join("storage-sync.json")).unwrap(), r#"{"s3":{"secret_access_key":"TOP_SECRET"}}"#);
        assert!(std::fs::read_to_string(settings_dir.join("preferences.json")).unwrap().contains("\"language\": \"zh\""));

        let same_dir = create_backup_from(&space_a, &spaces[..1], &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        assert!(same_dir.space_count == 0 && !ZipArchive::open_file(&same_dir.path).unwrap().entries.iter().any(|e| e.name.starts_with("spaces/")));
    }

    #[test]
    fn recursion_guard_handles_child_and_parent_backup_dirs() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-recurse");
        let (space, backup_dir, settings_dir, folders_file) = (wrap.join("MySpace"), wrap.join("MySpace/Backups"), wrap.join("settings"), wrap.join("folders.json"));
        seed_space(&space, "hello.md", "v1");
        std::fs::create_dir_all(&backup_dir).unwrap();
        std::fs::write(backup_dir.join("unrelated.txt"), "keep me").unwrap();
        let spaces = vec![BackupSpaceInput { key: "s1".into(), name: "MySpace".into(), path: space.clone() }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let r1 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        let r2 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Auto, None, "0.0.5").unwrap();
        assert!(!ZipArchive::open_file(&r2.path).unwrap().entries.iter().any(|e| e.name.contains("Backups/") || e.name.contains(&r1.file_name)));

        std::fs::write(space.join("hello.md"), "v2").unwrap();
        restore_backup_into(&r1.path, &settings_dir, &folders_file, &spaces, &wrap.join("fb"), None, Some(&backup_dir), LocalRestoreOptions::default(), "0.0.5").unwrap();
        assert_eq!(std::fs::read_to_string(space.join("hello.md")).unwrap(), "v1");
        assert!(r1.path.is_file() && r2.path.is_file() && std::fs::read_to_string(backup_dir.join("unrelated.txt")).unwrap() == "keep me");

        let (parent_bak, child_space) = (wrap.join("icloud"), wrap.join("icloud/Notes"));
        seed_space(&child_space, "root.md", "root");
        std::fs::create_dir_all(child_space.join("projects/2026")).unwrap();
        std::fs::write(child_space.join("projects/2026/plan.md"), "deep").unwrap();
        let pr = create_backup_from(&parent_bak, &[BackupSpaceInput { key: "k1".into(), name: "Notes".into(), path: child_space }], &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        assert!(ZipArchive::open_file(&pr.path).unwrap().entries.iter().any(|e| e.name == "spaces/0/projects/2026/plan.md"));
    }

    #[test]
    fn retention_pruning_and_delete_safety_preserve_unrelated_and_corrupt_files() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-prune");
        let (space, settings_dir, folders_file, backup_dir) = (wrap.join("Space"), wrap.join("settings"), wrap.join("folders.json"), wrap.join("backups"));
        seed_space(&space, "doc.md", "hi");
        let spaces = vec![BackupSpaceInput { key: "k".into(), name: "Space".into(), path: space }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);
        std::fs::create_dir_all(&backup_dir).unwrap();
        let outside = wrap.join("oh-my-notes-backup-20260101-000000.zip");
        std::fs::write(&outside, b"outside").unwrap();
        std::fs::write(backup_dir.join("other-user-file.zip"), b"not ours").unwrap();
        std::fs::write(backup_dir.join("oh-my-notes-backup-corrupt.zip"), b"not a zip").unwrap();

        let r1 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        let r2 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        let r3 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        assert!(r1.pruned_files.is_empty() && r2.pruned_files.is_empty() && r3.pruned_files.is_empty());

        let r4 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Auto, Some(2), "0.0.5").unwrap();
        assert_eq!(r4.pruned_files, vec![r1.file_name.clone(), r2.file_name.clone()]);
        assert!(!r1.path.exists() && !r2.path.exists() && r3.path.is_file() && r4.path.is_file() && backup_dir.join("other-user-file.zip").is_file() && backup_dir.join("oh-my-notes-backup-corrupt.zip").is_file());

        let listed = list_backups(&backup_dir).unwrap();
        assert_eq!(listed.iter().filter(|e| e.valid).map(|e| e.file_name.as_str()).collect::<Vec<_>>(), vec![r4.file_name.as_str(), r3.file_name.as_str()]);
        assert!(listed.iter().any(|e| !e.valid && e.file_name == "oh-my-notes-backup-corrupt.zip"));
        assert_eq!(prune_backups(&backup_dir, Some(1)).unwrap(), vec![r3.file_name]);

        for bad in ["../oh-my-notes-backup-20260101-000000.zip", "other-user-file.zip", ".oh-my-notes-backup-hidden.zip"] {
            assert!(delete_backup(&backup_dir, bad).is_err());
        }
        assert!(outside.is_file() && backup_dir.join("other-user-file.zip").is_file());
        delete_backup(&backup_dir, &r4.file_name).unwrap();
        assert!(!r4.path.exists());
    }

    #[test]
    fn cross_machine_restore_relocates_paths_and_symlink_targets() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-cross");
        let (src_work, src_travel, src_settings, src_folders, src_bak) = (wrap.join("src/Work"), wrap.join("src/Travel"), wrap.join("src/settings"), wrap.join("src/folders.json"), wrap.join("src/backups"));
        seed_space(&src_work, "work.md", "from other pc");
        seed_space(&src_travel, "trip.md", "kyoto");
        let src_spaces = vec![BackupSpaceInput { key: "k-work".into(), name: "Work".into(), path: src_work }, BackupSpaceInput { key: "k-travel".into(), name: "Travel".into(), path: src_travel.clone() }];
        seed_settings(&src_settings, &src_folders, &src_spaces, &src_bak);
        let report = create_backup_from(&src_bak, &src_spaces, &src_settings, &src_folders, BackupTrigger::Manual, None, "0.0.5").unwrap();

        let (dst_bak, dst_work, dst_settings, dst_folders, dst_fb) = (wrap.join("dst/backups"), wrap.join("dst/spaces/Work"), wrap.join("dst/settings"), wrap.join("dst/folders.json"), wrap.join("dst/restored"));
        let archive_copy = dst_bak.join(&report.file_name);
        for d in [&dst_bak, &dst_work, &dst_settings] { std::fs::create_dir_all(d).unwrap(); }
        std::fs::copy(&report.path, &archive_copy).unwrap();
        std::fs::remove_dir_all(wrap.join("src")).unwrap();
        std::fs::write(dst_settings.join("preferences.json"), serde_json::to_vec_pretty(&serde_json::json!({ "local_backup_dir": dst_bak, "local_backup_interval_hours": 24, "local_backup_max_count": 5 })).unwrap()).unwrap();

        let rep = restore_backup_into(&archive_copy, &dst_settings, &dst_folders, &[BackupSpaceInput { key: "local-work".into(), name: "Work".into(), path: dst_work.clone() }], &dst_fb, None, Some(&dst_bak), LocalRestoreOptions::default(), "0.0.5").unwrap();
        assert_eq!((&rep.spaces[0].restored_path, &rep.spaces[1].restored_path), (&dst_work, &dst_fb.join("Restored-Travel")));
        assert!(rep.spaces[0].relocated && rep.spaces[1].relocated);
        assert_eq!((std::fs::read_to_string(dst_work.join("work.md")).unwrap(), std::fs::read_to_string(dst_fb.join("Restored-Travel/trip.md")).unwrap()), ("from other pc".into(), "kyoto".into()));

        let pv: serde_json::Value = serde_json::from_slice(&std::fs::read(dst_settings.join("preferences.json")).unwrap()).unwrap();
        assert_eq!((pv["local_backup_dir"].as_str(), pv["local_backup_interval_hours"].as_u64(), pv["local_backup_max_count"].as_u64()), (Some(dst_bak.to_string_lossy().as_ref()), Some(24), Some(5)));
        assert!(std::fs::read_to_string(&dst_folders).unwrap().contains("Restored-Travel"));

        #[cfg(unix)]
        {
            let outside = wrap.join("outside-precious");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("precious.txt"), "untouched").unwrap();
            std::fs::create_dir_all(src_travel.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&outside, &src_travel).unwrap();
            let sym_rep = restore_backup_into(&archive_copy, &dst_settings, &dst_folders, &[], &wrap.join("dst/fb2"), None, Some(&dst_bak), LocalRestoreOptions { restore_config: false, create_safety_backup: false }, "0.0.5").unwrap();
            assert!(sym_rep.spaces[1].relocated && !outside.join("trip.md").exists() && std::fs::read_to_string(outside.join("precious.txt")).unwrap() == "untouched");
        }
    }

    #[test]
    fn sqlite_wal_snapshot_restore_and_stale_sidecar_cleanup() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-sqlite");
        let (space, settings_dir, folders_file, backup_dir) = (wrap.join("Tables"), wrap.join("settings"), wrap.join("folders.json"), wrap.join("backups"));
        seed_space(&space, "readme.md", "tables");
        let db_path = space.join("tasks.sqlite");
        let spaces = vec![BackupSpaceInput { key: "t1".into(), name: "Tables".into(), path: space.clone() }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO items VALUES (1, 'alpha');").unwrap();
            let report = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
            let zip = ZipArchive::open_file(&report.path).unwrap();
            assert!(zip.entries.iter().any(|e| e.name == "spaces/0/tasks.sqlite") && !zip.entries.iter().any(|e| e.name.ends_with("-wal") || e.name.ends_with("-shm")));
            conn.execute("UPDATE items SET name = 'mutated' WHERE id = 1", []).unwrap();
            drop(conn);

            let stale_dir = space.join("extra-tables");
            std::fs::create_dir_all(&stale_dir).unwrap();
            for f in ["old.sqlite", "old.sqlite-wal", "old.sqlite-shm", "old.sqlite-journal"] { std::fs::write(stale_dir.join(f), b"stale").unwrap(); }
            restore_backup_into(&report.path, &settings_dir, &folders_file, &spaces, &wrap.join("fb"), None, Some(&backup_dir), LocalRestoreOptions::default(), "0.0.5").unwrap();
            assert!(!stale_dir.exists());
        }
        let val: String = rusqlite::Connection::open(&db_path).unwrap().query_row("SELECT name FROM items WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(val, "alpha");
    }

    #[test]
    fn restore_rejects_zip_slip_and_crafted_manifest_prefixes() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-evil");
        let make_manifest = |prefix: &str| serde_json::to_vec(&LocalBackupManifest {
            schema_version: SCHEMA_VERSION, kind: MANIFEST_KIND.into(), app_version: "0.0.5".into(), created_at: 100, trigger: BackupTrigger::Manual, platform: "macos".into(),
            spaces: vec![BackupSpaceMeta { index: 0, key: "k1".into(), name: "S".into(), original_path: wrap.join("target-space"), archive_prefix: prefix.into(), file_count: 1, total_bytes: 4 }],
            config_files: vec![], total_files: 1, total_bytes: 4,
        }).unwrap();

        let slip_zip = wrap.join("oh-my-notes-backup-slip.zip");
        zip_io::write_atomic(&slip_zip, ".t-", ".tmp", |z| { z.add_bytes(MANIFEST_FILE, &make_manifest("spaces/0"), 100)?; z.add_bytes("spaces/0/../../pwned.txt", b"evil", 100) }).unwrap();
        let err = restore_backup_into(&slip_zip, &wrap.join("s"), &wrap.join("f.json"), &[], &wrap.join("fb"), None, None, LocalRestoreOptions::default(), "0.0.5").unwrap_err();
        assert!(err.to_string().contains("不安全路径") && !wrap.join("pwned.txt").exists());

        for bad_prefix in ["config", "config/settings", "../spaces/0", "spaces/0/extra", ""] {
            let bad_zip = wrap.join(format!("oh-my-notes-backup-bad-{}.zip", uuid::Uuid::new_v4()));
            zip_io::write_atomic(&bad_zip, ".t-", ".tmp", |z| { z.add_bytes(MANIFEST_FILE, &make_manifest(bad_prefix), 100)?; z.add_bytes("config/settings/preferences.json", b"{}", 100) }).unwrap();
            assert!(restore_backup_into(&bad_zip, &wrap.join("s"), &wrap.join("f.json"), &[], &wrap.join("fb"), None, None, LocalRestoreOptions::default(), "0.0.5").is_err() && !wrap.join("target-space").exists());
        }
    }

    #[test]
    #[ignore]
    fn bench_backup_create_and_list() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-bench");
        let (space_a, space_b, space_c) = (wrap.join("Work"), wrap.join("Personal"), wrap.join("Research"));
        let (settings_dir, folders_file, backup_dir) = (wrap.join("app/settings"), wrap.join("app/folders.json"), wrap.join("backups"));
        fn pseudo_random(seed: u64, len: usize) -> Vec<u8> {
            let (mut s, mut out) = (seed | 1, vec![0u8; len]);
            for chunk in out.chunks_mut(8) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; chunk.copy_from_slice(&s.to_le_bytes()[..chunk.len()]); }
            out
        }
        let md_body = "# Project Notes\n\n- Task alpha with detailed specification and links\n- Task beta reviewing architecture and benchmarks\n\n```rust\nfn main() { println!(\"hello world\"); }\n```\n".repeat(40);
        for (si, sp) in [&space_a, &space_b, &space_c].iter().enumerate() {
            seed_space(sp, "index.md", &md_body);
            for d in 0..10 {
                let sub = sp.join(format!("folder-{d:02}"));
                std::fs::create_dir_all(&sub).unwrap();
                for f in 0..10 { std::fs::write(sub.join(format!("note-{f:02}.md")), &md_body).unwrap(); }
            }
            std::fs::create_dir_all(sp.join(".assets/files")).unwrap();
            match si {
                0 => {
                    std::fs::write(sp.join(".assets/hero1.png"), pseudo_random(101, 3 * 1024 * 1024)).unwrap();
                    std::fs::write(sp.join(".assets/hero2.png"), pseudo_random(102, 3 * 1024 * 1024)).unwrap();
                    std::fs::write(sp.join(".assets/files/spec.pdf"), pseudo_random(103, 4 * 1024 * 1024)).unwrap();
                }
                1 => {
                    std::fs::write(sp.join(".assets/files/report.pdf"), pseudo_random(201, 4 * 1024 * 1024)).unwrap();
                    std::fs::write(sp.join(".assets/archive.zip"), pseudo_random(202, 3 * 1024 * 1024)).unwrap();
                }
                _ => std::fs::write(sp.join(".assets/photo.jpg"), pseudo_random(301, 3 * 1024 * 1024)).unwrap(),
            }
        }
        {
            let conn = rusqlite::Connection::open(space_a.join("tasks.sqlite")).unwrap();
            conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE rows (id INTEGER PRIMARY KEY, title TEXT, body TEXT);").unwrap();
            let tx = conn.unchecked_transaction().unwrap();
            for i in 0..1000 { tx.execute("INSERT INTO rows VALUES (?1, ?2, ?3)", rusqlite::params![i, format!("Row {i}"), "benchmark payload text ".repeat(8)]).unwrap(); }
            tx.commit().unwrap();
        }
        let spaces = vec![
            BackupSpaceInput { key: "k1".into(), name: "Work".into(), path: space_a },
            BackupSpaceInput { key: "k2".into(), name: "Personal".into(), path: space_b },
            BackupSpaceInput { key: "k3".into(), name: "Research".into(), path: space_c },
        ];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let (mut create_ms, mut last_report) = (Vec::new(), None);
        for _ in 0..3 {
            let t0 = std::time::Instant::now();
            last_report = Some(create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap());
            create_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let rep = last_report.unwrap();

        let (list_dir, list_space) = (wrap.join("list-40"), wrap.join("ListSpace"));
        std::fs::create_dir_all(&list_dir).unwrap();
        seed_space(&list_space, "readme.md", &md_body);
        for d in 0..20 {
            let sub = list_space.join(format!("sec-{d:02}"));
            std::fs::create_dir_all(&sub).unwrap();
            for f in 0..25 { std::fs::write(sub.join(format!("doc-{f:02}.md")), &md_body[..512]).unwrap(); }
        }
        std::fs::write(list_space.join(".assets/blob.png"), pseudo_random(777, 6 * 1024 * 1024)).unwrap();
        let sample = create_backup_from(&wrap.join("list-sample"), &[BackupSpaceInput { key: "l1".into(), name: "ListSpace".into(), path: list_space }], &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        for i in 1..=40u32 { std::fs::copy(&sample.path, list_dir.join(format!("oh-my-notes-backup-20260101-0000{i:02}.zip"))).unwrap(); }

        let mut list_ms = Vec::new();
        for _ in 0..5 {
            let t0 = std::time::Instant::now();
            let listed = list_backups(&list_dir).unwrap();
            list_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert!(listed.len() == 40 && listed.iter().all(|e| e.valid));
        }
        create_ms.sort_by(|a, b| a.total_cmp(b));
        list_ms.sort_by(|a, b| a.total_cmp(b));
        eprintln!("BENCH create_backup: median={:.2}ms runs={:?} files={} raw={}B archive={}B", create_ms[create_ms.len() / 2], create_ms, rep.file_count, rep.total_bytes, rep.archive_bytes);
        eprintln!("BENCH list_backups(40x{:.1}MB, {} files/zip): median={:.2}ms runs={:?}", sample.archive_bytes as f64 / (1024.0 * 1024.0), sample.file_count, list_ms[list_ms.len() / 2], list_ms);
    }

    #[test]
    fn concurrent_backups_serialize_via_lock_without_collision() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-lock");
        let (space, settings_dir, folders_file, backup_dir) = (wrap.join("Space"), wrap.join("settings"), wrap.join("folders.json"), wrap.join("backups"));
        seed_space(&space, "doc.md", "concurrent");
        let spaces = vec![BackupSpaceInput { key: "k".into(), name: "Space".into(), path: space }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let handles: Vec<_> = (0..4).map(|_| {
            let (bd, sp, sd, ff) = (backup_dir.clone(), spaces.clone(), settings_dir.clone(), folders_file.clone());
            std::thread::spawn(move || create_backup_from(&bd, &sp, &sd, &ff, BackupTrigger::Auto, Some(3), "0.0.5").unwrap())
        }).collect();
        let names: HashSet<String> = handles.into_iter().map(|h| h.join().unwrap().file_name).collect();
        assert_eq!(names.len(), 4);
        let listed = list_backups(&backup_dir).unwrap();
        assert_eq!(listed.len(), 3);
        assert!(listed.iter().all(|e| e.valid));
    }

    #[test]
    fn restore_aborts_before_mutation_when_safety_backup_fails() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-safety-fail");
        let (space, settings_dir, folders_file, backup_dir) = (
            wrap.join("Space"),
            wrap.join("settings"),
            wrap.join("folders.json"),
            wrap.join("backups"),
        );
        seed_space(&space, "doc.md", "v1-archive");
        let spaces = vec![BackupSpaceInput { key: "k".into(), name: "Space".into(), path: space.clone() }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);
        let created = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.13").unwrap();

        std::fs::write(space.join("doc.md"), "v2-live-must-survive").unwrap();
        std::fs::write(space.join("extra.md"), "must-not-be-deleted").unwrap();
        let bad_safety_dir = wrap.join("safety-is-a-file");
        std::fs::write(&bad_safety_dir, b"blocking file").unwrap();

        let err = restore_backup_into(
            &created.path,
            &settings_dir,
            &folders_file,
            &spaces,
            &wrap.join("restored"),
            Some(&bad_safety_dir),
            Some(&backup_dir),
            LocalRestoreOptions { restore_config: false, create_safety_backup: true },
            "0.0.13",
        )
        .unwrap_err();
        assert!(err.to_string().contains("安全备份"));
        assert_eq!(std::fs::read_to_string(space.join("doc.md")).unwrap(), "v2-live-must-survive");
        assert_eq!(std::fs::read_to_string(space.join("extra.md")).unwrap(), "must-not-be-deleted");
    }

    #[test]
    fn sqlite_active_wal_snapshots_or_fails_instead_of_copying_stale_db() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-wal-strict");
        let (space, settings_dir, folders_file, backup_dir) = (
            wrap.join("Space"),
            wrap.join("settings"),
            wrap.join("folders.json"),
            wrap.join("backups"),
        );
        seed_space(&space, "doc.md", "body");
        let db_path = space.join("cards.sqlite");
        let writer = rusqlite::Connection::open(&db_path).unwrap();
        writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('initial');").unwrap();
        writer.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();

        let reader = rusqlite::Connection::open(&db_path).unwrap();
        reader.execute_batch("BEGIN DEFERRED; SELECT count(*) FROM t;").unwrap();
        writer.execute("INSERT INTO t VALUES ('only-in-wal')", []).unwrap();
        assert!(crate::table::sqlite::has_active_wal_or_journal(&db_path));

        let spaces = vec![BackupSpaceInput { key: "k".into(), name: "Space".into(), path: space.clone() }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);
        let bak = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.13").unwrap();
        drop(reader);
        drop(writer);

        let restored_parent = wrap.join("restored");
        let rep = restore_backup_into(
            &bak.path,
            &wrap.join("s2"),
            &wrap.join("f2.json"),
            &[],
            &restored_parent,
            None,
            None,
            LocalRestoreOptions { restore_config: false, create_safety_backup: false },
            "0.0.13",
        )
        .unwrap();
        let restored_db = rep.spaces[0].restored_path.join("cards.sqlite");
        let check = rusqlite::Connection::open(&restored_db).unwrap();
        let rows: Vec<String> = check.prepare("SELECT v FROM t ORDER BY v").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(rows, vec!["initial".to_string(), "only-in-wal".to_string()]);

        let locked_wal_space = wrap.join("LockedWalSpace");
        seed_space(&locked_wal_space, "a.md", "ok");
        let locked_db = locked_wal_space.join("locked.sqlite");
        let lock_conn = rusqlite::Connection::open(&locked_db).unwrap();
        lock_conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('a');").unwrap();
        lock_conn.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; INSERT INTO t VALUES ('in-exclusive-wal');").unwrap();
        assert!(crate::table::sqlite::has_active_wal_or_journal(&locked_db));
        let bad_spaces = vec![BackupSpaceInput { key: "b".into(), name: "Locked".into(), path: locked_wal_space }];
        let err = create_backup_from(&backup_dir, &bad_spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.13").unwrap_err();
        drop(lock_conn);
        assert!(err.to_string().contains("snapshot sqlite"));
    }

    #[test]
    fn restore_relocates_unsafe_unconfigured_original_path_and_rejects_symlinks() {
        let dir = crate::vfs::TestDir::new("backup-unsafe-orig");
        let wrap = dir.path();
        let victim = wrap.join("victim-unrelated-dir");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("precious.txt"), b"must stay").unwrap();
        assert!(!is_safe_in_place_restore_dir(&victim, &[]));

        let empty_dir = wrap.join("empty-dir");
        std::fs::create_dir_all(&empty_dir).unwrap();
        assert!(is_safe_in_place_restore_dir(&empty_dir, &[]));

        #[cfg(unix)]
        {
            let link_parent = wrap.join("restore-target");
            let outside = wrap.join("outside-target");
            std::fs::create_dir_all(&link_parent).unwrap();
            std::fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, link_parent.join("sub")).unwrap();
            assert!(ensure_no_symlink_components(&link_parent, "sub/note.md").is_err());
        }
    }
}
