use super::core::{Core, EditKind, Pos, Selection};
use super::render::R;
use super::view::{Editor, EditorEvent};
use crate::editor_theme::Theme;
use crate::model::{Block, BlockId, BlockKind, InlineDocLink, RichText};
use crate::shared_store::SharedStore;
use crate::table::style::{INLINE_MAX_H, INLINE_MIN_H};
use crate::table::{BaseState, DEFAULT_HEIGHT, TableEvent, TableRef, TableView};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
enum ResizeDrag {
    Width { id: BlockId, x0: f32, w0: f32, dir: f32, w: f32 },
    Height { id: BlockId, y0: f32, h0: f32, h: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResolvedKind {
    Sqlite,
    BaseFile,
    Folder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ResolvedTarget {
    path: PathBuf,
    kind: ResolvedKind,
    doc_id: Option<String>,
    title: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RebindAction {
    None,
    UpdateMeta,
    MoveInPlace,
    Reopen,
}

fn rebind_action(prev: &ResolvedTarget, next: &ResolvedTarget) -> RebindAction {
    if prev.path == next.path && prev.kind == next.kind {
        if prev.title == next.title && prev.doc_id == next.doc_id {
            RebindAction::None
        } else {
            RebindAction::UpdateMeta
        }
    } else if prev.kind == ResolvedKind::Sqlite && next.kind == ResolvedKind::Sqlite {
        RebindAction::MoveInPlace
    } else {
        RebindAction::Reopen
    }
}

#[derive(Default)]
pub struct DataTablesUi {
    pub(super) views: HashMap<BlockId, (Entity<TableView>, Subscription)>,
    targets: HashMap<BlockId, ResolvedTarget>,
    open: Option<BlockId>,
    resize: Option<ResizeDrag>,
    reopen: bool,
    reading: std::collections::HashSet<BlockId>,
    folder_subs: HashMap<BlockId, Subscription>,
    synced_gen: Option<u64>,
}

const MIN_W: f32 = 320.;

fn clamp_inline_height(h: f32) -> f32 {
    h.clamp(INLINE_MIN_H, INLINE_MAX_H)
}

fn is_assets_src(src: &str) -> bool {
    Path::new(src).components().any(|c| c.as_os_str() == ".assets")
}

fn resolve_path_candidates(src: &str, doc_dir: Option<&Path>, space_root: &Path, fallback_root: &Path) -> PathBuf {
    let raw = Path::new(src);
    if raw.is_absolute() { return raw.to_path_buf(); }
    let mut candidates = Vec::with_capacity(3);
    if let Some(dir) = doc_dir { candidates.push(dir.join(raw)); }
    candidates.push(space_root.join(raw));
    if fallback_root != space_root { candidates.push(fallback_root.join(raw)); }
    for p in &candidates {
        if p.exists() { return p.clone(); }
    }
    space_root.join(raw)
}

fn store_opt(cx: &App) -> Option<SharedStore> {
    cx.try_global::<SharedStore>().cloned()
}

fn space_root_for(doc_id: &str, doc_dir: Option<&Path>, fallback: &Path, store: Option<&SharedStore>) -> PathBuf {
    let Some(st) = store else { return fallback.to_path_buf() };
    if !doc_id.is_empty() && let Some(p) = st.file_path(doc_id) && let Some(k) = st.folder_of_path(&p) && let Some(top) = st.top_path(&k) {
        return top;
    }
    if let Some(dir) = doc_dir && let Some(k) = st.folder_of_path(dir) && let Some(top) = st.top_path(&k) {
        return top;
    }
    fallback.to_path_buf()
}

fn resolve_by_doc_id(id: &str, store: &SharedStore) -> Option<ResolvedTarget> {
    let info = store.listed(|tops| {
        tops.iter().flat_map(|r| &r.1).find(|e| e.id == id).map(|e| (e.title.clone(), e.meta.folder.is_some(), e.meta.kind, e.meta.obsidian_base()))
    })?;
    let (title, is_folder, doc_kind, is_base) = info;
    if is_folder {
        let dir = store.folder_dir(Some(id))?;
        if !dir.is_dir() { return None; }
        let label = if title.trim().is_empty() {
            dir.file_name().map(|n| n.to_string_lossy().into_owned())
        } else {
            Some(title)
        };
        return Some(ResolvedTarget { path: dir, kind: ResolvedKind::Folder, doc_id: Some(id.to_string()), title: label });
    }
    if doc_kind != crate::store::DocKind::Table && !is_base { return None; }
    let path = store.file_path(id)?;
    if !path.is_file() { return None; }
    let kind = if is_base || fdl_core::table::obsidian_base::is_base_name(&path.to_string_lossy()) { ResolvedKind::BaseFile } else { ResolvedKind::Sqlite };
    let label = if title.trim().is_empty() {
        path.file_stem().map(|n| n.to_string_lossy().into_owned())
    } else {
        Some(title)
    };
    Some(ResolvedTarget { path, kind, doc_id: Some(id.to_string()), title: label })
}

fn lookup_store_entry_for_path(path: &Path, store: &SharedStore) -> Option<(String, String, bool)> {
    let key = store.folder_of_path(path)?;
    let top = store.top_path(&key)?;
    let rel_path = path.strip_prefix(&top).ok().map(Path::to_path_buf).or_else(|| {
        let p = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let t = std::fs::canonicalize(&top).unwrap_or_else(|_| top.clone());
        p.strip_prefix(&t).ok().map(Path::to_path_buf)
    })?;
    let rel = rel_path.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    store.listed(|tops| {
        tops.iter().filter(|r| r.0 == key).flat_map(|r| &r.1).find(|e| {
            e.meta.rel == rel && (e.meta.folder.is_some() || e.meta.kind == crate::store::DocKind::Table || e.meta.obsidian_base())
        }).map(|e| (e.id.clone(), e.title.clone(), e.meta.folder.is_some()))
    })
}

fn resolve_table_target(t: &TableRef, owner_doc_id: &str, doc_dir: Option<&Path>, fallback_root: &Path, store: Option<&SharedStore>) -> ResolvedTarget {
    if let (Some(id), Some(st)) = (t.doc_id.as_deref(), store) && let Some(found) = resolve_by_doc_id(id, st) {
        return found;
    }
    let space_root = space_root_for(owner_doc_id, doc_dir, fallback_root, store);
    let path = resolve_path_candidates(&t.src, doc_dir, &space_root, fallback_root);
    let assets = is_assets_src(&t.src);
    let (doc_id, title, store_folder) = if !assets && let Some(st) = store && let Some((id, title, is_dir)) = lookup_store_entry_for_path(&path, st) {
        let title = if title.trim().is_empty() { None } else { Some(title) };
        (Some(id), title, is_dir)
    } else {
        (t.doc_id.clone().filter(|_| !assets), None, false)
    };
    let kind = if fdl_core::table::obsidian_base::is_base_name(&t.src) || fdl_core::table::obsidian_base::is_base_name(&path.to_string_lossy()) {
        ResolvedKind::BaseFile
    } else if store_folder || (!assets && path.is_dir()) {
        ResolvedKind::Folder
    } else {
        ResolvedKind::Sqlite
    };
    let title = title.or_else(|| {
        (!assets).then(|| path.file_stem().or_else(|| path.file_name()).map(|n| n.to_string_lossy().into_owned())).flatten()
    });
    ResolvedTarget { path, kind, doc_id, title }
}

pub fn embeddable_table_ref(doc_id: &str, cx: &App) -> Option<TableRef> {
    let st = store_opt(cx)?;
    let target = resolve_by_doc_id(doc_id, &st)?;
    let key = st.folder_of_path(&target.path)?;
    let top = st.top_path(&key)?;
    let rel = target.path.strip_prefix(&top).ok()?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
    Some(TableRef { doc_id: Some(doc_id.to_string()), src: rel, ..TableRef::new("") })
}

fn datatable_to_link_in_core(core: &mut Core, id: BlockId, doc_id: String, title: String) -> bool {
    if !matches!(core.block(id).map(|b| &b.kind), Some(BlockKind::DataTable(_))) { return false; }
    core.begin_group();
    let pid = core.insert_paragraph_after(id);
    core.sel = Selection::caret(Pos::new(pid, 0));
    let _ = core.insert_doc_link(&InlineDocLink { id: doc_id, title });
    core.delete_block(id);
    core.sel = Selection::caret(Pos::new(pid, super::core::EQUATION.len()));
    core.end_group();
    true
}

fn link_to_datatable_in_core(core: &mut Core, pos: Pos, tref: TableRef) -> Option<BlockId> {
    core.doc_link_at(pos)?;
    let obj_len = super::core::EQUATION.len();
    let only_link = pos.block != super::core::TITLE
        && core.block(pos.block).is_some_and(|b| b.children.is_empty())
        && core.text_of(pos.block).is_some_and(|rt| {
            let mut s = rt.text.clone();
            if pos.offset + obj_len <= s.len() { s.replace_range(pos.offset..pos.offset + obj_len, ""); }
            s.trim().is_empty()
        });
    let block = Block::new(BlockKind::DataTable(tref), RichText::default());
    let nid = block.id;
    core.begin_group();
    core.checkpoint(EditKind::Other);
    if only_link {
        core.insert_after(pos.block, block);
        core.delete_block(pos.block);
    } else {
        core.sel = Selection { anchor: pos, head: Pos::new(pos.block, pos.offset + obj_len) };
        core.delete_selection();
        core.insert_after(pos.block, block);
    }
    let after = core.ensure_paragraph_after(nid);
    core.sel = Selection::caret(Pos::new(after, 0));
    core.end_group();
    Some(nid)
}

impl R<'_> {
    pub(super) fn datatable_block(&self, b: &Block, t: &TableRef, cx: &mut Context<Editor>) -> AnyElement {
        let id = b.id;
        let frame = || div().id(("datatable", id.0)).relative().w_full();
        let Some(view) = self.ed.datatables.views.get(&id).map(|v| v.0.clone()).filter(|_| !self.ghost) else {
            return frame().h(px(t.height.min(160.))).border_1().border_color(Theme::line_border()).flex().items_center().justify_center()
                .text_size(px(13.)).text_color(Theme::text_placeholder())
                .child(crate::settings::label("数据库")).into_any_element();
        };
        let covered = self.ed.datatables.open == Some(id);
        let h_drag = match self.ed.datatables.resize { Some(ResizeDrag::Height { id: rid, h, .. }) if rid == id => Some(h), _ => None };
        let h = h_drag.unwrap_or_else(|| view.read(cx).height);
        let content = self.ed.content_width();
        let (bl, br) = self.ed.bleed();
        let max = content + 2. * bl.min(br);
        let dragging_w = match self.ed.datatables.resize { Some(ResizeDrag::Width { id: rid, w, .. }) if rid == id => Some(w), _ => None };
        let dragging_any = matches!(self.ed.datatables.resize, Some(ResizeDrag::Width { id: rid, .. } | ResizeDrag::Height { id: rid, .. }) if rid == id);
        let w = dragging_w.or(t.width).map(|w| w.clamp(MIN_W.min(content), max.max(content))).unwrap_or(content);
        let side = |dir: f32| {
            let g = if dir < 0. { "dt-side-l" } else { "dt-side-r" };
            div().id(("datatable-side", (id.0 as usize) * 2 + (dir > 0.) as usize)).absolute().top_0().bottom_0().w(px(12.)).flex().justify_center()
                .when(dir < 0., |d| d.left(px(-14.))).when(dir > 0., |d| d.right(px(-14.)))
                .group(g).cursor(CursorStyle::ResizeLeftRight)
                .child(div().w(px(3.)).h_full().rounded_full().when(dragging_w.is_some(), |d| d.bg(Theme::primary())).when(dragging_w.is_none(), |d| d.group_hover(g, |s| s.bg(Theme::primary()))))
                .on_mouse_down(MouseButton::Left, cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 { e.set_table_width(id, None, window, cx); return; }
                    e.datatables.resize = Some(ResizeDrag::Width { id, x0: f32::from(ev.position.x), w0: w, dir, w });
                    cx.notify();
                }))
        };
        let bottom = div().id(("datatable-bottom", id.0 as usize)).absolute().left_0().right_0().bottom(px(-10.)).h(px(12.)).flex().items_center().justify_center()
            .group("dt-bot").cursor(CursorStyle::ResizeUpDown)
            .child(div().w(px(56.)).h(px(3.)).rounded_full().when(h_drag.is_some(), |d| d.bg(Theme::primary())).when(h_drag.is_none(), |d| d.group_hover("dt-bot", |s| s.bg(Theme::primary()))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if ev.click_count >= 2 { e.set_table_height(id, None, window, cx); return; }
                e.datatables.resize = Some(ResizeDrag::Height { id, y0: f32::from(ev.position.y), h0: h, h });
                cx.notify();
            }));
        frame()
            .w(px(w)).ml(px((content - w) / 2.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .when(covered, |d| d.h(px(h)))
            .when(!covered, |d| {
                d.child(view).when(!self.ed.read_only, |d| d.child(side(-1.)).child(side(1.)).child(bottom))
            })
            .when(dragging_any, |d| {
                let (a, b) = (cx.weak_entity(), cx.weak_entity());
                d.child(canvas(|_, _, _| {}, move |_, _, window, _| {
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| if phase == DispatchPhase::Capture {
                        let _ = a.update(cx, |e, cx| e.drag_table_resize(ev.position, (MIN_W.min(content), max.max(content)), cx));
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| if phase == DispatchPhase::Capture {
                        let _ = b.update(cx, |e, cx| e.end_table_resize(content, window, cx));
                    });
                }).absolute().size_full())
            })
            .into_any_element()
    }
}

impl Editor {
    fn rebind_moved_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.datatables.targets.is_empty() { return; }
        let Some(store) = store_opt(cx) else { return };
        let ids: Vec<BlockId> = self.datatables.targets.keys().copied().collect();
        for id in ids {
            let Some(prev) = self.datatables.targets.get(&id).cloned() else { continue };
            let Some(did) = prev.doc_id.as_deref() else { continue };
            let Some(next) = resolve_by_doc_id(did, &store) else {
                if let Some((old_view, _)) = self.datatables.views.remove(&id) {
                    old_view.update(cx, |v, cx| v.finish(window, cx));
                }
                self.datatables.folder_subs.remove(&id);
                self.datatables.reading.remove(&id);
                self.datatables.targets.remove(&id);
                if self.datatables.open == Some(id) {
                    self.datatables.open = None;
                }
                cx.notify();
                continue;
            };
            let update_ref_src = |ed: &mut Editor, next_t: &ResolvedTarget, window: &mut Window, cx: &mut Context<Editor>| {
                if ed.read_only || ed.table_file {
                    return;
                }
                let Some(BlockKind::DataTable(old)) = ed.core.block(id).map(|b| b.kind.clone()) else { return };
                let fallback_root = crate::store::Store::active_dir();
                let space_root = space_root_for(&ed.doc_id, ed.doc_dir.as_deref(), &fallback_root, Some(&store));
                let target_root = store
                    .folder_of_path(&next_t.path)
                    .and_then(|k| store.top_path(&k))
                    .unwrap_or(space_root);
                let next_src = next_t
                    .path
                    .strip_prefix(&target_root)
                    .ok()
                    .map(Path::to_path_buf)
                    .or_else(|| {
                        let p = std::fs::canonicalize(&next_t.path).ok()?;
                        let r = std::fs::canonicalize(&target_root).ok()?;
                        p.strip_prefix(&r).ok().map(Path::to_path_buf)
                    })
                    .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
                    .unwrap_or_else(|| next_t.path.to_string_lossy().replace('\\', "/"));
                if next_src != old.src && ed.core.set_table_ref(id, TableRef { src: next_src, ..old }) {
                    ed.changed_preserving_viewport(window, cx);
                }
            };
            match rebind_action(&prev, &next) {
                RebindAction::None => continue,
                RebindAction::UpdateMeta => {
                    if let Some(view) = self.datatables.views.get(&id).map(|v| v.0.clone()) {
                        view.update(cx, |v, cx| {
                            v.linked_doc_id = next.doc_id.clone();
                            v.linked_title = next.title.clone();
                            cx.notify();
                        });
                    }
                    self.datatables.targets.insert(id, next);
                }
                RebindAction::MoveInPlace => {
                    if let Some(view) = self.datatables.views.get(&id).map(|v| v.0.clone()) {
                        let state = view.read(cx).state.clone();
                        state.update(cx, |s, cx| s.moved(&next.path, cx));
                        view.update(cx, |v, cx| {
                            v.linked_doc_id = next.doc_id.clone();
                            v.linked_title = next.title.clone();
                            cx.notify();
                        });
                    }
                    update_ref_src(self, &next, window, cx);
                    self.datatables.targets.insert(id, next);
                }
                RebindAction::Reopen => {
                    let was_open = self.datatables.open == Some(id);
                    let mut custom_height = None;
                    let mut prev_shown = None;
                    if let Some((old_view, _)) = self.datatables.views.remove(&id) {
                        old_view.update(cx, |v, cx| v.finish(window, cx));
                        let vr = old_view.read(cx);
                        custom_height = vr.custom_height;
                        prev_shown = Some(vr.shown(cx));
                    }
                    self.datatables.folder_subs.remove(&id);
                    self.datatables.reading.remove(&id);
                    let Some(BlockKind::DataTable(mut tref)) = self.core.block(id).map(|b| b.kind.clone()) else {
                        self.datatables.targets.remove(&id);
                        continue;
                    };
                    if let Some(h) = custom_height { tref.height = h; }
                    if let Some((table, view_name)) = prev_shown {
                        if table.is_some() { tref.table = table; }
                        if view_name.is_some() { tref.view = view_name; }
                    }
                    update_ref_src(self, &next, window, cx);
                    self.datatables.targets.insert(id, next.clone());
                    let host_ro = self.read_only;
                    match next.kind {
                        ResolvedKind::Folder => self.open_folder_target(id, &tref, next, window, cx),
                        ResolvedKind::BaseFile => self.read_base(id, next, window, cx),
                        ResolvedKind::Sqlite => {
                            let state = BaseState::open(&next.path, cx);
                            let standalone = self.table_file;
                            let view = cx.new(|cx| {
                                let mut v = TableView::new(state, &tref, standalone, standalone, window, cx);
                                v.host_read_only = host_ro;
                                v.linked_doc_id = next.doc_id.clone();
                                v.linked_title = next.title.clone();
                                v
                            });
                            let sub = self.subscribe_table_view(id, &view, window, cx);
                            self.datatables.views.insert(id, (view, sub));
                        }
                    }
                    if was_open && let Some(view) = self.datatables.views.get(&id).map(|v| v.0.clone()) {
                        view.update(cx, |v, cx| { v.full = true; v.focus(window, cx); cx.notify(); });
                    }
                    cx.notify();
                }
            }
        }
    }

    pub(super) fn sync_tables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.datatables.synced_gen == Some(self.core.struct_gen) && !self.datatables.reopen {
            self.rebind_moved_targets(window, cx);
            return;
        }
        self.datatables.synced_gen = Some(self.core.struct_gen);
        let mut blocks: Vec<(BlockId, TableRef)> = vec![];
        self.core.doc.for_each_block(|b| if let BlockKind::DataTable(t) = &b.kind { blocks.push((b.id, t.clone())) });
        if blocks.is_empty() && self.datatables.views.is_empty() { return; }
        self.datatables.views.retain(|id, _| blocks.iter().any(|b| b.0 == *id));
        self.datatables.targets.retain(|id, _| blocks.iter().any(|b| b.0 == *id));
        self.datatables.folder_subs.retain(|id, _| blocks.iter().any(|b| b.0 == *id));
        self.datatables.reading.retain(|id| blocks.iter().any(|b| b.0 == *id));
        self.rebind_moved_targets(window, cx);
        let lost = self.datatables.open.is_some_and(|id| !self.datatables.views.contains_key(&id) && !blocks.iter().any(|b| b.0 == id)) || std::mem::take(&mut self.datatables.reopen);
        if lost { self.datatables.open = None; }
        if lost && self.table_file && let Some(&(id, _)) = blocks.first() { cx.defer_in(window, move |e, window, cx| e.open_table(id, window, cx)); }
        let root = crate::store::Store::active_dir();
        let store = store_opt(cx);
        for (id, t) in blocks {
            if self.datatables.views.contains_key(&id) || self.datatables.reading.contains(&id) { continue; }
            let target = resolve_table_target(&t, &self.doc_id, self.doc_dir.as_deref(), &root, store.as_ref());
            self.datatables.targets.insert(id, target.clone());
            match target.kind {
                ResolvedKind::BaseFile => {
                    self.read_base(id, target, window, cx);
                }
                ResolvedKind::Folder => {
                    self.open_folder_target(id, &t, target, window, cx);
                }
                ResolvedKind::Sqlite => {
                    let state = BaseState::open(&target.path, cx);
                    let standalone = self.table_file;
                    let host_ro = self.read_only;
                    let view = cx.new(|cx| {
                        let mut v = TableView::new(state, &t, standalone, standalone, window, cx);
                        v.host_read_only = host_ro;
                        v.linked_doc_id = target.doc_id.clone();
                        v.linked_title = target.title.clone();
                        v
                    });
                    let sub = self.subscribe_table_view(id, &view, window, cx);
                    self.datatables.views.insert(id, (view, sub));
                }
            }
        }
    }

    fn subscribe_table_view(&self, id: BlockId, view: &Entity<TableView>, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(view, window, move |e, view, ev: &TableEvent, window, cx| match ev {
            TableEvent::Expand => e.open_table(id, window, cx),
            TableEvent::Close => e.close_table(window, cx),
            TableEvent::OpenSource => e.open_table_source(id, cx),
            TableEvent::TurnIntoLink => { e.turn_datatable_into_link(id, window, cx); }
            TableEvent::Shown => {
                let Some(BlockKind::DataTable(old)) = e.core.block(id).map(|b| b.kind.clone()) else { return };
                let (table, shown) = view.read(cx).shown(cx);
                let h = view.read(cx).custom_height.unwrap_or(old.height);
                let new = TableRef { table, view: shown, height: h, ..old };
                if !e.table_file && e.core.set_table_ref(id, new) { e.changed_preserving_viewport(window, cx); }
            }
            TableEvent::OpenNote(doc) => cx.emit(EditorEvent::OpenDoc(doc.clone())),
            TableEvent::OpenPage(p) => cx.emit(EditorEvent::OpenPath(p.clone())),
            TableEvent::LibraryChanged => cx.emit(EditorEvent::LibraryChanged),
            TableEvent::NoteSaved(n) => cx.emit(EditorEvent::NoteSaved(n.clone())),
            TableEvent::Toast(msg) => e.toast_kind(crate::ui::ToastKind::Info, msg, cx),
        })
    }

    fn open_table_source(&mut self, id: BlockId, cx: &mut Context<Self>) {
        if let Some(target) = self.datatables.targets.get(&id).cloned() {
            if let Some(did) = target.doc_id {
                cx.emit(EditorEvent::OpenDoc(did));
                return;
            }
            cx.emit(EditorEvent::OpenPath(target.path));
            return;
        }
        if let Some(BlockKind::DataTable(t)) = self.core.block(id).map(|b| b.kind.clone()) {
            let root = crate::store::Store::active_dir();
            let store = store_opt(cx);
            let target = resolve_table_target(&t, &self.doc_id, self.doc_dir.as_deref(), &root, store.as_ref());
            if let Some(did) = target.doc_id { cx.emit(EditorEvent::OpenDoc(did)); }
            else { cx.emit(EditorEvent::OpenPath(target.path)); }
        }
    }

    pub fn turn_datatable_into_link(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.read_only { return false; }
        let Some(BlockKind::DataTable(t)) = self.core.block(id).map(|b| b.kind.clone()) else { return false };
        let root = crate::store::Store::active_dir();
        let store = store_opt(cx);
        let target = self.datatables.targets.get(&id).cloned()
            .unwrap_or_else(|| resolve_table_target(&t, &self.doc_id, self.doc_dir.as_deref(), &root, store.as_ref()));
        let Some(doc_id) = target.doc_id else { return false };
        let title = target.title.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| crate::settings::label("数据库"));
        self.close_open_table(window, cx);
        if !datatable_to_link_in_core(&mut self.core, id, doc_id, title) { return false; }
        self.changed(window, cx);
        true
    }

    pub fn turn_link_into_datatable(&mut self, pos: Pos, window: &mut Window, cx: &mut Context<Self>) -> Option<BlockId> {
        if self.read_only { return None; }
        if self.markdown {
            self.toast_kind(
                crate::ui::ToastKind::Info,
                crate::settings::tr(
                    "Markdown 文档暂不支持嵌入数据库视图，请先转换为富文本文档",
                    "Markdown files do not support embedded database views yet — convert to a rich document first",
                ),
                cx,
            );
            return None;
        }
        let link = self.core.doc_link_at(pos)?;
        let tref = embeddable_table_ref(&link.id, cx)?;
        let nid = link_to_datatable_in_core(&mut self.core, pos, tref)?;
        self.changed(window, cx);
        Some(nid)
    }

    pub fn embed_database_doc(&mut self, doc_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<BlockId> {
        if self.read_only { return None; }
        if self.markdown {
            self.toast_kind(
                crate::ui::ToastKind::Info,
                crate::settings::tr(
                    "Markdown 文档暂不支持嵌入数据库视图，请先转换为富文本文档",
                    "Markdown files do not support embedded database views yet — convert to a rich document first",
                ),
                cx,
            );
            return None;
        }
        let tref = embeddable_table_ref(doc_id, cx)?;
        let nid = self.core.insert_block(Block::new(BlockKind::DataTable(tref), RichText::default()));
        let p = self.core.ensure_paragraph_after(nid);
        self.core.sel = Selection::caret(Pos::new(p, 0));
        self.changed(window, cx);
        Some(nid)
    }

    fn open_folder_target(&mut self, id: BlockId, t: &TableRef, target: ResolvedTarget, window: &mut Window, cx: &mut Context<Self>) {
        let name = target.title.clone()
            .or_else(|| target.path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let state = BaseState::open_folder(&target.path, &name, None, Some(&target.path), cx);
        let standalone = self.table_file;
        let host_ro = self.read_only;
        let view = cx.new(|cx| {
            let mut v = TableView::new(state.clone(), t, standalone, standalone, window, cx);
            v.host_read_only = host_ro;
            v.linked_doc_id = target.doc_id.clone();
            v.linked_title = target.title.clone();
            v
        });
        let d = target.path.clone();
        let folder_sub = cx.subscribe_in(&state, window, move |_, state, ev: &crate::table::FolderEvent, _, cx| match ev {
            crate::table::FolderEvent::Ops(ops) => cx.emit(EditorEvent::FolderOps(d.clone(), state.clone(), ops.clone())),
            crate::table::FolderEvent::Views(j) => cx.emit(EditorEvent::FolderViews(d.clone(), j.clone())),
        });
        let sub = self.subscribe_table_view(id, &view, window, cx);
        self.datatables.folder_subs.insert(id, folder_sub);
        self.datatables.views.insert(id, (view, sub));
        if self.table_file && self.datatables.open != Some(id) { self.open_table(id, window, cx); }
    }

    fn read_base(&mut self, id: BlockId, target: ResolvedTarget, window: &mut Window, cx: &mut Context<Self>) {
        if !self.datatables.reading.insert(id) { return }
        let path = target.path.clone();
        cx.spawn_in(window, async move |e, cx| {
            let p = path.clone();
            let r = cx.background_spawn(async move { fdl_core::table::obsidian_base::views_for(&p) }).await;
            let _ = e.update_in(cx, |e, window, cx| {
                let still = e.core.block(id).is_some_and(|b| matches!(&b.kind, BlockKind::DataTable(_)))
                    && e.datatables.targets.get(&id).is_some_and(|cur| cur.path == target.path);
                if !still { return; }
                e.datatables.reading.remove(&id);
                match r {
                    Ok((dir, views, skipped)) => e.open_base(id, &target, &dir, views, &skipped, window, cx),
                    Err(err) => e.toast_kind(crate::ui::ToastKind::Error, &crate::localized_format!("无法读取 .base：{}", "Could not read the .base: {}", crate::settings::diagnostic(&err.to_string())), cx),
                }
            });
        }).detach();
    }

    fn open_base(&mut self, id: BlockId, target: &ResolvedTarget, dir: &Path, views: String, skipped: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let name = target.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let state = BaseState::open_folder(dir, &name, Some(views), Some(&target.path), cx);
        let standalone = self.table_file;
        let host_ro = self.read_only;
        let tref = match self.core.block(id).map(|b| &b.kind) {
            Some(BlockKind::DataTable(t)) => t.clone(),
            _ => TableRef::new(""),
        };
        let view = cx.new(|cx| {
            let mut v = TableView::new(state.clone(), &tref, standalone, standalone, window, cx);
            v.host_read_only = host_ro;
            v.linked_doc_id = target.doc_id.clone();
            v.linked_title = target.title.clone();
            v
        });
        let d = dir.to_path_buf();
        let folder_sub = cx.subscribe_in(&state, window, move |_, state, ev: &crate::table::FolderEvent, _, cx| match ev {
            crate::table::FolderEvent::Ops(ops) => cx.emit(EditorEvent::FolderOps(d.clone(), state.clone(), ops.clone())),
            crate::table::FolderEvent::Views(j) => cx.emit(EditorEvent::FolderViews(d.clone(), j.clone())),
        });
        let sub = self.subscribe_table_view(id, &view, window, cx);
        self.datatables.folder_subs.insert(id, folder_sub);
        self.datatables.views.insert(id, (view, sub));
        if !skipped.is_empty() {
            let some = skipped.iter().take(3).cloned().collect::<Vec<_>>().join("、");
            let more = if skipped.len() > 3 { "…" } else { "" };
            self.toast_kind(crate::ui::ToastKind::Info, &crate::localized_format!(".base 里有 {} 项没有用上：{}{}", "Not used from the .base ({}): {}{}", skipped.len(), some, more), cx);
        }
        if self.table_file || self.datatables.open == Some(id) { self.open_table(id, window, cx); }
        cx.notify();
    }

    fn drag_table_resize(&mut self, pos: Point<Pixels>, (lo, hi): (f32, f32), cx: &mut Context<Self>) {
        match self.datatables.resize.as_mut() {
            Some(ResizeDrag::Width { x0, w0, dir, w, .. }) => {
                *w = (*w0 + 2. * *dir * (f32::from(pos.x) - *x0)).clamp(lo, hi);
                cx.notify();
            }
            Some(ResizeDrag::Height { id, y0, h0, h }) => {
                let next = clamp_inline_height(*h0 + (f32::from(pos.y) - *y0));
                *h = next;
                let id = *id;
                if let Some(view) = self.datatables.views.get(&id).map(|v| v.0.clone()) {
                    view.update(cx, |v, cx| v.set_custom_height(Some(next), cx));
                }
                cx.notify();
            }
            None => {}
        }
    }

    fn end_table_resize(&mut self, content: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.datatables.resize.take() else { return };
        match drag {
            ResizeDrag::Width { id, w0, w, .. } => {
                if (w - w0).abs() < 1. { cx.notify(); return; }
                self.set_table_width(id, ((w - content).abs() > 4.).then_some(w.round()), window, cx);
            }
            ResizeDrag::Height { id, h0, h, .. } => {
                if (h - h0).abs() < 1. { cx.notify(); return; }
                self.set_table_height(id, Some(h.round()), window, cx);
            }
        }
    }

    fn set_table_width(&mut self, id: BlockId, width: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(BlockKind::DataTable(old)) = self.core.block(id).map(|b| b.kind.clone()) else { return };
        if self.core.set_table_ref(id, TableRef { width, ..old }) { self.changed(window, cx); }
        cx.notify();
    }

    fn set_table_height(&mut self, id: BlockId, height: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        let clamped = height.map(clamp_inline_height);
        if let Some(view) = self.datatables.views.get(&id).map(|v| v.0.clone()) {
            view.update(cx, |v, cx| v.set_custom_height(clamped, cx));
        }
        let Some(BlockKind::DataTable(old)) = self.core.block(id).map(|b| b.kind.clone()) else { return };
        let next = clamped.unwrap_or(DEFAULT_HEIGHT);
        if self.core.set_table_ref(id, TableRef { height: next, ..old }) { self.changed_preserving_viewport(window, cx); }
        cx.notify();
    }

    pub fn open_table_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.table_file || self.datatables.open.is_some() { return }
        self.sync_tables(window, cx);
        if let Some(id) = self.core.doc.blocks.iter().find(|b| matches!(b.kind, BlockKind::DataTable(_))).map(|b| b.id) { self.open_table(id, window, cx); }
    }

    pub(super) fn open_table(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_tables(window, cx);
        let Some(view) = self.datatables.views.get(&id).map(|v| v.0.clone()) else { return };
        self.menu = None;
        self.slash = None;
        self.datatables.open = Some(id);
        view.update(cx, |v, cx| { v.full = true; v.focus(window, cx); cx.notify(); });
        cx.notify();
    }

    fn close_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.datatables.open.take() else { return };
        if let Some(view) = self.datatables.views.get(&id).map(|v| v.0.clone()) { view.update(cx, |v, cx| { v.finish(window, cx); v.full = v.standalone; cx.notify(); }); }
        if self.table_file { cx.emit(EditorEvent::Leave); } else { window.focus(&self.focus, cx); }
        cx.notify();
    }

    pub fn reveal_record(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.table_file { return }
        self.open_table_file(window, cx);
        let Some(view) = self.datatables.open.and_then(|id| self.datatables.views.get(&id)).map(|v| v.0.clone()) else { return };
        view.update(cx, |v, cx| v.reveal_record(index, cx));
    }

    pub fn close_open_table(&mut self, window: &mut Window, cx: &mut Context<Self>) { if !self.table_file { self.close_table(window, cx); } }

    pub fn table_open(&self) -> bool { self.datatables.open.is_some() }

    pub(super) fn dismiss_table_transient(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open_id = self.datatables.open;
        if let Some(view) = open_id.and_then(|id| self.datatables.views.get(&id)).map(|v| v.0.clone())
            && view.update(cx, |v, cx| crate::table::keys::dismiss_transient(v, window, cx))
        {
            return true;
        }
        let mut views: Vec<_> = self.datatables.views.iter()
            .filter(|(id, _)| Some(**id) != open_id)
            .map(|(id, (v, _))| (id.0, v.clone()))
            .collect();
        views.sort_by_key(|(id, _)| *id);
        views.into_iter().any(|(_, view)| view.update(cx, |v, cx| crate::table::keys::dismiss_transient(v, window, cx)))
    }

    pub fn commit_tables(&mut self, cx: &mut Context<Self>) {
        for (view, _) in self.datatables.views.values() { view.update(cx, |v, cx| v.commit_pending(cx)); }
    }

    pub fn save_table_notes(&mut self, cx: &mut Context<Self>) {
        for (view, _) in self.datatables.views.values() { view.update(cx, crate::table::save_notes); }
    }

    pub fn has_unsaved_table_editors(&self, cx: &App) -> bool {
        self.datatables.views.values().any(|(view, _)| view.read(cx).has_unsaved_editors())
    }

    pub fn close_locked_crypto_tables(&mut self, cx: &mut Context<Self>) {
        let views: Vec<Entity<TableView>> = self.datatables.views.values().map(|(v, _)| v.clone()).collect();
        for view in views {
            view.update(cx, |v, cx| v.close_locked_crypto_editors(cx));
        }
    }

    pub fn has_locked_encrypted_tables(&self, store: &SharedStore, cx: &App) -> bool {
        self.datatables.views.values().any(|(view, _)| view.read(cx).has_locked_encrypted_editors(store))
    }

    pub fn find_in_table(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let view = self.datatables.open.and_then(|id| self.datatables.views.get(&id))
            .or_else(|| self.datatables.views.values().find(|v| v.0.focus_handle(cx).contains_focused(window, cx)))
            .map(|v| v.0.clone());
        let Some(view) = view else { return false };
        view.update(cx, |v, cx| v.open_find(window, cx));
        true
    }

    pub fn table_block_open(&self) -> bool { self.datatables.open.is_some() && !self.table_file }

    pub(super) fn table_el(&self) -> Option<AnyElement> {
        let view = self.datatables.views.get(&self.datatables.open?)?.0.clone();
        Some(view.into_any_element())
    }

    pub(super) fn tables_focused(&self, window: &Window, cx: &App) -> bool {
        self.datatables.views.values().any(|v| v.0.focus_handle(cx).contains_focused(window, cx))
    }

    pub fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx) || self.tables_focused(window, cx)
            || self.board_view().is_some_and(|b| b.read(cx).focus.contains_focused(window, cx))
            || self.embeds.holds_focus(window, cx)
    }

    pub fn reset_tables(&mut self) {
        self.datatables.views.clear();
        self.datatables.targets.clear();
        self.datatables.folder_subs.clear();
        self.datatables.reading.clear();
        self.datatables.synced_gen = None;
        if self.datatables.open.take().is_some() { self.datatables.reopen = true; }
    }

    pub fn table_file_at(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.table_file { return }
        for (view, _) in self.datatables.views.values() {
            let state = view.read(cx).state.clone();
            if state.read(cx).folder.is_none() { state.update(cx, |s, cx| s.moved(path, cx)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Document;

    #[core::prelude::v1::test]
    fn datatable_to_link_and_back_round_trip_with_undo() {
        let tref = TableRef { doc_id: Some("db-1".into()), src: "Tasks.sqlite".into(), ..TableRef::new("") };
        let dt = Block::new(BlockKind::DataTable(tref.clone()), RichText::default());
        let dt_id = dt.id;
        let doc = Document { blocks: vec![Block::text("Intro"), dt, Block::text("Outro")], ..Default::default() };
        let mut core = Core::new(doc);

        assert!(datatable_to_link_in_core(&mut core, dt_id, "db-1".into(), "Tasks".into()));
        assert_eq!(core.doc.blocks.len(), 3);
        let link_block = core.doc.blocks[1].id;
        let link = core.doc_link_at(Pos::new(link_block, 0)).unwrap();
        assert_eq!((link.id.as_str(), link.title.as_str()), ("db-1", "Tasks"));

        assert!(core.undo());
        assert!(matches!(&core.doc.blocks[1].kind, BlockKind::DataTable(t) if t.doc_id.as_deref() == Some("db-1")));
        assert!(core.redo());
        let link_block2 = core.doc.blocks[1].id;
        assert!(core.doc_link_at(Pos::new(link_block2, 0)).is_some());

        let embedded_id = link_to_datatable_in_core(&mut core, Pos::new(link_block2, 0), tref.clone()).unwrap();
        assert!(matches!(core.block(embedded_id).map(|b| &b.kind), Some(BlockKind::DataTable(t)) if t == &tref));
        assert!(core.undo());
        assert!(core.doc.blocks.iter().any(|b| core.doc_link_at(Pos::new(b.id, 0)).is_some()));
    }

    #[core::prelude::v1::test]
    fn link_inside_sentence_splits_cleanly_to_datatable() {
        let mut core = Core::new(Document { blocks: vec![Block::text("See  for details")], ..Default::default() });
        let bid = core.doc.blocks[0].id;
        core.sel = Selection::caret(Pos::new(bid, 4));
        let pos = core.insert_doc_link(&InlineDocLink { id: "db-2".into(), title: "Roadmap".into() }).unwrap();
        let tref = TableRef { doc_id: Some("db-2".into()), src: "Roadmap.sqlite".into(), ..TableRef::new("") };
        let nid = link_to_datatable_in_core(&mut core, pos, tref.clone()).unwrap();
        assert!(core.doc.blocks[0].text.text.contains("See") && core.doc.blocks[0].text.text.contains("for details"));
        assert!(matches!(core.block(nid).map(|b| &b.kind), Some(BlockKind::DataTable(t)) if t == &tref));
    }

    #[core::prelude::v1::test]
    fn resolve_path_candidates_and_height_clamp() {
        let dir = std::env::temp_dir().join(format!("omn-dt-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sub = dir.join("project");
        std::fs::create_dir_all(&sub).unwrap();
        let sibling = sub.join("Child.sqlite");
        std::fs::write(&sibling, b"").unwrap();
        let root_db = dir.join("Root.sqlite");
        std::fs::write(&root_db, b"").unwrap();

        assert_eq!(resolve_path_candidates("Child.sqlite", Some(&sub), &dir, &dir), sibling);
        assert_eq!(resolve_path_candidates("Root.sqlite", Some(&sub), &dir, &dir), root_db);
        assert_eq!(resolve_path_candidates("Missing.sqlite", Some(&sub), &dir, &dir), dir.join("Missing.sqlite"));
        assert!(is_assets_src(".assets/local.sqlite"));
        assert!(!is_assets_src("Tasks.sqlite"));
        assert_eq!(clamp_inline_height(50.), INLINE_MIN_H);
        assert_eq!(clamp_inline_height(2000.), INLINE_MAX_H);
        assert_eq!(clamp_inline_height(500.), 500.);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[core::prelude::v1::test]
    fn rebind_action_distinguishes_meta_sqlite_move_and_folder_or_base_reopen() {
        let sql_a = ResolvedTarget { path: PathBuf::from("/lib/a.sqlite"), kind: ResolvedKind::Sqlite, doc_id: Some("d1".into()), title: Some("A".into()) };
        let sql_a_renamed_title = ResolvedTarget { title: Some("A2".into()), ..sql_a.clone() };
        let sql_b = ResolvedTarget { path: PathBuf::from("/lib/b.sqlite"), ..sql_a.clone() };
        let folder_a = ResolvedTarget { path: PathBuf::from("/lib/proj"), kind: ResolvedKind::Folder, doc_id: Some("f1".into()), title: Some("proj".into()) };
        let folder_b = ResolvedTarget { path: PathBuf::from("/lib/proj2"), title: Some("proj2".into()), ..folder_a.clone() };
        let base_a = ResolvedTarget { path: PathBuf::from("/lib/v.base"), kind: ResolvedKind::BaseFile, doc_id: Some("b1".into()), title: Some("v".into()) };
        let base_b = ResolvedTarget { path: PathBuf::from("/lib/sub/v2.base"), title: Some("v2".into()), ..base_a.clone() };

        assert_eq!(rebind_action(&sql_a, &sql_a), RebindAction::None);
        assert_eq!(rebind_action(&sql_a, &sql_a_renamed_title), RebindAction::UpdateMeta);
        assert_eq!(rebind_action(&sql_a, &sql_b), RebindAction::MoveInPlace);
        assert_eq!(rebind_action(&folder_a, &folder_b), RebindAction::Reopen);
        assert_eq!(rebind_action(&base_a, &base_b), RebindAction::Reopen);
        assert_eq!(rebind_action(&sql_a, &folder_a), RebindAction::Reopen);
    }

    #[core::prelude::v1::test]
    fn doc_mention_to_datatable_embed_is_single_undo_step() {
        let mut core = Core::new(Document { blocks: vec![Block::text("")], ..Default::default() });
        let first = core.doc.blocks[0].id;
        core.sel = Selection::caret(Pos::new(first, 0));
        let pos = core
            .insert_doc_link(&InlineDocLink { id: "db-wave3".into(), title: "Issues".into() })
            .unwrap();
        let tref = TableRef { doc_id: Some("db-wave3".into()), src: "Issues.sqlite".into(), ..TableRef::new("") };
        let dt_id = link_to_datatable_in_core(&mut core, pos, tref.clone()).unwrap();
        assert!(matches!(core.block(dt_id).map(|b| &b.kind), Some(BlockKind::DataTable(t)) if t == &tref));
        assert!(core.undo());
        assert_eq!(core.doc_link_at(pos).map(|l| l.id), Some("db-wave3".to_string()));
        assert!(core.redo());
        assert!(matches!(core.block(dt_id).map(|b| &b.kind), Some(BlockKind::DataTable(t)) if t == &tref));
    }

    #[core::prelude::v1::test]
    fn doc_mention_to_datatable_preserves_nested_children_and_title() {
        let child = Block::text("Nested child");
        let child_id = child.id;
        let parent = Block::new(BlockKind::Bullet, RichText::default()).with_children(vec![child]);
        let parent_id = parent.id;
        let mut core = Core::new(Document { title: RichText::plain("Title "), blocks: vec![parent], ..Default::default() });
        core.sel = Selection::caret(Pos::new(parent_id, 0));
        let pos = core
            .insert_doc_link(&InlineDocLink { id: "db-child".into(), title: "Tasks".into() })
            .unwrap();
        let tref = TableRef { doc_id: Some("db-child".into()), src: "Tasks.sqlite".into(), ..TableRef::new("") };
        let dt_id = link_to_datatable_in_core(&mut core, pos, tref.clone()).unwrap();
        assert!(core.block(parent_id).is_some());
        assert_eq!(core.block(parent_id).unwrap().children.len(), 1);
        assert_eq!(core.block(parent_id).unwrap().children[0].id, child_id);
        assert!(matches!(core.block(dt_id).map(|b| &b.kind), Some(BlockKind::DataTable(t)) if t == &tref));
        assert!(core.undo());
        assert!(core.doc_link_at(pos).is_some());
        assert_eq!(core.block(parent_id).unwrap().children[0].id, child_id);

        let title_off = core.doc.title.text.len();
        core.doc.title.push(
            "\u{fffc}",
            crate::model::Marks {
                inline: Some(fdl_core::docxml::to_inline(crate::model::InlineKind::DocLink(
                    InlineDocLink { id: "db-top".into(), title: "TopDb".into() },
                ))),
                ..Default::default()
            },
        );
        let tpos = Pos::new(crate::editor::core::TITLE, title_off);
        let top_dt = link_to_datatable_in_core(&mut core, tpos, tref).unwrap();
        assert_eq!(core.doc.blocks[0].id, top_dt);
        assert!(core.doc_link_at(tpos).is_none());
        assert!(core.undo());
        assert!(core.doc_link_at(tpos).is_some());
    }
}
