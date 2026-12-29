use super::core::{Core, EditKind, Pos, Selection, TITLE};
use super::view::Editor;
use crate::input::TextField;
use crate::model::*;
use crate::editor_theme::Theme;
use crate::editor_ui::{TipExt, TipSide};
use crate::design::{Button, ButtonSize, ButtonVariant, Field, FieldSize, Popover};
use gpui::{prelude::FluentBuilder, *};
use regex::Regex;
use rustc_hash::FxHashMap;
use std::ops::Range;
use crate::design::Pointer;

pub struct Find {
    pub replace: bool,
    pub regex: bool,
    pub invalid: bool,
    pub capped: bool,
    pub matches: Vec<(BlockId, Range<usize>)>,
    match_ords: Vec<usize>,
    by_block: FxHashMap<BlockId, Range<usize>>,
    block_ord: FxHashMap<BlockId, usize>,
    ord_gen: Option<u64>,
    last_query: String,
    last_regex: bool,
    last_struct_gen: Option<u64>,
    last_display_gen: u64,
    compiled: Option<Regex>,
    scratch: Vec<Range<usize>>,
    pub current: Option<usize>,
}

pub use fdl_core::find::{MAX_HITS, PlainMatcher, compile, expand_all, find_in, find_re_into, replace_in};

fn single_dirty_block(dirty: &[(u64, BlockId)]) -> Option<BlockId> {
    let &(_, first) = dirty.first()?;
    dirty.iter().all(|&(_, bid)| bid == first).then_some(first)
}

fn find_anchor(ords: &[usize], matches: &[(BlockId, Range<usize>)], anchor: (usize, usize)) -> usize {
    let (mut lo, mut hi) = (0usize, matches.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if (ords[mid], matches[mid].1.start) < anchor {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo < matches.len() { lo } else { 0 }
}

impl Find {
    pub fn new(replace: bool, regex: bool) -> Self {
        Self {
            replace,
            regex,
            invalid: false,
            capped: false,
            matches: vec![],
            match_ords: vec![],
            by_block: FxHashMap::default(),
            block_ord: FxHashMap::default(),
            ord_gen: None,
            last_query: String::new(),
            last_regex: regex,
            last_struct_gen: None,
            last_display_gen: 0,
            compiled: None,
            scratch: vec![],
            current: None,
        }
    }

    pub fn hits_of(&self, id: BlockId) -> Vec<(Range<usize>, bool)> {
        let Some(r) = self.by_block.get(&id) else { return vec![] };
        r.clone().map(|i| (self.matches[i].1.clone(), self.current == Some(i))).collect()
    }

    fn sync_ords(&mut self, core: &Core) {
        if self.ord_gen == Some(core.struct_gen) {
            return;
        }
        self.block_ord.clear();
        core.for_each_visible_text_block(|ord, id, _| {
            self.block_ord.insert(id, ord);
            true
        });
        self.ord_gen = Some(core.struct_gen);
    }

    fn ord_of(&self, core: &Core, id: BlockId) -> usize {
        if let Some(&o) = self.block_ord.get(&id) {
            return o;
        }
        core.units().iter().position(|u| u.id == id).unwrap_or(usize::MAX)
    }

    fn rebuild_by_block(&mut self) {
        self.by_block.clear();
        let mut i = 0;
        while i < self.matches.len() {
            let bid = self.matches[i].0;
            let start = i;
            while i < self.matches.len() && self.matches[i].0 == bid {
                i += 1;
            }
            self.by_block.insert(bid, start..i);
        }
    }

    fn pick_current(&mut self, anchor: Option<(usize, usize)>) {
        self.current = (!self.matches.is_empty()).then(|| {
            anchor.map_or(0, |a| find_anchor(&self.match_ords, &self.matches, a))
        });
    }

    #[cfg(any(test, debug_assertions))]
    pub(crate) fn check_invariants(&self) {
        assert_eq!(self.matches.len(), self.match_ords.len());
        assert!(self.matches.len() <= MAX_HITS);
        for (i, pair) in self.matches.windows(2).enumerate() {
            let a = (self.match_ords[i], pair[0].1.start);
            let b = (self.match_ords[i + 1], pair[1].1.start);
            assert!(a <= b);
        }
        let mut covered = 0usize;
        for (&bid, r) in &self.by_block {
            assert!(r.start < r.end && r.end <= self.matches.len());
            for i in r.clone() {
                assert_eq!(self.matches[i].0, bid);
            }
            covered += r.len();
        }
        assert_eq!(covered, self.matches.len());
        if self.matches.is_empty() {
            assert!(self.current.is_none());
        } else if let Some(cur) = self.current {
            assert!(cur < self.matches.len());
        }
    }

    pub fn refresh_core(&mut self, core: &Core, q: &str, from_caret: bool) {
        self.sync_ords(core);
        let anchor = if from_caret {
            let h = core.ordered().0;
            Some((self.ord_of(core, h.block), h.offset))
        } else {
            self.current.and_then(|i| self.matches.get(i)).map(|(id, r)| (self.ord_of(core, *id), r.start))
        };

        if q.is_empty() {
            self.invalid = false;
            self.capped = false;
            self.matches.clear();
            self.match_ords.clear();
            self.by_block.clear();
            self.compiled = None;
            self.last_query.clear();
            self.last_regex = self.regex;
            self.last_struct_gen = Some(core.struct_gen);
            self.last_display_gen = core.display_gen;
            self.current = None;
            #[cfg(debug_assertions)]
            self.check_invariants();
            return;
        }

        let same_regex_q = self.regex && self.last_regex && self.last_query == q && !self.invalid;
        if self.regex {
            if !same_regex_q {
                match compile(q) {
                    Ok(re) => {
                        self.compiled = re;
                        self.invalid = false;
                    }
                    Err(_) => {
                        self.compiled = None;
                        self.invalid = true;
                        self.capped = false;
                        self.matches.clear();
                        self.match_ords.clear();
                        self.by_block.clear();
                        self.last_query = q.to_string();
                        self.last_regex = true;
                        self.last_struct_gen = Some(core.struct_gen);
                        self.last_display_gen = core.display_gen;
                        self.current = None;
                        #[cfg(debug_assertions)]
                        self.check_invariants();
                        return;
                    }
                }
            }
        } else {
            self.compiled = None;
            self.invalid = false;
        }

        let same_struct = self.last_struct_gen == Some(core.struct_gen);
        let same_query = self.last_regex == self.regex && !self.invalid && self.last_query == q;

        if same_struct && same_query && self.last_display_gen == core.display_gen {
            self.pick_current(anchor);
            #[cfg(debug_assertions)]
            self.check_invariants();
            return;
        }

        if same_struct && same_query && !self.capped
            && let Some(dirty) = core.dirty_text_log_since(self.last_display_gen)
            && let Some(bid) = single_dirty_block(dirty)
        {
            if let (Some(&ord), Some(t)) = (self.block_ord.get(&bid), core.text_of(bid)) {
                self.scratch.clear();
                if self.regex {
                    if let Some(re) = self.compiled.as_ref() {
                        find_re_into(t, re, MAX_HITS + 1, &mut self.scratch);
                    }
                } else {
                    let mut plain = PlainMatcher::new(q);
                    plain.find_into(t, MAX_HITS + 1, &mut self.scratch);
                }
                let old_r = self.by_block.get(&bid).cloned();
                if old_r.is_some() || !self.scratch.is_empty() {
                    let splice_r = old_r.unwrap_or_else(|| {
                        let p = self.match_ords.partition_point(|&o| o < ord);
                        p..p
                    });
                    let old_len = splice_r.len();
                    let new_len = self.scratch.len();
                    self.matches.splice(splice_r.clone(), self.scratch.drain(..).map(|r| (bid, r)));
                    self.match_ords.splice(splice_r.clone(), std::iter::repeat_n(ord, new_len));
                    if self.matches.len() > MAX_HITS {
                        self.matches.truncate(MAX_HITS);
                        self.match_ords.truncate(MAX_HITS);
                        self.capped = true;
                        self.rebuild_by_block();
                    } else if new_len != old_len {
                        let delta = new_len as isize - old_len as isize;
                        for v in self.by_block.values_mut() {
                            if v.start >= splice_r.end {
                                v.start = (v.start as isize + delta) as usize;
                                v.end = (v.end as isize + delta) as usize;
                            }
                        }
                        if new_len == 0 {
                            self.by_block.remove(&bid);
                        } else {
                            self.by_block.insert(bid, splice_r.start..splice_r.start + new_len);
                        }
                    }
                }
            }
            self.last_query = q.to_string();
            self.last_regex = self.regex;
            self.last_display_gen = core.display_gen;
            self.pick_current(anchor);
            #[cfg(debug_assertions)]
            self.check_invariants();
            return;
        }

        self.matches.clear();
        self.match_ords.clear();
        self.by_block.clear();
        let mut plain = (!self.regex).then(|| PlainMatcher::new(q));
        let re = self.compiled.as_ref();
        let matches = &mut self.matches;
        let match_ords = &mut self.match_ords;
        let by_block = &mut self.by_block;
        let scratch = &mut self.scratch;
        let mut capped = false;
        core.for_each_visible_text_block(|ord, id, t| {
            if matches.len() >= MAX_HITS {
                scratch.clear();
                if let Some(m) = plain.as_mut() {
                    m.find_into(t, 1, scratch);
                } else if let Some(re) = re {
                    find_re_into(t, re, 1, scratch);
                }
                if !scratch.is_empty() {
                    capped = true;
                    return false;
                }
                return true;
            }
            scratch.clear();
            let rem = MAX_HITS + 1 - matches.len();
            if let Some(m) = plain.as_mut() {
                m.find_into(t, rem, scratch);
            } else if let Some(re) = re {
                find_re_into(t, re, rem, scratch);
            }
            if !scratch.is_empty() {
                let start = matches.len();
                matches.extend(scratch.drain(..).map(|r| (id, r)));
                match_ords.resize(matches.len(), ord);
                if matches.len() > MAX_HITS {
                    capped = true;
                    matches.truncate(MAX_HITS);
                    match_ords.truncate(MAX_HITS);
                    if start < MAX_HITS {
                        by_block.insert(id, start..MAX_HITS);
                    }
                    return false;
                }
                by_block.insert(id, start..matches.len());
            }
            true
        });
        self.capped = capped;
        self.last_query = q.to_string();
        self.last_regex = self.regex;
        self.last_struct_gen = Some(core.struct_gen);
        self.last_display_gen = core.display_gen;
        self.pick_current(anchor);
        #[cfg(debug_assertions)]
        self.check_invariants();
    }
}

pub fn first_body_hit(core: &Core, q: &str) -> Option<(BlockId, Range<usize>)> {
    let mut matcher = PlainMatcher::new(q);
    if matcher.is_empty() { return None; }
    let mut out = None;
    let mut scratch = vec![];
    core.for_each_visible_text_block(|_, id, t| {
        if id == TITLE { return true; }
        scratch.clear();
        matcher.find_into(t, 1, &mut scratch);
        if let Some(r) = scratch.pop() {
            out = Some((id, r));
            return false;
        }
        true
    });
    out
}

pub fn body_hit_on(core: &Core, q: &str, line: &str, nth: usize) -> Option<(BlockId, Range<usize>)> {
    let mut matcher = PlainMatcher::new(q);
    if matcher.is_empty() { return None; }
    let mut n = nth;
    let mut found = None;
    let mut scratch = vec![];
    core.for_each_visible_text_block(|_, id, t| {
        if id == TITLE { return true; }
        for (p, _) in t.text.match_indices(line) {
            let e = p + line.len();
            if (p > 0 && t.text.as_bytes()[p - 1] != b'\n') || (e < t.text.len() && t.text.as_bytes()[e] != b'\n') { continue }
            scratch.clear();
            matcher.find_into(t, usize::MAX, &mut scratch);
            for r in scratch.iter().filter(|r| r.start >= p && r.end <= e) {
                if n == 0 {
                    found = Some((id, r.clone()));
                    return false;
                }
                n -= 1;
            }
        }
        true
    });
    found.or_else(|| first_body_hit(core, q))
}

const BOX_W: f32 = 404.;
const BTN_W: f32 = 80.;

impl Editor {
    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_in_table(window, cx) { return }
        let (a, b) = self.core.ordered();
        if !self.core.in_block_mode() && a.block == b.block && a.offset < b.offset {
            let s = self.core.text_of(a.block).and_then(|t| t.text.get(a.offset..b.offset)).unwrap_or("").to_string();
            if !s.contains('\n') {
                self.find_field.update(cx, |f, cx| f.set_text(&s, cx));
            }
        }
        let regex = crate::settings::prefs().find_regex;
        self.find = Some(Find::new(replace && !self.read_only, regex));
        self.slash = None;
        self.menu = None;
        for f in [&self.find_field, &self.replace_field] {
            f.update(cx, |f, _| {
                f.size = 13.;
                f.line_height = 20.;
            });
        }
        self.refresh_find(true, cx);
        let field = self.find_field.clone();
        window.focus(&field.focus_handle(cx), cx);
        field.update(cx, |f, cx| f.select_all_text(cx));
        self.scroll_to_current(window);
        cx.notify();
    }

    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.find.take() else { return };
        if apply_find_selection(&mut self.core, &mut self.md_preview_hold, f.current.and_then(|i| f.matches.get(i).cloned())) {
            self.toolbar_hidden = true;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn reveal_body_hit(&mut self, q: &str, on: Option<(&str, usize)>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.table_file { return false; }
        if let Some((line, nth)) = on.filter(|_| !self.board_file) { return self.reveal_hit(body_hit_on(&self.core, q, line, nth), window, cx) }
        let hit = if self.board_file { None } else { first_body_hit(&self.core, q) };
        if self.show_board_hit(q, hit.as_ref().map(|h| h.0), window, cx) { return true; }
        self.reveal_hit(hit, window, cx)
    }

    fn reveal_hit(&mut self, hit: Option<(BlockId, Range<usize>)>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((id, r)) = hit else { return false };
        apply_find_selection(&mut self.core, &mut self.md_preview_hold, Some((id, r.clone())));
        self.toolbar_hidden = true;
        self.restore_top = None;
        self.reveal = Some((super::render::Reveal::Find(Pos::new(id, r.start)), 0));
        window.refresh();
        cx.notify();
        true
    }

    pub fn refresh_find(&mut self, from_caret: bool, cx: &App) {
        let Some(f) = self.find.as_mut() else { return };
        let q = &self.find_field.read(cx).text;
        f.refresh_core(&self.core, q, from_caret);
    }

    pub fn find_hits(&self, id: BlockId) -> Vec<(Range<usize>, bool)> {
        self.find.as_ref().map_or_else(Vec::new, |f| f.hits_of(id))
    }

    pub(super) fn step_find(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        let n = f.matches.len();
        if n == 0 {
            return;
        }
        f.current = Some(match f.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        });
        self.scroll_to_current(window);
        cx.notify();
    }

    fn scroll_to_current(&mut self, window: &mut Window) {
        let Some((id, r)) = self.find.as_ref().and_then(|f| f.matches.get(f.current?).cloned()) else { return };
        self.restore_top = None;
        self.reveal = Some((super::render::Reveal::Find(Pos::new(id, r.start)), 0));
        window.refresh();
    }

    fn replace_range(&mut self, id: BlockId, r: Range<usize>, with: &str) {
        let Some(t) = self.core.text_mut(id) else { return };
        replace_in(t, r, with, id == TITLE);
    }

    fn find_regex(&self, cx: &App) -> Option<Regex> {
        let f = self.find.as_ref().filter(|f| f.regex)?;
        f.compiled.clone().or_else(|| compile(&self.find_field.read(cx).text).ok().flatten())
    }

    fn replacements(&self, id: BlockId, hits: &[Range<usize>], with: &str, cx: &App) -> Vec<String> {
        match (self.find_regex(cx), self.core.text_of(id)) {
            (Some(re), Some(t)) => expand_all(&t.text, &re, hits, with),
            _ => hits.iter().map(|_| with.to_string()).collect(),
        }
    }

    fn toggle_regex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        f.regex = !f.regex;
        let mut p = crate::settings::prefs();
        p.find_regex = f.regex;
        let _ = crate::settings::save(&p);
        self.refresh_find(true, cx);
        self.scroll_to_current(window);
        let field = self.find_field.clone();
        window.focus(&field.focus_handle(cx), cx);
        cx.notify();
    }

    fn after_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.core.fix_selection();
        if self.core.dirty {
            self.core.dirty = false;
            cx.emit(super::view::EditorEvent::Changed);
        }
        self.refresh_find(false, cx);
        self.scroll_to_current(window);
        cx.notify();
    }

    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return self.read_only_toast(cx);
        }
        let Some((id, r)) = self.find.as_ref().and_then(|f| f.matches.get(f.current?).cloned()) else { return };
        let with = self.replace_field.read(cx).text.clone();
        let with = self.replacements(id, std::slice::from_ref(&r), &with, cx).pop().unwrap_or(with);
        let marks = if id == TITLE || self.core.is_code(id) {
            Marks::default()
        } else {
            self.core
                .text_of(id)
                .and_then(|t| t.spans().find(|(sr, _)| sr.start < r.end && sr.end > r.start).map(|(_, m)| m.clone()))
                .map(|mut m| {
                    m.inline = None;
                    m
                })
                .unwrap_or_default()
        };
        let prev_sel = self.core.sel;
        self.core.break_coalescing();
        self.core.pending_marks = Some(marks);
        self.core.replace_in_block(id, r.clone(), &with);
        self.core.pending_marks = None;
        self.core.break_coalescing();
        self.core.sel = prev_sel;
        if let Some(f) = &mut self.find {
            let next = f.current.map_or(0, |i| i + 1);
            f.current = f.matches.get(next).map(|_| next).or(f.current);
            let delta = with.len() as isize - r.len() as isize;
            for (b, m) in f.matches.iter_mut() {
                if *b == id && m.start >= r.end {
                    *m = (m.start as isize + delta) as usize..(m.end as isize + delta) as usize;
                }
            }
        }
        self.after_replace(window, cx);
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return self.read_only_toast(cx);
        }
        let Some(f) = &self.find else { return };
        if f.matches.is_empty() {
            return;
        }
        let was_capped = f.capped;
        let matches = f.matches.clone();
        let with = self.replace_field.read(cx).text.clone();
        let mut edits = vec![];
        for chunk in matches.chunk_by(|a, b| a.0 == b.0) {
            let hits: Vec<Range<usize>> = chunk.iter().map(|(_, r)| r.clone()).collect();
            let texts = self.replacements(chunk[0].0, &hits, &with, cx);
            edits.extend(hits.into_iter().zip(texts).map(|(r, s)| (chunk[0].0, r, s)));
        }
        self.core.checkpoint(EditKind::Other);
        self.core.clear_extra_cursors();
        for (id, r, s) in edits.into_iter().rev() {
            self.replace_range(id, r, &s);
        }
        self.after_replace(window, cx);
        if was_capped {
            self.toast_kind(
                crate::editor_ui::ToastKind::Info,
                &crate::localized_format!(
                    "匹配超过 {} 处，已替换首批结果，可再次点击“全部替换”处理剩余项",
                    "More than {} matches found — replaced the first batch; click Replace All again for the rest",
                    MAX_HITS
                ),
                cx,
            );
        }
    }

    pub(super) fn on_find_event(&mut self, ev: &crate::input::TextFieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        use crate::input::TextFieldEvent as E;
        match ev {
            E::Changed => {
                self.refresh_find(true, cx);
                self.scroll_to_current(window);
                cx.notify();
            }
            E::Submit => self.step_find(true, window, cx),
            E::ShiftSubmit => self.step_find(false, window, cx),
            E::Cancel => self.close_find(window, cx),
            _ => {}
        }
    }

    pub(super) fn find_box(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.find.as_ref()?;
        let n = f.matches.len();
        let more = if f.capped { "+" } else { "" };
        let counter = match f.current {
            _ if f.invalid => crate::settings::text("正则有误").to_string(),
            Some(i) if n > 0 => format!("{} / {n}{more}", i + 1),
            _ => "0 / 0".to_string(),
        };
        let (invalid, regex) = (f.invalid, f.regex);
        let replace = f.replace && !self.read_only;
        let tab = |id: &'static str, label: &'static str, active: bool, to_replace: bool| {
            div()
                .id(id)
                .relative()
                .h_full()
                .flex()
                .items_center()
                .cursor_control()
                .text_size(px(15.))
                .text_color(if active { crate::design::color::foreground() } else { Theme::text_caption() })
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(!active, |d| d.hover(|s| s.text_color(Theme::text())))
                .child(label)
                .when(active, |d| {
                    d.child(div().absolute().bottom_0().left_0().right_0().h(px(2.)).rounded(px(1.)).bg(crate::design::color::foreground()))
                })
                .on_click(cx.listener(move |e, _, window, cx| {
                    if let Some(f) = &mut e.find {
                        f.replace = to_replace;
                    }
                    let field = e.find_field.clone();
                    window.focus(&field.focus_handle(cx), cx);
                    cx.notify();
                }))
        };
        let input = |id: &'static str, field: &Entity<TextField>, suffix: Option<String>, toggle: Option<AnyElement>| {
            let focused = field.read(cx).is_focused(window);
            Field::new(id)
                .sized(FieldSize::Sm)
                .focused(focused)
                .gap(px(8.))
                .child(field.clone())
                .children(suffix.map(|s| {
                    let color = if invalid { Theme::danger() } else { Theme::text_caption() };
                    div().flex_none().text_size(px(12.)).line_height(px(20.)).text_color(color).child(s)
                }))
                .children(toggle)
        };
        let regex_toggle = Button::ghost("find-regex")
            .sized(ButtonSize::Xs)
            .selected(regex)
            .mr(px(-6.))
            .w(px(24.))
            .font_weight(FontWeight::SEMIBOLD)
            .label(".*")
            .tip_label(crate::settings::text("正则表达式").into(), TipSide::Above)
            .on_click(cx.listener(|e, _, window, cx| e.toggle_regex(window, cx)))
            .into_any_element();
        let label = |s: &'static str| div().text_size(px(13.)).line_height(px(20.)).text_color(Theme::text()).child(s);
        let enabled = n > 0;
        let button = |id: &'static str, text: &'static str, primary: bool| {
            Button::new(id, if primary { ButtonVariant::Primary } else { ButtonVariant::Outline }).sized(ButtonSize::Sm).min_w(px(BTN_W)).disabled(!enabled).label(text)
        };
        let prev = button("find-prev", crate::settings::text("上一处"), false)
            .tip_label("Shift + Enter".into(), TipSide::Above)
            .on_click(cx.listener(|e, _, window, cx| e.step_find(false, window, cx)));
        let next = button("find-next", crate::settings::text("下一处"), false)
            .tip_label("Enter".into(), TipSide::Above)
            .on_click(cx.listener(|e, _, window, cx| e.step_find(true, window, cx)));
        let pad = 20.;
        let replace_all = || button("find-replace-all", crate::settings::text("全部替换"), true).on_click(cx.listener(|e, _, window, cx| e.replace_all(window, cx)));
        let replace_one = || button("find-replace", crate::settings::text("替换"), false).on_click(cx.listener(|e, _, window, cx| e.replace_one(window, cx)));
        let body = div()
            .px(px(pad))
            .pb(px(pad))
            .flex()
            .flex_col()
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .flex_col()
                    .when(replace, |d| d.child(label(crate::settings::text("查找"))))
                    .child(div().when(replace, |d| d.mt(px(6.))).child(input("find-field", &self.find_field, Some(counter), Some(regex_toggle)))),
            )
            .when(replace, |d| {
                d.child(
                    div()
                        .mt(px(14.))
                        .flex()
                        .flex_col()
                        .child(label(crate::settings::text("替换为")))
                        .child(div().mt(px(6.)).child(input("replace-field", &self.replace_field, None, None))),
                )
            })
            .child(
                div()
                    .mt(px(20.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .when(replace, |d| d.child(replace_all()).child(replace_one()))
                    .child(prev)
                    .child(next),
            );
        let el = Popover::new("find-box")
            .absolute()
            .top(px(8.))
            .right(px(16.)).min_w(px(BOX_W))
            .cursor(CursorStyle::Arrow)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .relative()
                    .h(px(44.))
                    .px(px(pad))
                    .flex()
                    .gap(px(24.))
                    .border_b_1()
                    .border_color(Theme::line_divider())
                    .child(tab("find-tab", crate::settings::text("查找"), !replace, false))
                    .when(!self.read_only, |d| d.child(tab("replace-tab", crate::settings::text("替换"), replace, true)))
                    .child(
                        Button::ghost("find-close")
                            .sized(ButtonSize::Xs)
                            .icon("x")
                            .absolute()
                            .top(px(10.))
                            .right(px(10.))
                            .on_click(cx.listener(|e, _, window, cx| e.close_find(window, cx))),
                    ),
            )
            .child(body);
        Some(el.into_any_element())
    }
}

fn apply_find_selection(
    core: &mut super::core::Core,
    md_preview_hold: &mut Option<BlockId>,
    hit: Option<(BlockId, Range<usize>)>,
) -> bool {
    let Some((id, r)) = hit else { return false };
    *md_preview_hold = None;
    core.block_sel = None;
    core.cell_sel = None;
    core.extra_sels.clear();
    core.sel = Selection { anchor: Pos::new(id, r.start), head: Pos::new(id, r.end) };
    true
}

#[cfg(test)]
mod tests {
    use super::{body_hit_on, compile, expand_all, find_in, find_re_into, first_body_hit, replace_in, MAX_HITS};
    use crate::model::*;

    fn find_re(t: &RichText, re: &regex::Regex, max: usize) -> Vec<std::ops::Range<usize>> {
        let mut out = vec![];
        find_re_into(t, re, max, &mut out);
        out
    }

    fn re(q: &str) -> regex::Regex { compile(q).unwrap().unwrap() }

    #[test]
    fn regex_groups_fill_the_replacement() {
        let t = RichText::plain("2026-11-21 and 1999-01-02");
        let r = re(r"(\d{4})-(?P<m>\d\d)-(\d\d)");
        let hits = find_re(&t, &r, MAX_HITS);
        assert_eq!(hits, vec![0..10, 15..25]);
        assert_eq!(expand_all(&t.text, &r, &hits, "$3/${m}/$1 $$"), vec!["21/11/2026 $", "02/01/1999 $"]);
        assert_eq!(expand_all(&t.text, &r, &hits[1..], "${m}"), vec!["01"]);
        assert_eq!(find_re(&RichText::plain("Ab ab"), &re("ab"), 9), vec![0..2, 3..5]);
        assert_eq!(find_re(&RichText::plain("Ab ab"), &re("(?-i)ab"), 9), vec![3..5]);
    }

    #[test]
    fn bad_and_empty_patterns() {
        assert!(compile("(").is_err());
        assert!(compile("[a-").is_err());
        assert!(compile("").unwrap().is_none());
        let t = RichText::plain("baaa\nb");
        assert!(find_re(&t, &re("^"), MAX_HITS).is_empty());
        assert!(find_re(&t, &re("$"), MAX_HITS).is_empty());
        assert_eq!(find_re(&t, &re("a*"), MAX_HITS), vec![1..4]);
        assert_eq!(find_re(&t, &re("^b"), MAX_HITS), vec![0..1, 5..6]);
        assert_eq!(find_re(&RichText::plain("x".repeat(50)), &re("x"), 7).len(), 7);
    }

    #[test]
    fn regex_skips_inline_objects_and_keeps_styles() {
        let mut t = RichText::default();
        let bold = Marks { bold: true, ..Default::default() };
        t.push("foo", bold.clone());
        t.push("bar ", Marks::default());
        t.push("\u{fffc}", Marks { inline: Some(Inline { kind: InlineKind::Other { tag: "x".into() }, xml: "<x/>".into() }), ..Default::default() });
        t.push("baz", Marks::default());
        let r = re(r"(fo+)(bar)|.\w+");
        let hits = find_re(&t, &r, MAX_HITS);
        assert_eq!(hits, vec![0..6], "a hit over the inline object is dropped");
        let with = expand_all(&t.text, &r, &hits, "$2$1");
        replace_in(&mut t, hits[0].clone(), &with[0], false);
        assert!(t.text.starts_with("barfoo "));
        assert_eq!(t.slice(0..6).runs.len(), 1);
        assert!(t.slice(0..6).runs[0].marks.bold);
        assert!(!t.slice(6..7).runs[0].marks.bold);
        replace_in(&mut t, 0..3, "x", true);
        assert!(!t.slice(0..1).runs[0].marks.bold);
    }

    #[test]
    fn find_ignores_case_and_inline_objects() {
        let mut t = RichText::plain("Hello hello ");
        t.push("\u{fffc}", Marks { inline: Some(Inline { kind: InlineKind::Other { tag: "x".into() }, xml: "<x/>".into() }), ..Default::default() });
        t.push("中文中文", Marks::default());
        assert_eq!(find_in(&t, "HELLO"), vec![0..5, 6..11]);
        assert_eq!(find_in(&t, "中文"), vec![15..21, 21..27]);
        assert!(find_in(&t, "\u{fffc}").is_empty());
        assert_eq!(find_in(&RichText::plain("aaa"), "aa"), vec![0..2]);
    }

    #[test]
    fn body_hit_skips_the_title_and_folded_lines() {
        let doc = crate::docxml::parse("<title>Apple notes</title>\n<h2 folded=\"true\">Fold</h2>\n<p>hidden APPLE</p>\n<h2>Open</h2>\n<p>a <b>red</b> Apple, an apple</p>\n").unwrap();
        let core = crate::editor::core::Core::new(doc);
        let (id, r) = first_body_hit(&core, "apple").unwrap();
        assert_eq!(&core.text_of(id).unwrap().text[r], "Apple");
        assert_eq!(core.text_of(id).unwrap().text, "a red Apple, an apple");
        assert!(first_body_hit(&core, "notes").is_none());
        assert!(first_body_hit(&core, "hidden").is_none());
        assert!(first_body_hit(&core, "").is_none());
    }

    #[test]
    fn body_hit_on_finds_the_line() {
        let doc = crate::docxml::parse("<title>T</title>\n<p>one apple</p>\n<p>an apple, apple pie</p>\n<p>apple</p>\n<p>an apple, apple pie</p>\n<pre lang=\"plaintext\"><code>x\napple\ny</code></pre>\n").unwrap();
        let core = crate::editor::core::Core::new(doc);
        let at = |line: &str, nth: usize| body_hit_on(&core, "apple", line, nth).map(|(id, r)| (core.text_of(id).unwrap().text.clone(), r.start));
        assert_eq!(at("an apple, apple pie", 1), Some(("an apple, apple pie".into(), 10)));
        assert_eq!(at("an apple, apple pie", 2), Some(("an apple, apple pie".into(), 3)));
        assert_eq!(at("apple", 0), Some(("apple".into(), 0)));
        assert_eq!(at("apple", 1), Some(("x\napple\ny".into(), 2)));
        assert_eq!(at("gone", 0), Some(("one apple".into(), 4)));
    }

    #[test]
    fn incremental_find_narrowing_and_single_block_edits_match_full_scan() {
        let doc = crate::docxml::parse(
            "<title>Product text</title>\n<p>first text block here</p>\n<p>no match here</p>\n<p>another TEXT block and text</p>\n<p>产品知识库 文档编辑器</p>\n",
        )
        .unwrap();
        let mut core = crate::editor::core::Core::new(doc);
        let b0 = core.doc.blocks[0].id;
        let b1 = core.doc.blocks[1].id;
        let b2 = core.doc.blocks[2].id;
        let b3 = core.doc.blocks[3].id;

        let full = |c: &crate::editor::core::Core, q: &str, regex: bool| {
            let mut fresh = super::Find::new(false, regex);
            fresh.refresh_core(c, q, true);
            (fresh.matches, fresh.current, fresh.capped)
        };

        let mut f = super::Find::new(false, false);
        for q in ["t", "te", "tex", "text", "text b", "text block", "text", ""] {
            f.refresh_core(&core, q, true);
            assert_eq!((f.matches.clone(), f.current, f.capped), full(&core, q, false), "query={q}");
            for id in [crate::editor::core::TITLE, b0, b1, b2, b3] {
                let linear: Vec<_> = f
                    .matches
                    .iter()
                    .enumerate()
                    .filter(|(_, (b, _))| *b == id)
                    .map(|(i, (_, r))| (r.clone(), f.current == Some(i)))
                    .collect();
                assert_eq!(f.hits_of(id), linear);
            }
        }
        for q in ["产", "产品", "产品知识库", "不存在"] {
            f.refresh_core(&core, q, true);
            assert_eq!((f.matches.clone(), f.current, f.capped), full(&core, q, false), "cjk={q}");
        }

        f.refresh_core(&core, "text", true);
        let prev_cur = f.current;
        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(b1, 0));
        core.insert_text("xyz ");
        f.refresh_core(&core, "text", false);
        assert_eq!((f.matches.clone(), f.capped), { let (m, _, c) = full(&core, "text", false); (m, c) });
        assert_eq!(f.current, prev_cur);
        core.insert_text("text ");
        f.refresh_core(&core, "text", false);
        assert_eq!((f.matches.clone(), f.capped), { let (m, _, c) = full(&core, "text", false); (m, c) });
        assert_eq!(f.hits_of(b1).len(), 1);
        assert_eq!(f.hits_of(b2).len(), 2);
        f.refresh_core(&core, "text", true);
        assert_eq!((f.matches.clone(), f.current, f.capped), full(&core, "text", false));
        for _ in 0..5 {
            core.backspace();
        }
        f.refresh_core(&core, "text", false);
        assert_eq!((f.matches.clone(), f.capped), { let (m, _, c) = full(&core, "text", false); (m, c) });
        assert!(f.hits_of(b1).is_empty());
        assert_eq!(f.hits_of(b2).len(), 2);

        let big_p = format!("<p>{}</p>\n", "a ".repeat(MAX_HITS + 50));
        let doc_cap = crate::docxml::parse(&format!("<title>T</title>\n{big_p}<p>ab_tail</p>\n")).unwrap();
        let core_cap = crate::editor::core::Core::new(doc_cap);
        let mut fc = super::Find::new(false, false);
        fc.refresh_core(&core_cap, "a", true);
        assert!(fc.capped);
        assert_eq!(fc.matches.len(), MAX_HITS);
        fc.refresh_core(&core_cap, "ab", true);
        assert!(!fc.capped);
        assert_eq!(fc.matches.len(), 1);
    }

    #[test]
    fn find_refresh_core_differential_property() {
        let doc = crate::docxml::parse(
            "<title>Alpha title</title>\n<p>alpha beta alpha</p>\n<h2 folded=\"true\">Folded</h2>\n<p>hidden alpha</p>\n<h2>Open</h2>\n<p>产品 alpha 知识库</p>\n<p>gamma delta ALPHA</p>\n<p>line four text</p>\n",
        )
        .unwrap();
        let mut core = crate::editor::core::Core::new(doc);
        let mut inc = super::Find::new(false, false);
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let queries = ["alpha", "ALPHA", "产品", "a\\w+", "(", "", "beta", "gamma", "a"];
        let snippets = [" alpha ", "beta", " 产品 ", "xyz", "ALPHA"];
        let mut query = queries[0];

        for step in 0..220usize {
            let op = (next() % 10) as usize;
            let visible: Vec<BlockId> = {
                let mut v = vec![];
                core.for_each_visible_text_block(|_, id, _| {
                    v.push(id);
                    true
                });
                v
            };
            match op {
                0..=3 => {
                    let bid = visible[(next() as usize) % visible.len()];
                    let len = core.text_of(bid).map_or(0, |t| t.len());
                    let pos = if len == 0 { 0 } else { core.text_of(bid).unwrap().text.floor_char_boundary((next() as usize) % (len + 1)) };
                    core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(bid, pos));
                    core.insert_text(snippets[(next() as usize) % snippets.len()]);
                }
                4 => {
                    let bid = visible[(next() as usize) % visible.len()];
                    let len = core.text_of(bid).map_or(0, |t| t.len());
                    if len > 0 {
                        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(bid, len));
                        core.backspace();
                    }
                }
                5 => {
                    for _ in 0..2 {
                        let bid = visible[(next() as usize) % visible.len()];
                        let len = core.text_of(bid).map_or(0, |t| t.len());
                        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(bid, len));
                        core.insert_text(" a");
                    }
                }
                6 => {
                    query = queries[(next() as usize) % queries.len()];
                }
                7 => {
                    inc.regex = !inc.regex;
                }
                8 => {
                    let body: Vec<BlockId> = visible.iter().copied().filter(|&id| id != crate::editor::core::TITLE).collect();
                    if let Some(&bid) = body.get((next() as usize) % body.len().max(1)) {
                        let len = core.text_of(bid).map_or(0, |t| t.len());
                        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(bid, len));
                        if core.doc.blocks.len() < 16 {
                            core.enter();
                        } else if len > 0 {
                            core.backspace();
                        }
                    }
                }
                _ => {
                    if let Some(h) = core.doc.blocks.iter().find(|b| matches!(b.kind, BlockKind::Heading { .. })).map(|b| b.id) {
                        core.toggle_fold(h);
                    }
                }
            }
            let from_caret = step % 2 == 0;
            inc.refresh_core(&core, query, from_caret);
            inc.check_invariants();

            let mut fresh = super::Find::new(false, inc.regex);
            fresh.refresh_core(&core, query, from_caret);
            fresh.check_invariants();

            assert_eq!(inc.invalid, fresh.invalid, "step={step} q={query}");
            assert_eq!(inc.capped, fresh.capped, "step={step} q={query}");
            assert_eq!(inc.matches, fresh.matches, "step={step} q={query}");
            if from_caret {
                assert_eq!(inc.current, fresh.current, "step={step} q={query}");
            }
            core.for_each_visible_text_block(|_, id, _| {
                let got: Vec<_> = inc.hits_of(id).into_iter().map(|(r, _)| r).collect();
                let exp: Vec<_> = fresh.hits_of(id).into_iter().map(|(r, _)| r).collect();
                assert_eq!(got, exp, "step={step} block={id:?} q={query}");
                true
            });
        }

        let near = format!("<p>{}</p>\n", "a ".repeat(MAX_HITS - 1));
        let doc_cap = crate::docxml::parse(&format!("<title>T</title>\n{near}<p>tail</p>\n")).unwrap();
        let mut core_cap = crate::editor::core::Core::new(doc_cap);
        let tail_id = core_cap.doc.blocks[1].id;
        let mut fc = super::Find::new(false, false);
        fc.refresh_core(&core_cap, "a", true);
        fc.check_invariants();
        assert!(!fc.capped);
        assert_eq!(fc.matches.len(), MAX_HITS);

        core_cap.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(tail_id, 0));
        core_cap.insert_text("a a ");
        fc.refresh_core(&core_cap, "a", false);
        fc.check_invariants();
        let mut fresh = super::Find::new(false, false);
        fresh.refresh_core(&core_cap, "a", false);
        assert_eq!(fc.capped, fresh.capped);
        assert_eq!(fc.matches, fresh.matches);
        assert!(fc.capped);

        for _ in 0..4 {
            core_cap.backspace();
        }
        fc.refresh_core(&core_cap, "a", false);
        fc.check_invariants();
        fresh.refresh_core(&core_cap, "a", false);
        assert_eq!(fc.capped, fresh.capped);
        assert_eq!(fc.matches, fresh.matches);
        assert!(!fc.capped);
    }

    #[test]
    fn close_find_selection_clears_md_preview_hold_and_cell_sel_only_on_match() {
        let doc = crate::docxml::parse("<title>T</title>\n<pre lang=\"markdown\"><code># Heading\n\nneedle</code></pre>\n").unwrap();
        let mut core = crate::editor::core::Core::new(doc);
        let md_id = core.doc.blocks[0].id;
        let mut hold = Some(md_id);

        assert!(!super::apply_find_selection(&mut core, &mut hold, None));
        assert_eq!(hold, Some(md_id));

        core.select_block(md_id);
        core.cell_sel = Some(crate::editor::table::CellSel {
            table: md_id,
            anchor: (0, 0),
            head: (0, 0),
            kind: crate::editor::table::CellSelKind::Range,
        });
        assert!(super::apply_find_selection(&mut core, &mut hold, Some((md_id, 11..17))));
        assert_eq!(hold, None);
        assert!(core.block_sel.is_none());
        assert!(core.cell_sel.is_none());
        assert_eq!(core.sel.anchor, crate::editor::core::Pos::new(md_id, 11));
        assert_eq!(core.sel.head, crate::editor::core::Pos::new(md_id, 17));
    }
}
