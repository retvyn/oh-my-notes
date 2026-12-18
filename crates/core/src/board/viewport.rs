use super::consts::{MAX_ZOOM, MIN_ZOOM, ZOOM_STEP};
use super::math::{RoundFn, clamp, round, round_to_step};

pub type Bounds = [f64; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport { pub scroll_x: f64, pub scroll_y: f64, pub zoom: f64 }

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Canvas { pub offset_left: f64, pub offset_top: f64, pub width: f64, pub height: f64 }

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Offsets { pub top: f64, pub right: f64, pub bottom: f64, pub left: f64 }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollConstraints {
    pub x: f64, pub y: f64, pub width: f64, pub height: f64,
    pub lock_scroll: bool,
    pub lock_zoom: bool,
    pub zoom: f64,
    pub offsets: Option<Offsets>,
    pub overscroll: f64,
}


pub fn get_normalized_zoom(zoom: f64) -> f64 { clamp(round(zoom, 6, RoundFn::Round), MIN_ZOOM, MAX_ZOOM) }

pub fn viewport_coords_to_scene_coords(client: [f64; 2], v: Viewport, c: Canvas) -> [f64; 2] {
    [(client[0] - c.offset_left) / v.zoom - v.scroll_x, (client[1] - c.offset_top) / v.zoom - v.scroll_y]
}

pub fn scene_coords_to_viewport_coords(scene: [f64; 2], v: Viewport, c: Canvas) -> [f64; 2] {
    [(scene[0] + v.scroll_x) * v.zoom + c.offset_left, (scene[1] + v.scroll_y) * v.zoom + c.offset_top]
}

fn constrain_scroll_axis(scroll: f64, box_start: f64, box_size: f64, visible: f64, offset_start: f64, offset_end: f64, overscroll: f64) -> f64 {
    let max = -box_start + offset_start;
    let min = visible - (box_start + box_size) - offset_end;
    if min > max {
        let center = (min + max) / 2.;
        return clamp(scroll, center - overscroll, center + overscroll);
    }
    clamp(scroll, min - overscroll, max + overscroll)
}

pub fn constrain_scroll_state(v: Viewport, c: Canvas, constraints: Option<&ScrollConstraints>, overscroll: f64) -> Viewport {
    let Some(sc) = constraints else { return v };
    let min_zoom = if sc.lock_zoom { sc.zoom } else { MIN_ZOOM };
    let zoom = get_normalized_zoom(clamp(v.zoom, min_zoom, MAX_ZOOM));
    if !sc.lock_scroll { return Viewport { zoom, ..v }; }
    let give = overscroll.max(0.) / zoom;
    let o = sc.offsets.unwrap_or_default();
    Viewport {
        scroll_x: constrain_scroll_axis(v.scroll_x, sc.x, sc.width, c.width / zoom, o.left / zoom, o.right / zoom, give),
        scroll_y: constrain_scroll_axis(v.scroll_y, sc.y, sc.height, c.height / zoom, o.top / zoom, o.bottom / zoom, give),
        zoom,
    }
}

pub fn get_viewport_for_zoom(viewport_x: f64, viewport_y: f64, next_zoom: f64, v: Viewport, c: Canvas) -> Viewport {
    let (ax, ay) = (viewport_x - c.offset_left, viewport_y - c.offset_top);
    let z = v.zoom;
    let base_x = v.scroll_x + (ax - ax / z);
    let base_y = v.scroll_y + (ay - ay / z);
    Viewport { scroll_x: base_x - (ax - ax / next_zoom), scroll_y: base_y - (ay - ay / next_zoom), zoom: next_zoom }
}

pub fn get_viewport_for_zoom_with_scroll_constraints(viewport_x: f64, viewport_y: f64, next_zoom: f64, v: Viewport, c: Canvas,
    constraints: Option<&ScrollConstraints>) -> Viewport {
    let resting = constrain_scroll_state(v, c, constraints, 0.);
    let over_x = (v.scroll_x - resting.scroll_x) * v.zoom;
    let over_y = (v.scroll_y - resting.scroll_y) * v.zoom;
    let zoomed = constrain_scroll_state(get_viewport_for_zoom(viewport_x, viewport_y, next_zoom, v, c), c, constraints, 0.);
    let Some(sc) = constraints.filter(|sc| sc.lock_scroll && (over_x != 0. || over_y != 0.)) else { return zoomed };
    let z = zoomed.zoom;
    constrain_scroll_state(Viewport { scroll_x: zoomed.scroll_x + over_x / z, scroll_y: zoomed.scroll_y + over_y / z, zoom: z }, c, constraints, sc.overscroll)
}

pub fn zoom_by_pinch(x: f64, y: f64, magnification: f64, v: Viewport, c: Canvas) -> Viewport {
    if !magnification.is_finite() { return v; }
    get_viewport_for_zoom(x, y, get_normalized_zoom(v.zoom * (1. + magnification).max(0.01)), v, c)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    pub dx: f64,
    pub dy: f64,
    pub shift: bool,
    pub zoom_modifier: bool,
    pub wheel_button: bool,
    pub panning: bool,
    pub mouse: bool,
}

pub fn wheel_viewport(w: Wheel, at: [f64; 2], v: Viewport, c: Canvas) -> Option<Viewport> {
    if w.panning && !w.wheel_button { return None; }
    if w.dx == 0. && w.dy == 0. { return None; }
    let zoom = w.dy != 0. && (w.wheel_button || (!w.shift && (w.zoom_modifier || w.mouse)));
    if zoom { return zoom_by_wheel(w.dy, at, v, c); }
    if w.shift {
        let d = if w.dy != 0. { w.dy } else { w.dx };
        return Some(if w.zoom_modifier { Viewport { scroll_y: v.scroll_y - d / v.zoom, ..v } } else { Viewport { scroll_x: v.scroll_x - d / v.zoom, ..v } });
    }
    Some(Viewport { scroll_x: v.scroll_x - w.dx / v.zoom, scroll_y: v.scroll_y - w.dy / v.zoom, ..v })
}

pub fn zoom_by_wheel(dy: f64, at: [f64; 2], v: Viewport, c: Canvas) -> Option<Viewport> {
    let sign = dy.signum();
    let max_step = ZOOM_STEP * 100.;
    let delta = if dy.abs() > max_step { max_step * sign } else { dy };
    let mut z = v.zoom - delta / 100.;
    z += v.zoom.max(1.).log10() * -sign * (dy.abs() / 20.).min(1.);
    let next = get_normalized_zoom(z.max(MIN_ZOOM));
    if next == v.zoom { return None; }
    Some(get_viewport_for_zoom(at[0], at[1], next, v, c))
}

pub fn page_scroll(v: Viewport, c: Canvas, down: bool, shift: bool) -> Viewport {
    let mut offset = if shift { c.width } else { c.height } / v.zoom;
    if down { offset = -offset; }
    if shift { Viewport { scroll_x: v.scroll_x + offset, ..v } } else { Viewport { scroll_y: v.scroll_y + offset, ..v } }
}

pub fn zoom_anchor(c: Canvas) -> [f64; 2] { [c.width / 2. + c.offset_left, c.height / 2. + c.offset_top] }

pub fn zoom_in(v: Viewport, c: Canvas, anchor: Option<[f64; 2]>, constraints: Option<&ScrollConstraints>) -> Viewport {
    let [x, y] = anchor.unwrap_or_else(|| zoom_anchor(c));
    get_viewport_for_zoom_with_scroll_constraints(x, y, get_normalized_zoom(v.zoom + ZOOM_STEP), v, c, constraints)
}

pub fn zoom_out(v: Viewport, c: Canvas, anchor: Option<[f64; 2]>, constraints: Option<&ScrollConstraints>) -> Viewport {
    let [x, y] = anchor.unwrap_or_else(|| zoom_anchor(c));
    get_viewport_for_zoom_with_scroll_constraints(x, y, get_normalized_zoom(v.zoom - ZOOM_STEP), v, c, constraints)
}

pub fn reset_zoom(v: Viewport, c: Canvas, anchor: Option<[f64; 2]>, constraints: Option<&ScrollConstraints>) -> Viewport {
    let [x, y] = anchor.unwrap_or_else(|| zoom_anchor(c));
    let next = constraints.filter(|sc| sc.lock_zoom).map_or(1., |sc| sc.zoom);
    get_viewport_for_zoom_with_scroll_constraints(x, y, get_normalized_zoom(next), v, c, constraints)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    ScaleDown,
    Contain,
    None,
}

fn zoom_value_to_fit_bounds(b: Bounds, width: f64, height: f64) -> f64 {
    let for_width = width / (b[2] - b[0]);
    let for_height = height / (b[3] - b[1]);
    for_width.min(for_height).min(1.)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FitOpts { pub fit: Fit, pub offsets: Option<Offsets>, pub min_zoom: f64, pub max_zoom: f64, pub stepped_zoom: bool }
impl Default for FitOpts {
    fn default() -> Self { FitOpts { fit: Fit::ScaleDown, offsets: None, min_zoom: f64::NEG_INFINITY, max_zoom: f64::INFINITY, stepped_zoom: false } }
}

pub fn zoom_to_fit_bounds(bounds: Bounds, v: Viewport, c: Canvas, o: FitOpts) -> Viewport {
    let [x1, y1, x2, y2] = bounds;
    let off = o.offsets.unwrap_or_default();
    let w = c.width - off.left - off.right;
    let h = c.height - off.top - off.bottom;
    let zoom = match o.fit {
        Fit::None => v.zoom,
        Fit::Contain => (w / (x2 - x1)).min(h / (y2 - y1)),
        Fit::ScaleDown => zoom_value_to_fit_bounds(bounds, w, h),
    };
    let target = if o.stepped_zoom && o.fit != Fit::None { round_to_step(zoom, ZOOM_STEP, RoundFn::Floor) } else { zoom };
    let zoom = get_normalized_zoom(clamp(target, o.min_zoom, o.max_zoom));
    let (scroll_x, scroll_y) = center_scroll_on([(x1 + x2) / 2., (y1 + y2) / 2.], c.width, c.height, zoom, o.offsets);
    Viewport { scroll_x, scroll_y, zoom }
}

pub fn zoom_to_fit(bounds: Bounds, fit: Fit, v: Viewport, c: Canvas, offsets: Option<Offsets>, constraints: Option<&ScrollConstraints>) -> Viewport {
    let r = zoom_to_fit_bounds(bounds, v, c, FitOpts { fit, offsets, ..Default::default() });
    constrain_scroll_state(r, c, constraints, 0.)
}

pub fn scroll_constraints_bounds(sc: &ScrollConstraints) -> Bounds { [sc.x, sc.y, sc.x + sc.width, sc.y + sc.height] }

pub fn center_scroll_on(scene_point: [f64; 2], width: f64, height: f64, zoom: f64, offsets: Option<Offsets>) -> (f64, f64) {
    let o = offsets.unwrap_or_default();
    let x = (width - o.right) / 2. / zoom - scene_point[0] + o.left / 2. / zoom;
    let y = (height - o.bottom) / 2. / zoom - scene_point[1] + o.top / 2. / zoom;
    (x, y)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooLarge { AlignStart, Leave }

pub fn scroll_bounds_into_view(bounds: Bounds, v: Viewport, width: f64, height: f64, offsets: Option<Offsets>, too_large: TooLarge) -> Option<(f64, f64)> {
    let [x1, y1, x2, y2] = bounds;
    let o = offsets.unwrap_or_default();
    let (left, right, top, bottom) = (o.left, width - o.right, o.top, height - o.bottom);
    if right <= left || bottom <= top { return None; }
    let shift = |s0: f64, s1: f64, scroll: f64, start: f64, end: f64| {
        let (a, b) = ((s0 + scroll) * v.zoom, (s1 + scroll) * v.zoom);
        if b - a > end - start { return if too_large == TooLarge::AlignStart { start - a } else { 0. }; }
        if b > end { return end - b; }
        if a < start { return start - a; }
        0.
    };
    let dx = shift(x1, x2, v.scroll_x, left, right);
    let dy = shift(y1, y2, v.scroll_y, top, bottom);
    if dx == 0. && dy == 0. { return None; }
    Some((v.scroll_x + dx / v.zoom, v.scroll_y + dy / v.zoom))
}

pub fn do_bounds_exceed_viewport(b: Bounds, v: Viewport, c: Canvas) -> bool {
    (b[2] - b[0]) * v.zoom > c.width || (b[3] - b[1]) * v.zoom > c.height
}

pub fn get_scroll_to_content_state(common: Option<Bounds>, closest: impl FnOnce([f64; 2]) -> Bounds, v: Viewport, c: Canvas) -> (f64, f64) {
    let Some(mut b) = common else { return (0., 0.) };
    if do_bounds_exceed_viewport(b, v, c) {
        b = closest(viewport_coords_to_scene_coords([c.offset_left + c.width / 2., c.offset_top + c.height / 2.], v, c));
    }
    center_scroll_on([(b[0] + b[2]) / 2., (b[1] + b[3]) / 2.], c.width, c.height, v.zoom, None)
}

pub fn is_bounds_in_viewport(b: Bounds, v: Viewport, c: Canvas) -> bool {
    let tl = viewport_coords_to_scene_coords([c.offset_left, c.offset_top], v, c);
    let br = viewport_coords_to_scene_coords([c.offset_left + c.width, c.offset_top + c.height], v, c);
    tl[0] <= b[2] && tl[1] <= b[3] && br[0] >= b[0] && br[1] >= b[1]
}

pub fn visible_scene_bounds(v: Viewport, c: Canvas) -> Bounds {
    let tl = viewport_coords_to_scene_coords([c.offset_left, c.offset_top], v, c);
    let br = viewport_coords_to_scene_coords([c.offset_left + c.width, c.offset_top + c.height], v, c);
    [tl[0], tl[1], br[0], br[1]]
}

impl super::app_state::AppState {
    pub fn viewport(&self) -> Viewport { Viewport { scroll_x: self.scroll_x, scroll_y: self.scroll_y, zoom: self.zoom } }
    pub fn set_viewport(&mut self, v: Viewport) { (self.scroll_x, self.scroll_y, self.zoom) = (v.scroll_x, v.scroll_y, v.zoom); }
}
