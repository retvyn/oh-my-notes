use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use fdl_core::block_ref;
use fdl_core::doc_stats;
use fdl_core::find;
use fdl_core::guides;
use fdl_core::markdown;
use fdl_core::model::{Block, BlockKind, Cover, Document, Marks, RichText};
use fdl_core::natural;
use fdl_core::paste::{self, Off};
use fdl_core::store::{
    DocKind, Entry, Store, TrashEntry, image_path_in, set_device_name, set_device_platform,
};
use fdl_core::table::{field, sample};
use serde::Serialize;

use crate::board_db;
use crate::rich;
use crate::sync_settings::{self, SaveSyncProfileInput, UpdateCoreSettingsInput, UpdateGlobalSyncInput};
use crate::schema::{
    BacklinkDto, BlockDto, BoardDto, BreadcrumbDto, DatabaseDto, DbMutationInput, DiffLineDto,
    DocStatsDto, DocumentDto, EmptyTrashResult, EntriesResult, EntryDto, Envelope,
    ImportGuidesResult, InitResult, LibraryInfoDto, MermaidResultDto, OutlineItemDto,
    PurgeOpResult, RestoreOpResult, RichDocumentDto, SaveRichDocumentInput, SavedAssetDto,
    SearchHitDto, TrashEntryDto, TrashOpResult, UpdateMetaInput, VersionDto,
};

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
pub struct BridgeState {
    store: Option<Store>,
    library_dir: Option<PathBuf>,
    app_data_dir: Option<PathBuf>,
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

fn is_lossless_marks(m: &Marks) -> bool {
    m.inline.is_none()
        && m.annotation.is_none()
        && m.comments.is_empty()
        && m.text_color.is_none()
        && m.bg_color.is_none()
}

fn is_lossless_block(b: &Block) -> bool {
    if !b.comments.is_empty() || b.bg.is_some() {
        return false;
    }
    let kind_ok = matches!(
        b.kind,
        BlockKind::Text
            | BlockKind::Heading { .. }
            | BlockKind::Bullet
            | BlockKind::Ordered { .. }
            | BlockKind::Todo { .. }
            | BlockKind::Code { .. }
            | BlockKind::Quote
            | BlockKind::Divider
    );
    if !kind_ok {
        return false;
    }
    if !b.text.runs.iter().all(|r| is_lossless_marks(&r.marks)) {
        return false;
    }
    b.children.iter().all(is_lossless_block)
}

pub fn is_lossless_editable(doc: &Document) -> bool {
    doc.comments.is_empty()
        && doc.cover.is_none()
        && doc.title.runs.iter().all(|r| is_lossless_marks(&r.marks))
        && doc.blocks.iter().all(is_lossless_block)
}

fn entry_dto(store: &Store, e: &Entry, child_counts: &HashMap<&str, usize>) -> EntryDto {
    let is_folder = e.meta.folder.is_some();
    let kind = kind_label(is_folder, e.meta.kind).to_string();
    let read_only = !is_folder && e.meta.read_only_file();
    let locked = store.is_locked(&e.id);
    let cover_url = rich::quick_extract_cover_url(store, e);
    let child_count = if is_folder {
        child_counts.get(e.id.as_str()).copied().unwrap_or(0)
    } else {
        0
    };
    let word_count = if is_folder || e.meta.kind != DocKind::Doc {
        0
    } else {
        doc_stats::word_count(&e.body)
    };
    let raw_body = e.body.trim_start();
    let trimmed_body = raw_body
        .strip_prefix(e.title.as_str())
        .map(str::trim_start)
        .filter(|s| !s.is_empty())
        .unwrap_or(raw_body);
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
        snippet: collapse_snippet(trimmed_body, 140),
        created: e.meta.created,
        modified: e.meta.modified,
        tags: e.tags.clone(),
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

fn parse_atx_heading(line: &str) -> Option<(u8, String)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim().to_string();
    Some((hashes as u8, title))
}

fn build_outline(markdown_body: &str, headings: &[(usize, u8, String)]) -> Vec<OutlineItemDto> {
    let mut md_headings: Vec<(usize, u8, String)> = Vec::new();
    let mut fence: Option<char> = None;
    for (idx, line) in markdown_body.lines().enumerate() {
        let t = line.trim_start();
        if let Some(f) = fence {
            if t.starts_with(&f.to_string().repeat(3)) && t.trim_matches(f).trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if t.starts_with("```") {
            fence = Some('`');
            continue;
        }
        if t.starts_with("~~~") {
            fence = Some('~');
            continue;
        }
        if let Some((lvl, text)) = parse_atx_heading(line) {
            md_headings.push((idx, lvl, text));
        }
    }
    let mut cursor = 0usize;
    let mut out = Vec::with_capacity(headings.len());
    for (block_index, level, text) in headings {
        let norm = text.trim();
        let found = md_headings[cursor..]
            .iter()
            .position(|(_, l, t)| *l == *level && t.trim() == norm)
            .or_else(|| md_headings[cursor..].iter().position(|(_, l, _)| *l == *level))
            .map(|rel| cursor + rel);
        let line_index = match found {
            Some(pos) => {
                cursor = pos + 1;
                md_headings[pos].0
            }
            None => 0,
        };
        out.push(OutlineItemDto {
            block_index: *block_index,
            level: *level,
            text: text.clone(),
            line_index,
        });
    }
    out
}

fn toggle_todo_recursive(
    blocks: &mut [Block],
    cur: &mut usize,
    target: usize,
    done: bool,
) -> BridgeResult<bool> {
    for b in blocks {
        if *cur == target {
            if let BlockKind::Todo { done: ref mut d } = b.kind {
                *d = done;
                return Ok(true);
            }
            return Err(BridgeError::new(
                "invalid_arg",
                format!("Block {target} is not a todo item"),
            ));
        }
        *cur += 1;
        if toggle_todo_recursive(&mut b.children, cur, target, done)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn escape_regex_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for ch in s.chars() {
        if "\\.+*?()|[]{}^$".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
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
        let library_path = PathBuf::from(lib_str);
        let app_data_path = PathBuf::from(app_str);
        let config_dir = app_data_path.join("config");
        let local_dir = app_data_path.join("local");
        let cache_dir = app_data_path.join("cache");
        for dir in [&library_path, &config_dir, &local_dir, &cache_dir] {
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
        self.store = Some(store);
        self.library_dir = Some(library_path.clone());
        self.app_data_dir = Some(app_data_path);
        Ok(InitResult {
            library_dir: library_path.to_string_lossy().into_owned(),
            seeded,
            entry_count,
        })
    }

    pub fn reload_store(&mut self) -> BridgeResult<()> {
        let Some(lib) = self.library_dir.clone() else {
            return Ok(());
        };
        let store = Store::open_library(lib).map_err(BridgeError::from_anyhow)?;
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

        let mut filtered: Vec<&Entry> = all
            .iter()
            .filter(|e| !e.meta.local() && !e.meta.attachment())
            .filter(|e| {
                if let Some(q) = query_str {
                    let ql = q.to_lowercase();
                    return e.title.to_lowercase().contains(&ql)
                        || e.body.to_lowercase().contains(&ql)
                        || e.meta.rel.to_lowercase().contains(&ql)
                        || e.tags.iter().any(|t| t.to_lowercase().contains(&ql));
                }
                match filter_mode {
                    "pinned" => e.meta.pinned && e.meta.folder.is_none(),
                    "recent" => e.meta.folder.is_none(),
                    "boards" => e.meta.folder.is_none() && e.meta.kind == DocKind::Board,
                    "databases" => e.meta.folder.is_none() && e.meta.kind == DocKind::Table,
                    "docs" => e.meta.folder.is_none() && e.meta.kind == DocKind::Doc,
                    "all" => true,
                    _ => e.meta.parent.as_deref() == folder_id,
                }
            })
            .collect();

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

    pub fn list_entries(
        &mut self,
        folder_id: Option<&str>,
        query: Option<&str>,
    ) -> BridgeResult<EntriesResult> {
        self.list_entries_filtered(folder_id, query, None)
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

    fn build_document_dto(store: &Store, entry: &Entry, doc: &Document) -> DocumentDto {
        let locked = store.is_locked(&entry.id);
        let unsupported = entry.meta.kind != DocKind::Doc || entry.meta.read_only_file();
        let read_only = unsupported || locked;
        let (lossless_editable, read_only_reason) = if unsupported {
            (false, Some("unsupported_format".to_string()))
        } else if locked {
            (false, Some("locked".to_string()))
        } else if entry.meta.markdown || is_lossless_editable(doc) {
            (true, None)
        } else {
            (false, Some("rich_xml".to_string()))
        };

        let opts = markdown::Options {
            library_dir: Some(store.top_dir()),
            ..Default::default()
        };
        let markdown_body = if entry.meta.kind == DocKind::Doc && !entry.meta.read_only_file() {
            markdown::write_file_with(doc, "", &opts).text
        } else {
            doc.plain_text()
        };

        let items = block_ref::items(doc);
        let mut blocks = Vec::with_capacity(items.len());
        let mut headings = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let b = item.block;
            let kind = block_ref::kind_name(&b.kind);
            let text = block_ref::text_of(b);
            let level = match b.kind {
                BlockKind::Heading { level, .. } => {
                    headings.push((index, level, text.clone()));
                    Some(level)
                }
                _ => None,
            };
            let done = match b.kind {
                BlockKind::Todo { done } => Some(done),
                _ => None,
            };
            let lang = match &b.kind {
                BlockKind::Code { lang, .. } if !lang.is_empty() => Some(lang.clone()),
                _ => None,
            };
            let (src, resolved_path) = match &b.kind {
                BlockKind::Image { src, .. } => {
                    let resolved = image_path_in(store.top_dir(), src)
                        .filter(|p| p.is_file())
                        .map(|p| p.to_string_lossy().into_owned());
                    (Some(src.clone()), resolved)
                }
                BlockKind::DataTable(t) => (Some(t.src.clone()), None),
                _ => (None, None),
            };
            blocks.push(BlockDto {
                index,
                kind,
                level,
                text,
                done,
                lang,
                src,
                resolved_path,
                depth: item.path.len().saturating_sub(1),
            });
        }

        let outline = build_outline(&markdown_body, &headings);
        let stats_text = doc_stats::doc_text(doc);
        let word_count = doc_stats::word_count(&stats_text);
        let char_count = doc_stats::char_count(&stats_text);

        let title = if doc.title.text.trim().is_empty() {
            entry.title.clone()
        } else {
            doc.title.text.clone()
        };

        DocumentDto {
            id: entry.id.clone(),
            title,
            icon: doc.icon.clone().or_else(|| entry.icon.clone()),
            kind: kind_label(false, entry.meta.kind).to_string(),
            markdown: entry.meta.markdown,
            read_only,
            lossless_editable,
            read_only_reason,
            locked,
            pinned: entry.meta.pinned,
            parent_id: entry.meta.parent.clone(),
            rel: entry.meta.rel.clone(),
            modified: entry.meta.modified,
            markdown_body,
            blocks,
            outline,
            word_count,
            char_count,
        }
    }

    pub fn load_document(&mut self, id: &str) -> BridgeResult<DocumentDto> {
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
        if store.is_encrypted(id) && !store.is_unlocked(id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        let doc = store
            .load_for_edit(id, false)
            .map_err(BridgeError::from_anyhow)?;
        Ok(Self::build_document_dto(store, &entry, &doc))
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
        if store.is_encrypted(id) && !store.is_unlocked(id) {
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
        if store.is_encrypted(&id) && !store.is_unlocked(&id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }
        let existing = store
            .load_for_edit(&id, false)
            .map_err(BridgeError::from_anyhow)?;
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
        if store.kind(&id) != DocKind::Doc || store.is_read_only_file(&id) {
            return Err(BridgeError::new(
                "invalid_arg",
                "Document format does not support cover metadata",
            ));
        }
        let mut doc = store
            .load_for_edit(&id, false)
            .map_err(BridgeError::from_anyhow)?;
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
    ) -> BridgeResult<DocumentDto> {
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
        if store.is_encrypted(id) && !store.is_unlocked(id) {
            return Err(BridgeError::new("locked", "Encrypted document is locked"));
        }

        let current_doc = store
            .load_for_edit(id, false)
            .map_err(BridgeError::from_anyhow)?;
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
        self.load_document(id)
    }

    pub fn toggle_todo(
        &mut self,
        id: &str,
        block_index: usize,
        done: bool,
    ) -> BridgeResult<DocumentDto> {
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
        let mut doc = store
            .load_for_edit(id, false)
            .map_err(BridgeError::from_anyhow)?;
        let mut cur = 0usize;
        let found = toggle_todo_recursive(&mut doc.blocks, &mut cur, block_index, done)?;
        if !found {
            return Err(BridgeError::new(
                "invalid_arg",
                format!("Block index {block_index} out of range"),
            ));
        }
        store
            .save_editor(id, &doc)
            .map_err(BridgeError::from_anyhow)?;
        self.load_document(id)
    }

    pub fn create_document(
        &mut self,
        title: &str,
        parent_id: Option<&str>,
        is_markdown: bool,
        initial_markdown: Option<&str>,
    ) -> BridgeResult<DocumentDto> {
        let id = self.create_doc_internal(
            title,
            parent_id,
            is_markdown,
            initial_markdown,
            None,
            None,
        )?;
        self.load_document(&id)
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
        let empty = HashMap::new();
        Ok(entry_dto(store, entry, &empty))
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
        store.rename(id, clean).map_err(BridgeError::from_anyhow)?;
        let all = store.list();
        let entry = Self::find_entry(&all, id)?;
        let empty = HashMap::new();
        Ok(entry_dto(store, entry, &empty))
    }

    pub fn move_entry(&mut self, id: &str, parent_id: Option<&str>) -> BridgeResult<EntryDto> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new("not_found", format!("Entry {id} not found")));
        }
        let parent = parent_id.map(str::trim).filter(|s| !s.is_empty());
        store
            .set_parent(id, parent)
            .map_err(BridgeError::from_anyhow)?;
        let all = store.list();
        let entry = Self::find_entry(&all, id)?;
        let empty = HashMap::new();
        Ok(entry_dto(store, entry, &empty))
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
        let empty = HashMap::new();
        Ok(entry_dto(store, entry, &empty))
    }

    pub fn duplicate_entry(&mut self, id: &str, new_title: Option<&str>) -> BridgeResult<EntryDto> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new("not_found", format!("Entry {id} not found")));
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
        let empty = HashMap::new();
        Ok(entry_dto(store, entry, &empty))
    }

    pub fn duplicate_as_markdown(
        &mut self,
        id: &str,
        new_title: Option<&str>,
    ) -> BridgeResult<DocumentDto> {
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
            return Err(BridgeError::new(
                "invalid_arg",
                "Folders cannot be duplicated as Markdown",
            ));
        }
        let doc = store.load(id).map_err(BridgeError::from_anyhow)?;
        let title = new_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} (Markdown)", entry.title));
        let opts = markdown::Options {
            library_dir: Some(store.top_dir()),
            ..Default::default()
        };
        let exported = markdown::write_file_with(&doc, "", &opts).text;
        let mut md_doc = markdown::parse_file(&exported, &title, None);
        if md_doc.props.as_deref().is_none_or(|s| s.is_empty()) {
            md_doc.props = doc.props.clone();
        }
        let new_id = store
            .create_markdown_in(&md_doc, "", entry.meta.parent.as_deref())
            .map_err(BridgeError::from_anyhow)?;
        self.load_document(&new_id)
    }

    pub fn trash_entry(&mut self, id: &str) -> BridgeResult<TrashOpResult> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new("not_found", format!("Entry {id} not found")));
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
        let escaped = escape_regex_literal(q);
        let Some(re) =
            find::compile(&escaped).map_err(|e| BridgeError::new("invalid_arg", e.to_string()))?
        else {
            return Ok(Vec::new());
        };
        let store = self.store_mut()?;
        let all = store.list();
        let mut hits = Vec::new();
        for e in all {
            if e.meta.local() || e.meta.attachment() {
                continue;
            }
            let is_folder = e.meta.folder.is_some();
            let mut title_matches = Vec::new();
            find::find_re_into(
                &RichText::plain(&e.title),
                &re,
                find::MAX_HITS,
                &mut title_matches,
            );

            let mut body_text = e.body.to_string();
            if !is_folder
                && e.meta.kind == DocKind::Doc
                && let Ok(doc) = store.load(&e.id)
            {
                let plain = doc.plain_text();
                if !plain.is_empty() {
                    body_text = plain;
                }
            }
            let mut body_matches = Vec::new();
            find::find_re_into(
                &RichText::plain(&body_text),
                &re,
                find::MAX_HITS,
                &mut body_matches,
            );

            let total = title_matches.len() + body_matches.len();
            if total == 0 {
                continue;
            }
            let snippet = if let Some(first) = body_matches.first() {
                extract_search_snippet(&body_text, first.clone())
            } else {
                collapse_snippet(&body_text, 120)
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

    pub fn get_document_stats(&mut self, id: &str) -> BridgeResult<DocStatsDto> {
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
        let doc = store.load(id).map_err(BridgeError::from_anyhow)?;
        let text = doc_stats::doc_text(&doc);
        Ok(DocStatsDto {
            id: entry.id,
            word_count: doc_stats::word_count(&text),
            char_count: doc_stats::char_count(&text),
            block_count: block_ref::items(&doc).len(),
            created: doc_stats::created(entry.meta.created, doc.props.as_deref()),
            modified: entry.meta.modified,
            format: entry.meta.kind.ext(entry.meta.markdown).to_string(),
        })
    }

    pub fn get_backlinks(&mut self, id: &str) -> BridgeResult<Vec<BacklinkDto>> {
        let store = self.store_mut()?;
        let all = store.list();
        Ok(rich::collect_backlinks(&all, id))
    }

    pub fn export_markdown(&mut self, id: &str) -> BridgeResult<String> {
        let store = self.store_mut()?;
        if !store.has(id) {
            return Err(BridgeError::new(
                "not_found",
                format!("Document {id} not found"),
            ));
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
        store
            .restore_version(id, name)
            .map_err(BridgeError::from_anyhow)?;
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
            "loadDocument" => to_json(self.load_document(s("id").unwrap_or_default())),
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
            "toggleTodo" => {
                let idx = args
                    .get("blockIndex")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(usize::MAX as u64) as usize;
                to_json(self.toggle_todo(s("id").unwrap_or_default(), idx, b("done", false)))
            }
            "createDocument" => to_json(self.create_document(
                s("title").unwrap_or_default(),
                s("parentId"),
                b("markdown", false),
                s("initialMarkdown"),
            )),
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
            "moveEntry" => to_json(self.move_entry(s("id").unwrap_or_default(), s("parentId"))),
            "setPinned" => {
                to_json(self.set_pinned(s("id").unwrap_or_default(), b("pinned", false)))
            }
            "duplicateEntry" => {
                to_json(self.duplicate_entry(s("id").unwrap_or_default(), s("newTitle")))
            }
            "duplicateAsMarkdown" => {
                to_json(self.duplicate_as_markdown(s("id").unwrap_or_default(), s("newTitle")))
            }
            "trashEntry" => to_json(self.trash_entry(s("id").unwrap_or_default())),
            "restoreTrash" => to_json(self.restore_trash(s("id").unwrap_or_default())),
            "purgeTrash" => to_json(self.purge_trash(s("id").unwrap_or_default())),
            "emptyTrash" => to_json(self.empty_trash()),
            "searchDocuments" => to_json(self.search_documents(s("query").unwrap_or_default())),
            "getDocumentStats" => to_json(self.get_document_stats(s("id").unwrap_or_default())),
            "getBacklinks" => to_json(self.get_backlinks(s("id").unwrap_or_default())),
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
                    .map(|(lib, app)| sync_settings::sync_get_overview(&lib, &app));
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
        "syncRunNow" => {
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
                    let _ = state.reload_store();
                }
                Ok(r)
            });
            Some(to_json(res))
        }
        "cloudConnect" => {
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
            let res = get_paths().and_then(|(lib, app)| {
                let r = sync_settings::cloud_sync_now(&lib, &app)?;
                if r.local_mutated {
                    let mut state = lock_state();
                    let _ = state.reload_store();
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
            let res =
                get_paths().and_then(|(lib, app)| sync_settings::backup_create(&lib, &app));
            Some(to_json(res))
        }
        "backupRestore" => {
            let file_name = s("fileName").unwrap_or_default().to_string();
            let res = get_paths().and_then(|(lib, app)| {
                let r = sync_settings::backup_restore(&lib, &app, &file_name)?;
                let mut state = lock_state();
                let _ = state.reload_store();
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

pub fn list_entries(folder_id: Option<&str>, query: Option<&str>) -> String {
    let mut state = lock_state();
    to_json(state.list_entries(folder_id, query))
}

pub fn list_trash() -> String {
    let mut state = lock_state();
    to_json(state.list_trash())
}

pub fn load_document(id: &str) -> String {
    let mut state = lock_state();
    to_json(state.load_document(id))
}

pub fn save_document(id: &str, title: &str, markdown_body: &str) -> String {
    let mut state = lock_state();
    to_json(state.save_document(id, title, markdown_body))
}

pub fn toggle_todo(id: &str, block_index: i32, done: bool) -> String {
    if block_index < 0 {
        return error_json("invalid_arg", "blockIndex must be non-negative");
    }
    let mut state = lock_state();
    to_json(state.toggle_todo(id, block_index as usize, done))
}

pub fn create_document(
    title: &str,
    parent_id: Option<&str>,
    is_markdown: bool,
    initial_markdown: Option<&str>,
) -> String {
    let mut state = lock_state();
    to_json(state.create_document(title, parent_id, is_markdown, initial_markdown))
}

pub fn create_folder(title: &str, parent_id: Option<&str>) -> String {
    let mut state = lock_state();
    to_json(state.create_folder(title, parent_id))
}

pub fn rename_entry(id: &str, new_title: &str) -> String {
    let mut state = lock_state();
    to_json(state.rename_entry(id, new_title))
}

pub fn set_pinned(id: &str, pinned: bool) -> String {
    let mut state = lock_state();
    to_json(state.set_pinned(id, pinned))
}

pub fn duplicate_entry(id: &str, new_title: Option<&str>) -> String {
    let mut state = lock_state();
    to_json(state.duplicate_entry(id, new_title))
}

pub fn duplicate_as_markdown(id: &str, new_title: Option<&str>) -> String {
    let mut state = lock_state();
    to_json(state.duplicate_as_markdown(id, new_title))
}

pub fn trash_entry(id: &str) -> String {
    let mut state = lock_state();
    to_json(state.trash_entry(id))
}

pub fn restore_trash(id: &str) -> String {
    let mut state = lock_state();
    to_json(state.restore_trash(id))
}

pub fn purge_trash(id: &str) -> String {
    let mut state = lock_state();
    to_json(state.purge_trash(id))
}

pub fn search_documents(query: &str) -> String {
    let mut state = lock_state();
    to_json(state.search_documents(query))
}

pub fn get_document_stats(id: &str) -> String {
    let mut state = lock_state();
    to_json(state.get_document_stats(id))
}

pub fn import_guides(chinese: bool) -> String {
    let mut state = lock_state();
    to_json(state.import_guides(chinese))
}

pub fn get_library_info() -> String {
    let mut state = lock_state();
    to_json(state.get_library_info())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{RichBlockDto, RichMarksDto, RichRunDto};
    use fdl_core::docxml;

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

        let root = b.list_entries(None, None).unwrap();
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

        let root = b.list_entries(None, None).unwrap();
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
            align: None,
            bg: None,
            folded: false,
            children: Vec::new(),
            level: None,
            seq: None,
            done: None,
            lang: None,
            caption: None,
            wrap: None,
            lines: None,
            emoji: None,
            border: None,
            text_color: None,
            src: None,
            src_kind: None,
            resolved_url: None,
            width: None,
            height: None,
            ratio: None,
            table: None,
            file_name: None,
            board_svg: None,
            board_scene_json: None,
            countdown_date: None,
            countdown_color: None,
            countdown_duration: None,
            countdown_start: None,
            raw_tag: None,
            raw_xml: None,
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
            blk.runs
                .iter()
                .any(|r| r.text == "Fresh " && r.marks.bold && r.marks.text_color.as_deref() == Some("blue"))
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
        let scene = rich::starter_board_scene().scene_json();
        let saved_board = b
            .save_board(&board.id, "Architecture Board", &scene)
            .unwrap();
        assert!(saved_board.svg.contains("<svg"));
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

        let note = b
            .create_rich_document("History Doc", None, false, Some("# V1\n\nInitial body"), None, None)
            .unwrap();
        let _ = b.save_version_now(&note.id, Some("Baseline")).unwrap();
        let _ = b
            .save_document(&note.id, "History Doc", "# V2\n\nRevised body")
            .unwrap();
        let _ = b.save_version_now(&note.id, Some("Revision 2")).unwrap();
        let versions = b.list_versions(&note.id).unwrap();
        assert!(!versions.is_empty());

        let mermaid = board_db::render_mermaid("flowchart LR\nA[Start] --> B[End]", false, 640.).unwrap();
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
        let rich_id = b.store_mut().unwrap().create_from_in(&rich_doc, None).unwrap();

        let loaded = b.load_document(&rich_id).unwrap();
        assert!(!loaded.lossless_editable);
        assert_eq!(loaded.read_only_reason.as_deref(), Some("rich_xml"));

        let err = b
            .save_document(&rich_id, "Rich Note", "# Overwritten")
            .unwrap_err();
        assert_eq!(err.code, "invalid_arg");

        let todo_idx = loaded
            .blocks
            .iter()
            .find(|blk| blk.kind == "todo")
            .unwrap()
            .index;
        let toggled = b.toggle_todo(&rich_id, todo_idx, true).unwrap();
        assert_eq!(toggled.blocks[todo_idx].done, Some(true));
        let disk_after_toggle = b.store().unwrap().load(&rich_id).unwrap();
        assert!(matches!(disk_after_toggle.blocks[0].kind, BlockKind::Callout { .. }));

        let info = b.get_library_info().unwrap();
        assert!(info.note_count >= 2);
        assert!(info.board_count >= 1);
        assert!(info.database_count >= 1);
        assert!(info.folder_count >= 1);

        let rpc_res: serde_json::Value = serde_json::from_str(&b.dispatch("getLibraryInfo", &serde_json::json!({}))).unwrap();
        assert_eq!(rpc_res["ok"], true);
        assert!(rpc_res["data"]["boardCount"].as_u64().unwrap() >= 1);
    }
}
