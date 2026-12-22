use super::base::{element, icon, label, shift_margin, split_visual, under};
use super::{Pointer, color, concentric, geo, shadow, space};
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonVariant {
    Primary,
    Outline,
    Secondary,
    Ghost,
    Destructive,
    Link,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonSize {
    Default,
    Sm,
    Tool,
    Xs,
    Lg,
}

impl ButtonSize {
    fn h(self) -> f32 { let (g, grow) = (geo(), (super::ui_font() - 13.).max(0.) * 2.); match self { ButtonSize::Default => g.button_h, ButtonSize::Sm => g.button_sm_h, ButtonSize::Tool => g.tool_h, ButtonSize::Xs => 24. + grow, ButtonSize::Lg => 40. + grow } }
    fn icon(self, square: bool) -> f32 { match self { ButtonSize::Xs if !square => 12., _ => 16. } }
    fn px(self) -> f32 { match self { ButtonSize::Default | ButtonSize::Sm | ButtonSize::Lg => geo().button_px, ButtonSize::Tool | ButtonSize::Xs => space::S2 } }
    fn px_icon(self) -> f32 { space::S2 }
    fn gap(self) -> f32 { match self { ButtonSize::Default | ButtonSize::Lg => space::S2, _ => space::S1 } }
}

const HIT_MIN: f32 = 32.;
const BTN_GROUP: SharedString = SharedString::new_static("design-btn");

#[derive(IntoElement)]
pub struct Button {
    base: Stateful<Div>,
    children: Vec<AnyElement>,
    overlays: Vec<AnyElement>,
    variant: ButtonVariant,
    size: ButtonSize,
    icon: Option<SharedString>,
    editor: bool,
    icon_end: Option<SharedString>,
    label: Option<SharedString>,
    selected: bool,
    has_popup: bool,
    disabled: bool,
    on_wash: bool,
    still: bool,
    optical: bool,
    autofocus: bool,
    skip_tab: bool,
    dark: Option<bool>,
    pick: Option<super::focus::Pick>,
}
element!(Button);
impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) { self.children.extend(elements) }
}

impl Button {
    pub fn new(id: impl Into<ElementId>, variant: ButtonVariant) -> Self {
        Button { base: div().id(id), children: vec![], overlays: vec![], variant, size: ButtonSize::Default, icon: None, editor: false, icon_end: None, label: None, selected: false, has_popup: false, disabled: false, on_wash: false, still: false, optical: true, autofocus: false, skip_tab: false, dark: None, pick: None }
    }
    pub fn primary(id: impl Into<ElementId>) -> Self { Self::new(id, ButtonVariant::Primary) }
    pub fn outline(id: impl Into<ElementId>) -> Self { Self::new(id, ButtonVariant::Outline) }
    pub fn secondary(id: impl Into<ElementId>) -> Self { Self::new(id, ButtonVariant::Secondary) }
    pub fn ghost(id: impl Into<ElementId>) -> Self { Self::new(id, ButtonVariant::Ghost).sized(ButtonSize::Tool) }
    pub fn destructive(id: impl Into<ElementId>) -> Self { Self::new(id, ButtonVariant::Destructive) }
    pub fn link(id: impl Into<ElementId>) -> Self { Self::new(id, ButtonVariant::Link) }

    pub fn sized(mut self, s: ButtonSize) -> Self { self.size = s; self }
    pub fn variant(mut self, v: ButtonVariant) -> Self { self.variant = v; self }
    pub fn label(mut self, s: impl Into<SharedString>) -> Self { self.label = Some(s.into()); self }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self { let n = name.into(); if !n.is_empty() { self.icon = Some(n) } self }
    pub fn editor_icon(mut self, name: impl Into<SharedString>) -> Self { self.editor = true; self.icon(name) }
    pub fn icon_end(mut self, name: impl Into<SharedString>) -> Self { self.icon_end = Some(name.into()); self }
    pub fn selected(mut self, on: bool) -> Self { self.selected = on; self }
    pub fn has_popup(mut self) -> Self { self.has_popup = true; self }
    pub fn on_wash(mut self) -> Self { self.on_wash = true; self }
    pub fn still(mut self) -> Self { self.still = true; self }
    pub fn optical(mut self) -> Self { self.optical = true; self }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    pub fn autofocus(mut self) -> Self { self.autofocus = true; self }
    pub fn skip_tab(mut self) -> Self { self.skip_tab = true; self }
    pub fn on_dark(mut self, dark: Option<bool>) -> Self { self.dark = dark; self }
    pub fn overlay_child(mut self, el: impl IntoElement) -> Self { self.overlays.push(el.into_any_element()); self }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let f: super::focus::Pick = std::rc::Rc::new(f);
        let g = f.clone();
        self.base = self.base.on_click(move |ev, window, cx| g(ev, window, cx));
        self.pick = Some(f);
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        match self.dark {
            Some(dark) => crate::theme::with_dark(dark, || self.render_inner(window, cx)),
            None => self.render_inner(window, cx),
        }
    }
}

impl Button {
    fn is_square(&self) -> bool { self.label.is_none() && self.icon_end.is_none() && self.children.is_empty() }

    fn render_inner(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (g, dark, v, sz) = (geo(), crate::theme::dark(), self.variant, self.size);
        let in_bar = super::toolbar::in_toolbar();
        let placed = self.base.style().position == Some(Position::Absolute) || self.base.style().inset.top.is_some();
        let fixed_size = matches!(self.base.style().size.width, Some(Length::Definite(DefiniteLength::Absolute(_))))
            || matches!(self.base.style().size.height, Some(Length::Definite(DefiniteLength::Absolute(_))));
        let square = self.is_square();
        let fg = match v {
            ButtonVariant::Primary => color::primary_foreground(),
            ButtonVariant::Destructive => color::destructive(),
            ButtonVariant::Link => color::primary(),
            _ => color::foreground(),
        };
        let r = if in_bar { concentric(g.menu_r, super::toolbar::TOOLBAR_PAD) } else { g.button_r.min(if sz == ButtonSize::Xs { 8. } else { 10. }) };
        let h = sz.h();
        let ey = ((HIT_MIN - h) / 2.).max(0.);
        let ex = (if square { ey } else { 0. }).max(if in_bar { super::toolbar::TOOLBAR_GAP / 2. } else { 0. });
        let use_apron = !self.disabled && !placed && !fixed_size && (ex > 0. || ey > 0.);
        let (icon_l, icon_r, label_s, disabled, selected, editor, has_popup, extra, overlays) = (self.icon, self.icon_end, self.label, self.disabled, self.selected, self.editor, self.has_popup, self.children, self.overlays);
        let (still, optical, autofocus, skip_tab, pick) = (self.still, self.optical, self.autofocus, self.skip_tab, self.pick);
        let (ghost_hover, ghost_on) = if self.on_wash { (color::background(), color::background()) } else { super::toolbar::ghost_fills(false) };
        let id = self.base.interactivity().element_id.clone();
        let in_group = super::focus::in_group();
        let out = if use_apron {
            let mut caller = std::mem::take(self.base.style());
            let fill_w = caller.size.width.is_some() || caller.flex_grow.is_some();
            let visual_caller = split_visual(&mut caller);
            shift_margin(&mut caller.margin, ex, ey);
            let (base, focused) = if in_group {
                super::focus::member_state(self.base, r, selected, disabled, pick, false, window, cx)
            } else if skip_tab {
                (self.base, false)
            } else {
                super::focus::control_state(self.base, r, v == ButtonVariant::Outline, autofocus, false, window, cx)
            };
            let mut base = base.flex_none().flex().items_center().justify_center().px(px(ex)).py(px(ey)).cursor_control().group(BTN_GROUP)
                .when(!has_popup, |d| d.relative().active(|s| s.top(px(1.))));
            base.style().refine(&caller);
            let mut face = div().relative().flex_none().when(fill_w, |d| d.w_full()).h(px(h)).flex().items_center().justify_center().gap(px(sz.gap())).rounded(px(r))
                .text_size(px(if sz == ButtonSize::Xs { g.text_xs } else { g.text })).text_color(fg).whitespace_nowrap()
                .when(square && !fill_w, |d| d.w(px(h)))
                .when(!square, |d| d.pl(px(if icon_l.is_some() { sz.px_icon() } else { sz.px() })).pr(px(if icon_r.is_some() { sz.px_icon() } else { sz.px() })));
            face = match v {
                ButtonVariant::Primary => face.bg(color::primary()).group_hover(BTN_GROUP, |s| s.bg(color::primary_hover())),
                ButtonVariant::Outline => face.border_1().border_color(if focused { color::ring() } else if dark { color::input() } else { color::border() })
                    .bg(if selected { color::muted() } else if dark { color::field() } else { color::background() }).shadow(shadow::xs())
                    .when(!still, |d| d.group_hover(BTN_GROUP, move |s| s.bg(if dark { color::field_hover() } else { color::muted() }))),
                ButtonVariant::Secondary => face.bg(color::secondary()).group_hover(BTN_GROUP, |s| s.bg(color::secondary_hover())),
                ButtonVariant::Ghost => face.when(selected, |d| d.bg(ghost_on))
                    .group_hover(BTN_GROUP, move |s| s.bg(if selected { ghost_on } else { ghost_hover })),
                ButtonVariant::Destructive => face.bg(color::destructive_soft()).group_hover(BTN_GROUP, |s| s.bg(color::destructive_hover())),
                ButtonVariant::Link => face.group_hover(BTN_GROUP, |s| s.underline()),
            };
            face = face
                .when_some(icon_l, |d, n| d.child(if editor { crate::editor_ui::icon(&n, sz.icon(square), fg) } else { icon(&n, sz.icon(square), fg) }))
                .when_some(label_s, |d, s| d.child(if optical { label(s).optical() } else { label(s) }))
                .when_some(icon_r, |d, n| d.child(icon(&n, sz.icon(square), fg)))
                .children(extra)
                .children(overlays)
                .when(focused, |d| d.child(super::focus::ring(r)));
            face.style().refine(&visual_caller);
            base.child(face)
        } else {
            under(self.base, |d| {
                let d = d.flex_none().h(px(h)).flex().items_center().justify_center().gap(px(sz.gap())).rounded(px(r))
                    .text_size(px(if sz == ButtonSize::Xs { g.text_xs } else { g.text })).text_color(fg).whitespace_nowrap()
                    .when(square, |d| d.w(px(h)))
                    .when(!square, |d| d.pl(px(if icon_l.is_some() { sz.px_icon() } else { sz.px() })).pr(px(if icon_r.is_some() { sz.px_icon() } else { sz.px() })))
                    .when(!disabled, |d| d.cursor_control()).when(disabled, |d| d.opacity(0.5));
                let d = match v {
                    ButtonVariant::Primary => d.bg(color::primary()).when(!disabled, |d| d.hover(|s| s.bg(color::primary_hover()))),
                    ButtonVariant::Outline => d.border_1().border_color(if dark { color::input() } else { color::border() })
                        .bg(if selected { color::muted() } else if dark { color::field() } else { color::background() }).shadow(shadow::xs())
                        .when(!disabled && !still, |d| d.hover(|s| s.bg(if dark { color::field_hover() } else { color::muted() }))),
                    ButtonVariant::Secondary => d.bg(color::secondary()).when(!disabled, |d| d.hover(|s| s.bg(color::secondary_hover()))),
                    ButtonVariant::Ghost => d.when(selected, |d| d.bg(ghost_on))
                        .when(!disabled, |d| d.hover(move |s| s.bg(if selected { ghost_on } else { ghost_hover }))),
                    ButtonVariant::Destructive => d.bg(color::destructive_soft()).when(!disabled, |d| d.hover(|s| s.bg(color::destructive_hover()))),
                    ButtonVariant::Link => d.when(!disabled, |d| d.hover(|s| s.underline())),
                };
                let d = d.when(!disabled && !has_popup && !placed, |d| d.relative().active(|s| s.top(px(1.))));
                let d = if in_group {
                    let ringed = !disabled && v == ButtonVariant::Outline && id.as_ref().is_some_and(|id| super::focus::showing(id, window, cx));
                    super::focus::member(d, r, selected, disabled, pick, window, cx).when(ringed, |d| d.border_color(color::ring()))
                } else if disabled || skip_tab {
                    d
                } else {
                    super::focus::control(d, r, v == ButtonVariant::Outline, autofocus, window, cx)
                };
                let has_overlays = !overlays.is_empty();
                d.when_some(icon_l, |d, n| d.child(if editor { crate::editor_ui::icon(&n, sz.icon(square), fg) } else { icon(&n, sz.icon(square), fg) }))
                    .when_some(label_s, |d, s| d.child(if optical { label(s).optical() } else { label(s) }))
                    .when_some(icon_r, |d, n| d.child(icon(&n, sz.icon(square), fg)))
                    .children(extra)
                    .when(has_overlays && !placed, |d| d.relative())
                    .children(overlays)
                    .when(disabled, |d| d.when(!placed, |d| d.relative()).child(div().absolute().inset_0().block_mouse_except_scroll()))
            })
        };
        match id { Some(id) if !disabled && super::focus::showing(&id, window, cx) => out.opacity(1.), _ => out }
    }
}

#[cfg(test)]
mod tests {
    use super::Button;
    use gpui::{ParentElement, div};

    #[test]
    fn overlay_child_preserves_square_icon_button() {
        let icon_only = Button::ghost("b-sq").icon("plus").overlay_child(div());
        assert!(icon_only.is_square());
        let with_child = Button::ghost("b-ch").icon("plus").child(div());
        assert!(!with_child.is_square());
        let with_label = Button::ghost("b-lb").icon("plus").label("Add").overlay_child(div());
        assert!(!with_label.is_square());
    }
}
