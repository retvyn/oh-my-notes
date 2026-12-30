use super::oauth::{OAuthAppConfig, OAuthProvider, TokenManager, retry_transient, send_authed};
use super::storage_sync::{
    HttpPool, OneDriveConfig, RemoteBackend, RemoteDirListing, RemoteObject, SecretStore, encode_uri_path,
    format_rfc3339_ms, is_hex_len, normalize_etag, parse_rfc3339_ms, quickxorhash_bytes, quickxorhash_file,
    sha1_file, sha1_hex, sha256_file, sha256_hex, should_skip_dir_with,
};
use serde::Deserialize;
use std::collections::{HashSet, VecDeque};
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
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("OneDrive path must not be empty".to_string());
        }
        let total = std::fs::metadata(src_path)
            .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
            .len();
        if total <= SIMPLE_UPLOAD_LIMIT as u64 {
            let bytes = std::fs::read(src_path)
                .map_err(|e| format!("read upload file {}: {e}", src_path.display()))?;
            return self.put_simple(clean, &bytes, mtime_ms);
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
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("OneDrive path must not be empty".to_string());
        }
        if bytes.len() <= SIMPLE_UPLOAD_LIMIT {
            self.put_simple(clean, bytes, mtime_ms)
        } else {
            self.put_upload_session(clean, bytes, mtime_ms)
        }
    }

    fn put_simple(&self, clean: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let url = self.item_action_url(clean, "content");
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "PUT",
                &url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/octet-stream"),
                ],
                Some(bytes),
            )
        })?;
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

    pub fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("OneDrive path must not be empty".to_string());
        }
        let url = self.item_url(clean);
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("DELETE", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            Ok(())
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
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { OneDriveClient::get_object(self, rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        OneDriveClient::get_object_to_file(self, rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { OneDriveClient::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { OneDriveClient::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        OneDriveClient::put_object_from_file(self, rel_path, src_path, mtime_ms)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { OneDriveClient::delete_object(self, rel_path) }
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

#[derive(Deserialize)]
struct ChildrenResp {
    #[serde(default)]
    value: Vec<DriveItem>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DriveItem {
    name: String,
    size: Option<u64>,
    #[serde(rename = "eTag")]
    e_tag: Option<String>,
    #[serde(rename = "cTag")]
    c_tag: Option<String>,
    file: Option<FileFacet>,
    folder: Option<serde_json::Value>,
    deleted: Option<serde_json::Value>,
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
}
