use super::{color, motion};
use gpui::*;
use std::cell::Cell;
use std::time::Duration;
use web_time::Instant;

pub const THUMB: f32 = 7.;
pub const PAD: f32 = 1.;
pub const BAR: f32 = 10.;
pub const MIN: f32 = 24.;
pub const HIDE: Duration = Duration::from_millis(600);
pub const FADE: Duration = motion::FAST;

pub fn ends_for(r: f32) -> f32 { if r > 0. { r + PAD } else { PAD } }

pub const WINDOW_R: f32 = if cfg!(target_os = "macos") { 18. } else if cfg!(windows) { 8. } else { 0. };

pub const LANE: f32 = PAD + THUMB;
pub const GAP: f32 = 4.;

pub fn room_for(inset: f32) -> f32 { (LANE + GAP - inset).max(0.) }

pub fn widen(style: &mut StyleRefinement, room: f32) -> bool {
    if room <= 0. { return false; }
    let grow = |l: &mut Length| if let Length::Definite(DefiniteLength::Absolute(AbsoluteLength::Pixels(w))) = l { *l = px(f32::from(*w) + room).into(); };
    if let Some(w) = style.size.width.as_mut() { grow(w); }
    if let Some(w) = style.min_size.width.as_mut() { grow(w); }
    if let Some(w) = style.max_size.width.as_mut() { grow(w); }
    match style.padding.right.as_mut() {
        Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(p))) => { *p = px(f32::from(*p) + room); false }
        Some(_) => false,
        None => true,
    }
}

pub fn paint_thumb(window: &mut Window, thumb: Bounds<Pixels>, color: Hsla) {
    window.paint_quad(fill(thumb, color).corner_radii(thumb.size.width.min(thumb.size.height) / 2.));
}

thread_local! {
    static UNSETTLED: Cell<bool> = const { Cell::new(false) };
    static ROOMY: std::cell::RefCell<std::collections::HashMap<ElementId, bool>> = Default::default();
}

pub fn unsettled(f: impl FnOnce()) -> bool {
    let prev = UNSETTLED.with(|u| u.replace(false));
    f();
    UNSETTLED.with(|u| u.replace(prev))
}

pub const HOVER: f32 = 0.5;
pub const HELD: f32 = 1.;

pub fn thumb_tone(tone: f32, alpha: f32) -> Hsla {
    if super::dark() { return super::alpha(color::foreground(), (0.10 + 0.25 * tone.clamp(0., 1.)) * alpha); }
    let (a, b): (Rgba, Rgba) = (color::border().into(), color::ring().into());
    let t = tone.clamp(0., 1.);
    let c: Hsla = Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }.into();
    super::alpha(c, alpha)
}

fn wake(window: &mut Window, cx: &mut App, wait: Duration) {
    let (handle, view) = (window.window_handle(), window.current_view());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        let _ = handle.update(cx, |_, window, cx| redraw(view, window, cx));
    }).detach();
}

fn redraw(view: EntityId, window: &mut Window, cx: &mut App) { cx.notify(view); window.refresh(); }

#[derive(Default)]
pub struct Tone { at: Cell<Option<(f32, Instant)>> }

impl Tone {
    pub fn step(&self, target: f32, window: &mut Window, cx: &mut App) -> f32 {
        let now = Instant::now();
        if motion::reduced(cx) {
            self.at.set(Some((target, now)));
            return target;
        }
        let (v, t) = self.at.get().unwrap_or((target, now));
        let d = now.duration_since(t).as_secs_f32() / FADE.as_secs_f32();
        let v = if target > v { (v + d).min(target) } else if target < v { (v - d).max(target) } else { v };
        self.at.set(Some((v, now)));
        if v != target { wake(window, cx, Duration::from_millis(16)); }
        v
    }
}

#[derive(Default)]
pub struct Fade {
    at: Cell<Option<(f32, Instant)>>,
    moved: Cell<Option<(f32, Option<Instant>)>>,
    seen: Cell<Option<Instant>>,
}

impl Fade {
    pub fn step(&self, active: bool, offset: f32, window: &mut Window, cx: &mut App) -> f32 {
        let now = Instant::now();
        match self.moved.get() {
            Some((o, _)) if (o - offset).abs() < 0.5 => {}
            None => self.moved.set(Some((offset, None))),
            _ => self.moved.set(Some((offset, Some(now)))),
        }
        let scrolled = self.moved.get().is_some_and(|(_, t)| t.is_some_and(|t| now.duration_since(t) < HIDE));
        if active || scrolled { self.seen.set(Some(now)); }
        let lingering = self.seen.get().is_some_and(|t| now.duration_since(t) < HIDE);
        let target = if active || scrolled || lingering { 1. } else { 0. };
        let (a, t) = self.at.get().unwrap_or((0., now));
        let a = if motion::reduced(cx) {
            target
        } else {
            let step = now.duration_since(t).as_secs_f32() / FADE.as_secs_f32();
            if target > a { (a + step).min(1.) } else if target < a { (a - step).max(0.) } else { a }
        };
        self.at.set(Some((a, now)));
        let wait = if a != target { Some(Duration::from_millis(16)) }
            else if lingering && !active { self.seen.get().map(|t| HIDE.saturating_sub(now.duration_since(t)) + Duration::from_millis(1)) }
            else { None };
        if let Some(wait) = wait { wake(window, cx, wait); }
        a
    }
}

#[derive(Default)]
pub struct Thumb { fade: Fade, tone: Tone, on: Cell<bool> }

impl Thumb {
    pub fn paint(self: &std::rc::Rc<Self>, thumb: Bounds<Pixels>, zone: Bounds<Pixels>, active: bool, held: bool, offset: f32, window: &mut Window, cx: &mut App) {
        let on = zone.contains(&window.mouse_position());
        self.on.set(on);
        let a = self.fade.step(active || held, offset, window, cx);
        let tone = self.tone.step(if held { HELD } else if on { HOVER } else { 0. }, window, cx);
        if a > 0. { paint_thumb(window, thumb, thumb_tone(tone, a)); }
        let (me, view) = (self.clone(), window.current_view());
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && zone.contains(&ev.position) != me.on.get() { redraw(view, window, cx); }
        });
    }
}

#[derive(Default)]
pub struct ScrollBar {
    grab: Cell<Option<(Pixels, Pixels, Pixels)>>,
    fade: Fade,
    radius: Cell<(f32, f32)>,
    over: Cell<bool>,
    on_thumb: Cell<bool>,
    tone: Tone,
    wide: Cell<bool>,
    sized: Cell<bool>,
    memo: std::cell::RefCell<Option<ElementId>>,
}

impl ScrollBar {
    pub fn rounded(r: f32) -> Self { Self::corners(r, r) }
    pub fn corners(top: f32, bottom: f32) -> Self { let s = Self::default(); s.radius.set((top, bottom)); s }

    pub fn remembered(self, id: &ElementId) -> Self {
        self.wide.set(ROOMY.with(|m| m.borrow().get(id).copied().unwrap_or(false)));
        *self.memo.borrow_mut() = Some(id.clone());
        self
    }

    pub fn room(&self, inset: f32) -> f32 { self.sized.set(true); if self.wide.get() { room_for(inset) } else { 0. } }

    pub fn make_room<E: Styled>(&self, mut el: E, inset: f32) -> E {
        let room = self.room(inset);
        if widen(el.style(), room) { el = el.pr(px(room)); }
        el
    }

    fn overflows(&self, yes: bool, window: &mut Window) {
        if self.wide.get() == yes { return; }
        self.wide.set(yes);
        if let Some(id) = self.memo.borrow().clone() { ROOMY.with(|m| m.borrow_mut().insert(id, yes)); }
        if self.sized.get() {
            UNSETTLED.with(|u| u.set(true));
            window.request_animation_frame();
        }
    }

    pub fn render(self: &std::rc::Rc<Self>, handle: &ScrollHandle) -> impl IntoElement + use<> {
        let (list, list2) = (handle.clone(), handle.clone());
        let (sb, sb2) = (self.clone(), self.clone());
        canvas(
            move |_, window, _| {
                let area = list.bounds();
                let inset = px(PAD);
                let (r_top, r_bottom) = sb.radius.get();
                let (ends, ends_b) = (px(ends_for(r_top)), px(ends_for(r_bottom)));
                let view = area.size.height;
                let content = view + list.max_offset().y;
                sb.overflows(content > view + px(1.), window);
                if content <= view + px(1.) { return None; }
                let track = (view - ends - ends_b).max(px(1.));
                let h = match sb.grab.get() { Some((_, _, h)) => h, None => (track * (view / content)).max(px(MIN)).min(track) };
                let content = sb.grab.get().map_or(content, |(_, c, _)| c);
                let offset = -list.offset().y;
                let top = area.top() + ends + (track - h) * (offset / (content - view)).clamp(0., 1.);
                let zone = Bounds::new(point(area.right() - px(BAR), area.top()), size(px(BAR), view));
                Some((area, top, h, track, inset, content, offset, window.insert_hitbox(zone, HitboxBehavior::BlockMouseExceptScroll)))
            },
            move |_, state, window, cx| {
                let sb = sb2;
                let Some((area, top, h, track, inset, content, offset, hitbox)) = state else { sb.grab.set(None); return };
                let view = window.current_view();
                window.set_cursor_style(CursorStyle::Arrow, &hitbox);
                let held = sb.grab.get().is_some();
                let mouse = window.mouse_position();
                let over = area.contains(&mouse);
                sb.over.set(over);
                let on_thumb = hitbox.is_hovered(window) && mouse.y >= top && mouse.y <= top + h;
                sb.on_thumb.set(on_thumb);
                let a = sb.fade.step(over || held, f32::from(offset), window, cx);
                let tone = sb.tone.step(if held { HELD } else if on_thumb { HOVER } else { 0. }, window, cx);
                if a > 0. {
                    let thumb = Bounds::new(point(area.right() - inset - px(THUMB), top), size(px(THUMB), h));
                    paint_thumb(window, thumb, thumb_tone(tone, a));
                }
                window.on_mouse_event({
                    let (sb, hitbox, list) = (sb.clone(), hitbox.clone(), list2.clone());
                    move |ev: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left || !hitbox.is_hovered(window) { return; }
                        let on = ev.position.y >= top && ev.position.y <= top + h;
                        let dy = if on { ev.position.y - top } else { h / 2. };
                        if !on {
                            let travel = (track - h).max(px(1.));
                            let f = ((ev.position.y - dy - area.top() - px(ends_for(sb.radius.get().0))) / travel).clamp(0., 1.);
                            list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                        }
                        sb.grab.set(Some((dy, content, h)));
                        cx.stop_propagation();
                        redraw(view, window, cx);
                    }
                });
                window.on_mouse_event({
                    let (sb, list) = (sb.clone(), list2.clone());
                    move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble { return; }
                        match sb.grab.get() {
                            Some((dy, _, h)) if ev.pressed_button == Some(MouseButton::Left) => {
                                let travel = (track - h).max(px(1.));
                                let f = ((ev.position.y - dy - area.top() - px(ends_for(sb.radius.get().0))) / travel).clamp(0., 1.);
                                list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                                redraw(view, window, cx);
                            }
                            Some(_) => { sb.grab.set(None); redraw(view, window, cx); }
                            None if area.contains(&ev.position) != sb.over.get() => redraw(view, window, cx),
                            None if (ev.position.x >= area.right() - px(BAR) && ev.position.x <= area.right() && ev.position.y >= top && ev.position.y <= top + h) != sb.on_thumb.get() => redraw(view, window, cx),
                            None => {}
                        }
                    }
                });
                window.on_mouse_event({
                    let sb = sb.clone();
                    move |ev: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left && sb.grab.take().is_some() { redraw(view, window, cx); }
                    }
                });
            },
        )
        .absolute()
        .top(relative(0.5))
        .left(relative(0.5))
        .size_0()
    }
}

thread_local! {
    static HANDLES: std::cell::RefCell<std::collections::HashMap<&'static str, ScrollHandle>> = Default::default();
    static BARS: std::cell::RefCell<std::collections::HashMap<&'static str, std::rc::Rc<ScrollBar>>> = Default::default();
}

fn keyed(key: &'static str, r: f32) -> std::rc::Rc<ScrollBar> { keyed_corners(key, r, r) }
fn keyed_corners(key: &'static str, top: f32, bottom: f32) -> std::rc::Rc<ScrollBar> {
    let b = BARS.with(|m| m.borrow_mut().entry(key).or_default().clone());
    b.radius.set((top, bottom));
    b
}

pub fn bar_corners(key: &'static str, handle: &ScrollHandle, top: f32, bottom: f32) -> impl IntoElement + use<> { keyed_corners(key, top, bottom).render(handle) }

pub fn bar(key: &'static str, handle: &ScrollHandle, r: f32) -> impl IntoElement + use<> { keyed(key, r).render(handle) }

pub fn room(key: &'static str, inset: f32) -> Pixels { px(of(key).room(inset)) }

pub fn make_room<E: Styled>(el: E, key: &'static str, inset: f32) -> E { of(key).make_room(el, inset) }

fn of(key: &'static str) -> std::rc::Rc<ScrollBar> { BARS.with(|m| m.borrow_mut().entry(key).or_default().clone()) }

pub fn handle(key: &'static str) -> ScrollHandle {
    HANDLES.with(|m| m.borrow_mut().entry(key).or_insert_with(ScrollHandle::new).clone())
}
