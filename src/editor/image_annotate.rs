use super::view::Editor;
use crate::design::{Button, ButtonSize, ButtonVariant, Pointer};
use crate::editor_theme::{self as theme, Theme};
use crate::editor_ui::icon;
use crate::input::{TextField, TextFieldEvent};
use crate::model::BlockId;
use fdl_core::image_annotate::{
    AnnotateTool, AnnotationDoc, AnnotationItem, AnnotationSession, CropRect, NormPoint,
    OverwriteAllError, ReferenceScan, RgbaBuffer, RgbaColor, Rotation, encode_image,
    format_from_path, overwrite_all_references, overwrite_current_reference,
    render_annotated_image, save_annotated_copy, scan_image_references,
};
use gpui::{prelude::FluentBuilder, *};
use std::path::{Path, PathBuf};

fn pick(en: &'static str, zh: &'static str) -> &'static str {
    match crate::settings::lang() {
        crate::settings::Lang::Zh => zh,
        crate::settings::Lang::En => en,
        l => crate::l10n::get(l, zh).unwrap_or(en),
    }
}

fn hsla_of(c: RgbaColor) -> Hsla {
    Hsla::from(Rgba {
        r: f32::from(c.r) / 255.,
        g: f32::from(c.g) / 255.,
        b: f32::from(c.b) / 255.,
        a: f32::from(c.a) / 255.,
    })
}

#[derive(Clone, Debug)]
pub(super) enum DraftShape {
    Stroke(Vec<NormPoint>),
    Arrow { start: NormPoint, end: NormPoint },
    Rect { start: NormPoint, end: NormPoint },
    Ellipse { start: NormPoint, end: NormPoint },
    Crop { start: NormPoint, end: NormPoint },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SaveMode {
    Copy,
    CurrentRef,
    AllRefs,
}

#[derive(Clone, Debug)]
pub(super) struct SaveModalState {
    pub scan: ReferenceScan,
    pub saving: bool,
    pub error: Option<String>,
    pub concurrent_warning: Option<String>,
}

pub(super) struct AnnotatorState {
    pub session: AnnotationSession,
    pub source_path: PathBuf,
    pub base_crop: Option<[f32; 4]>,
    pub vault_root: PathBuf,
    pub asset_rel: String,
    pub active_doc_path: Option<PathBuf>,
    pub block_id: BlockId,
    pub draft: Option<DraftShape>,
    pub text_anchor: Option<NormPoint>,
    pub text_field: Option<(Entity<TextField>, Subscription)>,
    pub save_modal: Option<SaveModalState>,
}

impl AnnotatorState {
    pub(super) fn new(
        block_id: BlockId,
        source_path: PathBuf,
        base_crop: Option<[f32; 4]>,
        vault_root: PathBuf,
        active_doc_path: Option<PathBuf>,
    ) -> Self {
        let asset_rel = source_path
            .strip_prefix(&vault_root)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| {
                source_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        Self {
            session: AnnotationSession::new(),
            source_path,
            base_crop,
            vault_root,
            asset_rel,
            active_doc_path,
            block_id,
            draft: None,
            text_anchor: None,
            text_field: None,
            save_modal: None,
        }
    }

    pub(super) fn pointer_down(&mut self, pt: NormPoint, window: &mut Window, cx: &mut Context<Editor>) {
        if self.save_modal.is_some() {
            return;
        }
        match self.session.tool {
            AnnotateTool::Pen => self.draft = Some(DraftShape::Stroke(vec![pt])),
            AnnotateTool::Arrow => self.draft = Some(DraftShape::Arrow { start: pt, end: pt }),
            AnnotateTool::Rect => self.draft = Some(DraftShape::Rect { start: pt, end: pt }),
            AnnotateTool::Ellipse => self.draft = Some(DraftShape::Ellipse { start: pt, end: pt }),
            AnnotateTool::Crop => self.draft = Some(DraftShape::Crop { start: pt, end: pt }),
            AnnotateTool::Text => {
                self.text_anchor = Some(pt);
                let field = cx.new(|cx| TextField::new(pick("Type label and press Enter", "输入文字后按回车"), cx));
                let sub = cx.subscribe_in(&field, window, |ed, _, ev: &TextFieldEvent, _window, cx| match ev {
                    TextFieldEvent::Submit => ed.annotate_commit_text(cx),
                    TextFieldEvent::Cancel => ed.annotate_cancel_text(cx),
                    _ => cx.notify(),
                });
                let focus = field.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                self.text_field = Some((field, sub));
            }
        }
    }

    pub(super) fn pointer_move(&mut self, pt: NormPoint) -> bool {
        let Some(draft) = self.draft.as_mut() else {
            return false;
        };
        match draft {
            DraftShape::Stroke(pts) => {
                let far = pts
                    .last()
                    .is_none_or(|last| (pt.x - last.x).hypot(pt.y - last.y) >= 0.002);
                if far {
                    pts.push(pt);
                    return true;
                }
                false
            }
            DraftShape::Arrow { end, .. }
            | DraftShape::Rect { end, .. }
            | DraftShape::Ellipse { end, .. }
            | DraftShape::Crop { end, .. } => {
                *end = pt;
                true
            }
        }
    }

    pub(super) fn pointer_up(&mut self) -> bool {
        let Some(draft) = self.draft.take() else {
            return false;
        };
        let color = self.session.color;
        let width = self.session.stroke_width;
        match draft {
            DraftShape::Stroke(points) if !points.is_empty() => {
                self.session.push_item(AnnotationItem::Stroke { points, color, width });
                true
            }
            DraftShape::Arrow { start, end } if (end.x - start.x).hypot(end.y - start.y) >= 0.005 => {
                self.session.push_item(AnnotationItem::Arrow { start, end, color, width });
                true
            }
            DraftShape::Rect { start, end } if (end.x - start.x).abs() >= 0.005 || (end.y - start.y).abs() >= 0.005 => {
                self.session.push_item(AnnotationItem::Rect { start, end, color, width, filled: false });
                true
            }
            DraftShape::Ellipse { start, end } if (end.x - start.x).abs() >= 0.005 || (end.y - start.y).abs() >= 0.005 => {
                self.session.push_item(AnnotationItem::Ellipse { start, end, color, width, filled: false });
                true
            }
            DraftShape::Crop { start, end } => {
                if let Some(crop) = CropRect::from_points(start, end) {
                    self.session.set_crop(Some(crop));
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn commit_text(&mut self, text: &str) -> bool {
        let clean = text.trim();
        let anchor = self.text_anchor.take();
        self.text_field = None;
        let (Some(pos), false) = (anchor, clean.is_empty()) else {
            return false;
        };
        let bg = Some(RgbaColor::rgba(20, 22, 26, 200));
        self.session.push_item(AnnotationItem::TextLabel {
            pos,
            text: clean.to_string(),
            color: self.session.color,
            bg_color: bg,
            font_scale: 1.2,
        });
        true
    }

    pub(super) fn open_save_modal(&mut self) {
        let scan = scan_image_references(&self.vault_root, &self.asset_rel);
        self.save_modal = Some(SaveModalState {
            scan,
            saving: false,
            error: None,
            concurrent_warning: None,
        });
    }
}

pub(super) fn screen_to_norm(pos: Point<Pixels>, img_rect: (f32, f32, f32, f32), rot: Rotation) -> NormPoint {
    let (left, top, w, h) = img_rect;
    let nx = if w > 1. { (f32::from(pos.x) - left) / w } else { 0. };
    let ny = if h > 1. { (f32::from(pos.y) - top) / h } else { 0. };
    rot.inv_rotate_norm(NormPoint::new(nx, ny))
}

pub(super) fn norm_to_screen(pt: NormPoint, img_rect: (f32, f32, f32, f32), rot: Rotation) -> Point<Pixels> {
    let (left, top, w, h) = img_rect;
    let r = rot.rotate_norm(pt);
    point(px(left + r.x.clamp(0., 1.) * w), px(top + r.y.clamp(0., 1.) * h))
}

pub(super) fn cw_to_lb_rot(rot: Rotation) -> u8 {
    (4 - rot.quarters()) % 4
}

pub(super) fn can_overwrite_in_place(source: &Path, base_crop: Option<[f32; 4]>) -> bool {
    if base_crop.is_some() {
        return false;
    }
    matches!(
        source.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
        Some("png" | "jpg" | "jpeg")
    )
}

fn xml_escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn svg_rgba(c: RgbaColor) -> (String, f32) {
    (format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b), f32::from(c.a) / 255.)
}

fn render_text_labels_post_transform(buf: &mut RgbaBuffer, doc: &AnnotationDoc) {
    let labels: Vec<_> = doc
        .items
        .iter()
        .filter_map(|it| match it {
            AnnotationItem::TextLabel { pos, text, color, bg_color, font_scale } if !text.trim().is_empty() => {
                Some((*pos, text.trim(), *color, *bg_color, *font_scale))
            }
            _ => None,
        })
        .collect();
    if labels.is_empty() || buf.width == 0 || buf.height == 0 {
        return;
    }
    let crop = doc.crop.and_then(CropRect::normalized);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">"#,
        buf.width, buf.height, buf.width, buf.height
    );
    let long = buf.width.max(buf.height) as f32;
    let family = r#"'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', 'Noto Sans CJK SC', 'Helvetica Neue', sans-serif"#;
    let mut any = false;
    for (pos, text, color, bg_color, font_scale) in labels {
        let mapped = match crop {
            Some(c) => {
                let cw = (c.right - c.left).max(1e-4);
                let ch = (c.bottom - c.top).max(1e-4);
                let nx = (pos.x - c.left) / cw;
                let ny = (pos.y - c.top) / ch;
                if !(-0.2..=1.2).contains(&nx) || !(-0.2..=1.2).contains(&ny) {
                    continue;
                }
                NormPoint::new(nx.clamp(0., 1.), ny.clamp(0., 1.))
            }
            None => pos,
        };
        let rot_pt = doc.rotation.rotate_norm(mapped);
        let ox = rot_pt.x * buf.width as f32;
        let oy = rot_pt.y * buf.height as f32;
        let font_px = (14. * font_scale.clamp(0.5, 4.) * (long / 600.).clamp(0.85, 4.0)).round().max(12.);
        let pad_x = (font_px * 0.42).round();
        let pad_y = (font_px * 0.24).round();
        let box_h = (font_px * 1.35 + pad_y * 2.).round();
        let est_units: f32 = text
            .chars()
            .map(|c| if c.is_ascii() { 0.62 } else { 1.05 })
            .sum();
        let box_w = (est_units * font_px + pad_x * 2.).max(font_px + pad_x * 2.).round();
        let escaped = xml_escape_text(text);
        if let Some(bg) = bg_color {
            let (hex, op) = svg_rgba(bg);
            svg.push_str(&format!(
                r#"<rect x="{ox:.1}" y="{oy:.1}" width="{box_w:.1}" height="{box_h:.1}" rx="4" fill="{hex}" fill-opacity="{op:.3}"/>"#
            ));
        }
        let (fg_hex, fg_op) = svg_rgba(color);
        let tx = ox + pad_x;
        let ty = oy + pad_y + font_px * 0.96;
        svg.push_str(&format!(
            r#"<text x="{tx:.1}" y="{ty:.1}" font-family="{family}" font-size="{font_px:.1}" fill="{fg_hex}" fill-opacity="{fg_op:.3}" xml:space="preserve">{escaped}</text>"#
        ));
        any = true;
    }
    svg.push_str("</svg>");
    if !any {
        return;
    }
    let Some(tree) = super::image::svg_tree(svg.as_bytes()) else { return };
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(buf.width, buf.height) else { return };
    resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixmap.as_mut());
    let data = pixmap.data();
    for y in 0..buf.height {
        for x in 0..buf.width {
            let i = ((y as usize) * (buf.width as usize) + (x as usize)) * 4;
            let a = data[i + 3];
            if a == 0 {
                continue;
            }
            let af = f32::from(a) / 255.;
            let r = (f32::from(data[i]) / af).round().clamp(0., 255.) as u8;
            let g = (f32::from(data[i + 1]) / af).round().clamp(0., 255.) as u8;
            let b = (f32::from(data[i + 2]) / af).round().clamp(0., 255.) as u8;
            buf.blend_pixel(x as i32, y as i32, RgbaColor::rgba(r, g, b, a), 1.);
        }
    }
}

pub(crate) fn bake_annotated_image_file(
    source: &Path,
    base_crop: Option<[f32; 4]>,
    doc: &AnnotationDoc,
) -> anyhow::Result<Vec<u8>> {
    let decoded = super::image::decode_shown(source)
        .ok_or_else(|| anyhow::anyhow!("Failed to decode source image"))?;
    let rgba = decoded.into_rgba8();
    let (w, h) = rgba.dimensions();
    let mut base = RgbaBuffer::from_raw(w, h, rgba.into_raw())
        .ok_or_else(|| anyhow::anyhow!("Invalid decoded RGBA buffer"))?;
    if let Some(c) = base_crop {
        let rect = CropRect { left: c[0], top: c[1], right: c[2], bottom: c[3] };
        base = base.crop(rect);
    }
    let shapes_only = AnnotationDoc {
        items: doc
            .items
            .iter()
            .filter(|it| !matches!(it, AnnotationItem::TextLabel { .. }))
            .cloned()
            .collect(),
        crop: doc.crop,
        rotation: doc.rotation,
    };
    let mut composited = render_annotated_image(&base, &shapes_only);
    render_text_labels_post_transform(&mut composited, doc);
    let fmt = format_from_path(source);
    encode_image(&composited, fmt, 90)
}

#[derive(Clone, Debug)]
pub(super) enum SaveExecution {
    SavedCopy {
        new_path: PathBuf,
        new_rel: String,
    },
    OverwroteCurrent {
        new_path: PathBuf,
        new_rel: String,
    },
    OverwroteAll {
        path: PathBuf,
        ref_count: usize,
    },
    ConcurrentChange(ReferenceScan),
    Failed(String),
}

pub(super) fn execute_save_mode(
    mode: SaveMode,
    vault_root: &Path,
    source_path: &Path,
    base_crop: Option<[f32; 4]>,
    active_doc_path: Option<&Path>,
    expected_scan: &ReferenceScan,
    doc: &AnnotationDoc,
) -> SaveExecution {
    let encoded = match bake_annotated_image_file(source_path, base_crop, doc) {
        Ok(b) => b,
        Err(e) => return SaveExecution::Failed(e.to_string()),
    };
    match mode {
        SaveMode::Copy => match save_annotated_copy(vault_root, source_path, &encoded) {
            Ok(res) => SaveExecution::SavedCopy {
                new_path: res.new_abs_path,
                new_rel: res.new_rel_path,
            },
            Err(e) => SaveExecution::Failed(e.to_string()),
        },
        SaveMode::CurrentRef => {
            if let Some(doc_path) = active_doc_path {
                match overwrite_current_reference(vault_root, source_path, doc_path, &encoded) {
                    Ok(res) => SaveExecution::OverwroteCurrent {
                        new_path: res.new_abs_path,
                        new_rel: res.new_rel_path,
                    },
                    Err(e) => SaveExecution::Failed(e.to_string()),
                }
            } else {
                match save_annotated_copy(vault_root, source_path, &encoded) {
                    Ok(res) => SaveExecution::OverwroteCurrent {
                        new_path: res.new_abs_path,
                        new_rel: res.new_rel_path,
                    },
                    Err(e) => SaveExecution::Failed(e.to_string()),
                }
            }
        }
        SaveMode::AllRefs => {
            if !can_overwrite_in_place(source_path, base_crop) {
                return SaveExecution::Failed(
                    pick(
                        "In-place overwrite is disabled for cropped or non-PNG/JPEG images. Save a copy or overwrite current reference instead.",
                        "已裁剪或非 PNG/JPEG 图片不支持原地覆盖全部引用，请保存副本或仅覆盖当前引用。",
                    )
                    .to_string(),
                );
            }
            match overwrite_all_references(vault_root, source_path, expected_scan, &encoded) {
                Ok(res) => SaveExecution::OverwroteAll {
                    path: res.overwritten_path,
                    ref_count: res.affected_references.len(),
                },
                Err(OverwriteAllError::ConcurrentChange { actual, .. }) => SaveExecution::ConcurrentChange(*actual),
                Err(OverwriteAllError::Io(msg)) => SaveExecution::Failed(msg),
            }
        }
    }
}

fn paint_item(item: &AnnotationItem, rect: (f32, f32, f32, f32), rot: Rotation, window: &mut Window, cx: &mut App) {
    let (_, _, sw, sh) = rect;
    let scale_w = |w: f32| (w * (sw.max(sh) / 800.).clamp(0.5, 4.)).max(1.5);
    match item {
        AnnotationItem::Stroke { points, color, width } => {
            if points.len() < 2 {
                if let Some(&p) = points.first() {
                    let pt = norm_to_screen(p, rect, rot);
                    let r = scale_w(*width) * 0.5;
                    window.paint_quad(fill(
                        Bounds::from_corners(point(pt.x - px(r), pt.y - px(r)), point(pt.x + px(r), pt.y + px(r))),
                        hsla_of(*color),
                    ));
                }
                return;
            }
            let mut pb = PathBuilder::stroke(px(scale_w(*width))).with_style(PathStyle::Stroke(StrokeOptions {
                line_width: scale_w(*width),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
            pb.move_to(norm_to_screen(points[0], rect, rot));
            for &p in &points[1..] {
                pb.line_to(norm_to_screen(p, rect, rot));
            }
            if let Ok(path) = pb.build() {
                window.paint_path(path, hsla_of(*color));
            }
        }
        AnnotationItem::Arrow { start, end, color, width } => {
            let w = scale_w(*width);
            let a = norm_to_screen(*start, rect, rot);
            let b = norm_to_screen(*end, rect, rot);
            let dx = f32::from(b.x - a.x);
            let dy = f32::from(b.y - a.y);
            let len = dx.hypot(dy);
            if len < 1. {
                return;
            }
            let (ux, uy) = (dx / len, dy / len);
            let head_len = (w * 4.).max(10.).min(len * 0.6);
            let head_w = head_len * 0.55;
            let base_pt = point(b.x - px(ux * head_len), b.y - px(uy * head_len));
            let left_pt = point(base_pt.x - px(uy * head_w), base_pt.y + px(ux * head_w));
            let right_pt = point(base_pt.x + px(uy * head_w), base_pt.y - px(ux * head_w));
            let mut shaft = PathBuilder::stroke(px(w)).with_style(PathStyle::Stroke(StrokeOptions {
                line_width: w,
                line_cap: LineCap::Round,
                ..Default::default()
            }));
            shaft.move_to(a);
            shaft.line_to(base_pt);
            if let Ok(path) = shaft.build() {
                window.paint_path(path, hsla_of(*color));
            }
            let mut head = PathBuilder::fill();
            head.move_to(b);
            head.line_to(left_pt);
            head.line_to(right_pt);
            head.close();
            if let Ok(path) = head.build() {
                window.paint_path(path, hsla_of(*color));
            }
        }
        AnnotationItem::Rect { start, end, color, width, filled } => {
            let a = norm_to_screen(*start, rect, rot);
            let b = norm_to_screen(*end, rect, rot);
            let bounds = Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)));
            let c = hsla_of(*color);
            if *filled {
                window.paint_quad(fill(bounds, c.opacity(0.25)));
            }
            let w = scale_w(*width);
            let mut pb = PathBuilder::stroke(px(w));
            pb.move_to(bounds.origin);
            pb.line_to(point(bounds.right(), bounds.top()));
            pb.line_to(point(bounds.right(), bounds.bottom()));
            pb.line_to(point(bounds.left(), bounds.bottom()));
            pb.close();
            if let Ok(path) = pb.build() {
                window.paint_path(path, c);
            }
        }
        AnnotationItem::Ellipse { start, end, color, width, filled } => {
            let a = norm_to_screen(*start, rect, rot);
            let b = norm_to_screen(*end, rect, rot);
            let cx_p = f32::from(a.x + b.x) * 0.5;
            let cy_p = f32::from(a.y + b.y) * 0.5;
            let rx = (f32::from(b.x - a.x).abs() * 0.5).max(1.);
            let ry = (f32::from(b.y - a.y).abs() * 0.5).max(1.);
            let c = hsla_of(*color);
            let steps = 48usize;
            if *filled {
                let mut fpb = PathBuilder::fill();
                for i in 0..steps {
                    let ang = std::f32::consts::TAU * (i as f32) / (steps as f32);
                    let pt = point(px(cx_p + rx * ang.cos()), px(cy_p + ry * ang.sin()));
                    if i == 0 { fpb.move_to(pt); } else { fpb.line_to(pt); }
                }
                fpb.close();
                if let Ok(path) = fpb.build() {
                    window.paint_path(path, c.opacity(0.25));
                }
            }
            let mut pb = PathBuilder::stroke(px(scale_w(*width)));
            for i in 0..steps {
                let ang = std::f32::consts::TAU * (i as f32) / (steps as f32);
                let pt = point(px(cx_p + rx * ang.cos()), px(cy_p + ry * ang.sin()));
                if i == 0 { pb.move_to(pt); } else { pb.line_to(pt); }
            }
            pb.close();
            if let Ok(path) = pb.build() {
                window.paint_path(path, c);
            }
        }
        AnnotationItem::TextLabel { pos, text, color, bg_color, font_scale } => {
            if text.trim().is_empty() {
                return;
            }
            let origin = norm_to_screen(*pos, rect, rot);
            let display_scale = (sw.max(sh) / 800.).clamp(0.5, 4.);
            let font_px = (14. * font_scale.clamp(0.5, 4.) * display_scale).round().max(10.);
            let mut style = window.text_style();
            style.font_family = theme::ui_family().into();
            style.color = hsla_of(*color);
            let run = style.to_run(text.len());
            let shaped = window.text_system().shape_line(text.clone().into(), px(font_px), &[run], None);
            let pad_x = px(6.);
            let pad_y = px(3.);
            if let Some(bg) = bg_color {
                let box_bounds = Bounds {
                    origin,
                    size: size(shaped.width + pad_x * 2., px(font_px * 1.35) + pad_y * 2.),
                };
                window.paint_quad(fill(box_bounds, hsla_of(*bg)).corner_radii(px(4.)));
            }
            let _ = shaped.paint(point(origin.x + pad_x, origin.y + pad_y), px(font_px * 1.35), TextAlign::Left, None, window, cx);
        }
    }
}

fn paint_crop_frame(crop: CropRect, rect: (f32, f32, f32, f32), rot: Rotation, window: &mut Window) {
    let (l, t, w, h) = rect;
    let p0 = norm_to_screen(NormPoint::new(crop.left, crop.top), rect, rot);
    let p1 = norm_to_screen(NormPoint::new(crop.right, crop.bottom), rect, rot);
    let cx0 = f32::from(p0.x.min(p1.x));
    let cy0 = f32::from(p0.y.min(p1.y));
    let cx1 = f32::from(p0.x.max(p1.x));
    let cy1 = f32::from(p0.y.max(p1.y));
    let scrim = theme::rgbaf(0, 0, 0, 0.55);
    let rects = [
        Bounds::from_corners(point(px(l), px(t)), point(px(l + w), px(cy0))),
        Bounds::from_corners(point(px(l), px(cy1)), point(px(l + w), px(t + h))),
        Bounds::from_corners(point(px(l), px(cy0)), point(px(cx0), px(cy1))),
        Bounds::from_corners(point(px(cx1), px(cy0)), point(px(l + w), px(cy1))),
    ];
    for r in rects {
        if r.size.width > px(0.) && r.size.height > px(0.) {
            window.paint_quad(fill(r, scrim));
        }
    }
    let mut pb = PathBuilder::stroke(px(2.));
    pb.move_to(point(px(cx0), px(cy0)));
    pb.line_to(point(px(cx1), px(cy0)));
    pb.line_to(point(px(cx1), px(cy1)));
    pb.line_to(point(px(cx0), px(cy1)));
    pb.close();
    if let Ok(path) = pb.build() {
        window.paint_path(path, gpui::white());
    }
}

pub(super) fn render_annotation_canvas(
    state: &AnnotatorState,
    img_rect: (f32, f32, f32, f32),
    cx: &mut Context<Editor>,
) -> AnyElement {
    let items = state.session.doc.items.clone();
    let crop = state.session.doc.crop;
    let rot = state.session.doc.rotation;
    let draft = state.draft.clone();
    let color = state.session.color;
    let width = state.session.stroke_width;
    let (left, top, sw, sh) = img_rect;

    let overlay_paint = canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let r = (left, top, sw, sh);
            for item in &items {
                paint_item(item, r, rot, window, cx);
            }
            if let Some(d) = &draft {
                match d {
                    DraftShape::Stroke(pts) => paint_item(
                        &AnnotationItem::Stroke { points: pts.clone(), color, width },
                        r,
                        rot,
                        window,
                        cx,
                    ),
                    DraftShape::Arrow { start, end } => paint_item(
                        &AnnotationItem::Arrow { start: *start, end: *end, color, width },
                        r,
                        rot,
                        window,
                        cx,
                    ),
                    DraftShape::Rect { start, end } => paint_item(
                        &AnnotationItem::Rect { start: *start, end: *end, color, width, filled: false },
                        r,
                        rot,
                        window,
                        cx,
                    ),
                    DraftShape::Ellipse { start, end } => paint_item(
                        &AnnotationItem::Ellipse { start: *start, end: *end, color, width, filled: false },
                        r,
                        rot,
                        window,
                        cx,
                    ),
                    DraftShape::Crop { start, end } => {
                        if let Some(c) = CropRect::from_points(*start, *end) {
                            paint_crop_frame(c, r, rot, window);
                        }
                    }
                }
            } else if let Some(c) = crop {
                paint_crop_frame(c, r, rot, window);
            }
        },
    )
    .absolute()
    .inset_0();

    let text_box = state.text_anchor.zip(state.text_field.as_ref()).map(|(anchor, (field, _))| {
        let pt = norm_to_screen(anchor, img_rect, rot);
        div()
            .id("ann-text-box")
            .absolute()
            .left(pt.x)
            .top(pt.y)
            .min_w(px(180.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(theme::rgbaf(0x14, 0x15, 0x17, 0.92))
            .border_1()
            .border_color(Theme::primary())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(field.clone())
    });

    div()
        .id("ann-canvas")
        .absolute()
        .inset_0()
        .cursor(CursorStyle::Crosshair)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                e.annotate_pointer_down(ev.position, img_rect, window, cx);
            }),
        )
        .on_mouse_move(cx.listener(move |e, ev: &MouseMoveEvent, _, cx| {
            if ev.pressed_button == Some(MouseButton::Left) {
                e.annotate_pointer_move(ev.position, img_rect, cx);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|e, _, _, cx| {
                cx.stop_propagation();
                e.annotate_pointer_up(cx);
            }),
        )
        .child(overlay_paint)
        .children(text_box)
        .into_any_element()
}

pub(super) fn render_annotate_toolbar(state: &AnnotatorState, vw: f32, cx: &mut Context<Editor>) -> AnyElement {
    let white = gpui::white();
    let active_tool = state.session.tool;
    let active_color = state.session.color;
    let active_width = state.session.stroke_width;
    let can_undo = state.session.can_undo();
    let can_redo = state.session.can_redo();
    let dirty = state.session.is_dirty();

    let tool_btn = |key: &'static str, ic: &'static str, lbl: &'static str, tool: AnnotateTool| {
        let on = active_tool == tool;
        div()
            .id(key)
            .h(px(30.))
            .px(px(8.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap(px(4.))
            .cursor_control()
            .bg(if on { Theme::primary() } else { theme::rgbaf(255, 255, 255, 0.06) })
            .hover(|s| s.bg(if on { Theme::primary() } else { theme::rgbaf(255, 255, 255, 0.16) }))
            .text_size(px(12.))
            .text_color(white)
            .child(icon(ic, 15., white))
            .child(lbl)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, _, cx| {
                    cx.stop_propagation();
                    e.annotate_set_tool(tool, cx);
                }),
            )
    };

    let sep = || div().w(px(1.)).h(px(18.)).mx(px(4.)).bg(theme::rgbaf(255, 255, 255, 0.2));

    let mut swatches = div().flex().items_center().gap(px(4.));
    for (idx, c) in RgbaColor::PALETTE.into_iter().enumerate() {
        let selected = c == active_color;
        swatches = swatches.child(
            div()
                .id(("ann-color", idx))
                .size(px(18.))
                .rounded_full()
                .cursor_control()
                .bg(hsla_of(c))
                .border_2()
                .border_color(if selected { white } else { theme::rgbaf(255, 255, 255, 0.25) })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, _, cx| {
                        cx.stop_propagation();
                        e.annotate_set_color(c, cx);
                    }),
                ),
        );
    }

    let mut widths = div().flex().items_center().gap(px(4.));
    for (idx, w) in AnnotationSession::STROKE_PRESETS.into_iter().enumerate() {
        let selected = (w - active_width).abs() < 0.5;
        let dot = (4. + idx as f32 * 2.5).min(12.);
        widths = widths.child(
            div()
                .id(("ann-w", idx))
                .size(px(24.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_control()
                .bg(if selected { theme::rgbaf(255, 255, 255, 0.22) } else { theme::rgbaf(255, 255, 255, 0.04) })
                .child(div().size(px(dot)).rounded_full().bg(white))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, _, cx| {
                        cx.stop_propagation();
                        e.annotate_set_width(w, cx);
                    }),
                ),
        );
    }

    let bar = div()
        .id("ann-toolbar")
        .px(px(10.))
        .py(px(6.))
        .rounded(px(12.))
        .bg(theme::rgbaf(0x14, 0x15, 0x17, 0.88))
        .border_1()
        .border_color(theme::rgbaf(255, 255, 255, 0.14))
        .shadow(crate::design::shadow::popover())
        .flex()
        .items_center()
        .gap(px(4.))
        .font_family(theme::ui_family())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(tool_btn("ann-pen", "pen-line", pick("Pen", "画笔"), AnnotateTool::Pen))
        .child(tool_btn("ann-arrow", "move", pick("Arrow", "箭头"), AnnotateTool::Arrow))
        .child(tool_btn("ann-rect", "square-plus", pick("Rect", "矩形"), AnnotateTool::Rect))
        .child(tool_btn("ann-ellipse", "circle-filled", pick("Ellipse", "椭圆"), AnnotateTool::Ellipse))
        .child(tool_btn("ann-text", "type", pick("Text", "文字"), AnnotateTool::Text))
        .child(tool_btn("ann-crop", "crop", pick("Crop", "裁剪"), AnnotateTool::Crop))
        .child(
            div()
                .id("ann-rotate")
                .h(px(30.))
                .px(px(8.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(4.))
                .cursor_control()
                .bg(theme::rgbaf(255, 255, 255, 0.06))
                .hover(|s| s.bg(theme::rgbaf(255, 255, 255, 0.16)))
                .text_size(px(12.))
                .text_color(white)
                .child(icon("rotate-ccw-square", 15., white))
                .child(pick("Rotate", "旋转"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, _, cx| {
                        cx.stop_propagation();
                        e.annotate_rotate(cx);
                    }),
                ),
        )
        .child(sep())
        .child(swatches)
        .child(sep())
        .child(widths)
        .child(sep())
        .child(
            div()
                .id("ann-undo")
                .size(px(28.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .when(can_undo, |d| {
                    d.cursor_control()
                        .hover(|s| s.bg(theme::rgbaf(255, 255, 255, 0.16)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|e, _, _, cx| {
                                cx.stop_propagation();
                                e.annotate_undo(cx);
                            }),
                        )
                })
                .when(!can_undo, |d| d.opacity(0.35))
                .child(icon("undo", 16., white)),
        )
        .child(
            div()
                .id("ann-redo")
                .size(px(28.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .when(can_redo, |d| {
                    d.cursor_control()
                        .hover(|s| s.bg(theme::rgbaf(255, 255, 255, 0.16)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|e, _, _, cx| {
                                cx.stop_propagation();
                                e.annotate_redo(cx);
                            }),
                        )
                })
                .when(!can_redo, |d| d.opacity(0.35))
                .child(icon("redo", 16., white)),
        )
        .child(sep())
        .child(
            Button::new("ann-save", ButtonVariant::Primary)
                .sized(ButtonSize::Sm)
                .editor_icon("check")
                .label(pick("Save", "保存"))
                .disabled(!dirty)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, _, cx| {
                        cx.stop_propagation();
                        e.annotate_open_save_modal(cx);
                    }),
                ),
        )
        .child(
            Button::ghost("ann-exit")
                .sized(ButtonSize::Sm)
                .editor_icon("x")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, _, cx| {
                        cx.stop_propagation();
                        e.annotate_exit(cx);
                    }),
                ),
        );

    div()
        .absolute()
        .top(px(if cfg!(target_os = "windows") { crate::app::HEADER_H + 12. } else { 20. }))
        .left_0()
        .w(px(vw))
        .flex()
        .justify_center()
        .child(bar)
        .into_any_element()
}

pub(super) fn render_save_modal(state: &AnnotatorState, cx: &mut Context<Editor>) -> Option<AnyElement> {
    let modal = state.save_modal.as_ref()?;
    let ref_count = modal.scan.references.len();
    let subtitle = crate::localized_format!(
        "当前文档库中有 {} 篇文档引用此图片：",
        "Referenced by {} document(s) in this library:",
        ref_count
    );
    let has_locked_refs = !modal.scan.locked_docs.is_empty();
    let has_encrypted_vault_docs = modal.scan.encrypted_docs_in_vault > 0;
    let overwrite_block_note = if has_locked_refs {
        Some(crate::settings::tr(
            "存在已锁定的引用文档，已禁用“覆盖全部引用”，请保存副本或仅覆盖当前引用。",
            "One or more referencing documents are locked; Overwrite All is disabled. Save a copy or overwrite current reference instead.",
        ))
    } else if has_encrypted_vault_docs {
        Some(crate::settings::tr(
            "文档库中存在加密文档（无法扫描其图片引用），已禁用“覆盖全部引用”。",
            "This library contains encrypted documents whose image references cannot be scanned; Overwrite All is disabled.",
        ))
    } else {
        None
    };

    let mut list = div()
        .id("ann-ref-list")
        .max_h(px(160.))
        .overflow_y_scroll()
        .rounded(px(6.))
        .border_1()
        .border_color(Theme::line_border())
        .bg(Theme::bg_overlay())
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(4.));

    if modal.scan.references.is_empty() {
        list = list.child(
            div()
                .text_size(px(12.))
                .text_color(Theme::text_caption())
                .child(pick("No other document references detected.", "未检测到其他文档引用此图片。")),
        );
    } else {
        for r in &modal.scan.references {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .child(div().text_color(Theme::text()).truncate().child(r.doc_rel_path.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_color(Theme::text_caption())
                            .child(format!("×{}", r.match_count)),
                    ),
            );
        }
    }

    let card = div()
        .id("ann-save-modal")
        .w(px(460.))
        .p(px(18.))
        .rounded(px(12.))
        .bg(Theme::bg_body())
        .border_1()
        .border_color(Theme::line_border())
        .shadow(crate::design::shadow::popover())
        .font_family(theme::ui_family())
        .flex()
        .flex_col()
        .gap(px(12.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Theme::text())
                        .child(pick("Save Image Annotations", "保存图片批注")),
                )
                .child(
                    Button::ghost("ann-modal-close")
                        .sized(ButtonSize::Sm)
                        .editor_icon("x")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|e, _, _, cx| {
                                cx.stop_propagation();
                                e.annotate_close_save_modal(cx);
                            }),
                        ),
                ),
        )
        .child(div().text_size(px(12.5)).text_color(Theme::text_caption()).child(subtitle))
        .child(list)
        .when_some(overwrite_block_note, |d, note| {
            d.child(
                div()
                    .p(px(8.))
                    .rounded(px(6.))
                    .bg(crate::design::color::muted_half())
                    .text_size(px(12.))
                    .text_color(Theme::text_caption())
                    .child(note),
            )
        })
        .when_some(modal.concurrent_warning.clone(), |d, warn| {
            d.child(
                div()
                    .p(px(8.))
                    .rounded(px(6.))
                    .bg(Theme::danger().opacity(0.12))
                    .text_size(px(12.))
                    .text_color(Theme::danger())
                    .child(warn),
            )
        })
        .when_some(modal.error.clone(), |d, err| {
            d.child(
                div()
                    .p(px(8.))
                    .rounded(px(6.))
                    .bg(Theme::danger().opacity(0.12))
                    .text_size(px(12.))
                    .text_color(Theme::danger())
                    .child(err),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(
                    Button::outline("ann-save-copy")
                        .sized(ButtonSize::Sm)
                        .label(pick("Save Copy", "保存副本"))
                        .disabled(modal.saving)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|e, _, window, cx| {
                                cx.stop_propagation();
                                e.annotate_commit_save(SaveMode::Copy, window, cx);
                            }),
                        ),
                )
                .child(
                    Button::outline("ann-save-current")
                        .sized(ButtonSize::Sm)
                        .label(pick("Overwrite Current Ref", "仅覆盖当前引用"))
                        .disabled(modal.saving)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|e, _, window, cx| {
                                cx.stop_propagation();
                                e.annotate_commit_save(SaveMode::CurrentRef, window, cx);
                            }),
                        ),
                )
                .child({
                    let allow_all = can_overwrite_in_place(&state.source_path, state.base_crop)
                        && !has_locked_refs
                        && !has_encrypted_vault_docs;
                    Button::new("ann-save-all", ButtonVariant::Primary)
                        .sized(ButtonSize::Sm)
                        .label(crate::settings::tr("覆盖全部引用", "Overwrite All Refs"))
                        .disabled(modal.saving || !allow_all)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                if allow_all {
                                    e.annotate_commit_save(SaveMode::AllRefs, window, cx);
                                }
                            }),
                        )
                }),
        );

    Some(
        div()
            .id("ann-save-backdrop")
            .absolute()
            .inset_0()
            .bg(theme::rgbaf(0, 0, 0, 0.5))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|e, _, _, cx| {
                    cx.stop_propagation();
                    e.annotate_close_save_modal(cx);
                }),
            )
            .child(card)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        SaveExecution, SaveMode, bake_annotated_image_file, cw_to_lb_rot, execute_save_mode,
        norm_to_screen, screen_to_norm,
    };
    use fdl_core::image_annotate::{
        AnnotationItem, AnnotationSession, NormPoint, RgbaColor, Rotation, scan_image_references,
    };
    use gpui::{point, px};

    #[test]
    fn screen_and_norm_coordinate_mapping_clamps_cleanly() {
        let rect = (100., 50., 400., 200.);
        let mid = screen_to_norm(point(px(300.), px(150.)), rect, Rotation::Deg0);
        assert!((mid.x - 0.5).abs() < 1e-4 && (mid.y - 0.5).abs() < 1e-4);
        let back = norm_to_screen(mid, rect, Rotation::Deg0);
        assert!((f32::from(back.x) - 300.).abs() < 1e-3 && (f32::from(back.y) - 150.).abs() < 1e-3);
        let clamped = screen_to_norm(point(px(-50.), px(999.)), rect, Rotation::Deg0);
        assert_eq!((clamped.x, clamped.y), (0., 1.));
        for rot in [Rotation::Deg90, Rotation::Deg180, Rotation::Deg270] {
            let pt = point(px(220.), px(110.));
            let n = screen_to_norm(pt, rect, rot);
            let round = norm_to_screen(n, rect, rot);
            assert!((f32::from(round.x) - 220.).abs() < 1e-2 && (f32::from(round.y) - 110.).abs() < 1e-2, "{rot:?}");
        }
        assert_eq!(cw_to_lb_rot(Rotation::Deg0), 0);
        assert_eq!(cw_to_lb_rot(Rotation::Deg90), 3);
        assert_eq!(cw_to_lb_rot(Rotation::Deg180), 2);
        assert_eq!(cw_to_lb_rot(Rotation::Deg270), 1);
    }

    #[test]
    fn bake_and_save_modes_verify_png_and_jpeg_outputs_with_image_crate() {
        let dir = fdl_core::vfs::TestDir::new("omn-ui-annotate");
        let r = dir.path();
        std::fs::create_dir_all(r.join(".assets")).unwrap();
        let png_path = r.join(".assets/sample.png");
        let jpg_path = r.join(".assets/sample.jpg");

        let src_img = image::RgbaImage::from_pixel(64, 48, image::Rgba([240, 240, 240, 255]));
        src_img.save(&png_path).unwrap();
        image::DynamicImage::ImageRgba8(src_img)
            .into_rgb8()
            .save_with_format(&jpg_path, image::ImageFormat::Jpeg)
            .unwrap();

        let mut session = AnnotationSession::new();
        session.push_item(AnnotationItem::Arrow {
            start: NormPoint::new(0.1, 0.2),
            end: NormPoint::new(0.9, 0.8),
            color: RgbaColor::RED,
            width: 6.,
        });
        session.push_item(AnnotationItem::Rect {
            start: NormPoint::new(0.2, 0.2),
            end: NormPoint::new(0.6, 0.6),
            color: RgbaColor::BLUE,
            width: 3.,
            filled: true,
        });

        let baked_png = bake_annotated_image_file(&png_path, None, &session.doc).unwrap();
        let dec_png = image::load_from_memory_with_format(&baked_png, image::ImageFormat::Png).unwrap();
        assert_eq!((dec_png.width(), dec_png.height()), (64, 48));

        let mut rot_session = AnnotationSession::new();
        rot_session.push_item(AnnotationItem::Stroke {
            points: vec![NormPoint::new(0.5, 0.5)],
            color: RgbaColor::RED,
            width: 8.,
        });
        rot_session.rotate_cw();
        let cropped_rot_png = bake_annotated_image_file(&png_path, Some([0.25, 0.25, 0.75, 0.75]), &rot_session.doc).unwrap();
        let dec_cr = image::load_from_memory_with_format(&cropped_rot_png, image::ImageFormat::Png).unwrap().into_rgba8();
        assert_eq!((dec_cr.width(), dec_cr.height()), (24, 32));
        let center_px = dec_cr.get_pixel(12, 16);
        assert!(center_px[0] > 200 && center_px[1] < 100, "{center_px:?}");

        let baked_jpg = bake_annotated_image_file(&jpg_path, None, &session.doc).unwrap();
        let mut jd = jpeg_decoder::Decoder::new(std::io::Cursor::new(&baked_jpg));
        let pixels = jd.decode().unwrap();
        let info = jd.info().unwrap();
        assert_eq!((info.width, info.height), (64, 48));
        assert_eq!(pixels.len(), 64 * 48 * 3);

        std::fs::write(r.join("doc1.md"), "![](.assets/sample.png)\n").unwrap();
        std::fs::write(r.join("doc2.md"), "![](.assets/sample.png)\n").unwrap();
        let scan = scan_image_references(r, ".assets/sample.png");
        assert_eq!(scan.references.len(), 2);

        let copy_res = execute_save_mode(SaveMode::Copy, r, &png_path, None, Some(&r.join("doc1.md")), &scan, &session.doc);
        assert!(matches!(copy_res, SaveExecution::SavedCopy { .. }));

        let cur_res = execute_save_mode(SaveMode::CurrentRef, r, &png_path, None, Some(&r.join("doc1.md")), &scan, &session.doc);
        assert!(matches!(cur_res, SaveExecution::OverwroteCurrent { .. }));

        let stale_all = execute_save_mode(SaveMode::AllRefs, r, &png_path, None, Some(&r.join("doc1.md")), &scan, &session.doc);
        assert!(matches!(stale_all, SaveExecution::ConcurrentChange(_)));

        let fresh = scan_image_references(r, ".assets/sample.png");
        let ok_all = execute_save_mode(SaveMode::AllRefs, r, &png_path, None, Some(&r.join("doc2.md")), &fresh, &session.doc);
        assert!(matches!(ok_all, SaveExecution::OverwroteAll { ref_count: 1, .. }));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
