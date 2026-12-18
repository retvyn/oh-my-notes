use super::app_state::AppState;
use super::binding::{BindingCtx, UpdateBoundOpts, binding_of, get_frame_arrow_ids_to_reattach, move_frame_arrows, unbind_binding_element, update_bindings, update_bound_elements};
use super::bounds::{get_bound_text_element, get_common_bounds};
use super::consts::{DRAGGING_THRESHOLD, MIN_WIDTH_OR_HEIGHT};
use super::crop::{MINIMAL_CROP_SIZE, get_flip_adjusted_crop_position, get_uncropped_width_and_height};
use super::frame::{frame_and_children_selected_together, get_elements_in_resizing_frame, get_frame_children, remove_arrows_without_end_in_frame, replace_all_elements_in_frame};
use super::groups::{GroupSelection, get_elements_in_group, get_selected_group_ids, is_in_group};
use super::handles::HandleType;
use super::math::{RoundFn, clamp, degrees_to_radians, js_round, point_rotate_rads, radians_to_degrees, round};
use super::resize::{SingleOpts, rescale_points_in_element, resize_single_element};
use super::scene::Scene;
use super::sticky::{apply_base_font_size, get_base_font_size, get_sticky_note_resize_intent, is_sticky_note_bound_text, update_sticky_note_layout};
use super::text::{handle_bind_text_resize, redraw_text_bounding_box};
use super::text_measure::Measure;
use super::types::{Element, ImageCrop, StartOrEnd};
use super::utils::ElementsMap;
use super::size_helpers::VerticalResizeAnchor;
use rustc_hash::FxHashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatsProperty { X, Y, Width, Height, Angle, FontSize, GridStep }

impl StatsProperty {
    pub fn label(self) -> &'static str {
        match self { StatsProperty::X => "X", StatsProperty::Y => "Y", StatsProperty::Width => "W", StatsProperty::Height => "H", StatsProperty::Angle => "A", StatsProperty::FontSize => "F", StatsProperty::GridStep => "" }
    }
    pub fn sensitivity(self) -> f64 { if self == StatsProperty::GridStep { 8. } else { 1. } }
}

pub const SMALLEST_DELTA: f64 = 0.01;
pub const STEP_SIZE: f64 = 10.;
const ANGLE_STEP_SIZE: f64 = 15.;
const FONT_STEP_SIZE: f64 = 4.;
const GRID_STEP_SIZE: f64 = 5.;
const MIN_FONT_SIZE: f64 = 4.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StatsValue { Num(f64), Mixed }

impl StatsValue {
    pub fn num(self) -> Option<f64> { match self { StatsValue::Num(v) => Some(v), StatsValue::Mixed => None } }
    pub fn text(self, mixed: &str) -> String {
        match self { StatsValue::Num(v) => js_number(v), StatsValue::Mixed => mixed.to_string() }
    }
}

pub fn js_number(v: f64) -> String { if v == 0. { "0".into() } else { format!("{v}") } }

pub fn get_step_sized_value(value: f64, step: f64) -> f64 {
    let v = value + step / 2.;
    v - v % step
}

pub fn is_property_editable(e: &Element, p: StatsProperty) -> bool { !(p == StatsProperty::Angle && e.is_frame_like()) }

pub fn get_normalized_grid_step(step: f64) -> f64 { clamp(js_round(step), 1., 100.) }


fn top_left(e: &Element) -> [f64; 2] { point_rotate_rads([e.x, e.y], [e.x + e.width / 2., e.y + e.height / 2.], e.angle) }

fn round2(v: f64) -> f64 { round(v, 2, RoundFn::Round) }
fn hundredths(v: f64) -> f64 { js_round(v * 100.) / 100. }

pub type AtomicUnit = Vec<String>;

pub fn get_atomic_units(targets: &[Element], a: &AppState) -> Vec<AtomicUnit> {
    let mut units: Vec<AtomicUnit> = get_selected_group_ids(&a.selected_group_ids).iter()
        .map(|g| { let mut u: AtomicUnit = vec![]; for e in get_elements_in_group(targets, g) { if !u.contains(&e.id) { u.push(e.id.clone()); } } u }).collect();
    units.extend(targets.iter().filter(|e| !is_in_group(e)).map(|e| vec![e.id.clone()]));
    units
}

fn elements_in_unit(unit: &AtomicUnit, latest: &dyn ElementsMap, original: &dyn ElementsMap) -> Vec<(Element, Element)> {
    unit.iter().filter_map(|id| Some((original.get_element(id)?.clone(), latest.get_element(id)?.clone()))).collect()
}

pub struct Selection<'a> { pub elements: Vec<&'a Element>, pub frame_with_children: bool }

impl<'a> Selection<'a> {
    pub fn new(elements: Vec<&'a Element>) -> Self { let frame_with_children = frame_and_children_selected_together(&elements); Selection { elements, frame_with_children } }
}

pub fn scene_stats(scene: &Scene) -> (usize, f64, f64) {
    let [x1, y1, x2, y2] = get_common_bounds(scene.non_deleted_elements(), scene);
    (scene.non_deleted_len(), js_round(x2) - js_round(x1), js_round(y2) - js_round(y1))
}

pub fn font_size_target<'a>(e: &'a Element, map: &'a dyn ElementsMap) -> Option<&'a Element> {
    if e.is_text() { Some(e) } else if e.has_bound_text() { get_bound_text_element(e, map) } else { None }
}

pub fn field_elements(sel: &[&Element], p: StatsProperty, map: &dyn ElementsMap) -> Vec<Element> {
    match (sel, p) {
        ([e], StatsProperty::FontSize) => font_size_target(e, map).cloned().into_iter().collect(),
        (_, StatsProperty::FontSize) => applicable_text_elements(sel, map),
        (_, StatsProperty::GridStep) => vec![],
        _ => sel.iter().map(|e| (*e).clone()).collect(),
    }
}

fn applicable_text_elements(els: &[&Element], map: &dyn ElementsMap) -> Vec<Element> {
    els.iter().filter(|e| !is_in_group(e)).filter_map(|e| if e.is_text() { Some((*e).clone()) } else if e.has_bound_text() { get_bound_text_element(e, map).cloned() } else { None }).collect()
}

pub fn single_value(e: &Element, p: StatsProperty, map: &dyn ElementsMap, a: &AppState) -> Option<StatsValue> {
    let cropping = a.cropping_element_id.as_deref() == Some(e.id.as_str());
    let crop = e.image().and_then(|i| i.crop).filter(|_| cropping);
    Some(StatsValue::Num(match p {
        StatsProperty::X | StatsProperty::Y => {
            let tl = top_left(e);
            let mut v = round2(if p == StatsProperty::X { tl[0] } else { tl[1] });
            if crop.is_some() && let Some(c) = get_flip_adjusted_crop_position(e, false) { v = round2(if p == StatsProperty::X { c[0] } else { c[1] }); }
            v
        }
        StatsProperty::Width | StatsProperty::Height => {
            let w = p == StatsProperty::Width;
            match crop {
                Some(c) => {
                    let (uw, uh) = get_uncropped_width_and_height(e);
                    if w { round2(c.width * (uw / c.natural_width)) } else { round2(c.height * (uh / c.natural_height)) }
                }
                None => round2(if w { e.width } else { e.height }),
            }
        }
        StatsProperty::Angle => {
            if !is_property_editable(e, p) { return None; }
            hundredths(radians_to_degrees(e.angle) % 360.)
        }
        StatsProperty::FontSize => js_round(get_base_font_size(font_size_target(e, map)?, map) * 10.) / 10.,
        StatsProperty::GridStep => a.grid_step,
    }))
}

pub fn multi_value(sel: &[&Element], p: StatsProperty, units: &[AtomicUnit], map: &dyn ElementsMap) -> Option<StatsValue> {
    let one = |v: Vec<f64>| -> StatsValue { if !v.is_empty() && v.iter().all(|x| *x == v[0]) { StatsValue::Num(v[0]) } else { StatsValue::Mixed } };
    let unit_elements = |u: &AtomicUnit| -> Vec<&Element> { u.iter().filter_map(|id| map.get_element(id)).collect() };
    match p {
        StatsProperty::X | StatsProperty::Y => {
            let x = p == StatsProperty::X;
            let v: Vec<f64> = units.iter().filter_map(|u| {
                let els = unit_elements(u);
                if els.len() > 1 { let b = get_common_bounds(els, map); return Some(hundredths(if x { b[0] } else { b[1] })); }
                let tl = top_left(els.first()?);
                Some(hundredths(if x { tl[0] } else { tl[1] }))
            }).collect();
            Some(one(v))
        }
        StatsProperty::Width | StatsProperty::Height => {
            let w = p == StatsProperty::Width;
            let v: Vec<f64> = units.iter().filter_map(|u| {
                let els = unit_elements(u);
                if els.len() > 1 { let b = get_common_bounds(els, map); return Some(hundredths(if w { b[2] - b[0] } else { b[3] - b[1] })); }
                let e = els.first()?;
                Some(hundredths(if w { e.width } else { e.height }))
            }).collect();
            if v.is_empty() { return None; }
            Some(match one(v) { StatsValue::Num(n) => StatsValue::Num(hundredths(n)), m => m })
        }
        StatsProperty::Angle => {
            let v: Vec<f64> = sel.iter().filter(|e| !is_in_group(e) && is_property_editable(e, p)).map(|e| hundredths(radians_to_degrees(e.angle) % 360.)).collect();
            if v.is_empty() { return None; }
            Some(one(v))
        }
        StatsProperty::FontSize => {
            let v: Vec<f64> = applicable_text_elements(sel, map).iter().map(|t| js_round(get_base_font_size(t, map) * 10.) / 10.).collect();
            if v.is_empty() { return None; }
            Some(one(v))
        }
        StatsProperty::GridStep => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotANumber;

pub fn typed_value(text: &str, current: Option<f64>) -> Result<Option<f64>, NotANumber> {
    let t = text.trim();
    let parsed = if t.is_empty() { 0. } else { t.parse::<f64>().map_err(|_| NotANumber)? };
    if !parsed.is_finite() { return Err(NotANumber); }
    let rounded = (parsed * 100.).round() / 100.;
    Ok(match current { Some(c) if (rounded - c).abs() < SMALLEST_DELTA => None, _ => Some(rounded) })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragSteps { last_x: Option<f64>, step: f64, pub accumulated: f64 }

impl DragSteps {
    pub fn moved(&mut self, x: f64, sensitivity: f64) -> Option<f64> {
        let mut out = None;
        if let Some(last) = self.last_x {
            let instant = x - last;
            if instant != 0. {
                self.step += instant;
                if self.step.abs() >= sensitivity {
                    self.step = self.step.signum() * (self.step.abs() / sensitivity).floor();
                    self.accumulated += self.step;
                    out = Some(self.step);
                    self.step = 0.;
                }
            }
        }
        self.last_x = Some(x);
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StatsChange { Typed(f64), Drag { accumulated: f64, instant: f64, by_step: bool } }

pub struct StatsEdit<'a> {
    pub property: StatsProperty,
    pub multi: bool,
    pub originals: &'a [Element],
    pub original_map: &'a Scene,
    pub original_app: &'a AppState,
}

pub fn snapshot(scene: &Scene) -> Scene { Scene::new(scene.non_deleted_elements().cloned().collect()) }

pub fn next_grid_step(current: f64, change: StatsChange) -> Option<f64> {
    let next = match change {
        StatsChange::Typed(v) => v,
        StatsChange::Drag { instant, by_step, .. } => if instant == 0. { 0. } else if by_step { get_step_sized_value(current + GRID_STEP_SIZE * instant.signum(), GRID_STEP_SIZE) } else { current + instant },
    };
    (next != 0. && !next.is_nan()).then(|| get_normalized_grid_step(next))
}

pub fn apply_stats_change(scene: &mut Scene, edit: &StatsEdit, change: StatsChange, ctx: &BindingCtx, m: &dyn Measure) {
    use StatsProperty::*;
    match (edit.property, edit.multi) {
        (X | Y, false) => position(scene, edit, change, ctx),
        (X | Y, true) => multi_position(scene, edit, change, ctx),
        (Width | Height, false) => dimension(scene, edit, change, ctx, m),
        (Width | Height, true) => multi_dimension(scene, edit, change, ctx, m),
        (Angle, false) => angle(scene, edit, change, ctx),
        (Angle, true) => multi_angle(scene, edit, change),
        (FontSize, _) => font_size(scene, edit, change, m),
        (GridStep, _) => {}
    }
}

pub fn finish_stats_drag(scene: &mut Scene, edit: &StatsEdit) {
    if !matches!(edit.property, StatsProperty::Width | StatsProperty::Height) { return; }
    if let Some(o) = edit.originals.first() { update_frame_membership(scene, &o.id, edit.original_app); }
}

fn update_frame_membership(scene: &mut Scene, id: &str, original_app: &AppState) {
    let Some(frame) = scene.get_non_deleted_element(id).filter(|e| e.is_frame_like()).cloned() else { return };
    let mut all = scene.elements_including_deleted().to_vec();
    let inside: Vec<String> = get_elements_in_resizing_frame(&all, &frame, &GroupSelection::of(original_app), scene).iter().map(|e| e.id.clone()).collect();
    replace_all_elements_in_frame(&mut all, &inside, id);
    scene.replace_all_elements(all);
}

pub fn move_element(x: f64, y: f64, orig: &Element, scene: &mut Scene, original: &Scene, ctx: &BindingCtx) {
    if orig.is_binding_element(true) && (binding_of(orig, StartOrEnd::Start).is_some() || binding_of(orig, StartOrEnd::End).is_some()) {
        if (x - orig.x).abs() < DRAGGING_THRESHOLD && (y - orig.y).abs() < DRAGGING_THRESHOLD { return; }
        unbind_binding_element(&orig.id, StartOrEnd::Start, scene);
        unbind_binding_element(&orig.id, StartOrEnd::End, scene);
    }
    if scene.get_non_deleted_element(&orig.id).is_none() { return; }
    let (cx, cy) = (orig.x + orig.width / 2., orig.y + orig.height / 2.);
    let [tx, ty] = point_rotate_rads([orig.x, orig.y], [cx, cy], orig.angle);
    let (dx, dy) = (x - tx, y - ty);
    let [nx, ny] = point_rotate_rads([x, y], [cx + dx, cy + dy], -orig.angle);
    scene.mutate_element(&orig.id, true, |e| { e.x = nx; e.y = ny; });
    update_bindings(&orig.id, scene, ctx, None);
    if let Some(t) = get_bound_text_element(orig, original) && scene.get_non_deleted_element(&t.id).is_some() {
        let (tx, ty) = (t.x + dx, t.y + dy);
        scene.mutate_element(&t.id, true, |e| { e.x = tx; e.y = ty; });
    }
    if orig.is_frame_like() {
        let children: Vec<&Element> = get_frame_children(original.elements_including_deleted(), &orig.id).into_iter().filter(|e| !e.is_deleted).collect();
        let moved: Vec<&Element> = std::iter::once(orig).chain(children.iter().copied()).collect();
        let arrows = get_frame_arrow_ids_to_reattach(&moved);
        let simul: FxHashSet<String> = children.iter().map(|e| e.id.clone()).collect();
        for child in &children {
            if scene.get_non_deleted_element(&child.id).is_none() || arrows.contains(&child.id) { continue; }
            let (ccx, ccy) = (child.x + child.width / 2., child.y + child.height / 2.);
            let [ctx_, cty] = point_rotate_rads([child.x, child.y], [ccx, ccy], child.angle);
            let (nx, ny) = (js_round(ctx_ + dx), js_round(cty + dy));
            let [px, py] = point_rotate_rads([nx, ny], [ccx + dx, ccy + dy], -child.angle);
            scene.mutate_element(&child.id, true, |e| { e.x = px; e.y = py; });
            update_bindings(&child.id, scene, ctx, Some(&simul));
        }
        move_frame_arrows(&arrows, [dx, dy], scene, Some(original), ctx.hooks);
    }
    remove_arrows_without_end_in_frame(std::slice::from_ref(&orig.id), scene);
}

fn cropping(scene: &Scene, edit: &StatsEdit, orig: &Element) -> Option<(Element, ImageCrop)> {
    if edit.original_app.cropping_element_id.as_deref() != Some(orig.id.as_str()) { return None; }
    let e = scene.get_non_deleted_element(&orig.id)?.clone();
    let c = e.image()?.crop?;
    Some((e, c))
}

fn set_crop(scene: &mut Scene, id: &str, c: ImageCrop, size: Option<(f64, f64)>) {
    scene.mutate_element(id, true, |e| {
        if let Some(i) = e.image_mut() { i.crop = Some(c); }
        if let Some((w, h)) = size { e.width = w; e.height = h; }
    });
}

fn position(scene: &mut Scene, edit: &StatsEdit, change: StatsChange, ctx: &BindingCtx) {
    let Some(orig) = edit.originals.first() else { return };
    let x = edit.property == StatsProperty::X;
    let [tx, ty] = top_left(orig);
    if edit.original_app.cropping_element_id.as_deref() == Some(orig.id.as_str()) {
        let Some((e, c)) = cropping(scene, edit, orig) else { return };
        let (fx, fy) = e.image().map_or((false, false), |i| (i.scale[0] == -1., i.scale[1] == -1.));
        let (uw, uh) = get_uncropped_width_and_height(&e);
        let mut next = c;
        match change {
            StatsChange::Typed(v) => {
                if x {
                    let natural = v * (c.natural_width / uw);
                    next.x = if fx { clamp(c.natural_width - natural - c.width, 0., c.natural_width - c.width) } else { clamp(natural, 0., c.natural_width - c.width) };
                } else {
                    next.y = clamp(v * (c.natural_height / uh), 0., c.natural_height - c.height);
                }
            }
            StatsChange::Drag { instant, .. } => {
                let dx = if x { instant } else { 0. } * if fx { -1. } else { 1. };
                let dy = if x { 0. } else { instant } * if fy { -1. } else { 1. };
                next.x = clamp(c.x + dx, 0., c.natural_width - c.width);
                next.y = clamp(c.y + dy, 0., c.natural_height - c.height);
            }
        }
        set_crop(scene, &e.id, next, None);
        return;
    }
    let (nx, ny) = match change {
        StatsChange::Typed(v) => if x { (v, ty) } else { (tx, v) },
        StatsChange::Drag { accumulated, by_step, .. } => {
            let at = |o: f64, t: f64| js_round(if by_step { get_step_sized_value(o + accumulated, STEP_SIZE) } else { t + accumulated });
            if x { (at(orig.x, tx), ty) } else { (tx, at(orig.y, ty)) }
        }
    };
    move_element(nx, ny, orig, scene, edit.original_map, ctx);
}

fn multi_position(scene: &mut Scene, edit: &StatsEdit, change: StatsChange, ctx: &BindingCtx) {
    let x = edit.property == StatsProperty::X;
    match change {
        StatsChange::Typed(v) => {
            for unit in get_atomic_units(edit.originals, edit.original_app) {
                let els = elements_in_unit(&unit, scene, edit.original_map);
                if els.len() > 1 {
                    let [x1, y1, ..] = get_common_bounds(els.iter().map(|(_, l)| l), &*scene);
                    let (nx, ny) = if x { (v, y1) } else { (x1, v) };
                    move_group_to(nx, ny, &els.iter().map(|(o, _)| o.clone()).collect::<Vec<_>>(), scene, edit.original_map, ctx);
                } else if let Some((o, l)) = els.first() && is_property_editable(l, edit.property) {
                    let [tx, ty] = top_left(o);
                    let (nx, ny) = if x { (v, ty) } else { (tx, v) };
                    move_element(nx, ny, o, scene, edit.original_map, ctx);
                }
            }
        }
        StatsChange::Drag { accumulated, by_step, .. } => {
            let d = if by_step { get_step_sized_value(accumulated, STEP_SIZE) } else { accumulated };
            for o in edit.originals {
                let [tx, ty] = top_left(o);
                let (nx, ny) = if x { (js_round(tx + d), ty) } else { (tx, js_round(ty + d)) };
                move_element(nx, ny, o, scene, edit.original_map, ctx);
            }
        }
    }
    scene.trigger_update();
}

fn move_group_to(x: f64, y: f64, originals: &[Element], scene: &mut Scene, original: &Scene, ctx: &BindingCtx) {
    let [x1, y1, ..] = get_common_bounds(originals, original);
    let (ox, oy) = (x - x1, y - y1);
    for o in originals {
        let Some(l) = scene.get_non_deleted_element(&o.id).cloned() else { continue };
        if l.is_text() && l.container_id().is_some() { continue; }
        let [tx, ty] = top_left(&l);
        move_element(tx + ox, ty + oy, o, scene, original, ctx);
    }
}

fn dimension(scene: &mut Scene, edit: &StatsEdit, change: StatsChange, ctx: &BindingCtx, m: &dyn Measure) {
    let Some(orig) = edit.originals.first() else { return };
    if scene.get_non_deleted_element(&orig.id).is_none() { return; }
    let w = edit.property == StatsProperty::Width;
    let keep = orig.is_image();
    let aspect = orig.width / orig.height;
    if edit.original_app.cropping_element_id.as_deref() == Some(orig.id.as_str()) {
        let Some((e, c)) = cropping(scene, edit, orig) else { return };
        let (fx, fy) = e.image().map_or((false, false), |i| (i.scale[0] == -1., i.scale[1] == -1.));
        let (uw, uh) = get_uncropped_width_and_height(&e);
        let (rw, rh) = (c.natural_width / uw, c.natural_height / uh);
        let max_w = if fx { c.width + c.x } else { c.natural_width - c.x };
        let max_h = if fy { c.height + c.y } else { c.natural_height - c.y };
        let (min_w, min_h) = (MINIMAL_CROP_SIZE * rw, MINIMAL_CROP_SIZE * rh);
        let mut next = c;
        match change {
            StatsChange::Typed(v) => {
                if w {
                    let nw = clamp(v * rw, min_w, max_w);
                    next.width = nw;
                    next.x = if fx { c.x + c.width - nw } else { c.x };
                } else {
                    let nh = clamp(v * rh, min_h, max_h);
                    next.height = nh;
                    next.y = if fy { c.y + c.height - nh } else { c.y };
                }
            }
            StatsChange::Drag { instant, .. } => {
                let nw = clamp(c.width + if w { instant } else { 0. }, min_w, max_w);
                let nh = clamp(c.height + if w { 0. } else { instant }, min_w, max_h);
                next = ImageCrop { x: if fx { c.x + c.width - nw } else { c.x }, y: if fy { c.y + c.height - nh } else { c.y }, width: nw, height: nh, ..c };
            }
        }
        set_crop(scene, &e.id, next, Some((next.width / rw, next.height / rh)));
        return;
    }
    let handle = if w { HandleType::E } else { HandleType::S };
    let (nw, nh) = match change {
        StatsChange::Typed(v) => (
            (if w { v } else if keep { v * aspect } else { orig.width }).max(MIN_WIDTH_OR_HEIGHT),
            (if !w { v } else if keep { v / aspect } else { orig.height }).max(MIN_WIDTH_OR_HEIGHT),
        ),
        StatsChange::Drag { accumulated, by_step, .. } => {
            let stepped = |v: f64| if by_step { get_step_sized_value(v, STEP_SIZE) } else { js_round(v) };
            let mut nw = (orig.width + if w { accumulated } else { 0. }).max(0.);
            let mut nh = (orig.height + if w { 0. } else { accumulated }).max(0.);
            if w { nw = stepped(nw) } else { nh = stepped(nh) }
            if keep { if w { nh = hundredths(nw / aspect) } else { nw = hundredths(nh * aspect) } }
            (nw.max(MIN_WIDTH_OR_HEIGHT), nh.max(MIN_WIDTH_OR_HEIGHT))
        }
    };
    resize_single_element(nw, nh, &orig.id, orig, edit.original_map, scene, handle, SingleOpts { maintain_aspect_ratio: keep, ..Default::default() }, m, ctx.hooks);
    if matches!(change, StatsChange::Typed(_)) { update_frame_membership(scene, &orig.id, edit.original_app); }
}

fn multi_dimension(scene: &mut Scene, edit: &StatsEdit, change: StatsChange, ctx: &BindingCtx, m: &dyn Measure) {
    let w = edit.property == StatsProperty::Width;
    let handle = if w { HandleType::E } else { HandleType::S };
    let (typed, accumulated, by_step) = match change { StatsChange::Typed(v) => (Some(v), 0., false), StatsChange::Drag { accumulated, by_step, .. } => (None, accumulated, by_step) };
    let stepped = |v: f64| if by_step { get_step_sized_value(v, STEP_SIZE) } else { js_round(v) };
    for unit in get_atomic_units(edit.originals, edit.original_app) {
        let els = elements_in_unit(&unit, scene, edit.original_map);
        if els.len() > 1 {
            let originals: Vec<Element> = els.iter().map(|(o, _)| o.clone()).collect();
            let [x1, y1, x2, y2] = get_common_bounds(&originals, edit.original_map);
            let (iw, ih) = (x2 - x1, y2 - y1);
            let (nw, nh) = match typed {
                Some(v) => ((if w { v.max(0.) } else { iw }).max(MIN_WIDTH_OR_HEIGHT), (if w { ih } else { v.max(0.) }).max(MIN_WIDTH_OR_HEIGHT)),
                None => {
                    let mut nw = (iw + if w { accumulated } else { 0. }).max(0.);
                    let mut nh = (ih + if w { 0. } else { accumulated }).max(0.);
                    if w { nw = stepped(nw) } else { nh = stepped(nh) }
                    (nw.max(MIN_WIDTH_OR_HEIGHT), nh.max(MIN_WIDTH_OR_HEIGHT))
                }
            };
            resize_group(nw, nh, ih, iw / ih, [x1, y1], w, &originals, scene, edit.original_map, ctx, m);
        } else if let Some((o, l)) = els.first() && is_property_editable(l, edit.property) {
            let base = if typed.is_some() { l } else { o };
            let mut nw = if w { typed.unwrap_or(base.width + accumulated).max(0.) } else { base.width };
            let mut nh = if w { base.height } else { typed.unwrap_or(base.height + accumulated).max(0.) };
            if w { nw = stepped(nw) } else { nh = stepped(nh) }
            resize_single_element(nw.max(MIN_WIDTH_OR_HEIGHT), nh.max(MIN_WIDTH_OR_HEIGHT), &o.id, o, edit.original_map, scene, handle, SingleOpts::default(), m, ctx.hooks);
            if typed.is_some() { update_frame_membership(scene, &o.id, edit.original_app); }
        }
    }
    scene.trigger_update();
}

fn resize_group(mut nw: f64, mut nh: f64, ih: f64, aspect: f64, anchor: [f64; 2], w: bool, originals: &[Element], scene: &mut Scene, original: &Scene, ctx: &BindingCtx, m: &dyn Measure) {
    if w { nh = hundredths(nw / aspect) } else { nw = hundredths(nh * aspect) }
    let _ = nw;
    let scale = nh / ih;
    for o in originals { resize_element_in_group(anchor, w, scale, o, scene, original, ctx, m); }
}

fn resize_element_in_group(anchor: [f64; 2], w: bool, scale: f64, o: &Element, scene: &mut Scene, original: &Scene, ctx: &BindingCtx, m: &dyn Measure) {
    let Some(latest) = scene.get_non_deleted_element(&o.id).cloned() else { return };
    if latest.is_text() && is_sticky_note_bound_text(&latest, scene) { return; }
    let handle = if w { HandleType::E } else { HandleType::S };
    let (nw, nh) = (o.width * scale, o.height * scale);
    let (x, y) = (anchor[0] + (o.x - anchor[0]) * scale, anchor[1] + (o.y - anchor[1]) * scale);
    let points = rescale_points_in_element(o, nw, nh, false);
    let font = o.text().map(|t| t.font_size * scale);
    scene.mutate_element(&o.id, true, |e| {
        (e.width, e.height, e.x, e.y) = (nw, nh, x, y);
        if let (Some(p), Some(dst)) = (points.clone(), e.points_mut()) { *dst = p; }
        if let (Some(f), Some(t)) = (font, e.text_mut()) { t.font_size = f; }
    });
    if latest.is_sticky_note() {
        let Some(c) = scene.get_element(&o.id).cloned() else { return };
        let intent = get_sticky_note_resize_intent(&c, original, handle, true, false, false);
        update_sticky_note_layout(scene, &o.id, None, &super::sticky::StickyNoteLayoutOpts { anchor: Some(VerticalResizeAnchor::Top), ..intent }, m);
        update_bound_elements(&o.id, scene, &UpdateBoundOpts::default(), ctx.hooks);
        return;
    }
    if let Some(t) = get_bound_text_element(o, original) {
        let f = t.text().map_or(0., |d| d.font_size) * scale;
        update_bound_elements(&o.id, scene, &UpdateBoundOpts::default(), ctx.hooks);
        if scene.get_element(&t.id).is_some_and(|e| e.is_text()) {
            scene.mutate_element(&t.id, true, |e| if let Some(d) = e.text_mut() { d.font_size = f; });
            handle_bind_text_resize(scene, &o.id, m, Some(handle), true, false, false);
        }
    }
}

fn dragged_angle(orig_angle: f64, accumulated: f64, by_step: bool) -> f64 {
    let orig = hundredths(radians_to_degrees(orig_angle));
    let mut next = (orig + js_round(accumulated)) % 360.;
    if by_step { next = get_step_sized_value(next, ANGLE_STEP_SIZE); }
    if next < 0. { next + 360. } else { next }
}

fn set_angle(scene: &mut Scene, id: &str, angle: f64) {
    scene.mutate_element(id, true, |e| e.angle = angle);
    let Some(e) = scene.get_element(id).cloned() else { return };
    if !e.is_arrow() && let Some(t) = get_bound_text_element(&e, &*scene).map(|t| t.id.clone()) { scene.mutate_element(&t, true, |e| e.angle = angle); }
}

fn angle(scene: &mut Scene, edit: &StatsEdit, change: StatsChange, ctx: &BindingCtx) {
    let Some(orig) = edit.originals.first().filter(|o| !o.is_elbow_arrow()) else { return };
    if scene.get_non_deleted_element(&orig.id).is_none() { return; }
    let deg = match change { StatsChange::Typed(v) => v, StatsChange::Drag { accumulated, by_step, .. } => dragged_angle(orig.angle, accumulated, by_step) };
    set_angle(scene, &orig.id, degrees_to_radians(deg));
    update_bindings(&orig.id, scene, ctx, None);
}

fn multi_angle(scene: &mut Scene, edit: &StatsEdit, change: StatsChange) {
    let turn: Vec<&Element> = edit.originals.iter().filter(|o| !is_in_group(o) && is_property_editable(o, StatsProperty::Angle) && scene.get_non_deleted_element(&o.id).is_some()).collect();
    for o in turn {
        let deg = match change { StatsChange::Typed(v) => v, StatsChange::Drag { accumulated, by_step, .. } => dragged_angle(o.angle, accumulated, by_step) };
        set_angle(scene, &o.id, degrees_to_radians(deg));
    }
    scene.trigger_update();
}

fn font_size(scene: &mut Scene, edit: &StatsEdit, change: StatsChange, m: &dyn Measure) {
    for o in edit.originals {
        let Some(latest) = scene.get_non_deleted_element(&o.id).filter(|e| e.is_text()).cloned() else { continue };
        let next = match change {
            StatsChange::Typed(v) if !edit.multi || v != 0. => js_round(v).max(MIN_FONT_SIZE),
            StatsChange::Typed(_) => js_round(get_base_font_size(o, &*scene)).max(MIN_FONT_SIZE),
            StatsChange::Drag { accumulated, by_step, .. } => {
                let mut n = (js_round(get_base_font_size(o, &*scene)) + js_round(accumulated)).max(MIN_FONT_SIZE);
                if by_step { n = get_step_sized_value(n, FONT_STEP_SIZE); }
                n
            }
        };
        let mut updated = latest.clone();
        apply_base_font_size(&mut updated, next, &*scene);
        let (fs, base) = updated.text().map(|t| (t.font_size, t.base_font_size)).unwrap_or_default();
        scene.mutate_element(&o.id, true, |e| if let Some(t) = e.text_mut() { (t.font_size, t.base_font_size) = (fs, base); });
        let Some(now) = scene.get_element(&o.id).cloned() else { continue };
        let container = now.container_id().map(str::to_string);
        redraw_text_bounding_box(scene, &now, container.as_deref(), m);
    }
    if edit.multi { scene.trigger_update(); }
}
