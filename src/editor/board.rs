use super::render::R;
use super::view::{Editor, EditorEvent};
use crate::board::render::{Painter, canvas_color, paint_fit};
use crate::board::{BoardEvent, BoardView};
use crate::editor_theme::Theme;
use crate::ui::TipExt;
use crate::model::{Block, BlockId, BlockKind};
use crate::whiteboard::Board;
use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Default)]
pub struct BoardUi {
    open: Option<(BlockId, Entity<BoardView>, Subscription)>,
    saved_once: bool,
    open_key: Option<String>,
    thumbs: RefCell<HashMap<BlockId, Rc<RefCell<Painter>>>>,
}

const PAD: f32 = 16.;

const KEEP: usize = 16;
thread_local! { static KEPT: RefCell<Vec<(String, crate::board::Kept)>> = const { RefCell::new(Vec::new()) }; }

impl R<'_> {
    pub(super) fn board_block(&self, b: &Block, bd: &Arc<Board>, cx: &mut Context<Editor>) -> AnyElement {
        let id = b.id;
        let painter = self.ed.boards.thumbs.borrow_mut().entry(id).or_default().clone();
        let board = bd.clone();
        let empty = bd.elements.is_empty();
        let group = SharedString::from(format!("board-{}", id.0));
        let covered = self.ed.boards.open.as_ref().is_some_and(|o| o.0 == id);
        let thumb = canvas(|_, _, _| {}, move |bounds, _, window, cx| if !covered { paint_fit(&mut painter.borrow_mut(), &board, bounds, PAD, window, cx) }).absolute().size_full();
        let open_btn = crate::design::Button::outline(("board-open", id.0))
            .sized(crate::design::ButtonSize::Tool)
            .absolute().top(px(10.)).right(px(10.))
            .invisible()
            .group_hover(group.clone(), |s| s.visible())
            .icon("whiteboard")
            .label(crate::settings::label("编辑"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |e, _, window, cx| e.open_board(id, window, cx)));
        div()
            .id(("board", id.0))
            .group(group)
            .relative()
            .w_full()
            .h(px(bd.height))
            .rounded(px(8.))
            .border_1()
            .border_color(Theme::line_border())
            .bg(canvas_color(bd))
            .overflow_hidden()
            .child(thumb)
            .when(empty, |d| d.child(div().absolute().size_full().flex().items_center().justify_center()
                .text_size(px(13.)).text_color(Theme::text_placeholder()).child(crate::settings::label("空画板"))))
            .when(!self.ed.read_only, |d| d.child(open_btn))
            .tip_above("双击打开画板", None)
            .on_click(cx.listener(move |e, ev: &ClickEvent, window, cx| {
                if ev.click_count() >= 2 { e.open_board(id, window, cx); }
            }))
            .into_any_element()
    }
}

use gpui::prelude::FluentBuilder;

impl Editor {
    pub(super) fn open_board(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(BlockKind::Board(bd)) = self.core.block(id).map(|b| b.kind.clone()) else { return };
        let key = self.kept_key(id);
        let kept = key.as_ref().and_then(|k| KEPT.with(|v| { let mut v = v.borrow_mut(); let i = v.iter().position(|e| e.0 == *k)?; Some(v.remove(i).1) }));
        let view = cx.new(|cx| BoardView::new(bd, kept, window, cx));
        let sub = cx.subscribe_in(&view, window, move |e, view, ev: &BoardEvent, window, cx| match ev {
            BoardEvent::Close => {
                let board = view.read(cx).board();
                e.close_board(Some(board), window, cx);
            }
            BoardEvent::Changed => {
                if e.read_only { return; }
                let board = view.read(cx).board();
                let Some(id) = e.boards.open.as_ref().map(|o| o.0) else { return };
                if e.core.set_board(id, Arc::unwrap_or_clone(board), e.boards.saved_once) {
                    e.boards.saved_once = true;
                    e.changed_preserving_viewport(window, cx);
                }
            }
            BoardEvent::Toast(tone, msg) => {
                let (ws, tone, msg) = (window.root::<crate::app::Workspace>().flatten(), *tone, msg.clone());
                cx.defer(move |cx| { if let Some(ws) = ws { ws.update(cx, |ws, cx| ws.show_toast_kind(tone, &msg, cx)); } });
            }
            BoardEvent::OpenLink(url) => {
                let (ws, handle, url) = (window.root::<crate::app::Workspace>().flatten(), window.window_handle(), url.clone());
                cx.defer(move |cx| {
                    let Some(ws) = ws else { return };
                    let _ = handle.update(cx, |_, window, cx| ws.update(cx, |ws, cx| {
                        if url.to_ascii_lowercase().starts_with(&format!("{}:", fdl_core::app_url::SCHEME)) { ws.open_link(&url, window, cx) } else { ws.open_relative(&url, window, cx) }
                    }));
                });
            }
        });
        let place = self.link_place(id, cx.weak_entity(), window);
        let title = self.core.doc.title.text.trim().to_string();
        let read_only = self.read_only;
        view.update(cx, |v, cx| {
            v.set_link_place(place);
            v.set_title(title);
            if read_only { v.set_read_only(true, cx); }
        });
        self.boards.saved_once = false;
        self.boards.open_key = key;
        self.menu = None;
        self.slash = None;
        view.update(cx, |v, cx| v.focus(window, cx));
        self.boards.open = Some((id, view, sub));
        cx.notify();
    }

    fn kept_key(&self, block: BlockId) -> Option<String> {
        let doc = Some(self.doc_id.as_str()).filter(|d| !d.is_empty())?;
        let pin = if self.board_file { String::new() } else { fdl_core::block_ref::pin_of(&self.core.doc, block)? };
        Some(format!("{doc}#{pin}"))
    }

    fn keep_open_board(&mut self, cx: &App) {
        let (Some((_, view, _)), Some(key)) = (self.boards.open.as_ref(), self.boards.open_key.take()) else { return };
        let kept = view.read(cx).keep();
        KEPT.with(|v| {
            let mut v = v.borrow_mut();
            v.retain(|e| e.0 != key);
            v.push((key, kept));
            if v.len() > KEEP { v.remove(0); }
        });
    }

    fn link_place(&self, block: BlockId, me: WeakEntity<Self>, window: &Window) -> crate::board::links::PlaceFn {
        let (ws, file) = (window.root::<crate::app::Workspace>().flatten().map(|w| w.downgrade()), self.board_file);
        Rc::new(move |cx: &App| {
            let doc = ws.as_ref()?.upgrade()?.read(cx).current.clone()?;
            let block = if file { None } else { me.upgrade().and_then(|e| fdl_core::block_ref::pin_of(&e.read(cx).core.doc, block)) };
            Some(fdl_core::board::element_link::BoardPlace { top: None, doc, block })
        })
    }

    pub fn show_board_element(&mut self, block: Option<&str>, element: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let has = |bd: &Board| bd.elements.iter().any(|e| e.id == element || e.group_ids.iter().any(|g| g == element));
        let boards: Vec<(BlockId, Arc<Board>)> = self.core.units().iter().filter_map(|u| match self.core.block(u.id).map(|b| &b.kind) { Some(BlockKind::Board(bd)) => Some((u.id, bd.clone())), _ => None }).collect();
        let live = |id: BlockId, bd: &Arc<Board>| self.boards.open.as_ref().filter(|o| o.0 == id).map(|o| o.1.read(cx).board()).unwrap_or_else(|| bd.clone());
        let named = block.and_then(|b| fdl_core::block_ref::locate(&self.core.doc, b));
        let Some(target) = named.and_then(|n| boards.iter().find(|b| b.0 == n && has(&live(b.0, &b.1)))).or_else(|| boards.iter().find(|b| has(&live(b.0, &b.1)))).map(|b| b.0) else { return false };
        if self.boards.open.as_ref().is_none_or(|o| o.0 != target) {
            if let Some((_, view, _)) = self.boards.open.as_ref() {
                let view = view.clone();
                view.update(cx, |v, cx| v.finish_pending(window, cx));
                let board = view.read(cx).board();
                self.keep_open_board(cx);
                if let Some((id, ..)) = self.boards.open.take() && self.core.set_board(id, Arc::unwrap_or_clone(board), self.boards.saved_once) { self.changed_preserving_viewport(window, cx); }
            }
            self.open_board(target, window, cx);
        }
        let Some(view) = self.board_view() else { return false };
        view.update(cx, |v, cx| v.go_to_element(element, cx));
        true
    }

    pub fn show_board_hit(&mut self, q: &str, before: Option<BlockId>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut target = None;
        for u in self.core.units() {
            if Some(u.id) == before { break; }
            if let Some(BlockKind::Board(bd)) = self.core.block(u.id).map(|b| &b.kind) && !fdl_core::board::search::find_all(&bd.plain_text(), q.trim()).is_empty() { target = Some(u.id); break; }
        }
        let Some(target) = target else { return false };
        if self.boards.open.as_ref().is_none_or(|o| o.0 != target) {
            if let Some((_, view, _)) = self.boards.open.as_ref() {
                let view = view.clone();
                view.update(cx, |v, cx| v.finish_pending(window, cx));
                let board = view.read(cx).board();
                self.keep_open_board(cx);
                if let Some((id, ..)) = self.boards.open.take() && self.core.set_board(id, Arc::unwrap_or_clone(board), self.boards.saved_once) { self.changed_preserving_viewport(window, cx); }
            }
            self.open_board(target, window, cx);
        }
        let Some(view) = self.board_view() else { return false };
        view.update(cx, |v, cx| v.find_on_open(q, cx));
        true
    }

    pub fn open_board_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.board_file || self.boards.open.is_some() { return }
        if let Some(id) = self.core.doc.blocks.iter().find(|b| matches!(b.kind, BlockKind::Board(_))).map(|b| b.id) {
            self.open_board(id, window, cx);
        }
    }

    pub(super) fn close_board(&mut self, board: Option<Arc<Board>>, window: &mut Window, cx: &mut Context<Self>) {
        if self.board_file && self.focus_mode {
            cx.emit(EditorEvent::FocusEscape);
            cx.notify();
            return;
        }
        self.keep_open_board(cx);
        let Some(id) = self.boards.open.as_ref().map(|o| o.0) else { return };
        if !self.read_only && let Some(bd) = board && self.core.set_board(id, Arc::unwrap_or_clone(bd), self.boards.saved_once) {
            self.changed_preserving_viewport(window, cx);
        }
        if self.board_file {
            cx.emit(EditorEvent::Leave);
        } else {
            self.boards.open = None;
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub fn board_busy(&self, cx: &App) -> bool { self.boards.open.as_ref().is_some_and(|o| o.1.read(cx).busy()) }

    pub(super) fn follow_open_board(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        let Some((id, view, _)) = &mut self.boards.open else { return };
        let boards = self.core.units().iter().filter_map(|u| match self.core.block(u.id).map(|b| &b.kind) { Some(BlockKind::Board(bd)) => Some((u.id, bd.clone())), _ => None }).collect::<Vec<_>>();
        let found = boards.iter().find(|b| b.0 == *id).or_else(|| at.and_then(|i| boards.get(i))).cloned();
        match found {
            Some((now, bd)) => { *id = now; view.update(cx, |v, cx| v.reload(&bd, cx)); }
            None => { self.boards.open = None; self.boards.open_key = None; }
        }
    }

    pub(super) fn open_board_at(&self) -> Option<usize> {
        let (id, ..) = self.boards.open.as_ref()?;
        self.core.units().iter().filter(|u| matches!(self.core.block(u.id).map(|b| &b.kind), Some(BlockKind::Board(_)))).position(|u| u.id == *id)
    }

    pub fn board_open(&self) -> bool { self.boards.open.is_some() }

    pub fn board_view(&self) -> Option<Entity<BoardView>> { self.boards.open.as_ref().map(|o| o.1.clone()) }

    pub fn save_board_notes(&mut self, cx: &mut Context<Self>) {
        if let Some((_, view, _)) = &self.boards.open {
            let view = view.clone();
            view.update(cx, |v, cx| v.flush_note_drawer(cx));
        }
    }

    pub fn has_unsaved_board_drawer(&self, cx: &App) -> bool {
        self.boards.open.as_ref().is_some_and(|(_, v, _)| v.read(cx).has_unsaved_drawer())
    }

    pub fn sync_board_lock(&mut self, cx: &mut Context<Self>) {
        if let Some((_, view, _)) = &self.boards.open {
            let view = view.clone();
            view.update(cx, |v, cx| v.sync_drawer_lock(cx));
        }
    }

    pub fn close_locked_crypto_board(&mut self, cx: &mut Context<Self>) {
        if let Some((_, view, _)) = &self.boards.open {
            let view = view.clone();
            view.update(cx, |v, cx| v.close_locked_encrypted_drawer(cx));
        }
    }

    pub fn has_locked_encrypted_board(&self, store: &crate::shared_store::SharedStore, cx: &App) -> bool {
        self.boards.open.as_ref().is_some_and(|(_, v, _)| v.read(cx).has_locked_encrypted_drawer(store))
    }

    pub(super) fn board_el(&self) -> Option<AnyElement> {
        let (_, view, _) = self.boards.open.as_ref()?;
        Some(view.clone().into_any_element())
    }

    pub fn close_open_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.board_file { return }
        let Some((_, view, _)) = self.boards.open.as_ref() else { return };
        let view = view.clone();
        view.update(cx, |v, cx| v.finish_pending(window, cx));
        let board = view.read(cx).board();
        self.close_board(Some(board), window, cx);
    }

    pub fn board_block_open(&self) -> bool { self.boards.open.is_some() && !self.board_file }
}
