use fdl_core::vfs::PathExt as _;
use crate::editor_theme::TOKENS;
use gpui::Hsla;
use std::collections::HashMap;
#[cfg(test)]
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{LazyLock, RwLock};

#[path = "space_theme.rs"]
pub mod space_theme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaperPreset {
    #[default]
    Default,
    Warm,
    Sepia,
    Sage,
    Slate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaperPalette {
    pub paper: u32,
    pub text: u32,
    pub muted: u32,
    pub heading_text: u32,
    pub accent: u32,
    pub table_header: u32,
    pub table_line: u32,
    pub highlight: u32,
    pub code_fill: u32,
    pub code_border: u32,
    pub code_text: u32,
    pub inline_code_fill: u32,
    pub inline_code_text: u32,
    pub quote_bar: u32,
}

impl PaperPreset {
    pub const ALL: [Self; 5] = [Self::Default, Self::Warm, Self::Sepia, Self::Sage, Self::Slate];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "",
            Self::Warm => "warm",
            Self::Sepia => "sepia",
            Self::Sage => "sage",
            Self::Slate => "slate",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "warm" => Self::Warm,
            "sepia" => Self::Sepia,
            "sage" => Self::Sage,
            "slate" => Self::Slate,
            _ => Self::Default,
        }
    }

    pub fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Default, false) => "默认",
            (Self::Default, true) => "Default",
            (Self::Warm, false) => "暖纸",
            (Self::Warm, true) => "Warm",
            (Self::Sepia, false) => "羊皮纸",
            (Self::Sepia, true) => "Sepia",
            (Self::Sage, false) => "青苔",
            (Self::Sage, true) => "Sage",
            (Self::Slate, false) => "岩灰",
            (Self::Slate, true) => "Slate",
        }
    }

    pub fn palette(self, dark: bool) -> Option<PaperPalette> {
        match (self, dark) {
            (Self::Default, _) => None,
            (Self::Warm, false) => Some(PaperPalette {
                paper: 0xFAF8F3,
                text: 0x26231E,
                muted: 0x6E675E,
                heading_text: 0x1D1A15,
                accent: 0xC2592B,
                table_header: 0xF2EEE5,
                table_line: 0xE3DDD1,
                highlight: 0xFDE68ACC,
                code_fill: 0xF3EFE7,
                code_border: 0xE3DDD1,
                code_text: 0x2E2A24,
                inline_code_fill: 0xEFEBE1,
                inline_code_text: 0x2E2A24,
                quote_bar: 0xC8BFB0,
            }),
            (Self::Warm, true) => Some(PaperPalette {
                paper: 0x23201C,
                text: 0xEAE4DA,
                muted: 0xA69E93,
                heading_text: 0xF3EEE6,
                accent: 0xE58A5E,
                table_header: 0x2C2823,
                table_line: 0x3D3831,
                highlight: 0xF59E0B59,
                code_fill: 0x2A2621,
                code_border: 0x3B352E,
                code_text: 0xDFD8CD,
                inline_code_fill: 0x332E28,
                inline_code_text: 0xDFD8CD,
                quote_bar: 0xA8A095,
            }),
            (Self::Sepia, false) => Some(PaperPalette {
                paper: 0xF4ECD8,
                text: 0x2F261D,
                muted: 0x756757,
                heading_text: 0x231B13,
                accent: 0x9E472A,
                table_header: 0xEAE0C8,
                table_line: 0xD9CCB0,
                highlight: 0xF8D878BF,
                code_fill: 0xECE2CA,
                code_border: 0xD9CCB0,
                code_text: 0x362C22,
                inline_code_fill: 0xE7DCC2,
                inline_code_text: 0x362C22,
                quote_bar: 0xBFB093,
            }),
            (Self::Sepia, true) => Some(PaperPalette {
                paper: 0x262019,
                text: 0xE6DAC6,
                muted: 0xA69780,
                heading_text: 0xEFE5D4,
                accent: 0xDE8763,
                table_header: 0x30281F,
                table_line: 0x42382C,
                highlight: 0xEAB30854,
                code_fill: 0x2E261E,
                code_border: 0x40362A,
                code_text: 0xDDD0BA,
                inline_code_fill: 0x382F25,
                inline_code_text: 0xDDD0BA,
                quote_bar: 0xACA08E,
            }),
            (Self::Sage, false) => Some(PaperPalette {
                paper: 0xF2F6F2,
                text: 0x1E2822,
                muted: 0x5D6E63,
                heading_text: 0x16201A,
                accent: 0x2D7A56,
                table_header: 0xE6EEE7,
                table_line: 0xD3DFD5,
                highlight: 0xEBF599CC,
                code_fill: 0xE8F0E9,
                code_border: 0xD3DFD5,
                code_text: 0x243029,
                inline_code_fill: 0xE3ECE4,
                inline_code_text: 0x243029,
                quote_bar: 0xB0C2B4,
            }),
            (Self::Sage, true) => Some(PaperPalette {
                paper: 0x1B221E,
                text: 0xDFE8E2,
                muted: 0x96A69B,
                heading_text: 0xEAF2ED,
                accent: 0x5BB98B,
                table_header: 0x232C27,
                table_line: 0x334039,
                highlight: 0x4ADE8047,
                code_fill: 0x212A25,
                code_border: 0x313E37,
                code_text: 0xD4DFD8,
                inline_code_fill: 0x29342E,
                inline_code_text: 0xD4DFD8,
                quote_bar: 0x98AC9F,
            }),
            (Self::Slate, false) => Some(PaperPalette {
                paper: 0xF4F6F9,
                text: 0x1E2430,
                muted: 0x5E6778,
                heading_text: 0x151A24,
                accent: 0x3B66D6,
                table_header: 0xEAEFF5,
                table_line: 0xD7DFEA,
                highlight: 0xFDE68ACC,
                code_fill: 0xEBF0F6,
                code_border: 0xD7DFEA,
                code_text: 0x252C3A,
                inline_code_fill: 0xE6ECF3,
                inline_code_text: 0x252C3A,
                quote_bar: 0xB4C0D0,
            }),
            (Self::Slate, true) => Some(PaperPalette {
                paper: 0x1B1F27,
                text: 0xE1E6F0,
                muted: 0x98A2B3,
                heading_text: 0xECF0F8,
                accent: 0x6894FF,
                table_header: 0x232833,
                table_line: 0x333A48,
                highlight: 0x60A5FA4D,
                code_fill: 0x212630,
                code_border: 0x313846,
                code_text: 0xD5DCE8,
                inline_code_fill: 0x29303D,
                inline_code_text: 0xD5DCE8,
                quote_bar: 0x9AA4B8,
            }),
        }
    }

    fn code(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::Warm => 1,
            Self::Sepia => 2,
            Self::Sage => 3,
            Self::Slate => 4,
        }
    }

    fn from_code(v: u32) -> Self {
        match v {
            1 => Self::Warm,
            2 => Self::Sepia,
            3 => Self::Sage,
            4 => Self::Slate,
            _ => Self::Default,
        }
    }
}

static PAPER_PRESET: AtomicU32 = AtomicU32::new(0);
#[cfg(test)]
thread_local! { static TEST_PAPER: std::cell::Cell<Option<PaperPreset>> = const { std::cell::Cell::new(None) }; }

pub fn paper_preset() -> PaperPreset {
    #[cfg(test)]
    if let Some(p) = TEST_PAPER.with(|t| t.get()) { return p }
    PaperPreset::from_code(PAPER_PRESET.load(Ordering::Relaxed))
}

pub fn set_paper_preset(pref: &str) {
    let code = PaperPreset::parse(pref).code();
    if PAPER_PRESET.swap(code, Ordering::Relaxed) != code {
        touch();
    }
}

#[cfg(test)]
pub fn with_paper_preset<R>(p: PaperPreset, f: impl FnOnce() -> R) -> R {
    let was = TEST_PAPER.with(|t| t.replace(Some(p)));
    let r = f();
    TEST_PAPER.with(|t| t.set(was));
    r
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkbenchAtmosphere {
    #[default]
    Default,
    Meadow,
    Mist,
    Paper,
    Studio,
    Obsidian,
    Nocturne,
}

impl WorkbenchAtmosphere {
    pub const ALL: [Self; 7] = [
        Self::Default,
        Self::Meadow,
        Self::Mist,
        Self::Paper,
        Self::Studio,
        Self::Obsidian,
        Self::Nocturne,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "",
            Self::Meadow => "meadow",
            Self::Mist => "mist",
            Self::Paper => "paper",
            Self::Studio => "studio",
            Self::Obsidian => "obsidian",
            Self::Nocturne => "nocturne",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "meadow" => Self::Meadow,
            "mist" => Self::Mist,
            "paper" => Self::Paper,
            "studio" => Self::Studio,
            "obsidian" | "obsidian-dark" => Self::Obsidian,
            "nocturne" | "midnight" => Self::Nocturne,
            _ => Self::Default,
        }
    }

    pub fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Default, false) => "默认",
            (Self::Default, true) => "Default",
            (Self::Meadow, false) => "日光草甸",
            (Self::Meadow, true) => "Sunlit Meadow",
            (Self::Mist, false) => "青岚晨雾",
            (Self::Mist, true) => "Celadon Mist",
            (Self::Paper, false) => "暖白宣纸",
            (Self::Paper, true) => "Warm Paper",
            (Self::Studio, false) => "纯净画室",
            (Self::Studio, true) => "Crisp Studio",
            (Self::Obsidian, false) => "黑曜夜读",
            (Self::Obsidian, true) => "Obsidian Night",
            (Self::Nocturne, false) => "星夜林岚",
            (Self::Nocturne, true) => "Nocturne Ridge",
        }
    }

    pub fn is_active(self) -> bool {
        self != Self::Default
    }

    pub fn image_path(self) -> Option<&'static str> {
        match self {
            Self::Meadow => Some("canvases/studio-meadow.webp"),
            Self::Mist => Some("canvases/studio-mist.webp"),
            Self::Nocturne => Some("canvases/studio-nocturne.webp"),
            _ => None,
        }
    }

    pub fn preferred_appearance(self) -> Option<&'static str> {
        match self {
            Self::Meadow | Self::Mist | Self::Paper | Self::Studio => Some("light"),
            Self::Obsidian | Self::Nocturne => Some("dark"),
            Self::Default => None,
        }
    }

    pub fn backdrop_hex(self, dark: bool) -> u32 {
        match (self, dark) {
            (Self::Meadow, false) => 0xE3EBD8,
            (Self::Meadow, true) => 0x141B17,
            (Self::Mist, false) => 0xE3ECE9,
            (Self::Mist, true) => 0x131B1C,
            (Self::Paper, false) => 0xF2EEE5,
            (Self::Paper, true) => 0x1D1A16,
            (Self::Studio, false) => 0xF4F5F7,
            (Self::Studio, true) => 0x15171B,
            (Self::Obsidian, false) => 0xE6E9F0,
            (Self::Obsidian, true) => 0x101216,
            (Self::Nocturne, false) => 0xDCE3ED,
            (Self::Nocturne, true) => 0x0F1722,
            (Self::Default, false) => 0xF5F5F7,
            (Self::Default, true) => 0x1B1B1D,
        }
    }

    pub fn preview_sheet_hex(self, dark: bool) -> u32 {
        match (self, dark) {
            (Self::Meadow, false) => 0xFDFCF8,
            (Self::Meadow, true) => 0x181F1C,
            (Self::Mist, false) => 0xFCFDFC,
            (Self::Mist, true) => 0x161E20,
            (Self::Paper, false) => 0xFCFBF7,
            (Self::Paper, true) => 0x25211C,
            (Self::Studio, false) => 0xFFFFFF,
            (Self::Studio, true) => 0x1C1E24,
            (Self::Obsidian, false) => 0xF8F9FB,
            (Self::Obsidian, true) => 0x191C23,
            (Self::Nocturne, false) => 0xF6F8FC,
            (Self::Nocturne, true) => 0x161C26,
            (Self::Default, false) => 0xFFFFFF,
            (Self::Default, true) => 0x232326,
        }
    }

    pub fn scrim_color(self, dark: bool) -> Option<Hsla> {
        match (self, dark) {
            (Self::Meadow, false) => Some(crate::theme::rgbaf(251, 250, 246, 0.24)),
            (Self::Meadow, true) => Some(crate::theme::rgbaf(12, 17, 15, 0.48)),
            (Self::Mist, false) => Some(crate::theme::rgbaf(246, 251, 249, 0.24)),
            (Self::Mist, true) => Some(crate::theme::rgbaf(12, 18, 20, 0.46)),
            (Self::Nocturne, false) => Some(crate::theme::rgbaf(245, 248, 252, 0.32)),
            (Self::Nocturne, true) => Some(crate::theme::rgbaf(10, 15, 24, 0.28)),
            _ => None,
        }
    }

    pub fn sidebar_surface(self, dark: bool, glass_opacity: f32) -> Hsla {
        let t = if glass_opacity.is_finite() { glass_opacity.clamp(0., 1.) } else { crate::theme::DEFAULT_GLASS_OPACITY };
        let alpha = if t >= 0.999 { 1. } else { (0.54 + 0.46 * t.powf(0.60)).clamp(0.54, 1.) };
        match (self, dark) {
            (Self::Meadow, false) => crate::theme::rgbaf(253, 251, 246, alpha),
            (Self::Meadow, true) => crate::theme::rgbaf(18, 23, 21, (alpha + 0.04).min(1.)),
            (Self::Mist, false) => crate::theme::rgbaf(247, 252, 250, alpha),
            (Self::Mist, true) => crate::theme::rgbaf(17, 23, 25, (alpha + 0.04).min(1.)),
            (Self::Nocturne, false) => crate::theme::rgbaf(245, 248, 252, (alpha + 0.04).min(1.)),
            (Self::Nocturne, true) => crate::theme::rgbaf(16, 22, 32, alpha),
            _ => paper_rgb(self.backdrop_hex(dark)),
        }
    }

    pub fn page_surface(self, base: Hsla, dark: bool, is_gallery: bool, custom_paper: bool, glass_opacity: f32, whole_app: bool) -> Hsla {
        if !self.is_active() {
            return base;
        }
        if self.image_path().is_some() {
            let t = if glass_opacity.is_finite() { glass_opacity.clamp(0., 1.) } else { crate::theme::DEFAULT_GLASS_OPACITY };
            let alpha = if t >= 0.999 {
                1.
            } else if is_gallery {
                let floor = if dark { 0.54 } else { 0.50 };
                (floor + (1. - floor) * t.powf(0.65)).clamp(floor, 1.)
            } else if whole_app {
                let floor = if dark { 0.68 } else { 0.66 };
                (floor + (1. - floor) * t.powf(0.62)).clamp(floor, 1.)
            } else {
                let floor = 0.84;
                (floor + (1. - floor) * t.powf(0.60)).clamp(floor, 1.)
            };
            let surface = if custom_paper { base } else { paper_rgb(self.preview_sheet_hex(dark)) };
            return Hsla { a: alpha, ..surface };
        }
        if custom_paper {
            return base;
        }
        paper_rgb(self.preview_sheet_hex(dark))
    }

    fn code(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::Meadow => 1,
            Self::Mist => 2,
            Self::Paper => 3,
            Self::Studio => 4,
            Self::Obsidian => 5,
            Self::Nocturne => 6,
        }
    }

    fn from_code(v: u32) -> Self {
        match v {
            1 => Self::Meadow,
            2 => Self::Mist,
            3 => Self::Paper,
            4 => Self::Studio,
            5 => Self::Obsidian,
            6 => Self::Nocturne,
            _ => Self::Default,
        }
    }
}

static WORKBENCH_ATMOSPHERE: AtomicU32 = AtomicU32::new(0);
#[cfg(test)]
thread_local! { static TEST_ATMOSPHERE: std::cell::Cell<Option<WorkbenchAtmosphere>> = const { std::cell::Cell::new(None) }; }

pub fn workbench_atmosphere() -> WorkbenchAtmosphere {
    #[cfg(test)]
    if let Some(a) = TEST_ATMOSPHERE.with(|t| t.get()) { return a }
    WorkbenchAtmosphere::from_code(WORKBENCH_ATMOSPHERE.load(Ordering::Relaxed))
}

pub fn set_workbench_atmosphere(pref: &str) {
    let code = WorkbenchAtmosphere::parse(pref).code();
    if WORKBENCH_ATMOSPHERE.swap(code, Ordering::Relaxed) != code {
        touch();
    }
}

#[cfg(test)]
pub fn with_workbench_atmosphere<R>(a: WorkbenchAtmosphere, f: impl FnOnce() -> R) -> R {
    let was = TEST_ATMOSPHERE.with(|t| t.replace(Some(a)));
    let r = f();
    TEST_ATMOSPHERE.with(|t| t.set(was));
    r
}

fn paper_rgb(v: u32) -> Hsla {
    gpui::rgb(v).into()
}

fn paper_rgba(v: u32) -> Hsla {
    gpui::rgba(v).into()
}

fn paper_color_for_key(key: &str, p: PaperPalette) -> Option<Hsla> {
    match key {
        "page.bg" => Some(paper_rgb(p.paper)),
        "page.color" => Some(paper_rgb(p.text)),
        "title.color" | "h1.color" | "h2.color" | "h3.color" | "h4.color" | "h5.color" | "h6.color" | "h7.color" | "h8.color" | "h9.color" => Some(paper_rgb(p.heading_text)),
        "a.color" | "a.hover" | "bullet.color" | "number.color" | "task.checked" | "page.caret" => Some(paper_rgb(p.accent)),
        "quote.bar-color" => Some(paper_rgb(p.quote_bar)),
        "quote.color" => Some(paper_rgb(p.muted)),
        "pre.bg" => Some(crate::theme::glass_surface_fill(paper_rgb(p.code_fill))),
        "pre.gutter" => Some(crate::theme::glass_surface_fill(paper_rgb(p.table_header))),
        "pre.number-color" => Some(paper_rgb(p.muted)),
        "pre.border" => Some(paper_rgb(p.code_border)),
        "pre.color" => Some(paper_rgb(p.code_text)),
        "code.bg" => Some(crate::theme::glass_surface_fill(paper_rgb(p.inline_code_fill))),
        "code.color" => Some(paper_rgb(p.inline_code_text)),
        "table.line" => Some(paper_rgb(p.table_line)),
        "th.bg" => Some(crate::theme::glass_surface_fill(paper_rgb(p.table_header))),
        "selection" => Some(paper_rgba(p.highlight)),
        _ => None,
    }
}

fn paper_color_for_token(name: &str, p: PaperPalette) -> Option<Hsla> {
    match name {
        "bg_body" => Some(paper_rgb(p.paper)),
        "text" => Some(paper_rgb(p.text)),
        "text_caption" | "caption" => Some(paper_rgb(p.muted)),
        "primary" | "primary_500" | "link" | "link_hover" | "caret" | "pinned" => Some(paper_rgb(p.accent)),
        "quote_bar" => Some(paper_rgb(p.quote_bar)),
        "table_header" => Some(crate::theme::glass_surface_fill(paper_rgb(p.table_header))),
        "table_line" | "line_divider" | "line_border" => Some(paper_rgb(p.table_line)),
        "code_bg" | "bg_overlay" => Some(crate::theme::glass_surface_fill(paper_rgb(p.code_fill))),
        "code_gutter" => Some(crate::theme::glass_surface_fill(paper_rgb(p.table_header))),
        "code_gutter_line" => Some(paper_rgb(p.code_border)),
        "code_line_number" => Some(paper_rgb(p.muted)),
        "code_border" | "code_chip_border" => Some(paper_rgb(p.code_border)),
        "code_text" | "text_code" => Some(paper_rgb(p.code_text)),
        "code_chip" => Some(crate::theme::glass_surface_fill(paper_rgb(p.inline_code_fill))),
        "selection" => Some(paper_rgba(p.highlight)),
        _ => None,
    }
}

fn space_color_for_key(key: &str, feishu: bool, s: space_theme::SpaceSurface) -> Option<Hsla> {
    match key {
        "page.bg" => Some(paper_rgb(s.paper)),
        "a.color" | "task.checked" | "page.caret" => Some(paper_rgb(s.accent)),
        "a.hover" => Some(paper_rgb(s.accent_hover)),
        "bullet.color" | "number.color" | "task.check" if feishu => Some(paper_rgb(s.accent)),
        "pre.bg" | "pre.gutter" | "code.bg" | "th.bg" => Some(crate::theme::glass_surface_fill(paper_rgb(s.overlay))),
        "pre.border" | "code.border" | "table.line" => Some(paper_rgb(s.divider)),
        "selection" => Some(paper_rgba(s.selection)),
        _ => None,
    }
}

fn space_color_for_token(name: &str, s: space_theme::SpaceSurface) -> Option<Hsla> {
    match name {
        "bg_body" => Some(paper_rgb(s.paper)),
        "primary" | "primary_500" | "link" | "caret" | "pinned" | "menu_highlight" => Some(paper_rgb(s.accent)),
        "link_hover" => Some(paper_rgb(s.accent_hover)),
        "table_header" | "code_bg" | "bg_overlay" | "code_gutter" | "code_chip" => Some(crate::theme::glass_surface_fill(paper_rgb(s.overlay))),
        "table_line" | "code_gutter_line" | "code_border" | "code_chip_border" => Some(paper_rgb(s.divider)),
        "selection" => Some(paper_rgba(s.selection)),
        "block_hover" => Some(paper_rgb(s.accent).opacity(0.08)),
        "block_selected" => Some(paper_rgb(s.accent).opacity(0.14)),
        "code_hover_ring" => Some(paper_rgb(s.accent).opacity(0.35)),
        "comment_bg" => Some(paper_rgb(s.accent).opacity(if crate::theme::dark() { 0.16 } else { 0.12 })),
        "comment_bg_active" => Some(paper_rgb(s.accent).opacity(if crate::theme::dark() { 0.26 } else { 0.20 })),
        "comment_line" => Some(paper_rgb(s.accent).opacity(if crate::theme::dark() { 0.80 } else { 0.90 })),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Len,
    Weight,
    Color,
    Font,
    Underline,
    Strike,
    Display,
    Italic,
    LineStyle,
}

#[derive(Clone, Copy, Debug)]
pub enum Def {
    N(f32),
    Tok(&'static str),
    Rgb(u32),
    Like(&'static str),
    Inherit,
    Family(&'static str),
    B(bool),
    Line(LineStyle),
    Unused,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LineStyle { Dotted, Solid, Dashed }

pub struct Prop {
    pub sel: &'static str,
    pub prop: &'static str,
    pub key: String,
    pub kind: Kind,
    pub craft: Def,
    pub feishu: Def,
}

pub const SYSTEM: &str = crate::theme::SYSTEM_FONT;
pub const SYSTEM_MONO: &str = crate::theme::MONO_FONT;

pub static PROPS: LazyLock<Vec<Prop>> = LazyLock::new(|| {
    use Def::*;
    use Kind::*;
    let p = |sel: &'static str, prop: &'static str, key: &str, kind: Kind, craft: Def, feishu: Def| Prop { sel, prop, key: key.to_string(), kind, craft, feishu };
    let mut v = vec![
        p(".page", "background-color", "page.bg", Color, Tok("bg_body"), Tok("bg_body")),
        p(".page", "color", "page.color", Color, Tok("text"), Tok("text")),
        p(".page", "font-family", "page.font", Font, Family(SYSTEM), Family(SYSTEM)),
        p(".page", "font-size", "page.size", Len, N(crate::theme::BODY_SIZE), N(16.)),
        p(".page", "line-height", "page.line", Len, N(22.), N(26.)),
        p(".page", "max-width", "page.width", Len, N(820.), N(820.)),
        p(".page", "caret-color", "page.caret", Color, Tok("caret"), Tok("caret")),
        p("::selection", "background-color", "selection", Color, Tok("selection"), Tok("selection")),
        p("p", "margin-bottom", "p.gap", Len, N(crate::theme::BLOCK_GAP), N(8.)),
        p(".title", "font-family", "title.font", Font, Family(SYSTEM), Family(SYSTEM)),
        p(".title", "font-size", "title.size", Len, N(crate::theme::TITLE.size), N(crate::theme::TITLE.size)),
        p(".title", "line-height", "title.line", Len, N(crate::theme::TITLE.line_height), N(crate::theme::TITLE.line_height)),
        p(".title", "font-weight", "title.weight", Weight, N(700.), N(500.)),
        p(".title", "color", "title.color", Color, Inherit, Inherit),
    ];
    const H: [&str; 9] = ["h1", "h2", "h3", "h4", "h5", "h6", "h7", "h8", "h9"];
    for (i, h) in H.iter().enumerate() {
        let l = i as u8 + 1;
        let (c, f) = (crate::theme::heading_metrics(l), crate::feishu_theme::heading_metrics(l));
        v.extend([
            p(h, "font-family", &format!("{h}.font"), Font, Family(SYSTEM), Family(SYSTEM)),
            p(h, "font-size", &format!("{h}.size"), Len, N(c.size), N(f.size)),
            p(h, "line-height", &format!("{h}.line"), Len, N(c.line_height), N(f.line_height)),
            p(h, "font-weight", &format!("{h}.weight"), Weight, N(crate::theme::heading_weight(l).0), N(500.)),
            p(h, "color", &format!("{h}.color"), Color, Inherit, Inherit),
            p(h, "margin-top", &format!("{h}.mt"), Len, N(c.mt), N(f.mt)),
            p(h, "margin-bottom", &format!("{h}.mb"), Len, N(c.mb), N(f.mb)),
        ]);
    }
    v.extend([
        p("strong", "font-weight", "strong.weight", Weight, N(700.), N(700.)),
        p("strong", "color", "strong.color", Color, Inherit, Inherit),
        p("em", "color", "em.color", Color, Inherit, Inherit),
        p("a", "color", "a.color", Color, Tok("link"), Tok("link")),
        p("a", "text-decoration", "a.underline", Underline, B(false), B(false)),
        p("a", "text-decoration-color", "a.underline-color", Color, Inherit, Inherit),
        p("a:hover", "color", "a.hover", Color, Tok("link_hover"), Tok("link_hover")),
        p("code", "color", "code.color", Color, Inherit, Inherit),
        p("code", "background-color", "code.bg", Color, Tok("code_chip"), Like("bg_overlay")),
        p("code", "border-color", "code.border", Color, Tok("code_chip_border"), Like("line_border")),
        p("code", "border-radius", "code.radius", Len, N(3.), N(4.)),
        p("code", "padding-left", "code.pad", Len, N(4.), N(2.)),
        p("pre", "font-family", "pre.font", Font, Family(SYSTEM_MONO), Family(SYSTEM_MONO)),
        p("pre", "font-size", "pre.size", Len, N(13.), N(14.)),
        p("pre", "line-height", "pre.line", Len, N(20.), N(22.)),
        p("pre", "color", "pre.color", Color, Tok("code_text"), Like("text_code")),
        p("pre", "background-color", "pre.bg", Color, Tok("code_bg"), Like("bg_overlay")),
        p("pre", "border-color", "pre.border", Color, Tok("code_border"), Like("line_border")),
        p("pre", "border-radius", "pre.radius", Len, N(6.), N(8.)),
        p(".line-numbers", "display", "pre.numbers", Display, B(true), B(true)),
        p(".line-numbers", "color", "pre.number-color", Color, Tok("code_line_number"), Like("text_caption")),
        p(".line-numbers", "background-color", "pre.gutter", Color, Tok("code_gutter"), Tok("code_gutter")),
        p("blockquote", "border-left-width", "quote.bar", Len, N(4.), N(2.)),
        p("blockquote", "border-left-color", "quote.bar-color", Color, Tok("quote_bar"), Tok("quote_bar")),
        p("blockquote", "padding-left", "quote.indent", Len, N(16.), N(14.)),
        p("blockquote", "color", "quote.color", Color, Inherit, Like("text_caption")),
        p("blockquote", "font-style", "quote.italic", Italic, B(false), B(false)),
        p("ul", "padding-left", "list.indent", Len, N(25.), N(25.)),
        p("ul li::marker", "color", "bullet.color", Color, Inherit, Like("primary")),
        p("ol li::marker", "color", "number.color", Color, Inherit, Like("primary")),
        p(".task", "width", "task.size", Len, N(17.), N(16.)),
        p(".task", "border-radius", "task.radius", Len, N(5.), N(4.)),
        p(".task", "border-color", "task.border", Color, Tok("todo_box"), Like("text")),
        p(".task:checked", "background-color", "task.checked", Color, Tok("primary"), Unused),
        p(".task:checked", "color", "task.check", Color, Rgb(0xffffff), Like("primary_500")),
        p(".task-done", "color", "done.color", Color, Tok("todo_done"), Tok("todo_done")),
        p(".task-done", "text-decoration", "done.strike", Strike, B(true), B(true)),
        p("hr", "border-top-style", "hr.style", LineStyle, Line(self::LineStyle::Dotted), Line(self::LineStyle::Solid)),
        p("hr", "border-top-width", "hr.width", Len, N(1.5), N(1.)),
        p("hr", "border-top-color", "hr.color", Color, Tok("separator_dots"), Like("line_divider")),
        p("table", "font-size", "table.size", Len, N(14.), N(14.)),
        p("table", "line-height", "table.line-height", Len, N(20.), N(22.)),
        p("table", "border-color", "table.line", Color, Tok("table_line"), Tok("table_line")),
        p("table", "border-radius", "table.radius", Len, N(0.), N(0.)),
        p("th", "background-color", "th.bg", Color, Tok("table_header"), Tok("table_header")),
        p(".callout", "border-radius", "callout.radius", Len, N(4.), N(8.)),
        p(".callout", "border-width", "callout.border", Len, N(1.), N(1.)),
        p(".callout", "padding-top", "callout.pad-y", Len, N(12.), N(16.)),
        p(".callout", "padding-left", "callout.pad-x", Len, N(14.), N(16.)),
    ]);
    for (sel, key, rgb) in [
        (".token.comment", "syntax.comment", 0x8d9096), (".token.keyword", "syntax.keyword", 0xb2565c), (".token.tag", "syntax.tag", 0xb2565c),
        (".token.string", "syntax.string", 0x89713a), (".token.number", "syntax.number", 0x9759b3), (".token.boolean", "syntax.literal", 0x9759b3),
        (".token.class-name", "syntax.type", 0x3878b1), (".token.attr-name", "syntax.attr", 0x3878b1), (".token.function", "syntax.function", 0x5f7e43),
    ] {
        v.push(p(sel, "color", key, Color, Rgb(rgb), Rgb(rgb)));
    }
    v
});

static BY_KEY: LazyLock<HashMap<&'static str, usize>> = LazyLock::new(|| PROPS.iter().enumerate().map(|(i, p)| (p.key.as_str(), i)).collect());

const FEISHU_UNDRAWN: &[(&str, &str)] = &[
    ("pre.color", "#4c4d50"), ("pre.bg", "#fbfbfb"), ("pre.border", "#eaebeb"), ("pre.number-color", "#c2c2c3"),
    ("task.border", "#00000038"), ("hr.color", "#1f222580"),
];

const RETIRED: &[&str] = &["scrollbar_thumb"];

#[cfg(test)]
static RULE_TOKENS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    PROPS.iter().flat_map(|p| [p.craft, p.feishu]).filter_map(|d| if let Def::Tok(t) = d { Some(t) } else { None }).collect()
});

fn canon_sel(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    match s.as_str() {
        "body" | ".markdown" | ".editor" => ".page".into(),
        "b" => "strong".into(),
        "i" => "em".into(),
        ".inline-code" | "p code" | ":not(pre) > code" => "code".into(),
        ".code-block" | "pre code" => "pre".into(),
        ".quote" => "blockquote".into(),
        ".divider" => "hr".into(),
        "ul ::marker" | "ul li::marker" => "ul li::marker".into(),
        "ol ::marker" | "ol li::marker" => "ol li::marker".into(),
        "input[type=checkbox]" | "input[type=\"checkbox\"]" | ".todo" => ".task".into(),
        "input[type=checkbox]:checked" | "input[type=\"checkbox\"]:checked" | ".todo:checked" | ".task.checked" => ".task:checked".into(),
        ".todo-done" | ".task.done" => ".task-done".into(),
        "td" | "th, td" => "table".into(),
        _ => s,
    }
}

#[derive(Default)]
pub struct Style {
    pub feishu: bool,
    pub tokens: Vec<Option<Hsla>>,
    values: HashMap<&'static str, Val>,
    palette: HashMap<String, Hsla>,
}

#[derive(Clone, Copy, Debug)]
enum Val { N(f32), C(Hsla), F(&'static str), B(bool), Line(LineStyle), Inherit }

impl Style {
    pub fn plain(feishu: bool) -> Style { Style { feishu, tokens: vec![None; TOKENS.len()], ..Default::default() } }
    fn def(&self, key: &str) -> Def {
        BY_KEY.get(key).map(|&i| if self.feishu { PROPS[i].feishu } else { PROPS[i].craft }).unwrap_or(Def::Unused)
    }
    pub fn num(&self, key: &str) -> f32 {
        match self.values.get(key) {
            Some(Val::N(n)) => *n,
            _ => match self.def(key) {
                Def::N(n) => n,
                _ => BY_KEY.get(key).and_then(|&i| if let Def::N(n) = PROPS[i].craft { Some(n) } else { None }).unwrap_or(0.),
            },
        }
    }
    pub fn color(&self, key: &str) -> Option<Hsla> {
        let min = match key { "a.color" => Some(4.5), "bullet.color" | "number.color" | "task.border" => Some(3.), _ => None };
        if key == "task.check" {
            return match self.values.get(key) {
                Some(Val::C(c)) => Some(*c),
                Some(Val::Inherit) => None,
                _ => match self.def(key) { Def::Rgb(v) => Some(gpui::rgb(v).into()), _ => self.color_raw(key) },
            };
        }
        let c = self.color_raw(key);
        match min { Some(m) => c.map(|c| crate::theme::lift(c, m)), None => c }
    }
    fn color_raw(&self, key: &str) -> Option<Hsla> {
        if let Some(p) = paper_preset().palette(crate::theme::dark())
            && let Some(c) = paper_color_for_key(key, p)
        {
            return Some(c);
        }
        if paper_preset() == PaperPreset::Default
            && let Some(s) = crate::theme::active_space_surface()
            && let Some(c) = space_color_for_key(key, self.feishu, s)
        {
            return Some(c);
        }
        match self.values.get(key) {
            Some(Val::C(c)) => Some(crate::theme::adapt(*c)),
            Some(Val::Inherit) => None,
            _ => match self.def(key) {
                Def::Tok(t) => Some(self.token(t)),
                Def::Rgb(v) => Some(crate::theme::c(v)),
                Def::Like(t) => Some(self.token(t)),
                _ => None,
            },
        }
    }
    pub fn flag(&self, key: &str) -> bool {
        match self.values.get(key) {
            Some(Val::B(b)) => *b,
            _ => match self.def(key) { Def::B(b) => b, _ => BY_KEY.get(key).is_some_and(|&i| matches!(PROPS[i].craft, Def::B(true))) },
        }
    }
    pub fn font(&self, key: &str) -> &'static str {
        match self.values.get(key) {
            Some(Val::F(f)) => f,
            _ => match self.def(key) { Def::Family(f) => f, _ => SYSTEM },
        }
    }
    pub fn line(&self, key: &str) -> LineStyle {
        match self.values.get(key) {
            Some(Val::Line(l)) => *l,
            _ => match self.def(key) { Def::Line(l) => l, _ => LineStyle::Dotted },
        }
    }
    pub fn token(&self, name: &str) -> Hsla {
        let i = TOKENS.iter().position(|t| *t == name).unwrap_or(0);
        self.tokens[i].map(crate::theme::adapt).unwrap_or_else(|| crate::editor_theme::base_color(i, self.feishu))
    }
    pub fn palette(&self, kind: &str, name: &str) -> Option<Hsla> {
        if self.palette.is_empty() { return None }
        self.palette.get(&format!("{kind}.{name}")).copied().map(if kind == "highlight" { crate::theme::mark } else { crate::theme::adapt })
    }
    pub fn named(&self, kind: &str, name: &str) -> Option<Hsla> { self.palette(kind, name).or_else(|| base_named(kind, name, self.feishu)) }
    pub fn callout_border(&self, name: &str) -> Option<Hsla> {
        let hue = name.strip_prefix("light-").or_else(|| name.strip_prefix("medium-")).unwrap_or(name);
        self.palette("border", hue).or_else(|| base_named("border", name, self.feishu))
    }
}

pub struct Theme {
    pub id: String,
    pub name: String,
    pub name_en: Option<String>,
    pub bundled: Option<&'static str>,
    pub style: &'static Style,
    pub warnings: Vec<String>,
    pub edited: bool,
}

impl Theme {
    pub fn name(&self) -> &str { if crate::settings::english() { self.name_en.as_deref().unwrap_or(&self.name) } else { &self.name } }
    pub fn customized(&self) -> bool { self.edited }
}

pub const BUNDLED: [(&str, &str); 4] = [
    ("craft", include_str!("../assets/themes/craft.css")),
    ("feishu", include_str!("../assets/themes/feishu.css")),
    ("notion", include_str!("../assets/themes/notion.css")),
    ("obsidian", include_str!("../assets/themes/obsidian.css")),
];

static THEMES: RwLock<Vec<Theme>> = RwLock::new(Vec::new());
static ERRORS: RwLock<Vec<String>> = RwLock::new(Vec::new());
static ACTIVE: AtomicPtr<Style> = AtomicPtr::new(std::ptr::null_mut());
static GENERATION: AtomicU64 = AtomicU64::new(0);
static PLAIN: LazyLock<Style> = LazyLock::new(|| Style::plain(false));

pub fn active() -> &'static Style {
    #[cfg(test)]
    if let Some(st) = TEST_STYLE.with(|t| t.get()) { return st }
    let p = ACTIVE.load(Ordering::Relaxed);
    if p.is_null() { &PLAIN } else { unsafe { &*p } }
}
#[cfg(test)]
thread_local! { static TEST_STYLE: std::cell::Cell<Option<&'static Style>> = const { std::cell::Cell::new(None) }; }
#[cfg(test)]
pub fn with_style<R>(st: &'static Style, f: impl FnOnce() -> R) -> R {
    let was = TEST_STYLE.with(|t| t.replace(Some(st)));
    let r = f();
    TEST_STYLE.with(|t| t.set(was));
    r
}
#[cfg(test)]
pub fn test_base() -> Option<bool> { TEST_STYLE.with(|t| t.get()).map(|st| st.feishu) }
pub fn color(i: usize) -> Option<Hsla> {
    if let Some(p) = paper_preset().palette(crate::theme::dark())
        && let Some(c) = TOKENS.get(i).and_then(|name| paper_color_for_token(name, p))
    {
        return Some(c);
    }
    if paper_preset() == PaperPreset::Default
        && let Some(s) = crate::theme::active_space_surface()
        && let Some(c) = TOKENS.get(i).and_then(|name| space_color_for_token(name, s))
    {
        return Some(c);
    }
    let c = active().tokens.get(i).copied().flatten().map(crate::theme::adapt)?;
    Some(if TOKENS[i].starts_with("link") { crate::theme::lift(c, 4.5) } else { c })
}

static DOC_FONT: RwLock<Option<&'static str>> = RwLock::new(None);

pub fn set_doc_font(family: &str) { crate::fonts::store(&DOC_FONT, family) }

static CODE_FONT: RwLock<Option<&'static str>> = RwLock::new(None);
pub fn set_code_font(family: &str) { crate::fonts::store(&CODE_FONT, family) }

pub fn doc_font(key: &str) -> &'static str { doc_font_in(active(), key) }

pub fn doc_font_in(st: &Style, key: &str) -> &'static str {
    if key == "pre.font" { return CODE_FONT.read().unwrap().unwrap_or_else(|| st.font(key)) }
    pick_font(*DOC_FONT.read().unwrap(), st, key)
}

fn pick_font(chosen: Option<&'static str>, st: &Style, key: &str) -> &'static str {
    match chosen {
        Some(family) if key.ends_with(".font") && key != "pre.font" => family,
        _ => st.font(key),
    }
}

static DOC_STEP: AtomicI32 = AtomicI32::new(0);

pub fn doc_step(pref: &str) -> i32 { match pref { "small" => -1, "large" => 2, "xlarge" => 4, _ => 0 } }
pub const DOC_PRESETS: [&str; 4] = ["small", "", "large", "xlarge"];
pub const DOC_MIN: f32 = 12.;
pub const DOC_MAX: f32 = 28.;
pub fn doc_zoom_step(pt: f32, body: f32, up: bool) -> f32 {
    let mut stops: Vec<f32> = (12..=18).map(|n| n as f32).chain([20., 22., 24., 26., 28.]).collect();
    if (DOC_MIN..=DOC_MAX).contains(&body) && !stops.contains(&body) { stops.push(body); stops.sort_by(f32::total_cmp); }
    match up {
        true => stops.iter().copied().find(|&s| s > pt + 0.01).unwrap_or(pt.max(DOC_MAX)),
        false => stops.iter().rev().copied().find(|&s| s < pt - 0.01).unwrap_or(pt.min(DOC_MIN)),
    }
}
pub fn doc_pref_for(pt: f32, body: f32) -> String {
    DOC_PRESETS.iter().find(|n| doc_size_pt(n, body) == pt).map_or_else(|| format!("{pt}"), |n| n.to_string())
}
pub fn custom_size(pref: &str) -> Option<f32> { pref.trim().parse::<f32>().ok().filter(|n| (DOC_MIN..=DOC_MAX).contains(n)).map(f32::round) }
static DOC_ABS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn set_doc_size(pref: &str) {
    let abs = custom_size(pref).unwrap_or(0.).to_bits();
    let step = DOC_STEP.swap(doc_step(pref), Ordering::Relaxed) != doc_step(pref);
    if step | (DOC_ABS.swap(abs, Ordering::Relaxed) != abs) { touch(); }
}
pub fn doc_size_pt(pref: &str, body: f32) -> f32 { custom_size(pref).unwrap_or(body + doc_step(pref) as f32) }

pub fn doc_len(n: f32) -> f32 {
    let (live, body) = (f32::from_bits(DOC_LIVE.load(Ordering::Relaxed)), active().num("page.size"));
    if live > 0. && body > 0. && live_ms() < DOC_LIVE_UNTIL.load(Ordering::Relaxed) { return (n * live / body).round() }
    doc_len_in(active(), n)
}
static DOC_LIVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static DOC_LIVE_UNTIL: AtomicU64 = AtomicU64::new(0);
fn live_ms() -> u64 {
    static T0: LazyLock<web_time::Instant> = LazyLock::new(web_time::Instant::now);
    T0.elapsed().as_millis() as u64
}
pub fn set_doc_live(pt: f32) {
    DOC_LIVE_UNTIL.store(live_ms() + 500, Ordering::Relaxed);
    if DOC_LIVE.swap(pt.to_bits(), Ordering::Relaxed) != pt.to_bits() { touch(); }
}

static LINE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static GAP_MODE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static GAP_ABS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub const LINE_PRESETS: [&str; 3] = ["compact", "", "loose"];
pub const LINE_MIN: f32 = 1.2;
pub const LINE_MAX: f32 = 2.5;
pub const GAP_PRESETS: [&str; 3] = ["compact", "", "loose"];
pub const GAP_MIN: f32 = 0.;
pub const GAP_MAX: f32 = 40.;
pub fn line_factor(pref: &str) -> Option<f32> {
    match pref.trim() {
        "compact" => Some(1.4),
        "loose" => Some(1.85),
        p => p.parse::<f32>().ok().filter(|n| (LINE_MIN..=LINE_MAX).contains(n)).map(|n| (n * 10.).round() / 10.),
    }
}
pub fn gap_for(pref: &str, gap: f32, body: f32) -> f32 {
    match pref.trim() {
        "compact" => (gap * 0.4).round(),
        "loose" => (gap + body * 0.6).round(),
        p => p.parse::<f32>().ok().filter(|n| (GAP_MIN..=GAP_MAX).contains(n)).map_or(gap, f32::round),
    }
}
pub fn set_spacing(line: &str, gap: &str) {
    let l = line_factor(line).unwrap_or(0.).to_bits();
    let (mode, abs) = match gap.trim() { "compact" => (1, 0.), "loose" => (2, 0.), p => match p.parse::<f32>().ok().filter(|n| (GAP_MIN..=GAP_MAX).contains(n)) { Some(n) => (3, n.round()), None => (0, 0.) } };
    let changed = (LINE.swap(l, Ordering::Relaxed) != l) | (GAP_MODE.swap(mode, Ordering::Relaxed) != mode) | (GAP_ABS.swap(abs.to_bits(), Ordering::Relaxed) != abs.to_bits());
    if changed { touch(); }
}
pub fn body_line_for(size: f32, theme: f32) -> f32 {
    let f = f32::from_bits(LINE.load(Ordering::Relaxed));
    if f > 0. { (size * f).round() } else { theme }
}
pub fn block_gap_for(gap: f32, body: f32) -> f32 {
    match GAP_MODE.load(Ordering::Relaxed) {
        1 => gap_for("compact", gap, body),
        2 => gap_for("loose", gap, body),
        3 => f32::from_bits(GAP_ABS.load(Ordering::Relaxed)),
        _ => gap,
    }
}

pub fn doc_len_in(st: &Style, n: f32) -> f32 {
    let body = st.num("page.size");
    let abs = f32::from_bits(DOC_ABS.load(Ordering::Relaxed));
    let step = if abs > 0. { (abs - body).round() as i32 } else { DOC_STEP.load(Ordering::Relaxed) };
    scale_len(n, body, step)
}

fn scale_len(n: f32, body: f32, step: i32) -> f32 {
    if step == 0 || body <= 0. { return n }
    (n * (body + step as f32).max(1.) / body).round()
}
pub fn generation() -> u64 { GENERATION.load(Ordering::Relaxed) }
pub fn touch() { GENERATION.fetch_add(1, Ordering::Relaxed); }
pub fn themes() -> std::sync::RwLockReadGuard<'static, Vec<Theme>> { THEMES.read().unwrap() }
pub fn errors() -> Vec<String> { ERRORS.read().unwrap().clone() }
pub fn dir() -> PathBuf {
    crate::store::Store::settings_dir().join("themes")
}
pub fn legacy_dir() -> Option<PathBuf> {
    let root = crate::store::Store::active_dir();
    if !root.join(crate::store::INTERNAL).exists() { return None; }
    let legacy = crate::store::Store::themes_dir_of(&root);
    (legacy != dir() && legacy.fs_exists()).then_some(legacy)
}

struct Rule { sels: Vec<String>, decls: Vec<(String, String)> }

fn rules(css: &str) -> Vec<Rule> {
    let mut s = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        s.push_str(&rest[..i]);
        rest = rest[i + 2..].find("*/").map_or("", |j| &rest[i + 2 + j + 2..]);
    }
    s.push_str(rest);
    let chars: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let (mut i, mut start) = (0, 0);
    while i < chars.len() {
        if chars[i] != '{' { i += 1; continue }
        let sel: String = chars[start..i].iter().collect();
        let (mut depth, mut j) = (0, i);
        while j < chars.len() {
            match chars[j] { '{' => depth += 1, '}' => { depth -= 1; if depth == 0 { break } } _ => {} }
            j += 1;
        }
        let body: String = chars[i + 1..j.min(chars.len())].iter().collect();
        i = j + 1;
        start = i;
        let sel = sel.trim();
        if sel.starts_with('@') || body.contains('{') { continue }
        let mut decls = vec![];
        let (mut paren, mut quote, mut from) = (0, None::<char>, 0);
        for (k, ch) in body.char_indices() {
            match ch {
                '"' | '\'' if quote == Some(ch) => quote = None,
                '"' | '\'' if quote.is_none() => quote = Some(ch),
                '(' if quote.is_none() => paren += 1,
                ')' if quote.is_none() => paren -= 1,
                ';' if quote.is_none() && paren == 0 => { decls.push(&body[from..k]); from = k + 1; }
                _ => {}
            }
        }
        decls.push(&body[from..]);
        let decls = decls.into_iter().filter_map(|d| {
            let (n, v) = d.split_once(':')?;
            let v = v.trim().trim_end_matches("!important").trim();
            (!n.trim().is_empty() && !v.is_empty()).then(|| (n.trim().to_lowercase(), v.to_string()))
        }).collect();
        out.push(Rule { sels: sel.split(',').map(canon_sel).filter(|s| !s.is_empty()).collect(), decls });
    }
    out
}

fn subst(v: &str, vars: &HashMap<String, String>, depth: u8) -> String {
    let Some(i) = v.find("var(") else { return v.to_string() };
    if depth > 8 { return v.to_string() }
    let open = i + 4;
    let (mut d, mut end) = (1, v.len());
    for (k, ch) in v[open..].char_indices() {
        match ch { '(' => d += 1, ')' => { d -= 1; if d == 0 { end = open + k; break } } _ => {} }
    }
    let inner = &v[open..end];
    let (name, fallback) = match inner.split_once(',') { Some((n, f)) => (n.trim(), Some(f.trim())), None => (inner.trim(), None) };
    let rep = vars.get(name).cloned().or(fallback.map(str::to_string)).unwrap_or_default();
    let rep = subst(&rep, vars, depth + 1);
    subst(&format!("{}{}{}", &v[..i], rep, &v[(end + 1).min(v.len())..]), vars, depth + 1)
}

fn unquote(s: &str) -> String { s.trim().trim_matches(|c| c == '"' || c == '\'').to_string() }

pub fn parse_color(v: &str) -> Option<Hsla> {
    let v = v.trim().to_lowercase();
    let rgba = |r: f32, g: f32, b: f32, a: f32| -> Hsla { gpui::Rgba { r: r / 255., g: g / 255., b: b / 255., a }.into() };
    match v.as_str() {
        "transparent" => return Some(rgba(0., 0., 0., 0.)),
        "white" => return Some(rgba(255., 255., 255., 1.)),
        "black" => return Some(rgba(0., 0., 0., 1.)),
        _ => {}
    }
    if let Some(h) = v.strip_prefix('#') {
        let x = |s: &str| u8::from_str_radix(s, 16).ok().map(f32::from);
        let c: Vec<char> = h.chars().collect();
        let d = |c: char| x(&c.to_string()).map(|n| n * 17.);
        return match c.len() {
            3 | 4 => Some(rgba(d(c[0])?, d(c[1])?, d(c[2])?, if c.len() == 4 { d(c[3])? / 255. } else { 1. })),
            6 | 8 => Some(rgba(x(&h[0..2])?, x(&h[2..4])?, x(&h[4..6])?, if c.len() == 8 { x(&h[6..8])? / 255. } else { 1. })),
            _ => None,
        };
    }
    let (f, inner) = v.split_once('(')?;
    let inner = inner.strip_suffix(')')?;
    let parts: Vec<&str> = inner.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
    if parts.len() < 3 { return None }
    let alpha = |s: Option<&&str>| -> Option<f32> { match s { None => Some(1.), Some(s) => s.strip_suffix('%').map_or_else(|| s.parse().ok(), |p| p.parse::<f32>().ok().map(|n| n / 100.)) } };
    match f.trim() {
        "rgb" | "rgba" => {
            let ch = |s: &str| -> Option<f32> { s.strip_suffix('%').map_or_else(|| s.parse().ok(), |p| p.parse::<f32>().ok().map(|n| n * 2.55)) };
            Some(rgba(ch(parts[0])?, ch(parts[1])?, ch(parts[2])?, alpha(parts.get(3))?))
        }
        "hsl" | "hsla" => {
            let h: f32 = parts[0].trim_end_matches("deg").parse().ok()?;
            let s: f32 = parts[1].trim_end_matches('%').parse::<f32>().ok()? / 100.;
            let l: f32 = parts[2].trim_end_matches('%').parse::<f32>().ok()? / 100.;
            Some(gpui::hsla(h.rem_euclid(360.) / 360., s, l, alpha(parts.get(3))?))
        }
        _ => None,
    }
}

fn parse_len(v: &str, em: f32, unitless: Option<f32>) -> Option<f32> {
    let v = v.trim().to_lowercase();
    let num = |s: &str| s.trim().parse::<f32>().ok();
    if let Some(n) = v.strip_suffix("px").or_else(|| v.strip_suffix("pt")) { return num(n) }
    if let Some(n) = v.strip_suffix("rem") { return num(n).map(|n| n * 16.) }
    if let Some(n) = v.strip_suffix("em") { return num(n).map(|n| n * em) }
    if let Some(n) = v.strip_suffix('%') { return num(n).map(|n| n / 100. * unitless.unwrap_or(em)) }
    if v == "0" { return Some(0.) }
    num(&v).and_then(|n| unitless.map(|u| n * u))
}

fn parse_weight(v: &str) -> Option<f32> {
    match v.trim() { "normal" => Some(400.), "bold" => Some(700.), n => n.parse().ok().filter(|n| (1. ..=1000.).contains(n)) }
}

fn parse_font<'a>(v: &str, fonts: &mut dyn FnMut() -> &'a [String]) -> Option<&'static str> {
    for f in v.split(',').map(unquote) {
        let alias = match f.to_lowercase().as_str() {
            "system-ui" | "-apple-system" | "blinkmacsystemfont" | "ui-sans-serif" | "sans-serif" => Some(SYSTEM),
            "ui-monospace" | "monospace" | "sfmono-regular" | "sf mono" => Some(SYSTEM_MONO),
            "ui-serif" | "serif" => Some("Times New Roman"),
            _ => None,
        };
        if let Some(a) = alias { return Some(a) }
        if f.starts_with('.') { return Some(Box::leak(f.into_boxed_str())); }
        let fonts = fonts();
        if fonts.is_empty() || fonts.iter().any(|x| x.eq_ignore_ascii_case(&f)) {
            return Some(Box::leak(f.into_boxed_str()));
        }
    }
    None
}

fn border(v: &str) -> (Option<String>, Option<&'static str>, Option<String>) {
    let (mut w, mut s, mut c) = (None, None, None);
    let mut parts = vec![];
    let (mut depth, mut cur) = (0, String::new());
    for ch in v.chars() {
        match ch {
            '(' => { depth += 1; cur.push(ch) }
            ')' => { depth -= 1; cur.push(ch) }
            ' ' if depth == 0 => { if !cur.is_empty() { parts.push(std::mem::take(&mut cur)) } }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() { parts.push(cur) }
    for p in parts {
        match p.as_str() {
            "solid" => s = Some("solid"),
            "dotted" => s = Some("dotted"),
            "dashed" => s = Some("dashed"),
            "none" => w = Some("0".into()),
            p if p.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.') => w = Some(p.to_string()),
            p => c = Some(p.to_string()),
        }
    }
    (w, s, c)
}

pub struct Meta { pub name: Option<String>, pub name_en: Option<String> }

fn palette_names(kind: &str) -> Vec<&'static str> {
    match kind {
        "color" | "border" => crate::palette::HUES.to_vec(),
        "highlight" => crate::palette::BG_COLORS.iter().flatten().copied().collect(),
        _ => crate::palette::CALLOUT_BG_COLORS.iter().flatten().copied().collect(),
    }
}

pub fn parse(css: &str, fonts: &[String]) -> Result<(Style, Meta, Vec<String>), String> {
    parse_with_fonts(css, &mut || fonts)
}

fn parse_with_fonts<'a>(css: &str, fonts: &mut dyn FnMut() -> &'a [String]) -> Result<(Style, Meta, Vec<String>), String> {
    let rules = rules(css);
    let mut vars: HashMap<String, String> = HashMap::new();
    for r in rules.iter().filter(|r| r.sels.iter().any(|s| s == ":root")) {
        for (n, v) in &r.decls {
            if n.starts_with("--") { vars.insert(n.clone(), v.clone()); }
        }
    }
    let var = |n: &str| vars.get(n).map(|v| unquote(&subst(v, &vars, 0)));
    let feishu = match var("--theme-base").as_deref() { None | Some("craft") => false, Some("feishu") => true, Some(b) => return Err(format!("--theme-base: {b}")) };
    let meta = Meta { name: var("--theme-name"), name_en: var("--theme-name-en") };
    let mut st = Style::plain(feishu);
    let mut warn = vec![];
    if css.contains("@media") {
        warn.push(format!("@media … — {}", crate::settings::tr("深色效果由浅色配色推算，主题不能单独写深色值", "the dark look is worked out from the light colours; a theme can't set its own")));
    }
    for (n, v) in &vars {
        let v = subst(v, &vars, 0);
        for kind in ["color", "background", "callout", "highlight", "border"] {
            if let Some(name) = n.strip_prefix(&format!("--{kind}-")).filter(|name| palette_names(kind).contains(name)) {
                match parse_color(&v) { Some(c) => { st.palette.insert(format!("{kind}.{name}"), c); } None => warn.push(format!("{n}: {v}")) }
            }
        }
        if let Some(t) = n.strip_prefix("--token-") {
            let t = t.replace('-', "_");
            if RETIRED.contains(&t.as_str()) { continue }
            match (TOKENS.iter().position(|x| *x == t), parse_color(&v)) {
                (Some(i), Some(c)) => st.tokens[i] = Some(c),
                _ => warn.push(format!("{n}: {v}")),
            }
        }
    }
    let mut raw: Vec<(&'static Prop, String)> = vec![];
    for r in &rules {
        for sel in &r.sels {
            if sel == ":root" { continue }
            for (n, v) in &r.decls {
                let v = subst(v, &vars, 0);
                let mut set = |prop: &str, val: String| {
                    let targets: Vec<&str> = if sel == "li::marker" { vec!["ul li::marker", "ol li::marker"] } else { vec![sel.as_str()] };
                    let mut hit = false;
                    for t in targets {
                        if let Some(p) = PROPS.iter().find(|p| p.sel == t && p.prop == prop) { raw.push((p, val.clone())); hit = true; }
                    }
                    if !hit { warn.push(format!("{sel} {{ {prop} }}")) }
                };
                match n.as_str() {
                    "border-left" | "border-top" | "border" => {
                        let side = if n == "border" && sel == "hr" { "border-top" } else { n.as_str() };
                        let (w, s, c) = border(&v);
                        if let Some(w) = w { set(&format!("{side}-width"), w) }
                        if let Some(s) = s.filter(|_| side == "border-top") { set("border-top-style", s.into()) }
                        if let Some(c) = c { set(&format!("{side}-color"), c) }
                    }
                    "background" => set("background-color", v),
                    "padding" => {
                        let p: Vec<&str> = v.split_whitespace().collect();
                        let (top, left) = match p.len() { 1 => (p[0], p[0]), 2 | 3 => (p[0], p[1]), _ => (p[0], p[3]) };
                        set("padding-top", top.into());
                        set("padding-left", left.into());
                    }
                    "height" if sel == ".task" => set("width", v),
                    "text-decoration" | "text-decoration-line" => {
                        let mut parts = v.split_whitespace();
                        let first = parts.next().unwrap_or("").to_string();
                        let rest: Vec<&str> = parts.collect();
                        set("text-decoration", first);
                        if !rest.is_empty() && sel == "a" { set("text-decoration-color", rest.join(" ")) }
                    }
                    "border-style" if sel == "hr" => set("border-top-style", v),
                    "border-width" if sel == "hr" => set("border-top-width", v),
                    "border-color" if sel == "hr" => set("border-top-color", v),
                    _ => set(n, v),
                }
            }
        }
    }
    let base = Style::plain(feishu);
    let last = |key: &str| raw.iter().rev().find(|(p, _)| p.key == key).map(|(_, v)| v.clone());
    let body = last("page.size").and_then(|v| parse_len(&v, 16., None)).unwrap_or_else(|| base.num("page.size"));
    let size_of = |el: &str| -> f32 {
        let key = format!("{el}.size");
        last(&key).and_then(|v| parse_len(&v, body, None)).unwrap_or_else(|| base.num(&key))
    };
    for (p, v) in &raw {
        let el = p.key.split('.').next().unwrap_or("");
        let em = match el { "page" | "p" | "list" | "quote" | "task" | "code" | "callout" | "hr" | "strong" | "em" | "a" | "done" | "bullet" | "number" | "selection" | "th" => body, e => size_of(e) };
        let unitless = (p.prop == "line-height").then_some(em);
        let val = match p.kind {
            Kind::Len => parse_len(v, if p.prop == "font-size" { body } else { em }, unitless).filter(|n| (0. ..2000.).contains(n)).map(Val::N),
            Kind::Weight => parse_weight(v).map(Val::N),
            Kind::Color if matches!(v.trim().to_lowercase().as_str(), "inherit" | "currentcolor") => Some(Val::Inherit),
            Kind::Color => parse_color(v).map(Val::C),
            Kind::Font => parse_font(v, fonts).map(Val::F),
            Kind::Underline => match v.trim() { "underline" => Some(Val::B(true)), "none" => Some(Val::B(false)), _ => None },
            Kind::Strike => match v.trim() { "line-through" => Some(Val::B(true)), "none" => Some(Val::B(false)), _ => None },
            Kind::Display => match v.trim() { "none" => Some(Val::B(false)), "block" | "inline" | "flex" => Some(Val::B(true)), _ => None },
            Kind::Italic => match v.trim() { "italic" | "oblique" => Some(Val::B(true)), "normal" => Some(Val::B(false)), _ => None },
            Kind::LineStyle => match v.trim() { "dotted" => Some(Val::Line(LineStyle::Dotted)), "solid" => Some(Val::Line(LineStyle::Solid)), "dashed" => Some(Val::Line(LineStyle::Dashed)), _ => None },
        };
        let Some(val) = val else { warn.push(format!("{} {{ {}: {v} }}", p.sel, p.prop)); continue };
        let def = if feishu { p.feishu } else { p.craft };
        if feishu && FEISHU_UNDRAWN.iter().any(|(k, old)| *k == p.key && v.trim().eq_ignore_ascii_case(old)) { continue }
        if matches!(def, Def::Unused) {
            warn.push(format!("{} {{ {} }} — {}", p.sel, p.prop, crate::settings::tr("飞书基础样式不使用", "unused by the feishu base")));
            continue;
        }
        if let (Def::Tok(t), Val::C(c)) = (def, val) {
            st.tokens[TOKENS.iter().position(|x| *x == t).unwrap()] = Some(c);
        }
        st.values.insert(p.key.as_str(), val);
    }
    warn.sort();
    warn.dedup();
    Ok((st, meta, warn))
}

fn theme_of(id: String, css: &str, bundled: Option<&'static str>, parsed: (Style, Meta, Vec<String>)) -> Theme {
    let (mut st, m, w) = parsed;
    let edited = bundled.is_some_and(|b| b != css);
    if !edited && matches!(id.as_str(), "craft" | "feishu") {
        st = Style::plain(st.feishu);
    }
    Theme { name: m.name.unwrap_or_else(|| id.clone()), id, name_en: m.name_en, bundled, style: Box::leak(Box::new(st)), warnings: w, edited }
}

static ALL_LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn all_loaded() -> bool { ALL_LOADED.load(Ordering::Relaxed) }

pub fn load(selected: &str, all: bool, font_source: impl FnOnce() -> Vec<String>) {
    let fonts = std::cell::OnceCell::new();
    let mut source = Some(font_source);
    let mut resolve_fonts = || fonts.get_or_init(|| source.take().unwrap()()).as_slice();
    let mut list: Vec<Theme> = vec![];
    for (id, css) in BUNDLED.iter().copied().filter(|(id, _)| all || *id == selected) {
        match parse(css, &[]) {
            Ok(p) => list.push(theme_of(id.into(), css, Some(css), p)),
            Err(e) => eprintln!("bundled theme {id}: {e}"),
        }
    }
    let mut errors = vec![];
    let mut dirs = Vec::with_capacity(2);
    if let Some(legacy) = legacy_dir() { dirs.push(legacy); }
    dirs.push(dir());
    let mut files: Vec<PathBuf> = vec![];
    for base in &dirs {
        let mut group: Vec<PathBuf> = if all {
            fdl_core::vfs::read_dir(base).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "css")).collect()).unwrap_or_default()
        } else if !selected.is_empty() && std::path::Path::new(selected).file_name().is_some_and(|n| n == selected) {
            vec![base.join(format!("{selected}.css"))]
        } else { vec![] };
        group.sort();
        files.extend(group);
    }
    for p in files {
        if !all && !p.fs_exists() { continue; }
        let id = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let file = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        match fdl_core::vfs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| parse_with_fonts(&t, &mut resolve_fonts).map(|parsed| (t, parsed))) {
            Ok((text, parsed)) => {
                let bundled = BUNDLED.iter().find(|(b, _)| *b == id).map(|(_, css)| *css);
                let t = theme_of(id.clone(), &text, bundled, parsed);
                match list.iter().position(|x| x.id == id) { Some(i) => list[i] = t, None => list.push(t) }
            }
            Err(e) => errors.push(format!("{file}: {e}")),
        }
    }
    list.sort_by_key(|t| t.id != "feishu");
    if list.is_empty() {
        let (id, css) = BUNDLED[0];
        if let Ok(p) = parse(css, &[]) { list.push(theme_of(id.into(), css, Some(css), p)); }
        let p = dir().join("craft.css");
        let p = if p.fs_exists() { Some(p) } else { legacy_dir().map(|d| d.join("craft.css")).filter(|p| p.fs_exists()) };
        if selected != "craft" && let Some(p) = p {
            match fdl_core::vfs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| parse_with_fonts(&t, &mut resolve_fonts).map(|parsed| (t, parsed))) {
                Ok((text, parsed)) => list[0] = theme_of(id.into(), &text, Some(css), parsed),
                Err(e) => errors.push(format!("craft.css: {e}")),
            }
        }
    }
    ALL_LOADED.store(all, Ordering::Relaxed);
    *THEMES.write().unwrap() = list;
    *ERRORS.write().unwrap() = errors;
    select(selected);
}

pub fn select(id: &str) -> String {
    let list = THEMES.read().unwrap();
    let Some(t) = list.iter().find(|t| t.id == id).or_else(|| list.first()) else { return "craft".into() };
    ACTIVE.store(t.style as *const Style as *mut Style, Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
    crate::settings::set_base(t.style.feishu);
    t.id.clone()
}

pub fn stamp() -> Vec<(PathBuf, web_time::SystemTime, u64)> {
    let mut dirs = vec![dir()];
    if let Some(legacy) = legacy_dir() { dirs.push(legacy); }
    let mut v = vec![];
    for base in dirs {
        if let Ok(rd) = fdl_core::vfs::read_dir(base) {
            v.extend(rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "css"))
                .filter_map(|e| { let m = e.metadata().ok()?; Some((e.path(), m.modified().ok()?, m.len())) }));
        }
    }
    v.sort();
    v
}

#[cfg(test)]
fn css_color(c: Hsla) -> String {
    let c = gpui::Rgba::from(c);
    let b = |v: f32| (v * 255.).round() as u8;
    if b(c.a) == 255 { format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b)) } else { format!("#{:02x}{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b), b(c.a)) }
}

#[cfg(test)]
fn css_font(f: &str) -> String {
    match f { SYSTEM => "system-ui".into(), SYSTEM_MONO => "ui-monospace".into(), f if f.contains(' ') => format!("\"{f}\""), f => f.into() }
}

#[cfg(test)]
fn css_num(n: f32) -> String { if n.fract() == 0. { format!("{n:.0}") } else { format!("{}", (n * 100.).round() / 100.) } }

fn base_named(kind: &str, name: &str, feishu: bool) -> Option<Hsla> {
    match (kind, feishu) {
        ("color", false) => crate::theme::text_color(name),
        ("color", true) => crate::feishu_theme::text_color(name),
        ("background", false) => crate::theme::block_bg(name),
        ("background", true) => crate::feishu_theme::block_bg(name),
        ("callout", false) => crate::theme::callout_bg(name),
        ("callout", true) => crate::feishu_theme::callout_bg(name),
        ("highlight", false) => crate::theme::bg_color(name),
        ("highlight", true) => crate::feishu_theme::bg_color(name),
        ("border", false) => crate::theme::callout_border(name),
        ("border", true) => crate::feishu_theme::callout_border(name),
        _ => None,
    }
}

#[cfg(test)]
fn base_css(feishu: bool, name: &str, name_en: &str, description: &str) -> String {
    let st = Style::plain(feishu);
    let mut out = format!("/*\n * Oh My Notes document theme: {name_en}\n *\n * Each property shows its current value. Save edits to see them immediately.\n * See docs/THEMES.md for selectors and properties.\n */\n\n:root {{\n");
    out += &format!("  --theme-name: \"{name}\";\n  --theme-name-en: \"{name_en}\";\n  --theme-author: \"oh-my-notes\";\n  --theme-description: \"{description}\";\n  /* Block rendering style: craft or feishu */\n  --theme-base: {};\n", if feishu { "feishu" } else { "craft" });
    for (kind, title) in [("color", "Text colors"), ("highlight", "Text highlights"), ("background", "Block backgrounds"), ("callout", "Callout fills"), ("border", "Callout borders")] {
        out += &format!("\n  /* {title} */\n");
        for n in palette_names(kind) {
            if let Some(c) = base_named(kind, n, feishu) { out += &format!("  --{kind}-{n}: {};\n", css_color(c)); }
        }
    }
    out += "\n  /* Other document UI details (selection, hover, table tools, etc.) */\n";
    for (i, t) in TOKENS.iter().enumerate() {
        if *t != "window" && !RULE_TOKENS.contains(t) { out += &format!("  --token-{}: {};\n", t.replace('_', "-"), css_color(crate::editor_theme::base_color(i, feishu))); }
    }
    out += "}\n";
    let mut sel = "";
    for p in PROPS.iter() {
        let def = if feishu { p.feishu } else { p.craft };
        if matches!(def, Def::Unused) { continue }
        if p.sel != sel {
            if !sel.is_empty() { out += "}\n" }
            out += &format!("\n{} {{\n", p.sel);
            sel = p.sel;
        }
        let v = match p.kind {
            Kind::Len => format!("{}px", css_num(st.num(&p.key))),
            Kind::Weight => css_num(st.num(&p.key)),
            Kind::Color => st.color(&p.key).map_or_else(|| "inherit".into(), css_color),
            Kind::Font if feishu && p.key == "pre.font" => "Menlo".into(),
            Kind::Font => css_font(st.font(&p.key)),
            Kind::Underline => if st.flag(&p.key) { "underline" } else { "none" }.into(),
            Kind::Strike => if st.flag(&p.key) { "line-through" } else { "none" }.into(),
            Kind::Display => if st.flag(&p.key) { "block" } else { "none" }.into(),
            Kind::Italic => if st.flag(&p.key) { "italic" } else { "normal" }.into(),
            Kind::LineStyle => match st.line(&p.key) { LineStyle::Dotted => "dotted", LineStyle::Solid => "solid", LineStyle::Dashed => "dashed" }.into(),
        };
        out += &format!("  {}: {v};\n", p.prop);
    }
    out += "}\n";
    out
}

#[cfg(test)]
const CRAFT_DESCRIPTION: &str = "Craft for macOS 的文档样式：SF Pro 15 / 22，虚点分隔线，蓝色强调。";
#[cfg(test)]
const FEISHU_DESCRIPTION: &str = "飞书文档的正文样式：16 / 26，标题 Medium，蓝色链接。";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doc_typography_size_zoom_and_font_selection() {
        assert_eq!(doc_zoom_step(16., 16., true), 17.);
        assert_eq!(doc_zoom_step(18., 16., true), 20.);
        assert_eq!(doc_zoom_step(20., 16., false), 18.);
        assert_eq!(doc_zoom_step(28., 16., true), 28.);
        assert_eq!(doc_zoom_step(12., 16., false), 12.);
        assert_eq!(doc_zoom_step(19., 16., true), 20.);
        assert_eq!(doc_zoom_step(15., 15.5, true), 15.5);
        assert_eq!((doc_pref_for(16., 16.), doc_pref_for(18., 16.), doc_pref_for(22., 16.)), ("".into(), "large".into(), "22".into()));
        for (pref, pt) in [("small", 15.), ("", 16.), ("large", 18.), ("xlarge", 20.), ("17", 17.), ("12", 12.), ("24", 24.)] {
            assert_eq!(doc_size_pt(pref, 16.), pt, "{pref:?}");
        }
        assert_eq!((custom_size("small"), custom_size("30"), custom_size(" 18 ")), (None, None, Some(18.)));
        assert_eq!((doc_step(""), doc_step("huge"), scale_len(55.25, 16., 0)), (0, 0, 55.25));
        assert_eq!([doc_step("small"), doc_step("large"), doc_step("xlarge")].map(|s| scale_len(15., 15., s)), [14., 17., 19.]);
        assert_eq!((scale_len(22., 15., doc_step("large")), scale_len(28., 15., doc_step("xlarge")), scale_len(13., 16., doc_step("small"))), (25., 35., 12.));
        let st = Style::plain(true);
        for key in ["page.font", "title.font", "h1.font", "h6.font", "h9.font"] {
            assert_eq!((pick_font(Some("Georgia"), &st, key), pick_font(None, &st, key)), ("Georgia", st.font(key)));
        }
        assert_eq!(pick_font(Some("Georgia"), &st, "pre.font"), st.font("pre.font"));
        assert_ne!(st.font("pre.font"), "Georgia");
    }

    #[test]
    fn bundled_themes_complete_and_match_generated_base_css() {
        for (id, css) in BUNDLED {
            let (_, m, warn) = parse(css, &[]).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(m.name.is_some() && warn.is_empty(), "{id}: {warn:?}");
            let feishu = id == "feishu";
            let rules = rules(css);
            for p in PROPS.iter().filter(|p| !matches!(if feishu { p.feishu } else { p.craft }, Def::Unused)) {
                assert!(rules.iter().any(|r| r.sels.iter().any(|s| s == p.sel) && r.decls.iter().any(|(n, _)| n == p.prop)), "{id} lacks {} {{ {} }}", p.sel, p.prop);
            }
        }
        for (i, feishu, name, name_en, description) in [(0, false, "Craft", "Craft", CRAFT_DESCRIPTION), (1, true, "飞书", "Feishu", FEISHU_DESCRIPTION)] {
            let expected = base_css(feishu, name, name_en, description);
            let actual: Vec<_> = BUNDLED[i].1.lines().collect();
            let generated: Vec<_> = expected.lines().collect();
            for line in 0..actual.len().max(generated.len()) {
                assert_eq!(actual.get(line), generated.get(line), "{} line {}", BUNDLED[i].0, line + 1);
            }
        }
        let (a, ..) = parse(BUNDLED[2].1, &[]).unwrap();
        let (b, m, _) = parse(&BUNDLED[2].1.replacen("--theme-name: \"Notion\"", "--theme-name: \"X\"", 1), &[]).unwrap();
        assert_eq!((m.name.as_deref(), a.num("h1.size")), (Some("X"), b.num("h1.size")));
    }

    #[test]
    #[ignore]
    fn write_base_css() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/themes");
        fdl_core::vfs::write(format!("{dir}/craft.css"), base_css(false, "Craft", "Craft", CRAFT_DESCRIPTION)).unwrap();
        fdl_core::vfs::write(format!("{dir}/feishu.css"), base_css(true, "飞书", "Feishu", FEISHU_DESCRIPTION)).unwrap();
    }

    #[test]
    fn theme_css_parsing_bases_compat_and_warnings() {
        for base in ["craft", "feishu"] {
            let plain = parse(&format!(":root {{ --theme-base: {base}; }}"), &[]).unwrap().0;
            assert!(["h1.color", "h6.color", "strong.color", "em.color", "code.color"].iter().all(|k| plain.color(k).is_none()), "{base}");
            let css = format!(":root {{ --theme-base: {base}; }} h1 {{ color: #c00; }} h3 {{ color: #0c0; }} b {{ color: #00c; }} i {{ color: #c0c; }} code {{ color: #cc0; padding-left: 6px; border-radius: 2px; }}");
            let (st, _, warn) = parse(&css, &[]).unwrap();
            assert!(warn.is_empty(), "{base}: {warn:?}");
            for (k, v) in [("h1.color", 0xcc0000), ("h3.color", 0x00cc00), ("strong.color", 0x0000cc), ("em.color", 0xcc00cc), ("code.color", 0xcccc00)] {
                assert_eq!(st.color(k), Some(crate::theme::adapt(crate::theme::c(v))), "{base} {k}");
            }
            assert!(st.color("h2.color").is_none() && (st.num("code.pad"), st.num("code.radius")) == (6., 2.));
        }
        assert_eq!((Style::plain(true).num("code.pad"), Style::plain(true).num("code.radius")), (2., 4.));

        let fcss = r#":root { --theme-base: feishu; --callout-light-green: #eef6f8; --callout-light-blue: #f1f3f9; --border-green: #7fa7b5; --border-blue: #8a96c4; --token-primary: #4f6d8a; }
            .callout { border-radius: 3px; border-width: 2px; padding: 10px 12px; }
            li::marker { color: #6b7f99; }
            blockquote { border-left: 3px solid #999; color: #555; font-style: italic; }
            pre { background: #fafafa; border-radius: 4px; font-size: 13px; }
            .line-numbers { display: none; }
            hr { border-top: 2px dashed #aaa; }
            .task { width: 18px; border-radius: 2px; }
            table { border-radius: 6px; }
            strong { font-weight: 600; }"#;
        let (st, _, warn) = parse(fcss, &[]).unwrap();
        assert!(st.feishu && warn.is_empty(), "{warn:?}");
        let c = |v| Some(crate::theme::adapt(crate::theme::c(v)));
        for (kind, name, v) in [("callout", "light-green", 0xeef6f8), ("callout", "light-blue", 0xf1f3f9), ("border", "green", 0x7fa7b5), ("border", "blue", 0x8a96c4)] {
            assert_eq!((st.palette(kind, name), st.named(kind, name)), (c(v), c(v)), "{kind}.{name}");
        }
        assert_eq!((st.color("bullet.color"), st.color("number.color")), (c(0x6b7f99).map(|x| crate::theme::lift(x, 3.)), c(0x6b7f99).map(|x| crate::theme::lift(x, 3.))));
        assert_eq!([st.num("callout.radius"), st.num("callout.border"), st.num("callout.pad-y"), st.num("callout.pad-x")], [3., 2., 10., 12.]);
        assert_eq!((st.num("quote.bar"), st.color("quote.color"), st.flag("quote.italic")), (3., c(0x555555), true));
        assert_eq!((st.color("pre.bg"), st.num("pre.radius"), st.num("pre.size"), st.flag("pre.numbers")), (c(0xfafafa), 4., 13., false));
        assert_eq!((st.line("hr.style"), st.num("hr.width"), st.color("hr.color")), (LineStyle::Dashed, 2., c(0xaaaaaa)));
        assert_eq!((st.num("task.size"), st.num("task.radius"), st.num("table.radius"), st.num("strong.weight"), st.token("primary")), (18., 2., 6., 600., crate::theme::adapt(crate::theme::c(0x4f6d8a))));

        let old = ":root { --theme-base: feishu; }\npre { font-family: Menlo; color: #4c4d50; background-color: #fbfbfb; border-color: #eaebeb; }\n.line-numbers { color: #c2c2c3; background-color: #f8f8f8; }\nblockquote { border-left-color: #bbbfc4; }\n.task { border-color: #00000038; }\nhr { border-top-color: #1f222580; }\n";
        let (st, _, warn) = parse(old, &[]).unwrap();
        assert!(warn.iter().all(|w| !w.contains("pre") && !w.contains("hr") && !w.contains(".task")));
        let plain = Style::plain(true);
        for key in ["pre.color", "pre.bg", "pre.border", "pre.number-color", "task.border", "hr.color", "bullet.color", "quote.color"] {
            assert_eq!(st.color(key), plain.color(key), "{key}");
        }
        assert_eq!(parse(&old.replacen("background-color: #fbfbfb", "background-color: #fdfdfd", 1), &[]).unwrap().0.color("pre.bg"), c(0xfdfdfd));

        let css = r#"/* comment */
            :root { --theme-name: "T"; --accent: hsl(254, 80%, 68%); --color-red: #d44c47; --token-block-hover: rgba(0,0,0,.05); --token-scrollbar-thumb: #00000038; --token-no-such: red; --mine: 1px; }
            .page, body { font-size: 16px; line-height: 1.5; font-family: "No Such", -apple-system, sans-serif; }
            h1 { font-size: 1.875em; line-height: 1.3; margin-top: 2em; font-weight: 600; }
            blockquote { border-left: 3px solid var(--accent); }
            a { text-decoration: underline rgba(55, 53, 47, .4); }
            hr { border-top: 1px solid #e0e0e0; }
            .callout { padding: 16px 16px 16px 12px; }
            @media (prefers-color-scheme: dark) { .page { color: white; } }
            .made-up { color: red; }"#;
        let (st, m, warn) = parse(css, &["Inter".into()]).unwrap();
        assert_eq!((m.name.as_deref(), st.num("page.line"), st.font("page.font")), (Some("T"), 24., SYSTEM));
        assert_eq!((st.num("h1.size"), st.num("h1.line"), st.num("h1.mt"), st.num("quote.bar"), st.line("hr.style")), (30., 39., 60., 3., LineStyle::Solid));
        assert!(st.color("quote.bar-color").is_some() && st.flag("a.underline") && st.color("a.underline-color").is_some() && st.palette("color", "red").is_some());
        assert_eq!((st.num("callout.pad-y"), st.num("callout.pad-x"), warn.len()), (16., 12., 3));
        assert!(warn.iter().any(|w| w.starts_with("--token-no-such")) && warn.iter().any(|w| w.starts_with("@media")) && warn.iter().any(|w| w == ".made-up { color }"));
    }

    #[test]
    fn paper_presets_and_space_surface_tokens_light_and_dark() {
        assert_eq!((PaperPreset::ALL.len(), PaperPreset::Default.palette(false), PaperPreset::Default.palette(true)), (5, None, None));
        let st = Style::plain(true);
        let bg_i = TOKENS.iter().position(|t| *t == "bg_body").unwrap();
        let link_i = TOKENS.iter().position(|t| *t == "link").unwrap();
        for preset in [PaperPreset::Warm, PaperPreset::Sepia, PaperPreset::Sage, PaperPreset::Slate] {
            assert!(PaperPreset::parse(preset.id()) == preset && !preset.label(false).is_empty() && !preset.label(true).is_empty());
            for dark in [false, true] {
                let p = preset.palette(dark).unwrap();
                crate::theme::with_dark(dark, || with_paper_preset(preset, || {
                    assert_eq!((st.color("page.bg"), st.color("page.color"), st.color("pre.bg"), st.color("pre.gutter"), st.color("quote.bar-color"), color(bg_i)),
                        (Some(paper_rgb(p.paper)), Some(paper_rgb(p.text)), Some(paper_rgb(p.code_fill)), Some(paper_rgb(p.table_header)), Some(paper_rgb(p.quote_bar)), Some(paper_rgb(p.paper))));
                    let (paper_l, text_l) = (space_theme::luminance(p.paper), space_theme::luminance(p.text));
                    if dark { assert!(paper_l < 0.2 && text_l > 0.75); } else { assert!(paper_l > 0.85 && text_l < 0.25); }
                }));
            }
        }
        let (prev_dark, prev_tint, prev_int) = (crate::theme::space_dark_override(), crate::theme::active_space_tint(), crate::theme::active_space_intensity());
        let (craft, _, _) = parse(BUNDLED[0].1, &[]).unwrap();
        with_paper_preset(PaperPreset::Default, || {
            for dark in [false, true] {
                crate::theme::set_space_dark_override(Some(dark));
                crate::theme::set_active_space_theme(Some((0xF29BBB, 0.75)));
                let expected = space_theme::space_surface(0xF29BBB, 0.75, dark);
                assert_eq!((craft.color("page.bg"), color(bg_i), color(link_i)), (Some(paper_rgb(expected.paper)), Some(paper_rgb(expected.paper)), Some(paper_rgb(expected.accent))));
            }
        });
        with_paper_preset(PaperPreset::Sepia, || {
            crate::theme::set_space_dark_override(Some(false));
            crate::theme::set_active_space_theme(Some((0xF29BBB, 0.75)));
            let sepia = PaperPreset::Sepia.palette(false).unwrap();
            assert_eq!((craft.color("page.bg"), color(bg_i)), (Some(paper_rgb(sepia.paper)), Some(paper_rgb(sepia.paper))));
        });
        crate::theme::set_space_dark_override(prev_dark);
        crate::theme::set_active_space_theme(prev_tint.map(|c| (c, prev_int)));
    }

    #[test]
    fn workbench_atmosphere_assets_and_surfaces() {
        assert_eq!(WorkbenchAtmosphere::ALL.len(), 7);
        assert!(!WorkbenchAtmosphere::Default.is_active());
        assert_eq!(WorkbenchAtmosphere::parse("obsidian-dark"), WorkbenchAtmosphere::Obsidian);
        assert_eq!(WorkbenchAtmosphere::parse("midnight"), WorkbenchAtmosphere::Nocturne);
        for atmo in WorkbenchAtmosphere::ALL {
            assert_eq!(WorkbenchAtmosphere::parse(atmo.id()), atmo);
            assert!(!atmo.label(false).is_empty() && !atmo.label(true).is_empty());
            if let Some(path) = atmo.image_path() {
                assert!(crate::assets::get(path).is_some(), "missing embedded atmosphere asset {path}");
                assert!(atmo.scrim_color(false).is_some() && atmo.scrim_color(true).is_some());
                let gallery = atmo.page_surface(paper_rgb(0xFFFFFF), false, true, false, 0.25, false);
                let doc = atmo.page_surface(paper_rgb(0xFFFFFF), false, false, false, 0.25, false);
                let doc_whole = atmo.page_surface(paper_rgb(0xFFFFFF), false, false, false, 0.25, true);
                let doc_solid = atmo.page_surface(paper_rgb(0xFFFFFF), false, false, false, 1.0, true);
                let sb_clear = atmo.sidebar_surface(false, 0.0);
                let sb_mid = atmo.sidebar_surface(false, 0.25);
                let sb_solid = atmo.sidebar_surface(false, 1.0);
                assert!(gallery.a < doc.a && doc_whole.a < doc.a && (doc_solid.a - 1.0).abs() < 1e-4);
                assert!(sb_clear.a < sb_mid.a && sb_mid.a < sb_solid.a && (sb_solid.a - 1.0).abs() < 1e-4);
            }
        }
        with_workbench_atmosphere(WorkbenchAtmosphere::Meadow, || {
            assert_eq!(workbench_atmosphere(), WorkbenchAtmosphere::Meadow);
        });
    }
}
