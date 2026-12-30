use super::oauth::{OAuthAppConfig, OAuthProvider, TokenManager, retry_transient, send_authed};
use super::storage_sync::{
    DeltaChange, DeltaListing, HttpPool, OneDriveConfig, PRECONDITION_FAILED_MARKER, RemoteBackend, RemoteDirListing,
    RemoteObject, SecretStore, encode_uri_path, format_rfc3339_ms, is_hex_len, is_weak_size_only_etag, normalize_etag,
    parse_rfc3339_ms, percent_decode, quickxorhash_bytes, quickxorhash_file, sha1_file, sha1_hex, sha256_file,
    sha256_hex, should_skip_dir_with,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;

const DEFAULT_GRAPH_BASE: &str = "https://graph.microsoft.com/v1.0";
const SIMPLE_UPLOAD_LIMIT: usize = 4 * 1024 * 1024;
const UPLOAD_CHUNK_SIZE: usize = 3_276_800;

#[derive(Clone)]
pub struct OneDriveClient {
    config: OneDriveConfig,
    tokens: TokenManager,
    http: HttpPool,
    graph_base: String,
    remote_prefix: String,
}

impl OneDriveClient {
    pub fn new(backend_id: impl Into<String>, config: OneDriveConfig, secrets: SecretStore) -> Result<Self, String> {
        config.validate()?;
        let app = OAuthAppConfig::for_onedrive(&config);
        let tokens = TokenManager::new(backend_id, OAuthProvider::OneDrive, app, secrets);
        let remote_prefix = config.normalized_remote_path();
        Ok(Self {
            config,
            tokens,
            http: HttpPool::new(),
            graph_base: DEFAULT_GRAPH_BASE.to_string(),
            remote_prefix,
        })
    }

    pub fn with_base_urls(mut self, graph_base: impl Into<String>, token_endpoint: impl Into<String>) -> Self {
        self.graph_base = graph_base.into().trim_end_matches('/').to_string();
        self.tokens = self.tokens.with_token_endpoint(token_endpoint);
        self
    }

    pub fn config(&self) -> &OneDriveConfig {
        &self.config
    }

    pub fn token_manager(&self) -> &TokenManager {
        &self.tokens
    }

    fn root_base(&self) -> String {
        if self.config.use_app_folder {
            format!("{}/me/drive/special/approot", self.graph_base)
        } else {
            format!("{}/me/drive/root", self.graph_base)
        }
    }

    fn full_rel(&self, rel: &str) -> String {
        let clean = rel.trim_matches('/');
        match (self.remote_prefix.is_empty(), clean.is_empty()) {
            (true, true) => String::new(),
            (true, false) => clean.to_string(),
            (false, true) => self.remote_prefix.clone(),
            (false, false) => format!("{}/{clean}", self.remote_prefix),
        }
    }

    fn item_url(&self, rel: &str) -> String {
        let full = self.full_rel(rel);
        if full.is_empty() {
            self.root_base()
        } else {
            format!("{}:/{}", self.root_base(), encode_uri_path(&full))
        }
    }

    fn item_action_url(&self, rel: &str, action: &str) -> String {
        let full = self.full_rel(rel);
        if full.is_empty() {
            format!("{}/{action}", self.root_base())
        } else {
            format!("{}:/{}:/{action}", self.root_base(), encode_uri_path(&full))
        }
    }

    fn raw_children_url(&self, full_dir: &str) -> String {
        let clean = full_dir.trim_matches('/');
        if clean.is_empty() {
            format!("{}/children", self.root_base())
        } else {
            format!("{}:/{}:/children", self.root_base(), encode_uri_path(clean))
        }
    }

    pub fn fetch_account_email(&self) -> Result<Option<String>, String> {
        let url = format!("{}/me/drive", self.graph_base);
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status != 200 {
            return Err(onedrive_error("OneDrive account check failed", resp.status, &resp.body));
        }
        let drive: DriveMeta = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse OneDrive drive response: {e}"))?;
        Ok(drive
            .owner
            .and_then(|o| o.user)
            .and_then(|u| u.email.or(u.display_name))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()))
    }

    pub fn test_connection(&self) -> Result<(), String> {
        let _ = self.fetch_account_email()?;
        let root_url = self.item_url("");
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &root_url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status == 200 {
            return Ok(());
        }
        if resp.status == 404 && !self.remote_prefix.is_empty() {
            return self.ensure_remote_prefix();
        }
        Err(onedrive_error("OneDrive root folder check failed", resp.status, &resp.body))
    }

    fn ensure_remote_prefix(&self) -> Result<(), String> {
        let mut parent = String::new();
        for seg in self.remote_prefix.split('/').filter(|s| !s.is_empty()) {
            let url = self.raw_children_url(&parent);
            let payload = serde_json::json!({
                "name": seg,
                "folder": {},
                "@microsoft.graph.conflictBehavior": "fail",
            });
            let body = serde_json::to_vec(&payload).map_err(|e| format!("serialize OneDrive folder payload: {e}"))?;
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "POST",
                    &url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Content-Type", "application/json"),
                    ],
                    Some(&body),
                )
            })?;
            if !matches!(resp.status, 200 | 201 | 409) {
                return Err(onedrive_error(
                    &format!("OneDrive create folder '{seg}' failed"),
                    resp.status,
                    &resp.body,
                ));
            }
            if !parent.is_empty() {
                parent.push('/');
            }
            parent.push_str(seg);
        }
        Ok(())
    }

    pub fn list_dir_shallow(&self, rel_dir: &str) -> Result<RemoteDirListing, String> {
        let dir = rel_dir.trim_matches('/');
        let mut files: Vec<RemoteObject> = Vec::new();
        let mut subdirs: Vec<String> = Vec::new();
        let mut seen_files: HashSet<String> = HashSet::new();
        let mut seen_dirs: HashSet<String> = HashSet::new();
        let mut next_url = Some(format!(
            "{}?$select=id,name,size,eTag,cTag,file,folder,fileSystemInfo,lastModifiedDateTime&$top=200",
            self.item_action_url(dir, "children")
        ));
        let mut seen_links: HashSet<String> = HashSet::new();
        while let Some(url) = next_url.take() {
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
            })?;
            if resp.status == 404 {
                return Ok(RemoteDirListing { dir_exists: false, files: Vec::new(), subdirs: Vec::new() });
            }
            if resp.status != 200 {
                return Err(onedrive_error(&format!("OneDrive list '{dir}' failed"), resp.status, &resp.body));
            }
            let page: ChildrenResp = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse OneDrive children response: {e}"))?;
            for item in page.value {
                if item.deleted.is_some() || item.name.is_empty() {
                    continue;
                }
                let rel = if dir.is_empty() {
                    item.name.clone()
                } else {
                    format!("{dir}/{}", item.name)
                };
                if item.folder.is_some() {
                    if !should_skip_dir_with(&rel, true) && seen_dirs.insert(rel.clone()) {
                        subdirs.push(rel);
                    }
                } else if item.file.is_some() && seen_files.insert(rel.clone()) {
                    let size = item.size.unwrap_or(0);
                    let mtime_ms = item_mtime_ms(&item);
                    let etag = item_etag(&item, size);
                    files.push(RemoteObject {
                        key: rel,
                        etag,
                        size,
                        mtime_ms,
                    });
                }
            }
            if let Some(link) = page.next_link.filter(|s| !s.is_empty())
                && seen_links.insert(link.clone())
            {
                next_url = Some(link);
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
            return Err("OneDrive path must not be empty".to_string());
        }
        let url = self.item_action_url(clean, "content");
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send_no_redirect("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status == 200 {
            return Ok(resp.body);
        }
        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .header("location")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("OneDrive download '{clean}' redirect missing Location header"))?;
            let dl = retry_transient(|| self.http.send("GET", loc, &[], None))?;
            if dl.status == 200 {
                return Ok(dl.body);
            }
            return Err(onedrive_error(&format!("OneDrive blob download '{clean}' failed"), dl.status, &dl.body));
        }
        Err(onedrive_error(&format!("OneDrive download '{clean}' failed"), resp.status, &resp.body))
    }

    pub fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("OneDrive path must not be empty".to_string());
        }
        let url = self.item_action_url(clean, "content");
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.download_to_file("GET", &url, &[("Authorization", auth.as_str())], false, dest_path)
        })?;
        if resp.status == 200 {
            return Ok(resp.bytes_written);
        }
        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            let loc = resp
                .header("location")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("OneDrive download '{clean}' redirect missing Location header"))?;
            let dl = retry_transient(|| self.http.download_to_file("GET", loc, &[], true, dest_path))?;
            if dl.status == 200 {
                return Ok(dl.bytes_written);
            }
            return Err(onedrive_error(&format!("OneDrive blob download '{clean}' failed"), dl.status, &dl.error_body));
        }
        Err(onedrive_error(&format!("OneDrive download '{clean}' failed"), resp.status, &resp.error_body))
    }

    pub fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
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
            return Err("OneDrive path must not be empty".to_string());
        }
        let http_if_match = if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            self.verify_remote_etag(clean, exp)?.flatten()
        } else {
            None
        };
        let total = std::fs::metadata(src_path)
            .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
            .len();
        if total <= SIMPLE_UPLOAD_LIMIT as u64 {
            let bytes = std::fs::read(src_path)
                .map_err(|e| format!("read upload file {}: {e}", src_path.display()))?;
            return self.put_simple(clean, &bytes, mtime_ms, http_if_match.as_deref());
        }
        self.put_upload_session_file(clean, src_path, total, mtime_ms)
    }

    fn put_upload_session_file(&self, clean: &str, src_path: &Path, total: u64, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let url = self.item_action_url(clean, "createUploadSession");
        let mut item_obj = serde_json::Map::new();
        item_obj.insert(
            "@microsoft.graph.conflictBehavior".to_string(),
            serde_json::Value::String("replace".to_string()),
        );
        if let Some(ms) = mtime_ms {
            item_obj.insert(
                "fileSystemInfo".to_string(),
                serde_json::json!({ "lastModifiedDateTime": format_rfc3339_ms(ms) }),
            );
        }
        let req_body = serde_json::to_vec(&serde_json::json!({ "item": serde_json::Value::Object(item_obj) }))
            .map_err(|e| format!("serialize OneDrive upload session request: {e}"))?;
        let init_resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "POST",
                &url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/json"),
                ],
                Some(&req_body),
            )
        })?;
        if !(200..300).contains(&init_resp.status) {
            return Err(onedrive_error(&format!("OneDrive createUploadSession '{clean}' failed"), init_resp.status, &init_resp.body));
        }
        let session: UploadSessionResp = serde_json::from_slice(&init_resp.body)
            .map_err(|e| format!("parse OneDrive upload session response: {e}"))?;
        let upload_url = session.upload_url.trim();
        if upload_url.is_empty() {
            return Err("OneDrive createUploadSession response missing uploadUrl".to_string());
        }

        let chunk_sz = UPLOAD_CHUNK_SIZE as u64;
        let mut offset = 0u64;
        while offset < total {
            let end_excl = (offset + chunk_sz).min(total);
            let chunk_len = end_excl - offset;
            let range = format!("bytes {offset}-{}/{total}", end_excl - 1);
            let resp = retry_transient(|| {
                self.http.send_file(
                    "PUT",
                    upload_url,
                    &[
                        ("Content-Type", "application/octet-stream"),
                        ("Content-Range", range.as_str()),
                    ],
                    src_path,
                    offset,
                    chunk_len,
                    true,
                )
            })?;
            if resp.status == 202 && end_excl < total {
                offset = end_excl;
                continue;
            }
            if (200..300).contains(&resp.status) {
                let parsed_item = serde_json::from_slice::<DriveItem>(&resp.body).ok();
                if let Some(ref item) = parsed_item {
                    verify_onedrive_item_file(clean, item, src_path, total)?;
                }
                let etag = parsed_item
                    .and_then(|item| item_etag_opt(&item))
                    .or(resp.etag);
                return Ok(etag);
            }
            return Err(onedrive_error(&format!("OneDrive chunk upload '{clean}' failed"), resp.status, &resp.body));
        }
        Err(format!("OneDrive upload session '{clean}' ended without completion"))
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
            return Err("OneDrive path must not be empty".to_string());
        }
        let http_if_match = if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            self.verify_remote_etag(clean, exp)?.flatten()
        } else {
            None
        };
        if bytes.len() <= SIMPLE_UPLOAD_LIMIT {
            self.put_simple(clean, bytes, mtime_ms, http_if_match.as_deref())
        } else {
            self.put_upload_session(clean, bytes, mtime_ms)
        }
    }

    fn verify_remote_etag(&self, clean: &str, expected_etag: &str) -> Result<Option<Option<String>>, String> {
        let exp = normalize_etag(expected_etag);
        if exp.is_empty() || is_weak_size_only_etag(&exp) {
            return Ok(Some(None));
        }
        let url = format!("{}?$select=id,size,eTag,cTag,file", self.item_url(clean));
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&resp.status) {
            return Err(onedrive_error(&format!("OneDrive metadata '{clean}' failed"), resp.status, &resp.body));
        }
        let item: DriveItem = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse OneDrive metadata response: {e}"))?;
        let cur = item_etag(&item, item.size.unwrap_or(0));
        if !cur.is_empty() && !is_weak_size_only_etag(&cur) && cur != exp {
            return Err(format!(
                "{PRECONDITION_FAILED_MARKER} OneDrive '{clean}' modified concurrently (expected {exp}, found {cur})"
            ));
        }
        Ok(Some(item.e_tag.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())))
    }

    fn put_simple(&self, clean: &str, bytes: &[u8], mtime_ms: Option<u64>, http_if_match: Option<&str>) -> Result<Option<String>, String> {
        let url = self.item_action_url(clean, "content");
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            let mut headers = vec![
                ("Authorization", auth.as_str()),
                ("Content-Type", "application/octet-stream"),
            ];
            if let Some(im) = http_if_match {
                headers.push(("If-Match", im));
            }
            self.http.send("PUT", &url, &headers, Some(bytes))
        })?;
        if resp.status == 412 && http_if_match.is_some() {
            return Err(format!("{PRECONDITION_FAILED_MARKER} OneDrive '{clean}' modified concurrently (HTTP 412)"));
        }
        if !(200..300).contains(&resp.status) {
            return Err(onedrive_error(&format!("OneDrive upload '{clean}' failed"), resp.status, &resp.body));
        }
        let parsed_item = serde_json::from_slice::<DriveItem>(&resp.body).ok();
        if let Some(ref item) = parsed_item {
            verify_onedrive_item(clean, item, bytes)?;
        }
        let mut etag = parsed_item
            .and_then(|item| item_etag_opt(&item))
            .or(resp.etag);

        if let Some(ms) = mtime_ms {
            let patch_url = self.item_url(clean);
            let patch_payload = serde_json::json!({
                "fileSystemInfo": {
                    "lastModifiedDateTime": format_rfc3339_ms(ms),
                }
            });
            let patch_body = serde_json::to_vec(&patch_payload)
                .map_err(|e| format!("serialize OneDrive fileSystemInfo: {e}"))?;
            let patch_resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "PATCH",
                    &patch_url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Content-Type", "application/json"),
                    ],
                    Some(&patch_body),
                )
            })?;
            if (200..300).contains(&patch_resp.status)
                && let Ok(patched) = serde_json::from_slice::<DriveItem>(&patch_resp.body)
                && let Some(e) = item_etag_opt(&patched)
            {
                etag = Some(e);
            }
        }
        Ok(etag)
    }

    fn put_upload_session(&self, clean: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let url = self.item_action_url(clean, "createUploadSession");
        let mut item_obj = serde_json::Map::new();
        item_obj.insert(
            "@microsoft.graph.conflictBehavior".to_string(),
            serde_json::Value::String("replace".to_string()),
        );
        if let Some(ms) = mtime_ms {
            item_obj.insert(
                "fileSystemInfo".to_string(),
                serde_json::json!({ "lastModifiedDateTime": format_rfc3339_ms(ms) }),
            );
        }
        let req_body = serde_json::to_vec(&serde_json::json!({ "item": serde_json::Value::Object(item_obj) }))
            .map_err(|e| format!("serialize OneDrive upload session request: {e}"))?;
        let init_resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "POST",
                &url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/json"),
                ],
                Some(&req_body),
            )
        })?;
        if !(200..300).contains(&init_resp.status) {
            return Err(onedrive_error(&format!("OneDrive createUploadSession '{clean}' failed"), init_resp.status, &init_resp.body));
        }
        let session: UploadSessionResp = serde_json::from_slice(&init_resp.body)
            .map_err(|e| format!("parse OneDrive upload session response: {e}"))?;
        let upload_url = session.upload_url.trim();
        if upload_url.is_empty() {
            return Err("OneDrive createUploadSession response missing uploadUrl".to_string());
        }

        let total = bytes.len();
        let mut offset = 0usize;
        while offset < total {
            let end_excl = (offset + UPLOAD_CHUNK_SIZE).min(total);
            let chunk = &bytes[offset..end_excl];
            let range = format!("bytes {offset}-{}/{total}", end_excl - 1);
            let resp = retry_transient(|| {
                self.http.send(
                    "PUT",
                    upload_url,
                    &[
                        ("Content-Type", "application/octet-stream"),
                        ("Content-Range", range.as_str()),
                    ],
                    Some(chunk),
                )
            })?;
            if resp.status == 202 && end_excl < total {
                offset = end_excl;
                continue;
            }
            if (200..300).contains(&resp.status) {
                let parsed_item = serde_json::from_slice::<DriveItem>(&resp.body).ok();
                if let Some(ref item) = parsed_item {
                    verify_onedrive_item(clean, item, bytes)?;
                }
                let etag = parsed_item
                    .and_then(|item| item_etag_opt(&item))
                    .or(resp.etag);
                return Ok(etag);
            }
            return Err(onedrive_error(&format!("OneDrive chunk upload '{clean}' failed"), resp.status, &resp.body));
        }
        Err(format!("OneDrive upload session '{clean}' ended without completion"))
    }

    pub fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("OneDrive path must not be empty".to_string());
        }
        let url = format!("{}?$select=fileSystemInfo,lastModifiedDateTime", self.item_url(clean));
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&resp.status) {
            return Err(onedrive_error(&format!("OneDrive metadata '{clean}' failed"), resp.status, &resp.body));
        }
        let item: DriveItem = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse OneDrive metadata response: {e}"))?;
        Ok(item_mtime_ms(&item))
    }

    pub fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        let mut state: OneDriveDeltaCursor = match cursor {
            None => OneDriveDeltaCursor {
                v: 1,
                delta_link: String::new(),
                root_id: String::new(),
                root_path: String::new(),
                items: BTreeMap::new(),
                folders: BTreeMap::new(),
            },
            Some(raw) => match serde_json::from_str::<OneDriveDeltaCursor>(raw) {
                Ok(st) if st.v == 1 && !st.delta_link.is_empty() => st,
                _ => return Ok(DeltaListing::Reset),
            },
        };
        let initial_url = if cursor.is_none() {
            format!(
                "{}?$select=id,name,size,eTag,cTag,file,folder,root,deleted,parentReference,fileSystemInfo,lastModifiedDateTime&$top=200",
                self.item_action_url("", "delta")
            )
        } else {
            state.delta_link.clone()
        };
        let mut next_url = Some(initial_url);
        let mut seen_links = HashSet::new();
        let mut raw_items: Vec<DriveItem> = Vec::new();
        let mut new_delta_link: Option<String> = None;

        while let Some(url) = next_url.take() {
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
            })?;
            if resp.status == 410 {
                return Ok(DeltaListing::Reset);
            }
            if cursor.is_none() && matches!(resp.status, 404 | 405 | 501) {
                return Ok(DeltaListing::Unsupported);
            }
            if resp.status != 200 {
                let msg = onedrive_error("OneDrive delta failed", resp.status, &resp.body);
                if cursor.is_some() && msg.to_ascii_lowercase().contains("resync") {
                    return Ok(DeltaListing::Reset);
                }
                return Err(msg);
            }
            let page: ChildrenResp = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse OneDrive delta response: {e}"))?;
            raw_items.extend(page.value);
            if let Some(dl) = page.delta_link.filter(|s| !s.is_empty()) {
                new_delta_link = Some(dl);
            }
            if let Some(nl) = page.next_link.filter(|s| !s.is_empty())
                && seen_links.insert(nl.clone())
            {
                next_url = Some(nl);
            }
        }

        let Some(dl) = new_delta_link else {
            return Ok(if cursor.is_some() { DeltaListing::Reset } else { DeltaListing::Unsupported });
        };
        state.delta_link = dl;

        let mut last_idx_by_id: HashMap<String, usize> = HashMap::with_capacity(raw_items.len());
        for (idx, item) in raw_items.iter().enumerate() {
            if !item.id.is_empty() {
                last_idx_by_id.insert(item.id.clone(), idx);
            }
        }
        let deduped_items: Vec<DriveItem> = raw_items
            .into_iter()
            .enumerate()
            .filter(|(idx, item)| item.id.is_empty() || last_idx_by_id.get(&item.id).copied() == Some(*idx))
            .map(|(_, item)| item)
            .collect();

        let decoded_parent_tail = |raw_path: &str| -> String {
            let tail = raw_path.split_once(":/").map_or("", |(_, t)| t).trim_matches('/');
            tail.split('/')
                .filter(|s| !s.is_empty())
                .map(percent_decode)
                .collect::<Vec<_>>()
                .join("/")
        };

        let resolve_rel = |item: &DriveItem, folders: &BTreeMap<String, String>, root_id: &str, root_path: &str| -> Option<String> {
            if item.name.is_empty() {
                return None;
            }
            if let Some(pr) = item.parent_reference.as_ref() {
                if let Some(pid) = pr.id.as_deref() {
                    if !root_id.is_empty() && pid == root_id {
                        return Some(item.name.clone());
                    }
                    if let Some(dir) = folders.get(pid) {
                        return Some(if dir.is_empty() { item.name.clone() } else { format!("{dir}/{}", item.name) });
                    }
                }
                if let Some(raw_path) = pr.path.as_deref() {
                    let after_colon = decoded_parent_tail(raw_path);
                    let pref = if !root_path.is_empty() {
                        root_path.trim_matches('/')
                    } else if !self.config.use_app_folder {
                        self.remote_prefix.trim_matches('/')
                    } else {
                        return None;
                    };
                    if pref.is_empty() {
                        return Some(if after_colon.is_empty() {
                            item.name.clone()
                        } else {
                            format!("{after_colon}/{}", item.name)
                        });
                    }
                    let after_segs: Vec<&str> = after_colon.split('/').filter(|s| !s.is_empty()).collect();
                    let pref_segs: Vec<&str> = pref.split('/').filter(|s| !s.is_empty()).collect();
                    if after_segs.len() >= pref_segs.len()
                        && after_segs.iter().zip(pref_segs.iter()).all(|(a, b)| a.eq_ignore_ascii_case(b))
                    {
                        let sub = after_segs[pref_segs.len()..].join("/");
                        return Some(if sub.is_empty() { item.name.clone() } else { format!("{sub}/{}", item.name) });
                    }
                }
            }
            None
        };

        if cursor.is_none() {
            let mut objects = Vec::new();
            let mut seen_keys = HashSet::new();
            let active_folder_ids: HashSet<&str> = deduped_items
                .iter()
                .filter(|item| item.deleted.is_none() && item.folder.is_some() && !item.id.is_empty())
                .map(|item| item.id.as_str())
                .collect();

            for item in &deduped_items {
                if item.deleted.is_some() || item.folder.is_none() || item.id.is_empty() {
                    continue;
                }
                let decoded_full = item.parent_reference.as_ref().and_then(|p| p.path.as_deref()).map(|rp| {
                    let tail = decoded_parent_tail(rp);
                    if tail.is_empty() { item.name.clone() } else { format!("{tail}/{}", item.name) }
                });
                let is_root = if !self.config.use_app_folder {
                    (self.remote_prefix.is_empty() && item.root.is_some())
                        || (!self.remote_prefix.is_empty()
                            && decoded_full.as_deref().is_some_and(|full| {
                                full.eq_ignore_ascii_case(self.remote_prefix.trim_matches('/'))
                            }))
                } else {
                    let parent_outside = item
                        .parent_reference
                        .as_ref()
                        .and_then(|p| p.id.as_deref())
                        .is_none_or(|pid| !active_folder_ids.contains(pid));
                    let matches_prefix = if self.remote_prefix.is_empty() {
                        true
                    } else {
                        let pref_segs: Vec<&str> = self.remote_prefix.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
                        decoded_full.as_deref().is_some_and(|full| {
                            let segs: Vec<&str> = full.split('/').filter(|s| !s.is_empty()).collect();
                            segs.len() >= pref_segs.len()
                                && segs[segs.len() - pref_segs.len()..]
                                    .iter()
                                    .zip(pref_segs.iter())
                                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
                        })
                    };
                    parent_outside && matches_prefix
                };
                if is_root {
                    state.root_id = item.id.clone();
                    state.root_path = if item.root.is_some() {
                        String::new()
                    } else {
                        decoded_full.unwrap_or_else(|| self.remote_prefix.trim_matches('/').to_string())
                    };
                    state.folders.insert(item.id.clone(), String::new());
                    break;
                }
            }
            if state.root_id.is_empty() && !self.config.use_app_folder {
                state.root_path = self.remote_prefix.trim_matches('/').to_string();
            }

            for _ in 0..32 {
                let mut added = false;
                for item in &deduped_items {
                    if item.deleted.is_some() || item.folder.is_none() || item.id.is_empty() || state.folders.contains_key(&item.id) {
                        continue;
                    }
                    if let Some(rel) = resolve_rel(item, &state.folders, &state.root_id, &state.root_path) {
                        state.folders.insert(item.id.clone(), rel);
                        added = true;
                    }
                }
                if !added { break; }
            }
            let mut unresolved_files = 0usize;
            for item in &deduped_items {
                if item.deleted.is_some() || item.file.is_none() {
                    continue;
                }
                let Some(rel) = resolve_rel(item, &state.folders, &state.root_id, &state.root_path) else {
                    unresolved_files += 1;
                    continue;
                };
                if rel.is_empty() || !seen_keys.insert(rel.clone()) {
                    continue;
                }
                if !item.id.is_empty() {
                    state.items.insert(item.id.clone(), rel.clone());
                }
                let size = item.size.unwrap_or(0);
                objects.push(RemoteObject {
                    key: rel,
                    etag: item_etag(item, size),
                    size,
                    mtime_ms: item_mtime_ms(item),
                });
            }
            if unresolved_files > 0 && objects.is_empty() {
                return Ok(DeltaListing::Unsupported);
            }
            objects.sort_by(|a, b| a.key.cmp(&b.key));
            let cursor_json = serde_json::to_string(&state)
                .map_err(|e| format!("serialize OneDrive delta cursor: {e}"))?;
            Ok(DeltaListing::Full { objects, cursor: cursor_json })
        } else {
            let mut changes = Vec::new();
            let mut deferred_folders: Vec<DriveItem> = Vec::new();
            let mut deferred_files: Vec<DriveItem> = Vec::new();
            for item in deduped_items {
                if item.deleted.is_some() {
                    if !item.id.is_empty() {
                        if !state.root_id.is_empty() && item.id == state.root_id {
                            return Ok(DeltaListing::Reset);
                        }
                        if let Some(old_rel) = state.items.remove(&item.id) {
                            changes.push(DeltaChange::Delete(old_rel));
                        }
                        if let Some(old_dir) = state.folders.remove(&item.id) {
                            if old_dir.is_empty() {
                                return Ok(DeltaListing::Reset);
                            }
                            let pref = format!("{old_dir}/");
                            state.items.retain(|_, v| !v.starts_with(&pref));
                            state.folders.retain(|_, v| !v.starts_with(&pref));
                            changes.push(DeltaChange::DeletePrefix(pref));
                        }
                    }
                    continue;
                }
                if item.folder.is_some() {
                    if item.id != state.root_id {
                        deferred_folders.push(item);
                    }
                    continue;
                }
                if item.file.is_some() {
                    deferred_files.push(item);
                }
            }
            for _ in 0..32 {
                let mut progress = false;
                let mut remaining = Vec::new();
                for item in deferred_folders {
                    match resolve_rel(&item, &state.folders, &state.root_id, &state.root_path) {
                        Some(rel_dir) => {
                            if let Some(prev_dir) = state.folders.get(&item.id)
                                && prev_dir != &rel_dir
                            {
                                return Ok(DeltaListing::Reset);
                            }
                            if !item.id.is_empty() {
                                state.folders.insert(item.id, rel_dir);
                            }
                            progress = true;
                        }
                        None => remaining.push(item),
                    }
                }
                deferred_folders = remaining;
                if deferred_folders.is_empty() || !progress {
                    break;
                }
            }
            if !deferred_folders.is_empty() {
                return Ok(DeltaListing::Reset);
            }
            for item in deferred_files {
                let Some(rel) = resolve_rel(&item, &state.folders, &state.root_id, &state.root_path) else {
                    if !item.id.is_empty()
                        && let Some(old_rel) = state.items.remove(&item.id)
                    {
                        changes.push(DeltaChange::Delete(old_rel));
                    }
                    continue;
                };
                if !item.id.is_empty()
                    && let Some(old_rel) = state.items.insert(item.id.clone(), rel.clone())
                    && old_rel != rel
                {
                    changes.push(DeltaChange::Delete(old_rel));
                }
                let size = item.size.unwrap_or(0);
                changes.push(DeltaChange::Upsert(RemoteObject {
                    key: rel,
                    etag: item_etag(&item, size),
                    size,
                    mtime_ms: item_mtime_ms(&item),
                }));
            }
            let cursor_json = serde_json::to_string(&state)
                .map_err(|e| format!("serialize OneDrive delta cursor: {e}"))?;
            Ok(DeltaListing::Changes { changes, cursor: cursor_json })
        }
    }

    pub fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        self.delete_object_if_match(rel_path, None)
    }

    pub fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("OneDrive path must not be empty".to_string());
        }
        let http_if_match = if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            match self.verify_remote_etag(clean, exp)? {
                None => return Ok(()),
                Some(et) => et,
            }
        } else {
            None
        };
        let url = self.item_url(clean);
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            let mut headers = vec![("Authorization", auth.as_str())];
            if let Some(ref im) = http_if_match {
                headers.push(("If-Match", im.as_str()));
            }
            self.http.send("DELETE", &url, &headers, None)
        })?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            Ok(())
        } else if resp.status == 412 && http_if_match.is_some() {
            Err(format!("{PRECONDITION_FAILED_MARKER} OneDrive '{clean}' modified concurrently (HTTP 412)"))
        } else {
            Err(onedrive_error(&format!("OneDrive delete '{clean}' failed"), resp.status, &resp.body))
        }
    }
}

impl RemoteBackend for OneDriveClient {
    fn test_connection(&self) -> Result<(), String> { OneDriveClient::test_connection(self) }
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { OneDriveClient::list_objects(self) }
    fn supports_shallow_dir_listing(&self) -> bool { true }
    fn list_dir_shallow(&self, rel_dir: &str) -> Option<Result<RemoteDirListing, String>> {
        Some(OneDriveClient::list_dir_shallow(self, rel_dir))
    }
    fn supports_delta_sync(&self) -> bool { true }
    fn case_insensitive_paths(&self) -> bool { true }
    fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        OneDriveClient::list_changes(self, cursor)
    }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { OneDriveClient::get_object(self, rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        OneDriveClient::get_object_to_file(self, rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { OneDriveClient::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { OneDriveClient::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn put_object_with_mtime_if_match(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        OneDriveClient::put_object_with_mtime_if_match(self, rel_path, bytes, mtime_ms, expected_etag)
    }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        OneDriveClient::put_object_from_file(self, rel_path, src_path, mtime_ms)
    }
    fn put_object_from_file_if_match(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        OneDriveClient::put_object_from_file_if_match(self, rel_path, src_path, mtime_ms, expected_etag)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { OneDriveClient::delete_object(self, rel_path) }
    fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        OneDriveClient::delete_object_if_match(self, rel_path, expected_etag)
    }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { OneDriveClient::head_mtime(self, rel_path) }
    fn remote_content_matches(&self, obj: &RemoteObject, local_bytes: &[u8], local_sha256: &str) -> Option<bool> {
        if obj.size != local_bytes.len() as u64 {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 64) {
            return Some(etag.eq_ignore_ascii_case(local_sha256));
        }
        if is_hex_len(&etag, 40) {
            return Some(etag.eq_ignore_ascii_case(&sha1_hex(local_bytes)));
        }
        if is_quickxor_hash(&etag) {
            return Some(etag == quickxorhash_bytes(local_bytes));
        }
        None
    }
    fn remote_content_matches_file(&self, obj: &RemoteObject, local_path: &Path, local_size: u64, local_sha256: &str) -> Option<bool> {
        if obj.size != local_size {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 64) {
            return Some(etag.eq_ignore_ascii_case(local_sha256));
        }
        if is_hex_len(&etag, 40)
            && let Ok((local_sha1, sz)) = sha1_file(local_path)
            && sz == local_size
        {
            return Some(etag.eq_ignore_ascii_case(&local_sha1));
        }
        if is_quickxor_hash(&etag)
            && let Ok((local_qxh, sz)) = quickxorhash_file(local_path)
            && sz == local_size
        {
            return Some(etag == local_qxh);
        }
        None
    }
}

fn is_quickxor_hash(s: &str) -> bool {
    s.len() == 28 && s.ends_with('=') && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

fn verify_onedrive_item_file(clean: &str, item: &DriveItem, src_path: &Path, total: u64) -> Result<(), String> {
    if let Some(sz) = item.size && sz != total {
        return Err(format!(
            "OneDrive upload '{clean}' integrity check failed: remote size {sz} != expected {total}"
        ));
    }
    if let Some(hashes) = item.file.as_ref().and_then(|f| f.hashes.as_ref()) {
        if let Some(ref qxh) = hashes.quick_xor_hash {
            let norm = normalize_etag(qxh);
            if is_quickxor_hash(&norm) {
                let (expected, _) = quickxorhash_file(src_path)
                    .map_err(|e| format!("hash upload file {}: {e}", src_path.display()))?;
                if norm != expected {
                    return Err(format!(
                        "OneDrive upload '{clean}' integrity check failed: remote quickXorHash {norm} != expected {expected}"
                    ));
                }
            }
        }
        if let Some(ref sha256) = hashes.sha256_hash {
            let norm = normalize_etag(sha256);
            if is_hex_len(&norm, 64) {
                let (expected, _) = sha256_file(src_path)
                    .map_err(|e| format!("hash upload file {}: {e}", src_path.display()))?;
                if !norm.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "OneDrive upload '{clean}' integrity check failed: remote SHA256 {norm} != expected {expected}"
                    ));
                }
            }
        }
        if let Some(ref sha1) = hashes.sha1_hash {
            let norm = normalize_etag(sha1);
            if is_hex_len(&norm, 40) {
                let (expected, _) = sha1_file(src_path)
                    .map_err(|e| format!("hash upload file {}: {e}", src_path.display()))?;
                if !norm.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "OneDrive upload '{clean}' integrity check failed: remote SHA1 {norm} != expected {expected}"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn verify_onedrive_item(clean: &str, item: &DriveItem, bytes: &[u8]) -> Result<(), String> {
    if let Some(sz) = item.size && sz != bytes.len() as u64 {
        return Err(format!(
            "OneDrive upload '{clean}' integrity check failed: remote size {sz} != expected {}",
            bytes.len()
        ));
    }
    if let Some(hashes) = item.file.as_ref().and_then(|f| f.hashes.as_ref()) {
        if let Some(ref sha256) = hashes.sha256_hash {
            let norm = normalize_etag(sha256);
            if is_hex_len(&norm, 64) {
                let expected = sha256_hex(bytes);
                if !norm.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "OneDrive upload '{clean}' integrity check failed: remote SHA256 {norm} != expected {expected}"
                    ));
                }
            }
        }
        if let Some(ref sha1) = hashes.sha1_hash {
            let norm = normalize_etag(sha1);
            if is_hex_len(&norm, 40) {
                let expected = sha1_hex(bytes);
                if !norm.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "OneDrive upload '{clean}' integrity check failed: remote SHA1 {norm} != expected {expected}"
                    ));
                }
            }
        }
    }
    Ok(())
}

fn item_mtime_ms(item: &DriveItem) -> Option<u64> {
    item.file_system_info
        .as_ref()
        .and_then(|f| f.last_modified_date_time.as_deref())
        .and_then(parse_rfc3339_ms)
        .or_else(|| item.last_modified_date_time.as_deref().and_then(parse_rfc3339_ms))
}

fn item_etag_opt(item: &DriveItem) -> Option<String> {
    let hashes = item.file.as_ref().and_then(|f| f.hashes.as_ref());
    hashes
        .and_then(|h| h.quick_xor_hash.as_deref())
        .map(normalize_etag)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            hashes
                .and_then(|h| h.sha256_hash.as_deref())
                .map(normalize_etag)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            hashes
                .and_then(|h| h.sha1_hash.as_deref())
                .map(normalize_etag)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| item.c_tag.as_deref().map(normalize_etag).filter(|s| !s.is_empty()))
        .or_else(|| item.e_tag.as_deref().map(normalize_etag).filter(|s| !s.is_empty()))
}

fn item_etag(item: &DriveItem, size: u64) -> String {
    item_etag_opt(item).unwrap_or_else(|| format!("sz:{size}"))
}

#[derive(Deserialize)]
struct DriveMeta {
    owner: Option<DriveOwner>,
}

#[derive(Deserialize)]
struct DriveOwner {
    user: Option<DriveUser>,
}

#[derive(Deserialize)]
struct DriveUser {
    email: Option<String>,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct OneDriveDeltaCursor {
    v: u32,
    delta_link: String,
    #[serde(default)]
    root_id: String,
    #[serde(default)]
    root_path: String,
    #[serde(default)]
    items: BTreeMap<String, String>,
    #[serde(default)]
    folders: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct ChildrenResp {
    #[serde(default)]
    value: Vec<DriveItem>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
    #[serde(rename = "@odata.deltaLink")]
    delta_link: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DriveParentRef {
    id: Option<String>,
    path: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DriveItem {
    #[serde(default)]
    id: String,
    name: String,
    size: Option<u64>,
    #[serde(rename = "eTag")]
    e_tag: Option<String>,
    #[serde(rename = "cTag")]
    c_tag: Option<String>,
    file: Option<FileFacet>,
    folder: Option<serde_json::Value>,
    root: Option<serde_json::Value>,
    deleted: Option<serde_json::Value>,
    #[serde(rename = "parentReference")]
    parent_reference: Option<DriveParentRef>,
    #[serde(rename = "fileSystemInfo")]
    file_system_info: Option<FileSystemInfo>,
    #[serde(rename = "lastModifiedDateTime")]
    last_modified_date_time: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FileFacet {
    hashes: Option<FileHashes>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FileHashes {
    #[serde(rename = "quickXorHash")]
    quick_xor_hash: Option<String>,
    #[serde(rename = "sha256Hash")]
    sha256_hash: Option<String>,
    #[serde(rename = "sha1Hash")]
    sha1_hash: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FileSystemInfo {
    #[serde(rename = "lastModifiedDateTime")]
    last_modified_date_time: Option<String>,
}

#[derive(Deserialize)]
struct UploadSessionResp {
    #[serde(rename = "uploadUrl", default)]
    upload_url: String,
}

#[derive(Deserialize)]
struct GraphErrEnvelope {
    error: Option<GraphErrBody>,
}

#[derive(Deserialize)]
struct GraphErrBody {
    code: Option<String>,
    message: Option<String>,
}

fn onedrive_error(action: &str, status: u16, body: &[u8]) -> String {
    let parsed = serde_json::from_slice::<GraphErrEnvelope>(body).ok().and_then(|e| e.error);
    let code = parsed.as_ref().and_then(|b| b.code.as_deref()).map(str::trim).filter(|s| !s.is_empty());
    let msg = parsed.as_ref().and_then(|b| b.message.as_deref()).map(str::trim).filter(|s| !s.is_empty());
    match (status, code, msg) {
        (401 | 403, Some(c), Some(m)) => format!("{action} (HTTP {status} {c}): {m}"),
        (401 | 403, _, _) => format!("{action} (HTTP {status}): authentication or permissions failed; reconnect OneDrive"),
        (_, Some(c), Some(m)) => format!("{action} (HTTP {status} {c}): {m}"),
        (_, Some(c), None) => format!("{action} (HTTP {status} {c})"),
        (_, None, Some(m)) => format!("{action} (HTTP {status}): {m}"),
        _ => format!("{action} (HTTP {status})"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::oauth::mock_http::{MockResp, MockServer};
    use super::super::storage_sync::OAuthTokenSet;
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    fn seeded_secrets(backend_id: &str, access: &str, refresh: &str) -> SecretStore {
        let secrets = SecretStore::memory();
        secrets
            .set_oauth_tokens(
                backend_id,
                &OAuthTokenSet {
                    access_token: access.into(),
                    refresh_token: refresh.into(),
                    expires_at: crate::time::now() + 3600,
                    token_type: "Bearer".into(),
                    scope: "offline_access Files.ReadWrite.AppFolder".into(),
                },
            )
            .unwrap();
        secrets
    }

    #[test]
    fn onedrive_download_redirect_strips_authorization_header() {
        let blob_saw_auth = Arc::new(AtomicBool::new(false));
        let blob_saw_auth_bg = blob_saw_auth.clone();
        let blob_server = MockServer::start(move |req| {
            if req.header("authorization").is_some() {
                blob_saw_auth_bg.store(true, Ordering::SeqCst);
                return MockResp::json(400, r#"{"error":"unexpected auth on pre-signed blob"}"#);
            }
            assert_eq!(req.path(), "/blob/secret-sig");
            MockResp::bytes(200, b"hello from azure blob".to_vec())
        });
        let blob_url = format!("{}/blob/secret-sig", blob_server.base_url());

        let graph_server = MockServer::start(move |req| {
            assert_eq!(req.header("authorization"), Some("Bearer od-tok"));
            if req.method == "GET" && req.path() == "/v1.0/me/drive/special/approot:/notes/doc.md:/content" {
                return MockResp::empty(302).with_header("Location", blob_url.clone());
            }
            MockResp::json(404, r#"{"error":{"code":"itemNotFound","message":"not found"}}"#)
        });

        let secrets = seeded_secrets("od-1", "od-tok", "od-rt");
        let cfg = OneDriveConfig {
            client_id: "od-cid".into(),
            remote_path: String::new(),
            use_app_folder: true,
            ..Default::default()
        };
        let client = OneDriveClient::new("od-1", cfg, secrets)
            .unwrap()
            .with_base_urls(format!("{}/v1.0", graph_server.base_url()), format!("{}/token", graph_server.base_url()));

        let data = client.get_object("notes/doc.md").unwrap();
        assert_eq!(data, b"hello from azure blob");
        assert!(!blob_saw_auth.load(Ordering::SeqCst));
    }

    #[test]
    fn onedrive_test_list_put_patch_delete_and_401_refresh() {
        let stored: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
        let patched_mtime: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let refreshes = Arc::new(AtomicUsize::new(0));
        let stored_bg = stored.clone();
        let patched_bg = patched_mtime.clone();
        let refreshes_bg = refreshes.clone();

        let next_link_holder: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let next_link_bg = next_link_holder.clone();

        let server = MockServer::start(move |req| {
            if req.method == "POST" && req.path() == "/token" {
                refreshes_bg.fetch_add(1, Ordering::SeqCst);
                return MockResp::json(
                    200,
                    r#"{"access_token":"od-fresh","refresh_token":"od-rt-2","expires_in":3600,"token_type":"Bearer"}"#,
                );
            }
            if req.header("authorization") != Some("Bearer od-fresh") {
                return MockResp::json(401, r#"{"error":{"code":"InvalidAuthenticationToken","message":"expired"}}"#);
            }
            if req.method == "GET" && req.path() == "/v1.0/me/drive" {
                return MockResp::json(200, r#"{"id":"drv-1","owner":{"user":{"email":"bob@example.com"}}}"#);
            }
            if req.method == "GET" && req.path() == "/v1.0/me/drive/root:/Vault" {
                return MockResp::json(200, r#"{"id":"root-v","name":"Vault","folder":{}}"#);
            }
            if req.method == "GET" && req.path() == "/v1.0/me/drive/root:/Vault:/children" {
                if req.query().contains("page=2") {
                    return MockResp::json(
                        200,
                        r#"{"value":[{"name":"sub","folder":{}}]}"#,
                    );
                }
                let next = next_link_bg.lock().unwrap().clone();
                return MockResp::json(
                    200,
                    format!(
                        r#"{{"@odata.nextLink":"{next}","value":[{{"name":"a.md","size":12,"cTag":"ct-1","file":{{"hashes":{{"quickXorHash":"qxh-1"}}}},"fileSystemInfo":{{"lastModifiedDateTime":"2026-12-16T08:30:00Z"}}}}]}}"#
                    ),
                );
            }
            if req.method == "GET" && req.path() == "/v1.0/me/drive/root:/Vault/sub:/children" {
                return MockResp::json(
                    200,
                    r#"{"value":[{"name":"中文.md","size":20,"eTag":"\"et-2\"","file":{},"lastModifiedDateTime":"2026-12-16T09:00:00Z"}]}"#,
                );
            }
            if req.method == "PUT" && req.path() == "/v1.0/me/drive/root:/Vault/new.md:/content" {
                *stored_bg.lock().unwrap() = req.body;
                return MockResp::json(
                    200,
                    r#"{"name":"new.md","file":{"hashes":{"quickXorHash":"qxh-new"}}}"#,
                );
            }
            if req.method == "PATCH" && req.path() == "/v1.0/me/drive/root:/Vault/new.md" {
                let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                let ts = v["fileSystemInfo"]["lastModifiedDateTime"].as_str().unwrap().to_string();
                *patched_bg.lock().unwrap() = Some(ts);
                return MockResp::json(
                    200,
                    r#"{"name":"new.md","file":{"hashes":{"quickXorHash":"qxh-new"}}}"#,
                );
            }
            if req.method == "DELETE" && req.path() == "/v1.0/me/drive/root:/Vault/new.md" {
                return MockResp::empty(204);
            }
            MockResp::json(404, r#"{"error":{"code":"itemNotFound","message":"missing"}}"#)
        });
        *next_link_holder.lock().unwrap() = format!("{}/v1.0/me/drive/root:/Vault:/children?page=2", server.base_url());

        let secrets = seeded_secrets("od-2", "od-stale", "od-rt-1");
        let cfg = OneDriveConfig {
            client_id: "od-cid".into(),
            remote_path: "Vault".into(),
            use_app_folder: false,
            ..Default::default()
        };
        let client = OneDriveClient::new("od-2", cfg, secrets.clone())
            .unwrap()
            .with_base_urls(format!("{}/v1.0", server.base_url()), format!("{}/token", server.base_url()));

        client.test_connection().unwrap();
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);
        assert_eq!(secrets.get_oauth_tokens("od-2").unwrap().unwrap().refresh_token, "od-rt-2");

        let list = client.list_objects().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].key, "a.md");
        assert_eq!(list[0].etag, "qxh-1");
        assert_eq!(list[0].mtime_ms, parse_rfc3339_ms("2026-12-16T08:30:00Z"));
        assert_eq!(list[1].key, "sub/中文.md");
        assert_eq!(list[1].etag, "et-2");
        assert_eq!(list[1].mtime_ms, parse_rfc3339_ms("2026-12-16T09:00:00Z"));

        let ts = parse_rfc3339_ms("2026-12-16T10:15:30.500Z").unwrap();
        let etag = client.put_object_with_mtime("new.md", b"hello od", Some(ts)).unwrap();
        assert_eq!(etag.as_deref(), Some("qxh-new"));
        assert_eq!(*stored.lock().unwrap(), b"hello od");
        assert_eq!(patched_mtime.lock().unwrap().as_deref(), Some("2026-12-16T10:15:30.500Z"));

        client.delete_object("new.md").unwrap();
    }

    #[test]
    fn onedrive_list_changes_delta_nested_folders_delete_and_410_reset() {
        let dl_holder: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let dl_bg = dl_holder.clone();
        let server = MockServer::start(move |req| {
            let dl = dl_bg.lock().unwrap().clone();
            if req.method == "GET" && req.path() == "/v1.0/me/drive/root:/Vault:/delta" {
                let body = format!(
                    r#"{{"value":[
                        {{"id":"root-v","name":"Vault","folder":{{"childCount":1}},"parentReference":{{"path":"/drive/root:"}}}},
                        {{"id":"dir-1","name":"notes","folder":{{"childCount":1}},"parentReference":{{"id":"root-v","path":"/drive/root:/Vault"}}}},
                        {{"id":"f-1","name":"a.md","size":4,"file":{{"hashes":{{"quickXorHash":"q1"}}}},"parentReference":{{"id":"dir-1","path":"/drive/root:/Vault/notes"}}}}
                    ],"@odata.deltaLink":"{dl}?token=t1"}}"#
                );
                return MockResp::json(200, body);
            }
            if req.method == "GET" && req.path() == "/v1.0/me/drive/root:/Vault:/delta-next" {
                if req.query().contains("token=t1") {
                    let body = format!(
                        r#"{{"value":[
                            {{"id":"dir-3","name":"leaf","folder":{{"childCount":1}},"parentReference":{{"id":"dir-2"}}}},
                            {{"id":"dir-2","name":"sub","folder":{{"childCount":1}},"parentReference":{{"id":"dir-1"}}}},
                            {{"id":"f-2","name":"b.md","size":6,"file":{{"hashes":{{"quickXorHash":"q2"}}}},"parentReference":{{"id":"dir-3"}}}},
                            {{"id":"f-1","name":"a.md","deleted":{{"state":"deleted"}}}}
                        ],"@odata.deltaLink":"{dl}?token=t2"}}"#
                    );
                    return MockResp::json(200, body);
                }
                if req.query().contains("token=t2") {
                    return MockResp::json(410, r#"{"error":{"code":"resyncRequired"}}"#);
                }
            }
            MockResp::json(404, "{}")
        });
        *dl_holder.lock().unwrap() = format!("{}/v1.0/me/drive/root:/Vault:/delta-next", server.base_url());

        let secrets = seeded_secrets("od-delta", "od-ok", "od-rt");
        let cfg = OneDriveConfig { client_id: "od-cid".into(), remote_path: "Vault".into(), use_app_folder: false, ..Default::default() };
        let client = OneDriveClient::new("od-delta", cfg, secrets)
            .unwrap()
            .with_base_urls(format!("{}/v1.0", server.base_url()), format!("{}/token", server.base_url()));

        let DeltaListing::Full { objects, cursor } = client.list_changes(None).unwrap() else {
            panic!("expected Full");
        };
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].key, "notes/a.md");

        let DeltaListing::Changes { changes, cursor: c2 } = client.list_changes(Some(&cursor)).unwrap() else {
            panic!("expected Changes");
        };
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "notes/sub/leaf/b.md" && o.etag == "q2")));
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Delete(k) if k == "notes/a.md")));

        assert!(matches!(client.list_changes(Some(&c2)).unwrap(), DeltaListing::Reset));
    }

    #[test]
    fn onedrive_delta_app_folder_percent_encoded_dedup_and_if_match() {
        let dl_holder: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        let dl_bg = dl_holder.clone();
        let server = MockServer::start(move |req| {
            let dl = dl_bg.lock().unwrap().clone();
            if req.method == "GET" && req.path() == "/v1.0/me/drive/special/approot:/My%20Vault:/delta" {
                let body = format!(
                    r#"{{"value":[
                        {{"id":"app-v","name":"My Vault","folder":{{"childCount":1}},"parentReference":{{"id":"app-root","path":"/drive/root:/Apps/OhMyNotes"}}}},
                        {{"id":"d-1","name":"My Notes","folder":{{"childCount":1}},"parentReference":{{"id":"app-v","path":"/drive/root:/Apps/OhMyNotes/My%20Vault"}}}},
                        {{"id":"f-1","name":"a.md","size":4,"file":{{"hashes":{{"quickXorHash":"q1"}}}},"parentReference":{{"id":"d-1","path":"/drive/root:/Apps/OhMyNotes/My%20Vault/My%20Notes"}}}},
                        {{"id":"f-tmp","name":"tmp.md","size":2,"file":{{"hashes":{{"quickXorHash":"qt"}}}},"parentReference":{{"id":"app-v"}}}},
                        {{"id":"f-tmp","name":"tmp.md","deleted":{{"state":"deleted"}}}}
                    ],"@odata.deltaLink":"{dl}?token=t1"}}"#
                );
                return MockResp::json(200, body);
            }
            if req.method == "GET" && req.path() == "/v1.0/me/drive/special/approot:/My%20Vault:/delta-next" {
                let body = format!(
                    r#"{{"value":[
                        {{"id":"f-ghost","name":"g.md","size":3,"file":{{"hashes":{{"quickXorHash":"qg"}}}},"parentReference":{{"id":"app-v"}}}},
                        {{"id":"f-ghost","name":"g.md","deleted":{{"state":"deleted"}}}},
                        {{"id":"f-2","name":"b.md","size":5,"file":{{"hashes":{{"quickXorHash":"q2"}}}},"parentReference":{{"path":"/drive/root:/Apps/OhMyNotes/My%20Vault/My%20Notes"}}}}
                    ],"@odata.deltaLink":"{dl}?token=t2"}}"#
                );
                return MockResp::json(200, body);
            }
            if req.method == "GET" && req.path().ends_with("/a.md") {
                return MockResp::json(200, r#"{"id":"f-1","name":"a.md","size":4,"eTag":"\"et-live\"","file":{"hashes":{"quickXorHash":"q-other"}}}"#);
            }
            MockResp::json(404, "{}")
        });
        *dl_holder.lock().unwrap() = format!("{}/v1.0/me/drive/special/approot:/My%20Vault:/delta-next", server.base_url());

        let secrets = seeded_secrets("od-app-delta", "od-ok", "od-rt");
        let cfg = OneDriveConfig { client_id: "od-cid".into(), remote_path: "My Vault".into(), use_app_folder: true, ..Default::default() };
        let client = OneDriveClient::new("od-app-delta", cfg, secrets)
            .unwrap()
            .with_base_urls(format!("{}/v1.0", server.base_url()), format!("{}/token", server.base_url()));

        let DeltaListing::Full { objects, cursor } = client.list_changes(None).unwrap() else {
            panic!("expected Full");
        };
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].key, "My Notes/a.md");

        let DeltaListing::Changes { changes, .. } = client.list_changes(Some(&cursor)).unwrap() else {
            panic!("expected Changes");
        };
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "My Notes/b.md" && o.etag == "q2")));
        assert!(!changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "g.md")));

        assert!(client.put_object_with_mtime_if_match("My Notes/a.md", b"mine", None, Some("q1")).unwrap_err().contains(PRECONDITION_FAILED_MARKER));
        assert!(client.delete_object_if_match("My Notes/a.md", Some("q1")).unwrap_err().contains(PRECONDITION_FAILED_MARKER));
    }
}
