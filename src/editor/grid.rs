use super::core::{MAX_COLUMNS, MIN_COLUMN_RATIO};
use super::render::{Env, Item, R, margins, record_bounds};
use super::view::Editor;
use crate::model::*;
use crate::editor_theme::{self as theme, Theme, craft};
use crate::editor_ui::TipExt;
use gpui::{prelude::FluentBuilder, *};
use rustc_hash::FxHasher;
use std::hash::{Hash, Hasher};
use std::time::Duration;
use web_time::Instant;
use crate::design::Pointer;

const GAP: f32 = 20.;
const IMAGE_ROW_GAP: f32 = 12.;
const HORIZONTAL_MIN: f32 = 578.;
const ANIMATION: Duration = Duration::from_millis(250);

pub(super) fn clamp_column_drag(start: &[f32], gap: usize, mut delta: f32, min_ratio: f32) -> Option<Vec<f32>> {
    if gap + 1 >= start.len() {
        return None;
    }
    let (s, a) = (start[gap], start[gap + 1]);
    if s + a < 2. * min_ratio {
        return None;
    }
    let even = (s + a) / 2. - s;
    let tenth = (10. * (s + delta)).round() / 10. - s;
    if (even - delta).abs() < 0.01 {
        delta = even;
    } else if (tenth - delta).abs() < 0.01 {
        delta = tenth;
    }
    delta = delta.max(min_ratio - s).min(a - min_ratio);
    let mut live = start.to_vec();
    live[gap] = s + delta;
    live[gap + 1] = a - delta;
    Some(live)
}

pub(super) fn column_span(share: f32, page: f32) -> f32 {
    let gutter = GAP + 4.;
    share * (page + gutter) - gutter
}

pub struct ColDrag {
    pub grid: BlockId,
    pub gap: usize,
    x0: f32,
    width: f32,
    start: Vec<f32>,
    live: Vec<f32>,
}

fn ratio_of(b: &Block) -> f32 {
    if let BlockKind::Column { ratio } = b.kind { ratio } else { 0. }
}

fn contains(b: &Block, id: BlockId) -> bool {
    b.id == id || b.children.iter().any(|c| contains(c, id))
}

pub(super) fn item_containing(items: &[Item], blocks: &[Block], id: BlockId) -> Option<usize> {
    let p = super::core::find_path(blocks, id)?;
    let chain: Vec<usize> =
        p.iter().map_while(|s| if let super::core::Seg::Child(i) = s { Some(*i) } else { None }).collect();
    items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| match it {
            Item::Block { path, .. } if chain.starts_with(path) => Some((path.len(), i)),
            _ => None,
        })
        .max()
        .map(|(_, i)| i)
}

impl Editor {
    pub(super) fn grid_ratios(&self, g: &Block) -> Vec<f32> {
        if let Some(d) = self.col_drag.as_ref().filter(|d| d.grid == g.id) {
            return d.live.clone();
        }
        let to: Vec<f32> = g.children.iter().map(ratio_of).collect();
        if let Some((from, t0)) = self.col_anim.get(&g.id)
            && from.len() == to.len()
        {
            let t = (t0.elapsed().as_secs_f32() / ANIMATION.as_secs_f32()).min(1.);
            return from.iter().zip(&to).map(|(a, b)| a + (b - a) * t).collect();
        }
        to
    }

    pub(super) fn grid_overrides(&self) -> Vec<(BlockId, u64)> {
        let mut out = vec![];
        let key = |r: &[f32]| {
            let mut h = FxHasher::default();
            r.iter().for_each(|x| x.to_bits().hash(&mut h));
            h.finish() | 1
        };
        if let Some(d) = &self.col_drag {
            out.push((d.grid, key(&d.live)));
        }
        for (&id, (_, t0)) in &self.col_anim {
            out.push((id, key(&[t0.elapsed().as_secs_f32()])));
        }
        out.extend(self.table_override());
        out.extend(self.embeds.overrides());
        out
    }

    pub(super) fn tick_grid_animations(&mut self) -> bool {
        self.col_anim.retain(|_, (_, t0)| t0.elapsed() < ANIMATION);
        !self.col_anim.is_empty()
    }

    fn add_column(&mut self, grid: BlockId, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut from = self.core.column_ratios(grid);
        if self.core.add_column(grid, at).is_none() {
            return;
        }
        from.insert(at.min(from.len()), 0.);
        self.col_anim.insert(grid, (from, Instant::now()));
        self.gap_hover = None;
        window.focus(&self.focus, cx);
        self.changed(window, cx);
    }

    fn even_columns(&mut self, grid: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.col_drag = None;
        let from = self.core.column_ratios(grid);
        let even = vec![from.iter().sum::<f32>() / from.len().max(1) as f32; from.len()];
        if from.len() < 2 || from.iter().zip(&even).all(|(a, b)| (a - b).abs() < 1e-4) { return cx.notify() }
        self.core.set_column_ratios(grid, &even);
        self.col_anim.insert(grid, (from, Instant::now()));
        self.changed_preserving_viewport(window, cx);
    }

    fn start_col_drag(&mut self, grid: BlockId, gap: usize, x: Pixels) {
        let width = self.block_bounds.borrow().get(&grid).map(|b| f32::from(b.size.width)).unwrap_or(0.);
        let start = self.core.column_ratios(grid);
        if width <= 0. || gap + 1 >= start.len() {
            return;
        }
        self.col_anim.remove(&grid);
        self.col_drag = Some(ColDrag { grid, gap, x0: f32::from(x), width, live: start.clone(), start });
    }

    pub(super) fn col_drag_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(grid_id) = self.col_drag.as_ref().map(|d| d.grid) else { return };
        let min_ratio = if self.core.block(grid_id).is_some_and(|b| b.as_image_row().is_some()) {
            MIN_IMAGE_ROW_RATIO
        } else {
            MIN_COLUMN_RATIO
        };
        let Some(d) = &mut self.col_drag else { return };
        let delta = (f32::from(x) - d.x0) / d.width;
        let Some(live) = clamp_column_drag(&d.start, d.gap, delta, min_ratio) else { return };
        d.live = live;
        cx.notify();
    }

    pub(super) fn end_col_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.col_drag.take() else { return };
        self.core.set_column_ratios(d.grid, &d.live);
        if self.core.dirty {
            self.changed_preserving_viewport(window, cx);
        }
        cx.notify();
    }

    pub(super) fn col_drag_overlay(&self) -> Option<AnyElement> {
        self.col_drag.as_ref()?;
        Some(
            deferred(div().id("col-drag-overlay").absolute().inset_0().occlude().cursor(CursorStyle::ResizeLeftRight))
                .with_priority(4)
                .into_any_element(),
        )
    }
}

impl R<'_> {
    pub(super) fn image_row(&self, b: &Block, row: &ImageRow, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        let ed = self.ed;
        let n = b.children.len().max(1);
        let live_ratios = ed.grid_ratios(b);
        let ratios = if live_ratios.len() == n { live_ratios } else { row.ratios.clone() };
        let sum = ratios.iter().sum::<f32>().max(1e-6);
        let gap = IMAGE_ROW_GAP;
        ed.grids_across.borrow_mut().insert(b.id);
        let dragging = ed.col_drag.as_ref().is_some_and(|d| d.grid == b.id);
        let span = env.width + if env.root { 4. } else { 0. };
        let free = (span - gap * (n - 1) as f32).max(1.);
        let mut grid = div()
            .id(("image-row", b.id.0))
            .relative()
            .flex()
            .items_start()
            .when(env.root, |d| d.mx(px(-2.)));
        for (i, c) in b.children.iter().enumerate() {
            let r = ratios.get(i).copied().unwrap_or(1. / n as f32) / sum;
            let width = (free * r - 4.).max(super::image::MIN);
            let col_env = Env { root: false, column: true, row: true, width, ..env };
            let cid = c.id;
            let mut col = div()
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .px(px(2.))
                .child(self.blocks(&c.children, col_env, cx))
                .child(record_bounds(cid, self.bounds.clone()))
                .when(dragging, |d| {
                    d.child(deferred(
                        div()
                            .absolute()
                            .top(px(4.))
                            .right(px(6.))
                            .px(px(5.))
                            .rounded(px(6.))
                            .bg(theme::ca(craft::N950, 0.78))
                            .font_family(theme::ui_family())
                            .text_size(px(11.))
                            .line_height(px(18.))
                            .text_color(Theme::bg_body())
                            .child(format!("{}%", (100. * r).round() as i32)),
                    ))
                });
            col.style().flex_basis = Some(px(0.).into());
            col.style().flex_grow = Some(r);
            col.style().flex_shrink = Some(1.);
            grid = grid.child(col);
            if i + 1 < n {
                grid = grid.child(self.image_row_gap(b.id, i, gap, cx));
            }
        }
        grid.into_any_element()
    }

    fn image_row_gap(&self, gid: BlockId, i: usize, width: f32, cx: &mut Context<Editor>) -> AnyElement {
        let ed = self.ed;
        if ed.read_only || self.ghost {
            return div().w(px(width)).flex_none().into_any_element();
        }
        let drag = ed.col_drag.as_ref().filter(|d| d.grid == gid);
        let this_drag = drag.is_some_and(|d| d.gap == i);
        let hover = ed.gap_hover.filter(|h| h.0 == gid && h.1 == i);
        let shown = (hover.is_some() || this_drag) && !ed.dragging;
        let key = gid.0.wrapping_mul(16).wrapping_add(i as u64);
        let hs_group = SharedString::from(format!("img-row-gap-hs-{key}"));
        let pill = div()
            .w(px(3.))
            .flex_1()
            .min_h(px(28.))
            .rounded(px(2.))
            .bg(if this_drag { Theme::primary_500() } else { Theme::line_border() })
            .when(drag.is_none(), |d| d.group_hover(hs_group.clone(), |s| s.bg(Theme::primary_500())));
        div()
            .id(("img-row-gap", key))
            .w(px(width))
            .flex_none()
            .self_stretch()
            .py(px(8.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .group(hs_group)
            .cursor(CursorStyle::ResizeLeftRight)
            .opacity(if shown { 1. } else { 0.001 })
            .hover(|s| s.opacity(1.))
            .on_hover(cx.listener(move |e, hovered: &bool, _, cx| {
                let me = (gid, i, false);
                if *hovered {
                    e.gap_hover = Some(me);
                } else if e.gap_hover == Some(me) {
                    e.gap_hover = None;
                } else {
                    return;
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    if ev.click_count == 2 {
                        return e.even_columns(gid, window, cx);
                    }
                    e.start_col_drag(gid, i, ev.position.x);
                    cx.notify();
                }),
            )
            .child(pill)
            .into_any_element()
    }

    pub(super) fn grid(&self, b: &Block, env: Env, cx: &mut Context<Editor>) -> AnyElement {
        let ed = self.ed;
        let n = b.children.len().max(1);
        let ratios = ed.grid_ratios(b);
        let sum = ratios.iter().sum::<f32>().max(1e-6);
        let pictures = fdl_core::picture::picture_row(b);
        let horizontal = pictures || env.width >= HORIZONTAL_MIN;
        let gap = GAP;
        { let mut across = ed.grids_across.borrow_mut(); if horizontal { across.insert(b.id); } else { across.remove(&b.id); } }
        let dragging = ed.col_drag.as_ref().is_some_and(|d| d.grid == b.id);
        let focused = !ed.read_only
            && (dragging || ed.gap_hover.is_some_and(|h| h.0 == b.id) || (!ed.core.in_block_mode() && contains(b, ed.core.sel.head.block)));
        let group = SharedString::from(format!("grid-{}", b.id.0));
        let span = env.width + if env.root { 4. } else { 0. };
        let free = span - gap * (n - 1) as f32;
        let mut grid = div().relative().group(group.clone()).flex().when(!horizontal, |d| d.flex_col()).when(env.root, |d| d.mx(px(-2.)));
        for (i, c) in b.children.iter().enumerate() {
            let r = ratios.get(i).copied().unwrap_or(0.) / sum;
            let width = if horizontal { free * r - 4. } else { env.width };
            let col_env = Env { root: false, column: true, row: pictures, width, ..env };
            let cid = c.id;
            let first_mt = c.children.first().map(|f| margins(f, col_env).0).unwrap_or(0.);
            let area = div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(px(5.));
            let mut col = div()
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .px(px(2.))
                .child(if focused { area.bg(Theme::block_bg_area()) } else { area })
                .child(self.blocks(&c.children, col_env, cx))
                .child(record_bounds(cid, self.bounds.clone()))
                .when(dragging, |d| {
                    d.child(deferred(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .right(px(-2.))
                            .px(px(5.))
                            .rounded(px(6.))
                            .bg(theme::ca(craft::N950, 0.75))
                            .font_family(theme::ui_family())
                            .text_size(px(11.))
                            .line_height(px(18.))
                            .text_color(Theme::bg_body())
                            .child(format!("{}%", (100. * ratios.get(i).copied().unwrap_or(0.)).round() as i32)),
                    ))
                });
            if horizontal {
                col.style().flex_basis = Some(px(0.).into());
                col.style().flex_grow = Some(r);
                col.style().flex_shrink = Some(1.);
                col = col.child(div().flex_1().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, _, window, cx| {
                        cx.stop_propagation();
                        e.core.focus_column_end(cid);
                        window.focus(&e.focus, cx);
                        e.changed(window, cx);
                    }),
                ));
            } else if i > 0 {
                col = col.mt(px(first_mt));
            }
            grid = grid.child(col);
            if horizontal {
                grid = grid.child(self.gap(b, i, n, gap, cx));
            }
        }
        grid.into_any_element()
    }

    fn gap(&self, b: &Block, i: usize, n: usize, width: f32, cx: &mut Context<Editor>) -> Stateful<Div> {
        let ed = self.ed;
        let gid = b.id;
        let last = i + 1 == n;
        let drag = ed.col_drag.as_ref().filter(|d| d.grid == gid);
        let this_drag = drag.is_some_and(|d| d.gap == i);
        let hover = ed.gap_hover.filter(|h| h.0 == gid && h.1 == i);
        let circle_hover = hover.is_some_and(|h| h.2) && drag.is_none();
        let shown = (hover.is_some() || this_drag) && !ed.dragging && !ed.read_only;
        let key = gid.0.wrapping_mul(16).wrapping_add(i as u64);
        let hs_group = SharedString::from(format!("gap-hs-{key}"));
        let set_hover = move |circle: bool| {
            move |e: &mut Editor, hovered: &bool, _: &mut Window, cx: &mut Context<Editor>| {
                let me = (gid, i, circle);
                if *hovered {
                    e.gap_hover = Some(me);
                } else if e.gap_hover == Some(me) {
                    e.gap_hover = None;
                } else {
                    return;
                }
                cx.notify();
            }
        };

        let dragger = div()
            .w(px(2.))
            .flex_1()
            .min_h(px(26.))
            .rounded(px(2.))
            .when(!last, |d| {
                let blue = this_drag || circle_hover;
                d.bg(if blue { Theme::primary_500() } else { Theme::line_border() })
                    .when(drag.is_none(), |d| d.group_hover(hs_group.clone(), |s| s.bg(Theme::primary_500())))
            });
        let (top, bottom) = if circle_hover { (-6., -14.) } else { (8., 8.) };
        let hot_spot = div()
            .id(("gap-hot", key))
            .flex_1()
            .min_h(px(26.))
            .w_full()
            .px(px(5.))
            .py(px(4.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .group(hs_group)
            .child(dragger)
            .when(!last, |d| {
                d.cursor(CursorStyle::ResizeLeftRight).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if ev.click_count == 2 { return e.even_columns(gid, window, cx) }
                        e.start_col_drag(gid, i, ev.position.x);
                        cx.notify();
                    }),
                )
            });
        let circle = (n < MAX_COLUMNS && drag.is_none()).then(|| {
            div()
                .id(("gap-add", key))
                .absolute()
                .top(px(-15.))
                .left(px(-2.))
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_control()
                .on_hover(cx.listener(set_hover(true)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |e, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if ev.click_count > 1 { return }
                        e.add_column(gid, i + 1, window, cx);
                    }),
                )
                .tip_above(crate::settings::text("新增分栏"), None)
                .when(!circle_hover, |d| d.child(div().size(px(3.)).rounded_full().bg(theme::c(craft::N400))))
                .when(circle_hover, |d| {
                    d.child(
                        img("editor-icons/column-add.svg")
                            .absolute()
                            .with_animation(("gap-add-pin", key), Animation::new(Duration::from_millis(150)), |im, t| {
                                im.left(px(8. - 11. * t)).top(px(4. - 12. * t)).w(px(22. * t)).h(px(24. * t)).opacity(t)
                            }),
                    )
                })
        });
        let strip = div()
            .id(("gap-strip", key))
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(4.))
            .w(px(12.))
            .cursor_default()
            .opacity(if shown { 1. } else { 0. })
            .on_hover(cx.listener(set_hover(false)))
            .child(
                div()
                    .absolute()
                    .top(px(top))
                    .bottom(px(bottom))
                    .left_0()
                    .right_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(hot_spot),
            )
            .children(circle);
        let gap = div().id(("gap", key)).w(px(width)).flex_none().relative().child(strip);
        if last { gap.absolute().top_0().bottom_0().left(relative(1.)) } else { gap }
    }
}
