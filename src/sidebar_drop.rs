use fdl_core::vfs::PathExt as _;
use crate::app::Workspace;
use crate::settings::tr;
use gpui::*;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SidebarDropAt { pub parent: Option<String>, pub slot: Option<(usize, usize)>, pub before: Option<String> }

impl SidebarDropAt {
    pub(crate) fn top(parent: Option<String>) -> Self { Self { parent, slot: None, before: None } }
}

fn importable(p: &std::path::Path) -> bool {
    p.fs_is_dir() || crate::local_files::is_markdown_path(p) || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml")) || crate::transfer::is_csv_path(p) || crate::transfer::is_siyuan_zip(p)
}

impl Workspace {
    pub(crate) fn sidebar_drop_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let target = if self.view == crate::app::View::Settings || self.view == crate::app::View::Trash { None } else { self.sidebar_target(at) };
        if target != self.sidebar_drop {
            if let Some(f) = target.as_ref().filter(|t| t.slot.is_none()).and_then(|t| t.parent.as_ref()) { self.folder_drag.kick(f, 3.2); }
            self.sidebar_drop = target;
            cx.notify();
        }
        if self.sidebar_drop.is_some() && let Some(d) = self.folder_page.folders.file_drop.as_mut() { d.leave(); cx.notify(); }
        self.sidebar_drop.is_some()
    }

    pub(crate) fn sidebar_files_dropped(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(target) = self.sidebar_drop.take() else { return };
        let (dirs, files): (Vec<_>, Vec<_>) = paths.into_iter().filter(|p| importable(p)).partition(|p| p.fs_is_dir());
        if dirs.is_empty() && files.is_empty() {
            self.show_toast_kind(crate::ui::ToastKind::Error, tr("支持导入 Markdown、DocxXML 文件和文件夹", "Markdown and DocxXML files and folders can be imported"), cx);
            cx.notify();
            return;
        }
        self.ask_import(crate::app::DropImport::Files(dirs.into_iter().chain(files).collect()), target, cx);
    }

    fn ask_import(&mut self, what: crate::app::DropImport, target: SidebarDropAt, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.confirm = Some(crate::app::Confirm::Import { what, target });
        cx.notify();
    }

    pub(crate) fn drop_place(&self, target: &SidebarDropAt) -> String {
        target.parent.as_ref().and_then(|t| self.entries.iter().find(|e| &e.id == t)).map(|e| crate::settings::display_title(&e.title))
            .unwrap_or_else(|| self.front_top_name())
    }

    pub(crate) fn import_dropped(&mut self, what: crate::app::DropImport, target: SidebarDropAt, window: &mut Window, cx: &mut Context<Self>) {
        let crate::app::DropImport::Files(paths) = what;
        self.import_dropped_files(paths, target, window, cx)
    }

    fn import_dropped_files(&mut self, paths: Vec<PathBuf>, target: SidebarDropAt, window: &mut Window, cx: &mut Context<Self>) {
        let parent = target.parent.clone();
        self.landed_in(parent.as_deref());
        self.import_paths_then(&paths, parent, false, Some(Box::new(move |w, ids| w.place_dropped(ids, &target))), window, cx);
        cx.notify();
    }

    fn place_dropped(&mut self, ids: &[String], target: &SidebarDropAt) {
        let journal = self.store.track_file_changes();
        if target.slot.is_some() {
            for id in ids { let _ = self.store.move_in_tree(id, target.parent.as_deref(), target.before.as_deref()); }
        }
        self.entries.set(self.store.list());
        self.sort();
        self.amend_file_record(ids, journal.take());
    }

    fn landed_in(&mut self, folder: Option<&str>) {
        if let Some(f) = folder { self.expanded.insert(f.to_string()); self.folder_drag.kick(f, 4.5); }
    }

    pub(crate) fn settle_sidebar_drop(&mut self, cx: &App) {
        if self.sidebar_drop.is_some() && !cx.has_active_drag() && !crate::devtools::file_drag() { self.sidebar_drop = None; }
    }

    pub(crate) fn sidebar_drop_zone(&self, list: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        list.on_drag_move(cx.listener(|w, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                let at = ev.event.position;
                if ev.bounds.contains(&at) { w.sidebar_drop_at(at, cx); } else if w.sidebar_drop.take().is_some() { cx.notify(); }
            }))
            .on_drop(cx.listener(|w, paths: &ExternalPaths, window, cx| { w.sidebar_drop_at(window.mouse_position(), cx); w.sidebar_files_dropped(paths.paths().to_vec(), cx) }))
    }
}
