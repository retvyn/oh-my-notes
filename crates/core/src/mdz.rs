use crate::docx_export::locate_local_file;
use crate::model::*;
use crate::vfs::PathExt as _;
use anyhow::{Context as _, Result};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

pub const MDZ_FORMAT: &str = "mdz";
pub const MDZ_VERSION: u32 = 1;
pub const DEFAULT_ENTRY: &str = "index.md";
pub const MANIFEST_ENTRY: &str = "manifest.json";
pub const MAX_MDZ_ENTRIES: usize = 10_000;
pub const MAX_MDZ_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_MDZ_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MdzManifest {
    pub format: String,
    pub version: u32,
    pub entry: String,
    pub title: String,
    pub generator: String,
    pub created_at: u64,
    pub modified_at: u64,
    #[serde(default)]
    pub assets: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MdzExportOptions<'a> {
    pub library_dir: Option<&'a Path>,
    pub base_dir: Option<&'a Path>,
    pub sub_pages: &'a [String],
    pub entry_name: Option<&'a str>,
}

#[derive(Clone, Debug, Default)]
pub struct MdzSaveOptions<'a> {
    pub library_dir: Option<&'a Path>,
    pub base_dir: Option<&'a Path>,
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MdzReport {
    pub bytes_written: usize,
    pub bundled_assets: usize,
    pub preserved_entries: usize,
    pub missing_assets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveFingerprint {
    pub len: u64,
    pub modified_ns: Option<u128>,
    pub sha256: [u8; 32],
}

#[cfg(not(target_family = "wasm"))]
impl ArchiveFingerprint {
    pub fn of(path: &Path) -> Result<Self> {
        let meta = std::fs::metadata(path).with_context(|| format!("读取归档状态失败：{}", path.display()))?;
        let modified_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos());
        let mut file = std::fs::File::open(path).with_context(|| format!("读取归档失败：{}", path.display()))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            hasher.update(&buf[..n]);
        }
        let digest = hasher.finalize();
        let mut sha256 = [0u8; 32];
        sha256.copy_from_slice(&digest);
        Ok(Self { len: total, modified_ns, sha256 })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternallyModified {
    pub path: PathBuf,
}

impl std::fmt::Display for ExternallyModified {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "归档已在外部被修改，已取消覆盖保存：{}", self.path.display())
    }
}

impl std::error::Error for ExternallyModified {}

pub fn is_mdz_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mdz"))
}

fn normalize_entry_name(raw: Option<&str>) -> Result<String> {
    let entry_name = match raw {
        Some(r) => crate::zip_io::validate_safe_rel_path(r)?,
        None => DEFAULT_ENTRY.to_string(),
    };
    anyhow::ensure!(
        !entry_name.eq_ignore_ascii_case(MANIFEST_ENTRY),
        ".mdz 主文档路径不能与 {MANIFEST_ENTRY} 冲突"
    );
    Ok(entry_name)
}

pub fn export_mdz_bytes(doc: &Document, opts: &MdzExportOptions) -> Result<(Vec<u8>, MdzReport)> {
    let now = crate::time::now();
    let entry_name = normalize_entry_name(opts.entry_name)?;
    let built = prepare_export(doc, &entry_name, opts.library_dir, opts.base_dir, opts.sub_pages, now)?;
    let bytes = crate::zip_io::pack_bytes(|z| {
        z.add_stored_bytes(MANIFEST_ENTRY, &built.manifest_bytes, now)?;
        z.add_bytes(&entry_name, &built.markdown_bytes, now)?;
        for (rel, data) in &built.assets {
            z.add_bytes(rel, data, now)?;
        }
        Ok(())
    })?;
    let report = MdzReport {
        bytes_written: bytes.len(),
        bundled_assets: built.assets.len(),
        preserved_entries: 0,
        missing_assets: built.missing_assets,
    };
    Ok((bytes, report))
}

#[cfg(not(target_family = "wasm"))]
pub fn export_mdz(doc: &Document, out: &Path, opts: &MdzExportOptions) -> Result<MdzReport> {
    let now = crate::time::now();
    let entry_name = normalize_entry_name(opts.entry_name)?;
    let built = prepare_export(doc, &entry_name, opts.library_dir, opts.base_dir, opts.sub_pages, now)?;
    let expected_count = 2 + built.assets.len();
    let total_bytes = write_verified_mdz(out, &entry_name, &built.manifest_bytes, &built.markdown_bytes, expected_count, |z| {
        z.add_stored_bytes(MANIFEST_ENTRY, &built.manifest_bytes, now)?;
        z.add_bytes(&entry_name, &built.markdown_bytes, now)?;
        for (rel, data) in &built.assets {
            z.add_bytes(rel, data, now)?;
        }
        Ok(())
    })?;
    Ok(MdzReport {
        bytes_written: total_bytes as usize,
        bundled_assets: built.assets.len(),
        preserved_entries: 0,
        missing_assets: built.missing_assets,
    })
}

struct PreparedExport {
    manifest_bytes: Vec<u8>,
    markdown_bytes: Vec<u8>,
    assets: Vec<(String, Vec<u8>)>,
    missing_assets: Vec<String>,
}

fn prepare_export(
    doc: &Document,
    entry_name: &str,
    library_dir: Option<&Path>,
    base_dir: Option<&Path>,
    sub_pages: &[String],
    now: u64,
) -> Result<PreparedExport> {
    let mut staged = doc.clone();
    let mut collector = AssetCollector::new(library_dir, base_dir, None);
    collector.taken.insert(MANIFEST_ENTRY.to_ascii_lowercase());
    collector.taken.insert(entry_name.to_ascii_lowercase());
    let entry_dir_rel = Path::new(entry_name)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    rewrite_document_assets_from_entry(&mut staged, &mut collector, &entry_dir_rel);

    let front = doc
        .props
        .as_deref()
        .filter(|y| !crate::props::parse(y).is_empty())
        .map(|y| crate::markdown::framed_front(y, ""))
        .unwrap_or_default();

    let md_out = crate::markdown::write_file_with(
        &staged,
        &front,
        &crate::markdown::Options {
            sub_pages,
            ..Default::default()
        },
    );

    let asset_names: Vec<String> = collector.assets.iter().map(|(rel, _)| rel.clone()).collect();
    let manifest = MdzManifest {
        format: MDZ_FORMAT.into(),
        version: MDZ_VERSION,
        entry: entry_name.to_string(),
        title: display_title(&doc.title.text),
        generator: "Oh My Notes".into(),
        created_at: now,
        modified_at: now,
        assets: asset_names,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    Ok(PreparedExport {
        manifest_bytes,
        markdown_bytes: md_out.text.into_bytes(),
        assets: collector.assets,
        missing_assets: collector.missing.into_iter().collect(),
    })
}

#[cfg(not(target_family = "wasm"))]
pub struct MdzSession {
    archive_path: PathBuf,
    staging_dir: PathBuf,
    entry_name: String,
    manifest: MdzManifest,
    document: Document,
    original_markdown: String,
    original_front: String,
    preserved_entries: BTreeSet<String>,
    fingerprint: ArchiveFingerprint,
    cleanup_on_drop: bool,
}

#[cfg(not(target_family = "wasm"))]
impl MdzSession {
    pub fn open(archive_path: &Path) -> Result<Self> {
        let root = crate::vfs::temp_dir().join("oh-my-notes-mdz");
        Self::open_in(archive_path, &root)
    }

    pub fn open_in(archive_path: &Path, staging_root: &Path) -> Result<Self> {
        anyhow::ensure!(archive_path.fs_is_file(), "找不到 .mdz 文件：{}", archive_path.display());
        let fingerprint = ArchiveFingerprint::of(archive_path)?;
        let staging_dir = staging_root.join(format!("session-{}-{}", std::process::id(), uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&staging_dir)
            .with_context(|| format!("创建 .mdz 暂存目录失败：{}", staging_dir.display()))?;

        let result = (|| -> Result<Self> {
            let extracted = extract_archive_safely(archive_path, &staging_dir)?;
            let now = crate::time::now();
            let parsed_manifest = read_manifest(&staging_dir, &extracted)?;
            let entry_name = resolve_entry_name(parsed_manifest.as_ref(), &extracted)?;
            let entry_abs = join_rel(&staging_dir, &entry_name);
            let raw_md = crate::store::read_bounded(&entry_abs, MAX_MDZ_ENTRY_BYTES)
                .with_context(|| format!("读取 .mdz 主文档失败：{entry_name}"))?;
            let markdown_text = String::from_utf8(raw_md)
                .map_err(|_| anyhow::anyhow!(".mdz 主文档不是有效的 UTF-8：{entry_name}"))?;
            let stem_title = archive_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| untitled())
                .to_string();
            let title = parsed_manifest
                .as_ref()
                .map(|m| m.title.trim())
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .unwrap_or(stem_title);
            let entry_dir = entry_abs.parent().unwrap_or(&staging_dir);
            let document = crate::markdown::parse_file(&markdown_text, &title, Some(entry_dir));
            let original_front = crate::markdown::front_matter(markdown_text.trim_start_matches('\u{feff}')).0.to_string();

            let mut preserved_entries = BTreeSet::new();
            for rel in &extracted {
                if rel != &entry_name && rel != MANIFEST_ENTRY {
                    preserved_entries.insert(rel.clone());
                }
            }

            let manifest = match parsed_manifest {
                Some(mut m) => {
                    m.entry = entry_name.clone();
                    if m.title.trim().is_empty() {
                        m.title = title;
                    }
                    m
                }
                None => MdzManifest {
                    format: MDZ_FORMAT.into(),
                    version: MDZ_VERSION,
                    entry: entry_name.clone(),
                    title,
                    generator: "Oh My Notes".into(),
                    created_at: now,
                    modified_at: now,
                    assets: preserved_entries
                        .iter()
                        .filter(|p| p.starts_with("assets/"))
                        .cloned()
                        .collect(),
                },
            };

            Ok(Self {
                archive_path: archive_path.to_path_buf(),
                staging_dir: staging_dir.clone(),
                entry_name,
                manifest,
                document,
                original_markdown: markdown_text,
                original_front,
                preserved_entries,
                fingerprint,
                cleanup_on_drop: true,
            })
        })();

        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging_dir);
        }
        result
    }

    pub fn archive_path(&self) -> &Path {
        &self.archive_path
    }

    pub fn staging_dir(&self) -> &Path {
        &self.staging_dir
    }

    pub fn entry_name(&self) -> &str {
        &self.entry_name
    }

    pub fn entry_path(&self) -> PathBuf {
        join_rel(&self.staging_dir, &self.entry_name)
    }

    pub fn manifest(&self) -> &MdzManifest {
        &self.manifest
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn document_mut(&mut self) -> &mut Document {
        &mut self.document
    }

    pub fn fingerprint(&self) -> &ArchiveFingerprint {
        &self.fingerprint
    }

    pub fn register_preserved(&mut self, rel: String) {
        if rel != self.entry_name && rel != MANIFEST_ENTRY {
            self.preserved_entries.insert(rel);
        }
    }

    pub fn preserved_entries(&self) -> &BTreeSet<String> {
        &self.preserved_entries
    }

    pub fn is_externally_modified(&self) -> Result<bool> {
        if !self.archive_path.fs_exists() {
            return Ok(true);
        }
        let current = ArchiveFingerprint::of(&self.archive_path)?;
        Ok(current.sha256 != self.fingerprint.sha256)
    }

    pub fn save_atomic(&mut self, doc: &Document, library_dir: Option<&Path>) -> Result<MdzReport> {
        save_mdz_atomic(
            self,
            doc,
            &MdzSaveOptions {
                library_dir,
                base_dir: self.entry_path().parent(),
                force: false,
            },
        )
    }

    pub fn save_atomic_force(&mut self, doc: &Document, library_dir: Option<&Path>) -> Result<MdzReport> {
        save_mdz_atomic(
            self,
            doc,
            &MdzSaveOptions {
                library_dir,
                base_dir: self.entry_path().parent(),
                force: true,
            },
        )
    }

    pub fn close(mut self) -> Result<()> {
        self.cleanup_on_drop = false;
        if self.staging_dir.exists() {
            std::fs::remove_dir_all(&self.staging_dir)?;
        }
        Ok(())
    }
}

#[cfg(not(target_family = "wasm"))]
impl Drop for MdzSession {
    fn drop(&mut self) {
        if self.cleanup_on_drop && self.staging_dir.exists() {
            let _ = std::fs::remove_dir_all(&self.staging_dir);
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn open_mdz(archive_path: &Path) -> Result<MdzSession> {
    MdzSession::open(archive_path)
}

#[cfg(not(target_family = "wasm"))]
pub fn save_mdz_atomic(session: &mut MdzSession, doc: &Document, opts: &MdzSaveOptions) -> Result<MdzReport> {
    if !opts.force && session.archive_path.fs_exists() {
        let current = ArchiveFingerprint::of(&session.archive_path)?;
        if current.sha256 != session.fingerprint.sha256 {
            return Err(ExternallyModified {
                path: session.archive_path.clone(),
            }
            .into());
        }
    }

    let now = crate::time::now();
    let canonical_staging = session
        .staging_dir
        .fs_canonicalize()
        .unwrap_or_else(|_| session.staging_dir.clone());
    let entry_dir_rel = Path::new(&session.entry_name)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    let mut staged_doc = doc.clone();
    let entry_abs_dir = session.entry_path().parent().map(Path::to_path_buf);
    let base_dir = opts.base_dir.or(entry_abs_dir.as_deref());
    let mut collector = AssetCollector::new(opts.library_dir, base_dir, Some(&canonical_staging));
    collector.taken.insert(MANIFEST_ENTRY.to_ascii_lowercase());
    collector.taken.insert(session.entry_name.to_ascii_lowercase());
    collector.seed_taken(&session.preserved_entries);
    rewrite_document_assets_from_entry(&mut staged_doc, &mut collector, &entry_dir_rel);

    for (rel, bytes) in &collector.assets {
        let dest = join_rel(&session.staging_dir, rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, bytes)?;
        session.preserved_entries.insert(rel.clone());
    }

    let front = match doc.props.as_deref() {
        Some(yaml) if yaml == crate::markdown::front_yaml(&session.original_front) => session.original_front.clone(),
        Some(yaml) if !crate::props::parse(yaml).is_empty() => crate::markdown::framed_front(yaml, &session.original_front),
        _ => String::new(),
    };

    let md_out = crate::markdown::write_file_with(
        &staged_doc,
        &front,
        &crate::markdown::Options {
            original: Some(&session.original_markdown),
            ..Default::default()
        },
    );
    let md_bytes = md_out.text.as_bytes().to_vec();

    let entry_abs = session.entry_path();
    if let Some(parent) = entry_abs.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&entry_abs, &md_bytes)?;

    let mut extra_files: Vec<(String, PathBuf)> = Vec::new();
    let mut asset_list: Vec<String> = Vec::new();
    for rel in &session.preserved_entries {
        let safe = crate::zip_io::validate_safe_rel_path(rel)?;
        if safe == session.entry_name || safe == MANIFEST_ENTRY {
            continue;
        }
        let abs = join_rel(&session.staging_dir, &safe);
        if abs.fs_is_file() {
            if safe.starts_with("assets/") {
                asset_list.push(safe.clone());
            }
            extra_files.push((safe, abs));
        }
    }

    let mut manifest = session.manifest.clone();
    manifest.entry = session.entry_name.clone();
    manifest.title = display_title(&doc.title.text);
    manifest.modified_at = now;
    manifest.assets = asset_list;
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    let expected_count = 2 + extra_files.len();
    let written_bytes = write_verified_mdz(
        &session.archive_path,
        &session.entry_name,
        &manifest_bytes,
        &md_bytes,
        expected_count,
        |z| {
            z.add_stored_bytes(MANIFEST_ENTRY, &manifest_bytes, now)?;
            z.add_bytes(&session.entry_name, &md_bytes, now)?;
            for (rel, abs) in &extra_files {
                let meta = std::fs::metadata(abs).with_context(|| format!("读取暂存文件失败：{}", abs.display()))?;
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(now, |d| d.as_secs());
                z.add_file(rel, abs, meta.len(), modified)?;
            }
            Ok(())
        },
    )?;

    let new_fp = ArchiveFingerprint::of(&session.archive_path)?;
    session.fingerprint = new_fp;
    session.manifest = manifest;
    session.original_markdown = md_out.text;
    session.original_front = front;
    let mut updated_doc = staged_doc;
    if let Some(dir) = entry_abs.parent() {
        crate::markdown::resolve_images(&mut updated_doc.blocks, dir);
    }
    session.document = updated_doc;

    let bundled_assets = extra_files.iter().filter(|(r, _)| r.starts_with("assets/")).count();
    let preserved_entries = extra_files.len().saturating_sub(bundled_assets);
    Ok(MdzReport {
        bytes_written: written_bytes as usize,
        bundled_assets,
        preserved_entries,
        missing_assets: collector.missing.into_iter().collect(),
    })
}

#[cfg(not(target_family = "wasm"))]
fn write_verified_mdz(
    dest: &Path,
    entry_name: &str,
    expected_manifest: &[u8],
    expected_md: &[u8],
    expected_entries: usize,
    build: impl FnOnce(&mut crate::zip_io::ZipWriter<std::fs::File>) -> Result<()>,
) -> Result<u64> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).with_context(|| format!("创建目录失败：{}", parent.display()))?;
    }
    let tmp = dest.with_file_name(format!(".omn-mdz-{}-{}.tmp", std::process::id(), uuid::Uuid::new_v4()));
    let written = (|| -> Result<u64> {
        let file = std::fs::File::create(&tmp).with_context(|| format!("创建临时归档失败：{}", tmp.display()))?;
        let mut z = crate::zip_io::ZipWriter::new(file);
        build(&mut z)?;
        let (file, total) = z.finish()?;
        file.sync_all()?;
        drop(file);
        verify_mdz_archive(&tmp, entry_name, expected_manifest, expected_md, expected_entries)?;
        Ok(total)
    })();
    let total = match written {
        Ok(n) => n,
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
    };
    if let Err(err) = crate::zip_io::replace_file(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| format!("原子替换 .mdz 文件失败：{}", dest.display()));
    }
    Ok(total)
}

#[cfg(not(target_family = "wasm"))]
fn verify_mdz_archive(
    path: &Path,
    entry_name: &str,
    expected_manifest: &[u8],
    expected_md: &[u8],
    expected_entries: usize,
) -> Result<()> {
    let mut arc = crate::zip_io::ZipArchive::open_file(path).context("校验临时 .mdz 归档结构失败")?;
    anyhow::ensure!(
        arc.entries.len() == expected_entries,
        "校验临时 .mdz 失败：条目数量不匹配 ({} != {expected_entries})",
        arc.entries.len()
    );
    let mut saw_manifest = false;
    let mut saw_entry = false;
    for entry in arc.entries.clone() {
        let safe = crate::zip_io::validate_safe_rel_path(&entry.name)?;
        anyhow::ensure!(!entry.is_symlink, "校验临时 .mdz 失败：包含非法符号链接");
        if safe == MANIFEST_ENTRY {
            let bytes = arc.read_entry_bytes(&entry, MAX_MDZ_ENTRY_BYTES)?;
            anyhow::ensure!(bytes == expected_manifest, "校验临时 .mdz 失败：manifest.json 内容不一致");
            let _: MdzManifest = serde_json::from_slice(&bytes).context("校验临时 .mdz 失败：manifest.json 格式无效")?;
            saw_manifest = true;
        } else if safe == entry_name {
            let bytes = arc.read_entry_bytes(&entry, MAX_MDZ_ENTRY_BYTES)?;
            anyhow::ensure!(bytes == expected_md, "校验临时 .mdz 失败：主文档内容不一致");
            saw_entry = true;
        } else if !entry.is_dir {
            let mut sink = std::io::sink();
            arc.stream_entry(&entry, &mut sink, MAX_MDZ_ENTRY_BYTES)?;
        }
    }
    anyhow::ensure!(saw_manifest && saw_entry, "校验临时 .mdz 失败：缺少核心文档或清单");
    Ok(())
}

fn join_rel(base: &Path, rel: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        out.push(seg);
    }
    out
}

fn normalize_leading_dot_slash(raw: &str) -> &str {
    let mut s = raw.trim();
    while let Some(rest) = s.strip_prefix("./").or_else(|| s.strip_prefix(".\\")) {
        s = rest;
    }
    s
}

#[cfg(not(target_family = "wasm"))]
fn extract_archive_safely(archive_path: &Path, staging_dir: &Path) -> Result<Vec<String>> {
    let mut arc = crate::zip_io::ZipArchive::open_file(archive_path)?;
    anyhow::ensure!(arc.entries.len() <= MAX_MDZ_ENTRIES, ".mdz 归档包含过多文件条目");
    let canonical_root = staging_dir
        .fs_canonicalize()
        .with_context(|| format!("解析暂存目录失败：{}", staging_dir.display()))?;

    let mut seen_lower = HashSet::new();
    let mut extracted = Vec::new();
    let mut total_bytes = 0u64;

    for entry in arc.entries.clone() {
        anyhow::ensure!(!entry.is_symlink, ".mdz 归档包含不安全的符号链接：{}", entry.name);
        let entry_clean = normalize_leading_dot_slash(&entry.name);
        if entry_clean.is_empty() && entry.is_dir {
            continue;
        }
        let safe_rel = crate::zip_io::validate_safe_rel_path(entry_clean)?;
        if entry.is_dir {
            continue;
        }
        let lower = safe_rel.to_ascii_lowercase();
        anyhow::ensure!(seen_lower.insert(lower), ".mdz 归档包含重复路径：{safe_rel}");
        anyhow::ensure!(
            entry.uncompressed_size <= MAX_MDZ_ENTRY_BYTES,
            ".mdz 条目体积超出限制：{safe_rel}"
        );
        total_bytes = total_bytes
            .checked_add(entry.uncompressed_size)
            .ok_or_else(|| anyhow::anyhow!(".mdz 归档总大小溢出"))?;
        anyhow::ensure!(total_bytes <= MAX_MDZ_TOTAL_BYTES, ".mdz 归档解压总大小超出安全限制");

        let dest = join_rel(&canonical_root, &safe_rel);
        let Some(parent) = dest.parent() else {
            anyhow::bail!(".mdz 归档目标路径无效：{safe_rel}");
        };
        std::fs::create_dir_all(parent)?;
        let canonical_parent = parent.fs_canonicalize()?;
        anyhow::ensure!(
            canonical_parent.starts_with(&canonical_root),
            ".mdz 归档路径越界：{safe_rel}"
        );
        anyhow::ensure!(
            !dest.fs_symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()),
            ".mdz 解压目标不能是符号链接：{safe_rel}"
        );

        let file = std::fs::File::create(&dest).with_context(|| format!("解压条目失败：{safe_rel}"))?;
        let mut writer = std::io::BufWriter::with_capacity(64 * 1024, file);
        arc.stream_entry(&entry, &mut writer, MAX_MDZ_ENTRY_BYTES)?;
        std::io::Write::flush(&mut writer)?;
        extracted.push(safe_rel);
    }

    Ok(extracted)
}

#[cfg(not(target_family = "wasm"))]
fn read_manifest(staging_dir: &Path, extracted: &[String]) -> Result<Option<MdzManifest>> {
    if !extracted.iter().any(|p| p == MANIFEST_ENTRY) {
        return Ok(None);
    }
    let bytes = crate::store::read_bounded(&staging_dir.join(MANIFEST_ENTRY), 1024 * 1024)?;
    let manifest: MdzManifest = serde_json::from_slice(&bytes).context("解析 .mdz 清单 manifest.json 失败")?;
    Ok(Some(manifest))
}

fn resolve_entry_name(manifest: Option<&MdzManifest>, extracted: &[String]) -> Result<String> {
    if let Some(m) = manifest
        && !m.entry.trim().is_empty()
    {
        let safe = crate::zip_io::validate_safe_rel_path(normalize_leading_dot_slash(&m.entry))?;
        if extracted.iter().any(|p| p == &safe) {
            return Ok(safe);
        }
    }
    for preferred in [DEFAULT_ENTRY, "document.md"] {
        if let Some(found) = extracted.iter().find(|p| p.eq_ignore_ascii_case(preferred)) {
            return Ok(found.clone());
        }
    }
    let mut root_mds: Vec<&String> = extracted
        .iter()
        .filter(|p| !p.contains('/') && p.to_ascii_lowercase().ends_with(".md"))
        .collect();
    root_mds.sort();
    if let Some(first) = root_mds.first() {
        return Ok((*first).clone());
    }
    let mut any_mds: Vec<&String> = extracted
        .iter()
        .filter(|p| p.to_ascii_lowercase().ends_with(".md"))
        .collect();
    any_mds.sort();
    if let Some(first) = any_mds.first() {
        return Ok((*first).clone());
    }
    anyhow::bail!(".mdz 归档中未找到 Markdown 主文档")
}

struct AssetCollector<'a> {
    library_dir: Option<&'a Path>,
    base_dir: Option<&'a Path>,
    staging_root: Option<&'a Path>,
    taken: BTreeSet<String>,
    by_canonical: BTreeMap<PathBuf, String>,
    assets: Vec<(String, Vec<u8>)>,
    missing: BTreeSet<String>,
}

impl<'a> AssetCollector<'a> {
    fn new(library_dir: Option<&'a Path>, base_dir: Option<&'a Path>, staging_root: Option<&'a Path>) -> Self {
        Self {
            library_dir,
            base_dir,
            staging_root,
            taken: BTreeSet::new(),
            by_canonical: BTreeMap::new(),
            assets: Vec::new(),
            missing: BTreeSet::new(),
        }
    }

    fn seed_taken(&mut self, existing: &BTreeSet<String>) {
        for p in existing {
            self.taken.insert(p.to_ascii_lowercase());
        }
    }

    fn bundle(&mut self, raw_src: &str, require_exists: bool) -> Option<String> {
        let src = raw_src.trim();
        if src.is_empty()
            || src.starts_with("data:")
            || src.starts_with('#')
            || src.starts_with("mailto:")
            || src.starts_with("ohmynote-wiki:")
            || (src.contains("://") && !src.starts_with("file://"))
        {
            return None;
        }
        let Some(found) = locate_local_file(src, self.library_dir, self.base_dir)
            .or_else(|| self.staging_root.and_then(|sr| locate_local_file(src, Some(sr), self.base_dir)))
        else {
            if require_exists {
                self.missing.insert(src.to_string());
            }
            return None;
        };
        let canonical = found.fs_canonicalize().unwrap_or(found);
        if let Some(root) = self.staging_root
            && let Ok(rel) = canonical.strip_prefix(root)
        {
            let norm = rel.to_string_lossy().replace('\\', "/");
            if let Ok(safe) = crate::zip_io::validate_safe_rel_path(&norm) {
                return Some(safe);
            }
        }
        if let Some(existing) = self.by_canonical.get(&canonical) {
            return Some(existing.clone());
        }
        let Ok(bytes) = crate::store::read_bounded(&canonical, MAX_MDZ_ENTRY_BYTES) else {
            if require_exists {
                self.missing.insert(src.to_string());
            }
            return None;
        };
        let leaf = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .map(sanitize_asset_leaf)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "asset.bin".into());
        let rel = self.alloc_asset_path(&leaf);
        self.by_canonical.insert(canonical, rel.clone());
        self.assets.push((rel.clone(), bytes));
        Some(rel)
    }

    fn alloc_asset_path(&mut self, leaf: &str) -> String {
        let (stem, ext) = leaf
            .rsplit_once('.')
            .filter(|(s, _)| !s.is_empty())
            .map_or((leaf, String::new()), |(s, e)| (s, format!(".{e}")));
        let mut candidate = format!("assets/{leaf}");
        let mut n = 2usize;
        while self.taken.contains(&candidate.to_ascii_lowercase()) {
            candidate = format!("assets/{stem} ({n}){ext}");
            n += 1;
        }
        self.taken.insert(candidate.to_ascii_lowercase());
        candidate
    }
}

fn sanitize_asset_leaf(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() { "asset".into() } else { trimmed.to_string() }
}

fn relative_from_entry(asset_rel: &str, entry_dir_rel: &str) -> String {
    if entry_dir_rel.is_empty() {
        return asset_rel.to_string();
    }
    let depth = entry_dir_rel.split('/').filter(|s| !s.is_empty()).count();
    let mut out = String::new();
    for _ in 0..depth {
        out.push_str("../");
    }
    out.push_str(asset_rel);
    out
}

fn rewrite_document_assets_from_entry(doc: &mut Document, collector: &mut AssetCollector<'_>, entry_dir_rel: &str) {
    doc.map_sources(|src| collector.bundle(src, true).map(|rel| relative_from_entry(&rel, entry_dir_rel)));
    doc.map_links(&mut |url| {
        if url.starts_with('#')
            || url.contains("://")
            || url.starts_with("mailto:")
            || url.starts_with("ohmynote-wiki:")
            || Path::new(url).is_absolute()
        {
            return None;
        }
        let (path_part, frag) = match url.split_once('#') {
            Some((p, f)) => (p, Some(f)),
            None => (url, None),
        };
        if path_part.is_empty() {
            return None;
        }
        let rel = collector.bundle(path_part, false)?;
        let out = relative_from_entry(&rel, entry_dir_rel);
        Some(match frag {
            Some(f) => format!("{out}#{f}"),
            None => out,
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_io::{ZipArchive, pack_bytes};

    fn tiny_png(tag: u8) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x10\x00\x00\x00\x10\x08\x06\x00\x00\x00".to_vec();
        v.push(tag);
        v
    }

    #[test]
    fn mdz_export_open_edit_atomic_save_roundtrip_preserves_extra_entries() {
        let dir = crate::vfs::TestDir::new("omn-mdz-roundtrip");
        let assets_dir = dir.join(".assets");
        std::fs::create_dir_all(&assets_dir).unwrap();
        let img1 = assets_dir.join("hero image.png");
        let img2 = assets_dir.join("added.png");
        let pdf = assets_dir.join("spec.pdf");
        std::fs::write(&img1, tiny_png(1)).unwrap();
        std::fs::write(&img2, tiny_png(2)).unwrap();
        std::fs::write(&pdf, b"%PDF-1.7 sample").unwrap();

        let mut link_rt = RichText::plain("See ");
        link_rt.push("Spec PDF", Marks { link: Some(".assets/spec.pdf".into()), ..Default::default() });

        let doc = Document {
            title: RichText::plain("Project Handbook"),
            icon: None,
            cover: None,
            blocks: vec![
                Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("Overview")),
                Block::new(BlockKind::Text, link_rt),
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: ".assets/hero image.png".into(),
                        width: None,
                        height: None,
                        caption: Some("Hero".into()),
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
            ],
            props: Some("tags:\n  - handbook\n".into()),
            comments: vec![],
        };

        let mdz_path = dir.join("handbook.mdz");
        let rep = export_mdz(
            &doc,
            &mdz_path,
            &MdzExportOptions {
                library_dir: Some(&dir),
                base_dir: Some(&dir),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rep.bundled_assets, 2);
        assert!(rep.missing_assets.is_empty());
        assert!(is_mdz_path(&mdz_path));

        let extra_mdz = dir.join("handbook-with-extra.mdz");
        {
            let mut orig = ZipArchive::open_file(&mdz_path).unwrap();
            let now = crate::time::now();
            crate::zip_io::write_atomic(&extra_mdz, ".test-", ".tmp", |z| {
                for e in orig.entries.clone() {
                    let b = orig.read_entry_bytes(&e, MAX_MDZ_ENTRY_BYTES)?;
                    z.add_bytes(&e.name, &b, now)?;
                }
                z.add_bytes("extra/custom.txt", b"keep-me-untouched", now)?;
                Ok(())
            })
            .unwrap();
        }

        let staging_root = dir.join("staging");
        let mut session = MdzSession::open_in(&extra_mdz, &staging_root).unwrap();
        assert_eq!(session.manifest().title, "Project Handbook");
        assert_eq!(session.entry_name(), "index.md");
        assert!(!session.is_externally_modified().unwrap());
        assert!(session.preserved_entries().contains("extra/custom.txt"));

        let mut edited = session.document().clone();
        edited.blocks.push(Block::text("Added paragraph in-place."));
        edited.blocks.push(Block::new(
            BlockKind::Image {
                src_kind: "src".into(),
                src: img2.to_string_lossy().into_owned(),
                width: None,
                height: None,
                caption: Some("Added".into()),
                crop: None,
                share: None,
            },
            RichText::default(),
        ));

        let save_rep = session.save_atomic(&edited, Some(&dir)).unwrap();
        assert_eq!(save_rep.bundled_assets, 3);
        assert_eq!(save_rep.preserved_entries, 1);
        assert!(!session.is_externally_modified().unwrap());

        let mut arc = ZipArchive::open_file(&extra_mdz).unwrap();
        let entry_names: Vec<String> = arc.entries.iter().map(|e| e.name.clone()).collect();
        assert!(entry_names.contains(&"manifest.json".into()));
        assert!(entry_names.contains(&"index.md".into()));
        assert!(entry_names.contains(&"assets/hero image.png".into()));
        assert!(entry_names.contains(&"assets/added.png".into()));
        assert!(entry_names.contains(&"assets/spec.pdf".into()));
        assert!(entry_names.contains(&"extra/custom.txt".into()));

        let extra_entry = arc.entries.iter().find(|e| e.name == "extra/custom.txt").unwrap().clone();
        assert_eq!(arc.read_entry_bytes(&extra_entry, 1024).unwrap(), b"keep-me-untouched");

        let staging_path = session.staging_dir().to_path_buf();
        session.close().unwrap();
        assert!(!staging_path.exists());

        let reopened = MdzSession::open_in(&extra_mdz, &staging_root).unwrap();
        assert!(reopened.document().plain_text().contains("Added paragraph in-place."));
        assert_eq!(reopened.document().tags(), vec!["handbook".to_string()]);
    }

    #[test]
    fn mdz_detects_external_modification_and_refuses_silent_overwrite() {
        let dir = crate::vfs::TestDir::new("omn-mdz-extmod");
        let doc = Document {
            title: RichText::plain("Watch"),
            blocks: vec![Block::text("v1")],
            ..Default::default()
        };
        let mdz_path = dir.join("watch.mdz");
        export_mdz(&doc, &mdz_path, &MdzExportOptions::default()).unwrap();

        let mut session = MdzSession::open_in(&mdz_path, &dir.join("stage")).unwrap();
        assert!(!session.is_externally_modified().unwrap());

        let external_doc = Document {
            title: RichText::plain("Watch"),
            blocks: vec![Block::text("external edit v2")],
            ..Default::default()
        };
        export_mdz(&external_doc, &mdz_path, &MdzExportOptions::default()).unwrap();

        assert!(session.is_externally_modified().unwrap());

        let mut local_edit = session.document().clone();
        local_edit.blocks.push(Block::text("local edit"));
        let err = session.save_atomic(&local_edit, None).unwrap_err();
        assert!(err.downcast_ref::<ExternallyModified>().is_some(), "expected ExternallyModified, got: {err:#}");

        let still_external = MdzSession::open_in(&mdz_path, &dir.join("stage2")).unwrap();
        assert!(still_external.document().plain_text().contains("external edit v2"));
        assert!(!still_external.document().plain_text().contains("local edit"));

        session.save_atomic_force(&local_edit, None).unwrap();
        assert!(!session.is_externally_modified().unwrap());
        let forced = MdzSession::open_in(&mdz_path, &dir.join("stage3")).unwrap();
        assert!(forced.document().plain_text().contains("local edit"));
    }

    #[test]
    fn mdz_blocks_zip_slip_traversal_absolute_paths_and_case_collisions() {
        let dir = crate::vfs::TestDir::new("omn-mdz-security");
        let now = crate::time::now();
        for (idx, bad_name) in [
            "../escape.md",
            "assets/../../outside.txt",
            "/etc/passwd",
            "\\windows\\system.ini",
            "C:/evil.txt",
            "assets/\0null.png",
        ]
        .into_iter()
        .enumerate()
        {
            let raw = pack_bytes(|z| {
                z.add_bytes("index.md", b"# Safe\n", now)?;
                z.add_bytes(bad_name, b"evil", now)
            })
            .unwrap();
            let p = dir.join(format!("evil-{idx}.mdz"));
            std::fs::write(&p, raw).unwrap();
            let err = MdzSession::open_in(&p, &dir.join(format!("stage-{idx}")));
            assert!(err.is_err(), "zip-slip path must be rejected: {bad_name:?}");
            assert!(!dir.join("escape.md").exists());
            assert!(!dir.join("outside.txt").exists());
        }

        let dup_raw = pack_bytes(|z| {
            z.add_bytes("index.md", b"# Dup\n", now)?;
            z.add_bytes("assets/Pic.png", b"a", now)?;
            z.add_bytes("assets/pic.png", b"b", now)
        })
        .unwrap();
        let dup_path = dir.join("dup.mdz");
        std::fs::write(&dup_path, dup_raw).unwrap();
        assert!(MdzSession::open_in(&dup_path, &dir.join("stage-dup")).is_err());
    }

    #[test]
    fn mdz_opens_third_party_archive_without_manifest_using_document_md() {
        let dir = crate::vfs::TestDir::new("omn-mdz-nomanifest");
        let now = crate::time::now();
        let raw = pack_bytes(|z| {
            z.add_bytes("document.md", b"# External\n\n![Pic](assets/p.png)\n", now)?;
            z.add_bytes("assets/p.png", &tiny_png(7), now)
        })
        .unwrap();
        let p = dir.join("External Book.mdz");
        std::fs::write(&p, raw).unwrap();

        let session = MdzSession::open_in(&p, &dir.join("stage")).unwrap();
        assert_eq!(session.entry_name(), "document.md");
        assert_eq!(session.manifest().title, "External Book");
        assert!(session.staging_dir().join("assets/p.png").is_file());
        assert!(session.document().plain_text().contains("External"));
    }

    #[test]
    fn mdz_rejects_symlinks_corrupted_crc_and_deduplicates_colliding_asset_names() {
        let dir = crate::vfs::TestDir::new("omn-mdz-edge");
        let d1 = dir.join("one");
        let d2 = dir.join("two");
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        std::fs::write(d1.join("photo.png"), tiny_png(11)).unwrap();
        std::fs::write(d2.join("photo.png"), tiny_png(22)).unwrap();
        std::fs::write(d1.join("manual.pdf"), b"%PDF-1.4 body").unwrap();

        let doc = Document {
            title: RichText::plain("Collisions"),
            blocks: vec![
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: d1.join("photo.png").to_string_lossy().into_owned(),
                        width: None,
                        height: None,
                        caption: None,
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: d2.join("photo.png").to_string_lossy().into_owned(),
                        width: None,
                        height: None,
                        caption: None,
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
                Block::new(
                    BlockKind::File(FileBlock {
                        src_kind: "path".into(),
                        src: d1.join("manual.pdf").to_string_lossy().into_owned(),
                        name: "manual.pdf".into(),
                        view: FileView::Card,
                    }),
                    RichText::default(),
                ),
            ],
            ..Default::default()
        };
        let mdz_path = dir.join("collide.mdz");
        let rep = export_mdz(
            &doc,
            &mdz_path,
            &MdzExportOptions { base_dir: Some(dir.path()), ..Default::default() },
        )
        .unwrap();
        assert_eq!(rep.bundled_assets, 3);
        let mut arc = ZipArchive::open_file(&mdz_path).unwrap();
        let p1 = arc.entries.iter().find(|e| e.name == "assets/photo.png").unwrap().clone();
        let p2 = arc.entries.iter().find(|e| e.name == "assets/photo (2).png").unwrap().clone();
        let pdf = arc.entries.iter().find(|e| e.name == "assets/manual.pdf").unwrap().clone();
        assert_eq!(arc.read_entry_bytes(&p1, 1024).unwrap(), tiny_png(11));
        assert_eq!(arc.read_entry_bytes(&p2, 1024).unwrap(), tiny_png(22));
        assert_eq!(arc.read_entry_bytes(&pdf, 1024).unwrap(), b"%PDF-1.4 body");

        let mut corrupt = std::fs::read(&mdz_path).unwrap();
        let corrupt_off = (pdf.local_header_offset + 30 + pdf.name.len() as u64 + 2) as usize;
        corrupt[corrupt_off] ^= 0xFF;
        let corrupt_path = dir.join("corrupt.mdz");
        std::fs::write(&corrupt_path, &corrupt).unwrap();
        let corrupt_stage = dir.join("corrupt-stage");
        assert!(MdzSession::open_in(&corrupt_path, &corrupt_stage).is_err());
        let remaining: Vec<_> = std::fs::read_dir(&corrupt_stage)
            .map(|rd| rd.flatten().collect())
            .unwrap_or_default();
        assert!(remaining.is_empty(), "failed open must clean up staging directory");

        let now = crate::time::now();
        let mut sym_zip = pack_bytes(|z| {
            z.add_bytes("index.md", b"# Hi\n", now)?;
            z.add_stored_bytes("assets/link", b"/etc/passwd", now)
        })
        .unwrap();
        let cd_pos = sym_zip
            .windows(4)
            .enumerate()
            .filter_map(|(i, w)| (w == [0x50, 0x4b, 0x01, 0x02]).then_some(i))
            .nth(1)
            .unwrap();
        let sym_attrs = (0o12_0777u32 << 16).to_le_bytes();
        sym_zip[cd_pos + 38..cd_pos + 42].copy_from_slice(&sym_attrs);
        let sym_path = dir.join("symlink.mdz");
        std::fs::write(&sym_path, &sym_zip).unwrap();
        assert!(MdzSession::open_in(&sym_path, &dir.join("sym-stage")).is_err());
    }

    #[test]
    fn mdz_custom_entry_name_rejects_manifest_collision_and_resolves_nested_assets() {
        let dir = crate::vfs::TestDir::new("omn-mdz-custom-entry");
        let pic = dir.join("diagram.png");
        let colliding = dir.join("note.md");
        std::fs::write(&pic, tiny_png(9)).unwrap();
        std::fs::write(&colliding, b"attachment body").unwrap();

        let doc = Document {
            title: RichText::plain("Nested Entry"),
            blocks: vec![
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: pic.to_string_lossy().into_owned(),
                        width: None,
                        height: None,
                        caption: Some("Diag".into()),
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
                Block::new(
                    BlockKind::File(FileBlock {
                        src_kind: "path".into(),
                        src: colliding.to_string_lossy().into_owned(),
                        name: "note.md".into(),
                        view: FileView::Card,
                    }),
                    RichText::default(),
                ),
            ],
            ..Default::default()
        };

        for bad in ["manifest.json", "MANIFEST.JSON"] {
            let bad_opts = MdzExportOptions { entry_name: Some(bad), ..Default::default() };
            assert!(export_mdz_bytes(&doc, &bad_opts).is_err(), "must reject {bad}");
            assert!(export_mdz(&doc, &dir.join("bad.mdz"), &bad_opts).is_err(), "must reject {bad}");
        }

        let nested_path = dir.join("nested.mdz");
        let rep = export_mdz(
            &doc,
            &nested_path,
            &MdzExportOptions {
                base_dir: Some(dir.path()),
                entry_name: Some("docs/index.md"),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rep.bundled_assets, 2);

        let mut arc = ZipArchive::open_file(&nested_path).unwrap();
        let entry = arc.entries.iter().find(|e| e.name == "docs/index.md").unwrap().clone();
        let md = String::from_utf8(arc.read_entry_bytes(&entry, 1024 * 1024).unwrap()).unwrap();
        assert!(md.contains("../assets/diagram.png"), "{md}");
        assert!(md.contains("../assets/note.md"), "{md}");

        let mut sess = MdzSession::open_in(&nested_path, &dir.join("stage")).unwrap();
        assert_eq!(sess.entry_name(), "docs/index.md");
        let resolved_src = sess.document().blocks.iter().find_map(|b| match &b.kind {
            BlockKind::Image { src, .. } => Some(src.clone()),
            _ => None,
        }).unwrap();
        assert!(Path::new(&resolved_src).is_file(), "nested entry image must resolve to staging file: {resolved_src}");

        let mut edited = sess.document().clone();
        edited.blocks.push(Block::text("Edited under docs/index.md"));
        let save_rep = sess.save_atomic(&edited, None).unwrap();
        assert!(save_rep.missing_assets.is_empty(), "nested entry relative assets must not be flagged missing: {:?}", save_rep.missing_assets);

        let reopened = MdzSession::open_in(&nested_path, &dir.join("stage2")).unwrap();
        assert_eq!(reopened.entry_name(), "docs/index.md");
        assert!(reopened.document().plain_text().contains("Edited under docs/index.md"));

        let collide_path = dir.join("assets-entry.mdz");
        export_mdz(
            &doc,
            &collide_path,
            &MdzExportOptions {
                base_dir: Some(dir.path()),
                entry_name: Some("assets/note.md"),
                ..Default::default()
            },
        )
        .unwrap();
        let collide_arc = ZipArchive::open_file(&collide_path).unwrap();
        let names: Vec<String> = collide_arc.entries.iter().map(|e| e.name.clone()).collect();
        assert!(names.contains(&"assets/note.md".into()));
        assert!(names.contains(&"assets/note (2).md".into()));
    }

    #[test]
    fn mdz_handles_dot_slash_entry_and_register_preserved() {
        let dir = crate::vfs::TestDir::new("fdl-mdz-dot-slash");
        let arc_path = dir.join("dotslash.mdz");
        let mut zw = crate::zip_io::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zw.add_bytes("./index.md", b"# DotSlash\n\nBody\n", 0).unwrap();
        zw.add_bytes("./assets/pic.png", b"\x89PNG\r\n\x1a\nfake", 0).unwrap();
        let (buf, _) = zw.finish().unwrap();
        std::fs::write(&arc_path, buf.into_inner()).unwrap();

        let mut sess = MdzSession::open_in(&arc_path, &dir.join("stage")).unwrap();
        assert_eq!(sess.entry_name(), "index.md");
        assert!(sess.document().plain_text().contains("Body"));

        let extra_path = sess.staging_dir().join("assets").join("extra.png");
        std::fs::create_dir_all(extra_path.parent().unwrap()).unwrap();
        std::fs::write(&extra_path, b"\x89PNG\r\n\x1a\nextra").unwrap();
        sess.register_preserved("assets/extra.png".into());
        let doc = sess.document().clone();
        sess.save_atomic(&doc, None).unwrap();

        let saved_arc = ZipArchive::open_file(&arc_path).unwrap();
        assert!(saved_arc.entries.iter().any(|e| e.name == "assets/extra.png"));
    }
}
