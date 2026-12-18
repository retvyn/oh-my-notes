use crate::model::BlockId;
use gpui::{Pixels, Point, point, px};
use std::cell::Cell;
use std::rc::Rc;
use web_time::Instant;

const TAU: f32 = 0.03;
const THERE: f32 = 0.5;

type Place = (BlockId, usize, bool);

#[derive(Clone, Copy)]
struct At { place: Place, drawn: Point<Pixels>, short: Point<Pixels>, t: Instant }

#[derive(Clone, Default)]
pub struct CaretGlide { at: Rc<Cell<Option<At>>>, seen: Rc<Cell<bool>> }

impl CaretGlide {
    pub fn frame(&self) { if !self.seen.replace(false) { self.at.set(None) } }

    pub fn step(&self, place: Place, to: Point<Pixels>, now: Instant) -> (Point<Pixels>, bool) {
        self.seen.set(true);
        let short = match self.at.get() {
            None => Point::default(),
            Some(was) if was.place != place => was.drawn - to,
            Some(was) => { let k = (-now.saturating_duration_since(was.t).as_secs_f32() / TAU).exp(); point(was.short.x * k, was.short.y * k) }
        };
        let short = if short.x.abs() < px(THERE) && short.y.abs() < px(THERE) { Point::default() } else { short };
        let drawn = to + short;
        self.at.set(Some(At { place, drawn, short, t: now }));
        (drawn, short != Point::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_caret_slides_to_its_place() {
        let (g, b, t0) = (CaretGlide::default(), BlockId::new(), Instant::now());
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let at = |x: f32, y: f32| point(px(x), px(y));
        assert_eq!(g.step((b, 0, false), at(10., 100.), ms(0)), (at(10., 100.), false));
        g.frame();
        assert_eq!(g.step((b, 5, false), at(60., 100.), ms(8)), (at(10., 100.), true));
        let mut x = 10.;
        for i in 2..40 {
            g.frame();
            let (p, _) = g.step((b, 5, false), at(60., 100.), ms(8 * i));
            assert!(f32::from(p.x) >= x && f32::from(p.x) <= 60.);
            x = f32::from(p.x);
            if i == 11 { assert!(x > 55., "{x} after 80 ms") }
        }
        assert_eq!((g.step((b, 5, false), at(60., 100.), ms(320))), (at(60., 100.), false));
        g.frame();
        assert_eq!(g.step((b, 5, false), at(60., 40.), ms(328)), (at(60., 40.), false));
        g.frame();
        g.frame();
        assert_eq!(g.step((b, 0, false), at(10., 300.), ms(344)), (at(10., 300.), false));
    }

    #[test]
    fn the_caret_turns_midway_and_always_arrives() {
        let (b, other, t0) = (BlockId::new(), BlockId::new(), Instant::now());
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let at = |x: f32, y: f32| point(px(x), px(y));
        let g = CaretGlide::default();
        g.step((b, 0, false), at(0., 0.), ms(0));
        g.step((b, 9, false), at(100., 0.), ms(8));
        let (mid, _) = g.step((b, 9, false), at(100., 0.), ms(24));
        assert!(mid.x > px(0.) && mid.x < px(100.));
        assert_eq!(g.step((other, 0, false), at(0., 50.), ms(32)), (mid, true), "no jump as it turns");
        assert_eq!(g.step((other, 0, false), at(0., 50.), ms(1032)), (at(0., 50.), false));
        assert!(g.step((other, 0, true), at(300., 30.), ms(1040)).1);
        assert_eq!(g.step((other, 0, true), at(300., 30.), ms(3000)), (at(300., 30.), false));
        assert_eq!(g.step((other, 1, false), at(300.4, 30.), ms(3008)), (at(300.4, 30.), false));
        g.step((other, 2, false), at(310., 30.), ms(3016));
        assert_eq!(g.step((other, 2, false), at(310., 30.), ms(3000)).0, at(300.4, 30.));
    }
}
