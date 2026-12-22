use crate::app::Workspace;
use crate::settings::display_title;
use crate::store::PageWidth;
use crate::design::{MenuItem, MenuSeparator, Popover, menu};
use crate::design::Pointer;
use gpui::{prelude::FluentBuilder, *};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DocSub {
    Width,
    View,
    Copy,
    Export,
}

const MENU_W: f32 = crate::design::menu_w::MD;
const PAD: f32 = menu::PAD;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item { Setup, View, Read, Typewriter, Paragraph, FocusToggle, Refs, Mark, OnTop, Find, IndentAll, Move, Pin, Child, Window, Copy, Template, CopyMenu, Export, CopyMd, CopyPath, CopyRel, Print, Info, History, PageComment, Comments, Delete, Shortcuts, Settings, Rule }

#[derive(Clone, Copy, PartialEq)]
enum Page { Doc, Board, BoardFile, Table }

fn items(page: Page, child: bool) -> Vec<Item> {
    use Item::*;
    let child: &[Item] = if child { &[Child] } else { &[] };
    let top_rule: &[Item] = if crate::on_top::SUPPORTED { &[OnTop, Rule] } else { &[] };
    let top: &[Item] = if crate::on_top::SUPPORTED { &[OnTop] } else { &[] };
    let list: Vec<&[Item]> = match page {
        Page::Doc => vec![&[Setup, View], top, &[Find, Rule, Move, Pin], child, &[Rule, Window, Copy, Template, Rule, CopyMenu, Export, Rule, Info, History, PageComment, Comments, Rule, Delete, Rule, Shortcuts, Settings]],
        Page::Board => vec![&[View], top, &[Rule, Move, Pin], child, &[Rule, Window, Copy, Template, Rule, CopyMenu, Export, Rule, Info, History, Rule, Delete, Rule, Settings]],
        Page::BoardFile => vec![top_rule, &[Move, Pin, Rule, Window, Copy, Template, Rule, CopyMenu, Export, Rule, Info, History, Rule, Delete, Rule, Settings]],
        Page::Table => vec![top_rule, &[Move, Pin, Rule, Window, Copy, Template, Rule, CopyMenu, Rule, History, Rule, Delete, Rule, Settings]],
    };
    let copy = !sub_items(page).copy.is_empty();
    let list: Vec<Item> = list.concat().into_iter().filter(|i| copy || *i != CopyMenu).collect();
    tidy(list)
}

struct SubItems { view: Vec<Item>, copy: Vec<Item> }

fn sub_items(page: Page) -> SubItems {
    use Item::*;
    let view: Vec<Item> = match page {
        Page::Doc => vec![Read, Typewriter, Paragraph, FocusToggle, Rule, Refs, Mark],
        Page::Board => vec![Read, Rule, Refs],
        Page::BoardFile | Page::Table => vec![],
    };
    let copy: Vec<Item> = if matches!(page, Page::Doc | Page::Board) { vec![CopyMd, CopyPath, CopyRel] } else { vec![CopyPath, CopyRel] };
    SubItems { view, copy }
}

fn tidy(list: Vec<Item>) -> Vec<Item> {
    let mut out: Vec<Item> = vec![];
    for i in list { if i != Item::Rule || out.last().is_some_and(|l| *l != Item::Rule) { out.push(i) } }
    while out.last() == Some(&Item::Rule) { out.pop(); }
    out
}

fn menu_item(id: &'static str, ic: &'static str, label: impl Into<SharedString>, sub: bool, open: bool) -> MenuItem {
    MenuItem::new(id).icon(ic).label(crate::settings::label(label.into())).submenu(sub).open(open)
}

pub(crate) fn sub_item(id: &'static str, label: &'static str) -> MenuItem {
    MenuItem::new(id).label(crate::settings::label(label))
}

fn divider() -> MenuSeparator { MenuSeparator::new() }

pub(crate) fn on_ws(cx: &Context<Workspace>, f: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static) -> impl Fn(&mut Window, &mut App) + 'static {
    let ws = cx.entity().downgrade();
    move |_, cx| { let _ = ws.update(cx, |w, cx| f(w, cx)); }
}

impl Workspace {
    fn board_files(&mut self, scene: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        let Some(view) = self.editor.as_ref().and_then(|e| e.read(cx).board_view()) else { return };
        view.update(cx, |v, cx| if scene { crate::board::chrome::export::save_scene(v, window, cx) } else { crate::board::chrome::export::open(v, window, cx) });
        cx.notify();
    }

    pub(crate) fn close_doc_menu(&mut self, cx: &mut Context<Self>) {
        self.doc_menu = false;
        self.doc_sub = None;
        cx.notify();
    }

    pub fn set_page_width(&mut self, width: PageWidth, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else { return };
        if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
            e.meta.width = Some(width);
        }
        let _ = self.store.set_width(&id, width);
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.page_width = Some(width);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub(crate) fn doc_of(&mut self, id: &str, cx: &mut Context<Self>) -> Option<crate::model::Document> {
        if self.current.as_deref() == Some(id) {
            self.flush(cx);
            return self.editor.as_ref().map(|ed| ed.read(cx).core.committed_doc().into_owned());
        }
        self.store.load(id).ok()
    }

    pub fn duplicate_doc(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        self.row_menu = None;
        self.copy_docs(&[id.to_string()], true, crate::settings::tr("创建副本", "Duplicate"), window, cx);
    }

    pub fn ask_convert(&mut self, id: &str, markdown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        self.row_menu = None;
        if let Some(by) = self.store.lock_of(id) {
            self.show_locked_refused(id, &by, cx);
            return;
        }
        if self.current.as_deref() == Some(id) {
            let retry = id.to_string();
            if !self.save_before(cx, move |w, window, cx| w.ask_convert(&retry, markdown, window, cx)) { return; }
        }
        if !self.document_peers(id, window, cx).is_empty() {
            self.show_toast_kind(crate::ui::ToastKind::Error, crate::settings::tr("请先关闭正在编辑这篇文档的其他窗口，再转换", "Close the other windows editing this document first, then convert it"), cx);
            return;
        }
        let losses = if !markdown { vec![] } else {
            match self.store.load(id) {
                Ok(doc) => crate::markdown::losses(&doc),
                Err(e) => return self.convert_failed(id, &e, cx),
            }
        };
        if losses.is_empty() { return self.convert_doc(id, markdown, window, cx); }
        self.confirm = Some(crate::app::Confirm::Convert { id: id.to_string(), markdown, losses });
        cx.notify();
    }

    pub(crate) fn convert_doc(&mut self, id: &str, markdown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.file_task_busy() || self.file_history.busy || self.tree_writes_pending() { return; }
        let open = self.current.as_deref() == Some(id);
        if open {
            let retry = id.to_string();
            if !self.save_before(cx, move |w, window, cx| w.convert_doc(&retry, markdown, window, cx)) { return; }
        }
        if let Err(e) = self.store.convert(id, markdown) { return self.convert_failed(id, &e, cx); }
        if open {
            self.save_task = None;
            self.unsaved = false;
            self.current = None;
            self.editor = None;
            self.editor_sub = None;
        }
        let (entries, trash) = (self.store.list(), self.store.list_trash());
        self.sync_peers(cx, &entries, Some(&trash));
        self.entries.set(entries);
        self.trash = trash;
        self.sort();
        if open {
            let view = self.view;
            self.open(id, window, cx);
            self.view = view;
        }
        let warnings = self.store.take_warnings();
        if warnings.is_empty() { self.show_toast(if markdown { crate::settings::tr("已转换为 Markdown", "Converted to Markdown") } else { crate::settings::tr("已转换为 Oh My Notes 文档", "Converted to an Oh My Notes document") }, cx); }
        else { self.show_toast_kind(crate::ui::ToastKind::Error, &warnings.iter().map(|s| crate::settings::diagnostic(s)).collect::<Vec<_>>().join(crate::settings::tr("；", "; ")), cx); }
        cx.notify();
    }

    fn convert_failed(&mut self, id: &str, e: &anyhow::Error, cx: &mut Context<Self>) {
        if self.handle_lock_error(e, id, false, cx) { return; }
        let msg = crate::localized_format!("转换失败：{}", "Could not convert document: {}", crate::settings::diagnostic(&e.to_string()));
        self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
        self.status = crate::app::SaveStatus::Failed(msg);
        cx.notify();
    }

    pub(crate) fn copy_docs(&mut self, ids: &[String], open: bool, label: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.file_task_busy() || self.file_history.busy { return; }
        let later = ids.to_vec();
        if self.after_tree_writes(move |w, window, cx| w.copy_docs(&later, open, label, window, cx)) { return; }
        crate::table::flush_all(cx);
        let retry = ids.to_vec();
        if !self.save_before(cx, move |w, window, cx| w.copy_docs(&retry, open, label, window, cx)) { return; }
        let ids = crate::tree::Tree::new(&self.entries).outermost(ids);
        let current = self.current.clone().zip(self.editor.as_ref().map(|e| e.read(cx).core.committed_doc().title.text.clone()));
        let mut writers: Vec<(String, u64, crate::store::Store, Vec<(String, String)>)> = vec![];
        for id in ids.iter().filter(|id| crate::shared_store::top_of_row(id).is_none()) {
            let title = match &current { Some((c, t)) if c == id => t.clone(), _ => self.entries.iter().find(|e| &e.id == id).map(|e| e.title.clone()).unwrap_or_default() };
            let job = (id.clone(), crate::localized_format!("{} 副本", "{} copy", display_title(&title)));
            let Some(key) = self.store.top_of(id) else { continue };
            match writers.iter_mut().find(|(k, _, _, _)| *k == key) {
                Some((_, _, _, v)) => v.push(job),
                None => if let Some((k, n, w)) = self.store.writers(std::slice::from_ref(&key)).pop() { writers.push((k, n, w, vec![job])); },
            }
        }
        if writers.is_empty() { return; }
        let Some(task_guard) = self.store.begin_file_task() else { return };
        let keys = self.sidebar_keys(window, cx);
        let task = cx.background_executor().spawn(async move {
            let (mut made, mut errors, mut changes, mut listed) = (vec![], vec![], vec![], vec![]);
            for (key, n, mut writer, jobs) in writers {
                let journal = writer.track_file_changes();
                for (id, title) in jobs {
                    match writer.duplicate(&id, &title) {
                        Ok(new) => made.push(new),
                        Err(e) => errors.push(crate::localized_format!("创建副本失败：{}", "Could not duplicate document: {}", crate::settings::diagnostic(&e.to_string()))),
                    }
                }
                errors.extend(writer.take_warnings().iter().map(|s| crate::settings::diagnostic(s)));
                let list = writer.list();
                changes.extend(journal.take());
                listed.push((key, n, writer, list));
            }
            (made, errors, changes, listed)
        });
        self.batch = None;
        self.row_menu = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (made, errors, changes, listed) = task.await;
            let _ = this.update_in(cx, move |w, window, cx| {
                let mut entries = None;
                for (key, n, writer, list) in listed { entries = Some(w.store.adopt_written(&key, n, writer, list)); }
                if let Some(entries) = entries {
                    w.sync_peers(cx, &entries, None);
                    w.entries.set(entries);
                    w.sort();
                }
                w.remember_file_changes(changes, label);
                w.sync_sub_pages(cx);
                if !errors.is_empty() {
                    let msg = errors.join("；");
                    w.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
                    w.status = crate::app::SaveStatus::Failed(msg);
                }
                drop(task_guard);
                if open && let [new] = &made[..] { w.reveal_and_scroll_in_tree(new, window, cx); w.open_beside(new, keys, window, cx); }
                cx.notify();
            });
        }).detach();
    }

    pub fn find_in_doc(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        self.land_markdown_rest(cx);
        if let Some(bv) = self.editor.as_ref().and_then(|e| e.read(cx).board_view()) {
            let _ = bv.update(cx, |b, cx| b.open_find_in_drawer(replace, window, cx));
            return;
        }
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| e.open_find(replace, window, cx));
        }
    }

    pub(crate) fn render_doc_menu(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.doc_menu {
            return vec![];
        }
        let Some(id) = self.current.clone() else { return vec![] };
        let entry = self.entries.iter().find(|e| e.id == id);
        let pinned = entry.is_some_and(|e| e.meta.pinned);
        let width = entry.and_then(|e| e.meta.width).unwrap_or_else(crate::settings::page_width);
        let refs_shown = !entry.is_some_and(|e| e.meta.refs_hidden);
        let page = self.editor.as_ref().map_or(Page::Doc, |e| { let e = e.read(cx); if e.table_file { Page::Table } else if e.board_file { Page::BoardFile } else if e.board_open() { Page::Board } else { Page::Doc } });
        let reading = self.reading();
        let typewriter = crate::settings::typewriter();
        let on_top = self.on_top;
        let focus = self.focus_mode.switch();
        let sub = self.doc_sub;
        let hover_sub = |s: Option<DocSub>| {
            crate::design::sub_hover(cx.listener(move |w: &mut Workspace, hovered: &bool, _, cx| {
                if *hovered && w.doc_sub != s {
                    w.doc_sub = s;
                    cx.notify();
                }
            }))
        };
        let sub_bounds = self.doc_sub_bounds.clone();
        let child = matches!(page, Page::Doc | Page::Board) && self.takes_children(&id);
        let read_only_file = entry.is_some_and(|e| e.meta.read_only_file());
        let list: Vec<Item> = items(page, child).into_iter().filter(|i| !(read_only_file && matches!(i, Item::History))).collect();
        let open_sub = |s: DocSub| on_ws(cx, move |w, cx| { w.doc_sub = Some(s); cx.notify(); });
        let mut menu = Popover::new("doc-menu")
            .menu()
            .keyboard(on_ws(cx, |w, cx| w.close_doc_menu(cx)))
            .w(px(MENU_W))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if sub_bounds.get().is_none_or(|b| !b.contains(&ev.position)) {
                    w.close_doc_menu(cx);
                }
            }));
        let paragraph = crate::settings::paragraph_focus();
        let make = |item: Item, stay: Option<DocSub>| -> AnyElement {
            let (pin_id, mv_id, del_id, dup_id, print_id, child_id, window_id) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
            let tpl_id = dup_id.clone();
            let opener = |key: &'static str, glyph: &'static str, label: &'static str, s: DocSub| {
                let open = sub == Some(s);
                menu_item(key, glyph, label, true, open).child(crate::design::record_row(key)).opens(open_sub(s)).on_hover(hover_sub(Some(s))).into_any_element()
            };
            let k = crate::shortcuts::hint;
            match item {
                Item::Rule => divider().into_any_element(),
                Item::Setup => opener("dm-width", "page-width", crate::settings::tr("页面设置", "Page Setup"), DocSub::Width),
                Item::View => opener("dm-view", "eye", crate::settings::tr("视图", "View"), DocSub::View),
                Item::CopyMenu => opener("dm-copy-menu", "copy", crate::settings::text("复制"), DocSub::Copy),
                Item::Export => opener("dm-export", "export", crate::settings::tr("导出", "Export"), DocSub::Export),
                Item::Read => menu_item("dm-read", "eye-open", crate::settings::text("阅读模式"), false, false)
                    .switch(reading)
                    .shortcut(k("workspace::ReadMode", "⌃ + ⌥ + V"))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, window, cx| w.set_mode(!reading, window, cx))).into_any_element(),
                Item::Typewriter => menu_item("dm-typewriter", crate::typewriter::ICON, crate::settings::tr("打字机模式", "Typewriter Mode"), false, false)
                    .switch(typewriter)
                    .shortcut(k("workspace::ToggleTypewriter", if cfg!(target_os = "macos") { "⌘ + Control + T" } else { "Alt + Shift + T" }))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, _, cx| w.set_typewriter(!typewriter, false, cx))).into_any_element(),
                Item::Paragraph => menu_item("dm-paragraph-focus", "pen-line", crate::settings::tr("段落聚焦", "Paragraph Focus"), false, false)
                    .switch(paragraph)
                    .shortcut(k("workspace::ToggleParagraphFocus", "⌘ + ⇧ + F"))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, _, cx| w.set_paragraph_focus(!paragraph, false, cx))).into_any_element(),
                Item::FocusToggle => menu_item("dm-focus-toggle", crate::focus::ICON, if focus { crate::settings::tr("退出专注模式", "Exit Focus Mode") } else { crate::settings::tr("进入专注模式", "Enter Focus Mode") }, false, false)
                    .shortcut(crate::focus::hint())
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, _, cx| { w.close_doc_menu(cx); w.focus_switch(cx) })).into_any_element(),
                Item::Refs => menu_item("dm-refs", "list", crate::settings::text("显示引用列表"), false, false)
                    .switch(refs_shown)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, _, cx| w.ask_refs(!refs_shown, cx))).into_any_element(),
                Item::Mark => menu_item("dm-mark", "pin", crate::settings::tr("标记阅读位置", "Mark Place"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, _, cx| { w.close_doc_menu(cx); if let Some(e) = w.editor.clone() { e.update(cx, |e, cx| e.mark_place(cx)) } })).into_any_element(),
                Item::OnTop => menu_item("dm-on-top", crate::on_top::ICON, crate::settings::tr("窗口保持在最前", "Keep Window on Top"), false, false)
                    .switch(on_top)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, window, cx| w.set_on_top(!on_top, window, cx))).into_any_element(),
                Item::Find => menu_item("dm-find", "text-search", crate::settings::text("查找和替换"), false, false)
                    .shortcut(k("workspace::FindInDoc", "⌘ + F"))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, window, cx| w.find_in_doc(false, window, cx))).into_any_element(),
                Item::Move => menu_item("dm-move", "folder-input", crate::settings::text("移动到"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.close_doc_menu(cx);
                        w.open_move_checked(vec![mv_id.clone()], window, cx);
                    })).into_any_element(),
                Item::Pin => menu_item("dm-pin", if pinned { "pin-off" } else { "pin" }, if pinned { crate::settings::text("从“置顶”移除") } else { crate::settings::text("添加到“置顶”") }, false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.toggle_pin(&pin_id, cx);
                        w.close_doc_menu(cx);
                    })).into_any_element(),
                Item::Child => menu_item("dm-child", "plus", crate::settings::tr("新建子文档", "New child page"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, window, cx| { w.close_doc_menu(cx); w.new_child_checked(&child_id, window, cx); })).into_any_element(),
                Item::Window => menu_item("dm-window", "copy", crate::settings::text("在新窗口中打开"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.close_doc_menu(cx);
                        let (id, opener, main) = (window_id.clone(), w.opener(window), w.frame == crate::quick_note::Frame::Main);
                        cx.defer(move |cx| if main { crate::quick_note::open_document(Some(id), opener, cx) } else { crate::quick_note::show_document(id, None, cx) });
                    })).into_any_element(),
                Item::Copy => menu_item("dm-copy", "copy", crate::settings::text("创建副本"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, window, cx| w.duplicate_doc(&dup_id, window, cx))).into_any_element(),
                Item::Template => menu_item("dm-template", "template", crate::settings::tr("存为模板", "Save as Template"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, _, cx| w.save_as_template(&tpl_id, cx))).into_any_element(),
                Item::CopyMd => menu_item("dm-copy-md", "doc-md", crate::settings::text("复制为 Markdown"), false, false)
                    .shortcut(k("editor::CopyMarkdown", "⌘ + ⇧ + C"))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.close_doc_menu(cx);
                        if let Some(ed) = w.editor.clone() {
                            ed.update(cx, |e, cx| e.copy_markdown(cx));
                            w.show_toast(crate::settings::text("已复制为 Markdown"), cx);
                        }
                    })).into_any_element(),
                Item::CopyPath | Item::CopyRel => {
                    let rel = item == Item::CopyRel;
                    let (key, label, action, keys) = if rel { ("dm-copy-rel", crate::settings::tr("复制相对路径", "Copy Relative Path"), "workspace::CopyRelativePath", "⌘ + ⌥ + ⇧ + R") } else { ("dm-copy-path", crate::settings::tr("复制路径", "Copy Path"), "workspace::CopyPath", "⌘ + ⌥ + ⇧ + C") };
                    menu_item(key, "copy", label, false, false)
                        .shortcut(k(action, keys))
                        .on_hover(hover_sub(stay))
                        .on_click(cx.listener(move |w, _, _, cx| { w.close_doc_menu(cx); w.copy_path(&print_id, rel, cx); })).into_any_element()
                }
                Item::Print => menu_item("dm-print", "printer", crate::settings::text("打印"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, window, cx| w.print_doc(&print_id, window, cx))).into_any_element(),
                Item::IndentAll => menu_item("dm-indent-all", "indent-increase", crate::settings::text("全文首行缩进"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, window, cx| {
                        w.close_doc_menu(cx);
                        if let Some(ed) = w.editor.clone() {
                            ed.update(cx, |e, cx| e.indent_all_paragraphs(window, cx));
                        }
                    })).into_any_element(),
                Item::Info => menu_item("dm-info", "info", crate::settings::text("文档信息"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, window, cx| w.open_doc_info(window, cx))).into_any_element(),
                Item::History => menu_item("dm-history", "restore", crate::settings::tr("版本历史", "Version history"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, window, cx| {
                        w.close_doc_menu(cx);
                        if let Some(id) = w.current.clone() { w.open_history(&id, window, cx) }
                    })).into_any_element(),
                Item::PageComment => menu_item("dm-page-comment", "comment", crate::settings::tr("全文评论", "Comment on page"), false, false)
                    .children(crate::devtools::anchor_probe("dm-page-comment"))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, window, cx| {
                        w.close_doc_menu(cx);
                        if let Some(ed) = w.editor.clone() { ed.update(cx, |e, cx| e.start_page_comment(window, cx)); }
                    })).into_any_element(),
                Item::Comments => menu_item("dm-comments", "comment", crate::settings::tr("历史评论", "Comment history"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.close_doc_menu(cx);
                        if let Some(ed) = w.editor.clone() { ed.update(cx, |e, cx| e.toggle_history(cx)); }
                    })).into_any_element(),
                Item::Delete => menu_item("dm-delete", "bin", crate::settings::text("删除"), false, false)
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(move |w, _, _, cx| w.ask_delete(&del_id, cx))).into_any_element(),
                Item::Shortcuts => menu_item("dm-shortcuts", "keyboard", crate::settings::text("快捷键"), false, false)
                    .shortcut(k("workspace::ToggleShortcuts", "⌘ + /"))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.close_doc_menu(cx);
                        w.shortcuts = true;
                        cx.notify();
                    })).into_any_element(),
                Item::Settings => menu_item("dm-settings", "settings-gear", crate::settings::text("设置"), false, false)
                    .shortcut(k("workspace::OpenSettings", "⌘ + ,"))
                    .on_hover(hover_sub(stay))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.close_doc_menu(cx);
                        w.show_view(crate::app::View::Settings, cx);
                    })).into_any_element(),
            }
        };
        let local = entry.is_some_and(|e| e.meta.local());
        let is_mdz = self.mdz.get(&id).is_some();
        let show_lock = !local && !is_mdz;
        let show_crypto = page == Page::Doc && !read_only_file && !is_mdz;
        let lock_by = show_lock.then(|| self.store.lock_of(&id)).flatten();
        let doc_title = entry.map(|e| display_title(&e.title)).unwrap_or_default();
        for item in &list {
            if *item == Item::Delete && (show_lock || show_crypto) {
                if show_lock {
                    let ws = cx.entity().downgrade();
                    let lock_id = id.clone();
                    menu = menu.child(
                        crate::lock_ui::build_lock_menu_item("dm-lock", lock_by.as_ref(), move |on, _, cx| {
                            let _ = ws.update(cx, |w, cx| { w.close_doc_menu(cx); w.toggle_lock(&lock_id, on, cx); });
                        }).on_hover(hover_sub(None)),
                    );
                }
                if show_crypto {
                    let target = crate::crypto_ui::CryptoTarget::Document { id: id.clone(), title: doc_title.clone() };
                    for ci in self.crypto_menu_items(target, cx) {
                        menu = menu.child(ci.on_hover(hover_sub(None)));
                    }
                }
                menu = menu.child(divider());
            }
            menu = menu.child(make(*item, None));
        }
        let Some(b) = self.more_btn_bounds.get() else { return vec![] };
        let (at, _) = crate::design::hang(b, crate::design::Align::End, None);
        let (right, menu_top) = (at.x, at.y);
        let mut out = vec![
            deferred(anchored().anchor(Anchor::TopRight).position(point(right, menu_top)).child(menu.fit(crate::design::room(point(right, menu_top), Anchor::TopRight))))
                .with_priority(2)
                .into_any_element(),
        ];
        let record = self.doc_sub_bounds.clone();
        record.set(None);
        let recorder = move || {
            let record = record.clone();
            canvas(move |b, _, _| record.set(Some(record.get().map_or(b, |r| r.union(&b)))), |_, _, _, _| {}).absolute().inset_0()
        };
        let ws = cx.entity().downgrade();
        let shut_to = move |to: Option<DocSub>| { let ws = ws.clone(); move |_: &mut Window, cx: &mut App| { let _ = ws.update(cx, |w, cx| { w.doc_sub = to; cx.notify(); }); } };
        let sub_menu = |key: &'static str, rows: Vec<Item>, stay: DocSub, back: Option<DocSub>, w: f32| {
            rows.into_iter().fold(Popover::new(key).menu().submenu().keyboard(shut_to(back)).w(px(w)).child(recorder()), |m, i| m.child(make(i, Some(stay)))).into_any_element()
        };
        let lists = sub_items(page);
        let beside_row = |key: &'static str, el: AnyElement| crate::design::painted_row(key)
            .map(|row| deferred(crate::design::beside_row(row, true).child(el)).with_priority(2).into_any_element());
        let view = || sub_menu("dm-view-menu", lists.view.clone(), DocSub::View, None, crate::design::menu_w::LG);
        let subs: Vec<(&'static str, AnyElement)> = match sub {
            Some(DocSub::View) => vec![("dm-view", view())],
            Some(DocSub::Copy) => vec![("dm-copy-menu", sub_menu("dm-copy-sub", lists.copy.clone(), DocSub::Copy, None, crate::design::menu_w::LG))],
            Some(DocSub::Export) => {
                let (pdf, md, docx, epub, mdz) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
                let mut m = Popover::new("dm-export-menu").menu().submenu().keyboard(shut_to(None)).w(px(crate::design::menu_w::MD)).child(recorder())
                    .when(crate::printing::SUPPORTED, |d| d.child(sub_item("dm-pdf", "PDF").on_click(cx.listener(move |w, _, window, cx| w.export_pdf(&pdf, window, cx)))))
                    .when(page != Page::BoardFile, |d| d.child(sub_item("dm-md", "Markdown").on_click(cx.listener(move |w, _, _, cx| w.open_export_md(&md, cx)))))
                    .when(page == Page::Doc, |d| d
                        .child(sub_item("dm-docx", "Word (.docx)").on_click(cx.listener(move |w, _, window, cx| w.export_docx(&docx, window, cx))))
                        .child(sub_item("dm-epub", "EPUB (.epub)").on_click(cx.listener(move |w, _, window, cx| w.export_epub(&epub, window, cx))))
                        .child(sub_item("dm-mdz", crate::settings::tr("MDZ 单文件 (.mdz)", "MDZ Bundle (.mdz)")).on_click(cx.listener(move |w, _, window, cx| w.export_mdz(&mdz, window, cx)))))
                    .when(matches!(page, Page::Board | Page::BoardFile), |d| d
                        .child(sub_item("dm-board-image", "PNG / SVG…").on_click(cx.listener(|w, _, window, cx| w.board_files(false, window, cx))))
                        .child(sub_item("dm-board-scene", "Excalidraw").on_click(cx.listener(|w, _, window, cx| w.board_files(true, window, cx)))));
                if crate::printing::SUPPORTED { m = m.child(divider()).child(make(Item::Print, Some(DocSub::Export))); }
                vec![("dm-export", m.into_any_element())]
            }
            Some(DocSub::Width) | None => vec![],
        };
        out.extend(subs.into_iter().filter_map(|(key, el)| beside_row(key, el)));
        if sub == Some(DocSub::Width) {
            let indent = (page == Page::Doc).then(|| make(Item::IndentAll, Some(DocSub::Width)));
            let panel = self.width_panel(width, indent, cx).submenu().keyboard(shut_to(None)).child(recorder()).into_any_element();
            out.extend(beside_row("dm-width", panel));
        }
        out
    }

    fn width_panel(&self, current: PageWidth, indent: Option<AnyElement>, cx: &Context<Self>) -> Popover {
        use crate::design::{color, geo};
        let card = |id: &'static str, label: &'static str, w: PageWidth, line: f32| {
            let on = w == current;
            let line_color = if on { color::foreground() } else { color::muted_foreground() };
            div()
                .id(id)
                .min_w(px(64.))
                .h(px(66.))
                .px(px(8.))
                .pt(px(4.))
                .flex()
                .flex_col()
                .items_center()
                .rounded(px(geo().button_r))
                .border_1()
                .border_color(if on { color::ring() } else { color::border() })
                .when(on, |d| d.shadow(vec![crate::design::shadow::ring(color::focus_ring(), 3.)]))
                .bg(color::popover())
                .cursor_control()
                .when(!on, |d| d.hover(|s| s.bg(color::accent())))
                .child(
                    div()
                        .w(px(46.))
                        .h(px(28.))
                        .pt(px(7.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(2.))
                        .rounded(px(2.))
                        .bg(color::muted())
                        .children((0..4).map(move |_| div().w(px(line)).h(px(2.)).flex_none().bg(line_color))),
                )
                .child(
                    div()
                        .mt(px(6.))
                        .whitespace_nowrap()
                        .text_size(px(geo().text_xs))
                        .line_height(px(crate::design::text::secondary_line()))
                        .text_color(if on { color::foreground() } else { color::muted_foreground() })
                        .child(crate::settings::label(label)),
                )
                .on_click(cx.listener(move |ws, _, _, cx| ws.set_page_width(w, cx)))
        };
        let order = [PageWidth::Standard, PageWidth::Wide, PageWidth::Full];
        let at = order.iter().position(|w| *w == current).unwrap_or(0);
        Popover::new("dm-width-panel")
            .on_key_down(cx.listener(move |ws, ev: &KeyDownEvent, _, cx| {
                let to = match ev.keystroke.key.as_str() { "left" | "up" => at.checked_sub(1), "right" | "down" => (at + 1 < order.len()).then_some(at + 1), _ => return };
                if let Some(i) = to { ws.set_page_width(order[i], cx); }
                cx.stop_propagation();
            }))
            .relative()
            .min_w(px(238.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(geo().text_xs))
                    .line_height(px(crate::design::text::secondary_line()))
                    .text_color(color::muted_foreground())
                    .child(crate::settings::text("为当前窗口选择合适页宽")),
            )
            .child(
                div()
                    .w_full()
                    .grid()
                    .grid_cols_min_content(3)
                    .gap(px(12.))
                    .child(card("pw-standard", crate::settings::text("标准"), PageWidth::Standard, 20.))
                    .child(card("pw-wide", crate::settings::text("较宽"), PageWidth::Wide, 28.))
                    .child(card("pw-full", crate::settings::text("全宽"), PageWidth::Full, 38.)),
            )
            .when_some(indent, |d, row| d.child(div().mx(px(PAD - 16.)).mb(px(PAD - 16.)).flex().flex_col().child(divider()).child(row)))
    }
}

pub(crate) fn loss_label(l: crate::markdown::Loss) -> &'static str {
    use crate::markdown::Loss::*;
    use crate::settings::tr;
    match l {
        IconCover => tr("文档图标和封面", "document icon and cover"),
        Colors => tr("文字颜色和背景色", "text and background colors"),
        LineBreaks => tr("段内换行", "line breaks within a paragraph"),
        Align => tr("对齐方式", "alignment"),
        Indent => tr("缩进", "indentation"),
        HeadingNumbers => tr("标题自动编号", "heading numbering"),
        DeepHeadings => tr("七到九级标题", "headings below level 6"),
        CodeOptions => tr("代码块名称和自动换行", "code block names and wrapping"),
        Callout => tr("高亮块", "callouts"),
        Grid => tr("分栏", "columns"),
        Table => tr("表格的合并单元格、单元格背景和格内排版", "merged cells, cell colors and layout inside table cells"),
        ImageSize => tr("图片尺寸和裁剪", "image sizes and cropping"),
        Files => tr("文件和视频卡片", "file and video cards"),
        Objects => tr("提及、日期提醒和按钮", "mentions, date reminders and buttons"),
        Board => tr("画板", "whiteboards"),
        DataTable => tr("数据表", "data tables"),
        Countdown => tr("倒计时", "countdowns"),
        SubPages => tr("子页面列表", "subpage lists"),
        Unknown => tr("无法识别的内容（如书签、电子表格）", "content Oh My Notes doesn't recognize (bookmarks, sheets …)"),
        FrontMatter => tr("文件开头的 YAML 信息（front matter）", "the YAML front matter at the top of the file"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, Page, items};

    #[test]
    fn settings_is_last_in_every_page_menu() {
        for page in [Page::Doc, Page::Board, Page::BoardFile, Page::Table] {
            for child in [false, true] {
                let list = items(page, child);
                assert_eq!(list.last(), Some(&Item::Settings));
                assert!(list.iter().filter(|i| **i == Item::Settings).count() == 1);
            }
        }
    }
}
