use super::style::*;
use super::*;
use crate::editor::view::{Editor, EditorEvent};
use crate::shared_store::SharedStore;
use crate::ui::ui_text;

fn label(s: &str) -> String { crate::settings::label(s) }

#[derive(Clone)]
pub(crate) struct NoteInfo {
    pub id: String,
    pub title: String,
    pub empty: bool,
}

#[derive(Clone)]
pub(crate) struct Place { top: PathBuf, key: String, rel: String, table_parent: Option<String>, notes: String, parent: Option<String> }

fn notes_word() -> &'static str { crate::settings::tr("笔记", "Notes") }

fn notes_dir(rel: &str) -> String {
    let (dir, file) = rel.rsplit_once('/').unwrap_or(("", rel));
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    if dir.rsplit('/').next() == Some(stem) { return dir.to_string() }
    let name = format!("{stem} · {}", notes_word());
    if dir.is_empty() { name } else { format!("{dir}/{name}") }
}

pub(crate) struct OpenNote {
    pub cell: CellId,
    pub id: String,
    pub editor: Entity<Editor>,
    dirty: bool,
    save: Option<Task<()>>,
    _sub: Subscription,
}

thread_local! {
    static OPEN: std::cell::RefCell<Vec<(String, WeakEntity<Editor>)>> = Default::default();
}

pub(crate) fn editors(id: &str, but: Option<&Entity<Editor>>) -> Vec<Entity<Editor>> {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        o.retain(|(_, e)| e.upgrade().is_some());
        o.iter().filter(|(i, _)| i == id).filter_map(|(_, e)| e.upgrade()).filter(|e| Some(e) != but).collect()
    })
}

pub(crate) struct Ask {
    records: Vec<RecId>,
    fields: Vec<FieldId>,
    notes: Vec<(String, String)>,
}

#[derive(Default)]
pub(crate) struct NotesUi {
    index: Rc<HashMap<String, NoteInfo>>,
    place: Option<Place>,
    ids: HashMap<CellId, String>,
    mine: HashMap<String, String>,
    gone: HashSet<String>,
    pub open: Option<OpenNote>,
    pub ask: Option<Ask>,
    pub width: Option<f32>,
    pub grip: Option<(f32, f32)>,
}

impl NotesUi {
    pub fn unseen(&self) -> bool { self.place.is_none() && self.index.is_empty() }
    pub fn has_dirty_note(&self) -> bool { self.open.as_ref().is_some_and(|o| o.dirty) }
}

fn store(cx: &App) -> Option<SharedStore> { cx.has_global::<SharedStore>().then(|| cx.global::<SharedStore>().clone()) }

fn slashed(p: &Path) -> String { p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/") }

fn place(v: &TableView, cx: &App) -> Option<Place> {
    if !v.standalone { return None; }
    let st = v.state.read(cx);
    if st.read_only { return None; }
    let store = store(cx)?;
    let key = store.folder_of_path(&st.path)?;
    let top = store.top_path(&key)?;
    let rel = slashed(st.path.strip_prefix(&top).ok()?);
    if rel.split('/').any(|p| p.starts_with('.')) { return None; }
    let table_parent = store.listed(|tops| tops.iter().flat_map(|r| &r.1).find(|e| e.meta.rel == rel && e.meta.folder.is_none()).and_then(|e| e.meta.parent.clone()));
    let suffix = format!(" · {}", notes_word());
    let own_dir = |n: &str| n.rsplit_once('/').map(|(d, _)| d.to_string()).filter(|d| d.ends_with(&suffix));
    let in_cells = || st.doc.base.table(v.table).and_then(|t| t.fields.iter().filter(|f| f.ty == FieldType::Note)
        .find_map(|f| t.records.iter().find_map(|r| match r.get(f.id) { Value::Text(href) => field::note_rel(&rel, href).and_then(|n| own_dir(&n)), _ => None })));
    let notes = v.notes.mine.values().find_map(|n| own_dir(n)).or_else(in_cells).unwrap_or_else(|| notes_dir(&rel));
    let parent = store.listed(|tops| tops.iter().filter(|r| r.0 == key).flat_map(|r| &r.1).find(|e| e.meta.folder.is_some() && e.meta.rel == notes).map(|e| e.id.clone()));
    Some(Place { top, key, rel, table_parent, notes, parent })
}

pub(crate) fn ensure_folder(v: &mut TableView, cx: &mut Context<TableView>) -> Option<Place> {
    let mut h = place(v, cx)?;
    if h.parent.is_some() { return Some(h) }
    let mut store = store(cx)?;
    let name = h.notes.rsplit('/').next().unwrap_or(&h.notes).to_string();
    let parent = h.table_parent.clone().unwrap_or_else(|| crate::shared_store::top_row(&h.key));
    match store.create_folder(&name, Some(&parent)) {
        Ok(id) => {
            h.parent = Some(id.clone());
            if let Some(path) = store.file_path(&id) && let Ok(rel) = path.strip_prefix(&h.top) { h.notes = slashed(rel); }
            cx.emit(TableEvent::LibraryChanged);
        }
        Err(e) => { log::error!("笔记文件夹没能建立: {e:#}"); return None; }
    }
    v.notes.place = Some(h.clone());
    Some(h)
}

pub(crate) fn allowed(v: &TableView, cx: &App) -> bool { place(v, cx).is_some() }

pub(crate) fn refresh(v: &mut TableView, cx: &mut Context<TableView>) {
    let Some(h) = place(v, cx) else { v.notes.place = None; return };
    let Some(store) = store(cx) else { return };
    let key = store.folder_of_path(&h.top.join(&h.rel));
    let mut index = HashMap::new();
    store.listed(|tops| {
        for e in tops.iter().filter(|r| Some(&r.0) == key.as_ref()).flat_map(|r| &r.1) {
            if e.meta.folder.is_some() || e.meta.local() || e.meta.kind != crate::store::DocKind::Doc || e.meta.rel.is_empty() { continue; }
            index.insert(e.meta.rel.clone(), NoteInfo { id: e.id.clone(), title: e.title.clone(), empty: e.body.trim().is_empty() });
        }
    });
    if let Some(o) = &v.notes.open {
        let doc = &o.editor.read(cx).core.doc;
        if let Some(n) = index.values_mut().find(|n| n.id == o.id) { n.title = doc.title.text.clone(); n.empty = doc.plain_text().trim().is_empty(); }
    }
    let changed = index.len() != v.notes.index.len() || index.iter().any(|(k, n)| v.notes.index.get(k).is_none_or(|o| o.id != n.id || o.title != n.title || o.empty != n.empty));
    let by_id: HashMap<&str, &str> = index.iter().map(|(rel, n)| (n.id.as_str(), rel.as_str())).collect();
    for (id, rel) in v.notes.mine.iter_mut() { if let Some(now) = by_id.get(id.as_str()).filter(|now| **now != rel.as_str()) { *rel = now.to_string(); } }
    let tid = v.table;
    let mut moved = vec![];
    let mut ids = HashMap::new();
    if let Some(t) = v.state.read(cx).doc.base.table(tid) {
        for f in t.fields.iter().filter(|f| f.ty == FieldType::Note) {
            for r in &t.records {
                let Value::Text(href) = r.get(f.id) else { continue };
                let cell = (r.id, f.id);
                let at = field::note_rel(&h.rel, href);
                match at.as_deref().and_then(|rel| index.get(rel)) {
                    Some(n) => { ids.insert(cell, n.id.clone()); }
                    None => if let Some(rel) = v.notes.ids.get(&cell).and_then(|id| by_id.get(id.as_str()).map(|rel| (id, *rel))) {
                        ids.insert(cell, rel.0.clone());
                        moved.push((r.id, f.id, Value::Text(field::note_href(&h.rel, rel.1))));
                    },
                }
            }
        }
    }
    v.notes.ids = ids;
    v.notes.place = Some(h);
    if changed { v.notes.index = Rc::new(index); cx.notify(); }
    if !moved.is_empty() { v.edit(cx, |d| d.set_cells(tid, moved)); }
}

pub(crate) fn info<'a>(v: &'a TableView, href: &str) -> Option<&'a NoteInfo> {
    let h = v.notes.place.as_ref()?;
    v.notes.index.get(&field::note_rel(&h.rel, href)?)
}

fn title_of(n: &NoteInfo) -> String { if n.title.trim().is_empty() { label("未命名文档") } else { n.title.clone() } }

pub(crate) fn cell_view(v: &TableView, href: &str) -> AnyElement {
    let row = div().w_full().flex().items_center().gap(px(6.)).overflow_hidden().line_height(px(20.));
    match info(v, href) {
        Some(n) => row.child(icon("doc", 14., Theme::icon()))
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title_of(n))))
            .when(n.empty, |d| d.child(div().flex_none().text_color(Theme::text_placeholder()).child(label("空笔记"))))
            .into_any_element(),
        None => row.child(icon("doc", 14., Theme::danger().opacity(0.6)))
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(Theme::danger().opacity(0.7)).child(label("找不到笔记")))
            .into_any_element(),
    }
}

pub(crate) fn typing(v: &TableView, window: &Window, cx: &App) -> bool {
    v.notes.open.as_ref().is_some_and(|o| o.editor.read(cx).focus.contains_focused(window, cx))
}

pub(crate) fn open_cell(v: &mut TableView, cell: CellId, at: Point<Pixels>, window: &mut Window, cx: &mut Context<TableView>) {
    refresh(v, cx);
    if v.notes.place.is_none() { return }
    let Some(val) = v.state.read(cx).doc.base.table(v.table).and_then(|t| Some(t.record(cell.0)?.get(cell.1).clone())) else { return };
    let Value::Text(href) = &val else { return open_pick(v, cell, at, true, window, cx) };
    let id = info(v, href).map(|n| n.id.clone());
    record::open(v, cell.0, window, cx);
    match id {
        Some(id) => show(v, cell, &id, window, cx),
        None => { close(v, cx); open_pick(v, cell, at, false, window, cx); }
    }
}

fn create(v: &mut TableView, cell: CellId, window: &mut Window, cx: &mut Context<TableView>) {
    v.close_popup(window, cx);
    let got = v.state.read(cx).doc.base.table(v.table).and_then(|t| { let r = t.record(cell.0)?; matches!(r.get(cell.1), Value::Empty).then(|| t.title(r)) });
    let Some(title) = got else { return };
    let Some(h) = ensure_folder(v, cx) else { return };
    let Some(id) = make(v, &h, cell, &title, cx) else { return };
    record::open(v, cell.0, window, cx);
    show(v, cell, &id, window, cx);
}

fn make(v: &mut TableView, h: &Place, cell: CellId, title: &str, cx: &mut Context<TableView>) -> Option<String> {
    let mut store = store(cx)?;
    let mut doc = crate::model::Document::default();
    let title = title.trim();
    doc.title = crate::model::RichText::plain(if title.is_empty() { label("未命名文档") } else { title.to_string() });
    let made = store.create_from_in(&doc, h.parent.as_deref()).and_then(|id| {
        let path = store.file_path(&id).ok_or_else(|| anyhow::anyhow!("no file"))?;
        Ok((id, slashed(path.strip_prefix(&h.top)?)))
    });
    let (id, rel) = match made {
        Ok(m) => m,
        Err(e) => { log::error!("笔记没能建立: {e:#}"); return None; }
    };
    let tid = v.table;
    v.edit(cx, |d| d.set_cells(tid, vec![(cell.0, cell.1, Value::Text(field::note_href(&h.rel, &rel)))]));
    v.notes.mine.insert(id.clone(), rel.clone());
    v.notes.ids.insert(cell, id.clone());
    let mut index = (*v.notes.index).clone();
    index.insert(rel, NoteInfo { id: id.clone(), title: doc.title.text.clone(), empty: true });
    v.notes.index = Rc::new(index);
    cx.emit(TableEvent::LibraryChanged);
    Some(id)
}

fn show(v: &mut TableView, cell: CellId, id: &str, window: &mut Window, cx: &mut Context<TableView>) {
    if v.notes.open.as_ref().is_some_and(|o| o.cell == cell && o.id == id) { return; }
    close(v, cx);
    let Some(store) = store(cx) else { return };
    let peer = crate::app::Workspace::showing(id, cx).into_iter().map(|(_, e)| e).chain(editors(id, None)).next();
    let doc = match store.load_for_edit(id, peer.is_some()) {
        Ok(d) => d,
        Err(e) => { log::error!("笔记打不开 {id}: {e:#}"); return; }
    };
    let meta = store.listed(|tops| tops.iter().flat_map(|r| &r.1).find(|e| e.id == id).map(|e| e.meta.clone()));
    let file_path = store.file_path(id);
    let doc_dir = file_path.as_ref().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    let locked = store.is_locked(id);
    let read_only = locked || meta.as_ref().is_some_and(|m| m.read_only_file() || m.reading);
    let doc_id = id.to_string();
    let editor = cx.new(|cx| {
        let mut e = Editor::new(doc, meta.as_ref().map_or_else(crate::time::now, |m| m.modified), Default::default(), window, cx);
        if let Some(m) = &meta { e.created = m.created; }
        e.doc_id = doc_id;
        e.doc_dir = doc_dir;
        e.set_embed_self_path(file_path);
        e.cat_pinned = false;
        e.locked = locked;
        e.read_only = read_only;
        e
    });
    if let Some(p) = peer { let core = p.read(cx).core.clone(); editor.update(cx, |e, cx| e.receive_document(&core, cx)); }
    OPEN.with(|o| o.borrow_mut().push((id.to_string(), editor.downgrade())));
    let sub = cx.subscribe_in(&editor, window, |v, _, ev: &EditorEvent, window, cx| match ev {
        EditorEvent::Changed => changed(v, cx),
        EditorEvent::Save => save(v, cx),
        EditorEvent::LockedEdit => {
            cx.emit(TableEvent::Toast(
                crate::settings::tr("文档已锁定，请先解锁再编辑", "Document is locked — unlock it before editing"),
            ));
        }
        EditorEvent::OpenDoc(id) | EditorEvent::OpenDocAt(id, _) => { save(v, cx); cx.emit(TableEvent::OpenNote(id.clone())); }
        EditorEvent::Dismiss => { save(v, cx); v.close_record(window, cx); }
        _ => {}
    });
    v.notes.open = Some(OpenNote { cell, id: id.to_string(), editor, dirty: false, save: None, _sub: sub });
    cx.notify();
}

fn changed(v: &mut TableView, cx: &mut Context<TableView>) {
    let Some(o) = v.notes.open.as_mut() else { return };
    o.dirty = true;
    let (id, core) = (o.id.clone(), o.editor.read(cx).core.clone());
    crate::app::Workspace::mirror_note(&id, &core, cx);
    for e in editors(&id, Some(&o.editor)) { e.update(cx, |e, cx| e.receive_document(&core, cx)); }
    o.save = Some(cx.spawn(async move |this, cx| {
        cx.background_executor().timer(Duration::from_millis(800)).await;
        let _ = this.update(cx, save);
    }));
    cx.notify();
}

pub(crate) fn save(v: &mut TableView, cx: &mut Context<TableView>) {
    record::flush_body(v, cx);
    let Some(o) = v.notes.open.as_mut().filter(|o| o.dirty) else { return };
    o.save = None;
    let (id, cell, editor) = (o.id.clone(), o.cell, o.editor.clone());
    let Some(store) = store(cx) else { return };
    let doc = editor.read(cx).core.committed_doc().into_owned();
    match store.with(Some(&id), |s| s.save_editor(&id, &doc)) {
        Ok(meta) => {
            if let Some(o) = v.notes.open.as_mut() { o.dirty = false; }
            if let Ok(Some(m)) = store.with(Some(&id), |s| Ok(s.take_outside_merge(&id))) { editor.update(cx, |e, cx| e.receive_external(&m.doc, cx)); }
            editor.update(cx, |e, _| e.modified = meta.modified);
            if let Some(h) = v.notes.place.clone() {
                let mut index = (*v.notes.index).clone();
                index.retain(|_, n| n.id != id);
                index.insert(meta.rel.clone(), NoteInfo { id: id.clone(), title: doc.title.text.clone(), empty: doc.plain_text().trim().is_empty() });
                v.notes.index = Rc::new(index);
                if let Some(rel) = v.notes.mine.get_mut(&id) { *rel = meta.rel.clone(); }
                let (tid, href) = (v.table, field::note_href(&h.rel, &meta.rel));
                let stale = v.state.read(cx).doc.base.table(tid).and_then(|t| t.record(cell.0)).is_some_and(|r| matches!(r.get(cell.1), Value::Text(old) if *old != href));
                if stale { v.edit(cx, |d| d.set_cells(tid, vec![(cell.0, cell.1, Value::Text(href))])); }
            }
            let enc = store.is_encrypted(&id);
            let body: std::sync::Arc<str> = if enc { std::sync::Arc::from("") } else { doc.plain_text().into() };
            let saved = NoteSaved { id, title: doc.title.text.clone(), icon: doc.icon.clone(), body, meta };
            store.update_listed(&saved.id, |e| { (e.title, e.icon, e.body) = (saved.title.clone(), saved.icon.clone(), saved.body.clone()); e.meta.rel = saved.meta.rel.clone(); e.meta.modified = saved.meta.modified; });
            cx.emit(TableEvent::NoteSaved(Box::new(saved)));
        }
        Err(e) => {
            log::error!("笔记保存失败 {id}: {e:#}");
            cx.emit(TableEvent::Toast(crate::settings::text("保存失败")));
        }
    }
    cx.notify();
}

pub(crate) fn close(v: &mut TableView, cx: &mut Context<TableView>) {
    save(v, cx);
    if let Some(o) = v.notes.open.take() {
        let id = o.id.clone();
        let ed = o.editor.clone();
        cx.defer(move |cx| {
            let shown = !crate::app::Workspace::showing(&id, cx).is_empty() || !editors(&id, Some(&ed)).is_empty();
            if !shown && let Some(store) = store(cx) { store.forget_loaded(&id); }
        });
        cx.notify();
    }
}

pub(crate) fn has_locked_encrypted(v: &TableView, store: &crate::shared_store::SharedStore) -> bool {
    v.notes
        .open
        .as_ref()
        .is_some_and(|o| store.is_encrypted(&o.id) && !store.is_unlocked(&o.id))
}

pub(crate) fn close_if_locked_encrypted(v: &mut TableView, cx: &mut Context<TableView>) {
    let Some(st) = store(cx) else { return };
    let should_close = v
        .notes
        .open
        .as_ref()
        .is_some_and(|o| st.is_encrypted(&o.id) && !st.is_unlocked(&o.id));
    if !should_close {
        return;
    }
    if let Some(o) = v.notes.open.take() {
        st.forget_loaded(&o.id);
        cx.notify();
    }
}

fn open_full(v: &mut TableView, id: String, cx: &mut Context<TableView>) {
    save(v, cx);
    cx.emit(TableEvent::OpenNote(id));
}

pub(crate) fn open_pick(v: &mut TableView, cell: CellId, pos: Point<Pixels>, new: bool, window: &mut Window, cx: &mut Context<TableView>) {
    refresh(v, cx);
    v.aux.update(cx, |t, cx| { t.size = text_sm(); t.line_height = 20.; t.set_placeholder(label("搜索笔记"), cx); t.set_text("", cx); });
    window.focus(&v.aux.focus_handle(cx), cx);
    v.rename = None;
    v.open_popup(pos, Popup::NotePick { rec: cell.0, field: cell.1, new }, cx);
}

#[derive(Clone, PartialEq, Debug)]
enum Choice { New, Note(String) }

fn choices(index: &HashMap<String, NoteInfo>, query: &str, new: bool) -> Vec<Choice> {
    let query = query.trim().to_lowercase();
    let mut notes: Vec<(&String, &NoteInfo)> = index.iter().filter(|(_, n)| query.is_empty() || (n.title.to_lowercase().contains(&query) || fdl_core::spell::matches(&n.title, &query))).collect();
    notes.sort_by(|a, b| field::text_cmp(&a.1.title, &b.1.title).then(a.0.cmp(b.0)));
    new.then_some(Choice::New).into_iter().chain(notes.into_iter().take(200).map(|(rel, _)| Choice::Note(rel.clone()))).collect()
}

fn first<'a>(rows: &'a [Choice], query: &str) -> Option<&'a Choice> {
    let typed = !query.trim().is_empty();
    rows.iter().find(|c| typed == matches!(c, Choice::Note(_)))
}

fn take(v: &mut TableView, cell: CellId, c: Choice, window: &mut Window, cx: &mut Context<TableView>) {
    let rel = match c { Choice::New => return create(v, cell, window, cx), Choice::Note(rel) => rel };
    let (Some(h), Some(id)) = (v.notes.place.clone(), v.notes.index.get(&rel).map(|n| n.id.clone())) else { return };
    let tid = v.table;
    v.edit(cx, |d| d.set_cells(tid, vec![(cell.0, cell.1, Value::Text(field::note_href(&h.rel, &rel)))]));
    v.notes.ids.insert(cell, id.clone());
    v.close_popup(window, cx);
    if v.expanded == Some(cell.0) { show(v, cell, &id, window, cx); }
}

pub(crate) fn pick_first(v: &mut TableView, cell: CellId, new: bool, window: &mut Window, cx: &mut Context<TableView>) {
    let query = v.aux.read(cx).query().into_owned();
    let rows = choices(&v.notes.index, &query, new);
    if let Some(c) = first(&rows, &query).cloned() { take(v, cell, c, window, cx); }
}

pub(crate) fn pick_popup(v: &TableView, rec: RecId, fid: FieldId, new: bool, cx: &Context<TableView>) -> AnyElement {
    let query = v.aux.read(cx).query().into_owned();
    let rows = choices(&v.notes.index, &query, new);
    let hit = first(&rows, &query).cloned();
    let mut list = crate::design::scroll::make_room(div().id("tb-note-list").max_h(px(320.)).overflow_y_scroll().track_scroll(&crate::design::scroll::handle("tb-note-list")).flex().flex_col(), "tb-note-list", crate::design::menu::PAD);
    let none = !rows.iter().any(|c| matches!(c, Choice::Note(_)));
    for (i, c) in rows.into_iter().enumerate() {
        let on = hit.as_ref() == Some(&c);
        let row = match &c {
            Choice::New => list_row("tb-note-new").icon("plus").label(label("新建笔记")),
            Choice::Note(rel) => {
                let Some(n) = v.notes.index.get(rel) else { continue };
                let place = rel.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
                list_row(("tb-note", i))
                    .child(icon("doc", 14., Theme::icon()))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title_of(n))))
                    .when(!place.is_empty(), |d| d.child(div().flex_none().max_w(px(120.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(Theme::text_placeholder()).child(ui_text(place.clone()))))
            }
        };
        list = list.child(row.selected(on).on_click(cx.listener(move |v, _, window, cx| take(v, (rec, fid), c.clone(), window, cx))));
    }
    if none { list = list.child(div().px(px(12.)).py(px(10.)).text_color(Theme::text_placeholder()).child(label("没有笔记"))); }
    crate::design::Popover::new("tb-note-pick").occlude().w(px(320.)).py(px(6.))
        .on_mouse_down_out(cx.listener(|v, _, window, cx| v.close_popup(window, cx)))
        .when(!new, |d| d.child(div().px(px(12.)).pb(px(6.)).text_size(px(12.)).text_color(Theme::text_caption()).child(label("指向已有笔记"))))
        .child(div().px(px(8.)).pb(px(6.)).child(input_box("tb-note-search").child(icon("search", 14., Theme::text_placeholder())).gap(px(6.)).child(div().flex_1().child(v.aux.clone()))))
        .child(list.child(crate::design::scroll::bar("tb-note-list", &crate::design::scroll::handle("tb-note-list"), 0.)))
        .into_any_element()
}

pub(crate) fn panel_w(v: &TableView) -> f32 { v.notes.width.unwrap_or(RECORD_W) }

pub(crate) fn grip(v: &TableView, cx: &Context<TableView>) -> impl IntoElement {
    let w = panel_w(v);
    let dragging = v.notes.grip.is_some();
    div().id("tb-rec-grip").absolute().top_0().bottom_0().left(px(-3.)).w(px(6.)).cursor(CursorStyle::ResizeLeftRight).group("tb-rec-grip")
        .child(div().mx_auto().w(px(2.)).h_full().when(dragging, |d| d.bg(Theme::primary())).when(!dragging, |d| d.group_hover("tb-rec-grip", |s| s.bg(Theme::primary()))))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            if ev.click_count >= 2 { v.notes.width = None; } else { v.notes.grip = Some((f32::from(ev.position.x), w)); }
            cx.notify();
        }))
        .when(dragging, |d| {
            let (a, b) = (cx.weak_entity(), cx.weak_entity());
            d.child(canvas(|_, _, _| {}, move |_, _, window, _| {
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| if phase == DispatchPhase::Capture {
                    let _ = a.update(cx, |v, cx| {
                        let Some((x0, w0)) = v.notes.grip else { return };
                        let max = (f32::from(window.viewport_size().width) - 360.).max(RECORD_W);
                        v.notes.width = Some((w0 + x0 - f32::from(ev.position.x)).clamp(360., max));
                        cx.notify();
                    });
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| if phase == DispatchPhase::Capture { let _ = b.update(cx, |v, cx| { v.notes.grip = None; cx.notify(); }); });
            }).absolute().size_0())
        })
}

pub(crate) fn row_value(v: &TableView, cell: CellId, val: &Value) -> AnyElement {
    match val {
        Value::Text(href) => {
            let open = v.notes.open.as_ref().is_some_and(|o| o.cell == cell);
            div().w_full().flex().items_center().gap(px(6.)).child(div().flex_1().min_w_0().child(cell_view(v, href)))
                .when(open, |d| d.child(icon("chevron-down", 13., Theme::icon())))
                .into_any_element()
        }
        _ => div().text_color(Theme::text_placeholder()).child(label("新建笔记")).into_any_element(),
    }
}

pub(crate) fn pane(v: &TableView, rec: RecId, cx: &Context<TableView>) -> Option<AnyElement> {
    let o = v.notes.open.as_ref().filter(|o| o.cell.0 == rec)?;
    let (cell, id) = (o.cell, o.id.clone());
    let table = v.state.read(cx).doc.base.table(v.table).map(|t| t.name.clone()).unwrap_or_default();
    let title = crate::settings::display_title(&o.editor.read(cx).core.doc.title.text);
    let seg = crate::ui::header_icon;
    use crate::ui::TipExt;
    let sep = || div().mx(px(3.)).flex_none().child(icon("chevron-right", 12., Theme::icon()));
    let crumbs = div().h(px(20.)).min_w_0().overflow_hidden().flex().items_center().text_size(px(13.)).line_height(px(20.))
        .child(div().id("tb-note-crumb").flex_none().max_w(px(200.)).px(px(4.)).rounded(px(4.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
            .text_color(Theme::text_caption()).cursor_control().hover(|s| s.text_color(crate::theme::Theme::primary_500())).child(ui_text(table))
            .on_click(cx.listener(|v, _, window, cx| record::close(v, window, cx))))
        .child(sep())
        .child(div().min_w_0().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(title)));
    let actions = div().flex_none().h(px(crate::app::HEADER_ACTIONS_H)).flex().items_center().gap(px(4.))
        .child(seg("tb-note-point", "link").tip(&label("指向已有笔记"), None).on_click(cx.listener(move |v, ev: &ClickEvent, window, cx| {
            let p = ev.position();
            open_pick(v, cell, point(p.x - px(280.), p.y + px(18.)), false, window, cx);
        })))
        .child(seg("tb-note-full", "expand").tip(&label("整页打开"), None).on_click(cx.listener(move |v, _, _, cx| open_full(v, id.clone(), cx))))
        .child(seg("tb-rec-close", "x").tip(&label("关闭"), None).on_click(cx.listener(|v, _, window, cx| record::close(v, window, cx))));
    let head = div().id("tb-note-head").flex_none().h(px(crate::app::HEADER_H)).pl(px(18.)).pr(px(crate::ui::header_right_inset())).flex().items_center()
        .child(crumbs).child(div().flex_1().min_w(px(16.))).child(actions);
    Some(div().flex_1().min_h_0().flex().flex_col()
        .child(head)
        .child(div().id("tb-note-editor").flex_1().min_h_0().overflow_hidden().child(o.editor.clone()))
        .into_any_element())
}

fn owned(v: &TableView, records: &[RecId], fields: &[FieldId], cx: &App) -> Vec<(String, String)> {
    let Some(h) = v.notes.place.as_ref() else { return vec![] };
    let dir = h.notes.as_str();
    let st = v.state.read(cx);
    let Some(t) = st.doc.base.table(v.table) else { return vec![] };
    let mut out: Vec<(String, String)> = vec![];
    for f in t.fields.iter().filter(|f| f.ty == FieldType::Note && (fields.is_empty() || fields.contains(&f.id))) {
        for r in t.records.iter().filter(|r| records.is_empty() || records.contains(&r.id)) {
            let Value::Text(href) = r.get(f.id) else { continue };
            let Some(rel) = field::note_rel(&h.rel, href) else { continue };
            if rel.rsplit_once('/').map_or("", |(d, _)| d) != dir { continue; }
            if let Some(n) = v.notes.index.get(&rel) && !out.iter().any(|o| o.0 == n.id) { out.push((n.id.clone(), title_of(n))); }
        }
    }
    out
}

pub(crate) fn remove_records(v: &mut TableView, ids: Vec<RecId>, window: &mut Window, cx: &mut Context<TableView>) {
    if ids.is_empty() { return; }
    if v.state.read(cx).folder.is_some() {
        let (tid, n) = (v.table, ids.len());
        let body = crate::localized_format!("{} 篇文档会移进回收站，可以在回收站里恢复。", "{} documents go to the Trash; they can be restored from there.", n);
        let ids_before = ids.clone();
        return v.ask_then_with(
            crate::settings::tr("删除文档", "Delete documents"),
            body,
            cx,
            move |v, cx| {
                if v.expanded.is_some_and(|r| ids_before.contains(&r)) {
                    record::flush_body(v, cx);
                    record::drop_body_for_records(v, &ids_before);
                    v.expanded = None;
                }
                for r in &ids_before { v.rows_sel.remove(r); }
                if v.sel.is_some_and(|s| ids_before.contains(&s.anchor.0) || ids_before.contains(&s.head.0)) {
                    v.sel = None;
                }
            },
            move |d| { d.remove_records(tid, &ids); },
        );
    }
    refresh(v, cx);
    let notes = owned(v, &ids, &[], cx);
    if notes.is_empty() { return finish(v, ids, vec![], false, window, cx); }
    v.notes.ask = Some(Ask { records: ids, fields: vec![], notes });
    cx.notify();
}

pub(crate) fn remove_fields(v: &mut TableView, ids: Vec<FieldId>, _: &mut Window, cx: &mut Context<TableView>) {
    if ids.is_empty() { return; }
    refresh(v, cx);
    let notes = owned(v, &[], &ids, cx);
    v.notes.ask = Some(Ask { records: vec![], fields: ids, notes });
    cx.notify();
}

fn finish(v: &mut TableView, records: Vec<RecId>, fields: Vec<FieldId>, notes: bool, window: &mut Window, cx: &mut Context<TableView>) {
    let ask = v.notes.ask.take();
    if v.notes.open.as_ref().is_some_and(|o| records.contains(&o.cell.0) || fields.contains(&o.cell.1)) { close(v, cx); }
    if notes && let Some(a) = &ask { trash(v, a.notes.iter().map(|n| n.0.clone()).collect(), cx); }
    let tid = v.table;
    if !records.is_empty() {
        record::flush_body(v, cx);
        record::drop_body_for_records(v, &records);
        if v.expanded.is_some_and(|r| records.contains(&r)) { v.expanded = None; }
        v.edit(cx, |d| d.remove_records(tid, &records));
        for r in &records { v.rows_sel.remove(r); }
        if v.sel.is_some_and(|s| records.contains(&s.anchor.0) || records.contains(&s.head.0)) { v.sel = None; }
    }
    if !fields.is_empty() {
        v.edit(cx, |d| d.remove_fields(tid, &fields));
        v.col_sel.clear();
    }
    if !v.input.read(cx).is_focused(window) { window.focus(&v.focus, cx); }
    cx.notify();
}

fn trash(v: &mut TableView, ids: Vec<String>, cx: &mut Context<TableView>) {
    let Some(store) = store(cx) else { return };
    let mut index = (*v.notes.index).clone();
    for id in ids {
        let Some(rel) = index.iter().find(|(_, n)| n.id == id).map(|(rel, _)| rel.clone()) else { continue };
        match store.with(Some(&id), |s| s.delete(&id, None)) {
            Ok(()) => { index.remove(&rel); v.notes.mine.insert(id.clone(), rel); v.notes.gone.insert(id); }
            Err(e) => log::error!("笔记没能移进回收站 {id}: {e:#}"),
        }
    }
    v.notes.index = Rc::new(index);
    cx.emit(TableEvent::LibraryChanged);
}

fn target<'a>(n: &'a NotesUi, cell: CellId, rel: Option<&str>) -> Option<&'a String> {
    rel.and_then(|rel| n.index.get(rel)).map(|i| &i.id)
        .or_else(|| n.ids.get(&cell))
        .or_else(|| rel.and_then(|rel| n.mine.iter().find(|(id, at)| at.as_str() == rel && n.gone.contains(*id))).map(|(id, _)| id))
}

pub(crate) fn pointed(v: &TableView, cx: &App) -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(h) = v.notes.place.as_ref().filter(|_| !v.notes.mine.is_empty()) else { return out };
    let Some(t) = v.state.read(cx).doc.base.table(v.table) else { return out };
    for f in t.fields.iter().filter(|f| f.ty == FieldType::Note) {
        for r in &t.records {
            let Value::Text(href) = r.get(f.id) else { continue };
            if let Some(id) = target(&v.notes, (r.id, f.id), field::note_rel(&h.rel, href).as_deref()) { out.insert(id.clone()); }
        }
    }
    out
}

fn history_moves(n: &NotesUi, before: &HashSet<String>, after: &HashSet<String>) -> (Vec<String>, Vec<String>) {
    let (mut back, mut away) = (vec![], vec![]);
    for id in n.mine.keys() {
        match (before.contains(id), after.contains(id), n.gone.contains(id)) {
            (false, true, true) => back.push(id.clone()),
            (true, false, false) => away.push(id.clone()),
            _ => {}
        }
    }
    (back, away)
}

pub(crate) fn after_history(v: &mut TableView, before: HashSet<String>, cx: &mut Context<TableView>) {
    if v.notes.mine.is_empty() { return; }
    let Some(mut store) = store(cx) else { return };
    let mut changed = false;
    let (back, away) = history_moves(&v.notes, &before, &pointed(v, cx));
    for id in back {
        match store.restore(&id) {
            Ok(_) => { v.notes.gone.remove(&id); changed = true; }
            Err(e) => log::error!("笔记没能从回收站恢复 {id}: {e:#}"),
        }
    }
    if !away.is_empty() {
        if v.notes.open.as_ref().is_some_and(|o| away.contains(&o.id)) { close(v, cx); }
        for id in away {
            match store.with(Some(&id), |s| s.delete(&id, None)) {
                Ok(()) => { v.notes.gone.insert(id); changed = true; }
                Err(e) => log::error!("笔记没能移进回收站 {id}: {e:#}"),
            }
        }
    }
    if changed {
        cx.emit(TableEvent::LibraryChanged);
        let this = cx.weak_entity();
        cx.defer(move |cx| { let _ = this.update(cx, refresh); });
    }
}

pub(crate) fn ask(v: &TableView, window: &mut Window, cx: &Context<TableView>) -> Option<AnyElement> {
    let a = v.notes.ask.as_ref()?;
    let (n, k) = (v.state.read(cx).doc.base.table(v.table).map_or(0, |t| t.records.len()), a.fields.len());
    let data = (k > 0 && n > 0).then(|| match (k, n) {
        (1, 1) => crate::localized_format!("将删除该字段在 {n} 条记录中的数据。", "This deletes the field’s data in 1 record."),
        (1, _) => crate::localized_format!("将删除该字段在 {n} 条记录中的数据。", "This deletes the field’s data in {n} records."),
        (_, 1) => crate::localized_format!("将删除这 {k} 个字段在 {n} 条记录中的数据。", "This deletes the data of {k} fields in 1 record."),
        _ => crate::localized_format!("将删除这 {k} 个字段在 {n} 条记录中的数据。", "This deletes the data of {k} fields in {n} records."),
    });
    let then = match &a.notes[..] {
        [] => label("撤销可以恢复。"),
        [one] => crate::localized_format!("同时把笔记「{}」移进回收站？撤销可以恢复。", "Also move the note “{}” to the Trash? Undo brings it back.", one.1),
        many => crate::localized_format!("同时把这 {} 篇笔记移进回收站？撤销可以恢复。", "Also move these {} notes to the Trash? Undo brings them back.", many.len()),
    };
    let gap = if matches!(crate::settings::lang(), crate::settings::Lang::Zh | crate::settings::Lang::ZhTw | crate::settings::Lang::Ja) { "" } else { " " };
    let body = data.map_or(then.clone(), |d| format!("{d}{gap}{then}"));
    let (records, fields) = (a.records.clone(), a.fields.clone());
    let (r2, f2) = (records.clone(), fields.clone());
    let vp = window.viewport_size();
    let buttons = div().flex().items_center().justify_end().gap(px(8.))
        .child(crate::design::Button::outline("tb-note-ask-cancel").label(label("取消")).on_click(cx.listener(|v, _, _, cx| { v.notes.ask = None; cx.notify(); })))
        .child(if a.notes.is_empty() { crate::design::Button::destructive("tb-note-ask-del").label(label("删除")) } else { crate::design::Button::outline("tb-note-ask-keep").label(label("保留笔记")) }
            .on_click(cx.listener(move |v, _, window, cx| finish(v, r2.clone(), f2.clone(), false, window, cx))))
        .when(!a.notes.is_empty(), |d| d
            .child(crate::design::Button::destructive("tb-note-ask-all").label(label("一起删除")).on_click(cx.listener(move |v, _, window, cx| finish(v, records.clone(), fields.clone(), true, window, cx)))));
    Some(deferred(anchored().position(point(px(0.), px(0.))).child(
        crate::design::scrim().id("tb-note-ask-scrim").occlude().relative().w(vp.width).h(vp.height)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(crate::design::Dialog::alert("tb-note-ask").w(px(420.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .title(label(if a.fields.is_empty() { "删除记录" } else { "删除字段/列" }))
                .description(body)
                .footer(buttons)))).with_priority(7).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str) -> NoteInfo { NoteInfo { id: id.into(), title: String::new(), empty: true } }
    fn set(ids: &[&str]) -> HashSet<String> { ids.iter().map(|s| s.to_string()).collect() }

    #[core::prelude::v1::test]
    fn a_renamed_note_is_still_pointed_at() {
        let cell: CellId = (1, 2);
        let mut n = NotesUi { mine: HashMap::from([("a".to_string(), "书单/三体.xml".to_string())]), ids: HashMap::from([(cell, "a".to_string())]), ..Default::default() };
        n.index = Rc::new(HashMap::from([("书单/三体.xml".to_string(), note("a"))]));
        assert_eq!(target(&n, cell, Some("书单/三体.xml")), Some(&"a".to_string()));
        n.index = Rc::new(HashMap::from([("书单/黑暗森林.xml".to_string(), note("a"))]));
        assert_eq!(target(&n, cell, Some("书单/三体.xml")), Some(&"a".to_string()));
        let at = set(&["a"]);
        assert_eq!(history_moves(&n, &at, &at), (vec![], vec![]));
        n.index = Rc::new(HashMap::new());
        n.ids.clear();
        assert_eq!(target(&n, cell, Some("书单/三体.xml")), None);
        n.gone.insert("a".into());
        assert_eq!(target(&n, cell, Some("书单/三体.xml")), Some(&"a".to_string()));
    }

    #[core::prelude::v1::test]
    fn the_picker_makes_nothing_unasked() {
        let titled = |id: &str, t: &str| NoteInfo { id: id.into(), title: t.into(), empty: false };
        let index = HashMap::from([("b.xml".to_string(), titled("b", "黑暗森林")), ("a.xml".to_string(), titled("a", "三体")), ("c/a.xml".to_string(), titled("c", "三体"))]);
        let note = |rel: &str| Choice::Note(rel.into());
        let rows = choices(&index, "", true);
        assert_eq!(rows, vec![Choice::New, note("a.xml"), note("c/a.xml"), note("b.xml")]);
        assert_eq!(first(&rows, ""), Some(&Choice::New));
        assert_eq!(first(&rows, "  "), Some(&Choice::New));
        let rows = choices(&index, "森林", true);
        assert_eq!(rows, vec![Choice::New, note("b.xml")]);
        assert_eq!(first(&rows, "森林"), Some(&note("b.xml")));
        let rows = choices(&index, "球状闪电", true);
        assert_eq!(rows, vec![Choice::New]);
        assert_eq!(first(&rows, "球状闪电"), None);
        let rows = choices(&index, "", false);
        assert!(!rows.contains(&Choice::New) && rows.len() == 3);
        assert_eq!(first(&rows, ""), None);
        assert_eq!(first(&choices(&index, "三体", false), "三体"), Some(&note("a.xml")));
    }

    #[core::prelude::v1::test]
    fn only_the_step_itself_moves_a_note() {
        let mut n = NotesUi { mine: HashMap::from([("a".to_string(), "a.xml".to_string())]), ..Default::default() };
        let (none, a) = (set(&[]), set(&["a"]));
        assert_eq!(history_moves(&n, &a, &none), (vec![], vec!["a".to_string()]));
        assert_eq!(history_moves(&n, &a, &a), (vec![], vec![]));
        assert_eq!(history_moves(&n, &none, &none), (vec![], vec![]));
        assert_eq!(history_moves(&n, &none, &a), (vec![], vec![]));
        n.gone.insert("a".into());
        assert_eq!(history_moves(&n, &none, &a), (vec!["a".to_string()], vec![]));
        assert_eq!(history_moves(&n, &none, &none), (vec![], vec![]));
    }
}
