use crate::app::Workspace;
use crate::sidebar_drag::{Fade, Spring, faded, row_face};
use crate::theme::{self, Theme};
use gpui::{prelude::FluentBuilder, *};
use rustc_hash::FxHashMap;
use std::{cell::RefCell, rc::Rc};
use web_time::Instant;

fn pitch() -> f32 { crate::sidebar::sidebar_density_px() + crate::sidebar::ROW_GAP }

pub(crate) struct PinDrag {
    id: String,
    order: Vec<String>,
    start: Point<Pixels>,
    at: Point<Pixels>,
    offset: Point<Pixels>,
    left: Pixels,
    width: Pixels,
    started: bool,
    from: usize,
    to: usize,
    lift: Fade,
}

#[derive(Default)]
pub(crate) struct PinRows {
    pub active: Option<PinDrag>,
    laid: Rc<RefCell<FxHashMap<String, Bounds<Pixels>>>>,
    springs: FxHashMap<String, Spring<1>>,
    last_frame: Option<Instant>,
}

fn slot(mids: &[f32], from: usize, y: f32) -> usize {
    mids.iter().enumerate().filter(|(i, m)| *i != from && **m < y).count()
}

fn aside(i: usize, from: usize, to: usize) -> f32 {
    let p = pitch();
    if from < to && i > from && i <= to { -p } else if to < from && i >= to && i < from { p } else { 0. }
}

impl Workspace {
    pub(crate) fn arm_pin_drag(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        let order: Vec<String> = fdl_core::pins::sorted(self.entries.iter()).into_iter().map(|e| e.id.clone()).collect();
        let Some(from) = order.iter().position(|x| x == id) else { return };
        let Some(b) = self.folder_drag.pins.laid.borrow().get(id).copied() else { return };
        self.folder_drag.pins.active = Some(PinDrag { id: id.to_string(), order, start: at, at, offset: at - b.origin, left: b.left(), width: b.size.width,
            started: false, from, to: from, lift: Fade::new(0., 520., 24.) });
        cx.notify();
    }

    pub(crate) fn move_pin_drag(&mut self, at: Point<Pixels>, pressed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !pressed { return self.end_pin_drag(true, cx); }
        let laid = self.folder_drag.pins.laid.clone();
        let Some(d) = self.folder_drag.pins.active.as_mut() else { return };
        d.at = at;
        if !d.started {
            if d.order.len() < 2 || f32::from(at.x - d.start.x).hypot(f32::from(at.y - d.start.y)) < 4. { return; }
            d.started = true; d.lift.to = 1.;
            self.row_menu = None; self.create_menu = None;
            window.focus(&self.focus, cx);
        }
        let laid = laid.borrow();
        let mids: Vec<f32> = d.order.iter().map(|id| laid.get(id).map_or(f32::MAX, |b| f32::from(b.center().y))).collect();
        d.to = slot(&mids, d.from, f32::from(at.y - d.offset.y) + crate::sidebar::sidebar_density_px() / 2.);
        cx.notify();
    }

    pub(crate) fn finish_pin_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.folder_drag.pins.active.as_ref().filter(|d| !d.started).map(|d| d.id.clone()) else { return };
        self.folder_drag.pins.active = None;
        self.open(&id, window, cx);
    }

    pub(crate) fn end_pin_drag(&mut self, cancel: bool, cx: &mut Context<Self>) {
        let Some(d) = self.folder_drag.pins.active.take() else { return };
        if !d.started { cx.notify(); return; }
        let to = if cancel { d.from } else { d.to };
        let mut order = d.order.clone();
        let id = order.remove(d.from);
        order.insert(to, id.clone());
        let laid = self.folder_drag.pins.laid.borrow().clone();
        let springs = &mut self.folder_drag.pins.springs;
        springs.clear();
        let top = laid.get(&d.order[0]).map_or(0., |b| f32::from(b.top()));
        let mut s = Spring::new([f32::from(d.at.y - d.offset.y) - (top + to as f32 * pitch())]);
        s.target = [0.];
        springs.insert(id.clone(), s);
        if to != d.from {
            let keys: Vec<(String, Option<String>)> = order.iter().map(|x| (x.clone(), self.entries.iter().find(|e| &e.id == x).and_then(|e| e.meta.pin_order.clone()))).collect();
            let shown: Vec<(&str, Option<&str>)> = keys.iter().map(|(x, k)| (x.as_str(), k.as_deref())).collect();
            let mut pins = vec![];
            for (x, k) in fdl_core::pins::keys_for(&shown) {
                let was = keys.iter().find(|y| y.0 == x).and_then(|y| y.1.clone());
                if let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == x) { e.meta.pin_order = Some(k.clone()); }
                if let Err(err) = self.store.set_pin(&x, Some(Some(k.clone()))) { self.show_toast_kind(crate::ui::ToastKind::Error, &err.to_string(), cx); }
                pins.push((x, was, Some(k)));
            }
            self.remember_places(crate::file_history::Places { pins, tops: None }, crate::settings::tr("拖拽移动", "Drag move"));
        }
        cx.notify();
    }

    pub(crate) fn pin_offsets(&mut self, ids: &[String], window: &mut Window) -> Vec<f32> {
        let now = Instant::now();
        let p = &mut self.folder_drag.pins;
        let dt = p.last_frame.replace(now).map_or(1. / 120., |last| now.duration_since(last).as_secs_f32().min(0.032));
        let held = p.active.as_ref().filter(|d| d.started).map(|d| (d.from, d.to));
        let mut moving = false;
        if let Some(d) = p.active.as_mut() { moving |= d.lift.step(dt); }
        let out = ids.iter().enumerate().map(|(i, id)| {
            let target = held.map_or(0., |(from, to)| aside(i, from, to));
            let s = p.springs.entry(id.clone()).or_insert_with(|| Spring::new([0.]));
            s.target = [target];
            if !crate::settings::motion_high() { s.p = [target]; s.v = [0.]; }
            moving |= s.step(dt);
            s.p[0]
        }).collect();
        p.springs.retain(|id, _| ids.contains(id));
        if moving { window.request_animation_frame(); } else { p.last_frame = None; }
        out
    }

    pub(crate) fn pin_row(&self, id: &str, off: f32, row: impl IntoElement) -> Div {
        let laid = self.folder_drag.pins.laid.clone();
        let key = id.to_string();
        let held = self.folder_drag.pins.active.as_ref().is_some_and(|d| d.started && d.id == id);
        div().relative()
            .child(canvas(move |b, _, _| { laid.borrow_mut().insert(key.clone(), b); }, |_, _, _, _| {}).absolute().inset_0())
            .child(div().relative().top(px(off)).when(held, |d| d.opacity(0.)).child(row))
    }

    pub(crate) fn render_pin_drag_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.folder_drag.pins.active.as_ref().filter(|d| d.started)?;
        let e = self.entries.iter().find(|e| e.id == d.id)?;
        let l = d.lift.p.max(0.);
        let (x, y, width) = (f32::from(d.left), f32::from(d.at.y - d.offset.y), f32::from(d.width));
        let layer = div().id("pin-drag-overlay").absolute().inset_0().occlude()
            .on_mouse_move(cx.listener(|w, ev: &MouseMoveEvent, window, cx| w.move_pin_drag(ev.position, ev.pressed_button == Some(MouseButton::Left), window, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|w, _, _, cx| w.end_pin_drag(false, cx)))
            .child(div().absolute().left(px(x - 3. * l)).top(px(y - l)).w(px(width + 6. * l)).h(px(crate::sidebar::sidebar_density_px())).pr(px(6.)).rounded(px(crate::sidebar::ROW_R))
                .bg(theme::raised(Theme::bg_body())).shadow(faded(crate::design::shadow::toast(), l.min(1.))).flex().items_center().text_color(Theme::text())
                .child(row_face(e).flex_1().min_w_0().pl(px(6. + 3. * l))));
        Some(deferred(layer).with_priority(5).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{aside, pitch, slot};

    #[test]
    fn a_held_pin_lands_where_its_middle_is() {
        let mids = [15., 45., 75., 105.];
        let p = pitch();
        assert_eq!(slot(&mids, 1, 50.), 1);
        assert_eq!(slot(&mids, 1, 80.), 2);
        assert_eq!(slot(&mids, 1, 200.), 3);
        assert_eq!(slot(&mids, 3, 0.), 0);
        assert_eq!([0, 1, 2, 3].map(|i| aside(i, 1, 3)), [0., 0., -p, -p]);
        assert_eq!([0, 1, 2, 3].map(|i| aside(i, 3, 0)), [p, p, p, 0.]);
    }
}
