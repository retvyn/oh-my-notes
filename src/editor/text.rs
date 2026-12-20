use crate::editor::bidi;
use crate::editor::core::Pos;
use crate::editor::math;
use crate::model::{Align, BlockId, Marks, RichText};
use crate::editor_theme::{self as theme, Theme, craft};
use gpui::*;
use rustc_hash::{FxHashMap, FxHasher};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Row {
    pub range: Range<usize>,
    pub hard: usize,
    pub y: Pixels,
    pub h: Pixels,
    pub base_dy: Pixels,
    pub x0: Pixels,
    pub x1: Pixels,
    pub align_dx: Pixels,
}

pub struct TextLayout {
    pub bounds: Bounds<Pixels>,
    pub lines: Rc<Vec<(usize, WrappedLine)>>,
    pub rows: Vec<Row>,
    pub line_height: Pixels,
    pub mono: bool,
    pub eqs: Vec<(usize, Bounds<Pixels>)>,
    pub buttons: Vec<(usize, Bounds<Pixels>)>,
    code_spans: Rc<Vec<Range<usize>>>,
    hard_tops: Vec<Pixels>,
    hard_top_ranges: Vec<Range<usize>>,
    has_rtl: bool,
}

impl TextLayout {
    pub fn rows_per_line(&self) -> Vec<usize> {
        let mut v = vec![0; self.rows.last().map_or(0, |r| r.hard + 1)];
        for r in &self.rows {
            v[r.hard] += 1;
        }
        v
    }

    fn row_for(&self, index: usize) -> usize {
        for (i, r) in self.rows.iter().enumerate() {
            let last_of_hard = self.rows.get(i + 1).is_none_or(|n| n.hard != r.hard);
            if index >= r.range.start && (index < r.range.end || (last_of_hard && index == r.range.end)) {
                return i;
            }
        }
        self.rows.len().saturating_sub(1)
    }

    pub fn position_for(&self, index: usize) -> Point<Pixels> {
        self.position_in_row(self.row_for(index), index)
    }

    pub fn position_at_row_end(&self, index: usize) -> Point<Pixels> {
        self.position_in_row(self.row_ending_at(index).unwrap_or_else(|| self.row_for(index)), index)
    }

    fn position_in_row(&self, ri: usize, index: usize) -> Point<Pixels> {
        let Some(r) = self.rows.get(ri) else { return self.bounds.origin };
        let x = self.x_in_row(r, index) - r.x0 + r.align_dx;
        point(self.bounds.left() + x, self.bounds.top() + r.y + r.base_dy)
    }

    fn x_in_row(&self, r: &Row, index: usize) -> Pixels {
        let (start, line) = &self.lines[r.hard];
        let i = index.saturating_sub(*start);
        let l = &line.unwrapped_layout;
        if bidi::has_rtl(&line.text) && let Some(x) = bidi::x_for_index(l, &line.text, r.x0..r.x1, i) {
            return x;
        }
        l.x_for_index(i)
    }

    fn inline_x_in_row(&self, r: &Row, index: usize) -> Pixels {
        let (start, line) = &self.lines[r.hard];
        let i = index.saturating_sub(*start);
        let l = &line.unwrapped_layout;
        if bidi::has_rtl(&line.text)
            && let Some((xa, _)) = bidi::ranges_for(l, &line.text, r.x0..r.x1, i..i + 3).into_iter().next()
        {
            return xa;
        }
        self.x_in_row(r, index)
    }

    pub fn row_wraps(&self, ri: usize) -> bool {
        matches!((self.rows.get(ri), self.rows.get(ri + 1)), (Some(r), Some(n)) if r.hard == n.hard)
    }

    fn row_ending_at(&self, index: usize) -> Option<usize> {
        (0..self.rows.len()).find(|&ri| self.row_wraps(ri) && self.rows[ri].range.end == index)
    }

    pub fn row_index_for_caret(&self, index: usize, at_row_end: bool) -> usize {
        match at_row_end.then(|| self.row_ending_at(index)).flatten() {
            Some(ri) => ri,
            None => self.row_for(index),
        }
    }

    pub fn starts_row(&self, index: usize) -> bool {
        (1..self.rows.len()).any(|ri| self.rows[ri].range.start == index && self.rows[ri - 1].hard == self.rows[ri].hard)
    }

    pub fn equation_at(&self, p: Point<Pixels>) -> Option<usize> {
        self.eqs.iter().find(|(_, b)| b.contains(&p)).map(|(ix, _)| *ix)
    }

    pub fn equation_bounds(&self, ix: usize) -> Option<Bounds<Pixels>> {
        self.eqs.iter().find(|(i, _)| *i == ix).map(|(_, b)| *b)
    }

    pub fn button_at(&self, p: Point<Pixels>) -> Option<usize> {
        self.buttons.iter().find(|(_, b)| b.contains(&p)).map(|(ix, _)| *ix)
    }

    pub fn button_bounds(&self, ix: usize) -> Option<Bounds<Pixels>> {
        self.buttons.iter().find(|(i, _)| *i == ix).map(|(_, b)| *b)
    }

    pub fn index_for(&self, p: Point<Pixels>) -> usize {
        self.caret_for(p).0
    }

    pub fn caret_for(&self, p: Point<Pixels>) -> (usize, bool) {
        if self.rows.is_empty() {
            return (0, false);
        }
        let local_y = p.y - self.bounds.top();
        let ri = if local_y < px(0.) {
            0
        } else {
            self.rows
                .iter()
                .position(|r| local_y < r.y + r.h)
                .unwrap_or(self.rows.len() - 1)
        };
        self.caret_in_row(ri, p.x)
    }

    pub fn index_in_row(&self, ri: usize, window_x: Pixels) -> usize {
        self.caret_in_row(ri, window_x).0
    }

    pub fn caret_in_row(&self, ri: usize, window_x: Pixels) -> (usize, bool) {
        let r = &self.rows[ri];
        let (start, line) = &self.lines[r.hard];
        let x = window_x - self.bounds.left() - r.align_dx + r.x0;
        let l = &line.unwrapped_layout;
        let rtl = if bidi::has_rtl(&line.text) { bidi::index_for_x(l, &line.text, r.x0..r.x1, x) } else { None };
        let ix = (start + rtl.unwrap_or_else(|| l.closest_index_for_x(x.max(px(0.))))).clamp(r.range.start, r.range.end);
        (ix, self.row_wraps(ri) && ix == r.range.end)
    }

    pub fn rects_for(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut out = vec![];
        for (ri, r) in self.rows.iter().enumerate() {
            let a = range.start.max(r.range.start);
            let b = range.end.min(r.range.end);
            let last_of_hard = self.rows.get(ri + 1).is_none_or(|n| n.hard != r.hard);
            if a > b || (a == b && !(range.start <= r.range.start && range.end > r.range.end)) {
                continue;
            }
            let (start, line) = &self.lines[r.hard];
            let top = self.bounds.top() + r.y + r.base_dy;
            let rect = |xa: Pixels, xb: Pixels| {
                let (xa, xb) = (xa - r.x0 + r.align_dx, xb - r.x0 + r.align_dx);
                Bounds::from_corners(point(self.bounds.left() + xa, top), point(self.bounds.left() + xb, top + self.line_height))
            };
            if bidi::has_rtl(&line.text) {
                let l = &line.unwrapped_layout;
                let mut parts = bidi::ranges_for(l, &line.text, r.x0..r.x1, a - start..b - start);
                if parts.is_empty() {
                    let x = self.x_in_row(r, a);
                    parts.push((x, x));
                }
                if range.end > r.range.end && last_of_hard {
                    if bidi::rtl_line(&line.text) {
                        let first = parts.iter_mut().min_by(|p, q| f32::from(p.0).total_cmp(&f32::from(q.0))).unwrap();
                        first.0 -= px(5.);
                    } else {
                        let last = parts.iter_mut().max_by(|p, q| f32::from(p.1).total_cmp(&f32::from(q.1))).unwrap();
                        last.1 += px(5.);
                    }
                }
                out.extend(parts.into_iter().map(|(xa, xb)| rect(xa, xb)));
                continue;
            }
            let xa = line.unwrapped_layout.x_for_index(a - start);
            let mut xb = line.unwrapped_layout.x_for_index(b - start);
            if range.end > r.range.end && last_of_hard {
                xb += px(5.);
            }
            out.push(rect(xa, xb));
        }
        out
    }
}

fn row_starts(line: &WrappedLine) -> Vec<(usize, Pixels)> {
    let layout = &line.unwrapped_layout;
    let mut out = vec![(0, px(0.))];
    for b in line.wrap_boundaries() {
        let g = &layout.runs[b.run_ix].glyphs[b.glyph_ix];
        out.push((g.index, g.position.x));
    }
    if out.len() > 1 && bidi::has_rtl(&line.text) {
        let mut wraps = line.wrap_boundaries().iter().peekable();
        let mut row = 0;
        for (run_ix, run) in layout.runs.iter().enumerate() {
            for (glyph_ix, g) in run.glyphs.iter().enumerate() {
                if wraps.peek().is_some_and(|b| b.run_ix == run_ix && b.glyph_ix == glyph_ix) {
                    wraps.next();
                    row += 1;
                }
                if row > 0 {
                    out[row].0 = out[row].0.min(g.index);
                }
            }
        }
    }
    out
}

pub fn hscroll(text_w: Pixels, caret_x: Pixels, view_w: Pixels, prev: Pixels) -> Pixels {
    let pad = px(8.);
    let max = (text_w + pad - view_w).max(px(0.));
    let mut s = prev.min(max);
    if caret_x - s > view_w - pad {
        s = caret_x - (view_w - pad);
    } else if caret_x - s < pad {
        s = caret_x - pad;
    }
    s.max(px(0.)).min(max)
}

pub type LayoutCache = Rc<RefCell<HashMap<BlockId, TextLayout>>>;

#[derive(Clone)]
pub struct TextSpec {
    pub size: f32,
    pub line_height: f32,
    pub weight: FontWeight,
    pub color: Hsla,
    pub mono: bool,
    pub strike_all: bool,
    pub wrap: bool,
    pub letter_spacing: f32,
    pub dim_marks: bool,
    pub link_underline: bool,
    pub doc_font: bool,
    pub font: Option<&'static str>,
    pub italic: bool,
    pub font_runs: Option<FontRuns>,
    pub metrics: Option<(f32, f32)>,
    pub breaks: Option<Breaks>,
    pub shift: Point<Pixels>,
    pub caption_math: bool,
    pub ellipsis: bool,
}

pub type Breaks = Rc<dyn Fn(&str) -> Vec<Range<usize>>>;

pub type FontRuns = Rc<dyn Fn(&str) -> Vec<(usize, Font)>>;

impl TextSpec {
    fn shifted(&self, b: Bounds<Pixels>) -> Bounds<Pixels> { Bounds::new(b.origin + self.shift, b.size) }

    pub fn body() -> Self {
        TextSpec {
            size: theme::body_size(),
            line_height: theme::body_line(),
            weight: FontWeight::NORMAL,
            color: Theme::text(),
            mono: false,
            strike_all: false,
            wrap: true,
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
        }
    }
}

pub struct RichTextElement {
    pub id: BlockId,
    pub text: RichText,
    pub spec: TextSpec,
    pub align: Align,
    pub placeholder: Option<SharedString>,
    pub placeholder_color: Option<Hsla>,
    pub placeholder_dx: f32,
    pub selection: Option<Range<usize>>,
    pub caret: Option<usize>,
    pub caret_row_end: bool,
    pub marked: Option<Range<usize>>,
    pub cache: LayoutCache,
    pub show_caret: bool,
    pub block_caret: bool,
    pub line_select: bool,
    pub highlight: Option<SharedString>,
    pub found: Vec<(Range<usize>, bool)>,
    pub spelling: Vec<(Range<usize>, bool)>,
    pub comments: Vec<(Range<usize>, bool)>,
    pub eq_counter: u32,
    pub button_edit: Option<(usize, crate::model::InlineButton)>,
    pub scroll: Option<Rc<Cell<Pixels>>>,
    pub fit_content: bool,
    pub inert: bool,
    pub glide: Option<super::caret_glide::CaretGlide>,
}

pub struct Prepared {
    lines: Rc<Vec<(usize, WrappedLine)>>,
    row_starts: Vec<Vec<(usize, Pixels)>>,
    wrap_width: Option<Pixels>,
    line_height: Pixels,
    rows: Vec<(Pixels, Pixels)>,
    height: Pixels,
    width: Pixels,
    eqs: Vec<Rc<EqGeom>>,
    code_spans: Rc<Vec<Range<usize>>>,
    has_rtl: bool,
}

pub struct LayoutState {
    prepared: Option<Rc<Prepared>>,
    text: Option<RichText>,
}

const PREPARED_MAX: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PreparedKey {
    fx: u64,
    sip: u64,
    wrap_bits: u32,
    row_w_bits: u32,
    text_len: usize,
}

struct PreparedCache {
    env_sig: u64,
    entries: FxHashMap<PreparedKey, Rc<Prepared>>,
}

thread_local! {
    static PREPARED_CACHE: RefCell<PreparedCache> = RefCell::new(PreparedCache {
        env_sig: 0,
        entries: FxHashMap::default(),
    });
}

struct DualHasher(FxHasher, DefaultHasher);

impl DualHasher {
    fn new() -> Self { Self(FxHasher::default(), DefaultHasher::new()) }
    fn finish_pair(&self) -> (u64, u64) { (self.0.finish(), self.1.finish()) }
}

impl Hasher for DualHasher {
    fn finish(&self) -> u64 { self.0.finish() }
    fn write(&mut self, bytes: &[u8]) { self.0.write(bytes); self.1.write(bytes); }
    fn write_u8(&mut self, i: u8) { self.0.write_u8(i); self.1.write_u8(i); }
    fn write_u32(&mut self, i: u32) { self.0.write_u32(i); self.1.write_u32(i); }
    fn write_u64(&mut self, i: u64) { self.0.write_u64(i); self.1.write_u64(i); }
    fn write_usize(&mut self, i: usize) { self.0.write_usize(i); self.1.write_usize(i); }
}

static FALLBACKS_DEFAULT: OnceLock<FontFallbacks> = OnceLock::new();
static FALLBACKS_CJK: OnceLock<FontFallbacks> = OnceLock::new();

fn fallbacks_default() -> FontFallbacks {
    FALLBACKS_DEFAULT
        .get_or_init(|| FontFallbacks::from_fonts(vec!["PingFang SC".into(), "Apple Color Emoji".into()]))
        .clone()
}

fn fallbacks_cjk() -> FontFallbacks {
    FALLBACKS_CJK
        .get_or_init(|| FontFallbacks::from_fonts(vec!["PingFang SC".into()]))
        .clone()
}

#[inline]
fn f32_bits(v: f32) -> u32 {
    if v == 0.0 { 0.0f32.to_bits() } else { v.to_bits() }
}

fn hash_hsla<H: Hasher>(c: Hsla, h: &mut H) {
    f32_bits(c.h).hash(h);
    f32_bits(c.s).hash(h);
    f32_bits(c.l).hash(h);
    f32_bits(c.a).hash(h);
}

static EMOJI_STYLE_SIG: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(crate) fn sync_emoji_style() {
    let v = if crate::settings::prefs().emoji_style == "system" { 2 } else { 1 };
    EMOJI_STYLE_SIG.store(v, std::sync::atomic::Ordering::Relaxed);
}

fn env_sig() -> u64 {
    let mut h = FxHasher::default();
    crate::themes::generation().hash(&mut h);
    (crate::editor_theme::style() as *const _ as usize).hash(&mut h);
    crate::theme::dark().hash(&mut h);
    crate::settings::feishu().hash(&mut h);
    std::mem::discriminant(&crate::settings::lang()).hash(&mut h);
    let mut es = EMOJI_STYLE_SIG.load(std::sync::atomic::Ordering::Relaxed);
    if es == 0 {
        sync_emoji_style();
        es = EMOJI_STYLE_SIG.load(std::sync::atomic::Ordering::Relaxed);
    }
    es.hash(&mut h);
    crate::theme::note_glass_clarity().to_bits().hash(&mut h);
    let body = theme::body_font();
    body.hash(&mut h);
    theme::mono_font().hash(&mut h);
    theme::ui_family().hash(&mut h);
    let own = crate::fonts::own_glyphs(body);
    own.cjk_punct.hash(&mut h);
    own.quotes.hash(&mut h);
    cjk_punct_font().hash(&mut h);
    h.finish()
}

fn hash_prepared_inputs<H: Hasher>(
    text: &RichText,
    spec: &TextSpec,
    align: Align,
    placeholder: Option<&SharedString>,
    placeholder_color: Option<Hsla>,
    marked: Option<&Range<usize>>,
    hl_lang: Option<&str>,
    eq_counter: u32,
    has_eq: bool,
    h: &mut H,
) {
    f32_bits(spec.size).hash(h);
    f32_bits(spec.line_height).hash(h);
    f32_bits(spec.weight.0).hash(h);
    hash_hsla(spec.color, h);
    spec.mono.hash(h);
    spec.wrap.hash(h);
    f32_bits(spec.letter_spacing).hash(h);
    spec.dim_marks.hash(h);
    spec.link_underline.hash(h);
    spec.doc_font.hash(h);
    spec.font.hash(h);
    spec.italic.hash(h);
    spec.metrics.map(|(a, d)| (f32_bits(a), f32_bits(d))).hash(h);
    spec.caption_math.hash(h);
    std::mem::discriminant(&align).hash(h);
    if let Some(f) = spec.font {
        let own = crate::fonts::own_glyphs(f);
        own.cjk_punct.hash(h);
        own.quotes.hash(h);
    }
    if text.is_empty() {
        true.hash(h);
        placeholder.map(|s| s.as_ref()).hash(h);
        if let Some(pc) = placeholder_color {
            true.hash(h);
            hash_hsla(pc, h);
        } else {
            false.hash(h);
        }
    } else {
        false.hash(h);
        text.text.hash(h);
        text.runs.len().hash(h);
        for run in &text.runs {
            run.len.hash(h);
            let m = &run.marks;
            m.bold.hash(h);
            m.italic.hash(h);
            m.underline.hash(h);
            m.strike.hash(h);
            m.code.hash(h);
            m.text_color.as_ref().map(|c| c.0.as_str()).hash(h);
            m.bg_color.as_ref().map(|c| c.0.as_str()).hash(h);
            m.link.as_deref().hash(h);
            if let Some(a) = &m.annotation {
                true.hash(h);
                a.kind.hash(h);
                a.color.as_deref().hash(h);
            } else {
                false.hash(h);
            }
            if let Some(obj) = m.inline.as_ref() {
                true.hash(h);
                if let Some(src) = obj.equation() {
                    1u8.hash(h);
                    src.hash(h);
                } else if let Some(b) = obj.button() {
                    2u8.hash(h);
                    b.text.hash(h);
                    b.color.hash(h);
                    (b.action == crate::model::ButtonAction::FollowPage).hash(h);
                } else if let Some(f) = obj.file() {
                    3u8.hash(h);
                    f.name.hash(h);
                } else if let Some(l) = obj.doc_link() {
                    4u8.hash(h);
                    l.id.hash(h);
                    DOC_TITLES.with(|t| {
                        let map = t.borrow();
                        match map.get(&l.id) {
                            Some((title, emoji)) => {
                                true.hash(h);
                                title.hash(h);
                                emoji.hash(h);
                            }
                            None => false.hash(h),
                        }
                    });
                } else if let Some(id) = obj.footnote() {
                    5u8.hash(h);
                    id.hash(h);
                } else {
                    6u8.hash(h);
                }
            } else {
                false.hash(h);
            }
        }
        if has_eq {
            eq_counter.hash(h);
        }
        marked.map(|r| (r.start, r.end)).hash(h);
        hl_lang.hash(h);
    }
}

#[cfg(any(debug_assertions, all(test, target_os = "macos")))]
fn check_prepared_cache_invariants(c: &PreparedCache) {
    assert!(c.entries.len() <= PREPARED_MAX);
    for p in c.entries.values() {
        assert_eq!(p.lines.len(), p.row_starts.len());
    }
}

fn prepared_get(sig: u64, key: PreparedKey) -> Option<Rc<Prepared>> {
    PREPARED_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.env_sig != sig {
            c.entries.clear();
            c.env_sig = sig;
            return None;
        }
        #[cfg(debug_assertions)]
        check_prepared_cache_invariants(&c);
        c.entries.get(&key).cloned()
    })
}

fn prepared_insert(sig: u64, key: PreparedKey, prepared: Rc<Prepared>) {
    PREPARED_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.env_sig != sig {
            c.entries.clear();
            c.env_sig = sig;
        }
        if c.entries.len() >= PREPARED_MAX && !c.entries.contains_key(&key) {
            c.entries.clear();
        }
        c.entries.insert(key, prepared);
        #[cfg(debug_assertions)]
        check_prepared_cache_invariants(&c);
    });
}

const EQ_MIDDLE: f32 = 0.375;

pub struct EqGeom {
    ix: usize,
    display: bool,
    adv: f32,
    box_y: [f32; 2],
    view: [f32; 4],
    placeholder: bool,
    ext: Option<[f32; 2]>,
    body: EqBody,
}

enum EqBody {
    Math { math: Rc<math::Math>, at: [f32; 2], tag_at: Option<[f32; 2]> },
    Text { line: ShapedLine, at: [f32; 2], icon: Option<[f32; 2]> },
    Button { line: ShapedLine, font: Font, default_color: Hsla, color: String, disabled: bool, editing: bool, bh: f32, wrap_h: f32, pad: f32 },
    File { line: ShapedLine, font: Font, default_color: Hsla, kind: crate::editor::file::Kind, icon: [f32; 3], text_x: f32 },
    Doc { line: ShapedLine, font: Font, default_color: Hsla, emoji: Option<ShapedLine>, deleted: bool, icon: [f32; 3], text_x: f32 },
    Reminder { line: ShapedLine, icon: [f32; 3], icon_color: Hsla, filled: bool, text_x: f32 },
    Note { line: ShapedLine, font: Font, default_color: Hsla, at: [f32; 3] },
}

enum ObjSrc {
    Eq(String, Hsla),
    Btn(crate::model::InlineButton, bool),
    File(crate::model::FileBlock),
    Rem(crate::model::InlineReminder),
    Doc(crate::model::InlineDocLink),
    Note(String),
}

thread_local! {
    pub static DOC_TITLES: std::cell::RefCell<std::collections::HashMap<String, (String, Option<String>)>> = Default::default();
}

fn doc_geom(ix: usize, l: &crate::model::InlineDocLink, spec: &TextSpec, row_w: f32, window: &mut Window) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let live = DOC_TITLES.with(|t| t.borrow().get(&l.id).cloned());
    let deleted = live.is_none();
    let (title, emoji) = match live {
        Some((t, e)) => (crate::settings::display_title(&t).to_string(), e),
        None => (crate::settings::text("此文档已被删除").to_string(), None),
    };
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(fallbacks_default()),
        weight: if spec.weight.0 > 500. { spec.weight } else { FontWeight(500.) },
        style: FontStyle::Normal,
    };
    let name: String = title.chars().take(200).collect();
    let color = if deleted { Theme::text_disabled() } else { Theme::link() };
    let run = TextRun { len: name.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(name.into(), px(fs), &[run], None);
    let emoji = emoji.map(|e| {
        let run = TextRun { len: e.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
        window.text_system().shape_line(e.into(), px(fs), &[run], None)
    });
    let s = fs.round();
    let iw = emoji.as_ref().map_or(s, |e| f32::from(e.width).max(s));
    let text_x = 2. + iw + 2.;
    let w = (text_x + f32::from(line.width) + 2.).min(row_w.max(text_x + 2.));
    EqGeom {
        ix,
        display: false,
        adv: w,
        box_y: [0., lh],
        view: [0., 0., w, lh],
        placeholder: false,
        ext: Some([0., lh]),
        body: EqBody::Doc { line, font, default_color: color, emoji, deleted, icon: [2., (lh - s) / 2., s], text_x },
    }
}

fn note_geom(ix: usize, id: &str, spec: &TextSpec, window: &mut Window) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let font = Font { family: theme::DOC_UI_FONT.into(), features: FontFeatures::default(), fallbacks: Some(fallbacks_cjk()), weight: spec.weight, style: FontStyle::Normal };
    let id: String = id.chars().take(40).collect();
    let default_color = Theme::link();
    let run = TextRun { len: id.len(), font: font.clone(), color: default_color, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(id.into(), px(0.75 * fs), &[run], None);
    let w = f32::from(line.width) + 2.;
    let (top, h) = (lh / 2. - 0.69 * fs, 0.9 * fs);
    EqGeom { ix, display: false, adv: w, box_y: [0., lh], view: [0., top.max(0.), w, h], placeholder: false, ext: Some([0., lh]), body: EqBody::Note { line, font, default_color, at: [1., top, h] } }
}

fn reminder_geom(ix: usize, r: &crate::model::InlineReminder, spec: &TextSpec, window: &mut Window) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(fallbacks_default()),
        weight: spec.weight,
        style: FontStyle::Normal,
    };
    let now = crate::time::now_ms() as i64;
    let text = crate::editor::reminder::chip_text(r, now);
    let (color, icon_color) = crate::editor::reminder::colors(r.expire, now);
    let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(text.into(), px(fs), &[run], None);
    let m = 0.25 * fs;
    let text_x = m + 1.125 * fs;
    let w = text_x + f32::from(line.width) + 0.25 * fs;
    let bh = (1.65 * fs).min(lh);
    let top = (lh - bh) / 2.;
    let s = 0.875 * fs;
    EqGeom {
        ix,
        display: false,
        adv: w,
        box_y: [0., lh],
        view: [m, top, w - m, bh],
        placeholder: false,
        ext: Some([0., lh]),
        body: EqBody::Reminder { line, icon: [m, top + (bh - s) * 0.56, s], icon_color, filled: r.should_notify, text_x },
    }
}

fn file_geom(ix: usize, f: &crate::model::FileBlock, spec: &TextSpec, row_w: f32, window: &mut Window) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(fallbacks_default()),
        weight: spec.weight,
        style: FontStyle::Normal,
    };
    let name: String = f.name.chars().take(200).collect();
    let default_color = Theme::link();
    let run = TextRun { len: name.len(), font: font.clone(), color: default_color, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(name.into(), px(fs), &[run], None);
    let s = (fs * 1.15).round();
    let text_x = 2. + s + 4.;
    let w = (text_x + f32::from(line.width) + 2.).min(row_w.max(text_x + 2.));
    EqGeom {
        ix,
        display: false,
        adv: w,
        box_y: [0., lh],
        view: [0., 0., w, lh],
        placeholder: false,
        ext: Some([0., lh]),
        body: EqBody::File { line, font, default_color, kind: crate::editor::file::kind_of(&f.name), icon: [2., (lh - s) / 2. - 1., s], text_x },
    }
}

fn button_geom(ix: usize, b: &crate::model::InlineButton, editing: bool, spec: &TextSpec, row_w: f32, window: &mut Window) -> EqGeom {
    let (fs, bh, weight, heading) = crate::editor::button::metrics(spec.size, spec.weight);
    let lh = spec.line_height;
    let wrap_lh = if heading { bh } else { lh };
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(fallbacks_default()),
        weight,
        style: FontStyle::Normal,
    };
    let label: String = b.text.chars().take(200).collect();
    let pal = crate::editor::button::palette(&b.color);
    let run = TextRun { len: label.len(), font: font.clone(), color: pal.text, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(label.into(), px(fs), &[run], None);
    let w = (f32::from(line.width) + 16.).min((row_w - 8.).max(16.));
    let box_top = (lh - wrap_lh) / 2.;
    let wrap_h = bh.max(wrap_lh);
    EqGeom {
        ix,
        display: false,
        adv: w + 8.,
        box_y: [0., wrap_h + 4.],
        view: [4., box_top, w, bh],
        placeholder: false,
        ext: Some([(box_top - 2.).min(0.), (box_top + wrap_h + 2.).max(lh)]),
        body: EqBody::Button {
            line,
            font,
            default_color: pal.text,
            color: b.color.clone(),
            disabled: b.action == crate::model::ButtonAction::FollowPage,
            editing,
            bh,
            wrap_h,
            pad: 8.,
        },
    }
}

fn eq_geom(ix: usize, src: &str, centered_lone: bool, fs: f32, caption: bool, row_w: f32, color: Hsla, eqno: u32, window: &mut Window) -> EqGeom {
    let display = math::is_display(src, centered_lone);
    let k = fs / theme::style().num("page.size").max(1.);
    let mpx = math::FONT_PX * k;
    let parsed = if src.trim().is_empty() { None } else { Some(math::layout(src, display, mpx, color, eqno, window)) };
    let Some(Some(m)) = parsed else {
        let error = parsed.is_some();
        let (label, tc) = if error { (crate::settings::text("无效公式"), Theme::text()) } else { (crate::settings::text("添加 LaTeX 公式"), Theme::text_caption()) };
        let font = Font {
            family: theme::DOC_UI_FONT.into(),
            features: FontFeatures::default(),
            fallbacks: Some(fallbacks_cjk()),
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let run = TextRun { len: label.len(), font, color: tc, background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(label.into(), px(14.), &[run], None);
        let (asc, desc) = (f32::from(line.ascent), f32::from(line.descent));
        let icon_w = if error { 14. + 4. } else { 0. };
        let view_w = 2. + 8. + icon_w + f32::from(line.width) + 8. + 2.;
        let top = -13.;
        let baseline = top + 3. + (20. - asc - desc) / 2. + asc;
        return EqGeom {
            ix,
            display,
            adv: (view_w + 2.).min(row_w),
            box_y: [-13., 13.],
            view: [1., top, view_w, 26.],
            placeholder: true,
            ext: None,
            body: EqBody::Text { line, at: [1. + 2. + 8. + icon_w, baseline], icon: error.then_some([1. + 2. + 8., top + 3. + 3.]) },
        };
    };
    if display {
        let tag_w = m.tag.as_ref().map_or(0., |t| t.width);
        let r = row_w - 4.;
        let a = m.width + tag_w;
        let squeeze = m.tag.is_some() && r < a + tag_w;
        let d = (r / (a.max(m.width) + 1.)).min(1.);
        let view_h = 15. + m.ascent + m.depth + 15. + 3.;
        let top = -view_h / 2.;
        if d >= 1. && !squeeze {
            let base = top + 15. + m.ascent;
            return EqGeom {
                ix,
                display,
                adv: row_w,
                box_y: [-view_h / 2., view_h / 2.],
                view: [1., top, row_w - 2., view_h],
                placeholder: false,
                ext: None,
                body: EqBody::Math {
                    at: [3. + (row_w - 6. - m.width) / 2., base],
                    tag_at: m.tag.as_ref().map(|t| [row_w - 3. - t.width, base]),
                    math: m,
                },
            };
        }
        let sm = if d < 1. { math::layout(src, true, mpx * d, color, eqno, window).unwrap_or(m.clone()) } else { m.clone() };
        let view_w = a + 4.;
        let scaled_h = (15. * d + sm.ascent + sm.depth + 18. * d).max(view_h * d);
        let half = scaled_h / 2.;
        let base = -half + 15. * d + sm.ascent;
        return EqGeom {
            ix,
            display,
            adv: row_w,
            box_y: [-half, half],
            view: [1., -half, view_w * d, scaled_h],
            placeholder: false,
            ext: None,
            body: EqBody::Math { at: [1. + 2. * d, base], tag_at: sm.tag.as_ref().map(|_| [1. + 2. * d + sm.width, base]), math: sm },
        };
    }
    let d = ((row_w - 4.) / (m.width + 1.)).min(1.);
    let (math, d) = if d < 1. {
        (math::layout(src, false, mpx * d, color, eqno, window).unwrap_or(m), d)
    } else {
        (m, 1.)
    };
    let (base, [top, bottom]) = math.inline_extents(fs, k * d);
    let view_w = (math.width + 4.).max(16. * d);
    EqGeom {
        ix,
        display,
        adv: (view_w + 2.).min(row_w),
        box_y: if caption { [0., 0.] } else { [top, bottom] },
        view: [1., top, view_w, bottom - top],
        placeholder: false,
        ext: None,
        body: EqBody::Math { at: [1. + 2. * d, base], tag_at: None, math },
    }
}

fn font_for(spec: &TextSpec, m: &Marks) -> Font {
    let family: SharedString = if spec.mono || m.code { theme::mono_font().into() } else if let Some(f) = spec.font { f.into() } else if spec.doc_font { theme::body_font().into() } else { theme::ui_family().into() };
    Font {
        family,
        features: FontFeatures::default(),
        fallbacks: if spec.font == Some(theme::DOC_UI_FONT) { None } else { Some(fallbacks_default()) },
        weight: if m.bold { bold_weight() } else { spec.weight },
        style: if m.italic || spec.italic { FontStyle::Italic } else { FontStyle::Normal },
    }
}

fn bold_weight() -> FontWeight {
    FontWeight(theme::style().num("strong.weight"))
}

fn span_color(spec: &TextSpec, m: &Marks) -> Hsla {
    if m.link.is_some() {
        return Theme::link();
    }
    let st = theme::style();
    let own = if spec.mono { None } else if m.code { st.color("code.color") } else if m.bold { st.color("strong.color") } else if m.italic { st.color("em.color") } else { None };
    let c = match m.text_color.as_ref().and_then(|c| theme::text_color(&c.0)) {
        Some(c) if spec.dim_marks => c.opacity(0.7),
        Some(c) => c,
        None => own.unwrap_or(spec.color),
    };
    if m.strike && !crate::settings::feishu() { c.opacity(c.a * 0.65) } else { c }
}

fn mark_bg(spec: &TextSpec, m: &Marks) -> Option<Hsla> {
    m.bg_color.as_ref().and_then(|c| theme::bg_color(&c.0)).map(|c| if spec.dim_marks { c.opacity(0.7) } else { c })
}

pub fn run_colors(spec: &TextSpec, m: &Marks) -> (Hsla, Option<Hsla>) {
    let (ink, bg) = (span_color(spec, m), mark_bg(spec, m));
    (match bg { Some(b) => crate::theme::on_mark(ink, b), None => ink }, bg)
}

use crate::editor_ui::{cjk_punct_font, is_cjk_punct};

#[cfg(target_vendor = "apple")]
const QUOTE_FONT: &str = "Helvetica Neue";
#[cfg(target_os = "windows")]
const QUOTE_FONT: &str = "Segoe UI";
#[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
const QUOTE_FONT: &str = crate::theme::SYSTEM_FONT;

const EQ_STAND_IN: &str = "\u{2013}";

pub struct PlacedEq {
    origin: Point<Pixels>,
    view: Bounds<Pixels>,
    hitbox: Hitbox,
    geom: Rc<EqGeom>,
}

pub struct Prepaint {
    placed: Vec<PlacedEq>,
    sx: Pixels,
}

thread_local! {
    static EQ_PRESSED: std::cell::Cell<Option<(BlockId, usize)>> = const { std::cell::Cell::new(None) };
}

fn is_quote(ch: char) -> bool {
    matches!(ch, '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}')
}

fn cjk_quotes(text: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let chinese = |j: Option<usize>| j.and_then(|j| chars.get(j)).is_some_and(|&(_, ch)| is_cjk(ch) || is_cjk_punct(ch));
    let mut on: Vec<bool> = (0..chars.len()).map(|i| is_quote(chars[i].1) && (chinese(i.checked_sub(1)) || chinese(Some(i + 1)))).collect();
    let (mut double, mut single) = (vec![], vec![]);
    for (i, &(_, ch)) in chars.iter().enumerate() {
        let open = match ch {
            '\u{201C}' => { double.push(i); continue }
            '\u{2018}' => { single.push(i); continue }
            '\u{201D}' => double.pop(),
            '\u{2019}' => single.pop(),
            _ => continue,
        };
        if let Some(o) = open {
            let both = on[o] || on[i];
            (on[o], on[i]) = (both, both);
        }
    }
    chars.iter().zip(on).filter(|(_, on)| *on).map(|(&(at, _), _)| at).collect()
}

pub fn build_runs(
    text: &RichText,
    spec: &TextSpec,
    marked: Option<&Range<usize>>,
    highlight: Option<&Vec<crate::highlight::StyledSpan>>,
) -> Vec<TextRun> {
    let mut runs = vec![];
    let ascii = text.text.is_ascii();
    let chinese_quotes = if !ascii && text.text.chars().any(is_quote) { cjk_quotes(&text.text) } else { vec![] };
    let tags: Vec<Range<usize>> = if spec.mono || !spec.doc_font || !text.text.as_bytes().contains(&b'#') { vec![] } else { fdl_core::props::tag_spans(&text.text).into_iter().map(|(r, _)| r).collect() };
    for (range, m) in text.spans() {
        let mut cuts = vec![range.start, range.end];
        for t in &tags { cuts.push(t.start.clamp(range.start, range.end)); cuts.push(t.end.clamp(range.start, range.end)); }
        if let Some(mr) = marked {
            cuts.push(mr.start.clamp(range.start, range.end));
            cuts.push(mr.end.clamp(range.start, range.end));
        }
        if let Some(h) = highlight {
            for (r, _, _) in h {
                cuts.push(r.start.clamp(range.start, range.end));
                cuts.push(r.end.clamp(range.start, range.end));
            }
        }
        if !ascii {
            for (i, ch) in text.text[range.clone()].char_indices() {
                if is_quote(ch) || is_cjk_punct(ch) {
                    cuts.push(range.start + i);
                    cuts.push(range.start + i + ch.len_utf8());
                }
            }
        }
        if cuts.len() > 2 {
            cuts.sort();
            cuts.dedup();
        }
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a >= b {
                continue;
            }
            let mut color = span_color(spec, m);
            if !m.code && m.link.is_none() && tags.iter().any(|t| t.start <= a && b <= t.end) { color = Theme::link(); }
            let mut hl_style = crate::highlight::SpanStyle::default();
            if let Some(h) = highlight {
                let i = h.partition_point(|(r, _, _)| r.end <= a);
                if let Some((_, hc, st)) = h.get(i).filter(|(r, _, _)| r.start <= a && b <= r.end) {
                    color = *hc;
                    hl_style = *st;
                }
            }
            let in_marked = marked.is_some_and(|mr| mr.start <= a && b <= mr.end && mr.start < mr.end);
            let link_line = m.link.is_some() && !m.underline && !in_marked && theme::style().flag("a.underline");
            let underline = if link_line {
                Some(UnderlineStyle { thickness: px(1.), color: Some(theme::style().color("a.underline-color").unwrap_or(color)), wavy: false })
            } else if in_marked || m.underline || (spec.link_underline && m.link.is_some()) {
                Some(UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false })
            } else {
                None
            };
            let mut font = font_for(spec, m);
            if !spec.mono && !m.code {
                let own = crate::fonts::own_glyphs(&font.family);
                if text.text[a..b].chars().all(is_quote) {
                    match (chinese_quotes.binary_search(&a).is_ok(), own.cjk_punct, cjk_punct_font()) {
                        (true, true, _) => {}
                        (true, false, Some(f)) => font.family = f.into(),
                        _ if !own.quotes => font.family = QUOTE_FONT.into(),
                        _ => {}
                    }
                } else if !own.cjk_punct && text.text[a..b].chars().all(is_cjk_punct) && let Some(f) = cjk_punct_font() {
                    font.family = f.into();
                }
            }
            if hl_style.italic {
                font.style = FontStyle::Italic;
            }
            if hl_style.bold {
                font.weight = bold_weight();
            }
            if m.code && !spec.mono {
                font.weight = if m.bold { bold_weight() } else { FontWeight::NORMAL };
            }
            let background_color = mark_bg(spec, m);
            let strikethrough = hl_style.strike.then_some(StrikethroughStyle { thickness: px(1.), color: Some(color) });
            let fonts = match &spec.font_runs { Some(f) => f(&text.text[a..b]), None => vec![(b - a, font)] };
            for (len, font) in fonts {
                runs.push(TextRun {
                    len,
                    font,
                    color: match background_color { Some(b) => crate::theme::on_mark(color, b), None => color },
                    background_color,
                    underline,
                    strikethrough,
                });
            }
        }
    }
    runs
}

impl Element for RichTextElement {
    type RequestLayoutState = Rc<RefCell<LayoutState>>;
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let font_size = px(self.spec.size);
        let line_height = px(self.spec.line_height);
        let fixed = self.spec.metrics.is_some();
        let mut has_inline = false;
        let mut has_eq = false;
        let mut has_reminder = false;
        let mut has_unknown_inline = false;
        for r in &self.text.runs {
            if let Some(obj) = r.marks.inline.as_ref() {
                has_inline = true;
                if obj.equation().is_some() {
                    has_eq = true;
                } else if obj.reminder().is_some() {
                    has_reminder = true;
                } else if obj.button().is_none() && obj.file().is_none() && obj.doc_link().is_none() && obj.footnote().is_none() {
                    has_unknown_inline = true;
                }
            }
        }
        let can_cache = !has_reminder
            && !has_unknown_inline
            && self.button_edit.is_none()
            && self.spec.font_runs.is_none()
            && self.spec.breaks.is_none();
        let (sig, base_fx, base_sip, text_len) = if can_cache {
            let sig = env_sig();
            let mut dual = DualHasher::new();
            hash_prepared_inputs(
                &self.text,
                &self.spec,
                self.align,
                self.placeholder.as_ref(),
                self.placeholder_color,
                self.marked.as_ref(),
                self.highlight.as_deref(),
                self.eq_counter,
                has_eq,
                &mut dual,
            );
            let (fx, sip) = dual.finish_pair();
            (sig, fx, sip, self.text.text.len())
        } else {
            (0, 0, 0, 0)
        };
        let state = Rc::new(RefCell::new(LayoutState {
            prepared: None,
            text: Some(std::mem::take(&mut self.text)),
        }));
        let wrap = self.spec.wrap;
        let align = self.align;
        let eq_counter = self.eq_counter;
        let spec = self.spec.clone();
        let placeholder = self.placeholder.clone();
        let placeholder_color = self.placeholder_color;
        let marked = self.marked.clone();
        let highlight = self.highlight.clone();
        let button_edit = self.button_edit.clone();
        let mut style = Style::default();
        let fit = self.fit_content && !wrap;
        if fit { style.min_size.width = relative(1.).into(); style.flex_shrink = 0.; } else { style.size.width = relative(1.).into() }
        let st = state.clone();
        let layout_id = window.request_measured_layout(style, move |known, available, window, _cx| {
            let wrap_width = if wrap {
                known.width.or(match available.width {
                    AvailableSpace::Definite(x) => Some(x),
                    _ => None,
                })
            } else {
                None
            };
            if let Some(p) = st.borrow().prepared.as_ref()
                && p.wrap_width == wrap_width
            {
                return size(known.width.unwrap_or(if fit { p.width } else { px(0.) }), p.height);
            }
            let row_w = wrap_width.or(known.width).map_or(f32::INFINITY, f32::from);
            let cache_key = can_cache.then(|| PreparedKey {
                fx: base_fx,
                sip: base_sip,
                wrap_bits: wrap_width.map_or(u32::MAX, |w| f32_bits(f32::from(w))),
                row_w_bits: if has_inline { f32_bits(row_w) } else { 0 },
                text_len,
            });
            if let Some(key) = cache_key
                && let Some(hit) = prepared_get(sig, key)
            {
                let h = hit.height;
                let w = hit.width;
                st.borrow_mut().prepared = Some(hit);
                return size(known.width.unwrap_or(w), h);
            }
            let metrics = spec.metrics.map(|(a, d)| (px(a), px(d))).unwrap_or_else(|| {
                let ts = window.text_system();
                let id = ts.resolve_font(&font_for(&spec, &Marks::default()));
                (ts.ascent(id, font_size), px(f32::from(ts.descent(id, font_size)).abs()))
            });
            let (text, runs, eq_src, code_spans, has_rtl, centered_lone) = {
                let st_ref = st.borrow();
                let src_text = st_ref.text.as_ref().unwrap();
                let centered_lone = align == Align::Center && src_text.text == "\u{fffc}";
                let mut eq_src: Vec<(usize, ObjSrc)> = vec![];
                let (text, runs) = if src_text.is_empty() {
                    match &placeholder {
                        Some(ph) => {
                            let mut pspec = spec.clone();
                            pspec.color = placeholder_color.unwrap_or(Theme::block_placeholder());
                            let rt = RichText::plain(ph.to_string());
                            let runs = build_runs(&rt, &pspec, None, None);
                            (ph.clone(), runs)
                        }
                        None => (SharedString::default(), vec![]),
                    }
                } else {
                    let hl = highlight.as_deref().map(|lang| crate::highlight::styled_spans(lang, &src_text.text));
                    let mut runs = build_runs(src_text, &spec, marked.as_ref(), hl.as_ref());
                    let mut raw = src_text.text.clone();
                    if has_inline {
                        for (r, m) in src_text.spans() {
                            let Some(obj) = m.inline.as_ref() else { continue };
                            if let Some(src) = obj.equation() {
                                let eq_color = span_color(&spec, m);
                                for (i, _) in src_text.text[r.clone()].char_indices() {
                                    eq_src.push((r.start + i, ObjSrc::Eq(src.to_string(), eq_color)));
                                }
                            } else if let Some(f) = obj.file() {
                                for (i, _) in src_text.text[r.clone()].char_indices() {
                                    eq_src.push((r.start + i, ObjSrc::File(f.clone())));
                                }
                            } else if let Some(l) = obj.doc_link() {
                                for (i, _) in src_text.text[r.clone()].char_indices() {
                                    eq_src.push((r.start + i, ObjSrc::Doc(l.clone())));
                                }
                            } else if let Some(id) = obj.footnote() {
                                for (i, _) in src_text.text[r.clone()].char_indices() {
                                    eq_src.push((r.start + i, ObjSrc::Note(id.to_string())));
                                }
                            } else if let Some(&rm) = obj.reminder() {
                                for (i, _) in src_text.text[r.clone()].char_indices() {
                                    eq_src.push((r.start + i, ObjSrc::Rem(rm)));
                                }
                            } else if let Some(b) = obj.button() {
                                for (i, _) in src_text.text[r.clone()].char_indices() {
                                    let ix = r.start + i;
                                    match &button_edit {
                                        Some((e, pb)) if *e == ix => eq_src.push((ix, ObjSrc::Btn(pb.clone(), true))),
                                        _ => eq_src.push((ix, ObjSrc::Btn(b.clone(), false))),
                                    }
                                }
                            }
                        }
                    }
                    if !eq_src.is_empty() {
                        for (ix, _) in &eq_src {
                            raw.replace_range(*ix..*ix + 3, EQ_STAND_IN);
                        }
                        let mut off = 0;
                        for run in &mut runs {
                            if eq_src.iter().any(|(ix, _)| *ix >= off && *ix < off + run.len) {
                                run.color = transparent_black();
                                run.background_color = None;
                                run.underline = None;
                            }
                            off += run.len;
                        }
                    }
                    (SharedString::from(raw), runs)
                };
                let code_spans: Vec<Range<usize>> = if src_text.is_empty() || spec.mono || spec.breaks.is_some() {
                    vec![]
                } else {
                    code_ranges(src_text)
                };
                let has_rtl = !src_text.text.is_ascii() && bidi::has_rtl(&src_text.text);
                (text, runs, eq_src, code_spans, has_rtl, centered_lone)
            };
            let code_room = code_edge(&spec);
            let spacing = px(spec.letter_spacing);
            let justify = align == Align::Justify;
            let fs = spec.size;
            let custom = spacing != px(0.) || !eq_src.is_empty() || spec.breaks.is_some() || justify || !code_spans.is_empty();
            let mut lines = window
                .text_system()
                .shape_text(text, font_size, &runs, if custom { None } else { wrap_width }, None)
                .unwrap_or_default();
            let mut eqno = eq_counter;
            let eqs: Vec<Rc<EqGeom>> = eq_src
                .iter()
                .map(|(ix, src)| match src {
                    ObjSrc::Eq(src, eq_color) => {
                        let g = Rc::new(eq_geom(*ix, src, centered_lone, fs, spec.caption_math, row_w, *eq_color, eqno, window));
                        eqno += math::numbers_in(src);
                        g
                    }
                    ObjSrc::Btn(b, editing) => Rc::new(button_geom(*ix, b, *editing, &spec, row_w, window)),
                    ObjSrc::File(f) => Rc::new(file_geom(*ix, f, &spec, row_w, window)),
                    ObjSrc::Rem(r) => Rc::new(reminder_geom(*ix, r, &spec, window)),
                    ObjSrc::Doc(l) => Rc::new(doc_geom(*ix, l, &spec, row_w, window)),
                    ObjSrc::Note(id) => Rc::new(note_geom(*ix, id, &spec, window)),
                })
                .collect();
            let mut start = 0;
            let mut out = Vec::with_capacity(lines.len());
            let mut all_row_starts = Vec::with_capacity(lines.len());
            let mut rows = vec![];
            let mut h = px(0.);
            let mut w = px(0.);
            for mut l in lines.drain(..) {
                let len = l.len();
                let line_eqs: Vec<&EqGeom> = eqs.iter().map(|e| &**e).filter(|e| e.ix >= start && e.ix < start + len).collect();
                if let Some(b) = &spec.breaks {
                    let br = b(&l.text);
                    break_line(&mut l, &br);
                } else if custom {
                    let edges: Vec<(usize, Pixels)> = code_spans.iter().flat_map(|r| [r.start, r.end]).filter(|&i| i >= start && i <= start + len).map(|i| (i - start, px(code_room))).collect();
                    adjust_line(&mut l, spacing, &line_eqs, start, wrap_width, justify, &edges);
                }
                let (ascent, descent) = metrics;
                let src = &l.unwrapped_layout;
                if fixed || (src.ascent - ascent).abs() > px(0.01) || (src.descent - descent).abs() > px(0.01) {
                    let layout = LineLayout { font_size: src.font_size, width: src.width, ascent, descent, runs: src.runs.clone(), len: src.len };
                    let wrapped = WrappedLineLayout { unwrapped_layout: std::sync::Arc::new(layout), wrap_boundaries: l.wrap_boundaries().into(), wrap_width: l.wrap_width };
                    let target: &mut std::sync::Arc<WrappedLineLayout> = &mut l;
                    *target = std::sync::Arc::new(wrapped);
                }
                let layout = &l.unwrapped_layout;
                let base = (line_height - layout.ascent - layout.descent) / 2. + layout.ascent;
                let mut rs = row_starts(&l);
                let mut cuts: Vec<usize> = rs.iter().map(|r| r.0).collect();
                cuts.push(len + 1);
                for c in cuts.windows(2) {
                    let (mut top, mut bottom) = (px(0.), line_height);
                    for e in line_eqs.iter().filter(|e| e.ix - start >= c[0] && e.ix - start < c[1]) {
                        if let Some([t, b]) = e.ext {
                            top = top.min(px(t));
                            bottom = bottom.max(px(b));
                            continue;
                        }
                        let mid = base - px(EQ_MIDDLE * fs);
                        top = top.min(mid + px(e.box_y[0]));
                        bottom = bottom.max(mid + px(e.box_y[1]));
                    }
                    rows.push((bottom - top, -top));
                    h += bottom - top;
                }
                rs.push((len, layout.width));
                all_row_starts.push(rs);
                w = w.max(l.width());
                out.push((start, l));
                start += len + 1;
            }
            if out.is_empty() {
                h = line_height;
            }
            let prepared = Rc::new(Prepared {
                lines: Rc::new(out),
                row_starts: all_row_starts,
                wrap_width,
                line_height,
                rows,
                height: h,
                width: w,
                eqs,
                code_spans: Rc::new(code_spans),
                has_rtl,
            });
            if let Some(key) = cache_key {
                prepared_insert(sig, key, Rc::clone(&prepared));
            }
            st.borrow_mut().prepared = Some(prepared);
            size(known.width.unwrap_or(w), h)
        });
        (layout_id, state)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(t) = state.borrow_mut().text.take() {
            self.text = t;
        }
        let bounds = self.spec.shifted(bounds);
        let Some(p) = state.borrow_mut().prepared.take() else { return Prepaint { placed: vec![], sx: px(0.) } };
        let sx = match &self.scroll {
            Some(cell) if !self.spec.wrap && p.lines.len() == 1 => {
                let (start, line) = &p.lines[0];
                let i = self.caret.unwrap_or(0).saturating_sub(*start);
                let l = &line.unwrapped_layout;
                let rtl = if bidi::has_rtl(&line.text) { bidi::x_for_index(l, &line.text, px(0.)..l.width, i) } else { None };
                let caret_x = rtl.unwrap_or_else(|| l.x_for_index(i));
                let s = hscroll(line.unwrapped_layout.width, caret_x, bounds.size.width, cell.get());
                cell.set(s);
                s
            }
            Some(cell) => {
                cell.set(px(0.));
                px(0.)
            }
            None => px(0.),
        };
        let text_origin = point(bounds.left() - sx, bounds.top());
        let lh = p.line_height;
        let mut rows = Vec::with_capacity(p.rows.len());
        let mut hard_tops = Vec::with_capacity(p.rows.len());
        let mut hard_top_ranges = Vec::with_capacity(p.lines.len());
        let mut y = px(0.);
        let showing_placeholder = self.text.is_empty();
        let mut heights = p.rows.iter();
        for (hi, (start, line)) in p.lines.iter().enumerate() {
            let top_start = hard_tops.len();
            let bounds_ix = &p.row_starts[hi];
            let align = effective_align(self.align, self.spec.mono, &line.text);
            for w in bounds_ix.windows(2) {
                let (a, xa) = w[0];
                let (b, xb) = w[1];
                let width = xb - xa;
                let align_dx = match align {
                    Align::Left | Align::Justify => px(0.),
                    Align::Center => ((bounds.size.width - width) / 2.).max(px(0.)),
                    Align::Right => (bounds.size.width - width).max(px(0.)),
                };
                let (ra, rb) = if showing_placeholder { (0, 0) } else { (start + a, start + b) };
                let (h, base_dy) = heights.next().copied().unwrap_or((lh, px(0.)));
                rows.push(Row { range: ra..rb, hard: hi, y, h, base_dy, x0: xa, x1: xb, align_dx });
                hard_tops.push(y + base_dy);
                y += h;
            }
            hard_top_ranges.push(top_start..hard_tops.len());
        }
        let mut layout = TextLayout {
            bounds: Bounds::new(text_origin, bounds.size),
            lines: Rc::clone(&p.lines),
            rows,
            line_height: lh,
            mono: self.spec.mono,
            eqs: vec![],
            buttons: vec![],
            code_spans: Rc::clone(&p.code_spans),
            hard_tops,
            hard_top_ranges,
            has_rtl: p.has_rtl,
        };
        let mut placed = Vec::with_capacity(p.eqs.len());
        for e in &p.eqs {
            let ri = layout.row_for(e.ix);
            let Some(r) = layout.rows.get(ri) else { continue };
            let l = &layout.lines[r.hard].1.unwrapped_layout;
            let x = layout.inline_x_in_row(r, e.ix) - r.x0 + r.align_dx;
            let base = (lh - l.ascent - l.descent) / 2. + l.ascent;
            let line_top = bounds.top() + r.y + r.base_dy;
            let origin = point(text_origin.x + x, if e.ext.is_some() { line_top } else { line_top + base - px(EQ_MIDDLE * self.spec.size) });
            let [vx, vy, vw, vh] = e.view;
            let view = Bounds::new(point(origin.x + px(vx), origin.y + px(vy)), size(px(vw), px(vh)));
            if e.ext.is_some() {
                layout.buttons.push((e.ix, view));
            } else {
                layout.eqs.push((e.ix, view));
            }
            let hitbox = window.insert_hitbox(view, HitboxBehavior::Normal);
            placed.push(PlacedEq { origin, view, hitbox, geom: Rc::clone(e) });
        }
        let prev_dy = self.cache.borrow().get(&self.id).and_then(|l| l.rows.first()).map(|r| r.base_dy);
        let next_dy = layout.rows.first().map(|r| r.base_dy);
        self.cache.borrow_mut().insert(self.id, layout);
        if next_dy.is_some_and(|d| d > px(0.5)) && prev_dy != next_dy {
            window.request_animation_frame();
        }
        Prepaint { placed, sx }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let bounds = self.spec.shifted(bounds);
        let cache = self.cache.borrow();
        let Some(layout) = cache.get(&self.id) else { return };
        let lh = layout.line_height;
        let gpui_align = |line: &WrappedLine| match effective_align(self.align, self.spec.mono, &line.text) {
            Align::Left | Align::Justify => TextAlign::Left,
            Align::Center => TextAlign::Center,
            Align::Right => TextAlign::Right,
        };
        let content = px(self.spec.size * 1.3125).min(lh);
        let top = (lh - content) / 2.;
        let line_y = (top + content + px(2.)).min(lh - px(1.));
        let all = merged(self.comments.iter().map(|(r, _)| r.clone()));
        let on = merged(self.comments.iter().filter(|(_, a)| *a).map(|(r, _)| r.clone()));
        for range in all.iter().flat_map(|r| without(r.clone(), &on)) {
            for r in layout.rects_for(range) {
                window.paint_quad(fill(Bounds::new(point(r.left(), r.top() + line_y), size(r.size.width, px(2.))), Theme::comment_line().opacity(if crate::theme::dark() { 0.7 } else { 0.55 })));
            }
        }
        for range in on {
            for r in layout.rects_for(range) {
                window.paint_quad(fill(Bounds::new(point(r.left(), r.top() + top), size(r.size.width, line_y - top)), Theme::comment_bg()));
                window.paint_quad(fill(Bounds::new(point(r.left(), r.top() + line_y), size(r.size.width, px(2.))), Theme::comment_line()));
            }
        }
        if !layout.code_spans.is_empty() {
            let room = if layout.has_rtl { px(0.) } else { px(code_edge(&self.spec)) };
            for range in layout.code_spans.iter() {
                let rects = layout.rects_for(range.clone());
                let last = rects.len().saturating_sub(1);
                for (k, r) in rects.into_iter().enumerate() {
                    let r = if k == last { Bounds::from_corners(r.origin, point(r.right() - room, r.bottom())) } else { r };
                    let inset = if crate::settings::feishu() { px(3.) } else { ((r.size.height - px(self.spec.size * 1.32)) / 2.).max(px(0.)) };
                    let (pad, radius) = (theme::style().num("code.pad"), theme::style().num("code.radius"));
                    let r = Bounds::from_corners(point(r.left() - px(pad), r.top() + inset), point(r.right() + px(pad), r.bottom() - inset));
                    let chip_bg = crate::theme::glass_surface_fill(if crate::settings::feishu() { theme::style().color("code.bg").unwrap_or_else(Theme::bg_overlay) } else { Theme::code_chip() });
                    let chip_border = if crate::settings::feishu() { theme::style().color("code.border").unwrap_or_else(Theme::line_border) } else { Theme::code_chip_border() };
                    window.paint_quad(
                        quad(r, px(radius), chip_bg, px(1.), chip_border, BorderStyle::Solid),
                    );
                }
            }
        }
        let dx = if self.text.is_empty() { px(self.placeholder_dx) } else { px(0.) };
        let sx = prepaint.sx;
        let o = point(bounds.left() + dx - sx, bounds.top());
        let ell = (self.spec.ellipsis && !self.spec.wrap).then(|| {
            let runs = [TextRun { len: "…".len(), font: font_for(&self.spec, &Marks::default()), color: self.spec.color, background_color: None, underline: None, strikethrough: None }];
            window.text_system().shape_line("…".into(), px(self.spec.size), &runs, None)
        });
        let cut: Vec<Option<(Bounds<Pixels>, bool)>> = if let Some(ell) = &ell {
            let v: Vec<Option<(Bounds<Pixels>, bool)>> = layout.lines.iter().enumerate().map(|(hi, (_, line))| {
                let l = &line.unwrapped_layout;
                if l.width <= bounds.size.width + px(0.5) { return None }
                let room = bounds.size.width - ell.width;
                let rtl = bidi::rtl_line(&line.text);
                let keep = if bidi::has_rtl(&line.text) {
                    bidi::ellipsis_keep(l, &line.text, room, rtl)
                } else {
                    line.text.char_indices().map(|(i, c)| l.x_for_index(i + c.len_utf8())).take_while(|x| *x <= room).last().unwrap_or(px(0.))
                };
                let top = layout.rows.iter().find(|r| r.hard == hi).map_or(px(0.), |r| r.y);
                let left = if rtl { bounds.right() - keep } else { bounds.left() };
                Some((Bounds::new(point(left, bounds.top() + top), size(keep, lh)), rtl))
            }).collect();
            CUT.with(|c| { let mut c = c.borrow_mut(); if v.iter().any(Option::is_some) { c.insert(self.id); } else { c.remove(&self.id); } });
            v
        } else {
            CUT.with(|c| {
                let mut c = c.borrow_mut();
                if !c.is_empty() { c.remove(&self.id); }
            });
            vec![]
        };
        let cut_at = |hi: usize| cut.get(hi).copied().flatten();
        let clipped = |hi: usize, window: &mut Window, f: &mut dyn FnMut(&mut Window)| match cut_at(hi) {
            Some((c, _)) => window.with_content_mask(Some(ContentMask { bounds: c }), |w| f(w)),
            None => f(window),
        };
        let align_of = |hi: usize, line: &WrappedLine| match cut_at(hi) {
            Some((_, true)) => TextAlign::Right,
            Some((_, false)) => TextAlign::Left,
            None => gpui_align(line),
        };
        let has_ann = !self.text.is_empty() && !self.spec.mono && self.text.runs.iter().any(|r| r.marks.annotation.is_some());
        if has_ann {
            self.paint_annotations(layout, true, window);
        }
        for (hi, (_, line)) in layout.lines.iter().enumerate() {
            let tops = &layout.hard_tops[layout.hard_top_ranges[hi].clone()];
            clipped(hi, window, &mut |window| { let _ = line.paint_background_rows(o, lh, tops, align_of(hi, line), Some(bounds), window, cx); });
        }
        if let Some(sel) = &self.selection {
            let rects = if self.line_select {
                if self.text.is_empty() { vec![Bounds::new(bounds.origin, size(bounds.size.width, lh))] }
                else { layout.rows.iter().filter(|r| r.range.start <= sel.end && (r.range.end > sel.start || r.range.start >= sel.start)).map(|r| Bounds::new(point(bounds.left(), bounds.top() + r.y), size(bounds.size.width, r.h))).collect() }
            } else if self.text.is_empty() {
                vec![Bounds::new(bounds.origin, size(px(5.), lh))]
            } else {
                let mut parts = vec![];
                let mut a = sel.start;
                let mut objs: Vec<usize> = layout.eqs.iter().chain(&layout.buttons).map(|(ix, _)| *ix).collect();
                objs.sort();
                for ix in objs.iter().filter(|ix| sel.start <= **ix && **ix < sel.end) {
                    if a < *ix {
                        parts.push(a..*ix);
                    }
                    a = ix + 3;
                }
                if a < sel.end || parts.is_empty() && a == sel.start {
                    parts.push(a..sel.end);
                }
                parts.into_iter().flat_map(|r| layout.rects_for(r)).collect()
            };
            for r in rects {
                window.paint_quad(fill(r, Theme::selection()));
            }
        }
        if self.show_caret && self.block_caret && let Some(c) = self.caret {
            let next = crate::editor::core::next_grapheme(&self.text.text, c);
            let rect = (c < self.text.len() && !self.text.text[c..].starts_with('\n'))
                .then(|| layout.rects_for(c..next).into_iter().next())
                .flatten()
                .filter(|r| r.size.width > px(0.));
            let (x, y, w) = match rect {
                Some(r) => (r.left(), r.top(), r.size.width),
                None => {
                    let p = if self.text.is_empty() { bounds.origin } else { layout.position_for(c) };
                    (p.x, p.y, px(self.spec.size * 0.55))
                }
            };
            let font_h = px(self.spec.size * 1.18);
            let mut color = Theme::caret();
            color.a = 0.35;
            window.paint_quad(fill(Bounds::new(point(x, y + (lh - font_h) / 2.), size(w, font_h)), color).corner_radii(px(1.)));
        }
        for eq in prepaint.placed.iter().filter(|e| e.geom.ext.is_none()) {
            let ix = eq.geom.ix;
            let selected = self.selection.as_ref().is_some_and(|s| s.start <= ix && ix + 3 <= s.end);
            let pressed = self.pressed(ix);
            let hovered = self.hovered(eq, window);
            let ph = eq.geom.placeholder;
            let bg = if selected {
                Some(Theme::block_selected())
            } else if pressed {
                Some(if ph { theme::c(craft::N400) } else { Theme::fill_pressed() })
            } else if hovered {
                Some(if ph { theme::c(craft::N350) } else { Theme::fill_hover_strong() })
            } else if ph {
                Some(theme::c(craft::N100))
            } else {
                None
            };
            if let Some(bg) = bg {
                window.paint_quad(fill(eq.view, bg).corner_radii(px(4.)));
            }
        }
        for (hi, (_, line)) in layout.lines.iter().enumerate() {
            let tops = &layout.hard_tops[layout.hard_top_ranges[hi].clone()];
            clipped(hi, window, &mut |window| { let _ = line.paint_rows(o, lh, tops, align_of(hi, line), Some(bounds), window, cx); });
            if let (Some((c, rtl)), Some(e)) = (cut_at(hi), &ell) {
                let x = if rtl { c.left() - e.width } else { c.right() };
                let _ = e.paint(point(x, c.top()), lh, TextAlign::Left, None, window, cx);
            }
        }
        for eq in prepaint.placed.iter() {
            let o = eq.origin;
            match &eq.geom.body {
                EqBody::Math { math, at, tag_at } => {
                    math.paint(point(o.x + px(at[0]), o.y + px(at[1])), window, cx);
                    if let (Some(tag), Some(t)) = (&math.tag, tag_at) {
                        tag.paint(point(o.x + px(t[0]), o.y + px(t[1])), window, cx);
                    }
                }
                EqBody::Button { .. } => self.paint_button(eq, window, cx),
                EqBody::File { .. } => self.paint_file(eq, window, cx),
                EqBody::Doc { .. } => self.paint_doc(eq, window, cx),
                EqBody::Reminder { .. } => self.paint_reminder(eq, window, cx),
                EqBody::Note { .. } => self.paint_note(eq, window, cx),
                EqBody::Text { line, at, icon } => {
                    let top = o.y + px(at[1]) - line.ascent;
                    let _ = line.paint(point(o.x + px(at[0]), top), line.ascent + line.descent, TextAlign::Left, None, window, cx);
                    if let Some(i) = icon {
                        let b = Bounds::new(point(o.x + px(i[0]), o.y + px(i[1])), size(px(14.), px(14.)));
                        let _ = window.paint_svg(
                            b,
                            "editor-icons/equation-error.svg".into(),
                            None,
                            TransformationMatrix::unit(),
                            theme::c(0xff9200),
                            cx,
                        );
                    }
                }
            }
        }
        self.listen_equations(&prepaint.placed, window);
        if !self.text.is_empty() {
            self.paint_strikes(layout, window);
        }
        if has_ann {
            self.paint_annotations(layout, false, window);
        }
        let box_h = (px(self.spec.size * 1.4)).min(lh);
        for (range, current) in &self.found {
            let color = if *current { theme::ca(0xff9200, 0.45) } else { theme::ca(0xfff100, 0.35) };
            for r in layout.rects_for(range.clone()) {
                let top = r.top() + (lh - box_h) / 2.;
                window.paint_quad(fill(Bounds::new(point(r.left(), top), size(r.size.width, box_h)), color));
            }
        }
        self.paint_spelling(layout, window);
        if (self.show_caret || self.glide.is_some())
            && !self.block_caret
            && let Some(c) = self.caret
        {
            let p = if self.text.is_empty() {
                let dx = match self.align {
                    Align::Left | Align::Justify => px(0.),
                    Align::Center => bounds.size.width / 2.,
                    Align::Right => bounds.size.width - px(2.),
                };
                point(bounds.left() + dx, bounds.top())
            } else if self.caret_row_end {
                layout.position_at_row_end(c)
            } else {
                layout.position_for(c)
            };
            let p = match &self.glide {
                Some(g) => {
                    let (p, moving) = g.step((self.id, c, self.caret_row_end), p, web_time::Instant::now());
                    if moving { window.request_animation_frame() }
                    p
                }
                None => p,
            };
            if !self.show_caret { return }
            let font_h = px(self.spec.size * 1.18);
            let top = p.y + (lh - font_h) / 2.;
            window.paint_quad(fill(Bounds::new(point(p.x, top), size(px(2.), font_h)), Theme::caret()).corner_radii(px(1.)));
        }
    }
}

thread_local! {
    static CUT: RefCell<std::collections::HashSet<BlockId>> = RefCell::new(Default::default());
}

pub fn was_cut(id: BlockId) -> bool { CUT.with(|c| c.borrow().contains(&id)) }

impl RichTextElement {
    fn pressed(&self, ix: usize) -> bool { !self.inert && EQ_PRESSED.get() == Some((self.id, ix)) }

    fn hovered(&self, eq: &PlacedEq, window: &Window) -> bool { !self.inert && eq.hitbox.is_hovered(window) }

    fn paint_button(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Button { line, font, default_color, color, disabled, editing, bh, wrap_h, pad } = &eq.geom.body else { return };
        let ix = eq.geom.ix;
        let v = eq.view;
        if self.selection.as_ref().is_some_and(|s| s.start <= ix && ix + 3 <= s.end) {
            window.paint_quad(fill(Bounds::new(v.origin, size(v.size.width, px(*wrap_h))), Theme::selection()));
        }
        let pal = crate::editor::button::palette(color);
        let pressed = self.pressed(ix);
        let hovered = self.hovered(eq, window);
        let (bg, tc) = if *disabled {
            (if color.starts_with("deep") { pal.disabled_bg } else { pal.bg }, Theme::text_disabled())
        } else if pressed {
            (pal.active_bg, pal.active_text)
        } else if hovered {
            (pal.hover_bg, pal.hover_text)
        } else {
            (pal.bg, pal.text)
        };
        let lifted = !*disabled && (pressed || hovered || *editing);
        let shadows = if lifted { crate::editor::button::shadow_s4() } else { crate::editor::button::shadow_s1() };
        let radius = px(5.);
        window.paint_drop_shadows(v, Corners::all(radius), &shadows);
        window.paint_quad(fill(v, bg).corner_radii(radius));
        let dim = if self.spec.strike_all { 0.7 } else { 1. };
        if self.spec.strike_all {
            let y = v.top() + (v.size.height - px(1.6)) * 0.55;
            window.paint_quad(fill(Bounds::new(point(v.left(), y), size(v.size.width, px(1.6))), theme::c(craft::N600)));
        }
        let want = tc.opacity(dim);
        let shaped = (want != *default_color).then(|| {
            let run = TextRun { len: line.text.len(), font: font.clone(), color: want, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(line.text.clone(), line.font_size, &[run], None)
        });
        let paint_line = shaped.as_ref().unwrap_or(line);
        let clip = Bounds::new(point(v.left() + px(*pad), v.top()), size((v.size.width - px(pad * 2.)).max(px(0.)), v.size.height));
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            let _ = paint_line.paint(point(v.left() + px(*pad), v.top()), px(*bh), TextAlign::Left, None, window, cx);
        });
    }

    fn paint_file(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::File { line, font, default_color, kind, icon, text_x } = &eq.geom.body else { return };
        let ix = eq.geom.ix;
        let v = eq.view;
        if self.selection.as_ref().is_some_and(|s| s.start <= ix && ix + 3 <= s.end) {
            window.paint_quad(fill(v, Theme::selection()));
        }
        let o = eq.origin;
        let ib = Bounds::new(point(o.x + px(icon[0]), o.y + px(icon[1])), size(px(icon[2]), px(icon[2])));
        crate::editor::file::paint_type_icon(*kind, ib, window, cx);
        let color = if self.hovered(eq, window) { Theme::link_hover() } else { Theme::link() };
        let shaped = (color != *default_color).then(|| {
            let run = TextRun { len: line.text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(line.text.clone(), line.font_size, &[run], None)
        });
        let paint_line = shaped.as_ref().unwrap_or(line);
        let clip = Bounds::new(point(o.x + px(*text_x), v.top()), size((v.size.width - px(text_x + 2.)).max(px(0.)), v.size.height));
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            let _ = paint_line.paint(point(o.x + px(*text_x), v.top()), v.size.height, TextAlign::Left, None, window, cx);
        });
    }

    fn paint_doc(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Doc { line, font, default_color, emoji, deleted, icon, text_x } = &eq.geom.body else { return };
        let ix = eq.geom.ix;
        let v = eq.view;
        let hovered = !deleted && self.hovered(eq, window);
        if self.selection.as_ref().is_some_and(|s| s.start <= ix && ix + 3 <= s.end) {
            window.paint_quad(fill(v, Theme::selection()));
        }
        let o = eq.origin;
        let ib = Bounds::new(point(o.x + px(icon[0]), o.y + px(icon[1])), size(px(icon[2]), px(icon[2])));
        match emoji {
            Some(e) => {
                let _ = e.paint(point(ib.origin.x, v.top()), v.size.height, TextAlign::Left, None, window, cx);
            }
            None => {
                let c = if *deleted { Theme::text_disabled() } else { Theme::primary_500() };
                let _ = window.paint_svg(ib, "editor-icons/doc-blue.svg".into(), None, TransformationMatrix::unit(), c, cx);
                let _ = window.paint_svg(ib, "editor-icons/doc-blue-lines.svg".into(), None, TransformationMatrix::unit(), Theme::bg_body(), cx);
            }
        }
        let color = if *deleted { Theme::text_disabled() } else if hovered { Theme::link_hover() } else { Theme::link() };
        let shaped = (color != *default_color).then(|| {
            let run = TextRun { len: line.text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(line.text.clone(), line.font_size, &[run], None)
        });
        let paint_line = shaped.as_ref().unwrap_or(line);
        let clip = Bounds::new(point(o.x + px(*text_x), v.top()), size((v.size.width - px(text_x + 2.)).max(px(0.)), v.size.height));
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            let _ = paint_line.paint(point(o.x + px(*text_x), v.top()), v.size.height, TextAlign::Left, None, window, cx);
        });
    }

    fn paint_note(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Note { line, font, default_color, at } = &eq.geom.body else { return };
        let ix = eq.geom.ix;
        if self.selection.as_ref().is_some_and(|s| s.start <= ix && ix + 3 <= s.end) {
            window.paint_quad(fill(eq.view, Theme::selection()));
        }
        let color = if self.hovered(eq, window) { Theme::link_hover() } else { Theme::link() };
        let shaped = (color != *default_color).then(|| {
            let run = TextRun { len: line.text.len(), font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line(line.text.clone(), line.font_size, &[run], None)
        });
        let paint_line = shaped.as_ref().unwrap_or(line);
        let o = eq.origin;
        let _ = paint_line.paint(point(o.x + px(at[0]), o.y + px(at[1])), px(at[2]), TextAlign::Left, None, window, cx);
    }

    fn paint_reminder(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Reminder { line, icon, icon_color, filled, text_x } = &eq.geom.body else { return };
        let ix = eq.geom.ix;
        let v = eq.view;
        if self.selection.as_ref().is_some_and(|s| s.start <= ix && ix + 3 <= s.end) {
            window.paint_quad(fill(v, Theme::selection()));
        }
        let o = eq.origin;
        let ib = Bounds::new(point(o.x + px(icon[0]), o.y + px(icon[1])), size(px(icon[2]), px(icon[2])));
        let path = if *filled { "editor-icons/reminder-filled.svg" } else { "editor-icons/reminder.svg" };
        let _ = window.paint_svg(ib, path.into(), None, TransformationMatrix::unit(), *icon_color, cx);
        let lh = px(self.spec.line_height);
        let _ = line.paint(point(o.x + px(*text_x), o.y), lh, TextAlign::Left, None, window, cx);
    }

    fn listen_equations(&self, placed: &[PlacedEq], window: &mut Window) {
        if placed.is_empty() || self.inert {
            return;
        }
        let id = self.id;
        let hits: Vec<(Hitbox, usize, bool)> =
            placed.iter().map(|e| (e.hitbox.clone(), e.geom.ix, e.hitbox.is_hovered(window))).collect();
        for e in placed {
            let cursor = match &e.geom.body {
                EqBody::Doc { .. } | EqBody::Note { .. } => CursorStyle::PointingHand,
                EqBody::Button { disabled: false, .. } | EqBody::File { .. } | EqBody::Reminder { .. } => crate::design::CONTROL_CURSOR,
                _ => CursorStyle::Arrow,
            };
            window.set_cursor_style(cursor, &e.hitbox);
        }
        let hs = hits.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble && hs.iter().any(|(h, _, was)| h.is_hovered(window) != *was) {
                window.refresh();
            }
        });
        let hs = hits.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _| {
            if phase == DispatchPhase::Capture
                && ev.button == MouseButton::Left
                && let Some((_, ix, _)) = hs.iter().find(|(h, _, _)| h.is_hovered(window))
            {
                EQ_PRESSED.set(Some((id, *ix)));
                window.refresh();
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, _| {
            if phase == DispatchPhase::Capture && EQ_PRESSED.get().is_some_and(|(b, _)| b == id) {
                EQ_PRESSED.set(None);
                window.refresh();
            }
        });
    }

    fn paint_spelling(&self, layout: &TextLayout, window: &mut Window) {
        if self.spelling.is_empty() { return }
        let fs = self.spec.size;
        let font_h = fs * 1.18;
        for (range, grammar) in &self.spelling {
            let color = if *grammar { Theme::grammar() } else { Theme::spelling() };
            let style = UnderlineStyle { thickness: px(1.), color: Some(color), wavy: true };
            for r in layout.rects_for(range.clone()) {
                if r.size.width < px(1.) { continue }
                let y = r.top() + (r.size.height - px(font_h)) / 2. + px(fs * 1.02);
                window.paint_underline(point(r.left(), y), r.size.width, &style);
            }
        }
    }

    fn paint_annotations(&self, layout: &TextLayout, under: bool, window: &mut Window) {
        for run in super::annotate::runs(&self.text) {
            if super::annotate::look(run.annotation.kind).under != under { continue }
            let (progress, animating) = super::annotate::progress_for(self.id, run.start);
            if animating {
                window.request_animation_frame();
            }
            for (line_idx, r) in layout.rects_for(run.start..run.end).into_iter().enumerate() {
                let seed = super::annotate::seed_for(run.start, line_idx);
                super::annotate::paint_span(&run.annotation, r, self.spec.size, seed, progress, window);
            }
        }
    }

    fn paint_strikes(&self, layout: &TextLayout, window: &mut Window) {
        let font_h = self.spec.size * 1.3;
        let (thickness, at) = if self.spec.strike_all { (1.6f32.max(self.spec.size / 9.), 0.56) } else { ((self.spec.size / 10.).max(1.2), 0.5) };
        for (range, m) in self.text.spans() {
            if !(m.strike || self.spec.strike_all) || m.inline.is_some() {
                continue;
            }
            let color = span_color(&self.spec, m);
            for r in layout.rects_for(range) {
                let top = r.top() + (r.size.height - px(font_h)) / 2. + px(font_h * at - thickness / 2.);
                window.paint_quad(fill(Bounds::new(point(r.left(), top), size(r.size.width, px(thickness))), color));
            }
        }
    }
}

fn widen_rtl_runs(src: &LineLayout, ls: Pixels, eqs: &[(usize, f32)]) -> (Vec<ShapedRun>, Pixels) {
    let all: Vec<(usize, Pixels)> = src.runs.iter().flat_map(|r| r.glyphs.iter()).map(|g| (g.index, g.position.x)).collect();
    let mut shifts = vec![px(0.); all.len()];
    let mut acc = px(0.);
    let mut cluster_x0: Option<Pixels> = None;
    for k in 0..all.len() {
        let (ix, x) = all[k];
        if cluster_x0.is_none() { cluster_x0 = Some(x); }
        shifts[k] = acc;
        if all.get(k + 1).is_none_or(|n| n.0 != ix) {
            let next_x = all.get(k + 1).map_or(src.width, |n| n.1);
            let orig_w = (next_x - cluster_x0.unwrap_or(x)).max(px(0.));
            acc += ls;
            if let Some(&(_, adv)) = eqs.iter().find(|&&(eix, _)| eix == ix) {
                acc += px(adv) - orig_w;
            }
            cluster_x0 = None;
        }
    }
    let mut k = 0;
    let runs = src.runs.iter().map(|r| ShapedRun {
        font_id: r.font_id,
        glyphs: r.glyphs.iter().map(|g| {
            let mut g = g.clone();
            g.position.x += shifts[k];
            k += 1;
            g
        }).collect(),
    }).collect();
    (runs, src.width + acc)
}

fn code_ranges(text: &RichText) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    for (r, m) in text.spans() {
        if !m.code || r.is_empty() { continue }
        match out.last_mut() { Some(l) if l.end == r.start => l.end = r.end, _ => out.push(r) }
    }
    out
}

const CODE_GAP: f32 = 2.;
fn code_edge(spec: &TextSpec) -> f32 {
    if spec.mono { 0. } else { theme::style().num("code.pad") + CODE_GAP }
}

fn adjust_line(line: &mut WrappedLine, ls: Pixels, eqs: &[&EqGeom], start: usize, wrap_width: Option<Pixels>, justify: bool, edges: &[(usize, Pixels)]) {
    let text = line.text.clone();
    let src = line.unwrapped_layout.clone();
    if bidi::has_rtl(&text) {
        let eq_advs: Vec<(usize, f32)> = eqs.iter().map(|e| (e.ix - start, e.adv)).collect();
        let (runs, width) = widen_rtl_runs(&src, ls, &eq_advs);
        let layout = LineLayout { font_size: src.font_size, width, ascent: src.ascent, descent: src.descent, runs, len: src.len };
        let wraps = line.wrap_boundaries.clone();
        let wrapped: &mut std::sync::Arc<WrappedLineLayout> = line;
        *wrapped = std::sync::Arc::new(WrappedLineLayout { unwrapped_layout: std::sync::Arc::new(layout), wrap_boundaries: wraps, wrap_width });
        return;
    }
    let x_at = |ix: usize| {
        src.runs.iter().flat_map(|r| r.glyphs.iter()).find(|g| g.index >= ix).map_or(src.width, |g| g.position.x)
    };
    let mut shift = vec![px(0.); text.len() + 1];
    let mut n = 0;
    let mut acc = px(0.);
    for (i, ch) in text.char_indices() {
        acc += edges.iter().filter(|e| e.0 == i).map(|e| e.1).sum::<Pixels>();
        shift[i] = acc;
        n += 1;
        acc += ls;
        if let Some(e) = eqs.iter().find(|e| e.ix - start == i) {
            acc += px(e.adv) - (x_at(i + ch.len_utf8()) - x_at(i));
        }
    }
    acc += edges.iter().filter(|e| e.0 == text.len()).map(|e| e.1).sum::<Pixels>();
    shift[text.len()] = acc;
    let _ = n;
    let runs = src
        .runs
        .iter()
        .map(|r| ShapedRun {
            font_id: r.font_id,
            glyphs: r
                .glyphs
                .iter()
                .map(|g| {
                    let mut g = g.clone();
                    g.position.x += shift[g.index.min(text.len())];
                    g
                })
                .collect(),
        })
        .collect();
    let layout = LineLayout {
        font_size: src.font_size,
        width: src.width + acc,
        ascent: src.ascent,
        descent: src.descent,
        runs,
        len: src.len,
    };
    let marks: Vec<(usize, bool)> = eqs.iter().map(|e| (e.ix - start, e.display)).collect();
    let wraps = wrap_width.map(|w| wrap_spaced(&text, &layout, w, &marks)).unwrap_or_default();
    let mut layout = layout;
    if justify && let Some(w) = wrap_width {
        justify_rows(&text, &mut layout, &wraps, w);
    }
    let wrapped: &mut std::sync::Arc<WrappedLineLayout> = line;
    *wrapped = std::sync::Arc::new(WrappedLineLayout {
        unwrapped_layout: std::sync::Arc::new(layout),
        wrap_boundaries: wraps.into(),
        wrap_width,
    });
}

fn justify_gaps(text: &str, glyphs: &[(usize, Pixels)], start: usize, end: usize, row_end: Pixels, width: Pixels) -> Vec<(usize, Pixels)> {
    if end <= start + 1 {
        return vec![];
    }
    let mut visible_end = row_end;
    let mut k = end;
    while k > start + 1 && text[glyphs[k - 1].0..].starts_with(' ') {
        let next = glyphs.get(k).map_or(row_end, |g| g.1);
        visible_end -= next - glyphs[k - 1].1;
        k -= 1;
    }
    let extra = width - (visible_end - glyphs[start].1);
    if extra <= px(0.) {
        return vec![];
    }
    let mut offsets = vec![];
    for g in &glyphs[start + 1..k] {
        let ix = g.0;
        let cur = text[ix..].chars().next().unwrap_or('\0');
        let prev = text[..ix].chars().next_back().unwrap_or('\0');
        if prev == ' ' || is_cjk(prev) && is_cjk(cur) {
            offsets.push(ix);
        }
    }
    if offsets.is_empty() {
        return vec![];
    }
    let per = extra / offsets.len() as f32;
    offsets.into_iter().map(|ix| (ix, per)).collect()
}

fn justify_rows(text: &str, layout: &mut LineLayout, wraps: &[WrapBoundary], width: Pixels) {
    let glyphs: Vec<(usize, Pixels)> = layout.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| (g.index, g.position.x))).collect();
    let total = glyphs.len();
    if wraps.is_empty() || total == 0 {
        return;
    }
    let mut starts = vec![0usize];
    let mut ordinal = 0;
    for (ri, run) in layout.runs.iter().enumerate() {
        for b in wraps.iter().filter(|b| b.run_ix == ri) {
            starts.push(ordinal + b.glyph_ix);
        }
        ordinal += run.glyphs.len();
    }
    let mut shift = vec![px(0.); total];
    let mut carry = px(0.);
    for w in starts.windows(2) {
        let (s, e) = (w[0], w[1]);
        let gaps = justify_gaps(text, &glyphs, s, e, glyphs[e].1, width);
        let per = gaps.first().map_or(px(0.), |g| g.1);
        let (mut gi, mut local) = (0, px(0.));
        for k in s..e {
            while gi < gaps.len() && glyphs[k].0 >= gaps[gi].0 {
                local += per;
                gi += 1;
            }
            shift[k] = carry + local;
        }
        carry += local;
    }
    let last = starts.last().copied().unwrap_or(total);
    for s in &mut shift[last..] {
        *s = carry;
    }
    if carry <= px(0.) {
        return;
    }
    let mut k = 0;
    for run in &mut layout.runs {
        let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
        for g in &mut glyphs {
            g.position.x += shift[k];
            k += 1;
        }
        run.glyphs = gpui::ShapedGlyphs::from_vec(glyphs);
    }
    layout.width += carry;
}

fn break_line(line: &mut WrappedLine, rows: &[Range<usize>]) {
    let (layout, wraps) = break_rows(&line.unwrapped_layout, rows);
    let wrapped: &mut std::sync::Arc<WrappedLineLayout> = line;
    *wrapped = std::sync::Arc::new(WrappedLineLayout { unwrapped_layout: std::sync::Arc::new(layout), wrap_boundaries: wraps.into(), wrap_width: None });
}

fn break_rows(src: &LineLayout, rows: &[Range<usize>]) -> (LineLayout, Vec<WrapBoundary>) {
    let x_at = |ix: usize| src.runs.iter().flat_map(|r| r.glyphs.iter()).find(|g| g.index >= ix).map_or(src.width, |g| g.position.x);
    let mut gaps = vec![];
    let mut dropped = px(0.);
    for w in rows.windows(2) {
        let gap = w[0].end..w[1].start;
        gaps.push((gap.clone(), dropped));
        dropped += x_at(gap.end) - x_at(gap.start);
    }
    let moved = |ix: usize, x: Pixels| match gaps.iter().rev().find(|(g, _)| g.start <= ix) {
        Some((g, d)) if ix < g.end => x_at(g.start) - *d,
        Some((g, d)) => x - *d - (x_at(g.end) - x_at(g.start)),
        None => x,
    };
    let runs: Vec<ShapedRun> = src
        .runs
        .iter()
        .map(|r| ShapedRun { font_id: r.font_id, glyphs: r.glyphs.iter().map(|g| { let mut g = g.clone(); g.position.x = moved(g.index, g.position.x); g }).collect() })
        .collect();
    let mut wraps = vec![];
    for r in rows.iter().skip(1) {
        let at = runs.iter().enumerate().flat_map(|(ri, run)| run.glyphs.iter().enumerate().map(move |(gi, g)| (ri, gi, g.index))).find(|g| g.2 >= r.start);
        if let Some((run_ix, glyph_ix, _)) = at { wraps.push(WrapBoundary { run_ix, glyph_ix }); }
    }
    (LineLayout { font_size: src.font_size, width: src.width - dropped, ascent: src.ascent, descent: src.descent, runs, len: src.len }, wraps)
}

fn is_cjk(ch: char) -> bool {
    (('\u{2E80}'..='\u{9FFF}').contains(&ch) || ('\u{F900}'..='\u{FFEF}').contains(&ch)) && !is_hangul(ch)
}

fn is_hangul(ch: char) -> bool {
    matches!(ch, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{A960}'..='\u{A97F}' | '\u{AC00}'..='\u{D7FF}' | '\u{FFA0}'..='\u{FFDC}')
}

fn can_break(prev: char, ch: char) -> bool {
    if ch.is_whitespace() { false } else if prev.is_whitespace() { true } else { (is_cjk(ch) || is_cjk(prev)) && !no_break_before(ch) && !no_break_after(prev) }
}

fn no_break_before(ch: char) -> bool {
    "，。、；：！？）」』】》〉’”…·,.;:!?)]}%".contains(ch)
}

fn no_break_after(ch: char) -> bool {
    "（「『【《〈‘“([{".contains(ch)
}

pub(crate) fn wrap_spaced(text: &str, layout: &LineLayout, width: Pixels, eqs: &[(usize, bool)]) -> Vec<WrapBoundary> {
    let glyphs: Vec<(usize, usize, usize, Pixels)> = layout
        .runs
        .iter()
        .enumerate()
        .flat_map(|(ri, r)| r.glyphs.iter().enumerate().map(move |(gi, g)| (ri, gi, g.index, g.position.x)))
        .collect();
    let mut out = vec![];
    let mut row_start = 0;
    let mut last_break: Option<usize> = None;
    for k in 0..glyphs.len() {
        let ix = glyphs[k].2;
        let ch = text[ix..].chars().next().unwrap_or(' ');
        if k > row_start && glyphs[k - 1].2 != ix {
            let prev = text[..ix].chars().next_back().unwrap_or(' ');
            let prev_ix = glyphs[k - 1].2;
            let eq_here = eqs.iter().find(|e| e.0 == ix);
            let eq_prev = eqs.iter().find(|e| e.0 == prev_ix);
            if eq_here.is_some_and(|e| e.1) || eq_prev.is_some_and(|e| e.1) {
                out.push(WrapBoundary { run_ix: glyphs[k].0, glyph_ix: glyphs[k].1 });
                row_start = k;
                last_break = None;
                continue;
            }
            let breakable = if eq_here.is_some() || eq_prev.is_some() {
                !ch.is_whitespace() && !no_break_before(ch)
            } else {
                can_break(prev, ch)
            };
            if breakable {
                last_break = Some(k);
            }
        }
        let end = glyphs.get(k + 1).map(|g| g.3).unwrap_or(layout.width);
        if k > row_start && !ch.is_whitespace() && end - glyphs[row_start].3 > width {
            let b = last_break.filter(|&b| b > row_start).unwrap_or(k);
            out.push(WrapBoundary { run_ix: glyphs[b].0, glyph_ix: glyphs[b].1 });
            row_start = b;
            last_break = None;
        }
    }
    out
}

pub fn hit_test(cache: &LayoutCache, p: Point<Pixels>, candidates: &[BlockId]) -> Option<(Pos, bool)> {
    let cache = cache.borrow();
    let mut best: Option<(f32, f32, BlockId)> = None;
    for id in candidates {
        let Some(l) = cache.get(id) else { continue };
        let b = l.bounds;
        let dy = if p.y < b.top() {
            f32::from(b.top() - p.y)
        } else if p.y > b.bottom() {
            f32::from(p.y - b.bottom())
        } else {
            0.
        };
        let dx = if p.x < b.left() {
            f32::from(b.left() - p.x)
        } else if p.x > b.right() {
            f32::from(p.x - b.right())
        } else {
            0.
        };
        let better = match best {
            None => true,
            Some((by, bx, _)) => dy < by || (dy == by && dx < bx),
        };
        if better {
            best = Some((dy, dx, *id));
        }
    }
    let (_, _, id) = best?;
    let l = cache.get(&id)?;
    let (offset, at_row_end) = l.caret_for(p);
    Some((Pos::new(id, offset), at_row_end))
}

#[cfg(test)]
mod wrap_tests {
    use super::can_break;

    fn breaks(text: &str) -> Vec<usize> {
        let chars: Vec<char> = text.chars().collect();
        (1..chars.len()).filter(|&i| can_break(chars[i - 1], chars[i])).collect()
    }

    #[test]
    fn hangul_wraps_by_word_and_chinese_by_character() {
        assert_eq!(breaks("한국어 문서를 편집합니다"), [4, 8], "only where a word starts");
        assert_eq!(breaks("OhMyNotes를 써요"), [11], "a particle stays on its word");
        assert_eq!(breaks("ㅋㅋㅋ 좋아요"), [4]);
        assert_eq!(breaks("你好世界"), [1, 2, 3]);
        assert_eq!(breaks("中文。한국어"), [1, 3], "Chinese still breaks, but not before closing punctuation");
        assert_eq!(breaks("Hello world"), [6]);
    }
}

#[cfg(test)]
mod equation_tests {
    use super::{math::inline_box_extents, EQ_MIDDLE};

    #[test]
    fn inline_formulas_sit_on_the_texts_baseline() {
        for fs in [12., 16., 20., 30.] {
            for (asc, depth) in [(12.5, 0.), (8., 3.), (24., 14.), (0., 0.)] {
                let (base, [top, bottom]) = inline_box_extents(asc, depth, fs, 1.);
                assert_eq!(base - EQ_MIDDLE * fs, 0.);
                assert!(base - top >= asc && bottom - base >= depth, "the formula is inside its box");
            }
        }
        let (base, [top, bottom]) = inline_box_extents(12.5, 0., 16., 1.);
        let line = (26. - 15.2 - 4.) / 2. + 15.2;
        assert!(line + (top - base) >= 0. && line + (bottom - base) <= 26.);
    }
}

#[cfg(test)]
mod justify_tests {
    use super::{justify_gaps, justify_rows};
    use gpui::{point, px, FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, WrapBoundary};

    fn glyphs_of(text: &str) -> Vec<(usize, gpui::Pixels)> {
        text.char_indices().enumerate().map(|(n, (i, _))| (i, px(n as f32 * 10.))).collect()
    }

    fn line(text: &str, xs: &[f32]) -> LineLayout {
        let glyphs = text.char_indices().enumerate().map(|(n, (i, _))| ShapedGlyph {
            id: GlyphId(0),
            position: point(px(xs[n]), px(0.)),
            index: i,
            is_emoji: false,
        }).collect();
        LineLayout {
            font_size: px(15.),
            width: px(xs.last().copied().unwrap_or(0.) + 10.),
            ascent: px(12.),
            descent: px(3.),
            runs: vec![ShapedRun { font_id: FontId(0), glyphs }],
            len: text.len(),
        }
    }

    fn xs(layout: &LineLayout) -> Vec<f32> {
        layout.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| f32::from(g.position.x))).collect()
    }

    #[test]
    fn spaces_and_cjk_gaps_share_the_extra_width() {
        let text = "中文 ab テスト";
        let glyphs = glyphs_of(text);
        let gaps = justify_gaps(text, &glyphs, 0, glyphs.len(), px(90.), px(108.));
        assert_eq!(gaps, vec![(3, px(3.6)), (7, px(3.6)), (10, px(3.6)), (13, px(3.6)), (16, px(3.6))]);
        let text = "hello world";
        let glyphs = glyphs_of(text);
        let gaps = justify_gaps(text, &glyphs, 0, glyphs.len(), px(110.), px(130.));
        assert_eq!(gaps, vec![(6, px(20.))]);
        assert!(justify_gaps("abcdef", &glyphs_of("abcdef"), 0, 6, px(60.), px(90.)).is_empty());
        assert!(justify_gaps(text, &glyphs, 0, glyphs.len(), px(110.), px(100.)).is_empty());
        let text = "ab cd ";
        let glyphs = glyphs_of(text);
        assert_eq!(justify_gaps(text, &glyphs, 0, 6, px(60.), px(80.)), vec![(3, px(30.))]);
        assert!(justify_gaps("", &[], 0, 0, px(0.), px(80.)).is_empty());
    }

    #[test]
    fn only_rows_before_the_last_stretch() {
        let text = "ab cd ef";
        let mut layout = line(text, &[0., 10., 20., 30., 40., 50., 60., 70.]);
        let wraps = [WrapBoundary { run_ix: 0, glyph_ix: 6 }];
        let original = xs(&layout);
        justify_rows(text, &mut layout, &wraps, px(100.));
        assert_eq!(xs(&layout), vec![0., 10., 20., 80., 90., 100., 110., 120.]);
        assert_eq!(f32::from(layout.width), 130.);
        assert_eq!(xs(&layout)[7] - xs(&layout)[6], original[7] - original[6]);
        let mut single = line("两端的 段落", &[0., 10., 20., 30., 40., 50.]);
        let before = xs(&single);
        justify_rows("两端的 段落", &mut single, &[], px(400.));
        assert_eq!(xs(&single), before);
        assert_eq!(f32::from(single.width), *before.last().unwrap() + 10.);
        let mut empty = line("", &[]);
        justify_rows("", &mut empty, &[WrapBoundary { run_ix: 0, glyph_ix: 0 }], px(80.));
        assert!(empty.runs[0].glyphs.is_empty());
    }

    #[test]
    fn inline_objects_are_never_stretched() {
        let text = "中 \u{fffc} 文";
        let mut layout = line(text, &[0., 10., 20., 60., 70.]);
        let wraps = [WrapBoundary { run_ix: 0, glyph_ix: 4 }];
        let glyphs: Vec<(usize, gpui::Pixels)> = layout.runs[0].glyphs.iter().map(|g| (g.index, g.position.x)).collect();
        let gaps = justify_gaps(text, &glyphs, 0, 4, px(70.), px(90.));
        assert_eq!(gaps, vec![(4, px(30.))], "one space gap, none inside the object");
        justify_rows(text, &mut layout, &wraps, px(90.));
        let x = xs(&layout);
        assert_eq!(x[3] - x[2], 40., "object advance unchanged");
        assert_eq!(x[2], 50., "the object moves with its gap");
        assert_eq!(x[4], 100., "the last row follows the stretched row");
    }
}

#[cfg(test)]
mod quote_tests {
    use super::cjk_quotes;

    fn marks(text: &str) -> String {
        let on = cjk_quotes(text);
        text.char_indices().filter(|(_, ch)| super::is_quote(*ch)).map(|(at, _)| if on.contains(&at) { '^' } else { '.' }).collect()
    }

    #[test]
    fn quotes_in_chinese_text_take_the_chinese_face() {
        assert_eq!(marks("他说“好”。"), "^^");
        assert_eq!(marks("说：“Hello world”"), "^^", "a pair goes together: the closing one has only Latin around it");
        assert_eq!(marks("用“Oh My Notes”打开"), "^^", "English inside, Chinese outside");
        assert_eq!(marks("“好”"), "^^", "the start and end of a paragraph");
        assert_eq!(marks("“Hello”你好"), "^^", "one side is enough");
        assert_eq!(marks("他说：“她说‘好’。”"), "^^^^");
        assert_eq!(marks("他说：“‘Hi’ there”"), "^..^", "the inner pair has only quotes and Latin around it");
        assert_eq!(marks("He said “hello” to ‘me’."), "....");
        assert_eq!(marks("“Hello”"), "..");
        assert_eq!(marks("中文 “Hello” 中文"), "..", "a space between is not next to");
        assert_eq!(marks("it’s 中文"), ".");
        assert_eq!(marks("中’s"), "^");
        assert_eq!(marks("‘it’s’ 好"), "...", "the apostrophe closes the pair; the last one is alone");
        assert_eq!(marks("“好"), "^");
        assert_eq!(marks("Hi” 好”"), ".^", "unpaired closings go by their own neighbours");
        assert_eq!(marks("plain text"), "");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn rows_break_where_given() {
        use gpui::{FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, WrapBoundary, point, px};
        let text = "ab  cd e";
        let glyphs = text.char_indices().map(|(i, _)| ShapedGlyph { id: GlyphId(i as u32), position: point(px(i as f32 * 10.), px(0.)), index: i, is_emoji: false }).collect();
        let src = LineLayout { font_size: px(10.), width: px(80.), ascent: px(8.), descent: px(2.), runs: vec![ShapedRun { font_id: FontId(0), glyphs }], len: text.len() };
        let (l, wraps) = super::break_rows(&src, &[0..2, 4..6, 7..8]);
        assert_eq!(wraps, vec![WrapBoundary { run_ix: 0, glyph_ix: 4 }, WrapBoundary { run_ix: 0, glyph_ix: 7 }]);
        let xs: Vec<f32> = l.runs[0].glyphs.iter().map(|g| f32::from(g.position.x)).collect();
        assert_eq!(xs, vec![0., 10., 20., 20., 20., 30., 40., 40.]);
        assert_eq!(l.width, px(50.));
        let ends = [px(20.), px(40.), l.width];
        let starts: Vec<f32> = std::iter::once(0.).chain(wraps.iter().map(|w| xs[w.glyph_ix])).collect();
        assert_eq!(starts.iter().zip(ends).map(|(a, b)| f32::from(b) - a).collect::<Vec<_>>(), vec![20., 20., 10.]);
    }

    #[test]
    fn cjk_fallback_glyphs() {
        use gpui::{FontFallbacks, FontRun, PlatformTextSystem, px};
        let text = "周末规划一背景本季度目标";
        let fonts = gpui_platform_apple::AppleTextSystem::new();
        let mut ui = gpui::font(".SystemUIFont");
        ui.fallbacks = Some(FontFallbacks::from_fonts(vec!["PingFang SC".into()]));
        let font_id = fonts.font_id(&ui).unwrap();
        for pass in 0..2 {
            if pass == 1 { fonts.font_id(&gpui::font("PingFang SC")).unwrap(); }
            let layout = fonts.layout_line(text, px(16.), &[FontRun { font_id, len: text.len() }]);
            for run in &layout.runs {
                for g in &run.glyphs {
                    let ch = text[g.index..].chars().next().unwrap_or_default();
                    assert_eq!(fonts.glyph_for_char(run.font_id, ch), Some(g.id), "{ch:?} drawn from the wrong face (pass {pass})");
                }
            }
        }
    }

    #[test]
    fn kept_cjk_fallbacks_shape_like_coretext() {
        use gpui::{FontRun, FontWeight, PlatformTextSystem, px};
        let text = "他说“好”。用 Oh My Notes 打开（文件），再按「保存」：完成！";
        let split = text.char_indices().nth(9).unwrap().0;
        let shape = |fonts: &gpui_platform_apple::AppleTextSystem, weight, parts: usize| {
            let id = fonts.font_id(&gpui::Font { weight, ..gpui::font(".SystemUIFont") }).unwrap();
            let runs = if parts == 1 { vec![FontRun { font_id: id, len: text.len() }] } else { vec![FontRun { font_id: id, len: split }, FontRun { font_id: id, len: text.len() - split }] };
            let layout = fonts.layout_line(text, px(16.), &runs);
            layout.runs.iter().flat_map(|r| r.glyphs.iter().map(move |g| (g.id, g.index, g.position, fonts.glyph_outline(r.font_id, g.id)))).collect::<Vec<_>>()
        };
        let kept = gpui_platform_apple::AppleTextSystem::new();
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            for parts in [1, 2] {
                let fresh = shape(&gpui_platform_apple::AppleTextSystem::new(), weight, parts);
                for pass in 0..2 {
                    assert!(shape(&kept, weight, parts) == fresh, "{weight:?}, {parts} runs, pass {pass}");
                }
            }
        }
    }

    #[test]
    fn quote_font_keeps_bold_and_italic() {
        use gpui::{FontStyle, FontWeight};
        let ts = gpui::TextSystem::new(std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new()));
        let id = |family: &str, weight, style| ts.resolve_font(&gpui::Font { weight, style, ..gpui::font(family.to_string()) });
        for family in [super::QUOTE_FONT, "No Such Family"] {
            let regular = id(family, FontWeight::NORMAL, FontStyle::Normal);
            let differ = regular != id(family, FontWeight::BOLD, FontStyle::Normal) && regular != id(family, FontWeight::NORMAL, FontStyle::Italic);
            assert_eq!(differ, family == super::QUOTE_FONT, "{family}");
        }
    }

    #[test]
    fn field_scroll() {
        use super::hscroll;
        use gpui::px;
        let w = px(100.);
        assert_eq!(hscroll(px(60.), px(60.), w, px(0.)), px(0.));
        assert_eq!(hscroll(px(300.), px(300.), w, px(0.)), px(208.));
        assert_eq!(hscroll(px(300.), px(0.), w, px(208.)), px(0.));
        assert_eq!(hscroll(px(300.), px(150.), w, px(0.)), px(58.));
        assert_eq!(hscroll(px(120.), px(120.), w, px(208.)), px(28.));
    }

    #[test]
    fn rtl_inline_object_widens_and_places_at_slot_left() {
        use gpui::{FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, point, px};
        let text = "اب \u{fffc} جد";
        let glyphs: Vec<ShapedGlyph> = [(11, 0.), (9, 10.), (8, 20.), (5, 25.), (4, 35.), (2, 40.), (0, 50.)]
            .iter()
            .map(|&(index, x)| ShapedGlyph { id: GlyphId(0), position: point(px(x), px(0.)), index, is_emoji: false })
            .collect();
        let src = LineLayout { font_size: px(16.), width: px(60.), ascent: px(12.), descent: px(4.), runs: vec![ShapedRun { font_id: FontId(0), glyphs: gpui::ShapedGlyphs::from_vec(glyphs) }], len: text.len() };
        let (runs, width) = super::widen_rtl_runs(&src, px(0.), &[(5, 50.)]);
        assert_eq!(width, px(100.));
        let widened = LineLayout { runs, width, ..src };
        let xs: Vec<f32> = widened.runs[0].glyphs.iter().map(|g| f32::from(g.position.x)).collect();
        assert_eq!(xs, [0., 10., 20., 25., 75., 80., 90.]);
        assert_eq!(super::bidi::ranges_for(&widened, text, px(0.)..px(100.), 5..8), [(px(25.), px(75.))]);
        assert_eq!(super::bidi::x_for_index(&widened, text, px(0.)..px(100.), 5), Some(px(75.)));
    }

    #[test]
    fn bold_cjk_fallback_uses_bold_face() {
        use gpui::{FontFallbacks, FontRun, FontWeight, PlatformTextSystem, px};
        let fonts = gpui_platform_apple::AppleTextSystem::new();
        let text = "中文123abc";
        let fb = Some(FontFallbacks::from_fonts(vec!["PingFang SC".into(), "Apple Color Emoji".into()]));
        let shape = |family: &str, weight| {
            let id = fonts.font_id(&gpui::Font { weight, fallbacks: fb.clone(), ..gpui::font(family.to_string()) }).unwrap();
            let layout = fonts.layout_line(text, px(16.), &[FontRun { font_id: id, len: text.len() }]);
            let pick = |target: char| layout.runs.iter().find_map(|r| r.glyphs.iter().find(|g| text[g.index..].starts_with(target)).map(|g| (r.font_id, fonts.glyph_outline(r.font_id, g.id)))).unwrap();
            (pick('中'), pick('a'))
        };
        for family in [".SystemUIFont", "Helvetica Neue", "Georgia", "Menlo"] {
            let (reg_han, reg_asc) = shape(family, FontWeight::NORMAL);
            for weight in [FontWeight::SEMIBOLD, FontWeight::BOLD] {
                let (han, asc) = shape(family, weight);
                assert_ne!(han.0, reg_han.0, "{family} {weight:?}: Chinese kept Regular face");
                assert_ne!(han.1, reg_han.1, "{family} {weight:?}: Chinese kept Regular outline");
                assert_ne!(asc.0, reg_asc.0, "{family} {weight:?}: ASCII kept Regular face");
                assert_ne!(asc.1, reg_asc.1, "{family} {weight:?}: ASCII kept Regular outline");
            }
        }
    }

    #[test]
    fn code_blocks_stay_left_aligned_for_rtl_lines() {
        use crate::model::Align;
        assert_eq!(super::effective_align(Align::Left, false, "مرحبا"), Align::Right);
        assert_eq!(super::effective_align(Align::Justify, false, "مرحبا"), Align::Right);
        assert_eq!(super::effective_align(Align::Left, true, "// تعليق"), Align::Left);
        assert_eq!(super::effective_align(Align::Left, true, "مرحبا"), Align::Left);
        assert_eq!(super::effective_align(Align::Center, false, "مرحبا"), Align::Center);
    }

    #[test]
    fn prepared_cache_eviction_and_dual_hash_invariants() {
        use super::{
            DualHasher, PREPARED_CACHE, PREPARED_MAX, Prepared, PreparedKey, TextSpec,
            check_prepared_cache_invariants, hash_prepared_inputs, prepared_get, prepared_insert,
        };
        use crate::model::{Align, RichText};
        use gpui::px;
        use rustc_hash::FxHasher;
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;
        use std::rc::Rc;

        let rt = RichText::plain("fn main() { println!(\"hi\"); }".to_string());
        let spec = TextSpec::body();
        let mut dual = DualHasher::new();
        hash_prepared_inputs(&rt, &spec, Align::Left, None, None, None, Some("Rust"), 0, false, &mut dual);
        let mut h_fx = FxHasher::default();
        let mut h_sip = DefaultHasher::new();
        hash_prepared_inputs(&rt, &spec, Align::Left, None, None, None, Some("Rust"), 0, false, &mut h_fx);
        hash_prepared_inputs(&rt, &spec, Align::Left, None, None, None, Some("Rust"), 0, false, &mut h_sip);
        assert_eq!(dual.finish_pair(), (h_fx.finish(), h_sip.finish()));

        let mut dual_py = DualHasher::new();
        hash_prepared_inputs(&rt, &spec, Align::Left, None, None, None, Some("Python"), 0, false, &mut dual_py);
        assert_ne!(dual.finish_pair(), dual_py.finish_pair());

        let dummy = || {
            Rc::new(Prepared {
                lines: Rc::new(vec![]),
                row_starts: vec![],
                wrap_width: None,
                line_height: px(22.),
                rows: vec![],
                height: px(22.),
                width: px(0.),
                eqs: vec![],
                code_spans: Rc::new(vec![]),
                has_rtl: false,
            })
        };
        let key = |i: u64| PreparedKey { fx: i, sip: i.wrapping_mul(31), wrap_bits: 0, row_w_bits: 0, text_len: i as usize };
        for i in 0..PREPARED_MAX as u64 {
            prepared_insert(101, key(i), dummy());
        }
        assert!(prepared_get(101, key(0)).is_some());
        prepared_insert(101, key(0), dummy());
        PREPARED_CACHE.with(|c| {
            let c = c.borrow();
            assert_eq!(c.entries.len(), PREPARED_MAX);
            check_prepared_cache_invariants(&c);
        });
        prepared_insert(101, key(PREPARED_MAX as u64), dummy());
        PREPARED_CACHE.with(|c| {
            let c = c.borrow();
            assert_eq!(c.entries.len(), 1);
            check_prepared_cache_invariants(&c);
        });
        assert!(prepared_get(101, key(0)).is_none());
        assert!(prepared_get(101, key(PREPARED_MAX as u64)).is_some());
        assert!(prepared_get(202, key(PREPARED_MAX as u64)).is_none());
        PREPARED_CACHE.with(|c| {
            let c = c.borrow();
            assert!(c.entries.is_empty());
            check_prepared_cache_invariants(&c);
        });
    }
}

fn effective_align(align: Align, mono: bool, text: &str) -> Align {
    if !mono && matches!(align, Align::Left | Align::Justify) && bidi::rtl_line(text) { Align::Right } else { align }
}

fn merged(ranges: impl Iterator<Item = Range<usize>>) -> Vec<Range<usize>> {
    let mut v: Vec<Range<usize>> = ranges.filter(|r| r.start < r.end).collect();
    v.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = vec![];
    for r in v { match out.last_mut() { Some(l) if r.start <= l.end => l.end = l.end.max(r.end), _ => out.push(r) } }
    out
}

fn without(r: Range<usize>, cut: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out = vec![];
    let mut at = r.start;
    for c in cut.iter().filter(|c| c.end > r.start && c.start < r.end) {
        if c.start > at { out.push(at..c.start) }
        at = at.max(c.end);
    }
    if at < r.end { out.push(at..r.end) }
    out
}
