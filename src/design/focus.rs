use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::{Cell, RefCell};

thread_local! {
    static VISIBLE: Cell<bool> = const { Cell::new(false) };
    static AUTOFOCUS: RefCell<Vec<WeakFocusHandle>> = const { RefCell::new(Vec::new()) };
    static RETURN: RefCell<Vec<(WeakFocusHandle, WeakFocusHandle)>> = const { RefCell::new(Vec::new()) };
    static EAT_UP: Cell<bool> = const { Cell::new(false) };
    static GROUP: RefCell<Option<Group>> = const { RefCell::new(None) };
}

pub fn visible() -> bool { VISIBLE.with(|v| v.get()) }

pub fn show(window: &mut Window) { set_visible(true, window) }

fn set_visible(on: bool, window: &mut Window) {
    if VISIBLE.with(|v| v.replace(on)) != on { window.refresh(); }
}

pub fn ring(r: f32) -> Div {
    let w = RING_W;
    div().absolute().top(px(-w)).left(px(-w)).right(px(-w)).bottom(px(-w)).rounded(px(r + w)).border(px(w)).border_color(super::color::focus_ring())
}
pub const RING_W: f32 = 3.;

pub fn handle(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window.use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone()
}

pub fn control(e: Stateful<Div>, r: f32, bordered: bool, autofocus: bool, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    control_state(e, r, bordered, autofocus, true, window, cx).0
}

pub(crate) fn control_state(mut e: Stateful<Div>, r: f32, bordered: bool, autofocus: bool, draw_ring: bool, window: &mut Window, cx: &mut App) -> (Stateful<Div>, bool) {
    let Some(id) = e.interactivity().element_id.clone() else { return (e, false) };
    let h = handle(&id, window, cx);
    control_with_state(e, h, r, bordered, autofocus, draw_ring, window)
}

pub(crate) fn control_with_state(e: Stateful<Div>, h: FocusHandle, r: f32, bordered: bool, autofocus: bool, draw_ring: bool, window: &mut Window) -> (Stateful<Div>, bool) {
    if autofocus { self::autofocus(&h); }
    let shown = visible() && h.is_focused(window);
    let mut e = e.track_focus(&h).key_context("Button")
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
    if !shown { return (e, false) }
    let positioned = e.style().position.is_some();
    let e = e.when(!positioned, |d| d.relative()).opacity(1.).when(bordered && draw_ring, |d| d.border_color(super::color::ring())).when(draw_ring, |d| d.child(ring(r)));
    (e, true)
}

pub fn showing(id: &ElementId, window: &mut Window, cx: &mut App) -> bool { visible() && handle(id, window, cx).is_focused(window) }

pub fn keyboard_click(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |ev, window, cx| if matches!(ev, ClickEvent::Keyboard(_)) { f(ev, window, cx) }
}

pub fn on_button(window: &Window) -> bool { window.context_stack().iter().any(|c| c.contains("Button")) }

pub fn root<E: InteractiveElement>(e: E) -> E {
    e.capture_key_down(|_, window, _| { EAT_UP.with(|x| x.set(false)); set_visible(true, window) })
        .capture_key_up(|ev, window, _| if EAT_UP.with(|x| x.replace(false)) && matches!(ev.keystroke.key.as_str(), "enter" | "space") { window.prevent_default() })
        .capture_any_mouse_down(|_, window, _| set_visible(false, window))
        .on_key_down(|ev, window, cx| {
            if ev.keystroke.key != "tab" || ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control || ev.keystroke.modifiers.alt { return }
            step(!ev.keystroke.modifiers.shift, None, window, cx);
            cx.stop_propagation();
        })
}

pub fn eat_key_up() { EAT_UP.with(|x| x.set(true)) }

pub fn pick<T: PartialEq>(stops: &[T], at: Option<&T>, forward: bool) -> Option<usize> {
    let n = stops.len();
    if n == 0 { return None }
    Some(match at.and_then(|a| stops.iter().position(|s| s == a)) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if forward => 0,
        None => n - 1,
    })
}

pub fn stops(scope: Option<&FocusHandle>, window: &mut Window) -> Vec<FocusHandle> {
    let all = window.tab_stops();
    match scope { Some(s) => all.into_iter().filter(|h| h != s && s.contains(h, window)).collect(), None => all }
}

pub fn step(forward: bool, scope: Option<&FocusHandle>, window: &mut Window, cx: &mut App) -> bool {
    let stops = stops(scope, window);
    let at = window.focused(cx);
    let Some(i) = pick(&stops, at.as_ref(), forward) else { return false };
    window.focus(&stops[i], cx);
    set_visible(true, window);
    true
}

pub fn autofocus(handle: &FocusHandle) {
    AUTOFOCUS.with(|a| {
        let mut a = a.borrow_mut();
        a.retain(|h| h.upgrade().is_some());
        if a.len() > 64 { a.clear(); }
        a.push(handle.downgrade());
    });
}

pub fn enter_later(scope: &FocusHandle, window: &mut Window) {
    let scope = scope.clone();
    window.on_next_frame(move |window, cx| if scope.contains_focused(window, cx) { enter(&scope, false, window, cx) });
}

fn enter(scope: &FocusHandle, first: bool, window: &mut Window, cx: &mut App) {
    let marked = AUTOFOCUS.with(|a| a.borrow().iter().filter_map(|h| h.upgrade()).find(|h| h.is_rendered(window) && scope.contains(h, window)));
    let target = marked.or_else(|| if first { stops(Some(scope), window).into_iter().next() } else { None });
    if let Some(t) = target { window.focus(&t, cx); }
}

pub struct Scope { pub handle: FocusHandle, prev: Option<FocusHandle>, open: bool }
impl Scope {
    pub fn new(cx: &mut App) -> Self { Scope { handle: cx.focus_handle(), prev: None, open: false } }
    pub fn is_open(&self) -> bool { self.open }
    pub fn sync(&mut self, open: bool, window: &mut Window, cx: &mut App) {
        if open == self.open { return }
        self.open = open;
        if open {
            self.prev = window.focused(cx).filter(|f| *f != self.handle);
            window.focus(&self.handle, cx);
            let scope = self.handle.clone();
            window.on_next_frame(move |window, cx| if scope.contains_focused(window, cx) { enter(&scope, true, window, cx) });
        } else if let Some(p) = self.prev.take() && (self.handle.contains_focused(window, cx) || window.focused(cx).is_none()) {
            window.focus(&p, cx);
        }
    }
}

pub fn took(layer: &FocusHandle, back: Option<FocusHandle>, window: &Window) {
    let Some(back) = back.filter(|b| b != layer) else { return };
    RETURN.with(|r| {
        let mut r = r.borrow_mut();
        r.retain(|(l, b)| b.upgrade().is_some() && l.upgrade().is_some_and(|l| l.is_rendered(window) || !b.upgrade().is_some_and(|b| b.is_rendered(window))));
        r.push((layer.downgrade(), back.downgrade()));
    });
}

pub fn restore(window: &mut Window, cx: &mut App) -> bool {
    let back = RETURN.with(|r| {
        let mut r = r.borrow_mut();
        let i = r.iter().rposition(|(l, b)| !l.upgrade().is_some_and(|l| l.is_rendered(window)) && b.upgrade().is_some_and(|b| b.is_rendered(window)))?;
        let (_, b) = r.remove(i);
        b.upgrade()
    });
    match back { Some(b) => { window.focus(&b, cx); true } None => false }
}

pub fn trap<E: InteractiveElement>(e: E, scope: &FocusHandle) -> E {
    let s = scope.clone();
    e.track_focus(scope).on_key_down(move |ev, window, cx| {
        if ev.keystroke.key != "tab" || ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control || ev.keystroke.modifiers.alt { return }
        step(!ev.keystroke.modifiers.shift, Some(&s), window, cx);
        cx.stop_propagation();
    })
}

#[derive(IntoElement)]
pub struct Focusable { base: Stateful<Div>, r: f32, on: bool, off: bool, pick: Option<Pick> }
use super::base::element;
element!(Focusable, parent);
pub fn focusable(e: Stateful<Div>, r: f32) -> Focusable { Focusable { base: e, r, on: false, off: false, pick: None } }
impl Focusable {
    pub fn picked(mut self, on: bool) -> Self { self.on = on; self }
    pub fn disabled(mut self, off: bool) -> Self { self.off = off; self }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let f: Pick = std::rc::Rc::new(f);
        let g = f.clone();
        self.base = self.base.on_click(move |ev, window, cx| g(ev, window, cx));
        self.pick = Some(f);
        self
    }
}
impl RenderOnce for Focusable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement { member(self.base, self.r, self.on, self.off, self.pick, window, cx) }
}

pub type Pick = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
struct Member { handle: FocusHandle, on: bool, off: bool, pick: Option<Pick> }
#[derive(Default)]
struct Members { now: Vec<Member>, picks: bool, had_on: bool, had_focus: bool }
type Group = std::rc::Rc<RefCell<Members>>;

pub struct Roving { id: ElementId, child: AnyElement, picks: bool }
impl Roving {
    pub fn new(id: impl Into<ElementId>, child: impl IntoElement) -> Self { Roving { id: id.into(), child: child.into_any_element(), picks: false } }
    pub fn picks(mut self) -> Self { self.picks = true; self }
}
impl Element for Roving {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { Some(self.id.clone()) }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }
    fn request_layout(&mut self, id: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let g: Group = window.with_element_state(id.unwrap(), |s: Option<Group>, _| { let g = s.unwrap_or_default(); (g.clone(), g) });
        {
            let mut m = g.borrow_mut();
            m.had_on = m.now.iter().any(|x| x.on && !x.off);
            m.had_focus = m.now.iter().any(|x| x.handle.is_focused(window));
            m.picks = self.picks;
            m.now.clear();
        }
        let prev = GROUP.with(|c| c.replace(Some(g)));
        let l = self.child.request_layout(window, cx);
        GROUP.with(|c| *c.borrow_mut() = prev);
        (l, ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) { self.child.prepaint(window, cx); }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) { self.child.paint(window, cx) }
}

fn rove(key: &str) -> Option<i32> {
    Some(match key { "right" | "down" => 1, "left" | "up" => -1, "home" => i32::MIN, "end" => i32::MAX, _ => return None })
}

pub fn in_group() -> bool { GROUP.with(|c| c.borrow().is_some()) }

pub fn member(e: Stateful<Div>, r: f32, on: bool, off: bool, pick: Option<Pick>, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    member_state(e, r, on, off, pick, true, window, cx).0
}

pub(crate) fn member_state(mut e: Stateful<Div>, r: f32, on: bool, off: bool, pick: Option<Pick>, draw_ring: bool, window: &mut Window, cx: &mut App) -> (Stateful<Div>, bool) {
    let Some(group) = GROUP.with(|c| c.borrow().clone()) else { return if off { (e, false) } else { control_state(e, r, false, false, draw_ring, window, cx) } };
    let Some(id) = e.interactivity().element_id.clone() else { return (e, false) };
    let h = handle(&id, window, cx);
    let at = { let mut g = group.borrow_mut(); g.now.push(Member { handle: h.clone(), on, off, pick }); g.now.len() - 1 };
    let stop = !off && {
        let g = group.borrow();
        let focused = h.is_focused(window);
        if g.had_focus { focused } else { on || (at == 0 && !g.had_on) }
    };
    let h = h.tab_stop(stop);
    if off { return (e, false) }
    let shown = visible() && h.is_focused(window);
    let g2 = group.clone();
    let mut e = e.track_focus(&h).key_context("Button")
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_key_down(move |ev: &KeyDownEvent, window, cx| {
            let k = &ev.keystroke;
            if k.modifiers.modified() { return }
            let Some(step) = rove(k.key.as_str()) else { return };
            let g = g2.borrow();
            let on: Vec<bool> = g.now.iter().map(|m| !m.off).collect();
            let at = g.now.iter().position(|m| m.handle.is_focused(window));
            let Some(to) = super::menu::next_row(&on, at, step) else { return };
            let m = &g.now[to];
            window.focus(&m.handle, cx);
            show(window);
            if g.picks && let Some(p) = &m.pick {
                let ev = ClickEvent::Keyboard(KeyboardClickEvent { button: KeyboardButton::Enter, bounds: Bounds::default() });
                p(&ev, window, cx);
            }
            cx.stop_propagation();
        });
    if !shown { return (e, false) }
    let positioned = e.style().position.is_some();
    (e.when(!positioned, |d| d.relative()).when(draw_ring, |d| d.child(ring(r))), true)
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn tab_wraps_round() {
        let s = ["a", "b", "c"];
        assert_eq!(pick(&s, Some(&"a"), true), Some(1));
        assert_eq!(pick(&s, Some(&"c"), true), Some(0), "past the last: the first");
        assert_eq!(pick(&s, Some(&"a"), false), Some(2), "before the first: the last");
        assert_eq!(pick(&s, Some(&"b"), false), Some(0));
    }

    #[test]
    fn from_outside_the_first_or_last() {
        let s = ["a", "b", "c"];
        assert_eq!(pick(&s, None, true), Some(0));
        assert_eq!(pick(&s, Some(&"z"), true), Some(0), "the trap's own container: its first control");
        assert_eq!(pick(&s, Some(&"z"), false), Some(2));
        assert_eq!(pick::<&str>(&[], None, true), None);
        assert_eq!(pick(&["a"], Some(&"a"), true), Some(0), "one stop keeps it");
    }

    #[test]
    fn roving_group_flag_and_keys() {
        assert!(!super::in_group());
        let g: super::Group = Default::default();
        let prev = super::GROUP.with(|c| c.replace(Some(g)));
        assert!(super::in_group());
        super::GROUP.with(|c| *c.borrow_mut() = prev);
        assert!(!super::in_group());
        assert_eq!(super::rove("right"), Some(1));
        assert_eq!(super::rove("down"), Some(1));
        assert_eq!(super::rove("left"), Some(-1));
        assert_eq!(super::rove("up"), Some(-1));
        assert_eq!(super::rove("home"), Some(i32::MIN));
        assert_eq!(super::rove("end"), Some(i32::MAX));
        assert_eq!(super::rove("enter"), None);
    }
}
