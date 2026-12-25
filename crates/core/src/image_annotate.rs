use crate::vfs::{KindExt as _, PathExt as _};
use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const RED: Self = Self::rgb(0xE5, 0x39, 0x35);
    pub const ORANGE: Self = Self::rgb(0xFB, 0x8C, 0x00);
    pub const YELLOW: Self = Self::rgb(0xFD, 0xD8, 0x35);
    pub const GREEN: Self = Self::rgb(0x43, 0xA0, 0x47);
    pub const BLUE: Self = Self::rgb(0x1E, 0x88, 0xE5);
    pub const PURPLE: Self = Self::rgb(0x8E, 0x24, 0xAA);
    pub const WHITE: Self = Self::rgb(0xFF, 0xFF, 0xFF);
    pub const BLACK: Self = Self::rgb(0x1F, 0x23, 0x29);

    pub const PALETTE: [Self; 8] = [
        Self::RED, Self::ORANGE, Self::YELLOW, Self::GREEN, Self::BLUE, Self::PURPLE, Self::WHITE, Self::BLACK,
    ];

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self { Self { r, g, b, a } }
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self { Self { r, g, b, a: 255 } }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NormPoint {
    pub x: f32,
    pub y: f32,
}

impl NormPoint {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            x: if x.is_finite() { x.clamp(0., 1.) } else { 0. },
            y: if y.is_finite() { y.clamp(0., 1.) } else { 0. },
        }
    }

    pub fn to_px(self, width: u32, height: u32) -> (f32, f32) {
        let w = (width.saturating_sub(1)) as f32;
        let h = (height.saturating_sub(1)) as f32;
        (self.x.clamp(0., 1.) * w, self.y.clamp(0., 1.) * h)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CropRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl CropRect {
    pub fn from_points(a: NormPoint, b: NormPoint) -> Option<Self> {
        let l = a.x.min(b.x).clamp(0., 1.);
        let r = a.x.max(b.x).clamp(0., 1.);
        let t = a.y.min(b.y).clamp(0., 1.);
        let bt = a.y.max(b.y).clamp(0., 1.);
        (r - l >= 0.01 && bt - t >= 0.01).then_some(Self { left: l, top: t, right: r, bottom: bt })
    }

    pub fn normalized(self) -> Option<Self> {
        if ![self.left, self.top, self.right, self.bottom].iter().all(|v| v.is_finite()) {
            return None;
        }
        Self::from_points(NormPoint::new(self.left, self.top), NormPoint::new(self.right, self.bottom))
    }

    pub fn is_full(self) -> bool {
        self.left <= 0.001 && self.top <= 0.001 && self.right >= 0.999 && self.bottom >= 0.999
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum Rotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub fn rotate_cw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Deg0,
        }
    }

    pub fn quarters(self) -> u8 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 1,
            Self::Deg180 => 2,
            Self::Deg270 => 3,
        }
    }

    pub fn rotate_norm(self, pt: NormPoint) -> NormPoint {
        match self {
            Self::Deg0 => pt,
            Self::Deg90 => NormPoint::new(1. - pt.y, pt.x),
            Self::Deg180 => NormPoint::new(1. - pt.x, 1. - pt.y),
            Self::Deg270 => NormPoint::new(pt.y, 1. - pt.x),
        }
    }

    pub fn inv_rotate_norm(self, pt: NormPoint) -> NormPoint {
        match self {
            Self::Deg0 => pt,
            Self::Deg90 => NormPoint::new(pt.y, 1. - pt.x),
            Self::Deg180 => NormPoint::new(1. - pt.x, 1. - pt.y),
            Self::Deg270 => NormPoint::new(1. - pt.y, pt.x),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum AnnotateTool {
    #[default]
    Pen,
    Arrow,
    Rect,
    Ellipse,
    Text,
    Crop,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AnnotationItem {
    Stroke { points: Vec<NormPoint>, color: RgbaColor, width: f32 },
    Arrow { start: NormPoint, end: NormPoint, color: RgbaColor, width: f32 },
    Rect { start: NormPoint, end: NormPoint, color: RgbaColor, width: f32, filled: bool },
    Ellipse { start: NormPoint, end: NormPoint, color: RgbaColor, width: f32, filled: bool },
    TextLabel { pos: NormPoint, text: String, color: RgbaColor, bg_color: Option<RgbaColor>, font_scale: f32 },
}

#[derive(Clone, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct AnnotationDoc {
    pub items: Vec<AnnotationItem>,
    pub crop: Option<CropRect>,
    pub rotation: Rotation,
}

impl AnnotationDoc {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
            && self.crop.is_none_or(CropRect::is_full)
            && self.rotation == Rotation::Deg0
    }
}

#[derive(Clone, Debug)]
pub struct AnnotationSession {
    pub doc: AnnotationDoc,
    undo_stack: Vec<AnnotationDoc>,
    redo_stack: Vec<AnnotationDoc>,
    pub tool: AnnotateTool,
    pub color: RgbaColor,
    pub stroke_width: f32,
}

impl Default for AnnotationSession {
    fn default() -> Self { Self::new() }
}

impl AnnotationSession {
    pub const STROKE_PRESETS: [f32; 4] = [2., 4., 8., 12.];

    pub fn new() -> Self {
        Self {
            doc: AnnotationDoc::default(),
            undo_stack: vec![],
            redo_stack: vec![],
            tool: AnnotateTool::Pen,
            color: RgbaColor::RED,
            stroke_width: 4.,
        }
    }

    fn snapshot(&mut self) {
        self.undo_stack.push(self.doc.clone());
        if self.undo_stack.len() > 128 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn push_item(&mut self, item: AnnotationItem) {
        self.snapshot();
        self.doc.items.push(item);
    }

    pub fn set_crop(&mut self, crop: Option<CropRect>) {
        let next = crop.and_then(CropRect::normalized).filter(|c| !c.is_full());
        if self.doc.crop == next {
            return;
        }
        self.snapshot();
        self.doc.crop = next;
    }

    pub fn rotate_cw(&mut self) {
        self.snapshot();
        self.doc.rotation = self.doc.rotation.rotate_cw();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else { return false };
        self.redo_stack.push(std::mem::replace(&mut self.doc, prev));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else { return false };
        self.undo_stack.push(std::mem::replace(&mut self.doc, next));
        true
    }

    pub fn can_undo(&self) -> bool { !self.undo_stack.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo_stack.is_empty() }
    pub fn is_dirty(&self) -> bool { !self.doc.is_empty() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaBuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaBuffer {
    pub fn new(width: u32, height: u32, fill: RgbaColor) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        let mut pixels = Vec::with_capacity(count.saturating_mul(4));
        for _ in 0..count {
            pixels.extend_from_slice(&[fill.r, fill.g, fill.b, fill.a]);
        }
        Self { width, height, pixels }
    }

    pub fn from_raw(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        (width > 0 && height > 0 && pixels.len() == expected).then_some(Self { width, height, pixels })
    }

    pub fn get_pixel(&self, x: u32, y: u32) -> RgbaColor {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        RgbaColor::rgba(self.pixels[idx], self.pixels[idx + 1], self.pixels[idx + 2], self.pixels[idx + 3])
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, c: RgbaColor) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.pixels[idx..idx + 4].copy_from_slice(&[c.r, c.g, c.b, c.a]);
    }

    pub fn blend_pixel(&mut self, x: i32, y: i32, color: RgbaColor, coverage: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let sa = (f32::from(color.a) / 255.) * coverage.clamp(0., 1.);
        if sa <= 1e-4 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let da = f32::from(self.pixels[idx + 3]) / 255.;
        let out_a = sa + da * (1. - sa);
        if out_a <= 1e-5 {
            self.pixels[idx..idx + 4].fill(0);
            return;
        }
        let blend = |s: u8, d: u8| {
            let sf = f32::from(s) / 255.;
            let df = f32::from(d) / 255.;
            (((sf * sa + df * da * (1. - sa)) / out_a).clamp(0., 1.) * 255.).round() as u8
        };
        self.pixels[idx] = blend(color.r, self.pixels[idx]);
        self.pixels[idx + 1] = blend(color.g, self.pixels[idx + 1]);
        self.pixels[idx + 2] = blend(color.b, self.pixels[idx + 2]);
        self.pixels[idx + 3] = (out_a.clamp(0., 1.) * 255.).round() as u8;
    }

    pub fn crop(&self, rect: CropRect) -> Self {
        let Some(r) = rect.normalized() else { return self.clone() };
        if r.is_full() || self.width == 0 || self.height == 0 {
            return self.clone();
        }
        let x0 = ((r.left * self.width as f32).floor() as u32).min(self.width.saturating_sub(1));
        let y0 = ((r.top * self.height as f32).floor() as u32).min(self.height.saturating_sub(1));
        let x1 = ((r.right * self.width as f32).ceil() as u32).clamp(x0 + 1, self.width);
        let y1 = ((r.bottom * self.height as f32).ceil() as u32).clamp(y0 + 1, self.height);
        let (cw, ch) = (x1 - x0, y1 - y0);
        let mut pixels = Vec::with_capacity((cw as usize) * (ch as usize) * 4);
        for y in y0..y1 {
            let start = ((y as usize) * (self.width as usize) + (x0 as usize)) * 4;
            pixels.extend_from_slice(&self.pixels[start..start + (cw as usize) * 4]);
        }
        Self { width: cw, height: ch, pixels }
    }

    pub fn rotate(&self, rot: Rotation) -> Self {
        if rot == Rotation::Deg0 {
            return self.clone();
        }
        let (ow, oh) = match rot {
            Rotation::Deg90 | Rotation::Deg270 => (self.height, self.width),
            _ => (self.width, self.height),
        };
        let mut out = Self::new(ow, oh, RgbaColor::rgba(0, 0, 0, 0));
        for y in 0..self.height {
            for x in 0..self.width {
                let (nx, ny) = match rot {
                    Rotation::Deg90 => (self.height - 1 - y, x),
                    Rotation::Deg180 => (self.width - 1 - x, self.height - 1 - y),
                    Rotation::Deg270 => (y, self.width - 1 - x),
                    Rotation::Deg0 => (x, y),
                };
                out.set_pixel(nx, ny, self.get_pixel(x, y));
            }
        }
        out
    }
}

fn scaled_stroke(width: f32, img_w: u32, img_h: u32) -> f32 {
    let ref_dim = (img_w.max(img_h) as f32).max(1.);
    (width.max(1.) * (ref_dim / 800.).clamp(0.5, 6.)).max(1.)
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (vx, vy) = (bx - ax, by - ay);
    let len2 = vx * vx + vy * vy;
    if len2 <= 1e-6 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * vx + (py - ay) * vy) / len2).clamp(0., 1.);
    (px - (ax + t * vx)).hypot(py - (ay + t * vy))
}

fn draw_capsule(buf: &mut RgbaBuffer, ax: f32, ay: f32, bx: f32, by: f32, radius: f32, color: RgbaColor) {
    let pad = radius.ceil() as i32 + 2;
    let min_x = (ax.min(bx).floor() as i32 - pad).max(0);
    let max_x = (ax.max(bx).ceil() as i32 + pad).min(buf.width as i32 - 1);
    let min_y = (ay.min(by).floor() as i32 - pad).max(0);
    let max_y = (ay.max(by).ceil() as i32 + pad).min(buf.height as i32 - 1);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let cov = (radius + 0.5 - dist_to_segment(x as f32 + 0.5, y as f32 + 0.5, ax, ay, bx, by)).clamp(0., 1.);
            if cov > 0. {
                buf.blend_pixel(x, y, color, cov);
            }
        }
    }
}

fn fill_triangle(buf: &mut RgbaBuffer, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: RgbaColor) {
    let min_x = (a.0.min(b.0).min(c.0).floor() as i32 - 1).max(0);
    let max_x = (a.0.max(b.0).max(c.0).ceil() as i32 + 1).min(buf.width as i32 - 1);
    let min_y = (a.1.min(b.1).min(c.1).floor() as i32 - 1).max(0);
    let max_y = (a.1.max(b.1).max(c.1).ceil() as i32 + 1).min(buf.height as i32 - 1);
    let edge = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| (r.0 - p.0) * (q.1 - p.1) - (r.1 - p.1) * (q.0 - p.0);
    let area = edge(a, b, c);
    if area.abs() <= 1e-4 {
        return;
    }
    let sign = if area > 0. { 1. } else { -1. };
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            if edge(b, c, p) * sign >= 0. && edge(c, a, p) * sign >= 0. && edge(a, b, p) * sign >= 0. {
                buf.blend_pixel(x, y, color, 1.);
            } else {
                let d = dist_to_segment(p.0, p.1, a.0, a.1, b.0, b.1)
                    .min(dist_to_segment(p.0, p.1, b.0, b.1, c.0, c.1))
                    .min(dist_to_segment(p.0, p.1, c.0, c.1, a.0, a.1));
                if d < 0.75 {
                    buf.blend_pixel(x, y, color, (0.75 - d) / 0.75);
                }
            }
        }
    }
}

fn draw_rect_item(buf: &mut RgbaBuffer, a: (f32, f32), b: (f32, f32), stroke: f32, color: RgbaColor, filled: bool) {
    let (l, r) = (a.0.min(b.0), a.0.max(b.0));
    let (t, bt) = (a.1.min(b.1), a.1.max(b.1));
    if filled {
        let fill_color = RgbaColor::rgba(color.r, color.g, color.b, (u16::from(color.a) * 64 / 255) as u8);
        let (x0, x1) = ((l.floor() as i32).max(0), (r.ceil() as i32).min(buf.width as i32 - 1));
        let (y0, y1) = ((t.floor() as i32).max(0), (bt.ceil() as i32).min(buf.height as i32 - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                buf.blend_pixel(x, y, fill_color, 1.);
            }
        }
    }
    let rad = (stroke / 2.).max(0.5);
    for (ax, ay, bx, by) in [(l, t, r, t), (r, t, r, bt), (r, bt, l, bt), (l, bt, l, t)] {
        draw_capsule(buf, ax, ay, bx, by, rad, color);
    }
}

fn draw_ellipse_item(buf: &mut RgbaBuffer, a: (f32, f32), b: (f32, f32), stroke: f32, color: RgbaColor, filled: bool) {
    let (cx, cy) = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    let rx = ((b.0 - a.0).abs() * 0.5).max(1.);
    let ry = ((b.1 - a.1).abs() * 0.5).max(1.);
    let half = (stroke * 0.5).max(0.75);
    let pad = half.ceil() as i32 + 2;
    let x0 = ((cx - rx).floor() as i32 - pad).max(0);
    let x1 = ((cx + rx).ceil() as i32 + pad).min(buf.width as i32 - 1);
    let y0 = ((cy - ry).floor() as i32 - pad).max(0);
    let y1 = ((cy + ry).ceil() as i32 + pad).min(buf.height as i32 - 1);
    let fill_color = RgbaColor::rgba(color.r, color.g, color.b, (u16::from(color.a) * 64 / 255) as u8);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let f = (dx / rx).powi(2) + (dy / ry).powi(2) - 1.;
            let dist = f.abs() / (2. * dx / (rx * rx)).hypot(2. * dy / (ry * ry)).max(1e-5);
            if filled && f < 0. && dist > half {
                buf.blend_pixel(x, y, fill_color, 1.);
            }
            let cov = (half + 0.5 - dist).clamp(0., 1.);
            if cov > 0. {
                buf.blend_pixel(x, y, color, cov);
            }
        }
    }
}

pub fn render_annotated_image(base: &RgbaBuffer, doc: &AnnotationDoc) -> RgbaBuffer {
    let mut out = base.clone();
    if out.width == 0 || out.height == 0 {
        return out;
    }
    let (w, h) = (out.width, out.height);
    for item in &doc.items {
        match item {
            AnnotationItem::Stroke { points, color, width } => {
                let rad = (scaled_stroke(*width, w, h) * 0.5).max(0.5);
                if points.len() == 1 {
                    let p = points[0].to_px(w, h);
                    draw_capsule(&mut out, p.0, p.1, p.0, p.1, rad, *color);
                } else {
                    for seg in points.windows(2) {
                        let (a, b) = (seg[0].to_px(w, h), seg[1].to_px(w, h));
                        draw_capsule(&mut out, a.0, a.1, b.0, b.1, rad, *color);
                    }
                }
            }
            AnnotationItem::Arrow { start, end, color, width } => {
                let sw = scaled_stroke(*width, w, h);
                let rad = (sw * 0.5).max(0.5);
                let (a, b) = (start.to_px(w, h), end.to_px(w, h));
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let len = dx.hypot(dy);
                if len <= 1e-3 {
                    draw_capsule(&mut out, a.0, a.1, a.0, a.1, rad, *color);
                    continue;
                }
                let (ux, uy) = (dx / len, dy / len);
                let head_len = (sw * 4.0).max(10.).min(len * 0.6);
                let head_w = head_len * 0.55;
                let base_pt = (b.0 - ux * head_len, b.1 - uy * head_len);
                let left = (base_pt.0 - uy * head_w, base_pt.1 + ux * head_w);
                let right = (base_pt.0 + uy * head_w, base_pt.1 - ux * head_w);
                draw_capsule(&mut out, a.0, a.1, base_pt.0, base_pt.1, rad, *color);
                fill_triangle(&mut out, b, left, right, *color);
            }
            AnnotationItem::Rect { start, end, color, width, filled } => {
                draw_rect_item(&mut out, start.to_px(w, h), end.to_px(w, h), scaled_stroke(*width, w, h), *color, *filled);
            }
            AnnotationItem::Ellipse { start, end, color, width, filled } => {
                draw_ellipse_item(&mut out, start.to_px(w, h), end.to_px(w, h), scaled_stroke(*width, w, h), *color, *filled);
            }
            AnnotationItem::TextLabel { .. } => {}
        }
    }
    if let Some(crop) = doc.crop {
        out = out.crop(crop);
    }
    if doc.rotation != Rotation::Deg0 {
        out = out.rotate(doc.rotation);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Png,
    Jpeg,
}

pub fn format_from_path(path: &Path) -> OutputFormat {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg") => OutputFormat::Jpeg,
        _ => OutputFormat::Png,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageReference {
    pub doc_rel_path: String,
    pub doc_abs_path: PathBuf,
    pub doc_title: String,
    pub match_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceScan {
    pub asset_rel_path: String,
    pub references: Vec<ImageReference>,
    pub fingerprint: String,
    pub locked_docs: Vec<String>,
    pub encrypted_docs_in_vault: usize,
}

fn is_scannable_doc(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdown" | "mdx" | "xml" | "excalidraw"))
}

fn walk_vault_docs(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = crate::vfs::read_dir(dir) else { return };
    let entries: Vec<_> = rd.flatten().collect();
    let names: Vec<String> = entries.iter().filter_map(|e| e.file_name().to_str().map(str::to_string)).collect();
    let parent = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    for e in entries {
        let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
        let Ok(t) = e.file_type() else { continue };
        if t.fs_is_dir() {
            if !name.starts_with('.') && !crate::shown::skips_folder(&e.path(), &name, parent, &names) {
                walk_vault_docs(root, &e.path(), out);
            }
        } else if t.fs_is_file() && is_scannable_doc(&name) && let Ok(rel) = e.path().strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn decoded_doc_text(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'&' => {
                let tail = &b[i..];
                if let Some((skip, ch)) = [
                    (&b"&lt;"[..], b'<'),
                    (&b"&gt;"[..], b'>'),
                    (&b"&quot;"[..], b'"'),
                    (&b"&#39;"[..], b'\''),
                    (&b"&amp;"[..], b'&'),
                ]
                .into_iter()
                .find(|(pat, _)| tail.starts_with(pat))
                {
                    out.push(ch);
                    i += skip.len();
                    continue;
                }
                out.push(b'&');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                if let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16)) {
                    out.push(((h as u8) << 4) | l as u8);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b'\\' if b.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                out.push(b[i + 1]);
                i += 2;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_left_boundary(bytes: &[u8], start: usize) -> bool {
    start == 0
        || matches!(
            bytes[start - 1],
            b'/' | b'\\' | b'"' | b'\'' | b'(' | b'[' | b'<' | b'=' | b':' | b' ' | b'\t' | b'\r' | b'\n' | b'?'
        )
}

fn is_right_boundary(bytes: &[u8], end: usize) -> bool {
    end >= bytes.len()
        || matches!(
            bytes[end],
            b'"' | b'\'' | b')' | b']' | b'>' | b'|' | b'#' | b'?' | b'&' | b' ' | b'\t' | b'\r' | b'\n' | b',' | b';' | b'}'
        )
}

fn parent_matches(bytes: &[u8], start: usize, expected_parent: Option<&str>) -> bool {
    let Some(expected) = expected_parent.filter(|p| !p.is_empty()) else { return true };
    if start == 0 || !matches!(bytes[start - 1], b'/' | b'\\') {
        return true;
    }
    let prefix = &bytes[..start - 1];
    let mut seg_start = prefix.len();
    while seg_start > 0 {
        if matches!(
            prefix[seg_start - 1],
            b'/' | b'\\' | b'"' | b'\'' | b'(' | b'[' | b'<' | b'=' | b':' | b' ' | b'\t' | b'\r' | b'\n'
        ) {
            break;
        }
        seg_start -= 1;
    }
    let seg = std::str::from_utf8(&prefix[seg_start..]).unwrap_or("");
    if seg.is_empty() || seg == "." || seg == ".." {
        return true;
    }
    let exp_last = expected.rsplit(['/', '\\']).next().unwrap_or(expected);
    seg.eq_ignore_ascii_case(exp_last) || decoded_doc_text(seg).eq_ignore_ascii_case(exp_last)
}

fn count_bounded(haystack: &str, needle: &str, expected_parent: Option<&str>) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let bytes = haystack.as_bytes();
    let (mut pos, mut count) = (0usize, 0usize);
    while pos < haystack.len() {
        let Some(rel) = haystack[pos..].find(needle) else { break };
        let start = pos + rel;
        let end = start + needle.len();
        if is_left_boundary(bytes, start) && is_right_boundary(bytes, end) && parent_matches(bytes, start, expected_parent) {
            count += 1;
            pos = end;
        } else {
            pos = start + 1;
            while pos < haystack.len() && !haystack.is_char_boundary(pos) {
                pos += 1;
            }
        }
    }
    count
}

fn count_asset_matches(text: &str, norm_rel: &str, file_name: &str, ext: Option<&str>) -> usize {
    if file_name.is_empty() {
        return 0;
    }
    let bytes = text.as_bytes();
    let has_direct = text.contains(file_name);
    let has_pct = bytes.contains(&b'%');
    let has_esc = bytes.contains(&b'&') || bytes.contains(&b'\\');
    if !has_direct {
        if !has_pct && !has_esc {
            return 0;
        }
        if !has_pct && let Some(e) = ext && !text.contains(e) {
            return 0;
        }
    }
    let expected_parent = Path::new(norm_rel).parent().and_then(|p| p.to_str()).filter(|p| !p.is_empty());
    let mut hits = if has_direct {
        let rel_hits = if !norm_rel.is_empty() { count_bounded(text, norm_rel, None) } else { 0 };
        rel_hits.max(count_bounded(text, file_name, expected_parent))
    } else {
        0
    };
    if has_pct || has_esc {
        let loose = decoded_doc_text(text);
        if loose.contains(file_name) {
            let loose_rel = if !norm_rel.is_empty() { count_bounded(&loose, norm_rel, None) } else { 0 };
            hits = hits.max(loose_rel).max(count_bounded(&loose, file_name, expected_parent));
        }
    }
    hits
}

pub fn scan_image_references(vault_root: &Path, asset_rel_path: &str) -> ReferenceScan {
    let norm_asset = asset_rel_path.replace('\\', "/").trim_start_matches("./").to_string();
    let file_name = Path::new(&norm_asset).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let ext = Path::new(&file_name)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric()));
    let mut docs = vec![];
    walk_vault_docs(vault_root, vault_root, &mut docs);
    docs.sort();
    let mut references = vec![];
    let mut locked_docs = vec![];
    let mut encrypted_docs_in_vault = 0usize;
    let mut hasher = Sha256::new();
    hasher.update(norm_asset.as_bytes());
    hasher.update([0]);
    hasher.update((docs.len() as u64).to_le_bytes());
    for rel in docs {
        let abs = vault_root.join(&rel);
        let Ok(bytes) = crate::vfs::read(&abs) else { continue };
        if crate::doc_crypto::is_encrypted_bytes(&bytes) {
            encrypted_docs_in_vault += 1;
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let count = count_asset_matches(&text, &norm_asset, &file_name, ext);
        if count > 0 {
            if crate::lock::lock_flag(&abs) {
                locked_docs.push(rel.clone());
            }
            let doc_title = Path::new(&rel).file_stem().and_then(|s| s.to_str()).unwrap_or(&rel).to_string();
            hasher.update(rel.as_bytes());
            hasher.update([0]);
            hasher.update((count as u64).to_le_bytes());
            hasher.update(Sha256::digest(&bytes));
            references.push(ImageReference { doc_rel_path: rel, doc_abs_path: abs, doc_title, match_count: count });
        }
    }
    let digest = hasher.finalize();
    let fingerprint = digest.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>();
    ReferenceScan { asset_rel_path: norm_asset, references, fingerprint, locked_docs, encrypted_docs_in_vault }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveCopyResult {
    pub new_abs_path: PathBuf,
    pub new_rel_path: String,
}

fn next_annotated_sibling(original_abs_path: &Path) -> Result<PathBuf> {
    let parent = original_abs_path.parent().ok_or_else(|| anyhow!("Image path has no parent directory"))?;
    let stem = original_abs_path.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("image");
    let ext = match format_from_path(original_abs_path) {
        OutputFormat::Jpeg => match original_abs_path.extension().and_then(|e| e.to_str()) {
            Some(e) if e.eq_ignore_ascii_case("jpeg") => "jpeg",
            _ => "jpg",
        },
        OutputFormat::Png => "png",
    };
    for n in 1usize.. {
        let name = if n == 1 { format!("{stem}-annotated.{ext}") } else { format!("{stem}-annotated-{n}.{ext}") };
        let candidate = parent.join(name);
        if !candidate.fs_exists() {
            return Ok(candidate);
        }
    }
    unreachable!()
}

fn rel_to_vault(vault_root: &Path, path: &Path) -> String {
    path.strip_prefix(vault_root)
        .ok()
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| path.to_string_lossy().replace('\\', "/"))
}

pub fn save_annotated_copy(vault_root: &Path, original_abs_path: &Path, encoded_bytes: &[u8]) -> Result<SaveCopyResult> {
    if encoded_bytes.is_empty() {
        bail!("Encoded image bytes are empty");
    }
    let dest = next_annotated_sibling(original_abs_path)?;
    if let Some(p) = dest.parent() {
        crate::vfs::create_dir_all(p)?;
    }
    crate::store::write_atomic(&dest, encoded_bytes).context("Failed to write annotated copy")?;
    Ok(SaveCopyResult { new_rel_path: rel_to_vault(vault_root, &dest), new_abs_path: dest })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverwriteAllError {
    ConcurrentChange { expected: Box<ReferenceScan>, actual: Box<ReferenceScan> },
    Io(String),
}

impl std::fmt::Display for OverwriteAllError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ConcurrentChange { expected, actual } => write!(
                f,
                "Image references changed concurrently (expected {} ref(s), found {})",
                expected.references.len(),
                actual.references.len()
            ),
            Self::Io(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for OverwriteAllError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverwriteAllResult {
    pub overwritten_path: PathBuf,
    pub trash_backup_path: PathBuf,
    pub affected_references: Vec<ImageReference>,
}

fn backup_image_to_trash(vault_root: &Path, original_abs_path: &Path) -> Result<PathBuf> {
    let orig_bytes = crate::vfs::read(original_abs_path).context("Failed to read original image for Trash backup")?;
    let trash_dir = vault_root.join(".ohmynote").join("trash").join("image-backups");
    crate::vfs::create_dir_all(&trash_dir).context("Failed to create Trash backup folder")?;
    let name = original_abs_path.file_name().and_then(|n| n.to_str()).unwrap_or("image.png");
    let ts = crate::time::now_ms();
    let backup_path = (0usize..)
        .map(|n| {
            if n == 0 {
                trash_dir.join(format!("{ts}-{name}"))
            } else {
                trash_dir.join(format!("{ts}-{n}-{name}"))
            }
        })
        .find(|p| !p.fs_exists())
        .unwrap();
    crate::store::write_atomic(&backup_path, &orig_bytes).context("Failed to write Trash backup")?;
    let meta = crate::vfs::metadata(&backup_path).context("Failed to verify Trash backup")?;
    if meta.len() != orig_bytes.len() as u64 {
        bail!("Trash backup size mismatch");
    }
    Ok(backup_path)
}

pub fn overwrite_all_references(
    vault_root: &Path,
    original_abs_path: &Path,
    expected_scan: &ReferenceScan,
    encoded_bytes: &[u8],
) -> std::result::Result<OverwriteAllResult, OverwriteAllError> {
    if encoded_bytes.is_empty() {
        return Err(OverwriteAllError::Io("Encoded image bytes are empty".into()));
    }
    if crate::lock::lock_flag(original_abs_path) {
        return Err(OverwriteAllError::Io("Target image file is locked".into()));
    }
    let actual = scan_image_references(vault_root, &expected_scan.asset_rel_path);
    if !actual.locked_docs.is_empty() {
        return Err(OverwriteAllError::Io(format!(
            "Cannot overwrite image referenced by locked document(s): {}",
            actual.locked_docs.join(", ")
        )));
    }
    if actual.fingerprint != expected_scan.fingerprint || actual.references != expected_scan.references {
        return Err(OverwriteAllError::ConcurrentChange {
            expected: Box::new(expected_scan.clone()),
            actual: Box::new(actual),
        });
    }
    let trash_backup_path = backup_image_to_trash(vault_root, original_abs_path)
        .map_err(|e| OverwriteAllError::Io(e.to_string()))?;
    crate::store::write_atomic(original_abs_path, encoded_bytes)
        .map_err(|e| OverwriteAllError::Io(format!("Failed to overwrite image: {e}")))?;
    Ok(OverwriteAllResult {
        overwritten_path: original_abs_path.to_path_buf(),
        trash_backup_path,
        affected_references: actual.references,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_undo_redo_crop_and_rotation() {
        let mut s = AnnotationSession::new();
        assert!(!s.is_dirty() && !s.can_undo() && !s.can_redo());
        s.push_item(AnnotationItem::Stroke {
            points: vec![NormPoint::new(0.1, 0.1), NormPoint::new(0.9, 0.9)],
            color: RgbaColor::RED,
            width: 4.,
        });
        s.set_crop(CropRect::from_points(NormPoint::new(0.1, 0.1), NormPoint::new(0.8, 0.8)));
        s.rotate_cw();
        assert!(s.is_dirty() && s.doc.rotation == Rotation::Deg90 && s.doc.crop.is_some());
        assert!(s.undo() && s.doc.rotation == Rotation::Deg0);
        assert!(s.undo() && s.doc.crop.is_none());
        assert!(s.redo() && s.doc.crop.is_some());
        assert!(s.redo() && s.doc.rotation == Rotation::Deg90);
        let p = NormPoint::new(0.25, 0.7);
        for rot in [Rotation::Deg0, Rotation::Deg90, Rotation::Deg180, Rotation::Deg270] {
            let back = rot.inv_rotate_norm(rot.rotate_norm(p));
            assert!((back.x - p.x).abs() < 1e-5 && (back.y - p.y).abs() < 1e-5, "{rot:?}");
        }
    }

    #[test]
    fn compositing_shapes_crop_and_rotation_work() {
        let base = RgbaBuffer::new(120, 80, RgbaColor::WHITE);
        let mut s = AnnotationSession::new();
        s.push_item(AnnotationItem::Stroke {
            points: vec![NormPoint::new(0.1, 0.2), NormPoint::new(0.5, 0.2)],
            color: RgbaColor::RED,
            width: 6.,
        });
        s.push_item(AnnotationItem::Arrow {
            start: NormPoint::new(0.2, 0.5),
            end: NormPoint::new(0.8, 0.5),
            color: RgbaColor::BLUE,
            width: 5.,
        });
        s.push_item(AnnotationItem::Rect {
            start: NormPoint::new(0.1, 0.6),
            end: NormPoint::new(0.4, 0.9),
            color: RgbaColor::GREEN,
            width: 3.,
            filled: true,
        });
        s.push_item(AnnotationItem::Ellipse {
            start: NormPoint::new(0.55, 0.6),
            end: NormPoint::new(0.9, 0.9),
            color: RgbaColor::PURPLE,
            width: 3.,
            filled: false,
        });
        let rendered = render_annotated_image(&base, &s.doc);
        assert_eq!((rendered.width, rendered.height), (120, 80));
        assert_ne!(rendered.pixels, base.pixels);

        s.set_crop(CropRect::from_points(NormPoint::new(0.0, 0.0), NormPoint::new(0.5, 0.5)));
        s.rotate_cw();
        let cropped_rot = render_annotated_image(&base, &s.doc);
        assert_eq!((cropped_rot.width, cropped_rot.height), (40, 60));
    }

    #[test]
    fn vault_reference_scan_and_save_strategies() {
        let root = crate::vfs::TestDir::new("omn-img-annotate");
        let r = root.path();
        std::fs::create_dir_all(r.join(".assets")).unwrap();
        std::fs::create_dir_all(r.join("notes")).unwrap();
        std::fs::create_dir_all(r.join("boards")).unwrap();
        std::fs::create_dir_all(r.join(".ohmynote/trash")).unwrap();

        let orig_bytes = b"\x89PNG\r\n\x1a\noriginal-image-bytes".to_vec();
        let orig_path = r.join(".assets/diagram 1.png");
        std::fs::write(&orig_path, &orig_bytes).unwrap();

        std::fs::write(r.join("notes/a.md"), "# A\n\n![](../.assets/diagram%201.png)\n").unwrap();
        std::fs::write(r.join("notes/b.xml"), "<title>B</title>\n<img src=\".assets/diagram 1.png\"/>\n").unwrap();
        std::fs::write(r.join("boards/c.excalidraw"), r#"{"files":{"f1":{"path":".assets/diagram 1.png"}}}"#).unwrap();
        std::fs::write(r.join(".ohmynote/trash/ignored.md"), "![](.assets/diagram%201.png)").unwrap();

        let scan = scan_image_references(r, ".assets/diagram 1.png");
        let rels: Vec<&str> = scan.references.iter().map(|rf| rf.doc_rel_path.as_str()).collect();
        assert_eq!(rels, vec!["boards/c.excalidraw", "notes/a.md", "notes/b.xml"]);

        let new_bytes = b"\x89PNG\r\n\x1a\nupdated-image-bytes".to_vec();
        let copy = save_annotated_copy(r, &orig_path, &new_bytes).unwrap();
        assert!(copy.new_abs_path.exists());
        assert_eq!(std::fs::read(&orig_path).unwrap(), orig_bytes);
        assert_eq!(std::fs::read(&copy.new_abs_path).unwrap(), new_bytes);

        std::fs::write(r.join("notes/a.md"), "# A\n\n![](../.assets/diagram%201-annotated.png)\n").unwrap();
        let stale = overwrite_all_references(r, &orig_path, &scan, &new_bytes);
        assert!(matches!(stale, Err(OverwriteAllError::ConcurrentChange { .. })));
        assert_eq!(std::fs::read(&orig_path).unwrap(), orig_bytes);

        let fresh_scan = scan_image_references(r, ".assets/diagram 1.png");
        assert_eq!(fresh_scan.references.len(), 2);
        let all = overwrite_all_references(r, &orig_path, &fresh_scan, &new_bytes).unwrap();
        assert!(all.trash_backup_path.exists());
        assert_eq!(std::fs::read(&all.trash_backup_path).unwrap(), orig_bytes);
        assert_eq!(std::fs::read(&orig_path).unwrap(), new_bytes);
        assert_eq!(all.affected_references.len(), 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reference_scan_respects_path_and_token_boundaries() {
        let root = crate::vfs::TestDir::new("omn-img-boundaries");
        let r = root.path();
        std::fs::create_dir_all(r.join(".assets")).unwrap();
        std::fs::create_dir_all(r.join("other")).unwrap();

        std::fs::write(r.join(".assets/1.png"), b"\x89PNG\r\n\x1a\n1").unwrap();
        std::fs::write(
            r.join("note.md"),
            "![](.assets/1.png)\n![](.assets/11.png)\n![](.assets/fig1.png)\n![](.assets/1.png.bak)\n![](other/1.png)\n![[1.png]]\n",
        )
        .unwrap();
        std::fs::write(r.join("unrelated.md"), "![](.assets/11.png)\n![](.assets/fig1.png)\n![](other/1.png)\n").unwrap();

        let scan = scan_image_references(r, ".assets/1.png");
        assert_eq!(scan.references.len(), 1, "{:?}", scan.references);
        assert_eq!(scan.references[0].doc_rel_path, "note.md");
        assert_eq!(scan.references[0].match_count, 2);

        let _ = std::fs::remove_dir_all(&root);
    }
}
