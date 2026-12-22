#[path = "favorites.rs"]
pub mod favorites;
#[path = "space_bar.rs"]
pub mod space_bar;
#[path = "space_editor.rs"]
pub mod space_editor;

use crate::app::{Confirm, RowMenu, View, Workspace};
use crate::settings::display_title;
use crate::store::Entry;
use crate::theme::{self, Theme};
use crate::themes::space_theme::{self, SpaceAppearance, SpaceLook, SpaceTheme};
use crate::design::{Button, ButtonSize, MenuItem, MenuLabel, MenuSeparator, Popover};
use crate::design::Pointer;
use crate::ui::{TipExt, TitleBarExt, icon, ui_text};
use fdl_core::top_folders::SpaceMeta;
use gpui::{prelude::FluentBuilder, *};
use std::sync::atomic::{AtomicU32, Ordering};

const ROW_MENU_W: f32 = crate::design::menu_w::SM;
const ROW_ITEM: f32 = crate::design::menu::ROW_H;
const ROW_DIVIDER: f32 = crate::design::menu::SEP_H;
const ROW_ITEMS: usize = 12;
const ROW_DIVIDERS: usize = 2;

const fn row_menu_height(items: usize, dividers: usize) -> f32 {
    crate::design::menu::PAD * 2. + items as f32 * ROW_ITEM + dividers as f32 * ROW_DIVIDER
}

const _: () = assert!(row_menu_height(ROW_ITEMS, ROW_DIVIDERS) == 409.);

pub(crate) const SB_X: f32 = 14.;

pub(crate) fn toggle_glyph(_open: bool) -> &'static str { "sidebar" }

pub const DENSITY_COMPACT: f32 = 28.;
pub const DENSITY_DEFAULT: f32 = 32.;
pub const DENSITY_COMFORTABLE: f32 = 38.;
const DENSITY_MIN: f32 = 26.;
const DENSITY_MAX: f32 = 44.;

static DENSITY_PX: AtomicU32 = AtomicU32::new(DENSITY_DEFAULT.to_bits());

pub fn sidebar_density_px() -> f32 {
    let v = f32::from_bits(DENSITY_PX.load(Ordering::Relaxed));
    if v.is_finite() { v.clamp(DENSITY_MIN, DENSITY_MAX) } else { DENSITY_DEFAULT }
}

pub fn set_density_px(px: f32) {
    if px.is_finite() {
        DENSITY_PX.store(px.clamp(DENSITY_MIN, DENSITY_MAX).to_bits(), Ordering::Relaxed);
    }
}

pub(crate) const INDENT: f32 = 14.;

pub(crate) const ROW_R: f32 = 9.;
pub(crate) const ROW_GAP: f32 = crate::design::G.sidebar_gap;
pub(crate) const ROW_ICON: f32 = 18.;
pub(crate) const GROUP_GAP: f32 = 16.;
pub(crate) const TOP_GAP: f32 = 12.;
pub(crate) const LIST_LIFT: f32 = 4.;
pub(crate) const SECTION_H: f32 = 34.;
pub(crate) const SECTION_TOP: f32 = 6.;
pub(crate) fn library_h() -> f32 { SECTION_TOP + sidebar_density_px() + ROW_GAP }

pub(crate) const BATCH_LIMIT: usize = 50;

pub(crate) fn resolve_space_visual(meta: &SpaceMeta, live_intensity: Option<f32>, base_dark: bool, glass_opacity: f32) -> (SpaceLook, bool) {
    let intensity = live_intensity.or(meta.space_intensity);
    let tinted = space_theme::is_tinted(meta.space_color.as_deref(), intensity);
    let theme = space_theme::theme_for(meta.space_color.as_deref(), intensity);
    let appearance = SpaceAppearance::parse(meta.space_appearance.as_deref().unwrap_or("auto"));
    (space_theme::resolve(&theme.with_appearance(appearance), base_dark, glass_opacity), tinted)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Check {
    Off,
    Partial,
    On,
}

pub(crate) fn checkbox(state: Check, disabled: bool) -> crate::design::Checkbox {
    crate::design::Checkbox::new(state == Check::On).partial(state == Check::Partial).disabled(disabled)
}

impl Workspace {
    pub(crate) fn set_sidebar(&mut self, open: bool, cx: &mut Context<Self>) {
        self.begin_slide(open);
        self.sidebar_open = open;
        if crate::settings::prefs().sidebar_closed == open { self.set_pref(|p| p.sidebar_closed = !open, cx) } else { cx.notify() }
    }

    pub(crate) fn sidebar_w(&self, window: &Window) -> f32 {
        let vw = f32::from(window.viewport_size().width);
        let max = theme::SIDEBAR_MAX.min(vw - theme::SIDEBAR_MIN_CONTENT).max(theme::SIDEBAR_MIN);
        self.sidebar_width.clamp(theme::SIDEBAR_MIN, max)
    }

    pub(crate) fn sidebar_room(&self, window: &Window) -> f32 {
        if self.sidebar_open { self.sidebar_w(window) } else { 0. }
    }

    pub(crate) fn sidebar_header(&self, first: Option<impl IntoElement>, cx: &mut Context<Self>) -> Div {
        self.sidebar_header_with(first, None, cx)
    }

    pub(crate) fn sidebar_header_with(&self, first: Option<impl IntoElement>, space_dark: Option<bool>, cx: &mut Context<Self>) -> Div {
        let toggle = crate::ui::header_icon("collapse-sidebar", toggle_glyph(true))
            .on_dark(space_dark)
            .tip(crate::settings::tr("收起侧栏", "Hide sidebar"), Some(crate::shortcuts::hint("workspace::ToggleSidebar", "⌘ + ⌥ + B")))
            .on_click(cx.listener(|w, _, _, cx| w.set_sidebar(false, cx)));
        let head = div()
            .h(px(crate::app::HEADER_H))
            .mb(px(-LIST_LIFT))
            .flex_none()
            .flex()
            .items_center()
            .title_bar();
        if !theme::traffic_lights() {
            return head.pl(px(theme::traffic_lights_w() + 4.)).pr(px(SB_X + 4.))
                .child(div().flex_none().flex().items_center().gap(px(crate::app::HEADER_ACTIONS_GAP)).child(toggle).children(first))
                .children(crate::settings::update_pill(cx).map(|p| div().ml(px(crate::app::HEADER_ACTIONS_GAP)).flex().child(p)))
                .child(div().flex_1());
        }
        head.pl(px(theme::traffic_lights_w()))
            .pr(px(SB_X + 4.))
            .child(div().flex_1())
            .children(crate::settings::update_pill(cx))
            .child(div().flex_none().flex().items_center().gap(px(crate::app::HEADER_ACTIONS_GAP))
                .children(first)
                .child(toggle))
    }

    pub(crate) fn visible_spaces(&self) -> Vec<(usize, String, String, SpaceMeta)> {
        self.store
            .top_spaces()
            .into_iter()
            .filter(|s| s.3.is_none())
            .enumerate()
            .map(|(i, (k, name, _, _, meta))| (i, k, name, meta))
            .collect()
    }

    pub(crate) fn resolved_active_space(&self) -> Option<(usize, String, String, SpaceMeta)> {
        let spaces = self.visible_spaces();
        if spaces.is_empty() { return None; }
        let want = self.store.active_space().or_else(|| self.store.active_top());
        want.and_then(|k| spaces.iter().find(|s| s.1 == k).cloned())
            .or_else(|| spaces.into_iter().next())
    }

    pub(crate) fn active_space_tree_scope(&self) -> Option<String> {
        self.resolved_active_space().map(|s| s.1)
    }

    pub(crate) fn space_look_on(&self, meta: &SpaceMeta, dark: bool) -> SpaceLook {
        let theme = space_theme::theme_for(meta.space_color.as_deref(), meta.space_intensity);
        let forced = if dark { SpaceAppearance::Dark } else { SpaceAppearance::Light };
        space_theme::resolve(&theme.with_appearance(forced), dark, theme::glass_opacity())
    }

    pub(crate) fn active_space_dark_override(&self) -> Option<bool> {
        let (_, _, _, meta) = self.resolved_active_space()?;
        match meta.space_appearance.as_deref().map(SpaceAppearance::parse)? {
            SpaceAppearance::Light => Some(false),
            SpaceAppearance::Dark => Some(true),
            SpaceAppearance::Auto => None,
        }
    }

    pub(crate) fn active_space_visual(&self) -> (SpaceLook, bool) {
        let Some((_, key, _, meta)) = self.resolved_active_space() else {
            return (space_theme::resolve(&SpaceTheme::default(), theme::base_dark(), theme::glass_opacity()), false);
        };
        let live = self.folder_drag.space_editor.as_ref().filter(|e| e.key == key).and_then(|e| e.live_intensity);
        resolve_space_visual(&meta, live, theme::base_dark(), theme::glass_opacity())
    }

    pub(crate) fn active_space_surface_spec(&self) -> Option<(u32, f32)> {
        let (look, tinted) = self.active_space_visual();
        tinted.then_some((look.surface_rgb, look.intensity))
    }

    pub(crate) fn sync_active_space_theme_atomics(&self) -> bool {
        let dark_changed = theme::set_space_dark_override(self.active_space_dark_override());
        let tint_changed = theme::set_active_space_theme(self.active_space_surface_spec());
        dark_changed || tint_changed
    }

    pub(crate) fn sync_active_space_theme(&mut self, cx: &mut Context<Self>) {
        if self.sync_active_space_theme_atomics() {
            crate::settings::refresh_all(self, cx);
        } else {
            cx.refresh_windows();
            cx.notify();
        }
    }

    pub(crate) fn sync_active_space_theme_live(&mut self, cx: &mut Context<Self>) {
        self.sync_active_space_theme_atomics();
        for editor in self.all_editors() {
            editor.update(cx, |_, cx| cx.notify());
        }
        cx.refresh_windows();
        cx.notify();
    }

    pub(crate) fn record_space_last_doc(&self, doc_id: &str) {
        if let Some(e) = self.entries.iter().find(|e| e.id == doc_id && !e.top.is_empty()) {
            let _ = self.store.set_space_last_doc(&e.top, Some(e.id.clone()));
        }
    }

    pub(crate) fn activate_space_only(&mut self, target_key: &str, cx: &mut Context<Self>) {
        if let Some((_, prev_key, _, _)) = self.resolved_active_space() && prev_key != target_key {
            if self.view == View::Doc
                && let Some(cur) = self.current.as_deref()
                && self.entries.iter().any(|e| e.id == cur && e.top == prev_key)
            {
                let _ = self.store.set_space_last_doc(&prev_key, Some(cur.to_string()));
            } else if self.view == View::Default {
                let _ = self.store.set_space_last_doc(&prev_key, None);
            }
        }
        let _ = self.store.set_active_space(Some(target_key.to_string()));
        self.store.set_active_top(target_key);
        self.expanded.insert(crate::shared_store::top_row(target_key));
        self.row_menu = None;
        self.folder_drag.fav_menu = None;
        self.folder_drag.space_switcher = None;
        self.folder_drag.space_editor = None;
        self.list_scroll.set_offset(point(px(0.), px(0.)));
        self.sync_active_space_theme(cx);
    }

    pub(crate) fn switch_space_in(&mut self, target_key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.resolved_active_space().is_some_and(|(_, k, _, _)| k == target_key) {
            self.folder_drag.space_switcher = None;
            cx.notify();
            return;
        }
        self.finish_active_board_pending(window, cx);
        let target = target_key.to_string();
        if !self.save_before(cx, move |w, window, cx| w.switch_space_in(&target, window, cx)) {
            return;
        }
        self.activate_space_only(target_key, cx);
        self.clear_active_pane(window, cx);
        cx.notify();
    }

    pub fn switch_space_by_index(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, target_key, _, _)) = self.visible_spaces().into_iter().nth(idx) else { return };
        self.switch_space_in(&target_key, window, cx);
    }

    pub(crate) fn space_sidebar_bg(&self, window: &Window) -> Option<Background> {
        let (space_look, space_tinted) = self.active_space_visual();
        if !space_tinted { return None }
        let stops = crate::themes::space_theme::sidebar_stops(
            &space_look,
            theme::dark(),
            theme::glass_whole_app(),
            window.is_fullscreen(),
            theme::glass_opacity(),
            theme::glass(),
        );
        (stops.len() >= 2).then(|| linear_gradient(180., linear_color_stop(stops[0], 0.), linear_color_stop(stops[1], 1.)))
    }

    pub(crate) fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.tree_lit = self.tree_ring(window);
        self.more_bounds.borrow_mut().clear();
        self.settle_sidebar_drop(cx);
        crate::devtools::rows_begin(window);

        let (space_look, space_tinted) = self.active_space_visual();
        let space_dark = space_tinted.then_some(space_look.dark);
        self.sync_active_space_theme_atomics();

        let active_space_key = self.resolved_active_space().map(|s| s.1);
        let add = active_space_key.clone().map(|space_key| {
            crate::ui::header_icon("section-add", "folder-plus")
                .on_dark(space_dark)
                .tip(crate::settings::tr("新建文件夹", "New folder"), None)
                .on_click(cx.listener(move |w, _: &ClickEvent, window, cx| {
                    w.new_folder(Some(crate::shared_store::top_row(&space_key)), window, cx);
                }))
        });
        let header = self.sidebar_header_with(add, space_dark, cx);
        let avail_w = (self.sidebar_w(window) - 2. * SB_X).max(60.);
        let favs_grid = self.render_favorites(&space_look, space_tinted, avail_w, cx);
        let fav_menu = self.render_fav_menu(cx);
        let space_switcher = (self.batch.is_none()).then(|| self.render_space_switcher(cx)).flatten();
        let space_editor = self.render_space_editor(window, cx);

        let nav = div().flex_none();

        let mut fixed = div().flex_none().flex().flex_col().px(px(SB_X));
        let mut list = div().flex().flex_col().px(px(SB_X)).pb(px(8.));
        let pinned: Vec<Entry> = fdl_core::pins::sorted(self.entries.iter()).into_iter().cloned().collect();
        if !pinned.is_empty() {
            fixed = fixed.child(self.section(0, crate::settings::text("置顶"), &space_look, space_tinted, cx));
            if !self.folded[0] {
                let ids: Vec<String> = pinned.iter().map(|e| e.id.clone()).collect();
                let offsets = self.pin_offsets(&ids, window);
                let mut rows = div().flex().flex_col()
                    .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, window, cx| {
                        if w.folder_drag.pins.active.as_ref().is_some() { w.move_pin_drag(ev.position, ev.pressed_button == Some(MouseButton::Left), window, cx); }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|w, _, window, cx| w.finish_pin_click(window, cx)));
                for (e, off) in pinned.iter().zip(offsets) {
                    rows = rows.child(self.pin_row(&e.id, off, self.doc_row(e, "pinned", 0, false, cx)));
                }
                let scroll = window.use_keyed_state("sidebar-pinned-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
                fixed = fixed.child(div().id("sidebar-pinned").max_h(window.viewport_size().height / 3.)
                    .overflow_y_scroll().track_scroll(&scroll).child(rows)
                    .child(crate::design::scroll::bar("sidebar-pinned", &scroll, 0.)));
            }
            fixed = fixed.child(div().h(px(GROUP_GAP - SECTION_TOP)));
        }
        let tops = self.store.shown_tops();
        let load = if crate::loading::adding(cx) { crate::loading::Phase::Gone } else { crate::loading::phase(cx) };
        if tops.is_empty() {
            list = list.child(self.empty_sidebar(cx));
        } else {
            let first = pinned.is_empty();
            let in_batch = self.batch.is_some();
            if in_batch { fixed = fixed.child(div().when(first, |d| d.mt(px(-SECTION_TOP))).child(self.section(1, crate::settings::text("我的文档"), &space_look, space_tinted, cx))); }
            list = list.child(self.render_folder_rows(window, cx));
            if let Some(space_key) = active_space_key.as_deref()
                && !in_batch
                && !load.loading()
                && self.folder_drag.is_empty_shown()
            {
                list = list.child(self.empty_space_sidebar(space_key, &space_look, space_tinted, cx));
            }
        }
        if load.loading() { list = div().flex().flex_col().px(px(SB_X)).pb(px(8.)).child(crate::loading::sidebar_rows(load, crate::loading::t(cx))); }
        else if load.moving() { list = div().relative().child(list.opacity(1. - load.cover())).child(crate::loading::sidebar_rows(load, crate::loading::t(cx)).absolute().top_0().left(px(SB_X)).right(px(SB_X))); }
        let footer_btn = |id: &'static str, name: &'static str, tip: &'static str, enabled: bool, on: bool| {
            Button::ghost(id).on_dark(space_dark).w(px(36.)).h(px(32.)).icon(if on { format!("{name}-filled") } else { name.to_string() }).selected(on).disabled(!enabled).tip(tip, None)
        };
        let some = self.batch.as_ref().is_some_and(|b| !b.is_empty());
        let footer = if self.batch.is_none() {
            self.render_space_bar(&space_look, space_tinted, cx)
        } else {
            div()
                .flex_none()
                .flex()
                .flex_col()
                .child(
                    div().h(px(46.)).mx(px(SB_X + 6. + 10. - 18.)).flex().items_center().gap(px(4.))
                        .child(footer_btn("bt-copy", "copy", crate::settings::text("创建副本"), some, false).on_click(cx.listener(|w, _, window, cx| w.batch_copy(window, cx))))
                        .child(footer_btn("bt-move", "folder-input", crate::settings::text("移动到"), some, false).on_click(cx.listener(|w, _, window, cx| w.batch_move(window, cx))))
                        .child(footer_btn("bt-delete", "bin", crate::settings::text("删除"), some, false).on_click(cx.listener(|w, _, _, cx| w.ask_batch_delete(cx)))),
                )
                .into_any_element()
        };

        div()
            .w(px(self.sidebar_w(window)))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .when_some(self.space_sidebar_bg(window), |d, bg| d.bg(bg))
            .child(header)
            .children(favs_grid)
            .child(nav)
            .child(fixed)
            .child(self.sidebar_drop_zone(div().id("doc-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.list_scroll).child(list).child(crate::design::scroll::bar("doc-list", &self.list_scroll, 0.)), cx))
            .child(footer)
            .children(fav_menu)
            .children(space_switcher)
            .children(space_editor)
            .into_any_element()
    }

    fn empty_space_sidebar(&self, space_key: &str, space_look: &SpaceLook, space_tinted: bool, cx: &mut Context<Self>) -> Div {
        let fg = if space_tinted { space_look.muted } else { Theme::text_caption() };
        let top_doc = crate::shared_store::top_row(space_key);
        let top_folder = top_doc.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(4.))
            .pt(px(12.))
            .child(
                div()
                    .px(px(8.))
                    .pb(px(6.))
                    .text_size(px(theme::ui_font()))
                    .line_height(px(theme::ui_font() + 7.))
                    .text_color(fg)
                    .child(crate::settings::tr("暂无文档", "No documents yet")),
            )
            .child(
                MenuItem::new("empty-space-doc")
                    .icon("doc")
                    .label(crate::settings::tr("新建文档", "New document"))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        let md = w.quick_markdown(Some(&top_doc));
                        w.create_doc(md, Some(top_doc.clone()), window, cx);
                    })),
            )
            .child(
                MenuItem::new("empty-space-folder")
                    .icon("folder")
                    .label(crate::settings::tr("新建文件夹", "New folder"))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.new_folder(Some(top_folder.clone()), window, cx);
                    })),
            )
    }

    pub(crate) fn render_resize_handle(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let w = self.sidebar_w(window);
        let dragging = self.sidebar_drag;
        div()
            .id("sidebar-resize")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(w - 6.))
            .w(px(15.))
            .group("sidebar-resize")
            .cursor(CursorStyle::ResizeLeftRight)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(5.))
                    .w(px(2.))
                    .rounded(px(1.))
                    .when(dragging, |d| d.bg(Theme::primary()))
                    .group_hover("sidebar-resize", |s| s.bg(Theme::primary())),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, _, window, cx| {
                    cx.stop_propagation();
                    ws.sidebar_width = ws.sidebar_w(window);
                    ws.sidebar_drag = true;
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    pub(crate) fn render_resize_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.sidebar_drag {
            return None;
        }
        let end = |ws: &mut Workspace, cx: &mut Context<Workspace>| {
            ws.sidebar_drag = false;
            let mut s = ws.store.settings();
            s.sidebar_width = Some(ws.sidebar_width);
            let _ = ws.store.save_settings(&s);
            cx.notify();
        };
        Some(
            deferred(
                div()
                    .id("sidebar-resize-overlay")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(move |ws, ev: &MouseMoveEvent, window, cx| {
                        if ev.pressed_button != Some(MouseButton::Left) {
                            return end(ws, cx);
                        }
                        ws.sidebar_width = f32::from(ev.position.x);
                        ws.sidebar_width = ws.sidebar_w(window);
                        cx.notify();
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(move |ws, _, _, cx| end(ws, cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(move |ws, _, _, cx| end(ws, cx))),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    fn section(&self, idx: usize, title: impl AsRef<str>, space_look: &SpaceLook, space_tinted: bool, cx: &mut Context<Self>) -> Div {
        let title = crate::settings::label(title);
        let group = SharedString::from(format!("section-{idx}"));
        let folded = self.folded[idx];
        let space_dark = space_tinted.then_some(space_look.dark);
        let title_fg = if space_tinted { space_look.muted } else { Theme::sidebar_section() };
        let ink_fg = if space_tinted { space_look.ink } else { Theme::text() };
        let chev_fg = if space_tinted { space_look.toolbar } else { Theme::icon() };
        let hover_bg = if space_tinted { space_look.hover } else { Theme::sidebar_glass_hover() };
        let trigger = |id: &'static str, name: &'static str| Button::ghost(id).sized(ButtonSize::Xs).on_wash().on_dark(space_dark).icon(name);
        let row = div().h(px(if idx == 1 { library_h() } else { SECTION_H })).pl(px(4.)).pt(px(SECTION_TOP)).flex().items_center().group(group.clone());
        if let (1, Some(sel)) = (idx, self.batch.as_ref()) {
            let n = sel.len();
            let active_space = self.active_space_tree_scope();
            let scope: Vec<String> = crate::tree::Tree::new(&self.entries)
                .rows(|_| true)
                .into_iter()
                .filter(|(e, _)| self.in_batch_scope(&e.id) && active_space.as_ref().is_none_or(|k| &e.top == k))
                .take(BATCH_LIMIT)
                .map(|(e, _)| e.id.clone())
                .collect();
            let all = n > 0 && n >= scope.len();
            return row
                .child(
                    div()
                        .id("batch-all")
                        .ml(px(6.))
                        .size(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_control()
                        .group("batch-all")
                        .child(checkbox(if all { Check::On } else if n > 0 { Check::Partial } else { Check::Off }, false))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            let ids = if all { vec![] } else { scope.clone() };
                            w.batch = Some(ids);
                            cx.notify();
                        })),
                )
                .child(div().flex_1().min_w_0().ml(px(8.)).text_size(px(theme::ui_font())).line_height(px((theme::ui_font() * 1.46).round())).text_color(ink_fg).child(crate::localized_format!("已选 {n} 项", "Selected: {n}")))
                .child(
                    trigger("batch-exit", "x").ml(px(8.)).mr(px(4.))
                        .tip(crate::settings::text("退出批量操作"), None)
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.batch = None;
                            w.row_menu = None;
                            cx.notify();
                        })),
                );
        }
        row.child(
            div()
                .id(SharedString::from(format!("section-title-{idx}-{folded}")))
                .relative().children(crate::devtools::row_probe(title.clone()))
                .px(px(4.))
                .h(px(22. + (theme::ui_font() - 13.).max(0.) * 2.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .cursor_control()
                .hover(move |s| s.bg(hover_bg))
                .tip(if folded { crate::settings::text("点击展开") } else { crate::settings::text("点击折叠") }, None)
                .child(div().pr(px(4.)).text_size(px(theme::ui_font())).line_height(px((theme::ui_font() * 1.46).round())).font_weight(FontWeight::SEMIBOLD).text_color(title_fg).child(title))
                .child(
                    div()
                        .when(!folded, |d| d.opacity(0.).group_hover(group, |s| s.opacity(1.)))
                        .child(icon(if folded { "chevron-right" } else { "chevron-down" }, 10., chev_fg)),
                )
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.folded[idx] = !w.folded[idx];
                    cx.notify();
                })),
        )
    }

    pub(crate) fn in_batch_scope(&self, id: &str) -> bool {
        if crate::shared_store::top_of_row(id).is_some() { return false; }
        if self.batch.is_none() { return true; }
        self.batch_top.as_ref().is_none_or(|k| self.entries.iter().any(|e| e.id == id && &e.top == k))
    }

    pub(crate) fn toggle_check(&mut self, id: &str) -> bool {
        if crate::shared_store::top_of_row(id).is_some() { return false; }
        if self.batch.is_none() { self.batch_top = None; }
        let sel = self.batch.get_or_insert_with(Vec::new);
        if let Some(i) = sel.iter().position(|x| x == id) {
            sel.remove(i);
        } else if sel.len() < BATCH_LIMIT {
            sel.push(id.to_string());
        } else {
            return false;
        }
        true
    }

    fn checked(&self) -> Vec<String> {
        let Some(sel) = &self.batch else { return vec![] };
        self.entries.iter().filter(|e| sel.contains(&e.id)).map(|e| e.id.clone()).collect()
    }

    pub(crate) fn batch_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.checked();
        if !ids.is_empty() { self.copy_docs(&ids, false, crate::settings::tr("批量创建副本", "Duplicate selection"), window, cx); }
    }

    pub(crate) fn batch_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.checked();
        if !ids.is_empty() {
            self.open_move_checked(ids, window, cx);
        }
    }

    pub(crate) fn ask_batch_delete(&mut self, cx: &mut Context<Self>) {
        let ids = self.checked();
        if !ids.is_empty() {
            for id in &ids {
                let row = self.row_of(id);
                if let Some(by) = self.store.lock_of(&row) {
                    self.show_locked_refused(&row, &by, cx);
                    return;
                }
                if let Err(e) = self.store.ensure_none_locked_in(&row)
                    && self.handle_lock_error(&e, &row, true, cx)
                {
                    return;
                }
            }
            self.confirm = Some(Confirm::Delete { ids, batch: true });
            self.row_menu = None;
            cx.notify();
        }
    }

    fn row_base(&self, e: &Entry, key: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = e.id.clone();
        let id2 = e.id.clone();
        let (in_lib, pinned) = (key == "doc", key == "pinned");
        div()
            .id(SharedString::from(format!("{key}-{}", e.id)))
            .group("doc-row")
            .mb(px(ROW_GAP))
            .rounded(px(ROW_R))
            .cursor_default()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                    if w.rename.as_ref().is_some_and(|r| r.id == id) {
                        return;
                    }
                    w.row_menu = None;
                    if in_lib { w.tree_cursor = Some(id.clone()); }
                    if in_lib && !ev.modifiers.shift && w.batch.as_ref().is_some_and(|b| b.contains(&id)) {
                        w.folder_drag.batch_press = true;
                        w.arm_folder_drag(&id, ev.position, cx);
                        return;
                    }
                    if in_lib && (w.batch.is_some() || ev.modifiers.shift) && w.in_batch_scope(&id) {
                        w.toggle_check(&id);
                        window.focus(&w.focus, cx);
                        cx.notify();
                        return;
                    }
                    w.folder_drag.tab_press = ev.modifiers.secondary(cx);
                    if in_lib { w.arm_folder_drag(&id, ev.position, cx); }
                    else if pinned { w.arm_pin_drag(&id, ev.position, cx); }
                }),
            )
            .on_mouse_up(MouseButton::Middle, cx.listener({ let id = id2.clone(); move |w, _, window, cx| { let to = w.note_or(&id); w.open_in(&to, crate::tabs::OpenIn::Behind, window, cx); } }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                    if in_lib { w.tree_cursor = Some(id2.clone()); }
                    let batch = in_lib && w.batch.is_some();
                    if batch && !w.batch.as_ref().is_some_and(|b| b.contains(&id2)) && !w.toggle_check(&id2) {
                        return;
                    }
                    w.row_menu = Some(RowMenu { id: id2.clone(), pos: ev.position, corner: Anchor::TopLeft, sub: false, batch, from: None });
                    window.focus(&w.focus, cx);
                    cx.notify();
                }),
            )
    }

    fn more_button(&self, e: &Entry, key: &str, space_dark: Option<bool>, cx: &mut Context<Self>) -> Button {
        let id = e.id.clone();
        let slot = format!("{key}-{}", e.id);
        let slot2 = slot.clone();
        let record = self.more_bounds.clone();
        let lookup = self.more_bounds.clone();
        let from = format!("sidebar:{slot}");
        let open = self.row_menu.as_ref().is_some_and(|m| m.id == e.id && m.from.as_ref() == Some(&from));
        let (kid, kslot, klookup, kfrom) = (id.clone(), slot.clone(), self.more_bounds.clone(), from.clone());
        let reveal = (key == "doc").then(|| self.folder_drag.reveal(&e.id));
        Button::ghost(SharedString::from(format!("more-{slot}")))
            .sized(ButtonSize::Xs)
            .on_wash()
            .on_dark(space_dark)
            .relative()
            .mr(px(4.))
            .icon("ellipsis")
            .when(!open, |d| match reveal { Some(a) => d.opacity(a), None => d.opacity(0.).group_hover("doc-row", |s| s.opacity(1.)) })
            .has_popup().selected(open)
            .child(canvas(move |b, _, _| record.borrow_mut().insert(slot.clone(), b), |_, _, _, _| {}).absolute().inset_0())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |w, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if open { w.row_menu = None; cx.notify(); return; }
                    let Some(b) = lookup.borrow().get(&slot2).copied() else { return };
                    let in_folder = w.entries.iter().any(|e| e.id == id && e.meta.parent.is_some());
                    let menu_h = row_menu_height(ROW_ITEMS + usize::from(w.takes_children(&id)) + usize::from(in_folder), ROW_DIVIDERS);
                    let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, Some(menu_h));
                    w.row_menu = Some(RowMenu { id: id.clone(), pos, corner, sub: false, batch: false, from: Some(from.clone()) });
                    window.focus(&w.focus, cx);
                    cx.notify();
                }),
            )
            .on_click(crate::design::focus::keyboard_click(cx.listener(move |w, _, _, cx| {
                if open { w.row_menu = None; cx.notify(); return; }
                let Some(b) = klookup.borrow().get(&kslot).copied() else { return };
                let menu_h = row_menu_height(ROW_ITEMS + usize::from(w.takes_children(&kid)), ROW_DIVIDERS);
                let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, Some(menu_h));
                w.row_menu = Some(RowMenu { id: kid.clone(), pos, corner, sub: false, batch: false, from: Some(kfrom.clone()) });
                cx.notify();
            })))
    }

    fn add_button(&self, e: &Entry, key: &str, space_dark: Option<bool>, cx: &mut Context<Self>) -> Button {
        let id = e.id.clone();
        let slot = format!("add-{key}-{}", e.id);
        let (record, lookup) = (self.more_bounds.clone(), self.more_bounds.clone());
        let anchor = |b: Bounds<Pixels>| crate::design::hang(b, crate::design::Align::Start, None).0;
        let open = self.create_menu.as_ref().is_some_and(|m| m.2.as_ref() == slot.as_str());
        Button::ghost(SharedString::from(format!("add-{key}-{}", e.id)))
            .sized(ButtonSize::Xs)
            .on_wash()
            .on_dark(space_dark)
            .relative()
            .opacity(if open { 1. } else { self.folder_drag.reveal(&e.id) })
            .has_popup().selected(open)
            .icon("plus")
            .child({ let slot = slot.clone(); canvas(move |b, _, _| { record.borrow_mut().insert(slot.clone(), b); }, |_, _, _, _| {}).absolute().inset_0() })
            .tip(crate::settings::tr("新建", "New"), None)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |w, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                w.row_menu = None;
                let Some(pos) = lookup.borrow().get(&slot).copied().map(anchor) else { return };
                w.set_create_menu(if open { None } else { Some((Some(id.clone()), pos, slot.clone().into())) }, window, cx);
            }))
    }

    pub(crate) fn doc_row(&self, e: &Entry, key: &str, depth: usize, _kids: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let row_h = sidebar_density_px();
        let (space_look, space_tinted) = self.active_space_visual();
        let space_dark = space_tinted.then_some(space_look.dark);
        let drop_target = self.folder_drop_target(&e.id);
        let note = e.note.as_deref();
        let folder = e.meta.folder.is_some() && note.is_none();
        let heading = key == "doc" && crate::shared_store::top_of_row(&e.id).is_some();
        let lib_batch = self.batch.is_some() && key == "doc";
        let float = key == "doc" && !lib_batch && self.rename.as_ref().is_none_or(|r| r.id != e.id);
        let menu_open = self.row_menu.as_ref().is_some_and(|m| m.id == e.id && !m.batch && m.from.as_deref().is_some_and(|f| f.starts_with("sidebar:"))) || (folder && self.create_menu.as_ref().is_some_and(|(p, _, _)| p.as_deref() == Some(e.id.as_str())));
        let cloud = (float && heading).then(|| crate::shared_store::top_of_row(&e.id)).flatten()
            .and_then(|k| self.cloud_hover(k, if menu_open { 1. } else { self.folder_drag.reveal(&e.id) }, cx));
        let give = if float { (if folder { 52. } else { 28. } + if cloud.is_some() { crate::cloud::ui::sidebar::CLOUD_W } else { 0. }) * if menu_open { 1. } else { self.folder_drag.reveal(&e.id) } } else { 0. };
        let selected = (self.view == View::Doc && (self.current.as_deref() == Some(e.id.as_str()) || (note.is_some() && self.current.as_deref() == note))) || (self.view == View::Folder && self.folder_current.as_deref() == Some(e.id.as_str()))
            || (key == "doc" && self.sidebar_here.as_deref() == Some(e.id.as_str()));
        let heading_fg = if space_tinted { space_look.ink } else { Theme::sidebar_section() };
        let row_fg = if space_tinted { space_look.ink } else { Theme::sidebar_glass_text() };
        let row_fg_on = if space_tinted { space_look.ink } else { Theme::sidebar_text_on() };
        let hover_bg = if space_tinted { space_look.hover } else { Theme::sidebar_glass_hover() };
        let selected_bg = if space_tinted { space_look.active_pill } else { Theme::sidebar_glass_selected() };
        let chev_fg = if space_tinted { space_look.toolbar } else { Theme::sidebar_glass_chevron() };
        let folder_ic_fg = if space_tinted { space_look.folder_outline } else { Theme::icon() };
        let doc_ic_fg = if space_tinted { space_look.toolbar } else { Theme::icon() };
        let renaming = self.rename.as_ref().filter(|r| r.id == e.id).map(|r| r.field.clone());
        let is_renaming = renaming.is_some();
        let target_id = note.unwrap_or(&e.id);
        let row_lock = self.store.lock_of(target_id);
        let row_enc = self.store.is_encrypted(target_id);
        let row_enc_locked = row_enc && !self.store.is_unlocked(target_id);
        let title = match renaming {
            Some(field) => {
                let a = self.folder_drag.rename_in(&e.id);
                let r = ROW_R - 2.;
                div()
                    .ml(px(2.))
                    .mr(px(4.))
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .relative()
                    .child(div().absolute().inset(px(-3.)).rounded(px(r + 3.)).bg(Theme::sidebar_field_ring().opacity(a)))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded(px(r))
                            .bg(crate::theme::raised(Theme::bg_body()).opacity(a))
                            .border_1()
                            .border_color(Theme::sidebar_field_edge().opacity(a))
                            .text_size(px(theme::ui_font()))
                            .child(field),
                    )
                    .into_any_element()
            }
            None => div()
                .pl(px(9.))
                .flex_1()
                .min_w_0()
                .text_size(px(theme::ui_font()))
                .line_height(px(row_h))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .mr(px(give))
                .text_color(if heading { heading_fg } else if drop_target || selected { row_fg_on } else { row_fg })
                .when(heading, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when((key == "doc" && e.meta.folder_pinned) || row_lock.is_some() || row_enc, |d| d.flex().items_center().gap(px(4.))
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().child(ui_text(display_title(&e.title))))
                    .when(key == "doc" && e.meta.folder_pinned, |d| d.child(icon("pin", 12., if space_tinted { space_look.muted } else { Theme::icon_muted() }).flex_none()))
                    .when(row_enc, |d| d.child(icon("lock", 11., if row_enc_locked { crate::design::color::warning() } else { crate::design::color::muted_foreground() }).flex_none()))
                    .children(row_lock.as_ref().map(crate::lock_ui::render_sidebar_lock_icon)))
                .when(!((key == "doc" && e.meta.folder_pinned) || row_lock.is_some() || row_enc), |d| d.child(ui_text(display_title(&e.title))))
                .into_any_element(),
        };
        if heading && crate::cloud::Cloud::is_fake(cx) { crate::cloud::Cloud::lend_fake(&self.store.top_folders(), cx) }
        let heading_top = heading.then(|| crate::shared_store::top_of_row(&e.id).map(str::to_string)).flatten();
        let heading_meta = heading_top.as_deref().and_then(|k| self.store.space_meta(k));
        let heading_icon = heading.then(|| {
            let emoji = heading_meta.as_ref().and_then(|m| m.space_icon.as_deref()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let sym = crate::themes::space_theme::resolved_space_symbol(heading_meta.as_ref().and_then(|m| m.space_symbol.as_deref()));
            let ic_fg = heading_meta.as_ref().and_then(|m| {
                space_theme::is_tinted(m.space_color.as_deref(), m.space_intensity)
                    .then(|| self.space_look_on(m, space_look.dark).toolbar)
            }).unwrap_or_else(|| if space_tinted { space_look.toolbar } else { Theme::icon() });
            div()
                .id(SharedString::from(format!("space-heading-icon-{}", e.id)))
                .size(px(20.))
                .mr(px(6.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(match emoji {
                    Some(em) => div().text_size(px(theme::ui_font() + 1.)).line_height(px(theme::ui_font() + 5.)).child(em).into_any_element(),
                    None => icon(sym, 16., ic_fg).into_any_element(),
                })
        });
        let title = if heading && self.rename.as_ref().is_none_or(|r| r.id != e.id) {
            let open = self.expanded.contains(&e.id);
            let top = heading_top.as_deref();
            let custom_name = heading_meta.as_ref().and_then(|m| m.space_name.clone());
            let shown_heading = custom_name.unwrap_or_else(|| display_title(&e.title));
            let sync_tip = top.and_then(|k| crate::cloud::Cloud::folder(k, cx)).and_then(crate::cloud::ui::sidebar::tip);
            let mark = top.and_then(|k| self.cloud_mark(k, cx));
            let coming = top.and_then(|k| crate::cloud::Cloud::folder(k, cx))
                .is_some_and(|f| matches!(f.state, fdl_core::remote::cloud::status::SyncState::Syncing { phase: fdl_core::remote::cloud::status::Phase::FirstDownload, .. }));
            let name = div().min_w_0().flex_shrink(1.).text_size(px(theme::ui_font())).line_height(px(row_h))
                .overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(heading_fg).font_weight(FontWeight::SEMIBOLD)
                .when(coming, |d| d.opacity(0.35 + 0.5 * crate::cloud::ui::shimmer(0.))
                    .child(canvas(|_, _, _| {}, |_, _, window, _| window.request_animation_frame()).absolute().size_0()))
                .child(ui_text(shown_heading));
            div().flex_1().min_w_0().mr(px(give)).flex().items_center()
                .child(match sync_tip { Some(t) => name.id(SharedString::from(format!("sync-name-{}", e.id))).tip(&t, None).into_any_element(), None => name.into_any_element() })
                .children(top.and_then(|k| self.store.top_hint(k)).map(|hint| div().pl(px(6.)).min_w_0().flex_shrink(2.).text_size(px(theme::ui_font_small())).line_height(px(row_h))
                    .overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(if space_tinted { space_look.muted } else { Theme::text_placeholder() }).child(ui_text(hint))))
                .child(div().id(SharedString::from(format!("fold-{}", e.id))).ml(px(2.)).size(px(18.)).flex_none().flex().items_center().justify_center()
                    .rounded(px(5.)).cursor_control().hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, cx.listener(|w, ev: &MouseDownEvent, _, _| {
                        w.folder_drag.icon_press = true;
                        w.folder_drag.icon_alt = ev.modifiers.alt;
                    }))
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., chev_fg)))
                .when(row_enc, |d| d.child(div().ml(px(4.)).flex_none().child(icon("lock", 11., if row_enc_locked { crate::design::color::warning() } else { crate::design::color::muted_foreground() }))))
                .children(row_lock.as_ref().map(|by| div().ml(px(4.)).flex_none().child(crate::lock_ui::render_sidebar_lock_icon(by))))
                .children(mark)
                .into_any_element()
        } else { title };
        let batch = self.batch.as_ref().filter(|_| key == "doc" && self.in_batch_scope(&e.id));
        let checked = batch.is_some_and(|b| b.contains(&e.id));
        let blocked = batch.is_some_and(|b| !checked && b.len() >= BATCH_LIMIT);
        self.row_base(e, key, cx)
            .h(px(row_h))
            .w_full()
            .relative()
            .when(key == "doc" && self.tree_lit.as_deref() == Some(e.id.as_str()), |d| d.child(crate::design::focus::ring(ROW_R)))
            .children(crate::devtools::row_probe(display_title(&e.title)))
            .flex()
            .items_center()
            .when(checked || (selected && key != "doc"), |d| d.bg(selected_bg))
            .when(!selected && !checked && !drop_target && key != "doc", |d| d.hover(move |s| s.bg(hover_bg)))
            .pl(px(6. + INDENT * depth as f32))
            .when(batch.is_some(), |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("check-{}", e.id)))
                        .size(px(20.))
                        .mr(px(4.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(blocked, |d| d.tip(crate::settings::text("无法选中，选择的页面数已到达上限"), None))
                        .child(checkbox(if checked { Check::On } else { Check::Off }, blocked)),
                )
            })
            .when_some(heading_icon, |d, ic| d.child(ic))
            .when(!heading, |d| d.child({
                let toggle = e.meta.folder.is_some() && key == "doc" && !drop_target && (heading || self.folder_drag.has_children(&e.id));
                let chevron = if heading { 1. } else if toggle { self.folder_drag.reveal(&e.id) } else { 0. };
                let open = self.expanded.contains(&e.id);
                div().size(px(20.)).flex_none().flex().items_center().justify_center().relative()
                    .when(toggle, |d| d.rounded(px(5.)).hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(MouseButton::Left, cx.listener(|w, ev: &MouseDownEvent, _, _| {
                            w.folder_drag.icon_press = true;
                            w.folder_drag.icon_alt = ev.modifiers.alt;
                        })))
                    .map(|d| match &e.icon {
                    _ if folder => {
                        let s = if key == "doc" { self.folder_drag.pop(&e.id) } else { 1. };
                        let o = if drop_target || !toggle { 0. } else if key == "doc" { self.folder_drag.open_icon(&e.id, open) } else if open { 1. } else { 0. };
                        let face = |name: &'static str, a: f32| div().absolute().inset_0().flex().items_center().justify_center().opacity((1. - chevron) * a)
                            .child(icon(name, ROW_ICON, folder_ic_fg).with_transformation(Transformation::scale(size(s, s))));
                        d.when(o < 0.995, |d| d.child(face(if drop_target { "folder-input" } else { "folder" }, 1. - o)))
                            .when(o > 0.005, |d| d.child(face("folder-open", o)))
                        .when(chevron > 0.005, |d| d.child(div().absolute().inset_0().flex().items_center().justify_center().opacity(chevron)
                            .child(icon("disclosure", ROW_ICON, chev_fg)
                                .with_transformation(Transformation::rotate(radians(if open { std::f32::consts::FRAC_PI_2 } else { 0. }))))))
                    }
                    _ if note.is_some() => {
                        let face = div().absolute().inset_0().flex().items_center().justify_center().opacity(1. - chevron);
                        d.child(match &e.icon {
                            Some(em) if !e.meta.markdown => face.text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 7.)).child(em.clone()),
                            _ => face.child(icon(crate::search::file_glyph(&e.meta), ROW_ICON, doc_ic_fg)),
                        })
                        .when(chevron > 0.005, |d| d.child(div().absolute().inset_0().flex().items_center().justify_center().opacity(chevron)
                            .child(icon("disclosure", ROW_ICON, chev_fg)
                                .with_transformation(Transformation::rotate(radians(if open { std::f32::consts::FRAC_PI_2 } else { 0. }))))))
                    }
                    _ if e.meta.named_by_file() => d.child(icon(crate::search::file_glyph(&e.meta), ROW_ICON, doc_ic_fg)),
                    Some(em) => d.text_size(px(theme::ui_font())).line_height(px(theme::ui_font() + 7.)).child(em.clone()),
                    None => d.child(icon("doc", ROW_ICON, doc_ic_fg)),
                })
            }))
            .child(title)
            .children((crate::cloud::Cloud::any_conflict(cx) && if heading { crate::shared_store::top_of_row(&e.id).and_then(|k| self.store.top_path(k)).is_some_and(|d| crate::cloud::Cloud::conflict_under(&d, cx)) }
                    else if folder { self.store.folder_dir(Some(&e.id)).is_some_and(|d| crate::cloud::Cloud::conflict_under(&d, cx)) }
                    else { self.store.file_path(note.unwrap_or(&e.id)).is_some_and(|p| crate::cloud::Cloud::has_conflict(&p, cx)) })
                .then(|| div().id(SharedString::from(format!("conflict-dot-{}", e.id))).flex_none().mr(px(10. + give)).flex().items_center()
                    .tip(crate::settings::tr("有改动待确认", "Edits to review"), None)
                    .child(crate::design::StatusDot::new().color(crate::design::color::warning()))))
            .when(float, |d| {
                let end = div().absolute().top_0().bottom_0().right_0().flex().items_center().children(cloud);
                d.child(if folder { end.child(self.more_button(e, key, space_dark, cx).mr(px(0.))).child(self.add_button(e, key, space_dark, cx).ml(px(2.)).mr(px(4.))) }
                    else { end.child(self.more_button(e, key, space_dark, cx)) })
            })
            .when(!is_renaming && key != "doc" && batch.is_none(), |d| d.child(self.more_button(e, key, space_dark, cx)))
    }

    pub(crate) fn render_row_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(m) = self.row_menu.clone() else { return vec![] };
        if let Some(key) = crate::shared_store::top_of_row(&m.id).map(str::to_string) { return self.top_row_menu(&key, m, cx); }
        if !m.batch && self.entries.iter().any(|e| e.id == m.id && e.meta.folder.is_some() && e.note.is_none()) { return self.folder_row_menu(m, cx); }
        let doc = self.note_or(&m.id);
        let child = !m.batch && self.takes_children(&m.id);
        let Some((pinned, kind, markdown, html, local, doc_title)) = self.entries.iter().find(|e| e.id == doc).map(|e| (e.meta.pinned, e.meta.kind, e.meta.markdown, e.meta.html(), e.meta.local(), display_title(&e.title))) else { return vec![] };
        let (in_folder, folder_pinned) = self.entries.iter().find(|e| e.id == m.id).map_or((false, false), |e| (e.meta.parent.is_some(), e.meta.folder_pinned));
        let folder_pin = m.id.clone();
        let convertible = !m.batch && kind.is_doc() && !html && doc == m.id;
        let is_mdz = self.mdz.get(&doc).is_some();
        let show_lock = !local && !is_mdz;
        let show_crypto = kind.is_doc() && !html && !is_mdz;
        let lock_by = show_lock.then(|| self.store.lock_of(&doc)).flatten();
        let item = |id: &'static str, ic: &'static str, label: &'static str| MenuItem::new(id).icon(ic).label(crate::settings::label(label));
        let divider = MenuSeparator::new;
        if m.batch {
            let n = self.batch.as_ref().map_or(0, |b| b.len());
            let menu = Popover::new("batch-menu")
                .menu()
                .w(px(ROW_MENU_W))
                .on_mouse_down_out(cx.listener(|w, _, _, cx| {
                    w.row_menu = None;
                    cx.notify();
                }))
                .keyboard(crate::docmenu::on_ws(cx, |w, cx| { w.row_menu = None; cx.notify(); }))
                .child(MenuLabel::new(crate::localized_format!("已选 {n} 项", "Selected: {n}")))
                .child(item("bm-copy", "copy", crate::settings::text("创建副本")).on_click(cx.listener(|w, _, window, cx| w.batch_copy(window, cx))))
                .child(item("bm-move", "folder-input", crate::settings::text("移动到")).on_click(cx.listener(|w, _, window, cx| w.batch_move(window, cx))))
                .child(item("bm-top", "move-top", crate::settings::tr("移到最前", "Move to Top")).on_click(cx.listener(|w, _, _, cx| w.batch_to_end(false, cx))))
                .child(item("bm-bottom", "move-bottom", crate::settings::tr("移到最后", "Move to Bottom")).on_click(cx.listener(|w, _, _, cx| w.batch_to_end(true, cx))))
                .child(item("bm-delete", "bin", crate::settings::text("删除")).on_click(cx.listener(|w, _, _, cx| w.ask_batch_delete(cx))));
            return vec![
                deferred(anchored().anchor(m.corner).position(m.pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu.fit(crate::design::room(m.pos, m.corner))))
                    .with_priority(2)
                    .into_any_element(),
            ];
        }
        let set_sub = |open: bool| {
            crate::design::sub_hover(cx.listener(move |w: &mut Workspace, hovered: &bool, _, cx| {
                if let Some(m) = w.row_menu.as_mut().filter(|m| *hovered && m.sub != open) {
                    m.sub = open;
                    cx.notify();
                }
            }))
        };
        let (dup, mv, path, pin, fav, dl, ren, del) = (doc.clone(), m.id.clone(), doc.clone(), doc.clone(), doc.clone(), doc.clone(), m.id.clone(), m.id.clone());
        let is_fav = self.is_doc_favorite(&doc);
        let tpl = doc.clone();
        let pdf = doc.clone();
        let (docx, epub, mdz) = (doc.clone(), doc.clone(), doc.clone());
        let new_window = doc.clone();
        let sub_doc = m.id.clone();
        let conv = doc.clone();
        let lock_id = doc.clone();
        let lock_ws = cx.entity().downgrade();
        let crypto_items: Vec<MenuItem> = if show_crypto {
            self.crypto_menu_items(crate::crypto_ui::CryptoTarget::Document { id: doc.clone(), title: doc_title }, cx)
                .into_iter()
                .map(|i| i.on_hover(set_sub(false)))
                .collect()
        } else {
            vec![]
        };
        let sub_bounds = self.row_sub_bounds.clone();
        let menu = Popover::new("row-menu")
            .menu()
            .w(px(ROW_MENU_W))
            .on_mouse_down_out(cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                if sub_bounds.get().is_none_or(|b| !b.contains(&ev.position)) {
                    w.row_menu = None;
                    cx.notify();
                }
            }))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| { w.row_menu = None; cx.notify(); }))
            .when(child, |d| d.child(
                item("rm-child", "plus", crate::settings::tr("新建子文档", "New child page"))
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, window, cx| { w.row_menu = None; w.new_child_checked(&sub_doc, window, cx); })),
            ))
            .child(item("rm-tab", "plus", crate::settings::tr("在新标签页中打开", "Open in New Tab")).on_hover(set_sub(false))
                .on_click(cx.listener({ let id = new_window.clone(); move |w, _, window, cx| { w.row_menu = None; w.open_in(&id, crate::tabs::OpenIn::Tab, window, cx); } })))
            .child(item("rm-side", "page-width", crate::settings::tr("在右侧打开", "Open to the Side")).on_hover(set_sub(false))
                .on_click(cx.listener({ let id = new_window.clone(); move |w, _, window, cx| { w.row_menu = None; w.open_in(&id, crate::tabs::OpenIn::Side, window, cx); } })))
            .child(
                item("rm-window", "copy", crate::settings::text("在新窗口中打开"))
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, window, cx| { w.open_in(&new_window, crate::tabs::OpenIn::Window, window, cx); })),
            )
            .child(
                item("rm-copy", "copy", crate::settings::text("创建副本"))
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, window, cx| w.duplicate_doc(&dup, window, cx))),
            )
            .when(self.can_save_as_template(&tpl), |d| d.child(
                item("rm-template", "template", crate::settings::tr("存为模板", "Save as Template"))
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, _, cx| w.save_as_template(&tpl, cx))),
            ))
            .child(
                item("rm-move", "folder-input", crate::settings::text("移动到"))
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, window, cx| w.open_move_checked(vec![mv.clone()], window, cx))),
            )
            .when(crate::local_folders::can_reveal(), |d| d.child(
                item("rm-reveal", "folder", crate::local_folders::show_in_files())
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.row_menu = None;
                        if let Some(path) = w.store.file_path(&path) { cx.reveal_path(&path); }
                        cx.notify();
                    })),
            ))
            .children(crate::copy_path::items(&m.id, true, cx).into_iter().map(|i| i.on_hover(set_sub(false))))
            .child(
                item("rm-pin", if pinned { "pin-off" } else { "pin" }, if pinned { crate::settings::text("从“置顶”移除") } else { crate::settings::text("添加到“置顶”") })
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, _, cx| w.toggle_pin(&pin, cx))),
            )
            .child(
                item("rm-fav", "star", if is_fav { crate::settings::tr("取消全局收藏", "Unpin from Favorites") } else { crate::settings::tr("置顶到全局收藏", "Pin to Favorites") })
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, _, cx| w.toggle_doc_favorite(&fav, cx))),
            )
            .when(!m.batch && in_folder, |d| d.child(
                item("rm-folder-pin", if folder_pinned { "pin-off" } else { "pin" }, if folder_pinned { crate::settings::tr("取消在文件夹内置顶", "Unpin in Folder") } else { crate::settings::tr("在文件夹内置顶", "Pin in Folder") })
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, _, cx| w.toggle_folder_pin(&folder_pin, cx))),
            ))
            .child(divider())
            .child(
                item("rm-download", "export", crate::settings::text("下载"))
                    .child(crate::design::record_row("rm-download"))
                    .submenu(true)
                    .open(m.sub)
                    .on_hover(set_sub(true))
                    .opens(crate::docmenu::on_ws(cx, |w, cx| { if let Some(m) = w.row_menu.as_mut() { m.sub = true; } cx.notify(); })),
            )
            .when(convertible, |d| d.child(
                item("rm-convert", if markdown { "doc" } else { "doc-md" }, if markdown { crate::settings::tr("转换为 Oh My Notes 文档", "Convert to Oh My Notes Document") } else { crate::settings::tr("转换为 Markdown", "Convert to Markdown") })
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, window, cx| w.ask_convert(&conv, !markdown, window, cx))),
            ))
            .child(
                item("rm-rename", "pen-line", crate::settings::text("重命名"))
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, window, cx| w.start_rename(&ren, window, cx))),
            )
            .when(show_lock || !crypto_items.is_empty(), |d| d.child(divider()))
            .when(show_lock, |d| d.child(
                crate::lock_ui::build_lock_menu_item("rm-lock", lock_by.as_ref(), move |on, _, cx| {
                    let _ = lock_ws.update(cx, |w, cx| { w.row_menu = None; w.toggle_lock(&lock_id, on, cx); });
                }).on_hover(set_sub(false)),
            ))
            .children(crypto_items)
            .child(divider())
            .child(
                item("rm-del", "bin", crate::settings::text("删除")).destructive(true)
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, _, cx| w.ask_delete(&del, cx))),
            );
        let (origin, corner) = (m.pos, m.corner);
        let room = crate::design::viewport_room();
        let scrolled = window.use_keyed_state("row-menu-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
        let mut out = vec![
            deferred(anchored().anchor(corner).position(origin).snap_to_window_with_margin(crate::design::menu::margin()).child(menu.fit(room).scroll(&scrolled)))
                .with_priority(2)
                .into_any_element(),
        ];
        if m.sub {
            let record = self.row_sub_bounds.clone();
            record.set(None);
            if let Some(row) = crate::design::painted_row("rm-download") {
                out.push(
                    deferred(
                        crate::design::beside_row(row, false).child(
                            Popover::new("rm-download-menu")
                                .menu()
                                .submenu()
                                .keyboard(crate::docmenu::on_ws(cx, |w, cx| { if let Some(m) = w.row_menu.as_mut() { m.sub = false; } cx.notify(); }))
                                .w(px(crate::design::menu_w::MD))
                                .child(canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
                                .when(crate::printing::SUPPORTED, |d| d.child(crate::docmenu::sub_item("rm-pdf", "PDF").on_click(cx.listener(move |w, _, window, cx| w.export_pdf(&pdf, window, cx)))))
                                .child(crate::docmenu::sub_item("rm-md", "Markdown").on_click(cx.listener(move |w, _, _, cx| w.open_export_md(&dl, cx))))
                                .when(kind.is_doc() && !html, |d| d
                                    .child(crate::docmenu::sub_item("rm-docx", "Word (.docx)").on_click(cx.listener(move |w, _, window, cx| w.export_docx(&docx, window, cx))))
                                    .child(crate::docmenu::sub_item("rm-epub", "EPUB (.epub)").on_click(cx.listener(move |w, _, window, cx| w.export_epub(&epub, window, cx))))
                                    .child(crate::docmenu::sub_item("rm-mdz", crate::settings::tr("MDZ 单文件 (.mdz)", "MDZ Bundle (.mdz)")).on_click(cx.listener(move |w, _, window, cx| w.export_mdz(&mdz, window, cx))))),
                        ),
                    )
                    .with_priority(2)
                    .into_any_element(),
                );
            }
        } else {
            self.row_sub_bounds.set(None);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{DENSITY_DEFAULT, resolve_space_visual, set_density_px, sidebar_density_px};
    use fdl_core::top_folders::SpaceMeta;

    #[test]
    fn sidebar_density_clamps_and_restores_default() {
        let before = sidebar_density_px();
        set_density_px(10.);
        assert_eq!(sidebar_density_px(), 26.);
        set_density_px(80.);
        assert_eq!(sidebar_density_px(), 44.);
        set_density_px(f32::NAN);
        assert_eq!(sidebar_density_px(), 44.);
        set_density_px(38.);
        assert_eq!(sidebar_density_px(), 38.);
        set_density_px(before);
        assert_eq!(DENSITY_DEFAULT, 32.);
    }

    #[test]
    fn space_visual_stays_untinted_by_default_and_preserves_custom_color_and_intensity() {
        let plain = SpaceMeta::default();
        for dark in [false, true] {
            let (_, tinted) = resolve_space_visual(&plain, None, dark, 0.25);
            assert!(!tinted);
        }

        let custom = SpaceMeta {
            space_color: Some("brand-3".into()),
            space_intensity: Some(0.4),
            ..Default::default()
        };
        let (look, tinted) = resolve_space_visual(&custom, None, false, 0.25);
        assert!(tinted);
        assert!((look.intensity - 0.4).abs() < 1e-6);

        let (live_look, live_tinted) = resolve_space_visual(&custom, Some(0.85), false, 0.25);
        assert!(live_tinted);
        assert!((live_look.intensity - 0.85).abs() < 1e-6);
        assert_eq!(live_look.surface_rgb, look.surface_rgb);
    }
}
