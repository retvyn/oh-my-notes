use super::consts::*;
use super::math::{Point, point_rotate_rads};
use super::mutate::bump_version;
use super::scene::Scene;
use super::sticky::{StickyNoteLayoutOpts, get_sticky_note_layout};
use super::text::*;
use super::text_measure::{Font, Measure, get_approx_min_line_height, get_approx_min_line_width, get_line_height_in_px, get_line_width, normalize_text};
use super::text_wrapping::{WrappedTextLine, get_wrapped_text_lines, js_space};
use super::types::{BoundElement, BoundType, TextAlign, VerticalAlign};
use super::viewport::{Canvas, Viewport, scene_coords_to_viewport_coords};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditView { pub viewport: Viewport, pub canvas: Canvas }

impl EditView {
    pub fn to_view(&self, p: Point) -> Point {
        let [x, y] = scene_coords_to_viewport_coords(p, self.viewport, self.canvas);
        [x - self.canvas.offset_left, y - self.canvas.offset_top]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorPlacement {
    pub width: f64,
    pub anchor: Point,
    pub angle: f64,
    pub zoom: f64,
    pub origin_x: f64,
}

impl EditorPlacement {
    pub fn to_view(&self, p: Point) -> Point {
        let (s, c) = self.angle.sin_cos();
        let (x, y) = ((p[0] + self.origin_x) * self.zoom, p[1] * self.zoom);
        [self.anchor[0] + x * c - y * s, self.anchor[1] + x * s + y * c]
    }
}

fn anchor_ratio(align: TextAlign) -> f64 { match align { TextAlign::Center => 0.5, TextAlign::Right => 1., TextAlign::Left => 0. } }

pub fn get_editor_placement(x: f64, y: f64, text_width: f64, text_height: f64, box_width: f64, wraps: bool, align: TextAlign, angle: f64, zoom: f64,
    to_view: impl Fn(Point) -> Point) -> EditorPlacement {
    let width = if wraps { box_width } else { box_width.ceil() };
    let ratio = anchor_ratio(align);
    let anchor = point_rotate_rads([x + text_width * ratio, y], [x + text_width / 2., y + text_height / 2.], angle);
    EditorPlacement { width, anchor: to_view(anchor), angle, zoom, origin_x: -width * ratio }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox { pub x: f64, pub y: f64, pub width: f64, pub height: f64, pub angle: f64, pub line_height_px: f64, pub align: TextAlign, pub font: Font }

#[derive(Clone, Debug, PartialEq)]
pub struct EditorLayout {
    pub placement: EditorPlacement,
    pub height: f64,
    pub font: Font,
    pub line_height: f64,
    pub text_align: TextAlign,
    pub vertical_align: VerticalAlign,
    pub wraps: bool,
    pub color: String,
    pub opacity: f64,
    pub text: TextBox,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StyleUpdate { pub layout: Option<EditorLayout>, pub resized_containers: Vec<String> }

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeResult {
    pub value: String,
    pub started_wrapping: bool,
    pub sticky_container: Option<String>,
    pub style: StyleUpdate,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubmitOutcome {
    pub is_deleted: bool,
    pub select_id: Option<String>,
    pub capture: bool,
    pub sticky_container: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TextEditSession {
    pub element_id: String,
    pub container_id: Option<String>,
    pub is_existing_element: bool,
    wraps: bool,
    font: Option<Font>,
    done: bool,
}

impl TextEditSession {
    pub fn new(scene: &Scene, element_id: &str, is_existing_element: bool) -> TextEditSession {
        let t = scene.get_element(element_id);
        let wraps = t.is_some_and(|t| t.is_bound_to_container() || t.text().is_some_and(|d| !d.auto_resize));
        TextEditSession { element_id: element_id.into(), container_id: t.and_then(|t| t.container_id()).map(str::to_owned), is_existing_element, wraps, font: None, done: false }
    }

    pub fn wraps(&self) -> bool { self.wraps }

    pub fn update_style(&mut self, scene: &mut Scene, view: &EditView) -> StyleUpdate {
        let mut out = StyleUpdate::default();
        for _ in 0..4 {
            match self.style_pass(scene, view) {
                Pass::Resized(id) => { if !out.resized_containers.contains(&id) { out.resized_containers.push(id); } }
                Pass::Done(l) => { out.layout = l; return out; }
            }
        }
        out.layout = match self.style_pass(scene, view) { Pass::Done(l) => l, Pass::Resized(_) => None };
        out
    }

    fn style_pass(&mut self, scene: &mut Scene, view: &EditView) -> Pass {
        let Some(t) = scene.get_element(&self.element_id).filter(|t| t.is_text()).cloned() else { return Pass::Done(None) };
        let td = t.text().unwrap().clone();
        let [mut cx, mut cy] = [t.x, t.y];
        let container = get_container_element(&t, scene).cloned();
        let (mut width, mut height) = (t.width, t.height);
        if let Some(c) = &container {
            let max_h = get_bound_text_max_height(c, &t);
            if c.is_sticky_note() {
                [cx, cy] = compute_bound_text_position(c, &t, scene);
            } else {
                let props_updated = self.font.is_some_and(|f| f != font_of(&t));
                let original = if props_updated { update_original_container_cache(&c.id, c.height) }
                    else { get_original_container_height_from_cache(&c.id).unwrap_or_else(|| update_original_container_cache(&c.id, c.height)) };
                if !c.is_arrow() && height > max_h {
                    let h = compute_container_dimension_for_bound_text(height, c.ty());
                    scene.mutate_element(&c.id, true, |e| e.height = h);
                    return Pass::Resized(c.id.clone());
                } else if !c.is_arrow() && c.height > original && height < max_h {
                    let h = compute_container_dimension_for_bound_text(height, c.ty());
                    scene.mutate_element(&c.id, true, |e| e.height = h);
                    return Pass::Resized(c.id.clone());
                } else {
                    [cx, cy] = compute_bound_text_position(c, &t, scene);
                }
            }
        }
        let angle = get_text_element_angle(&t, container.as_ref());
        if container.is_some() { width += 0.5; }
        height *= 1.05;
        let font = font_of(&t);
        let wraps = container.is_some() || !td.auto_resize;
        let placement = get_editor_placement(cx, cy, t.width, t.height, width, wraps, td.text_align, angle, view.viewport.zoom, |p| view.to_view(p));
        if !td.auto_resize { self.wraps = true; }
        self.font = Some(font);
        let layout = EditorLayout {
            placement, height, font, line_height: td.line_height, text_align: td.text_align, vertical_align: td.vertical_align, wraps: self.wraps,
            color: t.stroke_color.clone(), opacity: t.opacity / 100.,
            text: TextBox { x: cx, y: cy, width: t.width, height: t.height, angle, line_height_px: get_line_height_in_px(td.font_size, td.line_height), align: td.text_align, font },
        };
        scene.mutate_element(&t.id, true, |e| (e.x, e.y) = (cx, cy));
        Pass::Done(Some(layout))
    }

    pub fn update_element(&mut self, scene: &mut Scene, m: &dyn Measure, next: &str, is_deleted: bool, max_width: f64) -> (bool, Option<String>) {
        let Some(t) = scene.get_element(&self.element_id).filter(|t| t.is_text()).cloned() else { return (false, None) };
        let container = get_container_element(&t, scene).cloned();
        let sticky = container.as_ref().filter(|c| c.is_sticky_note());
        let layout = sticky.map(|c| get_sticky_note_layout(c, Some(&t), &StickyNoteLayoutOpts { original_text: Some(next.into()), ..Default::default() }, m));
        let dims = if layout.is_none() { refresh_text_dimensions(&t, container.as_ref(), scene, Some(next), Some(max_width), m) } else { None };
        if let (Some(c), Some(l)) = (sticky, &layout) { scene.mutate_element(&c.id, true, |e| l.container.apply(e)); }
        scene.mutate_element(&t.id, true, |e| {
            e.is_deleted = is_deleted;
            if let Some(d) = e.text_mut() { d.original_text = next.into(); }
            if let Some(lt) = layout.as_ref().and_then(|l| l.text.as_ref()) { lt.apply(e); } else if let Some(d) = &dims { d.apply(e); }
        });
        let now_wraps = scene.get_element(&t.id).and_then(|e| e.text()).is_some_and(|d| !d.auto_resize);
        (t.text().is_some_and(|d| d.auto_resize) && now_wraps && !is_deleted, sticky.map(|c| c.id.clone()))
    }

    pub fn on_change(&mut self, scene: &mut Scene, m: &dyn Measure, value: &str, max_width: f64, view: &EditView) -> ChangeResult {
        let value = normalize_text(value);
        let (started_wrapping, sticky_container) = self.update_element(scene, m, &value, false, max_width);
        let style = self.update_style(scene, view);
        ChangeResult { value, started_wrapping, sticky_container, style }
    }

    pub fn submit(&mut self, scene: &mut Scene, m: &dyn Measure, value: &str, via_keyboard: bool, max_width: f64) -> Option<SubmitOutcome> {
        if self.done { return None; }
        self.done = true;
        let t = scene.get_element(&self.element_id)?.clone();
        let blank = value.trim_matches(js_space).is_empty();
        if let Some(c) = get_container_element(&t, scene).cloned() {
            if !blank {
                if c.bound_text_id() != Some(t.id.as_str()) {
                    scene.mutate_element(&c.id, true, |e| e.bound_elements.get_or_insert_with(Vec::new).push(BoundElement { id: t.id.clone(), kind: BoundType::Text }));
                } else if c.is_arrow() {
                    scene.mutate_element(&c.id, true, |e| bump_version(e, None));
                }
            } else {
                scene.mutate_element(&c.id, true, |e| if let Some(b) = &mut e.bound_elements { b.retain(|b| b.kind != BoundType::Text) });
            }
            if let Some(t) = scene.get_element(&t.id).cloned() { redraw_text_bounding_box(scene, &t, Some(&c.id), m); }
        }
        let (_, sticky_container) = self.update_element(scene, m, value, blank, max_width);
        Some(SubmitOutcome {
            is_deleted: blank,
            select_id: via_keyboard.then(|| self.container_id.clone().or_else(|| (!blank).then(|| self.element_id.clone()))).flatten(),
            capture: !blank || self.is_existing_element,
            sticky_container,
        })
    }
}

enum Pass { Resized(String), Done(Option<EditorLayout>) }

fn line_start_x(m: &dyn Measure, b: &TextBox, line: &str, rtl: bool) -> (f64, f64) {
    let w = get_line_width(m, line, b.font);
    (match b.align { TextAlign::Center => (b.width - w) / 2., TextAlign::Right => b.width - w, TextAlign::Left if rtl => b.width - w, TextAlign::Left => 0. }, w)
}

fn line_is_rtl(text: &str, offset: usize) -> bool {
    let start = text[..offset.min(text.len())].rfind('\n').map_or(0, |i| i + 1);
    let end = text[offset.min(text.len())..].find('\n').map_or(text.len(), |i| offset + i);
    super::display::is_rtl(&text[start..end])
}

pub fn editor_lines(m: &dyn Measure, b: &TextBox, value: &str, wraps: bool) -> Vec<WrappedTextLine> {
    get_wrapped_text_lines(m, value, b.font, if wraps { b.width } else { f64::INFINITY })
}

pub fn caret_index_at(m: &dyn Measure, b: &TextBox, value: &str, point: Point, wraps: bool) -> usize {
    let [ux, uy] = point_rotate_rads(point, [b.x + b.width / 2., b.y + b.height / 2.], -b.angle);
    let (lx, ly) = (ux - b.x, uy - b.y);
    let lines = editor_lines(m, b, value, wraps);
    let i = ((ly / b.line_height_px).floor().min(lines.len() as f64 - 1.)).max(0.) as usize;
    let line = &lines[i];
    if line.text.is_empty() { return line.start; }
    let rtl = line_is_rtl(value, line.start);
    let (sx, w) = line_start_x(m, b, &line.text, rtl);
    let target = lx - sx;
    let mut best = (0, f64::INFINITY);
    for off in line.text.char_indices().map(|(i, _)| i).chain([line.text.len()]) {
        let before = get_line_width(m, &line.text[..off], b.font);
        let x = if rtl { w - before } else { before };
        if (x - target).abs() < best.1 { best = (off, (x - target).abs()); }
    }
    line.start + best.0
}

pub fn caret_viewport_bounds(m: &dyn Measure, b: &TextBox, value: &str, caret: usize, wraps: bool, to_view: impl Fn(Point) -> Point) -> [f64; 4] {
    let lines = editor_lines(m, b, value, wraps);
    let i = lines.iter().rposition(|l| l.start <= caret).unwrap_or(0);
    let line = &lines[i];
    let rtl = line_is_rtl(value, line.start);
    let (sx, w) = line_start_x(m, b, &line.text, rtl);
    let src = value.get(line.start..line.end).unwrap_or(&line.text);
    let off = caret.min(line.end) - line.start;
    let before = get_line_width(m, src.get(..off).unwrap_or(src), b.font);
    let x = sx + if rtl { w - before } else { before };
    let center = [b.x + b.width / 2., b.y + b.height / 2.];
    let [x1, y1] = to_view(point_rotate_rads([b.x + x, b.y + i as f64 * b.line_height_px], center, b.angle));
    let [x2, y2] = to_view(point_rotate_rads([b.x + x, b.y + (i + 1) as f64 * b.line_height_px], center, b.angle));
    [x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)]
}

pub const TAB_SIZE: usize = 4;

pub fn get_selected_lines_start_indices(value: &str, start: usize, end: usize) -> Vec<usize> {
    let start = value[..start].rfind('\n').map_or(0, |i| i + 1);
    let mut out = vec![];
    let mut at = start;
    for l in value[start..end.max(start)].split('\n') { out.push(at); at += l.len() + 1; }
    out.reverse();
    out
}

pub fn indent(value: &str, start: usize, end: usize) -> (String, usize, usize) {
    let lines = get_selected_lines_start_indices(value, start, end);
    let mut v = value.to_owned();
    for &i in &lines { v.insert_str(i, &" ".repeat(TAB_SIZE)); }
    (v, start + TAB_SIZE, end + TAB_SIZE * lines.len())
}

pub fn outdent(value: &str, start: usize, end: usize) -> (String, usize, usize) {
    let mut v = value.to_owned();
    let mut removed = vec![];
    for i in get_selected_lines_start_indices(value, start, end) {
        let n = v.as_bytes()[i..].iter().take(TAB_SIZE).take_while(|&&b| b == b' ').count();
        if n > 0 { v.replace_range(i..i + n, ""); removed.push(i); }
    }
    let Some(&last) = removed.last() else { return (v, start, end) };
    let s = if start > last { start.saturating_sub(TAB_SIZE).max(last) } else { start };
    (v, s, s.max(end.saturating_sub(TAB_SIZE * removed.len())))
}

pub fn get_max_text_width(view_width: f64, left: f64, right: f64, zoom: f64) -> f64 {
    let w = view_width - left - right;
    (if w > 0. { w / zoom } else { f64::INFINITY }).min(TEXT_MAX_WRAP_WIDTH)
}


pub fn grow_container_for_new_label(scene: &mut Scene, container_id: &str, font: Font, line_height: f64, m: &dyn Measure) -> Option<Point> {
    let c = scene.get_element(container_id)?.clone();
    let w = c.width.max(get_approx_min_line_width(m, font, line_height));
    let h = c.height.max(get_approx_min_line_height(font.size, line_height));
    scene.mutate_element(container_id, true, |e| (e.width, e.height) = (w, h));
    Some([c.x + w / 2., c.y + h / 2.])
}

pub fn new_free_text_position(x: f64, y: f64, font_size: f64, line_height: f64, grid_size: Option<f64>) -> Point {
    match grid_size { Some(g) => [(x / g).floor() * g, (y / g).floor() * g], None => [x, y - get_line_height_in_px(font_size, line_height) / 2.] }
}
