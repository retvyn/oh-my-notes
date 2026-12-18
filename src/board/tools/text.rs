use super::super::BoardView;
use super::super::app_state::ToolType;
use super::super::arrow_text::{ArrowEndpoint, get_endpoint_bound_text_drag_anchor, get_text_binding_for_arrow_endpoint, get_unbound_arrow_endpoint_at_point, is_endpoint_bound_text};
use super::super::binding::bind_binding_element_to_fixed_point;
use super::super::canvas::{Gesture, Mods};
use super::super::consts::{TEXT_AUTOWRAP_THRESHOLD, TEXT_TO_CENTER_SNAP_THRESHOLD};
use super::super::drag::{DragNewOpts, drag_new_element, drag_new_text_element};
use super::super::new_element::{ElementOpts, TextOpts, new_text_element};
use super::super::text::{DEFAULT_BOUND_TEXT_LABEL_POSITION, get_container_center};
use super::super::text_edit::{grow_container_for_new_label, new_free_text_position};
use super::super::text_measure::{Font, get_line_height};
use super::super::text_tool::{ArrowAnchor, TextToolHover, snapped_to_center};
use super::super::types::{BoundElement, BoundType, ElementType, StartOrEnd, TextAlign, VerticalAlign};
use super::super::utils::get_grid_point;
use gpui::{Context, CursorStyle, Window};
use std::collections::BTreeSet;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Endpoint(ArrowEndpoint),
    Text(String),
    Container(String),
    Free,
}

fn text_at(me: &BoardView, p: [f64; 2]) -> Option<String> { me.element_at(p, true, false).filter(|e| e.is_text()).map(|e| e.id.clone()) }

fn endpoint_at(me: &BoardView, p: [f64; 2]) -> Option<ArrowEndpoint> {
    if !me.app.is_binding_enabled { return None; }
    let ep = get_unbound_arrow_endpoint_at_point(p, me.scene.elements_including_deleted(), &me.scene, me.app.zoom)?;
    let hit = me.element_at(p, false, true).map(|e| e.id.clone());
    if let Some(h) = hit && h != ep.arrow && me.scene.get_element_index(&h) > me.scene.get_element_index(&ep.arrow) { return None; }
    Some(ep)
}

pub fn target_at(me: &BoardView, p: [f64; 2], mods: Mods) -> Target {
    if let Some(ep) = endpoint_at(me, p) { return Target::Endpoint(ep); }
    if let Some(t) = text_at(me, p) { return Target::Text(t); }
    if !mods.ctrl_or_cmd() && let Some(c) = me.text_container_at(p) && let Some(e) = me.scene.get_element(&c)
        && !e.has_bound_text() && snapped_to_center(p, e, &me.scene).is_some() { return Target::Container(c); }
    Target::Free
}

fn hover_of(me: &BoardView, t: &Target) -> Option<TextToolHover> {
    match t {
        Target::Endpoint(ep) => Some(TextToolHover::Arrow(ep.arrow.clone(), if ep.start_or_end == StartOrEnd::Start { ArrowAnchor::Start } else { ArrowAnchor::End })),
        Target::Text(id) => Some(TextToolHover::Text(id.clone())),
        Target::Container(id) if me.scene.get_element(id).is_some_and(|e| e.is_arrow()) => Some(TextToolHover::Arrow(id.clone(), ArrowAnchor::Label)),
        Target::Container(id) => Some(TextToolHover::Container(id.clone())),
        Target::Free => None,
    }
}

fn set_hover(me: &mut BoardView, h: Option<TextToolHover>, cx: &mut Context<BoardView>) {
    if me.text_tool_hover != h { me.text_tool_hover = h; cx.notify(); }
}

pub fn hover(me: &mut BoardView, p: [f64; 2], mods: Mods, cx: &mut Context<BoardView>) -> CursorStyle {
    if matches!(me.gesture, Some(Gesture::TextPending(_))) { return CursorStyle::Crosshair; }
    let target = (me.text.is_none() && me.gesture.is_none() && me.multi.is_none()).then(|| target_at(me, p, mods));
    let h = target.as_ref().and_then(|t| hover_of(me, t));
    set_hover(me, h, cx);
    match target {
        Some(Target::Endpoint(_)) => CursorStyle::PointingHand,
        Some(Target::Container(c)) if me.scene.get_element(&c).is_some_and(|e| e.is_arrow()) => CursorStyle::PointingHand,
        Some(Target::Text(_)) => CursorStyle::IBeam,
        _ => CursorStyle::Crosshair,
    }
}

pub fn down(me: &mut BoardView, p: [f64; 2], mods: Mods, window: &mut Window, cx: &mut Context<BoardView>) {
    if me.text.is_some() { return; }
    me.clear_selection();
    match target_at(me, p, mods) {
        Target::Endpoint(ep) => {
            start_editing_with(me, Start { endpoint: Some(ep), at_center: false, edit: Edit::Create, ..Start::at(p) }, window, cx);
            if let Some(t) = &me.text && !t.session.is_existing_element {
                me.gesture = Some(Gesture::Text(TextDrag { id: t.session.element_id.clone(), origin: p, endpoint: true }));
            }
        }
        Target::Text(t) => {
            start_editing_with(me, Start { caret_at: Some(p), edit: Edit::This(t), at_center: false, ..Start::at(p) }, window, cx);
        }
        Target::Container(c) => {
            let h = hover_of(me, &Target::Container(c.clone()));
            set_hover(me, h, cx);
            me.gesture = Some(Gesture::TextPending(Pending { container: c, origin: p }));
            return;
        }
        Target::Free => {
            start_editing_with(me, Start { at_center: false, edit: Edit::Create, ..Start::at(p) }, window, cx);
            if let Some(t) = &me.text && !t.session.is_existing_element {
                let origin = get_grid_point(p[0], p[1], me.grid(mods));
                me.gesture = Some(Gesture::Text(TextDrag { id: t.session.element_id.clone(), origin, endpoint: false }));
            }
        }
    }
    finish(me, cx);
}

fn finish(me: &mut BoardView, cx: &mut Context<BoardView>) {
    set_hover(me, None, cx);
    super::tool_done(me);
}

pub struct Pending { pub container: String, pub origin: [f64; 2] }

fn is_drag(me: &BoardView, g: &Pending, p: [f64; 2]) -> bool { (p[0] - g.origin[0]).abs() * me.app.zoom > TEXT_AUTOWRAP_THRESHOLD }

pub fn pending_drag(me: &mut BoardView, g: Pending, p: [f64; 2], mods: Mods, window: &mut Window, cx: &mut Context<BoardView>) -> Option<Gesture> {
    if me.app.active_tool.ty != ToolType::Text { set_hover(me, None, cx); return None; }
    if !is_drag(me, &g, p) { return Some(Gesture::TextPending(g)); }
    resolve(me, g, true, p, mods, window, cx);
    me.gesture.take()
}

pub fn pending_up(me: &mut BoardView, g: Pending, p: [f64; 2], mods: Mods, window: &mut Window, cx: &mut Context<BoardView>) {
    if me.app.active_tool.ty != ToolType::Text { set_hover(me, None, cx); return; }
    let d = is_drag(me, &g, p);
    resolve(me, g, d, p, mods, window, cx);
    if let Some(Gesture::Text(_)) = me.gesture.take() { me.commit(None, cx); }
}

fn resolve(me: &mut BoardView, g: Pending, drag: bool, p: [f64; 2], mods: Mods, window: &mut Window, cx: &mut Context<BoardView>) {
    let created = me.scene.get_non_deleted_element(&g.container).is_some_and(|c| c.is_text_bindable_container(false));
    if created {
        let container = (!drag).then(|| g.container.clone());
        start_editing_with(me, Start { container, at_center: !drag, edit: Edit::Create, ..Start::at(g.origin) }, window, cx);
    }
    finish(me, cx);
    if created && drag && let Some(t) = &me.text {
        let origin = get_grid_point(g.origin[0], g.origin[1], me.grid(mods));
        let t = TextDrag { id: t.session.element_id.clone(), origin, endpoint: false };
        me.gesture = drag_text(me, t, p, mods);
    }
}

pub struct TextDrag { pub id: String, pub origin: [f64; 2], pub endpoint: bool }

pub fn drag_text(me: &mut BoardView, t: TextDrag, p: [f64; 2], mods: Mods) -> Option<Gesture> {
    let m = me.m.clone();
    if t.endpoint {
        let Some(e) = me.scene.get_element(&t.id).filter(|e| e.is_text() && is_endpoint_bound_text(e, &me.scene)) else { return Some(Gesture::Text(t)) };
        let (ratio, anchor) = get_endpoint_bound_text_drag_anchor(e);
        drag_new_text_element(&mut me.scene, &t.id, anchor, ratio, p[0], None, me.app.zoom, &*m, true);
    } else {
        let g = get_grid_point(p[0], p[1], me.grid(mods));
        let mut o = DragNewOpts::new(ToolType::Text, t.origin, g, me.app.zoom);
        o.resize_from_center = mods.alt;
        drag_new_element(&mut me.scene, &t.id, &o, &*m);
    }
    if let Some(e) = &mut me.text { e.restyle = true; }
    Some(Gesture::Text(t))
}

pub enum Edit {
    Resolve,
    Create,
    This(String),
}

pub struct Start {
    pub at: [f64; 2],
    pub container: Option<String>,
    pub at_center: bool,
    pub edit: Edit,
    pub caret_at: Option<[f64; 2]>,
    pub select: Option<Range<usize>>,
    pub endpoint: Option<ArrowEndpoint>,
}

impl Start {
    pub fn at(p: [f64; 2]) -> Start { Start { at: p, container: None, at_center: true, edit: Edit::Resolve, caret_at: None, select: None, endpoint: None } }
}

pub fn start_editing(me: &mut BoardView, p: [f64; 2], container: Option<String>, at_center: bool, caret_at: Option<[f64; 2]>, window: &mut Window, cx: &mut Context<BoardView>) {
    start_editing_with(me, Start { container, at_center, caret_at, ..Start::at(p) }, window, cx);
}

pub fn start_editing_with(me: &mut BoardView, s: Start, window: &mut Window, cx: &mut Context<BoardView>) {
    let m = me.m.clone();
    let Start { at: [mut x, mut y], mut container, mut at_center, edit, caret_at, select, endpoint } = s;
    let stroke = me.current_opts(ElementType::Text, 0., 0.).stroke_width;
    let ep = endpoint.as_ref().and_then(|ep| me.scene.get_non_deleted_element(&ep.arrow).and_then(|a| get_text_binding_for_arrow_endpoint(a, ep.start_or_end, &me.scene, stroke)));
    if let Some(b) = &ep {
        container = None;
        at_center = false;
        [x, y] = b.anchor;
    }
    let container_el = container.as_ref().and_then(|c| me.scene.get_non_deleted_element(c)).cloned();
    let snapped = at_center && container_el.as_ref().is_some_and(|c| {
        let ctr = get_container_center(c, &me.scene);
        (x - ctr[0]).hypot(y - ctr[1]) < TEXT_TO_CENTER_SNAP_THRESHOLD
    });
    let should_bind = snapped && container_el.as_ref().is_some_and(|c| c.bound_text_id().and_then(|t| me.scene.get_non_deleted_element(t)).is_none());
    let existing = if ep.is_some() { None } else {
        match edit {
            Edit::This(id) => Some(id),
            Edit::Create => None,
            Edit::Resolve => {
                let sel = me.selected_elements();
                if sel.len() == 1 && sel[0].is_text() { Some(sel[0].id.clone()) } else { None }
                    .or_else(|| (sel.len() == 1 && container.is_some()).then(|| sel[0].bound_text_id().filter(|t| me.scene.get_non_deleted_element(t).is_some()).map(str::to_owned)).flatten())
                    .or_else(|| container_el.as_ref().filter(|c| c.is_arrow()).and_then(|c| c.bound_text_id()).filter(|t| me.scene.get_non_deleted_element(t).is_some()).map(str::to_owned))
                    .or_else(|| text_at(me, [x, y]))
            }
        }
    };
    let existing_el = existing.as_ref().and_then(|id| me.scene.get_element(id)).cloned();
    let family = existing_el.as_ref().and_then(|e| e.text()).map_or(me.app.current_item_font_family, |t| t.font_family);
    let line_height = existing_el.as_ref().and_then(|e| e.text()).map_or_else(|| get_line_height(family), |t| t.line_height);
    let font_size = me.app.current_item_font_size;
    let sticky = container_el.as_ref().is_some_and(|c| c.is_sticky_note());
    if existing.is_none() && should_bind && let Some(c) = &container_el && !c.is_arrow() && !sticky
        && let Some(ctr) = grow_container_for_new_label(&mut me.scene, &c.id, Font::new(font_size, family), line_height, &*m) {
        (x, y) = (ctr[0], ctr[1]);
    }
    let center = if should_bind || snapped { container.as_ref().and_then(|c| me.scene.get_element(c)).map(|c| get_container_center(c, &me.scene)) } else { None };
    let id = match existing.clone() {
        Some(id) => id,
        None => {
            let pos = match (&ep, center) {
                (Some(_), _) => [x, y],
                (None, Some(c)) => c,
                (None, None) => new_free_text_position(x, y, font_size, line_height, me.grid(Mods::default())),
            };
            let exclude = BTreeSet::new();
            let frame = me.top_frame_at(pos, &exclude).filter(|f| !should_bind || container_el.as_ref().is_some_and(|c| c.frame_id.as_ref() == Some(f)));
            let mut o = me.current_opts(ElementType::Text, pos[0], pos[1]);
            if should_bind && sticky && let Some(c) = &container_el { o.stroke_color = c.stroke_color.clone(); }
            o.frame_id = frame;
            if should_bind && let Some(c) = &container_el {
                o.group_ids = c.group_ids.clone();
                if !c.is_arrow() { o.angle = c.angle; }
            }
            let t = TextOpts {
                text: String::new(), original_text: None, font_size: Some(font_size), font_family: Some(family),
                text_align: Some(ep.as_ref().map(|b| b.text_align).unwrap_or(if center.is_some() { TextAlign::Center } else { me.app.current_item_text_align })),
                vertical_align: Some(ep.as_ref().map(|b| b.vertical_align).unwrap_or(if center.is_some() { VerticalAlign::Middle } else { VerticalAlign::Top })),
                container_id: should_bind.then(|| container.clone()).flatten(), line_height: Some(line_height), auto_resize: None,
                label_position: (should_bind && container_el.as_ref().is_some_and(|c| c.is_arrow())).then_some(DEFAULT_BOUND_TEXT_LABEL_POSITION),
                base_font_size: (should_bind && sticky).then_some(font_size),
            };
            let e = new_text_element(t, ElementOpts { ..o }, &*m);
            let id = e.id.clone();
            if should_bind && let Some(c) = &container_el {
                me.scene.mutate_element(&c.id, true, |x| x.bound_elements.get_or_insert_with(Vec::new).push(BoundElement { id: id.clone(), kind: BoundType::Text }));
                let i = me.scene.get_element_index(&c.id).map(|i| i + 1);
                me.scene.insert_elements_at_index(vec![e], i);
            } else {
                me.scene.insert_element(e);
            }
            if let (Some(ep), Some(b)) = (&endpoint, &ep) { bind_binding_element_to_fixed_point(&ep.arrow, &id, ep.start_or_end, b.fixed_point, &mut me.scene); }
            id
        }
    };
    let is_existing = existing.is_some();
    super::super::text_editor::begin(me, &id, is_existing, caret_at.filter(|_| is_existing), select.filter(|_| is_existing), window, cx);
}

pub fn fixed_width_text(me: &BoardView) -> Option<super::super::types::Element> {
    let sel = me.selected_elements();
    super::super::selection::get_active_text_element(&sel, me.scene.elements_including_deleted(), &me.app).filter(|t| !t.is_deleted && t.text().is_some_and(|d| !d.auto_resize)).cloned()
}

pub fn hits_auto_resize_handle(me: &BoardView, p: [f64; 2]) -> bool {
    fixed_width_text(me).is_some_and(|t| super::super::text_tool::is_point_hitting_text_auto_resize_handle(p, &t, me.app.zoom))
}

pub fn auto_resize_handle_down(me: &mut BoardView, p: [f64; 2], cx: &mut Context<BoardView>) -> bool {
    let Some(t) = fixed_width_text(me).filter(|t| super::super::text_tool::is_point_hitting_text_auto_resize_handle(p, t, me.app.zoom)) else { return false };
    let m = me.m.clone();
    let hooks = super::super::Hooks(&*m);
    let r = super::super::actions::action_text_auto_resize(me.scene.elements_including_deleted(), &me.app, Some(&t.id), &*m, &hooks);
    me.apply(r, cx);
    if let Some(e) = &mut me.text { e.restyle = true; }
    me.hover_cursor = CursorStyle::Arrow;
    true
}
