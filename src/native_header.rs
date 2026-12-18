use core_graphics::geometry::{CGRect, CGSize};
use gpui::Window;
use objc::{msg_send, sel, sel_impl, runtime::{BOOL, Class, NO, Object, Sel, YES}};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;

const UNDERLAP: f64 = 12.;
const STYLE_CLEAR: isize = 1;

pub fn has_liquid_glass() -> bool { Class::get("NSGlassEffectView").is_some() }
pub fn supported() -> bool { has_liquid_glass() }

pub fn glass_tint_rgba(opacity: f32, dark: bool, space_tint: Option<u32>) -> Option<[f64; 4]> {
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { crate::theme::DEFAULT_GLASS_OPACITY };
    if t <= 0.01 || t >= 0.999 { return None; }
    let a = (if dark { 0.78 } else { 0.72 } * t.powf(0.85)).clamp(0., 1.) as f64;
    let (mut r, mut g, mut b) = if dark { (0.115f64, 0.122f64, 0.135f64) } else { (0.955f64, 0.960f64, 0.970f64) };
    if let Some(hex) = space_tint {
        let sr = ((hex >> 16) & 0xff) as f64 / 255.;
        let sg = ((hex >> 8) & 0xff) as f64 / 255.;
        let sb = (hex & 0xff) as f64 / 255.;
        let mix = 0.18;
        r = r * (1. - mix) + sr * mix;
        g = g * (1. - mix) + sg * mix;
        b = b * (1. - mix) + sb * mix;
    }
    Some([r, g, b, a])
}

pub(crate) fn glass_frame_width(requested: f32, base_width: f64, hide: bool) -> f64 {
    if hide || requested <= 0. || base_width <= 0. { return 0.; }
    (requested as f64 + UNDERLAP).min(base_width)
}

#[derive(Default)]
pub struct NativeSidebar { view: RefCell<Option<SidebarView>> }
struct SidebarView {
    view: *mut Object,
    frame: CGRect,
    hidden: bool,
    dark: Option<bool>,
    style: Option<isize>,
    tint: Option<Option<[u8; 4]>>,
}
impl NativeSidebar {
    pub fn sync_glass(&self, glass_opacity: f32, dark: bool, space_tint: Option<u32>, width: f32, hidden: bool, window: &Window) {
        let Some(glass_cls) = Class::get("NSGlassEffectView") else { return; };
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return; };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return; };
        let t = if glass_opacity.is_finite() { glass_opacity.clamp(0., 1.) } else { crate::theme::DEFAULT_GLASS_OPACITY };
        let hide = hidden || width <= 0. || t >= 0.999;
        unsafe {
            let gpui = handle.ns_view.as_ptr() as *mut Object;
            let parent: *mut Object = msg_send![gpui, superview];
            if parent.is_null() { return; }
            let base: CGRect = msg_send![gpui, frame];
            let frame = CGRect::new(&base.origin, &CGSize::new(glass_frame_width(width, base.size.width, hide), base.size.height));
            let mut slot = self.view.borrow_mut();
            let mut changed = false;
            if slot.is_none() && !hide {
                let view: *mut Object = msg_send![glass_cls, alloc];
                let view: *mut Object = msg_send![view, initWithFrame:frame];
                if !view.is_null() {
                    let can_radius: BOOL = msg_send![view, respondsToSelector: Sel::register("setCornerRadius:")];
                    if can_radius == YES {
                        let _: () = msg_send![view, setCornerRadius:0f64];
                    }
                    let _: () = msg_send![parent, addSubview:view positioned:-1isize relativeTo:gpui];
                    *slot = Some(SidebarView { view, frame, hidden: false, dark: None, style: None, tint: None });
                    changed = true;
                }
            }
            if let Some(sidebar) = slot.as_mut() {
                if !hide && (sidebar.frame.origin.x != frame.origin.x || sidebar.frame.origin.y != frame.origin.y || sidebar.frame.size.width != frame.size.width || sidebar.frame.size.height != frame.size.height) {
                    let _: () = msg_send![sidebar.view, setFrame:frame];
                    sidebar.frame = frame;
                    changed = true;
                }
                if sidebar.style != Some(STYLE_CLEAR) {
                    let can_style: BOOL = msg_send![sidebar.view, respondsToSelector: Sel::register("setStyle:")];
                    if can_style == YES {
                        let _: () = msg_send![sidebar.view, setStyle:STYLE_CLEAR];
                    }
                    sidebar.style = Some(STYLE_CLEAR);
                    changed = true;
                }
                if sidebar.dark != Some(dark) {
                    if let (Some(ns_string), Some(ns_appearance)) = (Class::get("NSString"), Class::get("NSAppearance")) {
                        let name = if dark { c"NSAppearanceNameDarkAqua" } else { c"NSAppearanceNameAqua" };
                        let s: *mut Object = msg_send![ns_string, stringWithUTF8String: name.as_ptr()];
                        let look: *mut Object = msg_send![ns_appearance, appearanceNamed: s];
                        let _: () = msg_send![sidebar.view, setAppearance: look];
                    }
                    sidebar.dark = Some(dark);
                    changed = true;
                }
                let rgba = if hide { None } else { glass_tint_rgba(t, dark, space_tint) };
                let key = rgba.map(|[r, g, b, a]| [(r * 255.).round() as u8, (g * 255.).round() as u8, (b * 255.).round() as u8, (a * 255.).round() as u8]);
                if sidebar.tint != Some(key) {
                    let can_tint: BOOL = msg_send![sidebar.view, respondsToSelector: Sel::register("setTintColor:")];
                    if can_tint == YES {
                        if let Some([r, g, b, a]) = rgba {
                            if let Some(ns_color) = Class::get("NSColor") {
                                let col: *mut Object = msg_send![ns_color, colorWithSRGBRed: r green: g blue: b alpha: a];
                                let _: () = msg_send![sidebar.view, setTintColor: col];
                            }
                        } else {
                            let _: () = msg_send![sidebar.view, setTintColor: std::ptr::null_mut::<Object>()];
                        }
                    }
                    sidebar.tint = Some(key);
                    changed = true;
                }
                if hide != sidebar.hidden {
                    let _: () = msg_send![sidebar.view, setHidden:if hide { YES } else { NO }];
                    sidebar.hidden = hide;
                    changed = true;
                }
            }
            if changed {
                window.present_next_frame_in_transaction();
            }
        }
    }
}
impl Drop for SidebarView {
    fn drop(&mut self) { unsafe {
        let _: () = msg_send![self.view, removeFromSuperview];
        let _: () = msg_send![self.view, release];
    } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_tint_curve_is_none_at_extremes_and_monotonic() {
        assert!(glass_tint_rgba(0.0, false, None).is_none());
        assert!(glass_tint_rgba(0.01, true, None).is_none());
        assert!(glass_tint_rgba(1.0, false, None).is_none());
        assert!(glass_tint_rgba(0.999, true, None).is_none());
        for dark in [false, true] {
            let mut prev = 0.0;
            for step in [0.05, 0.25, 0.50, 0.75, 0.95] {
                let c = glass_tint_rgba(step, dark, None).unwrap();
                assert!(c[3] > prev && c[3] < 1.0, "dark={dark} step={step} a={}", c[3]);
                prev = c[3];
            }
        }
        let plain = glass_tint_rgba(0.5, false, None).unwrap();
        let tinted = glass_tint_rgba(0.5, false, Some(0x3a85f7)).unwrap();
        assert!(tinted[0] < plain[0] && tinted[2] >= plain[2] - 0.01);
    }

    #[test]
    fn glass_frame_width_underlaps_sidebar_and_clamps_full_window() {
        assert_eq!(glass_frame_width(280., 1280., false), 292.);
        assert_eq!(glass_frame_width(1280., 1280., false), 1280.);
        assert_eq!(glass_frame_width(1279.5, 1280., false), 1280.);
        assert_eq!(glass_frame_width(1280., 1280., true), 0.);
        assert_eq!(glass_frame_width(0., 1280., false), 0.);
    }
}
