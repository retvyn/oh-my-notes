use super::oauth::{OAuthAppConfig, OAuthProvider, TokenManager, send_authed};
use super::storage_sync::{
    DeltaChange, DeltaListing, DropboxConfig, HttpPool, PRECONDITION_FAILED_MARKER, RemoteBackend, RemoteObject,
    SECRET_OAUTH_CLIENT_SECRET, SecretStore, dropbox_content_hash, dropbox_content_hash_file, format_rfc3339_secs,
    is_hex_len, is_weak_size_only_etag, json_escape_ascii, normalize_etag, parse_rfc3339_ms,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const DEFAULT_API_BASE: &str = "https://api.dropboxapi.com";
const DEFAULT_CONTENT_BASE: &str = "https://content.dropboxapi.com";
const SIMPLE_UPLOAD_LIMIT: usize = 64 * 1024 * 1024;
const SESSION_CHUNK_SIZE: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct DropboxClient {
    config: DropboxConfig,
    tokens: TokenManager,
    http: HttpPool,
    api_base: String,
    content_base: String,
    root_path: String,
}

impl DropboxClient {
    pub fn new(backend_id: impl Into<String>, config: DropboxConfig, secrets: SecretStore) -> Result<Self, String> {
        config.validate()?;
        let id = backend_id.into();
        let client_secret = secrets.get(&id, SECRET_OAUTH_CLIENT_SECRET)?;
        let app = OAuthAppConfig::for_dropbox(&config, client_secret);
        let tokens = TokenManager::new(id, OAuthProvider::Dropbox, app, secrets);
        let root_path = config.normalized_remote_path();
        Ok(Self {
            config,
            tokens,
            http: HttpPool::new(),
            api_base: DEFAULT_API_BASE.to_string(),
            content_base: DEFAULT_CONTENT_BASE.to_string(),
            root_path,
        })
    }

    pub fn with_base_urls(
        mut self,
        api_base: impl Into<String>,
        content_base: impl Into<String>,
        token_endpoint: impl Into<String>,
    ) -> Self {
        self.api_base = api_base.into().trim_end_matches('/').to_string();
        self.content_base = content_base.into().trim_end_matches('/').to_string();
        self.tokens = self.tokens.with_token_endpoint(token_endpoint);
        self
    }

    pub fn config(&self) -> &DropboxConfig {
        &self.config
    }

    pub fn token_manager(&self) -> &TokenManager {
        &self.tokens
    }

    fn dropbox_path(&self, rel_path: &str) -> Result<String, String> {
        let clean = rel_path.trim_matches('/');
        if clean.is_empty() {
            return Err("Dropbox path must not be empty".to_string());
        }
        if self.root_path.is_empty() {
            Ok(format!("/{clean}"))
        } else {
            Ok(format!("{}/{clean}", self.root_path))
        }
    }

    fn is_root_or_ancestor_path(&self, raw: &str) -> bool {
        let segs: Vec<&str> = raw.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        let root_segs: Vec<&str> = self.root_path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        if segs.is_empty() || segs.len() > root_segs.len() {
            return false;
        }
        segs.iter()
            .zip(root_segs.iter())
            .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
    }

    fn strip_root_path(&self, raw: &str) -> Option<String> {
        let segs: Vec<&str> = raw.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        let root_segs: Vec<&str> = self.root_path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() <= root_segs.len() {
            return None;
        }
        for (a, b) in segs.iter().zip(root_segs.iter()) {
            if a.to_lowercase() != b.to_lowercase() {
                return None;
            }
        }
        Some(segs[root_segs.len()..].join("/"))
    }

    pub fn fetch_account_email(&self) -> Result<Option<String>, String> {
        let url = format!("{}/2/users/get_current_account", self.api_base);
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("POST", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status != 200 {
            return Err(dropbox_error("Dropbox account check failed", resp.status, &resp.body));
        }
        let acct: AccountResp = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Dropbox account response: {e}"))?;
        Ok(acct.email.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
    }

    pub fn test_connection(&self) -> Result<(), String> {
        let _ = self.fetch_account_email()?;
        Ok(())
    }

    pub fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        let first_url = format!("{}/2/files/list_folder", self.api_base);
        let first_body = serde_json::to_vec(&serde_json::json!({
            "path": self.root_path,
            "recursive": true,
            "include_deleted": false,
            "limit": 2000,
        }))
        .map_err(|e| format!("serialize Dropbox list_folder request: {e}"))?;

        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "POST",
                &first_url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/json"),
                ],
                Some(&first_body),
            )
        })?;
        if resp.status == 409 && is_path_not_found(&resp.body) {
            return Ok(Vec::new());
        }
        if resp.status != 200 {
            return Err(dropbox_error("Dropbox list_folder failed", resp.status, &resp.body));
        }

        let mut page: ListFolderResp = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Dropbox list_folder response: {e}"))?;
        let mut objects: Vec<RemoteObject> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();
        let mut seen_cursors: HashSet<String> = HashSet::new();

        loop {
            for entry in page.entries {
                if entry.tag != "file" {
                    continue;
                }
                let raw_path = if !entry.path_display.is_empty() {
                    entry.path_display.as_str()
                } else {
                    entry.path_lower.as_str()
                };
                let Some(rel) = self.strip_root_path(raw_path) else {
                    continue;
                };
                if rel.is_empty() || !seen_keys.insert(rel.clone()) {
                    continue;
                }
                let size = entry.size.unwrap_or(0);
                let etag = dropbox_etag(&entry, size);
                let mtime_ms = entry_mtime_ms(&entry);
                objects.push(RemoteObject {
                    key: rel,
                    etag,
                    size,
                    mtime_ms,
                });
            }
            if !page.has_more || page.cursor.is_empty() || !seen_cursors.insert(page.cursor.clone()) {
                break;
            }
            let cont_url = format!("{}/2/files/list_folder/continue", self.api_base);
            let cont_body = serde_json::to_vec(&serde_json::json!({ "cursor": page.cursor }))
                .map_err(|e| format!("serialize Dropbox list_folder/continue request: {e}"))?;
            let next_resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "POST",
                    &cont_url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Content-Type", "application/json"),
                    ],
                    Some(&cont_body),
                )
            })?;
            if next_resp.status != 200 {
                return Err(dropbox_error("Dropbox list_folder/continue failed", next_resp.status, &next_resp.body));
            }
            page = serde_json::from_slice(&next_resp.body)
                .map_err(|e| format!("parse Dropbox list_folder/continue response: {e}"))?;
        }

        objects.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(objects)
    }

    pub fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let full = self.dropbox_path(rel_path)?;
        let arg = encode_dropbox_arg(&serde_json::json!({ "path": full }))?;
        let url = format!("{}/2/files/download", self.content_base);
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "POST",
                &url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Dropbox-API-Arg", arg.as_str()),
                ],
                None,
            )
        })?;
        if resp.status == 200 {
            Ok(resp.body)
        } else {
            Err(dropbox_error(&format!("Dropbox download '{rel_path}' failed"), resp.status, &resp.body))
        }
    }

    pub fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        let full = self.dropbox_path(rel_path)?;
        let arg = encode_dropbox_arg(&serde_json::json!({ "path": full }))?;
        let url = format!("{}/2/files/download", self.content_base);
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.download_to_file(
                "POST",
                &url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Dropbox-API-Arg", arg.as_str()),
                ],
                true,
                dest_path,
            )
        })?;
        if resp.status == 200 {
            Ok(resp.bytes_written)
        } else {
            Err(dropbox_error(&format!("Dropbox download '{rel_path}' failed"), resp.status, &resp.error_body))
        }
    }

    pub fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
    }

    fn verify_remote_rev(&self, rel_path: &str, expected_etag: &str) -> Result<Option<Option<String>>, String> {
        let exp = normalize_etag(expected_etag);
        if exp.is_empty() || is_weak_size_only_etag(&exp) {
            return Ok(Some(None));
        }
        let full = self.dropbox_path(rel_path)?;
        let url = format!("{}/2/files/get_metadata", self.api_base);
        let body = serde_json::to_vec(&serde_json::json!({ "path": full }))
            .map_err(|e| format!("serialize Dropbox get_metadata request: {e}"))?;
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
        if resp.status == 409 && is_path_not_found(&resp.body) {
            return Ok(None);
        }
        if resp.status != 200 {
            return Err(dropbox_error(&format!("Dropbox metadata '{rel_path}' failed"), resp.status, &resp.body));
        }
        let meta: FileEntry = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Dropbox metadata response: {e}"))?;
        let cur = dropbox_etag(&meta, meta.size.unwrap_or(0));
        if !cur.is_empty() && !is_weak_size_only_etag(&cur) && !cur.eq_ignore_ascii_case(&exp) {
            return Err(format!(
                "{PRECONDITION_FAILED_MARKER} Dropbox '{rel_path}' modified concurrently (expected {exp}, found {cur})"
            ));
        }
        Ok(Some(meta.rev.map(|r| r.trim().to_string()).filter(|r| !r.is_empty())))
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
        let full = self.dropbox_path(rel_path)?;
        let update_rev = if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            self.verify_remote_rev(rel_path, exp)?.flatten()
        } else {
            None
        };
        let commit = build_commit_info(&full, mtime_ms, update_rev.as_deref());
        let total = std::fs::metadata(src_path)
            .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
            .len();
        if total <= SESSION_CHUNK_SIZE as u64 {
            let arg = encode_dropbox_arg(&commit)?;
            let url = format!("{}/2/files/upload", self.content_base);
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send_file(
                    "POST",
                    &url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Dropbox-API-Arg", arg.as_str()),
                        ("Content-Type", "application/octet-stream"),
                    ],
                    src_path,
                    0,
                    total,
                    true,
                )
            })?;
            if resp.status == 409 && update_rev.is_some() && is_conflict_error(&resp.body) {
                return Err(format!("{PRECONDITION_FAILED_MARKER} Dropbox '{rel_path}' modified concurrently (HTTP 409)"));
            }
            if resp.status != 200 {
                return Err(dropbox_error(&format!("Dropbox upload '{rel_path}' failed"), resp.status, &resp.body));
            }
            let meta: FileEntry = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse Dropbox upload response: {e}"))?;
            verify_dropbox_entry_file(rel_path, &meta, src_path, total)?;
            Ok(dropbox_etag_opt(&meta))
        } else {
            self.put_upload_session_file(rel_path, src_path, total, commit, update_rev.is_some())
        }
    }

    fn put_upload_session_file(&self, rel_path: &str, src_path: &Path, total: u64, commit: serde_json::Value, conditional: bool) -> Result<Option<String>, String> {
        let chunk_sz = SESSION_CHUNK_SIZE as u64;
        let first_len = chunk_sz.min(total);
        let start_arg = encode_dropbox_arg(&serde_json::json!({ "close": false }))?;
        let start_url = format!("{}/2/files/upload_session/start", self.content_base);
        let start_resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send_file(
                "POST",
                &start_url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Dropbox-API-Arg", start_arg.as_str()),
                    ("Content-Type", "application/octet-stream"),
                ],
                src_path,
                0,
                first_len,
                true,
            )
        })?;
        if start_resp.status != 200 {
            return Err(dropbox_error(&format!("Dropbox upload_session/start '{rel_path}' failed"), start_resp.status, &start_resp.body));
        }
        let started: UploadSessionStartResp = serde_json::from_slice(&start_resp.body)
            .map_err(|e| format!("parse Dropbox upload_session/start response: {e}"))?;
        if started.session_id.is_empty() {
            return Err("Dropbox upload_session/start returned empty session_id".to_string());
        }

        let mut offset = first_len;
        let append_url = format!("{}/2/files/upload_session/append_v2", self.content_base);
        while total.saturating_sub(offset) > chunk_sz {
            let append_arg = encode_dropbox_arg(&serde_json::json!({
                "cursor": {
                    "session_id": started.session_id,
                    "offset": offset,
                },
                "close": false,
            }))?;
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send_file(
                    "POST",
                    &append_url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Dropbox-API-Arg", append_arg.as_str()),
                        ("Content-Type", "application/octet-stream"),
                    ],
                    src_path,
                    offset,
                    chunk_sz,
                    true,
                )
            })?;
            if resp.status != 200 {
                return Err(dropbox_error(&format!("Dropbox upload_session/append_v2 '{rel_path}' failed"), resp.status, &resp.body));
            }
            offset += chunk_sz;
        }

        let finish_url = format!("{}/2/files/upload_session/finish", self.content_base);
        let finish_arg = encode_dropbox_arg(&serde_json::json!({
            "cursor": {
                "session_id": started.session_id,
                "offset": offset,
            },
            "commit": commit,
        }))?;
        let final_len = total.saturating_sub(offset);
        let finish_resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send_file(
                "POST",
                &finish_url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Dropbox-API-Arg", finish_arg.as_str()),
                    ("Content-Type", "application/octet-stream"),
                ],
                src_path,
                offset,
                final_len,
                true,
            )
        })?;
        if finish_resp.status == 409 && conditional && is_conflict_error(&finish_resp.body) {
            return Err(format!("{PRECONDITION_FAILED_MARKER} Dropbox '{rel_path}' modified concurrently (HTTP 409)"));
        }
        if finish_resp.status != 200 {
            return Err(dropbox_error(&format!("Dropbox upload_session/finish '{rel_path}' failed"), finish_resp.status, &finish_resp.body));
        }
        let meta: FileEntry = serde_json::from_slice(&finish_resp.body)
            .map_err(|e| format!("parse Dropbox upload_session/finish response: {e}"))?;
        verify_dropbox_entry_file(rel_path, &meta, src_path, total)?;
        Ok(dropbox_etag_opt(&meta))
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
        let full = self.dropbox_path(rel_path)?;
        let update_rev = if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            self.verify_remote_rev(rel_path, exp)?.flatten()
        } else {
            None
        };
        let commit = build_commit_info(&full, mtime_ms, update_rev.as_deref());
        if bytes.len() <= SIMPLE_UPLOAD_LIMIT {
            let arg = encode_dropbox_arg(&commit)?;
            let url = format!("{}/2/files/upload", self.content_base);
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "POST",
                    &url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Dropbox-API-Arg", arg.as_str()),
                        ("Content-Type", "application/octet-stream"),
                    ],
                    Some(bytes),
                )
            })?;
            if resp.status == 409 && update_rev.is_some() && is_conflict_error(&resp.body) {
                return Err(format!("{PRECONDITION_FAILED_MARKER} Dropbox '{rel_path}' modified concurrently (HTTP 409)"));
            }
            if resp.status != 200 {
                return Err(dropbox_error(&format!("Dropbox upload '{rel_path}' failed"), resp.status, &resp.body));
            }
            let meta: FileEntry = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse Dropbox upload response: {e}"))?;
            verify_dropbox_entry(rel_path, &meta, bytes)?;
            Ok(dropbox_etag_opt(&meta))
        } else {
            self.put_upload_session(rel_path, bytes, commit, update_rev.is_some())
        }
    }

    fn put_upload_session(&self, rel_path: &str, bytes: &[u8], commit: serde_json::Value, conditional: bool) -> Result<Option<String>, String> {
        let first_end = SESSION_CHUNK_SIZE.min(bytes.len());
        let start_arg = encode_dropbox_arg(&serde_json::json!({ "close": false }))?;
        let start_url = format!("{}/2/files/upload_session/start", self.content_base);
        let start_resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "POST",
                &start_url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Dropbox-API-Arg", start_arg.as_str()),
                    ("Content-Type", "application/octet-stream"),
                ],
                Some(&bytes[..first_end]),
            )
        })?;
        if start_resp.status != 200 {
            return Err(dropbox_error(&format!("Dropbox upload_session/start '{rel_path}' failed"), start_resp.status, &start_resp.body));
        }
        let started: UploadSessionStartResp = serde_json::from_slice(&start_resp.body)
            .map_err(|e| format!("parse Dropbox upload_session/start response: {e}"))?;
        if started.session_id.is_empty() {
            return Err("Dropbox upload_session/start returned empty session_id".to_string());
        }

        let mut offset = first_end;
        let append_url = format!("{}/2/files/upload_session/append_v2", self.content_base);
        while bytes.len().saturating_sub(offset) > SESSION_CHUNK_SIZE {
            let end = offset + SESSION_CHUNK_SIZE;
            let append_arg = encode_dropbox_arg(&serde_json::json!({
                "cursor": {
                    "session_id": started.session_id,
                    "offset": offset as u64,
                },
                "close": false,
            }))?;
            let chunk = &bytes[offset..end];
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "POST",
                    &append_url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Dropbox-API-Arg", append_arg.as_str()),
                        ("Content-Type", "application/octet-stream"),
                    ],
                    Some(chunk),
                )
            })?;
            if resp.status != 200 {
                return Err(dropbox_error(&format!("Dropbox upload_session/append_v2 '{rel_path}' failed"), resp.status, &resp.body));
            }
            offset = end;
        }

        let finish_url = format!("{}/2/files/upload_session/finish", self.content_base);
        let finish_arg = encode_dropbox_arg(&serde_json::json!({
            "cursor": {
                "session_id": started.session_id,
                "offset": offset as u64,
            },
            "commit": commit,
        }))?;
        let final_chunk = &bytes[offset..];
        let finish_resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "POST",
                &finish_url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Dropbox-API-Arg", finish_arg.as_str()),
                    ("Content-Type", "application/octet-stream"),
                ],
                Some(final_chunk),
            )
        })?;
        if finish_resp.status == 409 && conditional && is_conflict_error(&finish_resp.body) {
            return Err(format!("{PRECONDITION_FAILED_MARKER} Dropbox '{rel_path}' modified concurrently (HTTP 409)"));
        }
        if finish_resp.status != 200 {
            return Err(dropbox_error(&format!("Dropbox upload_session/finish '{rel_path}' failed"), finish_resp.status, &finish_resp.body));
        }
        let meta: FileEntry = serde_json::from_slice(&finish_resp.body)
            .map_err(|e| format!("parse Dropbox upload_session/finish response: {e}"))?;
        verify_dropbox_entry(rel_path, &meta, bytes)?;
        Ok(dropbox_etag_opt(&meta))
    }

    pub fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        let full = self.dropbox_path(rel_path)?;
        let url = format!("{}/2/files/get_metadata", self.api_base);
        let body = serde_json::to_vec(&serde_json::json!({ "path": full }))
            .map_err(|e| format!("serialize Dropbox get_metadata request: {e}"))?;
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
        if resp.status == 409 && is_path_not_found(&resp.body) {
            return Ok(None);
        }
        if resp.status != 200 {
            return Err(dropbox_error(&format!("Dropbox metadata '{rel_path}' failed"), resp.status, &resp.body));
        }
        let meta: FileEntry = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Dropbox metadata response: {e}"))?;
        Ok(entry_mtime_ms(&meta))
    }

    pub fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        let mut page: ListFolderResp = match cursor {
            None => {
                let first_url = format!("{}/2/files/list_folder", self.api_base);
                let first_body = serde_json::to_vec(&serde_json::json!({
                    "path": self.root_path,
                    "recursive": true,
                    "include_deleted": false,
                    "limit": 2000,
                }))
                .map_err(|e| format!("serialize Dropbox list_folder request: {e}"))?;
                let resp = send_authed(&self.tokens, |bearer| {
                    let auth = format!("Bearer {bearer}");
                    self.http.send(
                        "POST",
                        &first_url,
                        &[
                            ("Authorization", auth.as_str()),
                            ("Content-Type", "application/json"),
                        ],
                        Some(&first_body),
                    )
                })?;
                if resp.status == 409 && is_path_not_found(&resp.body) {
                    return Ok(DeltaListing::Unsupported);
                }
                if resp.status != 200 {
                    return Err(dropbox_error("Dropbox list_folder failed", resp.status, &resp.body));
                }
                serde_json::from_slice(&resp.body)
                    .map_err(|e| format!("parse Dropbox list_folder response: {e}"))?
            }
            Some(tok) => {
                let cont_url = format!("{}/2/files/list_folder/continue", self.api_base);
                let cont_body = serde_json::to_vec(&serde_json::json!({ "cursor": tok }))
                    .map_err(|e| format!("serialize Dropbox list_folder/continue request: {e}"))?;
                let resp = send_authed(&self.tokens, |bearer| {
                    let auth = format!("Bearer {bearer}");
                    self.http.send(
                        "POST",
                        &cont_url,
                        &[
                            ("Authorization", auth.as_str()),
                            ("Content-Type", "application/json"),
                        ],
                        Some(&cont_body),
                    )
                })?;
                if resp.status == 409 && is_cursor_reset(&resp.body) {
                    return Ok(DeltaListing::Reset);
                }
                if resp.status != 200 {
                    return Err(dropbox_error("Dropbox list_folder/continue failed", resp.status, &resp.body));
                }
                serde_json::from_slice(&resp.body)
                    .map_err(|e| format!("parse Dropbox list_folder/continue response: {e}"))?
            }
        };

        let mut objects_map: BTreeMap<String, RemoteObject> = BTreeMap::new();
        let mut changes: Vec<DeltaChange> = Vec::new();
        let mut seen_cursors: HashSet<String> = HashSet::new();
        let mut final_cursor = page.cursor.clone();

        loop {
            for entry in page.entries {
                let raw_path = if !entry.path_display.is_empty() {
                    entry.path_display.as_str()
                } else {
                    entry.path_lower.as_str()
                };
                if entry.tag == "deleted" && cursor.is_some() && self.is_root_or_ancestor_path(raw_path) {
                    return Ok(DeltaListing::Reset);
                }
                let Some(rel) = self.strip_root_path(raw_path) else {
                    continue;
                };
                if rel.is_empty() {
                    continue;
                }
                if cursor.is_none() {
                    if entry.tag == "file" {
                        let size = entry.size.unwrap_or(0);
                        let etag = dropbox_etag(&entry, size);
                        let mtime_ms = entry_mtime_ms(&entry);
                        let lower = rel.to_lowercase();
                        objects_map.retain(|k, _| k.to_lowercase() != lower);
                        objects_map.insert(rel.clone(), RemoteObject { key: rel, etag, size, mtime_ms });
                    } else if entry.tag == "deleted" {
                        let lower = rel.to_lowercase();
                        let pref_lower = format!("{lower}/");
                        objects_map.retain(|k, _| {
                            let kl = k.to_lowercase();
                            kl != lower && !kl.starts_with(&pref_lower)
                        });
                    }
                } else if entry.tag == "file" {
                    let size = entry.size.unwrap_or(0);
                    let etag = dropbox_etag(&entry, size);
                    let mtime_ms = entry_mtime_ms(&entry);
                    changes.push(DeltaChange::Upsert(RemoteObject { key: rel, etag, size, mtime_ms }));
                } else if entry.tag == "deleted" {
                    changes.push(DeltaChange::Delete(rel.clone()));
                    changes.push(DeltaChange::DeletePrefix(format!("{rel}/")));
                }
            }
            if !page.has_more || page.cursor.is_empty() || !seen_cursors.insert(page.cursor.clone()) {
                break;
            }
            let cont_url = format!("{}/2/files/list_folder/continue", self.api_base);
            let cont_body = serde_json::to_vec(&serde_json::json!({ "cursor": page.cursor }))
                .map_err(|e| format!("serialize Dropbox list_folder/continue request: {e}"))?;
            let next_resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "POST",
                    &cont_url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Content-Type", "application/json"),
                    ],
                    Some(&cont_body),
                )
            })?;
            if next_resp.status == 409 && is_cursor_reset(&next_resp.body) {
                return Ok(DeltaListing::Reset);
            }
            if next_resp.status != 200 {
                return Err(dropbox_error("Dropbox list_folder/continue failed", next_resp.status, &next_resp.body));
            }
            page = serde_json::from_slice(&next_resp.body)
                .map_err(|e| format!("parse Dropbox list_folder/continue response: {e}"))?;
            if !page.cursor.is_empty() {
                final_cursor = page.cursor.clone();
            }
        }

        if final_cursor.is_empty() {
            return Ok(if cursor.is_some() { DeltaListing::Reset } else { DeltaListing::Unsupported });
        }
        if cursor.is_none() {
            let objects: Vec<RemoteObject> = objects_map.into_values().collect();
            Ok(DeltaListing::Full { objects, cursor: final_cursor })
        } else {
            Ok(DeltaListing::Changes { changes, cursor: final_cursor })
        }
    }

    pub fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        self.delete_object_if_match(rel_path, None)
    }

    pub fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        let full = self.dropbox_path(rel_path)?;
        let parent_rev = if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            match self.verify_remote_rev(rel_path, exp)? {
                None => return Ok(()),
                Some(rev) => rev,
            }
        } else {
            None
        };
        let url = format!("{}/2/files/delete_v2", self.api_base);
        let mut payload = serde_json::Map::new();
        payload.insert("path".to_string(), serde_json::Value::String(full));
        if let Some(ref rev) = parent_rev {
            payload.insert("parent_rev".to_string(), serde_json::Value::String(rev.clone()));
        }
        let body = serde_json::to_vec(&serde_json::Value::Object(payload))
            .map_err(|e| format!("serialize Dropbox delete_v2 request: {e}"))?;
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
        if (200..300).contains(&resp.status) || (resp.status == 409 && is_path_not_found(&resp.body)) {
            Ok(())
        } else if resp.status == 409 && parent_rev.is_some() && is_conflict_error(&resp.body) {
            Err(format!("{PRECONDITION_FAILED_MARKER} Dropbox '{rel_path}' modified concurrently (HTTP 409)"))
        } else {
            Err(dropbox_error(&format!("Dropbox delete '{rel_path}' failed"), resp.status, &resp.body))
        }
    }
}

impl RemoteBackend for DropboxClient {
    fn test_connection(&self) -> Result<(), String> { DropboxClient::test_connection(self) }
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { DropboxClient::list_objects(self) }
    fn supports_delta_sync(&self) -> bool { true }
    fn case_insensitive_paths(&self) -> bool { true }
    fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        DropboxClient::list_changes(self, cursor)
    }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { DropboxClient::get_object(self, rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        DropboxClient::get_object_to_file(self, rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { DropboxClient::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { DropboxClient::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn put_object_with_mtime_if_match(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        DropboxClient::put_object_with_mtime_if_match(self, rel_path, bytes, mtime_ms, expected_etag)
    }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        DropboxClient::put_object_from_file(self, rel_path, src_path, mtime_ms)
    }
    fn put_object_from_file_if_match(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        DropboxClient::put_object_from_file_if_match(self, rel_path, src_path, mtime_ms, expected_etag)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { DropboxClient::delete_object(self, rel_path) }
    fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        DropboxClient::delete_object_if_match(self, rel_path, expected_etag)
    }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { DropboxClient::head_mtime(self, rel_path) }
    fn remote_content_matches(&self, obj: &RemoteObject, local_bytes: &[u8], _local_sha256: &str) -> Option<bool> {
        if obj.size != local_bytes.len() as u64 {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 64) {
            return Some(etag.eq_ignore_ascii_case(&dropbox_content_hash(local_bytes)));
        }
        None
    }
    fn remote_content_matches_file(&self, obj: &RemoteObject, local_path: &Path, local_size: u64, _local_sha256: &str) -> Option<bool> {
        if obj.size != local_size {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 64)
            && let Ok((local_ch, sz)) = dropbox_content_hash_file(local_path)
            && sz == local_size
        {
            return Some(etag.eq_ignore_ascii_case(&local_ch));
        }
        None
    }
}

fn verify_dropbox_entry_file(rel_path: &str, meta: &FileEntry, src_path: &Path, total: u64) -> Result<(), String> {
    if let Some(sz) = meta.size && sz != total {
        return Err(format!(
            "Dropbox upload '{rel_path}' integrity check failed: remote size {sz} != expected {total}"
        ));
    }
    if let Some(ref ch) = meta.content_hash {
        let norm = normalize_etag(ch);
        if is_hex_len(&norm, 64) {
            let (expected, _) = dropbox_content_hash_file(src_path)
                .map_err(|e| format!("hash upload file {}: {e}", src_path.display()))?;
            if !norm.eq_ignore_ascii_case(&expected) {
                return Err(format!(
                    "Dropbox upload '{rel_path}' integrity check failed: remote content_hash {norm} != expected {expected}"
                ));
            }
        }
    }
    Ok(())
}

fn verify_dropbox_entry(rel_path: &str, meta: &FileEntry, bytes: &[u8]) -> Result<(), String> {
    if let Some(sz) = meta.size && sz != bytes.len() as u64 {
        return Err(format!(
            "Dropbox upload '{rel_path}' integrity check failed: remote size {sz} != expected {}",
            bytes.len()
        ));
    }
    if let Some(ref ch) = meta.content_hash {
        let norm = normalize_etag(ch);
        if is_hex_len(&norm, 64) {
            let expected = dropbox_content_hash(bytes);
            if !norm.eq_ignore_ascii_case(&expected) {
                return Err(format!(
                    "Dropbox upload '{rel_path}' integrity check failed: remote content_hash {norm} != expected {expected}"
                ));
            }
        }
    }
    Ok(())
}

fn encode_dropbox_arg(val: &serde_json::Value) -> Result<String, String> {
    let raw = serde_json::to_string(val).map_err(|e| format!("serialize Dropbox-API-Arg: {e}"))?;
    Ok(json_escape_ascii(&raw))
}

fn build_commit_info(full_path: &str, mtime_ms: Option<u64>, update_rev: Option<&str>) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    map.insert("path".to_string(), serde_json::Value::String(full_path.to_string()));
    let mode = match update_rev.filter(|r| !r.is_empty()) {
        Some(rev) => serde_json::json!({ ".tag": "update", "update": rev }),
        None => serde_json::Value::String("overwrite".to_string()),
    };
    map.insert("mode".to_string(), mode);
    map.insert("autorename".to_string(), serde_json::Value::Bool(false));
    map.insert("mute".to_string(), serde_json::Value::Bool(true));
    if let Some(ms) = mtime_ms {
        map.insert("client_modified".to_string(), serde_json::Value::String(format_rfc3339_secs(ms / 1000)));
    }
    serde_json::Value::Object(map)
}

fn entry_mtime_ms(entry: &FileEntry) -> Option<u64> {
    entry
        .client_modified
        .as_deref()
        .and_then(parse_rfc3339_ms)
        .or_else(|| entry.server_modified.as_deref().and_then(parse_rfc3339_ms))
}

fn dropbox_etag_opt(entry: &FileEntry) -> Option<String> {
    entry
        .content_hash
        .as_deref()
        .map(normalize_etag)
        .filter(|s| !s.is_empty())
        .or_else(|| entry.rev.as_deref().map(normalize_etag).filter(|s| !s.is_empty()))
}

fn dropbox_etag(entry: &FileEntry, size: u64) -> String {
    dropbox_etag_opt(entry).unwrap_or_else(|| format!("sz:{size}"))
}

fn is_path_not_found(body: &[u8]) -> bool {
    if let Ok(err) = serde_json::from_slice::<DropboxErrResp>(body) {
        if let Some(summary) = err.error_summary.as_deref()
            && (summary.contains("path/not_found") || summary.contains("path_lookup/not_found"))
        {
            return true;
        }
        if let Some(val) = err.error {
            let tag = val
                .get("path")
                .or_else(|| val.get("path_lookup"))
                .and_then(|p| p.get(".tag"))
                .and_then(|t| t.as_str());
            if tag == Some("not_found") {
                return true;
            }
        }
    }
    false
}

fn is_conflict_error(body: &[u8]) -> bool {
    if let Ok(err) = serde_json::from_slice::<DropboxErrResp>(body) {
        if let Some(summary) = err.error_summary.as_deref() {
            let low = summary.to_ascii_lowercase();
            if low.contains("conflict") || low.contains("parent_rev") {
                return true;
            }
        }
        if let Some(val) = err.error {
            if val.get("reason").and_then(|r| r.get(".tag")).and_then(|t| t.as_str()) == Some("conflict") {
                return true;
            }
            if val.get("path").and_then(|p| p.get(".tag")).and_then(|t| t.as_str()) == Some("conflict") {
                return true;
            }
        }
    }
    false
}

fn is_cursor_reset(body: &[u8]) -> bool {
    if let Ok(err) = serde_json::from_slice::<DropboxErrResp>(body) {
        if err.error_summary.as_deref().is_some_and(|s| s.contains("reset")) {
            return true;
        }
        if let Some(val) = err.error
            && val.get(".tag").and_then(|t| t.as_str()) == Some("reset")
        {
            return true;
        }
    }
    false
}

#[derive(Deserialize)]
struct AccountResp {
    email: Option<String>,
}

#[derive(Deserialize)]
struct ListFolderResp {
    #[serde(default)]
    entries: Vec<FileEntry>,
    #[serde(default)]
    cursor: String,
    #[serde(default)]
    has_more: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FileEntry {
    #[serde(rename = ".tag")]
    tag: String,
    path_display: String,
    path_lower: String,
    size: Option<u64>,
    rev: Option<String>,
    content_hash: Option<String>,
    client_modified: Option<String>,
    server_modified: Option<String>,
}

#[derive(Deserialize)]
struct UploadSessionStartResp {
    #[serde(default)]
    session_id: String,
}

#[derive(Deserialize)]
struct DropboxErrResp {
    error_summary: Option<String>,
    error: Option<serde_json::Value>,
}

fn dropbox_error(action: &str, status: u16, body: &[u8]) -> String {
    let summary = serde_json::from_slice::<DropboxErrResp>(body)
        .ok()
        .and_then(|e| e.error_summary)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match (status, summary) {
        (401, Some(s)) => format!("{action} (HTTP 401): {s}"),
        (401, None) => format!("{action} (HTTP 401): authentication failed; reconnect Dropbox"),
        (_, Some(s)) => format!("{action} (HTTP {status}): {s}"),
        (_, None) => {
            let text = String::from_utf8_lossy(body);
            let trimmed = text.trim();
            if trimmed.is_empty() {
                format!("{action} (HTTP {status})")
            } else {
                format!("{action} (HTTP {status}): {trimmed}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::oauth::mock_http::{MockResp, MockServer};
    use super::super::storage_sync::OAuthTokenSet;
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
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
                    scope: String::new(),
                },
            )
            .unwrap();
        secrets
    }

    #[test]
    fn dropbox_cjk_paths_use_pure_ascii_api_arg_and_full_crud_with_401_retry() {
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let refreshes = Arc::new(AtomicUsize::new(0));
        let rate_limits = Arc::new(AtomicUsize::new(0));
        let store_bg = store.clone();
        let refreshes_bg = refreshes.clone();
        let rate_bg = rate_limits.clone();

        let server = MockServer::start(move |req| {
            if req.method == "POST" && req.path() == "/oauth2/token" {
                refreshes_bg.fetch_add(1, Ordering::SeqCst);
                return MockResp::json(
                    200,
                    r#"{"access_token":"dbx-fresh","expires_in":14400,"token_type":"bearer"}"#,
                );
            }
            if req.header("authorization") != Some("Bearer dbx-fresh") {
                return MockResp::json(401, r#"{"error_summary":"expired_access_token/."}"#);
            }
            if req.method == "POST" && req.path() == "/2/users/get_current_account" {
                assert!(req.body.is_empty());
                assert!(req.header("content-type").is_none());
                return MockResp::json(200, r#"{"email":"user@dropbox.test"}"#);
            }
            if req.method == "POST" && req.path() == "/2/files/upload" {
                if rate_bg.fetch_add(1, Ordering::SeqCst) == 0 {
                    return MockResp::json(429, r#"{"error_summary":"too_many_write_operations/."}"#);
                }
                let raw_arg = req.header("dropbox-api-arg").unwrap();
                assert!(raw_arg.is_ascii(), "Dropbox-API-Arg must be pure ASCII: {raw_arg}");
                assert!(raw_arg.contains("\\u7b14\\u8bb0"), "CJK must be \\uXXXX escaped: {raw_arg}");
                let arg: serde_json::Value = serde_json::from_str(raw_arg).unwrap();
                assert_eq!(arg["path"].as_str(), Some("/OhMyNotes/笔记/会议 纪要.md"));
                assert_eq!(arg["mode"].as_str(), Some("overwrite"));
                assert_eq!(arg["mute"].as_bool(), Some(true));
                assert_eq!(arg["client_modified"].as_str(), Some("2026-12-16T12:34:56Z"));
                store_bg.lock().unwrap().insert(arg["path"].as_str().unwrap().to_string(), req.body);
                return MockResp::json(
                    200,
                    r#"{".tag":"file","path_display":"/OhMyNotes/笔记/会议 纪要.md","size":15,"content_hash":"ch-cjk","rev":"rev-1"}"#,
                );
            }
            if req.method == "POST" && req.path() == "/2/files/download" {
                let raw_arg = req.header("dropbox-api-arg").unwrap();
                assert!(raw_arg.is_ascii(), "Dropbox-API-Arg must be pure ASCII: {raw_arg}");
                let arg: serde_json::Value = serde_json::from_str(raw_arg).unwrap();
                let p = arg["path"].as_str().unwrap();
                if let Some(bytes) = store_bg.lock().unwrap().get(p).cloned() {
                    return MockResp::bytes(200, bytes);
                }
                return MockResp::json(409, r#"{"error_summary":"path/not_found/."}"#);
            }
            if req.method == "POST" && req.path() == "/2/files/get_metadata" {
                return MockResp::json(
                    200,
                    r#"{".tag":"file","path_display":"/OhMyNotes/笔记/会议 纪要.md","client_modified":"2026-12-16T12:34:56Z"}"#,
                );
            }
            if req.method == "POST" && req.path() == "/2/files/delete_v2" {
                let arg: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                let p = arg["path"].as_str().unwrap();
                if store_bg.lock().unwrap().remove(p).is_some() {
                    return MockResp::json(200, r#"{"metadata":{".tag":"file"}}"#);
                }
                return MockResp::json(409, r#"{"error_summary":"path_lookup/not_found/."}"#);
            }
            MockResp::json(404, r#"{"error_summary":"unknown"}"#)
        });

        let secrets = seeded_secrets("dbx-1", "dbx-stale", "dbx-rt");
        let cfg = DropboxConfig {
            client_id: "dbx-cid".into(),
            remote_path: "OhMyNotes".into(),
            ..Default::default()
        };
        let client = DropboxClient::new("dbx-1", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/oauth2/token", server.base_url()));

        client.test_connection().unwrap();
        assert_eq!(refreshes.load(Ordering::SeqCst), 1);

        let ts = parse_rfc3339_ms("2026-12-16T12:34:56.789Z").unwrap();
        let etag = client.put_object_with_mtime("笔记/会议 纪要.md", b"hello dropbox!!", Some(ts)).unwrap();
        assert_eq!(etag.as_deref(), Some("ch-cjk"));
        assert_eq!(rate_limits.load(Ordering::SeqCst), 2);
        assert_eq!(client.get_object("笔记/会议 纪要.md").unwrap(), b"hello dropbox!!");
        assert_eq!(client.head_mtime("笔记/会议 纪要.md").unwrap(), parse_rfc3339_ms("2026-12-16T12:34:56Z"));

        client.delete_object("笔记/会议 纪要.md").unwrap();
        client.delete_object("笔记/会议 纪要.md").unwrap();
    }

    #[test]
    fn dropbox_list_folder_handles_not_found_and_pagination() {
        let mode = Arc::new(AtomicUsize::new(0));
        let mode_bg = mode.clone();
        let server = MockServer::start(move |req| {
            assert_eq!(req.header("authorization"), Some("Bearer dbx-ok"));
            if req.method == "POST" && req.path() == "/2/files/list_folder" {
                if mode_bg.load(Ordering::SeqCst) == 0 {
                    return MockResp::json(
                        409,
                        r#"{"error_summary":"path/not_found/..","error":{".tag":"path","path":{".tag":"not_found"}}}"#,
                    );
                }
                return MockResp::json(
                    200,
                    r#"{"has_more":true,"cursor":"cur-1","entries":[
                        {".tag":"folder","path_display":"/OhMyNotes/sub","path_lower":"/ohmynotes/sub"},
                        {".tag":"file","path_display":"/OhMyNotes/a.md","path_lower":"/ohmynotes/a.md","size":11,"content_hash":"h1","client_modified":"2026-12-16T01:02:03Z"}
                    ]}"#,
                );
            }
            if req.method == "POST" && req.path() == "/2/files/list_folder/continue" {
                let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                assert_eq!(v["cursor"].as_str(), Some("cur-1"));
                return MockResp::json(
                    200,
                    r#"{"has_more":false,"cursor":"cur-2","entries":[
                        {".tag":"file","path_display":"/ohmynotes/sub/中文.md","path_lower":"/ohmynotes/sub/中文.md","size":22,"rev":"rev-2","server_modified":"2026-12-16T04:05:06Z"}
                    ]}"#,
                );
            }
            MockResp::json(404, r#"{"error_summary":"unexpected"}"#)
        });

        let secrets = seeded_secrets("dbx-2", "dbx-ok", "dbx-rt");
        let cfg = DropboxConfig {
            client_id: "dbx-cid".into(),
            remote_path: "/OhMyNotes/".into(),
            ..Default::default()
        };
        let client = DropboxClient::new("dbx-2", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/oauth2/token", server.base_url()));

        assert!(client.list_objects().unwrap().is_empty());

        mode.store(1, Ordering::SeqCst);
        let list = client.list_objects().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].key, "a.md");
        assert_eq!(list[0].etag, "h1");
        assert_eq!(list[0].size, 11);
        assert_eq!(list[0].mtime_ms, parse_rfc3339_ms("2026-12-16T01:02:03Z"));
        assert_eq!(list[1].key, "sub/中文.md");
        assert_eq!(list[1].etag, "rev-2");
        assert_eq!(list[1].size, 22);
        assert_eq!(list[1].mtime_ms, parse_rfc3339_ms("2026-12-16T04:05:06Z"));
    }

    #[test]
    fn dropbox_list_changes_incremental_upsert_delete_and_reset() {
        let server = MockServer::start(move |req| {
            if req.method == "POST" && req.path() == "/2/files/list_folder" {
                return MockResp::json(
                    200,
                    r#"{"has_more":false,"cursor":"cur-init","entries":[
                        {".tag":"file","path_display":"/OhMyNotes/a.md","path_lower":"/ohmynotes/a.md","size":5,"content_hash":"h1"}
                    ]}"#,
                );
            }
            if req.method == "POST" && req.path() == "/2/files/list_folder/continue" {
                let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                match v["cursor"].as_str() {
                    Some("cur-init") => return MockResp::json(
                        200,
                        r#"{"has_more":false,"cursor":"cur-2","entries":[
                            {".tag":"file","path_display":"/OhMyNotes/b.md","path_lower":"/ohmynotes/b.md","size":9,"content_hash":"h2"},
                            {".tag":"deleted","path_display":"/OhMyNotes/a.md","path_lower":"/ohmynotes/a.md"}
                        ]}"#,
                    ),
                    Some("cur-expired") => return MockResp::json(
                        409,
                        r#"{"error_summary":"reset/..","error":{".tag":"reset"}}"#,
                    ),
                    _ => {}
                }
            }
            MockResp::json(404, r#"{"error_summary":"unexpected"}"#)
        });

        let secrets = seeded_secrets("dbx-delta", "dbx-ok", "dbx-rt");
        let cfg = DropboxConfig { client_id: "dbx-cid".into(), remote_path: "/OhMyNotes".into(), ..Default::default() };
        let client = DropboxClient::new("dbx-delta", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/oauth2/token", server.base_url()));

        let DeltaListing::Full { objects, cursor } = client.list_changes(None).unwrap() else {
            panic!("expected Full");
        };
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].key, "a.md");
        assert_eq!(cursor, "cur-init");

        let DeltaListing::Changes { changes, cursor: c2 } = client.list_changes(Some(&cursor)).unwrap() else {
            panic!("expected Changes");
        };
        assert_eq!(c2, "cur-2");
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "b.md" && o.etag == "h2")));
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Delete(k) if k == "a.md")));

        assert!(matches!(client.list_changes(Some("cur-expired")).unwrap(), DeltaListing::Reset));
    }

    #[test]
    fn dropbox_delta_multipage_overwrite_root_delete_and_if_match_rev() {
        let saw_update_rev = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let saw_parent_rev = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sur = saw_update_rev.clone();
        let spr = saw_parent_rev.clone();
        let server = MockServer::start(move |req| {
            if req.method == "POST" && req.path() == "/2/files/list_folder" {
                return MockResp::json(
                    200,
                    r#"{"has_more":true,"cursor":"p1","entries":[
                        {".tag":"file","path_display":"/OhMyNotes/a.md","path_lower":"/ohmynotes/a.md","size":1,"content_hash":"h-old"},
                        {".tag":"file","path_display":"/OhMyNotes/drop.md","path_lower":"/ohmynotes/drop.md","size":1,"content_hash":"hd"}
                    ]}"#,
                );
            }
            if req.method == "POST" && req.path() == "/2/files/list_folder/continue" {
                let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                match v["cursor"].as_str() {
                    Some("p1") => return MockResp::json(
                        200,
                        r#"{"has_more":false,"cursor":"cur-final","entries":[
                            {".tag":"file","path_display":"/OhMyNotes/a.md","path_lower":"/ohmynotes/a.md","size":2,"content_hash":"h-new"},
                            {".tag":"deleted","path_display":"/OhMyNotes/drop.md","path_lower":"/ohmynotes/drop.md"}
                        ]}"#,
                    ),
                    Some("cur-final") => return MockResp::json(
                        200,
                        r#"{"has_more":false,"cursor":"cur-gone","entries":[
                            {".tag":"deleted","path_display":"/OhMyNotes","path_lower":"/ohmynotes"}
                        ]}"#,
                    ),
                    _ => {}
                }
            }
            if req.method == "POST" && req.path() == "/2/files/get_metadata" {
                return MockResp::json(
                    200,
                    r#"{".tag":"file","path_display":"/OhMyNotes/a.md","path_lower":"/ohmynotes/a.md","size":2,"rev":"rev-9","content_hash":"h-new"}"#,
                );
            }
            if req.method == "POST" && req.path() == "/2/files/upload" {
                if let Some(arg) = req.header("dropbox-api-arg")
                    && arg.contains("\"update\":\"rev-9\"")
                {
                    sur.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                return MockResp::json(409, r#"{"error_summary":"path/conflict/file/..","error":{"reason":{".tag":"conflict"}}}"#);
            }
            if req.method == "POST" && req.path() == "/2/files/delete_v2" {
                let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                if v.get("parent_rev").and_then(|x| x.as_str()) == Some("rev-9") {
                    spr.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                return MockResp::json(409, r#"{"error_summary":"path_lookup/conflict/..","error":{"path":{".tag":"conflict"}}}"#);
            }
            MockResp::json(404, "{}")
        });

        let secrets = seeded_secrets("dbx-fix", "dbx-ok", "dbx-rt");
        let cfg = DropboxConfig { client_id: "dbx-cid".into(), remote_path: "/OhMyNotes".into(), ..Default::default() };
        let client = DropboxClient::new("dbx-fix", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/oauth2/token", server.base_url()));

        let DeltaListing::Full { objects, cursor } = client.list_changes(None).unwrap() else {
            panic!("expected Full");
        };
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].key, "a.md");
        assert_eq!(objects[0].etag, "h-new");
        assert!(matches!(client.list_changes(Some(&cursor)).unwrap(), DeltaListing::Reset));

        let err_put = client.put_object_with_mtime_if_match("a.md", b"mine", None, Some("h-new")).unwrap_err();
        assert!(err_put.contains(PRECONDITION_FAILED_MARKER));
        assert!(saw_update_rev.load(std::sync::atomic::Ordering::SeqCst));

        let err_del = client.delete_object_if_match("a.md", Some("h-new")).unwrap_err();
        assert!(err_del.contains(PRECONDITION_FAILED_MARKER));
        assert!(saw_parent_rev.load(std::sync::atomic::Ordering::SeqCst));
    }
}
