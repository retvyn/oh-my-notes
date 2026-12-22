#[path = "autosave.rs"]
pub(crate) mod autosave;

use crate::store::*;
use crate::model::Document;
use anyhow::Result;
use fdl_core::vfs::PathExt as _;
use fdl_core::top_folders::{AddError, DetachedVault, FavoriteEntry, LOOSE_KEY, RenameError, SpaceMeta, TopFolder, TopFolders};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc, sync::{atomic::{AtomicBool, Ordering}, Arc, Weak}};

struct Shared {
    tops: TopFolders,
    keys: Arc<fdl_core::doc_crypto::SharedKeyCache>,
    active: Option<String>,
    entries: Vec<(String, Vec<Entry>)>,
    entries_gen: u64,
    rows: Option<(RowsKey, Weak<Vec<Entry>>)>,
    trash: Vec<(String, Vec<TrashEntry>)>,
    place_by_hand: bool,
    loading: bool,
    listed_meanwhile: bool,
    relisting: bool,
    moved: Vec<String>,
    scanned: std::collections::HashSet<String>,
}

fn attach_keys_sh(sh: &mut Shared) {
    let keys = sh.keys.clone();
    for r in sh.tops.folders.iter_mut() {
        if let Some(s) = r.store.as_mut() { s.set_key_cache(keys.clone()); }
    }
}

type RowsKey = (u64, bool, bool, Vec<(String, String, bool)>);
pub type Rows = Arc<Vec<Entry>>;

#[derive(Clone)]
pub struct SharedStore(Rc<RefCell<Shared>>, Arc<AtomicBool>);
pub struct FileTaskGuard(Arc<AtomicBool>);

impl Drop for FileTaskGuard {
    fn drop(&mut self) { self.0.store(false, Ordering::Release); }
}

const TOP_ROW: &str = "top:";
pub fn top_row(key: &str) -> String { format!("{TOP_ROW}{key}") }
pub fn top_of_row(id: &str) -> Option<&str> { id.strip_prefix(TOP_ROW) }

fn top_hint(tops: &[(String, PathBuf)], path: &Path) -> Option<String> {
    let name = &tops.iter().find(|t| t.1 == path)?.0;
    let same: Vec<&Path> = tops.iter().filter(|t| t.0.to_lowercase() == name.to_lowercase()).map(|t| t.1.as_path()).collect();
    if same.len() < 2 { return None; }
    let tail = |p: &Path, n: usize| -> String {
        let parts: Vec<_> = p.parent().map(|d| d.components().collect()).unwrap_or_default();
        parts[parts.len().saturating_sub(n)..].iter().collect::<PathBuf>().display().to_string()
    };
    let mut n = 1;
    loop {
        let mine = tail(path, n);
        let longest = same.iter().map(|p| p.components().count()).max().unwrap_or(0);
        if same.iter().filter(|p| **p != path).all(|p| tail(p, n) != mine) || n >= longest { return Some(mine); }
        n += 1;
    }
}
fn shown_in(entries: &[(String, Vec<Entry>)], id: &str, key: &str) -> bool { entries.iter().any(|(k, v)| k == key && v.iter().any(|e| e.id == id)) }

pub fn no_folder() -> anyhow::Error { anyhow::anyhow!("{}", crate::settings::tr("还没有打开任何文件夹", "No folder is open yet")) }

impl gpui::Global for SharedStore {}
impl SharedStore {
    pub fn open() -> Self { Self::with_top_folders(TopFolders::load()) }
    pub fn with_top_folders(tops: TopFolders) -> Self {
        let active_key = tops.active_space()
            .filter(|k| tops.folder(k).is_some_and(|r| r.store.is_some()))
            .map(str::to_string)
            .or_else(|| tops.first().map(|r| r.key.clone()));
        let active_path = active_key.as_deref().and_then(|k| tops.folder(k)).map(|r| r.path.clone());
        let mut shared = Shared { tops, keys: Arc::new(fdl_core::doc_crypto::SharedKeyCache::default()), active: active_key, entries: vec![], entries_gen: 0, rows: None, trash: vec![], place_by_hand: true, loading: false, listed_meanwhile: false, relisting: false, moved: vec![], scanned: std::collections::HashSet::new() };
        attach_keys_sh(&mut shared);
        let s = Self(Rc::new(RefCell::new(shared)), Arc::new(AtomicBool::new(false)));
        if let Some(path) = active_path { Store::set_active_dir(&path); }
        s.folders_changed();
        s
    }
    fn folders_changed(&self) { crate::settings::set_has_folders(self.0.borrow().tops.first().is_some()); crate::disk_watch::look_again(); }
    pub fn file_task_busy(&self) -> bool { self.1.load(Ordering::Acquire) }
    pub fn begin_file_task(&self) -> Option<FileTaskGuard> {
        self.1.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed).is_ok().then(|| FileTaskGuard(self.1.clone()))
    }

    pub fn top_folders(&self) -> Vec<(String, String, PathBuf, Option<String>)> {
        self.0.borrow().tops.folders.iter().map(|r: &TopFolder| (r.key.clone(), r.name(), r.path.clone(), r.error.clone())).collect()
    }
    pub fn top_spaces(&self) -> Vec<(String, String, PathBuf, Option<String>, SpaceMeta)> {
        self.0.borrow().tops.folders.iter().map(|r: &TopFolder| (r.key.clone(), r.display_name(), r.path.clone(), r.error.clone(), r.space.clone())).collect()
    }
    pub fn is_fixed(&self) -> bool { self.0.borrow().tops.is_fixed() }
    pub fn primary_top(&self) -> Option<(String, String, PathBuf)> {
        let sh = self.0.borrow();
        sh.tops.first().or_else(|| sh.tops.folders.first()).map(|r| (r.key.clone(), r.name(), r.path.clone()))
    }
    pub fn switch_primary_dir(&self, old_key: Option<&str>, dir: &Path) -> std::result::Result<(String, bool), AddError> {
        let mut sh = self.0.borrow_mut();
        if let Some(ok) = old_key && let Some(r) = sh.tops.folder(ok) { crate::disk_watch::let_go(&r.path); }
        let (key, promoted) = sh.tops.switch_primary(old_key, dir)?;
        attach_keys_sh(&mut sh);
        if !promoted && let Some(ok) = old_key && ok != key {
            sh.entries.retain(|(k, _)| k != ok);
            sh.trash.retain(|(k, _)| k != ok);
            sh.scanned.remove(ok);
        }
        if !promoted { sh.scanned.remove(&key); }
        sh.entries_gen += 1;
        sh.rows = None;
        if let Some(path) = sh.tops.folder(&key).filter(|r| r.store.is_some()).map(|r| r.path.clone()) {
            Store::set_active_dir(&path);
            sh.active = Some(key.clone());
        }
        drop(sh);
        self.folders_changed();
        Ok((key, promoted))
    }
    pub fn set_default_top(&self, key: &str) -> Result<bool> {
        let mut sh = self.0.borrow_mut();
        let changed = sh.tops.set_default(key)?;
        if changed {
            sh.entries_gen += 1;
            sh.rows = None;
        }
        drop(sh);
        if changed { self.folders_changed(); }
        Ok(changed)
    }
    pub fn relocate_folder_dir(&self, old_key: &str, dir: &Path) -> std::result::Result<(String, bool), AddError> {
        let mut sh = self.0.borrow_mut();
        if let Some(r) = sh.tops.folder(old_key) { crate::disk_watch::let_go(&r.path); }
        let (key, existing) = sh.tops.relocate_to(old_key, dir)?;
        attach_keys_sh(&mut sh);
        if !existing && old_key != key {
            sh.entries.retain(|(k, _)| k != old_key);
            sh.trash.retain(|(k, _)| k != old_key);
            sh.scanned.remove(old_key);
        }
        if !existing { sh.scanned.remove(&key); }
        sh.entries_gen += 1;
        sh.rows = None;
        if let Some(path) = sh.tops.folder(&key).filter(|r| r.store.is_some()).map(|r| r.path.clone()) {
            Store::set_active_dir(&path);
            sh.active = Some(key.clone());
        }
        drop(sh);
        self.folders_changed();
        Ok((key, existing))
    }
    pub fn reload_folders_from_disk(&self) -> Result<bool> {
        let mut sh = self.0.borrow_mut();
        for r in &sh.tops.folders { crate::disk_watch::let_go(&r.path); }
        let changed = sh.tops.reload_from_disk()?;
        if !changed { return Ok(false); }
        attach_keys_sh(&mut sh);
        sh.entries.clear();
        sh.trash.clear();
        sh.scanned.clear();
        sh.entries_gen += 1;
        sh.rows = None;
        let active_key = sh.tops.active_space()
            .filter(|k| sh.tops.folder(k).is_some_and(|r| r.store.is_some()))
            .map(str::to_string)
            .or_else(|| sh.tops.first().map(|r| r.key.clone()));
        let active_path = active_key.as_deref().and_then(|k| sh.tops.folder(k)).map(|r| r.path.clone());
        sh.active = active_key;
        if let Some(path) = active_path { Store::set_active_dir(&path); }
        drop(sh);
        self.folders_changed();
        Ok(true)
    }
    pub fn reload_after_restore(&self, reload_folders: bool) -> Result<()> {
        let mut sh = self.0.borrow_mut();
        for r in &sh.tops.folders { crate::disk_watch::let_go(&r.path); }
        let reloaded = if reload_folders && !sh.tops.is_fixed() {
            sh.tops.reload_from_disk_after_restore()?
        } else {
            false
        };
        if !reloaded {
            sh.tops.reopen_stores();
        }
        attach_keys_sh(&mut sh);
        sh.entries.clear();
        sh.trash.clear();
        sh.scanned.clear();
        sh.entries_gen += 1;
        sh.rows = None;
        let active_key = sh.tops.active_space()
            .filter(|k| sh.tops.folder(k).is_some_and(|r| r.store.is_some()))
            .map(str::to_string)
            .or_else(|| sh.tops.first().map(|r| r.key.clone()));
        let active_path = active_key.as_deref().and_then(|k| sh.tops.folder(k)).map(|r| r.path.clone());
        sh.active = active_key;
        if let Some(path) = active_path { Store::set_active_dir(&path); }
        drop(sh);
        self.folders_changed();
        Ok(())
    }
    pub fn detach_for_move(&self, key: &str) -> Option<DetachedVault> {
        let mut sh = self.0.borrow_mut();
        let old_path = sh.tops.folder(key)?.path.clone();
        let old_canon = fdl_core::vault::canonical(&old_path);
        crate::disk_watch::let_go(&old_path);
        let nested_paths: Vec<PathBuf> = sh.tops.folders.iter()
            .filter(|r| r.key != key && fdl_core::vault::canonical(&r.path).starts_with(&old_canon))
            .map(|r| r.path.clone())
            .collect();
        for p in &nested_paths { crate::disk_watch::let_go(p); }
        let detached = sh.tops.detach_for_move(key)?;
        let dropped_keys: Vec<String> = std::iter::once(detached.key.clone()).chain(detached.nested.iter().map(|n| n.key.clone())).collect();
        sh.entries.retain(|(k, _)| !dropped_keys.contains(k));
        sh.trash.retain(|(k, _)| !dropped_keys.contains(k));
        for k in &dropped_keys { sh.scanned.remove(k); }
        sh.entries_gen += 1;
        sh.rows = None;
        if sh.active.as_ref().is_some_and(|a| dropped_keys.contains(a)) { sh.active = None; }
        Some(detached)
    }
    pub fn finish_relocate(&self, detached: DetachedVault, new_path: &Path) -> Result<String> {
        let mut sh = self.0.borrow_mut();
        let nested_keys: Vec<String> = detached.nested.iter().map(|n| n.key.clone()).collect();
        let key = sh.tops.finish_relocate(detached, new_path)?;
        attach_keys_sh(&mut sh);
        sh.scanned.remove(&key);
        for k in &nested_keys { sh.scanned.remove(k); }
        sh.entries_gen += 1;
        sh.rows = None;
        if let Some(path) = sh.tops.folder(&key).filter(|r| r.store.is_some()).map(|r| r.path.clone()) {
            Store::set_active_dir(&path);
            sh.active = Some(key.clone());
        }
        drop(sh);
        self.folders_changed();
        Ok(key)
    }
    pub fn restore_after_failed_move(&self, detached: DetachedVault) {
        let mut sh = self.0.borrow_mut();
        let key = detached.key.clone();
        sh.tops.restore_after_failed_move(detached);
        attach_keys_sh(&mut sh);
        sh.entries_gen += 1;
        sh.rows = None;
        if let Some(path) = sh.tops.folder(&key).filter(|r| r.store.is_some()).map(|r| r.path.clone()) {
            Store::set_active_dir(&path);
            sh.active = Some(key);
        }
        drop(sh);
        self.folders_changed();
    }
    pub fn drop_folder_quiet(&self, key: &str) {
        let mut sh = self.0.borrow_mut();
        if let Some(s) = sh.tops.store(key) { let _ = s.flush_view_state(); }
        if let Some(r) = sh.tops.folder(key) { crate::disk_watch::let_go(&r.path); }
        sh.tops.drop_quiet(key);
        sh.entries.retain(|(k, _)| k != key);
        sh.trash.retain(|(k, _)| k != key);
        sh.scanned.remove(key);
        sh.entries_gen += 1;
        sh.rows = None;
        if sh.active.as_deref() == Some(key) {
            sh.active = None;
            if let Some(r) = sh.tops.first() { Store::set_active_dir(&r.path); }
        }
        drop(sh);
        self.folders_changed();
    }
    pub fn space_meta(&self, key: &str) -> Option<SpaceMeta> { self.0.borrow().tops.space_meta(key).cloned() }
    #[cfg(test)]
    pub fn set_space_meta(&self, key: &str, meta: SpaceMeta) -> Result<bool> { self.0.borrow_mut().tops.set_space_meta(key, meta) }
    pub fn update_space_meta(&self, key: &str, f: impl FnOnce(&mut SpaceMeta)) -> Result<bool> { self.0.borrow_mut().tops.update_space_meta(key, f) }
    pub fn set_space_last_doc(&self, key: &str, doc_id: Option<String>) -> Result<bool> { self.0.borrow_mut().tops.set_space_last_doc(key, doc_id) }
    pub fn active_space(&self) -> Option<String> { self.0.borrow().tops.active_space().map(str::to_string) }
    pub fn set_active_space(&self, key: Option<String>) -> Result<()> { self.0.borrow_mut().tops.set_active_space(key) }
    pub fn favorites(&self) -> Vec<FavoriteEntry> { self.0.borrow().tops.favorites().to_vec() }
    pub fn is_favorite(&self, folder_key: &str, doc_id: &str) -> bool { self.0.borrow().tops.is_favorite(folder_key, doc_id) }
    pub fn add_favorite(&self, entry: FavoriteEntry) -> Result<bool> { self.0.borrow_mut().tops.add_favorite(entry) }
    pub fn remove_favorite(&self, folder_key: &str, doc_id: &str) -> Result<bool> { self.0.borrow_mut().tops.remove_favorite(folder_key, doc_id) }
    pub fn reorder_favorite(&self, folder_key: &str, doc_id: &str, to_index: usize) -> Result<bool> { self.0.borrow_mut().tops.reorder_favorite(folder_key, doc_id, to_index) }
    pub fn rebind_favorites(&self, from: &str, to: &str, ids: &[String]) -> bool { self.0.borrow_mut().tops.rebind_favorites(from, to, ids) }
    pub fn update_favorite_meta(&self, folder_key: &str, doc_id: &str, title: String, icon: Option<String>) -> Result<bool> {
        self.0.borrow_mut().tops.update_favorite_meta(folder_key, doc_id, title, icon)
    }
    pub fn remove_favorites(&self, doc_ids: &[String]) -> Result<usize> {
        if doc_ids.is_empty() { return Ok(0); }
        let gone: std::collections::HashSet<&str> = doc_ids.iter().map(String::as_str).collect();
        let mut sh = self.0.borrow_mut();
        let targets: Vec<(String, String)> = sh.tops.favorites().iter()
            .filter(|f| gone.contains(f.doc_id.as_str()))
            .map(|f| (f.folder_key.clone(), f.doc_id.clone()))
            .collect();
        let mut removed = 0;
        for (fk, id) in targets {
            if sh.tops.remove_favorite(&fk, &id)? { removed += 1; }
        }
        Ok(removed)
    }
    pub fn prune_favorites(&self) -> Result<usize> {
        let mut sh = self.0.borrow_mut();
        let present: std::collections::HashMap<String, Option<std::collections::HashSet<String>>> = sh.tops.folders.iter()
            .map(|r| {
                let ids = if sh.scanned.contains(&r.key) { r.store.as_ref().map(|s| s.ids().cloned().collect()) } else { None };
                (r.key.clone(), ids)
            })
            .collect();
        sh.tops.prune_favorites(|fk, doc| match present.get(fk) {
            Some(Some(ids)) => ids.contains(doc),
            Some(None) => true,
            None => false,
        })
    }
    pub fn favorites_hint_dismissed(&self) -> bool { self.0.borrow().tops.favorites_hint_dismissed() }
    pub fn set_favorites_hint_dismissed(&self, dismissed: bool) -> Result<()> { self.0.borrow_mut().tops.set_favorites_hint_dismissed(dismissed) }
    pub fn twins(&self, entries: &[Entry], prefer: &str) -> Vec<bool> { self.0.borrow().tops.twins(entries, prefer) }
    pub fn check_folder(&self, dir: &Path) -> std::result::Result<PathBuf, AddError> { self.0.borrow().tops.check(dir) }
    pub fn add_folder(&self, dir: &Path) -> std::result::Result<String, AddError> {
        let r = {
            let mut sh = self.0.borrow_mut();
            let r = sh.tops.add(dir);
            attach_keys_sh(&mut sh);
            r
        };
        self.folders_changed();
        r
    }
    pub fn remove_folder(&self, key: &str) -> Result<()> {
        let mut sh = self.0.borrow_mut();
        if let Some(s) = sh.tops.store(key) { let _ = s.flush_view_state(); }
        sh.tops.remove(key)?;
        sh.scanned.remove(key);
        if sh.active.as_deref() == Some(key) {
            sh.active = None;
            if let Some(r) = sh.tops.first() { Store::set_active_dir(&r.path); }
        }
        drop(sh);
        self.folders_changed();
        Ok(())
    }
    pub fn retry_folder(&self, key: &str) {
        let mut sh = self.0.borrow_mut();
        sh.tops.retry(key);
        attach_keys_sh(&mut sh);
        drop(sh);
        crate::disk_watch::look_again();
    }
    pub fn changed_elsewhere(&self, now: &[fdl_core::top_folders::TopFolderEntry]) -> (Vec<fdl_core::top_folders::TopFolderEntry>, Vec<String>) { self.0.borrow().tops.changed_elsewhere(now) }
    pub fn adopt_folders(&self, added: Vec<fdl_core::top_folders::TopFolderEntry>) -> Vec<String> {
        let keys = added.iter().map(|e| e.key.clone()).collect();
        {
            let mut sh = self.0.borrow_mut();
            for e in added { sh.tops.adopt(e); }
            attach_keys_sh(&mut sh);
        }
        self.folders_changed();
        keys
    }
    pub fn shown_tops(&self) -> Vec<(String, String, PathBuf, Option<String>)> { self.top_folders().into_iter().filter(|r| r.3.is_none()).collect() }
    pub fn top_hint(&self, key: &str) -> Option<String> {
        let tops: Vec<(String, PathBuf)> = self.shown_tops().into_iter().map(|t| (t.1, t.2)).collect();
        let key_path = self.shown_tops().into_iter().find(|t| t.0 == key)?.2;
        top_hint(&tops, &key_path)
    }
    pub fn check_presence(&self) -> (Vec<String>, Vec<String>) {
        let mut sh = self.0.borrow_mut();
        let here = |p: &Path| p.join(crate::store::INTERNAL).join("format.json").fs_exists();
        let lost: Vec<String> = sh.tops.folders.iter().filter(|r| r.store.is_some() && !here(&r.path)).map(|r| r.key.clone()).collect();
        let back: Vec<String> = sh.tops.folders.iter().filter(|r| r.store.is_none() && here(&r.path)).map(|r| r.key.clone()).collect();
        for k in &lost { sh.tops.lose(k, crate::settings::tr("文件夹不在原来的位置了", "The folder is no longer where it was").to_string()); sh.entries.retain(|(e, _)| e != k); sh.entries_gen += 1; }
        for k in &back { sh.tops.retry(k); }
        attach_keys_sh(&mut sh);
        let back: Vec<String> = back.into_iter().filter(|k| sh.tops.store(k).is_some()).collect();
        if !lost.is_empty() || !back.is_empty() { crate::disk_watch::look_again(); }
        (lost, back)
    }
    pub fn entries_gen(&self) -> u64 { self.0.borrow().entries_gen }
    pub fn listed_rows(&self) -> Rows { self.rows(false) }
    fn rows(&self, ordered: bool) -> Rows {
        let tops = self.top_folders().into_iter().map(|t| (t.0, t.1, t.3.is_some())).collect();
        let key = (self.0.borrow().entries_gen, ordered, self.top_rows(), tops);
        if let Some((k, made)) = &self.0.borrow().rows && *k == key && let Some(rows) = made.upgrade() { return rows }
        let mut rows = if ordered { self.ordered_rows() } else {
            let all: Vec<Entry> = self.0.borrow().entries.iter().flat_map(|(_, v)| v.iter().cloned()).collect();
            self.with_top_rows(all)
        };
        rows.sort_by(crate::entries::newest_first);
        for (f, title, icon) in crate::tree::note_faces(&rows) { rows[f].title = title; rows[f].icon = icon; }
        let rows = Arc::new(rows);
        self.0.borrow_mut().rows = Some((key, Arc::downgrade(&rows)));
        rows
    }
    pub fn rename_folder_top(&self, key: &str, name: &str) -> std::result::Result<PathBuf, RenameError> {
        let mut sh = self.0.borrow_mut();
        if let Some(r) = sh.tops.folder(key) { crate::disk_watch::let_go(&r.path); }
        let r = sh.tops.rename(key, name);
        let front = sh.active.clone().and_then(|k| sh.tops.folder(&k).filter(|r| r.store.is_some()).map(|r| r.path.clone())).or_else(|| sh.tops.first().map(|r| r.path.clone()));
        if let Some(p) = front { Store::set_active_dir(&p); }
        crate::disk_watch::look_again();
        r
    }
    pub fn arrange_tops(&self, keys: &[String]) -> Result<()> {
        let mut sh = self.0.borrow_mut();
        let r = sh.tops.arrange(keys);
        let front = sh.active.clone().and_then(|k| sh.tops.folder(&k).filter(|r| r.store.is_some()).map(|r| r.path.clone())).or_else(|| sh.tops.first().map(|r| r.path.clone()));
        if let Some(p) = front { Store::set_active_dir(&p); }
        r
    }
    pub fn can_rename_folder_top(&self, key: &str) -> bool { self.0.borrow().tops.can_rename(key) }
    pub fn folder_top_keeps_name(&self, key: &str) -> bool { self.0.borrow().tops.keeps_name(key) }
    pub fn quick_note_folder(&self) -> Option<String> { self.0.borrow().tops.quick_note_folder(&crate::settings::prefs().quick_note_folder).map(|r| r.key.clone()) }
    pub fn top_path(&self, key: &str) -> Option<PathBuf> { self.0.borrow().tops.folder(key).map(|r| r.path.clone()) }
    pub fn top_of(&self, id: &str) -> Option<String> {
        if let Some(k) = top_of_row(id) { return Some(k.to_string()); }
        self.0.borrow_mut().tops.owner(id)
    }
    pub fn folder_of_path(&self, path: &Path) -> Option<String> { self.0.borrow().tops.folder_of_path(path).map(|r| r.key.clone()) }

    pub fn set_active(&self, id: &str) -> bool {
        let key = self.top_of(id);
        key.is_some_and(|k| self.set_active_top(&k))
    }
    pub fn set_active_top(&self, key: &str) -> bool {
        let mut sh = self.0.borrow_mut();
        let Some(path) = sh.tops.folder(key).filter(|r| r.store.is_some()).map(|r| r.path.clone()) else { return false };
        let changed = Store::active_dir() != path;
        Store::set_active_dir(&path);
        sh.active = Some(key.to_string());
        changed
    }
    pub fn active_top(&self) -> Option<String> {
        let sh = self.0.borrow();
        sh.active.clone().filter(|k| sh.tops.folder(k).is_some_and(|r| r.store.is_some())).or_else(|| sh.tops.first().map(|r| r.key.clone()))
    }

    fn on<R>(&self, id: &str, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
        let r = self.0.borrow_mut().tops.store_of(id).map(f);
        self.follow();
        r
    }
    pub fn follow(&self) {
        let mut sh = self.0.borrow_mut();
        let moved = sh.tops.follow_moves();
        if moved.is_empty() { return }
        crate::disk_watch::look_again();
        if let Some(p) = sh.active.clone().filter(|k| moved.contains(k)).and_then(|k| sh.tops.folder(&k).map(|r| r.path.clone())) { Store::set_active_dir(&p); }
        for k in moved { if !sh.moved.contains(&k) { sh.moved.push(k); } }
    }
    pub fn take_moved(&self) -> Vec<String> { std::mem::take(&mut self.0.borrow_mut().moved) }
    pub fn nests(&self) -> bool { self.0.borrow().tops.nests() }
    pub fn same_file(&self, a: &str, b: &str) -> bool {
        if a == b { return true }
        let mut sh = self.0.borrow_mut();
        if top_of_row(a).is_some() || top_of_row(b).is_some() || !sh.tops.nests() { return false }
        let mut at = |id: &str| sh.tops.store_of(id).and_then(|s| s.file_path(id)).map(|p| fdl_core::top_folders::plain(p.fs_canonicalize().unwrap_or(p)));
        let x = at(a);
        x.is_some() && x == at(b)
    }
    pub fn twin_ids(&self, id: &str) -> Vec<String> {
        let mut sh = self.0.borrow_mut();
        if top_of_row(id).is_some() || !sh.tops.nests() { return vec![] }
        let Some(path) = sh.tops.store_of(id).and_then(|s| s.file_path(id)) else { return vec![] };
        let path = fdl_core::top_folders::plain(path.fs_canonicalize().unwrap_or(path));
        let mut out = vec![];
        for r in sh.tops.folders.iter() {
            let Some(s) = r.store.as_ref() else { continue };
            let top = fdl_core::top_folders::plain(s.top_dir().fs_canonicalize().unwrap_or_else(|_| s.top_dir().to_path_buf()));
            let Ok(rel) = path.strip_prefix(&top) else { continue };
            let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            out.extend(s.ids_at(&rel).into_iter().filter(|k| k != id));
        }
        out
    }
    pub fn saved(&self, id: &str) {
        for t in self.twin_ids(id) { let _ = self.on(&t, |s| s.follow_saved(&t)); }
    }
    pub fn take_tops_within(&self, dirs: &[PathBuf]) -> Vec<fdl_core::top_folders::TopFolderEntry> {
        let taken = self.0.borrow_mut().tops.take_within(dirs);
        if taken.is_empty() { return taken }
        let mut sh = self.0.borrow_mut();
        sh.entries.retain(|(k, _)| !taken.iter().any(|e| e.key == *k)); sh.entries_gen += 1;
        if sh.active.as_ref().is_some_and(|a| taken.iter().any(|e| e.key == *a)) { sh.active = None; if let Some(r) = sh.tops.first() { Store::set_active_dir(&r.path); } }
        drop(sh);
        self.folders_changed();
        taken
    }
    pub fn put_back(&self, entries: Vec<fdl_core::top_folders::TopFolderEntry>) {
        {
            let mut sh = self.0.borrow_mut();
            sh.tops.put_back(entries);
            attach_keys_sh(&mut sh);
        }
        self.folders_changed();
    }
    pub fn tops_within(&self, dirs: &[PathBuf]) -> Vec<(String, String)> {
        self.0.borrow().tops.folders.iter().filter(|r| dirs.iter().any(|d| r.path.starts_with(d))).map(|r| (r.key.clone(), r.name())).collect()
    }
    fn on_res<R>(&self, id: &str, f: impl FnOnce(&mut Store) -> Result<R>) -> Result<R> {
        self.on(id, f).unwrap_or_else(|| Err(anyhow::anyhow!("文档或文件夹不存在")))
    }
    fn put<R>(&self, parent: Option<&str>, f: impl FnOnce(&mut Store, Option<&str>) -> Result<R>) -> Result<R> {
        let (key, real) = match parent.and_then(top_of_row) { Some(k) => (Some(k.to_string()), None), None => (match parent { Some(p) => self.top_of(p), None => self.active_top() }, parent) };
        let mut sh = self.0.borrow_mut();
        let by_hand = sh.place_by_hand;
        let s = key.and_then(|k| sh.tops.store(&k)).ok_or_else(no_folder)?;
        s.set_place_by_hand(by_hand);
        f(s, real)
    }
    pub fn set_place_by_hand(&self, on: bool) { self.0.borrow_mut().place_by_hand = on; }
    pub fn with<R>(&self, id: Option<&str>, f: impl FnOnce(&mut Store) -> Result<R>) -> Result<R> {
        match id { Some(id) => self.on_res(id, f), None => self.put(None, |s, _| f(s)) }
    }
    pub fn each(&self, mut f: impl FnMut(&mut Store)) {
        for r in self.0.borrow_mut().tops.folders.iter_mut() { if let Some(s) = r.store.as_mut() { f(s); } }
    }

    pub fn take_warnings(&self) -> Vec<String> { self.0.borrow_mut().tops.take_warnings() }
    pub fn list(&mut self) -> Rows {
        {
            let mut sh = self.0.borrow_mut();
            let parse = !sh.loading;
            sh.listed_meanwhile |= !parse;
            let Shared { tops, entries, .. } = &mut *sh;
            let all = tops.list_keeping(parse, |id, k| shown_in(entries, id, k));
            let keys: Vec<String> = sh.tops.folders.iter().map(|r| r.key.clone()).chain([LOOSE_KEY.to_string()]).collect();
            if parse {
                let loaded_keys: Vec<String> = sh.tops.folders.iter().filter(|r| r.store.is_some()).map(|r| r.key.clone()).collect();
                sh.scanned.extend(loaded_keys);
            }
            let mut by: Vec<(String, Vec<Entry>)> = keys.into_iter().map(|k| (k, vec![])).collect();
            for e in all { if let Some(g) = by.iter_mut().find(|g| g.0 == e.top) { g.1.push(e); } }
            sh.entries = by;
            sh.entries_gen += 1;
        }
        self.rows(true)
    }
    pub fn listed<R>(&self, f: impl FnOnce(&[(String, Vec<Entry>)]) -> R) -> R { f(&self.0.borrow().entries) }
    pub fn update_listed(&self, id: &str, f: impl FnOnce(&mut Entry)) {
        let mut sh = self.0.borrow_mut();
        if let Some(e) = sh.entries.iter_mut().flat_map(|r| r.1.iter_mut()).find(|e| e.id == id) { f(e); sh.entries_gen += 1; }
    }
    pub fn begin_loading(&self) { let mut sh = self.0.borrow_mut(); sh.loading = true; sh.listed_meanwhile = false; }
    pub fn end_loading(&self, done: Vec<(String, Store)>) -> bool {
        let mut sh = self.0.borrow_mut();
        for (key, w) in done { if let Some(s) = sh.tops.store(&key) { s.adopt(w); sh.scanned.insert(key); } }
        sh.loading = false;
        std::mem::take(&mut sh.listed_meanwhile)
    }
    pub fn loading(&self) -> bool { self.0.borrow().loading }
    pub fn begin_relist(&self, keys: &[String]) -> Option<Vec<(String, u64, Store)>> {
        self.follow();
        let mut sh = self.0.borrow_mut();
        if sh.relisting || sh.loading { return None }
        sh.relisting = true;
        Some(keys.iter().filter_map(|k| { let s = sh.tops.store(k)?; Some((k.clone(), s.writes(), s.tree_writer())) }).collect())
    }
    pub fn end_relist(&self, done: Vec<(String, u64, Store, Vec<Entry>)>) -> Rows {
        self.0.borrow_mut().relisting = false;
        let mut replaced = false;
        for (key, n, w, entries) in done {
            let fresh = {
                let mut sh = self.0.borrow_mut();
                match sh.tops.store(&key) {
                    Some(s) if s.writes() == n => { s.adopt(w); sh.scanned.insert(key.clone()); Some(entries) }
                    Some(s) => { let list = s.list(); sh.scanned.insert(key.clone()); Some(list) }
                    None => None,
                }
            };
            if let Some(e) = fresh { if !self.separate(&key) { self.replace_entries(&key, e); } replaced = true; }
        }
        if replaced { self.rows(true) } else { self.listed_rows() }
    }
    pub fn adopt_listed(&self, key: &str, writer: Store, entries: Vec<Entry>) -> Rows {
        {
            let mut sh = self.0.borrow_mut();
            if let Some(s) = sh.tops.store(key) { s.adopt(writer); sh.scanned.insert(key.to_string()); }
        }
        self.merge_entries(key, entries)
    }
    pub fn top_rows(&self) -> bool { !self.0.borrow().tops.folders.is_empty() }
    fn with_top_rows(&self, mut entries: Vec<Entry>) -> Vec<Entry> {
        if !self.top_rows() { return entries; }
        for e in entries.iter_mut().filter(|e| e.meta.parent.is_none() && !e.meta.local() && !e.top.is_empty()) {
            e.meta.parent = Some(top_row(&e.top));
            e.meta.order = e.meta.top_order.unwrap_or(0);
        }
        let top_locks: std::collections::HashMap<String, bool> = self.0.borrow().tops.folders.iter()
            .map(|r| (r.key.clone(), r.store.as_ref().is_some_and(|s| s.top_locked())))
            .collect();
        for (i, (key, name, _, _)) in self.shown_tops().into_iter().enumerate() {
            let inside = entries.iter().filter(|e| e.top == key);
            let modified = inside.clone().map(|e| e.meta.modified).max().unwrap_or(0);
            let opened = inside.clone().map(|e| e.meta.opened).max().unwrap_or(0);
            let created = inside.map(|e| e.meta.created).filter(|c| *c > 0).min().unwrap_or(0);
            let locked = top_locks.get(&key).copied().unwrap_or(false);
            let meta = Meta { folder: Some(name.clone()), top_order: Some(i as u64 + 1), modified, created, opened, locked, ..Default::default() };
            entries.push(Entry { id: top_row(&key), meta, title: name, icon: None, body: Default::default(), props: None, reminders: vec![], links: vec![], note: None, top: key, tags: vec![], aliases: vec![] });
        }
        entries
    }
    pub fn as_row(&self, id: &str, mut m: Meta) -> Meta {
        if m.parent.is_none() && !m.local() && self.top_rows() && let Some(k) = self.top_of(id) {
            m.parent = Some(top_row(&k));
            m.order = m.top_order.unwrap_or(0);
        }
        m
    }
    pub fn real_parent<'a>(&self, parent: Option<&'a str>) -> Option<&'a str> { parent.filter(|p| top_of_row(p).is_none()) }
    pub fn merge_entries(&self, key: &str, fresh: Vec<Entry>) -> Rows {
        if !self.separate(key) { self.replace_entries(key, fresh); }
        self.rows(true)
    }

    fn separate(&self, key: &str) -> bool {
        let keys = {
            let mut sh = self.0.borrow_mut();
            if sh.relisting || sh.loading || self.file_task_busy() { return false }
            let Shared { tops, entries, .. } = &mut *sh;
            tops.separate(key, |id, k| shown_in(entries, id, k))
        };
        for k in &keys {
            let fresh = self.0.borrow_mut().tops.store(k).map(|s| s.list());
            if let Some(e) = fresh { self.replace_entries(k, e); }
        }
        keys.iter().any(|k| k == key)
    }
    pub fn separate_all(&self) -> bool {
        let mut sh = self.0.borrow_mut();
        let Shared { tops, entries, .. } = &mut *sh;
        tops.separate_all(|id, k| shown_in(entries, id, k))
    }

    fn replace_entries(&self, key: &str, mut fresh: Vec<Entry>) {
        for e in &mut fresh { e.top = key.to_string(); }
        let mut sh = self.0.borrow_mut();
        match sh.entries.iter_mut().find(|(k, _)| k == key) { Some((_, v)) => fdl_core::drop_later::drop_later(std::mem::replace(v, fresh)), None => sh.entries.push((key.to_string(), fresh)) }
        sh.entries_gen += 1;
    }

    fn ordered_rows(&self) -> Vec<Entry> {
        let sh = self.0.borrow();
        let mut out = Vec::with_capacity(sh.entries.iter().map(|(_, rows)| rows.len()).sum::<usize>() + sh.tops.folders.len());
        for key in sh.tops.folders.iter().map(|r| r.key.as_str()).chain([LOOSE_KEY]) {
            if let Some((_, rows)) = sh.entries.iter().find(|(k, _)| k == key) { out.extend(rows.iter().cloned()); }
        }
        drop(sh);
        self.with_top_rows(out)
    }
    pub fn merge_trash(&self, key: &str, fresh: Vec<TrashEntry>) -> Vec<TrashEntry> {
        let mut sh = self.0.borrow_mut();
        let order: Vec<String> = sh.tops.folders.iter().map(|r| r.key.clone()).collect();
        match sh.trash.iter_mut().find(|(k, _)| k == key) { Some((_, v)) => *v = fresh, None => sh.trash.push((key.to_string(), fresh)) }
        let mut out = vec![];
        for k in order { if let Some((_, v)) = sh.trash.iter().find(|(x, _)| *x == k) { out.extend(v.iter().cloned()); } }
        out
    }
    pub fn load(&self, id: &str) -> Result<Document> { self.on_res(id, |s| s.load(id)) }
    pub fn cloud_only(&self, id: &str) -> Option<std::path::PathBuf> { self.on(id, |s| s.cloud_only(id)).flatten() }
    pub fn load_for_edit(&self, id: &str, shared: bool) -> Result<Document> { self.on_res(id, |s| s.load_for_edit(id, shared)) }
    pub fn load_for_edit_with_gaps(&self, id: &str, shared: bool) -> Result<(Document, Vec<usize>)> { self.on_res(id, |s| s.load_for_edit_with_gaps(id, shared)) }
    pub fn preview_load(&self, id: &str) -> Option<crate::store::PreviewLoad> { self.on(id, |s| s.preview_load(id)).flatten() }
    pub fn finish_preview(&self, id: &str, read: crate::store::ReadPreview) -> Result<Document> { self.on_res(id, |s| s.finish_preview(id, read)) }
    pub fn markdown_load(&self, id: &str) -> Option<crate::store::MarkdownLoad> { self.on(id, |s| s.markdown_load(id)).flatten() }
    pub fn finish_markdown_load_progressive(&self, id: &str, read: crate::store::ReadMarkdown, shared: bool, wait: bool) -> Result<(Document, Vec<usize>, Option<crate::store::MarkdownRest>)> {
        self.on_res(id, |s| s.finish_markdown_load_progressive(id, read, shared, wait))
    }
    pub fn finish_markdown_rest(&self, id: &str, doc: Document) -> Result<Document> {
        self.on_res(id, |s| Ok(s.finish_markdown_rest(id, doc)))
    }
    pub fn forget_loaded(&self, id: &str) { self.on(id, |s| s.forget_loaded(id)); }
    pub fn recover_later(&self, id: Option<&str>, doc: &Document) -> Result<()> { self.put(id, |s, _| s.recover_later(doc)) }
    pub fn save(&mut self, id: &str, doc: &Document) -> Result<Meta> { self.on_res(id, |s| s.save(id, doc)).map(|m| self.as_row(id, m)) }
    pub fn create(&mut self) -> Result<(String, Document)> { self.put(None, |s, _| s.create()) }
    pub fn create_from(&mut self, doc: &Document) -> Result<String> { self.put(None, |s, _| s.create_from(doc)) }
    pub fn size_of(&self, id: &str, doc: &Document) -> u64 { self.on(id, |s| s.size_of(id, doc)).unwrap_or(0) }
    pub fn list_trash(&mut self) -> Vec<TrashEntry> {
        let mut sh = self.0.borrow_mut();
        let mut lists = vec![];
        for r in sh.tops.folders.iter_mut() { if let Some(s) = r.store.as_mut() { lists.push((r.key.clone(), s.list_trash())); } }
        let out = lists.iter().flat_map(|(_, v)| v.iter().cloned()).collect();
        sh.trash = lists;
        out
    }
    pub fn restore(&mut self, id: &str) -> Result<bool> {
        let mut sh = self.0.borrow_mut();
        let s = sh.tops.folders.iter_mut().filter_map(|r| r.store.as_mut()).find_map(|s| s.trashed(id).then_some(s)).ok_or_else(|| anyhow::anyhow!("回收站里没有这篇文档"))?;
        s.restore(id)
    }
    pub fn trash_top(&self, id: &str) -> Option<String> {
        self.0.borrow_mut().tops.folders.iter_mut().find_map(|r| r.store.as_mut().is_some_and(|s| s.trashed(id)).then(|| r.key.clone()))
    }
    pub fn set_width(&mut self, id: &str, width: PageWidth) -> Result<()> { self.on_res(id, |s| s.set_width(id, width)) }
    pub fn update_meta(&mut self, id: &str, f: impl FnOnce(&mut Meta)) -> Result<()> { self.on_res(id, |s| s.update_meta(id, f)) }
    pub fn set_catalogue(&mut self, id: &str, pinned: bool) -> Result<()> { self.on_res(id, |s| s.set_catalogue(id, pinned)) }
    pub fn settings(&self) -> Settings { Store::app_settings() }
    pub fn save_settings(&self, s: &Settings) -> Result<()> { Store::save_app_settings(s) }
    pub fn history_retention_days(&self) -> u32 { self.put(None, |s, _| Ok(s.history_retention_days())).unwrap_or(fdl_core::versions::DEFAULT_RETENTION_DAYS) }
    pub fn set_history_retention_days(&self, days: u32) -> Result<()> {
        let mut out = Ok(());
        self.each(|s| if let Err(e) = s.set_history_retention_days(days) { out = Err(e) });
        out
    }
    pub fn keeps_history(&self) -> bool { self.put(None, |s, _| Ok(s.settings().keeps_history())).unwrap_or(true) }
    pub fn set_keeps_history(&self, on: bool) -> Result<()> {
        let mut out = Ok(());
        self.each(|s| { let mut v = s.settings(); v.set_keeps_history(on); if let Err(e) = s.save_settings(&v) { out = Err(e) } });
        out
    }
    pub fn trash_days(&self) -> u64 { self.put(None, |s, _| Ok(s.settings().trash_days())).unwrap_or(fdl_core::store::TRASH_DAYS) }
    pub fn set_trash_days(&self, n: u64) -> Result<()> {
        let mut out = Ok(());
        self.each(|s| { let mut v = s.settings(); v.set_trash_days(n); if let Err(e) = s.save_settings(&v) { out = Err(e) } });
        out
    }
    pub fn scroll_top(&self, id: &str) -> Option<(usize, f32)> { self.on(id, |s| s.scroll_top(id)).flatten() }
    pub fn remember_scroll(&self, id: &str, top: Option<(usize, f32)>) { self.on(id, |s| s.remember_scroll(id, top)); }
    pub fn flush_view_state(&self) -> Result<()> {
        let mut r = Ok(());
        self.each(|s| if let Err(e) = s.flush_view_state() { r = Err(e) });
        r
    }
    pub fn versions(&self, id: &str) -> Vec<fdl_core::versions::Version> { self.on(id, |s| s.versions(id)).unwrap_or_default() }
    pub fn version_diff(&self, id: &str, name: &str, baseline: Option<&str>) -> Result<Vec<fdl_core::diff::Line>> { self.on_res(id, |s| s.version_diff(id, name, baseline)) }
    pub fn version_document(&self, id: &str, name: &str) -> Result<Document> { self.on_res(id, |s| s.version_document(id, name)) }
    pub fn set_version_label(&self, id: &str, name: &str, label: Option<&str>) -> Result<()> { self.on_res(id, |s| s.set_version_label(id, name, label)) }
    pub fn restore_version(&self, id: &str, name: &str) -> Result<Document> { self.on_res(id, |s| s.restore_version(id, name)) }
    pub fn save_version_now(&self, id: &str) -> Result<bool> { self.on_res(id, |s| s.save_version_now(id)) }
    pub fn convert(&mut self, id: &str, markdown: bool) -> Result<()> { self.on_res(id, |s| s.convert(id, markdown)) }
    pub fn touch(&mut self, id: &str) -> Option<Meta> { self.on(id, |s| s.touch(id)).flatten().map(|m| self.as_row(id, m)) }
    pub fn create_folder(&mut self, title: &str, parent: Option<&str>) -> Result<String> { self.put(parent, |s, parent| s.create_folder(title, parent)) }
    pub fn folder_at(&mut self, parent: Option<&str>, path: &[&str]) -> Result<Option<String>> {
        let here = parent.map(str::to_string);
        self.put(parent, |s, parent| s.folder_at(parent, path)).map(|f| f.or(here))
    }
    pub fn delete(&self, id: &str) -> Result<()> { self.on_res(id, |s| s.delete(id, None)) }
    pub fn accept_file_title(&self, id: &str, title: &str) -> Result<()> { self.on_res(id, |s| s.accept_file_title(id, title)) }
    pub fn initialize_manual_order(&mut self) -> Result<bool> {
        let mut r = Ok(false);
        self.each(|s| match s.initialize_manual_order() { Err(e) => r = Err(e), Ok(true) => if let Ok(c) = &mut r { *c = true }, Ok(false) => {} });
        r
    }
    pub fn track_file_changes(&mut self) -> FileChanges {
        let mut sh = self.0.borrow_mut();
        let mut stores = sh.tops.folders.iter_mut().filter_map(|r| r.store.as_mut());
        let Some(first) = stores.next() else { return FileChanges::none() };
        let changes = first.track_file_changes();
        for s in stores { s.share_file_changes(&changes); }
        changes
    }
    pub fn tree_writer(&self, id: Option<&str>) -> Option<(String, Store)> {
        let key = match id { Some(id) => self.top_of(id), None => self.active_top() }?;
        let mut sh = self.0.borrow_mut();
        let w = sh.tops.store(&key)?.tree_writer();
        Some((key, w))
    }
    pub fn tree_writer_at(&self, id: &str) -> Option<(String, u64, Store)> {
        self.follow();
        let key = self.top_of(id)?;
        let mut sh = self.0.borrow_mut();
        let s = sh.tops.store(&key)?;
        Some((key, s.writes(), s.tree_writer()))
    }
    pub fn adopt_written(&self, key: &str, n: u64, writer: Store, entries: Vec<Entry>) -> Rows {
        let fresh = match self.0.borrow_mut().tops.store(key) { Some(s) if s.writes() == n => { s.adopt(writer); entries } Some(s) => s.list(), None => entries };
        let out = self.merge_entries(key, fresh);
        self.follow();
        out
    }
    pub fn crossing(&self, id: &str, parent: Option<&str>) -> Option<(String, String)> {
        if top_of_row(id).is_some() { return None; }
        let (from, to) = (self.top_of(id)?, self.top_of(parent?)?);
        (from != to).then_some((from, to))
    }
    pub fn move_across(&self, from: &str, to: &str, id: &str, parent: Option<&str>, place: Place) -> Result<()> {
        let mut sh = self.0.borrow_mut();
        let (a, b) = sh.tops.pair(from, to).ok_or_else(no_folder)?;
        let r = a.move_across(b, id, parent, place);
        sh.tops.forget_owners();
        r
    }
    pub fn moved_across(&self) { self.0.borrow_mut().tops.forget_owners(); }
    pub fn hand_loaded(&self, from: &str, to: &str, id: &str, fresh: bool) {
        let mut sh = self.0.borrow_mut();
        let Some(old) = sh.tops.store(from).and_then(|s| s.take_loaded(id)) else { return };
        if let Some(s) = sh.tops.store(to) { s.give_loaded(id, (!fresh).then_some(old)); }
    }
    pub fn writers(&self, keys: &[String]) -> Vec<(String, u64, Store)> {
        self.follow();
        let mut sh = self.0.borrow_mut();
        keys.iter().filter_map(|k| { let s = sh.tops.store(k)?; Some((k.clone(), s.writes(), s.tree_writer())) }).collect()
    }
    pub fn top_writer(&self, key: &str) -> Option<Store> { self.follow(); self.0.borrow_mut().tops.store(key).map(|s| s.tree_writer()) }
    pub fn set_parent(&mut self, id: &str, parent: Option<&str>) -> Result<Meta> {
        self.same_top(id, parent)?;
        let parent = self.real_parent(parent);
        self.on_res(id, |s| s.set_parent(id, parent)).map(|m| self.as_row(id, m))
    }
    pub fn move_in_tree(&mut self, id: &str, parent: Option<&str>, before: Option<&str>) -> Result<()> {
        self.same_top(id, parent)?;
        let (parent, before) = (self.real_parent(parent), self.real_parent(before));
        self.on_res(id, |s| s.move_in_tree(id, parent, before))
    }
    pub fn same_top(&self, id: &str, parent: Option<&str>) -> Result<()> {
        let stray = parent.is_none() && self.top_rows();
        if stray || parent.is_some_and(|p| self.top_of(p) != self.top_of(id)) { anyhow::bail!("{}", crate::settings::tr("暂不支持在文件夹之间移动", "Moving between folders isn't supported yet")); }
        Ok(())
    }
    pub fn set_pin(&mut self, id: &str, pin: Option<Option<String>>) -> Result<()> { self.on_res(id, |s| s.set_pin(id, pin)) }
    pub fn set_folder_pinned(&mut self, id: &str, on: bool) -> Result<()> { self.on_res(id, |s| s.set_folder_pinned(id, on)) }
    pub fn is_markdown(&self, id: &str) -> bool { self.on(id, |s| s.is_markdown(id)).unwrap_or(false) }
    pub fn kind(&self, id: &str) -> crate::store::DocKind { self.on(id, |s| s.kind(id)).unwrap_or_default() }
    pub fn create_markdown(&mut self, doc: &Document, front: &str) -> Result<String> { self.put(None, |s, _| s.create_markdown(doc, front)) }
    pub fn create_markdown_in(&mut self, doc: &Document, front: &str, parent: Option<&str>) -> Result<String> { self.put(parent, |s, parent| s.create_markdown_in(doc, front, parent)) }
    pub fn create_from_in(&mut self, doc: &Document, parent: Option<&str>) -> Result<String> { self.put(parent, |s, parent| s.create_from_in(doc, parent)) }
    pub fn create_child(&mut self, id: &str, doc: &Document) -> Result<String> { self.on_res(id, |s| s.create_child(id, doc)) }
    pub fn can_have_children(&self, id: &str) -> bool { top_of_row(id).is_none() && self.on(id, |s| s.can_have_children(id)).unwrap_or(false) }
    pub fn from_template(&mut self, id: &str, parent: Option<&str>, now: u64, zh: bool) -> Result<String> { self.put(parent, |s, parent| s.from_template(id, parent, now, zh)) }
    pub fn templates_for(&self, parent: Option<&str>) -> (Option<String>, Vec<String>) {
        let key = match parent.and_then(top_of_row) { Some(k) => Some(k.to_string()), None => match parent { Some(p) => self.top_of(p), None => self.active_top() } };
        let list = self.put(parent, |s, _| Ok(s.templates())).unwrap_or_default();
        (key, list)
    }
    pub fn templates_folder(&self, parent: Option<&str>, make: Option<&str>) -> Result<Option<String>> { self.put(parent, |s, _| s.templates_folder(make)) }
    pub fn save_as_template(&mut self, id: &str, folder_name: &str) -> Result<String> { self.on_res(id, |s| s.save_as_template(id, folder_name)) }
    pub fn create_board_in(&mut self, title: &str, board: &crate::whiteboard::Board, parent: Option<&str>) -> Result<String> { self.put(parent, |s, parent| s.create_board_in(title, board, parent)) }
    pub fn create_table_in(&mut self, title: &str, base: &crate::table::Base, parent: Option<&str>) -> Result<String> {
        anyhow::ensure!(fdl_core::table::sqlite::available(), "unsupported");
        self.put(parent, |s, parent| s.create_table_in(title, base, parent))
    }
    pub fn copy_table_version(&mut self, src: &str, name: &str, title: &str) -> Result<String> {
        anyhow::ensure!(fdl_core::table::sqlite::available(), "unsupported");
        self.on_res(src, |s| s.copy_table_version(src, name, title))
    }
    pub fn snapshot_table(&self, id: &str, force: bool) -> Result<bool> {
        if !fdl_core::table::sqlite::available() { return Ok(false) }
        self.on_res(id, |s| s.snapshot_table(id, force))
    }
    pub fn open_local(&mut self, path: &Path) -> Result<String> {
        let key = self.folder_of_path(path).or_else(|| self.0.borrow().tops.local_owner(path)).or_else(|| self.active_top());
        let mut sh = self.0.borrow_mut();
        let keys = sh.keys.clone();
        match key {
            Some(k) => sh.tops.store(&k).ok_or_else(no_folder)?.open_local(path),
            None => {
                let s = sh.tops.loose_store()?;
                s.set_key_cache(keys);
                s.open_local(path)
            }
        }
    }
    pub fn remove_local_entry(&mut self, id: &str) -> bool {
        self.put(Some(id), |s, _| Ok(s.remove_local_entry(id))).unwrap_or(false)
    }
    pub fn local_path(&self, id: &str) -> Option<PathBuf> { self.on(id, |s| s.local_path(id)).flatten() }
    pub fn folder_dir(&self, id: Option<&str>) -> Option<PathBuf> {
        match id { Some(id) => self.on(id, |s| s.folder_dir(Some(id))).flatten(), None => self.active_top().and_then(|k| self.top_path(&k)) }
    }
    pub fn file_path(&self, id: &str) -> Option<PathBuf> { self.on(id, |s| s.file_path(id)).flatten() }
    pub fn writes(&self, key: &str) -> Option<u64> { self.0.borrow_mut().tops.store(key).map(|s| s.writes()) }
    pub fn top_keys_dirs(&self) -> Vec<(String, PathBuf)> { self.0.borrow().tops.folders.iter().filter(|r| r.store.is_some()).map(|r| (r.key.clone(), r.path.clone())).collect() }
    pub fn pictures_used_under(&self, dir: &Path) -> std::collections::HashSet<PathBuf> {
        let sh = self.0.borrow();
        sh.tops.folders.iter().filter(|r| dir.starts_with(&r.path)).filter_map(|r| r.store.as_ref().map(|s| (r.path.clone(), s.pictures_used())))
            .flat_map(|(top, used)| used.into_iter().map(move |rel| top.join(rel))).collect()
    }
    pub fn top_dirs(&self) -> Vec<PathBuf> { self.0.borrow().tops.folders.iter().filter(|r| r.store.is_some()).map(|r| r.path.clone()).collect() }
    pub fn key_cache(&self) -> Arc<fdl_core::doc_crypto::SharedKeyCache> { self.0.borrow().keys.clone() }
    pub fn top_locked(&self, key: &str) -> bool { self.0.borrow_mut().tops.store(key).is_some_and(|s| s.top_locked()) }
    pub fn set_top_locked(&self, key: &str, on: bool) -> Result<()> {
        let r = self.0.borrow_mut().tops.store(key).ok_or_else(no_folder)?.set_top_locked(on).map(|_| ());
        if r.is_ok() { self.0.borrow_mut().entries_gen += 1; }
        r
    }
    pub fn lock_of(&self, id: &str) -> Option<fdl_core::lock::LockedBy> {
        if let Some(key) = top_of_row(id) {
            return self.top_locked(key).then_some(fdl_core::lock::LockedBy::Top);
        }
        self.on(id, |s| s.lock_of(id)).flatten()
    }
    pub fn is_locked(&self, id: &str) -> bool { self.lock_of(id).is_some() }
    pub fn locked_folder_name(&self, id: &str, by: &fdl_core::lock::LockedBy) -> String {
        if let Some(key) = top_of_row(id) {
            return self.top_folders().into_iter().find(|r| r.0 == key).map(|r| r.1).unwrap_or_default();
        }
        self.on(id, |s| s.locked_folder_name(by)).unwrap_or_default()
    }
    pub fn set_locked(&self, id: &str, on: bool) -> Result<()> {
        if let Some(key) = top_of_row(id) {
            return self.set_top_locked(key, on);
        }
        let r = self.on_res(id, |s| s.set_locked(id, on).map(|_| ()));
        if r.is_ok() { self.0.borrow_mut().entries_gen += 1; }
        r
    }
    pub fn ensure_none_locked_in(&self, id: &str) -> Result<()> {
        if let Some(key) = top_of_row(id) {
            return self.0.borrow_mut().tops.store(key).ok_or_else(no_folder)?.ensure_none_locked_in_root();
        }
        self.on_res(id, |s| s.ensure_none_locked_in(id))
    }
    pub fn is_encrypted(&self, id: &str) -> bool {
        if let Some(key) = top_of_row(id) {
            return self.top_path(key).is_some_and(|d| fdl_core::doc_crypto::is_folder_encrypted(&d));
        }
        self.on(id, |s| s.is_encrypted(id)).unwrap_or(false)
    }
    pub fn is_unlocked(&self, id: &str) -> bool {
        if let Some(key) = top_of_row(id) {
            let Some(dir) = self.top_path(key) else { return true };
            if !fdl_core::doc_crypto::is_folder_encrypted(&dir) { return true }
            let Ok(manifest) = fdl_core::doc_crypto::read_folder_manifest(&dir) else { return false };
            return self.0.borrow().keys.with(|c| c.is_unlocked(&fdl_core::doc_crypto::KeyScope::Folder(manifest.folder_id)));
        }
        self.on(id, |s| s.is_unlocked(id)).unwrap_or(true)
    }
    pub fn enclosing_vault(&self, id: &str) -> Option<(PathBuf, String)> {
        if top_of_row(id).is_some() { return None }
        self.on(id, |s| s.enclosing_vault(id)).flatten()
    }
    pub fn doc_context(&self, id: &str) -> Option<fdl_core::doc_crypto::DocContext> {
        if top_of_row(id).is_some() { return None }
        self.on(id, |s| s.doc_context(id))
    }
    pub fn invalidate_parsed(&self, id: Option<&str>) {
        match id {
            Some(id) => {
                if let Some(key) = top_of_row(id) {
                    if let Some(s) = self.0.borrow_mut().tops.store(key) { s.invalidate_parsed(None); }
                } else {
                    self.on(id, |s| s.invalidate_parsed(Some(id)));
                }
            }
            None => self.each(|s| s.invalidate_parsed(None)),
        }
    }
    pub fn lock_doc_crypto(&self, id: &str) -> bool {
        if let Some(key) = top_of_row(id) {
            return self.0.borrow_mut().tops.store(key).is_some_and(|s| s.lock_folder(None));
        }
        self.on(id, |s| s.lock_doc(id)).unwrap_or(false)
    }
    pub fn lock_folder_crypto(&self, id: &str) -> bool {
        if let Some(key) = top_of_row(id) {
            return self.0.borrow_mut().tops.store(key).is_some_and(|s| s.lock_folder(None));
        }
        self.on(id, |s| s.lock_folder(Some(id))).unwrap_or(false)
    }
    pub fn dir_of_folder_row(&self, id: &str) -> Option<PathBuf> {
        if let Some(key) = top_of_row(id) {
            return self.top_path(key);
        }
        self.folder_dir(Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, BlockKind, RichText};

    fn nested(name: &str, body: &str) -> (fdl_core::vfs::TestDir, SharedStore) {
        let o = fdl_core::vfs::TestDir::new("omn-shared").canonical();
        fdl_core::vfs::create_dir_all(o.join("inner")).unwrap();
        fdl_core::vfs::write(o.join("inner").join(name), body).unwrap();
        let mut tops = TopFolders::transient();
        tops.add(&o).unwrap(); tops.add(&o.join("inner")).unwrap();
        (o, SharedStore::with_top_folders(tops))
    }

    fn ids(s: &mut SharedStore, rel_end: &str) -> (String, String) {
        let list = s.list();
        let mut v: Vec<&Entry> = list.iter().filter(|e| e.meta.rel.ends_with(rel_end)).collect();
        v.sort_by_key(|e| e.meta.rel.len());
        assert_eq!(v.len(), 2, "{:?}", list.iter().map(|e| &e.meta.rel).collect::<Vec<_>>());
        (v[1].id.clone(), v[0].id.clone())
    }

    fn alternate(name: &str, body: &str) {
        let (o, mut s) = nested(name, body);
        let (outer, inner) = ids(&mut s, name);
        assert!(s.same_file(&outer, &inner) && s.twin_ids(&outer) == [inner.clone()] && s.twin_ids(&inner) == [outer.clone()]);
        let mut d = s.load_for_edit(&outer, false).unwrap();
        s.load_for_edit(&inner, false).unwrap();
        for i in 0..6 {
            let id = if i % 2 == 0 { &outer } else { &inner };
            d.blocks.push(Block::new(BlockKind::Text, RichText::plain(format!("typed{i}"))));
            s.with(Some(id), |st| st.save_editor_naming_later(id, &d)).unwrap_or_else(|e| panic!("save {i}: {e}"));
            s.saved(id);
        }
        let text = fdl_core::vfs::read_to_string(o.join("inner").join(name)).unwrap();
        for i in 0..6 { assert!(text.contains(&format!("typed{i}")), "typed{i} lost: {text}"); }
    }

    #[test]
    fn same_named_top_folders_show_where_they_are() {
        let p = |s: &str| PathBuf::from(if cfg!(windows) { format!("C:{s}") } else { s.to_string() });
        let tops = vec![("Notes".to_string(), p("/work/a/Notes")), ("notes".into(), p("/home/b/Notes")), ("Docs".into(), p("/work/Docs")), ("Notes".into(), p("/home/a/Notes"))];
        let hint = |path: &str| super::top_hint(&tops, &p(path));
        assert_eq!(hint("/home/b/Notes").as_deref(), Some("b"));
        assert_eq!(hint("/work/a/Notes"), Some(["work", "a"].iter().collect::<PathBuf>().display().to_string()));
        assert_eq!(hint("/home/a/Notes"), Some(["home", "a"].iter().collect::<PathBuf>().display().to_string()));
        assert_eq!(hint("/work/Docs"), None);
    }

    #[test]
    fn a_file_opens_on_its_own_without_any_folder() {
        let dir = fdl_core::vfs::TestDir::new("omn-loose");
        fdl_core::vfs::create_dir_all(dir.join("lib")).unwrap();
        let file = dir.join("note.md");
        fdl_core::vfs::write(&file, "# Note\n\nfirst\n").unwrap();
        let mut s = SharedStore::with_top_folders(TopFolders::transient());
        assert!(s.active_top().is_none());
        let id = s.open_local(&file).unwrap();
        assert_eq!(s.open_local(&file).unwrap(), id);
        let e = s.list().iter().find(|e| e.id == id).cloned().unwrap();
        assert!(e.meta.local() && e.top == LOOSE_KEY);
        assert_eq!(s.top_of(&id).as_deref(), Some(LOOSE_KEY));
        assert!(!s.set_active(&id) && s.active_top().is_none() && !s.top_rows());
        assert!(s.create().is_err());
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.blocks.push(Block::new(BlockKind::Text, RichText::plain("typed")));
        s.with(Some(&id), |st| st.save_editor_naming_later(&id, &d)).unwrap();
        assert!(fdl_core::vfs::read_to_string(&file).unwrap().contains("typed"));
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        let key = s.add_folder(&dir.join("lib")).unwrap();
        assert_eq!(s.open_local(&file).unwrap(), id);
        let other = dir.join("other.md");
        fdl_core::vfs::write(&other, "other\n").unwrap();
        let o = s.open_local(&other).unwrap();
        assert_eq!(s.top_of(&o).as_deref(), Some(key.as_str()));
        assert!(s.list().iter().any(|e| e.id == id));
    }

    #[test]
    fn a_markdown_page_typed_into_through_both_keeps_everything() { alternate("note.md", "# Note\n\nfirst\n"); }

    #[test]
    fn a_page_typed_into_through_both_keeps_everything() { alternate("Note.xml", "<title>Note</title>\n<p>first</p>\n"); }

    #[test]
    fn without_following_the_save_the_other_merges() {
        let (_o, mut s) = nested("Note.xml", "<title>Note</title>\n<p>first</p>\n");
        let (outer, inner) = ids(&mut s, "Note.xml");
        let mut d = s.load_for_edit(&outer, false).unwrap();
        s.load_for_edit(&inner, false).unwrap();
        d.blocks.push(Block::new(BlockKind::Text, RichText::plain("a")));
        s.with(Some(&outer), |st| st.save_editor_naming_later(&outer, &d)).unwrap();
        d.blocks.push(Block::new(BlockKind::Text, RichText::plain("b")));
        s.with(Some(&inner), |st| st.save_editor_naming_later(&inner, &d)).unwrap();
        let m = s.with(Some(&inner), |st| Ok(st.take_outside_merge(&inner))).unwrap().expect("merged");
        assert_eq!(m.conflicts, 0);
        assert!(m.doc.plain_text().contains('a') && m.doc.plain_text().contains('b'));
    }
    #[test]
    fn an_id_two_folders_hand_out_keeps_its_rows_and_writes_apart() {
        let dir = |n: &str| { let d = fdl_core::vfs::TestDir::new(&format!("omn-shared-{n}")); fdl_core::vfs::create_dir_all(&d).unwrap(); d };
        let (a, b) = (dir("same-a"), dir("same-b"));
        let mut tops = TopFolders::transient();
        let (ka, kb) = (tops.add(&a).unwrap(), tops.add(&b).unwrap());
        for (top, id) in [(&a, "ffffffff-sorts-last"), (&b, "00000000-sorts-first")] {
            let f = top.join(".ohmynote").join("format.json");
            let mut v: serde_json::Value = serde_json::from_slice(&fdl_core::vfs::read(&f).unwrap()).unwrap();
            v["id"] = id.into();
            fdl_core::vfs::write(&f, serde_json::to_vec(&v).unwrap()).unwrap();
        }
        fdl_core::vfs::write(a.join("notes.md"), "# a\n").unwrap();
        let mut s = SharedStore::with_top_folders(tops);
        let shown = s.list();
        let open = shown.iter().find(|e| e.meta.rel == "notes.md").unwrap().id.clone();
        fdl_core::vfs::write(b.join("notes.md"), "# b\n").unwrap();
        let writers = s.begin_relist(std::slice::from_ref(&kb)).unwrap();
        let done = writers.into_iter().map(|(k, n, mut w)| { let e = w.list(); (k, n, w, e) }).collect();
        let rows = s.end_relist(done);
        let ids: std::collections::HashSet<&String> = rows.iter().map(|e| &e.id).collect();
        assert_eq!(ids.len(), rows.len(), "one row per id");
        let at = |k: &str| rows.iter().find(|e| e.top == k && e.meta.rel == "notes.md").map(|e| e.id.clone()).unwrap();
        assert_eq!(at(&ka), open, "the page the windows know keeps its id");
        assert_eq!(s.top_of(&open).as_deref(), Some(ka.as_str()));
        assert_eq!(s.top_of(&at(&kb)).as_deref(), Some(kb.as_str()));
        let mut d = s.load_for_edit(&open, false).unwrap();
        d.blocks = vec![Block::new(BlockKind::Text, RichText::plain("edited in a"))];
        s.save(&open, &d).unwrap();
        let other = at(&kb);
        let mut d = s.load_for_edit(&other, false).unwrap();
        d.blocks = vec![Block::new(BlockKind::Text, RichText::plain("edited in b"))];
        s.save(&other, &d).unwrap();
        let (ta, tb) = (fdl_core::vfs::read_to_string(a.join("notes.md")).unwrap(), fdl_core::vfs::read_to_string(b.join("notes.md")).unwrap());
        assert!(ta.contains("edited in a") && !ta.contains("edited in b"), "{ta}");
        assert!(tb.contains("edited in b") && !tb.contains("edited in a"), "{tb}");
        let again = s.list();
        assert_eq!(again.iter().find(|e| e.top == ka && e.meta.rel == "notes.md").unwrap().id, open);
        assert_eq!(again.iter().find(|e| e.top == kb && e.meta.rel == "notes.md").unwrap().id, other);
    }

    #[test]
    fn a_top_row_carries_the_times_of_what_is_in_it() {
        let dir = |n: &str| { let d = fdl_core::vfs::TestDir::new(&format!("omn-shared-{n}")); fdl_core::vfs::create_dir_all(&d).unwrap(); d };
        let mut tops = TopFolders::transient();
        let (ka, kb, kc) = (tops.add(&dir("times-a")).unwrap(), tops.add(&dir("times-b")).unwrap(), tops.add(&dir("times-c")).unwrap());
        let s = SharedStore::with_top_folders(tops);
        let entry = |key: &str, id: &str, created: u64, modified: u64, opened: u64| Entry {
            id: id.into(), meta: Meta { created, modified, opened, ..Default::default() }, title: id.into(), icon: None,
            body: "".into(), props: None, reminders: vec![], links: vec![], note: None, top: key.into(), tags: vec![], aliases: vec![],
        };
        let rows = s.with_top_rows(vec![
            entry(&ka, "a1", 30, 100, 0), entry(&ka, "a2", 10, 200, 50), entry(&ka, "a3", 0, 0, 0),
            entry(&kb, "b1", 70, 20, 5),
        ]);
        let row = |k: &str| rows.iter().find(|e| e.id == top_row(k)).unwrap();
        let times = |k: &str| { let m = &row(k).meta; (m.created, m.modified, m.opened) };
        assert_eq!(times(&ka), (10, 200, 50), "the oldest created, the newest of the other two");
        assert_eq!(times(&kb), (70, 20, 5));
        assert_eq!(times(&kc), (0, 0, 0), "an empty folder has no time of its own");
        assert_eq!((row(&ka).meta.top_order, row(&kc).meta.top_order), (Some(1), Some(3)), "folders.json's order");
    }

    #[test]
    fn shared_store_switches_vault_and_manages_spaces_and_favorites() {
        let mk = |n: &str| { let d = fdl_core::vfs::TestDir::new(&format!("omn-sh-v-{n}")); fdl_core::vfs::create_dir_all(&d).unwrap(); d.canonical() };
        let (a, b, c) = (mk("a"), mk("b"), mk("c"));
        let mut tops = TopFolders::transient();
        let ka = tops.add(&a).unwrap();
        let mut s = SharedStore::with_top_folders(tops);
        assert!(s.is_fixed());
        assert_eq!(s.primary_top().map(|p| p.0), Some(ka.clone()));
        let (doc_id, _) = s.create().unwrap();
        s.list();
        s.set_space_meta(&ka, SpaceMeta { space_name: Some("Focus".into()), space_color: Some("#4663E6".into()), space_intensity: Some(0.6), ..Default::default() }).unwrap();
        assert_eq!(s.top_spaces()[0].1, "Focus");
        s.set_active_space(Some(ka.clone())).unwrap();
        assert_eq!(s.active_space().as_deref(), Some(ka.as_str()));
        s.add_favorite(FavoriteEntry { folder_key: ka.clone(), doc_id: doc_id.clone(), title: "Note".into(), icon: None }).unwrap();
        s.add_favorite(FavoriteEntry { folder_key: ka.clone(), doc_id: "missing-doc".into(), title: "Gone".into(), icon: None }).unwrap();
        assert_eq!(s.prune_favorites().unwrap(), 1);
        assert!(s.is_favorite(&ka, &doc_id) && !s.is_favorite(&ka, "missing-doc"));
        let detached = s.detach_for_move(&ka).unwrap();
        fdl_core::vault::migrate_vault(Some(&a), &b, fdl_core::vault::SwitchMode::Move).unwrap();
        let relocated = s.finish_relocate(detached, &b).unwrap();
        assert_eq!(relocated, ka);
        assert_eq!(s.primary_top().map(|p| fdl_core::vault::canonical(&p.2)), Some(fdl_core::vault::canonical(&b)));
        assert_eq!(s.space_meta(&ka).unwrap().space_name.as_deref(), Some("Focus"));
        assert!(s.is_favorite(&ka, &doc_id));
        let (kc, promoted) = s.switch_primary_dir(Some(&ka), &c).unwrap();
        assert!(!promoted && kc != ka);
        assert_eq!(s.primary_top().map(|p| fdl_core::vault::canonical(&p.2)), Some(fdl_core::vault::canonical(&c)));
    }

    #[test]
    fn restores_active_space_defers_prune_until_scan_and_rebinds_favorites() {
        let mk = |n: &str| { let d = fdl_core::vfs::TestDir::new(&format!("omn-sh-r5-{n}")); fdl_core::vfs::create_dir_all(&d).unwrap(); d.canonical() };
        let (a, b, moved) = (mk("a"), mk("b"), mk("moved"));
        fdl_core::vfs::write(a.join("plain.md"), "# Plain\n\nhello\n").unwrap();
        let mut tops = TopFolders::transient();
        let ka = tops.add(&a).unwrap();
        let kb = tops.add(&b).unwrap();
        tops.set_active_space(Some(kb.clone())).unwrap();
        let mut s = SharedStore::with_top_folders(tops);
        assert_eq!(s.active_top().as_deref(), Some(kb.as_str()));
        assert_eq!(s.active_space().as_deref(), Some(kb.as_str()));
        let (in_b, _) = s.create().unwrap();
        assert_eq!(s.top_of(&in_b).as_deref(), Some(kb.as_str()));

        let rows = s.list();
        let md_id = rows.iter().find(|e| e.top == ka && e.meta.rel == "plain.md").unwrap().id.clone();
        s.add_favorite(FavoriteEntry { folder_key: ka.clone(), doc_id: md_id.clone(), title: "Plain".into(), icon: None }).unwrap();
        s.add_favorite(FavoriteEntry { folder_key: ka.clone(), doc_id: "stale-id".into(), title: "Stale".into(), icon: None }).unwrap();

        let detached = s.detach_for_move(&ka).unwrap();
        fdl_core::vault::migrate_vault(Some(&a), &moved, fdl_core::vault::SwitchMode::Move).unwrap();
        s.finish_relocate(detached, &moved).unwrap();
        assert_eq!(s.prune_favorites().unwrap(), 0);
        assert!(s.is_favorite(&ka, &md_id));
        s.list();
        assert_eq!(s.prune_favorites().unwrap(), 1);
        assert!(s.is_favorite(&ka, &md_id) && !s.is_favorite(&ka, "stale-id"));

        assert!(s.rebind_favorites(&ka, &kb, std::slice::from_ref(&md_id)));
        assert!(!s.is_favorite(&ka, &md_id) && s.is_favorite(&kb, &md_id));
        assert!(s.update_favorite_meta(&kb, &md_id, "Renamed".into(), Some("star".into())).unwrap());
        let fav = s.favorites().into_iter().find(|f| f.doc_id == md_id).unwrap();
        assert_eq!((fav.folder_key.as_str(), fav.title.as_str(), fav.icon.as_deref()), (kb.as_str(), "Renamed", Some("star")));
        assert_eq!(s.remove_favorites(std::slice::from_ref(&md_id)).unwrap(), 1);
        assert!(!s.is_favorite(&kb, &md_id));
    }
}
