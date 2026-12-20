use super::base::icon;
use super::{Button, ButtonSize, Pointer, color, geo, motion, shadow, space};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastTone { Success, Error, Info }

const WIDTH: f32 = 356.;
const GAP: f32 = space::S3;
const SHOWN: usize = 3;
const PEEK: f32 = 10.;
const NARROW: f32 = 9.;
const LINES: usize = 3;
const LIFE: f32 = 4.;
const LIFE_ACTION: f32 = 6.;
const LIFE_LASTING: f32 = 3600.;
const FADE: f32 = 0.18;
const BOTTOM: f32 = space::S6;

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, IntoElement)]
pub struct Toast { tone: ToastTone, title: SharedString, description: Option<SharedString>, action: Option<(SharedString, Run)>, cancel: Option<(SharedString, Run)>, close: bool, lasting: bool }

impl Toast {
    pub fn new(tone: ToastTone, title: impl Into<SharedString>) -> Self { Toast { tone, title: title.into(), description: None, action: None, cancel: None, close: false, lasting: false } }
    pub fn description(mut self, s: impl Into<SharedString>) -> Self { self.description = Some(s.into()); self }
    pub fn action(mut self, label: impl Into<SharedString>, run: impl Fn(&mut Window, &mut App) + 'static) -> Self { self.action = Some((label.into(), Rc::new(run))); self }
    pub fn cancel(mut self, label: impl Into<SharedString>, run: impl Fn(&mut Window, &mut App) + 'static) -> Self { self.cancel = Some((label.into(), Rc::new(run))); self }
    pub fn lasting(mut self) -> Self { self.lasting = true; self }
    pub fn close_button(mut self) -> Self { self.close = true; self }
    fn same(&self, o: &Toast) -> bool { self.tone == o.tone && self.title == o.title && self.description == o.description && self.action.as_ref().map(|a| &a.0) == o.action.as_ref().map(|a| &a.0) }
    fn life(&self) -> f32 { if self.lasting { LIFE_LASTING } else if self.action.is_some() { LIFE_ACTION } else { LIFE } }

    fn card(&self, id: u64, close: Option<Run>, window: &Window) -> Stateful<Div> {
        let g = geo();
        let mark = match self.tone { ToastTone::Success => "circle-check", ToastTone::Error => "octagon-x", ToastTone::Info => "info" };
        let button_w = |b: &Option<(SharedString, Run)>| b.as_ref().map_or(0., |(name, _)| line_w(&crate::settings::label(name), g.text_xs, window) + 16. + 6.);
        let action_w = button_w(&self.action) + button_w(&self.cancel);
        let width = WIDTH - 2. * g.toast_px - 16. - space::S2 - action_w;
        let text = |s: &SharedString| div().min_w_0().child(clamped(&crate::settings::label(s), g.text, width, window));
        div().id(("toast", id as usize)).relative().w(px(WIDTH)).flex().items_center().gap(px(space::S2)).px(px(g.toast_px)).py(px(g.toast_py)).rounded(px(g.toast_r))
            .bg(color::popover()).shadow(shadow::toast())
            .font_family(crate::theme::ui_family()).text_size(px(g.text)).line_height(px(super::text::primary_line())).text_color(color::foreground())
            .child(icon(mark, 16., color::foreground()).flex_none())
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(space::S1))
                .child(text(&self.title))
                .when_some(self.description.as_ref(), |d, s| d.child(text(s).text_color(color::muted_foreground()))))
            .when_some(self.cancel.clone(), |d, (name, run)| {
                let close = close.clone();
                d.child(Button::secondary(("toast-cancel", id as usize)).sized(ButtonSize::Xs).label(crate::settings::label(&name))
                    .on_click(move |_, window, cx| { cx.stop_propagation(); run(window, cx); if let Some(c) = &close { c(window, cx) } }))
            })
            .when_some(self.action.clone(), |d, (name, run)| {
                let close = close.clone();
                d.child(Button::primary(("toast-action", id as usize)).sized(ButtonSize::Xs).label(crate::settings::label(&name))
                    .on_click(move |_, window, cx| { cx.stop_propagation(); run(window, cx); if let Some(c) = &close { c(window, cx) } }))
            })
            .when(self.close, |d| {
                let close = close.clone();
                let group = SharedString::new_static("design-toast-close");
                d.child(div().id(("toast-close", id as usize)).absolute().top(px(-12.)).left(px(-12.)).size(px(32.)).flex().items_center().justify_center()
                    .cursor_control().group(group.clone())
                    .child(div().size(px(20.)).rounded_full().flex().items_center().justify_center()
                        .bg(color::popover()).border_1().border_color(color::border())
                        .group_hover(group, |s| s.bg(color::muted()))
                        .child(icon("x", 12., color::foreground())))
                    .on_click(move |_, window, cx| { cx.stop_propagation(); if let Some(c) = &close { c(window, cx) } }))
            })
    }
}

impl RenderOnce for Toast {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement { self.card(0, None, window) }
}

fn style(size: f32, window: &Window) -> TextStyle {
    let mut style = window.text_style();
    style.font_family = crate::theme::ui_family().into();
    style.font_size = px(size).into();
    style
}

fn line_w(s: &str, size: f32, window: &Window) -> f32 {
    let run = style(size, window).to_run(s.len());
    f32::from(window.text_system().shape_line(s.to_string().into(), px(size), &[run], None).width)
}

fn clamped(s: &str, size: f32, width: f32, window: &Window) -> SharedString {
    let lines = |s: &str| {
        let run = style(size, window).to_run(s.len());
        window.text_system().shape_text(s.to_string().into(), px(size), &[run], Some(px(width)), None)
            .map(|ls| ls.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>()).unwrap_or(1)
    };
    if lines(s) <= LINES { return s.to_string().into(); }
    let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
    let (mut lo, mut hi) = (0, ends.len());
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if lines(&format!("{}…", &s[..ends[mid]])) <= LINES { lo = mid } else { hi = mid }
    }
    format!("{}…", s[..ends[lo]].trim_end()).into()
}

struct Clock { life: f32, ran: Duration, since: Option<Instant>, closing: bool }

impl Clock {
    fn elapsed(&self) -> f32 { (self.ran + self.since.map_or(Duration::ZERO, |t| t.elapsed())).as_secs_f32() }
    fn over(&self, reduced: bool) -> bool { self.elapsed() >= if reduced { (self.life - FADE).max(0.) } else { self.life } }
    fn opacity(&self, reduced: bool) -> f32 {
        if reduced { return if self.over(true) { 0. } else { 1. }; }
        let rem = ((self.life - self.elapsed()) / FADE).clamp(0., 1.);
        1. - motion::fast_out(1. - rem)
    }
    fn fading(&self, reduced: bool) -> bool { !reduced && self.since.is_some() && self.elapsed() > self.life - FADE }
    fn until_fade(&self) -> Option<Duration> {
        self.since.map(|_| Duration::from_secs_f32((self.life - FADE - self.elapsed()).max(0.)) + Duration::from_millis(2))
    }
    fn stop(&mut self) { if let Some(t) = self.since.take() { self.ran += t.elapsed(); } }
    fn go(&mut self) { if self.since.is_none() { self.since = Some(Instant::now()); } }
    fn close(&mut self) { self.ran = Duration::from_secs_f32((self.life - FADE).max(self.elapsed().min(self.life))); self.since = Some(Instant::now()); self.closing = true; }
}

struct Live { id: u64, toast: Toast, clock: Clock }

#[derive(Default)]
struct Stack { live: Vec<Live>, over: bool, focus: Option<FocusHandle>, prev: Option<FocusHandle> }

impl Stack {
    fn release(&mut self, window: &Window, reduced: bool) -> Option<Option<FocusHandle>> {
        if self.live.iter().any(|l| !l.clock.closing && !l.clock.over(reduced)) { return None }
        if !self.focus.as_ref()?.is_focused(window) { return None }
        Some(self.prev.take())
    }
}

fn give_back(to: Option<Option<FocusHandle>>, window: &mut Window, cx: &mut App) {
    match to { Some(Some(p)) => window.focus(&p, cx), Some(None) => window.blur(cx), None => {} }
}

#[derive(Default)]
struct Toaster { stacks: HashMap<WindowId, Stack>, next: u64 }
impl Global for Toaster {}

const KEPT: usize = 10;

pub fn show(window: AnyWindowHandle, t: Toast, cx: &mut App) {
    let reduced = motion::reduced(cx);
    let toaster = cx.default_global::<Toaster>();
    toaster.next += 1;
    let id = toaster.next;
    toaster.stacks.retain(|_, s| s.live.iter().any(|l| !l.clock.over(reduced)));
    let s = toaster.stacks.entry(window.window_id()).or_default();
    let mut clock = Clock { life: t.life(), ran: Duration::ZERO, since: Some(Instant::now()), closing: false };
    if s.over { clock.stop(); }
    let stack = &mut s.live;
    let id = match stack.iter().position(|l| !l.clock.closing && l.toast.same(&t)) { Some(i) => stack.remove(i).id, None => id };
    stack.insert(0, Live { id, toast: t, clock });
    stack.truncate(KEPT);
    wake(window, cx);
}

fn dismiss_front(window: &mut Window, cx: &mut App) -> bool {
    let reduced = motion::reduced(cx);
    let handle = window.window_handle();
    let Some(s) = cx.default_global::<Toaster>().stacks.get_mut(&handle.window_id()) else { return false };
    let Some(l) = s.live.iter_mut().find(|l| !l.clock.closing && !l.clock.over(reduced)) else { return false };
    l.clock.close();
    let to = s.release(window, reduced);
    give_back(to, window, cx);
    window.refresh();
    true
}

fn take_focus(window: &mut Window, cx: &mut App) {
    let Some(s) = cx.default_global::<Toaster>().stacks.get_mut(&window.window_handle().window_id()) else { return };
    let Some(f) = s.focus.clone() else { return };
    if f.is_focused(window) { return }
    let prev = window.focused(cx);
    if let Some(s) = cx.default_global::<Toaster>().stacks.get_mut(&window.window_handle().window_id()) { s.prev = prev; }
    window.focus(&f, cx);
}

pub fn dismiss_where(window: AnyWindowHandle, pick: impl Fn(ToastTone, &str) -> bool, cx: &mut App) {
    let Some(s) = cx.default_global::<Toaster>().stacks.get_mut(&window.window_id()) else { return };
    for l in s.live.iter_mut().filter(|l| pick(l.toast.tone, &l.toast.title)) { l.clock.close(); }
    wake(window, cx);
}

fn close(window: &mut Window, id: u64, cx: &mut App) {
    let reduced = motion::reduced(cx);
    let handle = window.window_handle();
    if let Some(s) = cx.default_global::<Toaster>().stacks.get_mut(&handle.window_id()) {
        if let Some(l) = s.live.iter_mut().find(|l| l.id == id) { l.clock.close(); }
        let to = s.release(window, reduced);
        give_back(to, window, cx);
    }
    wake(handle, cx);
}

fn hover(window: AnyWindowHandle, on: bool, cx: &mut App) {
    let Some(s) = cx.default_global::<Toaster>().stacks.get_mut(&window.window_id()) else { return };
    s.over = on;
    for l in s.live.iter_mut().filter(|l| !l.clock.closing) { if on { l.clock.stop() } else { l.clock.go() } }
    wake(window, cx);
}

fn schedule_wake(window: AnyWindowHandle, wait: Duration, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        let _ = window.update(cx, |_, w, _| w.refresh());
    }).detach();
}

fn wake(window: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| { let _ = window.update(cx, |_, w, _| w.refresh()); });
    let next = cx.try_global::<Toaster>().and_then(|t| t.stacks.get(&window.window_id())).and_then(|s| s.live.iter().filter_map(|l| l.clock.until_fade()).min());
    if let Some(wait) = next { schedule_wake(window, wait, cx); }
}

pub fn toaster(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let reduced = motion::reduced(cx);
    let handle = window.window_handle();
    let id = handle.window_id();
    let s = cx.default_global::<Toaster>().stacks.get_mut(&id)?;
    s.live.retain(|l| !l.clock.over(reduced));
    if s.live.is_empty() {
        let mut s = cx.default_global::<Toaster>().stacks.remove(&id)?;
        let to = s.release(window, reduced);
        window.defer(cx, move |window, cx| give_back(to, window, cx));
        return None;
    }
    if s.focus.is_none() { let f = cx.focus_handle(); cx.default_global::<Toaster>().stacks.get_mut(&id)?.focus = Some(f); }
    let s = cx.default_global::<Toaster>().stacks.get_mut(&id)?;
    let (over, focus) = (s.over, s.focus.clone()?);
    let mut rearm = None;
    if s.live.iter().any(|l| l.clock.fading(reduced)) {
        window.request_animation_frame();
    } else if !over {
        rearm = s.live.iter().filter_map(|l| l.clock.until_fade()).min().filter(|d| *d <= Duration::from_millis(50));
    }
    let shown: Vec<_> = s.live.iter().take(SHOWN).map(|l| (l.id, l.toast.clone(), l.clock.opacity(reduced))).collect();
    if let Some(wait) = rearm { schedule_wake(handle, wait, cx); }
    let closer = |id: u64| -> Run { Rc::new(move |window, cx| close(window, id, cx)) };
    let stack_el = if over {
        div().flex().flex_col_reverse().gap(px(GAP))
            .children(shown.into_iter().map(|(id, t, op)| t.card(id, Some(closer(id)), window).opacity(op)))
    } else {
        let mut it = shown.into_iter();
        let (fid, front, fop) = it.next()?;
        let behind: Vec<_> = it.enumerate().map(|(i, (id, t, op))| (i + 1, id, t, op)).collect();
        div().relative()
            .children(behind.into_iter().rev().map(|(i, id, _, op)| {
                let (dy, dx) = (-PEEK * i as f32, NARROW * i as f32);
                div().id(("toast-behind", id as usize)).absolute().top(px(dy)).bottom(px(-dy)).left(px(dx)).right(px(dx)).rounded(px(geo().toast_r))
                    .bg(color::popover()).shadow(shadow::toast()).opacity(op)
            }))
            .child(front.card(fid, Some(closer(fid)), window).opacity(fop))
    };
    let vw = window.viewport_size().width;
    let area = div().id("toaster").track_focus(&focus).occlude().on_hover(move |on, _, cx| hover(handle, *on, cx))
        .capture_any_mouse_down(|_, window, cx| take_focus(window, cx))
        .on_key_down(|e, window, cx| if e.keystroke.key == "escape" && dismiss_front(window, cx) { cx.stop_propagation() })
        .child(stack_el);
    let at = anchored().anchor(Anchor::BottomLeft).position(point(px(0.), window.viewport_size().height - px(BOTTOM)));
    Some(deferred(at.position_mode(AnchoredPositionMode::Window)
        .child(div().w(vw).flex().justify_center().child(area))).with_priority(20).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{Clock, FADE, LIFE};
    use std::time::Duration;
    use web_time::Instant;

    #[test]
    fn reduced_motion_toast_wake_clears_over_threshold() {
        let mut c = Clock { life: LIFE, ran: Duration::ZERO, since: Some(Instant::now()), closing: false };
        let wait = c.until_fade().unwrap();
        assert!(wait.as_secs_f32() > LIFE - FADE);
        c.ran = wait;
        assert!(c.over(true));
        assert!(!c.fading(true));
    }
}
