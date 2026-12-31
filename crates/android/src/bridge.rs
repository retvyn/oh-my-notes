use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use fdl_core::doc_stats;
use fdl_core::find;
use fdl_core::guides;
use fdl_core::markdown;
use fdl_core::model::{Block, Cover, Document, RichText};
use fdl_core::natural;
use fdl_core::paste::{self, Off};
use fdl_core::store::{
    DocKind, Entry, Store, TrashEntry, set_device_name, set_device_platform,
};
use fdl_core::table::{field, sample};
use serde::Serialize;

use crate::board_db;
use crate::rich;
use crate::schema::{
    BoardDto, BreadcrumbDto, DatabaseDto, DbMutationInput, DiffLineDto, EmptyTrashResult,
    EntriesResult, EntryDto, Envelope, ImportGuidesResult, InitResult, LibraryInfoDto,
    MermaidResultDto, PurgeOpResult, RestoreOpResult, RichDocumentDto, SaveRichDocumentInput,
    SavedAssetDto, SearchHitDto, TrashEntryDto, TrashOpResult, UpdateMetaInput, VersionDto,
};
use crate::sync_settings::{
    self, SaveSyncProfileInput, UpdateCoreSettingsInput, UpdateGlobalSyncInput,
};

const REQ_CACHE_CAP: usize = 128;

#[derive(Debug)]
pub struct BridgeError {
    pub code: &'static str,
    pub message: String,
}

impl BridgeError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn from_anyhow(err: anyhow::Error) -> Self {
        let msg = err.to_string();
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            return Self::new("io_error", format!("{msg} ({io})"));
        }
        let lower = msg.to_lowercase();
        let code = if lower.contains("不存在")
            || lower.contains("not found")
            || lower.contains("找不到")
            || lower.contains("回收站中没有")
        {
            "not_found"
        } else if lower.contains("锁定")
            || lower.contains("加密")
            || lower.contains("locked")
            || lower.contains("只能阅读")
        {
            "locked"
        } else if lower.contains("parse") || lower.contains("xml") || lower.contains("json") {
            "parse_error"
        } else {
            "internal"
        };
        Self::new(code, msg)
    }
}

pub type BridgeResult<T> = std::result::Result<T, BridgeError>;

#[derive(Default)]
struct ReqIdCache {
    entries: VecDeque<((String, String), String)>,
}

impl ReqIdCache {
    fn get(&mut self, method: &str, req_id: &str) -> Option<String> {
        let pos = self
            .entries
            .iter()
            .position(|((m, id), _)| m == method && id == req_id)?;
        let entry = self.entries.remove(pos)?;
        let val = entry.1.clone();
        self.entries.push_back(entry);
        Some(val)
    }

    fn put(&mut self, method: &str, req_id: &str, response: String) {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|((m, id), _)| m == method && id == req_id)
        {
            self.entries.remove(pos);
        } else if self.entries.len() >= REQ_CACHE_CAP {
            self.entries.pop_front();
        }
        self.entries
            .push_back(((method.to_string(), req_id.to_string()), response));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Default)]
pub struct BridgeState {
    store: Option<Store>,
    library_dir: Option<PathBuf>,
    app_data_dir: Option<PathBuf>,
    req_cache: ReqIdCache,
}

static ASYNC_OP_BUSY: AtomicBool = AtomicBool::new(false);
static RESTORE_BUSY: AtomicBool = AtomicBool::new(false);

struct AsyncOpGuard;

impl AsyncOpGuard {
    fn try_acquire() -> Option<Self> {
        ASYNC_OP_BUSY
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for AsyncOpGuard {
    fn drop(&mut self) {
        ASYNC_OP_BUSY.store(false, Ordering::Release);
    }
}

struct RestoreBusyGuard;

impl RestoreBusyGuard {
    fn acquire() -> Self {
        RESTORE_BUSY.store(true, Ordering::Release);
        Self
    }
}

impl Drop for RestoreBusyGuard {
    fn drop(&mut self) {
        RESTORE_BUSY.store(false, Ordering::Release);
    }
}

fn is_mutating_method(method: &str) -> bool {
    !matches!(
        method,
        "listEntries"
            | "listTrash"
            | "loadRichDocument"
            | "searchDocuments"
            | "exportMarkdown"
            | "listVersions"
            | "getVersionDiff"
            | "loadBoard"
            | "loadDatabase"
            | "renderMermaid"
            | "getLibraryInfo"
            | "getCoreSettings"
            | "syncGetOverview"
            | "syncExportBundle"
            | "backupList"
    )
}

fn folder_child_counts(all: &[Entry]) -> HashMap<&str, usize> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for e in all {
        if !e.meta.local()
            && !e.meta.attachment()
            && let Some(pid) = e.meta.parent.as_deref()
        {
            *counts.entry(pid).or_insert(0) += 1;
        }
    }
    counts
}

pub(crate) fn is_crypto_locked(store: &Store, id: &str) -> bool {
    (store.is_encrypted(id) || store.enclosing_vault(id).is_some()) && !store.is_unlocked(id)
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = std::fs::symlink_metadata(&p) {
            if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

static BRIDGE: OnceLock<Mutex<BridgeState>> = OnceLock::new();

fn lock_state() -> std::sync::MutexGuard<'static, BridgeState> {
    BRIDGE
        .get_or_init(|| Mutex::new(BridgeState::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn to_json<T: Serialize>(res: BridgeResult<T>) -> String {
    match res {
        Ok(data) => serde_json::to_string(&Envelope::ok(data)).unwrap_or_else(|e| {
            serde_json::to_string(&Envelope::err("internal", e.to_string())).unwrap_or_default()
        }),
        Err(err) => {
            serde_json::to_string(&Envelope::err(err.code, err.message)).unwrap_or_default()
        }
    }
}

pub fn error_json(code: &str, message: &str) -> String {
    serde_json::to_string(&Envelope::err(code, message)).unwrap_or_default()
}

fn kind_label(is_folder: bool, kind: DocKind) -> &'static str {
    if is_folder {
        "folder"
    } else {
        match kind {
            DocKind::Doc => "doc",
            DocKind::Board => "board",
            DocKind::Table => "table",
        }
    }
}

fn collapse_snippet(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = true;
    let mut count = 0;
    for c in raw.chars() {
        let ch = if c.is_whitespace() || c == '\u{fffc}' {
            ' '
        } else {
            c
        };
        if ch == ' ' {
            if !prev_space && count < max_chars {
                out.push(' ');
                count += 1;
            }
            prev_space = true;
        } else {
            if count >= max_chars {
                out.push('…');
                break;
            }
            out.push(ch);
            count += 1;
            prev_space = false;
        }
    }
    out.trim().to_string()
}

pub fn is_lossless_editable(doc: &Document) -> bool {
    markdown::losses(doc).is_empty()
}

fn entry_dto(store: &Store, e: &Entry, child_counts: &HashMap<&str, usize>) -> EntryDto {
    let is_folder = e.meta.folder.is_some();
    let kind = kind_label(is_folder, e.meta.kind).to_string();
    let read_only = !is_folder && e.meta.read_only_file();
    let crypto_locked = is_crypto_locked(store, &e.id);
    let locked = store.is_locked(&e.id) || crypto_locked;
    let cover_url = if crypto_locked {
        None
    } else {
        rich::quick_extract_cover_url(store, e)
    };
    let child_count = if is_folder {
        child_counts.get(e.id.as_str()).copied().unwrap_or(0)
    } else {
        0
    };
    let word_count = if is_folder || e.meta.kind != DocKind::Doc || crypto_locked {
        0
    } else {
        doc_stats::word_count(&e.body)
    };
    let snippet = if crypto_locked {
        String::new()
    } else {
        let raw_body = e.body.trim_start();
        let trimmed_body = raw_body
            .strip_prefix(e.title.as_str())
            .map(str::trim_start)
            .filter(|s| !s.is_empty())
            .unwrap_or(raw_body);
        collapse_snippet(trimmed_body, 140)
    };
    EntryDto {
        id: e.id.clone(),
        title: e.title.clone(),
        icon: e.icon.clone(),
        cover_url,
        is_folder,
        kind,
        markdown: e.meta.markdown,
        read_only,
        locked,
        pinned: e.meta.pinned,
        parent_id: e.meta.parent.clone(),
        rel: e.meta.rel.clone(),
        snippet,
        created: e.meta.created,
        modified: e.meta.modified,
        tags: if crypto_locked { Vec::new() } else { e.tags.clone() },
        child_count,
        word_count,
    }
}

fn trash_dto(t: &TrashEntry) -> TrashEntryDto {
    let is_folder = t.meta.folder.is_some();
    TrashEntryDto {
        id: t.id.clone(),
        title: t.title.clone(),
        is_folder,
        kind: kind_label(is_folder, t.meta.kind).to_string(),
        deleted: t.deleted,
        parent_id: t.meta.parent.clone(),
    }
}

fn extract_search_snippet(text: &str, range: std::ops::Range<usize>) -> String {
    let start = text[..range.start]
        .char_indices()
        .rev()
        .nth(24)
        .map_or(0, |(i, _)| i);
    let end = text[range.end..]
        .char_indices()
        .nth(48)
        .map_or(text.len(), |(i, _)| range.end + i);
    let mut s = collapse_snippet(&text[start..end], 120);
    if start > 0 && !s.starts_with('…') {
        s = format!("…{s}");
    }
    if end < text.len() && !s.ends_with('…') {
        s.push('…');
    }
    s
}

fn starter_markdown_doc(chinese: bool) -> Document {
    let (title, body) = if chinese {
        (
            "Markdown 随手记",
            "随时在平板或手机上捕捉灵光一现，支持纯正 Markdown 语法与 YAML Front-Matter 无损保留。\n\n- [ ] 在移动设备上快速记录灵感与会议纪要\n- [x] 点击底部工具栏或输入 `/` 快速插入各类内容块\n\n> 所有笔记均以开放文件格式安全存储在本机。\n\n```rust\nfn studio_ready() -> &'static str {\n    \"Oh My Notes — 本地优先，专注创作\"\n}\n```\n",
        )
    } else {
        (
            "Markdown Scratchpad",
            "Use this `.md` note for fast mobile capture and clean Markdown authoring.\n\n- [ ] Capture quick ideas on tablet or phone\n- [x] Tap formatting controls or type `/` for instant block insertion\n\n> Markdown notes preserve YAML front-matter across edits.\n\n```rust\nfn studio_ready() -> &'static str {\n    \"Oh My Notes — Local-First Craft\"\n}\n```\n",
        )
    };
    let blocks = paste::markdown_to_blocks(
        body,
        Off {
            file: true,
            ..Default::default()
        },
    );
    Document {
        title: RichText::plain(title),
        blocks,
        ..Default::default()
    }
}

impl BridgeState {
    #[cfg(test)]
    fn store(&self) -> BridgeResult<&Store> {
        self.store
            .as_ref()
            .ok_or_else(|| BridgeError::new("not_initialized", "Library has not been initialized"))
    }

    fn store_mut(&mut self) -> BridgeResult<&mut Store> {
        self.store
            .as_mut()
            .ok_or_else(|| BridgeError::new("not_initialized", "Library has not been initialized"))
    }

    pub fn init_library_localized(
        &mut self,
        library_dir: &str,
        app_data_dir: &str,
        device_name: &str,
        seed_if_empty: bool,
        chinese: bool,
        set_global_dirs: bool,
    ) -> BridgeResult<InitResult> {
        let lib_str = library_dir.trim();
        let app_str = app_data_dir.trim();
        if lib_str.is_empty() || app_str.is_empty() {
            return Err(BridgeError::new(
                "invalid_arg",
                "libraryDir and appDataDir must not be empty",
            ));
        }
        let raw_library_path = PathBuf::from(lib_str);
        let raw_app_data_path = PathBuf::from(app_str);
        for dir in [&raw_library_path, &raw_app_data_path] {
            std::fs::create_dir_all(dir)
                .map_err(|e| BridgeError::new("io_error", format!("{}: {e}", dir.display())))?;
        }
        let library_path = std::fs::canonicalize(&raw_library_path).map_err(|e| {
            BridgeError::new("io_error", format!("{}: {e}", raw_library_path.display()))
        })?;
        let app_data_path = std::fs::canonicalize(&raw_app_data_path).map_err(|e| {
            BridgeError::new("io_error", format!("{}: {e}", raw_app_data_path.display()))
        })?;
        let config_dir = app_data_path.join("config");
        let local_dir = app_data_path.join("local");
        let cache_dir = app_data_path.join("cache");
        for dir in [&config_dir, &local_dir, &cache_dir] {
            std::fs::create_dir_all(dir)
                .map_err(|e| BridgeError::new("io_error", format!("{}: {e}", dir.display())))?;
        }
        if set_global_dirs {
            fdl_core::app_dirs::set_android_dirs(config_dir, local_dir, cache_dir);
            set_device_platform("android");
            if !device_name.trim().is_empty() {
                set_device_name(device_name.trim());
            }
            Store::set_active_dir(&library_path);
        }
        let mut store =
            Store::open_library(library_path.clone()).map_err(BridgeError::from_anyhow)?;
        let mut entries = store.list();
        let mut seeded = false;
        if seed_if_empty && entries.is_empty() {
            let files: Vec<(&str, Cow<'_, [u8]>)> = guides::files(chinese)
                .into_iter()
                .map(|(n, b)| (n, Cow::Borrowed(b)))
                .collect();
            store
                .import_guides(&files, guides::folder_name(chinese))
                .map_err(BridgeError::from_anyhow)?;
            let showcase = rich::showcase_xml_document_localized(chinese);
            let showcase_id = store
                .create_from_in(&showcase, None)
                .map_err(BridgeError::from_anyhow)?;
            let _ = store.set_pinned(&showcase_id, true);
            let md_doc = starter_markdown_doc(chinese);
            store
                .create_markdown_in(&md_doc, "", None)
                .map_err(BridgeError::from_anyhow)?;
            let starter_board = rich::starter_board_scene_localized(chinese);
            let board_title = if chinese { "灵感画板" } else { "Studio Canvas" };
            let _ = store.create_board_in(board_title, &starter_board, None);
            let demo_base = sample::demo(field::now());
            let db_title = if chinese { "项目任务看板" } else { "Project Tracker" };
            let _ = store.create_table_in(db_title, &demo_base, None);
            entries = store.list();
            seeded = true;
        }
        let entry_count = entries.len();
        sync_settings::apply_saved_proxy(&app_data_path);
        self.req_cache.clear();
        self.store = Some(store);
        self.library_dir = Some(library_path.clone());
        self.app_data_dir = Some(app_data_path);
        Ok(InitResult {
            library_dir: library_path.to_string_lossy().into_owned(),
            seeded,
            entry_count,
        })
    }

    pub fn reload_store(&mut self, preserve_baselines: bool) -> BridgeResult<()> {
        let Some(lib) = self.library_dir.clone() else {
            return Ok(());
        };
        let store = Store::open_library(lib).map_err(BridgeError::from_anyhow)?;
        if preserve_baselines {
            if let Some(prev) = self.store.as_ref() {
                store.carry_baselines_from(prev);
            }
        } else {
            self.req_cache.clear();
        }
        self.store = Some(store);
        Ok(())
    }

    pub fn paths(&self) -> BridgeResult<(PathBuf, PathBuf)> {
        let lib = self
            .library_dir
            .clone()
            .ok_or_else(|| BridgeError::new("not_initialized", "Library has not been initialized"))?;
        let app = self
            .app_data_dir
            .clone()
            .ok_or_else(|| BridgeError::new("not_initialized", "App data dir not initialized"))?;
        Ok((lib, app))
    }

    pub fn init_library(
        &mut self,
        library_dir: &str,
        app_data_dir: &str,
        device_name: &str,
        seed_if_empty: bool,
        set_global_dirs: bool,
    ) -> BridgeResult<InitResult> {
        self.init_library_localized(
            library_dir,
            app_data_dir,
            device_name,
            seed_if_empty,
            false,
            set_global_dirs,
        )
    }

    pub fn list_entries_filtered(
        &mut self,
        folder_id: Option<&str>,
        query: Option<&str>,
        filter: Option<&str>,
    ) -> BridgeResult<EntriesResult> {
        let store = self.store_mut()?;
        let all = store.list();
        let by_id: HashMap<&str, &Entry> = all.iter().map(|e| (e.id.as_str(), e)).collect();

        let mut child_counts: HashMap<&str, usize> = HashMap::new();
        for e in &all {
            if !e.meta.local()
                && !e.meta.attachment()
                && let Some(pid) = e.meta.parent.as_deref()
            {
                *child_counts.entry(pid).or_insert(0) += 1;
            }
        }

        let folder_id = folder_id.map(str::trim).filter(|s| !s.is_empty());
        let query_str = query.map(str::trim).filter(|s| !s.is_empty());
        let filter_mode = filter.map(str::trim).unwrap_or("folder");

        let mut breadcrumbs = Vec::new();
        if let Some(fid) = folder_id {
            let mut chain = Vec::new();
            let mut cur = Some(fid);
            let mut hops = 0usize;
            while let Some(id) = cur {
                if hops >= 64 {
                    break;
                }
                hops += 1;
                if let Some(e) = by_id.get(id) {
                    chain.push(BreadcrumbDto {
                        id: Some(e.id.clone()),
                        title: e.title.clone(),
                    });
                    cur = e.meta.parent.as_deref();
                } else {
                    break;
                }
            }
            chain.reverse();
            breadcrumbs.push(BreadcrumbDto {
                id: None,
                title: "Library".to_string(),
            });
            breadcrumbs.extend(chain);
        } else {
            breadcrumbs.push(BreadcrumbDto {
                id: None,
                title: "Library".to_string(),
            });
        }

        let mut query_matcher = query_str.map(find::PlainMatcher::new);
        let mut filtered: Vec<&Entry> = Vec::new();
        for e in &all {
            if e.meta.local() || e.meta.attachment() {
                continue;
            }
            let keep = if let Some(m) = query_matcher.as_mut() {
                if is_crypto_locked(store, &e.id) {
                    false
                } else {
                    m.contains_str(&e.title)
                        || m.contains_str(&e.body)
                        || m.contains_str(&e.meta.rel)
                        || e.tags.iter().any(|t| m.contains_str(t))
                }
            } else {
                match filter_mode {
                    "pinned" => e.meta.pinned && e.meta.folder.is_none(),
                    "recent" => e.meta.folder.is_none(),
                    "boards" => e.meta.folder.is_none() && e.meta.kind == DocKind::Board,
                    "databases" => e.meta.folder.is_none() && e.meta.kind == DocKind::Table,
                    "docs" => e.meta.folder.is_none() && e.meta.kind == DocKind::Doc,
                    "all" => true,
                    _ => e.meta.parent.as_deref() == folder_id,
                }
            };
            if keep {
                filtered.push(e);
            }
        }

        if filter_mode == "recent" {
            filtered.sort_by(|a, b| {
                b.meta
                    .modified
                    .cmp(&a.meta.modified)
                    .then_with(|| natural::cmp(&a.title, &b.title))
            });
            filtered.truncate(40);
        } else {
            filtered.sort_by(|a, b| {
                b.meta
                    .pinned
                    .cmp(&a.meta.pinned)
                    .then_with(|| a.meta.folder.is_none().cmp(&b.meta.folder.is_none()))
                    .then_with(|| a.meta.place().cmp(&b.meta.place()))
                    .then_with(|| natural::cmp(&a.title, &b.title))
                    .then_with(|| a.id.cmp(&b.id))
            });
        }

        let entries = filtered
            .into_iter()
            .map(|e| entry_dto(store, e, &child_counts))
            .collect();
        Ok(EntriesResult {
            entries,
            breadcrumbs,
        })
    }

    pub fn list_trash(&mut self) -> BridgeResult<Vec<TrashEntryDto>> {
        let store = self.store_mut()?;
        Ok(store.list_trash().iter().map(trash_dto).collect())
    }

    fn find_entry<'a>(all: &'a [Entry], id: &str) -> BridgeResult<&'a Entry> {
        all.iter()
            .find(|e| e.id == id)
            .ok_or_else(|| BridgeError::new("not_found", format!("Entry {id} not found")))
    }

    pub fn load_rich_document(&mut self, id: &str) -> BridgeResult<RichDocumentDto> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
        }
        let all = store.list();
        let entry = Self::find_entry(&all, id)?.clone();
        if entry.meta.folder.is_some() {
            return Err(BridgeError::new("invalid_arg", format!("{id} is a folder")));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        let doc = store
            .load_for_edit(id, false)
            .map_err(BridgeError::from_anyhow)?;
        Ok(rich::document_to_rich_dto(store, &all, &entry, &doc))
    }

    pub fn save_rich_document(
        &mut self,
        input: SaveRichDocumentInput,
    ) -> BridgeResult<RichDocumentDto> {
        let id = input.id.clone();
        let store = self.store_mut()?;
        if !store.has(&id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
        }
        if store.is_locked(&id) {
            return Err(BridgeError::new("locked", "Document is locked"));
        }
        if store.kind(&id) != DocKind::Doc || store.is_read_only_file(&id) {
            return Err(BridgeError::new(
                "invalid_arg",
                "Document format is read-only",
            ));
        }
        if is_crypto_locked(store, &id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        let existing = store.load(&id).map_err(BridgeError::from_anyhow)?;
        let updated = rich::apply_rich_input(&existing, &input);
        store
            .save_editor(&id, &updated)
            .map_err(BridgeError::from_anyhow)?;
        self.load_rich_document(&id)
    }

    pub fn update_document_meta(
        &mut self,
        input: UpdateMetaInput,
    ) -> BridgeResult<RichDocumentDto> {
        let id = input.id.clone();
        let store = self.store_mut()?;
        if !store.has(&id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
        }
        if store.is_locked(&id) {
            return Err(BridgeError::new("locked", "Document is locked"));
        }
        if is_crypto_locked(store, &id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        if store.kind(&id) != DocKind::Doc || store.is_read_only_file(&id) {
            return Err(BridgeError::new(
                "invalid_arg",
                "Document format does not support cover metadata",
            ));
        }
        let mut doc = store.load(&id).map_err(BridgeError::from_anyhow)?;
        if let Some(t) = input.title {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                doc.title = RichText::plain(trimmed);
            }
        }
        if input.clear_icon {
            doc.icon = None;
        } else if let Some(ic) = input.icon {
            doc.icon = (!ic.trim().is_empty()).then_some(ic);
        }
        if input.clear_cover {
            doc.cover = None;
        } else if let Some(src) = input.cover_src {
            let trimmed = src.trim();
            if trimmed.is_empty() {
                doc.cover = None;
            } else {
                let prev = doc.cover.as_ref();
                doc.cover = Some(Cover {
                    src: trimmed.to_string(),
                    x: input.cover_x.unwrap_or_else(|| prev.map_or(0., |c| c.x)),
                    y: input.cover_y.unwrap_or_else(|| prev.map_or(0., |c| c.y)),
                });
            }
        } else if let Some(ref mut c) = doc.cover {
            if let Some(x) = input.cover_x {
                c.x = x;
            }
            if let Some(y) = input.cover_y {
                c.y = y;
            }
        }
        store
            .save_editor(&id, &doc)
            .map_err(BridgeError::from_anyhow)?;
        self.load_rich_document(&id)
    }

    pub fn save_document(
        &mut self,
        id: &str,
        title: &str,
        markdown_body: &str,
    ) -> BridgeResult<RichDocumentDto> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
        }
        if store.is_locked(id) {
            return Err(BridgeError::new("locked", "Document is locked"));
        }
        if store.kind(id) != DocKind::Doc || store.is_read_only_file(id) {
            return Err(BridgeError::new(
                "invalid_arg",
                "Document format is read-only",
            ));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }

        let current_doc = store.load(id).map_err(BridgeError::from_anyhow)?;
        let is_md = store.is_markdown(id);
        if !is_md && !is_lossless_editable(&current_doc) {
            return Err(BridgeError::new(
                "invalid_arg",
                "Rich XML note cannot be overwritten via plain Markdown; use rich editor",
            ));
        }

        let trimmed_title = title.trim();
        let new_doc = if is_md {
            let front = store.front_matter_of(id);
            let full = if front.is_empty() {
                markdown_body.to_string()
            } else if front.ends_with('\n') {
                format!("{front}{markdown_body}")
            } else {
                format!("{front}\n{markdown_body}")
            };
            let base = store
                .file_path(id)
                .and_then(|p| p.parent().map(Path::to_path_buf));
            let mut parsed = markdown::parse_file(&full, trimmed_title, base.as_deref());
            parsed.icon = current_doc.icon.clone();
            if parsed.props.as_deref().is_none_or(|s| s.is_empty()) {
                parsed.props = current_doc.props.clone();
            }
            parsed
        } else {
            let mut updated = current_doc;
            updated.title = RichText::plain(trimmed_title);
            let blocks = paste::markdown_to_blocks(
                markdown_body,
                Off {
                    file: true,
                    ..Default::default()
                },
            );
            updated.blocks = if blocks.is_empty() {
                vec![Block::text("")]
            } else {
                blocks
            };
            updated
        };

        store
            .save_editor(id, &new_doc)
            .map_err(BridgeError::from_anyhow)?;
        self.load_rich_document(id)
    }

    pub fn create_rich_document(
        &mut self,
        title: &str,
        parent_id: Option<&str>,
        is_markdown: bool,
        initial_markdown: Option<&str>,
        icon: Option<&str>,
        cover_src: Option<&str>,
    ) -> BridgeResult<RichDocumentDto> {
        let id = self.create_doc_internal(
            title,
            parent_id,
            is_markdown,
            initial_markdown,
            icon,
            cover_src,
        )?;
        self.load_rich_document(&id)
    }

    fn create_doc_internal(
        &mut self,
        title: &str,
        parent_id: Option<&str>,
        is_markdown: bool,
        initial_markdown: Option<&str>,
        icon: Option<&str>,
        cover_src: Option<&str>,
    ) -> BridgeResult<String> {
        let store = self.store_mut()?;
        let parent = parent_id.map(str::trim).filter(|s| !s.is_empty());
        let clean_title = match title.trim() {
            "" => "Untitled",
            t => t,
        };
        let blocks = match initial_markdown {
            Some(md) if !md.is_empty() => paste::markdown_to_blocks(
                md,
                Off {
                    file: true,
                    ..Default::default()
                },
            ),
            _ => vec![Block::text("")],
        };
        let blocks = if blocks.is_empty() {
            vec![Block::text("")]
        } else {
            blocks
        };
        let cover = cover_src
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|src| Cover {
                src: src.to_string(),
                x: 0.,
                y: 0.,
            });
        let doc = Document {
            title: RichText::plain(clean_title),
            icon: icon.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
            cover,
            blocks,
            ..Default::default()
        };
        if is_markdown {
            store
                .create_markdown_in(&doc, "", parent)
                .map_err(BridgeError::from_anyhow)
        } else {
            store
                .create_from_in(&doc, parent)
                .map_err(BridgeError::from_anyhow)
        }
    }

    pub fn create_folder(&mut self, title: &str, parent_id: Option<&str>) -> BridgeResult<EntryDto> {
        let clean = title.trim();
        if clean.is_empty() {
            return Err(BridgeError::new(
                "invalid_arg",
                "Folder name cannot be empty",
            ));
        }
        let parent = parent_id.map(str::trim).filter(|s| !s.is_empty());
        let store = self.store_mut()?;
        let id = store
            .create_folder(clean, parent)
            .map_err(BridgeError::from_anyhow)?;
        let all = store.list();
        let entry = Self::find_entry(&all, &id)?;
        let counts = folder_child_counts(&all);
        Ok(entry_dto(store, entry, &counts))
    }

    pub fn rename_entry(&mut self, id: &str, new_title: &str) -> BridgeResult<EntryDto> {
        let clean = new_title.trim();
        if clean.is_empty() {
            return Err(BridgeError::new("invalid_arg", "Title cannot be empty"));
        }
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new("not_found", format!("Entry {id} not found")));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted entry is locked"));
        }
        store.rename(id, clean).map_err(BridgeError::from_anyhow)?;
        let all = store.list();
        let entry = Self::find_entry(&all, id)?;
        let counts = folder_child_counts(&all);
        Ok(entry_dto(store, entry, &counts))
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) -> BridgeResult<EntryDto> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new("not_found", format!("Entry {id} not found")));
        }
        store
            .set_pinned(id, pinned)
            .map_err(BridgeError::from_anyhow)?;
        let all = store.list();
        let entry = Self::find_entry(&all, id)?;
        let counts = folder_child_counts(&all);
        Ok(entry_dto(store, entry, &counts))
    }

    pub fn duplicate_entry(&mut self, id: &str, new_title: Option<&str>) -> BridgeResult<EntryDto> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new("not_found", format!("Entry {id} not found")));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted entry is locked"));
        }
        let all = store.list();
        let old = Self::find_entry(&all, id)?;
        let title = new_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} Copy", old.title));
        let new_id = store
            .duplicate(id, &title)
            .map_err(BridgeError::from_anyhow)?;
        let all = store.list();
        let entry = Self::find_entry(&all, &new_id)?;
        let counts = folder_child_counts(&all);
        Ok(entry_dto(store, entry, &counts))
    }

    pub fn trash_entry(&mut self, id: &str) -> BridgeResult<TrashOpResult> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new("not_found", format!("Entry {id} not found")));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted entry is locked"));
        }
        store.delete(id, None).map_err(BridgeError::from_anyhow)?;
        Ok(TrashOpResult {
            id: id.to_string(),
            trashed: true,
        })
    }

    pub fn restore_trash(&mut self, id: &str) -> BridgeResult<RestoreOpResult> {
        let store = self.store_mut()?;
        let moved_to_root = store.restore(id).map_err(BridgeError::from_anyhow)?;
        Ok(RestoreOpResult {
            id: id.to_string(),
            restored: true,
            moved_to_root,
        })
    }

    pub fn purge_trash(&mut self, id: &str) -> BridgeResult<PurgeOpResult> {
        let store = self.store_mut()?;
        store.purge(id).map_err(BridgeError::from_anyhow)?;
        Ok(PurgeOpResult {
            id: id.to_string(),
            purged: true,
        })
    }

    pub fn empty_trash(&mut self) -> BridgeResult<EmptyTrashResult> {
        let store = self.store_mut()?;
        let ids: Vec<String> = store.list_trash().into_iter().map(|t| t.id).collect();
        let count = ids.len();
        if !ids.is_empty() {
            store.purge_many(&ids).map_err(BridgeError::from_anyhow)?;
        }
        Ok(EmptyTrashResult {
            purged_count: count,
        })
    }

    pub fn search_documents(&mut self, query: &str) -> BridgeResult<Vec<SearchHitDto>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let mut matcher = find::PlainMatcher::new(q);
        let store = self.store_mut()?;
        let all = store.list();
        let mut hits = Vec::new();
        let mut title_matches = Vec::new();
        let mut body_matches = Vec::new();
        for e in all {
            if e.meta.local() || e.meta.attachment() || is_crypto_locked(store, &e.id) {
                continue;
            }
            let is_folder = e.meta.folder.is_some();
            title_matches.clear();
            matcher.find_str_into(&e.title, find::MAX_HITS, &mut title_matches);

            let body_text: &str = &e.body;
            body_matches.clear();
            matcher.find_str_into(body_text, find::MAX_HITS, &mut body_matches);

            let total = title_matches.len() + body_matches.len();
            if total == 0 {
                continue;
            }
            let snippet = if let Some(first) = body_matches.first() {
                extract_search_snippet(body_text, first.clone())
            } else {
                collapse_snippet(body_text, 120)
            };
            hits.push(SearchHitDto {
                id: e.id,
                title: e.title,
                icon: e.icon,
                is_folder,
                kind: kind_label(is_folder, e.meta.kind).to_string(),
                rel: e.meta.rel,
                snippet,
                match_count: total,
            });
        }
        hits.sort_by(|a, b| {
            b.match_count
                .cmp(&a.match_count)
                .then_with(|| natural::cmp(&a.title, &b.title))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(hits)
    }

    pub fn export_markdown(&mut self, id: &str) -> BridgeResult<String> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        let doc = store.load(id).map_err(BridgeError::from_anyhow)?;
        let opts = markdown::Options {
            library_dir: Some(store.top_dir()),
            ..Default::default()
        };
        let body = markdown::write_file_with(&doc, "", &opts).text;
        let title = doc.title.text.trim();
        if title.is_empty() || body.starts_with("# ") {
            Ok(body)
        } else {
            Ok(format!("# {title}\n\n{body}"))
        }
    }

    pub fn list_versions(&mut self, id: &str) -> BridgeResult<Vec<VersionDto>> {
        let store = self.store_mut()?;
        board_db::list_versions(store, id)
    }

    pub fn get_version_diff(&mut self, id: &str, name: &str) -> BridgeResult<Vec<DiffLineDto>> {
        let store = self.store_mut()?;
        board_db::get_version_diff(store, id, name)
    }

    pub fn restore_version(&mut self, id: &str, name: &str) -> BridgeResult<RichDocumentDto> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
        }
        if store.is_locked(id) {
            return Err(BridgeError::new("locked", "Document is locked"));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        let restored = store
            .restore_version(id, name)
            .map_err(BridgeError::from_anyhow)?;
        if store.kind(id) != DocKind::Table {
            store.save(id, &restored).map_err(BridgeError::from_anyhow)?;
        }
        self.load_rich_document(id)
    }

    pub fn save_version_now(
        &mut self,
        id: &str,
        label: Option<&str>,
    ) -> BridgeResult<Vec<VersionDto>> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
        }
        if is_crypto_locked(store, id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        store
            .save_version_now(id)
            .map_err(BridgeError::from_anyhow)?;
        let versions = store.versions(id);
        if let (Some(lbl), Some(first)) = (
            label.map(str::trim).filter(|s| !s.is_empty()),
            versions.first(),
        ) {
            let _ = store.set_version_label(id, &first.name, Some(lbl));
        }
        board_db::list_versions(store, id)
    }

    pub fn create_board(
        &mut self,
        title: &str,
        parent_id: Option<&str>,
        initial_scene_json: Option<&str>,
    ) -> BridgeResult<BoardDto> {
        let store = self.store_mut()?;
        board_db::create_board(store, title, parent_id, initial_scene_json)
    }

    pub fn load_board(&mut self, id: &str) -> BridgeResult<BoardDto> {
        let store = self.store_mut()?;
        let all = store.list();
        let entry = Self::find_entry(&all, id)?.clone();
        board_db::load_board(store, &entry)
    }

    pub fn save_board(
        &mut self,
        id: &str,
        title: &str,
        scene_json: &str,
    ) -> BridgeResult<BoardDto> {
        let store = self.store_mut()?;
        board_db::save_board(store, id, title, scene_json)
    }

    pub fn create_database(
        &mut self,
        title: &str,
        parent_id: Option<&str>,
        template: Option<&str>,
    ) -> BridgeResult<DatabaseDto> {
        let store = self.store_mut()?;
        board_db::create_database(store, title, parent_id, template)
    }

    pub fn load_database(&mut self, id: &str) -> BridgeResult<DatabaseDto> {
        let store = self.store_mut()?;
        board_db::load_database(store, id)
    }

    pub fn mutate_database(
        &mut self,
        id: &str,
        mutation: DbMutationInput,
    ) -> BridgeResult<DatabaseDto> {
        let store = self.store_mut()?;
        board_db::mutate_database(store, id, mutation)
    }

    pub fn save_asset(
        &mut self,
        file_name: &str,
        base64_data: &str,
    ) -> BridgeResult<SavedAssetDto> {
        let store = self.store_mut()?;
        board_db::save_asset(store, file_name, base64_data)
    }

    pub fn import_guides(&mut self, chinese: bool) -> BridgeResult<ImportGuidesResult> {
        let store = self.store_mut()?;
        let files: Vec<(&str, Cow<'_, [u8]>)> = guides::files(chinese)
            .into_iter()
            .map(|(n, b)| (n, Cow::Borrowed(b)))
            .collect();
        let folder_name = guides::folder_name(chinese).to_string();
        let folder_id = store
            .import_guides(&files, &folder_name)
            .map_err(BridgeError::from_anyhow)?;
        let entry_count = store.list().len();
        Ok(ImportGuidesResult {
            folder_id,
            folder_name,
            entry_count,
        })
    }

    pub fn get_library_info(&mut self) -> BridgeResult<LibraryInfoDto> {
        let library_dir = self
            .library_dir
            .clone()
            .ok_or_else(|| BridgeError::new("not_initialized", "Library has not been initialized"))?;
        let store = self.store_mut()?;
        let all = store.list();
        let mut note_count = 0usize;
        let mut board_count = 0usize;
        let mut database_count = 0usize;
        let mut folder_count = 0usize;
        for entry in &all {
            if entry.meta.folder.is_some() {
                folder_count += 1;
            } else {
                match entry.meta.kind {
                    DocKind::Doc => note_count += 1,
                    DocKind::Board => board_count += 1,
                    DocKind::Table => database_count += 1,
                }
            }
        }
        let trash_count = store.list_trash().len();
        let total_bytes = dir_size_bytes(&library_dir);
        Ok(LibraryInfoDto {
            library_dir: library_dir.to_string_lossy().into_owned(),
            note_count,
            board_count,
            database_count,
            folder_count,
            trash_count,
            total_bytes,
        })
    }

    pub fn dispatch(&mut self, method: &str, args: &serde_json::Value) -> String {
        if RESTORE_BUSY.load(Ordering::Acquire) && is_mutating_method(method) {
            return error_json("busy", "A backup restore is currently in progress");
        }
        let req_id = args
            .get("_reqId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(rid) = req_id
            && let Some(cached) = self.req_cache.get(method, rid)
        {
            return cached;
        }
        let res = self.dispatch_inner(method, args);
        if let Some(rid) = req_id
            && res.starts_with("{\"ok\":true")
        {
            self.req_cache.put(method, rid, res.clone());
        }
        res
    }

    fn dispatch_inner(&mut self, method: &str, args: &serde_json::Value) -> String {
        let s = |k: &str| args.get(k).and_then(|v| v.as_str());
        let b = |k: &str, default: bool| args.get(k).and_then(|v| v.as_bool()).unwrap_or(default);
        match method {
            "initLibrary" => to_json(self.init_library_localized(
                s("libraryDir").unwrap_or_default(),
                s("appDataDir").unwrap_or_default(),
                s("deviceName").unwrap_or("Android"),
                b("seedIfEmpty", true),
                b("chinese", false),
                true,
            )),
            "listEntries" => to_json(self.list_entries_filtered(
                s("folderId"),
                s("query"),
                s("filter"),
            )),
            "listTrash" => to_json(self.list_trash()),
            "loadRichDocument" => to_json(self.load_rich_document(s("id").unwrap_or_default())),
            "saveDocument" => to_json(self.save_document(
                s("id").unwrap_or_default(),
                s("title").unwrap_or_default(),
                s("markdownBody").unwrap_or_default(),
            )),
            "saveRichDocument" => {
                match serde_json::from_value::<SaveRichDocumentInput>(args.clone()) {
                    Ok(input) => to_json(self.save_rich_document(input)),
                    Err(e) => error_json("invalid_arg", &e.to_string()),
                }
            }
            "updateDocumentMeta" => {
                match serde_json::from_value::<UpdateMetaInput>(args.clone()) {
                    Ok(input) => to_json(self.update_document_meta(input)),
                    Err(e) => error_json("invalid_arg", &e.to_string()),
                }
            }
            "createRichDocument" => to_json(self.create_rich_document(
                s("title").unwrap_or_default(),
                s("parentId"),
                b("markdown", false),
                s("initialMarkdown"),
                s("icon"),
                s("coverSrc"),
            )),
            "createFolder" => {
                to_json(self.create_folder(s("title").unwrap_or_default(), s("parentId")))
            }
            "renameEntry" => to_json(self.rename_entry(
                s("id").unwrap_or_default(),
                s("newTitle").unwrap_or_default(),
            )),
            "setPinned" => {
                to_json(self.set_pinned(s("id").unwrap_or_default(), b("pinned", false)))
            }
            "duplicateEntry" => {
                to_json(self.duplicate_entry(s("id").unwrap_or_default(), s("newTitle")))
            }
            "trashEntry" => to_json(self.trash_entry(s("id").unwrap_or_default())),
            "restoreTrash" => to_json(self.restore_trash(s("id").unwrap_or_default())),
            "purgeTrash" => to_json(self.purge_trash(s("id").unwrap_or_default())),
            "emptyTrash" => to_json(self.empty_trash()),
            "searchDocuments" => to_json(self.search_documents(s("query").unwrap_or_default())),
            "exportMarkdown" => to_json(self.export_markdown(s("id").unwrap_or_default())),
            "listVersions" => to_json(self.list_versions(s("id").unwrap_or_default())),
            "getVersionDiff" => to_json(self.get_version_diff(
                s("id").unwrap_or_default(),
                s("name").unwrap_or_default(),
            )),
            "restoreVersion" => to_json(self.restore_version(
                s("id").unwrap_or_default(),
                s("name").unwrap_or_default(),
            )),
            "saveVersionNow" => {
                to_json(self.save_version_now(s("id").unwrap_or_default(), s("label")))
            }
            "createBoard" => to_json(self.create_board(
                s("title").unwrap_or_default(),
                s("parentId"),
                s("initialSceneJson"),
            )),
            "loadBoard" => to_json(self.load_board(s("id").unwrap_or_default())),
            "saveBoard" => to_json(self.save_board(
                s("id").unwrap_or_default(),
                s("title").unwrap_or_default(),
                s("sceneJson").unwrap_or_default(),
            )),
            "createDatabase" => to_json(self.create_database(
                s("title").unwrap_or_default(),
                s("parentId"),
                s("template"),
            )),
            "loadDatabase" => to_json(self.load_database(s("id").unwrap_or_default())),
            "mutateDatabase" => {
                let id = s("id").unwrap_or_default();
                let mutation_val = args.get("mutation").cloned().unwrap_or(args.clone());
                match serde_json::from_value::<DbMutationInput>(mutation_val) {
                    Ok(m) => to_json(self.mutate_database(id, m)),
                    Err(e) => error_json("invalid_arg", &e.to_string()),
                }
            }
            "renderMermaid" => {
                let width = args
                    .get("width")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(680.) as f32;
                to_json::<MermaidResultDto>(board_db::render_mermaid(
                    s("source").unwrap_or_default(),
                    b("dark", false),
                    width,
                ))
            }
            "saveAsset" => to_json(self.save_asset(
                s("fileName").unwrap_or_default(),
                s("base64").unwrap_or_default(),
            )),
            "importGuides" => to_json(self.import_guides(b("chinese", false))),
            "getLibraryInfo" => to_json(self.get_library_info()),
            "getCoreSettings" => {
                let res = self.paths().and_then(|(_, app)| {
                    let store = self.store_mut()?;
                    Ok(sync_settings::get_core_settings(store, &app))
                });
                to_json(res)
            }
            "updateCoreSettings" => {
                match serde_json::from_value::<UpdateCoreSettingsInput>(args.clone()) {
                    Ok(input) => {
                        let res = self.paths().and_then(|(_, app)| {
                            let store = self.store_mut()?;
                            sync_settings::update_core_settings(store, &app, input)
                        });
                        to_json(res)
                    }
                    Err(e) => error_json("invalid_arg", &e.to_string()),
                }
            }
            "clearHistory" => {
                let res = self.paths().and_then(|(_, app)| {
                    let store = self.store_mut()?;
                    sync_settings::clear_history(store, &app)
                });
                to_json(res)
            }
            "syncGetOverview" => {
                let res = self
                    .paths()
                    .and_then(|(lib, app)| sync_settings::sync_get_overview(&lib, &app));
                to_json(res)
            }
            "syncSaveProfile" => {
                match serde_json::from_value::<SaveSyncProfileInput>(args.clone()) {
                    Ok(input) => {
                        let res = self.paths().and_then(|(lib, app)| {
                            sync_settings::sync_save_profile(&lib, &app, input)
                        });
                        to_json(res)
                    }
                    Err(e) => error_json("invalid_arg", &e.to_string()),
                }
            }
            "syncToggleProfile" => {
                let id = s("id").unwrap_or_default().to_string();
                let enabled = b("enabled", true);
                let res = self.paths().and_then(|(lib, app)| {
                    sync_settings::sync_toggle_profile(&lib, &app, &id, enabled)
                });
                to_json(res)
            }
            "syncDeleteProfile" => {
                let id = s("id").unwrap_or_default().to_string();
                let res = self.paths().and_then(|(lib, app)| {
                    sync_settings::sync_delete_profile(&lib, &app, &id)
                });
                to_json(res)
            }
            "syncUpdateGlobalSettings" => {
                match serde_json::from_value::<UpdateGlobalSyncInput>(args.clone()) {
                    Ok(input) => {
                        let res = self.paths().and_then(|(lib, app)| {
                            sync_settings::sync_update_global_settings(&lib, &app, input)
                        });
                        to_json(res)
                    }
                    Err(e) => error_json("invalid_arg", &e.to_string()),
                }
            }
            "syncExportBundle" => {
                let include_secrets = b("includeSecrets", true);
                let passphrase = s("passphrase").map(str::to_string);
                let res = self.paths().and_then(|(_, app)| {
                    sync_settings::sync_export_bundle(&app, include_secrets, passphrase.as_deref())
                });
                to_json(res)
            }
            "syncImportBundle" => {
                let payload = s("payload").unwrap_or_default().to_string();
                let passphrase = s("passphrase").map(str::to_string);
                let res = self.paths().and_then(|(lib, app)| {
                    sync_settings::sync_import_bundle(&lib, &app, &payload, passphrase.as_deref())
                });
                to_json(res)
            }
            "backupList" => {
                let res = self
                    .paths()
                    .and_then(|(_, app)| sync_settings::backup_list(&app));
                to_json(res)
            }
            "backupDelete" => {
                let file_name = s("fileName").unwrap_or_default().to_string();
                let res = self
                    .paths()
                    .and_then(|(_, app)| sync_settings::backup_delete(&app, &file_name));
                to_json(res)
            }
            other => error_json("invalid_arg", &format!("Unknown RPC method: {other}")),
        }
    }
}

fn dispatch_unlocked(method: &str, args: &serde_json::Value) -> Option<String> {
    let s = |k: &str| args.get(k).and_then(|v| v.as_str());
    let b = |k: &str, default: bool| args.get(k).and_then(|v| v.as_bool()).unwrap_or(default);
    let get_paths = || -> BridgeResult<(PathBuf, PathBuf)> {
        let state = lock_state();
        state.paths()
    };
    match method {
        "syncTestProfile" => {
            let id = s("id").unwrap_or_default().to_string();
            let res = get_paths().and_then(|(_, app)| sync_settings::sync_test_profile(&app, &id));
            Some(to_json(res))
        }
        "listVersions" => {
            let id = s("id").unwrap_or_default().to_string();
            let res = (|| -> BridgeResult<Vec<VersionDto>> {
                let (lib, app, doc_rel, mut local_versions) = {
                    let mut state = lock_state();
                    let (lib, app) = state.paths()?;
                    let store = state.store_mut()?;
                    let local_versions = board_db::list_versions(store, &id)?;
                    let doc_rel = store
                        .file_path(&id)
                        .and_then(|p| p.strip_prefix(&lib).ok().map(|r| r.to_string_lossy().replace('\\', "/")))
                        .or_else(|| store.list().into_iter().find(|e| e.id == id).map(|e| e.meta.rel))
                        .unwrap_or_default();
                    (lib, app, doc_rel, local_versions)
                };
                if let Ok(remote) = sync_settings::list_remote_versions(&lib, &app, &id, &doc_rel) {
                    let local_ms: std::collections::HashSet<u64> =
                        local_versions.iter().map(|v| v.ms).collect();
                    for rv in remote {
                        if rv.local_available && local_ms.contains(&rv.ms) {
                            continue;
                        }
                        let label = match rv.label {
                            Some(ref l) if !l.trim().is_empty() => {
                                format!("{} · {}", l.trim(), rv.backend_name)
                            }
                            _ => rv.backend_name.clone(),
                        };
                        local_versions.push(VersionDto {
                            name: format!("{}{}", sync_settings::STORAGE_VERSION_PREFIX, rv.id),
                            ms: rv.ms,
                            size: rv.size,
                            label: Some(label),
                        });
                    }
                    local_versions.sort_by(|a, b| b.ms.cmp(&a.ms).then_with(|| b.name.cmp(&a.name)));
                }
                Ok(local_versions)
            })();
            Some(to_json(res))
        }
        "getVersionDiff" => {
            let id = s("id").unwrap_or_default().to_string();
            let name = s("name").unwrap_or_default().to_string();
            let remote_id = name.strip_prefix(sync_settings::STORAGE_VERSION_PREFIX)?.to_string();
            let res = (|| -> BridgeResult<Vec<DiffLineDto>> {
                let (lib, app, doc_rel, cur_text, is_md) = {
                    let mut state = lock_state();
                    let (lib, app) = state.paths()?;
                    let store = state.store_mut()?;
                    if !store.has(&id) {
                        return Err(BridgeError::new("not_found", format!("Document {id} not found")));
                    }
                    if is_crypto_locked(store, &id) {
                        return Err(BridgeError::new("locked", "Encrypted document is locked"));
                    }
                    if store.kind(&id) == DocKind::Table {
                        return Err(BridgeError::new(
                            "invalid_arg",
                            "Binary database versions cannot be text-diffed",
                        ));
                    }
                    let doc_rel = store
                        .file_path(&id)
                        .and_then(|p| p.strip_prefix(&lib).ok().map(|r| r.to_string_lossy().replace('\\', "/")))
                        .or_else(|| store.list().into_iter().find(|e| e.id == id).map(|e| e.meta.rel))
                        .unwrap_or_default();
                    let is_md = store.is_markdown(&id);
                    let cur_path = store
                        .file_path(&id)
                        .ok_or_else(|| BridgeError::new("not_found", format!("Document {id} file not found")))?;
                    let cur_text = std::fs::read_to_string(&cur_path)
                        .map_err(|e| BridgeError::new("io_error", format!("Read current doc: {e}")))?;
                    (lib, app, doc_rel, cur_text, is_md)
                };
                let bytes =
                    sync_settings::fetch_remote_version_bytes(&lib, &app, &id, &doc_rel, &remote_id)?;
                if fdl_core::doc_crypto::is_encrypted_bytes(&bytes) {
                    return Err(BridgeError::new(
                        "locked",
                        "Encrypted remote version cannot be diffed in plain text",
                    ));
                }
                let old_text = String::from_utf8(bytes)
                    .map_err(|e| BridgeError::new("invalid_arg", format!("Invalid UTF-8 version: {e}")))?;
                let lines = fdl_core::diff::diff(&old_text, &cur_text, is_md);
                Ok(lines
                    .into_iter()
                    .map(|l| DiffLineDto {
                        kind: match l.kind {
                            fdl_core::diff::Kind::Same => "same".to_string(),
                            fdl_core::diff::Kind::Added => "added".to_string(),
                            fdl_core::diff::Kind::Removed => "removed".to_string(),
                        },
                        text: l.text,
                    })
                    .collect())
            })();
            Some(to_json(res))
        }
        "restoreVersion" => {
            let id = s("id").unwrap_or_default().to_string();
            let name = s("name").unwrap_or_default().to_string();
            let remote_id = name.strip_prefix(sync_settings::STORAGE_VERSION_PREFIX)?.to_string();
            if RESTORE_BUSY.load(Ordering::Acquire) {
                return Some(error_json("busy", "A backup restore is currently in progress"));
            }
            let res = (|| -> BridgeResult<RichDocumentDto> {
                let (lib, app, doc_rel, doc_kind) = {
                    let mut state = lock_state();
                    let (lib, app) = state.paths()?;
                    let store = state.store_mut()?;
                    if !store.has(&id) {
                        return Err(BridgeError::new("not_found", format!("Document {id} not found")));
                    }
                    if store.is_locked(&id) {
                        return Err(BridgeError::new("locked", "Document is locked"));
                    }
                    if is_crypto_locked(store, &id) {
                        return Err(BridgeError::new("locked", "Encrypted document is locked"));
                    }
                    let doc_rel = store
                        .file_path(&id)
                        .and_then(|p| p.strip_prefix(&lib).ok().map(|r| r.to_string_lossy().replace('\\', "/")))
                        .or_else(|| store.list().into_iter().find(|e| e.id == id).map(|e| e.meta.rel))
                        .unwrap_or_default();
                    let doc_kind = store.kind(&id);
                    (lib, app, doc_rel, doc_kind)
                };
                let bytes =
                    sync_settings::fetch_remote_version_bytes(&lib, &app, &id, &doc_rel, &remote_id)?;
                if fdl_core::doc_crypto::is_encrypted_bytes(&bytes) {
                    return Err(BridgeError::new(
                        "locked",
                        "Encrypted remote version cannot be restored directly",
                    ));
                }
                if doc_kind == DocKind::Table {
                    if !bytes.starts_with(b"SQLite format 3\0") {
                        return Err(BridgeError::new("invalid_arg", "Remote version is not a valid SQLite database"));
                    }
                    let mut state = lock_state();
                    let store = state.store_mut()?;
                    if !store.has(&id) {
                        return Err(BridgeError::new("not_found", format!("Document {id} not found")));
                    }
                    if store.is_locked(&id) || is_crypto_locked(store, &id) {
                        return Err(BridgeError::new("locked", "Document is locked"));
                    }
                    let target = store
                        .file_path(&id)
                        .ok_or_else(|| BridgeError::new("not_found", format!("Database {id} file not found")))?;
                    let _ = store.save_version_now(&id);
                    let tmp = target.with_extension(format!("sqlite.restore.tmp.{}", std::process::id()));
                    std::fs::write(&tmp, &bytes)
                        .map_err(|e| BridgeError::new("io_error", format!("Write restored database: {e}")))?;
                    if let Err(e) = std::fs::rename(&tmp, &target) {
                        let _ = std::fs::remove_file(&tmp);
                        return Err(BridgeError::new("io_error", format!("Commit restored database: {e}")));
                    }
                    fdl_core::local_backup::remove_sqlite_sidecars(&target);
                    return state.load_rich_document(&id);
                }
                let mut doc = if doc_kind == DocKind::Board {
                    let text = String::from_utf8(bytes)
                        .map_err(|e| BridgeError::new("invalid_arg", format!("Invalid UTF-8 board version: {e}")))?;
                    let board = fdl_core::whiteboard::Board::from_file(&text)
                        .ok()
                        .or_else(|| fdl_core::whiteboard::Board::from_scene(&text, fdl_core::whiteboard::DEFAULT_HEIGHT))
                        .ok_or_else(|| BridgeError::new("invalid_arg", "Could not parse remote board version"))?;
                    fdl_core::whiteboard::file_doc(board, "")
                } else {
                    let kind = fdl_core::merge_file::Kind::of_name(&doc_rel);
                    fdl_core::merge_file::parse_doc(&bytes, kind)
                        .ok_or_else(|| BridgeError::new("invalid_arg", "Could not parse remote version"))?
                };
                let mut state = lock_state();
                let store = state.store_mut()?;
                if !store.has(&id) {
                    return Err(BridgeError::new("not_found", format!("Document {id} not found")));
                }
                if store.is_locked(&id) || is_crypto_locked(store, &id) {
                    return Err(BridgeError::new("locked", "Document is locked"));
                }
                if doc.title.text.trim().is_empty()
                    && let Some(prev_title) = store.list().into_iter().find(|e| e.id == id).map(|e| e.title)
                    && !prev_title.trim().is_empty()
                {
                    doc.title = fdl_core::model::RichText::plain(prev_title);
                }
                let _ = store.save_version_now(&id);
                store.save(&id, &doc).map_err(BridgeError::from_anyhow)?;
                state.load_rich_document(&id)
            })();
            Some(to_json(res))
        }
        "syncRunNow" => {
            let Some(_op_guard) = AsyncOpGuard::try_acquire() else {
                return Some(error_json(
                    "already_running",
                    "Another sync or backup operation is already in progress",
                ));
            };
            let only = args.get("onlyBackends").and_then(|v| v.as_array()).map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            });
            let override_protect = b("overrideProtect", false);
            let res = get_paths().and_then(|(lib, app)| {
                let r = sync_settings::sync_run_now(&lib, &app, only, override_protect)?;
                if r.local_mutated {
                    let mut state = lock_state();
                    let _ = state.reload_store(true);
                }
                Ok(r)
            });
            Some(to_json(res))
        }
        "cloudConnect" => {
            let Some(_op_guard) = AsyncOpGuard::try_acquire() else {
                return Some(error_json(
                    "already_running",
                    "Another sync or backup operation is already in progress",
                ));
            };
            let pairing = s("pairingInput").unwrap_or_default().to_string();
            let res = get_paths()
                .and_then(|(lib, app)| sync_settings::cloud_connect(&lib, &app, &pairing));
            Some(to_json(res))
        }
        "cloudUnlockE2ee" => {
            let password = s("password").unwrap_or_default().to_string();
            let res =
                get_paths().and_then(|(_, app)| sync_settings::cloud_unlock_e2ee(&app, &password));
            Some(to_json(res))
        }
        "cloudSyncNow" => {
            let Some(_op_guard) = AsyncOpGuard::try_acquire() else {
                return Some(error_json(
                    "already_running",
                    "Another sync or backup operation is already in progress",
                ));
            };
            let res = get_paths().and_then(|(lib, app)| {
                let r = sync_settings::cloud_sync_now(&lib, &app)?;
                if r.local_mutated {
                    let mut state = lock_state();
                    let _ = state.reload_store(true);
                }
                Ok(r)
            });
            Some(to_json(res))
        }
        "cloudSignOut" => {
            let res = get_paths().and_then(|(_, app)| sync_settings::cloud_sign_out(&app));
            Some(to_json(res))
        }
        "backupCreate" => {
            let Some(_op_guard) = AsyncOpGuard::try_acquire() else {
                return Some(error_json(
                    "already_running",
                    "Another sync or backup operation is already in progress",
                ));
            };
            let res =
                get_paths().and_then(|(lib, app)| sync_settings::backup_create(&lib, &app));
            Some(to_json(res))
        }
        "backupRestore" => {
            let Some(_op_guard) = AsyncOpGuard::try_acquire() else {
                return Some(error_json(
                    "already_running",
                    "Another sync or backup operation is already in progress",
                ));
            };
            let _restore_guard = RestoreBusyGuard::acquire();
            let file_name = s("fileName").unwrap_or_default().to_string();
            let res = get_paths().and_then(|(lib, app)| {
                let r = sync_settings::backup_restore(&lib, &app, &file_name)?;
                let mut state = lock_state();
                let _ = state.reload_store(false);
                Ok(r)
            });
            Some(to_json(res))
        }
        _ => None,
    }
}

pub fn call(method: &str, args_json: &str) -> String {
    let args: serde_json::Value = if args_json.trim().is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_str(args_json) {
            Ok(v) => v,
            Err(e) => return error_json("parse_error", &format!("Invalid args JSON: {e}")),
        }
    };
    if let Some(res) = dispatch_unlocked(method, &args) {
        return res;
    }
    let mut state = lock_state();
    state.dispatch(method, &args)
}

pub fn init_library(
    library_dir: &str,
    app_data_dir: &str,
    device_name: &str,
    seed_if_empty: bool,
) -> String {
    let mut state = lock_state();
    to_json(state.init_library(library_dir, app_data_dir, device_name, seed_if_empty, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{RichBlockDto, RichInlineDto, RichMarksDto, RichRunDto};
    use base64::Engine;
    use fdl_core::comments::Thread;
    use fdl_core::docxml;
    use fdl_core::model::{BlockKind, InlineKind, InlineReminder, Marks};

    struct TempEnv {
        root: PathBuf,
    }

    impl TempEnv {
        fn new(tag: &str) -> Self {
            let base = std::env::temp_dir()
                .canonicalize()
                .unwrap_or_else(|_| std::env::temp_dir());
            let root = base.join(format!("omn-android-test-{tag}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn lib_dir(&self) -> String {
            self.root.join("library").to_string_lossy().into_owned()
        }

        fn app_dir(&self) -> String {
            self.root.join("app_data").to_string_lossy().into_owned()
        }
    }

    impl Drop for TempEnv {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn init_seeds_studio_notes_board_database_and_guides_once() {
        let env = TempEnv::new("seed");
        let mut b = BridgeState::default();
        let res = b
            .init_library(&env.lib_dir(), &env.app_dir(), "Pixel Tablet", true, false)
            .unwrap();
        assert!(res.seeded);
        assert!(res.entry_count >= 7);

        let root = b.list_entries_filtered(None, None, None).unwrap();
        assert!(root.entries.iter().any(|e| e.title == "Oh My Notes Studio" && !e.markdown));
        assert!(root.entries.iter().any(|e| e.title == "Markdown Scratchpad" && e.markdown));
        assert!(root.entries.iter().any(|e| e.title == "Studio Canvas" && e.kind == "board"));
        assert!(root.entries.iter().any(|e| e.title == "Project Tracker" && e.kind == "table"));
        assert!(root.entries.iter().any(|e| e.title == "Oh My Notes Guide" && e.is_folder));

        let mut b2 = BridgeState::default();
        let res2 = b2
            .init_library(&env.lib_dir(), &env.app_dir(), "Pixel Tablet", true, false)
            .unwrap();
        assert!(!res2.seeded);
        assert_eq!(res2.entry_count, res.entry_count);
    }

    #[test]
    fn rich_xml_roundtrip_preserves_cover_callout_table_and_inline_marks() {
        let env = TempEnv::new("rich-roundtrip");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", true, false)
            .unwrap();

        let root = b.list_entries_filtered(None, None, None).unwrap();
        let studio = root
            .entries
            .iter()
            .find(|e| e.title == "Oh My Notes Studio")
            .unwrap();
        assert_eq!(studio.cover_url.as_deref(), Some("/covers/landscape-3.jpg"));

        let loaded = b.load_rich_document(&studio.id).unwrap();
        assert_eq!(loaded.icon.as_deref(), Some("✦"));
        assert!(loaded.cover.is_some());
        assert!(loaded.blocks.iter().any(|blk| blk.kind == "callout"));
        assert!(loaded.blocks.iter().any(|blk| blk.kind == "table"));
        assert!(loaded.blocks.iter().any(|blk| blk.kind == "code"
            && blk
                .lang
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case("mermaid"))));

        let mut next_blocks = loaded.blocks.clone();
        next_blocks.push(RichBlockDto {
            id: "new-1".to_string(),
            kind: "text".to_string(),
            runs: vec![
                RichRunDto {
                    text: "Fresh ".to_string(),
                    marks: RichMarksDto {
                        bold: true,
                        text_color: Some("blue".to_string()),
                        ..Default::default()
                    },
                },
                RichRunDto {
                    text: "highlight".to_string(),
                    marks: RichMarksDto {
                        bg_color: Some("light-yellow".to_string()),
                        ..Default::default()
                    },
                },
            ],
            ..Default::default()
        });

        let saved = b
            .save_rich_document(SaveRichDocumentInput {
                id: studio.id.clone(),
                title: "Oh My Notes Studio v2".to_string(),
                icon: Some("🦊".to_string()),
                cover: Some(crate::schema::CoverDto {
                    src: "preset:landscape-3".to_string(),
                    x: 0.,
                    y: 0.2,
                    resolved_url: None,
                }),
                blocks: next_blocks,
            })
            .unwrap();
        assert_eq!(saved.title, "Oh My Notes Studio v2");
        assert_eq!(saved.icon.as_deref(), Some("🦊"));
        assert_eq!(
            saved.cover.as_ref().and_then(|c| c.resolved_url.as_deref()),
            Some("/covers/landscape-3.jpg")
        );
        assert!(saved.blocks.iter().any(|blk| blk.kind == "callout"));
        assert!(saved.blocks.iter().any(|blk| blk.kind == "table"));

        let mut reopened = BridgeState::default();
        reopened
            .init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();
        let reloaded = reopened.load_rich_document(&studio.id).unwrap();
        assert_eq!(reloaded.title, "Oh My Notes Studio v2");
        assert!(reloaded.blocks.iter().any(|blk| {
            blk.runs.iter().any(|r| {
                r.text == "Fresh "
                    && r.marks.bold
                    && r.marks.text_color.as_deref() == Some("blue")
            })
        }));
    }

    #[test]
    fn whiteboard_database_versions_and_mermaid_work_end_to_end() {
        let env = TempEnv::new("full-studio");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", true, false)
            .unwrap();

        let board = b
            .create_board("Architecture Board", None, None)
            .unwrap();
        assert!(!board.id.is_empty());
        let scene = rich::starter_board_scene_localized(false).scene_json();
        let saved_board = b
            .save_board(&board.id, "Architecture Board", &scene)
            .unwrap();
        assert!(saved_board.svg.is_empty());
        assert!(saved_board.scene_json.contains("Capture Ideas"));

        let db = b
            .create_database("Sprint Base", None, Some("demo"))
            .unwrap();
        assert_eq!(db.tables.len(), 2);
        let t0 = &db.tables[0];
        let initial_records = t0.records.len();
        assert!(initial_records >= 40);
        let name_field_id = t0.fields[0].id.clone();
        let status_field = t0.fields.iter().find(|f| f.ty == "single_select").unwrap();
        let first_rec_id = t0.records[0].id.clone();

        let after_add = b
            .mutate_database(
                &db.id,
                DbMutationInput::AddRecord {
                    table_id: t0.id.clone(),
                    cells: HashMap::from([(
                        name_field_id.clone(),
                        serde_json::Value::String("Mobile Launch Milestone".to_string()),
                    )]),
                },
            )
            .unwrap();
        assert_eq!(after_add.tables[0].records.len(), initial_records + 1);

        let after_edit = b
            .mutate_database(
                &db.id,
                DbMutationInput::UpdateCell {
                    table_id: t0.id.clone(),
                    record_id: first_rec_id.clone(),
                    field_id: name_field_id.clone(),
                    value: serde_json::Value::String("Renamed Milestone".to_string()),
                },
            )
            .unwrap();
        assert_eq!(
            after_edit.tables[0]
                .records
                .iter()
                .find(|r| r.id == first_rec_id)
                .unwrap()
                .cells
                .get(&name_field_id)
                .unwrap()
                .display,
            "Renamed Milestone"
        );

        let target_opt = status_field.options[1].id.clone();
        let after_kanban = b
            .mutate_database(
                &db.id,
                DbMutationInput::MoveKanbanCard {
                    table_id: t0.id.clone(),
                    stack_field_id: status_field.id.clone(),
                    record_id: first_rec_id.clone(),
                    target_option_id: Some(target_opt.clone()),
                },
            )
            .unwrap();
        assert_eq!(
            after_kanban.tables[0]
                .records
                .iter()
                .find(|r| r.id == first_rec_id)
                .unwrap()
                .cells
                .get(&status_field.id)
                .unwrap()
                .select_ids
                .as_deref(),
            Some(&[target_opt][..])
        );

        let after_field = b
            .mutate_database(
                &db.id,
                DbMutationInput::AddField {
                    table_id: t0.id.clone(),
                    name: "Budget".to_string(),
                    field_type: "currency".to_string(),
                    options: Vec::new(),
                },
            )
            .unwrap();
        let budget = after_field.tables[0]
            .fields
            .iter()
            .find(|f| f.name == "Budget")
            .unwrap();
        assert_eq!(budget.currency, "¥");
        assert_eq!(budget.precision, Some(2));

        let note = b
            .create_rich_document(
                "History Doc",
                None,
                false,
                Some("# V1\n\nInitial body"),
                None,
                None,
            )
            .unwrap();
        let _ = b.save_version_now(&note.id, Some("Baseline")).unwrap();
        let revised = b
            .save_document(&note.id, "History Doc", "# V2\n\nRevised body")
            .unwrap();
        assert_eq!(revised.id, note.id);
        let _ = b.save_version_now(&note.id, Some("Revision 2")).unwrap();
        let versions = b.list_versions(&note.id).unwrap();
        assert!(!versions.is_empty());

        let mermaid =
            board_db::render_mermaid("flowchart LR\nA[Start] --> B[End]", false, 640.).unwrap();
        assert!(mermaid.svg.contains("<svg"));
        assert!(mermaid.width > 0.);
    }

    #[test]
    fn legacy_rich_guard_and_extreme_inputs_still_work() {
        let env = TempEnv::new("legacy-guard");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Test", true, false)
            .unwrap();

        let rich_doc = docxml::parse(
            "<title>Rich Note</title><callout emoji=\"💡\" bg=\"blue\"><p>Callout body</p></callout><checkbox done=\"false\">Check me</checkbox>",
        )
        .unwrap();
        assert!(!is_lossless_editable(&rich_doc));
        let rich_id = b
            .store_mut()
            .unwrap()
            .create_from_in(&rich_doc, None)
            .unwrap();

        let err = b
            .save_document(&rich_id, "Rich Note", "# Overwritten")
            .unwrap_err();
        assert_eq!(err.code, "invalid_arg");

        let mut loaded = b.load_rich_document(&rich_id).unwrap();
        for blk in &mut loaded.blocks {
            if blk.kind == "todo" {
                blk.done = Some(true);
            }
        }
        let saved = b
            .save_rich_document(SaveRichDocumentInput {
                id: rich_id.clone(),
                title: loaded.title.clone(),
                icon: loaded.icon.clone(),
                cover: loaded.cover.clone(),
                blocks: loaded.blocks.clone(),
            })
            .unwrap();
        assert!(saved.blocks.iter().any(|blk| blk.kind == "todo" && blk.done == Some(true)));
        let disk_after_save = b.store().unwrap().load(&rich_id).unwrap();
        assert!(matches!(disk_after_save.blocks[0].kind, BlockKind::Callout { .. }));

        let info = b.get_library_info().unwrap();
        assert!(info.note_count >= 2);
        assert!(info.board_count >= 1);
        assert!(info.database_count >= 1);
        assert!(info.folder_count >= 1);

        let rpc_res: serde_json::Value = serde_json::from_str(
            &b.dispatch("getLibraryInfo", &serde_json::json!({})),
        )
        .unwrap();
        assert_eq!(rpc_res["ok"], true);
        assert!(rpc_res["data"]["boardCount"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn dispatch_req_id_idempotency_and_lru_eviction() {
        let env = TempEnv::new("req-id");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let args = serde_json::json!({
            "_reqId": "req-folder-1",
            "title": "Projects",
            "parentId": null
        });
        let first = b.dispatch("createFolder", &args);
        let second = b.dispatch("createFolder", &args);
        assert_eq!(first, second);

        let root = b.list_entries_filtered(None, None, None).unwrap();
        assert_eq!(
            root.entries
                .iter()
                .filter(|e| e.is_folder && e.title == "Projects")
                .count(),
            1
        );

        let note_args = serde_json::json!({
            "_reqId": "req-note-1",
            "title": "Idempotent Note",
            "markdown": false
        });
        let n1 = b.dispatch("createRichDocument", &note_args);
        let n2 = b.dispatch("createRichDocument", &note_args);
        assert_eq!(n1, n2);
        let root_after = b.list_entries_filtered(None, None, None).unwrap();
        assert_eq!(
            root_after
                .entries
                .iter()
                .filter(|e| !e.is_folder && e.title == "Idempotent Note")
                .count(),
            1
        );

        for i in 0..(REQ_CACHE_CAP + 8) {
            let _ = b.dispatch(
                "getLibraryInfo",
                &serde_json::json!({ "_reqId": format!("fill-{i}") }),
            );
        }
        assert!(b.req_cache.entries.len() <= REQ_CACHE_CAP);
    }

    #[test]
    fn save_asset_unicode_cjk_non_collision_and_content_dedup() {
        let env = TempEnv::new("cjk-asset");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let png_a = base64::engine::general_purpose::STANDARD.encode(b"PNG-CONTENT-PHOTO-A");
        let png_b = base64::engine::general_purpose::STANDARD.encode(b"PNG-CONTENT-SCREENSHOT-B");

        let saved_photo = b.save_asset("照片.png", &png_a).unwrap();
        let saved_shot = b.save_asset("截图.png", &png_b).unwrap();
        assert_ne!(saved_photo.rel_path, saved_shot.rel_path);
        assert!(saved_photo.rel_path.starts_with(".assets/"));
        assert!(saved_photo.rel_path.ends_with(".png"));
        assert!(saved_shot.rel_path.ends_with(".png"));

        let top = b.store().unwrap().top_dir().to_path_buf();
        assert_eq!(
            std::fs::read(top.join(&saved_photo.rel_path)).unwrap(),
            b"PNG-CONTENT-PHOTO-A"
        );
        assert_eq!(
            std::fs::read(top.join(&saved_shot.rel_path)).unwrap(),
            b"PNG-CONTENT-SCREENSHOT-B"
        );

        let dedup = b.save_asset("截图.png", &png_a).unwrap();
        assert_eq!(dedup.rel_path, saved_photo.rel_path);
        assert_eq!(dedup.url, saved_photo.url);

        let traversal = b.save_asset("../../etc/passwd", &png_a).unwrap();
        assert!(traversal.rel_path.starts_with(".assets/"));
        assert!(!traversal.rel_path.contains(".."));
        assert!(traversal.rel_path.ends_with(".bin"));
    }

    #[test]
    fn resolve_media_url_rejects_symlink_and_traversal_escapes() {
        let env = TempEnv::new("media-sandbox");
        let lib = env.root.join("library");
        let assets = lib.join(".assets");
        let outside = env.root.join("outside");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let ok_file = assets.join("safe.png");
        std::fs::write(&ok_file, b"ok").unwrap();
        let secret_file = outside.join("secret.png");
        std::fs::write(&secret_file, b"top-secret").unwrap();

        assert_eq!(
            rich::resolve_media_url(&lib, ".assets/safe.png").as_deref(),
            Some("/library/.assets/safe.png")
        );
        assert_eq!(rich::resolve_media_url(&lib, "../outside/secret.png"), None);

        #[cfg(unix)]
        {
            let evil_link = assets.join("evil.png");
            std::os::unix::fs::symlink(&secret_file, &evil_link).unwrap();
            assert_eq!(rich::resolve_media_url(&lib, ".assets/evil.png"), None);
        }
    }

    #[test]
    fn rich_roundtrip_preserves_inline_reminder_comments_and_latex() {
        let env = TempEnv::new("rich-inlines");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let thread = Thread::new(
            "commented".to_string(),
            false,
            "Alice",
            RichText::plain("Please verify"),
        );
        let thread_id = thread.id.clone();

        let reminder = InlineReminder {
            expire: 1_760_000_000_000,
            notify: 1_759_996_400_000,
            should_notify: true,
            whole_day: false,
        };
        let mut rt = RichText::default();
        rt.push(
            "commented",
            Marks {
                comments: vec![thread_id.clone()],
                ..Default::default()
            },
        );
        rt.push(" ", Marks::default());
        rt.push(
            "\u{fffc}",
            Marks {
                inline: Some(docxml::to_inline(InlineKind::Reminder(reminder))),
                ..Default::default()
            },
        );
        rt.push(" ", Marks::default());
        rt.push(
            "\u{fffc}",
            Marks {
                inline: Some(docxml::to_inline(InlineKind::Equation("E = mc^2".to_string()))),
                ..Default::default()
            },
        );

        let doc = Document {
            title: RichText::plain("Rich Inlines"),
            blocks: vec![Block::new(BlockKind::Text, rt)],
            comments: vec![thread],
            ..Default::default()
        };
        let id = b.store_mut().unwrap().create_from_in(&doc, None).unwrap();

        let loaded = b.load_rich_document(&id).unwrap();
        let mut blocks = loaded.blocks.clone();
        blocks.push(RichBlockDto {
            id: "fresh-eq".to_string(),
            kind: "text".to_string(),
            runs: vec![RichRunDto {
                text: String::new(),
                marks: RichMarksDto {
                    inline: Some(RichInlineDto {
                        kind: "equation".to_string(),
                        text: Some("a^2 + b^2 = c^2".to_string()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            }],
            ..Default::default()
        });

        let saved = b
            .save_rich_document(SaveRichDocumentInput {
                id: id.clone(),
                title: loaded.title.clone(),
                icon: loaded.icon.clone(),
                cover: loaded.cover.clone(),
                blocks,
            })
            .unwrap();

        let first_runs = &saved.blocks[0].runs;
        assert!(
            first_runs
                .iter()
                .any(|r| r.text == "commented" && r.marks.comments == vec![thread_id.clone()])
        );
        let rem_dto = first_runs
            .iter()
            .find_map(|r| r.marks.inline.as_ref().filter(|i| i.kind == "reminder"))
            .unwrap();
        assert_eq!(rem_dto.expire, Some(1_760_000_000_000));
        assert_eq!(rem_dto.notify, Some(1_759_996_400_000));
        assert_eq!(rem_dto.should_notify, Some(true));
        assert_eq!(rem_dto.whole_day, Some(false));

        let file_path = b.store().unwrap().file_path(&id).unwrap();
        let xml_on_disk = std::fs::read_to_string(&file_path).unwrap();
        assert!(xml_on_disk.contains("<latex>E = mc^2</latex>"));
        assert!(xml_on_disk.contains("<latex>a^2 + b^2 = c^2</latex>"));
        assert!(!xml_on_disk.contains("<equation>"));
        assert!(xml_on_disk.contains("expire-time=\"1760000000000\""));
        assert!(xml_on_disk.contains("notify-time=\"1759996400000\""));
        assert!(xml_on_disk.contains(&format!("comment-ids=\"{thread_id}\"")));

        let reloaded = b.store().unwrap().load(&id).unwrap();
        assert!(
            reloaded.blocks[0]
                .text
                .runs
                .iter()
                .any(|r| r.marks.comments == vec![thread_id.clone()])
        );
        let reloaded_rem = reloaded.blocks[0]
            .text
            .runs
            .iter()
            .find_map(|r| r.marks.inline.as_ref().and_then(|i| i.reminder()).copied())
            .unwrap();
        assert_eq!(reloaded_rem, reminder);
    }

    #[test]
    fn save_rich_document_preserves_three_way_merge_with_external_sync() {
        let env = TempEnv::new("three-way-merge");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let base_doc = Document {
            title: RichText::plain("Merge Note"),
            blocks: vec![Block::text("Alpha base"), Block::text("Beta base")],
            ..Default::default()
        };
        let id = b
            .store_mut()
            .unwrap()
            .create_from_in(&base_doc, None)
            .unwrap();

        let opened = b.load_rich_document(&id).unwrap();

        let path = b.store().unwrap().file_path(&id).unwrap();
        let synced_doc = Document {
            title: RichText::plain("Merge Note"),
            blocks: vec![Block::text("Alpha base"), Block::text("Beta synced")],
            ..Default::default()
        };
        std::fs::write(&path, docxml::serialize(&synced_doc)).unwrap();

        let mut edited_blocks = opened.blocks.clone();
        edited_blocks[0].runs = vec![RichRunDto {
            text: "Alpha local".to_string(),
            marks: RichMarksDto::default(),
        }];

        let merged = b
            .save_rich_document(SaveRichDocumentInput {
                id: id.clone(),
                title: opened.title.clone(),
                icon: opened.icon.clone(),
                cover: opened.cover.clone(),
                blocks: edited_blocks,
            })
            .unwrap();

        let plain_lines: Vec<String> = merged
            .blocks
            .iter()
            .map(|blk| blk.runs.iter().map(|r| r.text.as_str()).collect())
            .collect();
        assert!(plain_lines.iter().any(|l| l == "Alpha local"));
        assert!(plain_lines.iter().any(|l| l == "Beta synced"));
    }

    #[test]
    fn async_op_lock_rejects_concurrent_sync_and_backup() {
        let guard = AsyncOpGuard::try_acquire().unwrap();
        assert!(AsyncOpGuard::try_acquire().is_none());

        for method in [
            "syncRunNow",
            "cloudSyncNow",
            "cloudConnect",
            "backupCreate",
            "backupRestore",
        ] {
            let raw = dispatch_unlocked(method, &serde_json::json!({})).unwrap();
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(v["ok"], false);
            assert_eq!(v["error"]["code"], "already_running");
        }

        drop(guard);
        assert!(AsyncOpGuard::try_acquire().is_some());
    }

    #[test]
    fn search_documents_finds_title_and_cached_body_without_disk_reload() {
        let env = TempEnv::new("search-mem");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let created = b
            .create_rich_document(
                "Architecture Plan",
                None,
                false,
                Some("Memory cache token zx9182 appears in body."),
                None,
                None,
            )
            .unwrap();

        let body_hits = b.search_documents("zx9182").unwrap();
        assert_eq!(body_hits.len(), 1);
        assert_eq!(body_hits[0].id, created.id);
        assert!(body_hits[0].snippet.contains("zx9182"));

        let title_hits = b.search_documents("Architecture").unwrap();
        assert_eq!(title_hits.len(), 1);
        assert_eq!(title_hits[0].id, created.id);
    }

    #[test]
    fn heading_h7_h9_seq_auto_and_media_url_security() {
        let env = TempEnv::new("h7-media");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let doc = Document {
            title: RichText::plain("Deep Headings"),
            blocks: vec![
                Block::new(BlockKind::Heading { level: 8, seq_auto: true }, RichText::plain("Eighth Level")),
            ],
            ..Default::default()
        };
        let id = b.store_mut().unwrap().create_from_in(&doc, None).unwrap();
        let loaded = b.load_rich_document(&id).unwrap();
        assert_eq!(loaded.blocks[0].level, Some(8));
        assert_eq!(loaded.blocks[0].seq_auto, Some(true));

        let saved = b
            .save_rich_document(SaveRichDocumentInput {
                id: id.clone(),
                title: loaded.title.clone(),
                icon: None,
                cover: Some(crate::schema::CoverDto {
                    src: "preset:studio-meadow".to_string(),
                    x: 0.,
                    y: 0.,
                    resolved_url: None,
                }),
                blocks: loaded.blocks.clone(),
            })
            .unwrap();
        assert_eq!(saved.blocks[0].level, Some(8));
        assert_eq!(saved.blocks[0].seq_auto, Some(true));
        assert_eq!(
            saved.cover.as_ref().and_then(|c| c.resolved_url.as_deref()),
            Some("/canvases/studio-meadow.webp")
        );

        let lib = PathBuf::from(env.lib_dir());
        assert_eq!(rich::resolve_media_url(&lib, "preset:studio-nocturne").as_deref(), Some("/canvases/studio-nocturne.webp"));
        assert_eq!(rich::resolve_media_url(&lib, "data:image/svg+xml;base64,PHN2Zz4="), None);
        assert_eq!(rich::resolve_media_url(&lib, "data:text/html,<script>alert(1)</script>"), None);
        assert!(rich::resolve_media_url(&lib, "data:image/png;base64,AAAA").is_some());
        assert_eq!(rich::resolve_media_url(&lib, "/covers/../etc/passwd"), None);
    }

    #[test]
    fn crypto_locked_doc_is_excluded_from_search_preview_and_versions() {
        let env = TempEnv::new("crypto-locked");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let created = b
            .create_rich_document(
                "Vault Secret Note",
                None,
                false,
                Some("TopSecretPhrase9981 inside body"),
                None,
                Some("preset:landscape-1"),
            )
            .unwrap();
        let _ = b.save_version_now(&created.id, Some("v1")).unwrap();
        let params = fdl_core::doc_crypto::KdfParams {
            m_kib: 16 * 1024,
            t_cost: 2,
            p_cost: 1,
        };
        b.store_mut()
            .unwrap()
            .encrypt_doc(&created.id, "strong-pass-123", params)
            .unwrap();
        b.store().unwrap().lock_doc(&created.id);

        let entries = b.list_entries_filtered(None, None, None).unwrap();
        let row = entries
            .entries
            .iter()
            .find(|e| e.id == created.id)
            .unwrap();
        assert!(row.locked);
        assert!(row.snippet.is_empty());
        assert!(row.cover_url.is_none());
        assert_eq!(row.word_count, 0);

        assert!(b.search_documents("TopSecretPhrase9981").unwrap().is_empty());
        assert!(b.search_documents("Vault Secret").unwrap().is_empty());
        assert!(
            b.list_entries_filtered(None, Some("Vault"), None)
                .unwrap()
                .entries
                .is_empty()
        );
        assert_eq!(b.list_versions(&created.id).unwrap_err().code, "locked");
        assert_eq!(
            b.get_version_diff(&created.id, "v1").unwrap_err().code,
            "locked"
        );
    }

    #[test]
    fn restore_version_persists_content_and_save_board_rejects_non_board() {
        let env = TempEnv::new("restore-and-board-guard");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let created = b
            .create_rich_document("Note A", None, false, Some("Original body text"), None, None)
            .unwrap();
        let vers = b.save_version_now(&created.id, Some("v1")).unwrap();
        assert!(!vers.is_empty());

        let mut edited_blocks = created.blocks.clone();
        edited_blocks[0].runs = vec![RichRunDto {
            text: "Mutated body text".to_string(),
            marks: RichMarksDto::default(),
        }];
        let _ = b
            .save_rich_document(SaveRichDocumentInput {
                id: created.id.clone(),
                title: "Note A".to_string(),
                icon: None,
                cover: None,
                blocks: edited_blocks,
            })
            .unwrap();

        let restored = b.restore_version(&created.id, &vers[0].name).unwrap();
        let restored_text: String = restored
            .blocks
            .iter()
            .flat_map(|blk| blk.runs.iter().map(|r| r.text.as_str()))
            .collect();
        assert!(restored_text.contains("Original body text"));

        let reloaded = b.load_rich_document(&created.id).unwrap();
        let reloaded_text: String = reloaded
            .blocks
            .iter()
            .flat_map(|blk| blk.runs.iter().map(|r| r.text.as_str()))
            .collect();
        assert!(reloaded_text.contains("Original body text"));

        let bad_board = b.save_board(&created.id, "Wrong Kind", "{\"elements\":[]}");
        assert_eq!(bad_board.unwrap_err().code, "invalid_arg");
    }

    #[test]
    fn rich_save_preserves_desktop_only_block_metadata() {
        let env = TempEnv::new("desktop-meta-preserve");
        let mut b = BridgeState::default();
        b.init_library(&env.lib_dir(), &env.app_dir(), "Tablet", false, false)
            .unwrap();

        let mut tr = fdl_core::table::TableRef::new("tasks.sqlite");
        tr.table = Some("Sprint".to_string());
        tr.view = Some("Kanban".to_string());
        tr.height = 420.;
        let doc = Document {
            title: RichText::plain("Desktop Note"),
            blocks: vec![
                Block::new(BlockKind::DataTable(tr), RichText::default()),
                Block::new(
                    BlockKind::File(fdl_core::model::FileBlock {
                        src_kind: "src".to_string(),
                        src: ".assets/spec.pdf".to_string(),
                        name: "spec.pdf".to_string(),
                        view: fdl_core::model::FileView::Preview,
                    }),
                    RichText::default(),
                ),
            ],
            ..Default::default()
        };
        let id = b.store_mut().unwrap().create_from_in(&doc, None).unwrap();
        let dto = b.load_rich_document(&id).unwrap();
        let _ = b
            .save_rich_document(SaveRichDocumentInput {
                id: id.clone(),
                title: dto.title.clone(),
                icon: dto.icon.clone(),
                cover: dto.cover.clone(),
                blocks: dto.blocks.clone(),
            })
            .unwrap();

        let disk_doc = b.store().unwrap().load(&id).unwrap();
        match &disk_doc.blocks[0].kind {
            BlockKind::DataTable(saved_tr) => {
                assert_eq!(saved_tr.table.as_deref(), Some("Sprint"));
                assert_eq!(saved_tr.view.as_deref(), Some("Kanban"));
                assert!((saved_tr.height - 420.).abs() < 1.0);
            }
            other => panic!("expected DataTable, got {other:?}"),
        }
        match &disk_doc.blocks[1].kind {
            BlockKind::File(saved_fb) => {
                assert_eq!(saved_fb.view, fdl_core::model::FileView::Preview);
            }
            other => panic!("expected File, got {other:?}"),
        }
    }
}
