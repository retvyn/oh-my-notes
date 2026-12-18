use crate::store::{FormatCheck, INTERNAL, Store};
use crate::vfs::PathExt as _;
use std::collections::VecDeque;
use std::fmt;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

const INSPECT_LIMIT: usize = 2_000;
const INSPECT_DEPTH: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Empty,
    ExistingLibrary { notes: usize, format: u32 },
    ExistingNotes { notes: usize, obsidian: bool },
    OtherFiles { entries: usize, big: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchMode {
    DirectOpen,
    Move,
    Copy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultTarget {
    pub path: PathBuf,
    pub name: String,
    pub kind: TargetKind,
    pub can_migrate: bool,
    pub nested: bool,
    pub source_has_notes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VaultError {
    SameDirectory,
    NotDirectory,
    TooBroad,
    SystemFolder,
    NotWritable { denied: bool, detail: String },
    NewerFormat,
    CorruptFormat(String),
    NestedMigration,
    TargetNotEmpty,
    Io(String),
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VaultError::SameDirectory => write!(f, "当前已在使用这个目录"),
            VaultError::NotDirectory => write!(f, "所选路径不是可用的文件夹"),
            VaultError::TooBroad => write!(f, "请选择专门存放笔记的子文件夹，不要选择磁盘根目录、主目录、桌面或下载目录"),
            VaultError::SystemFolder => write!(f, "不能使用系统文件夹作为笔记文件夹"),
            VaultError::NotWritable { detail, .. } => write!(f, "目标文件夹不可写入：{detail}"),
            VaultError::NewerFormat => write!(f, "这个文档库由更新版本的 Oh My Notes 创建，请升级后再打开"),
            VaultError::CorruptFormat(e) => write!(f, "文档库格式文件 format.json 已损坏：{e}"),
            VaultError::NestedMigration => write!(f, "不能把笔记文件夹迁移到原目录内部或包含原目录的上级目录"),
            VaultError::TargetNotEmpty => write!(f, "迁移或复制只能选择空文件夹"),
            VaultError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for VaultError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveReport {
    pub cross_device: bool,
    pub leftover_source: bool,
    pub renewed_library_id: Option<String>,
    pub entries_moved: usize,
}

pub fn canonical(p: &Path) -> PathBuf {
    crate::top_folders::plain(p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf()))
}

pub fn is_nested_either_way(a: &Path, b: &Path) -> bool {
    let (ca, cb) = (canonical(a), canonical(b));
    ca.starts_with(&cb) || cb.starts_with(&ca)
}

fn disk_root(dir: &Path) -> bool {
    dir.has_root() && dir.parent().is_none()
}

pub(crate) fn windows_system_roots(get: impl Fn(&str) -> Option<String>) -> (PathBuf, [PathBuf; 4]) {
    let env_or = |k: &str, fallback: &str| {
        get(k).filter(|v| !v.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback))
    };
    let win = get("SystemRoot")
        .filter(|v| !v.trim().is_empty())
        .or_else(|| get("WINDIR").filter(|v| !v.trim().is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let pf = env_or("ProgramFiles", r"C:\Program Files");
    let pf86 = env_or("ProgramFiles(x86)", r"C:\Program Files (x86)");
    let pd = env_or("ProgramData", r"C:\ProgramData");
    (win.clone(), [win, pf, pf86, pd])
}

fn system_folder(dir: &Path) -> bool {
    if cfg!(windows) {
        let (win_root, dirs) = windows_system_roots(|k| std::env::var(k).ok());
        if dirs.iter().any(|s| dir == canonical(s)) || dir.starts_with(canonical(&win_root)) {
            return true;
        }
    } else {
        let system = ["/System", "/Library", "/Applications", "/usr", "/bin", "/sbin", "/etc", "/var", "/private", "/opt", "/dev", "/proc", "/sys", "/boot", "/tmp"];
        if system.iter().any(|s| dir == canonical(Path::new(s))) { return true; }
        if cfg!(target_os = "macos") && dir.starts_with(canonical(Path::new("/System"))) { return true; }
    }
    dirs::home_dir().is_some_and(|h| [h.join("Library"), h.join("AppData")].iter().any(|l| dir == canonical(l)))
}

fn check_broad_with(dir: &Path, home: Option<&Path>, desktop: Option<&Path>, downloads: Option<&Path>) -> Option<VaultError> {
    if disk_root(dir) { return Some(VaultError::TooBroad); }
    let canon = canonical(dir);
    if disk_root(&canon) { return Some(VaultError::TooBroad); }
    if home.is_some_and(|h| canonical(h) == canon) { return Some(VaultError::TooBroad); }
    if desktop.is_some_and(|d| canonical(d) == canon) { return Some(VaultError::TooBroad); }
    if downloads.is_some_and(|d| canonical(d) == canon) { return Some(VaultError::TooBroad); }
    if system_folder(&canon) { return Some(VaultError::SystemFolder); }
    None
}

pub fn is_broad_or_system(dir: &Path) -> Option<VaultError> {
    let (home, desktop, downloads) = (dirs::home_dir(), dirs::desktop_dir(), dirs::download_dir());
    check_broad_with(dir, home.as_deref(), desktop.as_deref(), downloads.as_deref())
}

fn is_protected_source(dir: &Path) -> bool {
    let canon = canonical(dir);
    if is_broad_or_system(&canon).is_some() { return true; }
    let special = [dirs::document_dir(), dirs::picture_dir(), dirs::audio_dir(), dirs::video_dir(), dirs::public_dir()];
    special.into_iter().flatten().any(|d| canonical(&d) == canon)
}

fn is_os_junk(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini" | ".localized")
}

fn is_transient_internal(name: &str) -> bool {
    name.ends_with(".lock") || name.ends_with(".tmp")
}

fn dir_is_effectively_empty(dir: &Path) -> io::Result<bool> {
    for entry in crate::vfs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_os_junk(&name) { return Ok(false); }
    }
    Ok(true)
}

fn dir_has_user_content(dir: &Path) -> bool {
    dir.fs_is_dir() && !dir_is_effectively_empty(dir).unwrap_or(true)
}

pub fn probe_writable(dir: &Path) -> std::result::Result<(), VaultError> {
    let probe = dir.join(format!(".omn-write-probe-{}.tmp", uuid::Uuid::new_v4().simple()));
    let res = crate::writers::unrecorded(|| {
        let f = crate::vfs::OpenOptions::new().write(true).create_new(true).open(&probe)?;
        drop(f);
        let _ = crate::vfs::remove_file(&probe);
        Ok::<(), io::Error>(())
    });
    res.map_err(|e| VaultError::NotWritable {
        denied: matches!(e.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem),
        detail: e.to_string(),
    })
}

fn check_format(dir: &Path) -> std::result::Result<Option<u32>, VaultError> {
    match Store::check_format_at(dir) {
        FormatCheck::Missing => Ok(None),
        FormatCheck::Valid(fmt) => Ok(Some(fmt)),
        FormatCheck::Newer => Err(VaultError::NewerFormat),
        FormatCheck::Corrupt(e) => Err(VaultError::CorruptFormat(e)),
        FormatCheck::Io(e) => Err(VaultError::Io(e)),
    }
}

fn classify_dir(dir: &Path, format: Option<u32>) -> std::result::Result<TargetKind, VaultError> {
    let mut top_non_junk = 0usize;
    let mut obsidian = false;
    let mut entries = 0usize;
    let mut notes = 0usize;
    let mut big = false;
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::from([(dir.to_path_buf(), 0)]);
    while let Some((cur, depth)) = queue.pop_front() {
        let rd = match crate::vfs::read_dir(&cur) {
            Ok(rd) => rd,
            Err(e) if depth == 0 => return Err(VaultError::Io(e.to_string())),
            Err(_) => continue,
        };
        let parent_name = cur.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut items = vec![];
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            items.push((item.path(), name, item.file_type().ok()));
        }
        let beside: Vec<String> = items.iter().map(|(_, n, _)| n.clone()).collect();
        for (path, name, ft) in items {
            if is_os_junk(&name) { continue; }
            if depth == 0 { top_non_junk += 1; }
            let is_dir = ft.as_ref().map(|t| t.is_dir()).unwrap_or_else(|| path.fs_is_dir());
            let is_symlink = ft.as_ref().is_some_and(|t| t.is_symlink());
            if name == ".obsidian" && is_dir { obsidian = true; continue; }
            if name == INTERNAL || name == crate::store::ASSETS { continue; }
            entries += 1;
            if entries >= INSPECT_LIMIT { big = true; break; }
            if is_dir && !is_symlink {
                if depth < INSPECT_DEPTH && !crate::shown::skips_dir(&name, &parent_name, &beside) {
                    queue.push_back((path, depth + 1));
                }
            } else if !is_dir && let Some((kind, md)) = crate::shown::kind_of_name(&name) && crate::shown::ours(&path, kind, md) {
                notes += 1;
            }
        }
        if big { break; }
    }
    if let Some(fmt) = format {
        return Ok(TargetKind::ExistingLibrary { notes, format: fmt });
    }
    if top_non_junk == 0 {
        return Ok(TargetKind::Empty);
    }
    if notes > 0 || obsidian {
        return Ok(TargetKind::ExistingNotes { notes, obsidian });
    }
    Ok(TargetKind::OtherFiles { entries, big })
}

pub fn inspect_target(current: Option<&Path>, target: &Path) -> std::result::Result<VaultTarget, VaultError> {
    if !target.fs_is_dir() { return Err(VaultError::NotDirectory); }
    if let Some(err) = is_broad_or_system(target) { return Err(err); }
    let path = canonical(target);
    if current.is_some_and(|c| canonical(c) == path) { return Err(VaultError::SameDirectory); }
    let format = check_format(&path)?;
    probe_writable(&path)?;
    let kind = classify_dir(&path, format)?;
    let nested = current.is_some_and(|c| is_nested_either_way(c, &path));
    let source_has_notes = current.is_some_and(dir_has_user_content);
    let can_migrate = matches!(kind, TargetKind::Empty) && !nested && current.is_some();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
    Ok(VaultTarget { path, name, kind, can_migrate, nested, source_has_notes })
}

#[cfg(test)]
thread_local! {
    static FORCE_CROSS_DEVICE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_RENAME_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static RENAME_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn is_cross_device(e: &io::Error) -> bool {
    e.kind() == ErrorKind::CrossesDevices
        || (cfg!(unix) && e.raw_os_error() == Some(18))
        || (cfg!(windows) && e.raw_os_error() == Some(17))
}

fn is_transient_win(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32))
}

fn rename_once(from: &Path, to: &Path, inject: bool) -> io::Result<()> {
    #[cfg(test)]
    if inject {
        if FORCE_CROSS_DEVICE.with(|f| f.get()) {
            let code = if cfg!(windows) { 17 } else { 18 };
            return Err(io::Error::from_raw_os_error(code));
        }
        let n = RENAME_CALLS.with(|c| { let v = c.get(); c.set(v + 1); v });
        if FAIL_RENAME_AT.with(|f| f.get()) == Some(n) {
            return Err(io::Error::new(ErrorKind::PermissionDenied, "injected rename failure"));
        }
    }
    #[cfg(not(test))]
    let _ = inject;
    crate::vfs::rename(from, to)
}

fn rename_with_retry(from: &Path, to: &Path, inject: bool) -> io::Result<()> {
    let mut attempt = 0u32;
    loop {
        match rename_once(from, to, inject) {
            Ok(()) => return Ok(()),
            Err(e) if is_transient_win(&e) && attempt < 8 => {
                attempt += 1;
                #[cfg(not(target_family = "wasm"))]
                std::thread::sleep(std::time::Duration::from_millis(30 * u64::from(attempt)));
            }
            Err(e) => return Err(e),
        }
    }
}

fn remove_created(paths: &[PathBuf]) {
    for p in paths.iter().rev() {
        let Ok(meta) = crate::vfs::symlink_metadata(p) else { continue };
        if meta.file_type().is_dir() { let _ = crate::vfs::remove_dir_all(p); } else { let _ = crate::vfs::remove_file(p); }
    }
}

fn copy_entry(src: &Path, dst: &Path, in_internal: bool, verified: &mut Vec<(PathBuf, u64)>) -> io::Result<()> {
    let meta = crate::vfs::symlink_metadata(src)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        #[cfg(unix)]
        {
            let link = std::fs::read_link(src)?;
            std::os::unix::fs::symlink(link, dst)?;
        }
        #[cfg(not(unix))]
        {
            if let Ok(target_meta) = crate::vfs::metadata(src) && target_meta.is_file() {
                let n = crate::vfs::copy(src, dst)?;
                verified.push((dst.to_path_buf(), n));
            }
        }
        return Ok(());
    }
    if ft.is_dir() {
        crate::vfs::create_dir_all(dst)?;
        let mut children: Vec<(PathBuf, String)> = vec![];
        for e in crate::vfs::read_dir(src)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            if is_os_junk(&name) || (in_internal && is_transient_internal(&name)) { continue; }
            children.push((e.path(), name));
        }
        children.sort_by(|a, b| a.1.cmp(&b.1));
        for (child, name) in children {
            let child_internal = in_internal || name == INTERNAL;
            copy_entry(&child, &dst.join(&name), child_internal, verified)?;
        }
        return Ok(());
    }
    let expected = meta.len();
    crate::vfs::copy(src, dst)?;
    verified.push((dst.to_path_buf(), expected));
    Ok(())
}

fn verify_copied(files: &[(PathBuf, u64)]) -> io::Result<()> {
    for (p, expected) in files {
        let m = crate::vfs::metadata(p)?;
        if m.len() != *expected {
            return Err(io::Error::other(format!("copied file size mismatch for {}", p.display())));
        }
    }
    Ok(())
}

fn copy_top_entries(entries: &[(PathBuf, String)], to: &Path) -> io::Result<Vec<PathBuf>> {
    let mut created = vec![];
    let mut verified = vec![];
    for (src, name) in entries {
        let dst = to.join(name);
        created.push(dst.clone());
        let in_internal = name == INTERNAL;
        if let Err(e) = copy_entry(src, &dst, in_internal, &mut verified) {
            remove_created(&created);
            return Err(e);
        }
    }
    if let Err(e) = verify_copied(&verified) {
        remove_created(&created);
        return Err(e);
    }
    Ok(created)
}

fn collect_top_entries(dir: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let mut out = vec![];
    for e in crate::vfs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if is_os_junk(&name) { continue; }
        out.push((e.path(), name));
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(out)
}

fn tidy_empty_source(dir: &Path) -> bool {
    if is_protected_source(dir) { return true; }
    let Ok(rd) = crate::vfs::read_dir(dir) else { return true };
    let mut non_junk = false;
    let mut junk = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if is_os_junk(&name) { junk.push(e.path()); } else { non_junk = true; }
    }
    if non_junk { return true; }
    for j in junk { let _ = crate::vfs::remove_file(j); }
    crate::vfs::remove_dir(dir).is_err()
}

pub fn migrate_vault(from: Option<&Path>, to: &Path, mode: SwitchMode) -> std::result::Result<MoveReport, VaultError> {
    if !to.fs_is_dir() { return Err(VaultError::NotDirectory); }
    if let Some(err) = is_broad_or_system(to) { return Err(err); }
    let to_canon = canonical(to);
    if mode == SwitchMode::DirectOpen {
        if from.is_some_and(|f| canonical(f) == to_canon) { return Err(VaultError::SameDirectory); }
        let _ = check_format(&to_canon)?;
        probe_writable(&to_canon)?;
        return Ok(MoveReport::default());
    }
    let from = from.ok_or(VaultError::NotDirectory)?;
    if !from.fs_is_dir() { return Err(VaultError::NotDirectory); }
    let from_canon = canonical(from);
    if from_canon == to_canon { return Err(VaultError::SameDirectory); }
    if is_nested_either_way(&from_canon, &to_canon) { return Err(VaultError::NestedMigration); }
    if !dir_is_effectively_empty(&to_canon).map_err(|e| VaultError::Io(e.to_string()))? { return Err(VaultError::TargetNotEmpty); }
    let _ = check_format(&from_canon)?;
    probe_writable(&to_canon)?;
    if mode == SwitchMode::Move {
        probe_writable(&from_canon)?;
    }
    crate::writers::flush(&from_canon);
    if mode == SwitchMode::Move {
        crate::objects::close(&from_canon);
    }
    crate::objects::settle(&from_canon);
    crate::table::sqlite::checkpoint_wal_dir(&from_canon);
    let entries = collect_top_entries(&from_canon).map_err(|e| VaultError::Io(e.to_string()))?;
    let count = entries.len();
    crate::writers::unrecorded(|| match mode {
        SwitchMode::DirectOpen => Ok(MoveReport::default()),
        SwitchMode::Copy => {
            let created = copy_top_entries(&entries, &to_canon).map_err(|e| VaultError::Io(e.to_string()))?;
            let renewed = if to_canon.join(INTERNAL).join("format.json").fs_is_file() {
                match Store::renew_library_id_at(&to_canon) {
                    Ok(id) => Some(id),
                    Err(e) => {
                        remove_created(&created);
                        return Err(VaultError::Io(e.to_string()));
                    }
                }
            } else { None };
            Ok(MoveReport { cross_device: false, leftover_source: true, renewed_library_id: renewed, entries_moved: count })
        }
        SwitchMode::Move => {
            let mut moved: Vec<(PathBuf, PathBuf)> = vec![];
            let mut cross_device = false;
            for (src, name) in &entries {
                let dst = to_canon.join(name);
                match rename_with_retry(src, &dst, true) {
                    Ok(()) => moved.push((src.clone(), dst)),
                    Err(e) if is_cross_device(&e) => {
                        for (orig, placed) in moved.iter().rev() { let _ = rename_with_retry(placed, orig, false); }
                        cross_device = true;
                        break;
                    }
                    Err(e) => {
                        for (orig, placed) in moved.iter().rev() { let _ = rename_with_retry(placed, orig, false); }
                        return Err(VaultError::Io(e.to_string()));
                    }
                }
            }
            let mut leftover = false;
            if cross_device {
                let _created = copy_top_entries(&entries, &to_canon).map_err(|e| VaultError::Io(e.to_string()))?;
                for (src, _) in &entries {
                    let rm = match crate::vfs::symlink_metadata(src) {
                        Ok(m) if m.file_type().is_dir() => crate::vfs::remove_dir_all(src),
                        Ok(_) => crate::vfs::remove_file(src),
                        Err(_) => Ok(()),
                    };
                    if rm.is_err() { leftover = true; }
                }
            }
            leftover |= tidy_empty_source(&from_canon);
            Ok(MoveReport { cross_device, leftover_source: leftover, renewed_library_id: None, entries_moved: count })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Document, RichText};

    fn dir(name: &str) -> crate::vfs::TestDir {
        let d = crate::vfs::TestDir::new(&format!("omn-vault-{name}"));
        crate::vfs::create_dir_all(&d).unwrap();
        d.canonical()
    }

    fn doc(title: &str) -> Document { Document { title: RichText::plain(title), ..Default::default() } }

    fn make_library(name: &str, notes: &[&str]) -> (crate::vfs::TestDir, String) {
        let d = dir(name);
        let mut s = Store::open_top_folder(&d).unwrap();
        for t in notes { s.create_from(&doc(t)).unwrap(); }
        let lib_id = s.library_id();
        s.list();
        drop(s);
        (d, lib_id)
    }

    struct FaultReset;
    impl Drop for FaultReset {
        fn drop(&mut self) {
            FORCE_CROSS_DEVICE.with(|f| f.set(false));
            FAIL_RENAME_AT.with(|f| f.set(None));
            RENAME_CALLS.with(|c| c.set(0));
        }
    }

    #[test]
    fn inspect_classifies_empty_existing_library_obsidian_and_other_dirs() {
        let (cur, _) = make_library("cur", &["Alpha"]);
        let empty = dir("empty");
        crate::vfs::write(empty.join(".DS_Store"), b"junk").unwrap();
        let t = inspect_target(Some(&cur), &empty).unwrap();
        assert_eq!(t.kind, TargetKind::Empty);
        assert!(t.can_migrate && !t.nested && t.source_has_notes);

        let (existing_lib, _) = make_library("existing-lib", &["One", "Two"]);
        let t = inspect_target(Some(&cur), &existing_lib).unwrap();
        assert_eq!(t.kind, TargetKind::ExistingLibrary { notes: 2, format: crate::store::FORMAT });
        assert!(!t.can_migrate);

        let obsidian = dir("obsidian");
        crate::vfs::create_dir_all(obsidian.join(".obsidian")).unwrap();
        crate::vfs::create_dir_all(obsidian.join("sub")).unwrap();
        crate::vfs::write(obsidian.join("welcome.md"), "# Welcome\n").unwrap();
        crate::vfs::write(obsidian.join("sub/second.md"), "# Second\n").unwrap();
        let t = inspect_target(Some(&cur), &obsidian).unwrap();
        assert_eq!(t.kind, TargetKind::ExistingNotes { notes: 2, obsidian: true });
        assert!(!t.can_migrate);

        let plain_md = dir("plain-md");
        crate::vfs::write(plain_md.join("notes.md"), "# Hi\n").unwrap();
        let t = inspect_target(Some(&cur), &plain_md).unwrap();
        assert_eq!(t.kind, TargetKind::ExistingNotes { notes: 1, obsidian: false });

        let other = dir("other");
        crate::vfs::write(other.join("photo.bin"), b"1234").unwrap();
        let t = inspect_target(Some(&cur), &other).unwrap();
        assert_eq!(t.kind, TargetKind::OtherFiles { entries: 1, big: false });
        assert!(!t.can_migrate);
    }

    #[test]
    fn inspect_rejects_same_not_dir_broad_system_and_corrupt_or_newer_format() {
        let (cur, _) = make_library("reject-cur", &["A"]);
        assert_eq!(inspect_target(Some(&cur), &cur), Err(VaultError::SameDirectory));
        assert_eq!(inspect_target(Some(&cur), &cur.join(".")), Err(VaultError::SameDirectory));
        assert_eq!(inspect_target(Some(&cur), &cur.join("missing")), Err(VaultError::NotDirectory));
        let file = cur.join("file.txt");
        crate::vfs::write(&file, b"hi").unwrap();
        assert_eq!(inspect_target(Some(&cur), &file), Err(VaultError::NotDirectory));

        let root = if cfg!(windows) { PathBuf::from(r"C:\") } else { PathBuf::from("/") };
        assert_eq!(inspect_target(Some(&cur), &root), Err(VaultError::TooBroad));
        if let Some(h) = dirs::home_dir() {
            assert_eq!(inspect_target(Some(&cur), &h), Err(VaultError::TooBroad));
        }
        let fake_home = dir("fake-home");
        let fake_desktop = fake_home.join("Desktop");
        let fake_downloads = fake_home.join("Downloads");
        crate::vfs::create_dir_all(&fake_desktop).unwrap();
        crate::vfs::create_dir_all(&fake_downloads).unwrap();
        assert_eq!(check_broad_with(&fake_home, Some(&fake_home), Some(&fake_desktop), Some(&fake_downloads)), Some(VaultError::TooBroad));
        assert_eq!(check_broad_with(&fake_desktop, Some(&fake_home), Some(&fake_desktop), Some(&fake_downloads)), Some(VaultError::TooBroad));
        assert_eq!(check_broad_with(&fake_downloads, Some(&fake_home), Some(&fake_desktop), Some(&fake_downloads)), Some(VaultError::TooBroad));
        if cfg!(unix) {
            for s in ["/usr", "/etc", "/System"] {
                if Path::new(s).fs_is_dir() { assert_eq!(inspect_target(Some(&cur), Path::new(s)), Err(VaultError::SystemFolder), "{s}"); }
            }
        }

        let corrupt = dir("corrupt");
        crate::vfs::create_dir_all(corrupt.join(INTERNAL)).unwrap();
        crate::vfs::write(corrupt.join(INTERNAL).join("format.json"), b"{bad-json").unwrap();
        assert!(matches!(inspect_target(Some(&cur), &corrupt), Err(VaultError::CorruptFormat(_))));

        let newer = dir("newer");
        crate::vfs::create_dir_all(newer.join(INTERNAL)).unwrap();
        crate::vfs::write(newer.join(INTERNAL).join("format.json"), format!(r#"{{"format":{},"id":999}}"#, crate::store::FORMAT + 5)).unwrap();
        assert_eq!(inspect_target(Some(&cur), &newer), Err(VaultError::NewerFormat));
    }

    #[cfg(unix)]
    #[test]
    fn inspect_rejects_non_writable_directory() {
        use std::os::unix::fs::PermissionsExt;
        let ro = dir("readonly");
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        struct Restore(PathBuf);
        impl Drop for Restore { fn drop(&mut self) { let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755)); } }
        let _restore = Restore(ro.to_path_buf());
        if probe_writable(&ro).is_err() {
            assert!(matches!(inspect_target(None, &ro), Err(VaultError::NotWritable { denied: true, .. })));
            assert!(matches!(migrate_vault(None, &ro, SwitchMode::DirectOpen), Err(VaultError::NotWritable { denied: true, .. })));
        }
    }

    #[test]
    fn inspect_and_migrate_block_nested_ancestor_and_descendant() {
        let outer = dir("nest-outer");
        let inner = outer.join("sub").join("inner");
        crate::vfs::create_dir_all(&inner).unwrap();
        let mut s = Store::open_top_folder(&outer).unwrap();
        s.create_from(&doc("Root")).unwrap();
        drop(s);
        let t_in = inspect_target(Some(&outer), &inner).unwrap();
        assert!(t_in.nested && !t_in.can_migrate);
        assert_eq!(migrate_vault(Some(&outer), &inner, SwitchMode::Move), Err(VaultError::NestedMigration));
        assert_eq!(migrate_vault(Some(&outer), &inner, SwitchMode::Copy), Err(VaultError::NestedMigration));
        let t_out = inspect_target(Some(&inner), &outer).unwrap();
        assert!(t_out.nested && !t_out.can_migrate);
        assert_eq!(migrate_vault(Some(&inner), &outer, SwitchMode::Move), Err(VaultError::NestedMigration));
    }

    #[test]
    fn direct_open_touches_zero_files() {
        let obsidian = dir("direct-obs");
        crate::vfs::create_dir_all(obsidian.join(".obsidian")).unwrap();
        crate::vfs::write(obsidian.join("note.md"), "# Untouched\n").unwrap();
        let rep = migrate_vault(None, &obsidian, SwitchMode::DirectOpen).unwrap();
        assert_eq!(rep, MoveReport::default());
        assert!(!obsidian.join(INTERNAL).fs_exists());
        assert_eq!(crate::vfs::read_to_string(obsidian.join("note.md")).unwrap(), "# Untouched\n");
    }

    #[test]
    fn copy_vault_copies_contents_and_renews_library_id() {
        let (src, old_id) = make_library("copy-src", &["Note A", "Note B"]);
        crate::vfs::create_dir_all(src.join("Folder")).unwrap();
        crate::vfs::write(src.join("Folder/sub.md"), "# Sub\n").unwrap();
        crate::vfs::create_dir_all(src.join(crate::store::ASSETS)).unwrap();
        crate::vfs::write(src.join(crate::store::ASSETS).join("pic.png"), b"png-bytes").unwrap();
        let dst = dir("copy-dst");
        let rep = migrate_vault(Some(&src), &dst, SwitchMode::Copy).unwrap();
        assert!(!rep.cross_device && rep.leftover_source && rep.entries_moved >= 4);
        let new_id = rep.renewed_library_id.expect("renewed library_id");
        assert_ne!(new_id, old_id);
        assert_eq!(Store::open_top_folder(&src).unwrap().library_id(), old_id);
        assert_eq!(Store::open_top_folder(&dst).unwrap().library_id(), new_id);
        assert_eq!(crate::vfs::read_to_string(dst.join("Folder/sub.md")).unwrap(), "# Sub\n");
        assert_eq!(crate::vfs::read(dst.join(crate::store::ASSETS).join("pic.png")).unwrap(), b"png-bytes");
        assert_eq!(migrate_vault(Some(&src), &dst, SwitchMode::Copy), Err(VaultError::TargetNotEmpty));
    }

    #[test]
    fn move_vault_same_volume_moves_all_and_removes_empty_source() {
        let root = dir("move-wrap");
        let src = root.join("src");
        let dst = root.join("dst");
        crate::vfs::create_dir_all(&src).unwrap();
        crate::vfs::create_dir_all(&dst).unwrap();
        let mut s = Store::open_top_folder(&src).unwrap();
        s.create_from(&doc("Moved Note")).unwrap();
        let lib_id = s.library_id();
        s.list();
        drop(s);
        crate::vfs::write(src.join("plain.md"), "# Plain\n").unwrap();
        let rep = migrate_vault(Some(&src), &dst, SwitchMode::Move).unwrap();
        assert!(!rep.cross_device && !rep.leftover_source && rep.renewed_library_id.is_none());
        assert!(!src.fs_exists(), "empty source dir tidied up");
        assert_eq!(crate::vfs::read_to_string(dst.join("plain.md")).unwrap(), "# Plain\n");
        let mut s2 = Store::open_top_folder(&dst).unwrap();
        assert_eq!(s2.library_id(), lib_id);
        assert!(s2.list().iter().any(|e| e.title == "Moved Note"));
    }

    #[test]
    fn move_vault_rolls_back_on_midway_failure() {
        let _reset = FaultReset;
        let (src, lib_id) = make_library("rollback-src", &["First", "Second"]);
        crate::vfs::write(src.join("a.md"), "# A\n").unwrap();
        crate::vfs::write(src.join("z.md"), "# Z\n").unwrap();
        let dst = dir("rollback-dst");
        FAIL_RENAME_AT.with(|f| f.set(Some(2)));
        RENAME_CALLS.with(|c| c.set(0));
        let err = migrate_vault(Some(&src), &dst, SwitchMode::Move).unwrap_err();
        assert!(matches!(err, VaultError::Io(_)));
        assert!(dir_is_effectively_empty(&dst).unwrap(), "destination cleaned after rollback");
        assert!(src.join("a.md").fs_is_file() && src.join("z.md").fs_is_file());
        assert_eq!(Store::open_top_folder(&src).unwrap().library_id(), lib_id);
    }

    #[test]
    fn move_vault_falls_back_to_copy_verify_cleanup_on_cross_device() {
        let _reset = FaultReset;
        let root = dir("xdev-wrap");
        let src = root.join("src");
        let dst = root.join("dst");
        crate::vfs::create_dir_all(&src).unwrap();
        crate::vfs::create_dir_all(&dst).unwrap();
        let mut s = Store::open_top_folder(&src).unwrap();
        s.create_from(&doc("Cross Disk")).unwrap();
        let lib_id = s.library_id();
        s.list();
        drop(s);
        crate::vfs::write(src.join("extra.md"), "# Extra\n").unwrap();
        FORCE_CROSS_DEVICE.with(|f| f.set(true));
        let rep = migrate_vault(Some(&src), &dst, SwitchMode::Move).unwrap();
        assert!(rep.cross_device && !rep.leftover_source);
        assert!(!src.fs_exists());
        assert_eq!(crate::vfs::read_to_string(dst.join("extra.md")).unwrap(), "# Extra\n");
        let mut s2 = Store::open_top_folder(&dst).unwrap();
        assert_eq!(s2.library_id(), lib_id);
        assert!(s2.list().iter().any(|e| e.title == "Cross Disk"));
    }

    #[test]
    fn copy_vault_checkpoints_wal_sqlite_before_copying() {
        let (src, _) = make_library("copy-wal-src", &["Note"]);
        let db = src.join("table.sqlite");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE rows (v TEXT); INSERT INTO rows VALUES ('wal-row');").unwrap();
        let dst = dir("copy-wal-dst");
        migrate_vault(Some(&src), &dst, SwitchMode::Copy).unwrap();
        drop(conn);
        let _ = std::fs::remove_file(dst.join("table.sqlite-wal"));
        let _ = std::fs::remove_file(dst.join("table.sqlite-shm"));
        let dst_conn = rusqlite::Connection::open(dst.join("table.sqlite")).unwrap();
        let val: String = dst_conn.query_row("SELECT v FROM rows", [], |r| r.get(0)).unwrap();
        assert_eq!(val, "wal-row");
    }

    #[test]
    fn windows_system_roots_respects_env_and_falls_back() {
        let (w_def, all_def) = windows_system_roots(|_| None);
        assert_eq!(w_def, PathBuf::from(r"C:\Windows"));
        assert_eq!(all_def[1], PathBuf::from(r"C:\Program Files"));
        assert_eq!(all_def[2], PathBuf::from(r"C:\Program Files (x86)"));
        assert_eq!(all_def[3], PathBuf::from(r"C:\ProgramData"));

        let (w_env, all_env) = windows_system_roots(|k| match k {
            "SystemRoot" => Some(r"D:\WinNT".into()),
            "ProgramFiles" => Some(r"E:\Apps".into()),
            "ProgramFiles(x86)" => Some(r"E:\Apps32".into()),
            "ProgramData" => Some(r"D:\Data".into()),
            _ => None,
        });
        assert_eq!(w_env, PathBuf::from(r"D:\WinNT"));
        assert_eq!(all_env, [PathBuf::from(r"D:\WinNT"), PathBuf::from(r"E:\Apps"), PathBuf::from(r"E:\Apps32"), PathBuf::from(r"D:\Data")]);
    }
}
