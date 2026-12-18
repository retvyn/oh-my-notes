use super::base::{element, icon, label, under};
use super::{Pointer, color, geo, shadow};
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
    fn px(self) -> f32 { match self { ButtonSize::Default | ButtonSize::Sm | ButtonSize::Lg => geo().button_px, ButtonSize::Tool | ButtonSize::Xs => 8. } }
    fn px_icon(self) -> f32 { match self { ButtonSize::Default | ButtonSize::Lg => 8., _ => 6. } }
    fn gap(self) -> f32 { match self { ButtonSize::Default | ButtonSize::Lg => 6., _ => 4. } }
}

#[derive(IntoElement)]
pub struct Button {
    base: Stateful<Div>,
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
    dark: Option<bool>,
    pick: Option<super::focus::Pick>,
}
element!(Button, parent);

impl Button {
    pub fn new(id: impl Into<ElementId>, variant: ButtonVariant) -> Self {
        Button { base: div().id(id), variant, size: ButtonSize::Default, icon: None, editor: false, icon_end: None, label: None, selected: false, has_popup: false, disabled: false, on_wash: false, still: false, optical: false, autofocus: false, dark: None, pick: None }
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
    pub fn on_dark(mut self, dark: Option<bool>) -> Self { self.dark = dark; self }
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
    fn render_inner(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (g, dark, v, sz) = (geo(), crate::theme::dark(), self.variant, self.size);
        let placed = self.base.style().position == Some(Position::Absolute) || self.base.style().inset.top.is_some();
        let square = self.label.is_none() && self.icon_end.is_none();
        let fg = match v {
            ButtonVariant::Primary => color::primary_foreground(),
            ButtonVariant::Destructive => color::destructive(),
            ButtonVariant::Link => color::primary(),
            _ => color::foreground(),
        };
        let r = g.button_r.min(if sz == ButtonSize::Xs { 8. } else { 10. });
        let (icon_l, icon_r, label_s, disabled, selected, editor, has_popup) = (self.icon, self.icon_end, self.label, self.disabled, self.selected, self.editor, self.has_popup);
        let (still, optical, autofocus, pick) = (self.still, self.optical, self.autofocus, self.pick);
        let (ghost_hover, ghost_on) = if self.on_wash { (color::background(), color::background()) } else { super::toolbar::ghost_fills(false) };
        let id = self.base.interactivity().element_id.clone();
        let in_group = super::focus::in_group();
        let out = under(self.base, |d| {
            let d = d.flex_none().h(px(sz.h())).flex().items_center().justify_center().gap(px(sz.gap())).rounded(px(r))
                .text_size(px(if sz == ButtonSize::Xs { g.text_xs } else { g.text })).text_color(fg).whitespace_nowrap()
                .when(square, |d| d.w(px(sz.h())))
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
            } else if disabled {
                d
            } else {
                super::focus::control(d, r, v == ButtonVariant::Outline, autofocus, window, cx)
            };
            d.when_some(icon_l, |d, n| d.child(if editor { crate::editor_ui::icon(&n, sz.icon(square), fg) } else { icon(&n, sz.icon(square), fg) }))
                .when_some(label_s, |d, s| d.child(if optical { label(s).optical() } else { label(s) }))
                .when_some(icon_r, |d, n| d.child(icon(&n, sz.icon(square), fg)))
                .when(disabled, |d| d.when(!placed, |d| d.relative()).child(div().absolute().inset_0().occlude()))
        });
        match id { Some(id) if !disabled && super::focus::showing(&id, window, cx) => out.opacity(1.), _ => out }
    }
}
