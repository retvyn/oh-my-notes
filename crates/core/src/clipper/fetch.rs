use crate::clipper::extract::decode_html;
use crate::clipper::url::{ParsedUrl, check_host_dns_if_resolvable, is_forbidden_ip, parse_http_url, resolve_url, validate_fetch_url};
use crate::clipper::{ClipError, ImageReport};
use crate::model::{Block, BlockKind};
use crate::remote::proxy;
use crate::vfs::PathExt as _;
use rustc_hash::{FxHashMap, FxHashSet};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

pub const MAX_HTML_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_TOTAL_IMAGE_BYTES: u64 = 40 * 1024 * 1024;
pub const MAX_IMAGES: usize = 40;
const MAX_WORKERS: usize = 4;
const MAX_PAGE_REDIRECTS: usize = 5;
const MAX_IMAGE_REDIRECTS: usize = 3;
const TOTAL_IMAGE_BUDGET: Duration = Duration::from_secs(30);
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

pub struct FetchedPage {
    pub final_url: String,
    pub html: String,
}

fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::SeqCst))
}

#[derive(Debug)]
struct SafeResolver {
    allow_private: bool,
    blocked: Arc<Mutex<Option<String>>>,
}

impl Resolver for SafeResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addrs = DefaultResolver::default().resolve(uri, config, timeout)?;
        if !self.allow_private {
            let host = uri.host().unwrap_or("");
            for addr in &addrs {
                if is_forbidden_ip(addr.ip()) {
                    let msg = format!("blocked resolved address {} for {host}", addr.ip());
                    if let Ok(mut b) = self.blocked.lock() {
                        *b = Some(msg);
                    }
                    return Err(ureq::Error::Io(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "blocked private or local IP",
                    )));
                }
            }
        }
        Ok(addrs)
    }
}

fn build_agent(
    way: &Option<String>,
    allow_private: bool,
    connect: u64,
    read: u64,
    total: u64,
) -> Result<(ureq::Agent, Arc<Mutex<Option<String>>>), ClipError> {
    let proxy = match way {
        Some(p) => Some(ureq::Proxy::new(p).map_err(|e| ClipError::Network(format!("{p}: {e}")))?),
        None => None,
    };
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(proxy)
        .timeout_connect(Some(Duration::from_secs(connect)))
        .timeout_per_read(Some(Duration::from_secs(read)))
        .timeout_global(Some(Duration::from_secs(total)))
        .build();
    let blocked = Arc::new(Mutex::new(None));
    let agent = if way.is_none() {
        ureq::Agent::with_parts(
            config,
            DefaultConnector::default(),
            SafeResolver { allow_private, blocked: blocked.clone() },
        )
    } else {
        config.into()
    };
    Ok((agent, blocked))
}

fn take_blocked(blocked: &Mutex<Option<String>>) -> Option<String> {
    blocked.lock().ok().and_then(|mut b| b.take())
}

fn percent_encode_ascii_url(s: &str) -> String {
    if s.bytes().all(|b| (0x21..=0x7E).contains(&b)) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if (0x21..=0x7E).contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn same_origin(a: &ParsedUrl, b: &ParsedUrl) -> bool {
    a.scheme == b.scheme && a.host == b.host && a.effective_port() == b.effective_port()
}

fn referer_for_hop(page: Option<&ParsedUrl>, target: &ParsedUrl, origin_only: bool) -> Option<String> {
    let page = page?;
    if page.scheme == "https" && target.scheme == "http" {
        return None;
    }
    let raw = if !origin_only && same_origin(page, target) {
        page.without_fragment()
    } else {
        format!("{}/", page.origin())
    };
    let encoded = percent_encode_ascii_url(&raw);
    ureq::http::HeaderValue::from_str(&encoded).is_ok().then_some(encoded)
}

fn ways_for(allow_private: bool) -> Vec<Option<String>> {
    if allow_private { vec![None] } else { proxy::route().ways() }
}

fn is_connect_err(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::*;
    match e {
        ureq::Error::ConnectionFailed | ureq::Error::HostNotFound | ureq::Error::ConnectProxyFailed(_) | ureq::Error::InvalidProxyUrl => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Connect | ureq::Timeout::Resolve),
        ureq::Error::Io(io) => matches!(io.kind(), ConnectionRefused | ConnectionReset | TimedOut | HostUnreachable | NetworkUnreachable),
        _ => false,
    }
}

pub fn fetch_html_page(url: &str, allow_private: bool, cancel: Option<&AtomicBool>) -> Result<FetchedPage, ClipError> {
    let ways = ways_for(allow_private);
    let mut last_err = None;
    for way in ways {
        match fetch_page_via(&way, url, allow_private, cancel) {
            Ok(page) => return Ok(page),
            Err((err, true)) => last_err = Some(err),
            Err((err, false)) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| ClipError::Network("request failed".into())))
}

fn fetch_page_via(way: &Option<String>, start_url: &str, allow_private: bool, cancel: Option<&AtomicBool>) -> Result<FetchedPage, (ClipError, bool)> {
    let (agent, blocked) = build_agent(way, allow_private, 10, 15, 25).map_err(|e| (e, true))?;
    let mut cur_url = start_url.trim().to_string();
    for hop in 0..=MAX_PAGE_REDIRECTS {
        if cancelled(cancel) {
            return Err((ClipError::Cancelled, false));
        }
        let parsed = validate_hop(&cur_url, way.is_none(), allow_private).map_err(|e| (e, false))?;
        cur_url = parsed.to_url();
        let req_uri = percent_encode_ascii_url(&parsed.without_fragment());
        let req = ureq::http::Request::builder()
            .method("GET")
            .uri(&req_uri)
            .header("User-Agent", USER_AGENT)
            .header("Accept", "text/html,application/xhtml+xml;q=0.9,text/plain;q=0.5,*/*;q=0.1")
            .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
            .header("Accept-Encoding", "gzip, identity")
            .body(())
            .map_err(|e| (ClipError::InvalidUrl(e.to_string()), false))?;
        let mut resp = match agent.run(req) {
            Ok(r) => r,
            Err(e) => {
                if let Some(msg) = take_blocked(&blocked) {
                    return Err((ClipError::BlockedUrl(msg), false));
                }
                return Err((ClipError::Network(e.to_string()), is_connect_err(&e)));
            }
        };
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_PAGE_REDIRECTS {
                return Err((ClipError::Network("too many redirects".into()), false));
            }
            let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(|| (ClipError::Network("redirect without Location header".into()), false))?;
            let next = resolve_url(&cur_url, loc).filter(|u| u.starts_with("http://") || u.starts_with("https://")).ok_or_else(|| (ClipError::BlockedUrl(format!("invalid redirect target: {loc}")), false))?;
            cur_url = next;
            continue;
        }
        if !(200..300).contains(&status) {
            return Err((ClipError::HttpStatus(status, cur_url), false));
        }
        let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).map(str::to_string);
        if let Some(ref ct_str) = ct && !is_html_content_type(ct_str) {
            return Err((ClipError::UnsupportedContent(ct_str.clone()), false));
        }
        let gzip = resp.headers().get("content-encoding").and_then(|v| v.to_str().ok()).is_some_and(|v| v.to_ascii_lowercase().contains("gzip"));
        let mut reader = resp.body_mut().with_config().limit(MAX_HTML_BYTES + 2).reader();
        let raw = read_bounded_body(&mut reader, MAX_HTML_BYTES, cancel).map_err(|e| (e, false))?;
        let decoded = if gzip { gunzip_bounded(&raw, MAX_HTML_BYTES, cancel).map_err(|e| (e, false))? } else { raw };
        let html = decode_html(&decoded, ct.as_deref());
        return Ok(FetchedPage { final_url: cur_url, html });
    }
    Err((ClipError::Network("too many redirects".into()), false))
}

fn validate_hop(url: &str, direct: bool, allow_private: bool) -> Result<ParsedUrl, ClipError> {
    let parsed = validate_fetch_url(url, allow_private).map_err(|m| {
        if m.starts_with("blocked") { ClipError::BlockedUrl(m) } else { ClipError::InvalidUrl(m) }
    })?;
    if !direct && !allow_private {
        check_host_dns_if_resolvable(&parsed).map_err(ClipError::BlockedUrl)?;
    }
    Ok(parsed)
}

fn is_html_content_type(ct: &str) -> bool {
    let mime = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    mime.is_empty()
        || matches!(mime.as_str(), "text/html" | "application/xhtml+xml" | "text/plain" | "text/xml" | "application/xml")
}

fn read_bounded_body(reader: &mut dyn Read, limit: u64, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, ClipError> {
    let mut out = Vec::new();
    let mut limited = reader.take(limit + 1);
    let mut buf = [0u8; 32 * 1024];
    loop {
        if cancelled(cancel) {
            return Err(ClipError::Cancelled);
        }
        match limited.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() as u64 > limit {
                    return Err(ClipError::TooLarge(limit));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(ClipError::Network(e.to_string())),
        }
    }
    Ok(out)
}

fn gunzip_bounded(raw: &[u8], limit: u64, cancel: Option<&AtomicBool>) -> Result<Vec<u8>, ClipError> {
    let mut dec = flate2::read::MultiGzDecoder::new(raw);
    read_bounded_body(&mut dec, limit, cancel)
}

pub fn localize_images(blocks: &mut [Block], page_url: &str, vault_root: &Path, allow_private: bool, cancel: Option<&AtomicBool>) -> ImageReport {
    let absorbed = crate::data_images::absorb(blocks, vault_root);
    let mut seen = FxHashSet::default();
    let mut remote = Vec::new();
    collect_remote_images(blocks, &mut seen, &mut remote);
    if remote.is_empty() {
        return ImageReport { saved: absorbed, failed: 0, skipped: 0 };
    }
    let skipped = remote.len().saturating_sub(MAX_IMAGES);
    remote.truncate(MAX_IMAGES);

    let assets_dir = crate::store::Store::assets_in(vault_root);
    if crate::vfs::create_dir_all(&assets_dir).is_err() || !assets_dir.fs_symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return ImageReport { saved: absorbed, failed: remote.len(), skipped };
    }
    let assets_name = assets_dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let ways = ways_for(allow_private);
    let page_parsed = parse_http_url(page_url).ok();
    let next = AtomicUsize::new(0);
    let total_bytes = AtomicU64::new(0);
    let deadline = Instant::now() + TOTAL_IMAGE_BUDGET;
    let mapped: Mutex<FxHashMap<String, String>> = Mutex::new(FxHashMap::default());
    let failed = AtomicUsize::new(0);
    let workers = MAX_WORKERS.min(remote.len());

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let remote_ref = &remote;
                let ways_ref = &ways;
                let assets_dir_ref = &assets_dir;
                let assets_name_ref = &assets_name;
                let mapped_ref = &mapped;
                let failed_ref = &failed;
                let next_ref = &next;
                let total_ref = &total_bytes;
                let page_ref = page_parsed.as_ref();
                loop {
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= remote_ref.len() {
                        break;
                    }
                    if cancelled(cancel) || Instant::now() >= deadline || total_ref.load(Ordering::Relaxed) >= MAX_TOTAL_IMAGE_BYTES {
                        failed_ref.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let url = &remote_ref[idx];
                    match download_image_bytes(url, page_ref, ways_ref, allow_private, cancel) {
                        Some((bytes, ext)) => {
                            let reserved = total_ref
                                .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                                    let next = cur.checked_add(bytes.len() as u64)?;
                                    (next <= MAX_TOTAL_IMAGE_BYTES).then_some(next)
                                })
                                .is_ok();
                            if !reserved {
                                failed_ref.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                            if let Some(rel) = write_clip_asset(assets_dir_ref, assets_name_ref, &bytes, ext) {
                                if let Ok(mut g) = mapped_ref.lock() {
                                    g.insert(url.clone(), rel);
                                }
                            } else {
                                failed_ref.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        None => {
                            failed_ref.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
    });

    let map = mapped.into_inner().unwrap_or_default();
    let localized = map.len();
    if !map.is_empty() {
        rewrite_image_blocks(blocks, &map);
    }
    ImageReport {
        saved: absorbed + localized,
        failed: failed.load(Ordering::Relaxed),
        skipped,
    }
}

fn collect_remote_images(blocks: &[Block], seen: &mut FxHashSet<String>, out: &mut Vec<String>) {
    for b in blocks {
        if let BlockKind::Image { src, .. } = &b.kind
            && (src.starts_with("http://") || src.starts_with("https://"))
            && seen.insert(src.clone())
        {
            out.push(src.clone());
        }
        collect_remote_images(&b.children, seen, out);
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                collect_remote_images(&cell.blocks, seen, out);
            }
        }
    }
}

fn rewrite_image_blocks(blocks: &mut [Block], map: &FxHashMap<String, String>) {
    for b in blocks.iter_mut() {
        if let BlockKind::Image { src_kind, src, .. } = &mut b.kind
            && let Some(local) = map.get(src)
        {
            *src = local.clone();
            *src_kind = "src".into();
        }
        rewrite_image_blocks(&mut b.children, map);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                rewrite_image_blocks(&mut cell.blocks, map);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefererMode {
    SameOriginFull,
    OriginOnly,
    None,
}

fn download_image_bytes(
    url: &str,
    page: Option<&ParsedUrl>,
    ways: &[Option<String>],
    allow_private: bool,
    cancel: Option<&AtomicBool>,
) -> Option<(Vec<u8>, &'static str)> {
    let target = parse_http_url(url).ok();
    let mut modes = Vec::with_capacity(3);
    if let (Some(p), Some(t)) = (page, target.as_ref())
        && !(p.scheme == "https" && t.scheme == "http")
    {
        if same_origin(p, t) {
            modes.push(RefererMode::SameOriginFull);
        }
        modes.push(RefererMode::OriginOnly);
    }
    modes.push(RefererMode::None);
    for mode in modes {
        for way in ways {
            if cancelled(cancel) {
                return None;
            }
            match fetch_image_once(way, url, page, mode, allow_private, cancel) {
                ImageAttempt::Ok(bytes, ext) => return Some((bytes, ext)),
                ImageAttempt::RetryReferer => break,
                ImageAttempt::RetryWay => continue,
                ImageAttempt::Stop => return None,
            }
        }
    }
    None
}

enum ImageAttempt {
    Ok(Vec<u8>, &'static str),
    RetryReferer,
    RetryWay,
    Stop,
}

fn fetch_image_once(
    way: &Option<String>,
    start_url: &str,
    page: Option<&ParsedUrl>,
    referer_mode: RefererMode,
    allow_private: bool,
    cancel: Option<&AtomicBool>,
) -> ImageAttempt {
    let Ok((agent, blocked)) = build_agent(way, allow_private, 8, 10, 12) else {
        return ImageAttempt::RetryWay;
    };
    let mut cur_url = start_url.to_string();
    for hop in 0..=MAX_IMAGE_REDIRECTS {
        if cancelled(cancel) {
            return ImageAttempt::Stop;
        }
        let Ok(parsed) = validate_hop(&cur_url, way.is_none(), allow_private) else {
            return ImageAttempt::Stop;
        };
        cur_url = parsed.to_url();
        let req_uri = percent_encode_ascii_url(&parsed.without_fragment());
        let mut builder = ureq::http::Request::builder()
            .method("GET")
            .uri(&req_uri)
            .header("User-Agent", USER_AGENT)
            .header("Accept", "image/webp,image/png,image/jpeg,image/gif,image/bmp,image/*;q=0.8");
        if referer_mode != RefererMode::None
            && let Some(r) = referer_for_hop(page, &parsed, referer_mode == RefererMode::OriginOnly)
        {
            builder = builder.header("Referer", r);
        }
        let Ok(req) = builder.body(()) else {
            return ImageAttempt::Stop;
        };
        let mut resp = match agent.run(req) {
            Ok(r) => r,
            Err(_) if take_blocked(&blocked).is_some() => return ImageAttempt::Stop,
            Err(e) if is_connect_err(&e) => return ImageAttempt::RetryWay,
            Err(_) => return ImageAttempt::Stop,
        };
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_IMAGE_REDIRECTS {
                return ImageAttempt::Stop;
            }
            let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok()) else {
                return ImageAttempt::Stop;
            };
            let Some(next) = resolve_url(&cur_url, loc).filter(|u| u.starts_with("http://") || u.starts_with("https://")) else {
                return ImageAttempt::Stop;
            };
            cur_url = next;
            continue;
        }
        if matches!(status, 401 | 403) {
            return ImageAttempt::RetryReferer;
        }
        if !(200..300).contains(&status) {
            return ImageAttempt::Stop;
        }
        let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        let ct_mime = ct.split(';').next().unwrap_or("").trim();
        if matches!(ct_mime, "text/html" | "text/plain" | "application/json" | "image/svg+xml" | "application/xhtml+xml") {
            return ImageAttempt::Stop;
        }
        let mut reader = resp.body_mut().with_config().limit(MAX_IMAGE_BYTES + 2).reader();
        let Ok(bytes) = read_bounded_body(&mut reader, MAX_IMAGE_BYTES, cancel) else {
            return ImageAttempt::Stop;
        };
        let Some(ext) = crate::data_images::sniff(&bytes) else {
            return ImageAttempt::Stop;
        };
        return ImageAttempt::Ok(bytes, ext);
    }
    ImageAttempt::Stop
}

fn write_clip_asset(assets_dir: &Path, assets_name: &str, bytes: &[u8], ext: &str) -> Option<String> {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        hex.push_str(&format!("{b:02x}"));
    }
    let name = format!("clip-{hex}.{ext}");
    let path = assets_dir.join(&name);
    let ready = match path.fs_symlink_metadata() {
        Ok(m) => m.is_file(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => crate::store::write_atomic(&path, bytes).is_ok(),
        _ => false,
    };
    ready.then(|| format!("{assets_name}/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipper::{ClipOptions, clip_url, localize_clipped_images};
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    const PNG_BYTES: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01";

    fn spawn_server(handler: impl Fn(&str, &[(String, String)]) -> (u16, Vec<(&'static str, String)>, Vec<u8>) + Send + Sync + 'static) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = std::sync::Arc::new(handler);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let h = handler.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(&stream);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).is_err() {
                        return;
                    }
                    let path = req_line.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let mut headers = Vec::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                            break;
                        }
                        if let Some((k, v)) = line.split_once(':') {
                            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                        }
                    }
                    let (status, resp_headers, body) = h(&path, &headers);
                    let mut out = format!("HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                    for (k, v) in resp_headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    let mut w = &stream;
                    let _ = w.write_all(out.as_bytes());
                    let _ = w.write_all(&body);
                });
            }
        });
        format!("http://127.0.0.1:{}", addr.port())
    }

    #[test]
    fn fetches_gzip_page_and_localizes_images_with_fallback() {
        let base = spawn_server(|path, headers| match path {
            "/article" => {
                let html = r#"<html><head><title>Gzip Test</title></head><body><article><h1>Gzip Test</h1><p>This is a full test paragraph with enough content to pass extraction scoring easily, plus an image below.</p><img src="/img/ok.png"><img src="/img/ref.png"><img src="/img/missing.png"></article></body></html>"#;
                let mut enc = GzEncoder::new(Vec::new(), Compression::default());
                enc.write_all(html.as_bytes()).unwrap();
                let gz = enc.finish().unwrap();
                (200, vec![("Content-Type", "text/html; charset=utf-8".into()), ("Content-Encoding", "gzip".into())], gz)
            }
            "/img/ok.png" => (200, vec![("Content-Type", "image/png".into())], PNG_BYTES.to_vec()),
            "/img/ref.png" => {
                let has_ref = headers.iter().any(|(k, v)| k == "referer" && v.contains("/article"));
                if has_ref {
                    (403, vec![("Content-Type", "text/plain".into())], b"no hotlink".to_vec())
                } else {
                    (200, vec![("Content-Type", "image/png".into())], b"\x89PNG\r\n\x1a\nsecond".to_vec())
                }
            }
            _ => (404, vec![("Content-Type", "text/plain".into())], b"missing".to_vec()),
        });

        let opts = ClipOptions { allow_private: true, ..Default::default() };
        let mut note = clip_url(&format!("{base}/article"), &opts, None).unwrap();
        assert_eq!(note.doc.title.text, "Gzip Test");

        let dir = crate::vfs::TestDir::new("clip-fetch");
        std::fs::create_dir_all(&dir).unwrap();
        let report = localize_clipped_images(&mut note, &dir, &opts, None);
        assert_eq!((report.saved, report.failed, report.skipped), (2, 1, 0), "{report:?}");

        let srcs: Vec<String> = note.doc.blocks.iter().filter_map(|b| match &b.kind { BlockKind::Image { src, .. } => Some(src.clone()), _ => None }).collect();
        assert_eq!(srcs.len(), 3, "{srcs:?}");
        assert!(srcs[0].starts_with(".assets/clip-") && srcs[0].ends_with(".png"), "{srcs:?}");
        assert!(srcs[1].starts_with(".assets/clip-") && srcs[1].ends_with(".png"), "{srcs:?}");
        assert_eq!(srcs[2], format!("{base}/img/missing.png"));
        assert!(dir.join(&srcs[0]).exists());
        assert!(dir.join(&srcs[1]).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_non_html_and_oversized_and_ssrf_redirects() {
        let base = spawn_server(|path, _| match path {
            "/pdf" => (200, vec![("Content-Type", "application/pdf".into())], b"%PDF-1.7".to_vec()),
            "/redir-local" => (302, vec![("Location", "http://169.254.169.254/latest/meta-data/".into())], vec![]),
            "/huge" => (200, vec![("Content-Type", "text/html".into())], vec![b'a'; (MAX_HTML_BYTES + 1024) as usize]),
            _ => (404, vec![], vec![]),
        });

        let opts_priv = ClipOptions { allow_private: true, ..Default::default() };
        assert!(matches!(clip_url(&format!("{base}/pdf"), &opts_priv, None), Err(ClipError::UnsupportedContent(_))));
        assert!(matches!(clip_url(&format!("{base}/huge"), &opts_priv, None), Err(ClipError::TooLarge(_))));

        let opts_pub = ClipOptions::default();
        assert!(matches!(clip_url(&format!("{base}/article"), &opts_pub, None), Err(ClipError::BlockedUrl(_))));
        assert!(matches!(fetch_page_via(&None, &format!("{base}/redir-local"), false, None), Err((ClipError::BlockedUrl(_), false))));

        let cancel = AtomicBool::new(true);
        assert!(matches!(clip_url(&format!("{base}/pdf"), &opts_priv, Some(&cancel)), Err(ClipError::Cancelled)));
    }

    #[test]
    fn refuses_svg_and_html_images_during_localization() {
        let base = spawn_server(|path, _| match path {
            "/svg" => (200, vec![("Content-Type", "image/svg+xml".into())], b"<svg><script>alert(1)</script></svg>".to_vec()),
            "/fake-png" => (200, vec![("Content-Type", "image/png".into())], b"<html>not a png</html>".to_vec()),
            _ => (404, vec![], vec![]),
        });
        let html = format!("<html><body><article><p>Paragraph with plenty of words so extraction passes cleanly with images below.</p><img src=\"{base}/svg\"><img src=\"{base}/fake-png\"></article></body></html>");
        let opts = ClipOptions { allow_private: true, ..Default::default() };
        let mut note = crate::clipper::clip_html(&html, &format!("{base}/p"), &opts).unwrap();
        let dir = crate::vfs::TestDir::new("clip-bad-img");
        std::fs::create_dir_all(&dir).unwrap();
        let report = localize_clipped_images(&mut note, &dir, &opts, None);
        assert_eq!((report.saved, report.failed), (0, 2), "{report:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_strict_referer_policy_and_localizes_images_on_cjk_urls() {
        let https_page = parse_http_url("https://docs.example.com/private/文章?token=secret#frag").unwrap();
        let same_img = parse_http_url("https://docs.example.com/img/a.png").unwrap();
        let cross_img = parse_http_url("https://cdn.other.net/img/a.png").unwrap();
        let http_img = parse_http_url("http://docs.example.com/img/a.png").unwrap();

        let same_ref = referer_for_hop(Some(&https_page), &same_img, false).unwrap();
        assert!(!same_ref.contains("#frag") && same_ref.contains("%E6%96%87%E7%AB%A0") && same_ref.is_ascii(), "{same_ref}");
        assert_eq!(referer_for_hop(Some(&https_page), &cross_img, false).as_deref(), Some("https://docs.example.com/"));
        assert_eq!(referer_for_hop(Some(&https_page), &http_img, false), None);

        let base = spawn_server(|path, headers| match path {
            "/img/cjk.png" => {
                let ref_ok = headers.iter().any(|(k, v)| k == "referer" && v.contains("%E4%BA%BA%E5%B7%A5") && !v.contains('#'));
                if ref_ok {
                    (200, vec![("Content-Type", "image/png".into())], PNG_BYTES.to_vec())
                } else {
                    (403, vec![("Content-Type", "text/plain".into())], b"bad referer".to_vec())
                }
            }
            _ => (404, vec![], vec![]),
        });
        let html = format!("<html><body><article><p>CJK page with image and plenty of body words so extraction keeps everything cleanly.</p><img src=\"{base}/img/cjk.png\"></article></body></html>");
        let opts = ClipOptions { allow_private: true, ..Default::default() };
        let mut note = crate::clipper::clip_html(&html, &format!("{base}/文章/人工智能#section"), &opts).unwrap();
        let dir = crate::vfs::TestDir::new("clip-cjk-ref");
        std::fs::create_dir_all(&dir).unwrap();
        let report = localize_clipped_images(&mut note, &dir, &opts, None);
        assert_eq!((report.saved, report.failed), (1, 0), "{report:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decodes_multi_member_gzip_and_blocks_proxy_loopback_dns() {
        let mut gz = Vec::new();
        for part in ["<html><body><article><p>First member ", "and second member of a multi-member gzip document with plenty of prose.</p></article></body></html>"] {
            let mut enc = GzEncoder::new(Vec::new(), Compression::default());
            enc.write_all(part.as_bytes()).unwrap();
            gz.extend_from_slice(&enc.finish().unwrap());
        }
        let decoded = gunzip_bounded(&gz, MAX_HTML_BYTES, None).unwrap();
        let text = String::from_utf8(decoded).unwrap();
        assert!(text.contains("First member and second member"), "{text}");

        let loopback = parse_http_url("http://127.0.0.1/test").unwrap();
        assert!(check_host_dns_if_resolvable(&loopback).is_err());
        let bad_proxy_target = validate_hop("http://127.0.0.1/test", false, false);
        assert!(matches!(bad_proxy_target, Err(ClipError::BlockedUrl(_))));
    }
}
