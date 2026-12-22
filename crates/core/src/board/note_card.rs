use super::binding::{
    BindingHooks, ElbowOptions, ElbowUpdate, MovePointsOpts, PointUpdate,
    PointsPositionUpdates, UpdateBoundOpts, bind_binding_element, binding_of, move_points,
    update_bound_elements,
};
use super::bounds::{Bounds, aabb_for_element, element_overlaps_with_frame};
use super::color::{Rgba, color_or_black, parse_color};
use super::consts::font_family;
use super::display::{
    DisplayItem, Fill, FillRule, LineCap, LineJoin, Neutral, Paint, Stroke, text_run,
};
use super::flowchart::LinkDirection;
use super::frame::elements_are_in_frame_bounds;
use super::math::{PRECISION, Point, point_rotate_rads};
use super::mutate::{bump_version, mutate_element};
use super::new_element::{ElementOpts, new_arrow_element, new_element};
use super::scene::Scene;
use super::shape::{PathCmd, rounded_rect_path};
use super::text_measure::{Font, Measure, get_line_height_in_px, get_line_width};
use super::text_wrapping::wrap_text;
use super::types::{
    Arrowhead, BindMode, Element, ElementType, FillStyle, Roundness, StartOrEnd, StrokeStyle,
    TextAlign, roundness,
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::VecDeque;

pub const NOTE_CARD_KEY: &str = "omnNoteCard";
pub const DEFAULT_NOTE_CARD_WIDTH: f64 = 280.;
pub const DEFAULT_NOTE_CARD_HEIGHT: f64 = 188.;
pub const NOTE_CARD_HEADER_HEIGHT: f64 = 38.;
pub const NOTE_CARD_COLLAPSED_HEIGHT: f64 = 44.;
pub const NOTE_CARD_MIN_WIDTH: f64 = 180.;
pub const NOTE_CARD_MIN_HEIGHT: f64 = 44.;
pub const NOTE_CARD_ACCENT_HEIGHT: f64 = 4.;
pub const NOTE_CARD_CORNER_RADIUS: f64 = 10.;
pub const NOTE_CARD_DEFAULT_GAP: f64 = 28.;
pub const NOTE_CARD_LINK_GAP: f64 = 88.;
const NOTE_CARD_PORT_OFFSET_PX: f64 = 13.;
const NOTE_CARD_PORT_HIT_RADIUS_PX: f64 = 10.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteCardTint {
    pub id: &'static str,
    pub name_en: &'static str,
    pub name_zh: &'static str,
    pub bg: &'static str,
    pub accent: &'static str,
    pub border: &'static str,
}

pub const NOTE_CARD_PALETTE: [NoteCardTint; 6] = [
    NoteCardTint {
        id: "paper",
        name_en: "Paper",
        name_zh: "素白",
        bg: "#ffffff",
        accent: "#64748b",
        border: "#d8dee9",
    },
    NoteCardTint {
        id: "amber",
        name_en: "Amber",
        name_zh: "暖黄",
        bg: "#fff9db",
        accent: "#e67700",
        border: "#f3d977",
    },
    NoteCardTint {
        id: "sage",
        name_en: "Sage",
        name_zh: "青绿",
        bg: "#ebfbee",
        accent: "#2f9e44",
        border: "#9ce2a7",
    },
    NoteCardTint {
        id: "sky",
        name_en: "Sky",
        name_zh: "晴蓝",
        bg: "#e7f5ff",
        accent: "#1971c2",
        border: "#91cbfc",
    },
    NoteCardTint {
        id: "lavender",
        name_en: "Lavender",
        name_zh: "浅紫",
        bg: "#f3f0ff",
        accent: "#6741d9",
        border: "#c5b3fa",
    },
    NoteCardTint {
        id: "rose",
        name_en: "Rose",
        name_zh: "柔粉",
        bg: "#fff0f6",
        accent: "#c2255c",
        border: "#f7b2cb",
    },
];

pub fn default_card_tint() -> NoteCardTint {
    NOTE_CARD_PALETTE[0]
}

pub fn find_card_tint(color: &str) -> Option<NoteCardTint> {
    let key = color.trim().to_ascii_lowercase();
    if key.is_empty() {
        return Some(default_card_tint());
    }
    NOTE_CARD_PALETTE
        .iter()
        .copied()
        .find(|t| t.id == key || t.bg == key || t.accent == key)
}

pub fn resolve_card_colors(color: &str) -> (String, String, String) {
    if let Some(t) = find_card_tint(color) {
        return (t.bg.to_string(), t.accent.to_string(), t.border.to_string());
    }
    if parse_color(color).is_some() {
        return (
            color.trim().to_string(),
            "#4f6bed".to_string(),
            "#cbd5e1".to_string(),
        );
    }
    let d = default_card_tint();
    (d.bg.to_string(), d.accent.to_string(), d.border.to_string())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteCardData {
    #[serde(default)]
    pub doc_id: String,
    #[serde(default)]
    pub rel_path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub excerpt: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expanded_height: Option<f64>,
}

pub fn is_note_card(e: &Element) -> bool {
    e.ty() == ElementType::Rectangle
        && e.custom_data
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|o| o.get(NOTE_CARD_KEY))
            .is_some_and(Value::is_object)
}

pub fn note_card_data(e: &Element) -> Option<NoteCardData> {
    if e.ty() != ElementType::Rectangle {
        return None;
    }
    let raw = e
        .custom_data
        .as_ref()?
        .as_object()?
        .get(NOTE_CARD_KEY)?;
    if !raw.is_object() {
        return None;
    }
    serde_json::from_value(raw.clone()).ok()
}

pub fn set_note_card_data(e: &mut Element, data: &NoteCardData) {
    let val = serde_json::to_value(data).unwrap_or(Value::Null);
    let mut obj = e
        .custom_data
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(Map::new);
    obj.insert(NOTE_CARD_KEY.to_string(), val);
    e.custom_data = Some(Value::Object(obj));
}

pub fn note_card_excerpt(plain_text: &str, max_chars: usize) -> String {
    let cap = max_chars.max(24);
    let mut lines: Vec<String> = vec![];
    for raw in plain_text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        lines.push(trimmed.to_string());
        if lines.len() >= 8 {
            break;
        }
    }
    let joined = lines.join("\n");
    let count = joined.chars().count();
    if count <= cap {
        joined
    } else {
        let head: String = joined.chars().take(cap.saturating_sub(1)).collect();
        format!("{}…", head.trim_end())
    }
}

pub fn create_note_card(
    doc_id: &str,
    rel_path: &str,
    title: &str,
    excerpt: &str,
    pos: [f64; 2],
    size: [f64; 2],
    color: &str,
) -> Element {
    let width = if size[0].is_finite() && size[0] > 0. {
        size[0].max(NOTE_CARD_MIN_WIDTH)
    } else {
        DEFAULT_NOTE_CARD_WIDTH
    };
    let height = if size[1].is_finite() && size[1] > 0. {
        size[1].max(NOTE_CARD_MIN_HEIGHT)
    } else {
        DEFAULT_NOTE_CARD_HEIGHT
    };
    let (bg, _accent, border) = resolve_card_colors(color);
    let color_key = find_card_tint(color)
        .map(|t| t.bg.to_string())
        .unwrap_or_else(|| bg.clone());
    let data = NoteCardData {
        doc_id: doc_id.to_string(),
        rel_path: rel_path.to_string(),
        title: title.to_string(),
        excerpt: excerpt.to_string(),
        color: color_key,
        collapsed: false,
        expanded_height: None,
    };
    let mut custom = Map::new();
    custom.insert(
        NOTE_CARD_KEY.to_string(),
        serde_json::to_value(&data).unwrap_or(Value::Null),
    );
    let opts = ElementOpts {
        x: pos[0],
        y: pos[1],
        width,
        height,
        background_color: bg,
        stroke_color: border,
        fill_style: FillStyle::Solid,
        stroke_width: 1.5,
        stroke_style: StrokeStyle::Solid,
        roughness: 0.,
        roundness: Some(Roundness {
            kind: roundness::ADAPTIVE_RADIUS,
            value: Some(NOTE_CARD_CORNER_RADIUS),
        }),
        custom_data: Some(Value::Object(custom)),
        ..Default::default()
    };
    new_element(ElementType::Rectangle, opts)
}

pub fn update_note_card_preview(e: &mut Element, title: &str, excerpt: &str) -> bool {
    let Some(mut data) = note_card_data(e) else {
        return false;
    };
    if data.title == title && data.excerpt == excerpt {
        return false;
    }
    data.title = title.to_string();
    data.excerpt = excerpt.to_string();
    set_note_card_data(e, &data);
    bump_version(e, None);
    true
}

pub fn update_note_card_doc_ref(
    e: &mut Element,
    doc_id: &str,
    rel_path: &str,
    title: &str,
    excerpt: &str,
) -> bool {
    let Some(mut data) = note_card_data(e) else {
        return false;
    };
    if data.doc_id == doc_id
        && data.rel_path == rel_path
        && data.title == title
        && data.excerpt == excerpt
    {
        return false;
    }
    data.doc_id = doc_id.to_string();
    data.rel_path = rel_path.to_string();
    data.title = title.to_string();
    data.excerpt = excerpt.to_string();
    set_note_card_data(e, &data);
    bump_version(e, None);
    true
}

pub fn set_note_card_color(e: &mut Element, color: &str) -> bool {
    let Some(mut data) = note_card_data(e) else {
        return false;
    };
    let (bg, _accent, border) = resolve_card_colors(color);
    let next_color = find_card_tint(color)
        .map(|t| t.bg.to_string())
        .unwrap_or_else(|| bg.clone());
    if data.color == next_color && e.background_color == bg && e.stroke_color == border {
        return false;
    }
    data.color = next_color;
    e.background_color = bg;
    e.stroke_color = border;
    set_note_card_data(e, &data);
    bump_version(e, None);
    true
}

pub fn sync_note_card_collapsed_after_resize(e: &mut Element) -> bool {
    let Some(mut data) = note_card_data(e) else {
        return false;
    };
    if !data.collapsed || e.height <= NOTE_CARD_COLLAPSED_HEIGHT + 16. {
        return false;
    }
    data.collapsed = false;
    data.expanded_height = None;
    set_note_card_data(e, &data);
    bump_version(e, None);
    true
}

pub fn toggle_note_card_collapsed(e: &mut Element) -> bool {
    let Some(mut data) = note_card_data(e) else {
        return false;
    };
    if data.collapsed {
        data.collapsed = false;
        let restore = data
            .expanded_height
            .take()
            .filter(|h| h.is_finite() && *h > NOTE_CARD_COLLAPSED_HEIGHT)
            .unwrap_or(DEFAULT_NOTE_CARD_HEIGHT);
        e.height = restore;
    } else {
        data.collapsed = true;
        if e.height > NOTE_CARD_COLLAPSED_HEIGHT {
            data.expanded_height = Some(e.height);
        }
        e.height = NOTE_CARD_COLLAPSED_HEIGHT;
    }
    set_note_card_data(e, &data);
    bump_version(e, None);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardControl {
    Collapse,
    OpenTab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CardPort {
    Top,
    Right,
    Bottom,
    Left,
}

impl CardPort {
    pub const ALL: [CardPort; 4] = [
        CardPort::Top,
        CardPort::Right,
        CardPort::Bottom,
        CardPort::Left,
    ];

    pub fn direction(self) -> LinkDirection {
        match self {
            CardPort::Top => LinkDirection::Up,
            CardPort::Right => LinkDirection::Right,
            CardPort::Bottom => LinkDirection::Down,
            CardPort::Left => LinkDirection::Left,
        }
    }
}

fn to_card_local(e: &Element, p: Point) -> Point {
    let center = [e.x + e.width / 2., e.y + e.height / 2.];
    let unrot = if e.angle.abs() > 1e-9 {
        point_rotate_rads(p, center, -e.angle)
    } else {
        p
    };
    [unrot[0] - e.x, unrot[1] - e.y]
}

fn from_card_local(e: &Element, local: Point) -> Point {
    let world = [e.x + local[0], e.y + local[1]];
    if e.angle.abs() > 1e-9 {
        let center = [e.x + e.width / 2., e.y + e.height / 2.];
        point_rotate_rads(world, center, e.angle)
    } else {
        world
    }
}

pub fn collapse_button_rect(e: &Element) -> [f64; 4] {
    let w = e.width.abs();
    [w - 52., 9., 20., 22.]
}

pub fn open_tab_button_rect(e: &Element) -> [f64; 4] {
    let w = e.width.abs();
    [w - 28., 9., 20., 22.]
}

fn in_rect(p: Point, r: [f64; 4]) -> bool {
    p[0] >= r[0] && p[0] <= r[0] + r[2] && p[1] >= r[1] && p[1] <= r[1] + r[3]
}

pub fn card_control_at(e: &Element, scene_pt: Point) -> Option<CardControl> {
    if !is_note_card(e) || e.width.abs() < 120. || e.height.abs() < 34. {
        return None;
    }
    let local = to_card_local(e, scene_pt);
    if in_rect(local, open_tab_button_rect(e)) {
        return Some(CardControl::OpenTab);
    }
    if in_rect(local, collapse_button_rect(e)) {
        return Some(CardControl::Collapse);
    }
    None
}

pub fn card_port_anchor(e: &Element, port: CardPort) -> Point {
    let (w, h) = (e.width, e.height);
    let local = match port {
        CardPort::Top => [w / 2., 0.],
        CardPort::Right => [w, h / 2.],
        CardPort::Bottom => [w / 2., h],
        CardPort::Left => [0., h / 2.],
    };
    from_card_local(e, local)
}

pub fn card_port_center(e: &Element, port: CardPort, zoom: f64) -> Point {
    let z = zoom.max(0.1);
    let off = NOTE_CARD_PORT_OFFSET_PX / z;
    let (w, h) = (e.width, e.height);
    let local = match port {
        CardPort::Top => [w / 2., -off],
        CardPort::Right => [w + off, h / 2.],
        CardPort::Bottom => [w / 2., h + off],
        CardPort::Left => [-off, h / 2.],
    };
    from_card_local(e, local)
}

pub fn card_port_at(e: &Element, scene_pt: Point, zoom: f64) -> Option<CardPort> {
    if !is_note_card(e) || e.locked {
        return None;
    }
    let r = NOTE_CARD_PORT_HIT_RADIUS_PX / zoom.max(0.1);
    let mut best: Option<(CardPort, f64)> = None;
    for port in CardPort::ALL {
        let c = card_port_center(e, port, zoom);
        let d = (scene_pt[0] - c[0]).hypot(scene_pt[1] - c[1]);
        if d <= r && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((port, d));
        }
    }
    best.map(|(p, _)| p)
}

fn rects_overlap(a: Bounds, b: Bounds, pad: f64) -> bool {
    a[0] - pad < b[2] && a[2] + pad > b[0] && a[1] - pad < b[3] && a[3] + pad > b[1]
}

pub fn find_free_card_slot(
    scene: &Scene,
    anchor: &Element,
    size: [f64; 2],
    direction: LinkDirection,
    gap: f64,
) -> [f64; 2] {
    let w = size[0].max(NOTE_CARD_MIN_WIDTH);
    let h = size[1].max(NOTE_CARD_MIN_HEIGHT);
    let base = match direction {
        LinkDirection::Right => [anchor.x + anchor.width + gap, anchor.y + (anchor.height - h) / 2.],
        LinkDirection::Left => [anchor.x - gap - w, anchor.y + (anchor.height - h) / 2.],
        LinkDirection::Down => [anchor.x + (anchor.width - w) / 2., anchor.y + anchor.height + gap],
        LinkDirection::Up => [anchor.x + (anchor.width - w) / 2., anchor.y - gap - h],
    };
    let obstacles: Vec<Bounds> = scene
        .non_deleted_elements()
        .filter(|e| !e.is_linear() && !e.is_frame_like())
        .map(|e| aabb_for_element(e, scene, None))
        .collect();
    let horizontal = matches!(direction, LinkDirection::Left | LinkDirection::Right);
    let step = if horizontal { h + NOTE_CARD_DEFAULT_GAP } else { w + NOTE_CARD_DEFAULT_GAP };
    let pad = 8.;
    let free = |pos: [f64; 2]| {
        let cand = [pos[0], pos[1], pos[0] + w, pos[1] + h];
        obstacles.iter().all(|o| !rects_overlap(cand, *o, pad))
    };
    if free(base) {
        return base;
    }
    for k in 1..=24 {
        for sign in [1., -1.] {
            let delta = sign * k as f64 * step;
            let cand = if horizontal {
                [base[0], base[1] + delta]
            } else {
                [base[0] + delta, base[1]]
            };
            if free(cand) {
                return cand;
            }
        }
    }
    base
}

fn infer_direction(from: &Element, to: &Element) -> LinkDirection {
    let dx = (to.x + to.width / 2.) - (from.x + from.width / 2.);
    let dy = (to.y + to.height / 2.) - (from.y + from.height / 2.);
    if dx.abs() >= dy.abs() {
        if dx >= 0. { LinkDirection::Right } else { LinkDirection::Left }
    } else if dy >= 0. {
        LinkDirection::Down
    } else {
        LinkDirection::Up
    }
}

pub fn connect_note_cards(
    scene: &mut Scene,
    from_id: &str,
    to_id: &str,
    direction: LinkDirection,
    end_arrowhead: Option<Arrowhead>,
    zoom: f64,
    hooks: &dyn BindingHooks,
) -> Option<Element> {
    let s = scene.get_non_deleted_element(from_id)?.clone();
    let end = scene.get_non_deleted_element(to_id)?.clone();
    const PAD: f64 = 6.;
    let (sx, sy) = match direction {
        LinkDirection::Up => (s.x + s.width / 2., s.y - PAD),
        LinkDirection::Down => (s.x + s.width / 2., s.y + s.height + PAD),
        LinkDirection::Right => (s.x + s.width + PAD, s.y + s.height / 2.),
        LinkDirection::Left => (s.x - PAD, s.y + s.height / 2.),
    };
    let (ex, ey) = match direction {
        LinkDirection::Up => (end.x + end.width / 2. - sx, end.y + end.height - sy + PAD),
        LinkDirection::Down => (end.x + end.width / 2. - sx, end.y - sy - PAD),
        LinkDirection::Right => (end.x - sx - PAD, end.y + end.height / 2. - sy),
        LinkDirection::Left => (end.x + end.width - sx + PAD, end.y + end.height / 2. - sy),
    };
    let stroke = note_card_data(&s)
        .map(|d| resolve_card_colors(&d.color).1)
        .unwrap_or_else(|| "#64748b".to_string());
    let o = ElementOpts {
        x: sx,
        y: sy,
        stroke_color: stroke,
        stroke_width: 2.,
        stroke_style: StrokeStyle::Solid,
        roughness: 0.,
        roundness: Some(Roundness {
            kind: roundness::PROPORTIONAL_RADIUS,
            value: None,
        }),
        frame_id: (s.frame_id.is_some() && s.frame_id == end.frame_id)
            .then(|| s.frame_id.clone())
            .flatten(),
        ..Default::default()
    };
    let arrow = new_arrow_element(
        o,
        vec![[0., 0.], [ex, ey]],
        None,
        end_arrowhead.or(Some(Arrowhead::Arrow)),
        true,
        None,
    );
    let aid = arrow.id.clone();
    let mut all: Vec<Element> = scene.elements_including_deleted().to_vec();
    all.push(arrow);
    bind_binding_element(
        &aid,
        from_id,
        BindMode::Orbit,
        StartOrEnd::Start,
        &mut all,
        zoom.max(0.1),
        None,
        true,
        true,
    );
    bind_binding_element(
        &aid,
        to_id,
        BindMode::Orbit,
        StartOrEnd::End,
        &mut all,
        zoom.max(0.1),
        None,
        true,
        true,
    );
    if let Some(sb) = all.iter().find(|e| e.id == from_id).map(|e| e.bound_elements.clone()) {
        scene.mutate_element(from_id, true, |e| e.bound_elements = sb.clone());
    }
    if let Some(eb) = all.iter().find(|e| e.id == to_id).map(|e| e.bound_elements.clone()) {
        scene.mutate_element(to_id, true, |e| e.bound_elements = eb.clone());
    }
    let mut without_end: Vec<Element> = all.iter().filter(|e| e.id != to_id).cloned().collect();
    let p1 = without_end
        .iter()
        .find(|e| e.id == aid)
        .and_then(|e| e.points().and_then(|p| p.get(1).copied()))
        .unwrap_or([ex, ey]);
    move_points(
        &aid,
        &mut without_end,
        &PointsPositionUpdates::from([(1, PointUpdate::at(p1))]),
        None,
        &MovePointsOpts::default(),
        hooks,
    );
    let moved = without_end.into_iter().find(|e| e.id == aid)?;
    for e in all.iter_mut() {
        if e.id == aid {
            *e = moved.clone();
        }
    }
    let u = hooks.update_elbow_arrow_points(
        &moved,
        &all,
        &ElbowUpdate {
            points: moved.points().map(|p| p.to_vec()),
            ..Default::default()
        },
        &ElbowOptions::default(),
    );
    let mut arrow = moved;
    u.apply(&mut arrow);
    scene.insert_element(arrow.clone());
    Some(arrow)
}

#[allow(clippy::too_many_arguments)]
pub fn create_linked_child_card(
    scene: &mut Scene,
    parent_id: &str,
    doc_id: &str,
    rel_path: &str,
    title: &str,
    excerpt: &str,
    direction: LinkDirection,
    color: Option<&str>,
    zoom: f64,
    hooks: &dyn BindingHooks,
) -> Option<(Element, Element)> {
    let parent = scene.get_non_deleted_element(parent_id)?.clone();
    let inherited = color.map(str::to_owned).unwrap_or_else(|| {
        note_card_data(&parent)
            .map(|d| d.color)
            .unwrap_or_else(|| default_card_tint().bg.to_string())
    });
    let size = [
        parent.width.clamp(NOTE_CARD_MIN_WIDTH, 360.),
        DEFAULT_NOTE_CARD_HEIGHT,
    ];
    let pos = find_free_card_slot(scene, &parent, size, direction, NOTE_CARD_LINK_GAP);
    let mut child = create_note_card(doc_id, rel_path, title, excerpt, pos, size, &inherited);
    if let Some(fid) = parent.frame_id.clone()
        && let Some(frame) = scene.get_non_deleted_element(&fid).filter(|f| f.is_frame())
        && (elements_are_in_frame_bounds(&[&child], frame, scene)
            || element_overlaps_with_frame(&child, frame, scene))
    {
        mutate_element(&mut child, |e| e.frame_id = Some(fid.clone()));
    }
    let cid = child.id.clone();
    scene.insert_element(child);
    let arrow = connect_note_cards(
        scene,
        parent_id,
        &cid,
        direction,
        Some(Arrowhead::Arrow),
        zoom,
        hooks,
    )?;
    let child = scene.get_non_deleted_element(&cid)?.clone();
    Some((child, arrow))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtractedNotePayload {
    pub title: String,
    pub body_markdown: String,
    pub excerpt: String,
    pub backlink_wikilink: String,
    pub source_annotated: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtractToCardResult {
    pub payload: ExtractedNotePayload,
    pub card: Element,
    pub arrow: Option<Element>,
}

fn derive_extracted_title(selected_text: &str) -> String {
    let first = selected_text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Extracted Note");
    let stripped = first
        .trim_start_matches(['#', '-', '*', '>', ' '])
        .trim_start_matches("[ ] ")
        .trim_start_matches("[x] ")
        .trim_start_matches("[X] ")
        .trim();
    let cleaned = if stripped.is_empty() { first } else { stripped };
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= 48 {
        cleaned.to_string()
    } else {
        format!("{}…", chars[..47].iter().collect::<String>().trim_end())
    }
}

pub fn build_extracted_note_payload(
    source_text: &str,
    selected_text: &str,
    custom_title: Option<&str>,
) -> Option<ExtractedNotePayload> {
    let trimmed = selected_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let title = custom_title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| derive_extracted_title(trimmed));
    let body_markdown = trimmed.to_string();
    let excerpt = note_card_excerpt(trimmed, 220);
    let backlink_wikilink = format!("[[{title}]]");
    let source_annotated = if let Some(at) = source_text.find(selected_text) {
        let mut out = String::with_capacity(source_text.len());
        out.push_str(&source_text[..at]);
        out.push_str(&backlink_wikilink);
        out.push_str(&source_text[at + selected_text.len()..]);
        out
    } else if let Some(at) = source_text.find(trimmed) {
        let mut out = String::with_capacity(source_text.len());
        out.push_str(&source_text[..at]);
        out.push_str(&backlink_wikilink);
        out.push_str(&source_text[at + trimmed.len()..]);
        out
    } else if source_text.trim().is_empty() {
        backlink_wikilink.clone()
    } else {
        format!("{}\n\n{}", source_text.trim_end(), backlink_wikilink)
    };
    Some(ExtractedNotePayload {
        title,
        body_markdown,
        excerpt,
        backlink_wikilink,
        source_annotated,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn extract_to_note_card(
    scene: &mut Scene,
    source_card_id: Option<&str>,
    source_text: &str,
    selected_text: &str,
    new_doc_id: &str,
    new_rel_path: &str,
    target_pos: Option<[f64; 2]>,
    color: Option<&str>,
    zoom: f64,
    hooks: &dyn BindingHooks,
) -> Option<ExtractToCardResult> {
    let payload = build_extracted_note_payload(source_text, selected_text, None)?;
    let source = source_card_id.and_then(|id| scene.get_non_deleted_element(id).cloned());
    let card_color = color
        .map(str::to_owned)
        .or_else(|| source.as_ref().and_then(note_card_data).map(|d| d.color))
        .unwrap_or_else(|| default_card_tint().bg.to_string());
    let size = [DEFAULT_NOTE_CARD_WIDTH, DEFAULT_NOTE_CARD_HEIGHT];
    let pos = target_pos.unwrap_or_else(|| match &source {
        Some(src) => find_free_card_slot(scene, src, size, LinkDirection::Right, NOTE_CARD_LINK_GAP),
        None => [0., 0.],
    });
    let mut card = create_note_card(
        new_doc_id,
        new_rel_path,
        &payload.title,
        &payload.excerpt,
        pos,
        size,
        &card_color,
    );
    if let Some(src) = &source
        && let Some(fid) = src.frame_id.clone()
        && let Some(frame) = scene.get_non_deleted_element(&fid).filter(|f| f.is_frame())
        && (elements_are_in_frame_bounds(&[&card], frame, scene)
            || element_overlaps_with_frame(&card, frame, scene))
    {
        mutate_element(&mut card, |e| e.frame_id = Some(fid.clone()));
    }
    let cid = card.id.clone();
    scene.insert_element(card);
    let arrow = match &source {
        Some(src) => {
            let dir = scene
                .get_non_deleted_element(&cid)
                .map(|c| infer_direction(src, c))
                .unwrap_or(LinkDirection::Right);
            connect_note_cards(
                scene,
                &src.id,
                &cid,
                dir,
                Some(Arrowhead::Arrow),
                zoom,
                hooks,
            )
        }
        None => None,
    };
    let card = scene.get_non_deleted_element(&cid)?.clone();
    Some(ExtractToCardResult {
        payload,
        card,
        arrow,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardLayoutMode {
    Grid { columns: usize },
    Columns,
    Row,
    MindMap,
}

fn select_layout_targets(scene: &Scene, target_ids: &[String]) -> Vec<Element> {
    let mut cards: Vec<Element> = target_ids
        .iter()
        .filter_map(|id| scene.get_non_deleted_element(id))
        .filter(|e| !e.locked && is_note_card(e))
        .cloned()
        .collect();
    if !cards.is_empty() {
        return cards;
    }
    cards = target_ids
        .iter()
        .filter_map(|id| scene.get_non_deleted_element(id))
        .filter(|e| !e.locked && !e.is_linear() && !e.is_frame_like() && e.container_id().is_none())
        .cloned()
        .collect();
    cards
}

pub fn auto_layout_note_cards(
    scene: &mut Scene,
    target_ids: &[String],
    mode: CardLayoutMode,
    gap: f64,
    hooks: &dyn BindingHooks,
) -> Vec<String> {
    let gap = if gap.is_finite() && gap >= 0. {
        gap
    } else {
        NOTE_CARD_DEFAULT_GAP
    };
    let mut items = select_layout_targets(scene, target_ids);
    if items.len() < 2 {
        return vec![];
    }
    let anchor_x = items.iter().map(|e| e.x).fold(f64::INFINITY, f64::min);
    let anchor_y = items.iter().map(|e| e.y).fold(f64::INFINITY, f64::min);

    let placements: Vec<(String, [f64; 2])> = match mode {
        CardLayoutMode::Grid { columns } => {
            items.sort_by(|a, b| {
                let row_a = (a.y / 80.).round() as i64;
                let row_b = (b.y / 80.).round() as i64;
                row_a
                    .cmp(&row_b)
                    .then_with(|| a.x.total_cmp(&b.x))
                    .then_with(|| a.id.cmp(&b.id))
            });
            let cols = if columns == 0 {
                (items.len() as f64).sqrt().ceil().max(1.) as usize
            } else {
                columns.max(1)
            };
            let rows = items.len().div_ceil(cols);
            let mut col_w = vec![0f64; cols];
            let mut row_h = vec![0f64; rows];
            for (idx, e) in items.iter().enumerate() {
                let (r, c) = (idx / cols, idx % cols);
                col_w[c] = col_w[c].max(e.width);
                row_h[r] = row_h[r].max(e.height);
            }
            let mut col_x = vec![anchor_x; cols];
            for c in 1..cols {
                col_x[c] = col_x[c - 1] + col_w[c - 1] + gap;
            }
            let mut row_y = vec![anchor_y; rows];
            for r in 1..rows {
                row_y[r] = row_y[r - 1] + row_h[r - 1] + gap;
            }
            items
                .iter()
                .enumerate()
                .map(|(idx, e)| (e.id.clone(), [col_x[idx % cols], row_y[idx / cols]]))
                .collect()
        }
        CardLayoutMode::Columns => {
            items.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
            let mut columns: Vec<Vec<&Element>> = vec![];
            let threshold = items
                .iter()
                .map(|e| e.width)
                .fold(0f64, f64::max)
                .max(120.)
                * 0.6;
            for e in &items {
                let cx = e.x + e.width / 2.;
                if let Some(col) = columns.last_mut().filter(|col| {
                    let prev_cx = col[0].x + col[0].width / 2.;
                    (cx - prev_cx).abs() <= threshold
                }) {
                    col.push(e);
                } else {
                    columns.push(vec![e]);
                }
            }
            let mut out = vec![];
            let mut x = anchor_x;
            for mut col in columns {
                col.sort_by(|a, b| a.y.total_cmp(&b.y).then_with(|| a.id.cmp(&b.id)));
                let col_w = col.iter().map(|e| e.width).fold(0f64, f64::max);
                let mut y = anchor_y;
                for e in col {
                    out.push((e.id.clone(), [x, y]));
                    y += e.height + gap;
                }
                x += col_w + gap;
            }
            out
        }
        CardLayoutMode::Row => {
            items.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.id.cmp(&b.id)));
            let mut x = anchor_x;
            let mut out = vec![];
            for e in &items {
                out.push((e.id.clone(), [x, anchor_y]));
                x += e.width + gap;
            }
            out
        }
        CardLayoutMode::MindMap => {
            let id_set: FxHashSet<&str> = items.iter().map(|e| e.id.as_str()).collect();
            let by_id: FxHashMap<&str, &Element> =
                items.iter().map(|e| (e.id.as_str(), e)).collect();
            let mut outgoing: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
            let mut in_deg: FxHashMap<&str, usize> =
                items.iter().map(|e| (e.id.as_str(), 0)).collect();
            for e in scene.non_deleted_elements() {
                if !e.is_arrow() {
                    continue;
                }
                let (Some(s), Some(t)) = (
                    binding_of(e, StartOrEnd::Start),
                    binding_of(e, StartOrEnd::End),
                ) else {
                    continue;
                };
                if let (Some(&sid), Some(&tid)) = (
                    id_set.get(s.element_id.as_str()),
                    id_set.get(t.element_id.as_str()),
                ) && sid != tid
                {
                    outgoing.entry(sid).or_default().push(tid);
                    *in_deg.entry(tid).or_insert(0) += 1;
                }
            }
            let mut roots: Vec<&Element> = items
                .iter()
                .filter(|e| in_deg.get(e.id.as_str()).copied().unwrap_or(0) == 0)
                .collect();
            if roots.is_empty() {
                let mut sorted: Vec<&Element> = items.iter().collect();
                sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
                roots.push(sorted[0]);
            } else {
                roots.sort_by(|a, b| a.y.total_cmp(&b.y).then_with(|| a.x.total_cmp(&b.x)));
            }
            let mut depth: FxHashMap<&str, usize> = FxHashMap::default();
            let mut order: Vec<Vec<&str>> = vec![];
            let mut queue: VecDeque<(&str, usize)> = VecDeque::new();
            for r in &roots {
                if depth.insert(r.id.as_str(), 0).is_none() {
                    queue.push_back((r.id.as_str(), 0));
                }
            }
            while let Some((u, d)) = queue.pop_front() {
                if order.len() <= d {
                    order.resize(d + 1, vec![]);
                }
                order[d].push(u);
                let mut kids = outgoing.get(u).cloned().unwrap_or_default();
                kids.sort_by(|a, b| {
                    by_id[a]
                        .y
                        .total_cmp(&by_id[b].y)
                        .then_with(|| a.cmp(b))
                });
                for v in kids {
                    if depth.insert(v, d + 1).is_none() {
                        queue.push_back((v, d + 1));
                    }
                }
            }
            let mut remaining: Vec<&Element> = items
                .iter()
                .filter(|e| !depth.contains_key(e.id.as_str()))
                .collect();
            remaining.sort_by(|a, b| a.y.total_cmp(&b.y).then_with(|| a.x.total_cmp(&b.x)));
            if !remaining.is_empty() {
                if order.is_empty() {
                    order.push(vec![]);
                }
                for e in remaining {
                    order[0].push(e.id.as_str());
                }
            }
            let col_gap = gap.max(NOTE_CARD_LINK_GAP);
            let col_heights: Vec<f64> = order
                .iter()
                .map(|col| {
                    col.iter().map(|id| by_id[id].height).sum::<f64>()
                        + gap * col.len().saturating_sub(1) as f64
                })
                .collect();
            let max_h = col_heights.iter().copied().fold(0f64, f64::max);
            let mut x = anchor_x;
            let mut out = vec![];
            for (ci, col) in order.iter().enumerate() {
                let col_w = col.iter().map(|id| by_id[id].width).fold(0f64, f64::max);
                let mut y = anchor_y + (max_h - col_heights[ci]) / 2.;
                for id in col {
                    let e = by_id[id];
                    out.push((e.id.clone(), [x, y]));
                    y += e.height + gap;
                }
                x += col_w + col_gap;
            }
            out
        }
    };

    let moved_set: FxHashSet<String> = placements.iter().map(|(id, _)| id.clone()).collect();
    let mut moved = vec![];
    for (id, [nx, ny]) in &placements {
        let changed = scene.mutate_element(id, true, |e| {
            if (e.x - nx).abs() > PRECISION || (e.y - ny).abs() > PRECISION {
                e.x = *nx;
                e.y = *ny;
            }
        });
        if changed {
            moved.push(id.clone());
        }
    }
    for (id, _) in &placements {
        update_bound_elements(
            id,
            scene,
            &UpdateBoundOpts {
                simultaneously_updated: Some(&moved_set),
                changed_elements: &[],
            },
            hooks,
        );
    }
    moved
}

fn close_path(mut cmds: Vec<PathCmd>) -> Vec<PathCmd> {
    cmds.push(PathCmd::Close);
    cmds
}

fn translate_path(cmds: Vec<PathCmd>, dx: f64, dy: f64) -> Vec<PathCmd> {
    cmds.into_iter()
        .map(|c| match c {
            PathCmd::MoveTo(p) => PathCmd::MoveTo([p[0] + dx, p[1] + dy]),
            PathCmd::LineTo(p) => PathCmd::LineTo([p[0] + dx, p[1] + dy]),
            PathCmd::QuadTo(a, b) => {
                PathCmd::QuadTo([a[0] + dx, a[1] + dy], [b[0] + dx, b[1] + dy])
            }
            PathCmd::CubicTo(a, b, c2) => PathCmd::CubicTo(
                [a[0] + dx, a[1] + dy],
                [b[0] + dx, b[1] + dy],
                [c2[0] + dx, c2[1] + dy],
            ),
            PathCmd::Close => PathCmd::Close,
        })
        .collect()
}

fn top_strip_path(w: f64, strip_h: f64, r: f64) -> Vec<PathCmd> {
    use PathCmd::*;
    let r = r.min(w / 2.).min(strip_h);
    vec![
        MoveTo([r, 0.]),
        LineTo([w - r, 0.]),
        QuadTo([w, 0.], [w, r]),
        LineTo([w, strip_h]),
        LineTo([0., strip_h]),
        LineTo([0., r]),
        QuadTo([0., 0.], [r, 0.]),
        Close,
    ]
}

fn truncate_single_line(m: &dyn Measure, text: &str, font: Font, max_width: f64) -> String {
    if max_width <= 4. || text.is_empty() {
        return String::new();
    }
    if get_line_width(m, text, font) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    for n in (0..chars.len()).rev() {
        let cand = format!("{}…", chars[..n].iter().collect::<String>().trim_end());
        if get_line_width(m, &cand, font) <= max_width {
            return cand;
        }
    }
    String::new()
}

fn doc_glyph_items(x: f64, y: f64, paint: Paint) -> Vec<DisplayItem> {
    use PathCmd::*;
    let stroke = Some(Stroke {
        paint,
        width: 1.35,
        dash: None,
        cap: LineCap::Round,
        join: LineJoin::Round,
    });
    let page = vec![
        MoveTo([x + 2., y + 1.]),
        LineTo([x + 9., y + 1.]),
        LineTo([x + 13., y + 5.]),
        LineTo([x + 13., y + 15.]),
        LineTo([x + 2., y + 15.]),
        Close,
    ];
    let fold = vec![
        MoveTo([x + 9., y + 1.]),
        LineTo([x + 9., y + 5.]),
        LineTo([x + 13., y + 5.]),
    ];
    let l1 = vec![MoveTo([x + 4.5, y + 8.5]), LineTo([x + 10.5, y + 8.5])];
    let l2 = vec![MoveTo([x + 4.5, y + 11.5]), LineTo([x + 8.5, y + 11.5])];
    vec![
        DisplayItem::Path { cmds: page, fill: None, stroke: stroke.clone() },
        DisplayItem::Path { cmds: fold, fill: None, stroke: stroke.clone() },
        DisplayItem::Path { cmds: l1, fill: None, stroke: stroke.clone() },
        DisplayItem::Path { cmds: l2, fill: None, stroke },
    ]
}

fn collapse_glyph_item(e: &Element, collapsed: bool) -> DisplayItem {
    use PathCmd::*;
    let r = collapse_button_rect(e);
    let (cx, cy) = (r[0] + r[2] / 2., r[1] + r[3] / 2.);
    let cmds = if collapsed {
        vec![
            MoveTo([cx - 3.5, cy - 2.]),
            LineTo([cx, cy + 2.]),
            LineTo([cx + 3.5, cy - 2.]),
        ]
    } else {
        vec![
            MoveTo([cx - 3.5, cy + 2.]),
            LineTo([cx, cy - 2.]),
            LineTo([cx + 3.5, cy + 2.]),
        ]
    };
    DisplayItem::Path {
        cmds,
        fill: None,
        stroke: Some(Stroke {
            paint: Paint::Neutral(Neutral::Muted),
            width: 1.5,
            dash: None,
            cap: LineCap::Round,
            join: LineJoin::Round,
        }),
    }
}

fn open_tab_glyph_items(e: &Element) -> Vec<DisplayItem> {
    use PathCmd::*;
    let r = open_tab_button_rect(e);
    let (cx, cy) = (r[0] + r[2] / 2., r[1] + r[3] / 2.);
    let stroke = Some(Stroke {
        paint: Paint::Neutral(Neutral::Muted),
        width: 1.35,
        dash: None,
        cap: LineCap::Round,
        join: LineJoin::Round,
    });
    let box_cmds = vec![
        MoveTo([cx + 0.5, cy - 4.]),
        LineTo([cx - 4., cy - 4.]),
        LineTo([cx - 4., cy + 4.]),
        LineTo([cx + 4., cy + 4.]),
        LineTo([cx + 4., cy - 0.5]),
    ];
    let arrow = vec![
        MoveTo([cx + 0.5, cy - 4.]),
        LineTo([cx + 4., cy - 4.]),
        LineTo([cx + 4., cy - 0.5]),
    ];
    let diag = vec![MoveTo([cx - 0.5, cy + 0.5]), LineTo([cx + 4., cy - 4.])];
    vec![
        DisplayItem::Path { cmds: box_cmds, fill: None, stroke: stroke.clone() },
        DisplayItem::Path { cmds: arrow, fill: None, stroke: stroke.clone() },
        DisplayItem::Path { cmds: diag, fill: None, stroke },
    ]
}

pub fn note_card_display_items(e: &Element, m: &dyn Measure) -> Vec<DisplayItem> {
    let Some(data) = note_card_data(e) else {
        return vec![];
    };
    let (w, h) = (e.width.abs(), e.height.abs());
    if w < 10. || h < 10. {
        return vec![];
    }
    let radius = NOTE_CARD_CORNER_RADIUS.min(w / 2.).min(h / 2.);
    let (bg_hex, accent_hex, border_hex) = resolve_card_colors(
        if !data.color.is_empty() {
            &data.color
        } else {
            &e.background_color
        },
    );
    let bg_color = parse_color(&e.background_color)
        .filter(|c| !c.is_transparent())
        .unwrap_or_else(|| color_or_black(&bg_hex));
    let border_color = parse_color(&e.stroke_color)
        .filter(|c| !c.is_transparent())
        .unwrap_or_else(|| color_or_black(&border_hex));
    let accent_color = color_or_black(&accent_hex);

    let mut items: Vec<DisplayItem> = vec![];

    let shadow_path = translate_path(close_path(rounded_rect_path(w, h, radius)), 0., 2.5);
    items.push(DisplayItem::Path {
        cmds: shadow_path,
        fill: Some(Fill {
            paint: Paint::Shadow(0.08),
            rule: FillRule::NonZero,
        }),
        stroke: None,
    });

    let body = close_path(rounded_rect_path(w, h, radius));
    items.push(DisplayItem::Path {
        cmds: body.clone(),
        fill: Some(Fill {
            paint: Paint::Color(bg_color),
            rule: FillRule::NonZero,
        }),
        stroke: None,
    });

    if h >= 18. {
        let strip = top_strip_path(w, NOTE_CARD_ACCENT_HEIGHT.min(h / 3.), radius);
        items.push(DisplayItem::Path {
            cmds: strip,
            fill: Some(Fill {
                paint: Paint::Color(accent_color),
                rule: FillRule::NonZero,
            }),
            stroke: None,
        });
    }

    items.push(DisplayItem::Path {
        cmds: body,
        fill: None,
        stroke: Some(Stroke {
            paint: Paint::Color(border_color),
            width: e.stroke_width.clamp(1., 2.5),
            dash: None,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
        }),
    });

    let header_h = NOTE_CARD_HEADER_HEIGHT.min(h);
    let ff = font_family::HELVETICA;
    let show_controls = w >= 120. && h >= 34.;

    if w >= 60. && h >= 28. {
        items.extend(doc_glyph_items(12., 12., Paint::Color(accent_color)));
    }
    if show_controls {
        items.push(collapse_glyph_item(e, data.collapsed));
        items.extend(open_tab_glyph_items(e));
    }

    let title_x = if w >= 60. { 32. } else { 10. };
    let right_pad = if show_controls { 58. } else { 10. };
    let title_avail = (w - title_x - right_pad).max(0.);
    if title_avail > 12. && h >= 24. {
        let title_font_size = 14.;
        let display_title = if data.title.trim().is_empty() {
            "Untitled Note"
        } else {
            data.title.trim()
        };
        let fitted = truncate_single_line(
            m,
            display_title,
            Font::new(title_font_size, ff),
            title_avail,
        );
        if !fitted.is_empty() {
            let mut run = text_run(
                &fitted,
                title_avail,
                ff,
                title_font_size,
                1.25,
                TextAlign::Left,
                Paint::Neutral(Neutral::Text),
            );
            let title_y = 12.;
            for l in &mut run.lines {
                l.x += title_x;
                l.top += title_y;
                l.baseline += title_y;
            }
            items.push(DisplayItem::Text(run));
        }
    }

    if !data.collapsed && h > header_h + 18. {
        let divider = vec![
            PathCmd::MoveTo([10., header_h]),
            PathCmd::LineTo([w - 10., header_h]),
        ];
        items.push(DisplayItem::Path {
            cmds: divider,
            fill: None,
            stroke: Some(Stroke {
                paint: Paint::Color(Rgba {
                    a: 120,
                    ..border_color
                }),
                width: 1.,
                dash: None,
                cap: LineCap::Butt,
                join: LineJoin::Miter,
            }),
        });

        let body_pad_x = 14.;
        let body_y = header_h + 10.;
        let body_w = (w - body_pad_x * 2.).max(0.);
        let body_h = (h - body_y - 12.).max(0.);
        let body_size = 12.5;
        let line_height = 1.4;
        let line_px = get_line_height_in_px(body_size, line_height);
        let max_lines = (body_h / line_px).floor() as usize;
        if body_w > 24. && max_lines >= 1 {
            let raw = data.excerpt.trim();
            if !raw.is_empty() {
                let font = Font::new(body_size, ff);
                let wrapped = wrap_text(m, raw, font, body_w);
                let all_lines: Vec<&str> = wrapped.split('\n').collect();
                let mut shown: Vec<String> = all_lines
                    .iter()
                    .take(max_lines)
                    .map(|l| (*l).to_string())
                    .collect();
                if all_lines.len() > max_lines
                    && let Some(last) = shown.last_mut()
                {
                    let combined = format!("{last} {}", all_lines[max_lines]);
                    let mut cut = truncate_single_line(m, &combined, font, body_w);
                    if !cut.ends_with('…') {
                        cut.push('…');
                    }
                    *last = cut;
                }
                let text = shown.join("\n");
                let mut run = text_run(
                    &text,
                    body_w,
                    ff,
                    body_size,
                    line_height,
                    TextAlign::Left,
                    Paint::Neutral(Neutral::Muted),
                );
                for l in &mut run.lines {
                    l.x += body_pad_x;
                    l.top += body_y;
                    l.baseline += body_y;
                }
                items.push(DisplayItem::Text(run));
            }
        }
    }

    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::actions::{action_group, action_wrap_selection_in_frame};
    use super::super::app_state::AppState;
    use super::super::binding::NoBindingHooks;
    use super::super::display::{RenderOpts, element_display};
    use super::super::json::serialize_as_json;
    use super::super::restore::{RestoreOpts, restore_elements};
    use super::super::text_measure::TestMeasure;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn note_card_excalidraw_json_round_trip() {
        let card = create_note_card(
            "doc-42",
            "notes/architecture.md",
            "Whiteboard Design",
            "Spatial thinking meets linked evergreen notes.",
            [120., 80.],
            [300., 200.],
            "sky",
        );
        assert_eq!(card.ty(), ElementType::Rectangle);
        assert!(is_note_card(&card));
        assert!(card.is_bindable(false));
        assert!(!card.is_text_bindable_container(false));

        let data = note_card_data(&card).expect("note card data");
        assert_eq!(data.doc_id, "doc-42");
        assert_eq!(data.rel_path, "notes/architecture.md");
        assert_eq!(data.title, "Whiteboard Design");
        assert_eq!(data.excerpt, "Spatial thinking meets linked evergreen notes.");
        assert_eq!(data.color, "#e7f5ff");
        assert!(!data.collapsed);

        let json = serialize_as_json(
            std::slice::from_ref(&card),
            &Default::default(),
            &BTreeMap::new(),
            "oh-my-notes",
        );
        let parsed: Value = serde_json::from_str(&json).expect("valid excalidraw json");
        assert_eq!(parsed["type"], "excalidraw");
        assert_eq!(parsed["elements"][0]["type"], "rectangle");
        assert_eq!(
            parsed["elements"][0]["customData"]["omnNoteCard"]["docId"],
            "doc-42"
        );
        assert_eq!(
            parsed["elements"][0]["customData"]["omnNoteCard"]["relPath"],
            "notes/architecture.md"
        );

        let restored = restore_elements(parsed.get("elements"), None, &RestoreOpts::load());
        assert_eq!(restored.len(), 1);
        let r = &restored[0];
        assert!(is_note_card(r));
        assert_eq!(note_card_data(r), Some(data));
        assert_eq!(r.background_color, "#e7f5ff");
    }

    #[test]
    fn note_cards_participate_in_frames_and_groups() {
        let c1 = create_note_card("d1", "a.md", "Card 1", "Body 1", [20., 20.], [240., 160.], "amber");
        let c2 = create_note_card("d2", "b.md", "Card 2", "Body 2", [300., 20.], [240., 160.], "sage");
        let ids = BTreeSet::from([c1.id.clone(), c2.id.clone()]);
        let app = AppState { selected_element_ids: ids, ..Default::default() };
        let grouped = action_group(&[c1.clone(), c2.clone()], &app);
        let gels = grouped.elements.expect("grouped elements");
        assert_eq!(gels.len(), 2);
        assert!(!gels[0].group_ids.is_empty());
        assert_eq!(gels[0].group_ids, gels[1].group_ids);
        assert!(is_note_card(&gels[0]) && is_note_card(&gels[1]));

        let framed = action_wrap_selection_in_frame(&[c1, c2], &app);
        let fels = framed.elements.expect("framed elements");
        let frame_id = fels.iter().find(|e| e.is_frame()).map(|f| f.id.clone()).expect("frame");
        let cards: Vec<&Element> = fels.iter().filter(|e| is_note_card(e)).collect();
        assert_eq!(cards.len(), 2);
        assert!(cards.iter().all(|c| c.frame_id.as_deref() == Some(frame_id.as_str())));
    }

    #[test]
    fn preview_refresh_color_and_collapse_preserve_expanded_height() {
        let mut card = create_note_card(
            "d1",
            "a.md",
            "Old Title",
            "Old body",
            [0., 0.],
            [280., 210.],
            "paper",
        );
        let v0 = card.version;
        assert!(!update_note_card_preview(&mut card, "Old Title", "Old body"));
        assert_eq!(card.version, v0);

        assert!(update_note_card_preview(&mut card, "New Title", "Fresh excerpt"));
        assert!(card.version > v0);
        let d = note_card_data(&card).unwrap();
        assert_eq!(d.title, "New Title");
        assert_eq!(d.excerpt, "Fresh excerpt");

        assert!(set_note_card_color(&mut card, "lavender"));
        assert_eq!(card.background_color, "#f3f0ff");
        assert_eq!(note_card_data(&card).unwrap().color, "#f3f0ff");

        assert!(toggle_note_card_collapsed(&mut card));
        assert!(note_card_data(&card).unwrap().collapsed);
        assert!((card.height - NOTE_CARD_COLLAPSED_HEIGHT).abs() < 1e-6);

        assert!(toggle_note_card_collapsed(&mut card));
        assert!(!note_card_data(&card).unwrap().collapsed);
        assert!((card.height - 210.).abs() < 1e-6);
    }

    #[test]
    fn arrow_binding_connects_note_cards_and_follows_movement() {
        let a = create_note_card("d1", "a.md", "Card A", "First", [0., 0.], [260., 180.], "amber");
        let b = create_note_card("d2", "b.md", "Card B", "Second", [420., 20.], [260., 180.], "sage");
        let (aid, bid) = (a.id.clone(), b.id.clone());
        let mut scene = Scene::new(vec![a, b]);
        let hooks = NoBindingHooks;

        let arrow = connect_note_cards(
            &mut scene,
            &aid,
            &bid,
            LinkDirection::Right,
            Some(Arrowhead::Arrow),
            1.,
            &hooks,
        )
        .expect("bound arrow");
        assert!(arrow.is_arrow());
        let lin = arrow.linear().unwrap();
        assert_eq!(lin.start_binding.as_ref().map(|x| x.element_id.as_str()), Some(aid.as_str()));
        assert_eq!(lin.end_binding.as_ref().map(|x| x.element_id.as_str()), Some(bid.as_str()));

        let before_x = arrow.x;
        scene.mutate_element(&bid, true, |e| {
            e.x += 120.;
            e.y += 60.;
        });
        update_bound_elements(&bid, &mut scene, &UpdateBoundOpts::default(), &hooks);
        let moved_arrow = scene.get_non_deleted_element(&arrow.id).unwrap();
        assert!(moved_arrow.is_arrow_bound());
        let pts = moved_arrow.points().unwrap();
        let end_global = [
            moved_arrow.x + pts.last().unwrap()[0],
            moved_arrow.y + pts.last().unwrap()[1],
        ];
        assert!(end_global[0] > before_x + 200.);
    }

    #[test]
    fn extract_to_note_card_builds_backlink_and_connected_card() {
        let src = create_note_card(
            "src-1",
            "inbox.md",
            "Research Notes",
            "Intro\n\nKey insight about spatial memory.\n\nOutro",
            [100., 100.],
            [280., 188.],
            "sky",
        );
        let src_id = src.id.clone();
        let mut scene = Scene::new(vec![src]);
        let hooks = NoBindingHooks;

        let source_text = "Intro\n\n# Spatial Memory\nOrganizing ideas spatially improves recall.\n\nOutro";
        let selection = "# Spatial Memory\nOrganizing ideas spatially improves recall.";

        let res = extract_to_note_card(
            &mut scene,
            Some(&src_id),
            source_text,
            selection,
            "new-9",
            "spatial-memory.md",
            None,
            None,
            1.,
            &hooks,
        )
        .expect("extract result");

        assert_eq!(res.payload.title, "Spatial Memory");
        assert_eq!(res.payload.backlink_wikilink, "[[Spatial Memory]]");
        assert!(res.payload.source_annotated.contains("[[Spatial Memory]]"));
        assert!(!res.payload.source_annotated.contains("Organizing ideas spatially"));
        assert!(is_note_card(&res.card));
        assert_eq!(note_card_data(&res.card).unwrap().doc_id, "new-9");
        assert_eq!(note_card_data(&res.card).unwrap().color, "#e7f5ff");
        assert!(res.card.x >= 100. + 280. + NOTE_CARD_LINK_GAP - 1.);

        let arrow = res.arrow.expect("connected arrow");
        let lin = arrow.linear().unwrap();
        assert_eq!(lin.start_binding.as_ref().map(|b| b.element_id.as_str()), Some(src_id.as_str()));
        assert_eq!(lin.end_binding.as_ref().map(|b| b.element_id.as_str()), Some(res.card.id.as_str()));
    }

    #[test]
    fn linked_child_cards_avoid_collisions() {
        let root = create_note_card("r", "r.md", "Root", "Body", [0., 0.], [260., 180.], "rose");
        let root_id = root.id.clone();
        let mut scene = Scene::new(vec![root]);
        let hooks = NoBindingHooks;

        let (c1, _a1) = create_linked_child_card(
            &mut scene,
            &root_id,
            "c1",
            "c1.md",
            "Child 1",
            "",
            LinkDirection::Right,
            None,
            1.,
            &hooks,
        )
        .unwrap();
        let (c2, _a2) = create_linked_child_card(
            &mut scene,
            &root_id,
            "c2",
            "c2.md",
            "Child 2",
            "",
            LinkDirection::Right,
            None,
            1.,
            &hooks,
        )
        .unwrap();

        let b1 = [c1.x, c1.y, c1.x + c1.width, c1.y + c1.height];
        let b2 = [c2.x, c2.y, c2.x + c2.width, c2.y + c2.height];
        assert!(!rects_overlap(b1, b2, 0.));
    }

    #[test]
    fn auto_layout_grid_columns_and_mindmap_arrange_cards_without_overlap() {
        let c1 = create_note_card("1", "1.md", "One", "", [40., 60.], [240., 160.], "paper");
        let c2 = create_note_card("2", "2.md", "Two", "", [55., 75.], [240., 160.], "amber");
        let c3 = create_note_card("3", "3.md", "Three", "", [70., 90.], [240., 160.], "sage");
        let c4 = create_note_card("4", "4.md", "Four", "", [85., 105.], [240., 160.], "sky");
        let ids = vec![c1.id.clone(), c2.id.clone(), c3.id.clone(), c4.id.clone()];
        let mut scene = Scene::new(vec![c1, c2, c3, c4]);
        let hooks = NoBindingHooks;

        let moved = auto_layout_note_cards(&mut scene, &ids, CardLayoutMode::Grid { columns: 2 }, 24., &hooks);
        assert!(!moved.is_empty());
        let boxes: Vec<Bounds> = ids
            .iter()
            .map(|id| {
                let e = scene.get_non_deleted_element(id).unwrap();
                [e.x, e.y, e.x + e.width, e.y + e.height]
            })
            .collect();
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                assert!(!rects_overlap(boxes[i], boxes[j], 0.), "grid cards overlap");
            }
        }

        connect_note_cards(&mut scene, &ids[0], &ids[1], LinkDirection::Right, None, 1., &hooks);
        connect_note_cards(&mut scene, &ids[0], &ids[2], LinkDirection::Right, None, 1., &hooks);
        connect_note_cards(&mut scene, &ids[1], &ids[3], LinkDirection::Right, None, 1., &hooks);
        auto_layout_note_cards(&mut scene, &ids, CardLayoutMode::MindMap, 24., &hooks);

        let e0 = scene.get_non_deleted_element(&ids[0]).unwrap();
        let e1 = scene.get_non_deleted_element(&ids[1]).unwrap();
        let e2 = scene.get_non_deleted_element(&ids[2]).unwrap();
        let e3 = scene.get_non_deleted_element(&ids[3]).unwrap();
        assert!(e1.x > e0.x + e0.width);
        assert!((e1.x - e2.x).abs() < 1e-6);
        assert!(e3.x > e1.x + e1.width);
    }

    #[test]
    fn card_controls_ports_and_display_items_work() {
        let card = create_note_card(
            "d1",
            "a.md",
            "Display Card",
            "Line one\nLine two with more content to wrap across multiple lines cleanly.",
            [50., 60.],
            [280., 188.],
            "sage",
        );
        let cr = collapse_button_rect(&card);
        assert_eq!(
            card_control_at(&card, [card.x + cr[0] + 5., card.y + cr[1] + 5.]),
            Some(CardControl::Collapse)
        );
        let or = open_tab_button_rect(&card);
        assert_eq!(
            card_control_at(&card, [card.x + or[0] + 5., card.y + or[1] + 5.]),
            Some(CardControl::OpenTab)
        );
        for port in CardPort::ALL {
            let c = card_port_center(&card, port, 1.0);
            assert_eq!(card_port_at(&card, c, 1.0), Some(port));
        }

        let scene = Scene::new(vec![card.clone()]);
        let display = element_display(&card, &scene, &TestMeasure, &RenderOpts::default())
            .expect("display");
        let text_count = display
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Text(_)))
            .count();
        assert_eq!(text_count, 2);

        let svg = super::super::export_svg::export_to_svg(
            &[card],
            &BTreeMap::new(),
            &TestMeasure,
            &Default::default(),
        );
        assert!(svg.contains("Display Card"));
        assert!(svg.contains("Line one"));
    }

    #[test]
    fn auto_layout_columns_and_row_preserve_non_overlap() {
        let c1 = create_note_card("1", "1.md", "A", "", [10., 200.], [220., 140.], "paper");
        let c2 = create_note_card("2", "2.md", "B", "", [25., 20.], [220., 140.], "amber");
        let c3 = create_note_card("3", "3.md", "C", "", [360., 90.], [220., 140.], "sky");
        let ids = vec![c1.id.clone(), c2.id.clone(), c3.id.clone()];
        let mut scene = Scene::new(vec![c1, c2, c3]);
        let hooks = NoBindingHooks;

        auto_layout_note_cards(&mut scene, &ids, CardLayoutMode::Columns, 20., &hooks);
        let a = scene.get_non_deleted_element(&ids[0]).unwrap();
        let b = scene.get_non_deleted_element(&ids[1]).unwrap();
        let c = scene.get_non_deleted_element(&ids[2]).unwrap();
        assert!((a.x - b.x).abs() < 1e-6);
        assert!(a.y > b.y + b.height);
        assert!(c.x > a.x + a.width);

        auto_layout_note_cards(&mut scene, &ids, CardLayoutMode::Row, 20., &hooks);
        let a = scene.get_non_deleted_element(&ids[0]).unwrap();
        let b = scene.get_non_deleted_element(&ids[1]).unwrap();
        let c = scene.get_non_deleted_element(&ids[2]).unwrap();
        assert!((a.y - b.y).abs() < 1e-6 && (b.y - c.y).abs() < 1e-6);
    }
}
