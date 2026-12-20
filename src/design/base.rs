use gpui::*;

pub(crate) fn under(mut d: Stateful<Div>, own: impl FnOnce(Stateful<Div>) -> Stateful<Div>) -> Stateful<Div> {
    let caller = std::mem::take(d.style());
    let mut d = own(d);
    d.style().refine(&caller);
    d
}

pub(crate) fn split_visual(caller: &mut StyleRefinement) -> StyleRefinement {
    let mut v = StyleRefinement::default();
    v.background = caller.background.take();
    v.border_color = caller.border_color.take();
    v.border_widths = std::mem::take(&mut caller.border_widths);
    v.border_style = caller.border_style.take();
    v.corner_radii = std::mem::take(&mut caller.corner_radii);
    v.box_shadow = caller.box_shadow.take();
    v.padding = std::mem::take(&mut caller.padding);
    v.gap = std::mem::take(&mut caller.gap);
    v.align_items = caller.align_items.take();
    v.justify_content = caller.justify_content.take();
    v.text = std::mem::take(&mut caller.text);
    v.flex_direction = caller.flex_direction.take();
    v.overflow = std::mem::take(&mut caller.overflow);
    v
}

pub(crate) fn shift_margin(margin: &mut EdgesRefinement<Length>, x: f32, y: f32) {
    let shift = |edge: &mut Option<Length>, d: f32| {
        if d == 0. { return; }
        match edge {
            Some(Length::Definite(DefiniteLength::Absolute(AbsoluteLength::Pixels(p)))) => *p = px(f32::from(*p) - d),
            None => *edge = Some(px(-d).into()),
            Some(_) => {}
        }
    };
    shift(&mut margin.left, x);
    shift(&mut margin.right, x);
    shift(&mut margin.top, y);
    shift(&mut margin.bottom, y);
}

pub(crate) fn label(s: SharedString) -> crate::ui::UiText { crate::ui::ui_text(s) }

macro_rules! element {
    ($t:ty) => {
        impl gpui::Styled for $t { fn style(&mut self) -> &mut gpui::StyleRefinement { gpui::Styled::style(&mut self.base) } }
        impl gpui::InteractiveElement for $t { fn interactivity(&mut self) -> &mut gpui::Interactivity { self.base.interactivity() } }
        impl gpui::StatefulInteractiveElement for $t {}
        impl crate::ui::TipExt for $t {
            fn tip_label(mut self, label: String, side: crate::ui::TipSide) -> Self { self.base = self.base.tip_label(label, side); self }
        }
    };
    ($t:ty, parent) => {
        element!($t);
        impl gpui::ParentElement for $t {
            fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) { self.base.extend(elements) }
        }
    };
}
pub(crate) use element;

const EDITOR_ICONS: &[&str] = &["calendar", "columns-2", "table", "layout-grid", "grip-vertical", "maximize", "undo", "redo", "download", "upload", "link", "paperclip",
    "user", "trash-2", "list-tree", "history", "type", "image", "move", "wrap-text", "replace", "caret-down", "caret-up", "triangle-down",
    "triangle-right", "square-plus", "unlink", "todo", "circle-help", "view-card", "timer", "one-to-one", "swatch-none", "fit-page", "circle-check", "octagon-x"];

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    let editor = EDITOR_ICONS.contains(&name) || crate::assets::get(&format!("icons/{name}.svg")).is_none();
    if editor { crate::editor_ui::icon(name, size, color) } else { crate::ui::icon(name, size, color) }
}

thread_local! {
    static RAISED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(crate) fn raised() -> bool { RAISED.with(|r| r.get()) > 0 }

pub(crate) struct Raised(pub AnyElement);
impl Element for Raised {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> { None }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (in_raised(|| self.0.request_layout(window, cx)), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) { self.0.prepaint(window, cx); }
    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) { self.0.paint(window, cx) }
}
pub(crate) fn in_raised<R>(f: impl FnOnce() -> R) -> R {
    RAISED.with(|r| r.set(r.get() + 1));
    let out = f();
    RAISED.with(|r| r.set(r.get() - 1));
    out
}
