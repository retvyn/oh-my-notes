use super::core::{Pos, Selection};
use super::view::{Editor, EditorEvent};
use crate::design::{self, color, geo};
use crate::model::{BlockId, RichText};
use crate::settings::tr;
use fdl_core::editor::vim::{FlashKeyResult, Operator, PendingPrefix, VimKey, VimMode, VimViewCmd};
use gpui::*;
use std::ops::Range;

actions!(workspace, [ToggleVim]);

const WHICH_KEY_DELAY: std::time::Duration = std::time::Duration::from_millis(1000);
const WHICH_KEY_DELAY_SPACE: std::time::Duration = std::time::Duration::from_millis(400);

pub fn bind_keys(cx: &mut App) { cx.bind_keys([KeyBinding::new("cmd-shift-j", ToggleVim, None)]); }

impl crate::app::Workspace {
    pub fn toggle_vim(&mut self, cx: &mut Context<Self>) {
        let on = !crate::settings::vim();
        self.set_pref(|p| p.vim = on, cx);
        self.show_toast(if on { tr("Vim 编辑模式已打开", "Vim mode on") } else { tr("Vim 编辑模式已关闭", "Vim mode off") }, cx);
    }
}

fn which_key_delay(flash: bool, prefix: Option<PendingPrefix>, op: Option<Operator>) -> Option<std::time::Duration> {
    if prefix == Some(PendingPrefix::Space) { return Some(WHICH_KEY_DELAY_SPACE) }
    (flash || prefix.is_some() || op.is_some()).then_some(WHICH_KEY_DELAY)
}

fn sticky_goal(goal: Option<Pixels>, vertical: bool, moved: bool, dollar: bool) -> Option<Pixels> {
    if vertical { goal } else if dollar { Some(px(1.0e6)) } else if moved { None } else { goal }
}

impl Editor {
    pub fn vim_enabled(&self) -> bool { crate::settings::vim() && !self.read_only }

    pub(super) fn vim_accepts_text(&self) -> bool { !self.vim_enabled() || (self.vim.mode == VimMode::Insert && !self.vim.flash.active) }

    pub(super) fn vim_wants_ime_off(&self, cx: &App) -> bool { self.vim_enabled() && crate::settings::vim_ime() && !self.vim_accepts_text() && !self.vim_overlay_busy(cx) }

    pub(super) fn vim_block_caret(&self) -> bool { self.vim_enabled() && (self.vim.mode != VimMode::Insert || self.vim.flash.active) }

    pub(super) fn vim_in_visual(&self) -> bool { self.vim_enabled() && !self.vim.flash.active && self.vim.is_visual() }

    pub(super) fn vim_visual_range_in(&self, id: BlockId, units: &[super::core::Unit]) -> Option<Range<usize>> {
        self.vim_in_visual().then(|| self.vim.visual_range_in(&self.core, id, units)).flatten()
    }

    pub fn vim_pref_changed(&mut self, cx: &mut Context<Self>) {
        self.core.end_group();
        self.vim = Default::default();
        (self.which_key.0, self.which_key.1) = (false, None);
        if self.vim_enabled() { self.vim.enter_normal(&mut self.core); }
        cx.notify();
    }

    pub(super) fn vim_after_pointer(&mut self) {
        sync_vim_after_pointer(self.vim_enabled(), &mut self.vim, &mut self.core);
    }

    pub(super) fn vim_enter_normal_for_hold(&mut self, cx: &mut Context<Self>) {
        if sync_vim_enter_normal(self.vim_enabled(), &mut self.vim, &mut self.core) {
            self.time_which_key(cx);
        }
    }

    pub(super) fn discard_marked(&mut self) {
        if let Some((b, r)) = self.marked.take() {
            self.core.replace_in_block(b, r.clone(), "");
            self.core.sel = Selection::caret(Pos::new(b, r.start));
        }
    }

    pub(super) fn vim_overlay_busy(&self, cx: &App) -> bool {
        self.ai_rewrite.read(cx).is_open()
            || self.img.lightbox.is_some()
            || self.cd.dialog.is_some()
            || self.rm.panel.is_some()
            || self.btn.panel.is_some()
            || self.board_open()
            || self.table_block_open()
            || self.table_file
            || self.cropping()
            || self.slash.is_some()
            || self.mention.is_some()
            || self.menu.is_some()
            || self.find.is_some()
    }

    pub(super) fn handle_vim_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.vim_enabled() || !self.focus.is_focused(window) || self.vim_overlay_busy(cx) || self.core.in_block_mode() || self.core.cell_sel.is_some() { return }
        let ks = &ev.keystroke;
        let esc = ks.key == "escape" || (ks.modifiers.control && ks.key == "[");
        if let Some(id) = self.md_preview_held_id() {
            match classify_held_preview_vim_key(
                self.vim.mode,
                self.vim.flash.active,
                self.vim.flash.op.is_some(),
                self.vim.pending_op,
                self.vim.pending_prefix,
                self.vim.count.is_some(),
                ks,
            ) {
                HeldPreviewVimAction::Ignore => {
                    if self.vim.mode == VimMode::Normal && self.vim.pending_prefix.is_none() && self.vim.count.take().is_some() {
                        self.time_which_key(cx);
                        cx.notify();
                    }
                    return;
                }
                HeldPreviewVimAction::ExitInsertPreservePreview => {
                    if self.core.is_composing() {
                        self.cancel_marked();
                    } else {
                        self.discard_marked();
                    }
                    self.vim.enter_normal(&mut self.core);
                    cx.stop_propagation();
                    self.time_which_key(cx);
                    return self.changed_preserving_viewport(window, cx);
                }
                HeldPreviewVimAction::EnterCodePreview => {
                    if self.marked.is_some() { return }
                    self.enter_code_preview(id, window, cx);
                    cx.stop_propagation();
                    return;
                }
                HeldPreviewVimAction::RunClearingHold => {
                    if self.marked.is_some() { return }
                    let Some(vk) = to_vim_key(ks) else { return };
                    self.md_preview_hold = None;
                    if self.run_vim_key(vk, window, cx) {
                        cx.stop_propagation();
                        self.time_which_key(cx);
                    }
                    return;
                }
                HeldPreviewVimAction::RunKeepingHold => {
                    if self.marked.is_some() { return }
                    let Some(vk) = to_vim_key(ks) else { return };
                    if self.run_vim_key(vk, window, cx) {
                        cx.stop_propagation();
                        self.time_which_key(cx);
                    }
                    return;
                }
            }
        }
        if self.marked.is_some() && self.vim.mode == VimMode::Insert && esc {
            self.discard_marked();
            self.vim.enter_normal(&mut self.core);
            cx.stop_propagation();
            self.time_which_key(cx);
            return self.changed(window, cx);
        }
        if ks.modifiers.platform || ks.modifiers.alt || ks.modifiers.function || self.marked.is_some() { return }
        let Some(vk) = to_vim_key(ks) else { return };
        if self.run_vim_key(vk, window, cx) { cx.stop_propagation(); self.time_which_key(cx); }
    }

    pub(super) fn vim_ctrl(&mut self, c: char, window: &mut Window, cx: &mut Context<Self>) {
        match decide_vim_ctrl(
            self.vim_enabled(),
            self.vim_overlay_busy(cx),
            self.md_preview_held(),
            self.vim.mode,
            self.vim.flash.active,
            self.vim.pending_op,
            self.vim.pending_prefix,
            c,
        ) {
            VimCtrlDecision::Propagate => cx.propagate(),
            VimCtrlDecision::ConsumeBlocked => {
                if self.vim.mode == VimMode::Normal && self.vim.pending_prefix.is_none() && self.vim.count.take().is_some() {
                    self.time_which_key(cx);
                    cx.notify();
                }
            }
            VimCtrlDecision::Run => {
                if !self.run_vim_key(VimKey::ctrl_char(c), window, cx) {
                    cx.propagate();
                } else {
                    self.time_which_key(cx);
                }
            }
        }
    }

    fn run_vim_key(&mut self, vk: VimKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.vim.flash.active {
            match self.vim.handle_flash_key(&mut self.core, &vk) {
                FlashKeyResult::Ignored => return false,
                FlashKeyResult::Stay | FlashKeyResult::Cancelled => cx.notify(),
                FlashKeyResult::Refresh => { self.refresh_flash_targets(); cx.notify(); }
                FlashKeyResult::Jumped { changed } => { self.goal_x = None; if changed { self.changed(window, cx) } else { cx.notify() } }
            }
            return true;
        }
        let held_before = self.md_preview_held_id();
        let (before, dollar) = (self.core.sel.head, vk.ch == Some('$') && !vk.ctrl);
        let outcome = self.vim.handle_key(&mut self.core, vk);
        if !outcome.consumed { return false }
        let vertical = matches!(outcome.view_cmd, Some(VimViewCmd::MoveVertical { .. } | VimViewCmd::HalfPage { .. }));
        let goal = sticky_goal(self.goal_x, vertical, self.core.sel.head != before, dollar);
        if goal != self.goal_x { self.goal_x = goal; self.caret_row_end = None; }
        let Some(cmd) = outcome.view_cmd else {
            if outcome.changed {
                self.toolbar_hidden = true;
                if held_before.is_some_and(|id| self.core.sel.head.block == id) {
                    self.changed_preserving_viewport(window, cx);
                } else {
                    self.changed(window, cx);
                }
            } else {
                cx.notify();
            }
            return true;
        };
        match cmd {
            VimViewCmd::MoveVertical { count, down, extend } => self.vim_rows(count.max(1), down, extend, window, cx),
            VimViewCmd::HalfPage { down } => {
                let rows = ((f32::from(self.list.viewport_bounds().size.height) / 28.) * 0.5).round().max(4.) as usize;
                let extend = self.vim.is_visual();
                self.vim_rows(rows, down, extend, window, cx);
            }
            VimViewCmd::OpenFind => self.open_find(false, window, cx),
            VimViewCmd::FindNext(forward) => {
                if self.find.is_some() {
                    self.step_find(forward, window, cx);
                } else if let Some((id, r)) = self.find_last_query(forward, cx) {
                    self.core.set_single_sel(Selection::caret(Pos::new(id, r.start)));
                    self.vim.clamp_normal_caret(&mut self.core);
                    self.changed(window, cx);
                }
            }
            VimViewCmd::StartFlash => { self.refresh_flash_targets(); cx.notify(); }
            VimViewCmd::JumpHistory { forward } => window.dispatch_action(if forward { Box::new(crate::nav_history::GoForward) } else { Box::new(crate::nav_history::GoBack) }, cx),
            VimViewCmd::OpenBufferSwitcher => cx.emit(EditorEvent::Search(String::new())),
            VimViewCmd::ToggleCatalogue => { let on = !self.cat_pinned; self.set_cat_pinned(on, cx); }
            VimViewCmd::ToggleSidebar => window.dispatch_action(Box::new(crate::app::ToggleSidebar), cx),
            VimViewCmd::ToggleShortcuts => window.dispatch_action(Box::new(crate::modes::ToggleShortcuts), cx),
        }
        true
    }

    fn vim_rows(&mut self, rows: usize, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.md_preview_held_id();
        for _ in 0..rows { self.move_v_vim(down, extend); }
        self.vim.post_vertical_move(&mut self.core);
        self.toolbar_hidden = true;
        if held.is_some_and(|id| self.core.sel.head.block == id) {
            self.changed_preserving_viewport(window, cx);
        } else {
            self.changed(window, cx);
        }
    }

    fn find_last_query(&self, forward: bool, cx: &App) -> Option<(BlockId, Range<usize>)> {
        let q = self.find_field.read(cx).text.clone();
        if q.is_empty() { return None }
        let units = self.core.units();
        let matches: Vec<(BlockId, Range<usize>)> = units.iter().filter(|u| u.text)
            .filter_map(|u| self.core.text_of(u.id).map(|t| (u.id, super::find::find_in(t, &q))))
            .flat_map(|(id, rs)| rs.into_iter().map(move |r| (id, r))).collect();
        let order = |id: BlockId| units.iter().position(|u| u.id == id).unwrap_or(usize::MAX);
        let h = self.core.sel.head;
        let cur = (order(h.block), h.offset);
        if forward {
            matches.iter().find(|(id, r)| (order(*id), r.start) > cur).or_else(|| matches.first()).cloned()
        } else {
            matches.iter().rfind(|(id, r)| (order(*id), r.start) < cur).or_else(|| matches.last()).cloned()
        }
    }

    fn refresh_flash_targets(&mut self) {
        let viewport = self.list.viewport_bounds();
        let cache = self.cache.borrow();
        let mut visible: Vec<(BlockId, &RichText, Range<usize>)> = vec![];
        let held = self.md_preview_held_id();
        for u in self.core.units().into_iter().filter(|u| u.text && Some(u.id) != held) {
            let (Some(rt), Some(l)) = (self.core.text_of(u.id), cache.get(&u.id)) else { continue };
            if l.bounds.bottom() < viewport.top() || l.bounds.top() > viewport.bottom() { continue }
            let (mut a, mut b) = (usize::MAX, 0);
            for r in &l.rows {
                let top = l.bounds.top() + r.y + r.base_dy;
                if top + l.line_height >= viewport.top() && top <= viewport.bottom() { a = a.min(r.range.start); b = b.max(r.range.end); }
            }
            if a <= b && b <= rt.len() { visible.push((u.id, rt, a..b)); }
        }
        let caret = self.core.sel.head;
        self.vim.update_flash(&visible, caret);
    }

    pub(super) fn render_flash_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.vim_enabled() || !self.vim.flash.active || self.vim.flash.targets.is_empty() { return None }
        let targets = self.vim.flash.targets.clone();
        let entity = cx.entity();
        Some(canvas(|_, _, _| {}, move |_, _, window, cx| {
            let items: Vec<(Vec<Bounds<Pixels>>, Point<Pixels>, Pixels, String)> = {
                let cache = entity.read(cx).cache.borrow();
                targets.iter().filter_map(|t| {
                    let l = cache.get(&t.block)?;
                    Some((l.rects_for(t.range.clone()), l.position_for(t.range.end), l.line_height, t.label.clone()))
                }).collect()
            };
            let mut font = window.text_style().font();
            font.family = crate::theme::MONO_FONT.into();
            font.weight = FontWeight::MEDIUM;
            let (fs, h) = (px(geo().text_xs), px(16.));
            for (rects, p, lh, label) in items {
                for r in rects { window.paint_quad(fill(r, crate::theme::Theme::selection())); }
                let run = TextRun { len: label.len(), font: font.clone(), color: color::primary_foreground(), background_color: None, underline: None, strikethrough: None };
                let line = window.text_system().shape_line(label.into(), fs, &[run], None);
                let w = (line.width + px(8.)).max(px(16.));
                let top = p.y + (lh - h) / 2.;
                window.paint_quad(fill(Bounds::new(point(p.x, top), size(w, h)), color::primary()).corner_radii(px(geo().menu_row_r)));
                let _ = line.paint(point(p.x + (w - line.width) / 2., top + (h - fs) / 2. - px(1.)), h, TextAlign::Left, None, window, cx);
            }
        }).absolute().inset_0().into_any_element())
    }

    fn which_key_wait(&self) -> Option<std::time::Duration> {
        if !self.vim_enabled() { return None }
        which_key_delay(self.vim.flash.active, self.vim.pending_prefix, self.vim.pending_op)
    }

    pub(super) fn time_which_key(&mut self, cx: &mut Context<Self>) {
        let was = self.which_key.0;
        (self.which_key.0, self.which_key.1) = (false, None);
        if let Some(wait) = self.which_key_wait() {
            self.which_key.1 = Some(cx.spawn(async move |e, cx| {
                cx.background_executor().timer(wait).await;
                let _ = e.update(cx, |e, cx| { if e.which_key_wait().is_some() { e.which_key.0 = true; cx.notify(); } });
            }));
        }
        if was { cx.notify(); }
    }

    pub(super) fn render_vim_badge(&self) -> Option<AnyElement> {
        if !self.vim_enabled() { return None }
        let text = self.vim.mode_badge_text();
        Some(if self.vim.flash.active || self.vim.mode != VimMode::Normal { design::Badge::primary(text) } else { design::Badge::outline(text) }.into_any_element())
    }

    pub(super) fn render_which_key(&self) -> Option<AnyElement> {
        if !self.which_key.0 || self.which_key_wait().is_none() { return None }
        let (title, items): (&str, Vec<(&str, &str)>) = if self.vim.flash.active {
            (tr("Flash 跳转", "Flash jump"), vec![
                (tr("输入字符缩小范围", "Type to narrow"), "a–z"),
                (tr("按标签跳转", "Press a label to jump"), tr("标签", "label")),
                (tr("取消", "Cancel"), "Esc"),
            ])
        } else if let Some(p) = self.vim.pending_prefix {
            match p {
                PendingPrefix::Space => (tr("空格", "Space"), vec![
                    (tr("搜索文档", "Search documents"), "b"),
                    (tr("展开 / 收起目录", "Show / hide outline"), "o"),
                    (tr("展开 / 收起侧栏", "Show / hide sidebar"), "e"),
                    (tr("查看快捷键", "Show shortcuts"), "?"),
                ]),
                PendingPrefix::G => ("g", vec![(tr("文档开头", "Document start"), "g")]),
                PendingPrefix::Bracket { next } => (if next { "]" } else { "[" }, vec![(if next { tr("下一个标题", "Next heading") } else { tr("上一个标题", "Previous heading") }, if next { "h / ]" } else { "h / [" })]),
                PendingPrefix::TextObj { inner } => (if inner { tr("内部 · i", "Inner · i") } else { tr("连同边界 · a", "Around · a") }, vec![
                    (tr("词", "Word"), "w / W"),
                    (tr("引号内", "Quotes"), "\" ' `"),
                    (tr("括号内", "Brackets"), "( [ { <"),
                ]),
                PendingPrefix::Find(_) => ("f F t T", vec![(tr("跳到这个字符", "Jump to a character"), tr("字符", "char")), (tr("重复上次查找", "Repeat last find"), "; ,")]),
                PendingPrefix::Replace => ("r", vec![(tr("替换光标处的字符", "Replace the character"), tr("字符", "char"))]),
            }
        } else {
            let op = self.vim.pending_op?;
            let title = match op {
                Operator::Delete => tr("删除 · d", "Delete · d"),
                Operator::Change => tr("修改 · c", "Change · c"),
                Operator::Yank => tr("复制 · y", "Yank · y"),
                Operator::Indent => tr("缩进 · >", "Indent · >"),
                Operator::Outdent => tr("减少缩进 · <", "Outdent · <"),
            };
            (title, vec![
                (tr("整行", "Whole line"), op_line(op)),
                (tr("文本对象", "Text object"), "i / a"),
                (tr("到词首 / 词尾 / 上一词", "Word"), "w e b"),
                (tr("到行首 / 行尾", "Line start / end"), "0 ^ $"),
                (tr("到文档开头 / 结尾", "Document start / end"), "gg G"),
                (tr("Flash 跳转处", "Flash target"), "s"),
            ])
        };
        let g = geo();
        Some(design::Popover::new("vim-which-key").menu().w(px(design::menu_w::MD))
            .child(design::MenuLabel::new(title))
            .children(items.into_iter().map(|(what, keys)| {
                div().flex_none().h(px(g.menu_row_h)).mx(px(g.menu_pad)).px(px(g.menu_row_px)).flex().items_center().gap(px(g.menu_gap))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(what))
                    .child(design::Kbd::new(keys))
            }))
            .into_any_element())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeldPreviewVimAction {
    Ignore,
    ExitInsertPreservePreview,
    EnterCodePreview,
    RunClearingHold,
    RunKeepingHold,
}

fn classify_held_preview_vim_key(
    mode: VimMode,
    flash_active: bool,
    flash_has_op: bool,
    pending_op: Option<Operator>,
    pending_prefix: Option<PendingPrefix>,
    has_count: bool,
    ks: &Keystroke,
) -> HeldPreviewVimAction {
    if ks.modifiers.platform || ks.modifiers.alt || ks.modifiers.function {
        return HeldPreviewVimAction::Ignore;
    }
    let esc = (ks.key == "escape" && !ks.modifiers.control && !ks.modifiers.shift)
        || (ks.modifiers.control && !ks.modifiers.shift && ks.key == "[");
    if mode == VimMode::Insert {
        return if esc { HeldPreviewVimAction::ExitInsertPreservePreview } else { HeldPreviewVimAction::Ignore };
    }
    if mode != VimMode::Normal || pending_op.is_some() {
        return HeldPreviewVimAction::Ignore;
    }
    if flash_active {
        if ks.modifiers.control && ks.key != "[" {
            return HeldPreviewVimAction::Ignore;
        }
        return if flash_has_op { HeldPreviewVimAction::Ignore } else { HeldPreviewVimAction::RunKeepingHold };
    }
    if let Some(prefix) = pending_prefix {
        if ks.modifiers.control {
            return HeldPreviewVimAction::Ignore;
        }
        return match prefix {
            PendingPrefix::G | PendingPrefix::Bracket { .. } | PendingPrefix::Space => HeldPreviewVimAction::RunKeepingHold,
            PendingPrefix::Find(_) | PendingPrefix::Replace | PendingPrefix::TextObj { .. } => HeldPreviewVimAction::Ignore,
        };
    }
    if !ks.modifiers.control && !ks.modifiers.shift && ks.key == "enter" {
        return HeldPreviewVimAction::EnterCodePreview;
    }
    let Some(vk) = to_vim_key(ks) else {
        return HeldPreviewVimAction::Ignore;
    };
    if vk.ctrl {
        return if !ks.modifiers.shift && matches!(vk.key.as_str(), "d" | "u" | "o" | "i") {
            HeldPreviewVimAction::RunKeepingHold
        } else {
            HeldPreviewVimAction::Ignore
        };
    }
    if vk.key == "space" {
        return HeldPreviewVimAction::RunKeepingHold;
    }
    let Some(ch) = vk.ch else {
        return HeldPreviewVimAction::Ignore;
    };
    match ch {
        'i' | 'a' | 'I' | 'A' => HeldPreviewVimAction::RunClearingHold,
        'j' | 'k' | 'G' | 'g' | '[' | ']' | ' ' | '/' | 'n' | 'N' | 's' => HeldPreviewVimAction::RunKeepingHold,
        '1'..='9' => HeldPreviewVimAction::RunKeepingHold,
        '0' if has_count => HeldPreviewVimAction::RunKeepingHold,
        _ => HeldPreviewVimAction::Ignore,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VimCtrlDecision {
    Propagate,
    ConsumeBlocked,
    Run,
}

fn decide_vim_ctrl(
    vim_enabled: bool,
    overlay_busy: bool,
    md_preview_held: bool,
    mode: VimMode,
    flash_active: bool,
    pending_op: Option<Operator>,
    pending_prefix: Option<PendingPrefix>,
    c: char,
) -> VimCtrlDecision {
    if !vim_enabled || overlay_busy {
        return VimCtrlDecision::Propagate;
    }
    if md_preview_held && !held_preview_allows_vim_ctrl(mode, flash_active, pending_op, pending_prefix, c) {
        return VimCtrlDecision::ConsumeBlocked;
    }
    VimCtrlDecision::Run
}

fn held_preview_allows_vim_ctrl(
    mode: VimMode,
    flash_active: bool,
    pending_op: Option<Operator>,
    pending_prefix: Option<PendingPrefix>,
    c: char,
) -> bool {
    mode == VimMode::Normal
        && !flash_active
        && pending_op.is_none()
        && pending_prefix.is_none()
        && matches!(c, 'd' | 'u' | 'o' | 'i')
}

pub(super) fn sync_vim_enter_normal(
    vim_enabled: bool,
    vim: &mut fdl_core::editor::vim::VimState,
    core: &mut super::core::Core,
) -> bool {
    if !vim_enabled {
        return false;
    }
    vim.enter_normal(core);
    true
}

pub(super) fn sync_vim_after_pointer(
    vim_enabled: bool,
    vim: &mut fdl_core::editor::vim::VimState,
    core: &mut super::core::Core,
) {
    if !vim_enabled { return }
    if vim.mode == VimMode::Insert { return vim.insert_moved(core) }
    if !core.sel.is_collapsed() && !core.in_block_mode() {
        if vim.mode == VimMode::Normal { vim.mode = VimMode::VisualChar; }
    } else {
        vim.enter_normal(core);
    }
}

fn op_line(op: Operator) -> &'static str {
    match op { Operator::Delete => "dd", Operator::Change => "cc", Operator::Yank => "yy", Operator::Indent => ">>", Operator::Outdent => "<<" }
}

fn normalize_vim_char(c: char) -> char {
    match c {
        '：' => ':', '；' => ';', '，' => ',', '。' => '.', '？' => '?', '！' => '!', '“' | '”' => '"', '‘' | '’' => '\'',
        '【' => '[', '】' => ']', '（' => '(', '）' => ')', '《' => '<', '》' => '>', '、' => '/', '·' => '`', '￥' => '$', '…' => '^',
        _ => c,
    }
}

fn to_vim_key(ks: &Keystroke) -> Option<VimKey> {
    let key = ks.key.clone();
    let (ctrl, shift, alt) = (ks.modifiers.control, ks.modifiers.shift, ks.modifiers.alt);
    let ch = if ctrl {
        key.chars().next().filter(|_| key.chars().count() == 1)
    } else if let Some(kc) = &ks.key_char {
        let mut chars = kc.chars();
        match (chars.next(), chars.next()) { (Some(c), None) if !c.is_control() => Some(normalize_vim_char(c)), _ => None }
    } else if key == "space" {
        Some(' ')
    } else if key.chars().count() == 1 {
        key.chars().next().map(|c| if shift { c.to_ascii_uppercase() } else { c })
    } else {
        None
    };
    Some(VimKey { key, ch, ctrl, shift, alt })
}

#[cfg(test)]
mod tests {
    use super::{Keystroke, Modifiers, Operator, PendingPrefix, WHICH_KEY_DELAY, WHICH_KEY_DELAY_SPACE, px, sticky_goal, to_vim_key, which_key_delay};

    fn ks(key: &str, key_char: Option<&str>, m: Modifiers) -> Keystroke { Keystroke { modifiers: m, key: key.into(), key_char: key_char.map(str::to_string) } }

    #[test]
    fn full_width_punctuation_maps_to_vim_keys() {
        for (fw, ascii) in [("：", ':'), ("；", ';'), ("，", ','), ("。", '.'), ("？", '?'), ("“", '"'), ("【", '['), ("】", ']'), ("（", '('), ("《", '<'), ("、", '/'), ("￥", '$'), ("…", '^')] {
            assert_eq!(to_vim_key(&ks(fw, Some(fw), Modifiers::default())).unwrap().ch, Some(ascii), "{fw}");
        }
    }

    #[test]
    fn keys_without_text_still_carry_their_letter() {
        assert_eq!(to_vim_key(&ks("a", None, Modifiers { shift: true, ..Default::default() })).unwrap().ch, Some('A'));
        assert_eq!(to_vim_key(&ks("space", None, Modifiers::default())).unwrap().ch, Some(' '));
        let ctrl_r = to_vim_key(&ks("r", Some("\u{12}"), Modifiers { control: true, ..Default::default() })).unwrap();
        assert!(ctrl_r.ctrl && ctrl_r.ch == Some('r'));
        assert_eq!(to_vim_key(&ks("escape", None, Modifiers::default())).unwrap().ch, None);
    }

    #[test]
    fn held_markdown_preview_vim_keys_allow_entry_and_navigation_while_blocking_edits() {
        use super::{
            HeldPreviewVimAction as A, VimCtrlDecision as C, VimMode, classify_held_preview_vim_key, decide_vim_ctrl,
            held_preview_allows_vim_ctrl, sync_vim_after_pointer, sync_vim_enter_normal,
        };
        let plain = Modifiers::default();
        let shift = Modifiers { shift: true, ..Default::default() };
        let ctrl = Modifiers { control: true, ..Default::default() };
        let cmd = Modifiers { platform: true, ..Default::default() };
        let alt = Modifiers { alt: true, ..Default::default() };
        let ctrl_shift = Modifiers { control: true, shift: true, ..Default::default() };

        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks("enter", None, plain)), A::EnterCodePreview);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks("enter", None, shift)), A::Ignore);

        for (k, ch, m) in [("i", "i", plain), ("a", "a", plain), ("i", "I", shift), ("a", "A", shift)] {
            assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks(k, Some(ch), m)), A::RunClearingHold, "{ch}");
        }

        for (k, ch, m) in [
            ("j", Some("j"), plain),
            ("k", Some("k"), plain),
            ("g", Some("g"), plain),
            ("g", Some("G"), shift),
            ("[", Some("["), plain),
            ("]", Some("]"), plain),
            ("space", Some(" "), plain),
            ("/", Some("/"), plain),
            ("n", Some("n"), plain),
            ("n", Some("N"), shift),
            ("s", Some("s"), plain),
            ("2", Some("2"), plain),
        ] {
            assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks(k, ch, m)), A::RunKeepingHold, "{k}");
        }
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks("0", Some("0"), plain)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, true, &ks("0", Some("0"), plain)), A::RunKeepingHold);

        for (k, ch, m) in [
            ("d", "d", plain), ("c", "c", plain), ("y", "y", plain), ("x", "x", plain),
            ("p", "p", plain), ("r", "r", plain), ("o", "o", plain), ("o", "O", shift),
            ("u", "u", plain), (".", ".", plain), ("v", "v", plain), ("v", "V", shift),
            ("h", "h", plain), ("l", "l", plain), ("w", "w", plain), ("f", "f", plain),
        ] {
            assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks(k, Some(ch), m)), A::Ignore, "{ch}");
        }

        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, Some(PendingPrefix::G), false, &ks("g", Some("g"), plain)), A::RunKeepingHold);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, Some(PendingPrefix::G), false, &ks("d", Some("d"), plain)), A::RunKeepingHold);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, Some(PendingPrefix::Bracket { next: true }), false, &ks("h", Some("h"), plain)), A::RunKeepingHold);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, Some(PendingPrefix::Space), false, &ks("b", Some("b"), plain)), A::RunKeepingHold);
        for prefix in [PendingPrefix::G, PendingPrefix::Bracket { next: true }, PendingPrefix::Bracket { next: false }, PendingPrefix::Space] {
            for ctrl_key in ["r", "d", "u", "o", "i"] {
                assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, Some(prefix), false, &ks(ctrl_key, None, ctrl)), A::Ignore, "{prefix:?} ctrl-{ctrl_key}");
            }
        }
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks("r", None, ctrl)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks("d", None, ctrl_shift)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks("i", Some("i"), cmd)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, None, None, false, &ks("j", Some("j"), alt)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, false, false, Some(Operator::Delete), None, false, &ks("d", Some("d"), plain)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::VisualChar, false, false, None, None, false, &ks("j", Some("j"), plain)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Insert, false, false, None, None, false, &ks("escape", None, plain)), A::ExitInsertPreservePreview);
        assert_eq!(classify_held_preview_vim_key(VimMode::Insert, false, false, None, None, false, &ks("[", None, ctrl)), A::ExitInsertPreservePreview);
        assert_eq!(classify_held_preview_vim_key(VimMode::Insert, false, false, None, None, false, &ks("escape", None, cmd)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Insert, false, false, None, None, false, &ks("[", None, ctrl_shift)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Insert, false, false, None, None, false, &ks("a", Some("a"), plain)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, true, false, None, None, false, &ks("a", Some("a"), plain)), A::RunKeepingHold);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, true, false, None, None, false, &ks("r", None, ctrl)), A::Ignore);
        assert_eq!(classify_held_preview_vim_key(VimMode::Normal, true, true, None, None, false, &ks("a", Some("a"), plain)), A::Ignore);

        for c in ['d', 'u', 'o', 'i'] {
            assert!(held_preview_allows_vim_ctrl(VimMode::Normal, false, None, None, c));
            assert_eq!(decide_vim_ctrl(true, false, true, VimMode::Normal, false, None, None, c), C::Run);
            assert_eq!(decide_vim_ctrl(true, false, true, VimMode::Normal, false, None, Some(PendingPrefix::G), c), C::ConsumeBlocked);
            assert_eq!(decide_vim_ctrl(true, false, true, VimMode::Normal, true, None, None, c), C::ConsumeBlocked);
        }
        assert!(!held_preview_allows_vim_ctrl(VimMode::Normal, false, None, None, 'r'));
        assert!(!held_preview_allows_vim_ctrl(VimMode::Normal, false, Some(Operator::Delete), None, 'd'));
        assert!(!held_preview_allows_vim_ctrl(VimMode::Insert, false, None, None, 'd'));
        assert_eq!(decide_vim_ctrl(true, false, true, VimMode::Normal, false, None, None, 'r'), C::ConsumeBlocked);
        assert_eq!(decide_vim_ctrl(true, false, true, VimMode::Normal, false, None, Some(PendingPrefix::G), 'r'), C::ConsumeBlocked);
        assert_eq!(decide_vim_ctrl(true, false, false, VimMode::Normal, false, None, None, 'r'), C::Run);
        assert_eq!(decide_vim_ctrl(false, false, true, VimMode::Normal, false, None, None, 'o'), C::Propagate);
        assert_eq!(decide_vim_ctrl(true, true, true, VimMode::Normal, false, None, None, 'o'), C::Propagate);

        let doc = crate::docxml::parse("<title>T</title>\n<p>first</p>\n<pre lang=\"markdown\"><code># Heading\n\nBody</code></pre>\n<p>last</p>\n").unwrap();
        let mut core = crate::editor::core::Core::new(doc);
        let p0 = core.doc.blocks[0].id;
        let md_id = core.doc.blocks[1].id;
        let last_id = core.doc.blocks[2].id;
        let mut vim = fdl_core::editor::vim::VimState::default();

        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(md_id, 0));
        vim.handle_key(&mut core, to_vim_key(&ks("g", Some("g"), plain)).unwrap());
        assert_eq!(vim.pending_prefix, Some(PendingPrefix::G));
        let bad = vim.handle_key(&mut core, to_vim_key(&ks("d", Some("d"), plain)).unwrap());
        assert!(!bad.changed);
        assert_eq!(vim.pending_prefix, None);
        assert_eq!(vim.pending_op, None);
        assert_eq!(core.text_of(md_id).unwrap().text, "# Heading\n\nBody");

        vim.handle_key(&mut core, to_vim_key(&ks("g", Some("g"), plain)).unwrap());
        let top = vim.handle_key(&mut core, to_vim_key(&ks("g", Some("g"), plain)).unwrap());
        assert!(top.changed);
        assert_ne!(core.sel.head.block, md_id);

        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(md_id, 0));
        let end = vim.handle_key(&mut core, to_vim_key(&ks("g", Some("G"), shift)).unwrap());
        assert!(end.changed);
        assert_eq!(core.sel.head.block, last_id);

        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(md_id, 0));
        vim.handle_key(&mut core, to_vim_key(&ks("v", Some("v"), plain)).unwrap());
        assert_eq!(vim.mode, VimMode::VisualChar);
        assert!(sync_vim_enter_normal(true, &mut vim, &mut core));
        assert_eq!(vim.mode, VimMode::Normal);
        assert!(core.sel.is_collapsed());

        core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(p0, 0));
        vim.handle_key(&mut core, to_vim_key(&ks("v", Some("V"), shift)).unwrap());
        assert_eq!(vim.mode, VimMode::VisualLine);
        core.caret_to_end_of(md_id);
        sync_vim_after_pointer(true, &mut vim, &mut core);
        assert_eq!(vim.mode, VimMode::Normal);
        assert_eq!(core.sel.head.block, md_id);
    }

    #[test]
    fn sideways_moves_drop_the_kept_column() {
        let kept = Some(px(370.));
        assert_eq!(sticky_goal(kept, false, true, false), None);
        assert_eq!(sticky_goal(kept, true, true, false), kept);
        assert_eq!(sticky_goal(kept, false, false, false), kept);
        assert_eq!(sticky_goal(None, false, false, true), Some(px(1.0e6)));
        assert_eq!(sticky_goal(kept, false, true, true), Some(px(1.0e6)));
    }

    #[test]
    fn which_key_waits_for_a_pause() {
        assert_eq!(which_key_delay(false, None, Some(Operator::Delete)), Some(WHICH_KEY_DELAY));
        assert_eq!(which_key_delay(false, Some(PendingPrefix::G), None), Some(WHICH_KEY_DELAY));
        assert_eq!(which_key_delay(true, None, None), Some(WHICH_KEY_DELAY));
        assert_eq!(which_key_delay(false, Some(PendingPrefix::Space), None), Some(WHICH_KEY_DELAY_SPACE));
        assert_eq!(which_key_delay(false, None, None), None);
        assert!(WHICH_KEY_DELAY_SPACE < WHICH_KEY_DELAY);
    }
}
