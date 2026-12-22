use super::style::*;
use super::*;
use crate::ui::{ui_text, TipExt};

type ToolEntry = (&'static str, &'static str, &'static str, usize, panels::Kind);

fn tool_spec(kind: ViewKind, t: &Table, o: &ViewOpts) -> Vec<ToolEntry> {
    let hidden = o.hidden.iter().filter(|f| t.field(**f).is_some()).count();
    let cfg: ToolEntry = ("tb-t-view", "settings-gear", "设置", 0, panels::Kind::ViewConfig);
    let fields: ToolEntry = ("tb-t-fields", "view-settings", "字段配置", hidden, panels::Kind::Fields);
    let filter: ToolEntry = ("tb-t-filter", "text-search", "筛选", o.filter.conds.len(), panels::Kind::Filter);
    let group: ToolEntry = ("tb-t-group", "view-list", "分组", o.groups.len(), panels::Kind::Group);
    let sort: ToolEntry = ("tb-t-sort", "sort-down", "排序", o.sorts.len(), panels::Kind::Sort);
    let height: ToolEntry = ("tb-t-height", "list", "行高", 0, panels::Kind::RowHeight);
    let color: ToolEntry = ("tb-t-color", "palette", "填色", o.colors.len(), panels::Kind::Color);
    match kind {
        ViewKind::Grid => vec![fields, filter, group, sort, height, color],
        ViewKind::Kanban => vec![cfg, fields, filter, sort, color],
        ViewKind::Calendar => vec![cfg, filter, color],
        ViewKind::Gantt => vec![cfg, filter, sort, color],
        ViewKind::Form => vec![cfg],
    }
}

fn tool_icons(v: &TableView, t: &Table, view: &View, add: bool, cx: &Context<TableView>) -> Div {
    let tools = tool_spec(view.kind, t, &view.opts);
    let named = |id: &str| add && matches!(id, "tb-t-view" | "tb-t-fields" | "tb-t-filter" | "tb-t-group" | "tb-t-sort" | "tb-t-height" | "tb-t-color");
    let mut row = div().flex_none().flex().items_center().gap(px(crate::design::space::S1));
    for (id, glyph, tip, n, kind) in tools {
        let b = if named(id) {
            let name = crate::settings::label(tip);
            let b = crate::design::Button::ghost(id).icon(glyph).has_popup().selected(n > 0).label(if n > 0 { format!("{name} {n}") } else { name });
            if n > 0 { b.font_features(crate::design::text::tabular_nums()) } else { b }
        } else { tool_btn(id, glyph, n).tip_above(crate::settings::text(tip), None) };
        let was = v.popup_open_from(id);
        row = row.child(b.overlay_child(v.anchor(id))
            .on_click(cx.listener(move |v, _, window, cx| if was { v.close_popup(window, cx) } else if kind == panels::Kind::ViewConfig { v.open_view_config(window, cx) } else { v.hang_popup(id, crate::design::Align::End, |v, pos| panels::open(v, kind, pos, window, cx)) })));
    }
    row
}

fn icon_button(id: &'static str, glyph: &'static str, off: bool) -> crate::design::Button { crate::design::Button::ghost(id).icon(glyph).disabled(off) }

fn view_tabs(v: &TableView, t: &Table, view: &View, cx: &Context<TableView>) -> Stateful<Div> {
    let mut tabs = div().id("tb-views").min_w_0().flex().items_center().overflow_x_scroll();
    let r = crate::design::concentric(crate::design::geo().menu_r, crate::design::space::S1);
    for vw in &t.views {
        let (vid, active) = (vw.id, vw.id == view.id);
        if matches!(v.rename, Some(Rename::View(id)) if id == vid) {
            tabs = tabs.child(div().flex_none().px(px(2.)).child(view_rename_box(v, cx)));
            continue;
        }
        let key = format!("tb-view-{vid}");
        let group: SharedString = format!("tb-vtab-{vid}").into();
        let was = v.popup_open_from(&key);
        let pill = div().flex_none().h(px(crate::design::geo().tool_h)).px(px(crate::design::space::S2)).rounded(px(r))
            .flex().items_center().gap(px(crate::design::space::S1))
            .when(active, |d| d.bg(crate::design::color::muted()).shadow(crate::design::shadow::xs()))
            .when(!active, |d| d.group_hover(group.clone(), |s| s.bg(Theme::fill_hover())))
            .child(icon(view_glyph(vw.kind), 14., if active { Theme::text() } else { Theme::icon() }))
            .child(div().max_w(px(140.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_color(if active { Theme::text() } else { Theme::text_caption() })
                .when(!active, |d| d.group_hover(group.clone(), |s| s.text_color(Theme::text())))
                .child(ui_text(vw.name.clone()).optical()));
        tabs = tabs.child(div().id(("tb-view", vid)).group(group).relative().flex_none()
            .h(px(crate::design::space::S8)).px(px(2.)).flex().items_center().cursor_control()
            .child(v.anchor(key.clone()))
            .child(pill)
            .on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| {
                if ev.click_count() >= 2 { v.begin_rename(Rename::View(vid), window, cx); return; }
                if !active { v.switch_view(vid, window, cx); return; }
                if was { v.close_popup(window, cx); }
                else { v.hang_popup(&key, crate::design::Align::Start, |v, pos| v.open_popup(pos, Popup::ViewMenu(vid), cx)); window.focus(&v.focus, cx); }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |v, ev: &MouseDownEvent, window, cx| {
                v.commit_edit(true, window, cx);
                v.open_popup(ev.position, Popup::ViewMenu(vid), cx);
            })));
    }
    tabs
}

fn tabs_fit_inline(views: &[View], bar_w: f32, form: bool) -> bool {
    if views.len() <= 1 { return true; }
    let est_w: f32 = views.iter().map(|vw| {
        let text_w: f32 = vw.name.chars().map(|c| if c.is_ascii() { 7.5 } else { 13.5 }).sum::<f32>().min(140.);
        text_w + 40.
    }).sum();
    let right_est = 360.;
    let add_est = if form { 56. } else { 184. };
    let avail_w = if bar_w > 0. { (bar_w - right_est - add_est).max(160.) } else { 520. };
    est_w <= avail_w
}

fn view_picker(v: &TableView, t: &Table, view: &View, cx: &Context<TableView>) -> AnyElement {
    let vid = view.id;
    let views: Vec<(ViewId, String, ViewKind)> = t.views.iter().map(|vw| (vw.id, vw.name.clone(), vw.kind)).collect();
    let (mk, at) = TableView::mark();
    crate::design::Button::ghost("tb-view-pick").has_popup().selected(true)
        .icon(view_glyph(view.kind)).label(view.name.clone()).icon_end("chevron-down")
        .overlay_child(mk).overlay_child(v.anchor("tb-view-pick"))
        .on_click(cx.listener(move |v, _, window, cx| {
            let items: Vec<DropItem> = views.iter().map(|(id, n, k)| DropItem::new(n.clone()).glyph(view_glyph(*k)).on(*id == vid)).collect();
            let ids: Vec<ViewId> = views.iter().map(|(id, ..)| *id).collect();
            v.open_dropdown(at.get(), 220., items, move |v, k, window, cx| {
                if let Some(&next) = ids.get(k) { v.switch_view(next, window, cx); }
            }, cx);
            window.focus(&v.focus, cx);
        }))
        .on_mouse_down(MouseButton::Right, cx.listener(move |v, ev: &MouseDownEvent, window, cx| {
            v.commit_edit(true, window, cx);
            v.open_popup(ev.position, Popup::ViewMenu(vid), cx);
        }))
        .into_any_element()
}

pub(crate) fn bar(v: &TableView, t: &Table, view: &View, cx: &Context<TableView>) -> AnyElement {
    let (can_undo, can_redo) = { let d = &v.state.read(cx).doc; (d.can_undo(), d.can_redo()) };
    let divider = || div().flex_none().w(px(1.)).h(px(16.)).mx(px(crate::design::space::S1)).bg(line());
    let (more_open, add_open) = (v.popup_open_from("tb-more"), v.popup_open_from("tb-view-add"));
    let named_tools = t.views.len() <= 1;
    let bar_w = f32::from(v.body.get().size.width);
    let view_ctrl: AnyElement = if matches!(v.rename, Some(Rename::View(_))) || tabs_fit_inline(&t.views, bar_w, view.kind == ViewKind::Form) {
        view_tabs(v, t, view, cx).into_any_element()
    } else {
        view_picker(v, t, view, cx)
    };
    let left = div().flex_1().min_w_0().flex().items_center().gap(px(crate::design::space::S1))
        .child(view_ctrl)
        .child(crate::design::Button::ghost("tb-view-add").icon("plus").has_popup().overlay_child(v.anchor("tb-view-add"))
            .tip_above(crate::settings::text("新建视图"), None)
            .on_click(cx.listener(move |v, _, window, cx| if add_open { v.close_popup(window, cx) } else { v.hang_popup("tb-view-add", crate::design::Align::Start, |v, pos| v.open_popup(pos, Popup::ViewAdd, cx)); window.focus(&v.focus, cx); })))
        .when(view.kind != ViewKind::Form, |d| d
            .child(divider())
            .child(crate::design::Button::ghost("tb-add").icon("plus").label(crate::settings::label("添加记录")).on_click(cx.listener(|v, _, window, cx| v.add_record(None, window, cx)))));
    let right = div().flex_none().flex().items_center().gap(px(crate::design::space::S1))
        .child(icon_button("tb-undo", "undo", !can_undo).on_click(cx.listener(|v, _, _, cx| v.undo(cx))))
        .child(icon_button("tb-redo", "redo", !can_redo).on_click(cx.listener(|v, _, _, cx| v.redo(cx))))
        .child(divider())
        .child(tool_icons(v, t, view, named_tools, cx))
        .child(divider())
        .when(view.kind == ViewKind::Grid, |d| d.child(icon_button("tb-find", "search", false).on_click(cx.listener(|v, _, window, cx| v.open_find(window, cx)))))
        .child(icon_button("tb-more", "ellipsis", false).has_popup().overlay_child(v.anchor("tb-more")).on_click(cx.listener(move |v, _, window, cx| if more_open { v.close_popup(window, cx) } else { v.hang_popup("tb-more", crate::design::Align::End, |v, pos| v.open_popup(pos, Popup::More, cx)); window.focus(&v.focus, cx); })))
        .when(!v.standalone, |d| d.child(icon_button("tb-collapse", "x", false).tip_above(crate::settings::text("退出全屏"), None).on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::Close)))));
    div().id("tb-bar").flex_none().h(px(BAR_H)).flex().items_center().justify_between().gap(px(crate::design::space::S2)).px(px(crate::design::space::S3)).border_b_1().border_color(line())
        .child(left).child(right)
        .into_any_element()
}

pub(crate) fn inline_header(v: &TableView, t: &Table, view: &View, cx: &Context<TableView>) -> AnyElement {
    let o = &view.opts;
    let tid = t.id;
    let (name, own, linked) = {
        let st = v.state.read(cx);
        let p = &st.path;
        let is_assets = st.folder.is_none() && p.components().any(|c| c.as_os_str() == ".assets");
        let linked = !is_assets && (v.linked_doc_id.is_some() || st.folder.is_some() || !p.as_os_str().is_empty());
        let title = if is_assets {
            t.name.clone()
        } else if let Some(lt) = v.linked_title.as_deref().filter(|s| !s.is_empty()) {
            lt.to_string()
        } else {
            p.file_stem().or_else(|| p.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| t.name.clone())
        };
        (title, is_assets, linked)
    };
    let can_link = linked && v.linked_doc_id.is_some();
    let renaming = matches!(v.rename, Some(Rename::Table(id)) if id == tid);
    let view_ids: Vec<(ViewId, String, ViewKind)> = t.views.iter().map(|vw| (vw.id, vw.name.clone(), vw.kind)).collect();
    let missing_kinds: Vec<ViewKind> = ViewKind::ALL.iter().copied().filter(|k| !t.views.iter().any(|vw| vw.kind == *k)).collect();
    let cur_vid = view.id;
    let (in_mk, in_at) = TableView::mark();
    let view_pill = crate::design::Button::ghost("tb-in-view").sized(crate::design::ButtonSize::Xs).has_popup()
        .icon(view_glyph(view.kind)).label(view.name.clone()).icon_end("chevron-down")
        .overlay_child(in_mk).overlay_child(v.anchor("tb-in-view"))
        .on_click(cx.listener(move |v, _, window, cx| {
            let mut items: Vec<DropItem> = view_ids.iter().map(|(id, n, k)| DropItem::new(n.clone()).glyph(view_glyph(*k)).on(*id == cur_vid)).collect();
            let existing_count = items.len();
            for &k in &missing_kinds {
                items.push(DropItem::new(format!("+ {}", label(k.short()))).glyph(view_glyph(k)));
            }
            let quick_end = items.len();
            items.push(DropItem::new(label("新建视图")).glyph("plus"));
            let ids: Vec<ViewId> = view_ids.iter().map(|(id, ..)| *id).collect();
            let extra = missing_kinds.clone();
            v.open_dropdown(in_at.get(), 210., items, move |v, k, window, cx| {
                if k < existing_count { if let Some(&vid) = ids.get(k) { v.switch_view(vid, window, cx); } }
                else if k < quick_end { if let Some(&kind) = extra.get(k - existing_count) { v.add_view(kind, window, cx); } }
                else { v.hang_popup("tb-in-view", crate::design::Align::Start, |v, pos| v.open_popup(pos, Popup::ViewAdd, cx)); window.focus(&v.focus, cx); }
            }, cx);
            window.focus(&v.focus, cx);
        }));
    let left = div().flex_none().flex().items_center().gap(px(6.)).px(px(4.)).group("tb-in-name")
        .child(img("illus/kinds/datatable.svg").flex_none().size(px(16.)))
        .child(if renaming { rename_box(v, cx).into_any_element() } else {
            div().id("tb-in-name").max_w(px(260.)).h(px(28.)).flex().items_center().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(ui_text(name))
                .when(own, |d| d.cursor_text().on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| if ev.click_count() >= 2 { v.begin_rename(Rename::Table(tid), window, cx); })))
                .when(linked, |d| d.cursor_control().hover(|s| s.text_color(crate::theme::Theme::primary_500())).on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::OpenSource))))
                .into_any_element() })
        .when(own && !renaming, |d| d.child(div().id("tb-in-rename").flex_none().size(px(24.)).rounded(px(4.)).flex().items_center().justify_center().cursor_control()
            .invisible().group_hover("tb-in-name", |s| s.visible()).hover(|s| s.bg(Theme::fill_hover()))
            .child(icon("pen-line", 14., Theme::text_caption())).tip_above(crate::settings::text("重命名"), None)
            .on_click(cx.listener(move |v, _, window, cx| v.begin_rename(Rename::Table(tid), window, cx)))))
        .child(view_pill);
    let open = v.popup.is_some();
    let right = div().flex_none().flex().items_center().gap(px(crate::design::space::S1)).when(!open, |d| d.invisible().group_hover("tb-block", |s| s.visible()))
        .child(tool_icons(v, t, view, false, cx))
        .child(div().flex_none().w(px(1.)).h(px(16.)).mx(px(crate::design::space::S1)).bg(line()))
        .when(can_link, |d| d.child(icon_button("tb-in-to-link", "link", false).tip_above(pick("Turn into Link", "转为链接"), None).on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::TurnIntoLink)))))
        .when(linked, |d| d.child(icon_button("tb-in-open-source", "expand", false).tip_above(pick("Open Full Page", "在新标签页打开"), None).on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::OpenSource)))))
        .child(icon_button("tb-in-full", "maximize", false).tip_above(crate::settings::text("全屏"), None).on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::Expand))));
    let hint = (!open && (!o.filter.conds.is_empty() || !o.sorts.is_empty() || !o.groups.is_empty())).then(|| div().flex_none().group_hover("tb-block", |s| s.invisible())
        .size(px(6.)).rounded_full().bg(crate::design::color::foreground()));
    div().id("tb-inline-head").flex_none().h(px(INLINE_HEAD_H)).flex().items_center().justify_between()
        .child(left).child(div().relative().flex_none().flex().items_center().child(right).children(hint.map(|h| div().absolute().right(px(4.)).top(px(11.)).child(h))))
        .into_any_element()
}

pub(crate) fn rename_box(v: &TableView, cx: &Context<TableView>) -> Div {
    rename_frame(div().flex_none().w(px(160.)).h(px(28.)).px(px(8.)), cx).child(div().flex_1().child(v.aux.clone()))
}

fn view_rename_box(v: &TableView, cx: &Context<TableView>) -> Div {
    rename_frame(div().flex_none().w(px(120.)).h(px(crate::design::geo().tool_h)).px(px(crate::design::space::S2)), cx).child(div().flex_1().min_w_0().child(v.aux.clone()))
}

fn rename_frame(d: Div, cx: &Context<TableView>) -> Div {
    let ring = |a: f32, spread: f32, blur: f32| { let mut c = Theme::primary(); c.a = a; BoxShadow { color: c, offset: point(px(0.), px(0.)), blur_radius: px(blur), spread_radius: px(spread), inset: false } };
    d.flex().items_center().rounded(px(crate::design::geo().tool_r)).bg(Theme::bg_body()).shadow(vec![ring(0.9, 1., 0.5), ring(0.15, 3., 1.)])
        .on_mouse_down_out(cx.listener(|v, _, _, cx| v.finish_rename(true, cx)))
}

pub(crate) fn find_bar(v: &TableView, cx: &Context<TableView>) -> Option<AnyElement> {
    let f = v.find.as_ref()?;
    let n = f.hits.len();
    let empty = v.find_input.read(cx).text.is_empty();
    let step = |id: &'static str, glyph: &'static str, by: i32| mini_btn(id, glyph).on_click(cx.listener(move |v, _, _, cx| v.find_step(by, cx)));
    Some(div().absolute().top(px(8.)).right(px(16.)).child(crate::design::Popover::new("tb-findbar").occlude().h(px(40.)).w(px(320.)).px(px(10.)).flex().items_center().gap(px(6.))
        .child(icon("search", 14., Theme::text_placeholder()))
        .child(div().flex_1().min_w_0().child(v.find_input.clone()))
        .child(div().flex_none().text_size(px(12.)).font_features(crate::design::text::tabular_nums()).text_color(Theme::text_caption()).child(if empty { String::new() } else if n == 0 { label("无结果") } else { format!("{}/{n}", f.at + 1) }))
        .child(step("tb-find-prev", "chevron-left", -1)).child(step("tb-find-next", "chevron-right", 1))
        .child(mini_btn("tb-find-close", "x").on_click(cx.listener(|v, _, window, cx| v.close_find(window, cx))))).into_any_element())
}

pub(crate) fn selection_bar(v: &TableView, _t: &Table, cx: &Context<TableView>) -> Option<AnyElement> {
    let n = v.rows_sel.len();
    if n == 0 { return None; }
    let sep = || div().w(px(1.)).h(px(16.)).bg(Theme::line_divider());
    let btn = |id: &'static str, glyph: &'static str, text: &str, danger: bool| ghost_btn(id, glyph, label(text)).variant(if danger { crate::design::ButtonVariant::Destructive } else { crate::design::ButtonVariant::Ghost });
    Some(div().absolute().bottom(px(16.)).left_0().right_0().flex().justify_center().child(crate::design::Popover::new("tb-selbar").occlude().h(px(44.)).px(px(12.)).flex().items_center().gap(px(8.))
        .child(div().font_features(crate::design::text::tabular_nums()).text_color(Theme::text()).child(crate::localized_count!(n, "已选 {n} 条记录", "{n} record selected", "{n} records selected")))
        .child(sep())
        .child(btn("tb-sel-dup", "copy", "创建副本", false).on_click(cx.listener(|v, _, _, cx| { record::flush_body(v, cx); let (tid, ids) = (v.table, v.rows_sel.iter().copied().collect::<Vec<_>>()); v.edit(cx, |d| d.duplicate_records(tid, &ids)); })))
        .child(btn("tb-sel-del", "bin", "删除", true).on_click(cx.listener(|v, _, window, cx| delete_rows(v, window, cx))))
        .child(btn("tb-sel-none", "x", "取消选择", false).on_click(cx.listener(|v, _, _, cx| { v.rows_sel.clear(); cx.notify(); })))).into_any_element())
}

pub(crate) fn delete_rows(v: &mut TableView, window: &mut Window, cx: &mut Context<TableView>) {
    let ids = target_rows(v, None, cx);
    notes::remove_records(v, ids, window, cx);
}

fn target_rows(v: &TableView, rec: Option<RecId>, cx: &App) -> Vec<RecId> {
    if v.view_kind(cx) != ViewKind::Grid { return rec.into_iter().collect(); }
    if !v.rows_sel.is_empty() && rec.is_none_or(|r| v.rows_sel.contains(&r)) { return v.rows_sel.iter().copied().collect(); }
    let st = v.state.read(cx);
    let from_range = st.doc.base.table(v.table).and_then(|t| t.view(v.view).map(|view| (t, v.cols(t, view)))).map(|(t, cols)| v.sel_cells(t, &cols).iter().filter_map(|row| row.first().map(|c| c.0)).collect::<Vec<_>>()).unwrap_or_default();
    match rec {
        Some(r) if !from_range.contains(&r) => vec![r],
        _ if from_range.is_empty() => rec.into_iter().collect(),
        _ => from_range,
    }
}

pub(crate) fn add_field(v: &mut TableView, at: Option<usize>, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<TableView>) {
    v.commit_edit(true, window, cx);
    let form = fields::FieldForm::add(v, at, window, cx);
    v.open_popup(pos, Popup::FieldForm(form), cx);
}

pub(crate) fn edit_field(v: &mut TableView, fid: FieldId, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<TableView>) {
    v.commit_edit(true, window, cx);
    let Some(form) = fields::FieldForm::edit(v, fid, window, cx) else { return };
    v.open_popup(pos, Popup::FieldForm(form), cx);
}

fn shell(id: &'static str, w: f32, room: f32, cx: &Context<TableView>) -> crate::design::Popover {
    crate::design::Popover::new(id).occlude().w(px(w)).py(px(4.)).fit(room).on_mouse_down_out(cx.listener(|v, _, window, cx| if v.dropdown.is_none() { v.close_popup(window, cx) }))
}

pub(crate) fn popup(v: &TableView, base: &Base, t: &Table, view: &View, _window: &mut Window, cx: &Context<TableView>) -> Option<AnyElement> {
    let (pos, p) = v.popup.as_ref()?;
    let el = match p {
        Popup::FieldMenu(f) => field_menu(v, t, view, *f, *pos, cx),
        Popup::FieldForm(form) => fields::render(v, base, t, form, cx),
        Popup::CellMenu(r) => cell_menu(v, t, view, *r, cx),
        Popup::Select { rec, field, editing } => editors::select_popup(v, t, *rec, *field, *editing, cx),
        Popup::Date { rec, field, year, month } => editors::date_popup(v, t, *rec, *field, *year, *month, cx),
        Popup::Links { rec, field } => editors::links_popup(v, base, t, *rec, *field, cx),
        Popup::Files { rec, field } => editors::files_popup(v, t, *rec, *field, cx),
        Popup::NotePick { rec, field, new } => notes::pick_popup(v, *rec, *field, *new, cx),
        Popup::Panel(panel) => panels::render(v, base, t, view, panel, cx),
        Popup::ViewMenu(vid) => view_menu(v, t, *vid, cx),
        Popup::ViewAdd => view_add_menu(v, cx),
        Popup::More => more_menu(v, cx),
        Popup::Fill => fill_menu(v, cx),
    };
    Some(deferred(anchored().anchor(v.popup_corner.unwrap_or(Anchor::TopLeft)).position(*pos).snap_to_window_with_margin(crate::design::menu::margin()).child(el)).with_priority(5).into_any_element())
}

pub(crate) fn dropdown(v: &TableView, cx: &Context<TableView>) -> Option<AnyElement> {
    let d = v.dropdown.as_ref()?;
    let mut list = crate::design::Popover::new("tb-dropdown").occlude().w(px(d.width)).fit(crate::design::room(d.pos, d.corner).min(320.)).py(px(4.))
        .on_mouse_down_out(cx.listener(|v, _, _, cx| { v.dropdown = None; cx.notify(); }));
    for (i, it) in d.items.iter().enumerate() {
        let pick = d.pick.clone();
        list = list.child(list_row(("tb-drop", i))
            .when_some(it.glyph, |d, g| d.child(icon(g, 15., Theme::icon())))
            .child(match it.tag { Some(slot) => div().flex_1().min_w_0().flex().child(tag(&it.label, slot)), None => div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().when(it.on, |d| d.text_color(crate::design::color::foreground())).child(it.label.clone()) })
            .when(it.on, |d| d.child(icon("check", 14., crate::design::color::foreground())))
            .on_click(cx.listener(move |v, _, window, cx| { v.dropdown = None; pick(v, i, window, cx); cx.notify(); })));
    }
    Some(deferred(anchored().anchor(d.corner).position(d.pos).snap_to_window_with_margin(crate::design::menu::margin()).child(list)).with_priority(6).into_any_element())
}

fn field_menu(v: &TableView, t: &Table, view: &View, fid: FieldId, pos: Point<Pixels>, cx: &Context<TableView>) -> AnyElement {
    let Some(at) = t.fields.iter().position(|f| f.id == fid) else { return div().into_any_element() };
    let cols = v.cols(t, view);
    let col = cols.index(fid).unwrap_or(0);
    let primary = at == 0;
    let title = t.fields.first().map(|f| f.id);
    let picked: Vec<FieldId> = if v.col_sel.len() > 1 && v.col_sel.contains(&fid) { v.col_sel.clone() } else { vec![fid] }.into_iter().filter(|f| Some(*f) != title).collect();
    let folder = v.state.read(cx).folder.is_some();
    let frozen_here = cols.frozen == col + 1;
    let wrap_cols: Vec<FieldId> = if v.col_sel.len() > 1 && v.col_sel.contains(&fid) { v.col_sel.clone() } else { vec![fid] };
    let wraps = !view.opts.nowrap.contains(&fid);
    let tid = t.id;
    let close = |v: &mut TableView, window: &mut Window, cx: &mut Context<TableView>| v.close_popup(window, cx);
    let insert = move |v: &mut TableView, after: bool, window: &mut Window, cx: &mut Context<TableView>| {
        v.popup = None;
        let form = fields::FieldForm::add(v, Some(at + after as usize), window, cx).beside(fid, after);
        v.swap_popup(pos, Popup::FieldForm(form), cx);
    };
    let sort = move |v: &mut TableView, desc: bool, window: &mut Window, cx: &mut Context<TableView>| { v.edit_view(cx, |view| view.opts.sorts = vec![SortBy { field: fid, desc }]); close(v, window, cx); };
    shell("tb-field-menu", crate::design::menu_w::SM, v.popup_room(), cx)
        .child(menu_item("tb-fm-edit", "pen-line", label("修改字段/列"), false).on_click(cx.listener(move |v, _, window, cx| { v.commit_edit(true, window, cx); let Some(form) = fields::FieldForm::edit(v, fid, window, cx) else { return }; v.swap_popup(pos, Popup::FieldForm(form), cx); })))
        .child(menu_item("tb-fm-dup", "copy", label("复制字段/列"), false).on_click(cx.listener(move |v, _, window, cx| { v.edit(cx, |d| d.duplicate_field(tid, fid)); close(v, window, cx); })))
        .child(menu_rule())
        .when(!primary, |d| d.child(menu_item("tb-fm-left", "indent-decrease", label("向左插入字段/列"), false).on_click(cx.listener(move |v, _, window, cx| insert(v, false, window, cx)))))
        .child(menu_item("tb-fm-right", "indent-increase", label("向右插入字段/列"), false).on_click(cx.listener(move |v, _, window, cx| insert(v, true, window, cx))))
        .child(menu_item("tb-fm-freeze", "pin", label(if frozen_here { "取消冻结" } else { "冻结至此字段/列" }), false).on_click(cx.listener(move |v, _, window, cx| {
            v.edit_view(cx, |view| view.opts.frozen = if frozen_here { 0 } else { col + 1 });
            v.scroll.x = 0.;
            close(v, window, cx);
        })))
        .child(crate::design::MenuItem::new("tb-fm-wrap").editor_icon("wrap-text").label(label("自动换行")).switch(wraps).on_click(cx.listener(move |v, _, _, cx| {
            let ids = wrap_cols.clone();
            v.edit_view(cx, |view| for f in ids { if wraps { view.opts.nowrap.insert(f); } else { view.opts.nowrap.remove(&f); } });
            cx.notify();
        })))
        .child(menu_rule())
        .child(menu_item("tb-fm-asc", "sort-down", label("按 A 到 Z 排序"), false).on_click(cx.listener(move |v, _, window, cx| sort(v, false, window, cx))))
        .child(menu_item("tb-fm-desc", "sort-down", label("按 Z 到 A 排序"), false).on_click(cx.listener(move |v, _, window, cx| sort(v, true, window, cx))))
        .child(menu_item("tb-fm-filter", "text-search", label("按此字段筛选"), false).on_click(cx.listener(move |v, _, window, cx| {
            v.edit_view(cx, |view| view.opts.filter.conds.push(Cond { field: fid, op: FilterOp::Contains, value: String::new(), date: DateRef::Exact }));
            v.popup = None;
            panels::open(v, panels::Kind::Filter, pos, window, cx);
        })))
        .child(menu_item("tb-fm-group", "view-list", label("按此字段分组"), false).on_click(cx.listener(move |v, _, window, cx| { v.edit_view(cx, |view| view.opts.groups = vec![SortBy { field: fid, desc: false }]); close(v, window, cx); })))
        .child(menu_rule())
        .when(picked.is_empty(), |d| d.child(menu_item("tb-fm-del", "bin", label("删除字段/列"), true).disabled(true).description(label("主字段作为记录标题保留"))))
        .when(!picked.is_empty(), |d| { let (n, hide, del) = (picked.len(), picked.clone(), picked.clone()); d
            .child(menu_item("tb-fm-hide", "eye", if n > 1 { crate::localized_format!("隐藏 {n} 个字段", "Hide {n} fields") } else { label("隐藏字段/列") }, false)
                .on_click(cx.listener(move |v, _, window, cx| { let ids = hide.clone(); v.edit_view(cx, |view| view.opts.hidden.extend(ids)); v.col_sel.clear(); close(v, window, cx); })))
            .child(menu_item("tb-fm-del", "bin", match (folder, n > 1) {
                    (true, true) => crate::localized_format!("从所有文档删除这 {n} 个属性", "Delete these {n} properties from all documents"),
                    (true, false) => crate::settings::tr("从所有文档删除这个属性", "Delete this property from all documents").into(),
                    (false, true) => crate::localized_format!("删除 {n} 个字段", "Delete {n} fields"),
                    (false, false) => label("删除字段/列"),
                }, true)
                .on_click(cx.listener(move |v, _, window, cx| {
                    close(v, window, cx);
                    if !folder { return notes::remove_fields(v, del.clone(), window, cx) }
                    let (tid, ids) = (v.table, del.clone());
                    v.edit_pages(crate::settings::tr("从所有文档删除属性", "Delete from all documents"), true, cx, move |d| { d.remove_fields(tid, &ids); });
                }))) })
        .into_any_element()
}

fn cell_menu(v: &TableView, t: &Table, view: &View, rec: RecId, cx: &Context<TableView>) -> AnyElement {
    let tid = t.id;
    let is_grid = view.kind == ViewKind::Grid;
    let n = target_rows(v, Some(rec), cx).len();
    let manual = is_grid && view.opts.sorts.is_empty() && view.opts.groups.is_empty();
    let insert = move |v: &mut TableView, below: bool, window: &mut Window, cx: &mut Context<TableView>| {
        let with = v.defaults_for(None, cx);
        let first = { let st = v.state.read(cx); st.doc.base.table(tid).and_then(|t| t.view(v.view).and_then(|view| t.visible_fields(view).first().map(|f| f.id))) };
        let rows = target_rows(v, Some(rec), cx);
        let ids = v.edit(cx, |d| {
            let at = d.base.table(tid).and_then(|t| { let at = rows.iter().filter_map(|r| t.index_of(*r)); if below { at.max() } else { at.min() } }).map(|i| i + below as usize);
            d.add_records(tid, at, 1, &with)
        });
        if let (Some(id), Some(f)) = (ids.first(), first) { v.sel = Some(Sel { anchor: (*id, f), head: (*id, f) }); }
        v.close_popup(window, cx);
    };
    shell("tb-cell-menu", crate::design::menu_w::SM, v.popup_room(), cx)
        .when(manual, |d| d
            .child(menu_item("tb-cm-up", "plus", label("向上插入 1 行"), false).on_click(cx.listener(move |v, _, window, cx| insert(v, false, window, cx))))
            .child(menu_item("tb-cm-down", "plus", label("向下插入 1 行"), false).on_click(cx.listener(move |v, _, window, cx| insert(v, true, window, cx))))
            .child(menu_rule()))
        .child(menu_item("tb-cm-open", "expand", label("查看详情"), false).on_click(cx.listener(move |v, _, window, cx| { v.popup = None; v.open_record(rec, window, cx); })))
        .when_some(v.sel.map(|s| s.head).filter(|c| is_grid && c.0 == rec && t.field(c.1).is_some_and(|f| f.ty == FieldType::Note) && notes::allowed(v, cx)), |d, cell| {
            let at = v.popup.as_ref().map(|p| p.0).unwrap_or_default();
            d.child(menu_item("tb-cm-note", "link", label("指向已有笔记"), false).on_click(cx.listener(move |v, _, window, cx| notes::open_pick(v, cell, at, false, window, cx))))
        })
        .when(is_grid, |d| d
            .child(menu_item("tb-cm-copy", "copy", label("复制"), false).on_click(cx.listener(|v, _, window, cx| { keys::copy(v, false, cx); v.close_popup(window, cx); })))
            .child(menu_item("tb-cm-paste", "file-text", label("粘贴"), false).on_click(cx.listener(|v, _, window, cx| { keys::paste(v, cx); v.close_popup(window, cx); }))))
        .child(menu_item("tb-cm-dup", "copy", label("创建副本"), false).on_click(cx.listener(move |v, _, window, cx| { record::flush_body(v, cx); let ids = target_rows(v, Some(rec), cx); v.edit(cx, |d| d.duplicate_records(tid, &ids)); v.close_popup(window, cx); })))
        .child(menu_rule())
        .child(menu_item("tb-cm-del", "bin", if n > 1 { crate::localized_format!("删除 {n} 条记录", "Delete {n} records") } else { label("删除记录") }, true).on_click(cx.listener(move |v, _, window, cx| {
            let ids = target_rows(v, Some(rec), cx);
            v.close_popup(window, cx);
            notes::remove_records(v, ids, window, cx);
        })))
        .into_any_element()
}

fn fill_menu(v: &TableView, cx: &Context<TableView>) -> AnyElement {
    use fdl_core::table::fill::Fill;
    let now = v.filled.as_ref().map(|f| f.mode);
    let item = |id: &'static str, glyph: &'static str, name: &str, mode: Fill| menu_item(id, glyph, label(name), false).checked(now == Some(mode))
        .on_click(cx.listener(move |v, _, window, cx| { v.close_popup(window, cx); refill(v, mode, cx); }));
    shell("tb-fill-menu", crate::design::menu_w::SM, v.popup_room(), cx)
        .child(item("tb-fill-copy", "copy", "复制单元格", Fill::Copy))
        .child(item("tb-fill-series", "list-ordered", "填充序列", Fill::Series))
        .into_any_element()
}

fn refill(v: &mut TableView, mode: fdl_core::table::fill::Fill, cx: &mut Context<TableView>) {
    let Some(f) = v.filled.take() else { return };
    if f.mode == mode || v.state.read(cx).doc.rev != f.rev { v.filled = Some(f); return }
    let tid = v.table;
    let did = v.edit(cx, |d| { if f.did { d.undo(); } d.fill_series(tid, &f.src, &f.dst, &f.fields, f.up, mode) });
    grid::filled(v, f.src, f.dst, f.fields, f.up, mode, did, cx);
}

fn view_menu(v: &TableView, t: &Table, vid: ViewId, cx: &Context<TableView>) -> AnyElement {
    let can_del = t.views.len() > 1;
    shell("tb-view-menu", crate::design::menu_w::SM, v.popup_room(), cx)
        .child(menu_item("tb-vm-rename", "pen-line", label("重命名"), false).on_click(cx.listener(move |v, _, window, cx| { v.dropdown = None; v.begin_rename(Rename::View(vid), window, cx); })))
        .child(menu_item("tb-vm-dup", "copy", label("复制视图"), false).on_click(cx.listener(move |v, _, window, cx| { v.close_popup(window, cx); v.duplicate_view(vid, window, cx); })))
        .when(can_del, |d| d
            .child(menu_rule())
            .child(menu_item("tb-vm-del", "bin", label("删除视图"), true).on_click(cx.listener(move |v, _, window, cx| { v.close_popup(window, cx); v.remove_view(vid, window, cx); }))))
        .into_any_element()
}

fn view_add_menu(v: &TableView, cx: &Context<TableView>) -> AnyElement {
    let mut m = shell("tb-view-add-menu", crate::design::menu_w::SM, v.popup_room(), cx)
        .child(menu_title(label("新建视图")));
    for (i, kind) in ViewKind::ALL.iter().copied().enumerate() {
        m = m.child(menu_item(("tb-va", i), view_glyph(kind), label(kind.label()), false)
            .on_click(cx.listener(move |v, _, window, cx| { v.close_popup(window, cx); v.add_view(kind, window, cx); })));
    }
    m.into_any_element()
}

fn more_menu(v: &TableView, cx: &Context<TableView>) -> AnyElement {
    shell("tb-more-menu", crate::design::menu_w::SM, v.popup_room(), cx)
        .child(menu_item("tb-mm-export", "export", label("导出为 CSV"), false).on_click(cx.listener(|v, _, window, cx| { v.close_popup(window, cx); keys::export_csv(v, window, cx); })))
        .child(menu_item("tb-mm-md", "copy", label("复制为 Markdown 表格"), false).on_click(cx.listener(|v, _, window, cx| { keys::copy(v, true, cx); v.close_popup(window, cx); })))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{tabs_fit_inline, tool_spec};
    use crate::table::{Base, View, ViewKind, ViewOpts, panels};

    #[test]
    fn tool_icons_match_view_kind_contract() {
        let b = Base::blank_seeded(0, 1);
        let t = &b.tables[0];
        let o = ViewOpts::default();
        let kinds = |k| tool_spec(k, t, &o).into_iter().map(|e| e.4).collect::<Vec<_>>();
        use panels::Kind::*;
        assert_eq!(kinds(ViewKind::Grid), [Fields, Filter, Group, Sort, RowHeight, Color]);
        assert_eq!(kinds(ViewKind::Kanban), [ViewConfig, Fields, Filter, Sort, Color]);
        assert_eq!(kinds(ViewKind::Calendar), [ViewConfig, Filter, Color]);
        assert_eq!(kinds(ViewKind::Gantt), [ViewConfig, Filter, Sort, Color]);
        assert_eq!(kinds(ViewKind::Form), [ViewConfig]);
    }

    #[test]
    fn view_tabs_fit_five_views_at_desktop_and_collapse_when_narrow() {
        let mk = |id, name: &str, kind| View { id, name: name.into(), kind, opts: ViewOpts::default() };
        let five = vec![
            mk(1, "Grid", ViewKind::Grid),
            mk(2, "Kanban", ViewKind::Kanban),
            mk(3, "Calendar", ViewKind::Calendar),
            mk(4, "Gantt", ViewKind::Gantt),
            mk(5, "Form", ViewKind::Form),
        ];
        assert!(tabs_fit_inline(&five, 1020., false));
        assert!(!tabs_fit_inline(&five, 720., false));
        assert!(tabs_fit_inline(&five[..1], 500., false));
    }

    #[test]
    fn inline_view_switcher_offers_missing_view_kinds() {
        let b = Base::blank_seeded(0, 7);
        let t = &b.tables[0];
        let missing: Vec<ViewKind> = ViewKind::ALL.iter().copied().filter(|k| !t.views.iter().any(|vw| vw.kind == *k)).collect();
        assert_eq!(missing, [ViewKind::Kanban, ViewKind::Calendar, ViewKind::Gantt, ViewKind::Form]);
    }
}
