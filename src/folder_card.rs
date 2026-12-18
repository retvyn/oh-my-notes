use fdl_core::vfs::PathExt as _;
use crate::app::{RowMenu, Workspace};
use crate::design::Pointer;
use crate::settings::display_title;
use crate::sidebar_drag::{Fade, Spring};
use crate::store::Entry;
use crate::theme::{self, Theme, craft, ca};
use crate::ui::{TipExt, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use web_time::Instant;

pub(crate) const TAB: f32 = 0.06;
const PAPERS: usize = 3;
const MINI_W: f32 = 110.;
const MINI_H: f32 = MINI_W * 264. / 236.;

#[derive(Default)]
pub(crate) struct FolderCards {
    fx: HashMap<String, FolderFx>,
    hovered: Option<String>,
    pub(crate) drag: Option<CardDrag>,
    pub(crate) file_drop: Option<FileDrop>,
    bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    pub(crate) slots: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    motion: RefCell<HashMap<String, (Spring<2>, Instant)>>,
    papers: RefCell<Papers>,
}

impl FolderCards {
    pub(crate) fn clear_row_bounds(&self) {
        self.bounds.borrow_mut().clear();
        self.slots.borrow_mut().clear();
    }
}

#[derive(Default)]
struct Papers { key: Option<u64>, children: HashMap<String, Vec<usize>>, cards: HashMap<(String, Option<String>), (Vec<Entry>, usize)> }

struct FolderFx {
    open: Fade,
    mouth: Fade,
    papers: [Fade; PAPERS],
    dip: Fade,
    arrival: Option<(String, Spring<4>)>,
    front: Option<String>,
    last: Option<Instant>,
}

impl FolderFx {
    fn new() -> Self {
        Self {
            open: Fade::new(0., 260., 21.),
            mouth: Fade::new(0., 300., 23.),
            papers: [Fade::new(0., 320., 21.), Fade::new(0., 230., 18.), Fade::new(0., 170., 15.5)],
            dip: Fade::new(0., 520., 15.),
            arrival: None,
            front: None,
            last: None,
        }
    }
}

pub(crate) struct CardDrag {
    id: String,
    start: Point<Pixels>,
    at: Point<Pixels>,
    started: bool,
    grab: (f32, f32),
    origin: Bounds<Pixels>,
    rect: Spring<4>,
    over: Option<String>,
    returning: bool,
    last: Option<Instant>,
    slots: Vec<(String, Option<Bounds<Pixels>>)>,
    target: usize,
    chip: bool,
    list: bool,
    excluded: std::collections::HashSet<String>,
}

const CHIP_H: f32 = 40.;
const CHIP_W: f32 = 260.;

#[derive(Clone, Copy, PartialEq)]
enum Face { Sketch, Titled, Content }

#[derive(Clone, Copy)]
struct Paper { cx: f32, cy: f32, w: f32, h: f32, rot: f32, seed: u64 }

#[derive(Clone)]
struct Pose {
    w: f32,
    h: f32,
    lift: f32,
    open: f32,
    yl: f32,
    yr: f32,
    inset: f32,
    papers: Vec<Paper>,
}

fn seed(id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    id.hash(&mut h);
    h.finish()
}

fn rounded(o: Point<Pixels>, c: (f32, f32), w: f32, h: f32, r: f32, rot: f32) -> Option<Path> {
    let mut pb = PathBuilder::fill();
    append_rounded(&mut pb, o, c, w, h, r, rot);
    pb.build().ok()
}

fn append_rounded(pb: &mut PathBuilder, o: Point<Pixels>, c: (f32, f32), w: f32, h: f32, r: f32, rot: f32) {
    let (s, k) = rot.sin_cos();
    let r = r.min(w / 2.).min(h / 2.);
    let mut first = true;
    for (ox, oy, start) in [(w / 2. - r, -h / 2. + r, -90f32), (w / 2. - r, h / 2. - r, 0.), (-w / 2. + r, h / 2. - r, 90.), (-w / 2. + r, -h / 2. + r, 180.)] {
        for i in 0..=6 {
            let a = (start + 15. * i as f32).to_radians();
            let (x, y) = (ox + r * a.cos(), oy + r * a.sin());
            let p = o + point(px(c.0 + x * k - y * s), px(c.1 + x * s + y * k));
            if first { pb.move_to(p); first = false; } else { pb.line_to(p); }
        }
    }
    pb.close();
}

impl Paper {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        let (s, k) = self.rot.sin_cos();
        let (lx, ly) = (x - self.w / 2., y - self.h / 2.);
        (self.cx + lx * k - ly * s, self.cy + lx * s + ly * k)
    }

    fn paint(&self, o: Point<Pixels>, face: Face, window: &mut Window) {
        let b = Bounds::new(o + point(px(self.cx - self.w / 2.), px(self.cy - self.h / 2.)), size(px(self.w), px(self.h)));
        window.paint_drop_shadows(b, Corners::all(px(10.)), &[BoxShadow { color: theme::rgbaf(0, 0, 0, if theme::dark() { 0.3 } else { 0.07 }), offset: point(px(0.), px(3.)), blur_radius: px(10.), spread_radius: px(0.), inset: false }]);
        if let Some(p) = rounded(o, (self.cx, self.cy), self.w + 1., self.h + 1., 10.5, self.rot) { window.paint_path(p, ca(craft::N1000, 0.08)); }
        if let Some(p) = rounded(o, (self.cx, self.cy), self.w, self.h, 10., self.rot) { window.paint_path(p, theme::raised(Theme::bg_body())); }
        let mut rng = self.seed;
        let mut next = || { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; (rng % 1000) as f32 / 1000. };
        if face == Face::Content { return; }
        let pad = 12.;
        let mut y = if face == Face::Titled { 36. } else {
            let len = (self.w - 2. * pad) * (0.42 + 0.3 * next());
            if let Some(p) = rounded(o, self.at(pad + len / 2., 16.), len, 4., 2., self.rot) { window.paint_path(p, ca(craft::N900, 0.55)); }
            30.
        };
        let mut pb = PathBuilder::fill();
        let mut has_lines = false;
        while y < self.h - 14. {
            let full = self.w - 2. * pad;
            let len = if next() < 0.2 { full * (0.3 + 0.3 * next()) } else { full * (0.72 + 0.28 * next()) };
            append_rounded(&mut pb, o, self.at(pad + len / 2., y), len, 3., 1.5, self.rot);
            has_lines = true;
            y += 8.5;
        }
        if has_lines && let Ok(p) = pb.build() { window.paint_path(p, ca(craft::N1000, 0.10)); }
    }
}

fn back_plate(o: Point<Pixels>, p: &Pose, window: &mut Window) {
    if let Some(path) = plate_path(o, p.w, p.h, p.lift) {
        window.paint_path(path, linear_gradient(180., linear_color_stop(ca(craft::N1000, 0.11), 0.), linear_color_stop(ca(craft::N1000, 0.07), 1.)));
    }
}

fn plate_path(o: Point<Pixels>, w: f32, h: f32, lift: f32) -> Option<gpui::Path> {
    let r = 18.;
    let top = TAB * h + lift;
    let tab_top = lift;
    let tab = 0.40 * w;
    let pt = |x: f32, y: f32| o + point(px(x), px(y));
    let mut pb = PathBuilder::fill();
    pb.move_to(pt(0., h - r + lift));
    pb.line_to(pt(0., tab_top + r));
    pb.curve_to(pt(r, tab_top), pt(0., tab_top));
    pb.line_to(pt(tab - 22., tab_top));
    pb.cubic_bezier_to(pt(tab + 14., top), pt(tab - 6., tab_top), pt(tab - 2., top));
    pb.line_to(pt(w - r, top));
    pb.curve_to(pt(w, top + r), pt(w, top));
    pb.line_to(pt(w, h - r + lift));
    pb.curve_to(pt(w - r, h + lift), pt(w, h + lift));
    pb.line_to(pt(r, h + lift));
    pb.curve_to(pt(0., h - r + lift), pt(0., h + lift));
    pb.close();
    pb.build().ok()
}

pub(crate) fn folder_skeleton(w: f32, h: f32, lit: f32) -> impl IntoElement {
    let a = if theme::dark() { 0.10 + 0.08 * lit } else { 0.05 + 0.05 * lit };
    canvas(|_, _, _| {}, move |b, _, window, _| {
        if let Some(path) = plate_path(b.origin, w, h, 0.) { window.paint_path(path, ca(craft::N1000, a)); }
    }).w(px(w)).h(px(h))
}

fn glass(o: Point<Pixels>, p: &Pose, window: &mut Window) {
    let (w, h, r) = (p.w, p.h + p.lift, 18.);
    let (yl, yr, i) = (p.yl + p.lift, p.yr + p.lift, p.inset);
    let step = 0.44 * w;
    let pt = |x: f32, y: f32| o + point(px(x), px(y));
    let edge = |pb: &mut PathBuilder| {
        pb.move_to(pt(i, yl + r));
        pb.curve_to(pt(i + r, yl), pt(i, yl));
        pb.line_to(pt(step - 16., yl));
        pb.cubic_bezier_to(pt(step + 26., yr), pt(step + 6., yl), pt(step + 6., yr));
        pb.line_to(pt(w - i - r, yr));
        pb.curve_to(pt(w - i, yr + r), pt(w - i, yr));
    };
    let lift = -p.lift / 4.;
    window.paint_drop_shadows(Bounds::new(pt(6., yr + 10.), size(px(w - 12.), px(h - yr - 10.))), Corners::all(px(r)),
        &[BoxShadow { color: theme::rgbaf(0, 0, 0, if theme::dark() { 0.35 } else { 0.06 + 0.04 * lift }), offset: point(px(0.), px(8. + 6. * lift)), blur_radius: px(22. + 10. * lift), spread_radius: px(-2.), inset: false }]);
    let mut pb = PathBuilder::fill();
    edge(&mut pb);
    pb.line_to(pt(w, h - r));
    pb.curve_to(pt(w - r, h), pt(w, h));
    pb.line_to(pt(r, h));
    pb.curve_to(pt(0., h - r), pt(0., h));
    pb.close();
    let face = theme::raised(Theme::bg_body());
    if let Ok(path) = pb.build() {
        window.paint_path(path.clone(), linear_gradient(180., linear_color_stop(face.opacity(0.78), 0.), linear_color_stop(face.opacity(0.97), 0.42)));
        window.paint_path(path, linear_gradient(180., linear_color_stop(ca(craft::N1000, 0.012), 0.), linear_color_stop(ca(craft::N1000, 0.035), 1.)));
    }
    let mut hair = PathBuilder::stroke(px(1.));
    edge(&mut hair);
    hair.line_to(pt(w, h - r));
    hair.curve_to(pt(w - r, h), pt(w, h));
    hair.line_to(pt(r, h));
    hair.curve_to(pt(0., h - r), pt(0., h));
    hair.close();
    if let Ok(path) = hair.build() { window.paint_path(path, ca(craft::N1000, 0.07)); }
    let mut lit = PathBuilder::stroke(px(1.5));
    edge(&mut lit);
    if let Ok(path) = lit.build() { window.paint_path(path, theme::rgbaf(255, 255, 255, if theme::dark() { 0.18 } else { 0.85 + 0.15 * p.open.clamp(0., 1.) })); }
}

fn drag_order(d: &CardDrag) -> Vec<&str> {
    let mut order: Vec<&str> = d.slots.iter().map(|(id, _)| id.as_str()).filter(|id| *id != d.id).collect();
    order.insert(d.target.min(order.len()), &d.id);
    order
}

fn aim_reorder(d: &CardDrag, at: Point<Pixels>, takes: &dyn Fn(&str) -> bool) -> (Option<String>, Option<usize>) {
    let order = drag_order(d);
    let placed = d.slots.iter().enumerate().filter_map(|(i, (_, b))| b.map(|b| (i, b)));
    let far = |b: &Bounds<Pixels>| { let (dx, dy) = (f32::from(at.x - b.center().x), f32::from(at.y - b.center().y)); if d.list { dy.abs() } else { dx * dx + dy * dy } };
    let hit = placed.clone().find(|(_, b)| b.contains(&at));
    let Some((k, b)) = hit.or_else(|| placed.min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)))) else { return (None, None) };
    let Some(&occupant) = order.get(k).filter(|o| **o != d.id) else { return (None, None) };
    let (x, y) = (f32::from(at.x - b.left()) / f32::from(b.size.width), f32::from(at.y - b.top()) / f32::from(b.size.height));
    if hit.is_some() && takes(occupant) && (0.25..0.75).contains(if d.list { &y } else { &x }) { return (Some(occupant.to_string()), None); }
    let Some(j) = order.iter().filter(|o| **o != d.id).position(|o| *o == occupant) else { return (None, None) };
    let after = if d.list { y >= 0.5 } else { x >= 0.5 };
    (None, Some(j + usize::from(after)))
}

impl Workspace {
    fn folder_papers(&self, id: &str, front: Option<&String>) -> (Vec<Entry>, usize) {
        let key = self.entries.generation();
        let mut p = self.folder_page.folders.papers.borrow_mut();
        if p.key != Some(key) {
            let _s = crate::devtools::span("papers-index");
            let mut children: HashMap<String, Vec<usize>> = HashMap::new();
            for (i, e) in self.entries.iter().enumerate() {
                if let Some(parent) = &e.meta.parent { children.entry(parent.clone()).or_default().push(i); }
            }
            *p = Papers { key: Some(key), children, cards: HashMap::new() };
        }
        if let Some(c) = p.cards.get(&(id.to_string(), front.cloned())) { return c.clone(); }
        let n = p.children.get(id).map_or(0, Vec::len);
        let mut kids: Vec<&Entry> = vec![];
        self.documents_below(&p.children, id, &mut kids, 0);
        kids.sort_by(|a, b| {
            let lead = |e: &Entry| front.is_some_and(|f| *f == e.id);
            lead(b).cmp(&lead(a)).then(b.meta.opened.max(b.meta.modified).cmp(&a.meta.opened.max(a.meta.modified)))
        });
        let card = (kids.into_iter().take(PAPERS).cloned().collect(), n);
        p.cards.insert((id.to_string(), front.cloned()), card.clone());
        card
    }

    fn documents_below<'a>(&'a self, children: &HashMap<String, Vec<usize>>, id: &str, out: &mut Vec<&'a Entry>, depth: usize) {
        if depth > 32 {
            return;
        }
        for &i in children.get(id).map_or(&[][..], Vec::as_slice) {
            let e = &self.entries[i];
            if e.meta.folder.is_some() {
                self.documents_below(children, &e.id, out, depth + 1);
            } else {
                out.push(e);
            }
        }
    }

    pub(crate) fn render_folder_card(&mut self, e: &Entry, w: f32, card_h: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.folder_card(e, w, card_h, true, window, cx)
    }

    pub(crate) fn render_folder_card_named(&mut self, e: &Entry, w: f32, card_h: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.folder_card(e, w, card_h, false, window, cx)
    }

    fn folder_card(&mut self, e: &Entry, w: f32, card_h: f32, counted: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = e.id.clone();
        let h = card_h;
        if self.card_dragging(&id) {
            return div().id(SharedString::from(format!("page-folder-{id}"))).relative().w_full().min_w_0().h(px(h)).flex().flex_col().justify_end()
                .child(self.record_card(&id))
                .child(crate::ui::squircle_surface(32., Theme::fill_hover()).w_full().h(px(h * (1. - TAB))))
                .into_any_element();
        }
        let hot = self.folder_page.folders.hovered.as_ref() == Some(&id) && self.folder_page.folders.drag.is_none();
        let over = self.folder_page.folders.drag.as_ref().is_some_and(|d| d.started && !d.returning && d.over.as_ref() == Some(&id)) || self.file_drop_over(&id);
        let front = self.folder_page.folders.fx.get(&id).and_then(|f| f.front.clone());
        let (kids, count) = self.folder_papers(&id, front.as_ref());
        let (photos, pictured) = self.folder_cover(&id, if kids.is_empty() { PAPERS } else { 0 }, cx);
        let count = count + pictured;

        let fx = self.folder_page.folders.fx.entry(id.clone()).or_insert_with(FolderFx::new);
        let now = Instant::now();
        let dt = fx.last.replace(now).map_or(1. / 120., |t| now.duration_since(t).as_secs_f32().min(0.032));
        fx.open.to = if hot || over { 1. } else { 0. };
        fx.mouth.to = if over { 1. } else { 0. };
        for p in &mut fx.papers { p.to = fx.open.to + 0.35 * fx.mouth.to; }
        let mut moving = fx.open.step(dt) | fx.mouth.step(dt) | fx.dip.step(dt);
        for p in &mut fx.papers { moving |= p.step(dt); }
        let (o, m, dip) = (fx.open.p, fx.mouth.p, fx.dip.p);
        let lift = -5. * o - 2. * m + 3. * dip;
        let pose_of = |i: usize, r: f32| -> Paper {
            let (rest, rise, part) = [
                ((0.0, 0.16, 0.0), (0.0, -0.07, 0.0), (0.0, -0.03, 0.0)),
                ((0.03, 0.135, 2.5), (0.03, -0.055, 2.0), (0.01, -0.02, 1.5)),
                ((-0.035, 0.115, -3.0), (-0.03, -0.05, -2.5), (-0.01, -0.02, -1.5)),
            ][i];
            let (pw, ph) = (0.80 * w, 0.64 * h);
            let dx = (rest.0 + rise.0 * r + part.0 * m) * w;
            let top = (rest.1 + rise.1 * r + part.1 * m) * h + lift;
            Paper { cx: w / 2. + dx, cy: top + ph / 2., w: pw, h: ph, rot: (rest.2 + rise.2 * r + part.2 * m).to_radians(), seed: 0 }
        };
        let mut papers: Vec<Paper> = if photos.is_empty() { kids.iter().enumerate().map(|(i, k)| Paper { seed: seed(&k.id), ..pose_of(i, fx.papers[i].p) }).collect() }
            else { photos.iter().enumerate().map(|(i, p)| Paper { seed: seed(&p.to_string_lossy()), ..pose_of(i, fx.papers[i].p) }).collect() };
        if let Some((aid, s)) = &mut fx.arrival {
            let t = pose_of(0, fx.papers[0].p);
            s.target = [t.cx - t.w / 2., t.cy - t.h / 2., t.w, t.h];
            let still = !s.step(dt);
            moving |= !still;
            if let Some(first) = papers.first_mut().filter(|_| kids.first().is_some_and(|k| &k.id == aid)) {
                let [x, y, pw, ph] = s.p;
                *first = Paper { cx: x + pw / 2., cy: y + ph / 2., w: pw, h: ph, rot: 0., seed: first.seed };
            }
            if still { fx.arrival = None; }
        }
        if moving { window.request_animation_frame(); }
        let lean = 0.03 * h * o + 0.045 * h * m + 0.05 * h * dip;
        let pose = Pose { w, h, lift, open: o, yl: 0.49 * h + lean, yr: 0.54 * h + lean, inset: -(3. * o + 7. * m), papers };

        let record = self.folder_page.folders.bounds.clone();
        let rid = id.clone();
        let front_face = if kids.first().is_some_and(|k| k.meta.folder.is_none()) || !photos.is_empty() { Face::Content } else { Face::Titled };
        let blank = !photos.is_empty();
        let back = { let pose = pose.clone(); canvas(move |b, _, _| { record.borrow_mut().insert(rid.clone(), b); }, move |b, _, window, _| {
            back_plate(b.origin, &pose, window);
            for (i, p) in pose.papers.iter().enumerate().rev() { p.paint(b.origin, if i == 0 || blank { front_face } else { Face::Sketch }, window); }
        }).absolute().inset_0() };
        let photo = pose.papers.first().zip(photos.first()).map(|(p, path)| {
            div().absolute().left(px(p.cx - p.w / 2.)).top(px(p.cy - p.h / 2.)).w(px(p.w)).h(px(p.h)).p(px(4.)).rounded(px(10.)).overflow_hidden()
                .child(crate::editor::image::picture(path, p.w.max(p.h)).size_full().rounded(px(7.)).object_fit(ObjectFit::Cover))
        });
        let title = pose.papers.first().zip(kids.first()).map(|(p, k)| if front_face == Face::Content {
            div().absolute().left(px(p.cx - p.w / 2.)).top(px(p.cy - p.h / 2.)).w(px(p.w)).h(px(p.h)).rounded(px(10.)).overflow_hidden()
                .child(self.thumb_page(k, 12.))
        } else {
            div().absolute().left(px(p.cx - p.w / 2. + 12.)).top(px(p.cy - p.h / 2. + 10.)).w(px(p.w - 24.))
                .flex().items_center().gap(px(4.)).overflow_hidden()
                .text_size(px((theme::ui_font_small() - 1.).max(10.))).line_height(px(crate::design::text::xs_line())).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                .when_some(k.icon.clone(), |d, em| d.child(div().flex_none().child(em)))
                .when(k.meta.folder.is_some(), |d| d.child(icon("folder", 12., Theme::icon())))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(display_title(&k.title))))
        });
        let front_glass = { let pose = pose.clone(); canvas(|_, _, _| {}, move |b, _, window, _| glass(b.origin, &pose, window)).absolute().inset_0() };
        let menu_on = self.row_menu.as_ref().is_some_and(|r| r.id == id);
        let reveal = if menu_on { 1. } else { (o - m).clamp(0., 1.) };
        let (open_id, menu_id, new_id) = (id.clone(), id.clone(), id.clone());
        let hover_id = id.clone();
        let float = !counted && self.batch.is_none();
        let room = if float { reveal * (2. * crate::design::geo().tool_h + 8.) } else { 0. };
        let label = div().absolute().left(px(16.)).right(px(14.)).bottom(px(14. - lift)).flex().items_end().gap(px(8.))
            .child(div().flex_1().min_w_0().mr(px(room)).flex().flex_col()
                .child(div().text_size(px(theme::ui_font() + 2.)).line_height(px(((theme::ui_font() + 2.) * 1.46).round())).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text())
                    .overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(display_title(&e.title))))
                .when(counted, |d| d.child(div().text_size(px(theme::ui_font_small())).line_height(px(crate::design::text::secondary_line())).text_color(Theme::text_caption())
                    .child(crate::localized_count!(count, "{} 项", "{} item", "{} items", count)))))
            .when(self.batch.is_none(), |d| d.child(div().flex().items_end().gap(px(8.)).when(float, |b| b.absolute().right_0().bottom_0())
                .child(crate::design::Button::outline(SharedString::from(format!("page-fnew-{id}"))).sized(crate::design::ButtonSize::Tool).rounded_full().opacity(reveal)
                    .tip(crate::settings::tr("新建文档", "New document"), None)
                    .child(crate::design::icon("plus", 16., crate::design::color::muted_foreground()).with_transformation(Transformation::scale(size(0.7 + 0.3 * reveal, 0.7 + 0.3 * reveal))))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.new_child(&new_id, window, cx); })))
                .child(self.card_more(e, format!("page-fmore-{id}"), cx).variant(crate::design::ButtonVariant::Outline).sized(crate::design::ButtonSize::Tool).rounded_full().opacity(reveal))));
        let check = self.card_check(e).map(|c| div().absolute().left(px(12.)).top(px(TAB * h + 12. + lift)).child(c));
        div().id(SharedString::from(format!("page-folder-{id}"))).relative().w_full().min_w_0().h(px(h)).cursor_control()
            .on_hover(cx.listener(move |w, on: &bool, _, cx| {
                if *on { w.folder_page.folders.hovered = Some(hover_id.clone()); }
                else if w.folder_page.folders.hovered.as_ref() == Some(&hover_id) { w.folder_page.folders.hovered = None; }
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener({ let id = id.clone(); move |w, ev: &MouseDownEvent, _, cx| {
                if let Some(f) = w.folder_page.folders.fx.get_mut(&id) { f.dip.v += 2.2; }
                if w.batch.is_none() { w.arm_card_drag(&id, ev.position, cx); }
                cx.notify();
            }}))
            .on_click(cx.listener(move |w, ev: &ClickEvent, window, cx| if w.batch.is_some() { w.card_click(&open_id, window, cx) } else if ev.modifiers().secondary(cx) { w.open_in_new_tab(&open_id, false, window, cx) } else { w.try_open(&open_id, window, cx); }))
            .when(self.batch.is_none(), |d| d
                .on_mouse_down(MouseButton::Right, cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                    w.row_menu = Some(RowMenu { id: menu_id.clone(), pos: ev.position, corner: Anchor::TopLeft, sub: false, batch: false, from: None });
                    cx.notify();
                })))
            .child(back).children(photo).children(title).child(front_glass).child(label).children(check)
            .children(crate::devtools::anchor_probe(format!("card:{}", display_title(&e.title))))
            .into_any_element()
    }

    pub(crate) fn record_card(&self, id: &str) -> impl IntoElement {
        let record = self.folder_page.folders.bounds.clone();
        let id = id.to_string();
        canvas(move |b, _, _| { record.borrow_mut().insert(id.clone(), b); }, |_, _, _, _| {}).absolute().inset_0()
    }

    pub(crate) fn arm_card_drag(&mut self, id: &str, at: Point<Pixels>, _cx: &mut Context<Self>) {
        let Some(origin) = self.folder_page.folders.bounds.borrow().get(id).copied() else { return };
        let grab = (((at.x - origin.left()) / origin.size.width).clamp(0., 1.), ((at.y - origin.top()) / origin.size.height).clamp(0., 1.));
        let r = [f32::from(origin.left()), f32::from(origin.top()), f32::from(origin.size.width), f32::from(origin.size.height)];
        let list = !self.folder_page.grid;
        let chip = list || self.entries.iter().any(|e| e.id == id && e.meta.folder.is_some() && e.note.is_none());
        let slots: Vec<_> = if self.manual_page_sort() {
            let placed = self.folder_page.folders.slots.borrow();
            self.level_entries(self.folder_current.as_deref()).iter().map(|e| (e.id.clone(), placed.get(&e.id).copied())).collect()
        } else { vec![] };
        let target = slots.iter().position(|(k, _)| k == id).unwrap_or(0);
        let folder = self.entries.iter().any(|e| e.id == id && e.meta.folder.is_some());
        let excluded = if folder { crate::tree::Tree::new(&self.entries).subtree(id).into_iter().collect() } else { Default::default() };
        self.folder_page.folders.drag = Some(CardDrag { id: id.to_string(), start: at, at, started: false, grab, origin, rect: Spring::new(r), over: None, returning: false, last: None, slots, target, chip, list, excluded });
    }

    fn drag_offset(&self, id: &str) -> [f32; 2] {
        let Some(d) = self.folder_page.folders.drag.as_ref().filter(|d| d.started && !d.returning && !d.slots.is_empty()) else { return [0., 0.] };
        let (Some(from), Some(to)) = (d.slots.iter().position(|(k, _)| k == id), drag_order(d).iter().position(|k| *k == id)) else { return [0., 0.] };
        match (d.slots[from].1, d.slots.get(to).and_then(|s| s.1)) {
            (Some(a), Some(b)) => [f32::from(b.left() - a.left()), f32::from(b.top() - a.top())],
            _ => [0., 0.],
        }
    }

    pub(crate) fn card_motion(&self, id: &str, child: AnyElement) -> AnyElement {
        let target = self.drag_offset(id);
        let now = Instant::now();
        let mut motions = self.folder_page.folders.motion.borrow_mut();
        let (spring, last) = motions.entry(id.to_string()).or_insert((Spring::new([0., 0.]), now));
        spring.target = target;
        let dt = now.duration_since(*last).as_secs_f32().min(0.032);
        *last = now;
        let moving = spring.step(dt);
        let [x, y] = spring.p;
        if !moving && target == [0., 0.] { motions.remove(id); }
        let (slots, key) = (self.folder_page.folders.slots.clone(), id.to_string());
        div().relative().w_full().min_w_0()
            .child(canvas(move |b, _, _| { slots.borrow_mut().insert(key.clone(), b); }, move |_, _, window, _| if moving { window.request_animation_frame(); }).absolute().inset_0())
            .child(div().relative().left(px(x)).top(px(y)).child(child)
                .when(self.page_nav.lit.borrow().as_deref() == Some(id), |d| d.child(crate::design::focus::ring(crate::ui::ROW_RADIUS + 4.))))
            .into_any_element()
    }

    fn settle_card_motion(&self, order: &[&str]) {
        let Some(d) = self.folder_page.folders.drag.as_ref() else { return };
        let mut motions = self.folder_page.folders.motion.borrow_mut();
        for (to, id) in order.iter().enumerate() {
            let (Some(from), Some((spring, _))) = (d.slots.iter().position(|(k, _)| k == id), motions.get_mut(*id)) else { continue };
            if let (Some(a), Some(b)) = (d.slots[from].1, d.slots.get(to).and_then(|s| s.1)) {
                spring.p[0] -= f32::from(b.left() - a.left()); spring.p[1] -= f32::from(b.top() - a.top());
            }
            spring.target = [0., 0.];
        }
    }

    pub(crate) fn track_card_press(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(d) = self.folder_page.folders.drag.as_mut().filter(|d| !d.started) else { return };
        if ev.pressed_button != Some(MouseButton::Left) { self.folder_page.folders.drag = None; return; }
        d.at = ev.position;
        if f32::from(d.at.x - d.start.x).hypot(f32::from(d.at.y - d.start.y)) >= 5. {
            d.started = true;
            self.row_menu = None;
            cx.notify();
        }
    }

    pub(crate) fn card_drop_over(&self, id: &str) -> bool {
        self.folder_page.folders.drag.as_ref().is_some_and(|d| d.started && !d.returning && d.over.as_deref() == Some(id))
    }

    pub(crate) fn card_dragging(&self, id: &str) -> bool {
        self.folder_page.folders.drag.as_ref().is_some_and(|d| d.started && d.id == id)
    }

    fn move_card_drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.folder_page.folders.drag.as_ref().is_some_and(|d| d.started && !d.returning) { return; }
        let shown = self.level_entries(self.folder_current.as_deref());
        let takes = |id: &str| self.folder_page.folders.drag.as_ref().is_some_and(|d| id != d.id && !d.excluded.contains(id)) && shown.iter().any(|e| e.id == id && e.meta.folder.is_some() && e.note.is_none());
        let (over, target) = match self.folder_page.folders.drag.as_ref().filter(|d| !d.slots.is_empty()) {
            Some(d) => aim_reorder(d, at, &takes),
            None => (shown.iter().filter(|e| takes(&e.id))
                .find(|e| self.folder_page.folders.bounds.borrow().get(&e.id).is_some_and(|b| b.contains(&at)))
                .map(|e| e.id.clone()), None),
        };
        let pages = self.doc_drop_at(at, true);
        let (over, target) = if pages.is_some() { (None, self.folder_page.folders.drag.as_ref().and_then(|d| d.slots.iter().position(|(k, _)| *k == d.id))) } else { (over, target) };
        self.tabs.doc_drop = pages;
        let Some(d) = self.folder_page.folders.drag.as_mut() else { return };
        d.at = at;
        if let Some(t) = target { d.target = t; }
        if over != d.over {
            if let Some(f) = over.as_ref().and_then(|k| self.folder_page.folders.fx.get_mut(k)) { f.dip.v -= 1.6; }
            d.over = over;
        }
        cx.notify();
    }

    fn rest_rect(d: &CardDrag) -> [f32; 4] {
        let o = d.origin;
        if !d.chip { return [f32::from(o.left()), f32::from(o.top()), f32::from(o.size.width), f32::from(o.size.height)]; }
        let w = CHIP_W.min(f32::from(o.size.width));
        let x = f32::from(o.left()) + if d.list { 0. } else { (f32::from(o.size.width) - w) / 2. };
        [x, f32::from(o.top()) + (f32::from(o.size.height) - CHIP_H) / 2., w, CHIP_H]
    }

    pub(crate) fn has_card_drag(&self) -> bool { self.folder_page.folders.drag.is_some() }

    fn let_go_card_on_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let id = self.folder_page.folders.drag.as_ref().filter(|d| d.started && !d.returning).map(|d| d.id.clone());
        let (Some(at), Some(id)) = (self.tabs.doc_drop.take(), id) else { return false };
        self.folder_page.folders.drag = None;
        self.open_dropped(vec![id], at, window, cx);
        true
    }

    pub(crate) fn cancel_card_drag(&mut self, cx: &mut Context<Self>) {
        self.tabs.doc_drop = None;
        self.folder_page.folders.drag = None;
        cx.notify();
    }

    fn end_card_drag(&mut self, cx: &mut Context<Self>) {
        self.tabs.doc_drop = None;
        let Some(d) = self.folder_page.folders.drag.as_ref().filter(|d| d.started && !d.returning) else { self.folder_page.folders.drag = None; return };
        let target = d.over.clone().and_then(|f| self.folder_page.folders.bounds.borrow().get(&f).copied().map(|b| (f, b)));
        let source = d.slots.iter().position(|(k, _)| *k == d.id);
        if target.is_none() && source.is_some_and(|s| s != d.target) {
            let (id, order) = (d.id.clone(), drag_order(d).into_iter().map(str::to_string).collect::<Vec<_>>());
            let before = order.iter().skip_while(|k| **k != id).nth(1).cloned();
            let [x, y, ..] = d.rect.p;
            let landing = d.slots.get(d.target).and_then(|s| s.1).map(|b| [x - f32::from(b.left()), y - f32::from(b.top())]);
            self.settle_card_motion(&order.iter().map(String::as_str).collect::<Vec<_>>());
            if let Some(p) = landing {
                self.folder_page.folders.motion.borrow_mut().insert(id.clone(), (Spring::from_to(p, [0., 0.]), Instant::now()));
            }
            self.folder_page.folders.drag = None;
            self.reorder_page_item(&id, before, cx);
            return;
        }
        let Some((folder, b)) = target else {
            let Some(d) = self.folder_page.folders.drag.as_mut() else { return };
            d.returning = true;
            d.rect.target = Self::rest_rect(d);
            cx.notify();
            return;
        };
        let id = d.id.clone();
        let [x, y, w, h] = d.rect.p;
        let local = [x - f32::from(b.left()), y - f32::from(b.top()), w, h];
        let rest: Vec<&str> = d.slots.iter().map(|(k, _)| k.as_str()).filter(|k| *k != id).collect();
        self.settle_card_motion(&rest);
        self.folder_page.folders.drag = None;
        let fx = self.folder_page.folders.fx.entry(folder.clone()).or_insert_with(FolderFx::new);
        fx.arrival = Some((id.clone(), Spring::new(local)));
        fx.front = Some(id.clone());
        fx.dip.v += 5.5;
        self.move_into_folder(&id, &folder, cx);
    }

    pub(crate) fn render_card_drag_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(self.view, crate::app::View::Default | crate::app::View::Folder) { self.folder_page.folders.drag = None; return None; }
        let now = Instant::now();
        let dt = self.folder_page.folders.drag.as_ref().and_then(|d| d.last).map_or(1. / 120., |t| now.duration_since(t).as_secs_f32().min(0.032));
        let folder_bounds = self.folder_page.folders.drag.as_ref().and_then(|d| d.over.clone()).and_then(|f| self.folder_page.folders.bounds.borrow().get(&f).copied());
        let d = self.folder_page.folders.drag.as_mut().filter(|d| d.started)?;
        d.last = Some(now);
        if !d.returning {
            let (w, h) = if d.chip { (CHIP_W.min(f32::from(d.origin.size.width)), CHIP_H) } else { (MINI_W, MINI_H) };
            let grab_x = if d.chip { (d.grab.0 * f32::from(d.origin.size.width)).min(w - 24.).max(24.) / w } else { d.grab.0 };
            let (mut x, mut y) = (f32::from(d.at.x) - grab_x * w, f32::from(d.at.y) - if d.chip { 0.5 } else { d.grab.1 } * h);
            if let Some(b) = folder_bounds {
                let (fx, fy) = if d.list { (x, f32::from(b.center().y) - h / 2.) } else { (f32::from(b.center().x) - w / 2., f32::from(b.top()) + 0.56 * f32::from(b.size.height) - h) };
                x += (fx - x) * 0.45; y += (fy - y) * 0.45;
            }
            d.rect.target = [x, y, w, h];
        }
        let moving = d.rect.step(dt);
        if d.returning && !moving { self.folder_page.folders.drag = None; cx.notify(); return None; }
        window.request_animation_frame();
        let [x, y, w, h] = d.rect.p;
        let e = self.entries.iter().find(|e| e.id == d.id)?.clone();
        let chip = d.chip;
        let paper = Paper { cx: w / 2., cy: h / 2., w, h, rot: 0., seed: seed(&e.id) };
        let lines = canvas(|_, _, _| {}, move |b, _, window, _| paper.paint(b.origin, Face::Sketch, window)).absolute().inset_0();
        let face = chip.then(|| div().size_full().flex().items_center().pr(px(10.)).rounded(px(10.)).bg(theme::raised(Theme::bg_body())).text_color(Theme::text())
            .child(crate::sidebar_drag::row_face(&e).pl(px(10.))));
        let layer = div().id("page-drag-overlay").absolute().inset_0().occlude().cursor(CursorStyle::ClosedHand)
            .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button != Some(MouseButton::Left) { w.cancel_card_drag(cx); return; }
                w.move_card_drag(ev.position, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|w, ev: &MouseUpEvent, window, cx| {
                let p = ev.position;
                let size = window.viewport_size();
                if p.x < px(0.) || p.y < px(0.) || p.x >= size.width || p.y >= size.height { w.cancel_card_drag(cx); return; }
                w.move_card_drag(p, cx);
                if !w.let_go_card_on_pages(window, cx) { w.end_card_drag(cx); }
            }))
            .children(self.render_doc_drop(false, window))
            .child(div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
                .shadow(crate::design::shadow::toast()).rounded(px(10.))
                .map(|d| match face { Some(f) => d.child(f), None => d.child(lines) }))
            .children(self.render_doc_drop(true, window));
        Some(deferred(layer).with_priority(5).into_any_element())
    }
}

pub(crate) struct FileDrop {
    paths: Vec<std::path::PathBuf>,
    md: usize,
    xml: usize,
    csv: usize,
    sy: usize,
    dirs: usize,
    other: usize,
    at: Point<Pixels>,
    over: Option<String>,
    zone: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    drop_at: Point<Pixels>,
    inside: bool,
    show: Fade,
    veil: Fade,
    arm: Fade,
    dip: Fade,
    land: Fade,
    shake: Fade,
    rise: [Fade; PAPERS],
    tilt: Spring<2>,
    landed: Option<Option<String>>,
    leaving: bool,
    born: Instant,
    last: Option<Instant>,
}

const ART_W: f32 = 196.;
const ART_H: f32 = 168.;

impl FileDrop {
    fn new(paths: Vec<std::path::PathBuf>) -> Self {
        let (mut md, mut xml, mut csv, mut sy, mut dirs, mut other) = (0, 0, 0, 0, 0, 0);
        for p in &paths {
            if p.fs_is_dir() { dirs += 1; }
            else if crate::local_files::is_markdown_path(p) { md += 1; }
            else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml")) { xml += 1; }
            else if crate::transfer::is_csv_path(p) { csv += 1; }
            else if crate::transfer::is_siyuan_zip(p) { sy += 1; }
            else { other += 1; }
        }
        Self {
            paths, md, xml, csv, sy, dirs, other, at: point(px(0.), px(0.)), over: None, zone: Default::default(), inside: false, drop_at: point(px(0.), px(0.)),
            show: Fade::new(0., 240., 21.), veil: Fade::new(0., 160., 25.), arm: Fade::new(0., 300., 23.),
            dip: Fade::new(0., 520., 15.), land: Fade::new(0., 150., 21.), shake: Fade::new(0., 700., 9.),
            rise: [Fade::new(0., 320., 21.), Fade::new(0., 210., 17.), Fade::new(0., 140., 14.)],
            tilt: Spring::new([0., 0.]), landed: None, leaving: false, born: Instant::now(), last: None,
        }
    }

    fn importable(&self) -> usize { self.md + self.xml + self.csv + self.sy + self.dirs }

    pub(crate) fn leave(&mut self) { if self.landed.is_none() { self.leaving = true; } }

    fn summary(&self) -> String {
        let mut parts = vec![];
        if self.md > 0 { parts.push(crate::localized_count!(self.md, "{} 个 Markdown 文件", "{} Markdown file", "{} Markdown files", self.md)); }
        if self.xml > 0 { parts.push(crate::localized_count!(self.xml, "{} 个 DocxXML 文件", "{} DocxXML file", "{} DocxXML files", self.xml)); }
        if self.csv > 0 { parts.push(crate::localized_count!(self.csv, "{} 个 CSV 文件", "{} CSV file", "{} CSV files", self.csv)); }
        if self.sy > 0 { parts.push(crate::localized_count!(self.sy, "{} 个思源笔记导出包", "{} SiYuan export", "{} SiYuan exports", self.sy)); }
        if self.dirs > 0 { parts.push(crate::localized_count!(self.dirs, "{} 个文件夹", "{} folder", "{} folders", self.dirs)); }
        if self.other > 0 && !parts.is_empty() { parts.push(crate::localized_format!("{} 个不支持的文件会被跳过", "{} unsupported skipped", self.other)); }
        parts.join(" · ")
    }

    fn tag(&self) -> Option<&'static str> {
        if self.md > 0 { Some("MD") } else if self.xml > 0 { Some("XML") } else if self.csv > 0 { Some("CSV") } else if self.sy > 0 { Some("SY") } else { None }
    }
}

impl Workspace {
    pub(crate) fn file_drag_move(&mut self, ev: &DragMoveEvent<ExternalPaths>, cx: &mut Context<Self>) {
        if !ev.bounds.contains(&ev.event.position) {
            if let Some(d) = self.folder_page.folders.file_drop.as_mut() { d.leave(); cx.notify(); }
            return;
        }
        let paths = ev.drag(cx).paths().to_vec();
        self.file_drag_at(ev.event.position, paths, cx);
    }

    pub(crate) fn file_drag_at(&mut self, at: Point<Pixels>, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        if !matches!(self.view, crate::app::View::Default | crate::app::View::Folder) { return; }
        let fresh = self.folder_page.folders.file_drop.as_ref().is_none_or(|d| d.landed.is_some());
        if fresh { self.folder_page.folders.file_drop = Some(FileDrop::new(paths)); }
        let shown = self.level_entries(self.folder_current.as_deref());
        let over = shown.iter().filter(|e| e.meta.folder.is_some() && e.note.is_none())
            .find(|e| self.folder_page.folders.bounds.borrow().get(&e.id).is_some_and(|b| b.contains(&at)))
            .map(|e| e.id.clone());
        let Some(d) = self.folder_page.folders.file_drop.as_mut() else { return };
        d.leaving = false;
        if over != d.over {
            if let Some(f) = over.as_ref().and_then(|k| self.folder_page.folders.fx.get_mut(k)) { f.dip.v -= 1.6; }
            d.over = over;
        }
        d.at = at;
        d.inside = d.zone.get().is_some_and(|z| z.contains(&at));
        cx.notify();
    }

    pub(crate) fn file_dropped(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.file_drop_paths(paths.paths().to_vec(), window, cx);
    }

    pub(crate) fn file_drop_paths(&mut self, paths: Vec<std::path::PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.view, crate::app::View::Default | crate::app::View::Folder) { return; }
        if self.store.loading() {
            self.folder_page.folders.file_drop = None;
            let open: Vec<_> = paths.into_iter().filter(|p| p.fs_is_dir() || crate::local_files::is_markdown_path(p)).collect();
            if open.is_empty() { self.still_loading(cx); } else { self.open_paths(&open, crate::local_files::Landing::Tab, window, cx); }
            return;
        }
        if self.folder_page.folders.file_drop.is_none() { self.folder_page.folders.file_drop = Some(FileDrop::new(paths)); }
        let page = if self.view == crate::app::View::Folder { self.folder_current.clone() } else { None };
        let Some(d) = self.folder_page.folders.file_drop.as_mut() else { return };
        if d.importable() == 0 {
            d.shake.v += 34.;
            d.leaving = true;
            cx.notify();
            return;
        }
        let target = d.over.clone().or(page);
        d.landed = Some(target.clone());
        d.drop_at = d.at;
        d.land.to = 1.;
        d.dip.v += 5.5;
        if let Some(f) = d.over.as_ref().and_then(|k| self.folder_page.folders.fx.get_mut(k)) { f.dip.v += 5.5; }
        let paths: Vec<_> = d.paths.iter().filter(|p| p.fs_is_dir() || crate::local_files::is_markdown_path(p) || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml"))
            || crate::transfer::is_csv_path(p) || crate::transfer::is_siyuan_zip(p)).cloned().collect();
        if !paths.is_empty() { self.import_paths(&paths, target, false, window, cx); }
        cx.notify();
    }

    pub(crate) fn file_drop_over(&self, id: &str) -> bool {
        self.folder_page.folders.file_drop.as_ref().is_some_and(|d| d.landed.is_none() && !d.leaving && d.importable() > 0 && d.over.as_deref() == Some(id))
    }

    pub(crate) fn render_file_drop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(self.view, crate::app::View::Default | crate::app::View::Folder) { self.folder_page.folders.file_drop = None; return None; }
        let dragging = cx.has_active_drag() || crate::devtools::file_drag();
        let target_title = |w: &Self, id: Option<&String>| id.and_then(|id| w.entries.iter().find(|e| &e.id == id)).map(|e| display_title(&e.title))
            .unwrap_or_else(|| w.front_top_name());
        let page = if self.view == crate::app::View::Folder { self.folder_current.clone() } else { None };
        let d = self.folder_page.folders.file_drop.as_ref()?;
        let place = target_title(self, d.landed.clone().flatten().as_ref().or(d.over.as_ref()).or(page.as_ref()));
        let d = self.folder_page.folders.file_drop.as_mut()?;
        if !dragging && d.landed.is_none() { d.leaving = true; }
        let now = Instant::now();
        let dt = d.last.replace(now).map_or(1. / 120., |t| now.duration_since(t).as_secs_f32().min(0.032));
        let reject = d.importable() == 0;
        let over = d.over.is_some() && !reject && d.landed.as_ref().is_none_or(|t| t.is_some() && *t == d.over);
        d.show.to = if d.leaving { 0. } else { 1. };
        d.veil.to = if d.leaving { 0. } else if over { 0.12 } else { 1. };
        d.arm.to = if !reject && !d.leaving && (d.inside || d.landed.is_some()) { 1. } else { 0. };
        for (i, r) in d.rise.iter_mut().enumerate() { r.to = if d.leaving && d.landed.is_none() { 0. } else { 1. - 0.12 * i as f32 }; }
        let zone = d.zone.get();
        d.tilt.target = match zone.filter(|_| d.inside && d.landed.is_none()) {
            Some(z) => [((d.at.x - z.center().x) / (z.size.width / 2.)).clamp(-1., 1.), ((d.at.y - z.center().y) / (z.size.height / 2.)).clamp(-1., 1.)],
            None => [0., 0.],
        };
        for f in [&mut d.show, &mut d.veil, &mut d.arm, &mut d.dip, &mut d.land, &mut d.shake] { f.step(dt); }
        d.tilt.step(dt);
        for r in &mut d.rise { r.step(dt); }
        if d.landed.is_some() && d.land.p > 0.97 && !d.leaving { d.leaving = true; }
        if d.leaving && d.show.p < 0.01 && d.veil.p < 0.01 { self.folder_page.folders.file_drop = None; cx.notify(); return None; }
        window.request_animation_frame();

        let (show, lit, land, dip) = (d.show.unit(), d.arm.p, d.land.p, d.dip.p);
        let arm = 0.3 * lit;
        let t = d.born.elapsed().as_secs_f32();
        let breath = 0.5 + 0.5 * (t * std::f32::consts::TAU / 1.8).sin();
        let shake = d.shake.p * (t * 46.).sin() * 0.35;
        let n = d.importable().clamp(1, PAPERS);
        let (w, h) = (ART_W, ART_H);
        let (o, m) = (arm.max(0.35 * show), arm);
        let lift = -5. * o - 2. * m + 3. * dip + 6. * land;
        let [tx, ty] = d.tilt.p;
        let pose_of = |i: usize, r: f32| -> Paper {
            let (rest, rise, part) = [
                ((0.0, 0.16, 0.0), (0.0, -0.07, 0.0), (0.0, -0.03, 0.0)),
                ((0.03, 0.135, 2.5), (0.03, -0.055, 2.0), (0.06, -0.02, 4.0)),
                ((-0.035, 0.115, -3.0), (-0.03, -0.05, -2.5), (-0.06, -0.02, -4.0)),
            ][i];
            let (pw, ph) = (0.62 * w, 0.62 * h);
            let up = r * (1.6 + 1.1 * arm) - 2.4 * land;
            let dx = (rest.0 + rise.0 * up + part.0 * m) * w + tx * (5. + 3. * i as f32) * (1. - land);
            let top = (rest.1 + rise.1 * up + part.1 * m) * h + lift + ty * 3. * (1. - land);
            Paper { cx: w / 2. + dx, cy: top + ph / 2., w: pw, h: ph, rot: (rest.2 + rise.2 * up + part.2 * m + 2.5 * tx * (1. - land)).to_radians(), seed: 7 + i as u64 }
        };
        let papers: Vec<Paper> = (0..n).map(|i| pose_of(i, d.rise[i].p)).collect();
        let lean = 0.03 * h * o + 0.045 * h * m + 0.05 * h * dip;
        let pose = Pose { w, h, lift, open: o, yl: 0.49 * h + lean, yr: 0.54 * h + lean, inset: -(3. * o + 7. * m), papers };
        let tag = d.tag();
        let first = d.paths.iter().find(|p| match tag { Some("MD") => crate::local_files::is_markdown_path(p), Some("CSV") => crate::transfer::is_csv_path(p), Some(_) => p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml")), None => p.fs_is_dir() })
            .or(d.paths.first()).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let summary = d.summary();
        let record = d.zone.clone();
        let (at, drop_at, landed, veil_p, shake_x) = (d.at, d.drop_at, d.landed.is_some(), d.veil.p, shake * 18.);

        let accent = Theme::primary();
        let quiet = if reject { 1. } else { 0. };
        let (title, sub) = if reject {
            (crate::settings::tr("这些文件不能导入", "These files can't be imported").to_string(), crate::settings::tr("支持 Markdown、DocxXML 文件和文件夹", "Markdown, DocxXML files and folders are supported").to_string())
        } else if d.landed.is_some() {
            (crate::localized_format!("已复制到「{}」", "Copied into “{}”", place), crate::settings::tr("原文件没有改动", "The originals are untouched").to_string())
        } else {
            let _ = over;
            (crate::localized_format!("松手即复制到「{}」", "Release to copy into “{}”", place), crate::localized_format!("{} · 原文件不变", "{} · originals untouched", summary))
        };
        let back = { let pose = pose.clone(); canvas(|_, _, _| {}, move |b, _, window, _| {
            back_plate(b.origin, &pose, window);
            for (i, p) in pose.papers.iter().enumerate().rev() { p.paint(b.origin, if i == 0 { Face::Titled } else { Face::Sketch }, window); }
        }).absolute().inset_0() };
        let chip = pose.papers.first().copied().map(|p| div().absolute().left(px(p.cx - p.w / 2. + 10.)).top(px(p.cy - p.h / 2. + 9.)).w(px(p.w - 20.))
            .flex().items_center().gap(px(5.)).overflow_hidden()
            .map(|d| match tag {
                Some(t) => d.child(div().flex_none().px(px(4.)).h(px(14.)).rounded(px(4.)).bg(accent).flex().items_center()
                    .text_size(px(8.5)).line_height(px(12.)).font_weight(FontWeight::BOLD).text_color(gpui::white()).child(t)),
                None => d.child(icon("folder", 12., Theme::icon())),
            })
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(10.)).line_height(px(14.))
                .font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(ui_text(first.clone()))));
        let front = { let pose = pose.clone(); canvas(|_, _, _| {}, move |b, _, window, _| glass(b.origin, &pose, window)).absolute().inset_0() };
        let grow = 0.9 + 0.1 * show + 0.05 * lit;
        let art = div().relative().flex_none().w(px(w)).h(px(h)).ml(px(shake_x)).opacity(1. - 0.35 * quiet)
            .child(back).children(chip).child(front);
        let middle = div().relative().flex().flex_col().items_center().gap(px(6.))
            .opacity(show * (0.08 + 0.92 * ((veil_p - 0.12) / 0.88).clamp(0., 1.)).min(show))
            .child(div().relative().flex_none().w(px(w * grow)).h(px(h * grow)).flex().items_center().justify_center()
                .child(div().absolute().left(px(w * grow / 2. - 40.)).top(px(h * grow / 2. - 30.)).size(px(80.)).rounded_full()
                    .shadow(vec![BoxShadow { color: if reject { ca(craft::N1000, 0.06) } else { accent.opacity(0.10 + 0.10 * lit + 0.06 * breath) }, offset: point(px(0.), px(0.)), blur_radius: px(90.), spread_radius: px(40. + 24. * lit), inset: false }]))
                .child(art))
            .child(div().mt(px(14.)).text_size(px(theme::ui_font() + 5.)).line_height(px(theme::ui_font() + 13.)).font_weight(FontWeight::SEMIBOLD)
                .text_color(if reject { Theme::text_caption() } else { Theme::text() }).child(ui_text(title)))
            .child(div().text_size(px(theme::ui_font())).line_height(px(crate::design::text::primary_line())).text_color(Theme::text_caption()).child(ui_text(sub)));
        let flare = if landed { (land * std::f32::consts::PI).sin().max(0.) } else { 0. };
        let edge = canvas(move |b, _, _| record.set(Some(b)), move |b, _, window, _| window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
            let tint = if reject { ca(craft::N1000, 1.) } else { accent };
            let clear = tint.opacity(0.);
            let (x0, y0, wd, ht) = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
            let rect = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(px(x), px(y)), size(px(w.max(0.)), px(h.max(0.))));
            let inset = 22. + 30. * (1. - show);
            let r: f32 = 88.;
            let ring = rect(x0 + inset + shake_x * 0.4, y0 + inset, wd - 2. * inset, ht - 2. * inset);
            let depth = (46. + 34. * lit + 30. * flare) * show;
            let a = if reject { 0.10 } else { (0.16 + 0.06 * breath + 0.16 * lit + 0.2 * flare) * show };
            let (l, t, rw, rh, big) = (f32::from(ring.left()), f32::from(ring.top()), f32::from(ring.size.width), f32::from(ring.size.height), 400.);
            let glow = [BoxShadow { color: tint.opacity(a), offset: point(px(0.), px(0.)), blur_radius: px(depth), spread_radius: px(0.), inset: false }];
            let rr = r.min(rw / 2.).min(rh / 2.).max(0.);
            let n = rr.ceil() as usize;
            let rows = (0..n).flat_map(|i| {
                let (y, hh) = (i as f32, (rr - i as f32).min(1.));
                let dx = rr - (rr.powi(4) - (rr - y - hh / 2.).powi(4)).max(0.).powf(0.25);
                [rect(l + dx, t + y, rw - 2. * dx, hh), rect(l + dx, t + rh - y - hh, rw - 2. * dx, hh)]
            }).chain([rect(l, t + rr, rw, rh - 2. * rr)]);
            for clip in rows {
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    for side in [rect(l - big, t - big, rw + 2. * big, big + 1.), rect(l - big, t + rh - 1., rw + 2. * big, big + 1.), rect(l - big, t, big + 1., rh), rect(l + rw - 1., t, big + 1., rh)] {
                        window.paint_drop_shadows(side, px(0.).into(), &glow);
                    }
                });
            }
            if !reject && !landed {
                let c = point(at.x.max(b.left()).min(b.right()), at.y.max(b.top()).min(b.bottom()));
                window.paint_drop_shadows(Bounds::centered_at(c, size(px(40.), px(40.))), px(20.).into(),
                    &[BoxShadow { color: accent.opacity(0.12 * lit * show), offset: point(px(0.), px(0.)), blur_radius: px(120.), spread_radius: px(70.), inset: false }]);
            }
            let ring_a = if reject { 0.22 } else { (0.40 + 0.12 * breath + 0.35 * lit + 0.2 * flare).min(1.) } * show;
            if let Some(p) = crate::ui::squircle_path(ring, r, 1., PathBuilder::stroke(px(2.)).dash_array(&[px(6.), px(5.)])) { window.paint_path(p, tint.opacity(ring_a)); }
            if landed {
                let far = wd.hypot(ht);
                for (k, delay) in [(0, 0.), (1, 0.18)] {
                    let q = ((land - delay) / (1. - delay)).clamp(0., 1.);
                    if q <= 0. { continue; }
                    let e = 1. - (1. - q).powi(3);
                    let rad = 30. + e * far * 0.8;
                    let c = point(drop_at.x, drop_at.y);
                    window.paint_quad(quad(Bounds::centered_at(c, size(px(2. * rad), px(2. * rad))), px(rad), clear, px(3. - k as f32), accent.opacity(0.5 * (1. - q)), BorderStyle::Solid));
                }
            }
        })).absolute().inset_0();
        let veil = theme::raised(Theme::bg_body()).opacity(0.86 * d.veil.p.clamp(0., 1.));
        Some(div().absolute().inset_0().bg(veil).child(edge).flex().items_center().justify_center().child(middle).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{CardDrag, Spring, aim_reorder, drag_order};
    use gpui::{Bounds, point, px, size};

    fn row(target: usize) -> CardDrag {
        let slot = |i: usize| Some(Bounds::new(point(px(i as f32 * 120.), px(0.)), size(px(100.), px(120.))));
        let slots = ["A", "B", "C", "D"].iter().enumerate().map(|(i, k)| (k.to_string(), slot(i))).collect();
        CardDrag { id: "A".into(), start: point(px(50.), px(60.)), at: point(px(50.), px(60.)), started: true, grab: (0.5, 0.5), origin: slot(0).unwrap(),
            rect: Spring::new([0.; 4]), over: None, returning: false, last: None, slots, target, chip: false, list: false, excluded: Default::default() }
    }
    fn aim(d: &CardDrag, x: f32) -> (Option<String>, Option<usize>) { aim_reorder(d, point(px(x), px(60.)), &|k| k == "C") }

    #[test]
    fn the_half_of_a_card_says_before_or_after_it() {
        let d = row(0);
        assert_eq!(aim(&d, 130.), (None, Some(0)), "B's left half: before B, where it was");
        assert_eq!(aim(&d, 190.), (None, Some(1)), "B's right half: after B");
        assert_eq!(aim(&d, 470.), (None, Some(3)), "past D: last");
        assert_eq!(aim(&d, 112.), (None, Some(0)), "the gutter: the nearest card's half");
    }

    #[test]
    fn a_folders_middle_takes_it_in_its_sides_reorder() {
        let d = row(0);
        assert_eq!(aim(&d, 290.), (Some("C".into()), None));
        assert_eq!(aim(&d, 245.), (None, Some(1)), "C's left edge: before C");
        assert_eq!(aim(&d, 335.), (None, Some(2)), "C's right edge: after C");
    }

    #[test]
    fn the_gap_under_the_pointer_holds_still() {
        let mut d = row(0);
        let (_, t) = aim(&d, 190.);
        d.target = t.unwrap();
        assert_eq!(drag_order(&d), ["B", "A", "C", "D"]);
        assert_eq!(aim(&d, 150.), (None, None), "on the gap itself nothing changes");
        assert_eq!(aim(&d, 170.), (None, None));
        assert_eq!(aim(&d, 60.), (None, Some(1)), "B, now first, right half: after it, as it is");
    }
}
