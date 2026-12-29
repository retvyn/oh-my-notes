use super::core::{Pos, Selection};
use super::view::Editor;
use crate::design::{color, Avatar, Button, ButtonSize, MenuItem, Pointer as _, Popover};
use crate::editor_ui::ToastKind;
use crate::input::{TextField, TextFieldEvent};
use crate::model::*;
use crate::settings::tr;
use fdl_core::comments::{self, Reply, Span, Thread};
use crate::editor_ui::TipExt;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub const CARD_W: f32 = 270.;
const PAD: f32 = 12.;
pub const COLUMN: f32 = CARD_W + 2. * PAD + 1.;
const HEAD: f32 = 40.;
const SHADE: f32 = 32.;
const CARD_GAP: f32 = 20.;
const CARD_END: f32 = 40.;
const CARD_H: f32 = 96.;
pub const COLUMN_MIN_PANE: f32 = 600.;
const REPLY_H: f32 = 32.;
const TOOL_H: f32 = 24.;
const AT_MAX_H: f32 = 320.;

pub struct CommentUi {
    pub hidden: bool,
    pub active: Option<String>,
    pub hover: Option<String>,
    pub draft: Option<Draft>,
    pub page_open: bool,
    pub page_field: Entity<TextField>,
    page_box: u64,
    pub history: bool,
    pub reacting: Option<(String, String)>,
    pub new_field: Entity<TextField>,
    pub reply_field: Entity<TextField>,
    pub editing: Option<(String, String)>,
    pub edit_field: Entity<TextField>,
    pub menu: Option<(String, Option<String>)>,
    menu_at: Option<Point<Pixels>>,
    pub ctx_thread: Option<String>,
    removed: Option<(fdl_core::editor::core::RemovedComment, u64)>,
    orphaned: usize,
    heights: Rc<RefCell<HashMap<String, f32>>>,
    sel_seen: Option<Selection>,
    pub(super) spans: Rc<Vec<Span>>,
    pub live: Rc<HashSet<String>>,
    generation: Option<u64>,
    pub sheet: bool,
    pub peek: super::comment_peek::Peek,
    pub at: Option<At>,
    picked: Vec<(String, String)>,
    at_box: Rc<Cell<Option<Bounds<Pixels>>>>,
    tools_box: Rc<Cell<Option<Bounds<Pixels>>>>,
    anchors_seen: RefCell<Vec<i32>>,
    pin_off: Option<(String, f32)>,
    pub text_sel: Option<TextSel>,
    shown_off: Rc<HashMap<String, f32>>,
    slide: RefCell<HashMap<String, (f32, f32, web_time::Instant)>>,
    kept: HashMap<String, (f32, f32)>,
    pub(super) end: Rc<Cell<Option<Pixels>>>,
    pub(super) drawn: Rc<Cell<f32>>,
    pub(super) room: f32,
}

const SLIDE: f32 = 0.3;

fn ease(t: f32) -> f32 { 1. - (1. - t.clamp(0., 1.)).powi(3) }

#[derive(Clone, Debug)]
pub struct TextSel { key: SharedString, thread: String, text: String, anchor: usize, head: usize, dragging: bool, moved: bool, down: Point<Pixels> }
impl TextSel {
    pub fn picked(&self) -> Option<&str> {
        let (a, b) = (self.anchor.min(self.head), self.anchor.max(self.head));
        (a < b).then(|| self.text.get(a..b)).flatten()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Which { New, Reply, Edit, Page }

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct At { pub field: Which, trigger: usize, start: usize, selected: usize }

const TAB_TOP: f32 = 8.;
const TAB_H: f32 = 32.;
pub const REACTIONS: &[&str] = &["👍", "👌", "😊", "🎉", "❤️", "👏", "🙏", "😂", "🤔", "✅"];

#[derive(Clone)]
pub struct Draft {
    pub sel: Selection,
    pub block_sel: Option<super::core::BlockSel>,
    pub page: bool,
    pub focused: bool,
}

impl CommentUi {
    pub fn new(window: &mut Window, cx: &mut Context<Editor>) -> (Self, Vec<Subscription>) {
        let field = |hint: &'static str, cx: &mut Context<Editor>| cx.new(|cx| {
            let mut f = TextField::new(crate::settings::text(hint), cx);
            f.wrap = true;
            f.shift_newline = true;
            f.size = 14.;
            f.line_height = 22.;
            f.max_len = Some(20000);
            f
        });
        let (new_field, reply_field, edit_field, page_field) = (field("输入评论", cx), field("回复", cx), field("编辑回复", cx), field("输入评论", cx));
        let subs = vec![
            cx.subscribe_in(&new_field, window, |e: &mut Editor, _, ev: &TextFieldEvent, window, cx| if !e.at_event(Which::New, ev, window, cx) { match ev {
                TextFieldEvent::Submit => e.send_comment(window, cx),
                TextFieldEvent::Cancel => e.focus_page(window, cx),
                _ => cx.notify(),
            } }),
            cx.subscribe_in(&page_field, window, |e: &mut Editor, f, ev: &TextFieldEvent, window, cx| if !e.at_event(Which::Page, ev, window, cx) { match ev {
                TextFieldEvent::Submit => e.send_page_comment(window, cx),
                TextFieldEvent::Cancel => e.focus_page(window, cx),
                _ => {
                    let t = &f.read(cx).text;
                    e.cm.page_box = (t.trim().is_empty() as u64) ^ ((t.matches('\n').count() + t.chars().count() / 30) as u64) << 1;
                    cx.notify()
                }
            } }),
            cx.subscribe_in(&reply_field, window, |e: &mut Editor, _, ev: &TextFieldEvent, window, cx| if !e.at_event(Which::Reply, ev, window, cx) { match ev {
                TextFieldEvent::Submit => e.send_reply(window, cx),
                TextFieldEvent::Cancel => { e.cm.active = None; e.focus_page(window, cx) }
                _ => cx.notify(),
            } }),
            cx.subscribe_in(&edit_field, window, |e: &mut Editor, _, ev: &TextFieldEvent, window, cx| if !e.at_event(Which::Edit, ev, window, cx) { match ev {
                TextFieldEvent::Submit => e.send_edit(window, cx),
                TextFieldEvent::Cancel => cx.notify(),
                _ => cx.notify(),
            } }),
        ];
        (CommentUi {
            hidden: on_demand(), active: None, hover: None, draft: None, page_open: false, page_field, page_box: 1, history: false, reacting: None, new_field, reply_field, editing: None, edit_field, menu: None, menu_at: None, ctx_thread: None, removed: None, orphaned: 0,
            heights: Rc::default(), sel_seen: None, spans: Rc::default(), live: Rc::default(), generation: None, sheet: false,
            at: None, picked: vec![], at_box: Rc::default(), tools_box: Rc::default(), anchors_seen: RefCell::default(), pin_off: None, text_sel: None, shown_off: Rc::default(), slide: RefCell::default(), kept: HashMap::new(), end: Rc::default(), drawn: Rc::default(), room: 0., peek: Default::default(),
        }, subs)
    }
}

fn doc_title(id: &str) -> Option<String> {
    super::text::DOC_TITLES.with(|t| t.borrow().get(id).map(|(t, _)| crate::settings::display_title(t)))
}

pub fn when(ms: u64) -> String { crate::ui::format_visit(ms / 1000) }

pub fn on_demand() -> bool { crate::settings::prefs().comment_pane == "demand" }

pub fn author() -> String { crate::profile::name() }

impl Editor {
    pub(super) fn sync_comments(&mut self) {
        if self.cm.generation != Some(self.core.comment_gen) { self.sync_anchors() }
        let sel = self.core.sel;
        if self.cm.sel_seen != Some(sel) {
            self.cm.sel_seen = Some(sel);
            if sel.is_collapsed() && !self.core.in_block_mode() {
                self.cm.active = if self.core.doc.comments.is_empty() { None } else { self.comment_at(sel.head) };
                self.cm.pin_off = None;
            }
        }
    }

    fn sync_anchors(&mut self) {
        self.cm.generation = Some(self.core.comment_gen);
        if self.core.doc.comments.is_empty() && self.cm.spans.is_empty() && self.cm.live.is_empty() {
            self.cm.active = None;
            self.cm.menu = None;
            self.cm.hover = None;
            return;
        }
        let next = if self.core.doc.comments.is_empty() { vec![] } else { comments::spans(&self.core.doc) };
        let before = std::mem::replace(&mut self.cm.spans, Rc::new(next));
        let open = |id: &str| self.core.doc.comments.iter().any(|t| t.id == id && t.solved.is_none() && !t.whole);
        let gone: HashSet<&str> = before.iter().map(|s| s.id.as_str()).filter(|id| open(id) && !self.cm.spans.iter().any(|s| s.id == *id)).collect();
        self.cm.orphaned += gone.len();
        self.cm.live = Rc::new(self.core.doc.comments.iter().filter(|t| t.solved.is_none()).map(|t| t.id.clone()).collect());
        if self.cm.active.as_ref().is_some_and(|a| !self.core.doc.comments.iter().any(|t| &t.id == a)) { self.cm.active = None; }
        if self.cm.menu.as_ref().is_some_and(|(a, _)| !self.core.doc.comments.iter().any(|t| &t.id == a)) { self.cm.menu = None; }
        if self.cm.hover.as_ref().is_some_and(|a| !self.cm.live.contains(a)) { self.cm.hover = None; }
    }

    pub(super) fn comment_at(&self, p: Pos) -> Option<String> {
        let t = self.core.text_of(p.block)?;
        let mut best: Option<(usize, String)> = None;
        for (r, m) in t.spans() {
            if m.comments.is_empty() || p.offset < r.start || p.offset > r.end { continue }
            for id in &m.comments {
                if !self.cm.live.contains(id) { continue }
                let len = self.cm.spans.iter().filter(|s| &s.id == id).filter_map(|s| s.range.as_ref().map(|r| r.len())).sum::<usize>();
                if best.as_ref().is_none_or(|(l, _)| len < *l) { best = Some((len, id.clone())) }
            }
        }
        best.map(|(_, id)| id)
    }

    pub(super) fn comment_runs(&self, id: BlockId, text: &RichText) -> Vec<(std::ops::Range<usize>, bool)> {
        if self.core.doc.comments.is_empty() && self.cm.draft.is_none() { return vec![] }
        let lit = |ids: &[String]| ids.iter().any(|c| self.cm.active.as_ref() == Some(c) || self.cm.hover.as_ref() == Some(c));
        let mut out: Vec<(std::ops::Range<usize>, bool)> = vec![];
        if let Some(b) = self.core.block(id) && !matches!(b.kind, BlockKind::Code { .. }) && b.comments.iter().any(|c| self.cm.live.contains(c)) && !text.is_empty() {
            return vec![(0..text.len(), lit(&b.comments) || self.draft_on_block(id))];
        }
        let draft = self.cm.draft.as_ref().filter(|d| !d.page && d.block_sel.is_none()).and_then(|d| self.core_range_of(d.sel, id));
        for (r, m) in text.spans() {
            if m.comments.is_empty() || !m.comments.iter().any(|c| self.cm.live.contains(c)) { continue }
            let on = lit(&m.comments);
            match out.last_mut() { Some((p, a)) if p.end == r.start && *a == on => p.end = r.end, _ => out.push((r, on)) }
        }
        if let Some(r) = draft { out.push((r, self.cm.active.is_none())) }
        if self.draft_on_block(id) && !text.is_empty() { out.push((0..text.len(), self.cm.active.is_none())) }
        out
    }

    fn draft_on_block(&self, id: BlockId) -> bool {
        self.cm.draft.as_ref().and_then(|d| d.block_sel).is_some_and(|b| {
            let units = self.core.units();
            let at = |x| units.iter().position(|u| u.id == x);
            let (a, h, i) = (at(b.anchor), at(b.head), at(id));
            i.is_some() && i >= a.min(h) && i <= a.max(h)
        })
    }

    fn core_range_of(&self, sel: Selection, id: BlockId) -> Option<std::ops::Range<usize>> {
        let (s, e) = if pos_le(&self.core, sel.anchor, sel.head) { (sel.anchor, sel.head) } else { (sel.head, sel.anchor) };
        let units = self.core.units();
        let i = units.iter().position(|u| u.id == id)?;
        let si = units.iter().position(|u| u.id == s.block)?;
        let ei = units.iter().position(|u| u.id == e.block)?;
        if i < si || i > ei { return None }
        let t = &self.core.text_of(id)?.text;
        let fit = |o: usize| t.floor_char_boundary(o.min(t.len()));
        let a = if i == si { fit(s.offset) } else { 0 };
        let b = if i == ei { fit(e.offset) } else { t.len() };
        (a < b).then_some(a..b)
    }

    pub(super) fn block_commented(&self, id: BlockId) -> Option<bool> {
        let b = self.core.block(id)?;
        if b.comments.is_empty() { return None }
        let active = self.cm.active.as_ref().is_some_and(|a| b.comments.contains(a));
        (active || b.comments.iter().any(|c| self.cm.live.contains(c))).then_some(active)
    }

    pub(super) fn wide(&self) -> bool { self.pane_size().width.as_f32() >= COLUMN_MIN_PANE }

    fn pane_threads(&self) -> Vec<&Thread> {
        let mut seen = HashSet::new();
        let order: Vec<&str> = self.cm.spans.iter().filter(|s| seen.insert(s.id.as_str())).map(|s| s.id.as_str()).collect();
        let mut out: Vec<&Thread> = self.core.doc.comments.iter().filter(|t| t.solved.is_none() && !t.whole && order.contains(&t.id.as_str())).collect();
        out.sort_by_key(|t| order.iter().position(|o| *o == t.id));
        out
    }

    pub fn comment_column(&self) -> bool {
        !self.cm.hidden && self.wide() && (self.cm.draft.as_ref().is_some_and(|d| !d.page) || !self.pane_threads().is_empty())
    }

    pub fn open_comments(&self) -> usize { self.pane_threads().len() + usize::from(self.cm.draft.as_ref().is_some_and(|d| !d.page)) }

    pub fn toggle_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane_threads().is_empty() && self.cm.draft.is_none() {
            if !self.cm.page_open { return self.start_page_comment(window, cx) }
            self.cm.page_open = false;
            if self.cm.page_field.read(cx).is_focused(window) { window.focus(&self.focus, cx); }
            return cx.notify();
        }
        if !self.wide() {
            self.cm.sheet = !self.cm.sheet;
            if !self.cm.sheet { self.cm.active = None; }
        } else {
            self.cm.hidden = !self.cm.hidden;
            if self.cm.hidden { self.cm.active = None; }
            else if self.cm.active.is_none() && self.cm.draft.is_none() {
                let ids: Vec<String> = self.pane_threads().iter().map(|t| t.id.clone()).collect();
                let seen = self.cm.spans.iter().any(|s| ids.contains(&s.id) && self.block_rect(s.block).is_some());
                if !seen && let Some(first) = ids.first() { let first = first.clone(); return self.show_comment(&first, cx) }
            }
        }
        cx.notify();
    }

    pub fn start_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview { self.read_only_toast(cx); return }
        let block_sel = self.core.block_sel;
        if self.core.comment_targets().is_empty() {
            self.toast_with(crate::design::Toast::new(ToastKind::Info, tr("先选中文字或块", "Select some text or a block first")), cx);
            return;
        }
        self.menu = None;
        self.cm.draft = Some(Draft { sel: self.core.sel, block_sel, page: false, focused: false });
        self.open_draft(window, cx);
    }

    pub fn start_page_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview { self.read_only_toast(cx); return }
        self.cm.page_open = true;
        let n = self.list.item_count();
        if n > 0 { self.list.scroll_to_reveal_item(n - 1); }
        let f = self.cm.page_field.clone();
        window.focus(&f.focus_handle(cx), cx);
        cx.notify();
    }

    fn send_page_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview { self.read_only_toast(cx); return }
        let text = self.cm.page_field.read(cx).text.trim().to_string();
        if text.is_empty() { return }
        self.core.add_page_comment(&author(), self.rich(&text));
        self.cm.page_field.update(cx, |f, cx| f.set_text("", cx));
        self.comments_saved(window, cx);
    }

    fn open_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cm.hidden = false;
        self.cm.active = None;
        self.cm.editing = None;
        self.new_field_reset(cx);
        let f = self.cm.new_field.clone();
        window.focus(&f.focus_handle(cx), cx);
        cx.notify();
    }

    fn new_field_reset(&mut self, cx: &mut Context<Self>) {
        self.cm.new_field.update(cx, |f, cx| f.set_text("", cx));
    }

    fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn cancel_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cm.draft = None;
        self.new_field_reset(cx);
        self.focus_page(window, cx);
    }

    fn comments_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.ro_doc { *d = self.core.doc.clone(); }
        self.cm.generation = None;
        self.changed_preserving_viewport(window, cx);
    }

    fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.cm.new_field.read(cx).text.trim().to_string();
        if text.is_empty() { return }
        let Some(d) = self.cm.draft.take() else { return };
        let who = author();
        let id = if d.page {
            Some(self.core.add_page_comment(&who, self.rich(&text)))
        } else {
            let (sel, bs) = (self.core.sel, self.core.block_sel);
            self.core.set_single_sel(clamp(&self.core, d.sel).unwrap_or(sel));
            self.core.block_sel = d.block_sel.filter(|b| self.core.block(b.anchor).is_some() && self.core.block(b.head).is_some());
            let id = self.core.add_comment(&who, self.rich(&text));
            if id.is_none() { (self.core.sel, self.core.block_sel) = (sel, bs); }
            id
        };
        self.new_field_reset(cx);
        match id {
            Some(id) => {
                if self.core.block_sel.is_none() { let (_, e) = self.core.ordered(); self.core.set_single_sel(Selection::caret(e)); }
                self.cm.active = Some(id);
                self.cm.sel_seen = Some(self.core.sel);
                self.comments_saved(window, cx);
                let f = self.cm.reply_field.clone();
                f.update(cx, |f, cx| f.set_text("", cx));
                window.focus(&self.focus, cx);
            }
            None => self.toast_with(crate::design::Toast::new(ToastKind::Info, tr("评论的内容已经不在了", "What you were commenting on is gone")), cx),
        }
    }

    fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.cm.reply_field.read(cx).text.trim().to_string();
        let Some(id) = self.cm.active.clone() else { return };
        if text.is_empty() { return }
        if self.core.reply_comment(&id, &author(), self.rich(&text)).is_some() {
            self.cm.reply_field.update(cx, |f, cx| f.set_text("", cx));
            self.comments_saved(window, cx);
        }
    }

    fn send_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.cm.edit_field.read(cx).text.trim().to_string();
        let Some((t, r)) = self.cm.editing.take() else { return };
        if text.is_empty() { return }
        if self.core.edit_reply(&t, &r, self.rich(&text)) { self.comments_saved(window, cx); }
    }

    pub fn solve_comment(&mut self, id: &str, solved: bool, window: &mut Window, cx: &mut Context<Self>) {
        let who = author();
        if self.core.solve_comment(id, solved.then_some(who.as_str())) {
            if solved && self.cm.active.as_deref() == Some(id) { self.cm.active = None; }
            if solved && self.cm.hover.as_deref() == Some(id) { self.cm.hover = None; }
            self.comments_saved(window, cx);
        }
    }

    pub fn react(&mut self, thread: &str, reply: &str, emoji: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.cm.reacting = None;
        if self.core.react_comment(thread, reply, &author(), emoji) { self.comments_saved(window, cx); }
    }

    fn step_comment(&mut self, id: &str, down: bool, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.pane_threads().iter().map(|t| t.id.clone()).collect();
        let Some(i) = ids.iter().position(|x| x == id) else { return };
        let j = if down { i + 1 } else { i.wrapping_sub(1) };
        if let Some(next) = ids.get(j).cloned() { self.cm.reply_field.update(cx, |f, cx| f.set_text("", cx)); self.show_comment(&next, cx); }
    }

    pub fn delete_thread(&mut self, id: &str, reply: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let kept = self.core.comment_snapshot(id);
        let whole = reply.is_none_or(|r| kept.as_ref().is_some_and(|k| k.thread.replies.len() == 1 || k.thread.replies.first().is_some_and(|x| x.id == r)));
        let done = match reply { Some(r) => self.core.delete_reply(id, r), None => self.core.delete_comment(id) };
        self.cm.menu = None;
        self.cm.menu_at = None;
        if !done { return }
        self.comments_saved(window, cx);
        let Some(kept) = kept else { return };
        self.cm.removed = Some((kept, self.core.generation));
        let me = cx.entity().downgrade();
        let t = crate::design::Toast::new(ToastKind::Success, if whole { tr("已删除评论", "Comment deleted") } else { tr("已删除回复", "Reply deleted") })
            .action(tr("撤销", "Undo"), move |window, cx| { let _ = me.update(cx, |e, cx| e.undo_comment_delete(window, cx)); });
        self.toast_with(t, cx);
    }

    pub(super) fn undo_comment_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((kept, generation)) = self.cm.removed.take() else { return false };
        if generation != self.core.generation { return false }
        let id = kept.thread.id.clone();
        self.core.restore_comment(kept);
        self.comments_saved(window, cx);
        crate::design::toast::dismiss_where(window.window_handle(), |_, title| title == tr("已删除评论", "Comment deleted") || title == tr("已删除回复", "Reply deleted"), cx);
        self.show_comment(&id, cx);
        true
    }

    pub fn show_comment(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(t) = self.core.doc.comments.iter().find(|t| t.id == id) else { return };
        if t.whole {
            self.cm.page_open = true;
            let n = self.list.item_count();
            if n > 0 { self.list.scroll_to_reveal_item(n - 1); }
            cx.notify();
            return;
        }
        self.sync_comments();
        self.cm.active = Some(id.to_string());
        self.cm.pin_off = None;
        self.cm.hidden = false;
        self.cm.sheet = false;
        self.cm.history = false;
        if let Some(s) = self.cm.spans.iter().find(|s| s.id == id) && self.block_rect(s.block).is_none() {
            self.restore_top = None;
            self.reveal = Some((super::render::Reveal::Block(s.block), 0));
        }
        cx.notify();
    }

    fn pick_card(&mut self, id: &str, cx: &mut Context<Self>) {
        let off = self.cm.shown_off.get(id).copied();
        self.show_comment(id, cx);
        if let Some(off) = off { self.cm.pin_off = Some((id.to_string(), off)) }
    }

    fn anchor_y(&self, t: &Thread) -> Option<f32> {
        let s = self.cm.spans.iter().find(|s| s.id == t.id)?;
        Some(match &s.range {
            Some(r) => self.rel(self.point_of(Pos::new(s.block, r.start))?.0).y.as_f32(),
            None => self.rel(self.block_rect(s.block)?.origin).y.as_f32(),
        })
    }

    fn anchor_off(&self, t: &Thread) -> bool {
        let Some(ix) = self.cm.spans.iter().find(|s| s.id == t.id).and_then(|s| self.item_of(s.block)) else { return false };
        self.list.bounds_for_item(ix).is_none_or(|b| !b.intersects(&self.list.viewport_bounds()))
    }

    fn draft_y(&self, d: &Draft) -> Option<f32> {
        let p = if pos_le(&self.core, d.sel.anchor, d.sel.head) { d.sel.anchor } else { d.sel.head };
        match d.block_sel { Some(b) => self.block_rect(b.anchor.min(b.head)).map(|r| self.rel(r.origin).y.as_f32()), None => self.point_of(p).map(|(q, _)| self.rel(q).y.as_f32()) }
    }

    pub(super) fn comment_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.sync_comments();
        if std::mem::take(&mut self.cm.orphaned) > 0 {
            let me = cx.entity().downgrade();
            let t = crate::design::Toast::new(ToastKind::Info, tr("评论的原文已删除", "The commented text was deleted"))
                .description(tr("评论仍保留，在文件夹「…」菜单的「查看评论」里。", "The comment is kept, under Comments in the folder’s … menu."))
                .action(tr("撤销", "Undo"), move |window, cx| { let _ = me.update(cx, |e, cx| e.on_undo(&super::keymap::Undo, window, cx)); });
            let w = window.window_handle();
            cx.defer(move |cx| crate::design::toast::show(w, t, cx));
        }
        if let Some(d) = &mut self.cm.draft && !d.page {
            if let Some(sel) = clamp(&self.core, d.sel) { d.sel = sel; }
            let f = self.cm.new_field.read(cx);
            if f.is_focused(window) { d.focused = true } else if d.focused && f.text.trim().is_empty() { self.cm.draft = None; }
        }
        let pane = self.pane_size();
        if !self.comment_column() { self.cm.kept.clear(); self.cm.room = 0.; }
        let bars = self.block_bars();
        let history = self.history_popover(window, cx);
        if !self.wide() {
            let sheet = self.comment_sheet(window, cx);
            let mut marks = if sheet.is_none() { self.fold_marks(cx) } else { vec![] };
            if sheet.is_none() && !self.pane_threads().is_empty() { marks.push(self.unfold_tab(cx)) }
            if bars.is_empty() && sheet.is_none() && marks.is_empty() && history.is_none() { return None }
            return Some(div().absolute().top_0().left_0().size_full().children(bars).children(marks).children(sheet).children(history).into_any_element());
        }
        if !self.comment_column() {
            let mut marks = if self.cm.hidden && !on_demand() { self.fold_marks(cx) } else { vec![] };
            if !self.pane_threads().is_empty() { marks.push(self.unfold_tab(cx)) }
            if bars.is_empty() && marks.is_empty() && history.is_none() { return None }
            return Some(div().absolute().top_0().left_0().size_full().children(bars).children(marks).children(history).into_any_element());
        }
        const DRAFT: &str = "\u{0}draft";
        let scrolled = self.cm.drawn.get();
        let kept = std::mem::take(&mut self.cm.kept);
        let mut cards: Vec<(String, f32)> = self.pane_threads().iter()
            .filter_map(|t| Some((t.id.clone(), self.anchor_y(t).or_else(|| kept.get(&t.id).filter(|_| self.anchor_off(t)).map(|(y, at)| y + scrolled - at))?))).collect();
        let typing = self.cm.new_field.read(cx).is_focused(window);
        if let Some(y) = self.cm.draft.clone().filter(|d| !d.page).and_then(|d| self.draft_y(&d)) { cards.push((DRAFT.to_string(), y)) }
        cards.sort_by(|a, b| a.1.total_cmp(&b.1));
        let at: Vec<i32> = cards.iter().map(|c| c.1.round() as i32).collect();
        if *self.cm.anchors_seen.borrow() != at { *self.cm.anchors_seen.borrow_mut() = at; window.request_animation_frame(); }
        let heights = self.cm.heights.borrow().clone();
        let h = |id: &str| heights.get(id).copied().unwrap_or(CARD_H);
        let pin = self.cm.active.as_ref().and_then(|a| cards.iter().position(|(id, _)| id == a))
            .or_else(|| if typing || self.cm.active.is_none() { cards.iter().position(|(id, _)| id == DRAFT) } else { None });
        let mut ys: Vec<f32> = cards.iter().map(|c| c.1).collect();
        if let Some(i) = pin && let Some((pid, off)) = &self.cm.pin_off && &cards[i].0 == pid { ys[i] += off; }
        let start = pin.unwrap_or(0);
        for i in start + 1..ys.len() { ys[i] = ys[i].max(ys[i - 1] + h(&cards[i - 1].0) + CARD_GAP); }
        for i in (0..start).rev() { ys[i] = ys[i].min(ys[i + 1] - h(&cards[i].0) - CARD_GAP); }
        let view_h = pane.height.as_f32();
        self.cm.kept = cards.iter().zip(&ys).filter(|((id, _), y)| id != DRAFT && **y < view_h && **y + h(id) > 0.).map(|((id, a), _)| (id.clone(), (*a, scrolled))).collect();
        if let Some(end) = self.cm.end.get() {
            let low = cards.iter().zip(&ys).map(|((id, _), y)| y + h(id)).fold(f32::MIN, f32::max);
            let room = room_below(low, self.rel(point(px(0.), end)).y.as_f32());
            if (room - self.cm.room).abs() > 1. { self.cm.room = room; window.request_animation_frame(); }
        }
        let mut body = div().absolute().top(px(HEAD)).left(px(-SHADE)).right(px(-SHADE)).bottom_0().overflow_hidden();
        let heights_rc = self.cm.heights.clone();
        let now = web_time::Instant::now();
        let settled = cards.iter().all(|(id, _)| heights.contains_key(id));
        let mut moving = false;
        let ys: Vec<f32> = {
            let mut slide = self.cm.slide.borrow_mut();
            cards.iter().zip(ys).map(|((id, anchor), y)| {
                let to = y - anchor;
                let at = |&(a, b, since): &(f32, f32, web_time::Instant)| { let t = now.duration_since(since).as_secs_f32() / SLIDE; if t >= 1. { b } else { a + (b - a) * ease(t) } };
                let e = match slide.get(id) {
                    Some(e) if (e.1 - to).abs() < 0.5 => *e,
                    Some(e) if settled => (at(e), to, now),
                    _ => (to, to, now),
                };
                slide.insert(id.clone(), e);
                let off = at(&e);
                if (off - to).abs() > 0.25 { moving = true }
                anchor + off
            }).collect()
        };
        if moving { window.request_animation_frame(); }
        let offs: HashMap<String, f32> = cards.iter().zip(&ys).map(|((id, a), y)| (id.clone(), y - a)).collect();
        self.cm.shown_off = Rc::new(offs);
        for ((id, _), y) in cards.iter().zip(ys) {
            if y > view_h + 40. || y + h(id) < -40. { continue }
            let card = if id == DRAFT { self.draft_card(typing, cx) } else {
                let Some(t) = self.core.doc.comments.iter().find(|t| &t.id == id).cloned() else { continue };
                self.thread_card(&t, false, window, cx)
            };
            let (key, hs, me) = (id.clone(), heights_rc.clone(), cx.entity_id());
            let measure = canvas(move |b, window, cx| {
                let was = hs.borrow_mut().insert(key.clone(), b.size.height.as_f32());
                if was.is_none_or(|w| (w - b.size.height.as_f32()).abs() > 0.5) { cx.defer(move |cx| cx.notify(me)); window.refresh(); }
            }, |_, _, _, _| {}).absolute().size_full();
            body = body.child(div().absolute().left(px(PAD + SHADE)).top(px(y - HEAD)).w(px(CARD_W)).child(div().relative().child(card).child(measure)));
        }
        let col = div().id("cm-pane").absolute().top_0().right_0().bottom_0().w(px(COLUMN))
            .bg(pane_ground())
            .on_mouse_move(|_, _, cx| cx.stop_propagation()).cursor_default()
            .on_mouse_down(MouseButton::Left, cx.listener(|e, _, _, cx| { cx.stop_propagation(); e.cm.menu = None; e.cm.reacting = None; if e.cm.active.take().is_some() | e.cm.text_sel.take().is_some() { cx.notify() } }))
            .child(body)
            .child(self.column_head(cx));
        Some(div().absolute().top_0().left_0().size_full().children(bars).child(col).children(history).into_any_element())
    }

    fn column_head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.open_comments();
        div().absolute().top_0().left_0().right_0().h(px(HEAD)).pl(px(PAD)).pr(px(PAD - 4.)).flex().items_center()
            .bg(pane_ground())
            .child(div().flex_1().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(color::foreground())
                .child(if matches!(crate::settings::lang(), crate::settings::Lang::Zh | crate::settings::Lang::ZhTw) { format!("评论（{n}）") } else { format!("{} ({n})", tr("评论", "Comments")) }))
            .child(icon_btn("cm-fold", "chevrons-right", 0.).el().children(crate::devtools::anchor_probe("cm-fold")).tip(tr("收起评论", "Hide comments"), None)
                .on_click(cx.listener(|e, _, _, cx| { e.cm.hidden = true; e.cm.active = None; e.cm.hover = None; e.cm.menu = None; e.cm.reacting = None; cx.notify() })))
    }

    fn fold_marks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let x = self.pane_size().width.as_f32() - 40.;
        let mut lines: Vec<(f32, Vec<String>)> = vec![];
        let (tab_top, tab_end) = (TAB_TOP - 18., TAB_TOP + TAB_H + 4.);
        for t in self.pane_threads() {
            let Some(y) = self.anchor_y(t) else { continue };
            let y = if y + 1. > tab_top && y + 1. < tab_end { tab_end - 1. } else { y };
            match lines.iter_mut().find(|(ly, _)| (ly - y).abs() < 4.) { Some((_, ids)) => ids.push(t.id.clone()), None => lines.push((y, vec![t.id.clone()])) }
        }
        lines.into_iter().map(|(y, ids)| {
            let first = ids[0].clone();
            div().id(SharedString::from(format!("cm-mark-{first}"))).absolute().left(px(x)).top(px(y + 1.)).h(px(18.)).min_w(px(22.)).px(px(5.))
                .flex().items_center().justify_center().gap(px(2.)).rounded(px(4.)).rounded_bl(px(1.))
                .bg(crate::editor_theme::Theme::comment_line()).text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color({ let l = crate::editor_theme::Theme::comment_line(); if l.l > 0.6 && l.h > 0.1 && l.h < 0.2 { crate::theme::rgbaf(0, 0, 0, 0.85) } else { gpui::white() } })
                .cursor_control().hover(|s| s.opacity(0.85))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |e, _, _, cx| e.show_comment(&first, cx)))
                .child(ids.len().to_string())
                .into_any_element()
        }).collect()
    }

    fn unfold_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        div().id("cm-unfold").absolute().top(px(TAB_TOP)).right_0().w(px(40.)).h(px(TAB_H)).flex().items_center().justify_center()
            .rounded_l(px(crate::design::R - 2.)).border_1().border_r_0().border_color(color::border()).bg(color::background())
            .cursor_control().hover(|s| s.bg(color::accent_hover()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|e, _, window, cx| e.toggle_comments(window, cx)))
            .child(crate::design::icon("comment", 16., color::muted_foreground()))
            .children(crate::devtools::anchor_probe("cm-unfold"))
            .tip(tr("展开评论", "Show comments"), None)
            .into_any_element()
    }

    fn block_bars(&self) -> Vec<AnyElement> {
        let x = self.layout.ml + self.layout.content + 10.;
        let mut out = vec![];
        let mut seen = HashSet::new();
        for s in self.cm.spans.iter().filter(|s| s.range.is_none()) {
            if !seen.insert(s.block) { continue }
            let Some(b) = self.core.block(s.block) else { continue };
            if self.core.text_of(s.block).is_some_and(|t| !t.is_empty()) && !matches!(b.kind, BlockKind::Code { .. }) { continue }
            let Some(active) = self.block_commented(s.block) else { continue };
            let active = active || b.comments.iter().any(|c| self.cm.hover.as_ref() == Some(c));
            let Some(r) = self.block_rect(s.block) else { continue };
            let o = self.rel(r.origin);
            out.push(div().absolute().left(px(x)).top(o.y).w(px(3.)).h(r.size.height).rounded(px(1.5))
                .bg(if active { crate::editor_theme::Theme::comment_line() } else { crate::editor_theme::Theme::comment_bg_active() }).into_any_element());
        }
        out
    }

    fn comment_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let body: AnyElement = if self.cm.draft.as_ref().is_some_and(|d| !d.page) {
            self.draft_card(true, cx)
        } else if let Some(t) = self.cm.active.as_ref().and_then(|a| self.core.doc.comments.iter().find(|t| &t.id == a)).cloned() {
            self.thread_card(&t, true, window, cx)
        } else if self.cm.sheet {
            let list: Vec<Thread> = self.pane_threads().into_iter().cloned().collect();
            let mut col = div().id("cm-sheet-list").flex().flex_col().gap(px(8.)).overflow_y_scroll().max_h(px(self.pane_size().height.as_f32() * 0.6));
            if list.is_empty() { col = col.child(div().p(px(16.)).text_color(color::muted_foreground()).child(tr("还没有评论", "No comments yet"))); }
            for t in &list { col = col.child(self.thread_card(t, false, window, cx)); }
            div().flex().flex_col().gap(px(8.)).child(self.sheet_head(cx)).child(col).into_any_element()
        } else { return None };
        Some(div().absolute().left_0().right_0().bottom_0().p(px(8.)).child(
            div().id("cm-sheet").max_h(px(self.pane_size().height.as_f32() * 0.7)).overflow_y_scroll()
                .when(self.cm.sheet && self.cm.draft.is_none() && self.cm.active.is_none(), |d| d.p(px(8.)).rounded(px(crate::design::R + 4.)).bg(color::background()).shadow(crate::design::shadow::popover()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(body),
        ).into_any_element())
    }

    fn sheet_head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.open_comments();
        div().flex().items_center().justify_between().px(px(4.))
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(if matches!(crate::settings::lang(), crate::settings::Lang::Zh | crate::settings::Lang::ZhTw) { format!("评论（{n}）") } else { format!("{} ({n})", tr("评论", "Comments")) }))
            .child(Button::ghost("cm-sheet-close").sized(ButtonSize::Xs).icon("x")
                .on_click(cx.listener(|e, _, _, cx| { e.cm.sheet = false; e.cm.active = None; cx.notify() })))
    }

    fn quote_line(&self, thread: Option<&str>, text: &str, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let line = text.replace('\n', " ");
        let words = match thread {
            Some(t) => self.sel_text(format!("cm-q-{t}"), t, line, vec![], vec![], cx),
            None => line.into_any_element(),
        };
        div().flex().items_center().gap(px(6.)).min_w_0().h(px(18.)).text_size(px(12.)).text_color(color::muted_foreground())
            .child(div().flex_none().w(px(2.)).h(px(12.)).rounded(px(1.)).bg(if on { crate::editor_theme::Theme::comment_line() } else { color::border() }))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(words))
            .into_any_element()
    }

    fn sel_text(&self, key: String, thread: &str, s: String, hl: Vec<(Range<usize>, HighlightStyle)>, links: Vec<(Range<usize>, String)>, cx: &mut Context<Self>) -> AnyElement {
        let key = SharedString::from(key);
        let st = StyledText::new(s.clone()).with_highlights(hl);
        let layout = st.layout().clone();
        let sel = self.cm.text_sel.as_ref().filter(|t| t.key == key).map(|t| t.anchor.min(t.head)..t.anchor.max(t.head)).filter(|r| !r.is_empty());
        let (me, thread) = (cx.entity().downgrade(), thread.to_string());
        let layer = canvas(move |b, window, _| window.insert_hitbox(b, HitboxBehavior::Normal), move |_, hb, window, _| {
            window.set_cursor_style(CursorStyle::IBeam, &hb);
            if let Some(r) = sel { for q in sel_rects(&layout, r) { window.paint_quad(fill(q, crate::editor_theme::Theme::selection())) } }
            let at = { let l = layout.clone(); move |p: Point<Pixels>| l.index_for_position(p).unwrap_or_else(|i| i).min(l.text().len()) };
            { let (me, key, at, hb, s) = (me.clone(), key.clone(), at.clone(), hb.clone(), s.clone());
              window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                  if !phase.bubble() || ev.button != MouseButton::Left || !hb.is_hovered(window) { return }
                  let ix = at(ev.position);
                  me.update(cx, |e, cx| e.text_down(&key, &thread, &s, ix, ev, window, cx)).ok();
              }); }
            { let (me, key, at) = (me.clone(), key.clone(), at.clone());
              window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                  if !phase.bubble() || ev.pressed_button != Some(MouseButton::Left) { return }
                  let ix = at(ev.position);
                  me.update(cx, |e, cx| e.text_drag(&key, ix, cx)).ok();
              }); }
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if !phase.bubble() || ev.button != MouseButton::Left { return }
                let ix = at(ev.position);
                me.update(cx, |e, cx| e.text_up(&key, ix, &links, cx)).ok();
            });
        }).absolute().inset_0();
        div().relative().child(layer).child(st).into_any_element()
    }

    fn text_down(&mut self, key: &SharedString, thread: &str, text: &str, ix: usize, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (clicks, shift) = (ev.click_count, ev.modifiers.shift);
        let ix = text.floor_char_boundary(ix);
        let (a, b) = match clicks {
            2 => { let r = super::core::word_at(text, ix); (r.start, r.end) }
            n if n >= 3 => (text[..ix].rfind('\n').map_or(0, |i| i + 1), text[ix..].find('\n').map_or(text.len(), |i| ix + i)),
            _ => (ix, ix),
        };
        let anchor = match &self.cm.text_sel { Some(t) if shift && &t.key == key => t.anchor, _ => a };
        self.cm.text_sel = Some(TextSel { key: key.clone(), thread: thread.to_string(), text: text.to_string(), anchor, head: if shift { ix } else { b }, dragging: clicks == 1, moved: shift || a != b, down: ev.position });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn text_drag(&mut self, key: &SharedString, ix: usize, cx: &mut Context<Self>) {
        let Some(t) = self.cm.text_sel.as_mut().filter(|t| &t.key == key && t.dragging) else { return };
        let ix = t.text.floor_char_boundary(ix);
        if t.head != ix { t.head = ix; t.moved = true; cx.notify() }
    }

    fn text_up(&mut self, key: &SharedString, ix: usize, links: &[(Range<usize>, String)], cx: &mut Context<Self>) {
        let Some(t) = self.cm.text_sel.as_mut().filter(|t| &t.key == key && t.dragging) else { return };
        t.dragging = false;
        if t.moved { return }
        self.cm.text_sel = None;
        if let Some((_, d)) = links.iter().find(|(r, _)| r.contains(&ix)) { cx.emit(super::view::EditorEvent::OpenDoc(d.clone())) }
        cx.notify();
    }

    pub(super) fn copy_card_words(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(s) = self.cm.text_sel.as_ref().and_then(|t| t.picked()).map(str::to_string) else { return false };
        crate::clipboard::write_text(s, cx);
        true
    }

    fn draft_card(&mut self, typing: bool, cx: &mut Context<Self>) -> AnyElement {
        let d = self.cm.draft.clone().unwrap();
        let quote = self.draft_quote(&d);
        let f = self.cm.new_field.clone();
        let empty = f.read(cx).text.trim().is_empty();
        let who = author();
        card("cm-draft", typing)
            .child(div().h(px(TOOL_H)).flex().items_center().child(self.quote_line(None, &quote, typing, cx)))
            .child(div().flex().items_center().gap(px(8.)).child(Avatar::new(&who).tinted(&who).picture(crate::profile::picture_of(&who)).sized(28.)).child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(who)))
            .child(self.typed_box(Which::New, "cm-new-box", &f, typing, cx))
            .when(!empty, |c| c.child(send_row("cm", cx.listener(|e, _, window, cx| e.cancel_comment(window, cx)), cx.listener(|e, _, window, cx| e.send_comment(window, cx)), tr("发送", "Send"))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |e, _, window, cx| {
                e.cm.active = None;
                let f = e.cm.new_field.clone();
                window.focus(&f.focus_handle(cx), cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn draft_quote(&self, d: &Draft) -> String {
        if let Some(b) = d.block_sel {
            return self.core.block(b.anchor).map(comments::block_label).unwrap_or_default();
        }
        let e = if pos_le(&self.core, d.sel.anchor, d.sel.head) { d.sel.head } else { d.sel.anchor };
        let mut out = String::new();
        for u in self.core.units() {
            let Some(r) = self.core_range_of(d.sel, u.id) else { continue };
            if let Some(t) = self.core.text_of(u.id) { if !out.is_empty() { out.push(' ') } out.push_str(&t.text[r]); }
            if u.id == e.block || out.chars().count() > 200 { break }
        }
        out
    }

    fn thread_card(&mut self, t: &Thread, sheet: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let active = self.cm.active.as_ref() == Some(&t.id);
        let hovered = self.cm.hover.as_ref() == Some(&t.id);
        let tid = t.id.clone();
        let many = t.replies.len() > 3 && !active;
        let shown: Vec<&Reply> = if many { vec![&t.replies[0]] } else { t.replies.iter().collect() };
        let quote = comments::anchor_texts(&self.core.doc).get(&t.id).cloned().unwrap_or_else(|| t.quote.clone());
        let menu_open = self.cm.menu.as_ref().is_some_and(|(a, r)| a == &t.id && r.is_none());
        let head = div().h(px(TOOL_H)).flex().items_center().gap(px(4.))
            .child(div().flex_1().min_w_0().child(self.quote_line(Some(&t.id), &quote, active || sheet, cx)))
            .when(active || hovered || sheet || menu_open, |d| d.child(self.card_tools(&tid, cx)));
        let mut c = card(SharedString::from(format!("cm-{}", t.id)), active || sheet).children(crate::devtools::anchor_probe(format!("card {}", t.quote))).children(active.then(|| crate::devtools::anchor_probe("cm-active")).flatten()).child(head);
        for r in &shown { c = c.child(self.reply_row(t, r, active || sheet, window, cx)); }
        if many {
            let id = tid.clone();
            c = c.child(div().id(SharedString::from(format!("cm-expand-{}", t.id))).pl(px(36.)).text_size(px(12.)).text_color(color::muted_foreground()).cursor_control()
                .child({ let n = t.replies.len() - 1; crate::localized_count!(n, "展开 {n} 条回复", "Show {n} reply", "Show {n} replies") })
                .on_click(cx.listener(move |e, _, _, cx| { e.pick_card(&id, cx) })));
        }
        if active || sheet {
            let f = self.cm.reply_field.clone();
            let focused = f.read(cx).is_focused(window);
            let empty = f.read(cx).text.trim().is_empty();
            c = c.child(self.typed_box(Which::Reply, "cm-reply-box", &f, focused, cx))
                .when(!empty, |c| c.child(send_row("cm-reply", cx.listener(|e, _, _, cx| { e.cm.reply_field.update(cx, |f, cx| f.set_text("", cx)); }), cx.listener(|e, _, window, cx| e.send_reply(window, cx)), tr("发送", "Send"))));
        }
        let (id, hid, rid) = (tid.clone(), tid.clone(), tid.clone());
        c.when(menu_open, |c| c.child(self.thread_menu(&tid, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|e, ev: &MouseDownEvent, _, cx| { cx.stop_propagation(); if e.cm.text_sel.as_ref().is_some_and(|t| t.down != ev.position) { e.cm.text_sel = None; cx.notify() } }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |e, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.cm.reacting = None;
                e.cm.menu = Some((rid.clone(), None));
                e.cm.menu_at = Some(ev.position);
                cx.notify()
            }))
            .on_hover(cx.listener(move |e, on: &bool, _, cx| {
                let was = e.cm.hover.clone();
                if *on { e.cm.hover = Some(hid.clone()) } else if e.cm.hover.as_ref() == Some(&hid) { e.cm.hover = None }
                if was != e.cm.hover { cx.notify() }
            }))
            .on_click(cx.listener(move |e, _, window, cx| {
                if e.cm.text_sel.as_ref().is_some_and(|t| t.moved) { return }
                if e.cm.active.as_ref() != Some(&id) { e.cm.reply_field.update(cx, |f, cx| f.set_text("", cx)); e.pick_card(&id, cx); }
                let f = e.cm.reply_field.clone();
                if e.cm.editing.is_none() { window.focus(&f.focus_handle(cx), cx); }
            }))
            .into_any_element()
    }

    fn card_tools(&self, id: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let ids: Vec<String> = self.pane_threads().iter().map(|t| t.id.clone()).collect();
        let at = ids.iter().position(|x| x == id);
        let (has_next, has_prev) = (at.is_some_and(|i| i + 1 < ids.len()), at.is_some_and(|i| i > 0));
        let (a, b, c, d, m) = (id.to_string(), id.to_string(), id.to_string(), id.to_string(), id.to_string());
        let open = self.cm.menu.as_ref().is_some_and(|(t, r)| t == id && r.is_none());
        div().relative().flex_none().flex().items_center().gap(px(2.))
            .child(icon_btn(SharedString::from(format!("cm-next-{id}")), "chevron-down", 0.).disabled(!has_next).tip(tr("下一条", "Next"), None)
                .on_click(cx.listener(move |e, _, _, cx| { cx.stop_propagation(); e.step_comment(&a, true, cx) })))
            .child(icon_btn(SharedString::from(format!("cm-prev-{id}")), "chevron-down", std::f32::consts::PI).disabled(!has_prev).tip(tr("上一条", "Previous"), None)
                .on_click(cx.listener(move |e, _, _, cx| { cx.stop_propagation(); e.step_comment(&b, false, cx) })))
            .child(crate::design::ButtonGroupSeparator::new().h(px(16.)).mx(px(2.)))
            .child(icon_btn(SharedString::from(format!("cm-link-{id}")), "link", 0.).tip(tr("复制链接", "Copy link"), None)
                .on_click(cx.listener(move |e, _, _, cx| { cx.stop_propagation(); e.copy_comment_link(&c, cx) })))
            .child(icon_btn(SharedString::from(format!("cm-solve-{id}")), "circle-check", 0.).tip(tr("解决并隐藏", "Resolve and hide"), None)
                .on_click(cx.listener(move |e, _, window, cx| { cx.stop_propagation(); e.solve_comment(&d, true, window, cx) })))
            .child(icon_btn(SharedString::from(format!("cm-more-{id}")), "ellipsis", 0.).selected(open).el().has_popup().tip(tr("更多", "More"), None).children(crate::devtools::anchor_probe("cm-more"))
                .on_click(cx.listener(move |e, _, _, cx| {
                    cx.stop_propagation();
                    e.cm.reacting = None;
                    let k = (m.clone(), None);
                    e.cm.menu = if e.cm.menu.as_ref() == Some(&k) && e.cm.menu_at.is_none() { None } else { Some(k) };
                    e.cm.menu_at = None;
                    cx.notify()
                })))
            .when(open && self.cm.menu_at.is_none(), |d| d.child(watch(&self.cm.tools_box, true, cx.entity_id())))
    }

    fn thread_menu(&self, thread: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = thread.to_string();
        let first = self.core.doc.comments.iter().find(|x| x.id == t).and_then(|x| x.replies.first()).map(|r| r.id.clone());
        let mut p = Popover::new("cm-thread-menu").menu().w(px(crate::design::menu_w::SM))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|e, _, _, cx| { if e.cm.menu.take().is_some() { e.cm.menu_at = None; cx.notify() } }));
        let mut rows = 0;
        let mut seps = 1;
        if self.cm.text_sel.as_ref().is_some_and(|s| s.thread == t && s.picked().is_some()) {
            p = p.child(MenuItem::new("cm-t-copy").label(tr("复制", "Copy")).on_click(cx.listener(|e, _, _, cx| {
                cx.stop_propagation();
                (e.cm.menu, e.cm.menu_at) = (None, None);
                e.copy_card_words(cx);
                cx.notify();
            }))).child(crate::design::MenuSeparator::new());
            rows += 1;
            seps += 1;
        }
        let t2 = t.clone();
        p = p.child(MenuItem::new("cm-t-reply").label(tr("回复", "Reply")).on_click(cx.listener(move |e, _, window, cx| {
            cx.stop_propagation();
            (e.cm.menu, e.cm.menu_at) = (None, None);
            if e.cm.active.as_ref() != Some(&t2) { e.cm.reply_field.update(cx, |f, cx| f.set_text("", cx)); e.pick_card(&t2, cx); }
            let f = e.cm.reply_field.clone();
            window.focus(&f.focus_handle(cx), cx);
        })));
        rows += 1;
        if let Some(r) = first.clone() {
            let t2 = t.clone();
            p = p.child(MenuItem::new("cm-t-edit").label(tr("编辑", "Edit")).on_click(cx.listener(move |e, _, window, cx| {
                cx.stop_propagation();
                (e.cm.menu, e.cm.menu_at) = (None, None);
                if e.cm.active.as_ref() != Some(&t2) { e.pick_card(&t2, cx); }
                e.start_edit(&t2, &r, window, cx);
            })));
            rows += 1;
        }
        if !self.links.me.is_empty() {
            let t2 = t.clone();
            p = p.child(MenuItem::new("cm-t-link").label(tr("复制链接", "Copy link")).on_click(cx.listener(move |e, _, _, cx| {
                cx.stop_propagation();
                (e.cm.menu, e.cm.menu_at) = (None, None);
                e.copy_comment_link(&t2, cx);
            })));
            rows += 1;
        }
        let t2 = t.clone();
        p = p.child(MenuItem::new("cm-t-solve").label(tr("解决并隐藏", "Resolve and hide")).on_click(cx.listener(move |e, _, window, cx| {
            cx.stop_propagation();
            (e.cm.menu, e.cm.menu_at) = (None, None);
            e.solve_comment(&t2, true, window, cx);
        })));
        rows += 1;
        let t2 = t.clone();
        p = p.child(crate::design::MenuSeparator::new())
            .child(MenuItem::new("cm-t-delete").label(tr("删除评论", "Delete comment")).destructive(true).on_click(cx.listener(move |e, _, window, cx| {
                cx.stop_propagation();
                e.delete_thread(&t2, None, window, cx);
            })));
        rows += 1;
        let h = 2. * crate::design::menu::PAD + rows as f32 * crate::design::menu::ROW_H + seps as f32 * crate::design::menu::SEP_H;
        match self.cm.menu_at {
            Some(at) => {
                let m = px(crate::design::menu::EDGE);
                deferred(anchored().position(at).snap_to_window_with_margin(Edges::all(m)).child(p)).with_priority(3).into_any_element()
            }
            None => self.hang_off_tools(h, p, 3),
        }
    }

    fn start_edit(&mut self, thread: &str, reply: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.core.doc.comments.iter().find(|x| x.id == thread).and_then(|x| x.replies.iter().find(|y| y.id == reply)).map(|y| y.text.clone()).map(|t| self.typed_text(&t)).unwrap_or_default();
        self.cm.editing = Some((thread.to_string(), reply.to_string()));
        self.cm.edit_field.update(cx, |f, cx| f.set_text(&text, cx));
        let f = self.cm.edit_field.clone();
        window.focus(&f.focus_handle(cx), cx);
        cx.notify();
    }

    fn copy_comment_link(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.links.me.is_empty() { return }
        let url = fdl_core::app_url::Target::Doc { top: None, doc: self.links.me.clone(), block: None, comment: Some(id.to_string()), element: None }.to_url();
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        self.toast_with(crate::design::Toast::new(ToastKind::Success, tr("链接已复制", "Link copied")), cx);
    }

    pub fn show_comment_link(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.core.doc.comments.iter().find(|t| t.id == id) else { return false };
        if t.solved.is_some() { self.cm.history = true; cx.notify(); return true }
        self.show_comment(id, cx);
        true
    }

    fn reply_row(&self, t: &Thread, r: &Reply, open: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let editing = self.cm.editing.as_ref().is_some_and(|(a, b)| a == &t.id && b == &r.id);
        let menu_open = self.cm.menu.as_ref().is_some_and(|(a, b)| a == &t.id && b.as_ref() == Some(&r.id));
        let picking = self.cm.reacting.as_ref().is_some_and(|(a, b)| a == &t.id && b == &r.id);
        let group = SharedString::from(format!("cm-r-{}", r.id));
        let (tid, rid) = (t.id.clone(), r.id.clone());
        let body: AnyElement = if editing {
            let f = self.cm.edit_field.clone();
            let focused = f.read(cx).is_focused(window);
            div().flex().flex_col().gap(px(8.)).child(self.typed_box(Which::Edit, "cm-edit-box", &f, focused, cx))
                .child(send_row("cm-edit", cx.listener(|e, _, _, cx| { e.cm.editing = None; cx.notify() }), cx.listener(|e, _, window, cx| e.send_edit(window, cx)), tr("确认", "Confirm")))
                .into_any_element()
        } else {
            div().text_size(px(14.)).line_height(px(22.)).text_color(color::foreground()).whitespace_normal().child(self.reply_text(&t.id, &r.id, &r.text, cx)).into_any_element()
        };
        let mut chips = div().flex().flex_wrap().gap(px(6.));
        for (emoji, who) in comments::reactions_of(r) {
            let mine = who.iter().any(|w| *w == author());
            let (t2, r2, e2) = (tid.clone(), rid.clone(), emoji.clone());
            chips = chips.child(div().id(SharedString::from(format!("cm-re-{}-{emoji}", r.id))).h(px(22.)).px(px(6.)).flex().items_center().gap(px(4.)).rounded(px(11.))
                .border_1().border_color(if mine { crate::theme::Theme::comment_line() } else { gpui::transparent_black() })
                .bg(if mine { crate::editor_theme::Theme::comment_bg() } else { color::muted() }).text_size(px(12.)).text_color(if mine { color::foreground() } else { color::muted_foreground() }).cursor_control()
                .hover(|s| s.bg(color::accent()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |e, _, window, cx| e.react(&t2, &r2, &e2, window, cx)))
                .child(emoji.clone()).child(who.join("、")));
        }
        let tools = div().relative().flex().items_center().gap(px(2.)).invisible().group_hover(group.clone(), |s| s.visible()).when(menu_open || picking, |d| d.visible())
            .child({
                let k = (tid.clone(), rid.clone());
                let (t2, r2) = (tid.clone(), rid.clone());
                let liked = r.reactions.iter().any(|(e, w)| e == "👍" && *w == author());
                icon_btn(SharedString::from(format!("cm-react-{}", r.id)), "thumbs-up", 0.).lit(liked).el().children(crate::devtools::anchor_probe("cm-react"))
                    .on_hover(cx.listener(move |e, on: &bool, _, cx| { if *on && e.cm.reacting.as_ref() != Some(&k) { e.cm.menu = None; e.cm.reacting = Some(k.clone()); cx.notify() } }))
                    .on_click(cx.listener(move |e, _, window, cx| { cx.stop_propagation(); e.react(&t2, &r2, "👍", window, cx) }))
            })
            .child({
                let (t2, name) = (tid.clone(), r.author.clone());
                icon_btn(SharedString::from(format!("cm-quote-{}", r.id)), "quote", 0.).tip(tr("回复", "Reply"), None)
                    .on_click(cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        if e.cm.active.as_ref() != Some(&t2) { e.pick_card(&t2, cx); }
                        let f = e.cm.reply_field.clone();
                        f.update(cx, |f, cx| f.set_text(&format!("{}{name}：", tr("回复 ", "Re ")), cx));
                        window.focus(&f.focus_handle(cx), cx);
                    }))
            })
            .child(icon_btn(SharedString::from(format!("cm-rm-{}", r.id)), "ellipsis", 0.).selected(menu_open)
                .on_click(cx.listener({ let (tid, rid) = (tid.clone(), rid.clone()); move |e, _, _, cx| {
                    cx.stop_propagation();
                    e.cm.reacting = None;
                    let k = (tid.clone(), Some(rid.clone()));
                    e.cm.menu = if e.cm.menu.as_ref() == Some(&k) { None } else { Some(k) };
                    e.cm.menu_at = None;
                    cx.notify()
                }})))
            .when(menu_open || picking, |d| d.child(watch(&self.cm.tools_box, true, cx.entity_id())))
            .when(menu_open, |d| d.child(self.card_menu(&tid, &rid, cx)))
            .when(picking, |d| d.child(self.reaction_picker(&tid, &rid, cx)));
        let _ = open;
        div().group(group).flex().gap(px(8.))
            .child(Avatar::new(&r.author).tinted(&r.author).picture(crate::profile::picture_of(&r.author)).sized(28.))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                .child(div().h(px(20.)).flex().items_center().gap(px(6.))
                    .child(div().flex_none().text_size(px(13.)).text_color(color::foreground()).child(r.author.clone()))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_size(px(12.)).text_color(color::muted_foreground())
                        .child(if r.edited.is_some() { format!("{} · {}", when(r.at), tr("已编辑", "edited")) } else { when(r.at) }))
                    .child(tools))
                .child(body)
                .when(!comments::reactions_of(r).is_empty(), |d| d.child(div().pt(px(4.)).child(chips))))
            .into_any_element()
    }

    fn reaction_picker(&self, thread: &str, reply: &str, cx: &mut Context<Self>) -> AnyElement {
        let mut grid = div().flex().flex_wrap().gap(px(2.)).w(px(5. * 32. + 4. * 2.));
        let me = author();
        let given: Vec<String> = self.core.doc.comments.iter().find(|t| t.id == thread).and_then(|t| t.replies.iter().find(|r| r.id == reply))
            .map(|r| r.reactions.iter().filter(|(_, w)| *w == me).map(|(e, _)| e.clone()).collect()).unwrap_or_default();
        for emoji in REACTIONS {
            let (t, r) = (thread.to_string(), reply.to_string());
            let mine = given.iter().any(|e| e == emoji);
            grid = grid.child(div().id(SharedString::from(format!("cm-pick-{emoji}"))).size(px(32.)).flex().items_center().justify_center().rounded(px(crate::design::R - 6.))
                .border_1().border_color(if mine { crate::theme::Theme::comment_line() } else { gpui::transparent_black() })
                .when(mine, |d| d.bg(crate::editor_theme::Theme::comment_bg()))
                .text_size(px(18.)).cursor_control().hover(move |s| if mine { s.bg(crate::theme::Theme::comment_bg_active()) } else { s.bg(color::accent()) })
                .on_click(cx.listener(move |e, _, window, cx| { cx.stop_propagation(); e.react(&t, &r, emoji, window, cx) }))
                .child(*emoji));
        }
        let p = Popover::new("cm-react-menu").p(px(6.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|e, _, _, cx| { if e.cm.reacting.take().is_some() { cx.notify() } }))
            .child(grid);
        self.hang_off_tools(2. * 32. + 2. + 12., p, 3)
    }

    fn hang_off_tools(&self, h: f32, p: Popover, priority: usize) -> AnyElement {
        let Some(b) = self.cm.tools_box.get() else { return div().into_any_element() };
        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, Some(h));
        let m = px(crate::design::menu::EDGE);
        deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(Edges { top: px(0.), bottom: px(0.), left: m, right: m })
            .child(p.fit(crate::design::room(pos, corner)))).with_priority(priority).into_any_element()
    }

    fn card_menu(&self, thread: &str, reply: &str, cx: &mut Context<Self>) -> AnyElement {
        let (t, r) = (thread.to_string(), reply.to_string());
        let mut p = Popover::new("cm-menu").menu().w(px(crate::design::menu_w::SM))
            .on_mouse_down_out(cx.listener(|e, _, _, cx| { if e.cm.menu.take().is_some() { cx.notify() } }));
        let words = self.core.doc.comments.iter().find(|x| x.id == t).and_then(|x| x.replies.iter().find(|y| y.id == r)).map(|y| Self::shown_text(&y.text).0).unwrap_or_default();
        p = p.child(MenuItem::new("cm-copy").label(tr("复制", "Copy")).on_click(cx.listener(move |e, _, _, cx| {
            cx.stop_propagation();
            e.cm.menu = None;
            crate::clipboard::write_text(words.clone(), cx);
            cx.notify();
        })));
        let (t2, r2) = (t.clone(), r.clone());
        p = p.child(MenuItem::new("cm-edit").label(tr("编辑", "Edit")).on_click(cx.listener(move |e, _, window, cx| {
            cx.stop_propagation();
            e.cm.menu = None;
            e.start_edit(&t2, &r2, window, cx);
        })));
        let first = self.core.doc.comments.iter().find(|x| x.id == t).is_some_and(|x| x.replies.first().is_some_and(|y| y.id == r));
        let (t3, r3) = (t.clone(), r.clone());
        p = p.child(MenuItem::new("cm-delete").label(tr("删除", "Delete"))
            .on_click(cx.listener(move |e, _, window, cx| { cx.stop_propagation(); e.delete_thread(&t3, if first { None } else { Some(r3.as_str()) }, window, cx) })));
        self.hang_off_tools(2. * crate::design::menu::PAD + 3. * crate::design::menu::ROW_H, p, 3)
    }

    pub fn toggle_history(&mut self, cx: &mut Context<Self>) { self.cm.history = !self.cm.history; cx.notify() }

    fn history_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.cm.history { return None }
        let mut solved: Vec<Thread> = self.core.doc.comments.iter().filter(|t| t.solved.is_some()).cloned().collect();
        solved.sort_by_key(|t| std::cmp::Reverse(t.solved.as_ref().map_or(0, |s| s.at)));
        let vh = self.pane_size().height.as_f32();
        let mut list = div().id("cm-history").flex().flex_col().overflow_y_scroll().max_h(px((vh - 80.).clamp(200., 560.)));
        if solved.is_empty() {
            list = list.child(div().h(px(260.)).flex().flex_col().items_center().justify_center().gap(px(12.))
                .child(crate::design::icon("comment", 40., color::border()))
                .child(div().text_size(px(13.)).text_color(color::muted_foreground()).child(tr("在这可查看所有已解决的评论", "Resolved comments show up here"))));
        }
        for t in &solved {
            let (a, b) = (t.id.clone(), t.id.clone());
            let quote = if t.whole { tr("全文评论", "On the page").to_string() } else { comments::anchor_texts(&self.core.doc).get(&t.id).cloned().unwrap_or_else(|| t.quote.clone()) };
            let mut item = div().flex().flex_col().gap(px(10.)).px(px(16.)).py(px(14.)).border_b_1().border_color(color::border())
                .child(div().flex().items_center().gap(px(8.))
                    .child(div().flex_1().text_size(px(13.)).text_color(color::foreground()).child(tr("已解决此评论", "Resolved")))
                    .child(Button::link(SharedString::from(format!("cm-reopen-{}", t.id))).sized(ButtonSize::Xs).label(tr("重新打开", "Reopen"))
                        .on_click(cx.listener(move |e, _, window, cx| e.solve_comment(&a, false, window, cx))))
                    .child(div().w(px(1.)).h(px(12.)).bg(color::border()))
                    .child(icon_btn(SharedString::from(format!("cm-hdel-{}", t.id)), "bin", 0.).tip(tr("删除", "Delete"), None)
                        .on_click(cx.listener(move |e, _, window, cx| e.delete_thread(&b, None, window, cx)))))
                .child(div().px(px(8.)).py(px(8.)).rounded(px(crate::design::R - 6.)).bg(color::muted()).child(self.quote_line(Some(&t.id), &quote, false, cx)));
            for r in &t.replies {
                item = item.child(div().flex().gap(px(8.)).child(Avatar::new(&r.author).tinted(&r.author).picture(crate::profile::picture_of(&r.author)).sized(28.))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                        .child(div().flex().gap(px(6.)).text_size(px(12.))
                            .child(div().text_color(color::foreground()).child(r.author.clone()))
                            .child(div().text_color(color::muted_foreground()).child(when(r.at))))
                        .child(div().text_size(px(14.)).line_height(px(22.)).text_color(color::foreground()).child(self.reply_text(&t.id, &r.id, &r.text, cx)))));
            }
            list = list.child(item);
        }
        let _ = window;
        let p = Popover::new("cm-history-pop").w(px(360.)).p_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().h(px(48.)).px(px(16.)).flex().items_center().gap(px(6.)).border_b_1().border_color(color::border())
                .child(div().flex_1().text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(tr("历史评论", "Comment history")))
                .child(icon_btn("cm-history-close", "x", 0.).on_click(cx.listener(|e, _, _, cx| { e.cm.history = false; cx.notify() }))))
            .child(list);
        Some(div().absolute().top(px(4.)).right(px(12.)).on_mouse_down_out(cx.listener(|e, _, _, cx| { if e.cm.history { e.cm.history = false; cx.notify() } }))
            .child(deferred(p).with_priority(3)).into_any_element())
    }

    fn field_of(&self, w: Which) -> Entity<TextField> {
        match w { Which::New => &self.cm.new_field, Which::Reply => &self.cm.reply_field, Which::Edit => &self.cm.edit_field, Which::Page => &self.cm.page_field }.clone()
    }

    fn at_event(&mut self, w: Which, ev: &TextFieldEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if *ev == TextFieldEvent::Changed { self.sync_at(w, cx); return false }
        let Some(a) = self.cm.at.filter(|a| a.field == w) else { return false };
        let n = self.doc_matches(&self.at_query(cx)).len();
        match ev {
            TextFieldEvent::Up | TextFieldEvent::Down => {
                let up = *ev == TextFieldEvent::Up;
                let m = n.max(1);
                if let Some(a) = &mut self.cm.at { a.selected = if up { (a.selected + m - 1) % m } else { (a.selected + 1) % m } }
            }
            TextFieldEvent::Submit => match self.doc_matches(&self.at_query(cx)).into_iter().nth(a.selected) {
                Some(d) => self.pick_at(d, window, cx),
                None => self.cm.at = None,
            },
            TextFieldEvent::Cancel => self.cm.at = None,
            _ => return false,
        }
        cx.notify();
        true
    }

    fn sync_at(&mut self, w: Which, cx: &mut Context<Self>) {
        let (text, caret) = { let f = self.field_of(w); let f = f.read(cx); (f.text.clone(), f.caret()) };
        match self.cm.at.filter(|a| a.field == w) {
            Some(a) => {
                let q = text.get(a.start..caret.max(a.start)).filter(|_| caret >= a.start);
                let keep = matches!(text.get(a.trigger..a.start), Some("@" | "＠"))
                    && q.is_some_and(|q| !q.contains('\n') && q.chars().count() <= 40 && !(q.ends_with(' ') && self.doc_matches(q.trim()).is_empty()));
                if !keep { self.cm.at = None; return }
                let n = self.doc_matches(q.unwrap_or("").trim()).len();
                if let Some(a) = &mut self.cm.at { a.selected = a.selected.min(n.saturating_sub(1)) }
            }
            None => {
                let c = text.get(..caret).and_then(|t| t.chars().last());
                self.cm.at = c.filter(|c| matches!(c, '@' | '＠')).map(|c| At { field: w, trigger: caret - c.len_utf8(), start: caret, selected: 0 });
            }
        }
    }

    fn at_query(&self, cx: &App) -> String {
        let Some(a) = self.cm.at else { return String::new() };
        let f = self.field_of(a.field);
        let f = f.read(cx);
        f.text.get(a.start..f.caret().max(a.start)).unwrap_or("").trim().to_string()
    }

    fn pick_at(&mut self, d: super::links::DocRef, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.cm.at.take() else { return };
        let title = crate::settings::display_title(&d.title);
        let f = self.field_of(a.field);
        f.update(cx, |f, cx| {
            let caret = f.caret().max(a.start).min(f.text.len());
            let mut t = f.text.clone();
            let put = format!("@{title} ");
            t.replace_range(a.trigger..caret, &put);
            f.set_text(&t, cx);
            f.select_range(a.trigger + put.len()..a.trigger + put.len(), cx);
        });
        window.focus(&f.focus_handle(cx), cx);
        self.cm.picked.retain(|(t, _)| *t != title);
        self.cm.picked.push((title, d.id));
    }

    fn rich(&self, s: &str) -> RichText {
        let s = s.trim();
        let mut picked: Vec<&(String, String)> = self.cm.picked.iter().filter(|(t, _)| !t.is_empty()).collect();
        picked.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
        let mut out = RichText::default();
        let (mut plain, mut i) = (String::new(), 0);
        while i < s.len() {
            let rest = &s[i..];
            let hit = rest.strip_prefix('@').or_else(|| rest.strip_prefix('＠'))
                .and_then(|r| picked.iter().find(|(t, _)| r.starts_with(t.as_str())).map(|p| (*p, rest.len() - r.len())));
            if let Some(((title, id), at)) = hit {
                if !plain.is_empty() { out.push(&plain, Marks::default()); plain.clear() }
                let link = fdl_core::docxml::to_inline(InlineKind::DocLink(InlineDocLink { id: id.clone(), title: title.clone() }));
                out.push("\u{fffc}", Marks { inline: Some(link), ..Default::default() });
                i += at + title.len();
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            plain.push(c);
            i += c.len_utf8();
        }
        if !plain.is_empty() { out.push(&plain, Marks::default()) }
        out
    }

    fn typed_text(&mut self, t: &RichText) -> String {
        let mut out = String::new();
        for (r, m) in t.spans() {
            match m.inline.as_ref() {
                Some(i) => if let Some(l) = i.doc_link() {
                    let title = doc_title(&l.id).unwrap_or_else(|| l.title.clone());
                    out.push('@'); out.push_str(&title);
                    self.cm.picked.retain(|(x, _)| *x != title);
                    self.cm.picked.push((title, l.id.clone()));
                } else if let Some(src) = i.equation() { out.push_str(src) },
                None => out.push_str(&t.text[r]),
            }
        }
        out
    }

    pub(super) fn shown_text(t: &RichText) -> (String, Vec<(Range<usize>, String)>) {
        let (mut s, mut links) = (String::new(), vec![]);
        for (r, m) in t.spans() {
            match m.inline.as_ref() {
                Some(i) => if let Some(l) = i.doc_link() {
                    let a = s.len();
                    s.push('@'); s.push_str(&doc_title(&l.id).unwrap_or_else(|| l.title.clone()));
                    links.push((a..s.len(), l.id.clone()));
                } else if let Some(src) = i.equation() { s.push_str(src) },
                None => s.push_str(&t.text[r]),
            }
        }
        (s, links)
    }

    fn reply_text(&self, thread: &str, id: &str, t: &RichText, cx: &mut Context<Self>) -> AnyElement {
        let (s, links) = Self::shown_text(t);
        let hl = links.iter().map(|(r, _)| (r.clone(), HighlightStyle { color: Some(crate::theme::Theme::link()), ..Default::default() })).collect();
        self.sel_text(format!("cm-r-{id}"), thread, s, hl, links, cx)
    }

    fn typed_box(&self, w: Which, id: &'static str, f: &Entity<TextField>, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let keep = self.cm.at_box.clone();
        let (fg, hint) = (color::foreground(), color::placeholder());
        if f.read(cx).color != fg || f.read(cx).placeholder_color != hint { f.update(cx, |t, _| { t.color = fg; t.placeholder_color = hint; }); }
        let mut d = div().relative().child(input_box(id, f, focused, cx)).children(crate::devtools::anchor_probe(id));
        if focused { d = d.child(watch(&keep, self.cm.at.is_some(), cx.entity_id())) }
        if focused && self.cm.at.is_some_and(|a| a.field == w) { d = d.children(self.at_panel(cx)) }
        d.into_any_element()
    }

    fn at_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let a = self.cm.at?;
        let b = self.cm.at_box.get()?;
        let docs = self.doc_matches(&self.at_query(cx));
        let rows: f32 = docs.iter().take(8).map(|d| if !d.folder && d.modified > 0 { 12. + crate::design::text::SM_LINE + crate::design::text::XS_LINE } else { crate::design::menu::ROW_H }).sum();
        let h = 2. * crate::design::menu::PAD + if docs.is_empty() { 24. + crate::design::text::SM_LINE } else { rows };
        let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, Some(h.min(AT_MAX_H)));
        let mut p = Popover::new("cm-at").menu().w(px(280.)).fit(crate::design::room(pos, corner).min(AT_MAX_H))
            .on_mouse_down_out(cx.listener(|e, _, _, cx| { if e.cm.at.take().is_some() { cx.notify() } }));
        if docs.is_empty() {
            p = p.child(div().p(px(12.)).text_size(px(13.)).text_color(color::muted_foreground()).child(crate::settings::text("没有匹配结果，换个关键词试试吧")));
        }
        for (k, d) in docs.into_iter().take(8).enumerate() {
            let pick = d.clone();
            p = p.child(MenuItem::new(("cm-at", k)).selected(k == a.selected).leading(super::links::doc_avatar(&d, 16.))
                .label(crate::settings::display_title(&d.title))
                .when(!d.path.is_empty(), |m| m.description(d.path.clone()))
                .on_mouse_move(cx.listener(move |e, _: &MouseMoveEvent, _, cx| { if let Some(a) = &mut e.cm.at && a.selected != k { a.selected = k; cx.notify() } }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |e, _: &MouseDownEvent, window, cx| { cx.stop_propagation(); e.pick_at(pick.clone(), window, cx); cx.notify() })));
        }
        let m = px(crate::design::menu::EDGE);
        Some(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(Edges { top: px(0.), bottom: px(0.), left: m, right: m }).child(p)).with_priority(4).into_any_element())
    }

    pub(super) fn page_comments_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = rustc_hash::FxHasher::default();
        self.cm.page_open.hash(&mut h);
        for t in self.core.doc.comments.iter().filter(|t| t.whole && t.solved.is_none()) {
            t.id.hash(&mut h);
            for r in &t.replies { (&r.id, r.edited, r.text.plain_text(), &r.reactions).hash(&mut h); }
        }
        (self.cm.page_box, self.cm.at, self.cm.hover.as_ref(), self.cm.menu.as_ref(), self.cm.menu_at.map(|p| (p.x.as_f32().to_bits(), p.y.as_f32().to_bits())), self.cm.reacting.as_ref(), self.cm.editing.as_ref()).hash(&mut h);
        h.finish()
    }

    pub(super) fn page_comments(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let threads: Vec<Thread> = self.core.doc.comments.iter().filter(|t| t.whole && t.solved.is_none()).cloned().collect();
        if threads.is_empty() && !self.cm.page_open { return None }
        let f = self.cm.page_field.clone();
        let focused = f.read(cx).is_focused(window);
        let empty = f.read(cx).text.trim().is_empty();
        let mut col = div().id("cm-page").pt(px(48.)).pb(px(8.)).flex().flex_col().gap(px(16.)).cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().pb(px(10.)).border_b_1().border_color(color::border()).text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).text_color(color::foreground())
                .child(tr("全文评论", "Comments on the page")));
        for t in &threads {
            for r in &t.replies {
                col = col.child(self.reply_row(t, r, true, window, cx));
            }
        }
        col = col.child(self.typed_box(Which::Page, "cm-page-box", &f, focused, cx))
            .when(!empty, |c| c.child(send_row("cm-page", cx.listener(|e, _, _, cx| { e.cm.page_field.update(cx, |f, cx| f.set_text("", cx)); }), cx.listener(|e, _, window, cx| e.send_page_comment(window, cx)), tr("发送", "Send"))));
        Some(col.into_any_element())
    }
}

fn watch(keep: &Rc<Cell<Option<Bounds<Pixels>>>>, open: bool, me: EntityId) -> impl IntoElement {
    let keep = keep.clone();
    canvas(move |b, window, cx| { if keep.replace(Some(b)) != Some(b) && open { cx.defer(move |cx| cx.notify(me)); window.refresh(); } }, |_, _, _, _| {}).absolute().inset_0()
}

fn card(id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    let r = crate::design::R - 4.;
    div().id(id).relative().flex().flex_col().gap(px(10.)).px(px(12.)).pt(px(8.)).pb(px(12.)).rounded(px(r))
        .text_color(color::foreground()).cursor_default()
        .border_1().map(|d| if active { d.bg(color::popover()).border_color(gpui::transparent_black()).shadow(crate::design::shadow::picked()) } else { d.bg(color::card()).border_color(color::border()) })
}

pub fn pane_ground() -> Hsla { color::background() }

fn input_box(id: &'static str, f: &Entity<TextField>, focused: bool, cx: &App) -> impl IntoElement {
    let b = div().id(id).min_h(px(REPLY_H)).px(px(10.)).py(px(4.)).flex().items_center().rounded(px(crate::design::R - 6.)).bg(color::field()).border_1()
        .map(|d| if focused { d.border_color(color::ring()).shadow(vec![crate::design::shadow::ring(color::focus_ring(), 3.)]) } else { d.border_color(color::input()) });
    crate::gallery::text_in(f, b, cx)
}

fn send_row(id: &'static str, cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, send: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, label: &'static str) -> impl IntoElement {
    div().flex().justify_end().gap(px(8.))
        .child(Button::outline(SharedString::from(format!("{id}-cancel"))).sized(ButtonSize::Sm).label(tr("取消", "Cancel")).on_click(move |e, w, cx| { cx.stop_propagation(); cancel(e, w, cx) }))
        .child(Button::primary(SharedString::from(format!("{id}-send"))).sized(ButtonSize::Sm).label(label).on_click(move |e, w, cx| { cx.stop_propagation(); send(e, w, cx) }))
}

struct IconBtn { id: ElementId, icon: &'static str, turn: f32, selected: bool, disabled: bool, lit: bool }
fn icon_btn(id: impl Into<ElementId>, icon: &'static str, turn: f32) -> IconBtn { IconBtn { id: id.into(), icon, turn, selected: false, disabled: false, lit: false } }
impl IconBtn {
    fn selected(mut self, on: bool) -> Self { self.selected = on; self }
    fn lit(mut self, on: bool) -> Self { self.lit = on; self.selected |= on; self }
    fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    fn tip(self, text: &'static str, _: Option<()>) -> Button { self.el().tip(text, None) }
    fn on_click(self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Button { self.el().on_click(f) }
    fn el(self) -> Button {
        let fg = if self.lit { crate::theme::Theme::comment_line() } else { color::muted_foreground() };
        let glyph = |name: &str| { let s = crate::design::icon(name, 16., fg); if self.turn != 0. { s.with_transformation(Transformation::rotate(radians(self.turn))) } else { s } };
        let svg = if self.icon == "chevrons-right" {
            div().flex().items_center().child(glyph("chevron-right")).child(div().ml(px(-9.)).child(glyph("chevron-right"))).into_any_element()
        } else { glyph(self.icon).into_any_element() };
        Button::ghost(self.id).sized(ButtonSize::Xs).selected(self.selected).disabled(self.disabled)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(svg)
    }
}

fn room_below(low: f32, end: f32) -> f32 { if low <= end { 0. } else { (low - end + CARD_END).ceil() } }

fn pos_le(core: &super::core::Core, a: Pos, b: Pos) -> bool {
    if a.block == b.block { return a.offset <= b.offset }
    let units = core.units();
    let at = |id| units.iter().position(|u| u.id == id);
    at(a.block) <= at(b.block)
}

fn clamp(core: &super::core::Core, sel: Selection) -> Option<Selection> {
    let fit = |p: Pos| core.text_of(p.block).map(|t| Pos::new(p.block, t.text.floor_char_boundary(p.offset.min(t.len()))));
    Some(Selection { anchor: fit(sel.anchor)?, head: fit(sel.head)? })
}

fn sel_rects(l: &TextLayout, r: Range<usize>) -> Vec<Bounds<Pixels>> {
    let (Some(a), Some(b)) = (l.position_for_index(r.start), l.position_for_index(r.end)) else { return vec![] };
    let (lh, bx) = (l.line_height(), l.bounds());
    if (a.y - b.y).abs() < px(0.5) { return vec![Bounds::from_corners(a, point(b.x, b.y + lh))] }
    let mut v = vec![Bounds::from_corners(a, point(bx.right(), a.y + lh))];
    if b.y > a.y + lh { v.push(Bounds::from_corners(point(bx.left(), a.y + lh), point(bx.right(), b.y))) }
    v.push(Bounds::from_corners(point(bx.left(), b.y), point(b.x, b.y + lh)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn the_page_makes_room_for_its_last_card() {
        assert_eq!(room_below(300., 300.), 0.);
        assert_eq!(room_below(500.5, 300.), 241.);
        assert_eq!(room_below(-99.5, -300.), 241.);
    }
}
