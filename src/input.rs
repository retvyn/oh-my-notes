use crate::editor::core::{next_word, prev_word};
use crate::editor::text::{LayoutCache, RichTextElement, TextSpec};
use crate::model::{Align, BlockId, RichText};
use crate::theme::Theme;
use gpui::*;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{cell::Cell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    field,
    [Backspace, DeleteToHome, Delete, DeleteWordBack, DeleteWordForward, Left, Right, SelectLeft, SelectRight, WordLeft, WordRight, SelectWordLeft, SelectWordRight, Home, End, FieldStart, FieldEnd, ExtendFieldStart, ExtendFieldEnd, ExtendHome, ExtendEnd, ExtendUp, ExtendDown, SelectAll, Copy, Cut, Paste, Submit, ShiftSubmit, SecondarySubmit, Cancel, Up, Down, Undo, Redo, Tab, ShiftTab]
);

pub(crate) fn clamp_range(s: &str, r: Range<usize>) -> Range<usize> {
    let e = s.floor_char_boundary(r.end);
    s.floor_char_boundary(r.start).min(e)..e
}

pub fn bind_keys(cx: &mut App) {
    let c = Some("TextField");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("cmd-backspace", DeleteToHome, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("alt-backspace", DeleteWordBack, c),
        KeyBinding::new("alt-delete", DeleteWordForward, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("alt-left", WordLeft, c),
        KeyBinding::new("alt-right", WordRight, c),
        KeyBinding::new("alt-shift-left", SelectWordLeft, c),
        KeyBinding::new("alt-shift-right", SelectWordRight, c),
        KeyBinding::new("cmd-left", Home, c),
        KeyBinding::new("cmd-right", End, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("cmd-up", FieldStart, Some("CommentField")),
        KeyBinding::new("cmd-down", FieldEnd, Some("CommentField")),
        KeyBinding::new("cmd-shift-up", ExtendFieldStart, Some("CommentField")),
        KeyBinding::new("cmd-shift-down", ExtendFieldEnd, Some("CommentField")),
        KeyBinding::new("cmd-shift-left", ExtendHome, Some("CommentField")),
        KeyBinding::new("cmd-shift-right", ExtendEnd, Some("CommentField")),
        KeyBinding::new("shift-home", ExtendHome, Some("CommentField")),
        KeyBinding::new("shift-end", ExtendEnd, Some("CommentField")),
        KeyBinding::new("shift-up", ExtendUp, Some("CommentField")),
        KeyBinding::new("shift-down", ExtendDown, Some("CommentField")),
        KeyBinding::new("cmd-a", SelectAll, c),
        KeyBinding::new("cmd-c", Copy, c),
        KeyBinding::new("cmd-x", Cut, c),
        KeyBinding::new("cmd-v", Paste, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("shift-enter", ShiftSubmit, c),
        KeyBinding::new("cmd-enter", SecondarySubmit, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("ctrl-p", Up, c),
        KeyBinding::new("ctrl-n", Down, c),
        KeyBinding::new("tab", Tab, c),
        KeyBinding::new("shift-tab", ShiftTab, c),
        KeyBinding::new("cmd-z", Undo, c),
        KeyBinding::new("cmd-shift-z", Redo, c),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    Changed,
    Submit,
    ShiftSubmit,
    SecondarySubmit,
    Cancel,
    Up,
    Down,
    BackspaceEmpty,
    LeftEdge,
    RightEdge,
    Tab,
    ShiftTab,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(u64::MAX - 1_000_000);

pub struct TextField {
    focus: FocusHandle,
    pub text: String,
    sel: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    pub blur_placeholder: Option<SharedString>,
    cache: LayoutCache,
    id: BlockId,
    pub size: f32,
    pub line_height: f32,
    pub placeholder_color: Hsla,
    pub color: Hsla,
    init_dark: bool,
    pub align: Align,
    pub wrap: bool,
    pub multiline: bool,
    pub(crate) comment_navigation: bool,
    row_end: bool,
    preferred_x: Option<Pixels>,
    at_dismissed: Option<usize>,
    pub mono: bool,
    pub font_runs: Option<crate::editor::text::FontRuns>,
    pub font: Option<&'static str>,
    pub metrics: Option<(f32, f32)>,
    pub breaks: Option<crate::editor::text::Breaks>,
    pub shift: Point<Pixels>,
    pub max_len: Option<usize>,
    pub digits: bool,
    pub email: bool,
    pub masked: bool,
    pub tab_events: bool,
    pub shift_newline: bool,
    pub hide_caret: bool,
    glide: crate::editor::caret_glide::CaretGlide,
    selecting: bool,
    pointer_hidden: bool,
    scroll: Rc<Cell<Pixels>>,
    history: History,
}

#[derive(Clone, Debug, PartialEq)]
struct Snapshot { text: String, sel: Range<usize>, reversed: bool }

const UNDO_DEPTH: usize = 100;

#[derive(Default)]
struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    typing_at: Option<usize>,
}

impl History {
    fn remember(&mut self, now: Snapshot, at: usize, insert: bool) {
        if insert && self.typing_at == Some(at) { return; }
        self.undo.push(now);
        if self.undo.len() > UNDO_DEPTH { self.undo.remove(0); }
        self.redo.clear();
    }

    fn step(&mut self, back: bool, now: Snapshot) -> Option<Snapshot> {
        let to = if back { self.undo.pop() } else { self.redo.pop() }?;
        if back { self.redo.push(now) } else { self.undo.push(now) }
        self.typing_at = None;
        Some(to)
    }
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        TextField {
            focus: cx.focus_handle().tab_stop(true),
            text: String::new(),
            sel: 0..0,
            reversed: false,
            marked: None,
            placeholder: placeholder.into(),
            blur_placeholder: None,
            cache: Default::default(),
            id: BlockId(NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            size: 0.,
            line_height: 0.,
            placeholder_color: Hsla::transparent_black(),
            color: Hsla::transparent_black(),
            init_dark: crate::theme::dark(),
            align: Align::Left,
            wrap: false,
            multiline: false,
            comment_navigation: false,
            row_end: false,
            preferred_x: None,
            at_dismissed: None,
            mono: false,
            font_runs: None,
            font: None,
            metrics: None,
            breaks: None,
            shift: Point::default(),
            max_len: None,
            digits: false,
            email: false,
            masked: false,
            tab_events: false,
            shift_newline: false,
            hide_caret: false,
            glide: Default::default(),
            selecting: false,
            pointer_hidden: false,
            scroll: Rc::new(Cell::new(px(0.))),
            history: History::default(),
        }
    }

    pub fn placeholder(&self) -> &SharedString { &self.placeholder }

    pub fn set_placeholder(&mut self, s: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = s.into();
        cx.notify();
    }

    pub fn set_text(&mut self, s: &str, cx: &mut Context<Self>) {
        self.reset_row();
        self.at_dismissed = None;
        self.text = s.to_string();
        self.sel = self.text.len()..self.text.len();
        self.marked = None;
        self.forget_history();
        cx.notify();
    }

    pub fn set_text_typed_over(&mut self, text: &str, typed: &str, cx: &mut Context<Self>) {
        self.set_text(text, cx);
        self.replace(0..self.text.len(), typed, cx);
        self.history.typing_at = Some(self.sel.end);
    }

    fn forget_history(&mut self) { self.history = History::default(); }

    fn snapshot(&self) -> Snapshot { Snapshot { text: self.text.clone(), sel: self.sel.clone(), reversed: self.reversed } }

    fn remember(&mut self, at: usize, insert: bool) { let now = self.snapshot(); self.history.remember(now, at, insert); }

    fn step(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let now = self.snapshot();
        let Some(to) = self.history.step(back, now) else { return false };
        self.reset_row();
        self.at_dismissed = None;
        (self.text, self.sel, self.reversed) = (to.text, to.sel, to.reversed);
        self.marked = None;
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
        true
    }

    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.reset_row();
        self.sel = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    pub(crate) fn caret_to_end(&mut self, cx: &mut Context<Self>) {
        self.reset_row();
        self.sel = self.text.len()..self.text.len();
        self.reversed = false;
        self.marked = None;
        cx.notify();
    }

    pub fn select_range(&mut self, r: Range<usize>, cx: &mut Context<Self>) {
        self.reset_row();
        let (a, b) = (r.start.min(r.end), r.start.max(r.end));
        self.sel = clamp_range(&self.text, a..b);
        self.reversed = false;
        cx.notify();
    }

    pub fn caret(&self) -> usize { self.cursor() }

    pub fn selection(&self) -> Range<usize> { self.sel.clone() }

    pub fn query(&self) -> std::borrow::Cow<'_, str> { without_marked(&self.text, self.marked8()) }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.sel.start } else { self.sel.end }
    }

    fn move_to(&mut self, o: usize, cx: &mut Context<Self>) {
        self.reset_row();
        self.history.typing_at = None;
        self.sel = o..o;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, o: usize, cx: &mut Context<Self>) {
        self.reset_row();
        self.history.typing_at = None;
        if self.reversed {
            self.sel.start = o;
        } else {
            self.sel.end = o;
        }
        if self.sel.end < self.sel.start {
            self.reversed = !self.reversed;
            self.sel = self.sel.end..self.sel.start;
        }
        cx.notify();
    }

    fn prev(&self, o: usize) -> usize {
        self.text.grapheme_indices(true).rev().find_map(|(i, _)| (i < o).then_some(i)).unwrap_or(0)
    }

    fn next(&self, o: usize) -> usize {
        self.text.grapheme_indices(true).find_map(|(i, _)| (i > o).then_some(i)).unwrap_or(self.text.len())
    }

    fn replace(&mut self, range: Range<usize>, s: &str, cx: &mut Context<Self>) { self.replace_as(range, s, true, cx) }

    fn replace_as(&mut self, range: Range<usize>, s: &str, record: bool, cx: &mut Context<Self>) {
        self.reset_row();
        self.at_dismissed = None;
        let range = clamp_range(&self.text, range);
        let typed = range.is_empty() && !s.is_empty() && !s.contains(['\n', '\r']);
        if record { self.remember(range.start, typed); }
        let mut s = if self.multiline { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.replace(['\n', '\r'], " ") };
        if self.digits {
            s = s.chars().filter_map(|c| match c { '0'..='9' => Some(c), '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32), _ => None }).collect();
        }
        if self.email {
            s = s.chars().filter(|c| !c.is_whitespace()).map(|c| match c { '。' | '．' | '｡' => '.', '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c), _ => c }).collect();
        }
        if self.masked { s.retain(|c| c.is_ascii_graphic()); }
        if let Some(max) = self.max_len {
            let room = max.saturating_sub(self.text.chars().count() - self.text[range.clone()].chars().count());
            if let Some((cut, _)) = s.char_indices().nth(room) {
                s.truncate(cut);
            }
        }
        if record { self.marked = None; }
        self.text.replace_range(range.clone(), &s);
        let o = range.start + s.len();
        self.sel = o..o;
        self.reversed = false;
        self.history.typing_at = (typed || !record).then_some(o);
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.text.is_empty() {
            cx.emit(TextFieldEvent::BackspaceEmpty);
            return;
        }
        if self.sel.is_empty() {
            let p = self.prev(self.cursor());
            self.select_to(p, cx);
        }
        self.replace(self.sel.clone(), "", cx);
    }

    fn delete_to_home(&mut self, _: &DeleteToHome, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let start = self.text[..self.cursor()].rfind('\n').map_or(0, |i| i + 1);
            self.select_to(start, cx);
        }
        self.replace(self.sel.clone(), "", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let n = self.next(self.cursor());
            self.select_to(n, cx);
        }
        self.replace(self.sel.clone(), "", cx);
    }

    fn delete_word(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let to = word_end(&self.text, self.cursor(), forward, self.masked);
            self.select_to(to, cx);
        }
        self.replace(self.sel.clone(), "", cx);
    }

    fn delete_word_back(&mut self, _: &DeleteWordBack, _: &mut Window, cx: &mut Context<Self>) { self.delete_word(false, cx) }

    fn delete_word_forward(&mut self, _: &DeleteWordForward, _: &mut Window, cx: &mut Context<Self>) { self.delete_word(true, cx) }

    fn line_rtl(&self) -> bool {
        !self.masked && line_rtl_at(&self.text, self.cursor())
    }

    fn move_h(&mut self, right: bool, word: bool, extend: bool, cx: &mut Context<Self>) {
        let forward = right != self.line_rtl();
        if !extend && !word && self.sel.is_empty() && (if forward { self.cursor() == self.text.len() } else { self.cursor() == 0 }) {
            cx.emit(if right { TextFieldEvent::RightEdge } else { TextFieldEvent::LeftEdge });
        }
        let o = move_h_offset(&self.text, &self.sel, self.cursor(), forward, word, extend);
        if extend { self.select_to(o, cx) } else { self.move_to(o, cx) }
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) { self.move_h(false, false, false, cx); }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) { self.move_h(true, false, false, cx); }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) { self.move_h(false, false, true, cx); }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) { self.move_h(true, false, true, cx); }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) { self.move_h(false, true, false, cx); }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) { self.move_h(true, true, false, cx); }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) { self.move_h(false, true, true, cx); }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) { self.move_h(true, true, true, cx); }

    fn wrapped_nav(&self) -> bool {
        self.comment_navigation || (self.wrap && self.shift_newline && !self.multiline)
    }

    fn reset_row(&mut self) {
        self.row_end = false;
        self.preferred_x = None;
    }

    fn place_caret(&mut self, offset: usize, end: bool, extend: bool, cx: &mut Context<Self>) {
        let offset = self.text.floor_char_boundary(offset);
        if extend { self.select_to(offset, cx) } else { self.move_to(offset, cx) }
        self.row_end = end;
    }

    fn line_edge(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        let mut target = (if end { self.text.len() } else { 0 }, false);
        if self.wrapped_nav() && !self.text.is_empty() {
            let cache = self.cache.borrow();
            if let Some(l) = cache.get(&self.id) {
                let i = l.row_index_for_caret(self.cursor(), self.row_end);
                if let Some(row) = l.rows.get(i) {
                    target = if end != self.line_rtl() { (row.range.end, l.row_wraps(i)) } else { (row.range.start, false) };
                }
            }
        }
        self.place_caret(target.0, target.1, extend, cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(false, false, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(true, false, cx);
    }

    pub(crate) fn comment_step(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        if self.text.is_empty() || self.marked8().is_some() { return }
        let (offset, end, x) = {
            let cache = self.cache.borrow();
            let Some(l) = cache.get(&self.id) else { return };
            let i = l.row_index_for_caret(self.cursor(), self.row_end);
            let x = self.preferred_x.unwrap_or_else(|| if self.row_end { l.position_at_row_end(self.cursor()).x } else { l.position_for(self.cursor()).x });
            let (offset, end) = if !down && i == 0 { (0, false) }
                else if down && i + 1 >= l.rows.len() { (self.text.len(), false) }
                else { l.caret_in_row(if down { i + 1 } else { i - 1 }, x) };
            (offset, end, x)
        };
        self.place_caret(offset, end, extend, cx);
        self.preferred_x = Some(x);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all_text(cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.sel.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.sel.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.sel.is_empty() && !self.masked {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.sel.clone()].to_string()));
            self.replace(self.sel.clone(), "", cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = cx.read_from_clipboard().and_then(|i| i.text()) {
            self.replace(self.sel.clone(), &t, cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.replace(self.sel.clone(), "\n", cx);
        }
        cx.emit(TextFieldEvent::Submit);
    }

    fn secondary_submit(&mut self, _: &SecondarySubmit, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline { return cx.propagate() }
        cx.emit(TextFieldEvent::SecondarySubmit);
    }

    fn shift_submit(&mut self, _: &ShiftSubmit, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.replace(self.sel.clone(), "\n", cx);
        }
        if self.shift_newline {
            self.multiline = true;
            self.replace(self.sel.clone(), "\n", cx);
            self.multiline = false;
            return;
        }
        cx.emit(TextFieldEvent::ShiftSubmit);
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if !self.step(true, cx) && !self.multiline { cx.propagate(); }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if !self.step(false, cx) && !self.multiline { cx.propagate(); }
    }

    fn tab(&mut self, _: &Tab, _: &mut Window, cx: &mut Context<Self>) {
        if self.tab_events { cx.emit(TextFieldEvent::Tab); } else { cx.propagate(); }
    }

    fn shift_tab(&mut self, _: &ShiftTab, _: &mut Window, cx: &mut Context<Self>) {
        if self.tab_events { cx.emit(TextFieldEvent::ShiftTab); } else { cx.propagate(); }
    }

    fn move_line(&mut self, dir: f32, cx: &mut Context<Self>) {
        let target = {
            let cache = self.cache.borrow();
            let Some(l) = cache.get(&self.id) else { return };
            let at = l.position_for(self.cursor());
            let y = at.y + l.line_height * (0.5 + dir);
            let first = l.position_for(0).y;
            let last = l.position_for(self.text.len()).y;
            if y < first {
                0
            } else if y > last + l.line_height {
                self.text.len()
            } else {
                l.index_for(point(at.x, y)).min(self.text.len())
            }
        };
        self.move_to(target, cx);
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        if self.wrap && self.shift_newline && !self.multiline {
            self.at_dismissed = Some(self.cursor());
        }
        cx.emit(TextFieldEvent::Cancel);
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.move_line(-1., cx);
        }
        if !self.comment_navigation && self.wrap && self.shift_newline && !at_mention_active(&self.text, self.cursor(), self.at_dismissed) {
            return self.comment_step(false, false, cx);
        }
        cx.emit(TextFieldEvent::Up);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            return self.move_line(1., cx);
        }
        if !self.comment_navigation && self.wrap && self.shift_newline && !at_mention_active(&self.text, self.cursor(), self.at_dismissed) {
            return self.comment_step(true, false, cx);
        }
        cx.emit(TextFieldEvent::Down);
    }

    fn index_for(&self, p: Point<Pixels>) -> usize {
        self.cache.borrow().get(&self.id).map(|l| l.index_for(p)).map(|i| if self.masked { i / 3 } else { i }).unwrap_or(0).min(self.text.len())
    }

    fn shown(&self, o: usize) -> usize { if self.masked { o * 3 } else { o } }

    fn on_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let i = self.index_for(ev.position);
        if ev.click_count >= 3 { self.select_all_text(cx); return; }
        if ev.click_count == 2 {
            let w = self.text.split_word_bound_indices().map(|(s, w)| s..s + w.len()).find(|r| r.contains(&i) || r.end == i && i == self.text.len());
            match w { Some(r) => self.select_range(r, cx), None => self.select_all_text(cx) }
            return;
        }
        self.selecting = true;
        if ev.modifiers.shift { self.select_to(i, cx) } else { self.move_to(i, cx) }
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && ev.pressed_button == Some(MouseButton::Left) {
            let i = self.index_for(ev.position);
            self.select_to(i, cx);
        }
    }

    fn on_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn to16(&self, o: usize) -> usize { to16(&self.text, o) }
    fn range16(&self, r: &Range<usize>) -> Range<usize> { self.to16(r.start)..self.to16(r.end) }
    fn range8(&self, r: &Range<usize>) -> Range<usize> { range8(&self.text, r) }
    fn marked8(&self) -> Option<Range<usize>> { live_marked(&self.text, self.marked.clone()) }
}

pub(crate) fn to16(s: &str, o: usize) -> usize { s[..s.floor_char_boundary(o)].encode_utf16().count() }

pub(crate) fn from16(s: &str, o16: usize) -> usize {
    let mut n = 0;
    for (i, ch) in s.char_indices() {
        if n >= o16 {
            return i;
        }
        n += ch.len_utf16();
    }
    s.len()
}

fn range8(s: &str, r: &Range<usize>) -> Range<usize> {
    let e = from16(s, r.end);
    from16(s, r.start).min(e)..e
}

fn without_marked(s: &str, marked: Option<Range<usize>>) -> std::borrow::Cow<'_, str> {
    match marked { Some(r) if !r.is_empty() => format!("{}{}", &s[..r.start], &s[r.end..]).into(), _ => s.into() }
}

pub(crate) fn live_marked(s: &str, marked: Option<Range<usize>>) -> Option<Range<usize>> { marked.filter(|r| clamp_range(s, r.clone()) == *r) }

fn compose_range(s: &str, sel: &Range<usize>, marked: Option<Range<usize>>, range16: Option<Range<usize>>) -> Range<usize> {
    clamp_range(s, range16.map(|r| range8(s, &r)).or(live_marked(s, marked)).unwrap_or(sel.clone()))
}

fn compose(text: &mut String, sel: &Range<usize>, marked: Option<Range<usize>>, range16: Option<Range<usize>>, s: &str, new_sel16: Option<Range<usize>>) -> (Range<usize>, Option<Range<usize>>) {
    let r = compose_range(text, sel, marked, range16);
    text.replace_range(r.clone(), s);
    let marked = (!s.is_empty()).then(|| r.start..r.start + s.len());
    let end = r.start + s.len();
    let sel = new_sel16.map(|ns| { let base = to16(text, r.start); range8(text, &(base + ns.start..base + ns.end)) }).unwrap_or(end..end);
    (sel, marked)
}

impl EntityInputHandler for TextField {
    fn text_input_configuration(&mut self, _: &mut Window, _: &mut Context<Self>) -> TextInputConfiguration {
        TextInputConfiguration { numeric: self.digits, email: self.email, ..Default::default() }
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range8(&range);
        actual.replace(self.range16(&r));
        Some(self.text[r].to_string())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> { Some(self.text.encode_utf16().count()) }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range16(&self.sel), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked8().map(|r| self.range16(&r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, s: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.pointer_hidden = true;
        let r = compose_range(&self.text, &self.sel, self.marked.clone(), range);
        let composed = self.marked.take().is_some();
        self.replace_as(r, s, !composed, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        s: &str,
        new_sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pointer_hidden = true;
        if self.marked8().is_none() {
            let r = compose_range(&self.text, &self.sel, self.marked.clone(), range.clone());
            self.remember(r.start, r.is_empty());
        }
        let (sel, marked) = compose(&mut self.text, &self.sel, self.marked.clone(), range, s, new_sel);
        self.reset_row();
        self.at_dismissed = None;
        (self.sel, self.marked) = (sel, marked);
        self.reversed = false;
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = self.range8(&range);
        let cache = self.cache.borrow();
        let l = cache.get(&self.id)?;
        let a = l.position_for(self.shown(r.start));
        let b = l.position_for(self.shown(r.end));
        Some(Bounds::from_corners(a, point(b.x, b.y + l.line_height)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to16(self.index_for(p)))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        self.glide.frame();
        let (size, line_height) = resolve_size(self.size, self.line_height, crate::theme::ui_font());
        let color = resolve_color(self.color, self.init_dark);
        let placeholder_color = resolve_placeholder_color(self.placeholder_color, self.init_dark);
        let mut spec = TextSpec::body();
        spec.doc_font = false;
        spec.size = size;
        spec.line_height = line_height;
        spec.color = color;
        spec.wrap = self.wrap;
        spec.mono = self.mono;
        spec.font_runs = self.font_runs.clone();
        spec.font = self.font;
        spec.metrics = self.metrics;
        spec.breaks = self.breaks.clone();
        spec.shift = self.shift;
        let (placeholder, placeholder_color) = match (&self.blur_placeholder, focused) {
            (Some(ph), false) => (crate::settings::label(ph.clone()).into(), color),
            _ => (crate::settings::label(self.placeholder.clone()).into(), placeholder_color),
        };
        let el = RichTextElement {
            id: self.id,
            text: RichText::plain(if self.masked { "•".repeat(self.text.len()) } else { self.text.clone() }),
            spec,
            align: self.align,
            placeholder: Some(placeholder),
            placeholder_color: Some(placeholder_color),
            placeholder_dx: 0.,
            selection: (focused && !self.sel.is_empty()).then(|| self.shown(self.sel.start)..self.shown(self.sel.end)),
            caret: Some(self.shown(self.cursor())),
            caret_row_end: self.row_end,
            fit_content: false,
            inert: false,
            glide: (focused && !self.hide_caret && !self.masked && crate::settings::smooth_caret()).then(|| self.glide.clone()),
            marked: if self.masked { None } else { self.marked8() },
            cache: self.cache.clone(),
            show_caret: focused && !self.hide_caret && self.sel.is_empty(),
            block_caret: false,
            line_select: false,
            highlight: None,
            found: vec![],
            spelling: vec![],
            comments: vec![],
            eq_counter: 0,
            button_edit: None,
            scroll: Some(self.scroll.clone()),
        };
        let entity = cx.entity();
        let focus = self.focus.clone();
        let pointer_hidden = self.pointer_hidden;
        div()
            .id(("text-field", self.id.0))
            .track_focus(&self.focus)
            .key_context(if self.wrapped_nav() { "TextField CommentField" } else { "TextField" })
            .cursor(CursorStyle::IBeam)
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_to_home))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_back))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(|f, _: &FieldStart, _, cx| f.move_to(0, cx)))
            .on_action(cx.listener(|f, _: &FieldEnd, _, cx| f.move_to(f.text.len(), cx)))
            .on_action(cx.listener(|f, _: &ExtendFieldStart, _, cx| f.select_to(0, cx)))
            .on_action(cx.listener(|f, _: &ExtendFieldEnd, _, cx| f.select_to(f.text.len(), cx)))
            .on_action(cx.listener(|f, _: &ExtendHome, _, cx| f.line_edge(false, true, cx)))
            .on_action(cx.listener(|f, _: &ExtendEnd, _, cx| f.line_edge(true, true, cx)))
            .on_action(cx.listener(|f, _: &ExtendUp, _, cx| f.comment_step(false, true, cx)))
            .on_action(cx.listener(|f, _: &ExtendDown, _, cx| f.comment_step(true, true, cx)))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::shift_submit))
            .on_action(cx.listener(Self::secondary_submit))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::shift_tab))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_up))
            .text_color(color)
            .child(el)
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(b, entity.clone()), cx);
                        if pointer_hidden {
                            crate::devtools::hide_cursor(cx);
                            let e = entity.clone();
                            window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    e.update(cx, |f, cx| {
                                        f.pointer_hidden = false;
                                        cx.notify();
                                    });
                                }
                            });
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

fn resolve_size(size: f32, line_height: f32, ui: f32) -> (f32, f32) {
    let s = if size > 0. { size } else { ui };
    let lh = if line_height > 0. { line_height } else { (s * 1.46).round() };
    (s, lh)
}

fn resolve_color(c: Hsla, init_dark: bool) -> Hsla {
    if c.a <= 0. { return Theme::text(); }
    if crate::theme::dark() != init_dark {
        if c == crate::theme::with_dark(init_dark, Theme::text) { return Theme::text(); }
        if c == crate::theme::with_dark(init_dark, crate::design::color::foreground) { return crate::design::color::foreground(); }
        if c == crate::theme::with_dark(init_dark, crate::editor_theme::Theme::caption) { return crate::editor_theme::Theme::caption(); }
    }
    c
}

fn resolve_placeholder_color(c: Hsla, init_dark: bool) -> Hsla {
    if c.a <= 0. { return Theme::text_placeholder(); }
    if crate::theme::dark() != init_dark {
        if c == crate::theme::with_dark(init_dark, Theme::text_placeholder) { return Theme::text_placeholder(); }
        if c == crate::theme::with_dark(init_dark, Theme::text_disabled) { return Theme::text_disabled(); }
        if c == crate::theme::with_dark(init_dark, crate::design::color::placeholder) { return crate::design::color::placeholder(); }
    }
    c
}

fn line_rtl_at(text: &str, offset: usize) -> bool {
    let o = offset.min(text.len());
    let start = text[..o].rfind('\n').map_or(0, |i| i + 1);
    crate::editor::bidi::rtl_line(text[start..].split('\n').next().unwrap_or(""))
}

fn word_end(text: &str, cursor: usize, forward: bool, masked: bool) -> usize {
    if masked { return if forward { text.len() } else { 0 } }
    move_h_offset(text, &(cursor..cursor), cursor, forward, true, true)
}

fn at_mention_active(text: &str, cursor: usize, dismissed: Option<usize>) -> bool {
    if dismissed == Some(cursor) { return false }
    let o = text.floor_char_boundary(cursor);
    let line_start = text[..o].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..o];
    let Some((idx, ch)) = before.char_indices().rev().find(|&(_, c)| matches!(c, '@' | '＠')) else { return false };
    let q = &before[idx + ch.len_utf8()..];
    q.chars().count() <= 40 && !q.ends_with(' ')
}

fn move_h_offset(text: &str, sel: &Range<usize>, cursor: usize, forward: bool, word: bool, extend: bool) -> usize {
    if !extend && !sel.is_empty() {
        return if forward { sel.end } else { sel.start };
    }
    match (forward, word) {
        (true, false) => text[cursor..].chars().next().map_or(cursor, |c| cursor + c.len_utf8()),
        (false, false) => text[..cursor].chars().next_back().map_or(0, |c| cursor - c.len_utf8()),
        (true, true) => next_word(text, cursor),
        (false, true) => prev_word(text, cursor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Snapshot { Snapshot { text: text.into(), sel: text.len()..text.len(), reversed: false } }

    #[core::prelude::v1::test]
    fn option_delete_takes_a_word() {
        let t = "Weekly notes draft";
        assert_eq!(&t[word_end(t, t.len(), false, false)..], "draft");
        assert_eq!(&t[..word_end(t, 0, true, false)], "Weekly");
        assert_eq!(word_end(t, 12, false, true), 0);
        assert_eq!(word_end(t, 12, true, true), t.len());
        assert_eq!(word_end("", 0, false, false), 0);
    }

    #[core::prelude::v1::test]
    fn comment_at_mention_guard_yields_to_wrapped_navigation() {
        assert!(at_mention_active("see @doc", 8, None));
        assert!(at_mention_active("see ＠笔记", "see ＠笔记".len(), None));
        assert!(!at_mention_active("see @doc", 8, Some(8)));
        assert!(!at_mention_active("see @doc ", 9, None));
        assert!(!at_mention_active("see @doc\nsecond line", "see @doc\nsecond line".len(), None));
        assert!(!at_mention_active("plain wrapped comment", 21, None));
    }

    #[core::prelude::v1::test]
    fn typing_joins_one_step() {
        let mut h = History::default();
        h.remember(at("三体"), 0, false);
        h.typing_at = Some(6);
        h.remember(at("改过"), 6, true);
        h.typing_at = Some(9);
        assert_eq!(h.undo.len(), 1);
        h.typing_at = None;
        h.remember(at("改过了"), 3, true);
        assert_eq!(h.undo.len(), 2);
        assert_eq!(h.step(true, at("改x过了")), Some(at("改过了")));
        assert_eq!(h.step(true, at("改过了")), Some(at("三体")));
        assert_eq!(h.step(true, at("三体")), None);
        assert_eq!(h.step(false, at("三体")), Some(at("改过了")));
        h.remember(at("改过了"), 0, false);
        assert_eq!(h.step(false, at("")), None);
    }

    #[core::prelude::v1::test]
    fn the_query_leaves_out_the_composition() {
        let (mut text, mut sel, mut marked) = ("笔记".to_string(), 6..6, None);
        for n in 1..=3 {
            (sel, marked) = compose(&mut text, &sel, marked, None, &"xia"[..n], Some(n..n));
        }
        assert_eq!(text, "笔记xia");
        assert_eq!((without_marked(&text, live_marked(&text, marked)).as_ref(), sel), ("笔记", 9..9));
        assert_eq!(without_marked(&text, None), "笔记xia");
    }

    #[core::prelude::v1::test]
    fn composing_after_the_text_is_emptied() {
        let (mut text, mut sel, mut marked) = (String::new(), 0..0, None);
        for n in 1..=3 {
            (sel, marked) = compose(&mut text, &sel, marked, None, &"xia"[..n], Some(n..n));
        }
        assert_eq!((text.as_str(), &sel, &marked), ("xia", &(3..3), &Some(0..3)));
        text.clear();
        sel = 0..0;
        assert_eq!(live_marked(&text, marked.clone()), None);
        (sel, marked) = compose(&mut text, &sel, marked, None, "x", Some(1..1));
        assert_eq!((text.as_str(), &sel, &marked), ("x", &(1..1), &Some(0..1)));
        let back = |a, b| Range { start: a, end: b };
        let mut t = "中文".to_string();
        (sel, marked) = compose(&mut t, &(0..0), Some(2..9), Some(back(5, 1)), "x", Some(back(7, 3)));
        assert_eq!((t.as_str(), sel.start <= sel.end, sel.end <= t.len()), ("中x文", true, true));
        assert!(marked.is_some_and(|m| t.is_char_boundary(m.start) && t.is_char_boundary(m.end)));
        assert_eq!(compose_range("中文", &(9..9), Some(1..4), None), 6..6);
        assert_eq!((to16("中文", 4), from16("中文", 9), range8("中文", &back(9, 1))), (1, 6, 3..3));
        assert_eq!(clamp_range("", 1..2), 0..0);
    }

    #[core::prelude::v1::test]
    fn rtl_arrow_keys_follow_visual_direction() {
        let text = "مرحبا عالم\nhello world";
        let rtl = line_rtl_at(text, 0);
        assert!(rtl);
        assert_eq!(move_h_offset(text, &(0..0), 0, rtl, false, false), 2);
        assert_eq!(move_h_offset(text, &(0..0), 0, true, true, false), 10);
        assert_eq!(move_h_offset(text, &(10..10), 10, false, true, false), 0);
        assert_eq!(move_h_offset(text, &(0..10), 10, true, false, false), 10);
        assert_eq!(move_h_offset(text, &(0..10), 10, false, false, false), 0);
        let line2 = text.find("hello").unwrap();
        assert!(!line_rtl_at(text, line2));
        assert_eq!(move_h_offset(text, &(line2..line2), line2, true, false, false), line2 + 1);
    }

    #[core::prelude::v1::test]
    fn dynamic_field_metrics_and_theme_colors_adapt() {
        assert_eq!(resolve_size(0., 0., 12.), (12., 18.));
        assert_eq!(resolve_size(0., 0., 13.), (13., 19.));
        assert_eq!(resolve_size(0., 0., 15.), (15., 22.));
        assert_eq!(resolve_size(16., 0., 13.), (16., 23.));
        assert_eq!(resolve_size(16., 24., 15.), (16., 24.));
        crate::theme::with_dark(true, || {
            assert_eq!(resolve_color(Hsla::transparent_black(), false), Theme::text());
            assert_eq!(resolve_placeholder_color(Hsla::transparent_black(), false), Theme::text_placeholder());
            let light_dis = crate::theme::with_dark(false, Theme::text_disabled);
            assert_eq!(resolve_placeholder_color(light_dis, false), Theme::text_disabled());
            let custom = gpui::rgb(0xff0000).into();
            assert_eq!(resolve_color(custom, false), custom);
        });
        assert_eq!(clamp_range("中文", 1..5), 0..3);
        assert_eq!(clamp_range("中文", 4..99), 3..6);
    }
}
