use crate::theme::{BlockMetrics, c, ca, craft, rgbaf, ta};
use gpui::Hsla;

pub mod ud {
    pub const N50: u32 = 0xf5f6f7;
    pub const N100: u32 = 0xf2f3f5;
    pub const N200: u32 = 0xeff0f1;
    pub const N300: u32 = 0xdee0e3;
    pub const N400: u32 = 0xbbbfc4;
    pub const N500: u32 = 0x8f959e;
    pub const N600: u32 = 0x646a73;
    pub const N800: u32 = 0x2b2f36;
    pub const N900: u32 = 0x1f2329;
    pub const B50: u32 = 0xf0f4ff;
    pub const B100: u32 = 0xe0e9ff;
    pub const B200: u32 = 0xc2d4ff;
    pub const B300: u32 = 0x94b4ff;
    pub const B500: u32 = 0x336df4;
    pub const B600: u32 = 0x1456f0;
    pub const R50: u32 = 0xfef0f0;
    pub const R350: u32 = 0xff7570;
    pub const R400: u32 = 0xf54a45;

    pub mod old {
        pub const B600: u32 = 0x245bdb;
        pub const G500: u32 = 0x34c724;
    }
}

pub struct Theme;

impl Theme {
    pub fn text() -> Hsla {
        let base = c(ud::N900);
        let cl = crate::theme::note_glass_clarity();
        if cl > 0. {
            let target = if crate::theme::dark() { rgbaf(245, 245, 247, 1.) } else { c(craft::N950) };
            return crate::theme::blend_hsla(base, target, cl);
        }
        base
    }
    pub fn text_caption() -> Hsla {
        let base = c(ud::N600);
        let cl = crate::theme::note_glass_clarity();
        if cl > 0. {
            let target = if crate::theme::dark() { rgbaf(214, 214, 220, 1.) } else { c(craft::N950) };
            return crate::theme::blend_hsla(base, target, if crate::theme::dark() { 0.68 } else { 0.78 } * cl);
        }
        base
    }
    pub fn text_placeholder() -> Hsla { c(ud::N500) }
    pub fn block_placeholder() -> Hsla { c(ud::N400) }
    pub fn text_disabled() -> Hsla { if crate::theme::dark() { crate::theme::Theme::text_disabled() } else { c(ud::N400) } }
    pub fn text_code() -> Hsla {
        let base = c(ud::N800);
        let cl = crate::theme::note_glass_clarity();
        if cl > 0. {
            let target = if crate::theme::dark() { rgbaf(240, 240, 244, 1.) } else { c(craft::N950) };
            return crate::theme::blend_hsla(base, target, 0.65 * cl);
        }
        base
    }
    pub fn link() -> Hsla { crate::theme::lift(c(ud::B500), 4.5) }
    pub fn link_hover() -> Hsla { crate::theme::lift(c(ud::old::B600), 4.5) }
    pub fn primary() -> Hsla { c(ud::B600) }
    pub fn primary_500() -> Hsla { c(ud::B500) }
    pub fn primary_fill_1() -> Hsla { c(ud::B50) }
    pub fn bg_overlay() -> Hsla { crate::theme::glass_surface_fill(c(ud::N50)) }
    pub fn line_divider() -> Hsla { ta(31, 35, 41, 0.15 + crate::theme::note_glass_clarity() * if crate::theme::dark() { 0.10 } else { 0.07 }) }
    pub fn line_border() -> Hsla { crate::theme::glass_border(c(ud::N300), 0.18, 0.15) }
    pub fn fill_hover() -> Hsla { ta(31, 35, 41, 0.08) }
    pub fn fill_hover_strong() -> Hsla { ta(31, 35, 41, 0.10) }
    pub fn fill_pressed() -> Hsla { ta(31, 35, 41, 0.12) }
    pub fn fill_turninto_active() -> Hsla { c(ud::B100) }
    pub fn selection() -> Hsla { ta(20, 86, 240, 0.18) }
    pub fn block_hover() -> Hsla { ta(20, 86, 240, 0.10) }
    pub fn block_selected() -> Hsla { ta(20, 86, 240, 0.18) }
    pub fn handle_active() -> Hsla { c(ud::N200) }
    pub fn size_cell() -> Hsla { c(ud::N100) }
    pub fn size_cell_border() -> Hsla { c(ud::N200) }
    pub fn size_cell_active() -> Hsla { c(ud::B300) }
    pub fn size_cell_disabled() -> Hsla { c(ud::B100) }
    pub fn swatch_border() -> Hsla { ta(31, 35, 41, 0.08) }
    pub fn block_bg_area() -> Hsla { ta(100, 106, 115, 0.05) }
    pub fn todo_done() -> Hsla {
        let base = ta(100, 106, 115, 0.7);
        let cl = crate::theme::note_glass_clarity();
        if cl > 0. {
            let target = if crate::theme::dark() { rgbaf(198, 200, 206, 0.85) } else { rgbaf(31, 35, 41, 0.82) };
            return crate::theme::blend_hsla(base, target, 0.78 * cl);
        }
        base
    }
    pub fn shadow() -> Hsla { ta(31, 35, 41, 0.10) }
    pub fn code_hover_ring() -> Hsla { c(ud::B200) }
    pub fn quote_bar() -> Hsla {
        let base = c(ud::N400);
        let cl = crate::theme::note_glass_clarity();
        if cl > 0. {
            let target = if crate::theme::dark() { rgbaf(178, 184, 194, 0.85) } else { rgbaf(31, 35, 41, 0.55) };
            return crate::theme::blend_hsla(base, target, 0.85 * cl);
        }
        base
    }
    pub fn caret() -> Hsla { c(ud::N900) }
    pub fn pinned() -> Hsla { c(0x10a893) }
    pub fn table_header() -> Hsla { crate::theme::glass_surface_fill(c(ud::N100)) }
    pub fn table_line() -> Hsla { ca(craft::N1000, 0.09 + crate::theme::note_glass_clarity() * if crate::theme::dark() { 0.09 } else { 0.07 }) }
    pub fn table_bar_hover() -> Hsla { c(ud::N300) }
    pub fn table_bar_selected() -> Hsla { c(0xc5d3fb) }
    pub fn danger_bar() -> Hsla { c(ud::R350) }
    pub fn danger_cell() -> Hsla { c(ud::R50) }
    pub fn danger() -> Hsla { c(ud::R400) }
    pub fn spelling() -> Hsla { c(ud::R400) }
    pub fn grammar() -> Hsla { c(ud::old::G500) }
}

fn hsla(c: crate::palette::Rgba) -> Hsla {
    ta(c.r, c.g, c.b, c.a)
}

pub fn text_color(name: &str) -> Option<Hsla> {
    crate::palette::text_color(name).map(|c| crate::theme::lift(hsla(c), 4.5))
}

pub fn bg_color(name: &str) -> Option<Hsla> {
    let c = crate::palette::bg_color(name)?;
    if crate::theme::dark() {
        let (hue, strong) = match name {
            "light-gray" => ("gray-faint", false),
            "medium-gray" => ("gray", false),
            n => n.strip_prefix("light-").map(|h| (h, false)).unwrap_or((n.strip_prefix("medium-").unwrap_or(n), true)),
        };
        return crate::theme::dark_mark(hue, strong);
    }
    Some(rgbaf(c.r, c.g, c.b, c.a))
}

pub fn block_bg(name: &str) -> Option<Hsla> {
    crate::palette::block_bg(name).map(hsla)
}

pub fn callout_bg(name: &str) -> Option<Hsla> {
    crate::palette::callout_bg(name).map(hsla)
}

pub fn callout_border(name: &str) -> Option<Hsla> {
    crate::palette::callout_border(name).map(hsla)
}

pub fn callout_border_swatch(name: &str) -> Option<Hsla> {
    crate::palette::callout_border_swatch(name).map(hsla)
}

pub fn heading_metrics(level: u8) -> BlockMetrics {
    let (size, lh, mt, mb) = match level {
        1 => (26.0, 36.4, 26.0, 10.0),
        2 => (22.0, 30.8, 22.0, 8.0),
        3 => (20.0, 28.0, 20.0, 8.0),
        4 => (18.0, 25.2, 18.0, 8.0),
        5 => (16.0, 26.0, 18.0, 8.0),
        _ => (16.0, 26.0, 16.0, 8.0),
    };
    BlockMetrics { size, line_height: lh, mt, mb }
}
