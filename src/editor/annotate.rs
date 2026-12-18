use fdl_core::model::{Annotation, AnnotationKind, BlockId, RichText};
use gpui::{Bounds, ContentMask, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, StrokeOptions, Window, fill, point, px, size};
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::sync::LazyLock;

pub const DRAW_MS: u64 = 550;
pub const PALETTE: [&str; 7] = ["gray", "red", "orange", "yellow", "green", "blue", "purple"];

thread_local! {
    static REVEALS: RefCell<FxHashMap<(BlockId, usize), web_time::Instant>> = RefCell::new(FxHashMap::default());
}

pub fn start_reveal(block: BlockId, start: usize) {
    if crate::reduce_motion::on() { return }
    REVEALS.with(|r| {
        r.borrow_mut().insert((block, start), web_time::Instant::now());
    });
}

pub fn progress_for(block: BlockId, start: usize) -> (f32, bool) {
    REVEALS.with(|r| {
        let mut map = r.borrow_mut();
        let Some(&at) = map.get(&(block, start)) else { return (1.0, false) };
        let p = reveal_progress(at.elapsed().as_millis() as u64);
        if p >= 1.0 {
            map.remove(&(block, start));
            (1.0, false)
        } else {
            (p, true)
        }
    })
}

pub fn label(kind: AnnotationKind) -> &'static str {
    match kind {
        AnnotationKind::Wavy => crate::settings::tr("波浪线", "Wavy"),
        AnnotationKind::Circle => crate::settings::tr("圈出", "Circle"),
        AnnotationKind::Highlight => crate::settings::tr("荧光笔", "Highlight"),
        AnnotationKind::Underline => crate::settings::tr("手绘下划线", "Underline"),
        AnnotationKind::Line => crate::settings::tr("直线", "Line"),
        AnnotationKind::Dotted => crate::settings::tr("点状下划线", "Dotted"),
        AnnotationKind::Double => crate::settings::tr("双下划线", "Double"),
        AnnotationKind::Strike => crate::settings::tr("手绘删除线", "Strike"),
        AnnotationKind::Cross => crate::settings::tr("打叉", "Cross"),
        AnnotationKind::Arrow => crate::settings::tr("箭头", "Arrow"),
        AnnotationKind::Bracket => crate::settings::tr("括号", "Bracket"),
        AnnotationKind::Box => crate::settings::tr("方框", "Box"),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StrokeSpec {
    pub path: &'static str,
    pub width: f32,
    pub alpha: f32,
    pub rough: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct LookSpec {
    pub pad: f32,
    pub left: f32,
    pub right: f32,
    pub left_em: f32,
    pub right_em: f32,
    pub top: f32,
    pub bottom: f32,
    pub view: [f32; 2],
    pub strokes: &'static [StrokeSpec],
    pub under: bool,
    pub dots: bool,
    pub bar: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationRun {
    pub start: usize,
    pub end: usize,
    pub annotation: Annotation,
}

const WAVY_STROKES: &[StrokeSpec] = &[StrokeSpec {
    path: "M2,6 Q5.5,3 9,6 T17,6 T25,6 T33,6 T41,6 T49,6 T57,6 T65,6 T73,6 T81,6 T89,6 T97,6 T105,6 T113,6 T121,6 T129,6 T137,6",
    width: 2.2,
    alpha: 1.0,
    rough: false,
}];

const CIRCLE_STROKES: &[StrokeSpec] = &[
    StrokeSpec {
        path: "M30,10 C78,3 148,3 192,10 C212,14 216,24 215,34 C214,46 205,53 186,56 C142,61 76,61 32,55 C12,51 5,42 6,31 C7,19 16,12 36,9 C46,7 58,6 70,6",
        width: 2.8,
        alpha: 1.0,
        rough: true,
    },
    StrokeSpec {
        path: "M26,12 C74,5 146,5 190,12 C210,16 213,26 212,35 C211,46 202,52 182,55 C140,59 78,59 34,54",
        width: 1.4,
        alpha: 0.55,
        rough: false,
    },
];

const HIGHLIGHT_STROKES: &[StrokeSpec] = &[StrokeSpec {
    path: "M4,17 C2,11 5,7 12,6 C45,2 95,2 138,4 C152,5 164,7 166,13 C167,18 163,21 155,22 C112,24 60,24 16,22 C8,21.5 4,20 4,17 Z",
    width: 0.0,
    alpha: 1.0,
    rough: false,
}];

const UNDERLINE_STROKES: &[StrokeSpec] = &[StrokeSpec {
    path: "M3,6 C40,3 100,3 137,5",
    width: 2.4,
    alpha: 1.0,
    rough: false,
}];

const DOUBLE_STROKES: &[StrokeSpec] = &[
    StrokeSpec { path: "M3,5 C40,2 100,2 137,4", width: 2.2, alpha: 1.0, rough: false },
    StrokeSpec { path: "M5,12 C42,9 98,10 135,11", width: 1.8, alpha: 0.75, rough: false },
];

const STRIKE_STROKES: &[StrokeSpec] = &[StrokeSpec {
    path: "M3,5 C40,7 100,3 137,5",
    width: 2.4,
    alpha: 1.0,
    rough: false,
}];

const CROSS_STROKES: &[StrokeSpec] = &[
    StrokeSpec { path: "M4,32 C40,10 96,30 136,8", width: 2.4, alpha: 1.0, rough: true },
    StrokeSpec { path: "M6,10 C44,30 92,12 134,30", width: 2.0, alpha: 0.7, rough: false },
];

const ARROW_STROKES: &[StrokeSpec] = &[
    StrokeSpec { path: "M3,7 C45,3 105,4 140,8", width: 2.4, alpha: 1.0, rough: false },
    StrokeSpec { path: "M132,3 L142,8 L131,13", width: 2.4, alpha: 1.0, rough: false },
];

const BRACKET_STROKES: &[StrokeSpec] = &[
    StrokeSpec { path: "M18,6 C9,7 6,12 6,30 C6,48 9,53 18,54", width: 2.6, alpha: 1.0, rough: true },
    StrokeSpec { path: "M142,6 C151,7 154,12 154,30 C154,48 151,53 142,54", width: 2.6, alpha: 1.0, rough: true },
];

const BOX_STROKES: &[StrokeSpec] = &[StrokeSpec {
    path: "M12,10 C60,6 140,6 188,10 C193,26 193,40 188,54 C140,58 60,58 12,54 C7,40 7,26 12,10 Z",
    width: 2.6,
    alpha: 1.0,
    rough: true,
}];

const LOOKS: [LookSpec; 12] = [
    LookSpec { pad: 0.0, left: 0.02, right: 0.02, left_em: 0.0, right_em: 0.0, top: 0.3, bottom: 1.0, view: [140.0, 14.0], strokes: WAVY_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.15, left: 0.05, right: 0.1, left_em: 0.24, right_em: 0.4, top: -1.12, bottom: 1.12, view: [220.0, 64.0], strokes: CIRCLE_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.0, left: 0.04, right: 0.04, left_em: 0.0, right_em: 0.0, top: -0.47, bottom: 0.68, view: [170.0, 26.0], strokes: HIGHLIGHT_STROKES, under: true, dots: false, bar: false },
    LookSpec { pad: 0.0, left: 0.01, right: 0.01, left_em: 0.0, right_em: 0.0, top: 0.42, bottom: 0.92, view: [140.0, 10.0], strokes: UNDERLINE_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.0, left: 0.01, right: 0.01, left_em: 0.0, right_em: 0.0, top: 0.66, bottom: 0.78, view: [0.0, 0.0], strokes: &[], under: false, dots: false, bar: true },
    LookSpec { pad: 0.0, left: 0.01, right: 0.01, left_em: 0.0, right_em: 0.0, top: 0.4, bottom: 0.95, view: [0.0, 0.0], strokes: &[], under: false, dots: true, bar: false },
    LookSpec { pad: 0.0, left: 0.01, right: 0.01, left_em: 0.0, right_em: 0.0, top: 0.4, bottom: 1.1, view: [140.0, 16.0], strokes: DOUBLE_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.0, left: 0.01, right: 0.01, left_em: 0.0, right_em: 0.0, top: -0.25, bottom: 0.25, view: [140.0, 10.0], strokes: STRIKE_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.0, left: 0.02, right: 0.02, left_em: 0.0, right_em: 0.0, top: -0.7, bottom: 0.7, view: [140.0, 40.0], strokes: CROSS_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.0, left: 0.01, right: 0.05, left_em: 0.0, right_em: 0.0, top: 0.25, bottom: 1.05, view: [150.0, 18.0], strokes: ARROW_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.35, left: 0.0, right: 0.0, left_em: 0.15, right_em: 0.15, top: -0.85, bottom: 0.85, view: [160.0, 60.0], strokes: BRACKET_STROKES, under: false, dots: false, bar: false },
    LookSpec { pad: 0.4, left: 0.0, right: 0.0, left_em: 0.4, right_em: 0.4, top: -1.0, bottom: 1.0, view: [200.0, 64.0], strokes: BOX_STROKES, under: false, dots: false, bar: false },
];

fn kind_index(kind: AnnotationKind) -> usize {
    match kind {
        AnnotationKind::Wavy => 0,
        AnnotationKind::Circle => 1,
        AnnotationKind::Highlight => 2,
        AnnotationKind::Underline => 3,
        AnnotationKind::Line => 4,
        AnnotationKind::Dotted => 5,
        AnnotationKind::Double => 6,
        AnnotationKind::Strike => 7,
        AnnotationKind::Cross => 8,
        AnnotationKind::Arrow => 9,
        AnnotationKind::Bracket => 10,
        AnnotationKind::Box => 11,
    }
}

pub fn look(kind: AnnotationKind) -> &'static LookSpec {
    &LOOKS[kind_index(kind)]
}

type FlattenedLook = Vec<Vec<Vec<[f32; 2]>>>;

static FLATTENED: LazyLock<[FlattenedLook; 12]> = LazyLock::new(|| {
    std::array::from_fn(|i| LOOKS[i].strokes.iter().map(|s| flatten_svg(s.path)).collect())
});

pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

pub fn reveal_progress(elapsed_ms: u64) -> f32 {
    if crate::reduce_motion::on() || elapsed_ms >= DRAW_MS {
        return 1.0;
    }
    ease_out(elapsed_ms as f32 / DRAW_MS as f32)
}

pub fn seed_for(span_start: usize, line_index: usize) -> u32 {
    (span_start as u32).wrapping_mul(2_654_435_761).wrapping_add((line_index as u32).wrapping_mul(40_503))
}

pub fn runs(rich: &RichText) -> Vec<AnnotationRun> {
    let mut out: Vec<AnnotationRun> = vec![];
    for (r, m) in rich.spans() {
        let Some(ann) = &m.annotation else { continue };
        if r.is_empty() { continue }
        if let Some(last) = out.last_mut()
            && last.end == r.start
            && last.annotation == *ann
        {
            last.end = r.end;
        } else {
            out.push(AnnotationRun { start: r.start, end: r.end, annotation: ann.clone() });
        }
    }
    out
}

pub fn resolve_color(ann: &Annotation) -> Hsla {
    let name = ann.resolved_color();
    crate::editor_theme::text_color(name)
        .or_else(|| crate::theme::text_color(ann.kind.default_color()))
        .unwrap_or_else(crate::editor_theme::Theme::primary)
}

pub fn annotation_box(kind: AnnotationKind, line: Bounds<Pixels>, size_px: f32) -> Bounds<Pixels> {
    let l = look(kind);
    let lx = f32::from(line.origin.x);
    let ly = f32::from(line.origin.y);
    let lw = f32::from(line.size.width);
    let lh = f32::from(line.size.height);
    let mid = ly + lh * 0.5;
    let w = lw + 2.0 * l.pad * size_px;
    let x = lx - l.pad * size_px;
    let left = l.left * w + l.left_em * size_px;
    let right = l.right * w + l.right_em * size_px;
    Bounds::new(
        point(px(x - left), px(mid + l.top * size_px)),
        size(px((w + left + right).max(0.0)), px(((l.bottom - l.top) * size_px).max(0.0))),
    )
}

pub fn rough_offset(x: f32, y: f32, freq: f32, seed: u32) -> (f32, f32) {
    (fractal(x * freq, y * freq, seed) - 0.5, fractal(x * freq, y * freq, seed ^ 0x9e37_79b9) - 0.5)
}

fn fractal(x: f32, y: f32, seed: u32) -> f32 {
    (value_noise(x, y, seed) * 2.0 + value_noise(x * 2.0, y * 2.0, seed.wrapping_add(1))) / 3.0
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let x0 = x.floor();
    let y0 = y.floor();
    let mut fx = x - x0;
    let mut fy = y - y0;
    fx = fx * fx * (3.0 - 2.0 * fx);
    fy = fy * fy * (3.0 - 2.0 * fy);
    let ix = x0 as i32;
    let iy = y0 as i32;
    let a = hash_noise(ix, iy, seed);
    let b = hash_noise(ix.wrapping_add(1), iy, seed);
    let c = hash_noise(ix, iy.wrapping_add(1), seed);
    let d = hash_noise(ix.wrapping_add(1), iy.wrapping_add(1), seed);
    let top = a + (b - a) * fx;
    top + (c + (d - c) * fx - top) * fy
}

fn hash_noise(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(2_246_822_519));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0x00ff_ffff) as f32 / 0x00ff_ffff as f32
}

pub fn flatten_svg(d: &str) -> Vec<Vec<[f32; 2]>> {
    let mut tokens: Vec<&str> = vec![];
    for mut field in d.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()) {
        while let Some(c) = field.chars().next() {
            if c.is_ascii_alphabetic() {
                let n = c.len_utf8();
                tokens.push(&field[..n]);
                field = &field[n..];
            } else {
                break;
            }
        }
        if !field.is_empty() {
            tokens.push(field);
        }
    }
    let mut out: Vec<Vec<[f32; 2]>> = vec![];
    let mut cur: Vec<[f32; 2]> = vec![];
    let mut at = [0.0f32; 2];
    let mut start = [0.0f32; 2];
    let mut ctrl = [0.0f32; 2];
    let mut cmd = "";
    let mut i = 0;
    let num = |idx: &mut usize| -> f32 {
        let v = tokens.get(*idx).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
        *idx += 1;
        v
    };
    const STEPS: usize = 16;
    while i < tokens.len() {
        if tokens[i].bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) {
            cmd = tokens[i];
            i += 1;
            if cmd == "Z" || cmd == "z" {
                cur.push(start);
                at = start;
                continue;
            }
        }
        if i >= tokens.len() { break }
        match cmd {
            "M" => {
                if cur.len() > 1 { out.push(cur); }
                at = [num(&mut i), num(&mut i)];
                start = at;
                ctrl = at;
                cur = vec![at];
                cmd = "L";
            }
            "L" => {
                at = [num(&mut i), num(&mut i)];
                ctrl = at;
                cur.push(at);
            }
            "C" => {
                if i + 5 >= tokens.len() { break }
                let c1 = [num(&mut i), num(&mut i)];
                let c2 = [num(&mut i), num(&mut i)];
                let end = [num(&mut i), num(&mut i)];
                for s in 1..=STEPS {
                    let t = s as f32 / STEPS as f32;
                    let u = 1.0 - t;
                    let u2 = u * u;
                    let t2 = t * t;
                    cur.push([
                        u2 * u * at[0] + 3.0 * u2 * t * c1[0] + 3.0 * u * t2 * c2[0] + t2 * t * end[0],
                        u2 * u * at[1] + 3.0 * u2 * t * c1[1] + 3.0 * u * t2 * c2[1] + t2 * t * end[1],
                    ]);
                }
                at = end;
                ctrl = c2;
            }
            "Q" | "T" => {
                let c = if cmd == "Q" {
                    if i + 3 >= tokens.len() { break }
                    [num(&mut i), num(&mut i)]
                } else {
                    if i + 1 >= tokens.len() { break }
                    [2.0 * at[0] - ctrl[0], 2.0 * at[1] - ctrl[1]]
                };
                let end = [num(&mut i), num(&mut i)];
                let qsteps = STEPS / 2;
                for s in 1..=qsteps {
                    let t = s as f32 / qsteps as f32;
                    let u = 1.0 - t;
                    cur.push([
                        u * u * at[0] + 2.0 * u * t * c[0] + t * t * end[0],
                        u * u * at[1] + 2.0 * u * t * c[1] + t * t * end[1],
                    ]);
                }
                at = end;
                ctrl = c;
            }
            _ => i += 1,
        }
    }
    if cur.len() > 1 { out.push(cur); }
    out
}

pub fn polyline_length(pts: &[[f32; 2]]) -> f32 {
    pts.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum()
}

pub fn trim_polyline(pts: &[[f32; 2]], progress: f32) -> Vec<[f32; 2]> {
    let p = progress.clamp(0.0, 1.0);
    if pts.len() < 2 || p <= 0.0 { return vec![] }
    if p >= 1.0 { return pts.to_vec() }
    let target = polyline_length(pts) * p;
    if target <= 0.0 { return vec![] }
    let mut out = vec![pts[0]];
    let mut acc = 0.0f32;
    for w in pts.windows(2) {
        let seg = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        if acc + seg >= target {
            let f = if seg > 0.0 { ((target - acc) / seg).clamp(0.0, 1.0) } else { 0.0 };
            out.push([w[0][0] + (w[1][0] - w[0][0]) * f, w[0][1] + (w[1][1] - w[0][1]) * f]);
            break;
        }
        acc += seg;
        out.push(w[1]);
    }
    out
}

pub struct PaintedStroke {
    pub points: Vec<[f32; 2]>,
    pub width: f32,
    pub alpha: f32,
    pub fill: bool,
}

pub fn build_strokes(kind: AnnotationKind, line: Bounds<Pixels>, size_px: f32, seed: u32, progress: f32) -> Vec<PaintedStroke> {
    let l = look(kind);
    let p = progress.clamp(0.0, 1.0);
    if p <= 0.0 || l.bar || l.dots || l.view[0] <= 0.0 || l.view[1] <= 0.0 {
        return vec![];
    }
    let b = annotation_box(kind, line, size_px);
    let bx = f32::from(b.origin.x);
    let by = f32::from(b.origin.y);
    let bw = f32::from(b.size.width);
    let bh = f32::from(b.size.height);
    if bw < 0.5 || bh < 0.5 { return vec![] }
    let sx = bw / l.view[0];
    let sy = bh / l.view[1];
    let cached = &FLATTENED[kind_index(kind)];
    let mut out = Vec::with_capacity(l.strokes.len());
    for (spec, subpaths) in l.strokes.iter().zip(cached.iter()) {
        let (scale, freq) = if spec.rough { (2.6f32, 0.045f32) } else { (1.5f32, 0.035f32) };
        let is_fill = spec.width == 0.0;
        let width = if is_fill { 0.0 } else { (spec.width * sy * 1.1).clamp(1.2, 3.4) };
        for sub in subpaths {
            let mut pts: Vec<[f32; 2]> = Vec::with_capacity(sub.len());
            for pt in sub {
                let x = bx + pt[0] * sx;
                let y = by + pt[1] * sy;
                let (dx, dy) = rough_offset(x, y, freq, seed);
                pts.push([x + dx * scale, y + dy * scale]);
            }
            let points = if is_fill || p >= 1.0 { pts } else { trim_polyline(&pts, p) };
            if points.len() >= 2 {
                out.push(PaintedStroke { points, width, alpha: spec.alpha, fill: is_fill });
            }
        }
    }
    out
}

pub fn paint_span(ann: &Annotation, line: Bounds<Pixels>, size_px: f32, seed: u32, progress: f32, window: &mut Window) {
    let p = progress.clamp(0.0, 1.0);
    if p <= 0.0 || f32::from(line.size.width) < 1.0 { return }
    let l = look(ann.kind);
    let b = annotation_box(ann.kind, line, size_px);
    let color = resolve_color(ann);
    let bx = f32::from(b.origin.x);
    let by = f32::from(b.origin.y);
    let bw = f32::from(b.size.width);
    let bh = f32::from(b.size.height);
    if l.bar {
        let w = (bw * p).max(0.0);
        if w > 0.0 {
            window.paint_quad(fill(Bounds::new(point(px(bx), px(by + bh * 0.5 - 1.0)), size(px(w), px(2.0))), color).corner_radii(px(1.0)));
        }
        return;
    }
    if l.dots {
        let step = (size_px * 0.5).max(5.0);
        let limit = bx + bw * p;
        let cy = by + bh * 0.5;
        let mut x = bx + step * 0.5;
        while x <= limit {
            window.paint_quad(fill(Bounds::new(point(px(x - 1.5), px(cy - 1.5)), size(px(3.0), px(3.0))), color).corner_radii(px(1.5)));
            x += step;
        }
        return;
    }
    let strokes = build_strokes(ann.kind, line, size_px, seed, p);
    for s in strokes {
        if s.fill {
            let mut pb = PathBuilder::fill();
            pb.move_to(point(px(s.points[0][0]), px(s.points[0][1])));
            for pt in &s.points[1..] {
                pb.line_to(point(px(pt[0]), px(pt[1])));
            }
            pb.close();
            if let Ok(path) = pb.build() {
                let fill_alpha = if crate::theme::dark() { 0.34 } else { 0.45 };
                let c = color.opacity(fill_alpha * s.alpha);
                if p >= 1.0 {
                    window.paint_path(path, c);
                } else {
                    let clip = Bounds::new(
                        point(px(bx - 4.0), px(by - 4.0)),
                        size(px((bw + 8.0) * p), px(bh + 8.0)),
                    );
                    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                        window.paint_path(path, c);
                    });
                }
            }
            continue;
        }
        let mut pb = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: s.width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: 4.0,
        }));
        pb.move_to(point(px(s.points[0][0]), px(s.points[0][1])));
        for pt in &s.points[1..] {
            pb.line_to(point(px(pt[0]), px(pt[1])));
        }
        if let Ok(path) = pb.build() {
            window.paint_path(path, color.opacity(s.alpha));
        }
    }
}

pub fn paint_preview(ann: &Annotation, text_bounds: Bounds<Pixels>, size_px: f32, window: &mut Window) {
    paint_span(ann, text_bounds, size_px, seed_for(7, 0), 1.0, window);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fdl_core::model::Marks;

    #[test]
    fn all_twelve_looks_generate_valid_geometry() {
        let line = Bounds::new(point(px(40.0), px(100.0)), size(px(96.0), px(22.0)));
        for kind in AnnotationKind::ALL {
            let l = look(kind);
            let b = annotation_box(kind, line, 16.0);
            assert!(f32::from(b.size.width) > 0.0 && f32::from(b.size.height) > 0.0, "{kind:?}");
            if l.bar || l.dots {
                assert!(l.strokes.is_empty(), "{kind:?}");
                continue;
            }
            let strokes = build_strokes(kind, line, 16.0, seed_for(12, 0), 1.0);
            assert!(!strokes.is_empty(), "{kind:?}");
            for s in &strokes {
                assert!(s.points.len() >= 2, "{kind:?}");
                for pt in &s.points {
                    assert!(pt[0].is_finite() && pt[1].is_finite(), "{kind:?}");
                }
                if !s.fill {
                    assert!((1.2..=3.4).contains(&s.width), "{kind:?}: {}", s.width);
                }
            }
        }
    }

    #[test]
    fn circle_look_matches_dual_stroke_and_padding_spec() {
        let l = look(AnnotationKind::Circle);
        assert_eq!((l.pad, l.left, l.right, l.left_em, l.right_em, l.top, l.bottom), (0.15, 0.05, 0.1, 0.24, 0.4, -1.12, 1.12));
        assert_eq!(l.view, [220.0, 64.0]);
        assert_eq!(l.strokes.len(), 2);
        assert_eq!((l.strokes[0].width, l.strokes[0].alpha, l.strokes[0].rough), (2.8, 1.0, true));
        assert_eq!((l.strokes[1].width, l.strokes[1].alpha, l.strokes[1].rough), (1.4, 0.55, false));
        let line = Bounds::new(point(px(20.0), px(40.0)), size(px(80.0), px(20.0)));
        let strokes = build_strokes(AnnotationKind::Circle, line, 16.0, seed_for(0, 0), 1.0);
        assert_eq!(strokes.len(), 2);
        assert!(strokes[0].width > strokes[1].width);
        assert_eq!(strokes[0].alpha, 1.0);
        assert_eq!(strokes[1].alpha, 0.55);
    }

    #[test]
    fn circle_strokes_stay_outside_inner_glyph_box() {
        let fs = 16.0f32;
        let lh = 22.0f32;
        for &w in &[32.0f32, 64.0, 96.0, 140.0, 200.0, 320.0] {
            let line = Bounds::new(point(px(100.0), px(80.0)), size(px(w), px(lh)));
            let inner_l = 100.0;
            let inner_r = 100.0 + w;
            let inner_t = 80.0 + 0.15 * lh;
            let inner_b = 80.0 + 0.85 * lh;
            for seed_i in 0..4usize {
                let strokes = build_strokes(AnnotationKind::Circle, line, fs, seed_for(seed_i * 17, seed_i), 1.0);
                for (si, s) in strokes.iter().enumerate() {
                    for &[x, y] in &s.points {
                        let inside = x > inner_l && x < inner_r && y > inner_t && y < inner_b;
                        assert!(!inside, "w={w} seed={seed_i} stroke={si} point=({x:.2},{y:.2}) entered inner box [{inner_l}..{inner_r}] x [{inner_t:.2}..{inner_b:.2}]");
                    }
                }
            }
        }
    }

    #[test]
    fn roughness_is_deterministic_per_span_and_line() {
        let line = Bounds::new(point(px(10.0), px(20.0)), size(px(120.0), px(22.0)));
        let a = build_strokes(AnnotationKind::Circle, line, 16.0, seed_for(42, 0), 1.0);
        let b = build_strokes(AnnotationKind::Circle, line, 16.0, seed_for(42, 0), 1.0);
        let c = build_strokes(AnnotationKind::Circle, line, 16.0, seed_for(42, 1), 1.0);
        assert_eq!(a[0].points, b[0].points);
        assert_ne!(a[0].points, c[0].points);
    }

    #[test]
    fn trim_polyline_interpolates_arc_length() {
        let pts = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        assert!(trim_polyline(&pts, 0.0).is_empty());
        assert_eq!(trim_polyline(&pts, 1.0), pts);
        let half = trim_polyline(&pts, 0.5);
        assert_eq!(half.len(), 2);
        assert!((half[1][0] - 10.0).abs() < 1e-4 && half[1][1].abs() < 1e-4);
        let quarter = trim_polyline(&pts, 0.25);
        assert!((quarter[1][0] - 5.0).abs() < 1e-4 && quarter[1][1].abs() < 1e-4);
        assert!((ease_out(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out(1.0) - 1.0).abs() < 1e-6);
        assert!(ease_out(0.5) > 0.8);
    }

    #[test]
    fn runs_coalesces_adjacent_same_annotation_across_bold_italic() {
        let mut rt = RichText::default();
        let circle = Annotation::new(AnnotationKind::Circle, Some("blue".into()));
        rt.push("a ", Marks::default());
        rt.push("hello ", Marks { annotation: Some(circle.clone()), ..Default::default() });
        rt.push("world", Marks { bold: true, annotation: Some(circle.clone()), ..Default::default() });
        rt.push("!", Marks { italic: true, annotation: Some(Annotation::new(AnnotationKind::Wavy, None)), ..Default::default() });
        let rs = runs(&rt);
        assert_eq!(rs.len(), 2);
        assert_eq!((rs[0].start, rs[0].end, rs[0].annotation.kind), (2, 13, AnnotationKind::Circle));
        assert_eq!((rs[1].start, rs[1].end, rs[1].annotation.kind), (13, 14, AnnotationKind::Wavy));
    }

    #[test]
    fn color_resolution_works_in_light_and_dark() {
        for dark in [false, true] {
            crate::theme::with_dark(dark, || {
                for kind in AnnotationKind::ALL {
                    let c = resolve_color(&Annotation::new(kind, None));
                    assert!(c.a > 0.9, "{kind:?} dark={dark}");
                }
                for hue in PALETTE {
                    let c = resolve_color(&Annotation::new(AnnotationKind::Circle, Some(hue.into())));
                    assert!(c.a > 0.9, "{hue} dark={dark}");
                }
            });
        }
    }
}
