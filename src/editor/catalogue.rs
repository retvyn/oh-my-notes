use super::core::{SectionPlace, TITLE};
use super::render::{TOP, flattens, visible_with_gaps};
use super::view::{Editor, EditorEvent};
use crate::model::*;
use crate::editor_theme::{self as theme, Theme};
use crate::editor_ui::{TipExt, TipSide, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use crate::design::Pointer;

const PAD: f32 = 66.;
const GAP: f32 = PAD;
const UNFOLD: f32 = 236.5;
const CAT_MIN: f32 = 88.;
const CAT_STEP: f32 = 20.;
const EDITOR_MIN: f32 = 520.;
const RESPONSE_MAX: f32 = 265.;
const CAT_TOP: f32 = 54.;
const PIN_H: f32 = 40.;
const ROW_H: f32 = 30.;
const INDENT: f32 = 14.;
const ACTIVE_LINE: f32 = 90.;
const FLOAT_X: f32 = 8.;
const BAR_LANE: f32 = 12.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CatMode {
    #[default]
    None,
    Pinned(f32),
    Unpinned,
    Forced,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageLayout {
    pub ml: f32,
    pub mr: f32,
    pub content: f32,
    pub cat: CatMode,
    pub right: bool,
    pub column: f32,
}

pub fn bleed(l: &PageLayout, column: f32) -> (f32, f32) {
    let outline = match l.cat { CatMode::Pinned(u) => u.min(RESPONSE_MAX), _ => 0. };
    let (left, right) = if l.right { (0., outline) } else { (outline, 0.) };
    ((l.ml - PAD - left).max(0.), (l.mr - column - PAD - right).max(0.))
}

pub fn page_layout(o: f32, max: Option<f32>, cat: Option<f32>, pinned: bool, right: bool) -> PageLayout {
    let centered = |cat| {
        let m = max.map_or(PAD, |w| ((o - w) / 2.).max(PAD));
        PageLayout { ml: m, mr: m, content: o - 2. * m, cat, right, column: 0. }
    };
    let Some(w) = cat else { return centered(CatMode::None) };
    if !pinned {
        return centered(CatMode::Unpinned);
    }
    match max {
        None if o - w - GAP - PAD >= EDITOR_MIN => {
            let (ml, mr) = if right { (PAD, w + GAP) } else { (w + GAP, PAD) };
            PageLayout { ml, mr, content: o - w - GAP - PAD, cat: CatMode::Pinned(w), right, column: 0. }
        }
        Some(max) if o - (w + GAP - PAD) - 2. * PAD >= max.min(EDITOR_MIN) => {
            let start = w + GAP - PAD;
            let room = o - start;
            let content = max.min(room - 2. * PAD);
            let near = start + (room - content) / 2.;
            let (ml, mr) = if right { (o - near - content, near) } else { (near, o - near - content) };
            PageLayout { ml, mr, content, cat: CatMode::Pinned(w), right, column: 0. }
        }
        _ => centered(CatMode::Forced),
    }
}

pub(crate) fn resolve_cat_layout(o: f32, max: Option<f32>, cat: Option<f32>, pinned: bool, float: bool, right: bool) -> (PageLayout, bool) {
    let mut layout = page_layout(o, max, cat, pinned, right);
    match layout.cat {
        CatMode::None | CatMode::Pinned(_) => (layout, false),
        CatMode::Forced => {
            if !float {
                layout.cat = CatMode::Unpinned;
            }
            (layout, float)
        }
        CatMode::Unpinned => {
            if float && page_layout(o, max, cat, true, right).cat == CatMode::Forced {
                layout.cat = CatMode::Forced;
                (layout, true)
            } else {
                (layout, false)
            }
        }
    }
}

pub(crate) fn outline_toggle_transition(mode: CatMode, would_float: bool, pinned: bool) -> (bool, bool, Option<bool>) {
    match mode {
        CatMode::Forced => (pinned, false, None),
        CatMode::Pinned(_) => (false, false, Some(false)),
        CatMode::Unpinned if would_float => (pinned, true, None),
        CatMode::Unpinned => (true, false, Some(true)),
        CatMode::None => (!pinned, false, Some(!pinned)),
    }
}

pub(crate) fn can_toggle_outline(board_or_table: bool, embedded: bool, focus_mode: bool, hide_outline: bool) -> bool {
    !board_or_table && !embedded && !focus_mode && !hide_outline
}

pub(super) fn outline_contains_pointer(outline: Option<Bounds<Pixels>>, p: Point<Pixels>) -> bool {
    outline.is_some_and(|r| r.dilate(px(4.)).contains(&p))
}

pub(super) fn handle_occludes_outline(handle: Bounds<Pixels>, outline: Option<Bounds<Pixels>>) -> bool {
    outline.is_some_and(|r| r.dilate(px(2.)).intersects(&handle))
}

#[cfg(test)]
fn cat_width(w: f32) -> f32 {
    ((w / CAT_STEP).ceil() * CAT_STEP).clamp(CAT_MIN, UNFOLD)
}

#[derive(Clone, Debug)]
pub struct CatEntry {
    pub id: BlockId,
    pub text: SharedString,
    pub rich: Option<RichText>,
    pub w: (f32, f32),
    pub level: usize,
    pub h1: bool,
    pub item: usize,
}

fn label(text: &RichText) -> (String, Option<RichText>) {
    let (mut plain, mut rich, mut math) = (String::new(), RichText::default(), false);
    for (range, marks) in text.spans() {
        let Some(obj) = marks.inline.as_ref() else {
            let s = text.text[range].replace('\n', " ");
            plain.push_str(&s);
            rich.push(&s, Marks::default());
            continue;
        };
        if let Some(src) = obj.equation() {
            math = true;
            plain.push_str(&format!("${src}$"));
            rich.push(&text.text[range], Marks { inline: Some(obj.clone()), ..Marks::default() });
            continue;
        }
        let words = match &obj.kind {
            InlineKind::File(f) => f.name.clone(),
            InlineKind::Button(b) => b.text.clone(),
            InlineKind::Reminder(r) => r.label(" "),
            InlineKind::DocLink(l) => l.title.clone(),
            InlineKind::Footnote(id) => format!("[^{id}]"),
            InlineKind::Equation(_) | InlineKind::Other { .. } => crate::docxml::raw_summary(&obj.xml).0.replace('\n', " "),
        };
        plain.push_str(&words);
        rich.push(&words, Marks::default());
    }
    (plain, math.then_some(rich))
}

pub fn entries(doc: &Document) -> Vec<CatEntry> {
    fn walk<'a>(list: &'a [Block], item: &mut usize, shown: bool, raw: &mut Vec<(BlockId, &'a RichText, u8, usize)>) {
        if list.is_empty() {
            return;
        }
        let mut visible = vec![false; list.len()];
        if shown {
            visible_with_gaps(list, TOP).into_iter().for_each(|(i, _)| visible[i] = true);
        }
        for (i, b) in list.iter().enumerate() {
            let row = visible[i];
            if row {
                *item += 1;
            }
            if let BlockKind::Heading { level, .. } = b.kind {
                raw.push((b.id, &b.text, level, *item));
            }
            match b.kind {
                BlockKind::Table(_) | BlockKind::Callout { .. } => {}
                _ => walk(&b.children, item, row && flattens(b), raw),
            }
        }
    }
    let mut raw = vec![];
    walk(&doc.blocks, &mut 0, true, &mut raw);
    if raw.is_empty() {
        return vec![];
    }
    let orders = super::core::heading_orders(&doc.blocks);
    let mut levels: Vec<u8> = raw.iter().map(|r| r.2).collect();
    levels.sort();
    levels.dedup();
    let lead = |s: Option<String>, (text, rich): (String, Option<RichText>)| match s {
        Some(s) => (format!("{s} {text}"), rich.map(|r| { let mut t = RichText::plain(format!("{s} ")); t.append(&r); t })),
        None => (text, rich),
    };
    let (text, rich) = match label(&doc.title) {
        (t, None) => (crate::settings::display_title(&t), None),
        l => l,
    };
    let (text, rich) = lead(doc.icon.clone(), (text, rich));
    let mut out = vec![CatEntry { id: TITLE, text: text.into(), rich, w: (0., 0.), level: 1, h1: false, item: 0 }];
    out.extend(raw.into_iter().map(|(id, text, l, item)| {
        let (text, rich) = lead(orders.get(&id).map(|o| o.to_string()), label(text));
        CatEntry { id, text: text.into(), rich, w: (0., 0.), level: levels.iter().position(|x| *x == l).unwrap_or(0) + 1, h1: l == 1, item }
    }));
    out
}

#[derive(Clone)]
pub struct CatDrag {
    id: BlockId,
    from: Point<Pixels>,
    started: bool,
    drop: Option<(BlockId, SectionPlace)>,
}

thread_local! {
    static PANE: Cell<Size<Pixels>> = const { Cell::new(size(px(1012.), px(736.))) };
    static RICH_W: RefCell<HashMap<(SharedString, bool, &'static str, u32, u32), (f32, f32)>> = RefCell::default();
    static RICH_CUT: RefCell<HashMap<(SharedString, bool, u32, &'static str, u32, u32), usize>> = RefCell::default();
}

fn rich_label(id: BlockId, text: &RichText, color: Hsla, strong: bool) -> super::text::RichTextElement {
    let mut spec = super::text::TextSpec::body();
    let u = crate::theme::ui_font();
    spec.size = if id == TITLE { u + 1. } else { u };
    spec.line_height = (u * 1.46).round().max(ROW_H - 8.);
    spec.wrap = false;
    spec.doc_font = false;
    spec.caption_math = true;
    spec.color = color;
    spec.weight = if strong { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
    super::text::RichTextElement {
        id,
        text: text.clone(),
        spec,
        align: Align::Left,
        placeholder: None,
        placeholder_color: None,
        placeholder_dx: 0.,
        selection: None,
        caret: None,
        caret_row_end: false,
        marked: None,
        cache: Default::default(),
        show_caret: false,
        block_caret: false,
        line_select: false,
        highlight: None,
        found: vec![],
        spelling: vec![],
        comments: vec![],
        eq_counter: 0,
        button_edit: None,
        scroll: None,
        fit_content: true,
        inert: true,
        glide: None,
    }
}

fn rich_widths(entries: &[CatEntry], window: &mut Window, cx: &mut App) -> Vec<(f32, f32)> {
    let fonts = (theme::ui_family(), crate::editor_theme::body_size().to_bits(), crate::theme::ui_font().to_bits());
    RICH_W.with_borrow_mut(|known| {
        if known.len() > 512 {
            known.clear();
        }
        entries.iter().filter_map(|e| {
            let rich = e.rich.as_ref()?;
            Some(*known.entry((e.text.clone(), e.id == TITLE, fonts.0, fonts.1, fonts.2)).or_insert_with(|| {
                let mut w = |strong| {
                    let mut el = rich_label(e.id, rich, Theme::text(), strong).into_any_element();
                    f32::from(el.layout_as_root(size(AvailableSpace::MaxContent, AvailableSpace::MaxContent), window, cx).width)
                };
                (w(false), w(true))
            }))
        }).collect()
    })
}

fn rich_cut(e: &CatEntry, rich: &RichText, strong: bool, avail: f32, window: &mut Window, cx: &mut App) -> RichText {
    let fonts = (theme::ui_family(), crate::editor_theme::body_size().to_bits(), crate::theme::ui_font().to_bits());
    let key = (e.text.clone(), strong, avail.to_bits(), fonts.0, fonts.1, fonts.2);
    let end = RICH_CUT.with_borrow(|known| known.get(&key).copied()).unwrap_or_else(|| {
        let with_dots = |end: usize| { let mut r = rich.slice(0..end); r.push("…", Marks::default()); r };
        let mut w = |end: usize| {
            let mut el = rich_label(e.id, &with_dots(end), Theme::text(), strong).into_any_element();
            f32::from(el.layout_as_root(size(AvailableSpace::MaxContent, AvailableSpace::MaxContent), window, cx).width)
        };
        let ends: Vec<usize> = rich.text.char_indices().map(|(i, _)| i).skip(1).collect();
        let (mut lo, mut hi) = (0, ends.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if w(ends[mid - 1]) <= avail { lo = mid } else { hi = mid - 1 }
        }
        let end = if lo == 0 { 0 } else { ends[lo - 1] };
        RICH_CUT.with_borrow_mut(|known| { if known.len() > 512 { known.clear() } known.insert(key, end); });
        end
    });
    let mut r = rich.slice(0..end);
    r.push("…", Marks::default());
    r
}

impl Editor {
    pub(super) fn column_max(&self) -> Option<f32> {
        match self.page_width.unwrap_or_else(crate::settings::page_width) {
            crate::store::PageWidth::Standard => Some(crate::editor_theme::style().num("page.width")),
            w => w.max(),
        }
    }

    pub(super) fn pane_size(&self) -> Size<Pixels> {
        let v = self.list.viewport_bounds().size;
        if v.width > px(0.) {
            PANE.with(|p| p.set(v));
            v
        } else {
            PANE.with(|p| p.get())
        }
    }

    pub(super) fn content_width(&self) -> f32 {
        self.layout.content
    }

    pub(super) fn bleed(&self) -> (f32, f32) {
        bleed(&self.layout, self.layout.column)
    }

    pub(super) fn settle_catalogue_items(&mut self, span: fdl_core::editor::perf_trail::SpliceSpan) {
        if self.cat_entries.len() <= 1 {
            return;
        }
        let mut pairs: Vec<(BlockId, usize)> = self.cat_entries.iter().skip(1).map(|e| (e.id, e.item)).collect();
        if fdl_core::editor::perf_trail::settle_outline_items(&mut pairs, &self.core.doc.blocks, &self.items, span) {
            let entries = Rc::make_mut(&mut self.cat_entries);
            for (e, (_, item)) in entries.iter_mut().skip(1).zip(pairs) {
                e.item = item;
            }
        } else {
            let list = entries(&self.core.doc);
            self.cat_has_rich = list.iter().any(|e| e.rich.is_some());
            self.cat_entries = Rc::new(list);
            self.cat_width.0 = None;
            self.cat_doc_gen = Some(self.core.generation);
        }
    }

    pub(super) fn sync_catalogue_items_from_map(&mut self) {
        if self.cat_entries.len() <= 1 {
            return;
        }
        let mut resolved = Vec::with_capacity(self.cat_entries.len() - 1);
        let mut all_found = true;
        for e in self.cat_entries.iter().skip(1) {
            if let Some(&ix) = self.item_by_block.get(&e.id) {
                resolved.push(ix);
            } else {
                all_found = false;
                break;
            }
        }
        if all_found {
            if self.cat_entries.iter().skip(1).zip(&resolved).any(|(e, &ix)| e.item != ix) {
                let entries = Rc::make_mut(&mut self.cat_entries);
                for (e, ix) in entries.iter_mut().skip(1).zip(resolved) {
                    e.item = ix;
                }
            }
        } else {
            let list = entries(&self.core.doc);
            self.cat_has_rich = list.iter().any(|e| e.rich.is_some());
            self.cat_entries = Rc::new(list);
            self.cat_width.0 = None;
            self.cat_doc_gen = Some(self.core.generation);
        }
    }

    pub(super) fn update_catalogue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.embedded {
            let o = f32::from(self.pane_size().width).max(160.);
            let pad = 16f32.min((o - 120.).max(0.) / 2.);
            self.layout = PageLayout { ml: pad, mr: pad, content: (o - 2. * pad).max(120.), cat: CatMode::None, right: false, column: 0. };
            return;
        }
        let lang = crate::settings::lang();
        let cat_key = (self.core.struct_gen, self.core.toc_gen, lang);
        let unchanged_outline = self.cat_generation.is_some_and(|(_, _, prev_lang)| prev_lang == lang)
            && self.cat_icon == self.core.doc.icon
            && self.cat_doc_gen.is_some_and(|g| {
                self.core.changes_since(g).is_some_and(|ch| !ch.headings && !ch.ids.contains(&TITLE))
            });
        if self.cat_generation != Some(cat_key) || self.cat_icon != self.core.doc.icon {
            self.cat_generation = Some(cat_key);
            self.cat_icon = self.core.doc.icon.clone();
            self.cat_doc_gen = Some(self.core.generation);
            if !unchanged_outline {
                let list = entries(&self.core.doc);
                self.cat_has_rich = list.iter().any(|e| e.rich.is_some());
                self.cat_entries = Rc::new(list);
                self.cat_width.0 = None;
            }
        } else if self.cat_doc_gen.is_some() {
            self.cat_doc_gen = Some(self.core.generation);
        }
        if self.cat_has_rich {
            let ws = rich_widths(&self.cat_entries, window, cx);
            if self.cat_entries.iter().filter(|e| e.rich.is_some()).zip(&ws).any(|(e, w)| e.w != *w) {
                let entries = Rc::make_mut(&mut self.cat_entries);
                entries.iter_mut().filter(|e| e.rich.is_some()).zip(ws).for_each(|(e, w)| e.w = w);
                self.cat_width.0 = None;
            }
        }
        let family = theme::ui_family();
        let font_bits = crate::theme::ui_font().to_bits();
        let key = (self.core.struct_gen, self.core.toc_gen, family, font_bits);
        if unchanged_outline
            && let Some((_, _, prev_family, prev_font)) = self.cat_width.0
            && prev_family == family
            && prev_font == font_bits
        {
            self.cat_width.0 = Some(key);
        } else if self.cat_width.0 != Some(key) {
            self.cat_width = (Some(key), self.measure_catalogue(window));
        }
        let column = if self.comment_column() { super::comments::COLUMN } else { 0. };
        let o = f32::from(self.pane_size().width) - column;
        let p = crate::settings::prefs();
        let shown = !p.hide_outline && !self.focus_mode && !self.cat_entries.is_empty();
        let (layout, next_float) = resolve_cat_layout(o, self.column_max(), shown.then_some(self.cat_width.1), self.cat_pinned, self.cat_float, p.outline_right && column == 0.);
        self.cat_float = next_float;
        self.layout = layout;
        self.layout.mr += column;
        self.layout.column = column;
    }

    fn measure_catalogue(&mut self, window: &mut Window) -> f32 {
        let mut style = window.text_style();
        let family = theme::ui_family();
        style.font_family = family.into();
        style.font_weight = FontWeight::SEMIBOLD;
        let u = crate::theme::ui_font();
        let rows: Vec<fdl_core::markdown_split::OutlineRow<'_>> = self.cat_entries.iter().map(|e| {
            fdl_core::markdown_split::OutlineRow {
                id: e.id,
                text: e.text.as_ref(),
                level: e.level.min(u8::MAX as usize) as u8,
                font_size: if e.id == TITLE { u + 1. } else { u },
                premeasured: e.rich.is_some().then_some(e.w.1),
            }
        }).collect();
        self.cat_text_w
            .measure_widest(family, &rows, INDENT, 33., 0., UNFOLD, CAT_STEP, |text, size| {
                let runs = crate::editor_ui::ui_runs(text, &TextStyle { font_size: px(size).into(), ..style.clone() }, &[], style.color);
                f32::from(window.text_system().shape_line(SharedString::from(text.to_string()), px(size), &runs, None).width)
            })
            .max(CAT_MIN)
    }

    pub(super) fn update_active(&mut self) -> bool {
        let before = self.cat_active;
        self.spy();
        self.cat_active != before
    }

    fn spy(&mut self) {
        let top = self.list.logical_scroll_top();
        let scroll = (top.item_ix, f32::from(top.offset_in_item).to_bits());
        let head = self.core.sel.head.block;
        let entries = self.cat_entries.clone();
        if entries.is_empty() {
            self.cat_active = None;
            return;
        }
        let scrolled = self.cat_seen.0 != scroll;
        let moved = self.cat_seen.1 != head;
        self.cat_seen = (scroll, head);
        if let Some(id) = self.cat_jump
            && entries.iter().any(|e| e.id == id)
            && !moved
        {
            if self.reveal.is_none() {
                self.cat_jump = None;
            }
            return;
        }
        self.cat_jump = None;
        if moved && !scrolled {
            let at = self.item_of_block(head);
            self.cat_active = entries.iter().rev().find(|e| e.item <= at).map(|e| e.id);
        } else if scrolled || self.cat_active.is_none_or(|id| !entries.iter().any(|e| e.id == id)) {
            let view = self.list.viewport_bounds();
            let bounds = self.block_bounds.borrow();
            self.cat_active = entries
                .iter()
                .rev()
                .find(|e| {
                    e.id == TITLE
                        || e.item < top.item_ix
                        || bounds.get(&e.id).is_some_and(|b| b.top() - view.top() <= px(ACTIVE_LINE))
                })
                .map(|e| e.id);
        }
    }

    fn item_of_block(&self, id: BlockId) -> usize {
        self.item_of(id).unwrap_or(0)
    }

    pub fn outline_toggleable(&self) -> bool {
        can_toggle_outline(
            self.board_file || self.table_file || self.board_open() || self.table_open(),
            self.embedded,
            self.focus_mode,
            crate::settings::prefs().hide_outline,
        )
    }

    fn outline_would_float(&self) -> bool {
        if self.cat_entries.is_empty() {
            return false;
        }
        let column = if self.comment_column() { super::comments::COLUMN } else { 0. };
        let o = f32::from(self.pane_size().width) - column;
        let p = crate::settings::prefs();
        page_layout(o, self.column_max(), Some(self.cat_width.1.max(CAT_MIN)), true, p.outline_right && column == 0.).cat == CatMode::Forced
    }

    pub fn toggle_outline_state(&mut self, cx: &mut Context<Self>) -> Option<bool> {
        if !self.outline_toggleable() {
            return None;
        }
        let would_float = self.layout.cat == CatMode::Unpinned && self.outline_would_float();
        let (next_pinned, next_float, persist) = outline_toggle_transition(self.layout.cat, would_float, self.cat_pinned);
        self.cat_pinned = next_pinned;
        self.cat_float = next_float;
        self.hover = None;
        cx.notify();
        persist
    }

    pub(super) fn toggle_outline(&mut self, cx: &mut Context<Self>) {
        if let Some(pinned) = self.toggle_outline_state(cx) {
            cx.emit(EditorEvent::Catalogue(pinned));
        }
    }

    fn jump_to_heading(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.restore_top = None;
        self.cat_active = Some(id);
        self.cat_jump = Some(id);
        if id == TITLE {
            self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
        } else {
            self.core.unfold_to(id);
            if self.core.dirty {
                self.core.dirty = false;
                cx.emit(super::view::EditorEvent::Changed);
            }
            self.reveal = Some((super::render::Reveal::Block(id), 0));
        }
        cx.notify();
    }

    pub(super) fn go_to_heading(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.jump_to_heading(id, cx);
        self.core.clear_extra_cursors();
        self.core.sel = super::core::Selection::caret(super::core::Pos::new(id, 0));
    }

    pub(super) fn render_catalogue(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.embedded {
            self.cat_rect.set(None);
            self.cat_pin_rect.set(None);
            return None;
        }
        let mode = self.layout.cat;
        self.cat_rect.set(None);
        self.cat_pin_rect.set(None);
        if mode == CatMode::None {
            return None;
        }
        let top = CAT_TOP + self.core.doc.cover.as_ref().map_or(0., |_| {
            let at = self.list.logical_scroll_top();
            if at.item_ix == 0 { (super::cover::cover_height(window) - f32::from(at.offset_in_item)).max(0.) } else { 0. }
        });
        let overlapped = mode == CatMode::Unpinned
            && self.handle_block().is_some_and(|hb| {
                let pr = unpinned_button_bounds(self.content_origin.get(), self.pane_size(), top, self.layout.right);
                self.handle_rect(hb, self.is_empty_line(hb)).is_some_and(|hr| hr.intersects(&pr))
            });
        let floating = mode == CatMode::Forced;
        let expanded = matches!(mode, CatMode::Pinned(_) | CatMode::Forced);
        let right = self.layout.right;
        let pin_x = px(if floating { 14. - FLOAT_X } else { 14. });
        let pin = crate::design::Button::ghost(SharedString::from(format!("cat-pin-{expanded}")))
            .sized(crate::design::ButtonSize::Xs)
            .absolute()
            .map(|b| if right { b.right(pin_x) } else { b.left(pin_x) })
            .top(px(10.))
            .when(overlapped, |b| b.opacity(0.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(mode == CatMode::Unpinned, |b| b.on_mouse_move(cx.listener(|ed, _, _, cx| {
                if ed.hover.take().is_some() { cx.notify(); }
            })))
            .child(icon(if expanded { "catalogue-collapse" } else { "catalogue-list" }, 16., crate::design::color::muted_foreground()))
            .tip_label(if expanded { crate::settings::text("收起目录") } else { crate::settings::text("展开目录") }.into(), TipSide::Above)
            .on_click(cx.listener(move |ed, _, _, cx| ed.toggle_outline(cx)));
        let pin: AnyElement = if mode == CatMode::Unpinned {
            deferred(pin).with_priority(2).into_any_element()
        } else {
            pin.into_any_element()
        };

        let pane = self.pane_size();
        let list_w = match mode {
            CatMode::Pinned(u) => Some(u.min(RESPONSE_MAX) - 4.),
            CatMode::Forced => Some(self.cat_width.1.min(f32::from(pane.width) - 2. * FLOAT_X) - 4.),
            _ => None,
        };
        let body = list_w.map(|w| self.catalogue_list(w, f32::from(pane.height) - top - PIN_H - 40., window, cx));
        let edge = px(if floating { FLOAT_X } else { 0. });
        let rect = self.cat_rect.clone();
        let pin_rect = self.cat_pin_rect.clone();
        Some(
            div()
                .id("catalogue")
                .absolute()
                .map(|d| if right { d.right(edge).when(!floating, |d| d.pr(px(BAR_LANE))) } else { d.left(edge) })
                .top(px(top))
                .pl(px(4.))
                .pt(px(PIN_H))
                .when(list_w.is_some(), |d| d.block_mouse_except_scroll().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .cursor(CursorStyle::Arrow)
                .when(list_w.is_none(), |d| {
                    d.w(px(42.)).h(px(PIN_H)).pt_0().child(
                        canvas(
                            move |b, _, _| {
                                pin_rect.set(Some(Bounds::new(
                                    point(if right { b.right() - px(14. + 28.) } else { b.left() + px(14.) }, b.top() + px(10.)),
                                    size(px(28.), px(24.)),
                                )))
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                })
                .when(list_w.is_some(), |d| {
                    d.on_hover(cx.listener(|ed, on: &bool, _, cx| {
                        if *on && ed.hover.take().is_some() { cx.notify(); }
                    }))
                    .child(canvas(move |b, _, _| rect.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                })
                .when(floating, |d| {
                    let mut sh = crate::design::shadow::popover();
                    if let Some(r) = sh.first_mut() { r.spread_radius = r.spread_radius.max(px(1. / window.scale_factor())); }
                    d.bg(crate::design::color::popover()).rounded(px(crate::design::R)).shadow(sh)
                })
                .child(pin)
                .children(body)
                .into_any_element(),
        )
    }

    fn catalogue_list(&mut self, width: f32, max_h: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.cat_entries.clone();
        let mut rows: Vec<(CatEntry, bool)> = vec![];
        let mut hide_below: Option<usize> = None;
        for (i, e) in entries.iter().enumerate() {
            if let Some(l) = hide_below {
                if e.level > l {
                    continue;
                }
                hide_below = None;
            }
            let parent = e.id != TITLE && entries.get(i + 1).is_some_and(|n| n.level > e.level);
            if parent && self.cat_collapsed.contains(&e.id) {
                hide_below = Some(e.level);
            }
            rows.push((e.clone(), parent));
        }
        let active = self.cat_active;
        if active != self.cat_shown_active {
            self.cat_shown_active = active;
            if let Some(ix) = rows.iter().position(|(e, _)| Some(e.id) == active) {
                self.cat_scroll.scroll_to_item(ix, ScrollStrategy::Top);
            }
        }
        self.cat_rows = rows.iter().map(|(e, _)| (e.id, e.level)).collect();
        let collapsed = self.cat_collapsed.clone();
        let mut style = window.text_style();
        style.font_family = theme::ui_family().into();
        let entity = cx.entity();
        let right = self.layout.right;
        let hover = self.cat_hover;
        let n = rows.len();
        let rows = Rc::new(rows);
        let h = (n as f32 * ROW_H + 22.).min(max_h.max(ROW_H));
        let scrolls = n as f32 * ROW_H + 22. > h;
        let text_w = if scrolls { width - crate::design::scroll::room_for(0.) } else { width - 11. };
        let list = uniform_list("catalogue-list", n, move |range, window, cx| {
            range
                .map(|ix| {
                    let (e, parent) = &rows[ix];
                    let folded = collapsed.contains(&e.id);
                    let title = e.id == TITLE;
                    let u = crate::theme::ui_font();
                    let size = if title { u + 1. } else { u };
                    let fold_w = 16.;
                    let indent = INDENT * (e.level - 1) as f32;
                    let avail = text_w - indent - fold_w;
                    let on = Some(e.id) == active;
                    let strong = title || e.h1 || on;
                    let full_w = match &e.rich {
                        Some(_) => if strong { e.w.1 } else { e.w.0 },
                        None => {
                            let runs = crate::editor_ui::ui_runs(&e.text, &TextStyle { font_size: px(size).into(), ..style.clone() }, &[], style.color);
                            f32::from(window.text_system().shape_line(e.text.clone(), px(size), &runs, None).width)
                        }
                    };
                    let color = if on { Theme::text() } else { Theme::text_caption() };
                    let (id, ent, ent2, ent3) = (e.id, entity.clone(), entity.clone(), entity.clone());
                    let group = SharedString::from(format!("cat-row-{ix}"));
                    let row = div()
                        .id(("cat-row", ix))
                        .relative()
                        .children(crate::devtools::anchor_probe("").and_then(|_| crate::devtools::anchor_probe(format!("cat {}", e.text))))
                        .group(group.clone())
                        .w(px(text_w))
                        .h(px(ROW_H))
                        .pb(px(8.))
                        .pl(px(indent))
                        .flex()
                        .cursor_control()
                        .child(
                            div()
                                .id(("cat-fold", ix))
                                .flex_none()
                                .w(px(fold_w))
                                .h(px(22.))
                                .px(px(3.)).py(px(6.))
                                .when(*parent, |d| {
                                    d.child(
                                        div()
                                            .size(px(10.))
                                            .when(!folded, |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                                            .child(
                                                icon(if folded { "triangle-right" } else { "triangle-down" }, 10., Theme::icon())
                                                    .hover(|s| s.text_color(Theme::text())),
                                            ),
                                    )
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        ent2.update(cx, |ed, cx| {
                                            if !ed.cat_collapsed.remove(&id) {
                                                ed.cat_collapsed.insert(id);
                                            }
                                            cx.notify();
                                        });
                                    })
                                }),
                        )
                        .child(
                            div()
                                .id(("cat-label", ix))
                                .flex_1()
                                .min_w_0()
                                .h(px(22.))
                                .text_size(px(size))
                                .line_height(px(22.))
                                .when(strong, |d| d.font_weight(FontWeight::SEMIBOLD))
                                .text_color(color)
                                .hover(|s| s.text_color(Theme::text()))
                                .whitespace_nowrap()
                                .map(|d| match &e.rich {
                                    None => d.overflow_hidden().text_ellipsis().child(ui_text(e.text.clone())),
                                    Some(rich) => {
                                        let ent = entity.clone();
                                        let hot = if hover == Some(id) { Theme::text() } else { color };
                                        d.flex()
                                            .on_hover(move |h, _, cx| ent.update(cx, |ed, cx| {
                                                let next = if *h { Some(id) } else { ed.cat_hover.filter(|x| *x != id) };
                                                if ed.cat_hover != next {
                                                    ed.cat_hover = next;
                                                    cx.notify();
                                                }
                                            }))
                                            .relative()
                                            .child(
                                                div().absolute().left_0().right_0().top(px(-6.)).h(px(34.)).flex().items_center().overflow_hidden()
                                                    .child(rich_label(id, &if full_w > avail { rich_cut(e, rich, strong, avail, window, cx) } else { rich.clone() }, hot, strong)),
                                            )
                                    }
                                }),
                        )
                        .when(!title, |d| d.on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                            let from = ev.position;
                            ent3.update(cx, |ed, _| ed.cat_drag = Some(CatDrag { id, from, started: false, drop: None }));
                        }))
                        .on_click(move |_, _, cx| ent.update(cx, |ed, cx| {
                            if !ed.cat_drag.as_ref().is_some_and(|d| d.started) { ed.jump_to_heading(id, cx) }
                        }));
                    if full_w > avail { row.tip_label(e.text.to_string(), if right { TipSide::Below } else { TipSide::Right }) } else { row }
                })
                .collect()
        })
        .track_scroll(&self.cat_scroll)
        .w(px(if scrolls { width } else { width - 11. }))
        .h(px(h))
        .pb(px(if scrolls { 44. } else { 22. }));
        let handle = self.cat_scroll.0.borrow().base_handle.clone();
        let top = self.cat_list_top.clone();
        let mark = self.cat_drop_mark(width);
        let dragging = self.cat_drag.as_ref().is_some_and(|d| d.started);
        div().id("cat-list-box").relative().w(px(width)).when(scrolls, |d| d.on_scroll(|_, _, cx| cx.stop_propagation()))
            .child(canvas(move |b, _, _| top.set(b.top()), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .child(list).child(self.cat_bar.render(&handle))
            .children(mark)
            .when(dragging, |d| d.cursor(CursorStyle::ClosedHand))
            .on_mouse_move(cx.listener(|ed, ev: &MouseMoveEvent, _, cx| ed.cat_drag_move(ev.position, ev.pressed_button == Some(MouseButton::Left), cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|ed, _, window, cx| ed.cat_drag_end(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|ed, _, _, cx| { ed.cat_drag = None; cx.notify() }))
            .on_hover(cx.listener(|ed, h: &bool, _, cx| {
                if !*h && let Some(d) = &mut ed.cat_drag { d.drop = None; cx.notify() }
            }))
            .into_any_element()
    }

    fn cat_drop_at(&self, id: BlockId, at: Point<Pixels>) -> Option<(BlockId, SectionPlace)> {
        let off = self.cat_scroll.0.borrow().base_handle.offset().y;
        let y = f32::from(at.y - self.cat_list_top.get() - off);
        if y < 0. { return None; }
        let ix = (y / ROW_H) as usize;
        let f = y / ROW_H - ix as f32;
        let rows = &self.cat_rows;
        let &(row, _) = rows.get(ix)?;
        let (target, place) = if f < 0.3 {
            (row, SectionPlace::Before)
        } else if f > 0.7 {
            match rows.get(ix + 1) { Some(&(next, _)) => (next, SectionPlace::Before), None => (row, SectionPlace::After) }
        } else {
            (row, SectionPlace::Inside)
        };
        let section = self.core.section_ids(id);
        (target != TITLE && !section.contains(&target)).then_some((target, place))
    }

    fn cat_drag_move(&mut self, at: Point<Pixels>, pressed: bool, cx: &mut Context<Self>) {
        let Some(d) = &self.cat_drag else { return };
        if !pressed { self.cat_drag = None; cx.notify(); return; }
        let started = d.started || f32::from(at.x - d.from.x).hypot(f32::from(at.y - d.from.y)) > 4.;
        if !started { return; }
        let drop = self.cat_drop_at(d.id, at);
        if let Some(d) = &mut self.cat_drag && (!d.started || d.drop != drop) {
            d.started = true;
            d.drop = drop;
            cx.notify();
        }
    }

    fn cat_drag_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.cat_drag.take() else { return };
        if let (true, Some((target, place))) = (d.started, d.drop)
            && self.core.move_section(d.id, target, place)
        {
            self.changed(window, cx);
        }
        cx.notify();
    }

    fn cat_drop_mark(&self, width: f32) -> Option<Div> {
        let (target, place) = self.cat_drag.as_ref().filter(|d| d.started)?.drop?;
        let ix = self.cat_rows.iter().position(|r| r.0 == target)?;
        let level = self.cat_rows[ix].1;
        let off = f32::from(self.cat_scroll.0.borrow().base_handle.offset().y);
        let left = INDENT * (level - 1) as f32 + 16.;
        let row_top = ix as f32 * ROW_H + off;
        Some(match place {
            SectionPlace::Inside => div().absolute().left(px(left - 4.)).w(px(width - left - 8.)).top(px(row_top - 4.)).h(px(30.))
                .rounded(px(4.)).bg(Theme::primary().opacity(0.12)),
            _ => {
                let y = if place == SectionPlace::Before { row_top } else { row_top + ROW_H } - 5.;
                div().absolute().left(px(left)).w(px(width - left - 8.)).top(px(y)).h(px(2.)).rounded(px(1.)).bg(Theme::primary())
            }
        })
    }
}

fn unpinned_button_bounds(origin: Point<Pixels>, pane: Size<Pixels>, top: f32, right: bool) -> Bounds<Pixels> {
    let left = if right { origin.x + pane.width - px(BAR_LANE + 14. + 28.) } else { origin.x + px(4. + 14.) };
    Bounds::new(point(left, origin.y + px(top + 10.)), size(px(28.), px(24.)))
}

#[cfg(test)]
mod tests {
    use super::{CAT_MIN, CatMode, EDITOR_MIN, GAP, PAD, UNFOLD, cat_width, entries, page_layout};
    use crate::model::*;

    #[test]
    fn outline_entries_preserve_formulas_inline_objects_and_plain_titles() {
        let mut h1 = RichText::plain("Energy ");
        h1.push("\u{fffc}", Marks { inline: Some(Inline { kind: InlineKind::Equation("E=mc^2".into()), xml: "E=mc^2".into() }), ..Marks::default() });
        h1.push(" flow", Marks::default());
        let mut h2 = RichText::plain("By ");
        h2.push("\u{fffc}", Marks { inline: Some(Inline { kind: InlineKind::Other { tag: "cite".into() }, xml: "<cite type=\"user\">R&amp;D <b>张三</b></cite>".into() }), ..Marks::default() });
        let doc = Document {
            title: RichText::plain("  Doc  "),
            icon: Some("📄".into()),
            blocks: vec![
                Block::new(BlockKind::Heading { level: 1, seq_auto: false }, h1),
                Block::new(BlockKind::Heading { level: 1, seq_auto: false }, h2),
            ],
            ..Default::default()
        };
        let rows = entries(&doc);
        assert_eq!((rows.len(), rows[0].text.as_str(), rows[1].text.as_str(), rows[2].text.as_str()), (3, "📄 Doc", "Energy $E=mc^2$ flow", "By R&D 张三"));
        let rich = rows[1].rich.as_ref().unwrap();
        assert!(rich.text == "Energy \u{fffc} flow" && rich.runs.iter().any(|r| r.marks.inline.as_ref().and_then(Inline::equation) == Some("E=mc^2")));
        assert!(rows[0].rich.is_none() && rows[2].rich.is_none());
    }

    #[test]
    fn outline_layout_centering_continuity_handles_and_occlusion() {
        use super::{CAT_TOP, PIN_H, handle_occludes_outline, outline_contains_pointer};
        use gpui::{Bounds, point, px, size};

        let l = page_layout(1380., Some(820.), Some(140.), true, false);
        let start = 140. + GAP - PAD;
        assert_eq!((l.ml - start, l.mr, l.content, l.cat), (l.mr, (1380. - start - 820.) / 2., 820., CatMode::Pinned(140.)));
        assert!(l.ml >= 140. + GAP);
        let f = page_layout(1380., Some(820.), Some(140.), false, false);
        assert_eq!((f.ml, f.mr), (280., 280.));
        let n = page_layout(900., Some(820.), Some(140.), true, false);
        assert!(n.cat == CatMode::Pinned(140.) && n.mr == PAD && n.content < 820. && n.content >= EDITOR_MIN && n.ml >= 140. + GAP);
        for o in [500., 700., 770.] { assert_eq!(page_layout(o, Some(820.), Some(140.), true, false).cat, CatMode::Forced, "{o}"); }

        let fw = page_layout(1200., None, Some(160.), true, false);
        assert_eq!((fw.ml, fw.mr, fw.cat), (226., 66., CatMode::Pinned(160.)));
        assert_eq!(page_layout(700., None, Some(160.), true, false).cat, CatMode::Forced);
        for (o, max) in [(1380., Some(820.)), (900., Some(820.)), (1200., None)] {
            let p = page_layout(o, max, Some(160.), true, false);
            assert!(p.cat == CatMode::Pinned(160.) && p.ml - 62. >= 160. && (p.ml - 160. - p.mr).abs() < 1e-3);
        }
        assert_eq!([cat_width(30.), cat_width(90.), cat_width(141.), cat_width(400.)], [CAT_MIN, 100., 160., UNFOLD]);
        let r = page_layout(1200., None, Some(160.), true, true);
        assert_eq!((r.ml, r.mr, r.content, r.cat), (66., 226., 908., CatMode::Pinned(160.)));
        let (a, b) = (page_layout(1380., Some(820.), Some(140.), true, true), page_layout(1380., Some(820.), Some(140.), true, false));
        assert_eq!((a.ml, a.mr, a.content, a.cat, a.right), (b.mr, b.ml, b.content, b.cat, true));

        for scale in [1.25f32, 1.5, 1.75] {
            for phys in [1366., 1600., 1920., 2560., 3840.] {
                let o = phys / scale - 280.;
                for (max, w) in [(820., 140.), (1020., 236.5)] {
                    let p = page_layout(o, Some(max), Some(w), true, false);
                    let st = if matches!(p.cat, CatMode::Pinned(_)) { w + GAP - PAD } else { 0. };
                    assert!((p.ml - st - p.mr).abs() < 1e-3 && (matches!(p.cat, CatMode::Pinned(x) if x == w) || p.cat == CatMode::Forced));
                }
            }
        }
        for w in [CAT_MIN, 180., UNFOLD] {
            for pinned in [false, true] {
                let mut o = 400.;
                let mut last = page_layout(o, Some(820.), Some(w), pinned, false);
                while o < 2400. {
                    o += 2.;
                    let cur = page_layout(o, Some(820.), Some(w), pinned, false);
                    if cur.cat == last.cat { assert!((cur.ml - last.ml).abs() <= 2. && (cur.mr - last.mr).abs() <= 2.); }
                    last = cur;
                }
            }
        }

        let outline = Some(Bounds::new(point(px(0.), px(CAT_TOP)), size(px(42.), px(PIN_H))));
        assert!(handle_occludes_outline(Bounds::new(point(px(66. - 48.), px(60.)), size(px(42.), px(26.))), outline));
        assert!(handle_occludes_outline(Bounds::new(point(px(66. - 62.), px(60.)), size(px(42.), px(26.))), outline));
        assert!(!handle_occludes_outline(Bounds::new(point(px(220. - 48.), px(60.)), size(px(42.), px(26.))), outline));
        assert!(!handle_occludes_outline(Bounds::new(point(px(66. - 48.), px(200.)), size(px(42.), px(26.))), outline));
        assert!(!handle_occludes_outline(Bounds::new(point(px(66. - 48.), px(60.)), size(px(42.), px(26.))), None));
        assert!(outline_contains_pointer(outline, point(px(20.), px(70.))) && outline_contains_pointer(outline, point(px(45.), px(70.))) && !outline_contains_pointer(outline, point(px(120.), px(70.))));
    }

    #[test]
    fn a_table_bleeds_into_the_margin_but_not_under_the_comment_column() {
        let column = 300.;
        let mut l = page_layout(1400. - column, Some(720.), None, false, false);
        let open = l.mr;
        l.mr += column;
        let (left, right) = super::bleed(&l, column);
        assert_eq!(right, (open - PAD).max(0.));
        assert_eq!(left, (l.ml - PAD).max(0.));
        assert!(l.ml + l.content + right <= 1400. - column);
        let l = page_layout(1400., Some(720.), None, false, false);
        assert_eq!(super::bleed(&l, 0.).1, (l.mr - PAD).max(0.));
    }

    #[test]
    fn unpinned_outline_button_detects_narrow_margin_handle_overlap() {
        use super::CAT_TOP;
        use gpui::{Bounds, point, px, size};
        let btn = super::unpinned_button_bounds(point(px(280.), px(48.)), size(px(620.), px(652.)), CAT_TOP, false);
        assert_eq!(btn, Bounds::new(point(px(298.), px(112.)), size(px(28.), px(24.))));
        let narrow = page_layout(620., None, Some(140.), false, false);
        let narrow_handle = Bounds::new(point(px(280. + narrow.ml - 48.), px(110.)), size(px(42.), px(26.)));
        assert!(narrow_handle.intersects(&btn));
        assert!(narrow_handle.right() >= btn.right() + px(12.));
        let wide = page_layout(1380., Some(820.), Some(140.), false, false);
        let wide_handle = Bounds::new(point(px(280. + wide.ml - 48.), px(110.)), size(px(42.), px(26.)));
        assert!(!wide_handle.intersects(&btn));
    }

    #[test]
    fn outline_toggle_guard_blocks_board_table_embedded_focus_and_hidden_outline() {
        use super::{can_toggle_outline, outline_toggle_transition, resolve_cat_layout};
        assert!(can_toggle_outline(false, false, false, false));
        assert!(!can_toggle_outline(true, false, false, false));
        assert!(!can_toggle_outline(false, true, false, false));
        assert!(!can_toggle_outline(false, false, true, false));
        assert!(!can_toggle_outline(false, false, false, true));
        assert!(!can_toggle_outline(true, true, true, true));

        let (narrow_auto, f) = resolve_cat_layout(700., Some(820.), Some(180.), true, false, false);
        assert_eq!((narrow_auto.cat, f), (CatMode::Unpinned, false));
        let (narrow_float, f) = resolve_cat_layout(700., Some(820.), Some(180.), true, true, false);
        assert_eq!((narrow_float.cat, f), (CatMode::Forced, true));
        let (narrow_closed_float, f) = resolve_cat_layout(700., Some(820.), Some(180.), false, true, false);
        assert_eq!((narrow_closed_float.cat, f), (CatMode::Forced, true));
        let (wide_docked, f) = resolve_cat_layout(1200., Some(820.), Some(180.), true, true, false);
        assert_eq!((wide_docked.cat, f), (CatMode::Pinned(180.), false));
        let (wide_closed, f) = resolve_cat_layout(1200., Some(820.), Some(180.), false, true, false);
        assert_eq!((wide_closed.cat, f), (CatMode::Unpinned, false));

        assert_eq!(outline_toggle_transition(CatMode::Pinned(180.), false, true), (false, false, Some(false)));
        assert_eq!(outline_toggle_transition(CatMode::Unpinned, false, false), (true, false, Some(true)));
        assert_eq!(outline_toggle_transition(CatMode::Unpinned, true, true), (true, true, None));
        assert_eq!(outline_toggle_transition(CatMode::Forced, true, true), (true, false, None));
        assert_eq!(outline_toggle_transition(CatMode::Unpinned, true, false), (false, true, None));
        assert_eq!(outline_toggle_transition(CatMode::Forced, true, false), (false, false, None));
        assert_eq!(outline_toggle_transition(CatMode::None, false, true), (false, false, Some(false)));
    }
}
