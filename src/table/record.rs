use super::style::*;
use super::*;
use crate::editor::view::{Editor, EditorEvent};
use crate::ui::{TipExt, ui_text};

const LABEL_W: f32 = 160.;

fn label(s: &str) -> String { crate::settings::label(s) }

struct InlineBody {
    table: TableId,
    rec: RecId,
    folder_page: Option<PathBuf>,
    target_read_only: bool,
    locked_encrypted: bool,
    editor: Entity<Editor>,
    dirty: bool,
    last_xml: Option<String>,
    save: Option<Task<()>>,
    _sub: Subscription,
}

#[derive(Default)]
pub(crate) struct RecordUi {
    input: Option<Entity<TextField>>,
    editing: Option<CellId>,
    menu: Option<Point<Pixels>>,
    show_hidden: bool,
    props_collapsed: bool,
    body: Option<InlineBody>,
    _subs: Vec<Subscription>,
}

impl RecordUi {
    pub(crate) fn has_dirty_body(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.dirty)
    }
}

fn should_persist_body(last: &Option<String>, next: &Option<String>) -> bool {
    last != next
}

fn needs_external_body_mount(mounted: Option<(TableId, RecId)>, cur: (TableId, RecId), has_body: bool) -> bool {
    has_body && mounted != Some(cur)
}

pub(crate) fn typing(v: &TableView, window: &Window, cx: &App) -> bool {
    v.record.body.as_ref().is_some_and(|b| b.editor.read(cx).focus.contains_focused(window, cx))
}

pub(crate) fn clear_body_state(v: &mut TableView) {
    v.record.body = None;
}

pub(crate) fn drop_body_for_records(v: &mut TableView, ids: &[RecId]) {
    if v.record.body.as_ref().is_some_and(|b| ids.contains(&b.rec)) {
        v.record.body = None;
    }
}

pub(crate) fn sync_body_read_only(v: &mut TableView, cx: &mut Context<TableView>) {
    let base_ro = v.is_read_only(cx);
    if let Some(b) = v.record.body.as_ref() {
        let ro = base_ro || b.target_read_only || b.locked_encrypted;
        let ed = b.editor.clone();
        ed.update(cx, |e, cx| {
            if e.read_only != ro {
                e.set_read_only(ro, cx);
            }
        });
    }
}

pub(crate) fn flush_body(v: &mut TableView, cx: &mut Context<TableView>) -> bool {
    let Some((tid, rec)) = v.record.body.as_ref().filter(|b| b.dirty).map(|b| (b.table, b.rec)) else { return true };
    flush_body_for(v, tid, rec, cx)
}

fn flush_body_for(v: &mut TableView, tid: TableId, rec: RecId, cx: &mut Context<TableView>) -> bool {
    let view_ro = v.is_read_only(cx);
    let Some(b) = v.record.body.as_mut().filter(|b| b.table == tid && b.rec == rec && b.dirty) else { return true };
    b.save = None;
    if b.locked_encrypted || b.target_read_only || view_ro {
        b.dirty = false;
        return true;
    }
    b.dirty = false;
    let editor = b.editor.clone();
    let folder_page = b.folder_page.clone();
    let last_xml = b.last_xml.clone();
    let doc = editor.read(cx).core.committed_doc().into_owned();
    let next_xml = serialize_body_doc(&doc);
    if !should_persist_body(&last_xml, &next_xml) { return true; }
    if folder_page.is_some() {
        match v.state.update(cx, |s, cx| s.write_folder_body_in(rec, &doc, cx)) {
            Ok(wrote) => {
                if let Some(b) = v.record.body.as_mut().filter(|b| b.table == tid && b.rec == rec) {
                    b.last_xml = next_xml;
                }
                if wrote {
                    cx.emit(TableEvent::LibraryChanged);
                    cx.notify();
                }
                return true;
            }
            Err(e) => {
                log::error!("记录正文写入失败: {e:#}");
                if let Some(b) = v.record.body.as_mut().filter(|b| b.table == tid && b.rec == rec) {
                    b.dirty = true;
                }
                cx.emit(TableEvent::Toast(crate::settings::text("保存失败")));
                cx.notify();
                return false;
            }
        }
    }
    if let Some(b) = v.record.body.as_mut().filter(|b| b.table == tid && b.rec == rec) {
        b.last_xml = next_xml.clone();
    }
    v.edit(cx, |d| d.set_record_body(tid, rec, next_xml.as_deref()));
    cx.notify();
    true
}

pub(crate) fn has_locked_encrypted(v: &TableView, store: &crate::shared_store::SharedStore) -> bool {
    let Some(b) = v.record.body.as_ref().filter(|b| b.folder_page.is_some() && !b.locked_encrypted) else {
        return false;
    };
    let doc_id = b.folder_page.as_deref().and_then(|p| store_doc_id_for_file(store, p));
    doc_id.is_some_and(|id| store.is_encrypted(&id) && !store.is_unlocked(&id))
}

pub(crate) fn close_if_locked_encrypted(v: &mut TableView, cx: &mut Context<TableView>) {
    let Some(rec) = v.record.body.as_ref().filter(|b| b.folder_page.is_some() && !b.locked_encrypted).map(|b| b.rec) else {
        return;
    };
    let should_lock = {
        let st = v.state.read(cx);
        st.folder_doc_id(rec).is_some_and(|id| {
            st.folder.as_ref().and_then(|f| f.store.as_ref()).is_some_and(|s| s.is_encrypted(&id) && !s.is_unlocked(&id))
        })
    };
    if should_lock {
        if let Some(b) = v.record.body.as_mut() {
            b.dirty = false;
            b.save = None;
        }
        sync_body_external(v, rec, cx);
        cx.notify();
    }
}

pub(crate) fn sync_body_external(v: &mut TableView, rec: RecId, cx: &mut Context<TableView>) {
    let tid = v.table;
    let Some(b) = v.record.body.as_mut() else { return };
    if b.table != tid || b.rec != rec {
        v.record.body = None;
        return;
    }
    if b.dirty { return; }
    if b.folder_page.is_some() {
        let res = v.state.read(cx).read_folder_body_doc(rec);
        let (next_doc, disk_xml, target_locked, locked_enc) = match res {
            Ok((d, locked)) => {
                let xml = serialize_body_doc(&d);
                (d, xml, locked, false)
            }
            Err(true) => (
                crate::model::Document {
                    blocks: vec![crate::model::Block::text(pick("Encrypted document — unlock to view body", "已加密文档 — 请解锁后查看正文"))],
                    ..Default::default()
                },
                None,
                false,
                true,
            ),
            Err(false) => return,
        };
        let state_ro = v.is_read_only(cx);
        let Some(b) = v.record.body.as_mut().filter(|b| b.table == tid && b.rec == rec) else { return };
        let ro_changed = b.target_read_only != target_locked || b.locked_encrypted != locked_enc;
        b.target_read_only = target_locked;
        b.locked_encrypted = locked_enc;
        let editor = b.editor.clone();
        if ro_changed {
            let ro = state_ro || target_locked || locked_enc;
            editor.update(cx, |e, cx| {
                e.locked = target_locked;
                if e.read_only != ro {
                    e.set_read_only(ro, cx);
                }
            });
        }
        if disk_xml != b.last_xml || ro_changed {
            b.last_xml = disk_xml;
            editor.update(cx, |e, cx| e.receive_external(&next_doc, cx));
        }
        return;
    }
    let disk_xml = v.state.read(cx).doc.get_record_body(tid, rec).map(str::to_string);
    if disk_xml == b.last_xml { return; }
    let editor = b.editor.clone();
    b.last_xml = disk_xml.clone();
    let next_doc = disk_xml.as_deref().map(parse_body_doc).unwrap_or_default();
    editor.update(cx, |e, cx| e.receive_external(&next_doc, cx));
}

pub(crate) fn ensure_body_mounted(v: &mut TableView, rec: RecId, window: &mut Window, cx: &mut Context<TableView>) {
    let cur = (v.table, rec);
    let mounted = v.record.body.as_ref().map(|b| (b.table, b.rec));
    if mounted == Some(cur) { return; }
    let (existing_xml, folder_page, folder_has_body) = {
        let st = v.state.read(cx);
        if st.doc.base.table(v.table).and_then(|t| t.record(rec)).is_none() { return; }
        (st.doc.get_record_body(v.table, rec).map(str::to_string), st.folder_page(rec), st.folder_row_has_body(rec))
    };
    let has_body = existing_xml.is_some() || (folder_page.is_some() && folder_has_body);
    if needs_external_body_mount(mounted, cur, has_body) {
        mount_body(v, rec, existing_xml, folder_page, false, window, cx);
    }
}

fn body_changed(v: &mut TableView, tid: TableId, rec: RecId, cx: &mut Context<TableView>) {
    let Some(b) = v.record.body.as_mut().filter(|b| b.table == tid && b.rec == rec) else { return };
    b.dirty = true;
    b.save = Some(cx.spawn(async move |this, cx| {
        cx.background_executor().timer(Duration::from_millis(400)).await;
        let _ = this.update(cx, |v, cx| { flush_body_for(v, tid, rec, cx); });
    }));
    cx.notify();
}

fn mount_body(v: &mut TableView, rec: RecId, initial_xml: Option<String>, folder_page: Option<PathBuf>, focus_now: bool, window: &mut Window, cx: &mut Context<TableView>) {
    let (doc, target_locked, locked_encrypted) = match (&folder_page, &initial_xml) {
        (Some(_), _) => match v.state.read(cx).read_folder_body_doc(rec) {
            Ok((d, locked)) => (d, locked, false),
            Err(true) => (
                crate::model::Document {
                    blocks: vec![crate::model::Block::text(pick("Encrypted document — unlock to view body", "已加密文档 — 请解锁后查看正文"))],
                    ..Default::default()
                },
                false,
                true,
            ),
            Err(false) => (crate::model::Document::default(), false, false),
        },
        (None, Some(xml)) => (parse_body_doc(xml), false, false),
        (None, None) => (crate::model::Document::default(), false, false),
    };
    let last_xml = if locked_encrypted { None } else if folder_page.is_some() { serialize_body_doc(&doc) } else { initial_xml };
    let doc_dir = folder_page.as_ref().and_then(|p| p.parent().map(Path::to_path_buf))
        .or_else(|| v.state.read(cx).path.parent().map(Path::to_path_buf));
    let folder_doc_id = folder_page.is_some().then(|| v.state.read(cx).folder_doc_id(rec)).flatten();
    let embed_self_path = folder_page.clone();
    let target_read_only = target_locked || locked_encrypted;
    let read_only = v.is_read_only(cx) || target_read_only;
    let first_block = doc.blocks.first().map(|b| b.id);
    let editor = cx.new(|cx| {
        let mut e = Editor::new(doc, crate::time::now(), Some(crate::store::PageWidth::Full), window, cx);
        if let Some(did) = folder_doc_id {
            e.doc_id = did;
        }
        e.doc_dir = doc_dir;
        e.set_embed_self_path(embed_self_path);
        e.cat_pinned = false;
        e.locked = target_locked;
        e.read_only = read_only;
        e.info = crate::store::InfoRow { hidden: true, ..Default::default() };
        e.restore_top = Some((1, 0.));
        if let Some(bid) = first_block {
            e.core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(bid, 0));
        }
        e
    });
    let tid = v.table;
    let sub = cx.subscribe_in(&editor, window, move |v, _, ev: &EditorEvent, window, cx| match ev {
        EditorEvent::Changed => body_changed(v, tid, rec, cx),
        EditorEvent::Save => { flush_body_for(v, tid, rec, cx); }
        EditorEvent::LockedEdit => {
            cx.emit(TableEvent::Toast(pick("Document is locked — unlock it before editing", "文档已锁定，请先解锁再编辑")));
        }
        EditorEvent::OpenDoc(id) | EditorEvent::OpenDocAt(id, _) => {
            flush_body_for(v, tid, rec, cx);
            cx.emit(TableEvent::OpenNote(id.clone()));
        }
        EditorEvent::Dismiss if flush_body_for(v, tid, rec, cx) => {
            window.focus(&v.focus, cx);
            cx.notify();
        }
        _ => {}
    });
    if focus_now {
        window.focus(&editor.focus_handle(cx), cx);
    }
    v.record.body = Some(InlineBody {
        table: tid,
        rec,
        folder_page,
        target_read_only,
        locked_encrypted,
        editor,
        dirty: false,
        last_xml,
        save: None,
        _sub: sub,
    });
}

fn activate_body(v: &mut TableView, rec: RecId, window: &mut Window, cx: &mut Context<TableView>) {
    commit(v, true, window, cx);
    if let Some(b) = v.record.body.as_ref().filter(|b| b.table == v.table && b.rec == rec) {
        let fh = b.editor.focus_handle(cx);
        window.focus(&fh, cx);
        cx.notify();
        return;
    }
    let (existing_xml, folder_page) = {
        let st = v.state.read(cx);
        (st.doc.get_record_body(v.table, rec).map(str::to_string), st.folder_page(rec))
    };
    mount_body(v, rec, existing_xml, folder_page, true, window, cx);
    cx.notify();
}

pub(crate) fn open(v: &mut TableView, rec: RecId, window: &mut Window, cx: &mut Context<TableView>) {
    if v.expanded == Some(rec) && v.record.body.as_ref().is_none_or(|b| b.table == v.table && b.rec == rec) {
        notes::close(v, cx);
        cx.notify();
        return;
    }
    v.commit_edit(true, window, cx);
    commit(v, true, window, cx);
    if !flush_body(v, cx) { return; }
    v.record.body = None;
    if v.record.input.is_none() {
        let input = cx.new(|cx| { let mut t = TextField::new("", cx); t.size = text_sm(); t.wrap = true; t });
        v.record._subs = vec![
            cx.subscribe_in(&input, window, |v, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => commit(v, true, window, cx),
                TextFieldEvent::Cancel => commit(v, false, window, cx),
                _ => cx.notify(),
            }),
            cx.on_focus_out(&input.focus_handle(cx), window, |v, _, window, cx| commit(v, true, window, cx)),
        ];
        v.record.input = Some(input);
    }
    v.record.menu = None;
    notes::close(v, cx);
    v.expanded = Some(rec);
    let (existing_xml, folder_page, folder_has_body) = {
        let st = v.state.read(cx);
        (st.doc.get_record_body(v.table, rec).map(str::to_string), st.folder_page(rec), st.folder_row_has_body(rec))
    };
    if existing_xml.is_some() || (folder_page.is_some() && folder_has_body) {
        mount_body(v, rec, existing_xml, folder_page, false, window, cx);
    }
    cx.notify();
}

pub(crate) fn close(v: &mut TableView, window: &mut Window, cx: &mut Context<TableView>) {
    commit(v, true, window, cx);
    if !flush_body(v, cx) { return; }
    v.record.body = None;
    notes::close(v, cx);
    v.record.menu = None;
    v.expanded = None;
    cx.notify();
}

fn begin(v: &mut TableView, cell: CellId, window: &mut Window, cx: &mut Context<TableView>) {
    commit(v, true, window, cx);
    let Some(input) = v.record.input.clone() else { return };
    let got = {
        let st = v.state.read(cx);
        st.doc.base.table(v.table).and_then(|t| Some((t, t.field(cell.1)?, t.record(cell.0)?)))
            .map(|(t, f, r)| (editors::edit_text(f, r.get(f.id)), t.primary().is_some_and(|p| p.id == f.id), f.ty == FieldType::Text))
    };
    let Some((text, title, long)) = got else { return };
    input.update(cx, |t, cx| {
        t.multiline = long && !title;
        (t.size, t.line_height) = if title { (20., 28.) } else { (text_sm(), 20.) };
        t.set_text(&text, cx);
    });
    window.focus(&input.focus_handle(cx), cx);
    v.record.editing = Some(cell);
    cx.notify();
}

fn commit(v: &mut TableView, save: bool, window: &mut Window, cx: &mut Context<TableView>) {
    let Some((rec, fid)) = v.record.editing.take() else { return };
    let Some(input) = v.record.input.clone() else { return };
    if save {
        let (text, tid) = (input.read(cx).text.clone(), v.table);
        v.edit(cx, |d| {
            let Some((new, old)) = d.base.table(tid).and_then(|t| Some((t.field(fid)?, t.record(rec)?))).map(|(f, r)| (field::parse(f, &text).normal(), r.get(fid).clone().normal())) else { return };
            if new != old { d.set_cells(tid, vec![(rec, fid, new)]); }
        });
    }
    if input.read(cx).is_focused(window) { window.focus(&v.focus, cx); }
    cx.notify();
}

fn activate(v: &mut TableView, cell: CellId, at: Point<Pixels>, window: &mut Window, cx: &mut Context<TableView>) {
    commit(v, true, window, cx);
    let Some(ty) = v.state.read(cx).doc.base.table(v.table).and_then(|t| t.field(cell.1)).map(|f| f.ty) else { return };
    if ty.computed() { return; }
    let under = point(at.x - px(16.), at.y + px(16.));
    match ty {
        FieldType::Checkbox => v.toggle_check(cell, cx),
        FieldType::SingleSelect | FieldType::MultiSelect | FieldType::Person => editors::open_select(v, cell, under, window, cx),
        FieldType::Date => editors::open_date(v, cell, under, cx),
        FieldType::Link => editors::open_links(v, cell, under, window, cx),
        FieldType::Attachment => v.open_popup(under, Popup::Files { rec: cell.0, field: cell.1 }, cx),
        FieldType::Note => notes::open_cell(v, cell, under, window, cx),
        FieldType::Rating => {}
        _ => begin(v, cell, window, cx),
    }
}

fn placeholder(ty: FieldType) -> &'static str {
    match ty {
        FieldType::SingleSelect | FieldType::MultiSelect => "请选择选项",
        FieldType::Person => "请选择人员",
        FieldType::Date => "请选择日期",
        FieldType::Link => "请选择记录",
        FieldType::Attachment => "添加附件",
        FieldType::Note => "新建笔记",
        _ if ty.computed() => "空",
        _ => "请输入",
    }
}

pub(crate) fn render(v: &TableView, base: &Base, t: &Table, view: &View, r: &Record, window: &mut Window, cx: &Context<TableView>) -> AnyElement {
    let rid = r.id;
    let modal = !v.full;
    let label_w = if modal { 240. } else { LABEL_W };
    let ui = &v.record;
    let place = v.order.get(&rid).copied();
    let id_at = |p: Option<usize>| p.and_then(|p| v.result.records.get(p)).and_then(|i| t.records.get(*i)).map(|r| r.id);
    let (prev, next) = (id_at(place.and_then(|p| p.checked_sub(1))), id_at(place.map(|p| p + 1)));
    let button = |id: &'static str, glyph: &'static str, on: bool| crate::design::Button::ghost(id).icon(glyph).disabled(!on);
    let nav = |id: &'static str, up: bool, to: Option<RecId>| {
        let glyph = icon("chevron-down", 16., crate::design::color::foreground());
        div().id(id).flex_none().size(px(crate::design::geo().tool_h)).rounded(px(crate::design::geo().button_r.min(10.))).flex().items_center().justify_center()
            .when(to.is_some(), |d| d.cursor_control().hover(|s| s.bg(crate::design::color::muted()))).when(to.is_none(), |d| d.opacity(0.5))
            .child(if up { glyph.with_transformation(Transformation::rotate(percentage(0.5))) } else { glyph })
            .on_click(cx.listener(move |v, _, window, cx| if let Some(to) = to { open(v, to, window, cx) }))
    };
    let folder_page = v.state.read(cx).folder_page(rid);
    let head = div().flex_none().h(px(if modal { 64. } else { 48. })).px(px(if modal { 24. } else { 12. })).flex().items_center().gap(px(4.))
        .child(nav("tb-rec-prev", true, prev))
        .child(nav("tb-rec-next", false, next))
        .when_some(place, |d, p| d.child(div().pl(px(4.)).text_size(px(12.)).text_color(Theme::text_placeholder()).child(format!("{}/{}", p + 1, v.result.records.len()))))
        .child(div().flex_1())
        .when_some(folder_page, |d, page| {
            d.child(button("tb-rec-open-page", "expand", true).tip(pick("Open Full Page", "整页打开"), None).on_click(cx.listener(move |v, _, window, cx| {
                commit(v, true, window, cx);
                flush_body(v, cx);
                cx.emit(TableEvent::OpenPage(page.clone()));
            })))
        })
        .child(button("tb-rec-more", "ellipsis", true).on_click(cx.listener(|v, ev: &ClickEvent, window, cx| {
            commit(v, true, window, cx);
            let p = ev.position();
            v.record.menu = Some(point(p.x - px(150.), p.y + px(18.)));
            cx.notify();
        })))
        .child(button("tb-rec-close", "x", true).on_click(cx.listener(|v, _, window, cx| close(v, window, cx))));

    let value_box = |id: ElementId, editing: bool, clickable: bool| div().id(id).flex_1().min_w_0().min_h(px(crate::design::geo().field_h)).px(px(8.)).py(px(6.)).flex().items_center().rounded(px(crate::design::geo().tool_r)).border_1()
        .border_color(if editing { Theme::primary() } else { transparent_black() })
        .when(clickable && !editing, |d| d.cursor_default().hover(|s| s.bg(Theme::fill_hover())));
    let input = |d: Stateful<Div>| d.children(ui.input.clone().map(|i| div().flex_1().min_w_0().child(i)));
    let empty = |text: &str| div().text_color(Theme::text_placeholder()).child(label(text));

    let primary = t.primary();
    let title = t.title(r);
    let title_cell = primary.map(|f| (rid, f.id));
    let title_editing = title_cell.is_some() && ui.editing == title_cell;
    let title_el = div().px(px(16.)).pt(px(if modal { 24. } else { 16. })).pb(px(if modal { 16. } else { 8. })).flex().text_size(px(if modal { 24. } else { 20. })).line_height(px(if modal { 32. } else { 28. })).font_weight(if modal { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
        .child(value_box("tb-rec-title".into(), title_editing, primary.is_some_and(|f| !f.ty.computed()))
            .map(|d| if title_editing { input(d) } else if title.is_empty() { d.child(empty("未命名记录")) } else { d.child(div().w_full().child(SharedString::from(title))) })
            .when_some(title_cell.filter(|_| !title_editing), |d, cell| d.on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| activate(v, cell, ev.position(), window, cx)))));

    let row = |f: &Field| {
        let (fid, val) = (f.id, r.get(f.id));
        let cell: CellId = (rid, fid);
        let editing = ui.editing == Some(cell);
        let content = match f.ty {
            _ if editing => None,
            FieldType::Checkbox => Some(checkbox(matches!(val, Value::Bool(true))).into_any_element()),
            FieldType::Rating => {
                let n = val.as_number().unwrap_or(0.);
                Some(div().flex().items_center().gap(px(2.)).children((1..=f.stars()).map(|s| div().id(("tb-rec-star", (fid as usize) << 4 | s as usize)).cursor_control()
                    .child(icon("star", 16., if (s as f64) <= n { star() } else { crate::design::color::border() }))
                    .on_click(cx.listener(move |v, _, window, cx| {
                        commit(v, true, window, cx);
                        let tid = v.table;
                        v.edit(cx, |d| d.set_cells(tid, vec![(rid, fid, if s as f64 == n { Value::Empty } else { Value::Number(s as f64) })]));
                    })))).into_any_element())
            }
            FieldType::Note if !val.is_empty() => Some(notes::row_value(v, cell, val)),
            _ if val.is_empty() => Some(empty(placeholder(f.ty)).into_any_element()),
            _ if f.ty.computed() => Some(div().w_full().opacity(0.7).child(value(base, f, val)).into_any_element()),
            FieldType::Progress => Some(div().w_full().max_w(px(260.)).child(value(base, f, val)).into_any_element()),
            _ => Some(value(base, f, val)),
        };
        div().w_full().px(px(16.)).flex().items_start().gap(px(8.))
            .child(div().flex_none().w(px(label_w)).h(px(36.)).pl(px(8.)).flex().items_center().gap(px(6.))
                .child(icon(field_glyph(f.ty), 15., Theme::icon()))
                .child(div().flex_1().min_w_0().text_color(Theme::text_caption()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(f.name.clone()))))
            .child(value_box(("tb-rec-val", fid).into(), editing, !f.ty.computed() && f.ty != FieldType::Rating)
                .map(|d| match content { Some(c) => d.child(c), None => input(d) })
                .when(!editing && !f.ty.computed(), |d| d.on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| activate(v, cell, ev.position(), window, cx)))))
    };

    let fields = t.ordered_fields(view);
    let (shown, hidden): (Vec<&Field>, Vec<&Field>) = fields.into_iter().skip(1).partition(|f| !view.opts.hidden.contains(&f.id));
    let mut list = div().w_full().flex().flex_col().gap(px(2.)).child(title_el);
    if !ui.props_collapsed {
        list = list.children(shown.into_iter().map(row));
        if !hidden.is_empty() {
            list = list.child(div().px(px(16.)).pt(px(8.)).flex().child(crate::design::Button::ghost("tb-rec-hidden").sized(crate::design::ButtonSize::Xs)
                .icon(if ui.show_hidden { "triangle-down" } else { "triangle-right" }).label({ let n = hidden.len(); crate::localized_count!(n, "{n} 个隐藏字段", "{n} hidden field", "{n} hidden fields") })
                .on_click(cx.listener(|v, _, _, cx| { v.record.show_hidden = !v.record.show_hidden; cx.notify(); }))));
            if ui.show_hidden { list = list.children(hidden.into_iter().map(row)); }
        }
        list = list
            .child(div().px(px(16.)).pt(px(8.)).flex().child(div().relative().child(v.anchor("tb-rec-add")).child(ghost_btn("tb-rec-add", "plus", label("新增字段")).sized(crate::design::ButtonSize::Sm)
                .on_click(cx.listener(|v, _: &ClickEvent, window, cx| {
                    commit(v, true, window, cx);
                    v.hang_popup("tb-rec-add", crate::design::Align::Start, |v, pos| menus::add_field(v, None, pos, window, cx));
                })))))
            .child(div().px(px(24.)).pt(px(12.)).pb(px(14.)).text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_placeholder())
                .child(format!("{} {}", label("创建于"), field::format_date(r.created, DateFmt::Dash, true)))
                .child(format!("{} {}", label("最后更新于"), field::format_date(r.modified, DateFmt::Dash, true))));
    }

    let active_body = ui.body.as_ref().filter(|b| b.table == t.id && b.rec == rid);
    let body_head = div().flex_none().h(px(32.)).px(px(if modal { 56. } else { 24. })).flex().items_center().justify_between()
        .child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(Theme::text_caption())
            .child(icon("file-text", 13., Theme::text_placeholder()))
            .child(ui_text(pick("Body", "正文"))))
        .child(crate::design::Button::ghost("tb-rec-props-toggle").sized(crate::design::ButtonSize::Xs)
            .icon(if ui.props_collapsed { "chevrons-up-down" } else { "chevrons-down-up" })
            .label(pick(if ui.props_collapsed { "Show properties" } else { "Hide properties" }, if ui.props_collapsed { "展开属性" } else { "收起属性" }))
            .on_click(cx.listener(|v, _, _, cx| { v.record.props_collapsed = !v.record.props_collapsed; cx.notify(); })));
    let body_content: AnyElement = match active_body {
        Some(b) => div().id("tb-rec-inline-editor").flex_1().min_h_0().w_full().overflow_hidden().child(b.editor.clone()).into_any_element(),
        None => div().id("tb-rec-inline-placeholder").flex_1().min_h(px(160.)).w_full().px(px(if modal { 56. } else { 24. })).py(px(12.))
            .cursor(CursorStyle::IBeam).hover(|s| s.bg(Theme::fill_hover().opacity(0.35)))
            .text_size(px(text_sm())).text_color(Theme::text_placeholder())
            .child(ui_text(pick("Write something...", "写点内容…")))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, window, cx| {
                cx.stop_propagation();
                activate_body(v, rid, window, cx);
            }))
            .into_any_element(),
    };
    let inline_body = div().id("tb-rec-inline-wrap").flex_1().min_h(px(120.)).w_full().flex().flex_col().overflow_hidden()
        .child(body_head)
        .child(body_content);
    let props_box = div().id("tb-rec-body").flex_none().when(!ui.props_collapsed, |d| d.max_h(px(if modal { 340. } else { 320. })))
        .overflow_y_scroll().track_scroll(&crate::design::scroll::handle("tb-rec-body"))
        .when(modal, |d| d.px(px(40.)))
        .child(list)
        .child(crate::design::scroll::bar_corners("tb-rec-body", &crate::design::scroll::handle("tb-rec-body"), 0., if modal { crate::design::geo().dialog_r } else { crate::design::scroll::WINDOW_R }));

    let menu = ui.menu.map(|pos| deferred(anchored().position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(
        crate::design::Popover::new("tb-rec-menu").occlude().w(px(crate::design::menu_w::SM)).py(px(4.)).on_mouse_down_out(cx.listener(|v, _, _, cx| { v.record.menu = None; cx.notify(); }))
            .child(menu_item("tb-rec-dup", "copy", label("创建副本"), false).on_click(cx.listener(move |v, _, _, cx| {
                v.record.menu = None;
                flush_body(v, cx);
                let tid = v.table;
                v.edit(cx, |d| d.duplicate_records(tid, &[rid]));
            })))
            .child(menu_item("tb-rec-del", "bin", label("删除记录"), true).on_click(cx.listener(move |v, _, window, cx| {
                commit(v, true, window, cx);
                v.record.menu = None;
                notes::remove_records(v, vec![rid], window, cx);
            }))))).with_priority(5));

    if modal {
        let vp = window.viewport_size();
        let (w, h) = ((f32::from(vp.width) * 0.86).min(1200.), (f32::from(vp.height) * 0.86).min(900.));
        return deferred(anchored().position(point(px(0.), px(0.))).child(
            crate::design::scrim().id("tb-record-scrim").occlude().relative().w(vp.width).h(vp.height)
                .on_mouse_down(MouseButton::Left, cx.listener(|v, _, window, cx| close(v, window, cx)))
                .child(crate::design::Dialog::new("tb-record").w(px(w)).h(px(h)).p_0().gap_0().overflow_hidden().text_size(px(text_sm()))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(head)
                    .child(crate::design::Separator::new())
                    .child(div().flex_1().min_h_0().w_full().flex().flex_col().overflow_hidden()
                        .child(props_box)
                        .child(crate::design::Separator::new())
                        .child(inline_body))
                    .children(menu)))).with_priority(4).into_any_element();
    }
    let panel = div().id("tb-record").relative().flex_none().w(px(notes::panel_w(v))).h_full().flex().flex_col().bg(Theme::bg_body()).border_l_1().border_color(line());
    if let Some(note) = notes::pane(v, rid, cx) { return panel.child(note).child(notes::grip(v, cx)).into_any_element(); }
    panel
        .child(head)
        .child(crate::design::Separator::new())
        .child(div().flex_1().min_h_0().w_full().flex().flex_col().overflow_hidden()
            .child(props_box)
            .child(crate::design::Separator::new())
            .child(inline_body))
        .child(notes::grip(v, cx))
        .children(menu)
        .into_any_element()
}

fn value(base: &Base, f: &Field, v: &Value) -> AnyElement {
    match v {
        Value::Bool(b) => checkbox(*b).into_any_element(),
        Value::Number(n) if !matches!(f.ty, FieldType::Rating | FieldType::Progress) => div().w_full().line_height(px(20.)).child(ui_text(field::format_number(*n, f))).into_any_element(),
        _ => cell::value_view(base, f, v, true),
    }
}

#[cfg(test)]
mod tests {
    use super::{needs_external_body_mount, should_persist_body};

    #[core::prelude::v1::test]
    fn lazy_body_persistence_skips_unchanged_and_blank_noops() {
        assert!(!should_persist_body(&None, &None));
        assert!(should_persist_body(&None, &Some("<title></title><p>Hello</p>".into())));
        assert!(!should_persist_body(&Some("<title></title><p>Hello</p>".into()), &Some("<title></title><p>Hello</p>".into())));
        assert!(should_persist_body(&Some("<title></title><p>Hello</p>".into()), &None));
    }

    #[core::prelude::v1::test]
    fn external_body_mount_activates_only_when_unmounted_or_switched_and_non_empty() {
        assert!(!needs_external_body_mount(None, (1, 10), false));
        assert!(needs_external_body_mount(None, (1, 10), true));
        assert!(!needs_external_body_mount(Some((1, 10)), (1, 10), true));
        assert!(!needs_external_body_mount(Some((1, 10)), (1, 10), false));
        assert!(needs_external_body_mount(Some((1, 9)), (1, 10), true));
        assert!(needs_external_body_mount(Some((2, 10)), (1, 10), true));
    }
}
