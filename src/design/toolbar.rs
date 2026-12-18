use super::base::{element, icon, label, under};
use super::{Pointer, color, geo, shadow};
use gpui::prelude::FluentBuilder;
use gpui::*;

pub const TOOLBAR_PAD: f32 = 4.;
pub const TOOLBAR_GAP: f32 = 4.;
pub const TOOLBAR_H: f32 = 32. + 2. * TOOLBAR_PAD;
pub mod w {
    pub const TOGGLE: f32 = 10. + 16. + 10.;
    pub const BUTTON: f32 = 32.;
    pub const DROPDOWN: f32 = 6. + 16. + 4. + 16. + 6.;
    pub const SPLIT: f32 = 2. * BUTTON;
    pub const SEPARATOR: f32 = 1.;
}

pub fn toolbar_layout(widths: &[f32]) -> (Vec<f32>, f32) {
    let mut x = TOOLBAR_PAD;
    let mut at = Vec::with_capacity(widths.len());
    for (i, w) in widths.iter().enumerate() {
        if i > 0 { x += TOOLBAR_GAP }
        at.push(x);
        x += w;
    }
    (at, x + TOOLBAR_PAD)
}

pub(crate) fn ghost_fills(toggle: bool) -> (Hsla, Hsla) {
    let dark = crate::theme::dark();
    if dark && super::base::raised() { (color::accent_hover(), color::accent()) }
    else { (if dark && !toggle { color::muted_half() } else { color::muted() }, color::muted()) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToggleSize {
    Default,
    Sm,
    Lg,
}

#[derive(IntoElement)]
pub struct Toggle {
    base: Stateful<Div>,
    size: ToggleSize,
    outline: bool,
    pressed: bool,
    disabled: bool,
    icon: Option<(SharedString, bool)>,
    label: Option<SharedString>,
    member: Option<Option<super::focus::Pick>>,
}
element!(Toggle, parent);

impl Toggle {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Toggle { base: div().id(id), size: ToggleSize::Sm, outline: false, pressed: false, disabled: false, icon: None, label: None, member: None }
    }
    pub fn sized(mut self, s: ToggleSize) -> Self { self.size = s; self }
    pub fn outline(mut self) -> Self { self.outline = true; self }
    pub fn pressed(mut self, on: bool) -> Self { self.pressed = on; self }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self { self.icon = Some((name.into(), false)); self }
    pub fn editor_icon(mut self, name: impl Into<SharedString>) -> Self { self.icon = Some((name.into(), true)); self }
    pub fn label(mut self, s: impl Into<SharedString>) -> Self { self.label = Some(s.into()); self }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let g = geo();
        let grow = (super::ui_font() - 13.).max(0.) * 2.;
        let h = match self.size { ToggleSize::Default => g.button_h, ToggleSize::Sm => g.button_sm_h, ToggleSize::Lg => 40. + grow };
        let (hover, on) = ghost_fills(true);
        let (pressed, disabled, outline, ic, lab, member) = (self.pressed, self.disabled, self.outline, self.icon, self.label, self.member);
        let pl = if ic.is_some() && lab.is_some() { if self.size == ToggleSize::Sm { 6. } else { 8. } } else { 10. };
        let fg = color::foreground();
        under(self.base, |d| {
            let mut d = d.flex_none().h(px(h)).min_w(px(h)).pl(px(pl)).pr(px(10.)).flex().items_center().justify_center().gap(px(4.))
                .rounded(px(g.button_r)).text_size(px(g.text)).text_color(fg).whitespace_nowrap()
                .when(outline, |d| d.border_1().border_color(color::input()).shadow(shadow::xs()).when(!crate::theme::dark(), |d| d.bg(color::background())))
                .when(pressed, |d| d.bg(on))
                .when(!disabled, |d| d.cursor_control().hover(move |s| s.bg(if pressed { on } else { hover })))
                .when(disabled, |d| d.opacity(0.5))
                .when_some(ic, |d, (n, ed)| d.child(if ed { crate::editor_ui::icon(&n, 16., fg) } else { icon(&n, 16., fg) }))
                .when_some(lab, |d, s| d.child(label(s)));
            match member {
                _ if disabled && member.is_none() => d,
                Some(pick) => {
                    let ringed = outline && d.interactivity().element_id.clone().is_some_and(|id| super::focus::showing(&id, window, cx));
                    super::focus::member(d, g.button_r, pressed, disabled, pick, window, cx).when(ringed, |d| d.border_color(color::ring()))
                }
                None => super::focus::control(d, g.button_r, outline, false, window, cx),
            }
        })
    }
}

#[derive(IntoElement)]
pub struct ToggleGroup { base: Stateful<Div>, items: Vec<Toggle>, spacing: f32, on_move: Option<std::rc::Rc<dyn Fn(usize, &mut Window, &mut App)>> }
element!(ToggleGroup);

impl ToggleGroup {
    pub fn new(id: impl Into<ElementId>) -> Self { ToggleGroup { base: div().id(id), items: vec![], spacing: TOOLBAR_GAP, on_move: None } }
    pub fn spacing(mut self, s: f32) -> Self { self.spacing = s; self }
    pub fn child(mut self, t: Toggle) -> Self { self.items.push(t); self }
    pub fn children(mut self, t: impl IntoIterator<Item = Toggle>) -> Self { self.items.extend(t); self }
    pub fn on_move(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self { self.on_move = Some(std::rc::Rc::new(f)); self }
}

impl RenderOnce for ToggleGroup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let ToggleGroup { mut base, items, spacing, on_move } = self;
        let id = base.interactivity().element_id.clone().unwrap_or_else(|| "toggle-group".into());
        let n = items.len();
        let joined = spacing == 0.;
        let picks = on_move.is_some();
        let kids: Vec<AnyElement> = items.into_iter().enumerate().map(|(i, mut t)| {
            let pick: Option<super::focus::Pick> = on_move.clone().map(|f| std::rc::Rc::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| f(i, window, cx)) as super::focus::Pick);
            t.member = Some(pick);
            if joined && i > 0 { t = t.rounded_l(px(0.)); t.style().border_widths.left = Some(px(0.).into()); }
            if joined && i + 1 < n { t = t.rounded_r(px(0.)); }
            t.into_any_element()
        }).collect();
        let row = under(base, |d| d.flex().flex_none().when(joined, |d| d.items_stretch()).when(!joined, |d| d.items_center().gap(px(spacing))).children(kids));
        let group = super::focus::Roving::new((id, "roving"), row);
        if picks { group.picks() } else { group }
    }
}

#[derive(IntoElement)]
pub struct ButtonGroup { base: Div, items: Vec<Box<dyn FnOnce(bool, bool) -> AnyElement>> }

impl Styled for ButtonGroup { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }

impl ButtonGroup {
    pub fn new() -> Self { ButtonGroup { base: div(), items: vec![] } }
    pub fn child<E: Styled + IntoElement + 'static>(mut self, e: E) -> Self {
        self.items.push(Box::new(move |first, last| {
            let mut e = e;
            if !first { e = e.rounded_l(px(0.)); e.style().border_widths.left = Some(px(0.).into()); }
            if !last { e = e.rounded_r(px(0.)); }
            e.into_any_element()
        }));
        self
    }
}

impl RenderOnce for ButtonGroup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let n = self.items.len();
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d.flex().flex_none().items_stretch();
        d.style().refine(&caller);
        d.children(self.items.into_iter().enumerate().map(|(i, f)| f(i == 0, i + 1 == n)))
    }
}

#[derive(IntoElement)]
pub struct ButtonGroupSeparator { base: Div }
impl Styled for ButtonGroupSeparator { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }
impl ButtonGroupSeparator { pub fn new() -> Self { ButtonGroupSeparator { base: div() } } }
impl RenderOnce for ButtonGroupSeparator {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d.flex_none().w(px(w::SEPARATOR)).self_stretch().my(px(1.)).bg(color::input());
        d.style().refine(&caller);
        d
    }
}

#[derive(IntoElement)]
pub struct Toolbar { pop: super::Popover, items: Vec<AnyElement>, over: Vec<AnyElement> }

impl Toolbar {
    pub fn new(id: impl Into<ElementId>) -> Self { Toolbar { pop: super::Popover::new(id), items: vec![], over: vec![] } }
    pub fn overlay(mut self, e: impl IntoElement) -> Self { self.over.push(e.into_any_element()); self }
    pub fn overlays(mut self, e: impl IntoIterator<Item = impl IntoElement>) -> Self { self.over.extend(e.into_iter().map(|e| e.into_any_element())); self }
}
impl ParentElement for Toolbar { fn extend(&mut self, e: impl IntoIterator<Item = AnyElement>) { self.items.extend(e) } }
impl Styled for Toolbar { fn style(&mut self) -> &mut StyleRefinement { self.pop.style() } }
impl InteractiveElement for Toolbar { fn interactivity(&mut self) -> &mut Interactivity { self.pop.interactivity() } }
impl StatefulInteractiveElement for Toolbar {}

impl RenderOnce for Toolbar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.pop.relative().p(px(TOOLBAR_PAD))
            .child(div().h(px(TOOLBAR_H - 2. * TOOLBAR_PAD)).flex().items_center().gap(px(TOOLBAR_GAP)).children(self.items))
            .children(self.over)
    }
}

pub fn block_handle(key: u64, glyph: Option<Svg>, w: f32, open: bool) -> Stateful<Div> {
    let add = glyph.is_none();
    let seg = |k: u64, w: f32| {
        super::Button::outline(("handle-seg", key * 2 + k)).px(px(0.)).gap(px(0.))
            .sized(super::ButtonSize::Xs)
            .selected(open)
            .w(px(w))
            .h(px(HANDLE_H))
            .top(px(0.))
            .cursor(if add { super::CONTROL_CURSOR } else { CursorStyle::OpenHand })
            .still()
    };
    let d = div().id(("handle", key)).occlude().flex();
    if w < HANDLE_GLYPH_W && glyph.is_some() {
        return d.child(seg(0, w).child(crate::editor_ui::icon("grip-vertical", 12., color::muted_foreground())));
    }
    match glyph {
        None => d.child(seg(0, w).child(icon("plus", 12., color::foreground()))),
        Some(g) => d.child(seg(0, w)
            .child(div().flex_none().w(px(HANDLE_GLYPH_W)).h_full().flex().items_center().justify_center().child(g))
            .child(div().flex_1().h_full().flex().items_center().justify_center().child(crate::editor_ui::icon("grip-vertical", 12., color::muted_foreground())))),
    }
}
pub const HANDLE_H: f32 = 26.;
pub const HANDLE_NARROW_W: f32 = 20.;
const HANDLE_GLYPH_W: f32 = 24.;
