use super::*;
use super::tip::ExTip;
use crate::board::action::{BoardAction, Tool};
use crate::board::actions::{ConversionCache, ConversionType, ConvertibleType, conversion_panel, get_conversion_type_from_elements};
use crate::design::{Toggle, ToggleGroup};
use crate::settings::tr;

const GAP_HORIZONTAL: f32 = 8.;
const GAP_VERTICAL: f32 = 10.;

pub(crate) struct Open { kind: ConversionType, pub(crate) cache: ConversionCache }

fn sync(me: &mut BoardView) {
    let Some(open) = &me.convert else { return };
    let kind = open.kind;
    let sel = me.selected_elements();
    if get_conversion_type_from_elements(&sel) != Some(kind) { me.convert = None; return; }
    let mut cache = std::mem::take(&mut me.convert.as_mut().unwrap().cache);
    cache.remember(&me.selected_elements(), &me.scene);
    me.convert.as_mut().unwrap().cache = cache;
}

pub(crate) fn tab(me: &mut BoardView, back: bool, window: &mut Window, cx: &mut Context<BoardView>) -> bool {
    let kind = get_conversion_type_from_elements(&me.selected_elements());
    let was_open = me.convert.is_some();
    if was_open {
        me.run(BoardAction::SwitchShape(None, back), window, cx);
    }
    if let Some(kind) = kind.filter(|_| me.convert.is_none()) {
        let mut cache = ConversionCache::default();
        cache.remember(&me.selected_elements(), &me.scene);
        me.convert = Some(Open { kind, cache });
        cx.notify();
    }
    was_open || kind.is_some()
}

pub(crate) fn close(me: &mut BoardView, cx: &mut Context<BoardView>) {
    if me.convert.take().is_some() { cx.notify(); }
}

pub(crate) fn has_keys(window: &Window) -> bool { window.context_stack().iter().any(|c| c.contains("BoardConvert")) }

fn label(t: ConvertibleType) -> &'static str {
    match t {
        ConvertibleType::Rectangle => tr("矩形", "Rectangle"),
        ConvertibleType::Diamond => tr("菱形", "Diamond"),
        ConvertibleType::Ellipse => tr("椭圆", "Ellipse"),
        ConvertibleType::Line => tr("线条", "Line"),
        ConvertibleType::SharpArrow => tr("直箭头", "Sharp arrow"),
        ConvertibleType::CurvedArrow => tr("曲线箭头", "Curved arrow"),
        ConvertibleType::ElbowArrow => tr("拐角箭头", "Elbow arrow"),
    }
}

fn button(t: ConvertibleType, on: bool, cx: &Context<BoardView>) -> Toggle {
    let b = Toggle::new(SharedString::from(format!("board-convert-{}", t.as_str()))).pressed(on).ex_tip(label(t), None);
    let b = match t {
        ConvertibleType::Rectangle => b.icon(super::toolbar::tool_icon_name(Tool::Rectangle)),
        ConvertibleType::Diamond => b.icon(super::toolbar::tool_icon_name(Tool::Diamond)),
        ConvertibleType::Ellipse => b.icon(super::toolbar::tool_icon_name(Tool::Ellipse)),
        ConvertibleType::Line => b.icon(super::toolbar::tool_icon_name(Tool::Line)),
        ConvertibleType::SharpArrow => b.child(picture("arrow-sharp", 16., design::color::foreground())),
        ConvertibleType::CurvedArrow => b.child(picture("arrow-round", 16., design::color::foreground())),
        ConvertibleType::ElbowArrow => b.child(picture("arrow-elbow", 16., design::color::foreground())),
    };
    b.on_click(cx.listener(move |me, _, window, cx| if !on { me.run(BoardAction::SwitchShape(Some(t), false), window, cx) }))
}

pub(crate) fn render(me: &mut BoardView, cx: &mut Context<BoardView>) -> Option<Div> {
    sync(me);
    me.convert.as_ref()?;
    let p = conversion_panel(&me.selected_elements(), &me.scene)?;
    let (at, o, zoom) = (me.view().to_screen(p.anchor), me.bounds.get().origin, me.app.zoom as f32);
    let types = p.types.clone();
    let board = cx.entity().downgrade();
    let group = ToggleGroup::new("board-convert-types").children(p.types.iter().map(|&t| button(t, p.current == Some(t), cx)))
        .on_move(move |i, window, cx| {
            let t = types[i];
            let _ = board.update(cx, |me, cx| me.run(BoardAction::SwitchShape(Some(t), false), window, cx));
        });
    let b = bar("board-convert").key_context("BoardConvert").child(group)
        .on_key_down(cx.listener(|me, ev: &KeyDownEvent, window, cx| if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() { cx.stop_propagation(); close(me, cx); me.focus(window, cx); }));
    Some(div().absolute().left(at.x - o.x - px(GAP_HORIZONTAL)).top(at.y - o.y + px((GAP_VERTICAL + 8.) * zoom)).child(b))
}
