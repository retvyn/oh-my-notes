pub use crate::design::icon;
pub use crate::design::Pointer;
use crate::design::{Button, ButtonSize, Checkbox, Field, FieldSize, Label, MenuItem, MenuLabel, MenuSeparator, Segment, Segmented, Switch, Badge, chip, color, geo, shadow};
use crate::table::FieldType;
use fdl_core::table::{GanttScale, RowHeight, ViewKind};
use gpui::*;

pub struct Theme;
impl Theme {
    pub fn text() -> Hsla { color::foreground() }
    pub fn text_caption() -> Hsla { color::muted_foreground() }
    pub fn text_placeholder() -> Hsla { color::placeholder() }
    pub fn text_disabled() -> Hsla { let mut h = color::muted_foreground(); h.a *= 0.5; h }
    pub fn icon() -> Hsla { color::muted_foreground() }
    pub fn fill_hover() -> Hsla { color::accent() }
    pub fn fill_hover_strong() -> Hsla { color::accent() }
    pub fn line_border() -> Hsla { color::border() }
    pub fn line_divider() -> Hsla { color::border() }
    pub fn bg_body() -> Hsla { crate::theme::Theme::bg_body() }
    pub fn primary() -> Hsla { color::primary() }
    pub fn primary_fill_1() -> Hsla { color::muted() }
    pub fn link() -> Hsla { crate::theme::Theme::link() }
    pub fn danger() -> Hsla { color::destructive() }
}

pub const GUTTER_W: f32 = 56.;
pub const SHEET_R: f32 = crate::design::R + 4.;
pub fn header_h() -> f32 { geo().table_head }
pub fn row_px(h: RowHeight) -> f32 { match h { RowHeight::Short | RowHeight::Fit => geo().row_short, RowHeight::Medium => geo().row_medium, h => h.px() } }
pub fn one_line_h() -> f32 { geo().row_medium }
pub const ADD_FIELD_W: f32 = 145.;
pub fn cell_pad_x() -> f32 { geo().cell_px }
pub const INLINE_HEAD_H: f32 = 40.;
pub const INLINE_MAX_ROWS_H: f32 = 1120.;
pub const INLINE_MIN_H: f32 = 220.;
pub const INLINE_MAX_H: f32 = INLINE_MAX_ROWS_H;
pub const INLINE_AUTO_GRID_MAX_H: f32 = 480.;
pub const INLINE_KANBAN_H: f32 = 460.;
pub const INLINE_CALENDAR_H: f32 = 600.;
pub const INLINE_GANTT_MIN_H: f32 = 188.;
pub const INLINE_GANTT_MAX_H: f32 = 584.;
pub const INLINE_FORM_H: f32 = 520.;
pub fn add_row_h() -> f32 { geo().add_row_h }
pub const BAR_H: f32 = 44.;
pub fn group_h() -> f32 { geo().group_h }
pub const GROUP_INDENT: f32 = 16.;
pub const RECORD_W: f32 = 560.;
pub fn text_sm() -> f32 { geo().text }
pub fn text_xs() -> f32 { geo().text_xs }

pub fn line() -> Hsla { color::border() }
pub fn header_bg() -> Hsla { if crate::theme::dark() { crate::design::alpha(rgb(crate::design::neutral::N0).into(), 0.03) } else { rgb(crate::design::neutral::N50).into() } }
pub fn header_line() -> Hsla { if crate::theme::dark() { crate::design::alpha(rgb(crate::design::neutral::N0).into(), 0.16) } else { rgb(crate::design::neutral::N300).into() } }
pub fn header_text() -> Hsla { color::foreground() }
pub fn frame_r() -> f32 { geo().frame_r }
pub fn frozen_line() -> Hsla { color::border() }
pub fn sel_bg() -> Hsla { color::muted() }
pub fn sel_header() -> Hsla { color::muted() }
pub fn ring() -> Hsla { crate::theme::Theme::primary() }
pub fn range_bg() -> Hsla { color::muted() }
pub fn star() -> Hsla { crate::theme::c(crate::theme::craft::O350) }
pub fn found_bg() -> Hsla { if crate::theme::dark() { crate::theme::dark_mark("yellow", false).unwrap() } else { crate::theme::c(0xfff5c2) } }
pub fn found_current() -> Hsla { if crate::theme::dark() { crate::theme::dark_mark("yellow", true).unwrap() } else { crate::theme::c(0xffd666) } }

pub use crate::design::chip::SLOTS;

pub fn tag_colors(slot: u8) -> (Hsla, Hsla) { chip::slot(slot as usize) }

pub fn row_tint(slot: u8) -> Hsla {
    let (mut h, _) = tag_colors(slot % 10);
    h.a *= 0.55;
    h
}

pub fn tag(name: &str, slot: u8) -> Badge {
    match slot as usize % SLOTS { s @ 0..10 => Badge::chip(name.to_string(), s), _ => Badge::colored(name.to_string(), tag_colors(slot)) }
}

pub fn mini_btn(id: impl Into<ElementId>, glyph: &str) -> Button { Button::ghost(id).icon(glyph.to_string()).sized(ButtonSize::Xs) }

pub fn person(name: &str, slot: u8) -> Div {
    let (bg, fg) = tag_colors(slot);
    let initial: String = name.chars().next().map(|ch| ch.to_string()).unwrap_or_default();
    div().flex_none().h(px(22.)).pl(px(2.)).pr(px(8.)).rounded_full().bg(color::secondary()).flex().items_center().gap(px(4.))
        .child(div().size(px(18.)).rounded_full().bg(bg).flex().items_center().justify_center().text_size(px(10.)).text_color(fg).child(initial))
        .child(div().text_size(px(text_xs())).text_color(Theme::text()).whitespace_nowrap().child(crate::ui::ui_text(name.to_string())))
}

pub fn link_chip(title: &str) -> Badge { Badge::new(title.to_string()) }

pub fn label(s: &str) -> String { crate::settings::label(s) }

pub fn pick(en: &'static str, zh: &'static str) -> &'static str {
    match crate::settings::lang() {
        crate::settings::Lang::Zh => zh,
        crate::settings::Lang::En => en,
        other => crate::l10n::get(other, zh).unwrap_or(en),
    }
}

pub fn view_glyph(kind: ViewKind) -> &'static str {
    match kind {
        ViewKind::Grid => "table",
        ViewKind::Kanban => "columns-2",
        ViewKind::Calendar => "calendar",
        ViewKind::Gantt => "gantt",
        ViewKind::Form => "list-todo",
    }
}

pub fn scale_label(s: GanttScale) -> String {
    crate::settings::label(match s { GanttScale::Day => "按日", GanttScale::Week => "按周", GanttScale::Month => "按月" })
}

pub(crate) const DAY_MS: i64 = 86_400_000;
const DAY_CLAMP: i64 = 36_524_250;

pub(crate) fn day_civil(day: i64) -> (i64, u32, u32) {
    let (y, m, d, ..) = fdl_core::table::field::date_parts(day.clamp(-DAY_CLAMP, DAY_CLAMP) * DAY_MS);
    (y, m, d)
}

pub(crate) fn month_year_label(vy: i64, vm: u32) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let m_name = MONTHS[(vm.clamp(1, 12) - 1) as usize];
    crate::localized_format!("{vy}年 {vm}月", "{m_name} {vy}")
}

pub(crate) fn bar_colors(
    base: &fdl_core::table::Base,
    t: &fdl_core::table::Table,
    r: &fdl_core::table::Record,
    view: &fdl_core::table::View,
    today: i64,
    accent_fallback: bool,
) -> (Hsla, Hsla) {
    if let Some(slot) = fdl_core::table::query::row_color(base, t, r, view, today) { return tag_colors(slot); }
    for f in &t.fields {
        if f.ty == FieldType::SingleSelect && let fdl_core::table::Value::Select(ids) = r.get(f.id)
            && let Some(opt) = ids.first().and_then(|id| f.option(*id))
        {
            return tag_colors(opt.color);
        }
    }
    if accent_fallback { (color::accent(), color::accent_foreground()) } else { tag_colors(0) }
}

pub fn inline_body_h(kind: ViewKind, grid_h: f32, record_count: usize) -> f32 {
    match kind {
        ViewKind::Grid => grid_h,
        ViewKind::Kanban => INLINE_KANBAN_H,
        ViewKind::Calendar => INLINE_CALENDAR_H,
        ViewKind::Gantt => (80. + (record_count.max(3) as f32) * 36.).clamp(INLINE_GANTT_MIN_H, INLINE_GANTT_MAX_H),
        ViewKind::Form => INLINE_FORM_H,
    }
}

pub fn inline_height(kind: ViewKind, custom: Option<f32>, rows_h: f32, lanes_y: f32, record_count: usize) -> f32 {
    if let Some(h) = custom { return h.clamp(INLINE_MIN_H, INLINE_MAX_H); }
    let grid_h = header_h() + rows_h.min(INLINE_AUTO_GRID_MAX_H) + 2. + lanes_y;
    INLINE_HEAD_H + inline_body_h(kind, grid_h, record_count)
}

pub fn field_glyph(ty: FieldType) -> &'static str {
    use FieldType::*;
    match ty {
        Text | Barcode | Location => "ft-text",
        SingleSelect => "ft-select",
        MultiSelect => "ft-multi",
        Checkbox => "ft-check",
        Number | Currency | AutoNumber | Progress => "ft-number",
        Formula => "sigma",
        Rating => "star",
        Date | CreatedTime | ModifiedTime => "ft-date",
        Url => "ft-link",
        Link => "link",
        Lookup => "search",
        Attachment => "ft-attach",
        Person => "ft-person",
        Phone | Email => "ft-text",
        Note => "doc",
    }
}

pub fn checkbox(on: bool) -> Checkbox { Checkbox::new(on) }

pub fn menu_rule() -> MenuSeparator { MenuSeparator::new() }

pub fn menu_title(s: impl Into<SharedString>) -> MenuLabel { MenuLabel::new(s) }

pub fn menu_row(id: impl Into<ElementId>) -> MenuItem { MenuItem::new(id) }
pub fn list_row(id: impl Into<ElementId>) -> MenuItem { MenuItem::new(id) }

pub fn menu_item(id: impl Into<ElementId>, glyph: &str, label: impl Into<SharedString>, danger: bool) -> MenuItem {
    MenuItem::new(id).icon(glyph.to_string()).label(label).destructive(danger)
}

pub fn primary_btn(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button { Button::primary(id).label(label) }
pub fn plain_btn(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button { Button::outline(id).label(label) }
pub fn ghost_btn(id: impl Into<ElementId>, glyph: &str, label: impl Into<SharedString>) -> Button { Button::ghost(id).icon(glyph.to_string()).label(label) }

pub fn tool_btn(id: impl Into<ElementId>, glyph: &str, n: usize) -> Button {
    let b = Button::ghost(id).icon(glyph.to_string()).has_popup().selected(n > 0);
    if n > 0 { b.label(format!("{n}")).font_features(crate::design::text::tabular_nums()).px(px(6.)) } else { b }
}

pub fn input_box(id: impl Into<ElementId>) -> Field { Field::new(id).sized(FieldSize::Sm) }
pub fn field_box(id: impl Into<ElementId>) -> Field { Field::new(id) }
pub fn field_label(s: impl Into<SharedString>) -> Label { Label::new(s) }

pub fn inset_list(id: impl Into<ElementId>) -> Stateful<Div> {
    let g = geo();
    div().id(id).py(px(g.menu_pad)).rounded(px(g.menu_r)).bg(color::popover()).flex().flex_col().shadow(vec![shadow::ring(color::border(), 0.5)])
}

pub fn switch(on: bool, enabled: bool) -> Switch { Switch::new(on).disabled(!enabled) }

pub fn pick_box(id: impl Into<ElementId>, body: Div) -> Field {
    Field::select(id).sized(FieldSize::Sm).child(body.flex_1().min_w_0().overflow_hidden())
}
pub fn select_box(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Field { Field::select_value(id, label) }

pub fn panel_title(s: impl Into<SharedString>) -> Label { Label::new(s) }

pub fn close_btn(id: impl Into<ElementId>) -> Button { Button::ghost(id).icon("x").sized(ButtonSize::Xs) }

pub fn seg_track() -> Segmented { Segmented::new() }
pub fn segment(id: impl Into<ElementId>, on: bool, label: impl Into<SharedString>) -> Segment { Segment::new(id, label).selected(on) }

pub fn swatch(id: impl Into<ElementId>, fill: Hsla, size: f32, picked: bool) -> crate::design::Swatch { crate::design::Swatch::new(id, fill).sized(size).selected(picked) }

#[cfg(test)]
mod tests {
    use super::{GanttScale, ViewKind, inline_body_h, scale_label, view_glyph};

    #[test]
    fn view_glyphs_and_gantt_svg_resolve() {
        for k in ViewKind::ALL {
            let g = view_glyph(*k);
            assert!(!g.is_empty());
        }
        assert_eq!(view_glyph(ViewKind::Gantt), "gantt");
        assert!(crate::assets::get("icons/gantt.svg").is_some());
        for s in GanttScale::ALL { assert!(!scale_label(*s).is_empty()); }
    }

    #[test]
    fn inline_heights_match_per_view_contract() {
        assert_eq!(inline_body_h(ViewKind::Grid, 320., 10), 320.);
        assert_eq!(inline_body_h(ViewKind::Kanban, 320., 10), 460.);
        assert_eq!(inline_body_h(ViewKind::Calendar, 320., 10), 600.);
        assert_eq!(inline_body_h(ViewKind::Form, 320., 10), 520.);
        assert_eq!(inline_body_h(ViewKind::Gantt, 320., 0), 188.);
        assert_eq!(inline_body_h(ViewKind::Gantt, 320., 5), 260.);
        assert_eq!(inline_body_h(ViewKind::Gantt, 320., 100), 584.);
        assert_eq!(super::inline_height(ViewKind::Grid, Some(100.), 300., 0., 5), super::INLINE_MIN_H);
        assert_eq!(super::inline_height(ViewKind::Grid, Some(1500.), 300., 0., 5), super::INLINE_MAX_H);
        assert_eq!(super::inline_height(ViewKind::Kanban, Some(380.), 300., 0., 5), 380.);
        let capped = super::inline_height(ViewKind::Grid, None, 2000., 0., 50);
        assert_eq!(capped, super::INLINE_HEAD_H + super::header_h() + super::INLINE_AUTO_GRID_MAX_H + 2.);
        assert!(!super::pick("Body", "正文").is_empty());
        let _ = super::day_civil(i64::MAX);
        let _ = super::day_civil(i64::MIN);
    }
}
