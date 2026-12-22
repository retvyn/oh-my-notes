use crate::app::{RowMenu, Workspace};
#[path = "thumb_style.rs"]
mod bs;
#[path = "thumb_text.rs"]
mod text_preview;
#[path = "folder_header.rs"]
pub(crate) mod header;
use crate::settings::display_title;
use crate::model::BlockKind;
use crate::search::doc_icon;
use crate::store::Entry;
use crate::editor::image::picture;
use crate::theme::Theme;
use crate::trash::{empty_state, list_header_text, row_hover, row_line};
use crate::design::{MenuItem, MenuSeparator, Popover};
use crate::design::Pointer;
use crate::ui::{ROW_RADIUS, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::cell::RefCell;
use std::collections::{HashMap};
use std::rc::Rc;

const CHECK_ROOM: f32 = 24.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Col {
    Modified,
    Created,
    Visited,
}

impl Col {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Col::Modified => "修改时间",
            Col::Created => "创建时间",
            Col::Visited => "最近访问",
        }
    }
    fn key(self) -> &'static str { match self { Col::Modified => "modified", Col::Created => "created", Col::Visited => "visited" } }
    fn sort(self) -> Option<PageSort> {
        match self {
            Col::Modified => Some(PageSort::Modified),
            Col::Created => Some(PageSort::Created),
            Col::Visited => Some(PageSort::Visited),
        }
    }
}

pub(crate) const COLS: [Col; 3] = [Col::Modified, Col::Created, Col::Visited];

type EquationNumbers = HashMap<crate::model::BlockId, u32>;
type Grids = HashMap<crate::model::BlockId, Rc<crate::table::still::Thumb>>;
struct ThumbContent { blocks: Vec<crate::model::Block>, eqnos: EquationNumbers, grids: Grids, has_subpages: bool, tables: Vec<String>, listed: (u64, u64) }
type Thumb = Rc<ThumbContent>;

fn table_srcs(blocks: &[crate::model::Block], out: &mut Vec<String>) {
    for b in blocks {
        match &b.kind {
            BlockKind::DataTable(t) => out.push(t.src.clone()),
            BlockKind::Table(t) => for cell in t.rows.iter().flatten() { table_srcs(&cell.blocks, out) },
            _ => {}
        }
        table_srcs(&b.children, out);
    }
}

thread_local! {
    static CARD_ROOT: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}
fn card_root() -> std::path::PathBuf { CARD_ROOT.with(|r| r.borrow().clone()).unwrap_or_else(crate::store::Store::active_dir) }

fn tables_time(srcs: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    if srcs.is_empty() { return h.finish() }
    let root = card_root();
    for s in srcs { modified(&root.join(s)).hash(&mut h); }
    GRIDS.with(|g| g.borrow().arrived).hash(&mut h);
    h.finish()
}

type GridKey = (std::path::PathBuf, Option<String>, Option<String>, bool);
#[derive(Default)]
struct CardGrids {
    done: HashMap<GridKey, (Option<std::time::SystemTime>, Option<Rc<crate::table::still::Thumb>>, web_time::Instant)>,
    asked: Vec<(GridKey, fdl_core::table::TableRef, Option<std::time::SystemTime>, std::path::PathBuf)>,
    reading: std::collections::HashSet<GridKey>,
    arrived: u64,
}
thread_local! { static GRIDS: std::cell::RefCell<CardGrids> = Default::default(); }
const KEPT: usize = 128;

fn card_grid(r: &fdl_core::table::TableRef, inline: bool) -> Option<Rc<crate::table::still::Thumb>> {
    let root = card_root();
    let path = root.join(&r.src);
    let time = modified(&path);
    let key = (path, r.table.clone(), r.view.clone(), inline);
    GRIDS.with(|g| {
        let mut g = g.borrow_mut();
        let have = g.done.get_mut(&key).map(|(t, grid, used)| { *used = web_time::Instant::now(); (*t == time, grid.clone()) });
        if have.as_ref().is_none_or(|(fresh, _)| !fresh) && !g.reading.contains(&key) && !g.asked.iter().any(|(k, _, _, _)| *k == key) {
            g.asked.push((key, r.clone(), time, root));
        }
        have.and_then(|(_, grid)| grid)
    })
}

fn fetch_card_grids(cx: &mut Context<Workspace>) {
    let asked = GRIDS.with(|g| { let mut g = g.borrow_mut(); let asked = std::mem::take(&mut g.asked); for (k, _, _, _) in &asked { g.reading.insert(k.clone()); } asked });
    let (rows, width) = crate::table::still::Thumb::room();
    for (key, r, time, root) in asked {
        let read = cx.background_executor().spawn({ let r = r.clone(); async move { let _s = crate::devtools::span("card-grid-read"); fdl_core::table::block_still(&root, &r, rows, width) } });
        cx.spawn(async move |this, cx| {
            let still = read.await;
            GRIDS.with(|g| {
                let mut g = g.borrow_mut();
                g.reading.remove(&key);
                let thumb = still.map(|s| crate::table::still::Thumb::new(s, &r, key.3));
                if g.done.len() >= KEPT && !g.done.contains_key(&key) && let Some(old) = g.done.iter().min_by_key(|(_, (_, _, used))| *used).map(|(k, _)| k.clone()) { g.done.remove(&old); }
                g.done.insert(key, (time, thumb, web_time::Instant::now()));
                g.arrived += 1;
            });
            let _ = this.update(cx, |_, cx| cx.notify());
        }).detach();
    }
}

fn modified(path: &std::path::Path) -> Option<std::time::SystemTime> {
    thread_local! { static SEEN: std::cell::RefCell<HashMap<std::path::PathBuf, (web_time::Instant, Option<std::time::SystemTime>)>> = Default::default(); }
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        let now = web_time::Instant::now();
        if let Some((at, t)) = seen.get(path) && now.duration_since(*at) < std::time::Duration::from_secs(2) { return *t }
        if seen.len() > 4096 { seen.retain(|_, (at, _)| now.duration_since(*at) < std::time::Duration::from_secs(2)); }
        let t = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        seen.insert(path.to_path_buf(), (now, t));
        t
    })
}

fn has_subpage_list(blocks: &[crate::model::Block]) -> bool {
    blocks.iter().any(|b| match &b.kind {
        BlockKind::SubPageList => true,
        BlockKind::Table(t) => t.rows.iter().any(|row| row.iter().any(|cell| has_subpage_list(&cell.blocks))),
        _ => has_subpage_list(&b.children),
    })
}

fn thumb_blocks(blocks: &[crate::model::Block], budget: &mut usize, depth: usize, numbers: &EquationNumbers, eqnos: &mut EquationNumbers, grids: &mut Grids) -> Vec<crate::model::Block> {
    if depth > 8 { return vec![]; }
    let mut out = vec![];
    let mut sequence = 0;
    for b in blocks {
        if *budget == 0 { break; }
        *budget -= 1;
        let end = b.text.text.char_indices().nth(600).map_or(b.text.text.len(), |(i, _)| i);
        let kind = match &b.kind {
            BlockKind::Table(t) => {
                let nr = t.rows.len().min(6); let nc = t.col_widths.len().min(6);
                let rows = t.rows.iter().take(nr).enumerate().map(|(r, row)| row.iter().take(nc).enumerate().map(|(c, cell)| {
                    crate::model::TableCell { blocks: thumb_blocks(&cell.blocks, budget, depth + 1, numbers, eqnos, grids), bg: cell.bg.clone(), valign: cell.valign.clone(),
                        colspan: cell.colspan.min((nc - c) as u32), rowspan: cell.rowspan.min((nr - r) as u32) }
                }).collect()).collect();
                BlockKind::Table(crate::model::Table { col_widths: t.col_widths.iter().take(nc).copied().collect(), header_rows: t.header_rows.min(nr), header_col: t.header_col, caption: t.caption.clone(), rows, nowrap: (0..nc).map(|c| t.nowrap(c)).collect() })
            }
            BlockKind::Image { src, width, height, .. } => {
                let mut kind = b.kind.clone();
                let path = crate::store::image_path_in(&card_root(), src);
                let dimensions = path.as_deref().and_then(crate::editor::image::shown_dims);
                let (iw, ih) = dimensions.map(|(w, h)| (w.max(1) as f32, h.max(1) as f32)).unwrap_or((690., 460.));
                let w = width.unwrap_or_else(|| height.map(|h| h * iw / ih).unwrap_or(iw)).max(1.);
                let h = height.unwrap_or(w * ih / iw).max(1.);
                let (w, h) = if w > 690. { (690., h * 690. / w) } else { (w, h) };
                if let BlockKind::Image { src, width, height, .. } = &mut kind {
                    *src = path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(); *width = Some(w); *height = Some(h);
                }
                kind
            }
            BlockKind::Raw { tag, .. } => BlockKind::Raw { tag: tag.clone(), xml: String::new() },
            BlockKind::Board(bd) if bd.files.values().any(|f| f.path.is_some()) => {
                let root = card_root();
                let mut board = (**bd).clone();
                for f in board.files.values_mut() {
                    if let Some(p) = f.path.as_deref().and_then(|s| crate::store::image_path_in(&root, s)) { f.path = Some(p.to_string_lossy().into_owned()); }
                }
                BlockKind::Board(std::sync::Arc::new(board))
            }
            kind => kind.clone(),
        };
        let text = b.text.slice(0..end);
        let mut preview = crate::model::RichText::default();
        for (range, marks) in text.spans() {
            let mut marks = marks.clone();
            if marks.inline.as_ref().is_some_and(|i| i.equation().is_some()) {
                preview.push(&text.text[range], marks);
                continue;
            }
            let label = marks.inline.as_ref().map(|inline| match &inline.kind {
                crate::model::InlineKind::Equation(_) => unreachable!(),
                crate::model::InlineKind::File(file) => file.name.clone(),
                crate::model::InlineKind::Button(button) => button.text.clone(),
                crate::model::InlineKind::Reminder(reminder) => crate::editor::reminder::reminder_label(reminder, " "),
                crate::model::InlineKind::DocLink(doc) => display_title(&doc.title).to_string(),
                crate::model::InlineKind::Footnote(id) => format!("[{id}]"),
                crate::model::InlineKind::Other { tag } => tag.clone(),
            }).map(|label| label.chars().take(160).collect::<String>());
            if let Some(inline) = &marks.inline { match &inline.kind {
                crate::model::InlineKind::Equation(_) => {},
                crate::model::InlineKind::Button(_) => marks.bold = true,
                crate::model::InlineKind::DocLink(_) | crate::model::InlineKind::File(_) => marks.link = Some(String::new()),
                _ => {},
            } }
            marks.inline = None;
            preview.push(&text.text[range].replace('\u{fffc}', label.as_deref().unwrap_or("")), marks);
        }
        let mut copy = crate::model::Block::new(kind, preview);
        if let Some(n) = numbers.get(&b.id) { eqnos.insert(copy.id, *n); }
        if let BlockKind::DataTable(r) = &b.kind && let Some(g) = card_grid(r, true) { grids.insert(copy.id, g); }
        if let BlockKind::Ordered { seq } = &mut copy.kind { sequence = seq.unwrap_or(sequence + 1); *seq = Some(sequence); } else { sequence = 0; }
        copy.bg = b.bg.clone(); copy.align = b.align;
        copy.children = thumb_blocks(&b.children, budget, depth + 1, numbers, eqnos, grids);
        out.push(copy);
    }
    out
}

const GRID_ROOM: f32 = 420.;

const THUMB: f32 = 0.75;

fn thumb_long(w: f32, ratio: f32) -> f32 { (if ratio >= 1. { w } else { w / ratio }) * THUMB }

fn thumb_block(b: &crate::model::Block, depth: usize, ink: Option<Hsla>, quote: bool, th: &ThumbContent) -> AnyElement {
    thumb_block_in(b, depth, ink, quote, false, 0, th)
}

fn thumb_spec(b: &crate::model::Block, ink: Option<Hsla>, quote: bool) -> crate::editor::text::TextSpec {
    use crate::editor_theme::{self as theme, Theme};
    let mut spec = crate::editor::text::TextSpec::body();
    if let BlockKind::Heading { level, .. } = b.kind && let Some(c) = theme::heading_color(level) { spec.color = c; }
    spec.dim_marks = quote;
    if quote && !crate::settings::feishu() {
        if let Some(c) = theme::style().color("quote.color") { spec.color = c; }
        spec.italic = theme::style().flag("quote.italic");
    }
    if let Some(c) = ink { spec.color = c; }
    if let BlockKind::Todo { done: true } = b.kind { spec.color = Theme::todo_done(); spec.strike_all = crate::settings::feishu() || theme::style().flag("done.strike"); }
    spec
}

fn thumb_runs(b: &crate::model::Block, spec: &crate::editor::text::TextSpec) -> Vec<TextRun> {
    use crate::editor_theme as theme;
    let s = bs::scale();
    b.text.runs.iter().map(|r| {
        let mut f = font(if r.marks.code { theme::MONO_FONT } else { theme::ui_family() });
        f.weight = if r.marks.bold { FontWeight::BOLD } else { bs::weight(&b.kind) };
        if r.marks.italic || spec.italic { f.style = FontStyle::Italic; }
        let (ink, mark) = crate::editor::text::run_colors(spec, &r.marks);
        TextRun { len: r.len, font: f, color: ink,
            background_color: mark.or_else(|| r.marks.code.then(bs::code_surface)),
            underline: (r.marks.underline || r.marks.link.is_some()).then_some(UnderlineStyle { thickness: px(s), color: None, wavy: false }),
            strikethrough: (r.marks.strike || spec.strike_all).then_some(StrikethroughStyle { thickness: px(s), color: None }) }
    }).collect()
}

fn thumb_block_in(b: &crate::model::Block, depth: usize, ink: Option<Hsla>, quote: bool, cell: bool, list_depth: usize, th: &ThumbContent) -> AnyElement {
    use crate::editor_theme::{self as theme, Theme, craft};
    let s = bs::scale();
    let metrics = bs::typography(&b.kind);
    let (font_size, line_height) = if cell && !matches!(b.kind, BlockKind::Heading { .. } | BlockKind::Code { .. }) { (14., 22.) } else { (metrics.size, metrics.line_height) };
    let shrink = if matches!(b.kind, BlockKind::Heading { .. }) { (bs::HEADING_MAX / (font_size * s)).min(1.) } else { 1. };
    let spec = thumb_spec(b, ink, quote);
    let color = spec.color;
    let mut node = div().w_full().min_w_0().flex_none().flex().flex_col()
        .text_size(px(font_size * s * shrink)).line_height(px(line_height * s * shrink)).text_color(color)
        .when(b.kind.has_text(), |d| d.min_h(px(line_height * s * shrink)));
    if let Some(bg) = b.bg.as_ref().and_then(|c| theme::block_bg(&c.0)) { node = node.rounded(px(6. * s)).bg(bs::display_fill(bg)); }
    match &b.kind {
        BlockKind::Image { src, width, height, caption, .. } => {
            let path = (!src.is_empty()).then(|| std::path::PathBuf::from(src.to_string()));
            let ratio = width.unwrap_or(690.).max(1.) / height.unwrap_or(460.).max(1.);
            node = match b.align { crate::model::Align::Left | crate::model::Align::Justify => node.items_start(), crate::model::Align::Center => node.items_center(), crate::model::Align::Right => node.items_end() };
            let media = div().relative().flex_none().w_full().max_w_full().overflow_hidden().when_some(*width, |d, w| d.w(px(w * s)))
                .map(|mut d| { d.style().aspect_ratio = Some(ratio); d });
            node = node.child(if let Some(path) = path {
                media.child(picture(&path, thumb_long(width.unwrap_or(690.).min(690.), ratio) * s).absolute().inset_0().size_full().min_w_0().min_h_0().rounded(px(bs::RADIUS * s)).object_fit(ObjectFit::Contain)).into_any_element()
            } else {
                media.rounded(px(bs::RADIUS * s)).bg(bs::code_surface()).flex().items_center().justify_center().child(icon("image-broken", 24. * s, Theme::text_disabled())).into_any_element()
            });
            return node.when_some(caption.as_ref().filter(|c| !c.is_empty()), |d, caption| d.child(div().w_full().max_w_full().when_some(*width, |d, w| d.w(px(w * s))).mt(px(6. * s)).text_size(px(13. * s)).line_height(px(20. * s)).text_color(Theme::text_caption()).text_center().child(caption.clone()))).into_any_element();
        }
        BlockKind::Divider => return node.h(px(25. * s)).justify_center().child(div().h(px(s)).w_full().bg(Theme::line_divider())).into_any_element(),
        BlockKind::Grid => node = node.flex_row().gap(px(20. * s)),
        BlockKind::Column { .. } => node = node.flex_1(),
        BlockKind::Quote => node = node.relative().py(px(bs::QUOTE_PAD * s)).pl(px(bs::QUOTE_INSET * s))
            .child(div().absolute().left_0().top_0().bottom_0().w(px(bs::QUOTE_BAR * s)).rounded_full().bg(Theme::quote_bar())),
        BlockKind::Callout { emoji, bg, border, text_color, .. } => {
            let tc = text_color.as_ref().and_then(|c| theme::text_color(&c.0)).or(ink);
            let mut body = div().flex_1().min_w_0().flex().flex_col();
            if depth < 8 { for (i, child) in b.children.iter().enumerate() {
                let gap = if i == 0 { 0. } else { bs::gap(&b.children[i - 1].kind).1.max(bs::gap(&child.kind).0) };
                body = body.child(div().mt(px(gap * s)).child(thumb_block_in(child, depth + 1, tc, quote, cell, list_depth, th)));
            } }
            let first_line = b.children.first().map(|b| bs::typography(&b.kind).line_height).unwrap_or(theme::body_line());
            let fill = bg.as_ref().and_then(|c| theme::callout_bg(&c.0)).unwrap_or(theme::c(craft::O50));
            let rim = border.as_ref().and_then(|c| theme::callout_border(&c.0)).unwrap_or(theme::c(craft::O200));
            return node.relative().p(px(bs::INSET * s)).rounded(px(bs::CALLOUT_RADIUS * s)).border(px(s)).border_color(rim).bg(fill)
                .child(div().flex().gap(px(bs::ICON_GAP * s)).child(div().size(px(bs::ICON * s)).mt(px((first_line - bs::ICON) / 2. * s)).text_size(px(20. * s)).line_height(px(22. * s)).flex_none().child(emoji.clone())).child(body)).into_any_element();
        }
        BlockKind::Code { lang, caption, wrap, .. } => {
            node = node.rounded(px(bs::RADIUS * s)).border(px(s)).border_color(Theme::line_border()).bg(bs::code_surface()).font_family(theme::MONO_FONT)
                .child(div().h(px(bs::CODE_HEADER * s)).pl(px(28. * s)).pr(px(8. * s)).rounded_t(px((bs::RADIUS - 1.) * s)).bg(bs::code_header()).flex().items_center().font_family(theme::ui_family()).text_size(px(13. * s)).text_color(Theme::text_caption()).child(crate::editor::code_name(caption.as_deref(), lang)));
            let spans = crate::highlight::spans(lang, &b.text.text);
            let mut body = div().pt(px(14. * s)).pb(px(18. * s)).pr(px(20. * s)).flex().flex_col();
            let mut off = 0;
            for (i, line) in b.text.text.split('\n').enumerate() {
                let end = off + line.len();
                let mut cuts = vec![off, end];
                for (r, _, _) in &spans {
                    if r.start > off && r.start < end { cuts.push(r.start); }
                    if r.end > off && r.end < end { cuts.push(r.end); }
                }
                cuts.sort_unstable(); cuts.dedup();
                let runs = cuts.windows(2).map(|r| {
                    let h = spans.iter().find(|(h, _, _)| h.start <= r[0] && r[1] <= h.end);
                    let mut f = font(theme::MONO_FONT); if h.is_some_and(|(_, _, it)| *it) { f.style = FontStyle::Italic; }
                    TextRun { len: r[1] - r[0], font: f, color: h.map_or(Theme::text_code(), |(_, c, _)| *c), background_color: None, underline: None, strikethrough: None }
                }).collect::<Vec<_>>();
                body = body.child(div().flex().items_start()
                    .child(div().w(px(bs::CODE_GUTTER * s)).mr(px(bs::CODE_GAP * s)).flex_none().text_right().text_color(Theme::text_caption()).child((i + 1).to_string()))
                    .child(div().min_w_0().flex_1().overflow_hidden().when(!*wrap, |d| d.whitespace_nowrap()).child(if line.is_empty() { StyledText::new(" ") } else { StyledText::new(line.to_string()).with_runs(runs) })));
                off = end + 1;
            }
            return node.child(body).into_any_element();
        }
        BlockKind::Table(table) => {
            let widths: Vec<f32> = table.col_widths.iter().map(|w| w * s).collect();
            let mut table_el = div().grid().grid_col_widths(widths.clone()).w(px(widths.iter().sum())).max_w_full();
            for (r, c, value) in table.cells() {
                let (rs, cs) = (value.rowspan as usize, value.colspan as usize);
                let header = r < table.header_rows || (table.header_col && c == 0);
                let mut col = div().min_w_0().flex().flex_col().row_start(r as i16 + 1).row_end((r + rs) as i16 + 1).col_start(c as i16 + 1).col_end((c + cs) as i16 + 1)
                    .p(px(8. * s)).border_r(px(s)).border_b(px(s)).when(r == 0, |d| d.border_t(px(s))).when(c == 0, |d| d.border_l(px(s))).border_color(bs::table_line())
                    .when(header, |d| d.bg(Theme::table_header())).when_some(value.bg.as_ref().and_then(|c| theme::block_bg(&c.0)), |d, c| d.bg(bs::display_fill(c)))
                    .map(|d| match value.valign.as_deref() { Some("middle") => d.justify_center(), Some("bottom") => d.justify_end(), _ => d });
                for (i, child) in value.blocks.iter().enumerate() {
                    let gap = if i == 0 { 0. } else { bs::gap(&value.blocks[i - 1].kind).1.min(6.).max(bs::gap(&child.kind).0.min(8.)) };
                    col = col.child(div().mt(px(gap * s)).child(thumb_block_in(child, depth + 1, ink, quote, true, 0, th)));
                }
                table_el = table_el.child(col);
            }
            return node.child(table_el).into_any_element();
        }
        BlockKind::File(f) => return node.p(px(12. * s)).rounded(px(bs::RADIUS * s)).border(px(s)).border_color(Theme::line_border()).bg(bs::code_surface()).flex_row().items_center().gap(px(12. * s))
            .child(icon("file-text", 30. * s, Theme::icon())).child(div().flex_1().min_w_0().text_size(px(15. * s)).font_weight(FontWeight::MEDIUM).child(f.name.clone())).into_any_element(),
        BlockKind::Countdown(c) => {
            let left = c.remaining(crate::time::now_ms());
            let color = u32::from_str_radix(c.color.trim_start_matches('#'), 16).map(theme::c).unwrap_or(Theme::primary_500());
            let mut ink = bs::display_ink(color); ink.l = ink.l.min(0.38);
            let mut row = div().flex().justify_center().gap(px(16. * s));
            for (i, value) in [left / 86400, left / 3600 % 24, left / 60 % 60, left % 60].into_iter().enumerate() {
                row = row.child(div().flex().flex_col().items_center().child(div().size(px(52. * s)).rounded(px(8. * s)).bg(bs::highlight(color)).flex().items_center().justify_center().font_family(theme::MONO_FONT).font_weight(FontWeight::MEDIUM).text_size(px(26. * s)).text_color(ink).child(format!("{value:02}")))
                    .child(div().mt(px(4. * s)).text_size(px(14. * s)).line_height(px(20. * s)).text_color(Theme::text_caption()).child([crate::settings::text("天"), crate::settings::text("时"), crate::settings::text("分"), crate::settings::text("秒")][i])));
            }
            return node.py(px(18. * s)).rounded(px(bs::RADIUS * s)).border(px(s)).border_color(Theme::line_border()).bg(bs::code_surface()).child(row).into_any_element();
        }
        BlockKind::SubPageList => {
            node = node.p(px(8. * s)).rounded(px(bs::RADIUS * s)).border(px(s)).border_color(Theme::line_border()).bg(Theme::bg_overlay());
            if b.children.is_empty() { return node.h(px(96. * s)).justify_center().text_center().text_color(Theme::text_caption()).child(crate::settings::text("目录下暂无子页面")).into_any_element(); }
            for child in &b.children { node = node.child(div().py(px(9. * s)).px(px(6. * s)).flex().items_start().gap(px(6. * s)).child(icon("doc", 16. * s, Theme::icon())).child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).child(child.text.text.clone()))); }
            return node.into_any_element();
        }
        BlockKind::Board(bd) => {
            let board = bd.clone();
            return node.h(px(bd.height * s)).rounded(px(8. * s)).border(px(s)).border_color(Theme::line_border()).bg(crate::board::render::canvas_color(bd)).overflow_hidden()
                .child(canvas(|_, _, _| {}, move |bounds, _, window, cx| crate::board::render::paint_card(&board, bounds, window, cx)).size_full()).into_any_element();
        }
        BlockKind::DataTable(_) => return node.children(th.grids.get(&b.id).map(|g| g.element(s, GRID_ROOM))).into_any_element(),
        BlockKind::Raw { tag, .. } => return node.p(px(8. * s)).rounded(px(8. * s)).bg(Theme::bg_overlay()).text_color(Theme::text_caption()).child(crate::localized_format!("<{tag}> 已保留的内容", "<{tag}> Preserved content")).into_any_element(),
        _ => {}
    }
    if b.kind.has_text() {
        let runs = thumb_runs(b, &spec);
        let marker = match b.kind {
            BlockKind::Bullet => Some(div().w(px(24. * s)).h(px(line_height * s)).pl(px(4. * s)).flex_none().flex().items_center().child(match list_depth % 3 {
                0 => div().size(px(5.5 * s)).rounded_full().bg(Theme::text_caption()),
                1 => div().size(px(5.5 * s)).rounded_full().border(px(s)).border_color(Theme::text_caption()),
                _ => div().size(px(5. * s)).bg(Theme::text_caption()),
            }).into_any_element()),
            BlockKind::Ordered { seq } => Some(div().min_w(px(18. * s)).mr(px(6. * s)).flex_none().text_color(Theme::text_caption()).child(crate::editor::core::ordered_marker(seq.unwrap_or(1), list_depth)).into_any_element()),
            BlockKind::Todo { done } => Some(div().w(px(24. * s)).h(px(line_height * s)).flex_none().flex().items_center().child(div().size(px(16. * s)).rounded(px(4. * s)).border(px(s)).border_color(if done { Theme::primary_500() } else { Theme::text_disabled() }).bg(if done { Theme::primary_500() } else { Theme::bg_body() }).flex().items_center().justify_center().when(done, |d| d.child(icon("todo-check", 12. * s, gpui::white())))).into_any_element()),
            _ => None,
        };
        let text = if b.text.runs.iter().any(|r| r.marks.inline.as_ref().is_some_and(|i| i.equation().is_some())) {
            text_preview::PreviewText { text: b.text.clone(), runs, size: font_size * s, line_height: line_height * s, align: b.align, eq_counter: th.eqnos.get(&b.id).copied().unwrap_or(0) }.into_any_element()
        } else { StyledText::new(b.text.text.clone()).with_runs(runs).into_any_element() };
        node = node.child(div().flex().items_start().children(marker).child(div().min_w_0().flex_1().map(|d| match b.align { crate::model::Align::Center => d.text_center(), crate::model::Align::Right => d.text_right(), _ => d }).child(text)));
    }
    if depth < 8 { for (i, child) in b.children.iter().enumerate() {
        let nested = b.kind.nests();
        let gap = if i == 0 { if nested { 8. } else { 0. } } else { bs::gap(&b.children[i - 1].kind).1.max(bs::gap(&child.kind).0) };
        node = node.child(div().min_w_0().when(!matches!(b.kind, BlockKind::Grid), |d| d.mt(px(gap * s)))
            .when(nested, |d| d.pl(px(25. * s)))
            .when(matches!(b.kind, BlockKind::Grid), |d| d.flex().w_0().map(|mut d| { d.style().flex_grow = Some(match child.kind { BlockKind::Column { ratio } => ratio, _ => 1. }); d }))
            .child(thumb_block_in(child, depth + 1, ink, quote || matches!(b.kind, BlockKind::Quote), cell, list_depth + usize::from(nested), th)));
    } }
    node.into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SortDir { Asc, Desc }
impl SortDir {
    fn key(self) -> &'static str { match self { Self::Asc => "asc", Self::Desc => "desc" } }
    fn of(key: &str) -> Self { if key == "asc" { Self::Asc } else { Self::Desc } }
    pub(crate) fn flip(self) -> Self { match self { Self::Asc => Self::Desc, Self::Desc => Self::Asc } }
    fn label(self) -> &'static str { crate::settings::tr(if self == Self::Asc { "升序" } else { "降序" }, if self == Self::Asc { "Ascending" } else { "Descending" }) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageSort { Manual, Visited, Modified, Created, Title, Kind }
pub(crate) const SORTS: [PageSort; 6] = [PageSort::Manual, PageSort::Title, PageSort::Created, PageSort::Modified, PageSort::Visited, PageSort::Kind];
impl PageSort {
    fn key(self) -> &'static str { match self { Self::Manual => "manual", Self::Visited => "visited", Self::Modified => "modified", Self::Created => "created", Self::Title => "title", Self::Kind => "kind" } }
    fn of(key: &str) -> Self { match key { "manual" => Self::Manual, "modified" => Self::Modified, "created" => Self::Created, "title" => Self::Title, "kind" => Self::Kind, "visited" => Self::Visited, _ => Self::Manual } }
}
impl PageSort {
    fn label(self) -> &'static str {
        match self {
            Self::Manual => crate::settings::tr("手动排序", "Manual order"),
            Self::Visited => "最近访问时间",
            Self::Modified => "最近修改时间",
            Self::Created => "创建时间",
            Self::Title => "标题",
            Self::Kind => "类型",
        }
    }
    pub(crate) fn default_dir(self) -> SortDir { if matches!(self, Self::Title | Self::Kind) { SortDir::Asc } else { SortDir::Desc } }
    fn directional(self) -> bool { self != Self::Manual }
    fn parse(key: &str) -> Option<Self> {
        match key { "visited" => Some(Self::Visited), "modified" => Some(Self::Modified), "created" => Some(Self::Created), "title" => Some(Self::Title), "kind" => Some(Self::Kind), _ => None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SortSpec { pub field: PageSort, pub dir: SortDir }

pub(crate) type FolderSorts = HashMap<String, SortSpec>;

pub(crate) fn parse_folder_sorts(saved: &HashMap<String, crate::store::FolderSort>) -> FolderSorts {
    saved.iter().filter_map(|(id, s)| {
        let field = PageSort::parse(s.sort.as_deref()?)?;
        let dir = s.dir.as_deref().and_then(|d| match d { "asc" => Some(SortDir::Asc), "desc" => Some(SortDir::Desc), _ => None }).unwrap_or_else(|| field.default_dir());
        Some((id.clone(), SortSpec { field, dir }))
    }).collect()
}

fn saved_sort(spec: SortSpec) -> crate::store::FolderSort {
    crate::store::FolderSort { sort: Some(spec.field.key().to_string()), dir: Some(spec.dir.key().to_string()) }
}

thread_local! {
    static SORT_ROW: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
    static SORT_SUB: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn in_sort_sub(p: Point<Pixels>) -> bool { SORT_SUB.with(|s| s.get()).is_some_and(|b| b.contains(&p)) }

pub(crate) type SortSubSet = Rc<dyn Fn(&mut Workspace, bool) -> bool>;

pub(crate) fn row_sort_sub() -> SortSubSet {
    Rc::new(|w, on| w.row_menu.as_mut().filter(|m| m.sub != on).map(|m| m.sub = on).is_some())
}

pub(crate) fn view_sort_sub() -> SortSubSet {
    Rc::new(|w, on| { let changed = w.folder_page.sort_sub != on; w.folder_page.sort_sub = on; changed })
}

pub struct FolderPage {
    pub grid: bool,
    pub hidden_cols: Vec<Col>,
    pub(crate) thumb_queue: RefCell<Vec<(Entry, u64)>>,
    pub(crate) thumb_deferred: std::cell::Cell<bool>,
    pub(crate) thumb_failed: RefCell<HashMap<String, web_time::Instant>>,
    pub(crate) thumb_task: Option<Task<()>>,
    pub(crate) folder_grid_scroll: UniformListScrollHandle,
    pub(crate) folder_list_scroll: UniformListScrollHandle,

    grid_scrollbar: Rc<crate::design::ScrollBar>,
    list_scrollbar: Rc<crate::design::ScrollBar>,
    pub(crate) search_scrollbar: Rc<crate::design::ScrollBar>,
    sort: PageSort,
    sort_dir: SortDir,
    folders_first: bool,
    overrides: Rc<FolderSorts>,
    saved_sorts: HashMap<String, crate::store::FolderSort>,
    pub sort_sub: bool,
    pub view_menu: bool,
    thumbs: RefCell<HashMap<String, (u64, Thumb, web_time::Instant)>>,
    anchors: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    pub(crate) folders: crate::folder_card::FolderCards,
    level: RefCell<Option<Level>>,
    pub(crate) list_hover: Option<SharedString>,
    pub(crate) masonry: crate::masonry::Masonry,
    pub(crate) tables: crate::folder_table::FolderTables,
}

struct Level { key: (u64, u64), parent: Option<String>, order: Order, entries: Rc<Vec<Entry>> }

impl FolderPage {
    pub(crate) fn clear_thumbs(&self) {
        self.thumbs.borrow_mut().clear();
        self.thumb_queue.borrow_mut().clear();
    }
}

impl Default for FolderPage {
    fn default() -> Self {
        FolderPage {
            grid: true,
            hidden_cols: vec![],
            thumb_queue: Default::default(),
            thumb_deferred: Default::default(),
            thumb_failed: Default::default(),
            thumb_task: None,
            folder_grid_scroll: Default::default(),
            folder_list_scroll: Default::default(),
            grid_scrollbar: Rc::new(crate::design::ScrollBar::corners(0., crate::design::scroll::WINDOW_R)),
            list_scrollbar: Rc::new(crate::design::ScrollBar::corners(0., crate::design::scroll::WINDOW_R)),
            search_scrollbar: Default::default(),
            sort: PageSort::Manual,
            sort_dir: SortDir::Desc,
            folders_first: true,
            overrides: Default::default(),
            saved_sorts: Default::default(),
            sort_sub: false,
            view_menu: false,
            thumbs: Default::default(),
            anchors: Default::default(),
            folders: Default::default(),
            level: Default::default(),
            list_hover: None,
            masonry: Default::default(),
            tables: Default::default(),
        }
    }
}

impl FolderPage {
    pub(crate) fn order(&self) -> Order {
        Order { field: self.sort, dir: self.sort_dir, folders_first: self.folders_first }
    }

    pub(crate) fn overrides(&self) -> &Rc<FolderSorts> { &self.overrides }

    pub(crate) fn own_sort(&self, folder: &str) -> Option<SortSpec> { self.overrides.get(folder).copied() }

    pub(crate) fn set_override(&mut self, folder: &str, spec: Option<SortSpec>) {
        let mut m: FolderSorts = (*self.overrides).clone();
        match spec {
            Some(s) => { m.insert(folder.to_string(), s); self.saved_sorts.insert(folder.to_string(), saved_sort(s)); }
            None => { m.remove(folder); self.saved_sorts.remove(folder); }
        }
        self.overrides = Rc::new(m);
    }

    pub(crate) fn effective_order(&self, parent: Option<&str>, entries: &[Entry]) -> Order {
        let base = self.order();
        match self.sort_owner(parent, entries).and_then(|id| self.overrides.get(id)) {
            Some(s) => Order { field: s.field, dir: s.dir, folders_first: base.folders_first },
            None => base,
        }
    }

    pub(crate) fn sort_owner<'a>(&self, parent: Option<&'a str>, entries: &'a [Entry]) -> Option<&'a str> {
        if self.sort == PageSort::Manual || self.overrides.is_empty() { return None }
        let mut cur = parent;
        for _ in 0..4096 {
            let id = cur?;
            if self.overrides.contains_key(id) { return Some(id) }
            cur = entries.iter().find(|e| e.id == id).and_then(|e| e.meta.parent.as_deref()).filter(|p| *p != id);
        }
        None
    }

    pub(crate) fn hover_row(&mut self, key: &SharedString, on: bool) -> bool {
        let was = self.list_hover.clone();
        if on { self.list_hover = Some(key.clone()) } else if self.list_hover.as_ref() == Some(key) { self.list_hover = None }
        was != self.list_hover
    }

    pub(crate) fn anchor(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.anchors.borrow().get(key).copied()
    }

    pub(crate) fn track(&self, key: &'static str) -> impl IntoElement {
        let rec = self.anchors.clone();
        canvas(move |b, _, _| {
            rec.borrow_mut().insert(key, b);
        }, |_, _, _, _| {})
        .absolute()
        .inset_0()
    }
}

fn sort_col(order: Order) -> Option<Col> {
    match order.field {
        PageSort::Visited => Some(Col::Visited),
        PageSort::Modified => Some(Col::Modified),
        PageSort::Created => Some(Col::Created),
        PageSort::Title | PageSort::Kind | PageSort::Manual => None,
    }
}

fn sort_glyph(dir: SortDir, size: f32) -> Svg {
    let g = icon("chevron-down", size, Theme::icon_muted());
    if dir == SortDir::Asc { g.with_transformation(Transformation::rotate(radians(std::f32::consts::PI))) } else { g }
}

pub(crate) fn sort_entries(v: &mut [Entry], order: Order) {
    v.sort_by(|a, b| order.cmp(a, b));
}

pub(crate) fn level_of(entries: &[Entry], parent: Option<&str>, order: Order) -> Vec<Entry> {
    let notes: std::collections::HashSet<&str> = entries.iter().filter_map(|e| e.note.as_deref()).collect();
    let mut v: Vec<Entry> = entries.iter().filter(|e| e.meta.parent.as_deref() == parent && !notes.contains(e.id.as_str())).map(crate::tree::face).collect();
    sort_entries(&mut v, order);
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub field: PageSort,
    pub dir: SortDir,
    pub folders_first: bool,
}

impl Order {
    pub(crate) fn cmp(&self, a: &Entry, b: &Entry) -> std::cmp::Ordering {
        let pin = b.meta.folder_pinned.cmp(&a.meta.folder_pinned);
        if pin != std::cmp::Ordering::Equal { return pin }
        if self.field == PageSort::Manual {
            return (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id));
        }
        let order = match self.field {
            PageSort::Title => fdl_core::natural::cmp(&a.title, &b.title),
            PageSort::Visited => visited(a).cmp(&visited(b)),
            PageSort::Modified => a.meta.modified.cmp(&b.meta.modified),
            PageSort::Created => a.meta.created.cmp(&b.meta.created),
            PageSort::Kind => kind_class(a).cmp(&kind_class(b)).then_with(|| fdl_core::natural::cmp(&a.title, &b.title)),
            PageSort::Manual => std::cmp::Ordering::Equal,
        }.then_with(|| a.meta.place().cmp(&b.meta.place())).then_with(|| a.id.cmp(&b.id));
        let order = if self.dir == SortDir::Asc { order } else { order.reverse() };
        let group = if self.folders_first { b.meta.folder.is_some().cmp(&a.meta.folder.is_some()) } else { std::cmp::Ordering::Equal };
        group.then(order)
    }
}

pub(crate) fn grid_of(s: &crate::store::Settings) -> bool { !(s.page_list || s.page_phone_list) }

fn kind_class(e: &Entry) -> u8 {
    use crate::store::DocKind;
    match e.meta.kind {
        _ if e.meta.folder.is_some() => 0,
        DocKind::Doc => if e.meta.markdown { 2 } else { 1 },
        DocKind::Board => 3,
        DocKind::Table => 4,
    }
}

fn visited(e: &Entry) -> u64 {
    if let Some(t) = HELD.with_borrow(|h| if h.1.is_empty() { None } else { h.1.get(&e.id).map(|v| v.1) }) { return t; }
    if e.meta.opened > 0 { e.meta.opened } else { e.meta.modified }
}

thread_local! {
    static HELD: RefCell<(u64, HashMap<String, (Option<String>, u64)>)> = Default::default();
}

fn shared_level(rows: &std::sync::Arc<Vec<Entry>>, parent: Option<&str>, order: Order) -> Rc<Vec<Entry>> {
    type Made = (std::sync::Weak<Vec<Entry>>, u64, Option<String>, Order, std::rc::Weak<Vec<Entry>>);
    thread_local! { static LEVELS: std::cell::RefCell<Vec<Made>> = const { std::cell::RefCell::new(vec![]) }; }
    let held = held_generation();
    LEVELS.with_borrow_mut(|made| {
        made.retain(|m| m.0.strong_count() > 0 && m.4.strong_count() > 0);
        let same = |m: &&Made| m.1 == held && m.3 == order && m.2.as_deref() == parent && std::ptr::eq(m.0.as_ptr(), std::sync::Arc::as_ptr(rows));
        if let Some(level) = made.iter().find(same).and_then(|m| m.4.upgrade()) { return level }
        let level = Rc::new(level_of(rows, parent, order));
        made.push((std::sync::Arc::downgrade(rows), held, parent.map(str::to_string), order, Rc::downgrade(&level)));
        level
    })
}

pub(crate) fn held_generation() -> u64 { HELD.with_borrow(|h| h.0) }

pub(crate) fn names_resorted() { HELD.with_borrow_mut(|h| h.0 += 1) }

pub(crate) fn hold(e: &Entry) {
    let t = visited(e);
    HELD.with_borrow_mut(|h| if !h.1.contains_key(&e.id) { h.1.insert(e.id.clone(), (e.meta.parent.clone(), t)); h.0 += 1; });
}

pub(crate) fn release_visits(parent: Option<&str>) {
    HELD.with_borrow_mut(|h| {
        let n = h.1.len();
        h.1.retain(|_, v| parent.is_some_and(|p| v.0.as_deref() != Some(p)));
        if h.1.len() != n { h.0 += 1; }
    });
}

fn cell_text(e: &Entry, c: Col) -> String {
    match c {
        Col::Modified => crate::ui::format_visit(e.meta.modified),
        Col::Created => crate::ui::format_visit(e.meta.created),
        Col::Visited => crate::ui::format_visit(visited(e)),
    }
}

fn weight3(mut d: Div) -> Div {
    d.style().flex_grow = Some(3.);
    d
}

pub(crate) fn entry_icon(e: &Entry) -> AnyElement {
    if e.meta.folder.is_some() && e.note.is_none() { return icon("folder", 22., Theme::icon()).mr(px(13.)).into_any_element(); }
    match &e.icon {
        _ if e.meta.named_by_file() => crate::search::doc_icon_named(crate::search::file_glyph(&e.meta)).mr(px(12.)).into_any_element(),
        Some(em) => div().size(px(24.)).mr(px(12.)).flex_none().flex().items_center().justify_center().text_size(px(18.)).child(em.clone()).into_any_element(),
        None => doc_icon().mr(px(12.)).into_any_element(),
    }
}

impl Workspace {
    pub(crate) fn card_click(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.batch.is_none() { return self.open(id, window, cx) }
        if !self.in_batch_scope(id) { return }
        if !self.toggle_check(id) {
            self.show_toast_kind(crate::ui::ToastKind::Error, &crate::localized_format!("一次最多选择 {} 项", "Select up to {} items at a time", crate::sidebar::BATCH_LIMIT), cx);
        }
        cx.notify();
    }

    pub(crate) fn card_check(&self, e: &Entry) -> Option<crate::design::Checkbox> {
        use crate::sidebar::{BATCH_LIMIT, Check, checkbox};
        let sel = self.batch.as_ref().filter(|_| self.in_batch_scope(&e.id))?;
        let on = sel.contains(&e.id);
        Some(checkbox(if on { Check::On } else { Check::Off }, !on && sel.len() >= BATCH_LIMIT))
    }

    pub(crate) fn level_entries(&self, parent: Option<&str>) -> Rc<Vec<Entry>> {
        let (key, order) = (self.list_key(), self.level_order(parent));
        let mut level = self.folder_page.level.borrow_mut();
        if let Some(l) = level.as_ref().filter(|l| l.key == key && l.order == order && l.parent.as_deref() == parent) { return l.entries.clone(); }
        let entries = shared_level(&self.entries.shared(), parent, order);
        *level = Some(Level { key, parent: parent.map(str::to_string), order, entries: entries.clone() });
        entries
    }

    pub(crate) fn level_order(&self, parent: Option<&str>) -> Order {
        self.folder_page.effective_order(parent, &self.entries)
    }

    pub(crate) fn prepare_manual_order(&mut self, record: bool, cx: &mut Context<Self>) -> bool {
        if self.tree_writes_pending() { return false; }
        let previous = self.store.track_file_changes();
        match self.store.initialize_manual_order() {
            Err(e) => { self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx); return false; }
            Ok(false) => return true,
            Ok(true) => self.entries.set(self.store.list()),
        }
        if record { self.remember_files(previous, crate::settings::tr("初始化手动排序", "Initialize manual order")); }
        true
    }

    pub(crate) fn manual_page_sort(&self) -> bool { self.folder_page.sort == PageSort::Manual }

    pub(crate) fn list_key(&self) -> (u64, u64) { (self.entries.generation(), held_generation()) }

    pub(crate) fn hold_visit(&self, id: &str) {
        let Some(e) = self.entries.iter().find(|e| e.id == id) else { return };
        if self.level_order(e.meta.parent.as_deref()).field != PageSort::Visited { return }
        hold(e)
    }

    fn sort_head(&self, id: SharedString, label: &'static str, sorted: bool, on: Option<PageSort>, order: Order, cx: &mut Context<Self>) -> Stateful<Div> {
        let dir = order.dir;
        div()
            .id(id)
            .relative()
            .px(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(ROW_RADIUS))
            .text_size(px(crate::theme::ui_font()))
            .line_height(px(crate::design::text::primary_line().max(24.)))
            .text_color(if sorted { Theme::text() } else { list_header_text() })
            .when(sorted, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(on.is_some(), |d| d.cursor_control().hover(|s| s.bg(Theme::fill_hover())))
            .child(crate::settings::label(label))
            .when(sorted, |d| d.child(sort_glyph(dir, 12.)))
            .when_some(on, |d, field| d.on_click(cx.listener(move |w, _, _, cx| w.sort_open_folder(field, cx))))
    }

    fn sort_open_folder(&mut self, field: PageSort, cx: &mut Context<Self>) {
        let owner = self.folder_page.sort_owner(self.folder_current.as_deref(), &self.entries).map(str::to_string);
        let Some((owner, own)) = owner.and_then(|o| Some((o.clone(), self.folder_page.own_sort(&o)?))) else { return self.sort_by(field, cx) };
        let dir = if own.field == field { own.dir.flip() } else { field.default_dir() };
        self.set_folder_sort(&owner, Some(SortSpec { field, dir }), cx);
    }

    pub(crate) fn set_folder_sort(&mut self, folder: &str, spec: Option<SortSpec>, cx: &mut Context<Self>) {
        self.folder_page.set_override(folder, spec);
        release_visits(None);
        self.save_page_view();
        self.folder_page.folder_grid_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page.folder_list_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page.view_menu = false;
        self.folder_page.sort_sub = false;
        self.row_menu = None;
        cx.notify();
    }

    pub(crate) fn folder_sort_row(&self, id: &'static str, label: &'static str, open: bool, set: SortSubSet, cx: &mut Context<Self>) -> MenuItem {
        let manual = self.folder_page.sort == PageSort::Manual;
        let (hover, key, click) = (set.clone(), set.clone(), set);
        MenuItem::new(id).icon("sort-down").label(label).submenu(true).open(open && !manual).disabled(manual)
            .child(canvas(|b, _, _| SORT_ROW.with(|r| r.set(Some(b))), |_, _, _, _| {}).absolute().inset_0())
            .on_hover(crate::design::sub_hover(cx.listener(move |w, on: &bool, _, cx| { if *on && hover(w, true) { cx.notify(); } })))
            .opens(crate::docmenu::on_ws(cx, move |w, cx| { key(w, true); cx.notify(); }))
            .on_click(cx.listener(move |w, _, _, cx| { if !manual { click(w, true); cx.notify(); } }))
    }

    pub(crate) fn sort_sub_shut(&self, set: SortSubSet, cx: &mut Context<Self>) -> impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static {
        crate::design::sub_move(cx.listener(move |w, ev: &MouseMoveEvent, _, cx| {
            if SORT_ROW.with(|r| r.get()).is_some_and(|b| b.contains(&ev.position)) { return }
            if set(w, false) { cx.notify(); }
        }))
    }

    pub(crate) fn folder_sort_sub(&self, folder: &str, open: bool, set: SortSubSet, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = SORT_ROW.with(|r| r.get()).filter(|_| open && self.folder_page.sort != PageSort::Manual);
        let Some(row) = row else { SORT_SUB.with(|s| s.set(None)); return None };
        let pad = px(crate::design::menu::PAD);
        let own = self.folder_page.own_sort(folder);
        use crate::design::menu::{PAD, ROW_H, SEP_H};
        let h = 2. * PAD + if own.is_some() { 8. * ROW_H + 2. * SEP_H } else { 6. * ROW_H + SEP_H };
        let top = row.top() - pad;
        let top = top - px((h - crate::design::room(point(row.left(), top), Anchor::TopLeft)).max(0.));
        let span = Bounds::new(point(row.left() - pad, top), size(row.size.width + pad * 2., px(0.)));
        let follow = folder.to_string();
        let mut sub = Popover::new("folder-sort-sub").menu().submenu().w(px(crate::design::menu_w::SM))
            .keyboard(crate::docmenu::on_ws(cx, move |w, cx| { set(w, false); cx.notify(); }))
            .child(canvas(|b, _, _| SORT_SUB.with(|s| s.set(Some(b))), |_, _, _, _| {}).absolute().inset_0())
            .child(MenuItem::new("folder-sort-follow").label(crate::settings::tr("跟随全局", "Follow global")).checked(own.is_none())
                .on_click(cx.listener(move |w, _, _, cx| w.set_folder_sort(&follow, None, cx))))
            .child(MenuSeparator::new());
        for (index, field) in SORTS[1..].iter().copied().enumerate() {
            let f = folder.to_string();
            sub = sub.child(MenuItem::new(SharedString::from(format!("folder-sort-{index}"))).label(crate::settings::label(field.label()))
                .checked(own.is_some_and(|s| s.field == field))
                .on_click(cx.listener(move |w, _, _, cx| {
                    let dir = match w.folder_page.own_sort(&f) { Some(s) if s.field == field => s.dir.flip(), _ => field.default_dir() };
                    w.set_folder_sort(&f, Some(SortSpec { field, dir }), cx);
                })));
        }
        if let Some(spec) = own {
            sub = sub.child(MenuSeparator::new());
            for (index, dir) in [SortDir::Asc, SortDir::Desc].into_iter().enumerate() {
                let f = folder.to_string();
                sub = sub.child(MenuItem::new(SharedString::from(format!("folder-dir-{index}"))).label(dir.label()).checked(spec.dir == dir)
                    .on_click(cx.listener(move |w, _, _, cx| w.set_folder_sort(&f, Some(SortSpec { field: spec.field, dir }), cx))));
            }
        }
        Some(deferred(crate::design::beside(span, 4., false).child(sub)).with_priority(2).into_any_element())
    }

    pub(crate) fn sort_by(&mut self, field: PageSort, cx: &mut Context<Self>) {
        if field == PageSort::Manual {
            if self.folder_page.sort != PageSort::Manual && !self.prepare_manual_order(true, cx) { return; }
            self.folder_page.sort = PageSort::Manual;
        } else if self.folder_page.sort == field {
            self.folder_page.sort_dir = self.folder_page.sort_dir.flip();
        } else {
            self.folder_page.sort = field;
            self.folder_page.sort_dir = field.default_dir();
        }
        release_visits(None);
        self.save_page_view();
        self.folder_page.folder_grid_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page.folder_list_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn thumb(&self, e: &Entry) -> Thumb {
        self.thumb_with(e, None)
    }

    fn thumb_with(&self, e: &Entry, preview: Option<crate::model::Document>) -> Thumb {
        let root = self.store.top_of(&e.id).and_then(|k| self.store.top_path(&k));
        let was = CARD_ROOT.with(|r| r.replace(root));
        let t = self.thumb_in(e, preview);
        CARD_ROOT.with(|r| *r.borrow_mut() = was);
        t
    }

    fn thumb_in(&self, e: &Entry, preview: Option<crate::model::Document>) -> Thumb {
        use std::hash::{Hash, Hasher};
        let mut stamp = rustc_hash::FxHasher::default();
        e.meta.modified.hash(&mut stamp);
        crate::settings::feishu().hash(&mut stamp);
        let file_time = (e.meta.kind == crate::store::DocKind::Table).then(|| self.store.file_path(&e.id).and_then(|p| modified(&p))).flatten();
        file_time.hash(&mut stamp);
        let cached_tables = self.folder_page.thumbs.borrow().get(&e.id).map(|(_, t, _)| tables_time(&t.tables)).unwrap_or(0);
        let page_stamp = stamp.clone();
        cached_tables.hash(&mut stamp);
        let base_stamp = stamp.finish();
        let listed = (self.entries.generation(), base_stamp);
        if let Some((m, t, used)) = self.folder_page.thumbs.borrow_mut().get_mut(&e.id)
            && (if t.has_subpages { t.listed == listed } else { *m == base_stamp }) { *used = web_time::Instant::now(); return t.clone(); }
        if self.folder_page.thumb_deferred.get() && preview.is_none() {
            let mut q = self.folder_page.thumb_queue.borrow_mut();
            let waits = self.folder_page.thumb_failed.borrow().get(&e.id).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2));
            if !waits && !q.iter().any(|(card, g)| card.id == e.id && *g == self.entries.generation()) {
                if q.len() >= 128 { q.remove(0); }
                q.push((e.clone(), self.entries.generation()));
            }
            return self.folder_page.thumbs.borrow().get(&e.id).map(|(_, t, _)| t.clone()).unwrap_or_else(|| Rc::new(ThumbContent { blocks: vec![], eqnos: HashMap::new(), grids: HashMap::new(), has_subpages: false, tables: vec![], listed: (0, 0) }));
        }
        let load_children = || {
            let tree = crate::tree::Tree::new(&self.entries);
            let level = if e.note.is_some() { Some(e.id.as_str()) } else { e.meta.parent.as_deref() };
            let children: Vec<&Entry> = tree.children(level).iter().copied().filter(|p| p.id != e.id).collect();
            let mut s = page_stamp.clone();
            for child in &children { (&child.id, &child.title, &child.icon).hash(&mut s); }
            (children, s)
        };
        let mut list = None;
        if let Some((m, t, used)) = self.folder_page.thumbs.borrow_mut().get_mut(&e.id) && t.has_subpages {
            let (children, children_stamp) = load_children();
            let mut full_stamp = children_stamp.clone();
            cached_tables.hash(&mut full_stamp);
            if *m == full_stamp.finish() {
                *used = web_time::Instant::now();
                *t = Rc::new(ThumbContent { blocks: t.blocks.clone(), eqnos: t.eqnos.clone(), grids: t.grids.clone(), has_subpages: true, tables: t.tables.clone(), listed });
                return t.clone();
            }
            list = Some((children, children_stamp));
        }
        let _s = crate::devtools::span("thumb-miss");
        fn subpages(blocks: &mut [crate::model::Block], entries: &[&Entry], budget: &mut usize) {
            for b in blocks {
                if matches!(b.kind, BlockKind::SubPageList) {
                    b.children = entries.iter().take(*budget).map(|e| crate::model::Block::text(&format!("{}{}", e.icon.as_ref().map(|i| format!("{i} ")).unwrap_or_default(), display_title(&e.title)))).collect();
                    *budget -= b.children.len();
                } else {
                    subpages(&mut b.children, entries, budget);
                    if let BlockKind::Table(t) = &mut b.kind { for row in &mut t.rows { for cell in row { subpages(&mut cell.blocks, entries, budget); } } }
                }
            }
        }
        let mut budget = 32;
        let (mut eqnos, mut grids) = (HashMap::new(), HashMap::new());
        let doc = { let _s = crate::devtools::span("thumb-load"); preview.map_or_else(|| self.store.load(e.note.as_deref().unwrap_or(&e.id)), Ok) };
        let loaded = doc.as_ref().map(|doc| {
            if e.meta.kind == crate::store::DocKind::Table {
                return doc.blocks.iter().filter_map(|b| match &b.kind {
                    BlockKind::DataTable(r) => { let g = card_grid(r, false)?; let copy = b.clone(); grids.insert(copy.id, g); Some(copy) }
                    _ => None,
                }).collect();
            }
            let numbers = crate::editor::equation_numbers(doc);
            thumb_blocks(&doc.blocks, &mut budget, 0, &numbers, &mut eqnos, &mut grids)
        });
        let read = loaded.is_ok();
        let mut blocks = loaded.unwrap_or_default();
        let has_subpages = has_subpage_list(&blocks);
        let mut content_stamp = if has_subpages {
            let (children, children_stamp) = list.unwrap_or_else(load_children);
            subpages(&mut blocks, &children, &mut budget);
            children_stamp
        } else { page_stamp.clone() };
        let mut tables = vec![];
        if let Ok(doc) = &doc { table_srcs(&doc.blocks, &mut tables); }
        let tt = tables_time(&tables);
        tt.hash(&mut content_stamp);
        let stamp = content_stamp.finish();
        let listed = if has_subpages && tt != cached_tables {
            let mut base = page_stamp;
            tt.hash(&mut base);
            (self.entries.generation(), base.finish())
        } else { listed };
        let t: Thumb = Rc::new(ThumbContent { blocks, eqnos, grids, has_subpages, tables, listed });
        if !read { return t; }
        let mut thumbs = self.folder_page.thumbs.borrow_mut();
        if thumbs.len() >= 128 && !thumbs.contains_key(&e.id) {
            let oldest = thumbs.iter().min_by_key(|(_, (_, _, used))| *used).map(|(id, _)| id.clone());
            if let Some(id) = oldest { thumbs.remove(&id); }
        }
        thumbs.insert(e.id.clone(), (stamp, t.clone(), web_time::Instant::now()));
        t
    }

    pub(crate) fn pump_thumbs(&mut self, cx: &mut Context<Self>) {
        if self.folder_page.thumb_task.is_some() || self.folder_page.thumb_queue.borrow().is_empty() { return }
        let task = cx.spawn(async move |this: WeakEntity<Workspace>, cx: &mut AsyncApp| {
            loop {
                let Ok(Some((e, generation, load))) = this.update(cx, |w, _| {
                    let mut q = w.folder_page.thumb_queue.borrow_mut();
                    q.retain(|(_, g)| *g == w.entries.generation());
                    let (e, generation) = q.last()?.clone();
                    let load = w.store.preview_load(e.note.as_deref().unwrap_or(&e.id));
                    Some((e, generation, load))
                }) else { break };
                let read = match load {
                    Some(job) => Some(cx.background_executor().spawn(async move { job.run() }).await),
                    None => None,
                };
                let built = this.update(cx, |w, cx| {
                    w.folder_page.thumb_queue.borrow_mut().retain(|(card, g)| card.id != e.id || *g != generation);
                    if generation != w.entries.generation() { cx.notify(); return }
                    let id = e.note.as_deref().unwrap_or(&e.id);
                    if w.store.is_encrypted(id) {
                        cx.notify();
                        return;
                    }
                    let doc = match read { Some(r) => r.and_then(|r| w.store.finish_preview(id, r)), None => w.store.load(id) };
                    if let Ok(doc) = doc {
                        let was = w.folder_page.thumb_deferred.replace(false);
                        w.thumb_with(&e, Some(doc));
                        w.folder_page.thumb_deferred.set(was);
                        w.folder_page.thumb_failed.borrow_mut().remove(&e.id);
                        fetch_card_grids(cx);
                    } else {
                        w.folder_page.thumb_failed.borrow_mut().insert(e.id.clone(), web_time::Instant::now());
                    }
                    cx.notify();
                });
                if built.is_err() { break }
            }
            let _ = this.update(cx, |w, _| { w.folder_page.thumb_task = None; });
        });
        self.folder_page.thumb_task = Some(task);
    }

    fn open_row_menu(&mut self, id: &str, key: &str, cx: &mut Context<Self>) {
        let b = self.more_bounds.borrow().get(key).copied();
        let Some(b) = b else { return };
        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
        self.row_menu = Some(RowMenu { id: id.to_string(), pos, corner, sub: false, batch: false, from: Some(key.to_string()) });
        cx.notify();
    }

    pub(crate) fn card_more(&self, e: &Entry, key: String, cx: &mut Context<Self>) -> crate::design::Button {
        let id = e.id.clone();
        let (rec, k2) = (self.more_bounds.clone(), key.clone());
        let open = self.row_menu.as_ref().is_some_and(|m| m.id == e.id && m.from.as_deref() == Some(key.as_str()));
        crate::design::Button::ghost(SharedString::from(key.clone()))
            .sized(crate::design::ButtonSize::Xs)
            .relative()
            .icon("ellipsis")
            .has_popup().selected(open)
            .child(canvas(move |b, _, _| {
                rec.borrow_mut().insert(key.clone(), b);
            }, |_, _, _, _| {}).absolute().inset_0())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |w, _, _, cx| {
                cx.stop_propagation();
                w.open_row_menu(&id, &k2, cx);
            }))
    }

    pub(crate) fn reset_folder_scroll(&self) {
        self.folder_page.folder_grid_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page.folder_list_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page.masonry.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub(crate) fn sorts_by_hand(s: &crate::store::Settings) -> bool { s.page_sort.as_deref().map(PageSort::of).unwrap_or(PageSort::Manual) == PageSort::Manual }

    pub(crate) fn load_page_view(&mut self) {
        let s = self.store.settings();
        self.folder_page.grid = grid_of(&s);
        self.folder_page.hidden_cols = COLS.into_iter().filter(|c| s.page_hidden_cols.iter().any(|k| k == c.key())).collect();
        self.folder_page.folders_first = s.page_folders_first.unwrap_or(true);
        self.folder_page.sort = s.page_sort.as_deref().map(PageSort::of).unwrap_or(PageSort::Manual);
        release_visits(None);
        self.folder_page.sort_dir = s.page_sort_dir.as_deref().map(SortDir::of).unwrap_or_else(|| self.folder_page.sort.default_dir());
        self.folder_page.overrides = Rc::new(parse_folder_sorts(&s.folder_sorts));
        self.folder_page.saved_sorts = s.folder_sorts;
        self.store.set_place_by_hand(self.folder_page.sort == PageSort::Manual);
    }

    pub(crate) fn save_page_view(&mut self) {
        let mut s = self.store.settings();
        s.page_folders_first = Some(self.folder_page.folders_first);
        s.page_phone_list = false;
        s.page_hidden_cols = self.folder_page.hidden_cols.iter().map(|c| c.key().to_string()).collect();
        (s.page_list, s.page_sort) = (!self.folder_page.grid, Some(self.folder_page.sort.key().to_string()));
        s.page_sort_dir = Some(self.folder_page.sort_dir.key().to_string());
        s.folder_sorts = self.folder_page.saved_sorts.clone();
        self.store.set_place_by_hand(self.folder_page.sort == PageSort::Manual);
        if let Err(e) = self.store.save_settings(&s) { eprintln!("无法保存文件夹视图：{e}"); }
    }

    pub(crate) fn render_empty(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let header = crate::trash::page_header_with(self, div(), 18., cx);
        div().flex_1().min_w_0().h_full().flex().flex_col().child(header).child(self.empty_main(cx)).into_any_element()
    }

    fn page_row_lit(&self, entry: &Entry) -> bool {
        self.folder_page.list_hover.as_ref().is_some_and(|h| *h == format!("page-row-{}", entry.id))
            || self.row_menu.as_ref().is_some_and(|m| m.id == entry.id)
    }

    pub(crate) fn render_page_list(&self, entries: &Rc<Vec<Entry>>, cx: &mut Context<Self>) -> AnyElement {
        let list_scroll = &self.folder_page.folder_list_scroll;
        self.page_nav.cols.set(1);
        let cols: Vec<Col> = COLS.into_iter().filter(|c| !self.folder_page.hidden_cols.contains(c)).collect();
        let order = self.level_order(self.folder_current.as_deref());
        let sort = sort_col(order);
        let title_cell = || div().flex_grow_1().flex_shrink_1().flex_basis(relative(0.)).min_w(px(200.));
        let col_cell = || div().flex_grow_1().flex_shrink_1().flex_basis(relative(0.)).max_w(px(240.)).min_w(px(120.));
        let mut header = div()
            .h(px(33.))
            .mt(px(8.))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(row_line(entries.first().is_some_and(|e| self.page_row_lit(e))))
            .child(
                weight3(title_cell()).pl(px(20.)).child(
                    self.sort_head(SharedString::from("page-col-title"), "标题", order.field == PageSort::Title, Some(PageSort::Title), order, cx),
                ),
            );
        for c in &cols {
            let sorted = sort == Some(*c);
            header = header.child(
                col_cell().pl(px(20.)).child(
                    self.sort_head(SharedString::from(format!("page-col-{}", c.label())), c.label(), sorted, c.sort(), order, cx),
                ),
            );
        }
        header = header.child(div().w(px(60.)).flex_none());
        let entries = entries.clone();
        let rows = if entries.is_empty() {
            div().id("page-rows").flex_1().min_h_0().overflow_y_scroll().track_scroll(&list_scroll.0.borrow().base_handle).px(px(24.)).pb(px(24.))
                .child(div().pt(px(72.)).child(empty_state("illus/empty-list.svg", crate::settings::text("当前列表暂无内容")))).into_any_element()
        } else { uniform_list("page-rows", entries.len(), cx.processor(move |ws, range: std::ops::Range<usize>, _, cx| {
            ws.folder_page.folders.clear_row_bounds();
            range.map(|i| {
                let e = &entries[i];
                let (id, id2, arm) = (e.id.clone(), e.id.clone(), e.id.clone());
                let menu_on = ws.row_menu.as_ref().is_some_and(|m| m.id == e.id);
                let check = ws.card_check(e);
                let key = SharedString::from(format!("page-row-{}", e.id));
                if ws.card_dragging(&e.id) {
                    let slot = div().id(key).relative().h(px(56.)).child(ws.record_card(&e.id))
                        .child(div().absolute().inset_0().rounded(px(ROW_RADIUS)).bg(Theme::fill_hover()));
                    return div().px(px(24.)).child(ws.card_motion(&e.id, slot.into_any_element())).into_any_element();
                }
                let over = ws.card_drop_over(&e.id);
                let mut row = div()
                    .id(key.clone())
                    .relative().child(ws.record_card(&e.id)).children(crate::devtools::anchor_probe(format!("list:{}", display_title(&e.title))))
                    .when(check.is_none(), |d| d.on_mouse_down(MouseButton::Left, cx.listener(move |w, ev: &MouseDownEvent, _, cx| w.arm_card_drag(&arm, ev.position, cx))))
                    .when(over, |d| d.bg(Theme::sidebar_drop()).rounded(px(ROW_RADIUS)))
                    .h(px(56.))
                    .flex()
                    .items_center()
                    .when(i > 0, |d| d.border_t_1().border_color(row_line(ws.page_row_lit(&entries[i - 1]) || ws.page_row_lit(e))))
                    .cursor_default()
                    .hover(row_hover)
                    .on_hover(cx.listener(move |w, on: &bool, _, cx| if w.folder_page.hover_row(&key, *on) { cx.notify() }))
                    .when(menu_on, |d| d.bg(Theme::fill_hover()).rounded(px(ROW_RADIUS)))
                    .on_click(cx.listener(move |w, ev: &ClickEvent, window, cx| if ev.modifiers().secondary(cx) && w.batch.is_none() { w.open_in_new_tab(&id, false, window, cx) } else { w.card_click(&id, window, cx) }))
                    .when(check.is_none(), |d| d.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                            w.row_menu = Some(RowMenu { id: id2.clone(), pos: ev.position, corner: Anchor::TopLeft, sub: false, batch: false, from: None });
                            cx.notify();
                        }),
                    ))
                    .child(
                        weight3(title_cell())
                            .pl(px(24.))
                            .pr(px(16.))
                            .flex()
                            .items_center()
                            .when_some(check, |d, c| d.child(c.mr(px(12.))))
                            .child(entry_icon(e))
                            .child(div().min_w_0().text_size(px(crate::theme::ui_font() + 2.)).line_height(px(((crate::theme::ui_font() + 2.) * 1.46).round())).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(display_title(&e.title))))
                            .when(ws.store.is_encrypted(e.note.as_deref().unwrap_or(&e.id)), |d| {
                                let target = e.note.as_deref().unwrap_or(&e.id);
                                let locked = !ws.store.is_unlocked(target);
                                d.child(icon("lock", 13., if locked { crate::design::color::warning() } else { crate::design::color::muted_foreground() }).ml(px(6.)).flex_none())
                            })
                            .when(e.meta.pinned, |d| d.child(icon("pin-filled", 14., Theme::pinned()).ml(px(6.)))),
                    );
                for c in &cols {
                    row = row.child(col_cell().pl(px(24.)).text_size(px(crate::theme::ui_font())).text_color(Theme::text_caption()).whitespace_nowrap().overflow_hidden().child(cell_text(e, *c)));
                }
                row = row.child(div().w(px(60.)).flex_none().flex().justify_end().pr(px(12.)).when(ws.batch.is_none(), |d| d.child(ws.card_more(e, format!("page-more-{}", e.id), cx))));
                div().px(px(24.)).child(ws.card_motion(&e.id, row.into_any_element())).into_any_element()
            }).collect::<Vec<_>>()
        })).flex_1().min_h_0().pb(px(24.)).track_scroll(list_scroll).into_any_element() };
        div().flex_1().min_h_0().flex().flex_col().child(header.mx(px(24.)))
            .child(div().relative().flex_1().min_h_0().flex().flex_col()
                .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, _, cx| w.track_card_press(ev, cx)))
                .child(rows).child(self.folder_page.list_scrollbar.render(&list_scroll.0.borrow().base_handle))).into_any_element()
    }

    pub(crate) fn render_page_grid(&self, entries: &Rc<Vec<Entry>>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let grid_scroll = &self.folder_page.folder_grid_scroll;
        let main_w = self.pane_w(window);
        let avail = (main_w - 48.).max(1.);
        let entries = entries.clone();
        let mixed = entries.iter().any(|e| e.meta.folder.is_some() && e.note.is_none());
        let gap = if mixed { 24. } else { 16. };
        let wide_cols = (((avail + gap) / (200. + gap)).floor() as usize).max(1);
        let n = if wide_cols >= 4 { (((avail + gap) / (240. + gap)).floor() as usize).max(4) } else { (((avail + gap) / (160. + gap)).floor() as usize).clamp(1, 3) };
        let col_w = (avail - gap * (n - 1) as f32) / n as f32;
        let card_h = col_w * (6. / 5.);
        let rows = entries.len().div_ceil(n);
        self.page_nav.cols.set(n);
        let grid = uniform_list("page-grid-area", rows, cx.processor(move |workspace, range: std::ops::Range<usize>, window, cx| {
            let was = workspace.folder_page.thumb_deferred.replace(!cfg!(target_family = "wasm"));
            let cards: Vec<AnyElement> = range.map(|row| {
                let start = row * n;
                let end = (start + n).min(entries.len());
                div().w_full().h(px(card_h + gap)).px(px(24.)).pb(px(gap))
                    .grid().grid_cols(n as u16).gap(px(gap))
                    .children(entries[start..end].iter().map(|e| {
                        let card = if e.meta.folder.is_some() && e.note.is_none() { workspace.render_folder_card(e, col_w, card_h, window, cx) }
                        else { workspace.render_doc_card(e, card_h, cx) };
                        workspace.card_motion(&e.id, card)
                    }))
                    .into_any_element()
            }).collect();
            workspace.folder_page.thumb_deferred.set(was);
            if workspace.folder_page.thumb_task.is_none() && !workspace.folder_page.thumb_queue.borrow().is_empty() {
                let entity = cx.entity();
                window.defer(cx, move |_, cx| { entity.update(cx, |w, cx| w.pump_thumbs(cx)); });
            }
            fetch_card_grids(cx);
            cards
        }))
        .flex_1().min_h_0().pt(px(16.)).pb(px(32.)).track_scroll(grid_scroll);
        let scroll = grid_scroll.0.borrow().base_handle.clone();
        div().relative().flex_1().min_h_0().flex().flex_col()
            .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, _, cx| w.track_card_press(ev, cx)))
            .child(grid).child(self.folder_page.grid_scrollbar.render(&scroll)).into_any_element()
    }

    pub(crate) fn thumb_page(&self, e: &Entry, pad: f32) -> Div {
        let thumb = self.thumb(e);
        self.thumb_page_with(e, &thumb, pad, 0., GRID_ROOM)
    }

    fn thumb_page_with(&self, e: &Entry, thumb: &Thumb, pad: f32, indent: f32, h: f32) -> Div {
        let target_id = e.note.as_deref().unwrap_or(&e.id);
        if self.store.is_encrypted(target_id) {
            let locked = !self.store.is_unlocked(target_id);
            let title = display_title(&e.title);
            return div()
                .size_full()
                .p(px(pad))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .pl(px(indent))
                        .child(icon("lock", 13., if locked { crate::design::color::warning() } else { crate::design::color::muted_foreground() }).flex_none())
                        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::BOLD).child(ui_text(title))),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .child(icon("lock", 26., if locked { crate::design::color::warning() } else { Theme::text_placeholder() }))
                        .child(
                            div()
                                .text_size(px(crate::theme::ui_font()))
                                .text_color(Theme::text_placeholder())
                                .child(ui_text(if locked {
                                    crate::settings::tr("已加密文档", "Encrypted document")
                                } else {
                                    crate::settings::tr("已解锁加密文档", "Unlocked encrypted document")
                                })),
                        ),
                );
        }
        if thumb.blocks.is_empty() && e.title.trim().is_empty() {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(img(crate::trash::illus_for("illus/blank-doc.svg")).size(px(64.)))
                    .child(div().mt(px(4.)).text_size(px(crate::theme::ui_font() + 1.)).line_height(px(((crate::theme::ui_font() + 1.) * 1.5).round())).text_color(Theme::text_placeholder()).child(crate::settings::text("空白文档")))
            } else {
                let mut p = div().size_full().p(px(pad)).overflow_hidden().flex().flex_col();
                p = p.child(div().flex_none().flex().items_start().gap(px(6.)).mb(px(8.)).pl(px(indent))
                    .when_some(e.icon.as_ref(), |d, emoji| d.child(div().flex_none().text_size(px(14.)).line_height(px(20.)).child(emoji.clone())))
                    .child(div().min_w_0().text_size(px(14.)).line_height(px(20.)).font_weight(FontWeight::BOLD).child(e.title.clone())));
                if e.meta.kind == crate::store::DocKind::Board {
                    let board = thumb.blocks.iter().find_map(|b| match &b.kind { BlockKind::Board(bd) => Some(bd.clone()), _ => None }).unwrap_or_default();
                    return p.child(canvas(|_, _, _| {}, move |bounds, _, window, cx| crate::board::render::paint_card(&board, bounds, window, cx)).flex_1().w_full());
                }
                if e.meta.kind == crate::store::DocKind::Table {
                    return p.children(thumb.blocks.first().and_then(|b| thumb.grids.get(&b.id)).map(|g| g.element(bs::scale(), h - pad - 28.)));
                }
                for (i, block) in thumb.blocks.iter().enumerate() {
                    let (mt, _) = bs::gap(&block.kind);
                    let prev = if i == 0 { 0. } else { bs::gap(&thumb.blocks[i - 1].kind).1 };
                    p = p.child(div().flex_none().mt(px(mt.max(prev) * bs::scale())).child(thumb_block(block, 0, None, false, thumb)));
                }
                p
            }
    }

    pub(crate) fn render_doc_card(&self, e: &Entry, card_h: f32, cx: &mut Context<Self>) -> AnyElement { self.render_doc_card_with(e, card_h, true, cx) }

    pub(crate) fn render_doc_card_with(&self, e: &Entry, card_h: f32, drag: bool, cx: &mut Context<Self>) -> AnyElement {
            const RING: f32 = 3.;
            let id = e.id.clone();
            let id2 = e.id.clone();
            let thumb = self.thumb(e);
            let radius = 32.;
            let menu_on = self.row_menu.as_ref().is_some_and(|m| m.id == e.id);
            let check = self.card_check(e);
            let page = self.thumb_page_with(e, &thumb, 18., if check.is_some() { CHECK_ROOM } else { 0. }, card_h);
            let arm = e.id.clone();
            if self.card_dragging(&e.id) {
                return div().id(SharedString::from(format!("page-card-{}", e.id))).w_full().min_w_0().h(px(card_h)).relative()
                    .child(self.record_card(&e.id))
                    .child(crate::ui::squircle_surface(radius, Theme::fill_hover()).size_full())
                    .into_any_element();
            }
                div()
                    .id(SharedString::from(format!("page-card-{}", e.id)))
                    .when(check.is_none() && drag, |d| d.on_mouse_down(MouseButton::Left, cx.listener(move |w, ev: &MouseDownEvent, _, cx| w.arm_card_drag(&arm, ev.position, cx))))
                    .child(self.record_card(&e.id)).children(crate::devtools::anchor_probe(format!("card:{}", display_title(&e.title))))
                    .w_full().min_w_0().h(px(card_h)).relative().group("page-card")
                    .flex_none()
                    .cursor_control()
                    .child(div().absolute().left(px(6.)).right(px(6.)).top(px(10.)).bottom_0().rounded(px(radius * 0.6)).shadow(crate::design::shadow::sheet()))
                    .on_click(cx.listener(move |w, ev: &ClickEvent, window, cx| if ev.modifiers().secondary(cx) && w.batch.is_none() { w.open_in_new_tab(&id, false, window, cx) } else { w.card_click(&id, window, cx) }))
                    .when(check.is_none(), |d| d.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                            w.row_menu = Some(RowMenu { id: id2.clone(), pos: ev.position, corner: Anchor::TopLeft, sub: false, batch: false, from: None });
                            cx.notify();
                        }),
                    ))
                    .child(crate::ui::squircle_surface(radius, Theme::bg_body()).size_full().overflow_hidden().child(page.relative()))
                    .child(crate::ui::squircle_outline(radius, 0.5, Theme::line_sheet()))
                    .child(div().absolute().left(px(-RING)).right(px(-RING)).top(px(-RING)).bottom(px(-RING))
                        .when(!menu_on, |d| d.opacity(0.).group_hover("page-card", |s| s.opacity(1.)))
                        .child(crate::ui::squircle_outline(radius + RING, RING, Theme::ring_sheet())))
                    .when_some(check, |d, c| d.child(div().absolute().top(px(18.)).left(px(18.)).h(px(20.)).flex().items_center().child(c)))
                    .when(self.batch.is_none(), |d| d.child(
                        div().absolute().top(px(8.)).right(px(8.))
                            .when(!menu_on, |d| d.opacity(0.).group_hover("page-card", |s| s.opacity(1.)))
                            .child(self.card_more(e, format!("page-gmore-{}", e.id), cx).rounded_full().bg(Theme::bg_overlay())),
                    ))
            .into_any_element()
    }

    pub(crate) fn render_page_menus(&self, _window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        if !matches!(self.view, crate::app::View::Default | crate::app::View::Folder) {
            return out;
        }
        let place = |pos: Point<Pixels>, corner: Anchor, menu: Popover| {
            deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu.fit(crate::design::room(pos, corner)))).with_priority(2).into_any_element()
        };
        if self.folder_page.view_menu && let Some(b) = self.folder_page.anchor("page-view") {
            let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
            out.push(place(pos, corner, self.view_menu(cx)));
            if let Some(folder) = self.folder_current.as_deref() { out.extend(self.folder_sort_sub(folder, self.folder_page.sort_sub, view_sort_sub(), cx)); }
        }
        out
    }
}

#[cfg(test)]
mod sort_tests {
    use super::{FolderPage, Order, PageSort, SortDir, SortSpec, level_of, parse_folder_sorts, sort_entries, hold, release_visits, held_generation};
    use crate::store::Entry;

    fn page(id: &str, title: &str, modified: u64, created: u64, order: u64, folder: bool) -> Entry {
        Entry {
            id: id.into(),
            meta: crate::store::Meta {
                modified,
                created,
                order,
                parent: Some("p".into()),
                folder: folder.then(|| format!("{id}-dir")),
                ..Default::default()
            },
            title: title.into(),
            icon: None,
            body: "".into(),
            props: None,
            reminders: vec![],
            links: vec![],
            note: None,
            top: String::new(), tags: vec![], aliases: vec![],
        }
    }

    fn ids(v: &[Entry]) -> Vec<&str> { v.iter().map(|e| e.id.as_str()).collect() }

    #[test]
    fn sort_keys_persistence_and_settings_compat() {
        use crate::store::{FolderSort, Settings};
        assert!(crate::app::Workspace::sorts_by_hand(&Settings::default()));
        let s: Settings = serde_json::from_str(r#"{"home_sort":"visited","home_sort_dir":"asc"}"#).unwrap();
        assert!(!crate::app::Workspace::sorts_by_hand(&s) && (s.page_sort.as_deref(), s.page_sort_dir.as_deref()) == (Some("visited"), Some("asc")));
        for (key, sort) in [("manual", PageSort::Manual), ("visited", PageSort::Visited), ("modified", PageSort::Modified), ("created", PageSort::Created), ("title", PageSort::Title), ("kind", PageSort::Kind)] {
            assert_eq!((PageSort::of(key), sort.key()), (sort, key));
        }
        assert_eq!((PageSort::of("something newer"), PageSort::Kind.default_dir(), PageSort::Kind.directional()), (PageSort::Manual, SortDir::Asc, true));

        let old: Settings = serde_json::from_str(r#"{"home_sort":"title","home_folders_first":false}"#).unwrap();
        let off: Settings = serde_json::from_str(r#"{"folders_first":false}"#).unwrap();
        assert_eq!((old.page_folders_first, off.page_folders_first), (None, Some(false)));
        assert!(serde_json::to_string(&Settings { page_folders_first: Some(true), ..Default::default() }).unwrap().contains(r#""folders_first":true"#));
        for (json, grid) in [(r#"{}"#, true), (r#"{"home_list":true}"#, false), (r#"{"page_phone_list":true}"#, false), (r#"{"home_list":true,"page_phone_list":true}"#, false)] {
            assert_eq!(super::grid_of(&serde_json::from_str(json).unwrap()), grid, "{json}");
        }

        let (entries, mut fp) = tree_fixture();
        let saved = Settings { folder_sorts: fp.saved_sorts.clone(), ..Default::default() };
        assert_eq!(parse_folder_sorts(&saved.folder_sorts), *fp.overrides);
        let mut junk = Settings::default();
        junk.folder_sorts.insert("gone".into(), FolderSort { sort: Some("title".into()), dir: Some("asc".into()) });
        junk.folder_sorts.insert("odd".into(), FolderSort { sort: Some("by-magic".into()), dir: Some("asc".into()) });
        junk.folder_sorts.insert("sideways".into(), FolderSort { sort: Some("created".into()), dir: Some("up".into()) });
        let parsed = parse_folder_sorts(&junk.folder_sorts);
        assert_eq!((parsed.get("odd"), parsed.get("sideways")), (None, Some(&SortSpec { field: PageSort::Created, dir: SortDir::Desc })));
        fp.saved_sorts = junk.folder_sorts.clone();
        fp.overrides = std::rc::Rc::new(parsed);
        fp.set_override("sideways", Some(SortSpec { field: PageSort::Title, dir: SortDir::Asc }));
        fp.set_override("gone", None);
        assert_eq!((fp.saved_sorts.get("odd"), fp.saved_sorts.get("sideways").and_then(|s| s.sort.as_deref()), fp.saved_sorts.contains_key("gone")),
            (junk.folder_sorts.get("odd"), Some("title"), false));
        fp.set_override("stale-folder", Some(SortSpec { field: PageSort::Modified, dir: SortDir::Asc }));
        for parent in [None, Some("a"), Some("b"), Some("c"), Some("d")] {
            assert_ne!(fp.effective_order(parent, &entries).field, PageSort::Modified);
        }
    }

    #[test]
    fn sort_entries_fields_kinds_ties_top_rows_and_visit_hold() {
        use crate::store::DocKind;
        let visited = Order { field: PageSort::Visited, dir: SortDir::Desc, folders_first: false };
        let mut v = vec![page("a", "A", 0, 0, 1, false), page("b", "B", 0, 0, 2, false), page("c", "C", 0, 0, 3, false)];
        for (e, t) in v.iter_mut().zip([30, 20, 10]) { e.meta.opened = t; }
        let mut other = page("x", "X", 0, 0, 1, false);
        other.meta.parent = Some("q".into());
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["a", "b", "c"]);
        let g = held_generation();
        hold(&v[2]);
        hold(&other);
        assert!(held_generation() > g);
        v[2].meta.opened = 99;
        hold(&v[2]);
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["a", "b", "c"]);
        release_visits(Some("q"));
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["a", "b", "c"]);
        release_visits(Some("p"));
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["c", "a", "b"]);
        release_visits(None);

        let mut v = vec![page("a", "Banana", 20, 200, 3, false), page("b", "Apple", 10, 100, 2, false), page("c", "Cherry", 30, 300, 1, false)];
        for (ord, want) in [
            (Order { field: PageSort::Modified, dir: SortDir::Desc, folders_first: false }, ["c", "a", "b"]),
            (Order { field: PageSort::Modified, dir: SortDir::Asc, folders_first: false }, ["b", "a", "c"]),
            (Order { field: PageSort::Created, dir: SortDir::Desc, folders_first: false }, ["c", "a", "b"]),
            (Order { field: PageSort::Title, dir: SortDir::Asc, folders_first: false }, ["b", "a", "c"]),
            (Order { field: PageSort::Title, dir: SortDir::Desc, folders_first: false }, ["c", "a", "b"]),
            (Order { field: PageSort::Manual, dir: SortDir::Desc, folders_first: false }, ["c", "b", "a"]),
        ] { sort_entries(&mut v, ord); assert_eq!(ids(&v), want, "{ord:?}"); }
        let mut nat = vec![page("a", "第10章", 1, 1, 1, false), page("b", "第2章", 1, 1, 2, false), page("c", "banana", 1, 1, 3, false), page("d", "Apple", 1, 1, 4, false)];
        sort_entries(&mut nat, Order { field: PageSort::Title, dir: SortDir::Asc, folders_first: false });
        assert_eq!(ids(&nat), ["d", "c", "b", "a"]);
        sort_entries(&mut nat, Order { field: PageSort::Title, dir: SortDir::Desc, folders_first: false });
        assert_eq!(ids(&nat), ["a", "b", "c", "d"]);

        let mut folder = page("folder", "Same", 0, 0, 1, true);
        let doc = page("doc", "Same", 0, 0, 2, false);
        let mut md = page("md", "Same", 0, 0, 3, false);
        let mut board = page("board", "Same", 0, 0, 4, false);
        let mut table = page("table", "Same", 0, 0, 5, false);
        (md.meta.markdown, board.meta.kind, table.meta.kind, folder.meta.markdown) = (true, DocKind::Board, DocKind::Table, true);
        let mut kv = vec![table, board.clone(), md, doc, folder];
        sort_entries(&mut kv, Order { field: PageSort::Kind, dir: SortDir::Asc, folders_first: false });
        assert_eq!(ids(&kv), ["folder", "doc", "md", "board", "table"]);
        sort_entries(&mut kv, Order { field: PageSort::Kind, dir: SortDir::Desc, folders_first: false });
        assert_eq!(ids(&kv), ["table", "board", "md", "doc", "folder"]);
        board.title = "图10".into();
        let mut bk = vec![board, page("board2", "图2", 0, 0, 0, false)];
        sort_entries(&mut bk, Order { field: PageSort::Kind, dir: SortDir::Asc, folders_first: false });
        assert_eq!(ids(&bk), ["board2", "board"]);

        let mut tie = vec![page("a", "A", 10, 10, 2, false), page("b", "B", 10, 10, 1, false)];
        sort_entries(&mut tie, Order { field: PageSort::Modified, dir: SortDir::Desc, folders_first: false });
        assert_eq!(ids(&tie), ["a", "b"]);
        sort_entries(&mut tie, Order { field: PageSort::Modified, dir: SortDir::Asc, folders_first: false });
        assert_eq!(ids(&tie), ["b", "a"]);

        let mut ff = vec![page("d", "Doc", 30, 30, 2, false), page("f", "Folder", 20, 20, 3, true)];
        sort_entries(&mut ff, Order { field: PageSort::Modified, dir: SortDir::Desc, folders_first: false });
        assert_eq!(ids(&ff), ["d", "f"]);
        sort_entries(&mut ff, Order { field: PageSort::Modified, dir: SortDir::Desc, folders_first: true });
        assert_eq!(ids(&ff), ["f", "d"]);
        sort_entries(&mut ff, Order { field: PageSort::Manual, dir: SortDir::Desc, folders_first: true });
        assert_eq!(ids(&ff), ["d", "f"]);

        let row = |key: &str, title: &str, at: u64, modified: u64| {
            let mut e = page(&crate::shared_store::top_row(key), title, modified, 0, 0, true);
            (e.meta.parent, e.meta.top_order) = (None, Some(at));
            e
        };
        let mut tr = vec![row("b", "Alpha", 2, 0), row("a", "Zulu", 1, 0), page("x", "Middle", 5, 5, 0, false)];
        sort_entries(&mut tr, Order { field: PageSort::Manual, dir: SortDir::Asc, folders_first: false });
        assert_eq!(ids(&tr), ["x", "top:a", "top:b"]);
        sort_entries(&mut tr, Order { field: PageSort::Title, dir: SortDir::Asc, folders_first: false });
        assert_eq!(ids(&tr), ["top:b", "x", "top:a"]);
        for (id, t) in [("top:b", 30), ("top:a", 9)] { tr.iter_mut().find(|e| e.id == id).unwrap().meta.modified = t; }
        sort_entries(&mut tr, Order { field: PageSort::Modified, dir: SortDir::Desc, folders_first: false });
        assert_eq!(ids(&tr), ["top:b", "top:a", "x"]);
        sort_entries(&mut tr, Order { field: PageSort::Modified, dir: SortDir::Asc, folders_first: false });
        assert_eq!(ids(&tr), ["x", "top:a", "top:b"]);
    }

    fn child(id: &str, title: &str, parent: Option<&str>, folder: bool, modified: u64, created: u64, place: u64) -> Entry {
        let mut e = page(id, title, modified, created, place, folder);
        e.meta.parent = parent.map(str::to_string);
        e
    }

    fn tree_fixture() -> (Vec<Entry>, FolderPage) {
        let entries = vec![
            child("a", "A", None, true, 0, 50, 0),
            child("b", "B", Some("a"), true, 0, 50, 0),
            child("c", "C", Some("b"), true, 0, 50, 0),
            child("n1", "Banana", Some("a"), false, 0, 10, 1),
            child("n2", "Apple", Some("a"), false, 0, 60, 2),
            child("n3", "Zulu", Some("b"), false, 0, 30, 1),
            child("n4", "Alpha", Some("c"), false, 0, 40, 1),
            child("d", "D", None, true, 0, 50, 0),
            child("n5", "Cherry", Some("d"), false, 0, 20, 1),
            child("n6", "Apricot", None, false, 0, 10, 1),
        ];
        let mut fp = FolderPage::default();
        fp.sort = PageSort::Title;
        fp.sort_dir = SortDir::Desc;
        fp.folders_first = false;
        fp.set_override("a", Some(SortSpec { field: PageSort::Created, dir: SortDir::Asc }));
        fp.set_override("b", Some(SortSpec { field: PageSort::Kind, dir: SortDir::Desc }));
        (entries, fp)
    }

    #[test]
    fn folder_sort_overrides_inherit_match_sidebar_and_preserve_manual_order() {
        let (entries, mut fp) = tree_fixture();
        let before: Vec<_> = entries.iter().map(|e| (e.meta.order, e.meta.top_order, e.meta.place())).collect();
        assert_eq!(fp.effective_order(None, &entries), Order { field: PageSort::Title, dir: SortDir::Desc, folders_first: false });
        assert_eq!(fp.effective_order(Some("a"), &entries), Order { field: PageSort::Created, dir: SortDir::Asc, folders_first: false });
        assert_eq!(fp.effective_order(Some("b"), &entries), Order { field: PageSort::Kind, dir: SortDir::Desc, folders_first: false });
        assert_eq!(fp.effective_order(Some("c"), &entries), Order { field: PageSort::Kind, dir: SortDir::Desc, folders_first: false });
        assert_eq!(fp.effective_order(Some("d"), &entries), Order { field: PageSort::Title, dir: SortDir::Desc, folders_first: false });
        assert_eq!((fp.sort_owner(Some("c"), &entries), fp.sort_owner(Some("a"), &entries), fp.sort_owner(Some("d"), &entries)), (Some("b"), Some("a"), None));

        let tree = crate::tree::Tree::with_overrides(&entries, Some(fp.order()), Some(&fp.overrides));
        for parent in [None, Some("a"), Some("b"), Some("c"), Some("d")] {
            let level = level_of(&entries, parent, fp.effective_order(parent, &entries));
            assert_eq!(ids(&level), tree.children(parent).iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), "{parent:?}");
        }
        assert_eq!(tree.children(Some("a")).iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["n1", "b", "n2"]);
        assert_eq!(entries.iter().map(|e| (e.meta.order, e.meta.top_order, e.meta.place())).collect::<Vec<_>>(), before);

        fp.folders_first = true;
        assert!(fp.effective_order(Some("a"), &entries).folders_first);
        fp.set_override("a", None);
        assert_eq!((fp.effective_order(Some("a"), &entries).field, fp.effective_order(Some("b"), &entries).field), (PageSort::Title, PageSort::Kind));
        let cyc = vec![child("x", "X", Some("y"), true, 0, 0, 0), child("y", "Y", Some("x"), true, 0, 0, 0)];
        assert_eq!(fp.effective_order(Some("x"), &cyc).field, PageSort::Title);
        fp.sort = PageSort::Manual;
        for parent in [None, Some("a"), Some("b"), Some("c")] { assert_eq!(fp.effective_order(parent, &entries).field, PageSort::Manual); }
    }

    #[test]
    fn empty_tables_time_is_zero_and_deferred_queue_starts_empty() {
        assert_eq!(super::tables_time(&[]), 0);
        let fp = FolderPage::default();
        assert!(!fp.thumb_deferred.get());
        assert!(fp.thumb_queue.borrow().is_empty());
        assert!(fp.thumb_failed.borrow().is_empty());
        assert!(fp.thumb_task.is_none());
    }
}

#[cfg(test)]
mod thumb_color_tests {
    use super::{thumb_runs, thumb_spec};
    use crate::model::{Block, BlockKind, ColorName, Marks, RichText};
    use gpui::{Hsla, TextRun};

    const HUES: [&str; 7] = ["gray", "red", "orange", "yellow", "green", "blue", "purple"];

    fn sample() -> RichText {
        let mut t = RichText::default();
        let mut add = |m: Marks| t.push("Ab", m);
        add(Marks::default());
        for h in HUES {
            add(Marks { text_color: Some(ColorName(h.into())), ..Default::default() });
            for bg in [format!("light-{h}"), h.to_string()] {
                add(Marks { bg_color: Some(ColorName(bg.clone())), ..Default::default() });
                add(Marks { text_color: Some(ColorName(h.into())), bg_color: Some(ColorName(bg)), ..Default::default() });
            }
        }
        add(Marks { link: Some("https://ohmynotes.example".into()), ..Default::default() });
        for m in [Marks { bold: true, ..Default::default() }, Marks { italic: true, ..Default::default() }, Marks { code: true, ..Default::default() }, Marks { strike: true, ..Default::default() }] { add(m); }
        t
    }

    fn per_byte(runs: &[TextRun]) -> Vec<(Hsla, Option<Hsla>)> {
        runs.iter().flat_map(|r| std::iter::repeat_n((r.color, r.background_color), r.len)).collect()
    }

    #[test]
    fn cards_colour_text_as_the_editor() {
        let text = sample();
        for (id, css) in crate::themes::BUNDLED {
            let st: &'static _ = Box::leak(Box::new(crate::themes::parse(css, &[]).unwrap().0));
            for dark in [false, true] { crate::themes::with_style(st, || crate::theme::with_dark(dark, || {
                for kind in [BlockKind::Text, BlockKind::Heading { level: 2, seq_auto: false }, BlockKind::Todo { done: true }] {
                    for quote in [false, true] {
                        let block = Block::new(kind.clone(), text.clone());
                        let spec = thumb_spec(&block, None, quote);
                        let card = per_byte(&thumb_runs(&block, &spec));
                        let page = per_byte(&crate::editor::text::build_runs(&text, &spec, None, None));
                        assert_eq!(card.len(), page.len());
                        for (i, (c, p)) in card.iter().zip(&page).enumerate() {
                            let code = text.spans().any(|(r, m)| m.code && r.contains(&i));
                            assert_eq!(c.0, p.0, "{id} dark={dark} {kind:?} quote={quote}: ink at byte {i}");
                            if !code { assert_eq!(c.1, p.1, "{id} dark={dark} {kind:?} quote={quote}: highlight at byte {i}"); }
                        }
                    }
                }
                let plain = thumb_spec(&Block::new(BlockKind::Text, text.clone()), None, false);
                assert_eq!(plain.color, crate::editor_theme::Theme::text(), "{id} dark={dark}");
                for h in HUES {
                    let m = Marks { text_color: Some(ColorName(h.into())), ..Default::default() };
                    assert_eq!(crate::editor::text::run_colors(&plain, &m).0, crate::editor_theme::text_color(h).unwrap(), "{id} dark={dark} {h}");
                    if let Some(own) = st.palette("color", h) { assert_eq!(crate::editor_theme::text_color(h), Some(own), "{id} {h}"); }
                }
            })); }
        }
    }
}
