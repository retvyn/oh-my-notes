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
        Self::RED,
        Self::ORANGE,
        Self::YELLOW,
        Self::GREEN,
        Self::BLUE,
        Self::PURPLE,
        Self::WHITE,
        Self::BLACK,
    ];

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().trim_start_matches('#');
        match s.len() {
            6 => Some(Self::rgb(
                u8::from_str_radix(&s[0..2], 16).ok()?,
                u8::from_str_radix(&s[2..4], 16).ok()?,
                u8::from_str_radix(&s[4..6], 16).ok()?,
            )),
            8 => Some(Self::rgba(
                u8::from_str_radix(&s[0..2], 16).ok()?,
                u8::from_str_radix(&s[2..4], 16).ok()?,
                u8::from_str_radix(&s[4..6], 16).ok()?,
                u8::from_str_radix(&s[6..8], 16).ok()?,
            )),
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }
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
    pub const FULL: Self = Self { left: 0., top: 0., right: 1., bottom: 1. };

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

    pub fn rotate_ccw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg270,
            Self::Deg90 => Self::Deg0,
            Self::Deg180 => Self::Deg90,
            Self::Deg270 => Self::Deg180,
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
    Stroke {
        points: Vec<NormPoint>,
        color: RgbaColor,
        width: f32,
    },
    Arrow {
        start: NormPoint,
        end: NormPoint,
        color: RgbaColor,
        width: f32,
    },
    Rect {
        start: NormPoint,
        end: NormPoint,
        color: RgbaColor,
        width: f32,
        filled: bool,
    },
    Ellipse {
        start: NormPoint,
        end: NormPoint,
        color: RgbaColor,
        width: f32,
        filled: bool,
    },
    TextLabel {
        pos: NormPoint,
        text: String,
        color: RgbaColor,
        bg_color: Option<RgbaColor>,
        font_scale: f32,
    },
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
    fn default() -> Self {
        Self::new()
    }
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

    pub fn rotate_ccw(&mut self) {
        self.snapshot();
        self.doc.rotation = self.doc.rotation.rotate_ccw();
    }

    pub fn clear(&mut self) {
        if self.doc.is_empty() {
            return;
        }
        self.snapshot();
        self.doc = AnnotationDoc::default();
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

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn is_dirty(&self) -> bool {
        !self.doc.is_empty()
    }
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
        RgbaColor::rgba(
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        )
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, c: RgbaColor) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.pixels[idx] = c.r;
        self.pixels[idx + 1] = c.g;
        self.pixels[idx + 2] = c.b;
        self.pixels[idx + 3] = c.a;
    }

    pub fn blend_pixel(&mut self, x: i32, y: i32, color: RgbaColor, coverage: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let cov = coverage.clamp(0., 1.);
        let sa = (f32::from(color.a) / 255.) * cov;
        if sa <= 1e-4 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let dr = f32::from(self.pixels[idx]) / 255.;
        let dg = f32::from(self.pixels[idx + 1]) / 255.;
        let db = f32::from(self.pixels[idx + 2]) / 255.;
        let da = f32::from(self.pixels[idx + 3]) / 255.;
        let sr = f32::from(color.r) / 255.;
        let sg = f32::from(color.g) / 255.;
        let sb = f32::from(color.b) / 255.;
        let out_a = sa + da * (1. - sa);
        if out_a <= 1e-5 {
            self.pixels[idx..idx + 4].fill(0);
            return;
        }
        let blend = |s: f32, d: f32| (((s * sa + d * da * (1. - sa)) / out_a).clamp(0., 1.) * 255.).round() as u8;
        self.pixels[idx] = blend(sr, dr);
        self.pixels[idx + 1] = blend(sg, dg);
        self.pixels[idx + 2] = blend(sb, db);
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
        let cw = x1 - x0;
        let ch = y1 - y0;
        let mut pixels = Vec::with_capacity((cw as usize) * (ch as usize) * 4);
        for y in y0..y1 {
            let start = ((y as usize) * (self.width as usize) + (x0 as usize)) * 4;
            let end = start + (cw as usize) * 4;
            pixels.extend_from_slice(&self.pixels[start..end]);
        }
        Self { width: cw, height: ch, pixels }
    }

    pub fn rotate(&self, rot: Rotation) -> Self {
        match rot {
            Rotation::Deg0 => self.clone(),
            Rotation::Deg90 => {
                let mut out = Self::new(self.height, self.width, RgbaColor::rgba(0, 0, 0, 0));
                for y in 0..self.height {
                    for x in 0..self.width {
                        out.set_pixel(self.height - 1 - y, x, self.get_pixel(x, y));
                    }
                }
                out
            }
            Rotation::Deg180 => {
                let mut out = Self::new(self.width, self.height, RgbaColor::rgba(0, 0, 0, 0));
                for y in 0..self.height {
                    for x in 0..self.width {
                        out.set_pixel(self.width - 1 - x, self.height - 1 - y, self.get_pixel(x, y));
                    }
                }
                out
            }
            Rotation::Deg270 => {
                let mut out = Self::new(self.height, self.width, RgbaColor::rgba(0, 0, 0, 0));
                for y in 0..self.height {
                    for x in 0..self.width {
                        out.set_pixel(y, self.width - 1 - x, self.get_pixel(x, y));
                    }
                }
                out
            }
        }
    }
}

fn scaled_stroke(width: f32, img_w: u32, img_h: u32) -> f32 {
    let ref_dim = (img_w.max(img_h) as f32).max(1.);
    (width.max(1.) * (ref_dim / 800.).clamp(0.5, 6.)).max(1.)
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let len2 = vx * vx + vy * vy;
    if len2 <= 1e-6 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * vx + (py - ay) * vy) / len2).clamp(0., 1.);
    let cx = ax + t * vx;
    let cy = ay + t * vy;
    (px - cx).hypot(py - cy)
}

fn draw_capsule(buf: &mut RgbaBuffer, ax: f32, ay: f32, bx: f32, by: f32, radius: f32, color: RgbaColor) {
    let pad = radius.ceil() as i32 + 2;
    let min_x = (ax.min(bx).floor() as i32 - pad).max(0);
    let max_x = (ax.max(bx).ceil() as i32 + pad).min(buf.width as i32 - 1);
    let min_y = (ay.min(by).floor() as i32 - pad).max(0);
    let max_y = (ay.max(by).ceil() as i32 + pad).min(buf.height as i32 - 1);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let d = dist_to_segment(x as f32 + 0.5, y as f32 + 0.5, ax, ay, bx, by);
            let cov = (radius + 0.5 - d).clamp(0., 1.);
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
            let w0 = edge(b, c, p) * sign;
            let w1 = edge(c, a, p) * sign;
            let w2 = edge(a, b, p) * sign;
            if w0 >= 0. && w1 >= 0. && w2 >= 0. {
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
        let x0 = (l.floor() as i32).max(0);
        let x1 = (r.ceil() as i32).min(buf.width as i32 - 1);
        let y0 = (t.floor() as i32).max(0);
        let y1 = (bt.ceil() as i32).min(buf.height as i32 - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                buf.blend_pixel(x, y, fill_color, 1.);
            }
        }
    }
    let rad = (stroke / 2.).max(0.5);
    draw_capsule(buf, l, t, r, t, rad, color);
    draw_capsule(buf, r, t, r, bt, rad, color);
    draw_capsule(buf, r, bt, l, bt, rad, color);
    draw_capsule(buf, l, bt, l, t, rad, color);
}

fn draw_ellipse_item(buf: &mut RgbaBuffer, a: (f32, f32), b: (f32, f32), stroke: f32, color: RgbaColor, filled: bool) {
    let cx = (a.0 + b.0) * 0.5;
    let cy = (a.1 + b.1) * 0.5;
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
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let nx = dx / rx;
            let ny = dy / ry;
            let f = nx * nx + ny * ny - 1.;
            let gx = 2. * dx / (rx * rx);
            let gy = 2. * dy / (ry * ry);
            let grad = gx.hypot(gy).max(1e-5);
            let dist = f.abs() / grad;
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

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00100, 0b01000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        ' ' => [0; 7],
        _ => [0b11111, 0b10001, 0b10101, 0b10101, 0b10101, 0b10001, 0b11111],
    }
}

fn draw_text_label(buf: &mut RgbaBuffer, pos: (f32, f32), text: &str, color: RgbaColor, bg_color: Option<RgbaColor>, font_scale: f32) {
    let clean = text.trim();
    if clean.is_empty() {
        return;
    }
    let scale = (font_scale.clamp(0.5, 8.) * ((buf.width.max(buf.height) as f32) / 400.).clamp(1., 6.)).round() as i32;
    let scale = scale.max(1);
    let chars: Vec<char> = clean.chars().take(120).collect();
    let gw = 6 * scale;
    let gh = 7 * scale;
    let pad_x = 3 * scale;
    let pad_y = 2 * scale;
    let ox = pos.0.round() as i32;
    let oy = pos.1.round() as i32;
    let box_w = chars.len() as i32 * gw + pad_x * 2 - scale;
    let box_h = gh + pad_y * 2;
    if let Some(bg) = bg_color {
        for y in oy..(oy + box_h) {
            for x in ox..(ox + box_w) {
                buf.blend_pixel(x, y, bg, 1.);
            }
        }
    }
    for (ci, ch) in chars.into_iter().enumerate() {
        let rows = glyph_5x7(ch);
        let gx = ox + pad_x + ci as i32 * gw;
        let gy = oy + pad_y;
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            buf.blend_pixel(gx + rx * scale + sx, gy + ry as i32 * scale + sy, color, 1.);
                        }
                    }
                }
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
                        let a = seg[0].to_px(w, h);
                        let b = seg[1].to_px(w, h);
                        draw_capsule(&mut out, a.0, a.1, b.0, b.1, rad, *color);
                    }
                }
            }
            AnnotationItem::Arrow { start, end, color, width } => {
                let sw = scaled_stroke(*width, w, h);
                let rad = (sw * 0.5).max(0.5);
                let a = start.to_px(w, h);
                let b = end.to_px(w, h);
                let dx = b.0 - a.0;
                let dy = b.1 - a.1;
                let len = dx.hypot(dy);
                if len <= 1e-3 {
                    draw_capsule(&mut out, a.0, a.1, a.0, a.1, rad, *color);
                    continue;
                }
                let ux = dx / len;
                let uy = dy / len;
                let head_len = (sw * 4.0).max(10.).min(len * 0.6);
                let head_w = head_len * 0.55;
                let base_pt = (b.0 - ux * head_len, b.1 - uy * head_len);
                let left = (base_pt.0 - uy * head_w, base_pt.1 + ux * head_w);
                let right = (base_pt.0 + uy * head_w, base_pt.1 - ux * head_w);
                draw_capsule(&mut out, a.0, a.1, base_pt.0, base_pt.1, rad, *color);
                fill_triangle(&mut out, b, left, right, *color);
            }
            AnnotationItem::Rect { start, end, color, width, filled } => {
                let sw = scaled_stroke(*width, w, h);
                draw_rect_item(&mut out, start.to_px(w, h), end.to_px(w, h), sw, *color, *filled);
            }
            AnnotationItem::Ellipse { start, end, color, width, filled } => {
                let sw = scaled_stroke(*width, w, h);
                draw_ellipse_item(&mut out, start.to_px(w, h), end.to_px(w, h), sw, *color, *filled);
            }
            AnnotationItem::TextLabel { pos, text, color, bg_color, font_scale } => {
                draw_text_label(&mut out, pos.to_px(w, h), text, *color, *bg_color, *font_scale);
            }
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

pub fn encode_image(buf: &RgbaBuffer, format: OutputFormat, jpeg_quality: u8) -> Result<Vec<u8>> {
    match format {
        OutputFormat::Png => encode_png(buf),
        OutputFormat::Jpeg => encode_jpeg(buf, jpeg_quality),
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

pub fn encode_png(buf: &RgbaBuffer) -> Result<Vec<u8>> {
    if buf.width == 0 || buf.height == 0 {
        bail!("Cannot encode empty image");
    }
    let row_bytes = (buf.width as usize) * 4;
    if buf.pixels.len() != row_bytes * (buf.height as usize) {
        bail!("Invalid RGBA pixel buffer length");
    }
    let mut raw = Vec::with_capacity((row_bytes + 1) * (buf.height as usize));
    for y in 0..buf.height as usize {
        raw.push(0);
        let s = y * row_bytes;
        raw.extend_from_slice(&buf.pixels[s..s + row_bytes]);
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let mut out = Vec::with_capacity(64 + compressed.len());
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&buf.width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&buf.height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &compressed);
    push_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (a, b, c) = (i32::from(a), i32::from(b), i32::from(c));
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

const MAX_PNG_DIM: u32 = 16_384;
const MAX_PNG_PIXELS: usize = 64 * 1024 * 1024;
const MAX_PNG_INFLATE_BYTES: usize = 256 * 1024 * 1024 + 65_536;

pub fn decode_png(bytes: &[u8]) -> Result<RgbaBuffer> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        bail!("Not a PNG file");
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut interlace = 0u8;
    let mut idat = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len).ok_or_else(|| anyhow!("PNG chunk overflow"))?;
        let next_pos = data_end.checked_add(4).ok_or_else(|| anyhow!("PNG chunk overflow"))?;
        if next_pos > bytes.len() {
            bail!("Truncated PNG chunk");
        }
        let payload = &bytes[data_start..data_end];
        match kind {
            b"IHDR" => {
                if payload.len() != 13 {
                    bail!("Invalid IHDR chunk");
                }
                width = u32::from_be_bytes(payload[0..4].try_into().unwrap());
                height = u32::from_be_bytes(payload[4..8].try_into().unwrap());
                bit_depth = payload[8];
                color_type = payload[9];
                interlace = payload[12];
            }
            b"PLTE" => {
                for ch in payload.as_chunks::<3>().0 {
                    palette.push([ch[0], ch[1], ch[2]]);
                }
            }
            b"tRNS" => trns.extend_from_slice(payload),
            b"IDAT" => idat.extend_from_slice(payload),
            b"IEND" => break,
            _ => {}
        }
        pos = next_pos;
    }
    if width == 0 || height == 0 || width > MAX_PNG_DIM || height > MAX_PNG_DIM || bit_depth != 8 || interlace != 0 {
        bail!("Unsupported PNG format (w={width} h={height} depth={bit_depth} interlace={interlace})");
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .filter(|&px| px <= MAX_PNG_PIXELS)
        .ok_or_else(|| anyhow!("PNG dimensions exceed maximum allowed pixel count"))?;
    let bpp: usize = match color_type {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => bail!("Unsupported PNG color type {color_type}"),
    };
    let stride = (width as usize)
        .checked_mul(bpp)
        .ok_or_else(|| anyhow!("PNG stride overflow"))?;
    let row_bytes = stride
        .checked_add(1)
        .ok_or_else(|| anyhow!("PNG row overflow"))?;
    let expected_raw = row_bytes
        .checked_mul(height as usize)
        .filter(|&n| n <= MAX_PNG_INFLATE_BYTES)
        .ok_or_else(|| anyhow!("PNG inflated size exceeds limit"))?;
    let out_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| anyhow!("PNG RGBA buffer overflow"))?;
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&idat, expected_raw)
        .map_err(|e| anyhow!("PNG inflate failed: {e:?}"))?;
    if raw.len() < expected_raw {
        bail!("PNG image data too short");
    }
    let mut prev = vec![0u8; stride];
    let mut curr = vec![0u8; stride];
    let mut pixels = Vec::with_capacity(out_bytes);
    for y in 0..height as usize {
        let row_start = y * row_bytes;
        let filter = raw[row_start];
        let src = &raw[row_start + 1..row_start + 1 + stride];
        for i in 0..stride {
            let a = if i >= bpp { curr[i - bpp] } else { 0 };
            let b = prev[i];
            let c = if i >= bpp { prev[i - bpp] } else { 0 };
            curr[i] = match filter {
                0 => src[i],
                1 => src[i].wrapping_add(a),
                2 => src[i].wrapping_add(b),
                3 => src[i].wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => src[i].wrapping_add(paeth(a, b, c)),
                _ => bail!("Invalid PNG filter {filter}"),
            };
        }
        match color_type {
            6 => pixels.extend_from_slice(&curr),
            2 => {
                for ch in curr.as_chunks::<3>().0 {
                    pixels.extend_from_slice(&[ch[0], ch[1], ch[2], 255]);
                }
            }
            0 => {
                for &g in &curr {
                    pixels.extend_from_slice(&[g, g, g, 255]);
                }
            }
            4 => {
                for ch in curr.as_chunks::<2>().0 {
                    pixels.extend_from_slice(&[ch[0], ch[0], ch[0], ch[1]]);
                }
            }
            3 => {
                for &ix in &curr {
                    let rgb = palette.get(ix as usize).copied().unwrap_or([0, 0, 0]);
                    let a = trns.get(ix as usize).copied().unwrap_or(255);
                    pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
                }
            }
            _ => unreachable!(),
        }
        prev.copy_from_slice(&curr);
    }
    Ok(RgbaBuffer { width, height, pixels })
}

const ZIGZAG: [usize; 64] = [
    0, 1, 5, 6, 14, 15, 27, 28,
    2, 4, 7, 13, 16, 26, 29, 42,
    3, 8, 12, 17, 25, 30, 41, 43,
    9, 11, 18, 24, 31, 40, 44, 53,
    10, 19, 23, 32, 39, 45, 52, 54,
    20, 22, 33, 38, 46, 51, 55, 60,
    21, 34, 37, 47, 50, 56, 59, 61,
    35, 36, 48, 49, 57, 58, 62, 63,
];

const STD_Y_QUANT: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77,
    24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];

const STD_C_QUANT: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

const DC_LUM_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUM_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHR_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHR_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const AC_LUM_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];
const AC_LUM_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

const AC_CHR_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119];
const AC_CHR_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

fn build_huffman(bits: &[u8; 16], vals: &[u8]) -> [(u16, u8); 256] {
    let mut table = [(0u16, 0u8); 256];
    let mut code = 0u16;
    let mut idx = 0usize;
    for len in 1..=16u8 {
        for _ in 0..bits[(len - 1) as usize] {
            if idx < vals.len() {
                table[vals[idx] as usize] = (code, len);
                idx += 1;
            }
            code += 1;
        }
        code <<= 1;
    }
    table
}

struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    buf: u32,
    bits: u8,
}

impl<'a> BitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self { out, buf: 0, bits: 0 }
    }

    fn write(&mut self, val: u16, n: u8) {
        if n == 0 {
            return;
        }
        self.buf = (self.buf << n) | u32::from(val & ((1u32 << n) - 1) as u16);
        self.bits += n;
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = ((self.buf >> self.bits) & 0xFF) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0x00);
            }
        }
    }

    fn flush(&mut self) {
        if self.bits > 0 {
            let pad = 8 - self.bits;
            self.write((1u16 << pad) - 1, pad);
        }
    }
}

fn bit_category(v: i32) -> (u8, u16) {
    if v == 0 {
        return (0, 0);
    }
    let abs = v.unsigned_abs();
    let cat = (32 - abs.leading_zeros()) as u8;
    let bits = if v > 0 { v as u16 } else { ((1i32 << cat) - 1 + v) as u16 };
    (cat, bits)
}

fn forward_dct_8x8(input: &[f32; 64]) -> [f32; 64] {
    let mut cos_tbl = [[0f32; 8]; 8];
    for u in 0..8 {
        for x in 0..8 {
            cos_tbl[u][x] = (((2 * x + 1) * u) as f32 * std::f32::consts::PI / 16.).cos();
        }
    }
    let mut tmp = [0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut sum = 0f32;
            for x in 0..8 {
                sum += input[y * 8 + x] * cos_tbl[u][x];
            }
            let cu = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1. };
            tmp[y * 8 + u] = 0.5 * cu * sum;
        }
    }
    let mut out = [0f32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut sum = 0f32;
            for y in 0..8 {
                sum += tmp[y * 8 + u] * cos_tbl[v][y];
            }
            let cv = if v == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1. };
            out[v * 8 + u] = 0.5 * cv * sum;
        }
    }
    out
}

fn scale_quant(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = u32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut out = [0u8; 64];
    for i in 0..64 {
        let v = ((u32::from(base[i]) * scale + 50) / 100).clamp(1, 255);
        out[i] = v as u8;
    }
    out
}

fn write_dht(out: &mut Vec<u8>, class_id: u8, bits: &[u8; 16], vals: &[u8]) {
    let len = (2 + 1 + 16 + vals.len()) as u16;
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&len.to_be_bytes());
    out.push(class_id);
    out.extend_from_slice(bits);
    out.extend_from_slice(vals);
}

fn encode_block(
    block: &[f32; 64],
    quant: &[u8; 64],
    prev_dc: &mut i32,
    dc_tbl: &[(u16, u8); 256],
    ac_tbl: &[(u16, u8); 256],
    bw: &mut BitWriter<'_>,
) {
    let dct = forward_dct_8x8(block);
    let mut zz = [0i32; 64];
    for i in 0..64 {
        let q = f32::from(quant[i]);
        zz[ZIGZAG[i]] = (dct[i] / q).round() as i32;
    }
    let dc = zz[0];
    let diff = dc - *prev_dc;
    *prev_dc = dc;
    let (cat, bits) = bit_category(diff);
    let (hcode, hlen) = dc_tbl[cat as usize];
    bw.write(hcode, hlen);
    bw.write(bits, cat);
    let mut last_nz = 63usize;
    while last_nz > 0 && zz[last_nz] == 0 {
        last_nz -= 1;
    }
    if last_nz == 0 {
        let (eob, eob_len) = ac_tbl[0x00];
        bw.write(eob, eob_len);
        return;
    }
    let mut i = 1usize;
    while i <= last_nz {
        let mut zeros = 0u8;
        while i <= last_nz && zz[i] == 0 {
            zeros += 1;
            i += 1;
        }
        while zeros >= 16 {
            let (zrl, zrl_len) = ac_tbl[0xF0];
            bw.write(zrl, zrl_len);
            zeros -= 16;
        }
        let (ac_cat, ac_bits) = bit_category(zz[i]);
        let sym = (zeros << 4) | ac_cat;
        let (hcode, hlen) = ac_tbl[sym as usize];
        bw.write(hcode, hlen);
        bw.write(ac_bits, ac_cat);
        i += 1;
    }
    if last_nz < 63 {
        let (eob, eob_len) = ac_tbl[0x00];
        bw.write(eob, eob_len);
    }
}

pub fn encode_jpeg(buf: &RgbaBuffer, quality: u8) -> Result<Vec<u8>> {
    if buf.width == 0 || buf.height == 0 || buf.width > 65535 || buf.height > 65535 {
        bail!("Invalid image dimensions for JPEG");
    }
    let expected = (buf.width as usize) * (buf.height as usize) * 4;
    if buf.pixels.len() != expected {
        bail!("Invalid RGBA pixel buffer length");
    }
    let qy = scale_quant(&STD_Y_QUANT, quality);
    let qc = scale_quant(&STD_C_QUANT, quality);
    let dc_lum = build_huffman(&DC_LUM_BITS, &DC_LUM_VALS);
    let dc_chr = build_huffman(&DC_CHR_BITS, &DC_CHR_VALS);
    let ac_lum = build_huffman(&AC_LUM_BITS, &AC_LUM_VALS);
    let ac_chr = build_huffman(&AC_CHR_BITS, &AC_CHR_VALS);

    let mut out = Vec::with_capacity(expected / 4 + 1024);
    out.extend_from_slice(&[0xFF, 0xD8]);
    out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
    for (id, qt) in [(0u8, &qy), (1u8, &qc)] {
        out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, id]);
        let mut zz_q = [0u8; 64];
        for i in 0..64 {
            zz_q[ZIGZAG[i]] = qt[i];
        }
        out.extend_from_slice(&zz_q);
    }
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    out.extend_from_slice(&(buf.height as u16).to_be_bytes());
    out.extend_from_slice(&(buf.width as u16).to_be_bytes());
    out.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
    write_dht(&mut out, 0x00, &DC_LUM_BITS, &DC_LUM_VALS);
    write_dht(&mut out, 0x10, &AC_LUM_BITS, &AC_LUM_VALS);
    write_dht(&mut out, 0x01, &DC_CHR_BITS, &DC_CHR_VALS);
    write_dht(&mut out, 0x11, &AC_CHR_BITS, &AC_CHR_VALS);
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x0C, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0x00, 0x3F, 0x00]);

    let (mut prev_y, mut prev_cb, mut prev_cr) = (0i32, 0i32, 0i32);
    let mut bw = BitWriter::new(&mut out);
    let mut by = 0u32;
    while by < buf.height {
        let mut bx = 0u32;
        while bx < buf.width {
            let (mut fy, mut fcb, mut fcr) = ([0f32; 64], [0f32; 64], [0f32; 64]);
            for dy in 0..8u32 {
                let sy = (by + dy).min(buf.height - 1);
                for dx in 0..8u32 {
                    let sx = (bx + dx).min(buf.width - 1);
                    let px = buf.get_pixel(sx, sy);
                    let a = f32::from(px.a) / 255.;
                    let r = f32::from(px.r) * a + 255. * (1. - a);
                    let g = f32::from(px.g) * a + 255. * (1. - a);
                    let b = f32::from(px.b) * a + 255. * (1. - a);
                    let idx = (dy * 8 + dx) as usize;
                    fy[idx] = (0.299 * r + 0.587 * g + 0.114 * b) - 128.;
                    fcb[idx] = -0.168736 * r - 0.331264 * g + 0.5 * b;
                    fcr[idx] = 0.5 * r - 0.418688 * g - 0.081312 * b;
                }
            }
            encode_block(&fy, &qy, &mut prev_y, &dc_lum, &ac_lum, &mut bw);
            encode_block(&fcb, &qc, &mut prev_cb, &dc_chr, &ac_chr, &mut bw);
            encode_block(&fcr, &qc, &mut prev_cr, &dc_chr, &ac_chr, &mut bw);
            bx += 8;
        }
        by += 8;
    }
    bw.flush();
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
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
            if name.starts_with('.') || crate::shown::skips_folder(&e.path(), &name, parent, &names) {
                continue;
            }
            walk_vault_docs(root, &e.path(), out);
        } else if t.fs_is_file() && is_scannable_doc(&name) && let Ok(rel) = e.path().strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn decoded_doc_text(text: &str) -> String {
    let unescaped = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let b = unescaped.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |at: usize| b.get(at).and_then(|&c| (c as char).to_digit(16)).map(|d| d as u8);
        match (b[i], hex(i + 1), hex(i + 2), b.get(i + 1)) {
            (b'%', Some(h), Some(l), _) => {
                out.push((h << 4) | l);
                i += 3;
            }
            (b'\\', _, _, Some(&c)) if c.is_ascii_punctuation() => {
                out.push(c);
                i += 2;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode_spaces(s: &str) -> String {
    s.replace(' ', "%20").replace('(', "%28").replace(')', "%29")
}

fn xml_escape_amp(s: &str) -> String {
    s.replace('&', "&amp;")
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
    let Some(expected) = expected_parent.filter(|p| !p.is_empty()) else {
        return true;
    };
    if start == 0 || !matches!(bytes[start - 1], b'/' | b'\\') {
        return true;
    }
    let prefix = &bytes[..start - 1];
    let mut seg_start = prefix.len();
    while seg_start > 0 {
        let ch = prefix[seg_start - 1];
        if matches!(ch, b'/' | b'\\' | b'"' | b'\'' | b'(' | b'[' | b'<' | b'=' | b':' | b' ' | b'\t' | b'\r' | b'\n') {
            break;
        }
        seg_start -= 1;
    }
    let seg = std::str::from_utf8(&prefix[seg_start..]).unwrap_or("");
    if seg.is_empty() || seg == "." || seg == ".." {
        return true;
    }
    let exp_last = expected.rsplit(['/', '\\']).next().unwrap_or(expected);
    seg.eq_ignore_ascii_case(exp_last)
        || decoded_doc_text(seg).eq_ignore_ascii_case(exp_last)
}

fn count_bounded(haystack: &str, needle: &str, expected_parent: Option<&str>) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let bytes = haystack.as_bytes();
    let mut pos = 0usize;
    let mut count = 0usize;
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

fn replace_bounded(text: &str, from: &str, to: &str, expected_parent: Option<&str>) -> (String, usize) {
    if from.is_empty() || from == to {
        return (text.to_string(), 0);
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    let mut cursor = 0usize;
    let mut count = 0usize;
    while pos < text.len() {
        let Some(rel) = text[pos..].find(from) else { break };
        let start = pos + rel;
        let end = start + from.len();
        if is_left_boundary(bytes, start) && is_right_boundary(bytes, end) && parent_matches(bytes, start, expected_parent) {
            out.push_str(&text[cursor..start]);
            out.push_str(to);
            count += 1;
            cursor = end;
            pos = end;
        } else {
            pos = start + 1;
            while pos < text.len() && !text.is_char_boundary(pos) {
                pos += 1;
            }
        }
    }
    out.push_str(&text[cursor..]);
    (out, count)
}

fn count_asset_matches(text: &str, asset_rel: &str, file_name: &str) -> usize {
    if file_name.is_empty() {
        return 0;
    }
    let norm_rel = asset_rel.replace('\\', "/");
    let expected_parent = Path::new(&norm_rel)
        .parent()
        .and_then(|p| p.to_str())
        .filter(|p| !p.is_empty());
    let rel_hits = if !norm_rel.is_empty() {
        count_bounded(text, &norm_rel, None)
    } else {
        0
    };
    let direct_hits = count_bounded(text, file_name, expected_parent);
    let loose = decoded_doc_text(text);
    let loose_rel_hits = if !norm_rel.is_empty() {
        count_bounded(&loose, &norm_rel, None)
    } else {
        0
    };
    let loose_hits = count_bounded(&loose, file_name, expected_parent);
    rel_hits.max(direct_hits).max(loose_rel_hits).max(loose_hits)
}

pub fn scan_image_references(vault_root: &Path, asset_rel_path: &str) -> ReferenceScan {
    let norm_asset = asset_rel_path.replace('\\', "/").trim_start_matches("./").to_string();
    let file_name = Path::new(&norm_asset)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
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
        let count = count_asset_matches(&text, &norm_asset, &file_name);
        if count > 0 {
            if crate::lock::lock_flag(&abs) {
                locked_docs.push(rel.clone());
            }
            let doc_title = Path::new(&rel)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&rel)
                .to_string();
            hasher.update(rel.as_bytes());
            hasher.update([0]);
            hasher.update((count as u64).to_le_bytes());
            hasher.update(Sha256::digest(&bytes));
            references.push(ImageReference {
                doc_rel_path: rel,
                doc_abs_path: abs,
                doc_title,
                match_count: count,
            });
        }
    }
    let digest = hasher.finalize();
    let fingerprint = digest.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>();
    ReferenceScan {
        asset_rel_path: norm_asset,
        references,
        fingerprint,
        locked_docs,
        encrypted_docs_in_vault,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveCopyResult {
    pub new_abs_path: PathBuf,
    pub new_rel_path: String,
}

fn next_annotated_sibling(original_abs_path: &Path) -> Result<PathBuf> {
    let parent = original_abs_path.parent().ok_or_else(|| anyhow!("Image path has no parent directory"))?;
    let stem = original_abs_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("image");
    let ext = match format_from_path(original_abs_path) {
        OutputFormat::Jpeg => match original_abs_path.extension().and_then(|e| e.to_str()) {
            Some(e) if e.eq_ignore_ascii_case("jpeg") => "jpeg",
            _ => "jpg",
        },
        OutputFormat::Png => "png",
    };
    let mut n = 1usize;
    loop {
        let name = if n == 1 {
            format!("{stem}-annotated.{ext}")
        } else {
            format!("{stem}-annotated-{n}.{ext}")
        };
        let candidate = parent.join(name);
        if !candidate.fs_exists() {
            return Ok(candidate);
        }
        n += 1;
    }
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
    let new_rel_path = rel_to_vault(vault_root, &dest);
    Ok(SaveCopyResult {
        new_abs_path: dest,
        new_rel_path,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverwriteCurrentResult {
    pub new_abs_path: PathBuf,
    pub new_rel_path: String,
    pub updated_doc: PathBuf,
    pub replacements: usize,
}

fn replace_asset_in_text(text: &str, old_rel: &str, new_rel: &str, old_name: &str, new_name: &str) -> (String, usize) {
    let expected_parent = Path::new(old_rel)
        .parent()
        .and_then(|p| p.to_str())
        .filter(|p| !p.is_empty());
    let mut variants: Vec<(String, String, Option<&str>)> = Vec::new();
    if !old_rel.is_empty() && !new_rel.is_empty() && old_rel != old_name {
        variants.push((old_rel.to_string(), new_rel.to_string(), None));
        variants.push((percent_encode_spaces(old_rel), percent_encode_spaces(new_rel), None));
        variants.push((xml_escape_amp(old_rel), xml_escape_amp(new_rel), None));
        variants.push((xml_escape_amp(&percent_encode_spaces(old_rel)), xml_escape_amp(&percent_encode_spaces(new_rel)), None));
    }
    variants.push((old_name.to_string(), new_name.to_string(), expected_parent));
    variants.push((percent_encode_spaces(old_name), percent_encode_spaces(new_name), expected_parent));
    variants.push((xml_escape_amp(old_name), xml_escape_amp(new_name), expected_parent));
    variants.push((xml_escape_amp(&percent_encode_spaces(old_name)), xml_escape_amp(&percent_encode_spaces(new_name)), expected_parent));
    let mut out = text.to_string();
    let mut total = 0usize;
    let mut seen = Vec::new();
    for (from, to, parent_opt) in variants {
        if from.is_empty() || from == to || seen.contains(&from) {
            continue;
        }
        seen.push(from.clone());
        let (next, hits) = replace_bounded(&out, &from, &to, parent_opt);
        if hits > 0 {
            out = next;
            total += hits;
        }
    }
    (out, total)
}

pub fn overwrite_current_reference(
    vault_root: &Path,
    original_abs_path: &Path,
    active_doc_path: &Path,
    encoded_bytes: &[u8],
) -> Result<OverwriteCurrentResult> {
    let old_name = original_abs_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Original image has invalid filename"))?;
    let old_rel = rel_to_vault(vault_root, original_abs_path);
    let doc_bytes = crate::vfs::read(active_doc_path).context("Failed to read active document")?;
    let doc_text = String::from_utf8(doc_bytes).context("Active document is not valid UTF-8")?;
    let copy = save_annotated_copy(vault_root, original_abs_path, encoded_bytes)?;
    let new_name = copy
        .new_abs_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Annotated copy has invalid filename"))?;
    let (updated, replacements) = replace_asset_in_text(&doc_text, &old_rel, &copy.new_rel_path, old_name, new_name);
    if replacements == 0 {
        let _ = crate::vfs::remove_file(&copy.new_abs_path);
        bail!("Active document no longer references {old_name}");
    }
    if let Err(err) = crate::store::write_atomic(active_doc_path, updated.as_bytes()) {
        let _ = crate::vfs::remove_file(&copy.new_abs_path);
        return Err(err).context("Failed to update active document reference");
    }
    Ok(OverwriteCurrentResult {
        new_abs_path: copy.new_abs_path,
        new_rel_path: copy.new_rel_path,
        updated_doc: active_doc_path.to_path_buf(),
        replacements,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverwriteAllError {
    ConcurrentChange {
        expected: Box<ReferenceScan>,
        actual: Box<ReferenceScan>,
    },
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
    let name = original_abs_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.png");
    let ts = crate::time::now_ms();
    let mut n = 0usize;
    let backup_path = loop {
        let candidate = if n == 0 {
            trash_dir.join(format!("{ts}-{name}"))
        } else {
            trash_dir.join(format!("{ts}-{n}-{name}"))
        };
        if !candidate.fs_exists() {
            break candidate;
        }
        n += 1;
    };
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
        assert!(!s.is_dirty());
        assert!(!s.can_undo() && !s.can_redo());
        s.push_item(AnnotationItem::Stroke {
            points: vec![NormPoint::new(0.1, 0.1), NormPoint::new(0.9, 0.9)],
            color: RgbaColor::RED,
            width: 4.,
        });
        s.set_crop(CropRect::from_points(NormPoint::new(0.1, 0.1), NormPoint::new(0.8, 0.8)));
        s.rotate_cw();
        assert!(s.is_dirty());
        assert_eq!(s.doc.rotation, Rotation::Deg90);
        assert!(s.doc.crop.is_some());
        assert!(s.undo());
        assert_eq!(s.doc.rotation, Rotation::Deg0);
        assert!(s.undo());
        assert!(s.doc.crop.is_none());
        assert!(s.redo());
        assert!(s.doc.crop.is_some());
        assert!(s.redo());
        assert_eq!(s.doc.rotation, Rotation::Deg90);
        s.clear();
        assert!(!s.is_dirty());
        assert!(s.undo());
        assert_eq!(s.doc.items.len(), 1);
        let p = NormPoint::new(0.25, 0.7);
        for rot in [Rotation::Deg0, Rotation::Deg90, Rotation::Deg180, Rotation::Deg270] {
            let back = rot.inv_rotate_norm(rot.rotate_norm(p));
            assert!((back.x - p.x).abs() < 1e-5 && (back.y - p.y).abs() < 1e-5, "{rot:?}");
        }
    }

    #[test]
    fn compositing_png_and_jpeg_encoding_work() {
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
        s.push_item(AnnotationItem::TextLabel {
            pos: NormPoint::new(0.05, 0.05),
            text: "OK!".into(),
            color: RgbaColor::WHITE,
            bg_color: Some(RgbaColor::BLACK),
            font_scale: 1.,
        });
        let rendered = render_annotated_image(&base, &s.doc);
        assert_eq!((rendered.width, rendered.height), (120, 80));
        assert_ne!(rendered.pixels, base.pixels);

        let png = encode_png(&rendered).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = decode_png(&png).unwrap();
        assert_eq!(decoded, rendered);

        let jpg = encode_jpeg(&rendered, 85).unwrap();
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(jpg.ends_with(&[0xFF, 0xD9]));
        assert!(jpg.len() > 200);

        s.set_crop(CropRect::from_points(NormPoint::new(0.0, 0.0), NormPoint::new(0.5, 0.5)));
        s.rotate_cw();
        let cropped_rot = render_annotated_image(&base, &s.doc);
        assert_eq!((cropped_rot.width, cropped_rot.height), (40, 60));
    }

    #[test]
    fn vault_reference_scan_and_all_three_save_strategies() {
        let root = crate::vfs::TestDir::new("omn-img-annotate");
        let r = root.path();
        std::fs::create_dir_all(r.join(".assets")).unwrap();
        std::fs::create_dir_all(r.join("notes")).unwrap();
        std::fs::create_dir_all(r.join("boards")).unwrap();
        std::fs::create_dir_all(r.join(".ohmynote/trash")).unwrap();

        let orig_buf = RgbaBuffer::new(32, 32, RgbaColor::BLUE);
        let orig_png = encode_png(&orig_buf).unwrap();
        let orig_path = r.join(".assets/diagram 1.png");
        std::fs::write(&orig_path, &orig_png).unwrap();

        std::fs::write(r.join("notes/a.md"), "# A\n\n![](../.assets/diagram%201.png)\n").unwrap();
        std::fs::write(r.join("notes/b.xml"), "<title>B</title>\n<img src=\".assets/diagram 1.png\"/>\n").unwrap();
        std::fs::write(r.join("boards/c.excalidraw"), r#"{"files":{"f1":{"path":".assets/diagram 1.png"}}}"#).unwrap();
        std::fs::write(r.join(".ohmynote/trash/ignored.md"), "![](.assets/diagram%201.png)").unwrap();

        let scan = scan_image_references(r, ".assets/diagram 1.png");
        let rels: Vec<&str> = scan.references.iter().map(|rf| rf.doc_rel_path.as_str()).collect();
        assert_eq!(rels, vec!["boards/c.excalidraw", "notes/a.md", "notes/b.xml"]);

        let new_buf = RgbaBuffer::new(32, 32, RgbaColor::RED);
        let new_png = encode_png(&new_buf).unwrap();

        let copy = save_annotated_copy(r, &orig_path, &new_png).unwrap();
        assert!(copy.new_abs_path.exists());
        assert_eq!(std::fs::read(&orig_path).unwrap(), orig_png);
        assert_eq!(std::fs::read(&copy.new_abs_path).unwrap(), new_png);

        let cur = overwrite_current_reference(r, &orig_path, &r.join("notes/a.md"), &new_png).unwrap();
        assert_eq!(cur.replacements, 1);
        assert!(cur.new_abs_path.exists());
        assert_ne!(cur.new_abs_path, copy.new_abs_path);
        assert_eq!(std::fs::read(&orig_path).unwrap(), orig_png);
        let a_text = std::fs::read_to_string(r.join("notes/a.md")).unwrap();
        assert!(a_text.contains("diagram%201-annotated-2.png"), "{a_text}");
        let b_text = std::fs::read_to_string(r.join("notes/b.xml")).unwrap();
        assert!(b_text.contains("diagram 1.png"), "other doc untouched: {b_text}");

        let stale = overwrite_all_references(r, &orig_path, &scan, &new_png);
        assert!(matches!(stale, Err(OverwriteAllError::ConcurrentChange { .. })));
        assert_eq!(std::fs::read(&orig_path).unwrap(), orig_png);

        let fresh_scan = scan_image_references(r, ".assets/diagram 1.png");
        assert_eq!(fresh_scan.references.len(), 2);
        let all = overwrite_all_references(r, &orig_path, &fresh_scan, &new_png).unwrap();
        assert!(all.trash_backup_path.exists());
        assert_eq!(std::fs::read(&all.trash_backup_path).unwrap(), orig_png);
        assert_eq!(std::fs::read(&orig_path).unwrap(), new_png);
        assert_eq!(all.affected_references.len(), 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reference_scan_and_replace_respect_path_and_token_boundaries() {
        let root = crate::vfs::TestDir::new("omn-img-boundaries");
        let r = root.path();
        std::fs::create_dir_all(r.join(".assets")).unwrap();
        std::fs::create_dir_all(r.join("other")).unwrap();

        let png = encode_png(&RgbaBuffer::new(8, 8, RgbaColor::GREEN)).unwrap();
        let target = r.join(".assets/1.png");
        std::fs::write(&target, &png).unwrap();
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

        let updated_png = encode_png(&RgbaBuffer::new(8, 8, RgbaColor::RED)).unwrap();
        let res = overwrite_current_reference(r, &target, &r.join("note.md"), &updated_png).unwrap();
        assert_eq!(res.replacements, 2);
        let note = std::fs::read_to_string(r.join("note.md")).unwrap();
        assert!(note.contains("![](.assets/1-annotated.png)"), "{note}");
        assert!(note.contains("![[1-annotated.png]]"), "{note}");
        assert!(note.contains("![](.assets/11.png)"), "{note}");
        assert!(note.contains("![](.assets/fig1.png)"), "{note}");
        assert!(note.contains("![](.assets/1.png.bak)"), "{note}");
        assert!(note.contains("![](other/1.png)"), "{note}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn decode_png_rejects_oversized_dimensions_overflows_and_zip_bombs() {
        let mut huge = Vec::new();
        huge.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = [0u8; 13];
        ihdr[0..4].copy_from_slice(&100_000u32.to_be_bytes());
        ihdr[4..8].copy_from_slice(&100_000u32.to_be_bytes());
        ihdr[8] = 8;
        ihdr[9] = 6;
        push_png_chunk(&mut huge, b"IHDR", &ihdr);
        push_png_chunk(&mut huge, b"IEND", &[]);
        assert!(decode_png(&huge).is_err());

        let mut bomb = Vec::new();
        bomb.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut small_ihdr = [0u8; 13];
        small_ihdr[0..4].copy_from_slice(&2u32.to_be_bytes());
        small_ihdr[4..8].copy_from_slice(&2u32.to_be_bytes());
        small_ihdr[8] = 8;
        small_ihdr[9] = 6;
        push_png_chunk(&mut bomb, b"IHDR", &small_ihdr);
        let big_payload = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0u8; 128 * 1024], 6);
        push_png_chunk(&mut bomb, b"IDAT", &big_payload);
        push_png_chunk(&mut bomb, b"IEND", &[]);
        assert!(decode_png(&bomb).is_err());

        let mut overflow_chunk = b"\x89PNG\r\n\x1a\n".to_vec();
        overflow_chunk.extend_from_slice(&u32::MAX.to_be_bytes());
        overflow_chunk.extend_from_slice(b"IHDR");
        overflow_chunk.extend_from_slice(&[0u8; 16]);
        assert!(decode_png(&overflow_chunk).is_err());
    }
}
