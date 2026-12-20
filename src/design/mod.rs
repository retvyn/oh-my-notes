mod base;
pub mod badge;
pub mod button;
pub mod calendar;
pub mod card;
pub mod control;
pub mod dialog;
pub mod field;
pub mod focus;
pub mod menu;
pub mod morph;
pub mod motion;
pub mod scroll;
pub mod status;
pub mod toast;
pub mod toolbar;

pub use base::icon;
pub use badge::{Badge, Kbd, KbdGroup};
pub use button::{Button, ButtonSize, ButtonVariant};
pub use calendar::Calendar;
pub use card::{Card, Item, Separator};
pub use toast::{Toast, ToastTone};
pub use control::{Checkbox, Radio, Segment, Segmented, Slider, Swatch, Switch};
pub use dialog::{Dialog, DialogFocus, scrim, set_keyboard};
pub use field::{Field, FieldSize, Label, Textarea};
pub use morph::IconMorph;
pub use scroll::ScrollBar;
pub use status::{Avatar, Notice, Progress, Spinner, StatusDot};
pub use menu::{Align, MenuItem, MenuLabel, MenuSeparator, Popover, beside, menu_has_focus, beside_in, hang, room, sub_hover, sub_move, submenu_area};
pub use toolbar::{ButtonGroup, ButtonGroupSeparator, Toggle, ToggleGroup, ToggleSize, Toolbar};

pub const CONTROL_CURSOR: gpui::CursorStyle = gpui::CursorStyle::PointingHand;
pub trait Pointer: gpui::Styled + Sized {
    fn cursor_control(self) -> Self { self.cursor(CONTROL_CURSOR) }
}
impl<T: gpui::Styled> Pointer for T {}

use crate::theme::{dark, rgbaf};
use gpui::{BoxShadow, Bounds, Corners, Hsla, Pixels, Window, point, px, rgb};

pub mod neutral {
    pub const N0: u32 = 0xffffff;
    pub const N50: u32 = 0xfafafa;
    pub const N100: u32 = 0xf5f5f5;
    pub const N200: u32 = 0xe5e5e5;
    pub const N300: u32 = 0xd4d4d4;
    pub const N400: u32 = 0xa1a1a1;
    pub const N500: u32 = 0x737373;
    pub const N700: u32 = 0x404040;
    pub const N750: u32 = 0x2c2c2e;
    pub const N800: u32 = 0x262626;
    pub const N900: u32 = 0x171717;
    pub const N950: u32 = 0x0a0a0a;
}

fn hex(v: u32) -> Hsla { rgb(v).into() }
fn pick(light: u32, dark_v: u32) -> Hsla { hex(if dark() { dark_v } else { light }) }
pub fn alpha(mut h: Hsla, a: f32) -> Hsla { h.a *= a; h }

pub mod color {
    use super::{alpha, hex, neutral::*, pick};
    use crate::theme::dark;
    use gpui::Hsla;

    pub fn foreground() -> Hsla { pick(N950, N50) }
    pub fn background() -> Hsla { crate::theme::Theme::bg_body() }
    pub fn popover() -> Hsla { pick(N0, N750) }
    pub fn card() -> Hsla { pick(N0, N800) }
    pub fn primary() -> Hsla { pick(N900, N200) }
    pub fn primary_foreground() -> Hsla { pick(N50, N900) }
    pub fn secondary() -> Hsla { pick(N100, N800) }
    pub fn secondary_foreground() -> Hsla { pick(N900, N50) }
    pub fn muted() -> Hsla { pick(N100, N800) }
    pub fn muted_foreground() -> Hsla { pick(N500, N400) }
    pub fn placeholder() -> Hsla { muted_foreground() }
    pub fn accent() -> Hsla { pick(N100, N700) }
    pub fn accent_hover() -> Hsla { if dark() { alpha(hex(N0), 0.06) } else { accent() } }
    pub fn accent_foreground() -> Hsla { pick(N900, N50) }
    pub fn destructive() -> Hsla { pick(0xe7000b, 0xff6467) }
    pub fn destructive_soft() -> Hsla { alpha(destructive(), if dark() { 0.2 } else { 0.1 }) }
    pub fn destructive_hover() -> Hsla { alpha(destructive(), if dark() { 0.3 } else { 0.2 }) }
    pub fn warning() -> Hsla { pick(0xfe9a00, 0xffb900) }
    pub fn warning_foreground() -> Hsla { pick(0xbb4d00, 0xffd230) }
    pub fn warning_soft() -> Hsla { alpha(warning(), if dark() { 0.15 } else { 0.1 }) }
    pub fn success() -> Hsla { pick(0x00a63e, 0x00c950) }
    pub fn success_foreground() -> Hsla { hex(N0) }
    pub fn border() -> Hsla { if dark() { alpha(hex(N0), 0.10) } else { alpha(hex(N950), 0.09) } }
    pub fn input() -> Hsla { if dark() { alpha(hex(N0), 0.15) } else { alpha(hex(N950), 0.13) } }
    pub fn ring() -> Hsla { pick(N400, N500) }

    pub fn field() -> Hsla { if dark() { alpha(input(), 0.30) } else { hex(N0) } }
    pub fn field_hover() -> Hsla { if dark() { alpha(input(), 0.50) } else { field() } }
    pub fn muted_half() -> Hsla { alpha(muted(), 0.5) }
    pub fn primary_hover() -> Hsla { alpha(primary(), 0.8) }
    pub fn secondary_hover() -> Hsla { let mut h = secondary(); h.l = h.l * 0.95 + foreground().l * 0.05; h }
    pub fn focus_ring() -> Hsla { alpha(ring(), 0.5) }
    pub fn switch_off() -> Hsla { if dark() { alpha(input(), 0.8) } else { input() } }
    pub fn disabled() -> Hsla { alpha(muted_foreground(), 0.5) }
    pub fn overlay() -> Hsla { crate::theme::rgbaf(0, 0, 0, 0.1) }
}

pub mod chip {
    use super::{alpha, dark, hex};
    use gpui::Hsla;

    pub struct Chip(pub u32, pub u32, pub u32, pub f32, pub u32);
    pub const BLUE: Chip = Chip(0xbedbff, 0x193cb8, 0x162456, 0.6, 0x8ec5ff);
    pub const LIME: Chip = Chip(0xd8f999, 0x3c6300, 0x192e03, 0.6, 0x7ccf00);
    pub const YELLOW: Chip = Chip(0xfff085, 0x894b00, 0x432004, 0.6, 0xf0b100);
    pub const ORANGE: Chip = Chip(0xffd6a7, 0x9f2d00, 0x441306, 0.6, 0xff6900);
    pub const ROSE: Chip = Chip(0xffccd3, 0xa50036, 0x4d0218, 0.6, 0xff637e);
    pub const PINK: Chip = Chip(0xfccee8, 0xa3004c, 0x510424, 0.6, 0xfb64b6);
    pub const PURPLE: Chip = Chip(0xe9d4ff, 0x6e11b0, 0x3c0366, 0.6, 0xc27aff);
    pub const CYAN: Chip = Chip(0xa2f4fd, 0x005f78, 0x053345, 0.6, 0x00d3f2);
    pub const SKY: Chip = Chip(0xb8e6fe, 0x00598a, 0x052f4a, 0.6, 0x00bcff);
    pub const ALL: [&Chip; 9] = [&BLUE, &LIME, &YELLOW, &ORANGE, &ROSE, &PINK, &PURPLE, &CYAN, &SKY];
    pub const DEEPER: [Chip; 10] = [
        Chip(0xbacefd, 0x0c296e, 0x193cb8, 0.55, 0xbedbff),
        Chip(0xb7edb1, 0x124b0c, 0x016630, 0.55, 0xb9f8cf),
        Chip(0xf8e6ab, 0x5c3a00, 0x894b00, 0.55, 0xfff085),
        Chip(0xfed4a4, 0x6f3604, 0x9f2d00, 0.55, 0xffd6a7),
        Chip(0xfbbfbc, 0x7a1512, 0x9f0712, 0.55, 0xffc9c9),
        Chip(0xf9aed9, 0x6c0d47, 0xa3004c, 0.55, 0xfccee8),
        Chip(0xcdb2fa, 0x3a1b85, 0x5d0ec0, 0.55, 0xddd6ff),
        Chip(0xa9efe6, 0x06443c, 0x005f5a, 0.55, 0x96f7e4),
        Chip(0xb1e8fc, 0x0a4563, 0x00598a, 0.55, 0xb8e6fe),
        Chip(0xdee0e3, 0x1f2329, 0x404040, 0.8, 0xe5e5e5),
    ];
    pub const SLOTS: usize = 20;

    fn of(c: &Chip) -> (Hsla, Hsla) { if dark() { (alpha(hex(c.2), c.3), hex(c.4)) } else { (hex(c.0), hex(c.1)) } }
    pub fn colors(i: usize) -> (Hsla, Hsla) { of(ALL[i]) }
    pub fn neutral() -> (Hsla, Hsla) { (super::color::secondary(), if dark() { super::color::muted_foreground() } else { hex(0x6b6b6b) }) }
    pub fn slot(slot: usize) -> (Hsla, Hsla) {
        match slot % SLOTS { s @ 0..9 => colors(s), 9 => neutral(), s => of(&DEEPER[s - 10]) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use gpui::Rgba;
        fn lum(c: Rgba) -> f32 {
            let ch = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
        }
        fn over(c: Hsla, under: Hsla) -> Rgba {
            let (c, u) = (Rgba::from(c), Rgba::from(under));
            let m = |v: f32, w: f32| w + (v - w) * c.a;
            Rgba { r: m(c.r, u.r), g: m(c.g, u.g), b: m(c.b, u.b), a: 1. }
        }

        #[test]
        fn chips_read_in_both_looks() {
            let mut bad = vec![];
            for dark in [false, true] {
                crate::theme::with_dark(dark, || {
                    for (where_, under) in [("page", super::super::color::background()), ("menu", super::super::color::popover())] {
                        for s in 0..SLOTS {
                            let (bg, fg) = slot(s);
                            let fill = over(bg, under);
                            let (a, b) = (lum(over(fg, fill.into())), lum(fill));
                            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                            if ratio < 4.5 { bad.push(format!("slot {s} {} on the {where_}: {ratio:.2}", if dark { "dark" } else { "light" })) }
                        }
                    }
                });
            }
            assert!(bad.is_empty(), "option colours under 4.5:1: {bad:?}");
        }
    }
}

pub fn window_radius(window: &Window) -> f32 {
    if window.is_fullscreen() { return 0. }
    #[cfg(target_os = "macos")]
    {
        use objc::{msg_send, sel, sel_impl, runtime::{Object, Sel, BOOL, YES}};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let read = || -> Option<f32> {
            let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
            unsafe {
                let win: *mut Object = msg_send![h.ns_view.as_ptr() as *mut Object, window];
                if win.is_null() { return None }
                let sel = Sel::register("_cornerRadius");
                let can: BOOL = msg_send![win, respondsToSelector: sel];
                if can != YES { return None }
                let r: f64 = msg_send![win, _cornerRadius];
                (r.is_finite() && (0. ..=64.).contains(&r)).then_some(r as f32)
            }
        };
        return read().unwrap_or_else(|| if crate::native_header::supported() { 16. } else { 10. });
    }
    #[cfg(target_os = "windows")]
    {
        if window.is_maximized() { return 0. }
        static WIN11: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        return if *WIN11.get_or_init(|| crate::theme::windows_build().is_some_and(|b| b >= 22000)) { 8. } else { 0. };
    }
    #[allow(unreachable_code)]
    0.
}

pub fn window_corners(b: Bounds<Pixels>, r: f32, window: &Window) -> Corners<Pixels> {
    let (wr, v) = (window_radius(window), window.viewport_size());
    let near = |a: Pixels, e: Pixels| (a - e).abs() <= px(0.5);
    let (l, t, rt, bt) = (near(b.left(), px(0.)), near(b.top(), px(0.)), near(b.right(), v.width), near(b.bottom(), v.height));
    let pick = |x: bool, y: bool| px(if x && y && wr > 0. { wr } else { r });
    Corners { top_left: pick(l, t), top_right: pick(rt, t), bottom_right: pick(rt, bt), bottom_left: pick(l, bt) }
}

pub mod menu_w {
    pub const SM: f32 = 224.;
    pub const MD: f32 = 256.;
    pub const LG: f32 = 288.;
}

#[allow(dead_code)]
pub mod space {
    pub const S1: f32 = 4.;
    pub const S2: f32 = 8.;
    pub const S3: f32 = 12.;
    pub const S4: f32 = 16.;
    pub const S5: f32 = 20.;
    pub const S6: f32 = 24.;
    pub const S8: f32 = 32.;
    pub const S10: f32 = 40.;
    pub const S12: f32 = 48.;
}

pub const fn concentric(outer: f32, pad: f32) -> f32 {
    let r = outer - pad;
    if r > 0. { r } else { 0. }
}

pub mod radius {
    pub const PILL: f32 = 999.;
}

pub mod text {
    pub const SM: f32 = 14.;
    pub const SM_LINE: f32 = 20.;
    pub const XS: f32 = 12.;
    pub const XS_LINE: f32 = 16.;
    pub fn primary_line() -> f32 { (super::ui_font() * 1.46).round() }
    pub fn secondary_line() -> f32 { (super::ui_font() - 1.).max(11.) + 6. }
    pub fn xs_line() -> f32 { (super::ui_font() - 1.).max(11.) + 4. }
    pub fn tabular_nums() -> gpui::FontFeatures {
        static TNUM: std::sync::LazyLock<gpui::FontFeatures> =
            std::sync::LazyLock::new(|| gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));
        TNUM.clone()
    }
}

static UI_FONT_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(13.0f32.to_bits());

pub fn set_ui_font(px: f32) {
    let v = if px.is_finite() && px >= 10. { px } else { 13. };
    UI_FONT_BITS.store(v.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub fn ui_font() -> f32 {
    let v = f32::from_bits(UI_FONT_BITS.load(std::sync::atomic::Ordering::Relaxed));
    if v.is_finite() && v >= 10. { v } else { 13. }
}

#[derive(Clone, Copy)]
pub struct Geo {
    pub text: f32,
    pub text_xs: f32,
    pub button_h: f32,
    pub button_r: f32,
    pub button_px: f32,
    pub button_sm_h: f32,
    pub field_h: f32,
    pub field_r: f32,
    pub field_sm_h: f32,
    pub field_sm_r: f32,
    pub field_px: f32,
    pub area_r: f32,
    pub area_pad: f32,
    pub menu_r: f32,
    pub menu_pad: f32,
    pub menu_row_h: f32,
    pub menu_row_r: f32,
    pub menu_row_px: f32,
    pub menu_gap: f32,
    pub rule_inset: f32,
    pub sidebar_gap: f32,
    pub popover_pad: f32,
    pub popover_gap: f32,
    pub panel_gap: f32,
    pub label_gap: f32,
    pub section_gap: f32,
    pub dialog_r: f32,
    pub dialog_pad: f32,
    pub dialog_gap: f32,
    pub badge_h: f32,
    pub badge_r: f32,
    pub badge_px: f32,
    pub checkbox: f32,
    pub checkbox_r: f32,
    pub switch_w: f32,
    pub switch_h: f32,
    pub thumb: f32,
    pub tool_h: f32,
    pub tool_r: f32,
    pub seg_h: f32,
    pub seg_pad: f32,
    pub seg_r: f32,
    pub table_head: f32,
    pub row_short: f32,
    pub row_medium: f32,
    pub cell_px: f32,
    pub frame_r: f32,
    pub card_r: f32,
    pub item_px: f32,
    pub item_py: f32,
    pub toast_r: f32,
    pub toast_px: f32,
    pub toast_py: f32,
    pub tip_r: f32,
    pub tip_px: f32,
    pub tip_py: f32,
    pub add_row_h: f32,
    pub footer_h: f32,
    pub group_h: f32,
}

pub const R: f32 = 12.;

pub const G: Geo = Geo {
    text: text::SM, text_xs: text::XS,
    button_h: 36., button_r: R - 2., button_px: space::S3, button_sm_h: 32.,
    field_h: 36., field_r: R - 2., field_sm_h: 32., field_sm_r: R - 2., field_px: space::S3,
    area_r: R - 2., area_pad: space::S3,
    menu_r: R - 2., menu_pad: space::S1, menu_row_h: 32., menu_row_r: R - 6., menu_row_px: space::S2, menu_gap: space::S2, rule_inset: space::S3, sidebar_gap: 1.,
    popover_pad: space::S4, popover_gap: space::S4, panel_gap: space::S2, label_gap: space::S2, section_gap: space::S8,
    dialog_r: R + 4., dialog_pad: space::S6, dialog_gap: space::S6,
    badge_h: 20., badge_r: radius::PILL, badge_px: space::S2,
    checkbox: 16., checkbox_r: 4., switch_w: 32., switch_h: 18.4, thumb: 16.,
    tool_h: 28., tool_r: R - 2.,
    seg_h: 36., seg_pad: space::S1, seg_r: R,
    table_head: 40., row_short: 36., row_medium: 44., cell_px: space::S2, frame_r: R + 4., card_r: R + 4., item_px: space::S4, item_py: space::S3,
    toast_r: R + 8., toast_px: space::S4, toast_py: space::S4, tip_r: R - 2., tip_px: space::S3, tip_py: space::S1,
    add_row_h: 36., footer_h: 40., group_h: 36.,
};

pub const PAGE_INSET: f32 = (crate::app::HEADER_H - crate::app::HEADER_ACTIONS_H) / 2.;

pub fn geo() -> Geo {
    let u = ui_font();
    let xs = (u - 1.).max(11.);
    let grow = (u - 13.).max(0.) * 2.;
    Geo {
        text: u,
        text_xs: xs,
        button_h: G.button_h + grow,
        button_sm_h: G.button_sm_h + grow,
        field_h: G.field_h + grow,
        field_sm_h: G.field_sm_h + grow,
        menu_row_h: G.menu_row_h + grow,
        badge_h: G.badge_h + grow,
        tool_h: G.tool_h + grow,
        seg_h: G.seg_h + grow,
        table_head: G.table_head + grow,
        row_short: G.row_short + grow,
        row_medium: G.row_medium + grow,
        add_row_h: G.add_row_h + grow,
        footer_h: G.footer_h + grow,
        group_h: G.group_h + grow,
        ..G
    }
}

pub mod shadow {
    use super::*;

    fn drop(a: f32, y: f32, blur: f32, spread: f32) -> BoxShadow {
        let a = if dark() { (a * 3.).min(0.6) } else { a };
        BoxShadow { color: rgbaf(0, 0, 0, a), offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(spread), inset: false }
    }
    fn s(c: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow { BoxShadow { color: c, offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(spread), inset: false } }
    pub fn ring(c: Hsla, w: f32) -> BoxShadow { s(c, 0., 0., w) }
    pub fn top_highlight(a: f32) -> BoxShadow { BoxShadow::new(px(0.), px(1.), rgbaf(255, 255, 255, a)).inset() }
    pub fn xs() -> Vec<BoxShadow> { if dark() { vec![top_highlight(0.05)] } else { rest() } }
    pub fn rest() -> Vec<BoxShadow> { vec![drop(0.05, 1., 2., 0.)] }
    pub fn sheet() -> Vec<BoxShadow> { vec![drop(0.035, 8., 22., -2.)] }
    pub fn plane() -> Vec<BoxShadow> {
        let mut v = vec![drop(0.012, 0., 1., 0.), drop(0.014, 0., 6., 0.)];
        v[1].offset.x = px(-1.);
        v
    }
    pub fn sm() -> Vec<BoxShadow> { if dark() { vec![top_highlight(0.06)] } else { vec![drop(0.1, 1., 3., 0.), drop(0.1, 1., 2., -1.)] } }
    pub fn frame() -> Vec<BoxShadow> {
        if dark() { return vec![ring(rgbaf(255, 255, 255, 0.12), 0.5), top_highlight(0.06), s(rgbaf(0, 0, 0, 0.4), 1., 2., 0.)]; }
        vec![ring(rgbaf(0, 0, 0, 0.10), 0.5), s(rgbaf(0, 0, 0, 0.1), 1., 1., -1.), s(rgbaf(0, 0, 0, 0.05), 1., 2., 0.)]
    }
    pub fn picked() -> Vec<BoxShadow> {
        if dark() { return vec![ring(rgbaf(255, 255, 255, 0.14), 0.5), top_highlight(0.07), s(rgbaf(0, 0, 0, 0.45), 2., 6., -1.), s(rgbaf(0, 0, 0, 0.3), 1., 2., 0.)]; }
        vec![ring(rgbaf(0, 0, 0, 0.10), 0.5), s(rgbaf(0, 0, 0, 0.08), 2., 6., -1.), s(rgbaf(0, 0, 0, 0.05), 1., 2., 0.)]
    }
    pub fn toast() -> Vec<BoxShadow> {
        if dark() { return vec![ring(rgbaf(255, 255, 255, 0.14), 0.5), top_highlight(0.07), s(rgbaf(0, 0, 0, 0.42), 4., 12., -2.), s(rgbaf(0, 0, 0, 0.25), 1., 3., 0.)]; }
        vec![ring(rgbaf(0, 0, 0, 0.08), 0.5), s(rgbaf(0, 0, 0, 0.10), 4., 12., -2.), s(rgbaf(0, 0, 0, 0.06), 1., 3., 0.)]
    }
    pub fn popover() -> Vec<BoxShadow> {
        if dark() { return vec![ring(rgbaf(255, 255, 255, 0.14), 0.5), top_highlight(0.07), s(rgbaf(0, 0, 0, 0.6), 12., 32., -8.)]; }
        vec![ring(rgbaf(0, 0, 0, 0.08), 0.5), s(rgbaf(0, 0, 0, 0.14), 8., 24., -6.), s(rgbaf(0, 0, 0, 0.06), 2., 6., -2.)]
    }
    pub fn sticky() -> Vec<BoxShadow> {
        let side = |a: f32, x: f32, blur: f32, spread: f32| { let mut d = drop(a, 0., blur, spread); d.offset.x = px(x); d };
        vec![side(0.1, 1., 3., 0.), side(0.1, 1., 2., -1.)]
    }
    pub fn dialog() -> Vec<BoxShadow> {
        if dark() { return vec![ring(rgbaf(255, 255, 255, 0.14), 0.5), top_highlight(0.08), s(rgbaf(0, 0, 0, 0.6), 24., 48., -12.)]; }
        vec![ring(rgbaf(0, 0, 0, 0.08), 0.5), s(rgbaf(0, 0, 0, 0.18), 24., 48., -12.), s(rgbaf(0, 0, 0, 0.06), 4., 12., -4.)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Rgba;

    fn lum(c: Rgba) -> f32 {
        let ch = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (la, lb) = (lum(Rgba::from(a)), lum(Rgba::from(b)));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn geometry_radii_derive_from_r() {
        assert_eq!(G.menu_row_r, R - 6.);
        assert_eq!(G.menu_row_r, concentric(G.menu_r, G.menu_pad));
        assert_eq!(G.button_r, R - 2.);
        assert_eq!(G.field_r, R - 2.);
        assert_eq!(G.field_sm_r, R - 2.);
        assert_eq!(G.area_r, R - 2.);
        assert_eq!(G.menu_r, R - 2.);
        assert_eq!(G.tool_r, R - 2.);
        assert_eq!(G.tip_r, R - 2.);
        assert_eq!(G.seg_r, R);
        assert_eq!(G.dialog_r, R + 4.);
        assert_eq!(G.card_r, R + 4.);
        assert_eq!(G.frame_r, R + 4.);
        assert_eq!(G.toast_r, R + 8.);
        assert_eq!(G.checkbox_r, 4.);
        assert_eq!(G.badge_r, radius::PILL);
        assert_eq!(concentric(12., 4.), 8.);
        assert_eq!(concentric(8., 12.), 0.);
        assert_eq!(text::tabular_nums().tag_value_list(), &[("tnum".to_string(), 1)]);
        for v in [space::S1, space::S2, space::S3, space::S4, space::S5, space::S6, space::S8, space::S10, space::S12] {
            assert_eq!(v % 4., 0.);
        }
    }

    #[test]
    fn core_surfaces_meet_contrast_in_both_looks() {
        for dark in [false, true] {
            crate::theme::with_dark(dark, || {
                for (name, bg, fg) in [
                    ("primary", color::primary(), color::primary_foreground()),
                    ("card", color::card(), color::foreground()),
                    ("popover", color::popover(), color::foreground()),
                    ("accent", color::accent(), color::accent_foreground()),
                ] {
                    let ratio = contrast(fg, bg);
                    assert!(ratio >= 4.5, "{name} dark={dark}: contrast {ratio:.2} < 4.5");
                }
            });
        }
        crate::theme::with_dark(true, || {
            assert_ne!(color::card(), color::popover());
            assert!(shadow::popover().iter().any(|s| s.inset));
            assert!(shadow::dialog().iter().any(|s| s.inset));
            assert!(shadow::frame().iter().any(|s| s.inset));
            assert!(shadow::toast().iter().any(|s| s.inset));
            assert!(shadow::xs().iter().any(|s| s.inset));
        });
    }
}
