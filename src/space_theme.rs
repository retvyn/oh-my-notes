use gpui::Hsla;

pub const BRAND: [&str; 9] = ["#F2EAE4", "#F29BBB", "#A6729D", "#F25E6B", "#FF8558", "#F8D558", "#34E895", "#6CBAD9", "#666789"];
pub const BRAND_PAIRS: [&str; 9] = ["#EFF1E3", "#EFB19B", "#A6727F", "#EAAF5A", "#F0E941", "#A4F454", "#38E5E7", "#7F7EDC", "#7F6589"];
pub const PASTEL: [&str; 9] = ["#FEFBFA", "#FFE9F3", "#F1D1EC", "#FFCBD1", "#FFE0D3", "#FFF9E5", "#DEFDEB", "#DCF3FC", "#C5C6E5"];
pub const DRAB: [&str; 9] = ["#4E3A5A", "#693558", "#8F4042", "#B16D40", "#D7B35D", "#CDCCA4", "#7AA982", "#226149", "#26456B"];
pub const GREYSCALE: [&str; 9] = ["#FFFFFF", "#E6E6E6", "#CCCCCC", "#B2B2B2", "#808080", "#666666", "#333333", "#1A1A1A", "#000000"];
pub const NEW_ORDER: [usize; 9] = [7, 1, 5, 6, 3, 2, 4, 8, 0];

pub const SPACE_SYMBOLS: &[&str] = &[
    "folder", "zap", "layers", "cloud", "gamepad", "home", "laptop", "tag",
    "calendar", "check-square", "clock", "box", "code", "pie-chart", "gauge", "target",
    "trending-up", "bar-chart", "book-open", "globe", "bookmark", "server", "briefcase", "camera",
    "mic", "plane", "sparkles", "lightbulb", "coffee", "mail", "compass", "lock",
    "heart", "star", "bell", "palette", "trophy", "view-grid", "pen-line", "workflow",
];

pub fn resolved_space_symbol(sym: Option<&str>) -> &str {
    let Some(s) = sym.map(str::trim).filter(|s| !s.is_empty()) else { return "folder" };
    if crate::assets::get(&format!("icons/{s}.svg")).is_some() { s } else { "folder" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PalettePage {
    Brand,
    BrandPairs,
    Pastel,
    Drab,
    Greyscale,
}

impl PalettePage {
    pub const ALL: [Self; 5] = [Self::Brand, Self::BrandPairs, Self::Pastel, Self::Drab, Self::Greyscale];

    pub fn id(self) -> &'static str {
        match self {
            Self::Brand => "brand",
            Self::BrandPairs => "pair",
            Self::Pastel => "pastel",
            Self::Drab => "drab",
            Self::Greyscale => "grey",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Brand => crate::settings::tr("鲜明", "Brand"),
            Self::BrandPairs => crate::settings::tr("双色渐变", "Pairs"),
            Self::Pastel => crate::settings::tr("粉彩", "Pastel"),
            Self::Drab => crate::settings::tr("复古", "Muted"),
            Self::Greyscale => crate::settings::tr("中性灰", "Neutral"),
        }
    }

    pub fn swatch(self, index: usize) -> Vec<&'static str> {
        let i = index % 9;
        match self {
            Self::Brand => vec![BRAND[i]],
            Self::BrandPairs => vec![BRAND[i], BRAND_PAIRS[i]],
            Self::Pastel => vec![PASTEL[i]],
            Self::Drab => vec![DRAB[i]],
            Self::Greyscale => vec![GREYSCALE[i]],
        }
    }

    pub fn swatch_id(self, index: usize) -> String {
        format!("{}-{}", self.id(), index % 9)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpaceAppearance {
    #[default]
    Auto,
    Light,
    Dark,
}

impl SpaceAppearance {
    pub fn parse(s: &str) -> Self {
        match s {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpaceTheme {
    pub colors: Vec<u32>,
    pub intensity: f32,
    pub appearance: SpaceAppearance,
}

impl Default for SpaceTheme {
    fn default() -> Self {
        Self::for_index(0)
    }
}

impl SpaceTheme {
    pub fn for_index(n: usize) -> Self {
        let hex = BRAND[NEW_ORDER[n % NEW_ORDER.len()]];
        Self { colors: vec![parse_hex(hex).unwrap_or(0x6CBAD9)], intensity: 0.7, appearance: SpaceAppearance::Auto }
    }

    pub fn from_spec(color_spec: Option<&str>, intensity: Option<f32>) -> Self {
        let colors = color_spec.map(parse_color_spec).filter(|v| !v.is_empty()).unwrap_or_else(|| vec![0x6CBAD9]);
        Self {
            colors,
            intensity: intensity.unwrap_or(0.7).clamp(0.0, 1.0),
            appearance: SpaceAppearance::Auto,
        }
    }

    pub fn with_appearance(mut self, appearance: SpaceAppearance) -> Self {
        self.appearance = appearance;
        self
    }

    #[cfg(test)]
    pub fn to_spec(&self) -> String {
        self.colors.iter().take(3).map(|&c| format_hex(c)).collect::<Vec<_>>().join(",")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceSurface {
    pub paper: u32,
    pub overlay: u32,
    pub divider: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub selection: u32,
}

#[derive(Clone, Debug)]
pub struct SpaceLook {
    pub stops: Vec<Hsla>,
    pub accent: Hsla,
    pub surface_rgb: u32,
    pub intensity: f32,
    pub ink: Hsla,
    pub muted: Hsla,
    pub toolbar: Hsla,
    pub badge_bg: Hsla,
    pub badge_fg: Hsla,
    pub hover: Hsla,
    pub active_pill: Hsla,
    pub fav_fill: Hsla,
    pub fav_hover: Hsla,
    pub fav_active: Hsla,
    pub fav_rim: Hsla,
    pub folder_outline: Hsla,
    pub dark: bool,
}

pub const LIGHT_MIN_LUMINANCE: f64 = 0.48;
pub const DARK_BASE_RGB: u32 = 0x1F2024;
pub const LIGHT_BASE_RGB: u32 = 0xF2F3F5;

pub fn solid_alpha(intensity: f32) -> f32 {
    0.19 + 0.55 * intensity.clamp(0.0, 1.0)
}

pub fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim().strip_prefix('#')?;
    if s.len() != 6 { return None }
    u32::from_str_radix(s, 16).ok()
}

#[cfg(test)]
pub fn format_hex(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00ff_ffff)
}

pub fn preset_colors(id: &str) -> Option<Vec<u32>> {
    let (group, idx) = id.trim().split_once('-')?;
    let i: usize = idx.parse().ok()?;
    if i >= 9 { return None }
    let page = match group {
        "brand" => PalettePage::Brand,
        "pair" | "pairs" => PalettePage::BrandPairs,
        "pastel" => PalettePage::Pastel,
        "drab" | "muted" => PalettePage::Drab,
        "grey" | "gray" | "greyscale" | "neutral" => PalettePage::Greyscale,
        _ => return None,
    };
    Some(page.swatch(i).into_iter().filter_map(parse_hex).collect())
}

pub fn parse_color_spec(spec: &str) -> Vec<u32> {
    let trimmed = spec.trim();
    if let Some(p) = preset_colors(trimmed) {
        return p;
    }
    trimmed.split(',').filter_map(parse_hex).take(3).collect()
}

pub fn rgb_components(rgb: u32) -> (f64, f64, f64) {
    (((rgb >> 16) & 0xff) as f64 / 255.0, ((rgb >> 8) & 0xff) as f64 / 255.0, (rgb & 0xff) as f64 / 255.0)
}

pub fn rgb_of(r: f64, g: f64, b: f64) -> u32 {
    let ch = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (ch(r) << 16) | (ch(g) << 8) | ch(b)
}

#[cfg(test)]
pub fn luminance(rgb: u32) -> f64 {
    let (r, g, b) = rgb_components(rgb);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn rgb_to_hsb(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    let mut h = 0.0;
    if d > 1e-5 {
        h = if (mx - r).abs() < 1e-9 {
            ((g - b) / d).rem_euclid(6.0)
        } else if (mx - g).abs() < 1e-9 {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h = (h * 60.0).rem_euclid(360.0);
    }
    let s = if mx > 0.0 { d / mx } else { 0.0 };
    (h, s, mx)
}

pub fn hsb_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let h = h.rem_euclid(360.0) / 60.0;
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match (i as i32).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let h = h.rem_euclid(1.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let q = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = q * (1.0 - ((h * 6.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - q * 0.5;
    let (rr, gg, bb) = match (h * 6.0).floor() as i32 % 6 {
        0 => (q, x, 0.0),
        1 => (x, q, 0.0),
        2 => (0.0, q, x),
        3 => (0.0, x, q),
        4 => (x, 0.0, q),
        _ => (q, 0.0, x),
    };
    (rr + m, gg + m, bb + m)
}

pub fn lift_for_light(rgb: u32) -> u32 {
    let (mut r, mut g, mut b) = rgb_components(rgb);
    let mut luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luma >= LIGHT_MIN_LUMINANCE {
        return rgb & 0x00ff_ffff;
    }
    let mx = r.max(g).max(b);
    if mx > 1e-5 && luma > 1e-5 {
        let scale = (LIGHT_MIN_LUMINANCE / luma).min(0.95 / mx);
        if scale > 1.0 {
            r *= scale;
            g *= scale;
            b *= scale;
            luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        }
    }
    if luma < LIGHT_MIN_LUMINANCE {
        let t = (LIGHT_MIN_LUMINANCE - luma) / (1.0 - luma);
        r += (1.0 - r) * t;
        g += (1.0 - g) * t;
        b += (1.0 - b) * t;
    }
    rgb_of(r, g, b)
}

pub fn dark_stop(rgb: u32, intensity: f32) -> u32 {
    let (r, g, b) = rgb_components(rgb);
    let (h, s, _) = rgb_to_hsb(r, g, b);
    let ds = if s > 0.0 { (s.powf(0.75) * 0.72).min(0.72) } else { 0.0 };
    let (mut lo, mut hi) = (0.10, 0.22);
    for _ in 0..20 {
        let mid = (lo + hi) * 0.5;
        let (cr, cg, cb) = hsl_to_rgb(h / 360.0, ds, mid);
        if 0.2126 * cr + 0.7152 * cg + 0.0722 * cb < 0.165 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let (cr, cg, cb) = hsl_to_rgb(h / 360.0, ds, lo);
    let (br, bg, bb) = (34.0 / 255.0, 35.0 / 255.0, 39.0 / 255.0);
    let f = 0.12 + 0.88 * intensity.clamp(0.0, 1.0) as f64;
    rgb_of(br + (cr - br) * f, bg + (cg - bg) * f, bb + (cb - bb) * f)
}

pub fn ink_rgb(accent: u32) -> u32 {
    let (r, g, b) = rgb_components(accent);
    let (h, s, v) = rgb_to_hsb(r, g, b);
    let (rr, gg, bb) = hsb_to_rgb(h, (s + 0.10).min(1.0), v * 0.135);
    rgb_of(rr, gg, bb)
}

pub fn toolbar_rgb(accent: u32, dark: bool) -> u32 {
    if dark {
        return mid_tone_rgb(accent);
    }
    let (r, g, b) = rgb_components(accent);
    let (h, s, v) = rgb_to_hsb(r, g, b);
    let (rr, gg, bb) = hsb_to_rgb(h, (s + 0.10).min(1.0), v * 0.46);
    rgb_of(rr, gg, bb)
}

fn wcag_luma(rgb: [f64; 3]) -> f64 {
    0.2126 * srgb_lin(rgb[0]) + 0.7152 * srgb_lin(rgb[1]) + 0.0722 * srgb_lin(rgb[2])
}

fn wcag_contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (la, lb) = (wcag_luma(a), wcag_luma(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

pub fn blend_pair_rgb(a: u32, b: u32, weight_b: f64) -> u32 {
    let t = weight_b.clamp(0.0, 1.0);
    let (ar, ag, ab) = rgb_components(a);
    let (br, bg, bb) = rgb_components(b);
    rgb_of(ar + (br - ar) * t, ag + (bg - ag) * t, ab + (bb - ab) * t)
}

pub fn space_surface(rgb: u32, intensity: f32, dark: bool) -> SpaceSurface {
    let (r, g, b) = rgb_components(rgb);
    let (h, s, v) = rgb_to_hsb(r, g, b);
    let f = 0.22 + 0.78 * intensity.clamp(0.0, 1.0) as f64;
    let hsb = |hh: f64, ss: f64, vv: f64| -> [f64; 3] {
        let (rr, gg, bb) = hsb_to_rgb(hh, ss, vv);
        [rr, gg, bb]
    };
    let (paper, overlay, divider, acc, acc_h) = if !dark {
        let (paper, overlay, divider) = if s < 0.05 {
            let pv = 1.0 - (1.0 - v) * 0.045 * f;
            let ov = (pv - 0.032).max(0.0);
            let dv = (pv - 0.095).max(0.0);
            ([pv, pv, pv], [ov, ov, ov], [dv, dv, dv])
        } else {
            let mut ts = (s.powf(0.55) * 0.11).clamp(0.025, 0.11) * f;
            let tv = 1.0 - 0.012 * f;
            let mut p = hsb(h, ts, tv);
            if wcag_luma(p) < 0.89 {
                let (mut lo, mut hi) = (0.0, ts);
                for _ in 0..20 {
                    let mid = (lo + hi) * 0.5;
                    if wcag_luma(hsb(h, mid, tv)) >= 0.89 { lo = mid; } else { hi = mid; }
                }
                ts = lo;
                p = hsb(h, ts, tv);
            }
            (p, hsb(h, (ts * 1.45).min(0.15), tv - 0.028), hsb(h, (ts * 1.35).min(0.16), tv - 0.088))
        };
        let (acc, acc_h) = if s < 0.08 {
            let (ar, ag, ab) = rgb_components(0x3F4652);
            let (hr, hg, hb) = rgb_components(0x272C35);
            ([ar, ag, ab], [hr, hg, hb])
        } else {
            let asat = s.clamp(0.55, 0.85);
            let (mut lo, mut hi) = (0.15, 0.78);
            for _ in 0..24 {
                let mid = (lo + hi) * 0.5;
                if wcag_contrast(hsb(h, asat, mid), paper) >= 4.8 { lo = mid; } else { hi = mid; }
            }
            (hsb(h, asat, lo), hsb(h, (asat + 0.06).min(0.92), (lo * 0.82).max(0.12)))
        };
        (paper, overlay, divider, acc, acc_h)
    } else {
        let (paper, overlay, divider) = if s < 0.05 {
            let pv = 0.108 + v * 0.032 * f;
            let ov = (pv + 0.036).min(1.0);
            let dv = (pv + 0.092).min(1.0);
            ([pv, pv, pv], [ov, ov, ov], [dv, dv, dv])
        } else {
            let ts = (s.powf(0.55) * 0.38).clamp(0.12, 0.38) * f;
            let tv = 0.115 + 0.038 * f;
            (hsb(h, ts, tv), hsb(h, ts * 0.92, tv + 0.036), hsb(h, ts * 0.82, tv + 0.092))
        };
        let (acc, acc_h) = if s < 0.08 {
            let (ar, ag, ab) = rgb_components(0xB8C0CC);
            let (hr, hg, hb) = rgb_components(0xD5DBE3);
            ([ar, ag, ab], [hr, hg, hb])
        } else {
            let asat = (s * 0.85).clamp(0.45, 0.72);
            let (mut lo, mut hi) = (0.55, 0.96);
            for _ in 0..24 {
                let mid = (lo + hi) * 0.5;
                if wcag_contrast(hsb(h, asat, mid), paper) >= 5.2 { hi = mid; } else { lo = mid; }
            }
            (hsb(h, asat, hi), hsb(h, (asat * 0.82).max(0.32), (hi + 0.08).min(0.99)))
        };
        (paper, overlay, divider, acc, acc_h)
    };
    let accent = rgb_of(acc[0], acc[1], acc[2]);
    let sel_a = if dark { 0x4A } else { 0x38 };
    SpaceSurface {
        paper: rgb_of(paper[0], paper[1], paper[2]),
        overlay: rgb_of(overlay[0], overlay[1], overlay[2]),
        divider: rgb_of(divider[0], divider[1], divider[2]),
        accent,
        accent_hover: rgb_of(acc_h[0], acc_h[1], acc_h[2]),
        selection: (accent << 8) | sel_a,
    }
}

fn srgb_lin(x: f64) -> f64 {
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn oklab_l(c: [f64; 3]) -> f64 {
    let (r, g, b) = (srgb_lin(c[0]), srgb_lin(c[1]), srgb_lin(c[2]));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s
}

fn edge_rgb(rgb: u32, target: f64) -> [f64; 3] {
    let (r, g, b) = rgb_components(rgb);
    let (h, s, _) = rgb_to_hsb(r, g, b);
    let at = |s: f64, v: f64| -> [f64; 3] {
        let (rr, gg, bb) = hsb_to_rgb(h, s, v);
        [rr, gg, bb]
    };
    let solve = |f: &dyn Fn(f64) -> f64| -> f64 {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..30 {
            let x = (lo + hi) * 0.5;
            if f(x) < target { lo = x; } else { hi = x; }
        }
        (lo + hi) * 0.5
    };
    if s < 0.05 {
        return at(0.0, solve(&|v| oklab_l(at(0.0, v))));
    }
    if target <= oklab_l(at(1.0, 1.0)) {
        return at(1.0, solve(&|v| oklab_l(at(1.0, v))));
    }
    at(1.0 - solve(&|x| oklab_l(at(1.0 - x, 1.0))), 1.0)
}

fn palette_base(rgb: u32) -> [f64; 3] {
    let (r, g, b) = rgb_components(rgb);
    let c = [r, g, b];
    if oklab_l(c) >= 0.68 { c } else { edge_rgb(rgb, 0.68) }
}

pub fn mid_tone_rgb(accent: u32) -> u32 {
    let base = palette_base(accent);
    let c = if oklab_l(base) <= 0.794 { base } else { edge_rgb(accent, 0.794) };
    rgb_of(c[0], c[1], c[2])
}

pub fn tinted_light_rgb(accent: u32) -> u32 {
    let base = palette_base(accent);
    if oklab_l(base) >= 0.95 {
        return rgb_of(base[0], base[1], base[2]);
    }
    let mix = |t: f64| [base[0] + (1.0 - base[0]) * t, base[1] + (1.0 - base[1]) * t, base[2] + (1.0 - base[2]) * t];
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..30 {
        let t = (lo + hi) * 0.5;
        if oklab_l(mix(t)) < 0.95 { lo = t; } else { hi = t; }
    }
    let c = mix(lo);
    rgb_of(c[0], c[1], c[2])
}

pub fn shaded_dark_rgb(accent: u32) -> u32 {
    let (r, g, b) = rgb_components(accent);
    let (h, s, _) = rgb_to_hsb(r, g, b);
    let ds = if s < 0.05 { 0.0 } else { 0.94 };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..20 {
        let v = (lo + hi) * 0.5;
        let (rr, gg, bb) = hsb_to_rgb(h, ds, v);
        if 0.2126 * srgb_lin(rr) + 0.7152 * srgb_lin(gg) + 0.0722 * srgb_lin(bb) < 0.1 {
            lo = v;
        } else {
            hi = v;
        }
    }
    let (rr, gg, bb) = hsb_to_rgb(h, ds, lo);
    rgb_of(rr, gg, bb)
}

pub fn folder_tones(accent: u32, dark: bool) -> (u32, u32, u32) {
    let (light, shaded, mid) = (tinted_light_rgb(accent), shaded_dark_rgb(accent), mid_tone_rgb(accent));
    if dark { (light, shaded, mid) } else { (shaded, light, mid) }
}

fn hsla_from_rgb(rgb: u32, alpha: f32) -> Hsla {
    let mut h: Hsla = gpui::rgb(rgb).into();
    h.a = alpha.clamp(0.0, 1.0);
    h
}

pub fn is_tinted(color: Option<&str>, intensity: Option<f32>) -> bool {
    color.is_some_and(|c| !c.trim().is_empty()) || intensity.is_some()
}

pub fn theme_for(color: Option<&str>, intensity: Option<f32>) -> SpaceTheme {
    SpaceTheme::from_spec(color, intensity)
}

pub fn resolve(theme: &SpaceTheme, system_dark: bool, glass_opacity: f32) -> SpaceLook {
    let dark = match theme.appearance {
        SpaceAppearance::Light => false,
        SpaceAppearance::Dark => true,
        SpaceAppearance::Auto => system_dark,
    };
    let raw: Vec<u32> = if theme.colors.is_empty() { vec![0x6CBAD9] } else { theme.colors.iter().copied().take(3).collect() };
    let surface_rgb = if raw.len() >= 2 { blend_pair_rgb(raw[0], raw[1], 0.30) } else { raw[0] };
    let intensity = theme.intensity.clamp(0.0, 1.0);
    let solid_a = solid_alpha(intensity);
    let wash_a = (solid_a * (0.28 + 0.72 * glass_opacity.clamp(0.0, 1.0))).clamp(0.0, 0.96);
    let (stop_rgbs, accent_rgb) = if dark {
        let mut cs: Vec<u32> = raw.iter().map(|&c| dark_stop(c, intensity)).collect();
        if cs.len() == 1 { cs.push(cs[0]); }
        (cs, raw[0])
    } else {
        let mut cs: Vec<u32> = raw.iter().map(|&c| lift_for_light(c)).collect();
        let accent = cs[0];
        if cs.len() == 1 { cs.push(cs[0]); }
        (cs, accent)
    };
    let stops = stop_rgbs.iter().map(|&c| hsla_from_rgb(c, wash_a)).collect();
    let accent = hsla_from_rgb(if dark { mid_tone_rgb(accent_rgb) } else { toolbar_rgb(accent_rgb, false) }, 1.0);
    let ink = if dark {
        hsla_from_rgb(0xf4f5f8, 0.92)
    } else {
        hsla_from_rgb(ink_rgb(accent_rgb), 0.92)
    };
    let muted = ink.opacity(if dark { 0.58 } else { 0.56 });
    let toolbar = hsla_from_rgb(toolbar_rgb(accent_rgb, dark), 1.0);
    let badge_bg = if dark { hsla_from_rgb(mid_tone_rgb(accent_rgb), 0.22) } else { hsla_from_rgb(shaded_dark_rgb(accent_rgb), 0.12) };
    let badge_fg = if dark { hsla_from_rgb(tinted_light_rgb(accent_rgb), 0.95) } else { hsla_from_rgb(shaded_dark_rgb(accent_rgb), 0.92) };
    let hover = if dark { hsla_from_rgb(0xffffff, 0.07) } else { hsla_from_rgb(0x000000, 0.045) };
    let active_pill = if dark { hsla_from_rgb(0xffffff, 0.13) } else { hsla_from_rgb(0xffffff, 0.74) };
    let fav_fill = if dark { hsla_from_rgb(0xffffff, 0.08) } else { hsla_from_rgb(0x000000, 0.045) };
    let fav_hover = if dark { hsla_from_rgb(0xffffff, 0.15) } else { hsla_from_rgb(0x000000, 0.09) };
    let fav_active = if dark { hsla_from_rgb(0xffffff, 0.13) } else { hsla_from_rgb(0xffffff, 0.38) };
    let fav_rim = if dark { hsla_from_rgb(0xffffff, 0.14) } else { hsla_from_rgb(0x000000, 0.17) };
    let (fo, _, _) = folder_tones(accent_rgb, dark);
    SpaceLook {
        stops,
        accent,
        surface_rgb,
        intensity,
        ink,
        muted,
        toolbar,
        badge_bg,
        badge_fg,
        hover,
        active_pill,
        fav_fill,
        fav_hover,
        fav_active,
        fav_rim,
        folder_outline: hsla_from_rgb(fo, 1.0),
        dark,
    }
}

pub fn sidebar_stops(look: &SpaceLook, app_dark: bool, whole_app: bool, is_fullscreen: bool, glass_opacity: f32, has_glass: bool) -> Vec<Hsla> {
    if look.dark == app_dark {
        return look.stops.clone();
    }
    let (br, bg, bb) = rgb_components(if look.dark { DARK_BASE_RGB } else { LIGHT_BASE_RGB });
    let t = if glass_opacity.is_finite() { glass_opacity.clamp(0.0, 1.0) } else { 0.25 };
    let opaque_backing = whole_app || is_fullscreen || t >= 0.999 || !has_glass;
    let out_a = if opaque_backing { 1.0 } else { (0.88 + 0.12 * t).clamp(0.88, 1.0) };
    look.stops.iter().map(|stop| {
        let s = gpui::Rgba::from(*stop);
        let a = s.a.clamp(0.0, 1.0);
        gpui::Rgba {
            r: br as f32 + (s.r - br as f32) * a,
            g: bg as f32 + (s.g - bg as f32) * a,
            b: bb as f32 + (s.b - bb as f32) * a,
            a: out_a,
        }.into()
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_alpha_matches_curve() {
        assert!((solid_alpha(0.0) - 0.19).abs() < 1e-6);
        assert!((solid_alpha(1.0) - 0.74).abs() < 1e-6);
        assert!((solid_alpha(0.5) - 0.465).abs() < 1e-6);
        assert!((solid_alpha(-1.0) - 0.19).abs() < 1e-6);
        assert!((solid_alpha(2.0) - 0.74).abs() < 1e-6);
    }

    #[test]
    fn lift_for_light_and_dark_stop_maintain_luma_invariants() {
        for page in PalettePage::ALL {
            for i in 0..9 {
                for hex in page.swatch(i) {
                    let rgb = parse_hex(hex).unwrap();
                    let lifted = lift_for_light(rgb);
                    assert!(luminance(lifted) >= LIGHT_MIN_LUMINANCE - 0.005, "{hex} -> {:06X} luma={}", lifted, luminance(lifted));
                    for intensity in [0.0f32, 0.5, 1.0] {
                        let dark = dark_stop(rgb, intensity);
                        assert!(luminance(dark) <= 0.175, "{hex} @ {intensity} -> {:06X} luma={}", dark, luminance(dark));
                    }
                }
            }
        }
        assert!(luminance(lift_for_light(0x000000)) >= LIGHT_MIN_LUMINANCE - 0.005);
        assert!(luminance(dark_stop(0xffffff, 1.0)) <= 0.175);
    }

    #[test]
    fn resolve_produces_legible_looks_across_all_presets_and_opacities() {
        for page in PalettePage::ALL {
            for i in 0..9 {
                let id = page.swatch_id(i);
                let theme = SpaceTheme::from_spec(Some(&id), Some(0.8));
                assert!(!theme.colors.is_empty(), "{id}");
                for dark in [false, true] {
                    let low = resolve(&theme, dark, 0.0);
                    let high = resolve(&theme, dark, 1.0);
                    assert!(low.stops.len() >= 2 && high.stops.len() >= 2);
                    assert!(low.stops[0].a < high.stops[0].a, "{id} dark={dark}");
                    assert_eq!(low.dark, dark);
                    assert!(low.ink.a > 0.85 && low.muted.a < low.ink.a);
                    let (fo, ff, fb) = folder_tones(theme.colors[0], dark);
                    if dark {
                        assert!(luminance(fo) > luminance(ff));
                    } else {
                        assert!(luminance(ff) > luminance(fo));
                    }
                    let _ = fb;
                }
            }
        }
    }

    #[test]
    fn custom_hex_specs_and_symbols_are_valid() {
        assert_eq!(parse_color_spec("#112233,#445566"), vec![0x112233, 0x445566]);
        assert_eq!(parse_color_spec("pair-2").len(), 2);
        assert_eq!(SpaceTheme::from_spec(Some("#ff8558"), Some(0.5)).to_spec(), "#FF8558");
        assert!(SPACE_SYMBOLS.contains(&"folder") && SPACE_SYMBOLS.contains(&"star"));
    }

    #[test]
    fn every_space_symbol_and_legacy_symbol_embeds_svg() {
        assert_eq!(SPACE_SYMBOLS.len(), 40);
        let mut seen = std::collections::HashSet::new();
        for &sym in SPACE_SYMBOLS {
            assert!(seen.insert(sym), "duplicate symbol {sym}");
            let path = format!("icons/{sym}.svg");
            assert!(crate::assets::get(&path).is_some(), "missing embedded asset {path}");
            assert_eq!(resolved_space_symbol(Some(sym)), sym);
        }
        let legacy = [
            "folder", "star", "globe", "doc", "doc-md", "doc-table", "board", "code", "braces", "palette",
            "pen-line", "pin", "sticky-note", "template", "cloud", "diamond", "file-text", "frame", "sigma", "list-todo",
        ];
        for sym in legacy {
            let path = format!("icons/{sym}.svg");
            assert!(crate::assets::get(&path).is_some(), "missing legacy asset {path}");
            assert_eq!(resolved_space_symbol(Some(sym)), sym);
        }
        assert_eq!(resolved_space_symbol(None), "folder");
        assert_eq!(resolved_space_symbol(Some("")), "folder");
        assert_eq!(resolved_space_symbol(Some("nonexistent-icon")), "folder");
    }

    #[test]
    fn space_appearance_override_maintains_wcag_contrast_over_opposite_backing() {
        fn over(bg: [f64; 3], fg: Hsla) -> [f64; 3] {
            let c = gpui::Rgba::from(fg);
            let a = (c.a as f64).clamp(0.0, 1.0);
            [
                bg[0] * (1.0 - a) + c.r as f64 * a,
                bg[1] * (1.0 - a) + c.g as f64 * a,
                bg[2] * (1.0 - a) + c.b as f64 * a,
            ]
        }
        fn wcag_luma(c: [f64; 3]) -> f64 {
            0.2126 * srgb_lin(c[0]) + 0.7152 * srgb_lin(c[1]) + 0.0722 * srgb_lin(c[2])
        }
        fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
            let (la, lb) = (wcag_luma(a), wcag_luma(b));
            (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
        }
        let light_backing = { let (r, g, b) = rgb_components(0xEFF0F1); [r, g, b] };
        let dark_backing = { let (r, g, b) = rgb_components(DARK_BASE_RGB); [r, g, b] };
        let scenarios = [
            (true, false, 0.25f32, true),
            (false, true, 0.25f32, true),
            (false, false, 1.0f32, true),
            (false, false, 0.25f32, false),
            (false, false, 0.25f32, true),
        ];
        for page in PalettePage::ALL {
            for i in 0..9 {
                let id = page.swatch_id(i);
                for (whole_app, is_fs, opacity, has_glass) in scenarios {
                    let dark_space = SpaceTheme::from_spec(Some(&id), Some(0.7)).with_appearance(SpaceAppearance::Dark);
                    let dark_look = resolve(&dark_space, false, opacity);
                    let dark_stops = sidebar_stops(&dark_look, false, whole_app, is_fs, opacity, has_glass);
                    for stop in dark_stops {
                        let bg = over(light_backing, stop);
                        let fg = over(bg, dark_look.ink);
                        let cr = contrast(fg, bg);
                        assert!(cr >= 7.0, "dark space {id} on light app (whole={whole_app} fs={is_fs} op={opacity} glass={has_glass}) contrast={cr:.2}");
                    }
                    let light_space = SpaceTheme::from_spec(Some(&id), Some(0.7)).with_appearance(SpaceAppearance::Light);
                    let light_look = resolve(&light_space, true, opacity);
                    let light_stops = sidebar_stops(&light_look, true, whole_app, is_fs, opacity, has_glass);
                    for stop in light_stops {
                        let bg = over(dark_backing, stop);
                        let fg = over(bg, light_look.ink);
                        let cr = contrast(fg, bg);
                        assert!(cr >= 7.0, "light space {id} on dark app (whole={whole_app} fs={is_fs} op={opacity} glass={has_glass}) contrast={cr:.2}");
                    }
                }
            }
        }
    }

    #[test]
    fn space_surface_preserves_contrast_and_varies_with_intensity() {
        let light_text = { let (r, g, b) = rgb_components(0x1F2225); [r, g, b] };
        let dark_text = { let (r, g, b) = rgb_components(0xE4E5E7); [r, g, b] };
        for page in PalettePage::ALL {
            for i in 0..9 {
                let hex = page.swatch(i)[0];
                let rgb = parse_hex(hex).unwrap();
                for dark in [false, true] {
                    let s0 = space_surface(rgb, 0.0, dark);
                    let s7 = space_surface(rgb, 0.7, dark);
                    let s1 = space_surface(rgb, 1.0, dark);
                    let text = if dark { dark_text } else { light_text };
                    for s in [s0, s7, s1] {
                        let p = { let (r, g, b) = rgb_components(s.paper); [r, g, b] };
                        let a = { let (r, g, b) = rgb_components(s.accent); [r, g, b] };
                        assert!(wcag_contrast(text, p) >= 11.5, "{hex} dark={dark} paper={:06X}", s.paper);
                        assert!(wcag_contrast(a, p) >= 4.7, "{hex} dark={dark} acc={:06X} paper={:06X}", s.accent, s.paper);
                        assert_ne!(s.paper, s.overlay);
                    }
                    let (r, g, b) = rgb_components(rgb);
                    let (_, sat, _) = rgb_to_hsb(r, g, b);
                    if sat >= 0.05 {
                        assert_ne!(s0.paper, s1.paper, "{hex} dark={dark}");
                    }
                }
                let dark_tb = { let (r, g, b) = rgb_components(toolbar_rgb(rgb, true)); [r, g, b] };
                let dark_bg = { let (r, g, b) = rgb_components(DARK_BASE_RGB); [r, g, b] };
                assert!(wcag_contrast(dark_tb, dark_bg) >= 4.5, "{hex} dark toolbar={:06X}", toolbar_rgb(rgb, true));
            }
        }
    }

    #[test]
    fn tinting_is_explicit_and_independent_of_folder_count_or_order() {
        assert!(!is_tinted(None, None));
        assert!(!is_tinted(Some(""), None));
        assert!(!is_tinted(Some("   "), None));
        assert!(is_tinted(Some("brand-3"), None));
        assert!(is_tinted(None, Some(0.35)));
        assert!(is_tinted(Some("#4663E6"), Some(0.5)));

        let uncolored_with_intensity = theme_for(None, Some(0.4));
        assert_eq!(uncolored_with_intensity.colors, vec![0x6CBAD9]);
        assert!((uncolored_with_intensity.intensity - 0.4).abs() < 1e-6);

        let custom = theme_for(Some("brand-4"), Some(0.55));
        assert_eq!(custom.colors, parse_color_spec("brand-4"));
        assert!((custom.intensity - 0.55).abs() < 1e-6);
    }
}
