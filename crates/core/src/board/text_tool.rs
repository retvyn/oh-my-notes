use super::bounds::get_element_absolute_coords;
use super::collision::{HitTestArgs, hit_element_itself, is_opaque_for_binding};
use super::consts::{DEFAULT_TRANSFORM_HANDLE_SPACING, TEXT_TO_CENTER_SNAP_THRESHOLD};
use super::math::{Point, point_rotate_rads};
use super::text::get_container_center;
use super::types::Element;
use super::utils::ElementsMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowAnchor { Start, End, Label }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextToolHover {
    Text(String),
    Container(String),
    Arrow(String, ArrowAnchor),
}

impl TextToolHover {
    pub fn element_id(&self) -> &str { match self { TextToolHover::Text(id) | TextToolHover::Container(id) | TextToolHover::Arrow(id, _) => id } }
}

pub fn snapped_to_center(p: Point, container: &Element, map: &dyn ElementsMap) -> Option<Point> {
    let c = get_container_center(container, map);
    ((p[0] - c[0]).hypot(p[1] - c[1]) < TEXT_TO_CENTER_SNAP_THRESHOLD).then_some(c)
}

pub fn get_text_bindable_container_at_position<'a>(elements: impl DoubleEndedIterator<Item = &'a Element>, map: &dyn ElementsMap, p: Point,
    threshold: &dyn Fn(&Element) -> f64, clipped: &dyn Fn(&Element) -> bool) -> Option<&'a Element> {
    let mut hits: Vec<(&Element, f64)> = vec![];
    for e in elements.rev() {
        if e.is_deleted || e.is_frame_like() || clipped(e) { continue; }
        let [x1, y1, x2, y2, ..] = get_element_absolute_coords(e, map, false);
        let arrow = e.is_arrow();
        let hit = if arrow { hit_element_itself(&HitTestArgs::new(p, e, threshold(e), map)) } else { x1 < p[0] && p[0] < x2 && y1 < p[1] && p[1] < y2 };
        if !hit { continue; }
        if e.is_text_bindable_container(false) { hits.push((e, if arrow { 0. } else { (x2 - x1) * (y2 - y1) })); }
        if arrow || is_opaque_for_binding(e) { break; }
    }
    let innermost = hits.iter().filter(|(c, _)| snapped_to_center(p, c, map).is_some()).fold(None::<&(&Element, f64)>, |m, h| if m.is_none_or(|m| h.1 < m.1) { Some(h) } else { m });
    innermost.or(hits.first()).map(|h| h.0)
}

const TEXT_AUTO_RESIZE_HANDLE_GAP: f64 = 12.;
const TEXT_AUTO_RESIZE_HANDLE_LENGTH: f64 = 16.;
const TEXT_AUTO_RESIZE_HANDLE_HITBOX_WIDTH: f64 = 10.;
const TEXT_AUTO_RESIZE_HANDLE_HITBOX_HEIGHT: f64 = TEXT_AUTO_RESIZE_HANDLE_LENGTH + 2.;
const MAX_HANDLE_HEIGHT_RATIO: f64 = 0.8;

pub fn get_text_box_padding(zoom: f64) -> f64 { DEFAULT_TRANSFORM_HANDLE_SPACING * 2. / zoom }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextAutoResizeHandle { pub center: Point, pub start: Point, pub end: Point, pub hitbox_width: f64, pub hitbox_height: f64 }

pub fn get_text_auto_resize_handle(t: &Element, zoom: f64) -> Option<TextAutoResizeHandle> {
    let padding = get_text_box_padding(zoom);
    if TEXT_AUTO_RESIZE_HANDLE_LENGTH > (t.height + padding * 2.) * zoom * MAX_HANDLE_HEIGHT_RATIO { return None; }
    let (gap, length) = (TEXT_AUTO_RESIZE_HANDLE_GAP / zoom, TEXT_AUTO_RESIZE_HANDLE_LENGTH / zoom);
    let center = [t.x + t.width / 2., t.y + t.height / 2.];
    let hc = point_rotate_rads([center[0] + t.width / 2. + padding + gap, center[1]], center, t.angle);
    Some(TextAutoResizeHandle {
        center: hc,
        start: point_rotate_rads([hc[0], hc[1] - length / 2.], hc, t.angle),
        end: point_rotate_rads([hc[0], hc[1] + length / 2.], hc, t.angle),
        hitbox_width: TEXT_AUTO_RESIZE_HANDLE_HITBOX_WIDTH / zoom,
        hitbox_height: TEXT_AUTO_RESIZE_HANDLE_HITBOX_HEIGHT / zoom,
    })
}

pub fn is_point_hitting_text_auto_resize_handle(p: Point, t: &Element, zoom: f64) -> bool {
    let Some(h) = get_text_auto_resize_handle(t, zoom) else { return false };
    let q = point_rotate_rads(p, h.center, -t.angle);
    (q[0] - h.center[0]).abs() <= h.hitbox_width / 2. && (q[1] - h.center[1]).abs() <= h.hitbox_height / 2.
}

pub fn get_selectable_unit(e: &Element, editing_group_id: Option<&str>) -> String {
    let i = editing_group_id.and_then(|g| e.group_ids.iter().position(|x| x == g));
    let groups = match i { Some(i) => &e.group_ids[..i], None => &e.group_ids[..] };
    groups.last().cloned().unwrap_or_else(|| e.id.clone())
}

pub fn get_cyclable_selected_unit(selected: &[&Element], editing_group_id: Option<&str>) -> Option<String> {
    let mut units: Vec<String> = selected.iter().map(|e| get_selectable_unit(e, editing_group_id)).collect();
    units.dedup();
    units.sort();
    units.dedup();
    (units.len() == 1).then(|| units.remove(0))
}

pub fn get_selection_cycle_target<'a>(hits: &[&'a Element], selected: &[&Element], editing_group_id: Option<&str>) -> Option<&'a Element> {
    let unit = get_cyclable_selected_unit(selected, editing_group_id)?;
    let mut order: Vec<(String, &'a Element)> = vec![];
    for e in hits.iter().rev().filter(|e| editing_group_id.is_none_or(|g| e.group_ids.iter().any(|x| x == g))) {
        let u = get_selectable_unit(e, editing_group_id);
        if !order.iter().any(|(x, _)| *x == u) { order.push((u, e)); }
    }
    let i = order.iter().position(|(u, _)| *u == unit)?;
    Some(order[(i + 1) % order.len()].1)
}
