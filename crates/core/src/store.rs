use crate::vfs::{PathExt as _, KindExt as _};
use crate::docxml;
use crate::model::Document;
use anyhow::{Context, Result};
use std::io::Write;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use crate::time::now;
use web_time::UNIX_EPOCH;
#[path = "file_history.rs"] mod file_history;
mod save_job;
pub use save_job::{SaveJob, SavedRow, Written};
pub use file_history::{FileState, FileDelta, FileChanges};
#[path = "layout.rs"] mod layout;
pub use layout::{file_name_for, relative, resolve, file_link};
#[path = "shape.rs"] mod shape;
pub use shape::FolderShape;
use layout::{parent_rel, base_name, stem_of, join_rel};
#[path = "migrate.rs"] mod migrate;
#[path = "meta.rs"] mod meta;
pub use meta::{Device, device, set_device_name, set_device_platform, origins};
pub use migrate::{MigrationState, ConsentReason, DeviceHint, MigrationReport, RestoreReport, SyncService, sync_of, sync_drive, set_ubiquity_probe};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, rename = "root_order", skip_serializing_if = "Option::is_none")]
    pub top_order: Option<u64>,
    pub created: u64,
    pub modified: u64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_order: Option<String>,
    #[serde(skip)]
    pub pinned_at: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder_pinned: bool,
    #[serde(default)]
    pub opened: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<PageWidth>,
    #[serde(default = "catalogue_closed_default")]
    pub catalogue_closed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub order: u64,
    #[serde(default, skip_serializing)]
    pub starred: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reading: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "InfoRow::is_default")]
    pub info: InfoRow,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refs_hidden: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_widths: Vec<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_nowrap: Vec<Vec<bool>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_merges: Vec<Vec<[u32; 4]>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_merge_keys: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wraps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unwraps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code_captions: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub markdown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rel: String,
    #[serde(default, skip_serializing_if = "DocKind::is_doc")]
    pub kind: DocKind,
}

impl Meta {
    pub fn local(&self) -> bool { self.path.is_some() }
    pub fn attachment(&self) -> bool { self.path.as_deref().is_some_and(|p| Path::new(p).components().any(|c| c.as_os_str() == ASSETS)) }
    pub fn named_by_file(&self) -> bool { self.markdown || !self.kind.is_doc() || self.read_only_file() }
    pub fn html(&self) -> bool { self.kind.is_doc() && !self.markdown && crate::html_page::is_html_name(self.file_name()) }
    pub fn obsidian_base(&self) -> bool { self.kind.is_doc() && !self.markdown && crate::table::obsidian_base::is_base_name(self.file_name()) }
    pub fn read_only_file(&self) -> bool { self.kind.is_doc() && !self.markdown && read_only_name(self.file_name()) }
    fn file_name(&self) -> &str { base_name(self.path.as_deref().unwrap_or(&self.rel)) }
    pub(crate) fn take_star(&mut self) { if self.starred > 0 { if !self.pinned { self.pinned_at = self.starred; } self.pinned = true; self.starred = 0; } }
}

#[derive(Default, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum DocKind {
    #[default]
    Doc,
    Board,
    Table,
}

impl DocKind {
    pub fn is_doc(&self) -> bool { *self == DocKind::Doc }

    pub fn ext(self, markdown: bool) -> &'static str {
        match self {
            DocKind::Doc => if markdown { "md" } else { "xml" },
            DocKind::Board => "excalidraw",
            DocKind::Table => "sqlite",
        }
    }

    pub fn of_name(name: &str) -> Option<(DocKind, bool)> { crate::shown::kind_of_name(name) }
}

pub fn read_only_name(name: &str) -> bool { crate::html_page::is_html_name(name) || crate::table::obsidian_base::is_base_name(name) }

fn table_file(p: &Path) -> bool { p.file_name().and_then(|n| n.to_str()).and_then(DocKind::of_name).is_some_and(|k| k.0 == DocKind::Table) }

fn catalogue_closed_default() -> bool { true }

impl Default for Meta {
    fn default() -> Self {
        Self {
            folder: None, top_order: None, created: 0, modified: 0, pinned: false, pin_order: None, pinned_at: 0, folder_pinned: false, opened: 0,
            width: None, catalogue_closed: true,
            parent: None, order: 0, starred: 0, reading: false, locked: false,
            info: InfoRow::default(), refs_hidden: false, kept: false, table_widths: vec![], table_nowrap: vec![], table_merges: vec![], table_merge_keys: vec![], folds: vec![], wraps: vec![], unwraps: vec![], code_captions: vec![],
            markdown: false, path: None, name: None, rel: String::new(), kind: DocKind::Doc,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoRow {
    pub hidden: bool,
    pub created: bool,
    pub modified: bool,
}

impl Default for InfoRow {
    fn default() -> Self {
        InfoRow { hidden: false, created: false, modified: true }
    }
}

impl InfoRow {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Meta {
    pub fn place(&self) -> (bool, u64, std::cmp::Reverse<u64>) {
        let placed = if self.parent.is_none() { self.top_order.unwrap_or(0) } else { self.order };
        (placed > 0, placed, std::cmp::Reverse(self.modified))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageWidth {
    #[default]
    Standard,
    Wide,
    Full,
}

impl PageWidth {
    pub fn max(self) -> Option<f32> {
        match self {
            PageWidth::Standard => Some(820.),
            PageWidth::Wide => Some(1020.),
            PageWidth::Full => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feishu: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_size: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSort {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<FolderLook>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_note_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_window_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refs_hide_no_ask: bool,
    #[serde(default, rename = "home_list", skip_serializing_if = "std::ops::Not::not")]
    pub page_list: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub page_phone_list: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page_hidden_cols: Vec<String>,
    #[serde(default, rename = "home_sort", skip_serializing_if = "Option::is_none")]
    pub page_sort: Option<String>,
    #[serde(default, rename = "home_sort_dir", skip_serializing_if = "Option::is_none")]
    pub page_sort_dir: Option<String>,
    #[serde(default, rename = "folders_first", skip_serializing_if = "Option::is_none")]
    pub page_folders_first: Option<bool>,
    #[serde(default, rename = "home_manual_initialized")]
    pub manual_initialized: bool,
    #[serde(default, rename = "folder_sorts", skip_serializing_if = "HashMap::is_empty")]
    pub folder_sorts: HashMap<String, FolderSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_origin: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_display: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub window_maximized: bool,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub scroll_top: HashMap<String, [f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_retention_days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_history: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trash_days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabs: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_tree: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carets: Vec<(String, [u32; 4])>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub top_locked: bool,
}

impl Settings {
    pub fn history_retention_days(&self) -> u32 { self.history_retention_days.unwrap_or(crate::versions::DEFAULT_RETENTION_DAYS) }
    pub fn set_history_retention_days(&mut self, days: u32) { self.history_retention_days = (days != crate::versions::DEFAULT_RETENTION_DAYS).then_some(days); }
    pub fn keeps_history(&self) -> bool { self.local_history != Some(false) }
    pub fn set_keeps_history(&mut self, on: bool) { self.local_history = (!on).then_some(false); }
    pub fn trash_days(&self) -> u64 { self.trash_days.map_or(TRASH_DAYS, |d| (d as u64).clamp(1, TRASH_DAYS)) }
    pub fn set_trash_days(&mut self, n: u64) { self.trash_days = (n.clamp(1, TRASH_DAYS) != TRASH_DAYS).then_some(n.clamp(1, TRASH_DAYS) as u32); }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trashed {
    pub meta: Meta,
    pub deleted: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TrashEntry {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub deleted: u64,
    pub parent: Option<String>,
    pub meta: Meta,
}

pub const TRASH_DAYS: u64 = 30;

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub meta: Meta,
    pub title: String,
    pub icon: Option<String>,
    pub body: std::sync::Arc<str>,
    pub props: Option<std::sync::Arc<str>>,
    pub reminders: Vec<crate::model::InlineReminder>,
    pub links: Vec<crate::model::DocLink>,
    pub note: Option<String>,
    pub top: String,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
}

pub struct Store {
    file_changes: Vec<std::sync::Weak<std::sync::Mutex<Vec<FileDelta>>>>,
    loaded: std::cell::RefCell<HashMap<String, String>>,
    written: std::cell::RefCell<HashMap<String, bool>>,
    copied: std::cell::RefCell<HashMap<String, HashMap<PathBuf, String>>>,
    reads_as: std::sync::Arc<std::sync::Mutex<HashMap<String, ReadsAs>>>,
    comment_seen: std::cell::RefCell<HashMap<String, crate::comments::Sidecar>>,
    parsed: Deferred<ParsedMap>,
    checked: HashMap<String, Option<(web_time::SystemTime, u64)>>,
    inodes: BTreeMap<String, crate::file_ids::Seen>,
    inodes_due: std::cell::Cell<bool>,
    writes: std::cell::Cell<u64>,
    top_dir: PathBuf,
    index: HashMap<String, Meta>,
    foreign: DiskIndex,
    trash: HashMap<String, Trashed>,
    flat: bool,
    pub warnings: Vec<String>,
    pub migrated: Option<MigrationReport>,
    batch: Batch,
    view: std::cell::RefCell<PendingView>,
    v5: bool,
    me: Device,
    clock: std::cell::Cell<u64>,
    seen: std::cell::RefCell<HashMap<String, BTreeMap<String, serde_json::Value>>>,
    merged: std::cell::RefCell<meta::Merged>,
    key: String,
    place_by_hand: bool,
    v6: bool,
    seen_trash: std::cell::RefCell<HashMap<String, serde_json::Value>>,
    purging: std::cell::RefCell<HashSet<String>>,
    synced: std::cell::RefCell<Option<Synced>>,
    tables_kept: std::cell::RefCell<HashMap<String, (meta::Seen, String)>>,
    name_later: std::cell::Cell<Option<bool>>,
    saving: std::sync::Arc<std::sync::Mutex<HashMap<String, usize>>>,
    outside: std::cell::RefCell<HashMap<String, OutsideMerge>>,
    here: meta::Here,
    clean_due: Option<bool>,
    v4_stars: std::cell::OnceCell<HashMap<String, u64>>,
    keys: std::sync::Arc<crate::doc_crypto::SharedKeyCache>,
    top_locked_cache: std::cell::Cell<Option<bool>>,
}

struct Synced {
    read: u64,
    local: Option<meta::Seen>,
    index: HashMap<String, Meta>,
    foreign: DiskIndex,
    trash: HashMap<String, Trashed>,
    whole: bool,
    absent: HashSet<String>,
}

#[derive(Default)]
struct PendingView {
    opened: HashMap<String, u64>,
    scroll: HashMap<String, Option<(usize, f32)>>,
}

impl Drop for Store {
    fn drop(&mut self) { let _ = self.flush_view_state(); crate::writers::flush(&self.top_dir); crate::objects::close(&self.top_dir); }
}

#[derive(Default)]
pub struct ListProgress { pub done: std::sync::atomic::AtomicUsize, pub total: std::sync::atomic::AtomicUsize }

#[derive(Clone, Default)]
struct Parsed { title: String, icon: Option<String>, body: std::sync::Arc<str>, props: Option<std::sync::Arc<str>>, reminders: Vec<crate::model::InlineReminder>, links: Vec<crate::model::DocLink>,
    files: Vec<String>,
    comments: usize, tags: Vec<String>, aliases: Vec<String> }

const PARSED_CACHE: u32 = 13;

type ParsedMap = HashMap<String, (web_time::SystemTime, u64, Parsed)>;

struct Deferred<T> {
    cell: std::sync::OnceLock<T>,
    pending: std::sync::Mutex<Option<Box<dyn FnOnce() -> T + Send>>>,
}

impl<T: Default + Send + 'static> Deferred<T> {
    fn spawn(make: impl FnOnce() -> T + Send + 'static) -> Self {
        #[cfg(not(target_family = "wasm"))]
        if let Ok(h) = std::thread::Builder::new().name("parse-cache".into()).spawn(make) {
            return Deferred {
                cell: std::sync::OnceLock::new(),
                pending: std::sync::Mutex::new(Some(Box::new(move || h.join().unwrap_or_default()))),
            };
        }
        #[cfg(not(target_family = "wasm"))]
        return Deferred::default();
        #[cfg(target_family = "wasm")]
        Deferred::from(make())
    }
}

impl<T: Default> Default for Deferred<T> {
    fn default() -> Self { Deferred::from(T::default()) }
}

impl<T> From<T> for Deferred<T> {
    fn from(v: T) -> Self {
        let cell = std::sync::OnceLock::new();
        let _ = cell.set(v);
        Deferred { cell, pending: std::sync::Mutex::new(None) }
    }
}

impl<T: Default> std::ops::Deref for Deferred<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.cell.get_or_init(|| self.pending.lock().ok().and_then(|mut p| p.take()).map_or_else(T::default, |f| f()))
    }
}

impl<T: Default> std::ops::DerefMut for Deferred<T> {
    fn deref_mut(&mut self) -> &mut T {
        let _ = &**self;
        self.cell.get_mut().expect("made on the first look")
    }
}

impl<T: Default + Clone> Clone for Deferred<T> {
    fn clone(&self) -> Self { Deferred::from((**self).clone()) }
}

impl<T: Default + Clone> Deferred<T> {
    fn hand_over(&self) -> Self {
        if let Some(v) = self.cell.get() { return Deferred::from(v.clone()) }
        match self.pending.lock().ok().and_then(|mut p| p.take()) {
            Some(f) => {
                let _ = self.cell.set(T::default());
                Deferred { cell: std::sync::OnceLock::new(), pending: std::sync::Mutex::new(Some(f)) }
            }
            None => self.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ParsedCache { version: String, docs: HashMap<PathBuf, CachedDoc> }

#[derive(Serialize, Deserialize)]
struct CachedDoc {
    modified: web_time::SystemTime,
    len: u64,
    title: String,
    icon: Option<String>,
    body: String,
    reminders: Vec<(i64, i64, bool, bool)>,
    links: Vec<(String, usize, Vec<(String, Option<String>)>)>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    comments: usize,
    #[serde(default)]
    props: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
}

fn file_links(doc: &Document) -> Vec<String> {
    let mut out: Vec<String> = doc.links().into_iter().filter(|l| layout::file_link(l) || l.starts_with("ohmynote-wiki:")).collect();
    out.extend(crate::markdown::wiki_embeds(&doc.blocks).into_iter().map(|raw| format!("ohmynote-wiki:{raw}")));
    out.sort();
    out.dedup();
    out
}

fn as_href(path: &str) -> String { path.replace('%', "%25").replace('#', "%23").replace('?', "%3F") }

fn parsed_cache_version() -> String { format!("list-{PARSED_CACHE}") }

fn home_local_base_from(home: Option<PathBuf>) -> Option<PathBuf> {
    home.filter(|h| !h.as_os_str().is_empty()).map(|h| h.join(INTERNAL).join("local"))
}

fn home_local_base() -> Option<PathBuf> {
    home_local_base_from(crate::app_dirs::home_env())
}

fn parsed_cache_path_with(root: &Path, key: &str, home: Option<PathBuf>) -> PathBuf {
    let tmp = crate::vfs::temp_dir();
    let base = if let Some(h) = home_local_base_from(home) { h }
        else if cfg!(test) || root.starts_with(&tmp) || tmp.fs_canonicalize().is_ok_and(|t| root.starts_with(t)) { tmp.join("oh-my-notes-local") }
        else { crate::app_dirs::cache_root() };
    base.join("list").join(format!("{key}.json"))
}

fn parsed_cache_path(root: &Path, key: &str) -> PathBuf {
    parsed_cache_path_with(root, key, crate::app_dirs::home_env())
}

fn object_commit(name: &str) -> Option<&str> { name.split_once('-')?.1.split('.').next().filter(|c| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit())) }

struct WriteLock(Vec<crate::vfs::File>, Option<PathBuf>);

impl Drop for WriteLock {
    fn drop(&mut self) {
        for f in self.0.iter().rev() { let _ = f.unlock(); }
        if let Some(dir) = &self.1 { crate::writers::flush(dir) }
    }
}

fn lock_file(path: &Path) -> Result<crate::vfs::File> {
    if let Some(dir) = path.parent() { crate::vfs::create_dir_all(dir)?; }
    let f = crate::vfs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    f.lock()?;
    Ok(f)
}

fn lock_path_at(root: &Path) -> PathBuf {
    let id = reread::<FormatMarker>(&root.join(INTERNAL).join("format.json")).map(|m| m.id).unwrap_or_default();
    let name = if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { id } else { library_key(root) };
    local_base(root).join("locks").join(format!("{name}.lock"))
}

#[derive(Default)]
struct Batch { lock: Option<WriteLock>, depth: u32, index: std::cell::Cell<bool>, dirs: std::cell::RefCell<Vec<PathBuf>> }

pub const FORMAT: u32 = 6;

pub const OFF_THREAD_BYTES: u64 = 1 << 20;
pub use crate::markdown_split::PROGRESSIVE_BYTES;

pub struct MarkdownLoad { path: PathBuf, title: String, base: Option<PathBuf> }

pub struct PreviewLoad { path: PathBuf, title: String, base: Option<PathBuf>, kind: DocKind, markdown: bool, html: bool }

pub struct ReadPreview { path: PathBuf, text: String, doc: Document }

impl PreviewLoad {
    pub fn run(self) -> Result<ReadPreview> {
        let text = Store::read_page_text(&self.path)?;
        let doc = if self.kind == DocKind::Board {
            crate::whiteboard::parse_file(&text, &self.title)?
        } else if self.html {
            let mut doc = crate::html_page::read(&text, "", self.path.parent());
            doc.title = crate::model::RichText::plain(self.title);
            doc
        } else if self.markdown {
            crate::markdown::parse_file(&text, &self.title, self.base.as_deref())
        } else {
            docxml::parse(&text)?
        };
        Ok(ReadPreview { path: self.path, text, doc })
    }
}

pub struct MarkdownRest(std::sync::mpsc::Receiver<(Document, Vec<usize>)>);

impl MarkdownRest {
    pub fn take(&self, wait: bool) -> Option<(Document, Vec<usize>)> {
        if wait { self.0.recv().ok() } else { self.0.try_recv().ok() }
    }
}

pub struct ReadMarkdown { path: PathBuf, text: String, doc: Document, gaps: Vec<usize>, rest: Option<MarkdownRest> }

impl ReadMarkdown {
    pub fn first_part(&self) -> Option<usize> { self.rest.as_ref().map(|_| self.doc.blocks.len()) }
}

impl MarkdownLoad {
    pub fn run(self) -> Result<ReadMarkdown> {
        let text = crate::vfs::read_to_string(&self.path)?;
        #[cfg(not(target_family = "wasm"))]
        if let Some(at) = crate::markdown_split::split_point(&text) {
            let (tx, rx) = std::sync::mpsc::channel();
            let (whole, title, base) = (text.clone(), self.title.clone(), self.base.clone());
            std::thread::Builder::new()
                .name("markdown-rest".into())
                .spawn(move || { let _ = tx.send(crate::markdown::parse_file_with_gaps(&whole, &title, base.as_deref())); })?;
            let (doc, gaps) = crate::markdown::parse_file_with_gaps(&text[..at], &self.title, self.base.as_deref());
            return Ok(ReadMarkdown { path: self.path, text, doc, gaps, rest: Some(MarkdownRest(rx)) });
        }
        let (doc, gaps) = crate::markdown::parse_file_with_gaps(&text, &self.title, self.base.as_deref());
        Ok(ReadMarkdown { path: self.path, text, doc, gaps, rest: None })
    }
}

pub(super) struct ReadsAs {
    disk: u64,
    text: std::sync::Arc<String>,
    links: Vec<String>,
    mentions: HashMap<String, String>,
    copied: Option<HashMap<PathBuf, String>>,
}

fn text_hash(t: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

pub const NOT_DOWNLOADED: &str = "这篇文档还在从 iCloud 下载，请稍后再打开";
pub const INTERNAL: &str = ".ohmynote";
pub const COMMENTS: &str = "comments";
pub const ASSETS: &str = ".assets";

#[path = "folders.rs"]
mod folders;
#[path = "subdocs.rs"]
mod subdocs;
#[path = "across.rs"]
mod across;
#[path = "reid.rs"]
mod reid;
#[path = "guide_import.rs"]
mod guide_import;
pub use across::Place;

#[derive(Serialize, Deserialize)]
struct FormatMarker {
    format: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FormatCheck {
    Missing,
    Valid(u32),
    Newer,
    Corrupt(String),
    Io(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Attached {
    #[serde(default)]
    id: String,
    #[serde(default)]
    created: u64,
    #[serde(default)]
    modified: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    starred: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pin_order: Option<String>,
    #[serde(skip)]
    pinned_at: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    folder_pinned: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    order: u64,
    #[serde(default, rename = "root_order", skip_serializing_if = "Option::is_none")]
    top_order: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<PageWidth>,
    #[serde(default = "catalogue_closed_default", skip_serializing_if = "Clone::clone")]
    catalogue_closed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reading: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    locked: bool,
    #[serde(default, skip_serializing_if = "InfoRow::is_default")]
    info: InfoRow,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    refs_hidden: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    kept: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    table_widths: Vec<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    table_nowrap: Vec<Vec<bool>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    table_merges: Vec<Vec<[u32; 4]>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    table_merge_keys: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    folds: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    wraps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unwraps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    code_captions: Vec<(String, String)>,
}

type DiskIndex = BTreeMap<String, Attached>;

impl Attached {
    fn of(id: &str, m: &Meta) -> Self {
        Attached { id: id.to_string(), created: m.created, modified: m.modified, pinned: m.pinned, starred: 0, pin_order: m.pin_order.clone(), pinned_at: m.pinned_at, folder_pinned: m.folder_pinned, order: m.order, top_order: m.top_order,
            width: m.width, catalogue_closed: m.catalogue_closed, reading: m.reading, locked: m.locked, info: m.info, refs_hidden: m.refs_hidden, kept: m.kept, table_widths: m.table_widths.clone(), table_nowrap: m.table_nowrap.clone(), table_merges: m.table_merges.clone(), table_merge_keys: m.table_merge_keys.clone(), folds: m.folds.clone(), wraps: m.wraps.clone(), unwraps: m.unwraps.clone(), code_captions: m.code_captions.clone() }
    }
    fn meta(&self) -> Meta {
        Meta { created: self.created, modified: self.modified, pinned: self.pinned || self.starred > 0, pin_order: self.pin_order.clone(),
            pinned_at: if self.pinned_at > 0 || self.pinned { self.pinned_at } else { self.starred }, folder_pinned: self.folder_pinned, order: self.order, top_order: self.top_order,
            width: self.width, catalogue_closed: self.catalogue_closed, reading: self.reading, locked: self.locked, info: self.info, refs_hidden: self.refs_hidden, kept: self.kept, table_widths: self.table_widths.clone(), table_nowrap: self.table_nowrap.clone(), table_merges: self.table_merges.clone(), table_merge_keys: self.table_merge_keys.clone(), folds: self.folds.clone(), wraps: self.wraps.clone(), unwraps: self.unwraps.clone(), code_captions: self.code_captions.clone(), ..Default::default() }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Local {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    opened: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, Meta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quick_note_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    document_window_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_size: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_origin: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_display: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    window_maximized: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    marked: std::collections::BTreeSet<String>,
}

pub const DEFAULT_NAME: &str = "Oh My Notes";
pub const LEGACY_DEFAULT_NAME: &str = "Oh My Note";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Location { path: PathBuf }

#[derive(Clone, Debug)]
pub struct OutsideMerge {
    pub doc: Document,
    pub conflicts: usize,
    pub by: String,
}

static ROOT: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

fn replace(tmp: &Path, path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    for wait in [5, 10, 20, 40, 80, 160, 320, 400] {
        match crate::vfs::rename(tmp, path) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => std::thread::sleep(std::time::Duration::from_millis(wait)),
            r => return r,
        }
    }
    crate::vfs::rename(tmp, path)
}

pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<()> { write_atomic_then(path, bytes, true) }

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Flush {
    Full,
    Ordered,
}

pub(crate) fn sync_file(file: &crate::vfs::File, flush: Flush) -> std::io::Result<()> {
    #[cfg(all(target_vendor = "apple", not(test)))]
    if flush == Flush::Ordered {
        use std::os::fd::AsRawFd;
        unsafe extern "C" { fn fcntl(fd: i32, cmd: i32, ...) -> i32; }
        const F_BARRIERFSYNC: i32 = 85;
        if unsafe { fcntl(file.as_raw_fd(), F_BARRIERFSYNC) } == 0 { return Ok(()) }
    }
    #[cfg(any(not(target_vendor = "apple"), test))]
    let _ = flush;
    crate::vfs::sync_all(file)
}

fn write_atomic_then(path: &std::path::Path, bytes: &[u8], sync_dir: bool) -> Result<()> { write_atomic_with(path, bytes, sync_dir, Flush::Full) }

pub(crate) fn write_atomic_with(path: &std::path::Path, bytes: &[u8], sync_dir: bool, flush: Flush) -> Result<()> {
    write_atomic_fill(path, sync_dir, flush, &mut |f| f.write_all(bytes))
}

pub(crate) fn write_atomic_stream(path: &std::path::Path, fill: &mut dyn FnMut(&mut dyn Write) -> std::io::Result<()>) -> Result<()> {
    write_atomic_fill(path, true, Flush::Full, fill)
}

fn write_atomic_fill(path: &std::path::Path, sync_dir: bool, flush: Flush, fill: &mut dyn FnMut(&mut dyn Write) -> std::io::Result<()>) -> Result<()> {
    if held(path) { return Err(not_written(path)) }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let tmp = PathBuf::from(tmp);
    #[cfg(test)]
    SYNCED_WRITES.with(|n| n.set(n.get() + 1));
    let result = (|| -> Result<()> {
        let mut file = crate::vfs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        fill(&mut file)?;
        sync_file(&file, flush)?;
        drop(file);
        #[cfg(test)]
        if meta::crash_point() { anyhow::bail!("simulated crash before replacing {}", path.display()) }
        let guard = crate::lock::TempUnlockGuard::acquire(path).with_context(|| format!("unlocking {}", path.display()))?;
        replace(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
        guard.restore_now().with_context(|| format!("relocking {}", path.display()))?;
        #[cfg(unix)]
        if sync_dir && let Some(parent) = path.parent() { sync_file(&crate::vfs::File::open(parent)?, flush)?; }
        #[cfg(not(unix))]
        let _ = sync_dir;
        Ok(())
    })();
    if result.is_err() { let _ = crate::vfs::remove_file(&tmp); }
    result
}

fn decoded(text: &str) -> String {
    let unescaped = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    let b = unescaped.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |at: usize| b.get(at).and_then(|&c| (c as char).to_digit(16)).map(|d| d as u8);
        match (b[i], hex(i + 1), hex(i + 2), b.get(i + 1)) {
            (b'%', Some(h), Some(l), _) => { out.push(h << 4 | l); i += 3 }
            (b'\\', _, _, Some(&c)) if c.is_ascii_punctuation() => { out.push(c); i += 2 }
            (c, ..) => { out.push(c); i += 1 }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn not_written(path: &Path) -> anyhow::Error {
    anyhow::anyhow!("{}被 iCloud 移到了云端（优化 Mac 储存空间），这次没能下载回来；为免覆盖其他设备的内容，没有保存。请确认已联网、iCloud 云盘正常，稍后再试", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())
}

fn write_cache(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let tmp = PathBuf::from(tmp);
    let r = crate::vfs::write(&tmp, bytes).and_then(|_| replace(&tmp, path));
    if r.is_err() { let _ = crate::vfs::remove_file(&tmp); }
    Ok(r?)
}

fn with_suffix(path: &std::path::Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

static HELD: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn hold_dataless(path: &Path) -> bool {
    if !crate::vfs::is_dataless(path) { return false }
    let mut h = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if !h.iter().any(|p| p == path) { h.push(path.to_path_buf()); }
    true
}

fn held(path: &Path) -> bool { HELD.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|p| p == path) }

pub(crate) fn unhold(path: &Path) { HELD.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p != path); }

pub(crate) fn placeholder_only(path: &Path) -> bool { !path.fs_exists() && layout::placeholder(path).is_some_and(|p| p.fs_exists()) }

pub(crate) fn in_cloud(path: &Path) -> bool { crate::vfs::is_dataless(path) || placeholder_only(path) }

const FETCH_WAIT: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 300 } else { 6000 });
const FETCH_RESPITE: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(test)]
thread_local! {
    static ARRIVING: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(test)]
pub(crate) fn arrives_when_asked(path: &Path) { ARRIVING.with(|a| a.borrow_mut().push(path.to_path_buf())); }

fn ask_download(path: &Path) {
    #[cfg(test)]
    if ARRIVING.with(|a| a.borrow().iter().any(|p| p == path)) {
        crate::vfs::set_dataless(path, false);
        if let Some(ph) = layout::placeholder(path).filter(|ph| ph.fs_exists()) { let _ = crate::vfs::rename(ph, path); }
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let ask = layout::placeholder(path).filter(|ph| !path.fs_exists() && ph.fs_exists()).unwrap_or_else(|| path.to_path_buf());
        let _ = std::process::Command::new("/usr/bin/brctl").arg("download").arg(ask).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = path;
}

pub(crate) fn fetch(paths: &[PathBuf]) -> bool {
    static GAVE_UP: std::sync::Mutex<Option<web_time::Instant>> = std::sync::Mutex::new(None);
    for p in paths { ask_download(p); }
    let here = || paths.iter().all(|p| !in_cloud(p));
    #[cfg(not(target_family = "wasm"))]
    if !here() && GAVE_UP.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|t| t.elapsed() >= FETCH_RESPITE) {
        let start = web_time::Instant::now();
        while !here() && start.elapsed() < FETCH_WAIT { std::thread::sleep(std::time::Duration::from_millis(40)); }
        if !here() { *GAVE_UP.lock().unwrap_or_else(|e| e.into_inner()) = Some(web_time::Instant::now()); }
    }
    HELD.lock().unwrap_or_else(|e| e.into_inner()).retain(|h| !paths.contains(h) || in_cloud(h));
    here()
}

pub(crate) fn not_downloaded(what: &str) -> String { format!("{what}还在 iCloud 上没有下载，这次没有读取") }

fn load_json<T: serde::de::DeserializeOwned + Default>(path: &std::path::Path, what: &str, warnings: &mut Vec<String>) -> T {
    if hold_dataless(path) { warnings.push(not_downloaded(what)); return T::default() }
    let bytes = match crate::vfs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            warnings.push(format!("无法读取{what}：{e}"));
            return T::default();
        }
    };
    if let Ok(v) = serde_json::from_slice(&bytes) {
        return v;
    }
    let aside = with_suffix(path, &format!(".corrupt-{}", now()));
    let _ = crate::vfs::rename(path, &aside);
    let name = aside.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match crate::vfs::read(with_suffix(path, ".bak")).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(v) => {
            warnings.push(format!("{what}已损坏，已从备份恢复（原文件保留为 {name}）"));
            v
        }
        None => {
            warnings.push(format!("{what}已损坏且没有可用备份，部分文档的置顶、排序等信息已重置（原文件保留为 {name}）"));
            T::default()
        }
    }
}

fn foreign_of(disk: &DiskIndex) -> DiskIndex {
    disk.iter().filter(|(k, _)| !k.ends_with('/') && !k.split('/').any(unlisted_part) && DocKind::of_name(k).is_none())
        .map(|(k, a)| (k.clone(), a.clone())).collect()
}

fn reread<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Option<T> {
    if hold_dataless(path) { return None }
    serde_json::from_slice(&crate::vfs::read(path).ok()?).ok()
}

fn save_json<T: Serialize>(path: &std::path::Path, v: &T) -> Result<()> {
    if hold_dataless(path) || placeholder_only(path) { return Err(not_written(path)) }
    let bytes = serde_json::to_vec_pretty(v)?;
    match crate::vfs::read(path) {
        Ok(old) if old == bytes => return Ok(()),
        Ok(old) => write_atomic(&with_suffix(path, ".bak"), &old)?,
        Err(_) => {}
    }
    write_atomic(path, &bytes)
}

pub fn image_path(src: &str) -> Option<PathBuf> { image_path_in(&Store::active_dir(), src) }

pub fn image_path_in(root: &Path, src: &str) -> Option<PathBuf> {
    let p = crate::markdown::file_url(src).unwrap_or_else(|| PathBuf::from(src));
    if p.fs_is_absolute() {
        return Some(moved_asset(root, &p).unwrap_or(p));
    }
    if crate::paths::is_absolute_anywhere(src) { return in_assets(root, src) }
    (!src.is_empty() && !src.contains(':') && src.contains(['/', '\\'])).then(|| crate::paths::resolve(src, root))
}

fn moved_asset(root: &Path, p: &Path) -> Option<PathBuf> {
    if p.fs_exists() { return None; }
    in_assets(root, &p.to_string_lossy())
}

fn in_assets(root: &Path, written: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = crate::paths::parts(written).collect();
    let dir = Store::assets_in(root);
    (0..parts.len()).rev().filter(|&i| matches!(parts[i], "assets" | ".assets")).find_map(|i| {
        let rest = &parts[i + 1..];
        if rest.is_empty() || rest.contains(&"..") { return None; }
        Some(rest.iter().fold(dir.clone(), |p, s| p.join(s))).filter(|q| q.fs_exists())
    })
}

pub fn export_path(src: &str) -> Option<PathBuf> {
    export_path_in(&Store::active_dir(), src)
}

pub fn export_path_in(root: &std::path::Path, src: &str) -> Option<PathBuf> {
    let root = root.fs_canonicalize().ok()?;
    let url = crate::markdown::file_url(src);
    let raw = url.as_deref().unwrap_or(std::path::Path::new(src));
    let path = if raw.fs_is_absolute() { moved_asset(&root, raw).unwrap_or_else(|| raw.to_path_buf()) } else { root.join(raw) }.fs_canonicalize().ok()?;
    (path.starts_with(root) && path.fs_is_file()).then_some(path)
}

pub const EXPORT_FILE_LIMIT: u64 = 256 * 1024 * 1024;

pub fn read_bounded(path: &std::path::Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = crate::vfs::File::open(path)?;
    anyhow::ensure!(file.metadata()?.len() <= limit, "文件超过导出大小限制");
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() as u64 <= limit, "文件超过导出大小限制");
    Ok(bytes)
}

pub fn library_key(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    root.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn local_file_for(root: &Path, key: &str) -> PathBuf { local_base(root).join("libraries").join(format!("{key}.json")) }

fn local_base_with(root: &Path, home: Option<PathBuf>) -> PathBuf {
    if let Some(h) = home_local_base_from(home) { return h; }
    let tmp = crate::vfs::temp_dir();
    if cfg!(test) || (!root.as_os_str().is_empty() && (root.starts_with(&tmp) || tmp.fs_canonicalize().is_ok_and(|t| root.starts_with(t)))) { tmp.join("oh-my-notes-local") }
    else { crate::app_dirs::local_root() }
}

fn local_base(root: &Path) -> PathBuf {
    local_base_with(root, crate::app_dirs::home_env())
}

pub fn local_data_dir() -> PathBuf { local_base(Path::new("")) }

const BAD_ID: &str = "无效的文档编号";
const FROM_OUTSIDE: &str = "恢复的文档原是文档库以外的文件，已放进文档库";
const OUTSIDE: &str = "回收站中的这项内容指向文档库以外，未恢复";

fn safe_entry_id(id: &str) -> bool {
    (id.len() == 36 && uuid::Uuid::try_parse(id).is_ok()) || (!id.is_empty() && !id.contains('.') && layout::file_name_for(id) == id)
}

fn checked_trash(mut entries: HashMap<String, Trashed>) -> HashMap<String, Trashed> {
    entries.retain(|id, _| safe_entry_id(id));
    entries
}

fn listed(key: &str) -> bool {
    let rel = key.trim_end_matches('/');
    !(rel.is_empty() || rel.split('/').any(unlisted_part) || (!key.ends_with('/') && DocKind::of_name(rel).is_none()))
}

fn unlisted_part(p: &str) -> bool { p.is_empty() || p.starts_with('.') || (cfg!(windows) && p.contains(['\\', ':'])) }

fn recovery_dir_with(key: &str, home: Option<PathBuf>) -> PathBuf {
    let base = if let Some(h) = home_local_base_from(home) { h }
        else if cfg!(test) { crate::vfs::temp_dir().join("oh-my-notes-local") }
        else { crate::app_dirs::local_root() };
    base.join("recovery").join(key)
}

fn recovery_dir_for(key: &str) -> PathBuf {
    recovery_dir_with(key, crate::app_dirs::home_env())
}

fn derive_tree(index: &mut HashMap<String, Meta>) {
    let folders: HashMap<String, String> = index.iter().filter(|(_, m)| m.folder.is_some() && !m.rel.is_empty()).map(|(k, m)| (m.rel.clone(), k.clone())).collect();
    for m in index.values_mut() {
        if m.local() || m.rel.is_empty() { continue; }
        let name = base_name(&m.rel).to_string();
        if m.folder.is_some() { m.folder = Some(name); }
        else {
            (m.kind, m.markdown) = DocKind::of_name(&name).unwrap_or_default();
            m.name = m.named_by_file().then(|| stem_of(&name).to_string());
        }
        let up = parent_rel(&m.rel);
        m.parent = (!up.is_empty()).then(|| folders.get(up).cloned()).flatten();
    }
}

fn ext_of(m: &Meta) -> &str {
    let name = base_name(&m.rel);
    match name.rsplit_once('.') { Some((_, e)) if DocKind::of_name(name) == Some((m.kind, m.markdown)) => e, _ => m.kind.ext(m.markdown) }
}

impl Store {
    pub fn active_dir() -> PathBuf {
        if let Some(p) = ROOT.read().unwrap_or_else(|e| e.into_inner()).clone() { return p }
        Self::legacy_dir()
    }

    pub fn set_active_dir(root: &Path) {
        let mut r = ROOT.write().unwrap_or_else(|e| e.into_inner());
        if r.as_deref() != Some(root) { *r = Some(root.to_path_buf()); }
    }

    #[cfg(test)]
    fn assert_not_real_user_library(path: &Path) {
        let docs = Self::documents();
        let norm = |p: &Path| p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let p = norm(path);
        for name in [DEFAULT_NAME, LEGACY_DEFAULT_NAME] {
            let r = norm(&docs.join(name));
            assert!(!p.starts_with(&r), "test attempted to resolve real user library {}", p.display());
        }
    }

    #[cfg(test)]
    fn assert_test_isolated(path: &Path) {
        Self::assert_not_real_user_library(path);
        let norm = |p: &Path| p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let p = norm(path);
        let tmp = crate::vfs::temp_dir();
        let in_tmp = path.starts_with(&tmp) || p.starts_with(norm(&tmp))
            || (cfg!(unix) && (path.starts_with("/tmp") || p.starts_with(norm(Path::new("/tmp")))));
        assert!(in_tmp, "test path {} is outside temp dir {}", path.display(), tmp.display());
    }

    pub fn legacy_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(p) = crate::app_dirs::home_env() {
                Self::assert_test_isolated(&p);
                return p;
            }
            crate::vfs::temp_dir().join("oh-my-notes-test-legacy-unset")
        }
        #[cfg(not(test))]
        crate::app_dirs::home_env()
            .unwrap_or_else(|| Self::chosen(crate::vfs::read(Self::location_file()).ok().and_then(|b| serde_json::from_slice::<Location>(&b).ok()).map(|l| crate::paths::rehome(l.path)), Self::default_dir))
    }

    fn needs_no_pointer(root: &Path, docs: &Path) -> bool { root == Self::default_in(docs) }

    fn chosen(remembered: Option<PathBuf>, default: impl FnOnce() -> PathBuf) -> PathBuf {
        remembered.filter(|p| p.fs_is_absolute()).unwrap_or_else(default)
    }

    pub fn default_dir() -> PathBuf {
        #[cfg(test)]
        panic!("Store::default_dir() must not be called in tests without an isolated temp dir");
        #[cfg(not(test))]
        {
            if cfg!(target_family = "wasm") { return PathBuf::from("/").join(DEFAULT_NAME) }
            Self::default_in(&Self::documents())
        }
    }

    fn documents() -> PathBuf { dirs::document_dir().or_else(|| dirs::home_dir().map(|h| h.join("Documents"))).unwrap_or_else(|| PathBuf::from(".")) }

    pub fn default_in(docs: &Path) -> PathBuf {
        let preferred = docs.join(DEFAULT_NAME);
        if !preferred.fs_exists() {
            let legacy = docs.join(LEGACY_DEFAULT_NAME);
            if legacy.fs_is_dir() { return legacy; }
        }
        preferred
    }

    pub fn app_data_dir() -> PathBuf {
        #[cfg(test)]
        {
            Self::settings_dir_with(crate::app_dirs::home_env())
        }
        #[cfg(not(test))]
        {
            if let Some(root) = crate::app_dirs::home_env() {
                return if Self::flat_at(&root) { root } else { root.join(INTERNAL) };
            }
            crate::app_dirs::config_root()
        }
    }

    #[cfg(test)]
    fn settings_dir_with(home: Option<PathBuf>) -> PathBuf {
        let home = home.filter(|h| !h.as_os_str().is_empty())
            .expect("Store::settings_dir() must not be called in tests without OH_MY_NOTES_HOME");
        Self::assert_test_isolated(&home);
        let d = if Self::flat_at(&home) { home } else { home.join(INTERNAL) };
        let _ = crate::vfs::create_dir_all(&d);
        d
    }

    pub fn settings_dir() -> PathBuf {
        #[cfg(test)]
        {
            Self::settings_dir_with(crate::app_dirs::home_env())
        }
        #[cfg(not(test))]
        {
            let legacy = || { let root = Self::legacy_dir(); if Self::flat_at(&root) { root } else { root.join(INTERNAL) } };
            if crate::app_dirs::home_env().is_some() || cfg!(target_family = "wasm") {
                let d = legacy();
                let _ = crate::vfs::create_dir_all(&d);
                return d;
            }
            let d = crate::app_dirs::config_root().join("settings");
            if !d.fs_is_dir() {
                let from = legacy();
                let _ = crate::vfs::create_dir_all(&d);
                for name in ["preferences.json", "shortcuts.json", "emoji.json", "settings.json"] {
                    if from.join(name).fs_is_file() { let _ = crate::vfs::copy(from.join(name), d.join(name)); }
                }
                if let Ok(rd) = crate::vfs::read_dir(from.join("themes")) {
                    let _ = crate::vfs::create_dir_all(d.join("themes"));
                    for e in rd.flatten() { if e.path().fs_is_file() { let _ = crate::vfs::copy(e.path(), d.join("themes").join(e.file_name())); } }
                }
                let legacy = Self::legacy_dir();
                let local: Local = reread(&local_file_for(&legacy, &library_key(&legacy))).unwrap_or_default();
                let mut s: Settings = reread(&d.join("settings.json")).unwrap_or_default();
                (s.window_size, s.window_origin, s.window_display, s.quick_note_size) = (local.window_size, local.window_origin, local.window_display, local.quick_note_size.or(s.quick_note_size));
                if let Ok(b) = serde_json::to_vec_pretty(&s) { let _ = write_atomic(&d.join("settings.json"), &b); }
            }
            d
        }
    }

    pub fn themes_dir_of(root: &Path) -> PathBuf { if Self::flat_at(root) { root.join("themes") } else { root.join(INTERNAL).join("themes") } }

    pub fn app_settings() -> Settings { reread(&Self::settings_dir().join("settings.json")).unwrap_or_default() }

    pub fn save_app_settings(s: &Settings) -> Result<()> { save_json(&Self::settings_dir().join("settings.json"), s) }

    pub fn flat_at(root: &Path) -> bool { !root.join(INTERNAL).join("format.json").fs_is_file() && migrate::legacy(root) }

    pub fn assets_in(root: &Path) -> PathBuf { root.join(if Self::flat_at(root) { "assets" } else { ASSETS }) }

    pub fn shape_at(root: &Path) -> u64 {
        shape::read(&shape::directory(root), &mut |_| {}).0
    }

    pub fn unused_assets_at(root: PathBuf, live: Vec<String>, outside: Vec<PathBuf>) -> Result<Vec<(String, u64)>> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
            let rd = match crate::vfs::read_dir(dir) {
                Ok(rd) => rd,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
            };
            for e in rd {
                let e = e?;
                let t = e.file_type()?;
                if t.fs_is_dir() { walk(&e.path(), out)? } else if t.fs_is_file() { out.push(e.path()) }
            }
            Ok(())
        }
        fn scan(dir: &Path, out: &mut Vec<PathBuf>, dirs: &mut Vec<PathBuf>) -> Result<()> {
            let found = layout::scan(dir, &mut |_, _, _, _| true);
            if found.partial { anyhow::bail!("a folder under {} could not be read", dir.display()) }
            if let Some(p) = found.pending.first() { anyhow::bail!("{} is not downloaded from iCloud", dir.join(p).display()) }
            out.extend(found.docs.iter().map(|rel| dir.join(rel)));
            dirs.extend(found.dirs.iter().chain(&found.empty).map(|rel| dir.join(rel)));
            Ok(())
        }
        fn table_text(path: &Path) -> Result<String> {
            anyhow::ensure!(crate::table::sqlite::available(), "{} is a 数据库, not readable here", path.display());
            crate::table::sqlite::all_text(path)
        }
        let flat = Self::flat_at(&root);
        let internal = if flat { root.clone() } else { root.join(INTERNAL) };
        let docs = if flat { root.join("docs") } else { root.clone() };
        let (mut pages, mut dirs): (Vec<PathBuf>, Vec<PathBuf>) = (vec![], vec![]);
        scan(&docs, &mut pages, &mut dirs)?;
        pages.extend(pages.clone().iter().map(|p| with_suffix(p, ".bak")));
        walk(&if flat { root.join("trash") } else { internal.join("trash") }, &mut pages)?;
        walk(&internal.join("history"), &mut pages)?;
        walk(&internal.join("history-trash"), &mut pages)?;
        let library = |d: &Path| d.join(INTERNAL).join("format.json").fs_is_file();
        let mut others: Vec<PathBuf> = if flat { vec![] } else { dirs.drain(..).filter(|d| library(d)).collect() };
        if !flat { others.extend(root.ancestors().skip(1).filter(|d| library(d)).map(Path::to_path_buf)); }
        for lib in &others { for sub in ["trash", "history", "history-trash"] { walk(&lib.join(INTERNAL).join(sub), &mut pages)?; } }
        for p in &outside {
            if p.fs_is_dir() { scan(p, &mut pages, &mut dirs)? }
            else if p.fs_is_file() { pages.push(p.clone()) }
            else if !p.parent().is_some_and(|d| d.fs_is_dir()) { anyhow::bail!("{} cannot be reached", p.display()) }
        }

        let listed = match crate::vfs::read_dir(Self::assets_in(&root)) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
        };
        let mut sizes: Vec<(String, u64)> = vec![];
        for e in listed.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            if name == "files" && meta.is_dir() {
                for d in crate::vfs::read_dir(e.path())?.flatten() {
                    let Some(id) = d.file_name().to_str().map(str::to_string) else { continue };
                    if id.starts_with('.') || !d.file_type().is_ok_and(|t| t.fs_is_dir()) { continue }
                    for f in crate::vfs::read_dir(d.path())?.flatten() {
                        let (Ok(m), Some(n)) = (f.metadata(), f.file_name().to_str().map(str::to_string)) else { continue };
                        if m.is_file() && !n.starts_with('.') { sizes.push((format!("files/{id}/{n}"), m.len())) }
                    }
                }
            }
            if !meta.is_file() { continue }
            if name.starts_with('.') {
                if name.ends_with(".sqlite.icloud") { anyhow::bail!("{name} is not downloaded from iCloud") }
                continue
            }
            if name.ends_with(".sqlite") { pages.push(e.path()) }
            if ["-journal", "-wal", "-shm"].iter().any(|s| name.ends_with(s)) { continue }
            sizes.push((name, meta.len()));
        }
        if let Some(p) = pages.iter().find(|p| crate::vfs::is_dataless(p)) { anyhow::bail!("{} is not downloaded from iCloud", p.display()) }
        let key = |name: &str| -> String { name.strip_prefix("files/").and_then(|r| r.split('/').next()).unwrap_or(name).to_string() };
        let mut used = std::collections::HashSet::new();
        for src in &live {
            for written in [src.clone(), decoded(src)] {
                let p = Path::new(&written);
                for n in [p.file_name(), p.parent().and_then(Path::file_name)].into_iter().flatten().filter_map(|n| n.to_str()) { used.insert(n.to_string()); }
            }
        }
        let needles: Vec<String> = { let mut v: Vec<String> = sizes.iter().map(|(n, _)| key(n)).collect(); v.sort(); v.dedup(); v };
        pages.sort();
        pages.dedup();
        for page in &pages {
            if needles.iter().all(|name| used.contains(name)) { break }
            if !page.fs_is_file() {
                if layout::placeholder(page).is_some_and(|p| p.fs_exists()) { anyhow::bail!("{} is not downloaded from iCloud", page.display()) }
                continue
            }
            if page.to_string_lossy().ends_with(".icloud") { anyhow::bail!("{} is not downloaded from iCloud", page.display()) }
            let bytes = crate::vfs::read(page).with_context(|| format!("reading {}", page.display()))?;
            if crate::doc_crypto::is_encrypted_bytes(&bytes) {
                anyhow::bail!("{} is encrypted; unlock or skip asset cleanup to protect encrypted attachments", page.display());
            }
            let text = if bytes.starts_with(b"SQLite format 3\0") { table_text(page)? } else { String::from_utf8_lossy(&bytes).into_owned() };
            let mut loose: Option<String> = None;
            for name in &needles {
                if used.contains(name) || text.contains(name.as_str()) { used.insert(name.clone()); continue }
                let loose = loose.get_or_insert_with(|| decoded(&text));
                if loose.contains(name.as_str()) { used.insert(name.clone()); }
            }
        }
        sizes.retain(|(name, _)| !used.contains(&key(name)));
        sizes.sort();
        Ok(sizes)
    }

    pub fn borrowed_assets_at(root: &Path) -> Result<Vec<(String, PathBuf)>> {
        let library = |d: &Path| d.join(INTERNAL).join("format.json").fs_is_file();
        if Self::flat_at(root) { return Ok(vec![]) }
        let outer: Vec<PathBuf> = root.ancestors().skip(1).filter(|d| library(d) && !Self::flat_at(d)).map(Path::to_path_buf).collect();
        if outer.is_empty() { return Ok(vec![]) }
        let mine = Self::assets_in(root);
        let mut offered: Vec<(String, PathBuf)> = vec![];
        let mut seen = std::collections::HashSet::new();
        for lib in &outer {
            let dir = Self::assets_in(lib);
            let Ok(rd) = crate::vfs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
                if name.starts_with('.') { continue }
                let Ok(t) = e.file_type() else { continue };
                if name == "files" && t.fs_is_dir() {
                    for d in crate::vfs::read_dir(e.path()).into_iter().flatten().flatten() {
                        let Some(id) = d.file_name().to_str().map(str::to_string) else { continue };
                        if id.starts_with('.') { continue }
                        for f in crate::vfs::read_dir(d.path()).into_iter().flatten().flatten() {
                            let Some(n) = f.file_name().to_str().map(str::to_string) else { continue };
                            if !n.starts_with('.') && f.file_type().is_ok_and(|t| t.fs_is_file()) { offered.push((format!("files/{id}/{n}"), f.path())) }
                        }
                    }
                } else if t.fs_is_file() && !["-journal", "-wal", "-shm"].iter().any(|s| name.ends_with(s)) {
                    offered.push((name, e.path()))
                }
            }
        }
        offered.retain(|(n, _)| seen.insert(n.clone()) && !crate::paths::resolve(n, &mine).fs_exists());
        if offered.is_empty() { return Ok(vec![]) }
        let key = |name: &str| -> String { name.strip_prefix("files/").and_then(|r| r.split('/').next()).unwrap_or(name).to_string() };
        let found = layout::scan(root, &mut |_, _, _, _| true);
        let mut used = std::collections::HashSet::new();
        for rel in &found.docs {
            if offered.iter().all(|(n, _)| used.contains(&key(n))) { break }
            let Ok(bytes) = crate::vfs::read(root.join(rel)) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            let mut loose: Option<String> = None;
            for (n, _) in &offered {
                let k = key(n);
                if used.contains(&k) { continue }
                if text.contains(k.as_str()) || loose.get_or_insert_with(|| decoded(&text)).contains(k.as_str()) { used.insert(k); }
            }
        }
        Ok(offered.into_iter().filter(|(n, _)| used.contains(&key(n))).collect())
    }

    pub fn remove_unused_assets(root: &Path, names: &[String]) -> usize {
        use crate::time::{civil, days_from_civil};
        let from = Self::assets_in(root);
        let internal = if Self::flat_at(root) { root.to_path_buf() } else { root.join(INTERNAL) };
        let gone = internal.join("removed-assets");
        let (y, m, d, ..) = civil(now());
        let today = days_from_civil(y, m, d);
        if let Ok(rd) = crate::vfs::read_dir(&gone) {
            for e in rd.flatten() {
                let Some(n) = e.file_name().to_str().map(str::to_string) else { continue };
                let p: Vec<u32> = n.split('-').map_while(|p| p.parse().ok()).collect();
                let &[y, m, d] = p.as_slice() else { continue };
                if e.file_type().is_ok_and(|t| t.fs_is_dir()) && days_from_civil(y as i64, m, d) + (TRASH_DAYS as i64) < today { let _ = crate::vfs::remove_dir_all(e.path()); }
            }
        }
        let gone = gone.join(format!("{y:04}-{m:02}-{d:02}"));
        let mut moved = 0;
        for name in names {
            if name.contains('\\') || name.starts_with('.') { continue }
            let parts: Vec<&str> = name.split('/').collect();
            let (sub, name) = match parts.as_slice() {
                [n] => (vec![], *n),
                ["files", id, n] if !id.is_empty() && !id.starts_with('.') && !n.starts_with('.') => (vec!["files", *id], *n),
                _ => continue,
            };
            let (from, gone) = sub.iter().fold((from.clone(), gone.clone()), |(f, g), s| (f.join(s), g.join(s)));
            let src = from.join(name);
            if !src.fs_is_file() { continue }
            if crate::vfs::create_dir_all(&gone).is_err() { break }
            let (stem, ext) = name.rsplit_once('.').map_or((name, ""), |(s, e)| (s, e));
            let mut dst = gone.join(name);
            let mut n = 1;
            while crate::vfs::exists(&dst).unwrap_or(false) {
                n += 1;
                dst = gone.join(if ext.is_empty() { format!("{stem} {n}") } else { format!("{stem} {n}.{ext}") });
            }
            if crate::vfs::rename(&src, &dst).is_ok() {
                moved += 1;
                if !sub.is_empty() { let _ = crate::vfs::remove_dir(&from); }
            }
        }
        moved
    }

    pub fn is_library(dir: &Path) -> bool {
        dir.join(INTERNAL).join("format.json").fs_is_file() || migrate::legacy(dir)
    }

    #[cfg(test)]
    fn location_file_with(home: Option<PathBuf>) -> PathBuf {
        let base = home_local_base_from(home).expect("Store::location_file() must not be called in tests without OH_MY_NOTES_HOME");
        Self::assert_test_isolated(&base);
        base.join("library.json")
    }

    pub fn location_file() -> PathBuf {
        #[cfg(test)]
        {
            Self::location_file_with(crate::app_dirs::home_env())
        }
        #[cfg(not(test))]
        crate::app_dirs::config_root().join("library.json")
    }

    pub fn read_remembered_dir(file: &Path) -> Option<PathBuf> {
        crate::vfs::read(file).ok()
            .and_then(|b| serde_json::from_slice::<Location>(&b).ok())
            .map(|l| crate::paths::rehome(l.path))
            .filter(|p| p.fs_is_absolute())
    }

    pub fn remembered_dir() -> Option<PathBuf> {
        #[cfg(test)]
        {
            let home = crate::app_dirs::home_env()?;
            Self::read_remembered_dir(&Self::location_file_with(Some(home)))
        }
        #[cfg(not(test))]
        {
            if crate::app_dirs::home_env().is_some() { return None; }
            Self::read_remembered_dir(&Self::location_file())
        }
    }

    pub(crate) fn remember_dir_to(file: &Path, docs: &Path, root: &Path) -> Result<()> {
        if Self::needs_no_pointer(root, docs) {
            let _ = crate::vfs::remove_file(file);
        } else {
            if let Some(p) = file.parent() { crate::vfs::create_dir_all(p)?; }
            write_atomic(file, &serde_json::to_vec_pretty(&Location { path: root.to_path_buf() })?)?;
        }
        Ok(())
    }

    pub(crate) fn clear_remembered_dir_at(file: &Path) {
        let _ = crate::vfs::remove_file(file);
    }

    pub fn clear_remembered_dir() {
        #[cfg(not(test))]
        if crate::app_dirs::home_env().is_none() && crate::app_dirs::folders_env().is_none() {
            Self::clear_remembered_dir_at(&Self::location_file());
        }
    }

    pub fn remember_dir(root: PathBuf) -> Result<()> {
        if crate::app_dirs::home_env().is_some() || crate::app_dirs::folders_env().is_some() {}
        else { Self::remember_dir_to(&Self::location_file(), &Self::documents(), &root)?; }
        *ROOT.write().unwrap_or_else(|e| e.into_inner()) = Some(root);
        Ok(())
    }

    pub fn assets_dir() -> PathBuf {
        let d = Self::assets_in(&Self::active_dir());
        let _ = crate::vfs::create_dir_all(&d);
        d
    }

    pub fn open_library(root: PathBuf) -> Result<Self> { let key = library_key(&root); Self::open_library_as(root, &key) }

    pub fn open_library_as(root: PathBuf, key: &str) -> Result<Self> {
        Self::prune_backups(&root);
        let (mut failed, mut warnings) = (None, vec![]);
        let report = match Self::migration_state(&root) {
            MigrationState::Silent => migrate::run(&root, &mut warnings).map_err(|e| failed = Some(e.to_string())).ok(),
            _ => None,
        };
        let mut store = Self::open_at_as(root, key)?;
        store.migrated = report;
        store.warnings.extend(warnings.into_iter().chain(failed));
        Ok(store)
    }

    pub fn migration_state(root: &Path) -> MigrationState { migrate::state(root) }

    pub fn migrate(root: &Path) -> Result<MigrationReport> {
        let mut warnings = vec![];
        migrate::run(root, &mut warnings)
    }

    pub fn restore_backup(root: &Path) -> Result<RestoreReport> { migrate::restore(root) }

    pub fn prune_backups(root: &Path) { migrate::prune(root) }

    pub fn backup_dir(root: &Path) -> Option<PathBuf> { Some(root.join(INTERNAL).join(migrate::BACKUP)).filter(|p| p.fs_is_dir()) }

    pub fn open_top_folder(root: &Path) -> Result<Self> { Self::open_top_folder_as(root, &library_key(root)) }

    pub fn open_top_folder_as(root: &Path, key: &str) -> Result<Self> {
        anyhow::ensure!(root.fs_is_dir(), "找不到这个文件夹");
        Self::open_at_as(root.to_path_buf(), key)
    }

    pub fn legacy_mounts(root: &Path) -> Vec<PathBuf> {
        let local: Local = reread(&local_file_for(root, &library_key(root))).unwrap_or_default();
        let mut v: Vec<PathBuf> = local.files.values().filter(|m| m.folder.is_some() && m.parent.is_none()).filter_map(|m| m.path.as_deref().map(PathBuf::from)).collect();
        v.sort();
        v
    }

    fn noting(&self) -> Option<PathBuf> {
        if self.flat { return None }
        if !crate::writers::watching(&self.top_dir) { crate::writers::watch(&self.top_dir, &self.library_id()); }
        if !crate::objects::asked(&self.top_dir) { crate::objects::enable(&self.top_dir, self.objects_setup()); }
        Some(self.top_dir.clone())
    }

    pub fn library_id(&self) -> String { reread::<FormatMarker>(&self.internal().join("format.json")).map(|m| m.id).unwrap_or_default() }

    pub fn renew_library_id(&self) -> Result<()> {
        if self.flat { return Ok(()); }
        Self::renew_library_id_at(&self.top_dir)?;
        Ok(())
    }

    pub(crate) fn renew_library_id_at(root: &Path) -> Result<String> {
        let path = root.join(INTERNAL).join("format.json");
        let m: FormatMarker = serde_json::from_slice(&crate::vfs::read(&path)?)?;
        let id = uuid::Uuid::new_v4().to_string();
        write_atomic(&path, &serde_json::to_vec_pretty(&FormatMarker { format: m.format, id: id.clone() })?)?;
        Ok(id)
    }

    pub(crate) fn check_format_at(root: &Path) -> FormatCheck {
        let flat = Self::flat_at(root);
        let marker = if flat { root.join("format.json") } else { root.join(INTERNAL).join("format.json") };
        if crate::vfs::is_dataless(&marker) { return FormatCheck::Valid(FORMAT); }
        match crate::vfs::read(&marker) {
            Ok(b) => match serde_json::from_slice::<FormatMarker>(&b) {
                Ok(m) if m.format > FORMAT => FormatCheck::Newer,
                Ok(m) => FormatCheck::Valid(m.format),
                Err(e) => {
                    if serde_json::from_slice::<serde_json::Value>(&b).ok().and_then(|v| v.get("format")?.as_u64()).is_some_and(|f| f > FORMAT as u64) {
                        return FormatCheck::Newer;
                    }
                    if flat && serde_json::from_slice::<serde_json::Value>(&b).ok().is_some_and(|v| v.as_object().is_some_and(|o| o.is_empty())) {
                        return FormatCheck::Valid(0);
                    }
                    FormatCheck::Corrupt(e.to_string())
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => if flat { FormatCheck::Valid(0) } else { FormatCheck::Missing },
            Err(e) => FormatCheck::Io(e.to_string()),
        }
    }

    pub fn top_dir(&self) -> &Path { &self.top_dir }

    pub fn trashed(&mut self, id: &str) -> bool {
        if !self.trash.contains_key(id) {
            if self.v6 {
                let m = meta::cached(&self.top_dir, &self.me.id, &self.merged.borrow(), &mut vec![]);
                self.trash = m.trash().iter().filter(|(id, _)| safe_entry_id(id)).filter_map(|(k, v)| Some((k.clone(), meta::trashed_of(v)?))).collect();
            } else if let Some(t) = reread(&self.trash_index_file()) { self.trash = checked_trash(t); }
        }
        self.trash.contains_key(id)
    }

    pub fn has(&self, id: &str) -> bool { self.index.contains_key(id) }

    pub fn ids(&self) -> impl Iterator<Item = &String> { self.index.keys() }

    #[cfg(test)]
    pub(crate) fn path_id(key: &str) -> String { meta::path_id(key) }

    pub fn tree_ids(&self) -> (impl Iterator<Item = &String>, usize) { (self.index.iter().filter(|(_, m)| !m.local()).map(|(k, _)| k), self.index.len()) }

    pub fn in_tree(&self, id: &str) -> bool { self.index.get(id).is_some_and(|m| !m.local()) }

    pub fn rekey(&mut self, taken: &HashSet<String>) -> Result<bool> {
        let clash: Vec<String> = self.index.keys().filter(|k| taken.contains(*k)).cloned().collect();
        if clash.is_empty() { return Ok(false); }
        let _lock = self.begin_write()?;
        let lib = self.library_id();
        for old in clash {
            let m = self.index.remove(&old).unwrap();
            let mut id = if lib.is_empty() { String::new() } else { meta::path_id(&format!("{lib}\u{0}{old}")) };
            if id.is_empty() || taken.contains(&id) || self.index.contains_key(&id) { id = uuid::Uuid::new_v4().to_string(); }
            self.carry_id(&old, &id);
            self.index.insert(id, m);
        }
        derive_tree(&mut self.index);
        self.save_index()?;
        Ok(true)
    }

    pub fn open_at(root: PathBuf) -> Result<Self> { let key = library_key(&root); Self::open_at_as(root, &key) }

    pub fn open_at_as(root: PathBuf, key: &str) -> Result<Self> { Self::open_as(root, key, device()) }

    pub fn open_for_tools(root: PathBuf) -> Result<Self> { let key = library_key(&root); Self::open_for_tools_as(root, &key) }

    pub fn open_for_tools_as(root: PathBuf, key: &str) -> Result<Self> { Self::open_with(root, key, device(), false) }

    pub(crate) fn open_as(root: PathBuf, key: &str, me: Device) -> Result<Self> { Self::open_with(root, key, me, true) }

    fn open_with(root: PathBuf, key: &str, me: Device, recover: bool) -> Result<Self> {
        #[cfg(test)]
        Self::assert_not_real_user_library(&root);
        crate::vfs::create_dir_all(&root)?;
        Self::adopt_path_data(&root, key);
        let mut warnings = vec![];
        let internal = root.join(INTERNAL);
        let marker = internal.join("format.json");
        let flat = Self::flat_at(&root);
        if flat {
            let flat_marker = root.join("format.json");
            let format = match crate::vfs::read(&flat_marker) {
                Ok(b) => match serde_json::from_slice::<FormatMarker>(&b) {
                    Ok(m) => m.format,
                    Err(e) => {
                        if serde_json::from_slice::<serde_json::Value>(&b).ok().and_then(|v| v.get("format")?.as_u64()).is_some_and(|f| f > FORMAT as u64) {
                            anyhow::bail!("这个文档库由更新版本的 Oh My Notes 创建，请升级后再打开");
                        }
                        if serde_json::from_slice::<serde_json::Value>(&b).ok().is_some_and(|v| v.as_object().is_some_and(|o| o.is_empty())) { 0 }
                        else { anyhow::bail!("文档库格式文件 format.json 已损坏，未覆盖原文件：{e}"); }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    write_atomic(&flat_marker, &serde_json::to_vec_pretty(&FormatMarker { format: 0, id: String::new() })?)?;
                    0
                }
                Err(e) => anyhow::bail!("无法读取 format.json：{e}"),
            };
            anyhow::ensure!(format <= FORMAT, "这个文档库由更新版本的 Oh My Notes 创建，请升级后再打开");
        } else if hold_dataless(&marker) {
            warnings.push(not_downloaded("format.json"));
        } else {
            match crate::vfs::read(&marker) {
                Ok(b) => match serde_json::from_slice::<FormatMarker>(&b) {
                    Ok(m) if m.format > FORMAT => anyhow::bail!("这个文档库由更新版本的 Oh My Notes 创建，请升级后再打开"),
                    Ok(m) => {
                        if migrate::legacy(&root) { migrate::finish(&root, &mut warnings); }
                        if m.id.is_empty() { let _ = write_atomic(&marker, &serde_json::to_vec_pretty(&FormatMarker { format: m.format, id: uuid::Uuid::new_v4().to_string() })?); }
                        if m.format < Self::newest() && sync_of(&root) == SyncService::Local && let Err(e) = Self::upgrade_meta(&root, &me, &mut warnings) { warnings.push(format!("无法升级文档索引：{e}")); }
                    }
                    Err(e) => {
                        if serde_json::from_slice::<serde_json::Value>(&b).ok().and_then(|v| v.get("format")?.as_u64()).is_some_and(|f| f > FORMAT as u64) {
                            anyhow::bail!("这个文档库由更新版本的 Oh My Notes 创建，请升级后再打开");
                        }
                        anyhow::bail!("文档库格式文件 format.json 已损坏，未覆盖原文件：{e}");
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    crate::vfs::create_dir_all(&internal)?;
                    let format = Self::newest();
                    write_atomic(&marker, &serde_json::to_vec_pretty(&FormatMarker { format, id: uuid::Uuid::new_v4().to_string() })?)?;
                    let ignore = internal.join(".gitignore");
                    if !ignore.fs_exists() { let _ = write_atomic(&ignore, crate::remote::engine::omn_gitignore().as_bytes()); }
                }
                Err(e) => anyhow::bail!("无法读取 format.json：{e}"),
            }
        }
        if !flat && !crate::vfs::is_dataless(&marker) && Self::format_at(&root) >= 6 && let Err(e) = Self::tend_meta(&root, &me, key, &mut warnings) { warnings.push(format!("无法整理文档索引：{e}")); }
        let base = if flat { root.clone() } else { internal.clone() };
        let trash = checked_trash(load_json(&base.join("trash").join("index.json"), "回收站索引", &mut warnings));
        let v5 = !flat && Self::format_at(&root) >= 5;
        let v6 = v5 && Self::format_at(&root) >= 6;
        let mut store = Store { file_changes: vec![], top_dir: root, index: HashMap::new(), foreign: DiskIndex::new(), trash, flat, warnings, migrated: None, loaded: Default::default(), written: Default::default(), copied: Default::default(), reads_as: Default::default(), comment_seen: Default::default(), parsed: Default::default(), checked: HashMap::new(), inodes: Default::default(), inodes_due: Default::default(), writes: Default::default(), batch: Default::default(), view: Default::default(),
            v5, me, clock: Default::default(), seen: Default::default(), merged: Default::default(), key: key.to_string(), place_by_hand: true, v6, seen_trash: Default::default(), purging: Default::default(), synced: Default::default(), tables_kept: Default::default(), name_later: Default::default(), saving: Default::default(), outside: Default::default() , here: Default::default() , clean_due: None, v4_stars: Default::default(), keys: std::sync::Arc::new(crate::doc_crypto::SharedKeyCache::default()), top_locked_cache: std::cell::Cell::new(None) };
        if flat {
            store.index = load_json(&base.join("index.json"), "文档索引", &mut store.warnings);
            store.index.retain(|id, _| safe_entry_id(id));
            store.index.values_mut().for_each(Meta::take_star);
            store.flat_folders()?;
        } else if v5 {
            let mut warnings = vec![];
            if v6 {
                store.here = meta::Here::read(&store.top_dir, key, &store.me.id);
                let due = meta::now_ms().saturating_sub(store.here.cleaned) >= meta::DAY_MS;
                store.clean_due = (due && !crate::vfs::is_dataless(&marker)).then_some(false);
            }
            store.load_meta(&mut warnings);
            store.mark_synced(true, HashSet::new());
            store.warnings.extend(warnings);
            store.load_parsed();
        } else {
            let disk: DiskIndex = load_json(&internal.join("index.json"), "文档索引", &mut store.warnings);
            let local = store.read_local();
            store.index = store.from_disk(&disk, &local);
            store.foreign = foreign_of(&disk);
            store.load_parsed();
        }
        if !flat { store.inodes = crate::file_ids::load(&store.inodes_file()); }
        if recover && let Ok(entries) = crate::vfs::read_dir(store.recovery_dir()) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_none_or(|x| x != "xml") { continue; }
                let restored = (|| -> Result<()> {
                    let mut doc = docxml::parse(&crate::vfs::read_to_string(&path)?)?;
                    doc.title = crate::model::RichText::plain(format!("{} (recovered copy)", doc.title.text));
                    store.create_from(&doc)?;
                    crate::vfs::remove_file(&path)?;
                    Ok(())
                })();
                store.warnings.push(match restored {
                    Ok(()) => "已恢复上次退出时未保存的文档副本".into(),
                    Err(e) => format!("恢复副本仍保留在 {}：{e}", path.display()),
                });
            }
        }
        Ok(store)
    }

    fn upgrade_meta(root: &Path, me: &Device, warnings: &mut Vec<String>) -> Result<()> {
        let _locks = WriteLock(vec![lock_file(&lock_path_at(root))?, lock_file(&root.join(INTERNAL).join(".lock"))?], None);
        if Self::format_at(root) < 5 { meta::upgrade(root, me, warnings)?; }
        if Self::format_at(root) == 5 && Self::newest() >= 6 { meta::upgrade6(root, me, warnings)?; }
        Ok(())
    }

    fn tend_meta(root: &Path, me: &Device, key: &str, warnings: &mut Vec<String>) -> Result<()> {
        if !meta::needs_shards(root, &me.id) { return Ok(()) }
        let _lock = WriteLock(vec![lock_file(&lock_path_at(root))?], None);
        if meta::to_shards(root, me, warnings)? {
            let mut here = meta::Here::read(root, key, &me.id);
            here.converted = meta::now_ms();
            here.save(root, key, &me.id)?;
        }
        Ok(())
    }

    fn clean_meta(&mut self) -> Result<()> {
        let _lock = WriteLock(self.lock_files(self.v5)?, None);
        meta::clean_all(&self.top_dir, &self.me, &mut self.warnings)?;
        meta::tend_single(&self.top_dir, &self.me.id, &mut self.here)?;
        self.here.cleaned = meta::now_ms();
        self.here.save(&self.top_dir, &self.key, &self.me.id)
    }

    fn newest() -> u32 { if tests::STAY_4.with(|k| k.get()) { 4 } else if tests::STAY_5.with(|k| k.get()) { 5 } else { FORMAT } }

    fn format_at(root: &Path) -> u32 {
        let marker = root.join(INTERNAL).join("format.json");
        if crate::vfs::is_dataless(&marker) { return if meta::dir(root).fs_is_dir() { 5 } else { 4 } }
        reread::<FormatMarker>(&marker).map_or(0, |m| m.format)
    }

    fn load_meta(&mut self, warnings: &mut Vec<String>) {
        #[cfg(test)]
        META_LOADS.with(|n| n.set(n.get() + 1));
        meta::refresh(&self.top_dir, &self.me.id, self.merged.get_mut(), warnings);
        let merged = std::mem::take(self.merged.get_mut());
        self.clock.set(self.clock.get().max(merged.max));
        let mut disk = merged.disk_index();
        self.foreign = foreign_of(&disk);
        disk.retain(|k, _| listed(k));
        let local = self.read_local();
        self.index = self.from_disk(&disk, &local);
        disk.extend(self.foreign.clone());
        let mut seen = meta::by_id(&disk);
        if self.v6 {
            meta::to_keys(&mut seen, &merged.keys());
            let trash = merged.trash();
            self.trash = trash.iter().filter(|(id, _)| safe_entry_id(id)).filter_map(|(id, v)| Some((id.clone(), meta::trashed_of(v)?))).collect();
            *self.seen_trash.get_mut() = trash.into_iter().collect();
        }
        *self.seen.get_mut() = seen;
        *self.merged.get_mut() = merged;
        let mut index = std::mem::take(&mut self.index);
        self.date_pins(&mut index);
        self.index = index;
    }

    fn date_pins(&self, index: &mut HashMap<String, Meta>) {
        let undated = |m: &Meta| m.pinned && m.pinned_at == 0;
        if !index.values().any(undated) { return }
        let merged = self.merged.borrow();
        let none = HashMap::new();
        let stars = if !index.values().any(|m| undated(m) && m.pin_order.is_none()) { self.v4_stars.get().unwrap_or(&none) } else { self.v4_stars.get_or_init(|| {
            let disk: DiskIndex = reread(&self.top_dir.join(INTERNAL).join("index.json.v4")).unwrap_or_default();
            disk.into_iter().filter(|(_, a)| a.starred > 0 && !a.pinned).map(|(k, a)| (if a.id.is_empty() { meta::path_id(&k) } else { a.id }, a.starred)).collect()
        }) };
        for (id, m) in index.iter_mut().filter(|(_, m)| undated(m)) {
            m.pinned_at = stars.get(id).copied().or_else(|| merged.items.get(id)?.get("pinned").map(|w| w.ts)).unwrap_or(0);
        }
    }

    fn meta_held(&mut self) -> bool {
        let read = meta::refresh(&self.top_dir, &self.me.id, self.merged.get_mut(), &mut vec![]);
        let held = !read && self.synced.borrow().as_ref().is_some_and(|s| self.holds(s));
        #[cfg(test)]
        if held { self.check_held(); }
        held
    }

    fn holds(&self, s: &Synced) -> bool {
        s.read == self.merged.borrow().read && meta::still(&self.local_file(), &s.local) && s.index == self.index && s.foreign == self.foreign && s.trash == self.trash
            && !s.absent.iter().any(|k| self.abs(k.trim_end_matches('/')).fs_exists())
    }

    #[cfg(test)]
    fn check_held(&self) {
        let merged = self.merged.borrow();
        let mut disk = merged.disk_index();
        let absent = self.synced.borrow().as_ref().map(|s| s.absent.clone()).unwrap_or_default();
        disk.retain(|k, _| listed(k) && !absent.contains(k));
        let mut fresh = self.from_disk(&disk, &self.read_local());
        drop(merged);
        self.date_pins(&mut fresh);
        for (id, t) in &self.view.borrow().opened { if let Some(m) = fresh.get_mut(id) { m.opened = m.opened.max(*t); } }
        let shape = |index: &HashMap<String, Meta>| {
            let key = |m: &Meta| if m.folder.is_some() { format!("{}/", m.rel) } else { m.rel.clone() };
            let path_of = |id: &Option<String>| id.as_ref().and_then(|p| index.get(p)).map(key);
            let mut rows: Vec<(String, Option<String>, Meta)> = index.values().filter(|m| !m.local()).map(|m| (key(m), path_of(&m.parent), m.clone())).collect();
            rows.sort_by(|a, b| (&a.1, a.2.top_order.unwrap_or(0), a.2.order, &a.0).cmp(&(&b.1, b.2.top_order.unwrap_or(0), b.2.order, &b.0)));
            let mut place: HashMap<Option<String>, u64> = HashMap::new();
            rows.into_iter().map(|(k, parent, mut m)| {
                let n = place.entry(parent.clone()).or_default();
                *n += 1;
                let placed = m.top_order.is_some() || m.order > 0;
                (m.top_order, m.order, m.parent) = (None, if placed { *n } else { 0 }, None);
                m.pinned_at = 0;
                (k, (parent, m))
            }).collect::<BTreeMap<_, _>>()
        };
        assert_eq!(shape(&self.index), shape(&fresh), "load_meta skipped, but reading again differs");
    }

    fn mark_synced(&self, whole: bool, absent: HashSet<String>) {
        let read = self.merged.borrow().read;
        *self.synced.borrow_mut() = Some(Synced { read, local: self.local_stamp(), index: self.index.clone(), foreign: self.foreign.clone(), trash: self.trash.clone(), whole, absent });
    }

    fn local_written(&self) {
        if let Some(s) = self.synced.borrow_mut().as_mut() { s.local = self.local_stamp(); }
    }

    fn local_stamp(&self) -> Option<meta::Seen> { meta::seen_now(&self.local_file()) }

    fn save_meta(&self) -> Result<()> {
        let synced = self.synced.borrow_mut().take();
        let absent = synced.as_ref().map(|s| s.absent.clone()).unwrap_or_default();
        let (now, gone, changes) = match synced.as_ref().filter(|s| !s.whole && s.foreign == self.foreign) {
            Some(s) => self.meta_changes(s),
            None => {
                let now = self.meta_now();
                let changes = meta::diff(&self.seen.borrow(), &now);
                (now, None, changes)
            }
        };
        #[cfg(test)]
        if let Some(gone) = &gone {
            let whole = self.meta_now();
            assert_eq!(changes, meta::diff(&self.seen.borrow(), &whole), "incremental save_meta");
            let mut seen = self.seen.borrow().clone();
            if !changes.is_empty() { for id in gone { seen.remove(id); } seen.extend(now.clone()); }
            assert!(changes.is_empty() || seen == whole, "incremental seen");
        }
        if !changes.is_empty() {
            let read = self.merged.borrow().read;
            meta::commit_over(&self.top_dir, &self.me, &self.clock, &mut self.merged.borrow_mut(), changes, &mut vec![])?;
            let mut seen = self.seen.borrow_mut();
            match gone { Some(gone) => { for id in gone { seen.remove(&id); } seen.extend(now); } None => *seen = now }
            drop(seen);
            if self.merged.borrow().read != read { return self.save_local(&self.local_state()) }
        }
        self.save_local(&self.local_state())?;
        self.mark_synced(false, absent);
        Ok(())
    }

    fn meta_now(&self) -> HashMap<String, BTreeMap<String, serde_json::Value>> {
        let mut now = meta::by_id(&self.disk_index());
        if self.v6 { meta::to_keys(&mut now, &meta::keys_of(&self.seen.borrow())); }
        now
    }

    #[allow(clippy::type_complexity)]
    fn meta_changes(&self, s: &Synced) -> (HashMap<String, BTreeMap<String, serde_json::Value>>, Option<Vec<String>>, Vec<(String, String, serde_json::Value)>) {
        let key = |m: &Meta| if m.folder.is_some() { format!("{}/", m.rel) } else { m.rel.clone() };
        let changed: HashSet<&str> = self.index.iter().filter(|(id, m)| s.index.get(*id) != Some(*m)).map(|(id, _)| id.as_str())
            .chain(s.index.keys().filter(|id| !self.index.contains_key(*id)).map(String::as_str)).collect();
        if changed.is_empty() { return (HashMap::new(), Some(vec![]), vec![]) }
        let seen = self.seen.borrow();
        let path_seen = |id: &str| seen.get(id).and_then(|f| f.get("path")).and_then(|v| v.as_str()).map(str::to_string);
        let mut folders: HashSet<String> = HashSet::new();
        for id in &changed {
            if let Some(m) = self.index.get(*id) { folders.insert(meta::parent_of(&key(m)).to_string()); }
            if let Some(p) = path_seen(id) { folders.insert(meta::parent_of(&p).to_string()); }
        }
        let inside = |k: &str| folders.contains(meta::parent_of(k));
        let mut disk: DiskIndex = self.index.iter().filter(|(_, m)| !m.local() && !m.rel.is_empty())
            .filter(|(id, m)| changed.contains(id.as_str()) || inside(&key(m)))
            .map(|(id, m)| (key(m), Attached::of(id, m))).collect();
        for (k, a) in self.foreign.iter().filter(|(k, _)| inside(k)) { disk.entry(k.clone()).or_insert_with(|| a.clone()); }
        let mut now = meta::by_id(&disk);
        if self.v6 {
            let keys: HashMap<String, BTreeMap<String, serde_json::Value>> = now.keys().filter_map(|id| Some((id.clone(), seen.get(id)?.clone()))).collect();
            meta::to_keys(&mut now, &meta::keys_of(&keys));
        }
        let before: HashMap<String, BTreeMap<String, serde_json::Value>> = seen.iter()
            .filter(|(id, f)| now.contains_key(*id) || changed.contains(id.as_str()) || f.get("path").and_then(|v| v.as_str()).is_some_and(inside))
            .map(|(id, f)| (id.clone(), f.clone())).collect();
        let gone = before.keys().filter(|id| !now.contains_key(*id)).cloned().collect();
        let changes = meta::diff(&before, &now);
        (now, Some(gone), changes)
    }

    fn history_base(&self) -> PathBuf { self.top_dir.join(INTERNAL) }

    fn comments_base(&self) -> PathBuf { self.top_dir.join(INTERNAL).join(COMMENTS) }

    pub fn commented(&self) -> Vec<String> {
        let mut out: Vec<String> = self.parsed.iter().filter(|(id, p)| p.2.comments > 0 && self.index.contains_key(id.as_str()) && !self.is_markdown(id)).map(|(id, _)| id.clone()).collect();
        if let Ok(devices) = crate::vfs::read_dir(self.comments_base()) {
            for dev in devices.flatten() {
                let Ok(files) = crate::vfs::read_dir(dev.path()) else { continue };
                for f in files.flatten() {
                    let name = f.file_name().to_string_lossy().into_owned();
                    let Some(id) = name.strip_suffix(".json") else { continue };
                    if self.index.get(id).is_some_and(|m| m.markdown && m.folder.is_none()) { out.push(id.to_string()) }
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    fn comment_files(&self, id: &str) -> Vec<(String, crate::comments::Sidecar)> {
        let name = format!("{id}.json");
        let mut out = vec![];
        let Ok(devices) = crate::vfs::read_dir(self.comments_base()) else { return out };
        for dev in devices.flatten() {
            let file = dev.path().join(&name);
            let Ok(text) = crate::vfs::read_to_string(&file) else { continue };
            match serde_json::from_str::<crate::comments::Sidecar>(&text) {
                Ok(s) => out.push((dev.file_name().to_string_lossy().into_owned(), s)),
                Err(_) => continue,
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn read_comments(&self, id: &str, doc: &mut Document) {
        let files = self.comment_files(id);
        if files.is_empty() { self.comment_seen.borrow_mut().remove(id); return }
        let merged = crate::comments::Sidecar::merged(&files.into_iter().map(|f| f.1).collect::<Vec<_>>());
        let (threads, anchors) = merged.threads();
        crate::comments::strip(doc, |_| true);
        crate::comments::apply(doc, &anchors);
        doc.comments = threads;
        self.comment_seen.borrow_mut().insert(id.to_string(), merged);
    }

    fn write_comments(&self, id: &str, doc: &Document) -> Result<()> {
        let seen = self.comment_seen.borrow().get(id).cloned().unwrap_or_default();
        if seen.is_empty() && doc.comments.is_empty() { return Ok(()) }
        let latest = seen.threads.iter().flat_map(|t| [t.quote.1].into_iter().chain(t.anchor.as_ref().map(|a| a.1)).chain(t.solved.as_ref().map(|a| a.1)).chain(t.replies.iter().map(|r| r.text.1))).max().unwrap_or(0);
        let now = crate::time::now_ms().max(latest + 1);
        let mine = crate::comments::Sidecar::after(&seen, doc, now);
        let dir = self.comments_base().join(&self.me.id);
        let file = dir.join(format!("{id}.json"));
        let old = crate::vfs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<crate::comments::Sidecar>(&t).ok());
        let same = old.as_ref().is_some_and(|o| *o == mine);
        if !same {
            crate::vfs::create_dir_all(&dir)?;
            self.write_file(&file, serde_json::to_string_pretty(&mine)?.as_bytes())?;
        }
        let merged = crate::comments::Sidecar::merged(&[seen, mine]);
        self.comment_seen.borrow_mut().insert(id.to_string(), merged);
        Ok(())
    }
    fn internal(&self) -> PathBuf { if self.flat { self.top_dir.clone() } else { self.top_dir.join(INTERNAL) } }
    fn index_file(&self) -> PathBuf { self.internal().join("index.json") }
    fn trash_index_file(&self) -> PathBuf { self.internal().join("trash").join("index.json") }
    fn local_file(&self) -> PathBuf { local_file_for(&self.top_dir, &self.key) }
    fn lock_path(&self) -> PathBuf { lock_path_at(&self.top_dir) }

    fn lock_files(&self, v5: bool) -> Result<Vec<crate::vfs::File>> {
        let mut held = loop {
            let path = self.lock_path();
            let f = lock_file(&path)?;
            if self.lock_path() == path { break vec![f] }
            let _ = f.unlock();
        };
        if !v5 { held.push(lock_file(&self.internal().join(".lock"))?); }
        Ok(held)
    }

    pub fn key(&self) -> &str { &self.key }
    pub fn set_place_by_hand(&mut self, on: bool) { self.place_by_hand = on; }

    fn adopt_path_data(root: &Path, key: &str) {
        let old = library_key(root);
        if old == key { return }
        let (from, to) = (local_file_for(root, &old), local_file_for(root, key));
        if from.fs_is_file() && !to.fs_exists() { let _ = crate::vfs::copy(&from, &to); }
        for (from, to) in [(parsed_cache_path(root, &old), parsed_cache_path(root, key)), (recovery_dir_for(&old), recovery_dir_for(key))] {
            if from.fs_exists() && !to.fs_exists() { let _ = crate::vfs::rename(&from, &to); }
        }
    }

    pub fn moved_to(&mut self, root: PathBuf) {
        self.top_dir = root;
        self.top_locked_cache.set(None);
        self.writes.set(self.writes.get() + 1);
    }

    fn abs(&self, rel: &str) -> PathBuf {
        let mut p = self.top_dir.clone();
        for part in rel.split('/').filter(|s| !s.is_empty()) { p.push(part); }
        p
    }

    fn read_local(&self) -> Local { reread(&self.local_file()).unwrap_or_default() }

    fn from_disk(&self, disk: &DiskIndex, local: &Local) -> HashMap<String, Meta> {
        let mut index: HashMap<String, Meta> = HashMap::new();
        let mut folders: HashSet<String> = HashSet::new();
        for (key, a) in disk {
            let folder = key.ends_with('/');
            let rel = key.trim_end_matches('/');
            if !listed(key) { continue; }
            if folder && !folders.insert(rel.to_string()) { continue; }
            let id = if !safe_entry_id(&a.id) || index.contains_key(&a.id) || local.files.contains_key(&a.id) { uuid::Uuid::new_v4().to_string() } else { a.id.clone() };
            let mut m = a.meta();
            m.rel = rel.to_string();
            if folder { m.folder = Some(String::new()); }
            m.opened = local.opened.get(&id).copied().unwrap_or(0);
            index.insert(id, m);
        }
        let rels: Vec<String> = index.values().map(|m| m.rel.clone()).collect();
        for rel in rels {
            let mut up = parent_rel(&rel);
            while !up.is_empty() {
                if folders.insert(up.to_string()) {
                    let t = now();
                    index.insert(uuid::Uuid::new_v4().to_string(), Meta { folder: Some(String::new()), rel: up.to_string(), created: t, modified: t, ..Default::default() });
                }
                up = parent_rel(up);
            }
        }
        derive_tree(&mut index);
        for (id, m) in &local.files {
            if !safe_entry_id(id) || index.contains_key(id) || m.path.is_none() || m.folder.is_some() || m.parent.is_some() { continue; }
            let mut m = m.clone();
            m.take_star();
            m.opened = local.opened.get(id).copied().unwrap_or(m.opened);
            index.insert(id.clone(), m);
        }
        index
    }

    fn disk_index(&self) -> DiskIndex {
        let mut disk = self.to_disk();
        for (k, a) in &self.foreign { disk.entry(k.clone()).or_insert_with(|| a.clone()); }
        disk
    }

    fn to_disk(&self) -> DiskIndex {
        self.index.iter().filter(|(_, m)| !m.local() && !m.rel.is_empty())
            .map(|(id, m)| (if m.folder.is_some() { format!("{}/", m.rel) } else { m.rel.clone() }, Attached::of(id, m))).collect()
    }

    fn local_state(&self) -> Local {
        let mut local = self.read_local();
        local.opened = self.index.iter().filter(|(_, m)| m.opened > 0).map(|(k, m)| (k.clone(), m.opened)).collect();
        local.files = self.index.iter().filter(|(_, m)| m.local() && m.parent.is_none()).map(|(k, m)| (k.clone(), m.clone())).collect();
        local
    }

    fn save_local(&self, local: &Local) -> Result<()> {
        let path = self.local_file();
        let bytes = serde_json::to_vec_pretty(local)?;
        if crate::vfs::read(&path).is_ok_and(|b| b == bytes) { return Ok(()); }
        crate::vfs::create_dir_all(path.parent().unwrap())?;
        write_atomic(&path, &bytes)
    }

    fn recovery_dir(&self) -> PathBuf { recovery_dir_for(&self.key) }

    pub fn recover_later(&self, doc: &Document) -> Result<()> {
        let dir = self.recovery_dir();
        crate::vfs::create_dir_all(&dir)?;
        write_atomic(&dir.join(format!("{}.xml", uuid::Uuid::new_v4())), docxml::serialize(doc).as_bytes())
    }

    fn path(&self, id: &str) -> PathBuf {
        match self.index.get(id) {
            Some(Meta { path: Some(p), .. }) => PathBuf::from(p),
            m if self.flat => self.top_dir.join("docs").join(format!("{id}.{}", m.map_or("xml", ext_of))),
            Some(m) if !m.rel.is_empty() => self.abs(&m.rel),
            _ => self.internal().join("missing").join(id),
        }
    }

    pub fn file_path(&self, id: &str) -> Option<PathBuf> {
        self.index.get(id).filter(|m| m.folder.is_none()).map(|_| self.path(id))
    }

    fn standalone_table(&self, m: &Meta) -> bool {
        m.kind == DocKind::Table && !m.local() && !m.rel.is_empty() && self.abs(&m.rel).fs_is_file()
    }

    fn updated_table_ref(&self, t: &crate::table::TableRef) -> Option<crate::table::TableRef> {
        if let Some(id) = &t.doc_id {
            let m = self.index.get(id).filter(|m| self.standalone_table(m))?;
            return (m.rel != t.src).then(|| crate::table::TableRef { src: m.rel.clone(), ..t.clone() });
        }
        if !table_file(Path::new(&t.src)) || crate::paths::parts(&t.src).any(|p| p == ASSETS) { return None }
        let path = crate::paths::resolve(&t.src, &self.top_dir);
        let rel = crate::paths::portable_in(&path, &self.top_dir)?;
        let (id, _) = self.index.iter().find(|(_, m)| m.rel == rel && self.standalone_table(m))?;
        Some(crate::table::TableRef { doc_id: Some(id.clone()), src: rel, ..t.clone() })
    }

    fn update_table_refs(&self, doc: &mut Document) -> bool {
        let mut changed = false;
        doc.for_each_block_mut(|b| if let crate::model::BlockKind::DataTable(t) = &mut b.kind && let Some(new) = self.updated_table_ref(t) {
            *t = new;
            changed = true;
        });
        changed
    }

    pub fn folder_dir(&self, id: Option<&str>) -> Option<PathBuf> {
        match id {
            None => Some(self.top_dir.clone()),
            Some(id) => self.index.get(id).filter(|m| m.folder.is_some()).map(|m| match &m.path { Some(p) => PathBuf::from(p), None if self.flat => self.top_dir.clone(), None => self.abs(&m.rel) }),
        }
    }

    pub fn is_markdown(&self, id: &str) -> bool { self.index.get(id).is_some_and(|m| m.markdown) }
    pub fn kind(&self, id: &str) -> DocKind { self.index.get(id).map_or(DocKind::Doc, |m| m.kind) }
    fn named_by_file(&self, id: &str) -> bool { self.index.get(id).is_some_and(Meta::named_by_file) }
    pub fn is_html(&self, id: &str) -> bool { self.index.get(id).is_some_and(Meta::html) }
    pub fn is_read_only_file(&self, id: &str) -> bool { self.index.get(id).is_some_and(Meta::read_only_file) }

    fn base(&self, id: &str) -> Option<PathBuf> {
        self.index.get(id)?.path.as_ref().and_then(|p| std::path::Path::new(p).parent()).map(PathBuf::from)
    }

    fn wiki_dirs(&self, id: &str) -> Option<(PathBuf, PathBuf)> {
        let file = self.path(id);
        Some((file.parent()?.to_path_buf(), crate::markdown::wiki_vault(&file, Some(&self.top_dir), &[])))
    }

    fn markdown_title(&self, id: &str) -> String {
        let Some(m) = self.index.get(id) else { return String::new() };
        match &m.path {
            Some(p) => std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            None => m.name.clone().unwrap_or_default(),
        }
    }

    fn doc_dir(&self, id: &str) -> String {
        let rel = self.index.get(id).map(|m| m.rel.as_str()).or_else(|| self.trash.get(id).map(|t| t.meta.rel.as_str())).unwrap_or("");
        parent_rel(rel).to_string()
    }

    fn links_to_ids(&self, dir: &str, doc: &mut Document) {
        let mut by_rel: Option<HashMap<&str, &str>> = None;
        layout::each_inline(doc, &mut |i| {
            let Some(l) = i.doc_link().cloned() else { return };
            let Some(href) = docxml::doc_link_href(&i.xml) else { return };
            let by_rel = by_rel.get_or_insert_with(|| self.index.iter().filter(|(_, m)| !m.local() && m.folder.is_none()).map(|(k, m)| (m.rel.as_str(), k.as_str())).collect());
            if let Some(id) = layout::resolve(dir, &href).and_then(|rel| by_rel.get(rel.as_str()).copied()) {
                *i = docxml::to_inline(crate::model::InlineKind::DocLink(crate::model::InlineDocLink { id: id.to_string(), title: l.title }));
            }
        });
    }

    fn table_links(&self, p: &Path) -> Vec<crate::model::DocLink> {
        let Ok(rel) = p.strip_prefix(&self.top_dir) else { return vec![] };
        let cells = crate::table::note_links(&self.top_dir, &rel.to_string_lossy().replace('\\', "/"));
        if cells.is_empty() { return vec![] }
        let by_rel: HashMap<&str, &str> = self.index.iter().filter(|(_, m)| !m.local() && m.folder.is_none()).map(|(k, m)| (m.rel.as_str(), k.as_str())).collect();
        cells.into_iter().filter_map(|(note, block, title)| Some(crate::model::DocLink { target: by_rel.get(note.as_str())?.to_string(), block, line: vec![(title, None)] })).collect()
    }

    fn links_to_paths(&self, dir: &str, doc: &mut Document) { links_to_paths_by(dir, doc, &|id| self.link_path(id)) }

    fn link_path(&self, id: &str) -> Option<String> {
        self.index.get(id).or_else(|| self.trash.get(id).map(|t| &t.meta)).filter(|m| !m.local() && m.folder.is_none() && !m.rel.is_empty()).map(|m| m.rel.clone())
    }

    fn file_refs(&self, id: &str, doc: &Document) -> Vec<String> {
        let mut out = file_links(doc);
        let (dir, markdown) = (self.doc_dir(id), self.is_markdown(id));
        for src in doc.asset_sources() {
            let Some(rel) = crate::paths::portable_in(Path::new(&src), &self.top_dir) else { continue };
            if markdown { out.push(as_href(&layout::relative(&dir, &rel))); }
            else if !rel.starts_with(".assets/") { out.push(as_href(&format!("{}{rel}", "../".repeat(dir.split('/').filter(|s| !s.is_empty()).count())))); }
        }
        out.sort();
        out.dedup();
        out
    }

    fn parse_doc(&self, id: &str, text: &str) -> Result<Document> {
        self.parse_doc_with_gaps(id, text).map(|(doc, _)| doc)
    }

    fn parse_doc_with_gaps(&self, id: &str, text: &str) -> Result<(Document, Vec<usize>)> {
        if self.kind(id) == DocKind::Board { return crate::whiteboard::parse_file(text, &self.markdown_title(id)).map(|d| (d, vec![])); }
        if self.kind(id) == DocKind::Table { return Ok((crate::table::file_doc(&self.markdown_title(id), &self.index[id].rel), vec![])); }
        if self.index.get(id).is_some_and(Meta::obsidian_base) { return Ok((crate::table::file_doc(&self.markdown_title(id), &self.index[id].rel), vec![])); }
        if self.is_html(id) {
            let mut doc = crate::html_page::read(text, "", self.path(id).parent());
            doc.title = crate::model::RichText::plain(self.markdown_title(id));
            return Ok((doc, vec![]));
        }
        if !self.is_markdown(id) {
            return Ok((self.xml_after_parse(id, text, docxml::parse(text)?), vec![]));
        }
        let (doc, gaps) = crate::markdown::parse_file_with_gaps(text, &self.markdown_title(id), self.base(id).as_deref());
        Ok((self.markdown_after_parse(id, text, doc), gaps))
    }

    fn xml_after_parse(&self, id: &str, text: &str, mut doc: Document) -> Document {
        if text.contains("href=") { self.links_to_ids(&self.doc_dir(id), &mut doc); }
        self.sources_here(id, &mut doc, false);
        if text.contains("<datatable") { self.update_table_refs(&mut doc); }
        doc
    }

    pub fn preview_load(&self, id: &str) -> Option<PreviewLoad> {
        let m = self.index.get(id)?;
        if m.kind == DocKind::Table || m.obsidian_base() || self.is_encrypted(id) { return None }
        Some(PreviewLoad { path: self.path(id), title: self.markdown_title(id), base: self.base(id), kind: m.kind, markdown: m.markdown, html: self.is_html(id) })
    }

    pub fn finish_preview(&self, id: &str, read: ReadPreview) -> Result<Document> {
        anyhow::ensure!(self.index.contains_key(id) && self.path(id) == read.path, "文档在读取时被移动或删除了");
        if self.kind(id) == DocKind::Board || self.is_html(id) { return Ok(read.doc) }
        if self.is_markdown(id) { return Ok(self.markdown_after_parse(id, &read.text, read.doc)) }
        Ok(self.xml_after_parse(id, &read.text, read.doc))
    }

    fn markdown_after_parse(&self, id: &str, text: &str, mut doc: Document) -> Document {
        if let Some(w) = self.index.get(id).map(|m| &m.table_widths).filter(|w| !w.is_empty()) { crate::markdown::apply_table_widths(&mut doc.blocks, w); }
        if let Some(w) = self.index.get(id).map(|m| &m.table_nowrap).filter(|w| !w.is_empty()) { crate::markdown::apply_table_nowrap(&mut doc.blocks, w); }
        if let Some(m) = self.index.get(id).filter(|m| !m.table_merges.is_empty()) { crate::markdown::apply_table_merges(&mut doc.blocks, &m.table_merges, &m.table_merge_keys); }
        if let Some(f) = self.index.get(id).map(|m| &m.folds).filter(|f| !f.is_empty()) { crate::markdown::apply_folds(&mut doc.blocks, f); }
        if let Some(w) = self.index.get(id).map(|m| &m.wraps).filter(|w| !w.is_empty()) { crate::markdown::apply_wraps(&mut doc.blocks, w); }
        if let Some(w) = self.index.get(id).map(|m| &m.unwraps).filter(|w| !w.is_empty()) { crate::markdown::apply_unwraps(&mut doc.blocks, w); }
        if let Some(c) = self.index.get(id).map(|m| &m.code_captions).filter(|c| !c.is_empty()) { crate::markdown::apply_code_captions(&mut doc.blocks, c); }
        self.read_comments(id, &mut doc);
        if self.base(id).is_none() && let Some(dir) = self.path(id).parent() { crate::markdown::resolve_present(&mut doc.blocks, dir); }
        if text.contains("![[") && let Some((dir, vault)) = self.wiki_dirs(id) { crate::markdown::wiki_images(&mut doc.blocks, &dir, Some(&vault)); }
        crate::data_images::absorb(&mut doc.blocks, &self.top_dir);
        if self.base(id).is_none() { self.sources_here(id, &mut doc, true); }
        doc
    }

    pub fn markdown_load(&self, id: &str) -> Option<MarkdownLoad> {
        if !self.index.contains_key(id) || !self.is_markdown(id) || matches!(self.kind(id), DocKind::Board | DocKind::Table) || self.is_encrypted(id) { return None }
        let path = self.path(id);
        if crate::vfs::is_dataless(&path) || crate::vfs::metadata(&path).ok()?.len() < OFF_THREAD_BYTES { return None }
        Some(MarkdownLoad { title: self.markdown_title(id), base: self.base(id), path })
    }

    pub fn finish_markdown_load(&self, id: &str, read: ReadMarkdown, shared: bool) -> Result<(Document, Vec<usize>)> {
        self.finish_markdown_load_progressive(id, read, shared, true).map(|(doc, gaps, _)| (doc, gaps))
    }

    pub fn finish_markdown_load_progressive(&self, id: &str, read: ReadMarkdown, shared: bool, wait: bool) -> Result<(Document, Vec<usize>, Option<MarkdownRest>)> {
        anyhow::ensure!(self.index.contains_key(id) && self.path(id) == read.path, "文档在读取时被移动或删除了");
        let ReadMarkdown { text, doc, gaps, rest, .. } = read;
        let (doc, gaps, rest) = match rest {
            Some(r) if wait || shared || !self.comment_files(id).is_empty() => {
                let (d, g) = r.take(true).ok_or_else(|| anyhow::anyhow!("无法读取完整 Markdown 文档"))?;
                (d, g, None)
            }
            r => (doc, gaps, r),
        };
        let doc = self.markdown_after_parse(id, &text, doc);
        if !shared {
            #[cfg(not(target_family = "wasm"))]
            if rest.is_none() && let Some(job) = self.reads_as_job(id, &text, &doc) {
                let _ = std::thread::Builder::new().name("reads-as".into()).spawn(job);
            }
            self.loaded.borrow_mut().insert(id.to_string(), text);
            self.written.borrow_mut().remove(id);
        }
        Ok((doc, gaps, rest))
    }

    pub fn finish_markdown_rest(&self, id: &str, doc: Document) -> Document {
        let loaded = self.loaded.borrow();
        let text = loaded.get(id).map_or("", String::as_str);
        let doc = self.markdown_after_parse(id, text, doc);
        #[cfg(not(target_family = "wasm"))]
        if let Some(job) = self.reads_as_job(id, text, &doc) {
            let _ = std::thread::Builder::new().name("reads-as".into()).spawn(job);
        }
        doc
    }

    pub(super) fn mention_paths<'a>(&self, id: &str, links: impl IntoIterator<Item = &'a String>) -> HashMap<String, String> {
        let from = self.doc_dir(id);
        links.into_iter().filter_map(|to| self.index.get(to).filter(|m| !m.local() && !m.rel.is_empty())
            .map(|m| (to.clone(), format!("{}{}", layout::relative(&from, &m.rel), if m.folder.is_some() { "/" } else { "" })))).collect()
    }

    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn reads_as_job(&self, id: &str, disk: &str, doc: &Document) -> Option<impl FnOnce() + Send + 'static> {
        let m = self.index.get(id)?;
        if !self.is_markdown(id) || self.flat || m.local() || self.base(id).is_some() { return None }
        let mut links = HashSet::new();
        layout::each_inline_ref(doc, &mut |i| if let Some(l) = i.doc_link() { links.insert(l.id.clone()); });
        let links: Vec<String> = links.into_iter().collect();
        let mentions = self.mention_paths(id, &links);
        let copied = self.copied.borrow().get(id).cloned();
        let (doc, disk, top, file, slot, id) = (doc.clone(), disk.to_string(), self.top_dir.clone(), self.path(id), self.reads_as.clone(), id.to_string());
        Some(move || {
            let mention = |to: &str| mentions.get(to).cloned();
            let (text, files) = markdown_text(&doc, Some(&disk), &MdWrite { top: &top, file: &file, base: None, name: None, copied: copied.as_ref(), mentions: Some(&mention) });
            if !files.is_empty() { return }
            let r = ReadsAs { disk: text_hash(&disk), text: std::sync::Arc::new(text), links, mentions, copied };
            if let Ok(mut s) = slot.lock() { s.insert(id, r); }
        })
    }

    pub(super) fn reads_as(&self, id: &str, disk: &str) -> Option<std::sync::Arc<String>> {
        let mut s = self.reads_as.lock().ok()?;
        let r = s.get(id)?;
        if r.disk == text_hash(disk) && r.copied.as_ref() == self.copied.borrow().get(id) && r.mentions == self.mention_paths(id, &r.links) {
            return Some(r.text.clone());
        }
        s.remove(id);
        None
    }

    pub(super) fn reads_as_gone(&self, id: &str) {
        if let Ok(mut s) = self.reads_as.lock() { s.remove(id); }
    }

    fn library_tops(&self, id: &str) -> Vec<PathBuf> {
        let mut out = vec![];
        if !self.flat && self.index.get(id).is_some_and(|m| !m.local()) {
            let mut dir = self.path(id).parent().map(Path::to_path_buf);
            while let Some(d) = dir {
                if d == self.top_dir || d.join(INTERNAL).join("format.json").fs_is_file() { out.push(d.clone()); }
                dir = d.parent().map(Path::to_path_buf);
            }
        }
        if !out.contains(&self.top_dir) { out.insert(0, self.top_dir.clone()); }
        out
    }

    fn sources_here(&self, id: &str, doc: &mut Document, assets_only: bool) {
        let tops = std::cell::OnceCell::new();
        let tops = || tops.get_or_init(|| self.library_tops(id));
        let assets = std::cell::OnceCell::new();
        let assets = || assets.get_or_init(|| tops().iter().map(|t| Self::assets_in(t)).collect::<Vec<PathBuf>>());
        let here = |src: &str| -> Option<PathBuf> {
            if src.is_empty() || src.contains("://") || src.starts_with("data:") { return None }
            if !crate::paths::is_absolute_anywhere(src) {
                if !(src.contains(['/', '\\']) && !src.contains(':')) { return None }
                let at: Vec<PathBuf> = tops().iter().map(|t| crate::paths::resolve(src, t)).collect();
                return at.iter().find(|p| p.fs_exists()).or(at.first()).cloned();
            }
            if Path::new(src).fs_is_absolute() && Path::new(src).fs_exists() { return None }
            tops().iter().find_map(|t| in_assets(t, src))
        };
        doc.map_sources(|src| here(src).filter(|p| !assets_only || assets().iter().any(|a| p.starts_with(a))).map(|p| p.to_string_lossy().into_owned()));
    }

    fn portable_sources(&self, id: &str, doc: &Document) -> Option<Document> { portable_sources_in(&self.library_tops(id), doc) }

    fn record_previous_at(&self, rel: &str, previous: &[u8], force: bool) {
        if let Some(o) = self.objects() { record_previous_in(&o, &self.top_dir, rel, previous, force) }
    }
}

fn links_to_paths_by(dir: &str, doc: &mut Document, path: &dyn Fn(&str) -> Option<String>) {
    layout::each_inline(doc, &mut |i| {
        let Some(l) = i.doc_link().cloned() else { return };
        if docxml::doc_link_href(&i.xml).is_some() { return; }
        if let Some(rel) = path(&l.id) { i.xml = docxml::doc_link_href_xml(&layout::relative(dir, &rel), &l.title); }
    });
}

fn record_previous_in(o: &crate::objects::Objects, top: &Path, rel: &str, previous: &[u8], force: bool) {
    let head = o.head().and_then(|c| o.commit(&c));
    let latest = head.as_ref().and_then(|c| o.item_at(&c.tree, rel)).map(|i| i.sha);
    let recent = head.is_some_and(|c| crate::time::now_ms().saturating_sub(c.time) < crate::versions::MIN_INTERVAL * 1000);
    if latest.as_deref() == Some(crate::sync_base::blob_sha(previous).as_str()) {
        if force {
            let _ = o.seal();
            let _ = o.mark_saved(rel);
        }
        let _ = o.keep(previous);
        return
    }
    if !force && recent { let _ = o.keep(previous); return }
    let _ = o.seal();
    let _ = o.record(&[(rel.to_string(), Some(previous.to_vec()))], &|ps| crate::writers::trailer_for(top, ps), crate::time::now_ms());
    let _ = o.seal();
    let _ = o.mark_saved(rel);
}

fn portable_sources_in(tops: &[PathBuf], doc: &Document) -> Option<Document> {
    let portable = |src: &str| Path::new(src).fs_is_absolute().then(|| tops.iter().find_map(|t| crate::paths::portable_in(Path::new(src), t))).flatten();
    let cover = doc.cover.as_ref().map(|c| c.src.as_str());
    if !doc.asset_sources().iter().map(String::as_str).chain(cover).any(|s| portable(s).is_some()) { return None }
    let mut out = doc.clone();
    out.map_sources(portable);
    Some(out)
}

pub(super) struct MarkdownMeta {
    widths: Vec<Vec<f32>>,
    nowrap: Vec<Vec<bool>>,
    merges: (Vec<Vec<[u32; 4]>>, Vec<u32>),
    folds: Vec<String>,
    wraps: (Vec<String>, Vec<String>),
    captions: Vec<(String, String)>,
}

impl MarkdownMeta {
    pub(super) fn of(blocks: &[crate::model::Block]) -> Self {
        use crate::markdown as md;
        MarkdownMeta {
            widths: md::table_widths(blocks),
            nowrap: md::table_nowrap(blocks),
            merges: md::table_merges(blocks),
            folds: md::folds(blocks),
            wraps: md::wrap_marks(blocks),
            captions: md::code_captions(blocks),
        }
    }

    pub(super) fn put(self, m: &mut Meta) {
        m.table_widths = self.widths;
        m.table_nowrap = self.nowrap;
        (m.table_merges, m.table_merge_keys) = self.merges;
        m.folds = self.folds;
        (m.wraps, m.unwraps) = self.wraps;
        m.code_captions = self.captions;
    }
}

pub(super) struct MdWrite<'a> {
    pub top: &'a Path,
    pub file: &'a Path,
    pub base: Option<&'a Path>,
    pub name: Option<&'a str>,
    pub copied: Option<&'a HashMap<PathBuf, String>>,
    pub mentions: Option<&'a dyn Fn(&str) -> Option<String>>,
}

pub(super) fn markdown_text(doc: &Document, disk: Option<&str>, w: &MdWrite) -> (String, Vec<(PathBuf, String)>) {
    let disk_front = disk.map(|d| crate::markdown::front_matter(d.trim_start_matches('\u{feff}')).0).unwrap_or_default();
    let front = match &doc.props { Some(yaml) => crate::markdown::framed_front(yaml, disk_front), None => disk_front.to_string() };
    let wiki = disk.filter(|d| d.contains("![[")).and_then(|_| Some((w.file.parent()?.to_path_buf(), crate::markdown::wiki_vault(w.file, Some(w.top), &[]))));
    let dir = w.file.parent().filter(|_| w.base.is_none());
    let attach = dir.and_then(|d| d.ancestors().find(|v| v.starts_with(w.top) && v.join(".obsidian").fs_is_dir())).map(crate::markdown::Attach::of);
    let out = crate::markdown::write_file_with(doc, &front, &crate::markdown::Options {
        library_dir: Some(w.top),
        base: w.base,
        name: w.name,
        copied: w.copied,
        original: disk,
        wiki: wiki.as_ref().map(|(d, v)| (d.as_path(), Some(v.as_path()))),
        dir,
        mentions: w.mentions,
        attach: attach.as_ref(),
        ..Default::default()
    });
    let bom = if disk.is_some_and(|d| d.starts_with('\u{feff}')) { "\u{feff}" } else { "" };
    (format!("{bom}{}", out.text), out.files)
}

impl Store {
    fn serialize_doc(&self, id: &str, doc: &Document, disk: Option<&str>) -> String { self.serialize_with_copies(id, doc, disk).0 }

    fn serialize_with_copies(&self, id: &str, doc: &Document, disk: Option<&str>) -> (String, Vec<(PathBuf, String)>) {
        if self.kind(id) == DocKind::Board { return (crate::whiteboard::write_file(doc), vec![]); }
        if self.kind(id) == DocKind::Table { return (String::new(), vec![]); }
        if !self.is_markdown(id) {
            let mut portable = self.portable_sources(id, doc);
            let mut refresh_tables = false;
            doc.for_each_block(|b| if let crate::model::BlockKind::DataTable(t) = &b.kind {
                refresh_tables |= self.updated_table_ref(t).is_some();
            });
            if refresh_tables { self.update_table_refs(portable.get_or_insert_with(|| doc.clone())); }
            if !self.flat && !doc.doc_links().is_empty() {
                self.links_to_paths(&self.doc_dir(id), portable.get_or_insert_with(|| doc.clone()));
            }
            return (docxml::serialize(portable.as_ref().unwrap_or(doc)), vec![]);
        }
        let base = self.base(id);
        let name = base.is_some().then(|| self.markdown_title(id));
        let copied = self.copied.borrow();
        let from = self.doc_dir(id);
        let mention = |to: &str| self.index.get(to).filter(|m| !m.local() && !m.rel.is_empty())
            .map(|m| format!("{}{}", layout::relative(&from, &m.rel), if m.folder.is_some() { "/" } else { "" }));
        let mentions: Option<&dyn Fn(&str) -> Option<String>> = (base.is_none() && !self.flat).then_some(&mention);
        let file = self.path(id);
        markdown_text(doc, disk, &MdWrite { top: &self.top_dir, file: &file, base: base.as_deref(), name: name.as_deref(), copied: copied.get(id), mentions })
    }

    fn begin_write(&mut self) -> Result<WriteLock> {
        self.writes.set(self.writes.get() + 1);
        if self.batch.lock.is_some() { return Ok(WriteLock(vec![], None)); }
        crate::vfs::create_dir_all(self.internal())?;
        let lock = WriteLock(self.lock_files(self.v5)?, self.noting());
        anyhow::ensure!(!self.flat || !self.top_dir.join(INTERNAL).join("format.json").fs_exists(), "文档库已升级到新格式，请重新打开 Oh My Notes");
        let marker: FormatMarker = serde_json::from_slice(&crate::vfs::read(self.internal().join("format.json"))?)?;
        anyhow::ensure!(marker.format <= FORMAT, "这个文档库由更新版本的 Oh My Notes 创建，请升级后再打开");
        anyhow::ensure!((self.v5 || marker.format < 5) && (self.v6 || marker.format < 6), "文档库已升级到新格式，请重新打开 Oh My Notes");
        let read = self.v5 && !self.meta_held();
        if self.v5 {
            if read {
                let before = std::mem::take(&mut self.index);
                self.load_meta(&mut vec![]);
                self.reclaim_open(before);
            }
        } else if self.flat {
            if let Some(index) = reread::<HashMap<String, Meta>>(&self.index_file()) { self.index = index; self.index.retain(|id, _| safe_entry_id(id)); self.index.values_mut().for_each(Meta::take_star); }
        } else if let Some(disk) = reread::<DiskIndex>(&self.index_file()) {
            let before = std::mem::take(&mut self.index);
            let local = self.read_local();
            self.index = self.from_disk(&disk, &local);
            self.foreign = foreign_of(&disk);
            self.reclaim_open(before);
        }
        if !self.v6 && let Some(trash) = reread(&self.trash_index_file()) { self.trash = checked_trash(trash); }
        self.apply_pending_opened();
        if read { self.mark_synced(true, HashSet::new()); }
        Ok(lock)
    }

    fn apply_pending_opened(&mut self) {
        for (id, t) in &self.view.get_mut().opened {
            if let Some(m) = self.index.get_mut(id) { m.opened = m.opened.max(*t); }
        }
    }

    pub fn flush_view_state(&mut self) -> Result<()> {
        self.save_inodes();
        let scroll = std::mem::take(&mut self.view.get_mut().scroll);
        let opened = if self.view.get_mut().opened.is_empty() { Ok(()) } else {
            self.begin_write().and_then(|_lock| if self.flat { self.save_index() } else { self.save_local(&self.local_state()).map(|()| self.local_written()) })
                .map(|()| self.view.get_mut().opened.clear())
        };
        if scroll.is_empty() { return opened }
        let mut s = self.settings();
        let mut changed = false;
        for (id, top) in scroll {
            changed |= match top {
                Some((ix, y)) => s.scroll_top.insert(id, [ix as f32, y]) != Some([ix as f32, y]),
                None => s.scroll_top.remove(&id).is_some(),
            };
        }
        opened.and(if changed { self.save_settings(&s) } else { Ok(()) })
    }

    fn reclaim_open(&mut self, before: HashMap<String, Meta>) {
        let open: Vec<String> = self.loaded.borrow().keys().filter(|id| !self.index.contains_key(*id)).cloned().collect();
        let mut changed = false;
        for id in open {
            let Some(old) = before.get(&id).filter(|m| !m.local() && m.folder.is_none() && !m.rel.is_empty()) else { continue };
            let other = self.index.iter().find(|(_, m)| !m.local() && m.folder.is_none() && m.rel == old.rel).map(|(k, _)| k.clone());
            match other {
                Some(other) => { self.index.remove(&other); }
                None if self.abs(&old.rel).fs_exists() => {}
                None => continue,
            }
            self.index.insert(id, old.clone());
            changed = true;
        }
        if changed { derive_tree(&mut self.index); }
    }

    fn save_index(&self) -> Result<()> {
        if self.batch.lock.is_some() { self.batch.index.set(true); return Ok(()); }
        if self.flat { return save_json(&self.index_file(), &self.index); }
        if self.v5 { return self.save_meta(); }
        save_json(&self.index_file(), &self.disk_index())?;
        self.save_local(&self.local_state())
    }

    pub fn batch<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> Result<T> {
        self.begin_batch()?;
        let out = f(self);
        self.end_batch()?;
        Ok(out)
    }

    pub fn begin_batch(&mut self) -> Result<()> {
        if self.batch.depth == 0 {
            let lock = self.begin_write()?;
            self.batch.lock = Some(lock);
        }
        self.batch.depth += 1;
        Ok(())
    }

    pub fn end_batch(&mut self) -> Result<()> {
        anyhow::ensure!(self.batch.depth > 0, "没有进行中的批量写入");
        self.batch.depth -= 1;
        if self.batch.depth > 0 { return Ok(()); }
        let lock = self.batch.lock.take();
        let mut r: Result<()> = Ok(());
        #[cfg(unix)]
        for dir in self.batch.dirs.take() {
            if let Err(e) = crate::vfs::File::open(&dir).and_then(|f| crate::vfs::sync_all(&f)) { r = Err(e.into()); }
        }
        #[cfg(not(unix))]
        self.batch.dirs.take();
        if self.batch.index.take() && r.is_ok() { r = self.save_index(); }
        drop(lock);
        r
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        if self.batch.lock.is_none() { return write_atomic(path, bytes); }
        write_atomic_with(path, bytes, false, Flush::Ordered)?;
        if let Some(dir) = path.parent() {
            let mut dirs = self.batch.dirs.borrow_mut();
            if !dirs.iter().any(|d| d == dir) { dirs.push(dir.to_path_buf()); }
        }
        Ok(())
    }

    fn free_name(&self, dir: &str, base: &str, ext: Option<&str>, own: Option<&str>) -> String {
        let own_rel = own.and_then(|id| self.index.get(id)).map(|m| m.rel.to_lowercase());
        let taken: HashSet<String> = self.index.values().filter(|m| !m.local() && parent_rel(&m.rel) == dir).map(|m| m.rel.to_lowercase()).collect();
        for n in 1.. {
            let stem = if n == 1 { base.to_string() } else { layout::numbered(base, n) };
            let name = match ext { Some(e) => format!("{stem}.{e}"), None => stem };
            let rel = join_rel(dir, &name);
            let low = rel.to_lowercase();
            if own_rel.as_deref() == Some(low.as_str()) { return name; }
            let path = self.abs(&rel);
            let on_disk = path.fs_symlink_metadata().is_ok() || layout::placeholder(&path).is_some_and(|p| p.fs_exists());
            if !taken.contains(&low) && !on_disk { return name; }
        }
        unreachable!()
    }

    fn require_markdown_format(&self) -> Result<()> {
        let path = self.internal().join("format.json");
        let format = reread::<FormatMarker>(&path).map_or(0, |m| m.format);
        if format < 3 { write_atomic(&path, &serde_json::to_vec_pretty(&FormatMarker { format: 3, id: String::new() })?)?; }
        Ok(())
    }

    fn flat_folders(&mut self) -> Result<()> {
        let format = reread::<FormatMarker>(&self.internal().join("format.json")).map_or(0, |m| m.format);
        if format >= 2 { return Ok(()); }
        let _lock = self.begin_write()?;
        let backup = self.top_dir.join("index.before-folders.json");
        if !backup.fs_exists() { write_atomic(&backup, &serde_json::to_vec_pretty(&self.index)?)?; }
        let docs = self.top_dir.join("docs");
        let mut index = self.index.clone();
        migrate::pages_to_folders(&mut index, |id| docs.join(format!("{id}.xml")).fs_is_file(), |id| crate::vfs::read_to_string(docs.join(format!("{id}.xml"))).ok().and_then(|x| docxml::parse(&x).ok()).map(|d| d.title.text));
        self.index = index;
        self.save_index()?;
        write_atomic(&self.internal().join("format.json"), &serde_json::to_vec_pretty(&FormatMarker { format: 2, id: String::new() })?)
    }

    fn list_flat(&mut self, locked: bool) -> Vec<Entry> {
        let mut out = vec![];
        let mut dirty = false;
        let files: Vec<(String, PathBuf, bool)> = crate::vfs::read_dir(self.top_dir.join("docs")).map(|rd| rd.flatten().map(|e| e.path()).filter_map(|p| {
            let markdown = match p.extension().and_then(|s| s.to_str()) { Some("xml") => false, Some("md") => true, _ => return None };
            Some((p.file_stem()?.to_str()?.to_string(), p, markdown))
        }).collect()).unwrap_or_default();
        let local: Vec<(String, PathBuf, bool)> = self.index.iter().filter_map(|(id, m)| Some((id.clone(), PathBuf::from(m.path.as_ref()?), true))).collect();
        for (id, p, markdown) in files.into_iter().chain(local) {
            if !safe_entry_id(&id) { continue; }
            let md = crate::vfs::metadata(&p).ok();
            if md.is_none() && self.index.get(&id).is_some_and(Meta::local) { continue; }
            if markdown && !self.index.get(&id).is_some_and(|m| m.markdown) && locked && self.require_markdown_format().is_ok() {
                let t = now();
                let m = self.index.entry(id.clone()).or_insert(Meta { created: t, modified: t, ..Default::default() });
                m.markdown = true;
                m.name = m.name.take().or(Some("未命名".into()));
                dirty = true;
            }
            let stamp = md.as_ref().and_then(|m| Some((m.modified().ok()?, m.len())));
            let parsed = match self.parsed.get(&id).filter(|c| stamp == Some((c.0, c.1))) {
                Some(c) => c.2.clone(),
                None if crate::vfs::is_dataless(&p) => Parsed { title: self.index.get(&id).and_then(|m| m.name.clone()).unwrap_or_default(), ..Default::default() },
                None => {
                    #[cfg(test)]
                    DOC_READS.with(|n| n.set(n.get() + 1));
                    let table = table_file(&p);
                    let parsed = if table {
                        if self.enclosing_vault(&id).is_some() {
                            let fallback = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                            Parsed { title: fallback, ..Default::default() }
                        } else {
                            let body = crate::table::block_text(&self.top_dir, &crate::table::TableRef::new(p.strip_prefix(&self.top_dir).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default()));
                            Parsed { title: String::new(), icon: None, body: body.into(), props: None, reminders: vec![], links: self.table_links(&p), files: vec![], comments: 0, tags: vec![], aliases: vec![] }
                        }
                    } else {
                        let Ok(bytes) = crate::vfs::read(&p) else { continue };
                        if crate::doc_crypto::is_encrypted_bytes(&bytes) {
                            let fallback = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                            Parsed { title: fallback, ..Default::default() }
                        } else {
                            let Some(text) = crate::doc_crypto::safe_search_text(&bytes) else { continue };
                            let doc = self.parse_doc(&id, text).unwrap_or_default();
                            Parsed { title: doc.title.text.clone(), icon: doc.icon.clone(), body: doc.plain_text().into(), props: doc.props.clone().map(Into::into), reminders: doc.reminders(), links: doc.doc_links(), files: self.file_refs(&id, &doc), comments: doc.comments.len(), tags: doc.tags(), aliases: doc.aliases() }
                        }
                    };
                    if let Some((t, len)) = stamp { self.parsed.insert(id.clone(), (t, len, parsed.clone())); }
                    parsed
                }
            };
            if !self.index.contains_key(&id) {
                let t = md.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or_else(now);
                self.index.insert(id.clone(), Meta { created: t, modified: t, ..Default::default() });
                dirty = true;
            }
            let Parsed { mut title, icon, body, props, reminders, links, tags, aliases, .. } = parsed;
            if self.index[&id].named_by_file() { title = self.markdown_title(&id); }
            out.push(Entry { id: id.clone(), meta: self.index[&id].clone(), title, icon, body, props, reminders, links, note: None, top: String::new(), tags, aliases });
        }
        let mut folders: Vec<(&String, &Meta)> = self.index.iter().filter(|(_, m)| m.folder.is_some()).collect();
        folders.sort_by(|a, b| a.0.cmp(b.0));
        for (id, meta) in folders {
            out.push(Entry { id: id.clone(), meta: meta.clone(), title: meta.folder.clone().unwrap_or_default(), icon: None, body: Default::default(), props: None, reminders: vec![], links: vec![], note: None, top: String::new(), tags: vec![], aliases: vec![] });
        }
        let seen: HashSet<&str> = out.iter().map(|e| e.id.as_str()).collect();
        self.parsed.retain(|id, _| seen.contains(id.as_str()));
        if dirty && locked { let _ = self.save_index(); }
        out
    }

    fn relocate(&mut self, moves: &[(String, String)]) -> Result<()> {
        anyhow::ensure!(!self.flat, "旧格式的文档库没有真实文件夹");
        let left: Vec<String> = moves.iter().filter_map(|(id, _)| self.index.get(id)?.parent.clone()).collect();
        let mut new_rel: HashMap<String, String> = HashMap::new();
        let mut dirs: Vec<(String, &str)> = vec![];
        for (id, to) in moves {
            let m = self.index.get(id).ok_or_else(|| anyhow::anyhow!("文档或文件夹不存在"))?;
            anyhow::ensure!(!m.local(), "单独打开的文件只能复制进文件夹");
            if m.folder.is_some() {
                anyhow::ensure!(*to != m.rel && !to.starts_with(&format!("{}/", m.rel)), "不能移动到自身或后代文件夹中");
                let prefix = format!("{}/", m.rel);
                for (k, c) in &self.index {
                    if let Some(rest) = c.rel.strip_prefix(&prefix) && !c.local() { new_rel.insert(k.clone(), format!("{to}/{rest}")); }
                }
                dirs.push((prefix, to));
            }
            new_rel.insert(id.clone(), to.clone());
        }
        let affected: HashSet<&str> = new_rel.keys().map(String::as_str).collect();
        let old_rel: HashMap<String, String> = new_rel.iter().map(|(k, to)| (self.index[k].rel.clone(), to.clone())).collect();
        let moved = |p: &str| old_rel.get(p).cloned().or_else(|| dirs.iter().find_map(|(d, to)| p.strip_prefix(d.as_str()).map(|r| format!("{to}/{r}"))));
        let was_at: HashMap<String, String> = new_rel.keys().map(|k| (k.clone(), self.index[k].rel.clone())).collect();
        let stems: HashSet<String> = new_rel.keys().filter(|k| self.index[*k].folder.is_none())
            .filter_map(|k| Path::new(&self.index[k].rel).file_stem().map(|s| s.to_string_lossy().to_lowercase())).collect();
        let mut set: HashMap<PathBuf, bool> = HashMap::new();
        let mut updates = |k: &str| -> bool {
            let Some((_, vault)) = self.wiki_dirs(k) else { return true };
            *set.entry(vault).or_insert_with_key(|v| crate::markdown::obsidian_setting(v, "alwaysUpdateLinks").and_then(|x| x.as_bool()) != Some(false))
        };
        let target_of = |raw: &str| -> String { raw[..raw.find(['#', '|']).unwrap_or(raw.len())].trim().to_string() };
        let wiki_hit = |raw: &str, here: bool| {
            let t = target_of(raw);
            let name = Path::new(&t).file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            !t.is_empty() && (stems.contains(name.strip_suffix(".md").unwrap_or(&name)) || here && (t.starts_with("./") || t.starts_with("../")))
        };
        let wiki_to = |file: &Path, vault: &Path, new_dir: &str, t: &str| -> Option<String> {
            let found = crate::markdown::resolve_wiki(t, file, vault)?;
            let rel = crate::paths::portable_in(&found, &self.top_dir)?;
            let now = moved(&rel).unwrap_or(rel);
            let keep_ext = t.to_lowercase().ends_with(".md");
            let bare = |p: String| if keep_ext { p } else { p.strip_suffix(".md").map(str::to_string).unwrap_or(p) };
            let new = if t.starts_with("./") || t.starts_with("../") {
                let r = layout::relative(new_dir, &now);
                bare(if r.starts_with("..") { r } else { format!("./{r}") })
            } else if t.contains('/') {
                let base = crate::paths::portable_in(vault, &self.top_dir).unwrap_or_default();
                let inside = if base.is_empty() { now.as_str() } else { now.strip_prefix(&format!("{base}/"))? };
                bare(inside.to_string())
            } else {
                bare(Path::new(&now).file_name()?.to_string_lossy().into_owned())
            };
            (!new.eq_ignore_ascii_case(t)).then_some(new)
        };
        let mut docs = vec![];
        for (k, m) in &self.index {
            if m.folder.is_some() || m.local() || !m.kind.is_doc() { continue; }
            let (here, dir, parsed) = (affected.contains(k.as_str()), parent_rel(&m.rel), self.parsed.get(k).map(|p| &p.2));
            let to = new_rel.get(k).map_or(dir, |r| parent_rel(r));
            let after = |id: &str| new_rel.get(id).or_else(|| self.index.get(id).map(|m| &m.rel));
            let mentions = !m.markdown && parsed.is_none_or(|p| p.links.iter().any(|l| self.index.get(&l.target).zip(after(&l.target)).is_some_and(|(t, now)| layout::relative(dir, &t.rel) != layout::relative(to, now))));
            let files = parsed.is_none_or(|p| p.files.iter().any(|h| if here { layout::rebase_link(dir, to, h, &moved).is_some() } else { layout::link_path(dir, h).is_some_and(|t| moved(&t).is_some()) }));
            let wikis = m.markdown && parsed.is_none_or(|p| p.files.iter().filter_map(|h| h.strip_prefix("ohmynote-wiki:")).any(|raw| wiki_hit(raw, here))) && updates(k);
            if !mentions && !files && !wikis { continue; }
            if crate::doc_crypto::is_encrypted_file(&self.path(k)) { continue; }
            let Ok(text) = crate::vfs::read_to_string(self.path(k)) else { continue };
            if !files && !wikis && !text.contains("type=\"doc\"") { continue; }
            let Ok(doc) = self.parse_doc(k, &text) else { continue };
            let mut wiki: HashMap<String, String> = HashMap::new();
            if wikis && let Some((_, vault)) = self.wiki_dirs(k) {
                let file = self.path(k);
                let embeds = crate::markdown::wiki_embeds(&doc.blocks);
                for raw in doc.links().iter().filter_map(|l| l.strip_prefix("ohmynote-wiki:")).chain(embeds.iter().map(String::as_str)).filter(|raw| wiki_hit(raw, here)) {
                    let t = target_of(raw);
                    if let Some(new) = wiki_to(&file, &vault, to, &t) { wiki.insert(t, new); }
                }
            }
            docs.push((k.clone(), text, doc, dir.to_string(), wiki));
        }
        let mut done: Vec<(PathBuf, PathBuf)> = vec![];
        for (id, to) in moves {
            let from = self.abs(&self.index[id].rel);
            let dest = self.abs(to);
            let r = (|| -> Result<()> {
                if let Some(p) = dest.parent() { crate::vfs::create_dir_all(p)?; }
                let same = from.to_string_lossy().to_lowercase() == dest.to_string_lossy().to_lowercase();
                anyhow::ensure!(same || dest.fs_symlink_metadata().is_err(), "已存在同名文件：{to}");
                crate::vfs::rename(&from, &dest)?;
                Ok(())
            })();
            if let Err(e) = r {
                for (a, b) in done.iter().rev() { let _ = crate::vfs::rename(b, a); }
                return Err(e);
            }
            done.push((from, dest));
        }
        for (k, rel) in &new_rel { if let Some(m) = self.index.get_mut(k) { m.rel = rel.clone(); } }
        self.foreign = std::mem::take(&mut self.foreign).into_iter()
            .map(|(k, a)| (dirs.iter().find_map(|(p, to)| k.strip_prefix(p.as_str()).map(|rest| format!("{to}/{rest}"))).unwrap_or(k), a)).collect();
        derive_tree(&mut self.index);
        if let Err(e) = self.rebind_moved_crypto(&was_at, &new_rel) {
            for (k, old) in &was_at {
                if let Some(m) = self.index.get_mut(k) { m.rel = old.clone(); }
            }
            derive_tree(&mut self.index);
            for (a, b) in done.iter().rev() { let _ = crate::vfs::rename(b, a); }
            return Err(e);
        }
        let mut synced: Vec<PathBuf> = vec![];
        for (k, text, mut doc, was, wiki) in docs {
            if self.is_read_only_file(&k) || self.is_locked(&k) { continue }
            let dir = parent_rel(&self.index[&k].rel).to_string();
            let relinked = doc.map_links(&mut |h| layout::rebase_link(&was, &dir, h, &moved));
            let relinked = (!wiki.is_empty() && crate::markdown::retarget_wiki(&mut doc.blocks, &mut |t| wiki.get(t.trim()).cloned())) | relinked;
            let relinked = (!wiki.is_empty() && crate::markdown::retarget_embeds(&mut doc.blocks, &mut |t| wiki.get(t.trim()).cloned())) | relinked;
            let markdown = self.is_markdown(&k);
            let (from, to, mut resourced) = (self.abs(&was), self.abs(&dir), false);
            doc.map_sources(|src| {
                let at = Path::new(src);
                if !at.fs_is_absolute() { return None }
                let new = crate::paths::portable_in(at, &self.top_dir).and_then(|rel| moved(&rel)).map(|rel| self.abs(&rel));
                resourced |= if markdown { crate::paths::portable(at, &from) != crate::paths::portable(new.as_deref().unwrap_or(at), &to) } else { new.is_some() };
                new.map(|p| p.to_string_lossy().into_owned())
            });
            let mentioned = !markdown && doc.doc_links().iter().any(|l| self.index.get(&l.target).is_some_and(|t| layout::relative(&was, was_at.get(&l.target).unwrap_or(&t.rel)) != layout::relative(&dir, &t.rel)));
            if !relinked && !resourced && !mentioned { continue; }
            let out = self.serialize_doc(&k, &doc, markdown.then_some(text.as_str()));
            if out == text { continue; }
            self.keep_version(&k, &text, true);
            let path = self.path(&k);
            match write_atomic_then(&path, out.as_bytes(), false) {
                Ok(()) => {
                    if let Some(dir) = path.parent() && !synced.iter().any(|d| d == dir) { synced.push(dir.to_path_buf()); }
                    let mut loaded = self.loaded.borrow_mut();
                    if !relinked && loaded.get(&k).is_some_and(|l| *l == text) { loaded.insert(k.clone(), out); }
                    self.parsed.remove(&k);
                }
                Err(e) => self.warnings.push(format!("未能更新文档中的链接（{}）：{e}", self.index[&k].rel)),
            }
        }
        if crate::table::sqlite::available() {
            let was: HashMap<&str, &str> = old_rel.iter().map(|(old, new)| (new.as_str(), old.as_str())).collect();
            let tables: Vec<(String, String)> = self.index.iter().filter(|(_, m)| m.folder.is_none() && !m.local() && m.kind == DocKind::Table).map(|(k, m)| (k.clone(), m.rel.clone())).collect();
            for (tid, now) in tables {
                if self.is_locked(&tid) { continue; }
                let before = was.get(now.as_str()).copied().unwrap_or(now.as_str());
                let (from, to) = (parent_rel(before), parent_rel(&now));
                let r = crate::table::sqlite::rewrite_notes(&self.abs(&now), |href| {
                    let target = layout::resolve(from, href)?;
                    let new = layout::relative(to, &moved(&target).unwrap_or(target));
                    (new != href).then_some(new)
                });
                if let Err(e) = r { self.warnings.push(format!("未能更新数据库中的笔记路径（{now}）：{e}")); }
            }
        }
        #[cfg(unix)]
        for dir in &synced { crate::vfs::File::open(dir).and_then(|f| crate::vfs::sync_all(&f))?; }
        #[cfg(not(unix))]
        drop(synced);
        self.keep_emptied(left);
        self.save_index()
    }

    fn keep_emptied(&mut self, parents: impl IntoIterator<Item = String>) {
        if self.flat { return }
        for p in parents {
            let Some(dir) = self.index.get(&p).filter(|m| m.folder.is_some() && !m.local() && !m.kept).map(|m| format!("{}/", m.rel)) else { continue };
            if self.index.values().any(|m| !m.local() && m.rel.starts_with(&dir)) { continue }
            if let Some(m) = self.index.get_mut(&p) { m.kept = true; }
        }
    }

    fn follow_title(&mut self, id: &str, title: &str, renamed: bool) -> Result<()> {
        let Some(m) = self.index.get(id) else { return Ok(()) };
        if m.attachment() { return Ok(()); }
        if let Some(old) = m.path.clone().map(PathBuf::from) {
            let name = title.replace(['/', '\\', ':'], "_");
            let name = name.trim().trim_start_matches('.');
            if name.is_empty() { return Ok(()); }
            let ext = old.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "md".into());
            let new = old.with_file_name(format!("{name}.{ext}"));
            if new == old || new.fs_try_exists()? { return Ok(()); }
            let encrypted_info = if crate::doc_crypto::is_encrypted_file(&old) {
                crate::doc_crypto::inspect_file(&old)?
            } else {
                None
            };
            if let Some(info) = &encrypted_info {
                let unlocked = self.keys.with(|c| {
                    c.is_unlocked(&crate::doc_crypto::KeyScope::Document(id.to_string()))
                        || c.is_unlocked(&crate::doc_crypto::KeyScope::Document(info.doc_id.clone()))
                });
                if !unlocked {
                    return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
                }
            }
            crate::vfs::rename(&old, &new)?;
            if let Some(info) = encrypted_info {
                let key = self.keys.with(|c| {
                    c.get(&crate::doc_crypto::KeyScope::Document(id.to_string()))
                        .copied()
                        .or_else(|| c.get(&crate::doc_crypto::KeyScope::Document(info.doc_id.clone())).copied())
                });
                if let Some(key) = key {
                    let key = crate::doc_crypto::Zeroizing::new(key);
                    let old_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &info.rel, &info.orig_ext);
                    let new_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, new.to_string_lossy().into_owned(), &ext);
                    if let Err(e) = crate::doc_crypto::rebind_file_context_atomic(&new, &key, &old_ctx, &new_ctx) {
                        let _ = crate::vfs::rename(&new, &old);
                        return Err(e.into());
                    }
                } else {
                    let _ = crate::vfs::rename(&new, &old);
                    return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
                }
            }
            self.index.get_mut(id).unwrap().path = Some(new.to_string_lossy().into_owned());
            return Ok(());
        }
        if self.flat {
            let m = self.index.get_mut(id).unwrap();
            if m.folder.is_some() { m.folder = Some(title.to_string()); } else if m.named_by_file() { m.name = Some(title.to_string()); }
            return Ok(());
        }
        let base = file_name_for(title);
        if let Some(folder) = self.folder_of_note(id) { return self.follow_note_title(id, &folder, &base); }
        let rel = m.rel.clone();
        let dir = parent_rel(&rel).to_string();
        let name = base_name(&rel);
        let ext = m.folder.is_none().then(|| ext_of(m).to_string());
        let stem = if ext.is_some() { stem_of(name) } else { name };
        let free = |s: &Self| s.free_name(&dir, &base, ext.as_deref(), Some(id));
        let to = if layout::name_fits(stem, &base) {
            if stem == base || !renamed { return Ok(()); }
            let to = free(self);
            if ext.as_ref().map_or(to.as_str(), |_| stem_of(&to)) != base { return Ok(()); }
            to
        } else { free(self) };
        self.relocate(&[(id.to_string(), join_rel(&dir, &to))])
    }

    fn lock_for_list(&mut self) -> Option<WriteLock> {
        if self.clean_due == Some(true) && self.batch.lock.is_none() {
            self.clean_due = None;
            if let Err(e) = self.clean_meta() { self.warnings.push(format!("无法整理文档索引：{e}")); }
        }
        match self.begin_write() {
            Ok(lock) => Some(lock),
            Err(e) => { self.warnings.push(format!("无法锁定文档库：{e}")); None }
        }
    }

    fn kept(&self, id: &str) -> bool { !self.v5 || self.merged.borrow().items.contains_key(id) }

    pub fn ids_at(&self, rel: &str) -> Vec<String> { self.index.iter().filter(|(_, m)| !m.local() && m.rel == rel).map(|(k, _)| k.clone()).collect() }

    fn inodes_file(&self) -> PathBuf { crate::file_ids::file(&self.internal(), &self.me.id) }

    fn note_file(&mut self, id: &str) {
        let Some(m) = self.index.get(id).filter(|m| !m.local()) else { return };
        let (rel, p) = (m.rel.clone(), self.path(id));
        if let Some(f) = crate::vfs::metadata(&p).ok().and_then(|md| crate::file_ids::of(&p, &md)) {
            self.inodes.insert(id.to_string(), crate::file_ids::Seen { path: rel, id: f });
            self.inodes_due.set(true);
        }
    }

    fn save_inodes(&self) {
        if self.flat || !self.inodes_due.get() || !self.internal().fs_is_dir() { return }
        if crate::file_ids::save(&self.inodes_file(), &self.inodes).is_ok() { self.inodes_due.set(false); }
    }

    pub fn paths(&self) -> HashMap<String, String> { self.index.iter().filter(|(_, m)| !m.local()).map(|(k, m)| (k.clone(), m.rel.clone())).collect() }

    pub fn follow_paths(&mut self, moves: &[(PathBuf, PathBuf)]) -> Result<bool> {
        if self.flat || moves.is_empty() { return Ok(false) }
        let _lock = self.begin_write()?;
        let rel = |p: &Path| p.strip_prefix(&self.top_dir).ok().map(|r| r.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"));
        let by_rel: HashMap<&str, &String> = self.index.iter().filter(|(_, m)| !m.local()).map(|(k, m)| (m.rel.as_str(), k)).collect();
        let found: Vec<(String, String)> = moves.iter().filter_map(|(a, b)| {
            let (a, b) = (rel(a)?, rel(b)?);
            if a.is_empty() || b.is_empty() || a == b { return None }
            Some(((*by_rel.get(a.as_str())?).clone(), b))
        }).filter(|(id, _)| self.kept(id)).collect();
        if found.is_empty() { return Ok(false) }
        for (id, b) in &found { if let Some(m) = self.index.get_mut(id) { m.rel = b.clone(); } }
        derive_tree(&mut self.index);
        self.parsed.clear();
        self.save_index()?;
        self.writes.set(self.writes.get() + 1);
        Ok(true)
    }

    pub fn writes(&self) -> u64 { self.writes.get() }

    pub fn list(&mut self) -> Vec<Entry> { self.list_with(None, true) }

    fn walk(&mut self) -> layout::Scan {
        let (index, parsed, checked) = (&self.index, &self.parsed, &mut self.checked);
        let mut read: Option<HashSet<&str>> = None;
        layout::scan(&self.top_dir, &mut |rel, path, kind, md| {
            let stamp = || crate::vfs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
            match checked.get(rel) { Some(None) => return true, Some(Some(was)) if Some(*was) == stamp() => return false, _ => {} }
            let read = read.get_or_insert_with(|| parsed.keys().filter_map(|id| index.get(id)).map(|m| m.rel.as_str()).collect());
            let ok = read.contains(rel) || crate::shown::ours(path, kind, md) || crate::doc_crypto::is_encrypted_file(path);
            checked.insert(rel.to_string(), if ok { None } else { stamp() });
            ok
        })
    }

    pub fn pictures_used(&self) -> HashSet<String> {
        let mut used = HashSet::new();
        for (id, (_, _, p)) in self.parsed.iter() {
            let Some(m) = self.index.get(id) else { continue };
            let dir = layout::parent_rel(&m.rel);
            used.extend(p.files.iter().filter_map(|f| layout::link_path(dir, f)).filter(|r| crate::shown::is_picture(r)));
        }
        used
    }

    fn paths_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut rels: Vec<(&str, &str)> = self.index.iter().map(|(k, m)| (k.as_str(), m.rel.as_str())).collect();
        rels.sort_unstable();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        rels.hash(&mut h);
        h.finish()
    }

    pub fn list_with(&mut self, progress: Option<&ListProgress>, parse: bool) -> Vec<Entry> {
        if !self.v5 {
            self.top_locked_cache.set(None);
        }
        if self.flat {
            let lock = self.lock_for_list();
            return self.list_flat(lock.is_some());
        }
        let paths = self.paths_stamp();
        let mut found = self.walk();
        #[cfg(test)]
        if let Some(meanwhile) = AFTER_WALK.with(|h| h.borrow_mut().take()) { meanwhile(); }
        let _lock = self.lock_for_list();
        if self.paths_stamp() != paths { found = self.walk(); }
        let mut disk = self.to_disk();
        let mut keys: HashSet<String> = found.dirs.iter().map(|d| format!("{d}/")).collect();
        keys.extend(found.docs.iter().cloned());
        keys.extend(found.pending.iter().cloned());
        let users = |k: &str, a: &Attached| !self.v5 || a.id != meta::path_id(k) || a.pinned || a.kept || a.locked;
        for d in &found.empty {
            let k = format!("{d}/");
            if !disk.get(&k).is_some_and(|a| users(&k, a)) { continue }
            let mut up = d.as_str();
            loop { keys.insert(format!("{up}/")); match up.rsplit_once('/') { Some((p, _)) => up = p, None => break } }
        }
        if !found.pictured.is_empty() {
            let used = self.pictures_used();
            let attach = self.top_dir.join(".obsidian").fs_is_dir().then(|| crate::markdown::Attach::of(&self.top_dir));
            let shown: Vec<String> = found.pictured.iter()
                .filter(|(d, pics)| pics.iter().any(|p| !used.contains(p)) && !attach.as_ref().is_some_and(|a| a.folder(&self.abs(layout::parent_rel(d))) == self.abs(d)))
                .map(|(d, _)| d.clone()).collect();
            for d in &shown {
                let mut up = d.as_str();
                loop { keys.insert(format!("{up}/")); match up.rsplit_once('/') { Some((p, _)) => up = p, None => break } }
            }
            found.empty.retain(|d| !keys.contains(&format!("{d}/")));
        }
        let hidden = found.hider();
        if self.v6 && _lock.is_some() && self.revive(&disk, &keys) { disk = self.to_disk(); }
        let mut renamed: Vec<(String, String)> = vec![];
        if !found.partial && !self.inodes.is_empty() {
            let fresh: HashMap<(u64, u64), (&String, crate::file_ids::FileId)> = keys.iter().filter(|k| !disk.contains_key(*k)).filter_map(|k| {
                let p = self.abs(k.trim_end_matches('/'));
                let f = crate::file_ids::of(&p, &crate::vfs::metadata(&p).ok()?)?;
                Some(((f.dev, f.ino), (k, f)))
            }).collect();
            if !fresh.is_empty() {
                for (k, a) in &disk {
                    if keys.contains(k) || hidden(k) || !self.kept(&a.id) { continue }
                    let Some(was) = self.inodes.get(&a.id) else { continue };
                    if let Some((new, _)) = fresh.get(&(was.id.dev, was.id.ino)).filter(|(n, now)| was.id.same_file(now) && n.ends_with('/') == k.ends_with('/')) { renamed.push((k.clone(), (*new).clone())); }
                }
            }
        }
        for (old, new) in &renamed { if let Some(a) = disk.remove(old) { disk.insert(new.clone(), a); } }
        let mut left_out = HashSet::new();
        let mut gone = vec![];
        if !found.partial {
            let (seen, here, v6) = (self.seen.get_mut(), &self.here.seen, self.v6);
            disk.retain(|k, a| keys.contains(k) || hidden(k) || {
                seen.remove(&a.id);
                if v6 && here.get(&a.id) == Some(k) { gone.push((a.id.clone(), k.clone())) } else { left_out.insert(k.clone()); }
                false
            });
        }
        let disk_left_out = !left_out.is_empty();
        let mut dirty = disk_left_out || !gone.is_empty() || !renamed.is_empty();
        for key in &keys {
            if disk.contains_key(key) { continue; }
            let t = crate::vfs::metadata(self.abs(key.trim_end_matches('/'))).ok().and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or_else(now);
            let made = if key.ends_with('/') { t } else { crate::vfs::file_times(&self.abs(key)).map_or(t, |(made, _)| made) };
            let id = if self.v5 { meta::path_id(key) } else { String::new() };
            disk.insert(key.clone(), Attached { id: id.clone(), created: made, modified: t, ..Attached::of(&id, &Meta::default()) });
            dirty = true;
        }
        if dirty {
            let local = self.local_state();
            let fresh = self.from_disk(&disk, &local);
            let old = std::mem::replace(&mut self.index, fresh);
            for (id, _) in &gone {
                self.parsed.remove(id);
            }
            let renamed_rels: HashSet<&str> = renamed.iter().flat_map(|(a, b)| [a.as_str(), b.as_str()]).collect();
            self.parsed.retain(|id, _| {
                match (old.get(id), self.index.get(id)) {
                    (Some(a), Some(b)) => {
                        a.rel == b.rel
                            && a.path == b.path
                            && a.folder.is_some() == b.folder.is_some()
                            && a.kind == b.kind
                            && a.markdown == b.markdown
                            && !renamed_rels.contains(b.rel.as_str())
                    }
                    _ => false,
                }
            });
        }
        let pending: HashSet<&str> = found.pending.iter().map(String::as_str).collect();
        let shown = |k: &str| keys.contains(k) || (found.partial && !hidden(k));
        let mut out = vec![];
        let mut reparsed = false;
        let mut seen_locks: Vec<(String, bool)> = vec![];
        let mut inodes: BTreeMap<String, crate::file_ids::Seen> = self.inodes.iter().filter(|(id, _)| self.index.get(*id).is_some_and(|m| !m.local())).map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut ids: Vec<String> = self.index.iter().filter(|(_, m)| m.folder.is_none()).map(|(k, _)| k.clone()).collect();
        ids.sort();
        if let Some(p) = progress { p.total.fetch_add(ids.len(), std::sync::atomic::Ordering::Relaxed); }
        for id in ids {
            if let Some(p) = progress { p.done.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
            let m = &self.index[&id];
            if !m.local() && !shown(&m.rel) { continue; }
            let p = self.path(&id);
            if m.local() && !p.fs_exists() { continue; }
            if !m.local() && pending.contains(m.rel.as_str()) && !p.fs_exists() {
                if let Some(ph) = layout::placeholder(&p) { layout::download(&ph); }
                let title = stem_of(base_name(&m.rel)).to_string();
                out.push(Entry { id: id.clone(), meta: m.clone(), title, icon: None, body: Default::default(), props: None, reminders: vec![], links: vec![], note: None, top: String::new(), tags: vec![], aliases: vec![] });
                continue;
            }
            let md = crate::vfs::metadata(&p).ok();
            #[cfg(test)]
            let dataless = crate::vfs::is_test_dataless(&p) || md.as_ref().is_some_and(crate::vfs::metadata_is_dataless);
            #[cfg(not(test))]
            let dataless = md.as_ref().is_some_and(crate::vfs::metadata_is_dataless);
            if !m.local() && !dataless && let Some(ref md) = md {
                seen_locks.push((id.clone(), crate::lock::lock_flag_of(md)));
            }
            if !m.local() && let Some(f) = md.as_ref().and_then(|md| crate::file_ids::look(self.inodes.get(&id), &m.rel, &p, md)) { inodes.insert(id.clone(), f); }
            let stamp = md.as_ref().and_then(|m| Some((m.modified().ok()?, m.len())));
            let parsed = match self.parsed.get(&id).filter(|c| stamp == Some((c.0, c.1))) {
                Some(c) => c.2.clone(),
                None if dataless || (!parse && !m.local()) => Parsed { title: stem_of(base_name(&m.rel)).to_string(), ..Default::default() },
                None => {
                    #[cfg(test)]
                    DOC_READS.with(|n| n.set(n.get() + 1));
                    let table = table_file(&p);
                    let parsed = if table {
                        if self.enclosing_vault(&id).is_some() {
                            let fallback = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                            Parsed { title: fallback, ..Default::default() }
                        } else {
                            let body = crate::table::block_text(&self.top_dir, &crate::table::TableRef::new(p.strip_prefix(&self.top_dir).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default()));
                            Parsed { title: String::new(), icon: None, body: body.into(), props: None, reminders: vec![], links: self.table_links(&p), files: vec![], comments: 0, tags: vec![], aliases: vec![] }
                        }
                    } else {
                        let Ok(bytes) = crate::vfs::read(&p) else { continue };
                        if crate::doc_crypto::is_encrypted_bytes(&bytes) {
                            let fallback = stem_of(base_name(m.path.as_deref().unwrap_or(&m.rel))).to_string();
                            Parsed { title: fallback, ..Default::default() }
                        } else {
                            let Some(text) = crate::doc_crypto::safe_search_text(&bytes) else { continue };
                            let doc = self.parse_doc(&id, text).unwrap_or_default();
                            Parsed { title: doc.title.text.clone(), icon: doc.icon.clone(), body: doc.plain_text().into(), props: doc.props.clone().map(Into::into), reminders: doc.reminders(), links: doc.doc_links(), files: self.file_refs(&id, &doc), comments: doc.comments.len(), tags: doc.tags(), aliases: doc.aliases() }
                        }
                    };
                    if let Some((t, len)) = stamp { self.parsed.insert(id.clone(), (t, len, parsed.clone())); reparsed = true; }
                    parsed
                }
            };
            let Parsed { mut title, icon, body, props, reminders, links, tags, aliases, .. } = parsed;
            if m.named_by_file() { title = self.markdown_title(&id); }
            out.push(Entry { id, meta: m.clone(), title, icon, body, props, reminders, links, note: None, top: String::new(), tags, aliases });
        }
        let mut folders: Vec<(&String, &Meta)> = self.index.iter().filter(|(_, m)| m.folder.is_some() && shown(&format!("{}/", m.rel))).collect();
        folders.sort_by(|a, b| a.0.cmp(b.0));
        for (id, meta) in folders {
            let p = self.abs(&meta.rel);
            if let Some(f) = crate::vfs::metadata(&p).ok().and_then(|md| crate::file_ids::look(self.inodes.get(id), &meta.rel, &p, &md)) { inodes.insert(id.clone(), f); }
            let title = meta.folder.clone().unwrap_or_default();
            out.push(Entry { id: id.clone(), meta: meta.clone(), title, icon: None, body: Default::default(), props: None, reminders: vec![], links: vec![], note: None, top: String::new(), tags: vec![], aliases: vec![] });
        }
        if !seen_locks.is_empty() {
            let needs_reconcile = seen_locks.iter().any(|(_, m)| *m)
                || self.top_locked()
                || self.index.values().any(|m| m.locked);
            let marked = if needs_reconcile {
                Some(self.read_local().marked)
            } else {
                let m = self.read_local().marked;
                (!m.is_empty()).then_some(m)
            };
            if let Some(marked) = marked {
                let mut lock_state = self.lock_state_with(marked);
                let outcome = lock_state.reconcile_os_flags(
                    &seen_locks,
                    |k| self.index.get(k).filter(|m| m.folder.is_none()).map(|_| self.path(k)),
                    _lock.is_some(),
                );
                if !outcome.metadata_updates.is_empty() {
                    for (id, on) in &outcome.metadata_updates {
                        if let Some(m) = self.index.get_mut(id) { m.locked = *on; }
                        if let Some(e) = out.iter_mut().find(|e| e.id == *id) { e.meta.locked = *on; }
                    }
                    dirty = true;
                }
                if outcome.marked_changed && _lock.is_some() {
                    let mut local = self.local_state();
                    local.marked = lock_state.marked;
                    if self.save_local(&local).is_ok() { self.local_written(); }
                }
                self.warnings.extend(outcome.warnings);
            }
        }
        if inodes != self.inodes { self.inodes = inodes; self.inodes_due.set(true); }
        self.save_inodes();
        subdocs::mark_notes(&self.folder_notes(), &mut out);
        let seen: HashSet<&str> = out.iter().map(|e| e.id.as_str()).collect();
        self.parsed.retain(|id, _| seen.contains(id.as_str()));
        if reparsed { let _ = self.save_parsed(); }
        let mut wrote_gone = false;
        if dirty && _lock.is_some() {
            let _ = self.save_index();
            wrote_gone = !gone.is_empty() && self.write_gone(&gone).is_ok();
        }
        if self.v6 { self.saw(&disk, &keys, &found.pending, found.partial, &gone, wrote_gone); }
        if disk_left_out && _lock.is_some() && let Some(s) = self.synced.get_mut() { s.absent.extend(left_out); }
        if self.clean_due == Some(false) { self.clean_due = Some(true); }
        out
    }

    pub fn adopt(&mut self, mut from: Store) {
        use std::mem::{replace, take};
        let old = (replace(&mut self.index, take(&mut from.index)), replace(&mut self.foreign, take(&mut from.foreign)), replace(&mut self.trash, take(&mut from.trash)));
        let mut spare = vec![];
        for (id, c) in from.parsed.drain() { match self.parsed.entry(id) { std::collections::hash_map::Entry::Vacant(v) => { v.insert(c); } _ => spare.push(c) } }
        self.checked.extend(from.checked.drain());
        self.inodes.extend(std::mem::take(&mut from.inodes));
        from.inodes_due.set(false);
        self.inodes_due.set(true);
        let old_meta = (replace(&mut self.seen, take(&mut from.seen)), replace(&mut self.merged, take(&mut from.merged)), replace(&mut self.synced, take(&mut from.synced)),
            replace(&mut self.seen_trash, take(&mut from.seen_trash)), replace(&mut self.here, take(&mut from.here)));
        self.clock.set(self.clock.get().max(from.clock.get()));
        self.top_locked_cache.set(None);
        self.writes.set(self.writes.get() + 1);
        crate::drop_later::drop_later((old, old_meta, spare));
    }

    fn saw(&mut self, disk: &DiskIndex, keys: &HashSet<String>, pending: &[String], partial: bool, gone: &[(String, String)], wrote: bool) {
        let mut changed = false;
        let seen = &mut self.here.seen;
        if wrote { for (id, _) in gone { changed |= seen.remove(id).is_some(); } }
        let pending: HashSet<&str> = pending.iter().map(String::as_str).collect();
        let merged = self.merged.borrow();
        let mut listed = 0;
        for (k, a) in disk {
            match seen.get(&a.id) {
                Some(p) if p == k => { listed += 1; continue }
                Some(_) => listed += 1,
                None => {}
            }
            if a.id.is_empty() || !keys.contains(k) || pending.contains(k.as_str()) || !merged.items.contains_key(&a.id) { continue }
            if seen.insert(a.id.clone(), k.clone()).is_none() { listed += 1; }
            changed = true;
        }
        drop(merged);
        if !partial && listed + if wrote { 0 } else { gone.len() } < seen.len() {
            let ids: HashSet<&str> = disk.values().map(|a| a.id.as_str()).chain(gone.iter().filter(|_| !wrote).map(|g| g.0.as_str())).collect();
            seen.retain(|id, _| ids.contains(id.as_str()));
            changed = true;
        }
        if changed { let _ = self.here.save(&self.top_dir, &self.key, &self.me.id); }
    }

    fn write_gone(&self, gone: &[(String, String)]) -> Result<()> {
        let at = now();
        let changes = gone.iter().flat_map(|(id, from)| [(id.clone(), "gone".to_string(), serde_json::json!({ "at": at, "from": from })), (id.clone(), "path".to_string(), serde_json::Value::Null)]).collect();
        meta::commit_over(&self.top_dir, &self.me, &self.clock, &mut self.merged.borrow_mut(), changes, &mut vec![])
    }

    fn revive(&mut self, disk: &DiskIndex, keys: &HashSet<String>) -> bool {
        let fresh: Vec<&String> = keys.iter().filter(|k| !disk.contains_key(*k)).collect();
        if fresh.is_empty() { return false }
        let from = self.merged.borrow().gone_from(meta::now_ms().saturating_sub(meta::PURGED_KEPT_MS));
        let changes: Vec<_> = fresh.into_iter().filter_map(|k| Some((from.get(k)?.clone(), "path".to_string(), serde_json::Value::String(k.clone())))).collect();
        if changes.is_empty() || meta::commit_over(&self.top_dir, &self.me, &self.clock, &mut self.merged.borrow_mut(), changes, &mut vec![]).is_err() { return false }
        let mut warnings = vec![];
        self.load_meta(&mut warnings);
        self.warnings.extend(warnings);
        true
    }

    fn load_parsed(&mut self) {
        let path = parsed_cache_path(&self.top_dir, &self.key);
        let wanted: Vec<(String, PathBuf)> = self.index.iter().filter(|(_, m)| m.folder.is_none()).map(|(k, _)| (k.clone(), self.path(k))).collect();
        self.parsed = Deferred::spawn(move || {
            let mut out = ParsedMap::new();
            let Some(c) = crate::vfs::read(&path).ok().and_then(|b| serde_json::from_slice::<ParsedCache>(&b).ok()) else { return out };
            if c.version != parsed_cache_version() { return out }
            let mut docs = c.docs;
            for (id, at) in wanted {
                let Some(d) = docs.remove(&at) else { continue };
                let reminders = d.reminders.into_iter().map(|(expire, notify, should_notify, whole_day)| crate::model::InlineReminder { expire, notify, should_notify, whole_day }).collect();
                let links = d.links.into_iter().map(|(target, block, line)| crate::model::DocLink { target, block, line }).collect();
                out.insert(id, (d.modified, d.len, Parsed { title: d.title, icon: d.icon, body: d.body.into(), props: d.props.map(Into::into), reminders, links, files: d.files, comments: d.comments, tags: d.tags, aliases: d.aliases }));
            }
            out
        });
    }

    fn save_parsed(&self) -> Result<()> {
        let docs = self.parsed.iter().map(|(id, (modified, len, p))| (self.path(id), CachedDoc {
            modified: *modified, len: *len, title: p.title.clone(), icon: p.icon.clone(), body: p.body.to_string(),
            reminders: p.reminders.iter().map(|r| (r.expire, r.notify, r.should_notify, r.whole_day)).collect(),
            links: p.links.iter().map(|l| (l.target.clone(), l.block, l.line.clone())).collect(),
            files: p.files.clone(),
            comments: p.comments,
            props: p.props.as_deref().map(str::to_string), tags: p.tags.clone(),
            aliases: p.aliases.clone(),
        })).collect();
        let path = parsed_cache_path(&self.top_dir, &self.key);
        if let Some(dir) = path.parent() { crate::vfs::create_dir_all(dir)?; }
        write_cache(&path, &serde_json::to_vec(&ParsedCache { version: parsed_cache_version(), docs })?)
    }

    fn read_doc_text(&self, id: &str) -> Result<String> {
        let p = self.path(id);
        if self.kind(id) == DocKind::Table { anyhow::ensure!(p.fs_exists(), "数据库文件已不在原处，可能已被移动或删除"); return Ok(String::new()); }
        anyhow::ensure!(!crate::vfs::is_dataless(&p), NOT_DOWNLOADED);
        let bytes = match crate::vfs::read(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && layout::placeholder(&p).is_some_and(|ph| ph.fs_exists()) => {
                if let Some(ph) = layout::placeholder(&p) { layout::download(&ph); }
                anyhow::bail!(NOT_DOWNLOADED)
            }
            r => r?,
        };
        if !crate::doc_crypto::is_encrypted_bytes(&bytes) {
            return Ok(String::from_utf8(bytes)?);
        }
        let info = crate::doc_crypto::inspect_envelope(&bytes)?;
        match info.mode {
            crate::doc_crypto::EnvelopeMode::Standalone => {
                let ctx = self.doc_context(id);
                if info.doc_id != ctx.doc_id {
                    return Err(crate::doc_crypto::CryptoError::ContextMismatch {
                        expected: format!("doc_id={}", ctx.doc_id),
                        actual: format!("doc_id={}", info.doc_id),
                    }.into());
                }
                let key = self.keys.with(|c| {
                    c.get(&crate::doc_crypto::KeyScope::Document(id.to_string())).copied()
                }).ok_or_else(|| crate::doc_crypto::CryptoError::Locked(id.to_string()))?;
                let key = crate::doc_crypto::Zeroizing::new(key);
                let plain = match crate::doc_crypto::decrypt_bytes_with_key(&bytes, &key, Some(&ctx)) {
                    Ok(plain) => plain,
                    Err(crate::doc_crypto::CryptoError::ContextMismatch { .. })
                        if info.doc_id == ctx.doc_id && crate::doc_crypto::is_sync_conflict_rel(&info.rel, &ctx.rel_path) =>
                    {
                        let stored_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &info.rel, &info.orig_ext);
                        crate::doc_crypto::decrypt_bytes_with_key(&bytes, &key, Some(&stored_ctx))?
                    }
                    Err(e) => return Err(e.into()),
                };
                Ok(String::from_utf8(plain.to_vec())?)
            }
            crate::doc_crypto::EnvelopeMode::Folder => {
                let fid = info.folder_id.as_deref().ok_or_else(|| crate::doc_crypto::CryptoError::MalformedEnvelope("missing folder_id".into()))?;
                let fmk = self.keys.with(|c| c.get(&crate::doc_crypto::KeyScope::Folder(fid.to_string())).copied())
                    .ok_or_else(|| crate::doc_crypto::CryptoError::Locked(fid.to_string()))?;
                let fmk = crate::doc_crypto::Zeroizing::new(fmk);
                let expected = self.enclosing_vault(id).and_then(|(vdir, _)| {
                    p.strip_prefix(&vdir).ok().map(|r| crate::doc_crypto::DocContext::new(&info.doc_id, crate::doc_crypto::normalize_rel(&r.to_string_lossy()), &info.orig_ext))
                });
                let plain = match crate::doc_crypto::decrypt_folder_doc_bytes(&bytes, fid, &fmk, expected.as_ref()) {
                    Ok(plain) => plain,
                    Err(crate::doc_crypto::CryptoError::ContextMismatch { .. })
                        if expected.as_ref().is_some_and(|ctx| crate::doc_crypto::is_sync_conflict_rel(&info.rel, &ctx.rel_path)) =>
                    {
                        let stored_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &info.rel, &info.orig_ext);
                        crate::doc_crypto::decrypt_folder_doc_bytes(&bytes, fid, &fmk, Some(&stored_ctx))?
                    }
                    Err(e) => return Err(e.into()),
                };
                Ok(String::from_utf8(plain.to_vec())?)
            }
        }
    }

    fn read_page_text(p: &Path) -> Result<String> {
        anyhow::ensure!(!crate::vfs::is_dataless(p), NOT_DOWNLOADED);
        match crate::vfs::read_to_string(p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && layout::placeholder(p).is_some_and(|ph| ph.fs_exists()) => {
                if let Some(ph) = layout::placeholder(p) { layout::download(&ph); }
                anyhow::bail!(NOT_DOWNLOADED)
            }
            r => Ok(r?),
        }
    }

    pub fn cloud_only(&self, id: &str) -> Option<PathBuf> {
        let p = self.path(id);
        (self.index.contains_key(id) && crate::vfs::is_dataless(&p)).then_some(p)
    }

    pub fn load(&self, id: &str) -> Result<Document> {
        self.parse_doc(id, &self.read_doc_text(id)?)
    }

    pub fn load_for_edit(&self, id: &str, shared: bool) -> Result<Document> {
        self.load_for_edit_with_gaps(id, shared).map(|(doc, _)| doc)
    }

    pub fn load_for_edit_with_gaps(&self, id: &str, shared: bool) -> Result<(Document, Vec<usize>)> {
        let xml = self.read_doc_text(id)?;
        let (doc, gaps) = self.parse_doc_with_gaps(id, &xml)?;
        if !shared { self.loaded.borrow_mut().insert(id.to_string(), xml); self.written.borrow_mut().remove(id); }
        Ok((doc, gaps))
    }

    pub fn refresh_external(&self, id: &str) -> Result<Option<Document>> {
        let kind = self.kind(id);
        if kind == DocKind::Table { return Ok(None) }
        if self.saving(id) { return Ok(None) }
        let disk = self.read_doc_text(id)?;
        if self.loaded.borrow().get(id).is_none_or(|base| base == &disk) { return Ok(None) }
        anyhow::ensure!(kind != DocKind::Board || !disk.trim().is_empty(), "画板文件是空的，可能正在写入");
        anyhow::ensure!(self.is_markdown(id) || !disk.trim().is_empty(), "文档文件是空的，可能正在写入");
        let doc = self.parse_doc(id, &disk)?;
        let taken = self.written.borrow_mut().insert(id.into(), false) == Some(false);
        if let Some(base) = self.loaded.borrow_mut().insert(id.into(), disk) { self.keep_version(id, &base, !taken); }
        Ok(Some(doc))
    }

    pub fn follow_saved(&self, id: &str) {
        if !self.loaded.borrow().contains_key(id) { return }
        if let Ok(t) = self.read_doc_text(id) { self.loaded.borrow_mut().insert(id.to_string(), t); self.written.borrow_mut().remove(id); }
    }

    pub fn forget_loaded(&self, id: &str) {
        let base = self.loaded.borrow_mut().remove(id);
        if self.written.borrow_mut().remove(id) == Some(true) && let Some(t) = base { self.keep_version(id, &t, true); }
    }

    pub(crate) fn keep_version(&self, id: &str, previous: &str, force: bool) {
        if self.index.get(id).is_none_or(Meta::local) || self.kind(id) == DocKind::Table || self.is_read_only_file(id) || self.is_encrypted(id) || self.enclosing_vault(id).is_some() { return }
        let s = self.settings();
        if !s.keeps_history() { return }
        let ext = if self.is_markdown(id) { "md" } else { "xml" };
        let base = self.history_base();
        if self.recording() { return self.record_previous(id, previous.as_bytes(), force) }
        let _ = crate::versions::snapshot_bytes(&base, id, ext, previous.as_bytes(), crate::time::now_ms(), s.history_retention_days(), force);
    }

    pub fn keep_unsaved(&self, id: &str, doc: &Document) {
        let disk = crate::vfs::read_to_string(self.path(id)).ok();
        let text = self.serialize_doc(id, doc, disk.as_deref());
        if disk.as_deref() != Some(text.as_str()) { self.keep_version(id, &text, true); }
    }

    pub fn save(&mut self, id: &str, doc: &Document) -> Result<Meta> {
        let _lock = self.begin_write()?;
        self.save_now(id, doc)
    }

    pub fn follow_moved_links(&self, id: &str) -> Option<HashMap<String, String>> {
        if self.kind(id) != DocKind::Doc { return None }
        let before = self.loaded.borrow().get(id)?.clone();
        let disk = self.read_doc_text(id).ok().filter(|d| *d != before)?;
        let (mut was, mut now) = (self.parse_doc(id, &before).ok()?, self.parse_doc(id, &disk).ok()?);
        let (a, b) = (was.links(), now.links());
        if a.len() != b.len() { return None; }
        let mut map: HashMap<String, String> = HashMap::new();
        for (x, y) in a.into_iter().zip(b) {
            if map.entry(x).or_insert_with(|| y.clone()) != &y { return None; }
        }
        map.retain(|x, y| x != y);
        was.map_links(&mut |h| map.get(h).cloned());
        for d in [&mut was, &mut now] {
            layout::each_inline(d, &mut |i| if let Some(l) = i.doc_link().cloned() { *i = docxml::to_inline(crate::model::InlineKind::DocLink(crate::model::InlineDocLink { id: String::new(), title: l.title })); });
        }
        if docxml::serialize(&was) != docxml::serialize(&now) { return None; }
        self.loaded.borrow_mut().insert(id.to_string(), disk);
        Some(map)
    }

    pub fn save_editor(&mut self, id: &str, doc: &Document) -> Result<Meta> { self.save_editor_since(id, doc, None) }

    pub fn save_editor_since(&mut self, id: &str, doc: &Document, since: Option<web_time::SystemTime>) -> Result<Meta> {
        let _ = since;
        let _lock = self.begin_write()?;
        if let Some(meta) = self.merge_outside(id, doc)? { return Ok(meta) }
        if !self.is_markdown(id) { return self.save_now(id, doc) }
        let disk = self.read_doc_text(id)?;
        self.write_doc_against(id, doc, Some(disk), true)
    }

    fn merge_outside(&mut self, id: &str, doc: &Document) -> Result<Option<Meta>> {
        if self.kind(id) != DocKind::Doc || self.is_read_only_file(id) { return Ok(None) }
        let Some(base) = self.loaded.borrow().get(id).cloned() else { return Ok(None) };
        let disk = self.read_doc_text(id)?;
        if base == disk || self.serialize_doc(id, doc, Some(&disk)) == disk { return Ok(None) }
        let (Ok(b), Ok(t)) = (self.parse_doc(id, &base), self.parse_doc(id, &disk)) else { return Ok(None) };
        let (merged, regions) = match crate::merge::merge3(&b, doc, &t) {
            crate::merge::Merge::Clean(d) => (d, vec![]),
            crate::merge::Merge::Conflicts { merged, regions } => (merged, regions),
        };
        self.keep_version(id, &base, true);
        self.loaded.borrow_mut().insert(id.to_string(), disk.clone());
        self.written.borrow_mut().insert(id.to_string(), false);
        let by = self.outside_author(id);
        let encrypted = self.is_encrypted(id) || self.enclosing_vault(id).is_some();
        let regions = if !regions.is_empty() && by == "另一个程序" {
            if !encrypted { self.record_previous(id, disk.as_bytes(), true); }
            vec![]
        } else {
            regions
        };
        let meta = self.write_doc_against(id, &merged, Some(disk.clone()), false)?;
        #[cfg(not(target_family = "wasm"))]
        if !regions.is_empty() && !encrypted {
            let rel = self.index.get(id).map(|m| m.rel.clone()).unwrap_or_default();
            let written = crate::vfs::read(self.path(id)).unwrap_or_default();
            let mut c = crate::remote::cloud::conflict::from_found(&rel, &written, disk.as_bytes(), &regions, &by, crate::time::now_ms());
            c.outside = true;
            if let Err(e) = crate::remote::cloud::conflict::save(&local_data_dir(), &self.key, &c) { self.warnings.push(format!("冲突记录 {rel}：{e}")); }
        }
        self.outside.borrow_mut().insert(id.to_string(), OutsideMerge { doc: merged, conflicts: regions.len(), by });
        Ok(Some(meta))
    }

    fn outside_author(&self, id: &str) -> String {
        #[cfg(not(target_family = "wasm"))]
        if let Some(rel) = self.index.get(id).map(|m| m.rel.clone()) && let Some(who) = crate::writers::last_writer(&self.library_id(), &rel) { return who }
        let _ = id;
        "另一个程序".into()
    }

    pub fn take_outside_merge(&self, id: &str) -> Option<OutsideMerge> { self.outside.borrow_mut().remove(id) }

    pub fn save_editor_naming_later(&mut self, id: &str, doc: &Document) -> Result<(Meta, bool)> { self.save_editor_naming_later_since(id, doc, None) }

    pub fn save_editor_naming_later_since(&mut self, id: &str, doc: &Document, since: Option<web_time::SystemTime>) -> Result<(Meta, bool)> {
        self.name_later.set(Some(false));
        let r = self.save_editor_since(id, doc, since);
        let due = self.name_later.take().unwrap_or(false);
        r.map(|m| (m, due))
    }

    pub fn follow_name(&mut self, id: &str, title: &str) -> Result<()> {
        let _lock = self.begin_write()?;
        anyhow::ensure!(self.index.contains_key(id), "文档不存在");
        self.ensure_unlocked(id)?;
        self.ensure_crypto_subtree_unlocked(id)?;
        let title = if self.named_by_file(id) { title.trim().to_string() } else { self.load(id)?.title.text.trim().to_string() };
        if title.is_empty() { return Ok(()); }
        self.follow_title(id, &title, true)
    }

    fn title_moves(&self, id: &str, title: &str, renamed: bool) -> bool {
        let Some(m) = self.index.get(id).filter(|m| m.path.is_none() && !self.flat) else { return false };
        let base = file_name_for(title);
        let moves = |stem: &str| if layout::name_fits(stem, &base) { renamed && stem != base } else { true };
        let stem = stem_of(base_name(&m.rel));
        match self.folder_of_note(id) {
            Some(f) => moves(base_name(&self.index[&f].rel)) || !layout::name_fits(stem, &base),
            None => moves(stem),
        }
    }

    fn save_now(&mut self, id: &str, doc: &Document) -> Result<Meta> { self.save_in(id, doc, None) }

    fn save_in(&mut self, id: &str, doc: &Document, parent: Option<&str>) -> Result<Meta> {
        let new = !self.index.contains_key(id);
        if new {
            self.ensure_open_folder(parent)?;
            let t = now();
            let dir = self.folder_rel(parent);
            let rel = if self.flat { String::new() } else { join_rel(&dir, &self.free_name(&dir, &file_name_for(&doc.title.text), Some("xml"), None)) };
            self.index.insert(id.to_string(), Meta { created: t, modified: t, rel, ..Default::default() });
            if !dir.is_empty() { derive_tree(&mut self.index); }
        } else {
            self.ensure_unlocked(id)?;
        }
        let r = self.write_doc(id, doc);
        if r.is_err() && new { self.index.remove(id); }
        r
    }

    fn write_doc(&mut self, id: &str, doc: &Document) -> Result<Meta> {
        self.ensure_unlocked(id)?;
        if self.kind(id) == DocKind::Table {
            let title = doc.title.text.trim().to_string();
            if !title.is_empty() && title != self.markdown_title(id) && let Err(e) = self.follow_title(id, &title, true) { self.warnings.push(format!("未能按标题重命名文件：{e}")); }
            let t = now();
            let m = self.index.get_mut(id).ok_or_else(|| anyhow::anyhow!("文档不存在"))?;
            m.modified = t;
            let m = m.clone();
            self.save_index()?;
            return Ok(m);
        }
        let disk = if self.path(id).fs_exists() {
            match self.read_doc_text(id) {
                Ok(t) => Some(t),
                Err(e) if e.downcast_ref::<crate::doc_crypto::CryptoError>().is_some() => return Err(e),
                Err(_) => None,
            }
        } else {
            None
        };
        self.write_doc_against(id, doc, disk, false)
    }

    fn wrote_last(&self, id: &str, disk: &str) -> bool {
        self.written.borrow().get(id) == Some(&true) && self.loaded.borrow().get(id).is_some_and(|l| l == disk)
    }

    fn write_doc_against(&mut self, id: &str, doc: &Document, disk: Option<String>, overwrite: bool) -> Result<Meta> {
        self.ensure_unlocked(id)?;
        anyhow::ensure!(!self.is_read_only_file(id), "{}只能阅读，不能修改", if self.is_html(id) { "HTML 文件" } else { "这个文件" });
        let refreshed;
        let doc = if doc.comments.is_empty() { doc } else { let mut d = doc.clone(); crate::comments::refresh_quotes(&mut d); refreshed = d; &refreshed };
        let encrypted = self.is_encrypted(id) || self.enclosing_vault(id).is_some();
        if self.is_markdown(id) && !encrypted && let Err(e) = self.write_comments(id, doc) { self.warnings.push(format!("保存评论失败：{e}")); }
        let (xml, copies) = self.serialize_with_copies(id, doc, disk.as_deref());
        if !overwrite && let Some(previous) = self.loaded.borrow().get(id) {
            let disk = disk.as_deref().ok_or_else(|| anyhow::anyhow!("文档文件已不在原处，可能已被移动或删除"))?;
            let message = if self.index.get(id).is_some_and(Meta::local) { "文件已在别处被修改，未覆盖磁盘内容。请另存副本或重新打开文件" } else { "文档已被另一个实例修改，未覆盖磁盘内容。请另存副本或重新载入磁盘版本" };
            anyhow::ensure!(disk == previous || disk == xml, "{message}");
        }
        let same = self.is_markdown(id) && disk.as_deref().is_some_and(|d| d == xml || (!self.wrote_last(id, d) && match self.reads_as(id, d) {
            Some(t) => *t == xml,
            None => self.parse_doc(id, d).is_ok_and(|was| self.serialize_doc(id, &was, Some(d)) == xml),
        }));
        let table_refs_only = !self.is_markdown(id) && disk.as_deref().is_some_and(|d| d != xml && d.contains("<datatable")
            && docxml::parse(d).is_ok_and(|mut was| self.update_table_refs(&mut was) && docxml::serialize(&was) == xml));
        if !same {
            if let Some(base) = self.base(id).or_else(|| (!copies.is_empty()).then(|| self.path(id).parent().map(Path::to_path_buf)).flatten()) {
                for (src, rel) in &copies {
                    let to = crate::paths::resolve(rel, &base);
                    if !to.fs_exists() {
                        if let Some(dir) = to.parent() { crate::vfs::create_dir_all(dir)?; }
                        crate::vfs::copy(src, &to)?;
                    }
                    self.copied.borrow_mut().entry(id.to_string()).or_default().insert(src.clone(), rel.clone());
                }
            }
            self.write_doc_bytes(id, xml.as_bytes())?;
            if let Some(previous) = disk.as_deref()
                && previous != xml.as_str()
                && !table_refs_only
                && !self.is_encrypted(id)
                && self.enclosing_vault(id).is_none()
                && !self.index.get(id).is_some_and(Meta::local)
                && let s = self.settings() && s.keeps_history()
            {
                let ext = if self.is_markdown(id) { "md" } else { "xml" };
                let retention_days = s.history_retention_days();
                let ours = self.written.borrow().get(id) == Some(&true) && self.loaded.borrow().get(id).is_some_and(|l| l == previous);
                if self.recording() { if ours { crate::objects::keep(&self.top_dir, previous.as_bytes()) } else { self.record_previous(id, previous.as_bytes(), true) } }
                else if let Err(e) = crate::versions::snapshot(&self.history_base(), id, ext, previous, crate::time::now_ms(), retention_days, !ours) {
                    self.warnings.push(format!("保存版本历史失败：{e}"));
                }
            }
        }
        let title = doc.title.text.trim().to_string();
        let named = self.named_by_file(id);
        let changed = if named { title != self.markdown_title(id) } else { true };
        let renamed = named || self.parsed.get(id).is_some_and(|p| p.2.title != title);
        if changed && !(named && title.is_empty()) {
            if self.name_later.get().is_some() && self.title_moves(id, &title, renamed) { self.name_later.set(Some(true)); }
            else if let Err(e) = self.follow_title(id, &title, renamed) { self.warnings.push(format!("未能按标题重命名文件：{e}")); }
        }
        let t = now();
        let widths = self.is_markdown(id).then(|| MarkdownMeta::of(&doc.blocks));
        let m = self.index.get_mut(id).ok_or_else(|| anyhow::anyhow!("文档不存在"))?;
        m.modified = t;
        if let Some(w) = widths { w.put(m) }
        let m = m.clone();
        self.save_index()?;
        if !same { self.parsed.remove(id); self.note_file(id); self.reads_as_gone(id); }
        let had_disk = disk.is_some();
        self.loaded.borrow_mut().insert(id.to_string(), if same { disk.unwrap_or(xml) } else { xml });
        if same { self.written.borrow_mut().remove(id); }
        else if !table_refs_only && had_disk { self.written.borrow_mut().insert(id.to_string(), true); }
        Ok(m)
    }

    pub fn create(&mut self) -> Result<(String, Document)> {
        let doc = Document::default();
        let id = self.create_from(&doc)?;
        Ok((id, doc))
    }

    pub fn create_from(&mut self, doc: &Document) -> Result<String> { self.create_from_in(doc, None) }

    pub fn create_from_in(&mut self, doc: &Document, parent: Option<&str>) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        self.ensure_open_folder(parent)?;
        self.ensure_vault_unlocked_for_parent(parent)?;
        self.save_in(&id, doc, parent)?;
        self.record_file_change(&id, None);
        drop(lock);
        self.place_new(&id, parent)?;
        Ok(id)
    }

    pub fn create_markdown(&mut self, doc: &Document, front: &str) -> Result<String> { self.create_markdown_in(doc, front, None) }

    pub fn create_markdown_in(&mut self, doc: &Document, front: &str, parent: Option<&str>) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        self.ensure_open_folder(parent)?;
        self.ensure_vault_unlocked_for_parent(parent)?;
        let t = now();
        if self.flat {
            self.require_markdown_format()?;
            self.index.insert(id.clone(), Meta { created: t, modified: t, markdown: true, name: Some(doc.title.text.trim().to_string()), ..Default::default() });
        } else {
            let dir = self.folder_rel(parent);
            let rel = join_rel(&dir, &self.free_name(&dir, &file_name_for(&doc.title.text), Some("md"), None));
            self.index.insert(id.clone(), Meta { created: t, modified: t, rel, ..Default::default() });
            derive_tree(&mut self.index);
        }
        let file = self.path(&id);
        let front = match doc.props.as_deref().filter(|y| !crate::props::is_empty(y)) { Some(yaml) => crate::markdown::framed_front(yaml, front), None => front.to_string() };
        let text = format!("{front}{}", crate::markdown::write_file_with(doc, "", &crate::markdown::Options { library_dir: Some(&self.top_dir), dir: file.parent(), ..Default::default() }).text);
        if let Err(e) = self.write_doc_bytes(&id, text.as_bytes()).and_then(|_| self.save_index()) { self.index.remove(&id); return Err(e); }
        self.record_file_change(&id, None);
        drop(lock);
        self.place_new(&id, parent)?;
        Ok(id)
    }

    pub fn create_board_in(&mut self, title: &str, board: &crate::whiteboard::Board, parent: Option<&str>) -> Result<String> {
        anyhow::ensure!(!self.flat, "旧格式的文档库不能新建画板");
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        self.ensure_open_folder(parent)?;
        self.ensure_vault_unlocked_for_parent(parent)?;
        let t = now();
        let dir = self.folder_rel(parent);
        let rel = join_rel(&dir, &self.free_name(&dir, &file_name_for(title), Some(DocKind::Board.ext(false)), None));
        self.index.insert(id.clone(), Meta { created: t, modified: t, opened: t, rel, ..Default::default() });
        derive_tree(&mut self.index);
        let text = board.file_json();
        if let Err(e) = self.write_doc_bytes(&id, text.as_bytes()).and_then(|_| self.save_index()) { self.index.remove(&id); return Err(e); }
        self.record_file_change(&id, None);
        drop(lock);
        self.place_new(&id, parent)?;
        Ok(id)
    }

    pub fn create_table_in(&mut self, title: &str, base: &crate::table::Base, parent: Option<&str>) -> Result<String> {
        anyhow::ensure!(!self.flat, "旧格式的文档库不能新建数据库");
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        self.ensure_open_folder(parent)?;
        self.ensure_vault_unlocked_for_parent(parent)?;
        let t = now();
        let dir = self.folder_rel(parent);
        let rel = join_rel(&dir, &self.free_name(&dir, &file_name_for(title), Some(DocKind::Table.ext(false)), None));
        self.index.insert(id.clone(), Meta { created: t, modified: t, opened: t, rel, ..Default::default() });
        derive_tree(&mut self.index);
        if let Err(e) = crate::table::sqlite::create(&self.path(&id), base).and_then(|_| self.save_index()) { self.index.remove(&id); return Err(e); }
        drop(lock);
        self.place_new(&id, parent)?;
        Ok(id)
    }

    pub(super) fn copy_table_in(&mut self, src: &str, title: &str, parent: Option<&str>) -> Result<String> {
        anyhow::ensure!(!self.flat && self.kind(src) == DocKind::Table, "不是数据库");
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        self.ensure_open_folder(parent)?;
        self.ensure_vault_unlocked_for_parent(parent)?;
        let t = now();
        let dir = self.folder_rel(parent);
        let rel = join_rel(&dir, &self.free_name(&dir, &file_name_for(title), Some(DocKind::Table.ext(false)), None));
        let from = self.path(src);
        self.index.insert(id.clone(), Meta { created: t, modified: t, opened: t, rel, ..Default::default() });
        derive_tree(&mut self.index);
        if let Err(e) = crate::vfs::copy(&from, self.path(&id)).map_err(anyhow::Error::from).and_then(|_| self.save_index()) { self.index.remove(&id); return Err(e); }
        self.record_file_change(&id, None);
        drop(lock);
        self.place_new(&id, parent)?;
        Ok(id)
    }

    pub fn copy_table_version(&mut self, src: &str, name: &str, title: &str) -> Result<String> {
        anyhow::ensure!(!self.flat && self.kind(src) == DocKind::Table, "不是数据库");
        let bytes = crate::versions::read_bytes(&self.history_base(), src, name, false)?;
        let parent = self.index.get(src).and_then(|m| m.parent.clone());
        let id = uuid::Uuid::new_v4().to_string();
        let lock = self.begin_write()?;
        self.ensure_open_folder(parent.as_deref())?;
        self.ensure_vault_unlocked_for_parent(parent.as_deref())?;
        let t = now();
        let dir = self.folder_rel(parent.as_deref());
        let rel = join_rel(&dir, &self.free_name(&dir, &file_name_for(title), Some(DocKind::Table.ext(false)), None));
        self.index.insert(id.clone(), Meta { created: t, modified: t, opened: t, rel, ..Default::default() });
        derive_tree(&mut self.index);
        if let Err(e) = write_atomic(&self.path(&id), &bytes).and_then(|_| self.save_index()) { self.index.remove(&id); return Err(e); }
        drop(lock);
        self.place_new(&id, parent.as_deref())?;
        Ok(id)
    }

    fn folder_rel(&self, parent: Option<&str>) -> String {
        if self.flat { return String::new(); }
        parent.and_then(|p| self.index.get(p)).map(|m| m.rel.clone()).unwrap_or_default()
    }

    fn place_new(&mut self, id: &str, parent: Option<&str>) -> Result<()> {
        if parent.is_some() { self.move_in_tree_with(id, parent, None, self.place_by_hand)?; }
        Ok(())
    }

    pub fn front_matter_of(&self, id: &str) -> String {
        if !self.is_markdown(id) { return String::new(); }
        let text = self.read_doc_text(id).unwrap_or_default();
        crate::markdown::front_matter(text.trim_start_matches('\u{feff}')).0.to_string()
    }

    pub fn rewrite_text(&mut self, id: &str, edit: impl FnOnce(&str) -> Option<String>) -> Result<bool> {
        if self.index.get(id).is_none_or(|m| m.folder.is_some()) { anyhow::bail!("no page {id}") }
        self.ensure_unlocked(id)?;
        let text = self.read_doc_text(id)?;
        let Some(out) = edit(&text).filter(|o| *o != text) else { return Ok(false) };
        self.keep_version(id, &text, true);
        self.write_doc_bytes(id, out.as_bytes())?;
        self.parsed.remove(id);
        Ok(true)
    }

    pub fn local_path(&self, id: &str) -> Option<PathBuf> { self.index.get(id)?.path.as_ref().map(PathBuf::from) }

    pub fn open_local(&mut self, path: &std::path::Path) -> Result<String> {
        let path = crate::top_folders::plain(path.fs_canonicalize()?);
        anyhow::ensure!(path.fs_is_file(), "文件不存在");
        let _lock = self.begin_write()?;
        if let Some(rel) = self.top_dir.fs_canonicalize().ok().map(crate::top_folders::plain).and_then(|r| path.strip_prefix(r).ok().map(|p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")))
            && let Some((id, _)) = self.index.iter().find(|(_, m)| !m.local() && m.rel == rel) {
            let id = id.clone();
            self.index.get_mut(&id).unwrap().opened = now();
            self.save_local(&self.local_state())?;
            return Ok(id);
        }
        let key = path.to_string_lossy().into_owned();
        let t = now();
        if let Some((id, m)) = self.index.iter_mut().find(|(_, m)| m.path.as_deref() == Some(key.as_str())) {
            m.opened = t;
            let id = id.clone();
            self.save_index()?;
            return Ok(id);
        }
        if self.flat { self.require_markdown_format()?; }
        let id = uuid::Uuid::new_v4().to_string();
        let (made, changed) = crate::vfs::file_times(&path).unwrap_or((t, t));
        self.index.insert(id.clone(), Meta { created: made, modified: changed, opened: t, markdown: true, path: Some(key), ..Default::default() });
        if let Err(e) = self.save_index() { self.index.remove(&id); return Err(e); }
        Ok(id)
    }

    pub fn remove_local_entry(&mut self, id: &str) -> bool {
        if !self.index.get(id).is_some_and(|m| m.local()) {
            return false;
        }
        let _lock = self.begin_write();
        self.index.remove(id);
        self.parsed.remove(id);
        self.loaded.borrow_mut().remove(id);
        self.reads_as_gone(id);
        self.written.borrow_mut().remove(id);
        self.outside.borrow_mut().remove(id);
        let _ = self.save_index();
        true
    }

    pub fn size_of(&self, id: &str, doc: &Document) -> u64 {
        let mut n = crate::vfs::metadata(self.path(id)).map(|m| m.len()).unwrap_or(0);
        for src in doc.asset_sources() {
            if let Some(p) = image_path_in(&self.top_dir, &src) {
                n += crate::vfs::metadata(p).map(|m| m.len()).unwrap_or(0);
            }
        }
        n
    }

    pub fn delete(&mut self, id: &str, root: Option<&str>) -> Result<()> {
        let before = self.warnings.len();
        let (_, r) = self.delete_many(&[(id.to_string(), root.map(str::to_string))]);
        if r.is_ok() && self.warnings.len() > before { return Err(anyhow::anyhow!(self.warnings.remove(before))); }
        r
    }

    pub fn delete_many(&mut self, list: &[(String, Option<String>)]) -> (Vec<String>, Result<()>) {
        let _lock = match self.begin_write() { Ok(l) => l, Err(e) => return (vec![], Err(e)) };
        for (id, _) in list {
            if self.index.get(id).is_some_and(|m| !m.local()) {
                if let Err(e) = self.ensure_can_delete(id) {
                    return (vec![], Err(e));
                }
                if let Err(e) = self.ensure_crypto_subtree_unlocked(id) {
                    return (vec![], Err(e));
                }
            }
        }
        let mut items: Vec<(String, Option<String>)> = vec![];
        let mut gone: Vec<String> = vec![];
        let mut forgot = false;
        for (id, root) in list {
            if root.as_ref().is_some_and(|r| list.iter().any(|(k, _)| k == r) && !gone.contains(r)) { continue; }
            if items.iter().any(|(k, _)| k == id) || (!self.index.contains_key(id) && self.trash.contains_key(id)) { gone.push(id.clone()); continue; }
            if self.index.get(id).is_some_and(Meta::local) {
                self.index.remove(id);
                self.loaded.borrow_mut().remove(id);
                forgot = true;
                gone.push(id.clone());
                continue;
            }
            if !self.index.contains_key(id) { self.warnings.push("文档或文件夹不存在".into()); continue; }
            let ride = root.clone().unwrap_or_else(|| id.clone());
            let mut group = vec![];
            if self.index[id].folder.is_some() && !self.flat {
                let prefix = format!("{}/", self.index[id].rel);
                let mut inside: Vec<(String, usize, bool)> = self.index.iter().filter(|(_, m)| !m.local() && m.rel.starts_with(&prefix))
                    .map(|(k, m)| (k.clone(), m.rel.matches('/').count(), m.folder.is_some())).collect();
                inside.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)).then(a.0.cmp(&b.0)));
                group.extend(inside.into_iter().map(|(k, _, _)| (k, Some(ride.clone()))).filter(|(k, _)| !items.iter().any(|(x, _)| x == k)));
            }
            group.push((id.clone(), root.clone()));
            match group.iter().find(|(k, _)| self.trash_path(k).fs_try_exists().unwrap_or(true)) {
                Some((k, _)) => self.warnings.push(format!("回收站已存在同名文档，未覆盖：{k}")),
                None => { items.extend(group); gone.push(id.clone()); }
            }
        }
        let r = if items.is_empty() { Ok(()) } else { self.trash_many(&items, true) };
        if r.is_err() { gone.retain(|id| !self.index.contains_key(id)); }
        if forgot && (items.is_empty() || r.is_err()) && let Err(e) = self.save_index() { return (gone, Err(e)); }
        (gone, r)
    }

    fn trash_one(&mut self, id: &str, root: Option<String>) -> Result<()> { self.trash_many(&[(id.to_string(), root)], false) }

    fn trash_many(&mut self, items: &[(String, Option<String>)], record: bool) -> Result<()> {
        let mut trash = self.trash.clone();
        let mut targets = vec![];
        for (id, root) in items {
            anyhow::ensure!(safe_entry_id(id), BAD_ID);
            let target = self.trash_path(id);
            anyhow::ensure!(!target.fs_try_exists()? && !targets.contains(&target), "回收站已存在同名文档，未覆盖：{id}");
            let meta = self.index.get(id).cloned().unwrap_or_default();
            trash.insert(id.clone(), Trashed { meta, deleted: now(), root: root.clone() });
            targets.push(target);
        }
        crate::vfs::create_dir_all(self.trash_dir())?;
        let left: Vec<String> = items.iter().filter_map(|(id, _)| self.index.get(id)?.parent.clone()).collect();
        self.write_trash(&trash)?;
        self.trash = trash;
        let mut failed = None;
        for (n, ((id, _), target)) in items.iter().zip(&targets).enumerate() {
            let before = if record { self.file_state(id) } else { None };
            let from = self.path(id);
            let folder = self.index.get(id).is_some_and(|m| m.folder.is_some());
            if (!folder || from.fs_is_dir()) && let Err(e) = crate::vfs::rename(&from, target) { failed = Some((n, e)); break; }
            if !folder { crate::versions::move_to_trash(&self.history_base(), id); }
            self.index.remove(id);
            self.loaded.borrow_mut().remove(id);
            if record { self.record_file_change(id, before); }
        }
        if let Some((n, _)) = &failed {
            for (id, _) in &items[*n..] { self.trash.remove(id); }
            let _ = self.save_trash();
        }
        self.keep_emptied(left);
        if (failed.is_none() || failed.as_ref().is_some_and(|(n, _)| *n > 0)) && let Err(e) = self.save_index() {
            self.warnings.push(format!("文档已移入回收站，文档索引清理失败：{e}"));
        }
        match failed { Some((_, e)) => Err(e.into()), None => Ok(()) }
    }

    pub fn trash_dir(&self) -> PathBuf {
        let d = self.internal().join("trash");
        let _ = crate::vfs::create_dir_all(&d);
        d
    }

    fn trash_path(&self, id: &str) -> PathBuf {
        let meta = self.trash.get(id).map(|t| &t.meta).or_else(|| self.index.get(id));
        let dir = self.internal().join("trash");
        match meta {
            Some(m) if m.folder.is_some() => dir.join(id),
            m => dir.join(format!("{id}.{}", m.map_or("xml", ext_of))),
        }
    }

    fn save_trash(&self) -> Result<()> { self.write_trash(&self.trash) }

    fn write_trash(&self, trash: &HashMap<String, Trashed>) -> Result<()> {
        crate::vfs::create_dir_all(self.trash_dir())?;
        if !self.v6 { return save_json(&self.trash_index_file(), trash) }
        let purging = std::mem::take(&mut *self.purging.borrow_mut());
        let seen = self.seen_trash.borrow().clone();
        let mut changes = vec![];
        for (id, t) in trash {
            let v = meta::trashed_value(t);
            if seen.get(id) != Some(&v) { changes.push((id.clone(), "trashed".to_string(), v)); }
        }
        for id in seen.keys().filter(|id| !trash.contains_key(*id)) {
            changes.push(if purging.contains(id) { (id.clone(), "purged".to_string(), serde_json::Value::from(now())) } else { (id.clone(), "trashed".to_string(), serde_json::Value::Null) });
        }
        if changes.is_empty() { return Ok(()) }
        changes.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        meta::commit_over(&self.top_dir, &self.me, &self.clock, &mut self.merged.borrow_mut(), changes, &mut vec![])?;
        *self.seen_trash.borrow_mut() = trash.iter().map(|(id, t)| (id.clone(), meta::trashed_value(t))).collect();
        Ok(())
    }

    fn trash_group(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        out.extend(self.trash.iter().filter(|(k, t)| t.root.as_deref() == Some(id) && k.as_str() != id).map(|(k, _)| k.clone()));
        out
    }

    pub fn list_trash(&mut self) -> Vec<TrashEntry> {
        let _lock = match self.begin_write() {
            Ok(lock) => Some(lock),
            Err(e) => { self.warnings.push(format!("无法锁定文档库：{e}")); None }
        };
        let dir = self.internal().join("trash");
        let _ = crate::vfs::create_dir_all(&dir);
        let mut dirty = false;
        let mut on_disk = HashSet::new();
        let listed = crate::vfs::read_dir(&dir);
        let mut readable = listed.is_ok();
        if let Ok(rd) = listed {
            for entry in rd {
                let e = match entry {
                    Ok(e) => e,
                    Err(e) => {
                        readable = false;
                        self.warnings.push(format!("回收站目录读取不完整：{e}"));
                        continue;
                    }
                };
                let p = e.path();
                if p.fs_is_dir() {
                    if let Some(id) = p.file_name().and_then(|s| s.to_str()) { on_disk.insert(id.to_string()); }
                    continue;
                }
                let Some((kind, markdown)) = p.file_name().and_then(|s| s.to_str()).and_then(DocKind::of_name) else { continue };
                let Some(id) = p.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
                if !safe_entry_id(&id) { continue; }
                if !self.trash.contains_key(&id) && !self.v6 {
                    let t = e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or_else(now);
                    let meta = Meta { created: t, modified: t, markdown, kind, name: (markdown || !kind.is_doc()).then(|| "未命名".into()), ..Default::default() };
                    self.trash.insert(id.clone(), Trashed { meta, deleted: now(), root: None });
                    dirty = true;
                }
                on_disk.insert(id);
            }
        }
        if readable && !self.v6 {
            let before = self.trash.len();
            self.trash.retain(|id, t| t.meta.folder.is_some() || on_disk.contains(id));
            dirty |= self.trash.len() != before;
        }
        let cutoff = now().saturating_sub(self.settings().trash_days() * 86_400);
        let expired: Vec<String> = self.trash.iter().filter(|(_, t)| t.deleted <= cutoff).map(|(k, _)| k.clone()).collect();
        for id in expired.into_iter().filter(|_| _lock.is_some()) {
            let p = self.trash_path(&id);
            let r = if p.fs_is_dir() { crate::vfs::remove_dir_all(&p) } else { crate::vfs::remove_file(&p) };
            match r {
                Ok(()) => { self.trash.remove(&id); self.purging.borrow_mut().insert(id.clone()); dirty = true; crate::versions::purge(&self.history_base(), &id); }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => { self.trash.remove(&id); self.purging.borrow_mut().insert(id.clone()); dirty = true; crate::versions::purge(&self.history_base(), &id); }
                Err(e) => self.warnings.push(format!("无法清理过期回收站文档 {id}：{e}")),
            }
        }
        if dirty && _lock.is_some() && let Err(e) = self.save_trash() {
            self.warnings.push(format!("回收站索引保存失败：{e}"));
        }
        let mut out: Vec<TrashEntry> = self
            .trash
            .iter()
            .filter(|(_, t)| t.root.as_ref().is_none_or(|r| !self.trash.contains_key(r)))
            .filter(|(id, t)| !self.v6 || !readable || t.meta.folder.is_some() || on_disk.contains(*id))
            .map(|(id, t)| {
                let doc = if t.meta.named_by_file() || t.meta.folder.is_some() || crate::vfs::is_dataless(&self.trash_path(id)) { Document::default() } else { crate::vfs::read_to_string(self.trash_path(id)).ok().and_then(|x| docxml::parse(&x).ok()).unwrap_or_default() };
                TrashEntry {
                    id: id.clone(),
                    title: t.meta.folder.clone().or_else(|| t.meta.name.clone()).unwrap_or_else(|| {
                        if !doc.title.text.is_empty() {
                            doc.title.text.clone()
                        } else if !t.meta.rel.is_empty() {
                            layout::unnumbered(stem_of(base_name(&t.meta.rel))).to_string()
                        } else {
                            String::new()
                        }
                    }),
                    icon: doc.icon.clone(),
                    deleted: t.deleted,
                    parent: t.meta.parent.clone(),
                    meta: t.meta.clone(),
                }
            })
            .collect();
        out.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| a.id.cmp(&b.id)));
        out
    }

    pub fn restore(&mut self, id: &str) -> Result<bool> {
        let _lock = self.begin_write()?;
        if !self.trash.contains_key(id) {
            if self.index_has(id) {
                return Ok(false);
            }
            anyhow::bail!("回收站中没有这篇文档");
        }
        let mut group = self.trash_group(id);
        let depth = |k: &String| { let mut n = 0; let mut p = self.trash.get(k).and_then(|t| t.meta.parent.clone()); while let Some(q) = p.filter(|_| n < 64) { n += 1; p = self.trash.get(&q).and_then(|t| t.meta.parent.clone()); } n };
        group.sort_by_key(|k| (depth(k), k.clone()));
        let parent = self.trash.get(id).and_then(|t| t.meta.parent.clone());
        let moved = parent.as_ref().is_some_and(|p| !self.index_has(p));
        let top_parent = if moved { None } else { parent.as_deref() };
        self.ensure_open_folder(top_parent)?;
        self.ensure_vault_unlocked_for_parent(top_parent)?;
        for k in &group {
            let Some(t) = self.trash.get(k) else { continue };
            if t.meta.folder.is_none() {
                let src = self.trash_path(k);
                if crate::doc_crypto::is_encrypted_file(&src)
                    && let Ok(Some(info)) = crate::doc_crypto::inspect_file(&src)
                {
                    match info.mode {
                        crate::doc_crypto::EnvelopeMode::Standalone => {
                            let unlocked = self.keys.with(|c| {
                                c.is_unlocked(&crate::doc_crypto::KeyScope::Document(k.clone()))
                                    || c.is_unlocked(&crate::doc_crypto::KeyScope::Document(info.doc_id.clone()))
                            });
                            if !unlocked {
                                return Err(crate::doc_crypto::CryptoError::Locked(k.clone()).into());
                            }
                        }
                        crate::doc_crypto::EnvelopeMode::Folder => {
                            let unlocked = info.folder_id.as_ref().is_some_and(|fid| {
                                self.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Folder(fid.clone())))
                            });
                            if !unlocked {
                                return Err(crate::doc_crypto::CryptoError::Locked(k.clone()).into());
                            }
                        }
                    }
                }
            }
        }
        let mut restored_any = false;
        let mut err = None;
        for k in &group {
            let Some(t) = self.trash.get(k) else { continue };
            let parent = if k == id && moved { None } else { t.meta.parent.clone().filter(|p| self.index.get(p).is_some_and(|m| m.folder.is_some())) };
            match self.untrash(k, parent, None).with_context(|| format!("恢复文档 {k} 失败，已恢复的文档保留在文档库")) {
                Ok(()) => restored_any = true,
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        if restored_any && let Err(e) = self.save_trash() {
            self.warnings.push(format!("文档已恢复，回收站索引清理失败：{e}"));
        }
        if let Some(e) = err {
            return Err(e);
        }
        Ok(moved)
    }

    fn untrash(&mut self, id: &str, parent: Option<String>, place: Option<(u64, Option<u64>)>) -> Result<()> {
        let t = self.trash.get(id).cloned().ok_or_else(|| anyhow::anyhow!("恢复内容已不在回收站"))?;
        anyhow::ensure!(safe_entry_id(id), BAD_ID);
        let src = self.trash_path(id);
        if !src.fs_exists() && !src.fs_symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) && self.index.contains_key(id) {
            self.trash.remove(id);
            return Ok(());
        }
        let root = self.top_dir.fs_canonicalize()?;
        anyhow::ensure!(src.parent().unwrap().fs_canonicalize()?.starts_with(&root) && !src.fs_symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()), OUTSIDE);
        let outside = t.meta.path.is_some();
        if self.flat {
            let mut meta = t.meta.clone();
            meta.path = None;
            meta.parent = parent;
            if let Some((order, top_order)) = place { meta.order = order; meta.top_order = top_order; }
            let folder = meta.folder.is_some();
            if !folder {
                let docs = self.top_dir.join("docs");
                anyhow::ensure!(docs.fs_canonicalize()?.starts_with(&root), OUTSIDE);
                let to = docs.join(format!("{id}.{}", ext_of(&meta)));
                anyhow::ensure!(to.fs_symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound), "文档库已存在同名文档，未覆盖：{id}");
                crate::vfs::rename(&src, &to)?;
            }
            self.index.insert(id.to_string(), meta);
            self.trash.remove(id);
            if !folder { crate::versions::restore_from_trash(&self.history_base(), id); }
            self.save_index()?;
            self.record_file_change(id, None);
            if outside { self.warnings.push(FROM_OUTSIDE.into()); }
            return Ok(());
        }
        let dir = parent.as_ref().and_then(|p| self.index.get(p)).map(|m| m.rel.clone()).unwrap_or_default();
        let (dir, parent) = if self.abs(&dir).fs_is_dir() { (dir, parent) } else { (String::new(), None) };
        self.ensure_open_folder(parent.as_deref())?;
        self.ensure_vault_unlocked_for_parent(parent.as_deref())?;
        anyhow::ensure!(self.abs(&dir).fs_canonicalize()?.starts_with(&root), OUTSIDE);
        let encrypted_info = if t.meta.folder.is_none() && crate::doc_crypto::is_encrypted_file(&src) {
            crate::doc_crypto::inspect_file(&src)?
        } else {
            None
        };
        if let Some(info) = &encrypted_info {
            match info.mode {
                crate::doc_crypto::EnvelopeMode::Folder => {
                    let dst_vault = self.enclosing_vault_for_parent(parent.as_deref());
                    let matches_vault = dst_vault.as_ref().is_some_and(|(_, vfid)| info.folder_id.as_deref() == Some(vfid.as_str()));
                    if !matches_vault {
                        anyhow::bail!("加密文件夹中的文档只能恢复回原加密文件夹");
                    }
                }
                crate::doc_crypto::EnvelopeMode::Standalone => {
                    let unlocked = self.keys.with(|c| {
                        c.is_unlocked(&crate::doc_crypto::KeyScope::Document(id.to_string()))
                            || c.is_unlocked(&crate::doc_crypto::KeyScope::Document(info.doc_id.clone()))
                    });
                    if !unlocked {
                        return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
                    }
                }
            }
        }
        let mut meta = t.meta.clone();
        meta.path = None;
        let text = if meta.folder.is_none() && !meta.named_by_file() && encrypted_info.is_none() { crate::vfs::read_to_string(&src).ok() } else { None };
        let doc = text.as_deref().filter(|x| x.contains("type=\"doc\"")).and_then(|x| {
            let mut d = docxml::parse(x).ok()?;
            self.links_to_ids(parent_rel(&t.meta.rel), &mut d);
            Some(d)
        });
        let rel = if let Some(name) = &meta.folder {
            let rel = join_rel(&dir, &self.free_name(&dir, &file_name_for(name), None, None));
            if src.fs_is_dir() { crate::vfs::rename(&src, self.abs(&rel))?; } else { crate::vfs::create_dir_all(self.abs(&rel))?; }
            rel
        } else {
            let stem = stem_of(base_name(&t.meta.rel));
            let base = if !t.meta.rel.is_empty() { file_name_for(if meta.named_by_file() { stem } else { layout::unnumbered(stem) }) }
                else if meta.named_by_file() { file_name_for(meta.name.as_deref().unwrap_or("")) }
                else { file_name_for(&text.as_deref().and_then(|x| docxml::parse(x).ok()).map(|d| d.title.text).unwrap_or_default()) };
            let rel = join_rel(&dir, &self.free_name(&dir, &base, Some(ext_of(&meta)), None));
            crate::vfs::rename(&src, self.abs(&rel))?;
            rel
        };
        let restored_rel = rel.clone();
        meta.rel = rel;
        meta.parent = parent;
        if let Some((order, top_order)) = place { meta.order = order; meta.top_order = top_order; }
        self.index.insert(id.to_string(), meta);
        derive_tree(&mut self.index);
        if encrypted_info.is_some() && restored_rel != t.meta.rel {
            let mut was = HashMap::new();
            let mut now_map = HashMap::new();
            was.insert(id.to_string(), t.meta.rel.clone());
            now_map.insert(id.to_string(), restored_rel);
            self.rebind_moved_crypto(&was, &now_map)?;
        } else if encrypted_info.is_none() && self.index.get(id).is_some_and(|m| m.folder.is_none() && (m.kind.is_doc() || m.kind == DocKind::Board))
            && let Some((vault_dir, fid)) = self.enclosing_vault(id)
        {
            let p = self.path(id);
            if let Ok(rel_in) = p.strip_prefix(&vault_dir)
                && let Ok(plain) = crate::vfs::read(&p)
            {
                let rel_str = crate::doc_crypto::normalize_rel(&rel_in.to_string_lossy());
                self.keys.with(|c| crate::doc_crypto::encrypt_new_file_in_unlocked_folder(&vault_dir, &fid, &rel_str, id, &plain, c))?;
            }
        }
        self.trash.remove(id);
        crate::versions::restore_from_trash(&self.history_base(), id);
        if let Some(doc) = doc {
            let out = self.serialize_doc(id, &doc, None);
            if text.as_deref() != Some(out.as_str()) {
                if let Some(t) = &text { self.keep_version(id, t, true); }
                if let Err(e) = write_atomic(&self.path(id), out.as_bytes()) { self.warnings.push(format!("未能更新恢复文档中的链接：{e}")); }
            }
        }
        self.save_index()?;
        self.record_file_change(id, None);
        if outside { self.warnings.push(FROM_OUTSIDE.into()); }
        Ok(())
    }

    fn index_has(&self, id: &str) -> bool {
        let Some(m) = self.index.get(id) else { return false };
        if m.folder.is_some() { return self.flat || self.abs(&m.rel).fs_is_dir() }
        #[cfg(test)]
        crate::store::DISK_LOOKUPS.with(|n| n.set(n.get() + 1));
        self.path(id).fs_exists()
    }

    pub fn purge(&mut self, id: &str) -> Result<()> { self.purge_many(&[id.to_string()]) }

    pub fn purge_many(&mut self, ids: &[String]) -> Result<()> {
        let _lock = self.begin_write()?;
        let mut r = Ok(());
        'pages: for id in ids {
            if !safe_entry_id(id) { continue; }
            if !self.trash.contains_key(id) {
                for p in self.unrecorded_trash(id) {
                    let removed = if p.fs_symlink_metadata().is_ok_and(|m| m.is_dir()) { crate::vfs::remove_dir_all(&p) } else { crate::vfs::remove_file(&p) };
                    if let Err(e) = removed && e.kind() != std::io::ErrorKind::NotFound { r = Err(e.into()); break 'pages; }
                }
                crate::versions::purge(&self.history_base(), id);
                continue;
            }
            for k in self.trash_group(id) {
                let p = self.trash_path(&k);
                let removed = if p.fs_is_dir() { crate::vfs::remove_dir_all(&p) } else { crate::vfs::remove_file(&p) };
                match removed {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => { r = Err(e.into()); break 'pages; }
                }
                self.trash.remove(&k);
                self.purging.borrow_mut().insert(k.clone());
                crate::versions::purge(&self.history_base(), &k);
            }
        }
        let saved = self.save_trash();
        r.and(saved)
    }

    fn unrecorded_trash(&self, id: &str) -> Vec<PathBuf> {
        crate::vfs::read_dir(self.internal().join("trash")).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| {
            p.file_name().and_then(|s| s.to_str()).is_some_and(|n| n == id || (DocKind::of_name(n).is_some() && stem_of(n) == id))
        }).collect()).unwrap_or_default()
    }

    pub fn import(&mut self, path: &std::path::Path) -> Result<String> { self.import_into(path, None) }

    pub fn import_into(&mut self, path: &std::path::Path, parent: Option<&str>) -> Result<String> {
        let xml = crate::vfs::read_to_string(path)?;
        self.create_from_in(&docxml::parse(&xml)?, parent)
    }

    pub fn set_width(&mut self, id: &str, width: PageWidth) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            m.width = Some(width);
        }
        self.save_index()
    }

    pub fn update_meta(&mut self, id: &str, f: impl FnOnce(&mut Meta)) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            let (rel, folder, parent, markdown, name, path, kind) = (m.rel.clone(), m.folder.clone(), m.parent.clone(), m.markdown, m.name.clone(), m.path.clone(), m.kind);
            f(m);
            (m.rel, m.folder, m.parent, m.markdown, m.name, m.path, m.kind) = (rel, folder, parent, markdown, name, path, kind);
        }
        self.save_index()
    }

    pub fn set_catalogue(&mut self, id: &str, pinned: bool) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            m.catalogue_closed = !pinned;
        }
        self.save_index()
    }

    pub fn versions(&self, id: &str) -> Vec<crate::versions::Version> {
        if (self.is_encrypted(id) || self.enclosing_vault(id).is_some()) && !self.is_unlocked(id) {
            return vec![];
        }
        let legacy = crate::versions::list(&self.history_base(), id, false);
        let (Some(o), Some(rel)) = (self.objects(), self.rel_of(id)) else { return legacy };
        let done = o.imported();
        let mut out: Vec<_> = legacy.into_iter().filter(|v| !done.contains(&format!("{id}/{}", v.name))).collect();
        let names = o.names();
        let now = crate::vfs::read(self.path(id)).ok().map(|b| crate::sync_base::blob_sha(&b));
        let saved = o.saved();
        let mut first = true;
        for v in o.versions_of(&rel) {
            let Some(sha) = &v.sha else { first = false; continue };
            if std::mem::take(&mut first) && now.as_ref() == Some(sha) && !saved.contains(&crate::objects::version_key(&v.commit, &v.path)) && !names.contains_key(&v.commit) { continue }
            if !o.readable(sha, &v.path) { continue }
            let ext = Path::new(&v.path).extension().map_or("xml".into(), |e| e.to_string_lossy().into_owned());
            out.push(crate::versions::Version { name: format!("{}-{}.{ext}", v.time, v.commit), ms: v.time, size: v.size, label: names.get(&v.commit).cloned() });
        }
        out.sort_by(|a, b| b.ms.cmp(&a.ms).then(b.name.cmp(&a.name)));
        out
    }

    fn object_version(&self, id: &str, name: &str) -> Option<Result<(Vec<u8>, crate::remote::Sha, String)>> {
        let commit = object_commit(name)?;
        let r = (|| {
            let (o, rel) = (self.objects().context("本机历史版本已关闭")?, self.rel_of(id).context("找不到文档")?);
            let v = o.versions_of(&rel).into_iter().find(|v| v.commit == commit).context("历史版本已不存在")?;
            let sha = v.sha.context("历史版本已不存在")?;
            let bytes = o.blob(&sha, Some(&v.path)).context("历史版本的内容已回收")?;
            Ok((bytes, sha, v.path))
        })();
        Some(r)
    }

    pub fn version_text(&self, id: &str, name: &str) -> Result<String> {
        if (self.is_encrypted(id) || self.enclosing_vault(id).is_some()) && !self.is_unlocked(id) {
            return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
        }
        match self.object_version(id, name) {
            Some(r) => {
                let bytes = r?.0;
                if crate::doc_crypto::is_encrypted_bytes(&bytes) {
                    anyhow::bail!("此历史版本为加密密文，无法以明文查看");
                }
                Ok(String::from_utf8(bytes).context("历史版本不是文本")?)
            }
            None => crate::versions::read(&self.history_base(), id, name, false),
        }
    }

    fn version_bytes(&self, id: &str, name: &str) -> Result<Vec<u8>> {
        if (self.is_encrypted(id) || self.enclosing_vault(id).is_some()) && !self.is_unlocked(id) {
            return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
        }
        match self.object_version(id, name) { Some(r) => Ok(r?.0), None => crate::versions::read_bytes(&self.history_base(), id, name, false) }
    }

    fn version_file(&self, id: &str, name: &str) -> Result<PathBuf> {
        let Some(r) = self.object_version(id, name) else { return crate::versions::path(&self.history_base(), id, name, false) };
        let (bytes, sha, path) = r?;
        let ext = Path::new(&path).extension().map_or("sqlite".into(), |e| e.to_string_lossy().into_owned());
        let tmp = crate::vfs::temp_dir();
        let base = if let Some(h) = home_local_base() { h }
            else if cfg!(test) || self.top_dir.starts_with(&tmp) || tmp.fs_canonicalize().is_ok_and(|t| self.top_dir.starts_with(t)) { tmp.join("oh-my-notes-local") }
            else { crate::app_dirs::cache_root() };
        let dir = base.join("versions").join(&crate::sync_base::blob_sha(self.top_dir.to_string_lossy().as_bytes())[..16]);
        if let Ok(rd) = crate::vfs::read_dir(&dir) {
            let day = std::time::Duration::from_secs(86_400);
            for f in rd.flatten() { if f.metadata().ok().and_then(|m| m.modified().ok()).and_then(|m| m.elapsed().ok()).is_some_and(|e| e > day) { let _ = crate::vfs::remove_file(f.path()); } }
        }
        let p = dir.join(format!("{sha}.{ext}"));
        if !p.fs_exists() { crate::vfs::create_dir_all(&dir)?; write_atomic(&p, &bytes)?; }
        Ok(p)
    }

    fn rel_of(&self, id: &str) -> Option<String> { self.index.contains_key(id).then(|| crate::paths::portable_in(&self.path(id), &self.top_dir)).flatten() }

    fn objects(&self) -> Option<crate::objects::Objects> {
        if self.flat || !crate::objects::wanted() || !self.history_base().join(crate::objects::DIR).fs_exists() { return None }
        let d = device();
        Some(crate::objects::Objects::at(&self.top_dir, &self.history_base(), &d.id, &d.label()))
    }

    fn recording(&self) -> bool { !self.flat && crate::objects::recording(&self.top_dir) && self.history_base().join(crate::objects::DIR).fs_exists() }

    fn objects_setup(&self) -> Option<crate::objects::Setup> {
        let s = self.settings();
        s.keeps_history().then(|| crate::objects::Setup { retention_days: s.history_retention_days(), pages: self.index.keys().filter_map(|id| Some((id.clone(), self.rel_of(id)?))).collect() })
    }

    fn record_previous(&self, id: &str, previous: &[u8], force: bool) { if let Some(rel) = self.rel_of(id) { self.record_previous_at(&rel, previous, force) } }

    fn commit_now(&self, id: &str) -> Result<Option<crate::remote::Sha>> {
        let (o, rel) = (self.objects().context("本机历史版本已关闭")?, self.rel_of(id).context("找不到文档")?);
        o.note([rel.as_str()])?;
        let made = o.commit_pending(&|ps| crate::writers::trailer_for(&self.top_dir, ps), crate::time::now_ms())?;
        o.seal()?;
        let marked = o.mark_saved(&rel)?;
        Ok(made.or_else(|| marked.then(|| o.head()).flatten()))
    }

    pub fn history_retention_days(&self) -> u32 { self.settings().history_retention_days() }

    pub fn set_history_retention_days(&self, days: u32) -> Result<()> {
        let mut s = self.settings();
        let was = s.history_retention_days();
        s.set_history_retention_days(days);
        self.save_settings(&s)?;
        if days > 0 && was == days { self.prune_history(days); }
        Ok(())
    }

    fn prune_history(&self, days: u32) {
        if days == 0 { return }
        let now = crate::time::now_ms();
        crate::versions::prune(&self.history_base(), days, now);
        if let Some(o) = self.objects() { let _ = o.prune(days, now); }
    }

    pub fn history_usage(&self) -> (usize, u64) {
        let (n, b) = crate::versions::usage(&self.history_base());
        (n + self.objects().map_or(0, |o| o.log().len()), b + crate::objects::usage(&self.history_base()))
    }
    pub fn clear_history(&self) -> Result<()> { crate::versions::clear(&self.history_base())?; crate::objects::clear(&self.history_base()) }

    pub fn version_document(&self, id: &str, name: &str) -> Result<Document> {
        if self.kind(id) == DocKind::Table {
            let p = self.version_file(id, name)?;
            anyhow::ensure!(p.fs_exists(), "历史版本已不存在");
            let rel = crate::paths::portable_in(&p, &self.top_dir).unwrap_or_default();
            return Ok(crate::table::file_doc(&self.markdown_title(id), &rel));
        }
        let text = self.version_text(id, name)?;
        self.parse_version(id, name, &text)
    }

    fn parse_version(&self, id: &str, name: &str, text: &str) -> Result<Document> {
        let markdown = name.ends_with(".md");
        if self.kind(id) != DocKind::Doc || markdown == self.is_markdown(id) { return self.parse_doc(id, text); }
        if markdown { return Ok(crate::markdown::parse_file(text, &self.markdown_title(id), None)); }
        let mut doc = docxml::parse(text)?;
        if text.contains("href=") { self.links_to_ids(&self.doc_dir(id), &mut doc); }
        Ok(doc)
    }

    pub fn snapshot_table(&self, id: &str, force: bool) -> Result<bool> {
        if !self.settings().keeps_history() { return Ok(false) }
        anyhow::ensure!(crate::table::sqlite::available(), "数据表 isn't available here");
        anyhow::ensure!(self.kind(id) == DocKind::Table, "不是数据库");
        if self.recording() {
            let o = self.objects().context("本机历史版本已关闭")?;
            o.note([self.rel_of(id).context("找不到文档")?.as_str()])?;
            if !force && !o.due(crate::time::now_ms()) { return Ok(false) }
            return Ok(self.commit_now(id)?.is_some())
        }
        let path = self.path(id);
        let before = self.versions(id).first().map(|v| v.name.clone());
        if let Some(newest) = &before && self.tables_kept.borrow().get(id).is_some_and(|(seen, name)| name == newest && meta::still(&path, &Some(seen.clone()))) { return Ok(false) }
        let seen = meta::seen_now(&path);
        let bytes = crate::vfs::read(&path)?;
        crate::versions::snapshot_bytes(&self.history_base(), id, "sqlite", &bytes, crate::time::now_ms(), self.settings().history_retention_days(), force)?;
        let after = self.versions(id).first().map(|v| v.name.clone());
        if force && let (Some(seen), Some(name)) = (seen, &after) { self.tables_kept.borrow_mut().insert(id.to_string(), (seen, name.clone())); }
        Ok(after != before)
    }

    fn version_body(&self, id: &str, name: Option<&str>) -> Result<String> {
        if (self.is_encrypted(id) || self.enclosing_vault(id).is_some()) && !self.is_unlocked(id) {
            return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
        }
        if self.kind(id) == DocKind::Table {
            let p = match name { Some(n) => self.version_file(id, n)?, None => self.path(id) };
            return Ok(crate::table::diff_text(&p));
        }
        match name { Some(n) => self.version_text(id, n), None => self.read_doc_text(id) }
    }

    pub fn version_diff(&self, id: &str, name: &str, baseline: Option<&str>) -> Result<Vec<crate::diff::Line>> {
        let a = self.version_body(id, Some(name))?;
        let a_ms = crate::versions::stamp(name).unwrap_or(0);
        let (b, b_ms) = match baseline {
            Some(other) => (self.version_body(id, Some(other))?, crate::versions::stamp(other).unwrap_or(0)),
            None => (self.version_body(id, None)?, u64::MAX),
        };
        let (old, new) = if a_ms <= b_ms { (a.as_str(), b.as_str()) } else { (b.as_str(), a.as_str()) };
        Ok(crate::diff::diff(old, new, self.is_markdown(id)))
    }

    pub fn set_version_label(&self, id: &str, name: &str, label: Option<&str>) -> Result<()> {
        self.ensure_unlocked(id)?;
        if (self.is_encrypted(id) || self.enclosing_vault(id).is_some()) && !self.is_unlocked(id) {
            return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
        }
        let Some(commit) = object_commit(name) else { return crate::versions::set_label(&self.history_base(), id, name, label, false) };
        let text: String = label.unwrap_or("").lines().next().unwrap_or("").trim().chars().take(crate::versions::MAX_LABEL).collect();
        self.objects().context("本机历史版本已关闭")?.name(commit, (!text.is_empty()).then_some(text.as_str()))
    }

    pub fn restore_version(&self, id: &str, name: &str) -> Result<Document> {
        self.ensure_unlocked(id)?;
        let encrypted = self.is_encrypted(id) || self.enclosing_vault(id).is_some();
        if encrypted && !self.is_unlocked(id) {
            return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
        }
        if self.kind(id) == DocKind::Table {
            let bytes = self.version_bytes(id, name)?;
            let _ = self.snapshot_table(id, true);
            let target = self.path(id);
            write_atomic(&target, &bytes)?;
            crate::local_backup::remove_sqlite_sidecars(&target);
            return Ok(crate::table::file_doc(&self.markdown_title(id), &self.index[id].rel));
        }
        let text = self.version_text(id, name)?;
        let s = self.settings();
        if !encrypted {
            if self.recording() { let _ = self.commit_now(id); }
            else if s.keeps_history() && let Ok(current) = crate::vfs::read_to_string(self.path(id)) {
                let ext = if self.is_markdown(id) { "md" } else { "xml" };
                let _ = crate::versions::snapshot(&self.history_base(), id, ext, &current, crate::time::now_ms(), s.history_retention_days(), true);
            }
        }
        self.parse_version(id, name, &text)
    }

    pub fn save_version_now(&self, id: &str) -> Result<bool> {
        self.ensure_unlocked(id)?;
        if self.is_encrypted(id) || self.enclosing_vault(id).is_some() {
            if !self.is_unlocked(id) {
                return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
            }
            return Ok(false);
        }
        if !self.settings().keeps_history() { anyhow::bail!("本机历史版本已关闭（设置 › 通用 › 版本历史）") }
        if self.kind(id) == DocKind::Table { return self.snapshot_table(id, true); }
        anyhow::ensure!(!self.is_read_only_file(id), "这个文件只能阅读，没有历史版本");
        if self.recording() { return Ok(self.commit_now(id)?.is_some()) }
        let text = crate::vfs::read_to_string(self.path(id))?;
        let ext = if self.is_markdown(id) { "md" } else { "xml" };
        let before = self.versions(id).len();
        crate::versions::snapshot(&self.history_base(), id, ext, &text, crate::time::now_ms(), self.settings().history_retention_days(), true)?;
        Ok(self.versions(id).len() > before)
    }

    pub fn settings(&self) -> Settings {
        if self.flat { return reread(&self.internal().join("settings.json")).unwrap_or_default(); }
        let mut s: Settings = reread(&self.internal().join("settings.json")).unwrap_or_default();
        let local = self.read_local();
        s.window_origin = local.window_origin;
        s.window_display = local.window_display;
        s.window_maximized = local.window_maximized;
        s.window_size = local.window_size;
        s.quick_note_size = local.quick_note_size;
        s.document_window_size = local.document_window_size;
        if self.v5 {
            let m = self.merged.borrow();
            s.history_limit = m.get(meta::FOLDER_ITEM, "history_limit").and_then(|v| v.as_u64()).map(|n| n as u32);
            s.history_retention_days = m.get(meta::FOLDER_ITEM, "history_retention_days").and_then(|v| v.as_u64()).map(|n| n as u32).filter(|&n| n != crate::versions::DEFAULT_RETENTION_DAYS);
            s.local_history = m.get(meta::FOLDER_ITEM, "local_history").and_then(|v| v.as_bool());
            s.trash_days = m.get(meta::FOLDER_ITEM, "trash_days").and_then(|v| v.as_u64()).map(|n| n as u32);
            s.scroll_top = m.items.keys().filter_map(|id| Some((id.clone(), serde_json::from_value(m.get(id, "scroll")?.clone()).ok()?))).collect();
        }
        s
    }

    fn history_setting(&self) -> (bool, u32) {
        let s = if self.v5 {
            let m = self.merged.borrow();
            Settings {
                history_retention_days: m.get(meta::FOLDER_ITEM, "history_retention_days").and_then(|v| v.as_u64()).map(|n| n as u32).filter(|&n| n != crate::versions::DEFAULT_RETENTION_DAYS),
                local_history: m.get(meta::FOLDER_ITEM, "local_history").and_then(|v| v.as_bool()),
                ..Default::default()
            }
        } else {
            reread(&self.internal().join("settings.json")).unwrap_or_default()
        };
        (s.keeps_history(), s.history_retention_days())
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        let mut s = s.clone();
        s.history_retention_days = s.history_retention_days.filter(|&n| n != crate::versions::DEFAULT_RETENTION_DAYS);
        if self.flat {
            let was = self.settings();
            write_atomic(&self.internal().join("settings.json"), &serde_json::to_vec_pretty(&s)?)?;
            self.top_locked_cache.set(Some(s.top_locked));
            if s.history_retention_days() > 0 && was.history_retention_days() != s.history_retention_days() { self.prune_history(s.history_retention_days()); }
            return Ok(())
        }
        let mut local = self.read_local();
        local.window_origin = s.window_origin;
        local.window_display.clone_from(&s.window_display);
        local.window_maximized = s.window_maximized;
        (local.window_size, local.quick_note_size, local.document_window_size) = (s.window_size, s.quick_note_size, s.document_window_size);
        self.save_local(&local)?;
        if self.v5 {
            let was = self.settings();
            let mut changes = vec![];
            if was.history_limit != s.history_limit { changes.push((meta::FOLDER_ITEM.to_string(), "history_limit".to_string(), serde_json::to_value(s.history_limit)?)); }
            if was.history_retention_days != s.history_retention_days { changes.push((meta::FOLDER_ITEM.to_string(), "history_retention_days".to_string(), serde_json::to_value(s.history_retention_days)?)); }
            if was.local_history != s.local_history { changes.push((meta::FOLDER_ITEM.to_string(), "local_history".to_string(), serde_json::to_value(s.local_history)?)); }
            if was.trash_days != s.trash_days { changes.push((meta::FOLDER_ITEM.to_string(), "trash_days".to_string(), serde_json::to_value(s.trash_days)?)); }
            for (id, v) in &s.scroll_top { if was.scroll_top.get(id) != Some(v) { changes.push((id.clone(), "scroll".into(), serde_json::to_value(v)?)); } }
            for id in was.scroll_top.keys() { if !s.scroll_top.contains_key(id) { changes.push((id.clone(), "scroll".into(), serde_json::Value::Null)); } }
            if changes.is_empty() { return Ok(()) }
            let _lock = if self.batch.lock.is_some() { WriteLock(vec![], None) } else { WriteLock(self.lock_files(true)?, self.noting()) };
            meta::commit_over(&self.top_dir, &self.me, &self.clock, &mut self.merged.borrow_mut(), changes, &mut vec![])?;
            if was.local_history != s.local_history || was.history_retention_days != s.history_retention_days { crate::objects::enable(&self.top_dir, self.objects_setup()); }
            if s.history_retention_days() > 0 && was.history_retention_days() != s.history_retention_days() { self.prune_history(s.history_retention_days()); }
            return Ok(())
        }
        let was = self.settings();
        let shared = Settings { window_origin: None, window_display: None, window_maximized: false, window_size: None, quick_note_size: None, document_window_size: None, ..s.clone() };
        crate::vfs::create_dir_all(self.internal())?;
        write_atomic(&self.internal().join("settings.json"), &serde_json::to_vec_pretty(&shared)?)?;
        self.top_locked_cache.set(Some(shared.top_locked));
        if was.local_history != s.local_history || was.history_retention_days != s.history_retention_days { crate::objects::enable(&self.top_dir, self.objects_setup()); }
        if s.history_retention_days() > 0 && was.history_retention_days() != s.history_retention_days() { self.prune_history(s.history_retention_days()); }
        Ok(())
    }

    pub fn scroll_top(&self, id: &str) -> Option<(usize, f32)> {
        if let Some(top) = self.view.borrow().scroll.get(id) { return *top }
        let v: [f32; 2] = if self.v5 { serde_json::from_value(self.merged.borrow().get(id, "scroll")?.clone()).ok()? } else { self.settings().scroll_top.get(id).copied()? };
        if !v[0].is_finite() || !v[1].is_finite() || v[0] < 0. || v[1] < 0. { return None }
        let (ix, y) = (v[0] as usize, v[1]);
        (ix > 0 || y > 0.).then_some((ix, y))
    }

    pub fn remember_scroll(&self, id: &str, top: Option<(usize, f32)>) {
        let top = top.and_then(|(ix, y)| (y.is_finite() && y >= 0. && (ix > 0 || y > 0.)).then_some((ix, y)));
        self.view.borrow_mut().scroll.insert(id.to_string(), top);
    }

    pub fn rename(&mut self, id: &str, title: &str) -> Result<Meta> {
        if let Some(note) = self.note_of(id) {
            self.ensure_unlocked(id)?;
            return self.rename(&note, title);
        }
        let _lock = self.begin_write()?;
        self.ensure_unlocked(id)?;
        if self.index.get(id).is_some_and(|m| m.folder.is_some()) {
            self.ensure_none_locked_in(id)?;
        }
        let parent = self.index.get(id).and_then(|m| m.parent.clone());
        self.ensure_open_folder(parent.as_deref())?;
        self.ensure_crypto_subtree_unlocked(id)?;
        let before = self.file_state(id);
        if self.index.get(id).is_some_and(|m| m.folder.is_some() || m.named_by_file()) {
            self.follow_title(id, title, true)?;
            let m = self.index.get_mut(id).unwrap();
            m.modified = now();
            let meta = m.clone();
            self.save_index()?;
            if !meta.local() { self.record_file_change(id, before); }
            return Ok(meta);
        }
        let mut doc = self.load(id)?;
        let was = doc.title.text.trim().to_string();
        doc.title = crate::model::RichText::plain(title);
        let mut meta = self.save_now(id, &doc)?;
        let title = doc.title.text.trim();
        if was != title && !title.is_empty() { self.follow_title(id, title, true)?; meta = self.index[id].clone(); }
        self.record_file_change(id, before);
        Ok(meta)
    }

    pub fn convert(&mut self, id: &str, markdown: bool) -> Result<()> {
        let _lock = self.begin_write()?;
        let m = self.index.get(id).cloned().ok_or_else(|| anyhow::anyhow!("文档不存在"))?;
        self.ensure_unlocked(id)?;
        self.ensure_open_folder(m.parent.as_deref())?;
        let encrypted = self.is_encrypted(id) || self.enclosing_vault(id).is_some();
        if encrypted && !self.is_unlocked(id) {
            return Err(crate::doc_crypto::CryptoError::Locked(id.to_string()).into());
        }
        anyhow::ensure!(!self.flat && m.folder.is_none() && m.kind.is_doc() && !m.local() && !m.rel.is_empty() && !m.read_only_file(), "这篇文档不能转换格式");
        if m.markdown == markdown { return Ok(()); }
        anyhow::ensure!(!(markdown && subdocs::note_shape(&m)), "文件夹的正文不能转换为 Markdown");
        let text = self.read_doc_text(id)?;
        let doc = self.parse_doc(id, &text)?;
        let dir = parent_rel(&m.rel).to_string();
        let stem = stem_of(base_name(&m.rel)).to_string();
        let name = self.free_name(&dir, &stem, Some(DocKind::Doc.ext(markdown)), None);
        anyhow::ensure!(base_name(&dir) != stem || stem_of(&name) == stem, "文件夹里已有同名文件：{stem}.{}", DocKind::Doc.ext(markdown));
        self.relocate(&[(id.to_string(), join_rel(&dir, &name))])?;
        let body = self.serialize_doc(id, &doc, None);
        if let Err(e) = self.write_doc_bytes(id, body.as_bytes()) {
            let _ = self.relocate(&[(id.to_string(), m.rel.clone())]);
            return Err(e);
        }
        self.loaded.borrow_mut().remove(id);
        self.parsed.remove(id);
        if encrypted {
            return Ok(());
        }
        let s = self.settings();
        if self.recording() {
            self.record_previous_at(&m.rel, text.as_bytes(), true);
            if let (Some(o), Some(new)) = (self.objects(), self.rel_of(id)) { let _ = o.note_moves(&[(m.rel.clone(), new)]); }
        }
        else if s.keeps_history() && let Err(e) = crate::versions::snapshot(&self.history_base(), id, if m.markdown { "md" } else { "xml" }, &text, crate::time::now_ms(), s.history_retention_days(), true) {
            self.warnings.push(format!("保存版本历史失败：{e}"));
        }
        let old = uuid::Uuid::new_v4().to_string();
        crate::vfs::write(self.abs(&m.rel), text.as_bytes())?;
        self.index.insert(old.clone(), Meta { pinned: false, pin_order: None, pinned_at: 0, order: 0, top_order: None, ..m });
        derive_tree(&mut self.index);
        self.trash_one(&old, None)
    }

    pub fn touch(&mut self, id: &str) -> Option<Meta> {
        let m = self.index.get_mut(id)?;
        let was = m.clone();
        m.opened = now();
        let m = m.clone();
        self.view.get_mut().opened.insert(id.to_string(), m.opened);
        if let Some(s) = self.synced.get_mut().as_mut() && s.index.get(id) == Some(&was) { s.index.insert(id.to_string(), m.clone()); }
        Some(m)
    }

    pub fn set_parent(&mut self, id: &str, parent: Option<&str>) -> Result<Meta> {
        self.move_in_tree(id, parent, None)?;
        Ok(self.index[id].clone())
    }

    pub fn set_folder_pinned(&mut self, id: &str, on: bool) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) { m.folder_pinned = on; }
        self.save_index()
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) -> Result<()> {
        self.set_pin(id, pinned.then_some(None))
    }

    pub fn set_pin(&mut self, id: &str, pin: Option<Option<String>>) -> Result<()> {
        let _lock = self.begin_write()?;
        if let Some(m) = self.index.get_mut(id) {
            if pin.is_none() { m.pinned_at = 0 } else if !m.pinned { m.pinned_at = meta::now_ms() }
            m.pinned = pin.is_some();
            m.pin_order = pin.flatten();
        }
        self.save_index()
    }

    fn lock_title(&self, id: &str) -> String {
        let Some(m) = self.index.get(id) else {
            return id.to_string();
        };
        if let Some(name) = &m.folder {
            name.clone()
        } else if m.named_by_file() {
            self.markdown_title(id)
        } else {
            self.parsed.get(id).map(|p| p.2.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| stem_of(base_name(&m.rel)).to_string())
        }
    }

    fn locked_error(&self, id: &str, by: crate::lock::LockedBy) -> crate::lock::LockedError {
        let folder = match &by {
            crate::lock::LockedBy::Folder(fid) => self.index.get(fid).map(|_| self.lock_title(fid)).unwrap_or_default(),
            crate::lock::LockedBy::Top => self.top_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            crate::lock::LockedBy::Own => String::new(),
        };
        let title = if id.is_empty() {
            self.top_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            self.lock_title(id)
        };
        crate::lock::LockedError { title, by, folder }
    }

    fn lock_state_with(&self, marked: std::collections::BTreeSet<String>) -> crate::lock::LockState {
        let top_name = self.top_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut state = crate::lock::LockState::new(top_name);
        state.top_locked = self.top_locked();
        state.marked = marked;
        for (id, m) in &self.index {
            state.upsert_item(crate::lock::LockItem {
                id: id.clone(),
                title: self.lock_title(id),
                rel: if m.local() { m.path.clone().unwrap_or_default() } else { m.rel.clone() },
                parent: m.parent.clone(),
                is_folder: m.folder.is_some(),
                is_local: m.local(),
                locked: m.locked,
            });
        }
        state
    }

    fn lock_state(&self, with_marked: bool) -> crate::lock::LockState {
        let marked = if with_marked { self.read_local().marked } else { std::collections::BTreeSet::new() };
        self.lock_state_with(marked)
    }

    pub fn top_locked(&self) -> bool {
        if self.v5 {
            self.merged.borrow().get(meta::FOLDER_ITEM, "locked").and_then(|v| v.as_bool()).unwrap_or(false)
        } else if let Some(v) = self.top_locked_cache.get() {
            v
        } else {
            let v = reread::<Settings>(&self.internal().join("settings.json")).is_some_and(|s| s.top_locked);
            self.top_locked_cache.set(Some(v));
            v
        }
    }

    fn held_by_meta(&self, id: &str, m: &Meta) -> Option<crate::lock::LockedBy> {
        let mut cur = m.parent.as_deref();
        for _ in 0..=self.index.len() {
            let Some(key) = cur else { break };
            if key == id { break; }
            let Some(folder) = self.index.get(key) else { break };
            if folder.locked {
                return Some(crate::lock::LockedBy::Folder(key.to_string()));
            }
            cur = folder.parent.as_deref();
        }
        self.top_locked().then_some(crate::lock::LockedBy::Top)
    }

    pub fn lock_of(&self, id: &str) -> Option<crate::lock::LockedBy> {
        let m = self.index.get(id)?;
        if m.local() {
            return None;
        }
        if m.locked {
            return Some(crate::lock::LockedBy::Own);
        }
        self.held_by_meta(id, m)
    }

    pub fn held_by(&self, id: &str) -> Option<crate::lock::LockedBy> {
        let m = self.index.get(id).filter(|m| !m.local())?;
        self.held_by_meta(id, m)
    }

    pub fn is_locked(&self, id: &str) -> bool {
        self.lock_of(id).is_some()
    }

    pub fn locked_folder_name(&self, by: &crate::lock::LockedBy) -> String {
        match by {
            crate::lock::LockedBy::Own => String::new(),
            crate::lock::LockedBy::Folder(fid) => self.index.get(fid).and_then(|m| m.folder.clone()).unwrap_or_default(),
            crate::lock::LockedBy::Top => self.top_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        }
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
            None if self.top_locked() => Err(self.locked_error("", crate::lock::LockedBy::Top).into()),
            None => Ok(()),
        }
    }

    fn is_descendant_in_index(&self, id: &str, m: &Meta, folder_id: &str, folder_rel: &str) -> bool {
        let folder_rel = folder_rel.trim_matches('/');
        if !folder_rel.is_empty()
            && let Some(rest) = m.rel.trim_matches('/').strip_prefix(folder_rel)
            && rest.starts_with('/')
        {
            return true;
        }
        let mut cur = m.parent.as_deref();
        for _ in 0..=self.index.len() {
            let Some(key) = cur else { break };
            if key == folder_id {
                return true;
            }
            if key == id {
                break;
            }
            cur = self.index.get(key).and_then(|x| x.parent.as_deref());
        }
        false
    }

    pub fn ensure_none_locked_in(&self, id: &str) -> Result<()> {
        let Some(folder) = self.index.get(id).filter(|m| m.folder.is_some() && !m.local()) else {
            return Ok(());
        };
        for (k, m) in &self.index {
            if k == id || m.local() || !m.locked {
                continue;
            }
            if self.is_descendant_in_index(k, m, id, &folder.rel) {
                return Err(self.locked_error(k, crate::lock::LockedBy::Own).into());
            }
        }
        Ok(())
    }

    pub fn ensure_none_locked_in_root(&self) -> Result<()> {
        self.ensure_open_folder(None)?;
        for (k, m) in &self.index {
            if !m.local() && m.locked {
                return Err(self.locked_error(k, crate::lock::LockedBy::Own).into());
            }
        }
        Ok(())
    }

    pub fn ensure_can_move(&self, id: &str, new_parent: Option<&str>) -> Result<()> {
        self.ensure_unlocked(id)?;
        let old_parent = self.index.get(id).and_then(|m| m.parent.as_deref());
        self.ensure_open_folder(old_parent)?;
        self.ensure_open_folder(new_parent)?;
        Ok(())
    }

    pub fn ensure_can_delete(&self, id: &str) -> Result<()> {
        self.ensure_unlocked(id)?;
        let parent = self.index.get(id).and_then(|m| m.parent.as_deref());
        self.ensure_open_folder(parent)?;
        self.ensure_none_locked_in(id)?;
        Ok(())
    }

    pub fn set_locked(&mut self, id: &str, on: bool) -> Result<crate::lock::LockChange> {
        let _lock = self.begin_write()?;
        let mut state = self.lock_state(true);
        let change = state.set_locked(id, on, |k| self.index.get(k).filter(|m| m.folder.is_none()).map(|_| self.path(k)))?;
        if let Some(m) = self.index.get_mut(id) {
            m.locked = on;
        }
        self.save_index()?;
        if change.marked_changed {
            let mut local = self.local_state();
            local.marked = state.marked;
            self.save_local(&local)?;
            self.local_written();
        }
        self.warnings.extend(change.warnings.clone());
        Ok(change)
    }

    pub fn set_top_locked(&mut self, on: bool) -> Result<crate::lock::LockChange> {
        let _lock = self.begin_write()?;
        let mut state = self.lock_state(true);
        let change = state.set_top_locked(on, |k| self.index.get(k).filter(|m| m.folder.is_none()).map(|_| self.path(k)))?;
        if self.v5 {
            let val = if on { serde_json::Value::Bool(true) } else { serde_json::Value::Null };
            let changes = vec![(meta::FOLDER_ITEM.to_string(), "locked".to_string(), val)];
            meta::commit_over(&self.top_dir, &self.me, &self.clock, &mut self.merged.borrow_mut(), changes, &mut vec![])?;
            self.synced.borrow_mut().take();
        } else {
            let mut s = self.settings();
            s.top_locked = on;
            self.save_settings(&s)?;
        }
        self.top_locked_cache.set(Some(on));
        if change.marked_changed {
            let mut local = self.local_state();
            local.marked = state.marked;
            self.save_local(&local)?;
            self.local_written();
        }
        self.warnings.extend(change.warnings.clone());
        Ok(change)
    }

    pub fn key_cache(&self) -> std::sync::Arc<crate::doc_crypto::SharedKeyCache> {
        self.keys.clone()
    }

    pub fn carry_baselines_from(&self, prev: &Store) {
        let mut dst = self.loaded.borrow_mut();
        for (id, text) in prev.loaded.borrow().iter() {
            if self.index.contains_key(id) {
                dst.entry(id.clone()).or_insert_with(|| text.clone());
            }
        }
        let mut dst_w = self.written.borrow_mut();
        for (id, &w) in prev.written.borrow().iter() {
            if self.index.contains_key(id) {
                dst_w.entry(id.clone()).or_insert(w);
            }
        }
    }

    pub fn set_key_cache(&mut self, keys: std::sync::Arc<crate::doc_crypto::SharedKeyCache>) {
        self.keys = keys;
    }

    pub fn invalidate_parsed(&mut self, id: Option<&str>) {
        match id {
            Some(id) => {
                self.parsed.remove(id);
                self.loaded.borrow_mut().remove(id);
                self.written.borrow_mut().remove(id);
                self.reads_as_gone(id);
                self.outside.borrow_mut().remove(id);
            }
            None => {
                self.parsed.clear();
                self.loaded.borrow_mut().clear();
                self.written.borrow_mut().clear();
                if let Ok(mut s) = self.reads_as.lock() { s.clear(); }
                self.outside.borrow_mut().clear();
            }
        }
        let _ = self.save_parsed();
    }

    pub fn doc_context(&self, id: &str) -> crate::doc_crypto::DocContext {
        let rel = self.index.get(id).map(|m| if m.local() { m.path.clone().unwrap_or_default() } else { m.rel.clone() }).unwrap_or_default();
        let ext = Path::new(&rel).extension().and_then(|e| e.to_str()).unwrap_or_else(|| if self.is_markdown(id) { "md" } else { "xml" }).to_ascii_lowercase();
        crate::doc_crypto::DocContext::new(id, rel, ext)
    }

    pub fn is_encrypted(&self, id: &str) -> bool {
        let Some(m) = self.index.get(id) else { return false };
        if m.folder.is_some() {
            !m.local() && !self.flat && crate::doc_crypto::is_folder_encrypted(&self.abs(&m.rel))
        } else {
            crate::doc_crypto::is_encrypted_file(&self.path(id))
        }
    }

    pub fn is_folder_encrypted(&self, id: Option<&str>) -> bool {
        self.folder_dir(id).is_some_and(|d| crate::doc_crypto::is_folder_encrypted(&d))
    }

    pub fn enclosing_vault(&self, id: &str) -> Option<(PathBuf, String)> {
        let m = self.index.get(id)?;
        if m.local() || self.flat { return None }
        let target = if m.folder.is_some() { self.abs(&m.rel) } else { self.path(id) };
        let vault_dir = crate::doc_crypto::find_enclosing_vault(&self.top_dir, &target)?;
        let manifest = crate::doc_crypto::read_folder_manifest(&vault_dir).ok()?;
        Some((vault_dir, manifest.folder_id))
    }

    pub fn enclosing_vault_for_parent(&self, parent: Option<&str>) -> Option<(PathBuf, String)> {
        if self.flat { return None }
        let dir = self.folder_dir(parent)?;
        let vault_dir = crate::doc_crypto::find_enclosing_vault(&self.top_dir, &dir)?;
        let manifest = crate::doc_crypto::read_folder_manifest(&vault_dir).ok()?;
        Some((vault_dir, manifest.folder_id))
    }

    pub(crate) fn subtree_ids(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        let Some(m) = self.index.get(id) else { return out };
        if m.local() || self.flat { return out }
        if let Some(folder_id) = self.folder_of_note(id)
            && !out.contains(&folder_id)
        {
            out.push(folder_id.clone());
            if let Some(fm) = self.index.get(&folder_id) && !fm.rel.is_empty() {
                let prefix = format!("{}/", fm.rel);
                for (k, c) in &self.index {
                    if !c.local() && c.rel.starts_with(&prefix) && !out.contains(k) {
                        out.push(k.clone());
                    }
                }
            }
        }
        if m.folder.is_some() && !m.rel.is_empty() {
            let prefix = format!("{}/", m.rel);
            for (k, c) in &self.index {
                if !c.local() && c.rel.starts_with(&prefix) && !out.contains(k) {
                    out.push(k.clone());
                }
            }
        }
        out
    }

    pub(crate) fn ensure_crypto_subtree_unlocked(&self, id: &str) -> Result<()> {
        for k in self.subtree_ids(id) {
            if (self.is_encrypted(&k) || self.enclosing_vault(&k).is_some()) && !self.is_unlocked(&k) {
                return Err(crate::doc_crypto::CryptoError::Locked(k).into());
            }
        }
        Ok(())
    }

    pub(crate) fn has_encrypted_in_subtree(&self, id: &str) -> bool {
        self.subtree_ids(id).into_iter().any(|k| self.is_encrypted(&k))
    }

    pub(crate) fn ensure_crypto_move_allowed(&self, id: &str, parent: Option<&str>) -> Result<()> {
        self.ensure_crypto_subtree_unlocked(id)?;
        let src_parent = self.index.get(id).and_then(|m| m.parent.as_deref());
        let src_vault = self.enclosing_vault_for_parent(src_parent);
        let dst_vault = self.enclosing_vault_for_parent(parent);
        if let Some((_, ref fid)) = dst_vault {
            let unlocked = self.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Folder(fid.clone())));
            if !unlocked {
                return Err(crate::doc_crypto::CryptoError::Locked(fid.clone()).into());
            }
        }
        if src_vault != dst_vault {
            anyhow::bail!("不能跨加密文件夹边界移动文档或文件夹，请先取消加密后再移动");
        }
        Ok(())
    }

    fn ensure_vault_unlocked_for_parent(&self, parent: Option<&str>) -> Result<()> {
        if let Some((_, fid)) = self.enclosing_vault_for_parent(parent) {
            let unlocked = self.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Folder(fid.clone())));
            if !unlocked {
                return Err(crate::doc_crypto::CryptoError::Locked(fid).into());
            }
        }
        Ok(())
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        let Some(m) = self.index.get(id) else { return true };
        if m.folder.is_some() {
            let dir = self.abs(&m.rel);
            if !crate::doc_crypto::is_folder_encrypted(&dir) { return true }
            let Ok(manifest) = crate::doc_crypto::read_folder_manifest(&dir) else { return false };
            return self.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Folder(manifest.folder_id)));
        }
        let path = self.path(id);
        if !crate::doc_crypto::is_encrypted_file(&path) {
            return match self.enclosing_vault(id) {
                Some((_, fid)) => self.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Folder(fid))),
                None => true,
            };
        }
        let Ok(Some(info)) = crate::doc_crypto::inspect_file(&path) else { return false };
        match info.mode {
            crate::doc_crypto::EnvelopeMode::Standalone => {
                info.doc_id == id
                    && self.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Document(id.to_string())))
            }
            crate::doc_crypto::EnvelopeMode::Folder => info.folder_id.is_some_and(|fid| {
                self.keys.with(|c| c.is_unlocked(&crate::doc_crypto::KeyScope::Folder(fid)))
            }),
        }
    }

    fn write_doc_bytes(&self, id: &str, plaintext: &[u8]) -> Result<()> {
        let path = self.path(id);
        if path.fs_exists() && crate::doc_crypto::is_encrypted_file(&path) {
            let info = crate::doc_crypto::inspect_file(&path)?.ok_or(crate::doc_crypto::CryptoError::NotEncrypted)?;
            return match info.mode {
                crate::doc_crypto::EnvelopeMode::Standalone => {
                    let ctx = self.doc_context(id);
                    if info.doc_id != ctx.doc_id {
                        return Err(crate::doc_crypto::CryptoError::ContextMismatch {
                            expected: format!("doc_id={}", ctx.doc_id),
                            actual: format!("doc_id={}", info.doc_id),
                        }.into());
                    }
                    let key = self.keys.with(|c| {
                        c.get(&crate::doc_crypto::KeyScope::Document(id.to_string())).copied()
                    }).ok_or_else(|| crate::doc_crypto::CryptoError::Locked(id.to_string()))?;
                    let key = crate::doc_crypto::Zeroizing::new(key);
                    crate::doc_crypto::save_encrypted_file_atomic(&path, plaintext, &key, &ctx)?;
                    Ok(())
                }
                crate::doc_crypto::EnvelopeMode::Folder => {
                    let fid = info.folder_id.ok_or_else(|| crate::doc_crypto::CryptoError::MalformedEnvelope("missing folder_id".into()))?;
                    let fmk = self.keys.with(|c| c.get(&crate::doc_crypto::KeyScope::Folder(fid.clone())).copied())
                        .ok_or_else(|| crate::doc_crypto::CryptoError::Locked(fid.clone()))?;
                    let fmk = crate::doc_crypto::Zeroizing::new(fmk);
                    let rel_in_folder = self.enclosing_vault(id).and_then(|(vdir, _)| {
                        path.strip_prefix(&vdir).ok().map(|r| crate::doc_crypto::normalize_rel(&r.to_string_lossy()))
                    }).unwrap_or(info.rel);
                    let ctx = crate::doc_crypto::DocContext::new(&info.doc_id, rel_in_folder, &info.orig_ext);
                    let sealed = crate::doc_crypto::encrypt_folder_doc_bytes(plaintext, &fid, &fmk, &ctx)?;
                    self.write_file(&path, &sealed)
                }
            };
        }
        if let Some((vault_dir, fid)) = self.enclosing_vault(id)
            && let Ok(rel) = path.strip_prefix(&vault_dir)
        {
            let rel_str = crate::doc_crypto::normalize_rel(&rel.to_string_lossy());
            self.keys.with(|c| crate::doc_crypto::encrypt_new_file_in_unlocked_folder(&vault_dir, &fid, &rel_str, id, plaintext, c))?;
            return Ok(());
        }
        self.write_file(&path, plaintext)
    }

    fn rebind_moved_crypto(&self, was_at: &HashMap<String, String>, new_rel: &HashMap<String, String>) -> Result<()> {
        enum ReboundUndo {
            Standalone {
                path: PathBuf,
                key: crate::doc_crypto::Zeroizing<[u8; crate::doc_crypto::KEY_LEN]>,
                old_ctx: crate::doc_crypto::DocContext,
                new_ctx: crate::doc_crypto::DocContext,
            },
            Folder {
                path: PathBuf,
                folder_id: String,
                fmk: crate::doc_crypto::Zeroizing<[u8; crate::doc_crypto::KEY_LEN]>,
                old_ctx: crate::doc_crypto::DocContext,
                new_ctx: crate::doc_crypto::DocContext,
            },
        }
        let rollback = |done: Vec<ReboundUndo>| {
            for item in done.into_iter().rev() {
                match item {
                    ReboundUndo::Standalone { path, key, old_ctx, new_ctx } => {
                        let _ = crate::doc_crypto::rebind_file_context_atomic(&path, &key, &new_ctx, &old_ctx);
                    }
                    ReboundUndo::Folder { path, folder_id, fmk, old_ctx, new_ctx } => {
                        let _ = crate::doc_crypto::rebind_folder_file_context_atomic(&path, &folder_id, &fmk, &new_ctx, &old_ctx);
                    }
                }
            }
        };
        let mut rebound = Vec::new();
        for (k, to_rel) in new_rel {
            if self.index.get(k).is_none_or(|m| m.folder.is_some() || m.local()) { continue; }
            if !was_at.contains_key(k) { continue; }
            let path = self.path(k);
            if !crate::doc_crypto::is_encrypted_file(&path) { continue; }
            let Ok(Some(info)) = crate::doc_crypto::inspect_file(&path) else { continue };
            let new_ext = Path::new(to_rel).extension().and_then(|e| e.to_str()).unwrap_or(&info.orig_ext).to_string();
            let step: Result<()> = match info.mode {
                crate::doc_crypto::EnvelopeMode::Standalone => {
                    let Some(key) = self.keys.with(|c| {
                        c.get(&crate::doc_crypto::KeyScope::Document(k.clone()))
                            .copied()
                            .or_else(|| c.get(&crate::doc_crypto::KeyScope::Document(info.doc_id.clone())).copied())
                    }) else {
                        rollback(rebound);
                        return Err(crate::doc_crypto::CryptoError::Locked(k.clone()).into());
                    };
                    let key = crate::doc_crypto::Zeroizing::new(key);
                    let old_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &info.rel, &info.orig_ext);
                    let new_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, to_rel, &new_ext);
                    let r = crate::doc_crypto::rebind_file_context_atomic(&path, &key, &old_ctx, &new_ctx).map_err(Into::into);
                    if r.is_ok() {
                        rebound.push(ReboundUndo::Standalone { path, key, old_ctx, new_ctx });
                    }
                    r
                }
                crate::doc_crypto::EnvelopeMode::Folder => {
                    if let Some(fid) = &info.folder_id
                        && let Some((vault_dir, vfid)) = self.enclosing_vault(k)
                        && vfid == *fid
                    {
                        let Some(fmk) = self.keys.with(|c| c.get(&crate::doc_crypto::KeyScope::Folder(fid.clone())).copied()) else {
                            rollback(rebound);
                            return Err(crate::doc_crypto::CryptoError::Locked(fid.clone()).into());
                        };
                        let fmk = crate::doc_crypto::Zeroizing::new(fmk);
                        let new_in_vault = path.strip_prefix(&vault_dir).ok().map(|r| crate::doc_crypto::normalize_rel(&r.to_string_lossy())).unwrap_or_else(|| to_rel.clone());
                        let old_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &info.rel, &info.orig_ext);
                        let new_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &new_in_vault, &new_ext);
                        let r = crate::doc_crypto::rebind_folder_file_context_atomic(&path, fid, &fmk, &old_ctx, &new_ctx).map_err(Into::into);
                        if r.is_ok() {
                            rebound.push(ReboundUndo::Folder { path, folder_id: fid.clone(), fmk, old_ctx, new_ctx });
                        }
                        r
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(e) = step {
                rollback(rebound);
                return Err(e);
            }
        }
        Ok(())
    }

    pub fn encrypt_doc(&mut self, id: &str, password: &str, params: crate::doc_crypto::KdfParams) -> Result<()> {
        let _lock = self.begin_write()?;
        self.ensure_unlocked(id)?;
        anyhow::ensure!(self.index.get(id).is_some_and(|m| m.folder.is_none() && m.kind.is_doc() && !m.read_only_file()), "该文档不支持加密");
        let path = self.path(id);
        let ctx = self.doc_context(id);
        let key = crate::doc_crypto::encrypt_file_atomic(&path, password, &ctx, params)?;
        self.keys.with(|c| c.unlock_document(id.to_string(), key));
        self.invalidate_parsed(Some(id));
        let _ = self.save_parsed();
        Ok(())
    }

    pub fn unlock_doc(&self, id: &str, password: &str) -> Result<()> {
        let path = self.path(id);
        let info = crate::doc_crypto::inspect_file(&path)?.ok_or(crate::doc_crypto::CryptoError::NotEncrypted)?;
        match info.mode {
            crate::doc_crypto::EnvelopeMode::Standalone => {
                let ctx = self.doc_context(id);
                let res = crate::doc_crypto::decrypt_file_to_memory(&path, password, Some(&ctx));
                let key = match res {
                    Ok((_plain, key)) => key,
                    Err(crate::doc_crypto::CryptoError::ContextMismatch { .. })
                        if info.doc_id == ctx.doc_id && crate::doc_crypto::is_sync_conflict_rel(&info.rel, &ctx.rel_path) =>
                    {
                        let stored_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &info.rel, &info.orig_ext);
                        let (_plain, key) = crate::doc_crypto::decrypt_file_to_memory(&path, password, Some(&stored_ctx))?;
                        let new_ctx = crate::doc_crypto::DocContext::new(&info.doc_id, &ctx.rel_path, &ctx.orig_ext);
                        let _ = crate::doc_crypto::rebind_file_context_atomic(&path, &key, &stored_ctx, &new_ctx);
                        key
                    }
                    Err(e) => return Err(e.into()),
                };
                self.keys.with(|c| c.unlock_document(id.to_string(), key));
                Ok(())
            }
            crate::doc_crypto::EnvelopeMode::Folder => {
                let (vault_dir, _) = self.enclosing_vault(id).ok_or_else(|| crate::doc_crypto::CryptoError::FolderManifestMissing(path.clone()))?;
                let (manifest, fmk) = crate::doc_crypto::unlock_folder_vault(&vault_dir, password)?;
                self.keys.with(|c| c.unlock_folder(manifest.folder_id, fmk));
                Ok(())
            }
        }
    }

    pub fn lock_doc(&self, id: &str) -> bool {
        let path = self.path(id);
        let removed = if let Ok(Some(info)) = crate::doc_crypto::inspect_file(&path) {
            match info.mode {
                crate::doc_crypto::EnvelopeMode::Standalone => self.keys.with(|c| {
                    c.lock(&crate::doc_crypto::KeyScope::Document(id.to_string()))
                        | c.lock(&crate::doc_crypto::KeyScope::Document(info.doc_id))
                }),
                crate::doc_crypto::EnvelopeMode::Folder => info.folder_id.is_some_and(|fid| {
                    self.keys.with(|c| c.lock(&crate::doc_crypto::KeyScope::Folder(fid)))
                }),
            }
        } else {
            self.keys.with(|c| c.lock(&crate::doc_crypto::KeyScope::Document(id.to_string())))
        };
        self.loaded.borrow_mut().remove(id);
        self.written.borrow_mut().remove(id);
        self.reads_as_gone(id);
        self.outside.borrow_mut().remove(id);
        removed
    }

    pub fn change_doc_password(&mut self, id: &str, old_password: &str, new_password: &str, params: crate::doc_crypto::KdfParams) -> Result<()> {
        let _lock = self.begin_write()?;
        self.ensure_unlocked(id)?;
        let path = self.path(id);
        let _info = crate::doc_crypto::inspect_file(&path)?.ok_or(crate::doc_crypto::CryptoError::NotEncrypted)?;
        let ctx = self.doc_context(id);
        let key = crate::doc_crypto::change_file_password_atomic(&path, old_password, new_password, Some(&ctx), params)?;
        self.keys.with(|c| c.unlock_document(id.to_string(), key));
        Ok(())
    }

    pub fn remove_doc_password(&mut self, id: &str, password: &str) -> Result<()> {
        let _lock = self.begin_write()?;
        self.ensure_unlocked(id)?;
        let path = self.path(id);
        let info = crate::doc_crypto::inspect_file(&path)?.ok_or(crate::doc_crypto::CryptoError::NotEncrypted)?;
        let ctx = self.doc_context(id);
        crate::doc_crypto::decrypt_file_permanently_atomic(&path, password, Some(&ctx))?;
        self.keys.with(|c| {
            c.lock(&crate::doc_crypto::KeyScope::Document(id.to_string()));
            c.lock(&crate::doc_crypto::KeyScope::Document(info.doc_id));
        });
        self.invalidate_parsed(Some(id));
        Ok(())
    }

    pub fn encrypt_folder(&mut self, id: Option<&str>, password: &str, params: crate::doc_crypto::KdfParams) -> Result<crate::doc_crypto::FolderOpReport> {
        let _lock = self.begin_write()?;
        self.ensure_open_folder(id)?;
        match id {
            Some(fid) => self.ensure_none_locked_in(fid)?,
            None => self.ensure_none_locked_in_root()?,
        }
        let dir = self.folder_dir(id).ok_or_else(|| anyhow::anyhow!("找不到文件夹"))?;
        crate::doc_crypto::check_no_nested_vault(&dir, Some(&self.top_dir))?;
        let folder_id = id.map(str::to_string).unwrap_or_else(|| self.key.clone());
        let (report, fmk) = crate::doc_crypto::encrypt_folder_recursive(&dir, &folder_id, password, params)?;
        let manifest = crate::doc_crypto::read_folder_manifest(&dir)?;
        self.keys.with(|c| c.unlock_folder(manifest.folder_id, fmk));
        self.invalidate_parsed(None);
        let _ = self.save_parsed();
        Ok(report)
    }

    pub fn unlock_folder(&self, id: Option<&str>, password: &str) -> Result<String> {
        let dir = self.folder_dir(id).ok_or_else(|| anyhow::anyhow!("找不到文件夹"))?;
        let (manifest, fmk) = crate::doc_crypto::unlock_folder_vault(&dir, password)?;
        let fid = manifest.folder_id.clone();
        self.keys.with(|c| c.unlock_folder(manifest.folder_id, fmk));
        Ok(fid)
    }

    pub fn lock_folder(&self, id: Option<&str>) -> bool {
        let Some(dir) = self.folder_dir(id) else { return false };
        let Ok(manifest) = crate::doc_crypto::read_folder_manifest(&dir) else { return false };
        let removed = self.keys.with(|c| c.lock(&crate::doc_crypto::KeyScope::Folder(manifest.folder_id)));
        self.loaded.borrow_mut().clear();
        self.written.borrow_mut().clear();
        if let Ok(mut s) = self.reads_as.lock() { s.clear(); }
        self.outside.borrow_mut().clear();
        removed
    }

    pub fn change_folder_password(&mut self, id: Option<&str>, old_password: &str, new_password: &str, params: crate::doc_crypto::KdfParams) -> Result<()> {
        let _lock = self.begin_write()?;
        self.ensure_open_folder(id)?;
        let dir = self.folder_dir(id).ok_or_else(|| anyhow::anyhow!("找不到文件夹"))?;
        let fmk = crate::doc_crypto::change_folder_password(&dir, old_password, new_password, params)?;
        let manifest = crate::doc_crypto::read_folder_manifest(&dir)?;
        self.keys.with(|c| c.unlock_folder(manifest.folder_id, fmk));
        Ok(())
    }

    pub fn remove_folder_password(&mut self, id: Option<&str>, password: &str) -> Result<crate::doc_crypto::FolderOpReport> {
        let _lock = self.begin_write()?;
        self.ensure_open_folder(id)?;
        match id {
            Some(fid) => self.ensure_none_locked_in(fid)?,
            None => self.ensure_none_locked_in_root()?,
        }
        let dir = self.folder_dir(id).ok_or_else(|| anyhow::anyhow!("找不到文件夹"))?;
        let manifest = crate::doc_crypto::read_folder_manifest(&dir)?;
        let report = crate::doc_crypto::decrypt_folder_recursive_permanently(&dir, password)?;
        self.keys.with(|c| c.lock(&crate::doc_crypto::KeyScope::Folder(manifest.folder_id)));
        self.invalidate_parsed(None);
        Ok(report)
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static DISK_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static SYNCED_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static DOC_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static AFTER_WALK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    pub(crate) static META_LOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(not(test))]
mod tests { thread_local!(pub static STAY_4: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }); thread_local!(pub static STAY_5: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }); }

#[cfg(test)]
mod tests {
    use super::*;

    thread_local!(pub static STAY_4: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    thread_local!(pub static STAY_5: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

    #[test]
    fn someone_new_gets_default_library_and_custom_path_persists() {
        let docs = crate::vfs::TestDir::new("fdl-test-docs");
        crate::vfs::create_dir_all(&docs).unwrap();
        assert_eq!(Store::default_in(&docs), docs.join("Oh My Notes"), "a new install");
        assert!(Store::needs_no_pointer(&docs.join("Oh My Notes"), &docs));
        crate::vfs::create_dir_all(docs.join("Oh My Note").join(INTERNAL)).unwrap();
        assert_eq!(Store::default_in(&docs), docs.join("Oh My Note"), "existing legacy default library preserved");
        assert!(Store::needs_no_pointer(&docs.join("Oh My Note"), &docs));
        crate::vfs::create_dir_all(docs.join("Oh My Notes").join(INTERNAL)).unwrap();
        assert_eq!(Store::default_in(&docs), docs.join("Oh My Notes"), "preferred default when present");
        let elsewhere = docs.join("Elsewhere");
        assert_eq!(Store::chosen(Some(elsewhere.clone()), || Store::default_in(&docs)), elsewhere, "library.json's place, whatever is in Documents");
        assert_eq!(Store::chosen(Some("relative".into()), || Store::default_in(&docs)), docs.join("Oh My Notes"), "a pointer that isn't a place: the default");
        assert!(!Store::needs_no_pointer(&elsewhere, &docs));
        let _ = crate::vfs::remove_dir_all(&docs);
    }

    struct Lib(crate::vfs::TestDir);

    impl Lib {
        fn new(name: &str) -> Self {
            let d = crate::vfs::TestDir::new(&format!("fdl-test-{name}"));
            Lib(d)
        }
        fn open(&self) -> Store {
            Store::open_at(self.0.to_path_buf()).unwrap()
        }
        fn index(&self) -> DiskIndex { meta::load(&self.0, &device().id, &mut vec![]).disk_index() }
        fn dev_file(&self, d: &str, item: &str) -> PathBuf {
            let own = meta::dir(&self.0).join(d);
            if own.fs_is_dir() { own.join(format!("{:02x}.json", meta::shard_of(item))) } else { meta::dir(&self.0).join(format!("{d}.json")) }
        }
        fn dev_items(&self, d: &str) -> serde_json::Value {
            let own = meta::dir(&self.0).join(d);
            if !own.fs_is_dir() { return reread(&meta::dir(&self.0).join(format!("{d}.json"))).unwrap_or(serde_json::json!({})) }
            let mut items = serde_json::Map::new();
            for e in crate::vfs::read_dir(&own).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name == "device.json" || !name.ends_with(".json") { continue }
                let v: serde_json::Value = reread(&e.path()).unwrap();
                items.extend(v["items"].as_object().cloned().unwrap_or_default());
            }
            serde_json::json!({ "items": items })
        }
        fn dev_text(&self, d: &str) -> String { serde_json::to_string_pretty(&self.dev_items(d)).unwrap() }
        fn meta_text(&self) -> String { self.dev_text(&device().id) }
        fn migrated(&self) -> Store {
            Store::migrate(&self.0).unwrap();
            self.open()
        }
    }

    impl Drop for Lib {
        fn drop(&mut self) {
            let _ = crate::vfs::remove_dir_all(&self.0);
            let _ = crate::vfs::remove_file(super::parsed_cache_path(&self.0, &library_key(&self.0)));
        }
    }

    fn doc(title: &str) -> Document {
        Document { title: crate::model::RichText::plain(title), ..Default::default() }
    }

    #[test]
    fn importing_files_does_not_walk_the_library() {
        let lib = Lib::new("import-walk");
        let mut store = lib.open();
        let folder = store.create_folder("imported", None).unwrap();
        for _ in 0..30 { store.create_from(&doc("background")).unwrap(); }
        DISK_LOOKUPS.with(|n| n.set(0));
        for _ in 0..10 {
            let id = store.create_from(&doc("page")).unwrap();
            store.set_parent(&id, Some(&folder)).unwrap();
        }
        let looked = DISK_LOOKUPS.with(|n| n.get());
        assert!(looked <= 20, "10 imports made {looked} disk checks, not O(N)");
    }

    fn doc_with(title: &str, body: &str) -> Document {
        let mut d = doc(title);
        d.blocks.push(crate::model::Block::text(body));
        d
    }

    #[test]
    fn folder_at_finds_or_makes_the_path() {
        let lib = Lib::new("folder-at");
        let mut s = lib.open();
        assert_eq!(s.folder_at(None, &[]).unwrap(), None);
        let inbox = s.create_folder("Inbox", None).unwrap();
        let quick = s.folder_at(None, &["Inbox", "Quick"]).unwrap().unwrap();
        assert_eq!(s.index[&quick].parent.as_deref(), Some(inbox.as_str()));
        assert!(lib.0.join("Inbox/Quick").is_dir());
        let folders = s.index.values().filter(|m| m.folder.is_some()).count();
        assert_eq!(s.folder_at(None, &["Inbox", "Quick"]).unwrap().as_deref(), Some(quick.as_str()));
        assert_eq!(s.folder_at(Some(&inbox), &["Quick"]).unwrap().as_deref(), Some(quick.as_str()));
        assert_eq!(s.index.values().filter(|m| m.folder.is_some()).count(), folders);
        let odd = s.folder_at(None, &["a:b"]).unwrap();
        assert_eq!(s.folder_at(None, &["a:b"]).unwrap(), odd);
    }

    #[test]
    fn automatic_sort_new_page_keeps_the_hand_order() {
        let lib = Lib::new("sort-hand-order");
        let mut s = lib.open();
        let folder = s.create_folder("项目", None).unwrap();
        s.create_from_in(&doc("a"), Some(&folder)).unwrap();
        s.create_from_in(&doc("b"), Some(&folder)).unwrap();
        let hand = |s: &mut Store| s.list().into_iter()
            .filter(|e| e.meta.parent.as_deref() == Some(folder.as_str()))
            .map(|e| (e.id, e.meta.order)).collect::<Vec<_>>();
        let before = hand(&mut s);
        assert_eq!(before.len(), 2);
        assert!(before.iter().all(|(_, order)| *order > 0));
        s.set_place_by_hand(false);
        let new = s.create_from_in(&doc("c"), Some(&folder)).unwrap();
        let after = hand(&mut s);
        let untouched = after.iter().filter(|(id, _)| *id != new).cloned().collect::<Vec<_>>();
        assert_eq!(untouched, before);
        assert_eq!(after.iter().find(|(id, _)| *id == new).unwrap().1, 0);
    }

    #[test]
    fn switching_documents_writes_view_state_later() {
        let lib = Lib::new("view-state");
        let mut s = lib.open();
        let id = s.create_from(&doc_with("one", "alpha")).unwrap();
        s.index.get_mut(&id).unwrap().opened = 1;
        s.save_index().unwrap();
        let opened_on_disk = || lib.open().list().into_iter().find(|e| e.id == id).unwrap().meta.opened;
        s.touch(&id);
        s.remember_scroll(&id, Some((3, 12.)));
        assert_eq!(opened_on_disk(), 1);
        assert_eq!(lib.open().scroll_top(&id), None);
        assert_eq!(s.scroll_top(&id), Some((3, 12.)));
        assert!(s.list().iter().find(|e| e.id == id).unwrap().meta.opened > 1);
        s.flush_view_state().unwrap();
        assert!(opened_on_disk() > 1);
        assert_eq!(lib.open().scroll_top(&id), Some((3, 12.)));
        s.remember_scroll(&id, None);
        drop(s);
        assert_eq!(lib.open().scroll_top(&id), None);
    }

    #[test]
    fn local_history_off_writes_no_versions_and_clearing_removes_them() {
        crate::objects::snapshots(|| {
            let lib = Lib::new("history-off");
            let mut s = lib.open();
            let id = s.create_from(&doc_with("first", "alpha")).unwrap();
            s.load_for_edit(&id, false).unwrap();
            s.save(&id, &doc_with("second", "beta")).unwrap();
            assert_eq!(s.versions(&id).len(), 1);
            let mut v = s.settings();
            v.set_keeps_history(false);
            s.save_settings(&v).unwrap();
            assert!(!lib.open().settings().keeps_history());
            s.save(&id, &doc_with("third", "gamma")).unwrap();
            s.keep_version(&id, "outside", true);
            assert!(s.save_version_now(&id).is_err());
            let name = s.versions(&id)[0].name.clone();
            s.restore_version(&id, &name).unwrap();
            assert_eq!(s.versions(&id).len(), 1);
            assert_eq!(s.history_usage().0, 1);
            s.clear_history().unwrap();
            assert!(s.versions(&id).is_empty());
            assert_eq!(s.history_usage(), (0, 0));
            assert!(!lib.0.join(".ohmynote").join("history").fs_exists());
            let mut v = s.settings();
            v.set_keeps_history(true);
            s.save_settings(&v).unwrap();
            assert_eq!(s.settings().local_history, None);
            s.save_version_now(&id).unwrap();
            assert_eq!(s.versions(&id).len(), 1);
        })
    }

    #[test]
    fn the_object_store_keeps_what_was_read_and_left() {
        let lib = Lib::new("objects-488");
        let mut s = lib.open();
        let id = s.create_from(&doc_with("note", "first")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("note", "second")).unwrap();
        s.save(&id, &doc_with("note", "third")).unwrap();
        let text = |s: &Store, v: &crate::versions::Version| s.version_text(&id, &v.name).unwrap();
        let has = |s: &Store, body: &str| s.versions(&id).iter().any(|v| text(s, v).contains(body));
        assert!(has(&s, "first"));
        s.forget_loaded(&id);
        assert!(has(&s, "third"), "left: what was written here last");
        crate::vfs::write(s.path(&id), docxml::serialize(&coloured("note", "from the other device"))).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("note", "fourth")).unwrap();
        assert!(has(&s, "from the other device"));
        s.save_version_now(&id).unwrap();
        assert!(text(&s, &s.versions(&id)[0]).contains("fourth"));
        assert!(!s.save_version_now(&id).unwrap());
        let first = s.versions(&id).into_iter().find(|v| text(&s, v).contains("first")).unwrap();
        s.set_version_label(&id, &first.name, Some("初稿")).unwrap();
        assert_eq!(s.versions(&id).into_iter().find(|v| v.name == first.name).unwrap().label.as_deref(), Some("初稿"));
        assert!(s.restore_version(&id, &first.name).unwrap().plain_text().contains("first"));
        assert!(has(&s, "from the other device"));
        assert!(!lib.0.join(".ohmynote/history").fs_exists());
    }

    #[test]
    fn creation_state_is_preserved_and_retention_prunes_by_duration() {
        for use_snapshots in [true, false] {
            let run = || {
                let lib = Lib::new(if use_snapshots { "retention-snap" } else { "retention-obj" });
                let mut s = lib.open();
                assert_eq!(s.history_retention_days(), 0);
                let id = s.create_from(&doc_with("Plan", "created-body")).unwrap();
                s.save(&id, &doc_with("Plan", "edited-immediately")).unwrap();
                let has = |s: &Store, needle: &str| s.versions(&id).iter().any(|v| s.version_text(&id, &v.name).unwrap().contains(needle));
                assert!(has(&s, "created-body"));
                let md = s.create_markdown(&Document::default(), "").unwrap();
                s.save(&md, &doc_with("Notes", "first-md")).unwrap();
                assert!(!s.versions(&md).is_empty());
                let now = crate::time::now_ms();
                let day = crate::versions::DAY_MS;
                if use_snapshots {
                    let aged = s.create_from(&doc_with("Aged", "latest")).unwrap();
                    let has_aged = |s: &Store, needle: &str| s.versions(&aged).iter().any(|v| s.version_text(&aged, &v.name).unwrap().contains(needle));
                    for i in 0..35u64 {
                        let ms = now.saturating_sub((40 - i) * day);
                        crate::versions::snapshot(&s.history_base(), &aged, "xml", &docxml::serialize(&doc_with("Aged", &format!("snap-{i}"))), ms, 0, true).unwrap();
                    }
                    assert_eq!(s.versions(&aged).len(), 35);
                    let keep_old = s.versions(&aged).into_iter().find(|v| s.version_text(&aged, &v.name).unwrap().contains("snap-0")).unwrap();
                    s.set_version_label(&aged, &keep_old.name, Some("初版")).unwrap();
                    s.set_history_retention_days(7).unwrap();
                    assert_eq!(s.history_retention_days(), 7);
                    assert!(has_aged(&s, "snap-0"));
                    assert!(!has_aged(&s, "snap-1"));
                    assert!(has_aged(&s, "snap-34"));
                    s.set_history_retention_days(0).unwrap();
                    assert_eq!(s.history_retention_days(), 0);
                } else {
                    let old_xml = docxml::serialize(&doc_with("Plan", "ancient-obj"));
                    let named_xml = docxml::serialize(&doc_with("Plan", "named-obj"));
                    let d = device();
                    let o = crate::objects::Objects::at(&lib.0, &lib.0.join(INTERNAL), &d.id, &d.label());
                    let rel = s.rel_of(&id).unwrap();
                    o.seal().unwrap();
                    o.record(&[(rel.clone(), Some(old_xml.into_bytes()))], &|_| String::new(), now - 40 * day).unwrap();
                    o.seal().unwrap();
                    let c_named = o.record(&[(rel.clone(), Some(named_xml.into_bytes()))], &|_| String::new(), now - 35 * day).unwrap().unwrap();
                    o.name(&c_named, Some("初版")).unwrap();
                    o.seal().unwrap();
                    o.record(&[(rel, Some(docxml::serialize(&doc_with("Plan", "recent-obj")).into_bytes()))], &|_| String::new(), now - 2 * day).unwrap();
                    o.seal().unwrap();
                    assert!(has(&s, "ancient-obj") && has(&s, "named-obj") && has(&s, "recent-obj"));
                    s.set_history_retention_days(7).unwrap();
                    assert_eq!(s.history_retention_days(), 7);
                    assert!(!has(&s, "ancient-obj"));
                    assert!(has(&s, "named-obj"));
                    assert!(has(&s, "recent-obj"));
                    s.set_history_retention_days(0).unwrap();
                    assert_eq!(s.history_retention_days(), 0);
                }
            };
            if use_snapshots { crate::objects::snapshots(run); } else { run(); }
        }
        let legacy: Settings = serde_json::from_str(r#"{"history_limit":15,"trash_days":14}"#).unwrap();
        assert_eq!(legacy.history_limit, Some(15));
        assert_eq!(legacy.history_retention_days(), 0);
        assert_eq!(legacy.trash_days(), 14);
    }

    #[test]
    fn old_snapshots_are_imported_and_space_is_reclaimed() {
        let lib = Lib::new("objects-import");
        let id = crate::objects::snapshots(|| {
            let mut s = lib.open();
            let id = s.create_from(&doc_with("note", "v0")).unwrap();
            s.load_for_edit(&id, false).unwrap();
            for (i, ms) in [(1, 1000u64), (2, 2000), (3, 3000)] {
                crate::versions::snapshot(&s.history_base(), &id, "xml", &docxml::serialize(&doc_with("note", &format!("old{i}"))), ms, 0, true).unwrap();
            }
            let n = s.versions(&id)[1].name.clone();
            s.set_version_label(&id, &n, Some("留着")).unwrap();
            id
        });
        let mut s = lib.open();
        let text = |s: &Store, v: &crate::versions::Version| s.version_text(&id, &v.name).unwrap();
        assert!(s.versions(&id).iter().all(|v| super::object_commit(&v.name).is_none()));
        s.create_from(&doc_with("other", "x")).unwrap();
        let vs = s.versions(&id);
        assert!(vs.iter().all(|v| super::object_commit(&v.name).is_some()), "all from the store: {:?}", vs.iter().map(|v| &v.name).collect::<Vec<_>>());
        assert!(["old1", "old2", "old3"].iter().all(|b| vs.iter().any(|v| text(&s, v).contains(b))));
        assert_eq!(vs.iter().filter(|v| v.label.as_deref() == Some("留着")).count(), 1);
        drop(s);
        let mut s = lib.open();
        assert_eq!(s.versions(&id).len(), vs.len());
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("renamed", "v1")).unwrap();
        assert!(s.versions(&id).iter().any(|v| text(&s, v).contains("old1")));
        let d = device();
        let o = crate::objects::Objects::at(&lib.0, &lib.0.join(INTERNAL), &d.id, &d.label());
        o.commit_pending(&|_| String::new(), crate::time::now_ms()).unwrap();
        assert!(o.prune(7, crate::time::now_ms()).unwrap() > 0);
        let left: Vec<String> = s.versions(&id).iter().map(|v| text(&s, v)).collect();
        assert!(left.iter().any(|t| t.contains("old2")), "named: {left:?}");
        assert!(!left.iter().any(|t| t.contains("old1") || t.contains("old3")), "{left:?}");
    }

    #[test]
    fn saves_are_recorded_in_the_folders_object_store_unless_history_is_off() {
        let lib = Lib::new("objects");
        let d = device();
        let o = crate::objects::Objects::at(&lib.0, &lib.0.join(INTERNAL), &d.id, &d.label());
        let mut s = lib.open();
        let id = s.create_from(&doc_with("first", "alpha")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("second", "beta")).unwrap();
        drop(s);
        let log = o.log();
        assert_eq!(log[0].1.message, crate::objects::BASELINE);
        assert!(log.len() >= 2);
        let rel = |c: &str| { use crate::git_export::Source; o.files(c).unwrap().into_keys().filter(|p| p.ends_with(".xml") || p.ends_with(".md")).collect::<Vec<_>>() };
        assert!(!rel(&log.last().unwrap().0).is_empty());
        assert!(crate::objects::usage(&lib.0.join(INTERNAL)) > 0);
        let mut s = lib.open();
        let mut v = s.settings();
        v.set_keeps_history(false);
        s.save_settings(&v).unwrap();
        let n = o.log().len();
        s.load_for_edit(&id, false).unwrap();
        s.save(&id, &doc_with("third", "gamma")).unwrap();
        drop(s);
        assert_eq!(o.log().len(), n);
        assert!(o.head_file(None).pending.is_empty());
        let s = lib.open();
        s.clear_history().unwrap();
        assert!(!lib.0.join(INTERNAL).join(crate::objects::DIR).fs_exists());
    }

    #[test]
    fn a_page_rewritten_from_a_folder_table_keeps_its_version() {
        let lib = Lib::new("rewrite-text");
        let mut s = lib.open();
        let id = s.create_markdown(&doc_with("三体", "正文"), "---\n评分: 5\n---\n").unwrap();
        let before = crate::vfs::read_to_string(s.path(&id)).unwrap();
        assert!(!s.rewrite_text(&id, |t| Some(t.to_string())).unwrap());
        assert!(s.versions(&id).is_empty());
        assert!(s.rewrite_text(&id, |t| Some(t.replace("评分: 5", "评分: 4"))).unwrap());
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), before.replace("评分: 5", "评分: 4"));
        let v = s.versions(&id);
        assert_eq!(v.len(), 1);
        assert_eq!(s.version_text(&id, &v[0].name).unwrap(), before);
    }

    #[test]
    fn saves_keep_previous_versions_and_follow_the_trash() {
        crate::objects::snapshots(|| {
            let lib = Lib::new("versions");
            let mut s = lib.open();
            let id = s.create_from(&doc_with("first", "alpha")).unwrap();
            s.load_for_edit(&id, false).unwrap();
            s.save(&id, &doc_with("second", "beta")).unwrap();
            assert_eq!(s.versions(&id).len(), 1);
            assert!(lib.0.join(".ohmynote").join("history").join(&id).fs_is_dir());
            assert_eq!(s.list().iter().map(|e| e.id.clone()).collect::<Vec<_>>(), std::slice::from_ref(&id));
            let name = s.versions(&id)[0].name.clone();
            assert_eq!(s.version_text(&id, &name).unwrap(), docxml::serialize(&doc_with("first", "alpha")));
            s.save(&id, &doc_with("second", "beta")).unwrap();
            assert_eq!(s.versions(&id).len(), 1);
            let d = s.version_diff(&id, &name, None).unwrap();
            assert!(d.iter().any(|l| l.text == "alpha" && l.kind == crate::diff::Kind::Removed));
            assert!(d.iter().any(|l| l.text == "beta" && l.kind == crate::diff::Kind::Added));
            s.save_version_now(&id).unwrap();
            let v = s.versions(&id);
            assert_eq!(v.len(), 2);
            assert!(!s.save_version_now(&id).unwrap());
            assert_eq!(s.versions(&id).len(), 2);
            let d = s.version_diff(&id, &v[0].name, Some(&v[1].name)).unwrap();
            assert!(d.iter().any(|l| l.text == "alpha" && l.kind == crate::diff::Kind::Removed));
            assert!(d.iter().any(|l| l.text == "beta" && l.kind == crate::diff::Kind::Added));
            let d = s.version_diff(&id, &v[1].name, Some(&v[0].name)).unwrap();
            assert!(d.iter().any(|l| l.text == "alpha" && l.kind == crate::diff::Kind::Removed));
            assert!(d.iter().any(|l| l.text == "beta" && l.kind == crate::diff::Kind::Added));
            let restored = s.restore_version(&id, &name).unwrap();
            assert_eq!(restored.title.text, "first");
            s.save(&id, &restored).unwrap();
            assert!(s.versions(&id).len() >= 2);
            s.delete(&id, None).unwrap();
            assert!(s.versions(&id).is_empty());
            assert!(lib.0.join(".ohmynote").join("history-trash").join(&id).fs_is_dir());
            s.restore(&id).unwrap();
            assert!(!s.versions(&id).is_empty());
            s.delete(&id, None).unwrap();
            s.purge(&id).unwrap();
        })
    }

    #[test]
    fn unused_assets_sweep_reads_the_old_layout() {
        let d = crate::vfs::TestDir::new("fdl-test-unused");
        std::fs::create_dir_all(d.join("docs")).unwrap();
        std::fs::create_dir_all(d.join("trash")).unwrap();
        std::fs::create_dir_all(d.join("assets")).unwrap();
        std::fs::write(d.join("format.json"), "{}").unwrap();
        std::fs::write(d.join("docs/a.xml"), "<title>A</title><img src=\"assets/used.png\"/>").unwrap();
        std::fs::write(d.join("docs/a.xml.bak"), "<title>A</title><img src=\"assets/bak-only.png\"/>").unwrap();
        std::fs::write(d.join("trash/b.xml"), "trash-only.png").unwrap();
        std::fs::write(d.join("assets/used.png"), b"12345").unwrap();
        std::fs::write(d.join("assets/bak-only.png"), b"12").unwrap();
        std::fs::write(d.join("assets/trash-only.png"), b"123").unwrap();
        std::fs::write(d.join("assets/lonely.png"), b"1234567").unwrap();
        std::fs::write(d.join("assets/.hidden.png"), b"1").unwrap();
        let unused = Store::unused_assets_at(d.to_path_buf(), vec![], vec![]).unwrap();
        assert_eq!(unused, vec![("lonely.png".to_string(), 7)]);
        assert_eq!(Store::remove_unused_assets(&d, &unused.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()), 1);
        assert!(!d.join("assets/lonely.png").exists());
        assert!(removed(&d.join("removed-assets")).join("lonely.png").exists());
        assert!(d.join("assets/used.png").exists() && d.join("assets/trash-only.png").exists() && d.join("assets/bak-only.png").exists());
        assert_eq!(Store::remove_unused_assets(&d, &["../escape.png".into(), "no-such.png".into(), ".hidden.png".into()]), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn file_history_ignores_external_creations() {
        let lib = Lib::new("file-journal");
        let mut local = lib.open();
        let mut other = lib.open();
        let journal = local.track_file_changes();
        let external = other.create_from(&doc("external")).unwrap();
        let own = local.create_folder("own", None).unwrap();
        local.list();
        let changes = journal.take();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].id, own);
        local.apply_file_history(&changes, false).unwrap();
        assert!(local.list().iter().any(|e| e.id == external));
        assert_eq!(local.load(&external).unwrap().title.text, "external");
        local.apply_file_history(&changes, true).unwrap();
        assert!(local.list().iter().any(|e| e.id == own));
    }

    #[test]
    fn tree_history_uses_fresh_disk_positions() {
        let lib = Lib::new("tree-journal");
        let mut local = lib.open();
        let a = local.create_folder("a", None).unwrap();
        let b = local.create_folder("b", None).unwrap();
        let page = local.create_from(&doc("page")).unwrap();
        let mut other = lib.open();
        other.set_parent(&page, Some(&a)).unwrap();
        let journal = local.track_file_changes();
        local.set_parent(&page, Some(&b)).unwrap();
        let changes = journal.take();
        local.apply_file_history(&changes, false).unwrap();
        assert_eq!(local.index[&page].parent.as_ref(), Some(&a));
    }

    #[test]
    fn a_board_written_outside_is_taken_in() {
        let lib = Lib::new("board-outside");
        let mut s = lib.open();
        let b = crate::whiteboard::Board::from_file(include_str!("../tests/fixtures/board/all-elements.excalidraw")).unwrap();
        let id = s.create_board_in("草图", &b, None).unwrap();
        let file = lib.0.join("草图.excalidraw");
        let d = s.load_for_edit(&id, false).unwrap();
        s.save(&id, &d).unwrap();
        assert!(s.refresh_external(&id).unwrap().is_none());
        let mut more = crate::whiteboard::board_of(&d).unwrap().clone();
        let mut shape = more.elements[0].clone();
        shape.id = "from-agent".into();
        more.elements.push(shape);
        let written = more.file_json();
        crate::vfs::write(&file, &written[..written.len() / 2]).unwrap();
        assert!(s.refresh_external(&id).is_err());
        crate::vfs::write(&file, "").unwrap();
        assert!(s.refresh_external(&id).is_err());
        crate::vfs::write(&file, &written).unwrap();
        let got = s.refresh_external(&id).unwrap().expect("taken in");
        assert!(crate::whiteboard::board_of(&got).unwrap().elements.iter().any(|e| e.id == "from-agent"));
        assert!(s.refresh_external(&id).unwrap().is_none(), "taken in once");
        crate::vfs::write(&file, b.file_json()).unwrap();
        let mut mine = got.clone();
        let crate::model::BlockKind::Board(bd) = &mut mine.blocks[0].kind else { panic!("not a board") };
        std::sync::Arc::make_mut(bd).elements.clear();
        assert!(s.save_editor(&id, &mine).is_err());
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), b.file_json(), "the outside version is left as it was");
    }

    #[test]
    fn a_board_is_a_file_of_its_own() {
        let lib = Lib::new("board");
        let mut s = lib.open();
        let folder = s.create_folder("草图", None).unwrap();
        let b = crate::whiteboard::Board::from_file(include_str!("../tests/fixtures/board/all-elements.excalidraw")).unwrap();
        let id = s.create_board_in("流程", &b, Some(&folder)).unwrap();
        let file = lib.0.join("草图/流程.excalidraw");
        let text = crate::vfs::read_to_string(&file).unwrap();
        assert!(text.starts_with("{\n  \"type\": \"excalidraw\""));
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert_eq!((e.meta.kind, e.title.as_str(), e.meta.parent.as_deref()), (DocKind::Board, "流程", Some(folder.as_str())));
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(d.title.text, "流程");
        let crate::model::BlockKind::Board(bd) = &mut d.blocks[0].kind else { panic!("not a board") };
        std::sync::Arc::make_mut(bd).elements[0].opacity = 50.;
        d.title = crate::model::RichText::plain("流程图");
        s.save(&id, &d).unwrap();
        let file = lib.0.join("草图/流程图.excalidraw");
        assert!(file.fs_is_file() && !lib.0.join("草图/流程.excalidraw").fs_exists());
        assert!(!crate::vfs::read_to_string(&file).unwrap().contains("流程图"));
        let mut s = lib.open();
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert_eq!((e.meta.kind, e.title.as_str()), (DocKind::Board, "流程图"));
        let again = s.load(&id).unwrap();
        let kinds = |d: &Document| d.blocks.iter().map(|b| b.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(&again), kinds(&d));
        assert_eq!(crate::whiteboard::write_file(&again), crate::vfs::read_to_string(&file).unwrap());
        s.delete(&id, None).unwrap();
        assert!(lib.0.join(".ohmynote/trash").join(format!("{id}.excalidraw")).fs_is_file());
        assert_eq!(s.list_trash()[0].title, "流程图");
        s.restore(&id).unwrap();
        assert!(file.fs_is_file());
        assert_eq!(kinds(&s.load(&id).unwrap()), kinds(&d));
    }

    #[test]
    fn index_keeps_entries_of_unknown_kinds() {
        let lib = Lib::new("foreign");
        let mut s = lib.open();
        let (id, doc) = s.create().unwrap();
        let folder = s.create_folder("草图", None).unwrap();
        crate::vfs::write(lib.0.join("草图/新东西.future"), "{}").unwrap();
        let newer = Device { id: "newer".into(), ..Default::default() };
        meta::commit(&lib.0, &newer, &Default::default(), vec![("keep-me".into(), "path".into(), "草图/新东西.future".into()), ("keep-me".into(), "pinned".into(), true.into())], &mut vec![]).unwrap();
        let entry = |key: &str| lib.index().get(key).map(|a| (a.id.clone(), a.pinned));
        assert!(s.list().iter().all(|e| e.id != "keep-me"));
        s.save(&id, &doc).unwrap();
        assert_eq!(entry("草图/新东西.future"), Some(("keep-me".into(), true)));
        s.rename(&folder, "图").unwrap();
        assert_eq!((entry("草图/新东西.future"), entry("图/新东西.future")), (None, Some(("keep-me".into(), true))));
    }

    #[test]
    fn an_open_board_survives_a_build_that_drops_it() {
        let lib = Lib::new("dropped");
        STAY_4.with(|k| k.set(true));
        let mut s = lib.open();
        let b = crate::whiteboard::Board::from_file(include_str!("../tests/fixtures/board/all-elements.excalidraw")).unwrap();
        let id = s.create_board_in("流程", &b, None).unwrap();
        let mut d = s.load_for_edit(&id, false).unwrap();
        let index = lib.0.join(".ohmynote/index.json");
        let rewrite = |f: &dyn Fn(&mut DiskIndex)| {
            let mut disk: DiskIndex = serde_json::from_slice(&crate::vfs::read(&index).unwrap()).unwrap();
            f(&mut disk);
            crate::vfs::write(&index, serde_json::to_vec(&disk).unwrap()).unwrap();
        };
        let edit = |d: &mut Document, o: f64| { let crate::model::BlockKind::Board(bd) = &mut d.blocks[0].kind else { panic!("not a board") }; std::sync::Arc::make_mut(bd).elements[0].opacity = o; };
        rewrite(&|disk| { disk.remove("流程.excalidraw"); });
        edit(&mut d, 50.);
        s.save(&id, &d).unwrap();
        rewrite(&|disk| { disk.get_mut("流程.excalidraw").unwrap().id = "found-again".into(); });
        edit(&mut d, 40.);
        s.save(&id, &d).unwrap();
        let ids: Vec<String> = s.list().into_iter().filter(|e| e.meta.kind == DocKind::Board).map(|e| e.id).collect();
        assert_eq!(ids, vec![id.clone()]);
        assert_eq!(crate::whiteboard::write_file(&s.load(&id).unwrap()), crate::vfs::read_to_string(lib.0.join("流程.excalidraw")).unwrap());
    }

    #[test]
    fn table_nowrap_only_written_when_set() {
        let m = Meta { table_widths: vec![vec![120., 80.]], folds: vec!["ab".into()], ..Default::default() };
        let old = serde_json::to_string(&Attached::of("x", &m)).unwrap();
        assert!(!old.contains("table_nowrap"), "{old}");
        let back: Attached = serde_json::from_str(&old).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), old);
        let m = Meta { table_nowrap: vec![vec![], vec![false, true]], ..m };
        let new = serde_json::to_string(&Attached::of("x", &m)).unwrap();
        let back: Attached = serde_json::from_str(&new).unwrap();
        assert_eq!(back.meta().table_nowrap, m.table_nowrap);
        assert_eq!(serde_json::to_string(&back).unwrap(), new);
    }

    #[test]
    fn an_html_file_is_read_and_never_written() {
        let lib = Lib::new("html-page");
        let html = "<!doctype html><html><head><title>Spec</title><script>x()</script></head><body><h1>概览</h1><p>正文</p></body></html>";
        let s = lib.open();
        crate::vfs::write(lib.0.join("设计.html"), html).unwrap();
        crate::vfs::write(lib.0.join("pom.xml"), "<project></project>").unwrap();
        drop(s);
        let mut s = lib.open();
        let list = s.list();
        assert!(!list.iter().any(|e| e.title == "pom"));
        let e = list.into_iter().find(|e| e.title == "设计").expect("listed by its file's name");
        assert!(e.meta.html() && e.meta.named_by_file() && s.is_html(&e.id));
        let id = e.id;
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!((d.title.text.as_str(), d.blocks[0].text.text.as_str(), d.blocks.len()), ("设计", "概览", 2));
        d.blocks[0].text = crate::model::RichText::plain("改了");
        assert!(s.save(&id, &d).is_err() && s.save_version_now(&id).is_err() && s.convert(&id, true).is_err());
        assert_eq!(crate::vfs::read_to_string(lib.0.join("设计.html")).unwrap(), html);
        s.rename(&id, "说明").unwrap();
        assert!(!lib.0.join("设计.html").fs_exists());
        assert_eq!(crate::vfs::read_to_string(lib.0.join("说明.html")).unwrap(), html, "renamed, as it was");
        assert!(s.versions(&id).is_empty());
    }

    #[test]
    fn an_obsidian_base_is_a_table_page_never_written() {
        let lib = Lib::new("obsidian-base");
        let text = "views:\n  - type: table\n    name: 全部\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("书单.base"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let e = s.list().into_iter().find(|e| e.title == "书单").expect("listed by its file's name");
        assert!(e.meta.obsidian_base() && e.meta.read_only_file() && !e.meta.html() && e.meta.named_by_file());
        let id = e.id;
        let d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::DataTable(t) = &d.blocks[0].kind else { panic!("a table block") };
        assert_eq!(t.src, "书单.base");
        assert!(s.save(&id, &d).is_err() && s.save_version_now(&id).is_err() && s.convert(&id, true).is_err());
        s.rename(&id, "读书").unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("读书.base")).unwrap(), text);
    }

    fn embedded_table(doc: &Document) -> &crate::table::TableRef {
        let crate::model::BlockKind::DataTable(t) = &doc.blocks[0].kind else { panic!("a table block") };
        t
    }

    #[test]
    fn table_embed_follows_renames_and_moves_until_the_page_saves() {
        let lib = Lib::new("table-embed-move");
        let mut s = lib.open();
        let base = crate::table::Base::blank_named(0, "Tasks", "Name");
        let table = s.create_table_in("Tasks", &base, None).unwrap();
        let mut page = crate::table::file_doc("Project", "Tasks.sqlite");
        let crate::model::BlockKind::DataTable(t) = &mut page.blocks[0].kind else { unreachable!() };
        t.doc_id = Some(table.clone());
        let id = s.create_from(&page).unwrap();
        let path = s.file_path(&id).unwrap();
        let before = crate::vfs::read_to_string(&path).unwrap();
        let open = s.load_for_edit(&id, false).unwrap();

        s.rename(&table, "Work").unwrap();
        assert_eq!(embedded_table(&s.load(&id).unwrap()).src, "Work.sqlite");
        let folder = s.create_folder("Archive", None).unwrap();
        s.set_parent(&table, Some(&folder)).unwrap();
        let replacement = crate::table::Base::blank_named(0, "Replacement", "Name");
        s.create_table_in("Tasks", &replacement, None).unwrap();
        let loaded = s.load(&id).unwrap();
        let t = embedded_table(&loaded);
        assert_eq!(t.doc_id.as_deref(), Some(table.as_str()));
        assert_eq!(t.src, "Archive/Work.sqlite");
        assert_eq!(crate::table::sqlite::load(&lib.0.join(&t.src)).unwrap().tables[0].name, "Tasks");
        assert_eq!(crate::vfs::read_to_string(&path).unwrap(), before, "moving the table does not save the page");
        assert!(s.versions(&id).is_empty());

        s.save(&id, &open).unwrap();
        let saved = crate::vfs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("doc-id=\"{table}\" src=\"Archive/Work.sqlite\"")), "{saved}");
        s.forget_loaded(&id);
        assert!(s.versions(&id).is_empty(), "refreshing only the fallback does not make a version");
        assert_eq!(embedded_table(&lib.open().load(&id).unwrap()), t);
    }

    #[test]
    fn table_embed_follows_a_filesystem_move_after_reopening() {
        let lib = Lib::new("table-embed-external-move");
        let mut s = lib.open();
        let base = crate::table::Base::blank_named(0, "Tasks", "Name");
        let table = s.create_table_in("Tasks", &base, None).unwrap();
        let page = s.create_from(&crate::table::file_doc("Project", "Tasks.sqlite")).unwrap();
        let before = crate::vfs::read_to_string(s.file_path(&page).unwrap()).unwrap();
        assert_eq!(embedded_table(&docxml::parse(&before).unwrap()).doc_id.as_deref(), Some(table.as_str()));
        s.list();
        drop(s);

        crate::vfs::create_dir_all(lib.0.join("Archive")).unwrap();
        crate::vfs::rename(lib.0.join("Tasks.sqlite"), lib.0.join("Archive/Work.sqlite")).unwrap();
        let mut s = lib.open();
        s.list();
        let doc = s.load(&page).unwrap();
        let t = embedded_table(&doc);
        assert_eq!(t.doc_id.as_deref(), Some(table.as_str()));
        assert_eq!(t.src, "Archive/Work.sqlite");
        assert_eq!(s.file_path(&table), Some(lib.0.join("Archive/Work.sqlite")));
        assert_eq!(crate::vfs::read_to_string(s.file_path(&page).unwrap()).unwrap(), before);
    }

    #[test]
    fn table_embed_upgrades_a_legacy_path_but_keeps_page_assets_path_only() {
        let lib = Lib::new("table-embed-legacy");
        let mut s = lib.open();
        let base = crate::table::Base::blank_named(0, "Tasks", "Name");
        crate::table::sqlite::create(&lib.0.join("Tasks.sqlite"), &base).unwrap();
        crate::vfs::create_dir_all(Store::assets_in(&lib.0)).unwrap();
        crate::table::sqlite::create(&Store::assets_in(&lib.0).join("Private.sqlite"), &base).unwrap();
        let xml = "<title>Project</title>\n<datatable src=\"Tasks.sqlite\" height=\"420\"/>\n<datatable src=\".assets/Private.sqlite\" height=\"420\"/>\n";
        let path = lib.0.join("Project.xml");
        crate::vfs::write(&path, xml).unwrap();
        s.list();
        let table = s.ids_at("Tasks.sqlite").pop().unwrap();
        let id = s.ids_at("Project.xml").pop().unwrap();
        let mut doc = s.load_for_edit(&id, false).unwrap();
        assert_eq!(embedded_table(&doc).doc_id.as_deref(), Some(table.as_str()));
        assert_eq!(crate::vfs::read_to_string(&path).unwrap(), xml);
        doc.blocks.push(crate::model::Block::text("An ordinary edit"));
        s.save(&id, &doc).unwrap();
        let saved = crate::vfs::read_to_string(&path).unwrap();
        assert!(saved.contains(&format!("doc-id=\"{table}\" src=\"Tasks.sqlite\"")), "{saved}");
        assert!(saved.contains("<datatable src=\".assets/Private.sqlite\""), "{saved}");
        assert!(!s.versions(&id).is_empty(), "an ordinary edit still keeps the previous version");
    }

    #[test]
    fn table_embed_falls_back_without_replacing_an_unknown_id() {
        let lib = Lib::new("table-embed-fallback");
        let mut s = lib.open();
        let base = crate::table::Base::blank_named(0, "Tasks", "Name");
        s.create_table_in("Tasks", &base, None).unwrap();
        let xml = "<title>Project</title>\n<datatable doc-id=\"another-device\" src=\"Tasks.sqlite\" height=\"420\"/>\n";
        let doc = docxml::parse(xml).unwrap();
        let id = s.create_from(&doc).unwrap();
        let t = s.load(&id).unwrap();
        assert_eq!(embedded_table(&t), embedded_table(&doc));
        assert_eq!(crate::table::sqlite::load(&lib.0.join(&embedded_table(&t).src)).unwrap().tables[0].name, "Tasks");
        assert_eq!(crate::vfs::read_to_string(s.file_path(&id).unwrap()).unwrap(), xml);
    }

    #[test]
    fn markdown_table_nowrap_survives_reopening() {
        let lib = Lib::new("md-nowrap");
        let text = "| a | b |\n| --- | --- |\n| 1 | 2 |\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("T.md"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "T").unwrap().id;
        let mut d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::Table(t) = &mut d.blocks[0].kind else { panic!() };
        t.set_nowrap([1], true);
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("T.md")).unwrap(), text);
        drop(s);
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::Table(t) = &d.blocks[0].kind else { panic!() };
        assert_eq!(t.nowrap, vec![false, true]);
    }

    #[test]
    fn markdown_table_merges_survive_reopening() {
        let lib = Lib::new("md-merges");
        let s = lib.open();
        crate::vfs::write(lib.0.join("M.md"), "| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n| 5 | 6 |\n").unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "M").unwrap().id;
        let mut d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::Table(t) = &mut d.blocks[0].kind else { panic!() };
        t.merge(crate::model::CellRange { top: 1, left: 0, bottom: 3, right: 0 });
        s.save(&id, &d).unwrap();
        let text = crate::vfs::read_to_string(lib.0.join("M.md")).unwrap();
        drop(s);
        let mut s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::Table(t) = &d.blocks[0].kind else { panic!() };
        assert_eq!((t.rows[1][0].rowspan, t.rows[1][0].colspan), (3, 1), "{text}");
        assert!(t.rows[2][0].is_covered() && t.rows[3][0].is_covered());
        assert_eq!(crate::markdown::write_file(&d, "", None), text, "the file is as written");
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("M.md")).unwrap(), text, "saving again leaves the file");
        drop(s);
        crate::vfs::write(lib.0.join("M.md"), text.replacen("|  | 4 |", "| x | 4 |", 1)).unwrap();
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::Table(t) = &d.blocks[0].kind else { panic!() };
        assert_eq!(t.rows[1][0].rowspan, 1, "{}", crate::vfs::read_to_string(lib.0.join("M.md")).unwrap());
        drop(s);
        let mut s = lib.open();
        let mut d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::Table(t) = &mut d.blocks[0].kind else { panic!() };
        t.merge(crate::model::CellRange { top: 1, left: 0, bottom: 3, right: 0 });
        s.save(&id, &d).unwrap();
        let text = crate::vfs::read_to_string(lib.0.join("M.md")).unwrap();
        drop(s);
        crate::vfs::write(lib.0.join("M.md"), text.replace('x', "y").replace("| 4 |", "| 9 |")).unwrap();
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let crate::model::BlockKind::Table(t) = &d.blocks[0].kind else { panic!() };
        assert_eq!(t.rows[1][0].rowspan, 1, "{}", crate::vfs::read_to_string(lib.0.join("M.md")).unwrap());
        let mut m = crate::store::Meta::default();
        m.table_merges = vec![vec![[1, 0, 3, 1]]];
        let mut blocks = crate::markdown::parse_file("| a | b |\n| --- | --- |\n| 1 | 2 |\n|  | 4 |\n|  | 6 |\n", "M", None).blocks;
        crate::markdown::apply_table_merges(&mut blocks, &m.table_merges, &m.table_merge_keys);
        let crate::model::BlockKind::Table(t) = &blocks[0].kind else { panic!() };
        assert_eq!(t.rows[1][0].rowspan, 1);
    }

    #[test]
    fn markdown_table_widths_survive_reopening() {
        let lib = Lib::new("md-widths");
        let text = "# 表\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n> | x | y | z |\n> | - | - | - |\n> | 1 | 2 | 3 |\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("Tables.md"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "Tables").unwrap().id;
        let widths = |d: &Document| { let mut out = vec![]; fn walk(b: &[crate::model::Block], out: &mut Vec<Vec<f32>>) { for b in b { if let crate::model::BlockKind::Table(t) = &b.kind { out.push(t.col_widths.clone()); } walk(&b.children, out); } } walk(&d.blocks, &mut out); out };
        let mut d = s.load_for_edit(&id, false).unwrap();
        let own = widths(&d);
        s.save(&id, &d).unwrap();
        assert!(s.list().into_iter().find(|e| e.id == id).unwrap().meta.table_widths.is_empty());
        let crate::model::BlockKind::Table(t) = &mut d.blocks.iter_mut().find(|b| matches!(b.kind, crate::model::BlockKind::Quote)).unwrap().children[0].kind else { panic!() };
        t.col_widths = vec![300., 90., 140.];
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("Tables.md")).unwrap(), text, "the file is as it was");
        drop(s);
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(widths(&d), vec![own[0].clone(), vec![300., 90., 140.]]);
        drop(s);
        crate::vfs::write(lib.0.join("Tables.md"), text.replace("| x | y | z |\n> | - | - | - |\n> | 1 | 2 | 3 |", "| x | y | z | w |\n> | - | - | - | - |\n> | 1 | 2 | 3 | 4 |")).unwrap();
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(widths(&d)[1].len(), 4);
        assert_ne!(widths(&d)[1][0], 300.);
    }

    #[test]
    fn markdown_folds_survive_reopening() {
        use crate::model::BlockKind;
        let lib = Lib::new("md-folds");
        let text = "# 笔记\n\n## 第一节\n\n正文\n\n## 重复\n\n甲\n\n## 重复\n\n乙\n\n- 项\n  - 子项\n\n```rust\nfn main() {}\n```\n\n## 末节\n\n尾\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("Folds.md"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "Folds").unwrap().id;
        let folded = |d: &Document| d.blocks.iter().filter(|b| b.folded).map(|b| (b.text.text.clone(), matches!(b.kind, BlockKind::Code { .. }))).collect::<Vec<_>>();
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert!(folded(&d).is_empty());
        s.save(&id, &d).unwrap();
        assert!(s.list().into_iter().find(|e| e.id == id).unwrap().meta.folds.is_empty(), "nothing folded: nothing kept");
        let heads: Vec<usize> = d.blocks.iter().enumerate().filter(|(_, b)| matches!(b.kind, BlockKind::Heading { .. })).map(|(i, _)| i).collect();
        let (first, second_dup, last) = (heads[1], heads[3], heads[4]);
        for i in [first, second_dup, last] { d.blocks[i].folded = true; }
        let item = d.blocks.iter().position(|b| matches!(b.kind, BlockKind::Bullet)).unwrap();
        let code = d.blocks.iter().position(|b| matches!(b.kind, BlockKind::Code { .. })).unwrap();
        d.blocks[item].folded = true;
        d.blocks[code].folded = true;
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("Folds.md")).unwrap(), text, "the file is as it was");
        drop(s);
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let want = |d: &Document| vec![d.blocks[first].text.text.clone(), d.blocks[second_dup].text.text.clone(), d.blocks[item].text.text.clone(), d.blocks[code].text.text.clone(), d.blocks[last].text.text.clone()];
        assert_eq!(folded(&d).into_iter().map(|f| f.0).collect::<Vec<_>>(), want(&d));
        assert!(d.blocks[second_dup].folded && !d.blocks[heads[2]].folded, "the second of the two, not the first");
        drop(s);
        crate::vfs::write(lib.0.join("Folds.md"), text.replace("## 第一节", "## 开头").replace("正文\n", "前言\n\n正文\n")).unwrap();
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let names: Vec<String> = folded(&d).into_iter().map(|f| f.0).collect();
        assert!(!names.contains(&"开头".to_string()));
        assert_eq!(names.len(), 4, "{names:?}");
    }

    #[test]
    fn markdown_code_wrap_follows_the_setting() {
        use crate::model::BlockKind;
        let lib = Lib::new("md-wrap-pref");
        let text = "# 笔记\n\n```rust\nfn a() {}\n```\n\n```sh\necho hi\n```\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("Wrap.md"), text).unwrap();
        drop(s);
        crate::model::set_code_wrap(true);
        let wrapped = |d: &Document| d.blocks.iter().filter_map(|b| match b.kind { BlockKind::Code { wrap, .. } => Some(wrap), _ => None }).collect::<Vec<_>>();
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "Wrap").unwrap().id;
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(wrapped(&d), [true, true]);
        let second = d.blocks.iter().rposition(|b| matches!(b.kind, BlockKind::Code { .. })).unwrap();
        if let BlockKind::Code { wrap, .. } = &mut d.blocks[second].kind { *wrap = false; }
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("Wrap.md")).unwrap(), text, "the file is as it was");
        let m = s.list().into_iter().find(|e| e.id == id).unwrap().meta;
        assert!(m.wraps.is_empty() && m.unwraps.len() == 1, "{m:?}");
        drop(s);
        let s = lib.open();
        assert_eq!(wrapped(&s.load_for_edit(&id, false).unwrap()), [true, false]);
        crate::model::set_code_wrap(false);
        let mut s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(wrapped(&d), [false, false]);
        let mut d2 = d.clone();
        if let BlockKind::Code { wrap, .. } = &mut d2.blocks[1].kind { *wrap = true; }
        s.save(&id, &d2).unwrap();
        drop(s);
        let s = lib.open();
        assert_eq!(wrapped(&s.load_for_edit(&id, false).unwrap()), [true, false]);
        crate::model::set_code_wrap(true);
        assert!(matches!(BlockKind::code("go"), BlockKind::Code { wrap: true, .. }));
        let pasted = crate::paste::markdown_to_blocks("```js\nx\n```\n", Default::default());
        assert!(pasted.iter().any(|b| matches!(b.kind, BlockKind::Code { wrap: true, .. })), "{pasted:?}");
        let kept = crate::docxml::parse("<title>T</title><pre lang=\"go\"><code>x</code></pre>").unwrap();
        assert!(matches!(kept.blocks[0].kind, BlockKind::Code { wrap: false, .. }), "a document's own says");
        crate::model::set_code_wrap(false);
    }

    #[test]
    fn markdown_code_wrap_survives_reopening() {
        use crate::model::BlockKind;
        let lib = Lib::new("md-wraps");
        let text = "# 笔记\n\n```rust\nfn a() {}\n```\n\n```rust\nfn a() {}\n```\n\n```sh\necho hi\n```\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("Wraps.md"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "Wraps").unwrap().id;
        let wrapped = |d: &Document| d.blocks.iter().map(|b| matches!(b.kind, BlockKind::Code { wrap: true, .. })).collect::<Vec<_>>();
        let mut d = s.load_for_edit(&id, false).unwrap();
        let codes: Vec<usize> = d.blocks.iter().enumerate().filter(|(_, b)| matches!(b.kind, BlockKind::Code { .. })).map(|(i, _)| i).collect();
        assert_eq!(codes.len(), 3);
        assert!(wrapped(&d).iter().all(|w| !w));
        s.save(&id, &d).unwrap();
        assert!(s.list().into_iter().find(|e| e.id == id).unwrap().meta.wraps.is_empty(), "nothing wrapped: nothing kept");
        for i in [codes[1], codes[2]] { let BlockKind::Code { wrap, .. } = &mut d.blocks[i].kind else { unreachable!() }; *wrap = true; }
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("Wraps.md")).unwrap(), text, "the file is as it was");
        drop(s);
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let on: Vec<usize> = wrapped(&d).iter().enumerate().filter(|(_, w)| **w).map(|(i, _)| i).collect();
        assert_eq!(on, vec![codes[1], codes[2]], "the second of the two alike, not the first");
        drop(s);
        crate::vfs::write(lib.0.join("Wraps.md"), text.replace("echo hi", "echo bye")).unwrap();
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        let on: Vec<usize> = wrapped(&d).iter().enumerate().filter(|(_, w)| **w).map(|(i, _)| i).collect();
        assert_eq!(on, vec![codes[1]]);
    }

    #[test]
    fn markdown_code_names_survive_reopening() {
        use crate::model::BlockKind;
        let lib = Lib::new("md-code-names");
        let text = "# 笔记\n\n```python\nprint(1)\n```\n\n```python\nprint(1)\n```\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("Names.md"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "Names").unwrap().id;
        let names = |d: &Document| d.blocks.iter().filter_map(|b| match &b.kind { BlockKind::Code { caption, .. } => Some(caption.clone()), _ => None }).collect::<Vec<_>>();
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(names(&d), vec![None, None]);
        let second = d.blocks.iter().rposition(|b| matches!(b.kind, BlockKind::Code { .. })).unwrap();
        let BlockKind::Code { caption, .. } = &mut d.blocks[second].kind else { unreachable!() };
        *caption = Some("教务管理系统".into());
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("Names.md")).unwrap(), text, "the file is as it was");
        drop(s);
        let s = lib.open();
        assert_eq!(names(&s.load_for_edit(&id, false).unwrap()), vec![None, Some("教务管理系统".to_string())]);
    }

    #[test]
    fn markdown_comments_live_beside_the_file() {
        use crate::comments::{Sidecar, Reply};
        use crate::model::RichText;
        let lib = Lib::new("md-comments");
        let text = "# 笔记\n\n第一段有一句要改的话。\n\n第二段。\n";
        let s = lib.open();
        crate::vfs::write(lib.0.join("Notes.md"), text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "Notes").unwrap().id;
        let d = s.load_for_edit(&id, false).unwrap();
        let mut c = crate::editor::core::Core::new(d);
        let first = c.doc.blocks.iter().find(|b| b.text.text.starts_with("第一段")).unwrap().id;
        let at = c.doc.blocks.iter().find(|b| b.id == first).unwrap().text.text.find("要改").unwrap();
        c.sel = crate::editor::core::Selection { anchor: crate::editor::core::Pos::new(first, at), head: crate::editor::core::Pos::new(first, at + "要改的话".len()) };
        let cid = c.add_comment("韩梅梅", RichText::plain("这句太长")).unwrap();
        s.save(&id, &c.doc).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("Notes.md")).unwrap(), text, "the file is as it was");
        let mine = lib.0.join(".ohmynote/comments").join(&s.me.id).join(format!("{id}.json"));
        assert!(mine.fs_is_file());
        assert_eq!(s.commented(), std::slice::from_ref(&id), "所有评论 finds it by its sidecar");
        drop(s);
        crate::vfs::write(lib.0.join("Notes.md"), text.replace("# 笔记\n\n", "# 笔记\n\n新加的一段。\n\n")).unwrap();
        let s = lib.open();
        let d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(d.comments.len(), 1);
        assert_eq!(crate::comments::anchor_texts(&d)[&cid], "要改的话");
        let seen = Sidecar::merged(&[serde_json::from_str(&crate::vfs::read_to_string(&mine).unwrap()).unwrap()]);
        let mut other = d.clone();
        other.comments[0].replies.push(Reply::new("李雷", RichText::plain("同意")));
        let theirs = Sidecar::after(&seen, &other, crate::time::now_ms() + 5);
        let dir = lib.0.join(".ohmynote/comments/another-device");
        crate::vfs::create_dir_all(&dir).unwrap();
        crate::vfs::write(dir.join(format!("{id}.json")), serde_json::to_string(&theirs).unwrap()).unwrap();
        drop(s);
        let mut s = lib.open();
        let mut d = s.load_for_edit(&id, false).unwrap();
        assert_eq!(d.comments[0].replies.len(), 2, "both devices' replies");
        d.comments.clear();
        crate::comments::strip(&mut d, |_| true);
        s.save(&id, &d).unwrap();
        drop(s);
        let s = lib.open();
        assert!(s.load_for_edit(&id, false).unwrap().comments.is_empty());
    }

    #[test]
    fn commented_pages_are_listed() {
        use crate::model::RichText;
        let lib = Lib::new("commented");
        let mut s = lib.open();
        let plain = s.create_from(&docxml::parse("<title>A</title><p>一</p>").unwrap()).unwrap();
        let mut c = crate::editor::core::Core::new(docxml::parse("<title>B</title><p>要改的话</p>").unwrap());
        let b = c.doc.blocks[0].id;
        c.sel = crate::editor::core::Selection { anchor: crate::editor::core::Pos::new(b, 0), head: crate::editor::core::Pos::new(b, 6) };
        c.add_comment("韩梅梅", RichText::plain("这句")).unwrap();
        let commented = s.create_from(&c.doc).unwrap();
        s.list();
        assert_eq!(s.commented(), std::slice::from_ref(&commented));
        s.save_parsed().unwrap();
        drop(s);
        let mut s = lib.open();
        s.list();
        assert_eq!(s.commented(), std::slice::from_ref(&commented));
        let mut d = s.load_for_edit(&commented, false).unwrap();
        d.comments.clear();
        crate::comments::strip(&mut d, |_| true);
        s.save(&commented, &d).unwrap();
        s.list();
        assert!(s.commented().is_empty(), "{plain}");
    }

    #[test]
    fn docxml_table_widths_survive_reopening() {
        let lib = Lib::new("xml-widths");
        let mut s = lib.open();
        let mut d = docxml::parse("<title>T</title>\n<table><colgroup><col width=\"100\"/><col width=\"100\"/></colgroup><tbody><tr><td><p>a</p></td><td><p>b</p></td></tr></tbody></table>\n").unwrap();
        let id = s.create_from(&d).unwrap();
        let crate::model::BlockKind::Table(t) = &mut d.blocks[0].kind else { panic!() };
        t.col_widths = vec![260., 80.];
        s.save(&id, &d).unwrap();
        drop(s);
        let s = lib.open();
        let crate::model::BlockKind::Table(t) = &s.load_for_edit(&id, false).unwrap().blocks[0].kind else { panic!() };
        assert_eq!(t.col_widths, vec![260., 80.]);
    }

    #[test]
    fn file_urls_with_a_query_reach_the_picture() {
        let lib = Lib::new("file-query");
        let s = lib.open();
        let pic = lib.0.join("讲 义/fig.png");
        crate::vfs::create_dir_all(pic.parent().unwrap()).unwrap();
        crate::vfs::write(&pic, b"png").unwrap();
        let url = format!("file://{}{}?lastModify=1795682442", if cfg!(windows) { "/" } else { "" }, pic.to_string_lossy().replace('\\', "/").replace("讲 义", "%E8%AE%B2%20%E4%B9%89"));
        assert_eq!(image_path_in(&lib.0, &url), Some(pic.clone()));
        assert_eq!(export_path_in(&lib.0, &url), pic.fs_canonicalize().ok());
        drop(s);
    }

    #[test]
    fn markdown_documents_stay_markdown() {
        let lib = Lib::new("markdown");
        let mut s = lib.open();
        let mut d = crate::markdown::parse_file("Hello *there*\n", "Note", None);
        let id = s.create_markdown(&d, "---\na: 1\n---\n").unwrap();
        let file = lib.0.join("Note.md");
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "---\na: 1\n---\nHello *there*\n");
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.markdown);
        assert_eq!(e.title, "Note");
        let mut loaded = s.load_for_edit(&id, false).unwrap();
        loaded.blocks.push(crate::model::Block::text("more"));
        s.save(&id, &loaded).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "---\na: 1\n---\nHello *there*\n\nmore\n");
        d = s.load(&id).unwrap();
        d.title = crate::model::RichText::plain("Renamed");
        s.save(&id, &d).unwrap();
        assert_eq!(s.load(&id).unwrap().title.text, "Renamed");
        let file = lib.0.join("Renamed.md");
        assert!(!lib.0.join("Note.md").fs_exists());
        assert!(!crate::vfs::read_to_string(&file).unwrap().contains("Renamed"));
        s.delete(&id, None).unwrap();
        assert!(lib.0.join(".ohmynote/trash").join(format!("{id}.md")).fs_is_file());
        assert_eq!(s.list_trash()[0].title, "Renamed");
        s.restore(&id).unwrap();
        assert!(file.fs_is_file());
        assert_eq!(s.load(&id).unwrap().title.text, "Renamed");
    }

    #[test]
    fn listed_pages_carry_their_tags_and_aliases() {
        let lib = Lib::new("tags");
        let mut s = lib.open();
        let src = "---\ntags: [读书]\naliases: 三体 I\n---\n\n读完了 #科幻 `#代码`\n";
        let id = s.create_markdown(&crate::markdown::parse_file(src, "Note", None), crate::markdown::front_matter(src).0).unwrap();
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert_eq!(e.tags, ["读书", "科幻"]);
        assert_eq!(e.aliases, ["三体 I"]);
    }

    #[test]
    fn properties_save_and_convert() {
        let lib = Lib::new("props");
        let mut s = lib.open();
        let src = "---\n# 读书\ntitle: 三体\nnested:\n  x: 1\n---\n\nbody\n";
        let id = s.create_markdown(&crate::markdown::parse_file(src, "Note", None), crate::markdown::front_matter(src).0).unwrap();
        let file = lib.0.join("Note.md");
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), src);
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.props = Some(crate::props::set(d.props.as_deref().unwrap(), "评分", &crate::props::Value::Number("5".into())));
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "---\n# 读书\ntitle: 三体\nnested:\n  x: 1\n评分: 5\n---\n\nbody\n");
        s.convert(&id, false).unwrap();
        let x = crate::vfs::read_to_string(lib.0.join("Note.xml")).unwrap();
        assert!(x.contains("<property name=\"评分\" type=\"number\">5</property>"), "{x}");
        s.convert(&id, true).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "---\ntitle: 三体\nnested:\n  x: 1\n评分: 5\n---\nbody\n");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.props = Some(String::new());
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "body\n");
    }

    #[test]
    fn convert_between_markdown_and_docxml() {
        let lib = Lib::new("convert");
        let mut s = lib.open();
        let work = s.create_folder("工作", None).unwrap();
        let mut d = doc("周报");
        d.blocks = vec![crate::model::Block::text("正文 one")];
        let id = s.create_from_in(&d, Some(&work)).unwrap();
        s.set_pinned(&id, true).unwrap();
        let mention = s.create_from(&linking("乙", &[(&id, "周报")])).unwrap();
        s.list();
        s.convert(&id, true).unwrap();
        assert!(lib.0.join("工作/周报.md").fs_is_file() && !lib.0.join("工作/周报.xml").fs_exists());
        assert!(crate::vfs::read_to_string(s.abs("乙.xml")).unwrap().contains("href=\"工作/周报.md\""));
        assert!(s.list().into_iter().find(|e| e.id == mention).unwrap().links.iter().any(|l| l.target == id));
        assert_eq!(crate::vfs::read_to_string(lib.0.join("工作/周报.md")).unwrap(), "正文 one\n");
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.markdown && e.meta.pinned);
        assert_eq!((e.title.as_str(), e.meta.parent.as_deref()), ("周报", Some(work.as_str())));
        let trash = s.list_trash();
        assert_eq!((trash.len(), trash[0].title.as_str()), (1, "周报"));
        let v = s.versions(&id);
        assert!(v[0].name.ends_with(".xml"));
        assert_eq!(s.version_document(&id, &v[0].name).unwrap().blocks[0].text.text, "正文 one");
        s.create_from_in(&doc("周报"), Some(&work)).unwrap();
        s.convert(&id, false).unwrap();
        assert!(lib.0.join("工作/周报 (2).xml").fs_is_file() && !lib.0.join("工作/周报.md").fs_exists());
        let back = s.load(&id).unwrap();
        assert_eq!((back.title.text.as_str(), back.blocks[0].text.text.as_str()), ("周报", "正文 one"));
        assert_eq!(s.list_trash().len(), 2);
        let md = s.list_trash().into_iter().find(|t| lib.0.join(format!(".ohmynote/trash/{}.md", t.id)).fs_is_file()).map(|t| t.id).unwrap();
        s.restore(&md).unwrap();
        assert!(lib.0.join("工作/周报.md").fs_is_file());
        let own = s.create_from_in(&doc("工作"), Some(&work)).unwrap();
        s.list();
        assert_eq!(s.note_of(&work).as_deref(), Some(own.as_str()));
        assert!(s.convert(&own, true).is_err());
        assert!(lib.0.join("工作/工作.xml").fs_is_file() && !lib.0.join("工作/工作.md").fs_exists());
        assert_eq!(s.note_of(&work).as_deref(), Some(own.as_str()));
    }

    #[test]
    fn creating_into_a_folder_outside_a_batch() {
        let lib = Lib::new("create-into");
        let mut s = lib.open();
        let folder = s.create_folder("Notes", None).unwrap();
        let (_, doc) = s.create().unwrap();
        let md = s.create_markdown_in(&doc, "", Some(&folder)).unwrap();
        let xml = s.create_from_in(&doc, Some(&folder)).unwrap();
        for id in [md, xml] { assert_eq!(s.list().into_iter().find(|e| e.id == id).unwrap().meta.parent.as_deref(), Some(folder.as_str())); }
    }

    #[test]
    fn wiki_embeds_show_as_pictures_and_stay_written() {
        let lib = Lib::new("wiki-embeds");
        let mut s = lib.open();
        let outside = crate::vfs::TestDir::new("fdl-vault");
        let md = "# Embeds\n\n![[red.png]]\n\n![[red.png|300]]\n\n![[pics/green.png]]\n\n![[blue.png]]\n\n![[Other]]\n\nend\n";
        for v in [lib.0.join("vault"), outside.to_path_buf()] {
            for d in [".obsidian", "attachments", "pics", "notes/deep"] { crate::vfs::create_dir_all(v.join(d)).unwrap(); }
            crate::vfs::write(v.join(".obsidian/app.json"), r#"{"attachmentFolderPath":"attachments"}"#).unwrap();
            for f in ["attachments/red.png", "pics/green.png", "notes/deep/blue.png"] { crate::vfs::write(v.join(f), b"png").unwrap(); }
            crate::vfs::write(v.join("notes/Embeds.md"), md).unwrap();
        }
        let in_lib = s.list().into_iter().find(|e| e.meta.rel == "vault/notes/Embeds.md").unwrap().id;
        let local = s.open_local(&outside.join("notes/Embeds.md")).unwrap();
        let real = |p: &Path| p.fs_canonicalize().unwrap();
        for (id, v) in [(in_lib, lib.0.join("vault")), (local.clone(), outside.to_path_buf())] {
            let mut doc = s.load_for_edit(&id, false).unwrap();
            let pics: Vec<(PathBuf, Option<f32>)> = doc.blocks.iter().filter_map(|b| match &b.kind {
                crate::model::BlockKind::Image { src, width, .. } => Some((real(Path::new(src)), *width)),
                _ => None,
            }).collect();
            let (red, green, blue) = (real(&v.join("attachments/red.png")), real(&v.join("pics/green.png")), real(&v.join("notes/deep/blue.png")));
            assert_eq!(pics, vec![(red.clone(), None), (red, Some(300.)), (green, None), (blue, None)]);
            assert!(doc.blocks.iter().any(|b| b.text.text == "![[Other]]"));
            let file = v.join("notes/Embeds.md");
            s.save(&id, &doc).unwrap();
            assert_eq!(crate::vfs::read_to_string(&file).unwrap(), md);
            *doc.blocks.last_mut().unwrap() = crate::model::Block::text("the end");
            s.save(&id, &doc).unwrap();
            assert_eq!(crate::vfs::read_to_string(&file).unwrap(), md.replace("\nend\n", "\nthe end\n"));
            if let crate::model::BlockKind::Image { width, .. } = &mut doc.blocks[2].kind { *width = Some(120.); }
            let asset = Store::assets_in(s.top_dir()).join("pasted.png");
            crate::vfs::create_dir_all(asset.parent().unwrap()).unwrap();
            crate::vfs::write(&asset, b"png").unwrap();
            let mut pasted = crate::model::Block::new(crate::model::BlockKind::Image { src_kind: "src".into(), src: asset.to_string_lossy().into_owned(), width: None, height: None, caption: None, crop: None, share: None }, Default::default());
            pasted.align = crate::model::Align::Center;
            doc.blocks.push(pasted);
            s.save(&id, &doc).unwrap();
            let text = crate::vfs::read_to_string(&file).unwrap();
            let want = if id == local {
                md.replace("\nend\n", "\nthe end\n").replace("![[red.png|300]]", "<img src=\"../attachments/red.png\" width=\"120\">") + "\n![](Embeds.assets/Embeds-1.png)\n"
            } else {
                let name = text.lines().last().and_then(|l| l.strip_prefix("![[Pasted image ")).and_then(|l| l.strip_suffix(".png]]")).unwrap_or_default();
                assert!(name.len() == 14 && v.join(format!("attachments/Pasted image {name}.png")).fs_is_file(), "{text}");
                md.replace("\nend\n", "\nthe end\n").replace("![[red.png|300]]", "![[red.png|120]]") + &format!("\n![[Pasted image {name}.png]]\n")
            };
            assert_eq!(text, want);
            let back = s.load_for_edit(&id, false).unwrap();
            let srcs: Vec<PathBuf> = back.blocks.iter().filter_map(|b| match &b.kind { crate::model::BlockKind::Image { src, .. } => Some(real(Path::new(src))), _ => None }).collect();
            assert_eq!(srcs.len(), 5);
            assert_eq!(srcs[1], real(&v.join("attachments/red.png")));
            if id != local { assert_eq!(srcs[4].parent().unwrap(), real(&v.join("attachments"))); }
        }
        let _ = crate::vfs::remove_dir_all(&outside);
    }

    #[test]
    fn a_hand_written_markdown_file_joins_the_library() {
        let lib = Lib::new("hand-written");
        let mut s = lib.open();
        let (id, doc) = s.create().unwrap();
        let before = Store::shape_at(&lib.0);
        s.save(&id, &doc).unwrap();
        assert_eq!(before, Store::shape_at(&lib.0), "saving is not a change of shape");
        crate::vfs::write(lib.0.join("model.md"), "# Written by a model\n").unwrap();
        assert_ne!(before, Store::shape_at(&lib.0), "a new file is");
        let e = s.list().into_iter().find(|e| e.meta.rel == "model.md").unwrap();
        assert!(e.meta.markdown);
        assert!(e.body.contains("Written by a model"), "{:?}", e.body);
    }

    #[test]
    fn folder_poll_follows_external_changes_and_ignore_rules() {
        let lib = Lib::new("poll-shape");
        let _store = lib.open();
        let dir = lib.0.join("nested");
        let mut folder = FolderShape::default();
        let mut poll = || {
            let shape = folder.poll(&lib.0);
            assert_eq!(shape, Store::shape_at(&lib.0));
            shape
        };
        crate::vfs::create_dir_all(&dir).unwrap();
        crate::vfs::write(dir.join("readme.txt"), "x").unwrap();
        let empty = poll();
        assert_eq!(poll(), empty);
        let note = dir.join("one.md");
        crate::vfs::write(&note, "first").unwrap();
        let one = poll();
        assert_ne!(one, empty);
        crate::vfs::write(&note, "edited").unwrap();
        assert_eq!(poll(), one);
        crate::vfs::rename(note, dir.join("two.md")).unwrap();
        let two = poll();
        assert_ne!(two, one);
        let ignore = dir.join(".gitignore");
        crate::vfs::write(&ignore, "two.md").unwrap();
        assert_eq!(poll(), empty);
        crate::vfs::write(ignore, "one.md").unwrap();
        assert_eq!(poll(), two);
        let info = dir.join(".git/info");
        crate::vfs::create_dir_all(&info).unwrap();
        assert_eq!(poll(), two);
        crate::vfs::write(info.join("exclude"), "two.md").unwrap();
        assert_eq!(poll(), empty);
        crate::vfs::remove_file(info.join("exclude")).unwrap();
        assert_eq!(poll(), two);
        crate::vfs::remove_file(dir.join("two.md")).unwrap();
        assert_eq!(poll(), empty);
    }

    #[test]
    fn markdown_editor_uses_the_last_saved_body() {
        let lib = Lib::new("markdown-external-save");
        let mut s = lib.open();
        let file = lib.0.join("note.md");
        crate::vfs::write(&file, "original\n").unwrap();
        let id = s.open_local(&file).unwrap();
        let mut editor = s.load_for_edit(&id, false).unwrap();
        editor.blocks = vec![crate::model::Block::text("from the editor")];
        crate::vfs::write(&file, "from another app\n").unwrap();
        s.save_editor(&id, &editor).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "from the editor\n");
        assert!(s.refresh_external(&id).unwrap().is_none());
        crate::vfs::write(&file, "saved after the editor\n").unwrap();
        let refreshed = s.refresh_external(&id).unwrap().unwrap();
        assert_eq!(refreshed.blocks[0].text.text, "saved after the editor");
        assert!(s.refresh_external(&id).unwrap().is_none());
    }

    #[test]
    fn markdown_editor_keeps_a_change_it_never_took_in() {
        let lib = Lib::new("markdown-missed-external");
        let mut s = lib.open();
        let file = lib.0.join("note.md");
        crate::vfs::write(&file, "original\n").unwrap();
        let id = s.open_local(&file).unwrap();
        let mut editor = s.load_for_edit(&id, false).unwrap();
        crate::vfs::write(&file, "original\n\nwritten outside\n").unwrap();
        editor.blocks.insert(0, crate::model::Block::text("typed"));
        s.save_editor_since(&id, &editor, Some(web_time::SystemTime::now())).unwrap();
        let text = crate::vfs::read_to_string(&file).unwrap();
        assert!(text.contains("typed") && text.contains("written outside"), "{text}");
        let m = s.take_outside_merge(&id).unwrap();
        assert_eq!(m.conflicts, 0);
        assert!(m.doc.plain_text().contains("written outside"));
        assert!(s.refresh_external(&id).unwrap().is_none());
        assert!(s.take_outside_merge(&id).is_none());
    }

    #[test]
    fn a_clash_with_another_apps_save_goes_to_the_later_one() {
        let lib = Lib::new("outside-clash");
        let mut s = lib.open();
        let id = s.create_from(&Document { title: crate::model::RichText::plain("周报"), blocks: vec![crate::model::Block::text("第一段")], ..Default::default() }).unwrap();
        let mut editor = s.load_for_edit(&id, false).unwrap();
        let path = s.path(&id);
        let disk = crate::vfs::read_to_string(&path).unwrap().replace("第一段", "Agent 改的第一段");
        crate::vfs::write(&path, &disk).unwrap();
        editor.blocks[0] = crate::model::Block::text("我改的第一段");
        s.save_editor(&id, &editor).unwrap();
        let text = crate::vfs::read_to_string(&path).unwrap();
        assert!(text.contains("我改的第一段") && !text.contains("Agent 改的第一段"));
        let m = s.take_outside_merge(&id).unwrap();
        assert_eq!((m.conflicts, m.by.as_str()), (0, "另一个程序"));
        let rel = s.index[&id].rel.clone();
        assert!(crate::remote::cloud::conflict::load(&local_data_dir(), s.key(), &rel).is_empty());
        assert!(s.versions(&id).iter().any(|v| s.version_text(&id, &v.name).is_ok_and(|t| t.contains("Agent 改的第一段"))), "their text is a version");
    }

    #[test]
    fn an_agents_change_merges_or_raises_a_bar_named_after_it() {
        use crate::remote::cloud::conflict::{self, Pick};
        let lib = Lib::new("outside-agent");
        let mut s = lib.open();
        let id = s.create_from(&Document { title: crate::model::RichText::plain("周报"), blocks: vec![crate::model::Block::text("第一段"), crate::model::Block::text("第二段")], ..Default::default() }).unwrap();
        let path = s.path(&id);
        let (rel, lib_id) = (s.index[&id].rel.clone(), s.library_id());
        let agent_writes = |from: &str, to: &str| {
            let disk = crate::vfs::read_to_string(&path).unwrap().replace(from, to);
            crate::writers::unrecorded(|| crate::vfs::write(&path, &disk)).unwrap();
            crate::writers::note(&lib_id, &rel, "Claude Code");
        };
        let mut editor = s.load_for_edit(&id, false).unwrap();
        agent_writes("第二段", "Agent 改的第二段");
        editor.blocks[0] = crate::model::Block::text("我改的第一段");
        s.save_editor(&id, &editor).unwrap();
        let text = crate::vfs::read_to_string(&path).unwrap();
        assert!(text.contains("我改的第一段") && text.contains("Agent 改的第二段"), "{text}");
        let m = s.take_outside_merge(&id).unwrap();
        assert_eq!((m.conflicts, m.by.as_str()), (0, "Claude Code"));
        assert!(conflict::load(&local_data_dir(), s.key(), &rel).is_empty(), "a clean merge leaves no record");
        for (round, pick) in [Pick::Mine, Pick::Theirs, Pick::Both].into_iter().enumerate() {
            let (mine, theirs) = (format!("我第 {round} 次改的第一段"), format!("Agent 第 {round} 次改的第一段"));
            let mut editor = s.load_for_edit(&id, false).unwrap();
            let now = editor.blocks[0].text.text.clone();
            agent_writes(&now, &theirs);
            editor.blocks[0] = crate::model::Block::text(&mine);
            s.save_editor(&id, &editor).unwrap();
            let m = s.take_outside_merge(&id).unwrap();
            assert_eq!((m.conflicts, m.by.as_str()), (1, "Claude Code"), "{pick:?}");
            let records = conflict::load(&local_data_dir(), s.key(), &rel);
            assert_eq!(records.len(), 1);
            let (file, c) = &records[0];
            assert!(c.outside && c.theirs_device == "Claude Code");
            let current = crate::vfs::read(&path).unwrap();
            let picked = String::from_utf8(conflict::apply(&current, c, pick).unwrap_or(current)).unwrap();
            assert_eq!((picked.contains(&mine), picked.contains(&theirs)), match pick { Pick::Mine => (true, false), Pick::Theirs => (false, true), Pick::Both => (true, true) }, "{pick:?}: {picked}");
            assert!(picked.contains("Agent 改的第二段"), "the clean part stays: {picked}");
            if pick != Pick::Mine { crate::vfs::write(&path, &picked).unwrap(); assert!(s.refresh_external(&id).unwrap().is_some()); }
            conflict::resolve(file).unwrap();
        }
    }

    #[test]
    fn blank_lines_and_spaces_survive_a_save_and_a_read() {
        let lib = Lib::new("blank-lines");
        let mut s = lib.open();
        let texts = ["first", "", "", "   ", "   leading", "middle   and end   ", "\u{a0}", "two<br>lines\n\nand a gap", "last"];
        let typed = |d: &Document| d.blocks.iter().map(|b| b.text.text.clone()).collect::<Vec<_>>();
        let md = s.create_markdown(&crate::markdown::parse_file("first\n", "Note", None), "").unwrap();
        let xml = s.create_from(&Document { title: crate::model::RichText::plain("Page"), blocks: vec![crate::model::Block::text("first")], ..Default::default() }).unwrap();
        for id in [md, xml] {
            let mut doc = s.load_for_edit(&id, false).unwrap();
            doc.blocks = texts.iter().map(|t| crate::model::Block::text(t)).collect();
            s.save_editor(&id, &doc).unwrap();
            assert!(s.refresh_external(&id).unwrap().is_none(), "its own save is not another program's");
            let back = s.load_for_edit(&id, false).unwrap();
            assert_eq!(typed(&back), texts, "{}", s.read_doc_text(&id).unwrap());
            let disk = s.read_doc_text(&id).unwrap();
            s.save_editor(&id, &back).unwrap();
            assert_eq!(s.read_doc_text(&id).unwrap(), disk);
            assert!(s.refresh_external(&id).unwrap().is_none());
        }
    }

    #[test]
    fn a_clean_editor_takes_in_another_programs_save() {
        let lib = Lib::new("xml-external-save");
        let mut s = lib.open();
        let id = s.create_from(&Document { title: crate::model::RichText::plain("Plan"), blocks: vec![crate::model::Block::text("first")], ..Default::default() }).unwrap();
        s.load_for_edit(&id, false).unwrap();
        assert!(s.refresh_external(&id).unwrap().is_none());
        let mut cli = Store::open_for_tools(lib.0.to_path_buf()).unwrap();
        cli.list();
        let mut doc = cli.load(&id).unwrap();
        doc.blocks.push(crate::model::Block::text("from the CLI"));
        cli.save(&id, &doc).unwrap();
        let fresh = s.refresh_external(&id).unwrap().unwrap();
        assert_eq!(fresh.blocks.last().unwrap().text.text, "from the CLI");
        assert!(s.refresh_external(&id).unwrap().is_none());
        s.save(&id, &fresh).unwrap();
    }

    fn made_of(p: &Path) -> Option<u64> { std::fs::metadata(p).ok()?.created().ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs()) }

    #[test]
    fn files_found_in_place_keep_their_times() {
        let lib = Lib::new("found-times");
        let mut s = lib.open();
        let (then, later) = (1_600_000_000, now() + 86_400);
        crate::vfs::create_dir_all(lib.0.join("notes")).unwrap();
        for (rel, t) in [("old.md", then), ("notes/later.md", later)] {
            crate::vfs::write(lib.0.join(rel), "body\n").unwrap();
            crate::vfs::set_modified(&lib.0.join(rel), t).unwrap();
        }
        let list = s.list();
        let meta = |title: &str| list.iter().find(|e| e.title == title).unwrap().meta.clone();
        assert_eq!((meta("old").created, meta("old").modified), (then, then));
        let made = made_of(&lib.0.join("notes/later.md"));
        assert_eq!((meta("later").created, meta("later").modified), (made.unwrap_or(later), later));
        if cfg!(any(target_os = "macos", windows)) { assert!(meta("later").created < later); }
        let folder = list.iter().find(|e| e.meta.folder.is_some()).unwrap();
        assert_eq!(folder.meta.created, folder.meta.modified);
        assert_eq!(lib.open().list().iter().find(|e| e.title == "old").unwrap().meta.created, then);
    }

    #[test]
    fn a_local_file_opened_in_place_has_its_own_times() {
        let lib = Lib::new("local-times");
        let away = crate::vfs::TestDir::new("fdl-local-times");
        crate::vfs::create_dir_all(&away).unwrap();
        let (file, later) = (away.join("later.md"), now() + 86_400);
        crate::vfs::write(&file, "body\n").unwrap();
        crate::vfs::set_modified(&file, later).unwrap();
        let old = away.join("old.md");
        crate::vfs::write(&old, "body\n").unwrap();
        crate::vfs::set_modified(&old, 1_600_000_000).unwrap();
        let mut s = lib.open();
        let before = now();
        let id = s.open_local(&file).unwrap();
        let m = s.list().into_iter().find(|e| e.id == id).unwrap().meta;
        assert_eq!((m.created, m.modified), (made_of(&file).unwrap_or(later), later));
        assert!(m.opened >= before, "opened is when it was opened");
        let id = s.open_local(&old).unwrap();
        let m = s.list().into_iter().find(|e| e.id == id).unwrap().meta;
        assert_eq!((m.created, m.modified), (1_600_000_000, 1_600_000_000));
        s.open_local(&old).unwrap();
        assert_eq!(s.list().into_iter().find(|e| e.id == id).unwrap().meta.created, 1_600_000_000);
        crate::vfs::remove_dir_all(away).unwrap();
    }

    #[test]
    fn a_page_opened_by_its_path_is_the_page() {
        let lib = Lib::new("open-own-page");
        let mut s = lib.open();
        let page = s.create().unwrap().0;
        let file = s.file_path(&page).unwrap();
        assert_eq!(s.open_local(&file).unwrap(), page);
        assert_eq!(s.open_local(&file.fs_canonicalize().unwrap()).unwrap(), page);
        assert!(s.list().iter().all(|e| !e.meta.local()));
        crate::vfs::remove_dir_all(&lib.0).unwrap();
    }

    #[test]
    fn an_attachment_opens_in_place() {
        let lib = Lib::new("attachment-in-place");
        let mut s = lib.open();
        let page = s.create().unwrap().0;
        let dir = Store::assets_in(&lib.0).join("files").join("0f0e");
        crate::vfs::create_dir_all(&dir).unwrap();
        let file = dir.join("meeting-notes.md");
        crate::vfs::write(&file, "# Notes\n\nfirst\n").unwrap();
        let id = s.open_local(&file).unwrap();
        assert_eq!(s.open_local(&file).unwrap(), id);
        assert_eq!(s.file_path(&id).unwrap().fs_canonicalize().unwrap(), file.fs_canonicalize().unwrap());
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.local() && e.meta.markdown && e.meta.parent.is_none());
        assert_eq!(e.title, "meeting-notes");
        let mut d = s.load_for_edit(&id, false).unwrap();
        d.blocks.push(crate::model::Block::text("added"));
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "# Notes\n\nfirst\n\nadded\n");
        assert!(e.meta.attachment());
        s.follow_name(&id, "新的标题").unwrap();
        assert!(file.fs_is_file() && !dir.join("新的标题.md").exists());
        assert_eq!(s.file_path(&id).unwrap().fs_canonicalize().unwrap(), file.fs_canonicalize().unwrap());
        let outside = lib.0.parent().unwrap().join(format!("{}-outside.md", base_name(&lib.0.to_string_lossy())));
        crate::vfs::write(&outside, "x\n").unwrap();
        let o = s.open_local(&outside).unwrap();
        assert!(!s.index[&o].attachment());
        crate::vfs::remove_file(&outside).ok();
        drop(s);
        let mut s = lib.open();
        assert_eq!(s.open_local(&file).unwrap(), id);
        let ids: Vec<String> = s.list().into_iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&page) && ids.contains(&id));
        crate::vfs::remove_dir_all(&lib.0).unwrap();
    }

    #[test]
    fn local_files_are_edited_in_place_and_never_trashed() {
        let lib = Lib::new("local");
        let dir = lib.0.join("outside");
        crate::vfs::create_dir_all(&dir).unwrap();
        let file = dir.join("todo.md");
        crate::vfs::write(&file, "* star bullet\n\n![x](pics/x.png)\n").unwrap();
        let mut s = lib.open();
        let id = s.open_local(&file).unwrap();
        assert_eq!(s.open_local(&file).unwrap(), id);
        let e = s.list().into_iter().find(|e| e.id == id).unwrap();
        assert!(e.meta.local());
        assert_eq!(e.title, "todo");
        let mut d = s.load_for_edit(&id, false).unwrap();
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "* star bullet\n\n![x](pics/x.png)\n");
        d.blocks.push(crate::model::Block::text("added"));
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "* star bullet\n\n![x](pics/x.png)\n\nadded\n");
        crate::vfs::write(&file, "edited elsewhere\n").unwrap();
        d.blocks.push(crate::model::Block::text("again"));
        assert!(s.save(&id, &d).is_err());
        assert_eq!(crate::vfs::read_to_string(&file).unwrap(), "edited elsewhere\n");
        s.rename(&id, "done").unwrap();
        let renamed = dir.fs_canonicalize().unwrap().join("done.md");
        assert!(renamed.fs_is_file() && !file.fs_exists());
        s.delete(&id, None).unwrap();
        assert!(renamed.fs_is_file());
        assert!(s.list().iter().all(|e| e.id != id));
        assert!(s.list_trash().is_empty());
    }

    #[test]
    fn local_files_get_their_images_beside_them() {
        let lib = Lib::new("local-images");
        let dir = lib.0.join("outside");
        crate::vfs::create_dir_all(&dir).unwrap();
        let file = dir.join("Plan.md");
        crate::vfs::write(&file, "text\n").unwrap();
        let mut s = lib.open();
        crate::vfs::create_dir_all(lib.0.join(ASSETS)).unwrap();
        let pasted = lib.0.join(".assets/3e5c9916-7c1f-4f7d-af25-74dd4a8a241e.png");
        let picked = lib.0.join(".assets/1a2b3c4d-截图说明.png");
        crate::vfs::write(&pasted, b"p").unwrap();
        crate::vfs::write(&picked, b"q").unwrap();
        crate::vfs::create_dir_all(dir.join("Plan.assets")).unwrap();
        crate::vfs::write(dir.join("Plan.assets/Plan-1.png"), b"old").unwrap();
        let id = s.open_local(&file).unwrap();
        let mut d = s.load_for_edit(&id, false).unwrap();
        let image = |src: &std::path::Path| { let mut b = crate::model::Block::new(crate::model::BlockKind::Image { src_kind: "src".into(), src: src.to_string_lossy().into(), width: None, height: None, caption: None, crop: None, share: None }, Default::default()); b.align = crate::model::Align::Center; b };
        d.blocks.push(image(&pasted));
        d.blocks.push(image(&picked));
        s.save(&id, &d).unwrap();
        let text = crate::vfs::read_to_string(dir.fs_canonicalize().unwrap().join("Plan.md")).unwrap();
        assert_eq!(text, "text\n\n![](Plan.assets/Plan-2.png)\n\n![](Plan.assets/截图说明.png)\n");
        assert_eq!(crate::vfs::read(dir.join("Plan.assets/Plan-2.png")).unwrap(), b"p");
        assert_eq!(crate::vfs::read(dir.join("Plan.assets/Plan-1.png")).unwrap(), b"old");
        d.blocks.push(crate::model::Block::text("more"));
        s.save(&id, &d).unwrap();
        assert_eq!(crate::vfs::read_dir(dir.join("Plan.assets")).unwrap().count(), 3);
        assert!(crate::vfs::read_to_string(dir.join("Plan.md")).unwrap().contains("Plan.assets/Plan-2.png"));
        let again = s.load(&id).unwrap();
        assert!(again.blocks.iter().any(|b| matches!(&b.kind, crate::model::BlockKind::Image { src, .. } if src.replace('\\', "/").ends_with("Plan.assets/截图说明.png"))));
    }

    #[test]
    fn markdown_moves_undo() {
        let lib = Lib::new("md-undo");
        let mut s = lib.open();
        let folder = s.create_folder("f", None).unwrap();
        let id = s.create_markdown(&crate::markdown::parse_file("x\n", "Note", None), "").unwrap();
        let stale = s.create_from(&doc("old")).unwrap();
        s.list();
        s.index.get_mut(&stale).unwrap().parent = Some(uuid::Uuid::new_v4().to_string());
        let journal = s.track_file_changes();
        s.move_in_tree(&id, Some(&folder), None).unwrap();
        let changes = journal.take();
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.index[&id].parent.is_none());
        s.apply_file_history(&changes, true).unwrap();
        assert_eq!(s.index[&id].parent.as_deref(), Some(folder.as_str()));
    }

    #[test]
    fn hand_reorder_mixes_folders_and_documents_and_undoes() {
        let lib = Lib::new("hand-reorder");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let a = s.create_from_in(&doc("a"), Some(&f)).unwrap();
        let sub = s.create_folder("子夹", Some(&f)).unwrap();
        let b = s.create_from_in(&doc("b"), Some(&f)).unwrap();
        s.initialize_manual_order().unwrap();
        s.move_in_tree(&a, Some(&f), None).unwrap();
        s.move_in_tree(&sub, Some(&f), None).unwrap();
        assert_eq!(in_order(&mut s, Some(&f)), [b.clone(), a.clone(), sub.clone()]);
        let keys = |lib: &Lib| { let v = view(lib); [&a, &b, &sub].map(|id| v.get(id.as_str()).and_then(|f| f.get("order")).map(|w| w.0.clone())) };
        let was = keys(&lib);
        let journal = s.track_file_changes();
        s.move_in_tree(&sub, Some(&f), Some(&b)).unwrap();
        let changes = journal.take();
        assert_eq!(in_order(&mut s, Some(&f)), [sub.clone(), b.clone(), a.clone()]);
        let now = keys(&lib);
        assert_eq!((now[0].clone(), now[1].clone()), (was[0].clone(), was[1].clone()), "only the moved folder's key changes");
        assert_ne!(now[2], was[2]);
        assert_eq!(in_order(&mut lib.open(), Some(&f)), [sub.clone(), b.clone(), a.clone()], "reopened, the order holds");
        let file = |s: &mut Store, id: &str| s.file_path(id).unwrap();
        let path = file(&mut s, &a);
        s.move_in_tree(&a, Some(&f), Some(&b)).unwrap();
        assert_eq!(in_order(&mut s, Some(&f)), [sub.clone(), a.clone(), b.clone()]);
        assert_eq!(file(&mut s, &a), path);
        s.move_in_tree(&a, Some(&f), None).unwrap();
        s.apply_file_history(&changes, false).unwrap();
        assert_eq!(in_order(&mut s, Some(&f)), [b.clone(), a.clone(), sub.clone()]);
        s.apply_file_history(&changes, true).unwrap();
        assert_eq!(in_order(&mut s, Some(&f)), [sub, b, a]);
    }

    #[test]
    fn missing_move_anchor_is_rejected_without_panicking() {
        let lib = Lib::new("missing-move-anchor");
        let mut s = lib.open();
        let id = s.create_from(&doc("moved")).unwrap();
        let anchor = uuid::Uuid::new_v4().to_string();
        let err = s.move_in_tree(&id, None, Some(&anchor)).unwrap_err();
        assert!(err.to_string().contains("目标位置已改变，请重试"));
    }

    #[test]
    fn failed_lock_never_writes() {
        let lib = Lib::new("lock-failure");
        let mut s = lib.open();
        let id = s.create_from(&doc("original")).unwrap();
        crate::vfs::remove_file(s.lock_path()).unwrap();
        crate::vfs::create_dir(s.lock_path()).unwrap();
        assert!(s.save(&id, &doc("lost")).is_err());
        assert_eq!(s.load(&id).unwrap().title.text, "original");
        assert!(s.create_from(&doc("new")).is_err());
        assert!(s.delete(&id, None).is_err());
        assert_eq!(s.list().len(), 1);
    }

    #[test]
    fn recovery_preserves_both_versions_and_is_consumed_once() {
        let lib = Lib::new("recovery");
        let mut s = lib.open();
        let id = s.create_from(&doc("disk")).unwrap();
        s.recover_later(&doc("unsaved")).unwrap();
        let recovery = s.recovery_dir();
        drop(s);
        let mut s = lib.open();
        assert_eq!(s.load(&id).unwrap().title.text, "disk");
        assert!(s.list().iter().any(|e| e.title == "unsaved (recovered copy)"));
        assert_eq!(s.list().len(), 2);
        drop(s);
        assert_eq!(lib.open().list().len(), 2);
        crate::vfs::remove_dir_all(recovery).unwrap();
    }

    #[test]
    fn atomic_write_cleans_failed_temporary_files() {
        let lib = Lib::new("atomic-failure");
        crate::vfs::create_dir_all(lib.0.join("target")).unwrap();
        assert!(write_atomic(&lib.0.join("target"), b"new").is_err());
        assert_eq!(crate::vfs::read_dir(&lib.0).unwrap().count(), 1);
    }

    #[test]
    fn exports_stay_in_library_and_reads_are_bounded() {
        let lib = Lib::new("export");
        let outside = Lib::new("outside");
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(lib.0.join("assets/good"), b"1234").unwrap();
        crate::vfs::write(outside.0.join("secret"), b"secret").unwrap();
        assert!(export_path_in(&lib.0, "assets/good").is_some());
        assert!(export_path_in(&lib.0, &outside.0.join("secret").to_string_lossy()).is_none());
        let traversal = format!("../{}/secret", outside.0.file_name().unwrap().to_string_lossy());
        assert!(export_path_in(&lib.0, &traversal).is_none());
        #[cfg(unix)] {
            std::os::unix::fs::symlink(&outside.0, lib.0.join("assets/link")).unwrap();
            assert!(export_path_in(&lib.0, "assets/link/secret").is_none());
        }
        assert!(read_bounded(&lib.0.join("assets/good"), 3).is_err());
        assert_eq!(read_bounded(&lib.0.join("assets/good"), 4).unwrap(), b"1234");
    }

    #[test]
    fn save_list_and_reopen() {
        let lib = Lib::new("basic");
        let mut s = lib.open();
        assert!(s.warnings.is_empty());
        let id = s.create_from(&doc("一")).unwrap();
        s.set_pinned(&id, true).unwrap();
        let mut s = lib.open();
        let list = s.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "一");
        assert!(list[0].meta.pinned);
        assert!(lib.0.join(".ohmynote/format.json").fs_is_file());
        let names: Vec<String> = crate::vfs::read_dir(&lib.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!({ let mut n = names; n.sort(); n }, [".ohmynote", "一.xml"]);
    }

    #[test]
    fn list_cache_survives_a_relaunch() {
        let lib = Lib::new("listcache-disk");
        let mut s = lib.open();
        let a = s.create_from(&doc("一")).unwrap();
        s.create_from(&doc("二")).unwrap();
        assert_eq!(s.list().len(), 2);
        drop(s);
        let mut s = lib.open();
        assert_eq!(s.parsed.len(), 2);
        s.parsed.get_mut(&a).unwrap().2.title = "缓存".into();
        assert!(s.list().iter().any(|e| e.title == "缓存"));
        drop(s);
        let path = parsed_cache_path(&lib.0, &library_key(&lib.0));
        let mut c: ParsedCache = serde_json::from_slice(&crate::vfs::read(&path).unwrap()).unwrap();
        c.version = "0.2.9-10".into();
        crate::vfs::write(&path, serde_json::to_vec(&c).unwrap()).unwrap();
        assert!(lib.open().parsed.is_empty());
    }

    #[test]
    fn parsed_cache_digest_follows_parsed_cache() {
        const DIGEST: (u32, &str) = (13, "da5359c3e94927f0132ee09e");
        let lib = Lib::new("listcache-digest");
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        crate::vfs::create_dir_all(lib.0.join("vault/Folder")).unwrap();
        crate::vfs::copy(fixtures.join("all-blocks.xml"), lib.0.join("all-blocks.xml")).unwrap();
        let vault = fixtures.join("compat/obsidian/vault");
        for name in ["Tables.md", "HTML and links.md", "Callouts.md", "Welcome.md", "Tasks.md", "Code and math.md", "Setext.md", "Folder/Bom note.md", "Folder/Nested note.md"] {
            crate::vfs::write(lib.0.join("vault").join(name), crate::vfs::read_to_string(vault.join(name)).unwrap().replace("\r\n", "\n")).unwrap();
        }
        crate::vfs::write(lib.0.join("Properties.md"), "---\ntags: [plan, 计划]\naliases: [Roadmap]\nstatus: draft\n---\n# 路线 #idea\n\nSee [[Welcome]], ![[Tables]] and [a file](vault/Tables.md).\n\n- [ ] Ship it\n").unwrap();
        let mut s = lib.open();
        assert!(s.list().len() >= 11);
        let mut rows: Vec<(String, String)> = s.parsed.iter().map(|(id, (_, _, p))| {
            let path = s.path(id).strip_prefix(&lib.0).unwrap().to_string_lossy().replace('\\', "/");
            let reminders: Vec<_> = p.reminders.iter().map(|r| (r.expire, r.notify, r.should_notify, r.whole_day)).collect();
            let links: Vec<_> = p.links.iter().map(|l| (l.target.clone(), l.block, l.line.clone())).collect();
            (path, serde_json::json!([p.title, p.icon, p.body.to_string(), p.props.as_deref(), reminders, links, p.files, p.comments, p.tags, p.aliases]).to_string())
        }).collect();
        rows.sort();
        use sha2::Digest;
        let digest = sha2::Sha256::digest(serde_json::to_vec(&rows).unwrap()).iter().take(12).map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!((PARSED_CACHE, digest.as_str()), DIGEST, "what list() takes from a document changed: bump PARSED_CACHE and set DIGEST to ({}, {digest:?})", PARSED_CACHE + u32::from(PARSED_CACHE == DIGEST.0));
    }

    #[test]
    fn list_rereads_only_changed_files() {
        let lib = Lib::new("listcache");
        let mut s = lib.open();
        let a = s.create_from(&doc("一")).unwrap();
        let b = s.create_from(&doc("二")).unwrap();
        assert_eq!(s.list().len(), 2);
        crate::vfs::write(s.path(&b), docxml::serialize(&doc("二改"))).unwrap();
        let ap = s.path(&a);
        let stamp = crate::vfs::metadata(&ap).unwrap().modified().unwrap();
        s.parsed.get_mut(&a).unwrap().2.title = "缓存".into();
        assert_eq!(crate::vfs::metadata(&ap).unwrap().modified().unwrap(), stamp);
        let titles = |s: &mut Store| { let mut t: Vec<_> = s.list().into_iter().map(|e| e.title).collect(); t.sort(); t };
        assert_eq!(titles(&mut s), ["二改", "缓存"]);
        s.save(&a, &doc("一改")).unwrap();
        assert_eq!(titles(&mut s), ["一改", "二改"]);
        crate::vfs::remove_file(s.path(&b)).unwrap();
        assert_eq!(titles(&mut s), ["一改"]);
        assert_eq!(s.parsed.len(), 1);
    }

    #[test]
    fn reopening_after_releasing_baseline_still_detects_conflicts() {
        let lib = Lib::new("released-baseline");
        let mut s = lib.open();
        let id = s.create_from(&doc("initial")).unwrap();
        s.load_for_edit(&id, false).unwrap();
        s.forget_loaded(&id);
        crate::vfs::write(s.path(&id), docxml::serialize(&doc("external before reopen"))).unwrap();
        let reopened = s.load_for_edit(&id, false).unwrap();
        assert_eq!(reopened.title.text, "external before reopen");
        s.save(&id, &reopened).unwrap();
        let external = docxml::serialize(&doc("external after reopen"));
        crate::vfs::write(s.path(&id), &external).unwrap();
        assert!(s.save(&id, &doc("local edit")).is_err());
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), external);
    }

    fn kept(s: &Store, id: &str) -> Vec<String> { s.versions(id).iter().map(|v| s.version_text(id, &v.name).unwrap()).collect() }

    fn coloured(title: &str, body: &str) -> Document {
        docxml::parse(&format!("<title>{title}</title>\n<p><span text-color=\"red\" background-color=\"yellow\">{body}</span></p>\n")).unwrap()
    }

    #[test]
    fn an_external_revision_keeps_what_it_replaces() {
        crate::objects::snapshots(|| {
            let lib = Lib::new("external-kept");
            let mut s = lib.open();
            let id = s.create_from(&doc_with("note", "plain")).unwrap();
            let older = crate::vfs::read_to_string(s.path(&id)).unwrap();
            s.load_for_edit(&id, false).unwrap();
            s.save(&id, &coloured("note", "red words")).unwrap();
            let ours = crate::vfs::read_to_string(s.path(&id)).unwrap();
            crate::vfs::write(s.path(&id), &older).unwrap();
            assert_eq!(s.refresh_external(&id).unwrap().unwrap().plain_text(), doc_with("note", "plain").plain_text());
            assert!(kept(&s, &id).contains(&ours), "{:?}", kept(&s, &id));
            crate::vfs::write(s.path(&id), "").unwrap();
            assert!(s.refresh_external(&id).is_err());
            let n = kept(&s, &id).len();
            crate::vfs::write(s.path(&id), &ours).unwrap();
            assert!(s.refresh_external(&id).unwrap().is_some());
            assert_eq!(kept(&s, &id).len(), n);
        })
    }

    #[test]
    fn a_text_read_is_kept_whatever_the_interval() {
        crate::objects::snapshots(|| {
            let lib = Lib::new("read-kept");
            let mut s = lib.open();
            let id = s.create_from(&doc_with("note", "first")).unwrap();
            s.load_for_edit(&id, false).unwrap();
            s.save(&id, &doc_with("note", "second")).unwrap();
            s.save(&id, &doc_with("note", "third")).unwrap();
            assert_eq!(kept(&s, &id).len(), 1);
            let third = crate::vfs::read_to_string(s.path(&id)).unwrap();
            s.forget_loaded(&id);
            assert_eq!(kept(&s, &id)[0], third);
            let theirs = docxml::serialize(&coloured("note", "from the other device"));
            crate::vfs::write(s.path(&id), &theirs).unwrap();
            s.load_for_edit(&id, false).unwrap();
            s.save(&id, &doc_with("note", "fourth")).unwrap();
            assert_eq!(kept(&s, &id)[0], theirs);
            let n = kept(&s, &id).len();
            s.forget_loaded(&id);
            s.load_for_edit(&id, false).unwrap();
            s.forget_loaded(&id);
            assert_eq!(kept(&s, &id).len(), n + 1);
        })
    }

    #[test]
    fn rewrites_without_an_editor_keep_what_they_replace() {
        let lib = Lib::new("rewrites-kept");
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        let note = "<title>note</title>\n<p><span text-color=\"red\" background-color=\"yellow\">red words</span></p>\n";
        w("note.xml", note);
        w("P/B.xml", "<title>B</title>\n<p>b</p>\n");
        let was = "<title>Out</title>\n<p><span text-color=\"red\">red</span> <cite type=\"doc\" href=\"P/B.xml\" file-type=\"docx\">B</cite></p>\n";
        w("Out.xml", was);
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| s.index.iter().find(|(_, m)| m.rel == rel).map(|(k, _)| k.clone()).unwrap();
        let id = by_rel("note.xml", &s);
        s.rename(&id, "renamed").unwrap();
        assert_eq!(kept(&s, &id), vec![note.to_string()]);
        let out = by_rel("Out.xml", &s);
        s.rename(&by_rel("P", &s), "R").unwrap();
        assert!(crate::vfs::read_to_string(lib.0.join("Out.xml")).unwrap().contains("href=\"R/B.xml\""));
        assert_eq!(kept(&s, &out), vec![was.to_string()]);
    }

    fn dev(id: &str) -> Device { Device { id: id.into(), ..Default::default() } }

    #[test]
    fn the_write_lock_is_local_and_shared_by_the_key() {
        let lib = Lib::new("local-lock");
        let mut a = Store::open_as(lib.0.to_path_buf(), &uuid::Uuid::new_v4().to_string(), device()).unwrap();
        let key = library_key(&lib.0);
        a.create_from(&doc("甲")).unwrap();
        assert!(a.lock_path().fs_is_file() && !lib.0.join(".ohmynote/.lock").fs_exists());
        a.begin_batch().unwrap();
        let wrote = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let other = {
            let (root, key, wrote) = (lib.0.to_path_buf(), key.clone(), wrote.clone());
            std::thread::spawn(move || {
                let mut b = Store::open_as(root, &key, device()).unwrap();
                b.create_from(&doc("乙")).unwrap();
                wrote.store(true, std::sync::atomic::Ordering::SeqCst);
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!wrote.load(std::sync::atomic::Ordering::SeqCst));
        a.create_from(&doc("丙")).unwrap();
        a.end_batch().unwrap();
        other.join().unwrap();
        assert!(wrote.load(std::sync::atomic::Ordering::SeqCst));
        let mut titles: Vec<String> = a.list().into_iter().map(|e| e.title).collect();
        titles.sort();
        assert_eq!(titles, ["丙", "乙", "甲"]);
        let was = a.lock_path();
        assert!(was.ends_with(format!("{}.lock", a.library_id())));
        a.renew_library_id().unwrap();
        assert!(a.lock_path() != was && a.lock_path().ends_with(format!("{}.lock", a.library_id())));
        a.create_from(&doc("丁")).unwrap();
        assert!(a.lock_path().fs_is_file());
    }

    #[test]
    fn a_field_this_build_does_not_know_outlives_its_edits() {
        let lib = Lib::new("unknown-field");
        let mut s = lib.open();
        let x = s.create_from(&doc("飞书页")).unwrap();
        let link = serde_json::json!({ "node": "wikcnX", "obj": "doxcnX", "url": "https://x.feishu.cn/wiki/wikcnX" });
        meta::commit(&lib.0, &device(), &Default::default(), vec![(x.clone(), "feishu".into(), link.clone()), ("_root".into(), "feishu".into(), link.clone())], &mut vec![]).unwrap();
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![(x.clone(), "feishu:other".into(), link.clone())], &mut vec![]).unwrap();
        let mut s = lib.open();
        let mut d = s.load(&x).unwrap();
        d.title = crate::model::RichText::plain("改过的标题");
        s.save(&x, &d).unwrap();
        s.set_pinned(&x, true).unwrap();
        let folder = s.create_folder("夹", None).unwrap();
        s.move_in_tree(&x, Some(&folder), None).unwrap();
        s.set_width(&x, PageWidth::Wide).unwrap();
        drop(s);
        let mut s = lib.open();
        assert!(s.list().iter().any(|e| e.id == x && e.meta.pinned));
        let m = meta::load(&lib.0, &device().id, &mut vec![]);
        assert_eq!((m.get(&x, "feishu"), m.get("_root", "feishu"), m.get(&x, "feishu:other")), (Some(&link), Some(&link), Some(&link)));
    }

    #[test]
    fn the_merged_view_is_reread_only_when_a_device_file_changed() {
        let lib = Lib::new("merged-cache");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("共享")).unwrap();
        let first = meta::cached(&lib.0, "aaaa", &meta::Merged::default(), &mut vec![]);
        assert!(meta::cached(&lib.0, "aaaa", &first, &mut vec![]).get(&x, "path").is_some());
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![(x.clone(), "pinned".into(), true.into())], &mut vec![]).unwrap();
        assert_eq!(meta::cached(&lib.0, "aaaa", &first, &mut vec![]).get(&x, "pinned"), Some(&serde_json::Value::Bool(true)));
        a.set_width(&x, PageWidth::Wide).unwrap();
        let m = a.list().into_iter().find(|e| e.id == x).unwrap().meta;
        assert!(m.pinned && m.width == Some(PageWidth::Wide));
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![(x.clone(), "pinned".into(), false.into())], &mut vec![]).unwrap();
        a.set_width(&x, PageWidth::Standard).unwrap();
        assert!(!a.list().into_iter().find(|e| e.id == x).unwrap().meta.pinned);
    }

    #[test]
    fn a_shard_write_stopped_part_way_leaves_each_shard_old_or_new() {
        let lib = Lib::new("meta-crash");
        let d = dev("cccc");
        let ids: Vec<String> = (0..400).map(|i| format!("item-{i:03}")).collect();
        let set = |on: bool| ids.iter().map(|i| (i.clone(), "pinned".to_string(), serde_json::Value::Bool(on))).collect::<Vec<_>>();
        meta::commit(&lib.0, &d, &Default::default(), set(true), &mut vec![]).unwrap();
        let shards = || -> Vec<PathBuf> {
            let mut out = vec![];
            let mut todo = vec![lib.0.to_path_buf()];
            while let Some(dir) = todo.pop() {
                for e in std::fs::read_dir(&dir).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() { todo.push(p) }
                    else if p.parent().is_some_and(|d| d.ends_with("cccc")) && p.extension().is_some_and(|x| x == "json") && p.file_name() != Some("device.json".as_ref()) { out.push(p) }
                }
            }
            out.sort();
            out
        };
        let state = |p: &Path| -> Option<bool> {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap_or_else(|e| panic!("{} torn: {e}", p.display()));
            let pins: Vec<bool> = v["items"].as_object().unwrap().values().map(|f| f["pinned"][0].as_bool().unwrap()).collect();
            assert!(pins.iter().all(|b| *b == pins[0]), "{} mixes old and new", p.display());
            pins.first().copied()
        };
        let before = shards();
        assert!(before.len() > 32, "the items spread over the shards: {}", before.len());
        for stop in [0, 1, 7, 30, 63] {
            meta::set_crash_after(Some(stop));
            let r = meta::commit(&lib.0, &d, &Default::default(), set(false), &mut vec![]);
            meta::set_crash_after(None);
            assert!(r.is_err(), "the write stopped after {stop} shards");
            let after = shards();
            assert_eq!(after, before, "no shard lost or added");
            let new = after.iter().filter(|p| state(p) == Some(false)).count();
            assert!(new <= stop, "{new} shards new after {stop} written");
            meta::commit(&lib.0, &d, &Default::default(), set(true), &mut vec![]).unwrap();
        }
        std::fs::write(before[0].with_extension("json.0000.tmp"), b"{ torn").unwrap();
        meta::commit(&lib.0, &d, &Default::default(), set(false), &mut vec![]).unwrap();
        assert!(shards().iter().all(|p| state(p) == Some(false)));
    }

    fn loads() -> usize { META_LOADS.with(|n| n.get()) }
    fn pinned(s: &mut Store, id: &str) -> bool { s.list().into_iter().find(|e| e.id == id).unwrap().meta.pinned }
    fn other_pins(lib: &Lib, by: &str, id: &str, on: bool) {
        meta::commit(&lib.0, &dev(by), &Default::default(), vec![(id.into(), "pinned".into(), on.into())], &mut vec![]).unwrap();
    }

    #[test]
    fn nothing_is_read_again_until_a_device_file_changes() {
        let lib = Lib::new("meta-held");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("共享")).unwrap();
        a.list();
        let n = loads();
        a.list();
        a.list();
        assert_eq!(loads(), n, "nothing changed: nothing read again");
        a.set_width(&x, PageWidth::Wide).unwrap();
        assert!(a.list().into_iter().find(|e| e.id == x).unwrap().meta.width == Some(PageWidth::Wide));
        assert_eq!(loads(), n, "its own write: nothing read again");
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x));
        assert_eq!(loads(), n + 1);
        a.list();
        assert_eq!(loads(), n + 1);
    }

    #[test]
    fn opening_pages_reads_nothing_again() {
        let lib = Lib::new("meta-touch");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let (x, y) = (a.create_from(&doc("甲")).unwrap(), a.create_from(&doc("乙")).unwrap());
        a.list();
        let n = loads();
        for _ in 0..3 {
            a.touch(&x).unwrap();
            a.flush_view_state().unwrap();
            a.touch(&y).unwrap();
            a.set_width(&y, PageWidth::Wide).unwrap();
            a.flush_view_state().unwrap();
        }
        assert_eq!(loads(), n, "opening pages: nothing read again");
        let opened = a.list().into_iter().find(|e| e.id == y).unwrap().meta.opened;
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert_eq!(b.list().into_iter().find(|e| e.id == y).unwrap().meta.opened, opened);
    }

    #[test]
    fn a_folder_emptied_here_stays() {
        let lib = Lib::new("emptied");
        let mut s = lib.open();
        let w = |rel: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, "# x\n").unwrap(); };
        w("指南/甲.md");
        w("指南/乙.md");
        w("旧/丙.md");
        crate::vfs::create_dir_all(lib.0.join("Untitled")).unwrap();
        crate::vfs::write(lib.0.join("Untitled/photo.png"), "png").unwrap();
        let list = s.list();
        let id = |rel: &str| list.iter().find(|e| e.meta.rel == rel).unwrap().id.clone();
        let (guide, old, a, b, c) = (id("指南"), id("旧"), id("指南/甲.md"), id("指南/乙.md"), id("旧/丙.md"));
        assert_eq!(guide, meta::path_id("指南/"));
        s.move_in_tree(&a, None, None).unwrap();
        assert!(!s.index[&guide].kept, "not empty yet");
        s.move_in_tree(&b, None, None).unwrap();
        s.delete(&c, None).unwrap();
        let shown = |s: &mut Store| { let mut v: Vec<String> = s.list().iter().filter(|e| e.meta.folder.is_some()).map(|e| e.meta.rel.clone()).collect(); v.sort(); v };
        assert_eq!(shown(&mut s), ["Untitled", "指南", "旧"]);
        assert!(lib.0.join("指南").fs_is_dir() && lib.0.join("旧").fs_is_dir());
        let mut again = lib.open();
        assert_eq!(shown(&mut again), ["Untitled", "指南", "旧"]);
        assert!(again.index[&guide].kept && again.index[&old].kept);
    }

    #[test]
    fn a_code_folder_lists_its_notes_only() {
        let lib = Lib::new("code-folder");
        let mut s = lib.open();
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        w("app/package.json", "{}");
        w("app/README.md", "# App\n");
        w("app/node_modules/left-pad/README.md", "# left-pad\n");
        w("app/build/out.md", "generated\n");
        w("app/src/deep/main.rs", "fn main() {}\n");
        w("app/docs/guide.md", "# Guide\n");
        w("app/docs/draft.md", "# Draft\n");
        w("app/.gitignore", "docs/draft.md\nscratch/\n");
        w("app/scratch/todo.md", "x\n");
        w("app/pom.xml", "<?xml version=\"1.0\"?>\n<project><modelVersion>4.0.0</modelVersion></project>\n");
        w("app/res/layout/main.xml", "<LinearLayout/>\n");
        w("app/notes.xml", "<title>Notes</title>\n<p>ours</p>\n");
        w("app/dev.sqlite", "SQLite format 3\0 but not a table of ours");
        w("app/.git/info/exclude", "private.md\n");
        w("app/private.md", "x\n");
        w("journal/build/day.md", "# Day\n");
        w("journal/target/goal.md", "# Goal\n");
        crate::vfs::create_dir_all(lib.0.join("empty/inner")).unwrap();
        let mine = s.create_folder("我的空文件夹", None).unwrap();
        let list = s.list();
        let mut rels: Vec<String> = list.iter().map(|e| if e.meta.folder.is_some() { format!("{}/", e.meta.rel) } else { e.meta.rel.clone() }).collect();
        rels.sort();
        assert_eq!(rels, ["app/", "app/README.md", "app/docs/", "app/docs/guide.md", "app/notes.xml", "empty/", "empty/inner/", "journal/", "journal/build/", "journal/build/day.md", "journal/target/", "journal/target/goal.md", "我的空文件夹/"]);
        assert!(list.iter().any(|e| e.id == mine), "made here: shown though empty");
        let disk = lib.index();
        assert!(disk.keys().all(|k| rels.contains(k)), "nothing else written down: {:?}", disk.keys().filter(|k| !rels.contains(k)).collect::<Vec<_>>());
        w("app/res/layout/main.xml", "<title>Layout notes</title>\n");
        assert!(s.list().iter().any(|e| e.meta.rel == "app/res/layout/main.xml"));
    }

    #[test]
    fn what_the_finder_does_shows_at_the_next_look() {
        let lib = Lib::new("finder");
        let mut s = lib.open();
        let rels = |s: &mut Store| { let mut r: Vec<String> = s.list().iter().map(|e| if e.meta.folder.is_some() { format!("{}/", e.meta.rel) } else { e.meta.rel.clone() }).collect(); r.sort(); r };
        let before = rels(&mut s);
        let mut poll = FolderShape::default();
        let mut shape = poll.poll(&lib.0);
        let mut changed = |want: bool| { let now = poll.poll(&lib.0); assert_eq!(now, Store::shape_at(&lib.0)); assert_eq!(now != shape, want); shape = now; };
        crate::vfs::create_dir_all(lib.0.join("未命名文件夹")).unwrap();
        crate::vfs::write(lib.0.join("未命名文件夹/.DS_Store"), "x").unwrap();
        changed(true);
        assert_eq!(rels(&mut s), [before.clone(), vec!["未命名文件夹/".into()]].concat());
        crate::vfs::create_dir_all(lib.0.join("拷进来/子")).unwrap();
        crate::vfs::write(lib.0.join("拷进来/a.md"), "# A\n").unwrap();
        crate::vfs::write(lib.0.join("拷进来/子/b.md"), "# B\n").unwrap();
        changed(true);
        assert!(rels(&mut s).ends_with(&["拷进来/".into(), "拷进来/a.md".into(), "拷进来/子/".into(), "拷进来/子/b.md".into(), "未命名文件夹/".into()]));
        crate::vfs::write(lib.0.join("未命名文件夹/c.md"), "# C\n").unwrap();
        changed(true);
        assert!(rels(&mut s).contains(&"未命名文件夹/c.md".into()));
        crate::vfs::rename(lib.0.join("拷进来/a.md"), lib.0.join("拷进来/a2.md")).unwrap();
        changed(true);
        let now = rels(&mut s);
        assert!(now.contains(&"拷进来/a2.md".into()) && !now.contains(&"拷进来/a.md".into()));
        crate::vfs::remove_file(lib.0.join("拷进来/子/b.md")).unwrap();
        changed(true);
        assert!(rels(&mut s).ends_with(&["拷进来/".into(), "拷进来/a2.md".into(), "拷进来/子/".into(), "未命名文件夹/".into(), "未命名文件夹/c.md".into()]));
        crate::vfs::write(lib.0.join("拷进来/子/photo.png"), "png").unwrap();
        changed(true);
        assert!(rels(&mut s).contains(&"拷进来/子/".into()), "a folder of pictures shows");
        crate::vfs::remove_file(lib.0.join("拷进来/子/photo.png")).unwrap();
        crate::vfs::write(lib.0.join("拷进来/子/notes.txt"), "x").unwrap();
        changed(true);
        assert!(!rels(&mut s).contains(&"拷进来/子/".into()), "only files that are not notes or pictures: left out");
        crate::vfs::write(lib.0.join("拷进来/a2.md"), "# A saved\n").unwrap();
        changed(false);
    }

    #[test]
    fn what_is_hidden_now_keeps_its_entry() {
        let lib = Lib::new("hidden-kept");
        let mut s = lib.open();
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        w("proj/README.md", "# Proj\n");
        w("proj/build/notes.md", "# Notes\n");
        let id = |s: &mut Store| s.list().into_iter().find(|e| e.meta.rel == "proj/build/notes.md").map(|e| e.id);
        let was = id(&mut s).expect("a folder called build of notes");
        s.set_pinned(&was, true).unwrap();
        w("proj/package.json", "{}");
        assert_eq!(id(&mut s), None, "beside package.json, build is output");
        let n = loads();
        s.list();
        s.list();
        assert_eq!(loads(), n, "hidden, not gone: nothing read again");
        assert!(lib.index().contains_key("proj/build/notes.md"));
        crate::vfs::remove_file(lib.0.join("proj/package.json")).unwrap();
        assert_eq!(id(&mut s).as_deref(), Some(was.as_str()));
        assert!(s.list().into_iter().any(|e| e.id == was && e.meta.pinned), "its settings kept");
    }

    #[test]
    fn a_file_not_here_yet_keeps_nothing_read_again_until_it_arrives() {
        let lib = Lib::new("meta-absent");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![("far".into(), "path".into(), "远方.md".into()), ("far".into(), "pinned".into(), true.into())], &mut vec![]).unwrap();
        assert!(a.list().iter().all(|e| e.id != "far"), "not here: not listed");
        let n = loads();
        a.list();
        a.list();
        assert_eq!(loads(), n, "only its file is missing: nothing read again");
        a.set_width(&x, PageWidth::Wide).unwrap();
        a.list();
        assert_eq!(loads(), n);
        assert_eq!(meta::load(&lib.0, "aaaa", &mut vec![]).get("far", "pinned"), Some(&serde_json::Value::Bool(true)));
        crate::vfs::write(lib.0.join("远方.md"), "# 远方\n").unwrap();
        let far = a.list().into_iter().find(|e| e.id == "far").expect("arrived: listed by its device's id");
        assert!(far.meta.pinned);
        assert_eq!(loads(), n + 1);
        a.list();
        assert_eq!(loads(), n + 1);
    }

    #[test]
    fn another_devices_write_reaches_list_and_saving() {
        let lib = Lib::new("meta-other");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x), "list sees it");
        other_pins(&lib, "bbbb", &x, false);
        a.set_width(&x, PageWidth::Wide).unwrap();
        let merged = meta::load(&lib.0, "aaaa", &mut vec![]);
        assert_eq!(merged.get(&x, "pinned"), Some(&serde_json::Value::Bool(false)));
        assert!(merged.get(&x, "width").is_some());
        let m = a.list().into_iter().find(|e| e.id == x).unwrap().meta;
        assert!(!m.pinned && m.width == Some(PageWidth::Wide));
        a.set_pinned(&x, true).unwrap();
        assert_eq!(meta::load(&lib.0, "aaaa", &mut vec![]).get(&x, "pinned"), Some(&serde_json::Value::Bool(true)));
    }

    #[test]
    fn a_device_file_removed_or_added_is_noticed() {
        let lib = Lib::new("meta-files");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x));
        crate::vfs::remove_dir_all(meta::dir(&lib.0).join("bbbb")).unwrap();
        assert!(!pinned(&mut a, &x), "its file gone, so is what it said");
        other_pins(&lib, "cccc", &x, true);
        assert!(pinned(&mut a, &x), "a new device's file");
    }

    #[test]
    fn a_rewrite_with_the_same_size_and_time_is_noticed() {
        let lib = Lib::new("meta-same-time");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        other_pins(&lib, "bbbb", &x, true);
        assert!(pinned(&mut a, &x));
        meta::seen_as_changed(&lib.0, a.merged.get_mut());
        let path = lib.dev_file("bbbb", &x);
        let was = crate::vfs::metadata(&path).unwrap();
        let text = crate::vfs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("true").count(), 1);
        crate::vfs::write(&path, text.replace("true", "null")).unwrap();
        crate::vfs::File::options().write(true).open(&path).unwrap().set_modified(was.modified().unwrap()).unwrap();
        let now = crate::vfs::metadata(&path).unwrap();
        assert_eq!((now.len(), now.modified().unwrap()), (was.len(), was.modified().unwrap()));
        meta::change_times_held(&lib.0, a.merged.get_mut());
        assert!(!pinned(&mut a, &x));
        meta::seen_as_changed(&lib.0, a.merged.get_mut());
        crate::vfs::write(&path, crate::vfs::read_to_string(&path).unwrap().replace("null", "true")).unwrap();
        meta::change_times_held(&lib.0, a.merged.get_mut());
        assert!(pinned(&mut a, &x));
    }

    #[test]
    fn a_file_is_trusted_on_its_stat_only_a_tick_after_it_changed() {
        let t = web_time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000);
        let s = |len, changed| meta::Stat { len, modified: Some(t), written: 7, changed: Some(changed), dataless: false };
        let sec = std::time::Duration::from_secs(1);
        assert!(meta::racy(&s(1, t), t) && meta::racy(&s(1, t), t + sec) && meta::racy(&s(1, t + sec), t));
        assert!(!meta::racy(&s(1, t), t + 2 * sec) && !meta::racy(&meta::Stat { changed: None, ..s(1, t) }, t));
        assert!(!meta::racy(&meta::Stat { dataless: true, ..s(1, t) }, t));
        let settled = meta::Seen { stat: s(1, t), contents: None };
        assert!(meta::unchanged(&settled, &s(1, t), || unreachable!()));
        assert!(!meta::unchanged(&settled, &s(2, t), || unreachable!()));
        let racy = meta::Seen { stat: s(1, t), contents: Some(42) };
        assert!(meta::unchanged(&racy, &s(1, t), || 42));
        assert!(!meta::unchanged(&racy, &s(1, t), || 43));
        assert!(!meta::unchanged(&racy, &s(1, t + sec), || unreachable!()));
        let lib = Lib::new("meta-racy");
        crate::vfs::create_dir_all(&lib.0).unwrap();
        let p = lib.0.join("f.json");
        crate::vfs::write(&p, "{}").unwrap();
        let st = meta::stat(&p, Some(&crate::vfs::metadata(&p).unwrap()));
        let Some(changed) = st.changed else { return };
        assert!(meta::seen(&p, st.clone(), changed).contents.is_some());
        assert!(meta::seen(&p, st, changed + 2 * sec).contents.is_none());
    }

    #[test]
    fn devices_are_named_or_labelled() {
        let d = Device { id: "9b2f0c1e".into(), name: String::new(), platform: "macos".into() };
        assert_eq!(d.label(), "macOS 9b2f");
        assert_eq!(Device { name: " Sida 的 MacBook ".into(), ..d.clone() }.label(), "Sida 的 MacBook");
        assert_eq!(Device { platform: String::new(), ..d }.label(), "? 9b2f");
        set_device_name("书房的 Mac");
        assert_eq!(device().name, "书房的 Mac");
        set_device_name("");
    }

    #[test]
    fn format_4_moves_to_device_files() {
        let lib = Lib::new("v4to5");
        STAY_4.with(|k| k.set(true));
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let f = s.create_folder("夹", None).unwrap();
        let b = s.create_from_in(&doc("乙"), Some(&f)).unwrap();
        s.set_pinned(&a, true).unwrap();
        s.set_width(&b, PageWidth::Wide).unwrap();
        let mut st = s.settings();
        st.set_history_retention_days(30);
        st.scroll_top.insert(a.clone(), [3., 12.5]);
        st.look = Some(FolderLook { theme: Some("墨".into()), ..Default::default() });
        s.save_settings(&st).unwrap();
        drop(s);
        assert_eq!(Store::format_at(&lib.0), 4);
        STAY_4.with(|k| k.set(false));
        let mut s = lib.open();
        assert!(s.v6 && Store::format_at(&lib.0) == 6, "{:?}", s.warnings);
        assert!(meta::dir(&lib.0).join(device().id).fs_is_dir() && lib.0.join(".ohmynote/index.json.v4").fs_is_file() && !lib.0.join(".ohmynote/index.json").fs_exists());
        let list = s.list();
        let by = |id: &str| list.iter().find(|e| e.id == id).unwrap().meta.clone();
        assert!(by(&a).pinned && by(&b).width == Some(PageWidth::Wide) && by(&b).parent.as_deref() == Some(f.as_str()));
        assert_eq!(s.history_retention_days(), 30);
        assert_eq!(s.scroll_top(&a), Some((3, 12.5)));
        assert_eq!(meta::load(&lib.0, &device().id, &mut vec![]).get(meta::FOLDER_ITEM, "look.theme").and_then(|v| v.as_str()), Some("墨"));
        STAY_4.with(|k| k.set(true));
        let lib4 = Lib::new("v4open");
        let mut old = lib4.open();
        STAY_4.with(|k| k.set(false));
        let x = old.create_from(&doc("丙")).unwrap();
        let mut new = lib4.open();
        assert!(new.v6 && new.list().iter().any(|e| e.id == x));
        assert!(old.set_pinned(&x, true).unwrap_err().to_string().contains("新格式"));
    }

    fn in_order(s: &mut Store, parent: Option<&str>) -> Vec<String> {
        let mut v: Vec<(bool, u64, std::cmp::Reverse<u64>, String)> = s.list().into_iter().filter(|e| e.meta.parent.as_deref() == parent && !e.meta.local())
            .map(|e| { let p = e.meta.place(); (!p.0, p.1, p.2, e.id) }).collect();
        v.sort();
        v.into_iter().map(|x| x.3).collect()
    }

    #[test]
    fn format_5_moves_to_6() {
        let lib = Lib::new("v5to6");
        STAY_5.with(|k| k.set(true));
        let mut s = lib.open();
        STAY_5.with(|k| k.set(false));
        assert!(s.v5 && !s.v6);
        let f = s.create_folder("夹", None).unwrap();
        let kids: Vec<String> = ["一", "二", "三", "四"].iter().map(|t| s.create_from_in(&doc(t), Some(&f)).unwrap()).collect();
        s.move_in_tree(&kids[3], Some(&f), Some(&kids[0])).unwrap();
        s.set_pinned(&kids[1], true).unwrap();
        let gone = kids[2].clone();
        s.delete(&gone, None).unwrap();
        let order = in_order(&mut s, Some(&f));
        drop(s);
        let state = |lib: &Lib| {
            let mut s = lib.open();
            assert!(s.v6 && Store::format_at(&lib.0) == 6, "{:?}", s.warnings);
            let trash: Vec<(String, Option<String>)> = s.list_trash().into_iter().map(|t| (t.id, t.parent)).collect();
            (in_order(&mut s, Some(&f)), trash, s.list().into_iter().find(|e| e.id == kids[1]).unwrap().meta.pinned)
        };
        let first = state(&lib);
        assert_eq!(first, (order.clone(), vec![(gone.clone(), Some(f.clone()))], true));
        let trash = lib.0.join(".ohmynote/trash");
        assert!(trash.join("index.json.v5").fs_is_file() && !trash.join("index.json").fs_exists());
        let file = lib.meta_text();
        assert!(file.contains("\"trashed\"") && file.contains("\"order\": [\n"), "{file}");
        let marker = lib.0.join(".ohmynote/format.json");
        let m: FormatMarker = reread(&marker).unwrap();
        write_atomic(&marker, &serde_json::to_vec(&FormatMarker { format: 5, id: m.id }).unwrap()).unwrap();
        crate::vfs::rename(trash.join("index.json.v5"), trash.join("index.json")).unwrap();
        let mine = lib.meta_text();
        assert_eq!(state(&lib), first);
        let keys = |t: &str| -> Vec<String> { let v: serde_json::Value = serde_json::from_str(t).unwrap(); kids.iter().filter_map(|k| v["items"][k]["order"][0].as_str().map(str::to_string)).collect() };
        assert_eq!(keys(&lib.meta_text()), keys(&mine));
        let mut s = lib.open();
        s.restore(&gone).unwrap();
        assert_eq!(s.list().into_iter().find(|e| e.id == gone).unwrap().meta.parent.as_deref(), Some(f.as_str()));
        assert!(s.list_trash().is_empty());
        STAY_5.with(|k| k.set(true));
        let lib5 = Lib::new("v5open");
        let mut old = lib5.open();
        STAY_5.with(|k| k.set(false));
        let x = old.create_from(&doc("丙")).unwrap();
        let mut new = lib5.open();
        assert!(new.v6 && new.list().iter().any(|e| e.id == x));
        assert!(old.set_pinned(&x, true).unwrap_err().to_string().contains("新格式"));
        let marker = lib5.0.join(".ohmynote/format.json");
        let m: FormatMarker = reread(&marker).unwrap();
        write_atomic(&marker, &serde_json::to_vec(&FormatMarker { format: FORMAT + 1, id: m.id }).unwrap()).unwrap();
        assert!(Store::open_as(lib5.0.to_path_buf(), &library_key(&lib5.0), device()).is_err());
    }

    #[test]
    fn devices_share_the_trash() {
        let lib = Lib::new("trash-devices");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let [x, y, z] = ["甲", "乙", "丙"].map(|t| a.create_from(&doc(t)).unwrap());
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        b.list();
        a.delete(&x, None).unwrap();
        b.delete(&y, None).unwrap();
        let ids = |s: &mut Store| { let mut v: Vec<String> = s.list_trash().into_iter().map(|t| t.id).collect(); v.sort(); v };
        let both = { let mut v = vec![x.clone(), y.clone()]; v.sort(); v };
        assert_eq!(ids(&mut a), both);
        assert_eq!(ids(&mut b), both);
        a.delete(&z, None).unwrap();
        assert!(ids(&mut b).contains(&z));
        b.restore(&z).unwrap();
        assert!(!ids(&mut a).contains(&z) && a.list().iter().any(|e| e.id == z));
        let file = a.trash_path(&x);
        let away = lib.0.join("away.xml");
        crate::vfs::rename(&file, &away).unwrap();
        assert!(!ids(&mut b).contains(&x));
        crate::vfs::rename(&away, &file).unwrap();
        assert!(ids(&mut b).contains(&x));
        b.purge(&x).unwrap();
        assert!(!ids(&mut a).contains(&x));
        assert!(lib.dev_text("bbbb").contains("\"purged\""));
    }

    fn unshard(lib: &Lib, d: &str) {
        let own = meta::dir(&lib.0).join(d);
        let device: serde_json::Value = reread(&own.join("device.json")).unwrap();
        let v = serde_json::json!({ "v": 1, "device": device, "items": lib.dev_items(d)["items"] });
        crate::vfs::remove_dir_all(&own).unwrap();
        crate::vfs::write(meta::dir(&lib.0).join(format!("{d}.json")), serde_json::to_vec_pretty(&v).unwrap()).unwrap();
    }

    fn view(lib: &Lib) -> BTreeMap<String, BTreeMap<String, (serde_json::Value, u64, String)>> {
        meta::load(&lib.0, "", &mut vec![]).items.into_iter().map(|(id, f)| (id, f.into_iter().map(|(k, w)| (k, (w.v, w.ts, w.dev))).collect())).collect()
    }

    fn contents(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        crate::vfs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".json")).map(|e| (e.file_name().to_string_lossy().into_owned(), crate::vfs::read(e.path()).unwrap())).collect()
    }

    fn written_stamps(dir: &Path) -> BTreeMap<String, u64> {
        crate::vfs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".json")).map(|e| {
            let m = crate::vfs::metadata(e.path()).unwrap();
            (e.file_name().to_string_lossy().into_owned(), meta::written(&e.path(), Some(&m), false))
        }).collect()
    }

    fn whole_file_library(lib: &Lib) -> (String, Vec<String>) {
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let f = a.create_folder("夹", None).unwrap();
        let p: Vec<String> = (0..8).map(|n| a.create_from_in(&doc(&format!("页{n}")), Some(&f)).unwrap()).collect();
        a.move_in_tree(&p[0], Some(&f), None).unwrap();
        a.set_pinned(&p[1], true).unwrap();
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        b.list();
        b.set_width(&p[2], PageWidth::Wide).unwrap();
        b.move_in_tree(&p[5], Some(&f), Some(&p[1])).unwrap();
        b.set_pinned(&p[1], false).unwrap();
        a.delete(&p[3], None).unwrap();
        a.delete(&p[4], None).unwrap();
        a.purge(&p[4]).unwrap();
        drop((a, b));
        unshard(lib, "aaaa");
        unshard(lib, "bbbb");
        (f, p)
    }

    #[test]
    fn whole_device_files_become_shards() {
        let lib = Lib::new("to-shards");
        let (f, p) = whole_file_library(&lib);
        let before = view(&lib);
        assert!(before[&p[4]].contains_key("purged") && before[&p[3]].contains_key("trashed") && before[&p[2]].contains_key("width"));
        let listed = |lib: &Lib| {
            let mut c = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("cccc")).unwrap();
            let mut l: Vec<(String, Meta)> = c.list().into_iter().map(|e| (e.id, e.meta)).collect();
            l.sort_by(|a, b| a.0.cmp(&b.0));
            let mut t: Vec<String> = c.list_trash().into_iter().map(|t| t.id).collect();
            t.sort();
            (l, t, in_order(&mut c, Some(&f)))
        };
        let list = listed(&lib);
        assert_eq!(list.1, vec![p[3].clone()]);
        let whole = crate::vfs::read(meta::dir(&lib.0).join("aaaa.json")).unwrap();
        crate::vfs::write(meta::dir(&lib.0).join("aaaa.json.bak"), &whole).unwrap();
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        let d = meta::dir(&lib.0);
        assert!(d.join("aaaa").fs_is_dir() && !d.join("aaaa.json").fs_exists() && !d.join("aaaa.tmp").fs_exists());
        assert!(!d.join("aaaa.json.bak").fs_exists());
        assert_eq!(crate::vfs::read(d.join("aaaa.json.single")).unwrap(), whole);
        assert!(d.join("bbbb.json").fs_is_file() && !d.join("bbbb").fs_exists(), "the other device's stays whole");
        assert_eq!(view(&lib), before);
        assert!(a.list().iter().any(|e| e.id == p[0]));
        assert_eq!(listed(&lib), list);
        drop(a);
        Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(d.join("bbbb").fs_is_dir() && !d.join("bbbb.json").fs_exists() && d.join("bbbb.json.single").fs_is_file());
        assert_eq!(view(&lib), before);
        assert_eq!(listed(&lib), list);
        let stamps = written_stamps(&d.join("aaaa"));
        let a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(!meta::needs_shards(&lib.0, "aaaa") && a.warnings.is_empty());
        assert_eq!(written_stamps(&d.join("aaaa")), stamps);
        drop(a);
        let t = meta::now_ms();
        let open_at = |days: u64| {
            meta::CLOCK.with(|c| c.set(Some(t + days * meta::DAY_MS)));
            let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
            a.list();
            assert!(d.join("aaaa.json.single").fs_is_file(), "not on the way to the first list");
            a.list();
            meta::CLOCK.with(|c| c.set(None));
        };
        open_at(29);
        assert!(d.join("aaaa.json.single").fs_is_file());
        open_at(31);
        assert!(!d.join("aaaa.json.single").fs_exists() && d.join("bbbb.json.single").fs_is_file());
        assert_eq!(view(&lib), before);
    }

    #[test]
    fn a_conversion_cut_short_ends_the_same() {
        let lib = Lib::new("to-shards-crash");
        whole_file_library(&lib);
        let d = meta::dir(&lib.0);
        let whole = crate::vfs::read(d.join("aaaa.json")).unwrap();
        meta::to_shards(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        let (shards, before) = (contents(&d.join("aaaa")), view(&lib));
        crate::vfs::remove_dir_all(d.join("aaaa")).unwrap();
        crate::vfs::write(d.join("aaaa.json"), &whole).unwrap();
        crate::vfs::create_dir_all(d.join("aaaa.tmp")).unwrap();
        crate::vfs::write(d.join("aaaa.tmp/07.json"), b"{ half").unwrap();
        assert!(!view(&lib).is_empty(), "the folder half made is not read");
        let a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        assert!(!d.join("aaaa.tmp").fs_exists() && !d.join("aaaa.json").fs_exists());
        assert_eq!((contents(&d.join("aaaa")), view(&lib)), (shards.clone(), before.clone()));
        drop(a);
        crate::vfs::write(d.join("aaaa.json"), &whole).unwrap();
        assert_eq!(view(&lib), before, "the folder counts, not the file");
        let stamps = written_stamps(&d.join("aaaa"));
        let a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        assert!(!d.join("aaaa.json").fs_exists());
        assert_eq!(written_stamps(&d.join("aaaa")), stamps, "the shards are not written again");
        assert_eq!((contents(&d.join("aaaa")), view(&lib)), (shards, before));
    }

    #[test]
    fn a_change_rewrites_its_shard_only() {
        let lib = Lib::new("shard-write");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let ids: Vec<String> = (0..40).map(|n| a.create_from(&doc(&format!("页{n}")))).collect::<Result<_>>().unwrap();
        a.list();
        let own = meta::dir(&lib.0).join("aaaa");
        let before = written_stamps(&own);
        assert!(before.len() > 20, "{before:?}");
        a.set_pinned(&ids[7], true).unwrap();
        let after = written_stamps(&own);
        let changed: Vec<&String> = before.keys().filter(|k| before.get(*k) != after.get(*k)).collect();
        assert_eq!(changed, vec![&format!("{:02x}.json", meta::shard_of(&ids[7]))]);
    }

    fn gone_of(lib: &Lib, d: &str, id: &str) -> bool { lib.dev_items(d)["items"][id]["gone"].is_array() }

    #[test]
    fn a_file_deleted_outside_gets_a_tombstone() {
        let lib = Lib::new("gone");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        a.list();
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(b.list().iter().any(|e| e.id == x));
        let file = a.path(&x);
        let text = crate::vfs::read(&file).unwrap();
        crate::vfs::remove_file(&file).unwrap();
        assert!(!a.list().iter().any(|e| e.id == x));
        assert!(gone_of(&lib, "aaaa", &x) && view(&lib)[&x]["path"].0.is_null());
        assert!(!b.list().iter().any(|e| e.id == x), "the other device leaves it out too");
        assert!(!lib.index().values().any(|e| e.id == x));
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![(x.clone(), "path".into(), "甲.xml".into())], &mut vec![]).unwrap();
        crate::vfs::write(&file, &text).unwrap();
        assert!(a.list().iter().any(|e| e.id == x));
        assert!(b.list().iter().any(|e| e.id == x));
    }

    #[test]
    fn a_file_put_back_where_it_was_takes_its_id_again() {
        let lib = Lib::new("gone-back");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        let y = a.create_from(&doc("乙")).unwrap();
        a.set_pinned(&x, true).unwrap();
        a.initialize_manual_order().unwrap();
        a.list();
        let (fx, fy) = (a.path(&x), a.path(&y));
        let (tx, ty) = (crate::vfs::read(&fx).unwrap(), crate::vfs::read(&fy).unwrap());
        let place = view(&lib)[&x]["root_order"].0.clone();
        assert!(place.is_string());
        let rel = a.index[&x].rel.clone();
        crate::vfs::remove_file(&fx).unwrap();
        crate::vfs::remove_file(&fy).unwrap();
        assert!(!a.list().iter().any(|e| e.id == x || e.id == y));
        assert_eq!(lib.dev_items("aaaa")["items"][&x]["gone"][0]["from"], serde_json::json!(rel));
        crate::vfs::write(&fx, &tx).unwrap();
        assert!(pinned(&mut a, &x));
        assert_eq!(view(&lib)[&x]["root_order"].0, place);
        assert!(!lib.index().values().any(|e| e.id == meta::path_id(&rel)));
        let moved = fy.with_file_name("丙.xml");
        crate::vfs::write(&moved, &ty).unwrap();
        let list = a.list();
        assert!(!list.iter().any(|e| e.id == y) && list.iter().any(|e| e.id == meta::path_id("丙.xml")));
        crate::vfs::remove_file(&moved).unwrap();
        a.list();
        meta::CLOCK.with(|c| c.set(Some(meta::now_ms() + meta::PURGED_KEPT_MS + 1)));
        crate::vfs::write(&fy, &ty).unwrap();
        let ry = a.index.get(&y).map(|m| m.rel.clone());
        let list = a.list();
        meta::CLOCK.with(|c| c.set(None));
        assert!(ry.is_none() && !list.iter().any(|e| e.id == y));
    }

    #[test]
    fn a_file_never_here_gets_no_tombstone() {
        let lib = Lib::new("gone-unseen");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        a.list();
        let file = a.path(&x);
        crate::vfs::remove_file(&file).unwrap();
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(!b.list().iter().any(|e| e.id == x));
        assert!(!gone_of(&lib, "bbbb", &x) && !view(&lib)[&x].contains_key("gone"));
        crate::vfs::write(&file, "<title>甲</title>\n").unwrap();
        assert!(b.list().iter().any(|e| e.id == x));
    }

    #[test]
    fn a_placeholder_or_a_part_scan_is_not_a_deletion() {
        let lib = Lib::new("gone-not");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        let f = a.create_folder("夹", None).unwrap();
        let y = a.create_from_in(&doc("乙"), Some(&f)).unwrap();
        #[cfg(not(unix))]
        let _ = &y;
        a.list();
        a.list();
        let file = a.path(&x);
        crate::vfs::remove_file(&file).unwrap();
        crate::vfs::write(layout::placeholder(&file).unwrap(), b"").unwrap();
        assert!(a.list().iter().any(|e| e.id == x));
        assert!(!gone_of(&lib, "aaaa", &x));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            crate::vfs::remove_file(a.path(&y)).unwrap();
            let dir = lib.0.join("夹");
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
            a.list();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!gone_of(&lib, "aaaa", &y));
            a.list();
            assert!(gone_of(&lib, "aaaa", &y));
        }
    }

    #[test]
    fn records_never_arrived_go_after_thirty_days() {
        let lib = Lib::new("clean-arrive");
        drop(Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap());
        let t = crate::time::now_ms();
        let at = |days: u64, item: &str, path: &str| {
            meta::CLOCK.with(|c| c.set(Some(t - days * meta::DAY_MS)));
            meta::commit(&lib.0, &dev("aaaa"), &Default::default(), vec![(item.into(), "path".into(), path.into()), (item.into(), "pinned".into(), true.into())], &mut vec![]).unwrap();
        };
        at(31, "old", "没来.xml");
        at(29, "young", "也没来.xml");
        at(31, "here", "在.xml");
        crate::vfs::write(lib.0.join("在.xml"), "<title>在</title>\n").unwrap();
        meta::CLOCK.with(|c| c.set(None));
        meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        let v = lib.dev_items("aaaa");
        assert!(v["items"].get("old").is_none(), "{v}");
        assert!(v["items"].get("young").is_some() && v["items"].get("here").is_some(), "{v}");
    }

    #[test]
    fn tombstones_wait_for_every_active_device() {
        let lib = Lib::new("clean-tomb");
        drop(Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap());
        let t = crate::time::now_ms();
        let write = |days: u64, by: &str, changes: Vec<(&str, &str, serde_json::Value)>| {
            meta::CLOCK.with(|c| c.set(Some(t - days * meta::DAY_MS)));
            let changes = changes.into_iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c)).collect();
            meta::commit(&lib.0, &dev(by), &Default::default(), changes, &mut vec![]).unwrap();
        };
        write(100, "cccc", vec![("c", "pinned", true.into())]);
        write(40, "bbbb", vec![("b", "pinned", true.into())]);
        write(32, "aaaa", vec![("gone-1", "path", "甲.xml".into()), ("gone-2", "path", "乙.xml".into()), ("empty", "pinned", true.into())]);
        write(31, "aaaa", vec![("gone-1", "gone", serde_json::json!({ "at": 1 })), ("gone-1", "path", serde_json::Value::Null), ("empty", "pinned", serde_json::Value::Null)]);
        write(29, "aaaa", vec![("gone-2", "purged", 1.into())]);
        meta::CLOCK.with(|c| c.set(None));
        let clean = || { meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap(); lib.dev_items("aaaa") };
        let v = clean();
        assert!(v["items"].get("gone-1").is_some() && v["items"].get("empty").is_some(), "bbbb has not seen them: {v}");
        write(0, "bbbb", vec![("b", "reading", true.into())]);
        meta::CLOCK.with(|c| c.set(None));
        let v = clean();
        assert!(v["items"].get("gone-1").is_none() && v["items"].get("empty").is_none(), "{v}");
        assert!(v["items"].get("gone-2").is_some(), "29 days: kept");
        assert!(!lib.index().values().any(|e| e.id == "gone-2"));
    }

    #[test]
    fn a_null_stays_while_another_device_still_holds_the_old_value() {
        let lib = Lib::new("clean-held");
        drop(Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap());
        let t = crate::time::now_ms();
        let write = |days: u64, by: &str, item: &str, field: &str, v: serde_json::Value| {
            meta::CLOCK.with(|c| c.set(Some(t - days * meta::DAY_MS)));
            meta::commit(&lib.0, &dev(by), &Default::default(), vec![(item.to_string(), field.to_string(), v)], &mut vec![]).unwrap();
        };
        write(40, "bbbb", "x", "pinned", true.into());
        write(35, "aaaa", "x", "pinned", serde_json::Value::Null);
        let other = (0..).map(|n| format!("别片-{n}")).find(|z| meta::shard_of(z) != meta::shard_of("x")).unwrap();
        write(1, "bbbb", &other, "reading", true.into());
        meta::CLOCK.with(|c| c.set(None));
        meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        assert!(lib.dev_items("aaaa")["items"]["x"]["pinned"].is_array(), "the null keeps bbbb's true down");
        let mut warnings = vec![];
        assert!(meta::load(&lib.0, "aaaa", &mut warnings).get("x", "pinned").is_none(), "x stays unpinned");
        meta::clean_all(&lib.0, &dev("bbbb"), &mut vec![]).unwrap();
        assert!(lib.dev_items("bbbb")["items"].get("x").is_none_or(|f| f.get("pinned").is_none()));
        meta::clean_all(&lib.0, &dev("aaaa"), &mut vec![]).unwrap();
        assert!(lib.dev_items("aaaa")["items"].get("x").is_none(), "{}", lib.dev_items("aaaa"));
        assert!(meta::load(&lib.0, "aaaa", &mut warnings).get("x", "pinned").is_none());
    }

    #[test]
    fn tombstones_go_after_thirty_days() {
        let lib = Lib::new("tombstones");
        let mut s = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let t = crate::time::now_ms();
        meta::CLOCK.with(|c| c.set(Some(t - 31 * meta::DAY_MS)));
        let x = s.create_from(&doc("甲")).unwrap();
        s.delete(&x, None).unwrap();
        s.purge(&x).unwrap();
        meta::CLOCK.with(|c| c.set(None));
        assert!(lib.dev_items("aaaa")["items"][&x]["purged"].is_array());
        let y = s.create_from(&doc("乙")).unwrap();
        s.set_pinned(&y, true).unwrap();
        let z = (0..).map(|n| format!("同片-{n}")).find(|z| meta::shard_of(z) == meta::shard_of(&x)).unwrap();
        meta::commit(&lib.0, &dev("aaaa"), &Default::default(), vec![(z.clone(), "pinned".into(), true.into())], &mut vec![]).unwrap();
        let v = lib.dev_items("aaaa");
        assert!(v["items"].get(&x).is_none() && v["items"].get(&y).is_some(), "{v}");
        assert!(s.list_trash().is_empty() && !s.list().iter().any(|e| e.id == x));
    }

    #[test]
    fn a_move_writes_the_moved_page_only() {
        let lib = Lib::new("fractional");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let f = a.create_folder("夹", None).unwrap();
        let p: Vec<String> = (0..5).map(|n| a.create_from_in(&doc(&format!("页{n}")), Some(&f)).unwrap()).collect();
        a.move_in_tree(&p[0], Some(&f), Some(&p[1])).unwrap();
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        let start = in_order(&mut b, Some(&f));
        let file = |d: &str| lib.dev_items(d);
        let orders = |v: &serde_json::Value| -> Vec<String> { p.iter().filter(|id| v["items"][*id].get("order").is_some()).cloned().collect() };
        let last = start[4].clone();
        let before = file("aaaa");
        a.move_in_tree(&start[0], Some(&f), None).unwrap();
        let after = file("aaaa");
        let changed: Vec<&String> = p.iter().filter(|id| before["items"][*id]["order"][0] != after["items"][*id]["order"][0]).collect();
        assert_eq!(changed, vec![&start[0]]);
        let front = in_order(&mut b, Some(&f))[0].clone();
        b.move_in_tree(&last, Some(&f), Some(&front)).unwrap();
        assert_eq!(orders(&file("bbbb")), vec![last.clone()]);
        let ia = in_order(&mut a, Some(&f));
        assert_eq!(ia, in_order(&mut b, Some(&f)));
        assert_eq!(ia, [&start[4..], &start[1..4], &start[..1]].concat());
        assert_eq!(orders(&file("aaaa")).len(), 5, "created here: every page has its key from A");
        let key = file("aaaa")["items"][&start[0]]["order"][0].clone();
        let other = ia.iter().find(|id| **id != start[0] && **id != last).unwrap().clone();
        meta::commit(&lib.0, &dev("cccc"), &Default::default(), vec![(other.clone(), "order".into(), key)], &mut vec![]).unwrap();
        let (oa, ob) = (in_order(&mut a, Some(&f)), in_order(&mut b, Some(&f)));
        assert_eq!(oa, ob);
        let (i, j) = (oa.iter().position(|x| *x == start[0]).unwrap(), oa.iter().position(|x| *x == other).unwrap());
        assert_eq!(i < j, start[0] < other);
    }

    fn old_star(lib: &Lib, by: &str, id: &str) {
        meta::commit(&lib.0, &dev(by), &Default::default(), vec![(id.to_string(), "starred".into(), 1_700_000_000_000u64.into())], &mut vec![]).unwrap();
    }
    fn pin_star(lib: &Lib, id: &str) -> (Option<serde_json::Value>, Option<serde_json::Value>) {
        let m = meta::load(&lib.0, "", &mut vec![]);
        (m.get(id, "pinned").cloned(), m.get(id, "starred").cloned())
    }

    #[test]
    fn an_older_builds_star_is_a_pin() {
        let lib = Lib::new("star-pin");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let [x, y, z] = ["只收藏", "置顶又收藏", "别的"].map(|t| a.create_from(&doc(t)).unwrap());
        a.set_pinned(&y, true).unwrap();
        old_star(&lib, "bbbb", &x);
        old_star(&lib, "bbbb", &y);
        assert!(pinned(&mut a, &x) && pinned(&mut a, &y) && !pinned(&mut a, &z));
        assert!(a.list().iter().all(|e| e.meta.starred == 0));
        a.set_width(&z, PageWidth::Wide).unwrap();
        for id in [&x, &y] { assert_eq!(pin_star(&lib, id), (Some(true.into()), None), "{id}"); }
        let fresh = |lib: &Lib| Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("cccc")).unwrap();
        assert!(pinned(&mut fresh(&lib), &x) && pinned(&mut fresh(&lib), &y));
        a.set_pinned(&x, false).unwrap();
        drop(a);
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        assert!(!pinned(&mut a, &x) && !pinned(&mut fresh(&lib), &x));
        let before = view(&lib);
        a.set_width(&z, PageWidth::Full).unwrap();
        let after = view(&lib);
        assert_eq!(before.iter().filter(|(k, _)| **k != z).collect::<Vec<_>>(), after.iter().filter(|(k, _)| **k != z).collect::<Vec<_>>());
        old_star(&lib, "bbbb", &x);
        assert!(pinned(&mut a, &x));
    }

    #[test]
    fn stars_from_two_devices_are_taken_in_by_two() {
        let lib = Lib::new("star-two");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let [x, y, z] = ["甲", "乙", "丙"].map(|t| a.create_from(&doc(t)).unwrap());
        old_star(&lib, "bbbb", &x);
        old_star(&lib, "cccc", &y);
        let mut d = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("dddd")).unwrap();
        assert!(pinned(&mut a, &x) && pinned(&mut a, &y) && pinned(&mut d, &x) && pinned(&mut d, &y));
        a.set_width(&z, PageWidth::Wide).unwrap();
        d.set_width(&z, PageWidth::Full).unwrap();
        for id in [&x, &y] { assert_eq!(pin_star(&lib, id), (Some(true.into()), None), "{id}"); }
        let mut e = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("eeee")).unwrap();
        assert!(pinned(&mut e, &x) && pinned(&mut e, &y) && !pinned(&mut e, &z));
        let before = view(&lib);
        a.set_pinned(&x, true).unwrap();
        d.set_pinned(&y, true).unwrap();
        assert_eq!(view(&lib), before);
    }

    #[test]
    fn a_format_4_star_is_a_pin() {
        let lib = Lib::new("star-v4");
        STAY_4.with(|k| k.set(true));
        let mut s = lib.open();
        let [x, z] = ["甲", "乙"].map(|t| s.create_from(&doc(t)).unwrap());
        drop(s);
        let file = lib.0.join(".ohmynote/index.json");
        let mut disk: serde_json::Value = reread(&file).unwrap();
        for (_, e) in disk.as_object_mut().unwrap() { if e["id"] == x.as_str() { e["starred"] = 5.into(); } }
        crate::vfs::write(&file, serde_json::to_vec(&disk).unwrap()).unwrap();
        let mut s = lib.open();
        assert!(pinned(&mut s, &x) && !pinned(&mut s, &z));
        s.set_width(&z, PageWidth::Wide).unwrap();
        let text = String::from_utf8(crate::vfs::read(&file).unwrap()).unwrap();
        assert!(!text.contains("starred") && text.contains("pinned"), "{text}");
        STAY_4.with(|k| k.set(false));
    }

    #[test]
    fn pins_keep_an_order_of_their_own() {
        let lib = Lib::new("pin-order");
        STAY_4.with(|k| k.set(true));
        let mut s = lib.open();
        let [p1, p2, st1, st2, both, n] = ["钉一", "钉二", "藏一", "藏二", "都有", "新的"].map(|t| s.create_from(&doc(t)).unwrap());
        drop(s);
        let file = lib.0.join(".ohmynote/index.json");
        let mut disk: serde_json::Value = reread(&file).unwrap();
        for (_, e) in disk.as_object_mut().unwrap() {
            let id = e["id"].as_str().unwrap().to_string();
            let (pin, star, modified) = [(&p1, true, 0, 10), (&p2, true, 0, 20), (&st1, false, 1_600_000_000_000u64, 30), (&st2, false, 1_650_000_000_000, 5), (&both, true, 1_000, 15)]
                .into_iter().find(|r| *r.0 == id).map_or((false, 0, 1), |r| (r.1, r.2, r.3));
            e["pinned"] = pin.into(); e["modified"] = modified.into();
            if star > 0 { e["starred"] = star.into(); }
        }
        crate::vfs::write(&file, serde_json::to_vec(&disk).unwrap()).unwrap();
        STAY_4.with(|k| k.set(false));
        let order = |s: &mut Store| crate::pins::sorted(&s.list()).into_iter().map(|e| e.id.clone()).collect::<Vec<String>>();
        let mut s = lib.open();
        assert_eq!(order(&mut s), [p2.clone(), both.clone(), p1.clone(), st2.clone(), st1.clone()]);
        s.set_width(&n, PageWidth::Wide).unwrap();
        assert!(meta::load(&lib.0, "", &mut vec![]).get(&st1, "starred").is_none());
        drop(s);
        let mut s = lib.open();
        assert_eq!(order(&mut s), [p2.clone(), both.clone(), p1.clone(), st2.clone(), st1.clone()]);
        let list = s.list();
        let key = crate::pins::top_key(&crate::pins::sorted(&list));
        s.set_pin(&n, Some(Some(key))).unwrap();
        assert_eq!(order(&mut s), [n.clone(), p2.clone(), both.clone(), p1.clone(), st2.clone(), st1.clone()]);
        let list = s.list();
        let shown: Vec<(&str, Option<&str>)> = [&n, &st1, &p2, &both, &p1, &st2].iter().map(|id| { let e = list.iter().find(|e| &e.id == *id).unwrap(); (e.id.as_str(), e.meta.pin_order.as_deref()) }).collect();
        let writes = crate::pins::keys_for(&shown);
        assert_eq!(writes.len(), 5, "n keeps its key");
        for (id, k) in writes { s.set_pin(&id, Some(Some(k))).unwrap(); }
        assert_eq!(order(&mut s), [n.clone(), st1.clone(), p2.clone(), both.clone(), p1.clone(), st2.clone()]);
        let list = s.list();
        let shown: Vec<(&str, Option<&str>)> = [&n, &st1, &both, &p2, &p1, &st2].iter().map(|id| { let e = list.iter().find(|e| &e.id == *id).unwrap(); (e.id.as_str(), e.meta.pin_order.as_deref()) }).collect();
        let writes = crate::pins::keys_for(&shown);
        assert_eq!(writes.len(), 1);
        let before = view(&lib);
        for (id, k) in writes { s.set_pin(&id, Some(Some(k))).unwrap(); }
        let after = view(&lib);
        let changed: Vec<(&String, &String)> = after.iter().flat_map(|(id, f)| f.iter().map(move |(k, w)| (id, k, w))).filter(|(id, k, w)| before.get(*id).and_then(|b| b.get(*k)) != Some(*w)).map(|(id, k, _)| (id, k)).collect();
        assert_eq!(changed.len(), 1, "{changed:?}");
        assert_eq!(changed[0].1, "pin_order");
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert_eq!(order(&mut b), [n.clone(), st1.clone(), both.clone(), p2.clone(), p1.clone(), st2.clone()]);
        drop(s);
        let mut s = lib.open();
        assert_eq!(order(&mut s), [n.clone(), st1.clone(), both.clone(), p2.clone(), p1.clone(), st2.clone()]);
        s.set_pinned(&p1, false).unwrap();
        assert!(meta::load(&lib.0, "", &mut vec![]).get(&p1, "pin_order").is_none());
        let key = crate::pins::top_key(&crate::pins::sorted(&s.list()));
        s.set_pin(&p1, Some(Some(key))).unwrap();
        assert_eq!(order(&mut b), [p1.clone(), n.clone(), st1.clone(), both.clone(), p2.clone(), st2.clone()]);
    }

    #[test]
    fn a_format_3_star_is_a_pin() {
        let lib = Lib::new("star-v3");
        let mut old = Old::new(&lib, 3);
        let [x, y, z] = ["甲", "乙", "丙"].map(|t| old.doc(t, Meta::default()));
        old.index.get_mut(&y).unwrap().pinned = true;
        old.write();
        let file = lib.0.join("index.json");
        let mut index: serde_json::Value = reread(&file).unwrap();
        for id in [&x, &y] { index[id.as_str()]["starred"] = 5.into(); }
        crate::vfs::write(&file, serde_json::to_vec(&index).unwrap()).unwrap();
        let mut s = lib.migrated();
        let list = s.list();
        let by = |t: &str| list.iter().find(|e| e.title == t).unwrap().meta.pinned;
        assert!(by("甲") && by("乙") && !by("丙"));
        let _ = z;
    }

    #[test]
    fn devices_merge_field_by_field() {
        let lib = Lib::new("devices");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("共享")).unwrap();
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        assert!(b.list().iter().any(|e| e.id == x));
        a.set_pinned(&x, true).unwrap();
        b.set_width(&x, PageWidth::Wide).unwrap();
        let mut c = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("cccc")).unwrap();
        let m = c.list().into_iter().find(|e| e.id == x).unwrap().meta;
        assert!(m.pinned && m.width == Some(PageWidth::Wide));
        b.set_pinned(&x, false).unwrap();
        assert!(!c.list().into_iter().find(|e| e.id == x).unwrap().meta.pinned);
        a.set_width(&x, PageWidth::Standard).unwrap();
        let file = |d: &str| lib.dev_text(d);
        assert!(!file("aaaa").contains("pinned") && file("bbbb").contains("pinned"));
        let y = a.create_from(&doc("另一篇")).unwrap();
        b.list();
        a.set_pinned(&y, true).unwrap();
        b.set_width(&y, PageWidth::Wide).unwrap();
        let m = c.list().into_iter().find(|e| e.id == y).unwrap().meta;
        assert!(m.pinned && m.width == Some(PageWidth::Wide));
        a.set_history_retention_days(90).unwrap();
        b.list();
        assert_eq!(b.history_retention_days(), 90);
        let mut st = a.settings();
        st.set_trash_days(7);
        a.save_settings(&st).unwrap();
        b.list();
        assert_eq!((b.settings().trash_days(), b.history_retention_days()), (7, 90));
        a.set_history_retention_days(0).unwrap();
        b.list();
        assert_eq!(b.history_retention_days(), 0);
        a.rename(&x, "改名").unwrap();
        assert_eq!(c.list().into_iter().find(|e| e.id == x).unwrap().meta.rel, "改名.xml");
    }

    #[test]
    fn devices_agree_on_files_found_and_wait_for_files_on_their_way() {
        let lib = Lib::new("found");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        a.list();
        crate::vfs::write(lib.0.join("外来.md"), "# 外来\n").unwrap();
        let mut b = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("bbbb")).unwrap();
        let id = |s: &mut Store| s.list().into_iter().find(|e| e.title == "外来").unwrap().id;
        assert_eq!(id(&mut a), id(&mut b));
        meta::commit(&lib.0, &dev("cccc"), &Default::default(), vec![("late".into(), "path".into(), "晚到.xml".into()), ("late".into(), "pinned".into(), true.into())], &mut vec![]).unwrap();
        a.list();
        let x = a.create_from(&doc("触发写入")).unwrap();
        a.set_pinned(&x, true).unwrap();
        assert!(!a.list().iter().any(|e| e.id == "late"));
        a.list();
        assert!(!a.list().iter().any(|e| e.id == "late"));
        crate::vfs::write(lib.0.join("晚到.xml"), "<title>晚到</title>\n").unwrap();
        let late = a.list().into_iter().find(|e| e.id == "late").unwrap();
        assert!(late.meta.pinned);
        a.delete(&x, None).unwrap();
        assert_eq!(meta::load(&lib.0, "", &mut vec![]).get(&x, "path"), None);
    }

    #[test]
    fn an_info_row_never_picked_shows_the_modified_time_only() {
        let row = |j: &str| serde_json::from_str::<Attached>(&format!(r#"{{"created":1,"modified":2{j}}}"#)).unwrap().info;
        assert_eq!(row(""), InfoRow { hidden: false, created: false, modified: true });
        assert_eq!(row(r#","info":{"hidden":true,"created":false,"modified":true}"#), InfoRow { hidden: true, created: false, modified: true });
        assert_eq!(row(r#","info":{"hidden":false,"created":true,"modified":true}"#), InfoRow { hidden: false, created: true, modified: true });
        assert_eq!(row(r#","info":{"hidden":false,"created":true,"modified":false}"#), InfoRow { hidden: false, created: true, modified: false });
        let a = Attached::of("x", &Meta { info: InfoRow { hidden: false, created: true, modified: true }, ..Default::default() });
        assert!(serde_json::to_string(&a).unwrap().contains(r#""created":true"#));
        assert!(!serde_json::to_string(&Attached::of("x", &Meta::default())).unwrap().contains(r#""info""#));
    }

    #[test]
    fn a_documents_creation_time_does_not_move_to_the_last_device_to_find_it() {
        let lib = Lib::new("made-once");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("早")).unwrap();
        let made = a.list().into_iter().find(|e| e.id == x).unwrap().meta.created;
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![(x.clone(), "created".into(), (made + 3600).into())], &mut vec![]).unwrap();
        let mut c = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("cccc")).unwrap();
        assert_eq!(c.list().into_iter().find(|e| e.id == x).unwrap().meta.created, made, "the earliest time stays");
        assert_eq!(a.list().into_iter().find(|e| e.id == x).unwrap().meta.created, made);
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![(x.clone(), "created".into(), (made - 60).into())], &mut vec![]).unwrap();
        assert_eq!(c.list().into_iter().find(|e| e.id == x).unwrap().meta.created, made - 60);
    }

    #[test]
    fn corrupt_index_falls_back_to_backup() {
        let lib = Lib::new("corrupt");
        let mut s = lib.open();
        let id = s.create_from(&doc("一")).unwrap();
        s.set_pinned(&id, true).unwrap();
        s.set_width(&id, PageWidth::Wide).unwrap();
        let shard = lib.dev_file(&device().id, &id);
        crate::vfs::write(&shard, b"{ not json").unwrap();
        let mut s = lib.open();
        assert_eq!(s.warnings.len(), 1, "{:?}", s.warnings);
        assert!(s.warnings[0].contains("已从备份恢复"));
        assert!(s.list()[0].meta.pinned);
        let name = shard.file_name().unwrap().to_string_lossy().into_owned();
        let kept = crate::vfs::read_dir(shard.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{name}.corrupt-"))).count();
        assert_eq!(kept, 1);
        assert!(lib.index().values().any(|a| a.pinned));
    }

    #[test]
    fn corrupt_index_without_backup_still_lists_documents() {
        let lib = Lib::new("nobak");
        let mut s = lib.open();
        let id = s.create_from(&doc("一")).unwrap();
        let shard = lib.dev_file(&device().id, &id);
        crate::vfs::write(&shard, b"garbage").unwrap();
        let _ = crate::vfs::remove_file(with_suffix(&shard, ".bak"));
        let mut s = lib.open();
        assert!(s.warnings[0].contains("没有可用备份"));
        assert_eq!(s.list().len(), 1);
    }

    #[test]
    fn pages_with_children_become_folders_in_their_old_order() {
        let lib = Lib::new("migrate");
        let mut old = Old::new(&lib, 1);
        let p = old.doc("父", Meta::default());
        let a = old.doc("子一", Meta { parent: Some(p.clone()), created: 100, ..Default::default() });
        let b = old.doc("子二", Meta { parent: Some(p.clone()), created: 200, ..Default::default() });
        old.write();
        let mut s = lib.migrated();
        let list = s.list();
        let folder = list.iter().find(|e| e.meta.folder.as_deref() == Some("父")).expect("父 became a folder");
        assert!(folder.meta.parent.is_none());
        let mut inside: Vec<&Entry> = list.iter().filter(|e| e.meta.parent.as_deref() == Some(folder.id.as_str())).collect();
        inside.sort_by_key(|e| (e.meta.place(), e.id.clone()));
        let titles: Vec<&str> = inside.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["父", "子一", "子二"], "the page first, then its children oldest first");
        assert_eq!(inside.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [p.as_str(), a.as_str(), b.as_str()]);
        assert!(lib.0.join("父/父.xml").fs_is_file() && lib.0.join("父/子一.xml").fs_is_file());
    }

    #[test]
    fn newer_format_is_refused() {
        let lib = Lib::new("format");
        drop(lib.open());
        crate::vfs::write(lib.0.join(".ohmynote/format.json"), format!("{{\"format\": {}}}", FORMAT + 1)).unwrap();
        let err = Store::open_at(lib.0.to_path_buf()).err().expect("a newer library must not open");
        assert!(err.to_string().contains("更新版本"));
    }

    #[test]
    fn trash_round_trip() {
        let lib = Lib::new("trash");
        let mut s = lib.open();
        let a = s.create_folder("父", None).unwrap();
        let b = s.create_from(&doc("子")).unwrap();
        s.set_parent(&b, Some(&a)).unwrap();
        s.delete(&b, Some(&a)).unwrap();
        s.delete(&a, None).unwrap();
        assert!(s.list().is_empty());
        let t = s.list_trash();
        assert_eq!(t.len(), 1, "the page rides along with its folder");
        assert_eq!(t[0].title, "父");
        let mut s = lib.open();
        assert!(!s.restore(&a).unwrap());
        let list = s.list();
        assert_eq!(list.len(), 2);
        assert_eq!(list.iter().find(|e| e.id == b).unwrap().meta.parent.as_deref(), Some(a.as_str()));
        assert!(s.list_trash().is_empty());
    }

    #[test]
    fn trash_keeps_pages_the_chosen_days() {
        let lib = Lib::new("trash-days");
        let mut s = lib.open();
        let (a, b) = (s.create_from(&doc("八天前")).unwrap(), s.create_from(&doc("六天前")).unwrap());
        s.delete(&a, None).unwrap();
        s.delete(&b, None).unwrap();
        s.trash.get_mut(&a).unwrap().deleted -= 8 * 86_400;
        s.trash.get_mut(&b).unwrap().deleted -= 6 * 86_400;
        s.save_trash().unwrap();
        assert_eq!(s.list_trash().len(), 2, "30 days by default");
        let mut st = s.settings();
        st.set_trash_days(7);
        s.save_settings(&st).unwrap();
        let t = s.list_trash();
        assert_eq!(t.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [b.as_str()]);
        let mut st = s.settings();
        st.set_trash_days(90);
        assert_eq!((st.trash_days(), st.trash_days), (TRASH_DAYS, None));
        st.set_trash_days(0);
        assert_eq!(st.trash_days(), 1);
    }

    #[test]
    fn trashed_by_a_tree_writer() {
        let lib = Lib::new("writertrash");
        let mut s = lib.open();
        let id = s.create_from(&doc("页")).unwrap();
        let _ = (s.list(), s.list_trash());
        let mut w = s.tree_writer();
        w.delete(&id, None).unwrap();
        assert_eq!(w.list_trash().len(), 1);
        assert!(s.trashed(&id));
        assert!(!s.restore(&id).unwrap());
        assert_eq!(s.list().len(), 1);
        assert!(!s.trashed(&id));
    }

    #[test]
    fn trash_entries_keep_their_kind() {
        let lib = Lib::new("trashkind");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let d = s.create_from(&Document { icon: Some("🌱".into()), ..doc("页") }).unwrap();
        let plain = s.create_from(&doc("纯")).unwrap();
        let md = s.create_markdown(&doc("记"), "").unwrap();
        let b = s.create_board_in("板", &crate::whiteboard::Board::default(), None).unwrap();
        let t = s.create_table_in("表", &crate::table::Base::blank(0), None).unwrap();
        s.list();
        for id in [&f, &d, &plain, &md, &b, &t] { s.delete(id, None).unwrap(); }
        let trash = s.list_trash();
        let get = |id: &str| trash.iter().find(|e| e.id == id).unwrap();
        assert!(get(&f).meta.folder.is_some() && get(&f).title == "夹");
        assert_eq!((get(&d).meta.kind, get(&d).meta.markdown, get(&d).icon.as_deref()), (DocKind::Doc, false, Some("🌱")));
        assert_eq!((get(&plain).meta.folder.as_deref(), get(&plain).icon.as_deref()), (None, None));
        assert!(get(&md).meta.markdown);
        assert_eq!(get(&b).meta.kind, DocKind::Board);
        assert_eq!(get(&t).meta.kind, DocKind::Table);
    }

    #[test]
    fn delete_many_writes_each_index_once() {
        let lib = Lib::new("delmany");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let inside: Vec<String> = (0..10).map(|i| { let d = s.create_from(&doc(&format!("里 {i}"))).unwrap(); s.set_parent(&d, Some(&f)).unwrap(); d }).collect();
        let loose: Vec<String> = (0..10).map(|i| s.create_from(&doc(&format!("散 {i}"))).unwrap()).collect();
        let _ = s.list();
        let mut items = vec![(f.clone(), None)];
        items.extend(inside.iter().map(|d| (d.clone(), Some(f.clone()))));
        items.extend(loose.iter().map(|d| (d.clone(), None)));
        let journal = s.track_file_changes();
        SYNCED_WRITES.with(|n| n.set(0));
        let (gone, r) = s.delete_many(&items);
        r.unwrap();
        let writes = SYNCED_WRITES.with(|n| n.get());
        let shards = items.iter().map(|(id, _)| meta::shard_of(id)).collect::<HashSet<_>>().len();
        assert!(writes <= 2 * shards + 1, "{writes} synced writes for {shards} shards");
        assert_eq!(gone.len(), 21);
        assert!(s.list().is_empty());
        assert_eq!(s.list_trash().len(), 11, "the folder's pages ride along with it");
        assert_eq!(journal.take().len(), 21, "撤销 sees every page");
        let mut s = lib.open();
        assert!(s.list().is_empty());
        assert_eq!(s.list_trash().len(), 11);
        assert!(!s.restore(&f).unwrap());
        assert_eq!(s.list().len(), 11);
    }

    #[test]
    fn delete_many_keeps_only_the_page_that_cannot_go() {
        let lib = Lib::new("delconflict");
        let mut s = lib.open();
        let a = s.create_from(&doc("一")).unwrap();
        let b = s.create_from(&doc("二")).unwrap();
        let c = s.create_from(&doc("三")).unwrap();
        crate::vfs::write(s.trash_dir().join(format!("{b}.xml")), b"x").unwrap();
        let (gone, r) = s.delete_many(&[(a.clone(), None), (b.clone(), None), (c.clone(), None)]);
        r.unwrap();
        assert_eq!(gone, vec![a.clone(), c.clone()]);
        assert_eq!(s.take_warnings().len(), 1);
        assert_eq!(s.list().into_iter().map(|e| e.id).collect::<Vec<_>>(), vec![b.clone()]);
        assert_eq!(crate::vfs::read(s.trash_dir().join(format!("{b}.xml"))).unwrap(), b"x", "never overwritten");
        assert!(s.delete(&b, None).is_err());
        assert!(s.take_warnings().is_empty());
    }

    #[test]
    fn colon_and_backslash_names_stay_listed() {
        for key in ["../x.md", "a/../x.md", "/x.md", "a//x.md", ".x/y.md", "", "../"] { assert!(!listed(key), "{key:?}"); }
        #[cfg(windows)]
        for key in ["a\\..\\..\\x.md", "C:x.md", "x.md:s", "C:/"] { assert!(!listed(key), "{key:?}"); }
        #[cfg(not(windows))]
        {
            assert!(listed("2024:11 plan.md") && listed("a\\b/c:d.md") && listed("夹:子/"));
            let lib = Lib::new("colon-names");
            crate::vfs::create_dir_all(lib.0.join("a\\b")).unwrap();
            crate::vfs::write(lib.0.join("2024:11 plan.md"), b"x\n").unwrap();
            crate::vfs::write(lib.0.join("a\\b").join("c.md"), b"y\n").unwrap();
            let rels = |s: &mut Store| s.list().into_iter().map(|e| e.meta.rel).collect::<Vec<_>>();
            let first = rels(&mut lib.open());
            assert!(first.contains(&"2024:11 plan.md".into()) && first.contains(&"a\\b/c.md".into()), "{first:?}");
            let again = rels(&mut lib.open());
            assert!(again.contains(&"2024:11 plan.md".into()) && again.contains(&"a\\b/c.md".into()), "read back from the index: {again:?}");
        }
    }

    #[test]
    fn ids_that_are_not_names_are_dropped() {
        for id in ["../x", "a/b", "a\\b", "a.b", "..", ".", "", "CON", "x:y", " a", "a\u{0}b"] { assert!(!safe_entry_id(id), "{id:?}"); }
        for id in ["3376bc32-b9ee-5acb-85c2-4b0329cab590", "far", "笔记", "ｆｕｌｌ", "📘"] { assert!(safe_entry_id(id), "{id:?}"); }
        let t = Trashed { meta: Meta::default(), deleted: now(), root: None };
        let ok = uuid::Uuid::new_v4().to_string();
        let kept = checked_trash([("../../x".to_string(), t.clone()), ("a/b".into(), t.clone()), (ok.clone(), t.clone())].into());
        assert_eq!(kept.keys().collect::<Vec<_>>(), [&ok]);

        let outside = Lib::new("ids-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(outside.0.join("victim.xml"), b"keep").unwrap();
        let evil = format!("../../../{}/victim", outside.0.file_name().unwrap().to_string_lossy());
        let lib = Lib::new("ids");
        let mut a = Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap();
        let x = a.create_from(&doc("甲")).unwrap();
        let y = a.create_from(&doc("乙")).unwrap();
        a.delete(&y, None).unwrap();
        crate::vfs::write(lib.0.join("丙.md"), b"c\n").unwrap();
        meta::commit(&lib.0, &dev("bbbb"), &Default::default(), vec![
            (evil.clone(), "trashed".into(), meta::trashed_value(&t)),
            ("../丙".into(), "path".into(), "丙.md".into()),
            ("a.b".into(), "path".into(), "丁.md".into()),
        ], &mut vec![]).unwrap();
        let check = |s: &mut Store| {
            let list = s.list();
            assert!(list.iter().any(|e| e.id == x) && list.iter().any(|e| e.meta.rel == "丙.md" && e.id != "../丙"), "{:?}", list.iter().map(|e| (&e.id, &e.meta.rel)).collect::<Vec<_>>());
            assert!(list.iter().all(|e| safe_entry_id(&e.id)));
            assert!(s.trash.contains_key(&y) && !s.trash.contains_key(&evil));
            assert_eq!(s.list_trash().into_iter().map(|e| e.id).collect::<Vec<_>>(), [y.as_str()]);
            assert!(s.restore(&evil).is_err());
            s.purge(&evil).unwrap();
            assert!(outside.0.join("victim.xml").fs_is_file());
        };
        check(&mut a);
        check(&mut Store::open_as(lib.0.to_path_buf(), &library_key(&lib.0), dev("aaaa")).unwrap());
        assert_eq!(a.load(&x).unwrap().title.text, "甲");
        assert!(!a.restore(&y).unwrap());
    }

    #[test]
    fn restoring_stays_in_the_library() {
        let outside = Lib::new("untrash-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        let lib = Lib::new("untrash");
        let mut s = lib.open();
        let root = lib.0.fs_canonicalize().unwrap();
        let a = s.create_from(&doc("甲")).unwrap();
        s.delete(&a, None).unwrap();
        s.trash.get_mut(&a).unwrap().meta.path = Some(outside.0.join("planted.xml").to_string_lossy().into_owned());
        s.untrash(&a, None, None).unwrap();
        assert!(!outside.0.join("planted.xml").fs_exists());
        assert!(s.file_path(&a).unwrap().fs_canonicalize().unwrap().starts_with(&root) && !s.index[&a].local());
        assert!(s.take_warnings().iter().any(|w| w == FROM_OUTSIDE));
        let b = s.create_from(&doc("乙")).unwrap();
        s.delete(&b, None).unwrap();
        s.trash.get_mut(&b).unwrap().meta.rel = "x/..\\..\\..\\乙.xml".into();
        s.untrash(&b, None, None).unwrap();
        let rel = s.index[&b].rel.clone();
        assert!(!rel.contains('/') && !rel.contains('\\'), "{rel}");
        assert!(s.file_path(&b).unwrap().fs_canonicalize().unwrap().starts_with(&root));
        #[cfg(unix)]
        {
            let c = s.create_from(&doc("丙")).unwrap();
            s.delete(&c, None).unwrap();
            let p = s.trash_path(&c);
            crate::vfs::remove_file(&p).unwrap();
            crate::vfs::write(outside.0.join("secret.xml"), docxml::serialize(&doc("秘"))).unwrap();
            std::os::unix::fs::symlink(outside.0.join("secret.xml"), &p).unwrap();
            assert!(s.restore(&c).is_err());
            assert!(outside.0.join("secret.xml").fs_is_file() && p.fs_symlink_metadata().is_ok());
            assert!(s.list().iter().all(|e| e.title != "秘"));
            crate::vfs::remove_file(&p).unwrap();
            let d = s.create_from(&doc("丁")).unwrap();
            s.delete(&d, None).unwrap();
            let trash = s.internal().join("trash");
            crate::vfs::rename(&trash, outside.0.join("trash")).unwrap();
            std::os::unix::fs::symlink(outside.0.join("trash"), &trash).unwrap();
            assert!(s.restore(&d).is_err());
            assert!(outside.0.join("trash").join(format!("{d}.xml")).fs_is_file());
        }
    }

    #[test]
    fn restoring_into_a_folder_gone_lands_at_the_top() {
        let lib = Lib::new("untrash-gone");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let a = s.create_from_in(&doc("甲"), Some(&f)).unwrap();
        let b = s.create_from_in(&doc("乙"), Some(&f)).unwrap();
        s.delete(&a, None).unwrap();
        s.delete(&b, None).unwrap();
        crate::vfs::remove_dir_all(lib.0.join("夹")).unwrap();
        assert!(s.restore(&a).unwrap());
        assert_eq!(s.index[&a].rel, "甲.xml");
        s.untrash(&b, Some(f.clone()), None).unwrap();
        assert_eq!((s.index[&b].rel.as_str(), s.index[&b].parent.as_deref()), ("乙.xml", None));
        assert_eq!(s.load(&b).unwrap().title.text, "乙");
    }

    #[test]
    fn purge_takes_a_file_whose_record_has_not_arrived() {
        let lib = Lib::new("purge-unrecorded");
        let mut s = lib.open();
        assert!(s.v6);
        let id = uuid::Uuid::new_v4().to_string();
        let early = s.trash_dir().join(format!("{id}.md"));
        crate::vfs::write(&early, b"x").unwrap();
        assert!(s.list_trash().iter().all(|e| e.id != id), "waits for its record");
        s.purge(&id).unwrap();
        assert!(!early.fs_exists());
        let outside = Lib::new("purge-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(outside.0.join("victim.xml"), b"keep").unwrap();
        let evil = format!("../../../{}/victim", outside.0.file_name().unwrap().to_string_lossy());
        s.purge_many(&[evil, "..".into(), "".into()]).unwrap();
        assert!(outside.0.join("victim.xml").fs_is_file() && s.trash_dir().fs_is_dir());
    }

    #[test]
    fn a_plan_that_leads_elsewhere_is_set_aside() {
        let outside = Lib::new("plan-outside");
        crate::vfs::create_dir_all(outside.0.join("dir")).unwrap();
        crate::vfs::write(outside.0.join("victim.xml"), b"keep").unwrap();
        let up = format!("../{}", outside.0.file_name().unwrap().to_string_lossy());
        let plans = |id: &str| vec![
            serde_json::json!({ "files": [format!("{up}/victim.xml")], "dirs": [], "internal": [], "assets": false }),
            serde_json::json!({ "files": [], "dirs": [format!("{up}/dir")], "internal": [], "assets": false }),
            serde_json::json!({ "files": ["link/victim.xml"], "dirs": ["link/dir"], "internal": [], "assets": false }),
            serde_json::json!({ "files": [], "dirs": [], "internal": [format!("../{up}")], "assets": false }),
            serde_json::json!({ "files": [], "dirs": [], "internal": ["format.json"], "assets": false }),
            serde_json::json!({ "files": [format!("docs/{id}.xml"), format!("Docs/{id}.xml")], "dirs": [], "internal": [], "assets": false }),
            serde_json::json!({ "files": ["甲.xml"], "dirs": [], "internal": ["trash"], "assets": false, "unknown": 1 }),
        ];
        for n in 0..7 {
            if cfg!(not(unix)) && (n == 2 || n == 6) { continue; }
            let lib = Lib::new("plan-bad");
            let mut old = Old::new(&lib, 3);
            let a = old.doc("甲", Meta::default());
            old.write();
            let plan = plans(&a).remove(n);
            crate::vfs::create_dir_all(lib.0.join(".ohmynote")).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(&outside.0, lib.0.join("link")).unwrap();
            if n == 6 {
                #[cfg(unix)]
                std::os::unix::fs::symlink(outside.0.join("dir"), lib.0.join(".ohmynote/trash")).unwrap();
                crate::vfs::write(outside.0.join("dir/inside.xml"), b"keep").unwrap();
            }
            crate::vfs::write(lib.0.join(".ohmynote/migration.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
            let mut warnings = vec![];
            migrate::run(&lib.0, &mut warnings).unwrap_or_else(|e| panic!("plan {n} locked the library: {e}"));
            assert!(outside.0.join("victim.xml").fs_is_file() && outside.0.join("dir").fs_is_dir(), "plan {n}");
            let rejected = lib.0.join(".ohmynote/migration.json.rejected");
            if n == 6 {
                assert!(outside.0.join("dir/inside.xml").fs_is_file() && !rejected.fs_exists() && warnings.is_empty(), "{warnings:?}");
            } else {
                assert!(rejected.fs_is_file() && !lib.0.join(".ohmynote/migration.json").fs_exists(), "plan {n}");
                assert!(warnings.iter().any(|w| w.contains("migration.json.rejected")), "plan {n}: {warnings:?}");
            }
            #[cfg(unix)]
            let _ = crate::vfs::remove_file(lib.0.join("link"));
            let mut s = lib.open();
            assert_eq!(s.list().into_iter().filter(|e| e.meta.folder.is_none()).map(|e| e.title).collect::<Vec<_>>(), ["甲"], "plan {n}");
            assert_eq!(s.load(&a).unwrap().title.text, "甲", "plan {n}");
        }
        let lib = Lib::new("plan-bad-launch");
        let mut old = Old::new(&lib, 3);
        old.doc("甲", Meta::default());
        old.write();
        crate::vfs::create_dir_all(lib.0.join(".ohmynote")).unwrap();
        crate::vfs::write(lib.0.join(".ohmynote/migration.json"), serde_json::to_vec(&plans("x").remove(0)).unwrap()).unwrap();
        let mut s = Store::open_library(lib.0.to_path_buf()).unwrap();
        assert!(s.migrated.is_some() && s.take_warnings().iter().any(|w| w.contains("migration.json.rejected")));
        assert!(outside.0.join("victim.xml").fs_is_file());
    }

    #[test]
    fn purge_many_writes_the_trash_index_once() {
        let lib = Lib::new("purgemany");
        let mut s = lib.open();
        let ids: Vec<String> = (0..10).map(|i| s.create_from(&doc(&format!("页 {i}"))).unwrap()).collect();
        s.delete_many(&ids.iter().map(|d| (d.clone(), None)).collect::<Vec<_>>()).1.unwrap();
        assert_eq!(s.list_trash().len(), 10);
        SYNCED_WRITES.with(|n| n.set(0));
        s.purge_many(&ids).unwrap();
        let shards = ids.iter().map(|id| meta::shard_of(id)).collect::<HashSet<_>>().len();
        assert!(SYNCED_WRITES.with(|n| n.get()) <= shards, "each shard once");
        assert!(s.list_trash().is_empty());
        let left = crate::vfs::read_dir(s.trash_dir()).unwrap().filter_map(|e| e.ok()).filter(|e| !e.file_name().to_string_lossy().starts_with("index.json")).count();
        assert_eq!(left, 0);
        assert!(lib.open().list_trash().is_empty());
    }

    #[test]
    fn tree_writer_lists_from_the_parsed_documents() {
        let lib = Lib::new("writerlist");
        let mut s = lib.open();
        let ids: Vec<String> = (0..5).map(|i| s.create_from(&doc(&format!("页 {i}"))).unwrap()).collect();
        let _ = s.list();
        let mut w = s.tree_writer();
        DOC_READS.with(|n| n.set(0));
        w.delete(&ids[0], None).unwrap();
        let listed = w.list();
        assert_eq!(listed.len(), 4);
        assert!(listed.iter().all(|e| e.title.starts_with("页")));
        assert_eq!(DOC_READS.with(|n| n.get()), 0);
    }

    #[test]
    fn a_listing_elsewhere_is_counted_and_taken_over() {
        let lib = Lib::new("adopt");
        let mut s = lib.open();
        for i in 0..6 { s.create_from(&doc(&format!("页 {i}"))).unwrap(); }
        let mut s = lib.open();
        DOC_READS.with(|n| n.set(0));
        assert_eq!(s.list_with(None, false).len(), 6);
        assert_eq!(DOC_READS.with(|n| n.get()), 0);
        let mut w = s.tree_writer();
        let progress = ListProgress::default();
        let listed = w.list_with(Some(&progress), true);
        assert_eq!((progress.done.load(std::sync::atomic::Ordering::Relaxed), progress.total.load(std::sync::atomic::Ordering::Relaxed)), (6, 6));
        assert!(listed.iter().all(|e| e.title.starts_with("页")));
        let late = s.create_from(&doc("晚到")).unwrap();
        s.adopt(w);
        DOC_READS.with(|n| n.set(0));
        let now = s.list();
        assert_eq!(DOC_READS.with(|n| n.get()), 1, "only the page written meanwhile");
        assert_eq!(now.len(), 7);
        assert!(now.iter().any(|e| e.id == late && e.title == "晚到"));
        let mut w = s.tree_writer();
        let _ = w.list();
        assert!(w.initialize_manual_order().unwrap());
        let _ = w.list();
        s.adopt(w);
        let before = loads();
        assert!(!s.initialize_manual_order().unwrap());
        let _ = s.list();
        assert_eq!(loads(), before, "nothing read again");
    }

    #[test]
    fn unreadable_trash_folder_keeps_its_index() {
        let lib = Lib::new("trashdir");
        STAY_5.with(|k| k.set(true));
        let mut s = lib.open();
        STAY_5.with(|k| k.set(false));
        let a = s.create_from(&doc("一")).unwrap();
        s.delete(&a, None).unwrap();
        let trash = lib.0.join(".ohmynote/trash");
        let index = crate::vfs::read(trash.join("index.json")).unwrap();
        crate::vfs::rename(&trash, lib.0.join(".ohmynote/trash-away")).unwrap();
        crate::vfs::write(&trash, b"").unwrap();
        let mut s = Store { file_changes: vec![], top_dir: lib.0.to_path_buf(), index: HashMap::new(), foreign: DiskIndex::new(), flat: false, migrated: None, trash: serde_json::from_slice(&index).unwrap(), warnings: vec![], loaded: Default::default(), written: Default::default(), copied: Default::default(), reads_as: Default::default(), comment_seen: Default::default(), parsed: Default::default(), checked: HashMap::new(), inodes: Default::default(), inodes_due: Default::default(), writes: Default::default(), batch: Default::default(), view: Default::default(), v5: false, me: device(), clock: Default::default(), seen: Default::default(), merged: Default::default(), key: library_key(&lib.0), place_by_hand: true, v6: false, seen_trash: Default::default(), purging: Default::default(), synced: Default::default(), tables_kept: Default::default(), name_later: Default::default(), saving: Default::default(), outside: Default::default() , here: Default::default() , clean_due: None, v4_stars: Default::default(), keys: Default::default(), top_locked_cache: std::cell::Cell::new(None) };
        assert_eq!(s.list_trash().len(), 1);
        assert_eq!(s.trash.len(), 1);
    }

    #[test]
    fn two_instances_keep_each_others_entries() {
        let lib = Lib::new("two");
        let mut a = lib.open();
        let mut b = lib.open();
        let one = a.create_from(&doc("一")).unwrap();
        let two = b.create_from(&doc("二")).unwrap();
        a.set_pinned(&one, true).unwrap();
        b.set_width(&two, PageWidth::Wide).unwrap();
        let mut c = lib.open();
        let list = c.list();
        assert_eq!(list.len(), 2);
        assert!(list.iter().find(|e| e.id == one).unwrap().meta.pinned, "b kept a's entry");
        assert!(list.iter().find(|e| e.id == two).unwrap().meta.width == Some(PageWidth::Wide), "a kept b's entry");
    }

    #[test]
    fn an_instance_does_not_undo_another_ones_delete() {
        let lib = Lib::new("two-del");
        let mut a = lib.open();
        let mut b = lib.open();
        let id = a.create_from(&doc("一")).unwrap();
        let two = a.create_from(&doc("二")).unwrap();
        a.delete(&id, None).unwrap();
        b.set_pinned(&id, true).unwrap();
        let mut c = lib.open();
        assert_eq!(c.list().iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), vec![two.as_str()]);
        assert_eq!(c.list_trash().len(), 1);
    }

    #[test]
    fn stale_temporary_path_does_not_block_save() {
        let lib = Lib::new("savefail");
        let mut s = lib.open();
        let id = s.create_from(&doc("旧")).unwrap();
        crate::vfs::create_dir(with_suffix(&s.path(&id), ".tmp")).unwrap();
        s.save(&id, &doc("新")).unwrap();
        assert_eq!(s.load(&id).unwrap().title.text, "新");
    }

    struct Old<'a> { lib: &'a Lib, format: u32, index: HashMap<String, Meta>, trash: HashMap<String, Trashed> }

    impl<'a> Old<'a> {
        fn new(lib: &'a Lib, format: u32) -> Self {
            crate::vfs::create_dir_all(lib.0.join("docs")).unwrap();
            Old { lib, format, index: HashMap::new(), trash: HashMap::new() }
        }
        fn put(&mut self, d: &Document, meta: Meta) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::write(self.lib.0.join("docs").join(format!("{id}.xml")), docxml::serialize(d)).unwrap();
            self.index.insert(id.clone(), Meta { created: meta.created.max(1), modified: 1, ..meta });
            id
        }
        fn doc(&mut self, title: &str, meta: Meta) -> String { self.put(&doc(title), meta) }
        fn raw(&mut self, xml: &str, meta: Meta) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::write(self.lib.0.join("docs").join(format!("{id}.xml")), xml).unwrap();
            self.index.insert(id.clone(), Meta { created: 1, modified: 1, ..meta });
            id
        }
        fn md(&mut self, name: &str, body: &str, meta: Meta) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::write(self.lib.0.join("docs").join(format!("{id}.md")), body).unwrap();
            self.index.insert(id.clone(), Meta { created: 1, modified: 1, markdown: true, name: Some(name.into()), ..meta });
            id
        }
        fn folder(&mut self, name: &str, parent: Option<&str>) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            self.index.insert(id.clone(), Meta { folder: Some(name.into()), parent: parent.map(str::to_string), created: 1, modified: 1, ..Default::default() });
            id
        }
        fn trashed(&mut self, title: &str) -> String {
            let id = uuid::Uuid::new_v4().to_string();
            crate::vfs::create_dir_all(self.lib.0.join("trash")).unwrap();
            crate::vfs::write(self.lib.0.join("trash").join(format!("{id}.xml")), docxml::serialize(&doc(title))).unwrap();
            self.trash.insert(id.clone(), Trashed { meta: Meta { created: 1, modified: 1, ..Default::default() }, deleted: now(), root: None });
            id
        }
        fn write(&self) {
            crate::vfs::write(self.lib.0.join("index.json"), serde_json::to_vec(&self.index).unwrap()).unwrap();
            crate::vfs::create_dir_all(self.lib.0.join("trash")).unwrap();
            crate::vfs::write(self.lib.0.join("trash/index.json"), serde_json::to_vec(&self.trash).unwrap()).unwrap();
            crate::vfs::write(self.lib.0.join("format.json"), format!("{{\"format\": {}}}", self.format)).unwrap();
        }
    }

    fn linking(title: &str, targets: &[(&str, &str)]) -> Document {
        let mut d = doc(title);
        for (id, t) in targets {
            let mut text = crate::model::RichText::plain("见 ");
            text.push("\u{fffc}", crate::model::Marks { inline: Some(docxml::to_inline(crate::model::InlineKind::DocLink(crate::model::InlineDocLink { id: id.to_string(), title: t.to_string() }))), ..Default::default() });
            let mut b = crate::model::Block::text("");
            b.text = text;
            d.blocks.push(b);
        }
        d
    }

    fn folders_of(list: &[Entry], id: &str) -> Vec<String> {
        let by: HashMap<&str, &Entry> = list.iter().map(|e| (e.id.as_str(), e)).collect();
        let mut out = vec![];
        let mut p = by[id].meta.parent.as_deref();
        while let Some(f) = p { out.insert(0, by[f].title.clone()); p = by[f].meta.parent.as_deref(); }
        out
    }

    fn targets(e: &Entry) -> Vec<String> { let mut t: Vec<String> = e.links.iter().map(|l| l.target.clone()).collect(); t.sort(); t }

    #[test]
    fn format_3_moves_to_real_folders() {
        let lib = Lib::new("to-folders");
        let outside = Lib::new("to-folders-outside");
        crate::vfs::create_dir_all(&outside.0).unwrap();
        crate::vfs::write(outside.0.join("外面.md"), "外面的笔记\n").unwrap();
        let mut old = Old::new(&lib, 3);
        let work = old.folder("工作", None);
        let sub = old.folder("子", Some(&work));
        let deep = old.folder("深", Some(&sub));
        let same1 = old.folder("同名", None);
        let same2 = old.folder("同名", None);
        old.index.get_mut(&same2).unwrap().created = 2;
        let slash = old.folder("a/b", None);
        let lost = old.folder("孤儿", Some("no-such-folder"));
        let w1 = old.doc("周报", Meta { parent: Some(work.clone()), created: 10, pinned: true, opened: 77, ..Default::default() });
        let w2 = old.doc("周报", Meta { parent: Some(work.clone()), created: 20, ..Default::default() });
        let top = old.doc("周报", Meta { created: 30, ..Default::default() });
        let odd = old.doc("x:y?<z>", Meta { parent: Some(sub.clone()), ..Default::default() });
        let empty = old.doc("", Meta { parent: Some(slash.clone()), ..Default::default() });
        let con = old.doc("CON", Meta::default());
        let dot = old.doc(".hidden", Meta { parent: Some(lost.clone()), ..Default::default() });
        let md = old.md("随手记", "看图 ![](assets/p.png)\n", Meta { parent: Some(deep.clone()), ..Default::default() });
        let index_doc = old.put(&linking("索引", &[(&w1, "周报"), (&md, "随手记"), ("gone-id", "已删除")]), Meta::default());
        let back = old.put(&linking("回链", &[(&index_doc, "索引"), (&w2, "周报")]), Meta { parent: Some(deep.clone()), ..Default::default() });
        let pic = old.raw("<title>图</title>\n<img src=\"assets/p.png\"/>\n<p>=\"assets/x\"</p>\n", Meta { parent: Some(same2.clone()), ..Default::default() });
        let local = uuid::Uuid::new_v4().to_string();
        let local_file = outside.0.fs_canonicalize().unwrap().join("外面.md");
        old.index.insert(local.clone(), Meta { created: 1, modified: 1, markdown: true, path: Some(local_file.to_string_lossy().into()), opened: 5, ..Default::default() });
        old.index.insert(uuid::Uuid::new_v4().to_string(), Meta { created: 1, modified: 1, ..Default::default() });
        let trashed = old.trashed("删掉的");
        let away = uuid::Uuid::new_v4().to_string();
        old.index.insert(away.clone(), Meta { created: 1, modified: 1, markdown: true, path: Some("/no/such/notes.md".into()), ..Default::default() });
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        crate::vfs::write(lib.0.join("assets/p.png"), b"png").unwrap();
        crate::vfs::create_dir_all(lib.0.join("themes")).unwrap();
        crate::vfs::write(lib.0.join("themes/mine.json"), b"{}").unwrap();
        crate::vfs::write(lib.0.join("preferences.json"), b"{\"a\":1}").unwrap();
        crate::vfs::write(lib.0.join("settings.json"), b"{\"window_size\":[800.0,600.0],\"sidebar_width\":250.0}").unwrap();
        let before: HashMap<String, (String, String)> = crate::vfs::read_dir(lib.0.join("docs")).unwrap().flatten().map(|e| {
            let p = e.path();
            let id = p.file_stem().unwrap().to_string_lossy().into_owned();
            let text = crate::vfs::read_to_string(&p).unwrap();
            let d = if p.extension().unwrap() == "md" { crate::markdown::parse_file(&text, "", None) } else { docxml::parse(&text).unwrap() };
            (id, (d.title.text.clone(), d.plain_text()))
        }).collect();

        assert_eq!(Store::migration_state(&lib.0), MigrationState::NeedsConsent(ConsentReason::OtherDevice(DeviceHint::MissingFile("/no/such/notes.md".into()))));
        old.index.retain(|k, _| k != &away);
        old.write();
        assert_eq!(Store::migration_state(&lib.0), MigrationState::Silent);
        let report = Store::migrate(&lib.0).unwrap();
        assert_eq!((report.docs, report.folders), (before.len(), 7));
        assert_eq!(report.backup, lib.0.join(".ohmynote").join(migrate::BACKUP));
        assert_eq!(Store::migration_state(&lib.0), MigrationState::NotNeeded);
        let mut s = lib.open();
        let list = s.list();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        let by: HashMap<&str, &Entry> = list.iter().map(|e| (e.id.as_str(), e)).collect();
        for (id, (title, body)) in &before {
            let d = s.load(id).unwrap();
            assert_eq!(d.plain_text(), body.replace("](assets/", "](.assets/"), "{title}");
            if id != &md { assert_eq!(d.title.text, *title); }
        }
        assert_eq!(by[md.as_str()].title, "随手记");
        assert_eq!(folders_of(&list, &w1), ["工作"]);
        assert_eq!(folders_of(&list, &odd), ["工作", "子"]);
        assert_eq!(folders_of(&list, &md), ["工作", "子", "深"]);
        assert_eq!(folders_of(&list, &back), ["工作", "子", "深"]);
        assert_eq!(folders_of(&list, &empty), ["a／b"]);
        assert_eq!(folders_of(&list, &dot), ["孤儿"]);
        assert_eq!(folders_of(&list, &pic), ["同名 (2)"]);
        assert!(folders_of(&list, &top).is_empty() && folders_of(&list, &con).is_empty());
        assert_eq!(by[same1.as_str()].title, "同名");
        for (id, rel) in [(&w1, "工作/周报.xml"), (&w2, "工作/周报 (2).xml"), (&top, "周报.xml"), (&odd, "工作/子/x：y？＜z＞.xml"), (&empty, "a／b/未命名文档.xml"),
            (&con, "CON_.xml"), (&dot, "孤儿/hidden.xml"), (&md, "工作/子/深/随手记.md"), (&index_doc, "索引.xml"), (&back, "工作/子/深/回链.xml"), (&pic, "同名 (2)/图.xml")] {
            assert_eq!(s.file_path(id).unwrap(), s.abs(rel), "{rel}");
            assert!(s.abs(rel).fs_is_file(), "{rel}");
        }
        assert_eq!(targets(by[index_doc.as_str()]), { let mut t = vec![w1.clone(), md.clone(), "gone-id".into()]; t.sort(); t });
        assert_eq!(targets(by[back.as_str()]), { let mut t = vec![index_doc.clone(), w2.clone()]; t.sort(); t });
        let text = crate::vfs::read_to_string(s.abs("索引.xml")).unwrap();
        assert!(text.contains("href=\"工作/周报.xml\"") && text.contains("href=\"工作/子/深/随手记.md\"") && text.contains("doc-id=\"gone-id\""), "{text}");
        let text = crate::vfs::read_to_string(s.abs("工作/子/深/回链.xml")).unwrap();
        assert!(text.contains("href=\"../../../索引.xml\"") && text.contains("href=\"../../周报 (2).xml\""), "{text}");
        for id in before.keys() { for e in &list { if let Some(p) = s.file_path(&e.id) && !e.meta.local() { assert!(!crate::vfs::read_to_string(p).unwrap().contains(id.as_str())); } } }
        assert!(lib.0.join(".assets/p.png").fs_is_file() && !lib.0.join("assets").fs_exists());
        assert_eq!(crate::vfs::read_to_string(s.abs("同名 (2)/图.xml")).unwrap(), "<title>图</title>\n<img src=\".assets/p.png\"/>\n<p>=\"assets/x\"</p>\n");
        assert_eq!(crate::vfs::read_to_string(s.abs("工作/子/深/随手记.md")).unwrap(), "看图 ![](.assets/p.png)\n");
        assert!(by[w1.as_str()].meta.pinned);
        assert_eq!(by[w1.as_str()].meta.opened, 77);
        let index = lib.meta_text();
        assert!(!index.contains("opened") && !index.contains("外面") && index.contains("\"工作/子/\""));
        assert!(by[local.as_str()].meta.local());
        assert_eq!(s.load(&local).unwrap().plain_text(), "外面的笔记");
        assert!(local_file.fs_is_file());
        assert_eq!(s.settings().window_size, Some([800., 600.]));
        assert_eq!(s.settings().sidebar_width, Some(250.));
        assert!(lib.0.join(".ohmynote/preferences.json").fs_is_file() && lib.0.join(".ohmynote/themes/mine.json").fs_is_file());
        let mut top_names: Vec<String> = crate::vfs::read_dir(&lib.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        top_names.sort();
        assert_eq!(top_names, [".assets", ".ohmynote", "CON_.xml", "a／b", "同名", "同名 (2)", "周报.xml", "孤儿", "工作", "索引.xml"]);
        let backup = lib.0.join(".ohmynote").join(migrate::BACKUP);
        for id in before.keys() { assert!(backup.join("docs").join(format!("{id}.xml")).fs_is_file() || backup.join("docs").join(format!("{id}.md")).fs_is_file()); }
        assert!(backup.join("index.json").fs_is_file() && backup.join("format.json").fs_is_file() && backup.join("trash/index.json").fs_is_file());
        let t = s.list_trash();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].title, "删掉的");
        drop(s);
        let mut s = lib.open();
        let again = s.list();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        assert_eq!({ let mut a: Vec<_> = again.iter().map(|e| (e.id.clone(), e.title.clone(), e.meta.parent.clone())).collect(); a.sort(); a },
            { let mut a: Vec<_> = list.iter().map(|e| (e.id.clone(), e.title.clone(), e.meta.parent.clone())).collect(); a.sort(); a });
        for e in again.iter().filter(|e| e.meta.folder.is_none()) {
            let p = s.file_path(&e.id).unwrap();
            let bytes = crate::vfs::read(&p).unwrap();
            let d = s.load_for_edit(&e.id, false).unwrap();
            s.save(&e.id, &d).unwrap();
            assert_eq!(s.file_path(&e.id).unwrap(), p, "{}", e.title);
            if e.id == pic { let d = s.load_for_edit(&e.id, false).unwrap(); let once = crate::vfs::read(&p).unwrap(); s.save(&e.id, &d).unwrap(); assert_eq!(crate::vfs::read(&p).unwrap(), once); continue; }
            assert_eq!(crate::vfs::read(&p).unwrap(), bytes, "{}", e.title);
        }
        s.restore(&trashed).unwrap();
        assert_eq!(s.file_path(&trashed).unwrap(), s.abs("删掉的.xml"));
    }

    #[test]
    fn failed_migration_leaves_the_old_library() {
        let lib = Lib::new("fail-migration");
        let mut old = Old::new(&lib, 3);
        let f = old.folder("夹", None);
        for i in 0..4 { old.doc(&format!("文{i}"), Meta { parent: Some(f.clone()), ..Default::default() }); }
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        let snapshot = |root: &Path| { let mut v = vec![]; fn walk(d: &Path, v: &mut Vec<(PathBuf, Vec<u8>)>) { for e in crate::vfs::read_dir(d).unwrap().flatten() { let p = e.path(); if p.fs_is_dir() { v.push((p.clone(), vec![])); walk(&p, v); } else { v.push((p.clone(), crate::vfs::read(&p).unwrap())); } } } walk(root, &mut v); v.sort(); v };
        let before: Vec<_> = snapshot(&lib.0).into_iter().filter(|(p, _)| !p.starts_with(lib.0.join(".ohmynote")) && !p.ends_with(".lock")).collect();
        let err = Store::migrate(&lib.0).expect_err("the injected failure");
        assert!(err.to_string().contains("已保持原样"), "{err}");
        let after: Vec<_> = snapshot(&lib.0).into_iter().filter(|(p, _)| !p.starts_with(lib.0.join(".ohmynote")) && !p.ends_with(".lock")).collect();
        assert_eq!(after, before);
        assert!(!lib.0.join(".ohmynote/format.json").fs_exists() && !lib.0.join(".ohmynote/index.json").fs_exists());
        let mut s = lib.open();
        assert_eq!(s.list().len(), 5);
        assert!(!s.create_from(&doc("还能写")).unwrap().is_empty());
        drop(s);

        let crashed = Lib::new("crashed");
        let mut old = Old::new(&crashed, 3);
        let a = old.doc("甲", Meta::default());
        old.write();
        crate::vfs::create_dir_all(crashed.0.join(".ohmynote")).unwrap();
        crate::vfs::create_dir_all(crashed.0.join("半路")).unwrap();
        crate::vfs::write(crashed.0.join("甲.xml"), b"half").unwrap();
        crate::vfs::write(crashed.0.join(".ohmynote/migration.json"), b"{\"files\":[\"\xe7\x94\xb2.xml\"],\"dirs\":[\"\xe5\x8d\x8a\xe8\xb7\xaf\"],\"internal\":[],\"assets\":false}").unwrap();
        let mut s = crashed.migrated();
        assert!(!crashed.0.join("半路").fs_exists());
        assert_eq!(s.load(&a).unwrap().title.text, "甲");
        assert_eq!(s.file_path(&a).unwrap(), s.abs("甲.xml"));
        assert_eq!(s.list().len(), 1);
        crate::vfs::write(crashed.0.join("format.json"), b"{\"format\": 3}").unwrap();
        crate::vfs::create_dir_all(crashed.0.join("docs")).unwrap();
        drop(s);
        let mut s = crashed.open();
        assert!(!crashed.0.join("format.json").fs_exists() && !crashed.0.join("docs").fs_exists());
        assert!(crashed.0.join(".ohmynote").join(migrate::BACKUP).join("format.json.2").fs_is_file());
        assert_eq!(s.list().len(), 1);
    }

    #[test]
    fn moves_and_renames_keep_links() {
        let lib = Lib::new("relink");
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let b = s.create_from(&linking("乙", &[(&a, "甲")])).unwrap();
        let a_doc = linking("甲", &[(&b, "乙")]);
        s.save(&a, &a_doc).unwrap();
        assert!(crate::vfs::read_to_string(s.abs("甲.xml")).unwrap().contains("href=\"乙.xml\""));
        s.load_for_edit(&a, false).unwrap();
        let f = s.create_folder("夹", None).unwrap();
        assert!(lib.0.join("夹").fs_is_dir());
        s.set_parent(&b, Some(&f)).unwrap();
        assert!(s.abs("夹/乙.xml").fs_is_file() && !s.abs("乙.xml").fs_exists());
        assert!(crate::vfs::read_to_string(s.abs("甲.xml")).unwrap().contains("href=\"夹/乙.xml\""));
        assert!(crate::vfs::read_to_string(s.abs("夹/乙.xml")).unwrap().contains("href=\"../甲.xml\""));
        s.save(&a, &a_doc).unwrap();
        s.rename(&f, "新夹").unwrap();
        assert!(crate::vfs::read_to_string(s.abs("甲.xml")).unwrap().contains("href=\"新夹/乙.xml\""));
        s.save(&a, &linking("丙", &[(&b, "乙")])).unwrap();
        assert!(s.abs("丙.xml").fs_is_file() && !s.abs("甲.xml").fs_exists());
        assert!(crate::vfs::read_to_string(s.abs("新夹/乙.xml")).unwrap().contains("href=\"../丙.xml\""));
        let c = s.create_from(&doc("丙")).unwrap();
        assert_eq!(s.file_path(&c).unwrap(), s.abs("丙 (2).xml"));
        s.save(&c, &doc("丙")).unwrap();
        assert_eq!(s.file_path(&c).unwrap(), s.abs("丙 (2).xml"), "a numbered name fits its title");
        let list = s.list();
        assert_eq!(targets(list.iter().find(|e| e.id == b).unwrap()), std::slice::from_ref(&a));
        let journal = s.track_file_changes();
        s.set_parent(&b, None).unwrap();
        let changes = journal.take();
        assert!(s.abs("乙.xml").fs_is_file());
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("新夹/乙.xml").fs_is_file() && !s.abs("乙.xml").fs_exists());
        assert!(crate::vfs::read_to_string(s.abs("丙.xml")).unwrap().contains("href=\"新夹/乙.xml\""));
    }

    #[test]
    fn markdown_mentions_stay_links() {
        let lib = Lib::new("md-mention");
        let mut s = lib.open();
        let f = s.create_folder("命令 集", None).unwrap();
        let g = s.create_folder("Bash", None).unwrap();
        let a = s.create_from_in(&doc("甲 乙"), Some(&f)).unwrap();
        let m = s.create_markdown_in(&doc("笔记"), "", Some(&g)).unwrap();
        s.save(&m, &linking("笔记", &[(&f, "命令 集"), (&a, "甲 乙"), ("no-such-id", "别处")])).unwrap();
        let text = crate::vfs::read_to_string(s.file_path(&m).unwrap()).unwrap();
        assert!(text.contains("见 [命令 集](../命令%20集/)") && text.contains("见 [甲 乙](../命令%20集/甲%20乙.xml)"), "{text}");
        assert!(text.contains("见 别处\n") || text.ends_with("见 别处\n"), "a mention of nothing keeps its title: {text}");
        let back = s.load(&m).unwrap();
        let links: Vec<Option<String>> = back.blocks.iter().flat_map(|b| b.text.spans().map(|(_, k)| k.link.clone())).flatten().map(Some).collect();
        assert_eq!(links, [Some("../命令%20集/".to_string()), Some("../命令%20集/甲%20乙.xml".to_string())]);
    }

    #[test]
    fn a_writers_rename_is_followed_by_id() {
        let lib = Lib::new("rename-writer");
        let mut s = lib.open();
        let f = s.create_folder("项目", None).unwrap();
        let a = s.create_from_in(&doc_with("甲", "一"), Some(&f)).unwrap();
        let b = s.create_from_in(&doc_with("乙", "二"), Some(&f)).unwrap();
        s.list();
        let mut open = s.load_for_edit(&a, false).unwrap();
        let (n, mut w) = (s.writes(), s.tree_writer());
        let journal = w.track_file_changes();
        w.rename(&f, "改过").unwrap();
        assert_eq!(journal.take().len(), 1);
        let mut w2 = s.tree_writer();
        w2.rename(&f, "再改").unwrap();
        let listed = w2.list();
        assert!(lib.0.join("再改/甲.xml").is_file() && !lib.0.join("项目").exists() && !lib.0.join("改过").exists());
        assert_eq!(listed.iter().find(|e| e.id == f).unwrap().title, "再改");
        assert_eq!(s.index[&a].rel, "项目/甲.xml");
        assert!(s.load(&b).is_err());
        open.blocks.push(crate::model::Block::text("改名途中写的"));
        s.save_editor(&a, &open).unwrap();
        assert!(crate::vfs::read_to_string(lib.0.join("再改/甲.xml")).unwrap().contains("改名途中写的"));
        assert!(!lib.0.join("项目").exists());
        assert_ne!(s.writes(), n);
        let n = s.writes();
        let (mut early, mut w3) = (s.tree_writer(), s.tree_writer());
        early.list();
        w3.rename(&f, "定稿").unwrap();
        w3.list();
        assert_eq!(s.writes(), n);
        s.adopt(w3);
        assert_ne!(s.writes(), n, "a writer from before the rename could still be taken over");
        assert_eq!(s.index[&b].rel, "定稿/乙.xml");
        assert_eq!(s.load(&b).unwrap().title.text, "乙");
        drop(early);
    }

    #[test]
    fn a_writers_moves_and_renames_land_in_the_shards() {
        let lib = Lib::new("writer-shards");
        let mut s = lib.open();
        let f = s.create_folder("项目", None).unwrap();
        let g = s.create_folder("归档", None).unwrap();
        let a = s.create_from_in(&doc_with("甲", "一"), Some(&f)).unwrap();
        s.list();
        let mut w = s.tree_writer();
        w.rename(&f, "改过").unwrap();
        w.move_in_tree(&a, Some(&g), None).unwrap();
        w.list();
        s.adopt(w);
        assert_eq!(s.index[&a].rel, "归档/甲.xml");
        let d = lib.0.join(".ohmynote/meta");
        let me = s.me.id.clone();
        assert!(d.join(&me).fs_is_dir() && !d.join(format!("{me}.json")).fs_exists());
        let mut warnings = vec![];
        let m = meta::load(&lib.0, &me, &mut warnings);
        assert_eq!(m.get(&a, "path").and_then(|v| v.as_str()), Some("归档/甲.xml"));
        assert_eq!(m.get(&f, "path").and_then(|v| v.as_str()), Some("改过/"));
        let mut fresh = lib.open();
        let listed = fresh.list();
        assert_eq!(listed.iter().find(|e| e.id == f).unwrap().title, "改过");
        assert_eq!(listed.iter().find(|e| e.id == a).unwrap().meta.parent.as_deref(), Some(g.as_str()));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_rename_changes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let lib = Lib::new("rename-fails");
        let mut s = lib.open();
        let outer = s.create_folder("外", None).unwrap();
        let inner = s.create_folder("内", Some(&outer)).unwrap();
        let a = s.create_from_in(&doc("甲"), Some(&inner)).unwrap();
        s.list();
        let dir = lib.0.join("外");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let mut w = s.tree_writer();
        let journal = w.track_file_changes();
        let r = w.rename(&inner, "新名");
        let listed = w.list();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.is_err());
        assert!(journal.take().is_empty());
        assert!(lib.0.join("外/内/甲.xml").is_file() && !lib.0.join("外/新名").exists());
        assert_eq!(listed.iter().find(|e| e.id == inner).unwrap().title, "内");
        assert_eq!(w.index[&a].rel, "外/内/甲.xml");
    }

    #[cfg(windows)]
    #[test]
    fn a_rename_held_up_by_an_open_file_changes_nothing() {
        use std::os::windows::fs::OpenOptionsExt;
        let lib = Lib::new("rename-held");
        let mut s = lib.open();
        let outer = s.create_folder("外", None).unwrap();
        let inner = s.create_folder("内", Some(&outer)).unwrap();
        let a = s.create_from_in(&doc("甲"), Some(&inner)).unwrap();
        s.list();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(lib.0.join("外/内/甲.xml")).unwrap();
        let mut w = s.tree_writer();
        let journal = w.track_file_changes();
        let r = w.rename(&inner, "新名");
        let listed = w.list();
        drop(held);
        assert!(r.is_err(), "a folder with a file held open was renamed");
        assert!(journal.take().is_empty());
        assert!(lib.0.join("外/内/甲.xml").is_file() && !lib.0.join("外/新名").exists());
        assert_eq!(listed.iter().find(|e| e.id == inner).unwrap().title, "内");
        assert_eq!(w.index[&a].rel, "外/内/甲.xml");
        let mut w = s.tree_writer();
        w.rename(&inner, "新名").unwrap();
        assert!(lib.0.join("外/新名/甲.xml").is_file());
    }

    #[test]
    fn a_rename_made_while_listing_keeps_the_page() {
        let lib = Lib::new("rename-while-listing");
        let mut s = lib.open();
        let a = s.create_from(&doc("未命名")).unwrap();
        let b = s.create_from(&doc("别的")).unwrap();
        s.list();
        let mut d = s.load_for_edit(&a, false).unwrap();
        d.title = crate::model::RichText::plain("自检");
        assert!(s.save_editor_naming_later(&a, &d).unwrap().1);
        let mut w = s.tree_writer();
        let renamed = a.clone();
        AFTER_WALK.with(|h| *h.borrow_mut() = Some(Box::new(move || w.follow_name(&renamed, "自检").unwrap())));
        let listed = s.list();
        assert!(AFTER_WALK.with(|h| h.borrow().is_none()), "the write did not run inside list");
        assert!(lib.0.join("自检.xml").is_file() && !lib.0.join("未命名.xml").exists());
        let ids: Vec<&str> = listed.iter().filter(|e| e.meta.folder.is_none()).map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), 2, "a page was dropped or listed twice: {ids:?}");
        assert!(ids.contains(&a.as_str()) && ids.contains(&b.as_str()), "the renamed page lost its id: {ids:?}");
        assert_eq!(s.index[&a].rel, "自检.xml");
        assert!(s.file_path(&a).is_some_and(|p| p.is_file()));
    }

    #[test]
    fn the_editors_save_names_the_file_later() {
        let lib = Lib::new("name-later");
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let mut other = doc("乙");
        other.blocks.push(crate::model::Block::text(""));
        other.blocks[0].text.push("甲", crate::model::Marks { link: Some("甲.xml".into()), ..Default::default() });
        let b = s.create_from(&other).unwrap();
        s.list();
        let mut d = s.load_for_edit(&a, false).unwrap();
        d.blocks.push(crate::model::Block::text("正文"));
        assert!(!s.save_editor_naming_later(&a, &d).unwrap().1);
        s.list();
        d.title = crate::model::RichText::plain("新题");
        assert!(s.save_editor_naming_later(&a, &d).unwrap().1);
        assert!(lib.0.join("甲.xml").is_file() && !lib.0.join("新题.xml").exists());
        assert!(crate::vfs::read_to_string(lib.0.join("甲.xml")).unwrap().contains("新题"));
        d.title = crate::model::RichText::plain("新题二");
        assert!(s.save_editor_naming_later(&a, &d).unwrap().1);
        let mut w = s.tree_writer();
        w.follow_name(&a, "新题").unwrap();
        assert!(lib.0.join("新题二.xml").is_file() && !lib.0.join("甲.xml").exists() && !lib.0.join("新题.xml").exists());
        assert_eq!(w.load(&b).unwrap().links(), ["新题二.xml"]);
        w.follow_name(&a, "新题二").unwrap();
        assert!(lib.0.join("新题二.xml").is_file());
        d.blocks.push(crate::model::Block::text("改名后"));
        assert!(!s.save_editor_naming_later(&a, &d).unwrap().1);
        assert!(crate::vfs::read_to_string(lib.0.join("新题二.xml")).unwrap().contains("改名后"));
        crate::vfs::write(lib.0.join("笔记.md"), "内容\n").unwrap();
        s.list();
        let m = s.index.iter().find(|(_, m)| m.rel == "笔记.md").map(|(k, _)| k.clone()).unwrap();
        let mut md = s.load_for_edit(&m, false).unwrap();
        md.title = crate::model::RichText::plain("改名笔记");
        assert!(s.save_editor_naming_later(&m, &md).unwrap().1);
        assert!(lib.0.join("笔记.md").is_file());
        s.follow_name(&m, "改名笔记").unwrap();
        assert!(lib.0.join("改名笔记.md").is_file() && !lib.0.join("笔记.md").exists());
        d.title = crate::model::RichText::plain("末题");
        s.save_editor(&a, &d).unwrap();
        assert!(lib.0.join("末题.xml").is_file());
    }

    fn points_at(s: &Store) -> BTreeMap<String, Vec<String>> {
        let name = |rel: &str| base_name(rel).to_string();
        let mut out = BTreeMap::new();
        for (id, m) in s.index.iter().filter(|(_, m)| m.folder.is_none()) {
            let doc = s.load(id).unwrap();
            let dir = parent_rel(&m.rel);
            let mut at: Vec<String> = vec![];
            for l in doc.doc_links() { at.push(format!("@{}", name(&s.index.get(&l.target).unwrap_or_else(|| panic!("{}: a mention of nothing", m.rel)).rel))); }
            for l in doc.links().iter().filter(|l| layout::file_link(l)) {
                let to = layout::link_path(dir, l).unwrap();
                assert!(s.abs(&to).fs_is_file(), "{}: link {l} finds no file at {to}", m.rel);
                at.push(format!(">{}", name(&to)));
            }
            for src in doc.asset_sources() {
                assert!(Path::new(&src).fs_is_file(), "{}: picture {src} is not there", m.rel);
                at.push(format!("!{}", name(&src.replace('\\', "/"))));
            }
            at.sort();
            out.insert(name(&m.rel), at);
        }
        out
    }

    #[test]
    fn renames_and_moves_keep_every_link_and_picture() {
        let lib = Lib::new("links-round-trip");
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        let cite = |href: &str| format!("<cite type=\"doc\" href=\"{href}\" file-type=\"docx\">x</cite>");
        w(".assets/a.png", "png");
        w("P/img/p.png", "png");
        w("P/A.xml", &format!("<title>A</title>\n<p>{} {} <a href=\"B.xml\">b</a> <a href=\"sub/C.md\">c</a> <a href=\"../Out.md\">o</a></p>\n<img src=\".assets/a.png\"/>\n<img src=\"P/img/p.png\"/>\n", cite("B.xml"), cite("../Out.xml")));
        w("P/B.xml", "<title>B</title>\n<p>b</p>\n");
        w("P/N.md", "![p](img/p.png)\n\n![a](../.assets/a.png)\n\n[B](B.xml) [C](sub/C.md) [Out](../Out.xml)\n");
        w("P/sub/C.md", "![p](../img/p.png)\n\n![a](../../.assets/a.png)\n\n[A](../A.xml) [Out](../../Out.md)\n");
        w("Out.xml", &format!("<title>Out</title>\n<p>{} <a href=\"P/N.md\">n</a></p>\n<img src=\".assets/a.png\"/>\n", cite("P/A.xml")));
        w("Out.md", "![p](P/img/p.png)\n\n[N](P/N.md) [C](P/sub/C.md)\n");
        w("Q/Keep.md", "keep\n");
        let mut s = lib.open();
        s.list();
        let id = |rel: &str, s: &Store| s.index.iter().find(|(_, m)| m.rel == rel).map(|(k, _)| k.clone()).unwrap_or_else(|| panic!("no {rel}"));
        let before = points_at(&s);
        assert_eq!(before["A.xml"], ["!a.png", "!p.png", ">B.xml", ">C.md", ">Out.md", "@B.xml", "@Out.xml"]);
        assert_eq!(before["N.md"], ["!a.png", "!p.png", ">B.xml", ">C.md", ">Out.xml"]);
        assert_eq!(before["C.md"], ["!a.png", "!p.png", ">A.xml", ">Out.md"]);
        assert_eq!(before["Out.xml"], ["!a.png", ">N.md", "@A.xml"]);
        assert_eq!(before["Out.md"], ["!p.png", ">C.md", ">N.md"]);
        let text = |rel: &str| crate::vfs::read_to_string(lib.0.join(rel)).unwrap();
        let inside: Vec<(&str, String)> = ["B.xml", "N.md", "sub/C.md"].into_iter().map(|f| (f, text(&format!("P/{f}")))).collect();
        s.rename(&id("P", &s), "R").unwrap();
        for (f, was) in &inside { assert_eq!(&text(&format!("R/{f}")), was, "{f} was rewritten by a rename of its folder"); }
        assert!(text("R/A.xml").contains("src=\"R/img/p.png\"") && text("Out.md").contains("(R/img/p.png)") && text("Out.xml").contains("href=\"R/A.xml\""));
        assert_eq!(points_at(&s), before);
        s.list();
        assert_eq!(points_at(&s), before);
        s.set_parent(&id("R", &s), Some(&id("Q", &s))).unwrap();
        assert_eq!(points_at(&s), before);
        assert_eq!(text("Q/R/B.xml"), inside[0].1);
        assert!(text("Q/R/N.md").contains("(img/p.png)") && text("Q/R/N.md").contains("(../../.assets/a.png)") && text("Q/R/N.md").contains("(../../Out.xml)"));
        assert!(text("Q/R/sub/C.md").contains("(../img/p.png)") && text("Q/R/sub/C.md").contains("(../A.xml)"));
        s.list();
        s.set_parent(&id("Q/R/N.md", &s), None).unwrap();
        assert_eq!(points_at(&s), before);
        assert!(text("N.md").contains("(Q/R/img/p.png)") && text("N.md").contains("(.assets/a.png)") && text("N.md").contains("(Q/R/B.xml)"));
        s.set_parent(&id("Q/R/A.xml", &s), None).unwrap();
        assert_eq!(points_at(&s), before);
        let r = id("Q/R", &s);
        s.set_parent(&id("N.md", &s), Some(&r)).unwrap();
        s.set_parent(&id("A.xml", &s), Some(&r)).unwrap();
        s.set_parent(&r, None).unwrap();
        s.rename(&r, "P").unwrap();
        assert_eq!(points_at(&s), before);
        for (f, was) in &inside { assert_eq!(&text(&format!("P/{f}")), was, "{f} did not come back as it was"); }
        assert_eq!(text("Out.md"), "![p](P/img/p.png)\n\n[N](P/N.md) [C](P/sub/C.md)\n");
    }

    #[test]
    fn moves_rewrite_wiki_links() {
        let lib = Lib::new("wiki-moves");
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        crate::vfs::create_dir_all(lib.0.join(".obsidian")).unwrap();
        w("projects/Plan.md", "plan\n");
        w("archive/Old.md", "old\n");
        let index = "# Index\n\n- [[projects/Plan|the plan]]\n- [[projects/Plan#Goals]]\n- [[Plan]]\n- [[../projects/Plan.md]]\n- [standard](../projects/Plan.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n";
        w("notes/Index.md", index);
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| s.index.iter().find(|(_, m)| m.rel == rel).map(|(k, _)| k.clone()).unwrap();
        let text = || crate::vfs::read_to_string(lib.0.join("notes/Index.md")).unwrap();
        let journal = s.track_file_changes();
        let plan = by_rel("projects/Plan.md", &s);
        s.set_parent(&plan, Some(&by_rel("archive", &s))).unwrap();
        assert_eq!(text(), "# Index\n\n- [[archive/Plan|the plan]]\n- [[archive/Plan#Goals]]\n- [[Plan]]\n- [[../archive/Plan.md]]\n- [standard](../archive/Plan.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n");
        s.rename(&plan, "Roadmap").unwrap();
        assert_eq!(text(), "# Index\n\n- [[archive/Roadmap|the plan]]\n- [[archive/Roadmap#Goals]]\n- [[Roadmap]]\n- [[../archive/Roadmap.md]]\n- [standard](../archive/Roadmap.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n");
        s.rename(&by_rel("archive", &s), "Done").unwrap();
        assert_eq!(text(), "# Index\n\n- [[Done/Roadmap|the plan]]\n- [[Done/Roadmap#Goals]]\n- [[Roadmap]]\n- [[../Done/Roadmap.md]]\n- [standard](../Done/Roadmap.md)\n- `[[Plan]]` in code\n\n```\n[[projects/Plan]]\n```\n");
        s.apply_file_history(&journal.take(), false).unwrap();
        assert_eq!(text(), index, "undo puts the links back");
    }

    #[test]
    fn folders_of_pictures_show_but_attachment_folders_do_not() {
        let lib = Lib::new("picture-folders");
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        w(".obsidian/app.json", r#"{"attachmentFolderPath":"attachments"}"#);
        w("Shoots/2026/a.jpg", "jpg");
        w("Shoots/2026/b.PNG", "png");
        w("Notes/Page.md", "![](img/used.png)\n\n![[shot.png]]\n");
        w("Notes/img/used.png", "png");
        w("Notes/shot.png", "png");
        w("attachments/left over.png", "png");
        w("Mixed/used.png", "png");
        w("Mixed/new.webp", "webp");
        w("Mixed/Doc.md", "![](used.png)\n");
        w("Code/src/main.rs", "fn main() {}");
        let mut s = lib.open();
        s.list();
        let folders: HashSet<String> = s.list().iter().filter(|e| e.meta.folder.is_some()).map(|e| e.meta.rel.clone()).collect();
        for shown in ["Shoots", "Shoots/2026", "Notes", "Mixed"] { assert!(folders.contains(shown), "{shown} shows: {folders:?}"); }
        for hidden in ["Notes/img", "attachments", "Code", "Code/src"] { assert!(!folders.contains(hidden), "{hidden} does not show: {folders:?}"); }
    }

    #[test]
    fn pictures_in_an_obsidian_vault_go_where_the_vault_keeps_attachments() {
        let lib = Lib::new("vault-attach");
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        w(".obsidian/app.json", r#"{"attachmentFolderPath":"attachments"}"#);
        w("Notes/Page.md", "intro\n");
        w("Plain/Doc.md", "intro\n");
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| s.index.iter().find(|(_, m)| m.rel == rel).map(|(k, _)| k.clone()).unwrap();
        let assets = Store::assets_in(&lib.0);
        let pasted = assets.join(format!("{}.png", uuid::Uuid::new_v4()));
        let named = assets.join("1a2b3c4d-diagram.png");
        crate::vfs::create_dir_all(&assets).unwrap();
        for p in [&pasted, &named] { crate::vfs::write(p, b"png").unwrap(); }
        w("attachments/diagram.png", "taken");
        let page = by_rel("Notes/Page.md", &s);
        let mut doc = s.load(&page).unwrap();
        use crate::model::{Align, Block, BlockKind, RichText};
        let img = |src: &Path| { let mut b = Block::new(BlockKind::Image { src_kind: "src".into(), src: src.to_string_lossy().into_owned(), width: None, height: None, caption: None, crop: None, share: None }, RichText::default()); b.align = Align::Center; b };
        doc.blocks.push(img(&pasted));
        doc.blocks.push(img(&named));
        s.save(&page, &doc).unwrap();
        let text = crate::vfs::read_to_string(lib.0.join("Notes/Page.md")).unwrap();
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("![[")).collect();
        assert!(lines.len() == 2 && lines[0].starts_with("![[Pasted image 20") && lines[1] == "![[diagram 1.png]]", "{text}");
        let name = lines[0].trim_start_matches("![[").trim_end_matches("]]");
        assert!(lib.0.join("attachments").join(name).fs_is_file() && lib.0.join("attachments/diagram 1.png").fs_is_file());
        assert_eq!(crate::vfs::read_to_string(lib.0.join("attachments/diagram.png")).unwrap(), "taken");
        s.save(&page, &doc).unwrap();
        assert_eq!(crate::vfs::read_to_string(lib.0.join("Notes/Page.md")).unwrap(), text);
        assert_eq!(crate::vfs::read_dir(lib.0.join("attachments")).unwrap().count(), 3);
        let back = s.load(&page).unwrap();
        assert_eq!(back.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Image { .. })).count(), 2);

        w(".obsidian/app.json", r#"{"attachmentFolderPath":"./img","useMarkdownLinks":true,"newLinkFormat":"relative"}"#);
        let plain = by_rel("Plain/Doc.md", &s);
        let mut doc = s.load(&plain).unwrap();
        doc.blocks.push(img(&named));
        s.save(&plain, &doc).unwrap();
        let text = crate::vfs::read_to_string(lib.0.join("Plain/Doc.md")).unwrap();
        assert!(text.ends_with("![](img/diagram.png)\n"), "{text}");
        assert!(lib.0.join("Plain/img/diagram.png").fs_is_file());
    }

    #[test]
    fn a_new_library_keeps_its_local_files_out_of_git_once() {
        let lib = Lib::new("omn-gitignore");
        let ignore = lib.0.join(INTERNAL).join(".gitignore");
        drop(lib.open());
        let g = crate::vfs::read_to_string(&ignore).unwrap();
        assert!(g.lines().any(|l| l == "history/") && g.lines().any(|l| l == "index.json"), "{g}");
        crate::vfs::write(&ignore, "mine\n").unwrap();
        drop(lib.open());
        assert_eq!(crate::vfs::read_to_string(&ignore).unwrap(), "mine\n");
        crate::vfs::remove_file(&ignore).unwrap();
        drop(lib.open());
        assert!(!ignore.fs_exists());
    }

    #[test]
    fn moves_rewrite_wiki_embeds_unless_the_vault_says_not_to() {
        let lib = Lib::new("wiki-embeds");
        let w = |rel: &str, text: &str| { let p = lib.0.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, text).unwrap(); };
        crate::vfs::create_dir_all(lib.0.join(".obsidian")).unwrap();
        w("Plan.md", "plan\n");
        let index = "![[Plan]]\n\nsee ![[Plan#Goals]] and [[Plan]]\n\n![[Other]] `![[Plan]]`\n";
        w("Index.md", index);
        let mut s = lib.open();
        s.list();
        let by_rel = |rel: &str, s: &Store| s.index.iter().find(|(_, m)| m.rel == rel).map(|(k, _)| k.clone()).unwrap();
        let text = || crate::vfs::read_to_string(lib.0.join("Index.md")).unwrap();
        let plan = by_rel("Plan.md", &s);
        s.rename(&plan, "Roadmap").unwrap();
        assert_eq!(text(), "![[Roadmap]]\n\nsee ![[Roadmap#Goals]] and [[Roadmap]]\n\n![[Other]] `![[Plan]]`\n");
        w(".obsidian/app.json", r#"{"alwaysUpdateLinks": false}"#);
        s.rename(&plan, "Later").unwrap();
        assert_eq!(text(), "![[Roadmap]]\n\nsee ![[Roadmap#Goals]] and [[Roadmap]]\n\n![[Other]] `![[Plan]]`\n");
    }

    #[test]
    fn moves_keep_file_links() {
        let lib = Lib::new("file-links");
        let mut s = lib.open();
        let linked = |text: &str, url: &str| { let mut b = crate::model::Block::text(""); b.text.push(text, crate::model::Marks { link: Some(url.into()), ..Default::default() }); b };
        let mut x = doc("甲");
        x.blocks = vec![linked("报告", "附件/报告%201.pdf"), linked("乙", "./乙.md#小节"), linked("网页", "https://example.com/a.pdf"), linked("本页", "#标题")];
        let a = s.create_from(&x).unwrap();
        s.load_for_edit(&a, false).unwrap();
        crate::vfs::create_dir_all(lib.0.join("附件")).unwrap();
        crate::vfs::write(lib.0.join("附件/报告 1.pdf"), b"%PDF").unwrap();
        crate::vfs::write(lib.0.join("附件/说明.md"), "附件\n").unwrap();
        let md = "---\ntags: [x]\n---\n见 [甲](%E7%94%B2.xml)  和 [报告](附件/报告%201.pdf)\n\n* 原样   保留\n";
        crate::vfs::write(lib.0.join("乙.md"), md).unwrap();
        let entries = s.list();
        let id = |rel: &str, s: &Store| s.index.iter().find(|(_, m)| m.rel == rel).map(|(k, _)| k.clone()).unwrap();
        let (b, files) = (id("乙.md", &s), id("附件", &s));
        assert!(entries.iter().any(|e| e.id == b));
        let f = s.create_folder("夹", None).unwrap();
        s.set_parent(&a, Some(&f)).unwrap();
        let links = |s: &Store, id: &str| s.load(id).unwrap().links();
        assert_eq!(links(&s, &a), ["../附件/报告%201.pdf", "../乙.md#小节", "https://example.com/a.pdf", "#标题"]);
        assert_eq!(crate::vfs::read_to_string(s.abs("乙.md")).unwrap(), md.replace("%E7%94%B2.xml", "夹/甲.xml"));
        assert!(s.save(&a, &x).is_err());
        let map = s.follow_moved_links(&a).unwrap();
        assert_eq!(map.len(), 2);
        x.map_links(&mut |l| map.get(l).cloned());
        s.save(&a, &x).unwrap();
        assert_eq!(links(&s, &a), ["../附件/报告%201.pdf", "../乙.md#小节", "https://example.com/a.pdf", "#标题"]);
        assert!(s.follow_moved_links(&a).is_none());
        s.set_parent(&files, Some(&f)).unwrap();
        assert!(s.abs("夹/附件/报告 1.pdf").fs_is_file());
        assert_eq!(links(&s, &a)[0], "附件/报告%201.pdf");
        assert_eq!(links(&s, &b), ["夹/甲.xml", "夹/附件/报告%201.pdf"]);
        s.rename(&f, "新夹").unwrap();
        assert_eq!(links(&s, &a)[..2], ["附件/报告%201.pdf", "../乙.md#小节"]);
        assert_eq!(links(&s, &b), ["新夹/甲.xml", "新夹/附件/报告%201.pdf"]);
    }

    #[test]
    fn file_link_paths() {
        assert_eq!(layout::link_path("工作", "../附件/周%20报.pdf#p2").as_deref(), Some("附件/周 报.pdf"));
        assert_eq!(layout::link_path("", "../外面/a.pdf").as_deref(), Some("../外面/a.pdf"));
        assert_eq!(layout::link_path("a", "https://x.y/z.pdf"), None);
        assert_eq!(layout::link_path("a", "#小节"), None);
        let none = |_: &str| None;
        assert_eq!(layout::rebase_link("甲", "乙/丙", "../../外面/a.pdf", &none).as_deref(), Some("../../../外面/a.pdf"));
        assert_eq!(layout::rebase_link("甲", "甲", "./a.pdf", &none), None);
        assert_eq!(layout::rebase_link("", "甲", "./a b.pdf?x#y", &none).as_deref(), Some("../a b.pdf?x#y"));
        let moved = |p: &str| (p == "a b.pdf").then(|| "夹/a b.pdf".to_string());
        assert_eq!(layout::rebase_link("", "", "./a%20b.pdf", &moved).as_deref(), Some("./夹/a%20b.pdf"));
    }

    #[test]
    fn renaming_back_to_a_freed_name_takes_it() {
        let lib = Lib::new("rename-freed");
        let mut s = lib.open();
        let names = |s: &Store| -> Vec<String> {
            let mut v: Vec<String> = crate::vfs::read_dir(&s.top_dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
            v.sort();
            v
        };
        let file = |s: &Store, id: &str| s.index[id].rel.clone();
        let a = s.create_folder("AAA", None).unwrap();
        let b = s.create_folder("AAA", None).unwrap();
        assert_eq!(file(&s, &b), "AAA (2)");
        s.rename(&b, "AAA").unwrap();
        assert_eq!(file(&s, &b), "AAA (2)", "taken: the number stays, not 「AAA (3)」");
        s.rename(&b, "AAA (2)").unwrap();
        assert_eq!(file(&s, &b), "AAA (2)", "unchanged");
        s.delete(&a, None).unwrap();
        s.rename(&b, "AAA").unwrap();
        assert_eq!(file(&s, &b), "AAA");
        assert_eq!(names(&s), ["AAA"]);
        s.rename(&b, "aaa").unwrap();
        assert_eq!(file(&s, &b), "aaa");
        assert_eq!(names(&s), ["aaa"], "a change of case renames the folder");
        let c = s.create_folder("AAA", None).unwrap();
        let d = s.create_folder("AAA 3", None).unwrap();
        assert_eq!(file(&s, &c), "AAA (2)");
        s.delete(&c, None).unwrap();
        s.rename(&d, "AAA").unwrap();
        assert_eq!(file(&s, &d), "AAA 3");
        s.delete(&b, None).unwrap();
        s.delete(&d, None).unwrap();
        let e = s.create_from(&doc("BBB")).unwrap();
        let f = s.create_from(&doc("BBB 2")).unwrap();
        s.rename(&f, "BBB").unwrap();
        assert_eq!(file(&s, &f), "BBB 2.xml", "taken: the number stays");
        s.rename(&f, "BBB 2").unwrap();
        assert_eq!(file(&s, &f), "BBB 2.xml");
        s.delete(&e, None).unwrap();
        s.rename(&f, "BBB").unwrap();
        assert_eq!(file(&s, &f), "BBB.xml");
        s.rename(&f, "bbb").unwrap();
        assert_eq!(names(&s), ["bbb.xml"], "a change of case renames the file");
        let g = s.create_from(&doc("CCC")).unwrap();
        let h = s.create_from(&doc("CCC")).unwrap();
        assert_eq!(file(&s, &h), "CCC (2).xml");
        s.list();
        s.delete(&g, None).unwrap();
        s.save(&h, &doc("CCC")).unwrap();
        assert_eq!(file(&s, &h), "CCC (2).xml", "the title did not change");
        s.save(&h, &doc("CCC 2")).unwrap();
        s.list();
        s.save(&h, &doc("CCC")).unwrap();
        assert_eq!(file(&s, &h), "CCC.xml");
        assert!(s.abs("CCC.xml").fs_is_file() && !s.abs("CCC 2.xml").fs_exists() && !s.abs("CCC (2).xml").fs_exists());
    }

    #[test]
    fn titles_that_look_numbered_survive_moves() {
        let lib = Lib::new("move-numbered");
        let mut s = lib.open();
        crate::vfs::write(lib.0.join("报告 (2).md"), "x\n").unwrap();
        crate::vfs::write(lib.0.join("第 2.md"), "x\n").unwrap();
        crate::vfs::create_dir_all(lib.0.join("照片 (2)")).unwrap();
        crate::vfs::write(lib.0.join("照片 (2)/说明.xml"), "<title>说明</title>\n").unwrap();
        let f = s.create_folder("夹", None).unwrap();
        let list = s.list();
        let ids: Vec<String> = list.iter().filter(|e| e.meta.markdown || e.title == "照片 (2)").map(|e| e.id.clone()).collect();
        for id in &ids { s.move_in_tree(id, Some(&f), None).unwrap(); }
        let rels = |s: &mut Store| { let mut r: Vec<String> = s.list().into_iter().filter(|e| ids.contains(&e.id)).map(|e| e.meta.rel).collect(); r.sort(); r };
        assert_eq!(rels(&mut s), ["夹/报告 (2).md", "夹/照片 (2)", "夹/第 2.md"]);
        let md = ids.iter().find(|id| s.index[*id].rel == "夹/报告 (2).md").unwrap().clone();
        s.delete(&md, None).unwrap();
        s.restore(&md).unwrap();
        assert_eq!(s.index[&md].rel, "夹/报告 (2).md");
    }

    #[test]
    fn old_numbered_names_stay() {
        let lib = Lib::new("old-numbered");
        let mut s = lib.open();
        crate::vfs::write(lib.0.join("周报.xml"), "<title>周报</title>\n").unwrap();
        crate::vfs::write(lib.0.join("周报 2.xml"), "<title>周报</title>\n").unwrap();
        let old = s.list().into_iter().find(|e| e.meta.rel == "周报 2.xml").unwrap().id;
        s.save(&old, &doc("周报")).unwrap();
        s.list();
        assert_eq!(s.index[&old].rel, "周报 2.xml", "fits its title, not renamed");
        let new = s.create_from(&doc("周报")).unwrap();
        assert_eq!(s.index[&new].rel, "周报 (2).xml");
        let third = s.create_from(&doc("周报")).unwrap();
        assert_eq!(s.index[&third].rel, "周报 (3).xml");
    }

    #[test]
    fn child_pages_live_in_a_folder_of_the_pages_name() {
        let lib = Lib::new("subdoc");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let plan = s.create_from(&linking("方案", &[(&other, "其他")])).unwrap();
        s.save(&other, &linking("其他", &[(&plan, "方案")])).unwrap();
        let journal = s.track_file_changes();
        let child = s.create_child(&plan, &doc("子页")).unwrap();
        assert_eq!(journal.take().len(), 3, "the folder, the page's move and the new page");
        assert!(s.abs("方案/方案.xml").fs_is_file() && s.abs("方案/子页.xml").fs_is_file() && !s.abs("方案.xml").fs_exists());
        assert!(crate::vfs::read_to_string(s.abs("其他.xml")).unwrap().contains("href=\"方案/方案.xml\""));
        assert!(crate::vfs::read_to_string(s.abs("方案/方案.xml")).unwrap().contains("href=\"../其他.xml\""));
        let folder = s.folder_of_note(&plan).expect("the page is its folder's 正文");
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        assert_eq!(s.index[&child].parent.as_deref(), Some(folder.as_str()));
        let list = s.list();
        let f = list.iter().find(|e| e.id == folder).unwrap();
        assert_eq!((f.note.as_deref(), f.title.as_str()), (Some(plan.as_str()), "方案"));
        assert!(list.iter().filter(|e| e.id != folder).all(|e| e.note.is_none()));
        let mut inside: Vec<&Entry> = list.iter().filter(|e| e.meta.parent.as_deref() == Some(folder.as_str())).collect();
        inside.sort_by_key(|e| (e.meta.place(), e.id.clone()));
        assert_eq!(inside.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), [plan.as_str(), child.as_str()]);
        let second = s.create_child(&plan, &doc("子页二")).unwrap();
        let third = s.create_child(&folder, &doc("子页三")).unwrap();
        assert!(s.abs("方案/子页二.xml").fs_is_file() && s.abs("方案/子页三.xml").fs_is_file());
        let grandchild = s.create_child(&child, &doc("孙页")).unwrap();
        assert!(s.abs("方案/子页/子页.xml").fs_is_file() && s.abs("方案/子页/孙页.xml").fs_is_file());
        assert!(s.folder_of_note(&child).is_some() && s.index[&grandchild].parent == s.folder_of_note(&child));
        assert_eq!(s.index[&second].parent, s.index[&third].parent);
        let lone = s.create_from(&doc("单页")).unwrap();
        let journal = s.track_file_changes();
        let kid = s.create_child(&lone, &doc("新页")).unwrap();
        let changes = journal.take();
        assert!(s.abs("单页/单页.xml").fs_is_file());
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("单页.xml").fs_is_file() && !s.abs("单页").fs_exists() && !s.index.contains_key(&kid));
        assert!(s.index[&lone].parent.is_none() && s.folder_of_note(&lone).is_none());
        s.apply_file_history(&changes, true).unwrap();
        assert!(s.abs("单页/单页.xml").fs_is_file() && s.abs("单页/新页.xml").fs_is_file() && !s.abs("单页.xml").fs_exists());
        assert!(s.folder_of_note(&lone).is_some());
    }

    #[test]
    fn a_page_keeps_its_place_when_it_gets_children() {
        let lib = Lib::new("subdoc-place");
        let mut s = lib.open();
        let old = s.create_from(&doc("旧")).unwrap();
        let mid = s.create_from(&doc("中")).unwrap();
        let new = s.create_from(&doc("新")).unwrap();
        for (id, t) in [(&old, 100), (&mid, 200), (&new, 300)] { s.index.get_mut(id).unwrap().modified = t; }
        s.save_index().unwrap();
        let order = |s: &mut Store| {
            let list = s.list();
            let mut top: Vec<&Entry> = list.iter().filter(|e| e.meta.parent.is_none()).collect();
            top.sort_by(|a, b| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
            top.iter().map(|e| e.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(order(&mut s), ["新", "中", "旧"]);
        s.create_child(&mid, &doc("子")).unwrap();
        assert_eq!(order(&mut s), ["新", "中", "旧"], "by last change, the folder takes the page's");
        s.move_in_tree(&old, None, Some(&new)).unwrap();
        assert_eq!(order(&mut s), ["旧", "新", "中"]);
        s.create_child(&old, &doc("子")).unwrap();
        assert_eq!(order(&mut s), ["旧", "新", "中"], "a hand-placed page keeps its position");
    }

    #[test]
    fn undoing_a_child_page_puts_links_back() {
        let lib = Lib::new("subdoc-undo");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let plan = s.create_from(&doc("方案")).unwrap();
        s.save(&other, &linking("其他", &[(&plan, "方案")])).unwrap();
        let journal = s.track_file_changes();
        s.create_child(&plan, &doc("子页")).unwrap();
        let changes = journal.take();
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("方案.xml").fs_is_file() && !s.abs("方案").fs_exists());
        assert!(crate::vfs::read_to_string(s.abs("其他.xml")).unwrap().contains("href=\"方案.xml\""));
        let f = s.create_folder("夹", None).unwrap();
        assert!(!s.can_have_children(&f) && s.create_child(&f, &doc("x")).is_err());
        let board = s.create_board_in("板", &crate::whiteboard::Board::default(), None).unwrap();
        assert!(!s.can_have_children(&board));
        let md = s.create_markdown(&doc("笔记"), "").unwrap();
        assert!(!s.can_have_children(&md) && s.create_child(&md, &doc("x")).is_err());
        assert!(s.abs("笔记.md").fs_is_file() && !s.abs("笔记").fs_exists() && s.folder_of_note(&md).is_none());
    }

    #[test]
    fn a_page_with_children_keeps_one_name() {
        let lib = Lib::new("subdoc-rename");
        let mut s = lib.open();
        let plan = s.create_from(&doc("方案")).unwrap();
        let child = s.create_child(&plan, &doc("子页")).unwrap();
        let folder = s.folder_of_note(&plan).unwrap();
        let ref_ = s.create_from(&linking("引用", &[(&child, "子页"), (&plan, "方案")])).unwrap();
        s.save(&plan, &doc("计划")).unwrap();
        assert!(s.abs("计划/计划.xml").fs_is_file() && s.abs("计划/子页.xml").fs_is_file() && !s.abs("方案").fs_exists());
        assert_eq!(s.folder_of_note(&plan).as_deref(), Some(folder.as_str()));
        let text = crate::vfs::read_to_string(s.path(&ref_)).unwrap();
        assert!(text.contains("href=\"计划/子页.xml\"") && text.contains("href=\"计划/计划.xml\""), "{text}");
        s.rename(&folder, "大计").unwrap();
        assert!(s.abs("大计/大计.xml").fs_is_file());
        assert_eq!(s.load(&plan).unwrap().title.text, "大计");
        let journal = s.track_file_changes();
        s.rename(&plan, "方略").unwrap();
        let changes = journal.take();
        assert!(s.abs("方略/方略.xml").fs_is_file());
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("大计/大计.xml").fs_is_file() && !s.abs("方略").fs_exists());
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        let clash = s.create_folder("甲", None).unwrap();
        s.rename(&plan, "甲").unwrap();
        assert!(s.abs("甲 (2)/甲 (2).xml").fs_is_file());
        s.delete(&clash, None).unwrap();
        s.rename(&plan, "乙").unwrap();
        s.rename(&plan, "甲").unwrap();
        assert!(s.abs("甲/甲.xml").fs_is_file(), "back to the plain name");
        let _kid = s.create_child(&plan, &doc("丙")).unwrap();
        s.rename(&plan, "丙").unwrap();
        assert!(s.abs("丙/丙.xml").fs_is_file() && s.abs("丙/丙 (2).xml").fs_is_file());
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
    }

    #[test]
    fn a_page_with_children_moves_and_goes_whole() {
        let lib = Lib::new("subdoc-move");
        let mut s = lib.open();
        let plan = s.create_from(&doc("方案")).unwrap();
        let child = s.create_child(&plan, &doc("子页")).unwrap();
        let folder = s.folder_of_note(&plan).unwrap();
        let dest = s.create_folder("归档", None).unwrap();
        s.set_parent(&folder, Some(&dest)).unwrap();
        assert!(s.abs("归档/方案/方案.xml").fs_is_file() && s.abs("归档/方案/子页.xml").fs_is_file());
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        s.set_parent(&child, Some(&dest)).unwrap();
        assert!(s.abs("归档/方案/方案.xml").fs_is_file() && s.abs("归档/子页.xml").fs_is_file());
        assert_eq!(s.note_of(&folder).as_deref(), Some(plan.as_str()));
        s.delete(&folder, None).unwrap();
        assert!(!s.abs("归档/方案").fs_exists());
        s.list();
        assert!(!s.index.contains_key(&plan));
    }

    #[test]
    fn migrated_pages_have_children_markdown_ones_do_not() {
        let lib = Lib::new("subdoc-migrated");
        let mut old = Old::new(&lib, 1);
        let p = old.doc("父", Meta::default());
        let a = old.doc("子一", Meta { parent: Some(p.clone()), created: 100, ..Default::default() });
        old.write();
        let mut s = lib.migrated();
        let list = s.list();
        let folder = list.iter().find(|e| e.note.as_deref() == Some(p.as_str())).expect("父 is its folder's 正文");
        assert_eq!(folder.title, "父");
        assert_eq!(s.index[&a].parent.as_deref(), Some(folder.id.as_str()));
        crate::vfs::create_dir_all(lib.0.join("手写")).unwrap();
        crate::vfs::write(lib.0.join("手写/手写.md"), "# 手写\n").unwrap();
        crate::vfs::write(lib.0.join("手写/别的.md"), "x\n").unwrap();
        crate::vfs::create_dir_all(lib.0.join("双")).unwrap();
        crate::vfs::write(lib.0.join("双/双.md"), "x\n").unwrap();
        crate::vfs::write(lib.0.join("双/双.xml"), docxml::serialize(&doc("双"))).unwrap();
        let list = s.list();
        let by_rel = |rel: &str| list.iter().find(|e| e.meta.rel == rel).unwrap();
        let (hand, md) = (by_rel("手写"), by_rel("手写/手写.md"));
        assert!(hand.note.is_none() && hand.meta.folder.is_some() && hand.title == "手写");
        assert_eq!(md.meta.parent.as_deref(), Some(hand.id.as_str()));
        assert!(s.folder_of_note(&md.id).is_none() && s.note_of(&hand.id).is_none() && !s.can_have_children(&hand.id));
        assert_eq!(by_rel("手写/别的.md").meta.parent.as_deref(), Some(hand.id.as_str()));
        assert_eq!(by_rel("双").note.as_deref(), Some(by_rel("双/双.xml").id.as_str()));
        assert_eq!(by_rel("双/双.md").meta.parent.as_deref(), Some(by_rel("双").id.as_str()));
        assert!(s.folder_of_note(&by_rel("双/双.md").id).is_none());
        crate::vfs::create_dir_all(lib.0.join("板")).unwrap();
        crate::vfs::write(lib.0.join("板/板.excalidraw"), crate::whiteboard::Board::default().file_json()).unwrap();
        assert!(s.list().iter().find(|e| e.meta.rel == "板").unwrap().note.is_none());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_table_unchanged_since_its_version_is_not_read_again() {
        crate::objects::snapshots(|| {
            let lib = Lib::new("table-kept");
            let mut s = lib.open();
            let t = s.create_table_in("书单", &crate::table::Base::blank(0), None).unwrap();
            let names = |s: &Store| s.versions(&t).into_iter().map(|v| v.name).collect::<Vec<_>>();
            assert!(s.snapshot_table(&t, true).unwrap());
            assert!(!s.snapshot_table(&t, true).unwrap());
            assert!(s.tables_kept.borrow().contains_key(&t));
            let path = s.path(&t);
            let mut bytes = crate::vfs::read(&path).unwrap();
            bytes.extend_from_slice(b"changed");
            crate::vfs::write(&path, &bytes).unwrap();
            assert!(s.snapshot_table(&t, true).unwrap());
            assert_eq!(names(&s).len(), 2);
            assert!(!s.snapshot_table(&t, true).unwrap());
            let newest = names(&s)[0].clone();
            crate::vfs::remove_file(crate::versions::path(&s.history_base(), &t, &newest, false).unwrap()).unwrap();
            assert!(s.snapshot_table(&t, true).unwrap());
            assert_eq!(names(&s).len(), 2);
        })
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_table_lives_with_its_notes() {
        use crate::table::{sqlite, Doc, FieldOpts, FieldType, Value};
        let lib = Lib::new("table-folder");
        let mut s = lib.open();
        let outside = s.create_from(&doc("别处的笔记")).unwrap();
        let table = s.create_table_in("书单", &crate::table::Base::blank(0), None).unwrap();
        assert!(s.abs("书单.sqlite").fs_is_file() && s.folder_of_note(&table).is_none() && !s.can_have_children(&table));
        let cells = |s: &Store, rel: &str| -> Vec<String> {
            let b = sqlite::load(&s.abs(rel)).unwrap();
            let t = &b.tables[0];
            let f = t.fields.iter().find(|f| f.ty == FieldType::Note).unwrap().id;
            t.records.iter().filter_map(|r| match r.get(f) { Value::Text(h) => Some(h.clone()), _ => None }).collect()
        };
        let point = |s: &Store, rel: &str, hrefs: &[&str]| {
            let mut d = Doc::new(sqlite::load(&s.abs(rel)).unwrap());
            let t = d.base.tables[0].id;
            let f = d.add_field(t, None, "读书笔记", FieldType::Note, FieldOpts::default()).unwrap();
            let rows: Vec<_> = d.base.tables[0].records.iter().map(|r| r.id).collect();
            d.set_cells(t, hrefs.iter().enumerate().map(|(i, h)| (rows[i], f, Value::Text(h.to_string()))).collect());
            sqlite::save(&s.abs(rel), &d.base, &d.dirty).unwrap();
        };
        point(&s, "书单.sqlite", &["别处的笔记.xml"]);
        let journal = s.track_file_changes();
        let folder = s.table_folder(&table).unwrap();
        assert!(s.abs("书单/书单.sqlite").fs_is_file() && !s.abs("书单.sqlite").fs_exists());
        assert_eq!(cells(&s, "书单/书单.sqlite"), ["../别处的笔记.xml"]);
        assert_eq!((s.folder_of_note(&table).as_deref(), s.note_of(&folder).as_deref()), (Some(folder.as_str()), Some(table.as_str())));
        assert_eq!(s.table_folder(&table).unwrap(), folder, "already there");
        let note = s.create_from_in(&doc("三体"), Some(&folder)).unwrap();
        assert!(s.abs("书单/三体.xml").fs_is_file());
        let list = s.list();
        let row = list.iter().find(|e| e.id == folder).unwrap();
        assert_eq!((row.note.as_deref(), row.title.as_str(), row.meta.kind, row.meta.folder.is_some()), (Some(table.as_str()), "书单", DocKind::Table, true));
        assert_eq!(list.iter().find(|e| e.id == note).unwrap().meta.parent.as_deref(), Some(folder.as_str()));
        let mut d = Doc::new(sqlite::load(&s.abs("书单/书单.sqlite")).unwrap());
        let (t, f) = (d.base.tables[0].id, d.base.tables[0].fields.iter().find(|f| f.ty == FieldType::Note).unwrap().id);
        let second = d.base.tables[0].records[1].id;
        d.base.writer = crate::table::Writer("agent:整理".into());
        d.set_cells(t, vec![(second, f, Value::Text("三体.xml".into()))]);
        sqlite::save(&s.abs("书单/书单.sqlite"), &d.base, &d.dirty).unwrap();
        s.rename(&note, "三体 II").unwrap();
        assert_eq!(cells(&s, "书单/书单.sqlite"), ["../别处的笔记.xml", "三体 II.xml"]);
        let by = |s: &Store| sqlite::load(&s.abs("书单/书单.sqlite")).unwrap().tables[0].records.iter().map(|r| r.updated_by.clone().unwrap_or_default()).collect::<Vec<_>>();
        assert_eq!(by(&s)[..2], ["user", "user"]);
        s.rename(&outside, "搬走的").unwrap();
        s.set_parent(&note, None).unwrap();
        assert_eq!(cells(&s, "书单/书单.sqlite"), ["../搬走的.xml", "../三体 II.xml"]);
        s.set_parent(&note, Some(&folder)).unwrap();
        s.rename(&folder, "读过的书").unwrap();
        assert!(s.abs("读过的书/读过的书.sqlite").fs_is_file() && s.abs("读过的书/三体 II.xml").fs_is_file() && !s.abs("书单").fs_exists());
        assert_eq!(cells(&s, "读过的书/读过的书.sqlite"), ["../搬走的.xml", "三体 II.xml"]);
        assert_eq!(s.note_of(&folder).as_deref(), Some(table.as_str()));
        let shelf = s.create_folder("架", None).unwrap();
        s.set_parent(&folder, Some(&shelf)).unwrap();
        assert!(s.abs("架/读过的书/读过的书.sqlite").fs_is_file() && s.abs("架/读过的书/三体 II.xml").fs_is_file());
        assert_eq!(cells(&s, "架/读过的书/读过的书.sqlite"), ["../../搬走的.xml", "三体 II.xml"]);
        s.delete(&folder, None).unwrap();
        assert!(!s.abs("架/读过的书").fs_exists() && s.abs("搬走的.xml").fs_is_file());
        assert!(s.list().iter().all(|e| e.id != note && e.id != table));
        s.restore(&folder).unwrap();
        assert!(s.abs("架/读过的书/读过的书.sqlite").fs_is_file() && s.abs("架/读过的书/三体 II.xml").fs_is_file());
        assert_eq!(s.list().iter().find(|e| e.id == folder).unwrap().note.as_deref(), Some(table.as_str()));
        drop(journal);
        crate::vfs::write(s.abs("架/读过的书/读过的书.xml"), docxml::serialize(&doc("读过的书"))).unwrap();
        let list = s.list();
        let page = list.iter().find(|e| e.meta.rel == "架/读过的书/读过的书.xml").unwrap();
        assert_eq!(list.iter().find(|e| e.id == folder).unwrap().note.as_deref(), Some(page.id.as_str()));
        let md = s.create_markdown(&doc("纯文本"), "").unwrap();
        assert!(s.table_folder(&md).is_err() && s.table_folder(&outside).is_err());
    }

    #[test]
    fn the_disk_is_the_library() {
        let lib = Lib::new("disk");
        let mut s = lib.open();
        let a = s.create_from(&doc("甲")).unwrap();
        let f = s.create_folder("夹", None).unwrap();
        let b = s.create_from(&linking("乙", &[(&a, "甲")])).unwrap();
        s.set_parent(&b, Some(&f)).unwrap();
        s.set_pinned(&a, true).unwrap();
        crate::vfs::create_dir_all(lib.0.join("外部/更深")).unwrap();
        crate::vfs::write(lib.0.join("外部/更深/新.md"), "从访达放进来\n").unwrap();
        crate::vfs::write(lib.0.join("外部/.隐藏.md"), "x").unwrap();
        crate::vfs::write(lib.0.join("外部/.云端.xml.icloud"), "").unwrap();
        crate::vfs::write(lib.0.join("外部/图.png"), "").unwrap();
        let list = s.list();
        let new = list.iter().find(|e| e.title == "新").expect("a file from the Finder");
        assert!(new.meta.markdown);
        assert_eq!(folders_of(&list, &new.id), ["外部", "更深"]);
        let cloud = list.iter().find(|e| e.title == "云端").expect("an iCloud placeholder is listed");
        assert!(s.load(&cloud.id).unwrap_err().to_string().contains("iCloud"));
        assert_eq!(list.len(), 7, "{:?}", list.iter().map(|e| &e.title).collect::<Vec<_>>());
        let new_id = new.id.clone();
        assert_eq!(s.list().iter().find(|e| e.title == "新").unwrap().id, new_id, "ids stay");
        crate::vfs::remove_dir_all(lib.0.join("外部")).unwrap();
        assert_eq!(s.list().len(), 3);
        drop(s);
        crate::vfs::remove_dir_all(lib.0.join(".ohmynote")).unwrap();
        let mut s = lib.open();
        let list = s.list();
        assert_eq!(list.len(), 3);
        let a2 = list.iter().find(|e| e.title == "甲").unwrap();
        let b2 = list.iter().find(|e| e.title == "乙").unwrap();
        assert!(!a2.meta.pinned, "attached information is lost, nothing else");
        assert_eq!(folders_of(&list, &b2.id), ["夹"]);
        assert_eq!(targets(b2), std::slice::from_ref(&a2.id));
    }

    #[test]
    fn markdown_by_any_extension() {
        let lib = Lib::new("exts");
        let mut s = lib.open();
        for name in ["夹/长.markdown", "短.mdown", "大写.MD", "文.XML.txt", "无名/.markdown"] {
            std::fs::create_dir_all(lib.0.join(name).parent().unwrap()).unwrap();
            std::fs::write(lib.0.join(name), "# x\n").unwrap();
        }
        std::fs::write(lib.0.join(".云端.markdown.icloud"), "").unwrap();
        let list = s.list();
        let mut titles: Vec<_> = list.iter().filter(|e| e.meta.folder.is_none()).map(|e| (e.title.as_str(), e.meta.markdown)).collect();
        titles.sort();
        assert_eq!(titles, [("云端", true), ("大写", true), ("短", true), ("长", true)]);
        let long = list.iter().find(|e| e.title == "长").unwrap().id.clone();
        assert_eq!(folders_of(&list, &long), ["夹"]);
        s.rename(&long, "更长").unwrap();
        assert!(lib.0.join("夹/更长.markdown").is_file() && !lib.0.join("夹/长.markdown").exists());
        let upper = list.iter().find(|e| e.title == "大写").unwrap().id.clone();
        s.rename(&upper, "小写").unwrap();
        let names: Vec<String> = std::fs::read_dir(&lib.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().any(|n| n == "小写.MD"), "{names:?}");
    }

    #[test]
    fn folders_go_to_the_trash_whole() {
        let lib = Lib::new("trash-folder");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        let g = s.create_folder("里", Some(&f)).unwrap();
        let a = s.create_from(&doc("甲")).unwrap();
        s.set_parent(&a, Some(&g)).unwrap();
        crate::vfs::write(lib.0.join("夹/里/附件.pdf"), b"pdf").unwrap();
        let journal = s.track_file_changes();
        s.delete(&f, None).unwrap();
        s.delete(&g, Some(&f)).unwrap();
        s.delete(&a, Some(&f)).unwrap();
        let changes = journal.take();
        assert_eq!(changes.len(), 3);
        assert!(!lib.0.join("夹").fs_exists());
        assert!(s.list().is_empty());
        assert_eq!(s.list_trash().len(), 1);
        s.restore(&f).unwrap();
        assert!(s.abs("夹/里/甲.xml").fs_is_file() && s.abs("夹/里/附件.pdf").fs_is_file());
        let list = s.list();
        assert_eq!(folders_of(&list, &a), ["夹", "里"]);
        s.delete(&f, None).unwrap();
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.abs("夹/里/甲.xml").fs_is_file() && s.abs("夹/里/附件.pdf").fs_is_file());
        assert_eq!(s.list().len(), 3);
    }

    #[test]
    fn the_old_layout_keeps_working_until_the_move() {
        let lib = Lib::new("flat");
        let mut old = Old::new(&lib, 2);
        let f = old.folder("夹", None);
        let a = old.doc("甲", Meta { parent: Some(f.clone()), ..Default::default() });
        old.write();
        let mut s = lib.open();
        assert!(s.flat);
        let b = s.create_from(&linking("乙", &[(&a, "甲")])).unwrap();
        assert!(lib.0.join("docs").join(format!("{b}.xml")).fs_is_file());
        assert!(crate::vfs::read_to_string(lib.0.join("docs").join(format!("{b}.xml"))).unwrap().contains(&format!("doc-id=\"{a}\"")));
        let g = s.create_folder("新夹", None).unwrap();
        s.set_parent(&b, Some(&g)).unwrap();
        s.rename(&g, "改名夹").unwrap();
        let md = s.create_markdown(&doc("记"), "").unwrap();
        assert!(lib.0.join("docs").join(format!("{md}.md")).fs_is_file());
        s.delete(&a, None).unwrap();
        assert!(lib.0.join("trash").join(format!("{a}.xml")).fs_is_file());
        s.restore(&a).unwrap();
        s.set_pinned(&a, true).unwrap();
        s.touch(&a);
        s.flush_view_state().unwrap();
        let mut st = s.settings();
        st.window_size = Some([1., 2.]);
        s.save_settings(&st).unwrap();
        let list = s.list();
        assert_eq!(list.len(), 5);
        assert_eq!(folders_of(&list, &b), ["改名夹"]);
        assert!(!lib.0.join(".ohmynote").fs_exists() && !lib.0.join("改名夹").fs_exists(), "nothing of the new layout yet");
        let index: HashMap<String, Meta> = serde_json::from_slice(&crate::vfs::read(lib.0.join("index.json")).unwrap()).unwrap();
        assert!(index[&a].pinned && index[&a].opened > 0 && index[&md].markdown);
        assert_eq!(serde_json::from_slice::<FormatMarker>(&crate::vfs::read(lib.0.join("format.json")).unwrap()).unwrap().format, 3);
        drop(s);
        let report = Store::migrate(&lib.0).unwrap();
        assert_eq!((report.docs, report.folders), (3, 2));
        let mut s = lib.open();
        assert!(!s.flat);
        let list = s.list();
        assert_eq!(folders_of(&list, &b), ["改名夹"]);
        assert!(s.abs("改名夹/乙.xml").fs_is_file() && s.abs("夹/甲.xml").fs_is_file() && s.abs("记.md").fs_is_file());
        assert!(crate::vfs::read_to_string(s.abs("改名夹/乙.xml")).unwrap().contains("href=\"../夹/甲.xml\""));
        assert!(list.iter().find(|e| e.id == a).unwrap().meta.pinned);
        assert_eq!(s.settings().window_size, Some([1., 2.]));
    }

    #[test]
    fn absolute_asset_paths_survive_the_move() {
        use crate::model::{Block, BlockKind, FileBlock, FileView, RichText};
        let lib = Lib::new("absolute-assets");
        let mut old = Old::new(&lib, 3);
        let abs = |rel: &str| lib.0.join(rel).to_string_lossy().into_owned();
        let image = |src: String| Block::new(BlockKind::Image { src_kind: "src".into(), src, width: None, height: None, caption: None, crop: None, share: None }, RichText::default());
        let moved = crate::vfs::temp_dir().join("elsewhere/Oh My Notes/assets/p.png").to_string_lossy().into_owned();
        let d = Document { title: RichText::plain("图"), blocks: vec![
            image(abs("assets/p.png")),
            Block::new(BlockKind::File(FileBlock { src_kind: "path".into(), src: abs("assets/files/1234/报告.pdf"), name: "报告.pdf".into(), view: FileView::Card }), RichText::default()),
            image(moved.clone()),
            image(abs("assets/gone.png")),
            image(crate::vfs::temp_dir().join("elsewhere/Oh My Notes/assets/x/../../secret.png").to_string_lossy().into_owned()),
        ], ..Default::default() };
        let id = old.put(&d, Meta::default());
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets/files/1234")).unwrap();
        crate::vfs::write(lib.0.join("assets/p.png"), b"png").unwrap();
        crate::vfs::write(lib.0.join("assets/files/1234/报告.pdf"), b"pdf").unwrap();
        crate::vfs::write(lib.0.join("secret.png"), b"s").unwrap();
        let s = lib.migrated();
        assert!(!lib.0.join("assets").fs_exists());
        crate::vfs::create_dir_all(lib.0.join(".assets/x")).unwrap();
        let srcs = s.load(&id).unwrap().asset_sources();
        let found: Vec<Option<PathBuf>> = srcs.iter().map(|src| image_path_in(&lib.0, src).filter(|p| p.fs_is_file())).collect();
        assert_eq!(found, [Some(lib.0.join(".assets/p.png")), Some(lib.0.join(".assets/files/1234/报告.pdf")), Some(lib.0.join(".assets/p.png")), None, None]);
        assert!(export_path_in(&lib.0, &srcs[0]).is_some() && export_path_in(&lib.0, &srcs[1]).is_some());
        assert!(export_path_in(&lib.0, &srcs[3]).is_none() && export_path_in(&lib.0, &srcs[4]).is_none());
        crate::vfs::write(lib.0.join("here.png"), b"h").unwrap();
        assert_eq!(image_path_in(&lib.0, &abs("here.png")), Some(lib.0.join("here.png")));
    }

    #[test]
    fn going_back_to_the_old_layout() {
        let lib = Lib::new("restore-backup");
        let mut old = Old::new(&lib, 3);
        let f = old.folder("夹", None);
        let a = old.doc("甲", Meta { parent: Some(f.clone()), ..Default::default() });
        old.write();
        crate::vfs::create_dir_all(lib.0.join("assets")).unwrap();
        crate::vfs::write(lib.0.join("assets/p.png"), b"p").unwrap();
        crate::vfs::write(lib.0.join("preferences.json"), b"{\"old\":1}").unwrap();
        let original = crate::vfs::read(lib.0.join("docs").join(format!("{a}.xml"))).unwrap();
        let mut s = lib.migrated();
        std::thread::sleep(std::time::Duration::from_millis(50));
        s.save(&a, &doc("甲改")).unwrap();
        s.create_from(&doc("新的")).unwrap();
        crate::vfs::write(lib.0.join(".ohmynote/preferences.json"), b"{\"new\":1}").unwrap();
        drop(s);
        let info = lib.0.join(".ohmynote").join(migrate::BACKUP).with_extension("json");
        for _ in 0..5 { Store::prune_backups(&lib.0); }
        assert!(Store::backup_dir(&lib.0).is_some());
        let report = Store::restore_backup(&lib.0).unwrap();
        assert_eq!(report.changed, 2);
        assert!(report.kept.join("夹/甲改.xml").fs_is_file() && report.kept.join("新的.xml").fs_is_file());
        assert_eq!(crate::vfs::read(lib.0.join("docs").join(format!("{a}.xml"))).unwrap(), original);
        assert!(lib.0.join("assets/p.png").fs_is_file() && !lib.0.join(".assets").fs_exists());
        assert_eq!(crate::vfs::read(lib.0.join("preferences.json")).unwrap(), b"{\"new\":1}");
        assert!(!lib.0.join("夹").fs_exists() && !lib.0.join(".ohmynote/format.json").fs_exists());
        assert_eq!(Store::migration_state(&lib.0), MigrationState::NeedsConsent(ConsentReason::Restored));
        let mut s = lib.open();
        assert!(s.flat);
        assert_eq!(s.load(&a).unwrap().title.text, "甲");
        assert_eq!(s.list().len(), 2);
        drop(s);
        let report = Store::migrate(&lib.0).unwrap();
        assert_eq!(report.docs, 1);
        assert_eq!(Store::migration_state(&lib.0), MigrationState::NotNeeded);
        crate::vfs::write(&info, b"{\"created\": 1, \"launches\": 0}").unwrap();
        for _ in 0..3 { Store::prune_backups(&lib.0); }
        assert!(Store::backup_dir(&lib.0).is_some());
        Store::prune_backups(&lib.0);
        assert!(Store::backup_dir(&lib.0).is_none() && !info.fs_exists());
    }

    #[test]
    fn synced_folders_are_recognised() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(sync_of(&home.join("Library/Mobile Documents/com~apple~CloudDocs/Oh My Notes")), SyncService::ICloud);
        assert_eq!(sync_of(&home.join("Library/CloudStorage/OneDrive-Personal/Oh My Notes")), SyncService::Provider("OneDrive".into()));
        assert_eq!(sync_of(&crate::vfs::temp_dir().join("x")), SyncService::Local);
        assert_eq!(sync_drive(&home.join("Library/Mobile Documents/com~apple~CloudDocs/Oh My Notes")).as_deref(), Some("icloud"));
        assert_eq!(sync_drive(&home.join("Library/CloudStorage/OneDrive-Personal/Oh My Notes")).as_deref(), Some("onedrive"));
        assert_eq!(sync_drive(&home.join("Library/CloudStorage/GoogleDrive-me@example.com/我的云端硬盘/笔记")).as_deref(), Some("google"));
        assert_eq!(sync_drive(&home.join("Dropbox/笔记")).as_deref(), Some("dropbox"));
        assert_eq!(sync_drive(&home.join("Nutstore Files/我的坚果云/笔记")).as_deref(), Some("nutstore"));
        assert_eq!(sync_drive(&crate::vfs::temp_dir().join("x")), None);
        let lib = Lib::new("conflict");
        let mut old = Old::new(&lib, 3);
        old.doc("甲", Meta::default());
        old.write();
        crate::vfs::write(lib.0.join("index 2.json"), b"{}").unwrap();
        assert!(matches!(Store::migration_state(&lib.0), MigrationState::NeedsConsent(ConsentReason::OtherDevice(_))));
    }

    #[test]
    fn batches_write_the_index_once() {
        for flat in [false, true] {
            let lib = Lib::new("batch");
            if flat { Old::new(&lib, 3).write(); }
            let mut s = lib.open();
            assert_eq!(s.flat, flat);
            let index = || if flat { crate::vfs::read_to_string(lib.0.join("index.json")).unwrap_or_default() } else { lib.meta_text() };
            let journal = s.track_file_changes();
            let (f, ids) = s.batch(|s| {
                let f = s.create_folder("导入", None).unwrap();
                let g = s.create_folder("子", Some(&f)).unwrap();
                let mut ids = vec![];
                for i in 0..5 { ids.push(s.create_markdown_in(&doc(&format!("笔记 {i}")), "", Some(&f)).unwrap()); }
                ids.push(s.create_from_in(&doc("深处"), Some(&g)).unwrap());
                assert!(s.create_from_in(&doc("无处"), Some("不存在")).is_err());
                assert!(!index().contains(&ids[0]));
                assert_eq!(s.batch(|s| s.create_markdown_in(&doc("嵌套"), "", Some(&f)).unwrap()).map(|_| ()).ok(), Some(()));
                (f, ids)
            }).unwrap();
            assert!(index().contains(&ids[0]));
            if !flat {
                assert!(lib.0.join("导入/笔记 4.md").fs_is_file() && lib.0.join("导入/子/深处.xml").fs_is_file());
            }
            assert_eq!(journal.take().iter().filter(|d| d.before.is_none()).count(), 9);
            let mut again = lib.open();
            let list = again.list();
            assert_eq!(list.len(), 9);
            let kids: Vec<&Entry> = { let mut k: Vec<&Entry> = list.iter().filter(|e| e.meta.parent.as_deref() == Some(f.as_str()) && e.meta.folder.is_none()).collect(); k.sort_by_key(|e| e.meta.order); k };
            let titles: Vec<&str> = kids.iter().map(|e| e.title.as_str()).collect();
            assert_eq!(titles, ["笔记 0", "笔记 1", "笔记 2", "笔记 3", "笔记 4", "嵌套"]);
            assert_eq!(folders_of(&list, &ids[5]), ["导入", "子"]);
        }
    }

    #[test]
    fn an_unfinished_batch_leaves_a_consistent_library() {
        for flat in [false, true] {
            let lib = Lib::new("batch-cut");
            if flat { Old::new(&lib, 3).write(); }
            let mut s = lib.open();
            let kept = s.create_from(&doc("原有")).unwrap();
            let f = s.create_folder("夹", None).unwrap();
            s.begin_batch().unwrap();
            for i in 0..3 { s.create_from_in(&doc(&format!("新 {i}")), Some(&f)).unwrap(); }
            s.delete(&kept, None).unwrap();
            drop(s);
            let mut again = lib.open();
            let list = again.list();
            for e in &list {
                if e.meta.folder.is_none() { assert!(again.path(&e.id).fs_is_file(), "{} has no file", e.title); }
            }
            let mut titles: Vec<&str> = list.iter().filter(|e| e.meta.folder.is_none()).map(|e| e.title.as_str()).collect();
            titles.sort();
            assert_eq!(titles, ["新 0", "新 1", "新 2"]);
            assert_eq!(again.list_trash().len(), 1);
        }
    }

    #[test]
    fn a_folder_deleted_in_a_batch_comes_back_whole() {
        for flat in [false, true] {
            let lib = Lib::new("batch-trash");
            if flat { Old::new(&lib, 3).write(); }
            let mut s = lib.open();
            let f = s.create_folder("夹", None).unwrap();
            let ids = s.batch(|s| (0..20).map(|i| s.create_from_in(&doc(&format!("文 {i}")), Some(&f)).unwrap()).collect::<Vec<_>>()).unwrap();
            let journal = s.track_file_changes();
            s.batch(|s| {
                s.delete(&f, None).unwrap();
                for id in &ids { s.delete(id, Some(&f)).unwrap(); }
            }).unwrap();
            assert_eq!(journal.take().len(), 21);
            let mut again = lib.open();
            assert!(again.list().is_empty());
            assert_eq!(again.list_trash().len(), 1);
            again.restore(&f).unwrap();
            let list = again.list();
            assert_eq!(list.len(), 21);
            assert!(ids.iter().all(|id| folders_of(&list, id) == ["夹"]));
        }
    }

    #[test]
    #[ignore]
    fn import_speed() {
        let notes = |s: &mut Store, f: &str, batch: bool| {
            let t = web_time::Instant::now();
            let run = |s: &mut Store| for i in 0..120 {
                let mut d = doc(&format!("笔记 {i}"));
                d.blocks.push(crate::model::Block::text("正文"));
                if batch { s.create_markdown_in(&d, "", Some(f)).unwrap(); }
                else { let id = s.create_markdown(&d, "").unwrap(); s.set_parent(&id, Some(f)).unwrap(); }
            };
            if batch { s.batch(run).unwrap(); } else { run(s); }
            t.elapsed()
        };
        for flat in [false, true] {
            let lib = Lib::new("import-speed");
            if flat { Old::new(&lib, 3).write(); }
            let mut s = lib.open();
            assert_eq!(s.flat, flat);
            let a = s.create_folder("逐篇", None).unwrap();
            let b = s.create_folder("批量", None).unwrap();
            let slow = notes(&mut s, &a, false);
            let fast = notes(&mut s, &b, true);
            let t = web_time::Instant::now();
            s.batch(|s| s.delete(&b, None)).unwrap().unwrap();
            eprintln!("flat {flat}: one by one {slow:?}, batch {fast:?}, delete {:?}", t.elapsed());
        }
        let src = Lib::new("import-src");
        crate::vfs::create_dir_all(src.0.join("子")).unwrap();
        for i in 0..120 {
            let body = format!("---\ntags: [a]\n---\n# 笔记 {i}\n\n{}\n\n- 一\n- 二\n\n```rust\nfn main() {{}}\n```\n", "一段正文，带 **加粗** 和 [链接](https://example.com)。".repeat(20));
            crate::vfs::write(src.0.join(if i % 3 == 0 { format!("子/笔记 {i}.md") } else { format!("笔记 {i}.md") }), body).unwrap();
        }
        let lib = Lib::new("import-real");
        let mut s = lib.open();
        let t = web_time::Instant::now();
        s.batch(|s| {
            let top = s.create_folder("导入", None).unwrap();
            let sub = s.create_folder("子", Some(&top)).unwrap();
            for (dir, parent) in [(src.0.to_path_buf(), &top), (src.0.join("子"), &sub)] {
                for e in crate::vfs::read_dir(dir).unwrap().flatten().filter(|e| e.path().fs_is_file()) {
                    let p = e.path();
                    let text = String::from_utf8_lossy(&read_bounded(&p, 1 << 24).unwrap()).into_owned();
                    let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
                    let d = crate::markdown::parse_file(&text, &stem, p.parent());
                    s.create_markdown_in(&d, crate::markdown::front_matter(&text).0, Some(parent)).unwrap();
                }
            }
        }).unwrap();
        let n = s.list().len();
        eprintln!("导入文件夹 ({n} entries, list included): {:?}", t.elapsed());
    }

    fn asset(lib: &Lib, name: &str) -> PathBuf {
        let dir = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(&dir).unwrap();
        crate::vfs::write(dir.join(name), b"png").unwrap();
        dir.join(name)
    }

    fn removed(gone: &Path) -> PathBuf {
        let (y, m, d, ..) = crate::time::civil(now());
        gone.join(format!("{y:04}-{m:02}-{d:02}"))
    }

    fn page_at(lib: &Lib, rel: &str, body: &str) {
        let p = lib.0.join(rel);
        crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::vfs::write(&p, body).unwrap();
    }

    fn spare_assets(lib: &Lib, live: Vec<String>) -> Vec<String> {
        Store::unused_assets_at(lib.0.to_path_buf(), live, vec![]).unwrap().into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn unused_assets_match_names_the_way_they_are_written() {
        let lib = Lib::new("sweep-names");
        asset(&lib, "1a2b-Screen Shot 2026-11-17 at 10.00.png");
        asset(&lib, "a&b.png");
        asset(&lib, "spare.png");
        page_at(&lib, "note.md", "![](/Users/x/Oh My Notes/.assets/1a2b-Screen%20Shot%202026-11-17%20at%2010.00.png)");
        page_at(&lib, "sub/deep.md", "![](../.assets/a&amp;b.png)");
        asset(&lib, "c d.png");
        asset(&lib, "e_f.png");
        page_at(&lib, "gbk.md", "[百度](https://www.baidu.com/s?wd=%C4%E3)\n\n![](.assets/c%20d.png) ![](.assets/e\\_f.png)");
        assert_eq!(Store::unused_assets_at(lib.0.to_path_buf(), vec![], vec![]).unwrap(), vec![("spare.png".to_string(), 3)]);
    }

    #[test]
    fn unused_assets_read_the_trash_the_history_and_the_backups() {
        let lib = Lib::new("sweep-keep");
        for name in ["trashed.png", "old.png", "backup.png"] { asset(&lib, name); }
        page_at(&lib, ".ohmynote/trash/9f2.xml", "<image src=\"/x/.assets/trashed.png\"/>");
        page_at(&lib, ".ohmynote/history/9f2/1.xml", "<image src=\"/x/.assets/old.png\"/>");
        page_at(&lib, "note.md", "no pictures now");
        page_at(&lib, "note.md.bak", "![](./.assets/backup.png)");
        assert!(spare_assets(&lib, vec![]).is_empty());
    }

    #[test]
    fn unused_assets_keep_what_an_open_editor_holds() {
        let lib = Lib::new("sweep-live");
        asset(&lib, "unsaved.png");
        asset(&lib, "undone.png");
        let live = vec![".assets/unsaved.png".to_string(), "/Users/x/Oh My Notes/.assets/undone.png".to_string()];
        assert!(spare_assets(&lib, live).is_empty());
    }

    #[test]
    fn removing_unused_assets_sets_them_aside_in_the_library() {
        let lib = Lib::new("sweep-move");
        asset(&lib, "spare.png");
        let names = vec!["../outside.png".to_string(), "spare.png".to_string()];
        assert_eq!(Store::remove_unused_assets(&lib.0, &names), 1);
        let from = Store::assets_in(&lib.0);
        assert!(!from.join("spare.png").fs_is_file());
        let day = removed(&lib.0.join(".ohmynote").join("removed-assets"));
        assert!(day.join("spare.png").fs_is_file());
        asset(&lib, "spare.png");
        assert_eq!(Store::remove_unused_assets(&lib.0, &["spare.png".to_string()]), 1);
        assert!(day.join("spare 2.png").fs_is_file());
    }

    #[test]
    fn unused_assets_reach_the_attachments() {
        let lib = Lib::new("sweep-files");
        for (id, name) in [("718c66fd", "工作交接清单.pdf"), ("a1", "kept by xml.pdf"), ("b2", "kept by md.pdf"), ("c3", "kept by history.pdf"), ("d4", "open.pdf")] {
            crate::vfs::create_dir_all(Store::assets_in(&lib.0).join("files").join(id)).unwrap();
            asset(&lib, &format!("files/{id}/{name}"));
        }
        page_at(&lib, "note.xml", "<title>N</title>\n<file src=\"D:\\App File\\omn\\.assets\\files\\a1\\kept by xml.pdf\" name=\"kept by xml.pdf\"/>");
        page_at(&lib, "sub/n.md", "[kept](../.assets/files/b2/kept%20by%20md.pdf)");
        page_at(&lib, ".ohmynote/history/x/1.xml", "<file src=\".assets/files/c3/kept by history.pdf\"/>");
        let live = vec!["/x/.assets/files/d4/open.pdf".to_string()];
        assert_eq!(spare_assets(&lib, live), ["files/718c66fd/工作交接清单.pdf"]);
        assert_eq!(Store::remove_unused_assets(&lib.0, &["files/718c66fd/工作交接清单.pdf".into(), "files/../x.pdf".into(), "files/a1/../../x".into()]), 1);
        let files = Store::assets_in(&lib.0).join("files");
        assert!(!files.join("718c66fd").fs_exists() && files.join("a1/kept by xml.pdf").fs_is_file());
        assert!(removed(&lib.0.join(".ohmynote/removed-assets")).join("files/718c66fd/工作交接清单.pdf").fs_is_file());
    }

    #[test]
    fn unused_assets_read_every_table() {
        let lib = Lib::new("sweep-tables");
        for name in ["in-file.png", "in-embedded.png", "in-version.png", "spare.png", "t.sqlite-journal"] { asset(&lib, name); }
        let base = |name: &str| {
            use crate::table::*;
            let mut b = Base::blank_named(0, "T", "文本");
            let id = b.new_id();
            let t = &mut b.tables[0];
            t.fields.push(Field { id, name: "附件".into(), ty: FieldType::Attachment, opts: FieldOpts::default(), desc: String::new() });
            t.records[0].cells.insert(id, Value::Files(vec![Attachment { path: format!(".assets/{name}"), name: name.into() }]));
            b
        };
        crate::table::sqlite::create(&lib.0.join("表.sqlite"), &base("in-file.png")).unwrap();
        crate::table::sqlite::create(&Store::assets_in(&lib.0).join("t.sqlite"), &base("in-embedded.png")).unwrap();
        page_at(&lib, "page.xml", "<title>P</title>\n<table src=\".assets/t.sqlite\"/>");
        crate::vfs::create_dir_all(lib.0.join(".ohmynote/history/x")).unwrap();
        crate::table::sqlite::create(&lib.0.join(".ohmynote/history/x/1700000000000-0000abcd.sqlite"), &base("in-version.png")).unwrap();
        assert_eq!(spare_assets(&lib, vec![]), ["spare.png"]);
    }

    #[test]
    fn unused_assets_refuse_what_they_cannot_see() {
        let lib = Lib::new("sweep-blind");
        asset(&lib, "a.png");
        page_at(&lib, "note.md", "nothing");
        crate::vfs::create_dir_all(lib.0.join(".ohmynote/trash")).unwrap();
        crate::vfs::write(lib.0.join(".ohmynote/trash/.DS_Store"), [0u8, 159, 146, 150, 0xff]).unwrap();
        assert_eq!(spare_assets(&lib, vec![]), ["a.png"]);
        page_at(&lib, "sub/.cloud.md.icloud", "bplist00");
        assert!(Store::unused_assets_at(lib.0.to_path_buf(), vec![], vec![]).is_err());
    }

    #[test]
    fn unused_assets_read_the_files_opened_outside() {
        let lib = Lib::new("sweep-outside");
        for name in ["file.png", "folder.png", "spare.png"] { asset(&lib, name); }
        let out = Lib::new("sweep-outside-files");
        page_at(&out, "single.md", "![](/x/.assets/file.png)");
        page_at(&out, "dir/deep/n.md", "![](/x/.assets/folder.png)");
        let outside = vec![out.0.join("single.md"), out.0.join("dir"), out.0.join("deleted.md")];
        assert_eq!(Store::unused_assets_at(lib.0.to_path_buf(), vec![], outside).unwrap(), vec![("spare.png".to_string(), 3)]);
        assert!(Store::unused_assets_at(lib.0.to_path_buf(), vec![], vec![out.0.join("unplugged/n.md")]).is_err());
    }

    #[test]
    fn removed_assets_are_cleared_by_the_day_they_were_removed() {
        let lib = Lib::new("sweep-days");
        let gone = lib.0.join(".ohmynote/removed-assets");
        page_at(&lib, ".ohmynote/removed-assets/2001-02-03/old.png", "png");
        page_at(&lib, ".ohmynote/removed-assets/notes.txt", "kept");
        asset(&lib, "spare.png");
        assert_eq!(Store::remove_unused_assets(&lib.0, &["spare.png".to_string()]), 1);
        assert!(!gone.join("2001-02-03").fs_exists() && gone.join("notes.txt").fs_is_file());
        assert!(removed(&gone).join("spare.png").fs_is_file());
    }

    #[test]
    fn a_library_without_an_asset_folder_has_nothing_to_sweep() {
        let lib = Lib::new("sweep-none");
        page_at(&lib, "note.md", "no pictures here");
        assert!(spare_assets(&lib, vec![]).is_empty());
    }

    #[test]
    fn cloud_only_documents_are_listed_unread() {
        let lib = Lib::new("dataless");
        let mut s = lib.open();
        s.create_from(&doc("本地")).unwrap();
        let _ = s.list();
        let file = lib.0.join("云端笔记.xml");
        crate::vfs::write(&file, docxml::serialize(&doc("标题在文件里"))).unwrap();
        crate::vfs::set_dataless(&file, true);
        let mut s = lib.open();
        let _ = s.list();
        DOC_READS.with(|n| n.set(0));
        let list = s.list();
        assert_eq!(DOC_READS.with(|n| n.get()), 0, "云端笔记 must not be read");
        let cloud = list.iter().find(|e| e.title == "云端笔记").expect("listed by its file name");
        assert!(cloud.body.is_empty());
        assert_eq!(s.cloud_only(&cloud.id), Some(file.clone()));
        assert_eq!(s.load(&cloud.id).unwrap_err().to_string(), NOT_DOWNLOADED);
        crate::vfs::set_dataless(&file, false);
        assert_eq!(s.cloud_only(&cloud.id), None);
        let list = s.list();
        assert!(list.iter().any(|e| e.title == "标题在文件里"));
        assert_eq!(s.load(&cloud.id).unwrap().title.text, "标题在文件里");
    }

    #[test]
    fn cloud_only_library_files_are_held_not_replaced() {
        let lib = Lib::new("dataless-meta");
        let mut s = lib.open();
        let id = s.create_from(&doc("一")).unwrap();
        s.set_pinned(&id, true).unwrap();
        let other = meta::dir(&lib.0).join("other-device.json");
        crate::vfs::write(&other, b"{}").unwrap();
        let trash = lib.0.join(INTERNAL).join("trash").join("index.json");
        crate::vfs::create_dir_all(trash.parent().unwrap()).unwrap();
        crate::vfs::write(&trash, b"{}").unwrap();
        let own = meta::dir(&lib.0).join(device().id);
        let mine: Vec<PathBuf> = crate::vfs::read_dir(&own).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        let (before, marker) = (mine.iter().map(|p| crate::vfs::read(p).unwrap()).collect::<Vec<_>>(), lib.0.join(INTERNAL).join("format.json"));
        let format = crate::vfs::read(&marker).unwrap();
        for f in mine.iter().chain([&other, &trash, &marker]) { crate::vfs::set_dataless(f, true); }
        let mut s = lib.open();
        for what in ["文档索引", "other-device.json", "回收站索引", "format.json"] {
            assert!(s.warnings.iter().any(|w| w == &not_downloaded(what)), "{what}: {:?}", s.warnings);
        }
        assert!(s.warnings.iter().all(|w| !w.contains("备份") && !w.contains("损坏")), "{:?}", s.warnings);
        assert_eq!(Store::format_at(&lib.0), 5);
        let _ = s.list();
        assert!(s.create_from(&doc("二")).is_err());
        assert_eq!(mine.iter().map(|p| crate::vfs::read(p).unwrap()).collect::<Vec<_>>(), before);
        assert_eq!(crate::vfs::read(&marker).unwrap(), format);
        let names: Vec<String> = crate::vfs::read_dir(meta::dir(&lib.0)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.contains(".corrupt-")), "{names:?}");
    }

    #[test]
    fn own_device_file_in_cloud_does_not_stop_writes() {
        let lib = Lib::new("dataless-device");
        let mut s = lib.open();
        let id = s.create_from(&doc("一")).unwrap();
        let device = meta::dir(&lib.0).join(device().id).join("device.json");
        let before = crate::vfs::read(&device).unwrap();
        crate::vfs::set_dataless(&device, true);
        let mut s = lib.open();
        let two = s.create_from(&doc("二")).unwrap();
        s.set_pinned(&id, true).unwrap();
        s.rename(&two, "三").unwrap();
        assert_eq!(crate::vfs::read(&device).unwrap(), before);
        let list = s.list();
        assert!(list.iter().any(|e| e.id == id && e.meta.pinned) && list.iter().any(|e| e.id == two && e.title == "三"));
    }

    #[test]
    fn own_shards_in_cloud_are_fetched_before_writing() {
        for placeholder in [false, true] {
            let lib = Lib::new(if placeholder { "icloud-shards" } else { "dataless-shards" });
            let mut s = lib.open();
            let id = s.create_from(&doc("一")).unwrap();
            s.set_pinned(&id, true).unwrap();
            let own = meta::dir(&lib.0).join(device().id);
            let mine: Vec<PathBuf> = crate::vfs::read_dir(&own).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
            let away = |on: bool| for p in &mine {
                if placeholder { if on { crate::vfs::rename(p, layout::placeholder(p).unwrap()).unwrap(); } else if let Some(ph) = layout::placeholder(p).filter(|ph| ph.fs_exists()) { crate::vfs::rename(ph, p).unwrap(); } }
                else { crate::vfs::set_dataless(p, on); }
            };
            away(true);
            let mut s = lib.open();
            assert!(s.rename(&id, "改").is_err(), "{placeholder}");
            assert!(mine.iter().all(|p| in_cloud(p)), "{placeholder}");
            away(false);
            let mut s = lib.open();
            away(true);
            for p in &mine { arrives_when_asked(p); }
            let two = s.create_from(&doc("二")).unwrap();
            s.rename(&id, "改").unwrap();
            assert!(mine.iter().all(|p| !in_cloud(p)), "{placeholder}");
            let list = lib.open().list();
            assert!(list.iter().any(|e| e.id == id && e.meta.pinned && e.title == "改"), "{placeholder}");
            assert!(list.iter().any(|e| e.id == two), "{placeholder}");
        }
    }

    #[test]
    fn cloud_only_trash_is_listed_unread() {
        let lib = Lib::new("dataless-trash");
        let mut s = lib.open();
        let id = s.create_from(&doc("要删")).unwrap();
        s.delete(&id, None).unwrap();
        crate::vfs::set_dataless(&s.trash_path(&id), true);
        let t = s.list_trash();
        assert_eq!(t.len(), 1);
        crate::vfs::write(s.trash_path(&id), b"not even xml").unwrap();
        assert_eq!(s.list_trash()[0].id, id);
    }

    fn image_path_v0_1_14(root: &Path, src: &str) -> Option<PathBuf> {
        let p = PathBuf::from(src.strip_prefix("file://").unwrap_or(src));
        if p.fs_is_absolute() { return Some(p) }
        (!src.is_empty() && !src.contains(':') && src.contains('/')).then(|| root.join(p))
    }

    #[test]
    fn sources_are_written_relative_to_the_library() {
        let lib = Lib::new("portable");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(crate::paths::resolve("files/u", &assets)).unwrap();
        for f in ["p.png", "c.png", "files/u/说明.pdf"] { crate::vfs::write(crate::paths::resolve(f, &assets), b"x").unwrap(); }
        let outside = crate::vfs::temp_dir().join(format!("qmd-outside-{}.png", uuid::Uuid::new_v4()));
        crate::vfs::write(&outside, b"x").unwrap();
        let abs = |p: &Path| crate::docxml::esc_attr(&p.to_string_lossy());
        let page = |c: &str, p: &str, o: &str, f: &str| format!("<title cover=\"{c}\">页</title>\n<img src=\"{p}\"/>\n<img src=\"{o}\"/>\n<img src=\"https://example.com/b.png\"/>\n<p>附件：<source path=\"{f}\" name=\"说明.pdf\"/></p>\n<figure view-type=\"Preview\"><source path=\"{f}\" name=\"说明.pdf\"/></figure>\n");
        let doc = docxml::parse(&page(&abs(&assets.join("c.png")), &abs(&assets.join("p.png")), &abs(&outside), &abs(&crate::paths::resolve("files/u/说明.pdf", &assets)))).unwrap();
        let id = s.create_from(&doc).unwrap();
        let written = crate::vfs::read_to_string(s.path(&id)).unwrap();
        let canonical = |x: String| docxml::serialize(&docxml::parse(&x).unwrap());
        let want = canonical(page(".assets/c.png", ".assets/p.png", &abs(&outside), ".assets/files/u/说明.pdf"));
        assert_eq!(written, want);
        let back = s.load_for_edit(&id, false).unwrap();
        assert_eq!(docxml::serialize(&back), docxml::serialize(&doc));
        s.save(&id, &back).unwrap();
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), want);
        for src in [".assets/c.png", ".assets/p.png", ".assets/files/u/说明.pdf"] {
            assert!(image_path_v0_1_14(&lib.0, src).is_some_and(|p| p.fs_is_file()), "{src}");
        }
        let _ = crate::vfs::remove_file(&outside);
    }

    #[test]
    fn absolute_sources_from_elsewhere_become_relative() {
        let lib = Lib::new("portable-old");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(crate::paths::resolve("files/u", &assets)).unwrap();
        for f in ["p.png", "c.png", "files/u/说明.pdf"] { crate::vfs::write(crate::paths::resolve(f, &assets), b"x").unwrap(); }
        let id = s.create_from(&doc("页")).unwrap();
        let moved = crate::vfs::temp_dir().join("qmd-library-was-here").join(".assets").join("files").join("u").join("说明.pdf");
        let page = |c: &str, p: &str, f: &str, gone: &str| format!("<title cover=\"{c}\">页</title>\n<img src=\"{p}\"/>\n<img src=\"{gone}\"/>\n<p>附件：<source path=\"{f}\" name=\"说明.pdf\"/></p>\n");
        let gone = "C:\\Users\\me\\Pictures\\别处.png";
        let old = page("C:\\Users\\me\\Documents\\Oh My Notes\\.assets\\c.png", "/Users/me/Documents/Oh My Notes/.assets/p.png", &crate::docxml::esc_attr(&moved.to_string_lossy()), gone);
        crate::vfs::write(s.path(&id), &old).unwrap();
        let here = s.load_for_edit(&id, false).unwrap();
        let shown: Vec<String> = here.cover.iter().map(|c| c.src.clone()).chain(here.asset_sources()).collect();
        let found = |f: &str| crate::paths::resolve(f, &assets).to_string_lossy().into_owned();
        assert_eq!(shown, [found("c.png"), found("p.png"), gone.to_string(), found("files/u/说明.pdf")]);
        for w in ["C:\\Users\\me\\Documents\\Oh My Notes\\.assets\\p.png", "/Users/me/Documents/Oh My Notes/.assets/p.png", ".assets\\p.png", ".assets/p.png"] {
            assert_eq!(image_path_in(&lib.0, w), Some(assets.join("p.png")), "{w}");
        }
        assert!(image_path_in(&lib.0, gone).is_none_or(|p| !p.fs_is_file()));
        s.save(&id, &here).unwrap();
        let want = docxml::serialize(&docxml::parse(&page(".assets/c.png", ".assets/p.png", ".assets/files/u/说明.pdf", &crate::docxml::esc_attr(gone))).unwrap());
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), want);
    }

    #[test]
    fn a_markdown_notes_old_absolute_pictures_become_relative() {
        let lib = Lib::new("md-absolute");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(&assets).unwrap();
        for f in ["a.png", "b.png", "c.png"] { crate::vfs::write(assets.join(f), b"x").unwrap(); }
        crate::vfs::create_dir_all(lib.0.join("工作")).unwrap();
        let here = assets.join("c.png").to_string_lossy().replace(' ', "%20");
        crate::vfs::write(lib.0.join("工作/旧.md"), format!("![](D:\\App%20File\\mynote\\.assets\\a.png)\n\n![](D:\\AppData\\mynote\\.assets/b.png)\n\n![]({here})\n")).unwrap();
        let id = s.list().into_iter().find(|e| e.meta.rel == "工作/旧.md").unwrap().id;
        let doc = s.load_for_edit(&id, false).unwrap();
        let shown: Vec<PathBuf> = doc.asset_sources().into_iter().map(PathBuf::from).collect();
        assert_eq!(shown, [assets.join("a.png"), assets.join("b.png"), assets.join("c.png")]);
        let mut doc = doc;
        doc.blocks.push(crate::model::Block::text("新"));
        s.save(&id, &doc).unwrap();
        assert_eq!(crate::vfs::read_to_string(s.path(&id)).unwrap(), "![](../.assets/a.png)\n\n![](../.assets/b.png)\n\n![](../.assets/c.png)\n\n新\n");
    }

    #[test]
    fn no_writer_keeps_a_platform_path() {
        let lib = Lib::new("portable-guard");
        let mut s = lib.open();
        let assets = Store::assets_in(&lib.0);
        crate::vfs::create_dir_all(crate::paths::resolve("files/u", &assets)).unwrap();
        for f in ["p.png", "c.png", "files/u/说明.pdf"] { crate::vfs::write(crate::paths::resolve(f, &assets), b"x").unwrap(); }
        let abs = |f: &str| crate::docxml::esc_attr(&crate::paths::resolve(f, &assets).to_string_lossy());
        let page = docxml::parse(&format!("<title cover=\"{}\">页</title>\n<img src=\"{}\"/>\n<p>附件：<source path=\"{f}\" name=\"说明.pdf\"/></p>\n<figure view-type=\"Preview\"><source path=\"{f}\" name=\"说明.pdf\"/></figure>\n", abs("c.png"), abs("p.png"), f = abs("files/u/说明.pdf"))).unwrap();
        let folder = s.create_folder("工作", None).unwrap();
        s.create_from(&page).unwrap();
        s.create_from_in(&page, Some(&folder)).unwrap();
        s.create_markdown(&page, "").unwrap();
        s.create_markdown_in(&page, "", Some(&folder)).unwrap();
        let md = s.create_markdown(&page, "").unwrap();
        s.set_parent(&md, Some(&folder)).unwrap();
        let outside = crate::vfs::TestDir::new("qmd-outside");
        crate::vfs::create_dir_all(&outside).unwrap();
        let out = crate::markdown::write_file_with(&page, "", &crate::markdown::Options { library_dir: Some(&lib.0), base: Some(&outside), name: Some("外面"), ..Default::default() });
        crate::vfs::write(outside.join("外面.md"), &out.text).unwrap();
        assert!(!out.files.is_empty());
        for (from, rel) in &out.files { let to = crate::paths::resolve(rel, &outside); crate::vfs::create_dir_all(to.parent().unwrap()).unwrap(); crate::vfs::copy(from, to).unwrap(); }
        let siyuan = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/siyuan/data");
        s.begin_batch().unwrap();
        crate::siyuan::import(&mut s, &crate::siyuan::open(&siyuan).unwrap(), None, &Default::default(), &mut crate::siyuan::StaticTables).unwrap();
        s.end_batch().unwrap();
        let mut board = crate::whiteboard::Board::default();
        let path = crate::paths::portable_in(&assets.join("p.png"), &lib.0);
        board.files.insert("f".into(), crate::board::types::FileData { id: "f".into(), mime_type: "image/png".into(), data_url: None, path, created: 0, last_retrieved: None, version: None, extra: Default::default() });
        s.create_board_in("画板", &board, None).unwrap();
        fn files(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in crate::vfs::read_dir(dir).unwrap().flatten() { let p = e.path(); if p.fs_is_dir() { files(&p, out) } else { out.push(p) } }
        }
        let mut written = vec![];
        files(&lib.0, &mut written);
        files(&outside, &mut written);
        let drive = regex::Regex::new(r#"(^|[^A-Za-z0-9])[A-Za-z]:[\\/]"#).unwrap();
        let texts = ["xml", "md", "excalidraw", "json"];
        let source = regex::Regex::new(r#"\]\(([^)\s]+)\)|src="([^"]+)""#).unwrap();
        let (mut scanned, mut mds) = (0, 0);
        for p in written.iter().filter(|p| p.extension().is_some_and(|e| texts.contains(&&*e.to_string_lossy()))) {
            let text = crate::vfs::read_to_string(p).unwrap();
            let slash = if p.extension().is_some_and(|e| e != "md" && e != "xml") { text.contains("\\\\") } else { text.contains('\\') };
            assert!(!slash && !drive.is_match(&text) && !text.contains(&*lib.0.to_string_lossy()), "{}:\n{text}", p.display());
            if p.extension().is_some_and(|e| e == "md") && !p.starts_with(lib.0.join(".ohmynote").join("history")) {
                for src in source.captures_iter(&text).map(|c| c.get(1).or(c.get(2)).unwrap().as_str()).filter(|s| !s.contains("://")) {
                    assert!(crate::paths::resolve(&crate::markdown::percent_decode(src), p.parent().unwrap()).fs_is_file(), "{src} in {}:\n{text}", p.display());
                    mds += 1;
                }
            }
            scanned += 1;
        }
        assert!(scanned >= 10 && mds >= 12, "{scanned} {mds}");
        let _ = crate::vfs::remove_dir_all(&outside);
    }

    #[test]
    fn duplicating_a_folder_copies_everything_in_it() {
        let lib = Lib::new("dup-folder");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let f = s.create_folder("资料", None).unwrap();
        let a = s.create_from_in(&linking("甲", &[(&other, "其他")]), Some(&f)).unwrap();
        s.set_width(&a, PageWidth::Wide).unwrap();
        s.create_markdown_in(&doc("笔记"), "---\ntags: [x]\n---\n", Some(&f)).unwrap();
        s.create_board_in("草图", &crate::whiteboard::Board::default(), Some(&f)).unwrap();
        s.create_table_in("书单", &crate::table::Base::blank(0), Some(&f)).unwrap();
        let sub = s.create_folder("子夹", Some(&f)).unwrap();
        s.create_from_in(&doc("乙"), Some(&sub)).unwrap();
        let journal = s.track_file_changes();
        let copy = s.duplicate(&f, "资料 副本").unwrap();
        let changes = journal.take();
        for rel in ["资料 副本/甲.xml", "资料 副本/笔记.md", "资料 副本/草图.excalidraw", "资料 副本/书单.sqlite", "资料 副本/子夹/乙.xml"] { assert!(s.abs(rel).fs_is_file(), "{rel}"); }
        assert!(crate::vfs::read_to_string(s.abs("资料 副本/甲.xml")).unwrap().contains("href=\"../其他.xml\""));
        assert!(crate::vfs::read_to_string(s.abs("资料 副本/笔记.md")).unwrap().starts_with("---\ntags: [x]"));
        let list = s.list();
        let inside = |p: &str| list.iter().filter(|e| e.meta.parent.as_deref() == Some(p)).count();
        assert_eq!((inside(&copy), inside(&f)), (5, 5));
        assert!(list.iter().any(|e| e.meta.parent.as_deref() == Some(&copy) && e.title == "甲" && e.meta.width == Some(PageWidth::Wide)));
        assert_eq!(s.index[&copy].parent, None, "beside the original");
        s.apply_file_history(&changes, false).unwrap();
        assert!(!s.abs("资料 副本").fs_exists() && !s.index.contains_key(&copy));
        assert!(s.abs("资料/子夹/乙.xml").fs_is_file() && s.abs("资料/书单.sqlite").fs_is_file());
        s.apply_file_history(&changes, true).unwrap();
        assert!(s.abs("资料 副本/子夹/乙.xml").fs_is_file() && s.abs("资料 副本/书单.sqlite").fs_is_file());
    }

    #[test]
    fn a_template_is_copied_with_its_placeholders_filled() {
        let lib = Lib::new("templates");
        let mut s = lib.open();
        let now = (crate::time::local_to_unix(2026, 12, 11, 9, 30)) as u64;
        let t = s.create_folder("模板", None).unwrap();
        let mut d = doc("周报 {{date}}");
        d.blocks.push(crate::model::Block::text("{{title}} · {{weekday}}"));
        let weekly = s.create_from_in(&d, Some(&t)).unwrap();
        let work = s.create_folder("工作", None).unwrap();
        let made = s.from_template(&weekly, Some(&work), now, true).unwrap();
        let got = s.load(&made).unwrap();
        assert_eq!(got.title.text, "周报 2026-12-11");
        assert_eq!(got.blocks.last().unwrap().text.text, "周报 2026-12-11 · 星期五");
        assert_eq!(s.index[&made].parent.as_deref(), Some(work.as_str()));
        assert_eq!(s.load(&weekly).unwrap().title.text, "周报 {{date}}", "the template stays as it was");
        let project = s.create_folder("项目 {{date:YYYY-MM}}", Some(&t)).unwrap();
        s.create_markdown_in(&doc("{{date}} 开工"), "", Some(&project)).unwrap();
        let p = s.from_template(&project, Some(&work), now, false).unwrap();
        assert_eq!(s.index[&p].folder.as_deref(), Some("项目 2026-12"));
        let list = s.list();
        let page = list.iter().find(|e| e.meta.parent.as_deref() == Some(p.as_str())).unwrap();
        assert!(page.meta.markdown && page.title == "2026-12-11 开工", "{:?}", page.title);
        assert_eq!(s.templates_folder(None).unwrap().as_deref(), Some(t.as_str()));
        assert_eq!(s.templates(), vec![weekly.clone(), project.clone()], "by name: 周报 before 项目");
        let saved = s.save_as_template(&made, "Templates").unwrap();
        assert_eq!(s.index[&saved].parent.as_deref(), Some(t.as_str()));
        assert_eq!(s.templates().len(), 3);
    }

    #[test]
    fn saving_a_template_makes_the_folder() {
        let lib = Lib::new("templates-make");
        let mut s = lib.open();
        let a = s.create_from(&doc("会议纪要")).unwrap();
        assert!(s.templates().is_empty() && s.templates_folder(None).unwrap().is_none());
        let saved = s.save_as_template(&a, "Templates").unwrap();
        let t = s.templates_folder(None).unwrap().unwrap();
        assert_eq!((s.index[&t].folder.as_deref(), s.index[&saved].parent.as_deref()), (Some("Templates"), Some(t.as_str())));
        assert_eq!(s.load(&saved).unwrap().title.text, "会议纪要");
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_tables_note_cells_are_backlinks() {
        use crate::table::{sqlite, Doc, FieldOpts, FieldType, Value};
        let lib = Lib::new("table-backlinks");
        let mut s = lib.open();
        let f = s.create_folder("资料", None).unwrap();
        let note = s.create_from_in(&doc("三体"), Some(&f)).unwrap();
        let other = s.create_from(&doc("其他")).unwrap();
        let table = s.create_table_in("书单", &crate::table::Base::blank(0), Some(&f)).unwrap();
        let rel = s.index[&table].rel.clone();
        let mut d = Doc::new(sqlite::load(&s.abs(&rel)).unwrap());
        let t = d.base.tables[0].id;
        let nf = d.add_field(t, None, "读书笔记", FieldType::Note, FieldOpts::default()).unwrap();
        let title = d.base.tables[0].fields[0].id;
        let rows: Vec<_> = d.base.tables[0].records.iter().map(|r| r.id).collect();
        d.set_cells(t, vec![(rows[0], title, Value::Text("三体".into())), (rows[0], nf, Value::Text("三体.xml".into())), (rows[2], nf, Value::Text("三体.xml".into())), (rows[1], nf, Value::Text("../其他.xml".into()))]);
        sqlite::save(&s.abs(&rel), &d.base, &d.dirty).unwrap();
        let links = |s: &mut Store| s.list().into_iter().find(|e| e.id == table).unwrap().links.into_iter().map(|l| (l.target, l.block, l.line[0].0.clone())).collect::<Vec<_>>();
        assert_eq!(links(&mut s), [(note.clone(), 0, "三体".to_string()), (other.clone(), 1, "#2".into()), (note.clone(), 2, "#3".into())]);
        d.set_cells(t, vec![(rows[1], nf, Value::Empty)]);
        std::thread::sleep(std::time::Duration::from_millis(20));
        sqlite::save(&s.abs(&rel), &d.base, &d.dirty).unwrap();
        assert!(links(&mut s).iter().all(|l| l.0 == note));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_folders_copy_links_to_its_own_pages() {
        use crate::table::{sqlite, Doc, FieldOpts, FieldType, Value};
        let lib = Lib::new("dup-links");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let f = s.create_folder("资料", None).unwrap();
        let b = s.create_from_in(&doc("乙"), Some(&f)).unwrap();
        let sub = s.create_folder("子夹", Some(&f)).unwrap();
        let c = s.create_from_in(&linking("丙", &[(&b, "乙")]), Some(&sub)).unwrap();
        s.create_from_in(&linking("甲", &[(&b, "乙"), (&c, "丙"), (&other, "其他")]), Some(&f)).unwrap();
        let linked = |title: &str, hrefs: &[&str]| {
            let mut d = doc(title);
            for h in hrefs {
                let mut b = crate::model::Block::text("");
                b.text.push(h, crate::model::Marks { link: Some(h.to_string()), ..Default::default() });
                d.blocks.push(b);
            }
            d
        };
        s.create_markdown_in(&linked("笔记", &["乙.xml", "子夹/丙.xml", "../其他.xml"]), "", Some(&f)).unwrap();
        s.create_from_in(&linked("文件", &["../资料/子夹/丙.xml", "../其他.xml"]), Some(&f)).unwrap();
        let table = s.create_table_in("书单", &crate::table::Base::blank(0), Some(&f)).unwrap();
        let tf = s.table_folder(&table).unwrap();
        s.create_from_in(&doc("三体"), Some(&tf)).unwrap();
        let rel = "资料/书单/书单.sqlite";
        let mut d = Doc::new(sqlite::load(&s.abs(rel)).unwrap());
        let t = d.base.tables[0].id;
        let nf = d.add_field(t, None, "读书笔记", FieldType::Note, FieldOpts::default()).unwrap();
        let rows: Vec<_> = d.base.tables[0].records.iter().map(|r| r.id).collect();
        d.set_cells(t, vec![(rows[0], nf, Value::Text("三体.xml".into())), (rows[1], nf, Value::Text("../乙.xml".into())), (rows[2], nf, Value::Text("../../其他.xml".into()))]);
        sqlite::save(&s.abs(rel), &d.base, &d.dirty).unwrap();
        let cells = |s: &Store, rel: &str| -> Vec<String> {
            let t = &sqlite::load(&s.abs(rel)).unwrap().tables[0];
            let f = t.fields.iter().find(|f| f.ty == FieldType::Note).unwrap().id;
            t.records.iter().filter_map(|r| match r.get(f) { Value::Text(h) => Some(h.clone()), _ => None }).collect()
        };
        let journal = s.track_file_changes();
        let copy = s.duplicate(&f, "资料 副本").unwrap();
        let changes = journal.take();
        let read = |s: &Store, rel: &str| crate::vfs::read_to_string(s.abs(rel)).unwrap();
        let id_of = |s: &Store, rel: &str| s.index.iter().find(|(_, m)| m.rel == rel).unwrap().0.clone();
        let targets = |s: &Store, rel: &str| s.load(&id_of(s, rel)).unwrap().doc_links().into_iter().map(|l| l.target).collect::<Vec<_>>();
        let (b2, c2) = (id_of(&s, "资料 副本/乙.xml"), id_of(&s, "资料 副本/子夹/丙.xml"));
        let a2 = read(&s, "资料 副本/甲.xml");
        assert!(a2.contains("href=\"乙.xml\"") && a2.contains("href=\"子夹/丙.xml\"") && a2.contains("href=\"../其他.xml\""), "{a2}");
        assert_eq!(targets(&s, "资料 副本/甲.xml"), [b2.clone(), c2, other.clone()]);
        assert_eq!(targets(&s, "资料 副本/子夹/丙.xml"), [b2], "out of a folder inside, to the copy");
        let md = read(&s, "资料 副本/笔记.md");
        assert!(md.contains("(乙.xml)") && md.contains("(子夹/丙.xml)") && md.contains("(../其他.xml)"), "{md}");
        let file = read(&s, "资料 副本/文件.xml");
        assert!(file.contains("href=\"子夹/丙.xml\"") && file.contains("href=\"../其他.xml\""), "{file}");
        assert_eq!(cells(&s, "资料 副本/书单/书单.sqlite"), ["三体.xml", "../乙.xml", "../../其他.xml"]);
        assert!(!read(&s, "资料/文件.xml").contains("副本") && !read(&s, "资料/笔记.md").contains("副本"));
        assert_eq!(targets(&s, "资料/甲.xml"), [b, c, other]);
        s.apply_file_history(&changes, false).unwrap();
        assert!(!s.abs("资料 副本").fs_exists() && s.abs("资料/子夹/丙.xml").fs_is_file());
        s.apply_file_history(&changes, true).unwrap();
        assert!(read(&s, "资料 副本/文件.xml").contains("href=\"子夹/丙.xml\""));
        assert_eq!(targets(&s, "资料 副本/子夹/丙.xml"), [id_of(&s, "资料 副本/乙.xml")]);
        assert_eq!(s.index[&copy].parent, None);
    }

    #[test]
    fn duplicating_a_page_with_children_keeps_its_shape() {
        let lib = Lib::new("dup-note");
        let mut s = lib.open();
        let outer = s.create_folder("外", None).unwrap();
        let plan = s.create_from_in(&doc("方案"), Some(&outer)).unwrap();
        s.create_child(&plan, &linking("子页", &[(&plan, "方案")])).unwrap();
        let folder = s.folder_of_note(&plan).unwrap();
        let copy = s.duplicate(&folder, "方案 副本").unwrap();
        assert!(s.abs("外/方案 副本/方案 副本.xml").fs_is_file() && s.abs("外/方案 副本/子页.xml").fs_is_file());
        let note = s.note_of(&copy).unwrap();
        assert!(crate::vfs::read_to_string(s.abs("外/方案 副本/子页.xml")).unwrap().contains("href=\"方案 副本.xml\""));
        let child = s.index.iter().find(|(_, m)| m.rel == "外/方案 副本/子页.xml").unwrap().0.clone();
        assert_eq!(s.load(&child).unwrap().doc_links()[0].target, note);
        let alone = s.duplicate(&plan, "方案 副本 2").unwrap();
        assert_eq!(s.index[&alone].parent.as_deref(), Some(outer.as_str()), "beside its folder, not a child page of it");
        assert!(s.abs("外/方案 副本 2.xml").fs_is_file());
    }

    #[test]
    fn duplicating_runs_on_a_background_writer() {
        let lib = Lib::new("dup-background");
        let mut s = lib.open();
        let f = s.create_folder("夹", None).unwrap();
        for t in ["一", "二", "三"] { s.create_from_in(&doc(t), Some(&f)).unwrap(); }
        let lone = s.create_from(&doc("单篇")).unwrap();
        let mut writer = s.tree_writer();
        let (made, changes) = std::thread::spawn(move || {
            let journal = writer.track_file_changes();
            let made: Vec<String> = [(&f, "夹 副本"), (&lone, "单篇 副本")].iter().map(|(id, t)| writer.duplicate(id, t).unwrap()).collect();
            (made, journal.take())
        }).join().unwrap();
        let list = s.list();
        assert!(made.iter().all(|id| list.iter().any(|e| &e.id == id)));
        assert_eq!(list.iter().filter(|e| e.meta.parent.as_deref() == Some(made[0].as_str())).count(), 3);
        assert_eq!(changes.len(), 5, "the folder, its three pages and the document");
        s.apply_file_history(&changes, false).unwrap();
        assert!(!s.abs("夹 副本").fs_exists() && !s.abs("单篇 副本.xml").fs_exists() && s.abs("夹/三.xml").fs_is_file());
    }

    #[test]
    fn moving_folders_together_and_back() {
        let lib = Lib::new("move-folders");
        let mut s = lib.open();
        let other = s.create_from(&doc("其他")).unwrap();
        let (a, b) = (s.create_folder("甲", None).unwrap(), s.create_folder("乙", None).unwrap());
        let inner = s.create_folder("内", Some(&a)).unwrap();
        s.create_from_in(&linking("页", &[(&other, "其他")]), Some(&inner)).unwrap();
        assert!(s.move_in_tree(&a, Some(&inner), None).is_err() && s.move_in_tree(&a, Some(&a), None).is_err());
        let journal = s.track_file_changes();
        s.move_in_tree(&a, Some(&b), None).unwrap();
        let changes = journal.take();
        assert!(crate::vfs::read_to_string(s.abs("乙/甲/内/页.xml")).unwrap().contains("href=\"../../../其他.xml\""));
        s.apply_file_history(&changes, false).unwrap();
        assert!(crate::vfs::read_to_string(s.abs("甲/内/页.xml")).unwrap().contains("href=\"../../其他.xml\""));
        assert!(!s.abs("乙/甲").fs_exists());
    }

    #[test]
    fn corrupt_or_future_format_json_is_never_overwritten() {
        let lib = Lib::new("corrupt-format");
        let mut s = lib.open();
        let id = s.create_from(&doc("important")).unwrap();
        let orig_meta = lib.meta_text();
        drop(s);
        let marker = lib.0.join(".ohmynote/format.json");
        for raw in [b"{corrupt".as_slice(), b"".as_slice(), br#"{"id":123}"#.as_slice()] {
            crate::vfs::write(&marker, raw).unwrap();
            let err = Store::open_at(lib.0.to_path_buf()).err().expect("corrupt format.json must not silently reset");
            assert!(err.to_string().contains("format.json"), "{err}");
            assert_eq!(crate::vfs::read(&marker).unwrap(), raw);
            assert_eq!(lib.meta_text(), orig_meta);
        }
        let future = format!(r#"{{"format":{},"id":12345}}"#, FORMAT + 3);
        crate::vfs::write(&marker, future.as_bytes()).unwrap();
        let err = Store::open_at(lib.0.to_path_buf()).err().expect("future schema format.json must be refused");
        assert!(err.to_string().contains("更新版本"), "{err}");
        assert_eq!(crate::vfs::read(&marker).unwrap(), future.as_bytes());
        assert_eq!(lib.meta_text(), orig_meta);
        assert!(lib.0.join("important.xml").fs_is_file() && !id.is_empty());
    }

    #[test]
    fn size_of_uses_store_top_dir_not_active_dir() {
        let a = Lib::new("size-a");
        let b = Lib::new("size-b");
        let mut sa = a.open();
        let mut sb = b.open();
        crate::vfs::create_dir_all(a.0.join(".assets")).unwrap();
        crate::vfs::create_dir_all(b.0.join(".assets")).unwrap();
        crate::vfs::write(a.0.join(".assets/pic.png"), vec![1u8; 100]).unwrap();
        crate::vfs::write(b.0.join(".assets/pic.png"), vec![2u8; 5000]).unwrap();
        let mut d = doc("with-img");
        d.blocks.push(crate::model::Block::new(
            crate::model::BlockKind::Image { src_kind: "path".into(), src: ".assets/pic.png".into(), width: None, height: None, caption: None, crop: None, share: None },
            Default::default(),
        ));
        let id = sa.create_from(&d).unwrap();
        let doc_bytes = crate::vfs::metadata(sa.path(&id)).unwrap().len();
        Store::set_active_dir(&b.0);
        assert_eq!(sa.size_of(&id, &d), doc_bytes + 100);
        let _ = sb.list();
    }

    #[test]
    fn oh_my_notes_home_sandboxes_local_cache_and_recovery_outside_tmpdir() {
        let fake_home = PathBuf::from("/sandbox/outside/tmp/omn-home");
        let root = PathBuf::from("/sandbox/outside/tmp/omn-home");
        assert_eq!(local_base_with(&root, Some(fake_home.clone())), fake_home.join(INTERNAL).join("local"));
        assert_eq!(local_base_with(Path::new(""), Some(fake_home.clone())), fake_home.join(INTERNAL).join("local"));
        assert_eq!(parsed_cache_path_with(&root, "k1", Some(fake_home.clone())), fake_home.join(INTERNAL).join("local/list/k1.json"));
        assert_eq!(recovery_dir_with("k1", Some(fake_home.clone())), fake_home.join(INTERNAL).join("local/recovery/k1"));
        assert!(recovery_dir_with("k1", None).starts_with(crate::vfs::temp_dir()));
    }

    #[test]
    #[should_panic(expected = "default_dir")]
    fn default_dir_panics_in_tests() {
        let _ = Store::default_dir();
    }

    #[test]
    #[should_panic(expected = "location_file")]
    fn location_file_panics_without_home() {
        let _ = Store::location_file_with(None);
    }

    #[test]
    #[should_panic(expected = "settings_dir")]
    fn settings_dir_panics_without_home() {
        let _ = Store::settings_dir_with(None);
    }

    #[test]
    #[should_panic(expected = "real user library")]
    fn tripwire_blocks_real_user_library() {
        let real = Store::documents().join(LEGACY_DEFAULT_NAME);
        Store::assert_test_isolated(&real);
    }

    #[test]
    #[should_panic(expected = "real user library")]
    fn tripwire_blocks_new_default_user_library() {
        let real = Store::documents().join(DEFAULT_NAME);
        Store::assert_test_isolated(&real);
    }

    #[test]
    fn remember_dir_to_writes_clears_and_reads_pointer() {
        let d = crate::vfs::TestDir::new("omn-remember");
        let docs = d.join("Documents");
        let default = Store::default_in(&docs);
        let custom = d.join("MyVault");
        let ptr = d.join("data/library.json");
        crate::vfs::create_dir_all(&custom).unwrap();
        Store::remember_dir_to(&ptr, &docs, &custom).unwrap();
        assert_eq!(Store::read_remembered_dir(&ptr), Some(custom.clone()));
        Store::remember_dir_to(&ptr, &docs, &default).unwrap();
        assert!(!ptr.fs_exists() && Store::read_remembered_dir(&ptr).is_none());
        Store::remember_dir_to(&ptr, &docs, &custom).unwrap();
        assert!(ptr.fs_exists());
        Store::clear_remembered_dir_at(&ptr);
        assert!(!ptr.fs_exists());
    }

    #[test]
    fn renew_library_id_at_updates_marker_id() {
        let d = crate::vfs::TestDir::new("omn-renew-id");
        crate::vfs::create_dir_all(&d).unwrap();
        let s = Store::open_top_folder(&d).unwrap();
        let old = s.library_id();
        drop(s);
        let new_id = Store::renew_library_id_at(&d).unwrap();
        assert!(!new_id.is_empty() && new_id != old);
        assert_eq!(Store::open_top_folder(&d).unwrap().library_id(), new_id);
        assert_eq!(Store::check_format_at(&d), FormatCheck::Valid(FORMAT));
    }

    #[test]
    fn location_json_defaults_and_ignores_future_fields() {
        let empty: Location = serde_json::from_str("{}").unwrap();
        assert!(empty.path.as_os_str().is_empty());
        let future: Location = serde_json::from_str(r#"{"path":"/tmp/omn-lib","future_field":1}"#).unwrap();
        assert_eq!(future.path, PathBuf::from("/tmp/omn-lib"));
    }

    #[test]
    fn the_parse_cache_is_read_on_its_own_thread() {
        let d: Deferred<Vec<u32>> = Deferred::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(30));
            vec![1, 2]
        });
        assert_eq!(*d, vec![1, 2]);
        let mut w = d.hand_over();
        w.push(3);
        assert_eq!((&*d, &*w), (&vec![1, 2], &vec![1, 2, 3]));
        let d: Deferred<Vec<u32>> = Deferred::spawn(|| vec![7]);
        let w = d.hand_over();
        assert_eq!((&*d, &*w), (&vec![], &vec![7]));
    }

    #[test]
    fn big_markdown_opens_from_its_first_part() {
        let lib = Lib::new("md-first-part");
        let chunk = "# Part\n\nText *here*.\n\n- a\n- b\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```\n# code\n```\n\n";
        let text = chunk.repeat(PROGRESSIVE_BYTES / chunk.len() + 1);
        let s = lib.open();
        crate::vfs::write(lib.0.join("Big.md"), &text).unwrap();
        drop(s);
        let mut s = lib.open();
        let id = s.list().into_iter().find(|e| e.title == "Big").unwrap().id;
        let whole = s.load_for_edit(&id, false).unwrap();
        let same = |a: &[crate::model::Block], b: &[crate::model::Block]| a.len() == b.len() && crate::markdown_split::blocks_prefix_matches(a, b);
        let read = s.markdown_load(&id).unwrap().run().unwrap();
        let n = read.first_part().expect("read in two parts");
        let (first, _, rest) = s.finish_markdown_load_progressive(&id, read, false, false).unwrap();
        assert!(first.blocks.len() == n && n < whole.blocks.len() / 4);
        assert!(same(&first.blocks, &whole.blocks[..n]));
        let (raw_whole, _) = rest.expect("rest on its way").take(true).unwrap();
        let rest_doc = s.finish_markdown_rest(&id, raw_whole);
        assert!(same(&rest_doc.blocks, &whole.blocks));
        let (all, _, rest) = s.finish_markdown_load_progressive(&id, s.markdown_load(&id).unwrap().run().unwrap(), false, true).unwrap();
        assert!(rest.is_none() && same(&all.blocks, &whole.blocks));
    }

    #[test]
    fn build_output_and_caches_are_not_listed_but_move_with_their_folder() {
        let lib = Lib::new("skip-build");
        let w = |rel: &str, text: &str| {
            let p = lib.0.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        w("项目/说明.md", "# 说明");
        w("项目/target-promo/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
        w("项目/target-promo/release/build/serde_json-1/out/notes.md", "编译产物");
        crate::vfs::create_dir_all(lib.0.join("项目/target-promo/release/build/serde_json-2/out")).unwrap();
        w("项目/node_modules/pkg/README.md", "依赖");
        w("项目/.gitignore", "生成/\n");
        w("项目/生成/页.md", "生成的");
        w("仓库/.git/info/exclude", "草稿/\n");
        w("仓库/.git/worktrees/wt/commondir", "../..\n");
        w("wt/.git", &format!("gitdir: {}\n", lib.0.join("仓库/.git/worktrees/wt").display()));
        w("wt/草稿/页.md", "不显示");
        w("wt/正文.md", "显示");
        crate::vfs::create_dir_all(lib.0.join("项目/空文件夹")).unwrap();
        let mut s = lib.open();
        let rels: Vec<String> = s.list().into_iter().map(|e| e.meta.rel).chain(s.index.values().map(|m| m.rel.clone())).collect();
        for gone in ["target-promo", "node_modules", "生成", "草稿", "serde_json"] {
            assert!(!rels.iter().any(|r| r.contains(gone)), "{gone} in {rels:?}");
        }
        for here in ["项目/说明.md", "wt/正文.md", "项目/空文件夹"] {
            assert!(rels.iter().any(|r| r == here), "{here} not in {rels:?}");
        }
        let proj = s.index.iter().find(|(_, m)| m.rel == "项目" && m.folder.is_some()).map(|(k, _)| k.clone()).unwrap();
        s.delete(&proj, None).unwrap();
        assert!(!lib.0.join("项目").fs_exists());
        let t = s.trash_path(&proj);
        for kept in ["target-promo/CACHEDIR.TAG", "target-promo/release/build/serde_json-1/out/notes.md", "node_modules/pkg/README.md", "生成/页.md"] {
            assert!(t.join(kept).fs_is_file(), "{kept}");
        }
        s.restore(&proj).unwrap();
        assert!(lib.0.join("项目/target-promo/release/build/serde_json-2/out").fs_is_dir() && lib.0.join("项目/node_modules/pkg/README.md").fs_is_file());
    }

    #[test]
    fn preview_load_reads_off_thread_and_rejects_moved_files() {
        let lib = Lib::new("preview-load");
        let mut s = lib.open();
        let id = s.create_from(&doc_with("Card", "preview body")).unwrap();
        s.forget_loaded(&id);
        let job = s.preview_load(&id).expect("preview load");
        let read = std::thread::spawn(move || job.run()).join().unwrap().unwrap();
        let loaded = s.finish_preview(&id, read).unwrap();
        assert_eq!(loaded.title.text, "Card");
        assert!(loaded.plain_text().contains("preview body"));
        assert!(s.loaded.borrow().get(&id).is_none());
        let job2 = s.preview_load(&id).unwrap();
        let read2 = job2.run().unwrap();
        s.rename(&id, "MovedCard").unwrap();
        assert!(s.finish_preview(&id, read2).is_err());
    }

    #[test]
    fn f1_lock_persists_guards_mutations_and_propagates_from_folders() {
        let lib = Lib::new("f1-lock");
        let mut s = lib.open();
        let doc_id = s.create_from(&doc_with("Contract", "v1")).unwrap();
        let folder_id = s.create_folder("Work", None).unwrap();
        let child_id = s.create_from_in(&doc_with("Spec", "draft"), Some(&folder_id)).unwrap();
        s.list();

        s.set_locked(&doc_id, true).unwrap();
        assert!(s.is_locked(&doc_id));
        assert_eq!(s.lock_of(&doc_id), Some(crate::lock::LockedBy::Own));
        assert!(s.save_job(&doc_id, || Some(doc_with("Contract", "v2"))).is_none());
        assert!(crate::lock::LockedError::from_anyhow(&s.save(&doc_id, &doc_with("Contract", "v2")).unwrap_err()).is_some());
        assert!(crate::lock::LockedError::from_anyhow(&s.rename(&doc_id, "Contract2").unwrap_err()).is_some());
        assert!(crate::lock::LockedError::from_anyhow(&s.convert(&doc_id, true).unwrap_err()).is_some());
        assert!(crate::lock::LockedError::from_anyhow(&s.delete(&doc_id, None).unwrap_err()).is_some());
        assert!(crate::lock::LockedError::from_anyhow(&s.move_in_tree(&doc_id, Some(&folder_id), None).unwrap_err()).is_some());

        let mut reopened = lib.open();
        let entries = reopened.list();
        assert!(entries.iter().find(|e| e.id == doc_id).unwrap().meta.locked);
        assert!(reopened.is_locked(&doc_id));
        reopened.set_locked(&doc_id, false).unwrap();
        assert!(!reopened.is_locked(&doc_id));
        reopened.save(&doc_id, &doc_with("Contract", "v2")).unwrap();

        reopened.set_locked(&child_id, true).unwrap();
        assert!(crate::lock::LockedError::from_anyhow(&reopened.delete(&folder_id, None).unwrap_err()).is_some());
        reopened.set_locked(&child_id, false).unwrap();

        reopened.set_locked(&folder_id, true).unwrap();
        assert_eq!(reopened.lock_of(&child_id), Some(crate::lock::LockedBy::Folder(folder_id.clone())));
        assert!(crate::lock::LockedError::from_anyhow(&reopened.create_from_in(&doc_with("New", "x"), Some(&folder_id)).unwrap_err()).is_some());
        assert!(crate::lock::LockedError::from_anyhow(&reopened.create_folder("Sub", Some(&folder_id)).unwrap_err()).is_some());
        assert!(crate::lock::LockedError::from_anyhow(&reopened.delete(&folder_id, None).unwrap_err()).is_some());
        reopened.set_locked(&folder_id, false).unwrap();
        reopened.create_from_in(&doc_with("New", "x"), Some(&folder_id)).unwrap();

        reopened.set_top_locked(true).unwrap();
        assert!(reopened.top_locked());
        assert_eq!(reopened.lock_of(&doc_id), Some(crate::lock::LockedBy::Top));
        assert!(crate::lock::LockedError::from_anyhow(&reopened.create_from(&doc_with("Blocked", "x")).unwrap_err()).is_some());
        reopened.set_top_locked(false).unwrap();
        reopened.create_from(&doc_with("Allowed", "x")).unwrap();
    }

    #[test]
    fn f10_encrypted_doc_and_folder_privacy_and_roundtrip() {
        let lib = Lib::new("f10-crypto");
        let mut s = lib.open();
        let doc_id = s.create_from(&doc_with("Diary", "TOP_SECRET_ALPHA")).unwrap();
        let folder_id = s.create_folder("Vault", None).unwrap();
        let child_id = s.create_from_in(&doc_with("SecretNote", "FOLDER_SECRET_BETA"), Some(&folder_id)).unwrap();
        s.list();

        let params = crate::doc_crypto::KdfParams::fast_for_test();
        s.encrypt_doc(&doc_id, "pass-alpha-123", params).unwrap();
        let doc_path = s.file_path(&doc_id).unwrap();
        let raw_on_disk = std::fs::read(&doc_path).unwrap();
        assert!(crate::doc_crypto::is_encrypted_bytes(&raw_on_disk));
        assert!(!String::from_utf8_lossy(&raw_on_disk).contains("TOP_SECRET_ALPHA"));
        assert!(s.is_encrypted(&doc_id) && s.is_unlocked(&doc_id));

        assert!(s.lock_doc(&doc_id));
        assert!(!s.is_unlocked(&doc_id));

        let mut cold = lib.open();
        let rows = cold.list();
        let entry = rows.iter().find(|e| e.id == doc_id).expect("encrypted doc stays listed");
        assert!(!entry.body.contains("TOP_SECRET_ALPHA") && !entry.body.contains("OMN-ENCRYPTED-V1"));
        assert!(cold.save_job(&doc_id, || Some(doc_with("Diary", "x"))).is_none());
        assert!(cold.preview_load(&doc_id).is_none());
        assert!(cold.markdown_load(&doc_id).is_none());
        assert!(cold.load(&doc_id).unwrap_err().downcast_ref::<crate::doc_crypto::CryptoError>().is_some());

        cold.unlock_doc(&doc_id, "pass-alpha-123").unwrap();
        let mut loaded = cold.load_for_edit(&doc_id, false).unwrap();
        assert!(loaded.plain_text().contains("TOP_SECRET_ALPHA"));
        loaded.blocks.push(crate::model::Block::text("EDITED_SECRET_GAMMA"));
        cold.save(&doc_id, &loaded).unwrap();
        let re_raw = std::fs::read(&doc_path).unwrap();
        assert!(crate::doc_crypto::is_encrypted_bytes(&re_raw));
        assert!(!String::from_utf8_lossy(&re_raw).contains("EDITED_SECRET_GAMMA"));

        cold.change_doc_password(&doc_id, "pass-alpha-123", "pass-beta-456", params).unwrap();
        let mut fresh = lib.open();
        assert!(fresh.unlock_doc(&doc_id, "pass-alpha-123").is_err());
        fresh.unlock_doc(&doc_id, "pass-beta-456").unwrap();
        assert!(fresh.load(&doc_id).unwrap().plain_text().contains("EDITED_SECRET_GAMMA"));
        fresh.remove_doc_password(&doc_id, "pass-beta-456").unwrap();
        assert!(!fresh.is_encrypted(&doc_id));
        assert!(std::fs::read_to_string(&doc_path).unwrap().contains("EDITED_SECRET_GAMMA"));

        let rep = fresh.encrypt_folder(Some(&folder_id), "vault-pass-999", params).unwrap();
        assert_eq!(rep.processed_files.len(), 1);
        assert!(fresh.is_folder_encrypted(Some(&folder_id)));
        let new_in_vault = fresh.create_from_in(&doc_with("AddedInVault", "NEW_VAULT_SECRET"), Some(&folder_id)).unwrap();
        let new_path = fresh.file_path(&new_in_vault).unwrap();
        assert!(crate::doc_crypto::is_encrypted_file(&new_path));
        assert!(!String::from_utf8_lossy(&std::fs::read(&new_path).unwrap()).contains("NEW_VAULT_SECRET"));

        assert!(fresh.lock_folder(Some(&folder_id)));
        assert!(fresh.load(&child_id).is_err());
        assert!(fresh.create_from_in(&doc_with("Blocked", "x"), Some(&folder_id)).is_err());
        let vault_rows = fresh.list();
        assert!(!vault_rows.iter().find(|e| e.id == child_id).unwrap().body.contains("FOLDER_SECRET_BETA"));

        fresh.unlock_folder(Some(&folder_id), "vault-pass-999").unwrap();
        assert!(fresh.load(&child_id).unwrap().plain_text().contains("FOLDER_SECRET_BETA"));
        assert!(fresh.load(&new_in_vault).unwrap().plain_text().contains("NEW_VAULT_SECRET"));
        fresh.remove_folder_password(Some(&folder_id), "vault-pass-999").unwrap();
        assert!(!fresh.is_folder_encrypted(Some(&folder_id)));
        assert!(std::fs::read_to_string(&new_path).unwrap().contains("NEW_VAULT_SECRET"));
    }

    #[test]
    fn f10_crypto_move_and_rename_guards() {
        let lib = Lib::new("f10-move-guards");
        let mut s = lib.open();
        let params = crate::doc_crypto::KdfParams::fast_for_test();

        let dir_a = s.create_folder("DirA", None).unwrap();
        let dir_b = s.create_folder("DirB", None).unwrap();
        let solo = s.create_from_in(&doc_with("SoloSecret", "SOLO_BODY"), Some(&dir_a)).unwrap();
        s.list();
        s.encrypt_doc(&solo, "solo-pass-123", params).unwrap();
        s.lock_doc(&solo);

        let err_move = s.move_in_tree(&solo, Some(&dir_b), None).unwrap_err();
        assert!(matches!(err_move.downcast_ref::<crate::doc_crypto::CryptoError>(), Some(crate::doc_crypto::CryptoError::Locked(_))));

        let err_ren_dir = s.rename(&dir_a, "DirARenamed").unwrap_err();
        assert!(matches!(err_ren_dir.downcast_ref::<crate::doc_crypto::CryptoError>(), Some(crate::doc_crypto::CryptoError::Locked(_))));

        let err_move_dir = s.move_in_tree(&dir_a, Some(&dir_b), None).unwrap_err();
        assert!(matches!(err_move_dir.downcast_ref::<crate::doc_crypto::CryptoError>(), Some(crate::doc_crypto::CryptoError::Locked(_))));

        s.unlock_doc(&solo, "solo-pass-123").unwrap();
        s.move_in_tree(&solo, Some(&dir_b), None).unwrap();
        s.rename(&dir_b, "DirBMoved").unwrap();
        s.lock_doc(&solo);
        let mut reopened = lib.open();
        reopened.list();
        reopened.unlock_doc(&solo, "solo-pass-123").unwrap();
        assert!(reopened.load(&solo).unwrap().plain_text().contains("SOLO_BODY"));

        let vault = reopened.create_folder("VaultMove", None).unwrap();
        let in_vault = reopened.create_from_in(&doc_with("InVault", "VAULT_BODY"), Some(&vault)).unwrap();
        let plain = reopened.create_from(&doc_with("PlainNote", "PLAIN_BODY")).unwrap();
        reopened.list();
        reopened.encrypt_folder(Some(&vault), "vault-pass-123", params).unwrap();

        assert!(reopened.move_in_tree(&in_vault, None, None).is_err());
        assert!(reopened.move_in_tree(&plain, Some(&vault), None).is_err());

        let lib2 = Lib::new("f10-move-dest");
        let mut s2 = lib2.open();
        assert!(reopened.move_across(&mut s2, &solo, None, Place::Before(None)).is_err());
        assert!(reopened.move_across(&mut s2, &in_vault, None, Place::Before(None)).is_err());
    }

    #[test]
    fn f10_follow_title_conflict_copy_and_locked_history_guards() {
        let lib = Lib::new("f10-title-conflict-history");
        let mut s = lib.open();
        let params = crate::doc_crypto::KdfParams::fast_for_test();

        let id = s.create_from(&doc_with("OriginalTitle", "SECRET_LINE")).unwrap();
        s.list();
        s.encrypt_doc(&id, "title-pass-123", params).unwrap();
        let mut loaded = s.load_for_edit(&id, false).unwrap();
        loaded.title = crate::model::RichText::plain("RenamedTitle");
        s.save(&id, &loaded).unwrap();
        assert_eq!(s.file_path(&id).unwrap().file_stem().and_then(|x| x.to_str()), Some("RenamedTitle"));
        s.lock_doc(&id);

        let mut cold = lib.open();
        cold.list();
        cold.unlock_doc(&id, "title-pass-123").unwrap();
        assert!(cold.load(&id).unwrap().plain_text().contains("SECRET_LINE"));

        let vault = cold.create_folder("ConflictVault", None).unwrap();
        let vdoc = cold.create_from_in(&doc_with("VaultDoc", "VAULT_CONFLICT_BODY"), Some(&vault)).unwrap();
        cold.list();
        cold.encrypt_folder(Some(&vault), "vault-pass-456", params).unwrap();
        let vpath = cold.file_path(&vdoc).unwrap();
        let conflict_path = vpath.with_file_name("VaultDoc (conflict · iPad · 11-22 14.30).xml");
        std::fs::copy(&vpath, &conflict_path).unwrap();
        let rows = cold.list();
        let conflict_id = rows.iter().find(|e| cold.file_path(&e.id).as_deref() == Some(conflict_path.as_path())).unwrap().id.clone();
        assert!(cold.load(&conflict_id).unwrap().plain_text().contains("VAULT_CONFLICT_BODY"));

        let locked_plain = cold.create_from(&doc_with("LockedHist", "Original")).unwrap();
        cold.list();
        assert!(cold.save_version_now(&locked_plain).unwrap());
        let ver_name = cold.versions(&locked_plain).into_iter().next().unwrap().name;
        cold.set_locked(&locked_plain, true).unwrap();
        assert!(cold.save_version_now(&locked_plain).is_err());
        assert!(cold.restore_version(&locked_plain, &ver_name).is_err());
        cold.set_locked(&locked_plain, false).unwrap();
    }

    #[test]
    fn ce1_standalone_ciphertext_swap_fails_with_context_mismatch() {
        let lib = Lib::new("ce1-swap");
        let mut s = lib.open();
        let a = s.create_from(&doc_with("NoteA", "ALPHA_SECRET")).unwrap();
        let b = s.create_from(&doc_with("NoteB", "BETA_SECRET")).unwrap();
        s.list();
        let params = crate::doc_crypto::KdfParams::fast_for_test();
        s.encrypt_doc(&a, "pass-a-123", params).unwrap();
        s.encrypt_doc(&b, "pass-b-456", params).unwrap();

        let path_a = s.file_path(&a).unwrap();
        let path_b = s.file_path(&b).unwrap();
        let ct_b = std::fs::read(&path_b).unwrap();
        std::fs::write(&path_a, &ct_b).unwrap();

        assert!(matches!(
            s.load(&a).unwrap_err().downcast_ref::<crate::doc_crypto::CryptoError>(),
            Some(crate::doc_crypto::CryptoError::ContextMismatch { .. })
        ));
        assert!(matches!(
            s.unlock_doc(&a, "pass-b-456").unwrap_err().downcast_ref::<crate::doc_crypto::CryptoError>(),
            Some(crate::doc_crypto::CryptoError::ContextMismatch { .. })
        ));
        assert!(matches!(
            s.change_doc_password(&a, "pass-b-456", "pass-c-789", params).unwrap_err().downcast_ref::<crate::doc_crypto::CryptoError>(),
            Some(crate::doc_crypto::CryptoError::ContextMismatch { .. })
        ));
        assert!(matches!(
            s.remove_doc_password(&a, "pass-b-456").unwrap_err().downcast_ref::<crate::doc_crypto::CryptoError>(),
            Some(crate::doc_crypto::CryptoError::ContextMismatch { .. })
        ));
    }

    #[test]
    fn ce2_nested_folder_encryption_is_rejected() {
        let lib = Lib::new("ce2-nest");
        let mut s = lib.open();
        let outer = s.create_folder("Outer", None).unwrap();
        let inner = s.create_folder("Inner", Some(&outer)).unwrap();
        let _n = s.create_from_in(&doc_with("Inside", "secret"), Some(&inner)).unwrap();
        s.list();
        let params = crate::doc_crypto::KdfParams::fast_for_test();

        s.encrypt_folder(Some(&outer), "outer-pass-1", params).unwrap();
        assert!(s.encrypt_folder(Some(&inner), "inner-pass-1", params).is_err());
        assert!(!s.is_folder_encrypted(Some(&inner)));

        s.remove_folder_password(Some(&outer), "outer-pass-1").unwrap();
        s.encrypt_folder(Some(&inner), "inner-pass-1", params).unwrap();
        assert!(s.encrypt_folder(Some(&outer), "outer-pass-1", params).is_err());
        assert!(s.encrypt_folder(None, "root-pass-1", params).is_err());
        assert!(!s.is_folder_encrypted(Some(&outer)));
    }

    #[test]
    fn ce5_restore_idempotent_retry_keeps_trash_and_index_disjoint() {
        let lib = Lib::new("ce5-trash-disjoint");
        let mut s = lib.open();
        let f = s.create_folder("Folder", None).unwrap();
        let c1 = s.create_from_in(&doc_with("Child1", "one"), Some(&f)).unwrap();
        let c2 = s.create_from_in(&doc_with("Child2", "two"), Some(&f)).unwrap();
        s.list();
        s.delete(&f, None).unwrap();
        assert!(!s.index.contains_key(&f) && s.trash.contains_key(&f));

        let saved_f = s.trash[&f].clone();
        let saved_c1 = s.trash[&c1].clone();
        s.untrash(&f, None, None).unwrap();
        s.untrash(&c1, Some(f.clone()), None).unwrap();
        s.trash.insert(f.clone(), saved_f);
        s.trash.insert(c1.clone(), saved_c1);

        s.restore(&f).unwrap();
        assert!(s.index.contains_key(&f) && s.index.contains_key(&c1) && s.index.contains_key(&c2));
        assert!(!s.trash.contains_key(&f) && !s.trash.contains_key(&c1) && !s.trash.contains_key(&c2));

        let reopened = lib.open();
        assert!(reopened.index.contains_key(&f) && reopened.index.contains_key(&c1) && reopened.index.contains_key(&c2));
        assert!(reopened.trash.is_empty());
    }

    #[test]
    fn list_with_dirty_preserves_cached_parses_for_unchanged_files() {
        let lib = Lib::new("inc-list");
        let mut s = lib.open();
        for i in 0..10 {
            s.create_from(&doc_with(&format!("Note{i}"), &format!("body {i}"))).unwrap();
        }
        s.list();
        crate::vfs::write(lib.0.join("BrandNew.md"), "# BrandNew\n\nfresh\n").unwrap();
        DOC_READS.with(|n| n.set(0));
        let entries = s.list();
        assert!(entries.iter().any(|e| e.title == "BrandNew"));
        assert_eq!(DOC_READS.with(|n| n.get()), 1);
    }

}
