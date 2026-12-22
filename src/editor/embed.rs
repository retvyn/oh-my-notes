use super::view::{Editor, EditorEvent};
use crate::board::{BoardEvent, BoardView};
use crate::design::{Button, ButtonGroupSeparator, ButtonSize, Pointer, Toggle, Toolbar};
use crate::editor_theme::Theme;
use crate::editor_ui::icon;
use crate::model::{
    Block, BlockId, Document, EMBED_DEFAULT_HEIGHT, EMBED_MAX_HEIGHT, EMBED_MIN_HEIGHT, EmbedBlock,
    EmbedView, InlineDocLink, InlineKind, Marks, RichText,
};
use crate::shared_store::SharedStore;
use crate::whiteboard::Board;
use fdl_core::vfs::PathExt as _;
use gpui::{prelude::FluentBuilder, *};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

pub(crate) const MAX_EMBED_DEPTH: usize = 1;
const SUMMARY_MAX_BYTES: u64 = 512 * 1024;
const EXCERPT_CHARS: usize = 160;

fn pick(en: &'static str, zh: &'static str) -> &'static str {
    match crate::settings::lang() {
        crate::settings::Lang::Zh => zh,
        crate::settings::Lang::En => en,
        l => crate::l10n::get(l, zh).unwrap_or(en),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EmbedTargetKind {
    Markdown,
    DocxXml,
    Excalidraw,
    Unknown,
}

pub(crate) fn target_kind(path: &Path) -> EmbedTargetKind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("md" | "markdown" | "mdown" | "mdx") => EmbedTargetKind::Markdown,
        Some("xml") => EmbedTargetKind::DocxXml,
        Some("excalidraw") => EmbedTargetKind::Excalidraw,
        _ => EmbedTargetKind::Unknown,
    }
}

fn allowed_embed_roots(doc_dir: Option<&Path>, library_root: &Path, store: Option<&SharedStore>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_root = |p: &Path| {
        let canon = p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf());
        if !roots.contains(&canon) {
            roots.push(canon);
        }
    };
    push_root(library_root);
    if let Some(st) = store {
        for (_, dir) in st.top_keys_dirs() {
            push_root(&dir);
        }
    }
    if let Some(d) = doc_dir {
        let dc = d.fs_canonicalize().unwrap_or_else(|_| d.to_path_buf());
        if !roots.iter().any(|r| dc.starts_with(r)) {
            roots.push(dc);
        }
    }
    roots
}

fn path_within_roots(path: &Path, roots: &[PathBuf]) -> bool {
    let Ok(canon) = path.fs_canonicalize() else {
        return false;
    };
    roots.iter().any(|r| canon.starts_with(r))
}

pub(crate) fn resolve_embed_path_with_store(
    target: &str,
    doc_dir: Option<&Path>,
    library_root: &Path,
    store: Option<&SharedStore>,
) -> Option<PathBuf> {
    let clean = target.trim();
    if clean.is_empty() {
        return None;
    }
    let roots = allowed_embed_roots(doc_dir, library_root, store);
    if let Some(st) = store
        && let Some(p) = st.file_path(clean)
        && p.fs_is_file()
        && fdl_core::markdown::is_embed_doc_path(&p)
        && path_within_roots(&p, &roots)
    {
        return Some(p);
    }
    let space_root = store
        .and_then(|st| doc_dir.and_then(|d| st.folder_of_path(d)).and_then(|k| st.top_path(&k)))
        .unwrap_or_else(|| library_root.to_path_buf());
    resolve_embed_path_in_roots(clean, doc_dir, &space_root, &roots).or_else(|| {
        if space_root != library_root {
            resolve_embed_path_in_roots(clean, doc_dir, library_root, &roots)
        } else {
            None
        }
    })
}

fn resolve_embed_path_in_roots(
    clean: &str,
    doc_dir: Option<&Path>,
    library_root: &Path,
    roots: &[PathBuf],
) -> Option<PathBuf> {
    let direct = PathBuf::from(clean);
    if direct.fs_is_absolute()
        && direct.fs_is_file()
        && fdl_core::markdown::is_embed_doc_path(&direct)
        && path_within_roots(&direct, roots)
    {
        return Some(direct);
    }
    if let Some(dir) = doc_dir {
        let rel = dir.join(clean);
        if rel.fs_is_file() && fdl_core::markdown::is_embed_doc_path(&rel) && path_within_roots(&rel, roots) {
            return Some(rel);
        }
        if let Some(found) = fdl_core::markdown::resolve_embed_target(clean, dir, Some(library_root))
            && path_within_roots(&found, roots)
        {
            return Some(found);
        }
    }
    let from_lib = library_root.join(clean.trim_start_matches('/'));
    if from_lib.fs_is_file() && fdl_core::markdown::is_embed_doc_path(&from_lib) && path_within_roots(&from_lib, roots) {
        return Some(from_lib);
    }
    fdl_core::markdown::resolve_embed_target(clean, library_root, Some(library_root))
        .filter(|found| path_within_roots(found, roots))
}

#[cfg(test)]
pub(crate) fn resolve_embed_path(target: &str, doc_dir: Option<&Path>, library_root: &Path) -> Option<PathBuf> {
    let clean = target.trim();
    if clean.is_empty() {
        return None;
    }
    let roots = allowed_embed_roots(doc_dir, library_root, None);
    resolve_embed_path_in_roots(clean, doc_dir, library_root, &roots)
}

pub(crate) fn is_embed_target_encrypted(path: &Path) -> bool {
    fdl_core::doc_crypto::is_encrypted_ext(path) || fdl_core::doc_crypto::is_encrypted_file(path)
}

pub(crate) fn is_embed_target_locked(path: &Path, target: &str, store: Option<&SharedStore>) -> bool {
    if fdl_core::lock::lock_flag(path) {
        return true;
    }
    let Some(st) = store else {
        return false;
    };
    if !target.is_empty() && st.is_locked(target) {
        return true;
    }
    if let Some(key) = st.folder_of_path(path) {
        if st.top_locked(&key) {
            return true;
        }
        if let Some(top) = st.top_path(&key) {
            let rel_path = path.strip_prefix(&top).ok().map(Path::to_path_buf).or_else(|| {
                let p = path.fs_canonicalize().ok()?;
                let t = top.fs_canonicalize().ok()?;
                p.strip_prefix(&t).ok().map(Path::to_path_buf)
            });
            if let Some(rel_path) = rel_path {
                let rel = rel_path
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                let found = st.listed(|tops| {
                    tops.iter()
                        .filter(|r| r.0 == key)
                        .flat_map(|r| &r.1)
                        .find(|e| e.meta.rel == rel)
                        .map(|e| e.id.clone())
                });
                if let Some(id) = found
                    && st.is_locked(&id)
                {
                    return true;
                }
            }
        }
    }
    false
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EmbedSummary {
    pub title: String,
    pub excerpt: String,
    pub kind: EmbedTargetKind,
    pub path: Option<PathBuf>,
    pub missing: bool,
    pub encrypted: bool,
}

fn trim_excerpt(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
            count += 1;
        }
        for ch in t.chars() {
            if count >= EXCERPT_CHARS {
                out.push('…');
                return out;
            }
            out.push(ch);
            count += 1;
        }
    }
    out
}

pub(crate) fn load_embed_summary_with_store(
    embed: &EmbedBlock,
    doc_dir: Option<&Path>,
    library_root: &Path,
    store: Option<&SharedStore>,
) -> EmbedSummary {
    let fallback_title = embed.display_title();
    let Some(path) = resolve_embed_path_with_store(&embed.target, doc_dir, library_root, store) else {
        return EmbedSummary {
            title: fallback_title,
            excerpt: pick("Document not found", "未找到目标文档").to_string(),
            kind: EmbedTargetKind::Unknown,
            path: None,
            missing: true,
            encrypted: false,
        };
    };
    load_embed_summary_from_path(&path, fallback_title)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn load_embed_summary(embed: &EmbedBlock, doc_dir: Option<&Path>, library_root: &Path) -> EmbedSummary {
    load_embed_summary_with_store(embed, doc_dir, library_root, None)
}

fn load_embed_summary_from_path(path: &Path, fallback_title: String) -> EmbedSummary {
    let path = path.to_path_buf();
    let kind = target_kind(&path);
    if fdl_core::doc_crypto::is_encrypted_ext(&path) {
        return EmbedSummary {
            title: fallback_title,
            excerpt: pick("Encrypted document — open to unlock", "已加密文档 — 请打开后解锁").to_string(),
            kind,
            path: Some(path),
            missing: false,
            encrypted: true,
        };
    }
    let Ok(bytes) = fdl_core::store::read_bounded(&path, SUMMARY_MAX_BYTES) else {
        return EmbedSummary {
            title: fallback_title,
            excerpt: pick("Unable to read embedded document", "无法读取嵌入文档").to_string(),
            kind,
            path: Some(path),
            missing: false,
            encrypted: false,
        };
    };
    if fdl_core::doc_crypto::is_encrypted_bytes(&bytes) {
        return EmbedSummary {
            title: fallback_title,
            excerpt: pick("Encrypted document — open to unlock", "已加密文档 — 请打开后解锁").to_string(),
            kind,
            path: Some(path),
            missing: false,
            encrypted: true,
        };
    }
    let text = String::from_utf8_lossy(&bytes);
    match kind {
        EmbedTargetKind::DocxXml => match fdl_core::docxml::parse(&text) {
            Ok(doc) => {
                let t = doc.title.text.trim();
                let title = if t.is_empty() { fallback_title } else { t.to_string() };
                EmbedSummary {
                    title,
                    excerpt: trim_excerpt(&doc.plain_text()),
                    kind,
                    path: Some(path),
                    missing: false,
                    encrypted: false,
                }
            }
            Err(_) => EmbedSummary {
                title: fallback_title,
                excerpt: String::new(),
                kind,
                path: Some(path),
                missing: false,
                encrypted: false,
            },
        },
        EmbedTargetKind::Markdown => {
            let doc = fdl_core::markdown::parse_file(&text, &fallback_title, path.parent());
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(fallback_title);
            EmbedSummary {
                title,
                excerpt: trim_excerpt(&doc.plain_text()),
                kind,
                path: Some(path),
                missing: false,
                encrypted: false,
            }
        }
        EmbedTargetKind::Excalidraw => {
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(fallback_title);
            let excerpt = match Board::from_scene(&text, EMBED_DEFAULT_HEIGHT) {
                Some(bd) => {
                    let pt = trim_excerpt(&bd.plain_text());
                    if pt.is_empty() {
                        format!(
                            "{} {}",
                            bd.elements.len(),
                            pick("whiteboard elements", "个画板元素")
                        )
                    } else {
                        pt
                    }
                }
                None => pick("Excalidraw whiteboard", "白板文件").to_string(),
            };
            EmbedSummary {
                title,
                excerpt,
                kind,
                path: Some(path),
                missing: false,
                encrypted: false,
            }
        }
        EmbedTargetKind::Unknown => EmbedSummary {
            title: fallback_title,
            excerpt: String::new(),
            kind,
            path: Some(path),
            missing: false,
            encrypted: false,
        },
    }
}

fn ensure_embed_writable(path: &Path, target: &str, store: Option<&SharedStore>) -> anyhow::Result<()> {
    if is_embed_target_encrypted(path) {
        anyhow::bail!("Refusing to overwrite encrypted document");
    }
    if is_embed_target_locked(path, target, store) {
        anyhow::bail!("Refusing to overwrite locked document");
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    ensure_embed_writable(path, "", None)?;
    let parent = path.parent().ok_or_else(|| anyhow::anyhow!("Invalid target path"))?;
    fdl_core::vfs::create_dir_all(parent)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("doc");
    let tmp = parent.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
    fdl_core::vfs::write(&tmp, bytes)?;
    if let Err(err) = fdl_core::zip_io::replace_file(&tmp, path) {
        let _ = fdl_core::vfs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

fn save_embedded_doc_checked(
    path: &Path,
    target: &str,
    doc: &Document,
    is_markdown: bool,
    library_root: &Path,
    store: Option<&SharedStore>,
) -> anyhow::Result<()> {
    ensure_embed_writable(path, target, store)?;
    let bytes = if is_markdown {
        let original = fdl_core::vfs::read_to_string(path).ok();
        let front = original
            .as_deref()
            .map(|s| fdl_core::markdown::front_matter(s.trim_start_matches('\u{feff}')).0.to_string())
            .unwrap_or_default();
        let opts = fdl_core::markdown::Options {
            in_place: true,
            library_dir: Some(library_root),
            dir: path.parent(),
            original: original.as_deref(),
            ..Default::default()
        };
        fdl_core::markdown::write_file_with(doc, &front, &opts).text.into_bytes()
    } else {
        fdl_core::docxml::serialize(doc).into_bytes()
    };
    atomic_write(path, &bytes)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn save_embedded_doc(path: &Path, doc: &Document, is_markdown: bool, library_root: &Path) -> anyhow::Result<()> {
    save_embedded_doc_checked(path, "", doc, is_markdown, library_root, None)
}

fn save_embedded_board_checked(
    path: &Path,
    target: &str,
    board: &Board,
    library_root: &Path,
    store: Option<&SharedStore>,
) -> anyhow::Result<()> {
    ensure_embed_writable(path, target, store)?;
    let json = board.file_json_in(library_root);
    atomic_write(path, json.as_bytes())
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn save_embedded_board(path: &Path, board: &Board, library_root: &Path) -> anyhow::Result<()> {
    save_embedded_board_checked(path, "", board, library_root, None)
}

pub(crate) fn clamp_embed_height(h: f32) -> f32 {
    if !h.is_finite() {
        return EMBED_DEFAULT_HEIGHT;
    }
    h.clamp(EMBED_MIN_HEIGHT, EMBED_MAX_HEIGHT)
}

pub(crate) fn embed_to_link_block_with_id(embed: &EmbedBlock, resolved_id: Option<&str>) -> Block {
    let title = embed.display_title();
    let mut rt = RichText::default();
    let inline = fdl_core::docxml::to_inline(InlineKind::DocLink(InlineDocLink {
        id: resolved_id.unwrap_or(&embed.target).to_string(),
        title,
    }));
    rt.push(
        "\u{fffc}",
        Marks {
            inline: Some(inline),
            ..Marks::default()
        },
    );
    Block::new(crate::model::BlockKind::Text, rt)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn embed_to_link_block(embed: &EmbedBlock) -> Block {
    embed_to_link_block_with_id(embed, None)
}

pub(crate) fn create_embed_block(target: &str, title: Option<&str>, view: EmbedView) -> Block {
    let mut embed = EmbedBlock::new(target, view);
    if let Some(t) = title.filter(|t| !t.trim().is_empty()) {
        embed = embed.with_title(t);
    }
    Block::embed(embed)
}

pub(crate) fn slash_embed_item() -> (&'static str, &'static str, &'static [&'static str]) {
    (
        crate::settings::tr("嵌入文档", "Embed Document"),
        "doc",
        &["embed", "qianru", "qr", "page", "doc", "wiki", "![["],
    )
}

pub(crate) enum EmbedSurface {
    Doc(Entity<Editor>, PathBuf, String, bool, Rc<Cell<u64>>, Rc<Cell<u64>>),
    Board(Entity<BoardView>, PathBuf, String, Rc<Cell<bool>>),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct EmbedHeightDrag {
    pub block: BlockId,
    pub start_y: f32,
    pub start_h: f32,
    pub live_h: f32,
}

#[derive(Clone, Debug)]
pub(crate) enum EmbedAction {
    SwitchView(BlockId, EmbedView),
    ConvertToLink(BlockId),
    OpenTarget(BlockId, String, Option<PathBuf>),
    Delete(BlockId),
}

#[derive(Default)]
pub(crate) struct EmbedUi {
    surfaces: HashMap<BlockId, (String, EmbedSurface, Subscription)>,
    summaries: RefCell<HashMap<String, EmbedSummary>>,
    synced: Cell<Option<(u64, bool, u64)>>,
    surface_gen: u64,
    summary_gen: Cell<u64>,
    pub height_drag: Option<EmbedHeightDrag>,
    pub depth: usize,
    pub ancestors: HashSet<PathBuf>,
}

impl EmbedUi {
    pub fn with_guard(depth: usize, ancestors: HashSet<PathBuf>) -> Self {
        Self {
            depth,
            ancestors,
            ..Default::default()
        }
    }

    pub fn set_self_path(&mut self, path: &Path) {
        self.ancestors
            .insert(path.fs_canonicalize().unwrap_or_else(|_| path.to_path_buf()));
        self.synced.set(None);
    }

    pub fn sync_key(&self) -> Option<(u64, bool, u64)> {
        self.synced.get()
    }

    pub fn mark_synced(&self, key: (u64, bool, u64)) {
        self.synced.set(Some(key));
    }

    pub fn is_cyclic(&self, target_path: Option<&Path>) -> bool {
        target_path.is_some_and(|p| {
            let norm = p.fs_canonicalize().unwrap_or_else(|_| p.to_path_buf());
            self.ancestors.contains(&norm) || self.ancestors.contains(p)
        })
    }

    pub fn allows_preview(&self, target_path: Option<&Path>) -> bool {
        if self.depth >= MAX_EMBED_DEPTH {
            return false;
        }
        !self.is_cyclic(target_path)
    }

    pub fn child_guard(&self, target_path: &Path) -> (usize, HashSet<PathBuf>) {
        let mut next = self.ancestors.clone();
        next.insert(target_path.fs_canonicalize().unwrap_or_else(|_| target_path.to_path_buf()));
        (self.depth.saturating_add(1), next)
    }

    pub fn summary(
        &self,
        embed: &EmbedBlock,
        doc_dir: Option<&Path>,
        library_root: &Path,
        store: Option<&SharedStore>,
    ) -> EmbedSummary {
        let key = format!(
            "{}|{}|{}",
            embed.target,
            doc_dir.map(|d| d.to_string_lossy()).unwrap_or_default(),
            library_root.to_string_lossy()
        );
        self.summaries
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| load_embed_summary_with_store(embed, doc_dir, library_root, store))
            .clone()
    }

    pub fn clear_summaries(&self) {
        self.summaries.borrow_mut().clear();
        self.summary_gen.set(self.summary_gen.get().wrapping_add(1));
    }

    pub fn invalidate_sync(&self) {
        self.synced.set(None);
    }

    pub fn invalidate_cache(&mut self) {
        self.summaries.borrow_mut().clear();
        self.summary_gen.set(self.summary_gen.get().wrapping_add(1));
        self.synced.set(None);
        if !self.surfaces.is_empty() {
            self.surfaces.clear();
            self.surface_gen = self.surface_gen.wrapping_add(1);
        }
    }

    pub fn has_unsaved(&self, cx: &App) -> bool {
        self.surfaces.values().any(|(_, s, _)| match s {
            EmbedSurface::Doc(ed, _, _, _, saved_gen, _) => {
                let er = ed.read(cx);
                (!er.read_only && er.core.generation != saved_gen.get()) || er.has_aux_unsaved(cx)
            }
            EmbedSurface::Board(bv, _, _, dirty) => {
                dirty.get() || bv.read(cx).has_unsaved_drawer()
            }
        })
    }

    pub fn summary_gen(&self) -> u64 {
        self.summary_gen.get()
    }

    pub fn start_height_drag(&mut self, block: BlockId, start_y: f32, start_h: f32) {
        let h = clamp_embed_height(start_h);
        self.height_drag = Some(EmbedHeightDrag {
            block,
            start_y,
            start_h: h,
            live_h: h,
        });
    }

    pub fn update_height_drag(&mut self, cur_y: f32) -> Option<f32> {
        let drag = self.height_drag.as_mut()?;
        drag.live_h = clamp_embed_height(drag.start_h + (cur_y - drag.start_y));
        Some(drag.live_h)
    }

    pub fn finish_height_drag(&mut self) -> Option<(BlockId, f32)> {
        self.height_drag.take().map(|d| (d.block, clamp_embed_height(d.live_h)))
    }

    pub fn overrides(&self) -> Vec<(BlockId, u64)> {
        let mut out = Vec::new();
        if let Some(d) = self.height_drag {
            let mut h = rustc_hash::FxHasher::default();
            d.live_h.to_bits().hash(&mut h);
            out.push((d.block, h.finish() | 1));
        }
        if self.surface_gen > 0 {
            for &id in self.surfaces.keys() {
                if self.height_drag.is_some_and(|d| d.block == id) {
                    continue;
                }
                out.push((id, self.surface_gen.wrapping_mul(0x9e37_79b9) | 1));
            }
        }
        out
    }

    pub fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.surfaces.values().any(|(_, s, _)| match s {
            EmbedSurface::Doc(ed, ..) => ed.read(cx).holds_focus(window, cx),
            EmbedSurface::Board(bv, ..) => bv.read(cx).focus.contains_focused(window, cx),
        })
    }

    pub fn save_all(&self, library_root: &Path, cx: &mut App) -> anyhow::Result<()> {
        let store = cx.try_global::<SharedStore>().cloned();
        let items: Vec<_> = self
            .surfaces
            .values()
            .map(|(_, s, _)| match s {
                EmbedSurface::Doc(ed, p, target, is_md, saved_gen, disk_mtime) => {
                    (Some((ed.clone(), p.clone(), target.clone(), *is_md, saved_gen.clone(), disk_mtime.clone())), None)
                }
                EmbedSurface::Board(bv, p, target, dirty) => {
                    (None, Some((bv.clone(), p.clone(), target.clone(), dirty.clone())))
                }
            })
            .collect();
        let mut first_err: Option<anyhow::Error> = None;
        for (doc_item, board_item) in items {
            if let Some((ed, path, target, is_md, saved_gen, disk_mtime)) = doc_item {
                ed.update(cx, |child, cx| {
                    child.commit_tables(cx);
                    child.save_table_notes(cx);
                    child.save_board_notes(cx);
                    child.save_embeds(cx);
                });
                let read_only = ed.read(cx).read_only;
                let cur_gen = ed.read(cx).core.generation;
                if !read_only
                    && cur_gen != saved_gen.get()
                    && !is_embed_target_encrypted(&path)
                    && !is_embed_target_locked(&path, &target, store.as_ref())
                {
                    let committed = ed.read(cx).core.committed_doc();
                    match save_embedded_doc_checked(&path, &target, committed.as_ref(), is_md, library_root, store.as_ref()) {
                        Ok(()) => {
                            saved_gen.set(cur_gen);
                            if let Some((_, m)) = fdl_core::vfs::file_times(&path) {
                                disk_mtime.set(m);
                            }
                            crate::cloud::Cloud::saved(&path, cx);
                        }
                        Err(e) => {
                            log::error!("embedded doc save failed {}: {e:#}", path.display());
                            if first_err.is_none() {
                                first_err = Some(e);
                            }
                        }
                    }
                }
            }
            if let Some((bv, path, target, dirty)) = board_item {
                bv.update(cx, |v, cx| v.flush_note_drawer(cx));
                if dirty.get()
                    && !bv.read(cx).read_only_locked
                    && !is_embed_target_encrypted(&path)
                    && !is_embed_target_locked(&path, &target, store.as_ref())
                {
                    let bd = bv.read(cx).board();
                    match save_embedded_board_checked(&path, &target, &bd, library_root, store.as_ref()) {
                        Ok(()) => {
                            dirty.set(false);
                            crate::cloud::Cloud::saved(&path, cx);
                        }
                        Err(e) => {
                            log::error!("embedded board save failed {}: {e:#}", path.display());
                            if first_err.is_none() {
                                first_err = Some(e);
                            }
                        }
                    }
                }
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    pub fn sync_preview(
        &mut self,
        id: BlockId,
        embed: &EmbedBlock,
        doc_dir: Option<&Path>,
        library_root: &Path,
        read_only: bool,
        window: &mut Window,
        cx: &mut Context<Editor>,
    ) {
        let store = cx.try_global::<SharedStore>().cloned();
        let resolved = resolve_embed_path_with_store(&embed.target, doc_dir, library_root, store.as_ref());
        if embed.view != EmbedView::Preview || !self.allows_preview(resolved.as_deref()) {
            if self.surfaces.remove(&id).is_some() {
                self.surface_gen = self.surface_gen.wrapping_add(1);
            }
            return;
        }
        let Some(path) = resolved else {
            if self.surfaces.remove(&id).is_some() {
                self.surface_gen = self.surface_gen.wrapping_add(1);
            }
            return;
        };
        if is_embed_target_encrypted(&path) {
            if self.surfaces.remove(&id).is_some() {
                self.surface_gen = self.surface_gen.wrapping_add(1);
            }
            return;
        }
        let effective_read_only = read_only || is_embed_target_locked(&path, &embed.target, store.as_ref());
        let key = path.to_string_lossy().into_owned();
        if let Some((k, surface, _)) = self.surfaces.get(&id)
            && k == &key
        {
            match surface {
                EmbedSurface::Doc(ed, p, _, is_md, saved_gen, disk_mtime) => {
                    let ed = ed.clone();
                    if ed.read(cx).read_only != effective_read_only {
                        ed.update(cx, |child, cx| child.set_read_only(effective_read_only, cx));
                    }
                    let clean = ed.read(cx).core.generation == saved_gen.get();
                    if clean
                        && let Some((_, now_m)) = fdl_core::vfs::file_times(p)
                        && now_m != disk_mtime.get()
                        && let Ok(bytes) = fdl_core::store::read_bounded(p, 8 * 1024 * 1024)
                        && !fdl_core::doc_crypto::is_encrypted_bytes(&bytes)
                    {
                        let text = String::from_utf8_lossy(&bytes);
                        let parsed = if *is_md {
                            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                            let mut d = fdl_core::markdown::parse_file(&text, stem, p.parent());
                            if let Some(dir) = p.parent() {
                                fdl_core::markdown::wiki_images(&mut d.blocks, dir, Some(library_root));
                                fdl_core::markdown::wiki_embeds_resolve(&mut d.blocks, dir, Some(library_root));
                            }
                            Some(d)
                        } else {
                            fdl_core::docxml::parse(&text).ok()
                        };
                        if let Some(doc) = parsed {
                            disk_mtime.set(now_m);
                            ed.update(cx, |child, cx| {
                                child.modified = now_m;
                                child.receive_external(&doc, cx);
                            });
                            saved_gen.set(ed.read(cx).core.generation);
                        }
                    }
                }
                EmbedSurface::Board(bv, ..) => {
                    let bv = bv.clone();
                    if bv.read(cx).read_only_locked != effective_read_only {
                        bv.update(cx, |b, cx| b.set_read_only(effective_read_only, cx));
                    }
                }
            }
            return;
        }
        let kind = target_kind(&path);
        let Ok(bytes) = fdl_core::store::read_bounded(&path, 8 * 1024 * 1024) else {
            return;
        };
        if fdl_core::doc_crypto::is_encrypted_bytes(&bytes) {
            return;
        }
        let text = String::from_utf8_lossy(&bytes);
        let root_buf = library_root.to_path_buf();
        let target_str = embed.target.clone();
        match kind {
            EmbedTargetKind::DocxXml | EmbedTargetKind::Markdown => {
                let is_md = kind == EmbedTargetKind::Markdown;
                let doc = if is_md {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                    let mut d = fdl_core::markdown::parse_file(&text, stem, path.parent());
                    if let Some(dir) = path.parent() {
                        fdl_core::markdown::wiki_images(&mut d.blocks, dir, Some(library_root));
                        fdl_core::markdown::wiki_embeds_resolve(&mut d.blocks, dir, Some(library_root));
                    }
                    d
                } else {
                    match fdl_core::docxml::parse(&text) {
                        Ok(d) => d,
                        Err(_) => return,
                    }
                };
                let modified = fdl_core::vfs::file_times(&path).map_or(0, |(_, m)| m);
                let child_dir = path.parent().map(Path::to_path_buf);
                let child_path = path.clone();
                let (child_depth, child_ancestors) = self.child_guard(&path);
                let ed = cx.new(|cx| {
                    let mut e = Editor::new(doc, modified, None, window, cx);
                    e.embedded = true;
                    e.markdown = is_md;
                    e.core.markdown = is_md;
                    e.doc_dir = child_dir;
                    e.embeds = EmbedUi::with_guard(child_depth, child_ancestors);
                    e.embeds.set_self_path(&child_path);
                    if effective_read_only {
                        e.set_read_only(true, cx);
                    }
                    e
                });
                let saved_gen = Rc::new(Cell::new(ed.read(cx).core.generation));
                let saved_gen_sub = saved_gen.clone();
                let disk_mtime = Rc::new(Cell::new(modified));
                let disk_mtime_sub = disk_mtime.clone();
                let save_path = path.clone();
                let target_sub = target_str.clone();
                let pending_save: Rc<RefCell<Option<Task<()>>>> = Rc::new(RefCell::new(None));
                let sub = cx.subscribe_in(&ed, window, move |host, child, ev: &EditorEvent, _window, cx| match ev {
                    EditorEvent::Save => {
                        pending_save.borrow_mut().take();
                        if child.update(cx, |c, cx| c.reject_read_only_edit(cx)) {
                            return;
                        }
                        if child.read(cx).read_only {
                            return;
                        }
                        let st = cx.try_global::<SharedStore>();
                        let committed = child.read(cx).core.committed_doc();
                        match save_embedded_doc_checked(&save_path, &target_sub, committed.as_ref(), is_md, &root_buf, st) {
                            Ok(()) => {
                                saved_gen_sub.set(child.read(cx).core.generation);
                                if let Some((_, m)) = fdl_core::vfs::file_times(&save_path) {
                                    disk_mtime_sub.set(m);
                                }
                                crate::cloud::Cloud::saved(&save_path, cx);
                                cx.emit(EditorEvent::LibraryChanged);
                            }
                            Err(e) => {
                                log::error!("embedded doc save failed {}: {e:#}", save_path.display());
                                host.toast_kind(
                                    crate::ui::ToastKind::Error,
                                    &crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&e.to_string())),
                                    cx,
                                );
                            }
                        }
                    }
                    EditorEvent::Changed => {
                        if child.update(cx, |c, cx| c.reject_read_only_edit(cx)) {
                            return;
                        }
                        if child.read(cx).read_only {
                            return;
                        }
                        let child_w = child.downgrade();
                        let save_path = save_path.clone();
                        let target_sub = target_sub.clone();
                        let root_buf = root_buf.clone();
                        let saved_gen_sub = saved_gen_sub.clone();
                        let disk_mtime_sub = disk_mtime_sub.clone();
                        *pending_save.borrow_mut() = Some(cx.spawn(async move |host_w, cx| {
                            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                            let _ = host_w.update(cx, |host, cx| {
                                let Some(ch) = child_w.upgrade() else { return };
                                if ch.read(cx).read_only {
                                    return;
                                }
                                let cur_gen = ch.read(cx).core.generation;
                                if cur_gen == saved_gen_sub.get() {
                                    return;
                                }
                                let st = cx.try_global::<SharedStore>();
                                let committed = ch.read(cx).core.committed_doc();
                                match save_embedded_doc_checked(&save_path, &target_sub, committed.as_ref(), is_md, &root_buf, st) {
                                    Ok(()) => {
                                        saved_gen_sub.set(cur_gen);
                                        if let Some((_, m)) = fdl_core::vfs::file_times(&save_path) {
                                            disk_mtime_sub.set(m);
                                        }
                                        crate::cloud::Cloud::saved(&save_path, cx);
                                        cx.emit(EditorEvent::LibraryChanged);
                                    }
                                    Err(e) => {
                                        log::error!("embedded doc autosave failed {}: {e:#}", save_path.display());
                                        host.toast_kind(
                                            crate::ui::ToastKind::Error,
                                            &crate::localized_format!("保存失败：{}", "Could not save: {}", crate::settings::diagnostic(&e.to_string())),
                                            cx,
                                        );
                                    }
                                }
                            });
                        }));
                    }
                    EditorEvent::OpenDoc(doc_id) => cx.emit(EditorEvent::OpenDoc(doc_id.clone())),
                    EditorEvent::OpenDocAt(doc_id, ord) => cx.emit(EditorEvent::OpenDocAt(doc_id.clone(), *ord)),
                    EditorEvent::OpenPath(p) => cx.emit(EditorEvent::OpenPath(p.clone())),
                    EditorEvent::OpenRelative(url) => cx.emit(EditorEvent::OpenRelative(url.clone())),
                    EditorEvent::OpenAiSettings => cx.emit(EditorEvent::OpenAiSettings),
                    _ => {}
                });
                self.surfaces
                    .insert(id, (key, EmbedSurface::Doc(ed, path, target_str, is_md, saved_gen, disk_mtime), sub));
                self.surface_gen = self.surface_gen.wrapping_add(1);
            }
            EmbedTargetKind::Excalidraw => {
                let Some(board) = Board::from_scene(&text, embed.clamped_height()) else {
                    return;
                };
                let view = cx.new(|cx| {
                    let mut bv = BoardView::new(Arc::new(board), None, window, cx);
                    if effective_read_only {
                        bv.set_read_only(true, cx);
                    }
                    bv
                });
                let dirty = Rc::new(Cell::new(false));
                let dirty_sub = dirty.clone();
                let save_path = path.clone();
                let target_sub = target_str.clone();
                let sub = cx.subscribe_in(&view, window, move |_host, bv, ev: &BoardEvent, window, cx| match ev {
                    BoardEvent::Changed => {
                        if bv.read(cx).read_only_locked {
                            return;
                        }
                        dirty_sub.set(true);
                        let st = cx.try_global::<SharedStore>();
                        let bd = bv.read(cx).board();
                        if save_embedded_board_checked(&save_path, &target_sub, &bd, &root_buf, st).is_ok() {
                            dirty_sub.set(false);
                        }
                    }
                    BoardEvent::Toast(tone, msg) => {
                        let (ws, tone, msg) = (window.root::<crate::app::Workspace>().flatten(), *tone, msg.clone());
                        cx.defer(move |cx| {
                            if let Some(ws) = ws {
                                ws.update(cx, |ws, cx| ws.show_toast_kind(tone, &msg, cx));
                            }
                        });
                    }
                    BoardEvent::OpenLink(url) => {
                        let (ws, handle, url) = (window.root::<crate::app::Workspace>().flatten(), window.window_handle(), url.clone());
                        cx.defer(move |cx| {
                            let Some(ws) = ws else { return };
                            let _ = handle.update(cx, |_, window, cx| ws.update(cx, |ws, cx| {
                                if url.to_ascii_lowercase().starts_with(&format!("{}:", fdl_core::app_url::SCHEME)) {
                                    ws.open_link(&url, window, cx)
                                } else {
                                    ws.open_relative(&url, window, cx)
                                }
                            }));
                        });
                    }
                    BoardEvent::Close => {}
                });
                self.surfaces
                    .insert(id, (key, EmbedSurface::Board(view, path, target_str, dirty), sub));
                self.surface_gen = self.surface_gen.wrapping_add(1);
            }
            EmbedTargetKind::Unknown => {}
        }
    }

    pub fn surface(&self, id: BlockId) -> Option<&EmbedSurface> {
        self.surfaces.get(&id).map(|(_, s, _)| s)
    }

    pub fn retain_blocks(&mut self, live: &HashSet<BlockId>) {
        let before = self.surfaces.len();
        self.surfaces.retain(|id, _| live.contains(id));
        if self.surfaces.len() != before {
            self.surface_gen = self.surface_gen.wrapping_add(1);
        }
    }
}

fn target_icon_name(kind: EmbedTargetKind) -> &'static str {
    match kind {
        EmbedTargetKind::Excalidraw => "board",
        EmbedTargetKind::Markdown | EmbedTargetKind::DocxXml => "doc",
        EmbedTargetKind::Unknown => "file-text",
    }
}

pub(crate) fn render_embed_hover_bar(
    id: BlockId,
    embed: &EmbedBlock,
    summary: &EmbedSummary,
    preview_allowed: bool,
    read_only: bool,
    on_action: impl Fn(EmbedAction, &mut Editor, &mut Window, &mut Context<Editor>) + Clone + 'static,
    cx: &mut Context<Editor>,
) -> AnyElement {
    let target = embed.target.clone();
    let path = summary.path.clone();
    let can_preview = preview_allowed && !summary.missing && !summary.encrypted;
    let is_card = embed.view == EmbedView::Card || !can_preview;
    let is_preview = embed.view == EmbedView::Preview && can_preview;

    let act_link = on_action.clone();
    let act_card = on_action.clone();
    let act_preview = on_action.clone();
    let act_open = on_action.clone();
    let act_delete = on_action;

    Toolbar::new(("embed-bar", id.0))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
        })
        .when(!read_only, |d| {
            d.child(
                Toggle::new(("embed-v-link", id.0))
                    .editor_icon("view-text")
                    .label(pick("Link", "链接视图"))
                    .pressed(false)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            act_link(EmbedAction::ConvertToLink(id), e, window, cx);
                        }),
                    ),
            )
            .child(
                Toggle::new(("embed-v-card", id.0))
                    .editor_icon("view-card")
                    .label(pick("Card", "卡片视图"))
                    .pressed(is_card)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            act_card(EmbedAction::SwitchView(id, EmbedView::Card), e, window, cx);
                        }),
                    ),
            )
            .child(
                Toggle::new(("embed-v-preview", id.0))
                    .editor_icon("view-preview")
                    .label(pick("Preview", "预览视图"))
                    .pressed(is_preview)
                    .disabled(!can_preview)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            if can_preview {
                                act_preview(EmbedAction::SwitchView(id, EmbedView::Preview), e, window, cx);
                            }
                        }),
                    ),
            )
            .child(ButtonGroupSeparator::new())
        })
        .child(
            Button::ghost(("embed-v-open", id.0))
                .sized(ButtonSize::Sm)
                .editor_icon("maximize")
                .label(pick("Open", "打开"))
                .disabled(summary.missing)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        act_open(EmbedAction::OpenTarget(id, target.clone(), path.clone()), e, window, cx);
                    }),
                ),
        )
        .when(!read_only, |d| {
            d.child(ButtonGroupSeparator::new()).child(
                Button::ghost(("embed-v-del", id.0))
                    .sized(ButtonSize::Sm)
                    .editor_icon("trash-2")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            act_delete(EmbedAction::Delete(id), e, window, cx);
                        }),
                    ),
            )
        })
        .into_any_element()
}

pub(crate) fn render_embed_card(
    id: BlockId,
    embed: &EmbedBlock,
    summary: &EmbedSummary,
    nested_guard: bool,
    cyclic_guard: bool,
    read_only: bool,
    on_action: impl Fn(EmbedAction, &mut Editor, &mut Window, &mut Context<Editor>) + Clone + 'static,
    cx: &mut Context<Editor>,
) -> AnyElement {
    let group = SharedString::from(format!("embed-card-{}", id.0));
    let target = embed.target.clone();
    let path = summary.path.clone();
    let open_act = on_action.clone();
    let hover_bar = render_embed_hover_bar(id, embed, summary, !nested_guard && !summary.encrypted, read_only, on_action, cx);
    let badge = if summary.encrypted {
        Some(crate::settings::tr("已加密", "Encrypted"))
    } else if cyclic_guard {
        Some(crate::settings::tr("循环引用已折叠为卡片", "Circular embed shown as card"))
    } else if nested_guard {
        Some(crate::settings::tr("嵌套预览已折叠为卡片", "Nested preview shown as card"))
    } else if summary.missing {
        Some(crate::settings::tr("缺失", "Missing"))
    } else {
        None
    };
    let card_icon = if summary.encrypted { "lock" } else { target_icon_name(summary.kind) };

    div()
        .id(("embed-card", id.0))
        .group(group.clone())
        .relative()
        .w_full()
        .px(px(14.))
        .py(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(Theme::line_border())
        .bg(Theme::bg_overlay())
        .hover(|s| s.border_color(Theme::primary()))
        .when(!summary.missing, |d| {
            d.cursor_control().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    open_act(EmbedAction::OpenTarget(id, target.clone(), path.clone()), e, window, cx);
                }),
            )
        })
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(
                    div()
                        .flex_none()
                        .mt(px(2.))
                        .size(px(24.))
                        .rounded(px(6.))
                        .bg(Theme::bg_body())
                        .border_1()
                        .border_color(Theme::line_border())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(card_icon, 15., Theme::primary())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Theme::text())
                                        .truncate()
                                        .child(summary.title.clone()),
                                )
                                .when_some(badge, |d, b| {
                                    d.child(
                                        div()
                                            .px(px(6.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(Theme::bg_body())
                                            .text_size(px(11.))
                                            .text_color(Theme::text_caption())
                                            .child(b),
                                    )
                                }),
                        )
                        .when(!summary.excerpt.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(px(18.))
                                    .text_color(Theme::text_caption())
                                    .line_clamp(2)
                                    .child(summary.excerpt.clone()),
                            )
                        }),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px(6.))
                .right(px(8.))
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(hover_bar),
        )
        .into_any_element()
}

pub(crate) fn render_embed_preview(
    id: BlockId,
    embed: &EmbedBlock,
    ui: &EmbedUi,
    summary: &EmbedSummary,
    read_only: bool,
    on_action: impl Fn(EmbedAction, &mut Editor, &mut Window, &mut Context<Editor>) + Clone + 'static,
    on_resize_start: impl Fn(BlockId, f32, f32, &mut Editor, &mut Window, &mut Context<Editor>) + Clone + 'static,
    cx: &mut Context<Editor>,
) -> AnyElement {
    let cyclic = ui.is_cyclic(summary.path.as_deref());
    let guard_allows = ui.allows_preview(summary.path.as_deref());
    let preview_allowed = guard_allows && !summary.encrypted;
    if embed.view == EmbedView::Card || !preview_allowed || summary.missing {
        return render_embed_card(id, embed, summary, !guard_allows, cyclic, read_only, on_action, cx);
    }

    let group = SharedString::from(format!("embed-preview-{}", id.0));
    let height = ui
        .height_drag
        .filter(|d| d.block == id)
        .map(|d| d.live_h)
        .unwrap_or_else(|| embed.clamped_height());
    let target = embed.target.clone();
    let path = summary.path.clone();
    let open_act = on_action.clone();
    let hover_bar = render_embed_hover_bar(id, embed, summary, true, read_only, on_action, cx);

    let body: AnyElement = match ui.surface(id) {
        Some(EmbedSurface::Doc(ed, ..)) => div()
            .id(("embed-scroll", id.0))
            .size_full()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(ed.clone())
            .into_any_element(),
        Some(EmbedSurface::Board(bv, ..)) => div()
            .size_full()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(bv.clone())
            .into_any_element(),
        None => div()
            .size_full()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(Theme::text_caption())
                    .child(if summary.excerpt.is_empty() {
                        pick("Loading embedded preview…", "正在加载嵌入预览…").to_string()
                    } else {
                        summary.excerpt.clone()
                    }),
            )
            .into_any_element(),
    };

    let resize_handle = (!read_only).then(|| {
        div()
            .id(("embed-resize", id.0))
            .h(px(10.))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::ResizeUpDown)
            .hover(|s| s.bg(Theme::fill_hover()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    on_resize_start(id, f32::from(ev.position.y), height, e, window, cx);
                }),
            )
            .child(div().w(px(36.)).h(px(3.)).rounded_full().bg(Theme::line_border()))
    });

    div()
        .id(("embed-preview", id.0))
        .group(group.clone())
        .relative()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(Theme::line_border())
        .bg(Theme::bg_body())
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(34.))
                .px(px(12.))
                .border_b_1()
                .border_color(Theme::line_border())
                .bg(Theme::bg_overlay())
                .rounded_t(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .cursor_control()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                open_act(EmbedAction::OpenTarget(id, target.clone(), path.clone()), e, window, cx);
                            }),
                        )
                        .child(icon(target_icon_name(summary.kind), 14., Theme::primary()))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(Theme::text())
                                .truncate()
                                .child(summary.title.clone()),
                        ),
                ),
        )
        .child(div().w_full().h(px(height)).overflow_hidden().child(body))
        .children(resize_handle)
        .child(
            div()
                .absolute()
                .top(px(4.))
                .right(px(8.))
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(hover_bar),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        EmbedTargetKind, EmbedUi, clamp_embed_height, embed_to_link_block, load_embed_summary,
        save_embedded_doc,
    };
    use crate::model::{Block, Document, EMBED_MAX_HEIGHT, EMBED_MIN_HEIGHT, EmbedBlock, EmbedView, RichText};
    use fdl_core::vfs::PathExt as _;
    use std::collections::HashSet;

    #[test]
    fn recursion_guard_blocks_nested_depth_and_cycles() {
        let dir = fdl_core::vfs::TestDir::new("omn-embed-guard");
        let page = dir.join("self.md");
        std::fs::write(&page, "# Self\n").unwrap();

        let root_ui = EmbedUi::default();
        assert!(root_ui.allows_preview(Some(&page)));

        let nested_ui = EmbedUi::with_guard(1, HashSet::new());
        assert!(!nested_ui.allows_preview(Some(&page)));

        let mut ancestors = HashSet::new();
        ancestors.insert(page.fs_canonicalize().unwrap_or_else(|_| page.clone()));
        let cyclic_ui = EmbedUi::with_guard(0, ancestors);
        assert!(!cyclic_ui.allows_preview(Some(&page)));

        let (child_depth, child_ancestors) = root_ui.child_guard(&page);
        let child_ui = EmbedUi::with_guard(child_depth, child_ancestors);
        assert!(!child_ui.allows_preview(Some(&page)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_and_round_trip_save_work_for_md_xml_and_excalidraw() {
        let dir = fdl_core::vfs::TestDir::new("omn-embed-io");
        let r = dir.path();
        let md_path = r.join("Plan.md");
        let xml_path = r.join("Spec.xml");
        let board_path = r.join("Canvas.excalidraw");
        std::fs::write(&md_path, "---\ntags: [q4]\n---\n# Plan\n\nInitial line\n").unwrap();
        std::fs::write(&xml_path, "<title>Spec Title</title>\n<p>First XML paragraph</p>\n").unwrap();
        std::fs::write(&board_path, r#"{"type":"excalidraw","elements":[]}"#).unwrap();

        let md_sum = load_embed_summary(&EmbedBlock::new("Plan", EmbedView::Card), Some(r), r);
        assert!(!md_sum.missing);
        assert_eq!(md_sum.kind, EmbedTargetKind::Markdown);
        assert!(md_sum.excerpt.contains("Initial line"), "{}", md_sum.excerpt);

        let xml_sum = load_embed_summary(&EmbedBlock::new("Spec", EmbedView::Card), Some(r), r);
        assert!(!xml_sum.missing);
        assert_eq!(xml_sum.kind, EmbedTargetKind::DocxXml);
        assert_eq!(xml_sum.title, "Spec Title");
        assert!(xml_sum.excerpt.contains("First XML paragraph"), "{}", xml_sum.excerpt);

        let bd_sum = load_embed_summary(&EmbedBlock::new("Canvas", EmbedView::Card), Some(r), r);
        assert!(!bd_sum.missing);
        assert_eq!(bd_sum.kind, EmbedTargetKind::Excalidraw);

        let miss_sum = load_embed_summary(&EmbedBlock::new("Ghost", EmbedView::Card), Some(r), r);
        assert!(miss_sum.missing);

        let mut edited_md = fdl_core::markdown::parse_file("---\ntags: [q4]\n---\n# Plan\n\nEdited line\n", "Plan", Some(r));
        edited_md.blocks.push(Block::text("Extra note"));
        save_embedded_doc(&md_path, &edited_md, true, r).unwrap();
        let disk_md = std::fs::read_to_string(&md_path).unwrap();
        assert!(disk_md.contains("tags: [q4]") && disk_md.contains("Extra note"), "{disk_md}");

        let edited_xml = Document { title: RichText::plain("Updated Spec"), blocks: vec![Block::text("Saved back")], ..Default::default() };
        save_embedded_doc(&xml_path, &edited_xml, false, r).unwrap();
        assert!(std::fs::read_to_string(&xml_path).unwrap().contains("Saved back"));

        let link_blk = embed_to_link_block(&EmbedBlock::new("Plan.md", EmbedView::Preview).with_title("My Plan"));
        assert!(link_blk.text.runs.iter().any(|run| run.marks.inline.as_ref().and_then(|i| i.doc_link()).is_some_and(|l| l.title == "My Plan")));

        assert_eq!(clamp_embed_height(40.), EMBED_MIN_HEIGHT);
        assert_eq!(clamp_embed_height(1200.), EMBED_MAX_HEIGHT);
        assert_eq!(clamp_embed_height(420.), 420.);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encrypted_and_locked_targets_do_not_leak_or_overwrite() {
        use super::{is_embed_target_encrypted, is_embed_target_locked, save_embedded_board};
        use crate::whiteboard::Board;

        let dir = fdl_core::vfs::TestDir::new("omn-embed-sec");
        let r = dir.path();

        let enc_path = r.join("Secret.md");
        let enc_payload = format!(
            "{}\n{{\"v\":1,\"alg\":\"xchacha20poly1305\"}}\nSECRET_CIPHERTEXT_TOKEN\n",
            fdl_core::doc_crypto::ENVELOPE_MAGIC_LINE
        );
        std::fs::write(&enc_path, &enc_payload).unwrap();
        assert!(is_embed_target_encrypted(&enc_path));

        let sum = load_embed_summary(&EmbedBlock::new("Secret.md", EmbedView::Preview), Some(r), r);
        assert!(sum.encrypted);
        assert!(!sum.missing);
        assert!(!sum.excerpt.contains("OMN-ENCRYPTED-V1"));
        assert!(!sum.excerpt.contains("SECRET_CIPHERTEXT_TOKEN"));

        let overwrite_doc = Document { title: RichText::plain("Pwned"), blocks: vec![Block::text("Plaintext")], ..Default::default() };
        assert!(save_embedded_doc(&enc_path, &overwrite_doc, true, r).is_err());
        assert_eq!(std::fs::read_to_string(&enc_path).unwrap(), enc_payload);

        let locked_doc = r.join("Locked.md");
        let locked_original = "# Locked\n\nOriginal body\n";
        std::fs::write(&locked_doc, locked_original).unwrap();
        let locked_board = r.join("Locked.excalidraw");
        let locked_board_original = r#"{"type":"excalidraw","elements":[]}"#;
        std::fs::write(&locked_board, locked_board_original).unwrap();
        fdl_core::lock::set_lock_flag(&locked_doc, true).unwrap();
        fdl_core::lock::set_lock_flag(&locked_board, true).unwrap();

        assert!(is_embed_target_locked(&locked_doc, "", None));
        assert!(is_embed_target_locked(&locked_board, "", None));
        assert!(save_embedded_doc(&locked_doc, &overwrite_doc, true, r).is_err());
        assert!(save_embedded_board(&locked_board, &Board::default(), r).is_err());
        assert_eq!(std::fs::read_to_string(&locked_doc).unwrap(), locked_original);
        assert_eq!(std::fs::read_to_string(&locked_board).unwrap(), locked_board_original);

        let _ = fdl_core::lock::set_lock_flag(&locked_doc, false);
        let _ = fdl_core::lock::set_lock_flag(&locked_board, false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn embed_resolution_blocks_traversal_and_absolute_escape() {
        use super::resolve_embed_path;

        let outside = fdl_core::vfs::TestDir::new("omn-embed-outside");
        let vault = fdl_core::vfs::TestDir::new("omn-embed-vault");
        let secret = outside.path().join("SecretOutside.md");
        std::fs::write(&secret, "# Secret\n\nOutside vault\n").unwrap();
        let inside = vault.path().join("Inside.md");
        std::fs::write(&inside, "# Inside\n\nAllowed\n").unwrap();

        let outside_name = outside.path().file_name().unwrap().to_string_lossy();
        let rel_escape = format!("../{outside_name}/SecretOutside.md");
        assert!(resolve_embed_path(&rel_escape, Some(vault.path()), vault.path()).is_none());
        assert!(resolve_embed_path(&secret.to_string_lossy(), Some(vault.path()), vault.path()).is_none());
        assert_eq!(
            resolve_embed_path("Inside.md", Some(vault.path()), vault.path()).as_deref(),
            Some(inside.as_path())
        );

        let _ = std::fs::remove_dir_all(&outside);
        let _ = std::fs::remove_dir_all(&vault);
    }
}
