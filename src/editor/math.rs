use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{LazyLock, Mutex};

pub const FONT_PX: f32 = 18.;

pub const INLINE_CLEARANCE: f32 = 2.5;

pub const SVG_PREFIX: &str = "katex-svg/";

const SIZES: [f32; 11] = [0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.2, 1.44, 1.728, 2.074, 2.488];

pub fn is_display(src: &str, centered_lone: bool) -> bool {
    centered_lone || is_block(src)
}

pub fn is_block(src: &str) -> bool {
    if src.contains('\n') || src.contains("\\tag") {
        return true;
    }
    let mut rest = src;
    while let Some(i) = rest.find("\\begin") {
        let after = rest[i + 6..].trim_start_matches([' ', '\t', '\n', '\r']);
        if let Some(body) = after.strip_prefix('{') {
            for env in ["equation", "split", "align", "gather", "alignat", "CD"] {
                if body.strip_prefix(env).is_some_and(|r| r.starts_with('}') || r.starts_with("*}")) {
                    return true;
                }
            }
        }
        rest = &rest[i + 6..];
    }
    false
}

pub fn load_fonts(cx: &App) {
    let fonts: Vec<_> = crate::assets::all()
        .filter(|(p, _)| p.starts_with("fonts/katex/") && p.ends_with(".ttf"))
        .map(|(_, b)| std::borrow::Cow::Borrowed(b))
        .collect();
    if fonts.is_empty() { return }
    let _ = cx.text_system().add_fonts(fonts);
}

static SVGS: LazyLock<Mutex<HashMap<String, Vec<u8>>>> = LazyLock::new(Default::default);

pub fn svg_asset(path: &str) -> Option<Vec<u8>> {
    SVGS.lock().ok()?.get(path).cloned()
}

fn register_svg(markup: String) -> SharedString {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    markup.hash(&mut h);
    let key = format!("{SVG_PREFIX}{:016x}.svg", h.finish());
    if let Ok(mut m) = SVGS.lock() {
        m.entry(key.clone()).or_insert_with(|| markup.into_bytes());
    }
    key.into()
}

#[derive(Clone)]
enum Item {
    Text { x: f32, y: f32, line: ShapedLine },
    Rect { x: f32, y: f32, w: f32, h: f32, color: Hsla },
    Svg { x: f32, y: f32, w: f32, h: f32, path: SharedString, color: Hsla },
}

impl Item {
    fn shift(&mut self, dx: f32, dy: f32) {
        match self {
            Item::Text { x, y, .. } | Item::Rect { x, y, .. } | Item::Svg { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
        }
    }
}

pub struct Math {
    pub width: f32,
    pub ascent: f32,
    pub depth: f32,
    items: Vec<Item>,
    pub tag: Option<Box<Math>>,
}

pub fn inline_box_extents(ascent: f32, depth: f32, fs: f32, scale: f32) -> (f32, [f32; 2]) {
    let base = 0.375 * fs;
    let strut = scale.min(1.);
    let pad = INLINE_CLEARANCE * strut;
    (base, [base - (ascent + pad).max(16.48 * strut), base + (depth + pad).max(6.59 * strut)])
}

impl Math {
    pub fn inline_extents(&self, fs: f32, scale: f32) -> (f32, [f32; 2]) {
        inline_box_extents(self.ascent, self.depth, fs, scale)
    }

    pub fn paint(&self, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        for it in &self.items {
            match it {
                Item::Text { x, y, line } => {
                    let lh = line.ascent + line.descent;
                    let _ = line.paint(point(origin.x + px(*x), origin.y + px(*y) - line.ascent), lh, TextAlign::Left, None, window, cx);
                }
                Item::Rect { x, y, w, h, color } => {
                    let s = window.scale_factor();
                    let (x0, x1) = on_pixels(f32::from(origin.x) + x, *w, s);
                    let (y0, y1) = on_pixels(f32::from(origin.y) + y, *h, s);
                    window.paint_quad(fill(Bounds::new(point(px(x0), px(y0)), size(px(x1 - x0), px(y1 - y0))), *color));
                }
                Item::Svg { x, y, w, h, path, color } => {
                    let s = window.scale_factor();
                    let x0 = ((f32::from(origin.x) + x) * s).round() / s;
                    let y0 = ((f32::from(origin.y) + y) * s).round() / s;
                    let sw = (*w * s).round().max(1.) / s;
                    let sh = (*h * s).round().max(1.) / s;
                    let b = Bounds::new(point(px(x0), px(y0)), size(px(sw), px(sh)));
                    let _ = window.paint_svg(b, path.clone(), None, TransformationMatrix::unit(), *color, cx);
                }
            }
        }
    }
}

fn on_pixels(at: f32, len: f32, scale: f32) -> (f32, f32) {
    let a = (at * scale).round();
    let b = ((at + len) * scale).round().max(a + 1.);
    (a / scale, b / scale)
}

type Key = (String, bool, u32, u32, u32, u32);

thread_local! {
    static CTX: katex::KatexContext = katex::KatexContext::default();
}

thread_local! {
    static CACHE: RefCell<HashMap<Key, Option<Rc<Math>>>> = RefCell::new(HashMap::new());
    static NUMBERS: RefCell<HashMap<String, u32>> = RefCell::new(HashMap::new());
}

pub fn numbers_in(src: &str) -> u32 {
    if !src.contains("\\begin") {
        return 0;
    }
    if let Some(n) = NUMBERS.with(|c| c.borrow().get(src).copied()) {
        return n;
    }
    let html = render_html(src, is_block(src));
    let n = html.map_or(0, |h| h.matches("eqn-num").count() as u32);
    NUMBERS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 2000 {
            c.clear();
        }
        c.insert(src.to_string(), n);
    });
    n
}

pub fn layout(src: &str, display: bool, font_px: f32, color: Hsla, eqno: u32, window: &Window) -> Option<Rc<Math>> {
    let bg_key = u32::from(Rgba::from(crate::theme::Theme::bg_body()));
    let key = (src.to_string(), display, font_px.to_bits(), u32::from(Rgba::from(color)), bg_key, eqno);
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let html = render_html(src, display);
    let math = html.and_then(|html| {
        let root = parse(&html)?;
        let mut eng = Engine { ts: window.text_system(), eqno };
        Some(Rc::new(eng.root(&root, display, font_px, color)))
    });
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 2000 {
            c.clear();
        }
        c.insert(key, math.clone());
    });
    math
}

fn render_html(src: &str, display: bool) -> Option<String> { katex_out(src, display, false) }

fn katex_out(src: &str, display: bool, mathml: bool) -> Option<String> {
    let expr = format!("\\displaystyle {}", src.trim());
    let mut settings = katex::types::Settings::default();
    settings.display_mode = display;
    settings.output = if mathml { katex::types::OutputFormat::Mathml } else { katex::types::OutputFormat::Html };
    settings.throw_on_error = true;
    CTX.with(|ctx| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| katex::core::render_to_string(ctx, &expr, &settings))).ok()?.ok())
}

thread_local! {
    static VALID: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
}

pub fn valid(src: &str) -> bool {
    if let Some(hit) = VALID.with(|c| c.borrow().get(src).copied()) { return hit }
    let ok = render_html(src, is_block(src)).is_some();
    VALID.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 2000 { c.clear(); }
        c.insert(src.to_string(), ok);
    });
    ok
}

pub fn mathml(src: &str) -> Option<String> {
    katex_out(src, is_block(src), true)
}

struct El {
    name: String,
    class: Vec<String>,
    style: Vec<(String, String)>,
    attrs: Vec<(String, String)>,
    kids: Vec<N>,
}

enum N {
    El(El),
    Text(String),
}

impl El {
    fn has(&self, c: &str) -> bool {
        self.class.iter().any(|x| x == c)
    }
    fn any(&self, cs: &[&str]) -> bool {
        cs.iter().any(|c| self.has(c))
    }
    fn style(&self, k: &str) -> Option<&str> {
        self.style.iter().rev().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| if let N::El(e) = k { Some(e) } else { None })
    }
    fn find(&self, c: &str) -> Option<&El> {
        if self.has(c) {
            return Some(self);
        }
        self.els().find_map(|e| e.find(c))
    }
}

fn parse(html: &str) -> Option<El> {
    use quick_xml::events::{BytesStart, Event};
    let mut reader = quick_xml::Reader::from_str(html);
    reader.config_mut().trim_text(false);
    let new_el = |e: &BytesStart| -> El {
        let mut el = El {
            name: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
            class: vec![],
            style: vec![],
            attrs: vec![],
            kids: vec![],
        };
        for a in e.attributes().flatten() {
            let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
            let v = a.unescape_value().map(|v| v.into_owned()).unwrap_or_default();
            match k.as_str() {
                "class" => {
                    el.class = v
                        .split_whitespace()
                        .map(|c| match c.strip_prefix("katex-") {
                            Some(r) if !matches!(r, "html" | "display" | "mathml" | "version") => r.to_string(),
                            _ => c.to_string(),
                        })
                        .collect()
                }
                "style" => {
                    el.style = v
                        .split(';')
                        .filter_map(|d| d.split_once(':'))
                        .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
                        .collect()
                }
                _ => el.attrs.push((k, v)),
            }
        }
        el
    };
    let mut stack = vec![El { name: "#root".into(), class: vec![], style: vec![], attrs: vec![], kids: vec![] }];
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => stack.push(new_el(&e)),
            Event::Empty(e) => {
                let el = new_el(&e);
                stack.last_mut()?.kids.push(N::El(el));
            }
            Event::End(_) => {
                let el = stack.pop()?;
                stack.last_mut()?.kids.push(N::El(el));
            }
            Event::Text(t) => {
                let s = t.unescape().ok()?.into_owned();
                stack.last_mut()?.kids.push(N::Text(s));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return None;
    }
    stack.pop()
}

#[derive(Default)]
struct Bx {
    w: f32,
    h: f32,
    d: f32,
    items: Vec<Item>,
    lines: bool,
    pct: bool,
}

impl Bx {
    fn append(&mut self, mut b: Bx) {
        for it in &mut b.items {
            it.shift(self.w, 0.);
        }
        self.items.append(&mut b.items);
        self.w += b.w;
        self.h = self.h.max(b.h);
        self.d = self.d.max(b.d);
        self.lines |= b.lines;
        self.pct |= b.pct;
    }
}

#[derive(Clone)]
struct Ctx {
    fs: f32,
    family: &'static str,
    bold: bool,
    italic: bool,
    color: Hsla,
    bg: Option<Hsla>,
    align: f32,
    cb: Option<f32>,
}

const FONT_RULES: &[(&[&str], Option<&str>, Option<bool>, Option<bool>)] = &[
    (&["textbf"], None, Some(true), None),
    (&["textmd"], None, Some(false), None),
    (&["textit"], None, None, Some(true)),
    (&["textup"], None, None, Some(false)),
    (&["textrm"], Some("KaTeX_Main"), None, None),
    (&["textnormal"], Some("KaTeX_Main"), Some(false), Some(false)),
    (&["textsf"], Some("KaTeX_SansSerif"), None, None),
    (&["texttt"], Some("KaTeX_Typewriter"), None, Some(false)),
    (&["mathnormal"], Some("KaTeX_Math"), Some(false), Some(true)),
    (&["mathit"], Some("KaTeX_Main"), Some(false), Some(true)),
    (&["mathrm"], None, None, Some(false)),
    (&["mathbf"], Some("KaTeX_Main"), Some(true), Some(false)),
    (&["boldsymbol"], Some("KaTeX_Math"), Some(true), Some(true)),
    (&["amsrm", "mathbb", "textbb"], Some("KaTeX_AMS"), Some(false), Some(false)),
    (&["mathcal"], Some("KaTeX_Caligraphic"), None, Some(false)),
    (&["mathfrak", "textfrak"], Some("KaTeX_Fraktur"), None, Some(false)),
    (&["mathboldfrak", "textboldfrak"], Some("KaTeX_Fraktur"), Some(true), Some(false)),
    (&["mathtt"], Some("KaTeX_Typewriter"), Some(false), Some(false)),
    (&["mathscr", "textscr"], Some("KaTeX_Script"), Some(false), Some(false)),
    (&["mathsf"], Some("KaTeX_SansSerif"), Some(false), Some(false)),
    (&["mathboldsf", "textboldsf"], Some("KaTeX_SansSerif"), Some(true), Some(false)),
    (&["mathsfit", "mathitsf", "textitsf"], Some("KaTeX_SansSerif"), Some(false), Some(true)),
    (&["mainrm"], Some("KaTeX_Main"), None, Some(false)),
];

const INLINE_BLOCK: &[&str] = &[
    "base",
    "strut",
    "mspace",
    "nulldelimiter",
    "frac-line",
    "rule",
    "overline-line",
    "underline-line",
    "hline",
    "hdashline",
    "fix",
    "vertical-separator",
    "arraycolsep",
    "cd-vert-arrow",
    "overlay",
    "stretchy",
    "vbox",
    "hbox",
    "thinbox",
];

const FULL_WIDTH: &[&str] =
    &["frac-line", "overline-line", "underline-line", "hline", "hdashline", "stretchy", "hide-tail", "hbox"];

const ABS: &[&str] = &["halfarrow-left", "halfarrow-right", "brace-left", "brace-center", "brace-right"];

fn len(v: &str, fs: f32, cb: Option<f32>) -> Option<f32> {
    let v = v.trim();
    if let Some(inner) = v.strip_prefix("calc(").and_then(|s| s.strip_suffix(')')) {
        let inner = inner.trim();
        if let Some((a, b)) = inner.split_once(" - ") {
            return Some(len(a, fs, cb)? - len(b, fs, cb)?);
        }
        if let Some((a, b)) = inner.split_once(" + ") {
            return Some(len(a, fs, cb)? + len(b, fs, cb)?);
        }
        return len(inner, fs, cb);
    }
    if let Some(n) = v.strip_suffix("em") {
        n.parse::<f32>().ok().map(|n| n * fs)
    } else if let Some(n) = v.strip_suffix("px") {
        n.parse().ok()
    } else if let Some(n) = v.strip_suffix('%') {
        Some(n.parse::<f32>().ok()? / 100. * cb?)
    } else {
        v.parse().ok()
    }
}

fn sides(v: &str) -> [&str; 4] {
    let p: Vec<&str> = v.split_whitespace().collect();
    match p.len() {
        1 => [p[0]; 4],
        2 => [p[0], p[1], p[0], p[1]],
        3 => [p[0], p[1], p[2], p[1]],
        4 => [p[0], p[1], p[2], p[3]],
        _ => ["0"; 4],
    }
}

fn snap(w: f32) -> f32 {
    if w <= 0. { 0. } else { (w * 2.).floor().max(1.) / 2. }
}

const CSS_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
    ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
    ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
    ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700),
    ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xadff2f),
    ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff), ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6), ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db), ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000),
    ("olivedrab", 0x6b8e23), ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb),
    ("plum", 0xdda0dd), ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072), ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d), ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd),
    ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa), ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347), ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3),
    ("white", 0xffffff), ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
];

fn css_color_raw(v: &str) -> Option<Hsla> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("transparent") {
        return Some(transparent_black());
    }
    if let Some(h) = v.strip_prefix('#') {
        let n = u32::from_str_radix(h, 16).ok()?;
        let (r, g, b, a) = match h.len() {
            3 => (((n >> 8) & 0xf) * 0x11, ((n >> 4) & 0xf) * 0x11, (n & 0xf) * 0x11, 0xff),
            4 => (((n >> 12) & 0xf) * 0x11, ((n >> 8) & 0xf) * 0x11, ((n >> 4) & 0xf) * 0x11, (n & 0xf) * 0x11),
            6 => ((n >> 16) & 0xff, (n >> 8) & 0xff, n & 0xff, 0xff),
            8 => ((n >> 24) & 0xff, (n >> 16) & 0xff, (n >> 8) & 0xff, n & 0xff),
            _ => return None,
        };
        return Some(Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: a as f32 / 255. }.into());
    }
    let lower = v.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split([',', '/', ' ', '\t']).filter(|s| !s.is_empty()).collect();
        if parts.len() == 3 || parts.len() == 4 {
            let ch = |s: &str| -> Option<f32> {
                if let Some(p) = s.strip_suffix('%') {
                    Some((p.parse::<f32>().ok()? / 100.).clamp(0., 1.))
                } else {
                    Some((s.parse::<f32>().ok()? / 255.).clamp(0., 1.))
                }
            };
            let a = if let Some(s) = parts.get(3) {
                if let Some(p) = s.strip_suffix('%') {
                    (p.parse::<f32>().ok()? / 100.).clamp(0., 1.)
                } else {
                    s.parse::<f32>().ok()?.clamp(0., 1.)
                }
            } else {
                1.
            };
            return Some(Rgba { r: ch(parts[0])?, g: ch(parts[1])?, b: ch(parts[2])?, a }.into());
        }
        return None;
    }
    CSS_COLORS
        .binary_search_by_key(&lower.as_str(), |(k, _)| *k)
        .ok()
        .map(|i| rgb(CSS_COLORS[i].1).into())
}

fn rel_luma(c: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = Rgba::from(c);
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
    let (la, lb) = (rel_luma(a), rel_luma(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn adapt_fg(raw: Hsla, bg: Option<Hsla>) -> Hsla {
    if raw.a == 0. {
        return raw;
    }
    match bg {
        Some(box_bg) => {
            if contrast_ratio(raw, box_bg) >= 4.5 {
                raw
            } else if crate::theme::dark() {
                let adapted = crate::theme::adapt(raw);
                if contrast_ratio(adapted, box_bg) >= contrast_ratio(raw, box_bg) {
                    crate::theme::lift_on(adapted, box_bg, 4.5)
                } else {
                    crate::theme::lift_on(raw, box_bg, 4.5)
                }
            } else {
                raw
            }
        }
        None => crate::theme::lift(crate::theme::adapt(raw), 4.5),
    }
}

fn adapt_bg(raw: Hsla) -> Hsla {
    if raw.a == 0. {
        raw
    } else {
        crate::theme::mark(raw)
    }
}

fn on_box_bg(fg: Hsla, bg: Hsla) -> Hsla {
    if fg.a == 0. {
        return fg;
    }
    if crate::theme::dark() {
        crate::theme::on_mark(fg, bg)
    } else if contrast_ratio(fg, bg) >= 3.0 {
        fg
    } else if contrast_ratio(gpui::white(), bg) > contrast_ratio(gpui::black(), bg) {
        gpui::white()
    } else {
        gpui::black()
    }
}

fn math_fallbacks(family: &str) -> FontFallbacks {
    static MAIN_FB: std::sync::OnceLock<FontFallbacks> = std::sync::OnceLock::new();
    static OTHER_FB: std::sync::OnceLock<FontFallbacks> = std::sync::OnceLock::new();
    let build = |with_main: bool| {
        let mut list: Vec<String> = Vec::with_capacity(4);
        if with_main {
            list.push("KaTeX_Main".into());
        }
        #[cfg(target_os = "windows")]
        {
            list.push("Microsoft YaHei UI".into());
            list.push("Microsoft YaHei".into());
            list.push("Segoe UI".into());
        }
        #[cfg(not(target_os = "windows"))]
        {
            list.push("PingFang SC".into());
        }
        FontFallbacks::from_fonts(list)
    };
    if family == "KaTeX_Main" {
        MAIN_FB.get_or_init(|| build(false)).clone()
    } else {
        OTHER_FB.get_or_init(|| build(true)).clone()
    }
}

fn sanitize_svg_path(d: &str) -> String {
    let s = if d.contains("MM") { d.replace("MM", "M") } else { d.to_string() };
    if let Some(pos) = s.find("H400000")
        && s.as_bytes().get(pos + 7).is_some_and(u8::is_ascii_digit)
    {
        let mut fixed = String::with_capacity(s.len() + 1);
        fixed.push_str(&s[..pos + 7]);
        fixed.push('v');
        fixed.push_str(&s[pos + 7..]);
        return fixed;
    }
    s
}

struct Engine<'a> {
    ts: &'a WindowTextSystem,
    eqno: u32,
}

impl Engine<'_> {
    fn root(&mut self, root: &El, display: bool, fs: f32, color: Hsla) -> Math {
        let cx = Ctx { fs, family: "KaTeX_Main", bold: false, italic: false, color, bg: None, align: 0., cb: None };
        let (asc_min, desc_min) = ((0.903 + 0.0125) * fs, (0.272 + 0.0125) * fs);
        let Some(html) = root.find("katex-html") else {
            return Math { width: 0., ascent: asc_min, depth: desc_min, items: vec![], tag: None };
        };
        let mut lines: Vec<(Bx, f32)> = vec![(Bx::default(), 0.)];
        let mut tag = None;
        for k in html.els() {
            if k.has("newline") {
                let gap = k.style("margin-top").and_then(|v| len(v, cx.fs, None)).unwrap_or(0.);
                lines.push((Bx::default(), gap));
            } else if k.has("tag") {
                let b = self.el(k, &cx, &html.class, false);
                tag = Some(Box::new(Math { width: b.w, ascent: b.h, depth: b.d, items: b.items, tag: None }));
            } else {
                let b = self.el(k, &cx, &html.class, false);
                lines.last_mut().unwrap().0.append(b);
            }
        }
        let width = lines.iter().fold(0f32, |a, (l, _)| a.max(l.w));
        let align = if display { 0.5 } else { 0. };
        let mut items = vec![];
        let mut y = 0.;
        let mut ascent = 0.;
        let mut depth = 0.;
        for (i, (mut l, gap)) in lines.into_iter().enumerate() {
            let (h, d) = (l.h.max(asc_min), l.d.max(desc_min));
            if i == 0 {
                ascent = h;
            } else {
                y += depth + h + gap;
            }
            depth = d;
            let dx = align * (width - l.w);
            for it in &mut l.items {
                it.shift(dx, y);
            }
            items.append(&mut l.items);
        }
        Math { width, ascent, depth: y + depth, items, tag }
    }

    fn apply(&self, e: &El, parent: &[String], cx: &mut Ctx) {
        if e.has("sizing") || e.has("fontsize-ensurer") {
            let num = |p: &str| e.class.iter().find_map(|c| c.strip_prefix(p)?.parse::<usize>().ok());
            if let (Some(a), Some(b)) = (num("reset-size"), num("size"))
                && (1..=11).contains(&a)
                && (1..=11).contains(&b)
            {
                cx.fs *= SIZES[b - 1] / SIZES[a - 1];
            }
        }
        for (cls, fam, bold, italic) in FONT_RULES {
            if e.any(cls) {
                if let Some(f) = fam {
                    cx.family = f;
                }
                if let Some(b) = bold {
                    cx.bold = *b;
                }
                if let Some(i) = italic {
                    cx.italic = *i;
                }
            }
        }
        if e.has("delimsizing") {
            for (c, f) in [("size1", "KaTeX_Size1"), ("size2", "KaTeX_Size2"), ("size3", "KaTeX_Size3"), ("size4", "KaTeX_Size4")]
            {
                if e.has(c) {
                    cx.family = f;
                    cx.bold = false;
                    cx.italic = false;
                }
            }
        }
        if parent.iter().any(|c| c == "delim-size1") {
            cx.family = "KaTeX_Size1";
            cx.bold = false;
            cx.italic = false;
        } else if parent.iter().any(|c| c == "delim-size4") {
            cx.family = "KaTeX_Size4";
            cx.bold = false;
            cx.italic = false;
        }
        if e.has("op-symbol") {
            if e.has("small-op") {
                cx.family = "KaTeX_Size1";
                cx.bold = false;
                cx.italic = false;
            } else if e.has("large-op") {
                cx.family = "KaTeX_Size2";
                cx.bold = false;
                cx.italic = false;
            }
        }
        if let Some(raw) = e.style("color").and_then(css_color_raw) {
            cx.color = adapt_fg(raw, cx.bg);
        }
        if e.any(&["msupsub", "svg-align", "cd-label-left"]) {
            cx.align = 0.;
        } else if e.any(&["x-arrow", "mover", "munder"]) {
            cx.align = 0.5;
        } else if e.has("cd-label-right") {
            cx.align = 1.;
        }
        if e.has("vlist-t") {
            let p = |c: &str| parent.iter().any(|x| x == c);
            if p("mfrac") || p("op-limits") || p("accent") || p("accentunder") || p("col-align-c") {
                cx.align = 0.5;
            } else if p("col-align-l") {
                cx.align = 0.;
            } else if p("col-align-r") {
                cx.align = 1.;
            }
        }
    }

    fn text(&mut self, t: &str, cx: &Ctx, out: &mut Bx) {
        if t.is_empty() {
            return;
        }
        let font = Font {
            family: cx.family.into(),
            features: FontFeatures::default(),
            fallbacks: Some(math_fallbacks(cx.family)),
            weight: if cx.bold { FontWeight::BOLD } else { FontWeight::NORMAL },
            style: if cx.italic { FontStyle::Italic } else { FontStyle::Normal },
        };
        let run = TextRun {
            len: t.len(),
            font,
            color: cx.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = self.ts.shape_line(SharedString::from(t.to_string()), px(cx.fs), &[run], None);
        let (asc, desc) = (f32::from(line.ascent), f32::from(line.descent));
        let half = (1.2 * cx.fs - asc - desc) / 2.;
        let w = f32::from(line.width);
        if cx.color.a > 0. {
            out.items.push(Item::Text { x: out.w, y: 0., line });
        }
        out.w += w;
        out.h = out.h.max(asc + half);
        out.d = out.d.max(desc + half);
        out.lines = true;
    }

    fn el(&mut self, e: &El, pcx: &Ctx, parent: &[String], atomic: bool) -> Bx {
        let mut cx = pcx.clone();
        self.apply(e, parent, &mut cx);
        if e.name == "svg" || e.has("vlist-s") || e.has("mathml") {
            return Bx::default();
        }
        if e.has("vlist-t") {
            return self.vlist(e, &cx);
        }
        let fs = cx.fs;
        let ib = atomic || e.any(INLINE_BLOCK);
        let block = e.has("overlay");

        let (mut ml, mut mr) = (0., 0.);
        if e.has("root") && parent.iter().any(|c| c == "sqrt") {
            (ml, mr) = (0.277_777_8 * fs, -0.555_555_6 * fs);
        }
        if e.has("angl") {
            mr = 0.03889 * fs;
        }
        if e.has("cancel-lap") {
            (ml, mr) = (-0.2 * fs, -0.2 * fs);
        }
        if let Some(m) = e.style("margin") {
            let s = sides(m);
            ml = len(s[3], fs, cx.cb).unwrap_or(0.);
            mr = len(s[1], fs, cx.cb).unwrap_or(0.);
        }
        if let Some(v) = e.style("margin-left").and_then(|v| len(v, fs, cx.cb)) {
            ml = v;
        }
        if let Some(v) = e.style("margin-right").and_then(|v| len(v, fs, cx.cb)) {
            mr = v;
        }
        let (mut pl, mut pr) = (0., 0.);
        for (c, l, r) in [
            ("x-arrow-pad", 0.5, 0.5),
            ("cd-arrow-pad", 0.27778, 0.55556),
            ("boxpad", 0.3, 0.3),
            ("cancel-pad", 0.2, 0.2),
            ("anglpad", 0.03889, 0.03889),
        ] {
            if e.has(c) {
                (pl, pr) = (l * fs, r * fs);
            }
        }
        if let Some(v) = e.style("padding-left").and_then(|v| len(v, fs, cx.cb)) {
            pl = v;
        }
        if let Some(v) = e.style("padding-right").and_then(|v| len(v, fs, cx.cb)) {
            pr = v;
        }
        let mut bw = [0f32; 4];
        let mut bs = [0u8; 4];
        let mut border_box = false;
        if e.any(&["frac-line", "overline-line", "underline-line", "hline"]) {
            bs[2] = 1;
        }
        if e.has("hdashline") {
            bs[2] = 2;
        }
        if e.has("rule") {
            bs = [1; 4];
        }
        if e.any(&["fbox", "fcolorbox"]) {
            bw = [0.04 * fs; 4];
            bs = [1; 4];
            border_box = true;
        }
        if e.has("sout") {
            bw[2] = 0.08 * fs;
            bs[2] = 1;
        }
        if e.has("angl") {
            bw[0] = 0.049 * fs;
            bw[1] = 0.049 * fs;
            bs[0] = 1;
            bs[1] = 1;
            border_box = true;
        }
        let style_of = |v: &str| match v {
            "solid" => 1,
            "dashed" => 2,
            _ => 0,
        };
        if let Some(v) = e.style("border-style") {
            let s = sides(v);
            for i in 0..4 {
                bs[i] = style_of(s[i]);
            }
        }
        if let Some(v) = e.style("border-width") {
            let s = sides(v);
            for i in 0..4 {
                bw[i] = len(s[i], fs, None).unwrap_or(0.);
            }
        }
        let mut bcolor = cx.color;
        if let Some(raw) = e.style("border-color").and_then(css_color_raw) {
            bcolor = adapt_fg(raw, None);
        }
        for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
            if let Some(v) = e.style(&format!("border-{side}-width")).and_then(|v| len(v, fs, None)) {
                bw[i] = v;
            }
            if let Some(v) = e.style(&format!("border-{side}-style")) {
                bs[i] = style_of(v);
            }
        }
        for i in 0..4 {
            bw[i] = if bs[i] == 0 { 0. } else { snap(bw[i]) };
        }

        let lap = e.any(&["llap", "rlap", "clap"]);
        let mut flow = Bx::default();
        if e.has("eqn-num") {
            self.eqno += 1;
            self.text(&format!("({})", self.eqno), &cx, &mut flow);
        }
        for k in &e.kids {
            match k {
                N::Text(t) => self.text(t, &cx, &mut flow),
                N::El(c) => {
                    if c.name == "svg" || c.any(ABS) || (lap && c.has("inner")) {
                        continue;
                    }
                    let b = self.el(c, &cx, &e.class, false);
                    let is_block = c.has("overlay");
                    let lines = flow.lines;
                    flow.append(b);
                    if is_block {
                        flow.lines = lines;
                    }
                }
            }
        }
        let content_lines = flow.lines;
        if lap && let Some(inner) = e.els().find(|c| c.has("inner")) {
            let mut b = self.el(inner, &cx, &e.class, false);
            let dx = if e.has("llap") {
                -b.w
            } else if e.has("clap") {
                -b.w / 2.
            } else {
                0.
            };
            for it in &mut b.items {
                it.shift(flow.w + dx, 0.);
            }
            flow.items.append(&mut b.items);
            flow.h = flow.h.max(b.h);
            flow.d = flow.d.max(b.d);
        }

        let has_full_svg = e.els().any(|c| c.name == "svg" && c.attr("width") == Some("100%"));
        let full_w = e.any(FULL_WIDTH) || has_full_svg;
        let mut pct = flow.pct;
        let mut cw = flow.w;
        if ib || block {
            let hpad = pl + pr + bw[1] + bw[3];
            let mut width = e.style("width").and_then(|v| len(v, fs, cx.cb));
            if e.style("width").is_some_and(|v| v.contains('%')) && cx.cb.is_none() {
                pct = true;
            }
            if width.is_none() && full_w {
                match cx.cb {
                    Some(w) => width = Some(if border_box { w } else { w - hpad }),
                    None => pct = true,
                }
            }
            if e.has("thinbox") {
                width = Some(0.);
            }
            if e.has("nulldelimiter") {
                width = Some(0.12 * fs);
            }
            if let Some(w) = width {
                cw = if border_box { w - hpad } else { w };
            } else if pct && full_w {
                cw = 0.;
            }
            let mut minw = e.style("min-width").and_then(|v| len(v, fs, cx.cb)).unwrap_or(0.);
            if e.has("vertical-separator") {
                minw = minw.max(1.);
            }
            cw = cw.max(minw);
        }
        if e.has("accent-body") && !e.has("accent-full") {
            cw = 0.;
        }
        if lap || (e.has("mtr-glue") && ib) {
            cw = 0.;
        }

        let (mut top, mut bottom) = if (ib || block) && !content_lines {
            let mut hgt = e.style("height").and_then(|v| len(v, fs, None)).unwrap_or(flow.h);
            if e.any(&["frac-line", "overline-line", "underline-line", "hline", "hdashline"]) {
                hgt = hgt.max(1.);
            }
            let total = if border_box { hgt.max(bw[0] + bw[2]) } else { hgt + bw[0] + bw[2] };
            (-total, 0.)
        } else {
            (-flow.h, flow.d)
        };
        let x0 = ml;
        let x1 = ml + bw[3] + pl + cw + pr + bw[1];
        let content_x = ml + bw[3] + pl;
        let mut items = vec![];
        if let Some(raw) = e.style("background-color").and_then(css_color_raw) {
            let c = adapt_bg(raw);
            if c.a > 0. {
                items.push(Item::Rect { x: x0, y: top, w: x1 - x0, h: bottom - top, color: c });
            }
        }
        let pmb = e.has("pmb") || e.style("text-shadow").is_some();
        for mut it in flow.items {
            it.shift(content_x, 0.);
            if pmb {
                let mut shadow = it.clone();
                shadow.shift(0.02 * fs, 0.01 * fs);
                items.push(shadow);
            }
            items.push(it);
        }
        self.borders(&mut items, [x0, top, x1, bottom], bw, bs, bcolor);

        let pad_box = [ml + bw[3], top + bw[0], x1 - bw[1], bottom - bw[2]];
        let clip = e.any(&["hide-tail", "stretchy"]).then_some(pad_box);
        let own_h = e.style("height").and_then(|v| len(v, fs, None));
        for c in e.els() {
            if c.name == "svg" {
                self.svg(c, &cx, pad_box, own_h, clip, &mut items);
            } else if c.any(ABS) {
                let pw = pad_box[2] - pad_box[0];
                let (f, at) = if c.has("halfarrow-left") {
                    (0.502, 0.)
                } else if c.has("halfarrow-right") {
                    (0.502, 1.)
                } else if c.has("brace-left") {
                    (0.251, 0.)
                } else if c.has("brace-center") {
                    (0.5, -1.)
                } else {
                    (0.251, 1.)
                };
                let w = pw * f;
                let x = if at < 0. { pad_box[0] + pw * 0.25 } else { pad_box[0] + at * (pw - w) };
                let mut ccx = cx.clone();
                self.apply(c, &e.class, &mut ccx);
                let h = c.style("height").and_then(|v| len(v, ccx.fs, None));
                let r = [x, pad_box[1], x + w, pad_box[1] + h.unwrap_or(0.)];
                for s in c.els().filter(|s| s.name == "svg") {
                    self.svg(s, &ccx, r, h, Some(r), &mut items);
                }
            }
        }

        let mut v = e.style("vertical-align").and_then(|v| len(v, fs, None)).unwrap_or(0.);
        if !ib && !block && e.style("vertical-align").is_none() {
            v = 0.;
        }
        let dx = e
            .style("left")
            .and_then(|v| len(v, fs, cx.cb))
            .or_else(|| e.style("right").and_then(|v| len(v, fs, cx.cb)).map(|r| -r))
            .unwrap_or(0.);
        let dy = e
            .style("top")
            .and_then(|v| len(v, fs, None))
            .or_else(|| e.style("bottom").and_then(|v| len(v, fs, None)).map(|b| -b))
            .unwrap_or(0.);
        if v != 0. || dx != 0. || dy != 0. {
            for it in &mut items {
                it.shift(dx, dy - v);
            }
        }
        top -= v;
        bottom -= v;
        Bx {
            w: x1 + mr,
            h: -top,
            d: bottom,
            items,
            lines: ib || block || content_lines || ml != 0. || mr != 0. || pl != 0. || pr != 0.,
            pct,
        }
    }

    fn borders(&self, items: &mut Vec<Item>, [x0, y0, x1, y1]: [f32; 4], bw: [f32; 4], bs: [u8; 4], color: Hsla) {
        if color.a == 0. {
            return;
        }
        let w = x1 - x0;
        let h = y1 - y0;
        let rects = [
            (x0, y0, w, bw[0]),
            (x1 - bw[1], y0, bw[1], h),
            (x0, y1 - bw[2], w, bw[2]),
            (x0, y0, bw[3], h),
        ];
        for (i, (x, y, rw, rh)) in rects.into_iter().enumerate() {
            if bw[i] <= 0. || rw <= 0. || rh <= 0. {
                continue;
            }
            if bs[i] == 2 {
                let horizontal = i % 2 == 0;
                let total = if horizontal { rw } else { rh };
                let dash = (bw[i] * 3.).max(2.);
                let mut t = 0.;
                while t < total {
                    let l = dash.min(total - t);
                    let (dx, dy, dw, dh) = if horizontal { (t, 0., l, rh) } else { (0., t, rw, l) };
                    items.push(Item::Rect { x: x + dx, y: y + dy, w: dw, h: dh, color });
                    t += dash * 2.;
                }
            } else {
                items.push(Item::Rect { x, y, w: rw, h: rh, color });
            }
        }
    }

    fn svg(&self, s: &El, cx: &Ctx, cb: [f32; 4], parent_h: Option<f32>, clip: Option<[f32; 4]>, items: &mut Vec<Item>) {
        if cx.color.a == 0. {
            return;
        }
        let fs = cx.fs;
        let cbw = cb[2] - cb[0];
        let w = s.style("width").and_then(|v| len(v, fs, Some(cbw))).unwrap_or(cbw);
        let h = parent_h.or_else(|| s.attr("height").and_then(|v| len(v, fs, None))).unwrap_or(cb[3] - cb[1]);
        if w <= 0. || h <= 0. {
            return;
        }
        let (x, y) = (cb[0], cb[1]);
        let vb: Option<Vec<f32>> = s.attr("viewBox").map(|v| v.split_whitespace().filter_map(|n| n.parse().ok()).collect());
        let mut body = String::new();
        for k in s.els() {
            body.push('<');
            body.push_str(&k.name);
            for (a, v) in &k.attrs {
                let v = if k.name == "path" && a == "d" {
                    sanitize_svg_path(v)
                } else {
                    match len(v, fs, None) {
                        Some(n) if v.ends_with("em") => format!("{n}"),
                        _ => v.clone(),
                    }
                };
                body.push_str(&format!(" {a}=\"{}\"", v.replace('"', "&quot;")));
            }
            if k.name == "line" {
                body.push_str(" stroke=\"black\"");
            }
            body.push_str("/>");
        }
        let (rect, view) = match vb {
            Some(vb) if vb.len() == 4 && vb[2] > 0. && vb[3] > 0. => {
                let par = s.attr("preserveAspectRatio").unwrap_or("xMidYMid meet");
                let (sx, sy, ox, oy) = if par.starts_with("none") {
                    (w / vb[2], h / vb[3], 0., 0.)
                } else {
                    let sc = if par.contains("slice") { (w / vb[2]).max(h / vb[3]) } else { (w / vb[2]).min(h / vb[3]) };
                    let fx = if par.contains("xMin") {
                        0.
                    } else if par.contains("xMax") {
                        1.
                    } else {
                        0.5
                    };
                    let fy = if par.contains("YMin") {
                        0.
                    } else if par.contains("YMax") {
                        1.
                    } else {
                        0.5
                    };
                    (sc, sc, fx * (w - vb[2] * sc), fy * (h - vb[3] * sc))
                };
                let mut r = [x, y, x + w, y + h];
                if let Some(c) = clip {
                    r = [r[0].max(c[0]), r[1].max(c[1]), r[2].min(c[2]), r[3].min(c[3])];
                }
                if r[2] - r[0] <= 0.01 || r[3] - r[1] <= 0.01 {
                    return;
                }
                let ux = vb[0] + (r[0] - x - ox) / sx;
                let uy = vb[1] + (r[1] - y - oy) / sy;
                let view = [ux, uy, (r[2] - r[0]) / sx, (r[3] - r[1]) / sy];
                (r, view)
            }
            _ => ([x, y, x + w, y + h], [0., 0., w, h]),
        };
        let (rw, rh) = (rect[2] - rect[0], rect[3] - rect[1]);
        let (out_x, out_w, markup) = if rh > rw {
            let pad_x = (rh - rw) / 2.;
            let m = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{rh}\" height=\"{rh}\" viewBox=\"0 0 {rh} {rh}\"><svg x=\"{pad_x}\" y=\"0\" width=\"{rw}\" height=\"{rh}\" viewBox=\"{} {} {} {}\" preserveAspectRatio=\"none\">{body}</svg></svg>",
                view[0], view[1], view[2], view[3],
            );
            (rect[0] - pad_x, rh, m)
        } else {
            let m = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{rw}\" height=\"{rh}\" viewBox=\"{} {} {} {}\" preserveAspectRatio=\"none\">{body}</svg>",
                view[0], view[1], view[2], view[3],
            );
            (rect[0], rw, m)
        };
        items.push(Item::Svg {
            x: out_x,
            y: rect[1],
            w: out_w,
            h: rh,
            path: register_svg(markup),
            color: cx.color,
        });
    }

    fn vlist(&mut self, e: &El, cx: &Ctx) -> Bx {
        let rows: Vec<&El> = e.els().filter(|r| r.has("vlist-r")).collect();
        fn cell(r: &El, fs: f32) -> Option<(Option<f32>, &El)> {
            r.els().find(|c| c.has("vlist")).map(|c| (c.style("height").and_then(|v| len(v, fs, None)), c))
        }
        let mut out = Bx { lines: true, ..Default::default() };
        let Some((h, cell1)) = rows.first().and_then(|r| cell(r, cx.fs)) else { return out };
        out.h = h.unwrap_or(0.);
        out.d = rows.get(1).and_then(|r| cell(r, cx.fs)).and_then(|(d, _)| d).unwrap_or(0.);
        struct Entry {
            ml: f32,
            mr: f32,
            y: f32,
            cx: Ctx,
            b: Bx,
        }
        let lay = |eng: &mut Self, w: &El, wcx: &Ctx| -> (f32, Bx) {
            let mut flow = Bx::default();
            let mut pstrut = 0.;
            for k in &w.kids {
                match k {
                    N::El(c) if c.has("pstrut") => {
                        pstrut = c.style("height").and_then(|v| len(v, wcx.fs, None)).unwrap_or(0.);
                    }
                    N::El(c) => {
                        let b = eng.el(c, wcx, &w.class, true);
                        flow.append(b);
                    }
                    N::Text(t) => eng.text(t, wcx, &mut flow),
                }
            }
            (pstrut, flow)
        };
        let mut entries = vec![];
        let wrappers: Vec<&El> = cell1.els().collect();
        let box_bg = wrappers
            .iter()
            .flat_map(|w| w.els())
            .find_map(|c| c.style("background-color").and_then(css_color_raw))
            .filter(|c| c.a > 0.)
            .map(adapt_bg);
        for w in &wrappers {
            let mut wcx = cx.clone();
            if let Some(bg) = box_bg {
                wcx.bg = Some(bg);
                wcx.color = on_box_bg(wcx.color, bg);
            }
            self.apply(w, &cell1.class, &mut wcx);
            let fs = wcx.fs;
            let top = w.style("top").and_then(|v| len(v, fs, None)).unwrap_or(0.);
            let ml = w.style("margin-left").and_then(|v| len(v, fs, None)).unwrap_or(0.);
            let mr = w.style("margin-right").and_then(|v| len(v, fs, None)).unwrap_or(0.);
            let (pstrut, b) = lay(self, w, &wcx);
            entries.push(Entry { ml, mr, y: top + pstrut, cx: wcx, b });
        }
        let cell_w = entries.iter().fold(0f32, |a, en| a.max(en.ml + en.b.w + en.mr));
        for (en, w) in entries.iter_mut().zip(&wrappers) {
            if en.b.pct {
                let avail = w
                    .style("width")
                    .and_then(|v| len(v, en.cx.fs, Some(cell_w)))
                    .unwrap_or(cell_w - en.ml - en.mr)
                    .max(0.);
                en.cx.cb = Some(avail);
                en.b = lay(self, w, &en.cx).1;
            }
            let x = en.ml + en.cx.align * (cell_w - en.ml - en.mr - en.b.w);
            for mut it in std::mem::take(&mut en.b.items) {
                it.shift(x, en.y);
                out.items.push(it);
            }
        }
        out.w = cell_w;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        adapt_bg, adapt_fg, contrast_ratio, css_color_raw, is_block, is_display, len, on_box_bg,
        on_pixels, parse, sanitize_svg_path, snap, Math, CSS_COLORS, FONT_PX, INLINE_CLEARANCE,
    };
    #[cfg(target_os = "macos")]
    use super::{svg_asset, Ctx, El, Engine, Item};

    fn render_html(src: &str, display: bool) -> Option<String> { super::render_html(src, display) }

    #[test]
    fn block_detection() {
        for src in [
            "\\begin{align}a&=b\\end{align}",
            "\\begin{align*}a&=b\\end{align*}",
            "\\begin{equation}E=mc^2\\end{equation}",
            "\\begin{equation*}E=mc^2\\end{equation*}",
            "\\begin{gather}a=1\\\\b=2\\end{gather}",
            "\\begin{gather*}a=1\\\\b=2\\end{gather*}",
            "\\begin{alignat*}{2}a&=b&c&=d\\end{alignat*}",
            "\\begin\n{CD}A @>>> B\\end{CD}",
            "x\\tag{1}",
        ] {
            assert!(is_block(src), "{src}");
            assert!(render_html(src, is_block(src)).is_some(), "{src} failed to render");
        }
        assert!(!is_block("\\frac{a}{b}"));
        assert!(is_display("\\frac{a}{b}", true));
        assert!(!is_display("\\frac{a}{b}", false));
    }

    #[test]
    fn multiline_equations_are_display_math() {
        assert!(is_block("V &= I R \\\nQ_c &= 2I"));
    }

    #[test]
    fn css_color_table_and_parsing() {
        assert!(CSS_COLORS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(CSS_COLORS.len(), 148);
        assert_eq!(css_color_raw("transparent").unwrap().a, 0.);
        assert_eq!(css_color_raw("TRANSPARENT").unwrap().a, 0.);
        for name in ["darkgreen", "crimson", "dodgerblue", "rebeccapurple", "teal", "navy"] {
            assert!(css_color_raw(name).is_some(), "{name}");
        }
        assert!(css_color_raw("#f00").is_some());
        assert!(css_color_raw("#f008").is_some());
        assert!(css_color_raw("#2563eb").is_some());
        assert!(css_color_raw("#2563eb80").is_some());
        assert!(css_color_raw("rgb(200, 50, 50)").is_some());
        assert!(css_color_raw("rgba(10, 20, 30, 0.5)").is_some());
        assert!(css_color_raw("notacolor").is_none());
    }

    #[test]
    fn dark_colorbox_contrast_is_readable() {
        crate::theme::with_dark(true, || {
            let fg_default = gpui::Hsla::from(gpui::rgb(0xe6e6e6));
            for bg_name in ["yellow", "navy", "#dbeafe", "#fef9c3"] {
                let bg = adapt_bg(css_color_raw(bg_name).unwrap());
                let ink = on_box_bg(fg_default, bg);
                assert!(contrast_ratio(ink, bg) >= 4.5, "dark {bg_name}: {}", contrast_ratio(ink, bg));
            }
            let navy_bg = adapt_bg(css_color_raw("navy").unwrap());
            let white_fg = adapt_fg(css_color_raw("white").unwrap(), Some(navy_bg));
            assert!(contrast_ratio(white_fg, navy_bg) >= 4.5);
        });
        crate::theme::with_dark(false, || {
            let navy_bg = adapt_bg(css_color_raw("navy").unwrap());
            let white_fg = adapt_fg(css_color_raw("white").unwrap(), Some(navy_bg));
            assert!(contrast_ratio(white_fg, navy_bg) >= 10.);
            let yellow_bg = adapt_bg(css_color_raw("yellow").unwrap());
            let black_fg = on_box_bg(gpui::black(), yellow_bg);
            assert!(contrast_ratio(black_fg, yellow_bg) >= 10.);
        });
    }

    #[test]
    fn len_supports_calc_and_sanitize_fixes_paths() {
        assert!((len("calc(100% - 0.125em)", 16., Some(100.)).unwrap() - 98.).abs() < 1e-3);
        assert!((len("calc(100% + 0.5em)", 16., Some(100.)).unwrap() - 108.).abs() < 1e-3);
        assert_eq!(sanitize_svg_path("M319 602z\nMM319 602z"), "M319 602z\nM319 602z");
        assert_eq!(sanitize_svg_path("M702 80H40000040\nH742v100"), "M702 80H400000v40\nH742v100");
        assert_eq!(sanitize_svg_path("M702 80H400000v40\nH742v100"), "M702 80H400000v40\nH742v100");
    }

    #[test]
    fn inline_extents_preserve_clearance() {
        let m = Math { width: 40., ascent: 28., depth: 18., items: vec![], tag: None };
        let (base, [top, bottom]) = m.inline_extents(16., 1.);
        assert!((base - 6.).abs() < 1e-3);
        assert!((base - top - (28. + INLINE_CLEARANCE)).abs() < 1e-3);
        assert!((bottom - base - (18. + INLINE_CLEARANCE)).abs() < 1e-3);
    }

    #[test]
    fn katex_faces_carry_their_style_bits() {
        let be = |d: &[u8], o: usize| u16::from_be_bytes([d[o], d[o + 1]]) as usize;
        let table = |d: &[u8], tag: &[u8]| {
            (0..be(d, 4)).map(|i| 12 + 16 * i).find(|&o| &d[o..o + 4] == tag).map(|o| u32::from_be_bytes(d[o + 8..o + 12].try_into().unwrap()) as usize).unwrap()
        };
        let mut n = 0;
        for (p, d) in crate::assets::FILES.iter().filter(|(p, _)| p.starts_with("fonts/katex/") && p.ends_with(".ttf")) {
            let sub = p.rsplit('-').next().unwrap();
            let (it, bd) = (sub.contains("Italic"), sub.contains("Bold"));
            let (fs, ms) = (be(d, table(d, b"OS/2") + 62), be(d, table(d, b"head") + 44));
            assert_eq!((fs & 1 != 0, fs & 0x20 != 0, fs & 0x40 != 0), (it, bd, !it && !bd), "{p} fsSelection");
            assert_eq!((ms & 2 != 0, ms & 1 != 0), (it, bd), "{p} macStyle");
            n += 1;
        }
        assert_eq!(n, 20);
    }

    #[test]
    fn katex_html_parses() {
        let html = render_html("\\frac{a}{b}+\\sqrt{x}", false).unwrap();
        let root = parse(&html).unwrap();
        assert!(root.find("katex-html").is_some());
        assert!(root.find("frac-line").is_some());
        assert!(render_html("\\frac{a", false).is_none());
    }

    #[test]
    fn a_fraction_bar_is_always_on_a_pixel() {
        for src in ["\\frac{n}{2}", "\\frac{N}{2}", "\\frac{N^2}{2}", "\\frac{\\sqrt{N}}{2}", "\\frac{\\frac{N}{2}}{3}", "\\frac{A_1}{B}"] {
            let root = parse(&render_html(src, false).unwrap()).unwrap();
            let bar = root.find("frac-line").unwrap_or_else(|| panic!("{src}: no bar"));
            assert_eq!(bar.style("border-bottom-width"), Some("0.04em"), "{src}");
        }
        let h = snap(0.04 * FONT_PX);
        assert_eq!(h, 0.5);
        for scale in [1., 1.5, 2., 3.] {
            for i in 0..400 {
                let y = 30. + i as f32 / 97.;
                let (a, b) = on_pixels(y, h, scale);
                let (da, db) = (a * scale, b * scale);
                assert!((da - da.round()).abs() < 1e-3 && (db - db.round()).abs() < 1e-3, "{y} at {scale}x: {da}..{db}");
                assert!(db - da >= 0.999, "{y} at {scale}x: {da}..{db}");
                assert!((da - y * scale).abs() <= 0.5 + 1e-3, "{y} at {scale}x");
            }
        }
        let (a, b) = on_pixels(10.3, 7.4, 2.);
        assert!(((b - a) - 7.4).abs() <= 0.5);
    }

    #[cfg(target_os = "macos")]
    fn test_window_ts() -> gpui::WindowTextSystem {
        let ts = std::sync::Arc::new(gpui::TextSystem::new(std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new())));
        let fonts: Vec<_> = crate::assets::all()
            .filter(|(p, _)| p.starts_with("fonts/katex/") && p.ends_with(".ttf"))
            .map(|(_, b)| std::borrow::Cow::Borrowed(b))
            .collect();
        let _ = ts.add_fonts(fonts);
        gpui::WindowTextSystem::new(ts)
    }

    #[cfg(target_os = "macos")]
    fn layout_test(ts: &gpui::WindowTextSystem, src: &str, display: bool) -> Math {
        let html = render_html(src, display).unwrap_or_else(|| panic!("render_html failed: {src}"));
        let root = parse(&html).unwrap_or_else(|| panic!("parse failed: {src}"));
        let mut eng = Engine { ts, eqno: 0 };
        eng.root(&root, display, FONT_PX, gpui::black())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn stretchy_accents_and_cancel_emit_valid_svgs() {
        let ts = test_window_ts();
        let opts = resvg::usvg::Options::default();
        for src in [
            "\\widehat{A}",
            "\\widehat{ABC}",
            "\\widehat{ABCDEF}",
            "\\widetilde{x}",
            "\\widetilde{xyz}",
            "\\widecheck{AB}",
            "\\utilde{xy}",
            "\\cancel{x}",
            "\\cancel{x+y}",
            "\\bcancel{x+y}",
            "\\xcancel{x+y}",
        ] {
            let m = layout_test(&ts, src, false);
            let svgs: Vec<_> = m.items.iter().filter_map(|it| match it { Item::Svg { w, h, path, .. } => Some((*w, *h, path.clone())), _ => None }).collect();
            assert!(!svgs.is_empty(), "{src}: expected SVG item");
            for (w, h, path) in svgs {
                assert!(w > 0. && h > 0., "{src}: degenerate SVG {w}x{h}");
                let bytes = svg_asset(&path).expect("registered svg");
                let tree = resvg::usvg::Tree::from_data(&bytes, &opts).unwrap_or_else(|e| panic!("{src}: invalid svg: {e}"));
                assert!(!tree.root().children().is_empty(), "{src}: empty svg tree");
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn tall_delimiters_and_sqrt_tall_are_valid_and_symmetric() {
        let ts = test_window_ts();
        let opts = resvg::usvg::Options::default();
        for src in [
            "\\left|\\begin{matrix}1\\\\2\\\\3\\\\4\\\\5\\end{matrix}\\right|",
            "\\left\\|\\begin{matrix}1\\\\2\\\\3\\\\4\\\\5\\end{matrix}\\right\\|",
            "\\left\\lfloor\\begin{matrix}1\\\\2\\\\3\\\\4\\\\5\\end{matrix}\\right\\rfloor",
            "\\sqrt{\\begin{matrix}1\\\\2\\\\3\\\\4\\\\5\\end{matrix}}",
        ] {
            let m = layout_test(&ts, src, true);
            let svgs: Vec<_> = m.items.iter().filter_map(|it| match it { Item::Svg { w, h, path, .. } => Some((*w, *h, path.clone())), _ => None }).collect();
            assert!(!svgs.is_empty(), "{src}: expected SVG");
            for (w, h, path) in &svgs {
                assert!(*w >= *h - 1e-3, "{src}: tall SVG must use square outer canvas: {w}x{h}");
                let bytes = svg_asset(path).expect("registered svg");
                let text = std::str::from_utf8(&bytes).unwrap();
                assert!(!text.contains("MM"), "{src}: unsanitized MM in svg");
                assert!(!text.contains("H40000040"), "{src}: unsanitized sqrt_tall in svg");
                resvg::usvg::Tree::from_data(&bytes, &opts).unwrap_or_else(|e| panic!("{src}: usvg failed: {e}"));
            }
            if svgs.len() == 2 {
                assert!((svgs[0].1 - svgs[1].1).abs() < 1e-3, "{src}: left/right delimiter heights differ: {} vs {}", svgs[0].1, svgs[1].1);
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn phantom_newline_pmb_rule_and_font_isolation() {
        let ts = test_window_ts();
        let ab = layout_test(&ts, "ab", false);
        let ph = layout_test(&ts, "a\\phantom{XYZ}b", false);
        assert!(ph.width > ab.width + 10., "phantom width {} should exceed {}", ph.width, ab.width);
        let painted_text: Vec<&str> = ph.items.iter().filter_map(|it| match it { Item::Text { line, .. } => Some(line.text.as_ref()), _ => None }).collect();
        assert_eq!(painted_text, vec!["a", "b"], "phantom should not paint hidden glyphs");
        let ph_frac = layout_test(&ts, "a\\phantom{\\frac{1}{2}}b", false);
        assert_eq!(ph_frac.items.iter().filter(|it| matches!(it, Item::Rect { .. })).count(), 0, "phantom fraction should not paint bar");
        let text_count = |m: &Math| m.items.iter().filter(|it| matches!(it, Item::Text { .. })).count();

        let tight = layout_test(&ts, "a = 1 \\\\ b = 2", false);
        let gapped = layout_test(&ts, "a = 1 \\\\[2em] b = 2", false);
        assert!((gapped.ascent + gapped.depth) > (tight.ascent + tight.depth) + 1.5 * FONT_PX);

        let plain = layout_test(&ts, "\\alpha", false);
        let bolded = layout_test(&ts, "\\pmb{\\alpha}", false);
        assert_eq!(text_count(&bolded), text_count(&plain) * 2);

        let r = layout_test(&ts, "\\rule{1.5em}{0.2em}", false);
        let rects: Vec<_> = r.items.iter().filter_map(|it| match it { Item::Rect { h, .. } => Some(*h), _ => None }).collect();
        assert!(!rects.is_empty());
        let expected_h = snap(0.2 * FONT_PX);
        assert!(rects.iter().all(|&h| (h - expected_h).abs() < 1e-3), "rule rects {rects:?} != {expected_h}");

        let eng = Engine { ts: &ts, eqno: 0 };
        let make_el = |cls: &[&str]| El { name: "span".into(), class: cls.iter().map(|s| (*s).into()).collect(), style: vec![], attrs: vec![], kids: vec![] };
        let mut cx = Ctx { fs: FONT_PX, family: "KaTeX_Main", bold: true, italic: true, color: gpui::black(), bg: None, align: 0., cb: None };
        eng.apply(&make_el(&["delimsizing", "size2"]), &[], &mut cx);
        assert_eq!((cx.family, cx.bold, cx.italic), ("KaTeX_Size2", false, false));
        cx.bold = true;
        cx.italic = true;
        eng.apply(&make_el(&["op-symbol", "large-op"]), &[], &mut cx);
        assert_eq!((cx.family, cx.bold, cx.italic), ("KaTeX_Size2", false, false));
        cx.bold = true;
        cx.italic = true;
        eng.apply(&make_el(&["textmd", "textup"]), &[], &mut cx);
        assert_eq!((cx.bold, cx.italic), (false, false));
    }

    #[test]
    fn valid_accepts_display_environments() {
        assert!(super::valid(r"\begin{equation}E=mc^2\end{equation}"));
        assert!(super::valid(r"x\tag{1}"));
        assert!(super::valid(r"\frac{1}{2}"));
        assert!(!super::valid(r"\frac{1}{"));
    }
}
