use markup5ever_rcdom::{Handle, NodeData};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub(crate) const MAX_DOM_DEPTH: usize = 160;

pub(crate) struct DomGuard(pub(crate) Handle);

impl Drop for DomGuard {
    fn drop(&mut self) {
        clear_dom_iter(&self.0);
    }
}

pub(crate) fn clear_dom_iter(root: &Handle) {
    let mut stack: Vec<Handle> = std::mem::take(&mut *root.children.borrow_mut());
    while let Some(node) = stack.pop() {
        node.parent.take();
        let kids = std::mem::take(&mut *node.children.borrow_mut());
        stack.extend(kids);
    }
}

pub(crate) fn prune_deep_dom(root: &Handle, max_depth: usize) {
    let mut stack: Vec<(Handle, usize)> = vec![(root.clone(), 0)];
    while let Some((node, depth)) = stack.pop() {
        if depth >= max_depth {
            clear_dom_iter(&node);
            continue;
        }
        let kids = node.children.borrow().clone();
        for c in kids.into_iter().rev() {
            stack.push((c, depth + 1));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

impl ParsedUrl {
    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or(if self.scheme == "https" { 443 } else { 80 })
    }

    pub fn host_for_connect(&self) -> &str {
        self.host.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(&self.host)
    }

    pub fn origin(&self) -> String {
        match self.port {
            Some(p) => format!("{}://{}:{p}", self.scheme, self.host),
            None => format!("{}://{}", self.scheme, self.host),
        }
    }

    pub fn without_fragment(&self) -> String {
        let mut out = format!("{}{}", self.origin(), self.path);
        if let Some(q) = &self.query {
            out.push('?');
            out.push_str(q);
        }
        out
    }

    pub fn to_url(&self) -> String {
        let mut out = self.without_fragment();
        if let Some(f) = &self.fragment {
            out.push('#');
            out.push_str(f);
        }
        out
    }
}

pub fn parse_http_url(raw: &str) -> Result<ParsedUrl, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("empty URL".into());
    }
    if s.len() > 4096 {
        return Err("URL is too long".into());
    }
    if s.chars().any(|c| c.is_control() || c.is_ascii_whitespace()) {
        return Err("URL contains invalid whitespace or control characters".into());
    }
    let (scheme, rest) = s.split_once("://").ok_or_else(|| "URL must start with http:// or https://".to_string())?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!("unsupported URL scheme: {scheme}"));
    }
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    if authority.is_empty() {
        return Err("URL is missing a host".into());
    }
    if authority.contains('@') {
        return Err("URL credentials are not allowed".into());
    }
    let (host, port) = parse_authority(authority, &scheme)?;
    let (before_frag, fragment) = match tail.split_once('#') {
        Some((a, f)) => (a, Some(f.to_string())),
        None => (tail, None),
    };
    let (raw_path, query) = match before_frag.split_once('?') {
        Some((p, q)) => (p, Some(q.to_string())),
        None => (before_frag, None),
    };
    let path = if raw_path.is_empty() { "/".to_string() } else { remove_dot_segments(raw_path) };
    Ok(ParsedUrl { scheme, host, port, path, query, fragment })
}

fn parse_authority(authority: &str, scheme: &str) -> Result<(String, Option<u16>), String> {
    let (host_raw, port_raw) = if let Some(rest) = authority.strip_prefix('[') {
        let close = rest.find(']').ok_or_else(|| "invalid IPv6 host".to_string())?;
        let inner = &rest[..close];
        if inner.parse::<Ipv6Addr>().is_err() {
            return Err("invalid IPv6 address".into());
        }
        let after = &rest[close + 1..];
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p),
            None if after.is_empty() => None,
            None => return Err("invalid authority after IPv6 host".into()),
        };
        (format!("[{}]", inner.to_ascii_lowercase()), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return Err("unbracketed IPv6 host".into());
        }
        (h.to_ascii_lowercase(), Some(p))
    } else {
        (authority.to_ascii_lowercase(), None)
    };
    let host = host_raw.trim_end_matches('.').to_string();
    if host.is_empty() {
        return Err("empty host".into());
    }
    if !host.starts_with('[') && !valid_host(&host) {
        return Err(format!("invalid host: {host}"));
    }
    let port = match port_raw {
        None | Some("") => None,
        Some(p) => {
            let n = p.parse::<u16>().map_err(|_| format!("invalid port: {p}"))?;
            if n == 0 {
                return Err("port 0 is not valid".into());
            }
            let default_port = if scheme == "https" { 443 } else { 80 };
            (n != default_port).then_some(n)
        }
    };
    Ok((host, port))
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('.')
        && !host.contains("..")
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
}

pub fn remove_dot_segments(path: &str) -> String {
    let mut input = path;
    let mut out: Vec<&str> = Vec::new();
    let leading_slash = input.starts_with('/');
    let trailing_slash = input.ends_with('/') || input.ends_with("/.") || input.ends_with("/..") || input == "." || input == "..";
    if leading_slash {
        input = &input[1..];
    }
    for seg in input.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    let mut res = String::new();
    if leading_slash {
        res.push('/');
    }
    res.push_str(&out.join("/"));
    if trailing_slash && !res.ends_with('/') {
        res.push('/');
    }
    if res.is_empty() { "/".to_string() } else { res }
}

pub fn resolve_url(base: &str, rel: &str) -> Option<String> {
    let rel = rel.trim();
    if rel.is_empty() || rel.chars().any(char::is_control) {
        return None;
    }
    let lower = rel.to_ascii_lowercase();
    if lower.starts_with("data:image/") {
        return Some(rel.to_string());
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return parse_http_url(rel).ok().map(|p| p.to_url());
    }
    if lower.starts_with("mailto:") || lower.starts_with("ftp://") {
        return Some(rel.to_string());
    }
    if crate::paste::scheme_of(rel).is_some() {
        return None;
    }
    let base_parsed = parse_http_url(base).ok()?;
    if rel.starts_with("//") {
        return parse_http_url(&format!("{}:{rel}", base_parsed.scheme)).ok().map(|p| p.to_url());
    }
    if rel.starts_with('#') {
        return Some(format!("{}{rel}", base_parsed.without_fragment()));
    }
    if rel.starts_with('?') {
        return Some(format!("{}{}{rel}", base_parsed.origin(), base_parsed.path));
    }
    let (before_frag, frag) = match rel.split_once('#') {
        Some((a, f)) => (a, Some(f)),
        None => (rel, None),
    };
    let (rel_path, query) = match before_frag.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (before_frag, None),
    };
    let merged = if rel_path.starts_with('/') {
        remove_dot_segments(rel_path)
    } else {
        let dir = match base_parsed.path.rfind('/') {
            Some(i) => &base_parsed.path[..=i],
            None => "/",
        };
        remove_dot_segments(&format!("{dir}{rel_path}"))
    };
    let mut out = format!("{}{merged}", base_parsed.origin());
    if let Some(q) = query {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    Some(out)
}

pub(crate) fn srcset_candidates(srcset: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let bytes = srcset.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let url_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut raw_url = &srcset[url_start..i];
        let mut desc = "";
        if raw_url.ends_with(',') {
            raw_url = raw_url.trim_end_matches(',');
        } else {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let desc_start = i;
            let mut paren = 0usize;
            while i < bytes.len() {
                match bytes[i] {
                    b'(' => paren += 1,
                    b')' => paren = paren.saturating_sub(1),
                    b',' if paren == 0 => break,
                    _ => {}
                }
                i += 1;
            }
            desc = srcset[desc_start..i].trim();
            if i < bytes.len() && bytes[i] == b',' {
                i += 1;
            }
        }
        if !raw_url.is_empty() {
            out.push((raw_url, desc));
        }
    }
    out
}

pub fn resolve_srcset(base: &str, srcset: &str) -> String {
    let mut out = Vec::new();
    for (raw_url, desc) in srcset_candidates(srcset) {
        if let Some(resolved) = resolve_url(base, raw_url) {
            if desc.is_empty() {
                out.push(resolved);
            } else {
                out.push(format!("{resolved} {desc}"));
            }
        }
    }
    out.join(", ")
}

pub fn effective_base(dom: &Handle, page_url: &str) -> String {
    let mut stack: Vec<(Handle, usize)> = vec![(dom.clone(), 0)];
    let mut found = None;
    while let Some((n, depth)) = stack.pop() {
        if let NodeData::Element { name, attrs, .. } = &n.data
            && str::eq_ignore_ascii_case(&name.local, "base")
            && let Some(h) = attrs.borrow().iter().find(|a| str::eq_ignore_ascii_case(&a.name.local, "href")).map(|a| a.value.to_string())
            && !h.trim().is_empty()
        {
            found = Some(h);
            break;
        }
        if depth >= MAX_DOM_DEPTH {
            continue;
        }
        let kids = n.children.borrow().clone();
        for c in kids.into_iter().rev() {
            stack.push((c, depth + 1));
        }
    }
    found
        .and_then(|href| resolve_url(page_url, &href))
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .unwrap_or_else(|| page_url.to_string())
}

pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_v4(v4),
        IpAddr::V6(v6) => is_forbidden_v6(v6),
    }
}

fn is_forbidden_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || ip.is_unspecified()
        || a == 0
        || (a == 100 && (b & 0xc0) == 64)
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b & 0xfe) == 18)
        || a >= 240
}

fn is_forbidden_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_forbidden_v4(v4);
    }
    if let Some(v4) = ip.to_ipv4() {
        return is_forbidden_v4(v4);
    }
    let segs = ip.segments();
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0 {
        let v4 = Ipv4Addr::new((segs[6] >> 8) as u8, segs[6] as u8, (segs[7] >> 8) as u8, segs[7] as u8);
        return is_forbidden_v4(v4);
    }
    if (segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001)
        || (segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0xffff && segs[5] == 0)
        || segs[0] == 0x2002
        || (segs[0] == 0x2001 && segs[1] == 0x0000)
        || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
        || (segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0)
    {
        return true;
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segs[0] & 0xfe00) == 0xfc00
        || (segs[0] & 0xffc0) == 0xfe80
        || (segs[0] & 0xffc0) == 0xfec0
        || (segs[0] == 0x2001 && segs[1] == 0x0db8)
}

fn is_obfuscated_ip(host: &str) -> bool {
    if host.is_empty() || host.starts_with('[') {
        return false;
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return false;
    }
    parts.iter().all(|p| {
        if let Some(hex) = p.strip_prefix("0x").or_else(|| p.strip_prefix("0X")) {
            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
        } else {
            !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())
        }
    }) && (parts.len() != 4 || parts.iter().any(|p| p.starts_with("0x") || p.starts_with("0X") || (p.len() > 1 && p.starts_with('0'))))
}

pub fn validate_fetch_url(raw: &str, allow_private: bool) -> Result<ParsedUrl, String> {
    let parsed = parse_http_url(raw)?;
    if allow_private {
        return Ok(parsed);
    }
    let host = parsed.host_for_connect();
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".localdomain")
        || host.ends_with(".internal")
        || host == "ip6-localhost"
        || host == "ip6-loopback"
    {
        return Err(format!("blocked local host: {host}"));
    }
    if is_obfuscated_ip(host) {
        return Err(format!("blocked non-standard numeric host: {host}"));
    }
    if let Ok(ip) = host.parse::<IpAddr>()
        && is_forbidden_ip(ip)
    {
        return Err(format!("blocked private or local IP: {ip}"));
    }
    Ok(parsed)
}

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
pub fn resolve_and_check_host(parsed: &ParsedUrl, allow_private: bool) -> Result<Vec<std::net::SocketAddr>, String> {
    use std::net::ToSocketAddrs;
    let host = parsed.host_for_connect();
    let addrs: Vec<std::net::SocketAddr> = (host, parsed.effective_port())
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for {host}: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("no DNS addresses found for {host}"));
    }
    if !allow_private {
        for addr in &addrs {
            if is_forbidden_ip(addr.ip()) {
                return Err(format!("blocked resolved address {} for {host}", addr.ip()));
            }
        }
    }
    Ok(addrs)
}

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
pub fn check_host_dns_if_resolvable(parsed: &ParsedUrl) -> Result<(), String> {
    use std::net::ToSocketAddrs;
    let host = parsed.host_for_connect();
    let Ok(addrs) = (host, parsed.effective_port()).to_socket_addrs() else {
        return Ok(());
    };
    for addr in addrs {
        if is_forbidden_ip(addr.ip()) {
            return Err(format!("blocked resolved address {} for {host}", addr.ip()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use html5ever::tendril::TendrilSink;
    use markup5ever_rcdom::RcDom;

    #[test]
    fn resolves_relative_and_base_urls() {
        let base = "https://example.com/blog/2026/post.html?ref=1#top";
        assert_eq!(resolve_url(base, "img/a.png").as_deref(), Some("https://example.com/blog/2026/img/a.png"));
        assert_eq!(resolve_url(base, "../shared/b.png").as_deref(), Some("https://example.com/blog/shared/b.png"));
        assert_eq!(resolve_url(base, "/root.png").as_deref(), Some("https://example.com/root.png"));
        assert_eq!(resolve_url(base, "//cdn.example.net/x.webp").as_deref(), Some("https://cdn.example.net/x.webp"));
        assert_eq!(resolve_url(base, "?page=2").as_deref(), Some("https://example.com/blog/2026/post.html?page=2"));
        assert_eq!(resolve_url(base, "#sec").as_deref(), Some("https://example.com/blog/2026/post.html?ref=1#sec"));
        assert_eq!(resolve_url(base, "javascript:alert(1)"), None);
        assert_eq!(resolve_url(base, "file:///etc/passwd"), None);
        assert_eq!(resolve_url(base, "data:image/png;base64,AA==").as_deref(), Some("data:image/png;base64,AA=="));

        let html = "<html><head><base href=\"https://cdn.example.com/docs/\"></head><body></body></html>";
        let dom = html5ever::parse_document(RcDom::default(), Default::default()).from_utf8().read_from(&mut html.as_bytes()).unwrap();
        assert_eq!(effective_base(&dom.document, base), "https://cdn.example.com/docs/");
    }

    #[test]
    fn resolves_srcset_with_commas_in_cdn_urls() {
        let base = "https://example.com/posts/1/";
        let srcset = "https://cdn.example.com/w_400,f_auto/a.jpg 400w, img/b.jpg 2x, /c.png";
        assert_eq!(
            resolve_srcset(base, srcset),
            "https://cdn.example.com/w_400,f_auto/a.jpg 400w, https://example.com/posts/1/img/b.jpg 2x, https://example.com/c.png"
        );
    }

    #[test]
    fn blocks_ssrf_targets() {
        for bad in [
            "http://127.0.0.1/secret",
            "http://localhost:8080/admin",
            "https://sub.localhost/x",
            "http://printer.local/",
            "http://10.0.0.1/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fc00::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:169.254.169.254]/",
            "http://[64:ff9b::127.0.0.1]/",
            "http://[64:ff9b:1::127.0.0.1]/",
            "http://[64:ff9b:1::93.184.216.34]/",
            "http://[::ffff:0:127.0.0.1]/",
            "http://[2002:7f00:0001::]/",
            "http://[2002:a9fe:a9fe::1]/",
            "http://[2001::1]/",
            "http://[100::1]/",
            "http://[2001:2::1]/",
            "http://2130706433/",
            "http://0x7f000001/",
            "http://0177.0.0.1/",
            "http://127.1/",
            "http://user:pass@example.com/",
            "file:///etc/hosts",
            "javascript:alert(1)",
        ] {
            assert!(validate_fetch_url(bad, false).is_err(), "expected blocked: {bad}");
        }
        assert!(validate_fetch_url("https://example.com/article?a=1", false).is_ok());
        assert!(validate_fetch_url("http://93.184.216.34/page", false).is_ok());
        assert!(validate_fetch_url("http://127.0.0.1:8080/test", true).is_ok());
    }
}
