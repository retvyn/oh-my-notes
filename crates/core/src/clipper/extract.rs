use crate::clipper::url::{DomGuard, MAX_DOM_DEPTH, effective_base, parse_http_url, prune_deep_dom, resolve_url, srcset_candidates};
use crate::clipper::{ClipMeta, ClipMode, ClipOptions};
use crate::model::{Align, Block, BlockKind, Document, Marks, RichText};
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

const HARD_NOISE_TAGS: &[&str] = &[
    "script", "style", "noscript", "template", "iframe", "object", "embed",
    "form", "nav", "footer", "aside", "dialog", "menu", "canvas",
    "button", "input", "select", "textarea",
];

const NOISE_ROLES: &[&str] = &[
    "navigation", "banner", "contentinfo", "complementary", "search",
    "dialog", "alertdialog", "menu", "menubar", "toolbar",
];

const UNLIKELY_TOKENS: &[&str] = &[
    "sidebar", "side-bar", "comment", "disqus", "footer", "foot-",
    "masthead", "navbar", "nav-", "navigation", "breadcrumb", "share",
    "social", "related", "recommend", "promo", "sponsor", "advert",
    "ad-", "ads-", "ad_", "banner", "popup", "modal", "cookie",
    "consent", "newsletter", "subscribe", "paywall", "pagination",
    "pager", "toolbar", "widget", "table-of-contents", "author-bio",
    "skip-link", "topbar", "top-bar", "menu-bar",
];

const POSITIVE_TOKENS: &[&str] = &[
    "article", "body", "content", "entry", "main", "post", "prose",
    "story", "markdown", "rich_media_content", "article-body",
    "post-body", "entry-content", "markdown-body",
];

const LAZY_ATTRS: &[&str] = &[
    "data-src", "data-original", "data-actualsrc", "data-original-src",
    "data-lazy-src", "data-lazyload", "data-url", "data-echo",
];

const WIN1252_C1: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

pub fn decode_html(bytes: &[u8], content_type: Option<&str>) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, false);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let cs = content_type.and_then(parse_charset).or_else(|| sniff_meta_charset(bytes));
    if let Some(cs) = cs
        && matches!(cs.as_str(), "windows-1252" | "iso-8859-1" | "latin1" | "latin-1" | "cp1252")
    {
        return decode_win1252(bytes);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn decode_utf16(bytes: &[u8], le: bool) -> String {
    let iter = bytes.as_chunks::<2>().0.iter().map(|&c| if le { u16::from_le_bytes(c) } else { u16::from_be_bytes(c) });
    char::decode_utf16(iter).map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

fn decode_win1252(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if (0x80..=0x9F).contains(&b) {
            out.push(WIN1252_C1[(b - 0x80) as usize]);
        } else {
            out.push(b as char);
        }
    }
    out
}

fn parse_charset(header: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    let idx = lower.find("charset=")?;
    let rest = lower[idx + 8..].trim_start();
    let val = rest.trim_start_matches(['"', '\'']);
    let end = val.find([';', '"', '\'', ' ', '\t', '\r', '\n', '>']).unwrap_or(val.len());
    let name = val[..end].trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn sniff_meta_charset(bytes: &[u8]) -> Option<String> {
    let head_len = bytes.len().min(4096);
    let head = String::from_utf8_lossy(&bytes[..head_len]);
    parse_charset(&head)
}

pub fn extract_document(html: &str, page_url: &str, opts: &ClipOptions, clipped_at: u64) -> (Document, ClipMeta) {
    let dom = html5ever::parse_document(RcDom::default(), Default::default())
        .from_utf8()
        .read_from(&mut html.as_bytes())
        .unwrap_or_default();
    let _dom_guard = DomGuard(dom.document.clone());
    prune_deep_dom(&dom.document, MAX_DOM_DEPTH);
    let base = effective_base(&dom.document, page_url);
    let mut meta = extract_meta(&dom.document, page_url, &base);
    if let Some(t) = opts.title_override.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        meta.title = t.to_string();
    }
    let is_lark = has_class(&dom.document, "lark-doc");
    let mut blocks = match opts.mode {
        ClipMode::Article => extract_article_blocks(&dom.document, &meta, &base, is_lark),
        ClipMode::FullPage => extract_full_blocks(&dom.document, &base, is_lark),
        ClipMode::Bookmark => build_bookmark_blocks(&meta),
    };
    sanitize_clipped_blocks(&mut blocks);
    if meta.excerpt.is_none() {
        meta.excerpt = first_excerpt(&blocks);
    }
    if opts.mode == ClipMode::Bookmark && blocks.is_empty() {
        blocks = build_bookmark_blocks(&meta);
    }
    if blocks.is_empty() {
        blocks.push(Block::text(""));
    }
    let title = if meta.title.trim().is_empty() {
        fallback_title(&meta.canonical_url)
    } else {
        meta.title.clone()
    };
    meta.title = title.clone();
    let props = build_props(&meta, clipped_at, &opts.tags);
    let doc = Document {
        title: RichText::plain(title),
        props: Some(props),
        blocks,
        ..Default::default()
    };
    (doc, meta)
}

fn is_safe_clipped_image_src(src: &str) -> bool {
    let s = src.trim();
    let l = s.to_ascii_lowercase();
    l.starts_with("http://")
        || l.starts_with("https://")
        || l.starts_with("data:image/png;")
        || l.starts_with("data:image/jpeg;")
        || l.starts_with("data:image/jpg;")
        || l.starts_with("data:image/gif;")
        || l.starts_with("data:image/webp;")
        || l.starts_with("data:image/bmp;")
}

fn sanitize_clipped_blocks(blocks: &mut Vec<Block>) {
    blocks.retain_mut(|b| {
        if let BlockKind::Image { src, .. } = &b.kind
            && !is_safe_clipped_image_src(src)
        {
            return false;
        }
        sanitize_clipped_blocks(&mut b.children);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                sanitize_clipped_blocks(&mut cell.blocks);
            }
        }
        true
    });
}

fn fallback_title(url: &str) -> String {
    parse_http_url(url)
        .map(|p| {
            let last = p.path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            if last.is_empty() { p.host } else { crate::paste::percent_decode_str(last) }
        })
        .unwrap_or_else(|_| crate::model::untitled().to_string())
}

pub fn build_props(meta: &ClipMeta, clipped_at: u64, tags: &[String]) -> String {
    use crate::props::{self, Value};
    let mut yaml = String::new();
    if !meta.canonical_url.is_empty() {
        yaml = props::set(&yaml, "source", &Value::Text(meta.canonical_url.clone()));
    }
    let (y, mo, d, h, mi) = crate::time::civil(clipped_at);
    let clipped = format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}");
    yaml = props::set(&yaml, "clipped", &Value::DateTime(clipped));
    if let Some(author) = meta.author.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        yaml = props::set(&yaml, "author", &Value::Text(author.to_string()));
    }
    if let Some(published) = meta.published.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let val = if props::is_date(published) { Value::Date(published.to_string()) } else { Value::Text(published.to_string()) };
        yaml = props::set(&yaml, "published", &val);
    }
    if let Some(site) = meta.site_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        yaml = props::set(&yaml, "site", &Value::Text(site.to_string()));
    }
    let clean_tags: Vec<String> = tags
        .iter()
        .map(|t| t.trim().trim_start_matches('#').to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if !clean_tags.is_empty() {
        yaml = props::set(&yaml, "tags", &Value::List(clean_tags));
    }
    yaml
}

fn build_bookmark_blocks(meta: &ClipMeta) -> Vec<Block> {
    let mut blocks = Vec::new();
    if let Some(img) = &meta.lead_image {
        let mut b = Block::new(
            BlockKind::Image { src_kind: "src".into(), src: img.clone(), width: None, height: None, caption: None, crop: None, share: None },
            RichText::default(),
        );
        b.align = Align::Center;
        blocks.push(b);
    }
    if let Some(ex) = meta.excerpt.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        blocks.push(Block::new(BlockKind::Quote, RichText::default()).with_children(vec![Block::text(ex)]));
    }
    if !meta.canonical_url.is_empty() {
        let label = match meta.site_name.as_deref().filter(|s| !s.is_empty()) {
            Some(site) => format!("{site} — {}", meta.canonical_url),
            None => meta.canonical_url.clone(),
        };
        let mut rt = RichText::default();
        rt.push(&label, Marks { link: Some(meta.canonical_url.clone()), ..Default::default() });
        blocks.push(Block::new(BlockKind::Text, rt));
    }
    blocks
}

fn first_excerpt(blocks: &[Block]) -> Option<String> {
    for b in blocks {
        if matches!(b.kind, BlockKind::Text) {
            let t = collapse_ws(&b.text.text);
            if t.chars().count() >= 20 {
                return Some(truncate_chars(&t, 240));
            }
        }
    }
    None
}

fn truncate_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[derive(Default)]
struct MetaBag {
    og_title: Option<String>,
    twitter_title: Option<String>,
    ld_title: Option<String>,
    doc_title: Option<String>,
    h1_title: Option<String>,
    author: Option<String>,
    ld_author: Option<String>,
    site_name: Option<String>,
    ld_site: Option<String>,
    published: Option<String>,
    ld_published: Option<String>,
    excerpt: Option<String>,
    ld_excerpt: Option<String>,
    canonical: Option<String>,
    og_url: Option<String>,
    ld_url: Option<String>,
    lead_image: Option<String>,
    ld_image: Option<String>,
    ld_scripts: usize,
}

fn extract_meta(root: &Handle, page_url: &str, base: &str) -> ClipMeta {
    let mut bag = MetaBag::default();
    collect_meta(root, false, &mut bag);
    let site_name = bag.site_name.or(bag.ld_site).map(|s| collapse_ws(&s)).filter(|s| !s.is_empty());
    let host = parse_http_url(page_url).ok().map(|p| p.host).unwrap_or_default();
    let raw_title = bag.og_title
        .or(bag.twitter_title)
        .or(bag.ld_title)
        .or_else(|| bag.doc_title.as_deref().map(|t| clean_doc_title(t, site_name.as_deref(), &host)))
        .or(bag.h1_title)
        .unwrap_or_default();
    let title = collapse_ws(&raw_title);
    let author = bag.author.or(bag.ld_author).map(|s| collapse_ws(&s)).filter(|s| !s.is_empty());
    let published = bag.published.or(bag.ld_published).and_then(|s| normalize_date(&s));
    let excerpt = bag.excerpt.or(bag.ld_excerpt).map(|s| collapse_ws(&s)).filter(|s| !s.is_empty()).map(|s| truncate_chars(&s, 280));
    let canonical_url = bag.canonical
        .or(bag.og_url)
        .or(bag.ld_url)
        .and_then(|u| resolve_url(base, &u))
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .unwrap_or_else(|| page_url.to_string());
    let lead_image = bag.lead_image
        .or(bag.ld_image)
        .and_then(|u| resolve_url(base, &u))
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"));
    ClipMeta { title, author, site_name, published, excerpt, canonical_url, lead_image }
}

fn collect_meta(root: &Handle, init_in_head: bool, bag: &mut MetaBag) {
    let mut stack = vec![(root.clone(), init_in_head)];
    while let Some((n, in_head)) = stack.pop() {
        let mut next_in_head = in_head;
        if let NodeData::Element { .. } = &n.data {
            let t = tag_of(&n).unwrap_or_default();
            match t.as_str() {
                "head" => {
                    next_in_head = true;
                }
                "body" => {
                    next_in_head = false;
                }
                "svg" => continue,
                "title" if in_head && bag.doc_title.is_none() => {
                    let txt = collapse_ws(&plain_text(&n));
                    if !txt.is_empty() {
                        bag.doc_title = Some(txt);
                    }
                    continue;
                }
                "h1" if bag.h1_title.is_none() => {
                    let txt = collapse_ws(&plain_text(&n));
                    if !txt.is_empty() && txt.chars().count() <= 180 {
                        bag.h1_title = Some(txt);
                    }
                }
                "meta" => {
                    collect_meta_tag(&n, bag);
                    continue;
                }
                "link" => {
                    if bag.canonical.is_none()
                        && attr_of(&n, "rel").is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case("canonical")))
                        && let Some(h) = attr_of(&n, "href").filter(|h| !h.trim().is_empty())
                    {
                        bag.canonical = Some(h);
                    }
                    continue;
                }
                "time" if bag.published.is_none() => {
                    if let Some(dt) = attr_of(&n, "datetime").filter(|d| !d.trim().is_empty()) {
                        bag.published = Some(dt);
                    }
                }
                "a" if bag.author.is_none() => {
                    if attr_of(&n, "rel").is_some_and(|r| r.split_whitespace().any(|w| w.eq_ignore_ascii_case("author"))) {
                        let txt = collapse_ws(&plain_text(&n));
                        if !txt.is_empty() && txt.chars().count() <= 80 {
                            bag.author = Some(txt);
                        }
                    }
                }
                "script" => {
                    if bag.ld_scripts < 8
                        && attr_of(&n, "type").is_some_and(|ty| ty.to_ascii_lowercase().contains("ld+json"))
                    {
                        bag.ld_scripts += 1;
                        parse_json_ld(&plain_text(&n), bag);
                    }
                    continue;
                }
                _ => {}
            }
        }
        let kids = n.children.borrow().clone();
        for c in kids.into_iter().rev() {
            stack.push((c, next_in_head));
        }
    }
}

fn collect_meta_tag(n: &Handle, bag: &mut MetaBag) {
    let key = attr_of(n, "property").or_else(|| attr_of(n, "name")).unwrap_or_default().trim().to_ascii_lowercase();
    let val = attr_of(n, "content").map(|s| collapse_ws(&s)).unwrap_or_default();
    if key.is_empty() || val.is_empty() {
        return;
    }
    match key.as_str() {
        "og:title" => { bag.og_title.get_or_insert(val); }
        "twitter:title" => { bag.twitter_title.get_or_insert(val); }
        "author" | "article:author" | "parsely-author" | "dc.creator" | "dcterms.creator" => {
            if !val.starts_with("http://") && !val.starts_with("https://") {
                bag.author.get_or_insert(val);
            }
        }
        "og:site_name" | "application-name" => { bag.site_name.get_or_insert(val); }
        "article:published_time" | "og:published_time" | "pubdate" | "publishdate" | "date" | "dc.date.issued" | "dcterms.created" => {
            bag.published.get_or_insert(val);
        }
        "og:description" | "twitter:description" | "description" => { bag.excerpt.get_or_insert(val); }
        "og:url" => { bag.og_url.get_or_insert(val); }
        "og:image" | "og:image:secure_url" | "twitter:image" | "twitter:image:src" => { bag.lead_image.get_or_insert(val); }
        _ => {}
    }
}

fn parse_json_ld(raw: &str, bag: &mut MetaBag) {
    if raw.len() > 256 * 1024 {
        return;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw.trim()) else {
        return;
    };
    scan_ld_value(&val, bag);
}

fn scan_ld_value(val: &serde_json::Value, bag: &mut MetaBag) {
    match val {
        serde_json::Value::Array(arr) => {
            for item in arr {
                scan_ld_value(item, bag);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(graph) = map.get("@graph") {
                scan_ld_value(graph, bag);
            }
            let is_article = map.get("@type").is_some_and(ld_type_matches);
            if !is_article {
                return;
            }
            if bag.ld_title.is_none()
                && let Some(h) = map.get("headline").or_else(|| map.get("name")).and_then(|v| v.as_str())
            {
                bag.ld_title = Some(h.to_string());
            }
            if bag.ld_author.is_none()
                && let Some(a) = map.get("author").and_then(ld_person_name)
            {
                bag.ld_author = Some(a);
            }
            if bag.ld_site.is_none()
                && let Some(p) = map.get("publisher").and_then(ld_person_name)
            {
                bag.ld_site = Some(p);
            }
            if bag.ld_published.is_none()
                && let Some(d) = map.get("datePublished").and_then(|v| v.as_str())
            {
                bag.ld_published = Some(d.to_string());
            }
            if bag.ld_excerpt.is_none()
                && let Some(d) = map.get("description").and_then(|v| v.as_str())
            {
                bag.ld_excerpt = Some(d.to_string());
            }
            if bag.ld_url.is_none()
                && let Some(u) = map.get("url").and_then(|v| v.as_str()).or_else(|| map.get("mainEntityOfPage").and_then(ld_url_of))
            {
                bag.ld_url = Some(u.to_string());
            }
            if bag.ld_image.is_none()
                && let Some(img) = map.get("image").and_then(ld_image_url)
            {
                bag.ld_image = Some(img);
            }
        }
        _ => {}
    }
}

fn ld_type_matches(v: &serde_json::Value) -> bool {
    const TYPES: &[&str] = &["Article", "NewsArticle", "BlogPosting", "TechArticle", "ScholarlyArticle", "Report", "WebPage", "Posting"];
    match v {
        serde_json::Value::String(s) => TYPES.iter().any(|t| s.eq_ignore_ascii_case(t)),
        serde_json::Value::Array(arr) => arr.iter().any(ld_type_matches),
        _ => false,
    }
}

fn ld_person_name(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Object(m) => m.get("name").and_then(|n| n.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from),
        serde_json::Value::Array(arr) => {
            let names: Vec<String> = arr.iter().filter_map(ld_person_name).collect();
            (!names.is_empty()).then(|| names.join(", "))
        }
        _ => None,
    }
}

fn ld_url_of(v: &serde_json::Value) -> Option<&str> {
    match v {
        serde_json::Value::String(s) => Some(s.as_str()),
        serde_json::Value::Object(m) => m.get("@id").or_else(|| m.get("url")).and_then(|x| x.as_str()),
        _ => None,
    }
}

fn ld_image_url(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Object(m) => m.get("url").and_then(|u| u.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from),
        serde_json::Value::Array(arr) => arr.iter().find_map(ld_image_url),
        _ => None,
    }
}

fn clean_doc_title(title: &str, site: Option<&str>, host: &str) -> String {
    let title = collapse_ws(title);
    let host_stem = host.strip_prefix("www.").unwrap_or(host).split('.').next().unwrap_or("");
    for sep in [" | ", " - ", " — ", " – ", " · "] {
        if let Some((left, right)) = title.rsplit_once(sep) {
            let left = left.trim();
            let right = right.trim();
            let matches_site = site.is_some_and(|s| s.eq_ignore_ascii_case(right) || right.to_ascii_lowercase().contains(&s.to_ascii_lowercase()));
            let matches_host = !host_stem.is_empty() && right.to_ascii_lowercase().contains(&host_stem.to_ascii_lowercase());
            if !left.is_empty() && left.chars().count() >= 4 && (matches_site || matches_host) {
                return left.to_string();
            }
        }
    }
    title
}

fn normalize_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if let Some(secs) = crate::time::parse_date(s) {
        let (y, m, d, _, _) = crate::time::civil(secs);
        return Some(format!("{y:04}-{m:02}-{d:02}"));
    }
    if s.len() >= 10 && s.is_char_boundary(10) && crate::props::is_date(&s[..10]) {
        return Some(s[..10].to_string());
    }
    None
}

fn extract_full_blocks(doc: &Handle, base: &str, is_lark: bool) -> Vec<Block> {
    let body = find_tag(doc, "body").unwrap_or_else(|| doc.clone());
    strip_active_and_hidden(&body);
    unwrap_pictures(&body);
    rewrite_urls(&body, base);
    crate::paste::dom_to_blocks(&body, is_lark)
}

fn extract_article_blocks(doc: &Handle, meta: &ClipMeta, base: &str, is_lark: bool) -> Vec<Block> {
    let body = find_tag(doc, "body").unwrap_or_else(|| doc.clone());
    let mut pruned = FxHashSet::default();
    mark_pruned(&body, false, &mut pruned);
    let selected = select_main_nodes(&body, &pruned);
    let is_body = selected.len() == 1 && Rc::ptr_eq(&selected[0], &body);
    for n in &selected {
        clean_tree(n, &pruned);
        unwrap_pictures(n);
        rewrite_urls(n, base);
    }
    if !meta.title.is_empty() {
        for n in &selected {
            if strip_duplicate_h1(n, &meta.title) {
                break;
            }
        }
    }
    if is_body {
        crate::paste::dom_to_blocks(&body, is_lark)
    } else {
        crate::paste::dom_nodes_to_blocks(&selected, is_lark)
    }
}

fn mark_pruned(root: &Handle, init_inside_article: bool, pruned: &mut FxHashSet<usize>) {
    let mut stack = vec![(root.clone(), init_inside_article)];
    while let Some((n, inside_article)) = stack.pop() {
        let NodeData::Element { .. } = &n.data else {
            let kids = n.children.borrow().clone();
            for c in kids.into_iter().rev() {
                stack.push((c, inside_article));
            }
            continue;
        };
        let t = tag_of(&n).unwrap_or_default();
        if is_hidden_element(&n) || HARD_NOISE_TAGS.contains(&t.as_str()) {
            pruned.insert(node_key(&n));
            continue;
        }
        if attr_of(&n, "role").is_some_and(|r| NOISE_ROLES.contains(&r.trim().to_ascii_lowercase().as_str())) {
            pruned.insert(node_key(&n));
            continue;
        }
        if t == "header" && (!inside_article || link_density(&n, pruned) >= 0.35) {
            pruned.insert(node_key(&n));
            continue;
        }
        let protect = matches!(t.as_str(), "html" | "body" | "article" | "main" | "table" | "thead" | "tbody" | "tr" | "td" | "th" | "pre" | "code" | "blockquote");
        if !protect && is_unlikely_candidate(&n) {
            pruned.insert(node_key(&n));
            continue;
        }
        let next_in_article = inside_article || matches!(t.as_str(), "article" | "main");
        let kids = n.children.borrow().clone();
        for c in kids.into_iter().rev() {
            stack.push((c, next_in_article));
        }
    }
}

fn is_hidden_element(n: &Handle) -> bool {
    if attr_of(n, "hidden").is_some() {
        return true;
    }
    if attr_of(n, "aria-hidden").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
        return true;
    }
    attr_of(n, "style").is_some_and(|st| {
        let lower = st.to_ascii_lowercase();
        lower.split(';').any(|d| {
            let Some((k, v)) = d.split_once(':') else { return false };
            let (k, v) = (k.trim(), v.trim());
            (k == "display" && v.starts_with("none")) || (k == "visibility" && v == "hidden")
        })
    })
}

fn match_tokens(n: &Handle) -> String {
    let mut s = attr_of(n, "class").unwrap_or_default();
    if let Some(id) = attr_of(n, "id") {
        s.push(' ');
        s.push_str(&id);
    }
    s.to_ascii_lowercase()
}

fn is_unlikely_candidate(n: &Handle) -> bool {
    let m = match_tokens(n);
    if m.trim().is_empty() {
        return false;
    }
    let neg = UNLIKELY_TOKENS.iter().any(|tok| m.contains(tok));
    let pos = POSITIVE_TOKENS.iter().any(|tok| m.contains(tok));
    neg && !pos
}

fn class_weight(n: &Handle) -> f32 {
    let m = match_tokens(n);
    if m.trim().is_empty() {
        return 0.0;
    }
    let mut w = 0.0;
    if POSITIVE_TOKENS.iter().any(|tok| m.contains(tok)) {
        w += 25.0;
    }
    if UNLIKELY_TOKENS.iter().any(|tok| m.contains(tok)) {
        w -= 25.0;
    }
    w
}

fn tag_weight(t: &str) -> f32 {
    match t {
        "article" | "main" => 25.0,
        "section" | "div" => 5.0,
        "pre" | "td" | "blockquote" => 3.0,
        "address" | "ol" | "ul" | "dl" | "dd" | "dt" | "li" | "form" => -3.0,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "th" => -5.0,
        _ => 0.0,
    }
}

fn select_main_nodes(body: &Handle, pruned: &FxHashSet<usize>) -> Vec<Handle> {
    let mut scores: FxHashMap<usize, (Handle, f32)> = FxHashMap::default();
    let mut path = Vec::new();
    score_walk(body, pruned, &mut path, &mut scores);
    for (h, sc) in scores.values_mut() {
        let ld = link_density(h, pruned).min(0.95);
        *sc *= 1.0 - ld;
    }
    let body_key = node_key(body);
    let best = scores
        .iter()
        .filter(|(k, _)| **k != body_key)
        .max_by(|(_, (_, a)), (_, (_, b))| a.total_cmp(b))
        .map(|(_, (h, s))| (h.clone(), *s));
    let Some((top, top_score)) = best.filter(|(_, s)| *s >= 12.0) else {
        return vec![body.clone()];
    };
    include_siblings(&top, top_score, pruned, &scores)
}

fn score_walk(root: &Handle, pruned: &FxHashSet<usize>, ancestors: &mut Vec<Handle>, scores: &mut FxHashMap<usize, (Handle, f32)>) {
    enum Step {
        Enter(Handle),
        Exit,
    }
    let mut stack = vec![Step::Enter(root.clone())];
    while let Some(step) = stack.pop() {
        match step {
            Step::Exit => {
                ancestors.pop();
            }
            Step::Enter(n) => {
                if pruned.contains(&node_key(&n)) {
                    continue;
                }
                let NodeData::Element { .. } = &n.data else {
                    continue;
                };
                let t = tag_of(&n).unwrap_or_default();
                let is_landmark = matches!(t.as_str(), "article" | "main")
                    || attr_of(&n, "role").is_some_and(|r| r.eq_ignore_ascii_case("main"));
                if is_landmark {
                    ensure_candidate(&n, &t, scores);
                }
                let is_content_leaf = matches!(t.as_str(), "p" | "pre" | "blockquote" | "td" | "li")
                    || (t == "div" && !has_block_paragraphs(&n));
                if is_content_leaf {
                    let txt = visible_text(&n, pruned);
                    let (eff_len, punct) = text_metrics(&txt);
                    if eff_len >= 25.0 {
                        let pts = 1.0 + punct as f32 + (eff_len / 100.0).min(3.0);
                        for (depth, anc) in ancestors.iter().rev().take(3).enumerate() {
                            let Some(at) = tag_of(anc) else { continue };
                            if at == "html" {
                                continue;
                            }
                            let div = match depth { 0 => 1.0, 1 => 2.0, _ => 3.0 };
                            let entry = ensure_candidate(anc, &at, scores);
                            entry.1 += pts / div;
                        }
                    }
                }
                let kids = n.children.borrow().clone();
                ancestors.push(n);
                stack.push(Step::Exit);
                for c in kids.into_iter().rev() {
                    stack.push(Step::Enter(c));
                }
            }
        }
    }
}

fn ensure_candidate<'a>(n: &Handle, t: &str, scores: &'a mut FxHashMap<usize, (Handle, f32)>) -> &'a mut (Handle, f32) {
    scores.entry(node_key(n)).or_insert_with(|| (n.clone(), tag_weight(t) + class_weight(n)))
}

fn include_siblings(top: &Handle, top_score: f32, pruned: &FxHashSet<usize>, scores: &FxHashMap<usize, (Handle, f32)>) -> Vec<Handle> {
    let Some(parent) = parent_of(top) else {
        return vec![top.clone()];
    };
    if matches!(tag_of(&parent).as_deref(), Some("html") | None) {
        return vec![top.clone()];
    }
    let threshold = (top_score * 0.2).max(10.0);
    let top_class = attr_of(top, "class").unwrap_or_default();
    let mut out = Vec::new();
    for sib in parent.children.borrow().clone() {
        if pruned.contains(&node_key(&sib)) {
            continue;
        }
        let NodeData::Element { .. } = &sib.data else { continue };
        if Rc::ptr_eq(&sib, top) {
            out.push(sib);
            continue;
        }
        let bonus = if !top_class.is_empty() && attr_of(&sib, "class").as_deref() == Some(top_class.as_str()) {
            top_score * 0.2
        } else {
            0.0
        };
        if let Some((_, sc)) = scores.get(&node_key(&sib))
            && sc + bonus >= threshold
        {
            out.push(sib);
            continue;
        }
        let st = tag_of(&sib).unwrap_or_default();
        if matches!(st.as_str(), "p" | "figure" | "pre" | "blockquote" | "h2" | "h3" | "h4") {
            let txt = visible_text(&sib, pruned);
            let (eff, _) = text_metrics(&txt);
            let ld = link_density(&sib, pruned);
            if (eff >= 40.0 && ld < 0.25) || (st == "figure" && has_tag(&sib, "img")) {
                out.push(sib);
            }
        }
    }
    if out.is_empty() { vec![top.clone()] } else { out }
}

fn has_block_paragraphs(n: &Handle) -> bool {
    n.children.borrow().iter().any(|c| matches!(tag_of(c).as_deref(), Some("p" | "article" | "section" | "blockquote" | "pre" | "ul" | "ol" | "table" | "div")))
}

fn text_metrics(s: &str) -> (f32, usize) {
    let mut eff = 0.0f32;
    let mut punct = 0usize;
    for c in s.chars() {
        if c.is_whitespace() {
            continue;
        }
        if is_cjk(c) {
            eff += 2.5;
        } else {
            eff += 1.0;
        }
        if matches!(c, ',' | '，' | '。' | '、' | ';' | '；') {
            punct += 1;
        }
    }
    (eff, punct)
}

fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

fn link_density(n: &Handle, pruned: &FxHashSet<usize>) -> f32 {
    let mut total = 0.0f32;
    let mut linked = 0.0f32;
    count_link_chars(n, pruned, false, &mut total, &mut linked);
    if total <= 0.0 { 0.0 } else { linked / total }
}

fn count_link_chars(root: &Handle, pruned: &FxHashSet<usize>, init_in_link: bool, total: &mut f32, linked: &mut f32) {
    let mut stack = vec![(root.clone(), init_in_link)];
    while let Some((n, in_link)) = stack.pop() {
        if pruned.contains(&node_key(&n)) {
            continue;
        }
        match &n.data {
            NodeData::Text { contents } => {
                let (eff, _) = text_metrics(&contents.borrow());
                *total += eff;
                if in_link {
                    *linked += eff;
                }
            }
            NodeData::Element { .. } => {
                let t = tag_of(&n).unwrap_or_default();
                if HARD_NOISE_TAGS.contains(&t.as_str()) {
                    continue;
                }
                let next_link = in_link || (t == "a" && attr_of(&n, "href").is_some());
                let kids = n.children.borrow().clone();
                for c in kids.into_iter().rev() {
                    stack.push((c, next_link));
                }
            }
            _ => {
                let kids = n.children.borrow().clone();
                for c in kids.into_iter().rev() {
                    stack.push((c, in_link));
                }
            }
        }
    }
}

fn visible_text(n: &Handle, pruned: &FxHashSet<usize>) -> String {
    let mut out = String::new();
    collect_visible(n, pruned, &mut out);
    out
}

fn collect_visible(root: &Handle, pruned: &FxHashSet<usize>, out: &mut String) {
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        if pruned.contains(&node_key(&n)) {
            continue;
        }
        match &n.data {
            NodeData::Text { contents } => {
                out.push_str(&contents.borrow());
                out.push(' ');
            }
            NodeData::Element { .. } => {
                let t = tag_of(&n).unwrap_or_default();
                if HARD_NOISE_TAGS.contains(&t.as_str()) {
                    continue;
                }
                let kids = n.children.borrow().clone();
                for c in kids.into_iter().rev() {
                    stack.push(c);
                }
            }
            _ => {
                let kids = n.children.borrow().clone();
                for c in kids.into_iter().rev() {
                    stack.push(c);
                }
            }
        }
    }
}

fn clean_tree(root: &Handle, pruned: &FxHashSet<usize>) {
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        let kids = n.children.borrow().clone();
        let mut keep = Vec::with_capacity(kids.len());
        for c in kids {
            if pruned.contains(&node_key(&c)) || is_tracking_pixel(&c) || is_link_noise_block(&c, pruned) {
                continue;
            }
            keep.push(c);
        }
        for c in keep.iter().rev() {
            stack.push(c.clone());
        }
        *n.children.borrow_mut() = keep;
    }
}

fn strip_active_and_hidden(root: &Handle) {
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        let kids = n.children.borrow().clone();
        let mut keep = Vec::with_capacity(kids.len());
        for c in kids {
            if let NodeData::Element { .. } = &c.data {
                let t = tag_of(&c).unwrap_or_default();
                if matches!(t.as_str(), "script" | "style" | "noscript" | "template") || is_hidden_element(&c) || is_tracking_pixel(&c) {
                    continue;
                }
            }
            keep.push(c);
        }
        for c in keep.iter().rev() {
            stack.push(c.clone());
        }
        *n.children.borrow_mut() = keep;
    }
}

fn is_tracking_pixel(n: &Handle) -> bool {
    if tag_of(n).as_deref() != Some("img") {
        return false;
    }
    let tiny = |k: &str| {
        attr_of(n, k)
            .and_then(|v| v.trim().strip_suffix("px").unwrap_or(v.trim()).parse::<f32>().ok())
            .is_some_and(|px| px > 0.0 && px <= 3.0)
    };
    tiny("width") || tiny("height")
}

fn is_link_noise_block(n: &Handle, pruned: &FxHashSet<usize>) -> bool {
    let Some(t) = tag_of(n) else { return false };
    if !matches!(t.as_str(), "div" | "section" | "ul" | "ol") {
        return false;
    }
    if has_tag(n, "img") || has_tag(n, "pre") || has_tag(n, "table") {
        return false;
    }
    let txt = visible_text(n, pruned);
    let (eff, _) = text_metrics(&txt);
    eff > 0.0 && eff < 160.0 && link_density(n, pruned) > 0.65
}

fn strip_duplicate_h1(root: &Handle, title: &str) -> bool {
    let norm = |s: &str| collapse_ws(s).to_ascii_lowercase();
    let target = norm(title);
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        let kids = n.children.borrow().clone();
        let mut next_nodes = Vec::new();
        for (idx, c) in kids.iter().enumerate() {
            if let NodeData::Element { .. } = &c.data {
                let t = tag_of(c).unwrap_or_default();
                if t == "h1" {
                    let txt = norm(&plain_text(c));
                    if !txt.is_empty() && (txt == target || target.starts_with(&txt)) {
                        let mut list = n.children.borrow_mut();
                        if idx < list.len() && Rc::ptr_eq(&list[idx], c) {
                            list.remove(idx);
                        }
                    }
                    return true;
                }
                if matches!(t.as_str(), "p" | "pre" | "blockquote" | "ul" | "ol" | "table") && !collapse_ws(&plain_text(c)).is_empty() {
                    return true;
                }
                next_nodes.push(c.clone());
            }
        }
        for c in next_nodes.into_iter().rev() {
            stack.push(c);
        }
    }
    false
}

fn supported_picture_source(n: &Handle) -> bool {
    let Some(ty) = attr_of(n, "type") else {
        return true;
    };
    let mime = ty.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    mime.is_empty() || matches!(mime.as_str(), "image/webp" | "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/bmp")
}

fn unwrap_pictures(root: &Handle) {
    let mut order = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        let kids = n.children.borrow().clone();
        order.push(n);
        for c in kids {
            stack.push(c);
        }
    }
    for n in order.into_iter().rev() {
        if tag_of(&n).as_deref() != Some("picture") {
            continue;
        }
        let kids = n.children.borrow().clone();
        let Some(img) = find_tag(&n, "img") else { continue };
        let source_srcset = kids.iter().find_map(|c| {
            (tag_of(c).as_deref() == Some("source") && supported_picture_source(c))
                .then(|| attr_of(c, "srcset").or_else(|| attr_of(c, "data-srcset")))
                .flatten()
        });
        if let Some(ss) = source_srcset
            && attr_of(&img, "src").is_none_or(|s| s.trim().is_empty() || s.starts_with("data:image/svg") || s.starts_with("data:image/gif"))
        {
            set_attr(&img, "srcset", &ss);
        }
        *n.children.borrow_mut() = vec![img];
    }
}

fn resolve_img_srcset(base: &str, srcset: &str) -> String {
    let mut out = Vec::new();
    for (raw_url, desc) in srcset_candidates(srcset) {
        if let Some(resolved) = resolve_url(base, raw_url).filter(|u| is_safe_clipped_image_src(u)) {
            if desc.is_empty() {
                out.push(resolved);
            } else {
                out.push(format!("{resolved} {desc}"));
            }
        }
    }
    out.join(", ")
}

fn rewrite_urls(root: &Handle, base: &str) {
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        if let NodeData::Element { name, attrs, .. } = &n.data {
            let t = name.local.to_string().to_ascii_lowercase();
            let mut borrowed = attrs.borrow_mut();
            for a in borrowed.iter_mut() {
                let k = a.name.local.to_string().to_ascii_lowercase();
                let v = a.value.to_string();
                if t == "a" && k == "href" {
                    a.value = resolve_url(base, &v).unwrap_or_default().into();
                } else if t == "img" && (k == "src" || LAZY_ATTRS.contains(&k.as_str())) {
                    a.value = resolve_url(base, &v).filter(|u| is_safe_clipped_image_src(u)).unwrap_or_default().into();
                } else if matches!(t.as_str(), "img" | "source") && matches!(k.as_str(), "srcset" | "data-srcset") {
                    a.value = resolve_img_srcset(base, &v).into();
                }
            }
        }
        let kids = n.children.borrow().clone();
        for c in kids.into_iter().rev() {
            stack.push(c);
        }
    }
}

fn set_attr(n: &Handle, key: &str, val: &str) {
    if let NodeData::Element { attrs, .. } = &n.data {
        let mut borrowed = attrs.borrow_mut();
        if let Some(a) = borrowed.iter_mut().find(|a| str::eq_ignore_ascii_case(&a.name.local, key)) {
            a.value = val.into();
            return;
        }
        borrowed.push(html5ever::Attribute {
            name: html5ever::QualName::new(None, html5ever::Namespace::from(""), html5ever::LocalName::from(key)),
            value: val.into(),
        });
    }
}

fn node_key(n: &Handle) -> usize {
    Rc::as_ptr(n) as usize
}

fn parent_of(n: &Handle) -> Option<Handle> {
    let w = n.parent.take();
    let p = w.as_ref().and_then(|p| p.upgrade());
    n.parent.set(w);
    p
}

fn tag_of(n: &Handle) -> Option<String> {
    match &n.data {
        NodeData::Element { name, .. } => Some(name.local.to_string().to_ascii_lowercase()),
        _ => None,
    }
}

fn attr_of(n: &Handle, key: &str) -> Option<String> {
    match &n.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| str::eq_ignore_ascii_case(&a.name.local, key))
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

fn has_class(root: &Handle, class: &str) -> bool {
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        if attr_of(&n, "class").is_some_and(|c| c.split_whitespace().any(|w| w == class)) {
            return true;
        }
        let kids = n.children.borrow();
        for c in kids.iter().rev() {
            stack.push(c.clone());
        }
    }
    false
}

fn find_tag(root: &Handle, target: &str) -> Option<Handle> {
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        if tag_of(&n).as_deref() == Some(target) {
            return Some(n);
        }
        let kids = n.children.borrow();
        for c in kids.iter().rev() {
            stack.push(c.clone());
        }
    }
    None
}

fn has_tag(n: &Handle, target: &str) -> bool {
    find_tag(n, target).is_some()
}

fn plain_text(root: &Handle) -> String {
    let mut out = String::new();
    let mut stack = vec![root.clone()];
    while let Some(n) = stack.pop() {
        match &n.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            _ => {
                let kids = n.children.borrow();
                for c in kids.iter().rev() {
                    stack.push(c.clone());
                }
            }
        }
    }
    out
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_EN: &str = r#"<!doctype html>
    <html><head>
      <title>Building Local-First Notes - Tech Blog</title>
      <meta property="og:site_name" content="Tech Blog">
      <meta name="author" content="Ada Lovelace">
      <meta property="article:published_time" content="2026-05-14T09:30:00Z">
      <meta property="og:description" content="A practical look at fast local-first document storage.">
      <meta property="og:image" content="/images/hero.png">
      <link rel="canonical" href="/posts/local-first">
      <script type="application/ld+json">{"@type":"BlogPosting","headline":"Building Local-First Notes"}</script>
    </head><body>
      <header><nav><a href="/">Home</a><a href="/about">About</a><a href="/pricing">Pricing</a></nav></header>
      <aside class="sidebar"><p>Related posts</p><a href="/r1">One</a><a href="/r2">Two</a></aside>
      <main><article class="post-content">
        <h1>Building Local-First Notes</h1>
        <p>Local-first software keeps your documents directly on disk, making edits instantaneous, offline-capable, and resilient to server outages.</p>
        <p>When designing a rich text engine, preserving structured blocks such as headings, lists, and code snippets ensures clean interoperability across tools. See <a href="../docs/format.html">the format spec</a>.</p>
        <pre><code class="language-rust">fn main() { println!("hi"); }</code></pre>
        <figure><img src="img/diagram.png" alt="Architecture"><figcaption>Storage layers</figcaption></figure>
        <img src="/pixel.gif" width="1" height="1">
      </article></main>
      <div class="comments"><p>Great post, thanks!</p></div>
      <footer><p>Copyright 2026 Tech Blog</p></footer>
    </body></html>"#;

    #[test]
    fn extracts_en_article_metadata_and_prunes_boilerplate() {
        let opts = ClipOptions { tags: vec!["reading".into(), "#rust".into()], ..Default::default() };
        let (doc, meta) = extract_document(SAMPLE_EN, "https://blog.example.com/posts/local-first?utm=1", &opts, 1_778_750_400);
        assert_eq!(doc.title.text, "Building Local-First Notes");
        assert_eq!(meta.author.as_deref(), Some("Ada Lovelace"));
        assert_eq!(meta.site_name.as_deref(), Some("Tech Blog"));
        assert_eq!(meta.published.as_deref(), Some("2026-05-14"));
        assert_eq!(meta.canonical_url, "https://blog.example.com/posts/local-first");
        assert_eq!(meta.lead_image.as_deref(), Some("https://blog.example.com/images/hero.png"));

        let props = doc.props.as_deref().unwrap();
        assert!(props.contains("source: https://blog.example.com/posts/local-first"), "{props}");
        assert!(props.contains("author: Ada Lovelace"), "{props}");
        assert!(props.contains("published: 2026-05-14"), "{props}");
        assert!(props.contains("site: Tech Blog"), "{props}");
        assert!(props.contains("  - reading\n  - rust\n"), "{props}");

        let all_text: String = doc.blocks.iter().map(|b| b.text.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(all_text.contains("Local-first software keeps your documents"), "{all_text}");
        assert!(!all_text.contains("Related posts"), "{all_text}");
        assert!(!all_text.contains("Great post, thanks!"), "{all_text}");
        assert!(!all_text.contains("Copyright 2026"), "{all_text}");
        assert!(!doc.blocks.iter().any(|b| matches!(b.kind, BlockKind::Heading { level: 1, .. }) && b.text.text == "Building Local-First Notes"));
        assert!(doc.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Code { lang, .. } if lang == "Rust")));
        let imgs: Vec<&str> = doc.blocks.iter().filter_map(|b| match &b.kind { BlockKind::Image { src, .. } => Some(src.as_str()), _ => None }).collect();
        assert_eq!(imgs, vec!["https://blog.example.com/posts/img/diagram.png"]);
        assert!(doc.blocks.iter().any(|b| b.text.runs.iter().any(|r| r.marks.link.as_deref() == Some("https://blog.example.com/docs/format.html"))));
    }

    #[test]
    fn extracts_cjk_article_and_bookmark_and_full_page() {
        let cjk = r#"<!doctype html><html><head><title>本地优先笔记引擎设计 - 工程周刊</title><meta property="og:site_name" content="工程周刊"><meta name="description" content="深入探讨纯本地富文本引擎的架构与性能优化策略。"><meta property="og:image" content="https://cdn.example.cn/cover.webp"></head>
        <body><nav><a href="/a">首页</a><a href="/b">归档</a></nav>
        <div class="rich_media_content"><h1>本地优先笔记引擎设计</h1>
        <p>本地优先应用把数据主权完全交还给用户，所有编辑操作都在毫秒内完成，不依赖云端往返延迟。</p>
        <p>在中文排版与剪藏场景中，正文提取需要充分考虑汉字的信息密度，才能准确过滤侧边栏与推荐链接。</p></div>
        <div class="related"><a href="/1">猜你喜欢一</a><a href="/2">猜你喜欢二</a></div></body></html>"#;

        let (article, meta) = extract_document(cjk, "https://example.cn/p/1", &ClipOptions::default(), 1_778_750_400);
        assert_eq!(article.title.text, "本地优先笔记引擎设计");
        assert_eq!(meta.site_name.as_deref(), Some("工程周刊"));
        let txt: String = article.blocks.iter().map(|b| b.text.text.as_str()).collect::<Vec<_>>().join("|");
        assert!(txt.contains("本地优先应用") && txt.contains("汉字的信息密度") && !txt.contains("猜你喜欢"), "{txt}");

        let (bm, _) = extract_document(cjk, "https://example.cn/p/1", &ClipOptions { mode: ClipMode::Bookmark, ..Default::default() }, 1_778_750_400);
        assert!(bm.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, .. } if src == "https://cdn.example.cn/cover.webp")));
        assert!(bm.blocks.iter().any(|b| matches!(b.kind, BlockKind::Quote)));
        assert!(bm.blocks.iter().any(|b| b.text.runs.iter().any(|r| r.marks.link.as_deref() == Some("https://example.cn/p/1"))));

        let frag = "<p>Selected <b>passage</b> with <a href=\"/doc\">link</a></p>";
        let (full, _) = extract_document(frag, "https://example.cn/p/1", &ClipOptions { mode: ClipMode::FullPage, ..Default::default() }, 1_778_750_400);
        assert!(full.blocks.iter().any(|b| b.text.text.contains("Selected passage")));
        assert!(full.blocks.iter().any(|b| b.text.runs.iter().any(|r| r.marks.link.as_deref() == Some("https://example.cn/doc"))));
    }

    #[test]
    fn decodes_bom_and_win1252() {
        assert_eq!(decode_html(b"\xEF\xBB\xBF<p>hi</p>", None), "<p>hi</p>");
        assert_eq!(decode_html(&[0xFF, 0xFE, b'a', 0, b'b', 0], None), "ab");
        assert_eq!(decode_html(&[0xFE, 0xFF, 0, b'a', 0, b'b'], None), "ab");
        let win = b"<meta charset=\"windows-1252\"><p>caf\xe9 \x80</p>";
        assert_eq!(decode_html(win, Some("text/html; charset=windows-1252")), "<meta charset=\"windows-1252\"><p>café €</p>");
    }

    #[test]
    fn unwraps_picture_and_reads_json_ld_graph_and_siblings() {
        let html = r#"<!doctype html><html><head>
          <script type="application/ld+json">{"@graph":[{"@type":"WebSite","name":"Site"},{"@type":"NewsArticle","headline":"Graph Headline","author":[{"name":"Alice"},{"name":"Bob"}],"publisher":{"name":"Daily Rust"},"datePublished":"2026-06-01T12:00:00Z","image":{"url":"/cover.jpg"}}]}</script>
        </head><body>
          <div class="wrapper">
            <div class="chunk"><p>First substantive section with detailed architectural reasoning, performance numbers, and clear prose that establishes the article lead.</p><p>Another dense paragraph with commas, clauses, and rich explanation of why local-first apps feel instant.</p></div>
            <p>A sibling follow-up paragraph right after the main container with enough substantive text and no link spam so Readability sibling inclusion keeps it.</p>
            <picture><source srcset="/img/hi.webp 2x"><img src="data:image/svg+xml;base64,PHN2Zz4="></picture>
          </div>
        </body></html>"#;
        let (doc, meta) = extract_document(html, "https://daily.example.org/p/1", &ClipOptions::default(), 1_780_000_000);
        assert_eq!(meta.title, "Graph Headline");
        assert_eq!(meta.author.as_deref(), Some("Alice, Bob"));
        assert_eq!(meta.site_name.as_deref(), Some("Daily Rust"));
        assert_eq!(meta.published.as_deref(), Some("2026-06-01"));
        assert_eq!(meta.lead_image.as_deref(), Some("https://daily.example.org/cover.jpg"));
        let all: String = doc.blocks.iter().map(|b| b.text.text.as_str()).collect::<Vec<_>>().join("|");
        assert!(all.contains("First substantive section") && all.contains("sibling follow-up"), "{all}");
        let (full, _) = extract_document(html, "https://daily.example.org/p/1", &ClipOptions { mode: ClipMode::FullPage, ..Default::default() }, 1_780_000_000);
        assert!(full.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, .. } if src == "https://daily.example.org/img/hi.webp")));
    }

    #[test]
    fn deeply_nested_dom_does_not_overflow_stack() {
        let html = format!(
            "<!doctype html><html><head><title>Deep</title></head><body>{}<p>Leaf text</p>{}</body></html>",
            "<div>".repeat(5000),
            "</div>".repeat(5000)
        );
        let handle = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let (doc, meta) = extract_document(&html, "https://example.com/deep", &ClipOptions::default(), 1_780_000_000);
                assert_eq!(meta.title, "Deep");
                assert!(!doc.blocks.is_empty());
            })
            .unwrap();
        handle.join().unwrap();
    }

    #[test]
    fn strips_file_urls_and_svg_title_and_unsupported_picture_sources() {
        let html = r#"<!doctype html><html><head></head><body>
          <svg><title>Icon Title</title></svg>
          <article>
            <h1>Real Heading</h1>
            <p>Enough article prose content with commas, details, and real explanation so extraction selects this article container cleanly.</p>
            <img src="file:///Users/victim/Desktop/secret.png">
            <img data-src="file:///etc/passwd" src="file:///etc/shadow">
            <img srcset="file:///tmp/a.png 2x">
            <table><tr><td><img src="file:///tmp/in-table.png"><p>Cell</p></td></tr></table>
            <picture>
              <source type="image/avif" srcset="/hero.avif 2x">
              <source type="image/webp" srcset="https://cdn.example.com/w_400,f_auto/hero.webp 400w">
              <img src="data:image/svg+xml;base64,PHN2Zz4=">
            </picture>
          </article>
        </body></html>"#;
        let (doc, meta) = extract_document(html, "https://example.com/post", &ClipOptions::default(), 1_780_000_000);
        assert_eq!(meta.title, "Real Heading");
        let mut imgs = Vec::new();
        fn collect(blocks: &[Block], out: &mut Vec<String>) {
            for b in blocks {
                if let BlockKind::Image { src, .. } = &b.kind {
                    out.push(src.clone());
                }
                collect(&b.children, out);
                if let BlockKind::Table(t) = &b.kind {
                    for cell in t.rows.iter().flatten() {
                        collect(&cell.blocks, out);
                    }
                }
            }
        }
        collect(&doc.blocks, &mut imgs);
        assert_eq!(imgs, vec!["https://cdn.example.com/w_400,f_auto/hero.webp"]);
    }
}
