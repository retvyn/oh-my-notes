use super::style::*;
use super::*;
use crate::design::{Align, Button, ButtonSize, Popover, color, hang, motion, shadow, space, text};
use crate::ui::ui_text;
use std::time::Duration;
use web_time::Instant;

const SUB_H: f32 = 40.;
const WEEKDAY_H: f32 = 28.;
const DAY_HEAD_H: f32 = 28.;
const BAR_H_PX: f32 = 22.;
const BAR_STEP: f32 = 24.;
const MAX_LANES: usize = 3;
const WEEK_MIN_H: f32 = DAY_HEAD_H + MAX_LANES as f32 * BAR_STEP + space::S8;
const CAL_MORE_GRP: SharedString = SharedString::new_static("tb-cal-more");

#[derive(Clone)]
struct CalDrag {
    rec_id: RecId,
    title: String,
    orig_start_day: i64,
    orig_end_day: i64,
    bg: Hsla,
    fg: Hsla,
}

impl Render for CalDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let title = if self.title.is_empty() { style::label("未命名记录") } else { self.title.clone() };
        div().h(px(BAR_H_PX)).max_w(px(200.)).px(px(space::S2)).rounded(px(4.))
            .bg(self.bg).text_color(self.fg).shadow(shadow::picked()).opacity(0.96)
            .flex().items_center().font_family(crate::theme::DOC_UI_FONT).text_size(px(text_xs()))
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title).optical()))
    }
}

struct CalCtx<'a> {
    v: &'a TableView,
    base: &'a Base,
    t: &'a Table,
    view: &'a View,
    cur_month: (i64, u32),
    today_day: i64,
    today_ms: i64,
    date_fid: FieldId,
    start_fid: Option<FieldId>,
    end_fid: Option<FieldId>,
    editable_date: bool,
    editable_start: bool,
    editable_end: bool,
    spans: &'a [query::DateSpan],
    span_lookup: HashMap<usize, (i64, i64)>,
    elapsed: Duration,
    reduced: bool,
}

#[derive(Default)]
pub(super) struct CalendarUi {
    year: Option<i64>,
    month: Option<u32>,
    overflow_day: Option<(i64, Point<Pixels>)>,
    unscheduled_open: bool,
    drop_day: Option<i64>,
    entered: Option<Instant>,
    scroll: std::cell::RefCell<Option<(ScrollHandle, Rc<crate::design::ScrollBar>)>>,
}

impl CalendarUi {
    pub(super) fn reset(&mut self) {
        self.year = None;
        self.month = None;
        self.overflow_day = None;
        self.unscheduled_open = false;
        self.drop_day = None;
        self.entered = None;
        *self.scroll.borrow_mut() = None;
    }

    pub(super) fn has_overlay(&self) -> bool { self.overflow_day.is_some() || self.unscheduled_open }

    pub(super) fn close_overlay(&mut self) {
        self.overflow_day = None;
        self.unscheduled_open = false;
    }
}

pub(super) fn prepare(v: &mut TableView, _window: &mut Window, cx: &mut Context<TableView>) {
    if v.calendar.year.is_none() || v.calendar.month.is_none() {
        let (y, m, ..) = field::date_parts(field::today());
        v.calendar.year = Some(y);
        v.calendar.month = Some(m);
    }
    if v.calendar.entered.is_none() { v.calendar.entered = Some(Instant::now()); }
    if !cx.has_active_drag() && v.calendar.drop_day.is_some() { v.calendar.drop_day = None; }
}

fn step_month(year: i64, month: u32, by: i32) -> (i64, u32) {
    let k = year * 12 + i64::from(month) - 1 + i64::from(by);
    (k.div_euclid(12), k.rem_euclid(12) as u32 + 1)
}

fn month_grid(year: i64, month: u32) -> (i64, usize) {
    let first = fdl_core::time::days_from_civil(year, month, 1);
    let lead = fdl_core::time::weekday(year, month, 1) as i64;
    let dim = fdl_core::time::days_in_month(year, month) as usize;
    let weeks = (lead as usize + dim).div_ceil(7).clamp(5, 6);
    (first - lead, weeks)
}

fn bound_dates(t: &Table, view: &View) -> (Option<FieldId>, Option<FieldId>) {
    let start = view.opts.date.and_then(|id| t.field(id)).filter(|f| f.ty.is_date()).map(|f| f.id);
    let end = view.opts.end.and_then(|id| t.field(id)).filter(|f| f.ty.is_date()).map(|f| f.id);
    (start, end)
}

fn shifted_cells(rec: &Record, date_fid: FieldId, end_fid: Option<FieldId>, orig_start_day: i64, orig_end_day: i64, target_day: i64) -> Vec<(RecId, FieldId, Value)> {
    let delta = target_day - orig_start_day;
    if delta == 0 { return vec![]; }
    let has_start = matches!(rec.get(date_fid), Value::Date(_));
    let has_end = end_fid.is_some_and(|ef| matches!(rec.get(ef), Value::Date(_)));
    let mut cells = vec![];
    if has_start {
        let st_rem = match rec.get(date_fid) { Value::Date(ms) => ms.rem_euclid(DAY_MS), _ => 0 };
        cells.push((rec.id, date_fid, Value::Date(target_day * DAY_MS + st_rem)));
        if let Some(ef) = end_fid && has_end {
            let end_rem = match rec.get(ef) { Value::Date(ms) => ms.rem_euclid(DAY_MS), _ => 0 };
            let span = (orig_end_day - orig_start_day).max(0);
            cells.push((rec.id, ef, Value::Date((target_day + span) * DAY_MS + end_rem)));
        }
    } else if let Some(ef) = end_fid && has_end {
        let end_rem = match rec.get(ef) { Value::Date(ms) => ms.rem_euclid(DAY_MS), _ => 0 };
        cells.push((rec.id, ef, Value::Date(target_day * DAY_MS + end_rem)));
    } else {
        cells.push((rec.id, date_fid, Value::Date(target_day * DAY_MS)));
    }
    cells
}

fn drop_col_from_x(bounds: Bounds<Pixels>, x: Pixels) -> i64 {
    let w = f32::from(bounds.size.width).max(1.);
    let rel = f32::from(x - bounds.origin.x);
    ((rel / (w / 7.)).floor() as i64).clamp(0, 6)
}

fn can_drag_record(r: &Record, start_f: Option<FieldId>, end_f: Option<FieldId>, editable_start: bool, editable_end: bool) -> bool {
    match (start_f, end_f) {
        (Some(sf), Some(ef)) => {
            let (hs, he) = (matches!(r.get(sf), Value::Date(_)), matches!(r.get(ef), Value::Date(_)));
            (hs || he) && (!hs || editable_start) && (!he || editable_end)
        }
        (Some(_), None) => editable_start,
        (None, Some(_)) => editable_end,
        (None, None) => false,
    }
}

fn commit_reschedule(v: &mut TableView, drag: &CalDrag, target_day: i64, cx: &mut Context<TableView>) {
    v.calendar.drop_day = None;
    let cells = {
        let st = v.state.read(cx);
        let Some(t) = st.doc.base.table(v.table) else { return };
        let Some(view) = t.view(v.view) else { return };
        let (start_f, end_f) = bound_dates(t, view);
        let end_distinct = end_f.filter(|&e| Some(e) != start_f);
        let Some(date_fid) = start_f.or(end_f) else { return };
        let Some(rec) = t.record(drag.rec_id) else { return };
        let ed_start = start_f.and_then(|id| t.field(id)).is_some_and(|f| !f.ty.computed());
        let ed_end = end_distinct.and_then(|id| t.field(id)).is_some_and(|f| !f.ty.computed());
        if !can_drag_record(rec, start_f, end_distinct, ed_start, ed_end) { return; }
        shifted_cells(rec, date_fid, end_distinct, drag.orig_start_day, drag.orig_end_day, target_day)
    };
    if !cells.is_empty() { v.set_cells(cells, cx); }
    cx.notify();
}

fn sub_header(v: &TableView, vy: i64, vm: u32, unscheduled_count: usize, cx: &Context<TableView>) -> AnyElement {
    let heading = month_year_label(vy, vm);
    let nav_btn = |id: &'static str, by: i32, glyph: &'static str| {
        div().id(id).flex_none().h(px(space::S8)).px(px(2.)).flex().items_center().justify_center().cursor_control()
            .group(id)
            .child(div().size(px(crate::design::geo().tool_h)).rounded(px(6.)).flex().items_center().justify_center()
                .group_hover(id, |s| s.bg(Theme::fill_hover()))
                .child(icon(glyph, 15., Theme::text())))
            .on_click(cx.listener(move |v, _, _, cx| {
                let (ny, nm) = step_month(vy, vm, by);
                v.calendar.year = Some(ny);
                v.calendar.month = Some(nm);
                v.calendar.close_overlay();
                cx.notify();
            }))
    };
    let today_btn = div().id("tb-cal-today").flex_none().h(px(space::S8)).px(px(2.)).flex().items_center().justify_center().cursor_control()
        .group("tb-cal-today")
        .child(div().h(px(crate::design::geo().tool_h)).px(px(space::S2)).rounded(px(6.)).flex().items_center().justify_center()
            .group_hover("tb-cal-today", |s| s.bg(Theme::fill_hover()))
            .text_size(px(text_sm())).text_color(Theme::text()).child(ui_text(style::label("今天")).optical()))
        .on_click(cx.listener(|v, _, _, cx| {
            let (ty, tm, ..) = field::date_parts(field::today());
            v.calendar.year = Some(ty);
            v.calendar.month = Some(tm);
            v.calendar.close_overlay();
            cx.notify();
        }));
    let left = div().flex().items_center().gap(px(space::S3))
        .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).font_features(text::tabular_nums()).text_color(Theme::text())
            .child(ui_text(heading).optical()))
        .child(div().flex().items_center().child(nav_btn("tb-cal-prev", -1, "chevron-left")).child(today_btn).child(nav_btn("tb-cal-next", 1, "chevron-right")));
    let right = (unscheduled_count > 0).then(|| {
        let open = v.calendar.unscheduled_open;
        Button::outline("tb-cal-unsched").sized(ButtonSize::Sm).has_popup().selected(open)
            .label(format!("{} {unscheduled_count}", style::label("未排期")))
            .font_features(text::tabular_nums())
            .overlay_child(v.anchor("tb-cal-unsched"))
            .on_click(cx.listener(|v, _, window, cx| {
                v.calendar.overflow_day = None;
                v.calendar.unscheduled_open = !v.calendar.unscheduled_open;
                if v.calendar.unscheduled_open { window.focus(&v.focus, cx); }
                cx.notify();
            }))
    });
    div().flex_none().h(px(SUB_H)).px(px(space::S4)).border_b_1().border_color(color::border())
        .flex().items_center().justify_between()
        .child(left).children(right).into_any_element()
}

fn weekday_header() -> AnyElement {
    let days = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
    div().flex_none().h(px(WEEKDAY_H)).flex().border_b_1().border_color(color::border()).bg(header_bg())
        .children(days.into_iter().map(|d| {
            div().flex_1().min_w_0().h_full().flex().items_center().justify_center()
                .text_size(px(text_xs())).text_color(Theme::text_caption())
                .child(ui_text(style::label(d)).optical())
        })).into_any_element()
}

fn render_day_cell(ctx: &CalCtx<'_>, slot: usize, day: i64, overflow_count: usize, cx: &Context<TableView>) -> AnyElement {
    let col_idx = slot % 7;
    let (y, m, d) = day_civil(day);
    let outside = (y, m) != ctx.cur_month;
    let is_today = day == ctx.today_day;
    let is_drop = ctx.v.calendar.drop_day == Some(day);
    let group: SharedString = format!("tb-cal-d-{slot}").into();
    let num: AnyElement = if is_today {
        div().size(px(22.)).rounded_full().bg(color::primary()).text_color(color::primary_foreground())
            .flex().items_center().justify_center().text_size(px(text_xs())).font_features(text::tabular_nums())
            .child(ui_text(d.to_string()).optical()).into_any_element()
    } else {
        div().h(px(22.)).px(px(4.)).flex().items_center().text_size(px(text_xs())).font_features(text::tabular_nums())
            .text_color(if outside { Theme::text_placeholder() } else { Theme::text() })
            .child(ui_text(d.to_string()).optical()).into_any_element()
    };
    let date_fid = ctx.date_fid;
    let add_btn = ctx.editable_date.then(|| {
        div().id(("tb-cal-add", slot)).flex_none().size(px(space::S8)).my(px(-2.)).mr(px(-4.))
            .flex().items_center().justify_center().cursor_control().invisible().group_hover(group.clone(), |s| s.visible())
            .child(div().size(px(24.)).rounded(px(6.)).flex().items_center().justify_center().hover(|s| s.bg(Theme::fill_hover()))
                .child(icon("plus", 12., Theme::icon())))
            .on_click(cx.listener(move |v, _, window, cx| { v.add_record_with(vec![(date_fid, Value::Date(day * DAY_MS))], true, true, window, cx); }))
    });
    div().id(("tb-cal-cell", slot)).group(group).relative().flex_1().min_w_0().h_full()
        .when(col_idx < 6, |el| el.border_r_1().border_color(color::border()))
        .when(outside, |el| el.bg(color::muted_half()))
        .when(is_drop, |el| el.child(div().absolute().inset_0().bg(color::accent()).shadow(vec![shadow::ring(Theme::primary(), 1.5)])))
        .child(div().h(px(DAY_HEAD_H)).px(px(space::S2)).flex().items_center().justify_between().child(num).children(add_btn))
        .when(overflow_count > 0, |el| el.child(
            div().id(("tb-cal-more", slot)).group(CAL_MORE_GRP)
                .absolute().left(px(space::S1)).bottom_0().h(px(space::S8)).pb(px(space::S1))
                .flex().items_end().cursor_control()
                .child(div().h(px(space::S5)).px(px(space::S2)).rounded(px(4.)).flex().items_center()
                    .text_size(px(11.)).font_features(text::tabular_nums())
                    .text_color(Theme::text_caption()).group_hover(CAL_MORE_GRP, |s| s.bg(Theme::fill_hover()).text_color(Theme::text()))
                    .child(ui_text(format!("+{overflow_count}")).optical()))
                .on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| {
                    v.calendar.unscheduled_open = false;
                    v.calendar.overflow_day = Some((day, ev.position()));
                    window.focus(&v.focus, cx);
                    cx.notify();
                }))
        ))
        .into_any_element()
}

fn render_bar(ctx: &CalCtx<'_>, w_idx: usize, bar: &query::CalendarBar, span_days: (i64, i64), opacity: f32, cx: &Context<TableView>) -> AnyElement {
    let r = &ctx.t.records[bar.rec_idx];
    let rid = r.id;
    let title = ctx.t.title(r);
    let shown = if title.is_empty() { style::label("未命名记录") } else { title.clone() };
    let (bg, fg) = bar_colors(ctx.base, ctx.t, r, ctx.view, ctx.today_ms, true);
    let top = DAY_HEAD_H + bar.lane as f32 * BAR_STEP;
    let bar_id = (rid as usize) << 6 | (w_idx << 3) | bar.col_start;
    let draggable = can_drag_record(r, ctx.start_fid, ctx.end_fid, ctx.editable_start, ctx.editable_end);
    let has_body = ctx.v.record_has_body(r, cx);
    let pill = div().id(("tb-cal-bar", bar_id)).w_full().h_full().px(px(space::S2))
        .bg(bg).text_color(fg).flex().items_center().gap(px(4.)).cursor_control().overflow_hidden()
        .when(bar.starts_here, |d| d.rounded_l(px(4.)))
        .when(bar.ends_here, |d| d.rounded_r(px(4.)))
        .when(opacity < 0.999, |d| d.opacity(opacity))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(text_xs())).child(ui_text(shown).optical()))
        .when(has_body, |d| d.child(div().flex_none().opacity(0.8).child(icon("file-text", 11., fg))))
        .on_click(cx.listener(move |v, _, window, cx| v.open_record(rid, window, cx)))
        .on_mouse_down(MouseButton::Right, cx.listener(move |v, ev: &MouseDownEvent, _, cx| v.open_cell_menu(rid, ev.position, cx)))
        .when(draggable, |d| d.on_drag(CalDrag { rec_id: rid, title, orig_start_day: span_days.0, orig_end_day: span_days.1, bg, fg }, |d, _, _, cx| cx.new(|_| d.clone())));
    div().absolute().top(px(top)).left(relative(bar.col_start as f32 / 7.)).w(relative(bar.col_span as f32 / 7.)).h(px(BAR_H_PX))
        .pl(px(if bar.starts_here { space::S1 } else { 0. }))
        .pr(px(if bar.ends_here { space::S1 } else { 0. }))
        .child(pill).into_any_element()
}

fn render_week_row(ctx: &CalCtx<'_>, w_idx: usize, week_start: i64, bar_seq: &mut usize, cx: &Context<TableView>) -> AnyElement {
    let bars = query::calendar_week_bars(ctx.spans, week_start);
    let mut overflow = [0usize; 7];
    for b in &bars {
        if b.lane >= MAX_LANES {
            for slot in overflow.iter_mut().take((b.col_start + b.col_span).min(7)).skip(b.col_start) { *slot += 1; }
        }
    }
    let mut row = div().id(("tb-cal-week", w_idx)).relative().flex_1().min_h(px(WEEK_MIN_H)).flex()
        .border_b_1().border_color(color::border())
        .on_drag_move(cx.listener(move |v, ev: &DragMoveEvent<CalDrag>, _, cx| {
            if !ev.bounds.contains(&ev.event.position) { return; }
            let day = week_start + drop_col_from_x(ev.bounds, ev.event.position.x);
            if v.calendar.drop_day != Some(day) { v.calendar.drop_day = Some(day); cx.notify(); }
        }))
        .on_drop(cx.listener(move |v, drag: &CalDrag, _, cx| {
            let day = v.calendar.drop_day.unwrap_or(week_start);
            commit_reschedule(v, drag, day, cx);
        }));
    for (c, &ov) in overflow.iter().enumerate() {
        row = row.child(render_day_cell(ctx, w_idx * 7 + c, week_start + c as i64, ov, cx));
    }
    for b in &bars {
        if b.lane >= MAX_LANES { continue; }
        let span_days = ctx.span_lookup.get(&b.rec_idx).copied().unwrap_or((week_start + b.col_start as i64, week_start + b.col_start as i64));
        let opacity = motion::stagger_opacity(ctx.elapsed, *bar_seq, ctx.reduced);
        *bar_seq += 1;
        row = row.child(render_bar(ctx, w_idx, b, span_days, opacity, cx));
    }
    row.into_any_element()
}

fn unscheduled_popover(ctx: &CalCtx<'_>, unscheduled: &[usize], cx: &Context<TableView>) -> Option<AnyElement> {
    if !ctx.v.calendar.unscheduled_open || unscheduled.is_empty() { return None; }
    let anchor_b = ctx.v.anchors.borrow().get("tb-cal-unsched").copied()?;
    let (pos, corner) = hang(anchor_b, Align::End, None);
    let mut list = Popover::new("tb-cal-unsched-pop").occlude().w(px(260.)).fit(crate::design::room(pos, corner).min(340.)).py(px(space::S1))
        .on_mouse_down_out(cx.listener(|v, _, _, cx| { v.calendar.unscheduled_open = false; cx.notify(); }));
    for &ri in unscheduled {
        let r = &ctx.t.records[ri];
        let rid = r.id;
        let title = ctx.t.title(r);
        let (bg, _) = bar_colors(ctx.base, ctx.t, r, ctx.view, ctx.today_ms, true);
        let has_body = ctx.v.record_has_body(r, cx);
        list = list.child(list_row(("tb-cal-u", rid as usize))
            .child(div().flex_none().size(px(8.)).rounded_full().bg(bg))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_color(if title.is_empty() { Theme::text_placeholder() } else { Theme::text() })
                .child(ui_text(if title.is_empty() { style::label("未命名记录") } else { title }).optical()))
            .when(has_body, |d| d.child(icon("file-text", 12., Theme::text_placeholder())))
            .on_click(cx.listener(move |v, _, window, cx| { v.calendar.unscheduled_open = false; v.open_record(rid, window, cx); })));
    }
    Some(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(list)).with_priority(5).into_any_element())
}

fn day_overflow_popover(ctx: &CalCtx<'_>, cx: &Context<TableView>) -> Option<AnyElement> {
    let (day, pos) = ctx.v.calendar.overflow_day?;
    let (y, m, d) = day_civil(day);
    let mut list = Popover::new("tb-cal-day-pop").occlude().w(px(260.)).fit(320.).py(px(space::S1))
        .on_mouse_down_out(cx.listener(|v, _, _, cx| { v.calendar.overflow_day = None; cx.notify(); }))
        .child(div().px(px(space::S3)).py(px(space::S1)).text_size(px(text_xs())).font_features(text::tabular_nums()).text_color(Theme::text_caption())
            .child(ui_text(format!("{y:04}-{m:02}-{d:02}")).optical()));
    for s in ctx.spans.iter().filter(|s| s.start_day <= day && day <= s.end_day) {
        let r = &ctx.t.records[s.rec_idx];
        let rid = r.id;
        let title = ctx.t.title(r);
        let (bg, _) = bar_colors(ctx.base, ctx.t, r, ctx.view, ctx.today_ms, true);
        let has_body = ctx.v.record_has_body(r, cx);
        list = list.child(list_row(("tb-cal-o", rid as usize))
            .child(div().flex_none().size(px(8.)).rounded_full().bg(bg))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_color(if title.is_empty() { Theme::text_placeholder() } else { Theme::text() })
                .child(ui_text(if title.is_empty() { style::label("未命名记录") } else { title }).optical()))
            .when(has_body, |d| d.child(icon("file-text", 12., Theme::text_placeholder())))
            .on_click(cx.listener(move |v, _, window, cx| { v.calendar.overflow_day = None; v.open_record(rid, window, cx); })));
    }
    Some(deferred(anchored().position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(list)).with_priority(5).into_any_element())
}

pub(super) fn render(v: &TableView, base: &Base, t: &Table, view: &View, window: &mut Window, cx: &Context<TableView>) -> AnyElement {
    let (start_f, end_f) = bound_dates(t, view);
    let end_distinct = end_f.filter(|&e| Some(e) != start_f);
    let Some(date_fid) = start_f.or(end_f) else { return TableView::date_empty_state("tb-cal-empty", ViewKind::Calendar, t, view, cx) };
    let editable_date = t.field(date_fid).is_some_and(|f| !f.ty.computed());
    let editable_start = start_f.and_then(|id| t.field(id)).is_some_and(|f| !f.ty.computed());
    let editable_end = end_distinct.and_then(|id| t.field(id)).is_some_and(|f| !f.ty.computed());
    let today_ms = field::today();
    let today_day = today_ms.div_euclid(DAY_MS);
    let (ty, tm, ..) = field::date_parts(today_ms);
    let (vy, vm) = (v.calendar.year.unwrap_or(ty), v.calendar.month.unwrap_or(tm));
    let (first_day, weeks) = month_grid(vy, vm);
    let (spans, unscheduled) = query::date_spans(base, t, view);
    let span_lookup: HashMap<usize, (i64, i64)> = spans.iter().map(|s| (s.rec_idx, (s.start_day, s.end_day))).collect();
    let reduced = motion::reduced(cx);
    let elapsed = v.calendar.entered.map_or(Duration::from_secs(1), |t| t.elapsed());
    if motion::stagger_active(elapsed, spans.len().min(8), reduced) { window.request_animation_frame(); }
    let ctx = CalCtx { v, base, t, view, cur_month: (vy, vm), today_day, today_ms, date_fid, start_fid: start_f, end_fid: end_distinct, editable_date, editable_start, editable_end, spans: &spans, span_lookup, elapsed, reduced };
    let (handle, sb) = v.calendar.scroll.borrow_mut().get_or_insert_with(|| (ScrollHandle::new(), Rc::new(crate::design::ScrollBar::rounded(0.)))).clone();
    let mut weeks_col = div().w_full().min_h_full().flex().flex_col();
    let mut bar_seq = 0usize;
    for w_idx in 0..weeks {
        weeks_col = weeks_col.child(render_week_row(&ctx, w_idx, first_day + w_idx as i64 * 7, &mut bar_seq, cx));
    }
    let grid = div().id("tb-cal-grid").relative().flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(&handle)
        .child(weeks_col)
        .child(sb.render(&handle));
    div().id("tb-calendar").relative().flex_1().min_h_0().w_full().flex().flex_col()
        .child(sub_header(v, vy, vm, unscheduled.len(), cx))
        .child(weekday_header())
        .child(grid)
        .children(unscheduled_popover(&ctx, &unscheduled, cx))
        .children(day_overflow_popover(&ctx, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{DAY_MS, day_civil, month_grid, shifted_cells, step_month};
    use fdl_core::table::{Record, Value, field};

    #[test]
    fn month_grid_is_monday_first_and_five_or_six_weeks() {
        let (start, weeks) = month_grid(2026, 12);
        assert_eq!(day_civil(start), (2026, 11, 30));
        assert_eq!(weeks, 5);
        assert_eq!(fdl_core::time::weekday(2026, 11, 30), 0);
        let (s2, w2) = month_grid(2026, 11);
        assert_eq!(day_civil(s2), (2026, 10, 26));
        assert_eq!(w2, 6);
        assert_eq!(step_month(2026, 1, -1), (2025, 12));
        assert_eq!(step_month(2026, 12, 1), (2027, 1));
    }

    #[test]
    fn reschedule_preserves_multi_day_duration_and_clock_time() {
        let d1 = fdl_core::time::days_from_civil(2026, 12, 10);
        let d2 = fdl_core::time::days_from_civil(2026, 12, 13);
        let target = fdl_core::time::days_from_civil(2026, 12, 15);
        let mut r = Record { id: 7, ..Default::default() };
        r.set(1, Value::Date(field::date_ms(2026, 12, 10, 9, 30)));
        r.set(2, Value::Date(field::date_ms(2026, 12, 13, 18, 0)));
        let moved = shifted_cells(&r, 1, Some(2), d1, d2, target);
        assert_eq!(moved, vec![
            (7, 1, Value::Date(field::date_ms(2026, 12, 15, 9, 30))),
            (7, 2, Value::Date(field::date_ms(2026, 12, 18, 18, 0))),
        ]);
        assert!(shifted_cells(&r, 1, Some(2), d1, d2, d1).is_empty());
        let mut single = Record { id: 8, ..Default::default() };
        single.set(1, Value::Date(d1 * DAY_MS));
        assert_eq!(shifted_cells(&single, 1, Some(2), d1, d1, target), vec![(8, 1, Value::Date(target * DAY_MS))]);
        assert!(super::can_drag_record(&r, Some(1), Some(2), true, true));
        assert!(!super::can_drag_record(&r, Some(1), Some(2), true, false));
        assert!(super::can_drag_record(&single, Some(1), Some(2), true, false));
        assert!(super::WEEK_MIN_H >= super::DAY_HEAD_H + super::MAX_LANES as f32 * super::BAR_STEP + super::space::S8);
    }
}
