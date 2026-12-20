use super::base::{element, label, under};
use super::{color, geo, shadow, space};
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(IntoElement)]
pub struct Card { base: Stateful<Div> }
element!(Card, parent);
impl Card {
    pub fn new(id: impl Into<ElementId>) -> Self { Card { base: div().id(id) } }
}
impl RenderOnce for Card {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let d = under(self.base, |d| d.bg(color::card()).rounded(px(g.card_r)).shadow(shadow::frame()).flex().flex_col()
            .text_size(px(g.text)).text_color(color::foreground()));
        super::base::Raised(d.into_any_element())
    }
}

#[derive(IntoElement)]
pub struct Separator { base: Div, vertical: bool }
impl Styled for Separator { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }
impl Default for Separator { fn default() -> Self { Self::new() } }
impl Separator {
    pub fn new() -> Self { Separator { base: div(), vertical: false } }
    pub fn vertical(mut self) -> Self { self.vertical = true; self }
}
impl RenderOnce for Separator {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d.flex_none().bg(color::border()).when(self.vertical, |d| d.w(px(1.)).h_full()).when(!self.vertical, |d| d.h(px(1.)).w_full());
        d.style().refine(&caller);
        d
    }
}

#[derive(IntoElement)]
pub struct Item { base: Div, title: SharedString, description: Option<SharedString>, actions: Vec<AnyElement> }
impl Styled for Item { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }
impl ParentElement for Item { fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) { self.actions.extend(elements) } }
impl Item {
    pub fn new(title: impl Into<SharedString>) -> Self { Item { base: div(), title: title.into(), description: None, actions: vec![] } }
    pub fn description(mut self, s: Option<impl Into<SharedString>>) -> Self { self.description = s.map(Into::into); self }
}
impl RenderOnce for Item {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let (title_px, title_lh, desc_px, desc_lh) = (g.text, super::text::primary_line(), g.text_xs, super::text::secondary_line());
        let Item { base: mut d, title, description, actions } = self;
        let caller = std::mem::take(d.style());
        let mut d = d.w_full().px(px(g.item_px)).py(px(g.item_py)).flex().flex_wrap().items_center().justify_between().gap_x(px(space::S4)).gap_y(px(space::S2))
            .child(div().flex_grow(1.).flex_shrink(1.).flex_basis(px(200.)).min_w_0().flex().flex_col().gap(px(space::S1))
                .child(div().text_size(px(title_px)).line_height(px(title_lh)).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(label(title).optical()))
                .when_some(description, |d, s| d.child(div().text_size(px(desc_px)).line_height(px(desc_lh)).text_color(color::muted_foreground()).child(crate::ui::ui_para(s)))))
            .child(div().flex_none().max_w_full().flex().items_center().gap(px(space::S2)).children(actions));
        d.style().refine(&caller);
        d
    }
}
