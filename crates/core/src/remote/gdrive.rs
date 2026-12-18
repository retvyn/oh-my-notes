use super::oauth::{OAuthAppConfig, OAuthProvider, TokenManager, send_authed};
use super::storage_sync::{
    GoogleDriveConfig, HttpPool, RemoteBackend, RemoteObject, SECRET_OAUTH_CLIENT_SECRET, SecretStore, encode_uri_segment, form_encode, format_rfc3339_ms, hex_lower, normalize_etag, parse_rfc3339_ms,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

const DEFAULT_API_BASE: &str = "https://www.googleapis.com";
const DEFAULT_UPLOAD_BASE: &str = "https://www.googleapis.com";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const GOOGLE_APPS_MIME_PREFIX: &str = "application/vnd.google-apps.";
const SIMPLE_UPLOAD_LIMIT: usize = 5 * 1024 * 1024;
const RESUMABLE_CHUNK_SIZE: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct DriveCache {
    root_id: Option<String>,
    folder_ids: HashMap<String, String>,
    file_ids: HashMap<String, String>,
}

#[derive(Clone)]
pub struct GoogleDriveClient {
    config: GoogleDriveConfig,
    tokens: TokenManager,
    http: HttpPool,
    api_base: String,
    upload_base: String,
    cache: Arc<Mutex<DriveCache>>,
}

impl GoogleDriveClient {
    pub fn new(backend_id: impl Into<String>, config: GoogleDriveConfig, secrets: SecretStore) -> Result<Self, String> {
        config.validate()?;
        let id = backend_id.into();
        let client_secret = secrets.get(&id, SECRET_OAUTH_CLIENT_SECRET)?;
        let app = OAuthAppConfig::for_google_drive(&config, client_secret);
        let tokens = TokenManager::new(id, OAuthProvider::GoogleDrive, app, secrets);
        let initial_root = if config.use_app_data {
            Some("appDataFolder".to_string())
        } else {
            let rid = config.root_folder_id.trim();
            (!rid.is_empty()).then(|| rid.to_string())
        };
        Ok(Self {
            config,
            tokens,
            http: HttpPool::new(),
            api_base: DEFAULT_API_BASE.to_string(),
            upload_base: DEFAULT_UPLOAD_BASE.to_string(),
            cache: Arc::new(Mutex::new(DriveCache {
                root_id: initial_root,
                folder_ids: HashMap::new(),
                file_ids: HashMap::new(),
            })),
        })
    }

    pub fn with_base_urls(
        mut self,
        api_base: impl Into<String>,
        upload_base: impl Into<String>,
        token_endpoint: impl Into<String>,
    ) -> Self {
        self.api_base = api_base.into().trim_end_matches('/').to_string();
        self.upload_base = upload_base.into().trim_end_matches('/').to_string();
        self.tokens = self.tokens.with_token_endpoint(token_endpoint);
        self
    }

    pub fn config(&self) -> &GoogleDriveConfig {
        &self.config
    }

    pub fn token_manager(&self) -> &TokenManager {
        &self.tokens
    }

    pub fn resolved_root_folder_id(&self) -> Option<String> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).root_id.clone()
    }

    fn space(&self) -> &'static str {
        if self.config.use_app_data { "appDataFolder" } else { "drive" }
    }

    pub fn fetch_account_email(&self) -> Result<Option<String>, String> {
        let url = format!(
            "{}/drive/v3/about?{}",
            self.api_base,
            form_encode(&[("fields", "user(emailAddress,displayName)")])
        );
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status != 200 {
            return Err(drive_error("Google Drive account check failed", resp.status, &resp.body));
        }
        let parsed: AboutResp = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive about response: {e}"))?;
        Ok(parsed
            .user
            .and_then(|u| u.email_address)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()))
    }

    pub fn test_connection(&self) -> Result<(), String> {
        let _ = self.fetch_account_email()?;
        if self.config.use_app_data {
            let url = format!(
                "{}/drive/v3/files?{}",
                self.api_base,
                form_encode(&[
                    ("spaces", "appDataFolder"),
                    ("pageSize", "1"),
                    ("fields", "files(id)"),
                ])
            );
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
            })?;
            if resp.status != 200 {
                return Err(drive_error("Google Drive appDataFolder check failed", resp.status, &resp.body));
            }
            return Ok(());
        }
        let _ = self.resolve_root_id(true)?;
        Ok(())
    }

    fn resolve_root_id(&self, create: bool) -> Result<Option<String>, String> {
        if self.config.use_app_data {
            return Ok(Some("appDataFolder".to_string()));
        }
        if let Some(id) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).root_id.clone() {
            return Ok(Some(id));
        }
        let path = self.config.normalized_remote_path();
        let mut cur = "root".to_string();
        for seg in path.split('/').filter(|s| !s.is_empty()) {
            match self.find_folder_in(&cur, seg)? {
                Some(found) => cur = found,
                None if create => cur = self.create_folder_in(&cur, seg)?,
                None => return Ok(None),
            }
        }
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).root_id = Some(cur.clone());
        Ok(Some(cur))
    }

    fn find_folder_in(&self, parent_id: &str, name: &str) -> Result<Option<String>, String> {
        let q = format!(
            "name = '{}' and '{}' in parents and mimeType = '{}' and trashed = false",
            escape_drive_query(name),
            escape_drive_query(parent_id),
            FOLDER_MIME
        );
        let url = format!(
            "{}/drive/v3/files?{}",
            self.api_base,
            form_encode(&[
                ("q", q.as_str()),
                ("spaces", self.space()),
                ("pageSize", "10"),
                ("fields", "files(id,name)"),
            ])
        );
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status != 200 {
            return Err(drive_error(&format!("Google Drive find folder '{name}' failed"), resp.status, &resp.body));
        }
        let list: FileListResp = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive folder search response: {e}"))?;
        Ok(list.files.into_iter().find(|f| f.name == name && !f.id.is_empty()).map(|f| f.id))
    }

    fn create_folder_in(&self, parent_id: &str, name: &str) -> Result<String, String> {
        let url = format!("{}/drive/v3/files?fields=id", self.api_base);
        let payload = serde_json::json!({
            "name": name,
            "mimeType": FOLDER_MIME,
            "parents": [parent_id],
        });
        let body = serde_json::to_vec(&payload).map_err(|e| format!("serialize Drive folder payload: {e}"))?;
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                "POST",
                &url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/json; charset=UTF-8"),
                ],
                Some(&body),
            )
        })?;
        if !(200..300).contains(&resp.status) {
            return Err(drive_error(&format!("Google Drive create folder '{name}' failed"), resp.status, &resp.body));
        }
        let created: DriveFile = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive create folder response: {e}"))?;
        if created.id.is_empty() {
            return Err(format!("Google Drive create folder '{name}' returned empty id"));
        }
        Ok(created.id)
    }

    fn ensure_folder_path(&self, rel_dir: &str) -> Result<String, String> {
        let root_id = self
            .resolve_root_id(true)?
            .ok_or_else(|| "Google Drive root folder could not be resolved".to_string())?;
        let clean = rel_dir.trim_matches('/');
        if clean.is_empty() {
            return Ok(root_id);
        }
        if let Some(id) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).folder_ids.get(clean).cloned() {
            return Ok(id);
        }
        let mut cur_id = root_id;
        let mut acc = String::new();
        for seg in clean.split('/').filter(|s| !s.is_empty()) {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            if let Some(cached) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).folder_ids.get(&acc).cloned() {
                cur_id = cached;
                continue;
            }
            let next_id = match self.find_folder_in(&cur_id, seg)? {
                Some(id) => id,
                None => self.create_folder_in(&cur_id, seg)?,
            };
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).folder_ids.insert(acc.clone(), next_id.clone());
            cur_id = next_id;
        }
        Ok(cur_id)
    }

    fn resolve_folder_path_existing(&self, rel_dir: &str) -> Result<Option<String>, String> {
        let Some(root_id) = self.resolve_root_id(false)? else {
            return Ok(None);
        };
        let clean = rel_dir.trim_matches('/');
        if clean.is_empty() {
            return Ok(Some(root_id));
        }
        if let Some(id) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).folder_ids.get(clean).cloned() {
            return Ok(Some(id));
        }
        let mut cur_id = root_id;
        let mut acc = String::new();
        for seg in clean.split('/').filter(|s| !s.is_empty()) {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            if let Some(cached) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).folder_ids.get(&acc).cloned() {
                cur_id = cached;
                continue;
            }
            let Some(next_id) = self.find_folder_in(&cur_id, seg)? else {
                return Ok(None);
            };
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).folder_ids.insert(acc.clone(), next_id.clone());
            cur_id = next_id;
        }
        Ok(Some(cur_id))
    }

    fn find_file_in(&self, parent_id: &str, name: &str) -> Result<Option<String>, String> {
        let q = format!(
            "name = '{}' and '{}' in parents and mimeType != '{}' and trashed = false",
            escape_drive_query(name),
            escape_drive_query(parent_id),
            FOLDER_MIME
        );
        let url = format!(
            "{}/drive/v3/files?{}",
            self.api_base,
            form_encode(&[
                ("q", q.as_str()),
                ("spaces", self.space()),
                ("pageSize", "10"),
                ("fields", "files(id,name,mimeType)"),
            ])
        );
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status != 200 {
            return Err(drive_error(&format!("Google Drive find file '{name}' failed"), resp.status, &resp.body));
        }
        let list: FileListResp = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive file search response: {e}"))?;
        Ok(list
            .files
            .into_iter()
            .find(|f| f.name == name && !f.id.is_empty() && !f.mime_type.starts_with(GOOGLE_APPS_MIME_PREFIX))
            .map(|f| f.id))
    }

    fn resolve_file_id(&self, clean_rel: &str, use_cache: bool) -> Result<Option<String>, String> {
        if use_cache
            && let Some(id) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.get(clean_rel).cloned()
        {
            return Ok(Some(id));
        }
        let (parent_dir, name) = split_parent(clean_rel);
        let Some(parent_id) = self.resolve_folder_path_existing(parent_dir)? else {
            return Ok(None);
        };
        let found = self.find_file_in(&parent_id, name)?;
        if let Some(ref id) = found {
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.insert(clean_rel.to_string(), id.clone());
        }
        Ok(found)
    }

    pub fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        let Some(root_id) = self.resolve_root_id(false)? else {
            return Ok(Vec::new());
        };
        let mut all_files: Vec<DriveFile> = Vec::new();
        let mut page_token: Option<String> = None;
        let mut seen_tokens: HashSet<String> = HashSet::new();
        loop {
            let mut params: Vec<(&str, &str)> = vec![
                ("q", "trashed = false"),
                ("spaces", self.space()),
                ("pageSize", "1000"),
                ("fields", "nextPageToken,files(id,name,mimeType,size,modifiedTime,md5Checksum,headRevisionId,parents)"),
            ];
            if let Some(ref tok) = page_token {
                params.push(("pageToken", tok.as_str()));
            }
            let url = format!("{}/drive/v3/files?{}", self.api_base, form_encode(&params));
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
            })?;
            if resp.status != 200 {
                return Err(drive_error("Google Drive list files failed", resp.status, &resp.body));
            }
            let page: FileListResp = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse Google Drive list response: {e}"))?;
            all_files.extend(page.files);
            match page.next_page_token.filter(|t| !t.is_empty()) {
                Some(next) if seen_tokens.insert(next.clone()) => page_token = Some(next),
                _ => break,
            }
        }

        let mut folders_by_id: HashMap<String, (String, Vec<String>)> = HashMap::new();
        for f in &all_files {
            if f.mime_type == FOLDER_MIME && !f.id.is_empty() && !f.name.is_empty() {
                folders_by_id.insert(f.id.clone(), (f.name.clone(), f.parents.clone()));
            }
        }

        let mut memo: HashMap<String, Option<String>> = HashMap::new();
        memo.insert(root_id.clone(), Some(String::new()));
        let mut new_folder_ids: HashMap<String, String> = HashMap::new();
        for id in folders_by_id.keys() {
            let mut visiting = HashSet::new();
            if let Some(rel_dir) = resolve_dir_rel(id, &root_id, &folders_by_id, &mut memo, &mut visiting)
                && !rel_dir.is_empty()
            {
                new_folder_ids.insert(rel_dir, id.clone());
            }
        }

        let mut by_key: HashMap<String, (RemoteObject, String)> = HashMap::new();
        for f in all_files {
            if f.id.is_empty() || f.name.is_empty() || f.mime_type.starts_with(GOOGLE_APPS_MIME_PREFIX) {
                continue;
            }
            let mut parent_rel = None;
            for pid in &f.parents {
                let mut visiting = HashSet::new();
                if let Some(dir) = resolve_dir_rel(pid, &root_id, &folders_by_id, &mut memo, &mut visiting) {
                    parent_rel = Some(dir);
                    break;
                }
            }
            let Some(dir) = parent_rel else { continue };
            let rel = if dir.is_empty() { f.name.clone() } else { format!("{dir}/{}", f.name) };
            let size = f.size.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let mtime_ms = f.modified_time.as_deref().and_then(parse_rfc3339_ms);
            let etag = drive_etag(&f, size);
            let obj = RemoteObject {
                key: rel.clone(),
                etag,
                size,
                mtime_ms,
            };
            let replace = match by_key.get(&rel) {
                None => true,
                Some((existing, _)) => mtime_ms.unwrap_or(0) >= existing.mtime_ms.unwrap_or(0),
            };
            if replace {
                by_key.insert(rel, (obj, f.id));
            }
        }

        let mut new_file_ids: HashMap<String, String> = HashMap::with_capacity(by_key.len());
        let mut objects: Vec<RemoteObject> = Vec::with_capacity(by_key.len());
        for (rel, (obj, fid)) in by_key {
            new_file_ids.insert(rel, fid);
            objects.push(obj);
        }
        objects.sort_by(|a, b| a.key.cmp(&b.key));

        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.folder_ids = new_folder_ids;
        guard.file_ids = new_file_ids;
        Ok(objects)
    }

    pub fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("Google Drive path must not be empty".to_string());
        }
        let Some(file_id) = self.resolve_file_id(clean, true)? else {
            return Err(format!("Google Drive download '{clean}' failed (HTTP 404): file not found"));
        };
        let url = format!("{}/drive/v3/files/{}?alt=media", self.api_base, encode_uri_segment(&file_id));
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status == 200 {
            return Ok(resp.body);
        }
        if resp.status == 404 {
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.remove(clean);
            if let Some(fresh_id) = self.resolve_file_id(clean, false)?
                && fresh_id != file_id
            {
                let retry_url = format!("{}/drive/v3/files/{}?alt=media", self.api_base, encode_uri_segment(&fresh_id));
                let retry = send_authed(&self.tokens, |bearer| {
                    let auth = format!("Bearer {bearer}");
                    self.http.send("GET", &retry_url, &[("Authorization", auth.as_str())], None)
                })?;
                if retry.status == 200 {
                    return Ok(retry.body);
                }
                return Err(drive_error(&format!("Google Drive download '{clean}' failed"), retry.status, &retry.body));
            }
        }
        Err(drive_error(&format!("Google Drive download '{clean}' failed"), resp.status, &resp.body))
    }

    pub fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
    }

    pub fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("Google Drive path must not be empty".to_string());
        }
        let (parent_dir, name) = split_parent(clean);
        let parent_id = self.ensure_folder_path(parent_dir)?;
        let existing_id = match self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.get(clean).cloned() {
            Some(id) => Some(id),
            None => self.find_file_in(&parent_id, name)?,
        };

        let uploaded = match existing_id {
            Some(ref fid) => match self.upload_bytes(Some(fid), &parent_id, name, bytes, mtime_ms) {
                Ok(f) => f,
                Err(UploadErr::NotFound) => {
                    self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.remove(clean);
                    self.upload_bytes(None, &parent_id, name, bytes, mtime_ms)
                        .map_err(|e| e.into_string())?
                }
                Err(e) => return Err(e.into_string()),
            },
            None => self
                .upload_bytes(None, &parent_id, name, bytes, mtime_ms)
                .map_err(|e| e.into_string())?,
        };

        if !uploaded.id.is_empty() {
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.insert(clean.to_string(), uploaded.id.clone());
        }
        Ok(drive_etag_opt(&uploaded))
    }

    fn upload_bytes(
        &self,
        existing_id: Option<&str>,
        parent_id: &str,
        name: &str,
        bytes: &[u8],
        mtime_ms: Option<u64>,
    ) -> Result<DriveFile, UploadErr> {
        let mut meta = serde_json::Map::new();
        meta.insert("name".to_string(), serde_json::Value::String(name.to_string()));
        if existing_id.is_none() {
            meta.insert(
                "parents".to_string(),
                serde_json::Value::Array(vec![serde_json::Value::String(parent_id.to_string())]),
            );
        }
        if let Some(ms) = mtime_ms {
            meta.insert("modifiedTime".to_string(), serde_json::Value::String(format_rfc3339_ms(ms)));
        }
        let meta_json = serde_json::to_string(&serde_json::Value::Object(meta))
            .map_err(|e| UploadErr::Other(format!("serialize Google Drive metadata: {e}")))?;

        if bytes.len() <= SIMPLE_UPLOAD_LIMIT {
            self.upload_multipart(existing_id, name, &meta_json, bytes)
        } else {
            self.upload_resumable(existing_id, name, &meta_json, bytes)
        }
    }

    fn upload_multipart(
        &self,
        existing_id: Option<&str>,
        name: &str,
        meta_json: &str,
        bytes: &[u8],
    ) -> Result<DriveFile, UploadErr> {
        let (method, url) = match existing_id {
            Some(fid) => (
                "PATCH",
                format!(
                    "{}/upload/drive/v3/files/{}?uploadType=multipart&fields=id,md5Checksum,headRevisionId,modifiedTime",
                    self.upload_base,
                    encode_uri_segment(fid)
                ),
            ),
            None => (
                "POST",
                format!(
                    "{}/upload/drive/v3/files?uploadType=multipart&fields=id,md5Checksum,headRevisionId,modifiedTime",
                    self.upload_base
                ),
            ),
        };
        let boundary = make_boundary();
        let content_type = format!("multipart/related; boundary={boundary}");
        let mut body = Vec::with_capacity(meta_json.len() + bytes.len() + 256);
        body.extend_from_slice(format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n").as_bytes());
        body.extend_from_slice(meta_json.as_bytes());
        body.extend_from_slice(format!("\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());

        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                method,
                &url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Content-Type", content_type.as_str()),
                ],
                Some(&body),
            )
        })
        .map_err(UploadErr::Other)?;

        if resp.status == 404 && existing_id.is_some() {
            return Err(UploadErr::NotFound);
        }
        if !(200..300).contains(&resp.status) {
            return Err(UploadErr::Other(drive_error(
                &format!("Google Drive upload '{name}' failed"),
                resp.status,
                &resp.body,
            )));
        }
        serde_json::from_slice(&resp.body)
            .map_err(|e| UploadErr::Other(format!("parse Google Drive upload response: {e}")))
    }

    fn upload_resumable(
        &self,
        existing_id: Option<&str>,
        name: &str,
        meta_json: &str,
        bytes: &[u8],
    ) -> Result<DriveFile, UploadErr> {
        let (method, init_url) = match existing_id {
            Some(fid) => (
                "PATCH",
                format!(
                    "{}/upload/drive/v3/files/{}?uploadType=resumable&fields=id,md5Checksum,headRevisionId,modifiedTime",
                    self.upload_base,
                    encode_uri_segment(fid)
                ),
            ),
            None => (
                "POST",
                format!(
                    "{}/upload/drive/v3/files?uploadType=resumable&fields=id,md5Checksum,headRevisionId,modifiedTime",
                    self.upload_base
                ),
            ),
        };
        let total_len = bytes.len();
        let total_str = total_len.to_string();
        let init_resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send(
                method,
                &init_url,
                &[
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/json; charset=UTF-8"),
                    ("X-Upload-Content-Type", "application/octet-stream"),
                    ("X-Upload-Content-Length", total_str.as_str()),
                ],
                Some(meta_json.as_bytes()),
            )
        })
        .map_err(UploadErr::Other)?;

        if init_resp.status == 404 && existing_id.is_some() {
            return Err(UploadErr::NotFound);
        }
        if !(200..300).contains(&init_resp.status) {
            return Err(UploadErr::Other(drive_error(
                &format!("Google Drive start resumable upload '{name}' failed"),
                init_resp.status,
                &init_resp.body,
            )));
        }
        let session_uri = init_resp
            .header("location")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| UploadErr::Other("Google Drive resumable upload missing Location header".to_string()))?
            .to_string();

        let mut offset = 0usize;
        while offset < total_len {
            let end_excl = (offset + RESUMABLE_CHUNK_SIZE).min(total_len);
            let chunk = &bytes[offset..end_excl];
            let range = format!("bytes {offset}-{}/{total_len}", end_excl - 1);
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "PUT",
                    &session_uri,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Content-Type", "application/octet-stream"),
                        ("Content-Range", range.as_str()),
                    ],
                    Some(chunk),
                )
            })
            .map_err(UploadErr::Other)?;

            if resp.status == 308 && end_excl < total_len {
                offset = end_excl;
                continue;
            }
            if (200..300).contains(&resp.status) {
                return serde_json::from_slice(&resp.body)
                    .map_err(|e| UploadErr::Other(format!("parse Google Drive resumable upload response: {e}")));
            }
            return Err(UploadErr::Other(drive_error(
                &format!("Google Drive resumable chunk upload '{name}' failed"),
                resp.status,
                &resp.body,
            )));
        }
        Err(UploadErr::Other(format!("Google Drive resumable upload '{name}' ended without confirmation")))
    }

    pub fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("Google Drive path must not be empty".to_string());
        }
        let Some(file_id) = self.resolve_file_id(clean, true)? else {
            return Ok(None);
        };
        let url = format!("{}/drive/v3/files/{}?fields=modifiedTime", self.api_base, encode_uri_segment(&file_id));
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status == 404 {
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.remove(clean);
            return Ok(None);
        }
        if !(200..300).contains(&resp.status) {
            return Err(drive_error(&format!("Google Drive metadata '{clean}' failed"), resp.status, &resp.body));
        }
        let f: DriveFile = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive metadata response: {e}"))?;
        Ok(f.modified_time.as_deref().and_then(parse_rfc3339_ms))
    }

    pub fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        let clean = rel_path.trim_start_matches('/');
        if clean.is_empty() {
            return Err("Google Drive path must not be empty".to_string());
        }
        let Some(file_id) = self.resolve_file_id(clean, true)? else {
            return Ok(());
        };
        let url = format!("{}/drive/v3/files/{}", self.api_base, encode_uri_segment(&file_id));
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("DELETE", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.remove(clean);
            Ok(())
        } else {
            Err(drive_error(&format!("Google Drive delete '{clean}' failed"), resp.status, &resp.body))
        }
    }
}

impl RemoteBackend for GoogleDriveClient {
    fn test_connection(&self) -> Result<(), String> { GoogleDriveClient::test_connection(self) }
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { GoogleDriveClient::list_objects(self) }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { GoogleDriveClient::get_object(self, rel_path) }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { GoogleDriveClient::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { GoogleDriveClient::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { GoogleDriveClient::delete_object(self, rel_path) }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { GoogleDriveClient::head_mtime(self, rel_path) }
}

enum UploadErr {
    NotFound,
    Other(String),
}

impl UploadErr {
    fn into_string(self) -> String {
        match self {
            Self::NotFound => "Google Drive file not found (HTTP 404)".to_string(),
            Self::Other(s) => s,
        }
    }
}

fn split_parent(clean_rel: &str) -> (&str, &str) {
    match clean_rel.rsplit_once('/') {
        Some((dir, name)) => (dir, name),
        None => ("", clean_rel),
    }
}

fn escape_drive_query(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('\'', "\\'")
}

fn make_boundary() -> String {
    let mut rnd = [0u8; 16];
    if getrandom::fill(&mut rnd).is_ok() {
        format!("omn_gdrive_{}", hex_lower(&rnd))
    } else {
        format!("omn_gdrive_{}", crate::time::now_ms())
    }
}

fn resolve_dir_rel(
    id: &str,
    root_id: &str,
    folders: &HashMap<String, (String, Vec<String>)>,
    memo: &mut HashMap<String, Option<String>>,
    visiting: &mut HashSet<String>,
) -> Option<String> {
    if id == root_id {
        return Some(String::new());
    }
    if let Some(cached) = memo.get(id) {
        return cached.clone();
    }
    if !visiting.insert(id.to_string()) {
        return None;
    }
    let result = if let Some((name, parents)) = folders.get(id) {
        let mut resolved = None;
        for pid in parents {
            if let Some(parent_path) = resolve_dir_rel(pid, root_id, folders, memo, visiting) {
                resolved = Some(if parent_path.is_empty() {
                    name.clone()
                } else {
                    format!("{parent_path}/{name}")
                });
                break;
            }
        }
        resolved
    } else {
        None
    };
    visiting.remove(id);
    memo.insert(id.to_string(), result.clone());
    result
}

fn drive_etag_opt(file: &DriveFile) -> Option<String> {
    file.md5_checksum
        .as_deref()
        .map(normalize_etag)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            file.head_revision_id
                .as_deref()
                .map(normalize_etag)
                .filter(|s| !s.is_empty())
        })
}

fn drive_etag(file: &DriveFile, size: u64) -> String {
    if let Some(e) = drive_etag_opt(file) {
        return e;
    }
    if let Some(ref mt) = file.modified_time
        && !mt.trim().is_empty()
    {
        return format!("lm:{}:{size}", mt.trim());
    }
    format!("sz:{size}")
}

#[derive(Deserialize)]
struct AboutResp {
    user: Option<AboutUser>,
}

#[derive(Deserialize)]
struct AboutUser {
    #[serde(rename = "emailAddress")]
    email_address: Option<String>,
}

#[derive(Deserialize)]
struct FileListResp {
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(default)]
    files: Vec<DriveFile>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DriveFile {
    id: String,
    name: String,
    #[serde(rename = "mimeType")]
    mime_type: String,
    size: Option<String>,
    #[serde(rename = "modifiedTime")]
    modified_time: Option<String>,
    #[serde(rename = "md5Checksum")]
    md5_checksum: Option<String>,
    #[serde(rename = "headRevisionId")]
    head_revision_id: Option<String>,
    parents: Vec<String>,
}

#[derive(Deserialize)]
struct DriveErrEnvelope {
    error: Option<DriveErrBody>,
}

#[derive(Deserialize)]
struct DriveErrBody {
    message: Option<String>,
}

fn drive_error(action: &str, status: u16, body: &[u8]) -> String {
    let msg = serde_json::from_slice::<DriveErrEnvelope>(body)
        .ok()
        .and_then(|e| e.error)
        .and_then(|b| b.message)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match (status, msg) {
        (401 | 403, Some(m)) => format!("{action} (HTTP {status}): {m}"),
        (401 | 403, None) => format!("{action} (HTTP {status}): authentication or permissions failed; reconnect Google Drive"),
        (404, Some(m)) => format!("{action} (HTTP 404): {m}"),
        (404, None) => format!("{action} (HTTP 404): file or folder not found"),
        (_, Some(m)) => format!("{action} (HTTP {status}): {m}"),
        (_, None) => format!("{action} (HTTP {status})"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::oauth::mock_http::{MockResp, MockServer};
    use super::super::storage_sync::OAuthTokenSet;
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
                    scope: "https://www.googleapis.com/auth/drive.file".into(),
                },
            )
            .unwrap();
        secrets
    }

    #[test]
    fn gdrive_test_connection_and_paginated_list_with_nested_folders() {
        let server = MockServer::start(|req| {
            assert_eq!(req.header("authorization"), Some("Bearer tok-ok"));
            if req.method == "GET" && req.path() == "/drive/v3/about" {
                return MockResp::json(200, r#"{"user":{"emailAddress":"alice@example.com","displayName":"Alice"}}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/files" {
                let q = req.query();
                if q.contains("OhMyNotes") {
                    return MockResp::json(200, r#"{"files":[{"id":"root-dir","name":"OhMyNotes"}]}"#);
                }
                if q.contains("pageToken=p2") {
                    return MockResp::json(
                        200,
                        r#"{"files":[
                            {"id":"f-2","name":"笔记.md","mimeType":"text/markdown","size":"42","modifiedTime":"2026-12-16T12:00:00.500Z","headRevisionId":"rev-2","parents":["sub-dir"]},
                            {"id":"gdoc-skip","name":"NativeDoc","mimeType":"application/vnd.google-apps.document","parents":["root-dir"]},
                            {"id":"outside","name":"other.md","mimeType":"text/markdown","size":"5","parents":["unrelated"]}
                        ]}"#,
                    );
                }
                return MockResp::json(
                    200,
                    r#"{"nextPageToken":"p2","files":[
                        {"id":"sub-dir","name":"notes","mimeType":"application/vnd.google-apps.folder","parents":["root-dir"]},
                        {"id":"f-1","name":"a.md","mimeType":"text/markdown","size":"10","modifiedTime":"2026-12-16T10:00:00Z","md5Checksum":"abc123","parents":["root-dir"]}
                    ]}"#,
                );
            }
            MockResp::json(404, r#"{"error":{"message":"unexpected route"}}"#)
        });

        let secrets = seeded_secrets("gd-1", "tok-ok", "rt-1");
        let cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            remote_path: "OhMyNotes".into(),
            use_app_data: false,
            ..Default::default()
        };
        let client = GoogleDriveClient::new("gd-1", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));

        client.test_connection().unwrap();
        assert_eq!(client.resolved_root_folder_id().as_deref(), Some("root-dir"));

        let list = client.list_objects().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].key, "a.md");
        assert_eq!(list[0].etag, "abc123");
        assert_eq!(list[0].size, 10);
        assert_eq!(list[0].mtime_ms, parse_rfc3339_ms("2026-12-16T10:00:00Z"));
        assert_eq!(list[1].key, "notes/笔记.md");
        assert_eq!(list[1].etag, "rev-2");
        assert_eq!(list[1].size, 42);
        assert_eq!(list[1].mtime_ms, parse_rfc3339_ms("2026-12-16T12:00:00.500Z"));
    }

    #[test]
    fn gdrive_put_create_update_get_delete_and_401_refresh_retry() {
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let created_sub = Arc::new(AtomicUsize::new(0));
        let refreshed_calls = Arc::new(AtomicUsize::new(0));
        let store_bg = store.clone();
        let created_sub_bg = created_sub.clone();
        let refreshed_bg = refreshed_calls.clone();

        let server = MockServer::start(move |req| {
            if req.method == "POST" && req.path() == "/token" {
                refreshed_bg.fetch_add(1, Ordering::SeqCst);
                return MockResp::json(
                    200,
                    r#"{"access_token":"tok-refreshed","expires_in":3600,"token_type":"Bearer"}"#,
                );
            }
            if req.header("authorization") != Some("Bearer tok-refreshed") {
                return MockResp::json(401, r#"{"error":{"message":"invalid credentials"}}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/files" {
                return MockResp::json(200, r#"{"files":[]}"#);
            }
            if req.method == "POST" && req.path() == "/drive/v3/files" {
                created_sub_bg.fetch_add(1, Ordering::SeqCst);
                return MockResp::json(200, r#"{"id":"folder-sub"}"#);
            }
            if req.method == "POST" && req.path() == "/upload/drive/v3/files" {
                let raw = String::from_utf8_lossy(&req.body);
                assert!(raw.contains("\"parents\":[\"folder-sub\"]"), "{raw}");
                assert!(raw.contains("\"modifiedTime\":\"2026-12-16T12:00:00.250Z\""), "{raw}");
                let ct = req.header("content-type").unwrap();
                let boundary = ct.split("boundary=").nth(1).unwrap();
                let payload = extract_second_multipart_part(&req.body, boundary);
                store_bg.lock().unwrap().insert("file-1".into(), payload);
                return MockResp::json(200, r#"{"id":"file-1","md5Checksum":"md5-v1"}"#);
            }
            if req.method == "PATCH" && req.path() == "/upload/drive/v3/files/file-1" {
                let raw = String::from_utf8_lossy(&req.body);
                assert!(!raw.contains("\"parents\""), "{raw}");
                let ct = req.header("content-type").unwrap();
                let boundary = ct.split("boundary=").nth(1).unwrap();
                let payload = extract_second_multipart_part(&req.body, boundary);
                store_bg.lock().unwrap().insert("file-1".into(), payload);
                return MockResp::json(200, r#"{"id":"file-1","md5Checksum":"md5-v2"}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/files/file-1" {
                if req.query().contains("alt=media") {
                    if let Some(bytes) = store_bg.lock().unwrap().get("file-1").cloned() {
                        return MockResp::bytes(200, bytes);
                    }
                    return MockResp::json(404, r#"{"error":{"message":"gone"}}"#);
                }
                return MockResp::json(200, r#"{"id":"file-1","modifiedTime":"2026-12-16T12:00:00.250Z"}"#);
            }
            if req.method == "DELETE" && req.path() == "/drive/v3/files/file-1" {
                store_bg.lock().unwrap().remove("file-1");
                return MockResp::empty(204);
            }
            MockResp::json(404, r#"{"error":{"message":"unhandled"}}"#)
        });

        let secrets = seeded_secrets("gd-2", "tok-stale", "rt-2");
        let cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            use_app_data: true,
            ..Default::default()
        };
        let client = GoogleDriveClient::new("gd-2", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));

        let ts = parse_rfc3339_ms("2026-12-16T12:00:00.250Z").unwrap();
        let etag1 = client.put_object_with_mtime("sub/hello.md", b"v1 body", Some(ts)).unwrap();
        assert_eq!(etag1.as_deref(), Some("md5-v1"));
        assert_eq!(refreshed_calls.load(Ordering::SeqCst), 1);
        assert_eq!(created_sub.load(Ordering::SeqCst), 1);

        let etag2 = client.put_object_with_mtime("sub/hello.md", b"v2 updated", Some(ts)).unwrap();
        assert_eq!(etag2.as_deref(), Some("md5-v2"));
        assert_eq!(client.get_object("sub/hello.md").unwrap(), b"v2 updated");
        assert_eq!(client.head_mtime("sub/hello.md").unwrap(), Some(ts));

        client.delete_object("sub/hello.md").unwrap();
        assert!(client.get_object("sub/hello.md").is_err());
    }

    fn extract_second_multipart_part(body: &[u8], boundary: &str) -> Vec<u8> {
        let marker = format!("--{boundary}").into_bytes();
        let mut positions = Vec::new();
        let mut i = 0;
        while i + marker.len() <= body.len() {
            if &body[i..i + marker.len()] == marker.as_slice() {
                positions.push(i);
                i += marker.len();
            } else {
                i += 1;
            }
        }
        assert!(positions.len() >= 3);
        let part2 = &body[positions[1] + marker.len()..positions[2]];
        let hdr_end = part2.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        part2[hdr_end..part2.len() - 2].to_vec()
    }
}
