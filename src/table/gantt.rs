use super::style::*;
use super::*;
use crate::design::{Button, ButtonSize, alpha, color, motion, shadow, space, text::tabular_nums};
use crate::ui::ui_text;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

const LEFT_W: f32 = 220.;
const SUB_H: f32 = 40.;
const HDR_H: f32 = 44.;
const ROW_H: f32 = 36.;
const BAR_H: f32 = space::S6;
const BAR_Y: f32 = (ROW_H - BAR_H) / 2.;
const BAR_R: f32 = 6.;
const HANDLE_W: f32 = 8.;
const INSIDE_LABEL_MIN_W: f32 = 72.;
const MIN_SPAN_DAYS: i64 = 180;
const MAX_SPAN_DAYS: i64 = 36_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DragMode {
    Move,
    ResizeStart,
    ResizeEnd,
}

#[derive(Clone, Copy, Debug)]
struct GanttDrag {
    mode: DragMode,
    rec_id: RecId,
    orig_start_day: i64,
    orig_end_day: i64,
    anchor_x: f32,
    delta_days: i64,
    moved: bool,
}

#[derive(Clone, Copy, Debug)]
struct ThumbDrag {
    across: bool,
    p0: f32,
    s0: f32,
    per: f32,
}

#[derive(Default)]
pub(super) struct GanttUi {
    origin_day: i64,
    span_days: i64,
    initialized_view: Option<ViewId>,
    cache_key: Option<((u64, TableId, ViewId, i64, u64), GanttScale, i64)>,
    last_scale: Option<GanttScale>,
    span_map: HashMap<usize, query::DateSpan>,
    drag: Option<GanttDrag>,
    thumb: Option<ThumbDrag>,
    mounted_at: Option<Instant>,
    timeline_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl GanttUi {
    pub(super) fn reset(&mut self) {
        self.origin_day = 0;
        self.span_days = 0;
        self.initialized_view = None;
        self.cache_key = None;
        self.last_scale = None;
        self.span_map.clear();
        self.drag = None;
        self.thumb = None;
        self.mounted_at = None;
    }

    pub(super) fn has_overlay(&self) -> bool { self.drag.is_some() || self.thumb.is_some() }

    pub(super) fn close_overlay(&mut self) {
        self.drag = None;
        self.thumb = None;
    }
}

fn px_per_day(scale: GanttScale) -> f32 {
    match scale {
        GanttScale::Day => 36.,
        GanttScale::Week => 16.,
        GanttScale::Month => 5.,
    }
}

fn day_to_x(day: i64, origin_day: i64, px_day: f32) -> f32 { day.saturating_sub(origin_day) as f32 * px_day }

fn x_to_day(x: f32, origin_day: i64, px_day: f32) -> i64 { origin_day.saturating_add((x / px_day).floor() as i64) }

fn delta_px_to_days(dx: f32, px_day: f32) -> i64 { (dx / px_day).round() as i64 }

fn apply_drag(mode: DragMode, orig_start: i64, orig_end: i64, delta_days: i64) -> (i64, i64) {
    match mode {
        DragMode::Move => (orig_start.saturating_add(delta_days), orig_end.saturating_add(delta_days)),
        DragMode::ResizeStart => (orig_start.saturating_add(delta_days).min(orig_end), orig_end),
        DragMode::ResizeEnd => (orig_start, orig_end.saturating_add(delta_days).max(orig_start)),
    }
}

fn pad_for(scale: GanttScale) -> i64 {
    match scale {
        GanttScale::Day => 45,
        GanttScale::Week => 75,
        GanttScale::Month => 150,
    }
}

fn compute_window(spans: &[query::DateSpan], today_day: i64, scale: GanttScale) -> (i64, i64) {
    let pad = pad_for(scale);
    let half = MAX_SPAN_DAYS / 2 - pad;
    let lo = today_day.saturating_sub(half);
    let hi = today_day.saturating_add(half);
    let mut min_d = today_day;
    let mut max_d = today_day;
    for s in spans {
        min_d = min_d.min(s.start_day.clamp(lo, hi));
        max_d = max_d.max(s.end_day.clamp(lo, hi));
    }
    let origin = min_d.saturating_sub(pad);
    let span = max_d.saturating_add(pad).saturating_sub(origin).clamp(MIN_SPAN_DAYS, MAX_SPAN_DAYS);
    (origin, span)
}

fn shift_scroll_for_origin(scroll_x: f32, old_origin: i64, new_origin: i64, px_day: f32, viewport_w: f32, span_days: i64) -> f32 {
    let total_w = span_days as f32 * px_day;
    (scroll_x + old_origin.saturating_sub(new_origin) as f32 * px_day).clamp(0., (total_w - viewport_w).max(0.))
}

fn shift_scroll_for_scale(scroll_x: f32, old_origin: i64, old_scale: GanttScale, new_origin: i64, new_scale: GanttScale, viewport_w: f32, span_days: i64) -> f32 {
    let old_px = px_per_day(old_scale);
    let new_px = px_per_day(new_scale);
    let center_day = old_origin as f64 + ((scroll_x + viewport_w * 0.5) / old_px) as f64;
    let total_w = span_days as f32 * new_px;
    (((center_day - new_origin as f64) as f32) * new_px - viewport_w * 0.5).clamp(0., (total_w - viewport_w).max(0.))
}

fn spans_from_records(t: &Table, view: &View, records: &[usize]) -> Vec<query::DateSpan> {
    let start_f = view.opts.date.and_then(|id| t.field(id)).filter(|f| f.ty.is_date()).map(|f| f.id);
    let end_f = view.opts.end.and_then(|id| t.field(id)).filter(|f| f.ty.is_date() && Some(f.id) != start_f).map(|f| f.id);
    if start_f.is_none() && end_f.is_none() { return vec![]; }
    let day_of = |r: &Record, fid: Option<FieldId>| fid.and_then(|id| match r.get(id) { Value::Date(ms) => Some(ms.div_euclid(DAY_MS)), _ => None });
    let mut spans = Vec::new();
    for &i in records {
        let Some(r) = t.records.get(i) else { continue };
        match (day_of(r, start_f), day_of(r, end_f)) {
            (Some(s), Some(e)) => spans.push(query::DateSpan { rec_idx: i, start_day: s, end_day: e.max(s) }),
            (Some(s), None) => spans.push(query::DateSpan { rec_idx: i, start_day: s, end_day: s }),
            (None, Some(e)) => spans.push(query::DateSpan { rec_idx: i, start_day: e, end_day: e }),
            (None, None) => {}
        }
    }
    spans
}

fn bar_capabilities(editable_start: bool, editable_end: bool, has_end_field: bool, has_end_val: bool, bar_w: f32) -> (bool, bool, bool) {
    let can_move = editable_start && (!has_end_val || editable_end);
    let can_resize_start = editable_start && has_end_field && (has_end_val || editable_end) && bar_w >= 20.;
    let can_resize_end = editable_end && bar_w >= 20.;
    (can_move, can_resize_start, can_resize_end)
}

fn today_scroll_x(today_day: i64, origin_day: i64, px_day: f32, viewport_w: f32, total_w: f32) -> f32 {
    (today_day.saturating_sub(origin_day) as f32 * px_day - viewport_w * 0.35).clamp(0., (total_w - viewport_w).max(0.))
}

fn today_day() -> i64 { field::today().div_euclid(DAY_MS) }

fn day_weekday(day: i64) -> u32 { day.saturating_add(3).rem_euclid(7) as u32 }

fn month_start_day(y: i64, m: u32) -> i64 { fdl_core::time::days_from_civil(y, m, 1) }

fn next_month(y: i64, m: u32) -> (i64, u32) { if m >= 12 { (y + 1, 1) } else { (y, m + 1) } }

fn short_date(day: i64) -> String {
    let (y, m, d) = day_civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

fn month_short(m: u32) -> String {
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match crate::settings::lang() {
        crate::settings::Lang::Zh | crate::settings::Lang::ZhTw | crate::settings::Lang::Ja => format!("{m}月"),
        crate::settings::Lang::Ko => format!("{m}월"),
        _ => EN[(m.clamp(1, 12) - 1) as usize].to_string(),
    }
}

fn timeline_viewport_w(v: &TableView) -> f32 {
    let w = f32::from(v.gantt.timeline_bounds.get().size.width);
    if w > 0. { return w; }
    let bw = f32::from(v.body.get().size.width);
    if bw > LEFT_W { bw - LEFT_W } else { 780. }
}

fn timeline_viewport_h(v: &TableView) -> f32 {
    let h = f32::from(v.gantt.timeline_bounds.get().size.height);
    if h > 0. { return h; }
    let bh = f32::from(v.body.get().size.height);
    if bh > SUB_H + HDR_H { bh - SUB_H - HDR_H } else { 420. }
}

pub(super) fn prepare(v: &mut TableView, _window: &mut Window, cx: &mut Context<TableView>) {
    let td = today_day();
    let meta = {
        let st = v.state.read(cx);
        st.doc.base.table(v.table).and_then(|t| t.view(v.view).map(|vw| (vw.id, vw.opts.scale)))
    };
    let Some((vid, scale)) = meta else { return };
    let key = (v.result_key, scale, td);
    if v.gantt.initialized_view == Some(vid) && v.gantt.cache_key == Some(key) { return; }
    let (spans, origin, span) = {
        let st = v.state.read(cx);
        let Some(t) = st.doc.base.table(v.table) else { return };
        let Some(view) = t.view(v.view) else { return };
        let spans = spans_from_records(t, view, &v.result.records);
        let (origin, span) = compute_window(&spans, td, scale);
        (spans, origin, span)
    };
    let vw = timeline_viewport_w(v);
    let old_origin = v.gantt.origin_day;
    let old_scale = v.gantt.last_scale;
    v.gantt.span_map = spans.into_iter().map(|s| (s.rec_idx, s)).collect();
    v.gantt.origin_day = origin;
    v.gantt.span_days = span;
    v.gantt.last_scale = Some(scale);
    v.gantt.cache_key = Some(key);
    if v.gantt.initialized_view != Some(vid) {
        v.gantt.initialized_view = Some(vid);
        v.gantt.mounted_at = Some(Instant::now());
        let px_day = px_per_day(scale);
        v.scroll.x = today_scroll_x(td, origin, px_day, vw, span as f32 * px_day);
        v.scroll.y = 0.;
    } else if let Some(prev) = old_scale && prev != scale {
        v.scroll.x = shift_scroll_for_scale(v.scroll.x, old_origin, prev, origin, scale, vw, span);
    } else if old_origin != origin {
        v.scroll.x = shift_scroll_for_origin(v.scroll.x, old_origin, origin, px_per_day(scale), vw, span);
    }
}

struct Layout {
    origin: i64,
    span: i64,
    px_day: f32,
    total_w: f32,
    vw: f32,
    vh: f32,
    sx: f32,
    sy: f32,
    max_x: f32,
    max_y: f32,
    first_row: usize,
    last_row: usize,
    today: i64,
    date_fid: FieldId,
    end_fid: Option<FieldId>,
    editable_start: bool,
    editable_end: bool,
}

fn sub_header(view: &View, lay: &Layout, cx: &Context<TableView>) -> Stateful<Div> {
    let cur = view.opts.scale;
    let mut seg = seg_track();
    for (i, sc) in GanttScale::ALL.iter().copied().enumerate() {
        seg = seg.child(segment(("tb-gantt-scale", i), cur == sc, scale_label(sc))
            .on_click(cx.listener(move |v, _, _, cx| switch_scale(v, sc, cx))));
    }
    let (td, origin, px_day, vw, total_w) = (lay.today, lay.origin, lay.px_day, lay.vw, lay.total_w);
    let today_btn = Button::outline("tb-gantt-today").sized(ButtonSize::Sm).label(label("今天"))
        .on_click(cx.listener(move |v, _, _, cx| {
            v.scroll.x = today_scroll_x(td, origin, px_day, vw, total_w);
            cx.notify();
        }));
    div().id("tb-gantt-sub").flex_none().h(px(SUB_H)).px(px(space::S4)).flex().items_center().justify_between().gap(px(space::S3))
        .border_b_1().border_color(line())
        .child(div().flex().items_center().gap(px(space::S2)).child(seg).child(today_btn))
}

pub(super) fn switch_scale(v: &mut TableView, next: GanttScale, cx: &mut Context<TableView>) {
    let old = {
        let st = v.state.read(cx);
        st.doc.base.table(v.table).and_then(|t| t.view(v.view)).map(|vw| vw.opts.scale).unwrap_or(GanttScale::Week)
    };
    if old == next { return; }
    v.edit_view(cx, |view| view.opts.scale = next);
}

fn left_column(v: &TableView, t: &Table, spans: &HashMap<usize, query::DateSpan>, lay: &Layout, cx: &Context<TableView>) -> Div {
    let primary_name = t.primary().map(|f| f.name.clone()).unwrap_or_default();
    let primary_glyph = t.primary().map(|f| field_glyph(f.ty)).unwrap_or("ft-text");
    let hdr = div().flex_none().h(px(HDR_H)).px(px(space::S3)).flex().items_center().gap(px(space::S1))
        .bg(header_bg()).border_b_1().border_color(header_line())
        .child(icon(primary_glyph, 14., Theme::text_placeholder()))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
            .font_weight(FontWeight::MEDIUM).text_color(header_text()).child(ui_text(primary_name).optical()));
    let mut rows = div().relative().flex_1().min_h_0().overflow_hidden();
    let (origin, px_day, vw, max_x) = (lay.origin, lay.px_day, lay.vw, lay.max_x);
    for row_i in lay.first_row..lay.last_row {
        let rec_idx = v.result.records[row_i];
        let rec = &t.records[rec_idx];
        let rid = rec.id;
        let top = row_i as f32 * ROW_H - lay.sy;
        let title = t.title(rec);
        let empty = title.is_empty();
        let active = v.expanded == Some(rid);
        let bar_start = spans.get(&rec_idx).map(|s| s.start_day);
        let has_body = v.record_has_body(rec, cx);
        rows = rows.child(div().id(("tb-gantt-row", rid)).absolute().left_0().right_0().top(px(top)).h(px(ROW_H))
            .px(px(space::S3)).flex().items_center().gap(px(space::S2))
            .border_b_1().border_color(line()).cursor_control()
            .when(active, |d| d.bg(color::muted()))
            .when(!active, |d| d.hover(|s| s.bg(Theme::fill_hover())))
            .child(div().flex_none().w(px(24.)).text_size(px(text_xs())).font_features(tabular_nums()).text_color(Theme::text_caption()).child(ui_text(format!("{}", row_i + 1)).optical()))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_color(if empty { Theme::text_placeholder() } else { Theme::text() })
                .child(ui_text(if empty { label("未命名记录") } else { title }).optical()))
            .when(has_body, |d| d.child(div().flex_none().child(icon("file-text", 12., Theme::text_placeholder()))))
            .on_click(cx.listener(move |v, _, window, cx| {
                v.open_record(rid, window, cx);
                if let Some(d) = bar_start {
                    let bx = day_to_x(d, origin, px_day);
                    if bx < v.scroll.x + 24. || bx > v.scroll.x + vw - 96. {
                        v.scroll.x = (bx - vw * 0.25).clamp(0., max_x);
                    }
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
                v.open_cell_menu(rid, ev.position, cx);
            })));
    }
    div().flex_none().w(px(LEFT_W)).h_full().flex().flex_col().border_r_1().border_color(line()).child(hdr).child(rows)
}

fn timeline_header(scale: GanttScale, lay: &Layout) -> Div {
    let vis_start = (lay.origin + (lay.sx / lay.px_day).floor() as i64 - 2).max(lay.origin);
    let vis_end = (lay.origin + ((lay.sx + lay.vw) / lay.px_day).ceil() as i64 + 2).min(lay.origin + lay.span);
    let mut top_tier = div().relative().h(px(HDR_H / 2.)).w_full().overflow_hidden().border_b_1().border_color(line());
    let mut bot_tier = div().relative().h(px(HDR_H / 2.)).w_full().overflow_hidden();
    if scale == GanttScale::Month {
        let (mut y, mut m, _) = day_civil(vis_start);
        let (end_y, ..) = day_civil(vis_end);
        for yr in y..=end_y {
            let s = month_start_day(yr, 1);
            let e = month_start_day(yr + 1, 1);
            let left = day_to_x(s, lay.origin, lay.px_day) - lay.sx;
            let right = day_to_x(e, lay.origin, lay.px_day) - lay.sx;
            let label_x = left.max(0.);
            if right > 0. && left < lay.vw {
                top_tier = top_tier.child(div().absolute().left(px(label_x)).top_0().bottom_0().w(px((right - label_x).max(0.)))
                    .px(px(space::S2)).flex().items_center().border_r_1().border_color(line())
                    .text_size(px(text_xs())).font_weight(FontWeight::MEDIUM).font_features(tabular_nums()).text_color(Theme::text())
                    .child(ui_text(format!("{yr}")).optical()));
            }
        }
        while month_start_day(y, m) <= vis_end {
            let s = month_start_day(y, m);
            let (ny, nm) = next_month(y, m);
            let e = month_start_day(ny, nm);
            let left = day_to_x(s, lay.origin, lay.px_day) - lay.sx;
            let w = (e - s) as f32 * lay.px_day;
            if left + w > 0. && left < lay.vw {
                bot_tier = bot_tier.child(div().absolute().left(px(left)).top_0().bottom_0().w(px(w))
                    .px(px(space::S2)).flex().items_center().border_r_1().border_color(line())
                    .text_size(px(text_xs())).font_features(tabular_nums()).text_color(Theme::text_caption())
                    .child(ui_text(month_short(m)).optical()));
            }
            (y, m) = (ny, nm);
        }
    } else {
        let (mut y, mut m, _) = day_civil(vis_start);
        while month_start_day(y, m) <= vis_end {
            let s = month_start_day(y, m);
            let (ny, nm) = next_month(y, m);
            let e = month_start_day(ny, nm);
            let left = day_to_x(s, lay.origin, lay.px_day) - lay.sx;
            let right = day_to_x(e, lay.origin, lay.px_day) - lay.sx;
            let label_x = left.max(0.);
            if right > 0. && left < lay.vw {
                top_tier = top_tier.child(div().absolute().left(px(label_x)).top_0().bottom_0().w(px((right - label_x).max(0.)))
                    .px(px(space::S2)).flex().items_center().border_r_1().border_color(line())
                    .text_size(px(text_xs())).font_weight(FontWeight::MEDIUM).font_features(tabular_nums()).text_color(Theme::text())
                    .child(ui_text(month_year_label(y, m)).optical()));
            }
            (y, m) = (ny, nm);
        }
        bot_tier = minor_ticks(scale, vis_start, vis_end, lay);
    }
    let today_x = day_to_x(lay.today, lay.origin, lay.px_day) - lay.sx + lay.px_day * 0.5;
    div().relative().flex_none().h(px(HDR_H)).w_full().bg(header_bg()).border_b_1().border_color(header_line()).overflow_hidden()
        .child(top_tier)
        .child(bot_tier)
        .when(today_x >= -6. && today_x <= lay.vw + 6., |d| {
            d.child(div().absolute().left(px(today_x - 3.)).bottom(px(-1.)).size(px(6.)).rounded_full().bg(color::primary()))
        })
}

fn minor_ticks(scale: GanttScale, vis_start: i64, vis_end: i64, lay: &Layout) -> Div {
    let mut bot = div().relative().h(px(HDR_H / 2.)).w_full().overflow_hidden();
    if scale == GanttScale::Day {
        for d in vis_start..=vis_end {
            let left = day_to_x(d, lay.origin, lay.px_day) - lay.sx;
            let (_, _, day_num) = day_civil(d);
            let is_today = d == lay.today;
            let weekend = day_weekday(d) >= 5;
            bot = bot.child(div().absolute().left(px(left)).top_0().bottom_0().w(px(lay.px_day))
                .flex().items_center().justify_center().text_size(px(text_xs())).font_features(tabular_nums())
                .text_color(if is_today { color::primary() } else if weekend { Theme::text_placeholder() } else { Theme::text_caption() })
                .child(ui_text(format!("{day_num}")).optical()));
        }
    } else {
        let mut d = vis_start - day_weekday(vis_start) as i64;
        while d <= vis_end {
            let left = day_to_x(d, lay.origin, lay.px_day) - lay.sx;
            let (_, m, day_num) = day_civil(d);
            let w = 7. * lay.px_day;
            bot = bot.child(div().absolute().left(px(left)).top_0().bottom_0().w(px(w))
                .px(px(space::S1)).flex().items_center().border_r_1().border_color(line())
                .text_size(px(text_xs())).font_features(tabular_nums()).text_color(Theme::text_caption())
                .child(ui_text(format!("{m}/{day_num}")).optical()));
            d += 7;
        }
    }
    bot
}

fn grid_canvas(scale: GanttScale, lay: &Layout, bounds_cell: Rc<Cell<Bounds<Pixels>>>) -> AnyElement {
    let (origin, span, px_day, sx, sy, first_row, last_row, today) = (lay.origin, lay.span, lay.px_day, lay.sx, lay.sy, lay.first_row, lay.last_row, lay.today);
    let border_c = color::border();
    let weekend_c = alpha(color::muted_foreground(), 0.045);
    let today_c = alpha(color::primary(), 0.78);
    canvas(move |b, _, _| { bounds_cell.set(b); }, move |b, _, window, _| {
        window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
            let vw = f32::from(b.size.width);
            let vh = f32::from(b.size.height);
            let vs = (origin + (sx / px_day).floor() as i64 - 1).max(origin);
            let ve = (origin + ((sx + vw) / px_day).ceil() as i64 + 1).min(origin + span);
            if scale == GanttScale::Day {
                for d in vs..=ve {
                    let x = day_to_x(d, origin, px_day) - sx;
                    if day_weekday(d) >= 5 {
                        window.paint_quad(fill(Bounds::new(point(b.origin.x + px(x), b.origin.y), size(px(px_day), b.size.height)), weekend_c));
                    }
                    window.paint_quad(fill(Bounds::new(point(b.origin.x + px(x), b.origin.y), size(px(1.), b.size.height)), border_c));
                }
            } else if scale == GanttScale::Week {
                let mut d = vs - day_weekday(vs) as i64;
                while d <= ve {
                    let x = day_to_x(d, origin, px_day) - sx;
                    window.paint_quad(fill(Bounds::new(point(b.origin.x + px(x), b.origin.y), size(px(1.), b.size.height)), border_c));
                    d += 7;
                }
            } else {
                let (mut y, mut m, _) = day_civil(vs);
                while month_start_day(y, m) <= ve {
                    let x = day_to_x(month_start_day(y, m), origin, px_day) - sx;
                    window.paint_quad(fill(Bounds::new(point(b.origin.x + px(x), b.origin.y), size(px(1.), b.size.height)), border_c));
                    (y, m) = next_month(y, m);
                }
            }
            for ri in first_row..=last_row {
                let y = ri as f32 * ROW_H - sy + ROW_H - 1.;
                if y >= -1. && y <= vh {
                    window.paint_quad(fill(Bounds::new(point(b.origin.x, b.origin.y + px(y)), size(b.size.width, px(1.))), border_c));
                }
            }
            let tx = day_to_x(today, origin, px_day) - sx + px_day * 0.5;
            if tx >= -2. && tx <= vw + 2. {
                window.paint_quad(fill(Bounds::new(point(b.origin.x + px(tx - 0.75), b.origin.y), size(px(1.5), b.size.height)), today_c));
            }
        });
    }).absolute().size_full().into_any_element()
}

fn bar_element(v: &TableView, base: &Base, t: &Table, view: &View, row_i: usize, span: query::DateSpan, lay: &Layout, op: f32, cx: &Context<TableView>) -> Vec<AnyElement> {
    let rec = &t.records[span.rec_idx];
    let rid = rec.id;
    let active_drag = v.gantt.drag.filter(|d| d.rec_id == rid);
    let (s_day, e_day) = match active_drag {
        Some(d) => apply_drag(d.mode, d.orig_start_day, d.orig_end_day, d.delta_days),
        None => (span.start_day, span.end_day),
    };
    let bar_x = day_to_x(s_day, lay.origin, lay.px_day) - lay.sx;
    let bar_w = ((e_day.saturating_sub(s_day).saturating_add(1).max(1)) as f32 * lay.px_day).max(12.);
    if bar_x + bar_w < -240. || bar_x > lay.vw + 40. { return vec![]; }
    let bar_top = row_i as f32 * ROW_H - lay.sy + BAR_Y;
    let (bar_bg, bar_fg) = bar_colors(base, t, rec, view, lay.today * DAY_MS, false);
    let title = { let s = t.title(rec); if s.is_empty() { label("未命名记录") } else { s } };
    let inside = bar_w >= INSIDE_LABEL_MIN_W;
    let has_end_val = lay.end_fid.is_some_and(|ef| matches!(rec.get(ef), Value::Date(_)));
    let (can_move, can_resize_start, can_resize_end) = bar_capabilities(lay.editable_start, lay.editable_end, lay.end_fid.is_some(), has_end_val, bar_w);
    let dragging = active_drag.is_some_and(|d| d.moved);
    let start_drag = move |mode: DragMode| cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
        cx.stop_propagation();
        v.gantt.drag = Some(GanttDrag { mode, rec_id: rid, orig_start_day: span.start_day, orig_end_day: span.end_day, anchor_x: f32::from(ev.position.x), delta_days: 0, moved: false });
        cx.notify();
    });
    let mut bar = div().id(("tb-gantt-bar", rid)).absolute().left(px(bar_x)).top(px(bar_top)).w(px(bar_w)).h(px(BAR_H))
        .rounded(px(BAR_R)).bg(bar_bg).opacity(op).flex().items_center().overflow_hidden()
        .shadow(if dragging { shadow::picked() } else { vec![shadow::ring(alpha(bar_fg, 0.22), 0.5)] })
        .when(inside, |d| d.px(px(space::S2)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
            .text_size(px(text_xs())).text_color(bar_fg).child(ui_text(title.clone()).optical())))
        .on_mouse_down(MouseButton::Right, cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            v.open_cell_menu(rid, ev.position, cx);
        }));
    bar = if can_move {
        bar.cursor(if dragging { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .on_mouse_down(MouseButton::Left, start_drag(DragMode::Move))
    } else {
        bar.cursor_control()
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, window, cx| {
                cx.stop_propagation();
                v.open_record(rid, window, cx);
            }))
    };
    if can_resize_start {
        bar = bar.child(div().id(("tb-gantt-l", rid)).absolute().left_0().top_0().bottom_0().w(px(HANDLE_W))
            .cursor(CursorStyle::ResizeLeftRight).on_mouse_down(MouseButton::Left, start_drag(DragMode::ResizeStart)));
    }
    if can_resize_end {
        bar = bar.child(div().id(("tb-gantt-r", rid)).absolute().right_0().top_0().bottom_0().w(px(HANDLE_W))
            .cursor(CursorStyle::ResizeLeftRight).on_mouse_down(MouseButton::Left, start_drag(DragMode::ResizeEnd)));
    }
    let mut out = vec![bar.into_any_element()];
    if !inside {
        out.push(div().absolute().left(px(bar_x + bar_w + space::S2)).top(px(bar_top)).h(px(BAR_H)).max_w(px(200.))
            .flex().items_center().overflow_hidden().whitespace_nowrap().text_ellipsis()
            .text_size(px(text_xs())).text_color(Theme::text()).opacity(op)
            .child(ui_text(title).optical()).into_any_element());
    }
    if dragging {
        let tip = if s_day == e_day { short_date(s_day) } else { format!("{} → {}", short_date(s_day), short_date(e_day)) };
        out.push(div().absolute().left(px(bar_x.max(space::S1))).top(px((bar_top - space::S6).max(space::S1))).h(px(space::S5)).px(px(space::S2))
            .rounded(px(crate::design::G.tip_r)).bg(color::popover()).shadow(shadow::popover()).flex().items_center()
            .text_size(px(text_xs())).font_features(tabular_nums()).text_color(color::foreground())
            .child(ui_text(tip).optical()).into_any_element());
    }
    out
}

fn unscheduled_row(rid: RecId, top: f32, lay: &Layout, bounds_cell: Rc<Cell<Bounds<Pixels>>>, cx: &Context<TableView>) -> AnyElement {
    let (origin, px_day, sx, date_fid, end_fid) = (lay.origin, lay.px_day, lay.sx, lay.date_fid, lay.end_fid.filter(|_| lay.editable_end));
    div().id(("tb-gantt-sched", rid)).absolute().left_0().right_0().top(px(top)).h(px(ROW_H))
        .cursor_control().hover(|s| s.bg(alpha(color::muted(), 0.45)))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
            let lx = f32::from(ev.position.x - bounds_cell.get().origin.x);
            let day = x_to_day(lx + sx, origin, px_day);
            let ms = Value::Date(day.saturating_mul(DAY_MS));
            let mut cells = vec![(rid, date_fid, ms.clone())];
            if let Some(ef) = end_fid { cells.push((rid, ef, ms)); }
            v.set_cells(cells, cx);
        }))
        .into_any_element()
}

fn drag_capture(lay: &Layout, cx: &Context<TableView>) -> AnyElement {
    let (px_day, max_x, max_y, date_fid, end_fid) = (lay.px_day, lay.max_x, lay.max_y, lay.date_fid, lay.end_fid);
    let (a, b) = (cx.weak_entity(), cx.weak_entity());
    canvas(|_, _, _| {}, move |_, _, window, _| {
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture { return; }
            let _ = a.update(cx, |v, cx| on_drag_move(v, ev, px_day, max_x, max_y, cx));
        });
        window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || ev.button != MouseButton::Left { return; }
            let _ = b.update(cx, |v, cx| on_drag_up(v, date_fid, end_fid, window, cx));
        });
    }).absolute().size_full().into_any_element()
}

fn on_drag_move(v: &mut TableView, ev: &MouseMoveEvent, px_day: f32, max_x: f32, max_y: f32, cx: &mut Context<TableView>) {
    if ev.pressed_button != Some(MouseButton::Left) {
        if v.gantt.drag.take().is_some() || v.gantt.thumb.take().is_some() { cx.notify(); }
        return;
    }
    if let Some(th) = v.gantt.thumb {
        if th.across { v.scroll.x = (th.s0 + (f32::from(ev.position.x) - th.p0) * th.per).clamp(0., max_x); }
        else { v.scroll.y = (th.s0 + (f32::from(ev.position.y) - th.p0) * th.per).clamp(0., max_y); }
        cx.notify();
        return;
    }
    let Some(d) = v.gantt.drag.as_mut() else { return };
    let dx = f32::from(ev.position.x) - d.anchor_x;
    if dx.abs() >= 3. { d.moved = true; }
    let next = delta_px_to_days(dx, px_day);
    if d.delta_days != next || d.moved {
        d.delta_days = next;
        cx.notify();
    }
}

fn preserve_tod(existing: Option<&Value>, day: i64) -> Value {
    let rem = match existing { Some(Value::Date(ms)) => ms.rem_euclid(DAY_MS), _ => 0 };
    Value::Date(day.saturating_mul(DAY_MS).saturating_add(rem))
}

fn on_drag_up(v: &mut TableView, date_fid: FieldId, end_fid: Option<FieldId>, window: &mut Window, cx: &mut Context<TableView>) {
    if v.gantt.thumb.take().is_some() { cx.notify(); return; }
    let Some(d) = v.gantt.drag.take() else { return };
    if !d.moved {
        v.open_record(d.rec_id, window, cx);
        return;
    }
    if d.delta_days == 0 { cx.notify(); return; }
    let (ns, ne) = apply_drag(d.mode, d.orig_start_day, d.orig_end_day, d.delta_days);
    let cells = {
        let st = v.state.read(cx);
        let Some(t) = st.doc.base.table(v.table) else { return };
        let rec = t.record(d.rec_id);
        let start_ok = t.field(date_fid).is_some_and(|f| f.ty.is_date() && !f.ty.computed());
        let end_ok = end_fid.filter(|&ef| ef != date_fid)
            .and_then(|ef| t.field(ef))
            .filter(|f| f.ty.is_date() && !f.ty.computed())
            .map(|f| f.id);
        let mut out = Vec::new();
        if matches!(d.mode, DragMode::Move | DragMode::ResizeStart) && start_ok {
            out.push((d.rec_id, date_fid, preserve_tod(rec.map(|r| r.get(date_fid)), ns)));
        }
        if let Some(ef) = end_ok {
            let had_end = rec.is_some_and(|r| !r.get(ef).is_empty());
            if d.mode == DragMode::ResizeEnd || (d.mode == DragMode::Move && had_end) {
                out.push((d.rec_id, ef, preserve_tod(rec.map(|r| r.get(ef)), ne)));
            } else if d.mode == DragMode::ResizeStart && !had_end {
                out.push((d.rec_id, ef, Value::Date(ne.saturating_mul(DAY_MS))));
            }
        }
        out
    };
    if !cells.is_empty() { v.set_cells(cells, cx); }
    cx.notify();
}

fn scrollbars(v: &TableView, lay: &Layout, cx: &Context<TableView>) -> Vec<AnyElement> {
    use crate::design::scroll::{BAR, MIN, PAD, THUMB};
    let mut out = vec![];
    let down = (lay.max_y > 0. && lay.vh > MIN + 2. * PAD).then(|| {
        let track = (lay.vh - 2. * PAD).max(MIN);
        let len = (track * track / (track + lay.max_y)).max(MIN).min(track);
        (PAD + (track - len) * (lay.sy / lay.max_y), len, lay.max_y / (track - len).max(1.))
    });
    let across = (lay.max_x > 0. && lay.vw > MIN + 2. * PAD).then(|| {
        let track = (lay.vw - 2. * PAD).max(MIN);
        let len = (track * track / (track + lay.max_x)).max(MIN).min(track);
        (PAD + (track - len) * (lay.sx / lay.max_x), len, lay.max_x / (track - len).max(1.))
    });
    if let Some((top, len, per)) = down {
        out.push(div().id("tb-gantt-ty").absolute().right_0().top(px(top)).w(px(BAR)).h(px(len))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                v.gantt.thumb = Some(ThumbDrag { across: false, p0: f32::from(ev.position.y), s0: v.scroll.y, per });
                cx.notify();
            })).into_any_element());
    }
    if let Some((left, len, per)) = across {
        out.push(div().id("tb-gantt-tx").absolute().bottom_0().left(px(left)).h(px(BAR)).w(px(len))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                v.gantt.thumb = Some(ThumbDrag { across: true, p0: f32::from(ev.position.x), s0: v.scroll.x, per });
                cx.notify();
            })).into_any_element());
    }
    let thumbs = v.bar_thumbs.clone();
    let (sx, sy, held) = (lay.sx, lay.sy, v.gantt.thumb.map(|t| t.across));
    out.push(canvas(|_, _, _| {}, move |b, _, window, cx| {
        let over = b.contains(&window.mouse_position());
        if let Some((top, len, _)) = down {
            let thumb = Bounds::new(point(b.right() - px(PAD + THUMB), b.top() + px(top)), size(px(THUMB), px(len)));
            let zone = Bounds::new(point(b.right() - px(BAR), b.top() + px(top)), size(px(BAR), px(len)));
            thumbs[0].paint(thumb, zone, over || held.is_some(), held == Some(false), sy, window, cx);
        }
        if let Some((left, len, _)) = across {
            let thumb = Bounds::new(point(b.left() + px(left), b.bottom() - px(PAD + THUMB)), size(px(len), px(THUMB)));
            let zone = Bounds::new(point(b.left() + px(left), b.bottom() - px(BAR)), size(px(len), px(BAR)));
            thumbs[1].paint(thumb, zone, over || held.is_some(), held == Some(true), sx, window, cx);
        }
    }).absolute().inset_0().into_any_element());
    out
}

pub(super) fn render(v: &TableView, base: &Base, t: &Table, view: &View, window: &mut Window, cx: &Context<TableView>) -> AnyElement {
    let Some(start_f) = view.opts.date.and_then(|id| t.field(id)).filter(|f| f.ty.is_date()) else {
        return TableView::date_empty_state("tb-gantt-empty", ViewKind::Gantt, t, view, cx);
    };
    let date_fid = start_f.id;
    let end_f = view.opts.end.and_then(|id| t.field(id)).filter(|f| f.ty.is_date() && f.id != date_fid);
    let end_fid = end_f.map(|f| f.id);
    let editable_start = !start_f.ty.computed();
    let editable_end = end_f.is_some_and(|f| !f.ty.computed());
    let span_map = &v.gantt.span_map;
    let td = today_day();
    let px_day = px_per_day(view.opts.scale);
    let (origin, span) = if v.gantt.span_days > 0 { (v.gantt.origin_day, v.gantt.span_days) } else { compute_window(&[], td, view.opts.scale) };
    let vw = timeline_viewport_w(v);
    let vh = timeline_viewport_h(v);
    let total_w = span as f32 * px_day;
    let n_rows = v.result.records.len();
    let content_h = (n_rows as f32 * ROW_H).max(ROW_H);
    let max_x = (total_w - vw).max(0.);
    let max_y = (content_h - vh).max(0.);
    let sx = v.scroll.x.clamp(0., max_x);
    let sy = v.scroll.y.clamp(0., max_y);
    let first_row = ((sy / ROW_H).floor() as usize).saturating_sub(1).min(n_rows);
    let last_row = (((sy + vh) / ROW_H).ceil() as usize + 1).min(n_rows);
    let lay = Layout { origin, span, px_day, total_w, vw, vh, sx, sy, max_x, max_y, first_row, last_row, today: td, date_fid, end_fid, editable_start, editable_end };

    let reduced = motion::reduced(cx);
    let elapsed = v.gantt.mounted_at.map_or(Duration::from_secs(1), |at| at.elapsed());
    let vis_count = last_row.saturating_sub(first_row);
    if motion::stagger_active(elapsed, vis_count, reduced) { window.request_animation_frame(); }

    let mut tl_body = div().id("tb-gantt-canvas").relative().flex_1().min_h_0().overflow_hidden()
        .child(grid_canvas(view.opts.scale, &lay, v.gantt.timeline_bounds.clone()));
    for row_i in first_row..last_row {
        let rec_idx = v.result.records[row_i];
        let rid = t.records[rec_idx].id;
        match span_map.get(&rec_idx).copied() {
            Some(sp) => {
                let op = motion::stagger_opacity(elapsed, row_i - first_row, reduced);
                tl_body = tl_body.children(bar_element(v, base, t, view, row_i, sp, &lay, op, cx));
            }
            None if editable_start => {
                let top = row_i as f32 * ROW_H - sy;
                tl_body = tl_body.child(unscheduled_row(rid, top, &lay, v.gantt.timeline_bounds.clone(), cx));
            }
            None => {}
        }
    }
    tl_body = tl_body.children(scrollbars(v, &lay, cx));
    let right = div().flex_1().min_w_0().h_full().flex().flex_col().overflow_hidden()
        .child(timeline_header(view.opts.scale, &lay))
        .child(tl_body);
    let split = div().id("tb-gantt-split").relative().flex_1().min_h_0().flex().overflow_hidden()
        .child(left_column(v, t, span_map, &lay, cx))
        .child(right)
        .on_scroll(cx.listener(move |v, ev: &ScrollEvent, _, cx| {
            let d = ev.delta.pixel_delta(px(20.));
            let (mut dx, mut dy) = (f32::from(d.x), f32::from(d.y));
            if ev.modifiers.shift && dx == 0. { (dx, dy) = (dy, 0.); }
            let (nx, ny) = ((v.scroll.x - dx).clamp(0., max_x), (v.scroll.y - dy).clamp(0., max_y));
            if (nx, ny) == (v.scroll.x, v.scroll.y) { return; }
            v.scroll = point(nx, ny);
            cx.stop_propagation();
            cx.notify();
        }));
    div().id("tb-gantt").relative().flex_1().min_h_0().flex().flex_col()
        .child(sub_header(view, &lay, cx))
        .child(split)
        .when(v.gantt.drag.is_some() || v.gantt.thumb.is_some(), |d| d.child(drag_capture(&lay, cx)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        DragMode, MAX_SPAN_DAYS, apply_drag, bar_capabilities, compute_window, day_to_x,
        delta_px_to_days, px_per_day, shift_scroll_for_origin, shift_scroll_for_scale,
        today_scroll_x, x_to_day,
    };
    use fdl_core::table::{GanttScale, query::DateSpan};

    #[test]
    fn gantt_day_pixel_round_trip_across_scales() {
        for (scale, expected) in [(GanttScale::Day, 36.), (GanttScale::Week, 16.), (GanttScale::Month, 5.)] {
            let px = px_per_day(scale);
            assert_eq!(px, expected);
            let origin = 20_000;
            for offset in [0i64, 1, 7, 30, 145] {
                let x = day_to_x(origin + offset, origin, px);
                assert_eq!(x_to_day(x + px * 0.5, origin, px), origin + offset);
            }
            assert_eq!(delta_px_to_days(px * 3.4, px), 3);
            assert_eq!(delta_px_to_days(-px * 2.6, px), -3);
        }
    }

    #[test]
    fn gantt_drag_clamps_start_and_end() {
        assert_eq!(apply_drag(DragMode::Move, 10, 15, 4), (14, 19));
        assert_eq!(apply_drag(DragMode::Move, 10, 15, -3), (7, 12));
        assert_eq!(apply_drag(DragMode::ResizeStart, 10, 15, 2), (12, 15));
        assert_eq!(apply_drag(DragMode::ResizeStart, 10, 15, 99), (15, 15));
        assert_eq!(apply_drag(DragMode::ResizeEnd, 10, 15, -2), (10, 13));
        assert_eq!(apply_drag(DragMode::ResizeEnd, 10, 15, -99), (10, 10));
    }

    #[test]
    fn gantt_window_and_today_centering() {
        let spans = [DateSpan { rec_idx: 0, start_day: 20_100, end_day: 20_120 }];
        let (origin, span) = compute_window(&spans, 20_110, GanttScale::Week);
        assert!(origin < 20_100 && span >= 180);
        let px = px_per_day(GanttScale::Week);
        let sx = today_scroll_x(20_110, origin, px, 800., span as f32 * px);
        assert!(sx > 0. && sx <= (span as f32 * px - 800.).max(0.));
    }

    #[test]
    fn gantt_clamps_extreme_dates_and_preserves_scroll_and_computed_guards() {
        let extreme = [
            DateSpan { rec_idx: 0, start_day: i64::MIN, end_day: i64::MAX },
            DateSpan { rec_idx: 1, start_day: -700_000, end_day: 3_000_000 },
        ];
        let (origin, span) = compute_window(&extreme, 20_100, GanttScale::Day);
        assert!(span <= MAX_SPAN_DAYS);
        assert!(origin >= 20_100 - MAX_SPAN_DAYS);

        let px = px_per_day(GanttScale::Week);
        let s1 = shift_scroll_for_origin(800., 20_000, 19_990, px, 600., 400);
        assert_eq!(s1, 800. + 10. * px);

        let s2 = shift_scroll_for_scale(1000., 20_000, GanttScale::Week, 19_925, GanttScale::Month, 600., 600);
        let center_before = 20_000. + ((1000. + 300.) / px_per_day(GanttScale::Week)) as f64;
        let center_after = 19_925. + ((s2 + 300.) / px_per_day(GanttScale::Month)) as f64;
        assert!((center_before - center_after).abs() < 0.5);

        assert_eq!(bar_capabilities(false, false, false, false, 100.), (false, false, false));
        assert_eq!(bar_capabilities(false, true, true, true, 100.), (false, false, true));
        assert_eq!(bar_capabilities(true, false, true, true, 100.), (false, true, false));
        assert_eq!(bar_capabilities(true, false, true, false, 100.), (true, false, false));
        assert_eq!(bar_capabilities(true, true, true, true, 100.), (true, true, true));
        assert_eq!(bar_capabilities(true, true, true, true, 16.), (true, false, false));
    }
}
