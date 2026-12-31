use super::core::{self, Pos, TITLE, Unit};
use super::drag::{Flow, Shift};
use super::text::{LayoutCache, RichTextElement, TextSpec};
use super::view::{BoundsMap, Editor, Menu};
use crate::model::*;
use crate::editor_theme::{self as theme, Theme, craft};
use crate::editor_ui::{TipExt, icon};
use gpui::{prelude::FluentBuilder, *};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use rustc_hash::FxHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use crate::design::Pointer;

pub(super) struct R<'a> {
    pub ed: &'a Editor,
    pub units: Rc<Vec<Unit>>,
    pub eqnos: Rc<HashMap<BlockId, u32>>,
    pub focused: bool,
    pub selected: Rc<HashSet<BlockId>>,
    pub targets: RefCell<Vec<BlockId>>,
    pub flat: Option<BlockId>,
    pub cache: LayoutCache,
    pub bounds: BoundsMap,
    pub ghost: bool,
}

#[derive(Default)]
pub(super) struct Frame {
    struct_gen: Option<u64>,
    eq_gen: Option<u64>,
    sel_gen: Option<u64>,
    units: Rc<Vec<Unit>>,
    pub eqnos: Rc<HashMap<BlockId, u32>>,
    selected: Rc<HashSet<BlockId>>,
    sel: Option<core::BlockSel>,
    focused: bool,
}

pub(super) use fdl_core::editor::perf_trail::RowItem as Item;

#[derive(Clone, Debug)]
pub(super) struct ItemsSync {
    generation: u64,
    struct_gen: u64,
    display_gen: u64,
    seed: u64,
    nonces: Vec<(BlockId, u64)>,
}

fn index_subtree(b: &Block, ix: usize, map: &mut rustc_hash::FxHashMap<BlockId, usize>) {
    map.insert(b.id, ix);
    for c in &b.children {
        index_subtree(c, ix, map);
    }
    if let BlockKind::Table(t) = &b.kind {
        for row in &t.rows {
            for cell in row {
                for cb in &cell.blocks {
                    index_subtree(cb, ix, map);
                }
            }
        }
    }
}

fn block_by_path<'a>(blocks: &'a [Block], path: &[usize]) -> Option<&'a Block> {
    let mut list = blocks;
    let mut cur = None;
    for &i in path {
        let b = list.get(i)?;
        cur = Some(b);
        list = &b.children;
    }
    cur
}

fn row_base_key(
    blocks: &[Block],
    item: &Item,
    orders: &rustc_hash::FxHashMap<BlockId, String>,
    seed: u64,
) -> Option<u64> {
    let Item::Block { path, gap } = item else { return None };
    let b = block_by_path(blocks, path)?;
    let mut h = FxHasher::default();
    seed.hash(&mut h);
    gap.to_bits().hash(&mut h);
    path.len().hash(&mut h);
    hash_block(b, orders, &mut h);
    Some(h.finish())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reveal {
    Caret,
    Find(Pos),
    Block(BlockId),
    At(f32),
    Keep(BlockId, f32, f32),
}

const ZOOM_SECS: f32 = 0.16;

#[derive(Clone, Copy)]
pub(crate) struct ZoomAnim {
    from: f32, to: f32, now: f32, start: web_time::Instant, hold: Option<Reveal>,
    pin: Option<(usize, f32, f32)>,
}

fn outer_ring(color: Hsla) -> Div {
    div().absolute().top(px(-2.)).left(px(-2.)).right(px(-2.)).bottom(px(-2.)).rounded(px(9.)).border_1().border_color(color)
}

impl Editor {
    pub(super) fn block_tint(&self) -> (Hsla, f32) {
        if matches!(self.menu, Some(Menu::Block { .. } | Menu::Add { .. })) { (Theme::block_hover(), 8.) } else { (Theme::block_selected(), 6.) }
    }
}

pub(super) fn flattens(b: &Block) -> bool {
    !b.children.is_empty()
        && !b.folded
        && b.kind.nests()
}

pub(super) fn hash_block(b: &Block, orders: &rustc_hash::FxHashMap<BlockId, String>, h: &mut impl Hasher) {
    b.id.hash(h);
    std::mem::discriminant(&b.kind).hash(h);
    b.text.text.hash(h);
    b.text.runs.len().hash(h);
    for r in &b.text.runs {
        (
            r.len,
            r.marks.bold,
            r.marks.italic,
            r.marks.code,
            r.marks.inline.is_some(),
            r.marks.annotation.is_some(),
        )
            .hash(h);
    }
    b.folded.hash(h);
    match &b.kind {
        BlockKind::Heading { level, .. } => (level, orders.get(&b.id)).hash(h),
        BlockKind::Code { lang, caption, wrap, show_code, lines, .. } => (lang, caption.as_deref(), wrap, show_code, lines).hash(h),
        BlockKind::Image { src, width, height, caption, crop, .. } => {
            (src, width.map(f32::to_bits), height.map(f32::to_bits), caption.as_ref().map(String::len), crop.map(|c| c.map(f32::to_bits))).hash(h)
        }
        BlockKind::Column { ratio } => ratio.to_bits().hash(h),
        BlockKind::File(f) => (&f.src, &f.name, f.view).hash(h),
        BlockKind::Board(bd) => bd.height.to_bits().hash(h),
        BlockKind::DataTable(t) => (&t.src, t.height.to_bits()).hash(h),
        BlockKind::Raw { tag, xml } => (tag, xml).hash(h),
        BlockKind::Table(t) => {
            t.col_widths.iter().for_each(|w| w.to_bits().hash(h));
            (t.header_rows, t.header_col, t.caption.as_ref().map(String::len), &t.nowrap).hash(h);
            for row in &t.rows {
                for cell in row {
                    (cell.colspan, cell.rowspan, &cell.bg, &cell.valign).hash(h);
                    cell.blocks.iter().for_each(|b| hash_block(b, orders, h));
                }
            }
        }
        _ => {}
    }
    b.children.len().hash(h);
    if !flattens(b) {
        b.children.iter().for_each(|c| hash_block(c, orders, h));
    }
}

#[derive(Clone, Copy)]
pub(super) struct Env {
    pub depth: usize,
    pub cell: bool,
    pub color: Option<Hsla>,
    pub in_callout: bool,
    pub root: bool,
    pub column: bool,
    pub row: bool,
    pub quote: bool,
    pub width: f32,
    pub nowrap: bool,
}

const TEXT_PLACEHOLDER: &str = "输入“/”快速插入内容";
pub(super) const TYPEWRITER_LINE: f32 = 0.5;
const FOCUS_DIM: f32 = 0.3;
const FOCUS_FADE: f32 = 0.15;

#[derive(Clone, Copy)]
struct GapCache {
    key: (u64, bool, u32),
    block: f32,
    table: (f32, f32),
    headings: [(f32, f32); 9],
}

impl GapCache {
    fn current() -> Self {
        let key = (crate::themes::generation(), crate::settings::feishu(), crate::editor_theme::body_size().to_bits());
        let block = theme::block_gap();
        let table = if key.1 { (29.5, 22.) } else { (16., 16.) };
        let headings = std::array::from_fn(|i| {
            let m = theme::heading_metrics((i + 1) as u8);
            (m.mt, m.mb)
        });
        GapCache { key, block, table, headings }
    }

    fn margins(&self, b: &Block) -> (f32, f32) {
        match &b.kind {
            BlockKind::Heading { level, .. } => self.headings[((*level).clamp(1, 9) - 1) as usize],
            BlockKind::Code { .. } | BlockKind::Callout { .. } => (16., 16.),
            BlockKind::Table(_) => self.table,
            _ => (self.block, self.block),
        }
    }
}

thread_local! {
    static GAP_CACHE: std::cell::Cell<Option<GapCache>> = const { std::cell::Cell::new(None) };
}

fn gap_cache() -> GapCache {
    let key = (crate::themes::generation(), crate::settings::feishu(), crate::editor_theme::body_size().to_bits());
    GAP_CACHE.with(|c| match c.get() {
        Some(g) if g.key == key => g,
        _ => {
            let g = GapCache::current();
            c.set(Some(g));
            g
        }
    })
}

pub(super) fn margins(b: &Block, env: Env) -> (f32, f32) {
    if env.cell {
        return (0., 0.);
    }
    let (mt, mb) = gap_cache().margins(b);
    (mt, if env.column { 0. } else { mb })
}

pub(super) fn visible_with_gaps(list: &[Block], env: Env) -> Vec<(usize, f32)> {
    let mut out = vec![];
    let mut prev_mb: Option<f32> = None;
    let mut hide_below: Option<u8> = None;
    for (i, b) in list.iter().enumerate() {
        if let Some(level) = hide_below {
            match b.kind {
                BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                _ => continue,
            }
        }
        if let BlockKind::Heading { level, .. } = b.kind
            && b.folded
        {
            hide_below = Some(level);
        }
        let (mt, mb) = margins(b, env);
        out.push((i, prev_mb.map(|p| p.max(mt)).unwrap_or(0.)));
        prev_mb = Some(mb);
    }
    out
}

fn is_plain_text_block(b: &Block) -> bool {
    matches!(b.kind, BlockKind::Text) && b.children.is_empty() && !b.text.is_empty()
}

pub(crate) fn tight_markdown_blocks(blocks: &[Block], gaps: &[usize]) -> rustc_hash::FxHashSet<BlockId> {
    let mut out = rustc_hash::FxHashSet::default();
    for i in 1..blocks.len().min(gaps.len()) {
        if gaps[i] == 0 && is_plain_text_block(&blocks[i - 1]) && is_plain_text_block(&blocks[i]) {
            out.insert(blocks[i].id);
        }
    }
    out
}

pub(crate) fn tight_markdown_tail_blocks(blocks: &[Block], prefix_len: usize, tail_gaps: &[usize]) -> rustc_hash::FxHashSet<BlockId> {
    let mut out = rustc_hash::FxHashSet::default();
    for (j, &gap) in tail_gaps.iter().enumerate() {
        let i = prefix_len + j;
        if i > 0 && i < blocks.len() && gap == 0 && is_plain_text_block(&blocks[i - 1]) && is_plain_text_block(&blocks[i]) {
            out.insert(blocks[i].id);
        }
    }
    out
}

pub(super) fn visible_with_gaps_tight(list: &[Block], env: Env, tight: &rustc_hash::FxHashSet<BlockId>) -> Vec<(usize, f32)> {
    let mut out = visible_with_gaps(list, env);
    if tight.is_empty() {
        return out;
    }
    for k in 1..out.len() {
        let (prev_ix, _) = out[k - 1];
        let (ix, gap) = &mut out[k];
        if tight.contains(&list[*ix].id) && is_plain_text_block(&list[prev_ix]) && is_plain_text_block(&list[*ix]) {
            *gap = 0.;
        }
    }
    out
}

fn layout_seed_parts(layout: &super::catalogue::PageLayout, column_max: Option<f32>) -> (u32, Option<u32>) {
    (layout.content.to_bits(), column_max.map(f32::to_bits))
}

fn offscreen_scroll_target(req: Reveal, ix: usize, cur_top_ix: usize, view_h: f32, tries: u8) -> usize {
    if !matches!(req, Reveal::Caret) || ix <= cur_top_ix {
        return ix;
    }
    let gap = ix - cur_top_ix;
    if tries >= 5 || gap <= 1 {
        return ix;
    }
    let est_rows = ((view_h - 80.).max(0.) / 36.).floor() as usize;
    let ideal_back = if tries == 0 { est_rows } else { gap / 2 };
    ix - ideal_back.min(gap - 1)
}

pub(super) fn record_bounds(id: BlockId, map: BoundsMap) -> impl IntoElement {
    canvas(
        move |b, _, _| {
            map.borrow_mut().insert(id, super::drag::undrawn(b));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(crate) fn equation_numbers(doc: &crate::model::Document) -> HashMap<BlockId, u32> {
    let mut out = HashMap::new();
    let mut n = 0;
    doc.for_each_block(|b| {
        if !b.text.text.contains('\u{fffc}') {
            return;
        }
        let mut here = 0;
        for (r, m) in b.text.spans() {
            if let Some(src) = m.inline.as_ref().and_then(crate::model::Inline::equation) {
                here += crate::editor::math::numbers_in(src) * (r.len() / 3) as u32;
            }
        }
        if here > 0 || n > 0 {
            out.insert(b.id, n);
        }
        n += here;
    });
    out
}

impl R<'_> {
    fn text_el(&self, id: BlockId, text: &RichText, mut spec: TextSpec, align: Align, placeholder: Option<SharedString>) -> RichTextElement {
        let core = &self.ed.core;
        let bm = core.in_block_mode() || self.ghost;
        let sel = core.sel;
        spec.link_underline = !bm && self.focused && sel.head.block == id && text.runs.iter().any(|r| r.marks.link.is_some());
        let visual = !bm && self.ed.vim_in_visual();
        let selection = if bm { None } else if visual { self.ed.vim_visual_range_in(id, &self.units) } else if sel.is_collapsed() { None } else { core.range_in(id, &self.units) };
        let caret_here = !bm && core.cell_sel.is_none() && sel.head.block == id && (sel.is_collapsed() || visual);
        if !bm && core.cell_sel.is_none() && core.has_extra_cursors() {
            spec.extra_selections = core.extra_ranges_in(id);
            if self.focused && self.ed.caret_visible && !self.ed.read_only {
                spec.extra_carets = core.extra_carets_in(id);
            }
        }
        RichTextElement {
            id,
            text: text.clone(),
            spec,
            align,
            placeholder,
            placeholder_color: None,
            placeholder_dx: 0.,
            selection,
            caret: caret_here.then_some(sel.head.offset),
            caret_row_end: caret_here && self.ed.caret_row_end == Some((id, sel.head.offset)),
            marked: self.ed.marked_range().filter(|(b, _)| *b == id && !self.ghost).map(|(_, r)| r),
            cache: self.cache.clone(),
            show_caret: caret_here && self.focused && self.ed.caret_visible && !self.ed.read_only,
            block_caret: !self.ghost && self.ed.vim_block_caret(),
            line_select: visual && self.ed.vim.is_visual_line(),
            highlight: None,
            found: if self.ghost { vec![] } else { self.ed.find_hits(id) },
            spelling: if self.ghost { vec![] } else { self.ed.spell_marks(id, text) },
            comments: if self.ghost { vec![] } else { self.ed.comment_runs(id, text) },
            eq_counter: self.eqnos.get(&id).copied().unwrap_or(0),
            button_edit: if self.ghost { None } else { self.ed.button_preview(id) },
            scroll: None,
            fit_content: false,
            inert: false,
            glide: (caret_here && self.focused && !self.ghost && !self.ed.read_only && crate::settings::smooth_caret()).then(|| self.ed.caret_glide.clone()),
        }
    }

    fn code_column(&self, id: BlockId, wrap: bool, el: RichTextElement, below: f32) -> AnyElement {
        if wrap {
            self.ed.code_hscroll.borrow_mut().remove(&id);
            return div().flex_1().min_w_0().overflow_hidden().child(el).into_any_element();
        }
        let (scroll, bar) = self.ed.code_hscroll.borrow_mut().entry(id).or_insert_with(|| (ScrollHandle::new(), Default::default())).clone();
        let wheel_scroll = scroll.clone();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id(("code-scroll", id.0))
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    .on_scroll(move |ev: &ScrollEvent, window, cx| {
                        let max = wheel_scroll.max_offset().x;
                        let off = wheel_scroll.offset();
                        if let Some(next_x) = super::table::shift_wheel_scroll_x(ev, off.x, max) {
                            cx.stop_propagation();
                            if next_x != off.x {
                                wheel_scroll.set_offset(point(next_x, off.y));
                                window.refresh();
                            }
                        }
                    })
                    .child(RichTextElement { fit_content: true, ..el })
                    .child(div().flex_none().w(px(8.))),
            )
            .child(super::scrollbar::table_scrollbar(scroll, bar).absolute().left_0().right_0().bottom(px(-below)).h(px(12.)))
            .into_any_element()
    }

    fn caret_in_empty(&self, b: &Block) -> bool {
        let s = self.ed.core.sel;
        self.focused && !self.ed.core.in_block_mode() && s.is_collapsed() && s.head.block == b.id && b.text.is_empty()
    }

    fn only_empty_block(&self, b: &Block) -> bool {
        matches!(self.ed.core.doc.blocks.as_slice(), [only] if only.id == b.id && b.text.is_empty() && b.children.is_empty())
    }

    fn block_placeholder(&self, b: &Block, env: Env) -> Option<SharedString> {
        let show_text_hint = (self.caret_in_empty(b) || self.only_empty_block(b)) && self.ed.slash.is_none();
        block_placeholder(&b.kind, b.text.is_empty(), env.cell, self.ed.read_only, show_text_hint)
    }

    fn spec_for(&self, b: &Block, env: Env) -> TextSpec {
        let feishu = crate::settings::feishu();
        let st = theme::style();
        let mut spec = TextSpec::body();
        if crate::theme::note_glass_active() && st.color("page.color").is_none() {
            spec.color = crate::theme::Theme::text();
        }
        if env.cell {
            spec.size = theme::doc_len(st.num("table.size"));
            spec.line_height = theme::doc_len(st.num("table.line-height"));
        }
        if env.nowrap { spec.wrap = false; spec.ellipsis = true; }
        if let BlockKind::Heading { level, .. } = b.kind {
            let m = theme::heading_metrics(level);
            spec.size = m.size;
            spec.line_height = m.line_height;
            spec.weight = theme::heading_weight(level);
            if feishu { spec.letter_spacing = spec.size * -0.02; }
            if let Some(c) = theme::heading_color(level) { spec.color = c; }
            let f = theme::heading_font(level);
            if f != theme::body_font() { spec.font = Some(f); }
        }
        spec.dim_marks = env.quote;
        if env.quote {
            if !feishu && let Some(c) = st.color("quote.color") { spec.color = c; }
            spec.italic = st.flag("quote.italic");
        }
        if let Some(c) = env.color {
            spec.color = c;
        }
        if let BlockKind::Todo { done: true } = b.kind {
            spec.color = Theme::todo_done();
            spec.strike_all = st.flag("done.strike");
        }
        footnote_def_style(b, &mut spec, Theme::text_caption());
        spec
    }

    pub fn blocks(&self, list: &[Block], env: Env, cx: &mut Context<Editor>) -> Div {
        let mut col = div().flex().flex_col().w_full();
        let flow = list.first().filter(|_| !self.ghost && self.ed.drag_fx_live()).and_then(|b| self.ed.core.parent_of(b.id)).map(|p| Flow::In(p.id));
        let mut slot = flow.and_then(|f| self.ed.drag_slot_at(f));
        for (i, gap) in visible_with_gaps(list, env) {
            if slot.is_some_and(|at| at <= i) {
                slot = None;
                col = col.child(self.ed.slot_el());
            }
            let el = div()
                .mt(px(gap))
                .when_some(self.ed.mark_fill(list[i].id), |d, fill| d.rounded(px(3.)).bg(fill))
                .child(self.block(&list[i], list, i, Env { root: false, ..env }, cx));
            col = col.child(Shift::wrap(el, flow.and_then(|f| self.ed.drawn_shift(f, i, list[i].id))));
        }
        if slot.is_some() {
            col = col.child(self.ed.slot_el());
        }
        col
    }

    pub(super) fn block(&self, b: &Block, siblings: &[Block], idx: usize, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        let feishu = crate::settings::feishu();
        if !env.cell && !env.in_callout && !matches!(b.kind, BlockKind::Column { .. }) && !self.ghost {
            self.targets.borrow_mut().push(b.id);
        }
        let content: AnyElement = match &b.kind {
            BlockKind::Text | BlockKind::Heading { .. } => self.text_block(b, env, cx),
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => self.list_item(b, siblings, idx, env, cx),
            BlockKind::Code { lang, wrap, .. } => self.code_block(b, lang, *wrap, cx),
            BlockKind::Quote => {
                let st = theme::style();
                let (indent, bar) = (st.num("quote.indent"), st.num("quote.bar"));
                let rtl = block_rtl(b);
                let radius = (bar / if feishu { 2. } else { 4. }).min(1.);
                let child_color = if feishu { st.color("quote.color").or(env.color) } else { env.color };
                div()
                    .relative()
                    .when(!rtl, |d| d.pl(px(indent)))
                    .when(rtl, |d| d.pr(px(indent)))
                    .child(div().absolute().when(!rtl, |d| d.left_0()).when(rtl, |d| d.right_0()).top_0().bottom_0().w(px(bar)).rounded(px(radius)).bg(crate::theme::glass_quote_bar(Theme::quote_bar())))
                    .child(self.blocks(&b.children, Env { color: child_color, quote: true, width: env.width - indent, ..env }, cx))
                    .into_any_element()
            }
            BlockKind::Callout { emoji, bg, border, text_color, .. } => {
                let bgc = bg.as_ref().and_then(|c| theme::callout_bg(&c.0)).unwrap_or_else(|| {
                    if feishu { theme::callout_bg("light-orange").unwrap_or(theme::c(0xfff5eb)) } else { theme::c(craft::O50) }
                });
                let bc = border.as_ref().and_then(|c| theme::callout_border(&c.0)).unwrap_or_else(|| {
                    if feishu { theme::callout_border("orange").unwrap_or(theme::c(0xfed4a4)) } else { theme::c(craft::O200) }
                });
                let tc = text_color.as_ref().and_then(|c| theme::text_color(&c.0)).or(env.color);
                let id = b.id;
                let rtl = block_rtl(b);
                let menu_on = matches!(&self.ed.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
                let selected = !menu_on && self.selected.contains(&id);
                let st = theme::style();
                let gap = if feishu { 8. } else { 10. };
                let inner_w = if feishu {
                    env.width - (2. * st.num("callout.pad-x") + 32. + 2. * st.num("callout.border").round().clamp(0., 2.))
                } else {
                    env.width - 64.
                };
                div()
                    .relative()
                    .flex()
                    .when(rtl, |d| d.flex_row_reverse())
                    .px(px(st.num("callout.pad-x")))
                    .py(px(st.num("callout.pad-y")))
                    .rounded(px(st.num("callout.radius")))
                    .map(|d| match st.num("callout.border").round() as i32 { ..=0 => d, 1 => d.border_1(), _ => d.border_2() })
                    .border_color(if menu_on {
                        Theme::code_hover_ring()
                    } else if selected {
                        Theme::primary_500()
                    } else if feishu {
                        bc
                    } else {
                        bc.opacity(0.45)
                    })
                    .when(!menu_on && !selected, |d| d.bg(crate::theme::glass_surface_fill(bgc)))
                    .when(menu_on, |d| {
                        d.child(outer_ring(Theme::code_hover_ring()))
                    })
                    .child(
                        div()
                            .id(("callout-emoji", id.0))
                            .flex_none()
                            .size(px(24.))
                            .mt(px((super::emoji_picker::callout_emoji_height(b.children.first().map(|c| &c.kind)) - 24.) / 2.))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(20.))
                            .line_height(px(24.))
                            .cursor_control()
                            .hover(|s| s.bg(Theme::fill_hover()))
                            .tip_above(crate::settings::text("点击更换图标"), None)
                            .child(SharedString::from(emoji.clone()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.toggle_emoji_picker(super::emoji_picker::EmojiTarget::Callout(id), window, cx);
                                }),
                            ),
                    )
                    .child(div().flex_1().min_w_0().when(!rtl, |d| d.ml(px(gap))).when(rtl, |d| d.mr(px(gap))).child(self.blocks(&b.children, Env { color: tc, in_callout: true, width: inner_w, ..env }, cx)))
                    .into_any_element()
            }
            BlockKind::Divider => if feishu {
                divider(25., theme::style().color("hr.color").unwrap_or_else(Theme::line_divider))
            } else {
                divider(20., Theme::separator_dots())
            },
            BlockKind::Image { .. } => self.image(b, env, cx),
            BlockKind::SubPageList => self.sub_page_list(b, cx),
            BlockKind::Countdown(c) => self.countdown(b, c, cx),
            BlockKind::Board(bd) => self.board_block(b, bd, cx),
            BlockKind::DataTable(t) => self.datatable_block(b, t, cx),
            BlockKind::File(f) => self.file(b, f, env, cx),
            BlockKind::Table(t) if self.ghost => self.ghost_table(b, t, env.width, cx),
            BlockKind::Table(t) => self.table(b, t, env.root, env.width, cx),
            BlockKind::Grid => {
                if let Some(row) = b.as_image_row() {
                    self.image_row(b, &row, env, cx)
                } else {
                    self.grid(b, env, cx)
                }
            }
            BlockKind::Column { .. } => self.blocks(&b.children, env, cx).into_any_element(),
            BlockKind::Raw { tag, .. } => {
                if let Some(embed) = b.as_embed() {
                    let root = self.ed.embed_library_root(cx);
                    let store = cx.try_global::<crate::shared_store::SharedStore>();
                    let summary = self.ed.embeds.summary(&embed, self.ed.doc_dir.as_deref(), &root, store);
                    let read_only = self.ed.read_only || self.ghost;
                    super::embed::render_embed_preview(
                        b.id,
                        &embed,
                        &self.ed.embeds,
                        &summary,
                        read_only,
                        |act, e, window, cx| e.handle_embed_action(act, window, cx),
                        |id, y, h, e, _, cx| e.start_embed_height_drag(id, y, h, cx),
                        cx,
                    )
                } else {
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(if feishu { 8. } else { 5. }))
                        .bg(Theme::bg_overlay())
                        .text_size(px(if feishu { 14. } else { 13. }))
                        .line_height(px(if feishu { 22. } else { 20. }))
                        .text_color(Theme::text_caption())
                        .child(crate::localized_format!("<{tag}> 本地版暂不支持编辑，已原样保留", "<{tag}> Editing is not supported; original content is preserved"))
                        .into_any_element()
                }
            }
        };
        let atomic_sel = !self.ghost
            && !b.kind.has_text()
            && !b.kind.is_container()
            && !self.ed.core.in_block_mode()
            && !self.ed.core.sel.is_collapsed()
            && self.ed.core.atomic_selected(b.id, &self.units);
        let atomic_caret = !self.ghost
            && !b.kind.has_text()
            && !b.kind.is_container()
            && !matches!(b.kind, BlockKind::Table(_) | BlockKind::Image { .. } | BlockKind::File(_))
            && self.ed.core.sel.is_collapsed()
            && self.ed.core.sel.head.block == b.id
            && !self.ed.core.in_block_mode();
        let selected = self.selected.contains(&b.id) || atomic_sel;
        let handle = (!env.cell && !env.in_callout && !self.ghost && self.ed.handle_block() == Some(b.id))
            .then(|| {
                let first_line = match &b.kind {
                    BlockKind::Text | BlockKind::Heading { .. } | BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
                        self.spec_for(b, env).line_height
                    }
                    BlockKind::Code { .. } => 32.,
                    _ => 26.,
                };
                self.ed.handle(b.id, first_line, cx)
            })
            .flatten();
        let bg = b.bg.as_ref().filter(|_| b.kind.takes_bg()).and_then(|c| theme::block_bg(&c.0)).map(|fill| {
            let (dy, dx, r) = if feishu { (0., -2., 6.) } else { (-9., -7., 3.) };
            let m = div().absolute().top(px(dy)).left(px(dx)).right(px(dx)).bottom(px(dy)).bg(fill);
            if self.flat == Some(b.id) { m.rounded_t(px(r)) } else { m.rounded(px(r)) }
        });
        div()
            .relative()
            .w_full()
            .children(bg)
            .child(content)
            .child(record_bounds(b.id, self.bounds.clone()))
            .children(block_probe(b, self.ghost))
            .children(handle)
            .children(self.fold_button(b, env, cx))
            .when(!self.ghost && self.ed.is_dragged(b.id), |d| d.opacity(0.))
            .children(self.ed.drop_flash_el(b.id).filter(|_| !self.ghost))
            .when(atomic_caret && self.focused, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(4.))
                        .border_2()
                        .border_color(Theme::primary_500()),
                )
            })
            .when(selected && !matches!(b.kind, BlockKind::Table(_) | BlockKind::File(_)), |d| {
                let (tint, r) = self.ed.block_tint();
                let hl = div().absolute().top_0().left(px(-2.)).right(px(-2.)).bottom_0().bg(tint);
                d.child(if self.flat == Some(b.id) { hl.rounded_t(px(r)) } else { hl.rounded(px(r)) })
            })
            .into_any_element()
    }

    fn fold_button(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> Option<AnyElement> {
        if env.cell || env.in_callout || self.ghost || !self.ed.core.can_fold(b.id) {
            return None;
        }
        if !b.folded && self.ed.handle_block() != Some(b.id) {
            return None;
        }
        let top = (self.spec_for(b, env).line_height - 16.) / 2.;
        let (edge, pad) = match self.ed.core.parent_of(b.id).map(|p| &p.kind) {
            Some(BlockKind::Column { .. }) => (-20., 0.),
            Some(BlockKind::Quote) => (-34., 2.),
            _ => (-20., 2.),
        };
        let rtl = block_rtl(b);
        let k = match self.ed.fold_anim {
            Some((id, t0)) if id == b.id => (t0.elapsed().as_secs_f32() / 0.2).min(1.),
            _ => 1.,
        };
        let eased = 1. - (1. - k).powi(3);
        let turn = if b.folded { eased } else { 1. - eased };
        let id = b.id;
        Some(
            div()
                .id((if b.folded { "unfold" } else { "fold" }, id.0))
                .group("fold-handler")
                .absolute()
                .when(!rtl, |d| d.left(px(edge)).pl(px(pad)))
                .when(rtl, |d| d.right(px(edge)).pr(px(pad)))
                .top(px(top))
                .w(px(16. + pad))
                .h(px(16.))
                .cursor_control()
                .child(
                    icon("triangle-down", 16., Theme::icon())
                        .group_hover("fold-handler", |s| s.text_color(Theme::text()))
                        .with_transformation(Transformation::rotate(radians(if rtl { std::f32::consts::FRAC_PI_2 } else { -std::f32::consts::FRAC_PI_2 } * turn))),
                )
                .tip_above(if b.folded { crate::settings::text("展开") } else { crate::settings::text("收起") }, None)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let selection = (e.core.sel, e.core.block_sel);
                        e.core.toggle_fold(id);
                        e.core.fix_selection();
                        e.keep_read_only_fold();
                        e.fold_anim = Some((id, web_time::Instant::now()));
                        if selection == (e.core.sel, e.core.block_sel) {
                            e.changed_preserving_viewport(window, cx);
                        } else {
                            e.changed(window, cx);
                        }
                    }),
                )
                .into_any_element(),
        )
    }

    fn text_block(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        let feishu = crate::settings::feishu();
        let spec = self.spec_for(b, env);
        if !env.cell && self.ed.toc_shown(b, self.focused) { return self.toc(b, spec.size, spec.line_height, cx) }
        let placeholder = self.block_placeholder(b, env);
        let (lh, size, weight) = (spec.line_height, spec.size, spec.weight);
        let align = if b.align == Align::Justify && (env.cell || matches!(b.kind, BlockKind::Heading { .. })) { Align::Left } else { b.align };
        let mut el = self.text_el(b.id, &b.text, spec, align, placeholder);
        if matches!(b.kind, BlockKind::Text) && self.only_empty_block(b) {
            el.placeholder_color = Some(Theme::text_placeholder());
            el.placeholder_dx = 2.;
        }
        let BlockKind::Heading { .. } = b.kind else {
            return div().child(el).child(self.children_of(b, env, cx)).into_any_element();
        };
        let rtl = block_rtl(b);
        let line = match self.ed.heading_orders.get(&b.id) {
            Some(order) => div()
                .flex()
                .when(rtl, |d| d.flex_row_reverse())
                .child(
                    div()
                        .flex_none()
                        .h(px(lh))
                        .px(px(2.))
                        .when(!rtl, |d| d.mr(px(6.)))
                        .when(rtl, |d| d.ml(px(6.)))
                        .rounded(px(2.))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .font_family(if feishu { crate::theme::NUMERAL_FONT } else { theme::DOC_UI_FONT })
                        .font_weight(weight)
                        .text_size(px(size))
                        .text_color(if feishu { Theme::primary() } else { Theme::text_caption() })
                        .child(order.clone()),
                )
                .child(div().flex_1().min_w_0().child(el))
                .into_any_element(),
            None => el.into_any_element(),
        };
        div().child(line).child(self.children_of(b, env, cx)).into_any_element()
    }

    fn children_of(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> Div {
        let rtl = block_rtl(b);
        if b.children.is_empty() || b.folded || self.flat == Some(b.id) {
            if b.children.is_empty() && !self.ghost && self.ed.drag_slot_at(Flow::In(b.id)) == Some(0) {
                let indent = theme::style().num("list.indent");
                return div().when(!rtl, |d| d.pl(px(indent))).when(rtl, |d| d.pr(px(indent))).child(self.ed.slot_el());
            }
            return div();
        }
        let indent = theme::style().num("list.indent");
        div().when(!rtl, |d| d.pl(px(indent))).when(rtl, |d| d.pr(px(indent))).mt(px(theme::block_gap())).child(self.blocks(&b.children, Env { depth: env.depth + 1, width: env.width - indent, ..env }, cx))
    }

    fn list_item(&self, b: &Block, siblings: &[Block], idx: usize, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        let feishu = crate::settings::feishu();
        let spec = self.spec_for(b, env);
        let lh = spec.line_height;
        let id = b.id;
        let rtl = b.align == crate::model::Align::Left && super::bidi::rtl_line(b.text.text.split('\n').next().unwrap_or(""));
        let marker: AnyElement = match b.kind {
            BlockKind::Bullet => {
                let c = theme::style().color("bullet.color").unwrap_or_else(if feishu { Theme::primary } else { Theme::text });
                let dot = div().size(px(if feishu { 5.5 } else { 5. })).flex_none();
                let dot = match env.depth % 3 {
                    0 => dot.rounded_full().bg(c),
                    1 => dot.rounded_full().border_1().border_color(c),
                    _ if feishu => dot.size(px(5.)).bg(c),
                    _ => dot.size(px(4.5)).rounded(px(1.)).bg(c),
                };
                let pad = if feishu { 4. } else { 5. };
                div().w(px(18.)).when(!rtl, |d| d.pl(px(pad)).mr(px(6.))).when(rtl, |d| d.pr(px(pad)).ml(px(6.)).justify_end()).flex().child(dot).into_any_element()
            }
            BlockKind::Ordered { .. } => div()
                .id(("ordered-number", id.0))
                .rounded(px(3.))
                .when(!self.ed.read_only, |d| d.cursor_control().hover(|s| s.bg(Theme::fill_hover())))
                .on_mouse_down(MouseButton::Left, cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if !e.read_only { e.open_ordered_number(id, env.depth, ev.position, window, cx); }
                }))
                .min_w(px(18.))
                .px(px(if feishu { 2. } else { 1. }))
                .when(!rtl, |d| d.mr(px(6.)))
                .when(rtl, |d| d.ml(px(6.)))
                .whitespace_nowrap()
                .font_family(if feishu { crate::theme::NUMERAL_FONT } else { theme::DOC_UI_FONT })
                .text_size(px(spec.size))
                .text_color(theme::style().color("number.color").unwrap_or_else(if feishu { Theme::primary } else { Theme::text }))
                .child(core::ordered_marker(core::ordered_number(siblings, idx), env.depth))
                .into_any_element(),
            _ => {
                let done = matches!(b.kind, BlockKind::Todo { done: true });
                let st = theme::style();
                let box_size = st.num("task.size");
                let fill = st.color("task.checked").unwrap_or_else(Theme::primary);
                let check = st.color("task.check").unwrap_or_else(if feishu { Theme::primary_500 } else { gpui::white });
                let check_size = if feishu { box_size * 0.875 } else { (box_size * 13. / 17.).round() };
                div()
                    .id(("todo", id.0))
                    .size(px(box_size))
                    .when(!rtl, |d| d.mr(px(8.)))
                    .when(rtl, |d| d.ml(px(8.)))
                    .rounded(px(st.num("task.radius")))
                    .border_1()
                    .when(feishu, |d| {
                        d.border_color(st.color("task.border").unwrap_or_else(Theme::text))
                            .hover(|s| s.border_color(Theme::primary()))
                            .bg(crate::theme::glass_surface_fill(crate::theme::raised(Theme::bg_body())))
                    })
                    .when(!feishu && !done, |d| {
                        d.border_color(crate::theme::lift(Theme::todo_box(), 3.))
                            .bg(crate::theme::glass_surface_fill(crate::theme::raised(Theme::bg_body())))
                            .hover(|s| s.border_color(Theme::primary()))
                    })
                    .when(!feishu && done, |d| d.border_color(fill).bg(fill))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_control()
                    .when(done, |d| d.child(icon("todo-check", check_size, check)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            window.focus(&e.focus, cx);
                            e.core.toggle_todo(id);
                            e.changed_preserving_viewport(window, cx);
                        }),
                    )
                    .into_any_element()
            }
        };
        let el = self.text_el(b.id, &b.text, spec, b.align, None);
        let marker_dy = self.cache.borrow().get(&b.id).and_then(|l| l.rows.first()).map_or(px(0.), |r| r.base_dy.max(px(0.)));
        div()
            .child(
                div()
                    .id(("row", id.0))
                    .flex()
                    .when(rtl, |d| d.flex_row_reverse())
                    .child(
                        div()
                            .flex_none()
                            .mt(marker_dy)
                            .h(px(lh))
                            .flex()
                            .items_center()
                            .child(marker),
                    )
                    .child(div().flex_1().min_w_0().child(el)),
            )
            .child(self.children_of(b, env, cx))
            .into_any_element()
    }

    fn code_block(&self, b: &Block, lang: &str, wrap: bool, cx: &mut Context<Editor>) -> AnyElement {
        let feishu = crate::settings::feishu();
        let id = b.id;
        let g = SharedString::from(format!("code-{}", id.0));
        let st = theme::style();
        let (code_size, code_line, radius) = (theme::doc_len(st.num("pre.size")), theme::doc_len(st.num("pre.line")), st.num("pre.radius"));
        let show_numbers = st.flag("pre.numbers") && code_lines(b);
        let gutter_w = if !feishu && show_numbers { GUTTER_W } else { 0. };
        let spec = TextSpec {
            size: code_size,
            line_height: code_line,
            weight: FontWeight::NORMAL,
            color: if feishu { st.color("pre.color").unwrap_or_else(Theme::text_code) } else { Theme::code_text() },
            mono: true,
            strike_all: false,
            wrap,
            letter_spacing: 0.,
            dim_marks: false,
            link_underline: false,
            doc_font: true,
            font: None,
            italic: false,
            font_runs: None,
            metrics: None,
            breaks: None,
            shift: Point::default(),
            caption_math: false,
            ellipsis: false,
            extra_selections: vec![],
            extra_carets: vec![],
        };
        let rows_per_line: Vec<usize> = {
            let hard = b.text.text.split('\n').count();
            let mut v = vec![1; hard];
            if wrap && let Some(rows) = self.ed.code_rows.get(&id) {
                for (n, r) in v.iter_mut().zip(rows) {
                    *n = (*r).max(1);
                }
            }
            v
        };
        let mut el = self.text_el(id, &b.text, spec, Align::Left, None);
        if !lang.trim().is_empty() && !lang.eq_ignore_ascii_case(fdl_core::lang::PLAIN) {
            el.highlight = Some(SharedString::from(lang.to_string()));
        }
        let lang_open = matches!(&self.ed.menu, Some(Menu::Lang { block, .. }) if *block == id);
        let folded = b.folded;
        let show_code = matches!(b.kind, BlockKind::Code { show_code: true, .. });
        let mermaid = !folded && lang == crate::mermaid::LANG;
        let md_lang = !folded && is_markdown_lang(lang);
        let caret_in = !self.ed.core.in_block_mode() && self.ed.core.cell_sel.is_none() && self.ed.core.sel.head.block == id;
        let reveal = code_source_revealed_state(
            self.ed.read_only,
            self.ed.core.in_block_mode(),
            self.ed.core.cell_sel.is_some(),
            self.ed.core.sel.head.block,
            id,
            self.focused,
            lang_open,
            md_lang,
            self.ed.md_preview_hold,
        );
        let md_blocks = (md_lang && !show_code && !reveal).then(|| markdown_preview_blocks(&b.text.text)).flatten();
        let has_md_preview = if !md_lang {
            false
        } else if !show_code && !reveal {
            md_blocks.is_some()
        } else {
            !b.text.text.trim().is_empty()
        };
        let pres = code_presentation(folded, mermaid, md_lang, show_code, reveal, has_md_preview);
        let editing = self.focused && caret_in && !pres.show_markdown;
        let (d_top, d_side) = if feishu { (40., 20.) } else { (36., 16.) };
        let preview = if pres.show_mermaid {
            self.diagram(b, pres.mermaid_below, d_top, d_side, cx)
        } else {
            md_blocks.filter(|_| pres.show_markdown).map(|blocks| (self.markdown_preview(id, &blocks, d_top, d_side, cx), false))
        };
        let (diagram, code_too) = preview.map_or((None, false), |(d, c)| (Some(d), c));
        let show_source = !folded && (pres.show_source || diagram.is_none() || code_too);
        let menu_on = matches!(&self.ed.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
        let selected = !menu_on && self.selected.contains(&id);
        let header_btn = |id_s: &'static str| {
            div()
                .id((id_s, id.0))
                .relative()
                .h(px(22.))
                .pl(px(2.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(4.))
                .text_size(px(14.))
                .line_height(px(22.))
                .text_color(Theme::text_caption())
                .cursor_control()
                .hover(|s| s.bg(Theme::fill_hover_strong()))
                .active(|s| s.bg(crate::theme::adapt(rgba(0x1f232933).into())))
        };
        let sep = |right: f32| div().absolute().top(px(3.)).right(px(right)).w(px(1.)).h(px(16.)).bg(Theme::line_divider());
        let lang_btn = if folded {
            div()
                .relative()
                .h(px(22.))
                .px(px(4.))
                .flex()
                .items_center()
                .text_size(px(14.))
                .text_color(Theme::text_caption())
                .child(SharedString::from(lang.to_string()))
                .child(sep(-8.))
                .into_any_element()
        } else {
            header_btn("code-lang")
                .px(px(0.))
                .gap(px(0.))
                .text_color(Theme::text())
                .child(div().px(px(4.)).child(SharedString::from(lang.to_string())))
                .child(icon("caret-down", 14., Theme::icon()))
                .child(sep(-8.))
                .child({
                    let m = self.ed.lang_btns.clone();
                    canvas(move |b, _, _| { m.borrow_mut().insert(id, b); }, |_, _, _, _| {}).absolute().inset_0()
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.open_lang_menu(id, window, cx);
                    }),
                )
                .into_any_element()
        };
        let caption_ml = if feishu { 28. } else if gutter_w > 0. { gutter_w + 10. } else { 34. };
        let caption_h = if feishu { 30. } else { 28. };
        let caption = if self.ed.read_only {
            let text = match &b.kind {
                BlockKind::Code { caption, .. } => super::caption::code_name(caption.as_deref(), lang),
                _ => crate::settings::text(super::caption::CODE_CAPTION).into(),
            };
            Some(
                div()
                    .id(("code-caption", id.0))
                    .flex_1()
                    .min_w(px(50.))
                    .ml(px(caption_ml))
                    .mr(px(16.))
                    .h(px(caption_h))
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(13.))
                    .line_height(px(30.))
                    .text_color(Theme::caption())
                    .child(text),
            )
        } else {
            self.ed.caption_field(id).map(|f| {
                div()
                    .id(("code-caption", id.0))
                    .flex_1()
                    .min_w(px(50.))
                    .ml(px(caption_ml))
                    .mr(px(16.))
                    .h(px(caption_h))
                    .flex()
                    .child(f)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.core.clear_block_sel();
                            e.menu = None;
                            cx.notify();
                        }),
                    )
            })
        };
        let fold_btn = div()
            .id(("code-fold", id.0))
            .absolute()
            .left(px(if feishu { 3. } else { 6. }))
            .top(px(7.))
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_control()
            .when(!folded, |d| d.opacity(0.).group_hover(g.clone(), |s| s.opacity(1.)))
            .child(
                div()
                    .size(px(16.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(Theme::fill_hover()))
                    .child(icon(if folded { "code-fold-right" } else { "code-fold-down" }, 12., Theme::icon())),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    e.core.set_code_folded(id, !folded);
                    e.keep_read_only_fold();
                    e.changed_preserving_viewport(window, cx);
                }),
            );
        let border = if menu_on {
            Theme::code_hover_ring()
        } else if selected {
            Theme::primary_500()
        } else if feishu {
            st.color("pre.border").unwrap_or_else(Theme::line_border)
        } else {
            Theme::code_border()
        };
        let hdr_pad = if feishu { 8. } else { 6. };
        let btn_icon = if feishu { 16. } else { 14. };
        let btn_sep = if feishu { -9. } else { -3. };
        div()
            .relative()
            .group(g.clone())
            .rounded(px(radius))
            .border_1()
            .border_color(border)
            .when(!menu_on, |d| d.bg(crate::theme::glass_surface_fill(if feishu { st.color("pre.bg").unwrap_or_else(Theme::bg_overlay) } else { Theme::code_bg() })))
            .when(menu_on, |d| {
                d.child(outer_ring(Theme::code_hover_ring()))
            })
            .when(!folded && !menu_on && gutter_w > 0. && diagram.is_none(), |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(gutter_w))
                        .rounded_l(px(radius))
                        .bg(Theme::code_gutter())
                        .border_r_1()
                        .border_color(Theme::code_gutter_line()),
                )
            })
            .when(!folded && !menu_on && !selected, |d| {
                d.hover(|s| s.border_color(if feishu { Theme::primary_500() } else { theme::c(craft::N400) }))
            })
            .when(folded, |d| d.child(div().h(px(if feishu { 38. } else { 36. }))))
            .when(show_source, |d| {
                let body_pl = if feishu {
                    if code_lines(b) { 20. } else { 28. }
                } else if code_lines(b) {
                    16.
                } else {
                    34.
                };
                d.child(
                    div()
                        .relative()
                        .pt(px(if feishu { 40. } else { 36. }))
                        .pb(px(if feishu { 26. } else { 12. }))
                        .pr(px(if feishu { 20. } else { 16. }))
                        .flex()
                        .when(!menu_on && gutter_w > 0. && diagram.is_some(), |d| {
                            d.child(div().absolute().top_0().bottom_0().left_0().w(px(gutter_w)).rounded_tl(px(radius)).bg(Theme::code_gutter()).border_r_1().border_color(Theme::code_gutter_line()))
                        })
                        .when(!show_numbers, |d| d.pl(px(body_pl)))
                        .when(show_numbers, |d| d.child(
                            div()
                                .flex_none()
                                .w(px(if feishu { 35. } else { gutter_w }))
                                .when(!feishu, |d| d.pr(px(9.)))
                                .mr(px(if feishu { 24. } else { 10. }))
                                .flex()
                                .flex_col()
                                .items_end()
                                .font_family(if feishu { theme::mono_font() } else { theme::MONO_FONT })
                                .text_size(px(if feishu { 14. } else { 12. }))
                                .line_height(px(code_line))
                                .text_color(if feishu { st.color("pre.number-color").unwrap_or_else(Theme::text_caption) } else { Theme::code_line_number() })
                                .children(
                                    rows_per_line
                                        .iter()
                                        .enumerate()
                                        .map(|(i, n)| {
                                            div()
                                                .h(px(code_line * *n as f32))
                                                .cursor_control()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                                                        cx.stop_propagation();
                                                        e.select_code_line(id, i, ev.modifiers.shift, window, cx);
                                                    }),
                                                )
                                                .child(format!("{}", i + 1))
                                        }),
                                ),
                        ))
                        .child(self.code_column(id, wrap, el, if feishu { 14. } else { 12. })),
                )
            })
            .children(diagram)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(32.))
                    .pt(px(hdr_pad))
                    .pr(px(hdr_pad))
                    .flex()
                    .items_center()
                    .font_family(theme::DOC_UI_FONT)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .children(caption)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(17.))
                            .when(!editing && !lang_open, |d| d.opacity(0.).group_hover(g.clone(), |s| s.opacity(1.)))
                            .child(lang_btn)
                            .when(!folded, |d| {
                                d.child(
                                    header_btn("code-wrap")
                                        .child(icon("wrap-text", btn_icon, Theme::icon()))
                                        .child(if wrap { crate::settings::text("取消换行") } else { crate::settings::text("自动换行") })
                                        .child(sep(btn_sep))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |e, _, window, cx| {
                                                cx.stop_propagation();
                                                if e.read_only {
                                                    if let Some(b) = e.core.block_mut(id)
                                                        && let BlockKind::Code { wrap, .. } = &mut b.kind
                                                    {
                                                        *wrap = !*wrap;
                                                    }
                                                    e.keep_read_only_fold();
                                                    e.core.display_gen = e.core.display_gen.wrapping_add(1);
                                                    cx.notify();
                                                    return;
                                                }
                                                e.core.checkpoint(core::EditKind::Other);
                                                let mut next_wrap = None;
                                                if let Some(b) = e.core.block_mut(id)
                                                    && let BlockKind::Code { wrap, .. } = &mut b.kind
                                                {
                                                    *wrap = !*wrap;
                                                    next_wrap = Some(*wrap);
                                                }
                                                if let Some(on) = next_wrap {
                                                    crate::settings::remember_code_wrap(on);
                                                }
                                                e.changed_preserving_viewport(window, cx);
                                            }),
                                        ),
                                )
                            })
                            .when(!folded && (mermaid || md_lang), |d| {
                                let label = if mermaid {
                                    if pres.view_btn_shows_preview { crate::settings::tr("显示图表", "Show diagram") } else { crate::settings::tr("隐藏图表", "Hide diagram") }
                                } else if pres.view_btn_shows_preview {
                                    crate::settings::tr("显示预览", "Show preview")
                                } else {
                                    crate::settings::tr("隐藏预览", "Hide preview")
                                };
                                d.child(
                                    header_btn("code-view")
                                        .child(icon(if pres.view_btn_shows_preview { "view-preview" } else { "code" }, btn_icon, Theme::icon()))
                                        .child(label)
                                        .child(sep(btn_sep))
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |e, _, window, cx| {
                                            cx.stop_propagation();
                                            e.toggle_diagram(id, window, cx);
                                        })),
                                )
                            })
                            .child(
                                header_btn("code-copy")
                                    .child(icon("copy", btn_icon, Theme::icon()))
                                    .child(crate::settings::tr("复制", "Copy"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |e, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(t) = e.core.text_of(id) {
                                                cx.write_to_clipboard(ClipboardItem::new_string(t.text.clone()));
                                            }
                                        }),
                                    ),
                            ),
                    ),
            )
            .child(fold_btn)
            .into_any_element()
    }
}

const GUTTER_W: f32 = 36.;

fn code_lines(b: &Block) -> bool {
    !matches!(b.kind, BlockKind::Code { lines: false, .. })
}

pub(super) fn is_markdown_lang(lang: &str) -> bool {
    fdl_core::lang::exact(lang) == Some("Markdown")
}

fn markdown_preview_blocks(source: &str) -> Option<std::sync::Arc<Vec<Block>>> {
    if source.trim().is_empty() {
        return None;
    }
    let blocks = super::md_preview::parsed_blocks(source);
    (!blocks.is_empty()).then_some(blocks)
}

pub(super) fn has_markdown_preview(source: &str) -> bool {
    markdown_preview_blocks(source).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CodePresentation {
    show_source: bool,
    show_mermaid: bool,
    mermaid_below: bool,
    show_markdown: bool,
    view_btn_shows_preview: bool,
}

fn code_source_revealed_state(
    read_only: bool,
    in_block_mode: bool,
    cell_sel: bool,
    head_block: BlockId,
    block_id: BlockId,
    focused: bool,
    lang_open: bool,
    md_lang: bool,
    md_preview_hold: Option<BlockId>,
) -> bool {
    if read_only || in_block_mode || cell_sel || head_block != block_id {
        return false;
    }
    if md_lang && md_preview_hold == Some(block_id) {
        return false;
    }
    focused || lang_open
}

fn code_presentation(
    folded: bool,
    mermaid: bool,
    md_lang: bool,
    show_code: bool,
    reveal: bool,
    has_md_preview: bool,
) -> CodePresentation {
    if folded {
        return CodePresentation {
            show_source: false,
            show_mermaid: false,
            mermaid_below: false,
            show_markdown: false,
            view_btn_shows_preview: if md_lang && has_md_preview { show_code || reveal } else { show_code },
        };
    }
    if mermaid {
        return CodePresentation {
            show_source: show_code || reveal,
            show_mermaid: !show_code,
            mermaid_below: reveal,
            show_markdown: false,
            view_btn_shows_preview: show_code,
        };
    }
    if md_lang {
        let show_markdown = !show_code && !reveal && has_md_preview;
        return CodePresentation {
            show_source: !show_markdown,
            show_mermaid: false,
            mermaid_below: false,
            show_markdown,
            view_btn_shows_preview: if has_md_preview { !show_markdown } else { show_code },
        };
    }
    CodePresentation {
        show_source: true,
        show_mermaid: false,
        mermaid_below: false,
        show_markdown: false,
        view_btn_shows_preview: false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CodeViewToggle {
    next_show_code: bool,
    hold_preview: bool,
    checkpoint: bool,
}

fn plan_code_view_toggle(
    is_md: bool,
    non_empty: bool,
    has_md_preview: bool,
    show_code: bool,
    reveal: bool,
    caret_in: bool,
    read_only: bool,
) -> CodeViewToggle {
    if !is_md {
        return CodeViewToggle { next_show_code: !show_code, hold_preview: false, checkpoint: true };
    }
    if !has_md_preview {
        if non_empty && reveal {
            return CodeViewToggle { next_show_code: false, hold_preview: false, checkpoint: show_code };
        }
        return CodeViewToggle { next_show_code: !show_code, hold_preview: false, checkpoint: true };
    }
    let showing_preview = !show_code && !reveal;
    if showing_preview {
        CodeViewToggle { next_show_code: true, hold_preview: false, checkpoint: true }
    } else {
        CodeViewToggle {
            next_show_code: false,
            hold_preview: !read_only && caret_in,
            checkpoint: show_code,
        }
    }
}

impl R<'_> {
    fn markdown_preview(&self, id: BlockId, blocks: &[Block], top: f32, side: f32, cx: &mut Context<Editor>) -> AnyElement {
        let body = div()
            .w_full()
            .pb(px(16.))
            .px(px(side))
            .child(super::md_preview::render_blocks(blocks))
            .when(!self.ed.read_only, |d| d.cursor_text())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    if !e.read_only {
                        e.enter_code_preview(id, window, cx);
                    }
                }),
            )
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        div()
            .id(("code-markdown", id.0))
            .relative()
            .pt(px(top))
            .child(body)
            .into_any_element()
    }
    fn diagram(&self, b: &Block, below: bool, top: f32, side: f32, cx: &mut Context<Editor>) -> Option<(AnyElement, bool)> {
        if b.text.text.trim().is_empty() { return None; }
        let id = b.id;
        let avail = (self.ed.content_width() - 2. * side - 2.).max(40.);
        let (shown, note, code_too) = match crate::mermaid::look(id.0, &b.text.text, avail, self.ed.img.window.window_id(), cx) {
            crate::mermaid::Look::Ready(d) => (Some(d), None, false),
            crate::mermaid::Look::Pending(d) => {
                let note = d.is_none().then(|| crate::settings::tr("正在绘制图表…", "Drawing the diagram…").to_string());
                (d, note, false)
            }
            crate::mermaid::Look::Failed(m, d) => {
                let m: Vec<&str> = m.lines().take(6).collect();
                let code_too = d.is_none();
                (d, Some(format!("{}{}", crate::settings::tr("图表有误：", "Diagram error: "), m.join("\n"))), code_too)
            }
        };
        let below = below || code_too;
        let g = SharedString::from(format!("code-{}", id.0));
        let button = |name: &'static str, right: f32| {
            div()
                .id((name, id.0))
                .absolute()
                .top(px(if below { 12. } else { top }))
                .right(px(right))
                .size(px(28.))
                .rounded(px(6.))
                .bg(crate::theme::glass_surface_fill(Theme::bg_body()))
                .border_1()
                .border_color(Theme::line_border())
                .flex()
                .items_center()
                .justify_center()
                .cursor_control()
                .opacity(0.)
                .group_hover(g.clone(), |s| s.opacity(1.))
                .hover(|s| s.bg(Theme::fill_hover()))
        };
        let copy = shown.clone().map(|d| {
            button("diagram-copy", side + 32.)
                .tip_above(crate::settings::text("复制"), None)
                .child(icon("copy", 16., Theme::icon()))
                .on_mouse_down(MouseButton::Left, cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    let (diagram, renderer) = (d.clone(), cx.svg_renderer());
                    let png = cx.background_executor().spawn(async move { diagram.png(renderer) });
                    cx.spawn(async move |editor, cx| {
                        let image = png.await;
                        let _ = editor.update(cx, |e, cx| {
                            let Some(image) = image else { return e.toast(crate::settings::tr("无法读取这张图片", "Couldn’t read this picture"), cx) };
                            match crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().as_mut() {
                                Some(f) => *f = crate::clipboard::FakeClipboard { images: vec![image], ..Default::default() },
                                None => cx.write_to_clipboard(ClipboardItem::new_image(&image)),
                            }
                            e.toast_kind(crate::editor_ui::ToastKind::Success, crate::settings::text("已复制图片"), cx);
                        });
                    })
                    .detach();
                }))
        });
        let expand = shown.clone().map(|d| {
            button("diagram-expand", side)
                .tip_above(crate::settings::tr("放大查看", "View larger"), None)
                .child(icon("maximize", 16., Theme::icon()))
                .on_mouse_down(MouseButton::Left, cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    e.open_diagram(id, d.clone(), window, cx);
                }))
        });
        let pic = shown.map(|d| {
            let k = (avail / d.size.0).min(1.);
            div().w(px(d.size.0 * k)).h(px(d.size.1 * k)).max_w_full().child(img(d.source()).size_full().object_fit(ObjectFit::Contain))
        });
        let body = div()
            .w_full()
            .when(below, |d| d.pt(px(12.)).border_t_1().border_color(Theme::line_divider()))
            .pb(px(12.))
            .px(px(side))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .children(pic)
            .children(note.map(|n| {
                div().w_full().font_family(theme::MONO_FONT).text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption()).child(n)
            }))
            .when(!below && !self.ed.read_only, |d| d.cursor_text())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    if !below && !e.read_only {
                        e.enter_code_preview(id, window, cx);
                    } else if below && !e.read_only {
                        e.keep_code_preview_focus(window, cx);
                    }
                }),
            )
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        Some((
            div()
                .id(("code-diagram", id.0))
                .relative()
                .when(below, |d| d.mt(px(-4.)))
                .when(!below, |d| d.pt(px(top)))
                .child(body)
                .children(copy)
                .children(expand)
                .into_any_element(),
            code_too,
        ))
    }
}

impl Editor {
    fn toggle_diagram(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((is_md, show_code, non_empty, has_md_preview)) = self.core.block(id).and_then(|b| match &b.kind {
            BlockKind::Code { lang, show_code, .. } if !b.folded => {
                let is_md = is_markdown_lang(lang);
                let non_empty = !b.text.text.trim().is_empty();
                let has_md = is_md && non_empty && has_markdown_preview(&b.text.text);
                Some((is_md, *show_code, non_empty, has_md))
            }
            _ => None,
        }) else {
            return;
        };
        let focused = self.focus.is_focused(window);
        let lang_open = matches!(&self.menu, Some(Menu::Lang { block, .. }) if *block == id);
        let caret_in = !self.core.in_block_mode() && self.core.cell_sel.is_none() && self.core.sel.head.block == id;
        let reveal = code_source_revealed_state(
            self.read_only,
            self.core.in_block_mode(),
            self.core.cell_sel.is_some(),
            self.core.sel.head.block,
            id,
            focused,
            lang_open,
            is_md,
            self.md_preview_hold,
        );
        let plan = plan_code_view_toggle(is_md, non_empty, has_md_preview, show_code, reveal, caret_in, self.read_only);
        let dismiss_menu = self.menu.is_some();
        if dismiss_menu {
            self.menu = None;
            window.focus(&self.focus, cx);
        }
        self.md_preview_hold = plan.hold_preview.then_some(id);
        if plan.hold_preview {
            self.finish_marked();
            self.dismiss_mark_bar();
            self.slash = None;
            if !self.core.sel.is_collapsed() {
                self.core.sel = core::Selection::caret(self.core.sel.head);
            }
            self.vim_enter_normal_for_hold(cx);
        }
        if plan.checkpoint {
            self.core.checkpoint(core::EditKind::Other);
            if let Some(b) = self.core.block_mut(id)
                && let BlockKind::Code { show_code, .. } = &mut b.kind
            {
                *show_code = plan.next_show_code;
            }
        }
        if plan.checkpoint || self.core.dirty {
            self.changed_preserving_viewport(window, cx);
        } else {
            cx.notify();
        }
    }

    fn diagram_nonce(&self, focused: bool) -> Option<(BlockId, u64)> {
        let id = self.core.sel.head.block;
        let lang_open = matches!(&self.menu, Some(Menu::Lang { block, .. }) if *block == id);
        let Some(BlockKind::Code { lang, show_code: false, .. }) = self.core.kind_of(id) else {
            return None;
        };
        let mermaid = lang == crate::mermaid::LANG;
        let md_lang = is_markdown_lang(lang);
        if !mermaid && !md_lang {
            return None;
        }
        let on = code_source_revealed_state(
            self.read_only,
            self.core.in_block_mode(),
            self.core.cell_sel.is_some(),
            id,
            id,
            focused,
            lang_open,
            md_lang,
            self.md_preview_hold,
        );
        on.then(|| (id, 0x6d65_726d_u64.wrapping_mul(id.0 | 1)))
    }
}

pub(super) const TOP: Env = Env { depth: 0, cell: false, color: None, in_callout: false, root: true, column: false, row: false, quote: false, width: 0., nowrap: false };

struct ItemsState<'a> {
    items: &'a mut Vec<Item>,
    item_keys: &'a mut Vec<u64>,
    item_base_keys: &'a mut Vec<u64>,
    item_tops: &'a mut Vec<BlockId>,
    item_by_block: &'a mut rustc_hash::FxHashMap<BlockId, usize>,
    heading_orders: &'a mut rustc_hash::FxHashMap<BlockId, String>,
    heading_orders_gen: &'a mut Option<u64>,
    items_synced: &'a mut Option<ItemsSync>,
}

#[cfg(any(test, debug_assertions))]
fn check_items_invariants(
    blocks: &[Block],
    items: &[Item],
    item_keys: &[u64],
    item_by_block: &rustc_hash::FxHashMap<BlockId, usize>,
    orders: &rustc_hash::FxHashMap<BlockId, String>,
    seed: u64,
    nonces: &[(BlockId, u64)],
) {
    assert_eq!(items.len(), item_keys.len());
    assert!(items.len() >= 2);
    assert_eq!(items.first(), Some(&Item::Header));
    assert_eq!(items.last(), Some(&Item::Below));
    for (ix, item) in items.iter().enumerate() {
        if let Item::Block { path, .. } = item {
            let b = block_by_path(blocks, path).unwrap();
            assert_eq!(item_by_block.get(&b.id).copied(), Some(ix));
            let mut expected = row_base_key(blocks, item, orders, seed).unwrap();
            for &(nid, nonce) in nonces {
                if item_by_block.get(&nid) == Some(&ix) {
                    expected ^= nonce;
                }
            }
            assert_eq!(item_keys[ix], expected);
        }
    }
    for (&bid, &ix) in item_by_block {
        assert!(ix > 0 && ix + 1 < items.len());
        if items.len() <= 128 {
            assert_eq!(super::grid::item_containing(items, blocks, bid), Some(ix));
        }
    }
}

fn sync_items_state(
    core: &core::Core,
    tight_blocks: &rustc_hash::FxHashSet<BlockId>,
    seed: u64,
    header_key: u64,
    links: u64,
    nonces: Vec<(BlockId, u64)>,
    st: &mut ItemsState<'_>,
) -> (Option<(std::ops::Range<usize>, usize)>, Option<fdl_core::editor::perf_trail::SpliceSpan>) {
    if let Some(prev) = st.items_synced.as_ref()
        && prev.struct_gen == core.struct_gen
        && prev.seed == seed
        && st.items.len() >= 2
        && st.items.len() == st.item_keys.len()
        && st.items.len() == st.item_base_keys.len()
    {
        let dirty_log = core.dirty_text_log_since(prev.display_gen);
        let trail_ids = core.text_edits_since(prev.generation);
        let covered = prev.display_gen == core.display_gen
            || dirty_log.is_some()
            || (!core.is_composing() && core.generation != prev.generation && trail_ids.is_some());
        if covered {
            let last = st.item_keys.len() - 1;
            let mut dirty_rows: Vec<usize> = Vec::new();
            if let Some(dirty_log) = dirty_log {
                for &(_, bid) in dirty_log {
                    if bid != TITLE
                        && let Some(&ix) = st.item_by_block.get(&bid)
                        && ix > 0 && ix < last
                        && !dirty_rows.contains(&ix)
                    {
                        dirty_rows.push(ix);
                    }
                }
            }
            if let Some(trail_ids) = trail_ids {
                for &bid in trail_ids {
                    if bid != TITLE
                        && let Some(&ix) = st.item_by_block.get(&bid)
                        && ix > 0 && ix < last
                        && !dirty_rows.contains(&ix)
                    {
                        dirty_rows.push(ix);
                    }
                }
            }
            if prev.nonces != nonces {
                for &(bid, _) in prev.nonces.iter().chain(&nonces) {
                    if let Some(&ix) = st.item_by_block.get(&bid)
                        && ix > 0 && ix < last
                        && !dirty_rows.contains(&ix)
                    {
                        dirty_rows.push(ix);
                    }
                }
            }
            let mut changed: Option<(usize, usize)> = None;
            let mut mark = |ix: usize| {
                changed = Some(match changed {
                    Some((lo, hi)) => (lo.min(ix), hi.max(ix)),
                    None => (ix, ix),
                });
            };
            st.item_base_keys[0] = header_key;
            if st.item_keys[0] != header_key {
                st.item_keys[0] = header_key;
                mark(0);
            }
            st.item_base_keys[last] = links;
            if st.item_keys[last] != links {
                st.item_keys[last] = links;
                mark(last);
            }
            for ix in dirty_rows {
                if let Some(base) = row_base_key(&core.doc.blocks, &st.items[ix], st.heading_orders, seed) {
                    st.item_base_keys[ix] = base;
                    let mut key = base;
                    for &(nid, nonce) in &nonces {
                        if st.item_by_block.get(&nid) == Some(&ix) {
                            key ^= nonce;
                        }
                    }
                    if st.item_keys[ix] != key {
                        st.item_keys[ix] = key;
                        mark(ix);
                    }
                }
            }
            #[cfg(debug_assertions)]
            check_items_invariants(&core.doc.blocks, st.items, st.item_keys, st.item_by_block, st.heading_orders, seed, &nonces);
            *st.items_synced = Some(ItemsSync {
                generation: core.generation,
                struct_gen: core.struct_gen,
                display_gen: core.display_gen,
                seed,
                nonces,
            });
            return (changed.map(|(lo, hi)| (lo..hi + 1, hi + 1 - lo)), None);
        }
    }

    if let Some(prev) = st.items_synced.as_ref()
        && prev.seed == seed
        && tight_blocks.is_empty()
        && st.items.len() >= 2
        && st.items.len() == st.item_keys.len()
        && st.items.len() == st.item_base_keys.len()
        && *st.heading_orders_gen == Some(prev.struct_gen)
        && let Some(ch) = core.changes_since(prev.generation)
        && !ch.headings
    {
        let gaps = gap_cache();
        let orders = &*st.heading_orders;
        let old_len = st.item_keys.len();
        let old_nonce_rows: Vec<usize> = prev
            .nonces
            .iter()
            .filter_map(|(bid, _)| st.item_by_block.get(bid).copied())
            .collect();
        if let Some(span) = fdl_core::editor::perf_trail::splice_rows(
            &core.doc.blocks,
            st.items,
            st.item_base_keys,
            st.item_tops,
            &ch,
            header_key,
            links,
            &|id| core.path(id),
            &|b| gaps.margins(b),
            &flattens,
            &|gap, depth, b| {
                let mut h = FxHasher::default();
                seed.hash(&mut h);
                gap.to_bits().hash(&mut h);
                depth.hash(&mut h);
                hash_block(b, orders, &mut h);
                h.finish()
            },
        ) {
            *st.heading_orders_gen = Some(core.struct_gen);
            let delta = span.new_end as isize - span.old_end as isize;
            st.item_by_block.retain(|_, ix| {
                if *ix >= span.start && *ix < span.old_end {
                    false
                } else {
                    if *ix >= span.old_end {
                        *ix = (*ix as isize + delta) as usize;
                    }
                    true
                }
            });
            for row_ix in span.start..span.new_end {
                if let Item::Block { path, .. } = &st.items[row_ix]
                    && let Some(b) = block_by_path(&core.doc.blocks, path)
                {
                    if flattens(b) {
                        st.item_by_block.insert(b.id, row_ix);
                    } else {
                        index_subtree(b, row_ix, st.item_by_block);
                    }
                }
            }
            let new_len = st.item_base_keys.len();
            let mut new_span: Vec<u64> = st.item_base_keys[span.start..span.new_end].to_vec();
            for &(nid, nonce) in &nonces {
                if let Some(&ix) = st.item_by_block.get(&nid)
                    && ix >= span.start
                    && ix < span.new_end
                {
                    new_span[ix - span.start] ^= nonce;
                }
            }
            let old_span = &st.item_keys[span.start..span.old_end];
            let pre = old_span.iter().zip(&new_span).take_while(|(a, b)| a == b).count();
            let room = old_span.len().min(new_span.len()) - pre;
            let suf = old_span.iter().rev().zip(new_span.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
            let mut diff_old: Option<(usize, usize)> = if pre < old_span.len() || old_span.len() != new_span.len() {
                Some((span.start + pre, span.old_end - suf))
            } else {
                None
            };
            let mut include_old = |old_ix: usize| {
                diff_old = Some(match diff_old {
                    Some((lo, hi)) => (lo.min(old_ix), hi.max(old_ix + 1)),
                    None => (old_ix, old_ix + 1),
                });
            };
            if st.item_keys[0] != header_key {
                st.item_keys[0] = header_key;
                include_old(0);
            }
            if st.item_keys[old_len - 1] != links {
                st.item_keys[old_len - 1] = links;
                include_old(old_len - 1);
            }
            st.item_keys.splice(span.start..span.old_end, new_span);
            let mut outside_rows: Vec<usize> = Vec::new();
            for old_ix in old_nonce_rows {
                let mapped = if old_ix < span.start {
                    Some(old_ix)
                } else if old_ix >= span.old_end {
                    Some((old_ix as isize + delta) as usize)
                } else {
                    None
                };
                if let Some(ix) = mapped
                    && ix > 0
                    && ix + 1 < new_len
                    && !outside_rows.contains(&ix)
                {
                    outside_rows.push(ix);
                }
            }
            for &(nid, _) in &nonces {
                if let Some(&ix) = st.item_by_block.get(&nid)
                    && (ix < span.start || ix >= span.new_end)
                    && ix > 0
                    && ix + 1 < new_len
                    && !outside_rows.contains(&ix)
                {
                    outside_rows.push(ix);
                }
            }
            for ix in outside_rows {
                let mut key = st.item_base_keys[ix];
                for &(nid, nonce) in &nonces {
                    if st.item_by_block.get(&nid) == Some(&ix) {
                        key ^= nonce;
                    }
                }
                if st.item_keys[ix] != key {
                    st.item_keys[ix] = key;
                    let old_ix = if ix < span.start { ix } else { (ix as isize - delta) as usize };
                    include_old(old_ix);
                }
            }
            let list_splice = diff_old.map(|(lo, old_hi)| {
                let suf_after = old_len - old_hi;
                let new_hi = new_len - suf_after;
                (lo..old_hi, new_hi - lo)
            });
            #[cfg(debug_assertions)]
            check_items_invariants(&core.doc.blocks, st.items, st.item_keys, st.item_by_block, st.heading_orders, seed, &nonces);
            *st.items_synced = Some(ItemsSync {
                generation: core.generation,
                struct_gen: core.struct_gen,
                display_gen: core.display_gen,
                seed,
                nonces,
            });
            return (list_splice, Some(span));
        }
    }

    if *st.heading_orders_gen != Some(core.struct_gen) {
        *st.heading_orders = core::heading_orders(&core.doc.blocks);
        *st.heading_orders_gen = Some(core.struct_gen);
    }
    let orders = &*st.heading_orders;
    let mut items = Vec::with_capacity(st.items.len().max(core.doc.blocks.len() + 2));
    items.push(Item::Header);
    let mut base_keys = Vec::with_capacity(items.capacity());
    base_keys.push(header_key);
    let mut by_block = std::mem::take(st.item_by_block);
    by_block.clear();
    fn rows(
        list: &[Block],
        orders: &rustc_hash::FxHashMap<BlockId, String>,
        tight: &rustc_hash::FxHashSet<BlockId>,
        path: &mut Vec<usize>,
        lead: f32,
        seed: u64,
        items: &mut Vec<Item>,
        keys: &mut Vec<u64>,
        by_block: &mut rustc_hash::FxHashMap<BlockId, usize>,
    ) {
        let vis = if path.is_empty() && !tight.is_empty() {
            visible_with_gaps_tight(list, TOP, tight)
        } else {
            visible_with_gaps(list, TOP)
        };
        for (n, (ix, gap)) in vis.into_iter().enumerate() {
            let gap = gap + if n == 0 { lead } else { 0. };
            path.push(ix);
            let mut h = FxHasher::default();
            seed.hash(&mut h);
            gap.to_bits().hash(&mut h);
            path.len().hash(&mut h);
            hash_block(&list[ix], orders, &mut h);
            let row_ix = items.len();
            items.push(Item::Block { path: path.clone(), gap });
            keys.push(h.finish());
            if flattens(&list[ix]) {
                by_block.insert(list[ix].id, row_ix);
                rows(&list[ix].children, orders, tight, path, 8., seed, items, keys, by_block);
            } else {
                index_subtree(&list[ix], row_ix, by_block);
            }
            path.pop();
        }
    }
    rows(&core.doc.blocks, orders, tight_blocks, &mut vec![], 0., seed, &mut items, &mut base_keys, &mut by_block);
    items.push(Item::Below);
    base_keys.push(links);
    let mut keys = base_keys.clone();
    for &(id, nonce) in &nonces {
        if let Some(&ix) = by_block.get(&id) {
            keys[ix] ^= nonce;
        }
    }

    let old = &*st.item_keys;
    let pre = old.iter().zip(&keys).take_while(|(a, b)| a == b).count();
    let splice = if pre < old.len() || old.len() != keys.len() {
        let room = old.len().min(keys.len()) - pre;
        let suf = old.iter().rev().zip(keys.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
        Some((pre..old.len() - suf, keys.len() - suf - pre))
    } else {
        None
    };
    *st.items = items;
    *st.item_keys = keys;
    *st.item_base_keys = base_keys;
    *st.item_tops = core.doc.blocks.iter().map(|b| b.id).collect();
    *st.item_by_block = by_block;
    #[cfg(debug_assertions)]
    check_items_invariants(&core.doc.blocks, st.items, st.item_keys, st.item_by_block, st.heading_orders, seed, &nonces);
    *st.items_synced = Some(ItemsSync {
        generation: core.generation,
        struct_gen: core.struct_gen,
        display_gen: core.display_gen,
        seed,
        nonces,
    });
    (splice, None)
}

fn sync_list_scroll(
    list: &ListState,
    list_splice: Option<(std::ops::Range<usize>, usize)>,
    item_count: usize,
    restore_top: &mut Option<(usize, f32)>,
    loading_more: bool,
) {
    if let Some((range, count)) = list_splice {
        let old_count = list.item_count();
        if old_count == 0 {
            list.reset(item_count);
        } else if count == range.len() && range.end <= old_count {
            list.remeasure_items(range);
        } else {
            let top = list.logical_scroll_top();
            let trailing_append = range.is_empty() && range.start + 1 == old_count && top.item_ix == range.start;
            list.splice(range.clone(), count);
            if range.contains(&top.item_ix) {
                list.scroll_to(match count {
                    0 => ListOffset { item_ix: range.start, offset_in_item: px(0.) },
                    _ => ListOffset { item_ix: top.item_ix.min(range.start + count - 1), offset_in_item: top.offset_in_item },
                });
            } else if trailing_append {
                list.scroll_to(ListOffset { item_ix: range.start, offset_in_item: top.offset_in_item });
            }
        }
    }
    if let Some((ix, y)) = *restore_top {
        let y = if y.is_finite() { y.max(0.) } else { 0. };
        if ix < item_count {
            *restore_top = None;
            list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(y) });
        } else if !loading_more {
            *restore_top = None;
            list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
        }
    }
}

impl Editor {
    fn sync_items(&mut self, focused: bool, cover_h: f32) {
        let mut h = FxHasher::default();
        let (content_bits, col_max_bits) = layout_seed_parts(&self.layout, self.column_max());
        let seed = (content_bits, col_max_bits, self.img.generation, crate::themes::generation(), &self.sub_pages, self.links.generation, crate::mermaid::generation(), self.embeds.summary_gen(), self.embedded);
        seed.hash(&mut h);
        let seed = h.finish();
        self.core.doc.title.text.len().hash(&mut h);
        self.core.doc.icon.is_some().hash(&mut h);
        self.core.doc.cover.as_ref().map(|_| cover_h.to_bits()).hash(&mut h);
        (self.info, crate::settings::doc_info(), crate::settings::doc_props()).hash(&mut h);
        (self.core.doc.props.as_deref(), self.props_ui.folded, self.props_ui.edit.is_some()).hash(&mut h);
        (crate::settings::title_mode(), self.title_hidden()).hash(&mut h);
        let mut header_key = h.finish();
        let links = self.links_key() ^ (self.below_h.to_bits() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ self.page_comments_key().rotate_left(17);
        let mut nonces = self.grid_overrides();
        nonces.extend(self.image_nonces(focused).into_iter().chain(self.button_nonce()).chain(self.diagram_nonce(focused)).chain(self.toc_nonces(focused)));
        let bars = self.place_cloud_bars();
        if bars != 0 {
            nonces.extend(self.cloud_place.at.keys().map(|id| (*id, bars)));
            if !self.cloud_place.head.is_empty() { header_key ^= bars; }
        }
        let mut fh = FxHasher::default();
        (self.core.display_gen, self.core.struct_gen, seed, header_key, links, &nonces).hash(&mut fh);
        let frame_key = fh.finish();
        self.cancel_pending_restore_if_scrolled();
        if self.items_key == Some(frame_key) {
            sync_list_scroll(&self.list, None, self.item_keys.len(), &mut self.restore_top, self.loading_more);
            return;
        }
        self.items_key = Some(frame_key);

        let prev_struct = self.items_synced.as_ref().map(|s| s.struct_gen);
        let mut state = ItemsState {
            items: &mut self.items,
            item_keys: &mut self.item_keys,
            item_base_keys: &mut self.item_base_keys,
            item_tops: &mut self.item_tops,
            item_by_block: &mut self.item_by_block,
            heading_orders: &mut self.heading_orders,
            heading_orders_gen: &mut self.heading_orders_gen,
            items_synced: &mut self.items_synced,
        };
        let (list_splice, row_span) = sync_items_state(&self.core, &self.tight_blocks, seed, header_key, links, nonces, &mut state);
        if let Some(span) = row_span {
            self.settle_catalogue_items(span);
        } else if prev_struct != Some(self.core.struct_gen) {
            self.sync_catalogue_items_from_map();
        }
        sync_list_scroll(&self.list, list_splice, self.item_keys.len(), &mut self.restore_top, self.loading_more);
    }

    pub(super) fn title_hidden(&self) -> bool {
        crate::settings::title_mode() == 2 && !self.core.doc.title.is_empty() && self.core.sel.head.block != TITLE
    }

    pub(super) fn item_of(&self, id: BlockId) -> Option<usize> {
        if id == TITLE {
            return Some(0);
        }
        if !self.item_by_block.is_empty() {
            return self.item_by_block.get(&id).copied();
        }
        super::grid::item_containing(&self.items, &self.core.doc.blocks, id)
    }

    fn render_item(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.items.get(ix).cloned() else { return div().into_any_element() };
        self.tables.row_at(ix);
        if let Item::Block { path, .. } = &item {
            let mut list = self.core.doc.blocks.as_slice();
            let mut b = None;
            for &i in path {
                b = list.get(i);
                list = b.map_or(&[][..], |b| b.children.as_slice());
            }
            if let Some(&top) = path.first() {
                let r = self.rendered_top.get().map_or((top, top), |(a, z)| (a.min(top), z.max(top)));
                self.rendered_top.set(Some(r));
            }
            let found = b.map(super::caption::captions_in).unwrap_or_default();
            if !found.is_empty() {
                self.ensure_captions(found, window, cx);
            }
        }
        let mut r = R {
            ed: self,
            units: self.frame.units.clone(),
            eqnos: self.frame.eqnos.clone(),
            focused: self.frame.focused,
            selected: self.frame.selected.clone(),
            targets: RefCell::new(vec![]),
            flat: None,
            cache: self.cache.clone(),
            bounds: self.block_bounds.clone(),
            ghost: false,
        };
        let mut cover = None;
        let content = match item {
            Item::Header => {
                if self.embedded {
                    div().pt(px(12.)).into_any_element()
                } else {
                let mut spec = TextSpec::body();
                spec.size = theme::title().size;
                spec.line_height = theme::title().line_height;
                spec.weight = FontWeight(theme::style().num("title.weight"));
                if let Some(c) = theme::style().color("title.color") { spec.color = c; }
                else if crate::theme::note_glass_active() && theme::style().color("page.color").is_none() { spec.color = crate::theme::Theme::text(); }
                let tf = theme::title_font();
                if tf != theme::body_font() { spec.font = Some(tf); }
                cover = self.cover_el(window, cx);
                let bars = self.cloud_bars_el(None, false, cx);
                if self.title_hidden() {
                    div().relative().group("doc-header").children(bars.map(|b| div().pt(px(16.)).child(b))).pt(px(if crate::settings::feishu() { 48. } else { 52. }))
                        .children(self.header_entries(cx)).children(self.doc_icon_el(cx).map(|ic| div().pb(px(8.)).child(ic)))
                        .children(self.props_el(cx))
                        .into_any_element()
                } else {
                    div()
                        .relative()
                        .group("doc-header")
                        .children(bars.map(|b| div().pt(px(16.)).child(b)))
                        .pt(px(if crate::settings::feishu() { 48. } else { 52. }))
                        .pb(px(if crate::settings::feishu() { 22. } else { 24. }))
                        .children(self.header_entries(cx))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .children(self.doc_icon_el(cx))
                                .child(div().flex_1().min_w_0().child(r.text_el(TITLE, &self.core.doc.title, spec, Align::Left, Some(crate::settings::text("请输入标题").into())))),
                        )
                        .children(self.info_row_el(cx))
                        .children(self.html_bar_el(cx))
                        .children(self.props_el(cx))
                        .into_any_element()
                }
                }
            }
            Item::Block { path, gap } => {
                let Some((&bi, outer)) = path.split_last() else { return div().into_any_element() };
                let mut list = self.core.doc.blocks.as_slice();
                let mut sel_depth = None;
                let mut dimmed = false;
                let mut glide = None;
                let mut bgs = vec![];
                let mut indents = vec![(0usize, 0usize)];
                for (d, &i) in outer.iter().enumerate() {
                    let Some(b) = list.get(i) else { return div().into_any_element() };
                    let (l, rt) = *indents.last().unwrap();
                    indents.push(if block_rtl(b) { (l, rt + 1) } else { (l + 1, rt) });
                    if sel_depth.is_none() && r.selected.contains(&b.id) {
                        sel_depth = Some(d);
                    }
                    if let Some(fill) = b.bg.as_ref().filter(|_| b.kind.takes_bg()).and_then(|c| theme::block_bg(&c.0)) {
                        bgs.push((d, fill));
                    }
                    dimmed |= self.is_dragged(b.id);
                    if glide.is_none() && self.gliding(b.id) {
                        glide = Some(b.id);
                    }
                    list = &b.children;
                }
                let Some(b) = list.get(bi) else { return div().into_any_element() };
                let depth = outer.len();
                let (ltr_d, rtl_d) = indents[depth];
                if let Some(fill) = self.mark_fill(b.id) { bgs.push((depth, fill)) }
                r.flat = flattens(b).then_some(b.id);
                let ends = |d: usize| !matches!(self.items.get(ix + 1), Some(Item::Block { path: next, .. }) if next.starts_with(&path[..=d]));
                let last = sel_depth.is_some_and(ends);
                let shift = self.drawn_shift(Flow::Rows, ix, glide.unwrap_or(b.id));
                let row = div()
                    .relative()
                    .pt(px(gap))
                    .pl(px(25. * ltr_d as f32))
                    .when(rtl_d > 0, |d| d.pr(px(25. * rtl_d as f32)))
                    .when(dimmed, |d| d.opacity(0.))
                    .children(bgs.into_iter().map(|(d, fill)| {
                        let (bl, br) = indents[d];
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(25. * bl as f32 - 2.))
                            .right(px(25. * br as f32 - 2.))
                            .when(ends(d), |e| e.rounded_b(px(3.)))
                            .bg(fill)
                    }))
                    .child(r.block(b, list, bi, Env { depth, root: depth == 0, width: self.layout.content - 25. * depth as f32, ..TOP }, cx))
                    .when_some(sel_depth, |d, sd| {
                        let (sl, sr) = indents[sd];
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(25. * sl as f32 - 2.))
                                .right(px(25. * sr as f32 - 2.))
                                .when(last, |d| d.rounded_b(px(self.block_tint().1)))
                                .bg(self.block_tint().0),
                        )
                    });
                if self.drag_fx_moving() {
                    window.request_animation_frame();
                }
                let (over, under) = (self.cloud_bars_el(Some(b.id), false, cx), self.cloud_bars_el(Some(b.id), true, cx));
                if over.is_none() && under.is_none() { Shift::wrap(row, shift) } else {
                    let left = 25. * depth as f32;
                    div().w_full().children(over.map(|o| div().pt(px(gap)).pl(px(left)).child(o))).child(Shift::wrap(row, shift)).children(under.map(|u| div().pl(px(left)).child(u))).into_any_element()
                }
            }
            Item::Below => div()
                .id("below")
                .w_full()
                .children(self.page_comments(window, cx))
                .children(self.refs_list(window, cx))
                .child(div().h(px(self.below_h)).w_full().relative().child({ let end = self.cm.end.clone(); canvas(move |b, _, _| end.set(Some(b.top())), |_, _, _, _| {}).absolute().size_full() }))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::on_click_below))
                .into_any_element(),
        };
        let targets = r.targets.into_inner();
        self.handle_targets.extend(targets);
        self.spell_kick(cx);
        let a = self.item_opacity(ix);
        let top = self.tables.row_top.clone();
        let padded = div().w_full().when(a < 1., |d| d.opacity(a))
            .when(matches!(self.items.get(ix), Some(Item::Block { .. })), |d| d.child(canvas(move |b, _, _| top.set(Some(b.top())), |_, _, _, _| {}).absolute().top_0().left_0()))
            .child(div().ml(px(self.layout.ml)).w(px(self.layout.content)).child(content));
        match cover {
            Some(c) => div().w_full().child(c).child(padded).into_any_element(),
            None => padded.into_any_element(),
        }
    }

    pub(super) fn typewriter_on(&self) -> bool {
        crate::settings::typewriter() && !self.read_only && self.marked_range().is_none() && !self.dragging
            && self.core.block_sel.is_none() && self.core.sel.is_collapsed()
    }

    pub fn start_zoom(&mut self, pt: f32, next: f32) {
        let (hold, pin) = match self.zoom_anim { Some(a) => (a.hold, a.pin), None => (self.zoom_hold(), None) };
        let pin = pin.or_else(|| self.zoom_pin(hold?));
        let now = self.zoom_anim.map_or(pt, |a| a.now);
        self.zoom_anim = Some(ZoomAnim { from: now, to: next, now, start: web_time::Instant::now(), hold, pin });
    }

    fn zoom_hold(&self) -> Option<Reveal> {
        let view = self.list.viewport_bounds();
        let h = self.core.sel.head;
        let at = self.cache.borrow().get(&h.block).map(|l| l.position_for(h.offset).y);
        if let Some(y) = at.filter(|y| *y >= view.top() && *y < view.bottom()) && self.core.block_sel.is_none() {
            return Some(if self.typewriter_on() { Reveal::Caret } else { Reveal::At(f32::from(y - view.top())) });
        }
        let mid = view.center().y;
        let bounds = self.block_bounds.borrow();
        let (id, b) = bounds.iter().filter(|(_, b)| b.top() <= mid && b.bottom() > mid).min_by(|a, b| f32::from(a.1.size.height).total_cmp(&f32::from(b.1.size.height)))
            .or_else(|| bounds.iter().min_by(|a, b| f32::from((a.1.center().y - mid).abs()).total_cmp(&f32::from((b.1.center().y - mid).abs()))))?;
        let share = if b.size.height > px(0.) { f32::from(mid - b.top()) / f32::from(b.size.height) } else { 0. };
        Some(Reveal::Keep(*id, share, f32::from(mid - view.top())))
    }

    fn zoom_pin(&self, hold: Reveal) -> Option<(usize, f32, f32)> {
        let view = self.list.viewport_bounds();
        let (block, y) = match hold {
            Reveal::At(y) => (self.core.sel.head.block, y),
            Reveal::Keep(id, _, y) => (id, y),
            _ => return None,
        };
        let ix = self.item_of(block)?;
        let Some(Item::Block { path, gap }) = self.items.get(ix) else { return None };
        let mut list = self.core.doc.blocks.as_slice();
        let mut row = None;
        for &i in path { row = list.get(i); list = row.map_or(&[][..], |b| b.children.as_slice()); }
        let b = self.block_bounds.borrow().get(&row?.id).copied()?;
        let (top, h) = (f32::from(b.top() - view.top()) - gap, f32::from(b.size.height) + gap);
        (h > 0.).then_some((ix, (y - top) / h, y))
    }

    fn tick_zoom(&mut self, window: &mut Window) {
        let Some(mut a) = self.zoom_anim else { return };
        let t = (a.start.elapsed().as_secs_f32() / ZOOM_SECS).min(1.);
        let pt = if t >= 1. { a.to } else { a.from + (a.to - a.from) * (1. - (1. - t).powi(3)) };
        crate::themes::set_doc_live(if t >= 1. { 0. } else { pt });
        if pt != a.now {
            match a.pin {
                Some((ix, share, y)) => self.list.keep_at(ix, share, px(y)),
                None => {
                    let top = self.list.logical_scroll_top();
                    self.list.scroll_to(ListOffset { item_ix: top.item_ix, offset_in_item: top.offset_in_item * (pt / a.now) });
                }
            }
        }
        a.now = pt;
        if let Some(r) = a.hold {
            self.reveal = Some((r, 0));
            self.tw_snap = matches!(r, Reveal::Caret);
        }
        self.zoom_anim = (t < 1.).then_some(a);
        window.request_animation_frame();
    }

    pub(super) fn take_zoom_steps(&mut self, amount: f32) -> Vec<bool> {
        if self.has_lightbox() || self.board_open() || self.cropping() || amount == 0. {
            self.zoom_acc = 0.;
            return vec![];
        }
        if amount.signum() != self.zoom_acc.signum() { self.zoom_acc = 0.; }
        self.zoom_acc += amount;
        let mut out = vec![];
        while self.zoom_acc.abs() >= 1. {
            out.push(self.zoom_acc > 0.);
            self.zoom_acc -= self.zoom_acc.signum();
        }
        out
    }

    pub fn show_zoom_badge(&mut self, pct: u32, cx: &mut Context<Self>) {
        self.zoom_badge = Some((pct, web_time::Instant::now()));
        cx.notify();
    }

    #[cfg(feature = "devtools")]
    pub fn caret_probe(&self) -> Option<(f32, f32, f32)> {
        let h = self.core.sel.head;
        let view = self.list.viewport_bounds();
        let y = self.cache.borrow().get(&h.block).map(|l| l.position_for(h.offset).y + l.line_height / 2.)?;
        Some((f32::from(y - view.top()), f32::from(view.size.height), f32::from(view.top())))
    }

    #[cfg(feature = "devtools")]
    pub fn sel_probe(&self) -> String {
        let h = self.core.sel.head;
        let unit = self.core.units().iter().position(|u| u.id == h.block).map_or(-1, |i| i as i64);
        let at = self.cache.borrow().get(&h.block).map(|l| l.position_for(h.offset)).map_or((-1., -1.), |p| (f32::from(p.x), f32::from(p.y)));
        let next: String = self.core.text_of(h.block).map(|t| t.text[h.offset.min(t.len())..].chars().take(6).collect()).unwrap_or_default();
        format!("unit {unit} off {} x {:.1} y {:.1} goal {:?} next {next:?}", h.offset, at.0, at.1, self.goal_x.map(f32::from))
    }

    fn lit_rows(&self) -> Option<(usize, usize)> {
        if !crate::settings::paragraph_focus() || self.read_only { return None }
        let (a, b) = match self.core.block_sel {
            Some(s) => (s.anchor, s.head),
            None => (self.core.sel.anchor.block, self.core.sel.head.block),
        };
        let (a, b) = (self.item_of(a)?, self.item_of(b)?);
        Some((a.min(b), a.max(b)))
    }

    fn item_opacity(&self, ix: usize) -> f32 {
        let Some(now) = self.lit else { return 1. };
        let at = |r: (usize, usize)| if (r.0..=r.1).contains(&ix) { 1. } else { FOCUS_DIM };
        match self.lit_fade {
            Some((before, t0)) => {
                let k = (t0.elapsed().as_secs_f32() / FOCUS_FADE).min(1.);
                let (from, to) = (at(before), at(now));
                from + (to - from) * (1. - (1. - k).powi(3))
            }
            None => at(now),
        }
    }

    fn sync_lit(&mut self, window: &mut Window) {
        const ALL: (usize, usize) = (0, usize::MAX);
        let (to, from) = (self.lit_rows().unwrap_or(ALL), self.lit.unwrap_or(ALL));
        if to != from {
            self.lit_fade = crate::settings::motion_high().then(|| (from, web_time::Instant::now()));
            self.lit = Some(to);
        }
        if let Some((_, t0)) = self.lit_fade {
            if t0.elapsed().as_secs_f32() < FOCUS_FADE { window.request_animation_frame(); return }
            self.lit_fade = None;
        }
        if self.lit == Some(ALL) { self.lit = None }
    }

    fn below_height(&self) -> f32 {
        if self.embedded {
            return 24.;
        }
        let half = f32::from(self.list.viewport_bounds().size.height) * TYPEWRITER_LINE;
        if crate::settings::typewriter() && !self.read_only { 200f32.max((half / 8.).ceil() * 8.) } else { 200. }.max(self.cm.room)
    }

    pub(super) fn reveal_block(&self) -> Option<BlockId> {
        match self.reveal?.0 {
            Reveal::Caret | Reveal::At(_) => Some(self.core.block_sel.map_or(self.core.sel.head.block, |b| b.head)),
            Reveal::Find(p) => Some(p.block),
            Reveal::Block(id) | Reveal::Keep(id, ..) => Some(id),
        }
    }

    pub(super) fn height_seed(&self) -> impl Hash {
        (self.img.generation, crate::themes::generation(), self.links.generation, crate::mermaid::generation())
    }

    fn apply_reveal(&mut self, window: &mut Window) {
        let Some((req, tries)) = self.reveal.take() else { return };
        let view = self.list.viewport_bounds();
        let caret_rect = |p: Pos| {
            self.cache.borrow().get(&p.block).map(|l| {
                let at = if self.caret_row_end == Some((p.block, p.offset)) {
                    l.position_at_row_end(p.offset)
                } else {
                    l.position_for(p.offset)
                };
                Bounds::new(at, size(px(2.), l.line_height))
            })
        };
        let (block, target) = match req {
            Reveal::Caret | Reveal::At(_) => match self.core.block_sel {
                Some(b) => (b.head, self.block_bounds.borrow().get(&b.head).copied()),
                None => {
                    let h = self.core.sel.head;
                    (h.block, caret_rect(h).or_else(|| self.img.boxes.borrow().get(&h.block).copied()))
                }
            },
            Reveal::Find(p) => (p.block, caret_rect(p)),
            Reveal::Block(id) | Reveal::Keep(id, ..) => (id, self.block_bounds.borrow().get(&id).copied()),
        };
        let Some(t) = target else {
            if tries < 6
                && let Some(ix) = self.item_of(block)
            {
                let cur_top_ix = self.list.logical_scroll_top().item_ix;
                let target_ix = offscreen_scroll_target(req, ix, cur_top_ix, f32::from(view.size.height), tries);
                self.list.scroll_to(ListOffset { item_ix: target_ix, offset_in_item: px(0.) });
                self.reveal = Some((req, tries + 1));
                self.tw_snap = true;
                window.request_animation_frame();
            }
            return;
        };
        let margin = px(40.);
        let tw = matches!(req, Reveal::Caret) && self.typewriter_on() && t.size.height <= view.size.height - margin * 2.;
        let d = match req {
            Reveal::Caret if tw => {
                let d = t.center().y - (view.top() + view.size.height * TYPEWRITER_LINE);
                if d.abs() < px(1.) { px(0.) } else { d }
            }
            Reveal::Caret if t.top() < view.top() + margin => t.top() - (view.top() + margin),
            Reveal::Caret if t.bottom() > view.bottom() - margin => {
                (t.bottom() - (view.bottom() - margin)).min(t.top() - view.top() - margin)
            }
            Reveal::Caret => px(0.),
            Reveal::At(y) => t.top() - (view.top() + px(y)),
            Reveal::Keep(_, share, y) => t.top() + t.size.height * share - (view.top() + px(y)),
            Reveal::Find(_) if crate::settings::typewriter() && !self.read_only => t.center().y - (view.top() + view.size.height * TYPEWRITER_LINE),
            Reveal::Find(_) if t.top() >= view.top() + px(250.) && t.bottom() <= view.bottom() - margin => px(0.),
            Reveal::Find(_) => t.top() - (view.top() + view.size.height / 2.),
            Reveal::Block(_) => t.top() - view.top() - px(24.),
        };
        let at = self.list.scroll_px_offset_for_scrollbar().y;
        let still = self.glide.map_or(0, |(_, before, n)| if (at - before).abs() < px(0.25) { n + 1 } else { 0 });
        let held = tw && still >= 3;
        if matches!(req, Reveal::Caret) { self.tw_centred = tw; }
        let snap = std::mem::take(&mut self.tw_snap);
        if d == px(0.) || held {
            self.glide = None;
        } else {
            let step = match tw && crate::settings::motion_high() && !snap && d.abs() <= view.size.height {
                true => {
                    let dt = self.glide.map_or(1. / 60., |(t, _, _)| t.elapsed().as_secs_f32().min(0.05));
                    let s = d * (1. - (-dt / 0.06).exp());
                    if s.abs() < px(1.) { d } else { s }
                }
                false => d,
            };
            self.list.scroll_by(step);
            self.glide = (step != d).then(|| (web_time::Instant::now(), at, still));
            if self.glide.is_some() { self.reveal = Some((req, 0)); }
            window.request_animation_frame();
        }
        if !matches!(req, Reveal::Block(_))
            && let Some((scroll, _)) = self.code_hscroll.borrow().get(&block)
        {
            let (b, off, max) = (scroll.bounds(), scroll.offset(), scroll.max_offset().x);
            if let Some(next_x) = code_hscroll_reveal_x(
                f32::from(t.left()),
                f32::from(t.right()),
                f32::from(b.left()),
                f32::from(b.right()),
                f32::from(off.x),
                f32::from(max),
            ) {
                scroll.set_offset(point(px(next_x), off.y));
                window.request_animation_frame();
            }
        }
    }

    fn render_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_marked();
        self.sync_crop(window, cx);
        self.tick_image_ui(window, cx);
        self.tick_props_ui(window, cx);
        let overlays = self.render_overlays(window, cx);
        let comments = self.comment_layer(window, cx);
        let lightbox = self.lightbox_el(window, cx);
        let board = self.board_el();
        self.sync_tables(window, cx);
        self.sync_embeds(window, cx);
        let probes = std::mem::take(&mut *self.probes.borrow_mut());
        let origin0 = self.content_origin.get();
        let zoom_badge = self.zoom_badge_el(window);
        let place = self.place_el(cx);
        let marquee = self.marquee_box().map(|b| {
            let o = self.rel(b.origin);
            div().absolute().left(o.x).top(o.y).w(b.size.width).h(b.size.height).rounded(px(2.)).bg(Theme::block_selected().opacity(0.5)).border_1().border_color(Theme::block_selected())
        });
        let find_box = self.find_box(window, cx);
        self.tick_zoom(window);
        self.caret_glide.frame();
        if std::mem::take(&mut self.autoscroll) && self.reveal.is_none() {
            self.reveal = Some((Reveal::Caret, 0));
        }
        let size = window.viewport_size();
        if self.tw_size.replace(size).is_some_and(|was| was != size) && self.tw_centred && self.typewriter_on() && self.reveal.is_none() {
            self.reveal = Some((Reveal::Caret, 0));
            self.tw_snap = true;
        }
        let viewport = self.list.viewport_bounds();
        self.hover_clipped = self
            .hover
            .and_then(|id| self.block_bounds.borrow().get(&id).copied().map(|b| (id, b)))
            .is_some_and(|(id, b)| {
                let outline = self.cat_rect.get();
                let handle = if matches!(self.core.kind_of(id), Some(BlockKind::Table(_))) {
                    Bounds::new(point(b.left() - px(44.5), b.top() - px(29.5)), gpui::size(px(42.), px(26.)))
                } else {
                    let add = self.is_empty_line(id);
                    let top = match (self.core.kind_of(id), self.cache.borrow().get(&id)) {
                        (Some(BlockKind::Code { .. }), _) => b.top() + px(3.),
                        (_, Some(l)) => l.position_for(0).y + (l.line_height - px(26.)) / 2.,
                        _ => b.top() + (px(26.).min(b.size.height) - px(26.)) / 2.,
                    };
                    Bounds::new(point(b.left() + px(self.handle_dx(id, add)), top), gpui::size(px(self.handle_w(id, add)), px(26.)))
                };
                let reach = Bounds::from_corners(point(b.left() - px(62.), b.top()), point(b.left(), b.top() + px(26.)));
                let floating_hit = self.layout.cat == super::catalogue::CatMode::Forced && outline.is_some_and(|c| c.intersects(&reach));
                b.top() < viewport.top()
                    || b.top() + px(26.) > viewport.bottom()
                    || super::catalogue::handle_occludes_outline(handle, outline)
                    || floating_hit
            });
        self.code_rows = code_rows(&self.cache.borrow());
        self.update_catalogue(window, cx);
        let catalogue = self.render_catalogue(window, cx);
        self.table_autoscroll(window);
        self.block_autoscroll(window);
        self.tick_drag_fx(window);
        self.text_autoscroll(window, cx);
        self.tick_drop_flash(window);
        if let Some((_, t0)) = self.fold_anim {
            if t0.elapsed().as_secs_f32() >= 0.2 {
                self.fold_anim = None;
            }
            window.request_animation_frame();
        }
        self.cache.borrow_mut().clear();
        self.block_bounds.borrow_mut().clear();
        self.cm.end.set(None);
        self.rendered_top.set(None);
        self.tables.geo.borrow_mut().clear();
        self.tables.page = (self.list.logical_scroll_top(), f32::from(self.list.viewport_bounds().size.height).max(f32::from(window.viewport_size().height)));
        self.tables.row_top.set(None);
        self.tables.stuck.borrow_mut().clear();
        self.img.boxes.borrow_mut().clear();

        if self.tick_grid_animations() {
            window.request_animation_frame();
        }
        let focused = self.focus.is_focused(window);
        let active = window.is_window_active();
        if (!focused || (self.which_key.2 && !active)) && (self.which_key.0 || self.which_key.1.is_some()) { self.which_key.0 = false; self.which_key.1 = None; }
        self.which_key.2 = active;
        self.below_h = self.below_height();
        self.sync_items(focused, super::cover::cover_height(window));
        self.note_scroll_changed(cx);
        self.sync_lit(window);
        let sgen = self.core.struct_gen;
        let eqgen = self.core.eq_gen;
        let units = if self.frame.struct_gen == Some(sgen) {
            self.frame.units.clone()
        } else {
            Rc::new(self.core.units())
        };
        let eqnos = if self.frame.eq_gen == Some(eqgen) {
            self.frame.eqnos.clone()
        } else {
            Rc::new(equation_numbers(&self.core.doc))
        };
        let selected = if self.core.block_sel.is_none() {
            if self.frame.sel.is_none() { self.frame.selected.clone() } else { Rc::default() }
        } else if self.frame.sel_gen == Some(sgen) && self.frame.sel == self.core.block_sel {
            self.frame.selected.clone()
        } else {
            Rc::new(self.core.block_sel_ids().into_iter().collect())
        };
        self.frame = Frame { struct_gen: Some(sgen), eq_gen: Some(eqgen), sel_gen: Some(sgen), units, eqnos, selected, sel: self.core.block_sel, focused };
        self.handle_targets.clear();

        let entity = cx.entity();
        let focus = self.focus.clone();
        let dragging = self.dragging;
        let col_dragging = self.col_drag.is_some();
        let col_overlay = self.col_drag_overlay();
        let embed_dragging = self.embeds.height_drag.is_some();
        let embed_overlay = self.embed_drag_overlay();
        let table_dragging = self.tables.drag.is_some();
        let table_overlay = self.table_drag_overlay();
        let block_dragging = self.block_drag.is_some();
        let block_overlay = self.block_drag_overlay(cx);
        let image_dragging = self.resizing_image() || self.crop_dragging();
        let cover_grab = self.cover_grabbed();
        let image_layer = self.image_drag_layer();
        let file_line = self.file_drop_line();
        let pointer_hidden = self.pointer_hidden;
        let read_only = self.read_only;
        let takes_text = !read_only && self.vim_accepts_text();
        let ime_off = focused && self.vim_wants_ime_off(cx);
        let vim_keys = !read_only && !takes_text;
        let vim_corner = (focused && !self.history_drawer && self.vim_enabled()).then(|| {
            div().absolute().bottom(px(12.)).right(px(34.)).flex().flex_col().items_end().gap(px(6.))
                .children(self.render_which_key()).children(self.render_vim_badge())
        });
        let flash = self.render_flash_overlay(cx);
        let origin = self.content_origin.clone();
        let pane0 = self.pane_size();
        let link_rects = self.pointer_rects();
        let (drawn, pages, embed_scroll_y) = (self.cm.drawn.clone(), self.list.clone(), self.embed_scroll_y.clone());
        let root_canvas = canvas(
            move |b, window, _| {
                origin.set(b.origin);
                let sy = pages.scroll_px_offset_for_scrollbar().y.as_f32();
                drawn.set(sy);
                embed_scroll_y.set(sy);
                link_rects.into_iter().map(|r| window.insert_hitbox(r, HitboxBehavior::Normal)).collect::<Vec<_>>()
            },
            move |bounds, link_hitboxes, window, cx| {
                if takes_text {
                    window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                }
                window.set_ime_active(!(ime_off && window.is_window_active()));
                for h in &link_hitboxes {
                    window.set_cursor_style(CursorStyle::PointingHand, h);
                }
                {
                    let ed = entity.read(cx);
                    let stale = ed.content_origin.get() != origin0
                        || bounds.size != pane0
                        || probes.iter().any(|(p, v)| ed.probe(*p) != *v)
                        || code_rows(&ed.cache.borrow()) != ed.code_rows;
                    if stale {
                        let e = entity.clone();
                        window.on_next_frame(move |_, cx| e.update(cx, |_, cx| cx.notify()));
                    }
                }
                if pointer_hidden {
                    crate::devtools::hide_cursor(cx);
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                ed.pointer_hidden = false;
                                cx.notify();
                            });
                        }
                    });
                }
                if dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| match ev.pressed_button {
                                Some(MouseButton::Left) => ed.drag_to(ev.position, cx),
                                _ => ed.end_drag(None, window, cx),
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_drag(Some(ev.position), window, cx));
                        }
                    });
                }
                if col_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| match ev.pressed_button {
                                Some(MouseButton::Left) => ed.col_drag_to(ev.position.x, cx),
                                _ => ed.end_col_drag(window, cx),
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_col_drag(window, cx));
                        }
                    });
                }
                if embed_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| match ev.pressed_button {
                                Some(MouseButton::Left) => ed.embed_height_drag_to(f32::from(ev.position.y), cx),
                                _ => ed.end_embed_height_drag(window, cx),
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_embed_height_drag(window, cx));
                        }
                    });
                }
                if table_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.table_drag_move(ev.position, ev.pressed_button == Some(MouseButton::Left), window, cx));
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_table_drag(window, cx));
                        }
                    });
                }
                if block_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.block_drag_move(ev.position, ev.pressed_button == Some(MouseButton::Left), window, cx));
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_block_drag(Some(ev.position), window, cx));
                        }
                    });
                }
                if cover_grab {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| match ev.pressed_button {
                                Some(MouseButton::Left) => ed.cover_drag_to(ev.position, cx),
                                _ => ed.end_cover_grab(cx),
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| ed.end_cover_grab(cx));
                        }
                    });
                }
                if image_dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| match ev.pressed_button {
                                Some(MouseButton::Left) if ed.resizing_image() => ed.resize_to(ev.position.x, cx),
                                Some(MouseButton::Left) => ed.crop_drag_to(ev.position, ev.modifiers.shift, cx),
                                _ => {
                                    ed.end_resize(cx);
                                    ed.end_crop_drag(cx);
                                }
                            });
                        }
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            e.update(cx, |ed, cx| {
                                ed.end_resize(cx);
                                ed.end_crop_drag(cx);
                            });
                        }
                    });
                }
                entity.update(cx, |ed, cx| {
                    ed.start_downloads(cx);
                    ed.start_thumbs(cx);
                    if ed.update_active() {
                        cx.spawn(async |this, cx| this.update(cx, |_, cx| cx.notify())).detach();
                    }
                    ed.apply_reveal(window);
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let root = div()
            .key_context(if read_only { "EditorRO" } else if vim_keys { "EditorVim" } else { "Editor" })
            .on_key_down(cx.listener(|ed, ev: &KeyDownEvent, window, cx| {
                if ed.read_only {
                    if ed.focus.is_focused(window) { ed.read_only_key(ev, cx); }
                } else {
                    ed.handle_vim_key(ev, window, cx);
                }
            }))
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .font_family(theme::ui_family())
            .text_color(if crate::theme::note_glass_active() && theme::style().color("page.color").is_none() { crate::theme::Theme::text() } else { Theme::text() })
            .on_mouse_move(cx.listener(Self::on_hover_move))
            .on_scroll(cx.listener(|ed, _: &ScrollEvent, _, cx| {
                ed.wheel_stops_glide();
                if ed.embedded {
                    let cur = f32::from(ed.list.scroll_px_offset_for_scrollbar().y);
                    let prev = ed.embed_scroll_y.replace(cur);
                    if (cur - prev).abs() > 0.01 {
                        cx.stop_propagation();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|ed, ev: &MouseUpEvent, window, cx| {
                    ed.end_resize(cx);
                    ed.end_crop_drag(cx);
                    ed.end_col_drag(window, cx);
                    ed.end_embed_height_drag(window, cx);
                    ed.end_table_drag(window, cx);
                    ed.end_block_drag(Some(ev.position), window, cx);
                    ed.button_release(ev.position, cx);
                    ed.gap_release(ev.position, window, cx);
                    ed.end_drag(Some(ev.position), window, cx);
                }),
            );
        let ed_pinch = cx.entity().downgrade();
        let selection = if window.is_a11y_active() && focused && active {
            self.accessible_selection()
        } else {
            None
        };
        self.register_actions(root, cx)
            .id("editor-document")
            .role(gpui::accesskit::Role::MultilineTextInput)
            .a11y_synthetic_children(move |tree| {
                if let Some(text) = selection {
                    expose_selection(tree, text);
                }
            })
            .child(
                div()
                    .id("editor-page")
                    .relative()
                    .size_full()
                    .font_family(theme::DOC_UI_FONT)
                    .cursor(if self.format_painter.is_some() { CursorStyle::PointingHand } else { CursorStyle::IBeam })
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_click))
                    .on_hover(cx.listener(|ed, on: &bool, window, cx| if !*on { ed.hover_left(window.mouse_position(), cx) }))
                    .on_drag_move(cx.listener(Self::file_drag_move))
                    .on_drop(cx.listener(Self::drop_files))
                    .child(list(self.list.clone(), cx.processor(Self::render_item)).size_full())
                    .child(crate::zoom::pinch_area(move |ev, window, cx| {
                        const PINCH_STEP: f32 = 0.08;
                        let steps = ed_pinch.update(cx, |ed, _| ed.take_zoom_steps(ev.delta / PINCH_STEP)).unwrap_or_default();
                        if steps.is_empty() { return }
                        if let Some(ws) = window.root::<crate::app::Workspace>().flatten() {
                            ws.update(cx, |w, cx| for up in steps { w.zoom_doc(Some(up), cx); });
                        } else {
                            for up in steps {
                                if up { window.dispatch_action(Box::new(crate::zoom::ZoomInText), cx) }
                                else { window.dispatch_action(Box::new(crate::zoom::ZoomOutText), cx) }
                            }
                        }
                    })),
            )
            .children(comments)
            .child(self.page_scrollbar())
            .children(file_line)
            .children(catalogue)
            .children(overlays)
            .children(col_overlay)
            .children(embed_overlay)
            .children(table_overlay)
            .children(block_overlay)
            .children(image_layer)
            .children(flash)
            .children(if zoom_badge.is_some() { None } else { vim_corner })
            .children(zoom_badge)
            .children(place)
            .children(marquee)
            .children(find_box)
            .children(lightbox)
            .children(board)
            .child(root_canvas)
    }
}

fn expose_selection(tree: &mut gpui::A11ySubtreeBuilder, text: String) {
    use gpui::accesskit::{Node, Role, TextPosition, TextSelection};
    use unicode_segmentation::UnicodeSegmentation;
    if text.is_empty() { return }
    let node = tree.synthetic_node_id("selection");
    let mut run = Node::new(Role::TextRun);
    let mut lengths = Vec::new();
    for g in text.graphemes(true) {
        if let Ok(len) = u8::try_from(g.len()) {
            lengths.push(len);
        } else {
            lengths.extend(g.chars().map(|c| c.len_utf8() as u8));
        }
    }
    let count = lengths.len();
    run.set_character_lengths(lengths);
    run.set_value(text);
    if tree.push_child(node, run) {
        tree.parent_node().set_text_selection(TextSelection {
            anchor: TextPosition { node, character_index: 0 },
            focus: TextPosition { node, character_index: count },
        });
    }
}

pub(super) fn code_hscroll_reveal_x(
    caret_left: f32,
    caret_right: f32,
    view_left: f32,
    view_right: f32,
    offset_x: f32,
    max_x: f32,
) -> Option<f32> {
    let width = view_right - view_left;
    if width <= 0. || max_x <= 0. {
        return None;
    }
    let pad = 16f32.min(width / 3.);
    let dx = if caret_left < view_left + pad {
        view_left + pad - caret_left
    } else if caret_right > view_right - pad {
        view_right - pad - caret_right
    } else {
        0.
    };
    if dx == 0. {
        return None;
    }
    let next = (offset_x + dx).clamp(-max_x, 0.);
    ((next - offset_x).abs() > 0.01).then_some(next)
}

fn code_rows(cache: &HashMap<BlockId, super::text::TextLayout>) -> HashMap<BlockId, Vec<usize>> {
    cache.iter().filter(|(_, l)| l.mono).map(|(id, l)| (*id, l.rows_per_line())).collect()
}

fn block_probe(b: &Block, ghost: bool) -> Option<AnyElement> {
    if ghost || crate::devtools::anchor_probe("").is_none() { return None }
    crate::devtools::anchor_probe(format!("block {}", b.text.text.chars().take(12).collect::<String>()))
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { crate::hotpatch::call(|| self.render_whole(window, cx)) }
}

impl Editor {
    fn render_whole(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(feature = "devtools")]
        let t0 = web_time::Instant::now();
        if self.board_open() {
            if std::mem::take(&mut self.board_theme_dirty) && let Some(b) = self.board_view() {
                b.update(cx, |b, cx| b.refresh_chrome(cx));
            }
            if self.focus.is_focused(window) && let Some(b) = self.board_view() { b.update(cx, |b, cx| b.focus(window, cx)); }
            return div().size_full().children(self.board_el()).into_any_element();
        }
        if self.custom_pick.is_some() && !matches!(self.menu, Some(Menu::Color | Menu::Block { sub: Some(super::view::BlockSub::Color), .. })) {
            self.custom_pick = None;
            if self.color_field.focus_handle(cx).is_focused(window) { window.focus(&self.focus, cx); }
        }
        if self.table_open() { return div().size_full().children(self.table_el()).into_any_element(); }
        let editing = self.captions.iter()
            .find(|(_, (f, _))| f.read(cx).focus_handle(cx).is_focused(window))
            .map(|(id, _)| *id);
        self.caption_editing = (!self.read_only).then_some(editing).flatten();
        if let Some((o, seen)) = self.tables.caption_open {
            if editing == Some(o) { self.tables.caption_open = Some((o, true)) } else if seen { self.tables.caption_open = None }
        }
        let el = self.render_editor(window, cx).into_any_element();
        #[cfg(feature = "devtools")]
        crate::devtools::RENDER_NS.fetch_add(t0.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        el
    }
}

impl Editor {
    pub(super) fn mark_fill(&self, id: BlockId) -> Option<Hsla> {
        use fdl_core::changes::Change;
        let focused = self.diff_focus == Some(id);
        Some(match self.diff_marks.as_ref()?.get(&id)? {
            Change::Added => crate::design::alpha(crate::design::color::success(), if focused { 0.18 } else { 0.10 }),
            Change::Changed => crate::design::alpha(crate::design::color::warning(), if focused { 0.20 } else { 0.12 }),
        })
    }

    fn zoom_badge_el(&self, window: &mut Window) -> Option<AnyElement> {
        let (pct, t0) = self.zoom_badge.as_ref()?;
        let e = t0.elapsed().as_secs_f32();
        if e >= ZOOM_BADGE + 0.2 { return None }
        window.request_animation_frame();
        let a = if e > ZOOM_BADGE { (ZOOM_BADGE + 0.2 - e) / 0.2 } else { 1. };
        Some(div().absolute().bottom(px(12.)).right(px(34.)).opacity(a).child(crate::design::Badge::new(format!("{pct}%"))).into_any_element())
    }
}

fn divider(height: f32, color: Hsla) -> AnyElement {
    div()
        .h(px(height))
        .w_full()
        .child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let y = b.center().y;
                    let st = theme::style();
                    let w = st.num("hr.width");
                    match st.line("hr.style") {
                        crate::themes::LineStyle::Dotted => {
                            let n = (f32::from(b.size.width) / 5.).floor() as usize;
                            let left = b.left() + (b.size.width - px(5. * n as f32 - 3.5)) / 2.;
                            for i in 0..n {
                                let x = left + px(5. * i as f32);
                                window.paint_quad(fill(Bounds::new(point(x, y - px(w / 2.)), size(px(w), px(w))), color).corner_radii(px(w / 2.)));
                            }
                        }
                        crate::themes::LineStyle::Solid => window.paint_quad(fill(Bounds::new(point(b.left(), y - px(w / 2.)), size(b.size.width, px(w))), color)),
                        crate::themes::LineStyle::Dashed => {
                            let mut x = b.left();
                            while x < b.right() {
                                window.paint_quad(fill(Bounds::new(point(x, y - px(w / 2.)), size(px(6.).min(b.right() - x), px(w))), color));
                                x += px(10.);
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

const ZOOM_BADGE: f32 = 1.;

fn footnote_def_style(b: &Block, spec: &mut TextSpec, caption: Hsla) {
    if b.kind != BlockKind::Text || fdl_core::paste::footnote_def(&b.text.text).is_none() { return }
    spec.size *= 0.875;
    spec.line_height *= 0.875;
    spec.color = caption;
}

fn block_rtl(b: &Block) -> bool {
    match &b.kind {
        BlockKind::Quote | BlockKind::Callout { .. } => b.children.first().is_some_and(block_rtl),
        _ => b.align == Align::Left && super::bidi::rtl_line(b.text.text.split('\n').next().unwrap_or("")),
    }
}

fn block_placeholder(kind: &BlockKind, empty: bool, cell: bool, read_only: bool, show_text_hint: bool) -> Option<SharedString> {
    match *kind {
        BlockKind::Text if !cell && !read_only && show_text_hint => {
            Some(crate::settings::text(TEXT_PLACEHOLDER).into())
        }
        BlockKind::Heading { level, .. } if empty => Some(format!("H{level}").into()),
        _ => None,
    }
}

#[cfg(test)]
mod rtl_tests {
    use super::{block_placeholder, block_rtl, TEXT_PLACEHOLDER};
    use crate::model::{Align, Block, BlockKind, RichText};

    #[test]
    fn text_placeholder_hidden_when_read_only() {
        assert_eq!(block_placeholder(&BlockKind::Text, true, false, false, true).as_deref(), Some(crate::settings::text(TEXT_PLACEHOLDER)));
        assert_eq!(block_placeholder(&BlockKind::Text, true, false, true, true), None);
        assert_eq!(block_placeholder(&BlockKind::Text, true, true, false, true), None);
        assert_eq!(block_placeholder(&BlockKind::Text, true, false, false, false), None);
        assert_eq!(block_placeholder(&BlockKind::Heading { level: 2, seq_auto: false }, true, false, true, true).as_deref(), Some("H2"));
    }

    #[test]
    fn block_rtl_detects_rtl_text_and_containers() {
        let ar = Block::new(BlockKind::Text, RichText::plain("مرحبا بالعالم"));
        let en = Block::new(BlockKind::Text, RichText::plain("Hello world"));
        assert!(block_rtl(&ar));
        assert!(!block_rtl(&en));
        let mut centered = ar.clone();
        centered.align = Align::Center;
        assert!(!block_rtl(&centered));
        let mut quote = Block::new(BlockKind::Quote, RichText::default());
        quote.children.push(ar.clone());
        assert!(block_rtl(&quote));
        let mut callout = Block::new(BlockKind::Callout { emoji: "💡".into(), bg: None, border: None, text_color: None, md: None }, RichText::default());
        callout.children.push(en);
        assert!(!block_rtl(&callout));
    }

    #[test]
    fn item_by_block_index_matches_item_containing_across_tree() {
        let doc = crate::docxml::parse(
            "<title>T</title>\n\
             <h2 folded=\"true\">Folded H</h2>\n\
             <p>hidden under heading</p>\n\
             <h2>Open H</h2>\n\
             <bullet>parent<bullet>nested child</bullet></bullet>\n\
             <bullet folded=\"true\">folded parent<bullet>hidden child</bullet></bullet>\n\
             <blockquote><p>quoted child</p></blockquote>\n\
             <table><tr><td><p>cell block</p></td></tr></table>\n",
        )
        .unwrap();
        let orders = super::core::heading_orders(&doc.blocks);
        let mut items = vec![super::Item::Header];
        let mut keys = vec![0u64];
        let mut by_block = rustc_hash::FxHashMap::default();
        fn build(
            list: &[Block],
            orders: &rustc_hash::FxHashMap<crate::model::BlockId, String>,
            path: &mut Vec<usize>,
            lead: f32,
            seed: u64,
            items: &mut Vec<super::Item>,
            keys: &mut Vec<u64>,
            by_block: &mut rustc_hash::FxHashMap<crate::model::BlockId, usize>,
        ) {
            for (n, (ix, gap)) in super::visible_with_gaps(list, super::TOP).into_iter().enumerate() {
                let gap = gap + if n == 0 { lead } else { 0. };
                path.push(ix);
                let row_ix = items.len();
                let item = super::Item::Block { path: path.clone(), gap };
                let key = super::row_base_key(&list[ix..=ix], &super::Item::Block { path: vec![0], gap }, orders, seed).unwrap();
                let _ = key;
                items.push(item);
                keys.push(0);
                if super::flattens(&list[ix]) {
                    by_block.insert(list[ix].id, row_ix);
                    build(&list[ix].children, orders, path, 8., seed, items, keys, by_block);
                } else {
                    super::index_subtree(&list[ix], row_ix, by_block);
                }
                path.pop();
            }
        }
        build(&doc.blocks, &orders, &mut vec![], 0., 42, &mut items, &mut keys, &mut by_block);
        items.push(super::Item::Below);

        let mut all_ids = vec![];
        doc.for_each_block(|b| all_ids.push(b.id));
        for id in all_ids {
            assert_eq!(
                by_block.get(&id).copied(),
                crate::editor::grid::item_containing(&items, &doc.blocks, id),
                "mismatch for block {id:?}"
            );
        }
        for item in &items {
            if let super::Item::Block { path, gap } = item {
                let b = super::block_by_path(&doc.blocks, path).unwrap();
                let mut h = rustc_hash::FxHasher::default();
                use std::hash::{Hash, Hasher};
                42u64.hash(&mut h);
                gap.to_bits().hash(&mut h);
                path.len().hash(&mut h);
                super::hash_block(b, &orders, &mut h);
                assert_eq!(super::row_base_key(&doc.blocks, item, &orders, 42), Some(h.finish()));
            }
        }
    }

    #[test]
    fn offscreen_caret_below_viewport_reveals_near_bottom_instead_of_jumping_to_top() {
        let target = super::offscreen_scroll_target(super::Reveal::Caret, 30, 5, 800., 0);
        assert!(target > 5 && target < 30, "got {target}");
        assert_eq!(target, 10);
        assert_eq!(super::offscreen_scroll_target(super::Reveal::Caret, 500, 0, 800., 0), 480);

        let mut top = 0;
        for tries in 0..=5 {
            let next = super::offscreen_scroll_target(super::Reveal::Caret, 30, top, 800., tries);
            assert!(next > top && next <= 30, "tries={tries} top={top} next={next}");
            top = next;
            if top == 30 { break; }
        }
        assert_eq!(top, 30);

        assert_eq!(super::offscreen_scroll_target(super::Reveal::Caret, 10, 40, 800., 0), 10);
        assert_eq!(super::offscreen_scroll_target(super::Reveal::Block(crate::model::BlockId(1)), 30, 5, 800., 0), 30);
    }

    #[test]
    fn layout_seed_ignores_centering_margins_during_standard_width_resize() {
        let l1 = super::super::catalogue::page_layout(1000., Some(760.), None, false, false);
        let l2 = super::super::catalogue::page_layout(1150., Some(760.), None, false, false);
        let l3 = super::super::catalogue::page_layout(1400., Some(760.), None, false, false);
        assert_ne!(l1.ml, l2.ml);
        assert_ne!(l2.ml, l3.ml);
        assert_eq!(super::layout_seed_parts(&l1, Some(760.)), super::layout_seed_parts(&l2, Some(760.)));
        assert_eq!(super::layout_seed_parts(&l2, Some(760.)), super::layout_seed_parts(&l3, Some(760.)));
        let narrow = super::super::catalogue::page_layout(700., Some(760.), None, false, false);
        assert_ne!(super::layout_seed_parts(&l1, Some(760.)), super::layout_seed_parts(&narrow, Some(760.)));
    }

    #[test]
    fn tight_markdown_blocks_zero_gap_within_groups_and_keep_paragraph_breaks() {
        let obs = "## Addresses\n\nExample Street 1\n1000 Lisbon\n\nLand registry: 1234\nMeter: PT 0000 1111\n\nOther Road 22\n4000 Porto\n\n\nThird Avenue 3\nSpringfield\n";
        let (doc, md_gaps) = fdl_core::markdown::parse_file_with_gaps(obs, "addresses", None);
        let tight = super::tight_markdown_blocks(&doc.blocks, &md_gaps);
        let gaps = super::visible_with_gaps_tight(&doc.blocks, super::TOP, &tight);
        let gap_of = |text: &str| {
            let idx = doc.blocks.iter().position(|b| b.text.text == text).unwrap();
            gaps.iter().find(|&&(i, _)| i == idx).unwrap().1
        };
        assert_eq!(gap_of("1000 Lisbon"), 0.);
        assert!(gap_of("Land registry: 1234") > 0.);
        assert_eq!(gap_of("Meter: PT 0000 1111"), 0.);
        assert!(gap_of("Other Road 22") > 0.);
        assert_eq!(gap_of("4000 Porto"), 0.);
        assert_eq!(gap_of("Springfield"), 0.);
        assert_eq!(super::visible_with_gaps_tight(&doc.blocks, super::TOP, &Default::default()), super::visible_with_gaps(&doc.blocks, super::TOP));
    }

    #[test]
    fn items_sync_incremental_fast_path_matches_full_rebuild_bijection() {
        let doc = crate::docxml::parse(
            "<title>Sync Doc</title>\n\
             <h2 folded=\"true\">Folded H</h2>\n\
             <p>hidden under heading</p>\n\
             <h2>Open H</h2>\n\
             <p>first paragraph</p>\n\
             <ul><li>parent<ul><li>nested child</li></ul></li><li folded=\"true\">folded parent<ul><li>hidden child</li></ul></li></ul>\n\
             <blockquote><p>quoted child</p></blockquote>\n\
             <table><tr><td><p>cell text</p></td></tr></table>\n",
        )
        .unwrap();
        let mut core = super::core::Core::new(doc);
        let tight = rustc_hash::FxHashSet::default();
        let mut items = vec![];
        let mut item_keys = vec![];
        let mut item_base_keys = vec![];
        let mut item_tops = vec![];
        let mut item_by_block = rustc_hash::FxHashMap::default();
        let mut heading_orders = rustc_hash::FxHashMap::default();
        let mut heading_orders_gen = None;
        let mut items_synced = None;

        let check_against_full = |core: &super::core::Core,
                                  items: &mut Vec<super::Item>,
                                  item_keys: &mut Vec<u64>,
                                  item_base_keys: &mut Vec<u64>,
                                  item_tops: &mut Vec<crate::model::BlockId>,
                                  item_by_block: &mut rustc_hash::FxHashMap<crate::model::BlockId, usize>,
                                  heading_orders: &mut rustc_hash::FxHashMap<crate::model::BlockId, String>,
                                  heading_orders_gen: &mut Option<u64>,
                                  items_synced: &mut Option<super::ItemsSync>,
                                  seed: u64,
                                  header_key: u64,
                                  links: u64,
                                  nonces: Vec<(crate::model::BlockId, u64)>,
                                  label: &str| {
            let mut full_items = items.clone();
            let mut full_keys = item_keys.clone();
            let mut full_base = item_base_keys.clone();
            let mut full_tops = item_tops.clone();
            let mut full_by_block = item_by_block.clone();
            let mut full_orders = heading_orders.clone();
            let mut full_orders_gen = *heading_orders_gen;
            let mut full_synced = None;

            let (inc_splice, row_span) = {
                let mut st = super::ItemsState {
                    items,
                    item_keys,
                    item_base_keys,
                    item_tops,
                    item_by_block,
                    heading_orders,
                    heading_orders_gen,
                    items_synced,
                };
                super::sync_items_state(core, &tight, seed, header_key, links, nonces.clone(), &mut st)
            };
            let (full_splice, _) = {
                let mut st = super::ItemsState {
                    items: &mut full_items,
                    item_keys: &mut full_keys,
                    item_base_keys: &mut full_base,
                    item_tops: &mut full_tops,
                    item_by_block: &mut full_by_block,
                    heading_orders: &mut full_orders,
                    heading_orders_gen: &mut full_orders_gen,
                    items_synced: &mut full_synced,
                };
                super::sync_items_state(core, &tight, seed, header_key, links, nonces.clone(), &mut st)
            };

            assert_eq!(inc_splice, full_splice, "{label}: splice mismatch");
            assert_eq!(*items, full_items, "{label}: items mismatch");
            assert_eq!(*item_keys, full_keys, "{label}: keys mismatch");
            assert_eq!(*item_base_keys, full_base, "{label}: base keys mismatch");
            assert_eq!(*item_tops, full_tops, "{label}: tops mismatch");
            assert_eq!(*item_by_block, full_by_block, "{label}: item_by_block mismatch");
            super::check_items_invariants(&core.doc.blocks, items, item_keys, item_by_block, heading_orders, seed, &nonces);
            core.doc.for_each_block(|b| {
                assert_eq!(
                    item_by_block.get(&b.id).copied(),
                    crate::editor::grid::item_containing(items, &core.doc.blocks, b.id),
                    "{label}: bijection mismatch for {:?}",
                    b.id
                );
            });
            row_span
        };

        let p_id = core.doc.blocks[3].id;
        let nested_id = core.doc.blocks[4].children[0].id;
        let quote_child_id = core.doc.blocks[6].children[0].id;
        let cell_id = match &core.doc.blocks[7].kind {
            BlockKind::Table(t) => t.rows[0][0].blocks[0].id,
            _ => unreachable!(),
        };
        let heading_id = core.doc.blocks[0].id;

        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 100, 200, vec![], "initial");
        assert!(items_synced.is_some());

        core.sel = super::core::Selection::caret(super::core::Pos::new(p_id, 0));
        core.insert_text("edited ");
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 100, 200, vec![], "single_block_edit");

        core.sel = super::core::Selection::caret(super::core::Pos::new(nested_id, 0));
        core.insert_text("deep ");
        core.sel = super::core::Selection::caret(super::core::Pos::new(quote_child_id, 0));
        core.insert_text("quoted ");
        core.sel = super::core::Selection::caret(super::core::Pos::new(cell_id, 0));
        core.insert_text("cell ");
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 100, 200, vec![], "multi_nested_edit");

        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![(p_id, 0x55aa)], "header_links_nonce_add");
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![(quote_child_id, 0x1234)], "nonce_swap");
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "nonce_clear");

        core.toggle_fold(heading_id);
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "structural_unfold");

        let mut outline_before: Vec<(crate::model::BlockId, usize)> =
            super::super::catalogue::entries(&core.doc).into_iter().skip(1).map(|e| (e.id, e.item)).collect();
        core.sel = super::core::Selection::caret(super::core::Pos::new(p_id, 0));
        core.enter();
        let span = check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "structural_split");
        let span = span.expect("non-heading split must take splice_rows fast path");
        assert!(fdl_core::editor::perf_trail::settle_outline_items(&mut outline_before, &core.doc.blocks, &items, span));
        let outline_after: Vec<(crate::model::BlockId, usize)> =
            super::super::catalogue::entries(&core.doc).into_iter().skip(1).map(|e| (e.id, e.item)).collect();
        assert_eq!(outline_before, outline_after);

        let gen_before_ime = core.generation;
        core.preview_composition(p_id, 0..0, "ni", None);
        assert_eq!(core.generation, gen_before_ime);
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "ime_preedit_start");
        core.preview_composition(p_id, 0..2, "nihao", None);
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "ime_preedit_update");
        core.cancel_composition();
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "ime_preedit_cancel");
        core.preview_composition(p_id, 0..0, "你好", None);
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "ime_preedit_reenter");
        core.finish_composition();
        check_against_full(&core, &mut items, &mut item_keys, &mut item_base_keys, &mut item_tops, &mut item_by_block, &mut heading_orders, &mut heading_orders_gen, &mut items_synced, 7, 101, 202, vec![], "ime_preedit_commit");
    }

    #[test]
    fn code_block_hash_changes_on_lang_and_caption_change() {
        let orders = rustc_hash::FxHashMap::default();
        let hash_of = |b: &Block| {
            let mut h = rustc_hash::FxHasher::default();
            super::hash_block(b, &orders, &mut h);
            std::hash::Hasher::finish(&h)
        };
        let mut block = Block::new(
            BlockKind::Code { lang: "Plain Text".into(), caption: None, wrap: false, show_code: false, raw: false, lines: true },
            RichText::plain("fn main() {}"),
        );
        let h_plain = hash_of(&block);
        if let BlockKind::Code { lang, .. } = &mut block.kind {
            *lang = "Rust".into();
        }
        let h_rust = hash_of(&block);
        assert_ne!(h_plain, h_rust, "changing language must invalidate code block render hash");

        if let BlockKind::Code { caption, .. } = &mut block.kind {
            *caption = Some("main.rs".into());
        }
        let h_named = hash_of(&block);
        assert_ne!(h_rust, h_named, "changing code block caption must invalidate code block render hash");
    }

    #[test]
    fn markdown_code_block_never_splits_source_and_preview() {
        for folded in [false, true] {
            for show_code in [false, true] {
                for reveal in [false, true] {
                    for has_md_preview in [false, true] {
                        let p = super::code_presentation(folded, false, true, show_code, reveal, has_md_preview);
                        assert!(
                            !(p.show_source && p.show_markdown),
                            "markdown code block must never render raw source and preview simultaneously (folded={folded}, show_code={show_code}, reveal={reveal}, has_md_preview={has_md_preview})"
                        );
                        assert!(!p.show_mermaid && !p.mermaid_below);
                        if has_md_preview {
                            for caret_in in [false, true] {
                                for read_only in [false, true] {
                                    let plan = super::plan_code_view_toggle(true, true, true, show_code, reveal, caret_in, read_only);
                                    assert_eq!(
                                        p.view_btn_shows_preview,
                                        !plan.next_show_code,
                                        "button label must match toggle intent (folded={folded}, show_code={show_code}, reveal={reveal}, caret_in={caret_in}, read_only={read_only})"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        let unfocused = super::code_presentation(false, false, true, false, false, true);
        assert!(!unfocused.show_source);
        assert!(unfocused.show_markdown);
        assert!(!unfocused.view_btn_shows_preview);

        let clicked = super::code_presentation(false, false, true, false, true, true);
        assert!(clicked.show_source);
        assert!(!clicked.show_markdown);
        assert!(clicked.view_btn_shows_preview);

        let hidden_preview = super::code_presentation(false, false, true, true, false, true);
        assert!(hidden_preview.show_source);
        assert!(!hidden_preview.show_markdown);
        assert!(hidden_preview.view_btn_shows_preview);

        let empty_md = super::code_presentation(false, false, true, false, false, false);
        assert!(empty_md.show_source);
        assert!(!empty_md.show_markdown);
        assert!(!empty_md.view_btn_shows_preview);

        let mermaid_editing = super::code_presentation(false, true, false, false, true, false);
        assert!(mermaid_editing.show_source);
        assert!(mermaid_editing.show_mermaid);
        assert!(mermaid_editing.mermaid_below);
        assert!(!mermaid_editing.view_btn_shows_preview);

        let mermaid_unfocused = super::code_presentation(false, true, false, false, false, false);
        assert!(!mermaid_unfocused.show_source);
        assert!(mermaid_unfocused.show_mermaid);
        assert!(!mermaid_unfocused.mermaid_below);
    }

    #[test]
    fn markdown_code_view_toggle_and_reveal_state_transitions() {
        let id = crate::model::BlockId(42);
        let other = crate::model::BlockId(99);

        assert!(super::is_markdown_lang("Markdown"));
        assert!(super::is_markdown_lang("markdown"));
        assert!(super::is_markdown_lang("md"));
        assert!(!super::is_markdown_lang("Rust"));
        assert!(super::has_markdown_preview("# Heading\n\nBody"));
        assert!(!super::has_markdown_preview("   \n\t "));
        assert!(!super::has_markdown_preview("[ref]: https://example.com"));

        assert!(super::code_source_revealed_state(false, false, false, id, id, true, false, true, None));
        assert!(super::code_source_revealed_state(false, false, false, id, id, false, true, true, None));
        assert!(!super::code_source_revealed_state(false, false, false, id, id, true, false, true, Some(id)));
        assert!(!super::code_source_revealed_state(false, false, false, id, id, false, true, true, Some(id)));
        assert!(super::code_source_revealed_state(false, false, false, id, id, true, false, false, Some(id)));
        assert!(!super::code_source_revealed_state(false, true, false, id, id, true, false, true, None));
        assert!(!super::code_source_revealed_state(false, false, true, id, id, true, false, true, None));
        assert!(!super::code_source_revealed_state(true, false, false, id, id, true, false, true, None));
        assert!(!super::code_source_revealed_state(false, false, false, other, id, true, false, true, None));

        assert_eq!(
            super::plan_code_view_toggle(true, true, true, false, false, false, false),
            super::CodeViewToggle { next_show_code: true, hold_preview: false, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, true, true, false, false, false),
            super::CodeViewToggle { next_show_code: false, hold_preview: false, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, true, false, true, true, false),
            super::CodeViewToggle { next_show_code: false, hold_preview: true, checkpoint: false }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, true, true, true, true, false),
            super::CodeViewToggle { next_show_code: false, hold_preview: true, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, true, false, false, true, false),
            super::CodeViewToggle { next_show_code: true, hold_preview: false, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, true, false, false, true, true),
            super::CodeViewToggle { next_show_code: true, hold_preview: false, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, false, false, false, true, true, false),
            super::CodeViewToggle { next_show_code: true, hold_preview: false, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, false, false, true, true, false),
            super::CodeViewToggle { next_show_code: false, hold_preview: false, checkpoint: false }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, false, true, true, true, false),
            super::CodeViewToggle { next_show_code: false, hold_preview: false, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(true, true, false, false, false, false, false),
            super::CodeViewToggle { next_show_code: true, hold_preview: false, checkpoint: true }
        );
        assert_eq!(
            super::plan_code_view_toggle(false, true, false, false, true, true, false),
            super::CodeViewToggle { next_show_code: true, hold_preview: false, checkpoint: true }
        );
    }

    #[test]
    fn code_hscroll_reveal_keeps_caret_visible_across_keyboard_moves() {
        assert_eq!(super::code_hscroll_reveal_x(700., 702., 100., 500., 0., 800.), Some(-218.));
        assert_eq!(super::code_hscroll_reveal_x(1300., 1302., 100., 500., 0., 800.), Some(-800.));
        assert_eq!(super::code_hscroll_reveal_x(250., 252., 100., 500., -200., 800.), None);
        assert_eq!(super::code_hscroll_reveal_x(40., 42., 100., 500., -200., 800.), Some(-124.));
        assert_eq!(super::code_hscroll_reveal_x(-100., -98., 100., 500., -200., 800.), Some(0.));
        assert_eq!(super::code_hscroll_reveal_x(700., 702., 100., 500., 0., 0.), None);
        assert_eq!(super::code_hscroll_reveal_x(700., 702., 100., 100., 0., 800.), None);
    }

    #[test]
    fn sync_list_scroll_starts_at_top_restores_progressively_and_never_jumps_to_bottom() {
        use gpui::{ListAlignment, ListOffset, ListState, px};

        let list = ListState::new(0, ListAlignment::Top, px(600.));
        list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
        let mut restore = None;
        super::sync_list_scroll(&list, Some((0..0, 80)), 80, &mut restore, false);
        assert_eq!(list.logical_scroll_top(), ListOffset { item_ix: 0, offset_in_item: px(0.) });

        let list = ListState::new(0, ListAlignment::Top, px(600.));
        let mut restore = Some((120, 14.5));
        super::sync_list_scroll(&list, Some((0..0, 52)), 52, &mut restore, true);
        assert_eq!(restore, Some((120, 14.5)));
        assert_eq!(list.logical_scroll_top(), ListOffset { item_ix: 0, offset_in_item: px(0.) });
        super::sync_list_scroll(&list, Some((51..51, 200)), 252, &mut restore, false);
        assert_eq!(restore, None);
        assert_eq!(list.logical_scroll_top(), ListOffset { item_ix: 120, offset_in_item: px(14.5) });

        let list = ListState::new(0, ListAlignment::Top, px(600.));
        let mut restore = None;
        super::sync_list_scroll(&list, Some((0..0, 52)), 52, &mut restore, true);
        list.scroll_to(ListOffset { item_ix: 51, offset_in_item: px(0.) });
        super::sync_list_scroll(&list, Some((51..51, 200)), 252, &mut restore, false);
        assert_eq!(list.logical_scroll_top(), ListOffset { item_ix: 51, offset_in_item: px(0.) });

        let list = ListState::new(0, ListAlignment::Top, px(600.));
        let mut restore = Some((999, f32::NAN));
        super::sync_list_scroll(&list, Some((0..0, 20)), 20, &mut restore, false);
        assert_eq!(restore, None);
        assert_eq!(list.logical_scroll_top(), ListOffset { item_ix: 0, offset_in_item: px(0.) });

        let list = ListState::new(100, ListAlignment::Top, px(600.));
        list.scroll_by(px(240.));
        let after = list.logical_scroll_top();
        assert!(after.item_ix > 0 && after.item_ix < 30, "scroll_by on unmeasured list must not jump to bottom: {after:?}");
        list.scroll_by(px(-480.));
        assert_eq!(list.logical_scroll_top().item_ix, 0);

        let gapped = ListState::new(200, ListAlignment::Top, px(600.)).with_uniform_item_height(px(30.));
        gapped.splice(20..180, 160);
        gapped.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
        gapped.scroll_by(px(750.));
        let down = gapped.logical_scroll_top();
        assert!((23..=27).contains(&down.item_ix), "scroll_by down must not teleport across unmeasured gap: {down:?}");
        gapped.scroll_to(ListOffset { item_ix: 185, offset_in_item: px(0.) });
        gapped.scroll_by(px(-750.));
        let up = gapped.logical_scroll_top();
        assert!((158..=162).contains(&up.item_ix), "scroll_by up must not teleport across unmeasured gap: {up:?}");

        let list = ListState::new(0, ListAlignment::Top, px(600.));
        let mut restore = Some((120, 14.5));
        super::sync_list_scroll(&list, Some((0..0, 52)), 52, &mut restore, true);
        assert_eq!(restore, Some((120, 14.5)));
        list.scroll_to(ListOffset { item_ix: 18, offset_in_item: px(4.) });
        restore = None;
        super::sync_list_scroll(&list, Some((51..51, 200)), 252, &mut restore, false);
        assert_eq!(list.logical_scroll_top(), ListOffset { item_ix: 18, offset_in_item: px(4.) });
    }
}
