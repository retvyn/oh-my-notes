use fdl_core::board::app_state::AppState;
use fdl_core::board::math::Point;
use fdl_core::board::mutate::fix_timestamp;
use fdl_core::board::new_element::*;
use fdl_core::board::random::reseed;
use fdl_core::board::text_measure::{TestMeasure, reset_char_width_cache};
use fdl_core::board::types::*;
use fdl_core::board::utils::get_size_from_points;
use std::collections::BTreeSet;

pub const M: &TestMeasure = &TestMeasure;

pub fn setup() {
    reseed(1);
    fix_timestamp(Some(1));
    reset_char_width_cache();
}

pub fn opts(id: &str, x: f64, y: f64, w: f64, h: f64) -> ElementOpts {
    ElementOpts { id: Some(id.into()), x, y, width: w, height: h, ..Default::default() }
}

pub fn rect(id: &str, x: f64, y: f64, w: f64, h: f64) -> Element {
    new_element(ElementType::Rectangle, opts(id, x, y, w, h))
}

pub fn shape(ty: ElementType, id: &str, x: f64, y: f64, w: f64, h: f64) -> Element {
    match ty {
        ElementType::Frame => new_frame_element(opts(id, x, y, w, h), None),
        ElementType::MagicFrame => new_magic_frame_element(opts(id, x, y, w, h), None),
        ElementType::StickyNote => new_sticky_note_element(opts(id, x, y, w, h), Some(h)),
        ElementType::Image => new_image_element(opts(id, x, y, w, h), None, Some("file1".into()), None, None),
        ElementType::Arrow => new_arrow_element(opts(id, x, y, w, h), vec![[0., 0.], [w, h]], None, Some(Arrowhead::Arrow), false, None),
        ElementType::Line => new_linear_element(opts(id, x, y, w, h), vec![[0., 0.], [w, h]], None),
        _ => new_element(ty, opts(id, x, y, w, h)),
    }
}

pub fn arrow(id: &str, x: f64, y: f64, points: Vec<Point>) -> Element {
    let (w, h) = get_size_from_points(&points);
    new_arrow_element(opts(id, x, y, w, h), points, None, Some(Arrowhead::Arrow), false, None)
}

pub fn line(id: &str, x: f64, y: f64, points: Vec<Point>) -> Element {
    let (w, h) = get_size_from_points(&points);
    new_linear_element(opts(id, x, y, w, h), points, None)
}

pub fn text_el(id: &str, text: &str, x: f64, y: f64) -> Element {
    new_text_element(
        TextOpts { text: text.into(), original_text: Some(text.into()), ..Default::default() },
        ElementOpts { id: Some(id.into()), ..ElementOpts::at(x, y) },
        M,
    )
}

pub fn bind_text(container: &mut Element, label: &Element) {
    container.bound_elements.get_or_insert_default().push(BoundElement { id: label.id.clone(), kind: BoundType::Text });
}

pub fn ids(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|s| s.to_string()).collect()
}

pub fn selected(v: &[&str]) -> AppState {
    AppState { selected_element_ids: ids(v), ..Default::default() }
}

pub fn close(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}
