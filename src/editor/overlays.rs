use std::ops::Range;
use super::core::{Pos, TITLE};
use super::menus::{self, SLASH_ITEMS, TURN_ITEMS};
use super::table::CellSelKind;
use super::view::{BlockAct, BlockSub, CtxKind, Editor, Mark, Menu};
use crate::model::*;
use crate::editor_theme::{self as theme, Theme};
use crate::editor_ui::{TipExt, icon};
use crate::design::{Button, ButtonSize, Field, FieldSize, MenuItem, MenuLabel, MenuSeparator, Popover, Textarea, color};
use crate::design::menu::{LABEL_H, PAD, ROW_H, SEP_H};
use crate::design::toolbar::{TOOLBAR_H, TOOLBAR_PAD, toolbar_layout};
use crate::design::{ButtonGroup, ButtonGroupSeparator, Toggle, Toolbar};
use gpui::{prelude::FluentBuilder, *};
use crate::design::Pointer;

const SLASH_W: f32 = crate::design::menu_w::MD;
const SLASH_MAX_H: f32 = 351.;
const TILE_W: f32 = 184.;
pub(super) const MENU_W: f32 = crate::design::menu_w::MD;
const TABLE_HANDLE_DX: f32 = 44.5;
const TABLE_HANDLE_DY: f32 = 16.5 + 13.;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Tool { Turn, Align, Bold, Strike, Italic, Underline, Link, Code, Equation, Color, Comment, Search, WebSearch, More, Rule }

#[derive(Clone, Copy, PartialEq, Debug)]
enum BarItem { Tool(Tool), FormatPainter, Annotate, AiRewrite }

const BAR_FOLDS: [BarItem; 13] = [
    BarItem::Tool(Tool::WebSearch),
    BarItem::Tool(Tool::Search),
    BarItem::Tool(Tool::Equation),
    BarItem::Tool(Tool::Code),
    BarItem::Tool(Tool::Link),
    BarItem::Tool(Tool::Underline),
    BarItem::Tool(Tool::Strike),
    BarItem::Tool(Tool::Align),
    BarItem::Tool(Tool::Comment),
    BarItem::FormatPainter,
    BarItem::AiRewrite,
    BarItem::Tool(Tool::Italic),
    BarItem::Tool(Tool::Bold),
];

fn toolbar_items(md: bool, room: f32) -> (Vec<(BarItem, f32)>, Vec<BarItem>) {
    use crate::design::toolbar::w;
    use BarItem::{AiRewrite, Annotate, FormatPainter, Tool as T};
    use Tool::*;
    let all = [(T(Turn), w::DROPDOWN), (T(Rule), w::SEPARATOR), (T(Align), w::DROPDOWN), (T(Rule), w::SEPARATOR), (T(Bold), w::TOGGLE), (T(Strike), w::TOGGLE), (T(Italic), w::TOGGLE),
        (T(Underline), w::TOGGLE), (T(Link), w::TOGGLE), (T(Code), w::TOGGLE), (T(Equation), w::TOGGLE), (T(Color), w::SPLIT), (FormatPainter, w::TOGGLE), (Annotate, w::SPLIT), (T(Rule), w::SEPARATOR),
        (AiRewrite, w::BUTTON), (T(Comment), w::TOGGLE), (T(Search), w::BUTTON), (T(WebSearch), w::BUTTON), (T(More), w::BUTTON)];
    let has_item = |b: BarItem, any_folded: bool| match b {
        FormatPainter | Annotate | AiRewrite => true,
        T(More) => any_folded,
        T(t) => !md || !matches!(t, Align | Color),
    };
    let mut folded: Vec<BarItem> = vec![];
    loop {
        let any_folded = !folded.is_empty();
        let mut v: Vec<(BarItem, f32)> = all
            .iter()
            .copied()
            .filter(|(b, _)| has_item(*b, any_folded) && !folded.contains(b))
            .collect();
        v.dedup_by(|b, a| a.0 == T(Rule) && b.0 == T(Rule));
        let next = BAR_FOLDS.into_iter().find(|b| has_item(*b, false) && !folded.contains(b));
        match next {
            Some(b) if toolbar_layout(&v.iter().map(|i| i.1).collect::<Vec<_>>()).1 > room => folded.push(b),
            _ => {
                let ordered = all.iter().filter_map(|(b, _)| folded.contains(b).then_some(*b)).collect();
                return (v, ordered);
            }
        }
    }
}
const CALLOUT_BAR_W: f32 = TOOLBAR_PAD + crate::design::toolbar::w::BUTTON + TOOLBAR_PAD;
const CALLOUT_BAR_H: f32 = TOOLBAR_H;
const CALLOUT_PANEL_W: f32 = 230.;
const ANNOTATE_PANEL_W: f32 = 300.;

fn picker_width(cols: usize) -> f32 {
    (12. + cols as f32 * 24. + (cols - 1) as f32 * 6. + 12.).min(312.)
}

fn picker_height(kind: menus::SlashKind) -> f32 {
    let rows = if kind == menus::SlashKind::Table { 9. * 24. + 8. * 6. } else { 80. };
    44. + rows + 12.
}

pub(super) fn at(rel: Point<Pixels>, corner: Anchor, el: impl IntoElement) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(
            deferred(
                anchored()
                    .position_mode(AnchoredPositionMode::Local)
                    .position(rel)
                    .anchor(corner)
                    .snap_to_window_with_margin(crate::design::menu::margin())
                    .child(el),
            )
            .with_priority(1),
        )
        .into_any_element()
}

enum Tile { Hang(Bounds<Pixels>), Beside(Point<Pixels>) }

pub(super) fn at_beside(menu: Bounds<Pixels>, gap: f32, el: impl IntoElement) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(deferred(crate::design::beside(menu, gap, false).position_mode(AnchoredPositionMode::Local).child(el)).with_priority(1))
        .into_any_element()
}

pub fn kind_icon(k: &BlockKind) -> &'static str {
    match k {
        BlockKind::Text => "type",
        BlockKind::Heading { level, .. } => match level {
            1 => "heading-1",
            2 => "heading-2",
            3 => "heading-3",
            4 => "heading-4",
            5 => "heading-5",
            6 => "heading-6",
            _ => "heading-6",
        },
        BlockKind::Bullet => "list",
        BlockKind::Ordered { .. } => "list-ordered",
        BlockKind::Todo { .. } => "todo",
        BlockKind::Code { .. } => "braces",
        BlockKind::Quote => "quote",
        BlockKind::Callout { .. } => "callout",
        BlockKind::Divider => "divider",
        BlockKind::Image { .. } => "image",
        BlockKind::Table(_) => "table",
        BlockKind::Grid | BlockKind::Column { .. } => "columns-2",
        BlockKind::Raw { .. } => "file-text",
        BlockKind::SubPageList => "list-tree",
        BlockKind::Countdown(_) => "timer",
        BlockKind::Board(_) => "board",
        BlockKind::DataTable(_) => "doc-table",
        BlockKind::File(_) => "paperclip",
    }
}

pub fn kind_color(k: &BlockKind) -> Hsla {
    theme::c(match k {
        BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } | BlockKind::Grid | BlockKind::Column { .. } => menus::INDIGO,
        BlockKind::Code { .. } => menus::GREEN,
        BlockKind::Divider | BlockKind::Callout { .. } => menus::ORANGE,
        BlockKind::Image { .. } => menus::YELLOW,
        BlockKind::Table(_) | BlockKind::DataTable(_) => menus::TEAL,
        BlockKind::Raw { .. } => menus::NEUTRAL,
        BlockKind::Countdown(_) => menus::ORANGE,
        BlockKind::Board(_) => menus::GREEN,
        BlockKind::File(_) => menus::WATHET,
        _ => menus::BLUE,
    })
}

fn menu_line_numbers(kind: &BlockKind, markdown: bool) -> Option<bool> {
    match kind {
        BlockKind::Code { lang, show_code, lines, .. }
            if !markdown && ((lang != crate::mermaid::LANG && fdl_core::lang::exact(lang) != Some("Markdown")) || *show_code) =>
        {
            Some(*lines)
        }
        _ => None,
    }
}

pub(super) fn row(id: impl Into<ElementId>, icon_name: &str, label: impl Into<SharedString>, sub: bool, open: bool) -> MenuItem {
    MenuItem::new(id).editor_icon(icon_name.to_string()).label(crate::settings::label(label.into())).submenu(sub).open(open)
}

pub(super) fn row_off(id: impl Into<ElementId>, icon_name: &str, label: impl Into<SharedString>) -> MenuItem {
    MenuItem::new(id).editor_icon(icon_name.to_string()).label(crate::settings::label(label.into())).disabled(true)
}

fn tool(id: impl Into<ElementId>, ic: &str, on: bool) -> Button {
    Button::ghost(id).sized(ButtonSize::Xs).selected(on).when(on, |d| d.bg(color::accent()))
        .child(icon(ic, 18., color::foreground()))
}

fn swatch(id: impl Into<ElementId>, sel: bool, hairline: bool, inner: Div) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(26.))
        .rounded(px(4.))
        .border_2()
        .border_color(if sel { Theme::primary_500() } else { transparent_black() })
        .cursor_control()
        .child(inner.size(px(22.)).rounded(px(2.)).when(hairline && !sel, |d| d.border_1().border_color(Theme::swatch_border())))
}

fn font_swatch(hex: u32) -> Div {
    div().flex().items_center().justify_center().text_size(px(14.)).text_color(theme::c(hex)).child("A")
}

fn none_swatch() -> Div {
    div().flex().items_center().justify_center().bg(crate::theme::raised(Theme::bg_body())).child(icon("swatch-none", 20., Theme::block_placeholder()))
}

fn custom_grid() -> Vec<Vec<u32>> {
    let rgb = |h: f32, s: f32, l: f32| {
        let c = Rgba::from(hsla(h / 360., s, l, 1.));
        let b = |x: f32| (x * 255.).round().clamp(0., 255.) as u32;
        b(c.r) << 16 | b(c.g) << 8 | b(c.b)
    };
    let mut rows: Vec<Vec<u32>> = [0.85, 0.7, 0.55, 0.42, 0.3]
        .iter()
        .map(|&l| (0..12).map(|i| rgb(i as f32 * 30., if l > 0.8 { 0.9 } else { 0.75 }, l)).collect())
        .collect();
    rows.push((0..12).map(|i| rgb(0., 0., i as f32 / 11.)).collect());
    rows
}

fn color_title(t: &'static str) -> Div {
    div().mt(px(7.)).mb(px(4.)).text_size(px(12.)).line_height(px(20.)).text_color(Theme::text()).child(crate::settings::text(t))
}

fn menu_json(kind: &BlockKind) -> bool {
    matches!(kind, BlockKind::Code { lang, .. } if lang.is_empty() || lang.eq_ignore_ascii_case("json") || lang == fdl_core::lang::PLAIN)
}

fn add_below_row(open: bool, cx: &Context<Editor>) -> MenuItem {
    row("bm-add", "square-plus", "在下方添加", true, open)
        .on_mouse_move(crate::design::sub_move(cx.listener(|e: &mut Editor, _: &MouseMoveEvent, _, cx| {
            if let Some(Menu::Block { sub, .. }) = &mut e.menu
                && !matches!(sub, Some(BlockSub::Add(_)))
            {
                *sub = Some(BlockSub::Add(usize::MAX));
                e.size_pick = (0, 0);
                e.slash_scroll.set_offset(Point::default());
                cx.notify();
            }
        })))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn grid_rows<T>(cells: Vec<(menus::SlashKind, T)>) -> Vec<Vec<T>> {
    let mut rows: Vec<Vec<T>> = vec![];
    for (_, c) in cells {
        match rows.last_mut() {
            Some(r) if r.len() < menus::GRID_COLS => r.push(c),
            _ => rows.push(vec![c]),
        }
    }
    rows
}

pub(super) fn separator_h() -> Div {
    div().flex_none().child(MenuSeparator::new())
}

fn group_title(t: &str) -> MenuLabel {
    MenuLabel::new(crate::settings::label(t))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Probe {
    Point(Pos),
    Block(BlockId),
    Bar(BlockId, bool, usize),
    Image(BlockId),
    File(BlockId),
    Button(Pos),
}

impl Editor {
    pub(super) fn probe(&self, p: Probe) -> Option<Bounds<Pixels>> {
        match p {
            Probe::Point(pos) => {
                let cache = self.cache.borrow();
                let l = cache.get(&pos.block)?;
                Some(Bounds::new(l.position_for(pos.offset), size(px(0.), l.line_height)))
            }
            Probe::Block(id) => self.block_bounds.borrow().get(&id).copied(),
            Probe::Bar(t, cols, i) => self.tables.geo.borrow().get(&(t, cols, i)).copied(),
            Probe::Image(id) => self.img.boxes.borrow().get(&id).copied(),
            Probe::File(id) => self.file.boxes.borrow().get(&id).copied(),
            Probe::Button(p) => self.button_rect(p),
        }
    }

    pub(super) fn probed(&self, p: Probe) -> Option<Bounds<Pixels>> {
        let v = self.probe(p);
        self.probes.borrow_mut().push((p, v));
        v
    }

    pub(super) fn rel(&self, p: Point<Pixels>) -> Point<Pixels> {
        let o = self.content_origin.get();
        point(p.x - o.x, p.y - o.y)
    }

    pub(super) fn point_of(&self, p: Pos) -> Option<(Point<Pixels>, Pixels)> {
        self.probed(Probe::Point(p)).map(|b| (b.origin, b.size.height))
    }

    pub(super) fn block_rect(&self, id: BlockId) -> Option<Bounds<Pixels>> {
        self.probed(Probe::Block(id))
    }

    pub(super) fn handle_rect(&self, id: BlockId, add: bool) -> Option<Bounds<Pixels>> {
        let b = self.block_rect(id)?;
        let (top, lh) = {
            let first = self.probed(Probe::Point(Pos::new(id, 0)));
            match (self.core.kind_of(id), first) {
                (Some(BlockKind::Code { .. }), _) => (b.top() + px(3.), px(26.)),
                (_, Some(l)) => (l.top(), l.size.height),
                _ => (b.top(), px(26.).min(b.size.height)),
            }
        };
        if matches!(self.core.kind_of(id), Some(BlockKind::Table(_))) {
            return Some(Bounds::new(point(b.left() - px(TABLE_HANDLE_DX), b.top() - px(TABLE_HANDLE_DY)), size(px(42.), px(26.))));
        }
        let w = px(self.handle_w(id, add));
        Some(Bounds::new(point(b.left() + px(self.handle_dx(id, add)), top + (lh - px(26.)) / 2.), size(w, px(26.))))
    }

    pub(super) fn narrow_handle(&self, id: BlockId) -> bool {
        let mut at = id;
        while let Some(p) = self.core.parent_of(at) {
            if matches!(p.kind, BlockKind::Column { .. }) {
                let col = p.id;
                return self.core.parent_of(col).is_some_and(|g| {
                    g.children.first().is_some_and(|f| f.id != col) && self.grids_across.borrow().contains(&g.id)
                });
            }
            at = p.id;
        }
        false
    }

    pub(super) fn handle_w(&self, id: BlockId, add: bool) -> f32 {
        if self.narrow_handle(id) { crate::design::toolbar::HANDLE_NARROW_W } else if add { 28. } else { 42. }
    }

    pub(super) fn handle_dx(&self, id: BlockId, add: bool) -> f32 {
        if self.narrow_handle(id) {
            return -(crate::design::toolbar::HANDLE_NARROW_W + 2.) - if self.core.can_fold(id) { 18. } else { 0. };
        }
        let mut dx = if add { -34. } else { -48. };
        if self.core.can_fold(id) {
            dx -= 14.;
        }
        if matches!(self.core.parent_of(id).map(|p| &p.kind), Some(BlockKind::Quote)) {
            dx -= 14.;
        }
        dx
    }

    pub(super) fn is_empty_line(&self, id: BlockId) -> bool {
        self.core.block(id).is_some_and(|b| matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty())
    }

    pub(super) fn render_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.probes.borrow_mut().clear();
        self.callout_zone.borrow_mut().clear();
        let mut out = vec![];
        if self.read_only {
            if let Some(Menu::Ctx { pos, kind: kind @ CtxKind::ReadOnly { .. }, sub }) = self.menu.clone() {
                out.extend(self.ctx_menu(pos, kind, sub, cx));
            }
            return out;
        }
        let menu_el = match self.menu.clone() {
            Some(Menu::Ctx { pos, kind, sub }) => self.ctx_menu(pos, kind, sub, cx),
            Some(Menu::OrderedNumber { block, pos, edit, depth }) => self.ordered_number_menu(block, pos, edit, depth, cx),
            Some(Menu::Block { block, sub }) => self.block_menu(block, sub, cx),
            Some(Menu::MarkBar { block, range }) => self.mark_bar(block, range, window, cx),
            Some(Menu::Link { block, range, only_link }) => self.link_panel(block, range, only_link, window, cx),
            Some(Menu::Equation { block, offset }) => self.equation_editor(block, offset, window, cx),
            Some(Menu::Lang { block, selected }) => self.lang_menu(block, selected, cx),
            Some(Menu::Emoji { target, selected }) => self.emoji_picker(target, selected, window, cx),
            Some(Menu::CoverEdit) => self.cover_menu(cx),
            Some(Menu::Prop { key }) => self.prop_menu(&key, cx),
            Some(Menu::PropDate { key, month }) => self.prop_date_menu(&key, month, cx),
            Some(Menu::Info) => self.info_menu(cx),
            Some(Menu::CoverPick { upload }) => self.cover_panel(upload, window, cx),
            Some(Menu::Button { block, offset }) => self.button_panel(block, offset, window, cx),
            Some(Menu::Reminder { block, offset }) => self.reminder_popover(block, offset, window, cx),
            _ => None,
        };
        out.extend(menu_el);
        out.extend(self.slash_menu(window, cx));
        out.extend(self.mention_panel(window, cx));
        out.extend(self.callout_bar(cx));
        if let Some(t) = self.toolbar(window, cx) {
            out.push(t);
        }
        if let Some(p) = self.format_painter_pill(cx) {
            out.push(p);
        }
        if let Some(anchor) = self.ai_rewrite.read(cx).anchor_bounds() {
            let rel = Bounds::new(self.rel(anchor.origin), anchor.size);
            if let Some(el) = self.ai_rewrite.read(cx).render_anchored(&self.ai_rewrite, rel) {
                out.push(el);
            }
        }
        out.extend(self.table_toolbar(window, cx));
        out.extend(self.image_toolbar(window, cx));
        out.extend(self.file_toolbar(window, cx));
        out.extend(self.link_card(window, cx));
        out.extend(self.comment_peek(cx));
        out.extend(self.word_probes());
        out.extend(self.button_layers(window, cx));
        out.extend(self.reminder_layers(window, cx));
        out.extend(self.countdown_overlays(window, cx));
        out
    }

    pub(super) fn handle_block(&self) -> Option<BlockId> {
        if self.read_only || self.dragging || self.slash.is_some() || self.block_drag.as_ref().is_some_and(|d| d.started) {
            return None;
        }
        match &self.menu {
            Some(Menu::Ctx { .. }) => None,
            Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) => Some(*block),
            _ => self.hover.filter(|_| !self.hover_clipped && !self.typing),
        }
    }

    pub(super) fn handle(&self, id: BlockId, first_line: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.core.kind_of(id)?.clone();
        let add = self.is_empty_line(id);
        let (w, left) = match (add, &kind) {
            (false, BlockKind::Table(_)) => (42., -TABLE_HANDLE_DX),
            _ => (self.handle_w(id, add), self.handle_dx(id, add)),
        };
        let top = if matches!(kind, BlockKind::Table(_)) { -TABLE_HANDLE_DY } else { (first_line - 26.) / 2. };
        let active = matches!(&self.menu, Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) if *block == id);
        let glyph = (!add).then(|| icon(kind_icon(&kind), 12., kind_color(&kind)));
        let el = crate::design::toolbar::block_handle(id.0, glyph, w, active)
            .relative()
            .children(crate::devtools::anchor_probe("block-handle"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if !add {
                        e.press_handle(id, ev.position);
                    }
                    e.toggle_block_menu(id, add, window, cx);
                }),
            );
        Some(at(point(px(left), px(top)), Anchor::TopLeft, el))
    }

    pub(super) fn toggle_block_menu(&mut self, id: BlockId, add: bool, window: &mut Window, cx: &mut Context<Self>) {
        let open = match &self.menu {
            Some(Menu::Block { block, .. }) | Some(Menu::Add { block, .. }) => *block == id,
            _ => false,
        };
        if open {
            self.menu = None;
            self.core.clear_block_sel();
            cx.notify();
        } else {
            self.open_block_menu(id, add, window, cx);
        }
    }

    pub(super) fn handle_face(&self, id: BlockId) -> Option<AnyElement> {
        let kind = self.core.kind_of(id)?;
        let glyph = icon(kind_icon(kind), 12., kind_color(kind));
        let face = crate::design::toolbar::block_handle(id.0, Some(glyph), 42., false);
        Some(div().relative().child(face).child(div().absolute().inset_0().cursor(CursorStyle::ClosedHand)).into_any_element())
    }

    fn slash_menu(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        self.slash_menu_into(window, cx, &mut out);
        out
    }

    fn slash_menu_into(&self, window: &Window, cx: &mut Context<Self>, out: &mut Vec<AnyElement>) -> Option<()> {
        let (anchor_top, anchor_bottom, selected, beside) = match (&self.slash, &self.menu) {
            (Some(s), _) => {
                let (p, lh) = self.point_of(Pos::new(s.block, s.trigger))?;
                (p, point(p.x, p.y + lh), s.selected, None)
            }
            (None, Some(Menu::Add { block, selected })) => {
                let r = self.handle_rect(*block, true)?;
                (point(r.right() + px(4.), r.top()), point(r.right() + px(4.), r.top()), *selected, None)
            }
            (None, Some(Menu::Block { block, sub: Some(BlockSub::Add(selected)) })) => {
                let o = self.block_menu_origin(*block)?;
                let p = point(o.x + px(MENU_W), o.y + px(self.block_menu_add_y(*block)));
                (p, p, *selected, Some(p))
            }
            _ => return None,
        };
        if crate::settings::insert_tiles() {
            let avail = f32::from(self.pane_size().width) - 2. * crate::design::menu::EDGE;
            let cols = ((avail / TILE_W).floor() as usize).min(menus::TILES.len());
            self.slash_cols.set(if cols >= 3 { cols } else { 0 });
            if self.slash_tiled() {
                let trigger = match (&self.slash, &self.menu) {
                    (None, Some(Menu::Add { block, .. })) => Tile::Hang(self.handle_rect(*block, true)?),
                    _ if beside.is_some() => Tile::Beside(anchor_top),
                    _ => Tile::Hang(Bounds::new(anchor_top, size(px(0.), anchor_bottom.y - anchor_top.y))),
                };
                return self.tile_menu(trigger, selected, window, cx, out);
            }
        } else {
            self.slash_cols.set(0);
        }
        let results = self.slash_results();
        let grid_basic = self.slash_grid();
        let vh = f32::from(window.viewport_size().height);
        let floor = vh - 8.;
        let ceiling = 8.;
        let below = floor - f32::from(anchor_bottom.y);
        let over = below < 240. && f32::from(anchor_top.y) - ceiling > below;
        let max_h = SLASH_MAX_H.min(if over { f32::from(anchor_top.y) - ceiling } else { below }).max(ROW_H * 2.);
        let lane = self.slash_bar.room(PAD);
        let mut list = self.slash_bar.make_room(div()
            .id("slash-list")
            .w(px(SLASH_W))
            .max_h(px(max_h))
            .overflow_y_scroll()
            .track_scroll(&self.slash_scroll)
            .py(px(PAD))
            .flex()
            .flex_col(), PAD);
        let hover_sel = |n: usize| {
            crate::design::sub_move(cx.listener(move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                let cur = match (&mut e.slash, &mut e.menu) {
                    (Some(s), _) => &mut s.selected,
                    (None, Some(Menu::Add { selected, .. })) => selected,
                    (None, Some(Menu::Block { sub: Some(BlockSub::Add(selected)), .. })) => selected,
                    _ => return,
                };
                if *cur != n {
                    *cur = n;
                    e.size_pick = (0, 0);
                    cx.notify();
                }
            }))
        };
        let add_panel = self.slash.is_none();
        let picking = add_panel || self.slash.as_ref().is_some_and(|s| s.pick);
        let has_picker = |k: menus::SlashKind| {
            k == menus::SlashKind::Button || picking && matches!(k, menus::SlashKind::Table | menus::SlashKind::Grid)
        };
        let mut picker_at: Option<(menus::SlashKind, f32)> = None;
        let run = |kind: menus::SlashKind| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                e.run_slash(kind, window, cx);
            })
        };
        let mut last_group = usize::MAX;
        let mut content_h: f32 = 2. * PAD;
        let mut grid: Option<Vec<(menus::SlashKind, AnyElement)>> = None;
        let grid_el = |cells: Vec<(menus::SlashKind, AnyElement)>| {
            let mut rows = div().flex_none().mb(px(8.)).px(px(PAD + 4.)).flex().flex_col().gap(px(12.));
            for r in grid_rows(cells) {
                let pad = 6 - r.len();
                rows = rows.child(div().flex().justify_between().children(r).children((0..pad).map(|_| div().size(px(24.)))));
            }
            rows
        };
        let grid_h = |kinds: &[menus::SlashKind]| {
            let n = grid_rows(kinds.iter().map(|k| (*k, ())).collect()).len() as f32;
            24. * n + 12. * (n - 1.).max(0.) + 8.
        };
        for (n, i) in results.iter().enumerate() {
            let it = &SLASH_ITEMS[*i];
            if it.group != last_group {
                last_group = it.group;
                if let Some(g) = grid.take() {
                    list = list.child(grid_el(g));
                }
                list = list.child(group_title(menus::GROUPS[it.group].title));
                content_h += LABEL_H;
                if grid_basic && it.group == 0 {
                    grid = Some(vec![]);
                    let kinds: Vec<menus::SlashKind> =
                        results.iter().map(|i| &SLASH_ITEMS[*i]).filter(|it| it.group == 0).map(|it| it.kind).collect();
                    content_h += grid_h(&kinds);
                }
            }
            let kind = it.kind;
            if let Some(g) = &mut grid {
                let (keys, md) = menus::basic_tip(kind);
                g.push((
                    kind,
                    tool(("slash", n), it.icon, n == selected)
                        .tip_md(it.label, keys, md)
                        .on_mouse_move(hover_sel(n))
                        .on_mouse_down(MouseButton::Left, run(kind))
                        .into_any_element(),
                ));
                continue;
            }
            let sub = has_picker(kind);
            if sub && n == selected {
                picker_at = Some((kind, content_h - PAD));
            }
            content_h += ROW_H;
            let (item_icon, item_label) = if kind == menus::SlashKind::Embed {
                let (l, ic, _) = super::embed::slash_embed_item();
                (ic, l.to_string())
            } else {
                (it.icon, crate::settings::label(it.label))
            };
            list = list.child(
                MenuItem::new(("slash", n))
                    .leading(icon(item_icon, 16., theme::c(it.color)))
                    .label(item_label)
                    .submenu(sub)
                    .selected(n == selected)
                    .open(sub && n == selected)
                    .on_mouse_move(hover_sel(n))
                    .when(!sub, |d| d.on_mouse_down(MouseButton::Left, run(kind)))
                    .when(sub, |d| d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())),
            );
        }
        if let Some(g) = grid.take() {
            list = list.child(grid_el(g));
        }
        if results.is_empty() {
            content_h += ROW_H;
            list = list.child(
                div().flex_none().h(px(ROW_H)).px(px(PAD + 8.)).flex().items_center().text_color(color::muted_foreground()).child(crate::settings::text("未能找到相关结果")),
            );
        }
        let view_h = content_h.min(max_h);
        let thumb = self.slash_bar.render(&self.slash_scroll);
        let menu = Popover::new("slash-menu")
            .when(beside.is_some(), |d| d.submenu())
            .relative()
            .w(px(SLASH_W + lane))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .child(list)
            .child(thumb);
        let picker = picker_at.map(|(kind, row_top)| {
            let (picker, ph) = if kind == menus::SlashKind::Button {
                (self.button_type_menu(cx).into_any_element(), super::button::TYPE_MENU_H)
            } else {
                (self.size_picker(kind, cx).into_any_element(), picker_height(kind))
            };
            let off = -f32::from(self.slash_scroll.offset().y);
            crate::design::beside_in(SLASH_W + lane, row_top - off + ROW_H / 2. - ph / 2., 4., div().relative().child(picker).child(crate::design::submenu_area()))
        });
        let el = div().relative().child(menu).children(picker);
        out.push(if let Some(p) = beside {
            let top = (f32::from(p.y) - PAD).min(floor - view_h).max(ceiling);
            at_beside(Bounds::new(self.rel(point(p.x - px(MENU_W), px(top))), size(px(MENU_W), px(0.))), 0., el)
        } else if over {
            at(self.rel(anchor_top), Anchor::BottomLeft, el)
        } else {
            at(self.rel(anchor_bottom), Anchor::TopLeft, el)
        });
        Some(())
    }

    fn tile_menu(&self, trigger: Tile, selected: usize, window: &Window, cx: &mut Context<Self>, out: &mut Vec<AnyElement>) -> Option<()> {
        let groups = self.tile_groups();
        let items: Vec<Vec<usize>> = groups.iter().map(|(_, g)| g.clone()).collect();
        let mut start = vec![0];
        for g in &items { start.push(start.last().unwrap() + g.len()) }
        let mut cols = div().flex().items_start();
        let mut tallest: f32 = 0.;
        let split = menus::tile_columns(&items, self.slash_cols.get());
        let w = split.len() as f32 * TILE_W + 2.;
        let right = f32::from(window.viewport_size().width) - crate::design::menu::EDGE;
        for r in split {
            let mut col = div().w(px(TILE_W)).py(px(PAD)).flex().flex_col();
            let mut h = 2. * PAD;
            for gi in r {
                col = col.child(group_title(groups[gi].0));
                h += LABEL_H + ROW_H * groups[gi].1.len() as f32;
                for (k, i) in groups[gi].1.iter().enumerate() {
                    let n = start[gi] + k;
                    let it = &SLASH_ITEMS[*i];
                    let kind = it.kind;
                    let (item_icon, item_label) = if kind == menus::SlashKind::Embed {
                        let (l, ic, _) = super::embed::slash_embed_item();
                        (ic, l.to_string())
                    } else {
                        (it.icon, crate::settings::label(it.label))
                    };
                    col = col.child(
                        MenuItem::new(("tile", n))
                            .leading(icon(item_icon, 16., theme::c(it.color)))
                            .label(item_label)
                            .when_some(menus::tile_hint(kind), |m, h| m.shortcut(h))
                            .selected(n == selected)
                            .on_mouse_move(crate::design::sub_move(cx.listener(move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                                if let Some(s) = e.list_selected_mut() && *s != n {
                                    *s = n;
                                    cx.notify();
                                }
                            })))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                e.run_slash(kind, window, cx);
                            })),
                    );
                }
            }
            tallest = tallest.max(h);
            cols = cols.child(col);
        }
        let menu = Popover::new("slash-menu").on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        out.push(match trigger {
            Tile::Hang(b) => {
                let b = Bounds::new(point(b.left().min(px(right - w)), b.top()), b.size);
                let (p, corner) = crate::design::hang(b, crate::design::Align::Start, Some(tallest));
                at(self.rel(p), corner, menu.child(cols))
            }
            Tile::Beside(p) => {
                let top = point(p.x - px(MENU_W), p.y - px(PAD));
                at_beside(Bounds::new(self.rel(top), size(px(MENU_W), px(0.))), 0., menu.submenu().child(cols))
            }
        });
        Some(())
    }

    fn size_picker(&self, kind: menus::SlashKind, cx: &mut Context<Self>) -> Popover {
        let table = kind == menus::SlashKind::Table;
        let (title, rows, cols, def) = if table { (crate::settings::text("插入支持富文本的表格"), 9, 9, (0, 0)) } else { (crate::settings::text("选择栏数"), 1, 5, (1, 1)) };
        let (r, c) = self.size_pick;
        let disabled = r <= def.0 && c <= def.1;
        let cell_h = if rows == 1 { 80. } else { 24. };
        let mut grid = div()
            .id("size-grid")
            .mx(px(12.))
            .mb(px(12.))
            .cursor_control()
            .on_hover(cx.listener(|e, hovered: &bool, _, cx| {
                if !*hovered && e.size_pick != (0, 0) {
                    e.size_pick = (0, 0);
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |e, _, window, cx| {
                let (r, c) = e.size_pick;
                if r > def.0 || c > def.1 {
                    e.run_slash_sized(kind, Some((r, c)), window, cx);
                }
            }));
        for i in 0..rows {
            let mut line = div().flex().h(px(cell_h)).when(i > 0, |d| d.mt(px(6.)));
            for j in 0..cols {
                let (ri, cj) = (i + 1, j + 1);
                let (bg, border) = if ri <= def.0 && cj <= def.1 {
                    (Theme::size_cell_disabled(), Theme::size_cell_disabled())
                } else if !disabled && ri <= r && cj <= c {
                    (Theme::size_cell_active(), Theme::size_cell_active())
                } else {
                    (Theme::size_cell(), Theme::size_cell_border())
                };
                line = line.child(
                    div()
                        .id(("size-cell", i * cols + j))
                        .flex_1()
                        .h(px(cell_h))
                        .when(j + 1 < cols, |d| d.mr(px(6.)))
                        .bg(bg)
                        .border_2()
                        .border_color(border)
                        .when(ri <= def.0 && cj <= def.1, |d| d.cursor(CursorStyle::OperationNotAllowed))
                        .on_mouse_move(cx.listener(move |e, _: &MouseMoveEvent, _, cx| {
                            if e.size_pick != (ri, cj) {
                                e.size_pick = (ri, cj);
                                cx.notify();
                            }
                        })),
                );
            }
            grid = grid.child(line);
        }
        let count = if table { format!("{c} x {r}") } else { c.to_string() };
        Popover::new("size-picker")
            .w(px(picker_width(cols)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .my(px(12.))
                    .px(px(12.))
                    .h(px(20.))
                    .flex()
                    .justify_between()
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(color::muted_foreground())
                    .child(title)
                    .child(div().flex_none().w(px(36.)).ml(px(8.)).text_color(color::foreground()).when(disabled, |d| d.opacity(0.)).child(count)),
            )
            .child(grid)
    }

    fn block_menu_origin(&self, block: BlockId) -> Option<Point<Pixels>> {
        let r = self.handle_rect(block, false)?;
        Some(point(r.left(), r.bottom() + px(4.)))
    }

    fn block_menu(&self, block: BlockId, sub: Option<BlockSub>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let origin = self.block_menu_origin(block)?;
        let b = self.core.block(block)?;
        let kind = b.kind.clone();
        if let BlockKind::Table(t) = &kind {
            return self.table_block_menu(block, (t.header_rows > 0, t.header_col), sub, origin, cx);
        }
        let shape = menus::MenuShape::of(&kind);
        let offer_justify = menus::justify_offered(&self.core, block);
        let act = |a: BlockAct| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                e.block_menu_action(block, a.clone(), window, cx);
            })
        };
        let set_sub = |s: Option<BlockSub>| {
            crate::design::sub_move(cx.listener(move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                if let Some(Menu::Block { sub, .. }) = &mut e.menu
                    && *sub != s
                {
                    *sub = s;
                    cx.notify();
                }
            }))
        };
        let mut m = Popover::new("block-menu").menu().w(px(MENU_W));
        let mut turn = shape.turn_items();
        if self.markdown { turn.retain(|t| !matches!((t.kind)(), BlockKind::Callout { .. })); }
        if !turn.is_empty() {
            let current = |k: &BlockKind| match &kind {
                BlockKind::Callout { .. } if !matches!(k, BlockKind::Callout { .. }) => {
                    !b.children.is_empty() && b.children.iter().all(|c| menus::same_kind(&c.kind, k))
                }
                _ => menus::same_kind(&kind, k),
            };
            let mut grid = div().flex().flex_wrap().gap_x(px(12.5)).gap_y(px(12.)).px(px(12.)).py(px(4.));
            for (i, it) in turn.iter().enumerate() {
                let k = (it.kind)();
                let active = current(&k);
                let (tip, keys, md) = (it.tip, it.keys.map(|k| crate::shortcuts::hint(it.action, k)), it.md);
                grid = grid.child(
                    tool(("turn", i), it.icon, active)
                        .tip_md(tip, keys, md)
                        .on_mouse_down(MouseButton::Left, act(BlockAct::Turn(k))),
                );
            }
            m = m.child(grid).child(separator_h().on_mouse_move(set_sub(None)));
        }
        let indent_y = PAD + if turn.is_empty() { 0. } else { 4. + 24. * 2. + 12. + 4. + SEP_H };
        let (indent_icon, indent_label) = if shape == menus::MenuShape::Text && !self.markdown { ("indent-align", crate::settings::text("缩进和对齐")) } else { ("indent-increase", crate::settings::text("缩进")) };
        m = m.child(
            row("bm-indent", indent_icon, indent_label, true, sub == Some(BlockSub::Indent))
                .on_mouse_move(set_sub(Some(BlockSub::Indent))),
        );
        if let Some(on) = menu_line_numbers(&kind, self.markdown) {
            m = m.child(row("bm-lines", "list-ordered", crate::settings::text("显示行号"), false, false).switch(on).on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(BlockAct::LineNumbers)));
        }
        let colorable = shape == menus::MenuShape::Text && !self.markdown;
        if colorable {
            m = m.child(row("bm-color", "palette", crate::settings::text("颜色"), true, sub == Some(BlockSub::Color)).on_mouse_move(set_sub(Some(BlockSub::Color))));
        }
        let adding = matches!(sub, Some(BlockSub::Add(_)));
        m = m
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(row("bm-cut", "scissors", crate::settings::text("剪切"), false, false).on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(BlockAct::Cut)))
            .child(row("bm-copy", "copy", crate::settings::text("复制"), false, false).on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(BlockAct::Copy)))
            .child(row("bm-comment", "comment", crate::settings::text("评论"), false, false).on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(BlockAct::Comment)))
            .when(menu_json(&kind), |m| {
                use fdl_core::editor::json::JsonFormat;
                m.child(row("bm-json", "indent-increase", crate::settings::tr("格式化 JSON", "Format JSON"), false, false)
                        .shortcut(crate::shortcuts::hint("editor::FormatJson", "⌥ + Shift + M"))
                        .on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(BlockAct::Json(JsonFormat::Pretty))))
                    .child(row("bm-json-min", "indent-decrease", crate::settings::tr("压缩 JSON", "Compact JSON"), false, false)
                        .shortcut(crate::shortcuts::hint("editor::CompactJson", "⌥ + Shift + N"))
                        .on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(BlockAct::Json(JsonFormat::Compact))))
            })
            .child(row("bm-del", "trash-2", crate::settings::text("删除"), false, false).on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(BlockAct::Delete)))
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(add_below_row(adding, cx));
        let color_y = indent_y + ROW_H;
        let sub_el: Option<AnyElement> = match sub {
            Some(BlockSub::Indent) => {
                let align = b.align;
                let can_in = self.core.can_indent(block);
                let can_out = self.core.can_outdent(block);
                let align_row = |id: &'static str, ic: &'static str, label: &'static str, keys: Option<&'static str>, a: Align| {
                    let r = row(id, ic, label, false, false)
                        .checked(align == a)
                        .on_mouse_down(MouseButton::Left, act(BlockAct::Align(a)));
                    match keys {
                        Some(k) => r.shortcut(k),
                        None => r,
                    }
                };
                let indent_row = |id: &'static str, ic: &'static str, label: &'static str, keys: Option<&'static str>, enabled: bool, a: BlockAct| {
                    if enabled {
                        let r = row(id, ic, label, false, false).on_mouse_down(MouseButton::Left, act(a));
                        match keys {
                            Some(k) => r.shortcut(k),
                            None => r,
                        }
                    } else {
                        row_off(id, ic, label).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    }
                };
                Some(crate::design::beside_in(
                    MENU_W,
                    indent_y - PAD,
                    4.,
                    Popover::new("bm-indent-sub")
                        .menu()
                        .submenu()
                        .w(px(MENU_W))
                        .when(shape == menus::MenuShape::Text && !self.markdown, |d| {
                            d.child(align_row("al-l", "align-left", crate::settings::text("左对齐"), Some(crate::shortcuts::hint("editor::AlignLeft", "⌘ + Shift + L")), Align::Left))
                                .child(align_row("al-c", "align-center", crate::settings::text("居中对齐"), Some(crate::shortcuts::hint("editor::AlignCenter", "⌘ + Shift + E")), Align::Center))
                                .child(align_row("al-r", "align-right", crate::settings::text("右对齐"), Some(crate::shortcuts::hint("editor::AlignRight", "⌘ + Shift + R")), Align::Right))
                                .when(offer_justify, |d| {
                                    d.child(align_row("al-j", "align-justify", crate::settings::text("两端对齐"), None, Align::Justify))
                                })
                                .child(separator_h())
                        })
                        .child(indent_row("in-inc", "indent-increase", crate::settings::text("增加缩进"), None, can_in, BlockAct::Indent))
                        .child(indent_row("in-dec", "indent-decrease", crate::settings::text("减少缩进"), Some("Shift + Tab"), can_out, BlockAct::Outdent)),
                ))
            }
            Some(BlockSub::Color) if colorable => {
                let p = if matches!(kind, BlockKind::Callout { .. }) {
                    self.callout_panel(block, cx).into_any_element()
                } else {
                    self.color_panel(Some(block), cx).into_any_element()
                };
                Some(crate::design::beside_in(MENU_W, color_y - PAD, 4., div().relative().child(p).child(crate::design::submenu_area())))
            }
            _ => None,
        };
        let el = div()
            .relative()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(m)
            .children(sub_el);
        Some(at(self.rel(origin), Anchor::TopLeft, el))
    }

    fn block_menu_add_y(&self, block: BlockId) -> f32 {
        let Some(b) = self.core.block(block) else { return 0. };
        let rows = 4. + if menu_json(&b.kind) { 2. } else { 0. };
        let tail = SEP_H + ROW_H * rows + SEP_H;
        if matches!(b.kind, BlockKind::Table(_)) {
            return PAD + ROW_H + tail + ROW_H * 3. + SEP_H;
        }
        let shape = menus::MenuShape::of(&b.kind);
        let grid = if shape.turn_items().is_empty() { 0. } else { 4. + 24. * 2. + 12. + 4. + SEP_H };
        let color = if shape == menus::MenuShape::Text { ROW_H } else { 0. };
        let lines = if menu_line_numbers(&b.kind, self.markdown).is_some() { ROW_H } else { 0. };
        PAD + grid + ROW_H + color + lines + tail
    }

    fn color_panel(&self, block: Option<BlockId>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (cur_t, mut cur_b) = self.current_colors();
        if let Some(id) = block {
            cur_b = self.core.block(id).and_then(|b| b.bg.clone());
        }
        let mut fonts = div().flex().justify_between();
        for (i, (name, hex)) in theme::FONT_COLORS.iter().enumerate() {
            let sel = cur_t.as_ref().map(|c| c.0.as_str()) == *name;
            let value = name.map(|n| ColorName(n.to_string()));
            let toggled = if sel && value.is_some() { None } else { value };
            fonts = fonts.child(swatch(("fc", i), sel, true, font_swatch(*hex)).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    e.apply_color(Some(toggled.clone()), None, window, cx);
                }),
            ));
        }
        let mut bgs = div().flex().flex_wrap().justify_between().gap_y(px(4.));
        let (names, fill): (&[Option<&str>], fn(&str) -> Option<Hsla>) =
            if block.is_some() { (&theme::CELL_BG_COLORS, theme::bg_swatch) } else { (&theme::BG_COLORS, theme::bg_color) };
        for (i, name) in names.iter().enumerate() {
            let sel = cur_b.as_ref().map(|c| theme::bg_canon(&c.0)) == *name;
            let value = name.map(|n| ColorName(n.to_string()));
            let toggled = if sel && value.is_some() { None } else { value };
            let inner = match name.and_then(fill) {
                Some(fill) => div().bg(fill),
                None => none_swatch(),
            };
            bgs = bgs.child(swatch(("bc", i), sel, name.is_none(), inner).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    match block {
                        Some(id) => e.set_block_bg(id, toggled.clone(), window, cx),
                        None => e.apply_color(None, Some(toggled.clone()), window, cx),
                    }
                }),
            ));
        }
        let title = color_title;
        let cur_custom_t = cur_t.clone();
        let mine = block.is_none() && { let p = crate::settings::prefs(); p.last_colors.is_some() || !p.color_presets.is_empty() };
        let mine_cur = (cur_t.clone(), cur_b.clone());
        Popover::new("color-panel")
            .w(px(CALLOUT_PANEL_W))
            .pt(px(4.))
            .px(px(10.))
            .pb(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(title(crate::settings::text("字体颜色")))
            .child(fonts)
            .child(self.custom_colors(false, block, cur_custom_t, cx))
            .child(title(crate::settings::text("背景颜色")))
            .child(bgs)
            .child(self.custom_colors(true, block, cur_b, cx))
            .when(mine, |p| p.child(title(crate::settings::text("我的配色"))).child(self.my_colors(mine_cur, cx)))
            .child(
                Button::outline("color-reset")
                    .sized(ButtonSize::Xs)
                    .mt(px(12.))
                    .w_full()
                    .label(crate::settings::text("恢复默认"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            match block {
                                Some(id) => {
                                    e.apply_color(Some(None), None, window, cx);
                                    e.set_block_bg(id, None, window, cx);
                                }
                                None => e.apply_color(Some(None), Some(None), window, cx),
                            }
                        }),
                    ),
            )
    }

    fn my_colors(&self, cur: (Option<ColorName>, Option<ColorName>), cx: &mut Context<Self>) -> Div {
        use crate::ui::TipExt;
        let kept = crate::settings::prefs().color_presets;
        let slots = crate::settings::COLOR_PRESETS;
        let name = |c: &Option<ColorName>| c.as_ref().map(|c| c.0.clone());
        let mut row = div().flex().justify_between();
        for (i, p) in kept.iter().enumerate().take(slots) {
            let (t, b) = (p.text.clone().map(ColorName), p.bg.clone().map(ColorName));
            let sel = name(&cur.0) == p.text && name(&cur.1) == p.bg;
            let keys = crate::shortcuts::pretty(&crate::shortcuts::key_of(cx, &format!("editor::ApplyColorPreset{}", i + 1)));
            let group: SharedString = format!("my-color-{i}").into();
            row = row.child(
                swatch(("mc", i), sel, b.is_none(), color_glyph(t.as_ref(), b.as_ref(), 22., 14.))
                    .relative()
                    .group(group.clone())
                    .children(crate::devtools::anchor_probe(format!("color-preset-{i}")))
                    .tip_above(crate::settings::text("我的配色"), Some(&keys))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.apply_color(Some(t.clone()), Some(b.clone()), window, cx);
                    }))
                    .child(
                        div().id(("mc-x", i)).absolute().top(px(-5.)).right(px(-5.)).size(px(14.)).rounded_full()
                            .flex().items_center().justify_center()
                            .bg(Theme::text_caption()).invisible().group_hover(group, |s| s.visible())
                            .cursor_control()
                            .child(icon("x", 10., Theme::bg_body()))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                crate::settings::remove_color_preset(i);
                                cx.notify();
                            })),
                    ),
            );
        }
        let shown = kept.len().min(slots);
        if shown < slots {
            let pick = if cur.0.is_some() || cur.1.is_some() { cur.clone() } else { super::view::last_color() };
            let preset = crate::settings::ColorPreset { text: name(&pick.0), bg: name(&pick.1) };
            let can = !kept.contains(&preset) && (preset.text.is_some() || preset.bg.is_some());
            row = row.child(
                swatch(("mc", slots), false, true, div().flex().items_center().justify_center().child(icon("plus", 14., if can { Theme::text_caption() } else { Theme::block_placeholder() })))
                    .relative()
                    .when(!can, |d| d.cursor_default())
                    .tip_above(crate::settings::text("保存当前配色"), None)
                    .children(crate::devtools::anchor_probe("color-preset-add"))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        if crate::settings::add_color_preset(preset.clone()) { cx.notify(); }
                    })),
            );
        }
        for _ in shown + 1..slots { row = row.child(div().size(px(26.))); }
        row
    }

    fn custom_colors(&self, bg: bool, block: Option<BlockId>, cur: Option<ColorName>, cx: &mut Context<Self>) -> Div {
        let recent = crate::settings::prefs().custom_colors;
        let open = self.custom_pick == Some((bg, block));
        let key = if bg { "cb" } else { "ct" };
        let mut row = div().mt(px(4.)).flex().justify_between();
        let slots = crate::settings::CUSTOM_COLORS;
        for (i, hex) in recent.iter().take(slots - 1).enumerate() {
            let Some(v) = fdl_core::palette::custom(hex) else { continue };
            let v = (v.r as u32) << 16 | (v.g as u32) << 8 | v.b as u32;
            let sel = cur.as_ref().is_some_and(|c| &c.0 == hex);
            let inner = if bg { div().bg(theme::c(v)) } else { font_swatch(v) };
            let hex = hex.clone();
            row = row.child(swatch((key, i), sel, !bg, inner).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    e.pick_custom_color(bg, block, &hex, window, cx);
                }),
            ));
        }
        let shown = recent.iter().take(slots - 1).filter(|h| fdl_core::palette::custom(h).is_some()).count();
        row = row.child(
            swatch((key, slots), open, true, div().flex().items_center().justify_center().child(icon("plus", 14., Theme::text_caption())))
                .relative()
                .children(crate::devtools::anchor_probe(if bg { "color-custom-bg" } else { "color-custom-text" }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.custom_pick = if open { None } else { Some((bg, block)) };
                        if !open {
                            e.color_field.update(cx, |f, cx| f.set_text("", cx));
                            let h = e.color_field.focus_handle(cx);
                            window.focus(&h, cx);
                        } else {
                            window.focus(&e.focus, cx);
                        }
                        cx.notify();
                    }),
                ),
        );
        for _ in shown + 1..slots {
            row = row.child(div().size(px(26.)));
        }
        let mut el = div().child(row);
        if open {
            let mut grid = div().mt(px(6.)).flex().flex_col().gap(px(3.));
            for (r, line) in custom_grid().iter().enumerate() {
                let mut cells = div().flex().justify_between();
                for (i, &v) in line.iter().enumerate() {
                    let hex = fdl_core::palette::custom_name((v >> 16) as u8, (v >> 8) as u8, v as u8);
                    let sel = cur.as_ref().is_some_and(|c| c.0 == hex);
                    cells = cells.child(
                        div().id((key, 100 + r * 16 + i)).size(px(15.)).rounded(px(3.)).bg(theme::c(v)).cursor_control()
                            .when(sel, |d| d.border_2().border_color(Theme::primary_500()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.pick_custom_color(bg, block, &hex, window, cx);
                                }),
                            ),
                    );
                }
                grid = grid.child(cells);
            }
            let text = self.color_field.read(cx).text.clone();
            let valid = text.trim().is_empty() || fdl_core::palette::custom_from_input(&text).is_some();
            let preview = fdl_core::palette::custom_from_input(&text).and_then(|h| fdl_core::palette::custom(&h));
            let field = Field::new(if bg { "cb-hex" } else { "ct-hex" })
                .sized(FieldSize::Sm)
                .flex_1()
                .invalid(!valid)
                .focused(true)
                .child(div().size(px(14.)).rounded(px(3.)).flex_none().border_1().border_color(Theme::swatch_border())
                    .when_some(preview, |d, v| d.bg(theme::c((v.r as u32) << 16 | (v.g as u32) << 8 | v.b as u32))))
                .child(self.color_field.clone());
            let apply = Button::outline(if bg { "cb-ok" } else { "ct-ok" }).sized(ButtonSize::Sm).label(crate::settings::text("确定"))
                .on_mouse_down(MouseButton::Left, cx.listener(|e, _, window, cx| {
                    cx.stop_propagation();
                    let text = e.color_field.read(cx).text.clone();
                    e.submit_custom_color(&text, window, cx);
                }));
            el = el.child(grid).child(div().mt(px(8.)).flex().gap(px(6.)).child(field).child(apply));
        }
        el
    }

    pub(super) fn pick_custom_color(&mut self, bg: bool, block: Option<BlockId>, hex: &str, window: &mut Window, cx: &mut Context<Self>) {
        crate::settings::remember_color(hex);
        let name = Some(ColorName(hex.into()));
        match (bg, block) {
            (false, _) => self.apply_color(Some(name), None, window, cx),
            (true, Some(id)) => self.set_block_bg(id, name, window, cx),
            (true, None) => self.apply_color(None, Some(name), window, cx),
        }
        cx.notify();
    }

    pub(super) fn submit_custom_color(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((bg, block)) = self.custom_pick else { return };
        let Some(hex) = fdl_core::palette::custom_from_input(text) else { cx.notify(); return };
        self.pick_custom_color(bg, block, &hex, window, cx);
    }

    fn zone_probe(&self) -> impl IntoElement {
        let zone = self.callout_zone.clone();
        canvas(move |b, _, _| zone.borrow_mut().push(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
    }

    fn callout_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (block, open) = match &self.menu {
            Some(Menu::CalloutColor { block, .. }) => (*block, true),
            None => (self.handle_block()?, false),
            _ => return None,
        };
        if !matches!(self.core.kind_of(block), Some(BlockKind::Callout { .. })) {
            return None;
        }
        let b = self.block_rect(block)?;
        let pos = point(b.center().x - px(CALLOUT_BAR_W / 2.), b.top() - px(9. + CALLOUT_BAR_H));
        let palette = Button::ghost("callout-palette").sized(ButtonSize::Sm).editor_icon("palette").has_popup().selected(open)
            .on_hover(cx.listener(move |e, hovered: &bool, _, cx| {
                if *hovered && e.menu.is_none() {
                    e.menu = Some(Menu::CalloutColor { block, section: 0 });
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, _, cx| {
                    cx.stop_propagation();
                    e.menu = if open { None } else { Some(Menu::CalloutColor { block, section: 0 }) };
                    cx.notify();
                }),
            );
        let drop = open.then(|| {
            div()
                .absolute()
                .top(px(CALLOUT_BAR_H + 4.))
                .left(px((CALLOUT_BAR_W - CALLOUT_PANEL_W) / 2.))
                .child(self.callout_panel(block, cx).relative().child(self.zone_probe()))
        });
        let el = Toolbar::new("callout-bar")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(palette)
            .overlay(self.zone_probe())
            .overlays(drop);
        Some(at(self.rel(pos), Anchor::TopLeft, el))
    }

    fn callout_panel(&self, block: BlockId, cx: &mut Context<Self>) -> Popover {
        let (cur_bg, cur_border, cur_text) = match self.core.kind_of(block) {
            Some(BlockKind::Callout { bg, border, text_color, .. }) => (bg.clone(), border.clone(), text_color.clone()),
            _ => (None, None, None),
        };
        let name_eq = |c: &Option<ColorName>, n: Option<&str>| c.as_ref().map(|c| c.0.as_str()) == n;
        let mut fonts = div().flex().justify_between();
        for (i, (name, hex)) in theme::FONT_COLORS.iter().enumerate() {
            let sel = name_eq(&cur_text, *name);
            let v = if sel { None } else { name.map(|n| ColorName(n.to_string())) };
            fonts = fonts.child(
                swatch(("cf", i), sel, true, font_swatch(*hex))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let v = v.clone();
                        e.set_callout(block, |_, _, t, _| *t = v, window, cx);
                    }),
                ),
            );
        }
        let mut borders = div().flex().justify_between();
        let border_names: [Option<&str>; 8] = [None, Some("gray"), Some("red"), Some("orange"), Some("yellow"), Some("green"), Some("blue"), Some("purple")];
        for (i, name) in border_names.iter().enumerate() {
            let sel = name_eq(&cur_border, *name);
            let v = if sel { None } else { name.map(|n| ColorName(n.to_string())) };
            let inner = match name.and_then(theme::callout_border_swatch) {
                Some(col) => div().rounded(px(2.)).border_2().border_color(col),
                None => none_swatch(),
            };
            borders = borders.child(
                swatch(("cb", i), sel, name.is_none(), inner).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let v = v.clone();
                        e.set_callout(block, |_, b, _, _| *b = v, window, cx);
                    }),
                ),
            );
        }
        let mut fills = div().flex().flex_wrap().justify_between().gap_y(px(4.));
        for (i, name) in theme::CALLOUT_BG_COLORS.iter().enumerate() {
            let sel = name_eq(&cur_bg, *name);
            let v = if sel { None } else { name.map(|n| ColorName(n.to_string())) };
            let inner = match name.and_then(theme::callout_bg) {
                Some(col) => div().bg(col),
                None => none_swatch(),
            };
            fills = fills.child(swatch(("cg", i), sel, name.is_none(), inner).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, window, cx| {
                    cx.stop_propagation();
                    let v = v.clone();
                    e.set_callout(block, |bg, _, _, _| *bg = v, window, cx);
                }),
            ));
        }
        let title = color_title;
        let button = |id: &'static str, label: &'static str| Button::outline(id).sized(ButtonSize::Xs).flex_1().label(crate::settings::label(label));
        Popover::new("callout-panel")
            .w(px(CALLOUT_PANEL_W))
            .pt(px(4.))
            .px(px(10.))
            .pb(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(title("字体颜色"))
            .child(fonts)
            .child(title("边框颜色"))
            .child(borders)
            .child(title("填充颜色"))
            .child(fills)
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .gap(px(8.))
                    .child(button("callout-random", "随机").on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            let hue = theme::HUES[menus::random_index(theme::HUES.len())];
                            e.set_callout(
                                block,
                                |bg, b, _, _| {
                                    *bg = Some(ColorName(format!("light-{hue}")));
                                    *b = Some(ColorName(hue.to_string()));
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(button("callout-reset", crate::settings::text("恢复默认")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.set_callout(
                                block,
                                |bg, b, t, _| {
                                    *bg = Some(ColorName("light-orange".into()));
                                    *b = Some(ColorName("orange".into()));
                                    *t = None;
                                },
                                window,
                                cx,
                            );
                        }),
                    )),
            )
    }

    fn equation_editor(&self, block: BlockId, offset: usize, window: &mut Window, cx: &App) -> Option<AnyElement> {
        let Some(b) = self.cache.borrow().get(&block).and_then(|l| l.equation_bounds(offset)) else {
            window.request_animation_frame();
            return None;
        };
        let focused = self.eq_field.read(cx).is_focused(window);
        let el = Popover::new("equation-editor")
            .w(px(400.))
            .pt(px(16.))
            .px(px(16.))
            .pb(px(8.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child({
                let h = crate::design::scroll::handle("equation-input");
                let g = crate::design::geo();
                Textarea::new("equation-input-box")
                    .focused(focused)
                    .relative()
                    .flex()
                    .child(
                        div()
                            .id("equation-input")
                            .flex_1()
                            .max_h(px(500. - 2. * 8. - 2.))
                            .overflow_y_scroll()
                            .track_scroll(&h)
                            .flex()
                            .items_start()
                            .child(self.eq_field.clone()),
                    )
                    .child(crate::design::scroll::bar("equation-input", &h, g.area_r))
            })
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .text_color(color::muted_foreground())
                    .child(crate::settings::text("按 ESC 完成输入")),
            );
        Some(at(self.rel(point(b.left(), b.bottom() + px(4.))), Anchor::TopLeft, el))
    }

    fn lang_menu(&self, block: BlockId, selected: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = self.block_rect(block)?;
        let current = match self.core.kind_of(block) {
            Some(BlockKind::Code { lang, .. }) => lang.clone(),
            _ => String::new(),
        };
        let q = self.lang_field.read(cx).query().into_owned();
        let langs = menus::filter_languages(&q);
        let lang_scroll = crate::design::scroll::handle("lang-list");
        let mut list = crate::design::scroll::make_room(div().id("lang-list").max_h(px(288.)).overflow_y_scroll().track_scroll(&lang_scroll).flex().flex_col(), "lang-list", PAD);
        for (i, l) in langs.iter().enumerate() {
            let l: &'static str = l;
            let is_cur = current.eq_ignore_ascii_case(l);
            list = list.child(
                MenuItem::new(("lang", i))
                    .label(l)
                    .checked(is_cur)
                    .selected(i == selected)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.set_lang(block, l, window, cx);
                        }),
                    ),
            );
        }
        if langs.is_empty() {
            list = list.child(div().h(px(ROW_H)).px(px(PAD + 8.)).flex().items_center().text_color(color::muted_foreground()).child(crate::settings::text("无匹配结果")));
        }
        let el = Popover::new("lang-menu")
            .menu()
            .w(px(240.) + crate::design::scroll::room("lang-list", PAD))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Field::new("lang-search")
                    .sized(FieldSize::Sm)
                    .mx(px(PAD))
                    .mb(px(6.))
                    .child(icon("search", 14., color::muted_foreground()))
                    .child(self.lang_field.clone()),
            )
            .child(list.child(crate::design::scroll::bar("lang-list", &lang_scroll, 0.)));
        let btn = self.lang_btns.borrow().get(&block).copied();
        let btn = btn.unwrap_or_else(|| Bounds::new(point(b.right() - px(267.), b.top() + px(6.)), size(px(80.), px(24.))));
        let h = 2. * PAD + 38. + (langs.len().max(1) as f32 * ROW_H).min(288.);
        let (pos, corner) = crate::design::hang(btn, crate::design::Align::Start, Some(h));
        Some(at(self.rel(pos), corner, el))
    }

    fn toolbar_focused(&self, window: &Window, cx: &App) -> bool {
        toolbar_may_show(self.focus.is_focused(window), self.color_field.focus_handle(cx).is_focused(window), self.custom_pick.is_some())
    }

    fn format_painter_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let fp = self.format_painter.as_ref()?;
        let label = if fp.sticky {
            super::view::pick_loc("Format Painter (Locked · Esc)", "格式刷（连续中 · Esc 退出）")
        } else {
            super::view::pick_loc("Format Painter (Esc)", "格式刷（Esc 取消）")
        };
        let pill = Toolbar::new("format-painter-pill")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Toggle::new("format-painter-active")
                    .editor_icon("pen-line")
                    .label(label)
                    .pressed(true)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.cancel_format_painter(cx);
                        }),
                    ),
            );
        Some(div().absolute().top(px(12.)).right(px(28.)).child(deferred(pill).with_priority(2)).into_any_element())
    }

    fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dropdown = match &self.menu {
            None => None,
            Some(m @ (Menu::TurnInto | Menu::Align | Menu::Color | Menu::Annotate | Menu::TbMore)) => Some(m.clone()),
            _ => return None,
        };
        let sel = self.core.sel;
        let block_mode = self.core.in_block_mode();
        if self.core.cell_sel.is_some()
            || self.toolbar_hidden
            || self.format_painter.as_ref().is_some_and(|p| p.sticky)
            || self.ai_rewrite.read(cx).is_open()
            || matches!(self.menu, Some(Menu::Equation { .. }))
            || self.dragging
            || (!block_mode && sel.is_collapsed())
            || self.slash.is_some()
        {
            return None;
        }
        if !self.toolbar_focused(window, cx) {
            return None;
        }
        let viewport = self.list.viewport_bounds();
        let (head_block, anchor_x, top, bottom) = if block_mode {
            let ids = self.core.selected_blocks();
            if ids.is_empty() || !ids.iter().filter_map(|id| self.core.block(*id)).any(block_has_editable_text) {
                return None;
            }
            let first_id = ids[0];
            let last_id = *ids.last().unwrap();
            let first_rect = self.block_rect(first_id);
            let last_rect = if last_id == first_id { first_rect } else { self.block_rect(last_id) };
            let (vis_x, any_visible, sample_id) = {
                let bb = self.block_bounds.borrow();
                let mut vis: Option<(Pixels, Pixels)> = None;
                let mut laid: Option<(Pixels, Pixels)> = None;
                let mut sample = None;
                for &id in &ids {
                    let Some(r) = bb.get(&id).copied() else { continue };
                    laid = Some(match laid {
                        Some((l, ri)) => (l.min(r.left()), ri.max(r.right())),
                        None => (r.left(), r.right()),
                    });
                    if r.intersects(&viewport) {
                        if sample.is_none() {
                            sample = Some(id);
                        }
                        vis = Some(match vis {
                            Some((l, ri)) => (l.min(r.left()), ri.max(r.right())),
                            None => (r.left(), r.right()),
                        });
                    }
                }
                (vis.or(laid), vis.is_some(), sample)
            };
            if let Some(id) = sample_id && id != first_id && id != last_id {
                let _ = self.block_rect(id);
            }
            if !any_visible {
                return None;
            }
            let top = first_rect.map_or(viewport.top(), |r| r.top());
            let bottom = last_rect.map_or(viewport.bottom(), |r| r.bottom());
            let anchor_x = vis_x.map_or(viewport.center().x, |(l, r)| (l + r) / 2.);
            (first_id, anchor_x, top, bottom)
        } else {
            let (s, e) = self.core.ordered();
            if s.block == TITLE {
                return None;
            }
            let sp = self.point_of(s);
            let ep = self.point_of(e);
            let hp = self.point_of(sel.head);
            if sp.is_none() && ep.is_none() {
                let ids = self.core.selected_blocks();
                let (vis_x, sample_id) = {
                    let bb = self.block_bounds.borrow();
                    let mut vis: Option<(Pixels, Pixels)> = None;
                    let mut sample = None;
                    for &id in &ids {
                        let Some(r) = bb.get(&id).copied() else { continue };
                        if r.intersects(&viewport) {
                            if sample.is_none() {
                                sample = Some(id);
                            }
                            vis = Some(match vis {
                                Some((l, ri)) => (l.min(r.left()), ri.max(r.right())),
                                None => (r.left(), r.right()),
                            });
                        }
                    }
                    (vis, sample)
                };
                if let Some(id) = sample_id {
                    let _ = self.block_rect(id);
                }
                let (l, r) = vis_x?;
                (s.block, (l + r) / 2., viewport.top(), viewport.bottom())
            } else {
                let top = sp.map_or(viewport.top(), |(p, _)| p.y);
                let bottom = ep.map_or(viewport.bottom(), |(p, lh)| p.y + lh);
                let anchor_x = hp.or(sp).or(ep).map_or(viewport.center().x, |(p, _)| p.x);
                (s.block, anchor_x, top, bottom)
            }
        };
        let (items, folded) = toolbar_items(self.markdown, f32::from(viewport.size.width) - 16.);
        let (at_x, tw) = toolbar_layout(&items.iter().map(|i| i.1).collect::<Vec<_>>());
        let on_item = |b: BarItem| items.iter().any(|i| i.0 == b);
        let on = |t: Tool| on_item(BarItem::Tool(t));
        let x_of = |b: BarItem| items.iter().position(|i| i.0 == b).map_or(0., |i| at_x[i]);
        let x = bar_left(anchor_x, px(tw), viewport, px(8.));
        let pos = point(x, toolbar_y(top, bottom, viewport));

        let head_kind = self.core.kind_of(head_block).cloned().unwrap_or(BlockKind::Text);
        let align = self.current_align();
        let mark_btn = |id: &'static str, ic: &'static str, tip: &'static str, keys: &'static str, md: Option<&'static str>, mark: Mark, get: fn(&Marks) -> bool| {
            let active = self.mark_active(get);
            Toggle::new(id).editor_icon(ic).pressed(active)
                .tip_md(tip, Some(keys), md)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.toggle_mark(mark, window, cx);
                    }),
                )
        };
        let open = |m: Menu| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.menu = Some(m.clone());
                cx.notify();
            })
        };
        let hover = |m: Menu| cx.listener(move |e: &mut Editor, h: &bool, _, cx| e.tb_drop_over(m.clone(), 0, *h, cx));
        let turn_below = (window.viewport_size().height - pos.y - px(52.)).max(px(0.));
        let turn_above = (pos.y - px(8.)).max(px(0.));
        let turn_up = turn_below < px(338.) && turn_above > turn_below;
        let turn_height = if turn_up { turn_above } else { turn_below }.min(px(338.));
        let more_rows = folded.iter().map(|b| if *b == BarItem::Tool(Tool::Align) { self.align_rows(head_block).len() } else { 1 }).sum::<usize>();
        let more_sep = folded.iter().any(|b| !matches!(b, BarItem::Tool(Tool::Search | Tool::WebSearch))) && folded.iter().any(|b| matches!(b, BarItem::Tool(Tool::Search | Tool::WebSearch)));
        let more_height = px(2. * PAD + more_rows as f32 * ROW_H + if more_sep { SEP_H } else { 0. });
        let more_above = (pos.y - px(10.)).max(px(0.));
        let more_below = (window.viewport_size().height - pos.y - px(52.)).max(px(0.));
        let more_up = more_below < more_height && more_above > more_below;
        let drop = |m: Menu, x: f32| {
            div()
                .id("tb-drop")
                .absolute()
                .when(matches!(m, Menu::TurnInto) && turn_up, |d| d.bottom(px(TOOLBAR_H + 4.)))
                .when(!matches!(m, Menu::TurnInto) || !turn_up, |d| d.top(px(TOOLBAR_H + 4.)))
                .left(px(x))
                .on_hover(cx.listener(move |e: &mut Editor, h: &bool, _, cx| e.tb_drop_over(m.clone(), 1, *h, cx)))
        };
        let trigger = |id: &'static str, ic: &str, m: Menu| {
            Button::ghost(id).sized(ButtonSize::Sm).editor_icon(ic.to_string()).icon_end("chevron-down").has_popup().selected(dropdown.as_ref() == Some(&m))
        };
        let align_icon = match align {
            Align::Left => "align-left",
            Align::Center => "align-center",
            Align::Right => "align-right",
            Align::Justify => "align-justify",
        };

        let x_turn = x_of(BarItem::Tool(Tool::Turn));
        let x_align = x_of(BarItem::Tool(Tool::Align));
        let x_color = x_of(BarItem::Tool(Tool::Color)).min(tw - CALLOUT_PANEL_W).max(0.);
        let x_annotate = x_of(BarItem::Annotate).min(tw - ANNOTATE_PANEL_W).max(0.);
        let sep = ButtonGroupSeparator::new;
        let bar = Toolbar::new("toolbar")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(trigger("tb-turn", kind_icon(&head_kind), Menu::TurnInto).on_hover(hover(Menu::TurnInto)).on_mouse_down(MouseButton::Left, open(Menu::TurnInto)))
            .child(sep())
            .when(on(Tool::Align), |d| d
                .child(trigger("tb-align", align_icon, Menu::Align).on_hover(hover(Menu::Align)).on_mouse_down(MouseButton::Left, open(Menu::Align)))
                .child(sep()))
            .when(on(Tool::Bold), |d| d.child(mark_btn("tb-b", "bold", crate::settings::text("粗体"), crate::shortcuts::hint("editor::Bold", "⌘ + B"), Some(crate::settings::text("**文本** 空格")), Mark::Bold, |m| m.bold)))
            .when(on(Tool::Strike), |d| d.child(mark_btn("tb-s", "strikethrough", crate::settings::text("删除线"), crate::shortcuts::hint("editor::Strike", "⌘ + Shift + X"), Some(crate::settings::text("~~文本~~ 空格")), Mark::Strike, |m| m.strike)))
            .when(on(Tool::Italic), |d| d.child(mark_btn("tb-i", "italic", crate::settings::text("斜体"), crate::shortcuts::hint("editor::Italic", "⌘ + I"), Some(crate::settings::text("*文本* 空格")), Mark::Italic, |m| m.italic)))
            .when(on(Tool::Underline), |d| d.child(mark_btn("tb-u", "underline", crate::settings::text("下划线"), crate::shortcuts::hint("editor::Underline", "⌘ + U"), Some(crate::settings::text("~文本~ 空格")), Mark::Underline, |m| m.underline)))
            .when(on(Tool::Link), |d| d.child(
                Toggle::new("tb-link")
                    .editor_icon("link")
                    .tip_above(crate::settings::text("链接"), Some(crate::shortcuts::hint("editor::Link", "⌘ + K")))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.link_from_selection(window, cx);
                        }),
                    ),
            ))
            .when(on(Tool::Code), |d| d.child(mark_btn("tb-code", "code", crate::settings::text("代码"), crate::shortcuts::hint("editor::InlineCode", "⌘ + Control + C"), Some(crate::settings::text("`代码`")), Mark::Code, |m| m.code)))
            .when(on(Tool::Equation), |d| d.child(
                Toggle::new("tb-equation")
                    .editor_icon("sigma")
                    .tip_md(crate::settings::text("转为公式"), None, Some(crate::settings::text("$$文字$$")))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.selection_to_equation(window, cx);
                        }),
                    ),
            ))
            .when(on(Tool::Color), |d| d.child(self.color_split("tb-color", matches!(dropdown, Some(Menu::Color)), cx)))
            .when(on_item(BarItem::FormatPainter), |d| d.child(
                Toggle::new("tb-painter")
                    .editor_icon("pen-line")
                    .pressed(self.format_painter.is_some())
                    .tip_above(
                        super::view::pick_loc("Format Painter (double-click to lock)", "格式刷（双击连续使用）"),
                        Some(crate::shortcuts::hint(
                            "editor::CopyFormat",
                            if cfg!(target_os = "macos") { "⌘ + Control + Shift + C" } else { "Ctrl + Alt + Shift + C" },
                        )),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            e.click_format_painter(ev.click_count >= 2, window, cx);
                        }),
                    ),
            ))
            .when(on_item(BarItem::Annotate), |d| d.child(self.annotate_split("tb-annotate", matches!(dropdown, Some(Menu::Annotate)), cx)))
            .child(sep())
            .when(on_item(BarItem::AiRewrite), |d| d.child(
                Button::ghost("tb-ai")
                    .sized(ButtonSize::Sm)
                    .icon("sparkles")
                    .tip_above(
                        super::view::pick_loc("AI Rewrite", "AI 改写"),
                        Some(crate::shortcuts::hint("editor::AiRewrite", "⌘ + ⌥ + I")),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.open_ai_rewrite(window, cx);
                        }),
                    ),
            ))
            .when(on(Tool::Comment), |d| d.child(
                Toggle::new("tb-comment")
                    .editor_icon("comment")
                    .tip_above(crate::settings::text("评论"), Some(crate::shortcuts::hint("editor::AddComment", "⌘ + ⌥ + M")))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.start_comment(window, cx);
                        }),
                    ),
            ))
            .when(on(Tool::Search), |d| d.child(
                Button::ghost("tb-search")
                    .sized(ButtonSize::Sm)
                    .editor_icon("search")
                    .tip_above(crate::settings::text("文档库内搜索"), None)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.search_selection(cx);
                        }),
                    ),
            ))
            .when(on(Tool::WebSearch), |d| d.child(
                Button::ghost("tb-web")
                    .sized(ButtonSize::Sm)
                    .editor_icon("globe")
                    .tip_above(crate::settings::text("网页搜索"), None)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.web_search_selection(cx);
                        }),
                    ),
            ))
            .when(on(Tool::More), |d| d.child(
                Button::ghost("tb-more")
                    .sized(ButtonSize::Sm)
                    .editor_icon("layout-grid")
                    .has_popup().selected(matches!(dropdown, Some(Menu::TbMore)))
                    .on_hover(hover(Menu::TbMore))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.menu = Some(Menu::TbMore);
                            cx.notify();
                        }),
                    ),
            ));

        let drop_el: Option<AnyElement> = match dropdown {
            Some(Menu::TurnInto) => {
                let mut list = Popover::new("tb-turn-menu").menu().w(px(crate::design::menu_w::SM)).fit(f32::from(turn_height)).on_scroll(|_, _, cx| cx.stop_propagation());
                for (i, it) in TURN_ITEMS.iter().enumerate() {
                    let k = (it.kind)();
                    if self.markdown && matches!(k, BlockKind::Callout { .. }) {
                        continue;
                    }
                    let active = menus::same_kind(&head_kind, &k);
                    list = list.child(
                        row(("tt", i), it.icon, it.label, false, false)
                            .checked(active)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.menu = None;
                                    e.turn(k.clone(), false, window, cx);
                                }),
                            ),
                    );
                }
                Some(drop(Menu::TurnInto, x_turn).child(list).into_any_element())
            }
            Some(Menu::Align) => {
                let list = Popover::new("tb-align-menu").menu().w(px(MENU_W)).children(self.align_rows(head_block).into_iter().map(|a| self.align_row(a, cx)));
                Some(drop(Menu::Align, x_align).child(list).into_any_element())
            }
            Some(Menu::Color) => Some(drop(Menu::Color, x_color).child(self.color_panel(None, cx)).into_any_element()),
            Some(Menu::Annotate) => Some(drop(Menu::Annotate, x_annotate).child(self.annotation_panel(None, cx)).into_any_element()),
            Some(Menu::TbMore) if !folded.is_empty() => {
                let folded_tools: Vec<Tool> = folded.iter().filter_map(|b| match b { BarItem::Tool(t) => Some(*t), _ => None }).collect();
                let mut more = self.tb_more_menu(&folded_tools, head_block, f32::from(if more_up { more_above } else { more_below }), cx);
                if folded.contains(&BarItem::FormatPainter) {
                    more = more
                        .child(
                            MenuItem::new("tm-painter")
                                .editor_icon("pen-line")
                                .label(crate::settings::tr("格式刷", "Format Painter"))
                                .checked(self.format_painter.as_ref().is_some_and(|p| !p.sticky))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|e, ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        e.menu = None;
                                        e.click_format_painter(ev.click_count >= 2, window, cx);
                                    }),
                                ),
                        )
                        .child(
                            MenuItem::new("tm-painter-sticky")
                                .editor_icon("pen-line")
                                .label(crate::settings::tr("连续格式刷", "Continuous Format Painter"))
                                .checked(self.format_painter.as_ref().is_some_and(|p| p.sticky))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|e, _, window, cx| {
                                        cx.stop_propagation();
                                        e.menu = None;
                                        e.click_format_painter(true, window, cx);
                                    }),
                                ),
                        );
                }
                if folded.contains(&BarItem::AiRewrite) {
                    more = more.child(
                        MenuItem::new("tm-ai")
                            .icon("sparkles")
                            .label(crate::settings::tr("AI 改写", "AI Rewrite"))
                            .shortcut(crate::shortcuts::hint("editor::AiRewrite", "⌘ + ⌥ + I"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.menu = None;
                                    e.open_ai_rewrite(window, cx);
                                }),
                            ),
                    );
                }
                Some(div().absolute().when(more_up, |d| d.bottom(px(TOOLBAR_H + 4.))).when(!more_up, |d| d.top(px(TOOLBAR_H + 4.))).right_0().child(more).into_any_element())
            }
            _ => None,
        };
        Some(at(self.rel(pos), Anchor::TopLeft, bar.overlays(drop_el)))
    }

    pub(super) fn align_rows(&self, block: BlockId) -> Vec<Align> {
        let mut v = vec![Align::Left, Align::Center, Align::Right];
        if menus::justify_offered(&self.core, block) { v.push(Align::Justify) }
        v
    }

    pub(super) fn align_row(&self, a: Align, cx: &Context<Self>) -> MenuItem {
        let (id, ic, label, keys) = match a {
            Align::Left => ("ta-l", "align-left", crate::settings::text("左对齐"), Some(crate::shortcuts::hint("editor::AlignLeft", "⌘ + Shift + L"))),
            Align::Center => ("ta-c", "align-center", crate::settings::text("居中对齐"), Some(crate::shortcuts::hint("editor::AlignCenter", "⌘ + Shift + E"))),
            Align::Right => ("ta-r", "align-right", crate::settings::text("右对齐"), Some(crate::shortcuts::hint("editor::AlignRight", "⌘ + Shift + R"))),
            Align::Justify => ("ta-j", "align-justify", crate::settings::text("两端对齐"), None),
        };
        let item = row(id, ic, label, false, false).checked(self.current_align() == a).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |e, _, window, cx| {
                cx.stop_propagation();
                e.menu = None;
                e.align(a, window, cx);
            }),
        );
        match keys {
            Some(k) => item.shortcut(k),
            None => item,
        }
    }
}

fn table_toolbar_widths(md: bool, whole: bool) -> Vec<f32> {
    use crate::design::toolbar::w;
    let mut v = vec![w::BUTTON, w::SEPARATOR];
    if !md { v.extend([w::BUTTON, w::SEPARATOR]) }
    v.extend([w::DROPDOWN, w::SEPARATOR, w::DROPDOWN, w::SEPARATOR]);
    v.extend([w::TOGGLE; 6]);
    if !md { v.push(w::SPLIT) }
    v.push(w::SPLIT);
    if whole { v.extend([w::SEPARATOR, w::BUTTON]) }
    v
}

fn color_glyph(t: Option<&ColorName>, b: Option<&ColorName>, side: f32, text: f32) -> Div {
    let bg = b.and_then(|c| theme::bg_color(&c.0));
    let ink = t.and_then(|c| theme::text_color(&c.0)).unwrap_or(Theme::text());
    div()
        .size(px(side))
        .rounded(px(2.))
        .when_some(bg, |d, c| d.bg(c))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(text))
        .text_color(match bg { Some(b) => crate::theme::on_mark(ink, b), None => ink })
        .child("A")
}

impl Editor {
    fn color_split(&self, id: &'static str, open: bool, cx: &Context<Self>) -> ButtonGroup {
        let (lt, lb) = super::view::last_color();
        ButtonGroup::new()
            .child(
                Button::ghost((id, 0usize))
                    .sized(ButtonSize::Sm)
                    .child(color_glyph(lt.as_ref(), lb.as_ref(), 20., 16.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            let (t, b) = super::view::last_color();
                            e.apply_color(Some(t), Some(b), window, cx);
                        }),
                    ),
            )
            .child(
                Button::ghost((id, 1usize))
                    .sized(ButtonSize::Sm)
                    .icon("chevron-down")
                    .has_popup().selected(open)
                    .on_hover(cx.listener(|e, h: &bool, _, cx| e.tb_drop_over(Menu::Color, 0, *h, cx)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.menu = Some(Menu::Color);
                            cx.notify();
                        }),
                    ),
            )
    }

    fn annotate_split(&self, id: &'static str, open: bool, cx: &Context<Self>) -> ButtonGroup {
        let last = super::view::last_annotation();
        let active = self.core.annotation_at_selection().is_some();
        let preview = last.clone();
        let under = super::annotate::look(preview.kind).under;
        let paint = move |ann: Annotation| {
            canvas(|_, _, _| {}, move |b, _, window, _| {
                let inset_x = (f32::from(b.size.width) * 0.2).max(2.0);
                let inset_y = (f32::from(b.size.height) * 0.18).max(2.0);
                let inner = Bounds::new(
                    point(b.origin.x + px(inset_x), b.origin.y + px(inset_y)),
                    size((b.size.width - px(inset_x * 2.0)).max(px(6.0)), (b.size.height - px(inset_y * 2.0)).max(px(8.0))),
                );
                super::annotate::paint_preview(&ann, inner, 11.0, window);
            })
            .absolute()
            .inset_0()
        };
        let glyph = div()
            .relative()
            .w(px(22.))
            .h(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .when(under, |d| d.child(paint(preview.clone())))
            .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child("A"))
            .when(!under, |d| d.child(paint(preview)));
        ButtonGroup::new()
            .child(
                Button::ghost((id, 0usize))
                    .sized(ButtonSize::Sm)
                    .selected(active)
                    .tip_above(crate::settings::tr("标注", "Annotate"), Some(crate::shortcuts::hint("editor::Annotate", "⌘ + Shift + K")))
                    .child(glyph)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.toggle_last_annotation(window, cx);
                        }),
                    ),
            )
            .child(
                Button::ghost((id, 1usize))
                    .sized(ButtonSize::Sm)
                    .icon("chevron-down")
                    .has_popup()
                    .selected(open)
                    .on_hover(cx.listener(|e, h: &bool, _, cx| e.tb_drop_over(Menu::Annotate, 0, *h, cx)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, _, cx| {
                            cx.stop_propagation();
                            e.menu = Some(Menu::Annotate);
                            cx.notify();
                        }),
                    ),
            )
    }

    fn annotation_panel(&self, target: Option<(BlockId, Range<usize>)>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let cur = match &target {
            Some((block, range)) => self
                .core
                .annotation_span_at(Pos::new(*block, range.start.saturating_add(1).min(range.end)))
                .map(|(_, a)| a),
            None => self.core.annotation_at_selection(),
        };
        let cur_kind = cur.as_ref().map(|a| a.kind);
        let cur_color = cur.as_ref().and_then(|a| a.color.clone());
        let active_kind = cur_kind.unwrap_or_else(|| super::view::last_annotation().kind);

        let mut grid = div().flex().flex_wrap().gap(px(6.));
        for (i, kind) in AnnotationKind::ALL.into_iter().enumerate() {
            let selected = cur_kind == Some(kind);
            let tile_color = if selected { cur_color.clone() } else { None };
            let tile_ann = Annotation::new(kind, tile_color.clone());
            let under = super::annotate::look(kind).under;
            let paint = move |ann: Annotation| {
                canvas(|_, _, _| {}, move |b, _, window, _| {
                    let tx = f32::from(b.size.width) * 0.22;
                    let ty = f32::from(b.size.height) * 0.24;
                    let inner = Bounds::new(
                        point(b.origin.x + px(tx), b.origin.y + px(ty)),
                        size((b.size.width - px(tx * 2.0)).max(px(16.0)), (b.size.height - px(ty * 2.0)).max(px(12.0))),
                    );
                    super::annotate::paint_preview(&ann, inner, 11.5, window);
                })
                .absolute()
                .inset_0()
            };
            let target_click = target.clone();
            let chosen_color = cur_color.clone();
            let tile = div()
                .id(("ann-kind", i))
                .relative()
                .w(px(88.))
                .h(px(36.))
                .rounded(px(crate::design::R - 4.))
                .border_1()
                .border_color(if selected { color::ring() } else { color::border() })
                .bg(if selected { color::accent() } else { color::muted().opacity(0.45) })
                .hover(|s| s.bg(color::accent()))
                .cursor_control()
                .flex()
                .items_center()
                .justify_center()
                .when(under, |d| d.child(paint(tile_ann.clone())))
                .child(div().text_size(px(12.)).text_color(color::foreground()).child(super::annotate::label(kind)))
                .when(!under, |d| d.child(paint(tile_ann)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let next = Annotation::new(kind, chosen_color.clone());
                        match &target_click {
                            Some((block, range)) => e.update_mark_bar(*block, range.clone(), Some(next), window, cx),
                            None => e.apply_annotation(Some(next), window, cx),
                        }
                    }),
                );
            grid = grid.child(tile);
        }

        let mut colors = div().flex().justify_between().items_center();
        let default_fill = super::annotate::resolve_color(&Annotation::new(active_kind, None));
        let target_auto = target.clone();
        colors = colors.child(
            crate::design::Swatch::new("ann-c-auto", default_fill.opacity(0.22))
                .sized(22.)
                .selected(cur.is_some() && cur_color.is_none())
                .child(div().size_full().flex().items_center().justify_center().child(div().size(px(8.)).rounded_full().bg(default_fill)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        let next = Annotation::new(active_kind, None);
                        match &target_auto {
                            Some((block, range)) => e.update_mark_bar(*block, range.clone(), Some(next), window, cx),
                            None => e.apply_annotation(Some(next), window, cx),
                        }
                    }),
                ),
        );
        for (i, hue) in super::annotate::PALETTE.into_iter().enumerate() {
            let fill = super::annotate::resolve_color(&Annotation::new(active_kind, Some(hue.into())));
            let sel = cur_color.as_deref() == Some(hue);
            let target_c = target.clone();
            colors = colors.child(
                crate::design::Swatch::new(("ann-c", i), fill)
                    .sized(22.)
                    .selected(sel)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            let next = Annotation::new(active_kind, Some(hue.into()));
                            match &target_c {
                                Some((block, range)) => e.update_mark_bar(*block, range.clone(), Some(next), window, cx),
                                None => e.apply_annotation(Some(next), window, cx),
                            }
                        }),
                    ),
            );
        }

        let target_clear = target.clone();
        Popover::new("annotate-panel")
            .w(px(ANNOTATE_PANEL_W))
            .pt(px(6.))
            .px(px(12.))
            .pb(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(color_title(crate::settings::tr("手绘标注", "Hand-drawn annotations")))
            .child(grid)
            .child(color_title(crate::settings::tr("标注颜色", "Annotation color")))
            .child(colors)
            .child(
                Button::outline("annotate-clear")
                    .sized(ButtonSize::Xs)
                    .mt(px(12.))
                    .w_full()
                    .disabled(cur.is_none())
                    .label(crate::settings::tr("移除标注", "Remove annotation"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            if cur.is_none() { return }
                            e.menu = None;
                            match &target_clear {
                                Some((block, range)) => e.update_mark_bar(*block, range.clone(), None, window, cx),
                                None => e.apply_annotation(None, window, cx),
                            }
                        }),
                    ),
            )
    }

    fn mark_bar(&self, block: BlockId, range: Range<usize>, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let probe = Pos::new(block, range.start.saturating_add(1).min(range.end));
        self.core.annotation_span_at(probe)?;
        let rects = self.cache.borrow().get(&block)?.rects_for(range.clone());
        let first = rects.first().copied()?;
        let last = rects.last().copied().unwrap_or(first);
        let viewport = self.list.viewport_bounds();
        let x = bar_left((first.left() + first.right()) / 2., px(ANNOTATE_PANEL_W), viewport, px(8.));
        let below = window.viewport_size().height - last.bottom();
        let (pos, anchor) = if below >= px(280.) || first.top() < viewport.top() + px(280.) {
            (point(x, last.bottom() + px(6.)), Anchor::TopLeft)
        } else {
            (point(x, first.top() - px(6.)), Anchor::BottomLeft)
        };
        Some(at(self.rel(pos), anchor, self.annotation_panel(Some((block, range)), cx)))
    }

    fn cell_sel_rect(&self) -> Option<(Bounds<Pixels>, Pixels)> {
        let (id, r) = self.core.cell_range()?;
        let l = self.probed(Probe::Bar(id, true, r.left))?;
        let rr = self.probed(Probe::Bar(id, true, r.right))?;
        let t = self.probed(Probe::Bar(id, false, r.top))?;
        let b = self.probed(Probe::Bar(id, false, r.bottom))?;
        let table_top = self.probed(Probe::Bar(id, true, 0))?.bottom();
        Some((Bounds::from_corners(point(l.left(), t.top()), point(rr.right(), b.bottom())), table_top))
    }

    fn table_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.core.cell_sel?;
        let dropdown = match &self.menu {
            None => None,
            Some(m @ (Menu::TurnInto | Menu::Align | Menu::Color | Menu::Annotate | Menu::CellBg)) => Some(m.clone()),
            _ => return None,
        };
        if self.toolbar_hidden || self.dragging || self.tables.drag.is_some() || !self.toolbar_focused(window, cx) {
            return None;
        }
        let (range_top, whole) = {
            let (_, r) = self.core.cell_range()?;
            (r.top, s.kind != CellSelKind::Range)
        };
        let (rect, table_top) = self.cell_sel_rect()?;
        let md = self.markdown;
        let (at_x, w) = toolbar_layout(&table_toolbar_widths(md, whole));
        let viewport = self.list.viewport_bounds();
        let x = bar_left(rect.center().x, px(w), viewport, px(12.));
        let bottom = if range_top == 0 { table_top - px(22.) } else { rect.top() - px(15.) };
        let y = if bottom - px(TOOLBAR_H) >= viewport.top() { bottom - px(TOOLBAR_H) } else { rect.bottom() + px(15.) };

        let cell = self.core.first_selected_cell();
        let valign = cell.and_then(|c| c.valign.clone());
        let cur_bg = cell.and_then(|c| c.bg.clone());
        let n_cells = self.core.selected_cells().len();
        let merged = self.core.merged_selected().is_some();
        let head_kind = self
            .core
            .cell_text_blocks()
            .first()
            .and_then(|id| self.core.kind_of(*id).cloned())
            .unwrap_or(BlockKind::Text);
        let align = self.current_align();

        let sep = ButtonGroupSeparator::new;
        let toggle = |m: Menu| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.menu = if e.menu.as_ref() == Some(&m) { None } else { Some(m.clone()) };
                cx.notify();
            })
        };
        let open = |m: Menu| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                e.menu = Some(m.clone());
                cx.notify();
            })
        };
        let hover = |m: Menu| cx.listener(move |e: &mut Editor, h: &bool, _, cx| e.tb_drop_over(m.clone(), 0, *h, cx));
        let turn_below = (window.viewport_size().height - y - px(52.)).max(px(0.));
        let turn_above = (y - px(8.)).max(px(0.));
        let turn_up = turn_below < px(338.) && turn_above > turn_below;
        let turn_height = if turn_up { turn_above } else { turn_below }.min(px(338.));
        let drop = |m: Menu, x: f32| {
            div()
                .id("ttb-drop")
                .absolute()
                .when(matches!(m, Menu::TurnInto) && turn_up, |d| d.bottom(px(TOOLBAR_H + 4.)))
                .when(!matches!(m, Menu::TurnInto) || !turn_up, |d| d.top(px(TOOLBAR_H + 4.)))
                .left(px(x))
                .on_hover(cx.listener(move |e: &mut Editor, h: &bool, _, cx| e.tb_drop_over(m.clone(), 1, *h, cx)))
        };
        let trigger = |id: &'static str, ic: &str, m: Menu| {
            Button::ghost(id).sized(ButtonSize::Sm).editor_icon(ic.to_string()).icon_end("chevron-down").has_popup().selected(dropdown.as_ref() == Some(&m))
        };
        let mark_btn = |id: &'static str, ic: &'static str, tip: &'static str, keys: &'static str, md: Option<&'static str>, mark: Mark, get: fn(&Marks) -> bool| {
            let active = self.mark_active(get);
            Toggle::new(id).editor_icon(ic).pressed(active)
                .tip_md(tip, Some(keys), md)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.toggle_mark(mark, window, cx);
                    }),
                )
        };

        let merge_btn = if merged {
            Button::ghost("ttb-merge").sized(ButtonSize::Sm).editor_icon("split-cells")
                .tip_above(crate::settings::text("拆分单元格"), None)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.core.table_unmerge();
                        e.changed(window, cx);
                    }),
                )
        } else if n_cells >= 2 {
            Button::ghost("ttb-merge").sized(ButtonSize::Sm).editor_icon("merge-cells")
                .tip_above(crate::settings::text("合并单元格"), None)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, _, window, cx| {
                        cx.stop_propagation();
                        e.menu = None;
                        e.core.table_merge();
                        e.changed(window, cx);
                    }),
                )
        } else {
            Button::ghost("ttb-merge").sized(ButtonSize::Sm).editor_icon("merge-cells").disabled(true)
        };
        let align_icon = match align {
            Align::Left | Align::Justify => "align-left",
            Align::Center => "align-center",
            Align::Right => "align-right",
        };
        let mut bar = Toolbar::new("table-toolbar")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(merge_btn)
            .when(!md, |d| d.child(sep()).child(
                Button::ghost("ttb-bg").sized(ButtonSize::Sm).editor_icon("palette").has_popup().selected(matches!(dropdown, Some(Menu::CellBg)))
                    .when(!matches!(dropdown, Some(Menu::CellBg)), |d| d.tip_above(crate::settings::text("单元格背景颜色"), None))
                    .on_mouse_down(MouseButton::Left, toggle(Menu::CellBg)),
            ))
            .child(sep())
            .child(
                trigger("ttb-turn", kind_icon(&head_kind), Menu::TurnInto)
                    .on_hover(hover(Menu::TurnInto))
                    .on_mouse_down(MouseButton::Left, open(Menu::TurnInto)),
            )
            .child(sep())
            .child(
                trigger("ttb-align", align_icon, Menu::Align)
                    .on_hover(hover(Menu::Align))
                    .on_mouse_down(MouseButton::Left, open(Menu::Align)),
            )
            .child(sep())
            .child(mark_btn("ttb-b", "bold", crate::settings::text("粗体"), crate::shortcuts::hint("editor::Bold", "⌘ + B"), Some(crate::settings::text("**文本** 空格")), Mark::Bold, |m| m.bold))
            .child(mark_btn("ttb-s", "strikethrough", crate::settings::text("删除线"), crate::shortcuts::hint("editor::Strike", "⌘ + Shift + X"), Some(crate::settings::text("~~文本~~ 空格")), Mark::Strike, |m| m.strike))
            .child(mark_btn("ttb-i", "italic", crate::settings::text("斜体"), crate::shortcuts::hint("editor::Italic", "⌘ + I"), Some(crate::settings::text("*文本* 空格")), Mark::Italic, |m| m.italic))
            .child(mark_btn("ttb-u", "underline", crate::settings::text("下划线"), crate::shortcuts::hint("editor::Underline", "⌘ + U"), Some(crate::settings::text("~文本~ 空格")), Mark::Underline, |m| m.underline))
            .child(mark_btn("ttb-code", "code", crate::settings::text("代码"), crate::shortcuts::hint("editor::InlineCode", "⌘ + Control + C"), Some(crate::settings::text("`代码`")), Mark::Code, |m| m.code))
            .child(
                Toggle::new("ttb-equation")
                    .editor_icon("sigma")
                    .tip_md(crate::settings::text("转为公式"), None, Some(crate::settings::text("$$文字$$")))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            if e.core.cells_to_equations() > 0 { e.changed(window, cx) }
                            else { e.toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::text("单元格里没有能转为公式的文字"), cx) }
                        }),
                    ),
            )
            .when(!md, |d| d.child(self.color_split("ttb-color", matches!(dropdown, Some(Menu::Color)), cx)))
            .child(self.annotate_split("ttb-annotate", matches!(dropdown, Some(Menu::Annotate)), cx));
        if whole {
            let label = if s.kind == CellSelKind::Cols { crate::settings::text("删除列") } else { crate::settings::text("删除行") };
            bar = bar.child(sep()).child(
                Button::ghost("ttb-del")
                    .sized(ButtonSize::Sm)
                    .tip_above(label, None)
                    .child(icon("bin", 16., if self.tables.danger { color::destructive() } else { color::foreground() }))
                    .on_hover(cx.listener(|e, hovered: &bool, _, cx| {
                        if e.tables.danger != *hovered {
                            e.tables.danger = *hovered;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.tables.danger = false;
                            e.core.table_delete_selected();
                            e.changed(window, cx);
                        }),
                    ),
            );
        }

        let x_bg = at_x[2];
        let x_turn = if md { at_x[2] } else { at_x[4] };
        let x_align = if md { at_x[4] } else { at_x[6] };
        let x_color = if md { 0. } else { f32::min(at_x[14], w - CALLOUT_PANEL_W).max(0.) };
        let x_annotate = f32::min(at_x[if md { 12 } else { 15 }], w - ANNOTATE_PANEL_W).max(0.);
        let drop_el: Option<AnyElement> = match dropdown {
            Some(Menu::TurnInto) => {
                let mut list = Popover::new("ttb-turn-menu").menu().w(px(crate::design::menu_w::SM)).fit(f32::from(turn_height)).on_scroll(|_, _, cx| cx.stop_propagation());
                for (i, it) in TURN_ITEMS.iter().enumerate() {
                    let k = (it.kind)();
                    if matches!(k, BlockKind::Callout { .. }) {
                        continue;
                    }
                    let active = menus::same_kind(&head_kind, &k);
                    list = list.child(
                        row(("ttt", i), it.icon, it.label, false, false)
                            .checked(active)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |e, _, window, cx| {
                                    cx.stop_propagation();
                                    e.menu = None;
                                    e.turn(k.clone(), false, window, cx);
                                }),
                            ),
                    );
                }
                Some(drop(Menu::TurnInto, x_turn).child(list).into_any_element())
            }
            Some(Menu::Align) => {
                let item = |id: &'static str, ic: &'static str, label: &'static str, active: bool, keys: Option<&'static str>| {
                    let r = row(id, ic, label, false, false).checked(active);
                    match keys {
                        Some(k) => r.shortcut(k),
                        None => r,
                    }
                };
                let h = |id, ic, label, keys, a: Align| {
                    item(id, ic, label, align == a, Some(keys)).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.align(a, window, cx);
                        }),
                    )
                };
                let v = |id, ic, label, value: Option<&'static str>| {
                    item(id, ic, label, valign.as_deref() == value, None).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            e.menu = None;
                            e.core.table_set_valign(value);
                            e.changed_preserving_viewport(window, cx);
                        }),
                    )
                };
                let list = Popover::new("ttb-align-menu")
                    .menu()
                    .w(px(MENU_W))
                    .child(h("tta-l", "align-left", crate::settings::text("左对齐"), crate::shortcuts::hint("editor::AlignLeft", "⌘ + Shift + L"), Align::Left))
                    .child(h("tta-c", "align-center", crate::settings::text("居中对齐"), crate::shortcuts::hint("editor::AlignCenter", "⌘ + Shift + E"), Align::Center))
                    .child(h("tta-r", "align-right", crate::settings::text("右对齐"), crate::shortcuts::hint("editor::AlignRight", "⌘ + Shift + R"), Align::Right))
                    .when(!md, |d| d
                        .child(separator_h())
                        .child(v("tta-t", "valign-top", crate::settings::text("顶部对齐"), None))
                        .child(v("tta-m", "valign-middle", crate::settings::text("垂直居中"), Some("middle")))
                        .child(v("tta-b", "valign-bottom", crate::settings::text("底部对齐"), Some("bottom"))));
                Some(drop(Menu::Align, x_align).child(list).into_any_element())
            }
            Some(Menu::Color) => Some(drop(Menu::Color, x_color).child(self.color_panel(None, cx)).into_any_element()),
            Some(Menu::Annotate) => Some(drop(Menu::Annotate, x_annotate).child(self.annotation_panel(None, cx)).into_any_element()),
            Some(Menu::CellBg) => Some(div().absolute().top(px(TOOLBAR_H + 4.)).left(px(x_bg)).child(self.cell_bg_panel(cur_bg, cx)).into_any_element()),
            _ => None,
        };
        Some(at(self.rel(point(x, y)), Anchor::TopLeft, bar.overlays(drop_el)))
    }

    fn cell_bg_panel(&self, cur: Option<ColorName>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let set = |v: Option<ColorName>| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                e.menu = None;
                e.core.table_set_bg(v.clone());
                e.changed_preserving_viewport(window, cx);
            })
        };
        let mut grid = div().flex().flex_wrap().justify_between().gap_y(px(4.));
        for (i, name) in theme::CELL_BG_COLORS.iter().enumerate() {
            let sel = cur.as_ref().map(|c| c.0.as_str()) == *name;
            let inner = match name.and_then(theme::bg_swatch) {
                Some(fill) => div().bg(fill),
                None => none_swatch(),
            };
            grid = grid.child(
                swatch(("cbg", i), sel, name.is_none(), inner).on_mouse_down(MouseButton::Left, set(name.map(|n| ColorName(n.to_string())))),
            );
        }
        Popover::new("cell-bg-panel")
            .w(px(CALLOUT_PANEL_W))
            .pt(px(4.))
            .px(px(10.))
            .pb(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(color_title(crate::settings::text("单元格背景颜色")))
            .child(grid)
            .child(
                Button::outline("cell-bg-reset")
                    .sized(ButtonSize::Xs)
                    .mt(px(12.))
                    .w_full()
                    .label(crate::settings::text("恢复默认"))
                    .on_mouse_down(MouseButton::Left, set(None)),
            )
    }

    fn table_block_menu(&self, block: BlockId, (hrow, hcol): (bool, bool), sub: Option<BlockSub>, origin: Point<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let act = |a: BlockAct| {
            cx.listener(move |e: &mut Editor, _: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                e.block_menu_action(block, a.clone(), window, cx);
            })
        };
        let set_sub = |s: Option<BlockSub>| {
            crate::design::sub_move(cx.listener(move |e: &mut Editor, _: &MouseMoveEvent, _, cx| {
                if let Some(Menu::Block { sub, .. }) = &mut e.menu
                    && *sub != s
                {
                    *sub = s;
                    cx.notify();
                }
            }))
        };
        let plain = |id: &'static str, ic: &'static str, label: &'static str, a: BlockAct| {
            row(id, ic, label, false, false).on_mouse_move(set_sub(None)).on_mouse_down(MouseButton::Left, act(a))
        };
        let toggle = |id: &'static str, ic: &'static str, label: &'static str, on: bool, a: BlockAct| plain(id, ic, label, a).switch(on);
        let has_caption = self.core.block(block).is_some_and(|b| matches!(&b.kind, BlockKind::Table(t) if t.caption.as_deref().is_some_and(|c| !c.trim().is_empty())));
        let m = Popover::new("block-menu")
            .menu()
            .w(px(MENU_W))
            .child(row("bm-indent", "indent-align", crate::settings::text("缩进"), true, sub == Some(BlockSub::Indent)).on_mouse_move(set_sub(Some(BlockSub::Indent))))
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(plain("bm-cut", "scissors", crate::settings::text("剪切"), BlockAct::Cut))
            .child(plain("bm-copy", "copy", crate::settings::text("复制"), BlockAct::Copy))
            .child(plain("bm-del", "trash-2", crate::settings::text("删除"), BlockAct::Delete))
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(toggle("bm-hrow", "header-row", crate::settings::text("标题行"), hrow, BlockAct::HeaderRow))
            .child(toggle("bm-hcol", "header-col", crate::settings::text("标题列"), hcol, BlockAct::HeaderCol))
            .child(plain("bm-dist", "distribute-cols", crate::settings::text("均分列宽"), BlockAct::DistributeCols))
            .child(plain("bm-caption", "caption", if has_caption { crate::settings::text("编辑标题") } else { crate::settings::text("添加标题") }, BlockAct::Caption))
            .child(separator_h().on_mouse_move(set_sub(None)))
            .child(add_below_row(matches!(sub, Some(BlockSub::Add(_))), cx));
        let sub_el = (sub == Some(BlockSub::Indent)).then(|| {
            let indent_row = |id: &'static str, ic: &'static str, label: &'static str, keys: Option<&'static str>, enabled: bool, a: BlockAct| {
                if enabled {
                    let r = row(id, ic, label, false, false).on_mouse_down(MouseButton::Left, act(a));
                    match keys {
                        Some(k) => r.shortcut(k),
                        None => r,
                    }
                } else {
                    row_off(id, ic, label).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                }
            };
            crate::design::beside_in(MENU_W, 0., 4., Popover::new("bm-indent-sub")
                .menu()
                .submenu()
                .w(px(MENU_W))
                .child(indent_row("in-inc", "indent-increase", crate::settings::text("增加缩进"), None, self.core.can_indent(block), BlockAct::Indent))
                .child(indent_row("in-dec", "indent-decrease", crate::settings::text("减少缩进"), Some("Shift + Tab"), self.core.can_outdent(block), BlockAct::Outdent)))
        });
        let el = div()
            .relative()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(m)
            .children(sub_el);
        Some(at(self.rel(origin), Anchor::TopLeft, el))
    }

    pub(super) fn doc_link_card(&self, pos: Pos, link: &InlineDocLink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.probed(Probe::Button(pos))?;
        let is_db = crate::editor::datatable::embeddable_table_ref(&link.id, cx).is_some();
        let embed_path = (!is_db).then(|| self.resolve_doc_link_embed_path(&link.id, cx)).flatten();
        let known = is_db
            || embed_path.is_some()
            || super::text::DOC_TITLES.with(|t| t.borrow().contains_key(&link.id));
        if !known {
            return None;
        }
        let open_id = link.id.clone();
        let mut bar = Toolbar::new("doc-link-card")
            .on_hover(cx.listener(|e, h: &bool, _, cx| {
                e.btn.card_over = *h;
                e.sync_button_card(cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
            })
            .child(
                Button::ghost("dl-open")
                    .sized(ButtonSize::Sm)
                    .editor_icon("maximize")
                    .tip_above(crate::settings::text("打开"), None)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            e.hide_button_card(cx);
                            cx.emit(super::view::EditorEvent::OpenDoc(open_id.clone()));
                        }),
                    ),
            );
        if is_db {
            bar = bar.child(ButtonGroupSeparator::new()).child(
                Button::ghost("dl-embed-db")
                    .sized(ButtonSize::Sm)
                    .editor_icon("doc-table")
                    .label(crate::settings::tr("内嵌数据库视图", "Embed Database"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |e, _, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            e.hide_button_card(cx);
                            e.turn_link_into_datatable(pos, window, cx);
                        }),
                    ),
            );
        } else if let Some(ref path) = embed_path {
            let preview_ok = !super::embed::is_embed_target_encrypted(path) && self.embeds.allows_preview(Some(path));
            bar = bar
                .child(ButtonGroupSeparator::new())
                .child(
                    Toggle::new("dl-link")
                        .editor_icon("view-text")
                        .pressed(true)
                        .tip_above(crate::settings::tr("链接视图", "Link"), None),
                )
                .child(
                    Toggle::new("dl-card")
                        .editor_icon("view-card")
                        .pressed(false)
                        .tip_above(crate::settings::text("卡片视图"), None)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                e.hide_button_card(cx);
                                e.inline_to_embed(pos, EmbedView::Card, window, cx);
                            }),
                        ),
                )
                .child(
                    Toggle::new("dl-preview")
                        .editor_icon("view-preview")
                        .pressed(false)
                        .disabled(!preview_ok)
                        .tip_above(crate::settings::text("预览视图"), None)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |e, _, window, cx| {
                                cx.stop_propagation();
                                window.prevent_default();
                                if preview_ok {
                                    e.hide_button_card(cx);
                                    e.inline_to_embed(pos, EmbedView::Preview, window, cx);
                                }
                            }),
                        ),
                );
        }
        let est_w = if is_db { 180. } else if embed_path.is_some() { 136. } else { 40. };
        let viewport = self.list.viewport_bounds();
        let x = (f32::from(r.center().x) - est_w / 2.)
            .clamp(f32::from(viewport.left()) + 8., (f32::from(viewport.right()) - est_w - 8.).max(f32::from(viewport.left()) + 8.));
        let above = r.top() - px(4. + TOOLBAR_H) >= viewport.top();
        let (pt, anchor) = if above {
            (point(px(x), r.top() - px(4.)), Anchor::BottomLeft)
        } else {
            (point(px(x), r.bottom() + px(4.)), Anchor::TopLeft)
        };
        Some(at(self.rel(pt), anchor, bar))
    }
}

fn toolbar_may_show(editor_focused: bool, color_field_focused: bool, custom_pick_open: bool) -> bool {
    editor_focused || (custom_pick_open && color_field_focused)
}

fn block_has_editable_text(b: &Block) -> bool {
    b.kind.has_text()
        || b.children.iter().any(block_has_editable_text)
        || matches!(&b.kind, BlockKind::Table(t) if t.cells().any(|(_, _, c)| c.blocks.iter().any(block_has_editable_text)))
}

fn toolbar_y(top: Pixels, bottom: Pixels, viewport: Bounds<Pixels>) -> Pixels {
    let view_top = viewport.top();
    let above = top - px(45.);
    if above >= view_top {
        return above;
    }
    let below = bottom + px(5.);
    if below + px(TOOLBAR_H) <= viewport.bottom() {
        return below;
    }
    (view_top + px(8.)).min((viewport.bottom() - px(TOOLBAR_H) - px(8.)).max(view_top))
}

fn bar_left(at: Pixels, w: Pixels, pane: Bounds<Pixels>, margin: Pixels) -> Pixels {
    let left = pane.left() + margin;
    (at - w / 2.).max(left).min((pane.right() - margin - w).max(left))
}

#[cfg(test)]
mod tests {
    use super::{BarItem::{self, AiRewrite, Annotate, FormatPainter, Tool as T}, Tool::*, bar_left, toolbar_items, toolbar_may_show};
    use crate::design::toolbar::toolbar_layout;
    use gpui::{point, px, size, Bounds};

    #[test]
    fn a_narrow_pane_folds_the_toolbar_into_more() {
        let at = |md, room: f32| {
            let (v, folded) = toolbar_items(md, room);
            let w = toolbar_layout(&v.iter().map(|i| i.1).collect::<Vec<_>>()).1;
            (v.into_iter().map(|i| i.0).collect::<Vec<BarItem>>(), folded, w)
        };
        let (all, none, full) = at(false, 2000.);
        assert_eq!(all, [T(Turn), T(Rule), T(Align), T(Rule), T(Bold), T(Strike), T(Italic), T(Underline), T(Link), T(Code), T(Equation), T(Color), FormatPainter, Annotate, T(Rule), AiRewrite, T(Comment), T(Search), T(WebSearch)]);
        assert!(none.is_empty());
        assert!(!all.contains(&T(More)));
        assert_eq!(at(false, full).0, all, "just enough");
        let (narrow_v, narrow_f, _) = at(false, full - 1.);
        assert_eq!(narrow_f, [T(Search), T(WebSearch)], "one point short: search actions fold into more");
        assert!(narrow_v.last() == Some(&T(More)));
        let (v, folded, w) = at(false, 480. - 16.);
        assert!(folded.contains(&T(Search)) && folded.contains(&T(WebSearch)) && folded.contains(&T(Equation)) && folded.contains(&T(Code)) && folded.contains(&T(Link)), "{folded:?}");
        assert!(w <= 464. && v.contains(&T(Bold)) && v.contains(&Annotate) && v.contains(&T(More)));
        for md in [false, true] {
            let (all, ..) = at(md, 2000.);
            let least = at(md, 0.).2;
            for room in (least.ceil() as i32)..860 {
                let (v, folded, w) = at(md, room as f32);
                assert!(w <= room as f32, "{w} in {room}");
                assert_eq!(v.contains(&T(More)), !folded.is_empty(), "more matches folded at {room}");
                let mut both: Vec<BarItem> = v.iter().copied().filter(|b| *b != T(More)).chain(folded.iter().copied()).filter(|b| *b != T(Rule)).collect();
                both.sort_by_key(|b| all.iter().position(|a| a == b));
                assert_eq!(both, all.iter().copied().filter(|b| *b != T(Rule)).collect::<Vec<_>>());
                assert!(v[0] == T(Turn) && *v.last().unwrap() != T(Rule) && v.windows(2).all(|p| p != [T(Rule), T(Rule)]), "{v:?}");
            }
            assert!(least < 360., "{least}");
        }
    }

    #[test]
    fn the_narrow_toolbar_keeps_its_anchors() {
        for md in [false, true] {
            let (v, folded) = toolbar_items(md, 0.);
            let stay: Vec<BarItem> = v.iter().map(|i| i.0).filter(|b| *b != T(Rule)).collect();
            let want: Vec<BarItem> = [T(Turn), T(Color), Annotate, T(More)]
                .into_iter()
                .filter(|b| !(md && *b == T(Color)))
                .collect();
            assert_eq!(stay, want);
            assert!(!md || !folded.contains(&T(Align)), "a Markdown page never had it");
            assert!(folded.contains(&FormatPainter) && folded.contains(&AiRewrite));
            for room in [-50., f32::NEG_INFINITY] { assert_eq!(toolbar_items(md, room).1, folded, "{room}"); }
            let mut gone: Vec<BarItem> = vec![];
            for room in (0..960).rev() {
                let now = toolbar_items(md, room as f32).1;
                assert!(gone.iter().all(|b| now.contains(b)), "{room}: {gone:?} then {now:?}");
                gone = now;
            }
        }
    }

    #[test]
    fn a_bar_stays_in_its_own_pane() {
        let pane = |x: f32, w: f32| Bounds::new(point(px(x), px(40.)), size(px(w), px(600.)));
        let left = |at: f32, w: f32, p| f32::from(bar_left(px(at), px(w), p, px(8.)));
        assert_eq!(left(1100., 500., pane(700., 700.)), 850.);
        assert_eq!(left(720., 500., pane(700., 700.)), 708., "the pane's left edge");
        assert_eq!(left(1390., 500., pane(700., 700.)), 892., "and its right one");
        assert_eq!(left(1000., 900., pane(700., 700.)), 708., "wider than the pane: from its left");
        assert_eq!(left(10., 500., pane(0., 700.)), 8.);
    }

    #[test]
    fn toolbar_stays_visible_while_custom_color_field_is_focused() {
        assert!(toolbar_may_show(true, false, false));
        assert!(toolbar_may_show(true, false, true));
        assert!(toolbar_may_show(false, true, true));
        assert!(!toolbar_may_show(false, false, true));
        assert!(!toolbar_may_show(false, false, false));
        assert!(!toolbar_may_show(false, true, false));
    }

    #[test]
    fn custom_color_panel_hidden_in_markdown_and_applies_hex_with_undo() {
        assert!(!toolbar_items(true, 1200.).0.iter().any(|(t, _)| *t == T(Color)));
        assert!(toolbar_items(false, 1200.).0.iter().any(|(t, _)| *t == T(Color)));
        assert!(toolbar_items(true, 1200.).0.iter().any(|(t, _)| *t == Annotate));
        assert!(toolbar_items(false, 1200.).0.iter().any(|(t, _)| *t == Annotate));
        assert!(super::table_toolbar_widths(true, false).len() < super::table_toolbar_widths(false, false).len());

        let fg = fdl_core::palette::custom_from_input("#ff00aa").unwrap();
        let bg = fdl_core::palette::custom_from_input("37f").unwrap();
        assert_eq!(fg, "#ff00aa");
        assert_eq!(bg, "#3377ff");

        let mut core = fdl_core::editor::core::Core::new(crate::docxml::parse("<title>T</title><p>hello</p>").unwrap());
        let b = core.doc.blocks[0].id;
        core.sel = fdl_core::editor::core::Selection {
            anchor: fdl_core::editor::core::Pos::new(b, 0),
            head: fdl_core::editor::core::Pos::new(b, 5),
        };
        core.apply_marks(|m| {
            m.text_color = Some(crate::model::ColorName(fg.clone()));
            m.bg_color = Some(crate::model::ColorName(bg.clone()));
        });
        let run = &core.text_of(b).unwrap().runs[0].marks;
        assert_eq!(run.text_color.as_ref().map(|c| c.0.as_str()), Some("#ff00aa"));
        assert_eq!(run.bg_color.as_ref().map(|c| c.0.as_str()), Some("#3377ff"));
        assert!(core.undo());
        let restored = &core.text_of(b).unwrap().runs[0].marks;
        assert_eq!(restored.text_color, None);
        assert_eq!(restored.bg_color, None);

        let circle = crate::model::Annotation::new(crate::model::AnnotationKind::Circle, None);
        core.toggle_annotation(circle.clone());
        assert_eq!(core.annotation_at_selection(), Some(circle));
        assert!(core.undo());
        assert_eq!(core.annotation_at_selection(), None);
    }

    #[test]
    fn toolbar_y_and_block_editable_handle_select_all_and_long_docs() {
        use super::{block_has_editable_text, toolbar_y};
        use crate::model::{Block, BlockKind, RichText};

        assert!(block_has_editable_text(&Block::text("hi")));
        assert!(block_has_editable_text(&Block::new(BlockKind::code("Rust"), RichText::plain("fn main() {}"))));
        assert!(block_has_editable_text(&Block::new(BlockKind::Quote, RichText::default()).with_children(vec![Block::text("q")])));
        assert!(block_has_editable_text(&Block::new(
            BlockKind::Table(crate::model::Table {
                col_widths: vec![crate::model::Table::DEFAULT_WIDTH],
                header_rows: 0,
                header_col: false,
                caption: None,
                rows: vec![vec![crate::model::TableCell::empty()]],
                nowrap: vec![],
            }),
            RichText::default(),
        )));
        assert!(!block_has_editable_text(&Block::new(BlockKind::Divider, RichText::default())));
        assert!(!block_has_editable_text(&Block::new(
            BlockKind::Image { src_kind: "src".into(), src: "a.png".into(), width: None, height: None, caption: None, crop: None, share: None },
            RichText::default(),
        )));

        let vp = Bounds::new(point(px(0.), px(60.)), size(px(900.), px(700.)));
        assert_eq!(f32::from(toolbar_y(px(200.), px(320.), vp)), 155.);
        assert_eq!(f32::from(toolbar_y(px(80.), px(200.), vp)), 205.);
        let pinned = f32::from(toolbar_y(px(60.), px(760.), vp));
        assert_eq!(pinned, 68.);
        assert!(pinned >= f32::from(vp.top()) && pinned + super::TOOLBAR_H <= f32::from(vp.bottom()));
    }
}
