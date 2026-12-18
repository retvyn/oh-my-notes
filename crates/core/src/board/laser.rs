use super::math::Point;
use super::shape::PathCmd;

pub type LPoint = [f64; 3];

fn add(a: LPoint, b: LPoint) -> LPoint { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn sub(a: LPoint, b: LPoint) -> LPoint { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn smul(a: LPoint, s: f64) -> LPoint { [a[0] * s, a[1] * s, a[2] * s] }
fn norm(a: LPoint) -> LPoint { let m = (a[0] * a[0] + a[1] * a[1]).sqrt(); [a[0] / m, a[1] / m, a[2]] }
fn rot(a: LPoint, rad: f64) -> LPoint { let (s, c) = rad.sin_cos(); [c * a[0] - s * a[1], s * a[0] + c * a[1], a[2]] }
fn plerp(a: LPoint, b: LPoint, t: f64) -> LPoint { add(a, smul(sub(b, a), t)) }
fn angle(p: LPoint, p1: LPoint, p2: LPoint) -> f64 { (p2[1] - p[1]).atan2(p2[0] - p[0]) - (p1[1] - p[1]).atan2(p1[0] - p[0]) }
fn norm_angle(a: f64) -> f64 { a.sin().atan2(a.cos()) }
fn mag(a: LPoint) -> f64 { (a[0] * a[0] + a[1] * a[1]).sqrt() }
fn dist(a: LPoint, b: LPoint) -> f64 { ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt() }
fn run_length(ps: &[LPoint]) -> f64 {
    if ps.len() < 2 { return 0.; }
    let mut l: f64 = ps.windows(2).map(|w| dist(w[0], w[1])).sum();
    l += dist(ps[ps.len() - 2], ps[ps.len() - 1]);
    l
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeMapping { pub pressure: f64, pub running_length: f64, pub current_index: usize, pub total_length: usize }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaserPointerOptions { pub size: f64, pub streamline: f64, pub keep_head: bool }

impl Default for LaserPointerOptions {
    fn default() -> Self { LaserPointerOptions { size: 2., streamline: 0.45, keep_head: false } }
}

const CORNER_DETECTION_MAX_ANGLE: f64 = 75.;
fn corner_detection_variance(s: f64) -> f64 { if s > 35. { 0.5 } else { 1. } }
const MAX_TAIL_LENGTH: f64 = 50.;

#[derive(Clone, Debug)]
pub struct LaserPointer {
    pub options: LaserPointerOptions,
    pub original_points: Vec<LPoint>,
    stable_points: Vec<LPoint>,
    tail_points: Vec<LPoint>,
    is_fresh: bool,
}

impl LaserPointer {
    pub fn new(options: LaserPointerOptions) -> Self { LaserPointer { options, original_points: vec![], stable_points: vec![], tail_points: vec![], is_fresh: true } }

    fn last_point(&self) -> LPoint { *self.tail_points.last().or(self.stable_points.last()).expect("a point") }

    pub fn add_point(&mut self, point: LPoint) {
        if let Some(l) = self.original_points.last() && l[0] == point[0] && l[1] == point[1] { return; }
        self.original_points.push(point);
        if self.is_fresh {
            self.is_fresh = false;
            self.stable_points.push(point);
            return;
        }
        let point = if self.options.streamline > 0. { plerp(self.last_point(), point, 1. - self.options.streamline) } else { point };
        self.tail_points.push(point);
        if run_length(&self.tail_points) > MAX_TAIL_LENGTH { self.stabilize_tail(); }
    }

    pub fn close(&mut self) { self.stabilize_tail(); }

    fn stabilize_tail(&mut self) { self.stable_points.append(&mut self.tail_points); }

    pub fn get_stroke_outline(&self, size_override: Option<f64>, map: &dyn Fn(SizeMapping) -> f64) -> Vec<Point> {
        self.outline(size_override, map).into_iter().map(|p| [p[0], p[1]]).collect()
    }

    fn outline(&self, size_override: Option<f64>, map: &dyn Fn(SizeMapping) -> f64) -> Vec<LPoint> {
        use std::f64::consts::PI;
        if self.is_fresh { return vec![]; }
        let points: Vec<LPoint> = self.stable_points.iter().chain(&self.tail_points).copied().collect();
        let len = points.len();
        let size = |pressure: f64, i: usize, running: f64| size_override.unwrap_or(self.options.size) * map(SizeMapping { pressure, running_length: running, current_index: i, total_length: len });
        if len == 0 { return vec![]; }
        let x1: LPoint = [1., 0., 0.];
        if len == 1 {
            let c = points[0];
            let s = size(c[2], 0, 0.);
            if s < 0.5 { return vec![]; }
            let mut ps = vec![];
            let mut theta = 0.;
            while theta <= PI * 2. { ps.push(add(c, smul(rot(x1, theta), s))); theta += PI / 16.; }
            ps.push(add(c, smul(x1, size(c[2], 0, 0.))));
            return ps;
        }
        if len == 2 {
            let (c, n) = (points[0], points[1]);
            let (cs, ns) = (size(c[2], 0, 0.), size(n[2], 0, 0.));
            if cs < 0.5 || ns < 0.5 { return vec![]; }
            let mut ps = vec![];
            let pa = angle(c, [c[0], c[1] - 100., c[2]], n);
            let mut theta = pa;
            while theta <= PI + pa { ps.push(add(c, smul(rot(x1, theta), cs))); theta += PI / 16.; }
            let mut theta = PI + pa;
            while theta <= PI * 2. + pa { ps.push(add(n, smul(rot(x1, theta), ns))); theta += PI / 16.; }
            ps.push(ps[0]);
            return ps;
        }
        let (mut fwd, mut back): (Vec<LPoint>, Vec<LPoint>) = (vec![], vec![]);
        let mut prev_speed = 0.;
        let (mut visible_start, mut running) = (0usize, 0.);
        for i in 1..len - 1 {
            let (p, c, n) = (points[i - 1], points[i], points[i + 1]);
            let d = dist(p, c);
            running += d;
            let speed = prev_speed + (d - prev_speed) * 0.2;
            let cs = size(c[2], i, running);
            if cs == 0. { visible_start = i + 1; continue; }
            let dir_pc = norm(sub(p, c));
            let dir_nc = norm(sub(n, c));
            let p1_pc = rot(dir_pc, PI / 2.);
            let p2_pc = rot(dir_pc, -PI / 2.);
            let p1_nc = rot(dir_nc, PI / 2.);
            let p2_nc = rot(dir_nc, -PI / 2.);
            let a1 = add(c, smul(p1_pc, cs));
            let a2 = add(c, smul(p2_pc, cs));
            let b1 = add(c, smul(p1_nc, cs));
            let b2 = add(c, smul(p2_nc, cs));
            let ft = add(p1_pc, p2_nc);
            let bt = add(p2_pc, p1_nc);
            let pa_pc = add(c, smul(if mag(ft) == 0. { dir_pc } else { norm(ft) }, cs));
            let pa_nc = add(c, smul(if mag(bt) == 0. { dir_nc } else { norm(bt) }, cs));
            let c_angle = norm_angle(angle(c, p, n));
            let d_angle = CORNER_DETECTION_MAX_ANGLE / 180. * PI * corner_detection_variance(speed);
            if c_angle.abs() < d_angle {
                let t_angle = norm_angle(PI - c_angle).abs();
                if t_angle == 0. { continue; }
                if c_angle < 0. {
                    back.extend([a2, pa_nc]);
                    let mut th = 0.;
                    while th <= t_angle { fwd.push(add(c, rot(smul(p1_pc, cs), th))); th += t_angle / 4.; }
                    let mut th = t_angle;
                    while th >= 0. { back.push(add(c, rot(smul(p1_pc, cs), th))); th -= t_angle / 4.; }
                    back.extend([pa_nc, b1]);
                } else {
                    fwd.extend([a1, pa_pc]);
                    let mut th = 0.;
                    while th <= t_angle { back.push(add(c, rot(smul(p1_pc, -cs), -th))); th += t_angle / 4.; }
                    let mut th = t_angle;
                    while th >= 0. { fwd.push(add(c, rot(smul(p1_pc, -cs), -th))); th -= t_angle / 4.; }
                    fwd.extend([pa_pc, b2]);
                }
            } else {
                fwd.push(pa_pc);
                back.push(pa_nc);
            }
            prev_speed = speed;
        }
        if visible_start + 2 >= len {
            if self.options.keep_head {
                let c = points[len - 1];
                let mut ps = vec![];
                let mut theta = 0.;
                while theta <= PI * 2. { ps.push(add(c, smul(rot(x1, theta), self.options.size))); theta += PI / 16.; }
                ps.push(add(c, smul(x1, self.options.size)));
                return ps;
            }
            return vec![];
        }
        let (first, second, penultimate, ultimate) = (points[visible_start], points[visible_start + 1], points[len - 2], points[len - 1]);
        let pp_fs = rot(norm(sub(second, first)), -PI / 2.);
        let pp_pu = rot(norm(sub(penultimate, ultimate)), PI / 2.);
        let start_size = size(first[2], 0, 0.);
        let end_size = if self.options.keep_head { self.options.size } else { size(penultimate[2], len - 2, running) };
        let mut start_cap: Vec<LPoint> = vec![];
        if start_size > 0.1 {
            let mut th = 0.;
            while th <= PI { start_cap.insert(0, add(first, rot(smul(pp_fs, start_size), -th))); th += PI / 16.; }
            start_cap.insert(0, add(first, smul(pp_fs, -start_size)));
        } else {
            start_cap.push(first);
        }
        let mut end_cap = vec![];
        let mut th = 0.;
        while th <= PI * 3. { end_cap.push(add(ultimate, rot(smul(pp_pu, -end_size), -th))); th += PI / 16.; }
        let mut out = start_cap.clone();
        out.extend(fwd);
        out.extend(end_cap.into_iter().rev());
        out.extend(back.into_iter().rev());
        if let Some(s) = start_cap.first() { out.push(*s); }
        out
    }
}

pub fn ease_out(k: f64) -> f64 { 1. - (1. - k).powi(4) }


pub fn laser_options() -> LaserPointerOptions { LaserPointerOptions { streamline: 0.4, ..Default::default() } }

pub fn laser_size_mapping(c: SizeMapping, now: f64) -> f64 {
    const DECAY_TIME: f64 = 1000.;
    const DECAY_LENGTH: f64 = 50.;
    let t = (1. - (now - c.pressure) / DECAY_TIME).max(0.);
    let l = (DECAY_LENGTH - DECAY_LENGTH.min(c.total_length as f64 - c.current_index as f64)) / DECAY_LENGTH;
    ease_out(l).min(ease_out(t))
}

#[derive(Clone, Debug, Default)]
pub struct LaserTrails { current: Option<LaserPointer>, past: Vec<LaserPointer> }

impl LaserTrails {
    pub fn has_current_trail(&self) -> bool { self.current.is_some() }

    pub fn is_active(&self) -> bool { self.current.is_some() || !self.past.is_empty() }

    pub fn start_path(&mut self, x: f64, y: f64, now: f64) {
        let mut t = LaserPointer::new(laser_options());
        t.add_point([x, y, now]);
        self.current = Some(t);
    }

    pub fn add_point_to_path(&mut self, x: f64, y: f64, now: f64) { if let Some(t) = &mut self.current { t.add_point([x, y, now]); } }

    pub fn end_path(&mut self) {
        if let Some(mut t) = self.current.take() {
            t.close();
            t.options.keep_head = false;
            self.past.push(t);
        }
    }

    pub fn clear(&mut self) { self.current = None; self.past.clear(); }

    pub fn frame(&mut self, now: f64, zoom: f64) -> Option<Vec<Vec<Point>>> {
        let map = move |c: SizeMapping| laser_size_mapping(c, now);
        let mut out: Vec<Vec<Point>> = self.past.iter().map(|t| t.get_stroke_outline(Some(t.options.size / zoom), &map)).collect();
        if let Some(t) = &self.current { out.push(t.get_stroke_outline(Some(t.options.size / zoom), &map)); }
        self.past.retain(|t| !t.get_stroke_outline(Some(t.options.size / zoom), &map).is_empty());
        if out.is_empty() { return None; }
        Some(out)
    }
}

pub fn get_svg_path_from_stroke(points: &[Point], closed: bool) -> Vec<PathCmd> {
    let len = points.len();
    if len < 4 { return vec![]; }
    let f = |v: f64| (v * 100.).round() / 100.;
    let p = |q: Point| [f(q[0]), f(q[1])];
    let avg = |a: Point, b: Point| [f((a[0] + b[0]) / 2.), f((a[1] + b[1]) / 2.)];
    let (a, b, c) = (points[0], points[1], points[2]);
    let mut d = vec![PathCmd::MoveTo(p(a))];
    let mut ctrl = p(b);
    let mut at = avg(b, c);
    d.push(PathCmd::QuadTo(ctrl, at));
    for i in 2..len - 1 {
        let to = avg(points[i], points[i + 1]);
        ctrl = [2. * at[0] - ctrl[0], 2. * at[1] - ctrl[1]];
        d.push(PathCmd::QuadTo(ctrl, to));
        at = to;
    }
    if closed { d.push(PathCmd::Close); }
    d
}
