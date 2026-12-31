use crate::app::{View, Workspace};
use crate::design::Pointer;
use crate::settings::{display_title, tr};
use crate::ui::{TipExt, TitleBarExt, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};

#[derive(Clone, Copy)]
enum Make { Doc, Markdown, Table, Board, Folder }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sub { Template, Import }

#[derive(Default)]
pub(crate) struct CreateNav {
    sub: Option<Sub>,
    sel: Option<usize>,
    sub_sel: Option<usize>,
    row: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    template_row: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    sub_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    focus: Option<FocusHandle>,
    back: Option<FocusHandle>,
}

impl CreateNav {
    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus.as_ref().is_some_and(|f| f.is_focused(window))
    }
}

impl Workspace {
    pub(crate) fn create_doc(&mut self, markdown: bool, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.create_titled(markdown, parent, String::new(), window, cx);
    }

    pub(crate) fn create_titled(&mut self, markdown: bool, parent: Option<String>, title: String, window: &mut Window, cx: &mut Context<Self>) {
        self.create_menu = None;
        if !self.quick_note && self.still_loading(cx) { return }
        let (m, p, t) = (markdown, parent.clone(), title.clone());
        if !self.save_before(cx, move |w, window, cx| w.create_titled(m, p.clone(), t.clone(), window, cx)) { return; }
        let file_before = self.store.track_file_changes();
        let doc = crate::model::Document { title: crate::model::RichText::plain(title), ..Default::default() };
        let made = if parent.is_some() {
            if markdown { self.store.create_markdown_in(&doc, "", parent.as_deref()) } else { self.store.create_from_in(&doc, parent.as_deref()) }
        } else if markdown {
            self.store.create_markdown(&doc, "").and_then(|id| {
                if let Some(p) = &parent { self.store.set_parent(&id, Some(p))?; }
                Ok(id)
            })
        } else {
            self.store.create_from(&doc).and_then(|id| {
                if let Some(p) = &parent { self.store.set_parent(&id, Some(p))?; }
                Ok(id)
            })
        };
        match made {
            Ok(id) => {
                self.search_open = false;
                self.doc_info = None;
                self.entries.set(self.store.list());
                self.sort();
                self.reveal_and_scroll_in_tree(&id, window, cx);
                self.search.update(cx, |s, cx| s.set_text("", cx));
                self.open(&id, window, cx);
                if let Some(ed) = &self.editor { { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); } }
                self.set_pref(|p| p.last_new = if markdown { "markdown" } else { "doc" }.into(), cx);
            }
            Err(e) => if !self.handle_lock_error(&e, parent.as_deref().unwrap_or(""), false, cx) && !self.handle_crypto_error(&e, cx) {
                let msg = crate::localized_format!("新建失败：{}", "Could not create document: {}", crate::settings::diagnostic(&e.to_string()));
                self.status = crate::app::SaveStatus::Failed(msg.clone());
                self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
            },
        }
        self.remember_files(file_before, crate::settings::tr(if markdown { "新建 Markdown" } else { "新建文档" }, if markdown { "New Markdown" } else { "New document" }));
        cx.notify();
    }

    pub(crate) fn create_board(&mut self, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.create_menu = None;
        let p = parent.clone();
        if !self.save_before(cx, move |w, window, cx| w.create_board(p.clone(), window, cx)) { return; }
        let file_before = self.store.track_file_changes();
        match self.store.create_board_in(crate::settings::text("未命名画板"), &crate::whiteboard::Board::default(), parent.as_deref()) {
            Ok(id) => {
                self.search_open = false;
                self.doc_info = None;
                self.entries.set(self.store.list());
                self.sort();
                self.reveal_and_scroll_in_tree(&id, window, cx);
                self.search.update(cx, |s, cx| s.set_text("", cx));
                self.open(&id, window, cx);
            }
            Err(e) => if !self.handle_lock_error(&e, parent.as_deref().unwrap_or(""), false, cx) && !self.handle_crypto_error(&e, cx) {
                let msg = crate::localized_format!("新建失败：{}", "Could not create document: {}", crate::settings::diagnostic(&e.to_string()));
                self.status = crate::app::SaveStatus::Failed(msg.clone());
                self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
            },
        }
        self.remember_files(file_before, tr("新建画板", "New board"));
        cx.notify();
    }

    pub(crate) fn create_table(&mut self, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.create_menu = None;
        let p = parent.clone();
        if !self.save_before(cx, move |w, window, cx| w.create_table(p.clone(), window, cx)) { return; }
        let file_before = self.store.track_file_changes();
        match self.store.create_table_in(crate::settings::text("未命名数据库"), &crate::table::blank_base(), parent.as_deref()) {
            Ok(id) => {
                self.search_open = false;
                self.doc_info = None;
                self.entries.set(self.store.list());
                self.sort();
                self.reveal_and_scroll_in_tree(&id, window, cx);
                self.search.update(cx, |s, cx| s.set_text("", cx));
                self.open(&id, window, cx);
            }
            Err(e) => if !self.handle_lock_error(&e, parent.as_deref().unwrap_or(""), false, cx) && !self.handle_crypto_error(&e, cx) {
                let msg = crate::localized_format!("新建失败：{}", "Could not create document: {}", crate::settings::diagnostic(&e.to_string()));
                self.status = crate::app::SaveStatus::Failed(msg.clone());
                self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
            },
        }
        self.remember_files(file_before, tr("新建数据库", "New database"));
        cx.notify();
    }

    pub(crate) fn quick_markdown(&self, parent: Option<&str>) -> bool {
        let dir = match parent.map(|p| (p, crate::shared_store::top_of_row(p))) {
            Some((_, Some(key))) => self.store.top_path(key),
            Some((p, None)) => self.store.folder_dir(Some(p)),
            None => self.store.folder_dir(None),
        };
        crate::settings::quick_new_markdown_in(dir.is_some_and(|d| fdl_core::markdown::markdown_by_default(&d)))
    }

    pub(crate) fn creation_parent(&self) -> Option<String> {
        if self.view == View::Folder { self.folder_current.clone() }
        else if self.view == View::Doc { self.current.as_ref().map(|id| self.row_of(id)).and_then(|id| self.entries.iter().find(|e| e.id == id)).and_then(|e| e.meta.parent.clone()) }
        else { None }
    }

    pub(crate) fn open_folder(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(note) = self.entries.iter().find(|e| e.id == id).and_then(|e| e.note.clone()) { return self.try_open(&note, window, cx); }
        let target = id.to_string();
        if !self.save_before(cx, move |w, window, cx| { w.open_folder(&target, window, cx); }) { return false; }
        self.editor = None;
        if let Some(previous) = self.current.take() && self.document_peers(&previous, window, cx).is_empty() { self.store.forget_loaded(&previous); }
        if self.folder_current.as_deref() != Some(id) { self.reset_folder_scroll(); }
        crate::folder_page::release_visits(Some(id));
        self.hold_visit(id);
        if let Some(meta) = { let _s = crate::devtools::span("folder-touch"); self.store.touch(id) } && self.entries.iter().any(|e| e.id == id) {
            self.edit_rows_everywhere(cx, |rows| if let Some(entry) = rows.iter_mut().find(|e| e.id == id) { entry.meta = meta; });
        }
        self.schedule_view_state(cx);
        if self.manual_page_sort() { let _s = crate::devtools::span("manual-order"); self.prepare_manual_order(false, cx); }
        self.folder_current = Some(id.to_string());
        self.view = View::Folder;
        self.row_menu = None;
        self.create_menu = None;
        self.doc_menu = false;
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(crate) fn new_folder(&mut self, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) { return }
        let file_before = self.store.track_file_changes();
        self.create_menu = None;
        match self.store.create_folder(tr("未命名文件夹", "Untitled folder"), parent.as_deref()) {
            Ok(id) => {
                self.entries.set(self.store.list()); self.sort();
                if let Some(p) = parent { self.expanded.insert(p); }
                self.reveal_and_scroll_in_tree(&id, window, cx);
                if self.open_folder(&id, window, cx) {
                    self.start_rename(&id, window, cx);
                }
            }
            Err(e) => if !self.handle_lock_error(&e, parent.as_deref().unwrap_or(""), false, cx) && !self.handle_crypto_error(&e, cx) {
                self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx);
            },
        }
        self.remember_files(file_before, crate::settings::tr("新建文件夹", "New folder"));
        cx.notify();
    }

    pub(crate) fn render_create_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::design::{MenuItem, Popover, menu_w};
        let nav = &self.create_nav;
        let Some((parent, pos, _)) = self.create_menu.clone() else {
            if let (Some(f), Some(back)) = (&nav.focus, &nav.back) && f.is_focused(window) { window.focus(back, cx); }
            return None;
        };
        let header_new = ["create-folder", "doc-new"].iter().any(|k| self.folder_page.anchor(k).is_some_and(|b| crate::design::hang(b, crate::design::Align::End, None).0 == pos));
        let phone_new = self.folder_page.anchor("phone-new").is_some_and(|b| point(b.right(), b.top() - px(8.)) == pos);
        let corner = if header_new { Anchor::TopRight } else if phone_new { Anchor::BottomRight } else { Anchor::TopLeft };
        let doc_new = self.create_menu.as_ref().is_some_and(|m| m.2 == "doc-new");
        let tab_row = self.create_tab_row();
        let parent = if doc_new { parent } else { Some(parent?) };
        let o = tab_row as usize;
        let (sel, sub, n) = (nav.sel, nav.sub, Self::create_list().len());
        let made = self.create_rows(parent.clone(), cx);
        let hover_sub = |open: Option<Sub>| crate::design::sub_hover(cx.listener(move |w: &mut Workspace, hovered: &bool, _, cx| {
            if *hovered && w.create_nav.sub != open { w.create_nav.sub = open; w.create_nav.sub_sel = None; cx.notify(); }
        }));
        let (row_at, tpl_at, sub_at) = (nav.row.clone(), nav.template_row.clone(), nav.sub_bounds.clone());
        if sub.is_none() { sub_at.set(None); }
        let template = MenuItem::new("create-template")
            .leading(div().flex_none().w(px(18.)).flex().justify_center().child(icon("template", 16., crate::design::color::foreground()))).label(tr("从模板新建", "From Template")).submenu(true).open(sub == Some(Sub::Template)).selected(sel == Some(n + o))
            .child(canvas(move |b, _, _| tpl_at.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
            .on_hover(hover_sub(Some(Sub::Template)))
            .on_click(cx.listener(|w, _, _, cx| { w.create_nav.sub = Some(Sub::Template); cx.notify(); }));
        let import = MenuItem::new("create-import")
            .leading(div().flex_none().w(px(18.)).flex().justify_center().child(icon("import", 16., crate::design::color::foreground()))).label(tr("导入", "Import")).submenu(true).open(sub == Some(Sub::Import)).selected(sel == Some(n + o + 1))
            .child(canvas(move |b, _, _| row_at.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
            .on_hover(hover_sub(Some(Sub::Import)))
            .on_click(cx.listener(|w, _, _, cx| { w.create_nav.sub = Some(Sub::Import); cx.notify(); }));
        let focus = nav.focus.clone();
        let menu = Popover::new("create-items").menu().fit(crate::design::room(pos, corner)).w(px(menu_w::SM))
            .when_some(focus, |d, f| d.track_focus(&f))
            .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| if w.create_menu_key(&ev.keystroke.key, window, cx) { cx.stop_propagation(); }))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if sub_at.get().is_none_or(|b| !b.contains(&ev.position)) { w.create_menu = None; cx.notify(); }
            }))
            .when(tab_row, |m| m.child(MenuItem::new("create-new-tab")
                .leading(div().flex_none().w(px(18.)).flex().justify_center().child(icon("plus", 16., crate::design::color::foreground())))
                .label(tr("新标签页", "New Tab")).shortcut(crate::shortcuts::hint("tabs::NewTab", "⌘ + T")).selected(sel == Some(0))
                .on_hover(hover_sub(None))
                .on_click(cx.listener(|w, _, window, cx| { w.create_menu = None; w.new_tab(None, true, window, cx); cx.notify(); })))
                .child(crate::design::MenuSeparator::new()))
            .children(made.into_iter().enumerate().map(|(i, r)| r.selected(sel == Some(i + o)).on_hover(hover_sub(None))))
            .child(crate::design::MenuSeparator::new()).child(template).child(import);
        let mut out = div().child(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu)).with_priority(3));
        let row = match sub { Some(Sub::Template) => nav.template_row.get(), Some(Sub::Import) => nav.row.get(), None => None };
        if let (Some(which), Some(row)) = (sub, row) {
            let record = nav.sub_bounds.clone();
            let sub_sel = nav.sub_sel;
            let items = if which == Sub::Template { self.template_items(parent, cx) } else { self.import_items(parent, cx) };
            let rows = items.into_iter().enumerate().map(|(i, r)| r.selected(sub_sel == Some(i)));
            let menu = Bounds::new(point(row.left() - px(crate::design::menu::PAD), row.top() - px(crate::design::menu::PAD)), size(px(menu_w::SM), px(0.)));
            out = out.child(deferred(crate::design::beside(menu, 4., false).child(
                Popover::new(if which == Sub::Template { "create-template-menu" } else { "create-import-menu" }).menu().submenu().w(px(menu_w::MD))
                    .child(canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                    .children(rows)
            )).with_priority(3));
        }
        Some(out.into_any_element())
    }

    pub(crate) fn set_create_menu(&mut self, menu: Option<(Option<String>, Point<Pixels>, SharedString)>, window: &mut Window, cx: &mut Context<Self>) {
        self.create_menu = menu;
        let nav = &mut self.create_nav;
        (nav.sub, nav.sel, nav.sub_sel) = (None, None, None);
        if self.create_menu.is_some() {
            let f = nav.focus.get_or_insert_with(|| cx.focus_handle()).clone();
            if !f.is_focused(window) { nav.back = window.focused(cx); }
            window.focus(&f, cx);
        }
        cx.notify();
    }

    pub(crate) fn close_list_menus(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let create = self.create_menu.is_some() && !self.create_nav.focus.as_ref().is_some_and(|f| f.is_focused(window));
        let row = self.row_menu.is_some() && !crate::design::menu_has_focus(window);
        if !row && !create { return false; }
        if row { self.row_menu = None; }
        if create { self.create_menu = None; }
        cx.notify();
        true
    }

    fn create_menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((parent, _, _)) = self.create_menu.clone() else { return false };
        let o = self.create_tab_row() as usize;
        let n = Self::create_list().len() + o;
        let m = match self.create_nav.sub { Some(Sub::Template) => self.template_count(parent.as_deref()), _ => crate::transfer::import_list().len() };
        let step = |at: Option<usize>, len: usize| match key {
            "down" => Some(at.map_or(0, |i| (i + 1).min(len - 1))),
            "up" => Some(at.map_or(len - 1, |i| i.saturating_sub(1))),
            "home" => Some(0),
            _ => Some(len - 1),
        };
        let opens = |i: Option<usize>| match i { Some(i) if i == n => Some(Sub::Template), Some(i) if i == n + 1 => Some(Sub::Import), _ => None };
        let nav = &mut self.create_nav;
        match key {
            "up" | "down" | "home" | "end" => if nav.sub.is_some() { nav.sub_sel = step(nav.sub_sel, m) } else { nav.sel = step(nav.sel, n + 2) },
            "right" if nav.sub.is_none() && opens(nav.sel).is_some() => (nav.sub, nav.sub_sel) = (opens(nav.sel), Some(0)),
            "left" | "escape" if nav.sub.is_some() => { let back = if nav.sub == Some(Sub::Template) { n } else { n + 1 }; (nav.sub, nav.sub_sel, nav.sel) = (None, None, Some(back)) }
            "escape" | "tab" => self.create_menu = None,
            "enter" | "space" => match (nav.sub, nav.sub_sel, nav.sel) {
                (Some(Sub::Import), Some(i), _) => { let pick = crate::transfer::import_list()[i].4; self.run_import(pick, parent, window, cx); }
                (Some(Sub::Template), Some(i), _) => self.pick_template(i, parent, window, cx),
                (None, _, sel) if opens(sel).is_some() => (nav.sub, nav.sub_sel) = (opens(sel), Some(0)),
                (None, _, Some(i)) if i < o => { self.create_menu = None; self.new_tab(None, true, window, cx); }
                (None, _, Some(i)) => { let make = Self::create_list()[i - o].3; self.make(make, parent, window, cx); }
                _ => {}
            },
            "left" | "right" => {}
            _ => return false,
        }
        cx.notify();
        true
    }

    fn create_tab_row(&self) -> bool { self.create_menu.as_ref().is_some_and(|m| m.2 == "doc-new") && self.tabs_on() }

    fn create_list() -> Vec<(&'static str, &'static str, &'static str, Make)> {
        vec![
            ("create-document", "doc", tr("文档", "Document"), Make::Doc),
            ("create-markdown", "markdown", "Markdown", Make::Markdown),
            ("create-table", "datatable", crate::settings::text("数据库"), Make::Table),
            ("create-board", "board", crate::settings::text("画板"), Make::Board),
            ("create-folder", "folder", tr("文件夹", "Folder"), Make::Folder),
        ]
    }

    fn make(&mut self, make: Make, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        (self.row_menu, self.create_menu) = (None, None);
        match make {
            Make::Doc => self.create_doc(false, parent, window, cx),
            Make::Markdown => self.create_doc(true, parent, window, cx),
            Make::Table => self.create_table(parent, window, cx),
            Make::Board => self.create_board(parent, window, cx),
            Make::Folder => self.new_folder(parent, window, cx),
        }
    }

    pub(crate) fn create_rows(&self, parent: Option<String>, cx: &mut Context<Self>) -> Vec<crate::design::MenuItem> {
        Self::create_list().into_iter().map(|(id, kind, label, make)| {
            let parent = parent.clone();
            crate::design::MenuItem::new(id).leading(img(format!("illus/kinds/{kind}.svg")).flex_none().size(px(18.))).label(label)
                .on_click(cx.listener(move |w, _, window, cx| w.make(make, parent.clone(), window, cx)))
        }).collect()
    }

    pub(crate) fn folder_crumbs(&self, id: &str, fold: bool, cx: &mut Context<Self>) -> Div {
        let id = id.to_string();
        let title = self.entries.iter().find(|e| e.id == id).map(|e| display_title(&e.title)).unwrap_or_else(|| tr("文件夹", "Folder").to_string());
        let sep = || div().mx(px(3.)).flex_none().child(icon("chevron-right", 12., crate::ui::crumb_ink()));
        let path: Vec<_> = self.ancestors(&id).into_iter().filter(|e| crate::shared_store::top_of_row(&e.id).is_none()).collect();
        let (from, to) = if fold { (0, path.len()) } else { (1, path.len().saturating_sub(1)) };
        let folds = if fold { !path.is_empty() } else { path.len() > 2 };
        let mut more = folds.then(|| {
            let hidden: Vec<Crumb> = path[from..to].iter().map(|e| (display_title(&e.title), Some(e.id.clone()))).collect();
            self.crumb_more("folder-crumb-more", hidden, cx)
        });
        let link = |key: String, label: String, target: Option<String>| {
            crate::design::focus::focusable(div().id(SharedString::from(format!("folder-crumb-{key}"))).no_drag().flex_none().max_w(px(220.)).px(px(4.)).rounded(px(6.))
                .cursor_control()
                .text_color(crate::ui::crumb_ink()).hover(|s| s.text_color(crate::ui::crumb_page()))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(label).optical())), 6.)
                .on_click(cx.listener(move |w, _, window, cx| match &target { Some(t) => w.open(t, window, cx), None => w.show_view(View::Default, cx) }))
        };
        let root = self.entries.iter().find(|e| e.id == id).map(|e| e.top.clone()).unwrap_or_default();
        let first = link("top".into(), self.folder_name(&root), self.top_crumb(&root)).into_any_element();
        let own = crate::shared_store::top_of_row(&id).is_some();
        let mut crumbs = div().min_w_0().overflow_hidden().flex().items_center().text_size(px(crate::theme::ui_font())).line_height(px(crate::design::text::primary_line())).when(!own, |d| d.child(first));
        for (i, e) in path.iter().enumerate() {
            if folds && i >= from && i < to {
                if let Some(m) = more.take() { crumbs = crumbs.child(sep()).child(m); }
                continue;
            }
            crumbs = crumbs.child(sep()).child(link(e.id.clone(), display_title(&e.title), Some(e.id.clone())));
        }
        crumbs.when(!own, |d| d.child(sep())).child(div().min_w_0().px(px(4.)).overflow_hidden().whitespace_nowrap().text_ellipsis()
            .text_color(crate::ui::crumb_page()).child(ui_text(title).optical()))
    }

    pub(crate) fn default_folder(&self) -> Option<String> {
        self.store.shown_tops().first().map(|r| crate::shared_store::top_row(&r.0))
    }

    pub(crate) fn render_folder(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let id = self.folder_current.clone().unwrap_or_default();
        let header = self.topbar(&id, window, cx);
        let banner = self.e2ee_banner(24., cx);
        let crypto_banner = (self.store.is_encrypted(&id) && !self.store.is_unlocked(&id)).then(|| {
            let folder_name = self.entries.iter().find(|e| e.id == id).map(|e| display_title(&e.title)).unwrap_or_default();
            let target = crate::crypto_ui::CryptoTarget::Folder { id: id.clone(), name: folder_name };
            div()
                .flex_none()
                .mx(px(24.))
                .mb(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(crate::design::R))
                .bg(crate::design::color::muted_half())
                .border_1()
                .border_color(crate::design::color::border())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(crate::design::icon("lock", 14., crate::design::color::warning()).flex_none())
                        .child(
                            div()
                                .text_size(px(crate::theme::ui_font()))
                                .text_color(crate::theme::Theme::text())
                                .child(crate::ui::ui_text(tr("此文件夹已加密，解锁后可打开或新建加密文档", "This folder is encrypted — unlock to open or create documents"))),
                        ),
                )
                .child(
                    crate::design::Button::primary("folder-crypto-unlock")
                        .sized(crate::design::ButtonSize::Sm)
                        .label(tr("解锁", "Unlock"))
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.open_crypto_dialog(crate::crypto_ui::CryptoDialogKind::Unlock, target.clone(), window, cx);
                        })),
                )
        });
        let children = self.level_entries(Some(&id));
        let view = self.page_view(&id, &children, cx);
        if view.is_none_or(|v| v == crate::masonry::PageView::Masonry) {
            let body = self.render_masonry(&id, &children, window, cx).unwrap_or_else(|| div().flex_1().into_any_element());
            return div().size_full().flex().flex_col().child(header).children(banner).children(crypto_banner).child(body).into_any_element();
        }
        if view == Some(crate::masonry::PageView::Table) {
            let body = self.render_folder_table(&id, window, cx);
            return div().size_full().flex().flex_col().child(header).children(banner).children(crypto_banner).child(body).into_any_element();
        }
        let grid = view == Some(crate::masonry::PageView::Grid) && !children.is_empty();
        let body = if children.is_empty() && self.first_downloading(&id, cx) {
            let avail = (self.pane_w(window) - 48.).max(1.);
            let n = (((avail + 16.) / (200. + 16.)).floor() as usize).clamp(1, 6);
            let col_w = (avail - 16. * (n - 1) as f32) / n as f32;
            div().pt(px(8.)).px(px(24.)).child(self.skeleton_cards(n * 2, 0, n, col_w, col_w * 6. / 5., 16., window)).into_any_element()
        } else if children.is_empty() {
            crate::trash::empty_state("illus/empty-list.svg", tr("这个文件夹还是空的", "This folder is empty")).into_any_element()
        } else {
            let items = if grid { self.render_page_grid(&children, window, cx) } else { self.render_page_list(&children, cx) };
            self.page_keys(items, children.iter().map(|e| e.id.clone()).collect(), window, cx)
        };
        div().size_full().flex().flex_col().child(header).children(banner).children(crypto_banner).when(!grid, |d| d.child(div().h(px(8.)).flex_none())).child(body).into_any_element()
    }

    pub(crate) fn folder_row_menu(&self, m: crate::app::RowMenu, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (doc, folder, rename, dup, mv, del, win, cm) = (m.id.clone(), m.id.clone(), m.id.clone(), m.id.clone(), m.id.clone(), m.id.clone(), m.id.clone(), m.id.clone());
        let (tpl, pin) = (m.id.clone(), m.id.clone());
        let pinned = self.entries.iter().any(|e| e.id == m.id && e.meta.pinned);
        let folder_name = self.entries.iter().find(|e| e.id == m.id).map(|e| display_title(&e.title)).unwrap_or_default();
        let lock_by = self.store.lock_of(&m.id);
        let lock_id = m.id.clone();
        let lock_ws = cx.entity().downgrade();
        let crypto_items = self.crypto_menu_items(crate::crypto_ui::CryptoTarget::Folder { id: m.id.clone(), name: folder_name }, cx);
        let row = |id: &'static str, glyph: &'static str, label: &'static str| crate::design::MenuItem::new(id).icon(glyph).label(label);
        let pos = m.pos;
        let create = m.from.is_none();
        let page = m.from.as_deref() == Some(crate::folder_page::header::TB_MORE);
        let sub = crate::folder_page::row_sort_sub();
        let menu = crate::design::Popover::new("folder-row-menu").menu().fit(crate::design::viewport_room()).w(px(crate::design::menu_w::SM))
            .on_mouse_down_out(cx.listener(|w, ev: &MouseDownEvent, _, cx| { if crate::folder_page::in_sort_sub(ev.position) { return } w.row_menu = None; cx.notify(); }))
            .on_mouse_move(self.sort_sub_shut(sub.clone(), cx))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| { w.row_menu = None; cx.notify(); }))
            .when(page, |d| d.child(row("fr-batch", "batch", crate::settings::text("批量管理"))
                .on_click(cx.listener(|w, _, _, cx| { w.row_menu = None; w.batch = Some(vec![]); w.batch_top = None; w.folder_page.view_menu = false; cx.notify(); }))))
            .when(create, |d| d
                .child(row("fr-new-doc", "doc", tr("新建文档", "New document")).on_click(cx.listener(move |w, _, window, cx| { w.row_menu = None; w.create_doc(false, Some(doc.clone()), window, cx); })))
                .child(row("fr-new-folder", "folder", tr("新建文件夹", "New folder")).on_click(cx.listener(move |w, _, window, cx| { w.row_menu = None; w.new_folder(Some(folder.clone()), window, cx); }))))
            .child(row("fr-tab", "plus", tr("在新标签页中打开", "Open in New Tab")).on_click(cx.listener({ let id = win.clone(); move |w, _, window, cx| { w.row_menu = None; w.open_in_new_tab(&id, true, window, cx) } })))
            .child(row("fr-side", "page-width", tr("在右侧打开", "Open to the Side")).on_click(cx.listener({ let id = win.clone(); move |w, _, window, cx| { w.row_menu = None; w.open_to_side(&id, window, cx) } })))
            .child(row("fr-window", "copy", crate::settings::text("在新窗口中打开")).on_click(cx.listener(move |w, _, window, cx| w.open_in_new_window(win.clone(), window, cx))))
            .child(row("fr-comments", "comment", tr("查看评论", "Comments")).on_click(cx.listener(move |w, _, window, cx| w.open_comments_page(Some(cm.clone()), window, cx))))
            .child(row("fr-rename", "pen-line", tr("重命名", "Rename")).on_click(cx.listener(move |w, _, window, cx| w.start_rename(&rename, window, cx))))
            .child(row("fr-copy", "copy", tr("创建副本", "Duplicate")).on_click(cx.listener(move |w, _, window, cx| w.duplicate_doc(&dup, window, cx))))
            .when(self.can_save_as_template(&tpl), |d| d.child(row("fr-template", "template", tr("存为模板", "Save as Template")).on_click(cx.listener(move |w, _, _, cx| w.save_as_template(&tpl, cx)))))
            .child(row("fr-move", "folder-input", tr("移动到", "Move to")).on_click(cx.listener(move |w, _, window, cx| w.open_move_checked(vec![mv.clone()], window, cx))))
            .when(!page, |d| d.child(self.folder_sort_row("fr-sort", crate::settings::text("排序"), m.sub, sub.clone(), cx)))
            .when_some(self.store.folder_dir(Some(&m.id)).filter(|_| crate::local_folders::can_reveal()), |d, dir| d.child(row("fr-reveal", "folder", crate::local_folders::show_in_files()).on_click(cx.listener(move |w, _, _, cx| { w.row_menu = None; cx.reveal_path(&dir); cx.notify(); }))))
            .when_some(self.store.folder_dir(Some(&m.id)).filter(|_| crate::folder_zip::offered()), |d, dir| d.child(row("fr-zip", "export", crate::folder_zip::label()).on_click(cx.listener(move |w, _, window, cx| w.export_folder_zip(dir.clone(), window, cx)))))
            .children(crate::copy_path::items(&m.id, true, cx))
            .child(row("fr-pin", if pinned { "pin-off" } else { "pin" }, if pinned { crate::settings::text("从“置顶”移除") } else { crate::settings::text("添加到“置顶”") })
                .on_click(cx.listener(move |w, _, _, cx| w.toggle_pin(&pin, cx))))
            .child(crate::design::MenuSeparator::new())
            .child(crate::lock_ui::build_folder_lock_menu_item("fr-lock", lock_by.as_ref(), false, move |on, _, cx| {
                let _ = lock_ws.update(cx, |w, cx| { w.row_menu = None; w.toggle_lock(&lock_id, on, cx); });
            }))
            .children(crypto_items)
            .child(crate::design::MenuSeparator::new())
            .child(row("fr-delete", "bin", tr("删除", "Delete")).on_click(cx.listener(move |w, _, _, cx| w.ask_delete(&del, cx))));
        let mut out = vec![deferred(anchored().anchor(m.corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu)).with_priority(2).into_any_element()];
        out.extend(self.folder_sort_sub(&m.id, m.sub, sub, cx));
        out
    }
}

pub(crate) type Crumb = (String, Option<String>);

impl Workspace {
    pub(crate) fn crumb_more(&self, key: &'static str, hidden: Vec<Crumb>, cx: &mut Context<Self>) -> crate::design::focus::Focusable {
        let path = hidden.iter().map(|c| c.0.as_str()).collect::<Vec<_>>().join(" / ");
        let open = self.crumb_menu.is_some();
        crate::design::focus::focusable(div().id(key).no_drag().relative().flex_none().size(px(20.)).flex().items_center().justify_center().rounded(px(4.)).cursor_control()
            .text_color(crate::ui::crumb_ink()).hover(|s| s.text_color(crate::ui::crumb_page())).when(open, |d| d.text_color(crate::ui::crumb_page()))
            .child(self.folder_page.track(key)).child("…")
            .when(!open, |d| d.tip(&path, None)), 4.)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
                let Some(b) = w.folder_page.anchor(key) else { return };
                let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, None);
                w.crumb_menu = if w.crumb_menu.is_some() { None } else { Some((hidden.clone(), pos, corner)) };
                cx.notify();
            }))
    }

    pub(crate) fn render_crumb_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (items, pos, corner) = self.crumb_menu.clone()?;
        let menu = crate::design::Popover::new("crumb-menu").menu().fit(crate::design::room(pos, corner)).w(px(crate::design::menu_w::SM))
            .on_mouse_down_out(cx.listener(|w, _, _, cx| { w.crumb_menu = None; cx.notify(); }))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| { w.crumb_menu = None; cx.notify(); }))
            .children(items.into_iter().enumerate().map(|(i, (label, target))| crate::design::MenuItem::new(("crumb-item", i)).label(label)
                .on_click(cx.listener(move |w, _, window, cx| {
                    w.crumb_menu = None;
                    match &target { Some(t) => { w.open(t, window, cx); } None => w.show_view(View::Default, cx) }
                    cx.notify();
                }))));
        Some(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu)).with_priority(3).into_any_element())
    }

    pub(crate) fn top_crumb(&self, key: &str) -> Option<String> {
        let row = crate::shared_store::top_row(key);
        self.entries.iter().any(|e| e.id == row).then_some(row)
    }
}
