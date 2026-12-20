use super::base::icon;
use super::motion;
use gpui::*;
use std::time::Duration;
use web_time::Instant;

#[derive(Clone)]
struct MorphState {
    cur: SharedString,
    prev: Option<SharedString>,
    at: Option<Instant>,
}

pub(crate) fn morph_frame(t: f32) -> (f32, f32, f32, f32) {
    let e = motion::fast_out(t);
    (1. - 0.15 * e, 1. - e, 0.85 + 0.15 * e, e)
}

#[derive(IntoElement)]
pub struct IconMorph {
    id: ElementId,
    name: SharedString,
    editor: bool,
    size: f32,
    color: Hsla,
    duration: Duration,
}

impl IconMorph {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, size: f32, color: Hsla) -> Self {
        IconMorph { id: id.into(), name: name.into(), editor: false, size, color, duration: motion::NORMAL }
    }
    #[allow(dead_code)]
    pub fn editor(mut self) -> Self { self.editor = true; self }
    #[allow(dead_code)]
    pub fn duration(mut self, duration: Duration) -> Self { self.duration = duration; self }
}

impl RenderOnce for IconMorph {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let initial = self.name.clone();
        let st = window.use_keyed_state((self.id, "icon-morph"), cx, |_, _| MorphState { cur: initial, prev: None, at: None });
        let reduced = motion::reduced(cx);
        let mut snap = st.read(cx).clone();
        if snap.cur != self.name {
            snap = if reduced {
                MorphState { cur: self.name.clone(), prev: None, at: None }
            } else {
                MorphState { prev: Some(snap.cur), cur: self.name.clone(), at: Some(Instant::now()) }
            };
            st.update(cx, |s, _| *s = snap.clone());
        }
        let make = |name: &str| if self.editor { crate::editor_ui::icon(name, self.size, self.color) } else { icon(name, self.size, self.color) };
        let frame = div().relative().flex_none().size(px(self.size));
        if reduced { return frame.child(make(&snap.cur)); }
        let Some((prev, at)) = snap.prev.as_deref().zip(snap.at) else {
            return frame.child(make(&snap.cur));
        };
        let dur = self.duration.as_secs_f32().max(1e-3);
        let raw = (at.elapsed().as_secs_f32() / dur).clamp(0., 1.);
        if raw >= 1. {
            return frame.child(make(&snap.cur));
        }
        window.request_animation_frame();
        let (out_s, out_a, in_s, in_a) = morph_frame(raw);
        let out_svg = make(prev).with_transformation(Transformation::scale(size(out_s, out_s)).with_alpha(out_a));
        let in_svg = make(&snap.cur).with_transformation(Transformation::scale(size(in_s, in_s)).with_alpha(in_a));
        frame
            .child(div().absolute().inset_0().flex().items_center().justify_center().child(out_svg))
            .child(div().absolute().inset_0().flex().items_center().justify_center().child(in_svg))
    }
}

#[cfg(test)]
mod tests {
    use super::morph_frame;

    #[test]
    fn morph_interpolates_scale_and_alpha_simultaneously() {
        let (os0, oa0, is0, ia0) = morph_frame(0.);
        assert_eq!((os0, oa0, is0, ia0), (1., 1., 0.85, 0.));
        let (os1, oa1, is1, ia1) = morph_frame(1.);
        assert_eq!((os1, oa1, is1, ia1), (0.85, 0., 1., 1.));
        let (osm, oam, ism, iam) = morph_frame(0.2);
        assert!((oam - 0.5).abs() < 1e-3 && (iam - 0.5).abs() < 1e-3);
        assert!(osm < 1. && osm > 0.85 && ism > 0.85 && ism < 1.);
    }
}
