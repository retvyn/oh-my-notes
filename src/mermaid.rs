use gpui::*;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
pub use fdl_core::diagram::Style;
use fdl_core::diagram::{Failure, Palette};
#[cfg(test)]
use fdl_core::diagram::{PIXELS, one_glyph_emoji, pixel_scale, sized};

pub const LANG: &str = "Mermaid";
const VERSION: &str = "pele-rs 0.6.0 06674734";
const MEMORY: usize = 256;
const UNSEEN_MS: u64 = 30_000;
const SWEEP: std::time::Duration = std::time::Duration::from_secs(10);
const WIDTH_STEP: f32 = 40.;

static START: std::sync::LazyLock<web_time::Instant> = std::sync::LazyLock::new(web_time::Instant::now);
fn ms() -> u64 { START.elapsed().as_millis() as u64 }

#[derive(Clone)]
pub struct Diagram {
    pub image: Arc<Image>,
    pub size: (f32, f32),
}

impl Diagram {
    #[allow(dead_code)]
    pub fn viewer(&self, window: &mut Window, cx: &mut App) -> Option<Task<Option<Arc<RenderImage>>>> {
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let scale = fdl_core::diagram::pixel_scale((w, h), w).min(8192. / w.max(h));
        let target = size(DevicePixels((w * scale) as i32), DevicePixels((h * scale) as i32));
        if target.width.0 < 1 || target.height.0 < 1 { return None; }
        let preview = self.image.clone().get_render_image(window, cx)?;
        let actual = preview.size(0);
        if actual.width >= target.width || actual.height >= target.height { return None; }
        let image = self.image.clone();
        let renderer = cx.svg_renderer();
        Some(cx.background_executor().spawn(async move {
            let tree = renderer.parse_svg(image.bytes()).ok()?;
            renderer.render_parsed(&tree, SvgSize::ExactSize(target)).ok()
        }))
    }

    pub fn png(&self, renderer: SvgRenderer) -> Option<Image> {
        let data = renderer.render_single_frame(self.image.bytes(), 1. / SMOOTH_SVG_SCALE_FACTOR).ok()?;
        let size = data.size(0);
        let mut pixels = data.as_bytes(0)?.to_vec();
        for p in pixels.as_chunks_mut::<4>().0 { p.swap(0, 2); }
        let img = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)?;
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(Image::from_bytes(ImageFormat::Png, png.into_inner()))
    }

    pub fn source(&self) -> ImageSource {
        ImageSource::Image(self.image.clone())
    }
}

#[derive(Clone)]
pub enum Look {
    Ready(Diagram),
    Pending(Option<Diagram>),
    Failed(String, Option<Diagram>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Frame {
    pub width: f32,
    pub today: f64,
}

impl Frame {
    pub fn new(width: f32) -> Frame {
        let ms = fdl_core::time::now_ms() as f64;
        Frame { width: (width / WIDTH_STEP).floor().max(1.) * WIDTH_STEP, today: (ms / 86_400_000.).floor() * 86_400_000. }
    }

    fn core(self, split_emoji: bool) -> fdl_core::diagram::Frame { fdl_core::diagram::Frame { width: self.width, today: self.today, split_emoji } }
}

pub fn key(source: &str, style: &Style, frame: Frame) -> u64 {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for part in [VERSION.as_bytes(), style.config().as_bytes(), &frame.width.to_bits().to_le_bytes(), &frame.today.to_bits().to_le_bytes(), source.as_bytes()] {
        h.update(part);
        h.update([0]);
    }
    u64::from_le_bytes(h.finalize()[..8].try_into().unwrap())
}

fn hex(c: Hsla, under: Hsla) -> String {
    let (c, u) = (Rgba::from(c), Rgba::from(under));
    let ch = |x: f32, y: f32| ((x * c.a + y * (1. - c.a)).clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", ch(c.r, u.r), ch(c.g, u.g), ch(c.b, u.b))
}

fn font_stack(candidates: &[&str], own: &str, generic: &str) -> String {
    let mut families = Vec::new();
    for &f in candidates {
        let f = f.trim();
        if f.is_empty() || f == crate::theme::SYSTEM_FONT || f.starts_with('.') { continue }
        let family = format!("\"{}\"", f.replace('"', ""));
        if !families.contains(&family) { families.push(family); }
    }
    families.push(format!("{own}, {generic}"));
    families.join(", ")
}

fn font() -> String {
    let custom = fdl_core::app_dirs::env_var("OH_MY_NOTES_MERMAID_FONT", "OH_MY_NOTE_MERMAID_FONT");
    let body = crate::editor_theme::body_font();
    let ui = crate::theme::ui_family();
    let own = if cfg!(target_os = "macos") {
        "\"Helvetica Neue\", \"PingFang SC\""
    } else if cfg!(target_os = "windows") {
        "\"Segoe UI\", \"Microsoft YaHei\""
    } else {
        "\"Noto Sans\", \"Noto Sans CJK SC\""
    };
    font_stack(&[custom.as_deref().unwrap_or(""), body, ui], own, "sans-serif")
}

fn mono() -> String {
    let body_mono = crate::editor_theme::mono_font();
    let own = if cfg!(target_os = "macos") {
        "Menlo, \"PingFang SC\""
    } else if cfg!(target_os = "windows") {
        "Consolas, \"Microsoft YaHei\""
    } else {
        "\"Noto Sans Mono\", \"Noto Sans CJK SC\""
    };
    font_stack(&[body_mono], own, "monospace")
}

pub fn style() -> Style {
    use crate::theme::Theme;
    let page = Theme::code_bg();
    let x = |c: Hsla| hex(c, page);
    let accent = Theme::primary();
    let caption = x(Theme::text_caption());
    let hue = |h: &str| crate::theme::callout_border(h).unwrap_or(accent);
    let mix = |a: Hsla, b: Hsla| { let (a, b) = (Rgba::from(a), Rgba::from(b)); Hsla::from(Rgba { r: (a.r + b.r) / 2., g: (a.g + b.g) / 2., b: (a.b + b.b) / 2., a: 1. }) };
    let series = [hue("blue"), hue("green"), hue("orange"), hue("purple"), hue("red"), hue("yellow"), Theme::text_caption().opacity(0.5), mix(hue("blue"), hue("green"))];
    let swatch = |h: &str| crate::theme::callout_border_swatch(h).unwrap_or(accent);
    let strong = |h: &str| mix(hue(h), swatch(h));
    let lines = [strong("blue"), strong("green"), strong("orange"), strong("purple"), strong("red"), strong("yellow"), Theme::text_caption(), mix(strong("blue"), strong("green"))].map(x);
    let fills = series.map(x);
    Style {
        palette: Palette {
            bg: x(page),
            fg: x(Theme::text()),
            muted: caption.clone(),
            line: caption,
            surface: x(accent.opacity(0.08)),
            surface_alt: x(Theme::bg_overlay()),
            border: x(accent.opacity(0.5)),
            accent: x(accent),
            critical: x(Theme::danger()),
            series: lines,
        },
        fills,
        font: font(),
        mono: mono(),
    }
}

enum Done {
    Ready(Diagram),
    Failed(String),
}

#[derive(Default)]
struct State {
    done: FxHashMap<u64, Done>,
    order: VecDeque<u64>,
    last: FxHashMap<u64, Diagram>,
    drawing: FxHashMap<u64, u64>,
    shown: FxHashMap<u64, (Diagram, u64, gpui::WindowId)>,
    sweeping: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn generation() -> u64 { GENERATION.load(std::sync::atomic::Ordering::Relaxed) }

impl State {
    fn remember(&mut self, block: u64, diagram: &Diagram, cx: &mut App) {
        if self.last.get(&block).is_some_and(|old| Arc::ptr_eq(&old.image, &diagram.image)) { return; }
        let Some(old) = self.last.insert(block, diagram.clone()) else { return };
        cx.defer(move |cx| {
            let shared = STATE.with_borrow_mut(|s| {
                if s.last.values().any(|d| d.image.id() == old.image.id()) { return true; }
                s.shown.remove(&old.image.id());
                false
            });
            if !shared { release(old, cx); }
        });
    }

    fn showing(&mut self, d: &Diagram, win: gpui::WindowId, cx: &mut App) {
        self.shown.insert(d.image.id(), (d.clone(), ms(), win));
        if std::mem::replace(&mut self.sweeping, true) { return; }
        cx.spawn(async move |cx| loop {
            cx.background_executor().timer(SWEEP).await;
            if !cx.update(sweep) { break }
        })
        .detach();
    }

    fn insert(&mut self, key: u64, d: Done) {
        if self.done.insert(key, d).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > MEMORY {
            for k in self.order.drain(..MEMORY / 2) {
                self.done.remove(&k);
            }
        }
    }
}

fn sweep(cx: &mut App) -> bool {
    let now = ms();
    let frames: FxHashMap<gpui::WindowId, u64> = cx
        .windows()
        .into_iter()
        .filter_map(|w| {
            let id = w.window_id();
            let elapsed = w.update(cx, |_, window, _| window.last_frame_elapsed()).ok().flatten()?;
            Some((id, now.saturating_sub(elapsed.as_millis() as u64)))
        })
        .collect();
    let gone: Vec<Diagram> = STATE.with_borrow_mut(|s| {
        let cold_ids: Vec<u64> = s
            .shown
            .iter()
            .filter(|(_, (_, seen, win))| cold_for_window(*seen, *win, &frames, now))
            .map(|(id, _)| *id)
            .collect();
        let gone = cold_ids.iter().filter_map(|id| s.shown.remove(id)).map(|(d, ..)| d).collect();
        s.sweeping = !s.shown.is_empty();
        gone
    });
    for d in gone { release(d, cx); }
    STATE.with_borrow(|s| s.sweeping)
}

fn cold(seen: u64, frames: &[u64], now: u64) -> bool {
    !frames.iter().any(|f| seen >= *f) && now.saturating_sub(seen) >= UNSEEN_MS
}

fn cold_for_window(seen: u64, win: gpui::WindowId, frames: &FxHashMap<gpui::WindowId, u64>, now: u64) -> bool {
    match frames.get(&win) {
        Some(&f) => cold(seen, &[f], now),
        None => cold(seen, &[], now),
    }
}

fn release(d: Diagram, cx: &mut App) {
    if let Some(w) = cx.windows().first()
        && let Ok(Some(im)) = w.update(cx, |_, window, cx| d.image.clone().get_render_image(window, cx))
    {
        cx.drop_image(im, None);
    }
    d.image.remove_asset(cx);
}

pub fn look(block: u64, source: &str, width: f32, win: gpui::WindowId, cx: &mut App) -> Look {
    let style = style();
    let frame = Frame::new(width);
    let key = key(source, &style, frame);
    let start = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let last = s.last.get(&block).cloned();
        if let Some(d) = &last { s.showing(d, win, cx); }
        match s.done.get(&key) {
            Some(Done::Ready(d)) => {
                let d = d.clone();
                s.remember(block, &d, cx);
                s.showing(&d, win, cx);
                return Err(Look::Ready(d));
            }
            Some(Done::Failed(m)) => return Err(Look::Failed(m.clone(), last)),
            None => {}
        }
        if s.drawing.contains_key(&block) {
            return Err(Look::Pending(last));
        }
        s.drawing.insert(block, key);
        Ok(last)
    });
    match start {
        Err(look) => look,
        Ok(last) => {
            let (source, renderer) = (source.to_string(), cx.svg_renderer());
            let task = cx.background_executor().spawn(async move { draw(&source, &style, frame, &renderer) });
            cx.spawn(async move |cx| {
                let done = match task.await {
                    Ok(d) => Done::Ready(d),
                    Err(m) => Done::Failed(m),
                };
                cx.update(|cx| {
                    STATE.with_borrow_mut(|s| {
                        s.drawing.remove(&block);
                        if let Done::Ready(d) = &done {
                            s.remember(block, d, cx);
                        }
                        s.insert(key, done);
                    });
                    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    cx.refresh_windows();
                });
            })
            .detach();
            Look::Pending(last)
        }
    }
}

pub fn draw(source: &str, style: &Style, frame: Frame, renderer: &SvgRenderer) -> Result<Diagram, String> {
    let renderer = renderer.clone();
    let measure: fdl_core::diagram::Measure = std::rc::Rc::new(move |text: &str, f: &fdl_core::diagram::TextFont| {
        let font = SvgTextFont { family: f.family, size: f.size as f32, weight: if f.bold { "bold" } else { "normal" }, style: if f.italic { "italic" } else { "normal" } };
        renderer.measure_text_width(text, &font).map(f64::from).unwrap_or(0.)
    });
    fdl_core::diagram::draw(source, style, frame.core(true), measure).map(drawn).map_err(message)
}

fn drawn(d: fdl_core::diagram::Drawn) -> Diagram {
    Diagram {
        image: Arc::new(Image::from_bytes(ImageFormat::Svg, d.svg.into_bytes())),
        size: (d.width as f32, d.height as f32),
    }
}

fn message(f: Failure) -> String {
    use crate::settings::tr;
    let (syntax, line, column, raw, snippet) = match f {
        Failure::Empty => return tr("图表还是空的", "The diagram is empty").into(),
        Failure::TooMuchText => return tr("图表文字太多", "The diagram has too much text").into(),
        Failure::NoSize => return tr("图表没有尺寸", "The diagram has no size").into(),
        Failure::Unsupported => return tr("暂不支持这种图表", "This kind of diagram isn't supported yet").into(),
        Failure::NotMermaid => return tr("不是 Mermaid 图表", "Not a Mermaid diagram").into(),
        Failure::Error { syntax, line, column, message, snippet } => (syntax, line, column, message, snippet),
    };
    let what = if syntax { plain_syntax(&raw, &snippet, column) } else { raw };
    let mut m = if line > 0 { format!("{line}:{column}: {what}") } else { what };
    if !snippet.is_empty() {
        m.push('\n');
        m.push_str(&snippet);
    }
    m
}

fn plain_syntax(m: &str, snippet: &str, column: u32) -> String {
    let (wanted, got) = if let Some((w, g)) = m.strip_prefix("Expecting ").and_then(|r| r.rsplit_once(", got ")) {
        (w, g.trim_matches('\''))
    } else if let Some((w, g)) = m.strip_prefix("Expecting token of type ").and_then(|r| r.split_once(" but found ")) {
        (w, g.trim_matches('`').trim())
    } else if m.contains("Unrecognized text") {
        ("", "")
    } else {
        return m.to_string();
    };
    let at: String = snippet.lines().next().unwrap_or("").chars().skip(column.saturating_sub(1) as usize).skip_while(|c| c.is_whitespace()).enumerate().take_while(|&(i, c)| !c.is_whitespace() && (i == 0 || !matches!(c, ',' | ';' | ':' | '[' | ']' | '(' | ')' | '{' | '}' | '"'))).map(|(_, c)| c).take(16).collect();
    let ended = matches!(got, "EOF" | "$end" | "EOF_IN_STRUCT" | "NEWLINE" | "NL" | "SPACELINE") || (got.is_empty() && !wanted.is_empty()) || at.is_empty();
    use crate::settings::tr;
    if ended && wanted.contains("'STRUCT_STOP'") { tr("缺少 }", "Missing }").into() }
    else if ended && wanted.contains("'end'") { tr("缺少 end", "Missing end").into() }
    else if ended { tr("这一行没写完", "This line is unfinished").into() }
    else { crate::localized_format!("看不懂「{}」", "Unexpected “{}”", at) }
}

#[cfg(test)]
mod tests {
    use super::{Frame, cold, font_stack, key, pixel_scale, sized};

    #[test]
    fn pixels_go_once_no_window_has_drawn_them_for_a_while() {
        assert!(!cold(1_000, &[900, 50_000], 200_000));
        assert!(!cold(1_000, &[1_000], 200_000), "drawn in the frame that began the same millisecond");
        assert!(!cold(1_000, &[5_000], 30_999));
        assert!(cold(1_000, &[5_000], 31_000));
        assert!(cold(1_000, &[], 31_000));
    }

    #[test]
    fn png_export_and_cjk_font_fallback() {
        let stack = font_stack(&["", ".SystemUIFont", "LXGW WenKai", "LXGW WenKai"], "\"Helvetica Neue\", \"PingFang SC\"", "sans-serif");
        assert_eq!(stack, "\"LXGW WenKai\", \"Helvetica Neue\", \"PingFang SC\", sans-serif");
        let r = renderer();
        let style = crate::theme::with_dark(false, super::style);
        let d = super::draw("flowchart LR\n  A[开始] --> B[结束]", &style, frame(), &r).unwrap();
        let png = d.png(r).expect("diagram renders to PNG");
        assert_eq!(png.format, gpui::ImageFormat::Png);
        assert!(png.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = image::load_from_memory(&png.bytes).unwrap();
        assert!(decoded.width() > 20 && decoded.height() > 20);
    }

    fn renderer() -> gpui::SvgRenderer { gpui::SvgRenderer::new(std::sync::Arc::new(crate::assets::Assets)) }
    fn frame() -> Frame { Frame { width: 680., today: 1_780_000_000_000. } }

    #[test]
    fn keys_sizing_emoji_and_theme_styles() {
        use super::one_glyph_emoji as o;
        let (light, dark) = (crate::theme::with_dark(false, super::style), crate::theme::with_dark(true, super::style));
        let src = "flowchart LR\n  A --> B";
        let f = frame();
        assert_eq!(key(src, &light, f), key(src, &light, f));
        assert_ne!(key(src, &light, f), key(src, &dark, f));
        assert_ne!(key(src, &light, f), key("flowchart LR\n  A --> C", &light, f));
        assert_ne!(key(src, &light, f), key(src, &light, Frame { width: 400., ..f }));
        assert_ne!(key(src, &light, f), key(src, &light, Frame { today: f.today + 86_400_000., ..f }));
        assert_eq!((Frame::new(681.).width, Frame::new(719.).width, Frame::new(3.).width, Frame::new(500.).today % 86_400_000.), (680., 680., 40., 0.));

        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" class="pele" viewBox="0 0 180.5 87" width="180.5" height="87" style="max-width:100%"><g/></svg>"#;
        assert_eq!(sized(svg, (180.5, 87.), 2., "\"Helvetica Neue\", sans-serif").unwrap(),
            r#"<svg xmlns="http://www.w3.org/2000/svg" class="pele" viewBox="0 0 180.5 87" style="max-width:100%" width="361" height="174" font-family="&quot;Helvetica Neue&quot;, sans-serif"><g/></svg>"#);
        assert_eq!((sized("not svg", (1., 1.), 2., "x"), pixel_scale((400., 300.), 680.), pixel_scale((1360., 300.), 680.)), (None, 2., 1.));
        let s = pixel_scale((568., 43924.), 680.);
        assert!(s < 1. && (568. * s) * (43924. * s) <= super::PIXELS + 1., "{s}");

        assert!(matches!(o("flowchart LR\n  A[服务器] --> B"), std::borrow::Cow::Borrowed(_)));
        assert_eq!(o("🖥️ 服务器 ❤️"), "🖥 服务器 ❤");
        assert_eq!(o("👨‍👩‍👧 家庭 👍🏽 1️⃣ #️⃣"), "👨👩👧 家庭 👍 1 #");
        assert_eq!(o("🇨🇳 中国 🏴󠁧󠁢󠁳󠁣󠁴󠁿"), "CN 中国 🏴");
        assert_eq!(o("क्‍ष a⃣"), "क्‍ष a⃣");

        let r = renderer();
        let (a, b) = (super::draw(SAMPLES[0].1, &light, f, &r).unwrap(), super::draw(SAMPLES[0].1, &dark, f, &r).unwrap());
        assert!(light != dark && light.palette.bg != dark.palette.bg && a.image.bytes != b.image.bytes);
        assert!(std::str::from_utf8(&b.image.bytes).unwrap().contains(&dark.palette.fg));
    }

    #[test]
    fn all_diagram_types_narrow_wrap_and_syntax_errors() {
        let r = renderer();
        for (name, src) in SAMPLES {
            for dark in [false, true] {
                let style = crate::theme::with_dark(dark, super::style);
                let d = super::draw(src, &style, frame(), &r).unwrap_or_else(|e| panic!("{name}: {e}"));
                let svg = std::str::from_utf8(&d.image.bytes).unwrap();
                assert!(!svg.contains("var(") && !svg.contains("<foreignObject") && d.size.0 > 20. && d.size.1 > 20., "{name}");
                assert!(svg.contains(&style.palette.fg) || svg.contains(&style.palette.line), "{name}");
                r.parse_svg(svg.as_bytes()).unwrap_or_else(|e| panic!("{name}: {e}"));
            }
        }
        let style = super::style();
        let src = "flowchart LR\n  A[One step] --> B[Another step] --> C[A third step] --> D[And the last step]";
        let wide = super::draw(src, &style, Frame { width: 1200., ..frame() }, &r).unwrap();
        let mid = super::draw(src, &style, Frame { width: 680., ..frame() }, &r).unwrap();
        let narrow = super::draw(src, &style, Frame { width: 320., ..frame() }, &r).unwrap();
        let long = super::draw("flowchart LR\n  a[rect] --> b(round) --> c([stadium]) --> d[[subroutine]] --> e[(database)] --> f((circle)) --> g>asymmetric] --> h{rhombus} --> i{{hexagon}} --> j[/parallelogram/]", &style, Frame { width: 680., ..frame() }, &r).unwrap();
        assert!(wide.size.0 > wide.size.1 && mid.size.0 > mid.size.1 && narrow.size.1 > narrow.size.0 && long.size.1 > long.size.0);

        let e = super::draw("flowchart TD\n  A --> B[[[ oops\n", &style, frame(), &r).err().unwrap();
        assert!(e.starts_with("2:") && e.contains('^'), "{e}");
        assert_eq!(super::draw("hello there", &style, frame(), &r).err().unwrap(), "Not a Mermaid diagram");
        assert_eq!(super::draw("sankey-beta\n  A,B,10", &style, frame(), &r).err().unwrap(), "This kind of diagram isn't supported yet");
        let first = |s: &str| super::draw(s, &style, frame(), &r).err().unwrap().lines().next().unwrap().to_string();
        for (src, want) in [
            ("flowchart TD\n  A --> B[[[ oops\n", "2:12: Unexpected “[”"),
            ("flowchart LR\n  subgraph one\n    A --> B", "3:12: Missing end"),
            ("stateDiagram-v2\n  state A {\n    [*] --> B", "3:14: Missing }"),
            ("sequenceDiagram\n  A->>", "2:7: This line is unfinished"),
            ("pie\n  \"A\" :", "2:8: This line is unfinished"),
            ("flowchart SIDEWAYS\n  A --> B", "1:10: Unexpected “SIDEWAYS”"),
        ] { assert_eq!(first(src), want, "{src}"); }
        assert!(first("gitGraph\n  commit\n  checkout nowhere").contains("not yet created"));
        for s in ["flowchart TD", "classDiagram\n", "%% note\nsequenceDiagram", "---\ntitle: x\n---\nmindmap", "xychart-beta"] {
            assert_eq!(super::draw(s, &style, frame(), &r).err().unwrap(), "The diagram is empty", "{s}");
        }
        assert!(super::draw("graph TD;A-->B", &style, frame(), &r).is_ok() && super::draw("pie title Only a title", &style, frame(), &r).is_ok());
    }

    #[test]
    fn broken_sources_never_panic() {
        let r = renderer();
        let style = super::style();
        let noise = ["-->", "[", "{{", "%%{init: {}}%%", "\u{2028}", ":::", "\"", "((", "|x|", "end"];
        for (_, src) in SAMPLES {
            let lines: Vec<&str> = src.lines().collect();
            let spots = [0, lines.len() / 2, lines.len()];
            for n in spots {
                let _ = super::draw(&lines[..n].join("\n"), &style, frame(), &r);
                let mut skip = lines.clone();
                if n < skip.len() { skip.remove(n); }
                let _ = super::draw(&skip.join("\n"), &style, frame(), &r);
            }
            for z in noise {
                let mut l = lines.clone();
                l.insert(lines.len() / 2, z);
                let _ = super::draw(&l.join("\n"), &style, frame(), &r);
            }
        }
    }

    #[test]
    #[ignore]
    fn dump() {
        let Some(dir) = std::env::var_os("FDL_MERMAID_DUMP") else { return };
        let dir = std::path::PathBuf::from(dir);
        let r = renderer();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mermaid");
        let mut cases: Vec<(String, String)> = SAMPLES.iter().chain([("flow20", FLOW20)].iter()).enumerate().map(|(i, (n, s))| (format!("{i:02}-{n}"), s.to_string())).collect();
        for k in std::fs::read_dir(&fixtures).unwrap().map(|k| k.unwrap().path()).filter(|k| k.is_dir()) {
            for f in std::fs::read_dir(k).unwrap() {
                let p = f.unwrap().path();
                cases.push((format!("{}__{}", p.parent().unwrap().file_name().unwrap().to_string_lossy(), p.file_stem().unwrap().to_string_lossy()), std::fs::read_to_string(&p).unwrap()));
            }
        }
        for dark in [false, true] {
            let style = crate::theme::with_dark(dark, super::style);
            let look = if dark { "dark" } else { "light" };
            for (name, src) in &cases {
                let d = match super::draw(src, &style, frame(), &r) {
                    Ok(d) => d,
                    Err(e) => { std::fs::write(dir.join(format!("{look}-{name}.txt")), e).unwrap(); continue; }
                };
                let (w, h) = ((2. * d.size.0).ceil() as u32, (2. * d.size.1).ceil() as u32);
                let pic = r.render_parsed(&r.parse_svg(&d.image.bytes).unwrap(), gpui::SvgSize::ExactSize(gpui::size(gpui::DevicePixels(w as i32), gpui::DevicePixels(h as i32)))).unwrap();
                let (px, sz) = (pic.as_bytes(0).unwrap(), pic.size(0));
                let (pw, ph) = (sz.width.0 as u32, sz.height.0 as u32);
                let bg = gpui::Rgba::from(crate::theme::with_dark(dark, crate::theme::Theme::code_bg));
                let bg = [bg.r, bg.g, bg.b].map(|c| c * 255.);
                let mut out = image::RgbImage::from_pixel(pw + 48, ph + 48, image::Rgb(bg.map(|c| c as u8)));
                for (i, p) in px.as_chunks::<4>().0.iter().enumerate() {
                    let a = p[3] as f32 / 255.;
                    let mix = |c: u8, b: f32| (c as f32 * a + b * (1. - a)).round().min(255.) as u8;
                    out.put_pixel(24 + i as u32 % pw, 24 + i as u32 / pw, image::Rgb([mix(p[2], bg[0]), mix(p[1], bg[1]), mix(p[0], bg[2])]));
                }
                out.save(dir.join(format!("{look}-{name}.png"))).unwrap();
                std::fs::write(dir.join(format!("{look}-{name}.svg")), &d.image.bytes).unwrap();
            }
        }
    }

    #[test]
    fn fixtures_conform() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mermaid");
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|k| k.unwrap().path()).filter(|k| k.is_dir()).flat_map(|k| std::fs::read_dir(k).unwrap()).map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "mmd")).collect();
        files.sort();
        assert!(files.len() > 13 * 15, "{}", files.len());
        let mut bad = Vec::new();
        let mut rows = String::from("case\tlook\tresult\tms\twidth\theight\tnote\n");
        for dark in [false, true] {
            let style = crate::theme::with_dark(dark, super::style);
            for f in &files {
                let name = format!("{}/{}", f.parent().unwrap().file_name().unwrap().to_string_lossy(), f.file_stem().unwrap().to_string_lossy());
                let src = std::fs::read_to_string(f).unwrap();
                let (r, ms) = draw_guarded(&src, &style, frame());
                let look = if dark { "dark" } else { "light" };
                let (result, note) = match &r {
                    Err(e) if e.starts_with("PANIC") || e.starts_with("TIMEOUT") => (e.split(':').next().unwrap(), e.clone()),
                    Err(e) => ("error", e.lines().next().unwrap_or("").to_string()),
                    Ok(d) => ("ok", check_svg(&d.image.bytes).err().unwrap_or_default()),
                };
                rows.push_str(&format!("{name}\t{look}\t{result}\t{ms}\t{}\t{}\t{}\n", r.as_ref().map_or(0., |d| d.size.0), r.as_ref().map_or(0., |d| d.size.1), note.replace(['\t', '\n'], " ")));
                let (want_error, either) = (name.contains("-error-"), name.ends_with("-empty-body"));
                let fine = match &r {
                    Ok(_) => (either || !want_error) && note.is_empty(),
                    Err(e) => (either || want_error) && !e.starts_with("PANIC") && !e.starts_with("TIMEOUT") && !e.trim().is_empty(),
                };
                if !fine || ms > 5000 { bad.push(format!("{name} ({look}): {result} {ms} ms {note}")); }
            }
        }
        if let Some(p) = std::env::var_os("FDL_MERMAID_REPORT") { std::fs::write(p, rows).unwrap(); }
        assert!(bad.is_empty(), "{} of {} cases:\n{}", bad.len(), files.len() * 2, bad.join("\n"));
    }

    fn draw_guarded(src: &str, style: &super::Style, frame: Frame) -> (Result<super::Diagram, String>, u128) {
        let (src, style, r) = (src.to_string(), style.clone(), renderer());
        let (tx, rx) = std::sync::mpsc::channel();
        let t = web_time::Instant::now();
        std::thread::spawn(move || {
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::draw(&src, &style, frame, &r)));
            let _ = tx.send(out.unwrap_or_else(|p| Err(format!("PANIC: {}", p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()))));
        });
        let r = rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| Err("TIMEOUT: over 20 s".into()));
        (r, t.elapsed().as_millis())
    }

    fn check_svg(svg: &[u8]) -> Result<(), String> {
        let text = std::str::from_utf8(svg).map_err(|e| e.to_string())?;
        if text.contains("var(") { return Err("var() in SVG".into()); }
        if text.contains("<foreignObject") { return Err("foreignObject in SVG".into()); }
        renderer().parse_svg(svg).map_err(|e| format!("resvg: {e}"))?;
        Ok(())
    }

    fn big(kind: &str, n: usize) -> String {
        let mut s = String::new();
        let mut line = |l: String| { s.push_str("  "); s.push_str(&l); s.push('\n'); };
        let head = match kind {
            "flowchart" => { for i in 1..n { line(format!("N{i}[Step {i}] --> N{}", i / 2)); if i % 5 == 0 { line(format!("N{i} --> N{}", i - 3)); } } "flowchart TD" }
            "sequence" => { for i in 0..n { line(format!("P{}->>P{}: message {i}", i % 10, (i * 3 + 1) % 10)); } "sequenceDiagram" }
            "class" => { for i in 1..n { line(format!("C{} <|-- C{i}", i / 3)); } "classDiagram" }
            "state" => { line("[*] --> S0".into()); for i in 1..n { line(format!("S{} --> S{i} : go {i}", i / 2)); } "stateDiagram-v2" }
            "er" => { for i in 1..n { line(format!("E{} ||--o{{ E{i} : has", i / 2)); } "erDiagram" }
            "gantt" => { line("dateFormat YYYY-MM-DD".into()); for i in 0..n { if i % 20 == 0 { line(format!("section S{i}")); } line(if i == 0 { "t0 : t0, 2026-01-01, 2d".into() } else { format!("t{i} : t{i}, after t{}, 1d", i - 1) }); } "gantt" }
            "gitGraph" => { for i in 0..n { if i % 20 == 10 { line(format!("branch b{i}")); } line("commit".into()); if i % 20 == 19 { line("checkout main".into()); line(format!("merge b{}", i - 9)); } } "gitGraph" }
            "mindmap" => { line("root".into()); for i in 0..n { line(format!("{}n{i}", " ".repeat(2 + 2 * (1 + (i % 3 != 0) as usize)))); } "mindmap" }
            "pie" => { for i in 0..n { line(format!("\"s{i}\" : {}", 1 + i % 7)); } "pie" }
            "timeline" => { for i in 0..n { line(format!("{} : event {i}", 1900 + i)); } "timeline" }
            "journey" => { line("section S".into()); for i in 0..n { line(format!("Task {i}: {}: Me", 1 + i % 5)); } "journey" }
            "quadrant" => { for i in 0..n { line(format!("p{i}: [{:.2}, {:.2}]", (i * 37 % 100) as f64 / 100., (i * 61 % 100) as f64 / 100.)); } "quadrantChart" }
            "xychart" => { line(format!("line [{}]", (0..n).map(|i| (i * 7 % 50).to_string()).collect::<Vec<_>>().join(", "))); "xychart-beta" }
            _ => unreachable!(),
        };
        format!("{head}\n{s}")
    }

    #[test]
    fn big_diagrams_draw() {
        let style = super::style();
        let one = std::env::var("FDL_MERMAID_BIG").ok();
        let cases: Vec<(String, usize)> = match &one {
            Some(k) => { let (k, n) = k.split_once(':').unwrap(); vec![(k.to_string(), n.parse().unwrap())] }
            None => ["flowchart", "sequence", "class", "state", "er", "gantt", "gitGraph", "mindmap", "pie", "timeline", "journey", "quadrant", "xychart"].iter().map(|k| (k.to_string(), 80)).collect(),
        };
        for (kind, n) in cases {
            let src = big(&kind, n);
            let (d, ms) = draw_guarded(&src, &style, frame());
            let d = d.unwrap_or_else(|e| panic!("{kind} {n}: {e}"));
            let px = resvg::usvg::Tree::from_data(&d.image.bytes, &resvg::usvg::Options::default()).unwrap().size();
            if one.is_some() { println!("{kind} {n}: {ms} ms, {} bytes of SVG, {:?} pt, {}×{} px", d.image.bytes.len(), d.size, px.width(), px.height()); }
            assert!((px.width() * px.height()) as f64 <= super::PIXELS * 1.01 && px.width() <= 2. * 680. + 1., "{kind} {n}: {px:?}");
            assert!(ms < 15_000, "{kind} {n}: {ms} ms");
        }
    }

    const FLOW20: &str = "flowchart TD
  A[开始] --> B{已登录?}
  B -- 是 --> C[读取文档库]
  B -- 否 --> D[登录页]
  D --> E[输入账号] --> F{校验}
  F -- 失败 --> D
  F -- 成功 --> C
  C --> G[加载侧栏]
  C --> H[加载最近文档]
  G --> I[(索引)]
  H --> I
  I --> J[渲染列表]
  J --> K{有更新?}
  K -- 有 --> L[同步]
  L --> M[合并冲突]
  M --> N[写回磁盘]
  K -- 无 --> O[空闲]
  N --> O
  O --> P((结束))
  E --> Q[忘记密码]
  Q --> R[发送邮件] --> S[重置] --> D
  J --> T[预览]";

    pub(super) const SAMPLES: &[(&str, &str)] = &[
        ("flowchart", "flowchart LR\n  A[开始] --> B{检查}\n  B -- 是 --> C[完成]\n  B -- 否 --> D[重试] --> B"),
        ("sequence", "sequenceDiagram\n  participant U as 用户\n  U->>App: 打开\n  alt 命中\n    App-->>U: 304\n  else\n    App-->>U: 200\n  end\n  Note over U,App: 同步\n  loop 每 30 秒\n    App->>App: 心跳\n  end"),
        ("class", "classDiagram\n  class Animal {\n    +String name\n    +eat() void\n  }\n  Animal <|-- Dog\n  Animal <|-- Cat"),
        ("state", "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Running : start\n  Running --> Idle : stop\n  Running --> [*]"),
        ("er", "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  CUSTOMER {\n    string name\n  }"),
        ("gantt", "gantt\n  title 计划\n  dateFormat YYYY-MM-DD\n  section 开发\n  解析 :a1, 2026-01-01, 7d\n  布局 :after a1, 10d"),
        ("pie", "pie title 时间\n  \"写作\" : 45\n  \"阅读\" : 30\n  \"整理\" : 25"),
        ("mindmap", "mindmap\n  root((Oh My Notes))\n    编辑\n      块\n    导出\n      PDF"),
        ("journey", "journey\n  title 写笔记\n  section 开始\n    打开应用: 5: 我\n    输入: 3: 我"),
        ("timeline", "timeline\n  title 历史\n  2024 : 原型\n  2025 : 公测 : 插件"),
        ("gitGraph", "gitGraph\n  commit\n  branch dev\n  commit\n  checkout main\n  merge dev"),
        ("quadrantChart", "quadrantChart\n  title Reach\n  x-axis Low --> High\n  y-axis Low --> High\n  A: [0.3, 0.6]\n  B: [0.45, 0.23]"),
        ("xychart", "xychart-beta\n  title \"Sales\"\n  x-axis [jan, feb, mar]\n  y-axis \"Revenue\" 0 --> 100\n  bar [30, 60, 90]\n  line [20, 50, 80]"),
    ];
}
