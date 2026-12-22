#[cfg(target_os = "macos")]
use super::native::ns_string;
#[cfg(target_os = "macos")]
use core_graphics::geometry::CGRect;
#[cfg(target_os = "macos")]
use objc::{class, msg_send, runtime::Object, sel, sel_impl};

#[derive(Default)]
pub(super) struct Anchors {
    text: String,
    links: Vec<(std::ops::Range<usize>, String)>,
}

impl Anchors {
    pub fn read(html: &str) -> Self {
        let mut a = Self::default();
        if !html.contains("<a") && !html.contains("<A") {
            return a;
        }
        a.parse(html);
        a
    }

    fn parse(&mut self, html: &str) {
        let bytes = html.as_bytes();
        let mut i = 0;
        let mut skip_tag: Option<&'static str> = None;
        let mut a_stack: Vec<(usize, Option<String>)> = Vec::new();

        while i < bytes.len() {
            if bytes[i] == b'<' {
                if html[i..].starts_with("<!--") {
                    i = html[i + 4..].find("-->").map_or(bytes.len(), |n| i + 4 + n + 3);
                    continue;
                }
                let Some(rel_end) = find_tag_end(bytes, i + 1) else { break };
                let end = i + 1 + rel_end;
                let inner = html[i + 1..end].trim();
                i = end + 1;
                if inner.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
                    continue;
                }
                let closing = inner.starts_with('/');
                let rest = if closing { inner[1..].trim_start() } else { inner };
                let self_closing = !closing && rest.ends_with('/');
                let rest = if self_closing { rest[..rest.len() - 1].trim_end() } else { rest };
                let name_end = rest.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(rest.len());
                let tag = &rest[..name_end];
                let attrs = &rest[name_end..];

                if let Some(skip) = skip_tag {
                    if closing && tag.eq_ignore_ascii_case(skip) {
                        skip_tag = None;
                    }
                    continue;
                }

                if closing {
                    if tag.eq_ignore_ascii_case("a")
                        && let Some((start, url)) = a_stack.pop()
                        && let Some(url) = url
                        && self.text.len() > start
                    {
                        self.links.push((start..self.text.len(), url));
                    }
                    continue;
                }

                if let Some(skip) = skip_element(tag) {
                    if !self_closing {
                        skip_tag = Some(skip);
                    }
                    continue;
                }

                if tag.eq_ignore_ascii_case("a") && !self_closing {
                    let href = extract_attr(attrs, "href")
                        .map(|raw| unescape_html(&raw))
                        .filter(|u| crate::paste::link_ok(u));
                    a_stack.push((self.text.len(), href));
                }
            } else {
                let next_lt = html[i..].find('<').map_or(bytes.len(), |n| i + n);
                if skip_tag.is_none() {
                    let text = unescape_html(&html[i..next_lt]);
                    self.text.extend(text.chars().filter(|c| !c.is_whitespace()));
                }
                i = next_lt;
            }
        }
    }
}

fn skip_element(tag: &str) -> Option<&'static str> {
    if tag.eq_ignore_ascii_case("head") { Some("head") }
    else if tag.eq_ignore_ascii_case("style") { Some("style") }
    else if tag.eq_ignore_ascii_case("script") { Some("script") }
    else if tag.eq_ignore_ascii_case("svg") { Some("svg") }
    else { None }
}

fn find_tag_end(bytes: &[u8], mut i: usize) -> Option<usize> {
    let start = i;
    let mut quote: u8 = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote { quote = 0; }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i - start);
        }
        i += 1;
    }
    None
}

fn extract_attr(attrs: &str, wanted: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() { break }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' { i += 1; }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() { break }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            i += 1;
            let vs = i;
            while i < bytes.len() && bytes[i] != q { i += 1; }
            let v = &attrs[vs..i];
            if i < bytes.len() { i += 1; }
            v
        } else {
            let vs = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() { i += 1; }
            &attrs[vs..i]
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(val.to_string());
        }
    }
    None
}

fn unescape_html(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';').filter(|&n| n <= 12) {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{00a0}'),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(target_os = "macos")]
#[repr(C)]
struct Range { location: usize, length: usize }

#[cfg(target_os = "macos")]
unsafe impl objc::Encode for Range {
    fn encode() -> objc::Encoding { unsafe { objc::Encoding::from_str("{_NSRange=QQ}") } }
}

#[cfg(target_os = "macos")]
pub(super) type Links = Vec<Vec<(CGRect, *mut Object)>>;

#[cfg(target_os = "macos")]
pub(super) unsafe fn link(note: *mut Object) -> *mut Object {
    unsafe {
        let url: *mut Object = msg_send![note, URL];
        if !url.is_null() { return url }
        let action: *mut Object = msg_send![note, action];
        if action.is_null() { return std::ptr::null_mut() }
        let is_url: objc::runtime::BOOL = msg_send![action, isKindOfClass: class!(PDFActionURL)];
        if is_url != objc::runtime::NO {
            return msg_send![action, URL]
        }
        std::ptr::null_mut()
    }
}

#[cfg(target_os = "macos")]
pub(super) unsafe fn missing(doc: *mut Object, pages: usize, a: &Anchors) -> Links {
    let mut out = vec![vec![]; pages];
    if a.links.is_empty() { return out }
    unsafe {
        let mut text = String::new();
        let mut positions = Vec::new();
        let mut existing = vec![vec![]; pages];
        for (i, rects) in existing.iter_mut().enumerate() {
            let page: *mut Object = msg_send![doc, pageAtIndex: i];
            let notes: *mut Object = msg_send![page, annotations];
            let n: usize = msg_send![notes, count];
            for j in 0..n {
                let note: *mut Object = msg_send![notes, objectAtIndex: j];
                let bounds: CGRect = msg_send![note, bounds];
                rects.push(bounds);
            }
            let string: *mut Object = msg_send![page, string];
            if string.is_null() { continue }
            let ptr: *const std::ffi::c_char = msg_send![string, UTF8String];
            if ptr.is_null() { continue }
            let mut offset = 0;
            for c in std::ffi::CStr::from_ptr(ptr).to_string_lossy().chars() {
                if !c.is_whitespace() {
                    positions.push((text.len(), i, offset, offset + c.len_utf16()));
                    text.push(c);
                }
                offset += c.len_utf16();
            }
        }
        let aligned = text == a.text;
        let mut cursor = 0usize;
        for (range, href) in &a.links {
            let label = &a.text[range.clone()];
            if label.is_empty() { continue }
            let start = if aligned {
                range.start
            } else if let Some(rel) = text[cursor..].find(label) {
                let pos = cursor + rel;
                cursor = pos + label.len();
                pos
            } else {
                continue
            };
            let encoded = percent_encode_href(href);
            let url: *mut Object = msg_send![class!(NSURL), URLWithString: ns_string(&encoded)];
            if url.is_null() { continue }
            let first = positions.partition_point(|p| p.0 < start);
            let end = positions.partition_point(|p| p.0 < start + label.len());
            for part in positions[first..end].chunk_by(|a, b| a.1 == b.1) {
                let (_, i, location, _) = part[0];
                let length = part[part.len() - 1].3 - location;
                let page: *mut Object = msg_send![doc, pageAtIndex: i];
                let selection: *mut Object = msg_send![page, selectionForRange: Range { location, length }];
                if selection.is_null() { continue }
                let lines: *mut Object = msg_send![selection, selectionsByLine];
                let count: usize = msg_send![lines, count];
                for j in 0..count {
                    let line: *mut Object = msg_send![lines, objectAtIndex: j];
                    let r: CGRect = msg_send![line, boundsForPage: page];
                    if r.size.width > 0. && r.size.height > 0. && !existing[i].iter().any(|other| other.is_intersects(&r)) {
                        out[i].push((r, url));
                    }
                }
            }
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn percent_encode_href(href: &str) -> String {
    let mut out = String::with_capacity(href.len());
    for &b in href.as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~' | b':' | b'/' | b'?' | b'#' | b'[' | b']' | b'@' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b'%');
        if keep {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

#[cfg(target_os = "macos")]
pub(super) unsafe fn save(doc: *mut Object, missing: &Links, destination: *mut Object) -> bool {
    unsafe extern "C" { static PDFAnnotationSubtypeLink: *mut Object; }
    unsafe {
        let border: *mut Object = msg_send![class!(PDFBorder), new];
        let _: () = msg_send![border, autorelease];
        let _: () = msg_send![border, setLineWidth: 0f64];
        for (i, links) in missing.iter().enumerate() {
            let page: *mut Object = msg_send![doc, pageAtIndex: i];
            for &(at, url) in links {
                let note: *mut Object = msg_send![class!(PDFAnnotation), alloc];
                let note: *mut Object = msg_send![note, initWithBounds: at forType: PDFAnnotationSubtypeLink withProperties: std::ptr::null_mut::<Object>()];
                if note.is_null() { return false }
                let _: () = msg_send![note, setURL: url];
                let _: () = msg_send![note, setBorder: border];
                let _: () = msg_send![page, addAnnotation: note];
                let _: () = msg_send![note, release];
            }
        }
        let ok: objc::runtime::BOOL = msg_send![doc, writeToURL: destination];
        ok != objc::runtime::NO
    }
}

#[cfg(test)]
mod tests {
    use super::Anchors;

    #[test]
    fn anchors_extracts_valid_links_unescapes_and_skips_head_style_svg() {
        let html = r#"<!DOCTYPE html><html><head><title>Ignored</title><style>a { color: blue; }</style></head>
            <body>
                <svg><a href="https://svg.invalid">skip</a></svg>
                <p>Hello <a href="https://example.com/a?x=1&amp;y=2"><b>Oh My</b> &amp; Notes</a></p>
                <p><a href="javascript:alert(1)">unsafe</a> and <a href="https://example.com/zh">中文链接</a></p>
            </body></html>"#;
        let a = Anchors::read(html);
        assert_eq!(a.text, "HelloOhMy&Notesunsafeand中文链接");
        assert_eq!(a.links.len(), 2);
        assert_eq!(&a.text[a.links[0].0.clone()], "OhMy&Notes");
        assert_eq!(a.links[0].1, "https://example.com/a?x=1&y=2");
        assert_eq!(&a.text[a.links[1].0.clone()], "中文链接");
        assert_eq!(a.links[1].1, "https://example.com/zh");
    }
}
