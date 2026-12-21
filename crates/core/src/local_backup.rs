use crate::vfs::PathExt as _;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;
pub const MANIFEST_KIND: &str = "local_full_backup";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const BACKUP_PREFIX: &str = "oh-my-notes-backup-";
pub const BACKUP_SUFFIX: &str = ".zip";

const TEMP_PREFIX: &str = ".oh-my-notes-backup-";
const TEMP_SUFFIX: &str = ".tmp";
const BIG: u64 = 0xFFFF_FFFF;
const MAX_ZIP_ENTRIES: usize = 200_000;
const MAX_CENTRAL_DIR_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CONFIG_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_TOTAL_RESTORE_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const SAFETY_BACKUP_KEEP: usize = 5;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupTrigger {
    Manual,
    Auto,
}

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
pub struct BackupSpaceInput {
    pub key: String,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateBackupReport {
    pub path: PathBuf,
    pub file_name: String,
    pub created_at: u64,
    pub trigger: BackupTrigger,
    pub space_count: usize,
    pub file_count: usize,
    pub total_bytes: u64,
    pub archive_bytes: u64,
    pub pruned_files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalBackupEntry {
    pub file_name: String,
    pub path: PathBuf,
    pub archive_bytes: u64,
    pub created_at: u64,
    pub trigger: Option<BackupTrigger>,
    pub app_version: String,
    pub platform: String,
    pub space_count: usize,
    pub space_names: Vec<String>,
    pub file_count: usize,
    pub total_bytes: u64,
    pub has_config: bool,
    pub valid: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalRestoreOptions {
    pub restore_config: bool,
    pub create_safety_backup: bool,
}

impl Default for LocalRestoreOptions {
    fn default() -> Self {
        Self {
            restore_config: true,
            create_safety_backup: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredSpaceOutcome {
    pub name: String,
    pub original_path: PathBuf,
    pub restored_path: PathBuf,
    pub file_count: usize,
    pub relocated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalRestoreReport {
    pub spaces: Vec<RestoredSpaceOutcome>,
    pub total_files: usize,
    pub config_files_restored: usize,
    pub folders_restored: bool,
    pub safety_backup_path: Option<PathBuf>,
}

fn is_safe_leaf(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && name != ".."
}

pub fn is_backup_filename(name: &str) -> bool {
    is_safe_leaf(name)
        && name.starts_with(BACKUP_PREFIX)
        && name.ends_with(BACKUP_SUFFIX)
        && name.len() > BACKUP_PREFIX.len() + BACKUP_SUFFIX.len()
}

fn is_temp_backup_filename(name: &str) -> bool {
    name.starts_with(TEMP_PREFIX) && name.ends_with(TEMP_SUFFIX)
}

fn is_avatar_file(name: &str) -> bool {
    is_safe_leaf(name) && name.starts_with("avatar-") && name.ends_with(".png")
}

fn is_theme_file(name: &str) -> bool {
    is_safe_leaf(name) && name.ends_with(".css")
}

fn canonical_or_plain(p: &Path) -> PathBuf {
    crate::top_folders::plain(p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf()))
}

fn local_second(secs: u64) -> u32 {
    ((secs as i64 + crate::time::local_offset()).rem_euclid(60)) as u32
}

pub fn backup_filename_for(secs: u64, seq: u32) -> String {
    let (y, m, d, h, mi) = crate::time::civil(secs);
    let s = local_second(secs);
    if seq <= 1 {
        format!("{BACKUP_PREFIX}{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}{BACKUP_SUFFIX}")
    } else {
        format!("{BACKUP_PREFIX}{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}-{seq}{BACKUP_SUFFIX}")
    }
}

fn next_unique_backup_filename(backup_dir: &Path, secs: u64) -> Result<String> {
    for seq in 1..=9_999u32 {
        let name = backup_filename_for(secs, seq);
        if !backup_dir.join(&name).exists() {
            return Ok(name);
        }
    }
    anyhow::bail!("备份目录中同一秒内已存在过多备份文件")
}

fn backup_name_sort_key(name: &str) -> (String, u32) {
    let stem = name
        .strip_prefix(BACKUP_PREFIX)
        .and_then(|s| s.strip_suffix(BACKUP_SUFFIX))
        .unwrap_or(name);
    if stem.len() > 16
        && let Some((head, tail)) = stem.rsplit_once('-')
        && head.len() == 15
        && head.as_bytes()[8] == b'-'
        && let Ok(seq) = tail.parse::<u32>()
    {
        return (head.to_string(), seq);
    }
    (stem.to_string(), 1)
}

fn is_junk_file(name: &str) -> bool {
    matches!(
        name,
        ".DS_Store" | "Thumbs.db" | "desktop.ini" | "Icon\r" | ".localized" | ".lock"
    ) || name.starts_with("._")
        || name.starts_with(".~lock.")
        || (name.starts_with('.') && name.ends_with(".icloud"))
        || is_temp_backup_filename(name)
        || [
            ".sqlite-journal",
            ".sqlite-wal",
            ".sqlite-shm",
            "-wal",
            "-shm",
            "-journal",
        ]
        .iter()
        .any(|s| name.ends_with(s))
        || name.ends_with(".lock")
}

fn is_skipped_space_dir(rel_parts: &[&str], name: &str) -> bool {
    if matches!(
        name,
        ".git"
            | ".hg"
            | ".svn"
            | ".Trash"
            | ".Trashes"
            | ".fseventsd"
            | ".Spotlight-V100"
            | ".TemporaryItems"
            | "$RECYCLE.BIN"
            | "System Volume Information"
    ) {
        return true;
    }
    if rel_parts.first() == Some(&crate::store::INTERNAL)
        && let Some(sub) = rel_parts.get(1).copied()
    {
        return matches!(
            sub,
            "local" | "cache" | "history-trash" | "moving" | "removed-assets"
        ) || sub.starts_with("before-folders-");
    }
    rel_parts.first() == Some(&crate::store::ASSETS) && rel_parts.get(1).copied() == Some("thumbs")
}

fn is_skipped_internal_file(rel_parts: &[&str]) -> bool {
    if rel_parts.first() != Some(&crate::store::INTERNAL) {
        return false;
    }
    match rel_parts.get(1).copied() {
        Some("storage-sync.json" | "storage-sync-state.json" | "migration.json" | "migration.json.rejected")
            if rel_parts.len() == 2 =>
        {
            true
        }
        Some("local" | "cache" | "history-trash" | "moving" | "removed-assets") => true,
        Some(s) if s.starts_with("before-folders-") => true,
        _ => false,
    }
}

fn sqlite_needs_snapshot(path: &Path) -> bool {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sqlite")) {
        return false;
    }
    let os = path.as_os_str();
    for suffix in ["-wal", "-journal"] {
        let mut s = os.to_os_string();
        s.push(suffix);
        if Path::new(&s).metadata().is_ok_and(|m| m.len() > 0) {
            return true;
        }
    }
    false
}

fn snapshot_sqlite_file(path: &Path) -> Option<PathBuf> {
    let tmp = crate::vfs::temp_dir().join(format!(
        "omn-local-bak-sql-{}-{}.sqlite",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let ok = (|| -> Result<()> {
        let conn = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let _ = conn.busy_timeout(std::time::Duration::from_secs(2));
        conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy().as_ref()])?;
        Ok(())
    })();
    if ok.is_ok() && tmp.is_file() {
        Some(tmp)
    } else {
        let _ = std::fs::remove_file(&tmp);
        None
    }
}

enum ZipSource {
    File(PathBuf),
    TempFile(PathBuf),
    Bytes(Vec<u8>),
}

struct ZipWriteItem {
    name: String,
    source: ZipSource,
    size: u64,
    modified: u64,
}

struct TempGuard(Vec<PathBuf>);

impl Drop for TempGuard {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn is_precompressed(name: &str) -> bool {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "heic"
            | "avif"
            | "zip"
            | "gz"
            | "xz"
            | "bz2"
            | "7z"
            | "rar"
            | "mp3"
            | "m4a"
            | "aac"
            | "mp4"
            | "mov"
            | "m4v"
            | "webm"
            | "docx"
            | "xlsx"
            | "pptx"
            | "epub"
            | "woff"
            | "woff2"
    )
}

fn dos_time(secs: u64) -> (u16, u16) {
    let secs = secs.max(315_532_800);
    let (y, mo, d, h, mi) = crate::time::civil(secs);
    let s = local_second(secs) as u16;
    let date = (((y - 1980).clamp(0, 127) as u16) << 9) | ((mo as u16) << 5) | d as u16;
    (((h as u16) << 11) | ((mi as u16) << 5) | (s / 2), date)
}

struct WrittenRecord {
    name: Vec<u8>,
    method: u16,
    crc: u32,
    size: u64,
    packed: u64,
    offset: u64,
    time: (u16, u16),
    dir: bool,
}

fn write_local_header(w: &mut impl Write, r: &WrittenRecord, zip64: bool) -> Result<()> {
    let mut h = Vec::with_capacity(30 + r.name.len() + 20);
    h.extend(0x0403_4b50u32.to_le_bytes());
    h.extend((if zip64 { 45u16 } else { 20 }).to_le_bytes());
    h.extend(0x0800u16.to_le_bytes());
    h.extend(r.method.to_le_bytes());
    h.extend(r.time.0.to_le_bytes());
    h.extend(r.time.1.to_le_bytes());
    h.extend(r.crc.to_le_bytes());
    let sizes: u32 = if zip64 { u32::MAX } else { 0 };
    h.extend(sizes.to_le_bytes());
    h.extend(sizes.to_le_bytes());
    h.extend((r.name.len() as u16).to_le_bytes());
    h.extend((if zip64 { 20u16 } else { 0 }).to_le_bytes());
    h.extend(&r.name);
    if zip64 {
        h.extend(1u16.to_le_bytes());
        h.extend(16u16.to_le_bytes());
        h.extend([0u8; 16]);
    }
    w.write_all(&h)?;
    Ok(())
}

fn write_central_directory(w: &mut (impl Write + Seek), done: &[WrittenRecord]) -> Result<()> {
    let start = w.stream_position()?;
    for r in done {
        let mut extra = Vec::new();
        if r.size >= BIG {
            extra.extend(r.size.to_le_bytes());
        }
        if r.packed >= BIG {
            extra.extend(r.packed.to_le_bytes());
        }
        if r.offset >= BIG {
            extra.extend(r.offset.to_le_bytes());
        }
        let mut h = Vec::with_capacity(46 + r.name.len() + extra.len() + 4);
        h.extend(0x0201_4b50u32.to_le_bytes());
        h.extend((0x0300u16 | 45).to_le_bytes());
        h.extend((if extra.is_empty() { 20u16 } else { 45 }).to_le_bytes());
        h.extend(0x0800u16.to_le_bytes());
        h.extend(r.method.to_le_bytes());
        h.extend(r.time.0.to_le_bytes());
        h.extend(r.time.1.to_le_bytes());
        h.extend(r.crc.to_le_bytes());
        h.extend((r.packed.min(BIG) as u32).to_le_bytes());
        h.extend((r.size.min(BIG) as u32).to_le_bytes());
        h.extend((r.name.len() as u16).to_le_bytes());
        h.extend((if extra.is_empty() { 0u16 } else { extra.len() as u16 + 4 }).to_le_bytes());
        h.extend(0u16.to_le_bytes());
        h.extend(0u16.to_le_bytes());
        h.extend(0u16.to_le_bytes());
        let mode: u32 = if r.dir { 0o040755 } else { 0o100644 };
        h.extend(((mode << 16) | if r.dir { 0x10 } else { 0 }).to_le_bytes());
        h.extend((r.offset.min(BIG) as u32).to_le_bytes());
        h.extend(&r.name);
        if !extra.is_empty() {
            h.extend(1u16.to_le_bytes());
            h.extend((extra.len() as u16).to_le_bytes());
            h.extend(extra);
        }
        w.write_all(&h)?;
    }
    let end = w.stream_position()?;
    let (count, size) = (done.len() as u64, end - start);
    if count >= 0xFFFF || size >= BIG || start >= BIG {
        let mut z = Vec::with_capacity(76);
        z.extend(0x0606_4b50u32.to_le_bytes());
        z.extend(44u64.to_le_bytes());
        z.extend(45u16.to_le_bytes());
        z.extend(45u16.to_le_bytes());
        z.extend(0u32.to_le_bytes());
        z.extend(0u32.to_le_bytes());
        z.extend(count.to_le_bytes());
        z.extend(count.to_le_bytes());
        z.extend(size.to_le_bytes());
        z.extend(start.to_le_bytes());
        z.extend(0x0706_4b50u32.to_le_bytes());
        z.extend(0u32.to_le_bytes());
        z.extend(end.to_le_bytes());
        z.extend(1u32.to_le_bytes());
        w.write_all(&z)?;
    }
    let mut e = Vec::with_capacity(22);
    e.extend(0x0605_4b50u32.to_le_bytes());
    e.extend([0u8; 4]);
    e.extend((count.min(0xFFFF) as u16).to_le_bytes());
    e.extend((count.min(0xFFFF) as u16).to_le_bytes());
    e.extend((size.min(BIG) as u32).to_le_bytes());
    e.extend((start.min(BIG) as u32).to_le_bytes());
    e.extend(0u16.to_le_bytes());
    w.write_all(&e)?;
    Ok(())
}

fn replace_file(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    for wait in [5, 10, 20, 40, 80, 160, 320, 400] {
        match std::fs::rename(tmp, dest) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(wait));
            }
            r => return r,
        }
    }
    std::fs::rename(tmp, dest)
}

fn write_zip_atomic(items: &[ZipWriteItem], out: &Path) -> Result<u64> {
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建备份目录失败：{}", parent.display()))?;
    }
    let tmp = out.with_file_name(format!(
        "{TEMP_PREFIX}{}-{}{TEMP_SUFFIX}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let result = (|| -> Result<u64> {
        let file = std::fs::File::create(&tmp)
            .with_context(|| format!("创建临时备份文件失败：{}", tmp.display()))?;
        let mut w = BufWriter::with_capacity(1 << 20, file);
        let mut done: Vec<WrittenRecord> = Vec::with_capacity(items.len());
        let mut buf = vec![0u8; 1 << 16];
        for item in items {
            let name_bytes = item.name.as_bytes();
            anyhow::ensure!(name_bytes.len() <= u16::MAX as usize, "归档路径过长：{}", item.name);
            let deflate = !is_precompressed(&item.name) && item.size > 64;
            let zip64 = item.size >= BIG - (BIG >> 4);
            let offset = w.stream_position()?;
            let mut rec = WrittenRecord {
                name: name_bytes.to_vec(),
                method: if deflate { 8 } else { 0 },
                crc: 0,
                size: 0,
                packed: 0,
                offset,
                time: dos_time(item.modified),
                dir: false,
            };
            write_local_header(&mut w, &rec, zip64)?;
            let start = w.stream_position()?;
            let mut crc = flate2::Crc::new();
            let mut written_size = 0u64;
            let mut feed = |r: &mut dyn Read, sink: &mut dyn Write| -> Result<()> {
                loop {
                    let n = r.read(&mut buf)?;
                    if n == 0 {
                        return Ok(());
                    }
                    crc.update(&buf[..n]);
                    written_size += n as u64;
                    sink.write_all(&buf[..n])?;
                }
            };
            let mut reader: Box<dyn Read> = match &item.source {
                ZipSource::File(p) | ZipSource::TempFile(p) => Box::new(
                    std::fs::File::open(p)
                        .with_context(|| format!("读取文件失败：{}", p.display()))?,
                ),
                ZipSource::Bytes(b) => Box::new(std::io::Cursor::new(b.as_slice())),
            };
            if deflate {
                let mut z = flate2::write::DeflateEncoder::new(&mut w, flate2::Compression::default());
                feed(&mut reader, &mut z)?;
                z.finish()?;
            } else {
                feed(&mut reader, &mut w)?;
            }
            let end = w.stream_position()?;
            rec.crc = crc.sum();
            rec.size = written_size;
            rec.packed = end - start;
            anyhow::ensure!(
                zip64 || (rec.size < BIG && rec.packed < BIG),
                "文件 {} 在打包过程中超过 4 GB 限制",
                item.name
            );
            w.seek(SeekFrom::Start(offset + 14))?;
            w.write_all(&rec.crc.to_le_bytes())?;
            if zip64 {
                w.seek(SeekFrom::Start(offset + 30 + rec.name.len() as u64 + 4))?;
                w.write_all(&rec.size.to_le_bytes())?;
                w.write_all(&rec.packed.to_le_bytes())?;
            } else {
                w.write_all(&(rec.packed as u32).to_le_bytes())?;
                w.write_all(&(rec.size as u32).to_le_bytes())?;
            }
            w.seek(SeekFrom::Start(end))?;
            done.push(rec);
        }
        write_central_directory(&mut w, &done)?;
        w.flush()?;
        let final_len = w.stream_position()?;
        let file = w.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(final_len)
    })();
    let archive_bytes = match result {
        Ok(len) => len,
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    };
    if let Err(err) = replace_file(&tmp, out) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| format!("写入备份文件失败：{}", out.display()));
    }
    Ok(archive_bytes)
}

#[derive(Clone, Debug)]
struct ZipEntryInfo {
    name: String,
    method: u16,
    crc: u32,
    packed_size: u64,
    uncompressed_size: u64,
    local_header_offset: u64,
    is_dir: bool,
    is_symlink: bool,
}

struct ZipArchive {
    file: std::fs::File,
    file_len: u64,
    entries: Vec<ZipEntryInfo>,
}

fn read_u16_le(b: &[u8], at: usize) -> Result<u16> {
    let s = b.get(at..at + 2).ok_or_else(|| anyhow::anyhow!("zip 文件结构已损坏"))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(b: &[u8], at: usize) -> Result<u32> {
    let s = b.get(at..at + 4).ok_or_else(|| anyhow::anyhow!("zip 文件结构已损坏"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_le(b: &[u8], at: usize) -> Result<u64> {
    let s = b.get(at..at + 8).ok_or_else(|| anyhow::anyhow!("zip 文件结构已损坏"))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

impl ZipArchive {
    fn open(path: &Path) -> Result<Self> {
        let mut file = std::fs::File::open(path)
            .with_context(|| format!("打开备份文件失败：{}", path.display()))?;
        let file_len = file.metadata()?.len();
        anyhow::ensure!(file_len >= 22, "不是有效的 zip 文件");

        let tail_len = file_len.min(22 + 65_535) as usize;
        let tail_start = file_len - tail_len as u64;
        file.seek(SeekFrom::Start(tail_start))?;
        let mut tail = vec![0u8; tail_len];
        file.read_exact(&mut tail)?;

        let eocd_rel = (0..=tail_len - 22)
            .rev()
            .find(|&i| {
                if tail[i..i + 4] != [0x50, 0x4b, 0x05, 0x06] {
                    return false;
                }
                let comment_len = u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize;
                i + 22 + comment_len == tail_len
            })
            .ok_or_else(|| anyhow::anyhow!("不是有效的 zip 文件"))?;

        let eocd_abs = tail_start + eocd_rel as u64;
        let mut count = u64::from(read_u16_le(&tail, eocd_rel + 10)?);
        let mut cd_size = u64::from(read_u32_le(&tail, eocd_rel + 12)?);
        let mut cd_offset = u64::from(read_u32_le(&tail, eocd_rel + 16)?);

        if eocd_abs >= 20 {
            let mut loc = [0u8; 20];
            file.seek(SeekFrom::Start(eocd_abs - 20))?;
            file.read_exact(&mut loc)?;
            if loc[..4] == [0x50, 0x4b, 0x06, 0x07] {
                let z64_offset = read_u64_le(&loc, 8)?;
                anyhow::ensure!(z64_offset + 56 <= file_len, "Zip64 索引已损坏");
                let mut z64 = [0u8; 56];
                file.seek(SeekFrom::Start(z64_offset))?;
                file.read_exact(&mut z64)?;
                anyhow::ensure!(z64[..4] == [0x50, 0x4b, 0x06, 0x06], "Zip64 目录头无效");
                count = read_u64_le(&z64, 32)?;
                cd_size = read_u64_le(&z64, 40)?;
                cd_offset = read_u64_le(&z64, 48)?;
            }
        }

        anyhow::ensure!(count <= MAX_ZIP_ENTRIES as u64, "备份归档包含过多文件条目");
        anyhow::ensure!(cd_size <= MAX_CENTRAL_DIR_BYTES, "备份归档目录区过大");
        anyhow::ensure!(
            cd_offset.checked_add(cd_size).is_some_and(|end| end <= file_len),
            "zip 目录区越界"
        );

        let mut cd = vec![0u8; cd_size as usize];
        file.seek(SeekFrom::Start(cd_offset))?;
        file.read_exact(&mut cd)?;

        let mut entries = Vec::with_capacity(count as usize);
        let mut pos = 0usize;
        for _ in 0..count {
            anyhow::ensure!(pos + 46 <= cd.len(), "zip 目录条目截断");
            anyhow::ensure!(cd[pos..pos + 4] == [0x50, 0x4b, 0x01, 0x02], "zip 目录条目标记无效");
            let method = read_u16_le(&cd, pos + 10)?;
            let crc = read_u32_le(&cd, pos + 16)?;
            let packed_32 = read_u32_le(&cd, pos + 20)?;
            let uncomp_32 = read_u32_le(&cd, pos + 24)?;
            let name_len = read_u16_le(&cd, pos + 28)? as usize;
            let extra_len = read_u16_le(&cd, pos + 30)? as usize;
            let comment_len = read_u16_le(&cd, pos + 32)? as usize;
            let external_attrs = read_u32_le(&cd, pos + 38)?;
            let local_32 = read_u32_le(&cd, pos + 42)?;

            let name_start = pos + 46;
            let extra_start = name_start + name_len;
            let next_pos = extra_start + extra_len + comment_len;
            anyhow::ensure!(next_pos <= cd.len(), "zip 目录条目越界");

            let name_raw = &cd[name_start..extra_start];
            let name = std::str::from_utf8(name_raw)
                .map_err(|_| anyhow::anyhow!("zip 条目文件名不是有效的 UTF-8"))?
                .to_string();

            let mut uncompressed_size = u64::from(uncomp_32);
            let mut packed_size = u64::from(packed_32);
            let mut local_header_offset = u64::from(local_32);

            if uncomp_32 == u32::MAX || packed_32 == u32::MAX || local_32 == u32::MAX {
                let extra = &cd[extra_start..extra_start + extra_len];
                let mut ep = 0usize;
                let mut found_z64 = false;
                while ep + 4 <= extra.len() {
                    let tag = read_u16_le(extra, ep)?;
                    let sz = read_u16_le(extra, ep + 2)? as usize;
                    ep += 4;
                    anyhow::ensure!(ep + sz <= extra.len(), "zip 扩展字段越界");
                    if tag == 0x0001 {
                        let z = &extra[ep..ep + sz];
                        let mut zp = 0usize;
                        if uncomp_32 == u32::MAX {
                            uncompressed_size = read_u64_le(z, zp)?;
                            zp += 8;
                        }
                        if packed_32 == u32::MAX {
                            packed_size = read_u64_le(z, zp)?;
                            zp += 8;
                        }
                        if local_32 == u32::MAX {
                            local_header_offset = read_u64_le(z, zp)?;
                        }
                        found_z64 = true;
                        break;
                    }
                    ep += sz;
                }
                anyhow::ensure!(found_z64, "缺少 Zip64 扩展字段");
            }

            let unix_type = (external_attrs >> 16) & 0o17_0000;
            let is_symlink = unix_type == 0o12_0000;
            let is_dir = name.ends_with('/') || unix_type == 0o04_0000;

            entries.push(ZipEntryInfo {
                name,
                method,
                crc,
                packed_size,
                uncompressed_size,
                local_header_offset,
                is_dir,
                is_symlink,
            });
            pos = next_pos;
        }

        Ok(Self {
            file,
            file_len,
            entries,
        })
    }

    fn data_offset(&mut self, entry: &ZipEntryInfo) -> Result<u64> {
        anyhow::ensure!(
            entry.local_header_offset.checked_add(30).is_some_and(|e| e <= self.file_len),
            "zip 本地头越界"
        );
        self.file.seek(SeekFrom::Start(entry.local_header_offset))?;
        let mut lh = [0u8; 30];
        self.file.read_exact(&mut lh)?;
        anyhow::ensure!(lh[..4] == [0x50, 0x4b, 0x03, 0x04], "zip 本地头标记无效");
        let name_len = u64::from(read_u16_le(&lh, 26)?);
        let extra_len = u64::from(read_u16_le(&lh, 28)?);
        let data_start = entry
            .local_header_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .ok_or_else(|| anyhow::anyhow!("zip 数据偏移溢出"))?;
        anyhow::ensure!(
            data_start
                .checked_add(entry.packed_size)
                .is_some_and(|end| end <= self.file_len),
            "zip 条目数据越界"
        );
        Ok(data_start)
    }

    fn stream_entry_to(&mut self, entry: &ZipEntryInfo, sink: &mut dyn Write, max_bytes: u64) -> Result<u64> {
        anyhow::ensure!(
            entry.uncompressed_size <= max_bytes,
            "归档文件 {} 体积超出安全限制",
            entry.name
        );
        let data_start = self.data_offset(entry)?;
        self.file.seek(SeekFrom::Start(data_start))?;
        let limited_in = (&mut self.file).take(entry.packed_size);
        let mut decoder: Box<dyn Read> = match entry.method {
            0 => Box::new(limited_in),
            8 => Box::new(flate2::read::DeflateDecoder::new(limited_in)),
            m => anyhow::bail!("不支持的 zip 压缩方式：{m}"),
        };
        let mut buf = [0u8; 64 * 1024];
        let mut crc = flate2::Crc::new();
        let mut total = 0u64;
        loop {
            let n = decoder.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total = total
                .checked_add(n as u64)
                .ok_or_else(|| anyhow::anyhow!("解压大小溢出"))?;
            anyhow::ensure!(
                total <= max_bytes && total <= entry.uncompressed_size,
                "归档文件 {} 解压后超出声明大小",
                entry.name
            );
            crc.update(&buf[..n]);
            sink.write_all(&buf[..n])?;
        }
        anyhow::ensure!(
            total == entry.uncompressed_size,
            "归档文件 {} 解压长度不匹配",
            entry.name
        );
        anyhow::ensure!(
            crc.sum() == entry.crc,
            "归档文件 {} CRC32 校验失败",
            entry.name
        );
        Ok(total)
    }

    fn read_entry_bytes(&mut self, entry: &ZipEntryInfo, max_bytes: u64) -> Result<Vec<u8>> {
        let cap = (entry.uncompressed_size.min(max_bytes)) as usize;
        let mut out = Vec::with_capacity(cap.min(1024 * 1024));
        self.stream_entry_to(entry, &mut out, max_bytes)?;
        Ok(out)
    }

    fn extract_entry_to_file(&mut self, entry: &ZipEntryInfo, dest: &Path, max_bytes: u64) -> Result<u64> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("创建目录失败：{}", parent.display()))?;
        }
        let tmp = dest.with_file_name(format!(
            ".omn-restore-{}-{}.tmp",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let res = (|| -> Result<u64> {
            let file = std::fs::File::create(&tmp)
                .with_context(|| format!("创建文件失败：{}", tmp.display()))?;
            let mut writer = BufWriter::with_capacity(64 * 1024, file);
            let n = self.stream_entry_to(entry, &mut writer, max_bytes)?;
            writer.flush()?;
            Ok(n)
        })();
        let n = match res {
            Ok(n) => n,
            Err(err) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(err);
            }
        };
        if let Err(err) = replace_file(&tmp, dest) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("写入文件失败：{}", dest.display()));
        }
        Ok(n)
    }
}

fn validate_safe_rel_path(raw: &str) -> Result<String> {
    anyhow::ensure!(!raw.is_empty(), "归档路径不能为空");
    anyhow::ensure!(!raw.contains('\0'), "归档路径包含非法空字节");
    anyhow::ensure!(
        !raw.starts_with('/') && !raw.starts_with('\\'),
        "归档包含绝对路径：{raw}"
    );
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    anyhow::ensure!(!trimmed.is_empty(), "归档路径无效：{raw}");
    let mut parts = Vec::new();
    for (idx, seg) in trimmed.split('/').enumerate() {
        anyhow::ensure!(!seg.is_empty() && seg != "." && seg != "..", "归档包含不安全路径：{raw}");
        if idx == 0 && seg.len() >= 2 && seg.as_bytes()[1] == b':' {
            anyhow::bail!("归档包含驱动器绝对路径：{raw}");
        }
        parts.push(seg);
    }
    let rel = Path::new(trimmed);
    anyhow::ensure!(
        rel.components().all(|c| matches!(c, Component::Normal(_))),
        "归档包含非法路径组件：{raw}"
    );
    Ok(parts.join("/"))
}

fn read_manifest_from_archive(zip: &mut ZipArchive) -> Result<LocalBackupManifest> {
    let entry = zip
        .entries
        .iter()
        .find(|e| !e.is_dir && e.name == MANIFEST_FILE)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("不是有效的 Oh My Notes 本地备份（缺少 manifest.json）"))?;
    anyhow::ensure!(!entry.is_symlink, "manifest.json 不能是符号链接");
    let bytes = zip.read_entry_bytes(&entry, MAX_MANIFEST_BYTES)?;
    let manifest: LocalBackupManifest =
        serde_json::from_slice(&bytes).context("备份清单 manifest.json 格式无效")?;
    anyhow::ensure!(
        manifest.kind == MANIFEST_KIND,
        "不支持的备份类型：{}",
        manifest.kind
    );
    anyhow::ensure!(
        manifest.schema_version >= 1 && manifest.schema_version <= SCHEMA_VERSION,
        "此备份由更新版本的 Oh My Notes 创建（schema {}），请先升级应用",
        manifest.schema_version
    );
    Ok(manifest)
}

fn sanitize_folders_json(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut val: serde_json::Value =
        serde_json::from_slice(bytes).context("folders.json 格式无效")?;
    if let Some(arr) = val
        .get_mut("folders")
        .and_then(serde_json::Value::as_array_mut)
    {
        for item in arr {
            if let Some(obj) = item.as_object_mut() {
                obj.remove("bookmark");
            }
        }
    }
    Ok(serde_json::to_vec_pretty(&val)?)
}

fn referenced_avatar(settings_dir: &Path) -> Option<String> {
    let bytes = crate::vfs::read(settings_dir.join("preferences.json")).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let name = val.get("profile_avatar")?.as_str()?.trim().to_string();
    is_avatar_file(&name).then_some(name)
}

fn collect_config_items(
    settings_dir: &Path,
    folders_file: &Path,
    now: u64,
    items: &mut Vec<ZipWriteItem>,
    config_files: &mut Vec<String>,
) -> Result<()> {
    for name in SETTINGS_JSON_FILES.iter().chain(SETTINGS_OTHER_FILES.iter()) {
        let p = settings_dir.join(name);
        if p.fs_is_file() {
            let bytes = crate::store::read_bounded(&p, MAX_CONFIG_FILE_BYTES)?;
            let arc = format!("config/settings/{name}");
            let len = bytes.len() as u64;
            config_files.push(arc.clone());
            items.push(ZipWriteItem {
                name: arc,
                source: ZipSource::Bytes(bytes),
                size: len,
                modified: crate::vfs::file_times(&p).map_or(now, |(_, m)| m),
            });
        }
    }

    if let Some(avatar) = referenced_avatar(settings_dir) {
        let p = settings_dir.join(&avatar);
        if p.fs_is_file() {
            let bytes = crate::store::read_bounded(&p, MAX_CONFIG_FILE_BYTES)?;
            let arc = format!("config/settings/{avatar}");
            let len = bytes.len() as u64;
            config_files.push(arc.clone());
            items.push(ZipWriteItem {
                name: arc,
                source: ZipSource::Bytes(bytes),
                size: len,
                modified: crate::vfs::file_times(&p).map_or(now, |(_, m)| m),
            });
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
            let bytes = crate::store::read_bounded(&p, MAX_CONFIG_FILE_BYTES)?;
            let arc = format!("config/settings/themes/{name}");
            let len = bytes.len() as u64;
            config_files.push(arc.clone());
            items.push(ZipWriteItem {
                name: arc,
                source: ZipSource::Bytes(bytes),
                size: len,
                modified: crate::vfs::file_times(&p).map_or(now, |(_, m)| m),
            });
        }
    }

    if folders_file.fs_is_file() {
        let raw = crate::store::read_bounded(folders_file, MAX_CONFIG_FILE_BYTES)?;
        if let Ok(clean) = sanitize_folders_json(&raw) {
            let arc = "config/folders.json".to_string();
            let len = clean.len() as u64;
            config_files.push(arc.clone());
            items.push(ZipWriteItem {
                name: arc,
                source: ZipSource::Bytes(clean),
                size: len,
                modified: crate::vfs::file_times(folders_file).map_or(now, |(_, m)| m),
            });
        }
    }

    Ok(())
}

fn walk_space_files(
    space_canon: &Path,
    dir: &Path,
    rel_prefix: &str,
    backup_dir_canon: &Path,
    other_space_canons: &[PathBuf],
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("读取目录失败：{}", dir.display())),
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    let dir_is_backup_root = canonical_or_plain(dir) == backup_dir_canon;
    for entry in entries {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let path = entry.path();
        let rel = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };
        let rel_parts: Vec<&str> = rel.split('/').collect();
        if ft.is_dir() {
            if is_skipped_space_dir(&rel_parts, &name) {
                continue;
            }
            let child_canon = canonical_or_plain(&path);
            if child_canon == backup_dir_canon {
                continue;
            }
            if other_space_canons
                .iter()
                .any(|o| *o != space_canon && child_canon == *o)
            {
                continue;
            }
            walk_space_files(
                space_canon,
                &path,
                &rel,
                backup_dir_canon,
                other_space_canons,
                out,
            )?;
        } else if ft.is_file() {
            if is_junk_file(&name) || is_skipped_internal_file(&rel_parts) {
                continue;
            }
            if dir_is_backup_root && is_backup_filename(&name) {
                continue;
            }
            out.push((rel, path));
        }
    }
    Ok(())
}

pub fn create_backup_from(
    backup_dir: &Path,
    spaces: &[BackupSpaceInput],
    settings_dir: &Path,
    folders_file: &Path,
    trigger: BackupTrigger,
    max_count: Option<usize>,
    app_version: &str,
) -> Result<CreateBackupReport> {
    std::fs::create_dir_all(backup_dir)
        .with_context(|| format!("创建备份目录失败：{}", backup_dir.display()))?;
    let backup_dir_canon = canonical_or_plain(backup_dir);
    let now = crate::time::now();

    let mut valid_spaces: Vec<(&BackupSpaceInput, PathBuf)> = Vec::new();
    let mut seen_canons: HashSet<PathBuf> = HashSet::new();
    for sp in spaces {
        if !sp.path.is_dir() {
            continue;
        }
        let canon = canonical_or_plain(&sp.path);
        if canon == backup_dir_canon {
            continue;
        }
        if seen_canons.insert(canon.clone()) {
            valid_spaces.push((sp, canon));
        }
    }
    let all_space_canons: Vec<PathBuf> = valid_spaces.iter().map(|(_, c)| c.clone()).collect();

    let mut temp_guard = TempGuard(Vec::new());
    let mut items: Vec<ZipWriteItem> = Vec::new();
    let mut spaces_meta: Vec<BackupSpaceMeta> = Vec::new();
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;

    for (idx, (sp, space_canon)) in valid_spaces.iter().enumerate() {
        crate::table::sqlite::checkpoint_wal_dir(space_canon);
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        walk_space_files(
            space_canon,
            space_canon,
            "",
            &backup_dir_canon,
            &all_space_canons,
            &mut files,
        )?;
        let prefix = format!("spaces/{idx}");
        let mut space_files = 0usize;
        let mut space_bytes = 0u64;
        for (rel, abs) in files {
            let (source, size) = if sqlite_needs_snapshot(&abs)
                && let Some(snap) = snapshot_sqlite_file(&abs)
            {
                let sz = std::fs::metadata(&snap).map(|m| m.len()).unwrap_or(0);
                temp_guard.0.push(snap.clone());
                (ZipSource::TempFile(snap), sz)
            } else {
                let sz = std::fs::metadata(&abs)
                    .with_context(|| format!("读取文件信息失败：{}", abs.display()))?
                    .len();
                (ZipSource::File(abs.clone()), sz)
            };
            let modified = crate::vfs::file_times(&abs).map_or(now, |(_, m)| m);
            items.push(ZipWriteItem {
                name: format!("{prefix}/{rel}"),
                source,
                size,
                modified,
            });
            space_files += 1;
            space_bytes = space_bytes.saturating_add(size);
        }
        total_files += space_files;
        total_bytes = total_bytes.saturating_add(space_bytes);
        spaces_meta.push(BackupSpaceMeta {
            index: idx,
            key: sp.key.clone(),
            name: sp.name.clone(),
            original_path: sp.path.clone(),
            archive_prefix: prefix,
            file_count: space_files,
            total_bytes: space_bytes,
        });
    }

    let mut config_files = Vec::new();
    collect_config_items(settings_dir, folders_file, now, &mut items, &mut config_files)?;
    let cfg_bytes: u64 = items
        .iter()
        .filter(|i| i.name.starts_with("config/"))
        .map(|i| i.size)
        .sum();
    total_files += config_files.len();
    total_bytes = total_bytes.saturating_add(cfg_bytes);

    anyhow::ensure!(
        !spaces_meta.is_empty() || !config_files.is_empty(),
        "没有可备份的笔记空间或应用配置"
    );

    let manifest = LocalBackupManifest {
        schema_version: SCHEMA_VERSION,
        kind: MANIFEST_KIND.to_string(),
        app_version: app_version.to_string(),
        created_at: now,
        trigger,
        platform: std::env::consts::OS.to_string(),
        spaces: spaces_meta.clone(),
        config_files,
        total_files,
        total_bytes,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let manifest_len = manifest_bytes.len() as u64;
    items.insert(
        0,
        ZipWriteItem {
            name: MANIFEST_FILE.to_string(),
            source: ZipSource::Bytes(manifest_bytes),
            size: manifest_len,
            modified: now,
        },
    );

    let file_name = next_unique_backup_filename(backup_dir, now)?;
    let out_path = backup_dir.join(&file_name);
    let archive_bytes = write_zip_atomic(&items, &out_path)?;
    drop(temp_guard);

    let pruned_files = prune_backups(backup_dir, max_count).unwrap_or_default();

    Ok(CreateBackupReport {
        path: out_path,
        file_name,
        created_at: now,
        trigger,
        space_count: spaces_meta.len(),
        file_count: total_files,
        total_bytes,
        archive_bytes,
        pruned_files,
    })
}

pub fn create_backup(
    backup_dir: &Path,
    spaces: &[BackupSpaceInput],
    trigger: BackupTrigger,
    max_count: Option<usize>,
    app_version: &str,
) -> Result<CreateBackupReport> {
    create_backup_from(
        backup_dir,
        spaces,
        &crate::store::Store::settings_dir(),
        &crate::top_folders::TopFolders::list_file(),
        trigger,
        max_count,
        app_version,
    )
}

pub fn list_backups(backup_dir: &Path) -> Result<Vec<LocalBackupEntry>> {
    if !backup_dir.exists() {
        return Ok(Vec::new());
    }
    let rd = std::fs::read_dir(backup_dir)
        .with_context(|| format!("读取备份目录失败：{}", backup_dir.display()))?;
    let mut entries = Vec::new();
    for item in rd.flatten() {
        let Ok(ft) = item.file_type() else { continue };
        if ft.is_symlink() || !ft.is_file() {
            continue;
        }
        let Some(file_name) = item.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !is_backup_filename(&file_name) {
            continue;
        }
        let path = item.path();
        let meta = std::fs::metadata(&path).ok();
        let archive_bytes = meta.as_ref().map_or(0, std::fs::Metadata::len);
        let fallback_time = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());

        let parsed = ZipArchive::open(&path).and_then(|mut z| read_manifest_from_archive(&mut z));
        match parsed {
            Ok(m) => {
                let space_names = m.spaces.iter().map(|s| s.name.clone()).collect();
                entries.push(LocalBackupEntry {
                    file_name,
                    path,
                    archive_bytes,
                    created_at: m.created_at,
                    trigger: Some(m.trigger),
                    app_version: m.app_version,
                    platform: m.platform,
                    space_count: m.spaces.len(),
                    space_names,
                    file_count: m.total_files,
                    total_bytes: m.total_bytes,
                    has_config: !m.config_files.is_empty(),
                    valid: true,
                    error: None,
                });
            }
            Err(err) => {
                entries.push(LocalBackupEntry {
                    file_name,
                    path,
                    archive_bytes,
                    created_at: fallback_time,
                    trigger: None,
                    app_version: String::new(),
                    platform: String::new(),
                    space_count: 0,
                    space_names: Vec::new(),
                    file_count: 0,
                    total_bytes: 0,
                    has_config: false,
                    valid: false,
                    error: Some(err.to_string()),
                });
            }
        }
    }
    entries.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| backup_name_sort_key(&b.file_name).cmp(&backup_name_sort_key(&a.file_name)))
    });
    Ok(entries)
}

pub fn prune_backups(backup_dir: &Path, max_count: Option<usize>) -> Result<Vec<String>> {
    let Some(limit) = max_count.filter(|&n| n > 0) else {
        return Ok(Vec::new());
    };
    let mut valid: Vec<LocalBackupEntry> = list_backups(backup_dir)?
        .into_iter()
        .filter(|e| e.valid)
        .collect();
    if valid.len() <= limit {
        return Ok(Vec::new());
    }
    valid.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| backup_name_sort_key(&a.file_name).cmp(&backup_name_sort_key(&b.file_name)))
    });
    let excess = valid.len() - limit;
    let mut pruned = Vec::with_capacity(excess);
    for entry in valid.into_iter().take(excess) {
        if delete_backup(backup_dir, &entry.file_name).is_ok() {
            pruned.push(entry.file_name);
        }
    }
    Ok(pruned)
}

pub fn delete_backup(backup_dir: &Path, file_name: &str) -> Result<()> {
    anyhow::ensure!(
        is_backup_filename(file_name),
        "无效的备份文件名：{file_name}"
    );
    let target = backup_dir.join(file_name);
    let sym = std::fs::symlink_metadata(&target)
        .with_context(|| format!("找不到备份文件：{file_name}"))?;
    anyhow::ensure!(!sym.file_type().is_symlink(), "拒绝删除符号链接");
    anyhow::ensure!(sym.file_type().is_file(), "目标不是常规备份文件");
    let dir_canon = canonical_or_plain(backup_dir);
    let parent_canon = target
        .parent()
        .map(canonical_or_plain)
        .ok_or_else(|| anyhow::anyhow!("无法解析备份文件父目录"))?;
    anyhow::ensure!(parent_canon == dir_canon, "备份路径超出备份目录范围");
    std::fs::remove_file(&target).with_context(|| format!("删除备份文件失败：{file_name}"))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfigKind {
    SettingsJson,
    SettingsText,
    Avatar,
    Theme,
    FoldersJson,
}

fn classify_config_entry(rel: &str) -> Option<ConfigKind> {
    if rel == "config/folders.json" {
        return Some(ConfigKind::FoldersJson);
    }
    if let Some(leaf) = rel.strip_prefix("config/settings/") {
        if SETTINGS_JSON_FILES.contains(&leaf) {
            return Some(ConfigKind::SettingsJson);
        }
        if SETTINGS_OTHER_FILES.contains(&leaf) {
            return Some(ConfigKind::SettingsText);
        }
        if is_avatar_file(leaf) {
            return Some(ConfigKind::Avatar);
        }
        if let Some(theme) = leaf.strip_prefix("themes/") && is_theme_file(theme) {
            return Some(ConfigKind::Theme);
        }
    }
    None
}

fn is_safe_restore_target_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    if path.parent().is_none() {
        return false;
    }
    if path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    if let Some(home) = dirs::home_dir() && canonical_or_plain(path) == canonical_or_plain(&home) {
        return false;
    }
    true
}

fn validate_space_archive_prefix(raw: &str) -> Result<String> {
    let clean = validate_safe_rel_path(raw)?;
    let rest = clean
        .strip_prefix("spaces/")
        .ok_or_else(|| anyhow::anyhow!("备份清单包含无效的空间归档前缀：{raw}"))?;
    anyhow::ensure!(
        !rest.is_empty() && !rest.contains('/'),
        "备份清单包含无效的空间归档前缀：{raw}"
    );
    Ok(clean)
}

fn pick_fallback_restore_path(
    default_restore_parent: &Path,
    space_name: &str,
    claimed: &HashSet<PathBuf>,
) -> PathBuf {
    let clean = crate::store::file_name_for(space_name.trim());
    let stem = if clean.is_empty() {
        "Restored-Space".to_string()
    } else {
        format!("Restored-{clean}")
    };
    let mut candidate = default_restore_parent.join(&stem);
    let mut seq = 2u32;
    while claimed.contains(&canonical_or_plain(&candidate))
        || (candidate.exists()
            && std::fs::read_dir(&candidate)
                .map(|mut rd| rd.next().is_some())
                .unwrap_or(true))
    {
        candidate = default_restore_parent.join(format!("{stem}-{seq}"));
        seq += 1;
    }
    candidate
}

fn resolve_space_restore_target(
    space: &BackupSpaceMeta,
    current_spaces: &[BackupSpaceInput],
    default_restore_parent: &Path,
    claimed: &HashSet<PathBuf>,
) -> (PathBuf, bool) {
    let orig = &space.original_path;
    if is_safe_restore_target_path(orig) {
        let orig_canon = canonical_or_plain(orig);
        let usable = (orig.is_dir()
            || (!orig.exists() && orig.parent().is_some_and(Path::is_dir)))
            && !claimed.contains(&orig_canon);
        if usable {
            return (orig.clone(), false);
        }
    }

    let wanted = space.name.trim();
    if !wanted.is_empty() {
        let matches: Vec<&BackupSpaceInput> = current_spaces
            .iter()
            .filter(|s| {
                s.path.is_dir()
                    && !claimed.contains(&canonical_or_plain(&s.path))
                    && (s.name.eq_ignore_ascii_case(wanted)
                        || s.path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.eq_ignore_ascii_case(wanted)))
            })
            .collect();
        if matches.len() == 1 {
            return (matches[0].path.clone(), true);
        }
    }

    (
        pick_fallback_restore_path(default_restore_parent, &space.name, claimed),
        true,
    )
}

fn remove_sqlite_sidecars(path: &Path) {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("sqlite")) {
        return;
    }
    let os = path.as_os_str();
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut s = os.to_os_string();
        s.push(suffix);
        let _ = std::fs::remove_file(Path::new(&s));
    }
}

fn sqlite_sidecar_base(name: &str) -> Option<&str> {
    for suffix in ["-wal", "-shm", "-journal"] {
        if let Some(base) = name.strip_suffix(suffix)
            && Path::new(base)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sqlite"))
        {
            return Some(base);
        }
    }
    None
}

fn clean_stale_space_entries(
    dir: &Path,
    rel_prefix: &str,
    restored_files: &HashSet<String>,
    preserved_dirs: &[PathBuf],
    preserved_files: &[PathBuf],
    preserve_root_backup_zips: bool,
) -> Result<bool> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e).with_context(|| format!("清理目录失败：{}", dir.display())),
    };
    let mut empty = true;
    let is_root = rel_prefix.is_empty();
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            empty = false;
            continue;
        };
        let path = entry.path();
        if ft.is_symlink() {
            empty = false;
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            empty = false;
            continue;
        };
        let rel = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };
        let rel_parts: Vec<&str> = rel.split('/').collect();
        if ft.is_dir() {
            let child_canon = canonical_or_plain(&path);
            if is_skipped_space_dir(&rel_parts, &name)
                || preserved_dirs
                    .iter()
                    .any(|p| child_canon == *p || child_canon.starts_with(p))
            {
                empty = false;
                continue;
            }
            if preserved_dirs.iter().any(|p| p.starts_with(&child_canon)) {
                let _ = clean_stale_space_entries(
                    &path,
                    &rel,
                    restored_files,
                    preserved_dirs,
                    preserved_files,
                    false,
                )?;
                empty = false;
                continue;
            }
            let child_empty = clean_stale_space_entries(
                &path,
                &rel,
                restored_files,
                preserved_dirs,
                preserved_files,
                false,
            )?;
            if child_empty {
                if std::fs::remove_dir(&path).is_err() {
                    empty = false;
                }
            } else {
                empty = false;
            }
        } else if ft.is_file() {
            let file_canon = canonical_or_plain(&path);
            if preserved_files.contains(&file_canon) {
                empty = false;
                continue;
            }
            if is_root && preserve_root_backup_zips && is_backup_filename(&name) {
                empty = false;
                continue;
            }
            if let Some(base) = sqlite_sidecar_base(&name) {
                let base_rel = if rel_prefix.is_empty() {
                    base.to_string()
                } else {
                    format!("{rel_prefix}/{base}")
                };
                if !restored_files.contains(&base_rel) {
                    let _ = std::fs::remove_file(&path);
                    continue;
                }
                empty = false;
                continue;
            }
            if is_skipped_internal_file(&rel_parts) || is_junk_file(&name) {
                empty = false;
                continue;
            }
            if restored_files.contains(&rel) {
                empty = false;
            } else {
                let _ = std::fs::remove_file(&path);
                remove_sqlite_sidecars(&path);
            }
        } else {
            empty = false;
        }
    }
    Ok(empty)
}

fn merge_preserved_local_backup_prefs(
    incoming_bytes: &[u8],
    existing_prefs_path: &Path,
    current_backup_dir: Option<&Path>,
) -> Result<Vec<u8>> {
    let mut incoming: serde_json::Value =
        serde_json::from_slice(incoming_bytes).context("preferences.json 格式无效")?;
    let existing = crate::vfs::read(existing_prefs_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());

    let incoming_dir = incoming
        .get("local_backup_dir")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let incoming_dir_exists = !incoming_dir.is_empty() && Path::new(incoming_dir).is_dir();

    if !incoming_dir_exists && let Some(obj) = incoming.as_object_mut() {
        let mut preserved_dir = existing
            .as_ref()
            .and_then(|e| e.get("local_backup_dir"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if preserved_dir.is_none()
            && let Some(cur) = current_backup_dir.filter(|p| !p.as_os_str().is_empty())
        {
            preserved_dir = Some(cur.to_string_lossy().into_owned());
        }
        if let Some(dir) = preserved_dir {
            obj.insert("local_backup_dir".into(), serde_json::Value::String(dir));
            if let Some(ex) = existing.as_ref() {
                for key in [
                    "local_backup_interval_hours",
                    "local_backup_max_count",
                    "local_backup_last_at",
                ] {
                    if let Some(val) = ex.get(key) {
                        obj.insert(key.into(), val.clone());
                    }
                }
            }
        }
    }
    Ok(serde_json::to_vec_pretty(&incoming)?)
}

fn rewrite_folders_json(
    bytes: &[u8],
    by_key: &HashMap<String, PathBuf>,
    by_orig_path: &HashMap<PathBuf, PathBuf>,
) -> Result<Vec<u8>> {
    let mut val: serde_json::Value =
        serde_json::from_slice(bytes).context("folders.json 格式无效")?;
    if let Some(arr) = val
        .get_mut("folders")
        .and_then(serde_json::Value::as_array_mut)
    {
        for item in arr {
            let Some(obj) = item.as_object_mut() else {
                continue;
            };
            obj.remove("bookmark");
            let key_hit = obj
                .get("key")
                .and_then(serde_json::Value::as_str)
                .and_then(|k| by_key.get(k))
                .cloned();
            let path_hit = obj
                .get("path")
                .and_then(serde_json::Value::as_str)
                .and_then(|p| by_orig_path.get(Path::new(p)))
                .cloned();
            if let Some(target) = key_hit.or(path_hit) {
                obj.insert(
                    "path".into(),
                    serde_json::Value::String(target.to_string_lossy().into_owned()),
                );
            }
        }
    }
    Ok(serde_json::to_vec_pretty(&val)?)
}

#[allow(clippy::too_many_arguments)]
pub fn restore_backup_into(
    archive_path: &Path,
    settings_dir: &Path,
    folders_file: &Path,
    current_spaces: &[BackupSpaceInput],
    default_restore_parent: &Path,
    safety_backup_dir: Option<&Path>,
    current_backup_dir: Option<&Path>,
    opts: LocalRestoreOptions,
    app_version: &str,
) -> Result<LocalRestoreReport> {
    let mut zip = ZipArchive::open(archive_path)?;
    let manifest = read_manifest_from_archive(&mut zip)?;

    let mut validated_entries: Vec<(String, ZipEntryInfo)> = Vec::with_capacity(zip.entries.len());
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut declared_total = 0u64;
    for entry in zip.entries.clone() {
        anyhow::ensure!(!entry.is_symlink, "备份包含不安全的符号链接：{}", entry.name);
        if entry.is_dir {
            let _ = validate_safe_rel_path(&entry.name)?;
            continue;
        }
        let clean = validate_safe_rel_path(&entry.name)?;
        anyhow::ensure!(seen_names.insert(clean.clone()), "备份包含重复文件条目：{clean}");
        anyhow::ensure!(
            entry.uncompressed_size <= MAX_SINGLE_FILE_BYTES,
            "备份文件条目过大：{clean}"
        );
        declared_total = declared_total
            .checked_add(entry.uncompressed_size)
            .ok_or_else(|| anyhow::anyhow!("备份总解压体积超出限制"))?;
        anyhow::ensure!(
            declared_total <= MAX_TOTAL_RESTORE_BYTES,
            "备份总解压体积超出安全限制"
        );
        validated_entries.push((clean, entry));
    }

    let mut config_entries: BTreeMap<String, (ConfigKind, Vec<u8>)> = BTreeMap::new();
    if opts.restore_config {
        for (clean, entry) in &validated_entries {
            if let Some(kind) = classify_config_entry(clean) {
                let bytes = zip.read_entry_bytes(entry, MAX_CONFIG_FILE_BYTES)?;
                match kind {
                    ConfigKind::SettingsJson | ConfigKind::FoldersJson => {
                        let _: serde_json::Value = serde_json::from_slice(&bytes)
                            .with_context(|| format!("备份中的 {clean} JSON 格式无效"))?;
                    }
                    ConfigKind::SettingsText => {
                        let text = std::str::from_utf8(&bytes)
                            .with_context(|| format!("备份中的 {clean} 不是有效的 UTF-8 文本"))?;
                        if clean == "config/settings/board-library.excalidrawlib" {
                            let _: serde_json::Value = serde_json::from_str(text)
                                .with_context(|| format!("备份中的 {clean} JSON 格式无效"))?;
                        }
                    }
                    ConfigKind::Theme => {
                        let _ = std::str::from_utf8(&bytes)
                            .with_context(|| format!("备份中的主题 {clean} 不是有效的 UTF-8 文本"))?;
                    }
                    ConfigKind::Avatar => {}
                }
                config_entries.insert(clean.clone(), (kind, bytes));
            }
        }
    }

    let mut claimed: HashSet<PathBuf> = HashSet::new();
    let mut seen_prefixes: HashSet<String> = HashSet::new();
    let mut resolved_spaces: Vec<(BackupSpaceMeta, String, PathBuf, bool)> = Vec::new();
    let mut by_key: HashMap<String, PathBuf> = HashMap::new();
    let mut by_orig_path: HashMap<PathBuf, PathBuf> = HashMap::new();
    for sp in &manifest.spaces {
        let clean_prefix = validate_space_archive_prefix(&sp.archive_prefix)?;
        anyhow::ensure!(
            seen_prefixes.insert(clean_prefix.clone()),
            "备份清单包含重复的空间归档前缀：{clean_prefix}"
        );
        let (target, relocated) =
            resolve_space_restore_target(sp, current_spaces, default_restore_parent, &claimed);
        claimed.insert(canonical_or_plain(&target));
        if !sp.key.is_empty() {
            by_key.insert(sp.key.clone(), target.clone());
        }
        by_orig_path.insert(sp.original_path.clone(), target.clone());
        resolved_spaces.push((sp.clone(), clean_prefix, target, relocated));
    }

    let safety_backup_path = if opts.create_safety_backup
        && let Some(sdir) = safety_backup_dir
    {
        let has_spaces = current_spaces.iter().any(|s| s.path.is_dir());
        let has_config = SETTINGS_JSON_FILES
            .iter()
            .any(|n| settings_dir.join(n).fs_is_file())
            || folders_file.fs_is_file();
        if has_spaces || has_config {
            create_backup_from(
                sdir,
                current_spaces,
                settings_dir,
                folders_file,
                BackupTrigger::Auto,
                Some(SAFETY_BACKUP_KEEP),
                app_version,
            )
            .ok()
            .map(|r| r.path)
        } else {
            None
        }
    } else {
        None
    };

    let archive_canon = canonical_or_plain(archive_path);
    let backup_dir_canon = current_backup_dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(canonical_or_plain);
    let all_target_canons: Vec<PathBuf> = resolved_spaces
        .iter()
        .map(|(_, _, t, _)| canonical_or_plain(t))
        .collect();

    let mut outcomes = Vec::with_capacity(resolved_spaces.len());
    let mut total_files = 0usize;
    let mut extracted_bytes_total = 0u64;

    for (sp, clean_prefix, target, relocated) in &resolved_spaces {
        if target.is_dir() {
            crate::writers::flush(target);
            crate::objects::close(target);
            crate::objects::settle(target);
        }
        std::fs::create_dir_all(target)
            .with_context(|| format!("创建目标空间目录失败：{}", target.display()))?;
        let target_canon = canonical_or_plain(target);
        let prefix = format!("{clean_prefix}/");
        let mut restored_rel: HashSet<String> = HashSet::new();
        let mut space_file_count = 0usize;

        for (clean, entry) in &validated_entries {
            let Some(rel) = clean.strip_prefix(&prefix) else {
                continue;
            };
            let rel_clean = validate_safe_rel_path(rel)?;
            let dest = target.join(&rel_clean);
            let remaining = MAX_TOTAL_RESTORE_BYTES.saturating_sub(extracted_bytes_total);
            let n = zip.extract_entry_to_file(
                entry,
                &dest,
                MAX_SINGLE_FILE_BYTES.min(remaining),
            )?;
            extracted_bytes_total = extracted_bytes_total.saturating_add(n);
            remove_sqlite_sidecars(&dest);
            restored_rel.insert(rel_clean);
            space_file_count += 1;
        }

        let mut preserved_dirs: Vec<PathBuf> = Vec::new();
        let mut preserve_root_zips = false;
        if let Some(bd) = &backup_dir_canon {
            if *bd == target_canon {
                preserve_root_zips = true;
            } else if bd.starts_with(&target_canon) {
                preserved_dirs.push(bd.clone());
            }
        }
        for other in &all_target_canons {
            if *other != target_canon && other.starts_with(&target_canon) {
                preserved_dirs.push(other.clone());
            }
        }
        let preserved_files = vec![archive_canon.clone()];
        clean_stale_space_entries(
            &target_canon,
            "",
            &restored_rel,
            &preserved_dirs,
            &preserved_files,
            preserve_root_zips,
        )?;

        total_files += space_file_count;
        outcomes.push(RestoredSpaceOutcome {
            name: sp.name.clone(),
            original_path: sp.original_path.clone(),
            restored_path: target.clone(),
            file_count: space_file_count,
            relocated: *relocated,
        });
    }

    let mut config_files_restored = 0usize;
    let mut folders_restored = false;
    if opts.restore_config && !config_entries.is_empty() {
        crate::vfs::create_dir_all(settings_dir)?;
        let incoming_avatar = config_entries.iter().find_map(|(k, (kind, _))| {
            (*kind == ConfigKind::Avatar)
                .then(|| k.strip_prefix("config/settings/").unwrap_or(k).to_string())
        });
        if let Some(keep) = &incoming_avatar
            && let Ok(rd) = crate::vfs::read_dir(settings_dir)
        {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if is_avatar_file(&n) && n != *keep {
                    let _ = crate::vfs::remove_file(e.path());
                }
            }
        }

        for (key, (kind, bytes)) in &config_entries {
            match kind {
                ConfigKind::FoldersJson => {
                    let rewritten = rewrite_folders_json(bytes, &by_key, &by_orig_path)?;
                    if let Some(p) = folders_file.parent() {
                        crate::vfs::create_dir_all(p)?;
                    }
                    crate::store::write_atomic(folders_file, &rewritten)?;
                    folders_restored = true;
                    config_files_restored += 1;
                }
                ConfigKind::Theme => {
                    let leaf = key.strip_prefix("config/settings/themes/").unwrap_or(key);
                    let dir = settings_dir.join("themes");
                    crate::vfs::create_dir_all(&dir)?;
                    crate::store::write_atomic(&dir.join(leaf), bytes)?;
                    config_files_restored += 1;
                }
                ConfigKind::SettingsJson if key == "config/settings/preferences.json" => {
                    let target = settings_dir.join("preferences.json");
                    let merged =
                        merge_preserved_local_backup_prefs(bytes, &target, current_backup_dir)?;
                    crate::store::write_atomic(&target, &merged)?;
                    config_files_restored += 1;
                }
                ConfigKind::SettingsJson | ConfigKind::SettingsText | ConfigKind::Avatar => {
                    let leaf = key.strip_prefix("config/settings/").unwrap_or(key);
                    crate::store::write_atomic(&settings_dir.join(leaf), bytes)?;
                    config_files_restored += 1;
                }
            }
        }
    }

    Ok(LocalRestoreReport {
        spaces: outcomes,
        total_files,
        config_files_restored,
        folders_restored,
        safety_backup_path,
    })
}

fn default_restore_parent_dir() -> PathBuf {
    #[cfg(test)]
    {
        crate::store::Store::app_data_dir().join("restored-spaces")
    }
    #[cfg(not(test))]
    {
        dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(crate::store::Store::app_data_dir)
            .join("Oh My Notes Restored")
    }
}

pub fn restore_backup(
    archive_path: &Path,
    current_spaces: &[BackupSpaceInput],
    current_backup_dir: Option<&Path>,
    opts: LocalRestoreOptions,
    app_version: &str,
) -> Result<LocalRestoreReport> {
    let settings_dir = crate::store::Store::settings_dir();
    let folders_file = crate::top_folders::TopFolders::list_file();
    let default_parent = default_restore_parent_dir();
    let safety_dir = crate::store::Store::app_data_dir().join("local-backup-pre-restore");
    restore_backup_into(
        archive_path,
        &settings_dir,
        &folders_file,
        current_spaces,
        &default_parent,
        Some(&safety_dir),
        current_backup_dir,
        opts,
        app_version,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_space(dir: &Path, doc_name: &str, body: &str) {
        std::fs::create_dir_all(dir.join(".ohmynote/meta")).unwrap();
        std::fs::create_dir_all(dir.join(".ohmynote/local")).unwrap();
        std::fs::create_dir_all(dir.join(".ohmynote/cache")).unwrap();
        std::fs::create_dir_all(dir.join(".assets/thumbs")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join(".ohmynote/format.json"), r#"{"format":5,"id":"lib1"}"#).unwrap();
        std::fs::write(dir.join(".ohmynote/meta/pins.json"), r#"{"pinned":true}"#).unwrap();
        std::fs::write(dir.join(".ohmynote/local/view.json"), r#"{"skip":true}"#).unwrap();
        std::fs::write(dir.join(".ohmynote/cache/c.bin"), b"cache").unwrap();
        std::fs::write(dir.join(".ohmynote/storage-sync.json"), r#"{"secret":"nope"}"#).unwrap();
        std::fs::write(dir.join(".assets/pic.png"), b"\x89PNG\r\n\x1a\npicture").unwrap();
        std::fs::write(dir.join(".assets/thumbs/pic.png"), b"thumb").unwrap();
        std::fs::write(dir.join(".git/HEAD"), b"ref: refs/heads/main\n").unwrap();
        std::fs::write(dir.join(".DS_Store"), b"junk").unwrap();
        std::fs::write(dir.join("._apple"), b"junk").unwrap();
        std::fs::write(dir.join(doc_name), body).unwrap();
        std::fs::write(dir.join("sub/board.excalidraw"), r#"{"type":"excalidraw","elements":[]}"#).unwrap();
    }

    fn seed_settings(settings_dir: &Path, folders_file: &Path, spaces: &[BackupSpaceInput], backup_dir: &Path) {
        std::fs::create_dir_all(settings_dir.join("themes")).unwrap();
        std::fs::write(
            settings_dir.join("preferences.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "language": "zh",
                "profile_avatar": "avatar-1.png",
                "local_backup_dir": backup_dir,
                "local_backup_interval_hours": 12,
                "local_backup_max_count": 10
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(settings_dir.join("shortcuts.json"), r#"{"workspace::NewDoc":"cmd-n"}"#).unwrap();
        std::fs::write(settings_dir.join("settings.json"), r#"{"sidebar_width":260.0}"#).unwrap();
        std::fs::write(settings_dir.join("emoji.json"), r#"{"last":"cat"}"#).unwrap();
        std::fs::write(settings_dir.join("folder-views.json"), r#"{}"#).unwrap();
        std::fs::write(settings_dir.join("spelling-words.txt"), "ohmynotes\n").unwrap();
        std::fs::write(settings_dir.join("board-library.excalidrawlib"), r#"{"libraryItems":[]}"#).unwrap();
        std::fs::write(settings_dir.join("avatar-1.png"), b"\x89PNG\r\n\x1a\nava").unwrap();
        std::fs::write(settings_dir.join("themes/nord.css"), ":root { --theme-name: \"Nord\"; }\n").unwrap();
        std::fs::write(settings_dir.join("storage-sync.json"), r#"{"s3":{"secret_access_key":"TOP_SECRET"}}"#).unwrap();
        let folders_arr: Vec<_> = spaces
            .iter()
            .map(|s| {
                serde_json::json!({
                    "key": s.key,
                    "path": s.path,
                    "bookmark": "macos-opaque",
                    "space_name": s.name
                })
            })
            .collect();
        std::fs::write(
            folders_file,
            serde_json::to_vec_pretty(&serde_json::json!({
                "v": 1,
                "active_space": spaces.first().map(|s| s.key.as_str()),
                "folders": folders_arr
            }))
            .unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn multi_space_backup_filters_junk_secrets_and_restores_cleanly() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-full");
        let space_a = wrap.join("Work");
        let space_b = wrap.join("Personal");
        let settings_dir = wrap.join("app/settings");
        let folders_file = wrap.join("app/folders.json");
        let backup_dir = wrap.join("icloud-backups");

        seed_space(&space_a, "note-a.md", "# Work v1\n");
        seed_space(&space_b, "note-b.md", "# Personal v1\n");

        let spaces = vec![
            BackupSpaceInput { key: "k1".into(), name: "Work".into(), path: space_a.clone() },
            BackupSpaceInput { key: "k2".into(), name: "Personal".into(), path: space_b.clone() },
        ];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let report = create_backup_from(
            &backup_dir,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();
        assert!(report.path.is_file());
        assert!(is_backup_filename(&report.file_name));
        assert_eq!(report.space_count, 2);
        assert!(report.pruned_files.is_empty());

        let zip = ZipArchive::open(&report.path).unwrap();
        let names: Vec<String> = zip.entries.iter().map(|e| e.name.clone()).collect();
        assert!(names.contains(&MANIFEST_FILE.to_string()));
        assert!(names.contains(&"spaces/0/note-a.md".to_string()));
        assert!(names.contains(&"spaces/0/.assets/pic.png".to_string()));
        assert!(names.contains(&"spaces/0/.ohmynote/meta/pins.json".to_string()));
        assert!(names.contains(&"spaces/1/note-b.md".to_string()));
        assert!(names.contains(&"config/settings/preferences.json".to_string()));
        assert!(names.contains(&"config/settings/themes/nord.css".to_string()));
        assert!(names.contains(&"config/folders.json".to_string()));
        assert!(!names.iter().any(|n| n.contains("storage-sync")), "secrets excluded: {names:?}");
        assert!(!names.iter().any(|n| n.contains(".DS_Store")));
        assert!(!names.iter().any(|n| n.contains(".git")));
        assert!(!names.iter().any(|n| n.contains(".ohmynote/local")));
        assert!(!names.iter().any(|n| n.contains(".ohmynote/cache")));
        assert!(!names.iter().any(|n| n.contains(".assets/thumbs")));

        let listed = list_backups(&backup_dir).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].valid);
        assert_eq!(listed[0].trigger, Some(BackupTrigger::Manual));
        assert_eq!(listed[0].space_count, 2);
        assert_eq!(listed[0].space_names, vec!["Work", "Personal"]);

        std::fs::write(space_a.join("note-a.md"), "# Work v2 modified\n").unwrap();
        std::fs::write(space_a.join("stale.md"), "should vanish after restore").unwrap();
        std::fs::write(settings_dir.join("preferences.json"), r#"{"language":"en"}"#).unwrap();

        let safety_dir = wrap.join("safety");
        let restore_parent = wrap.join("restored-fallback");
        let restored = restore_backup_into(
            &report.path,
            &settings_dir,
            &folders_file,
            &spaces,
            &restore_parent,
            Some(&safety_dir),
            Some(&backup_dir),
            LocalRestoreOptions::default(),
            "0.0.5",
        )
        .unwrap();

        assert_eq!(restored.spaces.len(), 2);
        assert!(!restored.spaces[0].relocated);
        assert!(restored.folders_restored);
        assert!(restored.safety_backup_path.as_ref().is_some_and(|p| p.is_file()));
        assert_eq!(std::fs::read_to_string(space_a.join("note-a.md")).unwrap(), "# Work v1\n");
        assert!(!space_a.join("stale.md").exists());
        assert_eq!(
            std::fs::read_to_string(settings_dir.join("storage-sync.json")).unwrap(),
            r#"{"s3":{"secret_access_key":"TOP_SECRET"}}"#
        );
        let restored_prefs = std::fs::read_to_string(settings_dir.join("preferences.json")).unwrap();
        assert!(restored_prefs.contains("\"language\": \"zh\""));
    }

    #[test]
    fn recursion_guard_skips_backup_dir_inside_space_and_preserves_it_on_restore() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-recurse");
        let space = wrap.join("MySpace");
        let backup_dir = space.join("Backups");
        let settings_dir = wrap.join("settings");
        let folders_file = wrap.join("folders.json");

        seed_space(&space, "hello.md", "v1");
        std::fs::create_dir_all(&backup_dir).unwrap();
        std::fs::write(backup_dir.join("unrelated.txt"), "keep me").unwrap();

        let spaces = vec![BackupSpaceInput {
            key: "s1".into(),
            name: "MySpace".into(),
            path: space.clone(),
        }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let r1 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        let r2 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Auto, None, "0.0.5").unwrap();

        let zip = ZipArchive::open(&r2.path).unwrap();
        assert!(!zip.entries.iter().any(|e| e.name.contains("Backups/")));
        assert!(!zip.entries.iter().any(|e| e.name.contains(&r1.file_name)));

        std::fs::write(space.join("hello.md"), "v2").unwrap();
        restore_backup_into(
            &r1.path,
            &settings_dir,
            &folders_file,
            &spaces,
            &wrap.join("fallback"),
            None,
            Some(&backup_dir),
            LocalRestoreOptions::default(),
            "0.0.5",
        )
        .unwrap();

        assert_eq!(std::fs::read_to_string(space.join("hello.md")).unwrap(), "v1");
        assert!(r1.path.is_file());
        assert!(r2.path.is_file());
        assert_eq!(std::fs::read_to_string(backup_dir.join("unrelated.txt")).unwrap(), "keep me");
    }

    #[test]
    fn retention_pruning_respects_unlimited_and_removes_oldest_only() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-prune");
        let space = wrap.join("Space");
        let settings_dir = wrap.join("settings");
        let folders_file = wrap.join("folders.json");
        let backup_dir = wrap.join("backups");
        seed_space(&space, "doc.md", "hi");
        let spaces = vec![BackupSpaceInput { key: "k".into(), name: "Space".into(), path: space }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        std::fs::create_dir_all(&backup_dir).unwrap();
        std::fs::write(backup_dir.join("other-user-file.zip"), b"not ours").unwrap();
        std::fs::write(backup_dir.join("oh-my-notes-backup-corrupt.zip"), b"not a zip").unwrap();

        let r1 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        let r2 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        let r3 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Manual, None, "0.0.5").unwrap();
        assert!(r1.pruned_files.is_empty() && r2.pruned_files.is_empty() && r3.pruned_files.is_empty());

        let r4 = create_backup_from(&backup_dir, &spaces, &settings_dir, &folders_file, BackupTrigger::Auto, Some(2), "0.0.5").unwrap();
        assert_eq!(r4.pruned_files, vec![r1.file_name.clone(), r2.file_name.clone()]);
        assert!(!r1.path.exists());
        assert!(!r2.path.exists());
        assert!(r3.path.is_file());
        assert!(r4.path.is_file());
        assert!(backup_dir.join("other-user-file.zip").is_file());
        assert!(backup_dir.join("oh-my-notes-backup-corrupt.zip").is_file());

        let listed = list_backups(&backup_dir).unwrap();
        let valid_names: Vec<_> = listed.iter().filter(|e| e.valid).map(|e| e.file_name.as_str()).collect();
        assert_eq!(valid_names, vec![r4.file_name.as_str(), r3.file_name.as_str()]);
        assert!(listed.iter().any(|e| !e.valid && e.file_name == "oh-my-notes-backup-corrupt.zip"));

        let pruned_to_one = prune_backups(&backup_dir, Some(1)).unwrap();
        assert_eq!(pruned_to_one, vec![r3.file_name.clone()]);
        assert!(r4.path.is_file());
    }

    #[test]
    fn delete_backup_rejects_traversal_and_unrelated_files() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-del");
        let backup_dir = wrap.join("backups");
        std::fs::create_dir_all(&backup_dir).unwrap();
        let outside = wrap.join("oh-my-notes-backup-20260101-000000.zip");
        std::fs::write(&outside, b"outside").unwrap();
        std::fs::write(backup_dir.join("notes.zip"), b"user").unwrap();
        let valid_name = "oh-my-notes-backup-20260101-120000.zip";
        std::fs::write(backup_dir.join(valid_name), b"target").unwrap();

        assert!(delete_backup(&backup_dir, "../oh-my-notes-backup-20260101-000000.zip").is_err());
        assert!(delete_backup(&backup_dir, "notes.zip").is_err());
        assert!(delete_backup(&backup_dir, ".oh-my-notes-backup-hidden.zip").is_err());
        assert!(outside.is_file());
        assert!(backup_dir.join("notes.zip").is_file());

        delete_backup(&backup_dir, valid_name).unwrap();
        assert!(!backup_dir.join(valid_name).exists());
    }

    #[test]
    fn cross_machine_restore_relocates_missing_paths_and_preserves_local_backup_dir() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-cross");
        let src_space_matched = wrap.join("src-machine/Work");
        let src_space_new = wrap.join("src-machine/Travel");
        let src_settings = wrap.join("src-machine/settings");
        let src_folders = wrap.join("src-machine/folders.json");
        let src_backup_dir = wrap.join("src-machine/backups");

        seed_space(&src_space_matched, "work.md", "from other pc");
        seed_space(&src_space_new, "trip.md", "kyoto");
        let src_spaces = vec![
            BackupSpaceInput { key: "k-work".into(), name: "Work".into(), path: src_space_matched.clone() },
            BackupSpaceInput { key: "k-travel".into(), name: "Travel".into(), path: src_space_new.clone() },
        ];
        seed_settings(&src_settings, &src_folders, &src_spaces, &src_backup_dir);

        let report = create_backup_from(
            &src_backup_dir,
            &src_spaces,
            &src_settings,
            &src_folders,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();

        let archive_copy = wrap.join("dst-machine/backups").join(&report.file_name);
        std::fs::create_dir_all(archive_copy.parent().unwrap()).unwrap();
        std::fs::copy(&report.path, &archive_copy).unwrap();
        std::fs::remove_dir_all(wrap.join("src-machine")).unwrap();

        let dst_work = wrap.join("dst-machine/spaces/Work");
        std::fs::create_dir_all(&dst_work).unwrap();
        let dst_settings = wrap.join("dst-machine/settings");
        let dst_folders = wrap.join("dst-machine/folders.json");
        let dst_backup_dir = wrap.join("dst-machine/backups");
        let dst_fallback = wrap.join("dst-machine/restored");
        std::fs::create_dir_all(&dst_settings).unwrap();
        std::fs::write(
            dst_settings.join("preferences.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "local_backup_dir": dst_backup_dir,
                "local_backup_interval_hours": 24,
                "local_backup_max_count": 5
            }))
            .unwrap(),
        )
        .unwrap();

        let dst_current_spaces = vec![BackupSpaceInput {
            key: "local-work".into(),
            name: "Work".into(),
            path: dst_work.clone(),
        }];
        let rep = restore_backup_into(
            &archive_copy,
            &dst_settings,
            &dst_folders,
            &dst_current_spaces,
            &dst_fallback,
            None,
            Some(&dst_backup_dir),
            LocalRestoreOptions::default(),
            "0.0.5",
        )
        .unwrap();

        assert_eq!(rep.spaces.len(), 2);
        assert_eq!(rep.spaces[0].restored_path, dst_work);
        assert!(rep.spaces[0].relocated);
        assert_eq!(rep.spaces[1].restored_path, dst_fallback.join("Restored-Travel"));
        assert!(rep.spaces[1].relocated);
        assert_eq!(std::fs::read_to_string(dst_work.join("work.md")).unwrap(), "from other pc");
        assert_eq!(
            std::fs::read_to_string(dst_fallback.join("Restored-Travel/trip.md")).unwrap(),
            "kyoto"
        );

        let prefs_val: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dst_settings.join("preferences.json")).unwrap()).unwrap();
        assert_eq!(
            prefs_val.get("local_backup_dir").and_then(serde_json::Value::as_str),
            Some(dst_backup_dir.to_string_lossy().as_ref())
        );
        assert_eq!(
            prefs_val.get("local_backup_interval_hours").and_then(serde_json::Value::as_u64),
            Some(24)
        );
        assert_eq!(
            prefs_val.get("local_backup_max_count").and_then(serde_json::Value::as_u64),
            Some(5)
        );

        let folders_text = std::fs::read_to_string(&dst_folders).unwrap();
        assert!(folders_text.contains(&dst_work.to_string_lossy().replace('\\', "\\\\")));
        assert!(folders_text.contains("Restored-Travel"));
    }

    #[test]
    fn restore_rejects_zip_slip_entries() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-slip");
        let evil_zip = wrap.join("oh-my-notes-backup-20260101-000000.zip");
        let manifest = LocalBackupManifest {
            schema_version: SCHEMA_VERSION,
            kind: MANIFEST_KIND.into(),
            app_version: "0.0.5".into(),
            created_at: 100,
            trigger: BackupTrigger::Manual,
            platform: "macos".into(),
            spaces: vec![BackupSpaceMeta {
                index: 0,
                key: "k1".into(),
                name: "S".into(),
                original_path: wrap.join("S"),
                archive_prefix: "spaces/0".into(),
                file_count: 1,
                total_bytes: 4,
            }],
            config_files: vec![],
            total_files: 1,
            total_bytes: 4,
        };
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let items = vec![
            ZipWriteItem {
                name: MANIFEST_FILE.into(),
                source: ZipSource::Bytes(manifest_bytes.clone()),
                size: manifest_bytes.len() as u64,
                modified: 100,
            },
            ZipWriteItem {
                name: "spaces/0/../../pwned.txt".into(),
                source: ZipSource::Bytes(b"evil".to_vec()),
                size: 4,
                modified: 100,
            },
        ];
        write_zip_atomic(&items, &evil_zip).unwrap();

        let err = restore_backup_into(
            &evil_zip,
            &wrap.join("settings"),
            &wrap.join("folders.json"),
            &[],
            &wrap.join("fallback"),
            None,
            None,
            LocalRestoreOptions::default(),
            "0.0.5",
        )
        .unwrap_err();
        assert!(err.to_string().contains("不安全路径"), "unexpected error: {err:#}");
        assert!(!wrap.join("pwned.txt").exists());
    }

    #[test]
    fn backup_dir_as_parent_of_space_still_backs_up_nested_subfolders() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-parent");
        let backup_dir = wrap.join("icloud-drive");
        let space = backup_dir.join("Notes");
        let settings_dir = wrap.join("settings");
        let folders_file = wrap.join("folders.json");

        seed_space(&space, "root.md", "root note");
        std::fs::create_dir_all(space.join("projects/2026")).unwrap();
        std::fs::write(space.join("projects/2026/plan.md"), "deep note").unwrap();

        let spaces = vec![BackupSpaceInput {
            key: "k1".into(),
            name: "Notes".into(),
            path: space.clone(),
        }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let report = create_backup_from(
            &backup_dir,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();
        let zip = ZipArchive::open(&report.path).unwrap();
        let names: Vec<String> = zip.entries.iter().map(|e| e.name.clone()).collect();
        assert!(names.contains(&"spaces/0/root.md".to_string()));
        assert!(names.contains(&"spaces/0/projects/2026/plan.md".to_string()));
        assert!(names.contains(&"spaces/0/sub/board.excalidraw".to_string()));
    }

    #[test]
    fn sqlite_wal_database_is_safely_backed_up_and_restored() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-sqlite");
        let space = wrap.join("Tables");
        let settings_dir = wrap.join("settings");
        let folders_file = wrap.join("folders.json");
        let backup_dir = wrap.join("backups");
        seed_space(&space, "readme.md", "tables");

        let db_path = space.join("tasks.sqlite");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode=WAL; CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO items VALUES (1, 'alpha');",
            )
            .unwrap();
            let spaces = vec![BackupSpaceInput {
                key: "t1".into(),
                name: "Tables".into(),
                path: space.clone(),
            }];
            seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

            let report = create_backup_from(
                &backup_dir,
                &spaces,
                &settings_dir,
                &folders_file,
                BackupTrigger::Manual,
                None,
                "0.0.5",
            )
            .unwrap();
            let zip = ZipArchive::open(&report.path).unwrap();
            assert!(zip.entries.iter().any(|e| e.name == "spaces/0/tasks.sqlite"));
            assert!(!zip.entries.iter().any(|e| e.name.ends_with("-wal") || e.name.ends_with("-shm")));

            conn.execute("UPDATE items SET name = 'mutated' WHERE id = 1", []).unwrap();
            drop(conn);

            restore_backup_into(
                &report.path,
                &settings_dir,
                &folders_file,
                &spaces,
                &wrap.join("fallback"),
                None,
                Some(&backup_dir),
                LocalRestoreOptions::default(),
                "0.0.5",
            )
            .unwrap();
        }

        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let val: String = conn
            .query_row("SELECT name FROM items WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(val, "alpha");
    }

    #[test]
    fn restore_without_config_preserves_settings_and_equal_backup_dir_is_skipped() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-opts");
        let space = wrap.join("Notes");
        let settings_dir = wrap.join("settings");
        let folders_file = wrap.join("folders.json");
        let backup_dir = wrap.join("backups");
        seed_space(&space, "doc.md", "original");
        let spaces = vec![BackupSpaceInput {
            key: "k1".into(),
            name: "Notes".into(),
            path: space.clone(),
        }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let report = create_backup_from(
            &backup_dir,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();

        std::fs::write(space.join("doc.md"), "changed").unwrap();
        std::fs::write(settings_dir.join("preferences.json"), r#"{"language":"ja"}"#).unwrap();

        let restored = restore_backup_into(
            &report.path,
            &settings_dir,
            &folders_file,
            &spaces,
            &wrap.join("fallback"),
            None,
            Some(&backup_dir),
            LocalRestoreOptions {
                restore_config: false,
                create_safety_backup: false,
            },
            "0.0.5",
        )
        .unwrap();
        assert!(!restored.folders_restored);
        assert_eq!(restored.config_files_restored, 0);
        assert!(restored.safety_backup_path.is_none());
        assert_eq!(std::fs::read_to_string(space.join("doc.md")).unwrap(), "original");
        assert_eq!(
            std::fs::read_to_string(settings_dir.join("preferences.json")).unwrap(),
            r#"{"language":"ja"}"#
        );

        let same_dir_report = create_backup_from(
            &space,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();
        assert_eq!(same_dir_report.space_count, 0);
        let zip = ZipArchive::open(&same_dir_report.path).unwrap();
        assert!(!zip.entries.iter().any(|e| e.name.starts_with("spaces/")));
    }

    #[test]
    fn restore_rejects_crafted_manifest_archive_prefix() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-bad-prefix");
        for bad_prefix in ["config", "config/settings", "../spaces/0", "spaces/0/extra", ""] {
            let bad_zip = wrap.join(format!("oh-my-notes-backup-bad-{}.zip", uuid::Uuid::new_v4()));
            let manifest = LocalBackupManifest {
                schema_version: SCHEMA_VERSION,
                kind: MANIFEST_KIND.into(),
                app_version: "0.0.5".into(),
                created_at: 100,
                trigger: BackupTrigger::Manual,
                platform: "macos".into(),
                spaces: vec![BackupSpaceMeta {
                    index: 0,
                    key: "k1".into(),
                    name: "Crafted".into(),
                    original_path: wrap.join("target-space"),
                    archive_prefix: bad_prefix.into(),
                    file_count: 1,
                    total_bytes: 2,
                }],
                config_files: vec!["config/settings/preferences.json".into()],
                total_files: 1,
                total_bytes: 2,
            };
            let m_bytes = serde_json::to_vec(&manifest).unwrap();
            let items = vec![
                ZipWriteItem {
                    name: MANIFEST_FILE.into(),
                    source: ZipSource::Bytes(m_bytes.clone()),
                    size: m_bytes.len() as u64,
                    modified: 100,
                },
                ZipWriteItem {
                    name: "config/settings/preferences.json".into(),
                    source: ZipSource::Bytes(b"{}".to_vec()),
                    size: 2,
                    modified: 100,
                },
            ];
            write_zip_atomic(&items, &bad_zip).unwrap();
            let err = restore_backup_into(
                &bad_zip,
                &wrap.join("settings"),
                &wrap.join("folders.json"),
                &[],
                &wrap.join("fallback"),
                None,
                None,
                LocalRestoreOptions::default(),
                "0.0.5",
            )
            .unwrap_err();
            assert!(!wrap.join("target-space").exists(), "prefix {bad_prefix:?} must not extract: {err:#}");
        }
    }

    #[test]
    fn restore_cleans_stale_sqlite_files_and_their_sidecars() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-stale-sql");
        let space = wrap.join("Space");
        let settings_dir = wrap.join("settings");
        let folders_file = wrap.join("folders.json");
        let backup_dir = wrap.join("backups");
        seed_space(&space, "keep.md", "v1");
        let spaces = vec![BackupSpaceInput {
            key: "k1".into(),
            name: "Space".into(),
            path: space.clone(),
        }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);

        let report = create_backup_from(
            &backup_dir,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();

        let stale_dir = space.join("extra-tables");
        std::fs::create_dir_all(&stale_dir).unwrap();
        std::fs::write(stale_dir.join("old.sqlite"), b"db").unwrap();
        std::fs::write(stale_dir.join("old.sqlite-wal"), b"wal").unwrap();
        std::fs::write(stale_dir.join("old.sqlite-shm"), b"shm").unwrap();
        std::fs::write(stale_dir.join("old.sqlite-journal"), b"jnl").unwrap();

        restore_backup_into(
            &report.path,
            &settings_dir,
            &folders_file,
            &spaces,
            &wrap.join("fallback"),
            None,
            Some(&backup_dir),
            LocalRestoreOptions::default(),
            "0.0.5",
        )
        .unwrap();

        assert!(!stale_dir.join("old.sqlite").exists());
        assert!(!stale_dir.join("old.sqlite-wal").exists());
        assert!(!stale_dir.join("old.sqlite-shm").exists());
        assert!(!stale_dir.join("old.sqlite-journal").exists());
        assert!(!stale_dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn restore_relocates_when_original_path_is_a_symlink() {
        let wrap = crate::vfs::TestDir::new("omn-local-bak-symlink");
        let space = wrap.join("Space");
        let outside = wrap.join("outside-target");
        let settings_dir = wrap.join("settings");
        let folders_file = wrap.join("folders.json");
        let backup_dir = wrap.join("backups");
        seed_space(&space, "doc.md", "safe");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("precious.txt"), "untouched").unwrap();

        let spaces = vec![BackupSpaceInput {
            key: "k1".into(),
            name: "Space".into(),
            path: space.clone(),
        }];
        seed_settings(&settings_dir, &folders_file, &spaces, &backup_dir);
        let report = create_backup_from(
            &backup_dir,
            &spaces,
            &settings_dir,
            &folders_file,
            BackupTrigger::Manual,
            None,
            "0.0.5",
        )
        .unwrap();

        std::fs::remove_dir_all(&space).unwrap();
        std::os::unix::fs::symlink(&outside, &space).unwrap();

        let fallback = wrap.join("fallback");
        let restored = restore_backup_into(
            &report.path,
            &settings_dir,
            &folders_file,
            &[],
            &fallback,
            None,
            Some(&backup_dir),
            LocalRestoreOptions::default(),
            "0.0.5",
        )
        .unwrap();

        assert!(restored.spaces[0].relocated);
        assert_eq!(restored.spaces[0].restored_path, fallback.join("Restored-Space"));
        assert_eq!(std::fs::read_to_string(outside.join("precious.txt")).unwrap(), "untouched");
        assert!(!outside.join("doc.md").exists());
        assert_eq!(
            std::fs::read_to_string(fallback.join("Restored-Space/doc.md")).unwrap(),
            "safe"
        );
    }
}
