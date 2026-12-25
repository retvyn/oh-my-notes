use gpui::{Hsla, Rgba, WindowBackgroundAppearance, rgb};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
#[cfg(not(test))]
use std::sync::atomic::AtomicU8;

pub const DEFAULT_GLASS_OPACITY: f32 = 0.25;
pub const GLASS_TICKS: [f32; 5] = [0.0, 0.25, 0.50, 0.75, 1.0];
pub const DEFAULT_SPACE_INTENSITY: f32 = 0.7;
const NO_SPACE_TINT: u32 = u32::MAX;
static GLASS_OPACITY: AtomicU32 = AtomicU32::new(DEFAULT_GLASS_OPACITY.to_bits());
static GLASS_LIVE_SET: AtomicBool = AtomicBool::new(false);
static GLASS_WHOLE_APP: AtomicBool = AtomicBool::new(false);

#[cfg(not(test))]
mod space_state {
    use super::*;
    static TINT: AtomicU32 = AtomicU32::new(NO_SPACE_TINT);
    static INTENSITY: AtomicU32 = AtomicU32::new(DEFAULT_SPACE_INTENSITY.to_bits());
    static DARK: AtomicU8 = AtomicU8::new(0);
    pub fn load_tint() -> u32 { TINT.load(Ordering::Relaxed) }
    pub fn swap_tint(v: u32) -> u32 { TINT.swap(v, Ordering::Relaxed) }
    pub fn load_intensity() -> u32 { INTENSITY.load(Ordering::Relaxed) }
    pub fn swap_intensity(v: u32) -> u32 { INTENSITY.swap(v, Ordering::Relaxed) }
    pub fn load_dark() -> u8 { DARK.load(Ordering::Relaxed) }
    pub fn swap_dark(v: u8) -> u8 { DARK.swap(v, Ordering::Relaxed) }
}

#[cfg(test)]
mod space_state {
    use super::*;
    use std::cell::Cell;
    thread_local! {
        static TINT: Cell<u32> = const { Cell::new(NO_SPACE_TINT) };
        static INTENSITY: Cell<u32> = const { Cell::new(DEFAULT_SPACE_INTENSITY.to_bits()) };
        static DARK: Cell<u8> = const { Cell::new(0) };
    }
    pub fn load_tint() -> u32 { TINT.with(Cell::get) }
    pub fn swap_tint(v: u32) -> u32 { TINT.with(|c| c.replace(v)) }
    pub fn load_intensity() -> u32 { INTENSITY.with(Cell::get) }
    pub fn swap_intensity(v: u32) -> u32 { INTENSITY.with(|c| c.replace(v)) }
    pub fn load_dark() -> u8 { DARK.with(Cell::get) }
    pub fn swap_dark(v: u8) -> u8 { DARK.with(|c| c.replace(v)) }
}

pub fn glass() -> bool {
    #[cfg(target_os = "windows")] {
        static GLASS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *GLASS.get_or_init(|| windows_build().is_some_and(|b| b >= 22621))
    }
    #[cfg(not(target_os = "windows"))] { true }
}

#[cfg(target_os = "windows")]
pub(crate) fn windows_build() -> Option<u32> {
    let key = windows_registry::LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").ok()?;
    key.get_string("CurrentBuildNumber").ok()?.trim().parse().ok()
}

pub fn glass_opacity() -> f32 {
    if !GLASS_LIVE_SET.load(Ordering::Relaxed) {
        return crate::settings::prefs().effective_glass_opacity();
    }
    let v = f32::from_bits(GLASS_OPACITY.load(Ordering::Relaxed));
    if v.is_finite() { v.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY }
}

pub fn set_glass_opacity_live(t: f32) {
    let v = if t.is_finite() { t.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    GLASS_OPACITY.store(v.to_bits(), Ordering::Relaxed);
    GLASS_LIVE_SET.store(true, Ordering::Relaxed);
}

pub fn glass_whole_app() -> bool {
    GLASS_WHOLE_APP.load(Ordering::Relaxed)
}

pub fn set_glass_whole_app_live(on: bool) {
    GLASS_WHOLE_APP.store(on, Ordering::Relaxed);
}

pub fn note_glass_active_for(opacity: f32, whole_app: bool, has_glass: bool, is_fullscreen: bool) -> bool {
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    whole_app && has_glass && !is_fullscreen && t < 0.999
}

pub fn note_glass_active() -> bool {
    note_glass_active_for(glass_opacity(), glass_whole_app(), glass(), fullscreen())
}

pub fn note_glass_clarity() -> f32 {
    if !note_glass_active() { return 0.; }
    (1. - glass_opacity()).clamp(0., 1.)
}

pub fn native_glass_region(whole_app: bool, viewport_w: f32, sidebar_w: f32, sidebar_visible: bool, drawer: bool, is_fullscreen: bool, opacity: f32) -> (f32, bool) {
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    if whole_app {
        let hide = is_fullscreen || t >= 0.999 || viewport_w <= 0.;
        (if hide { 0. } else { viewport_w }, hide)
    } else {
        let hide = drawer || is_fullscreen || !sidebar_visible || t >= 0.999 || sidebar_w <= 0.;
        (if hide { 0. } else { sidebar_w }, hide)
    }
}

pub fn active_space_tint() -> Option<u32> {
    let raw = space_state::load_tint();
    (raw != NO_SPACE_TINT).then_some(raw & 0x00ff_ffff)
}

pub fn active_space_intensity() -> f32 {
    let v = f32::from_bits(space_state::load_intensity());
    if v.is_finite() { v.clamp(0., 1.) } else { DEFAULT_SPACE_INTENSITY }
}

#[cfg(test)]
pub fn set_active_space_tint(rgb: Option<u32>) {
    space_state::swap_tint(rgb.map_or(NO_SPACE_TINT, |v| v & 0x00ff_ffff));
}

pub fn set_active_space_theme(spec: Option<(u32, f32)>) -> bool {
    let (next_rgb, next_int) = match spec {
        Some((rgb, intensity)) => {
            let i = if intensity.is_finite() { intensity.clamp(0., 1.) } else { DEFAULT_SPACE_INTENSITY };
            (rgb & 0x00ff_ffff, i.to_bits())
        }
        None => (NO_SPACE_TINT, DEFAULT_SPACE_INTENSITY.to_bits()),
    };
    let prev_rgb = space_state::swap_tint(next_rgb);
    let prev_int = space_state::swap_intensity(next_int);
    let changed = prev_rgb != next_rgb || (next_rgb != NO_SPACE_TINT && prev_int != next_int);
    if changed { crate::themes::touch(); }
    changed
}

pub fn space_dark_override() -> Option<bool> {
    match space_state::load_dark() {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

pub fn set_space_dark_override(override_dark: Option<bool>) -> bool {
    let next = match override_dark { None => 0, Some(false) => 1, Some(true) => 2 };
    let changed = space_state::swap_dark(next) != next;
    if changed { crate::themes::touch(); }
    changed
}

pub fn active_space_surface() -> Option<crate::themes::space_theme::SpaceSurface> {
    if FORCE_LIGHT.with(|f| f.get()) { return None }
    let tint = active_space_tint()?;
    Some(crate::themes::space_theme::space_surface(tint, active_space_intensity(), dark()))
}

fn space_accent_alpha(a: f32) -> Option<Hsla> {
    let mut h: Hsla = rgb(active_space_surface()?.accent).into();
    h.a = a.clamp(0., 1.);
    Some(h)
}

pub fn glass_clarity() -> f32 {
    if !glass() || fullscreen() { return 0.; }
    (1. - glass_opacity()).clamp(0., 1.)
}

pub fn window_background_for(opacity: f32, dragging: bool, has_glass: bool, liquid_glass: bool, is_fullscreen: bool) -> WindowBackgroundAppearance {
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    if !has_glass || is_fullscreen || (!dragging && t >= 0.999) {
        return WindowBackgroundAppearance::Opaque;
    }
    if liquid_glass { WindowBackgroundAppearance::Transparent } else { WindowBackgroundAppearance::Blurred }
}

pub fn desired_window_background_for_fs(opacity: f32, dragging: bool, is_fullscreen: bool) -> WindowBackgroundAppearance {
    if crate::themes::workbench_atmosphere().is_active() {
        return WindowBackgroundAppearance::Opaque;
    }
    window_background_for(opacity, dragging, glass(), crate::native_header::has_liquid_glass(), is_fullscreen)
}

pub fn window_background_for_fs(is_fullscreen: bool) -> WindowBackgroundAppearance {
    desired_window_background_for_fs(glass_opacity(), false, is_fullscreen)
}

pub fn desired_window_background(opacity: f32, dragging: bool) -> WindowBackgroundAppearance {
    desired_window_background_for_fs(opacity, dragging, fullscreen())
}

pub fn window_background() -> WindowBackgroundAppearance {
    desired_window_background(glass_opacity(), false)
}

pub fn glass_veil_alpha(opacity: f32, dark_mode: bool, liquid_glass: bool) -> f32 {
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    if t >= 0.999 { return 1.; }
    if liquid_glass {
        if dark_mode { (0.04 + 0.96 * t.powf(1.45)).clamp(0., 1.) } else { t.powf(1.55).clamp(0., 1.) }
    } else if dark_mode {
        (0.22 + 0.78 * t.powf(1.15)).clamp(0., 1.)
    } else {
        (0.14 + 0.86 * t.powf(1.15)).clamp(0., 1.)
    }
}

pub fn note_glass_alpha(opacity: f32, dark_mode: bool, liquid_glass: bool) -> f32 {
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    if t >= 0.999 { return 1.; }
    if liquid_glass {
        if dark_mode { (0.14 + 0.86 * t.powf(1.35)).clamp(0., 1.) } else { (0.38 + 0.62 * t.powf(1.35)).clamp(0., 1.) }
    } else if dark_mode {
        (0.18 + 0.82 * t.powf(1.15)).clamp(0., 1.)
    } else {
        (0.38 + 0.62 * t.powf(1.15)).clamp(0., 1.)
    }
}

pub fn note_surface_for(base: Hsla, opacity: f32, whole_app: bool, dark_mode: bool, has_glass: bool, liquid_glass: bool, is_fullscreen: bool) -> Hsla {
    if !note_glass_active_for(opacity, whole_app, has_glass, is_fullscreen) {
        return base;
    }
    let a = note_glass_alpha(opacity, dark_mode, liquid_glass);
    Hsla { a: base.a * a, ..base }
}

pub fn note_glass_divider_for(clarity: f32, dark_mode: bool) -> Hsla {
    let cl = clarity.clamp(0., 1.);
    if dark_mode { rgbaf(255, 255, 255, 0.12 + 0.10 * cl) } else { rgbaf(0, 0, 0, 0.05 + 0.03 * cl) }
}

pub fn glass_surface_fill_for(base: Hsla, opacity: f32, whole_app: bool, dark_mode: bool, has_glass: bool, is_fullscreen: bool) -> Hsla {
    if !note_glass_active_for(opacity, whole_app, has_glass, is_fullscreen) {
        return base;
    }
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    let floor = if dark_mode { 0.46 } else { 0.48 };
    let a = (floor + (1. - floor) * t.powf(1.2)).clamp(0., 1.);
    Hsla { a: base.a.min(a), ..base }
}

pub fn glass_surface_fill(base: Hsla) -> Hsla {
    glass_surface_fill_for(base, glass_opacity(), glass_whole_app(), dark(), glass(), fullscreen())
}

pub(crate) fn glass_border(base: Hsla, dark_a: f32, light_a: f32) -> Hsla {
    let cl = note_glass_clarity();
    if cl <= 0. { return base; }
    let target = if dark() { rgbaf(255, 255, 255, dark_a) } else { rgbaf(0, 0, 0, light_a) };
    blend_hsla(base, target, cl)
}

pub fn glass_quote_bar(base: Hsla) -> Hsla {
    let cl = note_glass_clarity();
    if cl <= 0. { return base; }
    blend_hsla(base, Theme::quote_bar(), 0.55 * cl)
}

pub(crate) fn blend_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0., 1.);
    let (ra, rb) = (Rgba::from(a), Rgba::from(b));
    Rgba { r: ra.r + (rb.r - ra.r) * t, g: ra.g + (rb.g - ra.g) * t, b: ra.b + (rb.b - ra.b) * t, a: ra.a + (rb.a - ra.a) * t }.into()
}

fn blend_space_tint(base: Hsla, tint: u32, weight: f32) -> Hsla {
    let b = Rgba::from(base);
    let tr = ((tint >> 16) & 0xff) as f32 / 255.;
    let tg = ((tint >> 8) & 0xff) as f32 / 255.;
    let tb = (tint & 0xff) as f32 / 255.;
    Rgba { r: b.r + (tr - b.r) * weight, g: b.g + (tg - b.g) * weight, b: b.b + (tb - b.b) * weight, a: b.a }.into()
}

pub fn window_surface(opacity: f32, dark_mode: bool, has_glass: bool, liquid_glass: bool, is_fullscreen: bool, space_tint: Option<u32>) -> Hsla {
    let t = if opacity.is_finite() { opacity.clamp(0., 1.) } else { DEFAULT_GLASS_OPACITY };
    let alpha = if !has_glass || is_fullscreen || t >= 0.999 { 1. } else { glass_veil_alpha(t, dark_mode, liquid_glass) };
    let base = with_dark(dark_mode, || ca(craft::WINDOW, alpha));
    match space_tint {
        Some(hex) => blend_space_tint(base, hex, 0.18),
        None => base,
    }
}

pub fn sidebar_glass_text_for(clarity: f32, dark_mode: bool) -> Hsla {
    let cl = clarity.clamp(0., 1.);
    with_dark(dark_mode, || if dark_mode { crate::design::color::foreground() } else { ca(craft::N900, 0.85 + 0.13 * cl) })
}

pub fn sidebar_glass_hover_for(clarity: f32, dark_mode: bool) -> Hsla {
    let cl = clarity.clamp(0., 1.);
    if dark_mode { rgbaf(255, 255, 255, 0.055 + 0.045 * cl) } else { with_dark(false, || ca(craft::N1000, 0.045 + 0.030 * cl)) }
}

pub fn sidebar_glass_selected_for(clarity: f32, dark_mode: bool) -> Hsla {
    let cl = clarity.clamp(0., 1.);
    if dark_mode { rgbaf(255, 255, 255, 0.080 + 0.070 * cl) } else { with_dark(false, || ca(craft::N1000, 0.072 + 0.038 * cl)) }
}

pub fn sidebar_glass_chevron_for(clarity: f32, dark_mode: bool) -> Hsla {
    let cl = clarity.clamp(0., 1.);
    with_dark(dark_mode, || if dark_mode { crate::design::color::foreground() } else { mix(craft::N600, craft::N800, 0.45 * cl) })
}

static DARK: AtomicBool = AtomicBool::new(false);
thread_local! {
    static FORCE_LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SCHEME: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static ADAPTED: std::cell::RefCell<std::collections::HashMap<[u32; 4], Hsla>> = std::cell::RefCell::new(std::collections::HashMap::new());
    static MARKED: std::cell::RefCell<std::collections::HashMap<[u32; 4], Hsla>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

pub fn base_dark() -> bool {
    if FORCE_LIGHT.with(|f| f.get()) { return false }
    SCHEME.with(|s| s.get()).unwrap_or_else(|| DARK.load(Ordering::Relaxed))
}
pub fn dark() -> bool {
    if FORCE_LIGHT.with(|f| f.get()) { return false }
    if let Some(on) = SCHEME.with(|s| s.get()) { return on }
    space_dark_override().unwrap_or_else(|| DARK.load(Ordering::Relaxed))
}

static FULLSCREEN: AtomicBool = AtomicBool::new(false);
pub fn fullscreen() -> bool { FULLSCREEN.load(Ordering::Relaxed) }
pub fn set_fullscreen(on: bool) -> bool {
    let changed = FULLSCREEN.swap(on, Ordering::Relaxed) != on;
    if changed { crate::themes::touch(); }
    changed
}
pub fn set_dark(on: bool) -> bool { DARK.swap(on, Ordering::Relaxed) != on }
pub fn with_dark<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = SCHEME.with(|s| s.replace(Some(on)));
    let r = f();
    SCHEME.with(|s| s.set(was));
    r
}
pub fn light<R>(f: impl FnOnce() -> R) -> R {
    let was = FORCE_LIGHT.with(|l| l.replace(true));
    let r = f();
    FORCE_LIGHT.with(|l| l.set(was));
    r
}

pub fn adapt(c: Hsla) -> Hsla {
    if !dark() { return c }
    let key = [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()];
    if let Some(d) = ADAPTED.with(|m| m.borrow().get(&key).copied()) { return d }
    let d = to_dark(c);
    ADAPTED.with(|m| m.borrow_mut().insert(key, d));
    d
}

fn to_dark(c: Hsla) -> Hsla {
    let Rgba { r, g, b, a } = Rgba::from(c);
    let [ll, oa, ob] = oklab(r, g, b);
    let chroma = (oa * oa + ob * ob).sqrt();
    let mirror = (1.137 - 0.907 * ll).clamp(0., 1.);
    let t = ((chroma - 0.04) / 0.10).clamp(0., 1.);
    let t = t * t * (3. - 2. * t);
    let l2 = mirror + (ll.clamp(0.62, 0.86) - mirror) * t;
    srgb(l2, oa, ob, a)
}

fn luminance(c: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = Rgba::from(c);
    let ch = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)
}

pub fn lift(c: Hsla, min: f32) -> Hsla {
    if !dark() { return c }
    let pc = Rgba::from(adapt(gpui::white()));
    let page = luminance(pc.into());
    let Rgba { r, g, b, a } = Rgba::from(c);
    let over = |v: f32, p: f32| p + (v - p) * a;
    let c: Hsla = Rgba { r: over(r, pc.r), g: over(g, pc.g), b: over(b, pc.b), a: 1. }.into();
    let reads = |x: Hsla, m: f32| (luminance(x) + 0.05) / (page + 0.05) >= m;
    if reads(c, min) { return c }
    let min = min * 1.15;
    let reads = |x: Hsla| reads(x, min);
    let Rgba { r, g, b, a } = Rgba::from(c);
    let [l, oa, ob] = oklab(r, g, b);
    let mut up = l;
    while up < 0.98 {
        up = (up + 0.01).min(0.98);
        let x = srgb(up, oa, ob, a);
        if reads(x) { return x }
    }
    srgb(0.98, oa, ob, a)
}

fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

pub fn lift_on(fg: Hsla, bg: Hsla, min: f32) -> Hsla {
    if contrast(fg, bg) >= min { return fg }
    let Rgba { r, g, b, a } = Rgba::from(fg);
    let [l, oa, ob] = oklab(r, g, b);
    let mut up = l;
    while up < 0.98 {
        up = (up + 0.01).min(0.98);
        let x = srgb(up, oa, ob, a);
        if contrast(x, bg) >= min * 1.15 { return x }
    }
    srgb(0.98, oa, ob, a)
}

pub fn under_white(fill: Hsla, min: f32) -> Hsla {
    let w: Hsla = gpui::white();
    if contrast(fill, w) >= min { return fill }
    let Rgba { r, g, b, a } = Rgba::from(fill);
    let [l, oa, ob] = oklab(r, g, b);
    let mut down = l;
    while down > 0.2 {
        down -= 0.01;
        let x = srgb(down, oa, ob, a);
        if contrast(x, w) >= min * 1.1 { return x }
    }
    srgb(0.2, oa, ob, a)
}

const DARK_MARKS: [(&str, (u8, u8, u8, f32), (u8, u8, u8, f32)); 8] = [
    ("gray", (80, 80, 80, 0.5), (95, 95, 95, 0.6)),
    ("gray-faint", (67, 67, 67, 0.4), (67, 67, 67, 0.4)),
    ("red", (240, 91, 86, 0.28), (240, 91, 86, 0.47)),
    ("orange", (242, 150, 44, 0.22), (242, 150, 44, 0.36)),
    ("yellow", (245, 226, 49, 0.16), (245, 226, 49, 0.26)),
    ("green", (84, 194, 72, 0.22), (84, 194, 72, 0.36)),
    ("blue", (76, 136, 255, 0.28), (76, 136, 255, 0.46)),
    ("purple", (151, 98, 245, 0.31), (151, 98, 245, 0.51)),
];

pub fn dark_mark(hue: &str, strong: bool) -> Option<Hsla> {
    let &(_, l, s) = DARK_MARKS.iter().find(|m| m.0 == hue)?;
    let (r, g, b, a) = if strong { s } else { l };
    let Rgba { r: pr, g: pg, b: pb, .. } = Rgba::from(adapt(gpui::white()));
    let m = |v: u8, p: f32| p + (v as f32 / 255. - p) * a;
    Some(Rgba { r: m(r, pr), g: m(g, pg), b: m(b, pb), a: 1. }.into())
}

pub fn mark(c: Hsla) -> Hsla {
    if !dark() { return c }
    let key = [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()];
    if let Some(d) = MARKED.with(|m| m.borrow().get(&key).copied()) { return d }
    let Rgba { r, g, b, a } = Rgba::from(c);
    let over = |v: f32| 1. + (v - 1.) * a;
    let [l, oa, ob] = oklab(over(r), over(g), over(b));
    let hue_of = |oa: f32, ob: f32| ob.atan2(oa);
    let name = if (oa * oa + ob * ob).sqrt() < 0.02 { "gray" } else {
        let h = hue_of(oa, ob);
        let gap = |x: f32| { let d = (x - h).abs() % std::f32::consts::TAU; d.min(std::f32::consts::TAU - d) };
        DARK_MARKS.iter().skip(2).min_by(|x, y| {
            let at = |m: &(&str, (u8, u8, u8, f32), (u8, u8, u8, f32))| { let (r, g, b, _) = m.2; let [_, a, b] = oklab(r as f32 / 255., g as f32 / 255., b as f32 / 255.); gap(hue_of(a, b)) };
            at(x).total_cmp(&at(y))
        }).map_or("gray", |m| m.0)
    };
    let d = dark_mark(name, l < 0.86).unwrap_or(c);
    MARKED.with(|m| m.borrow_mut().insert(key, d));
    d
}

pub fn on_mark(c: Hsla, bg: Hsla) -> Hsla {
    if !dark() { return c }
    lift_on(lift(c, 4.5), bg, 4.5)
}

#[allow(clippy::excessive_precision)]
fn oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s]
}
#[allow(clippy::excessive_precision)]
fn lrgb(l: f32, oa: f32, ob: f32) -> [f32; 3] {
    let l_ = l + 0.3963377774 * oa + 0.2158037573 * ob;
    let m_ = l - 0.1055613458 * oa - 0.0638541728 * ob;
    let s_ = l - 0.0894841775 * oa - 1.2914855480 * ob;
    let (l_, m_, s_) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_, -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_, -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_]
}
fn srgb(l: f32, oa: f32, ob: f32, a: f32) -> Hsla {
    let [r, g, b] = lrgb(l, oa, ob);
    let enc = |v: f32| { let v = v.clamp(0., 1.); if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 } };
    Rgba { r: enc(r), g: enc(g), b: enc(b), a }.into()
}

pub fn c(hex: u32) -> Hsla {
    adapt(rgb(hex).into())
}

pub fn raised(light: Hsla) -> Hsla {
    if dark() {
        active_space_surface().map_or_else(|| rgbaf(0x2c, 0x2c, 0x2e, 1.), |s| rgb(s.overlay).into())
    } else {
        light
    }
}

pub fn rgbaf(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }.into()
}

pub fn ta(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    adapt(rgbaf(r, g, b, a))
}

pub fn ca(hex: u32, a: f32) -> Hsla {
    ta((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, a)
}

pub fn mix(a: u32, b: u32, t: f32) -> Hsla {
    let ch = |s: u32| -> (f32, f32) { (((a >> s) & 0xff) as f32, ((b >> s) & 0xff) as f32) };
    let m = |(x, y): (f32, f32)| (x + (y - x) * t).round() as u8;
    ta(m(ch(16)), m(ch(8)), m(ch(0)), 1.)
}

pub mod craft {
    pub const N00: u32 = 0xffffff;
    pub const N100: u32 = 0xf7f7f7;
    pub const N200: u32 = 0xf1f2f3;
    pub const N300: u32 = 0xeaebeb;
    pub const N350: u32 = 0xdedfe0;
    pub const N400: u32 = 0xc9cacb;
    pub const N500: u32 = 0x9c9fa0;
    pub const N600: u32 = 0x737477;
    pub const N650: u32 = 0x5d6064;
    pub const N800: u32 = 0x303335;
    pub const N900: u32 = 0x1f2225;
    pub const N950: u32 = 0x141517;
    pub const N1000: u32 = 0x000000;
    pub const B50: u32 = 0xf0f5fe;
    pub const B100: u32 = 0xe3edfd;
    pub const B200: u32 = 0xc6dafc;
    pub const B300: u32 = 0x9cc0fa;
    pub const B400: u32 = 0x5d99f8;
    pub const B500: u32 = 0x3a85f7;
    pub const B600: u32 = 0x2f74e0;
    pub const B700: u32 = 0x2660c0;
    pub const R50: u32 = 0xfef2f2;
    pub const R100: u32 = 0xffe2e2;
    pub const R200: u32 = 0xffc9c9;
    pub const R300: u32 = 0xffa2a2;
    pub const R350: u32 = 0xff6467;
    pub const R400: u32 = 0xfb2c36;
    pub const R500: u32 = 0xe7000b;
    pub const R600: u32 = 0xc10007;
    pub const O50: u32 = 0xfff7ed;
    pub const O100: u32 = 0xffedd4;
    pub const O200: u32 = 0xffd6a8;
    pub const O300: u32 = 0xffb86a;
    pub const O350: u32 = 0xff8904;
    pub const O400: u32 = 0xff6900;
    pub const O500: u32 = 0xf54900;
    pub const O600: u32 = 0xca3500;

    pub mod old {
        pub const G500: u32 = 0x00c950;
        pub const O500: u32 = 0xfe9a00;
    }

    pub const WINDOW: u32 = 0xeff0f1;
}

pub const SYSTEM_FONT: &str = ".SystemUIFont";
pub const NUMERAL_FONT: &str = "Helvetica Neue";
#[cfg(not(target_os = "windows"))]
pub const MONO_FONT: &str = ".AppleSystemUIFontMonospaced";
#[cfg(target_os = "windows")]
pub const MONO_FONT: &str = "Consolas";

pub struct Theme;

impl Theme {
    pub fn text() -> Hsla {
        let base = c(craft::N900);
        let cl = note_glass_clarity();
        if cl > 0. {
            let target = if dark() { rgbaf(245, 245, 247, 1.) } else { c(craft::N950) };
            return blend_hsla(base, target, cl);
        }
        base
    }
    pub fn text_caption() -> Hsla {
        let base = if dark() { crate::design::color::muted_foreground() } else { c(craft::N600) };
        let cl = note_glass_clarity();
        if cl > 0. {
            let target = if dark() { rgbaf(214, 214, 220, 1.) } else { c(craft::N950) };
            return blend_hsla(base, target, if dark() { 0.68 } else { 0.78 } * cl);
        }
        base
    }
    pub fn text_placeholder() -> Hsla { c(craft::N500) }
    pub fn block_placeholder() -> Hsla { ca(craft::N900, 0.25) }
    pub fn text_disabled() -> Hsla { ca(craft::N900, if dark() { 0.4 } else { 0.3 }) }
    pub fn text_code() -> Hsla {
        let base = c(craft::N800);
        let cl = note_glass_clarity();
        if cl > 0. {
            let target = if dark() { rgbaf(240, 240, 244, 1.) } else { c(craft::N950) };
            return blend_hsla(base, target, 0.6 * cl);
        }
        base
    }
    pub fn link() -> Hsla { active_space_surface().map_or_else(|| lift(mix(0x0087ff, craft::N900, 0.5), 4.5), |s| rgb(s.accent).into()) }
    pub fn link_hover() -> Hsla { active_space_surface().map_or_else(|| lift(mix(0x0087ff, craft::N900, 0.65), 4.5), |s| rgb(s.accent_hover).into()) }
    pub fn primary() -> Hsla { active_space_surface().map_or_else(|| c(craft::B500), |s| rgb(s.accent).into()) }
    pub fn primary_500() -> Hsla { active_space_surface().map_or_else(|| c(craft::B500), |s| rgb(s.accent).into()) }
    pub fn primary_fill_1() -> Hsla { c(craft::B50) }
    pub fn bg_body() -> Hsla { active_space_surface().map_or_else(|| c(craft::N00), |s| rgb(s.paper).into()) }
    pub fn note_surface_with(base: Hsla) -> Hsla {
        note_surface_for(base, glass_opacity(), glass_whole_app(), dark(), glass(), crate::native_header::has_liquid_glass(), fullscreen())
    }
    pub fn note_surface() -> Hsla { Self::note_surface_with(Self::bg_body()) }
    pub fn settings_surface() -> Hsla { Self::note_surface_with(Self::bg_body()) }
    pub fn note_glass_divider() -> Hsla { note_glass_divider_for(glass_clarity(), dark()) }
    pub fn bg_overlay() -> Hsla { glass_surface_fill(active_space_surface().map_or_else(|| c(craft::N100), |s| rgb(s.overlay).into())) }
    pub fn line_divider() -> Hsla { ca(craft::N1000, 0.06 + note_glass_clarity() * if dark() { 0.08 } else { 0.05 }) }
    pub fn line_border() -> Hsla { ca(craft::N1000, 0.08 + note_glass_clarity() * if dark() { 0.08 } else { 0.05 }) }
    pub fn line_sheet() -> Hsla { ca(craft::N1000, 0.14) }
    pub fn ring_sheet() -> Hsla { ca(craft::N1000, 0.07) }
    pub fn fill_hover() -> Hsla { ca(craft::N1000, 0.045) }
    pub fn fill_hover_strong() -> Hsla { ca(craft::N1000, 0.06) }
    pub fn fill_pressed() -> Hsla { ca(craft::N1000, 0.09) }
    pub fn fill_turninto_active() -> Hsla { c(craft::B100) }
    pub fn selection() -> Hsla { space_accent_alpha(if dark() { 0.29 } else { 0.22 }).unwrap_or_else(|| ca(craft::B500, 0.24)) }
    pub fn block_hover() -> Hsla { space_accent_alpha(0.08).unwrap_or_else(|| ca(craft::B500, 0.08)) }
    pub fn block_selected() -> Hsla { space_accent_alpha(0.14).unwrap_or_else(|| ca(craft::B500, 0.14)) }
    pub fn handle_active() -> Hsla { ca(craft::N1000, 0.06) }
    pub fn size_cell() -> Hsla { c(craft::N100) }
    pub fn size_cell_border() -> Hsla { c(craft::N300) }
    pub fn size_cell_active() -> Hsla { c(craft::B300) }
    pub fn size_cell_disabled() -> Hsla { c(craft::B100) }
    pub fn swatch_border() -> Hsla { ca(craft::N1000, 0.08) }
    pub fn block_bg_area() -> Hsla { ca(craft::N1000, 0.03) }
    pub fn todo_done() -> Hsla { ca(craft::N900, 0.5 + 0.28 * note_glass_clarity()) }
    pub fn shadow() -> Hsla { ca(craft::N1000, 0.08) }
    pub fn code_hover_ring() -> Hsla { space_accent_alpha(0.35).unwrap_or_else(|| ca(craft::B500, 0.35)) }
    pub fn quote_bar() -> Hsla { ca(craft::N900, 0.82 + 0.14 * note_glass_clarity()) }
    pub fn caret() -> Hsla { active_space_surface().map_or_else(|| c(craft::B500), |s| rgb(s.accent).into()) }
    pub fn pinned() -> Hsla { active_space_surface().map_or_else(|| c(craft::B500), |s| rgb(s.accent).into()) }
    pub fn table_header() -> Hsla { glass_surface_fill(active_space_surface().map_or_else(|| c(0xf8f8f8), |s| rgb(s.overlay).into())) }
    pub fn table_line() -> Hsla { ca(craft::N1000, 0.09 + note_glass_clarity() * if dark() { 0.08 } else { 0.05 }) }
    pub fn table_bar_hover() -> Hsla { c(craft::N350) }
    pub fn table_bar_selected() -> Hsla { c(craft::B200) }
    pub fn danger_bar() -> Hsla { c(craft::R350) }
    pub fn danger_cell() -> Hsla { c(craft::R50) }
    pub fn danger() -> Hsla { c(craft::R500) }
    pub fn spelling() -> Hsla { c(craft::R400) }
    pub fn grammar() -> Hsla { c(craft::old::G500) }

    pub fn window() -> Hsla {
        window_surface(glass_opacity(), dark(), glass(), crate::native_header::has_liquid_glass(), fullscreen(), active_space_tint())
    }

    pub fn sidebar_text() -> Hsla { if dark() { crate::design::color::foreground() } else { ca(craft::N900, 0.85) } }
    pub fn sidebar_text_on() -> Hsla { if dark() { crate::design::color::foreground() } else { Theme::text() } }
    pub fn sidebar_hover() -> Hsla { ca(craft::N1000, 0.045) }
    pub fn sidebar_selected() -> Hsla { ca(craft::N1000, 0.072) }
    pub fn sidebar_glass_text() -> Hsla { sidebar_glass_text_for(glass_clarity(), dark()) }
    pub fn sidebar_glass_hover() -> Hsla { sidebar_glass_hover_for(glass_clarity(), dark()) }
    pub fn sidebar_glass_selected() -> Hsla { sidebar_glass_selected_for(glass_clarity(), dark()) }
    pub fn sidebar_glass_chevron() -> Hsla { sidebar_glass_chevron_for(glass_clarity(), dark()) }
    pub fn sidebar_drop() -> Hsla { ca(craft::N1000, 0.05) }
    pub fn sidebar_drop_slot() -> Hsla { ca(craft::N1000, 0.08) }
    pub fn sidebar_field_edge() -> Hsla { space_accent_alpha(0.6).unwrap_or_else(|| ca(craft::B500, 0.6)) }
    pub fn sidebar_field_ring() -> Hsla { space_accent_alpha(0.16).unwrap_or_else(|| ca(craft::B500, 0.16)) }
    pub fn sidebar_landed() -> Hsla { ca(craft::N1000, 0.07) }
    pub fn sidebar_chevron() -> Hsla { if dark() { crate::design::color::foreground() } else { Theme::text_caption() } }
    pub fn sidebar_section() -> Hsla { if dark() { crate::design::color::foreground() } else { c(0x333739) } }
    pub fn icon() -> Hsla { if dark() { crate::design::color::foreground() } else { rgb(0x191919).into() } }
    pub fn icon_muted() -> Hsla { if dark() { crate::design::color::muted_foreground() } else { rgb(0x191919).into() } }
    pub fn button_border() -> Hsla { ca(craft::N1000, 0.075) }
    pub fn code_chip() -> Hsla { glass_surface_fill(active_space_surface().map_or_else(|| c(0xf8f8f8), |s| rgb(s.overlay).into())) }

    pub fn comment_bg() -> Hsla { space_accent_alpha(if dark() { 0.16 } else { 0.12 }).unwrap_or_else(|| ca(craft::B500, if dark() { 0.16 } else { 0.12 })) }
    pub fn comment_bg_active() -> Hsla { space_accent_alpha(if dark() { 0.26 } else { 0.2 }).unwrap_or_else(|| ca(craft::B500, if dark() { 0.26 } else { 0.2 })) }
    pub fn comment_line() -> Hsla { space_accent_alpha(if dark() { 0.8 } else { 0.9 }).unwrap_or_else(|| ca(craft::B500, if dark() { 0.8 } else { 0.9 })) }
    pub fn code_chip_border() -> Hsla { glass_border(active_space_surface().map_or_else(|| c(0xe2e3e3), |s| rgb(s.divider).into()), 0.16, 0.14) }
    pub fn code_bg() -> Hsla { glass_surface_fill(active_space_surface().map_or_else(|| c(0xfbfbfb), |s| rgb(s.overlay).into())) }
    pub fn code_gutter() -> Hsla {
        if note_glass_clarity() > 0. {
            return if dark() { rgbaf(255, 255, 255, 0.04) } else { rgbaf(0, 0, 0, 0.035) };
        }
        active_space_surface().map_or_else(|| c(0xf8f8f8), |s| rgb(s.overlay).into())
    }
    pub fn code_gutter_line() -> Hsla { glass_border(active_space_surface().map_or_else(|| c(0xe8e8e8), |s| rgb(s.divider).into()), 0.12, 0.10) }
    pub fn code_border() -> Hsla { glass_border(active_space_surface().map_or_else(|| c(0xeaebeb), |s| rgb(s.divider).into()), 0.16, 0.13) }
    pub fn code_line_number() -> Hsla {
        let base = c(0xc2c2c3);
        let cl = note_glass_clarity();
        if cl > 0. {
            let target = if dark() { rgbaf(184, 188, 196, 1.) } else { c(craft::N800) };
            return blend_hsla(base, target, 0.85 * cl);
        }
        base
    }
    pub fn caption() -> Hsla {
        let base = c(0x7e8287);
        let cl = note_glass_clarity();
        if cl > 0. {
            let target = if dark() { rgbaf(214, 214, 220, 1.) } else { c(craft::N950) };
            return blend_hsla(base, target, 0.78 * cl);
        }
        base
    }
    pub fn menu_highlight() -> Hsla { active_space_surface().map_or_else(|| c(craft::B500), |s| rgb(s.accent).into()) }
    pub fn popover_bg() -> Hsla { c(0xfafafa) }
    pub fn separator_dots() -> Hsla { ca(craft::N900, 0.5 + 0.22 * note_glass_clarity()) }
    pub fn todo_box() -> Hsla { ca(craft::N1000, 0.22) }
    pub fn code_text() -> Hsla {
        let base = c(0x4c4d50);
        let cl = note_glass_clarity();
        if cl > 0. {
            let target = if dark() { rgbaf(232, 232, 236, 1.) } else { c(craft::N900) };
            return blend_hsla(base, target, 0.5 * cl);
        }
        base
    }
}

pub fn ui_font_px(pref: &str) -> f32 {
    match pref { "small" => 12., "large" => 15., _ => 13. }
}

pub fn set_ui_font(pref: &str) {
    crate::design::set_ui_font(ui_font_px(pref));
}

pub fn ui_font() -> f32 {
    let px = ui_font_px(&crate::settings::prefs().ui_font);
    if crate::design::ui_font() != px { crate::design::set_ui_font(px); }
    px
}

pub fn ui_font_small() -> f32 { (ui_font() - 1.).max(11.) }

static UI_FAMILY: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);

pub fn set_ui_family(family: &str) { crate::fonts::store(&UI_FAMILY, family) }

pub fn ui_family() -> &'static str { UI_FAMILY.read().unwrap().unwrap_or(SYSTEM_FONT) }

pub const DOC_UI_FONT: &str = SYSTEM_FONT;

mod hue {
    pub const fn of(h: &str) -> Option<(u32, u32, u32, u32, u32, u32)> {
        Some(match h.as_bytes() {
            b"gray" => (0x868b90, 0xb8c0c5, 0xf5f5f5, 0xebebeb, 0xe0e0e0, 0x9ea4aa),
            b"red" => (0xcb0424, 0xff9898, 0xfef2f2, 0xffe2e2, 0xffc9c9, 0xef052a),
            b"orange" => (0xd97c00, 0xffb86a, 0xfff7ed, 0xffedd4, 0xffd6a8, 0xff9200),
            b"yellow" => (0xd4a100, 0xfff100, 0xfefce8, 0xfef9c2, 0xfff085, 0xf9bd00),
            b"green" => (0x008658, 0x39ff91, 0xecfdf5, 0xd0fae5, 0xa4f4cf, 0x009e68),
            b"blue" => (0x003fa1, 0x72c2ff, 0xeff6ff, 0xdbeafe, 0xbedbff, 0x004abd),
            b"purple" => (0x4a00d9, 0xc49bff, 0xf5f3ff, 0xede9fe, 0xddd6ff, 0x5700ff),
            _ => return None,
        })
    }
}

fn split(name: &str) -> Option<(&str, bool)> {
    if let Some(h) = name.strip_prefix("light-") {
        return Some((h, false));
    }
    if let Some(h) = name.strip_prefix("medium-") {
        return Some((h, true));
    }
    hue::of(name).map(|_| (name, true))
}

pub fn text_color(name: &str) -> Option<Hsla> {
    hue::of(name).map(|h| lift(c(h.0), 4.5)).or_else(|| custom(name).map(|v| lift(c(v), 4.5)))
}

fn custom(name: &str) -> Option<u32> {
    crate::palette::custom(name).map(|v| (v.r as u32) << 16 | (v.g as u32) << 8 | v.b as u32)
}

pub fn bg_color(name: &str) -> Option<Hsla> {
    if let Some(v) = custom(name) { return Some(c(v)) }
    let (h, strong) = split(name)?;
    let m = hue::of(h)?;
    let (r, g, b) = ((m.1 >> 16) as u8, (m.1 >> 8) as u8, m.1 as u8);
    if dark() { return dark_mark(h, strong) }
    Some(rgbaf(r, g, b, if strong { 0.65 } else { 0.35 }))
}

pub fn block_bg(name: &str) -> Option<Hsla> {
    if let Some(v) = custom(name) { return Some(c(v)) }
    let (h, strong) = split(name)?;
    let m = hue::of(h)?;
    Some(if strong { mix(m.5, craft::N00, 0.85) } else { mix(m.5, craft::N00, 0.925) })
}

pub fn callout_bg(name: &str) -> Option<Hsla> {
    block_bg(name)
}

pub fn callout_border(name: &str) -> Option<Hsla> {
    let h = name.strip_prefix("light-").or_else(|| name.strip_prefix("medium-")).unwrap_or(name);
    let h = if h == "neutral" { "gray" } else { h };
    hue::of(h).map(|m| c(m.4))
}

pub fn callout_border_swatch(name: &str) -> Option<Hsla> {
    hue::of(name).map(|m| c(m.5))
}

pub const SIDEBAR_WIDTH: f32 = 280.0;
pub const SIDEBAR_MIN: f32 = 240.0;
pub const SIDEBAR_MAX: f32 = 800.0;
pub const SIDEBAR_MIN_CONTENT: f32 = 540.0;
pub fn traffic_lights() -> bool { cfg!(target_os = "macos") }
pub fn traffic_lights_w() -> f32 { if traffic_lights() { 92.0 } else { 12.0 } }

pub struct BlockMetrics {
    pub size: f32,
    pub line_height: f32,
    pub mt: f32,
    pub mb: f32,
}

pub fn heading_metrics(level: u8) -> BlockMetrics {
    let (size, lh, mt, mb) = match level {
        1 => (21.0, 27.0, 48.0, 16.0),
        2 => (19.0, 25.0, 36.0, 16.0),
        3 => (18.0, 24.0, 28.0, 12.0),
        4 => (16.0, 25.0, 16.0, 16.0),
        _ => (15.0, 22.0, 13.0, 13.0),
    };
    BlockMetrics { size, line_height: lh, mt, mb }
}

pub const BODY_SIZE: f32 = 15.0;
pub const BLOCK_GAP: f32 = 13.0;

pub fn heading_weight(level: u8) -> gpui::FontWeight {
    if level <= 2 { gpui::FontWeight::BOLD } else { gpui::FontWeight::SEMIBOLD }
}

pub const TITLE: BlockMetrics = BlockMetrics { size: 34.0, line_height: 55.25, mt: 0.0, mb: 0.0 };

#[cfg(test)]
mod mark_tests {
    use super::*;
    static GLASS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn dark_highlights_read_and_stay_apart() {
        let _guard = GLASS_TEST_LOCK.lock().unwrap();
        let hues = ["gray", "red", "orange", "yellow", "green", "blue", "purple"];
        let light: Vec<_> = hues.iter().map(|h| (bg_color(&format!("light-{h}")).unwrap(), bg_color(h).unwrap())).collect();
        assert_eq!(light[1].0, rgbaf(0xff, 0x98, 0x98, 0.35), "light look unchanged");
        with_dark(true, || {
            let (ink, page) = (Theme::text(), adapt(gpui::white()));
            let mut strong = vec![];
            for h in hues {
                let (l, s) = (bg_color(&format!("light-{h}")).unwrap(), bg_color(h).unwrap());
                assert!(contrast(ink, l) >= 4.5 && contrast(ink, s) >= 4.5, "{h}: ink {:.2} / {:.2}", contrast(ink, l), contrast(ink, s));
                assert!(contrast(l, page) >= 1.15, "{h}: light {:.2} off the page", contrast(l, page));
                assert!(contrast(s, page) >= 1.4, "{h}: strong {:.2} off the page", contrast(s, page));
                assert!(contrast(s, l) >= 1.12, "{h}: rows {:.2} apart", contrast(s, l));
                let red = on_mark(text_color("red").unwrap(), s);
                assert!(contrast(red, s) >= 4.5, "{h}: red text on it {:.2}", contrast(red, s));
                strong.push(s);
            }
            for i in 1..strong.len() { for j in i + 1..strong.len() {
                let (Rgba { r, g, b, .. }, Rgba { r: r2, g: g2, b: b2, .. }) = (Rgba::from(strong[i]), Rgba::from(strong[j]));
                let ([_, a1, b1], [_, a2, b2]) = (oklab(r, g, b), oklab(r2, g2, b2));
                assert!(((a1 - a2).powi(2) + (b1 - b2).powi(2)).sqrt() > 0.03, "{} / {} too alike", hues[i], hues[j]);
            } }
        });
    }

    #[test]
    fn window_background_avoids_double_blur_and_reclaims_opaque() {
        assert_eq!(window_background_for(0.0, false, true, true, false), WindowBackgroundAppearance::Transparent);
        assert_eq!(window_background_for(0.5, false, true, true, false), WindowBackgroundAppearance::Transparent);
        assert_eq!(window_background_for(1.0, true, true, true, false), WindowBackgroundAppearance::Transparent);
        assert_eq!(window_background_for(1.0, false, true, true, false), WindowBackgroundAppearance::Opaque);
        assert_eq!(window_background_for(0.25, false, true, true, true), WindowBackgroundAppearance::Opaque);
        assert_eq!(window_background_for(0.25, false, true, false, false), WindowBackgroundAppearance::Blurred);
        assert_eq!(window_background_for(1.0, true, true, false, false), WindowBackgroundAppearance::Blurred);
        assert_eq!(window_background_for(1.0, false, true, false, false), WindowBackgroundAppearance::Opaque);
        assert_eq!(window_background_for(0.0, false, false, false, false), WindowBackgroundAppearance::Opaque);
    }

    #[test]
    fn glass_veil_alpha_is_monotonic_and_unsmothered_in_dark() {
        for liquid in [true, false] {
            for dark_mode in [false, true] {
                let vals: Vec<f32> = GLASS_TICKS.iter().map(|&t| glass_veil_alpha(t, dark_mode, liquid)).collect();
                for pair in vals.windows(2) {
                    assert!(pair[1] > pair[0], "liquid={liquid} dark={dark_mode} {vals:?}");
                }
                assert!((vals[4] - 1.0).abs() < 1e-6);
            }
        }
        assert!(glass_veil_alpha(0.0, false, true) < 0.001);
        assert!(glass_veil_alpha(0.0, true, true) <= 0.05);
        assert!(glass_veil_alpha(0.25, true, true) < 0.25);
        assert!(glass_veil_alpha(0.0, false, false) < 0.20);
        assert!(glass_veil_alpha(0.0, true, false) < 0.25);
    }

    #[test]
    fn space_tint_and_drawer_preserve_legible_contrast() {
        let _guard = GLASS_TEST_LOCK.lock().unwrap();
        for dark_mode in [false, true] {
            with_dark(dark_mode, || {
                let fg = if dark_mode { crate::design::color::foreground() } else { c(craft::N900) };
                for hex in [0x000000, 0xffffff, 0x3a85f7, 0xf29bbb, 0x34e895, 0xff8558] {
                    let solid = window_surface(1.0, dark_mode, true, true, false, Some(hex));
                    assert!((solid.a - 1.0).abs() < 1e-6);
                    assert!(contrast(fg, solid) >= 7.0, "dark={dark_mode} hex={hex:#06x} ratio={:.2}", contrast(fg, solid));
                }
                assert!((Theme::bg_body().a - 1.0).abs() < 1e-6);
            });
        }
        assert!(sidebar_glass_text_for(1.0, false).a > sidebar_glass_text_for(0.0, false).a);
        assert!(sidebar_glass_hover_for(1.0, false).a > sidebar_glass_hover_for(0.0, false).a);
        assert!(sidebar_glass_hover_for(1.0, true).a > sidebar_glass_hover_for(0.0, true).a);
        assert!(sidebar_glass_selected_for(1.0, false).a > sidebar_glass_selected_for(0.0, false).a);
        assert!(sidebar_glass_selected_for(1.0, true).a > sidebar_glass_selected_for(0.0, true).a);
        assert!(luminance(sidebar_glass_chevron_for(1.0, false)) < luminance(sidebar_glass_chevron_for(0.0, false)));
    }

    #[test]
    fn live_glass_and_space_tint_atomics_clamp_cleanly() {
        let _guard = GLASS_TEST_LOCK.lock().unwrap();
        let prev_t = glass_opacity();
        let prev_whole = glass_whole_app();
        let prev_tint = active_space_tint();
        set_glass_opacity_live(-0.5);
        assert_eq!(glass_opacity(), 0.0);
        set_glass_opacity_live(0.37);
        assert!((glass_opacity() - 0.37).abs() < 1e-6);
        set_glass_opacity_live(2.5);
        assert_eq!(glass_opacity(), 1.0);
        set_glass_opacity_live(f32::NAN);
        assert_eq!(glass_opacity(), DEFAULT_GLASS_OPACITY);
        set_glass_whole_app_live(true);
        assert!(glass_whole_app());
        set_glass_whole_app_live(false);
        assert!(!glass_whole_app());
        set_active_space_tint(Some(0xff3a85f7));
        assert_eq!(active_space_tint(), Some(0x3a85f7));
        set_active_space_tint(None);
        assert_eq!(active_space_tint(), None);
        set_glass_whole_app_live(prev_whole);
        set_glass_opacity_live(prev_t);
        set_active_space_tint(prev_tint);
    }

    #[test]
    fn whole_app_note_surface_curve_and_live_tokens() {
        let _guard = GLASS_TEST_LOCK.lock().unwrap();
        let prev_t = glass_opacity();
        let prev_whole = glass_whole_app();
        for liquid in [true, false] {
            for dark_mode in [false, true] {
                let base = with_dark(dark_mode, Theme::bg_body);
                for &t in &GLASS_TICKS {
                    let off = note_surface_for(base, t, false, dark_mode, true, liquid, false);
                    assert!((off.a - 1.0).abs() < 1e-6, "whole_app=false dark={dark_mode} t={t}");
                    let fs = note_surface_for(base, t, true, dark_mode, true, liquid, true);
                    assert!((fs.a - 1.0).abs() < 1e-6, "fullscreen dark={dark_mode} t={t}");
                    let no_glass = note_surface_for(base, t, true, dark_mode, false, liquid, false);
                    assert!((no_glass.a - 1.0).abs() < 1e-6, "has_glass=false dark={dark_mode} t={t}");
                }
                let alphas: Vec<f32> = GLASS_TICKS.iter().map(|&t| note_surface_for(base, t, true, dark_mode, true, liquid, false).a).collect();
                for pair in alphas.windows(2) {
                    assert!(pair[1] > pair[0], "liquid={liquid} dark={dark_mode} {alphas:?}");
                }
                let lo = if dark_mode { 0.08..=0.22 } else { 0.32..=0.42 };
                assert!(lo.contains(&alphas[0]), "liquid={liquid} dark={dark_mode} a0={}", alphas[0]);
                assert!((alphas[4] - 1.0).abs() < 1e-6);
            }
        }
        for dark_mode in [false, true] {
            with_dark(dark_mode, || {
                set_glass_whole_app_live(false);
                for &t in &[0.0, 0.5, 1.0] {
                    set_glass_opacity_live(t);
                    assert!((Theme::note_surface().a - 1.0).abs() < 1e-6);
                    assert!((Theme::settings_surface().a - 1.0).abs() < 1e-6);
                }
                if glass() && !fullscreen() {
                    set_glass_whole_app_live(true);
                    set_glass_opacity_live(0.0);
                    let a0 = Theme::note_surface().a;
                    let s0 = Theme::settings_surface().a;
                    let lo = if dark_mode { 0.08..=0.22 } else { 0.32..=0.42 };
                    assert!(lo.contains(&a0), "dark={dark_mode} a0={a0}");
                    assert!((s0 - a0).abs() < 1e-6);
                    assert!(Theme::code_bg().a < 0.7 && Theme::table_header().a < 0.7 && Theme::code_chip().a < 0.7);
                    assert!((glass_surface_fill(Theme::code_bg()).a - Theme::code_bg().a).abs() < 1e-6);
                    assert!(Theme::code_gutter().a < 0.1);
                    assert!(crate::feishu_theme::Theme::bg_overlay().a < 0.7 && crate::feishu_theme::Theme::table_header().a < 0.7);
                    let ink_glass = Theme::text();
                    let cap_glass = Theme::text_caption();
                    let feishu_cap = crate::feishu_theme::Theme::text_caption();
                    let line_num = Theme::code_line_number();
                    if dark_mode {
                        assert!(luminance(ink_glass) > 0.85, "dark ink lum={:.2}", luminance(ink_glass));
                        assert!(luminance(cap_glass) > 0.45, "dark cap lum={:.2}", luminance(cap_glass));
                        assert!(luminance(feishu_cap) > 0.45, "dark feishu cap lum={:.2}", luminance(feishu_cap));
                        assert!(luminance(line_num) > 0.35, "dark line_num lum={:.2}", luminance(line_num));
                    } else {
                        assert!(luminance(ink_glass) < 0.02, "light ink lum={:.3}", luminance(ink_glass));
                        assert!(luminance(cap_glass) < 0.06, "light cap lum={:.3}", luminance(cap_glass));
                        assert!(luminance(feishu_cap) < 0.06, "light feishu cap lum={:.3}", luminance(feishu_cap));
                        assert!(luminance(line_num) < 0.12, "light line_num lum={:.3}", luminance(line_num));
                    }
                    set_glass_opacity_live(0.5);
                    let a5 = Theme::note_surface().a;
                    let s5 = Theme::settings_surface().a;
                    assert!(a5 > a0 && a5 < 1.0, "dark={dark_mode} a0={a0} a5={a5}");
                    assert!((s5 - a5).abs() < 1e-6);
                    set_glass_opacity_live(1.0);
                    let a1 = Theme::note_surface().a;
                    let s1 = Theme::settings_surface().a;
                    assert!((a1 - 1.0).abs() < 1e-6 && (s1 - 1.0).abs() < 1e-6);
                    assert!((Theme::code_bg().a - 1.0).abs() < 1e-6);
                    assert!((Theme::bg_body().a - 1.0).abs() < 1e-6);
                }
            });
        }
        let div_dark = note_glass_divider_for(1.0, true);
        let div_light = note_glass_divider_for(1.0, false);
        assert!((div_dark.a - 0.22).abs() < 1e-5);
        assert!((div_light.a - 0.08).abs() < 1e-5);
        set_glass_whole_app_live(prev_whole);
        set_glass_opacity_live(prev_t);
    }

    #[test]
    fn native_glass_region_expands_full_window_when_whole_app() {
        assert_eq!(native_glass_region(true, 1280., 280., true, false, false, 0.25), (1280., false));
        assert_eq!(native_glass_region(true, 1280., 0., false, false, false, 0.0), (1280., false));
        assert_eq!(native_glass_region(true, 480., 0., false, true, false, 0.5), (480., false));
        assert_eq!(native_glass_region(true, 1280., 280., true, false, true, 0.25), (0., true));
        assert_eq!(native_glass_region(true, 1280., 280., true, false, false, 1.0), (0., true));
        assert_eq!(native_glass_region(false, 1280., 280., true, false, false, 0.25), (280., false));
        assert_eq!(native_glass_region(false, 1280., 0., false, false, false, 0.25), (0., true));
        assert_eq!(native_glass_region(false, 480., 280., true, true, false, 0.25), (0., true));
        assert_eq!(native_glass_region(false, 1280., 280., true, false, true, 0.25), (0., true));
        assert_eq!(native_glass_region(false, 1280., 280., true, false, false, 1.0), (0., true));
    }

    #[test]
    fn space_dark_override_and_surface_propagate_to_tokens_and_respect_export_light() {
        let prev_dark = space_dark_override();
        let prev_tint = active_space_tint();
        let prev_int = active_space_intensity();
        set_space_dark_override(None);
        set_active_space_theme(None);
        let plain_light = with_dark(false, Theme::bg_body);
        let plain_dark = with_dark(true, Theme::bg_body);

        assert!(set_space_dark_override(Some(true)));
        assert!(dark());
        assert!(!with_dark(false, dark));
        assert!(set_space_dark_override(Some(false)));
        assert!(!dark());
        assert!(with_dark(true, dark));

        assert!(set_active_space_theme(Some((0xF29BBB, 0.7))));
        let pink_light = Theme::bg_body();
        assert_ne!(pink_light, plain_light);
        assert_ne!(Theme::primary(), with_dark(false, || { set_active_space_theme(None); let p = Theme::primary(); set_active_space_theme(Some((0xF29BBB, 0.7))); p }));
        assert_eq!(light(Theme::bg_body), plain_light);
        assert!(light(active_space_surface).is_none());

        assert!(set_space_dark_override(Some(true)));
        let pink_dark = Theme::bg_body();
        assert_ne!(pink_dark, plain_dark);
        assert_ne!(pink_dark, pink_light);
        assert_ne!(Theme::note_surface(), plain_dark);
        assert_ne!(Theme::settings_surface(), plain_dark);

        set_space_dark_override(prev_dark);
        set_active_space_theme(prev_tint.map(|c| (c, prev_int)));
    }
}
