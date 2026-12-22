use super::BoardView;
use super::app_state::ToolType;
use super::bounds::get_element_bounds;
use super::collision::{FrameNameBounds, HitTestArgs, hit_element_bound_text, hit_element_bounding_box, hit_element_itself};
use super::consts::DEFAULT_COLLISION_THRESHOLD;
use super::handles::has_bounding_box;
use super::tools;
use super::types::Element;
use super::viewport::{Viewport, zoom_by_pinch};
use gpui::*;
use rustc_hash::FxHashMap;

pub enum Gesture {
    Pan { from: Point<Pixels>, scroll: (f64, f64), button: MouseButton, engaged: bool },
    Select(Box<tools::selection::SelectGesture>),
    Shape(tools::shape::ShapeGesture),
    Linear(tools::linear::LinearGesture),
    FreeDraw(tools::freedraw::FreeDrawGesture),
    Autoshape(tools::autoshape::AutoshapeGesture),
    Lasso(tools::lasso::LassoGesture),
    Eraser(tools::eraser::EraserGesture),
    Text(tools::text::TextDrag),
    ScrollBar { horizontal: bool, last: Point<Pixels> },
    TextPending(tools::text::Pending),
    ToolDrag(tools::shape::ToolDrag),
    Stats(Box<super::chrome::stats::StatsDrag>),
    Laser,
    Bucket([f64; 2]),
    CardPort,
}

pub(crate) const MOVE: CursorStyle = CursorStyle::Move;

pub(crate) fn scroll_bars() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("FDL_BOARD_SCROLL_BARS").as_deref() == Ok("1"));
    *ON
}

const RIGHT_PAN_THRESHOLD: f32 = 5.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mods { pub shift: bool, pub alt: bool, pub cmd: bool, pub ctrl: bool }
impl Mods {
    pub fn of(m: &Modifiers) -> Mods { Mods { shift: m.shift, alt: m.alt, cmd: m.platform, ctrl: m.control } }
    pub fn ctrl_or_cmd(&self) -> bool { if cfg!(target_os = "macos") { self.cmd } else { self.ctrl } }
    pub fn linear(&self) -> super::linear::Modifiers { super::linear::Modifiers { shift: self.shift, alt: self.alt, ctrl_or_cmd: self.ctrl_or_cmd() } }
    pub fn snap(&self) -> Option<super::snapping::SnapModifiers> { Some(super::snapping::SnapModifiers { ctrl_or_cmd: self.ctrl_or_cmd() }) }
}

pub fn canvas_element(me: &BoardView, cx: &mut Context<BoardView>) -> impl IntoElement {
    let (bounds, painter, entity) = (me.bounds.clone(), me.painter.clone(), cx.entity().downgrade());
    let overlay = super::overlay::build(me);
    let fit = entity.clone();
    canvas(
        move |b, window, cx| {
            bounds.set(b);
            if let Some(e) = fit.upgrade() { e.update(cx, |v, cx| if !v.fitted { v.first_view(cx) }); }
            window.insert_hitbox(b, HitboxBehavior::Normal)
        },
        move |b, hitbox, window, cx| {
            let Some(e) = entity.upgrade() else { return };
            let ring = e.read(cx).eraser_ring();
            let (scene, files, faded, view, bg, pending) = e.update(cx, |v, _| {
                let bg = super::render::color(super::color::color_or_black(&v.app.view_background_color), 1.);
                let mut faded = v.faded.clone();
                if let Some(t) = &v.text { faded.insert(t.session.element_id.clone(), 0.); }
                let mut pending = v.flowchart.pending_nodes.clone().filter(|n| !n.is_empty());
                for n in pending.iter().flatten() { faded.insert(n.id.clone(), (super::consts::ELEMENT_READY_TO_ERASE_OPACITY / 100.) as f32); }
                if let Some(Gesture::ToolDrag(t)) = &v.gesture && let Some(e) = &t.preview {
                    faded.insert(e.id.clone(), tools::shape::TOOL_DRAG_PREVIEW_OPACITY);
                    pending.get_or_insert_with(Vec::new).push(e.clone());
                }
                painter.borrow_mut().cropping = v.app.cropping_element_id.clone();
                painter.borrow_mut().grid = v.app.grid_mode_enabled.then_some((v.app.grid_size, v.app.grid_step));
                (std::mem::take(&mut v.scene), std::mem::take(&mut v.files), faded, v.view(), bg, pending)
            });
            match pending {
                Some(nodes) => {
                    let mut with = scene.clone();
                    with.insert_elements_at_index(nodes, None);
                    painter.borrow_mut().paint_scene(&with, &files, bg, &faded, view, b, window, cx);
                }
                None => painter.borrow_mut().paint_scene(&scene, &files, bg, &faded, view, b, window, cx),
            }
            let shown = painter.borrow().shown;
            let icons = e.update(cx, |v, cx| {
                v.scene = scene;
                v.files = files;
                let outside = shown == 0 && v.scene.non_deleted_len() > 0 && v.text.is_none();
                if outside != v.scrolled_outside { v.scrolled_outside = outside; cx.notify(); }
                super::links::icons(v, &faded)
            });
            if !icons.is_empty() { window.with_content_mask(Some(ContentMask { bounds: b }), |window| super::links::paint_icons(&icons, bg, window, cx)); }
            window.with_content_mask(Some(ContentMask { bounds: b }), |window| overlay.paint(window));
            if let Some(r) = ring { eraser_ring(r, &hitbox, b, &entity, window); }
        },
    )
    .absolute()
    .size_full()
}

fn eraser_ring(r: f32, hitbox: &Hitbox, b: Bounds<Pixels>, board: &WeakEntity<BoardView>, window: &mut Window) {
    let board = board.clone();
    window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble { let _ = board.update(cx, |_, cx| cx.notify()); }
    });
    if !window.is_window_hovered() || !hitbox.is_hovered(window) { return }
    let c = window.mouse_position();
    let (ring, fill) = if crate::theme::dark() { (gpui::white(), gpui::black()) } else { (gpui::black(), gpui::white()) };
    let d = px(r * 2.);
    window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
        window.paint_quad(quad(Bounds::new(point(c.x - px(r), c.y - px(r)), size(d, d)), px(r), fill, px(1.), ring, BorderStyle::Solid));
    });
}

impl BoardView {
    pub(crate) fn eraser_ring(&self) -> Option<f32> {
        (cursor(self) == CursorStyle::None).then(|| (2.25 * self.app.zoom as f32).max(5.))
    }
}

pub fn cursor(me: &BoardView) -> CursorStyle {
    match &me.gesture {
        Some(Gesture::Pan { engaged: true, .. }) => CursorStyle::ClosedHand,
        Some(Gesture::Pan { .. }) => me.hover_cursor,
        Some(Gesture::ScrollBar { .. }) => CursorStyle::Arrow,
        Some(Gesture::Stats(_)) => CursorStyle::ResizeLeftRight,
        Some(Gesture::Select(s)) if s.resize.is_some() => me.hover_cursor,
        Some(Gesture::Select(s)) if s.arrow_label => CursorStyle::ClosedHand,
        Some(Gesture::Select(s)) if s.dragged => MOVE,
        _ if me.space || me.app.active_tool.ty == ToolType::Hand || view_grabs(me) => CursorStyle::OpenHand,
        Some(Gesture::Eraser(_)) => CursorStyle::None,
        _ => me.hover_cursor,
    }
}

pub fn css_cursor(s: &str) -> CursorStyle {
    match s {
        "ns-resize" => CursorStyle::ResizeUpDown,
        "ew-resize" => CursorStyle::ResizeLeftRight,
        "nwse-resize" => CursorStyle::ResizeUpLeftDownRight,
        "nesw-resize" => CursorStyle::ResizeUpRightDownLeft,
        "grab" => CursorStyle::OpenHand,
        "move" => MOVE,
        _ => CursorStyle::Arrow,
    }
}

pub fn capture_layer(me: &BoardView, cx: &mut Context<BoardView>) -> Option<Div> {
    me.gesture.as_ref()?;
    let view = cx.entity().downgrade();
    let listen = canvas(|_, _, _| {}, move |_, _, window, _| {
        let v2 = view.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble { let _ = view.update(cx, |me, cx| moved(me, ev, window, cx)); }
        });
        window.on_mouse_event(move |ev: &MousePressureEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble { let _ = v2.update(cx, |me, _| tools::freedraw::pressure(me, ev)); }
        });
    }).absolute().size_full();
    Some(div().absolute().inset_0().occlude().cursor(cursor(me)).on_scroll(cx.listener(wheel)).child(crate::zoom::pinch_area(cx.listener(pinch))).child(listen))
}

pub fn listeners(d: Stateful<Div>, cx: &mut Context<BoardView>) -> Stateful<Div> {
    d.on_scroll(cx.listener(wheel))
        .child(crate::zoom::pinch_area(cx.listener(pinch)))
        .on_mouse_down(MouseButton::Left, cx.listener(down))
        .on_mouse_down(MouseButton::Middle, cx.listener(down))
        .on_mouse_down(MouseButton::Right, cx.listener(right_down))
        .on_mouse_move(cx.listener(moved))
        .on_mouse_pressure(cx.listener(|me, ev: &MousePressureEvent, _, _| tools::freedraw::pressure(me, ev)))
        .on_mouse_up(MouseButton::Left, cx.listener(up))
        .on_mouse_up(MouseButton::Middle, cx.listener(up))
        .on_mouse_up(MouseButton::Right, cx.listener(up))
        .on_mouse_up_out(MouseButton::Left, cx.listener(up))
        .on_mouse_up_out(MouseButton::Middle, cx.listener(up))
        .on_mouse_up_out(MouseButton::Right, cx.listener(up))
        .on_drop(cx.listener(|me, paths: &ExternalPaths, window, cx| tools::image::drop_files(me, paths.paths().to_vec(), window, cx)))
        .on_drop(cx.listener(|me, d: &super::library::LibraryDrag, window, cx| super::library::dropped(me, d, window, cx)))
        .on_key_down(cx.listener(|me, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key == "space" && !me.space && me.focus.is_focused(window) { me.space = true; cx.notify(); }
        }))
        .on_key_up(cx.listener(|me, ev: &KeyUpEvent, window, cx| {
            if ev.keystroke.key == "space" && me.space { me.space = false; cx.notify(); }
            super::keys::key_up(me, ev, cx);
            tools::flowchart::key_up(me, ev, window, cx);
        }))
        .on_modifiers_changed(cx.listener(|me, ev: &ModifiersChangedEvent, window, cx| {
            super::eye_dropper::bucket_alt(me, ev.modifiers.alt, window, cx);
            tools::flowchart::modifiers_changed(me, ev, window, cx);
            let cmd = Mods::of(&ev.modifiers).ctrl_or_cmd();
            me.app.is_binding_enabled = me.app.binding_preference != cmd;
            let p = me.pointer;
            hover(me, p, Mods::of(&ev.modifiers), window, cx);
        }))
}

fn wheel(me: &mut BoardView, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<BoardView>) {
    cx.stop_propagation();
    let (dx, dy) = match ev.delta {
        ScrollDelta::Pixels(p) => (-f32::from(p.x) as f64, -f32::from(p.y) as f64),
        ScrollDelta::Lines(l) => (-l.x as f64 * 40., -l.y as f64 * 40.),
    };
    let pan = match &me.gesture { Some(Gesture::Pan { button, .. }) => Some(*button), _ => None };
    let w = super::viewport::Wheel { dx, dy, shift: ev.modifiers.shift, zoom_modifier: ev.modifiers.platform || ev.modifiers.control,
        wheel_button: pan == Some(MouseButton::Middle), panning: pan.is_some(), mouse: me.app.input_device.resolve() == super::app_state::InputDevice::Mouse };
    let at = [f32::from(ev.position.x) as f64, f32::from(ev.position.y) as f64];
    let Some(next) = super::viewport::wheel_viewport(w, at, me.viewport(), me.canvas()) else { return };
    me.set_viewport(next, cx);
    if let Some(Gesture::Pan { from, scroll, .. }) = &mut me.gesture { (*from, *scroll) = (ev.position, (next.scroll_x, next.scroll_y)); }
    if me.app.active_tool.ty == ToolType::Text { let p = me.pointer; hover(me, p, Mods::of(&ev.modifiers), window, cx); }
}

fn pinch(me: &mut BoardView, ev: &PinchEvent, _: &mut Window, cx: &mut Context<BoardView>) {
    cx.stop_propagation();
    let next = zoom_by_pinch(f32::from(ev.position.x) as f64, f32::from(ev.position.y) as f64, ev.delta as f64, me.viewport(), me.canvas());
    me.set_viewport(next, cx);
}

fn down(me: &mut BoardView, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<BoardView>) {
    me.focus(window, cx);
    super::chrome::hints::hide(me);
    me.pointer = ev.position;
    me.menu = None;
    me.help = false;
    me.convert = None;
    me.snap_lines.clear();
    if me.text.is_some() {
        super::text_editor::submit(me, false, window, cx);
        if me.app.active_tool.ty != ToolType::Selection || ev.click_count > 1 { cx.notify(); return; }
    }
    if me.frame_name.is_some() { super::frame_name::end(me, cx); }
    if me.gesture.is_some() { return; }
    if ev.button == MouseButton::Middle || me.space || me.app.active_tool.ty == ToolType::Hand || view_grabs(me) {
        let v = me.viewport();
        me.gesture = Some(Gesture::Pan { from: ev.position, scroll: (v.scroll_x, v.scroll_y), button: ev.button, engaged: true });
        cx.notify();
        return;
    }
    if me.multi.is_none() && let Some(horizontal) = me.scroll_bar_at(ev.position) {
        me.gesture = Some(Gesture::ScrollBar { horizontal, last: ev.position });
        cx.notify();
        return;
    }
    let mods = Mods::of(&ev.modifiers);
    let p = me.scene_point(ev.position);
    if tools::text::auto_resize_handle_down(me, p, cx) { return; }
    if ev.click_count == 2 && matches!(me.app.active_tool.ty, ToolType::Selection | ToolType::Lasso) && me.multi.is_none()
        && !(mods.alt && !mods.ctrl_or_cmd() && me.app.cropping_element_id.is_none()) {
        tools::selection::double_click(me, p, mods, window, cx);
        return;
    }
    match me.app.active_tool.ty {
        ToolType::Selection | ToolType::Lasso => tools::selection::down(me, p, mods, window, cx),
        ToolType::Text => tools::text::down(me, p, mods, window, cx),
        ToolType::Arrow | ToolType::Line => tools::linear::down(me, p, mods, window, cx),
        ToolType::FreeDraw => tools::freedraw::down(me, p, mods, cx),
        ToolType::Autoshape => tools::autoshape::down(me, p, mods, cx),
        ToolType::Eraser => tools::eraser::down(me, p, cx),
        ToolType::Laser => tools::laser::down(me, p, cx),
        ToolType::BucketFill => tools::bucket::down(me, p, cx),
        ToolType::Image => {}
        ToolType::Rectangle | ToolType::Diamond | ToolType::Ellipse | ToolType::Frame | ToolType::MagicFrame | ToolType::StickyNote | ToolType::Embeddable => tools::shape::down(me, p, mods, cx),
        _ => {}
    }
    cx.notify();
}

fn right_down(me: &mut BoardView, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<BoardView>) {
    me.focus(window, cx);
    me.convert = None;
    super::chrome::hints::hide(me);
    me.pointer = ev.position;
    me.finish_pending(window, cx);
    if me.gesture.is_some() { return; }
    me.menu = None;
    let v = me.viewport();
    me.gesture = Some(Gesture::Pan { from: ev.position, scroll: (v.scroll_x, v.scroll_y), button: MouseButton::Right, engaged: false });
    cx.notify();
}

fn open_context_menu(me: &mut BoardView, pos: Point<Pixels>, cx: &mut Context<BoardView>) {
    let p = me.scene_point(pos);
    let hit = me.element_at(p, false, false).map(|e| e.id.clone());
    let on_selection = match hit {
        Some(id) => {
            if !me.app.selected_element_ids.contains(&id) {
                tools::selection::select_only(me, &[id], false);
                me.commit(None, cx);
            }
            true
        }
        None => {
            if !me.app.selected_element_ids.is_empty() && !tools::selection::hits_selection_box(me, p) {
                me.clear_selection();
                me.set_linear(None);
                me.commit(None, cx);
            }
            !me.app.selected_element_ids.is_empty()
        }
    };
    me.menu = Some((pos, on_selection));
    cx.notify();
}

fn moved(me: &mut BoardView, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<BoardView>) {
    me.pointer = ev.position;
    let mods = Mods::of(&ev.modifiers);
    let finished = ev.pressed_button.is_none() && me.gesture.as_ref().is_some_and(|g| !matches!(g, Gesture::Linear(l) if l.multi_click));
    if finished {
        let pos = ev.position;
        finish(me, pos, mods, window, cx);
    }
    let Some(g) = me.gesture.take() else {
        if !finished { me.chrome_quiet.set(true); }
        hover(me, ev.position, mods, window, cx);
        if !finished { end_quiet(cx); }
        return;
    };
    let select = matches!(g, Gesture::Select(_));
    let p = me.scene_point(ev.position);
    me.app.active_locked_id = None;
    let g = match g {
        Gesture::Pan { from, scroll, button, engaged: false } => {
            let d = ev.position - from;
            let far = f32::from(d.x).hypot(f32::from(d.y)) > RIGHT_PAN_THRESHOLD;
            let v = me.viewport();
            Some(if far { Gesture::Pan { from: ev.position, scroll: (v.scroll_x, v.scroll_y), button, engaged: true } } else { Gesture::Pan { from, scroll, button, engaged: false } })
        }
        Gesture::Pan { from, scroll, button, engaged } => {
            let v = me.viewport();
            let (dx, dy) = (f32::from(ev.position.x - from.x) as f64, f32::from(ev.position.y - from.y) as f64);
            me.set_viewport(Viewport { scroll_x: scroll.0 + dx / v.zoom, scroll_y: scroll.1 + dy / v.zoom, ..v }, cx);
            Some(Gesture::Pan { from, scroll, button, engaged })
        }
        Gesture::Select(s) => tools::selection::drag(me, *s, p, mods, window, cx),
        Gesture::Shape(s) => tools::shape::drag(me, s, p, mods, cx),
        Gesture::Linear(l) => tools::linear::drag(me, l, p, mods, cx),
        Gesture::FreeDraw(f) => tools::freedraw::drag(me, f, p, cx),
        Gesture::Autoshape(g) => tools::autoshape::drag(me, g, p, cx),
        Gesture::Lasso(l) => tools::lasso::drag(me, l, p, mods, cx),
        Gesture::Eraser(e) => tools::eraser::drag(me, e, p, mods, cx),
        Gesture::Text(t) => tools::text::drag_text(me, t, p, mods),
        Gesture::TextPending(t) => tools::text::pending_drag(me, t, p, mods, window, cx),
        Gesture::ToolDrag(t) => tools::shape::tool_drag(me, t, ev.position, mods),
        Gesture::Stats(mut d) => { super::chrome::stats::drag(me, &mut d, ev.position, mods.shift, cx); Some(Gesture::Stats(d)) }
        Gesture::Laser => tools::laser::drag(me, p, cx),
        Gesture::Bucket(at) => Some(Gesture::Bucket(at)),
        Gesture::CardPort => super::note_card::drag_port(me, p, ev.position, mods, cx),
        Gesture::ScrollBar { horizontal, last } => {
            let d = if horizontal { f32::from(ev.position.x - last.x) } else { f32::from(ev.position.y - last.y) } as f64;
            let next = super::scrollbars::drag_scroll_bar(me.viewport(), &me.scroll_bars(), horizontal, d);
            me.set_viewport(next, cx);
            Some(Gesture::ScrollBar { horizontal, last: ev.position })
        }
    };
    if me.gesture.is_none() { me.gesture = g; }
    let quiet = select && !finished;
    if quiet { me.chrome_quiet.set(true); }
    cx.notify();
    if quiet { end_quiet(cx); }
}

pub(crate) fn end_quiet(cx: &mut Context<BoardView>) {
    let board = cx.weak_entity();
    cx.defer(move |cx| { let _ = board.update(cx, |me, _| me.chrome_quiet.set(false)); });
}

fn up(me: &mut BoardView, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<BoardView>) {
    me.pointer = ev.position;
    if ev.button == MouseButton::Left && me.gesture.is_none() && (super::note_card::release_control(me, ev.position, cx) || super::links::release(me, ev.position, window, cx)) { return; }
    let ends = match &me.gesture { Some(Gesture::Pan { button, .. }) => *button == ev.button, Some(_) => ev.button == MouseButton::Left, None => true };
    if !ends { return; }
    finish(me, ev.position, Mods::of(&ev.modifiers), window, cx);
}

fn finish(me: &mut BoardView, pos: Point<Pixels>, mods: Mods, window: &mut Window, cx: &mut Context<BoardView>) {
    let Some(g) = me.gesture.take() else { return };
    let p = me.scene_point(pos);
    me.snap_lines.clear();
    me.origin_snap_offset = None;
    me.app.frame_to_highlight = None;
    match g {
        Gesture::Pan { button: MouseButton::Right, engaged: false, .. } => { open_context_menu(me, pos, cx); return; }
        Gesture::Pan { button: MouseButton::Left, .. } if me.app.view_mode_enabled && !me.app.selected_element_ids.is_empty() => { me.clear_selection(); me.set_linear(None); me.commit(None, cx); }
        Gesture::Pan { .. } => {}
        Gesture::Select(s) => tools::selection::up(me, *s, p, mods, window, cx),
        Gesture::Shape(s) => tools::shape::up(me, s, p, mods, window, cx),
        Gesture::Linear(l) => tools::linear::up(me, l, p, mods, cx),
        Gesture::FreeDraw(f) => tools::freedraw::up(me, f, p, cx),
        Gesture::Autoshape(g) => tools::autoshape::up(me, g, p, cx),
        Gesture::Lasso(l) => tools::lasso::up(me, l, cx),
        Gesture::Eraser(e) => tools::eraser::up(me, e, p, cx),
        Gesture::Text(_) => me.commit(None, cx),
        Gesture::ScrollBar { .. } => {}
        Gesture::TextPending(t) => tools::text::pending_up(me, t, p, mods, window, cx),
        Gesture::ToolDrag(t) => tools::shape::tool_drop(me, t, pos, window, cx),
        Gesture::Stats(d) => super::chrome::stats::drag_end(me, &d, cx),
        Gesture::Laser => tools::laser::up(me, pos, window, cx),
        Gesture::Bucket(at) => tools::bucket::up(me, at, cx),
        Gesture::CardPort => super::note_card::up_port(me, window, cx),
    }
    hover(me, pos, mods, window, cx);
    cx.notify();
}

pub fn hover(me: &mut BoardView, pos: Point<Pixels>, mods: Mods, _: &mut Window, cx: &mut Context<BoardView>) {
    if me.gesture.as_ref().is_some_and(|g| !matches!(g, Gesture::Linear(l) if l.multi_click)) { return; }
    if me.multi.is_none() && me.scroll_bar_at(pos).is_some() {
        if me.hover_cursor != CursorStyle::Arrow { me.hover_cursor = CursorStyle::Arrow; cx.notify(); }
        return;
    }
    if view_grabs(me) {
        if me.hover_cursor != CursorStyle::OpenHand { me.hover_cursor = CursorStyle::OpenHand; cx.notify(); }
        return;
    }
    let p = me.scene_point(pos);
    let ty = me.app.active_tool.ty;
    if ty != ToolType::Text && me.text_tool_hover.take().is_some() { cx.notify(); }
    if !matches!(ty, ToolType::Selection | ToolType::Lasso | ToolType::Laser) && me.links.hover.take().is_some() { cx.notify(); }
    if !matches!(ty, ToolType::Selection | ToolType::Lasso)
        && (me.note_cards.hovered_card.take().is_some()
            | me.note_cards.hovered_port.take().is_some()
            | me.note_cards.hovered_control.take().is_some())
    {
        cx.notify();
    }
    if matches!(ty, ToolType::Selection | ToolType::Lasso | ToolType::Text | ToolType::Eraser) && me.gesture.is_none() && tools::text::hits_auto_resize_handle(me, p) {
        if me.text_tool_hover.take().is_some() { cx.notify(); }
        if me.hover_cursor != CursorStyle::PointingHand { me.hover_cursor = CursorStyle::PointingHand; cx.notify(); }
        return;
    }
    let cursor = match ty {
        ToolType::Selection | ToolType::Lasso => tools::selection::hover(me, p, mods, cx),
        ToolType::Arrow | ToolType::Line => { tools::linear::hover(me, p, mods, cx); CursorStyle::Crosshair }
        ToolType::Text => tools::text::hover(me, p, mods, cx),
        ToolType::Hand => CursorStyle::OpenHand,
        ToolType::Eraser => CursorStyle::None,
        ToolType::Image => CursorStyle::Arrow,
        ToolType::Laser => super::links::hover(me, p, cx).unwrap_or(CursorStyle::Crosshair),
        _ => CursorStyle::Crosshair,
    };
    origin_snap(me, p, mods, cx);
    if cursor != me.hover_cursor { me.hover_cursor = cursor; cx.notify(); }
}

fn origin_snap(me: &mut BoardView, p: [f64; 2], mods: Mods, cx: &mut Context<BoardView>) {
    use super::snapping::{get_snap_lines_at_pointer, is_active_tool_non_linear_snappable};
    let ty = me.app.active_tool.ty;
    let (offset, lines) = if is_active_tool_non_linear_snappable(ty) && ty != ToolType::Text {
        let (o, l) = get_snap_lines_at_pointer(me.scene.elements_including_deleted(), &me.snap_ctx(false), p, mods.snap(), &me.scene);
        (Some(o), l)
    } else if me.snap_lines.is_empty() { return } else { (None, vec![]) };
    if me.snap_lines != lines || (offset.is_some() && me.origin_snap_offset != offset) {
        me.snap_lines = lines;
        if offset.is_some() { me.origin_snap_offset = offset; }
        cx.notify();
    }
}

impl BoardView {
    pub(crate) fn content_bounds(&self) -> Option<[f64; 4]> {
        let key = (self.scene.change_nonce(), self.scene.elements_including_deleted().len());
        if let Some((k, b)) = *self.content.borrow() && k == key { return b; }
        let b = self.scene.non_deleted_elements().map(|e| self.aabb(e)).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        *self.content.borrow_mut() = Some((key, b));
        b
    }

    pub(crate) fn scroll_bars(&self) -> super::scrollbars::ScrollBars {
        if !scroll_bars() { return Default::default(); }
        let c = self.canvas();
        super::scrollbars::get_scroll_bars(self.content_bounds(), c.width, c.height, self.viewport())
    }

    pub(crate) fn scroll_bar_at(&self, pos: Point<Pixels>) -> Option<bool> {
        let o = self.bounds.get().origin;
        let (h, v) = super::scrollbars::is_over_scroll_bars(&self.scroll_bars(), f32::from(pos.x - o.x) as f64, f32::from(pos.y - o.y) as f64);
        if h { Some(true) } else if v { Some(false) } else { None }
    }

    pub fn scroll_back_to_content(&mut self, cx: &mut Context<Self>) {
        let els: Vec<Element> = super::utils::get_visible_elements(self.scene.elements_including_deleted()).cloned().collect();
        let common = (!els.is_empty()).then(|| super::bounds::get_common_bounds(&els, &self.scene));
        let (v, c) = (self.viewport(), self.canvas());
        let (x, y) = super::viewport::get_scroll_to_content_state(common, |p| super::bounds::get_closest_element_bounds(&els, p, &self.scene), v, c);
        self.set_viewport(Viewport { scroll_x: x, scroll_y: y, ..v }, cx);
    }

    pub(crate) fn hit_threshold(&self, e: &Element) -> f64 { (e.stroke_width / 2. + 0.1).max(0.85 * (DEFAULT_COLLISION_THRESHOLD / self.app.zoom)) }

    fn aabb(&self, e: &Element) -> [f64; 4] {
        let mut c = self.aabbs.borrow_mut();
        if let Some((v, n, b)) = c.get(&e.id) && *v == e.version && *n == e.version_nonce { return *b; }
        let mut b = get_element_bounds(e, &self.scene, false);
        if let Some(t) = e.bound_text_id().and_then(|id| self.scene.get_element(id)) {
            let tb = get_element_bounds(t, &self.scene, false);
            b = [b[0].min(tb[0]), b[1].min(tb[1]), b[2].max(tb[2]), b[3].max(tb[3])];
        }
        if e.is_frame_like() { b[1] -= 40.; }
        let pad = e.stroke_width + 4.;
        let b = [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad];
        c.insert(e.id.clone(), (e.version, e.version_nonce, b));
        b
    }

    fn frame_name_bounds(&self, e: &Element) -> Option<FrameNameBounds> {
        if !e.is_frame_like() { return None; }
        let (_, b) = self.frame_labels.iter().find(|(id, _)| *id == e.id)?;
        let v = self.view();
        let [x, y] = v.to_scene(b.origin);
        let z = v.zoom as f64;
        Some(FrameNameBounds { x, y, width: f32::from(b.size.width) as f64 / z, height: f32::from(b.size.height) as f64 / z })
    }

    pub(crate) fn hit_element(&self, p: [f64; 2], e: &Element, consider_bbox: bool) -> bool {
        let t = self.hit_threshold(e);
        let b = self.aabb(e);
        if p[0] < b[0] - t || p[0] > b[2] + t || p[1] < b[1] - t || p[1] > b[3] + t { return false; }
        if consider_bbox && self.app.selected_element_ids.contains(&e.id) && has_bounding_box(&[e], self.linear_editing(), false) && hit_element_bounding_box(p, e, &self.scene, t) {
            return true;
        }
        if hit_element_bound_text(p, e, &self.scene) { return true; }
        let mut a = HitTestArgs::new(p, e, t, &self.scene);
        a.frame_name_bound = self.frame_name_bounds(e);
        hit_element_itself(&a)
    }

    pub(crate) fn linear_editing(&self) -> bool { self.linear.as_ref().is_some_and(|l| l.is_editing || l.is_dragging) }

    pub(crate) fn text_container_at(&self, p: [f64; 2]) -> Option<String> {
        let t = |e: &Element| self.hit_threshold(e);
        let clipped = |e: &Element| self.clipped_by_frame(p, e);
        super::text_tool::get_text_bindable_container_at_position(self.scene.non_deleted_elements(), &self.scene, p, &t, &clipped).map(|e| e.id.clone())
    }

    fn clipped_by_frame(&self, p: [f64; 2], e: &Element) -> bool {
        let Some(f) = e.frame_id.as_deref().and_then(|f| self.scene.get_non_deleted_element(f)) else { return false };
        self.app.frame_rendering.enabled && self.app.frame_rendering.clip && super::bounds::is_frame_clippable(e, &self.scene)
            && !super::frame::is_cursor_in_frame(p[0], p[1], f, &self.scene)
    }

    pub(crate) fn elements_at(&self, p: [f64; 2], include_bound_text: bool, include_locked: bool) -> Vec<&Element> {
        let keep = |e: &&Element| !e.is_deleted && (include_locked || !e.locked) && (include_bound_text || !e.is_bound_to_container())
            && self.hit_element(p, e, true) && !self.clipped_by_frame(p, e);
        match self.hit_candidates(p) {
            Some(c) => { let els = self.scene.elements_including_deleted(); c.into_iter().map(|i| &els[i as usize]).filter(keep).collect() }
            None => self.scene.non_deleted_elements().filter(keep).collect(),
        }
    }

    fn hit_candidates(&self, p: [f64; 2]) -> Option<Vec<u32>> {
        let key = (self.scene.change_nonce(), self.scene.elements_including_deleted().len());
        let mut h = self.hits.borrow_mut();
        if h.key != Some(key) { *h = HitIndex { key: Some(key), ..Default::default() }; return None; }
        if !h.built {
            let els = self.scene.elements_including_deleted();
            h.build(els.iter().enumerate().filter(|(_, e)| !e.is_deleted).map(|(i, e)| (i as u32, self.aabb(e), e.stroke_width)));
        }
        let t = (h.stroke / 2. + 0.1).max(0.85 * (DEFAULT_COLLISION_THRESHOLD / self.app.zoom));
        h.query(p, t)
    }

    pub(crate) fn element_at(&self, p: [f64; 2], include_bound_text: bool, include_locked: bool) -> Option<&Element> {
        let all = self.elements_at(p, include_bound_text, include_locked);
        self.pick_from(p, &all)
    }

    pub(crate) fn pick_from<'a>(&self, p: [f64; 2], all: &[&'a Element]) -> Option<&'a Element> {
        match all.len() {
            0 => None,
            1 => Some(all[0]),
            n => {
                let top = all[n - 1];
                let mut a = HitTestArgs::new(p, top, self.hit_threshold(top) / 2., &self.scene);
                a.frame_name_bound = self.frame_name_bounds(top);
                Some(if hit_element_itself(&a) { top } else { all[n - 2] })
            }
        }
    }

    pub(crate) fn top_frame_at(&self, p: [f64; 2], exclude: &std::collections::BTreeSet<String>) -> Option<String> {
        self.scene.non_deleted_frame_likes().filter(|f| !exclude.contains(&f.id) && super::frame::is_cursor_in_frame(p[0], p[1], f, &self.scene)).last().map(|f| f.id.clone())
    }

    pub(crate) fn grid(&self, mods: Mods) -> Option<f64> { (self.app.grid_mode_enabled && !mods.ctrl_or_cmd()).then_some(self.app.grid_size) }

    pub(crate) fn snap_ctx(&self, dragging: bool) -> super::snapping::SnapCtx<'_> {
        let c = self.canvas();
        super::snapping::SnapCtx { app: &self.app, width: c.width, height: c.height, dragging_selection: dragging }
    }
}

#[derive(Default)]
pub(crate) struct HitIndex {
    key: Option<(i64, usize)>,
    built: bool,
    grid: FxHashMap<(i32, i32), Vec<u32>>,
    big: Vec<u32>,
    stroke: f64,
}

impl HitIndex {
    const CELL: f64 = 256.;
    fn cell(p: [f64; 2]) -> [i32; 2] { [(p[0] / Self::CELL).floor().clamp(-1e9, 1e9) as i32, (p[1] / Self::CELL).floor().clamp(-1e9, 1e9) as i32] }
    fn span(a: [i32; 2], b: [i32; 2]) -> i64 { (b[0] as i64 - a[0] as i64 + 1) * (b[1] as i64 - a[1] as i64 + 1) }

    fn build(&mut self, items: impl Iterator<Item = (u32, [f64; 4], f64)>) {
        for (i, b, stroke) in items {
            self.stroke = self.stroke.max(stroke);
            let (lo, hi) = (Self::cell([b[0], b[1]]), Self::cell([b[2], b[3]]));
            if !b.iter().all(|v| v.is_finite()) || Self::span(lo, hi) > 64 { self.big.push(i); continue; }
            for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { self.grid.entry((x, y)).or_default().push(i); } }
        }
        self.built = true;
    }

    fn query(&self, p: [f64; 2], t: f64) -> Option<Vec<u32>> {
        let (lo, hi) = (Self::cell([p[0] - t, p[1] - t]), Self::cell([p[0] + t, p[1] + t]));
        if Self::span(lo, hi) > 64 { return None; }
        let mut c = self.big.clone();
        for x in lo[0]..=hi[0] { for y in lo[1]..=hi[1] { if let Some(v) = self.grid.get(&(x, y)) { c.extend_from_slice(v); } } }
        c.sort_unstable();
        c.dedup();
        Some(c)
    }
}

fn view_grabs(me: &BoardView) -> bool { me.app.view_mode_enabled && me.app.active_tool.ty != ToolType::Laser }

#[cfg(test)]
mod tests {
    use super::HitIndex;

    #[test]
    fn hit_index_keeps_every_reachable_box() {
        let mut seed = 7u64;
        let mut r = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % 100_000) as f64 / 100_000. };
        for _ in 0..20 {
            let boxes: Vec<[f64; 4]> = (0..400).map(|_| {
                let (x, y) = (r() * 6000. - 3000., r() * 6000. - 3000.);
                let (w, h) = if r() < 0.05 { (r() * 5000., r() * 5000.) } else { (r() * 300., r() * 300.) };
                [x, y, x + w, y + h]
            }).collect();
            let mut h = HitIndex::default();
            h.build(boxes.iter().enumerate().map(|(i, b)| (i as u32, *b, 2.)));
            for _ in 0..200 {
                let (p, t) = ([r() * 7000. - 3500., r() * 7000. - 3500.], r() * 120.);
                let want: Vec<u32> = boxes.iter().enumerate().filter(|(_, b)| p[0] >= b[0] - t && p[0] <= b[2] + t && p[1] >= b[1] - t && p[1] <= b[3] + t).map(|(i, _)| i as u32).collect();
                let got = h.query(p, t).expect("a few cells");
                assert!(got.windows(2).all(|w| w[0] < w[1]));
                assert!(want.iter().all(|i| got.binary_search(i).is_ok()), "{p:?} {t}");
            }
        }
    }
}
