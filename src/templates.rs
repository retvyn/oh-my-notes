use crate::app::Workspace;
use crate::design::MenuItem;
use crate::settings::tr;
use gpui::*;

pub(crate) fn folder_name() -> &'static str { tr("模板", "Templates") }

fn zh() -> bool { matches!(crate::settings::lang(), crate::settings::Lang::Zh | crate::settings::Lang::ZhTw) }

impl Workspace {
    pub(crate) fn templates_in(&self, parent: Option<&str>) -> Vec<(String, String, &'static str)> {
        let (_, ids) = self.store.templates_for(parent);
        ids.into_iter().filter_map(|id| {
            let e = self.entries.iter().find(|e| e.id == id)?;
            let kind = if e.meta.folder.is_some() && e.note.is_none() { "folder" } else if e.meta.kind == fdl_core::store::DocKind::Board { "board" }
                else if e.meta.kind == fdl_core::store::DocKind::Table { "datatable" } else if e.meta.markdown { "markdown" } else { "doc" };
            let title = if e.meta.folder.is_some() { e.meta.folder.clone().unwrap_or_default() } else { e.title.clone() };
            Some((id, crate::settings::display_title(&title), kind))
        }).collect()
    }

    pub(crate) fn template_items(&self, parent: Option<String>, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let list = self.templates_in(parent.as_deref());
        let empty = list.is_empty();
        let mut rows: Vec<MenuItem> = list.into_iter().enumerate().map(|(i, (id, title, kind))| {
            let parent = parent.clone();
            MenuItem::new(("create-template", i)).leading(img(format!("illus/kinds/{kind}.svg")).flex_none().size(px(18.))).label(title)
                .on_click(cx.listener(move |w, _, window, cx| w.new_from_template(&id, parent.clone(), window, cx)))
        }).collect();
        let open = MenuItem::new("create-template-folder").icon("folder").label(tr("打开模板文件夹", "Open Templates Folder"));
        let open = if empty { open.description(tr("还没有模板，先把文档存为模板", "No templates yet")) } else { open };
        rows.push(open.on_click(cx.listener(move |w, _, window, cx| w.open_templates_folder(parent.clone(), window, cx))));
        rows
    }

    pub(crate) fn template_count(&self, parent: Option<&str>) -> usize { self.templates_in(parent).len() + 1 }

    pub(crate) fn pick_template(&mut self, i: usize, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        match self.templates_in(parent.as_deref()).get(i) {
            Some((id, _, _)) => { let id = id.clone(); self.new_from_template(&id, parent, window, cx) }
            None => self.open_templates_folder(parent, window, cx),
        }
    }

    pub(crate) fn new_from_template(&mut self, id: &str, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        (self.row_menu, self.create_menu) = (None, None);
        if self.still_loading(cx) { return }
        let (t, p) = (id.to_string(), parent.clone());
        if !self.save_before(cx, move |w, window, cx| w.new_from_template(&t, p.clone(), window, cx)) { return; }
        let file_before = self.store.track_file_changes();
        match self.store.from_template(id, parent.as_deref(), fdl_core::time::now(), zh()) {
            Ok(new) => {
                self.search_open = false;
                self.doc_info = None;
                self.entries.set(self.store.list());
                self.sort();
                if let Some(p) = &parent { self.expanded.insert(p.clone()); }
                self.reveal_and_scroll_in_tree(&new, window, cx);
                let folder = self.entries.iter().any(|e| e.id == new && e.meta.folder.is_some() && e.note.is_none());
                if folder { self.open_folder(&new, window, cx); } else {
                    self.open(&new, window, cx);
                    if let Some(ed) = &self.editor { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
                }
            }
            Err(e) => self.show_toast_kind(crate::ui::ToastKind::Error, &crate::localized_format!("从模板新建失败：{}", "Could not make a page from the template: {}", crate::settings::diagnostic(&e.to_string())), cx),
        }
        for w in self.store.take_warnings() { self.show_toast_kind(crate::ui::ToastKind::Error, &crate::settings::diagnostic(&w), cx); }
        self.remember_files(file_before, tr("从模板新建", "New from template"));
        cx.notify();
    }

    pub(crate) fn open_templates_folder(&mut self, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        (self.row_menu, self.create_menu) = (None, None);
        if self.still_loading(cx) { return }
        let file_before = self.store.track_file_changes();
        let made = self.store.templates_folder(parent.as_deref(), None).ok().flatten().is_none();
        match self.store.templates_folder(parent.as_deref(), Some(folder_name())) {
            Ok(Some(t)) => {
                self.entries.set(self.store.list());
                self.sort();
                self.reveal_and_scroll_in_tree(&t, window, cx);
                self.open_folder(&t, window, cx);
            }
            Ok(None) => {}
            Err(e) => self.show_toast_kind(crate::ui::ToastKind::Error, &crate::settings::diagnostic(&e.to_string()), cx),
        }
        if made { self.remember_files(file_before, tr("新建文件夹", "New folder")); }
        cx.notify();
    }

    pub(crate) fn save_as_template(&mut self, id: &str, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        self.row_menu = None;
        let retry = id.to_string();
        if !self.save_before(cx, move |w, _, cx| w.save_as_template(&retry, cx)) { return; }
        let file_before = self.store.track_file_changes();
        match self.store.save_as_template(id, folder_name()) {
            Ok(_) => {
                self.entries.set(self.store.list());
                self.sort();
                self.show_toast(tr("已存为模板，在「新建 › 从模板新建」里使用", "Saved as a template: find it under New › From Template"), cx);
            }
            Err(e) => self.show_toast_kind(crate::ui::ToastKind::Error, &crate::localized_format!("存为模板失败：{}", "Could not save as a template: {}", crate::settings::diagnostic(&e.to_string())), cx),
        }
        for w in self.store.take_warnings() { self.show_toast_kind(crate::ui::ToastKind::Error, &crate::settings::diagnostic(&w), cx); }
        self.remember_files(file_before, tr("存为模板", "Save as template"));
        cx.notify();
    }

    pub(crate) fn can_save_as_template(&self, id: &str) -> bool {
        if crate::shared_store::top_of_row(id).is_some() { return false }
        self.entries.iter().find(|e| e.id == id).is_some_and(|e| !(e.meta.folder.as_deref().is_some_and(fdl_core::template::is_folder_name) && e.meta.parent.as_deref().is_none_or(|p| crate::shared_store::top_of_row(p).is_some())))
    }
}
