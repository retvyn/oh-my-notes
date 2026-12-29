use crate::app::Workspace;
use crate::design::{MenuItem, Popover};
use crate::ui::ToastKind;
use gpui::prelude::FluentBuilder;
use gpui::*;

actions!(workspace, [EditMode, ReadMode, ToggleShortcuts, ToggleOutline]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-alt-e", EditMode, None),
        KeyBinding::new("ctrl-alt-v", ReadMode, None),
        KeyBinding::new("cmd-/", ToggleShortcuts, None),
        KeyBinding::new("cmd-alt-n", crate::app::NewDoc, None),
        KeyBinding::new("cmd-alt-o", ToggleOutline, None),
    ]);
}

const DRAWER_W: f32 = 314.;

type Row = Option<(&'static str, &'static str, &'static str)>;

const STANDARD: &[Row] = &[
    Some(("keyboard", "阅读模式切回编辑", "E")), Some(("keyboard", "逐字扩选", "⇧← / ⇧→")), Some(("keyboard", "逐行扩选", "⇧↑ / ⇧↓")),
    Some(("keyboard", "选到行首 / 行尾", "⌘⇧← / ⌘⇧→")), Some(("keyboard", "选到文档开头 / 结尾", "⌘⇧↑ / ⌘⇧↓")),
];
const MARKDOWN: &[Row] = &[
    Some(("heading-1", "一级标题", "# 空格")),
    Some(("heading-2", "二级标题", "## 空格")),
    Some(("heading-3", "三级标题", "### 空格")),
    Some(("list-ordered", "有序列表", "1. 空格")),
    Some(("list", "无序列表", "- 空格 或 * 空格")),
    Some(("list-todo", "任务列表", "[] 空格")),
    Some(("indent-increase", "增加缩进", "Tab")),
    Some(("indent-decrease", "减少缩进", "Shift + Tab")),
    Some(("quote", "引用", "> 空格")),
    Some(("code", "代码", "`代码`")),
    Some(("braces", "代码块", "``` 空格 或 ``` 代码语言 空格")),
    None,
    Some(("bold", "加粗", "**文字** 空格")),
    Some(("italic", "斜体", "*文字* 空格")),
    Some(("underline", "下划线", "~文字~ 空格")),
    Some(("strikethrough", "删除线", "~~文字~~ 空格")),
    Some(("sigma", "公式", "$$文字$$")),
    Some(("divider", "分隔线", "--- 或 ***")),
];

const VIM: &[Option<(&str, &str, &str)>] = &[
    Some(("回到普通模式", "Back to Normal mode", "Esc / ⌃[")),
    Some(("在光标前 / 行首插入", "Insert before caret / at line start", "i / I")),
    Some(("在光标后 / 行尾插入", "Append after caret / at line end", "a / A")),
    Some(("在下方 / 上方新起一行", "Open a line below / above", "o / O")),
    Some(("可视 / 整行可视", "Visual / Visual line", "v / V")),
    None,
    Some(("左 / 下 / 上 / 右", "Left / down / up / right", "h / j / k / l")),
    Some(("下一词 / 词尾 / 上一词", "Next word / word end / previous word", "w / e / b")),
    Some(("行首 / 第一个字 / 行尾", "Line start / first character / line end", "0 / ^ / $")),
    Some(("文档开头 / 结尾", "Document start / end", "gg / G")),
    Some(("上一个 / 下一个标题", "Previous / next heading", "[h / ]h")),
    Some(("上一段 / 下一段", "Previous / next paragraph", "{ / }")),
    Some(("向下 / 向上半页", "Half a page down / up", "⌃D / ⌃U")),
    Some(("在行内找字符", "Find a character in the line", "f / F / t / T")),
    Some(("Flash 跳转", "Flash jump", "s")),
    Some(("查找 / 下一个 / 上一个", "Find / next / previous", "/ / n / N")),
    None,
    Some(("删除 / 整行 / 到行尾", "Delete / line / to line end", "d / dd / D")),
    Some(("修改 / 整行 / 到行尾", "Change / line / to line end", "c / cc / C")),
    Some(("复制 / 整行 / 粘贴", "Yank / line / paste", "y / yy / p / P")),
    Some(("缩进 / 减少缩进", "Indent / outdent", ">> / <<")),
    Some(("撤销 / 重做 / 重复", "Undo / redo / repeat", "u / ⌃R / .")),
    Some(("切换大小写 / 合并行", "Toggle case / join lines", "~ / J")),
    Some(("文本对象", "Text objects", "iw / aw / i\" / i(")),
    None,
    Some(("后退 / 前进", "Back / forward", "⌃O / ⌃I")),
    Some(("搜索文档", "Search documents", "Space b")),
    Some(("目录 / 侧栏 / 快捷键", "Outline / sidebar / shortcuts", "Space o / Space e / Space ?")),
];

fn vim_rows() -> Vec<AnyElement> {
    VIM.iter().map(|r| match r {
        None => div().h(px(12.)).into_any_element(),
        Some((zh, en, keys)) => row(crate::settings::tr(zh, en), None, seq(crate::shortcuts::keys(keys))),
    }).collect()
}

fn rows(list: &[Row]) -> Vec<AnyElement> {
    list.iter()
        .map(|r| match r {
            None => div().h(px(12.)).into_any_element(),
            Some((ic, desc, keys)) => row(crate::settings::text(desc), (*ic != "keyboard").then_some(*ic), seq(crate::shortcuts::keys(crate::settings::text(keys)))),
        })
        .collect()
}

fn row(title: impl Into<SharedString>, glyph: Option<&'static str>, keys: AnyElement) -> AnyElement {
    let g = crate::design::geo();
    div().min_h(px(32. + (g.text - 13.).max(0.) * 2.)).py(px(4.)).flex().items_center().gap(px(g.menu_gap))
        .children(glyph.map(|ic| div().flex_none().child(crate::design::icon(ic, 16., crate::design::color::muted_foreground()))))
        .child(div().flex_1().min_w_0().text_size(px(g.text)).line_height(px(crate::design::text::primary_line())).text_color(crate::design::color::foreground()).child(title.into()))
        .child(div().flex_none().max_w(px(150.)).flex().flex_wrap().justify_end().items_center().gap(px(4.)).child(keys))
        .into_any_element()
}

fn seq(keys: &'static str) -> AnyElement {
    const OR: &[&str] = &[" / ", " 或 ", " or ", " o ", " ou ", " または ", " 또는 ", " veya ", " أو "];
    let sep = OR.iter().find(|o| keys.contains(**o)).copied();
    let parts: Vec<&str> = match sep { Some(o) => keys.split(o).collect(), None => vec![keys] };
    let mut d = div().flex().flex_wrap().justify_end().items_center().gap(px(4.));
    for (i, k) in parts.into_iter().enumerate() {
        if i > 0 { d = d.child(div().text_size(px(crate::design::geo().text_xs)).text_color(crate::design::color::muted_foreground()).child(sep.unwrap_or("").trim())); }
        d = d.child(crate::design::Kbd::new(k));
    }
    d.into_any_element()
}

fn caps(key: &str) -> AnyElement {
    if key.is_empty() { return div().text_size(px(crate::design::geo().text_xs)).text_color(crate::design::color::muted_foreground()).child(crate::shortcuts::pretty(key)).into_any_element() }
    crate::design::KbdGroup::new(crate::shortcuts::strokes(key)).into_any_element()
}

fn section(title: &'static str) -> Div {
    let g = crate::design::geo();
    div().pb(px(4.)).text_size(px(g.text_xs)).line_height(px(crate::design::text::xs_line())).font_weight(FontWeight::SEMIBOLD).text_color(crate::design::color::muted_foreground()).child(title)
}

impl Workspace {
    pub fn reading(&self) -> bool {
        self.current.as_ref().is_some_and(|id| {
            self.store.is_locked(id)
                || self.entries.iter().find(|e| &e.id == id).is_some_and(|e| e.meta.reading || e.meta.html())
        })
    }

    pub fn set_mode(&mut self, reading: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.mode_menu = false;
        cx.notify();
        let Some(id) = self.current.clone() else { return };
        if !reading && self.entries.iter().any(|e| e.id == id && e.meta.html()) { self.show_toast_kind(ToastKind::Info, crate::settings::tr("HTML 文件只能阅读", "HTML files are read-only"), cx); return }
        if !reading && let Some(by) = self.store.lock_of(&id) {
            self.show_locked_refused(&id, &by, cx);
            return;
        }
        if self.reading() == reading {
            return;
        }
        if !self.save_before(cx, move |w, window, cx| w.set_mode(reading, window, cx)) {
            return;
        }
        if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
            e.meta.reading = reading;
        }
        let _ = self.store.update_meta(&id, |m| m.reading = reading);
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| e.set_read_only(reading, cx));
            { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
        }
        self.show_toast_kind(ToastKind::Info, if reading { crate::settings::text("已切换为阅读模式") } else { crate::settings::text("已切换为编辑模式") }, cx);
    }

    pub fn toggle_outline(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.editor.clone() else { return };
        if !can_workspace_toggle_outline(self.view, self.focus_mode.on(), ed.read(cx).outline_toggleable()) {
            return;
        }
        self.land_markdown_rest(cx);
        let next = !ed.read(cx).cat_pinned;
        ed.update(cx, |e, cx| {
            e.cat_pinned = next;
            e.hover = None;
            cx.notify();
        });
        self.record_outline_pinned(next);
        cx.notify();
    }

    pub fn set_info_row(&mut self, info: crate::store::InfoRow) {
        let Some(id) = self.current.clone() else { return };
        if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == id) {
            e.meta.info = info;
        }
        let _ = self.store.update_meta(&id, |m| m.info = info);
    }

    pub(crate) fn render_mode_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.mode_menu || self.current.is_none() {
            return None;
        }
        let at = self.mode_btn_bounds.get()?;
        let reading = self.reading();
        let item = |id: &'static str, ic: &'static str, title: &'static str, desc: &'static str, selected: bool, to_reading: bool| {
            MenuItem::new(id).icon(ic).label(crate::settings::label(title)).description(crate::settings::label(desc)).checked(selected)
                .on_click(cx.listener(move |w, _, window, cx| w.set_mode(to_reading, window, cx)))
        };
        let btn = self.mode_btn_bounds.clone();
        let menu = Popover::new("doc-mode-menu")
            .menu()
            .w(px(crate::design::menu_w::MD))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if btn.get().is_none_or(|b| !b.contains(&ev.position)) {
                    w.mode_menu = false;
                    cx.notify();
                }
            }))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| { w.mode_menu = false; cx.notify(); }))
            .child(item("mode-edit", "pen-line", crate::settings::text("编辑"), crate::settings::text("可编辑文档"), !reading, false))
            .child(item("mode-read", "eye-open", crate::settings::text("阅读"), crate::settings::text("仅查看或评论文档"), reading, true));
        let (pos, corner) = crate::design::hang(at, crate::design::Align::Start, None);
        Some(deferred(anchored().anchor(corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu.fit(crate::design::room(pos, corner)))).with_priority(2).into_any_element())
    }

    pub(crate) fn render_shortcuts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shortcuts {
            return None;
        }
        let g = crate::design::geo();
        Some(
            div()
                .id("shortcuts")
                .flex_none()
                .w(px(DRAWER_W))
                .h_full()
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(crate::design::color::border())
                .bg(crate::design::color::background())
                .child(
                    div()
                        .flex_none()
                        .h(px(52.))
                        .pl(px(16.))
                        .pr(px(10.))
                        .flex()
                        .items_center()
                        .child(div().flex_1().text_size(px(g.text + 3.)).line_height(px(g.text + 9.)).font_weight(FontWeight::SEMIBOLD).text_color(crate::design::color::foreground()).child(crate::settings::tr("快捷键", "Keyboard shortcuts")))
                        .child(crate::design::Button::ghost("shortcuts-close").sized(crate::design::ButtonSize::Sm).icon("x").on_click(cx.listener(|w, _, _, cx| {
                            w.shortcuts = false;
                            cx.notify();
                        }))),
                )
                .child(
                    div()
                        .id("shortcuts-body")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&crate::design::scroll::handle("shortcuts-body"))
                        .pt(px(4.))
                        .px(px(16.))
                        .pb(px(24.))
                        .child(section(crate::settings::text("键盘快捷键")))
                        .children(crate::shortcuts::rows(cx).into_iter().map(|(_, title, key)| row(title, None, caps(&key))))
                        .children(rows(STANDARD))
                        .child(crate::design::Separator::new().my(px(16.)))
                        .child(section("Markdown"))
                        .child(
                            div()
                                .pb(px(8.))
                                .text_size(px(g.text_xs))
                                .line_height(px(crate::design::text::secondary_line()))
                                .text_color(crate::design::color::muted_foreground())
                                .child(crate::settings::text("Markdown 是一种快速输入带格式文本的方式，让你书写文档时行云流水，一气呵成，例如输入#空格，即可输入一级标题。")),
                        )
                        .children(rows(MARKDOWN))
                        .when(crate::settings::vim(), |d| d.child(crate::design::Separator::new().my(px(16.))).child(section(crate::settings::tr("Vim 编辑模式", "Vim mode"))).children(vim_rows()))
                        .child(crate::design::scroll::bar_corners("shortcuts-body", &crate::design::scroll::handle("shortcuts-body"), 0., crate::design::scroll::WINDOW_R)),
                )
                .into_any_element(),
        )
    }

}

fn can_workspace_toggle_outline(view: crate::app::View, focus_mode: bool, editor_toggleable: bool) -> bool {
    view == crate::app::View::Doc && !focus_mode && editor_toggleable
}

#[cfg(test)]
mod tests {
    use super::can_workspace_toggle_outline;
    use crate::app::View;

    #[test]
    fn workspace_toggle_outline_requires_doc_view_unfocused_and_toggleable_editor() {
        assert!(can_workspace_toggle_outline(View::Doc, false, true));
        assert!(!can_workspace_toggle_outline(View::Doc, false, false));
        assert!(!can_workspace_toggle_outline(View::Doc, true, true));
        for view in [View::Default, View::Folder, View::Trash, View::Settings] {
            assert!(!can_workspace_toggle_outline(view, false, true), "{view:?}");
        }
    }
}
