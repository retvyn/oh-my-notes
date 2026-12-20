use super::render::R;
use super::view::{Editor, EditorEvent};
use crate::editor_theme::Theme;
use crate::model::{Block, BlockId, BlockKind};
use crate::table::{BaseState, TableEvent, TableRef, TableView};
use gpui::*;
use std::collections::HashMap;

#[derive(Default)]
pub struct DataTablesUi {
    views: HashMap<BlockId, (Entity<TableView>, Subscription)>,
    open: Option<BlockId>,
    resize: Option<(BlockId, f32, f32, f32, f32)>,
    reopen: bool,
    reading: std::collections::HashSet<BlockId>,
    folder_subs: HashMap<BlockId, Subscription>,
    synced_gen: Option<u64>,
}

const MIN_W: f32 = 320.;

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
        let h = view.read(cx).height;
        let content = self.ed.content_width();
        let (bl, br) = self.ed.bleed();
        let max = content + 2. * bl.min(br);
        let dragging = self.ed.datatables.resize.filter(|r| r.0 == id).map(|r| r.4);
        let w = dragging.or(t.width).map(|w| w.clamp(MIN_W.min(content), max.max(content))).unwrap_or(content);
        let side = |dir: f32| { let g = if dir < 0. { "dt-side-l" } else { "dt-side-r" }; div().id(("datatable-side", (id.0 as usize) * 2 + (dir > 0.) as usize)).absolute().top_0().bottom_0().w(px(12.)).flex().justify_center()
            .when(dir < 0., |d| d.left(px(-14.))).when(dir > 0., |d| d.right(px(-14.)))
            .group(g).cursor(CursorStyle::ResizeLeftRight)
            .child(div().w(px(3.)).h_full().rounded_full().when(dragging.is_some(), |d| d.bg(Theme::primary())).when(dragging.is_none(), |d| d.group_hover(g, |s| s.bg(Theme::primary()))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if ev.click_count >= 2 { e.set_table_width(id, None, window, cx); return; }
                e.datatables.resize = Some((id, f32::from(ev.position.x), w, dir, w));
                cx.notify();
            })) };
        frame()
            .w(px(w)).ml(px((content - w) / 2.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .when(covered, |d| d.h(px(h)))
            .when(!covered, |d| d.child(view).child(side(-1.)).child(side(1.)))
            .when(dragging.is_some(), |d| {
                let (a, b) = (cx.weak_entity(), cx.weak_entity());
                d.child(canvas(|_, _, _| {}, move |_, _, window, _| {
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| if phase == DispatchPhase::Capture { let _ = a.update(cx, |e, cx| e.drag_table_width(f32::from(ev.position.x), (MIN_W.min(content), max.max(content)), cx)); });
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| if phase == DispatchPhase::Capture { let _ = b.update(cx, |e, cx| e.end_table_width(content, window, cx)); });
                }).absolute().size_full())
            })
            .into_any_element()
    }
}

use gpui::prelude::FluentBuilder;

impl Editor {
    pub(super) fn sync_tables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.datatables.synced_gen == Some(self.core.struct_gen) && !self.datatables.reopen {
            return;
        }
        self.datatables.synced_gen = Some(self.core.struct_gen);
        let mut blocks: Vec<(BlockId, TableRef)> = vec![];
        self.core.doc.for_each_block(|b| if let BlockKind::DataTable(t) = &b.kind { blocks.push((b.id, t.clone())) });
        if blocks.is_empty() && self.datatables.views.is_empty() { return; }
        self.datatables.views.retain(|id, _| blocks.iter().any(|b| b.0 == *id));
        self.datatables.folder_subs.retain(|id, _| blocks.iter().any(|b| b.0 == *id));
        let lost = self.datatables.open.is_some_and(|id| !self.datatables.views.contains_key(&id) && !blocks.iter().any(|b| b.0 == id)) || std::mem::take(&mut self.datatables.reopen);
        if lost { self.datatables.open = None; }
        if lost && self.table_file && let Some(&(id, _)) = blocks.first() { cx.defer_in(window, move |e, window, cx| e.open_table(id, window, cx)); }
        let root = crate::store::Store::active_dir();
        for (id, t) in blocks {
            if self.datatables.views.contains_key(&id) { continue; }
            if fdl_core::table::obsidian_base::is_base_name(&t.src) { self.read_base(id, root.join(&t.src), window, cx); continue; }
            let state = BaseState::open(&root.join(&t.src), cx);
            let standalone = self.table_file;
            let view = cx.new(|cx| TableView::new(state, &t, standalone, standalone, window, cx));
            let sub = cx.subscribe_in(&view, window, move |e, view, ev: &TableEvent, window, cx| match ev {
                TableEvent::Expand => e.open_table(id, window, cx),
                TableEvent::Close => e.close_table(window, cx),
                TableEvent::Shown => {
                    let Some(BlockKind::DataTable(old)) = e.core.block(id).map(|b| b.kind.clone()) else { return };
                    let (table, shown) = view.read(cx).shown(cx);
                    let new = TableRef { table, view: shown, height: view.read(cx).height, ..old };
                    if !e.table_file && e.core.set_table_ref(id, new) { e.changed_preserving_viewport(window, cx); }
                }
                TableEvent::OpenNote(doc) => cx.emit(EditorEvent::OpenDoc(doc.clone())),
                TableEvent::OpenPage(_) => {}
                TableEvent::LibraryChanged => cx.emit(EditorEvent::LibraryChanged),
                TableEvent::NoteSaved(n) => cx.emit(EditorEvent::NoteSaved(n.clone())),
                TableEvent::Toast(msg) => e.toast_kind(crate::ui::ToastKind::Info, msg, cx),
            });
            self.datatables.views.insert(id, (view, sub));
        }
    }

    fn read_base(&mut self, id: BlockId, path: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.datatables.reading.insert(id) { return }
        cx.spawn_in(window, async move |e, cx| {
            let p = path.clone();
            let r = cx.background_spawn(async move { fdl_core::table::obsidian_base::views_for(&p) }).await;
            let _ = e.update_in(cx, |e, window, cx| {
                e.datatables.reading.remove(&id);
                let still = e.core.block(id).is_some_and(|b| matches!(&b.kind, BlockKind::DataTable(_)));
                match r {
                    Ok((dir, views, skipped)) if still => e.open_base(id, &path, &dir, views, &skipped, window, cx),
                    Ok(_) => {}
                    Err(err) => e.toast_kind(crate::ui::ToastKind::Error, &crate::localized_format!("无法读取 .base：{}", "Could not read the .base: {}", crate::settings::diagnostic(&err.to_string())), cx),
                }
            });
        }).detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn open_base(&mut self, id: BlockId, path: &std::path::Path, dir: &std::path::Path, views: String, skipped: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let state = BaseState::open_folder(dir, &name, Some(views), Some(path), cx);
        let standalone = self.table_file;
        let view = cx.new(|cx| TableView::new(state.clone(), &TableRef::new(""), standalone, standalone, window, cx));
        let d = dir.to_path_buf();
        let folder_sub = cx.subscribe_in(&state, window, move |_, state, ev: &crate::table::FolderEvent, _, cx| match ev {
            crate::table::FolderEvent::Ops(ops) => cx.emit(EditorEvent::FolderOps(d.clone(), state.clone(), ops.clone())),
            crate::table::FolderEvent::Views(_) => {}
        });
        let sub = cx.subscribe_in(&view, window, move |e, _, ev: &TableEvent, window, cx| match ev {
            TableEvent::Close => e.close_table(window, cx),
            TableEvent::Expand => e.open_table(id, window, cx),
            TableEvent::OpenPage(p) => cx.emit(EditorEvent::OpenPath(p.clone())),
            TableEvent::OpenNote(doc) => cx.emit(EditorEvent::OpenDoc(doc.clone())),
            TableEvent::LibraryChanged => cx.emit(EditorEvent::LibraryChanged),
            TableEvent::NoteSaved(n) => cx.emit(EditorEvent::NoteSaved(n.clone())),
            TableEvent::Toast(msg) => e.toast_kind(crate::ui::ToastKind::Info, msg, cx),
            TableEvent::Shown => {}
        });
        self.datatables.folder_subs.insert(id, folder_sub);
        self.datatables.views.insert(id, (view, sub));
        if !skipped.is_empty() {
            let some = skipped.iter().take(3).cloned().collect::<Vec<_>>().join("、");
            let more = if skipped.len() > 3 { "…" } else { "" };
            self.toast_kind(crate::ui::ToastKind::Info, &crate::localized_format!(".base 里有 {} 项没有用上：{}{}", "Not used from the .base ({}): {}{}", skipped.len(), some, more), cx);
        }
        if self.table_file { self.open_table(id, window, cx); }
        cx.notify();
    }

    fn drag_table_width(&mut self, x: f32, (lo, hi): (f32, f32), cx: &mut Context<Self>) {
        let Some(r) = self.datatables.resize.as_mut() else { return };
        r.4 = (r.2 + 2. * r.3 * (x - r.1)).clamp(lo, hi);
        cx.notify();
    }

    fn end_table_width(&mut self, content: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, _, w0, _, w)) = self.datatables.resize.take() else { return };
        if (w - w0).abs() < 1. { cx.notify(); return; }
        self.set_table_width(id, ((w - content).abs() > 4.).then_some(w.round()), window, cx);
    }

    fn set_table_width(&mut self, id: BlockId, width: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(BlockKind::DataTable(old)) = self.core.block(id).map(|b| b.kind.clone()) else { return };
        if self.core.set_table_ref(id, TableRef { width, ..old }) { self.changed(window, cx); }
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
    }

    pub fn reset_tables(&mut self) {
        self.datatables.views.clear();
        self.datatables.synced_gen = None;
        if self.datatables.open.take().is_some() { self.datatables.reopen = true; }
    }

    pub fn table_file_at(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        if !self.table_file { return }
        for (view, _) in self.datatables.views.values() { let state = view.read(cx).state.clone(); if state.read(cx).folder.is_none() { state.update(cx, |s, cx| s.moved(path, cx)); } }
    }

}
