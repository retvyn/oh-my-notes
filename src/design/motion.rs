use gpui::App;
use std::time::Duration;

pub const FAST: Duration = Duration::from_millis(150);
pub const NORMAL: Duration = Duration::from_millis(180);
#[allow(dead_code)]
pub const MAX: Duration = Duration::from_millis(220);
pub const STAGGER_STEP_MS: u64 = 40;
pub const STAGGER_CAP_MS: u64 = 280;

pub fn reduced(cx: &App) -> bool {
    cx.reduce_motion() || crate::reduce_motion::on()
}

pub fn fast_out(t: f32) -> f32 {
    if t <= 0. || !t.is_finite() { return 0.; }
    if t >= 1. { return 1.; }
    let mut u = t.cbrt();
    for _ in 0..5 {
        let x = ((1.6 * u - 1.2) * u + 0.6) * u;
        let dx = (4.8 * u - 2.4) * u + 0.6;
        u = (u - (x - t) / dx).clamp(0., 1.);
    }
    ((3. - 2. * u) * u * u).clamp(0., 1.)
}

#[allow(dead_code)]
pub const fn stagger_delay(index: usize) -> Duration {
    let ms = (index as u64).saturating_mul(STAGGER_STEP_MS);
    Duration::from_millis(if ms > STAGGER_CAP_MS { STAGGER_CAP_MS } else { ms })
}

#[allow(dead_code)]
pub fn stagger_opacity(elapsed: Duration, index: usize, reduced: bool) -> f32 {
    if reduced { return 1.; }
    let delay = stagger_delay(index);
    if elapsed <= delay { return 0.; }
    fast_out((elapsed - delay).as_secs_f32() / NORMAL.as_secs_f32())
}

#[allow(dead_code)]
pub fn stagger_active(elapsed: Duration, count: usize, reduced: bool) -> bool {
    !reduced && count > 0 && elapsed < stagger_delay(count - 1) + NORMAL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_out_matches_cubic_bezier_endpoints_and_midpoint() {
        assert_eq!(fast_out(-0.2), 0.);
        assert_eq!(fast_out(0.), 0.);
        assert_eq!(fast_out(1.), 1.);
        assert_eq!(fast_out(1.5), 1.);
        assert!((fast_out(0.2) - 0.5).abs() < 1e-4, "at x=0.2 (u=0.5), y should be 0.5, got {}", fast_out(0.2));
        let mut prev = 0.;
        for i in 1..=100 {
            let v = fast_out(i as f32 / 100.);
            assert!(v >= prev && v <= 1., "monotonicity failed at {i}: {v} < {prev}");
            prev = v;
        }
        assert!(fast_out(0.5) > 0.8);
    }

    #[test]
    fn stagger_delay_is_stepped_and_capped() {
        assert_eq!(stagger_delay(0), Duration::from_millis(0));
        assert_eq!(stagger_delay(1), Duration::from_millis(40));
        assert_eq!(stagger_delay(6), Duration::from_millis(240));
        assert_eq!(stagger_delay(7), Duration::from_millis(280));
        assert_eq!(stagger_delay(50), Duration::from_millis(280));
        assert_eq!(stagger_delay(usize::MAX), Duration::from_millis(280));
    }

    #[test]
    fn stagger_opacity_honors_reduced_motion_and_delay() {
        assert_eq!(stagger_opacity(Duration::ZERO, 5, true), 1.);
        assert!(!stagger_active(Duration::ZERO, 5, true));
        assert_eq!(stagger_opacity(Duration::from_millis(40), 2, false), 0.);
        assert!(stagger_opacity(Duration::from_millis(120), 2, false) > 0.);
        assert_eq!(stagger_opacity(Duration::from_millis(500), 2, false), 1.);
        assert!(stagger_active(Duration::from_millis(100), 4, false));
        assert!(!stagger_active(Duration::from_millis(400), 4, false));
    }
}
