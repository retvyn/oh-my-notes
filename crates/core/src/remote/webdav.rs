use super::storage_sync::{
    HttpPool, HttpResp, HttpStreamResp, RemoteBackend, RemoteDirListing, RemoteObject, encode_uri_segment, normalize_etag,
    parse_http_date_ms, parse_rfc3339_ms, parse_url_origin, percent_decode, should_skip_dir_with,
};
use base64::Engine;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};

const PROPFIND_TEST_BODY: &[u8] = b"<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"DAV:\"><d:prop><d:resourcetype/></d:prop></d:propfind>";
const PROPFIND_LIST_BODY: &[u8] = b"<?xml version=\"1.0\" encoding=\"utf-8\"?><d:propfind xmlns:d=\"DAV:\"><d:prop><d:resourcetype/><d:getetag/><d:getlastmodified/><d:getcontentlength/></d:prop></d:propfind>";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebDavConfig {
    pub url: String,
    pub remote_path: String,
    pub username: String,
    pub password: String,
}

impl WebDavConfig {
    pub fn validate(&self) -> Result<(), String> {
        parse_url_origin(&self.url).map_err(|e| format!("invalid WebDAV URL: {e}"))?;
        if self.remote_path.contains('\\') {
            return Err("WebDAV remote path must use '/' separators".to_string());
        }
        for seg in self.remote_path.trim().split('/').filter(|s| !s.is_empty()) {
            if seg == "." || seg == ".." {
                return Err("WebDAV remote path must not contain '.' or '..' segments".to_string());
            }
        }
        Ok(())
    }

    pub fn normalized_remote_segments(&self) -> Vec<String> {
        self.remote_path
            .trim()
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
}

#[derive(Clone)]
pub struct WebDavClient {
    config: WebDavConfig,
    origin: String,
    url_base_path: String,
    remote_segments: Vec<String>,
    base_decoded_segments: Vec<String>,
    auth_header: Option<String>,
    http: HttpPool,
    ensured_dirs: Arc<Mutex<HashSet<String>>>,
}

impl WebDavClient {
    pub fn new(config: WebDavConfig) -> Result<Self, String> {
        config.validate()?;
        let (scheme, authority, raw_base_path) = parse_url_origin(&config.url)?;
        let origin = format!("{scheme}://{authority}");
        let remote_segments = config.normalized_remote_segments();
        let url_base_segments: Vec<String> = raw_base_path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(percent_decode)
            .collect();
        let url_base_path = if url_base_segments.is_empty() {
            String::new()
        } else {
            format!("/{}", url_base_segments.iter().map(|s| encode_uri_segment(s)).collect::<Vec<_>>().join("/"))
        };
        let mut base_decoded_segments = url_base_segments;
        base_decoded_segments.extend(remote_segments.iter().cloned());

        let auth_header = if !config.username.is_empty() || !config.password.is_empty() {
            let raw = format!("{}:{}", config.username, config.password);
            let encoded = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
            Some(format!("Basic {encoded}"))
        } else {
            None
        };

        Ok(Self {
            config,
            origin,
            url_base_path,
            remote_segments,
            base_decoded_segments,
            auth_header,
            http: HttpPool::new(),
            ensured_dirs: Arc::new(Mutex::new(HashSet::new())),
        })
    }

    pub fn config(&self) -> &WebDavConfig {
        &self.config
    }

    fn url_for_segments(&self, extra: &[&str], trailing_slash: bool) -> String {
        let mut out = format!("{}{}", self.origin, self.url_base_path);
        for seg in extra {
            out.push('/');
            out.push_str(&encode_uri_segment(seg));
        }
        if trailing_slash {
            if !out.ends_with('/') { out.push('/'); }
        } else if out.len() == self.origin.len() {
            out.push('/');
        }
        out
    }

    fn url_for_rel(&self, rel: &str, trailing_slash: bool) -> String {
        let mut extra: Vec<&str> = self.remote_segments.iter().map(String::as_str).collect();
        for seg in rel.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
            extra.push(seg);
        }
        self.url_for_segments(&extra, trailing_slash)
    }

    fn send(&self, method: &str, url: &str, extra_headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<HttpResp, String> {
        let mut headers: Vec<(&str, &str)> = Vec::with_capacity(extra_headers.len() + 1);
        if let Some(ref auth) = self.auth_header {
            headers.push(("Authorization", auth.as_str()));
        }
        headers.extend_from_slice(extra_headers);
        super::oauth::retry_transient(|| self.http.send(method, url, &headers, body))
    }

    fn send_file(&self, method: &str, url: &str, extra_headers: &[(&str, &str)], src_path: &Path, offset: u64, len: u64) -> Result<HttpResp, String> {
        let mut headers: Vec<(&str, &str)> = Vec::with_capacity(extra_headers.len() + 1);
        if let Some(ref auth) = self.auth_header {
            headers.push(("Authorization", auth.as_str()));
        }
        headers.extend_from_slice(extra_headers);
        super::oauth::retry_transient(|| self.http.send_file(method, url, &headers, src_path, offset, len, true))
    }

    fn download_to_file(&self, method: &str, url: &str, extra_headers: &[(&str, &str)], dest_path: &Path) -> Result<HttpStreamResp, String> {
        let mut headers: Vec<(&str, &str)> = Vec::with_capacity(extra_headers.len() + 1);
        if let Some(ref auth) = self.auth_header {
            headers.push(("Authorization", auth.as_str()));
        }
        headers.extend_from_slice(extra_headers);
        super::oauth::retry_transient(|| self.http.download_to_file(method, url, &headers, true, dest_path))
    }

    pub fn test_connection(&self) -> Result<(), String> {
        let target = self.url_for_rel("", true);
        let resp = self.send(
            "PROPFIND",
            &target,
            &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
            Some(PROPFIND_TEST_BODY),
        )?;
        match resp.status {
            200 | 207 => Ok(()),
            401 | 403 => Err(webdav_error("WebDAV authentication failed", resp.status)),
            404 if !self.remote_segments.is_empty() => {
                let root = self.url_for_segments(&[], true);
                let root_resp = self.send(
                    "PROPFIND",
                    &root,
                    &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
                    Some(PROPFIND_TEST_BODY),
                )?;
                if matches!(root_resp.status, 401 | 403) {
                    return Err(webdav_error("WebDAV authentication failed", root_resp.status));
                }
                if root_resp.status == 405 {
                    let opt = self.send("OPTIONS", &root, &[], None)?;
                    if !(200..300).contains(&opt.status) {
                        return Err(webdav_error("WebDAV connection test failed", opt.status));
                    }
                } else if root_resp.status != 200 && root_resp.status != 207 {
                    return Err(webdav_error("WebDAV server root check failed", root_resp.status));
                }
                self.ensure_dir("")
            }
            405 => {
                let opt = self.send("OPTIONS", &target, &[], None)?;
                if (200..300).contains(&opt.status) {
                    Ok(())
                } else {
                    Err(webdav_error("WebDAV connection test failed", opt.status))
                }
            }
            status => Err(webdav_error("WebDAV connection test failed", status)),
        }
    }

    pub fn ensure_dir(&self, rel_dir: &str) -> Result<(), String> {
        let mut segments: Vec<&str> = self.remote_segments.iter().map(String::as_str).collect();
        for seg in rel_dir.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
            segments.push(seg);
        }
        if segments.is_empty() {
            return Ok(());
        }
        for i in 1..=segments.len() {
            let key = segments[..i].join("/");
            if self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
                continue;
            }
            let url = self.url_for_segments(&segments[..i], true);
            let resp = self.send("MKCOL", &url, &[], None)?;
            if matches!(resp.status, 200 | 201 | 204 | 301 | 302 | 405) {
                self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
                continue;
            }
            if matches!(resp.status, 403 | 409) {
                let probe = self.send(
                    "PROPFIND",
                    &url,
                    &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
                    Some(PROPFIND_TEST_BODY),
                )?;
                if matches!(probe.status, 200 | 207) {
                    self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
                    continue;
                }
            }
            return Err(webdav_error(
                &format!("WebDAV create directory '{key}' failed"),
                resp.status,
            ));
        }
        Ok(())
    }

    pub fn list_dir_shallow(&self, rel_dir: &str) -> Result<RemoteDirListing, String> {
        let dir = rel_dir.trim_matches('/');
        let url = self.url_for_rel(dir, true);
        let resp = self.send(
            "PROPFIND",
            &url,
            &[("Depth", "1"), ("Content-Type", "application/xml; charset=utf-8")],
            Some(PROPFIND_LIST_BODY),
        )?;
        if resp.status == 404 {
            return Ok(RemoteDirListing { dir_exists: false, files: Vec::new(), subdirs: Vec::new() });
        }
        if resp.status != 207 && resp.status != 200 {
            return Err(webdav_error(&format!("WebDAV list '{dir}' failed"), resp.status));
        }
        {
            let mut ensured = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner());
            if !dir.is_empty() {
                let mut acc = String::new();
                for seg in dir.split('/').filter(|s| !s.is_empty()) {
                    if !acc.is_empty() { acc.push('/'); }
                    acc.push_str(seg);
                    ensured.insert(acc.clone());
                }
            }
        }
        let entries = parse_multistatus(&resp.body)?;
        let mut files: Vec<RemoteObject> = Vec::new();
        let mut subdirs: Vec<String> = Vec::new();
        let mut seen_files: HashSet<String> = HashSet::new();
        let mut seen_dirs: HashSet<String> = HashSet::new();
        for entry in entries {
            let Some(rel) = self.href_to_rel(&entry.href) else { continue };
            if rel == dir || rel.is_empty() { continue; }
            let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
            if parent != dir { continue; }
            let is_dir = entry.is_collection || entry.href.ends_with('/');
            if is_dir {
                if !should_skip_dir_with(&rel, true) && seen_dirs.insert(rel.clone()) {
                    subdirs.push(rel);
                }
            } else if seen_files.insert(rel.clone()) {
                let mut etag = normalize_etag(&entry.etag);
                if etag.is_empty() {
                    if !entry.last_modified.trim().is_empty() {
                        etag = format!("lm:{}:{}", entry.last_modified.trim(), entry.size);
                    } else {
                        etag = format!("sz:{}", entry.size);
                    }
                }
                let mtime_ms = parse_http_date_ms(&entry.last_modified)
                    .or_else(|| parse_rfc3339_ms(&entry.last_modified));
                files.push(RemoteObject {
                    key: rel,
                    etag,
                    size: entry.size,
                    mtime_ms,
                });
            }
        }
        files.sort_by(|a, b| a.key.cmp(&b.key));
        subdirs.sort();
        Ok(RemoteDirListing { dir_exists: true, files, subdirs })
    }

    pub fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        let mut objects: Vec<RemoteObject> = Vec::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut seen_keys: HashSet<String> = HashSet::new();

        queue.push_back(String::new());
        visited.insert(String::new());

        while let Some(dir) = queue.pop_front() {
            let listing = self.list_dir_shallow(&dir)?;
            if !listing.dir_exists {
                if dir.is_empty() {
                    return Ok(Vec::new());
                }
                continue;
            }
            for sub in listing.subdirs {
                if visited.insert(sub.clone()) {
                    queue.push_back(sub);
                }
            }
            for obj in listing.files {
                if seen_keys.insert(obj.key.clone()) {
                    objects.push(obj);
                }
            }
        }

        objects.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(objects)
    }

    pub fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let url = self.url_for_rel(clean, false);
        let resp = self.send("GET", &url, &[], None)?;
        if resp.status == 200 {
            Ok(resp.body)
        } else {
            Err(webdav_error(&format!("WebDAV download '{clean}' failed"), resp.status))
        }
    }

    pub fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let url = self.url_for_rel(clean, false);
        let resp = self.download_to_file("GET", &url, &[], dest_path)?;
        if resp.status == 200 {
            Ok(resp.bytes_written)
        } else {
            Err(webdav_error(&format!("WebDAV download '{clean}' failed"), resp.status))
        }
    }

    pub fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
    }

    pub fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let total = std::fs::metadata(src_path)
            .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
            .len();
        let url = self.url_for_rel(clean, false);
        let mtime_secs = mtime_ms.filter(|&ms| ms >= 1000).map(|ms| (ms / 1000).to_string());
        let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/octet-stream")];
        if let Some(ref secs) = mtime_secs {
            headers.push(("X-OC-Mtime", secs.as_str()));
        }
        let resp = self.send_file("PUT", &url, &headers, src_path, 0, total)?;
        let put_resp = if (200..300).contains(&resp.status) {
            resp
        } else if resp.status == 404 || resp.status == 409 {
            let parent = clean.rsplit_once('/').map_or("", |(d, _)| d);
            self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.ensure_dir(parent)?;
            let retry = self.send_file("PUT", &url, &headers, src_path, 0, total)?;
            if (200..300).contains(&retry.status) {
                retry
            } else {
                return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), retry.status));
            }
        } else {
            return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), resp.status));
        };
        self.verify_put_result(clean, &url, total, put_resp.etag)
    }

    pub fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let url = self.url_for_rel(clean, false);
        let mtime_secs = mtime_ms.filter(|&ms| ms >= 1000).map(|ms| (ms / 1000).to_string());
        let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/octet-stream")];
        if let Some(ref secs) = mtime_secs {
            headers.push(("X-OC-Mtime", secs.as_str()));
        }
        let resp = self.send("PUT", &url, &headers, Some(bytes))?;
        let put_resp = if (200..300).contains(&resp.status) {
            resp
        } else if resp.status == 404 || resp.status == 409 {
            let parent = clean.rsplit_once('/').map_or("", |(d, _)| d);
            self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.ensure_dir(parent)?;
            let retry = self.send("PUT", &url, &headers, Some(bytes))?;
            if (200..300).contains(&retry.status) {
                retry
            } else {
                return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), retry.status));
            }
        } else {
            return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), resp.status));
        };
        self.verify_put_result(clean, &url, bytes.len() as u64, put_resp.etag)
    }

    fn verify_put_result(&self, clean: &str, url: &str, expected_len: u64, put_etag: Option<String>) -> Result<Option<String>, String> {
        let mut head_verified_size = false;
        let mut resolved_etag = put_etag;
        match self.send("HEAD", url, &[], None) {
            Ok(h) if (200..300).contains(&h.status) => {
                if let Some(cl) = h.header("content-length").and_then(|v| v.trim().parse::<u64>().ok()) {
                    if cl != expected_len {
                        return Err(format!(
                            "WebDAV upload '{clean}' integrity check failed: remote size {cl} != expected {expected_len}"
                        ));
                    }
                    head_verified_size = true;
                }
                if h.etag.is_some() {
                    resolved_etag = h.etag;
                }
                if head_verified_size && resolved_etag.is_some() {
                    return Ok(resolved_etag);
                }
            }
            Ok(h) if h.status == 404 => {
                return Err(format!(
                    "WebDAV upload '{clean}' integrity check failed: uploaded object missing on remote (HTTP 404)"
                ));
            }
            Err(e) if e == super::storage_sync::HTTP_CANCELLED || super::storage_sync::is_http_cancelled() => {
                return Err(super::storage_sync::HTTP_CANCELLED.to_string());
            }
            _ => {}
        }
        match self.send(
            "PROPFIND",
            url,
            &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
            Some(PROPFIND_LIST_BODY),
        ) {
            Ok(pf) if matches!(pf.status, 200 | 207) => {
                if let Ok(entries) = parse_multistatus(&pf.body)
                    && let Some(entry) = entries.into_iter().find(|e| !e.is_collection)
                {
                    if entry.has_size && entry.size != expected_len {
                        return Err(format!(
                            "WebDAV upload '{clean}' integrity check failed: remote size {} != expected {expected_len}",
                            entry.size
                        ));
                    }
                    let mut etag = normalize_etag(&entry.etag);
                    if etag.is_empty() {
                        if let Some(existing) = resolved_etag.clone() {
                            return Ok(Some(existing));
                        }
                        if !entry.last_modified.trim().is_empty() {
                            etag = format!("lm:{}:{}", entry.last_modified.trim(), entry.size);
                        } else {
                            etag = format!("sz:{}", entry.size);
                        }
                    }
                    return Ok(Some(etag));
                }
            }
            Ok(pf) if pf.status == 404 => {
                return Err(format!(
                    "WebDAV upload '{clean}' integrity check failed: uploaded object missing on remote (HTTP 404)"
                ));
            }
            Err(e) if e == super::storage_sync::HTTP_CANCELLED || super::storage_sync::is_http_cancelled() => {
                return Err(super::storage_sync::HTTP_CANCELLED.to_string());
            }
            _ => {}
        }
        Ok(resolved_etag)
    }

    pub fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let url = self.url_for_rel(clean, false);
        let resp = self.send("HEAD", &url, &[], None)?;
        if resp.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&resp.status) {
            return Err(webdav_error(&format!("WebDAV head '{clean}' failed"), resp.status));
        }
        Ok(resp.header("last-modified").and_then(parse_http_date_ms))
    }

    pub fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let url = self.url_for_rel(clean, false);
        let resp = self.send("DELETE", &url, &[], None)?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            Ok(())
        } else {
            Err(webdav_error(&format!("WebDAV delete '{clean}' failed"), resp.status))
        }
    }

    fn href_to_rel(&self, href: &str) -> Option<String> {
        let path_part = strip_href_origin(href);
        let segs: Vec<String> = path_part
            .split('/')
            .filter(|s| !s.is_empty())
            .map(percent_decode)
            .collect();
        if segs.len() < self.base_decoded_segments.len() {
            return None;
        }
        if segs[..self.base_decoded_segments.len()] != self.base_decoded_segments[..] {
            return None;
        }
        Some(segs[self.base_decoded_segments.len()..].join("/"))
    }
}

impl RemoteBackend for WebDavClient {
    fn test_connection(&self) -> Result<(), String> { WebDavClient::test_connection(self) }
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { WebDavClient::list_objects(self) }
    fn supports_shallow_dir_listing(&self) -> bool { true }
    fn list_dir_shallow(&self, rel_dir: &str) -> Option<Result<RemoteDirListing, String>> {
        Some(WebDavClient::list_dir_shallow(self, rel_dir))
    }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { WebDavClient::get_object(self, rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        WebDavClient::get_object_to_file(self, rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { WebDavClient::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { WebDavClient::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        WebDavClient::put_object_from_file(self, rel_path, src_path, mtime_ms)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { WebDavClient::delete_object(self, rel_path) }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { WebDavClient::head_mtime(self, rel_path) }
}

fn strip_href_origin(href: &str) -> &str {
    let h = href.trim();
    let without_query = h.split(['?', '#']).next().unwrap_or(h);
    if let Some((_, rest)) = without_query.split_once("://") {
        match rest.find('/') {
            Some(i) => &rest[i..],
            None => "/",
        }
    } else {
        without_query
    }
}

fn webdav_error(action: &str, status: u16) -> String {
    match status {
        401 | 403 => format!("{action} (HTTP {status}): check WebDAV username, password, and folder permissions"),
        404 => format!("{action} (HTTP 404): remote path not found"),
        405 => format!("{action} (HTTP 405): WebDAV method not allowed by server"),
        409 => format!("{action} (HTTP 409): parent directory missing or conflict"),
        507 => format!("{action} (HTTP 507): remote storage is full"),
        _ => format!("{action} (HTTP {status})"),
    }
}

#[derive(Default)]
struct DavEntry {
    href: String,
    etag: String,
    last_modified: String,
    size: u64,
    has_size: bool,
    is_collection: bool,
}

#[derive(Default)]
struct PropStatBuf {
    status: String,
    etag: String,
    last_modified: String,
    size: Option<u64>,
    is_collection: bool,
}

fn local_name_lower(raw: &[u8]) -> String {
    let local = raw.rsplit(|&b| b == b':').next().unwrap_or(raw);
    String::from_utf8_lossy(local).to_ascii_lowercase()
}

fn is_ok_status(status: &str) -> bool {
    let s = status.trim();
    s.is_empty() || s.split_whitespace().nth(1).is_some_and(|code| code.starts_with('2'))
}

fn parse_multistatus(xml: &[u8]) -> Result<Vec<DavEntry>, String> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = Reader::from_str(&text);
    reader.config_mut().trim_text(false);

    let mut out = Vec::new();
    let mut cur_entry: Option<DavEntry> = None;
    let mut cur_ps: Option<PropStatBuf> = None;
    let mut in_resourcetype = false;
    let mut cur_tag = String::new();
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = local_name_lower(e.name().as_ref());
                match name.as_str() {
                    "response" => cur_entry = Some(DavEntry::default()),
                    "propstat" if cur_entry.is_some() => cur_ps = Some(PropStatBuf::default()),
                    "resourcetype" if cur_ps.is_some() => in_resourcetype = true,
                    "collection" if in_resourcetype => {
                        if let Some(ps) = cur_ps.as_mut() {
                            ps.is_collection = true;
                        }
                    }
                    "href" if cur_entry.is_some() && cur_ps.is_none() => {
                        cur_tag = name;
                        text_buf.clear();
                    }
                    "status" | "getetag" | "getlastmodified" | "getcontentlength" if cur_ps.is_some() => {
                        cur_tag = name;
                        text_buf.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name = local_name_lower(e.name().as_ref());
                if name == "collection" && in_resourcetype
                    && let Some(ps) = cur_ps.as_mut()
                {
                    ps.is_collection = true;
                }
            }
            Ok(Event::Text(t)) => {
                if !cur_tag.is_empty() {
                    let s = t.unescape().map_err(|e| format!("parse WebDAV XML text: {e}"))?;
                    text_buf.push_str(&s);
                }
            }
            Ok(Event::CData(t)) => {
                if !cur_tag.is_empty() {
                    text_buf.push_str(&String::from_utf8_lossy(&t.into_inner()));
                }
            }
            Ok(Event::End(e)) => {
                let name = local_name_lower(e.name().as_ref());
                match name.as_str() {
                    "response" => {
                        if let Some(entry) = cur_entry.take()
                            && !entry.href.is_empty()
                        {
                            out.push(entry);
                        }
                        cur_ps = None;
                        in_resourcetype = false;
                    }
                    "propstat" => {
                        if let (Some(entry), Some(ps)) = (cur_entry.as_mut(), cur_ps.take())
                            && is_ok_status(&ps.status)
                        {
                            if !ps.etag.is_empty() { entry.etag = ps.etag; }
                            if !ps.last_modified.is_empty() { entry.last_modified = ps.last_modified; }
                            if let Some(sz) = ps.size {
                                entry.size = sz;
                                entry.has_size = true;
                            }
                            if ps.is_collection { entry.is_collection = true; }
                        }
                        in_resourcetype = false;
                    }
                    "resourcetype" => in_resourcetype = false,
                    _ if name == cur_tag => {
                        let val = std::mem::take(&mut text_buf);
                        match name.as_str() {
                            "href" => {
                                if cur_ps.is_none()
                                    && let Some(entry) = cur_entry.as_mut()
                                    && entry.href.is_empty()
                                {
                                    entry.href = val.trim().to_string();
                                }
                            }
                            "status" => {
                                if let Some(ps) = cur_ps.as_mut() {
                                    ps.status = val.trim().to_string();
                                }
                            }
                            "getetag" => {
                                if let Some(ps) = cur_ps.as_mut() {
                                    ps.etag = val.trim().to_string();
                                }
                            }
                            "getlastmodified" => {
                                if let Some(ps) = cur_ps.as_mut() {
                                    ps.last_modified = val.trim().to_string();
                                }
                            }
                            "getcontentlength" => {
                                if let Some(ps) = cur_ps.as_mut()
                                    && let Ok(sz) = val.trim().parse::<u64>()
                                {
                                    ps.size = Some(sz);
                                }
                            }
                            _ => {}
                        }
                        cur_tag.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("parse WebDAV multistatus XML: {e}")),
            _ => {}
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_multistatus_handles_mixed_namespaces_and_404_propstats() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:lp1="DAV:">
  <D:response>
    <D:href>/dav/OhMyNotes/</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype><D:collection/></D:resourcetype>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>https://dav.example.com/dav/OhMyNotes/%E7%AC%94%E8%AE%B0%201.md</D:href>
    <D:propstat>
      <D:prop>
        <lp1:getetag>&quot;etag-123&quot;</lp1:getetag>
        <D:getlastmodified>Wed, 16 Dec 2026 15:00:00 GMT</D:getlastmodified>
        <D:getcontentlength>512</D:getcontentlength>
        <D:resourcetype/>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
    <D:propstat>
      <D:prop>
        <D:getetag>ignored-404</D:getetag>
      </D:prop>
      <D:status>HTTP/1.1 404 Not Found</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>/dav/OhMyNotes/%E5%AD%90%E7%9B%AE%E5%BD%95</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype><D:collection></D:collection></D:resourcetype>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#;
        let entries = parse_multistatus(xml.as_bytes()).unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_collection);
        assert!(!entries[1].is_collection);
        assert_eq!(normalize_etag(&entries[1].etag), "etag-123");
        assert_eq!(entries[1].size, 512);
        assert!(entries[2].is_collection);

        let client = WebDavClient::new(WebDavConfig {
            url: "https://dav.example.com/dav/".into(),
            remote_path: "/OhMyNotes".into(),
            username: "u".into(),
            password: "p".into(),
        }).unwrap();
        assert_eq!(client.href_to_rel(&entries[0].href).as_deref(), Some(""));
        assert_eq!(client.href_to_rel(&entries[1].href).as_deref(), Some("笔记 1.md"));
        assert_eq!(client.href_to_rel(&entries[2].href).as_deref(), Some("子目录"));
    }

    #[test]
    fn webdav_config_validation() {
        assert!(WebDavConfig::default().validate().is_err());
        let bad_path = WebDavConfig {
            url: "https://dav.example.com/dav".into(),
            remote_path: "../secret".into(),
            ..Default::default()
        };
        assert!(bad_path.validate().is_err());
        let ok = WebDavConfig {
            url: "http://127.0.0.1:8080/dav".into(),
            remote_path: "/Oh My Notes/我的笔记/".into(),
            username: "alice".into(),
            password: "secret".into(),
        };
        assert!(ok.validate().is_ok());
        assert_eq!(ok.normalized_remote_segments(), vec!["Oh My Notes", "我的笔记"]);
    }

    #[test]
    fn webdav_last_modified_parses_to_mtime_ms() {
        assert_eq!(
            parse_http_date_ms("Wed, 16 Dec 2026 15:00:00 GMT"),
            parse_rfc3339_ms("2026-12-16T15:00:00Z")
        );
    }
}
