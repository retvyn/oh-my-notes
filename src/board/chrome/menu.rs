use super::*;
use crate::board::action::BoardAction;
use crate::settings::tr;
use crate::design::toolbar::TOOLBAR_H;
use crate::design::{self, Button, ButtonSize, MenuItem, MenuLabel, MenuSeparator, Popover, Segment, Segmented};
use crate::board::app_state::{BoxSelectionMode, InputDevice};
use std::cell::Cell;

thread_local! {
    static PREFS_ROW: Cell<Option<(Bounds<Pixels>, Bounds<Pixels>)>> = const { Cell::new(None) };
    static MENU: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    static SUB: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

fn recorder(f: fn(Bounds<Pixels>)) -> impl IntoElement { canvas(move |b, _, _| f(b), |_, _, _, _| {}).absolute().inset_0() }

pub(crate) fn dropdown(id: impl Into<ElementId>) -> Popover {
    eat(Popover::new(id).menu().w(px(crate::design::menu_w::SM)))
}

pub(crate) fn dropdown_item(id: impl Into<ElementId>, icon_name: Option<&str>, label: impl Into<SharedString>, shortcut: Option<String>, current: bool) -> MenuItem {
    MenuItem::new(id).when(current, |d| d.checked(true))
        .when_some(icon_name, |d, n| d.icon(n.to_string()))
        .label(label)
        .when_some(shortcut, |d, k| d.shortcut(k))
}

pub(crate) fn dropdown_separator() -> MenuSeparator { MenuSeparator::new() }

pub(crate) fn main_menu(me: &BoardView, window: &mut Window, cx: &mut Context<BoardView>) -> impl IntoElement {
    let open = matches!(pop(cx), Some(Pop::MainMenu | Pop::CanvasBackground | Pop::Preferences));
    let prefs_open = pop(cx) == Some(Pop::Preferences);
    let trigger = bar("board-main-menu-bar").when(me.app_state().zen_mode_enabled, |d| d.bg(transparent_black()).shadow(vec![])).children(crate::devtools::anchor_probe("board-main-menu")).child(Button::ghost("board-main-menu").sized(ButtonSize::Sm).icon("menu").has_popup().selected(open)
        .on_click(cx.listener(move |_, _, _, cx| set_pop(if open { None } else { Some(Pop::MainMenu) }, cx))));
    let mut col = div().absolute().top(px(style::TOP_PADDING)).left(px(style::PADDING)).child(trigger);
    if open {
        let run = |a: BoardAction| cx.listener(move |me: &mut BoardView, _: &ClickEvent, window, cx| { set_pop(None, cx); me.run(a.clone(), window, cx) });
        let hover = |p: Pop| design::sub_hover(cx.listener(move |_: &mut BoardView, on: &bool, _, cx| if *on && pop(cx) != Some(p) { set_pop(Some(p), cx) }));
        let dark = crate::theme::dark();
        let menu = dropdown("board-main-menu-list").w(px(crate::design::menu_w::MD)).keyboard(close_pop(cx))
            .on_mouse_down_out(cx.listener(|_, ev: &MouseDownEvent, _, cx| {
                let in_sub = pop(cx) == Some(Pop::Preferences) && SUB.with(|b| b.get()).is_some_and(|b| b.contains(&ev.position));
                if matches!(pop(cx), Some(Pop::MainMenu | Pop::Preferences)) && !in_sub { set_pop(None, cx) }
            }))
            .child(recorder(|b| MENU.with(|m| m.set(Some(b)))))
            .when(!me.app_state().view_mode_enabled, |d| d.child(dropdown_item("board-mm-open", Some("folder-open"), tr("打开…", "Open"), None, false).on_click(run(BoardAction::LoadScene)).on_hover(hover(Pop::MainMenu))))
            .child(dropdown_item("board-mm-save", Some("export"), tr("另存为…", "Save to..."), Some(shortcut("CtrlOrCmd+Shift+S")), false).on_click(run(BoardAction::SaveToDisk)).on_hover(hover(Pop::MainMenu)))
            .child(dropdown_item("board-mm-export", Some("excalidraw/image"), tr("导出图片…", "Export image..."), Some(shortcut("CtrlOrCmd+Shift+E")), false).on_click(run(BoardAction::ExportImage)).on_hover(hover(Pop::MainMenu)))
            .child(dropdown_item("board-mm-palette", None, tr("命令面板", "Command palette"), Some(shortcut("CtrlOrCmd+/")), false).inset().on_hover(hover(Pop::MainMenu))
                .on_click(cx.listener(|me, _, window, cx| { set_pop(None, cx); super::palette::toggle(me, window, cx) })))
            .child(dropdown_item("board-mm-search", Some("search"), tr("在画布上查找", "Find on canvas"), Some(shortcut("CtrlOrCmd+F")), false).on_hover(hover(Pop::MainMenu))
                .on_click(cx.listener(|me, _, _, cx| { set_pop(None, cx); crate::board::find::toggle(me, cx) })))
            .child(dropdown_item("board-mm-help", Some("circle-question"), tr("帮助", "Help"), Some("?".into()), false).on_click(run(BoardAction::ShowHelp)).on_hover(hover(Pop::MainMenu)))
            .child(dropdown_item("board-mm-clear", Some("bin"), tr("重置画布", "Reset the canvas"), None, false).on_hover(hover(Pop::MainMenu))
                .on_click(cx.listener(|_, _, _, cx| set_pop(Some(Pop::ClearCanvas), cx))))
            .child(dropdown_separator())
            .child(MenuItem::new("board-mm-prefs").icon("settings-gear").label(tr("偏好设置", "Preferences")).submenu(true).open(prefs_open)
                .child(recorder(|b| { let m = MENU.with(|m| m.get()).unwrap_or(b); PREFS_ROW.with(|r| r.set(Some((b, m)))) }))
                .opens({ let board = cx.entity().downgrade(); move |_, cx| { let _ = board.update(cx, |_, cx| set_pop(Some(Pop::Preferences), cx)); } })
                .on_hover(hover(Pop::Preferences)))
            .child(dropdown_item("board-mm-theme", Some(if dark { "excalidraw/sun" } else { "excalidraw/moon" }), if dark { tr("浅色模式", "Light mode") } else { tr("深色模式", "Dark mode") }, Some(shortcut("Shift+Alt+D")), false)
                .on_hover(hover(Pop::MainMenu)).on_click(cx.listener(|me, _, window, cx| me.run(BoardAction::ToggleAppearance, window, cx))))
            .child(dropdown_separator())
            .child(MenuLabel::new(tr("画布背景", "Canvas background")))
            .child(div().px(px(design::geo().menu_row_px + design::menu::PAD)).pb(px(design::menu::PAD)).child(super::color_picker::color_picker("board-canvas-bg", None, Pop::CanvasBackground, Some(me.app_state().view_background_color.clone()),
                super::colors::CANVAS_BACKGROUND_PICKS, BoardAction::ViewBackgroundColor, me.elements(), window, cx)));
        let sub = prefs_open.then(|| {
            let top = PREFS_ROW.with(|r| r.get()).map_or(0., |(row, menu)| f32::from(row.top() - menu.top()) - design::menu::PAD);
            design::beside_in(crate::design::menu_w::MD, top, design::menu::SIDE_OFFSET, preferences(me, cx))
        });
        if sub.is_none() { SUB.with(|b| b.set(None)); }
        let menu = div().relative().child(menu).children(sub);
        col = col.child(div().absolute().top(px(TOOLBAR_H + design::menu::SIDE_OFFSET)).left_0().child(deferred(anchored().snap_to_window_with_margin(crate::design::menu::margin()).child(menu)).with_priority(3)));
    }
    col
}

fn preferences(me: &BoardView, cx: &mut Context<BoardView>) -> impl IntoElement {
    let a = me.app_state();
    let run = |act: BoardAction| cx.listener(move |me: &mut BoardView, _: &ClickEvent, window, cx| me.run(act.clone(), window, cx));
    let back = { let board = cx.entity().downgrade(); move |_: &mut Window, cx: &mut App| { let _ = board.update(cx, |_, cx| set_pop(Some(Pop::MainMenu), cx)); } };
    let radio = |id: &'static str, label: &'static str, choices: [(&'static str, BoardAction, bool); 2]| {
        let mut seg = Segmented::new();
        for (i, (l, act, on)) in choices.into_iter().enumerate() { seg = seg.child(Segment::new((id, i), l).selected(on).on_click(run(act))); }
        div().id(id).relative().children(crate::devtools::anchor_probe(id)).h(px(design::menu::ROW_H)).px(px(design::geo().menu_row_px)).flex().items_center().justify_between().gap(px(design::geo().menu_gap))
            .child(div().text_color(design::color::foreground()).child(label)).child(seg)
    };
    let check = |id: &'static str, label: &'static str, k: Option<&str>, on: bool, act: BoardAction| {
        MenuItem::new(id).label(label).checked(on).when_some(k.map(shortcut), |d, k| d.shortcut(k)).on_click(run(act))
    };
    let device = a.input_device.resolve();
    Popover::new("board-mm-prefs-menu").menu().submenu().keyboard(back).w(px(crate::design::menu_w::LG))
        .child(recorder(|b| SUB.with(|s| s.set(Some(b)))))
        .child(radio("board-pref-box", tr("框选", "Select on"), [(tr("包围", "Wrap"), BoardAction::BoxSelection(BoxSelectionMode::Contain), a.box_selection_mode == BoxSelectionMode::Contain),
            (tr("相交", "Overlap"), BoardAction::BoxSelection(BoxSelectionMode::Overlap), a.box_selection_mode == BoxSelectionMode::Overlap)]))
        .child(radio("board-pref-input", tr("输入设备", "Input"), [(tr("触控板", "Trackpad"), BoardAction::InputDevice(InputDevice::Trackpad), device == InputDevice::Trackpad),
            (tr("鼠标", "Mouse"), BoardAction::InputDevice(InputDevice::Mouse), device == InputDevice::Mouse)]))
        .child(check("board-pref-lock", tr("工具锁", "Tool lock"), Some("Q"), a.active_tool.locked, BoardAction::ToggleToolLock))
        .child(check("board-pref-snap", tr("吸附至对象", "Snap to objects"), Some("Alt+S"), a.objects_snap_mode_enabled, BoardAction::ToggleSnap))
        .child(check("board-pref-grid", tr("切换网格显示", "Toggle grid"), Some("CtrlOrCmd+'"), a.grid_mode_enabled, BoardAction::ToggleGrid))
        .child(check("board-pref-zen", tr("禅模式", "Zen mode"), Some("Alt+Z"), a.zen_mode_enabled, BoardAction::ToggleZenMode))
        .child(check("board-pref-view", tr("查看模式", "View mode"), Some("Alt+R"), a.view_mode_enabled, BoardAction::ToggleViewMode))
        .child(check("board-pref-stats", tr("画布与形状属性", "Canvas & Shape properties"), Some("Alt+/"), a.stats.open, BoardAction::ToggleStats))
        .child(check("board-pref-binding", tr("箭头绑定", "Arrow binding"), None, a.binding_preference, BoardAction::ToggleArrowBinding))
        .child(check("board-pref-midpoint", tr("吸附到中点", "Snap to midpoints"), None, a.is_midpoint_snapping_enabled, BoardAction::ToggleMidpointSnapping))
        .child(check("board-pref-hints", tr("显示提示", "Toolbar hints"), None, a.show_hints, BoardAction::ToggleShowHints))
}
