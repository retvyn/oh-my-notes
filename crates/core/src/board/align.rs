use super::binding::{BindingHooks, BindingStore, UpdateBoundOpts, update_bound_elements};
use super::bounds::{BoundingBox, get_common_bounding_box};
use super::groups::get_selected_elements_by_group;
use super::types::Element;
use rustc_hash::FxHashSet;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis { X, Y }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position { Start, Center, End }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alignment { pub position: Position, pub axis: Axis }

fn groups_of(selected: &[&Element], store: &dyn BindingStore, selected_group_ids: &BTreeMap<String, bool>, editing_group_id: Option<&str>) -> Vec<Vec<Element>> {
    get_selected_elements_by_group(selected, store, selected_group_ids, editing_group_id).into_iter()
        .map(|g| g.into_iter().filter(|e| !e.is_deleted).cloned().collect()).collect()
}

fn translate_group(group: &[Element], dx: f64, dy: f64, store: &mut dyn BindingStore, hooks: &dyn BindingHooks) -> Vec<Element> {
    let ids: FxHashSet<String> = group.iter().map(|e| e.id.clone()).collect();
    group.iter().filter_map(|e| {
        let (x, y) = (e.x + dx, e.y + dy);
        store.update(&e.id, &mut |m| { m.x = x; m.y = y; });
        update_bound_elements(&e.id, store, &UpdateBoundOpts { simultaneously_updated: Some(&ids), changed_elements: &[] }, hooks);
        store.get_element(&e.id).cloned()
    }).collect()
}

fn bb_min(b: &BoundingBox, axis: Axis) -> f64 { if axis == Axis::X { b.min_x } else { b.min_y } }
fn bb_max(b: &BoundingBox, axis: Axis) -> f64 { if axis == Axis::X { b.max_x } else { b.max_y } }
fn bb_mid(b: &BoundingBox, axis: Axis) -> f64 { if axis == Axis::X { b.mid_x } else { b.mid_y } }
fn bb_extent(b: &BoundingBox, axis: Axis) -> f64 { if axis == Axis::X { b.width } else { b.height } }
fn on_axis(axis: Axis, v: f64) -> (f64, f64) { if axis == Axis::X { (v, 0.) } else { (0., v) } }

pub fn align_elements(selected: &[&Element], alignment: Alignment, store: &mut dyn BindingStore, selected_group_ids: &BTreeMap<String, bool>, editing_group_id: Option<&str>, hooks: &dyn BindingHooks) -> Vec<Element> {
    let groups = groups_of(selected, store, selected_group_ids, editing_group_id);
    let selection = get_common_bounding_box(selected.iter().copied(), store);
    let mut out = vec![];
    for g in groups {
        let gb = get_common_bounding_box(g.iter(), store);
        let Alignment { axis, position } = alignment;
        let v = match position {
            Position::Start => bb_min(&selection, axis) - bb_min(&gb, axis),
            Position::End => bb_max(&selection, axis) - bb_max(&gb, axis),
            Position::Center => (bb_min(&selection, axis) + bb_max(&selection, axis)) / 2. - (bb_min(&gb, axis) + bb_max(&gb, axis)) / 2.,
        };
        let (dx, dy) = on_axis(axis, v);
        out.extend(translate_group(&g, dx, dy, store, hooks));
    }
    out
}

pub fn distribute_elements(selected: &[&Element], axis: Axis, store: &mut dyn BindingStore, selected_group_ids: &BTreeMap<String, bool>, editing_group_id: Option<&str>, hooks: &dyn BindingHooks) -> Vec<Element> {
    let bounds = get_common_bounding_box(selected.iter().copied(), store);
    let mut groups: Vec<(Vec<Element>, BoundingBox)> = groups_of(selected, store, selected_group_ids, editing_group_id).into_iter()
        .map(|g| { let b = get_common_bounding_box(g.iter(), store); (g, b) }).collect();
    groups.sort_by(|a, b| bb_mid(&a.1, axis).total_cmp(&bb_mid(&b.1, axis)));
    let span: f64 = groups.iter().map(|g| bb_extent(&g.1, axis)).sum();
    let n = groups.len() as f64;
    let step = (bb_extent(&bounds, axis) - span) / (n - 1.);
    let mut out = vec![];
    if step < 0. {
        let i0 = groups.iter().position(|g| bb_min(&g.1, axis) == bb_min(&bounds, axis));
        let i1 = groups.iter().position(|g| bb_max(&g.1, axis) == bb_max(&bounds, axis));
        let (Some(i0), Some(i1)) = (i0, i1) else { return out };
        let step = (bb_mid(&groups[i1].1, axis) - bb_mid(&groups[i0].1, axis)) / (n - 1.);
        let mut pos = bb_mid(&groups[i0].1, axis);
        for (i, (g, b)) in groups.iter().enumerate() {
            let mut v = 0.;
            if i != i0 && i != i1 { pos += step; v = pos - bb_mid(b, axis); }
            let (dx, dy) = on_axis(axis, v);
            out.extend(translate_group(g, dx, dy, store, hooks));
        }
        return out;
    }
    let mut pos = bb_min(&bounds, axis);
    for (g, b) in &groups {
        let (dx, dy) = on_axis(axis, pos - bb_min(b, axis));
        pos += step + bb_extent(b, axis);
        out.extend(translate_group(g, dx, dy, store, hooks));
    }
    out
}
