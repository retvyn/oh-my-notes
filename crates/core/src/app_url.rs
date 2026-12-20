use crate::block_ref;

pub const SCHEME: &str = "ohmynotes";
pub const LEGACY_SCHEME: &str = "ohmynote";

pub fn is_scheme(s: &str) -> bool {
    s.eq_ignore_ascii_case(SCHEME) || s.eq_ignore_ascii_case(LEGACY_SCHEME)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Doc { top: Option<String>, doc: String, block: Option<String>, comment: Option<String>, element: Option<String> },
    Folder { top: String, folder: Option<String> },
    Trash,
    Sync { connect: Option<String> },
    Clip { url: String, mode: Option<crate::clipper::ClipMode>, title: Option<String>, folder: Option<String>, source_clipboard: bool },
    App,
}

fn is_id(s: &str) -> bool { !s.is_empty() && s.len() <= 200 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c)) }

fn is_element_id(s: &str) -> bool { !s.is_empty() && s.len() <= 200 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)) }

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub(crate) fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => { out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?); i += 3; }
            b'+' => { out.push(b' '); i += 1; }
            c => { out.push(c); i += 1; }
        }
    }
    String::from_utf8(out).ok()
}

impl Target {
    pub fn to_url(&self) -> String {
        let mut q: Vec<(&str, &str)> = vec![];
        match self {
            Target::Doc { top, doc, block, comment, element } => {
                if let Some(t) = top { q.push(("top", t)); }
                q.push(("doc", doc));
                if let Some(b) = block { q.push(("block", b)); }
                if let Some(c) = comment { q.push(("comment", c)); }
                if let Some(e) = element { q.push(("element", e)); }
            }
            Target::Folder { top, folder } => {
                q.push(("top", top));
                if let Some(f) = folder { q.push(("folder", f)); }
            }
            Target::Trash => q.push(("view", "trash")),
            Target::Sync { connect } => { q.push(("view", "sync")); if let Some(c) = connect { q.push(("connect", c)); } }
            Target::Clip { url, mode, title, folder, source_clipboard } => {
                q.push(("url", url));
                if let Some(m) = mode { q.push(("mode", m.as_str())); }
                if let Some(t) = title { q.push(("title", t)); }
                if let Some(f) = folder { q.push(("folder", f)); }
                if *source_clipboard { q.push(("source", "clipboard")); }
                return format!("{SCHEME}://clip?{}", q.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&"));
            }
            Target::App => return format!("{SCHEME}://open"),
        }
        format!("{SCHEME}://open?{}", q.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&"))
    }

    pub fn parse(url: &str) -> Result<Target, String> {
        let (scheme, rest) = url.split_once("://").ok_or("not a link")?;
        if !is_scheme(scheme) { return Err(format!("not a {SCHEME}:// link")); }
        let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
        let query = query.split_once('#').map_or(query, |(q, _)| q);
        let action = action.trim_end_matches('/');
        if action == "clip" {
            return parse_clip(url, query);
        }
        if url.len() > 2048 { return Err("the link is too long".into()); }
        if action != "open" { return Err(format!("unknown action {action:?}: links only open or clip things")); }
        if !rest.contains(['?', '#']) { return Ok(Target::App) }
        let (mut top, mut doc, mut block, mut folder, mut view, mut connect, mut comment, mut element) = (None, None, None, None, None, None, None, None);
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let v = decode(v).ok_or_else(|| format!("{k}: not a valid value"))?;
            let slot = match k { "top" => &mut top, "doc" => &mut doc, "block" => &mut block, "folder" => &mut folder, "view" => &mut view, "connect" => &mut connect, "comment" => &mut comment, "element" => &mut element, _ => return Err(format!("unknown parameter {k:?}")) };
            if slot.is_some() { return Err(format!("{k} given twice")); }
            *slot = Some(v);
        }
        for (k, v) in [("top", &top), ("doc", &doc), ("folder", &folder), ("comment", &comment)] {
            if let Some(v) = v && !is_id(v) { return Err(format!("{k}: {v:?} is not an id")); }
        }
        if let Some(e) = &element && !is_element_id(e) { return Err(format!("element: {e:?} is not an element id")); }
        if let Some(b) = &block && block_ref::parse(b).is_none() { return Err(format!("block: {b:?} is not a block ref (#3.1~k7f2)")); }
        if comment.is_some() && doc.is_none() { return Err("comment needs doc".into()); }
        let others = top.is_some() || doc.is_some() || block.is_some() || folder.is_some() || element.is_some();
        if view.as_deref() == Some("sync") {
            if others { return Err("view=sync takes nothing but connect".into()); }
            if let Some(c) = &connect && crate::remote::cloud::local::Connection::parse(c).is_none_or(|x| c.split_once("://").is_some_and(|(s, _)| is_scheme(s)) || x.base.is_empty()) { return Err("connect: not a connection link".into()); }
            return Ok(Target::Sync { connect });
        }
        if connect.is_some() { return Err("connect needs view=sync".into()); }
        if let Some(v) = view {
            if v != "trash" { return Err(format!("view: {v:?} is not a page a link opens")); }
            if others || comment.is_some() || element.is_some() { return Err("view=trash takes nothing else".into()); }
            return Ok(Target::Trash);
        }
        match (doc, folder) {
            (Some(_), Some(_)) => Err("a link opens a document or a folder, not both".into()),
            (Some(doc), None) => Ok(Target::Doc { top, doc, block, comment, element }),
            (None, _) if block.is_some() => Err("block needs doc".into()),
            (None, _) if element.is_some() => Err("element needs doc".into()),
            (None, folder) => Ok(Target::Folder { top: top.ok_or("nothing to open: give doc, folder or top")?, folder }),
        }
    }
}

fn parse_clip(full_url: &str, query: &str) -> Result<Target, String> {
    if full_url.len() > 4096 { return Err("the clip link is too long".into()); }
    let (mut url, mut mode, mut title, mut folder, mut source) = (None, None, None, None, None);
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = decode(v).ok_or_else(|| format!("{k}: not a valid value"))?;
        let slot = match k {
            "url" => &mut url,
            "mode" => &mut mode,
            "title" => &mut title,
            "folder" => &mut folder,
            "source" => &mut source,
            _ => return Err(format!("unknown clip parameter {k:?}")),
        };
        if slot.is_some() { return Err(format!("{k} given twice")); }
        *slot = Some(v);
    }
    let raw_url = url.ok_or("clip link needs url")?;
    if raw_url.len() > 2048 { return Err("url is too long".into()); }
    let parsed_url = crate::clipper::url::parse_http_url(&raw_url).map_err(|e| format!("url: {e}"))?.to_url();
    let mode = match mode {
        Some(m) => match m.as_str() {
            "article" => Some(crate::clipper::ClipMode::Article),
            "full" => Some(crate::clipper::ClipMode::FullPage),
            "bookmark" => Some(crate::clipper::ClipMode::Bookmark),
            _ => return Err(format!("mode: {m:?} is not article, full or bookmark")),
        },
        None => None,
    };
    if let Some(t) = &title && (t.trim().is_empty() || t.chars().count() > 200 || t.chars().any(char::is_control)) {
        return Err("title: invalid value".into());
    }
    if let Some(f) = &folder {
        let bad = f.trim().is_empty()
            || f.chars().count() > 200
            || f.chars().any(char::is_control)
            || f.starts_with(['/', '\\'])
            || f.split(['/', '\\']).any(|seg| seg == "..");
        if bad { return Err("folder: invalid value".into()); }
    }
    let source_clipboard = match source.as_deref() {
        None => false,
        Some("clipboard") => true,
        Some(other) => return Err(format!("source: {other:?} is not supported")),
    };
    Ok(Target::Clip { url: parsed_url, mode, title, folder, source_clipboard })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_round_trip() {
        for t in [
            Target::Doc { top: Some("6f1c0d2e-1b7a-4c1e-9f0a-2d3c4b5a6978".into()), doc: "a1b2c3d4-0000-4000-8000-123456789abc".into(), block: Some("#3.1~k7f2".into()), comment: None, element: None },
            Target::Doc { top: None, doc: "local:abc".into(), block: None, comment: None, element: None },
            Target::Doc { top: None, doc: "d".into(), block: None, comment: Some("c0a1b2c3d4e5f".into()), element: None },
            Target::Doc { top: None, doc: "d".into(), block: Some("#2~abcd".into()), comment: None, element: Some("Xk_9-aB".into()) },
            Target::Doc { top: None, doc: "d".into(), block: None, comment: None, element: Some("g1".into()) },
            Target::Folder { top: "0123456789abcdef".into(), folder: Some("f-1".into()) },
            Target::Folder { top: "k".into(), folder: None },
            Target::Trash,
            Target::Sync { connect: None },
            Target::Sync { connect: Some("https://sync.example.workers.dev/pair#qp_5k2m7q3x9w4z6v8t2r5n7p3c4d".into()) },
            Target::App,
        ] {
            let url = t.to_url();
            assert!(url.starts_with("ohmynotes://open?") || t == Target::App, "{url}");
            assert_eq!(Target::parse(&url), Ok(t), "{url}");
        }
        assert_eq!(Target::parse("ohmynotes://open/"), Ok(Target::App));
        assert_eq!(Target::parse("ohmynote://open/"), Ok(Target::App));
        assert_eq!(Target::parse("OhMyNotes://open/?doc=d&block=%232"), Ok(Target::Doc { top: None, doc: "d".into(), block: Some("#2".into()), comment: None, element: None }));
        assert_eq!(Target::parse("OhMyNote://open/?doc=d&block=%232"), Ok(Target::Doc { top: None, doc: "d".into(), block: Some("#2".into()), comment: None, element: None }));
    }

    #[test]
    fn anything_but_opening_is_refused() {
        for bad in [
            "ohmynotes://delete?doc=d", "ohmynotes://open?doc=d&run=x", "ohmynotes://open?doc=d&doc=e", "ohmynotes://open?doc=..%2F..%2Fetc", "ohmynotes://open?doc=a%20b",
            "ohmynotes://open?doc=d&block=rm%20-rf", "ohmynotes://open?doc=d&block=%230", "ohmynotes://open?doc=d&block=%231~toolong", "ohmynotes://open?block=%231",
            "ohmynotes://open?doc=d&folder=f", "ohmynotes://open?", "ohmynotes://open?doc=%ZZ", "ohmynotes://open?view=settings", "ohmynotes://open?view=trash&doc=d", "ohmynotes://open?doc=%E4",
            "ohmynotes://open?view=sync&connect=nope", "ohmynotes://open?connect=https%3A%2F%2Fa.b%2Fpair%23qp_5k2m7q3x9w4z6v8t2r5n7p3c", "ohmynotes://open?view=sync&doc=d",
            "ohmynotes://open?view=sync&connect=ohmynotes%3A%2F%2Fopen%3Fview%3Dsync", "ohmynotes://open?view=sync&connect=ohmynote%3A%2F%2Fopen%3Fview%3Dsync", "http://open?doc=d", "file:///tmp/a.md", "ohmynotes:open?doc=d",
            "ohmynotes://open?element=x", "ohmynotes://open?doc=d&element=a%20b", "ohmynotes://open?doc=d&element=", "ohmynotes://open?view=trash&element=x",
        ] { assert!(Target::parse(bad).is_err(), "{bad}"); }
        assert!(Target::parse(&format!("ohmynotes://open?doc={}", "a".repeat(3000))).is_err());
    }

    #[test]
    fn clip_links_round_trip_and_reject_invalid() {
        use crate::clipper::ClipMode;
        for t in [
            Target::Clip { url: "https://example.com/posts/1?a=b#sec".into(), mode: None, title: None, folder: None, source_clipboard: false },
            Target::Clip { url: "https://example.com/page".into(), mode: Some(ClipMode::Article), title: Some("My Post".into()), folder: Some("Reading/Tech".into()), source_clipboard: false },
            Target::Clip { url: "https://example.com/sel".into(), mode: Some(ClipMode::FullPage), title: None, folder: None, source_clipboard: true },
            Target::Clip { url: "http://example.com/bm".into(), mode: Some(ClipMode::Bookmark), title: Some("书签".into()), folder: None, source_clipboard: false },
        ] {
            let link = t.to_url();
            assert!(link.starts_with("ohmynotes://clip?"), "{link}");
            assert_eq!(Target::parse(&link), Ok(t), "{link}");
        }
        assert_eq!(
            Target::parse("ohmynote://clip/?url=https%3A%2F%2Fexample.com%2Fa&mode=bookmark"),
            Ok(Target::Clip { url: "https://example.com/a".into(), mode: Some(ClipMode::Bookmark), title: None, folder: None, source_clipboard: false })
        );
        for bad in [
            "ohmynotes://clip",
            "ohmynotes://clip?",
            "ohmynotes://clip?url=file%3A%2F%2F%2Fetc%2Fpasswd",
            "ohmynotes://clip?url=javascript%3Aalert(1)",
            "ohmynotes://clip?url=https%3A%2F%2Fuser%3Apass%40example.com%2F",
            "ohmynotes://clip?url=https%3A%2F%2Fexample.com%2F&mode=pdf",
            "ohmynotes://clip?url=https%3A%2F%2Fexample.com%2F&source=file",
            "ohmynotes://clip?url=https%3A%2F%2Fexample.com%2F&folder=..%2Fetc",
            "ohmynotes://clip?url=https%3A%2F%2Fexample.com%2F&run=1",
            "ohmynotes://clip?url=https%3A%2F%2Fexample.com%2F&url=https%3A%2F%2Fb.com%2F",
        ] {
            assert!(Target::parse(bad).is_err(), "{bad}");
        }
        assert!(Target::parse(&format!("ohmynotes://clip?url=https%3A%2F%2Fexample.com%2F{}", "a".repeat(4200))).is_err());
    }
}
