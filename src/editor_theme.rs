pub use crate::palette::{BG_COLORS, CALLOUT_BG_COLORS, CELL_BG_COLORS, FONT_COLORS, HUES, bg_canon};
pub use crate::theme::{BlockMetrics, DOC_UI_FONT, MONO_FONT, c, ca, craft, rgbaf, ta, ui_family};
pub use crate::themes::doc_len;
pub fn style() -> &'static crate::themes::Style { crate::themes::active() }
pub fn body_size() -> f32 { doc_len(style().num("page.size")) }
pub fn body_line() -> f32 { crate::themes::body_line_for(body_size(), doc_len(style().num("page.line"))) }
pub fn block_gap() -> f32 { crate::themes::block_gap_for(style().num("p.gap"), body_size()) }
fn h(level: u8) -> u8 { level.clamp(1, 9) }
pub fn heading_metrics(level: u8) -> BlockMetrics {
    let (s, l) = (style(), h(level));
    BlockMetrics { size: doc_len(s.num(&format!("h{l}.size"))), line_height: doc_len(s.num(&format!("h{l}.line"))), mt: s.num(&format!("h{l}.mt")), mb: s.num(&format!("h{l}.mb")) }
}
pub fn heading_weight(level: u8) -> gpui::FontWeight { gpui::FontWeight(style().num(&format!("h{}.weight", h(level)))) }
pub fn heading_font(level: u8) -> &'static str { crate::themes::doc_font(&format!("h{}.font", h(level))) }
pub fn heading_color(level: u8) -> Option<gpui::Hsla> { style().color(&format!("h{}.color", h(level))) }
pub fn title() -> BlockMetrics {
    let s = style();
    let (mut size, mut line) = (s.num("title.size"), s.num("title.line"));
    if crate::settings::title_mode() == 1 { (size, line) = (size.min(s.num("h1.size")), line.min(s.num("h1.line"))); }
    BlockMetrics { size: doc_len(size), line_height: doc_len(line), mt: 0., mb: 0. }
}
pub fn body_font() -> &'static str { crate::themes::doc_font("page.font") }
pub fn title_font() -> &'static str { crate::themes::doc_font("title.font") }
macro_rules! token_feishu {
    ($n:ident, same) => { crate::theme::Theme::$n };
    ($n:ident, css) => { crate::feishu_theme::Theme::$n };
    ($n:ident, css_same) => { crate::theme::Theme::$n };
    ($n:ident,) => { crate::feishu_theme::Theme::$n };
}
macro_rules! token_fn {
    ($n:ident, css) => {};
    ($n:ident, css_same) => {};
    ($n:ident $(, $tag:ident)?) => {
        pub fn $n() -> gpui::Hsla { crate::themes::color(Tok::$n as usize).unwrap_or_else(|| base_color(Tok::$n as usize, crate::settings::feishu())) }
    };
}
macro_rules! tokens {
    ($($n:ident $($tag:ident)?),* $(,)?) => {
        #[allow(non_camel_case_types, dead_code)]
        #[derive(Clone, Copy)]
        enum Tok { $($n),* }
        pub const TOKENS: &[&str] = &[$(stringify!($n)),*];
        pub fn base_color(i: usize, feishu: bool) -> gpui::Hsla {
            const ALL: &[(fn() -> gpui::Hsla, fn() -> gpui::Hsla)] = &[$((token_feishu!($n, $($tag)?), crate::theme::Theme::$n)),*];
            if feishu { (ALL[i].0)() } else { (ALL[i].1)() }
        }
        pub struct Theme;
        impl Theme {
            $(token_fn!($n $(, $tag)?);)*
        }
    };
}
tokens!(
    text, text_caption, text_placeholder, block_placeholder, text_disabled, text_code,
    link, link_hover, primary, primary_500, primary_fill_1 css, bg_body same,
    bg_overlay, line_divider, line_border, fill_hover, fill_hover_strong, fill_pressed,
    fill_turninto_active, selection, block_hover, block_selected, handle_active, size_cell,
    size_cell_border, size_cell_active, size_cell_disabled, swatch_border, block_bg_area, todo_done,
    shadow, code_hover_ring, quote_bar, caret, pinned css,
    table_header, table_line, table_bar_hover, table_bar_selected, danger_bar, danger_cell,
    danger, window css_same, sidebar_text css_same, sidebar_hover css_same, sidebar_selected css_same, sidebar_section css_same,
    button_border same, code_chip same, code_chip_border same, code_bg same, code_gutter same, code_gutter_line same,
    code_border same, code_line_number same, caption same, menu_highlight css_same, popover_bg css_same, separator_dots same,
    todo_box same, code_text same, spelling, grammar, comment_bg same, comment_bg_active same, comment_line same,
);
fn hue(name: &str) -> &str { name.strip_prefix("light-").or_else(|| name.strip_prefix("medium-")).unwrap_or(name) }
pub fn text_color(name: &str) -> Option<gpui::Hsla> { style().palette("color", name).or_else(|| if crate::settings::feishu() { crate::feishu_theme::text_color(name) } else { crate::theme::text_color(name) }) }
pub fn bg_color(name: &str) -> Option<gpui::Hsla> { style().palette("highlight", name).or_else(|| if crate::settings::feishu() { crate::feishu_theme::bg_color(name) } else { crate::theme::bg_color(name) }) }
pub fn block_bg(name: &str) -> Option<gpui::Hsla> { style().palette("background", name).or_else(|| if crate::settings::feishu() { crate::feishu_theme::block_bg(name) } else { crate::theme::block_bg(name) }) }
pub fn bg_swatch(name: &str) -> Option<gpui::Hsla> { crate::palette::bg_swatch(name).map(|c| ta(c.r, c.g, c.b, c.a)) }
pub fn callout_bg(name: &str) -> Option<gpui::Hsla> { style().palette("callout", name).or_else(|| if crate::settings::feishu() { crate::feishu_theme::callout_bg(name) } else { crate::theme::callout_bg(name) }) }
pub fn callout_border(name: &str) -> Option<gpui::Hsla> { style().palette("border", hue(name)).or_else(|| if crate::settings::feishu() { crate::feishu_theme::callout_border(name) } else { crate::theme::callout_border(name) }) }
pub fn callout_border_swatch(name: &str) -> Option<gpui::Hsla> { if crate::settings::feishu() { crate::feishu_theme::callout_border_swatch(name) } else { crate::theme::callout_border_swatch(name) } }

pub fn mono_font() -> &'static str { crate::themes::doc_font("pre.font") }

impl Theme {
    pub fn icon() -> gpui::Hsla { if crate::theme::dark() { Self::text_code() } else { crate::theme::Theme::icon() } }
}
