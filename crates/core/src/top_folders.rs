use crate::store::{Entry, Store};
use crate::vfs::PathExt as _;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpaceMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_intensity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_appearance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_doc: Option<String>,
}

impl SpaceMeta {
    pub fn sanitized(mut self) -> Self {
        let trim = |s: Option<String>| s.and_then(|v| { let t = v.trim(); (!t.is_empty()).then(|| t.to_string()) });
        self.space_name = trim(self.space_name);
        self.space_icon = trim(self.space_icon);
        self.space_symbol = trim(self.space_symbol);
        self.space_color = trim(self.space_color);
        self.space_appearance = trim(self.space_appearance);
        self.last_doc = trim(self.last_doc);
        self.space_intensity = self.space_intensity.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteEntry {
    pub folder_key: String,
    pub doc_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DetachedNested {
    pub key: String,
    pub old_path: PathBuf,
    pub rel: PathBuf,
    pub bookmark: Option<String>,
    pub added: u64,
    pub space: SpaceMeta,
}

#[derive(Clone, Debug)]
pub struct DetachedVault {
    pub key: String,
    pub old_path: PathBuf,
    pub index: usize,
    pub bookmark: Option<String>,
    pub added: u64,
    pub space: SpaceMeta,
    pub nested: Vec<DetachedNested>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TopFolderEntry {
    pub key: String,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<String>,
    #[serde(default)]
    pub added: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredFolder {
    #[serde(flatten)]
    entry: TopFolderEntry,
    #[serde(flatten)]
    space: SpaceMeta,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct FolderList {
    v: u32,
    #[serde(default, alias = "roots")]
    folders: Vec<StoredFolder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_space: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    favorites: Vec<FavoriteEntry>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    favorites_hint_dismissed: bool,
}

pub struct TopFolder {
    pub key: String,
    pub path: PathBuf,
    pub store: Option<Store>,
    pub error: Option<String>,
    pub bookmark: Option<String>,
    pub added: u64,
    pub space: SpaceMeta,
}

impl TopFolder {
    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }

    pub fn display_name(&self) -> String {
        self.space.space_name.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| self.name())
    }
}

#[derive(Debug, PartialEq)]
pub enum AddError {
    Open(String),
    TooBroad,
    System,
    Other(String),
}

impl std::fmt::Display for AddError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { AddError::Open(_) => write!(f, "这个文件夹已经打开"), AddError::TooBroad => write!(f, "请分别添加文稿、桌面等文件夹"), AddError::System => write!(f, "请添加存放笔记的文件夹"), AddError::Other(e) => write!(f, "{e}") }
    }
}

#[derive(Debug, PartialEq)]
pub enum RenameError {
    Taken(String),
    Empty,
    Denied,
    Unavailable,
    Fixed,
    Other(String),
}

#[derive(Default)]
pub struct TopFolders {
    pub folders: Vec<TopFolder>,
    owner: HashMap<String, std::sync::Arc<str>>,
    fixed: bool,
    seen: HashMap<String, (u64, HashMap<String, String>)>,
    loose: Option<TopFolder>,
    loose_tmp: Option<crate::vfs::TestDir>,
    active_space: Option<String>,
    favorites: Vec<FavoriteEntry>,
    favorites_hint_dismissed: bool,
}

pub const LOOSE_KEY: &str = "loose-files";

pub fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")).filter(|p| !p.starts_with("UNC\\")) { Some(p) => PathBuf::from(p), None => path }
}

fn canonical(p: &Path) -> PathBuf { plain(p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf())) }

use crate::time::now;

static WEB_LISTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_web_listed() { WEB_LISTED.store(true, std::sync::atomic::Ordering::Relaxed) }
pub fn web_listed() -> bool { WEB_LISTED.load(std::sync::atomic::Ordering::Relaxed) }
#[cfg(target_family = "wasm")]
static WEB_LIST: std::sync::Mutex<Option<Vec<TopFolderEntry>>> = std::sync::Mutex::new(None);

impl TopFolders {
    #[cfg(target_family = "wasm")]
    pub fn set_web(list: Vec<TopFolderEntry>) { *WEB_LIST.lock().unwrap() = Some(list); }

    fn list_file_from(env_folders: Option<&std::ffi::OsStr>, env_home: Option<&std::ffi::OsStr>) -> PathBuf {
        if let Some(f) = env_folders.filter(|s| !s.is_empty()) { return PathBuf::from(f); }
        if let Some(h) = env_home.filter(|s| !s.is_empty()) { return PathBuf::from(h).join(".ohmynote").join("folders.json"); }
        #[cfg(test)]
        panic!("TopFolders::list_file called in test without OH_MY_NOTES_FOLDERS or OH_MY_NOTES_HOME");
        #[cfg(not(test))]
        crate::app_dirs::config_root().join("folders.json")
    }

    pub fn list_file() -> PathBuf {
        let env_folders = crate::app_dirs::env_os("OH_MY_NOTES_FOLDERS", "OH_MY_NOTE_FOLDERS");
        let env_home = crate::app_dirs::env_os("OH_MY_NOTES_HOME", "OH_MY_NOTE_HOME");
        Self::list_file_from(env_folders.as_deref(), env_home.as_deref())
    }

    pub fn has_saved_list() -> bool {
        Self::list_file().fs_exists() || Self::old_list_file().is_some_and(|p| p.fs_exists())
    }

    fn old_list_file() -> Option<PathBuf> {
        if crate::app_dirs::folders_env().is_some() || crate::app_dirs::home_env().is_some() { return None; }
        #[cfg(test)]
        panic!("TopFolders::old_list_file called in test without OH_MY_NOTES_FOLDERS or OH_MY_NOTES_HOME");
        #[cfg(not(test))]
        Some(crate::app_dirs::config_root().join("roots.json"))
    }

    fn read_folder_list(path: &Path) -> Option<FolderList> {
        let mut list: FolderList = serde_json::from_slice(&crate::vfs::read(path).ok()?).ok()?;
        for f in &mut list.folders {
            f.entry.path = crate::paths::rehome(std::mem::take(&mut f.entry.path));
            f.space = std::mem::take(&mut f.space).sanitized();
        }
        Some(list)
    }

    fn read_list(path: &Path) -> Option<Vec<TopFolderEntry>> {
        Self::read_folder_list(path).map(|f| f.folders.into_iter().map(|s| s.entry).collect())
    }

    fn stored_list_safe() -> Option<FolderList> {
        if cfg!(test) && crate::app_dirs::folders_env().is_none() && crate::app_dirs::home_env().is_none() { return None; }
        Self::read_folder_list(&Self::list_file()).or_else(|| Self::old_list_file().and_then(|p| Self::read_folder_list(&p)))
    }

    pub fn find_space_for_dir(dir: &Path) -> Option<(String, String)> {
        let target = canonical(dir);
        let list = Self::stored_list_safe()?;
        list.folders.into_iter().find(|s| canonical(&s.entry.path) == target).map(|s| {
            let name = s
                .space
                .space_name
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    s.entry
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            (s.entry.key, name)
        })
    }

    pub fn entries() -> (Vec<TopFolderEntry>, bool) {
        if crate::app_dirs::folders_env().is_some() {
            if let Some(v) = Self::read_list(&Self::list_file()) { return (v, false); }
            let home = crate::app_dirs::home_env().map(|path| TopFolderEntry { key: new_key(), path, bookmark: None, added: now() });
            return (home.into_iter().collect(), false);
        }
        if let Some(path) = crate::app_dirs::home_env() {
            return (vec![TopFolderEntry { key: crate::store::library_key(&path), path, bookmark: None, added: 0 }], true);
        }
        #[cfg(target_family = "wasm")]
        if let Some(v) = WEB_LIST.lock().unwrap().clone() { return (v, true); }
        if web_listed() { return (Self::read_list(&Self::list_file()).unwrap_or_default(), false); }
        if cfg!(target_family = "wasm") {
            let path = Store::default_dir();
            return (vec![TopFolderEntry { key: crate::store::library_key(&path), path, bookmark: None, added: 0 }], true);
        }
        if let Some(v) = Self::read_list(&Self::list_file()) { return (v, false); }
        if let Some(v) = Self::old_list_file().and_then(|p| Self::read_list(&p)) { return (v, false); }
        (Self::from_legacy(), false)
    }

    fn from_legacy_with(lib: PathBuf, remembered: Option<PathBuf>) -> Vec<TopFolderEntry> {
        let explicit = remembered.is_some_and(|r| canonical(&r) == canonical(&lib));
        let mut out = vec![];
        if Store::is_library(&lib) || (explicit && lib.fs_is_dir()) {
            out.push(TopFolderEntry { key: new_key(), path: lib.clone(), bookmark: None, added: now() });
            for dir in Store::legacy_mounts(&lib) {
                if dir.fs_is_dir() && !out.iter().any(|e: &TopFolderEntry| e.path == dir) { out.push(TopFolderEntry { key: new_key(), path: dir, bookmark: None, added: now() }); }
            }
        }
        out
    }

    fn from_legacy() -> Vec<TopFolderEntry> {
        Self::from_legacy_with(Store::legacy_dir(), Store::remembered_dir())
    }

    pub fn open(entries: Vec<TopFolderEntry>, fixed: bool) -> Self {
        let legacy = Store::legacy_dir();
        Self::open_with(entries, fixed, |e| if e.path == legacy && e.path.fs_is_dir() { Store::open_library_as(e.path.clone(), &e.key) } else { Store::open_top_folder_as(&e.path, &e.key) })
    }

    pub fn open_with(entries: Vec<TopFolderEntry>, fixed: bool, mut open: impl FnMut(&TopFolderEntry) -> Result<Store>) -> Self {
        let stored = (!fixed).then(Self::stored_list_safe).flatten();
        let mut tops = TopFolders { fixed, ..Default::default() };
        if let Some(list) = &stored {
            tops.active_space = list.active_space.clone();
            tops.favorites = list.favorites.clone();
            tops.favorites_hint_dismissed = list.favorites_hint_dismissed;
        }
        for e in entries {
            let space = stored.as_ref().and_then(|l| l.folders.iter().find(|s| s.entry.key == e.key).map(|s| s.space.clone())).unwrap_or_default();
            let store = open(&e);
            tops.push_with_meta(e.key, e.path, e.bookmark, e.added, space, store, false);
        }
        tops
    }

    pub fn load() -> Self {
        let (entries, fixed) = Self::entries();
        let first = !fixed && !Self::list_file().fs_exists();
        let mut tops = Self::open(entries, fixed);
        if !fixed && Store::is_library(&Self::loose_dir()) { let _ = tops.loose_store(); }
        if first && (!tops.folders.is_empty() || Self::old_list_file().is_some_and(|p| p.fs_exists())) { let _ = tops.save(); }
        tops
    }

    pub fn is_fixed(&self) -> bool { self.fixed }

    fn open_store_dedup(&self, store: Result<Store>) -> (Option<Store>, Option<String>) {
        match store {
            Ok(mut s) => {
                let open: Vec<&Store> = self.folders.iter().filter_map(|r| r.store.as_ref()).collect();
                let lib = s.library_id();
                if !lib.is_empty() && open.iter().any(|o| o.library_id() == lib) && let Err(e) = s.renew_library_id() { s.warnings.push(format!("{e}")); }
                (Some(s), None)
            }
            Err(e) => (None, Some(e.to_string())),
        }
    }

    fn push_with_meta(&mut self, key: String, path: PathBuf, bookmark: Option<String>, added: u64, space: SpaceMeta, store: Result<Store>, newcomer: bool) {
        let (store, error) = self.open_store_dedup(store);
        self.folders.push(TopFolder { key: key.clone(), path, store, error, bookmark, added, space: space.sanitized() });
        self.separate(&key, |_, k| newcomer && k != key);
    }

    fn push(&mut self, key: String, path: PathBuf, store: Result<Store>, newcomer: bool) {
        self.push_with_meta(key, path, None, now(), SpaceMeta::default(), store, newcomer);
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        let f = FolderList {
            v: 1,
            folders: self.folders.iter().map(|r| StoredFolder {
                entry: TopFolderEntry { key: r.key.clone(), path: r.path.clone(), bookmark: r.bookmark.clone(), added: r.added },
                space: r.space.clone(),
            }).collect(),
            active_space: self.active_space.clone(),
            favorites: self.favorites.clone(),
            favorites_hint_dismissed: self.favorites_hint_dismissed,
        };
        if let Some(p) = path.parent() { crate::vfs::create_dir_all(p)?; }
        crate::store::write_atomic(path, &serde_json::to_vec_pretty(&f)?)
    }

    pub fn save(&self) -> Result<()> {
        if self.fixed { return Ok(()); }
        self.save_to(&Self::list_file())?;
        if let Some(r) = self.folders.iter().find(|r| r.store.is_some()) { let _ = Store::remember_dir(r.path.clone()); }
        else { Store::clear_remembered_dir(); }
        Ok(())
    }

    pub fn classify_path(dir: &Path) -> std::result::Result<PathBuf, AddError> {
        if disk_root(dir) { return Err(AddError::TooBroad); }
        let dir = canonical(dir);
        if disk_or_home(&dir) { return Err(AddError::TooBroad); }
        if system_folder(&dir) { return Err(AddError::System); }
        Ok(dir)
    }

    pub fn check(&self, dir: &Path) -> std::result::Result<PathBuf, AddError> {
        let dir = Self::classify_path(dir)?;
        match self.folders.iter().find(|r| canonical(&r.path) == dir) { Some(r) => Err(AddError::Open(r.key.clone())), None => Ok(dir) }
    }

    pub fn set_default(&mut self, key: &str) -> Result<bool> {
        let Some(idx) = self.folders.iter().position(|r| r.key == key && r.store.is_some()) else { return Ok(false) };
        if idx == 0 { return Ok(false); }
        let f = self.folders.remove(idx);
        self.folders.insert(0, f);
        self.save()?;
        Ok(true)
    }

    pub fn relocate_to(&mut self, old_key: &str, dir: &Path) -> std::result::Result<(String, bool), AddError> {
        let dir = Self::classify_path(dir)?;
        if let Some(idx) = self.folders.iter().position(|r| canonical(&r.path) == dir) {
            return Ok((self.folders[idx].key.clone(), true));
        }
        let key = new_key();
        let store = Store::open_top_folder_as(&dir, &key).map_err(|e| AddError::Other(e.to_string()))?;
        let mut insert_at = self.folders.len();
        let mut space = SpaceMeta::default();
        if let Some(pos) = self.folders.iter().position(|r| r.key == old_key) {
            if let Some(s) = self.store(old_key) { let _ = s.flush_view_state(); }
            let removed = self.folders.remove(pos);
            insert_at = pos;
            space = removed.space;
            space.last_doc = None;
            self.seen.remove(old_key);
            self.owner.retain(|_, k| k.as_ref() != old_key);
            if self.active_space.as_deref() == Some(old_key) { self.active_space = Some(key.clone()); }
            self.favorites.retain(|f| f.folder_key != old_key);
        }
        let (store, error) = self.open_store_dedup(Ok(store));
        let at = insert_at.min(self.folders.len());
        self.folders.insert(at, TopFolder { key: key.clone(), path: dir, store, error, bookmark: None, added: now(), space: space.sanitized() });
        self.separate(&key, |_, k| k != key);
        self.save().map_err(|e| AddError::Other(e.to_string()))?;
        Ok((key, false))
    }

    pub fn reload_from_file(&mut self, path: &Path) -> Result<bool> {
        self.reload_from_file_with(path, true)
    }

    fn reload_from_file_with(&mut self, path: &Path, flush: bool) -> Result<bool> {
        let Some(list) = Self::read_folder_list(path) else { return Ok(false) };
        if flush {
            for r in &mut self.folders {
                if let Some(s) = r.store.as_mut() { let _ = s.flush_view_state(); }
            }
        }
        self.folders.clear();
        self.seen.clear();
        self.owner.clear();
        self.active_space = list.active_space;
        self.favorites = list.favorites;
        self.favorites_hint_dismissed = list.favorites_hint_dismissed;
        for sf in list.folders {
            let store = Store::open_top_folder_as(&sf.entry.path, &sf.entry.key);
            self.push_with_meta(sf.entry.key, sf.entry.path, sf.entry.bookmark, sf.entry.added, sf.space, store, false);
        }
        if !self.fixed {
            if let Some(r) = self.folders.iter().find(|r| r.store.is_some()) { let _ = Store::remember_dir(r.path.clone()); }
            else { Store::clear_remembered_dir(); }
        }
        Ok(true)
    }

    pub fn reload_from_disk(&mut self) -> Result<bool> {
        if self.fixed { return Ok(false); }
        self.reload_from_file_with(&Self::list_file(), true)
    }

    pub fn reload_from_disk_after_restore(&mut self) -> Result<bool> {
        if self.fixed { return Ok(false); }
        self.reload_from_file_with(&Self::list_file(), false)
    }

    pub fn reopen_stores(&mut self) {
        let legacy = Store::legacy_dir();
        let entries: Vec<(String, PathBuf, Option<String>, u64, SpaceMeta)> = self
            .folders
            .drain(..)
            .map(|r| (r.key, r.path, r.bookmark, r.added, r.space))
            .collect();
        self.seen.clear();
        self.owner.clear();
        for (key, path, bookmark, added, space) in entries {
            let store = if path == legacy && path.fs_is_dir() {
                Store::open_library_as(path.clone(), &key)
            } else {
                Store::open_top_folder_as(&path, &key)
            };
            self.push_with_meta(key, path, bookmark, added, space, store, false);
        }
    }

    pub fn switch_primary(&mut self, old_key: Option<&str>, dir: &Path) -> std::result::Result<(String, bool), AddError> {
        let dir = Self::classify_path(dir)?;
        if let Some(idx) = self.folders.iter().position(|r| canonical(&r.path) == dir) {
            let key = self.folders[idx].key.clone();
            if idx > 0 {
                let f = self.folders.remove(idx);
                self.folders.insert(0, f);
                self.save().map_err(|e| AddError::Other(e.to_string()))?;
            }
            return Ok((key, true));
        }
        let key = new_key();
        let store = Store::open_top_folder_as(&dir, &key).map_err(|e| AddError::Other(e.to_string()))?;
        if let Some(ok) = old_key {
            if let Some(s) = self.store(ok) { let _ = s.flush_view_state(); }
            self.folders.retain(|r| r.key != ok);
            self.seen.remove(ok);
            self.owner.retain(|_, k| k.as_ref() != ok);
            if self.active_space.as_deref() == Some(ok) { self.active_space = Some(key.clone()); }
            self.favorites.retain(|f| f.folder_key != ok);
        }
        let (store, error) = self.open_store_dedup(Ok(store));
        self.folders.insert(0, TopFolder { key: key.clone(), path: dir, store, error, bookmark: None, added: now(), space: SpaceMeta::default() });
        self.separate(&key, |_, k| k != key);
        self.save().map_err(|e| AddError::Other(e.to_string()))?;
        Ok((key, false))
    }

    pub fn detach_for_move(&mut self, key: &str) -> Option<DetachedVault> {
        let index = self.folders.iter().position(|r| r.key == key)?;
        let old_path = self.folders[index].path.clone();
        let old_canon = canonical(&old_path);
        let nested_keys: Vec<(String, PathBuf)> = self.folders.iter()
            .filter(|r| r.key != key)
            .filter_map(|r| {
                let c = canonical(&r.path);
                let rel = c.strip_prefix(&old_canon).ok()?;
                (!rel.as_os_str().is_empty()).then(|| (r.key.clone(), rel.to_path_buf()))
            })
            .collect();
        if let Some(s) = self.store(key) { let _ = s.flush_view_state(); }
        crate::writers::flush(&old_path);
        crate::objects::close(&old_path);
        crate::objects::settle(&old_path);
        for (nk, _) in &nested_keys {
            if let Some(p) = self.folder(nk).map(|r| r.path.clone()) {
                if let Some(s) = self.store(nk) { let _ = s.flush_view_state(); }
                crate::writers::flush(&p);
                crate::objects::close(&p);
                crate::objects::settle(&p);
            }
        }
        let primary = self.folders.remove(index);
        self.seen.remove(key);
        self.owner.retain(|_, k| k.as_ref() != key);
        let mut nested = vec![];
        for (nk, rel) in nested_keys {
            if let Some(pos) = self.folders.iter().position(|r| r.key == nk) {
                let f = self.folders.remove(pos);
                self.seen.remove(&nk);
                self.owner.retain(|_, k| k.as_ref() != nk);
                nested.push(DetachedNested { key: f.key, old_path: f.path, rel, bookmark: f.bookmark, added: f.added, space: f.space });
            }
        }
        Some(DetachedVault { key: primary.key, old_path: primary.path, index, bookmark: primary.bookmark, added: primary.added, space: primary.space, nested })
    }

    pub fn finish_relocate(&mut self, detached: DetachedVault, new_path: &Path) -> Result<String> {
        let new_path = canonical(new_path);
        let key = detached.key.clone();
        let store = Store::open_top_folder_as(&new_path, &key)?;
        let (store, error) = self.open_store_dedup(Ok(store));
        let at = detached.index.min(self.folders.len());
        self.folders.insert(at, TopFolder { key: key.clone(), path: new_path.clone(), store, error, bookmark: detached.bookmark, added: detached.added, space: detached.space });
        for n in detached.nested {
            let np = new_path.join(&n.rel);
            let st = Store::open_top_folder_as(&np, &n.key);
            self.push_with_meta(n.key, np, n.bookmark, n.added, n.space, st, false);
        }
        self.owner.clear();
        self.separate(&key, |_, k| k != key);
        self.save()?;
        Ok(key)
    }

    pub fn restore_after_failed_move(&mut self, detached: DetachedVault) {
        let store = Store::open_top_folder_as(&detached.old_path, &detached.key);
        let (store, error) = self.open_store_dedup(store);
        let at = detached.index.min(self.folders.len());
        self.folders.insert(at, TopFolder { key: detached.key, path: detached.old_path, store, error, bookmark: detached.bookmark, added: detached.added, space: detached.space });
        for n in detached.nested {
            let st = Store::open_top_folder_as(&n.old_path, &n.key);
            self.push_with_meta(n.key, n.old_path, n.bookmark, n.added, n.space, st, false);
        }
        self.owner.clear();
    }

    pub fn add(&mut self, dir: &Path) -> std::result::Result<String, AddError> {
        let dir = self.check(dir)?;
        let key = new_key();
        let store = Store::open_top_folder_as(&dir, &key).map_err(|e| AddError::Other(e.to_string()))?;
        self.push(key.clone(), dir, Ok(store), true);
        self.save().map_err(|e| AddError::Other(e.to_string()))?;
        Ok(key)
    }

    pub fn create(&mut self, dir: &Path) -> std::result::Result<String, AddError> {
        crate::vfs::create_dir_all(dir).map_err(|e| AddError::Other(e.to_string()))?;
        self.add(dir)
    }

    pub fn listed_now() -> Option<Vec<TopFolderEntry>> { Self::read_list(&Self::list_file()) }

    pub fn changed_elsewhere(&self, now: &[TopFolderEntry]) -> (Vec<TopFolderEntry>, Vec<String>) {
        if self.fixed { return (vec![], vec![]); }
        let relocated = |r: &TopFolder| now.iter().find(|e| e.key == r.key).is_some_and(|e| canonical(&e.path) != canonical(&r.path));
        let added = now.iter().filter(|e| match self.folder(&e.key) { None => true, Some(r) => canonical(&r.path) != canonical(&e.path) }).cloned().collect();
        let removed = self.folders.iter().filter(|r| !now.iter().any(|e| e.key == r.key) || relocated(r)).map(|r| r.key.clone()).collect();
        (added, removed)
    }

    pub fn adopt(&mut self, e: TopFolderEntry) {
        if self.folder(&e.key).is_some() { return; }
        let space = (!self.fixed).then(Self::stored_list_safe).flatten()
            .and_then(|l| l.folders.into_iter().find(|s| s.entry.key == e.key).map(|s| s.space))
            .unwrap_or_default();
        let store = Store::open_top_folder_as(&e.path, &e.key);
        self.push_with_meta(e.key, e.path, e.bookmark, e.added, space, store, true);
    }

    pub fn drop_quiet(&mut self, key: &str) {
        self.folders.retain(|r| r.key != key);
        self.seen.remove(key);
        self.owner.retain(|_, k| k.as_ref() != key);
    }

    pub fn space_meta(&self, key: &str) -> Option<&SpaceMeta> {
        self.folder(key).map(|r| &r.space)
    }

    pub fn set_space_meta(&mut self, key: &str, meta: SpaceMeta) -> Result<bool> {
        let Some(r) = self.folders.iter_mut().find(|r| r.key == key) else { return Ok(false) };
        let clean = meta.sanitized();
        if r.space == clean { return Ok(true); }
        r.space = clean;
        self.save()?;
        Ok(true)
    }

    pub fn update_space_meta(&mut self, key: &str, f: impl FnOnce(&mut SpaceMeta)) -> Result<bool> {
        let Some(r) = self.folders.iter_mut().find(|r| r.key == key) else { return Ok(false) };
        let mut next = r.space.clone();
        f(&mut next);
        let clean = next.sanitized();
        if r.space == clean { return Ok(true); }
        r.space = clean;
        self.save()?;
        Ok(true)
    }

    pub fn set_space_last_doc(&mut self, key: &str, doc_id: Option<String>) -> Result<bool> {
        self.update_space_meta(key, |m| m.last_doc = doc_id)
    }

    pub fn active_space(&self) -> Option<&str> {
        self.active_space.as_deref()
            .filter(|k| self.folders.iter().any(|r| r.key == *k))
            .or_else(|| self.first().map(|r| r.key.as_str()))
    }

    pub fn set_active_space(&mut self, key: Option<String>) -> Result<()> {
        let next = key.filter(|k| self.folders.iter().any(|r| r.key == *k));
        if self.active_space == next { return Ok(()); }
        self.active_space = next;
        self.save()
    }

    pub fn favorites(&self) -> &[FavoriteEntry] { &self.favorites }

    pub fn is_favorite(&self, folder_key: &str, doc_id: &str) -> bool {
        self.favorites.iter().any(|f| f.folder_key == folder_key && f.doc_id == doc_id)
    }

    pub fn add_favorite(&mut self, entry: FavoriteEntry) -> Result<bool> {
        if let Some(existing) = self.favorites.iter_mut().find(|f| f.folder_key == entry.folder_key && f.doc_id == entry.doc_id) {
            if existing.title != entry.title || existing.icon != entry.icon {
                existing.title = entry.title;
                existing.icon = entry.icon;
                self.save()?;
            }
            return Ok(false);
        }
        self.favorites.push(entry);
        self.save()?;
        Ok(true)
    }

    pub fn remove_favorite(&mut self, folder_key: &str, doc_id: &str) -> Result<bool> {
        let before = self.favorites.len();
        self.favorites.retain(|f| !(f.folder_key == folder_key && f.doc_id == doc_id));
        if self.favorites.len() == before { return Ok(false); }
        self.save()?;
        Ok(true)
    }

    pub fn reorder_favorite(&mut self, folder_key: &str, doc_id: &str, to_index: usize) -> Result<bool> {
        let Some(from) = self.favorites.iter().position(|f| f.folder_key == folder_key && f.doc_id == doc_id) else { return Ok(false) };
        let to = to_index.min(self.favorites.len().saturating_sub(1));
        if from == to { return Ok(false); }
        let item = self.favorites.remove(from);
        self.favorites.insert(to, item);
        self.save()?;
        Ok(true)
    }

    pub fn update_favorite_meta(&mut self, folder_key: &str, doc_id: &str, title: String, icon: Option<String>) -> Result<bool> {
        let Some(existing) = self.favorites.iter_mut().find(|f| f.folder_key == folder_key && f.doc_id == doc_id) else { return Ok(false) };
        if existing.title == title && existing.icon == icon { return Ok(false); }
        existing.title = title;
        existing.icon = icon;
        self.save()?;
        Ok(true)
    }

    pub fn rebind_favorites(&mut self, from_key: &str, to_key: &str, doc_ids: &[String]) -> bool {
        if from_key == to_key || doc_ids.is_empty() { return false; }
        let ids: HashSet<&str> = doc_ids.iter().map(String::as_str).collect();
        let mut target_ids: HashSet<String> = self.favorites
            .iter()
            .filter(|f| f.folder_key == to_key)
            .map(|f| f.doc_id.clone())
            .collect();
        let mut changed = false;
        let mut kept = Vec::with_capacity(self.favorites.len());
        for mut f in std::mem::take(&mut self.favorites) {
            if f.folder_key == from_key && ids.contains(f.doc_id.as_str()) {
                changed = true;
                if target_ids.insert(f.doc_id.clone()) {
                    f.folder_key = to_key.to_string();
                    kept.push(f);
                }
            } else {
                kept.push(f);
            }
        }
        self.favorites = kept;
        if changed { let _ = self.save(); }
        changed
    }

    pub fn prune_favorites(&mut self, exists: impl Fn(&str, &str) -> bool) -> Result<usize> {
        let before = self.favorites.len();
        let folder_keys: HashSet<String> = self.folders.iter().map(|r| r.key.clone()).collect();
        self.favorites.retain(|f| folder_keys.contains(&f.folder_key) && exists(&f.folder_key, &f.doc_id));
        let pruned = before - self.favorites.len();
        if pruned > 0 { self.save()?; }
        Ok(pruned)
    }

    pub fn favorites_hint_dismissed(&self) -> bool { self.favorites_hint_dismissed }

    pub fn set_favorites_hint_dismissed(&mut self, dismissed: bool) -> Result<()> {
        if self.favorites_hint_dismissed == dismissed { return Ok(()); }
        self.favorites_hint_dismissed = dismissed;
        self.save()
    }

    pub fn transient() -> Self { TopFolders { fixed: true, ..Default::default() } }

    pub fn nests(&self) -> bool {
        let open: Vec<&Path> = self.folders.iter().filter(|r| r.store.is_some()).map(|r| r.path.as_path()).collect();
        open.iter().any(|a| open.iter().any(|b| a != b && b.starts_with(a)))
    }

    pub fn follow_moves(&mut self) -> Vec<String> {
        if !self.nests() { self.seen.clear(); return vec![]; }
        let abs = |top: &Path, rel: &str| rel.split('/').filter(|p| !p.is_empty()).fold(top.to_path_buf(), |p, s| p.join(s));
        let mut moves: Vec<(String, PathBuf, PathBuf)> = vec![];
        for r in &self.folders {
            let Some(s) = &r.store else { continue };
            let Some((n, was)) = self.seen.get(&r.key) else { continue };
            if *n == s.writes() { continue; }
            let now = s.paths();
            for (id, old) in was { if let Some(new) = now.get(id).filter(|n| *n != old) { moves.push((r.key.clone(), abs(s.top_dir(), old), abs(s.top_dir(), new))); } }
        }
        let mut moved = vec![];
        if !moves.is_empty() {
            for r in self.folders.iter_mut() {
                let Some(to) = moves.iter().filter(|(k, _, _)| *k != r.key).find_map(|(_, a, b)| r.path.strip_prefix(a).ok().map(|rest| if rest.as_os_str().is_empty() { b.clone() } else { b.join(rest) })) else { continue };
                if to == r.path { continue; }
                r.path = to.clone();
                if let Some(s) = r.store.as_mut() { s.moved_to(to); }
                moved.push(r.key.clone());
            }
            for k in moved.clone() { self.retry(&k); }
            for r in self.folders.iter_mut() {
                let Some(s) = r.store.as_mut() else { continue };
                let top = s.top_dir().to_path_buf();
                let mine: Vec<(PathBuf, PathBuf)> = moves.iter().filter(|(k, a, b)| *k != r.key && (a.starts_with(&top) || b.starts_with(&top))).map(|(_, a, b)| (a.clone(), b.clone())).collect();
                if let Err(e) = s.follow_paths(&mine) { s.warnings.push(format!("{e}")); }
            }
            if !moved.is_empty() { let _ = self.save(); }
        }
        for r in &self.folders {
            let Some(s) = &r.store else { continue };
            if self.seen.get(&r.key).is_none_or(|(n, _)| *n != s.writes()) { self.seen.insert(r.key.clone(), (s.writes(), s.paths())); }
        }
        moved
    }

    pub fn take_within(&mut self, dirs: &[PathBuf]) -> Vec<TopFolderEntry> {
        let within = |p: &Path| dirs.iter().any(|d| p.starts_with(d) || canonical(p).starts_with(canonical(d)));
        let out: Vec<TopFolderEntry> = self.folders.iter().filter(|r| within(&r.path)).map(|r| TopFolderEntry { key: r.key.clone(), path: r.path.clone(), bookmark: r.bookmark.clone(), added: r.added }).collect();
        for e in &out { if let Some(s) = self.store(&e.key) { let _ = s.flush_view_state(); } let _ = self.remove(&e.key); }
        out
    }

    pub fn put_back(&mut self, entries: Vec<TopFolderEntry>) {
        for e in entries { self.adopt(e); }
        let _ = self.save();
    }

    pub fn remove(&mut self, key: &str) -> Result<()> {
        self.folders.retain(|r| r.key != key);
        self.seen.remove(key);
        self.owner.retain(|_, k| k.as_ref() != key);
        if self.active_space.as_deref() == Some(key) { self.active_space = None; }
        self.favorites.retain(|f| f.folder_key != key);
        self.save()
    }

    pub fn lose(&mut self, key: &str, why: String) {
        if let Some(r) = self.folders.iter_mut().find(|r| r.key == key) { r.store = None; r.error = Some(why); }
    }

    pub fn retry(&mut self, key: &str) {
        let Some(r) = self.folders.iter_mut().find(|r| r.key == key && r.store.is_none()) else { return };
        match Store::open_top_folder_as(&r.path, &r.key) { Ok(s) => { r.store = Some(s); r.error = None; } Err(e) => r.error = Some(e.to_string()) }
    }

    pub fn rename(&mut self, key: &str, name: &str) -> std::result::Result<PathBuf, RenameError> {
        if self.folder(key).is_none_or(|r| r.store.is_none()) { return Err(RenameError::Unavailable); }
        if !self.can_rename(key) { return Err(RenameError::Fixed); }
        let r = self.folders.iter_mut().find(|r| r.key == key).ok_or(RenameError::Unavailable)?;
        let store = r.store.as_mut().ok_or(RenameError::Unavailable)?;
        if name.trim().is_empty() { return Err(RenameError::Empty); }
        let name = crate::store::file_name_for(name.trim());
        let to = r.path.with_file_name(&name);
        if to == r.path { return Ok(to); }
        let same = |a: &Path, b: &Path| a.file_name().map(|n| n.to_string_lossy().to_lowercase()) == b.file_name().map(|n| n.to_string_lossy().to_lowercase()) && canonical(a) == canonical(b);
        if crate::vfs::symlink_metadata(&to).is_ok() && !same(&r.path, &to) { return Err(RenameError::Taken(name)); }
        store.flush_view_state().map_err(|e| RenameError::Other(e.to_string()))?;
        crate::vfs::rename(&r.path, &to).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => RenameError::Denied,
            std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::DirectoryNotEmpty => RenameError::Taken(name.clone()),
            _ => RenameError::Other(e.to_string()),
        })?;
        store.moved_to(to.clone());
        let was_default = follows_default(&r.path, &Store::legacy_dir());
        r.path = to.clone();
        if was_default && crate::app_dirs::home_env().is_none() { let _ = Store::remember_dir(to.clone()); }
        let _ = self.save();
        Ok(to)
    }

    pub fn can_rename(&self, key: &str) -> bool {
        let started_on = if cfg!(test) || crate::app_dirs::folders_env().is_some() { None } else { crate::app_dirs::home_env() };
        self.can_rename_beside(key, started_on.as_deref())
    }

    fn can_rename_beside(&self, key: &str, started_on: Option<&Path>) -> bool {
        let Some(r) = self.folder(key).filter(|r| r.store.is_some()) else { return false };
        if cfg!(target_family = "wasm") { return web_listed() && r.path.starts_with("/Cloud") && r.path.parent() == Some(Path::new("/Cloud")); }
        if started_on.is_some_and(|h| canonical(h) == canonical(&r.path)) { return false; }
        let system = [dirs::home_dir(), dirs::desktop_dir(), dirs::document_dir(), dirs::download_dir(), dirs::picture_dir(), dirs::audio_dir(), dirs::video_dir(), dirs::public_dir()];
        r.path.parent().is_some() && !system.into_iter().flatten().any(|d| canonical(&d) == canonical(&r.path))
    }

    pub fn arrange(&mut self, keys: &[String]) -> Result<()> {
        let at = |k: &str| keys.iter().position(|x| x == k).unwrap_or(keys.len());
        self.folders.sort_by_key(|r| at(&r.key));
        self.save()
    }

    pub fn folder(&self, key: &str) -> Option<&TopFolder> { self.folders.iter().find(|r| r.key == key) }

    pub fn keeps_name(&self, key: &str) -> bool { self.folder(key).is_some_and(|r| r.store.is_some()) && !self.can_rename(key) }

    pub fn first(&self) -> Option<&TopFolder> { self.folders.iter().find(|r| r.store.is_some()) }

    pub fn quick_note_folder(&self, chosen: &str) -> Option<&TopFolder> {
        self.folders.iter().find(|r| r.key == chosen && r.store.is_some()).or_else(|| self.first())
    }

    pub fn owner(&mut self, id: &str) -> Option<String> {
        if let Some(k) = self.owner.get(id) { return Some(k.to_string()); }
        let k = self.folders.iter().chain(&self.loose).find(|r| r.store.as_ref().is_some_and(|s| s.has(id)))?.key.clone();
        self.owner.insert(id.to_string(), k.as_str().into());
        Some(k)
    }

    pub fn store_of(&mut self, id: &str) -> Option<&mut Store> {
        let key = self.owner(id)?;
        self.store(&key)
    }

    pub fn store(&mut self, key: &str) -> Option<&mut Store> { self.folders.iter_mut().chain(&mut self.loose).find(|r| r.key == key)?.store.as_mut() }

    pub fn loose_dir() -> PathBuf { crate::app_dirs::local_root().join(LOOSE_KEY) }

    pub fn loose_store(&mut self) -> Result<&mut Store> {
        if self.loose.is_none() {
            let dir = if self.fixed || cfg!(test) { self.loose_tmp.insert(crate::vfs::TestDir::new("oh-my-notes-loose")).to_path_buf() } else { Self::loose_dir() };
            crate::vfs::create_dir_all(&dir)?;
            let store = Store::open_at_as(dir.clone(), LOOSE_KEY)?;
            self.loose = Some(TopFolder { key: LOOSE_KEY.into(), path: dir, store: Some(store), error: None, bookmark: None, added: 0, space: SpaceMeta::default() });
        }
        self.loose.as_mut().and_then(|r| r.store.as_mut()).ok_or_else(|| anyhow::anyhow!("还没有打开任何文件夹"))
    }

    pub fn local_owner(&self, path: &Path) -> Option<String> {
        let path = canonical(path);
        self.folders.iter().chain(&self.loose).find(|r| r.store.as_ref().is_some_and(|s| s.ids().any(|id| s.local_path(id).is_some_and(|p| canonical(&p) == path)))).map(|r| r.key.clone())
    }

    pub fn pair(&mut self, a: &str, b: &str) -> Option<(&mut Store, &mut Store)> {
        let (mut x, mut y) = (None, None);
        for r in self.folders.iter_mut() {
            if r.key == a { x = r.store.as_mut(); } else if r.key == b { y = r.store.as_mut(); }
        }
        Some((x?, y?))
    }

    pub fn forget_owners(&mut self) { self.owner.clear(); }

    pub fn folder_of_path(&self, path: &Path) -> Option<&TopFolder> {
        let path = canonical(path);
        self.folders.iter().map(|r| (r, canonical(&r.path))).filter(|(_, p)| path.starts_with(p)).max_by_key(|(_, p)| p.components().count()).map(|(r, _)| r)
    }

    pub fn twins(&self, entries: &[Entry], prefer: &str) -> Vec<bool> {
        let mut out = vec![false; entries.len()];
        let dirs: HashMap<&str, PathBuf> = self.folders.iter().filter(|r| r.store.is_some()).map(|r| (r.key.as_str(), canonical(&r.path))).collect();
        if !dirs.values().any(|a| dirs.values().any(|b| a != b && b.starts_with(a))) { return out; }
        let depth = |k: &str| dirs.get(k).map_or(0, |p| p.components().count());
        let mut kept: HashMap<PathBuf, usize> = HashMap::new();
        for (i, e) in entries.iter().enumerate() {
            let Some(dir) = dirs.get(e.top.as_str()) else { continue };
            if e.meta.local() || e.meta.rel.is_empty() { continue; }
            let at = dir.join(&e.meta.rel);
            let better = |j: usize| { let o = &entries[j]; (e.top == prefer, depth(&e.top)) > (o.top == prefer, depth(&o.top)) };
            match kept.get(&at).copied() {
                None => { kept.insert(at, i); }
                Some(j) if better(j) => { out[j] = true; kept.insert(at, i); }
                Some(_) => out[i] = true,
            }
        }
        out
    }

    pub fn list(&mut self) -> Vec<Entry> { self.list_with(true) }

    pub fn list_with(&mut self, parse: bool) -> Vec<Entry> {
        let was = std::mem::take(&mut self.owner);
        self.list_keeping(parse, |id, k| was.get(id).is_some_and(|o| o.as_ref() == k))
    }

    pub fn list_keeping(&mut self, parse: bool, keep: impl Fn(&str, &str) -> bool) -> Vec<Entry> {
        self.follow_moves();
        let mut out = vec![];
        self.owner.clear();
        for r in self.folders.iter_mut().chain(&mut self.loose) {
            let Some(s) = r.store.as_mut() else { continue };
            let mut rows = s.list_with(None, parse);
            let owner: std::sync::Arc<str> = r.key.as_str().into();
            for e in &mut rows {
                self.owner.insert(e.id.clone(), owner.clone());
                e.top.clone_from(&r.key);
            }
            if out.is_empty() { out = rows; } else { out.append(&mut rows); }
        }
        if !self.follow_moves().is_empty() { return self.list_keeping(parse, keep); }
        if self.separate_all(&keep) { return self.list_keeping(parse, keep); }
        out
    }

    pub fn separate(&mut self, key: &str, keep: impl Fn(&str, &str) -> bool) -> Vec<String> {
        let Some(i) = self.folders.iter().position(|r| r.key == key) else { return vec![] };
        let Some(s) = self.folders[i].store.as_ref() else { return vec![] };
        let mut clash: Vec<(usize, String)> = vec![];
        for (j, r) in self.folders.iter().enumerate() {
            let Some(o) = r.store.as_ref().filter(|_| j != i) else { continue };
            let (few, many) = if s.tree_ids().1 <= o.tree_ids().1 { (s, o) } else { (o, s) };
            let found: Vec<&String> = few.tree_ids().0.filter(|id| many.in_tree(id)).collect();
            let (x, y) = (canonical(&self.folders[i].path), canonical(&r.path));
            let nest = x.starts_with(&y) || y.starts_with(&x);
            let file = |st: &Store, id: &str| st.file_path(id).map(|p| plain(p.fs_canonicalize().unwrap_or(p)));
            clash.extend(found.into_iter().filter(|id| !nest || file(s, id).is_none_or(|f| file(o, id) != Some(f))).map(|id| (j, id.clone())));
        }
        if clash.is_empty() { return vec![] }
        let libs: Vec<String> = self.folders.iter().map(|r| r.store.as_ref().map(Store::library_id).unwrap_or_default()).collect();
        let mut losers: HashMap<usize, HashSet<String>> = HashMap::new();
        for (j, id) in clash {
            let loser = match (keep(&id, &self.folders[i].key), keep(&id, &self.folders[j].key)) {
                (true, false) => j,
                (false, true) => i,
                _ => if (&libs[i], i) > (&libs[j], j) { i } else { j },
            };
            losers.entry(loser).or_default().insert(id);
        }
        let mut out = vec![];
        for (n, ids) in losers {
            let r = &mut self.folders[n];
            let Some(s) = r.store.as_mut() else { continue };
            match s.rekey(&ids) { Ok(true) => out.push(r.key.clone()), Ok(false) => {} Err(e) => s.warnings.push(format!("{e}")) }
        }
        if !out.is_empty() { self.owner.clear(); }
        out
    }

    pub fn separate_all(&mut self, keep: impl Fn(&str, &str) -> bool) -> bool {
        let keys: Vec<String> = self.folders.iter().map(|r| r.key.clone()).collect();
        keys.iter().fold(false, |any, k| !self.separate(k, &keep).is_empty() | any)
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        self.folders.iter_mut().chain(&mut self.loose).filter_map(|r| r.store.as_mut()).flat_map(|s| std::mem::take(&mut s.warnings)).collect()
    }
}

fn new_key() -> String { uuid::Uuid::new_v4().to_string() }

fn disk_root(dir: &Path) -> bool { dir.has_root() && dir.parent().is_none() }
fn disk_or_home(dir: &Path) -> bool { disk_root(dir) || dirs::home_dir().is_some_and(|h| canonical(&h) == dir) }

fn system_folder(dir: &Path) -> bool {
    if cfg!(windows) {
        let (win_root, dirs) = crate::vault::windows_system_roots(|k| std::env::var(k).ok());
        if dirs.iter().any(|s| dir == canonical(s)) || dir.starts_with(canonical(&win_root)) {
            return true;
        }
    } else {
        let system = ["/System", "/Library", "/Applications", "/usr", "/bin", "/sbin", "/etc", "/var", "/private", "/opt", "/dev", "/proc", "/sys", "/boot", "/tmp"];
        if system.iter().any(|s| dir == canonical(Path::new(s))) { return true; }
    }
    dirs::home_dir().is_some_and(|h| [h.join("Library"), h.join("AppData")].iter().any(|l| dir == canonical(l)))
}

pub fn too_broad(dir: &Path) -> bool {
    if disk_root(dir) { return true; }
    let dir = canonical(dir);
    disk_or_home(&dir) || system_folder(&dir)
}

fn follows_default(path: &Path, legacy: &Path) -> bool { path == legacy || canonical(path) == canonical(legacy) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Document, RichText};

    fn tdir(name: &str) -> crate::vfs::TestDir {
        let d = crate::vfs::TestDir::inside(&format!("omn-tops-{name}"), name);
        crate::vfs::create_dir_all(&d).unwrap();
        d.canonical()
    }
    fn dir(name: &str) -> crate::vfs::TestDir {
        let d = crate::vfs::TestDir::new(&format!("omn-tops-{name}"));
        crate::vfs::create_dir_all(&d).unwrap();
        d
    }

    fn doc(t: &str) -> Document { Document { title: RichText::plain(t), ..Default::default() } }

    #[test]
    fn folders_lifecycle_ordering_quick_notes_and_safety_guards() {
        let (a, b, c) = (dir("a"), dir("b"), dir("c"));
        crate::vfs::write(b.join("note.md"), "# note\n").unwrap();
        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let top = if cfg!(windows) { PathBuf::from(r"C:\") } else { PathBuf::from("/") };
        assert_eq!(tops.add(&top), Err(AddError::TooBroad));
        assert!(too_broad(Path::new("/")));
        if let Some(h) = dirs::home_dir() {
            assert_eq!(tops.check(&h), Err(AddError::TooBroad));
            assert_eq!(tops.check(&h.join(".")), Err(AddError::TooBroad));
            assert!(too_broad(&h) && !too_broad(&h.join("Notes")));
        }
        if cfg!(unix) {
            for d in ["/usr", "/etc/", "/private", "/Library", "/Applications"] {
                if Path::new(d).fs_is_dir() { assert_eq!(tops.check(Path::new(d)), Err(AddError::System), "{d}"); }
            }
            if let Some(h) = dirs::home_dir().map(|h| h.join("Library")).filter(|l| l.fs_is_dir()) { assert_eq!(tops.check(&h), Err(AddError::System)); }
            assert!(too_broad(Path::new("/usr")) && too_broad(Path::new("/etc/")) && !too_broad(&a));
        }
        assert_ne!(AddError::System.to_string(), AddError::TooBroad.to_string());

        let [ka, kb, kc] = [&a, &b, &c].map(|d| tops.add(d).unwrap());
        assert!(under(&a, ".ohmynote/format.json").fs_is_file() && under(&b, ".ohmynote/format.json").fs_is_file());
        let made = tops.store(&ka).unwrap().create_from(&doc("in a")).unwrap();
        let list = tops.list();
        assert_eq!((list.iter().find(|e| e.id == made).unwrap().top.as_str(), list.iter().find(|e| e.title == "note").unwrap().top.as_str(), tops.owner(&made).as_deref()), (ka.as_str(), kb.as_str(), Some(ka.as_str())));
        assert_eq!(tops.add(&a), Err(AddError::Open(ka.clone())));
        assert_eq!(tops.add(&a.join(".")), Err(AddError::Open(ka.clone())));

        let keys = |t: &TopFolders| t.folders.iter().map(|r| r.key.clone()).collect::<Vec<_>>();
        tops.arrange(&[kc.clone(), ka.clone(), kb.clone()]).unwrap();
        assert_eq!(keys(&tops), [kc.clone(), ka.clone(), kb.clone()]);
        tops.arrange(&[kb.clone(), kc.clone()]).unwrap();
        assert_eq!(keys(&tops), [kb.clone(), kc.clone(), ka.clone()]);

        let at = |t: &TopFolders, chosen: &str| t.quick_note_folder(chosen).map(|r| r.key.clone());
        assert_eq!((at(&tops, ""), at(&tops, &ka), at(&tops, "gone")), (Some(kb.clone()), Some(ka.clone()), Some(kb.clone())));
        assert!(TopFolders::default().quick_note_folder("").is_none());

        tops.remove(&ka).unwrap();
        assert!(a.join("in a.xml").fs_is_file() || a.join("in a.md").fs_is_file());
        let back = tops.add(&a).unwrap();
        assert!(tops.list().iter().any(|e| e.id == made && e.top == back));

        let moved = a.with_file_name(format!("{}-moved", a.file_name().unwrap().to_string_lossy()));
        crate::vfs::rename(&a, &moved).unwrap();
        tops.lose(&back, "gone".into());
        assert!(tops.store(&back).is_none());
        let _ = tops.list();
        tops.save().unwrap();
        tops.retry(&back);
        assert!(tops.store(&back).is_none() && !a.fs_exists() && !tops.list().iter().any(|e| e.top == back));
        crate::vfs::rename(&moved, &a).unwrap();
        tops.retry(&back);
        assert!(tops.store(&back).is_some() && tops.list().iter().any(|e| e.id == made && e.top == back));

        let gone = dir("missing");
        let mut missing = TopFolders::open(vec![entry("k", &gone.join("not-here"))], true);
        assert!(missing.folders[0].store.is_none() && missing.folders[0].error.is_some() && !gone.join("not-here").fs_exists() && missing.list().is_empty());

        let old = gone.join("roots.json");
        crate::vfs::write(&old, r#"{"v":1,"roots":[{"key":"k1","path":"/tmp/a"}]}"#).unwrap();
        let v = TopFolders::read_list(&old).unwrap();
        assert_eq!((v.len(), v[0].key.as_str()), (1, "k1"));
        assert_eq!(TopFolders::list_file_from(Some(Path::new("/tmp/omn-folders.json").as_os_str()), Some(Path::new("/tmp/omn-home").as_os_str())), Path::new("/tmp/omn-folders.json"));
        assert_eq!(TopFolders::list_file_from(None, Some(Path::new("/tmp/omn-home").as_os_str())), Path::new("/tmp/omn-home/.ohmynote/folders.json"));
        let plain = dir("legacy-plain");
        crate::vfs::write(plain.join("hello.md"), "# Hello\n").unwrap();
        assert!(TopFolders::from_legacy_with(plain.to_path_buf(), None).is_empty());
        assert_eq!(TopFolders::from_legacy_with(plain.to_path_buf(), Some(plain.to_path_buf())).len(), 1);
        let empty = dir("legacy-empty");
        assert_eq!(TopFolders::from_legacy_with(empty.to_path_buf(), Some(empty.to_path_buf())).len(), 1);
        assert!(TopFolders::from_legacy_with(plain.join("does-not-exist"), Some(plain.join("does-not-exist"))).is_empty());
    }

    #[test]
    #[should_panic(expected = "TopFolders::list_file called in test")]
    fn list_file_panics_in_tests_without_isolation_env() {
        let _ = TopFolders::list_file_from(None, None);
    }

    #[test]
    fn folder_rename_adoption_switch_primary_and_external_changes() {
        let ra = dir("ra");
        let (a, b, c) = (ra.join("a"), dir("rb"), dir("rc"));
        crate::vfs::create_dir_all(&a).unwrap();
        assert!(follows_default(&a, &a) && follows_default(&a.join("."), &a) && !follows_default(&ra.join("Other"), &a));
        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let (ka, kb) = (tops.add(&a).unwrap(), tops.add(&b).unwrap());
        assert!(!tops.can_rename_beside(&ka, Some(&a)) && !tops.can_rename_beside(&ka, Some(&a.join("."))) && tops.can_rename_beside(&kb, Some(&a)) && tops.can_rename_beside(&ka, None));
        let id = tops.store(&ka).unwrap().create_from(&doc("kept")).unwrap();
        tops.store(&ka).unwrap().touch(&id);
        tops.list();
        let to = tops.rename(&ka, " renamed/root ").unwrap();
        assert_eq!(to.file_name().unwrap().to_str(), Some(crate::store::file_name_for("renamed/root").as_str()));
        assert!(!a.fs_exists() && under(&to, ".ohmynote/format.json").fs_is_file() && tops.folder(&ka).unwrap().path == to);
        let e = tops.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.top == ka && e.title == "kept" && e.meta.opened > 0 && tops.store_of(&id).unwrap().load(&id).is_ok());
        crate::vfs::create_dir_all(to.with_file_name("other")).unwrap();
        assert_eq!((tops.rename(&ka, "other"), tops.rename(&ka, "  "), tops.rename("nope", "x")), (Err(RenameError::Taken("other".into())), Err(RenameError::Empty), Err(RenameError::Unavailable)));
        let upper = tops.rename(&ka, &to.file_name().unwrap().to_string_lossy().to_uppercase()).unwrap();
        assert!(upper != to && upper.fs_is_dir() && tops.folder(&ka).unwrap().path == upper);

        let adopt_dir = dir("adopt");
        let mut s = Store::open_top_folder(&adopt_dir).unwrap();
        let aid = s.create_from(&doc("one")).unwrap();
        s.touch(&aid);
        s.list();
        s.recover_later(&doc("unsaved")).unwrap();
        drop(s);
        let key = new_key();
        let mut adopted = TopFolders::open(vec![entry(&key, &adopt_dir)], true);
        let list = adopted.store(&key).unwrap().list();
        assert!(list.iter().any(|e| e.title == "unsaved (recovered copy)") && list.iter().find(|e| e.id == aid).unwrap().meta.opened > 0);
        drop(adopted);
        assert_eq!(TopFolders::open(vec![entry(&key, &adopt_dir)], true).list().len(), 2);
        if let Some(d) = crate::app_dirs::data_local() {
            let _ = crate::vfs::remove_dir_all(under(&d, "oh-my-notes/recovery").join(&key));
            let _ = crate::vfs::remove_dir_all(under(&d, "oh-my-note/recovery").join(&key));
        }

        let (ea, eb, ec) = (dir("ea"), dir("eb"), dir("ec"));
        let mut app = TopFolders { fixed: true, ..Default::default() };
        let (ka, kb) = (app.add(&ea).unwrap(), app.add(&eb).unwrap());
        let (pk, promoted) = app.switch_primary(Some(&ka), &eb).unwrap();
        assert!(promoted && pk == kb && app.folders.iter().map(|r| r.key.as_str()).collect::<Vec<_>>() == [kb.as_str(), ka.as_str()]);
        let (kc, promoted2) = app.switch_primary(Some(&kb), &ec).unwrap();
        assert!(!promoted2 && kc != kb && canonical(&app.folders[0].path) == canonical(&ec));
        app.fixed = false;
        let now = vec![entry(&kc, &eb), entry(&ka, &ea), entry("from-cli", &c)];
        let (added, removed) = app.changed_elsewhere(&now);
        assert_eq!(removed, vec![kc.clone()]);
        assert_eq!(added.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), [kc.as_str(), "from-cli"]);
        app.adopt(entry("from-cli", &c));
        assert!(app.store("from-cli").is_some() && under(&c, ".ohmynote/format.json").fs_is_file());
    }

    #[test]
    fn duplicate_and_copied_folders_separate_ids_deterministically() {
        let (a, b) = (dir("same-a"), dir("same-b"));
        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let (ka, kb) = (tops.add(&a).unwrap(), tops.add(&b).unwrap());
        for (d, t) in [(&a, "in a"), (&b, "in b")] { crate::vfs::create_dir_all(d.join("指南")).unwrap(); crate::vfs::write(d.join("指南/note.md"), format!("# {t}\n\n{t}\n")).unwrap(); }
        let list = tops.list();
        let note = |list: &[Entry], k: &str| list.iter().find(|e| e.top == k && e.meta.rel == "指南/note.md").unwrap().clone();
        let (x, y) = (note(&list, &ka), note(&list, &kb));
        assert_ne!(x.id, y.id);
        assert_eq!(list.iter().map(|e| &e.id).collect::<HashSet<_>>().len(), list.len());
        let libs = [tops.store(&ka).unwrap().library_id(), tops.store(&kb).unwrap().library_id()];
        let path = Store::path_id("指南/note.md");
        let (kept, moved, lib) = if libs[0] < libs[1] { (&x, &y, &libs[1]) } else { (&y, &x, &libs[0]) };
        assert_eq!((kept.id.as_str(), moved.id.as_str()), (path.as_str(), Store::path_id(&format!("{lib}\u{0}{path}")).as_str()));
        let mut again = TopFolders { fixed: true, ..Default::default() };
        let (kb2, ka2) = (again.add(&b).unwrap(), again.add(&a).unwrap());
        let list2 = again.list();
        assert_eq!((note(&list2, &ka2).id, note(&list2, &kb2).id), (x.id, y.id));

        let (sa, sb) = same_ids("same", "00000000-lib-a", "ffffffff-lib-b");
        let (sa2, sb2) = (dir("same-a2"), dir("same-b2"));
        copy_tree(&sa, &sa2);
        copy_tree(&sb, &sb2);
        let before = { let mut s = Store::open_top_folder(&sa).unwrap(); s.list() };
        let mut tops = TopFolders::open(vec![entry("ka", &sa), entry("kb", &sb)], true);
        let list = tops.list();
        assert_eq!((list.iter().map(|e| &e.id).collect::<HashSet<_>>().len(), list.len()), (list.len(), 2 * before.len()));
        assert_eq!(ids_by_path(&list, "ka"), ids_by_path(&before, ""));
        for e in &list { assert_eq!(tops.owner(&e.id).as_deref(), Some(e.top.as_str())); }
        let (ra, rb) = (list.iter().find(|e| e.top == "ka" && e.meta.rel == "README.md").unwrap().id.clone(), list.iter().find(|e| e.top == "kb" && e.meta.rel == "README.md").unwrap().id.clone());
        assert_eq!((text_of(&mut tops, &ra).as_str(), text_of(&mut tops, &rb).as_str()), ("# readme a\n", "# readme b\n"));
        let one_b = list.iter().find(|e| e.top == "kb" && e.title == "one").unwrap().id.clone();
        let mut d = tops.store_of(&one_b).unwrap().load(&one_b).unwrap();
        d.title = RichText::plain("one in b");
        tops.store_of(&one_b).unwrap().save(&one_b, &d).unwrap();
        assert!(tops.list().iter().any(|e| e.top == "kb" && e.id == one_b && e.title == "one in b"));
        drop(tops);
        let two = TopFolders::open(vec![entry("kb", &sb2), entry("ka", &sa2)], true).list();
        assert_eq!((ids_by_path(&two, "ka"), ids_by_path(&two, "kb")), (ids_by_path(&list, "ka"), ids_by_path(&list, "kb")));
        let mut other = Store::open_as(sb.to_path_buf(), "elsewhere", crate::store::Device { id: "other-device".into(), ..Default::default() }).unwrap();
        assert!(other.list().iter().any(|e| e.title == "one in b" && e.meta.pinned));

        let (la, lb, lc) = (dir("later-a"), dir("later-b"), dir("later-c"));
        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let (ka, kb) = (tops.add(&la).unwrap(), tops.add(&lb).unwrap());
        set_library_id(&la, "ffffffff-sorts-last");
        set_library_id(&lb, "00000000-sorts-first");
        crate::vfs::write(la.join("notes.md"), "# a\n").unwrap();
        let first = tops.list().into_iter().find(|e| e.meta.rel == "notes.md").unwrap().id;
        crate::vfs::write(lb.join("notes.md"), "# b\n").unwrap();
        crate::vfs::write(lc.join("notes.md"), "# c\n").unwrap();
        let kc = tops.add(&lc).unwrap();
        let list = tops.list();
        assert_eq!(list.iter().find(|e| e.top == ka && e.meta.rel == "notes.md").unwrap().id, first);
        assert_ne!(list.iter().find(|e| e.top == kb && e.meta.rel == "notes.md").unwrap().id, first);
        assert_eq!(list.iter().map(|e| &e.id).collect::<HashSet<_>>().len(), list.len());
        assert!(list.iter().any(|e| e.top == kc && e.meta.rel == "notes.md"));
    }

    fn nested() -> (crate::vfs::TestDir, TopFolders, String, String) {
        let o = tdir("o");
        crate::vfs::create_dir_all(o.join("inner")).unwrap();
        crate::vfs::write(under(&o, "inner/note.md"), "# note\n").unwrap();
        crate::vfs::write(o.join("top.md"), "# top\n").unwrap();
        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let ko = tops.add(&o).unwrap();
        let ki = tops.add(&o.join("inner")).unwrap();
        tops.list();
        (o, tops, ko, ki)
    }
    fn id_at(tops: &mut TopFolders, k: &str, rel: &str) -> Option<String> { tops.list().into_iter().find(|e| e.top == k && e.meta.rel == rel).map(|e| e.id) }
    fn rels(tops: &mut TopFolders, k: &str) -> Vec<String> { let mut v: Vec<String> = tops.list().into_iter().filter(|e| e.top == k).map(|e| e.meta.rel).collect(); v.sort(); v }
    fn under(dir: &Path, rel: &str) -> PathBuf { crate::paths::resolve(rel, dir) }
    fn with_picture(title: &str, src: &Path) -> Document {
        let mut d = doc(title);
        d.blocks.push(crate::model::Block::new(crate::model::BlockKind::Image { src_kind: "src".into(), src: src.to_string_lossy().into_owned(), width: None, height: None, caption: None, crop: None, share: None }, Default::default()));
        d
    }
    fn pictures(tops: &mut TopFolders, k: &str, id: &str) -> Vec<String> { tops.store(k).unwrap().load(id).unwrap().asset_sources() }

    #[test]
    fn nested_folders_moves_assets_concurrent_edits_and_renames() {
        let (o, mut tops, ko, ki) = nested();
        let list = tops.list();
        assert_eq!(list.iter().map(|e| &e.id).collect::<HashSet<_>>().len(), list.len());
        assert_eq!(tops.folder_of_path(&o.join("inner/note.md")).map(|r| r.key.clone()), Some(ki.clone()));
        assert_eq!(tops.folder_of_path(&o.join("top.md")).map(|r| r.key.clone()), Some(ko.clone()));
        let twins = tops.twins(&list, &ko);
        assert!(list.iter().zip(&twins).any(|(e, t)| !t && e.top == ko && e.meta.rel == "inner/note.md"));
        let twins0 = tops.twins(&list, "");
        assert!(list.iter().zip(&twins0).any(|(e, t)| !t && e.top == ki && e.meta.rel == "note.md"));

        let taken = tops.take_within(&[o.join("inner")]);
        assert_eq!(taken.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), [ki.as_str()]);
        tops.put_back(taken);
        assert!(id_at(&mut tops, &ki, "note.md").is_some());

        let (note, folder, ni) = (id_at(&mut tops, &ko, "inner/note.md").unwrap(), id_at(&mut tops, &ko, "inner").unwrap(), id_at(&mut tops, &ki, "note.md").unwrap());
        let (a, b) = tops.pair(&ko, &ki).unwrap();
        assert_eq!(a.move_across(b, &note, None, crate::store::Place::Before(None)).unwrap_err().to_string(), "已在这个文件夹里");
        let (a, b) = tops.pair(&ko, &ki).unwrap();
        assert_eq!(a.move_across(b, &folder, None, crate::store::Place::Before(None)).unwrap_err().to_string(), "不能移动到自身或后代文件夹中");
        let (b, a) = tops.pair(&ki, &ko).unwrap();
        assert_eq!(b.move_across(a, &ni, Some(&folder), crate::store::Place::Before(None)).unwrap_err().to_string(), "已在这个文件夹里");
        let top = id_at(&mut tops, &ko, "top.md").unwrap();
        let (a, b) = tops.pair(&ko, &ki).unwrap();
        a.move_across(b, &top, None, crate::store::Place::Before(None)).unwrap();
        tops.forget_owners();
        assert_eq!((rels(&mut tops, &ki), tops.owner(&top).as_deref()), (vec!["note.md".into(), "top.md".into()], Some(ki.as_str())));
        let (b, a) = tops.pair(&ki, &ko).unwrap();
        b.move_across(a, &top, None, crate::store::Place::Before(None)).unwrap();
        tops.forget_owners();
        assert_eq!(rels(&mut tops, &ki), ["note.md"]);

        let png = o.join("p.png");
        crate::vfs::write(&png, b"png").unwrap();
        let copy_asset = |root: &std::path::Path| {
            let dir = Store::assets_in(root);
            crate::vfs::create_dir_all(&dir).unwrap();
            let name = format!("{}.png", uuid::Uuid::new_v4());
            crate::vfs::copy(&png, dir.join(&name)).unwrap();
            let rel = format!("{}/{name}", dir.file_name().unwrap_or_default().to_string_lossy());
            crate::paths::resolve(&rel, root)
        };
        let at = copy_asset(&o.join("inner"));
        let by_i = tops.store(&ki).unwrap().create_from(&with_picture("by i", &at)).unwrap();
        let via_o = id_at(&mut tops, &ko, "inner/by i.xml").unwrap();
        assert_eq!((pictures(&mut tops, &ko, &via_o), pictures(&mut tops, &ki, &by_i)), (vec![at.to_string_lossy().into_owned()], vec![at.to_string_lossy().into_owned()]));
        let at_o = copy_asset(&o);
        let by_o = tops.store(&ko).unwrap().create_from_in(&with_picture("by o", &at_o), Some(&folder)).unwrap();
        let via_i = id_at(&mut tops, &ki, "by o.xml").unwrap();
        assert_eq!((pictures(&mut tops, &ki, &via_i), pictures(&mut tops, &ko, &by_o)), (vec![at_o.to_string_lossy().into_owned()], vec![at_o.to_string_lossy().into_owned()]));
        tops.store(&ko).unwrap().delete(&via_o, None).unwrap();
        tops.store(&ki).unwrap().delete(&via_i, None).unwrap();
        tops.list();
        assert!(Store::unused_assets_at(o.join("inner"), vec![], vec![]).unwrap().is_empty());
        assert!(Store::unused_assets_at(o.to_path_buf(), vec![], vec![]).unwrap().is_empty());

        let po = tops.store(&ko).unwrap().create_from_in(&doc("shared"), Some(&folder)).unwrap();
        let pi = id_at(&mut tops, &ki, "shared.xml").unwrap();
        let (mut da, mut db) = (tops.store(&ko).unwrap().load_for_edit(&po, false).unwrap(), tops.store(&ki).unwrap().load_for_edit(&pi, false).unwrap());
        da.blocks.push(crate::model::Block::new(crate::model::BlockKind::Text, RichText::plain("from o")));
        db.blocks.push(crate::model::Block::new(crate::model::BlockKind::Text, RichText::plain("from i")));
        tops.store(&ko).unwrap().save_editor(&po, &da).unwrap();
        tops.store(&ki).unwrap().save_editor(&pi, &db).unwrap();
        let text = crate::vfs::read_to_string(under(&o, "inner/shared.xml")).unwrap();
        assert!(text.contains("from o") && text.contains("from i"));
        assert_eq!(tops.store(&ki).unwrap().take_outside_merge(&pi).unwrap().conflicts, 0);
        assert!(tops.store(&ko).unwrap().refresh_external(&po).unwrap().is_some());
        let mut d = tops.store(&ko).unwrap().load_for_edit(&po, false).unwrap();
        tops.store(&ki).unwrap().load_for_edit(&pi, false).unwrap();
        d.blocks.push(crate::model::Block::new(crate::model::BlockKind::Text, RichText::plain("step1")));
        tops.store(&ko).unwrap().save_editor(&po, &d).unwrap();
        tops.store(&ki).unwrap().follow_saved(&pi);
        d.blocks.push(crate::model::Block::new(crate::model::BlockKind::Text, RichText::plain("step2")));
        tops.store(&ki).unwrap().save_editor(&pi, &d).unwrap();
        let text = crate::vfs::read_to_string(under(&o, "inner/shared.xml")).unwrap();
        assert!(text.contains("step1") && text.contains("step2"));

        let (io, ii) = (id_at(&mut tops, &ko, "inner/note.md").unwrap(), id_at(&mut tops, &ki, "note.md").unwrap());
        tops.store(&ki).unwrap().set_pinned(&ii, true).unwrap();
        tops.store(&ko).unwrap().set_pinned(&io, true).unwrap();
        tops.store(&ko).unwrap().rename(&io, "renamed").unwrap();
        assert!(tops.list().iter().find(|e| e.id == ii).is_some_and(|e| e.meta.rel.starts_with("renamed") && e.meta.pinned));
        tops.store(&ko).unwrap().rename(&folder, "moved").unwrap();
        let list = tops.list();
        assert_eq!(tops.folder(&ki).unwrap().path, o.join("moved"));
        assert!(list.iter().find(|e| e.id == ii).is_some_and(|e| e.meta.pinned && e.top == ki) && !o.join("inner").fs_exists());
        tops.store(&ki).unwrap().rename(&ii, "again").unwrap();
        assert!(tops.list().iter().find(|e| e.id == io).is_some_and(|e| e.meta.rel.starts_with("moved/again") && e.meta.pinned));
        if cfg!(any(unix, windows)) {
            let (o2, mut t2, ko2, ki2) = nested();
            let (i2, top2) = (id_at(&mut t2, &ki2, "note.md").unwrap(), id_at(&mut t2, &ko2, "top.md").unwrap());
            t2.store(&ki2).unwrap().set_pinned(&i2, true).unwrap();
            t2.store(&ko2).unwrap().set_pinned(&top2, true).unwrap();
            t2.list();
            crate::vfs::rename(under(&o2, "inner/note.md"), under(&o2, "inner/renamed.md")).unwrap();
            crate::vfs::rename(o2.join("top.md"), under(&o2, "inner/top.md")).unwrap();
            let l2 = t2.list();
            assert!(l2.iter().find(|e| e.id == i2).is_some_and(|e| e.meta.rel == "renamed.md" && e.meta.pinned));
            assert!(l2.iter().find(|e| e.id == top2).is_some_and(|e| e.meta.rel == "inner/top.md" && e.meta.pinned));
        }
    }

    fn closed_with_a_pin() -> (crate::vfs::TestDir, String) {
        let o = tdir("again");
        crate::vfs::create_dir_all(o.join("sub")).unwrap();
        crate::vfs::write(o.join("a.md"), "# a\n\nfirst\n").unwrap();
        crate::vfs::write(o.join("sub").join("keep.md"), "# keep\n").unwrap();
        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let k = tops.add(&o).unwrap();
        let a = id_at(&mut tops, &k, "a.md").unwrap();
        tops.store(&k).unwrap().set_pinned(&a, true).unwrap();
        let mut d = tops.store(&k).unwrap().load(&a).unwrap();
        d.blocks.push(crate::model::Block::new(crate::model::BlockKind::Text, RichText::plain("more")));
        tops.store(&k).unwrap().save(&a, &d).unwrap();
        (o, a)
    }
    fn reopened(o: &Path) -> Vec<Entry> {
        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let k = tops.add(o).unwrap();
        tops.list().into_iter().filter(|e| e.top == k).collect()
    }
    fn at<'a>(list: &'a [Entry], rel: &str) -> &'a Entry { list.iter().find(|e| e.meta.rel == rel).unwrap_or_else(|| panic!("{rel} not listed")) }
    fn edit_table(o: &Path, a: &str, f: impl FnOnce(&mut crate::file_ids::FileId)) {
        let local = o.join(".ohmynote").join("local");
        let dev = crate::vfs::read_dir(&local).unwrap().flatten().next().unwrap().path();
        let p = dev.join("files.json");
        let mut t: crate::file_ids::Table = serde_json::from_slice(&crate::vfs::read(&p).unwrap()).unwrap();
        f(&mut t.files.get_mut(a).unwrap().id);
        crate::vfs::write(&p, serde_json::to_vec(&t).unwrap()).unwrap();
    }

    #[test]
    fn offline_file_id_tracking_guards_renames_inodes_and_devices() {
        let (o, a) = closed_with_a_pin();
        crate::vfs::remove_file(o.join("a.md")).unwrap();
        crate::vfs::write(o.join("sub").join("a.md"), "# a\n\nfirst\n").unwrap();
        let list = reopened(&o);
        assert!(at(&list, "sub/a.md").id != a && list.iter().all(|e| !e.meta.pinned));
        if !cfg!(any(unix, windows)) { return; }

        let (o, a) = closed_with_a_pin();
        crate::vfs::rename(o.join("a.md"), o.join("sub").join("renamed.md")).unwrap();
        let list = reopened(&o);
        assert!(at(&list, "sub/renamed.md").id == a && at(&list, "sub/renamed.md").meta.pinned);

        let (o, a) = closed_with_a_pin();
        crate::vfs::remove_file(o.join("a.md")).unwrap();
        crate::vfs::write(o.join("new.md"), "# new\n").unwrap();
        let now = crate::file_ids::of(&o.join("new.md"), &crate::vfs::metadata(o.join("new.md")).unwrap()).unwrap();
        edit_table(&o, &a, |f| { f.dev = now.dev; f.ino = now.ino; f.born = now.born.map(|b| b + 1_000_000_000); f.size = now.size; });
        let list = reopened(&o);
        assert!(at(&list, "new.md").id != a && list.iter().all(|e| !e.meta.pinned));

        let (o, a) = closed_with_a_pin();
        crate::vfs::rename(o.join("a.md"), o.join("b.md")).unwrap();
        edit_table(&o, &a, |f| f.dev = f.dev.wrapping_add(1));
        let list = reopened(&o);
        assert!(at(&list, "b.md").id != a && !at(&list, "b.md").meta.pinned);
    }

    fn same_ids(name: &str, first: &str, lib: &str) -> (crate::vfs::TestDir, crate::vfs::TestDir) {
        let a = dir(&format!("{name}-a"));
        let mut s = Store::open_top_folder(&a).unwrap();
        let f = s.create_folder("夹", None).unwrap();
        let one = s.create_from_in(&doc("one"), Some(&f)).unwrap();
        s.set_pinned(&one, true).unwrap();
        crate::vfs::write(a.join("README.md"), "# readme a\n").unwrap();
        s.list();
        drop(s);
        let b = dir(&format!("{name}-b"));
        copy_tree(&a, &b);
        crate::vfs::write(b.join("README.md"), "# readme b\n").unwrap();
        set_library_id(&a, first);
        set_library_id(&b, lib);
        (a, b)
    }
    fn copy_tree(from: &Path, to: &Path) {
        crate::vfs::create_dir_all(to).unwrap();
        for e in crate::vfs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.fs_is_dir() { copy_tree(&p, &to.join(e.file_name())); } else { crate::vfs::copy(&p, to.join(e.file_name())).unwrap(); }
        }
    }
    fn set_library_id(top: &Path, id: &str) {
        let f = under(top, ".ohmynote/format.json");
        let mut v: serde_json::Value = serde_json::from_slice(&crate::vfs::read(&f).unwrap()).unwrap();
        v["id"] = id.into();
        crate::vfs::write(&f, serde_json::to_vec(&v).unwrap()).unwrap();
    }
    fn text_of(tops: &mut TopFolders, id: &str) -> String { crate::vfs::read_to_string(tops.store_of(id).unwrap().file_path(id).unwrap()).unwrap() }
    fn entry(key: &str, path: &Path) -> TopFolderEntry { TopFolderEntry { key: key.into(), path: path.to_path_buf(), bookmark: None, added: 0 } }
    fn ids_by_path(list: &[Entry], key: &str) -> std::collections::BTreeMap<String, String> { list.iter().filter(|e| e.top == key).map(|e| (e.meta.rel.clone(), e.id.clone())).collect() }

    #[test]
    fn spaces_favorites_relocation_and_persistence_roundtrip() {
        let (a, b, c, meta_dir) = (dir("sp-a"), dir("sp-b"), dir("sp-c"), dir("sp-meta"));
        let legacy_file = meta_dir.join("legacy.json");
        crate::vfs::write(&legacy_file, format!(r#"{{"v":1,"folders":[{{"key":"k1","path":{}}}]}}"#, serde_json::to_string(&a.to_path_buf()).unwrap())).unwrap();
        let parsed = TopFolders::read_folder_list(&legacy_file).unwrap();
        assert!(parsed.folders.len() == 1 && parsed.folders[0].space == SpaceMeta::default() && parsed.favorites.is_empty() && !parsed.favorites_hint_dismissed);

        let mut tops = TopFolders { fixed: true, ..Default::default() };
        let (ka, kb) = (tops.add(&a).unwrap(), tops.add(&b).unwrap());
        let custom = SpaceMeta { space_name: Some("  Personal  ".into()), space_icon: Some("🌿".into()), space_symbol: Some("leaf".into()), space_color: Some("#36A269".into()), space_intensity: Some(1.8), space_appearance: Some("dark".into()), last_doc: Some("doc-1".into()) };
        tops.set_space_meta(&ka, custom).unwrap();
        let kc = tops.add(&c).unwrap();
        assert_eq!((tops.folder(&ka).unwrap().display_name().as_str(), tops.space_meta(&ka).unwrap().space_intensity, tops.space_meta(&kb), tops.space_meta(&kc)),
            ("Personal", Some(1.0), Some(&SpaceMeta::default()), Some(&SpaceMeta::default())));
        tops.set_active_space(Some(kb.clone())).unwrap();
        tops.set_space_last_doc(&kb, Some("doc-b".into())).unwrap();

        assert!(tops.add_favorite(FavoriteEntry { folder_key: ka.clone(), doc_id: "d1".into(), title: "First".into(), icon: Some("⭐".into()) }).unwrap());
        assert!(!tops.add_favorite(FavoriteEntry { folder_key: ka.clone(), doc_id: "d1".into(), title: "First Renamed".into(), icon: Some("⭐".into()) }).unwrap());
        assert!(tops.add_favorite(FavoriteEntry { folder_key: kb.clone(), doc_id: "d2".into(), title: "Second".into(), icon: None }).unwrap());
        assert!(tops.add_favorite(FavoriteEntry { folder_key: ka.clone(), doc_id: "d2".into(), title: "Dup".into(), icon: None }).unwrap());
        assert!(tops.reorder_favorite(&kb, "d2", 0).unwrap() && tops.favorites()[0].doc_id == "d2");
        assert!(tops.update_favorite_meta(&ka, "d1", "One".into(), Some("🔥".into())).unwrap() && !tops.update_favorite_meta(&ka, "d1", "One".into(), Some("🔥".into())).unwrap());
        assert!(!tops.rebind_favorites(&ka, &ka, &["d1".into()]) && tops.rebind_favorites(&ka, &kb, &["d1".into(), "d2".into()]));
        assert!(tops.is_favorite(&kb, "d1") && !tops.is_favorite(&ka, "d1") && tops.favorites().len() == 2);
        tops.set_favorites_hint_dismissed(true).unwrap();

        assert!(!tops.set_default(&ka).unwrap() && tops.set_default(&kb).unwrap());
        let saved = meta_dir.join("folders.json");
        tops.save_to(&saved).unwrap();
        let mut reloaded = TopFolders { fixed: true, ..Default::default() };
        assert!(reloaded.reload_from_file(&saved).unwrap());
        assert_eq!((reloaded.active_space(), reloaded.favorites_hint_dismissed, reloaded.favorites().len()), (Some(kb.as_str()), true, 2));
        assert_eq!(reloaded.space_meta(&ka).unwrap().space_color.as_deref(), Some("#36A269"));
        assert_eq!(reloaded.prune_favorites(|k, d| !(k == kb && d == "d1")).unwrap(), 1);
        assert!(reloaded.remove_favorite(&kb, "d2").unwrap() && reloaded.favorites().is_empty());

        let (d1, d2) = (dir("rel-d1"), dir("rel-d2"));
        let (knew, existing) = tops.relocate_to(&kc, &d1).unwrap();
        assert!(!existing && knew != kc && canonical(&tops.folder(&knew).unwrap().path) == canonical(&d1));
        assert_eq!(tops.relocate_to(&knew, &b).unwrap(), (kb.clone(), true));

        let wrap = dir("reloc-wrap");
        let (old, dst) = (wrap.join("old"), wrap.join("new"));
        crate::vfs::create_dir_all(old.join("sub")).unwrap();
        crate::vfs::create_dir_all(&dst).unwrap();
        crate::vfs::write(old.join("sub/inside.md"), "# Inside\n").unwrap();
        let mut mtops = TopFolders { fixed: true, ..Default::default() };
        let (k_old, k_sub) = (mtops.add(&old).unwrap(), mtops.add(&old.join("sub")).unwrap());
        let note_id = mtops.store(&k_old).unwrap().create_from(&doc("Keep Me")).unwrap();
        mtops.set_space_meta(&k_old, SpaceMeta { space_name: Some("Work".into()), ..Default::default() }).unwrap();
        mtops.add_favorite(FavoriteEntry { folder_key: k_old.clone(), doc_id: note_id.clone(), title: "Keep Me".into(), icon: None }).unwrap();
        let detached = mtops.detach_for_move(&k_old).unwrap();
        assert!(detached.nested.len() == 1 && mtops.folders.is_empty());
        mtops.restore_after_failed_move(detached);
        assert!(mtops.folders.len() == 2 && mtops.is_favorite(&k_old, &note_id));
        let detached = mtops.detach_for_move(&k_old).unwrap();
        crate::vault::migrate_vault(Some(&old), &dst, crate::vault::SwitchMode::Move).unwrap();
        assert_eq!(mtops.finish_relocate(detached, &dst).unwrap(), k_old);
        assert_eq!((canonical(&mtops.folder(&k_old).unwrap().path), canonical(&mtops.folder(&k_sub).unwrap().path)), (canonical(&dst), canonical(&dst.join("sub"))));
        assert!(mtops.is_favorite(&k_old, &note_id) && mtops.list().iter().any(|e| e.id == note_id && e.top == k_old));
        let _ = d2;
    }
}
