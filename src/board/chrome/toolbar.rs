use super::*;
use super::menu::{dropdown, dropdown_item};
use super::tip::ExTip;
use crate::board::action::{BoardAction, Tool};
use crate::design::toolbar::{TOOLBAR_H, TOOLBAR_PAD};
use crate::design::{ButtonGroupSeparator, Toggle, ToggleGroup};
use crate::settings::tr;

const MAIN: [Tool; 11] = [Tool::Hand, Tool::Selection, Tool::Rectangle, Tool::Diamond, Tool::Ellipse, Tool::Arrow, Tool::Line, Tool::FreeDraw, Tool::Text, Tool::StickyNote, Tool::Eraser];
const EXTRA: [Tool; 7] = [Tool::Image, Tool::Frame, Tool::Embeddable, Tool::Autoshape, Tool::Laser, Tool::BucketFill, Tool::Lasso];

pub(crate) fn tool_icon_name(t: Tool) -> &'static str {
    match t {
        Tool::Selection => "pointer",
        Tool::Lasso => "lasso",
        Tool::Hand => "hand",
        Tool::Rectangle => "shape-square",
        Tool::Diamond => "diamond",
        Tool::Ellipse => "shape-circle",
        Tool::Arrow => "arrow-right",
        Tool::Line => "shape-line",
        Tool::FreeDraw => "pen-line",
        Tool::Text => "type",
        Tool::Image => "image",
        Tool::Eraser => "eraser",
        Tool::Frame => "frame",
        Tool::StickyNote => "sticky-note",
        Tool::Embeddable => "excalidraw/embed",
        Tool::Autoshape => "excalidraw/draw-shape",
        Tool::Laser => "excalidraw/laser",
        Tool::BucketFill => "excalidraw/bucket-fill",
    }
}

pub(crate) fn tool_label(t: Tool) -> &'static str {
    match t {
        Tool::Selection => tr("选择", "Selection"),
        Tool::Lasso => tr("套索选择", "Lasso selection"),
        Tool::Hand => tr("抓手（平移工具）", "Hand (panning tool)"),
        Tool::Rectangle => tr("矩形", "Rectangle"),
        Tool::Diamond => tr("菱形", "Diamond"),
        Tool::Ellipse => tr("椭圆", "Ellipse"),
        Tool::Arrow => tr("箭头", "Arrow"),
        Tool::Line => tr("线条", "Line"),
        Tool::FreeDraw => tr("自由书写", "Draw"),
        Tool::Text => tr("文字", "Text"),
        Tool::Image => tr("插入图像", "Insert image"),
        Tool::Eraser => tr("橡皮", "Eraser"),
        Tool::Frame => tr("画框工具", "Frame tool"),
        Tool::StickyNote => tr("便签", "Sticky note"),
        Tool::Embeddable => tr("嵌入网页", "Web Embed"),
        Tool::Autoshape => tr("画出形状", "Draw to shape"),
        Tool::Laser => tr("激光笔", "Laser pointer"),
        Tool::BucketFill => tr("油漆桶", "Bucket fill"),
    }
}

fn tool_letter(t: Tool) -> Option<String> {
    let (k, n) = t.shortcut()?;
    if k.chars().all(|c| c.is_ascii_alphabetic()) { Some(k.to_uppercase()) } else { n.map(|n| n.to_string()) }
}

pub(crate) fn tool_shortcut(t: Tool) -> Option<String> {
    let (k, n) = t.shortcut()?;
    let letter = k.chars().all(|c| c.is_ascii_alphabetic()).then(|| k.to_uppercase());
    Some(match (letter, n) { (Some(l), Some(n)) => format!("{l} {} {n}", tr("或", "or")), (Some(l), None) => l, (None, n) => n.map(|n| n.to_string()).unwrap_or_default() })
}

fn tool_button(me: &BoardView, t: Tool, cx: &mut Context<BoardView>) -> Toggle {
    let on = me.tool() == t;
    Toggle::new(SharedString::from(format!("board-tool-{t:?}"))).icon(tool_icon_name(t)).pressed(on).relative()
        .children(crate::devtools::anchor_probe(format!("board-tool-{t:?}")))
        .when_some(tool_letter(t).filter(|_| t != Tool::Hand && !me.app.zen_mode_enabled), |d, k| d.child(keybinding(k)))
        .ex_tip(tool_label(t), tool_shortcut(t).as_deref())
        .on_click(cx.listener(move |me, ev: &ClickEvent, window, cx| if matches!(ev, ClickEvent::Keyboard(_)) { me.pick_tool(t, window, cx) } else { me.set_tool(t, window, cx) }))
        .when(t == Tool::StickyNote, |d| d.on_mouse_down(MouseButton::Left, cx.listener(|me, ev: &MouseDownEvent, window, cx| crate::board::tools::shape::arm_tool_drag(me, ev.position, window, cx))))
}

fn extra_tools(me: &BoardView, cx: &mut Context<BoardView>) -> (Toggle, Option<AnyElement>) {
    let tool = me.tool();
    let selected = EXTRA.contains(&tool);
    let open = pop(cx) == Some(Pop::ExtraTools);
    let trigger = Toggle::new("board-extra-tools").icon(if selected { tool_icon_name(tool) } else { "ellipsis" }).pressed(selected || open)
        .relative().children(crate::devtools::anchor_probe("board-extra-tools"))
        .when(!open, |d| d.ex_tip(tr("更多工具", "More tools"), None))
        .on_click(cx.listener(|_, _, _, cx| { let open = pop(cx) == Some(Pop::ExtraTools); set_pop(if open { None } else { Some(Pop::ExtraTools) }, cx) }));
    if !open { return (trigger, None); }
    let mut menu = dropdown("board-extra-tools-menu").keyboard(close_pop(cx));
    for t in EXTRA {
        let k = match t { Tool::Image => Some("9".to_string()), Tool::Frame => Some("F".to_string()), Tool::Autoshape => Some(shortcut("Shift+X")), Tool::Laser => Some("K".to_string()), Tool::BucketFill => Some("B".to_string()), _ => None };
        menu = menu.child(dropdown_item(("board-extra-tool", t as usize), Some(tool_icon_name(t)), tool_label(t), k, tool == t)
            .on_click(cx.listener(move |me, _, window, cx| { set_pop(None, cx); me.set_tool(t, window, cx) })));
    }
    menu = menu.child(crate::design::MenuLabel::new(tr("生成", "Generate")))
        .child(dropdown_item("board-extra-mermaid", Some("excalidraw/mermaid"), tr("Mermaid 至 Excalidraw", "Mermaid to Excalidraw"), None, false)
            .on_click(cx.listener(|me, _, window, cx| { set_pop(None, cx); super::mermaid::open(me, window, cx) })));
    let menu = menu.on_mouse_down_out(cx.listener(|_, _, _, cx| if pop(cx) == Some(Pop::ExtraTools) { set_pop(None, cx) }));
    let at = div().absolute().top(px(TOOLBAR_H + crate::design::menu::SIDE_OFFSET)).right(px(TOOLBAR_PAD))
        .child(deferred(anchored().anchor(Anchor::TopRight).snap_to_window_with_margin(crate::design::menu::margin()).child(menu)).with_priority(3));
    (trigger, Some(at.into_any_element()))
}

pub(crate) fn render(me: &BoardView, cx: &mut Context<BoardView>) -> Option<Div> {
    if me.app.view_mode_enabled { return None; }
    let locked = me.tool_locked();
    let lock = Toggle::new("board-tool-lock").icon(if locked { "lock" } else { "lock-open" }).pressed(locked)
        .ex_tip(&format!("{} — Q", tr("绘制后保持所选的工具栏状态", "Keep selected tool active after drawing")), None)
        .on_click(cx.listener(|me, _, window, cx| me.run(BoardAction::ToggleToolLock, window, cx)));
    let note_card = Toggle::new("board-tool-note-card")
        .icon("file-text")
        .pressed(me.note_cards.picker.is_some())
        .relative()
        .when(!me.app.zen_mode_enabled, |d| d.child(keybinding("C")))
        .ex_tip(crate::board::note_card::pick("Add Note Card", "添加笔记卡片"), Some("C"))
        .on_click(cx.listener(|me, _, window, cx| me.run(BoardAction::AddNoteCard(None), window, cx)));
    let (more, menu) = extra_tools(me, cx);
    let board = cx.entity().downgrade();
    let tools = ToggleGroup::new("board-tools").children(MAIN.iter().map(|&t| tool_button(me, t, cx)))
        .on_move(move |i, window, cx| { let _ = board.update(cx, |me, cx| me.pick_tool(MAIN[i], window, cx)); });
    let tb = bar("board-toolbar").child(lock).child(ButtonGroupSeparator::new())
        .child(tools).child(ButtonGroupSeparator::new()).child(note_card).child(more).overlays(menu)
        .when(me.app.zen_mode_enabled, |d| d.bg(transparent_black()).shadow(vec![]));
    Some(div().absolute().top(px(style::TOP_PADDING)).left_0().right_0().flex().justify_center().child(tb))
}
