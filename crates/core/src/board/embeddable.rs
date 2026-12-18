use super::actions::ActionResult;
use super::app_state::AppState;
use super::consts::font_family;
use super::history::CaptureUpdateAction;
use super::mutate::new_element_with;
use super::new_element::{ElementOpts, new_embeddable_element};
use super::text_measure::{Font, Measure, get_line_height, measure_text};
use super::text_wrapping::wrap_text;
use super::types::{Element, ElementType, Roundness, roundness};
use super::utils::normalize_link;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Url { pub scheme: String, pub hostname: String, pub pathname: String, pub query: String }

impl Url {
    pub fn parse(s: &str) -> Option<Url> {
        let s: String = s.trim().chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
        let colon = s.find(':')?;
        let scheme = &s[..colon];
        let mut cs = scheme.chars();
        if !cs.next().is_some_and(|c| c.is_ascii_alphabetic()) || !cs.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) { return None; }
        let scheme = scheme.to_ascii_lowercase();
        let rest = s[colon + 1..].split('#').next().unwrap_or("");
        let special = matches!(scheme.as_str(), "http" | "https" | "ftp" | "ws" | "wss" | "file");
        let (authority, tail) = match rest.strip_prefix("//").or_else(|| if special { Some(rest.trim_start_matches(['/', '\\'])) } else { None }) {
            Some(r) => { let end = r.find(['/', '?', '\\']).unwrap_or(r.len()); (Some(&r[..end]), &r[end..]) }
            None => (None, rest),
        };
        let hostname = authority.map(|a| {
            let a = a.rsplit('@').next().unwrap_or("");
            let host = if a.starts_with('[') { a.split_inclusive(']').next().unwrap_or(a) } else { a.split(':').next().unwrap_or(a) };
            host.to_lowercase()
        }).unwrap_or_default();
        if special && scheme != "file" && hostname.is_empty() { return None; }
        let (path, query) = match tail.split_once('?') { Some((p, q)) => (p, q), None => (tail, "") };
        let pathname = if path.is_empty() && special { "/".to_string() } else { path.replace('\\', "/") };
        Some(Url { scheme, hostname, pathname, query: query.to_string() })
    }

    pub fn param(&self, name: &str) -> Option<String> {
        self.query.split('&').filter(|kv| !kv.is_empty()).find_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (form_decode(k) == name).then(|| form_decode(v))
        })
    }
}

fn form_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() => {
                let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
                out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { out.push(b as char); } else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

macro_rules! re { ($name:ident, $re:expr) => { static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap()); }; }
re!(RE_YOUTUBE, r"^(?:http(?:s)?://)?(?:www\.)?youtu(?:be\.com|\.be)/(embed/|watch\?v=|shorts/|live/|playlist\?list=|embed/videoseries\?list=)?([a-zA-Z0-9_-]+)");
re!(RE_VIMEO, r"^(?:http(?:s)?://)?(?:(?:w){3}\.)?(?:player\.)?vimeo\.com/(?:video/)?([^?\s]+)(?:\?.*)?$");
re!(RE_FIGMA, r"^https://(?:www\.)?figma\.com");
re!(RE_GH_GIST, r"^https://gist\.github\.com/([0-9A-Za-z_-]+)/([0-9A-Za-z_-]+)");
re!(RE_GH_GIST_EMBED, r#"(?i)^<script[\s\S]*?\ssrc=["'](https://gist\.github\.com/.*?)\.js["']"#);
re!(RE_MSFORMS, r"^(?:https?://)?forms\.microsoft\.com/");
re!(RE_TWITTER, r"(?:https?://)?(?:(?:w){3}\.)?(?:twitter|x)\.com/[^/]+/status/([0-9]+)");
re!(RE_TWITTER_EMBED, r#"(?i)^<blockquote[\s\S]*?\shref=["'](https?://(?:twitter|x)\.com/[^"']*)"#);
re!(RE_VALTOWN, r"^https://(?:www\.)?val\.town/(v|embed)/[a-zA-Z_$][0-9a-zA-Z_$]+\.[a-zA-Z_$][0-9a-zA-Z_$]+");
re!(RE_GENERIC_EMBED, r#"(?i)^<(?:iframe|blockquote)[\s\S]*?\s(?:src|href)=["']([^"']*)["'][\s\S]*?>$"#);
re!(RE_GIPHY, r"giphy.com/(?:clips|embed|gifs)/[a-zA-Z0-9]*?-?([a-zA-Z0-9]+)(?:[^a-zA-Z0-9]|$)");
re!(RE_REDDIT, r"^(?:http(?:s)?://)?(?:www\.)?reddit\.com/r/([a-zA-Z0-9_]+)/comments/([a-zA-Z0-9_]+)/([a-zA-Z0-9_]+)/?(?:\?[^#\s]*)?(?:#[^\s]*)?$");
re!(RE_REDDIT_EMBED, r#"(?i)^<blockquote[\s\S]*?\shref=["'](https?://(?:www\.)?reddit\.com/[^"']*)"#);
re!(RE_INSTAGRAM, r"^(?:https?://)?(?:www\.)?instagram\.com/(?:[0-9A-Za-z_.]+/)?(p|reels?|tv)/([0-9A-Za-z_-]+)");
re!(RE_HTTP_URL, r"^(http|https)://[^\s/$.?#].[^\s]*$");

pub fn parse_youtube_like_timestamp(url: &str) -> u64 {
    static RE_T: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[?&#](?:t|start)=([^&#\s]+)").unwrap());
    static RE_HMS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:([0-9]+)h)?(?:([0-9]+)m)?(?:([0-9]+)s)?$").unwrap());
    let full = if url.starts_with("http") { url.to_string() } else { format!("https://{url}") };
    let t = match Url::parse(&full) {
        Some(u) => u.param("t").filter(|s| !s.is_empty()).or_else(|| u.param("start")),
        None => RE_T.captures(url).map(|c| c[1].to_string()),
    };
    let Some(t) = t.filter(|s| !s.is_empty()) else { return 0 };
    if t.bytes().all(|b| b.is_ascii_digit()) { return t.parse().unwrap_or(0); }
    let Some(c) = RE_HMS.captures(&t) else { return 0 };
    let n = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<u64>().ok()).unwrap_or(0);
    n(1) * 3600 + n(2) * 60 + n(3)
}

fn parse_google_drive_video_link(url: &str) -> Option<(String, Option<String>, Option<u64>)> {
    let full = if url.starts_with("http") { url.to_string() } else { format!("https://{url}") };
    let u = Url::parse(&full)?;
    if u.hostname.strip_prefix("www.").unwrap_or(&u.hostname) != "drive.google.com" { return None; }
    let id_ok = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let file_id = if let Some(rest) = u.pathname.strip_prefix("/file/d/") && let Some(id) = rest.split('/').next().filter(|s| !s.is_empty()) {
        Some(id.to_string())
    } else if u.pathname == "/open" || u.pathname == "/uc" { u.param("id") } else { None };
    let file_id = file_id.filter(|f| id_ok(f))?;
    let resource_key = u.param("resourcekey").filter(|k| id_ok(k));
    let ts = parse_youtube_like_timestamp(&full);
    Some((file_id, resource_key, (ts > 0).then_some(ts)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedType { Video, Generic, Document }

#[derive(Clone, Debug, PartialEq)]
pub struct EmbedLink { pub link: Option<String>, pub intrinsic_size: (f64, f64), pub ty: EmbedType, pub allow_same_origin: bool, pub error: bool }

const ALLOWED_DOMAINS: [&str; 17] = ["youtube.com", "youtu.be", "vimeo.com", "player.vimeo.com", "drive.google.com", "figma.com", "link.excalidraw.com",
    "gist.github.com", "twitter.com", "x.com", "*.simplepdf.eu", "stackblitz.com", "val.town", "giphy.com", "reddit.com", "forms.microsoft.com", "instagram.com"];
const ALLOW_SAME_ORIGIN: [&str; 13] = ["youtube.com", "youtu.be", "vimeo.com", "player.vimeo.com", "drive.google.com", "figma.com", "twitter.com", "x.com",
    "*.simplepdf.eu", "stackblitz.com", "reddit.com", "forms.microsoft.com", "instagram.com"];

pub fn match_allowed_hostname(url: &str) -> Option<String> {
    let u = Url::parse(url)?;
    let bare = u.hostname.strip_prefix("www.").unwrap_or(&u.hostname).to_string();
    if ALLOWED_DOMAINS.contains(&bare.as_str()) { return Some(bare); }
    let wild = match bare.split_once('.') { Some((_, rest)) => format!("*.{rest}"), None => "*".into() };
    ALLOWED_DOMAINS.contains(&wild.as_str()).then_some(wild)
}

pub fn get_embed_link(link: Option<&str>) -> Option<EmbedLink> {
    let link = link.filter(|l| !l.is_empty())?;
    let original = link;
    let allow_same_origin = match_allowed_hostname(link).is_some_and(|h| ALLOW_SAME_ORIGIN.contains(&h.as_str()));
    let ok = |link: String, size: (f64, f64), ty: EmbedType| Some(EmbedLink { link: Some(link), intrinsic_size: size, ty, allow_same_origin, error: false });
    if let Some(c) = RE_YOUTUBE.captures(link) && let Some(id) = c.get(2) {
        let start = parse_youtube_like_timestamp(original);
        let time = if start > 0 { format!("&start={start}") } else { String::new() };
        let portrait = link.contains("shorts");
        let id = id.as_str();
        let l = match c.get(1).map(|m| m.as_str()) {
            Some("playlist?list=" | "embed/videoseries?list=") => format!("https://www.youtube.com/embed/videoseries?list={id}&enablejsapi=1{time}"),
            _ => format!("https://www.youtube.com/embed/{id}?enablejsapi=1{time}"),
        };
        return ok(l, if portrait { (315., 560.) } else { (560., 315.) }, EmbedType::Video);
    }
    if let Some(c) = RE_VIMEO.captures(link) && let Some(t) = c.get(1) {
        let t = t.as_str();
        let error = !t.bytes().all(|b| b.is_ascii_digit());
        return Some(EmbedLink { link: Some(format!("https://player.vimeo.com/video/{t}?api=1")), intrinsic_size: (560., 315.), ty: EmbedType::Video, allow_same_origin, error });
    }
    if let Some((id, key, ts)) = parse_google_drive_video_link(link) {
        let mut q = vec![];
        if let Some(k) = key { q.push(format!("resourcekey={}", encode_uri_component(&k))); }
        if let Some(t) = ts { q.push(format!("t={t}")); }
        let search = q.join("&");
        return ok(format!("https://drive.google.com/file/d/{id}/preview{}", if search.is_empty() { String::new() } else { format!("?{search}") }), (560., 315.), EmbedType::Video);
    }
    if RE_FIGMA.is_match(link) {
        return ok(format!("https://www.figma.com/embed?embed_host=share&url={}", encode_uri_component(link)), (550., 550.), EmbedType::Generic);
    }
    if let Some(c) = RE_INSTAGRAM.captures(link) {
        let kind = if &c[1] == "reels" { "reel" } else { &c[1] };
        return ok(format!("https://www.instagram.com/{kind}/{}/embed/", &c[2]), (400., 720.), EmbedType::Generic);
    }
    if let Some(c) = RE_VALTOWN.captures(link) {
        let whole = c.get(0).map_or("", |m| m.as_str());
        let l = if &c[1] == "embed" { whole.to_string() } else { whole.replacen("/v", "/embed", 1) };
        return ok(l, (560., 840.), EmbedType::Generic);
    }
    let mut link = link.to_string();
    if RE_MSFORMS.is_match(&link) && !link.contains("embed=true") { link.push_str(if link.contains('?') { "&embed=true" } else { "?embed=true" }); }
    let document = |size| Some(EmbedLink { link: None, intrinsic_size: size, ty: EmbedType::Document, allow_same_origin, error: false });
    if RE_TWITTER.is_match(&link) { return document((480., 480.)); }
    if RE_REDDIT.is_match(&link) { return document((480., 480.)); }
    if RE_GH_GIST.is_match(&link) { return document((550., 720.)); }
    ok(link, (560., 840.), EmbedType::Generic)
}

pub fn maybe_parse_embed_src(s: &str) -> String {
    for re in [&*RE_TWITTER_EMBED, &*RE_REDDIT_EMBED, &*RE_GH_GIST_EMBED] {
        if let Some(c) = re.captures(s) { return c[1].to_string(); }
    }
    if let Some(c) = RE_GIPHY.captures(s) { return format!("https://giphy.com/embed/{}", &c[1]); }
    if let Some(c) = RE_GENERIC_EMBED.captures(s) { return c[1].to_string(); }
    s.to_string()
}

pub fn embeddable_url_validator(url: Option<&str>) -> bool {
    url.filter(|u| !u.is_empty()).is_some_and(|u| match_allowed_hostname(u).is_some())
}

pub fn embeddable_urls_from_paste(text: &str, plain: bool) -> Vec<String> {
    static RE_SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^<script\b[^>]*>\s*</script\b[^>]*>\s*$").unwrap());
    if plain { return vec![]; }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').map(str::trim).filter(|s| !s.is_empty())
        .filter(|s| !RE_SCRIPT.is_match(s) || maybe_parse_embed_src(s) != *s).collect();
    let urls: Vec<String> = lines.iter().map(|s| maybe_parse_embed_src(s))
        .filter(|s| embeddable_url_validator(Some(s)) && (RE_HTTP_URL.is_match(s) || get_embed_link(Some(s)).is_some_and(|l| l.ty == EmbedType::Video))).collect();
    if !urls.is_empty() && urls.len() == lines.len() { urls } else { vec![] }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedToast {
    UnableToEmbed,
    UnrecognizedLinkFormat,
}

pub fn new_embeddable_for_link(link: &str, x: f64, y: f64, a: &AppState) -> Option<(Element, bool)> {
    let e = get_embed_link(Some(link))?;
    let o = ElementOpts {
        stroke_color: "transparent".into(), background_color: "transparent".into(), fill_style: a.current_item_fill_style,
        stroke_width: a.current_item_stroke_width(false), stroke_style: a.current_item_stroke_style, roughness: a.current_item_roughness,
        roundness: current_roundness(a), opacity: a.current_item_opacity, width: e.intrinsic_size.0, height: e.intrinsic_size.1,
        link: Some(link.to_string()), ..ElementOpts::at(x, y)
    };
    Some((new_embeddable_element(o), e.error))
}

fn current_roundness(a: &AppState) -> Option<Roundness> {
    (a.current_item_roundness == super::app_state::StrokeRoundness::Round)
        .then(|| Roundness { kind: if ElementType::Embeddable.uses_adaptive_radius() { roundness::ADAPTIVE_RADIUS } else { roundness::PROPORTIONAL_RADIUS }, value: None })
}

pub fn action_set_embed_link(elements: &[Element], a: &AppState, element_id: &str, raw: &str) -> (ActionResult, Option<EmbedToast>) {
    let link = Some(normalize_link(raw)).filter(|l| !l.is_empty());
    let mut toast = None;
    let next = elements.iter().map(|e| {
        if e.id != element_id { return e.clone(); }
        let Some(link) = link.clone() else { return new_element_with(e, |n| n.link = None, false) };
        if !embeddable_url_validator(Some(&link)) {
            toast = Some(EmbedToast::UnableToEmbed);
            return new_element_with(e, |n| n.link = Some(link.clone()), false);
        }
        let embed = get_embed_link(Some(&link));
        if embed.as_ref().is_some_and(|l| l.error) { toast = Some(EmbedToast::UnrecognizedLinkFormat); }
        let ar = embed.as_ref().map_or(1., |l| l.intrinsic_size.0 / l.intrinsic_size.1);
        let video = embed.as_ref().is_some_and(|l| l.ty == EmbedType::Video);
        let (w, h) = (e.width, e.height);
        let (nw, nh) = if video { if w > h { (w, w / ar) } else { (h * ar, h) } } else { (w, h) };
        new_element_with(e, |n| { n.link = Some(link.clone()); n.width = nw; n.height = nh; }, false)
    }).collect();
    (ActionResult::new(Some(next), Some(a.clone()), CaptureUpdateAction::Immediately), toast)
}

pub fn placeholder_label(e: &Element, m: &dyn Measure) -> (String, f64, f64, [f64; 4]) {
    let text = if e.is_iframe() { "IFrame element".to_string() } else { e.link.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| "Empty Web-Embed".into()) };
    let len = text.encode_utf16().count() as f64;
    let font_size = (e.width / 2.).min(e.width / len).max(e.width / 30.);
    let ff = font_family::HELVETICA;
    let font = Font::new(font_size, ff);
    let wrapped = wrap_text(m, &text, font, e.width - 20.);
    let lh = get_line_height(ff);
    let size = measure_text(m, &wrapped, font, lh);
    (wrapped, font_size, lh, [e.width / 2. - size.width / 2., e.height / 2. - size.height / 2., size.width, size.height])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardIcon { Video, Page }

pub fn card_text(e: &Element) -> (String, Option<String>, CardIcon) {
    if e.is_iframe() { return ("IFrame element".into(), None, CardIcon::Page); }
    let link = e.link.clone().unwrap_or_default();
    let host = match_allowed_hostname(&link).or_else(|| Url::parse(&link).map(|u| u.hostname)).unwrap_or_default();
    let host = host.trim_start_matches("www.");
    let title = match host {
        "youtube.com" | "youtu.be" => "YouTube",
        "vimeo.com" | "player.vimeo.com" => "Vimeo",
        "drive.google.com" => "Google Drive",
        "figma.com" => "Figma",
        "link.excalidraw.com" => "Excalidraw",
        "gist.github.com" => "GitHub Gist",
        "twitter.com" | "x.com" => "X",
        "*.simplepdf.eu" => "SimplePDF",
        "stackblitz.com" => "StackBlitz",
        "val.town" => "Val Town",
        "giphy.com" => "GIPHY",
        "reddit.com" => "Reddit",
        "forms.microsoft.com" => "Microsoft Forms",
        "instagram.com" => "Instagram",
        h => h,
    }.to_string();
    let shown = link.split_once("://").map_or(link.as_str(), |(_, r)| r).trim_start_matches("www.").trim_end_matches('/').to_string();
    let icon = if get_embed_link(Some(&link)).is_some_and(|l| l.ty == EmbedType::Video) { CardIcon::Video } else { CardIcon::Page };
    (title, (!shown.is_empty()).then_some(shown), icon)
}

pub fn shows_card(e: &Element) -> bool { e.is_iframe() || e.is_embeddable() && embeddable_url_validator(e.link.as_deref()) }

pub fn is_iframe_like_element_center(e: &Element, [x, y]: [f64; 2]) -> bool {
    x >= e.x + e.width / 3. && x <= e.x + 2. * e.width / 3. && y >= e.y + e.height / 3. && y <= e.y + 2. * e.height / 3.
}

pub fn link_to_open(e: &Element) -> Option<String> {
    (e.is_embeddable() && shows_card(e)).then(|| e.link.clone()).flatten().map(|l| normalize_link(&l)).filter(|l| !l.is_empty() && l != "about:blank")
}
