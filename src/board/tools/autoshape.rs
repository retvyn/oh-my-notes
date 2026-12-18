use super::super::BoardView;
use super::super::canvas::{Gesture, Mods};
use super::super::convert_to_shape::{draw_shape_preview, finalize_draw_shape, is_draw_shape_preview_equal};
use super::super::history::CaptureUpdateAction;
use super::super::types::Element;
use super::super::Hooks;
use gpui::Context;

pub struct AutoshapeGesture { pub points: Vec<[f64; 2]>, pub preview: Option<Element> }

pub fn down(me: &mut BoardView, p: [f64; 2], _: Mods, cx: &mut Context<BoardView>) {
    me.multi = None;
    me.gesture = Some(Gesture::Autoshape(AutoshapeGesture { points: vec![p], preview: None }));
    cx.notify();
}

fn remove_preview(me: &mut BoardView, id: &str) {
    if me.scene.get_element(id).is_none() { return; }
    let els: Vec<_> = me.scene.elements_including_deleted().iter().filter(|x| x.id != id).cloned().collect();
    me.scene.replace_all_elements(els);
}

pub fn drag(me: &mut BoardView, mut g: AutoshapeGesture, p: [f64; 2], cx: &mut Context<BoardView>) -> Option<Gesture> {
    if g.points.last() == Some(&p) { return Some(Gesture::Autoshape(g)); }
    g.points.push(p);
    let frames: Vec<Element> = me.scene.non_deleted_frame_likes().cloned().collect();
    let frames: Vec<&Element> = frames.iter().collect();
    let next = draw_shape_preview(&g.points, &me.app, &me.scene, &frames, g.preview.as_ref());
    match (&g.preview, &next) {
        (Some(a), Some(b)) if a.id == b.id => if !is_draw_shape_preview_equal(Some(a), b) { let b = b.clone(); me.scene.mutate_element(&a.id, true, |e| *e = b); },
        _ => {
            if let Some(a) = &g.preview { remove_preview(me, &a.id); }
            if let Some(b) = &next { me.scene.insert_element(b.clone()); }
        }
    }
    g.preview = next;
    cx.notify();
    Some(Gesture::Autoshape(g))
}

pub fn up(me: &mut BoardView, g: AutoshapeGesture, p: [f64; 2], cx: &mut Context<BoardView>) {
    let mut points = g.points;
    if points.last() != Some(&p) { points.push(p); }
    if let Some(a) = &g.preview { remove_preview(me, &a.id); }
    let m = me.m.clone();
    let hooks = Hooks(&*m);
    let a = me.app.clone();
    let made = finalize_draw_shape(&mut me.scene, &points, g.preview.as_ref(), &a, &hooks).is_some();
    me.commit(Some(if made { CaptureUpdateAction::Immediately } else { CaptureUpdateAction::Never }), cx);
}
