use super::core::{BlockSel, DropPlace, Seg, block_at, siblings_at};
use super::render::{Env, Item, R, TOP, flattens, margins, visible_with_gaps};
use super::view::Editor;
use crate::model::*;
use crate::editor_theme::{self as theme, Theme};
use crate::sidebar_drag::{Fade, QUICK, Spring};
use gpui::{prelude::FluentBuilder, *};
use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

const MAX_DEPTH: usize = 16;
const INDENT: f32 = 25.;
const FLASH: Duration = Duration::from_millis(2000);
const PAD: f32 = 4.;
const CARD_MAX_H: f32 = 360.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Flow {
    Rows,
    In(BlockId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Run {
    flow: Flow,
    at: usize,
    end: usize,
}

#[derive(Clone, Debug)]
struct Land {
    key: (BlockId, DropPlace),
    run: Run,
    rect: Option<Bounds<Pixels>>,
    grow: Vec<(Flow, usize, f32)>,
    grown: Vec<(BlockId, f32)>,
}

#[derive(Default)]
pub(super) struct DragFx {
    moves: FxHashMap<BlockId, (Spring<2>, u64, bool)>,
    slot: Option<(Spring<4>, Fade)>,
    spacer: Option<(Fade, Rc<Cell<Option<Bounds<Pixels>>>>)>,
    anchor: Option<(BlockId, Pixels)>,
    frame: u64,
    last: Option<Instant>,
    dt: f32,
    moving: bool,
}

thread_local! {
    static DRAWN: Cell<(f32, f32)> = const { Cell::new((0., 0.)) };
}

pub(super) fn undrawn(b: Bounds<Pixels>) -> Bounds<Pixels> {
    let (x, y) = DRAWN.with(Cell::get);
    Bounds { origin: point(b.origin.x - px(x), b.origin.y - px(y)), size: b.size }
}

pub(super) struct Shift {
    child: AnyElement,
    by: (f32, f32),
    laid: f32,
}

impl Shift {
    pub(super) fn wrap(child: impl IntoElement, by: Option<((f32, f32), f32)>) -> AnyElement {
        match by {
            Some((by, laid)) => Shift { child: child.into_any_element(), by, laid }.into_any_element(),
            None => child.into_any_element(),
        }
    }
}

impl Element for Shift {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        let (x, y) = DRAWN.with(Cell::get);
        DRAWN.with(|d| d.set((x + self.by.0, y + self.by.1)));
        window.with_element_offset(point(px(self.by.0), px(self.by.1 - self.laid)), |window| self.child.prepaint(window, cx));
        DRAWN.with(|d| d.set((x, y)));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

fn row_path(p: &[Seg]) -> Option<Vec<usize>> {
    p.iter().map(|s| if let Seg::Child(i) = s { Some(*i) } else { None }).collect()
}

fn rows_before(items: &[Item], p: &[usize]) -> usize {
    items.partition_point(|it| match it {
        Item::Header => true,
        Item::Block { path, .. } => path.as_slice() < p,
        Item::Below => false,
    })
}

fn rows_after(items: &[Item], p: &[usize]) -> usize {
    items.partition_point(|it| match it {
        Item::Header => true,
        Item::Block { path, .. } => path.as_slice() < p || path.starts_with(p),
        Item::Below => false,
    })
}

pub struct BlockDrag {
    pub ids: Vec<BlockId>,
    sel: Option<BlockSel>,
    from: Point<Pixels>,
    at: Point<Pixels>,
    pub started: bool,
    drop: Option<BlockDrop>,
    scrolled: Option<Instant>,
    size: Size<Pixels>,
    grab: Point<Pixels>,
    handle: (BlockId, Point<Pixels>),
    active: Option<bool>,
    from_run: Option<Run>,
    pitch: f32,
    land: Option<Land>,
}

#[derive(Clone, Debug)]
struct BlockDrop {
    target: BlockId,
    place: DropPlace,
    side: Option<bool>,
    line: Bounds<Pixels>,
    area: Option<(BlockId, Bounds<Pixels>)>,
}

struct Hit {
    target: BlockId,
    place: DropPlace,
    right: Option<Pixels>,
}

struct Walk<'a> {
    bb: &'a HashMap<BlockId, Bounds<Pixels>>,
    ids: &'a HashSet<BlockId>,
    p: Point<Pixels>,
}

impl Walk<'_> {
    fn span(&self, b: &Block) -> Option<Bounds<Pixels>> {
        let own = self.bb.get(&b.id).copied();
        if !flattens(b) {
            return own;
        }
        visible_with_gaps(&b.children, TOP)
            .into_iter()
            .filter_map(|(i, _)| self.span(&b.children[i]))
            .fold(own, |a, s| Some(a.map_or(s, |a| a.union(&s))))
    }

    fn nestable(b: &Block) -> bool {
        match b.kind {
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => !b.folded,
            BlockKind::Text | BlockKind::Heading { .. } => !b.children.is_empty() && !b.folded,
            _ => false,
        }
    }

    fn level(&self, list: &[Block], right: Option<Pixels>) -> Option<Hit> {
        let (x, y) = (self.p.x, self.p.y);
        let vis: Vec<(&Block, Bounds<Pixels>)> =
            visible_with_gaps(list, TOP).into_iter().filter_map(|(i, _)| Some((&list[i], self.span(&list[i])?))).collect();
        let i = vis.iter().position(|(_, s)| s.bottom() >= y).unwrap_or(vis.len().checked_sub(1)?);
        let (b, span) = vis[i];
        let dragged = self.ids.contains(&b.id);
        if dragged && y >= span.top() {
            return None;
        }
        let own = *self.bb.get(&b.id)?;
        let hit = |target: BlockId, place| Some(Hit { target, place, right });
        let inside = y >= own.top() && y <= own.bottom();
        match &b.kind {
            BlockKind::Grid if inside => {
                let cols: Vec<(&Block, Bounds<Pixels>)> = b.children.iter().filter_map(|c| Some((c, *self.bb.get(&c.id)?))).collect();
                let (col, cb) = cols
                    .iter()
                    .min_by(|a, b| dist_x(x, &a.1).total_cmp(&dist_x(x, &b.1)))
                    .copied()?;
                return self.level(&col.children, Some(cb.right()));
            }
            BlockKind::Callout { .. } | BlockKind::Quote if inside => {
                let kids = visible_with_gaps(&b.children, TOP);
                let first = kids.first().and_then(|(i, _)| self.span(&b.children[*i]));
                let last = kids.last().and_then(|(i, _)| self.span(&b.children[*i]));
                if let (Some(f), Some(l)) = (first, last)
                    && y >= f.top()
                    && y <= l.bottom()
                {
                    let inset = if matches!(b.kind, BlockKind::Quote) { 0. } else { 16. };
                    return self.level(&b.children, Some(own.right() - px(inset)));
                }
                return if y < own.center().y { self.before(&vis, i, right) } else { hit(b.id, DropPlace::After) };
            }
            _ => {}
        }
        if flattens(b) && y > own.bottom() {
            let r = self.level(&b.children, right)?;
            let last = visible_with_gaps(&b.children, TOP).last().map(|(i, _)| b.children[*i].id);
            if r.place == DropPlace::After
                && Some(r.target) == last
                && self.bb.get(&r.target).is_some_and(|t| x < t.left() - px(5.))
            {
                return hit(b.id, DropPlace::After);
            }
            return Some(r);
        }
        if y < own.center().y {
            return self.before(&vis, i, right);
        }
        if dragged {
            return None;
        }
        if flattens(b) || (Self::nestable(b) && x - own.left() > px(36.)) {
            return hit(b.id, DropPlace::FirstChild);
        }
        hit(b.id, DropPlace::After)
    }

    fn before(&self, vis: &[(&Block, Bounds<Pixels>)], i: usize, right: Option<Pixels>) -> Option<Hit> {
        let b = vis[i].0;
        let hit = |target: BlockId, place| Some(Hit { target, place, right });
        match i.checked_sub(1).map(|j| vis[j].0) {
            Some(prev) if !flattens(prev) => {
                if self.ids.contains(&prev.id) {
                    return if self.ids.contains(&b.id) { None } else { hit(b.id, DropPlace::Before) };
                }
                let left = self.bb.get(&prev.id)?.left();
                if Self::nestable(prev) && self.p.x - left > px(36.) {
                    hit(prev.id, DropPlace::FirstChild)
                } else {
                    hit(prev.id, DropPlace::After)
                }
            }
            _ if self.ids.contains(&b.id) => None,
            _ => hit(b.id, DropPlace::Before),
        }
    }
}

fn dist_x(x: Pixels, b: &Bounds<Pixels>) -> f32 {
    if x < b.left() {
        f32::from(b.left() - x)
    } else if x > b.right() {
        f32::from(x - b.right())
    } else {
        0.
    }
}

impl Editor {
    pub(super) fn is_dragged(&self, id: BlockId) -> bool {
        self.block_drag.as_ref().is_some_and(|d| d.started && d.ids.contains(&id))
    }

    pub(super) fn press_handle(&mut self, id: BlockId, at: Point<Pixels>) {
        if matches!(self.core.kind_of(id), None | Some(BlockKind::Grid | BlockKind::Column { .. })) {
            return;
        }
        let multi = self.core.block_sel_ids();
        let (ids, sel) = if multi.len() > 1 && multi.contains(&id) {
            (multi, self.core.block_sel)
        } else {
            let keep = self.core.block_sel;
            self.core.select_block(id);
            let ids = self.core.block_sel_ids();
            self.core.block_sel = keep;
            (ids, None)
        };
        let bb = self.block_bounds.borrow();
        let empty = HashSet::new();
        let w = Walk { bb: &bb, ids: &empty, p: at };
        let index = super::core::block_index(&self.core.doc);
        let union = ids_union(&w, &index, &ids);
        drop(bb);
        let size = union.map_or(size(px(0.), px(0.)), |b| b.size);
        let card = union.map_or(at, |b| point(b.left() - px(PAD), b.top()));
        let handle = self.handle_rect(id, false).map_or(point(px(-48. - PAD), px(0.)), |h| point(h.right() - px(42.), h.top()) - card);
        let run = self.run_of(&ids);
        let gap = match run {
            Some(Run { flow: Flow::Rows, at, end }) => [end, at].iter().find_map(|i| match self.items.get(*i) { Some(Item::Block { gap, .. }) => Some(*gap), _ => None }).unwrap_or(0.),
            Some(Run { flow: Flow::In(p), at, end }) => self.core.block(p).map_or(0., |p| {
                let gaps = visible_with_gaps(&p.children, TOP);
                gaps.iter().find(|(i, _)| *i >= end).or(gaps.iter().find(|(i, _)| *i == at)).map_or(0., |(_, g)| *g)
            }),
            None => 0.,
        };
        let pitch = f32::from(size.height) + gap;
        self.block_drag = Some(BlockDrag { ids, sel, from: at, at, started: false, drop: None, scrolled: None, size, grab: at - card, handle: (id, handle), active: None, from_run: run, pitch, land: None });
    }

    pub(super) fn block_drag_move(&mut self, at: Point<Pixels>, pressed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !pressed {
            return self.end_block_drag(None, window, cx);
        }
        let Some(d) = &mut self.block_drag else { return };
        d.at = at;
        if !d.started {
            let m = d.at - d.from;
            if f32::from(m.x).hypot(f32::from(m.y)) <= 2. {
                return;
            }
            d.started = true;
            self.dragging = false;
            if let Some(sel) = d.sel {
                self.core.block_sel = Some(sel);
            }
            self.menu = None;
            self.slash = None;
            self.toolbar_hidden = true;
        }
        self.update_block_drop();
        cx.notify();
    }

    pub(super) fn end_block_drag(&mut self, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.block_drag.take() else { return };
        if !d.started {
            return;
        }
        self.toolbar_hidden = false;
        let m = at.unwrap_or(d.at) - d.from;
        if f32::from(m.x).hypot(f32::from(m.y)) > 10.
            && let Some(drop) = d.drop
            && match drop.side {
                Some(before) => self.drop_beside(&d.ids, drop.target, before),
                None => self.core.move_blocks(&d.ids, drop.target, drop.place),
            }
        {
            self.core.clear_block_sel();
            let fx = self.drag_fx.get_mut();
            let slot = fx.slot.as_ref().filter(|(_, a)| a.to > 0.).map(|(s, _)| point(px(s.p[0]), px(s.p[1])))
                .or_else(|| fx.spacer.as_ref().and_then(|(_, r)| r.get()).map(|r| r.origin));
            fx.moves.clear();
            fx.slot = None;
            if let Some(slot) = slot.filter(|_| drop.side.is_none()) {
                let card = d.at - d.grab;
                let by = [f32::from(card.x - slot.x), f32::from(card.y - slot.y)];
                for id in &d.ids {
                    fx.moves.insert(*id, (Spring::from_to(by, [0.; 2]), fx.frame, true));
                }
            }
            self.drop_flash = Some((d.ids, Instant::now()));
            self.changed(window, cx);
        }
        cx.notify();
    }

    fn update_block_drop(&mut self) {
        let Some(d) = &self.block_drag else { return };
        if !d.started {
            return;
        }
        let card = d.at - d.grab;
        let p = point(card.x + px(PAD), card.y + d.size.height.min(px(CARD_MAX_H)) / 2.);
        let beside = self.find_drop(d.at, &d.ids).filter(|b| b.side.is_some());
        let slot = d.land.as_ref().and_then(|l| l.rect.or_else(|| self.drag_fx.borrow().spacer.as_ref().and_then(|(_, r)| r.get())));
        if beside.is_none() && d.drop.as_ref().is_some_and(|o| o.side.is_none()) && slot.is_some_and(|r| r.contains(&p)) {
            return;
        }
        let drop = beside.or_else(|| self.find_drop(p, &d.ids));
        let key = drop.as_ref().filter(|d| d.side.is_none()).map(|d| (d.target, d.place));
        let land = match (key, &d.land) {
            (Some(k), Some(l)) if l.key == k => Some(l.clone()),
            (Some((target, place)), _) => self.landing(target, place).map(|run| Land { key: (target, place), run, rect: None, grow: vec![], grown: vec![] }),
            _ => None,
        };
        let land = land.map(|mut l| {
            let spacer = matches!(l.run.flow, Flow::In(_)) && d.from_run.is_none_or(|f| f.flow != l.run.flow);
            l.rect = None;
            (l.grow, l.grown) = (vec![], vec![]);
            match (spacer, l.run.flow, &drop) {
                (true, Flow::In(p), _) => (l.grow, l.grown) = self.growth(p, d.pitch),
                (false, _, Some(drop)) => l.rect = Some(self.slot_rect(d, drop, l.run)),
                _ => {}
            }
            l
        });
        if let Some(d) = &mut self.block_drag {
            d.drop = drop;
            d.land = land;
        }
    }

    fn slot_rect(&self, d: &BlockDrag, drop: &BlockDrop, run: Run) -> Bounds<Pixels> {
        let h = d.size.height;
        let gap = px(d.pitch) - h;
        let l = drop.line;
        let left = l.left() + if drop.place == DropPlace::FirstChild { px(INDENT) } else { px(0.) };
        let above = if drop.place == DropPlace::Before { l.top() - gap } else { l.top() };
        let down = d.from_run.is_some_and(|f| f.flow == run.flow && run.at >= f.end);
        let top = if down { above - h } else { above + gap };
        Bounds { origin: point(left - px(PAD), top), size: size((l.right() - left).max(px(INDENT * 2.)) + px(2. * PAD), h) }
    }

    fn drag_box(&self, d: &BlockDrag) -> Size<Pixels> {
        let w = match &d.land {
            Some(Land { rect: Some(r), .. }) => Some(r.size.width),
            Some(_) => self.drag_fx.borrow().spacer.as_ref().and_then(|(_, r)| r.get()).map(|r| r.size.width),
            None => None,
        };
        size(w.unwrap_or(d.size.width + px(2. * PAD)), d.size.height)
    }

    fn place_of(&self, id: BlockId) -> Option<(Flow, usize)> {
        let path = self.core.path(id)?;
        if let Some(rows) = row_path(&path) {
            let ix = rows_before(&self.items, &rows);
            if matches!(self.items.get(ix), Some(Item::Block { path, .. }) if *path == rows) {
                return Some((Flow::Rows, ix));
            }
        }
        let Seg::Child(i) = *path.last()? else { return None };
        Some((Flow::In(self.core.parent_of(id)?.id), i))
    }

    fn run_of(&self, ids: &[BlockId]) -> Option<Run> {
        let places: Vec<(Flow, usize)> = ids.iter().map(|id| self.place_of(*id)).collect::<Option<_>>()?;
        let (flow, at) = *places.first()?;
        if places.iter().any(|(f, _)| *f != flow) {
            return None;
        }
        let end = match flow {
            Flow::Rows => rows_after(&self.items, &row_path(&self.core.path(*ids.last()?)?)?),
            Flow::In(_) => places.last()?.1 + 1,
        };
        Some(Run { flow, at, end })
    }

    fn landing(&self, target: BlockId, place: DropPlace) -> Option<Run> {
        let (flow, i) = self.place_of(target)?;
        let at = match (flow, place) {
            (Flow::Rows, DropPlace::FirstChild) if self.core.kind_of(target)?.nests() => i + 1,
            (_, DropPlace::FirstChild) => return Some(Run { flow: Flow::In(target), at: 0, end: 0 }),
            (Flow::Rows, DropPlace::After) => rows_after(&self.items, &row_path(&self.core.path(target)?)?),
            (_, DropPlace::After) => i + 1,
            (_, DropPlace::Before) => i,
        };
        Some(Run { flow, at, end: at })
    }

    fn growth(&self, p: BlockId, h: f32) -> (Vec<(Flow, usize, f32)>, Vec<(BlockId, f32)>) {
        let (mut grow, mut grown) = (vec![], vec![(p, h)]);
        let (mut cur, mut g) = (p, h);
        let bb = self.block_bounds.borrow();
        while let Some((flow, i)) = self.place_of(cur) {
            if let Flow::In(grid) = flow
                && let Some(gb) = self.core.block(grid).filter(|b| matches!(b.kind, BlockKind::Grid))
            {
                let reach = |c: &Block| visible_with_gaps(&c.children, TOP).last().and_then(|(k, _)| bb.get(&c.children[*k].id)).map(|b| f32::from(b.bottom()));
                let cols: Vec<_> = gb.children.iter().filter_map(|c| Some((c.id, bb.get(&c.id)?.left(), reach(c)?))).collect();
                let side = cols.windows(2).all(|w| w[0].1 != w[1].1);
                if side && let Some(&(_, _, mine)) = cols.iter().find(|c| c.0 == cur) {
                    let tallest = cols.iter().map(|c| c.2).fold(f32::MIN, f32::max);
                    g = (mine + g - tallest).max(0.);
                }
                grown.retain(|(id, _)| *id != cur);
                grown.extend(gb.children.iter().map(|c| (c.id, g)));
                grown.push((grid, g));
                cur = grid;
                continue;
            }
            grow.push((flow, i, g));
            let Flow::In(up) = flow else { break };
            grown.push((up, g));
            cur = up;
        }
        (grow, grown)
    }

    fn room(&self, flow: Flow, ix: usize) -> (f32, f32) {
        let Some(d) = self.block_drag.as_ref().filter(|d| d.started) else { return (0., 0.) };
        let Some(land) = &d.land else { return (0., 0.) };
        let (h, l) = (d.pitch, land.run);
        let (mut want, mut laid) = (0., 0.);
        match d.from_run {
            Some(f) if f.flow == flow && l.flow == flow => {
                if l.at >= f.end && ix >= f.end && ix < l.at {
                    want = -h;
                } else if l.at <= f.at && ix >= l.at && ix < f.at {
                    want = h;
                }
            }
            f => {
                if f.is_some_and(|f| f.flow == flow && flow == Flow::Rows && ix >= f.end) {
                    want -= h;
                }
                if l.flow == flow && ix >= l.at {
                    want += h;
                    if land.rect.is_none() {
                        laid += h;
                    }
                }
            }
        }
        for &(gf, gi, g) in &land.grow {
            if gf == flow && ix > gi {
                want += g;
                laid += g;
            }
        }
        (want, laid)
    }

    pub(super) fn gliding(&self, id: BlockId) -> bool {
        self.drag_fx.borrow().moves.get(&id).is_some_and(|m| m.2)
    }

    pub(super) fn drawn_shift(&self, flow: Flow, ix: usize, id: BlockId) -> Option<((f32, f32), f32)> {
        let dragging = self.block_drag.as_ref().is_some_and(|d| d.started);
        let mut fx = self.drag_fx.borrow_mut();
        let fx = &mut *fx;
        if fx.moves.is_empty() && !dragging {
            return None;
        }
        let (want, laid) = self.room(flow, ix);
        let (frame, dt) = (fx.frame, fx.dt);
        if !dragging && !fx.moves.contains_key(&id) {
            return None;
        }
        let m = fx.moves.entry(id).or_insert((Spring::new([0., want]), frame, false));
        if !m.2 {
            m.0.target = [0., want];
            if m.1 + 1 < frame {
                m.0 = Spring::new([0., want]);
            }
        }
        let mut moving = false;
        if m.1 != frame {
            m.1 = frame;
            moving = m.0.step(dt);
        }
        let p = m.0.p;
        fx.moving |= moving;
        (p != [0.; 2] || laid != 0.).then_some(((p[0], p[1]), if m.2 { 0. } else { laid }))
    }

    pub(super) fn drag_slot_at(&self, flow: Flow) -> Option<usize> {
        let l = self.block_drag.as_ref().filter(|d| d.started)?.land.as_ref()?;
        (l.run.flow == flow && l.rect.is_none()).then_some(l.run.at)
    }

    pub(super) fn slot_el(&self) -> AnyElement {
        let Some(d) = self.block_drag.as_ref() else { return div().into_any_element() };
        let mut fx = self.drag_fx.borrow_mut();
        let (a, at) = fx.spacer.get_or_insert_with(|| (QUICK.from(0., 1.), Rc::new(Cell::new(None)))).clone();
        let h = d.size.height;
        div()
            .pt(px(d.pitch) - h)
            .child(
                div().h(h).relative().child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(-PAD))
                        .right(px(-PAD))
                        .rounded(px(crate::sidebar::ROW_R))
                        .bg(crate::theme::Theme::sidebar_drop_slot().opacity(a.unit()))
                        .child(canvas(move |b, _, _| at.set(Some(b)), |_, _, _, _| {}).size_full()),
                ),
            )
            .into_any_element()
    }

    pub(super) fn tick_drag_fx(&mut self, window: &mut Window) {
        let started = self.block_drag.as_ref().filter(|d| d.started);
        let target = started.and_then(|d| match &d.land {
            Some(l) => l.rect,
            None if d.drop.is_none() => {
                let bb = self.block_bounds.borrow();
                let w = Walk { bb: &bb, ids: &HashSet::new(), p: d.at };
                let index: rustc_hash::FxHashMap<BlockId, &Block> = d.ids.iter().filter_map(|id| Some((*id, self.core.block(*id)?))).collect();
                ids_union(&w, &index, &d.ids).map(|b| Bounds { origin: point(b.left() - px(PAD), b.top()), size: size(b.size.width + px(2. * PAD), b.size.height) })
            }
            None => None,
        });
        let spacer = started.and_then(|d| d.land.as_ref()).is_some_and(|l| l.rect.is_none());
        let anchor = started.and_then(|d| d.drop.as_ref().map(|x| x.target).or(d.ids.first().copied()))
            .and_then(|id| Some((id, self.block_bounds.borrow().get(&id)?.top())));
        let fx = self.drag_fx.get_mut();
        let now = Instant::now();
        fx.dt = fx.last.replace(now).map_or(1. / 120., |l| now.duration_since(l).as_secs_f32().min(0.032));
        fx.frame += 1;
        let frame = fx.frame;
        let dt = fx.dt;
        if let (Some((id, top)), Some((was, then)), Some((s, _))) = (anchor, fx.anchor, &mut fx.slot)
            && id == was
        {
            s.p[1] += f32::from(top - then);
        }
        fx.anchor = anchor;
        let t = target.map(|r| [f32::from(r.left()), f32::from(r.top()), f32::from(r.size.width), f32::from(r.size.height)]);
        match (t, &mut fx.slot) {
            (Some(t), Some((s, a))) => {
                if a.p < 0.02 {
                    *s = Spring::new(t);
                }
                if t.iter().zip(s.target).any(|(a, b)| (a - b).abs() >= 1.) {
                    s.target = t;
                }
                a.to = 1.;
            }
            (Some(t), None) => fx.slot = Some((Spring::new(t), QUICK.from(0., 1.))),
            (None, Some((_, a))) => a.to = 0.,
            (None, None) => {}
        }
        let mut moving = std::mem::take(&mut fx.moving);
        if let Some((s, a)) = &mut fx.slot {
            let m = s.step(dt) | a.step(dt);
            moving |= m;
            if !m && a.to == 0. {
                fx.slot = None;
            }
        }
        if !spacer {
            fx.spacer = None;
        } else if let Some((a, _)) = &mut fx.spacer {
            moving |= a.step(dt);
        }
        let dragging = started.is_some();
        fx.moves.retain(|_, (s, seen, _)| *seen + 1 >= frame && (dragging || s.p != [0.; 2] || s.v != [0.; 2]));
        moving |= fx.moves.values().any(|(s, _, _)| s.p != s.target || s.v != [0.; 2]);
        if moving {
            window.request_animation_frame();
        } else if !dragging {
            fx.last = None;
        }
    }

    pub(super) fn drag_fx_live(&self) -> bool {
        self.block_drag.as_ref().is_some_and(|d| d.started) || !self.drag_fx.borrow().moves.is_empty()
    }

    pub(super) fn drag_fx_moving(&self) -> bool {
        self.drag_fx.borrow().moving
    }

    pub(super) fn file_drop_at(&self, p: Point<Pixels>) -> Option<(BlockId, DropPlace, Bounds<Pixels>)> {
        self.find_drop(p, &[]).map(|d| (d.target, d.place, d.line))
    }

    fn find_drop(&self, p: Point<Pixels>, ids: &[BlockId]) -> Option<BlockDrop> {
        if !self.list.viewport_bounds().contains(&p) {
            return None;
        }
        if let [image] = ids
            && matches!(self.core.kind_of(*image), Some(BlockKind::Image { .. }))
            && let Some((target, left, line)) = self.picture_side_at_for(p, Some(*image))
        {
            return Some(BlockDrop { target, place: DropPlace::After, side: Some(left), line, area: None });
        }
        if !ids.is_empty() && let Some(d) = self.side_drop(p, ids) {
            return Some(d);
        }
        let laid = self.block_bounds.borrow();
        let grown = self.block_drag.as_ref().and_then(|d| d.land.as_ref()).map_or(&[][..], |l| &l.grown);
        let mut was;
        let bb = if grown.is_empty() {
            &*laid
        } else {
            was = laid.clone();
            for (id, g) in grown {
                if let Some(b) = was.get_mut(id) {
                    b.size.height -= px(*g);
                }
            }
            &was
        };
        let set: HashSet<BlockId> = ids.iter().copied().collect();
        let w = Walk { bb, ids: &set, p };
        let blocks = &self.core.doc.blocks;
        let top = self.rendered_top.get().map_or(0..blocks.len(), |(a, z)| {
            let z = (z + 2).min(blocks.len());
            a.saturating_sub(1).min(z)..z
        });
        let hit = w.level(&blocks[top], None)?;
        let core = &self.core;
        let parent = match hit.place {
            DropPlace::FirstChild => Some(hit.target),
            _ => core.parent_of(hit.target).map(|b| b.id),
        };
        let chain: Vec<&Block> = match parent {
            Some(par) => {
                let path = core.path(par)?;
                (1..=path.len()).filter_map(|n| block_at(&core.doc.blocks, &path[..n])).collect()
            }
            None => vec![],
        };
        if chain.len() + 1 > MAX_DEPTH {
            return None;
        }
        let in_quote = chain.iter().any(|b| matches!(b.kind, BlockKind::Quote));
        let in_callout = chain.iter().any(|b| matches!(b.kind, BlockKind::Callout { .. }));
        for id in ids {
            let ok = match core.kind_of(*id)? {
                BlockKind::Grid => chain.is_empty(),
                BlockKind::Quote => !in_quote,
                BlockKind::Callout { .. } | BlockKind::Table(_) => !in_quote && !in_callout,
                _ => true,
            };
            if !ok {
                return None;
            }
        }

        let t = core.block(hit.target)?;
        let own = *bb.get(&hit.target)?;
        let span = w.span(t)?;
        let right = hit.right.unwrap_or(own.right());
        let top = match hit.place {
            DropPlace::Before => own.top(),
            DropPlace::After => span.bottom(),
            DropPlace::FirstChild => own.bottom(),
        };
        let line = Bounds::from_corners(point(own.left(), top), point(right.max(own.left() + px(INDENT * 2.)), top + px(2.)));
        let area = chain
            .last()
            .filter(|b| !matches!(b.kind, BlockKind::Column { .. } | BlockKind::Callout { .. } | BlockKind::Grid))
            .and_then(|b| Some((b.id, w.span(b)?)));
        Some(BlockDrop { target: hit.target, place: hit.place, side: None, line, area })
    }

    fn side_drop(&self, p: Point<Pixels>, ids: &[BlockId]) -> Option<BlockDrop> {
        let bb = self.block_bounds.borrow();
        let blocks = &self.core.doc.blocks;
        let top = self.rendered_top.get().map_or(0..blocks.len(), |(a, z)| {
            let z = (z + 2).min(blocks.len());
            a.saturating_sub(1).min(z)..z
        });
        let all_images = !ids.is_empty() && ids.iter().all(|&id| matches!(self.core.kind_of(id), Some(BlockKind::Image { .. })));
        let in_columns = |b: &'_ Block| b.children.iter().flat_map(|c| c.children.iter().map(|b| b.id)).collect::<Vec<_>>();
        let candidates = blocks[top].iter().flat_map(|b| match b.kind {
            BlockKind::Grid => in_columns(b),
            _ => vec![b.id],
        });
        for target in candidates {
            if ids.contains(&target) { continue; }
            let Some(own) = bb.get(&target) else { continue };
            let target_is_image = matches!(self.core.kind_of(target), Some(BlockKind::Image { .. }));
            let image_pair = all_images && target_is_image;
            if image_pair {
                let cur_cols = self.image_row_column_count(target);
                let dragged_in_same_row = self.core.parent_of(target).and_then(|c| self.core.parent_of(c.id)).is_some_and(|g| {
                    ids.iter().all(|&id| self.core.parent_of(id).and_then(|c| self.core.parent_of(c.id)).is_some_and(|dg| dg.id == g.id))
                });
                if !dragged_in_same_row && cur_cols + ids.len() > MAX_IMAGE_ROW_COLS {
                    continue;
                }
            }
            let (w, h) = (f32::from(own.size.width), f32::from(own.size.height));
            let edge = px(if image_pair { (w * 0.24).clamp(24., 110.) } else { (w * 0.12).clamp(24., 96.) });
            let inset = if h > 48. { own.size.height * 0.2 } else { px(0.) };
            let y = p.y >= own.top() + inset && p.y <= own.bottom() - inset;
            if !y { continue; }
            let left_hit = image_pair && p.x >= own.left() - px(24.) && p.x <= own.left() + edge;
            let right_hit = p.x >= own.right() - edge && p.x <= own.right() + px(32.);
            if !(left_hit || right_hit) || !self.core.can_move_beside(ids, target) { continue; }
            let before = left_hit;
            let x = if before { own.left() - px(4.) } else { own.right() + px(2.) };
            let line = Bounds::from_corners(point(x, own.top()), point(x + px(2.), own.bottom()));
            return Some(BlockDrop { target, place: DropPlace::After, side: Some(before), line, area: None });
        }
        None
    }

    fn drop_beside(&mut self, ids: &[BlockId], target: BlockId, before: bool) -> bool {
        let all_images = !ids.is_empty()
            && ids.iter().all(|&id| matches!(self.core.kind_of(id), Some(BlockKind::Image { .. })))
            && matches!(self.core.kind_of(target), Some(BlockKind::Image { .. }));
        if all_images {
            let same_row = self
                .core
                .parent_of(target)
                .and_then(|c| self.core.parent_of(c.id))
                .is_some_and(|g| {
                    ids.iter().all(|&id| {
                        self.core
                            .parent_of(id)
                            .and_then(|c| self.core.parent_of(c.id))
                            .is_some_and(|dg| dg.id == g.id)
                    })
                });
            if !same_row && self.image_row_column_count(target) + ids.len() > MAX_IMAGE_ROW_COLS {
                return false;
            }
            if let [dragged] = ids {
                if pair_image_drop_in_core(&mut self.core, *dragged, target, before) {
                    return true;
                }
            } else {
                let mut anchor = target;
                let mut cur_before = before;
                let mut moved_any = false;
                for &dragged in ids {
                    if pair_image_drop_in_core(&mut self.core, dragged, anchor, cur_before) {
                        anchor = dragged;
                        cur_before = false;
                        moved_any = true;
                    }
                }
                if moved_any {
                    return true;
                }
            }
        }
        self.core.move_beside(ids, target, before)
    }

    pub(super) fn block_autoscroll(&mut self, window: &mut Window) {
        let active = window.is_window_active();
        if let Some(d) = &mut self.block_drag
            && *d.active.get_or_insert(active)
            && !active
        {
            self.block_drag = None;
            self.toolbar_hidden = false;
            return;
        }
        self.update_block_drop();
        let v = self.list.viewport_bounds();
        let Some(d) = &mut self.block_drag else { return };
        let dir = if !d.started {
            0.
        } else if d.at.y < v.top() + px(20.) {
            -1.
        } else if d.at.y > v.bottom() - px(20.) {
            1.
        } else {
            0.
        };
        if dir == 0. {
            d.scrolled = None;
            return;
        }
        let now = Instant::now();
        let dt = d.scrolled.map_or(0., |t| (now - t).as_secs_f32().min(0.05));
        d.scrolled = Some(now);
        self.list.scroll_by(px(dir * 600. * dt));
        window.request_animation_frame();
    }

    pub(super) fn drop_flash_el(&self, id: BlockId) -> Option<Div> {
        let (ids, t0) = self.drop_flash.as_ref()?;
        if !ids.contains(&id) {
            return None;
        }
        let k = t0.elapsed().as_secs_f32() / FLASH.as_secs_f32();
        let a = if k < 0.2 { k / 0.2 } else if k < 0.8 { 1. } else { ((1. - k) / 0.2).max(0.) };
        Some(div().absolute().inset_0().rounded(px(3.)).bg(Theme::block_selected().opacity(a)))
    }

    pub(super) fn tick_drop_flash(&mut self, window: &mut Window) {
        if let Some((_, t0)) = &self.drop_flash {
            if t0.elapsed() >= FLASH {
                self.drop_flash = None;
            }
            window.request_animation_frame();
        }
    }

    pub(super) fn block_drag_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.block_drag.as_ref().filter(|d| d.started)?;
        let o = self.content_origin.get();
        let mut layer = div().id("block-drag-overlay").absolute().inset_0().occlude().cursor(CursorStyle::ClosedHand);
        let rect = |b: Bounds<Pixels>| div().absolute().left(b.left() - o.x).top(b.top() - o.y).w(b.size.width).h(b.size.height);
        if let Some((id, a)) = d.drop.as_ref().and_then(|drop| drop.area) {
            let (t, b) = self.painted_span(id);
            let mut a = Bounds::from_corners(point(a.left(), a.top() + px(t)), point(a.right(), a.bottom() + px(b)));
            if let Some(r) = d.land.as_ref().and_then(|l| l.rect) {
                a = a.union(&r);
            }
            layer = layer.child(rect(a).rounded(px(3.)).bg(Theme::primary().opacity(25. / 255.)));
        }
        let line = d.drop.as_ref().filter(|drop| drop.side.is_some()).map(|drop| rect(drop.line).rounded(px(1.)).bg(Theme::primary()));
        if let Some((s, a)) = &self.drag_fx.borrow().slot {
            let [x, y, w, h] = s.p;
            layer = layer.child(
                rect(Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) })
                    .rounded(px(crate::sidebar::ROW_R))
                    .bg(crate::theme::Theme::sidebar_drop_slot().opacity(a.unit())),
            );
        }
        let card = d.at - d.grab - o;
        Some(deferred(layer.child(self.drag_ghost(d, cx)?.left(card.x).top(card.y)).children(line)).with_priority(4).into_any_element())
    }

    fn painted_span(&self, id: BlockId) -> (f32, f32) {
        let Some((flow, ix)) = self.place_of(id) else { return (0., 0.) };
        let grown = self.block_drag.as_ref().and_then(|d| d.land.as_ref()).and_then(|l| l.grown.iter().find(|g| g.0 == id)).map_or(0., |g| g.1);
        let last = match flow {
            Flow::Rows => self.core.path(id).and_then(|p| row_path(&p)).map_or(ix, |p| rows_after(&self.items, &p).saturating_sub(1).max(ix)),
            Flow::In(_) => ix,
        };
        (self.room(flow, ix).0, self.room(flow, last).0 + grown)
    }

    fn drag_ghost(&self, d: &BlockDrag, cx: &mut Context<Self>) -> Option<Div> {
        let b = self.drag_box(d);
        let w = f32::from(b.width) - 2. * PAD;
        if d.size.width <= px(0.) {
            return None;
        }
        let r = R {
            ed: self,
            units: Rc::new(vec![]),
            eqnos: self.frame.eqnos.clone(),
            focused: false,
            selected: Rc::new(HashSet::new()),
            targets: RefCell::new(vec![]),
            flat: None,
            cache: Rc::new(RefCell::new(HashMap::new())),
            bounds: Rc::new(RefCell::new(HashMap::new())),
            ghost: true,
        };
        let core = &self.core;
        let mut col = div().flex().flex_col().pl(px(PAD)).w(b.width);
        let mut prev_mb: Option<f32> = None;
        for id in &d.ids {
            let Some(path) = core.path(*id) else { continue };
            let Some((list, ix)) = siblings_at(&core.doc.blocks, &path) else { continue };
            let b = &list[ix];
            let depth = path.len() - 1;
            let env = Env { depth, root: depth == 0, width: w, ..TOP };
            let (mt, mb) = margins(b, env);
            col = col.child(div().w(px(w)).mt(px(prev_mb.map_or(0., |p| p.max(mt)))).child(r.block(b, list, ix, env, cx)));
            prev_mb = Some(mb);
        }
        let h = b.height.min(px(CARD_MAX_H));
        let card = div()
            .absolute()
            .size_full()
            .overflow_hidden()
            .rounded(px(crate::sidebar::ROW_R))
            .bg(crate::theme::raised(Theme::bg_body()))
            .shadow(crate::design::shadow::toast())
            .child(col);
        let (id, at) = d.handle;
        Some(
            div()
                .absolute()
                .w(b.width)
                .h(h)
                .child(card)
                .children(self.handle_face(id).map(|f| div().absolute().left(at.x).top(at.y).child(f))),
        )
    }
}

fn ids_union(w: &Walk, index: &rustc_hash::FxHashMap<BlockId, &Block>, ids: &[BlockId]) -> Option<Bounds<Pixels>> {
    ids.iter().filter_map(|id| w.span(index.get(id)?)).reduce(|a, b| a.union(&b))
}

impl R<'_> {
    pub(super) fn ghost_table(&self, b: &Block, t: &Table, avail: f32, cx: &mut Context<Editor>) -> AnyElement {
        let env = Env { cell: true, root: false, ..TOP };
        let widths = self.ed.table_widths(b.id, t, avail);
        let n = widths.len();
        let mut grid = div().grid().grid_col_widths(widths.clone()).w(px(widths.iter().sum()));
        for (r, c, cell) in t.cells() {
            let (rs, cs) = (cell.rowspan.max(1) as usize, cell.colspan.max(1) as usize);
            let header = r < t.header_rows || (t.header_col && c == 0);
            let bg = cell.bg.as_ref().and_then(|x| theme::block_bg(&x.0)).or(header.then(Theme::table_header)).map(crate::theme::glass_surface_fill);
            grid = grid.child(
                div()
                    .row_start(r as i16 + 1)
                    .row_end((r + rs) as i16 + 1)
                    .col_start(c as i16 + 1)
                    .col_end((c + cs) as i16 + 1)
                    .w(px(widths[c..(c + cs).min(n)].iter().sum()))
                    .p(px(8.))
                    .pb(px(9.))
                    .when(r == 0, |d| d.border_t_1())
                    .when(c == 0, |d| d.border_l_1())
                    .border_r_1()
                    .border_b_1()
                    .border_color(Theme::line_border())
                    .when_some(bg, |d, c| d.bg(c))
                    .child(self.blocks(&cell.blocks, env, cx)),
            );
        }
        div().child(grid).into_any_element()
    }
}

pub(crate) fn unwrap_image_row_if_single(blocks: &mut [Block], grid_id: BlockId) -> bool {
    for b in blocks.iter_mut() {
        if b.id == grid_id && matches!(b.kind, BlockKind::Grid) {
            let mut imgs: Vec<Block> = b
                .children
                .iter()
                .filter(|c| matches!(c.kind, BlockKind::Column { .. }))
                .flat_map(|c| c.children.iter().cloned())
                .collect();
            if imgs.len() == 1 && matches!(imgs[0].kind, BlockKind::Image { .. }) {
                *b = imgs.remove(0);
                return true;
            }
            return false;
        }
        if unwrap_image_row_if_single(&mut b.children, grid_id) {
            return true;
        }
    }
    false
}

fn take_image_block(blocks: &mut Vec<Block>, id: BlockId) -> Option<(Block, Option<BlockId>)> {
    if let Some(ix) = blocks.iter().position(|b| b.id == id && matches!(b.kind, BlockKind::Image { .. })) {
        return Some((blocks.remove(ix), None));
    }
    for b in blocks.iter_mut() {
        if b.as_image_row().is_some() {
            for col_ix in 0..b.children.len() {
                if let Some(img_ix) = b.children[col_ix]
                    .children
                    .iter()
                    .position(|c| c.id == id && matches!(c.kind, BlockKind::Image { .. }))
                {
                    let img = b.children[col_ix].children.remove(img_ix);
                    if b.children[col_ix].children.is_empty() {
                        b.children.remove(col_ix);
                    }
                    let count = b.children.len();
                    if count > 0 {
                        let eq = 1. / count as f32;
                        for col in &mut b.children {
                            if let BlockKind::Column { ratio } = &mut col.kind {
                                *ratio = eq;
                            }
                        }
                    }
                    return Some((img, Some(b.id)));
                }
            }
        } else if let Some(found) = take_image_block(&mut b.children, id) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn extract_image_from_row(blocks: &mut Vec<Block>, image_id: BlockId) -> bool {
    if let Some(grid_ix) = blocks.iter().position(|b| {
        b.as_image_row().is_some()
            && b.children.iter().any(|c| c.children.iter().any(|img| img.id == image_id && matches!(img.kind, BlockKind::Image { .. })))
    }) {
        let grid_id = blocks[grid_ix].id;
        let Some((img, _)) = take_image_block(blocks, image_id) else {
            return false;
        };
        unwrap_image_row_if_single(blocks, grid_id);
        let insert_at = (grid_ix + 1).min(blocks.len());
        blocks.insert(insert_at, img);
        return true;
    }
    for b in blocks.iter_mut() {
        if b.as_image_row().is_none() && extract_image_from_row(&mut b.children, image_id) {
            return true;
        }
    }
    false
}

fn target_image_capacity(blocks: &[Block], dragged_id: BlockId, target_id: BlockId) -> Option<bool> {
    for b in blocks {
        if b.id == target_id && matches!(b.kind, BlockKind::Image { .. }) {
            return Some(true);
        }
        if b.as_image_row().is_some()
            && b.children.iter().any(|c| c.children.iter().any(|img| img.id == target_id && matches!(img.kind, BlockKind::Image { .. })))
        {
            let same_grid = b.children.iter().any(|c| c.children.iter().any(|img| img.id == dragged_id));
            return Some(same_grid || b.children.len() < MAX_IMAGE_ROW_COLS);
        }
        if b.as_image_row().is_none()
            && let Some(ok) = target_image_capacity(&b.children, dragged_id, target_id)
        {
            return Some(ok);
        }
    }
    None
}

fn insert_paired_image(blocks: &mut Vec<Block>, dragged: &mut Option<Block>, target_id: BlockId, before: bool) -> bool {
    for i in 0..blocks.len() {
        if blocks[i].id == target_id && matches!(blocks[i].kind, BlockKind::Image { .. }) {
            let Some(dragged_blk) = dragged.take() else { return false };
            let target_blk = blocks.remove(i);
            let pair = if before { vec![dragged_blk, target_blk] } else { vec![target_blk, dragged_blk] };
            let items: Vec<ImageItem> = pair.iter().filter_map(ImageItem::from_block).collect();
            let mut grid = Block::image_row(ImageRow::new(items, vec![0.5, 0.5]).unwrap());
            for (col, orig) in grid.children.iter_mut().zip(pair) {
                col.children[0].id = orig.id;
            }
            blocks.insert(i, grid);
            return true;
        }
        if blocks[i].as_image_row().is_some()
            && let Some(ci) = blocks[i].children.iter().position(|c| c.children.iter().any(|img| img.id == target_id))
        {
            let at = ci + usize::from(!before);
            let n = blocks[i].children.len() + 1;
            if n > MAX_IMAGE_ROW_COLS {
                return false;
            }
            let Some(dragged_blk) = dragged.take() else { return false };
            let eq = 1. / n as f32;
            let new_col = Block::new(BlockKind::Column { ratio: eq }, RichText::default()).with_children(vec![dragged_blk]);
            let pos = at.min(blocks[i].children.len());
            blocks[i].children.insert(pos, new_col);
            for col in &mut blocks[i].children {
                if let BlockKind::Column { ratio } = &mut col.kind {
                    *ratio = eq;
                }
            }
            return true;
        }
        if blocks[i].as_image_row().is_none()
            && insert_paired_image(&mut blocks[i].children, dragged, target_id, before)
        {
            return true;
        }
    }
    false
}

pub(crate) fn try_pair_image_drop(blocks: &mut Vec<Block>, dragged_id: BlockId, target_id: BlockId, before: bool) -> bool {
    if dragged_id == target_id {
        return false;
    }
    if target_image_capacity(blocks, dragged_id, target_id) != Some(true) {
        return false;
    }
    let Some((dragged, from_grid)) = take_image_block(blocks, dragged_id) else {
        return false;
    };
    if let Some(gid) = from_grid {
        unwrap_image_row_if_single(blocks, gid);
    }
    let mut slot = Some(dragged);
    if insert_paired_image(blocks, &mut slot, target_id, before) {
        return true;
    }
    if let Some(leftover) = slot {
        blocks.push(leftover);
    }
    false
}

pub(crate) fn pair_image_drop_in_core(
    core: &mut super::core::Core,
    dragged_id: BlockId,
    target_id: BlockId,
    before: bool,
) -> bool {
    let mut next = core.doc.blocks.clone();
    if !try_pair_image_drop(&mut next, dragged_id, target_id, before) {
        return false;
    }
    core.checkpoint(super::core::EditKind::Other);
    core.break_coalescing();
    core.doc.blocks = next;
    core.clear_block_sel();
    core.cell_sel = None;
    core.sel = super::core::Selection::caret(super::core::Pos::new(dragged_id, 0));
    core.fix_selection();
    true
}

pub(crate) fn detach_image_from_row_in_core(
    core: &mut super::core::Core,
    image_id: BlockId,
) -> bool {
    let mut next = core.doc.blocks.clone();
    if !extract_image_from_row(&mut next, image_id) {
        return false;
    }
    core.checkpoint(super::core::EditKind::Other);
    core.break_coalescing();
    core.doc.blocks = next;
    core.clear_block_sel();
    core.cell_sel = None;
    core.sel = super::core::Selection::caret(super::core::Pos::new(image_id, 0));
    core.fix_selection();
    true
}

#[cfg(test)]
mod tests {
    use super::{Item, Seg, extract_image_from_row, row_path, rows_after, rows_before, try_pair_image_drop};
    use crate::model::{Block, BlockKind, ImageItem, MAX_IMAGE_ROW_COLS};

    fn img_blk(src: &str) -> Block {
        ImageItem::new(src).into_block()
    }

    #[test]
    fn rows_are_found_by_their_paths_in_document_order() {
        let row = |p: &[usize]| Item::Block { path: p.to_vec(), gap: 0. };
        let items = vec![Item::Header, row(&[0]), row(&[1]), row(&[1, 0]), row(&[1, 0, 0]), row(&[1, 1]), row(&[2]), Item::Below];
        assert_eq!(rows_before(&items, &[1]), 2);
        assert_eq!(rows_before(&items, &[1, 1]), 5);
        assert_eq!(rows_after(&items, &[1]), 6);
        assert_eq!(rows_after(&items, &[1, 0]), 5);
        assert_eq!(rows_after(&items, &[2]), 7);
        assert_eq!(rows_before(&items, &[3]), 7);
        assert_eq!(row_path(&[Seg::Child(1), Seg::Child(0)]), Some(vec![1, 0]));
        assert_eq!(row_path(&[Seg::Child(1), Seg::Cell(0, 0, 0)]), None);
    }

    #[test]
    fn pair_image_drop_caps_at_five_columns_and_unwraps_on_extract() {
        let mut blocks: Vec<Block> = (1..=6).map(|i| img_blk(&format!("{i}.png"))).collect();
        let ids: Vec<_> = blocks.iter().map(|b| b.id).collect();

        assert!(try_pair_image_drop(&mut blocks, ids[1], ids[0], false));
        assert_eq!(blocks.len(), 5);
        let row = blocks[0].as_image_row().expect("paired into image row");
        assert_eq!(row.items.iter().map(|i| i.src.as_str()).collect::<Vec<_>>(), vec!["1.png", "2.png"]);

        assert!(try_pair_image_drop(&mut blocks, ids[2], ids[0], true));
        let row = blocks[0].as_image_row().unwrap();
        assert_eq!(row.items.iter().map(|i| i.src.as_str()).collect::<Vec<_>>(), vec!["3.png", "1.png", "2.png"]);

        assert!(try_pair_image_drop(&mut blocks, ids[3], ids[1], false));
        assert!(try_pair_image_drop(&mut blocks, ids[4], ids[3], false));
        let row5 = blocks[0].as_image_row().unwrap();
        assert_eq!(row5.items.len(), MAX_IMAGE_ROW_COLS);

        assert!(!try_pair_image_drop(&mut blocks, ids[5], ids[4], false));
        assert_eq!(blocks[0].as_image_row().unwrap().items.len(), MAX_IMAGE_ROW_COLS);

        let mut pair = vec![img_blk("a.png"), img_blk("b.png")];
        let (a_id, b_id) = (pair[0].id, pair[1].id);
        assert!(try_pair_image_drop(&mut pair, b_id, a_id, false));
        assert_eq!(pair.len(), 1);
        assert!(pair[0].as_image_row().is_some());

        assert!(extract_image_from_row(&mut pair, b_id));
        assert_eq!(pair.len(), 2);
        assert!(matches!(&pair[0].kind, BlockKind::Image { src, .. } if src == "a.png"));
        assert!(matches!(&pair[1].kind, BlockKind::Image { src, .. } if src == "b.png"));
    }

    #[test]
    fn image_row_pair_resize_detach_and_unwrap_use_single_undo_steps() {
        use super::{detach_image_from_row_in_core, pair_image_drop_in_core};
        use crate::editor::core::Core;
        use crate::editor::grid::clamp_column_drag;
        use crate::model::{Document, MIN_IMAGE_ROW_RATIO};

        let blocks: Vec<Block> = (1..=6).map(|i| img_blk(&format!("pic{i}.png"))).collect();
        let ids: Vec<_> = blocks.iter().map(|b| b.id).collect();
        let mut core = Core::new(Document { blocks, ..Default::default() });

        assert!(pair_image_drop_in_core(&mut core, ids[1], ids[0], false));
        assert_eq!(core.doc.blocks.len(), 5);
        let grid_id = core.doc.blocks[0].id;
        assert_eq!(core.doc.blocks[0].as_image_row().unwrap().items.len(), 2);

        assert!(core.undo());
        assert_eq!(core.doc.blocks.len(), 6);
        assert!(core.doc.blocks[0].as_image_row().is_none());

        assert!(core.redo());
        assert_eq!(core.doc.blocks.len(), 5);
        let resized = clamp_column_drag(&[0.5, 0.5], 0, -0.49, MIN_IMAGE_ROW_RATIO).unwrap();
        assert!((resized[0] - MIN_IMAGE_ROW_RATIO).abs() < 1e-5);
        assert!((resized[1] - (1. - MIN_IMAGE_ROW_RATIO)).abs() < 1e-5);
        let live_grid_id = core.doc.blocks[0].id;
        core.set_column_ratios(live_grid_id, &resized);
        let saved_ratios = core.column_ratios(live_grid_id);
        assert!((saved_ratios[0] - MIN_IMAGE_ROW_RATIO).abs() < 1e-5);

        assert!(pair_image_drop_in_core(&mut core, ids[2], ids[0], true));
        assert!(pair_image_drop_in_core(&mut core, ids[3], ids[1], false));
        assert!(pair_image_drop_in_core(&mut core, ids[4], ids[3], false));
        assert_eq!(core.doc.blocks[0].as_image_row().unwrap().items.len(), MAX_IMAGE_ROW_COLS);
        let gen_before_overflow = core.generation;
        assert!(!pair_image_drop_in_core(&mut core, ids[5], ids[4], false));
        assert_eq!(core.generation, gen_before_overflow);

        let mut pair_core = Core::new(Document {
            blocks: vec![img_blk("left.png"), img_blk("right.png")],
            ..Default::default()
        });
        let (l_id, r_id) = (pair_core.doc.blocks[0].id, pair_core.doc.blocks[1].id);
        assert!(pair_image_drop_in_core(&mut pair_core, r_id, l_id, false));
        assert!(pair_core.doc.blocks[0].as_image_row().is_some());
        assert!(detach_image_from_row_in_core(&mut pair_core, r_id));
        assert_eq!(pair_core.doc.blocks.len(), 2);
        assert!(matches!(pair_core.doc.blocks[0].kind, BlockKind::Image { .. }));
        assert!(matches!(pair_core.doc.blocks[1].kind, BlockKind::Image { .. }));
        assert!(pair_core.undo());
        assert_eq!(pair_core.doc.blocks.len(), 1);
        assert!(pair_core.doc.blocks[0].as_image_row().is_some());
        let _ = grid_id;
    }
}
