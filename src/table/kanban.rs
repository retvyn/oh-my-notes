use super::style::*;
use super::*;
use crate::design::{Button, ButtonSize, IconMorph, color, concentric, motion, shadow, space, text};
use crate::ui::ui_text;
use std::time::Duration;
use web_time::Instant;

const COL_W: f32 = 280.;
const COLLAPSED_W: f32 = 40.;
const COL_R: f32 = crate::design::G.card_r;
const COL_PAD: f32 = space::S2;
const CARD_R: f32 = concentric(COL_R, COL_PAD);
const CARD_W: f32 = COL_W - 2. * COL_PAD;

#[derive(Clone, Debug, PartialEq, Eq)]
struct DropTarget {
    col: Option<OptId>,
    slot: Option<usize>,
}

#[derive(Clone)]
struct CardDrag {
    rec_id: RecId,
    title: String,
    accent: Option<Hsla>,
}

impl Render for CardDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let title = if self.title.is_empty() { style::label("未命名记录") } else { self.title.clone() };
        div().w(px(CARD_W)).p(px(space::S3)).rounded(px(CARD_R))
            .bg(color::card()).shadow(shadow::picked()).opacity(0.96)
            .font_family(crate::theme::DOC_UI_FONT).text_size(px(text_sm())).text_color(Theme::text())
            .when_some(self.accent, |d, c| d.border_l(px(3.)).border_color(c))
            .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(ui_text(title).optical()))
    }
}

struct BoardCtx<'a> {
    v: &'a TableView,
    base: &'a Base,
    t: &'a Table,
    view: &'a View,
    sf: &'a Field,
    card_fields: Vec<&'a Field>,
    today: i64,
    elapsed: Duration,
    reduced: bool,
}

#[derive(Default)]
pub(super) struct KanbanUi {
    adding: Option<Option<OptId>>,
    add_input: Option<(Entity<TextField>, Subscription)>,
    adding_opt: bool,
    opt_input: Option<(Entity<TextField>, Subscription)>,
    drop_target: Option<DropTarget>,
    col_scrolls: std::cell::RefCell<HashMap<Option<OptId>, (ScrollHandle, Rc<crate::design::ScrollBar>)>>,
    entered: Option<Instant>,
}

impl KanbanUi {
    pub(super) fn reset(&mut self) {
        self.adding = None;
        self.add_input = None;
        self.adding_opt = false;
        self.opt_input = None;
        self.drop_target = None;
        self.col_scrolls.borrow_mut().clear();
        self.entered = None;
    }

    pub(super) fn has_overlay(&self) -> bool { self.adding.is_some() || self.adding_opt }

    pub(super) fn close_overlay(&mut self) {
        self.adding = None;
        self.add_input = None;
        self.adding_opt = false;
        self.opt_input = None;
    }
}

pub(super) fn prepare(v: &mut TableView, _window: &mut Window, cx: &mut Context<TableView>) {
    if v.kanban.entered.is_none() { v.kanban.entered = Some(Instant::now()); }
    if !cx.has_active_drag() && v.kanban.drop_target.is_some() { v.kanban.drop_target = None; }
}

fn col_fold_key(opt: Option<OptId>) -> String {
    match opt { Some(id) => format!("kb:{id}"), None => "kb:none".to_string() }
}

fn col_elem_id(opt: Option<OptId>) -> usize { opt.map_or(0, |id| id as usize) }

fn stack_field<'a>(t: &'a Table, view: &View) -> Option<&'a Field> {
    view.opts.stack.and_then(|id| t.field(id)).filter(|f| matches!(f.ty, FieldType::SingleSelect | FieldType::Person))
}

fn drop_target_pos(table_len: usize, col_indices: &[usize], dragged_idx: Option<usize>, slot: Option<usize>) -> Option<usize> {
    let old_pos = dragged_idx.and_then(|d| col_indices.iter().position(|&i| i == d));
    let rest: Vec<usize> = col_indices.iter().copied().filter(|i| Some(*i) != dragged_idx).collect();
    if rest.is_empty() { return None; }
    let s = match slot {
        Some(s) => {
            if old_pos.is_some_and(|p| s == p || s == p + 1) { return None; }
            let adj = if old_pos.is_some_and(|p| p < s) { s - 1 } else { s };
            adj.min(rest.len())
        }
        None => rest.len(),
    };
    Some(match rest.get(s) { Some(&idx) => idx, None => (rest[rest.len() - 1] + 1).min(table_len) })
}

fn commit_drop(v: &mut TableView, stack_fid: FieldId, rec_id: RecId, target_opt: Option<OptId>, cx: &mut Context<TableView>) {
    let slot = v.kanban.drop_target.take().filter(|d| d.col == target_opt).and_then(|d| d.slot);
    let (tid, target_pos) = {
        let st = v.state.read(cx);
        let base = &st.doc.base;
        let Some(t) = base.table(v.table) else { return };
        let Some(view) = t.view(v.view) else { return };
        let pos = if view.opts.sorts.is_empty() {
            let cols = query::kanban(base, t, view);
            let col_indices = cols.into_iter().find(|(o, _)| *o == target_opt).map(|(_, r)| r).unwrap_or_default();
            drop_target_pos(t.records.len(), &col_indices, t.index_of(rec_id), slot)
        } else { None };
        (t.id, pos)
    };
    v.commit_doc(cx, |d| d.move_kanban_card(tid, stack_fid, rec_id, target_opt, target_pos));
    cx.notify();
}

fn begin_quick_add(v: &mut TableView, col: Option<OptId>, window: &mut Window, cx: &mut Context<TableView>) {
    v.kanban.adding_opt = false;
    v.kanban.opt_input = None;
    let input = cx.new(|cx| { let mut t = TextField::new(style::label("请输入"), cx); t.size = text_sm(); t });
    let sub = cx.subscribe_in(&input, window, move |v, inp, ev: &TextFieldEvent, window, cx| match ev {
        TextFieldEvent::Submit => submit_quick_add(v, col, inp.clone(), true, window, cx),
        TextFieldEvent::Cancel => { v.kanban.close_overlay(); v.focus(window, cx); cx.notify(); }
        _ => cx.notify(),
    });
    window.focus(&input.focus_handle(cx), cx);
    v.kanban.adding = Some(col);
    v.kanban.add_input = Some((input, sub));
    cx.notify();
}

fn quick_add_cells(t: &Table, stack_fid: FieldId, text: &str, col: Option<OptId>) -> Vec<(FieldId, Value)> {
    let mut out = vec![];
    if let Some(p) = t.primary().filter(|f| !f.ty.computed()) { out.push((p.id, field::parse(p, text))); }
    out.push((stack_fid, match col { Some(oid) => Value::Select(vec![oid]), None => Value::Empty }));
    out
}

fn submit_quick_add(v: &mut TableView, col: Option<OptId>, input: Entity<TextField>, keep_open: bool, window: &mut Window, cx: &mut Context<TableView>) {
    let text = input.read(cx).text.trim().to_string();
    if text.is_empty() {
        if !keep_open { v.kanban.close_overlay(); cx.notify(); }
        return;
    }
    let extra = {
        let st = v.state.read(cx);
        let Some(t) = st.doc.base.table(v.table) else { return };
        let Some(view) = t.view(v.view) else { return };
        let Some(sf) = stack_field(t, view) else { return };
        quick_add_cells(t, sf.id, &text, col)
    };
    v.add_record_with(extra, true, false, window, cx);
    if keep_open {
        input.update(cx, |t, cx| t.set_text("", cx));
        window.focus(&input.focus_handle(cx), cx);
    } else {
        v.kanban.close_overlay();
    }
    cx.notify();
}

fn begin_add_option(v: &mut TableView, stack_fid: FieldId, window: &mut Window, cx: &mut Context<TableView>) {
    v.kanban.adding = None;
    v.kanban.add_input = None;
    let input = cx.new(|cx| { let mut t = TextField::new(style::label("请输入选项"), cx); t.size = text_sm(); t });
    let sub = cx.subscribe_in(&input, window, move |v, inp, ev: &TextFieldEvent, window, cx| match ev {
        TextFieldEvent::Submit => submit_add_option(v, stack_fid, inp.clone(), window, cx),
        TextFieldEvent::Cancel => { v.kanban.close_overlay(); v.focus(window, cx); cx.notify(); }
        _ => cx.notify(),
    });
    window.focus(&input.focus_handle(cx), cx);
    v.kanban.adding_opt = true;
    v.kanban.opt_input = Some((input, sub));
    cx.notify();
}

fn submit_add_option(v: &mut TableView, stack_fid: FieldId, input: Entity<TextField>, window: &mut Window, cx: &mut Context<TableView>) {
    let name = input.read(cx).text.trim().to_string();
    if !name.is_empty() { v.add_select_option(stack_fid, &name, cx); }
    v.kanban.close_overlay();
    v.focus(window, cx);
    cx.notify();
}

fn empty_board(t: &Table, view: &View, cx: &Context<TableView>) -> AnyElement {
    let eligible: Vec<(FieldId, String, FieldType)> = t.ordered_fields(view).into_iter()
        .filter(|f| matches!(f.ty, FieldType::SingleSelect | FieldType::Person))
        .map(|f| (f.id, f.name.clone(), f.ty)).collect();
    let mut box_ = div().id("tb-kanban-empty").flex_1().min_h_0().flex().flex_col().items_center().justify_center().gap(px(space::S3))
        .child(icon(view_glyph(ViewKind::Kanban), 24., Theme::icon()));
    if !eligible.is_empty() {
        let (mk, at) = TableView::mark();
        let list = eligible.clone();
        box_ = box_.child(pick_box("tb-kb-pick-stack", div().text_color(Theme::text_placeholder()).child(style::label("选择字段")))
            .w(px(220.)).child(mk).on_click(cx.listener(move |v, _: &ClickEvent, _, cx| {
                let items: Vec<DropItem> = list.iter().map(|(_, n, ty)| DropItem::new(n.clone()).glyph(field_glyph(*ty))).collect();
                let ids: Vec<FieldId> = list.iter().map(|(id, ..)| *id).collect();
                v.open_dropdown(at.get(), 220., items, move |v, k, _, cx| if let Some(&fid) = ids.get(k) {
                    v.edit_view(cx, |view| { view.opts.stack = Some(fid); view.opts.folded.clear(); });
                }, cx);
            })));
        box_ = box_.child(Button::outline("tb-kb-create-stack").icon("plus").label(style::label("新建单选字段"))
            .on_click(cx.listener(|v, _, _, cx| { v.create_kanban_stack_field(cx); })));
    } else {
        box_ = box_.child(Button::primary("tb-kb-create-stack").icon("plus").label(style::label("新建单选字段"))
            .on_click(cx.listener(|v, _, _, cx| { v.create_kanban_stack_field(cx); })));
    }
    box_.into_any_element()
}

fn render_card_field(base: &Base, f: &Field, val: &Value) -> AnyElement {
    let icon_cell = || div().flex_none().h(px(20.)).flex().items_center().child(icon(field_glyph(f.ty), 12., Theme::text_placeholder()));
    match val {
        Value::Bool(b) => div().w_full().flex().items_center().gap(px(space::S2)).text_size(px(text_xs()))
            .child(div().flex_none().h(px(20.)).flex().items_center().child(checkbox(*b)))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_color(if *b { Theme::text() } else { Theme::text_caption() })
                .child(ui_text(f.name.clone()).optical()))
            .into_any_element(),
        Value::Number(n) if !matches!(f.ty, FieldType::Rating | FieldType::Progress) => div().w_full().flex().items_center().gap(px(space::S2)).text_size(px(text_xs()))
            .child(icon_cell())
            .child(div().flex_none().max_w(px(96.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_color(Theme::text_caption()).child(ui_text(f.name.clone()).optical()))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                .font_features(text::tabular_nums()).text_color(Theme::text())
                .child(ui_text(field::format_number(*n, f)).optical()))
            .into_any_element(),
        _ => div().w_full().flex().items_start().gap(px(space::S2)).text_size(px(text_xs()))
            .child(icon_cell())
            .child(div().flex_1().min_w_0().child(cell::value_view(base, f, val, true)))
            .into_any_element(),
    }
}

fn render_card(ctx: &BoardCtx<'_>, opt: Option<OptId>, pos: (usize, usize), r: &Record, opacity: f32, cx: &Context<TableView>) -> AnyElement {
    let (pos_in_col, total_in_col) = pos;
    let (rid, stack_fid) = (r.id, ctx.sf.id);
    let title = ctx.t.title(r);
    let accent = query::row_color(ctx.base, ctx.t, r, ctx.view, ctx.today).map(|slot| crate::design::alpha(tag_colors(slot).1, 0.8));
    let drop_slot = ctx.v.kanban.drop_target.as_ref().filter(|d| d.col == opt).and_then(|d| d.slot);
    let line_top = drop_slot == Some(pos_in_col);
    let line_bot = pos_in_col + 1 == total_in_col && drop_slot == Some(total_in_col);
    let has_body = ctx.v.record_has_body(r, cx);
    let mut body = div().w_full().p(px(space::S3)).when(accent.is_some(), |d| d.pl(px(space::S4)))
        .flex().flex_col().gap(px(space::S2))
        .child(div().w_full().flex().items_start().gap(px(space::S1))
            .child(div().flex_1().min_w_0().max_h(px(40.)).line_height(px(20.)).overflow_hidden().font_weight(FontWeight::MEDIUM)
                .text_color(if title.is_empty() { Theme::text_placeholder() } else { Theme::text() })
                .child(SharedString::from(if title.is_empty() { style::label("未命名记录") } else { title.clone() })))
            .when(has_body, |d| d.child(div().flex_none().h(px(20.)).flex().items_center().child(icon("file-text", 12., Theme::text_placeholder())))));
    for f in &ctx.card_fields {
        let val = r.get(f.id);
        if val.is_empty() { continue; }
        body = body.child(render_card_field(ctx.base, f, val));
    }
    let card = div().id(("tb-kb-card", rid as usize)).relative().w_full().rounded(px(CARD_R))
        .bg(color::card()).shadow(shadow::frame()).hover(|s| s.shadow(shadow::picked())).cursor_control().overflow_hidden()
        .when(opacity < 0.999, |d| d.opacity(opacity))
        .when_some(accent, |d, c| d.child(div().absolute().left_0().top_0().bottom_0().w(px(3.)).bg(c)))
        .child(body)
        .on_click(cx.listener(move |v, _, window, cx| v.open_record(rid, window, cx)))
        .on_mouse_down(MouseButton::Right, cx.listener(move |v, ev: &MouseDownEvent, _, cx| v.open_cell_menu(rid, ev.position, cx)))
        .on_drag(CardDrag { rec_id: rid, title, accent }, |d, _, _, cx| cx.new(|_| d.clone()))
        .on_drag_move(cx.listener(move |v, ev: &DragMoveEvent<CardDrag>, _, cx| {
            if !ev.bounds.contains(&ev.event.position) { return; }
            let slot = pos_in_col + usize::from(ev.event.position.y > ev.bounds.center().y);
            let next = Some(DropTarget { col: opt, slot: Some(slot) });
            if v.kanban.drop_target != next { v.kanban.drop_target = next; cx.notify(); }
        }))
        .on_drop(cx.listener(move |v, drag: &CardDrag, _, cx| commit_drop(v, stack_fid, drag.rec_id, opt, cx)));
    div().relative().w_full()
        .when(line_top, |d| d.child(div().absolute().left_0().right_0().top(px(-5.)).h(px(2.)).rounded_full().bg(Theme::primary())))
        .when(line_bot, |d| d.child(div().absolute().left_0().right_0().bottom(px(-5.)).h(px(2.)).rounded_full().bg(Theme::primary())))
        .child(card)
        .into_any_element()
}

fn col_badge(sf: &Field, opt: Option<OptId>) -> (AnyElement, Hsla, String) {
    match opt.and_then(|id| sf.option(id)) {
        Some(o) if sf.ty == FieldType::Person => (person(&o.name, o.color).into_any_element(), tag_colors(o.color).1, o.name.clone()),
        Some(o) => (tag(&o.name, o.color).into_any_element(), tag_colors(o.color).1, o.name.clone()),
        None => {
            let name = style::label("未分类");
            (crate::design::Badge::new(name.clone()).into_any_element(), Theme::text_caption(), name)
        }
    }
}

fn render_collapsed_col(ctx: &BoardCtx<'_>, opt: Option<OptId>, count: usize, cx: &Context<TableView>) -> AnyElement {
    let cid = col_elem_id(opt);
    let fold_key = col_fold_key(opt);
    let (_, dot_color, name) = col_badge(ctx.sf, opt);
    let is_target = ctx.v.kanban.drop_target.as_ref().is_some_and(|d| d.col == opt);
    let sf_id = ctx.sf.id;
    let chars: Vec<String> = name.chars().take(12).map(|c| c.to_string()).collect();
    div().id(("tb-kb-rail", cid)).flex_none().w(px(COLLAPSED_W)).h_full().py(px(space::S2)).px(px(space::S1))
        .rounded(px(COL_R)).bg(header_bg()).border_1().border_color(color::border()).cursor_control()
        .when(is_target, |d| d.shadow(vec![shadow::ring(Theme::primary(), 2.)]))
        .hover(|s| s.bg(Theme::fill_hover()))
        .flex().flex_col().items_center().gap(px(space::S2))
        .child(div().flex_none().size(px(space::S8)).flex().items_center().justify_center()
            .child(IconMorph::new(("tb-kb-im", cid), "chevron-right", 14., Theme::icon())))
        .child(div().flex_none().size(px(8.)).rounded_full().bg(dot_color))
        .child(div().flex_none().text_size(px(text_xs())).font_features(text::tabular_nums()).text_color(Theme::text_caption()).child(ui_text(format!("{count}")).optical()))
        .child(div().flex_1().min_h_0().overflow_hidden().flex().flex_col().items_center().gap(px(1.)).text_size(px(text_xs())).text_color(Theme::text_caption())
            .children(chars.into_iter().map(|ch| div().line_height(px(14.)).child(SharedString::from(ch)))))
        .on_click(cx.listener(move |v, _, _, cx| v.toggle_fold(&fold_key, cx)))
        .on_drag_move(cx.listener(move |v, ev: &DragMoveEvent<CardDrag>, _, cx| {
            if !ev.bounds.contains(&ev.event.position) { return; }
            let next = Some(DropTarget { col: opt, slot: None });
            if v.kanban.drop_target != next { v.kanban.drop_target = next; cx.notify(); }
        }))
        .on_drop(cx.listener(move |v, drag: &CardDrag, _, cx| commit_drop(v, sf_id, drag.rec_id, opt, cx)))
        .into_any_element()
}

fn render_col_footer(v: &TableView, opt: Option<OptId>, cx: &Context<TableView>) -> AnyElement {
    let cid = col_elem_id(opt);
    if v.kanban.adding == Some(opt) && let Some((inp, _)) = &v.kanban.add_input {
        let inp_out = inp.clone();
        return div().flex_none().p(px(space::S2)).rounded(px(CARD_R)).bg(color::card()).border_1().border_color(Theme::primary())
            .child(inp.clone())
            .on_mouse_down_out(cx.listener(move |v, _, window, cx| submit_quick_add(v, opt, inp_out.clone(), false, window, cx)))
            .into_any_element();
    }
    div().flex_none().child(Button::ghost(("tb-kb-add", cid)).sized(ButtonSize::Sm).icon("plus").label(style::label("添加记录")).w_full()
        .on_click(cx.listener(move |v, _, window, cx| begin_quick_add(v, opt, window, cx)))).into_any_element()
}

fn render_column(ctx: &BoardCtx<'_>, opt: Option<OptId>, recs: &[usize], seq_base: usize, cx: &Context<TableView>) -> AnyElement {
    let fold_key = col_fold_key(opt);
    if ctx.view.opts.folded.contains(&fold_key) { return render_collapsed_col(ctx, opt, recs.len(), cx); }
    let cid = col_elem_id(opt);
    let (badge, _, _) = col_badge(ctx.sf, opt);
    let is_target = ctx.v.kanban.drop_target.as_ref().is_some_and(|d| d.col == opt);
    let sf_id = ctx.sf.id;
    let (handle, sb) = {
        let mut m = ctx.v.kanban.col_scrolls.borrow_mut();
        m.entry(opt).or_insert_with(|| (ScrollHandle::new(), Rc::new(crate::design::ScrollBar::rounded(0.)))).clone()
    };
    let header = div().flex_none().h(px(space::S8)).px(px(space::S1)).flex().items_center().justify_between().gap(px(space::S2))
        .child(div().flex_1().min_w_0().flex().items_center().gap(px(space::S2)).overflow_hidden()
            .child(badge)
            .child(div().flex_none().text_size(px(text_xs())).font_features(text::tabular_nums()).text_color(Theme::text_caption()).child(ui_text(format!("{}", recs.len())).optical())))
        .child(div().id(("tb-kb-fold", cid)).flex_none().size(px(space::S8)).rounded(px(concentric(CARD_R, 2.))).flex().items_center().justify_center().cursor_control()
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(IconMorph::new(("tb-kb-im", cid), "chevron-left", 14., Theme::icon()))
            .on_click(cx.listener(move |v, _, _, cx| v.toggle_fold(&fold_key, cx))));
    let mut list = sb.make_room(
        div().id(("tb-kb-list", cid)).flex_1().min_h_0().overflow_y_scroll().track_scroll(&handle)
            .flex().flex_col().gap(px(space::S2)).py(px(space::S1)),
        0.,
    );
    let total = recs.len();
    for (i, &ri) in recs.iter().enumerate() {
        let opacity = motion::stagger_opacity(ctx.elapsed, seq_base + i, ctx.reduced);
        list = list.child(render_card(ctx, opt, (i, total), &ctx.t.records[ri], opacity, cx));
    }
    list = list.child(div().flex_1().min_h(px(space::S6)).w_full()
        .on_drag_move(cx.listener(move |v, ev: &DragMoveEvent<CardDrag>, _, cx| {
            if !ev.bounds.contains(&ev.event.position) { return; }
            let next = Some(DropTarget { col: opt, slot: Some(total) });
            if v.kanban.drop_target != next { v.kanban.drop_target = next; cx.notify(); }
        })));
    list = list.child(sb.render(&handle));
    div().id(("tb-kb-col", cid)).flex_none().w(px(COL_W)).h_full().p(px(COL_PAD))
        .rounded(px(COL_R)).bg(header_bg()).border_1().border_color(color::border())
        .when(is_target, |d| d.shadow(vec![shadow::ring(Theme::primary(), 2.)]))
        .flex().flex_col().gap(px(space::S2))
        .child(header)
        .child(list)
        .child(render_col_footer(ctx.v, opt, cx))
        .on_drag_move(cx.listener(move |v, ev: &DragMoveEvent<CardDrag>, _, cx| {
            if !ev.bounds.contains(&ev.event.position) { return; }
            if v.kanban.drop_target.as_ref().is_none_or(|d| d.col != opt) {
                v.kanban.drop_target = Some(DropTarget { col: opt, slot: Some(total) });
                cx.notify();
            }
        }))
        .on_drop(cx.listener(move |v, drag: &CardDrag, _, cx| commit_drop(v, sf_id, drag.rec_id, opt, cx)))
        .into_any_element()
}

fn add_option_col(v: &TableView, sf: &Field, cx: &Context<TableView>) -> AnyElement {
    let sf_id = sf.id;
    let label_text = style::label(if sf.ty == FieldType::Person { "添加人员" } else { "添加选项" });
    if v.kanban.adding_opt && let Some((inp, _)) = &v.kanban.opt_input {
        let inp_out = inp.clone();
        return div().flex_none().w(px(220.)).p(px(COL_PAD)).rounded(px(COL_R)).bg(header_bg()).border_1().border_color(color::border())
            .child(div().p(px(space::S2)).rounded(px(CARD_R)).bg(color::card()).border_1().border_color(Theme::primary()).child(inp.clone()))
            .on_mouse_down_out(cx.listener(move |v, _, window, cx| submit_add_option(v, sf_id, inp_out.clone(), window, cx)))
            .into_any_element();
    }
    div().flex_none().w(px(200.)).child(Button::ghost("tb-kb-add-opt").sized(ButtonSize::Sm).icon("plus").label(label_text).w_full()
        .on_click(cx.listener(move |v, _, window, cx| begin_add_option(v, sf_id, window, cx)))).into_any_element()
}

pub(super) fn render(v: &TableView, base: &Base, t: &Table, view: &View, window: &mut Window, cx: &Context<TableView>) -> AnyElement {
    let Some(sf) = stack_field(t, view) else { return empty_board(t, view, cx) };
    let cols = query::kanban(base, t, view);
    let dragging = cx.has_active_drag();
    let primary_id = t.primary().map(|f| f.id);
    let card_fields: Vec<&Field> = t.visible_fields(view).into_iter()
        .filter(|f| Some(f.id) != primary_id && f.id != sf.id).collect();
    let reduced = motion::reduced(cx);
    let elapsed = v.kanban.entered.map_or(Duration::from_secs(1), |t| t.elapsed());
    let total_cards: usize = cols.iter().map(|(_, r)| r.len()).sum();
    if motion::stagger_active(elapsed, total_cards.min(8), reduced) { window.request_animation_frame(); }
    let ctx = BoardCtx { v, base, t, view, sf, card_fields, today: field::today(), elapsed, reduced };
    let mut board = div().id("tb-kanban").flex_1().min_h_0().w_full().overflow_x_scroll()
        .p(px(space::S4)).flex().items_start().gap(px(space::S3));
    let mut seq = 0usize;
    for (opt, recs) in cols {
        if opt.is_none() && recs.is_empty() && !dragging { continue; }
        board = board.child(render_column(&ctx, opt, &recs, seq, cx));
        seq += recs.len();
    }
    board.child(add_option_col(v, sf, cx)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{col_fold_key, drop_target_pos, quick_add_cells};
    use fdl_core::table::{Base, Doc, FieldOpts, FieldType, SelectOption, Value, ViewKind, query};

    #[test]
    fn fold_keys_are_distinct_and_stable() {
        assert_eq!(col_fold_key(None), "kb:none");
        assert_eq!(col_fold_key(Some(42)), "kb:42");
        assert_ne!(col_fold_key(None), col_fold_key(Some(0)));
    }

    #[test]
    fn kanban_drop_target_pos_handles_reorder_and_end_append() {
        assert_eq!(drop_target_pos(10, &[], None, Some(0)), None);
        assert_eq!(drop_target_pos(10, &[2, 5, 8], None, Some(0)), Some(2));
        assert_eq!(drop_target_pos(10, &[2, 5, 8], None, Some(1)), Some(5));
        assert_eq!(drop_target_pos(10, &[2, 5, 8], None, Some(3)), Some(9));
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(2), Some(0)), None);
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(2), Some(1)), None);
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(2), Some(2)), Some(8));
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(2), Some(3)), Some(9));
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(8), Some(0)), Some(2));
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(8), Some(1)), Some(5));
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(8), Some(2)), None);
        assert_eq!(drop_target_pos(10, &[2, 5, 8], Some(5), None), Some(9));
        assert_eq!(drop_target_pos(9, &[2, 5, 8], None, None), Some(9));
    }

    #[test]
    fn kanban_quick_add_uncategorized_overrides_default_stack_option() {
        let mut doc = Doc::new(Base::blank_seeded(0, 1));
        let tid = doc.base.tables[0].id;
        let opt_todo = doc.base.new_id();
        let stack_fid = doc.add_field(tid, None, "状态", FieldType::SingleSelect, FieldOpts {
            options: vec![SelectOption { id: opt_todo, name: "待办".into(), color: 0 }],
            default: "待办".into(),
            ..Default::default()
        }).unwrap();
        let kb_vid = doc.add_view(tid, ViewKind::Kanban, "看板").unwrap();
        let default_rid = doc.add_records(tid, None, 1, &[])[0];
        assert_eq!(doc.base.table(tid).unwrap().record(default_rid).unwrap().get(stack_fid), &Value::Select(vec![opt_todo]));
        let extra = quick_add_cells(doc.base.table(tid).unwrap(), stack_fid, "未分类任务", None);
        let rid = doc.add_records(tid, None, 1, &extra)[0];
        let t = doc.base.table(tid).unwrap();
        assert_eq!(t.record(rid).unwrap().get(stack_fid), &Value::Empty);
        let cols = query::kanban(&doc.base, t, t.view(kb_vid).unwrap());
        let uncat = cols.iter().find(|(o, _)| o.is_none()).map(|(_, r)| r.as_slice()).unwrap_or(&[]);
        assert!(uncat.iter().any(|&i| t.records[i].id == rid));
        assert!(!uncat.iter().any(|&i| t.records[i].id == default_rid));
    }
}
