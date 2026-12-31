pub mod style;

mod calendar;
mod cell;
mod editors;
mod fields;
mod form;
mod gantt;
mod grid;
mod kanban;
pub(crate) mod keys;
mod menus;
mod notes;
mod pages_ask;
mod panels;
mod record;
pub mod still;

pub use fdl_core::table::*;

pub fn blank_base() -> Base { Base::blank_named(field::now(), crate::settings::text("未命名数据库"), crate::settings::text("文本")) }
pub use fdl_core::table::View;
pub(crate) use notes::{editors as note_editors, save as save_notes};

use crate::input::{TextField, TextFieldEvent};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use style::*;

#[derive(Default)]
struct Hub(HashMap<PathBuf, WeakEntity<BaseState>>);
impl Global for Hub {}

pub(crate) fn hub_key(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() { return PathBuf::new(); }
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        let mut out = PathBuf::new();
        for c in path.components() {
            match c {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => { out.pop(); }
                other => out.push(other.as_os_str()),
            }
        }
        out
    })
}

pub struct BaseState {
    pub doc: Doc,
    pub path: PathBuf,
    pub error: Option<SharedString>,
    stamp: Option<u64>,
    save: Option<Task<()>>,
    pub read_only: bool,
    pub folder: Option<FolderSource>,
}

pub struct FolderSource {
    pub map: folder::Folder,
    name: String,
    asked: HashSet<String>,
    views: String,
    cache: folder::Cache,
    loading: Option<(std::sync::Arc<std::sync::atomic::AtomicUsize>, usize)>,
    store: Option<crate::shared_store::SharedStore>,
}

pub enum FolderEvent {
    Ops(Vec<folder::Change>),
    Views(String),
}
impl EventEmitter<FolderEvent> for BaseState {}

impl BaseState {
    pub fn open(path: &Path, cx: &mut App) -> Entity<BaseState> {
        let key = hub_key(path);
        if let Some(s) = cx.default_global::<Hub>().0.get(&key).and_then(|w| w.upgrade()) { return s; }
        let path = path.to_path_buf();
        let store = cx.try_global::<crate::shared_store::SharedStore>().cloned();
        let s = cx.new(|cx| {
            let locked = fdl_core::lock::lock_flag(&path)
                || store
                    .as_ref()
                    .and_then(|st| {
                        let key = st.folder_of_path(&path)?;
                        let rel = path.strip_prefix(st.top_path(&key)?).ok()?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                        st.listed(|tops| tops.iter().filter(|r| r.0 == key).flat_map(|r| &r.1).find(|e| e.meta.rel == rel).map(|e| e.id.clone()))
                    })
                    .is_some_and(|id| store.as_ref().is_some_and(|st| st.is_locked(&id)));
            let read_only = locked || (path.components().any(|c| c.as_os_str() == ".ohmynote") && path.components().any(|c| c.as_os_str() == "history"));
            let mut s = BaseState { doc: Doc::default(), path: path.clone(), error: None, stamp: None, save: None, read_only, folder: None };
            s.read();
            cx.on_release(|s: &mut BaseState, _| { s.write(); }).detach();
            s
        });
        let hub = cx.default_global::<Hub>();
        hub.0.retain(|_, w| w.upgrade().is_some());
        hub.0.insert(key, s.downgrade());
        s
    }

    pub fn open_folder(dir: &Path, name: &str, views: Option<String>, key: Option<&Path>, cx: &mut App) -> Entity<BaseState> {
        let key = hub_key(key.unwrap_or(dir));
        if let Some(s) = cx.default_global::<Hub>().0.get(&key).and_then(|w| w.upgrade()) { return s; }
        let dir = dir.to_path_buf();
        let store = cx.try_global::<crate::shared_store::SharedStore>().cloned();
        let folder_locked = fdl_core::lock::lock_flag(&dir)
            || store.as_ref().is_some_and(|st| store_folder_locked(st, &dir));
        let s = cx.new(|cx| {
            let src = FolderSource { map: Default::default(), name: name.to_string(), asked: HashSet::new(), views: views.unwrap_or_default(), cache: Default::default(), loading: None, store };
            let mut s = BaseState { doc: Doc::default(), path: dir.clone(), error: None, stamp: None, save: None, read_only: folder_locked, folder: Some(src) };
            s.read_folder(cx);
            cx.on_release(|s: &mut BaseState, _| { s.write(); }).detach();
            s
        });
        let hub = cx.default_global::<Hub>();
        hub.0.retain(|_, w| w.upgrade().is_some());
        hub.0.insert(key, s.downgrade());
        s
    }

    fn folder_stamp(dir: &Path) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let mut h = rustc_hash::FxHasher::default();
        for n in folder::page_files(dir) { n.hash(&mut h); folder::file_stamp(&dir.join(&n)).hash(&mut h); }
        Some(h.finish())
    }

    fn read_folder(&mut self, cx: &mut Context<Self>) {
        let Some(src) = self.folder.as_mut() else { return };
        if src.loading.is_some() { return }
        let done = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        src.loading = Some((done.clone(), folder::page_files(&self.path).len()));
        let (dir, name, views, mut cache) = (self.path.clone(), src.name.clone(), src.views.clone(), std::mem::take(&mut src.cache));
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move {
                let r = folder::load_with(&dir, &name, (!views.is_empty()).then_some(views.as_str()), &mut cache, &done);
                (r, cache)
            });
            let tick = cx.spawn({ let this = this.clone(); async move |cx| loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() { break }
            }});
            let (r, cache) = read.await;
            drop(tick);
            let _ = this.update(cx, |s, cx| { s.took(r, cache); cx.notify(); });
        }).detach();
    }

    fn took(&mut self, r: std::io::Result<(Base, folder::Folder)>, cache: folder::Cache) {
        let Some(src) = self.folder.as_mut() else { return };
        (src.loading, src.cache) = (None, cache);
        match r {
            Ok((mut base, map)) => {
                if let Some(f) = base.table_mut(map.table).and_then(|t| t.fields.iter_mut().find(|f| f.id == map.title)) { f.name = crate::settings::label("标题"); }
                self.doc.replace(base); self.doc.dirty = Dirty::default(); src.map = map; src.asked.clear(); self.error = None; self.stamp = Self::folder_stamp(&self.path); }
            Err(e) => self.error = Some(format!("{}：{e}", crate::settings::label("无法读取文件夹")).into()),
        }
    }

    pub fn notice(&self) -> Option<SharedString> {
        if let Some((done, of)) = self.folder.as_ref().and_then(|s| s.loading.as_ref()) {
            let n = done.load(std::sync::atomic::Ordering::Relaxed).min(*of);
            return Some(crate::localized_format!("正在读取文档 {}/{}…", "Reading documents {}/{}…", n, of).into());
        }
        self.error.clone()
    }

    pub fn follow_folder(&mut self, cx: &mut Context<Self>) {
        let Some(src) = self.folder.as_mut() else { return };
        if src.loading.is_some() || !self.doc.dirty.is_clean() { return }
        let now = Self::folder_stamp(&self.path);
        if now == self.stamp { return }
        let mut cache = std::mem::take(&mut src.cache);
        let views = folder::views_json(&self.doc.base, src.map.table);
        src.views = views.clone();
        let r = folder::load_with(&self.path, &src.name, Some(&views), &mut cache, &Default::default());
        self.took(r, cache);
        cx.notify();
    }

    pub fn folder_created(&mut self, rec: RecId, file: &str, title: &str, cx: &mut Context<Self>) {
        let Some(src) = self.folder.as_mut() else { return };
        src.map.rows.insert(rec, folder::Row { file: file.to_string(), title: title.trim().to_string(), props: HashMap::new(), has_body: false });
        let t = src.map.table;
        self.doc.dirty.row(t, rec);
        self.stamp = Self::folder_stamp(&self.path);
        self.edit(cx, |_| {});
    }

    pub fn folder_restored(&mut self, rec: RecId, file: &str, title: &str) {
        let Some(src) = self.folder.as_mut() else { return };
        src.map.adopt(&self.doc.base, rec, file, title);
        let tag = format!("rec: {rec},");
        src.asked.retain(|k| *k != format!("+{rec}") && !k.contains(&tag));
        self.stamp = Self::folder_stamp(&self.path);
    }

    pub fn folder_renamed(&mut self, from: &str, to: &str, title: &str) {
        let Some(src) = self.folder.as_mut() else { return };
        for r in src.map.rows.values_mut().filter(|r| r.file == from) { r.file = to.to_string(); r.title = title.trim().to_string(); }
        self.stamp = Self::folder_stamp(&self.path);
    }

    pub fn folder_settled(&mut self) { self.stamp = Self::folder_stamp(&self.path); }

    pub fn folder_page(&self, rec: RecId) -> Option<PathBuf> {
        let src = self.folder.as_ref()?;
        src.map.rows.get(&rec).map(|r| self.path.join(&r.file))
    }

    pub fn folder_row_has_body(&self, rec: RecId) -> bool {
        self.folder.as_ref().and_then(|s| s.map.rows.get(&rec)).is_some_and(|r| r.has_body)
    }

    pub(crate) fn folder_doc_id(&self, rec: RecId) -> Option<String> {
        let file = self.folder_page(rec)?;
        let st = self.folder.as_ref()?.store.as_ref()?;
        store_doc_id_for_file(st, &file)
    }

    pub(crate) fn read_folder_body_doc(&self, rec: RecId) -> Result<(crate::model::Document, bool), bool> {
        let Some(file) = self.folder_page(rec) else {
            return Ok((crate::model::Document::default(), false));
        };
        let store = self.folder.as_ref().and_then(|s| s.store.as_ref());
        let id = store.and_then(|st| store_doc_id_for_file(st, &file));
        let locked = fdl_core::lock::lock_flag(&file)
            || id.as_deref().is_some_and(|id| store.is_some_and(|st| st.is_locked(id)));
        if let (Some(st), Some(id)) = (store, id.as_deref())
            && st.is_encrypted(id)
        {
            if !st.is_unlocked(id) {
                return Err(true);
            }
            return match st.load(id) {
                Ok(doc) => Ok((doc, locked)),
                Err(_) => Err(true),
            };
        }
        if fdl_core::doc_crypto::is_encrypted_file(&file) {
            return Err(true);
        }
        match folder::read_body_doc(&file) {
            Ok(doc) => Ok((doc, locked)),
            Err(_) => Err(false),
        }
    }

    pub(crate) fn write_folder_body_result(&mut self, rec: RecId, body: &crate::model::Document) -> anyhow::Result<bool> {
        if self.read_only { anyhow::bail!("Database is read-only"); }
        let Some(file) = self.folder_page(rec) else { return Ok(false) };
        let store = self.folder.as_ref().and_then(|s| s.store.clone());
        let wrote = write_folder_body_file(store.as_ref(), &file, body)?;
        if let Some(src) = self.folder.as_mut() && let Some(row) = src.map.rows.get_mut(&rec) {
            row.has_body = !blocks_are_empty(&body.blocks);
        }
        if wrote { self.stamp = Self::folder_stamp(&self.path); }
        Ok(wrote)
    }

    pub(crate) fn write_folder_body_in(&mut self, rec: RecId, body: &crate::model::Document, cx: &mut Context<Self>) -> anyhow::Result<bool> {
        let wrote = self.write_folder_body_result(rec, body)?;
        if wrote {
            let (me, path) = (cx.entity_id(), self.path.clone());
            let doc_id = self.folder_doc_id(rec);
            let store = self.folder.as_ref().and_then(|s| s.store.clone());
            cx.defer(move |cx| {
                others_follow(me, &path, cx);
                if let (Some(id), Some(st)) = (doc_id, store)
                    && let Ok(full_doc) = st.load(&id)
                {
                    let core = crate::editor::core::Core::new(full_doc);
                    crate::app::Workspace::mirror_note(&id, &core, cx);
                }
            });
        }
        Ok(wrote)
    }

    fn read(&mut self) {
        if !sqlite::available() { self.doc.replace(sample::demo(field::now())); return; }
        match sqlite::load_marked(&self.path) {
            Ok((base, dirty)) => { self.doc.replace(base); self.doc.dirty = dirty; self.error = None; self.stamp = sqlite::stamp(&self.path); self.write(); }
            Err(e) => self.error = Some(format!("{}：{e}", crate::settings::label("无法读取数据库")).into()),
        }
    }

    pub fn write(&mut self) -> bool {
        self.save = None;
        if self.read_only || self.doc.dirty.is_clean() || self.path.as_os_str().is_empty() { self.doc.dirty = Dirty::default(); return true; }
        if let Some(src) = self.folder.as_mut() {
            let mut had_err = false;
            for c in folder::plan(&src.map, &self.doc.base, &self.doc.dirty) {
                if let folder::Change::Props { file, renames, sets } = c
                    && let Err(e) = write_props(src.store.as_ref(), &file, &renames, &sets)
                {
                    had_err = true;
                    log::error!("属性写入失败 {}: {e:#}", file.display());
                    self.error = Some(format!("{}：{e}", crate::settings::label("保存失败")).into());
                }
            }
            if had_err {
                let mut cache = std::mem::take(&mut src.cache);
                let views = folder::views_json(&self.doc.base, src.map.table);
                src.views = views.clone();
                if let Ok((mut base, map)) = folder::load_with(&self.path, &src.name, Some(&views), &mut cache, &Default::default()) {
                    if let Some(f) = base.table_mut(map.table).and_then(|t| t.fields.iter_mut().find(|f| f.id == map.title)) {
                        f.name = crate::settings::label("标题");
                    }
                    self.doc.replace(base);
                    self.doc.dirty = Dirty::default();
                    src.map = map;
                    src.asked.clear();
                } else {
                    self.doc.dirty = Dirty::default();
                }
                src.cache = cache;
                self.stamp = Self::folder_stamp(&self.path);
                return false;
            }
            src.map.settle(&self.doc.base, &[], &[]);
            self.doc.dirty = Dirty::default();
            self.stamp = Self::folder_stamp(&self.path);
            return true;
        }
        if !sqlite::available() { self.doc.dirty = Dirty::default(); return true; }
        if !fdl_core::vfs::PathExt::fs_exists(self.path.as_path()) {
            log::error!("数据库文件不在原处，未写入 {}", self.path.display());
            self.error = Some(crate::settings::tr("数据库文件已移走或删除，无法保存", "Database file was moved or deleted; could not save").into());
            return false;
        }
        match sqlite::save(&self.path, &self.doc.base, &self.doc.dirty) {
            Ok(()) => { self.error = None; self.doc.dirty = Dirty::default(); self.stamp = sqlite::stamp(&self.path); true }
            Err(e) => {
                log::error!("数据库保存失败 {}: {e}", self.path.display());
                self.error = Some(format!("{}：{e}", crate::settings::label("保存失败")).into());
                false
            }
        }
    }

    pub fn edit<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Doc) -> R) -> R {
        if self.read_only { let mut scratch = self.doc.clone(); return f(&mut scratch); }
        let r = f(&mut self.doc);
        if let Some(src) = self.folder.as_mut() {
            let ops: Vec<folder::Change> = folder::plan(&src.map, &self.doc.base, &self.doc.dirty).into_iter().filter(|c| {
                let key = match c { folder::Change::Props { .. } => return false, folder::Change::Create { rec, .. } => format!("+{rec}"), c => format!("{c:?}") };
                src.asked.insert(key)
            }).collect();
            if !ops.is_empty() { cx.emit(FolderEvent::Ops(ops)); }
            let views = folder::views_json(&self.doc.base, src.map.table);
            if views != src.views { src.views = views.clone(); cx.emit(FolderEvent::Views(views)); }
        }
        if !self.doc.dirty.is_clean() && self.save.is_none() {
            self.save = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let _ = this.update(cx, |s, cx| {
                    let dirty = !s.read_only && !s.doc.dirty.is_clean();
                    let is_folder = s.folder.is_some();
                    let ok = s.write();
                    if !ok {
                        cx.notify();
                    } else if dirty {
                        let (me, path) = (cx.entity_id(), s.path.clone());
                        if is_folder { cx.defer(move |cx| others_follow(me, &path, cx)); }
                        else { cx.defer(move |cx| others_reload_sqlite(me, &path, cx)); }
                    }
                });
            }));
        }
        cx.notify();
        r
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !sqlite::available() || self.path.as_os_str().is_empty() || !self.doc.dirty.is_clean() || self.folder.is_some() { return; }
        let now = sqlite::stamp(&self.path);
        if now.is_some() && (now != self.stamp || self.error.is_some()) { self.read(); cx.notify(); }
    }

    pub fn moved(&mut self, to: &Path, cx: &mut App) {
        if self.path == to || self.read_only { return; }
        let old_key = hub_key(&self.path);
        let new_key = hub_key(to);
        let hub = cx.default_global::<Hub>();
        if let Some(w) = hub.0.remove(&old_key).or_else(|| hub.0.remove(&self.path)) { hub.0.insert(new_key, w); }
        self.path = to.to_path_buf();
        if self.error.is_some() && self.folder.is_none() { self.read(); }
    }
}

fn store_doc_id_for_file(st: &crate::shared_store::SharedStore, file: &Path) -> Option<String> {
    let key = st.folder_of_path(file)?;
    let rel = file.strip_prefix(st.top_path(&key)?).ok()?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    st.listed(|tops| tops.iter().filter(|r| r.0 == key).flat_map(|r| &r.1).find(|e| e.meta.rel == rel && e.meta.folder.is_none()).map(|e| e.id.clone()))
}

fn write_folder_body_file(store: Option<&crate::shared_store::SharedStore>, file: &Path, body: &crate::model::Document) -> anyhow::Result<bool> {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let parent = file.parent().map(Path::to_path_buf);
    let id = store.and_then(|st| store_doc_id_for_file(st, file));
    match (store, id) {
        (Some(st), Some(id)) => {
            if folder::page_kind(&name) == Some(false) {
                let mut changed = false;
                st.with(Some(&id), |s| {
                    let mut doc = s.load(&id)?;
                    let empty = blocks_are_empty(&body.blocks);
                    let next_blocks = if empty { vec![crate::model::Block::text("")] } else { body.blocks.clone() };
                    if doc.blocks == next_blocks {
                        return Ok(());
                    }
                    doc.blocks = next_blocks;
                    s.save_editor(&id, &doc)?;
                    changed = true;
                    Ok(())
                })?;
                return Ok(changed);
            }
            let mut changed = false;
            st.with(Some(&id), |s| s.rewrite_text(&id, |t| {
                let next = folder::edit_page_body(&name, t, parent.as_deref(), body).ok().flatten();
                if next.is_some() { changed = true; }
                next
            }))?;
            Ok(changed)
        }
        _ => {
            if fdl_core::doc_crypto::is_encrypted_file(file) {
                anyhow::bail!("Refusing to overwrite encrypted document");
            }
            if fdl_core::lock::lock_flag(file) {
                anyhow::bail!("Refusing to overwrite locked document");
            }
            Ok(folder::write_body_doc(file, body)?)
        }
    }
}

fn write_props(store: Option<&crate::shared_store::SharedStore>, file: &Path, renames: &[(String, String)], sets: &[(String, Option<fdl_core::props::Value>)]) -> anyhow::Result<()> {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let id = store.and_then(|st| {
        let key = st.folder_of_path(file)?;
        let rel = file.strip_prefix(st.top_path(&key)?).ok()?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        st.listed(|tops| tops.iter().filter(|r| r.0 == key).flat_map(|r| &r.1).find(|e| e.meta.rel == rel && e.meta.folder.is_none()).map(|e| e.id.clone()))
    });
    match (store, id) {
        (Some(st), Some(id)) => { st.with(Some(&id), |s| s.rewrite_text(&id, |t| folder::edit_page(&name, t, renames, sets).ok().flatten()))?; }
        _ => { folder::apply(file, renames, sets)?; }
    }
    Ok(())
}

pub fn follow_folders(cx: &mut App, paths: &mut Option<Vec<PathBuf>>) {
    let open: Vec<Entity<BaseState>> = cx.default_global::<Hub>().0.values().filter_map(|w| w.upgrade()).collect();
    for s in open {
        let Some(dir) = s.read(cx).folder.as_ref().map(|_| s.read(cx).path.clone()) else { continue };
        let real = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        let ours = |p: &PathBuf| *p == dir || *p == real || p.parent().is_some_and(|d| d == dir || d == real);
        let hit = match paths.as_mut() { None => true, Some(v) => { let n = v.len(); v.retain(|p| !ours(p)); v.len() != n } };
        if hit { s.update(cx, |s, cx| s.follow_folder(cx)); }
    }
}

fn others_follow(me: EntityId, dir: &Path, cx: &mut App) {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let dir = real(dir);
    let open: Vec<Entity<BaseState>> = cx.default_global::<Hub>().0.values().filter_map(|w| w.upgrade()).filter(|s| s.entity_id() != me).collect();
    for s in open { if s.read(cx).folder.is_some() && real(&s.read(cx).path) == dir { s.update(cx, |s, cx| s.follow_folder(cx)); } }
}

fn others_reload_sqlite(me: EntityId, path: &Path, cx: &mut App) {
    let target = hub_key(path);
    let open: Vec<Entity<BaseState>> = cx.default_global::<Hub>().0.values().filter_map(|w| w.upgrade()).filter(|s| s.entity_id() != me).collect();
    for s in open {
        if s.read(cx).folder.is_none() && hub_key(&s.read(cx).path) == target {
            s.update(cx, |s, cx| s.refresh(cx));
        }
    }
}

pub fn reload(path: &Path, cx: &mut App) {
    let key = hub_key(path);
    let open: Vec<Entity<BaseState>> = cx.default_global::<Hub>().0.values().filter_map(|w| w.upgrade()).collect();
    for s in open {
        if hub_key(&s.read(cx).path) == key {
            s.update(cx, |s, cx| s.refresh(cx));
        }
    }
}

pub fn flush_all(cx: &mut App) -> bool {
    let open: Vec<Entity<BaseState>> = cx.default_global::<Hub>().0.values().filter_map(|w| w.upgrade()).collect();
    let mut all_ok = true;
    for s in open {
        if !s.update(cx, |s, cx| {
            let ok = s.write();
            if !ok { cx.notify(); }
            ok
        }) {
            all_ok = false;
        }
    }
    all_ok
}

fn store_folder_locked(st: &crate::shared_store::SharedStore, dir: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let want = real(dir);
    if let Some((k, _)) = st.top_keys_dirs().into_iter().find(|(_, p)| real(p) == want) {
        return st.is_locked(&crate::shared_store::top_row(&k));
    }
    let Some(key) = st.folder_of_path(dir).or_else(|| st.folder_of_path(&want)) else { return false };
    if st.top_locked(&key) { return true; }
    let Some(top) = st.top_path(&key) else { return false };
    let rel_path = dir.strip_prefix(&top).ok().or_else(|| want.strip_prefix(real(&top)).ok());
    let Some(rel_path) = rel_path else { return false };
    let rel = rel_path.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    let found = st.listed(|tops| {
        tops.iter()
            .filter(|r| r.0 == key)
            .flat_map(|r| &r.1)
            .find(|e| e.meta.folder.is_some() && e.meta.rel == rel)
            .map(|e| e.id.clone())
    });
    found.is_some_and(|id| st.is_locked(&id))
}

pub fn refresh_locks(cx: &mut App) {
    let store = cx.try_global::<crate::shared_store::SharedStore>().cloned();
    let open: Vec<Entity<BaseState>> = cx.default_global::<Hub>().0.values().filter_map(|w| w.upgrade()).collect();
    for s in open {
        s.update(cx, |s, cx| {
            let locked = if s.folder.is_some() {
                fdl_core::lock::lock_flag(&s.path)
                    || store.as_ref().is_some_and(|st| store_folder_locked(st, &s.path))
            } else {
                let hist = s.path.components().any(|c| c.as_os_str() == ".ohmynote")
                    && s.path.components().any(|c| c.as_os_str() == "history");
                hist || fdl_core::lock::lock_flag(&s.path)
                    || store
                        .as_ref()
                        .and_then(|st| store_doc_id_for_file(st, &s.path))
                        .is_some_and(|id| store.as_ref().is_some_and(|st| st.is_locked(&id)))
            };
            if s.read_only != locked {
                if locked { s.write(); }
                s.read_only = locked;
                cx.notify();
            }
        });
    }
}

pub enum TableEvent {
    Close,
    Expand,
    OpenSource,
    TurnIntoLink,
    Shown,
    OpenNote(String),
    OpenPage(PathBuf),
    LibraryChanged,
    NoteSaved(Box<NoteSaved>),
    Toast(&'static str),
}

#[derive(Clone)]
pub struct NoteSaved {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub body: std::sync::Arc<str>,
    pub meta: crate::store::Meta,
}

pub type CellId = (RecId, FieldId);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sel {
    pub anchor: CellId,
    pub head: CellId,
}

pub(crate) enum Drag {
    ColWidth { field: FieldId, x0: f32, w0: f32, w: f32 },
    Select,
    ColMove { field: FieldId, x0: f32, x: f32, off: f32, to: Option<usize>, rename: bool },
    ColSelect { from: FieldId },
    RowMove { ids: Vec<RecId>, to: usize, y0: f32, y: f32, off: f32, moved: bool },
    Thumb { across: bool, p0: f32, s0: f32, per: f32 },
    Fill { rect: (usize, usize, usize, usize), to: usize },
}

pub(crate) struct Filled {
    pub src: Vec<RecId>,
    pub dst: Vec<RecId>,
    pub fields: Vec<FieldId>,
    pub up: bool,
    pub mode: fdl_core::table::fill::Fill,
    pub did: bool,
    pub sel: Sel,
    pub rev: u64,
}

pub(crate) enum Popup {
    FieldMenu(FieldId),
    FieldForm(fields::FieldForm),
    CellMenu(RecId),
    Select { rec: RecId, field: FieldId, editing: Option<OptId> },
    Date { rec: RecId, field: FieldId, year: i64, month: u32 },
    Links { rec: RecId, field: FieldId },
    Files { rec: RecId, field: FieldId },
    NotePick { rec: RecId, field: FieldId, new: bool },
    Panel(panels::Panel),
    ViewMenu(ViewId),
    ViewAdd,
    More,
    Fill,
}

pub(crate) struct Dropdown {
    pub pos: Point<Pixels>,
    pub corner: Anchor,
    pub width: f32,
    pub items: Vec<DropItem>,
    pub pick: Rc<dyn Fn(&mut TableView, usize, &mut Window, &mut Context<TableView>)>,
}

pub(crate) struct DropItem {
    pub label: SharedString,
    pub glyph: Option<&'static str>,
    pub on: bool,
    pub tag: Option<u8>,
}

impl DropItem {
    pub fn new(label: impl Into<SharedString>) -> Self { DropItem { label: label.into(), glyph: None, on: false, tag: None } }
    pub fn on(mut self, on: bool) -> Self { self.on = on; self }
    pub fn glyph(mut self, g: &'static str) -> Self { self.glyph = Some(g); self }
    pub fn tag(mut self, slot: u8) -> Self { self.tag = Some(slot); self }
}

pub(crate) enum Rename { Table(TableId), Field(FieldId), View(ViewId) }

#[derive(Default)]
pub(crate) struct SlideFx { pub rows: HashMap<RecId, crate::sidebar_drag::Spring<1>>, pub cols: HashMap<FieldId, crate::sidebar_drag::Spring<1>>, pub gap: Option<crate::sidebar_drag::Spring<1>>, pub last: Option<web_time::Instant> }

pub struct TableView {
    pub state: Entity<BaseState>,
    pub(crate) focus: FocusHandle,
    pub table: TableId,
    pub view: ViewId,
    pub full: bool,
    pub standalone: bool,
    pub host_read_only: bool,
    pub height: f32,
    pub custom_height: Option<f32>,
    pub linked_doc_id: Option<String>,
    pub linked_title: Option<String>,
    pub(crate) result: Rc<query::ViewResult>,
    pub(crate) tops: Rc<Vec<f32>>,
    pub(crate) order: Rc<HashMap<RecId, usize>>,
    pub(crate) row_of: Rc<Vec<usize>>,
    pub(in crate::table) result_key: (u64, TableId, ViewId, i64, u64),
    pub(crate) sel: Option<Sel>,
    pub(crate) rows_sel: HashSet<RecId>,
    pub(crate) col_sel: Vec<FieldId>,
    pub(crate) editing: Option<CellId>,
    pub(crate) input: Entity<TextField>,
    pub(crate) aux: Entity<TextField>,
    pub(crate) scroll: Point<f32>,
    pub(crate) body: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) lanes: Cell<(f32, f32)>,
    pub(crate) drag: Option<Drag>,
    pub(crate) filled: Option<Filled>,
    pub(crate) popup: Option<(Point<Pixels>, Popup)>,
    pub(crate) dropdown: Option<Dropdown>,
    pub(crate) rename: Option<Rename>,
    pub(crate) expanded: Option<RecId>,
    pub(crate) record: record::RecordUi,
    pub(crate) notes: notes::NotesUi,
    pub(in crate::table) kanban: kanban::KanbanUi,
    pub(in crate::table) calendar: calendar::CalendarUi,
    pub(in crate::table) gantt: gantt::GanttUi,
    pub(in crate::table) form: form::FormUi,
    pub(crate) find: Option<Find>,
    pub(crate) find_input: Entity<TextField>,
    pub(crate) grip_hover: Option<FieldId>,
    pub(crate) slide: std::cell::RefCell<SlideFx>,
    pub(crate) fit_lines: HashMap<CellId, (u64, u32, u8)>,
    pub(crate) anchors: Rc<std::cell::RefCell<HashMap<SharedString, Bounds<Pixels>>>>,
    pub(crate) popup_corner: Option<Anchor>,
    pub(crate) popup_from: Option<String>,
    pub(crate) bar_thumbs: [Rc<crate::design::scroll::Thumb>; 2],
    pub(crate) pages_ask: Option<pages_ask::PagesAsk>,
    _refresh: Task<()>,
    _subs: Vec<Subscription>,
}

pub(crate) struct Find {
    pub hits: Vec<CellId>,
    pub at: usize,
}

impl EventEmitter<TableEvent> for TableView {}

impl Focusable for TableView {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus.clone() }
}

impl TableView {
    pub fn new(state: Entity<BaseState>, shown: &TableRef, full: bool, standalone: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |hint: &str, cx: &mut Context<Self>| cx.new(|cx| { let mut t = TextField::new(crate::settings::label(hint), cx); t.size = text_sm(); t });
        let input = field("", cx);
        input.update(cx, |t, _| t.tab_events = true);
        let aux = field("", cx);
        let find_input = field("查找", cx);
        let mut subs = vec![
            cx.observe(&state, |v, s, cx| {
                let base = &s.read(cx).doc.base;
                if base.table(v.table).is_none() && let Some(t) = base.tables.first() {
                    v.table = t.id;
                    v.view = t.views.first().map_or(0, |x| x.id);
                    v.reset_view_ui();
                    v.popup = None;
                    v.dropdown = None;
                    (v.popup_corner, v.popup_from) = (None, None);
                    v.rename = None;
                    v.find = None;
                }
                cx.notify()
            }),
            cx.subscribe_in(&input, window, |v, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => { v.commit_edit(true, window, cx); v.step(1, 0, false, window, cx); }
                TextFieldEvent::Tab => { v.commit_edit(true, window, cx); v.step(0, 1, false, window, cx); }
                TextFieldEvent::ShiftTab => { v.commit_edit(true, window, cx); v.step(0, -1, false, window, cx); }
                TextFieldEvent::Cancel => v.commit_edit(false, window, cx),
                _ => {}
            }),
            cx.subscribe_in(&aux, window, |v, _, ev: &TextFieldEvent, window, cx| v.aux_event(*ev, window, cx)),
            cx.subscribe_in(&find_input, window, |v, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Changed => v.run_find(cx),
                TextFieldEvent::Submit | TextFieldEvent::Down => v.find_step(1, cx),
                TextFieldEvent::ShiftSubmit | TextFieldEvent::Up => v.find_step(-1, cx),
                TextFieldEvent::Cancel => v.close_find(window, cx),
                _ => {}
            }),
        ];
        subs.push(cx.on_focus_out(&input.focus_handle(cx), window, |v, _, window, cx| if v.editing.is_some() { v.commit_edit(true, window, cx); }));
        subs.push(cx.on_focus_out(&aux.focus_handle(cx), window, |v, _, _, cx| v.finish_rename(true, cx)));
        let refresh = cx.spawn(async move |this, cx| loop {
            if this.update(cx, |v, cx| if v.notes.unseen() { notes::refresh(v, cx) }).is_err() { break; }
            cx.background_executor().timer(Duration::from_secs(2)).await;
            if this.update(cx, |v, cx| { v.state.update(cx, |s, cx| s.refresh(cx)); notes::refresh(v, cx); }).is_err() { break; }
        });
        let (table, view) = {
            let base = &state.read(cx).doc.base;
            fdl_core::table::shown(base, shown).map(|(t, v)| (t.id, v.id)).unwrap_or((0, 0))
        };
        let custom_height = (!standalone && (shown.height - DEFAULT_HEIGHT).abs() > 1. && shown.height >= INLINE_MIN_H)
            .then(|| shown.height.clamp(INLINE_MIN_H, INLINE_MAX_H));
        TableView {
            state, focus: cx.focus_handle(), table, view, full, standalone, host_read_only: false, height: shown.height, custom_height, linked_doc_id: shown.doc_id.clone(), linked_title: None,
            result: Default::default(), tops: Default::default(), order: Default::default(), row_of: Default::default(), result_key: (u64::MAX, 0, 0, 0, 0),
            sel: None, rows_sel: HashSet::new(), col_sel: vec![], editing: None, input, aux, scroll: point(0., 0.),
            body: Rc::new(Cell::new(Bounds::default())), lanes: Cell::new((0., 0.)), drag: None, filled: None, popup: None, dropdown: None, rename: None,
            expanded: None, record: Default::default(), notes: Default::default(), kanban: Default::default(), calendar: Default::default(), gantt: Default::default(), form: Default::default(), find: None, find_input,
            grip_hover: None, slide: Default::default(), fit_lines: HashMap::new(), anchors: Default::default(), popup_corner: None, popup_from: None, bar_thumbs: Default::default(), pages_ask: None, _refresh: refresh, _subs: subs,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) { window.focus(&self.focus, cx); }

    pub fn set_host_read_only(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.host_read_only == on {
            record::sync_body_read_only(self, cx);
            return;
        }
        if on {
            self.commit_pending(cx);
        }
        self.host_read_only = on;
        record::sync_body_read_only(self, cx);
        cx.notify();
    }

    pub(crate) fn is_read_only(&self, cx: &App) -> bool {
        self.host_read_only || self.state.read(cx).read_only
    }

    pub fn has_unsaved_editors(&self) -> bool {
        self.record.has_dirty_body() || self.notes.has_dirty_note()
    }

    pub fn close_locked_crypto_editors(&mut self, cx: &mut Context<Self>) {
        record::close_if_locked_encrypted(self, cx);
        notes::close_if_locked_encrypted(self, cx);
    }

    pub fn has_locked_encrypted_editors(&self, store: &crate::shared_store::SharedStore) -> bool {
        record::has_locked_encrypted(self, store) || notes::has_locked_encrypted(self, store)
    }

    pub fn set_custom_height(&mut self, height: Option<f32>, cx: &mut Context<Self>) {
        self.custom_height = height.map(|h| h.clamp(INLINE_MIN_H, INLINE_MAX_H));
        cx.notify();
    }

    pub(crate) fn record_has_body(&self, r: &Record, cx: &App) -> bool {
        r.has_body() || self.state.read(cx).folder_row_has_body(r.id)
    }

    pub fn shown(&self, cx: &App) -> (Option<String>, Option<String>) {
        let base = &self.state.read(cx).doc.base;
        let t = base.table(self.table);
        (t.map(|t| t.name.clone()), t.and_then(|t| t.view(self.view)).map(|v| v.name.clone()))
    }

    pub(super) fn view_kind(&self, cx: &App) -> ViewKind {
        self.state.read(cx).doc.base.table(self.table).and_then(|t| t.view(self.view)).map_or(ViewKind::Grid, |v| v.kind)
    }

    pub(super) fn commit_doc<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Doc) -> R) -> R {
        if self.host_read_only {
            let mut scratch = self.state.read(cx).doc.clone();
            return f(&mut scratch);
        }
        self.state.update(cx, |s, cx| s.edit(cx, f))
    }

    pub(crate) fn edit<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Doc) -> R) -> R {
        self.commit_doc(cx, f)
    }

    pub(crate) fn edit_view(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut View)) {
        let (t, v) = (self.table, self.view);
        self.commit_doc(cx, |d| d.edit_view(t, v, f));
    }

    pub(super) fn edit_view_joined(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut View)) {
        let (t, v) = (self.table, self.view);
        self.commit_doc(cx, |d| d.edit_view_joined(t, v, f));
    }

    pub(super) fn set_cells(&mut self, cells: Vec<(RecId, FieldId, Value)>, cx: &mut Context<Self>) -> bool {
        let tid = self.table;
        self.commit_doc(cx, |d| d.set_cells(tid, cells))
    }

    pub(super) fn defaults_for(&self, group: Option<&query::Group>, cx: &App) -> Vec<(FieldId, Value)> {
        let st = self.state.read(cx);
        st.doc.base.table(self.table)
            .and_then(|t| t.view(self.view).map(|v| query::defaults_for(t, v, group)))
            .unwrap_or_default()
    }

    pub(super) fn add_record_with(&mut self, extra: Vec<(FieldId, Value)>, apply_defaults: bool, open: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<RecId> {
        self.commit_edit(true, window, cx);
        let mut with = if apply_defaults { self.defaults_for(None, cx) } else { vec![] };
        for (fid, val) in extra {
            with.retain(|(id, _)| *id != fid);
            with.push((fid, val));
        }
        let tid = self.table;
        let id = self.commit_doc(cx, |d| d.add_records(tid, None, 1, &with)).into_iter().next()?;
        self.sync_now(cx);
        if open { self.open_record(id, window, cx); }
        Some(id)
    }

    pub(super) fn open_record(&mut self, rec: RecId, window: &mut Window, cx: &mut Context<Self>) {
        record::open(self, rec, window, cx);
    }

    pub(super) fn close_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        record::close(self, window, cx);
    }

    pub(super) fn open_cell_menu(&mut self, rec: RecId, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.open_popup(pos, Popup::CellMenu(rec), cx);
    }

    pub(super) fn toast(&self, msg: &'static str, cx: &mut Context<Self>) {
        cx.emit(TableEvent::Toast(msg));
    }

    pub(super) fn open_view_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.anchors.borrow().contains_key("tb-t-view") {
            self.hang_popup("tb-t-view", crate::design::Align::End, |v, pos| panels::open(v, panels::Kind::ViewConfig, pos, window, cx));
        } else {
            let b = self.body.get();
            panels::open(self, panels::Kind::ViewConfig, point(b.origin.x + px(crate::design::space::S4), b.origin.y + px(crate::design::space::S4)), window, cx);
        }
    }

    pub(super) fn create_kanban_stack_field(&mut self, cx: &mut Context<Self>) -> Option<FieldId> {
        let (tid, vid) = (self.table, self.view);
        let name = style::label("状态");
        let defaults = [(style::label("待办"), 9u8), (style::label("进行中"), 0u8), (style::label("已完成"), 1u8)];
        self.commit_doc(cx, |d| {
            let mut opts = field::default_opts(FieldType::SingleSelect);
            opts.options = defaults.iter().map(|(n, c)| SelectOption { id: d.base.new_id(), name: n.clone(), color: *c }).collect();
            let fid = d.add_field(tid, None, &name, FieldType::SingleSelect, opts)?;
            d.edit_view(tid, vid, |v| { v.opts.stack = Some(fid); v.opts.folded.clear(); });
            Some(fid)
        })
    }

    pub(super) fn create_date_field(&mut self, cx: &mut Context<Self>) -> Option<FieldId> {
        let (tid, vid) = (self.table, self.view);
        let name = crate::settings::label("日期");
        self.commit_doc(cx, |d| {
            let fid = d.add_field(tid, None, &name, FieldType::Date, field::default_opts(FieldType::Date))?;
            d.edit_view(tid, vid, |v| {
                if v.opts.date.is_none() { v.opts.date = Some(fid); }
                else if v.opts.end.is_none() { v.opts.end = Some(fid); }
            });
            Some(fid)
        })
    }

    pub(super) fn add_select_option(&mut self, fid: FieldId, name: &str, cx: &mut Context<Self>) -> Option<OptId> {
        editors::ensure_option(self, fid, name, cx)
    }

    pub(super) fn date_empty_state(prefix: &'static str, kind: ViewKind, t: &Table, view: &View, cx: &Context<Self>) -> AnyElement {
        let dates: Vec<(FieldId, String)> = t.ordered_fields(view).into_iter()
            .filter(|f| f.ty == FieldType::Date)
            .map(|f| (f.id, f.name.clone())).collect();
        let mut box_ = div().id((prefix, 0usize)).flex_1().min_h_0().flex().flex_col().items_center().justify_center().gap(px(crate::design::space::S3))
            .child(icon(view_glyph(kind), 24., Theme::icon()));
        if !dates.is_empty() {
            let (mk, at) = TableView::mark();
            let list = dates.clone();
            box_ = box_.child(pick_box((prefix, 1usize), div().text_color(Theme::text_placeholder()).child(style::label("选择字段")))
                .w(px(220.)).child(mk).on_click(cx.listener(move |v, _: &ClickEvent, _, cx| {
                    let items: Vec<DropItem> = list.iter().map(|(_, n)| DropItem::new(n.clone()).glyph(field_glyph(FieldType::Date))).collect();
                    let ids: Vec<FieldId> = list.iter().map(|(id, _)| *id).collect();
                    v.open_dropdown(at.get(), 220., items, move |v, k, _, cx| if let Some(&fid) = ids.get(k) {
                        v.edit_view(cx, |view| view.opts.date = Some(fid));
                    }, cx);
                })));
            box_ = box_.child(crate::design::Button::outline((prefix, 2usize)).icon("plus").label(style::label("新建日期字段"))
                .on_click(cx.listener(|v, _, _, cx| { v.create_date_field(cx); })));
        } else {
            box_ = box_.child(crate::design::Button::primary((prefix, 2usize)).icon("plus").label(style::label("新建日期字段"))
                .on_click(cx.listener(|v, _, _, cx| { v.create_date_field(cx); })));
        }
        box_.into_any_element()
    }

    pub(super) fn reset_view_ui(&mut self) {
        self.kanban.reset();
        self.calendar.reset();
        self.gantt.reset();
        self.form.reset();
    }

    pub(super) fn has_view_overlay(&self) -> bool {
        self.kanban.has_overlay() || self.calendar.has_overlay() || self.gantt.has_overlay() || self.form.has_overlay()
    }

    pub(super) fn close_view_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_view_overlay() { return false; }
        self.kanban.close_overlay();
        self.calendar.close_overlay();
        self.gantt.close_overlay();
        self.form.close_overlay();
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(super) fn switch_view(&mut self, vid: ViewId, window: &mut Window, cx: &mut Context<Self>) {
        if self.view == vid { return; }
        let exists = self.state.read(cx).doc.base.table(self.table).and_then(|t| t.view(vid)).is_some();
        if !exists { return; }
        self.commit_edit(true, window, cx);
        self.finish_rename(true, cx);
        self.close_popup(window, cx);
        self.find = None;
        if self.expanded.is_some() { self.close_record(window, cx); }
        self.clear_selection();
        self.drag = None;
        self.scroll = point(0., 0.);
        self.reset_view_ui();
        self.view = vid;
        self.sync_now(cx);
        cx.emit(TableEvent::Shown);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn add_view(&mut self, kind: ViewKind, window: &mut Window, cx: &mut Context<Self>) -> Option<ViewId> {
        let tid = self.table;
        let name = crate::settings::label(kind.label());
        let id = self.commit_doc(cx, |d| d.add_view(tid, kind, &name))?;
        self.switch_view(id, window, cx);
        Some(id)
    }

    pub(super) fn duplicate_view(&mut self, vid: ViewId, window: &mut Window, cx: &mut Context<Self>) -> Option<ViewId> {
        let tid = self.table;
        let id = self.commit_doc(cx, |d| d.duplicate_view(tid, vid))?;
        self.switch_view(id, window, cx);
        Some(id)
    }

    pub(super) fn remove_view(&mut self, vid: ViewId, window: &mut Window, cx: &mut Context<Self>) {
        let tid = self.table;
        let fallback = {
            let st = self.state.read(cx);
            st.doc.base.table(tid).and_then(|t| {
                if t.views.len() <= 1 { return None; }
                let pos = t.views.iter().position(|v| v.id == vid)?;
                t.views.get(if pos > 0 { pos - 1 } else { 1 }).map(|v| v.id)
            })
        };
        let Some(fallback) = fallback else { return };
        if self.commit_doc(cx, |d| d.run_in(tid, vec![Op::RemoveView(vid)])) {
            if self.view == vid { self.switch_view(fallback, window, cx); } else { cx.notify(); }
        }
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let st = state.read(cx);
        let base = &st.doc.base;
        let before = (self.table, self.view);
        if base.table(self.table).is_none() { self.table = base.tables.first().map_or(0, |t| t.id); }
        let Some(t) = base.table(self.table) else { return };
        if t.view(self.view).is_none() { self.view = t.views.first().map_or(0, |v| v.id); }
        let Some(v) = t.view(self.view) else { return };
        let today = field::today();
        let is_grid = v.kind == ViewKind::Grid;
        let fit = is_grid && v.opts.row_height == RowHeight::Fit;
        let widths = if fit { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); for f in t.visible_fields(v) { f.id.hash(&mut h); t.width(v, f.id).to_bits().hash(&mut h); } h.finish() | 1 } else { 0 };
        let key = (st.doc.rev, self.table, self.view, today, widths);
        if key != self.result_key {
            let result = query::run(base, t, v);
            let mut tops = Vec::new();
            let mut row_of = Vec::new();
            if is_grid {
                tops.reserve(result.rows.len() + 1);
                let (mut y, h) = (0., row_px(v.opts.row_height));
                let fitted = fit.then(|| grid::fit_heights(&mut self.fit_lines, base, t, v, &result, cx));
                for (ri, r) in result.rows.iter().enumerate() {
                    tops.push(y);
                    y += match r { query::Row::Group(_) => group_h(), query::Row::Record(_) => fitted.as_ref().map_or(h, |f| f[ri]) };
                }
                tops.push(y);
            }
            let order: HashMap<RecId, usize> = result.records.iter().enumerate().map(|(p, i)| (t.records[*i].id, p)).collect();
            if is_grid {
                row_of = vec![usize::MAX; result.records.len()];
                for (ri, r) in result.rows.iter().enumerate() { if let query::Row::Record(i) = r && let Some(p) = order.get(&t.records[*i].id) { row_of[*p] = ri; } }
            }
            self.order = Rc::new(order);
            self.row_of = Rc::new(row_of);
            self.result = Rc::new(result);
            self.tops = Rc::new(tops);
            self.result_key = key;
            let alive = |c: &CellId| t.record(c.0).is_some() && t.field(c.1).is_some();
            if self.sel.is_some_and(|s| !alive(&s.anchor) || !alive(&s.head)) { self.sel = None; }
            self.rows_sel.retain(|r| t.record(*r).is_some());
            self.col_sel.retain(|f| t.field(*f).is_some());
            if self.expanded.is_some_and(|r| t.record(r).is_none()) { self.expanded = None; }
        }
        match self.expanded {
            Some(rid) => record::sync_body_external(self, rid, cx),
            None => record::clear_body_state(self),
        }
        if before != (self.table, self.view) {
            self.reset_view_ui();
            self.clear_selection();
            self.popup = None;
            self.dropdown = None;
            (self.popup_corner, self.popup_from) = (None, None);
            self.rename = None;
            self.find = None;
            self.drag = None;
            self.scroll = point(0., 0.);
            cx.emit(TableEvent::Shown);
        }
    }

    pub(crate) fn sync_now(&mut self, cx: &mut Context<Self>) { self.sync(cx); }

    pub(crate) fn clear_selection(&mut self) {
        self.sel = None;
        self.rows_sel.clear();
        self.col_sel.clear();
        self.editing = None;
    }

    pub(crate) fn open_popup(&mut self, pos: Point<Pixels>, popup: Popup, cx: &mut Context<Self>) {
        self.dropdown = None;
        self.popup = Some((pos, popup));
        (self.popup_corner, self.popup_from) = (None, None);
        cx.notify();
    }

    pub(crate) fn swap_popup(&mut self, pos: Point<Pixels>, popup: Popup, cx: &mut Context<Self>) {
        let corner = self.popup_corner;
        self.open_popup(pos, popup, cx);
        self.popup_corner = corner;
    }

    pub(crate) fn hang_popup(&mut self, key: &str, align: crate::design::Align, open: impl FnOnce(&mut Self, Point<Pixels>)) {
        let Some(b) = self.anchors.borrow().get(key).copied() else { return };
        let (pos, corner) = crate::design::hang(b, align, None);
        open(self, pos);
        self.popup_corner = Some(corner);
        if self.popup.is_some() { self.popup_from = Some(key.to_string()); }
    }

    pub(crate) fn popup_open_from(&self, key: &str) -> bool { self.popup.is_some() && self.popup_from.as_deref() == Some(key) }

    pub(crate) fn popup_room(&self) -> f32 {
        self.popup.as_ref().map_or(600., |(pos, _)| crate::design::room(*pos, self.popup_corner.unwrap_or(Anchor::TopLeft)))
    }

    pub(crate) fn mark() -> (AnyElement, Rc<Cell<Bounds<Pixels>>>) {
        let b = Rc::new(Cell::new(Bounds::default()));
        let set = b.clone();
        (canvas(move |bounds, _, _| set.set(bounds), |_, _, _, _| {}).absolute().inset_0().into_any_element(), b)
    }

    pub(crate) fn anchor(&self, key: impl Into<SharedString>) -> AnyElement {
        let (record, key) = (self.anchors.clone(), key.into());
        canvas(move |b, _, _| { record.borrow_mut().insert(key.clone(), b); }, |_, _, _, _| {}).absolute().inset_0().into_any_element()
    }

    pub(crate) fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        panels::closing(self, cx);
        if self.popup.take().is_some() || self.dropdown.take().is_some() {
            if !self.input.read(cx).is_focused(window) { window.focus(&self.focus, cx); }
            cx.notify();
        }
    }

    pub(crate) fn open_dropdown(&mut self, from: Bounds<Pixels>, width: f32, items: Vec<DropItem>, pick: impl Fn(&mut TableView, usize, &mut Window, &mut Context<TableView>) + 'static, cx: &mut Context<Self>) {
        let (pos, corner) = crate::design::hang(from, crate::design::Align::Start, None);
        self.dropdown = Some(Dropdown { pos, corner, width: width.max(f32::from(from.size.width)), items, pick: Rc::new(pick) });
        cx.notify();
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) { record::flush_body(self, cx); let before = notes::pointed(self, cx); self.edit(cx, |d| d.undo()); notes::after_history(self, before, cx); }
    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) { record::flush_body(self, cx); let before = notes::pointed(self, cx); self.edit(cx, |d| d.redo()); notes::after_history(self, before, cx); }

    pub fn commit_pending(&mut self, cx: &mut Context<Self>) {
        notes::save(self, cx);
        record::flush_body(self, cx);
        if let Some(cell) = self.editing.take() {
            let text = self.input.read(cx).query().into_owned();
            let tid = self.table;
            self.edit(cx, |d| {
                let Some(f) = d.base.table(tid).and_then(|t| t.field(cell.1)) else { return };
                let v = field::parse(f, &text);
                d.set_cells(tid, vec![(cell.0, cell.1, v)]);
            });
        }
        self.finish_rename(true, cx);
    }

    pub fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(true, window, cx);
        record::flush_body(self, cx);
        self.state.update(cx, |s, _| s.write());
    }

    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() { self.find = Some(Find { hits: vec![], at: 0 }); }
        self.find_input.update(cx, |t, cx| t.select_all_text(cx));
        window.focus(&self.find_input.focus_handle(cx), cx);
        self.run_find(cx);
    }

    pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn run_find(&mut self, cx: &mut Context<Self>) {
        if self.find.is_none() { return; }
        let needle = self.find_input.read(cx).text.clone();
        let hits: Vec<CellId> = {
            let base = &self.state.read(cx).doc.base;
            let Some(t) = base.table(self.table) else { return };
            let Some(v) = t.view(self.view) else { return };
            let fields: Vec<FieldId> = t.visible_fields(v).iter().map(|f| f.id).collect();
            if needle.is_empty() { vec![] } else { query::find(base, t, &self.result.records, &fields, &needle).into_iter().map(|(i, f)| (t.records[i].id, f)).collect() }
        };
        let at = self.find.as_ref().map_or(0, |f| f.at).min(hits.len().saturating_sub(1));
        self.find = Some(Find { hits, at });
        self.find_step(0, cx);
    }

    pub(crate) fn find_step(&mut self, by: i32, cx: &mut Context<Self>) {
        let is_grid = self.view_kind(cx) == ViewKind::Grid;
        let Some(f) = self.find.as_mut() else { return };
        if !f.hits.is_empty() {
            f.at = (f.at as i32 + by).rem_euclid(f.hits.len() as i32) as usize;
            let c = f.hits[f.at];
            if is_grid {
                self.sel = Some(Sel { anchor: c, head: c });
                self.reveal(c, cx);
            }
        }
        cx.notify();
    }

    fn aux_event(&mut self, ev: TextFieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.rename.is_some() {
            match ev {
                TextFieldEvent::Submit => { self.finish_rename(true, cx); window.focus(&self.focus, cx); }
                TextFieldEvent::Cancel => { self.finish_rename(false, cx); window.focus(&self.focus, cx); }
                _ => {}
            }
            cx.notify();
            return;
        }
        editors::aux_event(self, ev, window, cx);
    }

    pub(crate) fn finish_rename(&mut self, save: bool, cx: &mut Context<Self>) {
        let Some(r) = self.rename.take() else { return };
        let name = self.aux.read(cx).text.trim().to_string();
        if save && !name.is_empty() {
            match r {
                Rename::Table(t) => { self.edit(cx, |d| d.rename_table(t, &name)); }
                Rename::View(vid) => { let tid = self.table; self.edit(cx, |d| d.rename_view(tid, vid, &name)); }
                Rename::Field(f) => {
                    let tid = self.table;
                    let field = self.state.read(cx).doc.base.table(tid).and_then(|t| t.field(f)).cloned();
                    if let Some(mut field) = field.filter(|x| x.name != name) { field.name = name; self.edit_pages(crate::settings::tr("修改列名", "Rename column"), false, cx, move |d| { d.change_field(tid, field.clone()); }); }
                }
            }
            cx.emit(TableEvent::Shown);
        }
        cx.notify();
    }

    pub(crate) fn add_text_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(true, window, cx);
        let tid = self.table;
        let Some(fid) = self.edit(cx, |d| d.add_field(tid, None, "", FieldType::Text, field::default_opts(FieldType::Text))) else { return };
        self.col_sel = vec![fid];
        self.sel = None;
        self.rows_sel.clear();
        self.scroll.x = f32::MAX;
        let state = self.state.clone();
        if let Some(t) = state.read(cx).doc.base.table(tid) && let Some(view) = t.view(self.view) {
            let cols = self.cols(t, view);
            self.clamp_scroll(&cols, row_px(view.opts.row_height));
        }
        self.begin_rename(Rename::Field(fid), window, cx);
    }

    pub(crate) fn begin_rename(&mut self, r: Rename, window: &mut Window, cx: &mut Context<Self>) {
        let name = {
            let base = &self.state.read(cx).doc.base;
            match r {
                Rename::Table(t) => base.table(t).map(|t| t.name.clone()),
                Rename::Field(f) => base.table(self.table).and_then(|t| t.field(f)).map(|f| f.name.clone()),
                Rename::View(vid) => base.table(self.table).and_then(|t| t.view(vid)).map(|v| v.name.clone()),
            }
        };
        let Some(name) = name else { return };
        self.popup = None;
        let size = if matches!(r, Rename::Field(_) | Rename::View(_)) { text_sm() } else { 14. };
        self.aux.update(cx, |t, cx| { t.size = size; t.font = matches!(r, Rename::Field(_) | Rename::View(_)).then_some(crate::theme::DOC_UI_FONT); t.line_height = 20.; t.set_placeholder("", cx); t.set_text(&name, cx); t.select_all_text(cx); });
        window.focus(&self.aux.focus_handle(cx), cx);
        self.rename = Some(r);
        cx.notify();
    }
}

impl Render for TableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(cx);
        panels::sync_desc(self, cx);
        if self.editing.is_none() && self.input.read(cx).is_focused(window) { window.focus(&self.focus, cx); }
        let kind = self.view_kind(cx);
        match kind {
            ViewKind::Kanban => kanban::prepare(self, window, cx),
            ViewKind::Calendar => calendar::prepare(self, window, cx),
            ViewKind::Gantt => gantt::prepare(self, window, cx),
            ViewKind::Form => form::prepare(self, window, cx),
            ViewKind::Grid => {}
        }
        if kind != ViewKind::Form && let Some(rid) = self.expanded {
            record::ensure_body_mounted(self, rid, window, cx);
        }
        let state = self.state.clone();
        let st = state.read(cx);
        let is_grid = st.doc.base.table(self.table).and_then(|t| t.view(self.view)).is_some_and(|v| v.kind == ViewKind::Grid);
        let root = div().id("table-view").key_context("Table").track_focus(&self.focus).relative().w_full().when(self.full, |d| d.h_full()).flex().flex_col()
            .bg(Theme::bg_body()).font_family(crate::theme::DOC_UI_FONT).text_size(px(text_sm())).text_color(Theme::text())
            .on_key_down(cx.listener(keys::key_down))
            .when(is_grid && self.sel.is_some() && self.editing.is_none() && self.focus.is_focused(window), |d| {
                let (focus, entity) = (self.focus.clone(), cx.entity());
                d.child(canvas(|_, _, _| {}, move |bounds, _, window, cx| window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)).absolute().size_0())
            })
            .when(self.drag.is_some(), |d| {
                let (a, b) = (cx.weak_entity(), cx.weak_entity());
                d.child(canvas(|_, _, _| {}, move |_, _, window, _| {
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| if phase == DispatchPhase::Capture { let _ = a.update(cx, |v, cx| grid::mouse_move(v, ev, window, cx)); });
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| if phase == DispatchPhase::Capture { let _ = b.update(cx, |v, cx| grid::mouse_up(v, ev, window, cx)); });
                }).absolute().size_full())
            });
        if let Some(e) = st.notice() {
            return root.items_center().justify_center().child(div().text_color(Theme::text_caption()).child(e)).into_any_element();
        }
        let base = &st.doc.base;
        let (Some(t), Some(v)) = (base.table(self.table), base.table(self.table).and_then(|t| t.view(self.view))) else {
            return root.into_any_element();
        };
        if !self.full && is_grid {
            let rows = self.tops.last().copied().unwrap_or(0.) + add_row_h();
            let cap = self.custom_height
                .map(|h| (h - INLINE_HEAD_H - header_h() - 2. - self.lanes.get().1).max(add_row_h()))
                .unwrap_or(INLINE_AUTO_GRID_MAX_H);
            self.scroll.y = self.scroll.y.min((rows - rows.min(cap)).max(0.));
        }
        let main = match v.kind {
            ViewKind::Grid => grid::render(self, base, t, v, window, cx),
            ViewKind::Kanban => kanban::render(self, base, t, v, window, cx),
            ViewKind::Calendar => calendar::render(self, base, t, v, window, cx),
            ViewKind::Gantt => gantt::render(self, base, t, v, window, cx),
            ViewKind::Form => form::render(self, base, t, v, window, cx),
        };
        let main = if !self.full && !is_grid {
            div().relative().flex_1().min_h_0().flex().flex_col()
                .rounded(px(frame_r())).overflow_hidden().bg(Theme::bg_body()).shadow(crate::design::shadow::frame())
                .child(main).into_any_element()
        } else { main };
        let side = (v.kind != ViewKind::Form).then(|| self.expanded.and_then(|r| t.record(r)).map(|r| record::render(self, base, t, v, r, window, cx))).flatten();
        let body = div().flex_1().min_h_0().flex()
            .child(div().relative().flex_1().min_w_0().h_full().flex().flex_col()
                .when(!is_grid, |d| { let b = self.body.clone(); d.child(canvas(move |bounds, _, _| b.set(bounds), |_, _, _, _| {}).absolute().size_full()) })
                .child(main).children(menus::find_bar(self, cx)).children(menus::selection_bar(self, t, cx)))
            .children(side)
            .children(notes::ask(self, window, cx))
            .children(pages_ask::render(self, window, cx));
        let root = if self.full {
            const GAP: f32 = crate::design::PAGE_INSET;
            const RADIUS: f32 = SHEET_R;
            let around: Vec<BoxShadow> = crate::design::shadow::sheet().into_iter().map(|mut s| { s.offset = point(px(0.), px(0.)); s }).collect();
            root.px(px(GAP)).pb(px(GAP)).child(div().relative().flex_1().min_h_0()
                .child(div().absolute().inset_0().rounded(px(RADIUS)).shadow(around))
                .child(crate::ui::squircle_surface(RADIUS, Theme::bg_body()).absolute().inset_0())
                .child(div().absolute().inset_0().rounded(px(RADIUS)).overflow_hidden().flex().flex_col().child(menus::bar(self, t, v, cx)).child(body))
                .child(crate::ui::squircle_outline(RADIUS, 0.5, crate::theme::Theme::line_sheet())))
        } else {
            let rows = self.tops.last().copied().unwrap_or(0.) + add_row_h();
            let h = inline_height(v.kind, self.custom_height, rows, self.lanes.get().1, self.result.records.len());
            self.height = h;
            root.group("tb-block").h(px(h)).overflow_hidden()
                .child(menus::inline_header(self, t, v, cx))
                .child(body)
        };
        root
            .children(menus::popup(self, base, t, v, window, cx))
            .children(menus::dropdown(self, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::hub_key;
    use std::path::Path;

    #[core::prelude::v1::test]
    fn hub_key_normalizes_relative_and_canonical_sqlite_paths() {
        let dir = std::env::temp_dir().join(format!("omn-hub-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sub = dir.join("nested");
        std::fs::create_dir_all(&sub).unwrap();
        let db = dir.join("Tasks.sqlite");
        std::fs::write(&db, b"").unwrap();
        let via_dot = dir.join(".").join("Tasks.sqlite");
        let via_parent = sub.join("..").join("Tasks.sqlite");
        assert_eq!(hub_key(&db), hub_key(&via_dot));
        assert_eq!(hub_key(&db), hub_key(&via_parent));
        assert_eq!(hub_key(Path::new("/a/b/../c/./x.sqlite")), Path::new("/a/c/x.sqlite"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
