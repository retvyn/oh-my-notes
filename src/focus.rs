use crate::app::{HEADER_H, Workspace};
use crate::ui::{TipExt, TitleBarExt};
use gpui::{prelude::FluentBuilder, *};
use std::time::Duration;
use web_time::Instant;

actions!(workspace, [ToggleFocus]);

pub const KEY: &str = if cfg!(target_os = "macos") { "cmd-." } else { "ctrl-shift-enter" };
pub fn hint() -> &'static str { crate::shortcuts::hint("workspace::ToggleFocus", if cfg!(target_os = "macos") { "⌘ + ." } else { "Ctrl + Shift + Enter" }) }

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(KEY, ToggleFocus, None)]);
}

pub const ICON: &str = "expand";
const LINGER: Duration = Duration::from_millis(400);
const FADE_IN: f32 = 0.15;
const FADE_OUT: f32 = 0.15;
const SLIDE: Duration = Duration::from_millis(150);

struct Saved { sidebar_open: bool, sidebar_auto_hidden: bool }

pub struct Focus {
    saved: Option<Saved>,
    pending: bool,
    reveal: bool,
    from: f32,
    since: Instant,
    lights: std::cell::Cell<f32>,
}
impl Default for Focus {
    fn default() -> Self { Focus { saved: None, pending: false, reveal: false, from: 0., since: Instant::now(), lights: std::cell::Cell::new(1.) } }
}
impl Focus {
    pub fn on(&self) -> bool { self.saved.is_some() }
    pub fn sidebar_before(&self) -> Option<bool> { self.saved.as_ref().map(|s| s.sidebar_open || s.sidebar_auto_hidden) }
    pub fn switch(&self) -> bool { self.on() || self.pending }
    pub fn opacity(&self) -> f32 {
        let target = if self.reveal { 1. } else { 0. };
        let now = Instant::now();
        if now < self.since { return self.from }
        if !crate::settings::motion_high() { return target }
        let t = ((now - self.since).as_secs_f32() / if self.reveal { FADE_IN } else { FADE_OUT }).min(1.);
        let e = 1. - (1. - t) * (1. - t);
        self.from + (target - self.from) * e
    }
    fn moving(&self) -> bool {
        let fade = if crate::settings::motion_high() { if self.reveal { FADE_IN } else { FADE_OUT } } else { 0. };
        Instant::now() < self.since + Duration::from_secs_f32(fade)
    }
    pub fn set_reveal(&mut self, on: bool) {
        if on == self.reveal { return }
        self.from = self.opacity();
        self.reveal = on;
        self.since = if on { Instant::now() } else { Instant::now() + LINGER };
    }
}

pub fn lights_at() -> Point<Pixels> { point(px(20.), px(HEADER_H / 2. - 7.)) }

fn lights(window: &Window, alpha: f32) {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::runtime::{NO, Object, YES};
        use objc::{msg_send, sel, sel_impl};
        let handle = crate::printing::parent_of(window);
        if handle == 0 { return }
        let win: *mut Object = msg_send![handle as *mut Object, window];
        if win.is_null() { return }
        for kind in 0..3usize {
            let b: *mut Object = msg_send![win, standardWindowButton: kind];
            if b.is_null() { continue }
            let _: () = msg_send![b, setHidden: if alpha <= 0. { YES } else { NO }];
            let _: () = msg_send![b, setAlphaValue: alpha as f64];
        }
        window.set_traffic_light_position(lights_at());
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (window, alpha);
}

pub fn exit_button(id: impl Into<ElementId>) -> crate::design::Button {
    crate::design::Button::ghost(id).sized(crate::design::ButtonSize::Sm).optical().icon("x").label(crate::settings::text("退出"))
}

impl Workspace {
    pub fn can_focus(&self, cx: &App) -> bool {
        self.view == crate::app::View::Doc && self.current.is_some()
            && self.editor.as_ref().is_none_or(|e| { let e = e.read(cx); !e.table_file && !e.board_file })
    }

    pub fn toggle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_mode.on() { self.leave_focus(window, cx) } else { self.enter_focus(cx) }
    }

    pub fn focus_switch(&mut self, cx: &mut Context<Self>) {
        if self.focus_mode.switch() { return }
        self.focus_mode.pending = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLIDE).await;
            let _ = this.update(cx, |w, cx| { w.focus_mode.pending = false; w.enter_focus(cx); });
        }).detach();
    }

    pub fn enter_focus(&mut self, cx: &mut Context<Self>) {
        if self.focus_mode.on() || !self.can_focus(cx) { return }
        self.doc_menu = false;
        self.doc_sub = None;
        self.focus_mode.saved = Some(Saved { sidebar_open: self.sidebar_open, sidebar_auto_hidden: self.sidebar_auto_hidden });
        self.focus_mode.reveal = false;
        self.focus_mode.from = 0.;
        self.sidebar_open = false;
        self.sidebar_auto_hidden = false;
        if let Some(ed) = &self.editor { ed.update(cx, |e, cx| { e.focus_mode = true; cx.notify(); }); }
        cx.notify();
    }

    pub fn leave_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.focus_mode.saved.take() else { return };
        self.sidebar_open = saved.sidebar_open;
        self.sidebar_auto_hidden = saved.sidebar_auto_hidden;
        self.focus_mode.reveal = false;
        self.focus_mode.lights.set(1.);
        lights(window, 1.);
        if let Some(ed) = &self.editor { ed.update(cx, |e, cx| { e.focus_mode = false; cx.notify(); }); }
        cx.notify();
    }

    pub(crate) fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_mode.on() {
            return;
        }
        if !self.can_focus(cx) { return self.leave_focus(window, cx) }
        if let Some(ed) = &self.editor && !ed.read(cx).focus_mode { ed.update(cx, |e, cx| { e.focus_mode = true; cx.notify(); }); }
        let alpha = if window.is_fullscreen() { 1. } else { self.focus_mode.opacity() };
        if (alpha - self.focus_mode.lights.get()).abs() > 0.004 {
            self.focus_mode.lights.set(alpha);
            lights(window, alpha);
        }
        if self.focus_mode.moving() { window.request_animation_frame(); }
    }

    pub(crate) fn focus_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let o = self.focus_mode.opacity();
        div().id("focus-bar").h(px(HEADER_H)).flex_none().flex().items_center().justify_end()
            .pr(px(crate::ui::header_right_inset()))
            .title_bar()
            .on_hover(cx.listener(|w, on: &bool, _, cx| { w.focus_mode.set_reveal(*on); cx.notify(); }))
            .when(o > 0., |d| d.child(
                div().opacity(o).child(exit_button("focus-exit").no_drag()
                    .tip(crate::settings::tr("退出专注模式", "Exit Focus Mode"), Some(hint()))
                    .on_click(cx.listener(|w, _, window, cx| w.leave_focus(window, cx)))),
            ))
            .into_any_element()
    }
}
