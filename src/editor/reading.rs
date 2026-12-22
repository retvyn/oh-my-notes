use super::view::{Editor, EditorEvent, Menu};
use crate::design::{MenuItem, MenuLabel, MenuSeparator, Pointer as _, Popover};
use crate::editor_theme::Theme;
use crate::store::InfoRow;
use crate::editor_ui::ToastKind;
use gpui::{prelude::FluentBuilder, *};

impl Editor {
    pub fn set_preview(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.preview == on { return }
        self.preview = on;
        cx.notify();
    }

    pub(super) fn read_only_toast(&mut self, cx: &mut Context<Self>) {
        if self.locked {
            cx.emit(EditorEvent::LockedEdit);
            return;
        }
        let t = if let Some(path) = self.html_file.clone() {
            crate::design::Toast::new(ToastKind::Info, crate::settings::tr("HTML 文件只能阅读", "HTML files are read-only"))
                .action(crate::settings::tr("在浏览器中打开", "Open in Browser"), move |_, cx| cx.open_with_system(&path))
        } else if self.preview {
            crate::design::Toast::new(ToastKind::Info, crate::settings::tr("正在查看历史版本", "Viewing an earlier version"))
                .description(crate::settings::tr("返回当前版本后可以编辑", "Return to the current version to edit"))
        } else {
            let me = cx.entity().downgrade();
            crate::design::Toast::new(ToastKind::Info, crate::settings::tr("当前为阅读模式", "Reading mode is on"))
                .action(crate::settings::tr("开始编辑", "Edit"), move |_, cx| { let _ = me.update(cx, |_, cx| cx.emit(EditorEvent::Mode(false))); })
        };
        self.toast_with(t, cx);
    }

    pub fn set_read_only(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.read_only == on {
            return;
        }
        self.read_only = on;
        if self.vim.mode == fdl_core::editor::vim::VimMode::Insert { self.vim.enter_normal(&mut self.core); }
        self.cancel_marked();
        self.ro_doc = on.then(|| self.core.committed_doc().into_owned());
        self.core.break_coalescing();
        self.menu = None;
        self.slash = None;
        self.hover = None;
        self.img.hover = None;
        self.gap_hover = None;
        self.embeds.height_drag = None;
        self.tables.insert = None;
        self.hide_link_card(cx);
        if on {
            self.core.clear_block_sel();
            self.core.clear_extra_cursors();
            self.core.cell_sel = None;
            self.format_painter = None;
            self.ai_rewrite.update(cx, |p, cx| p.close(cx));
            if let Some(lb) = self.img.lightbox.as_mut() {
                lb.annotator = None;
            }
        }
        if let Some(b) = self.board_view() {
            b.update(cx, |v, cx| { v.set_read_only(on, cx); });
        }
        for (v, _) in self.datatables.views.values() {
            v.update(cx, |tv, cx| tv.set_host_read_only(on, cx));
        }
        cx.notify();
    }

    pub fn reject_read_only_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.read_only {
            return false;
        }
        let Some(doc) = self.ro_doc.clone() else { return false };
        if doc == self.core.doc {
            return false;
        }
        self.core.restore(doc);
        self.sync_marked();
        self.read_only_toast(cx);
        cx.notify();
        true
    }

    pub(super) fn keep_read_only_fold(&mut self) {
        if let Some(doc) = &mut self.ro_doc {
            *doc = self.core.doc.clone();
        }
    }

    pub(super) fn keep_read_only_title(&mut self) {
        if let Some(doc) = &mut self.ro_doc {
            doc.title = self.core.doc.title.clone();
        }
    }

    pub(super) fn read_only_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = k.modifiers;
        if m.platform || m.control || m.function {
            let other = if crate::shortcuts::mac() { m.control } else { m.platform };
            if crate::shortcuts::secondary(&m) && !other && matches!(k.key.as_str(), "v" | "x" | "z" | "b" | "i" | "u" | "k") {
                self.read_only_toast(cx);
            }
            return;
        }
        if k.key == "e" && !m.shift && !m.alt {
            cx.stop_propagation();
            cx.emit(EditorEvent::Mode(false));
            return;
        }
        let typing = k.key_char.as_ref().is_some_and(|c| !c.is_empty()) || matches!(k.key.as_str(), "enter" | "backspace" | "delete" | "tab");
        if typing {
            cx.stop_propagation();
            self.read_only_toast(cx);
        }
    }

    fn set_info(&mut self, info: InfoRow, cx: &mut Context<Self>) {
        self.info = info;
        cx.emit(EditorEvent::Info(info));
        cx.notify();
    }

    pub(super) fn show_info(&mut self, cx: &mut Context<Self>) {
        let info = InfoRow { hidden: false, modified: self.info.modified || !self.info.created, ..self.info };
        self.set_info(info, cx);
    }

    pub fn made_at(&self) -> u64 { fdl_core::doc_stats::created(self.created, self.core.doc.props.as_deref()) }

    fn info_parts(&self) -> Vec<String> {
        if !crate::settings::doc_info() || self.info.hidden || self.board_file || self.table_file { return vec![] }
        let made = self.made_at();
        [(self.info.created && made > 0).then(|| made_on(made)), (self.info.modified && self.modified > 0).then(|| changed_on(self.modified))]
            .into_iter().flatten().collect()
    }

    pub(super) fn info_row_el(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let parts = self.info_parts();
        if parts.is_empty() { return None }
        let bounds = self.info_bounds.clone();
        let ro = self.read_only;
        Some(div().pt(px(12.)).pb(px(8.)).flex().child(
            div().id("doc-info-row").relative().flex().items_center().gap(px(20.)).py(px(2.))
                .text_size(px(14.)).line_height(px(22.)).text_color(Theme::text_caption())
                .children(parts)
                .child(canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                .when(!ro, |d| d.cursor_control().on_mouse_down(MouseButton::Left, cx.listener(|e, _, _, cx| {
                    cx.stop_propagation();
                    e.menu = if matches!(e.menu, Some(Menu::Info)) { None } else { Some(Menu::Info) };
                    cx.notify();
                }))),
        ).into_any_element())
    }

    pub(super) fn html_bar_el(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        let path = self.html_file.clone()?;
        Some(div().pt(px(12.)).pb(px(8.)).flex().items_center().gap(px(12.))
            .text_size(px(14.)).line_height(px(22.)).text_color(Theme::text_caption())
            .child(crate::settings::tr("HTML 页面，只能阅读：样式和脚本不显示", "HTML page, read-only: styles and scripts aren't shown"))
            .child(crate::design::Button::outline("html-open-browser").sized(crate::design::ButtonSize::Sm).icon("globe")
                .label(crate::settings::tr("在浏览器中打开", "Open in Browser"))
                .on_click(move |_, _, cx| cx.open_with_system(&path)))
            .into_any_element())
    }

    pub(super) fn info_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self.info_bounds.get()?;
        let info = self.info;
        let stop = |i: MenuItem| i.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let pick = |id: &'static str, label: &'static str, on: bool, other: bool, flip: fn(&mut InfoRow)| {
            stop(MenuItem::new(id).label(label).checked(on).disabled(on && !other))
                .on_click(cx.listener(move |e, _, _, cx| { let mut i = e.info; flip(&mut i); e.set_info(i, cx) }))
        };
        let menu = Popover::new("doc-info-menu").menu().w(px(crate::design::menu_w::SM)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(MenuLabel::new(crate::settings::tr("选择要展示的文档信息", "Show in the info row")))
            .child(pick("doc-info-created", crate::settings::text("创建时间"), info.created, info.modified, |i| i.created = !i.created))
            .child(pick("doc-info-modified", crate::settings::text("修改时间"), info.modified, info.created, |i| i.modified = !i.modified))
            .child(MenuSeparator::new())
            .child(stop(MenuItem::new("doc-info-hide").label(crate::settings::tr("隐藏文档信息", "Hide document info")))
                .on_click(cx.listener(|e, _, _, cx| { e.menu = None; let i = InfoRow { hidden: true, ..e.info }; e.set_info(i, cx) })));
        let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, None);
        Some(super::overlays::at(self.rel(pos), corner, menu))
    }

}

fn made_on(secs: u64) -> String {
    match day_of(secs) {
        Day::Today => crate::settings::tr("今天创建", "Created today").into(),
        Day::Yesterday => crate::settings::tr("昨天创建", "Created yesterday").into(),
        Day::ThisYear(mo, d) => { let m = MONTHS[mo as usize - 1]; crate::localized_format!("{mo}月{d}日创建", "Created {m} {d}") },
        Day::Before(y, mo, d) => { let m = MONTHS[mo as usize - 1]; crate::localized_format!("{y}年{mo}月{d}日创建", "Created {m} {d}, {y}") }
    }
}

fn changed_on(secs: u64) -> String {
    match day_of(secs) {
        Day::Today => crate::settings::tr("今天修改", "Modified today").into(),
        Day::Yesterday => crate::settings::tr("昨天修改", "Modified yesterday").into(),
        Day::ThisYear(mo, d) => { let m = MONTHS[mo as usize - 1]; crate::localized_format!("{mo}月{d}日修改", "Modified {m} {d}") },
        Day::Before(y, mo, d) => { let m = MONTHS[mo as usize - 1]; crate::localized_format!("{y}年{mo}月{d}日修改", "Modified {m} {d}, {y}") }
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

enum Day { Today, Yesterday, ThisYear(u32, u32), Before(i64, u32, u32) }

fn day_of(secs: u64) -> Day {
    let now = crate::time::now();
    let date = |t: u64| { let (y, mo, d, _, _) = crate::time::civil(t); (y, mo, d) };
    let (y, mo, d) = date(secs);
    if (y, mo, d) == date(now) { Day::Today }
    else if (y, mo, d) == date(now.saturating_sub(86_400)) { Day::Yesterday }
    else if y == date(now).0 { Day::ThisYear(mo, d) }
    else { Day::Before(y, mo, d) }
}
