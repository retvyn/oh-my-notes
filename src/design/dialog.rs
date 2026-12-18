use super::base::{element, under};
use super::{color, geo, shadow};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::atomic::{AtomicU32, Ordering};

pub fn scrim() -> Div { div().absolute().inset_0().bg(color::overlay()).flex().items_center().justify_center().occlude().pb(px(f32::from_bits(KEYBOARD.load(Ordering::Relaxed)))) }

static KEYBOARD: AtomicU32 = AtomicU32::new(0);
pub fn set_keyboard(h: f32) { KEYBOARD.store(h.max(0.).to_bits(), Ordering::Relaxed) }

#[derive(IntoElement)]
pub struct Dialog {
    base: Stateful<Div>, title: Option<SharedString>, description: Option<SharedString>, footer: Option<AnyElement>, children: Vec<AnyElement>,
    close: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    escape: Option<Box<dyn Fn(&mut Window, &mut App)>>,
    enter: Option<Box<dyn Fn(&mut Window, &mut App)>>,
    alert: bool,
}
element!(Dialog);
impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) { self.children.extend(elements) }
}
impl Dialog {
    pub fn new(id: impl Into<ElementId>) -> Self { Dialog { base: div().id(id), title: None, description: None, footer: None, children: vec![], close: None, escape: None, enter: None, alert: false } }
    pub fn alert(id: impl Into<ElementId>) -> Self { let mut d = Self::new(id); d.alert = true; d }
    pub fn title(mut self, s: impl Into<SharedString>) -> Self { self.title = Some(s.into()); self }
    pub fn description(mut self, s: impl Into<SharedString>) -> Self { self.description = Some(s.into()); self }
    pub fn footer(mut self, el: impl IntoElement) -> Self { self.footer = Some(el.into_any_element()); self }
    pub fn closable(mut self, on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self { self.close = Some(Box::new(on_close)); self }
    pub fn keys(mut self, focus: &DialogFocus, escape: impl Fn(&mut Window, &mut App) + 'static, enter: Option<impl Fn(&mut Window, &mut App) + 'static>) -> Self {
        self.base = super::focus::trap(self.base, &focus.handle).key_context("Dialog");
        self.escape = Some(Box::new(escape));
        self.enter = enter.map(|f| Box::new(f) as Box<dyn Fn(&mut Window, &mut App)>);
        self
    }
}

pub type DialogFocus = super::focus::Scope;

fn close_button(on_close: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>) -> impl IntoElement {
    super::Button::ghost("dialog-close").sized(super::ButtonSize::Sm).icon("x").absolute().top(px(16.)).right(px(16.))
        .on_click(move |e, window, cx| on_close(e, window, cx))
}
impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let room = (f32::from(window.viewport_size().width) - 32.).max(0.);
        let Dialog { base, title, description, footer, children, close, escape, enter, alert } = self;
        let close = close.filter(|_| !alert);
        let line = super::text::primary_line();
        let (title_size, title_line) = if alert { (g.text + 5., g.text + 13.) } else { (g.text + 3., g.text + 9.) };
        let header = (title.is_some() || description.is_some()).then(|| div().flex().flex_col().gap(px(if alert { 6. } else { 8. }))
            .when_some(title, |d, t| d.child(div().text_size(px(title_size)).line_height(px(title_line)).font_weight(FontWeight::SEMIBOLD).text_color(color::foreground()).child(crate::ui::ui_para(t))))
            .when_some(description, |d, t| d.child(div().text_size(px(g.text)).line_height(px(line)).text_color(color::muted_foreground()).child(crate::ui::ui_para(t)))));
        let d = under(base, |d| {
            d.occlude().w(px(if alert { 512. } else { 448. })).max_w(px(room)).bg(color::popover()).rounded(px(g.dialog_r)).shadow(shadow::dialog()).p(px(g.dialog_pad)).flex().flex_col().gap(px(g.dialog_gap))
                .font_family(crate::theme::ui_family()).text_size(px(g.text)).line_height(px(line)).text_color(color::foreground())
                .children(header).children(children).children(footer)
                .when_some(close, |d, f| d.relative().child(close_button(f)))
                .when(escape.is_some() || enter.is_some(), |d| d.on_key_down(move |e, window, cx| {
                    let f = match e.keystroke.key.as_str() { "escape" => escape.as_ref(), "enter" if !e.keystroke.modifiers.modified() && !super::focus::on_button(window) => enter.as_ref(), _ => None };
                    if let Some(f) = f { cx.stop_propagation(); f(window, cx); }
                }))
        });
        super::base::Raised(d.into_any_element())
    }
}
