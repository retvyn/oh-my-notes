use serde::{Deserialize, Serialize};

pub const FONT_SIZE: f64 = 14.;
pub const TEXT_BUDGET: usize = 1 << 20;
pub const PIXELS: f64 = 4096. * 4096.;

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Palette {
    pub bg: String,
    pub fg: String,
    pub muted: String,
    pub line: String,
    pub surface: String,
    pub surface_alt: String,
    pub border: String,
    pub accent: String,
    pub critical: String,
    pub series: [String; 8],
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Style {
    pub palette: Palette,
    pub fills: [String; 8],
    pub font: String,
    pub mono: String,
}

impl Style {
    pub fn config(&self) -> String {
        let p = &self.palette;
        let mut s = format!("{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}", p.bg, p.fg, p.muted, p.line, p.surface, p.surface_alt, p.border, p.accent, p.critical, self.font, self.mono, FONT_SIZE);
        for c in p.series.iter().chain(&self.fills) { s.push('|'); s.push_str(c); }
        s
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Frame {
    pub width: f32,
    pub today: f64,
    pub split_emoji: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Drawn {
    pub svg: String,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Failure {
    Empty,
    TooMuchText,
    NoSize,
    Unsupported,
    NotMermaid,
    Error { syntax: bool, line: u32, column: u32, message: String, snippet: String },
}

pub struct TextFont<'a> {
    pub family: &'a str,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
}

pub type Measure = std::rc::Rc<dyn Fn(&str, &TextFont) -> f64>;

#[cfg(feature = "mermaid")]
pub fn draw(source: &str, style: &Style, frame: Frame, measure: Measure) -> Result<Drawn, Failure> {
    use std::cell::Cell;
    use std::rc::Rc;
    struct Measurer { measure: Measure, font: String, mono: String, spent: Rc<Cell<usize>> }
    impl pele_rs::TextMeasurer for Measurer {
        fn width(&self, text: &str, size: f64, style: pele_rs::Style) -> f64 {
            use pele_rs::Style as S;
            let spent = self.spent.get() + 64 + text.len();
            self.spent.set(spent);
            if spent > TEXT_BUDGET || text.is_empty() { return 0.; }
            (self.measure)(text, &TextFont { family: if style.has(S::MONO) { &self.mono } else { &self.font }, size, bold: style.has(S::BOLD), italic: style.has(S::ITALIC) })
        }
    }
    let spent = Rc::new(Cell::new(0));
    let measurer: Box<dyn pele_rs::TextMeasurer> = Box::new(pele_rs::CachingMeasurer::new(Measurer { measure, font: style.font.clone(), mono: style.mono.clone(), spent: spent.clone() }, 4096));
    let p = &style.palette;
    let mut options = pele_rs::RenderOptions {
        font_family: Some(style.font.clone()),
        font_family_mono: Some(style.mono.clone()),
        font_size: Some(FONT_SIZE),
        max_width: Some(frame.width as f64),
        links: false,
        images: false,
        now: Some(frame.today),
        palette: Some(pele_rs::Palette { bg: p.bg.clone(), fg: p.fg.clone(), muted: p.muted.clone(), line: p.line.clone(), surface: p.surface.clone(), surface_alt: p.surface_alt.clone(), border: p.border.clone(), accent: p.accent.clone(), critical: p.critical.clone(), series: p.series.clone() }),
        config: Some(series_config(&style.fills, &p.series)),
        measurer: Some(measurer),
        ..Default::default()
    };
    let source = if frame.split_emoji { one_glyph_emoji(source) } else { source.into() };
    let parsed = pele_rs::parse(&source, &pele_rs::ParseOptions { limits: options.limits, config: options.config.clone() });
    if !matches!(&parsed, Err(e) if e.code == pele_rs::ErrorCode::Unsupported) && only_header(&source) { return Err(Failure::Empty); }
    let parsed = parsed.map_err(failure)?;
    let mut r = parsed.render(&options).map_err(failure)?;
    if r.width > 1.25 * frame.width as f64 && matches!(parsed.kind(), pele_rs::DiagramKind::Flowchart | pele_rs::DiagramKind::Class | pele_rs::DiagramKind::GitGraph) {
        options.direction_breakpoint = Some(f64::MAX);
        if let Ok(down) = parsed.render(&options) && down.width < r.width { r = down; }
    }
    if spent.get() > TEXT_BUDGET { return Err(Failure::TooMuchText); }
    if !(r.width.is_finite() && r.height.is_finite() && r.width > 0. && r.height > 0.) { return Err(Failure::NoSize); }
    let svg = sized(&r.svg, (r.width, r.height), pixel_scale((r.width, r.height), frame.width as f64), &style.font).ok_or(Failure::NoSize)?;
    Ok(Drawn { svg, width: r.width, height: r.height })
}

#[cfg(feature = "mermaid")]
fn failure(e: pele_rs::Error) -> Failure {
    match e.code {
        pele_rs::ErrorCode::Unsupported if e.kind.is_some() => Failure::Unsupported,
        pele_rs::ErrorCode::Unsupported => Failure::NotMermaid,
        code => Failure::Error { syntax: code == pele_rs::ErrorCode::Syntax, line: e.line, column: e.column, message: e.message, snippet: e.snippet },
    }
}

pub fn pixel_scale((w, h): (f64, f64), width: f64) -> f64 {
    (2. * (width / w).min(1.)).min((PIXELS / (w * h)).sqrt())
}

pub fn sized(svg: &str, (w, h): (f64, f64), scale: f64, font: &str) -> Option<String> {
    let start = svg.find("<svg")?;
    let end = start + svg[start..].find('>')?;
    let root = &svg[start..end];
    let attr = |name: &str| -> Option<(usize, usize)> {
        let i = root.find(&format!(" {name}=\""))?;
        let close = i + name.len() + 3 + root[i + name.len() + 3..].find('"')?;
        Some((i, close + 1))
    };
    let mut cut: Vec<(usize, usize)> = ["width", "height", "font-family"].iter().filter_map(|n| attr(n)).collect();
    cut.sort();
    let mut out = String::with_capacity(svg.len() + 80);
    out.push_str(&svg[..start]);
    let mut at = 0;
    for (a, b) in cut {
        out.push_str(&root[at..a]);
        at = b;
    }
    let root = &root[at..];
    out.push_str(root.strip_suffix('/').unwrap_or(root));
    out.push_str(&format!(" width=\"{}\" height=\"{}\" font-family=\"{}\"", scale * w, scale * h, font.replace('&', "&amp;").replace('"', "&quot;")));
    if root.ends_with('/') { out.push('/'); }
    out.push_str(&svg[end..]);
    Some(out)
}

pub fn only_header(source: &str) -> bool {
    let mut lines = source.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("%%")).peekable();
    if lines.peek() == Some(&"---") {
        lines.next();
        for l in lines.by_ref() { if l == "---" { break; } }
    }
    let rest: Vec<&str> = lines.collect();
    rest.len() <= 1 && rest.first().is_none_or(|l| !l.contains(';') && l.split_whitespace().count() <= 2)
}

pub fn one_glyph_emoji(source: &str) -> std::borrow::Cow<'_, str> {
    let joined = |c: char| matches!(c, '\u{FE0E}' | '\u{FE0F}' | '\u{200D}' | '\u{20E3}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}' | '\u{1F1E6}'..='\u{1F1FF}');
    if !source.chars().any(joined) { return source.into(); }
    let mut out = String::with_capacity(source.len());
    let mut prev = ' ';
    for c in source.chars() {
        match c {
            '\u{1F1E6}'..='\u{1F1FF}' => out.push((b'A' + (c as u32 - 0x1F1E6) as u8) as char),
            '\u{200D}' if !pictograph(prev) => out.push(c),
            '\u{20E3}' if !matches!(prev, '0'..='9' | '#' | '*') => out.push(c),
            c if joined(c) => {}
            c => out.push(c),
        }
        if !matches!(c, '\u{FE0E}' | '\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}') { prev = c; }
    }
    out.into()
}

fn pictograph(c: char) -> bool { matches!(c, '\u{2190}'..='\u{2BFF}' | '\u{1F000}'..='\u{1FAFF}' | '\u{00A9}' | '\u{00AE}' | '\u{203C}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}') }

pub fn series_config(series: &[String; 8], lines: &[String; 8]) -> String {
    let mut vars = serde_json::Map::new();
    for (i, (c, l)) in series.iter().zip(lines).enumerate() {
        vars.insert(format!("pie{}", i + 1), c.as_str().into());
        vars.insert(format!("git{i}"), l.as_str().into());
        vars.insert(format!("cScale{i}"), c.as_str().into());
    }
    vars.insert("xyChart".into(), serde_json::json!({ "plotColorPalette": lines.join(",") }));
    serde_json::json!({ "themeVariables": vars }).to_string()
}
