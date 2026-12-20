use super::base::{element, icon, label, under};
use super::{Pointer, color, concentric, geo, motion, shadow, space};
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(IntoElement)]
pub struct Checkbox { base: Div, on: bool, partial: bool, disabled: bool }
impl Styled for Checkbox { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }
impl Checkbox {
    pub fn new(on: bool) -> Self { Checkbox { base: div(), on, partial: false, disabled: false } }
    pub fn partial(mut self, on: bool) -> Self { self.partial = on; self }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
}
impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let d = d.size(px(g.checkbox)).flex_none().flex().items_center().justify_center().rounded(px(g.checkbox_r)).border_1().when(self.disabled, |d| d.opacity(0.5));
        let mut d = if self.on { d.border_color(gpui::transparent_black()).bg(color::primary()).child(icon("todo-check", 14., color::primary_foreground())) }
            else if self.partial { d.border_color(gpui::transparent_black()).bg(color::primary()).child(div().w(px(8.)).h(px(2.)).rounded(px(1.)).bg(color::primary_foreground())) }
            else { d.border_color(color::input()).bg(color::field()).shadow(shadow::xs()) };
        d.style().refine(&caller);
        d
    }
}

#[derive(IntoElement)]
pub struct Switch { base: Div, on: bool, disabled: bool, key: Option<ElementId> }
impl Styled for Switch { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }
impl Switch {
    pub fn new(on: bool) -> Self { Switch { base: div(), on, disabled: false, key: None } }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    pub fn keyed(mut self, key: impl Into<ElementId>) -> Self { self.key = Some(key.into()); self }
}

const SLIDE: std::time::Duration = motion::FAST;

fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (a.into(), b.into());
    Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }.into()
}
impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (g, dark, on) = (geo(), crate::theme::dark(), self.on);
        let thumb_of = |on: bool| if !dark { color::popover() } else if on { color::primary_foreground() } else { color::foreground() };
        let track_of = |on: bool| if on { color::primary() } else { color::switch_off() };
        let t = match self.key {
            Some(_) if motion::reduced(cx) => if on { 1. } else { 0. },
            Some(key) => {
                let st = window.use_keyed_state((key, "switch"), cx, |_, _| (on, None::<web_time::Instant>));
                let (was, at) = *st.read(cx);
                let at = if was != on { let now = web_time::Instant::now(); st.update(cx, |s, _| *s = (on, Some(now))); Some(now) } else { at };
                let k = at.map_or(1., |at| (at.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.));
                if k < 1. { window.request_animation_frame(); }
                let e = motion::fast_out(k);
                if on { e } else { 1. - e }
            }
            None => if on { 1. } else { 0. },
        };
        let travel = g.switch_w - 2. - g.thumb;
        let h = track_h(g.switch_h, g.thumb, window.scale_factor());
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d.flex_none().w(px(g.switch_w)).h(px(h)).px(px(1.)).rounded_full().flex().items_center()
            .bg(mix(track_of(false), track_of(true), t)).shadow(shadow::xs()).when(self.disabled, |d| d.opacity(0.5))
            .child(div().ml(px(travel * t)).size(px(g.thumb)).rounded_full().bg(mix(thumb_of(false), thumb_of(true), t)));
        d.style().refine(&caller);
        d
    }
}

fn track_h(nominal: f32, thumb: f32, s: f32) -> f32 {
    let clear = ((nominal - thumb) / 2. * s).round().max(1.);
    ((thumb * s).round() + 2. * clear) / s
}

#[derive(IntoElement)]
pub struct Segmented { base: Div, name: Option<ElementId> }
impl Styled for Segmented { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }
impl ParentElement for Segmented { fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) { self.base.extend(elements) } }
impl Default for Segmented { fn default() -> Self { Self::new() } }
impl Segmented {
    pub fn new() -> Self { Segmented { base: div(), name: None } }
    pub fn named(mut self, id: impl Into<ElementId>) -> Self { self.name = Some(id.into()); self }
}
impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d.flex_none().h(px(g.seg_h)).p(px(g.seg_pad)).rounded(px(g.seg_r)).bg(color::muted()).flex().items_center();
        d.style().refine(&caller);
        match self.name { Some(id) => super::focus::Roving::new(id, d).picks().into_any_element(), None => d.into_any_element() }
    }
}

#[derive(IntoElement)]
pub struct Segment { base: Stateful<Div>, label: SharedString, icon: Option<SharedString>, selected: bool, disabled: bool, pick: Option<super::focus::Pick> }
element!(Segment);
impl Segment {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self { Segment { base: div().id(id), label: label.into(), icon: None, selected: false, disabled: false, pick: None } }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let f: super::focus::Pick = std::rc::Rc::new(f);
        let g = f.clone();
        self.base = self.base.on_click(move |ev, window, cx| g(ev, window, cx));
        self.pick = Some(f);
        self
    }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self { self.icon = Some(name.into()); self }
    pub fn selected(mut self, on: bool) -> Self { self.selected = on; self }
}
impl RenderOnce for Segment {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (g, on, t, ic, off, dark) = (geo(), self.selected, self.label, self.icon, self.disabled, crate::theme::dark());
        let fg = if on { color::foreground() } else if dark { color::muted_foreground() } else { super::alpha(color::foreground(), 0.6) };
        let r = concentric(g.seg_r, g.seg_pad);
        let pick = self.pick;
        under(self.base, |d| {
            let d = super::focus::member(d, r, on, off, pick, window, cx);
            let d = d.flex_1().h(px(g.seg_h - 2. * g.seg_pad)).px(px(space::S2)).flex().items_center().justify_center().gap(px(space::S1)).rounded(px(r)).border_1().border_color(gpui::transparent_black())
                .whitespace_nowrap().text_size(px(g.text)).text_color(fg).when(off, |d| d.opacity(0.5)).when(!off, |d| d.cursor_control())
                .when_some(ic, |d, n| d.child(icon(&n, 16., fg))).when(!t.is_empty(), |d| d.child(label(t).optical()));
            if !on { return d.when(!off, |d| d.hover(|s| s.text_color(color::foreground()))) }
            if dark { d.bg(super::alpha(color::input(), 0.3)).border_color(color::input()).shadow(shadow::sm()) } else { d.bg(color::background()).shadow(shadow::sm()) }
        })
    }
}

#[derive(IntoElement)]
pub struct Radio { base: Div, on: bool, disabled: bool }
impl Styled for Radio { fn style(&mut self) -> &mut StyleRefinement { self.base.style() } }
impl Radio {
    pub fn new(on: bool) -> Self { Radio { base: div(), on, disabled: false } }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
}
impl RenderOnce for Radio {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let mut d = self.base;
        let caller = std::mem::take(d.style());
        let mut d = d.size(px(g.checkbox)).flex_none().flex().items_center().justify_center().rounded_full().border_1()
            .bg(if self.on { color::primary() } else { color::field() }).border_color(if self.on { color::primary() } else { color::input() }).when(self.disabled, |d| d.opacity(0.5))
            .when(self.on, |d| d.child(div().size(px(8.)).rounded_full().bg(color::primary_foreground())));
        d.style().refine(&caller);
        d
    }
}

#[derive(IntoElement)]
pub struct Swatch { base: Stateful<Div>, fill: Hsla, size: f32, picked: bool, focus: Option<(FocusHandle, bool)>, children: Vec<AnyElement> }
element!(Swatch);
impl ParentElement for Swatch {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) { self.children.extend(elements) }
}
impl Swatch {
    pub fn new(id: impl Into<ElementId>, fill: Hsla) -> Self { Swatch { base: div().id(id), fill, size: 22., picked: false, focus: None, children: vec![] } }
    pub fn sized(mut self, s: f32) -> Self { self.size = s; self }
    pub fn selected(mut self, on: bool) -> Self { self.picked = on; self }
    pub fn focus(mut self, handle: &FocusHandle, tab_stop: bool) -> Self { self.focus = Some((handle.clone(), tab_stop)); self }
}
impl RenderOnce for Swatch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (fill, size, picked, focus, children) = (self.fill, self.size, self.picked, self.focus, self.children);
        let r = geo().menu_row_r;
        let pad = ((32. - size) / 2.).max(0.);
        under(self.base, |d| {
            let (d, focused) = match focus {
                Some((h, stop)) => super::focus::control_with_state(d, h.tab_stop(stop), r, false, false, false, window),
                None => super::focus::control_state(d, r, false, false, false, window, cx),
            };
            let chip = div().relative().size(px(size)).flex().items_center().justify_center().rounded(px(r)).bg(fill)
                .border_1().border_color(color::border())
                .when(picked, |d| d.shadow(vec![shadow::ring(color::ring(), 2.)]))
                .children(children)
                .when(focused, |d| d.child(super::focus::ring(r)));
            d.flex_none().flex().items_center().justify_center().cursor_control()
                .when(pad > 0., |d| d.p(px(pad)).m(px(-pad)))
                .child(chip)
        })
    }
}

#[derive(Clone, Default)]
struct SliderDrag {
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    dragging: std::rc::Rc<std::cell::Cell<bool>>,
    last: std::rc::Rc<std::cell::Cell<f32>>,
}

#[derive(IntoElement)]
pub struct Slider {
    base: Stateful<Div>,
    value: f32,
    mixed: bool,
    disabled: bool,
    ticks: Vec<f32>,
    snap: f32,
    key_step: Option<f32>,
    keys: Option<(f32, SliderChange)>,
    on_change: Option<SliderChange>,
    on_change_end: Option<SliderChange>,
}
pub type SliderChange = std::rc::Rc<dyn Fn(f32, &mut Window, &mut App)>;
element!(Slider);
impl Slider {
    pub fn new(id: impl Into<ElementId>, value: f32) -> Self {
        Slider {
            base: div().id(id),
            value: if value.is_finite() { value.clamp(0., 1.) } else { 0. },
            mixed: false,
            disabled: false,
            ticks: Vec::new(),
            snap: 0.,
            key_step: None,
            keys: None,
            on_change: None,
            on_change_end: None,
        }
    }
    pub fn mixed(mut self, on: bool) -> Self { self.mixed = on; self }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    pub fn ticks(mut self, ticks: &[f32]) -> Self {
        self.ticks = ticks.iter().copied().filter(|t| t.is_finite()).map(|t| t.clamp(0., 1.)).collect();
        self
    }
    pub fn snap(mut self, radius: f32) -> Self {
        self.snap = if radius.is_finite() { radius.clamp(0., 0.25) } else { 0. };
        self
    }
    pub fn step(mut self, step: f32) -> Self {
        if step.is_finite() && step > 0. { self.key_step = Some(step); }
        self
    }
    pub fn keys(mut self, step: f32, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self { self.keys = Some((step, std::rc::Rc::new(f))); self }
    pub fn on_change(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self { self.on_change = Some(std::rc::Rc::new(f)); self }
    pub fn on_change_end(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self { self.on_change_end = Some(std::rc::Rc::new(f)); self }
}

pub fn slider_value_for_x(x: Pixels, bounds: Bounds<Pixels>, ticks: &[f32], snap: f32, free: bool) -> f32 {
    let span = (f32::from(bounds.size.width) - SLIDER_THUMB).max(1.);
    let raw = ((f32::from(x - bounds.left()) - SLIDER_THUMB / 2.) / span).clamp(0., 1.);
    if free || snap <= 0. || ticks.is_empty() { return raw; }
    let mut best = None::<(f32, f32)>;
    for &tick in ticks {
        let t = tick.clamp(0., 1.);
        let d = (raw - t).abs();
        if d <= snap && best.is_none_or(|(_, bd)| d < bd) { best = Some((t, d)); }
    }
    best.map_or(raw, |(t, _)| t)
}

#[cfg(test)]
pub fn slider_step(v: f32, step: f32, key: &str) -> Option<f32> { slider_key(key, false, v, step) }

pub(crate) fn slider_key(key: &str, shift: bool, v: f32, step: f32) -> Option<f32> {
    let big = 10. * step;
    let to = match key {
        "home" => 0.,
        "end" => 1.,
        "pageup" => v + big,
        "pagedown" => v - big,
        "right" | "up" => v + if shift { big } else { step },
        "left" | "down" => v - if shift { big } else { step },
        _ => return None,
    };
    Some(((to / step).round() * step).clamp(0., 1.))
}
pub const SLIDER_THUMB: f32 = 16.;
impl RenderOnce for Slider {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (v, mixed, off, ticks, snap) = (self.value, self.mixed, self.disabled, self.ticks, self.snap);
        let on_change = self.on_change.take();
        let on_change_end = self.on_change_end.take();
        let elem_id = self.base.interactivity().element_id.clone();
        let mut ringed = false;
        let key_binding = self.keys.take().or_else(|| self.key_step.and_then(|s| on_change.clone().or_else(|| on_change_end.clone()).map(|f| (s, f))));
        if let (Some((step, f)), false, Some(id)) = (key_binding, off, elem_id.clone()) {
            let h = super::focus::handle(&id, window, cx);
            ringed = super::focus::showing(&id, window, cx);
            let commit = on_change_end.clone().filter(|end| !std::rc::Rc::ptr_eq(&f, end));
            self.base = self.base.track_focus(&h).key_context("Slider")
                .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    let m = &ev.keystroke.modifiers;
                    if m.platform || m.control || m.alt || m.function { return }
                    let Some(to) = slider_key(ev.keystroke.key.as_str(), m.shift, v, step) else { return };
                    if (to - v).abs() > f32::EPSILON || mixed {
                        f(to, window, cx);
                        if let Some(end) = &commit { end(to, window, cx); }
                    }
                    super::focus::show(window);
                    cx.stop_propagation();
                });
        }
        let mut drag_overlay = None;
        if !off && (on_change.is_some() || on_change_end.is_some()) && let Some(id) = elem_id {
            let drag = window.use_keyed_state((id, "slider-drag"), cx, |_, _| SliderDrag::default()).read(cx).clone();
            let (b_down, d_down, l_down, t_down, c_down) = (drag.bounds.clone(), drag.dragging.clone(), drag.last.clone(), ticks.clone(), on_change.clone());
            self.base = self.base.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let next = slider_value_for_x(ev.position.x, b_down.get(), &t_down, snap, ev.modifiers.shift);
                d_down.set(true);
                l_down.set(next);
                if let Some(f) = &c_down { f(next, window, cx); }
            });
            let (b_rec, b_move, d_move, l_move, t_move, c_move, e_move) = (drag.bounds.clone(), drag.bounds.clone(), drag.dragging.clone(), drag.last.clone(), ticks.clone(), on_change, on_change_end.clone());
            let (d_up, l_up, e_up) = (drag.dragging, drag.last, on_change_end);
            drag_overlay = Some(canvas(move |b, _, _| b_rec.set(b), move |_, _, window, _| {
                let (b_m, d_m, l_m, t_m, c_m, e_m) = (b_move.clone(), d_move.clone(), l_move.clone(), t_move.clone(), c_move.clone(), e_move.clone());
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !d_m.get() { return }
                    if ev.pressed_button != Some(MouseButton::Left) {
                        d_m.set(false);
                        if let Some(end) = &e_m { end(l_m.get(), window, cx); }
                        return;
                    }
                    let next = slider_value_for_x(ev.position.x, b_m.get(), &t_m, snap, ev.modifiers.shift);
                    if (next - l_m.get()).abs() > 1e-4 {
                        l_m.set(next);
                        if let Some(f) = &c_m { f(next, window, cx); }
                    }
                });
                let (d_u, l_u, e_u) = (d_up.clone(), l_up.clone(), e_up.clone());
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || ev.button != MouseButton::Left || !d_u.get() { return }
                    d_u.set(false);
                    if let Some(end) = &e_u { end(l_u.get(), window, cx); }
                });
            }).absolute().inset_0());
        }
        let t = SLIDER_THUMB;
        let halo = BoxShadow { color: color::focus_ring(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(4.), inset: false };
        let mut thumb_sh = shadow::sm();
        let mut hover_sh = vec![halo];
        hover_sh.append(&mut thumb_sh.clone());
        let group = SharedString::from("design-slider");
        let track = div().relative().w_full().h(px(t)).flex().items_center()
            .child(div().w_full().h(px(6.)).rounded_full().bg(color::muted()).overflow_hidden()
                .when(!mixed, |d| d.child(div().h_full().w(relative(v)).rounded_full().bg(color::primary()))))
            .child(div().absolute().top_0().left(relative(v)).ml(px(-t * v)).size(px(t)).rounded_full().border_1().border_color(color::primary()).bg(color::background())
                .shadow(std::mem::take(&mut thumb_sh)).when(!off, |d| d.group_hover(group.clone(), move |s| s.shadow(hover_sh.clone())))
                .when(ringed, |d| d.child(super::focus::ring(t / 2.))));
        let tick_row = (!ticks.is_empty()).then(|| {
            let mut row = div().relative().w_full().h(px(space::S2)).mt(px(space::S1)).px(px(t / 2.));
            let mut inner = div().relative().w_full().h_full();
            for tick in ticks {
                let lit = !mixed && tick <= v + 0.005;
                inner = inner.child(div().absolute().top(px(2.)).left(relative(tick)).ml(px(-2.)).size(px(space::S1)).rounded_full()
                    .bg(if lit { color::primary() } else { super::alpha(color::muted_foreground(), 0.45) }));
            }
            row = row.child(inner);
            row
        });
        under(self.base, |d| d.relative().w_full().flex().flex_col().group(group).when(off, |d| d.opacity(0.5)).when(!off, |d| d.cursor_control())
            .child(track)
            .children(tick_row)
            .children(drag_overlay))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn slider_keys_step() {
        use super::slider_step;
        assert_eq!(slider_step(0.4, 0.1, "right"), Some(0.5));
        assert_eq!(slider_step(0.0, 0.1, "left"), Some(0.0));
        assert_eq!(slider_step(0.95, 0.1, "pageup"), Some(1.0));
        assert_eq!(slider_step(0.4, 0.1, "end"), Some(1.0));
        assert_eq!(slider_step(0.4, 0.1, "x"), None);
    }

    #[test]
    fn slider_keys_step_as_radix() {
        let k = |key: &str, shift: bool, v: f32| super::slider_key(key, shift, v, 0.1).map(|x| (x * 100.).round() as i32);
        assert_eq!(k("right", false, 0.5), Some(60));
        assert_eq!(k("up", false, 0.5), Some(60));
        assert_eq!(k("left", false, 0.5), Some(40));
        assert_eq!(k("right", true, 0.2), Some(100), "⇧ ten steps, kept in range");
        assert_eq!(k("pagedown", false, 0.5), Some(0));
        assert_eq!(k("home", false, 0.7), Some(0));
        assert_eq!(k("end", false, 0.2), Some(100));
        assert_eq!(k("right", false, 0.43), Some(50), "snapped to the steps");
        assert_eq!(k("enter", false, 0.5), None);
    }

    #[test]
    fn switch_thumb_sits_level() {
        for s in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
            let (track, thumb) = (super::track_h(18.4, 16., s) * s, (16f32 * s).round());
            assert!((track - track.round()).abs() < 1e-3, "{s}x: the track is whole device pixels ({track})");
            assert!((track.round() - thumb) as i32 % 2 == 0 && track > thumb, "{s}x: {track} round {thumb} shares out evenly");
        }
        assert_eq!(super::track_h(18.4, 16., 1.), 18.);
        assert_eq!(super::track_h(18.4, 16., 2.), 18.);
    }

    #[test]
    fn slider_x_mapping_supports_continuous_and_soft_snap() {
        use gpui::{Bounds, point, px, size};
        let b = Bounds::new(point(px(20.), px(0.)), size(px(216.), px(16.)));
        let ticks = [0.0, 0.25, 0.5, 0.75, 1.0];
        assert_eq!(super::slider_value_for_x(px(0.), b, &ticks, 0.0, false), 0.0);
        assert_eq!(super::slider_value_for_x(px(28.), b, &ticks, 0.0, false), 0.0);
        assert_eq!(super::slider_value_for_x(px(228.), b, &ticks, 0.0, false), 1.0);
        assert_eq!(super::slider_value_for_x(px(300.), b, &ticks, 0.0, false), 1.0);
        let free = super::slider_value_for_x(px(28. + 0.37 * 200.), b, &ticks, 0.015, false);
        assert!((free - 0.37).abs() < 1e-4);
        let snapped = super::slider_value_for_x(px(28. + 0.51 * 200.), b, &ticks, 0.015, false);
        assert_eq!(snapped, 0.5);
        let bypass = super::slider_value_for_x(px(28. + 0.51 * 200.), b, &ticks, 0.015, true);
        assert!((bypass - 0.51).abs() < 1e-4);
    }
}
