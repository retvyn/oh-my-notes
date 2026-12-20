use super::style::*;
use super::*;
use crate::ui::ui_text;

#[derive(Default)]
pub(super) struct CalendarUi {}

impl CalendarUi {
    pub(super) fn reset(&mut self) {}
    pub(super) fn has_overlay(&self) -> bool { false }
    pub(super) fn close_overlay(&mut self) {}
}

pub(super) fn prepare(_v: &mut TableView, _window: &mut Window, _cx: &mut Context<TableView>) {}

pub(super) fn render(v: &TableView, _base: &Base, _t: &Table, view: &View, _window: &mut Window, cx: &Context<TableView>) -> AnyElement {
    let _ = (v, cx);
    div().id("tb-calendar").flex_1().min_h_0().flex().items_center().justify_center().gap(px(crate::design::space::S2))
        .text_color(Theme::text_caption())
        .child(icon(view_glyph(view.kind), 18., Theme::icon()))
        .child(ui_text(crate::settings::label(view.kind.label())).optical())
        .into_any_element()
}
