use super::base::{element, icon, label, under};
use super::{Pointer, color, geo, shadow, space};
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldSize {
    Default,
    Sm,
}

#[derive(IntoElement)]
pub struct Field { base: Stateful<Div>, size: FieldSize, focused: bool, select: bool, disabled: bool, invalid: bool, children: Vec<AnyElement> }
element!(Field);
impl ParentElement for Field {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) { self.children.extend(elements) }
}

impl Field {
    pub fn new(id: impl Into<ElementId>) -> Self { Field { base: div().id(id), size: FieldSize::Default, focused: false, select: false, disabled: false, invalid: false, children: vec![] } }
    pub fn select(id: impl Into<ElementId>) -> Self { let mut f = Self::new(id); f.select = true; f }
    pub fn select_value(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self::select(id).sized(FieldSize::Sm).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label(value.into())))
    }
    pub fn sized(mut self, s: FieldSize) -> Self { self.size = s; self }
    pub fn focused(mut self, on: bool) -> Self { self.focused = on; self }
    pub fn open(self, _on: bool) -> Self { self }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    pub fn invalid(mut self, on: bool) -> Self { self.invalid = on; self }
}

impl RenderOnce for Field {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let g = geo();
        let h = match self.size { FieldSize::Default => g.field_h, FieldSize::Sm => g.field_sm_h };
        let r = match self.size { FieldSize::Default => g.field_r, FieldSize::Sm => g.field_sm_r };
        let (focused, select, off, bad, children) = (self.focused, self.select, self.disabled, self.invalid, self.children);
        under(self.base, |d| {
            let d = d.flex_none().h(px(h)).pl(px(g.field_px)).pr(px(if select { space::S2 } else { g.field_px })).flex().items_center().gap(px(space::S2)).rounded(px(r)).border_1()
                .text_size(px(g.text)).text_color(color::foreground()).bg(color::field()).when(off, |d| d.opacity(0.5));
            let d = edge(d, focused, bad);
            let d = d.when(select && !off, |d| d.cursor_control().hover(|s| s.bg(color::field_hover())));
            let d = d.when(!select && !off, |d| d.cursor(CursorStyle::IBeam));
            let d = if select && !off { super::focus::control(d, r, true, false, window, cx) } else { d };
            d.children(children)
                .when(select, |d| d.child(icon("chevron-down", 16., color::muted_foreground()).ml_auto()))
        })
    }
}

fn edge(d: Stateful<Div>, focused: bool, bad: bool) -> Stateful<Div> {
    let dark = crate::theme::dark();
    if bad {
        let halo = super::alpha(color::destructive(), if dark { 0.4 } else { 0.2 });
        let d = d.border_color(if dark { super::alpha(color::destructive(), 0.5) } else { color::destructive() });
        d.shadow(vec![shadow::ring(halo, 3.)])
    } else if focused { d.border_color(color::ring()).shadow(vec![shadow::ring(color::focus_ring(), 3.)]) } else { d.border_color(color::input()).shadow(shadow::xs()) }
}

#[derive(IntoElement)]
pub struct Textarea { base: Stateful<Div>, focused: bool, disabled: bool }
element!(Textarea, parent);
impl Textarea {
    pub fn new(id: impl Into<ElementId>) -> Self { Textarea { base: div().id(id), focused: false, disabled: false } }
    pub fn focused(mut self, on: bool) -> Self { self.focused = on; self }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
}
impl RenderOnce for Textarea {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (g, focused, off) = (geo(), self.focused, self.disabled);
        under(self.base, |d| {
            let d = d.min_h(px(64.)).px(px(g.area_pad)).py(px(8.)).rounded(px(g.area_r)).bg(color::field()).border_1().text_size(px(g.text)).text_color(color::foreground())
                .when(off, |d| d.opacity(0.5));
            edge(d, focused, false)
        })
    }
}

#[derive(IntoElement)]
pub struct Label { text: SharedString, muted: bool }
impl Label {
    pub fn new(text: impl Into<SharedString>) -> Self { Label { text: text.into(), muted: false } }
    pub fn muted(mut self) -> Self { self.muted = true; self }
}
impl RenderOnce for Label {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        div().flex_none().whitespace_nowrap().text_size(px(g.text))
            .when(!self.muted, |d| d.line_height(px(g.text)).text_color(color::foreground()))
            .when(self.muted, |d| d.line_height(px(super::text::primary_line())).text_color(color::muted_foreground())).child(label(self.text).optical())
    }
}
