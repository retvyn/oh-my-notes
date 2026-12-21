use super::oauth::{OAuthAppConfig, OAuthProvider, TokenManager, send_authed};
use super::storage_sync::{
    GoogleDriveConfig, HttpPool, RemoteBackend, RemoteObject, SECRET_OAUTH_CLIENT_SECRET, SecretStore, encode_uri_segment, form_encode, format_rfc3339_ms, hex_lower, normalize_etag, parse_rfc3339_ms, percent_decode,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

const DEFAULT_API_BASE: &str = "https://www.googleapis.com";
const DEFAULT_UPLOAD_BASE: &str = "https://www.googleapis.com";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const GOOGLE_APPS_MIME_PREFIX: &str = "application/vnd.google-apps.";
const SIMPLE_UPLOAD_LIMIT: usize = 5 * 1024 * 1024;
const RESUMABLE_CHUNK_SIZE: usize = 4 * 1024 * 1024;
const PARENT_QUERY_BATCH_SIZE: usize = 20;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedDriveInfo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveFolderInfo {
    pub id: String,
    pub name: String,
    pub drive_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveTargetKind {
    SharedDrive,
    Folder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveTargetInfo {
    pub kind: DriveTargetKind,
    pub id: String,
    pub name: String,
    pub drive_id: Option<String>,
    pub drive_name: Option<String>,
}

fn is_valid_drive_id(raw: &str) -> bool {
    !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn strip_prefix_ascii_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

pub fn parse_drive_id_or_url(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }
    let url_tail = if let Some(rest) = strip_prefix_ascii_ci(raw, "https://").or_else(|| strip_prefix_ascii_ci(raw, "http://")) {
        Some(rest)
    } else if strip_prefix_ascii_ci(raw, "drive.google.com/").is_some()
        || strip_prefix_ascii_ci(raw, "docs.google.com/").is_some()
    {
        Some(raw)
    } else {
        None
    };
    if let Some(rest) = url_tail {
        let without_frag = rest.split_once('#').map_or(rest, |(a, _)| a);
        let (host_and_path, query_opt) = match without_frag.split_once('?') {
            Some((a, q)) => (a, Some(q)),
            None => (without_frag, None),
        };
        let (host, path) = match host_and_path.split_once('/') {
            Some((h, p)) => (h, p),
            None => (host_and_path, ""),
        };
        if !host.eq_ignore_ascii_case("drive.google.com") && !host.eq_ignore_ascii_case("docs.google.com") {
            return None;
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        for (idx, seg) in segs.iter().enumerate() {
            if (seg.eq_ignore_ascii_case("folders") || seg.eq_ignore_ascii_case("team-drives"))
                && let Some(next) = segs.get(idx + 1)
            {
                let decoded = percent_decode(next);
                if is_valid_drive_id(&decoded) {
                    return Some(decoded);
                }
                return None;
            }
            if seg.eq_ignore_ascii_case("file")
                && segs.get(idx + 1).is_some_and(|s| s.eq_ignore_ascii_case("d"))
                && let Some(next) = segs.get(idx + 2)
            {
                let decoded = percent_decode(next);
                if is_valid_drive_id(&decoded) {
                    return Some(decoded);
                }
                return None;
            }
        }
        if let Some(query) = query_opt {
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=')
                    && k.eq_ignore_ascii_case("id")
                {
                    let decoded = percent_decode(&v.replace('+', " "));
                    let trimmed = decoded.trim();
                    if is_valid_drive_id(trimmed) {
                        return Some(trimmed.to_string());
                    }
                    return None;
                }
            }
        }
        return None;
    }
    if is_valid_drive_id(raw) {
        Some(raw.to_string())
    } else {
        None
    }
}

pub fn is_insufficient_scope_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("insufficientpermissions")
        || lower.contains("insufficientscopes")
        || lower.contains("insufficient permission")
        || lower.contains("insufficient authentication scopes")
}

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
            None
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

    fn shared_drive_id(&self) -> Option<&str> {
        self.config.effective_drive_id()
    }

    fn append_list_drive_params<'a>(&'a self, params: &mut Vec<(&'a str, &'a str)>) {
        if !self.config.use_app_data {
            params.push(("supportsAllDrives", "true"));
            params.push(("includeItemsFromAllDrives", "true"));
            if let Some(did) = self.shared_drive_id() {
                params.push(("corpora", "drive"));
                params.push(("driveId", did));
            }
        }
    }

    fn append_file_drive_params<'a>(&'a self, params: &mut Vec<(&'a str, &'a str)>) {
        if !self.config.use_app_data {
            params.push(("supportsAllDrives", "true"));
        }
    }

    pub fn list_shared_drives(&self) -> Result<Vec<SharedDriveInfo>, String> {
        let mut drives: Vec<SharedDriveInfo> = Vec::new();
        let mut page_token: Option<String> = None;
        let mut seen_tokens: HashSet<String> = HashSet::new();
        loop {
            let mut params: Vec<(&str, &str)> = vec![
                ("pageSize", "100"),
                ("fields", "nextPageToken,drives(id,name)"),
            ];
            if let Some(ref tok) = page_token {
                params.push(("pageToken", tok.as_str()));
            }
            let url = format!("{}/drive/v3/drives?{}", self.api_base, form_encode(&params));
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
            })?;
            if resp.status != 200 {
                return Err(drive_error("Google Drive list shared drives failed", resp.status, &resp.body));
            }
            let page: DriveListResp = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse Google Drive shared drives response: {e}"))?;
            for d in page.drives {
                if !d.id.trim().is_empty() {
                    drives.push(SharedDriveInfo {
                        id: d.id.trim().to_string(),
                        name: d.name.trim().to_string(),
                    });
                }
            }
            match page.next_page_token.filter(|t| !t.is_empty()) {
                Some(next) if seen_tokens.insert(next.clone()) => page_token = Some(next),
                _ => break,
            }
        }
        drives.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(drives)
    }

    pub fn list_child_folders(&self, parent_id: &str, drive_id: Option<&str>) -> Result<Vec<DriveFolderInfo>, String> {
        let clean_parent = parent_id.trim();
        if clean_parent.is_empty() {
            return Err("Google Drive parent folder ID must not be empty".to_string());
        }
        let clean_drive = drive_id.map(str::trim).filter(|s| !s.is_empty());
        let q = format!(
            "'{}' in parents and mimeType = '{}' and trashed = false",
            escape_drive_query(clean_parent),
            FOLDER_MIME
        );
        let mut folders: Vec<DriveFolderInfo> = Vec::new();
        let mut page_token: Option<String> = None;
        let mut seen_tokens: HashSet<String> = HashSet::new();
        loop {
            let mut params: Vec<(&str, &str)> = vec![
                ("q", q.as_str()),
                ("spaces", "drive"),
                ("supportsAllDrives", "true"),
                ("includeItemsFromAllDrives", "true"),
                ("orderBy", "name"),
                ("pageSize", "100"),
                ("fields", "nextPageToken,files(id,name,driveId)"),
            ];
            if let Some(did) = clean_drive {
                params.push(("corpora", "drive"));
                params.push(("driveId", did));
            }
            if let Some(ref tok) = page_token {
                params.push(("pageToken", tok.as_str()));
            }
            let url = format!("{}/drive/v3/files?{}", self.api_base, form_encode(&params));
            let resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
            })?;
            if resp.status != 200 {
                return Err(drive_error("Google Drive list folders failed", resp.status, &resp.body));
            }
            let page: FileListResp = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse Google Drive folders response: {e}"))?;
            for f in page.files {
                if !f.id.trim().is_empty() && !f.name.trim().is_empty() {
                    let resolved_drive = f
                        .drive_id
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .or_else(|| clean_drive.map(str::to_string));
                    folders.push(DriveFolderInfo {
                        id: f.id.trim().to_string(),
                        name: f.name,
                        drive_id: resolved_drive,
                    });
                }
            }
            match page.next_page_token.filter(|t| !t.is_empty()) {
                Some(next) if seen_tokens.insert(next.clone()) => page_token = Some(next),
                _ => break,
            }
        }
        folders.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(folders)
    }

    pub fn create_child_folder(&self, parent_id: &str, name: &str) -> Result<DriveFolderInfo, String> {
        let clean_parent = parent_id.trim();
        if clean_parent.is_empty() {
            return Err("Google Drive parent folder ID must not be empty".to_string());
        }
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err("Google Drive folder name must not be empty".to_string());
        }
        if clean_name.contains('/') || clean_name.contains('\\') {
            return Err("Google Drive folder name must not contain path separators".to_string());
        }
        let url = format!(
            "{}/drive/v3/files?{}",
            self.api_base,
            form_encode(&[("fields", "id,name,driveId"), ("supportsAllDrives", "true")])
        );
        let payload = serde_json::json!({
            "name": clean_name,
            "mimeType": FOLDER_MIME,
            "parents": [clean_parent],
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
            return Err(drive_error(&format!("Google Drive create folder '{clean_name}' failed"), resp.status, &resp.body));
        }
        let created: DriveFile = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive create folder response: {e}"))?;
        if created.id.trim().is_empty() {
            return Err(format!("Google Drive create folder '{clean_name}' returned empty id"));
        }
        Ok(DriveFolderInfo {
            id: created.id.trim().to_string(),
            name: if created.name.trim().is_empty() { clean_name.to_string() } else { created.name },
            drive_id: created.drive_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        })
    }

    fn fetch_shared_drive(&self, drive_id: &str) -> Result<Option<SharedDriveInfo>, String> {
        let url = format!(
            "{}/drive/v3/drives/{}?{}",
            self.api_base,
            encode_uri_segment(drive_id),
            form_encode(&[("fields", "id,name")])
        );
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status == 200 {
            let d: SharedDriveItem = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse Google Drive shared drive response: {e}"))?;
            if d.id.trim().is_empty() {
                return Ok(None);
            }
            return Ok(Some(SharedDriveInfo {
                id: d.id.trim().to_string(),
                name: d.name.trim().to_string(),
            }));
        }
        if resp.status == 404 {
            return Ok(None);
        }
        Err(drive_error("Google Drive Shared Drive check failed", resp.status, &resp.body))
    }

    pub fn inspect_target(&self, id_or_url: &str) -> Result<DriveTargetInfo, String> {
        let id = parse_drive_id_or_url(id_or_url)
            .ok_or_else(|| "Invalid Google Drive link or ID".to_string())?;

        let drive_err = match self.fetch_shared_drive(&id) {
            Ok(Some(sd)) => {
                return Ok(DriveTargetInfo {
                    kind: DriveTargetKind::SharedDrive,
                    id: sd.id.clone(),
                    name: sd.name.clone(),
                    drive_id: Some(sd.id),
                    drive_name: Some(sd.name),
                });
            }
            Ok(None) => None,
            Err(e) => Some(e),
        };

        let url = format!(
            "{}/drive/v3/files/{}?{}",
            self.api_base,
            encode_uri_segment(&id),
            form_encode(&[
                ("supportsAllDrives", "true"),
                ("fields", "id,name,mimeType,driveId,trashed"),
            ])
        );
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status != 200 {
            if let Some(de) = drive_err
                && is_insufficient_scope_error(&de)
            {
                return Err(de);
            }
            return Err(drive_error("Google Drive inspect target failed", resp.status, &resp.body));
        }
        let f: DriveFile = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive target response: {e}"))?;
        if f.trashed == Some(true) {
            return Err(format!("Google Drive folder '{}' is in trash", f.name));
        }
        if f.mime_type != FOLDER_MIME {
            return Err(format!("Google Drive item '{}' is not a folder", f.name));
        }
        let file_id = if f.id.trim().is_empty() { id } else { f.id.trim().to_string() };
        let drive_id = f.drive_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        if drive_id.as_deref() == Some(file_id.as_str()) {
            return Ok(DriveTargetInfo {
                kind: DriveTargetKind::SharedDrive,
                id: file_id.clone(),
                name: f.name.clone(),
                drive_id: Some(file_id),
                drive_name: Some(f.name),
            });
        }
        let drive_name = drive_id
            .as_deref()
            .and_then(|did| self.fetch_shared_drive(did).ok().flatten())
            .map(|sd| sd.name)
            .filter(|s| !s.is_empty());
        Ok(DriveTargetInfo {
            kind: DriveTargetKind::Folder,
            id: file_id,
            name: f.name,
            drive_id,
            drive_name,
        })
    }

    fn verify_folder_access(&self, folder_id: &str) -> Result<(), String> {
        let url = format!(
            "{}/drive/v3/files/{}?{}",
            self.api_base,
            encode_uri_segment(folder_id),
            form_encode(&[
                ("supportsAllDrives", "true"),
                ("fields", "id,name,mimeType,trashed,driveId"),
            ])
        );
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("GET", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if resp.status != 200 {
            return Err(drive_error("Google Drive folder check failed", resp.status, &resp.body));
        }
        let f: DriveFile = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive folder check response: {e}"))?;
        if f.trashed == Some(true) {
            return Err(format!("Google Drive folder '{}' is in trash", f.name));
        }
        if f.mime_type != FOLDER_MIME {
            return Err(format!("Google Drive item '{}' is not a folder", f.name));
        }
        Ok(())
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
        if let Some(root_folder_id) = self.config.effective_root_folder_id() {
            self.verify_folder_access(root_folder_id)?;
        } else if let Some(drive_id) = self.shared_drive_id() {
            let found = self.fetch_shared_drive(drive_id)?;
            if found.is_none() {
                return Err(format!("Google Drive Shared Drive '{drive_id}' not found (HTTP 404)"));
            }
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
        let mut cur = if let Some(rid) = self.config.effective_root_folder_id() {
            rid.to_string()
        } else if let Some(did) = self.shared_drive_id() {
            did.to_string()
        } else {
            "root".to_string()
        };
        let path = self.config.normalized_remote_path();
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
        let mut params = vec![
            ("q", q.as_str()),
            ("spaces", self.space()),
            ("pageSize", "10"),
            ("fields", "files(id,name)"),
        ];
        self.append_list_drive_params(&mut params);
        let url = format!("{}/drive/v3/files?{}", self.api_base, form_encode(&params));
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
        let mut params = vec![("fields", "id")];
        self.append_file_drive_params(&mut params);
        let url = format!("{}/drive/v3/files?{}", self.api_base, form_encode(&params));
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
        let mut params = vec![
            ("q", q.as_str()),
            ("spaces", self.space()),
            ("pageSize", "10"),
            ("fields", "files(id,name,mimeType)"),
        ];
        self.append_list_drive_params(&mut params);
        let url = format!("{}/drive/v3/files?{}", self.api_base, form_encode(&params));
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

    fn fetch_files_by_query(&self, query: &str) -> Result<Vec<DriveFile>, String> {
        let mut out: Vec<DriveFile> = Vec::new();
        let mut page_token: Option<String> = None;
        let mut seen_tokens: HashSet<String> = HashSet::new();
        loop {
            let mut params: Vec<(&str, &str)> = vec![
                ("q", query),
                ("spaces", self.space()),
                ("pageSize", "1000"),
                ("fields", "nextPageToken,files(id,name,mimeType,size,modifiedTime,md5Checksum,headRevisionId,parents)"),
            ];
            self.append_list_drive_params(&mut params);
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
            out.extend(page.files);
            match page.next_page_token.filter(|t| !t.is_empty()) {
                Some(next) if seen_tokens.insert(next.clone()) => page_token = Some(next),
                _ => break,
            }
        }
        Ok(out)
    }

    pub fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        let Some(root_id) = self.resolve_root_id(false)? else {
            return Ok(Vec::new());
        };
        let all_files = if self.config.use_app_data {
            self.fetch_files_by_query("trashed = false")?
        } else {
            let mut collected: Vec<DriveFile> = Vec::new();
            let mut seen_file_ids: HashSet<String> = HashSet::new();
            let mut visited_folders: HashSet<String> = HashSet::new();
            let mut queue: VecDeque<String> = VecDeque::new();
            visited_folders.insert(root_id.clone());
            queue.push_back(root_id.clone());
            while !queue.is_empty() {
                let mut batch: Vec<String> = Vec::with_capacity(PARENT_QUERY_BATCH_SIZE);
                while batch.len() < PARENT_QUERY_BATCH_SIZE {
                    let Some(pid) = queue.pop_front() else { break };
                    batch.push(pid);
                }
                let q = if batch.len() == 1 {
                    format!("'{}' in parents and trashed = false", escape_drive_query(&batch[0]))
                } else {
                    let clauses: Vec<String> = batch
                        .iter()
                        .map(|pid| format!("'{}' in parents", escape_drive_query(pid)))
                        .collect();
                    format!("({}) and trashed = false", clauses.join(" or "))
                };
                for f in self.fetch_files_by_query(&q)? {
                    if f.id.is_empty() {
                        continue;
                    }
                    if f.mime_type == FOLDER_MIME
                        && !f.name.is_empty()
                        && visited_folders.insert(f.id.clone())
                    {
                        queue.push_back(f.id.clone());
                    }
                    if seen_file_ids.insert(f.id.clone()) {
                        collected.push(f);
                    }
                }
            }
            collected
        };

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
        let mut dl_params = vec![("alt", "media")];
        self.append_file_drive_params(&mut dl_params);
        let dl_query = form_encode(&dl_params);
        let url = format!("{}/drive/v3/files/{}?{dl_query}", self.api_base, encode_uri_segment(&file_id));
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
                let retry_url = format!("{}/drive/v3/files/{}?{dl_query}", self.api_base, encode_uri_segment(&fresh_id));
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
        let mut params = vec![
            ("uploadType", "multipart"),
            ("fields", "id,md5Checksum,headRevisionId,modifiedTime"),
        ];
        self.append_file_drive_params(&mut params);
        let query = form_encode(&params);
        let (method, url) = match existing_id {
            Some(fid) => (
                "PATCH",
                format!(
                    "{}/upload/drive/v3/files/{}?{query}",
                    self.upload_base,
                    encode_uri_segment(fid)
                ),
            ),
            None => (
                "POST",
                format!(
                    "{}/upload/drive/v3/files?{query}",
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
        let mut params = vec![
            ("uploadType", "resumable"),
            ("fields", "id,md5Checksum,headRevisionId,modifiedTime"),
        ];
        self.append_file_drive_params(&mut params);
        let query = form_encode(&params);
        let (method, init_url) = match existing_id {
            Some(fid) => (
                "PATCH",
                format!(
                    "{}/upload/drive/v3/files/{}?{query}",
                    self.upload_base,
                    encode_uri_segment(fid)
                ),
            ),
            None => (
                "POST",
                format!(
                    "{}/upload/drive/v3/files?{query}",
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
                self.http.send_no_redirect(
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
        let mut params = vec![("fields", "modifiedTime")];
        self.append_file_drive_params(&mut params);
        let url = format!(
            "{}/drive/v3/files/{}?{}",
            self.api_base,
            encode_uri_segment(&file_id),
            form_encode(&params)
        );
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
        let mut params: Vec<(&str, &str)> = Vec::new();
        self.append_file_drive_params(&mut params);
        let query = if params.is_empty() { String::new() } else { format!("?{}", form_encode(&params)) };
        let url = format!("{}/drive/v3/files/{}{query}", self.api_base, encode_uri_segment(&file_id));
        let resp = send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            self.http.send("DELETE", &url, &[("Authorization", auth.as_str())], None)
        })?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.remove(clean);
            return Ok(());
        }
        if resp.status == 403 && !self.config.use_app_data {
            let trash_body = br#"{"trashed":true}"#;
            let trash_resp = send_authed(&self.tokens, |bearer| {
                let auth = format!("Bearer {bearer}");
                self.http.send(
                    "PATCH",
                    &url,
                    &[
                        ("Authorization", auth.as_str()),
                        ("Content-Type", "application/json; charset=UTF-8"),
                    ],
                    Some(trash_body.as_slice()),
                )
            })?;
            if (200..300).contains(&trash_resp.status) || trash_resp.status == 404 {
                self.cache.lock().unwrap_or_else(|e| e.into_inner()).file_ids.remove(clean);
                return Ok(());
            }
            return Err(drive_error(
                &format!("Google Drive delete '{clean}' (trash fallback) failed"),
                trash_resp.status,
                &trash_resp.body,
            ));
        }
        Err(drive_error(&format!("Google Drive delete '{clean}' failed"), resp.status, &resp.body))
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
struct DriveListResp {
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(default)]
    drives: Vec<SharedDriveItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SharedDriveItem {
    id: String,
    name: String,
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
    #[serde(rename = "driveId")]
    drive_id: Option<String>,
    trashed: Option<bool>,
    parents: Vec<String>,
}

#[derive(Deserialize)]
struct DriveErrEnvelope {
    error: Option<DriveErrBody>,
}

#[derive(Deserialize)]
struct DriveErrBody {
    message: Option<String>,
    #[serde(default)]
    errors: Vec<DriveErrItem>,
}

#[derive(Deserialize)]
struct DriveErrItem {
    reason: Option<String>,
    message: Option<String>,
}

fn drive_error(action: &str, status: u16, body: &[u8]) -> String {
    let env = serde_json::from_slice::<DriveErrEnvelope>(body)
        .ok()
        .and_then(|e| e.error);
    let msg = env
        .as_ref()
        .and_then(|b| b.message.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            env.as_ref().and_then(|b| {
                b.errors
                    .iter()
                    .find_map(|i| i.message.as_deref().map(str::trim).filter(|s| !s.is_empty()))
                    .map(str::to_string)
            })
        });
    let insufficient_scope = status == 403
        && (env.as_ref().is_some_and(|b| {
            b.errors.iter().any(|i| {
                i.reason.as_deref().is_some_and(|r| {
                    r.eq_ignore_ascii_case("insufficientPermissions")
                        || r.eq_ignore_ascii_case("insufficientScopes")
                })
            })
        }) || msg.as_deref().is_some_and(is_insufficient_scope_error));
    if insufficient_scope {
        let detail = msg.unwrap_or_else(|| "Insufficient Permission".to_string());
        return format!(
            "{action} (HTTP 403 insufficientPermissions): {detail}. Please re-authorize Google Drive in sync settings to grant full Drive & Shared Drives access."
        );
    }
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
                let decoded_q = percent_decode(&q.replace('+', " "));
                assert!(decoded_q.contains("in parents"), "drive list must stay parent-scoped: {decoded_q}");
                if q.contains("OhMyNotes") {
                    return MockResp::json(200, r#"{"files":[{"id":"root-dir","name":"OhMyNotes"}]}"#);
                }
                if decoded_q.contains("'sub-dir' in parents") {
                    return MockResp::json(
                        200,
                        r#"{"files":[
                            {"id":"f-2","name":"笔记.md","mimeType":"text/markdown","size":"42","modifiedTime":"2026-12-16T12:00:00.500Z","headRevisionId":"rev-2","parents":["sub-dir"]}
                        ]}"#,
                    );
                }
                assert!(decoded_q.contains("'root-dir' in parents"), "{decoded_q}");
                if q.contains("pageToken=p2") {
                    return MockResp::json(
                        200,
                        r#"{"files":[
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

    #[test]
    fn parse_drive_id_or_url_extracts_valid_urls_and_raw_ids() {
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/drive/folders/0ADrive_123-abc"),
            Some("0ADrive_123-abc".into())
        );
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/drive/folders/1FolderXYZ?usp=sharing&resourcekey=0-kk"),
            Some("1FolderXYZ".into())
        );
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/drive/u/0/folders/1UserZeroFolder/"),
            Some("1UserZeroFolder".into())
        );
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/drive/mobile/folders/1MobileFld#top"),
            Some("1MobileFld".into())
        );
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/drive/team-drives/0ATeamDrive99"),
            Some("0ATeamDrive99".into())
        );
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/open?id=1OpenParam_Id&authuser=0"),
            Some("1OpenParam_Id".into())
        );
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/folderview?usp=drive_link&id=1ViewId-8"),
            Some("1ViewId-8".into())
        );
        assert_eq!(
            parse_drive_id_or_url("https://drive.google.com/file/d/1FileId123/view?usp=sharing"),
            Some("1FileId123".into())
        );
        assert_eq!(
            parse_drive_id_or_url("drive.google.com/drive/u/1/folders/1NoSchemeId"),
            Some("1NoSchemeId".into())
        );
        assert_eq!(
            parse_drive_id_or_url("HTTPS://DRIVE.GOOGLE.COM/drive/folders/0AUpperUrl1?usp=sharing"),
            Some("0AUpperUrl1".into())
        );
        assert_eq!(
            parse_drive_id_or_url("DRIVE.GOOGLE.COM/open?ID=1UpperParam"),
            Some("1UpperParam".into())
        );
        assert_eq!(parse_drive_id_or_url("  0ARawDrive_Id-1  "), Some("0ARawDrive_Id-1".into()));

        assert_eq!(parse_drive_id_or_url(""), None);
        assert_eq!(parse_drive_id_or_url("   "), None);
        assert_eq!(parse_drive_id_or_url("https://drive.google.com/drive/my-drive"), None);
        assert_eq!(parse_drive_id_or_url("https://drive.google.com/drive/u/0/shared-drives"), None);
        assert_eq!(parse_drive_id_or_url("https://drive.google.com/drive/folders/"), None);
        assert_eq!(parse_drive_id_or_url("https://example.com/drive/folders/1NotGoogle"), None);
        assert_eq!(parse_drive_id_or_url("bad id with spaces"), None);
        assert_eq!(parse_drive_id_or_url("../escape"), None);
    }

    #[test]
    fn gdrive_list_shared_drives_paginates_and_sorts() {
        let server = MockServer::start(|req| {
            assert_eq!(req.method, "GET");
            assert_eq!(req.path(), "/drive/v3/drives");
            assert!(req.query().contains("pageSize=100"), "{}", req.query());
            assert!(req.query().contains("drives%28id%2Cname%29"), "{}", req.query());
            if req.query().contains("pageToken=next2") {
                return MockResp::json(
                    200,
                    r#"{"drives":[{"id":"0AAlpha","name":"Alpha Notes"},{"id":"0ABeta","name":"beta docs"}]}"#,
                );
            }
            MockResp::json(
                200,
                r#"{"nextPageToken":"next2","drives":[{"id":"0AZeta","name":"Zeta Team"}]}"#,
            )
        });

        let secrets = seeded_secrets("gd-sd-list", "tok-ok", "rt-1");
        let client = GoogleDriveClient::new("gd-sd-list", GoogleDriveConfig::default(), secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));

        let drives = client.list_shared_drives().unwrap();
        assert_eq!(
            drives,
            vec![
                SharedDriveInfo { id: "0AAlpha".into(), name: "Alpha Notes".into() },
                SharedDriveInfo { id: "0ABeta".into(), name: "beta docs".into() },
                SharedDriveInfo { id: "0AZeta".into(), name: "Zeta Team".into() },
            ]
        );
    }

    #[test]
    fn gdrive_list_child_folders_create_and_inspect_target() {
        let server = MockServer::start(|req| {
            if req.method == "GET" && req.path() == "/drive/v3/files" {
                let q = req.query();
                assert!(q.contains("supportsAllDrives=true"), "{q}");
                assert!(q.contains("includeItemsFromAllDrives=true"), "{q}");
                if q.contains("driveId=0ATeam") {
                    assert!(q.contains("corpora=drive"), "{q}");
                    return MockResp::json(
                        200,
                        r#"{"files":[{"id":"f-b","name":"Notes","driveId":"0ATeam"},{"id":"f-a","name":"Archive","driveId":"0ATeam"}]}"#,
                    );
                }
                assert!(!q.contains("corpora=drive"), "{q}");
                assert!(!q.contains("driveId="), "{q}");
                return MockResp::json(
                    200,
                    r#"{"files":[{"id":"my-1","name":"Personal"}]}"#,
                );
            }
            if req.method == "POST" && req.path() == "/drive/v3/files" {
                assert!(req.query().contains("supportsAllDrives=true"), "{}", req.query());
                let body = String::from_utf8_lossy(&req.body);
                assert!(body.contains("\"name\":\"NewNotes\""), "{body}");
                assert!(body.contains("\"parents\":[\"0ATeam\"]"), "{body}");
                return MockResp::json(200, r#"{"id":"f-new","name":"NewNotes","driveId":"0ATeam"}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/drives/0ATeam" {
                return MockResp::json(200, r#"{"id":"0ATeam","name":"Team Drive"}"#);
            }
            if req.method == "GET" && req.path().starts_with("/drive/v3/drives/") {
                return MockResp::json(404, r#"{"error":{"message":"Shared drive not found"}}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/files/f-sub" {
                assert!(req.query().contains("supportsAllDrives=true"), "{}", req.query());
                return MockResp::json(
                    200,
                    r#"{"id":"f-sub","name":"Engineering","mimeType":"application/vnd.google-apps.folder","driveId":"0ATeam","trashed":false}"#,
                );
            }
            if req.method == "GET" && req.path() == "/drive/v3/files/my-fld" {
                assert!(req.query().contains("supportsAllDrives=true"), "{}", req.query());
                return MockResp::json(
                    200,
                    r#"{"id":"my-fld","name":"Journal","mimeType":"application/vnd.google-apps.folder","trashed":false}"#,
                );
            }
            if req.method == "GET" && req.path() == "/drive/v3/files/not-fld" {
                return MockResp::json(
                    200,
                    r#"{"id":"not-fld","name":"readme.md","mimeType":"text/markdown","trashed":false}"#,
                );
            }
            if req.method == "GET" && req.path() == "/drive/v3/files/trashed-fld" {
                return MockResp::json(
                    200,
                    r#"{"id":"trashed-fld","name":"Old","mimeType":"application/vnd.google-apps.folder","trashed":true}"#,
                );
            }
            MockResp::json(404, r#"{"error":{"message":"unexpected"}}"#)
        });

        let secrets = seeded_secrets("gd-browse", "tok-ok", "rt-1");
        let client = GoogleDriveClient::new("gd-browse", GoogleDriveConfig::default(), secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));

        let my_folders = client.list_child_folders("root", None).unwrap();
        assert_eq!(my_folders, vec![DriveFolderInfo { id: "my-1".into(), name: "Personal".into(), drive_id: None }]);

        let sd_folders = client.list_child_folders("0ATeam", Some("0ATeam")).unwrap();
        assert_eq!(
            sd_folders,
            vec![
                DriveFolderInfo { id: "f-a".into(), name: "Archive".into(), drive_id: Some("0ATeam".into()) },
                DriveFolderInfo { id: "f-b".into(), name: "Notes".into(), drive_id: Some("0ATeam".into()) },
            ]
        );

        let created = client.create_child_folder("0ATeam", "NewNotes").unwrap();
        assert_eq!(created, DriveFolderInfo { id: "f-new".into(), name: "NewNotes".into(), drive_id: Some("0ATeam".into()) });

        let sd_target = client.inspect_target("https://drive.google.com/drive/folders/0ATeam?usp=sharing").unwrap();
        assert_eq!(
            sd_target,
            DriveTargetInfo {
                kind: DriveTargetKind::SharedDrive,
                id: "0ATeam".into(),
                name: "Team Drive".into(),
                drive_id: Some("0ATeam".into()),
                drive_name: Some("Team Drive".into()),
            }
        );

        let sub_target = client.inspect_target("https://drive.google.com/drive/u/0/folders/f-sub").unwrap();
        assert_eq!(
            sub_target,
            DriveTargetInfo {
                kind: DriveTargetKind::Folder,
                id: "f-sub".into(),
                name: "Engineering".into(),
                drive_id: Some("0ATeam".into()),
                drive_name: Some("Team Drive".into()),
            }
        );

        let my_target = client.inspect_target("my-fld").unwrap();
        assert_eq!(
            my_target,
            DriveTargetInfo {
                kind: DriveTargetKind::Folder,
                id: "my-fld".into(),
                name: "Journal".into(),
                drive_id: None,
                drive_name: None,
            }
        );

        assert!(client.inspect_target("not-fld").unwrap_err().contains("not a folder"));
        assert!(client.inspect_target("trashed-fld").unwrap_err().contains("trash"));
        assert!(client.inspect_target("https://drive.google.com/drive/my-drive").is_err());
    }

    #[test]
    fn gdrive_shared_drive_full_crud_resumable_and_403_trash_fallback() {
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let trashed: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        let delete_403_seen = Arc::new(AtomicUsize::new(0));
        let resumable_init_seen = Arc::new(AtomicUsize::new(0));
        let store_bg = store.clone();
        let trashed_bg = trashed.clone();
        let delete_403_bg = delete_403_seen.clone();
        let resumable_bg = resumable_init_seen.clone();

        let server = MockServer::start(move |req| {
            let q = req.query();
            if req.method == "GET" && req.path() == "/drive/v3/about" {
                return MockResp::json(200, r#"{"user":{"emailAddress":"team@example.com"}}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/drives/0AShared1" {
                return MockResp::json(200, r#"{"id":"0AShared1","name":"Team Notes"}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/files" {
                let q = req.query();
                let decoded_q = percent_decode(&q.replace('+', " "));
                assert!(decoded_q.contains("in parents"), "shared drive list must be parent-scoped: {decoded_q}");
                assert!(q.contains("supportsAllDrives=true"), "list missing supportsAllDrives: {q}");
                assert!(q.contains("includeItemsFromAllDrives=true"), "list missing includeItemsFromAllDrives: {q}");
                assert!(q.contains("corpora=drive"), "list missing corpora=drive: {q}");
                assert!(q.contains("driveId=0AShared1"), "list missing driveId: {q}");
                if q.contains("OhMyNotes") {
                    assert!(decoded_q.contains("'0AShared1' in parents"), "{decoded_q}");
                    return MockResp::json(200, r#"{"files":[{"id":"sd-root-omn","name":"OhMyNotes"}]}"#);
                }
                if q.contains("notes.md") {
                    return MockResp::json(200, r#"{"files":[]}"#);
                }
                if q.contains("big.bin") {
                    return MockResp::json(200, r#"{"files":[]}"#);
                }
                assert!(decoded_q.contains("'sd-root-omn' in parents"), "{decoded_q}");
                let mut files = vec![];
                if let Some(bytes) = store_bg.lock().unwrap().get("f-sd-1")
                    && !trashed_bg.lock().unwrap().contains("f-sd-1")
                {
                    files.push(serde_json::json!({
                        "id": "f-sd-1",
                        "name": "notes.md",
                        "mimeType": "text/markdown",
                        "size": bytes.len().to_string(),
                        "modifiedTime": "2026-12-20T10:00:00Z",
                        "md5Checksum": "etag-sd-1",
                        "parents": ["sd-root-omn"]
                    }));
                }
                return MockResp::json(200, serde_json::json!({"files": files}).to_string());
            }
            if req.method == "POST" && req.path() == "/upload/drive/v3/files" {
                assert!(q.contains("supportsAllDrives=true"), "upload create missing supportsAllDrives: {q}");
                if q.contains("uploadType=resumable") {
                    resumable_bg.fetch_add(1, Ordering::SeqCst);
                    let host = req.header("host").unwrap();
                    return MockResp::empty(200).with_header("Location", format!("http://{host}/resumable-sess-1"));
                }
                let raw = String::from_utf8_lossy(&req.body);
                assert!(raw.contains("\"parents\":[\"sd-root-omn\"]"), "{raw}");
                let ct = req.header("content-type").unwrap();
                let boundary = ct.split("boundary=").nth(1).unwrap();
                let payload = extract_second_multipart_part(&req.body, boundary);
                store_bg.lock().unwrap().insert("f-sd-1".into(), payload);
                return MockResp::json(200, r#"{"id":"f-sd-1","md5Checksum":"etag-sd-1"}"#);
            }
            if req.method == "PATCH" && req.path() == "/upload/drive/v3/files/f-sd-1" {
                assert!(q.contains("supportsAllDrives=true"), "upload update missing supportsAllDrives: {q}");
                let ct = req.header("content-type").unwrap();
                let boundary = ct.split("boundary=").nth(1).unwrap();
                let payload = extract_second_multipart_part(&req.body, boundary);
                store_bg.lock().unwrap().insert("f-sd-1".into(), payload);
                return MockResp::json(200, r#"{"id":"f-sd-1","md5Checksum":"etag-sd-2"}"#);
            }
            if req.method == "PUT" && req.path() == "/resumable-sess-1" {
                let range = req.header("content-range").unwrap_or("");
                if range.starts_with("bytes 0-") && !range.ends_with(&format!("/{}", req.body.len())) {
                    return MockResp::empty(308);
                }
                return MockResp::json(200, r#"{"id":"f-big-1","md5Checksum":"etag-big"}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/files/f-sd-1" {
                assert!(q.contains("supportsAllDrives=true"), "get missing supportsAllDrives: {q}");
                if q.contains("alt=media") {
                    if let Some(bytes) = store_bg.lock().unwrap().get("f-sd-1").cloned() {
                        return MockResp::bytes(200, bytes);
                    }
                    return MockResp::json(404, r#"{"error":{"message":"not found"}}"#);
                }
                return MockResp::json(200, r#"{"id":"f-sd-1","modifiedTime":"2026-12-20T10:00:00Z"}"#);
            }
            if req.method == "DELETE" && req.path() == "/drive/v3/files/f-sd-1" {
                assert!(q.contains("supportsAllDrives=true"), "delete missing supportsAllDrives: {q}");
                delete_403_bg.fetch_add(1, Ordering::SeqCst);
                return MockResp::json(
                    403,
                    r#"{"error":{"code":403,"message":"The user does not have sufficient permissions for this file.","errors":[{"reason":"insufficientFilePermissions"}]}}"#,
                );
            }
            if req.method == "PATCH" && req.path() == "/drive/v3/files/f-sd-1" {
                assert!(q.contains("supportsAllDrives=true"), "trash fallback missing supportsAllDrives: {q}");
                let body = String::from_utf8_lossy(&req.body);
                assert!(body.contains("\"trashed\":true"), "{body}");
                trashed_bg.lock().unwrap().insert("f-sd-1".into());
                return MockResp::json(200, r#"{"id":"f-sd-1","trashed":true}"#);
            }
            MockResp::json(404, r#"{"error":{"message":"unhandled"}}"#)
        });

        let secrets = seeded_secrets("gd-sd-crud", "tok-ok", "rt-1");
        let cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            drive_id: "0AShared1".into(),
            drive_name: "Team Notes".into(),
            remote_path: "OhMyNotes".into(),
            use_app_data: false,
            ..Default::default()
        };
        let client = GoogleDriveClient::new("gd-sd-crud", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));

        client.test_connection().unwrap();
        assert_eq!(client.resolved_root_folder_id().as_deref(), Some("sd-root-omn"));

        let e1 = client.put_object("notes.md", b"hello shared").unwrap();
        assert_eq!(e1.as_deref(), Some("etag-sd-1"));
        let e2 = client.put_object("notes.md", b"updated shared").unwrap();
        assert_eq!(e2.as_deref(), Some("etag-sd-2"));

        assert_eq!(client.get_object("notes.md").unwrap(), b"updated shared");
        assert_eq!(client.head_mtime("notes.md").unwrap(), parse_rfc3339_ms("2026-12-20T10:00:00Z"));

        let listed = client.list_objects().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].key, "notes.md");

        let big = vec![b'x'; SIMPLE_UPLOAD_LIMIT + 1024];
        let e_big = client.put_object("big.bin", &big).unwrap();
        assert_eq!(e_big.as_deref(), Some("etag-big"));
        assert_eq!(resumable_init_seen.load(Ordering::SeqCst), 1);

        client.delete_object("notes.md").unwrap();
        assert_eq!(delete_403_seen.load(Ordering::SeqCst), 1);
        assert!(trashed.lock().unwrap().contains("f-sd-1"));
        assert!(client.list_objects().unwrap().is_empty());
    }

    #[test]
    fn gdrive_shared_drive_root_without_subpath_and_insufficient_scope_hint() {
        let server = MockServer::start(|req| {
            if req.method == "GET" && req.path() == "/drive/v3/drives" {
                return MockResp::json(
                    403,
                    r#"{"error":{"code":403,"message":"Request had insufficient authentication scopes.","errors":[{"domain":"global","reason":"insufficientPermissions","message":"Insufficient Permission"}]}}"#,
                );
            }
            if req.method == "GET" && req.path() == "/drive/v3/about" {
                return MockResp::json(200, r#"{"user":{"emailAddress":"a@example.com"}}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/drives/0ADirectRoot" {
                return MockResp::json(200, r#"{"id":"0ADirectRoot","name":"Direct Root"}"#);
            }
            if req.method == "GET" && req.path() == "/drive/v3/files" {
                let q = req.query();
                let decoded_q = percent_decode(&q.replace('+', " "));
                assert!(decoded_q.contains("'0ADirectRoot' in parents"), "{decoded_q}");
                assert!(q.contains("corpora=drive"), "{q}");
                assert!(q.contains("driveId=0ADirectRoot"), "{q}");
                return MockResp::json(
                    200,
                    r#"{"files":[{"id":"f-root","name":"top.md","mimeType":"text/markdown","size":"5","md5Checksum":"m1","parents":["0ADirectRoot"]}]}"#,
                );
            }
            MockResp::json(404, r#"{"error":{"message":"unhandled"}}"#)
        });

        let secrets = seeded_secrets("gd-direct", "tok-ok", "rt-1");
        let cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            drive_id: "0ADirectRoot".into(),
            drive_name: "Direct Root".into(),
            remote_path: String::new(),
            ..Default::default()
        };
        let client = GoogleDriveClient::new("gd-direct", cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));

        let scope_err = client.list_shared_drives().unwrap_err();
        assert!(is_insufficient_scope_error(&scope_err), "{scope_err}");
        assert!(scope_err.contains("re-authorize"), "{scope_err}");

        client.test_connection().unwrap();
        assert_eq!(client.resolved_root_folder_id().as_deref(), Some("0ADirectRoot"));
        let objs = client.list_objects().unwrap();
        assert_eq!(objs.len(), 1);
        assert_eq!(objs[0].key, "top.md");
    }

    #[test]
    fn gdrive_list_objects_bfs_batches_subfolders_guards_cycles_and_keeps_appdata_single_scan() {
        let queries: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let queries_bg = queries.clone();

        let server = MockServer::start(move |req| {
            assert_eq!(req.method, "GET");
            assert_eq!(req.path(), "/drive/v3/files");
            let q = req.query();
            let decoded_q = percent_decode(&q.replace('+', " "));
            queries_bg.lock().unwrap().push(decoded_q.clone());

            if q.contains("spaces=appDataFolder") {
                assert!(!q.contains("supportsAllDrives"), "{q}");
                assert!(!decoded_q.contains("in parents"), "{decoded_q}");
                return MockResp::json(
                    200,
                    r#"{"files":[{"id":"ad-1","name":"secret.md","mimeType":"text/markdown","size":"3","md5Checksum":"ad1","parents":["appDataFolder"]}]}"#,
                );
            }

            assert!(q.contains("supportsAllDrives=true"), "{q}");
            assert!(q.contains("includeItemsFromAllDrives=true"), "{q}");
            assert!(q.contains("corpora=drive"), "{q}");
            assert!(q.contains("driveId=0ABfs"), "{q}");
            assert!(decoded_q.contains("in parents"), "{decoded_q}");

            if decoded_q.contains("'fld-root' in parents") {
                return MockResp::json(
                    200,
                    r#"{"files":[
                        {"id":"fld-a","name":"alpha","mimeType":"application/vnd.google-apps.folder","parents":["fld-root"]},
                        {"id":"fld-b","name":"beta","mimeType":"application/vnd.google-apps.folder","parents":["fld-root"]},
                        {"id":"f-top","name":"index.md","mimeType":"text/markdown","size":"4","md5Checksum":"m0","parents":["fld-root"]}
                    ]}"#,
                );
            }
            if decoded_q.contains("'fld-a' in parents") && decoded_q.contains("'fld-b' in parents") {
                return MockResp::json(
                    200,
                    r#"{"files":[
                        {"id":"fld-root","name":"cycle-back","mimeType":"application/vnd.google-apps.folder","parents":["fld-a"]},
                        {"id":"fld-deep","name":"deep","mimeType":"application/vnd.google-apps.folder","parents":["fld-a"]},
                        {"id":"f-a","name":"one.md","mimeType":"text/markdown","size":"6","md5Checksum":"m1","parents":["fld-a"]},
                        {"id":"f-b","name":"two.md","mimeType":"text/markdown","size":"7","md5Checksum":"m2","parents":["fld-b"]}
                    ]}"#,
                );
            }
            if decoded_q.contains("'fld-deep' in parents") {
                return MockResp::json(
                    200,
                    r#"{"files":[
                        {"id":"f-deep","name":"leaf.md","mimeType":"text/markdown","size":"8","md5Checksum":"m3","parents":["fld-deep"]}
                    ]}"#,
                );
            }
            MockResp::json(404, r#"{"error":{"message":"unexpected query"}}"#)
        });

        let secrets = seeded_secrets("gd-bfs", "tok-ok", "rt-1");
        let cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            drive_id: "0ABfs".into(),
            root_folder_id: "fld-root".into(),
            ..Default::default()
        };
        let client = GoogleDriveClient::new("gd-bfs", cfg, secrets.clone())
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));

        let objs = client.list_objects().unwrap();
        let keys: Vec<&str> = objs.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, vec!["alpha/deep/leaf.md", "alpha/one.md", "beta/two.md", "index.md"]);
        assert_eq!(queries.lock().unwrap().len(), 3);

        let app_cfg = GoogleDriveConfig {
            client_id: "cid".into(),
            use_app_data: true,
            ..Default::default()
        };
        let app_client = GoogleDriveClient::new("gd-bfs", app_cfg, secrets)
            .unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()));
        let app_objs = app_client.list_objects().unwrap();
        assert_eq!(app_objs.len(), 1);
        assert_eq!(app_objs[0].key, "secret.md");
    }
}
