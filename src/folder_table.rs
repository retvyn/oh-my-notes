use crate::app::Workspace;
use crate::table::{BaseState, FolderEvent, TableEvent, TableRef, TableView};
use fdl_core::table::folder::Change;
use gpui::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct FolderTables(std::cell::RefCell<HashMap<String, Open>>);

impl FolderTables {
    pub(crate) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

struct Open {
    dir: PathBuf,
    view: Entity<TableView>,
    trashed: HashMap<u64, String>,
    _subs: Vec<Subscription>,
}

impl Workspace {
    pub(crate) fn flush_folder_tables(&mut self, cx: &mut Context<Self>) {
        let views: Vec<Entity<TableView>> = self.folder_page.tables.0.borrow().values().map(|o| o.view.clone()).collect();
        for view in views {
            view.update(cx, |v, cx| {
                v.commit_pending(cx);
                crate::table::save_notes(v, cx);
            });
        }
    }

    pub(crate) fn has_unsaved_folder_tables(&self, cx: &App) -> bool {
        self.folder_page.tables.0.borrow().values().any(|o| o.view.read(cx).has_unsaved_editors())
    }

    pub(crate) fn close_locked_crypto_folder_tables(&mut self, cx: &mut Context<Self>) {
        let views: Vec<Entity<TableView>> = self.folder_page.tables.0.borrow().values().map(|o| o.view.clone()).collect();
        for view in views {
            view.update(cx, |v, cx| v.close_locked_crypto_editors(cx));
        }
    }

    pub(crate) fn folder_table_focused(&self, window: &Window, cx: &App) -> bool {
        self.folder_page.tables.0.borrow().values().any(|o| o.view.read(cx).focus.contains_focused(window, cx))
    }

    pub(crate) fn dismiss_folder_table_transient(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(folder) = self.folder_current.as_deref() else { return false };
        let Some(view) = self.folder_page.tables.0.borrow().get(folder).map(|o| o.view.clone()) else { return false };
        view.update(cx, |v, cx| crate::table::keys::dismiss_transient(v, window, cx))
    }

    fn table_dir(&self, folder: &str) -> Option<PathBuf> {
        match crate::shared_store::top_of_row(folder) { Some(k) => self.store.top_path(k), None => self.store.folder_dir(Some(folder)) }
    }

    pub(crate) fn render_folder_table(&self, folder: &str, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let dir = self.table_dir(folder);
        let open = self.folder_page.tables.0.borrow().get(folder).filter(|o| Some(&o.dir) == dir.as_ref()).map(|o| o.view.clone());
        match open {
            Some(v) => div().flex_1().min_h_0().flex().flex_col().child(v).into_any_element(),
            None => {
                let f = folder.to_string();
                cx.defer_in(window, move |w, window, cx| { w.open_folder_table(&f, window, cx); cx.notify(); });
                div().flex_1().into_any_element()
            }
        }
    }

    fn open_folder_table(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self.table_dir(folder) else { return };
        if self.folder_page.tables.0.borrow().get(folder).is_some_and(|o| o.dir == dir) { return }
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let state = BaseState::open_folder(&dir, &name, self.folder_page.masonry.table_views(folder), None, cx);
        let view = cx.new(|cx| TableView::new(state.clone(), &TableRef::new(""), true, true, window, cx));
        let (f1, f2) = (folder.to_string(), folder.to_string());
        let subs = vec![
            cx.subscribe_in(&state, window, move |w, state, ev: &FolderEvent, window, cx| match ev {
                FolderEvent::Views(j) => w.folder_page.masonry.set_table_views(&f1, j),
                FolderEvent::Ops(ops) => w.folder_table_ops(&f1, state, ops.clone(), window, cx),
            }),
            cx.subscribe_in(&view, window, move |w, _, ev: &TableEvent, window, cx| match ev {
                TableEvent::OpenPage(path) => if let Some(id) = w.table_row_doc(&f2, path) { w.open(&id, window, cx) },
                TableEvent::OpenNote(id) => w.open(id, window, cx),
                TableEvent::LibraryChanged => {
                    w.entries.set(w.store.list());
                    w.sort();
                    cx.notify();
                }
                TableEvent::Toast(msg) => w.show_toast(msg, cx),
                _ => {}
            }),
        ];
        self.folder_page.tables.0.borrow_mut().insert(folder.to_string(), Open { dir, view, trashed: HashMap::new(), _subs: subs });
    }

    fn table_row_doc(&self, folder: &str, path: &Path) -> Option<String> {
        self.level_entries(Some(folder)).iter().find(|e| self.store.file_path(&e.id).as_deref() == Some(path)).map(|e| e.id.clone())
    }

    pub(crate) fn base_table_views(&mut self, dir: &Path, views: &str) {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let want = real(dir);
        let top = self.store.top_keys_dirs().into_iter().find(|(_, p)| real(p) == want).map(|(k, _)| crate::shared_store::top_row(&k));
        let folder = top.or_else(|| self.entries.iter().find(|e| e.meta.folder.is_some() && self.store.folder_dir(Some(&e.id)).is_some_and(|d| real(&d) == want)).map(|e| e.id.clone()));
        if let Some(folder) = folder {
            self.folder_page.masonry.set_table_views(&folder, views);
        }
    }

    pub(crate) fn base_table_ops(&mut self, dir: &Path, state: &Entity<BaseState>, ops: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let want = real(dir);
        let top = self.store.top_keys_dirs().into_iter().find(|(_, p)| real(p) == want).map(|(k, _)| crate::shared_store::top_row(&k));
        let folder = top.or_else(|| self.entries.iter().find(|e| e.meta.folder.is_some() && self.store.folder_dir(Some(&e.id)).is_some_and(|d| real(&d) == want)).map(|e| e.id.clone()));
        let Some(folder) = folder else { return self.show_toast_kind(crate::ui::ToastKind::Error, crate::settings::tr("这个文件夹不在文档库里，不能在这里新建、改名或删除页面", "This folder isn't in the library: pages can't be added, renamed or deleted here"), cx) };
        self.folder_table_ops(&folder, state, ops, window, cx);
    }

    fn folder_table_ops(&mut self, folder: &str, state: &Entity<BaseState>, ops: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        state.update(cx, |s, _| s.write());
        let mut trash = vec![];
        for op in ops {
            match op {
                Change::Create { rec, title, .. } if self.folder_page.tables.0.borrow().get(folder).is_some_and(|o| o.trashed.contains_key(&rec)) => {
                    let id = self.folder_page.tables.0.borrow_mut().get_mut(folder).and_then(|o| o.trashed.remove(&rec)).unwrap_or_default();
                    match self.store.restore(&id) {
                        Ok(_) => {
                            let file = self.store.file_path(&id).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
                            state.update(cx, |s, _| s.folder_restored(rec, &file, &title));
                        }
                        Err(e) => self.status = crate::app::SaveStatus::Failed(crate::localized_format!("恢复失败：{}", "Could not restore: {}", crate::settings::diagnostic(&e.to_string()))),
                    }
                }
                Change::Create { rec, title, sets } => {
                    let doc = crate::model::Document { title: crate::model::RichText::plain(title.clone()), ..Default::default() };
                    let front = fdl_core::table::folder::new_page(&sets);
                    match self.store.create_markdown_in(&doc, &front, Some(folder)) {
                        Ok(id) => {
                            let file = self.store.file_path(&id).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
                            state.update(cx, |s, cx| s.folder_created(rec, &file, &title, cx));
                        }
                        Err(e) => self.status = crate::app::SaveStatus::Failed(crate::localized_format!("新建失败：{}", "Could not create document: {}", crate::settings::diagnostic(&e.to_string()))),
                    }
                }
                Change::Rename { file, title } => {
                    let Some(id) = self.table_row_doc(folder, &file) else { continue };
                    self.rename_ahead(&id, &id, &title, cx);
                    self.settle_tree_writes(cx);
                    let from = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let to = self.store.file_path(&id).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
                    state.update(cx, |s, _| s.folder_renamed(&from, &to, &title));
                }
                Change::Trash { rec, file } => if let Some(id) = self.table_row_doc(folder, &file) {
                    if let Some(o) = self.folder_page.tables.0.borrow_mut().get_mut(folder) { o.trashed.insert(rec, id.clone()); }
                    trash.push(id)
                },
                Change::Props { .. } => {}
            }
        }
        if !trash.is_empty() { self.delete_docs(&trash, window, cx); }
        self.entries.set(self.store.list());
        self.sort();
        state.update(cx, |s, _| s.folder_settled());
        cx.notify();
    }
}
