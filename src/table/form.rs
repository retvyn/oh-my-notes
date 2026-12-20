use super::style::*;
use super::*;
use crate::design::{Button, ButtonSize, IconMorph, color, concentric, geo, shadow, space, text::tabular_nums};
use crate::ui::ui_text;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use web_time::Instant;

const CARD_MAX_W: f32 = 600.;
const ERR_SLOT_H: f32 = space::S5;
const STAR_GRP: SharedString = SharedString::new_static("tb-form-star");

enum FormPicker {
    Select { field: FieldId, bounds: Bounds<Pixels> },
    Date { field: FieldId, year: i64, month: u32, bounds: Bounds<Pixels> },
    Links { field: FieldId, bounds: Bounds<Pixels> },
}

#[derive(Default)]
pub(super) struct FormUi {
    view_id: Option<ViewId>,
    draft: HashMap<FieldId, Value>,
    inputs: HashMap<FieldId, (FieldType, bool, Entity<TextField>, Subscription)>,
    errors: HashMap<FieldId, &'static str>,
    picker: Option<FormPicker>,
    picker_input: Option<(Entity<TextField>, Subscription)>,
    submitted_at: Option<Instant>,
}

impl FormUi {
    pub(super) fn reset(&mut self) {
        self.view_id = None;
        self.draft.clear();
        self.inputs.clear();
        self.errors.clear();
        self.picker = None;
        self.picker_input = None;
        self.submitted_at = None;
    }

    pub(super) fn has_overlay(&self) -> bool { self.picker.is_some() }

    pub(super) fn close_overlay(&mut self) { self.picker = None; }
}

fn is_text_input(ty: FieldType) -> bool {
    matches!(
        ty,
        FieldType::Text
            | FieldType::Number
            | FieldType::Currency
            | FieldType::Progress
            | FieldType::Url
            | FieldType::Email
            | FieldType::Phone
            | FieldType::Location
            | FieldType::Barcode
    )
}

fn is_numeric_input(ty: FieldType) -> bool {
    matches!(ty, FieldType::Number | FieldType::Currency | FieldType::Progress)
}

fn uses_tabular_nums(ty: FieldType) -> bool {
    is_numeric_input(ty) || matches!(ty, FieldType::Phone | FieldType::Barcode | FieldType::Date | FieldType::Rating)
}

fn editable_fields<'a>(t: &'a Table, view: &View) -> Vec<&'a Field> {
    t.ordered_fields(view).into_iter()
        .filter(|f| !view.opts.hidden.contains(&f.id) && !f.ty.computed() && f.ty != FieldType::Note)
        .collect()
}

fn seed_defaults(v: &TableView, cx: &App) -> HashMap<FieldId, Value> {
    let mut map: HashMap<FieldId, Value> = HashMap::new();
    let st = v.state.read(cx);
    let Some(t) = st.doc.base.table(v.table) else { return map };
    let now = field::now();
    for f in t.fields.iter().filter(|f| !f.ty.computed() && !f.opts.default.is_empty()) {
        let val = if f.ty.is_date() && f.opts.default == "now" {
            Value::Date(if f.opts.time { now - now.rem_euclid(60_000) } else { field::today() })
        } else {
            field::parse(f, &f.opts.default)
        };
        if !val.is_empty() { map.insert(f.id, val); }
    }
    for (fid, val) in v.defaults_for(None, cx) {
        if !val.is_empty() { map.insert(fid, val); }
    }
    map
}

fn ensure_picker_input(v: &mut TableView, hint: String, window: &mut Window, cx: &mut Context<TableView>) {
    if v.form.picker_input.is_none() {
        let input = cx.new(|cx| { let mut t = TextField::new("", cx); t.size = text_sm(); t.line_height = 20.; t });
        let sub = cx.subscribe_in(&input, window, |v, input, ev: &TextFieldEvent, window, cx| match ev {
            TextFieldEvent::Cancel => { v.form.picker = None; window.focus(&v.focus, cx); cx.notify(); }
            TextFieldEvent::Submit => {
                if let Some(FormPicker::Select { field: fid, .. }) = v.form.picker {
                    let name = input.read(cx).text.trim().to_string();
                    if !name.is_empty() && let Some(oid) = v.add_select_option(fid, &name, cx) {
                        toggle_select_option(v, fid, oid, cx);
                        input.update(cx, |t, cx| t.set_text("", cx));
                    }
                }
            }
            _ => cx.notify(),
        });
        v.form.picker_input = Some((input, sub));
    }
    if let Some((input, _)) = v.form.picker_input.as_ref() {
        input.update(cx, |t, cx| { t.set_placeholder(hint, cx); t.set_text("", cx); });
        window.focus(&input.focus_handle(cx), cx);
    }
}

fn sanitize_value(base: Option<&Base>, f: &Field, val: Value) -> Value {
    match f.ty {
        FieldType::Checkbox => match val { Value::Bool(true) => Value::Bool(true), _ => Value::Empty },
        FieldType::Rating => match val {
            Value::Number(n) if n.is_finite() => {
                let s = n.round() as i64;
                if s >= 1 { Value::Number(s.min(f.stars() as i64) as f64) } else { Value::Empty }
            }
            _ => Value::Empty,
        },
        FieldType::SingleSelect => match val {
            Value::Select(ids) => {
                let live: Vec<OptId> = ids.into_iter().filter(|id| f.option(*id).is_some()).take(1).collect();
                if live.is_empty() { Value::Empty } else { Value::Select(live) }
            }
            _ => Value::Empty,
        },
        FieldType::MultiSelect | FieldType::Person => match val {
            Value::Select(ids) => {
                let mut seen = HashSet::new();
                let live: Vec<OptId> = ids.into_iter().filter(|id| f.option(*id).is_some() && seen.insert(*id)).collect();
                if live.is_empty() { Value::Empty } else { Value::Select(live) }
            }
            _ => Value::Empty,
        },
        FieldType::Date => match val { Value::Date(ms) => Value::Date(ms), _ => Value::Empty },
        FieldType::Link => match val {
            Value::Links(ids) => {
                let mut seen = HashSet::new();
                let mut live: Vec<RecId> = ids.into_iter().filter(|id| {
                    seen.insert(*id) && match base {
                        Some(b) => f.opts.link_table.and_then(|tid| b.table(tid)).is_some_and(|ot| ot.record(*id).is_some()),
                        None => true,
                    }
                }).collect();
                if f.opts.single && live.len() > 1 { live.truncate(1); }
                if live.is_empty() { Value::Empty } else { Value::Links(live) }
            }
            _ => Value::Empty,
        },
        FieldType::Attachment => match val { Value::Files(fs) if !fs.is_empty() => Value::Files(fs), _ => Value::Empty },
        ty if is_numeric_input(ty) => match val { Value::Number(n) if n.is_finite() => Value::Number(n), _ => Value::Empty },
        ty if is_text_input(ty) => match val { Value::Text(s) if !s.is_empty() => Value::Text(s), _ => Value::Empty },
        _ => Value::Empty,
    }
}

pub(super) fn prepare(v: &mut TableView, window: &mut Window, cx: &mut Context<TableView>) {
    if v.form.view_id != Some(v.view) {
        v.form.reset();
        v.form.view_id = Some(v.view);
        v.form.draft = seed_defaults(v, cx);
    }
    let (cleaned, live_editable, live_required, picker_ok, specs) = {
        let st = v.state.read(cx);
        let base = &st.doc.base;
        let Some(t) = base.table(v.table) else { return };
        let Some(view) = t.view(v.view) else { return };
        let primary = t.fields.first().map(|f| f.id);
        let fields = editable_fields(t, view);
        let live_editable: HashSet<FieldId> = fields.iter().map(|f| f.id).collect();
        let mut cleaned = HashMap::new();
        for f in &fields {
            if let Some(val) = v.form.draft.get(&f.id) {
                let next = sanitize_value(Some(base), f, val.clone());
                if !next.is_empty() { cleaned.insert(f.id, next); }
            }
        }
        let picker_ok = match &v.form.picker {
            Some(FormPicker::Select { field, .. }) => live_editable.contains(field) && t.field(*field).is_some_and(|f| matches!(f.ty, FieldType::SingleSelect | FieldType::MultiSelect | FieldType::Person)),
            Some(FormPicker::Date { field, .. }) => live_editable.contains(field) && t.field(*field).is_some_and(|f| f.ty == FieldType::Date),
            Some(FormPicker::Links { field, .. }) => live_editable.contains(field) && t.field(*field).is_some_and(|f| f.ty == FieldType::Link),
            None => true,
        };
        let specs: Vec<(FieldId, FieldType, bool, String)> = fields.into_iter()
            .filter(|f| is_text_input(f.ty))
            .map(|f| {
                let init = cleaned.get(&f.id).map(|val| editors::edit_text(f, val)).unwrap_or_default();
                (f.id, f.ty, Some(f.id) == primary, init)
            })
            .collect();
        (cleaned, live_editable, view.opts.required.clone(), picker_ok, specs)
    };
    v.form.draft = cleaned;
    if !picker_ok { v.form.picker = None; }
    v.form.errors.retain(|fid, err| live_editable.contains(fid) && (*err != "必填" || live_required.contains(fid)));
    let live_text: HashMap<FieldId, (FieldType, bool)> = specs.iter().map(|(id, ty, pri, _)| (*id, (*ty, *pri))).collect();
    v.form.inputs.retain(|id, (ty, pri, ..)| live_text.get(id) == Some(&(*ty, *pri)));
    for (fid, ty, is_primary, init) in specs {
        if v.form.inputs.contains_key(&fid) { continue; }
        let input = cx.new(|cx| {
            let mut t = TextField::new("", cx);
            t.size = text_sm();
            t.line_height = 20.;
            t.wrap = ty == FieldType::Text;
            t.multiline = ty == FieldType::Text && !is_primary;
            if !init.is_empty() { t.set_text(&init, cx); }
            t
        });
        let sub = cx.subscribe_in(&input, window, move |v, _, ev: &TextFieldEvent, _, cx| match ev {
            TextFieldEvent::Changed if v.form.errors.remove(&fid).is_some() => cx.notify(),
            TextFieldEvent::Cancel if v.form.picker.take().is_some() => cx.notify(),
            _ => {}
        });
        v.form.inputs.insert(fid, (ty, is_primary, input, sub));
    }
}

fn validate_submission(
    base: Option<&Base>,
    fields: &[&Field],
    required: &HashSet<FieldId>,
    texts: &HashMap<FieldId, String>,
    draft: &HashMap<FieldId, Value>,
) -> Result<Vec<(FieldId, Value)>, HashMap<FieldId, &'static str>> {
    let mut cells = Vec::new();
    let mut errors = HashMap::new();
    for f in fields {
        let val = if is_text_input(f.ty) {
            let raw = texts.get(&f.id).map(String::as_str).unwrap_or("");
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Value::Empty
            } else if is_numeric_input(f.ty) {
                let parsed = field::parse(f, trimmed);
                if parsed.is_empty() {
                    errors.insert(f.id, "无效数字");
                    continue;
                }
                parsed
            } else {
                Value::Text(raw.to_string())
            }
        } else {
            sanitize_value(base, f, draft.get(&f.id).cloned().unwrap_or(Value::Empty))
        };
        if required.contains(&f.id) && val.is_empty() {
            errors.insert(f.id, "必填");
        } else {
            cells.push((f.id, val));
        }
    }
    if errors.is_empty() { Ok(cells) } else { Err(errors) }
}

fn reset_draft(v: &mut TableView, cx: &mut Context<TableView>) {
    v.form.draft = seed_defaults(v, cx);
    v.form.errors.clear();
    v.form.picker = None;
    let texts: Vec<(FieldId, String)> = {
        let st = v.state.read(cx);
        let Some(t) = st.doc.base.table(v.table) else { return };
        v.form.inputs.keys().filter_map(|fid| {
            let f = t.field(*fid)?;
            let s = v.form.draft.get(fid).map(|val| editors::edit_text(f, val)).unwrap_or_default();
            Some((*fid, s))
        }).collect()
    };
    for (fid, s) in texts {
        if let Some((_, _, input, _)) = v.form.inputs.get(&fid) {
            input.update(cx, |t, cx| t.set_text(&s, cx));
        }
    }
    cx.notify();
}

fn submit_form(v: &mut TableView, window: &mut Window, cx: &mut Context<TableView>) {
    let texts: HashMap<FieldId, String> = v.form.inputs.iter().map(|(id, (_, _, e, _))| (*id, e.read(cx).text.clone())).collect();
    let (res, order): (_, Vec<FieldId>) = {
        let st = v.state.read(cx);
        let base = &st.doc.base;
        let Some(t) = base.table(v.table) else { return };
        let Some(view) = t.view(v.view) else { return };
        let fields = editable_fields(t, view);
        if fields.is_empty() { return; }
        let ids = fields.iter().map(|f| f.id).collect();
        (validate_submission(Some(base), &fields, &view.opts.required, &texts, &v.form.draft), ids)
    };
    match res {
        Err(errs) => {
            let first = order.into_iter().find(|id| errs.contains_key(id));
            v.form.errors = errs;
            if let Some(fid) = first && let Some((_, _, input, _)) = v.form.inputs.get(&fid) {
                window.focus(&input.focus_handle(cx), cx);
            }
            cx.notify();
        }
        Ok(cells) => {
            if v.add_record_with(cells, false, false, window, cx).is_none() { return; }
            reset_draft(v, cx);
            let now = Instant::now();
            v.form.submitted_at = Some(now);
            v.toast(crate::settings::text("已提交记录"), cx);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1400)).await;
                let _ = this.update(cx, |v, cx| {
                    if v.form.submitted_at == Some(now) { v.form.submitted_at = None; cx.notify(); }
                });
            }).detach();
            cx.notify();
        }
    }
}

fn toggle_select_option(v: &mut TableView, fid: FieldId, oid: OptId, cx: &mut Context<TableView>) {
    let single = v.state.read(cx).doc.base.table(v.table)
        .and_then(|t| t.field(fid))
        .is_some_and(|f| f.ty == FieldType::SingleSelect);
    let mut ids = match v.form.draft.get(&fid) { Some(Value::Select(ids)) => ids.clone(), _ => vec![] };
    if single {
        ids = if ids == [oid] { vec![] } else { vec![oid] };
        v.form.picker = None;
    } else if let Some(i) = ids.iter().position(|id| *id == oid) {
        ids.remove(i);
    } else {
        ids.push(oid);
    }
    if ids.is_empty() { v.form.draft.remove(&fid); } else { v.form.draft.insert(fid, Value::Select(ids)); }
    v.form.errors.remove(&fid);
    cx.notify();
}

fn pick_attachments(v: &TableView, fid: FieldId, window: &mut Window, cx: &mut Context<TableView>) {
    let (tid, vid) = (v.table, v.view);
    let picked = crate::devtools::take_pick();
    let prompt = picked.is_none().then(|| cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(crate::settings::text("添加").into()),
        extensions: None,
    }));
    cx.spawn_in(window, async move |this, cx| {
        let paths = match prompt { Some(p) => p.await.ok().and_then(Result::ok).flatten(), None => picked };
        let Some(paths) = paths else { return };
        let _ = this.update(cx, |v, cx| {
            let valid = v.table == tid && v.view == vid && v.state.read(cx).doc.base.table(tid)
                .and_then(|t| t.field(fid))
                .is_some_and(|f| f.ty == FieldType::Attachment);
            if !valid { return; }
            let root = crate::store::Store::active_dir();
            let mut added = vec![];
            for p in paths {
                let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_string()) else { continue };
                let dir = crate::store::Store::assets_dir().join("files").join(uuid::Uuid::new_v4().to_string());
                if fdl_core::vfs::create_dir_all(&dir).is_err() || fdl_core::vfs::copy(&p, dir.join(&name)).is_err() { continue; }
                let rel = dir.join(&name).strip_prefix(&root).map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| dir.join(&name).to_string_lossy().to_string());
                added.push(Attachment { path: rel, name });
            }
            if added.is_empty() { return; }
            let mut fs = match v.form.draft.get(&fid) { Some(Value::Files(f)) => f.clone(), _ => vec![] };
            fs.extend(added);
            v.form.draft.insert(fid, Value::Files(fs));
            v.form.errors.remove(&fid);
            cx.notify();
        });
    }).detach();
}

fn field_border_color(has_err: bool) -> Hsla {
    if has_err { color::destructive() } else if crate::theme::dark() { color::input() } else { color::border() }
}

fn field_control(v: &TableView, base: &Base, f: &Field, is_primary: bool, has_err: bool, cx: &Context<TableView>) -> AnyElement {
    let fid = f.id;
    let val = v.form.draft.get(&fid).cloned().unwrap_or(Value::Empty);
    let r = geo().field_r;
    let border_c = field_border_color(has_err);
    if is_text_input(f.ty) {
        let multiline = f.ty == FieldType::Text && !is_primary;
        return div().id(("tb-form-in", fid)).w_full().min_h(px(if multiline { 80. } else { geo().field_h }))
            .px(px(space::S3)).py(px(if multiline { space::S2 } else { space::S1 })).rounded(px(r)).border_1().border_color(border_c)
            .bg(color::field()).shadow(shadow::xs()).flex().when(!multiline, |d| d.items_center()).cursor_text()
            .when(uses_tabular_nums(f.ty), |d| d.font_features(tabular_nums()))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, window, cx| {
                if let Some((_, _, e, _)) = v.form.inputs.get(&fid) { window.focus(&e.focus_handle(cx), cx); }
            }))
            .children(v.form.inputs.get(&fid).map(|(_, _, e, _)| div().flex_1().min_w_0().child(e.clone())))
            .into_any_element();
    }
    match f.ty {
        FieldType::Checkbox => {
            let on = matches!(val, Value::Bool(true));
            div().id(("tb-form-chk", fid)).h(px(space::S8)).min_w(px(space::S8)).flex().items_center().cursor_control()
                .child(checkbox(on))
                .on_click(cx.listener(move |v, _, _, cx| {
                    if on { v.form.draft.remove(&fid); } else { v.form.draft.insert(fid, Value::Bool(true)); }
                    v.form.errors.remove(&fid);
                    cx.notify();
                }))
                .into_any_element()
        }
        FieldType::Rating => rating_control(fid, f.stars(), val.as_number().unwrap_or(0.), cx),
        FieldType::SingleSelect | FieldType::MultiSelect | FieldType::Person => select_control(f, &val, border_c, cx),
        FieldType::Date => date_control(f, &val, border_c, cx),
        FieldType::Link => link_control(base, f, &val, border_c, cx),
        FieldType::Attachment => attach_control(fid, &val, cx),
        _ => div().into_any_element(),
    }
}

fn rating_control(fid: FieldId, max: u8, cur: f64, cx: &Context<TableView>) -> AnyElement {
    let hit_r = concentric(geo().field_r, 2.);
    let mut row = div().flex().items_center();
    for s in 1..=max {
        let on = (s as f64) <= cur;
        row = row.child(div().id(("tb-form-star", (fid as usize) << 4 | s as usize)).group(STAR_GRP)
            .size(px(space::S8)).flex().items_center().justify_center().cursor_control()
            .child(div().size(px(28.)).rounded(px(hit_r)).flex().items_center().justify_center()
                .group_hover(STAR_GRP, |st| st.bg(Theme::fill_hover()))
                .child(icon("star", 16., if on { star() } else { color::border() })))
            .on_click(cx.listener(move |v, _, _, cx| {
                if s as f64 == cur { v.form.draft.remove(&fid); } else { v.form.draft.insert(fid, Value::Number(s as f64)); }
                v.form.errors.remove(&fid);
                cx.notify();
            })));
    }
    if cur > 0. {
        row = row.child(div().pl(px(space::S2)).text_size(px(text_xs())).font_features(tabular_nums())
            .text_color(Theme::text_caption()).child(ui_text(format!("{}/{max}", cur as u8)).optical()));
    }
    row.into_any_element()
}

fn select_control(f: &Field, val: &Value, border_c: Hsla, cx: &Context<TableView>) -> AnyElement {
    let fid = f.id;
    let is_person = f.ty == FieldType::Person;
    let ids: Vec<OptId> = match val { Value::Select(ids) => ids.clone(), _ => vec![] };
    let mut body = div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(space::S1));
    let mut any = false;
    for id in &ids {
        if let Some(o) = f.option(*id) {
            any = true;
            body = body.child(if is_person { person(&o.name, o.color).into_any_element() } else { tag(&o.name, o.color).into_any_element() });
        }
    }
    if !any {
        body = body.text_color(Theme::text_placeholder()).child(ui_text(label(if is_person { "请选择人员" } else { "请选择选项" })).optical());
    }
    let (mk, at) = TableView::mark();
    div().id(("tb-form-sel", fid)).relative().w_full().min_h(px(geo().field_h)).px(px(space::S3)).py(px(space::S1))
        .rounded(px(geo().field_r)).border_1().border_color(border_c).bg(color::field()).shadow(shadow::xs())
        .flex().items_center().gap(px(space::S2)).cursor_control().hover(|s| s.bg(color::field_hover()))
        .child(mk)
        .child(body)
        .child(icon("chevron-down", 14., Theme::text_caption()))
        .on_click(cx.listener(move |v, _, window, cx| {
            let same = matches!(v.form.picker, Some(FormPicker::Select { field, .. }) if field == fid);
            if same { v.form.picker = None; cx.notify(); return; }
            ensure_picker_input(v, label("查找或创建选项"), window, cx);
            v.form.picker = Some(FormPicker::Select { field: fid, bounds: at.get() });
            cx.notify();
        }))
        .into_any_element()
}

fn date_control(f: &Field, val: &Value, border_c: Hsla, cx: &Context<TableView>) -> AnyElement {
    let fid = f.id;
    let cur = match val { Value::Date(ms) => Some(*ms), _ => None };
    let text = cur.map(|ms| field::format_date(ms, f.opts.date, f.opts.time));
    let (mk, at) = TableView::mark();
    div().id(("tb-form-date", fid)).relative().w_full().h(px(geo().field_h)).px(px(space::S3))
        .rounded(px(geo().field_r)).border_1().border_color(border_c).bg(color::field()).shadow(shadow::xs())
        .flex().items_center().justify_between().gap(px(space::S2)).cursor_control().hover(|s| s.bg(color::field_hover()))
        .font_features(tabular_nums())
        .child(mk)
        .child(match text {
            Some(s) => div().flex_1().min_w_0().text_color(Theme::text()).child(ui_text(s).optical()),
            None => div().flex_1().min_w_0().text_color(Theme::text_placeholder()).child(ui_text(label("请选择日期")).optical()),
        })
        .child(icon("calendar", 14., Theme::text_caption()))
        .on_click(cx.listener(move |v, _, window, cx| {
            let same = matches!(v.form.picker, Some(FormPicker::Date { field, .. }) if field == fid);
            if same { v.form.picker = None; cx.notify(); return; }
            let (y, m, ..) = field::date_parts(cur.unwrap_or_else(field::today));
            v.form.picker = Some(FormPicker::Date { field: fid, year: y, month: m, bounds: at.get() });
            window.focus(&v.focus, cx);
            cx.notify();
        }))
        .into_any_element()
}

fn link_control(base: &Base, f: &Field, val: &Value, border_c: Hsla, cx: &Context<TableView>) -> AnyElement {
    let fid = f.id;
    let ids: Vec<RecId> = match val { Value::Links(l) => l.clone(), _ => vec![] };
    let other = f.opts.link_table.and_then(|id| base.table(id));
    let mut body = div().flex_1().min_w_0().flex().flex_wrap().items_center().gap(px(space::S1));
    if ids.is_empty() {
        body = body.text_color(Theme::text_placeholder()).child(ui_text(label("请选择记录")).optical());
    } else {
        for id in &ids {
            let title = other.and_then(|ot| ot.record(*id).map(|r| ot.title(r))).unwrap_or_default();
            body = body.child(link_chip(if title.is_empty() { crate::settings::text("未命名记录") } else { &title }));
        }
    }
    let (mk, at) = TableView::mark();
    div().id(("tb-form-link", fid)).relative().w_full().min_h(px(geo().field_h)).px(px(space::S3)).py(px(space::S1))
        .rounded(px(geo().field_r)).border_1().border_color(border_c).bg(color::field()).shadow(shadow::xs())
        .flex().items_center().gap(px(space::S2)).cursor_control().hover(|s| s.bg(color::field_hover()))
        .child(mk)
        .child(body)
        .child(icon("chevron-down", 14., Theme::text_caption()))
        .on_click(cx.listener(move |v, _, window, cx| {
            let same = matches!(v.form.picker, Some(FormPicker::Links { field, .. }) if field == fid);
            if same { v.form.picker = None; cx.notify(); return; }
            ensure_picker_input(v, label("搜索记录"), window, cx);
            v.form.picker = Some(FormPicker::Links { field: fid, bounds: at.get() });
            cx.notify();
        }))
        .into_any_element()
}

fn attach_control(fid: FieldId, val: &Value, cx: &Context<TableView>) -> AnyElement {
    let files: Vec<Attachment> = match val { Value::Files(f) => f.clone(), _ => vec![] };
    let mut col = div().w_full().flex().flex_col().gap(px(space::S2));
    if !files.is_empty() {
        let mut chips = div().flex().flex_wrap().items_center().gap(px(space::S1));
        for (i, a) in files.iter().enumerate() {
            chips = chips.child(div().h(px(28.)).max_w(px(220.)).pl(px(space::S2)).pr(px(space::S1)).rounded(px(concentric(geo().field_r, 2.)))
                .border_1().border_color(line()).bg(color::secondary()).flex().items_center().gap(px(space::S1))
                .child(icon("paperclip", 12., Theme::text_caption()))
                .child(div().flex_1().min_w_0().text_size(px(text_xs())).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(a.name.clone()).optical()))
                .child(mini_btn(("tb-form-fdel", (fid as usize) << 8 | i), "x").on_click(cx.listener(move |v, _, _, cx| {
                    if let Some(Value::Files(fs)) = v.form.draft.get_mut(&fid) {
                        if i < fs.len() { fs.remove(i); }
                        if fs.is_empty() { v.form.draft.remove(&fid); }
                    }
                    cx.notify();
                }))));
        }
        col = col.child(chips);
    }
    col.child(div().flex().child(Button::outline(("tb-form-fadd", fid)).sized(ButtonSize::Sm).icon("plus").label(label("添加附件"))
        .on_click(cx.listener(move |v, _, window, cx| pick_attachments(v, fid, window, cx)))))
        .into_any_element()
}

fn render_picker(v: &TableView, base: &Base, t: &Table, cx: &Context<TableView>) -> Option<AnyElement> {
    let picker = v.form.picker.as_ref()?;
    let (bounds, content) = match picker {
        FormPicker::Select { field, bounds } => (*bounds, select_picker(v, t, *field, cx)?),
        FormPicker::Date { field, year, month, bounds } => (*bounds, date_picker(v, *field, *year, *month, cx)),
        FormPicker::Links { field, bounds } => (*bounds, links_picker(v, base, t, *field, cx)?),
    };
    let (pos, corner) = crate::design::hang(bounds, crate::design::Align::Start, None);
    Some(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(content)).with_priority(6).into_any_element())
}

fn select_picker(v: &TableView, t: &Table, fid: FieldId, cx: &Context<TableView>) -> Option<AnyElement> {
    let f = t.field(fid)?;
    let chosen: Vec<OptId> = match v.form.draft.get(&fid) { Some(Value::Select(ids)) => ids.clone(), _ => vec![] };
    let is_person = f.ty == FieldType::Person;
    let query = v.form.picker_input.as_ref().map(|(e, _)| e.read(cx).query().trim().to_lowercase()).unwrap_or_default();
    let shown: Vec<&SelectOption> = f.opts.options.iter()
        .filter(|o| query.is_empty() || o.name.to_lowercase().contains(&query) || fdl_core::spell::matches(&o.name, &query))
        .collect();
    let exact = f.opts.options.iter().any(|o| o.name.to_lowercase() == query);
    let mut list = crate::design::scroll::make_room(div().id("tb-form-sel-list").max_h(px(260.)).overflow_y_scroll().track_scroll(&crate::design::scroll::handle("tb-form-sel-list")).flex().flex_col(), "tb-form-sel-list", crate::design::menu::PAD);
    for o in shown {
        let (oid, on) = (o.id, chosen.contains(&o.id));
        list = list.child(list_row(("tb-fs-opt", oid))
            .child(div().flex_1().min_w_0().flex().child(if is_person { person(&o.name, o.color).into_any_element() } else { tag(&o.name, o.color).into_any_element() }))
            .when(on, |d| d.child(icon("check", 14., color::foreground())))
            .on_click(cx.listener(move |v, _, _, cx| toggle_select_option(v, fid, oid, cx))));
    }
    if !query.is_empty() && !exact {
        let raw = v.form.picker_input.as_ref().map(|(e, _)| e.read(cx).text.trim().to_string()).unwrap_or_default();
        let slot = (f.opts.options.len() % 10) as u8;
        list = list.child(list_row("tb-fs-new")
            .child(icon("plus", 14., Theme::icon()))
            .child(div().flex_none().text_color(Theme::text_caption()).child(label(if is_person { "添加人员" } else { "新建选项" })))
            .child(if is_person { person(&raw, slot).into_any_element() } else { tag(&raw, slot).into_any_element() })
            .on_click(cx.listener(move |v, _, _, cx| {
                if let Some(oid) = v.add_select_option(fid, &raw, cx) { toggle_select_option(v, fid, oid, cx); }
                if let Some((e, _)) = v.form.picker_input.as_ref() { e.update(cx, |t, cx| t.set_text("", cx)); }
            })));
    } else if f.opts.options.is_empty() {
        list = list.child(div().px(px(space::S3)).py(px(space::S2)).text_color(Theme::text_placeholder()).child(label("没有选项")));
    }
    Some(crate::design::Popover::new("tb-form-sel-pop").occlude().w(px(260.)).py(px(space::S1))
        .on_mouse_down_out(cx.listener(|v, _, _, cx| { v.form.picker = None; cx.notify(); }))
        .children(v.form.picker_input.as_ref().map(|(e, _)| div().px(px(space::S2)).pb(px(space::S2)).child(input_box("tb-fs-search").child(icon("search", 14., Theme::text_placeholder())).gap(px(space::S2)).child(div().flex_1().child(e.clone())))))
        .child(list.child(crate::design::scroll::bar("tb-form-sel-list", &crate::design::scroll::handle("tb-form-sel-list"), 0.)))
        .into_any_element())
}

fn date_picker(v: &TableView, fid: FieldId, year: i64, month: u32, cx: &Context<TableView>) -> AnyElement {
    let cur = match v.form.draft.get(&fid) { Some(Value::Date(d)) => Some(*d), _ => None };
    let cur_day = cur.map(|d| { let (y, m, d, ..) = field::date_parts(d); (y, m, d) });
    let ent = cx.entity();
    let calendar = crate::design::Calendar::new("tb-form-cal", year, month).monday_first().selected(cur_day)
        .on_month({ let ent = ent.clone(); move |y, m, _, cx| ent.update(cx, |v, cx| {
            if let Some(FormPicker::Date { year, month, .. }) = v.form.picker.as_mut() { (*year, *month) = (y, m); }
            cx.notify();
        }) })
        .on_pick(move |(y, m, d), _, cx| ent.update(cx, |v, cx| {
            v.form.draft.insert(fid, Value::Date(field::date_ms(y, m, d, 0, 0)));
            v.form.errors.remove(&fid);
            v.form.picker = None;
            cx.notify();
        }));
    crate::design::Popover::new("tb-form-date-pop").occlude().w(px(crate::design::calendar::W)).p_0()
        .on_mouse_down_out(cx.listener(|v, _, _, cx| { v.form.picker = None; cx.notify(); }))
        .child(calendar)
        .child(menu_rule())
        .child(div().px(px(space::S3)).py(px(space::S2)).flex().items_center().justify_between()
            .child(Button::ghost("tb-fd-today").sized(ButtonSize::Xs).label(label("今天")).on_click(cx.listener(move |v, _, _, cx| {
                v.form.draft.insert(fid, Value::Date(field::today()));
                v.form.errors.remove(&fid);
                v.form.picker = None;
                cx.notify();
            })))
            .child(Button::ghost("tb-fd-clear").sized(ButtonSize::Xs).label(label("清除")).on_click(cx.listener(move |v, _, _, cx| {
                v.form.draft.remove(&fid);
                v.form.picker = None;
                cx.notify();
            }))))
        .into_any_element()
}

fn links_picker(v: &TableView, base: &Base, t: &Table, fid: FieldId, cx: &Context<TableView>) -> Option<AnyElement> {
    let f = t.field(fid)?;
    let other = f.opts.link_table.and_then(|id| base.table(id))?;
    let linked: Vec<RecId> = match v.form.draft.get(&fid) { Some(Value::Links(l)) => l.clone(), _ => vec![] };
    let query = v.form.picker_input.as_ref().map(|(e, _)| e.read(cx).query().trim().to_lowercase()).unwrap_or_default();
    let single = f.opts.single;
    let mut list = crate::design::scroll::make_room(div().id("tb-form-link-list").max_h(px(280.)).overflow_y_scroll().track_scroll(&crate::design::scroll::handle("tb-form-link-list")).flex().flex_col(), "tb-form-link-list", crate::design::menu::PAD);
    let mut shown = 0usize;
    for o in &other.records {
        let title = other.title(o);
        if !query.is_empty() && !title.to_lowercase().contains(&query) && !fdl_core::spell::matches(&title, &query) { continue; }
        shown += 1;
        if shown > 200 { break; }
        let (oid, on) = (o.id, linked.contains(&o.id));
        list = list.child(list_row(("tb-fl-rec", oid as usize))
            .child(checkbox(on))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                .when(title.is_empty(), |d| d.text_color(Theme::text_placeholder()))
                .child(ui_text(if title.is_empty() { label("未命名记录") } else { title }).optical()))
            .on_click(cx.listener(move |v, _, _, cx| {
                let mut l = match v.form.draft.get(&fid) { Some(Value::Links(l)) => l.clone(), _ => vec![] };
                if let Some(i) = l.iter().position(|x| *x == oid) { l.remove(i); } else if single { l = vec![oid]; } else { l.push(oid); }
                if l.is_empty() { v.form.draft.remove(&fid); } else { v.form.draft.insert(fid, Value::Links(l)); }
                v.form.errors.remove(&fid);
                if single { v.form.picker = None; }
                cx.notify();
            })));
    }
    if shown == 0 {
        list = list.child(div().px(px(space::S3)).py(px(space::S2)).text_color(Theme::text_placeholder()).child(label("没有记录")));
    }
    Some(crate::design::Popover::new("tb-form-link-pop").occlude().w(px(300.)).py(px(space::S1))
        .on_mouse_down_out(cx.listener(|v, _, _, cx| { v.form.picker = None; cx.notify(); }))
        .children(v.form.picker_input.as_ref().map(|(e, _)| div().px(px(space::S2)).pb(px(space::S2)).child(input_box("tb-fl-search").child(icon("search", 14., Theme::text_placeholder())).gap(px(space::S2)).child(div().flex_1().child(e.clone())))))
        .child(list.child(crate::design::scroll::bar("tb-form-link-list", &crate::design::scroll::handle("tb-form-link-list"), 0.)))
        .into_any_element())
}

pub(super) fn render(v: &TableView, base: &Base, t: &Table, view: &View, _window: &mut Window, cx: &Context<TableView>) -> AnyElement {
    let primary = t.fields.first().map(|f| f.id);
    let fields = editable_fields(t, view);
    let desc = view.opts.form_desc.trim();
    let just_submitted = v.form.submitted_at.is_some_and(|at| at.elapsed() < Duration::from_millis(1400));

    let mut card = div().w_full().max_w(px(CARD_MAX_W)).mx_auto().p(px(space::S6)).rounded(px(crate::design::G.card_r))
        .bg(color::card()).shadow(shadow::frame()).flex().flex_col().gap(px(space::S3))
        .child(div().flex().flex_col().gap(px(space::S2))
            .child(div().text_size(px(20.)).line_height(px(28.)).font_weight(FontWeight::SEMIBOLD).text_color(color::foreground())
                .child(ui_text(view.name.clone()).optical()))
            .when(!desc.is_empty(), |d| d.child(div().text_size(px(text_sm())).line_height(px(20.)).text_color(Theme::text_caption()).child(SharedString::from(desc.to_string())))));

    let no_fields = fields.is_empty();
    if no_fields {
        card = card.child(div().py(px(space::S6)).flex().flex_col().items_center().gap(px(space::S3))
            .child(icon("view-settings", 20., Theme::text_placeholder()))
            .child(Button::outline("tb-form-cfg").icon("settings-gear").label(label("视图设置"))
                .on_click(cx.listener(|v, _, window, cx| v.open_view_config(window, cx)))));
    }

    for f in fields {
        let req = view.opts.required.contains(&f.id);
        let err = v.form.errors.get(&f.id).copied();
        let fdesc = f.desc.trim();
        let field_block = div().flex().flex_col().gap(px(space::S1))
            .child(div().flex().items_center().gap(px(space::S1))
                .child(icon(field_glyph(f.ty), 14., Theme::icon()))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(ui_text(f.name.clone()).optical()))
                .when(req, |d| d.child(div().text_color(color::destructive()).child("*"))))
            .when(!fdesc.is_empty(), |d| d.child(div().text_size(px(text_xs())).line_height(px(16.)).text_color(Theme::text_caption()).child(SharedString::from(fdesc.to_string()))))
            .child(field_control(v, base, f, Some(f.id) == primary, err.is_some(), cx))
            .child(div().h(px(ERR_SLOT_H)).flex().items_center().text_size(px(text_xs())).text_color(color::destructive())
                .when_some(err, |d, e| d.child(ui_text(label(e)).optical())));
        card = card.child(field_block);
    }

    let submit_btn = Button::primary("tb-form-submit").min_w(px(96.)).disabled(no_fields)
        .child(IconMorph::new("tb-form-submit-morph", if just_submitted { "check" } else { "plus" }, 14., color::primary_foreground()))
        .child(ui_text(label("提交")).optical())
        .on_click(cx.listener(|v, _, window, cx| submit_form(v, window, cx)));

    let actions = div().pt(px(space::S2)).flex().items_center().justify_end().gap(px(space::S2))
        .child(plain_btn("tb-form-reset", label("重置")).disabled(no_fields).on_click(cx.listener(|v, _, _, cx| reset_draft(v, cx))))
        .child(submit_btn);
    card = card.child(actions);

    let scroll = crate::design::scroll::handle("tb-form");
    div().id("tb-form").relative().flex_1().min_h_0().w_full().bg(header_bg())
        .overflow_y_scroll().track_scroll(&scroll)
        .on_key_down(cx.listener(|v, ev: &KeyDownEvent, window, cx| {
            if ev.keystroke.key == "enter" && crate::shortcuts::secondary(&ev.keystroke.modifiers) {
                cx.stop_propagation();
                submit_form(v, window, cx);
            }
        }))
        .child(div().w_full().p(px(space::S6)).child(card))
        .child(crate::design::scroll::bar("tb-form", &scroll, 0.))
        .children(render_picker(v, base, t, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{sanitize_value, validate_submission};
    use fdl_core::table::{Doc, Field, FieldOpts, FieldType, SelectOption, Value, field};
    use std::collections::{HashMap, HashSet};

    fn mk(id: u64, ty: FieldType) -> Field {
        Field { id, name: format!("f{id}"), ty, opts: field::default_opts(ty), desc: String::new() }
    }

    #[test]
    fn form_validation_catches_missing_required_and_bad_numbers() {
        let f_title = mk(1, FieldType::Text);
        let f_qty = mk(2, FieldType::Number);
        let f_prog = mk(3, FieldType::Progress);
        let f_done = mk(4, FieldType::Checkbox);
        let fields = [&f_title, &f_qty, &f_prog, &f_done];
        let required: HashSet<u64> = [1, 4].into_iter().collect();

        let texts = HashMap::from([(1, "  ".into()), (2, "not-a-num".into()), (3, "75".into())]);
        let draft = HashMap::new();
        let errs = validate_submission(None, &fields, &required, &texts, &draft).unwrap_err();
        assert_eq!(errs.get(&1), Some(&"必填"));
        assert_eq!(errs.get(&2), Some(&"无效数字"));
        assert_eq!(errs.get(&4), Some(&"必填"));
        assert!(!errs.contains_key(&3));

        let ok_texts = HashMap::from([(1, "任务 A".into()), (2, "42.5".into()), (3, "80%".into())]);
        let ok_draft = HashMap::from([(4, Value::Bool(true))]);
        let cells = validate_submission(None, &fields, &required, &ok_texts, &ok_draft).unwrap();
        assert_eq!(cells, vec![(1, Value::Text("任务 A".into())), (2, Value::Number(42.5)), (3, Value::Number(0.8)), (4, Value::Bool(true))]);
    }

    #[test]
    fn form_validation_accepts_optional_empty_and_progress_without_percent() {
        let f_cur = Field { id: 10, name: "金额".into(), ty: FieldType::Currency, opts: FieldOpts { currency: "¥".into(), ..Default::default() }, desc: String::new() };
        let f_prog = mk(11, FieldType::Progress);
        let fields = [&f_cur, &f_prog];
        let required = HashSet::new();
        let texts = HashMap::from([(10, "".into()), (11, "50".into())]);
        let cells = validate_submission(None, &fields, &required, &texts, &HashMap::new()).unwrap();
        assert_eq!(cells, vec![(10, Value::Empty), (11, Value::Number(0.5))]);
    }

    #[test]
    fn form_validation_clears_prefilled_defaults_via_explicit_empty() {
        let mut doc = Doc::new(fdl_core::table::Base::blank_seeded(0, 1));
        let tid = doc.base.tables[0].id;
        let mut opts = field::default_opts(FieldType::SingleSelect);
        let opt_id = doc.base.new_id();
        opts.options = vec![SelectOption { id: opt_id, name: "High".into(), color: 0 }];
        opts.default = "High".into();
        let pri_fid = doc.add_field(tid, None, "Priority", FieldType::SingleSelect, opts).unwrap();
        let title_fid = doc.base.table(tid).unwrap().fields[0].id;
        let fields: Vec<Field> = doc.base.table(tid).unwrap().fields.iter()
            .filter(|f| f.id == title_fid || f.id == pri_fid).cloned().collect();
        let refs: Vec<&Field> = fields.iter().collect();

        let cells = validate_submission(
            Some(&doc.base),
            &refs,
            &HashSet::new(),
            &HashMap::from([(title_fid, "Cleared".into())]),
            &HashMap::new(),
        ).unwrap();
        assert!(cells.contains(&(pri_fid, Value::Empty)));
        let rid = doc.add_records(tid, None, 1, &cells)[0];
        let rec = doc.base.table(tid).unwrap().record(rid).unwrap();
        assert_eq!(rec.get(title_fid), &Value::Text("Cleared".into()));
        assert_eq!(rec.get(pri_fid), &Value::Empty);
    }

    #[test]
    fn form_validation_prunes_dangling_select_link_and_mismatched_types() {
        let mut doc = Doc::new(fdl_core::table::Base::blank_seeded(0, 1));
        let tid_a = doc.base.tables[0].id;
        let tid_b = doc.add_table("B");
        let live_rec = doc.base.table(tid_b).unwrap().records[0].id;
        let dead_rec = 999_999;

        let mut sel = mk(20, FieldType::SingleSelect);
        sel.opts.options = vec![SelectOption { id: 101, name: "A".into(), color: 0 }];
        let mut lnk = mk(21, FieldType::Link);
        lnk.opts.link_table = Some(tid_b);
        lnk.opts.single = true;
        let due = mk(22, FieldType::Date);
        let rate = mk(23, FieldType::Rating);

        let fields = [&sel, &lnk, &due, &rate];
        let required: HashSet<u64> = [20, 22].into_iter().collect();
        let draft = HashMap::from([
            (20, Value::Select(vec![888])),
            (21, Value::Links(vec![dead_rec, live_rec])),
            (22, Value::Select(vec![101])),
            (23, Value::Number(99.)),
        ]);
        let errs = validate_submission(Some(&doc.base), &fields, &required, &HashMap::new(), &draft).unwrap_err();
        assert_eq!(errs.get(&20), Some(&"必填"));
        assert_eq!(errs.get(&22), Some(&"必填"));
        assert_eq!(sanitize_value(Some(&doc.base), &lnk, Value::Links(vec![dead_rec, live_rec])), Value::Links(vec![live_rec]));
        assert_eq!(sanitize_value(Some(&doc.base), &rate, Value::Number(99.)), Value::Number(5.));
        assert_eq!(sanitize_value(Some(&doc.base), &due, Value::Select(vec![101])), Value::Empty);
        let _ = tid_a;
    }
}
