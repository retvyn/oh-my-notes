use super::storage_sync::{
    DeltaChange, DeltaListing, HttpPool, HttpResp, HttpStreamResp, PRECONDITION_FAILED_MARKER, RemoteBackend,
    RemoteDirListing, RemoteObject, encode_uri_segment, is_weak_size_only_etag, normalize_etag, parse_http_date_ms,
    parse_rfc3339_ms, parse_url_origin, percent_decode, should_skip_dir_with,
};
use base64::Engine;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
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

#[derive(Default)]
struct EnsuredDirs {
    dirs: HashMap<String, u64>,
    next_seq: u64,
}

impl EnsuredDirs {
    fn current_seq(&self) -> u64 {
        self.next_seq
    }

    fn contains(&self, key: &str) -> bool {
        self.dirs.contains_key(key)
    }

    fn seq_of(&self, key: &str) -> Option<u64> {
        self.dirs.get(key).copied()
    }

    fn mark_ensured(&mut self, key: String) -> u64 {
        self.next_seq = self.next_seq.saturating_add(1);
        let seq = self.next_seq;
        self.dirs.insert(key, seq);
        seq
    }

    fn mark_if_absent_at(&mut self, key: String, seq: u64) {
        self.dirs.entry(key).or_insert(seq);
    }

    fn invalidate_subtree(&mut self, target: &str) {
        if target.is_empty() {
            return;
        }
        let prefix = format!("{target}/");
        self.dirs.retain(|k, _| k != target && !k.starts_with(&prefix));
    }

    fn invalidate_descendants(&mut self, target: &str) {
        if target.is_empty() {
            return;
        }
        let prefix = format!("{target}/");
        self.dirs.retain(|k, _| !k.starts_with(&prefix));
    }

    fn invalidate_descendants_up_to(&mut self, target: &str, max_seq: u64) {
        if target.is_empty() {
            return;
        }
        let prefix = format!("{target}/");
        self.dirs.retain(|k, seq| !k.starts_with(&prefix) || *seq > max_seq);
    }

    fn invalidate_subtree_up_to(&mut self, target: &str, max_seq: u64) {
        if target.is_empty() {
            return;
        }
        let prefix = format!("{target}/");
        self.dirs.retain(|k, seq| (k != target && !k.starts_with(&prefix)) || *seq > max_seq);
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
    ensured_dirs: Arc<Mutex<EnsuredDirs>>,
    dir_create_lock: Arc<Mutex<()>>,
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
            ensured_dirs: Arc::new(Mutex::new(EnsuredDirs::default())),
            dir_create_lock: Arc::new(Mutex::new(())),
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

    fn dir_segments<'a>(&'a self, rel_dir: &'a str) -> Vec<&'a str> {
        let mut segments: Vec<&str> = self.remote_segments.iter().map(String::as_str).collect();
        for seg in rel_dir.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
            segments.push(seg);
        }
        segments
    }

    pub fn ensure_dir(&self, rel_dir: &str) -> Result<(), String> {
        let _guard = self.dir_create_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_dir_locked(rel_dir)
    }

    fn ensure_dir_after_missing(&self, rel_dir: &str, pre_put_seq: Option<u64>) -> Result<bool, String> {
        let _guard = self.dir_create_lock.lock().unwrap_or_else(|e| e.into_inner());
        let segments = self.dir_segments(rel_dir);
        if segments.is_empty() {
            return Ok(false);
        }
        let target = segments.join("/");
        {
            let mut ensured = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner());
            match (pre_put_seq, ensured.seq_of(&target)) {
                (Some(pre_seq), Some(seq)) if seq > pre_seq => {
                    return Ok(true);
                }
                (_, Some(_)) => ensured.invalidate_subtree(&target),
                (Some(pre_seq), None) => ensured.invalidate_descendants_up_to(&target, pre_seq),
                (None, None) => ensured.invalidate_descendants(&target),
            }
        }
        self.ensure_dir_locked(rel_dir)?;
        Ok(false)
    }

    fn ensure_dir_locked(&self, rel_dir: &str) -> Result<(), String> {
        let segments = self.dir_segments(rel_dir);
        if segments.is_empty() {
            return Ok(());
        }
        for attempt in 0..2 {
            let mut skipped_any_ancestor = false;
            let mut retry_after_ancestor_invalidation = false;
            for i in 1..=segments.len() {
                let key = segments[..i].join("/");
                if self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).contains(&key) {
                    skipped_any_ancestor = true;
                    continue;
                }
                let url = self.url_for_segments(&segments[..i], true);
                let resp = self.send("MKCOL", &url, &[], None)?;
                if matches!(resp.status, 200 | 201 | 204 | 301 | 302 | 405) {
                    let mut ensured = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner());
                    if resp.status == 201 {
                        ensured.invalidate_descendants(&key);
                    }
                    ensured.mark_ensured(key);
                    continue;
                }
                let mut probe_not_found = false;
                if matches!(resp.status, 403 | 409) {
                    let probe = self.send(
                        "PROPFIND",
                        &url,
                        &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
                        Some(PROPFIND_TEST_BODY),
                    )?;
                    if matches!(probe.status, 200 | 207) {
                        self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).mark_ensured(key);
                        continue;
                    }
                    probe_not_found = probe.status == 404;
                }
                if attempt == 0
                    && skipped_any_ancestor
                    && (matches!(resp.status, 404 | 409) || (resp.status == 403 && probe_not_found))
                {
                    let mut ensured = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner());
                    for j in 1..i {
                        let ancestor = segments[..j].join("/");
                        ensured.dirs.remove(&ancestor);
                    }
                    retry_after_ancestor_invalidation = true;
                    break;
                }
                return Err(webdav_error(
                    &format!("WebDAV create directory '{key}' failed"),
                    resp.status,
                ));
            }
            if !retry_after_ancestor_invalidation {
                return Ok(());
            }
        }
        Ok(())
    }

    pub fn list_dir_shallow(&self, rel_dir: &str) -> Result<RemoteDirListing, String> {
        let dir = rel_dir.trim_matches('/');
        let url = self.url_for_rel(dir, true);
        let seq_before_propfind = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).current_seq();
        let resp = self.send(
            "PROPFIND",
            &url,
            &[("Depth", "1"), ("Content-Type", "application/xml; charset=utf-8")],
            Some(PROPFIND_LIST_BODY),
        )?;
        if resp.status == 404 {
            let segments = self.dir_segments(dir);
            if !segments.is_empty() {
                self.ensured_dirs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .invalidate_subtree_up_to(&segments.join("/"), seq_before_propfind);
            }
            return Ok(RemoteDirListing { dir_exists: false, files: Vec::new(), subdirs: Vec::new() });
        }
        if resp.status != 207 && resp.status != 200 {
            return Err(webdav_error(&format!("WebDAV list '{dir}' failed"), resp.status));
        }
        {
            let segments = self.dir_segments(dir);
            if !segments.is_empty() {
                let mut ensured = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner());
                for i in 1..=segments.len() {
                    ensured.mark_if_absent_at(segments[..i].join("/"), seq_before_propfind);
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
        self.put_object_with_mtime_if_match(rel_path, bytes, None, None)
    }

    pub fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.put_object_from_file_if_match(rel_path, src_path, mtime_ms, None)
    }

    pub fn put_object_from_file_if_match(
        &self,
        rel_path: &str,
        src_path: &Path,
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let total = std::fs::metadata(src_path)
            .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
            .len();
        let url = self.url_for_rel(clean, false);
        let mtime_secs = mtime_ms.filter(|&ms| ms >= 1000).map(|ms| (ms / 1000).to_string());
        if let Some(exp) = expected_etag.filter(|e| e.starts_with("lm:")) {
            let _ = self.verify_lm_precondition(clean, &url, exp)?;
        }
        let if_match_val = strong_if_match_header(expected_etag);
        let build_headers = |with_if_match: bool| -> Vec<(&str, &str)> {
            let mut h: Vec<(&str, &str)> = vec![("Content-Type", "application/octet-stream")];
            if let Some(ref secs) = mtime_secs {
                h.push(("X-OC-Mtime", secs.as_str()));
            }
            if with_if_match && let Some(ref im) = if_match_val {
                h.push(("If-Match", im.as_str()));
            }
            h
        };
        let headers = build_headers(true);
        let pre_put_seq = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).current_seq();
        let resp = self.send_file("PUT", &url, &headers, src_path, 0, total)?;
        let put_resp = if (200..300).contains(&resp.status) {
            resp
        } else if resp.status == 412 && let Some(exp) = expected_etag {
            if self.remote_etag_still_matches(&url, exp)? {
                let no_cond = build_headers(false);
                let retry = self.send_file("PUT", &url, &no_cond, src_path, 0, total)?;
                if (200..300).contains(&retry.status) {
                    retry
                } else {
                    return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), retry.status));
                }
            } else {
                return Err(format!("{PRECONDITION_FAILED_MARKER} WebDAV '{clean}' modified concurrently (HTTP 412)"));
            }
        } else if resp.status == 404 || resp.status == 409 {
            let parent = clean.rsplit_once('/').map_or("", |(d, _)| d);
            let fast_skipped = self.ensure_dir_after_missing(parent, Some(pre_put_seq))?;
            let mut retry = self.send_file("PUT", &url, &headers, src_path, 0, total)?;
            if fast_skipped && matches!(retry.status, 404 | 409) {
                let _ = self.ensure_dir_after_missing(parent, None)?;
                retry = self.send_file("PUT", &url, &headers, src_path, 0, total)?;
            }
            if (200..300).contains(&retry.status) {
                retry
            } else if retry.status == 412 && expected_etag.is_some() {
                return Err(format!("{PRECONDITION_FAILED_MARKER} WebDAV '{clean}' modified concurrently (HTTP 412)"));
            } else {
                return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), retry.status));
            }
        } else {
            return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), resp.status));
        };
        self.verify_put_result(clean, &url, total, put_resp.etag)
    }

    pub fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        self.put_object_with_mtime_if_match(rel_path, bytes, mtime_ms, None)
    }

    pub fn put_object_with_mtime_if_match(
        &self,
        rel_path: &str,
        bytes: &[u8],
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let url = self.url_for_rel(clean, false);
        let mtime_secs = mtime_ms.filter(|&ms| ms >= 1000).map(|ms| (ms / 1000).to_string());
        if let Some(exp) = expected_etag.filter(|e| e.starts_with("lm:")) {
            let _ = self.verify_lm_precondition(clean, &url, exp)?;
        }
        let if_match_val = strong_if_match_header(expected_etag);
        let build_headers = |with_if_match: bool| -> Vec<(&str, &str)> {
            let mut h: Vec<(&str, &str)> = vec![("Content-Type", "application/octet-stream")];
            if let Some(ref secs) = mtime_secs {
                h.push(("X-OC-Mtime", secs.as_str()));
            }
            if with_if_match && let Some(ref im) = if_match_val {
                h.push(("If-Match", im.as_str()));
            }
            h
        };
        let headers = build_headers(true);
        let pre_put_seq = self.ensured_dirs.lock().unwrap_or_else(|e| e.into_inner()).current_seq();
        let resp = self.send("PUT", &url, &headers, Some(bytes))?;
        let put_resp = if (200..300).contains(&resp.status) {
            resp
        } else if resp.status == 412 && let Some(exp) = expected_etag {
            if self.remote_etag_still_matches(&url, exp)? {
                let no_cond = build_headers(false);
                let retry = self.send("PUT", &url, &no_cond, Some(bytes))?;
                if (200..300).contains(&retry.status) {
                    retry
                } else {
                    return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), retry.status));
                }
            } else {
                return Err(format!("{PRECONDITION_FAILED_MARKER} WebDAV '{clean}' modified concurrently (HTTP 412)"));
            }
        } else if resp.status == 404 || resp.status == 409 {
            let parent = clean.rsplit_once('/').map_or("", |(d, _)| d);
            let fast_skipped = self.ensure_dir_after_missing(parent, Some(pre_put_seq))?;
            let mut retry = self.send("PUT", &url, &headers, Some(bytes))?;
            if fast_skipped && matches!(retry.status, 404 | 409) {
                let _ = self.ensure_dir_after_missing(parent, None)?;
                retry = self.send("PUT", &url, &headers, Some(bytes))?;
            }
            if (200..300).contains(&retry.status) {
                retry
            } else if retry.status == 412 && expected_etag.is_some() {
                return Err(format!("{PRECONDITION_FAILED_MARKER} WebDAV '{clean}' modified concurrently (HTTP 412)"));
            } else {
                return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), retry.status));
            }
        } else {
            return Err(webdav_error(&format!("WebDAV upload '{clean}' failed"), resp.status));
        };
        self.verify_put_result(clean, &url, bytes.len() as u64, put_resp.etag)
    }

    fn verify_lm_precondition(&self, clean: &str, url: &str, expected_lm: &str) -> Result<bool, String> {
        if let Ok(h) = self.send("HEAD", url, &[], None) {
            if h.status == 404 {
                return Ok(false);
            }
            if (200..300).contains(&h.status)
                && let Some(lm) = h.header("last-modified").map(str::trim).filter(|s| !s.is_empty())
                && let Some(cl) = h.header("content-length").and_then(|v| v.trim().parse::<u64>().ok())
            {
                let cur = format!("lm:{lm}:{cl}");
                if cur != expected_lm {
                    return Err(format!(
                        "{PRECONDITION_FAILED_MARKER} WebDAV '{clean}' modified concurrently (expected {expected_lm}, found {cur})"
                    ));
                }
                return Ok(true);
            }
        }
        if let Ok(pf) = self.send(
            "PROPFIND",
            url,
            &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
            Some(PROPFIND_LIST_BODY),
        ) {
            if pf.status == 404 {
                return Ok(false);
            }
            if matches!(pf.status, 200 | 207)
                && let Ok(entries) = parse_multistatus(&pf.body)
                && let Some(entry) = entries.into_iter().find(|e| !e.is_collection)
            {
                let lm = entry.last_modified.trim();
                if !lm.is_empty() {
                    let cur = format!("lm:{lm}:{}", entry.size);
                    if cur != expected_lm {
                        return Err(format!(
                            "{PRECONDITION_FAILED_MARKER} WebDAV '{clean}' modified concurrently (expected {expected_lm}, found {cur})"
                        ));
                    }
                    return Ok(true);
                }
            }
        }
        Ok(true)
    }

    fn remote_etag_still_matches(&self, url: &str, expected_etag: &str) -> Result<bool, String> {
        let exp = normalize_etag(expected_etag);
        if exp.is_empty() {
            return Ok(false);
        }
        if let Ok(h) = self.send("HEAD", url, &[], None)
            && (200..300).contains(&h.status)
            && let Some(cur) = h.etag
        {
            return Ok(normalize_etag(&cur) == exp);
        }
        if let Ok(pf) = self.send(
            "PROPFIND",
            url,
            &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
            Some(PROPFIND_LIST_BODY),
        ) && matches!(pf.status, 200 | 207)
            && let Ok(entries) = parse_multistatus(&pf.body)
            && let Some(entry) = entries.into_iter().find(|e| !e.is_collection)
        {
            let cur = normalize_etag(&entry.etag);
            if !cur.is_empty() {
                return Ok(cur == exp);
            }
        }
        Ok(false)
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
        self.delete_object_if_match(rel_path, None)
    }

    pub fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("WebDAV path must not be empty".to_string());
        }
        let url = self.url_for_rel(clean, false);
        if let Some(exp) = expected_etag.filter(|e| e.starts_with("lm:"))
            && !self.verify_lm_precondition(clean, &url, exp)?
        {
            return Ok(());
        }
        let if_match_val = strong_if_match_header(expected_etag);
        let headers: Vec<(&str, &str)> = if_match_val
            .as_deref()
            .map(|im| vec![("If-Match", im)])
            .unwrap_or_default();
        let resp = self.send("DELETE", &url, &headers, None)?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            Ok(())
        } else if resp.status == 412 && let Some(exp) = expected_etag {
            if self.remote_etag_still_matches(&url, exp)? {
                let retry = self.send("DELETE", &url, &[], None)?;
                if (200..300).contains(&retry.status) || retry.status == 404 {
                    Ok(())
                } else {
                    Err(webdav_error(&format!("WebDAV delete '{clean}' failed"), retry.status))
                }
            } else {
                Err(format!("{PRECONDITION_FAILED_MARKER} WebDAV '{clean}' modified concurrently (HTTP 412)"))
            }
        } else {
            Err(webdav_error(&format!("WebDAV delete '{clean}' failed"), resp.status))
        }
    }

    pub fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        let url = self.url_for_rel("", true);
        let is_initial = cursor.is_none();
        let mut req_token = cursor.map(str::to_string);
        let mut seen_tokens: HashSet<String> = HashSet::new();
        if let Some(ref t) = req_token {
            seen_tokens.insert(t.clone());
        }
        let mut objects_map: BTreeMap<String, RemoteObject> = BTreeMap::new();
        let mut changes: Vec<DeltaChange> = Vec::new();

        for _ in 0..64 {
            let token_xml = match req_token.as_deref() {
                Some(tok) if !tok.is_empty() => format!("<d:sync-token>{}</d:sync-token>", xml_escape_text(tok)),
                _ => "<d:sync-token/>".to_string(),
            };
            let body = format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:sync-collection xmlns:d=\"DAV:\">{token_xml}<d:sync-level>infinite</d:sync-level><d:prop><d:resourcetype/><d:getetag/><d:getlastmodified/><d:getcontentlength/></d:prop></d:sync-collection>"
            );
            let resp = self.send(
                "REPORT",
                &url,
                &[("Depth", "0"), ("Content-Type", "application/xml; charset=utf-8")],
                Some(body.as_bytes()),
            )?;
            if resp.status != 207 {
                if matches!(resp.status, 405 | 501) {
                    return Ok(DeltaListing::UnsupportedPermanent);
                }
                if !is_initial && matches!(resp.status, 403 | 409 | 410 | 412) {
                    return Ok(DeltaListing::Reset);
                }
                if matches!(resp.status, 400 | 403 | 404 | 415) {
                    return Ok(DeltaListing::Unsupported);
                }
                return Err(webdav_error("WebDAV sync-collection failed", resp.status));
            }
            let parsed = parse_sync_multistatus(&resp.body)?;
            let Some(next_token) = parsed.sync_token.filter(|t| !t.is_empty()) else {
                return Ok(if is_initial { DeltaListing::Unsupported } else { DeltaListing::Reset });
            };
            if is_initial {
                for entry in parsed.entries {
                    let Some(rel) = self.href_to_rel(&entry.href) else { continue };
                    if rel.is_empty() { continue; }
                    if entry.is_deleted {
                        objects_map.remove(&rel);
                        let pref = format!("{rel}/");
                        objects_map.retain(|k, _| !k.starts_with(&pref));
                    } else if !entry.is_collection && !entry.href.ends_with('/') {
                        objects_map.insert(rel.clone(), dav_entry_to_remote_object(rel, &entry));
                    }
                }
            } else {
                for entry in parsed.entries {
                    let Some(rel) = self.href_to_rel(&entry.href) else { continue };
                    if rel.is_empty() {
                        if entry.is_deleted {
                            return Ok(DeltaListing::Reset);
                        }
                        continue;
                    }
                    if entry.is_deleted {
                        changes.push(DeltaChange::Delete(rel.clone()));
                        changes.push(DeltaChange::DeletePrefix(format!("{rel}/")));
                    } else if !entry.is_collection && !entry.href.ends_with('/') {
                        changes.push(DeltaChange::Upsert(dav_entry_to_remote_object(rel, &entry)));
                    }
                }
            }
            if !parsed.truncated {
                if is_initial {
                    let objects: Vec<RemoteObject> = objects_map.into_values().collect();
                    return Ok(DeltaListing::Full { objects, cursor: next_token });
                }
                return Ok(DeltaListing::Changes { changes, cursor: next_token });
            }
            if !seen_tokens.insert(next_token.clone()) {
                return Ok(if is_initial { DeltaListing::Unsupported } else { DeltaListing::Reset });
            }
            req_token = Some(next_token);
        }
        Ok(if is_initial { DeltaListing::Unsupported } else { DeltaListing::Reset })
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
    fn supports_delta_sync(&self) -> bool { true }
    fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        WebDavClient::list_changes(self, cursor)
    }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { WebDavClient::get_object(self, rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        WebDavClient::get_object_to_file(self, rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { WebDavClient::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { WebDavClient::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn put_object_with_mtime_if_match(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        WebDavClient::put_object_with_mtime_if_match(self, rel_path, bytes, mtime_ms, expected_etag)
    }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        WebDavClient::put_object_from_file(self, rel_path, src_path, mtime_ms)
    }
    fn put_object_from_file_if_match(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        WebDavClient::put_object_from_file_if_match(self, rel_path, src_path, mtime_ms, expected_etag)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { WebDavClient::delete_object(self, rel_path) }
    fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        WebDavClient::delete_object_if_match(self, rel_path, expected_etag)
    }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { WebDavClient::head_mtime(self, rel_path) }
}

fn strong_if_match_header(expected_etag: Option<&str>) -> Option<String> {
    let raw = expected_etag?.trim();
    if raw.is_empty() || is_weak_size_only_etag(raw) || raw.starts_with("lm:") {
        return None;
    }
    let clean = normalize_etag(raw);
    if clean.is_empty() {
        return None;
    }
    Some(format!("\"{clean}\""))
}

fn xml_escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn dav_entry_to_remote_object(rel: String, entry: &DavEntry) -> RemoteObject {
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
    RemoteObject {
        key: rel,
        etag,
        size: entry.size,
        mtime_ms,
    }
}

struct SyncMultistatus {
    entries: Vec<DavEntry>,
    sync_token: Option<String>,
    truncated: bool,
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
    is_deleted: bool,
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

fn is_not_found_status(status: &str) -> bool {
    status.split_whitespace().nth(1).is_some_and(|code| code == "404")
}

fn is_insufficient_storage_status(status: &str) -> bool {
    status.split_whitespace().nth(1).is_some_and(|code| code == "507")
}

fn parse_multistatus(xml: &[u8]) -> Result<Vec<DavEntry>, String> {
    parse_sync_multistatus(xml).map(|s| s.entries)
}

fn parse_sync_multistatus(xml: &[u8]) -> Result<SyncMultistatus, String> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = Reader::from_str(&text);
    reader.config_mut().trim_text(false);

    let mut out = Vec::new();
    let mut sync_token: Option<String> = None;
    let mut truncated = false;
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
                    "href" | "status" if cur_entry.is_some() && cur_ps.is_none() => {
                        cur_tag = name;
                        text_buf.clear();
                    }
                    "sync-token" if cur_entry.is_none() => {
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
                            "sync-token" => {
                                let trimmed = val.trim();
                                if !trimmed.is_empty() {
                                    sync_token = Some(trimmed.to_string());
                                }
                            }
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
                                } else if is_insufficient_storage_status(&val) {
                                    truncated = true;
                                } else if let Some(entry) = cur_entry.as_mut()
                                    && is_not_found_status(&val)
                                {
                                    entry.is_deleted = true;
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

    Ok(SyncMultistatus { entries: out, sync_token, truncated })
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

    #[test]
    fn webdav_parse_sync_collection_multistatus_extracts_token_upserts_and_deletes() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/dav/OhMyNotes/new.md</d:href>
    <d:propstat>
      <d:prop>
        <d:getetag>"et-new"</d:getetag>
        <d:getcontentlength>42</d:getcontentlength>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/dav/OhMyNotes/gone.md</d:href>
    <d:status>HTTP/1.1 404 Not Found</d:status>
  </d:response>
  <d:sync-token>https://dav.example.com/ns/sync/99</d:sync-token>
</d:multistatus>"#;
        let parsed = parse_sync_multistatus(xml.as_bytes()).unwrap();
        assert_eq!(parsed.sync_token.as_deref(), Some("https://dav.example.com/ns/sync/99"));
        assert_eq!(parsed.entries.len(), 2);
        assert!(!parsed.entries[0].is_deleted);
        assert_eq!(normalize_etag(&parsed.entries[0].etag), "et-new");
        assert_eq!(parsed.entries[0].size, 42);
        assert!(parsed.entries[1].is_deleted);
        assert!(!parsed.truncated);
    }

    fn read_test_http_req(stream: &mut std::net::TcpStream) -> Option<(String, String, Vec<u8>)> {
        use std::io::Read;
        let mut raw = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        while header_end.is_none() {
            let n = stream.read(&mut tmp).ok()?;
            if n == 0 {
                return None;
            }
            raw.extend_from_slice(&tmp[..n]);
            header_end = raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
        }
        let hdr_end = header_end?;
        let hdr_str = String::from_utf8_lossy(&raw[..hdr_end]).to_string();
        let mut lines = hdr_str.lines();
        let req_line = lines.next()?.to_string();
        let mut parts = req_line.split_whitespace();
        let method = parts.next()?.to_string();
        let path = parts.next()?.to_string();
        let content_len = lines
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok()).flatten()
            })
            .unwrap_or(0);
        while raw.len() < hdr_end + content_len {
            let n = stream.read(&mut tmp).ok()?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&tmp[..n]);
        }
        let body = raw[hdr_end..raw.len().min(hdr_end + content_len)].to_vec();
        Some((method, path, body))
    }

    #[test]
    fn webdav_sync_collection_handles_507_pagination_root_delete_405_permanent_and_lm_precondition() {
        use std::io::Write;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming().take(5) {
                let Ok(mut s) = stream else { break };
                let Some((method, path, body_bytes)) = read_test_http_req(&mut s) else { continue };
                let body = String::from_utf8_lossy(&body_bytes);
                let resp = if method == "REPORT" && path.starts_with("/dav/unsupported/") {
                    "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else if method == "REPORT" && body.contains("<d:sync-token/>") {
                    let xml = r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/vault/a.md</d:href><d:propstat><d:prop><d:getetag>"e1"</d:getetag><d:getcontentlength>3</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/vault/</d:href><d:status>HTTP/1.1 507 Insufficient Storage</d:status></d:response>
<d:sync-token>tok-page-1</d:sync-token>
</d:multistatus>"#;
                    format!("HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
                } else if method == "REPORT" && body.contains("tok-page-1") {
                    let xml = r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/vault/b.md</d:href><d:propstat><d:prop><d:getetag>"e2"</d:getetag><d:getcontentlength>4</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:sync-token>tok-page-2</d:sync-token>
</d:multistatus>"#;
                    format!("HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
                } else if method == "REPORT" && body.contains("tok-page-2") {
                    let xml = r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/vault/</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
<d:sync-token>tok-page-3</d:sync-token>
</d:multistatus>"#;
                    format!("HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
                } else if method == "HEAD" {
                    "HTTP/1.1 200 OK\r\nLast-Modified: Wed, 21 Oct 2026 07:28:00 GMT\r\nContent-Length: 9\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                };
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
            }
        });

        let c = WebDavClient::new(WebDavConfig {
            url: format!("http://127.0.0.1:{port}/dav"),
            remote_path: "vault".into(),
            ..Default::default()
        })
        .unwrap();
        let DeltaListing::Full { objects, cursor } = c.list_changes(None).unwrap() else {
            panic!("expected Full after 507 continuation");
        };
        assert_eq!(cursor, "tok-page-2");
        assert_eq!(objects.len(), 2);
        assert!(matches!(c.list_changes(Some(&cursor)).unwrap(), DeltaListing::Reset));

        let c_unsup = WebDavClient::new(WebDavConfig {
            url: format!("http://127.0.0.1:{port}/dav"),
            remote_path: "unsupported".into(),
            ..Default::default()
        })
        .unwrap();
        assert!(matches!(c_unsup.list_changes(None).unwrap(), DeltaListing::UnsupportedPermanent));

        let lm_err = c
            .put_object_with_mtime_if_match("a.md", b"mine", None, Some("lm:Tue, 20 Oct 2026 01:00:00 GMT:3"))
            .unwrap_err();
        assert!(lm_err.contains(PRECONDITION_FAILED_MARKER));
        let _ = handle.join();
    }

    #[test]
    fn webdav_concurrent_uploads_serialize_ensure_dir_and_preserve_unrelated_cached_dirs() {
        use std::io::{ErrorKind, Write};
        use std::net::TcpListener;
        use std::sync::Barrier;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        #[derive(Default)]
        struct DavState {
            dirs: HashSet<String>,
            files: HashMap<String, (Vec<u8>, String)>,
            mkcol_counts: HashMap<String, usize>,
            ver: usize,
        }

        let state = Arc::new(Mutex::new(DavState::default()));
        state.lock().unwrap().dirs.insert(String::new());
        let in_flight_mkcol = Arc::new(AtomicUsize::new(0));
        let max_concurrent_mkcol = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();

        let srv_state = state.clone();
        let srv_in_flight = in_flight_mkcol.clone();
        let srv_max = max_concurrent_mkcol.clone();
        let srv_stop = stop.clone();
        let server_handle = std::thread::spawn(move || {
            let mut conn_handles = Vec::new();
            while !srv_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if srv_stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let st = srv_state.clone();
                        let inflight = srv_in_flight.clone();
                        let max_c = srv_max.clone();
                        conn_handles.push(std::thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            let Some((method, target, body)) = read_test_http_req(&mut stream) else { return };
                            let rel = target
                                .strip_prefix("/dav")
                                .unwrap_or(&target)
                                .trim_matches('/')
                                .to_string();
                            let resp = match method.as_str() {
                                "MKCOL" => {
                                    let active = inflight.fetch_add(1, Ordering::SeqCst) + 1;
                                    max_c.fetch_max(active, Ordering::SeqCst);
                                    std::thread::sleep(Duration::from_millis(15));
                                    let out = {
                                        let mut g = st.lock().unwrap();
                                        *g.mkcol_counts.entry(rel.clone()).or_insert(0) += 1;
                                        let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
                                        if g.dirs.contains(&rel) {
                                            "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                        } else if !g.dirs.contains(parent) {
                                            "HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                        } else {
                                            g.dirs.insert(rel);
                                            "HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                        }
                                    };
                                    inflight.fetch_sub(1, Ordering::SeqCst);
                                    out
                                }
                                "PROPFIND" => {
                                    let exists = st.lock().unwrap().dirs.contains(&rel);
                                    if exists {
                                        let xml = r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:"></d:multistatus>"#;
                                        format!("HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
                                    } else {
                                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                    }
                                }
                                "PUT" => {
                                    let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
                                    let mut g = st.lock().unwrap();
                                    if !g.dirs.contains(parent) {
                                        "HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                    } else {
                                        g.ver += 1;
                                        let etag = format!("et-{}", g.ver);
                                        g.files.insert(rel, (body, etag.clone()));
                                        format!("HTTP/1.1 201 Created\r\nETag: \"{etag}\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                    }
                                }
                                "HEAD" => {
                                    let g = st.lock().unwrap();
                                    if let Some((bytes, etag)) = g.files.get(&rel) {
                                        format!(
                                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"{etag}\"\r\nConnection: close\r\n\r\n",
                                            bytes.len()
                                        )
                                    } else {
                                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                    }
                                }
                                _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                            };
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                        }));
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
            for h in conn_handles {
                let _ = h.join();
            }
        });

        let client = WebDavClient::new(WebDavConfig {
            url: format!("http://127.0.0.1:{port}/dav"),
            remote_path: "vault".into(),
            ..Default::default()
        })
        .unwrap();

        client.put_object("other/keep.md", b"keep").unwrap();
        assert!(client.ensured_dirs.lock().unwrap().contains("vault/other"));

        let tmp_dir = std::env::temp_dir().join(format!("omn-webdav-conc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let barrier = Arc::new(Barrier::new(6));
        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for i in 0..6usize {
                let c = client.clone();
                let b = barrier.clone();
                let file_path = tmp_dir.join(format!("f{i}.md"));
                let payload = format!("content-{i}").into_bytes();
                if i % 2 == 1 {
                    std::fs::write(&file_path, &payload).unwrap();
                }
                handles.push(s.spawn(move || {
                    b.wait();
                    let rel = format!("shared/deep/f{i}.md");
                    if i % 2 == 0 {
                        c.put_object(&rel, &payload).unwrap();
                    } else {
                        c.put_object_from_file(&rel, &file_path, None).unwrap();
                    }
                }));
            }
            for h in handles {
                h.join().unwrap();
            }
        });

        assert_eq!(max_concurrent_mkcol.load(Ordering::SeqCst), 1, "ensure_dir MKCOL must be serialized");
        {
            let g = state.lock().unwrap();
            assert_eq!(g.mkcol_counts.get("vault").copied(), Some(1));
            assert_eq!(g.mkcol_counts.get("vault/other").copied(), Some(1));
            assert_eq!(g.mkcol_counts.get("vault/shared").copied(), Some(1));
            assert_eq!(g.mkcol_counts.get("vault/shared/deep").copied(), Some(1));
            for i in 0..6usize {
                let key = format!("vault/shared/deep/f{i}.md");
                assert_eq!(g.files.get(&key).map(|(b, _)| b.as_slice()), Some(format!("content-{i}").as_bytes()));
            }
        }
        assert!(client.ensured_dirs.lock().unwrap().contains("vault/other"));

        {
            let mut g = state.lock().unwrap();
            g.dirs.remove("vault/shared/deep");
            g.dirs.remove("vault/shared");
        }
        client.put_object("shared/deep/recreated.md", b"recovered").unwrap();
        assert!(client.ensured_dirs.lock().unwrap().contains("vault/other"));
        client.put_object("other/second.md", b"still-cached").unwrap();
        {
            let g = state.lock().unwrap();
            assert_eq!(g.mkcol_counts.get("vault/other").copied(), Some(1), "unrelated cached dir must not be invalidated");
            assert_eq!(g.files.get("vault/shared/deep/recreated.md").map(|(b, _)| b.as_slice()), Some(&b"recovered"[..]));
            assert_eq!(g.files.get("vault/other/second.md").map(|(b, _)| b.as_slice()), Some(&b"still-cached"[..]));
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
        stop.store(true, Ordering::SeqCst);
        let _ = server_handle.join();
    }

    #[test]
    fn webdav_concurrent_empty_remote_path_403_mkcol_toctou_and_list_404_invalidation() {
        use std::io::{ErrorKind, Write};
        use std::net::TcpListener;
        use std::sync::Barrier;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        #[derive(Default)]
        struct Dav403State {
            dirs: HashSet<String>,
            files: HashMap<String, (Vec<u8>, String)>,
            mkcol_counts: HashMap<String, usize>,
            ver: usize,
            toctou_first_put_started: bool,
        }

        let state = Arc::new(Mutex::new(Dav403State::default()));
        state.lock().unwrap().dirs.insert(String::new());
        let toctou_put_entered = Arc::new(Barrier::new(2));
        let toctou_put_resume = Arc::new(Barrier::new(2));
        let in_flight_mkcol = Arc::new(AtomicUsize::new(0));
        let max_concurrent_mkcol = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();

        let srv_state = state.clone();
        let srv_in_flight = in_flight_mkcol.clone();
        let srv_max = max_concurrent_mkcol.clone();
        let srv_stop = stop.clone();
        let srv_entered = toctou_put_entered.clone();
        let srv_resume = toctou_put_resume.clone();
        let server_handle = std::thread::spawn(move || {
            let mut conn_handles = Vec::new();
            while !srv_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if srv_stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let st = srv_state.clone();
                        let inflight = srv_in_flight.clone();
                        let max_c = srv_max.clone();
                        let entered = srv_entered.clone();
                        let resume = srv_resume.clone();
                        conn_handles.push(std::thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            let Some((method, target, body)) = read_test_http_req(&mut stream) else { return };
                            let rel = target
                                .strip_prefix("/dav")
                                .unwrap_or(&target)
                                .trim_matches('/')
                                .to_string();
                            let resp = match method.as_str() {
                                "MKCOL" => {
                                    let active = inflight.fetch_add(1, Ordering::SeqCst) + 1;
                                    max_c.fetch_max(active, Ordering::SeqCst);
                                    std::thread::sleep(Duration::from_millis(10));
                                    let out = {
                                        let mut g = st.lock().unwrap();
                                        *g.mkcol_counts.entry(rel.clone()).or_insert(0) += 1;
                                        let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
                                        if g.dirs.contains(&rel) || !g.dirs.contains(parent) {
                                            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                        } else {
                                            g.dirs.insert(rel);
                                            "HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                        }
                                    };
                                    inflight.fetch_sub(1, Ordering::SeqCst);
                                    out
                                }
                                "PROPFIND" => {
                                    let exists = st.lock().unwrap().dirs.contains(&rel);
                                    if exists {
                                        let xml = r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:"></d:multistatus>"#;
                                        format!("HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
                                    } else {
                                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                    }
                                }
                                "PUT" => {
                                    let pause_this_put = if rel == "toctou/dir/victim.md" {
                                        let mut g = st.lock().unwrap();
                                        if !g.toctou_first_put_started {
                                            g.toctou_first_put_started = true;
                                            true
                                        } else {
                                            false
                                        }
                                    } else {
                                        false
                                    };
                                    if pause_this_put {
                                        entered.wait();
                                        resume.wait();
                                    }
                                    let parent = rel.rsplit_once('/').map_or("", |(p, _)| p);
                                    let mut g = st.lock().unwrap();
                                    if !g.dirs.contains(parent) {
                                        "HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                    } else {
                                        g.ver += 1;
                                        let etag = format!("et-{}", g.ver);
                                        g.files.insert(rel, (body, etag.clone()));
                                        format!("HTTP/1.1 201 Created\r\nETag: \"{etag}\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                    }
                                }
                                "HEAD" => {
                                    let g = st.lock().unwrap();
                                    if let Some((bytes, etag)) = g.files.get(&rel) {
                                        format!(
                                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"{etag}\"\r\nConnection: close\r\n\r\n",
                                            bytes.len()
                                        )
                                    } else {
                                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                                    }
                                }
                                _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                            };
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.flush();
                        }));
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
            for h in conn_handles {
                let _ = h.join();
            }
        });

        let client = WebDavClient::new(WebDavConfig {
            url: format!("http://127.0.0.1:{port}/dav"),
            remote_path: String::new(),
            ..Default::default()
        })
        .unwrap();

        client.put_object("other/keep.md", b"keep").unwrap();
        assert!(client.ensured_dirs.lock().unwrap().contains("other"));

        let barrier = Arc::new(Barrier::new(6));
        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for i in 0..6usize {
                let c = client.clone();
                let b = barrier.clone();
                handles.push(s.spawn(move || {
                    b.wait();
                    c.put_object(&format!("sub/deep/f{i}.md"), format!("v{i}").as_bytes()).unwrap();
                }));
            }
            for h in handles {
                h.join().unwrap();
            }
        });
        assert_eq!(max_concurrent_mkcol.load(Ordering::SeqCst), 1);
        assert!(client.ensured_dirs.lock().unwrap().contains("other"));
        {
            let g = state.lock().unwrap();
            assert_eq!(g.mkcol_counts.get("sub").copied(), Some(1));
            assert_eq!(g.mkcol_counts.get("sub/deep").copied(), Some(1));
        }

        {
            let mut g = state.lock().unwrap();
            g.dirs.remove("sub/deep");
            g.dirs.remove("sub");
        }
        client.put_object("sub/deep/after403.md", b"ok403").unwrap();
        assert!(client.ensured_dirs.lock().unwrap().contains("other"));
        assert_eq!(state.lock().unwrap().mkcol_counts.get("other").copied(), Some(1));

        let c_victim = client.clone();
        let victim_handle = std::thread::spawn(move || {
            c_victim.put_object("toctou/dir/victim.md", b"toctou-ok").unwrap();
        });
        toctou_put_entered.wait();
        client.ensure_dir("toctou/dir").unwrap();
        state.lock().unwrap().dirs.remove("toctou/dir");
        toctou_put_resume.wait();
        victim_handle.join().unwrap();
        assert_eq!(
            state.lock().unwrap().files.get("toctou/dir/victim.md").map(|(b, _)| b.as_slice()),
            Some(&b"toctou-ok"[..])
        );
        assert!(client.ensured_dirs.lock().unwrap().contains("other"));

        state.lock().unwrap().dirs.remove("other");
        let missing_listing = client.list_dir_shallow("other").unwrap();
        assert!(!missing_listing.dir_exists);
        assert!(!client.ensured_dirs.lock().unwrap().contains("other"));
        assert!(client.ensured_dirs.lock().unwrap().contains("sub/deep"));

        stop.store(true, Ordering::SeqCst);
        let _ = server_handle.join();
    }
}
