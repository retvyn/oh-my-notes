use crate::app::Workspace;
use gpui::Window;
use std::time::Duration;
use web_time::Instant;

const SLIDE: Duration = Duration::from_millis(180);

#[derive(Clone, Copy)]
pub struct Slide { open: bool, from: f32, since: Instant }

impl Slide {
    fn out(&self, t: Duration) -> Option<f32> {
        if t >= SLIDE { return None }
        let k = t.as_secs_f32() / SLIDE.as_secs_f32();
        let e = 1. - (1. - k).powi(3);
        Some(self.from + (if self.open { 1. } else { 0. } - self.from) * e)
    }
}

pub fn shift(open: bool, out: f32, w: f32) -> f32 { (w * (out - if open { 1. } else { 0. })).round() }

impl Workspace {
    pub(crate) fn begin_slide(&mut self, open: bool) {
        if open == self.sidebar_open { return }
        let now = Instant::now();
        let from = self.slide.and_then(|s| s.out(now - s.since)).unwrap_or(if open { 0. } else { 1. });
        self.slide = (crate::settings::motion_high() && !crate::reduce_motion::on()).then_some(Slide { open, from, since: now });
    }

    pub(crate) fn slide_out(&mut self, window: &mut Window) -> Option<f32> {
        let s = self.slide.filter(|s| s.open == self.sidebar_open);
        let out = s.and_then(|s| s.out(s.since.elapsed()));
        if out.is_some() { window.request_animation_frame(); } else { self.slide = None; }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_from_where_it_is_to_where_it_goes() {
        let at = |open, from, ms| Slide { open, from, since: Instant::now() }.out(Duration::from_millis(ms));
        assert_eq!((at(true, 0., 0), at(false, 1., 0)), (Some(0.), Some(1.)));
        assert_eq!((at(true, 0., 180), at(false, 1., 5000)), (None, None));
        for open in [true, false] {
            let v: Vec<f32> = (0..18).map(|i| at(open, 0.4, i * 10).unwrap()).collect();
            assert_eq!(v[0], 0.4);
            assert!(v.windows(2).all(|p| if open { p[1] > p[0] } else { p[1] < p[0] }) && v.iter().all(|x| (0. ..=1.).contains(x)), "{v:?}");
        }
    }

    #[test]
    fn the_page_starts_where_it_was() {
        let w = 280.;
        assert_eq!((w + shift(true, 0., w), shift(false, 1., w)), (0., w));
        assert_eq!((shift(true, 1., w), shift(false, 0., w)), (0., 0.));
        assert_eq!(w + shift(true, 0.5, w), shift(false, 0.5, w));
    }
}
