use crate::app::Workspace;
use crate::settings::display_title;
use crate::editor::view::SubPage;
use crate::input::{TextField, TextFieldEvent};
use crate::store::Entry;
use crate::theme::{self, Theme};
use crate::design::{Button, Dialog, Field, FieldSize, Separator, scrim};
use crate::design::Pointer;
use crate::ui::{ROW_RADIUS, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};

pub(crate) struct Tree<'a> {
    roots: Vec<&'a Entry>,
    kids: HashMap<&'a str, Vec<&'a Entry>>,
    notes: HashMap<&'a str, &'a str>,
}

impl<'a> Tree<'a> {
    pub fn new(entries: &'a [Entry]) -> Self {
        Self::with_order(entries, None)
    }

    pub fn with_order(entries: &'a [Entry], order: Option<crate::folder_page::Order>) -> Self {
        Self::with_overrides(entries, order, None)
    }

    pub fn with_overrides(entries: &'a [Entry], order: Option<crate::folder_page::Order>, overrides: Option<&crate::folder_page::FolderSorts>) -> Self {
        let mut fids: Vec<&str> = vec![];
        let mut folder: rustc_hash::FxHashMap<&str, usize> = Default::default();
        for e in entries.iter().filter(|e| e.meta.folder.is_some()) {
            folder.entry(e.id.as_str()).or_insert_with(|| { fids.push(e.id.as_str()); fids.len() - 1 });
        }
        let parent = |e: &'a Entry| e.meta.parent.as_deref().filter(|p| *p != e.id).and_then(|p| folder.get(p).copied());
        let notes: HashMap<&str, &str> = entries.iter().filter_map(|e| Some((e.id.as_str(), e.note.as_deref()?))).collect();
        let is_note: HashSet<&str> = notes.values().copied().collect();
        let shown = |e: &&'a Entry| !e.meta.local() && (is_note.is_empty() || !is_note.contains(e.id.as_str()));
        let mut roots: Vec<&Entry> = vec![];
        let mut kids: Vec<Vec<&Entry>> = vec![vec![]; fids.len()];
        let mut lifted: Vec<(&Entry, usize)> = vec![];
        for e in entries.iter().filter(shown) {
            match parent(e) {
                Some(p) => { kids[p].push(e); lifted.push((e, p)); }
                None => roots.push(e),
            }
        }
        let mut seen = vec![false; fids.len()];
        let mut stack: Vec<usize> = roots.iter().filter_map(|e| folder.get(e.id.as_str()).copied()).collect();
        while let Some(f) = stack.pop() {
            if !std::mem::replace(&mut seen[f], true) {
                stack.extend(kids[f].iter().filter_map(|e| folder.get(e.id.as_str()).copied()));
            }
        }
        roots.extend(lifted.into_iter().filter(|(_, p)| !seen[*p]).map(|(e, _)| e));
        let place = |a: &Entry, b: &Entry| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id));
        let cmp = |a: &&Entry, b: &&Entry| match order {
            Some(o) => o.cmp(a, b),
            None => place(a, b),
        };
        let resolved: Option<Vec<Option<crate::folder_page::Order>>> = order
            .filter(|o| o.field != crate::folder_page::PageSort::Manual && overrides.is_some_and(|ov| !ov.is_empty()))
            .map(|base| {
                let up: HashMap<&str, &str> = entries.iter().filter_map(|e| Some((e.id.as_str(), e.meta.parent.as_deref()?))).collect();
                fids.iter().map(|id| {
                    let mut cur = Some(*id);
                    for _ in 0..4096 {
                        let f = cur?;
                        if let Some(s) = overrides.and_then(|ov| ov.get(f)) {
                            return Some(crate::folder_page::Order { field: s.field, dir: s.dir, folders_first: base.folders_first });
                        }
                        cur = up.get(f).copied().filter(|p| *p != f);
                    }
                    None
                }).collect()
            });
        roots.sort_by(cmp);
        let kids = kids.into_iter().enumerate().filter(|(f, v)| seen[*f] && !v.is_empty())
            .map(|(f, mut v)| {
                let own = resolved.as_ref().and_then(|r| r[f]);
                v.sort_by(|a, b| match own { Some(o) => o.cmp(a, b), None => cmp(a, b) });
                (fids[f], v)
            }).collect();
        Tree { roots, kids, notes }
    }

    pub fn children(&self, id: Option<&str>) -> &[&'a Entry] {
        match id {
            None => &self.roots,
            Some(id) => self.kids.get(id).map_or(&[], |v| v.as_slice()),
        }
    }

    pub fn doc_children(&self, id: &str) -> &[&'a Entry] {
        self.notes.iter().find(|(_, n)| **n == id).map_or(&[], |(f, _)| self.children(Some(f)))
    }

    pub fn rows(&self, open: impl Fn(&str) -> bool) -> Vec<(&'a Entry, usize)> {
        let mut out = vec![];
        let mut stack: Vec<(&Entry, usize)> = self.children(None).iter().rev().map(|e| (*e, 0)).collect();
        while let Some((e, d)) = stack.pop() {
            out.push((e, d));
            if open(&e.id) {
                stack.extend(self.children(Some(&e.id)).iter().rev().map(|c| (*c, d + 1)));
            }
        }
        out
    }

    pub fn outermost(&self, ids: &[String]) -> Vec<String> {
        let inner: HashSet<String> = ids.iter().flat_map(|id| self.subtree(id).into_iter().skip(1)).collect();
        let mut out: Vec<String> = vec![];
        for id in ids { if !inner.contains(id) && !out.contains(id) { out.push(id.clone()); } }
        out
    }

    pub fn docs_inside(&self, ids: &[String]) -> usize {
        let mut stack: Vec<&Entry> = self.outermost(ids).iter().flat_map(|id| self.children(Some(id)).iter().copied()).collect();
        let mut n = 0;
        while let Some(e) = stack.pop() {
            if e.meta.folder.is_none() || self.notes.contains_key(e.id.as_str()) { n += 1; }
            stack.extend(self.children(Some(&e.id)).iter().copied());
        }
        n
    }

    pub fn subtree(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        let mut i = 0;
        while i < out.len() {
            let mut kids: Vec<String> = self.notes.get(out[i].as_str()).map(|n| n.to_string()).into_iter().collect();
            kids.extend(self.children(Some(&out[i])).iter().map(|e| e.id.clone()));
            out.extend(kids);
            i += 1;
        }
        out
    }
}

pub(crate) fn note_faces(entries: &[Entry]) -> Vec<(usize, String, Option<String>)> {
    let notes: HashMap<&str, usize> = entries.iter().enumerate().filter_map(|(i, e)| Some((e.note.as_deref()?, i))).collect();
    if notes.is_empty() { return vec![]; }
    entries.iter().filter_map(|e| notes.get(e.id.as_str()).map(|&f| (f, e))).filter(|(f, e)| entries[*f].title != e.title || entries[*f].icon != e.icon)
        .map(|(f, e)| (f, e.title.clone(), e.icon.clone())).collect()
}

pub(crate) fn face(e: &Entry) -> Entry {
    Entry { id: e.id.clone(), meta: e.meta.clone(), title: e.title.clone(), icon: e.icon.clone(), body: Default::default(),
        props: None, reminders: vec![], links: vec![], note: e.note.clone(), top: e.top.clone(), tags: vec![], aliases: vec![] }
}

pub(crate) fn child_ref(e: &Entry) -> crate::editor::links::Child {
    use crate::editor::links::Glyph;
    let glyph = match &e.icon {
        _ if e.meta.folder.is_some() && e.note.is_none() => Glyph::Folder,
        _ if e.meta.named_by_file() => Glyph::File(crate::search::file_glyph(&e.meta)),
        Some(em) => Glyph::Emoji(em.clone()),
        None => Glyph::Doc,
    };
    crate::editor::links::Child { id: e.id.clone(), title: e.title.clone(), glyph }
}

pub(crate) fn shown_row<'s>(above: &[&'s str], id: &'s str, open: impl Fn(&str) -> bool) -> &'s str {
    above.iter().copied().find(|f| !open(f)).unwrap_or(id)
}

fn one_top(mut keys: impl Iterator<Item = Option<String>>) -> Option<String> {
    let first = keys.next()??;
    keys.all(|k| k.as_deref() == Some(first.as_str())).then_some(first)
}

pub struct MoveDialog {
    pub ids: Vec<String>,
    pub target: Option<Option<String>>,
    pub expanded: HashSet<String>,
    pub search: Entity<TextField>,
    pub scroll: ScrollHandle,
    _subs: Vec<Subscription>,
}

fn step_tree_scroll(
    this: WeakEntity<Workspace>,
    row: String,
    seq: u64,
    remaining: u8,
    saw_opening_drawer: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let mut keep_going = false;
    let mut now_opening = false;
    let _ = this.update(cx, |w, cx| {
        if w.folder_drag.reveal_seq != seq || !w.sidebar_open {
            return;
        }
        let mut ready = false;
        if let Some(i) = w.tree_rows().iter().position(|(r, _)| *r == row) {
            ready = w.tree_row_box(i).is_some() && f32::from(w.list_scroll.bounds().size.height) > 0.;
            if ready {
                w.tree_reveal(i);
                cx.notify();
            }
        }
        now_opening = w.folder_drag.has_opening_drawers();
        keep_going = remaining > 0 && (!ready || now_opening || saw_opening_drawer);
    });
    if keep_going {
        window.on_next_frame(move |window, cx| {
            step_tree_scroll(this, row, seq, remaining - 1, now_opening, window, cx);
        });
    }
}

pub(crate) fn should_open_sidebar_for_reveal(focus_mode_on: bool, sidebar_open: bool) -> bool {
    !focus_mode_on && !sidebar_open
}

fn ancestor_ids(entries: &[Entry], id: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = entries.iter().find(|e| e.id == id);
    while let Some(p) = cur.and_then(|e| e.meta.parent.as_deref()).and_then(|p| entries.iter().find(|e| e.id == p)) {
        if p.id == id || out.iter().any(|seen| seen == &p.id) {
            break;
        }
        out.push(p.id.clone());
        cur = Some(p);
    }
    if out.first().is_some_and(|first| entries.iter().any(|e| &e.id == first && e.note.as_deref() == Some(id))) {
        out.remove(0);
    }
    out.reverse();
    out
}

fn row_id_of(entries: &[Entry], id: &str) -> String {
    entries.iter().find(|e| e.note.as_deref() == Some(id)).map_or_else(|| id.to_string(), |f| f.id.clone())
}

pub(crate) fn reveal_target(entries: &[Entry], id: &str) -> (String, Vec<String>) {
    let row = row_id_of(entries, id);
    let ancestors = ancestor_ids(entries, &row);
    (row, ancestors)
}

impl Workspace {
    pub(crate) fn ancestors(&self, id: &str) -> Vec<&Entry> {
        let mut out: Vec<&Entry> = vec![];
        let mut cur = self.entries.iter().find(|e| e.id == id);
        while let Some(p) = cur.and_then(|e| e.meta.parent.as_deref()).and_then(|p| self.entries.iter().find(|e| e.id == p)) {
            if p.id == id || out.iter().any(|e| e.id == p.id) {
                break;
            }
            out.push(p);
            cur = Some(p);
        }
        if out.first().is_some_and(|f| f.note.as_deref() == Some(id)) { out.remove(0); }
        out.reverse();
        out
    }

    pub(crate) fn row_of(&self, id: &str) -> String {
        self.entries.iter().find(|e| e.note.as_deref() == Some(id)).map_or_else(|| id.to_string(), |f| f.id.clone())
    }

    pub(crate) fn note_or(&self, id: &str) -> String {
        self.entries.iter().find(|e| e.id == id).and_then(|e| e.note.clone()).unwrap_or_else(|| id.to_string())
    }

    pub(crate) fn takes_children(&self, id: &str) -> bool {
        self.entries.iter().find(|e| e.id == id).is_some_and(|e| match e.meta.folder {
            Some(_) => e.note.as_ref().is_some_and(|n| self.entries.iter().find(|x| &x.id == n).is_none_or(|x| x.meta.kind.is_doc())),
            None => !e.meta.local() && e.meta.kind.is_doc() && !e.meta.markdown && self.store.can_have_children(id),
        })
    }

    pub(crate) fn sync_note_rows(&mut self) {
        let generation = self.entries.generation();
        if generation == self.synced_note_generation { return; }
        self.synced_note_generation = generation;
        let picks = note_faces(&self.entries);
        if picks.is_empty() { return; }
        let entries = self.entries.edit();
        for (f, title, icon) in picks { let e = &mut entries[f]; e.title = title; e.icon = icon; }
    }

    pub(crate) fn reveal_in_tree(&mut self, id: &str) {
        let ids = ancestor_ids(&self.entries, id);
        self.expanded.extend(ids);
    }

    pub(crate) fn scroll_in_tree(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sidebar_open { return; }
        let row = self.row_of(id);
        self.folder_drag.reveal_seq = self.folder_drag.reveal_seq.wrapping_add(1);
        let seq = self.folder_drag.reveal_seq;
        let this = cx.entity().downgrade();
        window.on_next_frame(move |window, _| window.on_next_frame(move |window, cx| {
            step_tree_scroll(this, row, seq, 45, false, window, cx);
        }));
    }

    pub(crate) fn reveal_and_scroll_in_tree(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.row_of(id);
        self.reveal_in_tree(&row);
        self.scroll_in_tree(&row, window, cx);
    }

    pub(crate) fn reveal_search_pick(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (row, ancestors) = reveal_target(&self.entries, id);
        if should_open_sidebar_for_reveal(self.focus_mode.on(), self.sidebar_open) {
            self.set_sidebar(true, cx);
        }
        self.expanded.extend(ancestors);
        self.tree_cursor = Some(row.clone());
        self.update_sidebar_here();
        self.scroll_in_tree(&row, window, cx);
        cx.notify();
    }

    pub(crate) fn here_row(&self) -> Option<String> {
        let id = match self.view {
            crate::app::View::Doc => self.row_of(self.current.as_deref()?),
            crate::app::View::Folder => self.folder_current.clone()?,
            _ => return None,
        };
        let above: Vec<&str> = self.ancestors(&id).iter().map(|e| e.id.as_str()).collect();
        Some(shown_row(&above, &id, |f| self.expanded.contains(f)).to_string())
    }

    pub(crate) fn update_sidebar_here(&mut self) {
        let from = (self.view, self.current.clone(), self.folder_current.clone(), self.entries.generation(), self.expanded.clone());
        if self.here_from.as_ref() == Some(&from) { return; }
        self.sidebar_here = self.here_row();
        self.here_from = Some(from);
    }

    pub(crate) fn reveal_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = match self.view {
            crate::app::View::Doc => self.current.as_deref().map(|c| self.row_of(c)),
            crate::app::View::Folder => self.folder_current.clone(),
            _ => None,
        };
        let Some(id) = id else { return };
        if self.focus_mode.on() { self.leave_focus(window, cx); }
        self.set_sidebar(true, cx);
        self.reveal_and_scroll_in_tree(&id, window, cx);
        cx.notify();
    }

    pub(crate) fn sync_sub_pages(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else { return };
        let pages = Tree::new(&self.entries)
            .children(self.entries.iter().find(|e| e.id == id).and_then(|e| e.meta.parent.as_deref()))
            .iter()
            .filter(|e| e.id != id)
            .map(|e| SubPage { id: e.id.clone(), title: e.title.clone(), icon: e.icon.clone() })
            .collect();
        ed.update(cx, |e, cx| e.set_sub_pages(pages, cx));
        self.sync_links(cx);
    }

    pub fn new_child(&mut self, parent: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.entries.iter().find(|e| e.id == parent) else { return };
        let plain_folder = e.meta.folder.is_some() && e.note.is_none();
        if !plain_folder && !self.takes_children(parent) { return; }
        let p = parent.to_string();
        if !self.save_before(cx, move |w, window, cx| w.new_child(&p, window, cx)) {
            return;
        }
        let file_before = self.store.track_file_changes();
        let made = if plain_folder { self.store.create().and_then(|(id, _)| self.store.set_parent(&id, Some(parent)).map(|_| id)) }
            else { self.store.create_child(parent, &crate::model::Document::default()) };
        match made {
            Ok(id) => {
                self.entries.set(self.store.list());
                self.sort();
                if let Some(folder) = self.entries.iter().find(|e| e.id == id).and_then(|e| e.meta.parent.clone()) {
                    self.expanded.insert(folder);
                }
                self.reveal_and_scroll_in_tree(&id, window, cx);
                self.open(&id, window, cx);
                if let Some(ed) = &self.editor { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
            }
            Err(e) => self.status = crate::app::SaveStatus::Failed(crate::localized_format!("新建失败：{}", "Could not create document: {}", crate::settings::diagnostic(&e.to_string()))),
        }
        self.remember_files(file_before, if plain_folder { crate::settings::tr("新建文档", "New document") } else { crate::settings::tr("新建子文档", "New subdocument") });
        cx.notify();
    }

    pub(crate) fn open_move(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        let ids: Vec<String> = ids.iter().map(|id| self.row_of(id)).collect();
        let search = cx.new(|cx| {
            let mut f = TextField::new("搜索目标位置", cx);
            f.placeholder_color = Theme::text_placeholder();
            f
        });
        let subs = vec![cx.subscribe_in(&search, window, |w, _, ev: &TextFieldEvent, window, cx| {
            if let TextFieldEvent::Cancel = ev {
                w.close_move(window, cx);
            }
            cx.notify();
        })];
        window.focus(&search.focus_handle(cx), cx);
        let expanded = self.move_source(&ids).map(|k| crate::shared_store::top_row(&k)).into_iter().collect();
        self.move_dlg = Some(MoveDialog { ids, target: None, expanded, search, scroll: ScrollHandle::new(), _subs: subs });
        cx.notify();
    }

    pub(crate) fn close_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.move_dlg = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn move_docs(&mut self, ids: &[String], target: Option<String>, cx: &mut Context<Self>) {
        use crate::tree_writes::{PendingMove, TreeWrite};
        let ids: Vec<String> = ids.iter().map(|id| self.row_of(id)).collect();
        let tree = Tree::new(&self.entries);
        let picked = tree.outermost(&ids);
        let ids: Vec<String> = picked.iter().filter(|id| !target.as_ref().is_some_and(|t| tree.subtree(id).contains(t))).cloned().collect();
        if ids.is_empty() {
            if !picked.is_empty() { self.show_toast_kind(crate::ui::ToastKind::Error, crate::settings::tr("请选所选文件夹以外的位置", "Pick a place outside the selected folders"), cx); }
            return;
        }
        let file_before = self.entries.to_vec();
        let mut moves: Vec<PendingMove> = ids.iter().map(|id| PendingMove { id: id.clone(), parent: target.clone(), before: None, history: 0, joined: ids.len() > 1 }).collect();
        for m in &moves { self.apply_tree_move(m); }
        let history = self.remember_tree_move(file_before, crate::settings::tr("移动", "Move"));
        for mut m in moves.drain(..) { m.history = history; self.queue_tree_write(TreeWrite::Move(m), cx); }
        if let Some(t) = &target {
            self.expanded.insert(t.clone());
            self.reveal_in_tree(&t.clone());
        }
        self.sync_sub_pages(cx);
        self.sort();
        self.show_toast(crate::settings::text("移动成功"), cx);
        cx.notify();
    }

    pub(crate) fn place_docs(&mut self, ids: &[String], parent: Option<String>, before: Option<String>, label: &'static str, cx: &mut Context<Self>) {
        use crate::tree_writes::{PendingMove, TreeWrite};
        let tree = Tree::new(&self.entries);
        let order: Vec<String> = tree.rows(|_| true).into_iter().map(|(e, _)| e.id.clone()).collect();
        let mut ids: Vec<String> = tree.outermost(ids).into_iter()
            .filter(|id| crate::shared_store::top_of_row(id).is_none() && !parent.as_ref().is_some_and(|p| tree.subtree(id).contains(p))).collect();
        ids.sort_by_key(|id| order.iter().position(|x| x == id).unwrap_or(usize::MAX));
        let before = before.filter(|b| !ids.contains(b));
        if ids.is_empty() { return }
        let file_before = self.entries.to_vec();
        let mut moves: Vec<PendingMove> = ids.iter().map(|id| PendingMove { id: id.clone(), parent: parent.clone(), before: before.clone(), history: 0, joined: ids.len() > 1 }).collect();
        for m in &moves { self.apply_tree_move(m); self.sort(); }
        let history = self.remember_tree_move(file_before, label);
        for mut m in moves.drain(..) { m.history = history; self.queue_tree_write(TreeWrite::Move(m), cx); }
        if let Some(p) = &parent { self.expanded.insert(p.clone()); }
        self.sync_sub_pages(cx);
        cx.notify();
    }

    pub(crate) fn batch_to_end(&mut self, last: bool, cx: &mut Context<Self>) {
        if self.folder_page.order().field != crate::folder_page::PageSort::Manual {
            self.show_toast_with(crate::design::Toast::new(crate::ui::ToastKind::Info, crate::settings::tr("当前按自动顺序排列", "Pages are sorted automatically"))
                .description(crate::settings::tr("在文件夹页的「显示」里选「手动排序」后可以拖动", "Choose Manual order in a folder's View menu to drag them")), cx);
            return;
        }
        let Some(sel) = self.batch.clone() else { return };
        let tree = Tree::new(&self.entries);
        let ids = tree.outermost(&sel);
        let rows: Vec<(String, Option<String>)> = tree.rows(|_| true).into_iter().map(|(e, _)| (e.id.clone(), e.meta.parent.clone())).collect();
        let mut parents: Vec<Option<String>> = vec![];
        for (id, p) in &rows { if ids.contains(id) && !parents.contains(p) { parents.push(p.clone()); } }
        let label = if last { crate::settings::tr("移到最后", "Move to Bottom") } else { crate::settings::tr("移到最前", "Move to Top") };
        for parent in parents {
            let group: Vec<String> = rows.iter().filter(|(id, p)| *p == parent && ids.contains(id)).map(|(id, _)| id.clone()).collect();
            let before = if last { None } else { rows.iter().find(|(id, p)| *p == parent && !ids.contains(id)).map(|(id, _)| id.clone()) };
            if !last && before.is_none() { continue }
            self.place_docs(&group, parent, before, label, cx);
        }
        self.row_menu = None;
        cx.notify();
    }

    pub(crate) fn move_source(&self, ids: &[String]) -> Option<String> { one_top(ids.iter().map(|id| self.store.top_of(id))) }

    pub(crate) fn render_move_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dlg = self.move_dlg.as_ref()?;
        let tree = Tree::new(&self.entries);
        let from = self.move_source(&dlg.ids).map(|k| self.folder_name(&k));
        let hidden: HashSet<String> = dlg.ids.iter().flat_map(|id| tree.subtree(id)).collect();
        let q = dlg.search.read(cx).query().trim().to_lowercase();
        let border = crate::design::color::border();

        let search = Field::new("move-search")
            .sized(FieldSize::Sm)
            .mt(px(12.))
            .mx(px(8.))
            .mb(px(10.))
            .child(crate::design::icon("search", 16., crate::design::color::muted_foreground()))
            .child(div().flex_1().min_w_0().flex().child(dlg.search.clone()));
        let left = div()
            .w(px(240.))
            .flex_none()
            .flex()
            .flex_col()
            .bg(Theme::bg_overlay())
            .rounded_l(px(9.))
            .child(search)
            .children(from.clone().map(|name|
                div()
                    .mx(px(8.))
                    .h(px(30.))
                    .pl(px(10.))
                    .pr(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .bg(Theme::fill_hover_strong())
                    .child(icon("folder", 15., Theme::icon()))
                    .child(div().ml(px(8.)).text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 7.)).child(ui_text(name)))));

        let row = |key: String, selected: bool| {
            div()
                .id(SharedString::from(key))
                .h(px(30.))
                .mb(px(2.))
                .pr(px(5.))
                .flex()
                .items_center()
                .rounded(px(ROW_RADIUS))
                .cursor_default()
                .when(selected, |d| d.bg(Theme::fill_hover_strong()))
                .when(!selected, |d| d.hover(|s| s.bg(Theme::fill_hover())))
        };
        let title = |t: String| div().ml(px(9.)).flex_1().min_w_0().text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 7.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(t));
        let page_icon = |e: &Entry| match &e.icon {
            _ if e.meta.folder.is_some() && e.note.is_none() => icon("folder", 16., Theme::icon()).into_any_element(),
            Some(em) => div().size(px(16.)).flex_none().flex().items_center().justify_center().text_size(px(14.)).child(em.clone()).into_any_element(),
            None => icon(crate::search::file_glyph(&e.meta), 16., Theme::icon()).into_any_element(),
        };
        let mut list = crate::design::scroll::make_room(div().id("move-tree").flex_1().min_w_0().px(px(8.)).py(px(12.)).overflow_y_scroll().track_scroll(&dlg.scroll), "move-tree", 8.);
        if q.is_empty() {
            for (e, depth) in tree.rows(|id| dlg.expanded.contains(id)) {
                if hidden.contains(&e.id) || e.meta.folder.is_none() {
                    continue;
                }
                let kids = tree.children(Some(&e.id)).iter().any(|c| !hidden.contains(&c.id));
                let open = dlg.expanded.contains(&e.id);
                let (pick, toggle) = (e.id.clone(), e.id.clone());
                list = list.child(
                    row(format!("move-{}", e.id), dlg.target.as_ref().is_some_and(|t| t.as_deref() == Some(e.id.as_str())))
                        .pl(px(16. + 20. * depth as f32))
                        .child(
                            div()
                                .id(SharedString::from(format!("move-arrow-{}", e.id)))
                                .size(px(20.))
                                .p(px(5.))
                                .mr(px(8.))
                                .flex_none()
                                .rounded(px(5.))
                                .when(kids, |d| {
                                    d.cursor_control().hover(|s| s.bg(Theme::fill_hover_strong()))
                                        .child(icon("tree-triangle", 10., Theme::icon_muted()).when(open, |s| s.with_transformation(Transformation::rotate(radians(std::f32::consts::FRAC_PI_2)))))
                                        .on_click(cx.listener(move |w, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(d) = w.move_dlg.as_mut()
                                                && !d.expanded.remove(&toggle) {
                                                    d.expanded.insert(toggle.clone());
                                                }
                                            cx.notify();
                                        }))
                                }),
                        )
                        .child(page_icon(e))
                        .child(title(display_title(&e.title)))
                        .relative().children(crate::devtools::anchor_probe(format!("move:{}", display_title(&e.title))))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Some(d) = w.move_dlg.as_mut() {
                                d.target = Some(Some(pick.clone()));
                            }
                            cx.notify();
                        })),
                );
            }
        } else {
            let hits: Vec<&Entry> = self.entries.iter().filter(|e| e.meta.folder.is_some() && !hidden.contains(&e.id) && { let t = display_title(&e.title); t.to_lowercase().contains(&q) || fdl_core::spell::matches(&t, &q) }).collect();
            if hits.is_empty() {
                list = list.child(div().pt(px(80.)).flex().justify_center().text_size(px(theme::ui_font())).text_color(Theme::text_caption()).child(crate::settings::text("无搜索结果")));
            }
            for e in hits {
                let pick = e.id.clone();
                list = list.child(
                    row(format!("move-hit-{}", e.id), dlg.target.as_ref().is_some_and(|t| t.as_deref() == Some(e.id.as_str())))
                        .pl(px(16.))
                        .child(page_icon(e))
                        .child(title(display_title(&e.title)))
                        .relative().children(crate::devtools::anchor_probe(format!("move:{}", display_title(&e.title))))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Some(d) = w.move_dlg.as_mut() {
                                d.target = Some(Some(pick.clone()));
                            }
                            cx.notify();
                        })),
                );
            }
        }

        let ready = dlg.target.is_some();
        let ok = Button::primary("move-ok").label(crate::settings::text("确定")).disabled(!ready).relative().children(crate::devtools::anchor_probe("move-ok"));
        let dialog = Dialog::new("move-dialog")
            .relative()
            .w(px(828.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .title(match &from { Some(name) => crate::localized_format!("从「{}」移动到", "Move from {} to", name), None => crate::settings::text("移动到…").to_string() })
            .closable(cx.listener(|w, _, window, cx| w.close_move(window, cx)))
            .child(
                div()
                    .h(px(512.))
                    .flex()
                    .border_1()
                    .border_color(border)
                    .rounded(px(crate::design::geo().button_r))
                    .overflow_hidden()
                    .child(left)
                    .child(Separator::new().vertical())
                    .child(list.child(crate::design::scroll::bar("move-tree", &dlg.scroll, crate::design::geo().button_r))),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(Button::outline("move-cancel").label(crate::settings::text("取消")).on_click(cx.listener(|w, _, window, cx| w.close_move(window, cx))))
                    .child(ok.on_click(cx.listener(|w, _, window, cx| {
                        let Some(d) = w.move_dlg.as_ref() else { return };
                        let Some(target) = d.target.clone() else { return };
                        let ids = d.ids.clone();
                        w.batch = None;
                        w.move_docs(&ids, target, cx);
                        w.close_move(window, cx);
                    }))),
            );
        Some(
            deferred(
                scrim()
                    .id("move-mask")
                    .on_mouse_down(MouseButton::Left, cx.listener(|w, _, window, cx| w.close_move(window, cx)))
                    .child(dialog),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Tree;

    #[test]
    fn hidden_page_marks_its_outermost_folded_folder() {
        let open = |set: &'static [&'static str]| move |f: &str| set.contains(&f);
        let above = ["top", "a", "b"];
        assert_eq!(super::shown_row(&above, "doc", open(&["top", "a", "b"])), "doc");
        assert_eq!(super::shown_row(&above, "doc", open(&["top", "a"])), "b");
        assert_eq!(super::shown_row(&above, "doc", open(&["top", "b"])), "a");
        assert_eq!(super::shown_row(&above, "doc", open(&[])), "top");
        assert_eq!(super::shown_row(&[], "doc", open(&[])), "doc");
    }

    #[test]
    fn move_source_is_one_top_folder() {
        let k = |v: &[Option<&str>]| super::one_top(v.iter().map(|k| k.map(str::to_string)));
        assert_eq!(k(&[Some("a"), Some("a")]).as_deref(), Some("a"));
        assert_eq!(k(&[Some("a"), Some("b")]), None);
        assert_eq!(k(&[Some("a"), None]), None);
        assert_eq!(k(&[None]), None);
        assert_eq!(k(&[]), None);
    }

    #[test]
    fn move_title_names_the_folder_in_every_language() {
        use crate::settings::{localized, Lang};
        for l in Lang::ALL {
            let t = localized(l, "从「{}」移动到", || format!("从「{}」移动到", "Obsidian Vault"), || format!("Move from {} to", "Obsidian Vault"));
            assert!(t.contains("Obsidian Vault") && !t.contains("{}"), "{l:?}: {t}");
            if l != Lang::En { assert_ne!(t, "Move from Obsidian Vault to", "{l:?} falls back to English"); }
            assert!(!crate::settings::translate("移动到…", l).is_empty());
        }
        assert_eq!(crate::settings::translate("移动到…", Lang::En), "Move to…");
    }
    use std::collections::{HashMap, HashSet};
    use crate::store::Entry;
    use crate::folder_page::{PageSort, Order, SortDir};
    use crate::store::Meta;

    impl<'a> Tree<'a> {
    fn old(entries: &'a [Entry], order: Option<crate::folder_page::Order>) -> Self {
        let ids: HashSet<&str> = entries.iter().filter(|e| e.meta.folder.is_some()).map(|e| e.id.as_str()).collect();
        let parent = |e: &'a Entry| e.meta.parent.as_deref().filter(|p| ids.contains(p) && *p != e.id);
        let notes: HashMap<&str, &str> = entries.iter().filter_map(|e| Some((e.id.as_str(), e.note.as_deref()?))).collect();
        let is_note: HashSet<&str> = notes.values().copied().collect();
        let mut roots: Vec<&Entry> = vec![];
        let mut kids: HashMap<&str, Vec<&Entry>> = HashMap::new();
        for e in entries.iter().filter(|e| !e.meta.local() && !is_note.contains(e.id.as_str())) {
            match parent(e) {
                Some(p) => kids.entry(p).or_default().push(e),
                None => roots.push(e),
            }
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stack: Vec<&str> = roots.iter().map(|e| e.id.as_str()).collect();
        while let Some(id) = stack.pop() {
            if seen.insert(id) {
                stack.extend(kids.get(id).map_or(vec![], |v| v.iter().map(|e| e.id.as_str()).collect()));
            }
        }
        for e in entries.iter().filter(|e| !e.meta.local() && !is_note.contains(e.id.as_str())) {
            if !seen.contains(e.id.as_str()) {
                seen.insert(&e.id);
                if let Some(v) = parent(e).and_then(|p| kids.get_mut(p)) {
                    v.retain(|x| x.id != e.id);
                }
                roots.push(e);
            }
        }
        let place = |a: &Entry, b: &Entry| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id));
        let cmp = |a: &&Entry, b: &&Entry| match order {
            Some(o) => o.cmp(a, b),
            None => place(a, b),
        };
        roots.sort_by(cmp);
        for v in kids.values_mut() {
            v.sort_by(cmp);
        }
        Tree { roots, kids, notes }
    }
    }

    fn entry(id: String, folder: bool, parent: Option<String>, place: u64) -> Entry {
        let meta = Meta { folder: folder.then(|| id.clone()), parent, top_order: Some(place % 7), modified: place, created: place / 3, ..Meta::default() };
        Entry { id, meta, title: format!("t{}", place % 5), icon: None, body: "".into(), props: None, reminders: vec![], links: vec![], note: None, top: String::new(), tags: vec![], aliases: vec![] }
    }

    fn shape<'a>(t: &Tree<'a>, entries: &[Entry]) -> (Vec<(String, usize)>, Vec<(String, Vec<String>)>) {
        let rows = t.rows(|_| true).into_iter().map(|(e, d)| (e.id.clone(), d)).collect();
        let kids = entries.iter().map(|e| (e.id.clone(), t.children(Some(&e.id)).iter().map(|c| c.id.clone()).collect())).collect();
        (rows, kids)
    }

    #[test]
    fn picked_folders_take_what_they_hold() {
        let e = |id: &str, folder: bool, parent: Option<&str>| entry(id.into(), folder, parent.map(str::to_string), 0);
        let mut entries = vec![e("a", true, None), e("x", false, Some("a")), e("b", true, Some("a")), e("y", false, Some("b")),
            e("n", false, Some("b")), e("c", true, Some("b")), e("z", false, None)];
        entries[2].note = Some("n".into());
        let t = Tree::new(&entries);
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(t.outermost(&ids(&["y", "a", "z", "b", "a"])), ids(&["a", "z"]));
        assert_eq!(t.outermost(&ids(&["n", "b"])), ids(&["b"]), "a 正文 is its folder's");
        assert_eq!(t.docs_inside(&ids(&["a", "y"])), 3);
        assert_eq!(t.docs_inside(&ids(&["b"])), 1);
        assert_eq!(t.docs_inside(&ids(&["c", "z"])), 0);
        assert!(t.subtree("a").contains(&"c".to_string()) && !t.subtree("b").contains(&"a".to_string()));
    }

    #[test]
    fn doc_children_are_its_folders_pages() {
        let e = |id: &str, folder: bool, parent: Option<&str>, place: u64| entry(id.into(), folder, parent.map(str::to_string), place);
        let mut entries = vec![e("b", true, None, 0), e("n", false, Some("b"), 0), e("y", false, Some("b"), 2), e("c", true, Some("b"), 1),
            e("g", false, Some("c"), 0), e("x", false, Some("b"), 3)];
        entries[0].note = Some("n".into());
        entries[2].icon = Some("🍎".into());
        let t = Tree::new(&entries);
        let ids: Vec<&str> = t.doc_children("n").iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, t.children(Some("b")).iter().map(|e| e.id.as_str()).collect::<Vec<_>>());
        assert_eq!({ let mut v = ids.clone(); v.sort(); v }, ["c", "x", "y"]);
        assert!(t.doc_children("y").is_empty() && t.doc_children("g").is_empty());
        use crate::editor::links::Glyph;
        let glyphs: Vec<Glyph> = t.doc_children("n").iter().map(|e| super::child_ref(e).glyph).collect();
        for (id, g) in ids.iter().zip(&glyphs) {
            assert_eq!(*g, match *id { "c" => Glyph::Folder, "y" => Glyph::Emoji("🍎".into()), _ => Glyph::Doc });
        }
    }

    #[test]
    fn folder_page_and_sidebar_agree() {
        let mut seed = 11u64;
        let mut next = |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
        let fields = [PageSort::Manual, PageSort::Visited, PageSort::Modified, PageSort::Created, PageSort::Title];
        for round in 0..200 {
            let n = 1 + next(40) as usize;
            let mut entries: Vec<Entry> = (0..n).map(|i| {
                let parent = if i > 0 && next(2) == 0 { Some(format!("e{}", next(i as u64))) } else { None };
                let mut e = entry(format!("e{i}"), next(3) == 0, parent, next(9));
                e.meta.opened = next(4) * next(30);
                e
            }).collect();
            let folders: HashSet<String> = entries.iter().filter(|e| e.meta.folder.is_some()).map(|e| e.id.clone()).collect();
            for e in &mut entries { if e.meta.parent.as_ref().is_some_and(|p| !folders.contains(p)) { e.meta.parent = None; } }
            if n > 2 { crate::folder_page::hold(&entries[next(n as u64) as usize]); }
            for field in fields { for dir in [SortDir::Asc, SortDir::Desc] { for folders_first in [false, true] {
                let order = Order { field, dir, folders_first };
                let tree = Tree::with_order(&entries, Some(order));
                for level in std::iter::once(None).chain(folders.iter().map(|f| Some(f.as_str()))) {
                    let side: Vec<&str> = tree.children(level).iter().map(|e| e.id.as_str()).collect();
                    let page: Vec<String> = crate::folder_page::level_of(&entries, level, order).into_iter().map(|e| e.id).collect();
                    assert_eq!(side, page, "round {round}, {order:?}, level {level:?}");
                }
            } } }
            crate::folder_page::release_visits(None);
        }
    }

    #[test]
    fn same_tree_as_before() {
        let mut seed = 7u64;
        let mut next = |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
        let orders = [None, Some(Order { field: PageSort::Title, dir: SortDir::Asc, folders_first: true }),
            Some(Order { field: PageSort::Kind, dir: SortDir::Desc, folders_first: false }),
            Some(Order { field: PageSort::Modified, dir: SortDir::Desc, folders_first: false })];
        for round in 0..300 {
            let n = 1 + next(60) as usize;
            let mut entries: Vec<Entry> = (0..n).map(|i| {
                let parent = match next(5) { 0 | 1 => None, 2 => Some(format!("e{}", next(n as u64 + 3))), _ => Some(format!("e{}", next(n as u64))) };
                entry(format!("e{i}"), next(3) == 0, parent, next(40))
            }).collect();
            for _ in 0..next(3) { let i = next(n as u64) as usize; entries[i].meta.path = Some("/x".into()); }
            for _ in 0..next(3) {
                let (f, d) = (next(n as u64) as usize, next(n as u64) as usize);
                if entries[f].meta.folder.is_some() && f != d { entries[f].note = Some(entries[d].id.clone()); }
            }
            for order in orders {
                let (a, b) = (Tree::with_order(&entries, order), Tree::old(&entries, order));
                assert_eq!(shape(&a, &entries), shape(&b, &entries), "round {round}");
            }
        }
    }

    #[test]
    fn search_pick_reveal_expands_all_ancestors_and_respects_focus_mode() {
        let e = |id: &str, folder: bool, parent: Option<&str>| entry(id.into(), folder, parent.map(str::to_string), 0);
        let mut entries = vec![
            e("top:space-a", true, None),
            e("folder-1", true, Some("top:space-a")),
            e("folder-2", true, Some("folder-1")),
            e("doc-deep", false, Some("folder-2")),
            e("folder-note", true, Some("folder-1")),
            e("doc-note", false, Some("folder-note")),
        ];
        entries[4].note = Some("doc-note".into());

        let (row, ancestors) = super::reveal_target(&entries, "doc-deep");
        assert_eq!(row, "doc-deep");
        assert_eq!(ancestors, vec!["top:space-a", "folder-1", "folder-2"]);
        let mut expanded: HashSet<String> = HashSet::new();
        expanded.extend(ancestors.iter().cloned());
        let above: Vec<&str> = ancestors.iter().map(String::as_str).collect();
        assert_eq!(super::shown_row(&above, &row, |f| expanded.contains(f)), "doc-deep");

        let (note_row, note_ancestors) = super::reveal_target(&entries, "doc-note");
        assert_eq!(note_row, "folder-note");
        assert_eq!(note_ancestors, vec!["top:space-a", "folder-1"]);

        assert!(super::should_open_sidebar_for_reveal(false, false));
        assert!(!super::should_open_sidebar_for_reveal(false, true));
        assert!(!super::should_open_sidebar_for_reveal(true, false));
        assert!(!super::should_open_sidebar_for_reveal(true, true));
    }
}
