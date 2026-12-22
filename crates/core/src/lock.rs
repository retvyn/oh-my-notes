use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
const UF_IMMUTABLE: u32 = 0x2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockedBy {
    Own,
    Folder(String),
    Top,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedError {
    pub title: String,
    pub by: LockedBy,
    pub folder: String,
}

pub type Locked = LockedError;

impl LockedError {
    pub fn from_anyhow(err: &anyhow::Error) -> Option<&LockedError> {
        err.chain().find_map(|e| e.downcast_ref::<LockedError>())
    }
}

impl std::fmt::Display for LockedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.by {
            LockedBy::Own => write!(f, "「{}」已锁定，解锁后才能修改", self.title),
            LockedBy::Top if self.title == self.folder => write!(f, "「{}」已锁定，解锁后才能修改", self.title),
            LockedBy::Folder(_) | LockedBy::Top => {
                write!(f, "「{}」所在的文件夹「{}」已锁定，解锁后才能修改", self.title, self.folder)
            }
        }
    }
}

impl std::error::Error for LockedError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockItem {
    pub id: String,
    pub title: String,
    pub rel: String,
    pub parent: Option<String>,
    pub is_folder: bool,
    pub is_local: bool,
    pub locked: bool,
}

impl LockItem {
    pub fn document(id: impl Into<String>, title: impl Into<String>, rel: impl Into<String>, parent: Option<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            rel: normalize_rel(&rel.into()),
            parent,
            is_folder: false,
            is_local: false,
            locked: false,
        }
    }

    pub fn folder(id: impl Into<String>, name: impl Into<String>, rel: impl Into<String>, parent: Option<String>) -> Self {
        Self {
            id: id.into(),
            title: name.into(),
            rel: normalize_rel(&rel.into()),
            parent,
            is_folder: true,
            is_local: false,
            locked: false,
        }
    }

    pub fn local_file(id: impl Into<String>, title: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            rel: path.into(),
            parent: None,
            is_folder: false,
            is_local: true,
            locked: false,
        }
    }
}

fn normalize_rel(rel: &str) -> String {
    rel.replace('\\', "/").trim_matches('/').to_string()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockChange {
    pub affected_ids: Vec<String>,
    pub marked_changed: bool,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReconcileOutcome {
    pub metadata_updates: Vec<(String, bool)>,
    pub flags_updated: Vec<(String, bool)>,
    pub marked_changed: bool,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LockState {
    pub top_name: String,
    pub top_locked: bool,
    pub items: BTreeMap<String, LockItem>,
    pub marked: BTreeSet<String>,
}

impl LockState {
    pub fn new(top_name: impl Into<String>) -> Self {
        Self {
            top_name: top_name.into(),
            top_locked: false,
            items: BTreeMap::new(),
            marked: BTreeSet::new(),
        }
    }

    pub fn upsert_item(&mut self, mut item: LockItem) {
        if !item.is_local {
            item.rel = normalize_rel(&item.rel);
        }
        self.items.insert(item.id.clone(), item);
    }

    pub fn remove_item(&mut self, id: &str) -> Option<LockItem> {
        self.marked.remove(id);
        self.items.remove(id)
    }

    pub fn top_locked(&self) -> bool {
        self.top_locked
    }

    pub fn lock_of(&self, id: &str) -> Option<LockedBy> {
        let item = self.items.get(id)?;
        if item.is_local {
            return None;
        }
        if item.locked {
            return Some(LockedBy::Own);
        }
        self.held_by(id)
    }

    pub fn held_by(&self, id: &str) -> Option<LockedBy> {
        let item = self.items.get(id).filter(|m| !m.is_local)?;
        let mut seen = HashSet::new();
        seen.insert(id);
        let mut cur = item.parent.as_deref();
        while let Some(key) = cur {
            if !seen.insert(key) {
                break;
            }
            let Some(folder) = self.items.get(key) else {
                break;
            };
            if folder.locked {
                return Some(LockedBy::Folder(key.to_string()));
            }
            cur = folder.parent.as_deref();
        }
        self.top_locked.then_some(LockedBy::Top)
    }

    pub fn is_locked(&self, id: &str) -> bool {
        self.lock_of(id).is_some()
    }

    pub fn locked_error(&self, id: &str, by: LockedBy) -> LockedError {
        let folder = match &by {
            LockedBy::Folder(fid) => self.items.get(fid).map(|m| m.title.clone()).unwrap_or_default(),
            LockedBy::Top => self.top_name.clone(),
            LockedBy::Own => String::new(),
        };
        let title = if id.is_empty() {
            self.top_name.clone()
        } else {
            self.items.get(id).map(|m| m.title.clone()).unwrap_or_else(|| id.to_string())
        };
        LockedError { title, by, folder }
    }

    pub fn ensure_unlocked(&self, id: &str) -> Result<()> {
        match self.lock_of(id) {
            Some(by) => Err(self.locked_error(id, by).into()),
            None => Ok(()),
        }
    }

    pub fn ensure_open_folder(&self, parent: Option<&str>) -> Result<()> {
        match parent {
            Some(p) => self.ensure_unlocked(p),
            None if self.top_locked => Err(self.locked_error("", LockedBy::Top).into()),
            None => Ok(()),
        }
    }

    pub fn ensure_none_locked_in(&self, folder_id: &str) -> Result<()> {
        let Some(folder) = self.items.get(folder_id).filter(|m| m.is_folder && !m.is_local) else {
            return Ok(());
        };
        for (k, item) in &self.items {
            if k == folder_id || item.is_local || !item.locked {
                continue;
            }
            if self.is_descendant_of(k, folder_id, &folder.rel) {
                return Err(self.locked_error(k, LockedBy::Own).into());
            }
        }
        Ok(())
    }

    pub fn ensure_can_move(&self, id: &str, new_parent: Option<&str>) -> Result<()> {
        self.ensure_unlocked(id)?;
        let old_parent = self.items.get(id).and_then(|m| m.parent.as_deref());
        self.ensure_open_folder(old_parent)?;
        self.ensure_open_folder(new_parent)?;
        Ok(())
    }

    pub fn ensure_can_delete(&self, id: &str) -> Result<()> {
        self.ensure_unlocked(id)?;
        let parent = self.items.get(id).and_then(|m| m.parent.as_deref());
        self.ensure_open_folder(parent)?;
        self.ensure_none_locked_in(id)?;
        Ok(())
    }

    pub fn ids_under(&self, id: &str) -> Vec<String> {
        let Some(item) = self.items.get(id) else {
            return vec![];
        };
        if item.is_local {
            return vec![];
        }
        if !item.is_folder {
            return vec![id.to_string()];
        }
        self.items
            .iter()
            .filter(|(k, x)| !x.is_folder && !x.is_local && self.is_descendant_of(k, id, &item.rel))
            .map(|(k, _)| k.clone())
            .collect()
    }

    pub fn all_doc_ids(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|(_, m)| !m.is_folder && !m.is_local)
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn is_descendant_of(&self, id: &str, folder_id: &str, folder_rel: &str) -> bool {
        let Some(item) = self.items.get(id) else {
            return false;
        };
        if !folder_rel.is_empty() && !item.rel.is_empty() {
            let prefix = format!("{folder_rel}/");
            if item.rel.starts_with(&prefix) {
                return true;
            }
        }
        let mut seen = HashSet::new();
        seen.insert(id);
        let mut cur = item.parent.as_deref();
        while let Some(key) = cur {
            if key == folder_id {
                return true;
            }
            if !seen.insert(key) {
                break;
            }
            cur = self.items.get(key).and_then(|m| m.parent.as_deref());
        }
        false
    }

    pub fn set_locked(&mut self, id: &str, on: bool, resolve_path: impl Fn(&str) -> Option<PathBuf>) -> Result<LockChange> {
        let item = self.items.get(id).ok_or_else(|| anyhow::anyhow!("文档或文件夹不存在"))?;
        anyhow::ensure!(!item.is_local, "单独打开的文件不能锁定");
        if !on
            && let Some(by) = self.held_by(id)
        {
            return Err(self.locked_error(id, by).into());
        }
        if item.locked == on {
            return Ok(LockChange::default());
        }
        if let Some(m) = self.items.get_mut(id) {
            m.locked = on;
        }
        let ids = self.ids_under(id);
        Ok(self.apply_os_marks(&ids, resolve_path))
    }

    pub fn set_top_locked(&mut self, on: bool, resolve_path: impl Fn(&str) -> Option<PathBuf>) -> Result<LockChange> {
        if self.top_locked == on {
            return Ok(LockChange::default());
        }
        self.top_locked = on;
        let ids = self.all_doc_ids();
        Ok(self.apply_os_marks(&ids, resolve_path))
    }

    fn apply_os_marks(&mut self, ids: &[String], resolve_path: impl Fn(&str) -> Option<PathBuf>) -> LockChange {
        let was = self.marked.clone();
        let mut warnings = Vec::new();
        let mut affected = Vec::new();
        for id in ids {
            let want = self.lock_of(id).is_some();
            let Some(path) = resolve_path(id) else {
                continue;
            };
            if crate::vfs::is_dataless(&path) {
                continue;
            }
            match set_lock_flag(&path, want) {
                Ok(()) => {
                    if want {
                        self.marked.insert(id.clone());
                    } else {
                        self.marked.remove(id);
                    }
                    affected.push(id.clone());
                }
                Err(e) if path.exists() => {
                    warnings.push(format!("未能{}文件的系统锁定标记：{e}", if want { "设置" } else { "取消" }));
                }
                Err(_) => {}
            }
        }
        let marked_changed = self.marked != was;
        LockChange { affected_ids: affected, marked_changed, warnings }
    }

    pub fn reconcile_os_flags(
        &mut self,
        seen: &[(String, bool)],
        resolve_path: impl Fn(&str) -> Option<PathBuf>,
        can_write_meta: bool,
    ) -> ReconcileOutcome {
        if !seen.iter().any(|(_, m)| *m)
            && !self.top_locked
            && !self.items.values().any(|m| m.locked)
            && self.marked.is_empty()
        {
            return ReconcileOutcome::default();
        }
        let was = self.marked.clone();
        let mut next_marked = was.clone();
        let mut relock: Vec<(String, bool)> = Vec::new();
        let mut flags_updated: Vec<(String, bool)> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();

        for (id, has) in seen {
            let (has, base) = (*has, next_marked.contains(id));
            let Some(item) = self.items.get(id) else {
                continue;
            };
            if item.is_local || item.is_folder {
                continue;
            }
            let own = item.locked;
            let held = self.held_by(id).is_some();
            let want = if has == base {
                own || held
            } else if has {
                if !own && !held {
                    relock.push((id.clone(), true));
                }
                true
            } else if held {
                true
            } else {
                if own {
                    relock.push((id.clone(), false));
                }
                false
            };

            let Some(path) = resolve_path(id) else {
                continue;
            };
            if want && !has && crate::vfs::is_dataless(&path) {
                continue;
            }
            if want != has {
                if let Err(e) = set_lock_flag(&path, want) {
                    warnings.push(format!("未能{}文件的系统锁定标记：{e}", if want { "设置" } else { "取消" }));
                    continue;
                }
                flags_updated.push((id.clone(), want));
            }
            if want {
                next_marked.insert(id.clone());
            } else {
                next_marked.remove(id);
            }
        }

        next_marked.retain(|id| self.items.contains_key(id));

        if !relock.is_empty() {
            if can_write_meta {
                for (id, on) in &relock {
                    if let Some(m) = self.items.get_mut(id) {
                        m.locked = *on;
                    }
                }
            } else {
                for (id, _) in &relock {
                    if was.contains(id) {
                        next_marked.insert(id.clone());
                    } else {
                        next_marked.remove(id);
                    }
                }
                relock.clear();
            }
        }

        let marked_changed = next_marked != was;
        self.marked = next_marked;
        ReconcileOutcome {
            metadata_updates: relock,
            flags_updated,
            marked_changed,
            warnings,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn lock_flag_of(m: &std::fs::Metadata) -> bool {
    if !m.is_file() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        m.st_flags() & UF_IMMUTABLE != 0
    }
    #[cfg(windows)]
    {
        m.permissions().readonly()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o222 == 0
    }
}

#[cfg(target_family = "wasm")]
pub fn lock_flag_of(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(not(target_family = "wasm"))]
pub fn lock_flag(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| lock_flag_of(&m))
}

#[cfg(target_family = "wasm")]
pub fn lock_flag(_: &Path) -> bool {
    false
}

#[cfg(not(target_family = "wasm"))]
pub fn set_lock_flag(path: &Path, on: bool) -> io::Result<()> {
    let m = std::fs::symlink_metadata(path)?;
    if !m.is_file() || lock_flag_of(&m) == on {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let flags = if on {
            m.st_flags() | UF_IMMUTABLE
        } else {
            m.st_flags() & !UF_IMMUTABLE
        };
        if unsafe { libc::chflags(c.as_ptr(), flags) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
    #[cfg(windows)]
    {
        let mut p = m.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        p.set_readonly(on);
        std::fs::set_permissions(path, p)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = m.permissions().mode();
        let next = if on { mode & !0o222 } else { mode | 0o200 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(next))
    }
}

#[cfg(target_family = "wasm")]
pub fn set_lock_flag(_: &Path, _: bool) -> io::Result<()> {
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
pub fn unmark_under(dir: &Path) -> bool {
    let mut any = false;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let p = entry.path();
        if ft.is_dir() {
            any |= unmark_under(&p);
        } else if ft.is_file() && lock_flag(&p) {
            any |= set_lock_flag(&p, false).is_ok();
        }
    }
    any
}

#[cfg(target_family = "wasm")]
pub fn unmark_under(_: &Path) -> bool {
    false
}

pub struct TempUnlockGuard {
    path: PathBuf,
    was_locked: bool,
    active: bool,
}

impl TempUnlockGuard {
    pub fn acquire(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let was_locked = lock_flag(&path);
        if was_locked {
            set_lock_flag(&path, false)?;
        }
        Ok(Self {
            path,
            was_locked,
            active: was_locked,
        })
    }

    pub fn was_locked(&self) -> bool {
        self.was_locked
    }

    pub fn disarm(&mut self) {
        self.active = false;
    }

    pub fn redirect(&mut self, new_path: impl Into<PathBuf>) {
        self.path = new_path.into();
    }

    pub fn restore_now(mut self) -> io::Result<()> {
        if self.active && self.was_locked {
            self.active = false;
            set_lock_flag(&self.path, true)?;
        }
        Ok(())
    }
}

impl Drop for TempUnlockGuard {
    fn drop(&mut self) {
        if self.active && self.was_locked {
            let _ = set_lock_flag(&self.path, true);
        }
    }
}

pub fn write_preserving_lock(path: &Path, contents: &[u8]) -> io::Result<()> {
    let guard = TempUnlockGuard::acquire(path)?;
    std::fs::write(path, contents)?;
    guard.restore_now()
}

fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    for wait in [5, 10, 20, 40, 80, 160, 320, 400] {
        match std::fs::rename(from, to) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(wait));
            }
            r => return r,
        }
    }
    std::fs::rename(from, to)
}

pub fn write_atomic_preserving_lock(path: &Path, bytes: &[u8]) -> Result<()> {
    let guard = TempUnlockGuard::acquire(path)
        .with_context(|| format!("lifting OS lock flag on {}", path.display()))?;
    let mut tmp_os = path.as_os_str().to_owned();
    tmp_os.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let tmp = PathBuf::from(tmp_os);
    let write_res = (|| -> Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .with_context(|| format!("creating temp file {}", tmp.display()))?;
        f.write_all(bytes)?;
        crate::vfs::sync_all(&f)?;
        drop(f);
        rename_with_retry(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
        #[cfg(unix)]
        if let Some(parent) = path.parent()
            && let Ok(dir) = std::fs::File::open(parent)
        {
            let _ = crate::vfs::sync_all(&dir);
        }
        Ok(())
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_res?;
    guard
        .restore_now()
        .with_context(|| format!("restoring OS lock flag on {}", path.display()))?;
    Ok(())
}

pub fn rename_preserving_lock(from: &Path, to: &Path) -> io::Result<()> {
    let mut from_guard = TempUnlockGuard::acquire(from)?;
    let mut to_guard = TempUnlockGuard::acquire(to)?;
    rename_with_retry(from, to)?;
    to_guard.disarm();
    from_guard.redirect(to);
    from_guard.restore_now()
}

pub fn remove_file_preserving_lock(path: &Path) -> io::Result<()> {
    let mut guard = TempUnlockGuard::acquire(path)?;
    std::fs::remove_file(path)?;
    guard.disarm();
    Ok(())
}

pub fn remove_dir_all_unmarking(path: &Path) -> io::Result<()> {
    if let Err(e) = std::fs::remove_dir_all(path) {
        if !unmark_under(path) {
            return Err(e);
        }
        std::fs::remove_dir_all(path)?;
    }
    Ok(())
}

pub const INTEGRATION_HOOKS: &str = "\
Wave 2 Integration Hooks for F1 (Document/Folder Lock):
1. crates/core/src/meta.rs:
   - Add \"locked\" to KNOWN slice so Meta.locked syncs across devices and _root.locked persists for top-level folders.
2. crates/core/src/store.rs:
   - Add `#[serde(default, skip_serializing_if = \"std::ops::Not::not\")] pub locked: bool` to `Meta` and `Attached`.
   - Add `#[serde(default, skip_serializing_if = \"BTreeSet::is_empty\")] marked: BTreeSet<String>` to `Local`.
   - Expose `Store::lock_of`, `held_by`, `is_locked`, `top_locked`, `set_locked`, `set_top_locked`, `ensure_unlocked`, `ensure_open_folder`, `ensure_none_locked_in` delegating to `crate::lock`.
   - Guard mutating Store methods (`save`, `save_editor`, `rename`, `delete`, `set_parent`, `move_in_tree`, `convert`, `create_from_in`, `create_folder`, `create_child`, `rewrite_text`) with `ensure_unlocked` / `ensure_open_folder` / `ensure_none_locked_in`.
   - Call `LockState::reconcile_os_flags` during `Store::list` to reconcile OS flags <-> Meta.locked three ways.
3. crates/core/src/vfs.rs:
   - Wrap `write`, `rename`, `remove_file`, `remove_dir_all`, and `TestDir::drop` with `crate::lock::TempUnlockGuard` / `unmark_under` so Oh-My-Notes's own internal writes preserve OS lock flags and test cleanup always removes uchg before deleting temp directories.
";

#[cfg(test)]
mod tests {
    use super::*;

    struct CleanTestDir(crate::vfs::TestDir);

    impl CleanTestDir {
        fn new(prefix: &str) -> Self {
            Self(crate::vfs::TestDir::new(prefix))
        }

        fn path(&self) -> &Path {
            self.0.path()
        }
    }

    impl Drop for CleanTestDir {
        fn drop(&mut self) {
            unmark_under(self.0.path());
        }
    }

    fn locked_by<T: std::fmt::Debug>(r: Result<T>) -> LockedBy {
        r.unwrap_err()
            .downcast::<LockedError>()
            .expect("expected LockedError")
            .by
    }

    #[test]
    fn single_document_lock_blocks_mutations_and_sets_os_flag() {
        let dir = CleanTestDir::new("fdl-lock-single");
        let note_path = dir.path().join("Plan.md");
        std::fs::write(&note_path, "# Plan\n").unwrap();

        let mut state = LockState::new("Workspace");
        state.upsert_item(LockItem::document("doc1", "Plan", "Plan.md", None));
        state.upsert_item(LockItem::folder("f1", "Box", "Box", None));

        let resolve = |id: &str| (id == "doc1").then(|| note_path.clone());

        let change = state.set_locked("doc1", true, resolve).unwrap();
        assert_eq!(change.affected_ids, vec!["doc1"]);
        assert!(change.marked_changed);
        assert!(change.warnings.is_empty());
        assert_eq!(state.lock_of("doc1"), Some(LockedBy::Own));
        assert!(state.is_locked("doc1"));
        assert!(lock_flag(&note_path));

        assert_eq!(locked_by(state.ensure_unlocked("doc1")), LockedBy::Own);
        assert_eq!(locked_by(state.ensure_can_move("doc1", Some("f1"))), LockedBy::Own);
        assert_eq!(locked_by(state.ensure_can_delete("doc1")), LockedBy::Own);
        assert!(std::fs::write(&note_path, b"external overwrite").is_err());

        let err = state.ensure_unlocked("doc1").unwrap_err();
        let le = LockedError::from_anyhow(&err).unwrap();
        assert_eq!(le.title, "Plan");
        assert!(le.to_string().contains("Plan"));

        let unlock = state.set_locked("doc1", false, resolve).unwrap();
        assert_eq!(unlock.affected_ids, vec!["doc1"]);
        assert!(!state.is_locked("doc1"));
        assert!(!lock_flag(&note_path));
        assert!(state.ensure_unlocked("doc1").is_ok());
        std::fs::write(&note_path, b"# Plan updated\n").unwrap();
    }

    #[test]
    fn folder_lock_inherits_recursively_and_never_locks_directory_inode() {
        let dir = CleanTestDir::new("fdl-lock-folder");
        let box_dir = dir.path().join("Box");
        let sub_dir = box_dir.join("Inner");
        std::fs::create_dir_all(&sub_dir).unwrap();
        let inner_note = sub_dir.join("In.md");
        let out_note = dir.path().join("Out.md");
        std::fs::write(&inner_note, "# In\n").unwrap();
        std::fs::write(&out_note, "# Out\n").unwrap();

        let mut state = LockState::new("Workspace");
        state.upsert_item(LockItem::folder("f_box", "Box", "Box", None));
        state.upsert_item(LockItem::folder("f_sub", "Inner", "Box/Inner", Some("f_box".into())));
        state.upsert_item(LockItem::document("d_in", "In", "Box/Inner/In.md", Some("f_sub".into())));
        state.upsert_item(LockItem::document("d_out", "Out", "Out.md", None));

        let resolve = |id: &str| match id {
            "d_in" => Some(inner_note.clone()),
            "d_out" => Some(out_note.clone()),
            "f_box" => Some(box_dir.clone()),
            "f_sub" => Some(sub_dir.clone()),
            _ => None,
        };

        state.set_locked("f_box", true, resolve).unwrap();
        assert_eq!(state.lock_of("d_in"), Some(LockedBy::Folder("f_box".into())));
        assert_eq!(state.lock_of("f_sub"), Some(LockedBy::Folder("f_box".into())));
        assert!(lock_flag(&inner_note));
        assert!(!lock_flag(&box_dir), "directory inodes must never carry OS lock flag");
        assert!(!lock_flag(&sub_dir), "subdirectory inodes must never carry OS lock flag");
        assert!(!lock_flag(&out_note));

        assert_eq!(locked_by(state.ensure_unlocked("d_in")), LockedBy::Folder("f_box".into()));
        assert_eq!(locked_by(state.ensure_open_folder(Some("f_sub"))), LockedBy::Folder("f_box".into()));
        assert_eq!(locked_by(state.ensure_open_folder(Some("f_box"))), LockedBy::Own);
        assert_eq!(locked_by(state.ensure_can_move("d_out", Some("f_sub"))), LockedBy::Folder("f_box".into()));
        assert_eq!(locked_by(state.ensure_can_move("d_in", None)), LockedBy::Folder("f_box".into()));
        assert_eq!(locked_by(state.ensure_can_delete("f_box")), LockedBy::Own);

        let dropped_path = sub_dir.join("Synced.md");
        std::fs::write(&dropped_path, "# Synced from peer\n").unwrap();

        state.set_locked("d_in", true, resolve).unwrap();
        assert_eq!(
            locked_by(state.set_locked("d_in", false, resolve)),
            LockedBy::Folder("f_box".into())
        );

        state.set_locked("f_box", false, resolve).unwrap();
        assert!(lock_flag(&inner_note), "own lock keeps file marked after folder unlocks");
        assert_eq!(locked_by(state.ensure_can_delete("f_box")), LockedBy::Own);

        state.set_locked("d_in", false, resolve).unwrap();
        assert!(!lock_flag(&inner_note));
        assert!(state.ensure_can_delete("f_box").is_ok());
    }

    #[test]
    fn top_level_folder_lock_holds_everything() {
        let dir = CleanTestDir::new("fdl-lock-top");
        let p = dir.path().join("A.md");
        std::fs::write(&p, "# A\n").unwrap();

        let mut state = LockState::new("Work");
        state.upsert_item(LockItem::document("a", "A", "A.md", None));
        let resolve = |id: &str| (id == "a").then(|| p.clone());

        state.set_top_locked(true, resolve).unwrap();
        assert!(state.top_locked());
        assert_eq!(state.lock_of("a"), Some(LockedBy::Top));
        assert!(lock_flag(&p));
        assert_eq!(locked_by(state.ensure_unlocked("a")), LockedBy::Top);
        assert_eq!(locked_by(state.ensure_open_folder(None)), LockedBy::Top);

        let err = state.ensure_open_folder(None).unwrap_err();
        assert_eq!(err.to_string(), "「Work」已锁定，解锁后才能修改");

        state.set_top_locked(false, resolve).unwrap();
        assert!(!lock_flag(&p));
        assert!(state.ensure_unlocked("a").is_ok());
        assert!(state.ensure_open_folder(None).is_ok());
    }

    #[test]
    fn three_way_reconciliation_handles_remote_and_external_os_changes() {
        let dir = CleanTestDir::new("fdl-lock-reconcile");
        let p1 = dir.path().join("One.md");
        let p2 = dir.path().join("Two.md");
        std::fs::write(&p1, "# One\n").unwrap();
        std::fs::write(&p2, "# Two\n").unwrap();

        let mut state = LockState::new("Notes");
        state.upsert_item(LockItem::folder("f1", "Folder", "Folder", None));
        state.upsert_item(LockItem::document("d1", "One", "One.md", None));
        state.upsert_item(LockItem::document("d2", "Two", "Folder/Two.md", Some("f1".into())));

        let resolve = |id: &str| match id {
            "d1" => Some(p1.clone()),
            "d2" => Some(p2.clone()),
            _ => None,
        };

        state.items.get_mut("d1").unwrap().locked = true;
        let out = state.reconcile_os_flags(&[("d1".into(), lock_flag(&p1))], resolve, true);
        assert_eq!(out.flags_updated, vec![("d1".into(), true)]);
        assert!(out.metadata_updates.is_empty());
        assert!(lock_flag(&p1));

        set_lock_flag(&p1, false).unwrap();
        let blocked = state.reconcile_os_flags(&[("d1".into(), lock_flag(&p1))], resolve, false);
        assert!(blocked.metadata_updates.is_empty());
        assert!(state.items["d1"].locked, "cannot mutate metadata without write lock");

        let applied = state.reconcile_os_flags(&[("d1".into(), lock_flag(&p1))], resolve, true);
        assert_eq!(applied.metadata_updates, vec![("d1".into(), false)]);
        assert!(!state.items["d1"].locked);
        assert!(!lock_flag(&p1));

        set_lock_flag(&p1, true).unwrap();
        let ext_lock = state.reconcile_os_flags(&[("d1".into(), lock_flag(&p1))], resolve, true);
        assert_eq!(ext_lock.metadata_updates, vec![("d1".into(), true)]);
        assert!(state.items["d1"].locked);
        assert!(lock_flag(&p1));

        state.set_locked("f1", true, resolve).unwrap();
        assert!(lock_flag(&p2));
        set_lock_flag(&p2, false).unwrap();
        let folder_wins = state.reconcile_os_flags(&[("d2".into(), lock_flag(&p2))], resolve, true);
        assert!(folder_wins.metadata_updates.is_empty());
        assert_eq!(folder_wins.flags_updated, vec![("d2".into(), true)]);
        assert!(lock_flag(&p2), "folder lock re-marks externally cleared file");
    }

    #[test]
    fn temp_unlock_guard_and_internal_write_helpers_preserve_os_flag() {
        let dir = CleanTestDir::new("fdl-lock-guard");
        let p = dir.path().join("Note.md");
        let q = dir.path().join("Moved.md");
        std::fs::write(&p, "v1").unwrap();
        set_lock_flag(&p, true).unwrap();
        assert!(lock_flag(&p));

        {
            let _g = TempUnlockGuard::acquire(&p).unwrap();
            assert!(!lock_flag(&p));
            std::fs::write(&p, "v2").unwrap();
        }
        assert!(lock_flag(&p));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v2");

        write_atomic_preserving_lock(&p, b"v3").unwrap();
        assert!(lock_flag(&p));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v3");

        write_preserving_lock(&p, b"v4").unwrap();
        assert!(lock_flag(&p));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v4");

        rename_preserving_lock(&p, &q).unwrap();
        assert!(!p.exists());
        assert!(lock_flag(&q));
        assert_eq!(std::fs::read_to_string(&q).unwrap(), "v4");

        remove_file_preserving_lock(&q).unwrap();
        assert!(!q.exists());

        let nested = dir.path().join("sub");
        std::fs::create_dir_all(&nested).unwrap();
        let locked_nested = nested.join("Locked.md");
        std::fs::write(&locked_nested, "secret").unwrap();
        set_lock_flag(&locked_nested, true).unwrap();
        remove_dir_all_unmarking(&nested).unwrap();
        assert!(!nested.exists());
    }

    #[test]
    fn local_files_cannot_be_locked_and_parent_cycles_do_not_hang() {
        let mut state = LockState::new("Notes");
        state.upsert_item(LockItem::local_file("loc", "Standalone", "/tmp/x.md"));
        assert!(state.set_locked("loc", true, |_| None).is_err());
        assert_eq!(state.lock_of("loc"), None);

        state.upsert_item(LockItem::folder("a", "A", "A", Some("b".into())));
        state.upsert_item(LockItem::folder("b", "B", "B", Some("a".into())));
        assert_eq!(state.held_by("a"), None);
    }

    #[test]
    fn set_lock_flag_ignores_directories() {
        let dir = CleanTestDir::new("fdl-lock-dir-noop");
        let sub = dir.path().join("Folder");
        std::fs::create_dir_all(&sub).unwrap();
        set_lock_flag(&sub, true).unwrap();
        assert!(!lock_flag(&sub));
    }

    #[test]
    fn file_dropped_into_locked_folder_gets_marked_on_reconcile() {
        let dir = CleanTestDir::new("fdl-lock-drop-in");
        let folder_dir = dir.path().join("Vault");
        std::fs::create_dir_all(&folder_dir).unwrap();
        let dropped = folder_dir.join("Dropped.md");
        std::fs::write(&dropped, "# Dropped").unwrap();

        let mut state = LockState::new("Notes");
        state.upsert_item(LockItem::folder("f1", "Vault", "Vault", None));
        state.set_locked("f1", true, |_| None).unwrap();

        state.upsert_item(LockItem::document("d_drop", "Dropped", "Vault/Dropped.md", Some("f1".into())));
        let out = state.reconcile_os_flags(
            &[("d_drop".into(), lock_flag(&dropped))],
            |id| (id == "d_drop").then(|| dropped.clone()),
            true,
        );
        assert_eq!(out.flags_updated, vec![("d_drop".into(), true)]);
        assert!(lock_flag(&dropped));
        assert!(state.is_locked("d_drop"));
    }

    #[test]
    fn nested_folder_unlock_preserves_inner_locked_folder_marks() {
        let dir = CleanTestDir::new("fdl-lock-nested");
        let outer = dir.path().join("Outer");
        let inner = outer.join("Inner");
        std::fs::create_dir_all(&inner).unwrap();
        let doc_outer = outer.join("A.md");
        let doc_inner = inner.join("B.md");
        std::fs::write(&doc_outer, "# A").unwrap();
        std::fs::write(&doc_inner, "# B").unwrap();

        let mut state = LockState::new("Notes");
        state.upsert_item(LockItem::folder("f_out", "Outer", "Outer", None));
        state.upsert_item(LockItem::folder("f_in", "Inner", "Outer/Inner", Some("f_out".into())));
        state.upsert_item(LockItem::document("da", "A", "Outer/A.md", Some("f_out".into())));
        state.upsert_item(LockItem::document("db", "B", "Outer/Inner/B.md", Some("f_in".into())));

        let resolve = |id: &str| match id {
            "da" => Some(doc_outer.clone()),
            "db" => Some(doc_inner.clone()),
            _ => None,
        };

        state.set_locked("f_in", true, resolve).unwrap();
        state.set_locked("f_out", true, resolve).unwrap();
        assert!(lock_flag(&doc_outer) && lock_flag(&doc_inner));

        state.set_locked("f_out", false, resolve).unwrap();
        assert!(!lock_flag(&doc_outer));
        assert!(lock_flag(&doc_inner), "inner locked folder keeps its doc OS-marked");
        assert_eq!(state.lock_of("db"), Some(LockedBy::Folder("f_in".into())));
    }
}
