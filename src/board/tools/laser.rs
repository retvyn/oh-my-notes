use super::super::BoardView;
use super::super::canvas::Gesture;
use gpui::*;
use std::sync::LazyLock;

pub(crate) fn now() -> f64 {
    static T0: LazyLock<web_time::Instant> = LazyLock::new(web_time::Instant::now);
    T0.elapsed().as_secs_f64() * 1e3
}

pub fn down(me: &mut BoardView, p: [f64; 2], cx: &mut Context<BoardView>) {
    super::super::links::press(me, p);
    me.laser.start_path(p[0], p[1], now());
    me.gesture = Some(Gesture::Laser);
    cx.notify();
}

pub fn drag(me: &mut BoardView, p: [f64; 2], cx: &mut Context<BoardView>) -> Option<Gesture> {
    me.laser.add_point_to_path(p[0], p[1], now());
    silent_notify(me, cx);
    Some(Gesture::Laser)
}

pub fn up(me: &mut BoardView, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<BoardView>) {
    me.laser.end_path();
    super::super::links::release(me, pos, window, cx);
    cx.notify();
}

fn silent_notify(me: &BoardView, cx: &mut Context<BoardView>) {
    me.chrome_quiet.set(true);
    cx.notify();
    super::super::canvas::end_quiet(cx);
}

pub(crate) static FRAMES_ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn tick(me: &mut BoardView, window: &mut Window, cx: &mut Context<BoardView>) {
    if !me.laser.is_active() { me.laser_paths.clear(); return; }
    let t = web_time::Instant::now();
    me.laser_paths = me.laser.frame(now(), me.app.zoom).into_iter().flatten().filter(|o| !o.is_empty()).collect();
    if super::super::render::profiling() { eprintln!("prof laser {} trails {} points {:.3} ms", me.laser_paths.len(), me.laser_paths.iter().map(|o| o.len()).sum::<usize>(), t.elapsed().as_secs_f64() * 1e3); }
    if me.laser.is_active() {
        FRAMES_ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let board = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| { let _ = board.update(cx, |me, cx| silent_notify(me, cx)); });
    }
}
