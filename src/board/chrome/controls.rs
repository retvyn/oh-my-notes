use super::*;
use super::tip::ExTip;
use crate::board::action::BoardAction;
use crate::design::{Button, ButtonSize};
use crate::settings::tr;

pub(crate) fn footer(me: &BoardView, cx: &mut Context<BoardView>) -> impl IntoElement {
    let pct = format!("{}%", (me.viewport().zoom * 100.).round() as i64);
    let run = |a: BoardAction| cx.listener(move |me: &mut BoardView, _: &ClickEvent, window, cx| me.run(a.clone(), window, cx));
    let btn = |id: &'static str| Button::ghost(id).sized(ButtonSize::Sm);
    let (zen, view) = (me.app.zen_mode_enabled, me.app.view_mode_enabled);
    let zoom = bar("board-zoom")
        .when(!zen, |d| d.child(btn("board-zoom-out").icon("minus").ex_tip_up(tr("缩小", "Zoom out"), Some(&shortcut("CtrlOrCmd+-"))).on_click(run(BoardAction::ZoomOut))))
        .child(btn("board-zoom-reset").label(pct).w(px(56.)).ex_tip_up(tr("重置缩放", "Reset zoom"), None).on_click(run(BoardAction::ResetZoom)))
        .when(!zen, |d| d.child(btn("board-zoom-in").icon("plus").ex_tip_up(tr("放大", "Zoom in"), Some(&shortcut("CtrlOrCmd++"))).on_click(run(BoardAction::ZoomIn))));
    let (u, r) = (me.can_undo(), me.can_redo());
    let undo = bar("board-history")
        .child(btn("board-undo").icon("arrow-undo").disabled(!u).when(u, |d| d.ex_tip_up(tr("撤销", "Undo"), Some(&shortcut("CtrlOrCmd+Z"))).on_click(run(BoardAction::Undo))))
        .child(btn("board-redo").icon("arrow-redo").disabled(!r).when(r, |d| d.ex_tip_up(tr("重做", "Redo"), Some(&shortcut("CtrlOrCmd+Shift+Z"))).on_click(run(BoardAction::Redo))));
    let open = me.help_open();
    let help = bar("board-help-bar").child(btn("board-help").icon("circle-question").has_popup().selected(open)
        .when(!open, |d| d.ex_tip_up(tr("帮助", "Help"), Some("?")))
        .on_click(cx.listener(|me, _, _, cx| { let open = !me.help_open(); me.set_help_open(open, cx) })));
    let exit_zen = Button::outline("board-exit-zen").sized(ButtonSize::Sm).label(tr("退出禅模式", "Exit zen mode")).on_click(run(BoardAction::ToggleZenMode));
    div().absolute().left(px(style::PADDING)).right(px(style::PADDING)).bottom(px(style::PADDING)).flex().items_center().gap(px(8.))
        .child(zoom).when(!zen && !view, |d| d.child(undo)).child(div().flex_1()).map(|d| if zen { d.child(div().relative().children(crate::devtools::anchor_probe("board-exit-zen")).child(exit_zen)) } else { d.child(help) })
}

pub(crate) fn scroll_back(cx: &mut Context<BoardView>) -> impl IntoElement {
    let b = bar("board-scroll-back-bar").child(Button::ghost("board-scroll-back").sized(ButtonSize::Sm).label(tr("滚动回到内容", "Scroll back to content"))
        .on_click(cx.listener(|me, _, _, cx| me.scroll_back_to_content(cx))));
    div().absolute().left_0().right_0().bottom(px(style::PADDING)).flex().justify_center().child(b)
}
