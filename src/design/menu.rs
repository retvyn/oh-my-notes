use super::base::{element, icon, label, under};
use super::{G, color, geo, shadow};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const SIDE_OFFSET: f32 = 4.;
pub const EDGE: f32 = 8.;
pub const SUB_GAP: f32 = SIDE_OFFSET;
pub const SUB_RISE: f32 = PAD;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align { Start, End }

pub fn hang(b: Bounds<Pixels>, align: Align, menu_h: Option<f32>) -> (Point<Pixels>, Anchor) {
    let vh = viewport();
    let x = if align == Align::Start { b.left() } else { b.right() };
    let below = f32::from(vh - b.bottom()) - SIDE_OFFSET - EDGE;
    let above = f32::from(b.top()) - INSETS.with(|i| i.get()).0 - SIDE_OFFSET - EDGE;
    let up = match menu_h { Some(h) => h > below && (h <= above || above > below), None => below < 160. && above > below };
    let corner = match (up, align) { (false, Align::Start) => Anchor::TopLeft, (false, Align::End) => Anchor::TopRight, (true, Align::Start) => Anchor::BottomLeft, (true, Align::End) => Anchor::BottomRight };
    (point(x, if up { b.top() - px(SIDE_OFFSET) } else { b.bottom() + px(SIDE_OFFSET) }), corner)
}

pub fn beside(menu: Bounds<Pixels>, gap: f32, left: bool) -> Anchored {
    let (corner, anchor, dx) = if left { (Anchor::TopLeft, Anchor::TopRight, -gap) } else { (Anchor::TopRight, Anchor::TopLeft, gap) };
    anchored().attach(menu, corner).anchor(anchor).offset(point(px(dx), px(0.))).snap_to_window_with_margin(margin())
}

pub(crate) fn row_menu_span(row: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(point(row.left() - px(PAD), row.top() - px(SUB_RISE)), size(row.size.width + px(2. * PAD), px(0.)))
}

pub fn beside_row(row: Bounds<Pixels>, left: bool) -> Anchored {
    beside(row_menu_span(row), SUB_GAP, left)
}

thread_local! {
    static SUB_ROWS: RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>> = Default::default();
}

pub fn record_row(key: &'static str) -> impl IntoElement {
    canvas(move |b, _, _| SUB_ROWS.with(|m| { m.borrow_mut().insert(key, b); }), |_, _, _, _| {}).absolute().inset_0()
}

pub fn painted_row(key: &'static str) -> Option<Bounds<Pixels>> {
    SUB_ROWS.with(|m| m.borrow().get(key).copied())
}

pub fn beside_in(menu_w: f32, top: f32, gap: f32, el: impl IntoElement) -> AnyElement {
    let (whole, part) = (top.floor(), top - top.floor());
    let menu = Bounds::new(point(px(0.), px(whole)), size(px(menu_w), px(0.)));
    div().absolute().top_0().left_0().child(beside(menu, gap, false).position_mode(AnchoredPositionMode::Local).child(div().pt(px(part)).child(el))).into_any_element()
}

pub fn room(pos: Point<Pixels>, corner: Anchor) -> f32 {
    let (vh, top) = (viewport(), px(INSETS.with(|i| i.get()).0));
    match corner {
        Anchor::BottomLeft | Anchor::BottomRight | Anchor::BottomCenter => f32::from(pos.y - top) - EDGE,
        _ => f32::from(vh - pos.y) - EDGE,
    }.max(ROW_H_MIN)
}

pub fn viewport_room() -> f32 {
    let (vh, top) = (viewport(), px(INSETS.with(|i| i.get()).0));
    (f32::from(vh - top) - 2. * EDGE).max(ROW_H_MIN)
}

pub fn margin() -> Edges<Pixels> {
    let (top, bottom) = INSETS.with(|i| i.get());
    Edges { top: px(EDGE + top), right: px(EDGE), bottom: px(EDGE + bottom), left: px(EDGE) }
}
thread_local! {
    static VIEWPORT: Cell<f32> = const { Cell::new(f32::MAX) };
    static INSETS: Cell<(f32, f32)> = const { Cell::new((0., 0.)) };
}
pub fn set_viewport(window: &Window) {
    let safe = window.insets().safe_area;
    INSETS.with(|i| i.set((f32::from(safe.top), f32::from(safe.bottom))));
    VIEWPORT.with(|v| v.set(f32::from(window.viewport_size().height - safe.bottom)));
}
fn viewport() -> Pixels { px(VIEWPORT.with(|v| v.get())) }
const ROW_H_MIN: f32 = 64.;

pub const PAD: f32 = G.menu_pad;
pub const ROW_H: f32 = G.menu_row_h;
pub const SEP_H: f32 = SEP_W + 2. * SEP_MY;
const SEP_MY: f32 = 4.;
const SEP_W: f32 = 0.5;
pub const LABEL_H: f32 = 28.;
pub const MIN_W: f32 = 128.;

#[derive(IntoElement)]
pub struct Popover { id: ElementId, base: Stateful<Div>, menu: bool, padded: bool, fit: Option<f32>, handle: Option<ScrollHandle>, inset: Option<f32>, sub: bool, keys: Option<Rc<dyn Fn(&mut Window, &mut App)>> }
element!(Popover, parent);

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self { let id = id.into(); Popover { base: div().id(id.clone()), id, menu: false, padded: false, fit: None, handle: None, inset: None, sub: false, keys: None } }
    pub fn menu(mut self) -> Self { self.menu = true; self }
    pub fn padded(mut self) -> Self { self.padded = true; self }
    pub fn fit(mut self, max_h: f32) -> Self { self.fit = Some(max_h); self }
    pub fn scroll(mut self, handle: &ScrollHandle) -> Self { self.handle = Some(handle.clone()); self }
    pub fn inset(mut self, inset: f32) -> Self { self.inset = Some(inset); self }
    pub fn submenu(mut self) -> Self { self.sub = true; self }
    pub fn keyboard(mut self, close: impl Fn(&mut Window, &mut App) + 'static) -> Self { self.keys = Some(Rc::new(close)); self }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (g, menu, padded) = (geo(), self.menu, self.padded);
        set_viewport(window);
        let fit = self.fit.map(|h| {
            let id = self.id.clone();
            let st = window.use_keyed_state((self.id.clone(), "fit"), cx, move |_, _| (ScrollHandle::new(), Rc::new(super::scroll::ScrollBar::rounded(g.menu_r).remembered(&id))));
            let (own, bar) = st.read(cx).clone();
            (h, (self.handle.clone().unwrap_or(own), bar))
        });
        let inset = self.inset.unwrap_or(if padded { g.popover_pad } else { PAD });
        let (keys, rows) = match self.keys.clone() {
            Some(close) => {
                let k = window.use_keyed_state((self.id.clone(), "keys"), cx, |_, cx| Keys { handle: cx.focus_handle(), rows: Shared::default(), opened: false, back: None }).clone();
                let first = !k.read(cx).opened;
                if first { k.update(cx, |k, _| k.opened = true); }
                let (handle, rows) = { let k = k.read(cx); (k.handle.clone(), k.rows.clone()) };
                rows.borrow_mut().keys = true;
                if first { open_keys(&k, self.sub, window, cx); }
                if self.sub && FOCUS_SUB.with(|f| f.take()) { focus_first_later(&rows, &handle, window); }
                (Some((handle, close, k)), Some(rows))
            }
            None => (None, None),
        };
        let room = fit.as_ref().map_or(0., |(_, (_, bar))| bar.room(inset));
        let mut base = self.base;
        let own_right = super::scroll::widen(base.style(), room);
        let d = under(base, |d| {
            d.occlude().bg(color::popover()).rounded(px(g.menu_r)).shadow(shadow::popover()).font_family(crate::theme::ui_family())
                .text_size(px(g.text)).line_height(px(super::text::primary_line())).text_color(color::foreground())
                .when(menu, |d| d.min_w(px(MIN_W)).py(px(PAD)).flex().flex_col())
                .when(padded, |d| d.p(px(g.popover_pad)).flex().flex_col().gap(px(g.popover_gap)))
                .when(own_right, |d| d.pr(px(if padded { g.popover_pad } else { 0. } + room)))
                .when_some(fit, |d, (h, (handle, bar))| d.max_h(px(h)).overflow_y_scroll().track_scroll(&handle).child(bar.render(&handle)))
                .when(self.sub, |d| d.child(submenu_area()))
                .when(menu && !self.sub, |d| d.child(canvas(|_, _, _| SUB.with(|s| s.borrow_mut().clear()), |_, _, _, _| {}).absolute().top(relative(0.5)).left(relative(0.5)).size_0()))
        });
        let sub = self.sub;
        let d = match (keys, rows.clone()) {
            (Some((handle, close, k)), Some(rows)) => d.track_focus(&handle).key_context("Menu")
                .on_key_down(move |ev, window, cx| menu_key(ev, &rows, &handle, sub, &close, &k, window, cx)),
            _ => d,
        };
        MenuScope { id: self.id, child: d.into_any_element(), rows }
    }
}

thread_local! {
    static FOCUS_SUB: Cell<bool> = const { Cell::new(false) };
    static TYPED: RefCell<(String, Option<web_time::Instant>)> = const { RefCell::new((String::new(), None)) };
}

struct Keys { handle: FocusHandle, rows: Shared, opened: bool, back: Option<FocusHandle> }

fn open_keys(k: &Entity<Keys>, sub: bool, window: &mut Window, cx: &mut App) {
    let keyboard = super::focus::visible() || FOCUS_SUB.with(|f| f.get());
    let typing = window.context_stack().iter().any(|c| c.contains("Editor") || c.contains("TextField"));
    if !sub { FOCUS_SUB.with(|f| f.set(false)); }
    if sub && !keyboard || !keyboard && typing { return }
    let (handle, rows) = { let k = k.read(cx); (k.handle.clone(), k.rows.clone()) };
    let back = window.focused(cx);
    k.update(cx, |k, _| k.back = back.clone());
    super::focus::took(&handle, back, window);
    window.focus(&handle, cx);
    if keyboard { FOCUS_SUB.with(|f| f.set(false)); focus_first_later(&rows, &handle, window); }
}

pub fn menu_has_focus(window: &Window) -> bool { window.context_stack().iter().any(|c| c.contains("Menu")) }

fn focus_first_later(rows: &Shared, handle: &FocusHandle, window: &mut Window) {
    let (rows, handle) = (rows.clone(), handle.clone());
    window.on_next_frame(move |window, cx| {
        if !handle.contains_focused(window, cx) && !FOCUS_SUB.with(|f| f.get()) && window.focused(cx).is_some_and(|f| f.is_rendered(window)) { return }
        let first = rows.borrow().now.iter().find_map(|r| r.focus.clone().filter(|_| !r.off));
        if let Some(f) = first { window.focus(&f, cx); window.refresh(); }
    });
}

pub(crate) fn next_row(on: &[bool], at: Option<usize>, step: i32) -> Option<usize> {
    let ok: Vec<usize> = on.iter().enumerate().filter(|x| *x.1).map(|x| x.0).collect();
    if ok.is_empty() { return None }
    let pos = at.and_then(|a| ok.iter().position(|&i| i == a));
    Some(match (step, pos) {
        (i32::MIN, _) | (1, None) => ok[0],
        (i32::MAX, _) => ok[ok.len() - 1],
        (_, None) => ok[ok.len() - 1],
        (1, Some(p)) => ok[(p + 1) % ok.len()],
        (_, Some(p)) => ok[(p + ok.len() - 1) % ok.len()],
    })
}

pub(crate) fn typed_row(labels: &[Option<&str>], at: Option<usize>, typed: &str) -> Option<usize> {
    let n = labels.len();
    if n == 0 || typed.is_empty() { return None }
    let t = typed.to_lowercase();
    let start = at.map_or(0, |a| if t.chars().count() == 1 { a + 1 } else { a });
    (0..n).map(|k| (start + k) % n).find(|&i| labels[i].is_some_and(|l| l.to_lowercase().starts_with(&t)))
}

fn menu_key(ev: &KeyDownEvent, rows: &Shared, handle: &FocusHandle, sub: bool, close: &Rc<dyn Fn(&mut Window, &mut App)>, k: &Entity<Keys>, window: &mut Window, cx: &mut App) {
    let (key, m) = (ev.keystroke.key.as_str(), &ev.keystroke.modifiers);
    if m.platform || m.control || m.alt { return }
    let (on, at, opens, labels): (Vec<bool>, Option<usize>, Option<Rc<dyn Fn(&mut Window, &mut App)>>, Vec<Option<SharedString>>) = {
        let r = rows.borrow();
        let focused = r.now.iter().position(|x| x.focus.as_ref().is_some_and(|f| f.is_focused(window)));
        let at = r.lit.as_ref().and_then(|l| r.now.iter().position(|x| &x.id == l)).or(focused);
        (r.now.iter().map(|x| x.focus.is_some() && !x.off).collect(), at, at.and_then(|i| r.now[i].opens.clone()), r.now.iter().map(|x| x.label.clone()).collect())
    };
    let go = |i: Option<usize>, window: &mut Window, cx: &mut App| {
        let f = i.and_then(|i| rows.borrow().now.get(i).and_then(|r| r.focus.clone()));
        if let Some(f) = f { rows.borrow_mut().pointer = false; window.focus(&f, cx); window.refresh(); }
    };
    let back = |window: &mut Window, cx: &mut App| if let Some(b) = k.read(cx).back.clone() { window.focus(&b, cx); };
    match key {
        "down" => go(next_row(&on, at, 1), window, cx),
        "up" => go(next_row(&on, at, -1), window, cx),
        "home" | "pageup" => go(next_row(&on, at, i32::MIN), window, cx),
        "end" | "pagedown" => go(next_row(&on, at, i32::MAX), window, cx),
        "right" => match opens {
            Some(f) => { if let Some(i) = at { go(Some(i), window, cx); } FOCUS_SUB.with(|s| s.set(true)); f(window, cx); window.refresh(); }
            None => return,
        },
        "left" if sub => { back(window, cx); close(window, cx); }
        "escape" => { if sub { back(window, cx); } close(window, cx); }
        "enter" | "space" => if !rows.borrow().now.iter().any(|x| x.focus.as_ref().is_some_and(|f| f.is_focused(window))) && !handle.is_focused(window) { return },
        "tab" => {}
        _ => {
            let Some(ch) = ev.keystroke.key_char.as_deref().filter(|c| c.chars().count() == 1 && !c.trim().is_empty()) else { return };
            let typed = TYPED.with(|t| {
                let mut t = t.borrow_mut();
                if t.1.is_none_or(|at| at.elapsed().as_millis() > 1000) { t.0.clear(); }
                t.0.push_str(ch);
                t.1 = Some(web_time::Instant::now());
                t.0.clone()
            });
            let labels: Vec<Option<&str>> = labels.iter().zip(&on).map(|(l, ok)| l.as_deref().filter(|_| *ok)).collect();
            match typed_row(&labels, at, &typed) { Some(i) => go(Some(i), window, cx), None => return }
        }
    }
    cx.stop_propagation();
}

#[derive(Default)]
struct Rows {
    now: Vec<Row>,
    keys: bool,
    lit: Option<ElementId>,
    pointer: bool,
    stale: bool,
    moved: bool,
    last_hover: Option<ElementId>,
    last_sel: Option<ElementId>,
}
type Shared = Rc<RefCell<Rows>>;

struct Row { id: ElementId, hit: Hitbox, selected: bool, off: bool, focus: Option<FocusHandle>, opens: Option<Rc<dyn Fn(&mut Window, &mut App)>>, label: Option<SharedString> }

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static SCOPE: RefCell<Option<Shared>> = const { RefCell::new(None) };
    static LAYOUT: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

fn in_scope<R>(rows: Shared, f: impl FnOnce() -> R) -> R {
    let prev = SCOPE.with(|s| s.replace(Some(rows)));
    let r = f();
    SCOPE.with(|s| *s.borrow_mut() = prev);
    r
}
fn scope() -> Option<Shared> { SCOPE.with(|s| s.borrow().clone()) }

struct MenuScope { id: ElementId, child: AnyElement, rows: Option<Shared> }
impl MenuScope {
    fn rows(&self, id: Option<&GlobalElementId>, window: &mut Window) -> Shared {
        if let Some(r) = &self.rows { return r.clone() }
        window.with_element_state(id.unwrap(), |s: Option<Shared>, _| { let s = s.unwrap_or_default(); (s.clone(), s) })
    }
}
impl Element for MenuScope {
    type RequestLayoutState = ();
    type PrepaintState = bool;
    fn id(&self) -> Option<ElementId> { Some(self.id.clone()) }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }
    fn request_layout(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let rows = self.rows(id, window);
        rows.borrow_mut().stale = false;
        DEPTH.with(|d| d.set(d.get() + 1));
        let prev = LAYOUT.with(|s| s.replace(Some(rows)));
        let l = super::base::in_raised(|| self.child.request_layout(window, cx));
        LAYOUT.with(|s| *s.borrow_mut() = prev);
        DEPTH.with(|d| d.set(d.get() - 1));
        (l, ())
    }
    fn prepaint(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> bool {
        let rows = self.rows(id, window);
        rows.borrow_mut().now.clear();
        super::scroll::unsettled(|| { in_scope(rows, || self.child.prepaint(window, cx)); })
    }
    fn paint(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), unsettled: &mut bool, window: &mut Window, cx: &mut App) {
        if *unsettled { return; }
        let rows = self.rows(id, window);
        {
            let r = &mut *rows.borrow_mut();
            let hover = if holding() { None } else { r.now.iter().find(|x| x.hit.is_hovered(window)).map(|x| x.id.clone()) };
            let sel = r.now.iter().find(|x| x.selected).map(|x| x.id.clone());
            if hover != r.last_hover || r.moved { r.pointer = true; }
            if sel != r.last_sel && sel.is_some() { r.pointer = false; }
            let lit = if r.pointer { hover.clone() } else { sel.clone() };
            if lit != r.lit && !r.stale { r.stale = true; window.request_animation_frame(); }
            r.lit = lit;
            (r.last_hover, r.last_sel, r.moved) = (hover, sel, false);
        }
        in_scope(rows, || self.child.paint(window, cx));
    }
}

pub const GRACE_MS: u64 = 300;
const BLEED: f32 = 5.;

struct Grace {
    area: [Point<Pixels>; 5],
    right: bool,
    turn: u64,
    pending: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

thread_local! {
    static GRACE: RefCell<Option<Grace>> = const { RefCell::new(None) };
    static GEN: Cell<u64> = const { Cell::new(0) };
    static SUB: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(vec![]) };
    static LAST: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    static DIR_RIGHT: Cell<Option<bool>> = const { Cell::new(None) };
}

pub fn grace_area(exit: Point<Pixels>, sub: Bounds<Pixels>, right: bool) -> [Point<Pixels>; 5] {
    let bleed = if right { -BLEED } else { BLEED };
    let (near, far) = if right { (sub.left(), sub.right()) } else { (sub.right(), sub.left()) };
    [point(exit.x + px(bleed), exit.y), point(near, sub.top()), point(far, sub.top()), point(far, sub.bottom()), point(near, sub.bottom())]
}

pub fn in_polygon(p: Point<Pixels>, poly: &[Point<Pixels>]) -> bool {
    let (x, y) = (f32::from(p.x), f32::from(p.y));
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi, xj, yj) = (f32::from(poly[i].x), f32::from(poly[i].y), f32::from(poly[j].x), f32::from(poly[j].y));
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi { inside = !inside; }
        j = i;
    }
    inside
}

fn holding() -> bool { GRACE.with(|g| g.borrow().is_some()) }

fn end_grace(run: bool, window: &mut Window, cx: &mut App) {
    let Some(g) = GRACE.with(|g| g.borrow_mut().take()) else { return };
    if let Some(f) = g.pending.filter(|_| run) { f(window, cx); }
    window.refresh();
}

pub fn submenu_area() -> impl IntoElement {
    let mark = |b: Bounds<Pixels>| Bounds::new(point(b.origin.x, b.origin.y - px(PAD)), size(b.size.width, b.size.height + px(2. * PAD)));
    canvas(move |b, _, _| SUB.with(|s| { let mut s = s.borrow_mut(); if s.len() >= 4 { s.remove(0); } s.push(mark(b)) }), |_, _, _, _| {}).absolute().top(px(PAD)).bottom(px(PAD)).left_0().right_0()
}

fn row_sub(row: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let gap = |s: &Bounds<Pixels>| f32::from(if s.center().x > row.center().x { s.left() - row.right() } else { row.left() - s.right() });
    SUB.with(|s| s.borrow().iter().rev().filter(|s| !s.contains(&row.center())).copied().min_by(|a, b| gap(a).abs().total_cmp(&gap(b).abs())))
}

fn watch_grace(row: Bounds<Pixels>, window: &mut Window) {
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture { return }
        let (p, last) = (ev.position, LAST.with(|l| l.replace(Some(ev.position))));
        if let Some(l) = last.filter(|l| l.x != p.x) { DIR_RIGHT.with(|d| d.set(Some(p.x > l.x))); }
        let sub = row_sub(row);
        if row.contains(&p) || sub.is_some_and(|s| s.contains(&p)) { end_grace(false, window, cx); return }
        let Some(sub) = sub else { return };
        let heading = |right: bool| DIR_RIGHT.with(|d| d.get()) == Some(right);
        let held = GRACE.with(|g| g.borrow().as_ref().map(|g| in_polygon(p, &g.area) && heading(g.right)));
        match held {
            Some(true) => if last.is_some_and(|l| l.x != p.x) { GRACE.with(|g| if let Some(g) = g.borrow_mut().as_mut() { g.turn = grace_clock(window, cx) }) },
            Some(false) => end_grace(true, window, cx),
            None if last.is_some_and(|l| row.contains(&l)) => {
                let right = sub.center().x > row.center().x;
                let area = grace_area(p, sub, right);
                if !(in_polygon(p, &area) && heading(right)) { return }
                let turn = grace_clock(window, cx);
                GRACE.with(|g| *g.borrow_mut() = Some(Grace { area, right, turn, pending: None }));
            }
            None => {}
        }
    });
    window.on_mouse_event(|_: &MouseDownEvent, phase, _, _| if phase == DispatchPhase::Capture { GRACE.with(|g| g.borrow_mut().take()); });
    window.on_key_event(|_: &KeyDownEvent, phase, _, _| if phase == DispatchPhase::Capture { GRACE.with(|g| g.borrow_mut().take()); });
}

fn grace_clock(window: &mut Window, cx: &mut App) -> u64 {
    let turn = GEN.with(|g| { g.set(g.get() + 1); g.get() });
    let w = window.window_handle();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(GRACE_MS)).await;
        let _ = w.update(cx, |_, window, cx| if GRACE.with(|g| g.borrow().as_ref().is_some_and(|g| g.turn == turn)) { end_grace(true, window, cx) });
    }).detach();
    turn
}

fn hold(f: Rc<dyn Fn(&mut Window, &mut App)>) -> bool {
    GRACE.with(|g| g.borrow_mut().as_mut().map(|g| g.pending = Some(f)).is_some())
}

pub fn sub_hover(f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let f = Rc::new(f);
    move |on, window, cx| {
        let g = f.clone();
        if *on && hold(Rc::new(move |window, cx| g(&true, window, cx))) { return }
        f(on, window, cx)
    }
}

pub fn sub_move(f: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static) -> impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static {
    let f = Rc::new(f);
    move |ev, window, cx| {
        let (g, e) = (f.clone(), ev.clone());
        if hold(Rc::new(move |window, cx| g(&e, window, cx))) { return }
        f(ev, window, cx)
    }
}

type RowKeys = (Option<FocusHandle>, Option<Rc<dyn Fn(&mut Window, &mut App)>>, Option<SharedString>);
fn lit_fill(id: ElementId, selected: bool, open: bool, sub: bool, off: bool, fill: Hsla, r: f32, keys: RowKeys) -> impl IntoElement {
    canvas(move |bounds, window, _| {
        let rows = scope()?;
        let hit = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let (focus, opens, label) = keys;
        rows.borrow_mut().now.push(Row { id: id.clone(), hit: hit.clone(), selected, off, focus, opens, label });
        Some((rows, hit, id))
    }, move |bounds, state, window, _| {
        let Some((rows, hit, id)) = state else { return };
        if !off && (open || rows.borrow().lit.as_ref() == Some(&id)) { window.paint_quad(gpui::fill(bounds, fill).corner_radii(px(r))); }
        if open && sub { watch_grace(bounds, window); }
        let was = hit.is_hovered(window);
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
            if phase != DispatchPhase::Capture { return }
            let now = hit.is_hovered(window);
            if now != was { window.refresh(); }
            else if now && !rows.borrow().pointer { rows.borrow_mut().moved = true; window.refresh(); }
        });
    }).absolute().inset_0()
}

#[derive(IntoElement)]
pub struct MenuItem {
    base: Stateful<Div>,
    icon: Option<SharedString>,
    editor_icon: bool,
    leading: Option<AnyElement>,
    label: Option<SharedString>,
    description: Option<SharedString>,
    extra: Vec<AnyElement>,
    shortcut: Option<SharedString>,
    checked: Option<bool>,
    switch: Option<bool>,
    submenu: bool,
    inset: bool,
    selected: bool,
    open: bool,
    destructive: bool,
    disabled: bool,
    opens: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}
element!(MenuItem);
impl ParentElement for MenuItem {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) { self.extra.extend(elements) }
}

impl MenuItem {
    pub fn new(id: impl Into<ElementId>) -> Self {
        MenuItem { base: div().id(id), icon: None, editor_icon: false, leading: None, label: None, description: None, extra: vec![], shortcut: None, checked: None, switch: None,
            submenu: false, inset: false, selected: false, open: false, destructive: false, disabled: false, opens: None }
    }
    pub fn label(mut self, s: impl Into<SharedString>) -> Self { self.label = Some(s.into()); self }
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self { let n = name.into(); if !n.is_empty() { self.icon = Some(n) } self }
    pub fn editor_icon(mut self, name: impl Into<SharedString>) -> Self { self.editor_icon = true; self.icon(name) }
    pub fn leading(mut self, el: impl IntoElement) -> Self { self.leading = Some(el.into_any_element()); self }
    pub fn description(mut self, s: impl Into<SharedString>) -> Self { self.description = Some(s.into()); self }
    pub fn shortcut(mut self, s: impl Into<SharedString>) -> Self { self.shortcut = Some(s.into()); self }
    pub fn checked(mut self, on: bool) -> Self { self.checked = Some(on); self }
    pub fn switch(mut self, on: bool) -> Self { self.switch = Some(on); self }
    pub fn submenu(mut self, on: bool) -> Self { self.submenu = on; self }
    pub fn inset(mut self) -> Self { self.inset = true; self }
    pub fn selected(mut self, on: bool) -> Self { self.selected = on; self }
    pub fn open(mut self, on: bool) -> Self { self.open = on; self }
    pub fn destructive(mut self, on: bool) -> Self { self.destructive = on; self }
    pub fn disabled(mut self, on: bool) -> Self { self.disabled = on; self }
    pub fn opens(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self { self.opens = Some(Rc::new(f)); self }
}

impl RenderOnce for MenuItem {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let g = geo();
        let (danger, off, open) = (self.destructive, self.disabled, self.open);
        let scoped = DEPTH.with(|d| d.get()) > 0;
        let id = self.base.interactivity().element_id.clone();
        let keyed = scoped && LAYOUT.with(|s| s.borrow().as_ref().is_some_and(|r| r.borrow().keys));
        let focus = id.clone().filter(|_| keyed && !off).map(|id| window.use_keyed_state((id, "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone());
        let sel = self.selected || focus.as_ref().is_some_and(|f| f.is_focused(window));
        if let Some(f) = &focus { self.base = self.base.track_focus(f); }
        let row_keys: RowKeys = (focus, self.opens.take(), self.label.clone());
        let lit = !off && (open || scoped && id.as_ref().is_some_and(|id| LAYOUT.with(|s| s.borrow().as_ref().is_some_and(|r| r.borrow().lit.as_ref() == Some(id)))));
        let fg = if danger { color::destructive() } else if lit { color::accent_foreground() } else { color::foreground() };
        let caption = if lit && !danger { fg } else { color::muted_foreground() };
        let fill = if danger { color::destructive_soft() } else { color::accent() };
        let two_lines = self.description.is_some();
        let MenuItem { base, icon: ic, editor_icon, leading, label: lab, description, extra, shortcut, checked, switch, submenu, inset, .. } = self;
        let key = id.clone();
        let probe = lab.clone().and_then(crate::devtools::row_probe);
        under(base, |d| {
            d.relative().children(probe).flex_none().when(!two_lines, |d| d.h(px(g.menu_row_h))).when(two_lines, |d| d.min_h(px(g.menu_row_h)).py(px(super::space::S2)))
                .mx(px(g.menu_pad)).px(px(g.menu_row_px)).flex().items_center().gap(px(g.menu_gap)).rounded(px(g.menu_row_r))
                .text_size(px(g.text)).line_height(px(super::text::primary_line())).text_color(fg)
                .when(off, |d| d.opacity(0.5)).when(!off, |d| d.cursor_default())
                .when_some(id.filter(|_| scoped), |d, id| d.child(lit_fill(id, sel, open, submenu, off, fill, g.menu_row_r, row_keys)))
                .when(!scoped && !off, |d| d.hover(move |s| s.bg(fill)).when(sel || open, |d| d.bg(fill)))
                .when_some(ic, |d, n| d.child(if editor_icon { crate::editor_ui::icon(&n, 16., fg) } else { icon(&n, 16., fg) }))
                .when_some(leading, |d, el| d.child(el))
                .when(inset, |d| d.child(div().flex_none().w(px(16.))))
                .when_some(lab, |d, s| {
                    let single = description.is_none();
                    let text = div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(if single { label(s).optical() } else { label(s) });
                    match description {
                        Some(desc) => d.child(div().flex_1().min_w_0().flex().flex_col().child(text)
                            .child(div().text_size(px(g.text_xs)).line_height(px(super::text::xs_line())).text_color(caption).line_clamp(2).child(desc))),
                        None => d.child(text),
                    }
                })
                .children(extra)
                .when_some(shortcut, |d, s| d.child(shortcut_text(s, caption)))
                .when_some(checked, |d, on| d.child(div().flex_none().w(px(16.)).flex().justify_center().when(on, |d| d.child(icon("check", 16., fg)))))
                .when(submenu, |d| d.child(icon("chevron-right", 16., fg)))
                .when_some(switch, |d, on| d.child(match key { Some(k) => super::Switch::new(on).keyed(k), None => super::Switch::new(on) }))
                .when(off, |d| d.child(div().absolute().inset_0().block_mouse_except_scroll()))
        })
    }
}

fn shortcut_text(s: SharedString, c: Hsla) -> Div {
    let xs = geo().text_xs;
    div().flex_none().ml_auto().flex().gap(px(xs * 0.1)).pr(px(xs * 0.1)).text_size(px(xs)).line_height(px(super::text::xs_line())).text_color(c)
        .children(s.chars().map(|ch| div().child(SharedString::from(ch.to_string()))))
}

#[derive(IntoElement)]
pub struct MenuLabel { base: Stateful<Div>, text: SharedString }
element!(MenuLabel);
impl MenuLabel {
    pub fn new(text: impl Into<SharedString>) -> Self { let text = text.into(); MenuLabel { base: div().id(ElementId::Name(text.clone())), text } }
}
impl RenderOnce for MenuLabel {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let g = geo();
        let t = self.text;
        let h = LABEL_H + (super::ui_font() - 13.).max(0.) * 2.;
        under(self.base, |d| d.flex_none().h(px(h)).px(px(g.menu_pad + g.menu_row_px)).flex().items_center()
            .text_size(px(g.text_xs)).text_color(color::muted_foreground()).whitespace_nowrap().child(label(t).optical()))
    }
}

#[derive(IntoElement, Default)]
pub struct MenuSeparator;
impl MenuSeparator { pub fn new() -> Self { MenuSeparator } }
impl RenderOnce for MenuSeparator {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().flex_none().h(px(SEP_W)).my(px(SEP_MY)).mx(px(geo().rule_inset)).bg(color::border())
    }
}

#[cfg(test)]
mod tests {
    use super::{grace_area, in_polygon, next_row, typed_row};

    #[test]
    fn arrows_skip_disabled_rows_and_wrap() {
        let on = [true, false, true, true];
        assert_eq!(next_row(&on, None, 1), Some(0), "↓ from the menu itself: the first row");
        assert_eq!(next_row(&on, None, -1), Some(3), "↑ from the menu itself: the last row");
        assert_eq!(next_row(&on, Some(0), 1), Some(2), "past the disabled one");
        assert_eq!(next_row(&on, Some(3), 1), Some(0), "round the end");
        assert_eq!(next_row(&on, Some(0), -1), Some(3));
        assert_eq!(next_row(&on, Some(1), 1), Some(0), "from a disabled row the pointer lit: as from nowhere");
        assert_eq!(next_row(&on, Some(2), i32::MIN), Some(0));
        assert_eq!(next_row(&on, Some(0), i32::MAX), Some(3));
        assert_eq!(next_row(&[false, false], None, 1), None);
    }

    #[test]
    fn letters_find_rows() {
        let l = [Some("Rename"), Some("Copy"), Some("Refresh"), None, Some("Delete")];
        assert_eq!(typed_row(&l, None, "r"), Some(0));
        assert_eq!(typed_row(&l, Some(0), "r"), Some(2), "the same letter again: the next");
        assert_eq!(typed_row(&l, Some(2), "r"), Some(0), "round the end");
        assert_eq!(typed_row(&l, Some(0), "ref"), Some(2), "a longer prefix");
        assert_eq!(typed_row(&l, Some(2), "d"), Some(4));
        assert_eq!(typed_row(&l, None, "x"), None);
    }
    use gpui::{Bounds, Pixels, point, px, size};

    fn b(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> { Bounds::new(point(px(x), px(y)), size(px(w), px(h))) }
    fn inside(exit: (f32, f32), sub: Bounds<Pixels>, right: bool, p: (f32, f32)) -> bool {
        in_polygon(point(px(p.0), px(p.1)), &grace_area(point(px(exit.0), px(exit.1)), sub, right))
    }

    #[test]
    fn grace_area_on_the_right() {
        let sub = b(404., 96., 200., 200.);
        assert!(inside((400., 116.), sub, true, (402., 116.)));
        assert!(inside((400., 116.), sub, true, (402., 130.)));
        assert!(inside((400., 116.), sub, true, (403., 270.)), "down towards the submenu's bottom corner");
        assert!(inside((400., 116.), sub, true, (396., 116.)), "the bleed behind the exit");
        assert!(!inside((400., 116.), sub, true, (390., 116.)), "back over the row");
        assert!(!inside((400., 116.), sub, true, (380., 160.)), "back under the row");
        assert!(!inside((400., 116.), sub, true, (402., 60.)), "above the submenu");
    }

    #[test]
    fn grace_area_on_the_left() {
        let sub = b(396., 46., 200., 124.);
        assert!(inside((610., 52.), sub, false, (598., 50.)));
        assert!(inside((610., 52.), sub, false, (600., 80.)), "down-left towards the submenu's bottom corner");
        assert!(inside((610., 52.), sub, false, (613., 52.)), "the bleed behind the exit");
        assert!(!inside((610., 52.), sub, false, (620., 52.)), "back over the row");
        assert!(!inside((700., 82.), sub, false, (700., 110.)), "straight down to 阅读模式");
        assert!(!inside((610., 52.), sub, false, (598., 20.)), "above the submenu");
        assert!(!inside((610., 52.), sub, false, (598., 180.)), "below the submenu");
    }

    #[test]
    fn row_menu_span_reaches_parent_menu_edges() {
        let row = b(24., 180., 216., 32.);
        let span = super::row_menu_span(row);
        assert_eq!(span.left(), px(24. - super::PAD));
        assert_eq!(span.right(), px(24. + 216. + super::PAD));
        assert_eq!(span.top(), px(180. - super::SUB_RISE));
        assert_eq!(span.size.height, px(0.));
    }
}
