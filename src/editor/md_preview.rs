use crate::design::text::tabular_nums;
use crate::editor_theme::{self as theme, Theme};
use crate::editor_ui::icon;
use crate::model::{Align, Block, BlockKind, RichText};
use gpui::{prelude::FluentBuilder, *};
use rustc_hash::{FxHashMap, FxHasher};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

const CACHE_MAX: usize = 64;
const MAX_DEPTH: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CacheKey {
    fx: u64,
    sip: u64,
    len: usize,
}

struct CacheEntry {
    source: Arc<str>,
    blocks: Arc<Vec<Block>>,
}

thread_local! {
    static MD_CACHE: RefCell<FxHashMap<CacheKey, CacheEntry>> = RefCell::new(FxHashMap::default());
}

fn cache_key(source: &str) -> CacheKey {
    let mut fx = FxHasher::default();
    let mut sip = DefaultHasher::new();
    source.hash(&mut fx);
    source.hash(&mut sip);
    CacheKey { fx: fx.finish(), sip: sip.finish(), len: source.len() }
}

pub(super) fn parsed_blocks(source: &str) -> Arc<Vec<Block>> {
    let key = cache_key(source);
    MD_CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some(hit) = map.get(&key) && hit.source.as_ref() == source {
            return hit.blocks.clone();
        }
        let blocks = Arc::new(fdl_core::paste::markdown_to_blocks(source, fdl_core::paste::Off::default()));
        if map.len() >= CACHE_MAX {
            map.clear();
        }
        map.insert(key, CacheEntry { source: Arc::from(source), blocks: blocks.clone() });
        blocks
    })
}

fn inline_font(base_family: &str, weight: FontWeight, italic: bool, code: bool) -> Font {
    Font {
        family: SharedString::from(if code { theme::mono_font() } else { base_family }.to_string()),
        weight: if code { FontWeight::NORMAL } else { weight },
        style: if italic && !code { FontStyle::Italic } else { FontStyle::Normal },
        ..Default::default()
    }
}

fn styled_rich_text(
    rt: &RichText,
    family: &str,
    base_weight: FontWeight,
    base_color: Hsla,
    strike_all: bool,
) -> StyledText {
    let mut text = String::with_capacity(rt.text.len());
    let mut runs: Vec<TextRun> = Vec::with_capacity(rt.runs.len());
    for (range, m) in rt.spans() {
        let seg = &rt.text[range];
        if seg.is_empty() {
            continue;
        }
        if let Some(inl) = m.inline.as_ref() {
            let replacement = if let Some(eq) = inl.equation() {
                format!(" {eq} ")
            } else if let Some(f) = inl.file() {
                f.name.clone()
            } else {
                continue;
            };
            if replacement.is_empty() {
                continue;
            }
            let len = replacement.len();
            text.push_str(&replacement);
            runs.push(TextRun {
                len,
                font: inline_font(family, FontWeight::NORMAL, true, true),
                color: base_color,
                background_color: Some(Theme::code_chip()),
                underline: None,
                strikethrough: None,
            });
            continue;
        }
        let color = if m.link.is_some() {
            Theme::link()
        } else if m.code {
            Theme::text_code()
        } else {
            base_color
        };
        let weight = if m.bold { FontWeight::BOLD } else { base_weight };
        let font = inline_font(family, weight, m.italic, m.code);
        let underline = (m.underline || m.link.is_some()).then_some(UnderlineStyle {
            thickness: px(1.),
            color: Some(color),
            wavy: false,
        });
        let strikethrough = (strike_all || m.strike).then_some(StrikethroughStyle {
            thickness: px(1.),
            color: Some(color),
        });
        let background_color = m.code.then(Theme::code_chip);
        text.push_str(seg);
        runs.push(TextRun { len: seg.len(), font, color, background_color, underline, strikethrough });
    }
    if text.is_empty() {
        StyledText::new(" ")
    } else {
        StyledText::new(text).with_runs(runs)
    }
}

fn align_div(d: Div, align: Align) -> Div {
    match align {
        Align::Center => d.text_center(),
        Align::Right => d.text_right(),
        Align::Left | Align::Justify => d,
    }
}

fn render_nested_code(lang: &str, source: &str) -> AnyElement {
    let mono = theme::mono_font();
    let size = (theme::body_size() - 2.).clamp(11., 14.);
    let line_h = (size * 1.5).round();
    let spans = crate::highlight::styled_spans(lang, source);
    let mut body = div().flex().flex_col().font_family(mono).text_size(px(size)).line_height(px(line_h));
    let mut off = 0usize;
    for line in source.split('\n') {
        let end = off + line.len();
        let mut cuts = vec![off, end];
        for (r, _, _) in &spans {
            if r.start > off && r.start < end {
                cuts.push(r.start);
            }
            if r.end > off && r.end < end {
                cuts.push(r.end);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let runs: Vec<TextRun> = cuts
            .windows(2)
            .filter(|w| w[0] < w[1])
            .map(|w| {
                let i = spans.partition_point(|(r, _, _)| r.end <= w[0]);
                let hit = spans.get(i).filter(|(r, _, _)| r.start <= w[0] && w[1] <= r.end);
                let mut f = font(mono);
                let (col, strike) = match hit {
                    Some((_, c, st)) => {
                        if st.italic { f.style = FontStyle::Italic; }
                        if st.bold { f.weight = FontWeight::BOLD; }
                        (*c, st.strike)
                    }
                    None => (Theme::text_code(), false),
                };
                TextRun {
                    len: w[1] - w[0],
                    font: f,
                    color: col,
                    background_color: None,
                    underline: None,
                    strikethrough: strike.then_some(StrikethroughStyle { thickness: px(1.), color: Some(col) }),
                }
            })
            .collect();
        let row = if line.is_empty() { StyledText::new(" ") } else { StyledText::new(line.to_string()).with_runs(runs) };
        body = body.child(div().min_w_0().w_full().child(row));
        off = end + 1;
    }
    let show_lang = !lang.trim().is_empty() && !lang.eq_ignore_ascii_case(fdl_core::lang::PLAIN);
    div()
        .w_full()
        .rounded(px(4.))
        .border_1()
        .border_color(Theme::line_border())
        .bg(Theme::bg_body())
        .px(px(12.))
        .py(px(8.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .when(show_lang, |d| {
            d.child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .font_family(theme::DOC_UI_FONT)
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(Theme::text_caption())
                    .child(SharedString::from(lang.to_string())),
            )
        })
        .child(body)
        .into_any_element()
}

fn render_table(table: &crate::model::Table, depth: usize, size: f32, line_h: f32) -> AnyElement {
    let mut rows_el = div()
        .w_full()
        .rounded(px(4.))
        .border_1()
        .border_color(Theme::table_line())
        .overflow_hidden()
        .flex()
        .flex_col()
        .font_features(tabular_nums());
    for (r_ix, row) in table.rows.iter().enumerate() {
        let header = r_ix < table.header_rows;
        let mut row_el = div()
            .w_full()
            .flex()
            .when(r_ix > 0, |d| d.border_t_1().border_color(Theme::table_line()))
            .when(header, |d| d.bg(Theme::table_header()));
        for (c_ix, cell) in row.iter().enumerate() {
            if cell.is_covered() {
                continue;
            }
            let mut cell_el = div()
                .flex_1()
                .min_w_0()
                .px(px(8.))
                .py(px(6.))
                .when(c_ix > 0, |d| d.border_l_1().border_color(Theme::table_line()))
                .flex()
                .flex_col()
                .gap(px(4.));
            for cb in &cell.blocks {
                let weight = if header { FontWeight::SEMIBOLD } else { FontWeight::NORMAL };
                let st = styled_rich_text(&cb.text, theme::body_font(), weight, Theme::text(), false);
                cell_el = cell_el.child(align_div(
                    div().w_full().text_size(px(size - 1.)).line_height(px(line_h - 1.)).child(st),
                    cb.align,
                ));
            }
            if cell.blocks.is_empty() && depth < MAX_DEPTH {
                cell_el = cell_el.child(div().h(px(line_h - 1.)));
            }
            row_el = row_el.child(cell_el);
        }
        rows_el = rows_el.child(row_el);
    }
    rows_el.into_any_element()
}

fn render_list(blocks: &[Block], depth: usize, size: f32, line_h: f32, list_depth: usize) -> Div {
    let mut col = div().w_full().flex().flex_col().gap(px(if depth == 0 { 8. } else { 4. }));
    let mut ord = 0u32;
    for b in blocks {
        match &b.kind {
            BlockKind::Ordered { seq } => {
                ord = seq.unwrap_or(ord + 1);
            }
            _ => ord = 0,
        }
        col = col.child(render_block(b, depth, size, line_h, list_depth, ord));
    }
    col
}

fn render_block(b: &Block, depth: usize, size: f32, line_h: f32, list_depth: usize, ord: u32) -> AnyElement {
    let family = theme::body_font();
    match &b.kind {
        BlockKind::Heading { level, .. } => {
            let l = (*level).clamp(1, 6);
            let m = theme::heading_metrics(l);
            let scale = (size / theme::body_size().max(1.)).clamp(0.85, 1.0);
            let h_size = (m.size * scale).max(size);
            let h_line = (m.line_height * scale).max(line_h);
            let weight = theme::heading_weight(l);
            let col = theme::heading_color(l).unwrap_or_else(Theme::text);
            let st = styled_rich_text(&b.text, theme::heading_font(l), weight, col, false);
            align_div(
                div()
                    .w_full()
                    .pt(px(if l <= 2 { 4. } else { 2. }))
                    .when(l == 1, |d| d.pb(px(4.)).border_b_1().border_color(Theme::line_divider()))
                    .text_size(px(h_size))
                    .line_height(px(h_line))
                    .child(st),
                b.align,
            )
            .into_any_element()
        }
        BlockKind::Text => {
            let st = styled_rich_text(&b.text, family, FontWeight::NORMAL, Theme::text(), false);
            align_div(div().w_full().text_size(px(size)).line_height(px(line_h)).child(st), b.align).into_any_element()
        }
        BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
            let done = matches!(b.kind, BlockKind::Todo { done: true });
            let color = if done { Theme::todo_done() } else { Theme::text() };
            let marker: AnyElement = match &b.kind {
                BlockKind::Bullet => {
                    let glyph = ["•", "◦", "▪"][list_depth % 3];
                    div()
                        .w(px(18.))
                        .h(px(line_h))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(size))
                        .text_color(Theme::text_caption())
                        .child(glyph)
                        .into_any_element()
                }
                BlockKind::Ordered { .. } => div()
                    .min_w(px(20.))
                    .h(px(line_h))
                    .pr(px(4.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .font_features(tabular_nums())
                    .text_size(px(size - 0.5))
                    .text_color(Theme::text_caption())
                    .child(format!("{ord}."))
                    .into_any_element(),
                BlockKind::Todo { done } => div()
                    .w(px(20.))
                    .h(px(line_h))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(14.))
                            .rounded(px(4.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(*done, |d| d.bg(Theme::primary_500()).child(icon("check", 10., white())))
                            .when(!*done, |d| d.border_1().border_color(Theme::line_border())),
                    )
                    .into_any_element(),
                _ => div().into_any_element(),
            };
            let st = styled_rich_text(&b.text, family, FontWeight::NORMAL, color, done);
            let mut item = div().w_full().flex().flex_col().gap(px(4.)).child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(4.))
                    .child(marker)
                    .child(div().flex_1().min_w_0().text_size(px(size)).line_height(px(line_h)).child(st)),
            );
            if !b.children.is_empty() && depth < MAX_DEPTH {
                item = item.child(div().pl(px(20.)).child(render_list(&b.children, depth + 1, size, line_h, list_depth + 1)));
            }
            item.into_any_element()
        }
        BlockKind::Quote => {
            let mut body = div()
                .w_full()
                .border_l(px(3.))
                .border_color(Theme::quote_bar())
                .pl(px(12.))
                .py(px(2.))
                .text_color(Theme::text_caption());
            if !b.children.is_empty() && depth < MAX_DEPTH {
                body = body.child(render_list(&b.children, depth + 1, size, line_h, list_depth));
            } else {
                let st = styled_rich_text(&b.text, family, FontWeight::NORMAL, Theme::text_caption(), false);
                body = body.child(div().w_full().text_size(px(size)).line_height(px(line_h)).child(st));
            }
            body.into_any_element()
        }
        BlockKind::Divider => div().w_full().py(px(4.)).child(div().w_full().h(px(1.)).bg(Theme::line_divider())).into_any_element(),
        BlockKind::Code { lang, .. } => render_nested_code(lang, &b.text.text),
        BlockKind::Table(table) => render_table(table, depth, size, line_h),
        BlockKind::Image { src, caption, .. } => {
            let label = caption.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(src.as_str());
            div()
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(Theme::line_border())
                .bg(Theme::bg_body())
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(size - 1.))
                .line_height(px(line_h - 2.))
                .text_color(Theme::text_caption())
                .child(icon("image", 14., Theme::text_caption()))
                .child(SharedString::from(label.to_string()))
                .into_any_element()
        }
        _ => {
            if !b.children.is_empty() && depth < MAX_DEPTH {
                render_list(&b.children, depth + 1, size, line_h, list_depth).into_any_element()
            } else {
                let st = styled_rich_text(&b.text, family, FontWeight::NORMAL, Theme::text(), false);
                div().w_full().text_size(px(size)).line_height(px(line_h)).child(st).into_any_element()
            }
        }
    }
}

pub(super) fn render_preview(source: &str) -> Div {
    let blocks = parsed_blocks(source);
    let size = (theme::body_size() - 1.).clamp(12., 16.);
    let line_h = (size * 1.55).round();
    div()
        .w_full()
        .font_family(theme::body_font())
        .text_color(Theme::text())
        .child(render_list(&blocks, 0, size, line_h, 0))
}

#[cfg(test)]
mod tests {
    use super::parsed_blocks;
    use crate::model::BlockKind;
    use std::sync::Arc;

    #[test]
    fn parsed_blocks_caches_and_parses_gfm_structures() {
        let src = "# Title\n\nParagraph with **bold**, *italic*, ~~strike~~, `code`, and [link](https://example.com).\n\n- [x] Done\n- [ ] Todo\n\n1. First\n2. Second\n\n> Quoted\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n";
        let a = parsed_blocks(src);
        let b = parsed_blocks(src);
        assert!(Arc::ptr_eq(&a, &b), "identical markdown source should hit cache");
        assert!(a.iter().any(|x| matches!(x.kind, BlockKind::Heading { level: 1, .. })));
        assert!(a.iter().any(|x| matches!(x.kind, BlockKind::Todo { done: true })));
        assert!(a.iter().any(|x| matches!(x.kind, BlockKind::Todo { done: false })));
        assert!(a.iter().any(|x| matches!(x.kind, BlockKind::Ordered { .. })));
        assert!(a.iter().any(|x| matches!(x.kind, BlockKind::Quote)));
        assert!(a.iter().any(|x| matches!(x.kind, BlockKind::Table(_))));
        assert!(a.iter().any(|x| matches!(&x.kind, BlockKind::Code { lang, .. } if lang == "Rust")));

        let c = parsed_blocks("# Different");
        assert!(!Arc::ptr_eq(&a, &c));
    }
}
