use super::oauth::{OAuthAppConfig, OAuthProvider, TokenManager, send_authed};
use super::storage_sync::{
    DeltaChange, DeltaListing, GoogleDriveConfig, HttpPool, HttpResp, HttpStreamResp, PRECONDITION_FAILED_MARKER,
    RemoteBackend, RemoteDirListing, RemoteObject, SECRET_OAUTH_CLIENT_SECRET, SecretStore, encode_uri_segment,
    form_encode, format_rfc3339_ms, hex_lower, is_hex_len, is_weak_size_only_etag, md5_file, md5_hex, normalize_etag,
    parse_rfc3339_ms, percent_decode, should_skip_dir_with,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

const DEFAULT_API_BASE: &str = "https://www.googleapis.com";
const DEFAULT_UPLOAD_BASE: &str = "https://www.googleapis.com";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const GOOGLE_APPS_MIME_PREFIX: &str = "application/vnd.google-apps.";
const SIMPLE_UPLOAD_LIMIT: usize = 5 * 1024 * 1024;
const RESUMABLE_CHUNK_SIZE: usize = 4 * 1024 * 1024;
const PARENT_QUERY_BATCH_SIZE: usize = 20;
const JSON_CT: (&str, &str) = ("Content-Type", "application/json; charset=UTF-8");

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len()).filter(|h| h.eq_ignore_ascii_case(prefix)).map(|_| &s[prefix.len()..])
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    let (h, n) = (haystack.as_bytes(), needle.as_bytes());
    n.len() <= h.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

pub fn parse_drive_id_or_url(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.is_empty() { return None; }
    let rest = strip_prefix_ci(raw, "https://")
        .or_else(|| strip_prefix_ci(raw, "http://"))
        .or_else(|| (strip_prefix_ci(raw, "drive.google.com/").is_some() || strip_prefix_ci(raw, "docs.google.com/").is_some()).then_some(raw));
    let Some(rest) = rest else {
        return is_valid_drive_id(raw).then(|| raw.to_string());
    };
    let no_frag = rest.split_once('#').map_or(rest, |(a, _)| a);
    let (host_path, query) = no_frag.split_once('?').map_or((no_frag, None), |(a, q)| (a, Some(q)));
    let (host, path) = host_path.split_once('/').unwrap_or((host_path, ""));
    if !host.eq_ignore_ascii_case("drive.google.com") && !host.eq_ignore_ascii_case("docs.google.com") {
        return None;
    }
    let (mut prev2, mut prev) = ("", "");
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        if prev.eq_ignore_ascii_case("folders")
            || prev.eq_ignore_ascii_case("team-drives")
            || (prev2.eq_ignore_ascii_case("file") && prev.eq_ignore_ascii_case("d"))
        {
            let decoded = percent_decode(seg);
            return is_valid_drive_id(&decoded).then_some(decoded);
        }
        (prev2, prev) = (prev, seg);
    }
    query?.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if !k.eq_ignore_ascii_case("id") { return None; }
        let decoded = if v.contains('+') { percent_decode(&v.replace('+', " ")) } else { percent_decode(v) };
        let trimmed = decoded.trim();
        is_valid_drive_id(trimmed).then(|| trimmed.to_string())
    })
}

pub fn is_insufficient_scope_error(msg: &str) -> bool {
    ["insufficientpermissions", "insufficientscopes", "insufficient permission", "insufficient authentication scopes"]
        .iter()
        .any(|p| contains_ci(msg, p))
}

#[derive(Default)]
struct DriveCache {
    root_id: Option<String>,
    folder_ids: HashMap<String, String>,
    file_ids: HashMap<String, Vec<String>>,
    snapshot_active: bool,
    snapshot_root_id: Option<String>,
    snapshot_folders: BTreeMap<String, String>,
    snapshot_files: BTreeMap<String, String>,
}

#[derive(Clone)]
pub struct GoogleDriveClient {
    config: GoogleDriveConfig,
    tokens: TokenManager,
    http: HttpPool,
    api_base: String,
    upload_base: String,
    cache: Arc<Mutex<DriveCache>>,
    folder_create_lock: Arc<Mutex<()>>,
}

impl GoogleDriveClient {
    pub fn new(backend_id: impl Into<String>, config: GoogleDriveConfig, secrets: SecretStore) -> Result<Self, String> {
        config.validate()?;
        let id = backend_id.into();
        let app = OAuthAppConfig::for_google_drive(&config, secrets.get(&id, SECRET_OAUTH_CLIENT_SECRET)?);
        let root_id = config.use_app_data.then(|| "appDataFolder".to_string());
        Ok(Self {
            tokens: TokenManager::new(id, OAuthProvider::GoogleDrive, app, secrets),
            config,
            http: HttpPool::new(),
            api_base: DEFAULT_API_BASE.to_string(),
            upload_base: DEFAULT_UPLOAD_BASE.to_string(),
            cache: Arc::new(Mutex::new(DriveCache { root_id, ..Default::default() })),
            folder_create_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn with_base_urls(mut self, api_base: impl Into<String>, upload_base: impl Into<String>, token_endpoint: impl Into<String>) -> Self {
        self.api_base = api_base.into().trim_end_matches('/').to_string();
        self.upload_base = upload_base.into().trim_end_matches('/').to_string();
        self.tokens = self.tokens.with_token_endpoint(token_endpoint);
        self
    }

    pub fn config(&self) -> &GoogleDriveConfig { &self.config }
    pub fn token_manager(&self) -> &TokenManager { &self.tokens }
    pub fn resolved_root_folder_id(&self) -> Option<String> { self.cache().root_id.clone() }
    fn cache(&self) -> MutexGuard<'_, DriveCache> { self.cache.lock().unwrap_or_else(|e| e.into_inner()) }
    fn space(&self) -> &'static str { if self.config.use_app_data { "appDataFolder" } else { "drive" } }
    fn shared_drive_id(&self) -> Option<&str> { self.config.effective_drive_id() }

    fn append_drive_params<'a>(&'a self, params: &mut Vec<(&'a str, &'a str)>, for_list: bool) {
        if !self.config.use_app_data {
            params.push(("supportsAllDrives", "true"));
            if for_list {
                params.push(("includeItemsFromAllDrives", "true"));
                if let Some(did) = self.shared_drive_id() {
                    params.extend([("corpora", "drive"), ("driveId", did)]);
                }
            }
        }
    }

    fn build_url(base: &str, path: &str, params: &[(&str, &str)]) -> String {
        if params.is_empty() { format!("{base}{path}") } else { format!("{base}{path}?{}", form_encode(params)) }
    }

    fn file_url(&self, file_id: &str, extra: &[(&str, &str)]) -> String {
        let mut params = Vec::with_capacity(extra.len() + 1);
        params.extend_from_slice(extra);
        self.append_drive_params(&mut params, false);
        Self::build_url(&self.api_base, &format!("/drive/v3/files/{}", encode_uri_segment(file_id)), &params)
    }

    fn send(&self, method: &str, url: &str, extra: &[(&str, &str)], body: Option<&[u8]>, redirects: bool) -> Result<HttpResp, String> {
        debug_assert!(extra.len() <= 4);
        send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            let mut hdrs = [("", ""); 5];
            hdrs[0] = ("Authorization", auth.as_str());
            hdrs[1..=extra.len()].copy_from_slice(extra);
            let slice = &hdrs[..=extra.len()];
            if redirects { self.http.send(method, url, slice, body) } else { self.http.send_no_redirect(method, url, slice, body) }
        })
    }

    fn send_file(&self, method: &str, url: &str, extra: &[(&str, &str)], src_path: &Path, offset: u64, len: u64, redirects: bool) -> Result<HttpResp, String> {
        debug_assert!(extra.len() <= 4);
        send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            let mut hdrs = [("", ""); 5];
            hdrs[0] = ("Authorization", auth.as_str());
            hdrs[1..=extra.len()].copy_from_slice(extra);
            let slice = &hdrs[..=extra.len()];
            self.http.send_file(method, url, slice, src_path, offset, len, redirects)
        })
    }

    fn download_to_file(&self, method: &str, url: &str, extra: &[(&str, &str)], dest_path: &Path) -> Result<HttpStreamResp, String> {
        debug_assert!(extra.len() <= 4);
        send_authed(&self.tokens, |bearer| {
            let auth = format!("Bearer {bearer}");
            let mut hdrs = [("", ""); 5];
            hdrs[0] = ("Authorization", auth.as_str());
            hdrs[1..=extra.len()].copy_from_slice(extra);
            let slice = &hdrs[..=extra.len()];
            self.http.download_to_file(method, url, slice, true, dest_path)
        })
    }

    fn get_json<T: DeserializeOwned>(&self, path: &str, params: &[(&str, &str)], action: &str) -> Result<T, String> {
        let resp = self.send("GET", &Self::build_url(&self.api_base, path, params), &[], None, true)?;
        if resp.status != 200 {
            return Err(drive_error(action, resp.status, &resp.body));
        }
        serde_json::from_slice(&resp.body).map_err(|e| format!("parse {action} response: {e}"))
    }

    fn paginate<T: DeserializeOwned + Default>(&self, path: &str, base: &[(&str, &str)], action: &str) -> Result<Vec<T>, String> {
        let (mut out, mut page_token, mut seen) = (Vec::new(), None::<String>, HashSet::new());
        loop {
            let mut params = Vec::with_capacity(base.len() + 1);
            params.extend_from_slice(base);
            if let Some(ref tok) = page_token { params.push(("pageToken", tok.as_str())); }
            let page: ListPage<T> = self.get_json(path, &params, action)?;
            drop(params);
            out.extend(page.items);
            match page.next_page_token.filter(|t| !t.is_empty()) {
                Some(next) if seen.insert(next.clone()) => page_token = Some(next),
                _ => break,
            }
        }
        Ok(out)
    }

    pub fn list_shared_drives(&self) -> Result<Vec<SharedDriveInfo>, String> {
        let raw: Vec<SharedDriveInfo> = self.paginate(
            "/drive/v3/drives",
            &[("pageSize", "100"), ("fields", "nextPageToken,drives(id,name)")],
            "Google Drive list shared drives failed",
        )?;
        let mut drives: Vec<_> = raw
            .into_iter()
            .filter_map(|d| (!d.id.trim().is_empty()).then(|| SharedDriveInfo { id: d.id.trim().to_string(), name: d.name.trim().to_string() }))
            .collect();
        drives.sort_by(|a, b| cmp_name_id(&a.name, &a.id, &b.name, &b.id));
        Ok(drives)
    }

    pub fn list_child_folders(&self, parent_id: &str, drive_id: Option<&str>) -> Result<Vec<DriveFolderInfo>, String> {
        let clean_parent = parent_id.trim();
        if clean_parent.is_empty() { return Err("Google Drive parent folder ID must not be empty".to_string()); }
        let clean_drive = drive_id.map(str::trim).filter(|s| !s.is_empty());
        let q = format!("'{}' in parents and mimeType = '{FOLDER_MIME}' and trashed = false", escape_q(clean_parent));
        let mut params = vec![
            ("q", q.as_str()), ("spaces", "drive"), ("supportsAllDrives", "true"),
            ("includeItemsFromAllDrives", "true"), ("orderBy", "name"), ("pageSize", "100"),
            ("fields", "nextPageToken,files(id,name,driveId)"),
        ];
        if let Some(did) = clean_drive { params.extend([("corpora", "drive"), ("driveId", did)]); }
        let raw: Vec<DriveFile> = self.paginate("/drive/v3/files", &params, "Google Drive list folders failed")?;
        let mut folders: Vec<_> = raw
            .into_iter()
            .filter_map(|f| {
                let id = f.id.trim();
                (!id.is_empty() && !f.name.trim().is_empty()).then(|| DriveFolderInfo {
                    id: id.to_string(),
                    name: f.name,
                    drive_id: trim_nonempty(f.drive_id).or_else(|| clean_drive.map(str::to_string)),
                })
            })
            .collect();
        folders.sort_by(|a, b| cmp_name_id(&a.name, &a.id, &b.name, &b.id));
        Ok(folders)
    }

    fn create_folder_raw(&self, parent_id: &str, name: &str, fields: &str, force_all_drives: bool) -> Result<DriveFile, String> {
        let mut params = vec![("fields", fields)];
        if force_all_drives { params.push(("supportsAllDrives", "true")); } else { self.append_drive_params(&mut params, false); }
        let url = Self::build_url(&self.api_base, "/drive/v3/files", &params);
        let body = serde_json::to_vec(&serde_json::json!({ "name": name, "mimeType": FOLDER_MIME, "parents": [parent_id] }))
            .map_err(|e| format!("serialize Drive folder payload: {e}"))?;
        let resp = self.send("POST", &url, &[JSON_CT], Some(&body), true)?;
        if !(200..300).contains(&resp.status) {
            return Err(drive_error(&format!("Google Drive create folder '{name}' failed"), resp.status, &resp.body));
        }
        let created: DriveFile = serde_json::from_slice(&resp.body).map_err(|e| format!("parse Google Drive create folder response: {e}"))?;
        if created.id.trim().is_empty() { return Err(format!("Google Drive create folder '{name}' returned empty id")); }
        Ok(created)
    }

    pub fn create_child_folder(&self, parent_id: &str, name: &str) -> Result<DriveFolderInfo, String> {
        let (clean_parent, clean_name) = (parent_id.trim(), name.trim());
        if clean_parent.is_empty() { return Err("Google Drive parent folder ID must not be empty".to_string()); }
        if clean_name.is_empty() { return Err("Google Drive folder name must not be empty".to_string()); }
        if clean_name.contains(['/', '\\']) { return Err("Google Drive folder name must not contain path separators".to_string()); }
        if let Some(existing) = self.find_children(clean_parent, clean_name, true)?.into_iter().next() {
            return Ok(DriveFolderInfo {
                id: existing.id.trim().to_string(),
                name: if existing.name.trim().is_empty() { clean_name.to_string() } else { existing.name },
                drive_id: trim_nonempty(existing.drive_id),
            });
        }
        let created = self.create_folder_raw(clean_parent, clean_name, "id,name,driveId", true)?;
        Ok(DriveFolderInfo {
            id: created.id.trim().to_string(),
            name: if created.name.trim().is_empty() { clean_name.to_string() } else { created.name },
            drive_id: trim_nonempty(created.drive_id),
        })
    }

    fn fetch_shared_drive(&self, drive_id: &str) -> Result<Option<SharedDriveInfo>, String> {
        let url = Self::build_url(&self.api_base, &format!("/drive/v3/drives/{}", encode_uri_segment(drive_id)), &[("fields", "id,name")]);
        let resp = self.send("GET", &url, &[], None, true)?;
        if resp.status == 404 { return Ok(None); }
        if resp.status != 200 { return Err(drive_error("Google Drive Shared Drive check failed", resp.status, &resp.body)); }
        let d: SharedDriveInfo = serde_json::from_slice(&resp.body).map_err(|e| format!("parse Google Drive shared drive response: {e}"))?;
        Ok((!d.id.trim().is_empty()).then(|| SharedDriveInfo { id: d.id.trim().to_string(), name: d.name.trim().to_string() }))
    }

    fn fetch_folder_meta(&self, folder_id: &str, action: &str) -> Result<DriveFile, String> {
        let f: DriveFile = self.get_json(
            &format!("/drive/v3/files/{}", encode_uri_segment(folder_id)),
            &[("supportsAllDrives", "true"), ("fields", "id,name,mimeType,driveId,trashed")],
            action,
        )?;
        if f.trashed == Some(true) { return Err(format!("Google Drive folder '{}' is in trash", f.name)); }
        if f.mime_type != FOLDER_MIME { return Err(format!("Google Drive item '{}' is not a folder", f.name)); }
        Ok(f)
    }

    pub fn inspect_target(&self, id_or_url: &str) -> Result<DriveTargetInfo, String> {
        let id = parse_drive_id_or_url(id_or_url).ok_or_else(|| "Invalid Google Drive link or ID".to_string())?;
        let drive_err = match self.fetch_shared_drive(&id) {
            Ok(Some(sd)) => return Ok(DriveTargetInfo { kind: DriveTargetKind::SharedDrive, id: sd.id.clone(), name: sd.name.clone(), drive_id: Some(sd.id), drive_name: Some(sd.name) }),
            Ok(None) => None,
            Err(e) => Some(e),
        };
        let f = self.fetch_folder_meta(&id, "Google Drive inspect target failed").map_err(|e| {
            drive_err.filter(|de| is_insufficient_scope_error(de)).unwrap_or(e)
        })?;
        let file_id = if f.id.trim().is_empty() { id } else { f.id.trim().to_string() };
        let drive_id = trim_nonempty(f.drive_id);
        if drive_id.as_deref() == Some(file_id.as_str()) {
            return Ok(DriveTargetInfo { kind: DriveTargetKind::SharedDrive, id: file_id.clone(), name: f.name.clone(), drive_id: Some(file_id), drive_name: Some(f.name) });
        }
        let drive_name = drive_id.as_deref().and_then(|did| self.fetch_shared_drive(did).ok().flatten()).map(|sd| sd.name).filter(|s| !s.is_empty());
        Ok(DriveTargetInfo { kind: DriveTargetKind::Folder, id: file_id, name: f.name, drive_id, drive_name })
    }

    pub fn fetch_account_email(&self) -> Result<Option<String>, String> {
        let v: serde_json::Value = self.get_json("/drive/v3/about", &[("fields", "user(emailAddress,displayName)")], "Google Drive account check failed")?;
        Ok(v.pointer("/user/emailAddress").and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string))
    }

    pub fn test_connection(&self) -> Result<(), String> {
        let _ = self.fetch_account_email()?;
        if self.config.use_app_data {
            let _: ListPage<DriveFile> = self.get_json("/drive/v3/files", &[("spaces", "appDataFolder"), ("pageSize", "1"), ("fields", "files(id)")], "Google Drive appDataFolder check failed")?;
            return Ok(());
        }
        if let Some(root_folder_id) = self.config.effective_root_folder_id() {
            let _ = self.fetch_folder_meta(root_folder_id, "Google Drive folder check failed")?;
        } else if let Some(drive_id) = self.shared_drive_id() && self.fetch_shared_drive(drive_id)?.is_none() {
            return Err(format!("Google Drive Shared Drive '{drive_id}' not found (HTTP 404)"));
        }
        let _ = self.resolve_root_id(true)?;
        Ok(())
    }

    fn walk_folders(&self, mut cur_id: String, rel: &str, create: bool, cache_rel: bool) -> Result<Option<String>, String> {
        let clean = rel.trim_matches('/');
        if clean.is_empty() { return Ok(Some(cur_id)); }
        if cache_rel && let Some(id) = self.cache().folder_ids.get(clean).cloned() { return Ok(Some(id)); }
        let mut acc = String::with_capacity(if cache_rel { clean.len() } else { 0 });
        for seg in clean.split('/').filter(|s| !s.is_empty()) {
            if cache_rel {
                if !acc.is_empty() { acc.push('/'); }
                acc.push_str(seg);
                if let Some(cached) = self.cache().folder_ids.get(&acc).cloned() {
                    cur_id = cached;
                    continue;
                }
            }
            let next_id = match self.find_child(&cur_id, seg, true)? {
                Some(id) => id,
                None if create => self.create_folder_raw(&cur_id, seg, "id", false)?.id,
                None => return Ok(None),
            };
            if cache_rel { self.cache().folder_ids.insert(acc.clone(), next_id.clone()); }
            cur_id = next_id;
        }
        Ok(Some(cur_id))
    }

    fn resolve_root_id(&self, create: bool) -> Result<Option<String>, String> {
        if self.config.use_app_data { return Ok(Some("appDataFolder".to_string())); }
        if let Some(id) = self.cache().root_id.clone() { return Ok(Some(id)); }
        let start = self.config.effective_root_folder_id().or_else(|| self.shared_drive_id()).unwrap_or("root").to_string();
        let Some(resolved) = self.walk_folders(start, &self.config.normalized_remote_path(), create, false)? else {
            return Ok(None);
        };
        self.cache().root_id = Some(resolved.clone());
        Ok(Some(resolved))
    }

    fn find_children(&self, parent_id: &str, name: &str, is_folder: bool) -> Result<Vec<DriveFile>, String> {
        let op = if is_folder { "=" } else { "!=" };
        let q = format!("name = '{}' and '{}' in parents and mimeType {op} '{FOLDER_MIME}' and trashed = false", escape_q(name), escape_q(parent_id));
        let fields = if is_folder { "files(id,name,driveId,modifiedTime)" } else { "files(id,name,mimeType,modifiedTime)" };
        let mut params = vec![("q", q.as_str()), ("spaces", self.space()), ("pageSize", "100"), ("fields", fields)];
        self.append_drive_params(&mut params, true);
        let list: ListPage<DriveFile> = self.get_json("/drive/v3/files", &params, &format!("Google Drive find {} '{name}' failed", if is_folder { "folder" } else { "file" }))?;
        let mut matches: Vec<DriveFile> = list
            .items
            .into_iter()
            .filter(|f| f.name == name && !f.id.is_empty() && (is_folder || !f.mime_type.starts_with(GOOGLE_APPS_MIME_PREFIX)))
            .collect();
        matches.sort_by(|a, b| {
            let am = a.modified_time.as_deref().and_then(parse_rfc3339_ms).unwrap_or(0);
            let bm = b.modified_time.as_deref().and_then(parse_rfc3339_ms).unwrap_or(0);
            bm.cmp(&am).then_with(|| a.id.cmp(&b.id))
        });
        Ok(matches)
    }

    fn find_child(&self, parent_id: &str, name: &str, is_folder: bool) -> Result<Option<String>, String> {
        Ok(self.find_children(parent_id, name, is_folder)?.into_iter().next().map(|f| f.id))
    }

    fn resolve_folder_path(&self, rel_dir: &str, create: bool) -> Result<Option<String>, String> {
        let _guard = create.then(|| self.folder_create_lock.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(root_id) = self.resolve_root_id(create)? else { return Ok(None); };
        self.walk_folders(root_id, rel_dir, create, true)
    }

    fn resolve_file_ids(&self, clean_rel: &str, use_cache: bool) -> Result<Vec<String>, String> {
        if use_cache
            && let Some(ids) = self.cache().file_ids.get(clean_rel).cloned()
            && !ids.is_empty()
        {
            return Ok(ids);
        }
        let (parent_dir, name) = clean_rel.rsplit_once('/').unwrap_or(("", clean_rel));
        let Some(parent_id) = self.resolve_folder_path(parent_dir, false)? else { return Ok(Vec::new()); };
        let ids: Vec<String> = self.find_children(&parent_id, name, false)?.into_iter().map(|f| f.id).collect();
        if !ids.is_empty() {
            self.cache().file_ids.insert(clean_rel.to_string(), ids.clone());
        }
        Ok(ids)
    }

    fn resolve_file_id(&self, clean_rel: &str, use_cache: bool) -> Result<Option<String>, String> {
        Ok(self.resolve_file_ids(clean_rel, use_cache)?.into_iter().next())
    }

    fn fetch_files_by_query(&self, query: &str) -> Result<Vec<DriveFile>, String> {
        let mut params = vec![
            ("q", query), ("spaces", self.space()), ("pageSize", "1000"),
            ("fields", "nextPageToken,files(id,name,mimeType,size,modifiedTime,md5Checksum,headRevisionId,parents)"),
        ];
        self.append_drive_params(&mut params, true);
        self.paginate("/drive/v3/files", &params, "Google Drive list files failed")
    }

    pub fn list_objects(&self) -> Result<Vec<RemoteObject>, String> {
        let Some(root_id) = self.resolve_root_id(false)? else { return Ok(Vec::new()); };
        let all_files = if self.config.use_app_data {
            self.fetch_files_by_query("trashed = false")?
        } else {
            let (mut collected, mut seen_files) = (Vec::new(), HashSet::new());
            let mut visited = HashSet::from([root_id.clone()]);
            let mut queue = VecDeque::from([root_id.clone()]);
            let mut batch = Vec::with_capacity(PARENT_QUERY_BATCH_SIZE);
            let mut q = String::new();
            while !queue.is_empty() {
                batch.clear();
                while batch.len() < PARENT_QUERY_BATCH_SIZE {
                    let Some(pid) = queue.pop_front() else { break };
                    batch.push(pid);
                }
                q.clear();
                if batch.len() > 1 { q.push('('); }
                for (i, pid) in batch.iter().enumerate() {
                    if i > 0 { q.push_str(" or "); }
                    q.push('\'');
                    q.push_str(&escape_q(pid));
                    q.push_str("' in parents");
                }
                if batch.len() > 1 { q.push(')'); }
                q.push_str(" and trashed = false");
                for f in self.fetch_files_by_query(&q)? {
                    if f.id.is_empty() { continue; }
                    if f.mime_type == FOLDER_MIME && !f.name.is_empty() && visited.insert(f.id.clone()) {
                        queue.push_back(f.id.clone());
                    }
                    if seen_files.insert(f.id.clone()) { collected.push(f); }
                }
            }
            collected
        };

        let folders_by_id: HashMap<&str, (&str, &[String])> = all_files
            .iter()
            .filter(|f| f.mime_type == FOLDER_MIME && !f.id.is_empty() && !f.name.is_empty())
            .map(|f| (f.id.as_str(), (f.name.as_str(), f.parents.as_slice())))
            .collect();
        let mut memo: HashMap<&str, Option<String>> = HashMap::with_capacity(folders_by_id.len() + 1);
        memo.insert(root_id.as_str(), Some(String::new()));
        let mut visiting = HashSet::new();
        let mut new_folder_ids = HashMap::with_capacity(folders_by_id.len());
        for &id in folders_by_id.keys() {
            if let Some(rel) = resolve_dir_rel(id, &root_id, &folders_by_id, &mut memo, &mut visiting) && !rel.is_empty() {
                new_folder_ids.insert(rel, id.to_string());
            }
        }

        let mut by_key: HashMap<String, (RemoteObject, Vec<String>)> = HashMap::new();
        for f in &all_files {
            if f.id.is_empty() || f.name.is_empty() || f.mime_type.starts_with(GOOGLE_APPS_MIME_PREFIX) { continue; }
            let Some(dir) = f.parents.iter().find_map(|pid| memo.get(pid.as_str()).and_then(Option::as_deref)) else { continue; };
            let rel = if dir.is_empty() { f.name.clone() } else { format!("{dir}/{}", f.name) };
            let mtime_ms = f.modified_time.as_deref().and_then(parse_rfc3339_ms);
            let size = f.size.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let obj = RemoteObject { key: rel.clone(), etag: drive_etag(f, size), size, mtime_ms };
            match by_key.get_mut(&rel) {
                Some((cur, ids)) => {
                    if mtime_ms.unwrap_or(0) >= cur.mtime_ms.unwrap_or(0) {
                        *cur = obj;
                        if let Some(pos) = ids.iter().position(|id| id == &f.id) { ids.remove(pos); }
                        ids.insert(0, f.id.clone());
                    } else if !ids.contains(&f.id) {
                        ids.push(f.id.clone());
                    }
                }
                None => {
                    by_key.insert(rel, (obj, vec![f.id.clone()]));
                }
            }
        }

        let mut new_file_ids = HashMap::with_capacity(by_key.len());
        let mut objects = Vec::with_capacity(by_key.len());
        for (rel, (obj, fids)) in by_key {
            new_file_ids.insert(rel, fids);
            objects.push(obj);
        }
        objects.sort_by(|a, b| a.key.cmp(&b.key));
        let mut guard = self.cache();
        if guard.snapshot_active {
            guard.snapshot_root_id = Some(root_id.clone());
            guard.snapshot_folders.insert(root_id.clone(), String::new());
            for (rel_dir, fid) in &new_folder_ids {
                if !fid.is_empty() {
                    guard.snapshot_folders.insert(fid.clone(), rel_dir.clone());
                }
            }
            for (rel_path, ids) in &new_file_ids {
                if let Some(first) = ids.first() && !first.is_empty() {
                    guard.snapshot_files.insert(first.clone(), rel_path.clone());
                }
            }
        }
        (guard.folder_ids, guard.file_ids) = (new_folder_ids, new_file_ids);
        Ok(objects)
    }

    fn fetch_children_for_parents(&self, parent_ids: &[String]) -> Result<Vec<DriveFile>, String> {
        let mut out = Vec::new();
        let mut q = String::new();
        for batch in parent_ids.chunks(PARENT_QUERY_BATCH_SIZE) {
            q.clear();
            if batch.len() > 1 { q.push('('); }
            for (i, pid) in batch.iter().enumerate() {
                if i > 0 { q.push_str(" or "); }
                q.push('\'');
                q.push_str(&escape_q(pid));
                q.push_str("' in parents");
            }
            if batch.len() > 1 { q.push(')'); }
            q.push_str(" and trashed = false");
            out.extend(self.fetch_files_by_query(&q)?);
        }
        Ok(out)
    }

    fn clear_cache_for_reset(&self, clear_root: bool) {
        let mut c = self.cache();
        c.folder_ids.clear();
        c.file_ids.clear();
        if clear_root && !self.config.use_app_data {
            c.root_id = None;
        }
    }

    pub fn list_dirs_shallow(&self, rel_dirs: &[String]) -> Result<HashMap<String, RemoteDirListing>, String> {
        let mut out: HashMap<String, RemoteDirListing> = HashMap::with_capacity(rel_dirs.len());
        let mut id_to_dirs: HashMap<String, Vec<(String, String)>> = HashMap::new();
        let mut query_ids: Vec<String> = Vec::new();
        let mut queued_ids: HashSet<String> = HashSet::new();

        for orig in rel_dirs {
            let clean = orig.trim_matches('/').to_string();
            match self.resolve_folder_path(&clean, false)? {
                Some(dir_id) => {
                    if queued_ids.insert(dir_id.clone()) {
                        query_ids.push(dir_id.clone());
                    }
                    id_to_dirs.entry(dir_id).or_default().push((clean, orig.clone()));
                }
                None => {
                    out.insert(orig.clone(), RemoteDirListing { dir_exists: false, files: Vec::new(), subdirs: Vec::new() });
                }
            }
        }

        if query_ids.is_empty() {
            return Ok(out);
        }

        let mut dir_files: HashMap<String, HashMap<String, (RemoteObject, Vec<String>)>> = HashMap::new();
        let mut dir_subdirs: HashMap<String, HashMap<String, (String, u64)>> = HashMap::new();
        for dirs in id_to_dirs.values() {
            for (_, orig) in dirs {
                dir_files.entry(orig.clone()).or_default();
                dir_subdirs.entry(orig.clone()).or_default();
            }
        }

        for f in self.fetch_children_for_parents(&query_ids)? {
            if f.id.is_empty() || f.name.is_empty() { continue; }
            let mtime_ms = f.modified_time.as_deref().and_then(parse_rfc3339_ms);
            for pid in &f.parents {
                let Some(targets) = id_to_dirs.get(pid) else { continue };
                for (clean_dir, orig) in targets {
                    let rel = if clean_dir.is_empty() { f.name.clone() } else { format!("{clean_dir}/{}", f.name) };
                    if f.mime_type == FOLDER_MIME {
                        if should_skip_dir_with(&rel, true) { continue; }
                        let entry = dir_subdirs.entry(orig.clone()).or_default();
                        let ts = mtime_ms.unwrap_or(0);
                        match entry.get_mut(&rel) {
                            Some((cur_id, cur_ts)) => {
                                if ts > *cur_ts || (ts == *cur_ts && f.id < *cur_id) {
                                    *cur_id = f.id.clone();
                                    *cur_ts = ts;
                                }
                            }
                            None => {
                                entry.insert(rel, (f.id.clone(), ts));
                            }
                        }
                    } else if !f.mime_type.starts_with(GOOGLE_APPS_MIME_PREFIX) {
                        let size = f.size.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                        let obj = RemoteObject { key: rel.clone(), etag: drive_etag(&f, size), size, mtime_ms };
                        let files_map = dir_files.entry(orig.clone()).or_default();
                        match files_map.get_mut(&rel) {
                            Some((cur, ids)) => {
                                if mtime_ms.unwrap_or(0) >= cur.mtime_ms.unwrap_or(0) {
                                    *cur = obj;
                                    if let Some(pos) = ids.iter().position(|id| id == &f.id) { ids.remove(pos); }
                                    ids.insert(0, f.id.clone());
                                } else if !ids.contains(&f.id) {
                                    ids.push(f.id.clone());
                                }
                            }
                            None => {
                                files_map.insert(rel, (obj, vec![f.id.clone()]));
                            }
                        }
                    }
                }
            }
        }

        let mut guard = self.cache();
        let capture_snap = guard.snapshot_active;
        if capture_snap && guard.snapshot_root_id.is_none()
            && let Some(rid) = guard.root_id.clone().filter(|s| !s.is_empty())
        {
            guard.snapshot_folders.insert(rid.clone(), String::new());
            guard.snapshot_root_id = Some(rid);
        }
        for dirs in id_to_dirs.values() {
            for (clean_dir, orig) in dirs {
                guard.file_ids.retain(|k, _| {
                    let parent = k.rsplit_once('/').map_or("", |(p, _)| p);
                    parent != clean_dir.as_str()
                });
                let mut files: Vec<RemoteObject> = Vec::new();
                if let Some(fmap) = dir_files.remove(orig) {
                    for (rel, (obj, fids)) in fmap {
                        if capture_snap && let Some(first) = fids.first() && !first.is_empty() {
                            guard.snapshot_files.insert(first.clone(), rel.clone());
                        }
                        guard.file_ids.insert(rel, fids);
                        files.push(obj);
                    }
                }
                files.sort_by(|a, b| a.key.cmp(&b.key));
                let mut subdirs: Vec<String> = Vec::new();
                if let Some(smap) = dir_subdirs.remove(orig) {
                    for (rel, (fid, _)) in smap {
                        if capture_snap && !fid.is_empty() {
                            guard.snapshot_folders.insert(fid.clone(), rel.clone());
                        }
                        guard.folder_ids.insert(rel.clone(), fid);
                        subdirs.push(rel);
                    }
                }
                subdirs.sort();
                out.insert(orig.clone(), RemoteDirListing { dir_exists: true, files, subdirs });
            }
        }
        Ok(out)
    }

    pub fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let clean = require_clean_rel(rel_path)?;
        let Some(file_id) = self.resolve_file_id(clean, true)? else {
            return Err(format!("Google Drive download '{clean}' failed (HTTP 404): file not found"));
        };
        let resp = self.send("GET", &self.file_url(&file_id, &[("alt", "media")]), &[], None, true)?;
        if resp.status == 200 { return Ok(resp.body); }
        if resp.status == 404 {
            self.cache().file_ids.remove(clean);
            if let Some(fresh_id) = self.resolve_file_id(clean, false)? && fresh_id != file_id {
                let retry = self.send("GET", &self.file_url(&fresh_id, &[("alt", "media")]), &[], None, true)?;
                return if retry.status == 200 { Ok(retry.body) } else { Err(drive_error(&format!("Google Drive download '{clean}' failed"), retry.status, &retry.body)) };
            }
        }
        Err(drive_error(&format!("Google Drive download '{clean}' failed"), resp.status, &resp.body))
    }

    pub fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        let clean = require_clean_rel(rel_path)?;
        let Some(file_id) = self.resolve_file_id(clean, true)? else {
            return Err(format!("Google Drive download '{clean}' failed (HTTP 404): file not found"));
        };
        let resp = self.download_to_file("GET", &self.file_url(&file_id, &[("alt", "media")]), &[], dest_path)?;
        if resp.status == 200 { return Ok(resp.bytes_written); }
        if resp.status == 404 {
            self.cache().file_ids.remove(clean);
            if let Some(fresh_id) = self.resolve_file_id(clean, false)? && fresh_id != file_id {
                let retry = self.download_to_file("GET", &self.file_url(&fresh_id, &[("alt", "media")]), &[], dest_path)?;
                return if retry.status == 200 {
                    Ok(retry.bytes_written)
                } else {
                    Err(drive_error(&format!("Google Drive download '{clean}' failed"), retry.status, &retry.error_body))
                };
            }
        }
        Err(drive_error(&format!("Google Drive download '{clean}' failed"), resp.status, &resp.error_body))
    }

    pub fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> {
        self.put_object_with_mtime(rel_path, bytes, None)
    }

    pub fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let clean = require_clean_rel(rel_path)?;
        let total_len = std::fs::metadata(src_path)
            .map_err(|e| format!("stat upload file {}: {e}", src_path.display()))?
            .len();
        if total_len <= SIMPLE_UPLOAD_LIMIT as u64 {
            let bytes = std::fs::read(src_path)
                .map_err(|e| format!("read upload file {}: {e}", src_path.display()))?;
            return self.put_object_with_mtime(clean, &bytes, mtime_ms);
        }
        let (parent_dir, name) = clean.rsplit_once('/').unwrap_or(("", clean));
        let parent_id = self.resolve_folder_path(parent_dir, true)?.ok_or_else(|| "Google Drive root folder could not be resolved".to_string())?;
        let cached_id = self.cache().file_ids.get(clean).and_then(|v| v.first()).cloned();
        let existing_id = match cached_id {
            Some(id) => Some(id),
            None => {
                let ids: Vec<String> = self.find_children(&parent_id, name, false)?.into_iter().map(|f| f.id).collect();
                let first = ids.first().cloned();
                if !ids.is_empty() {
                    self.cache().file_ids.insert(clean.to_string(), ids);
                }
                first
            }
        };
        let uploaded = match existing_id {
            Some(ref fid) => match self.upload_file_resumable(Some(fid), &parent_id, name, src_path, total_len, mtime_ms) {
                Ok(f) => f,
                Err(UploadErr::NotFound) => {
                    self.cache().file_ids.remove(clean);
                    let fresh_ids: Vec<String> = self
                        .find_children(&parent_id, name, false)?
                        .into_iter()
                        .map(|f| f.id)
                        .filter(|id| id != fid)
                        .collect();
                    let next_id = fresh_ids.first().cloned();
                    if !fresh_ids.is_empty() {
                        self.cache().file_ids.insert(clean.to_string(), fresh_ids);
                    }
                    self.upload_file_resumable(next_id.as_deref(), &parent_id, name, src_path, total_len, mtime_ms)
                        .map_err(UploadErr::into_string)?
                }
                Err(e) => return Err(e.into_string()),
            },
            None => self.upload_file_resumable(None, &parent_id, name, src_path, total_len, mtime_ms).map_err(UploadErr::into_string)?,
        };
        if let Some(ref md5) = uploaded.md5_checksum {
            let norm = normalize_etag(md5);
            if is_hex_len(&norm, 32) {
                let (expected, _, _) = md5_file(src_path)
                    .map_err(|e| format!("hash upload file {}: {e}", src_path.display()))?;
                if !norm.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "Google Drive upload '{clean}' integrity check failed: remote MD5 {norm} != expected {expected}"
                    ));
                }
            }
        }
        if let Some(sz) = uploaded.size.as_deref().and_then(|s| s.trim().parse::<u64>().ok())
            && sz != total_len
        {
            return Err(format!(
                "Google Drive upload '{clean}' integrity check failed: remote size {sz} != expected {total_len}"
            ));
        }
        if !uploaded.id.is_empty() {
            let mut guard = self.cache();
            let entry = guard.file_ids.entry(clean.to_string()).or_default();
            if let Some(pos) = entry.iter().position(|id| id == &uploaded.id) {
                entry.remove(pos);
            }
            entry.insert(0, uploaded.id.clone());
        }
        Ok(drive_etag_opt(&uploaded))
    }

    fn upload_file_resumable(
        &self,
        existing_id: Option<&str>,
        parent_id: &str,
        name: &str,
        src_path: &Path,
        total_len: u64,
        mtime_ms: Option<u64>,
    ) -> Result<DriveFile, UploadErr> {
        let mut meta = serde_json::Map::with_capacity(3);
        meta.insert("name".into(), serde_json::Value::String(name.into()));
        if existing_id.is_none() { meta.insert("parents".into(), serde_json::json!([parent_id])); }
        if let Some(ms) = mtime_ms { meta.insert("modifiedTime".into(), serde_json::Value::String(format_rfc3339_ms(ms))); }
        let meta_json = serde_json::to_string(&serde_json::Value::Object(meta))
            .map_err(|e| UploadErr::Other(format!("serialize Google Drive metadata: {e}")))?;

        let (method, init_url) = self.upload_target(existing_id, "resumable");
        let total_str = total_len.to_string();
        let init_resp = self.send(
            method,
            &init_url,
            &[JSON_CT, ("X-Upload-Content-Type", "application/octet-stream"), ("X-Upload-Content-Length", total_str.as_str())],
            Some(meta_json.as_bytes()),
            true,
        ).map_err(UploadErr::Other)?;
        if init_resp.status == 404 && existing_id.is_some() { return Err(UploadErr::NotFound); }
        if !(200..300).contains(&init_resp.status) {
            return Err(UploadErr::Other(drive_error(&format!("Google Drive start resumable upload '{name}' failed"), init_resp.status, &init_resp.body)));
        }
        let session_uri = init_resp.header("location").map(str::trim).filter(|s| !s.is_empty())
            .ok_or_else(|| UploadErr::Other("Google Drive resumable upload missing Location header".to_string()))?.to_string();

        let chunk_sz = RESUMABLE_CHUNK_SIZE as u64;
        let mut offset = 0u64;
        while offset < total_len {
            let end_excl = (offset + chunk_sz).min(total_len);
            let chunk_len = end_excl - offset;
            let range = format!("bytes {offset}-{}/{total_len}", end_excl - 1);
            let resp = self.send_file(
                "PUT",
                &session_uri,
                &[("Content-Type", "application/octet-stream"), ("Content-Range", range.as_str())],
                src_path,
                offset,
                chunk_len,
                false,
            ).map_err(UploadErr::Other)?;
            if resp.status == 308 && end_excl < total_len { offset = end_excl; continue; }
            return parse_upload_resp(&resp, false, &format!("Google Drive resumable chunk upload '{name}' failed"));
        }
        Err(UploadErr::Other(format!("Google Drive resumable upload '{name}' ended without confirmation")))
    }

    pub fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        let clean = require_clean_rel(rel_path)?;
        let (parent_dir, name) = clean.rsplit_once('/').unwrap_or(("", clean));
        let parent_id = self.resolve_folder_path(parent_dir, true)?.ok_or_else(|| "Google Drive root folder could not be resolved".to_string())?;
        let cached_id = self.cache().file_ids.get(clean).and_then(|v| v.first()).cloned();
        let existing_id = match cached_id {
            Some(id) => Some(id),
            None => {
                let ids: Vec<String> = self.find_children(&parent_id, name, false)?.into_iter().map(|f| f.id).collect();
                let first = ids.first().cloned();
                if !ids.is_empty() {
                    self.cache().file_ids.insert(clean.to_string(), ids);
                }
                first
            }
        };
        let uploaded = match existing_id {
            Some(ref fid) => match self.upload_bytes(Some(fid), &parent_id, name, bytes, mtime_ms) {
                Ok(f) => f,
                Err(UploadErr::NotFound) => {
                    self.cache().file_ids.remove(clean);
                    let fresh_ids: Vec<String> = self
                        .find_children(&parent_id, name, false)?
                        .into_iter()
                        .map(|f| f.id)
                        .filter(|id| id != fid)
                        .collect();
                    let next_id = fresh_ids.first().cloned();
                    if !fresh_ids.is_empty() {
                        self.cache().file_ids.insert(clean.to_string(), fresh_ids);
                    }
                    self.upload_bytes(next_id.as_deref(), &parent_id, name, bytes, mtime_ms).map_err(UploadErr::into_string)?
                }
                Err(e) => return Err(e.into_string()),
            },
            None => self.upload_bytes(None, &parent_id, name, bytes, mtime_ms).map_err(UploadErr::into_string)?,
        };
        if let Some(ref md5) = uploaded.md5_checksum {
            let norm = normalize_etag(md5);
            if is_hex_len(&norm, 32) {
                let expected = md5_hex(bytes);
                if !norm.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "Google Drive upload '{clean}' integrity check failed: remote MD5 {norm} != expected {expected}"
                    ));
                }
            }
        }
        if let Some(sz) = uploaded.size.as_deref().and_then(|s| s.trim().parse::<u64>().ok())
            && sz != bytes.len() as u64
        {
            return Err(format!(
                "Google Drive upload '{clean}' integrity check failed: remote size {sz} != expected {}",
                bytes.len()
            ));
        }
        if !uploaded.id.is_empty() {
            let mut guard = self.cache();
            let entry = guard.file_ids.entry(clean.to_string()).or_default();
            if let Some(pos) = entry.iter().position(|id| id == &uploaded.id) {
                entry.remove(pos);
            }
            entry.insert(0, uploaded.id.clone());
        }
        Ok(drive_etag_opt(&uploaded))
    }

    fn upload_target(&self, existing_id: Option<&str>, upload_type: &'static str) -> (&'static str, String) {
        let mut params = vec![("uploadType", upload_type), ("fields", "id,size,md5Checksum,headRevisionId,modifiedTime")];
        self.append_drive_params(&mut params, false);
        match existing_id {
            Some(fid) => ("PATCH", Self::build_url(&self.upload_base, &format!("/upload/drive/v3/files/{}", encode_uri_segment(fid)), &params)),
            None => ("POST", Self::build_url(&self.upload_base, "/upload/drive/v3/files", &params)),
        }
    }

    fn upload_bytes(&self, existing_id: Option<&str>, parent_id: &str, name: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<DriveFile, UploadErr> {
        let mut meta = serde_json::Map::with_capacity(3);
        meta.insert("name".into(), serde_json::Value::String(name.into()));
        if existing_id.is_none() { meta.insert("parents".into(), serde_json::json!([parent_id])); }
        if let Some(ms) = mtime_ms { meta.insert("modifiedTime".into(), serde_json::Value::String(format_rfc3339_ms(ms))); }
        let meta_json = serde_json::to_string(&serde_json::Value::Object(meta))
            .map_err(|e| UploadErr::Other(format!("serialize Google Drive metadata: {e}")))?;

        if bytes.len() <= SIMPLE_UPLOAD_LIMIT {
            let (method, url) = self.upload_target(existing_id, "multipart");
            let boundary = make_boundary();
            let ct = format!("multipart/related; boundary={boundary}");
            let mut body = Vec::with_capacity(meta_json.len() + bytes.len() + 192);
            let _ = write!(body, "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta_json}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n");
            body.extend_from_slice(bytes);
            let _ = write!(body, "\r\n--{boundary}--");
            let resp = self.send(method, &url, &[("Content-Type", ct.as_str())], Some(&body), true).map_err(UploadErr::Other)?;
            return parse_upload_resp(&resp, existing_id.is_some(), &format!("Google Drive upload '{name}' failed"));
        }

        let (method, init_url) = self.upload_target(existing_id, "resumable");
        let (total_len, total_str) = (bytes.len(), bytes.len().to_string());
        let init_resp = self.send(
            method,
            &init_url,
            &[JSON_CT, ("X-Upload-Content-Type", "application/octet-stream"), ("X-Upload-Content-Length", total_str.as_str())],
            Some(meta_json.as_bytes()),
            true,
        ).map_err(UploadErr::Other)?;
        if init_resp.status == 404 && existing_id.is_some() { return Err(UploadErr::NotFound); }
        if !(200..300).contains(&init_resp.status) {
            return Err(UploadErr::Other(drive_error(&format!("Google Drive start resumable upload '{name}' failed"), init_resp.status, &init_resp.body)));
        }
        let session_uri = init_resp.header("location").map(str::trim).filter(|s| !s.is_empty())
            .ok_or_else(|| UploadErr::Other("Google Drive resumable upload missing Location header".to_string()))?.to_string();

        let mut offset = 0usize;
        while offset < total_len {
            let end_excl = (offset + RESUMABLE_CHUNK_SIZE).min(total_len);
            let range = format!("bytes {offset}-{}/{total_len}", end_excl - 1);
            let resp = self.send(
                "PUT", &session_uri, &[("Content-Type", "application/octet-stream"), ("Content-Range", range.as_str())], Some(&bytes[offset..end_excl]), false,
            ).map_err(UploadErr::Other)?;
            if resp.status == 308 && end_excl < total_len { offset = end_excl; continue; }
            return parse_upload_resp(&resp, false, &format!("Google Drive resumable chunk upload '{name}' failed"));
        }
        Err(UploadErr::Other(format!("Google Drive resumable upload '{name}' ended without confirmation")))
    }

    pub fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> {
        let clean = require_clean_rel(rel_path)?;
        let Some(file_id) = self.resolve_file_id(clean, true)? else { return Ok(None); };
        let resp = self.send("GET", &self.file_url(&file_id, &[("fields", "modifiedTime")]), &[], None, true)?;
        if resp.status == 404 { self.cache().file_ids.remove(clean); return Ok(None); }
        if !(200..300).contains(&resp.status) {
            return Err(drive_error(&format!("Google Drive metadata '{clean}' failed"), resp.status, &resp.body));
        }
        let f: DriveFile = serde_json::from_slice(&resp.body).map_err(|e| format!("parse Google Drive metadata response: {e}"))?;
        Ok(f.modified_time.as_deref().and_then(parse_rfc3339_ms))
    }

    fn delete_file_id(&self, clean: &str, file_id: &str) -> Result<(), String> {
        let url = self.file_url(file_id, &[]);
        let resp = self.send("DELETE", &url, &[], None, true)?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            return Ok(());
        }
        if resp.status == 403 && !self.config.use_app_data {
            let trash = self.send("PATCH", &url, &[JSON_CT], Some(br#"{"trashed":true}"#), true)?;
            if (200..300).contains(&trash.status) || trash.status == 404 {
                return Ok(());
            }
            return Err(drive_error(&format!("Google Drive delete '{clean}' (trash fallback) failed"), trash.status, &trash.body));
        }
        Err(drive_error(&format!("Google Drive delete '{clean}' failed"), resp.status, &resp.body))
    }

    fn verify_remote_etag(&self, clean: &str, expected_etag: &str) -> Result<bool, String> {
        let exp = normalize_etag(expected_etag);
        if exp.is_empty() || is_weak_size_only_etag(&exp) {
            return Ok(true);
        }
        let Some(fid) = self.resolve_file_id(clean, true)? else {
            return Ok(false);
        };
        let url = self.file_url(&fid, &[("fields", "id,size,md5Checksum,headRevisionId,trashed")]);
        let resp = self.send("GET", &url, &[], None, true)?;
        if resp.status == 404 {
            self.cache().file_ids.remove(clean);
            return Ok(false);
        }
        if !(200..300).contains(&resp.status) {
            return Err(drive_error(&format!("Google Drive metadata '{clean}' failed"), resp.status, &resp.body));
        }
        let f: DriveFile = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive metadata response: {e}"))?;
        if f.trashed == Some(true) {
            self.cache().file_ids.remove(clean);
            return Ok(false);
        }
        let size = f.size.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let cur = drive_etag(&f, size);
        if !cur.is_empty() && !is_weak_size_only_etag(&cur) && !cur.eq_ignore_ascii_case(&exp) {
            return Err(format!(
                "{PRECONDITION_FAILED_MARKER} Google Drive '{clean}' modified concurrently (expected {exp}, found {cur})"
            ));
        }
        Ok(true)
    }

    pub fn put_object_with_mtime_if_match(
        &self,
        rel_path: &str,
        bytes: &[u8],
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        let clean = require_clean_rel(rel_path)?;
        if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            let _ = self.verify_remote_etag(clean, exp)?;
        }
        self.put_object_with_mtime(clean, bytes, mtime_ms)
    }

    pub fn put_object_from_file_if_match(
        &self,
        rel_path: &str,
        src_path: &Path,
        mtime_ms: Option<u64>,
        expected_etag: Option<&str>,
    ) -> Result<Option<String>, String> {
        let clean = require_clean_rel(rel_path)?;
        if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e)) {
            let _ = self.verify_remote_etag(clean, exp)?;
        }
        self.put_object_from_file(clean, src_path, mtime_ms)
    }

    pub fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        let clean = require_clean_rel(rel_path)?;
        if let Some(exp) = expected_etag.filter(|e| !e.is_empty() && !is_weak_size_only_etag(e))
            && !self.verify_remote_etag(clean, exp)?
        {
            return Ok(());
        }
        self.delete_object(clean)
    }

    pub fn begin_delta_snapshot(&self) -> Result<Option<String>, String> {
        {
            let mut c = self.cache();
            c.snapshot_active = true;
            c.snapshot_root_id = None;
            c.snapshot_folders.clear();
            c.snapshot_files.clear();
        }
        let mut params: Vec<(&str, &str)> = Vec::new();
        if !self.config.use_app_data {
            params.push(("supportsAllDrives", "true"));
            if let Some(did) = self.shared_drive_id() {
                params.push(("driveId", did));
            }
        }
        let resp = self.send(
            "GET",
            &Self::build_url(&self.api_base, "/drive/v3/changes/startPageToken", &params),
            &[],
            None,
            true,
        )?;
        if matches!(resp.status, 403 | 404 | 405 | 501) {
            self.cache().snapshot_active = false;
            return Ok(None);
        }
        if resp.status != 200 {
            self.cache().snapshot_active = false;
            return Err(drive_error("Google Drive changes startPageToken failed", resp.status, &resp.body));
        }
        let parsed: StartPageTokenResp = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("parse Google Drive startPageToken response: {e}"))?;
        let tok = parsed.start_page_token.trim().to_string();
        if tok.is_empty() {
            self.cache().snapshot_active = false;
            return Ok(None);
        }
        Ok(Some(tok))
    }

    pub fn finish_delta_snapshot(&self, token: &str) -> Result<Option<String>, String> {
        let mut cache = self.cache();
        let was_active = cache.snapshot_active;
        cache.snapshot_active = false;
        if token.trim().is_empty() {
            return Ok(None);
        }
        let (root_id, folders, files) = if was_active {
            let Some(rid) = cache.snapshot_root_id.take().or_else(|| cache.root_id.clone()).filter(|s| !s.is_empty()) else {
                cache.snapshot_folders.clear();
                cache.snapshot_files.clear();
                return Ok(None);
            };
            let mut folders = std::mem::take(&mut cache.snapshot_folders);
            folders.insert(rid.clone(), String::new());
            let files = std::mem::take(&mut cache.snapshot_files);
            (rid, folders, files)
        } else {
            let Some(rid) = cache.root_id.clone().filter(|s| !s.is_empty()) else {
                return Ok(None);
            };
            let mut folders: BTreeMap<String, String> = BTreeMap::new();
            folders.insert(rid.clone(), String::new());
            for (rel_dir, fid) in &cache.folder_ids {
                if !fid.is_empty() {
                    folders.insert(fid.clone(), rel_dir.clone());
                }
            }
            let mut files: BTreeMap<String, String> = BTreeMap::new();
            for (rel_path, ids) in &cache.file_ids {
                if let Some(first) = ids.first() && !first.is_empty() {
                    files.insert(first.clone(), rel_path.clone());
                }
            }
            (rid, folders, files)
        };
        drop(cache);
        let cur = GDriveDeltaCursor {
            v: 1,
            page_token: token.to_string(),
            root_id,
            folders,
            files,
        };
        serde_json::to_string(&cur)
            .map(Some)
            .map_err(|e| format!("serialize Google Drive delta cursor: {e}"))
    }

    pub fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        let Some(raw) = cursor else {
            return Ok(DeltaListing::Unsupported);
        };
        let mut state: GDriveDeltaCursor = match serde_json::from_str::<GDriveDeltaCursor>(raw) {
            Ok(s) if s.v == 1 && !s.page_token.is_empty() && !s.root_id.is_empty() => s,
            _ => {
                self.clear_cache_for_reset(true);
                return Ok(DeltaListing::Reset);
            }
        };
        state.folders.entry(state.root_id.clone()).or_default();

        let mut token = state.page_token.clone();
        let mut seen_tokens = HashSet::new();
        let mut all_changes: Vec<DriveChangeItem> = Vec::new();
        let mut new_start_token: Option<String> = None;

        loop {
            let mut params = vec![
                ("pageToken", token.as_str()),
                ("spaces", self.space()),
                ("includeRemoved", "true"),
                ("pageSize", "1000"),
                ("fields", "nextPageToken,newStartPageToken,changes(fileId,removed,file(id,name,mimeType,size,modifiedTime,md5Checksum,headRevisionId,parents,trashed))"),
            ];
            if !self.config.use_app_data {
                params.push(("supportsAllDrives", "true"));
                params.push(("includeItemsFromAllDrives", "true"));
                if let Some(did) = self.shared_drive_id() {
                    params.push(("driveId", did));
                }
            }
            let url = Self::build_url(&self.api_base, "/drive/v3/changes", &params);
            let resp = self.send("GET", &url, &[], None, true)?;
            if matches!(resp.status, 404 | 410) {
                self.clear_cache_for_reset(true);
                return Ok(DeltaListing::Reset);
            }
            if resp.status != 200 {
                return Err(drive_error("Google Drive changes list failed", resp.status, &resp.body));
            }
            let page: DriveChangesPage = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("parse Google Drive changes response: {e}"))?;
            all_changes.extend(page.changes);
            if let Some(nst) = page.new_start_token.filter(|s| !s.is_empty()) {
                new_start_token = Some(nst);
            }
            match page.next_page_token.filter(|s| !s.is_empty()) {
                Some(next) if seen_tokens.insert(next.clone()) => token = next,
                _ => break,
            }
        }

        let Some(next_token) = new_start_token else {
            self.clear_cache_for_reset(false);
            return Ok(DeltaListing::Reset);
        };
        state.page_token = next_token;

        let mut last_idx_by_id: HashMap<String, usize> = HashMap::with_capacity(all_changes.len());
        for (idx, ch) in all_changes.iter().enumerate() {
            let fid = if !ch.file_id.is_empty() {
                ch.file_id.as_str()
            } else {
                ch.file.as_ref().map(|f| f.id.as_str()).unwrap_or("")
            };
            if !fid.is_empty() {
                last_idx_by_id.insert(fid.to_string(), idx);
            }
        }

        let mut delete_changes: Vec<DeltaChange> = Vec::new();
        let mut upsert_changes: Vec<DeltaChange> = Vec::new();
        let mut removed_dirs: Vec<String> = Vec::new();
        let mut removed_file_links: Vec<(String, String)> = Vec::new();
        let mut removed_ids: HashSet<String> = HashSet::new();
        let mut pending_folders: Vec<DriveFile> = Vec::new();
        let mut pending_files: Vec<DriveFile> = Vec::new();

        for (idx, ch) in all_changes.into_iter().enumerate() {
            let fid = if !ch.file_id.is_empty() {
                ch.file_id.clone()
            } else {
                ch.file.as_ref().map(|f| f.id.clone()).unwrap_or_default()
            };
            if fid.is_empty() || last_idx_by_id.get(&fid).copied() != Some(idx) {
                continue;
            }
            let is_removed = ch.removed || ch.file.as_ref().is_none_or(|f| f.trashed == Some(true));
            if is_removed {
                if fid == state.root_id {
                    self.clear_cache_for_reset(true);
                    return Ok(DeltaListing::Reset);
                }
                removed_ids.insert(fid.clone());
                if let Some(old_rel) = state.files.remove(&fid) {
                    removed_file_links.push((old_rel.clone(), fid.clone()));
                    delete_changes.push(DeltaChange::Delete(old_rel));
                }
                if let Some(old_dir) = state.folders.remove(&fid) {
                    if old_dir.is_empty() || state.folders.values().any(|v| v == &old_dir) {
                        self.clear_cache_for_reset(false);
                        return Ok(DeltaListing::Reset);
                    }
                    let pref = format!("{old_dir}/");
                    state.files.retain(|_, v| !v.starts_with(&pref));
                    state.folders.retain(|_, v| !v.starts_with(&pref));
                    removed_dirs.push(old_dir);
                    delete_changes.push(DeltaChange::DeletePrefix(pref));
                }
                continue;
            }
            if let Some(mut f) = ch.file {
                if f.id.is_empty() {
                    f.id = fid;
                }
                if f.mime_type == FOLDER_MIME {
                    if f.id != state.root_id {
                        pending_folders.push(f);
                    }
                } else if !f.mime_type.starts_with(GOOGLE_APPS_MIME_PREFIX) {
                    pending_files.push(f);
                }
            }
        }

        let mut newly_entered: Vec<(String, String)> = Vec::new();
        let mut visited_entered_ids: HashSet<String> = HashSet::from([state.root_id.clone()]);
        let mut entered_folder_ids: HashSet<String> = HashSet::new();
        let mut entered_file_ids: HashSet<String> = HashSet::new();
        let mut updated_folder_ids: Vec<(String, String)> = Vec::new();
        let mut bfs_discovered_files: HashMap<String, (RemoteObject, Vec<String>)> = HashMap::new();
        let pending_file_ids: HashSet<String> = pending_files
            .iter()
            .filter(|f| !f.id.is_empty())
            .map(|f| f.id.clone())
            .collect();

        loop {
            loop {
                let mut progress = false;
                let mut still_pending = Vec::new();
                for f in pending_folders {
                    if f.id.is_empty() || f.name.is_empty() {
                        continue;
                    }
                    let parent_dir = f.parents.iter().find_map(|pid| state.folders.get(pid).cloned());
                    match parent_dir {
                        Some(pdir) => {
                            let new_dir = if pdir.is_empty() { f.name.clone() } else { format!("{pdir}/{}", f.name) };
                            if let Some(prev_dir) = state.folders.get(&f.id) {
                                if prev_dir != &new_dir {
                                    self.clear_cache_for_reset(false);
                                    return Ok(DeltaListing::Reset);
                                }
                            } else {
                                if should_skip_dir_with(&new_dir, true) {
                                    progress = true;
                                    continue;
                                }
                                if visited_entered_ids.insert(f.id.clone()) {
                                    newly_entered.push((f.id.clone(), new_dir.clone()));
                                }
                                entered_folder_ids.insert(f.id.clone());
                            }
                            state.folders.insert(f.id.clone(), new_dir.clone());
                            updated_folder_ids.push((new_dir, f.id));
                            progress = true;
                        }
                        None => {
                            still_pending.push(f);
                        }
                    }
                }
                pending_folders = still_pending;
                if !progress || pending_folders.is_empty() {
                    break;
                }
            }

            if newly_entered.is_empty() {
                break;
            }

            let mut frontier: Vec<(String, String)> = std::mem::take(&mut newly_entered);
            let mut discovered_any_folder = false;

            while !frontier.is_empty() {
                let parent_ids: Vec<String> = frontier.iter().map(|(id, _)| id.clone()).collect();
                let id_to_rel: HashMap<String, String> = frontier.into_iter().collect();
                let children = self.fetch_children_for_parents(&parent_ids)?;
                let mut next_frontier: Vec<(String, String)> = Vec::new();
                for f in children {
                    if f.id.is_empty() || f.name.is_empty() || removed_ids.contains(&f.id) {
                        continue;
                    }
                    let Some(parent_rel) = f.parents.iter().find_map(|pid| id_to_rel.get(pid)) else {
                        continue;
                    };
                    let rel = if parent_rel.is_empty() { f.name.clone() } else { format!("{parent_rel}/{}", f.name) };
                    if f.mime_type == FOLDER_MIME {
                        if let Some(prev_dir) = state.folders.get(&f.id)
                            && prev_dir != &rel
                        {
                            self.clear_cache_for_reset(false);
                            return Ok(DeltaListing::Reset);
                        }
                        if should_skip_dir_with(&rel, true) {
                            continue;
                        }
                        if state.folders.insert(f.id.clone(), rel.clone()).is_none() {
                            discovered_any_folder = true;
                            entered_folder_ids.insert(f.id.clone());
                        }
                        updated_folder_ids.push((rel.clone(), f.id.clone()));
                        if visited_entered_ids.insert(f.id.clone()) {
                            next_frontier.push((f.id, rel));
                        }
                    } else if !f.mime_type.starts_with(GOOGLE_APPS_MIME_PREFIX) {
                        let size = f.size.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                        let mtime_ms = f.modified_time.as_deref().and_then(parse_rfc3339_ms);
                        let obj = RemoteObject { key: rel.clone(), etag: drive_etag(&f, size), size, mtime_ms };
                        match bfs_discovered_files.get_mut(&rel) {
                            Some((cur, ids)) => {
                                let cur_ts = cur.mtime_ms.unwrap_or(0);
                                let new_ts = mtime_ms.unwrap_or(0);
                                let new_wins = new_ts > cur_ts
                                    || (new_ts == cur_ts && ids.first().is_none_or(|cid| f.id < *cid));
                                if new_wins {
                                    *cur = obj;
                                    if let Some(pos) = ids.iter().position(|id| id == &f.id) {
                                        ids.remove(pos);
                                    }
                                    ids.insert(0, f.id);
                                } else if !ids.contains(&f.id) {
                                    ids.push(f.id);
                                }
                            }
                            None => {
                                bfs_discovered_files.insert(rel, (obj, vec![f.id]));
                            }
                        }
                    }
                }
                frontier = next_frontier;
            }

            if !discovered_any_folder || pending_folders.is_empty() {
                break;
            }
        }

        let mut updated_file_ids: HashMap<String, Vec<String>> = HashMap::new();
        for (rel, (obj, fids)) in bfs_discovered_files {
            let Some(primary_fid) = fids.first().cloned().filter(|s| !s.is_empty()) else {
                continue;
            };
            updated_file_ids.insert(rel.clone(), fids);
            if pending_file_ids.contains(&primary_fid) {
                continue;
            }
            entered_file_ids.insert(primary_fid.clone());
            if let Some(old_rel) = state.files.insert(primary_fid.clone(), rel.clone())
                && old_rel != rel
            {
                removed_file_links.push((old_rel.clone(), primary_fid));
                delete_changes.push(DeltaChange::Delete(old_rel));
            }
            upsert_changes.push(DeltaChange::Upsert(obj));
        }

        for f in pending_folders {
            if let Some(old_dir) = state.folders.remove(&f.id) {
                let has_surviving_preexisting_twin = state
                    .folders
                    .iter()
                    .any(|(other_id, dir)| dir == &old_dir && !entered_folder_ids.contains(other_id));
                if old_dir.is_empty() || has_surviving_preexisting_twin {
                    self.clear_cache_for_reset(false);
                    return Ok(DeltaListing::Reset);
                }
                let pref = format!("{old_dir}/");
                state.files.retain(|fid, v| !v.starts_with(&pref) || entered_file_ids.contains(fid));
                state.folders.retain(|fid, v| !v.starts_with(&pref) || entered_folder_ids.contains(fid));
                removed_dirs.push(old_dir);
                delete_changes.push(DeltaChange::DeletePrefix(pref));
            }
        }

        for f in pending_files {
            if f.id.is_empty() || f.name.is_empty() {
                continue;
            }
            let parent_dir = f.parents.iter().find_map(|pid| state.folders.get(pid).cloned());
            match parent_dir {
                Some(pdir) => {
                    let rel = if pdir.is_empty() { f.name.clone() } else { format!("{pdir}/{}", f.name) };
                    if let Some(old_rel) = state.files.insert(f.id.clone(), rel.clone())
                        && old_rel != rel
                    {
                        removed_file_links.push((old_rel.clone(), f.id.clone()));
                        delete_changes.push(DeltaChange::Delete(old_rel));
                    }
                    let entry = updated_file_ids.entry(rel.clone()).or_default();
                    if let Some(pos) = entry.iter().position(|id| id == &f.id) {
                        entry.remove(pos);
                    }
                    entry.insert(0, f.id.clone());
                    let size = f.size.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                    let mtime_ms = f.modified_time.as_deref().and_then(parse_rfc3339_ms);
                    upsert_changes.push(DeltaChange::Upsert(RemoteObject {
                        key: rel,
                        etag: drive_etag(&f, size),
                        size,
                        mtime_ms,
                    }));
                }
                None => {
                    if let Some(old_rel) = state.files.remove(&f.id) {
                        removed_file_links.push((old_rel.clone(), f.id));
                        delete_changes.push(DeltaChange::Delete(old_rel));
                    }
                }
            }
        }

        {
            let mut c = self.cache();
            if c.root_id.is_none() {
                c.root_id = Some(state.root_id.clone());
            }
            for old_dir in &removed_dirs {
                let pref = format!("{old_dir}/");
                c.folder_ids.remove(old_dir);
                c.folder_ids.retain(|k, _| !k.starts_with(&pref));
                c.file_ids.retain(|k, _| !k.starts_with(&pref));
            }
            for (old_rel, fid) in &removed_file_links {
                if let Some(ids) = c.file_ids.get_mut(old_rel) {
                    ids.retain(|id| id != fid);
                    if ids.is_empty() {
                        c.file_ids.remove(old_rel);
                    }
                }
            }
            for (fid, rel_dir) in &state.folders {
                if !rel_dir.is_empty() {
                    c.folder_ids.entry(rel_dir.clone()).or_insert_with(|| fid.clone());
                }
            }
            for (rel_dir, fid) in updated_folder_ids {
                if !rel_dir.is_empty() {
                    c.folder_ids.insert(rel_dir, fid);
                }
            }
            for (fid, rel_path) in &state.files {
                c.file_ids.entry(rel_path.clone()).or_insert_with(|| vec![fid.clone()]);
            }
            for (rel_path, fids) in updated_file_ids {
                let entry = c.file_ids.entry(rel_path).or_default();
                for fid in fids.into_iter().rev() {
                    if let Some(pos) = entry.iter().position(|id| id == &fid) {
                        entry.remove(pos);
                    }
                    entry.insert(0, fid);
                }
            }
        }

        let mut delta_changes = delete_changes;
        delta_changes.extend(upsert_changes);
        let cursor_json = serde_json::to_string(&state)
            .map_err(|e| format!("serialize Google Drive delta cursor: {e}"))?;
        Ok(DeltaListing::Changes { changes: delta_changes, cursor: cursor_json })
    }

    pub fn delete_object(&self, rel_path: &str) -> Result<(), String> {
        let clean = require_clean_rel(rel_path)?;
        let ids = self.resolve_file_ids(clean, true)?;
        if ids.is_empty() { return Ok(()); }
        for (i, file_id) in ids.iter().enumerate() {
            if let Err(e) = self.delete_file_id(clean, file_id) {
                let remaining = ids[i..].to_vec();
                self.cache().file_ids.insert(clean.to_string(), remaining);
                return Err(e);
            }
        }
        self.cache().file_ids.remove(clean);
        Ok(())
    }
}

impl RemoteBackend for GoogleDriveClient {
    fn test_connection(&self) -> Result<(), String> { GoogleDriveClient::test_connection(self) }
    fn list_objects(&self) -> Result<Vec<RemoteObject>, String> { GoogleDriveClient::list_objects(self) }
    fn supports_shallow_dir_listing(&self) -> bool { !self.config.use_app_data }
    fn list_dir_shallow(&self, rel_dir: &str) -> Option<Result<RemoteDirListing, String>> {
        if self.config.use_app_data {
            return None;
        }
        let key = rel_dir.trim_matches('/').to_string();
        Some(GoogleDriveClient::list_dirs_shallow(self, std::slice::from_ref(&key)).map(|mut m| m.remove(&key).unwrap_or_default()))
    }
    fn list_dirs_shallow(&self, rel_dirs: &[String]) -> Option<Result<HashMap<String, RemoteDirListing>, String>> {
        if self.config.use_app_data {
            return None;
        }
        Some(GoogleDriveClient::list_dirs_shallow(self, rel_dirs))
    }
    fn supports_delta_sync(&self) -> bool { !self.config.use_app_data }
    fn uses_snapshot_delta_init(&self) -> bool { !self.config.use_app_data }
    fn list_changes(&self, cursor: Option<&str>) -> Result<DeltaListing, String> {
        GoogleDriveClient::list_changes(self, cursor)
    }
    fn begin_delta_snapshot(&self) -> Result<Option<String>, String> {
        GoogleDriveClient::begin_delta_snapshot(self)
    }
    fn finish_delta_snapshot(&self, token: &str) -> Result<Option<String>, String> {
        GoogleDriveClient::finish_delta_snapshot(self, token)
    }
    fn get_object(&self, rel_path: &str) -> Result<Vec<u8>, String> { GoogleDriveClient::get_object(self, rel_path) }
    fn get_object_to_file(&self, rel_path: &str, dest_path: &Path) -> Result<u64, String> {
        GoogleDriveClient::get_object_to_file(self, rel_path, dest_path)
    }
    fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<Option<String>, String> { GoogleDriveClient::put_object(self, rel_path, bytes) }
    fn put_object_with_mtime(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>) -> Result<Option<String>, String> { GoogleDriveClient::put_object_with_mtime(self, rel_path, bytes, mtime_ms) }
    fn put_object_with_mtime_if_match(&self, rel_path: &str, bytes: &[u8], mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        GoogleDriveClient::put_object_with_mtime_if_match(self, rel_path, bytes, mtime_ms, expected_etag)
    }
    fn put_object_from_file(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>) -> Result<Option<String>, String> {
        GoogleDriveClient::put_object_from_file(self, rel_path, src_path, mtime_ms)
    }
    fn put_object_from_file_if_match(&self, rel_path: &str, src_path: &Path, mtime_ms: Option<u64>, expected_etag: Option<&str>) -> Result<Option<String>, String> {
        GoogleDriveClient::put_object_from_file_if_match(self, rel_path, src_path, mtime_ms, expected_etag)
    }
    fn delete_object(&self, rel_path: &str) -> Result<(), String> { GoogleDriveClient::delete_object(self, rel_path) }
    fn delete_object_if_match(&self, rel_path: &str, expected_etag: Option<&str>) -> Result<(), String> {
        GoogleDriveClient::delete_object_if_match(self, rel_path, expected_etag)
    }
    fn head_mtime(&self, rel_path: &str) -> Result<Option<u64>, String> { GoogleDriveClient::head_mtime(self, rel_path) }
    fn remote_content_matches(&self, obj: &RemoteObject, local_bytes: &[u8], _local_sha256: &str) -> Option<bool> {
        if obj.size != local_bytes.len() as u64 {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 32) {
            return Some(etag.eq_ignore_ascii_case(&md5_hex(local_bytes)));
        }
        None
    }
    fn remote_content_matches_file(&self, obj: &RemoteObject, local_path: &Path, local_size: u64, _local_sha256: &str) -> Option<bool> {
        if obj.size != local_size {
            return Some(false);
        }
        let etag = normalize_etag(&obj.etag);
        if is_hex_len(&etag, 32)
            && let Ok((local_md5, _, sz)) = md5_file(local_path)
            && sz == local_size
        {
            return Some(etag.eq_ignore_ascii_case(&local_md5));
        }
        None
    }
}

enum UploadErr { NotFound, Other(String) }

impl UploadErr {
    fn into_string(self) -> String {
        match self { Self::NotFound => "Google Drive file not found (HTTP 404)".to_string(), Self::Other(s) => s }
    }
}

fn parse_upload_resp(resp: &HttpResp, allow_not_found: bool, action: &str) -> Result<DriveFile, UploadErr> {
    if resp.status == 404 && allow_not_found { return Err(UploadErr::NotFound); }
    if !(200..300).contains(&resp.status) { return Err(UploadErr::Other(drive_error(action, resp.status, &resp.body))); }
    serde_json::from_slice(&resp.body).map_err(|e| UploadErr::Other(format!("parse Google Drive upload response: {e}")))
}

fn require_clean_rel(rel_path: &str) -> Result<&str, String> {
    let clean = rel_path.trim_start_matches('/');
    if clean.is_empty() { Err("Google Drive path must not be empty".to_string()) } else { Ok(clean) }
}

fn trim_nonempty(opt: Option<String>) -> Option<String> {
    opt.and_then(|s| (!s.trim().is_empty()).then(|| s.trim().to_string()))
}

fn cmp_name_id(an: &str, ai: &str, bn: &str, bi: &str) -> Ordering {
    an.to_lowercase().cmp(&bn.to_lowercase()).then_with(|| ai.cmp(bi))
}

fn escape_q(raw: &str) -> Cow<'_, str> {
    if !raw.contains(['\\', '\'']) { return Cow::Borrowed(raw); }
    Cow::Owned(raw.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn make_boundary() -> String {
    let mut rnd = [0u8; 16];
    if getrandom::fill(&mut rnd).is_ok() { format!("omn_gdrive_{}", hex_lower(&rnd)) } else { format!("omn_gdrive_{}", crate::time::now_ms()) }
}

fn resolve_dir_rel<'a>(
    id: &'a str,
    root_id: &str,
    folders: &HashMap<&'a str, (&'a str, &'a [String])>,
    memo: &mut HashMap<&'a str, Option<String>>,
    visiting: &mut HashSet<&'a str>,
) -> Option<String> {
    if id == root_id { return Some(String::new()); }
    if let Some(cached) = memo.get(id) { return cached.clone(); }
    if !visiting.insert(id) { return None; }
    let result = folders.get(id).and_then(|&(name, parents)| {
        parents.iter().find_map(|pid| {
            resolve_dir_rel(pid.as_str(), root_id, folders, memo, visiting)
                .map(|p| if p.is_empty() { name.to_string() } else { format!("{p}/{name}") })
        })
    });
    visiting.remove(id);
    if result.is_some() || visiting.is_empty() {
        memo.insert(id, result.clone());
    }
    result
}

fn drive_etag_opt(file: &DriveFile) -> Option<String> {
    [file.md5_checksum.as_deref(), file.head_revision_id.as_deref()]
        .into_iter().flatten().map(normalize_etag).find(|s| !s.is_empty())
}

fn drive_etag(file: &DriveFile, size: u64) -> String {
    if let Some(e) = drive_etag_opt(file) { return e; }
    if let Some(mt) = file.modified_time.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return format!("lm:{mt}:{size}");
    }
    format!("sz:{size}")
}

#[derive(Serialize, Deserialize)]
struct GDriveDeltaCursor {
    v: u32,
    page_token: String,
    root_id: String,
    #[serde(default)]
    folders: BTreeMap<String, String>,
    #[serde(default)]
    files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct StartPageTokenResp {
    #[serde(rename = "startPageToken", default)]
    start_page_token: String,
}

#[derive(Deserialize)]
struct DriveChangesPage {
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(rename = "newStartPageToken")]
    new_start_token: Option<String>,
    #[serde(default)]
    changes: Vec<DriveChangeItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DriveChangeItem {
    #[serde(rename = "fileId")]
    file_id: String,
    removed: bool,
    file: Option<DriveFile>,
}

#[derive(Deserialize)]
struct ListPage<T> {
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(default, alias = "drives", alias = "files")]
    items: Vec<T>,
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

fn drive_error(action: &str, status: u16, body: &[u8]) -> String {
    let err_obj = serde_json::from_slice::<serde_json::Value>(body).ok().and_then(|v| v.get("error").cloned());
    let errors = err_obj.as_ref().and_then(|e| e.get("errors")).and_then(|a| a.as_array());
    let msg = err_obj.as_ref().and_then(|e| e.get("message").and_then(|m| m.as_str()))
        .into_iter()
        .chain(errors.into_iter().flatten().filter_map(|i| i.get("message").and_then(|m| m.as_str())))
        .map(str::trim).find(|s| !s.is_empty()).map(str::to_string);
    let scope_err = status == 403 && (errors.is_some_and(|arr| {
        arr.iter().any(|i| i.get("reason").and_then(|r| r.as_str()).is_some_and(|r| {
            r.eq_ignore_ascii_case("insufficientPermissions") || r.eq_ignore_ascii_case("insufficientScopes")
        }))
    }) || msg.as_deref().is_some_and(is_insufficient_scope_error));
    if scope_err {
        let detail = msg.unwrap_or_else(|| "Insufficient Permission".to_string());
        return format!("{action} (HTTP 403 insufficientPermissions): {detail}. Please re-authorize Google Drive in sync settings to grant full Drive & Shared Drives access.");
    }
    match (status, msg) {
        (_, Some(m)) => format!("{action} (HTTP {status}): {m}"),
        (401 | 403, None) => format!("{action} (HTTP {status}): authentication or permissions failed; reconnect Google Drive"),
        (404, None) => format!("{action} (HTTP 404): file or folder not found"),
        (_, None) => format!("{action} (HTTP {status})"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::oauth::mock_http::{MockResp, MockServer};
    use super::super::storage_sync::OAuthTokenSet;
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn test_client(id: &str, cfg: GoogleDriveConfig, access: &str, server: &MockServer) -> GoogleDriveClient {
        let secrets = SecretStore::memory();
        secrets.set_oauth_tokens(id, &OAuthTokenSet {
            access_token: access.into(), refresh_token: "rt-1".into(),
            expires_at: crate::time::now() + 3600, token_type: "Bearer".into(),
            scope: "https://www.googleapis.com/auth/drive".into(),
        }).unwrap();
        GoogleDriveClient::new(id, cfg, secrets).unwrap()
            .with_base_urls(server.base_url(), server.base_url(), format!("{}/token", server.base_url()))
    }

    fn multipart_payload(req_body: &[u8], content_type: &str) -> Vec<u8> {
        let marker = format!("--{}", content_type.split("boundary=").nth(1).unwrap()).into_bytes();
        let pos: Vec<usize> = req_body.windows(marker.len()).enumerate().filter(|(_, w)| *w == marker.as_slice()).map(|(i, _)| i).collect();
        let part2 = &req_body[pos[1] + marker.len()..pos[2]];
        let hdr_end = part2.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        part2[hdr_end..part2.len() - 2].to_vec()
    }

    #[test]
    fn parse_drive_id_or_url_accepts_valid_shapes_and_rejects_unsafe_inputs() {
        for (input, expected) in [
            ("https://drive.google.com/drive/folders/0ADrive_123-abc", Some("0ADrive_123-abc")),
            ("https://drive.google.com/drive/u/0/folders/1UserZeroFolder/", Some("1UserZeroFolder")),
            ("https://drive.google.com/drive/mobile/folders/1MobileFld#top", Some("1MobileFld")),
            ("https://drive.google.com/drive/team-drives/0ATeamDrive99", Some("0ATeamDrive99")),
            ("https://drive.google.com/open?id=1OpenParam_Id&authuser=0", Some("1OpenParam_Id")),
            ("https://drive.google.com/file/d/1FileId123/view?usp=sharing", Some("1FileId123")),
            ("drive.google.com/drive/u/1/folders/1NoSchemeId", Some("1NoSchemeId")),
            ("HTTPS://DRIVE.GOOGLE.COM/open?ID=1UpperParam", Some("1UpperParam")),
            ("  0ARawDrive_Id-1  ", Some("0ARawDrive_Id-1")),
            ("", None), ("   ", None),
            ("https://drive.google.com/drive/my-drive", None),
            ("https://drive.google.com/drive/folders/", None),
            ("https://example.com/drive/folders/1NotGoogle", None),
            ("bad id with spaces", None), ("../escape", None),
        ] {
            assert_eq!(parse_drive_id_or_url(input).as_deref(), expected, "input={input}");
        }
    }

    #[test]
    fn list_objects_bfs_batches_guards_cycles_skips_gdocs_and_keeps_appdata_single_scan() {
        let queries = Arc::new(Mutex::new(Vec::<String>::new()));
        let q_bg = queries.clone();
        let server = MockServer::start(move |req| {
            let (q, dq) = (req.query(), percent_decode(&req.query().replace('+', " ")));
            if req.path() == "/drive/v3/about" { return MockResp::json(200, r#"{"user":{"emailAddress":"alice@example.com"}}"#); }
            if req.path() == "/drive/v3/files" {
                q_bg.lock().unwrap().push(dq.clone());
                if q.contains("spaces=appDataFolder") {
                    assert!(!q.contains("supportsAllDrives") && !dq.contains("in parents"));
                    return MockResp::json(200, r#"{"files":[{"id":"ad-1","name":"secret.md","mimeType":"text/markdown","size":"3","md5Checksum":"ad1","parents":["appDataFolder"]}]}"#);
                }
                assert!(dq.contains("in parents") && q.contains("supportsAllDrives=true") && q.contains("includeItemsFromAllDrives=true"));
                if q.contains("OhMyNotes") { return MockResp::json(200, r#"{"files":[{"id":"fld-root","name":"OhMyNotes"}]}"#); }
                if dq.contains("'fld-root' in parents") {
                    return if q.contains("pageToken=p2") {
                        MockResp::json(200, r#"{"files":[{"id":"gdoc","name":"NativeDoc","mimeType":"application/vnd.google-apps.document","parents":["fld-root"]},{"id":"out","name":"outside.md","mimeType":"text/markdown","size":"5","parents":["unrelated"]}]}"#)
                    } else {
                        MockResp::json(200, r#"{"nextPageToken":"p2","files":[{"id":"fld-a","name":"alpha","mimeType":"application/vnd.google-apps.folder","parents":["fld-root"]},{"id":"fld-b","name":"beta","mimeType":"application/vnd.google-apps.folder","parents":["fld-root"]},{"id":"f-top","name":"a.md","mimeType":"text/markdown","size":"10","modifiedTime":"2026-12-16T10:00:00Z","md5Checksum":"m0","parents":["fld-root"]}]}"#)
                    };
                }
                if dq.contains("'fld-a' in parents") && dq.contains("'fld-b' in parents") {
                    return MockResp::json(200, r#"{"files":[{"id":"fld-root","name":"cycle-back","mimeType":"application/vnd.google-apps.folder","parents":["fld-a"]},{"id":"fld-deep","name":"deep","mimeType":"application/vnd.google-apps.folder","parents":["fld-a"]},{"id":"f-a","name":"笔记.md","mimeType":"text/markdown","size":"6","headRevisionId":"rev-a","parents":["fld-a"]},{"id":"f-b","name":"two.md","mimeType":"text/markdown","size":"7","md5Checksum":"m2","parents":["fld-b"]}]}"#);
                }
                if dq.contains("'fld-deep' in parents") {
                    return MockResp::json(200, r#"{"files":[{"id":"f-deep","name":"leaf.md","mimeType":"text/markdown","size":"8","md5Checksum":"m3","parents":["fld-deep"]}]}"#);
                }
            }
            MockResp::json(404, "{}")
        });

        let client = test_client("gd-bfs", GoogleDriveConfig { client_id: "cid".into(), remote_path: "OhMyNotes".into(), ..Default::default() }, "tok-ok", &server);
        client.test_connection().unwrap();
        assert_eq!(client.resolved_root_folder_id().as_deref(), Some("fld-root"));
        queries.lock().unwrap().clear();

        let objs = client.list_objects().unwrap();
        let keys: Vec<(&str, &str)> = objs.iter().map(|o| (o.key.as_str(), o.etag.as_str())).collect();
        assert_eq!(keys, vec![("a.md", "m0"), ("alpha/deep/leaf.md", "m3"), ("alpha/笔记.md", "rev-a"), ("beta/two.md", "m2")]);
        assert_eq!(queries.lock().unwrap().len(), 4);

        let app_objs = test_client("gd-app", GoogleDriveConfig { client_id: "cid".into(), use_app_data: true, ..Default::default() }, "tok-ok", &server).list_objects().unwrap();
        assert_eq!(app_objs.len(), 1);
        assert_eq!(app_objs[0].key, "secret.md");
    }

    #[test]
    fn crud_401_refresh_and_resumable_308_upload() {
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let (refreshed, resumable) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (s_bg, r_bg, u_bg) = (store.clone(), refreshed.clone(), resumable.clone());
        let server = MockServer::start(move |req| {
            if req.method == "POST" && req.path() == "/token" {
                r_bg.fetch_add(1, Ordering::SeqCst);
                return MockResp::json(200, r#"{"access_token":"tok-new","expires_in":3600,"token_type":"Bearer"}"#);
            }
            if req.header("authorization") != Some("Bearer tok-new") { return MockResp::json(401, r#"{"error":{"message":"expired"}}"#); }
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/files") => MockResp::json(200, r#"{"files":[]}"#),
                ("POST", "/drive/v3/files") => MockResp::json(200, r#"{"id":"folder-sub"}"#),
                ("POST", "/upload/drive/v3/files") if req.query().contains("uploadType=resumable") => {
                    u_bg.fetch_add(1, Ordering::SeqCst);
                    MockResp::empty(200).with_header("Location", format!("http://{}/resumable-1", req.header("host").unwrap()))
                }
                ("POST", "/upload/drive/v3/files") => {
                    let raw = String::from_utf8_lossy(&req.body);
                    assert!(raw.contains("\"parents\":[\"folder-sub\"]") && raw.contains("\"modifiedTime\":\"2026-12-16T12:00:00.250Z\""));
                    s_bg.lock().unwrap().insert("f-1".into(), multipart_payload(&req.body, req.header("content-type").unwrap()));
                    MockResp::json(200, r#"{"id":"f-1","md5Checksum":"md5-v1"}"#)
                }
                ("PATCH", "/upload/drive/v3/files/f-1") => {
                    assert!(!String::from_utf8_lossy(&req.body).contains("\"parents\""));
                    s_bg.lock().unwrap().insert("f-1".into(), multipart_payload(&req.body, req.header("content-type").unwrap()));
                    MockResp::json(200, r#"{"id":"f-1","md5Checksum":"md5-v2"}"#)
                }
                ("PUT", "/resumable-1") => {
                    let range = req.header("content-range").unwrap_or("");
                    if range.starts_with("bytes 0-") && !range.ends_with(&format!("/{}", req.body.len())) { MockResp::empty(308) }
                    else { MockResp::json(200, r#"{"id":"f-big","md5Checksum":"md5-big"}"#) }
                }
                ("GET", "/drive/v3/files/f-1") if req.query().contains("alt=media") => {
                    s_bg.lock().unwrap().get("f-1").cloned().map_or_else(|| MockResp::json(404, "{}"), |b| MockResp::bytes(200, b))
                }
                ("GET", "/drive/v3/files/f-1") => MockResp::json(200, r#"{"id":"f-1","modifiedTime":"2026-12-16T12:00:00.250Z"}"#),
                ("DELETE", "/drive/v3/files/f-1") => { s_bg.lock().unwrap().remove("f-1"); MockResp::empty(204) }
                _ => MockResp::json(404, "{}"),
            }
        });

        let client = test_client("gd-crud", GoogleDriveConfig { client_id: "cid".into(), use_app_data: true, ..Default::default() }, "tok-stale", &server);
        let ts = parse_rfc3339_ms("2026-12-16T12:00:00.250Z").unwrap();
        assert_eq!(client.put_object_with_mtime("sub/hello.md", b"v1", Some(ts)).unwrap().as_deref(), Some("md5-v1"));
        assert_eq!(refreshed.load(Ordering::SeqCst), 1);
        assert_eq!(client.put_object_with_mtime("sub/hello.md", b"v2", Some(ts)).unwrap().as_deref(), Some("md5-v2"));
        assert_eq!(client.get_object("sub/hello.md").unwrap(), b"v2");
        assert_eq!(client.head_mtime("sub/hello.md").unwrap(), Some(ts));
        assert_eq!(client.put_object("sub/big.bin", &vec![b'x'; SIMPLE_UPLOAD_LIMIT + 1024]).unwrap().as_deref(), Some("md5-big"));
        assert_eq!(resumable.load(Ordering::SeqCst), 1);
        client.delete_object("sub/hello.md").unwrap();
        assert!(client.get_object("sub/hello.md").is_err() && client.put_object("", b"x").is_err());
    }

    #[test]
    fn shared_drives_browse_inspect_403_trash_fallback_and_scope_guidance() {
        let (trashed, scope_403) = (Arc::new(Mutex::new(HashSet::<String>::new())), Arc::new(AtomicBool::new(false)));
        let (t_bg, s_bg) = (trashed.clone(), scope_403.clone());
        let server = MockServer::start(move |req| {
            let q = req.query();
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/about") => MockResp::json(200, r#"{"user":{"emailAddress":"team@example.com"}}"#),
                ("GET", "/drive/v3/drives") if s_bg.load(Ordering::SeqCst) => {
                    MockResp::json(403, r#"{"error":{"code":403,"message":"Request had insufficient authentication scopes.","errors":[{"reason":"insufficientPermissions"}]}}"#)
                }
                ("GET", "/drive/v3/drives") if q.contains("pageToken=p2") => MockResp::json(200, r#"{"drives":[{"id":"0AAlpha","name":"Alpha"},{"id":"0ABeta","name":"beta"}]}"#),
                ("GET", "/drive/v3/drives") => MockResp::json(200, r#"{"nextPageToken":"p2","drives":[{"id":"0AZeta","name":"Zeta"}]}"#),
                ("GET", "/drive/v3/drives/0ATeam") => MockResp::json(200, r#"{"id":"0ATeam","name":"Team Drive"}"#),
                ("GET", "/drive/v3/files/f-sub") => MockResp::json(200, r#"{"id":"f-sub","name":"Eng","mimeType":"application/vnd.google-apps.folder","driveId":"0ATeam","trashed":false}"#),
                ("GET", "/drive/v3/files/not-fld") => MockResp::json(200, r#"{"id":"not-fld","name":"a.md","mimeType":"text/markdown","trashed":false}"#),
                ("GET", "/drive/v3/files/trashed-fld") => MockResp::json(200, r#"{"id":"trashed-fld","name":"Old","mimeType":"application/vnd.google-apps.folder","trashed":true}"#),
                ("GET", "/drive/v3/files") => {
                    assert!(q.contains("supportsAllDrives=true") && q.contains("includeItemsFromAllDrives=true"));
                    if q.contains("orderBy=name") { return MockResp::json(200, r#"{"files":[{"id":"f-b","name":"Notes","driveId":"0ATeam"},{"id":"f-a","name":"Archive","driveId":"0ATeam"}]}"#); }
                    assert!(q.contains("corpora=drive") && q.contains("driveId=0ATeam"));
                    if t_bg.lock().unwrap().contains("f-sd-1") { MockResp::json(200, r#"{"files":[]}"#) }
                    else { MockResp::json(200, r#"{"files":[{"id":"f-sd-1","name":"notes.md","mimeType":"text/markdown","size":"5","md5Checksum":"e1","parents":["0ATeam"]}]}"#) }
                }
                ("POST", "/drive/v3/files") => { assert!(q.contains("supportsAllDrives=true")); MockResp::json(200, r#"{"id":"f-new","name":"NewNotes","driveId":"0ATeam"}"#) }
                ("DELETE", "/drive/v3/files/f-sd-1") => { assert!(q.contains("supportsAllDrives=true")); MockResp::json(403, r#"{"error":{"code":403,"message":"insufficientFilePermissions"}}"#) }
                ("PATCH", "/drive/v3/files/f-sd-1") => {
                    assert!(q.contains("supportsAllDrives=true") && String::from_utf8_lossy(&req.body).contains("\"trashed\":true"));
                    t_bg.lock().unwrap().insert("f-sd-1".into());
                    MockResp::json(200, r#"{"id":"f-sd-1","trashed":true}"#)
                }
                _ => MockResp::json(404, r#"{"error":{"message":"not found"}}"#),
            }
        });

        let cfg = GoogleDriveConfig { client_id: "cid".into(), drive_id: "0ATeam".into(), drive_name: "Team Drive".into(), ..Default::default() };
        let client = test_client("gd-sd", cfg, "tok-ok", &server);

        assert_eq!(client.list_shared_drives().unwrap().iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Alpha", "beta", "Zeta"]);
        assert_eq!(client.list_child_folders("0ATeam", Some("0ATeam")).unwrap().iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), vec!["Archive", "Notes"]);
        assert_eq!(client.create_child_folder("0ATeam", "NewNotes").unwrap().id, "f-new");
        assert!(client.create_child_folder("0ATeam", "bad/name").is_err() && client.create_child_folder("", "ok").is_err());

        assert_eq!(client.inspect_target("https://drive.google.com/drive/folders/0ATeam").unwrap().kind, DriveTargetKind::SharedDrive);
        let sub = client.inspect_target("f-sub").unwrap();
        assert_eq!((sub.kind, sub.drive_id.as_deref(), sub.drive_name.as_deref()), (DriveTargetKind::Folder, Some("0ATeam"), Some("Team Drive")));
        assert!(client.inspect_target("not-fld").unwrap_err().contains("not a folder"));
        assert!(client.inspect_target("trashed-fld").unwrap_err().contains("trash"));

        client.test_connection().unwrap();
        assert_eq!(client.resolved_root_folder_id().as_deref(), Some("0ATeam"));
        assert_eq!(client.list_objects().unwrap().len(), 1);
        client.delete_object("notes.md").unwrap();
        assert!(trashed.lock().unwrap().contains("f-sd-1") && client.list_objects().unwrap().is_empty());

        scope_403.store(true, Ordering::SeqCst);
        let err = client.list_shared_drives().unwrap_err();
        assert!(is_insufficient_scope_error(&err) && err.contains("re-authorize"), "{err}");
    }

    #[test]
    fn resolve_dir_rel_is_order_independent_on_multiparent_cyclic_graphs() {
        let p_a = vec!["B".to_string(), "ROOT".to_string()];
        let p_b = vec!["A".to_string()];
        let p_x = vec!["Y".to_string()];
        let p_y = vec!["X".to_string()];
        let folders: HashMap<&str, (&str, &[String])> = HashMap::from([
            ("A", ("a", p_a.as_slice())),
            ("B", ("b", p_b.as_slice())),
            ("X", ("x", p_x.as_slice())),
            ("Y", ("y", p_y.as_slice())),
        ]);
        for order in [["A", "B", "X", "Y"], ["B", "A", "Y", "X"]] {
            let mut memo = HashMap::from([("ROOT", Some(String::new()))]);
            let mut visiting = HashSet::new();
            for id in order {
                let _ = resolve_dir_rel(id, "ROOT", &folders, &mut memo, &mut visiting);
            }
            assert_eq!(memo.get("A").and_then(Option::as_deref), Some("a"), "order={order:?}");
            assert_eq!(memo.get("B").and_then(Option::as_deref), Some("a/b"), "order={order:?}");
            assert_eq!(memo.get("X").and_then(Option::as_deref), None, "order={order:?}");
            assert_eq!(memo.get("Y").and_then(Option::as_deref), None, "order={order:?}");
        }
    }

    #[test]
    fn dedupes_folder_creation_patches_on_cache_miss_and_deletes_all_twins() {
        let deleted = Arc::new(Mutex::new(Vec::<String>::new()));
        let folder_posts = Arc::new(AtomicUsize::new(0));
        let file_posts = Arc::new(AtomicUsize::new(0));
        let file_patches = Arc::new(AtomicUsize::new(0));
        let (d_bg, fp_bg, up_post_bg, up_patch_bg) = (deleted.clone(), folder_posts.clone(), file_posts.clone(), file_patches.clone());
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/files") if dq.contains("name = 'ExistingFolder'") => {
                    MockResp::json(200, r#"{"files":[{"id":"fld-existing","name":"ExistingFolder","driveId":"0ATeam"}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("name = 'twin.md'") => {
                    MockResp::json(200, r#"{"files":[{"id":"f-old","name":"twin.md","mimeType":"text/markdown","modifiedTime":"2026-12-16T09:00:00Z"},{"id":"f-new","name":"twin.md","mimeType":"text/markdown","modifiedTime":"2026-12-16T10:00:00Z"}]}"#)
                }
                ("GET", "/drive/v3/files") => {
                    MockResp::json(200, r#"{"files":[{"id":"f-old","name":"twin.md","mimeType":"text/markdown","size":"3","modifiedTime":"2026-12-16T09:00:00Z","md5Checksum":"m1","parents":["appDataFolder"]},{"id":"f-new","name":"twin.md","mimeType":"text/markdown","size":"4","modifiedTime":"2026-12-16T10:00:00Z","md5Checksum":"m2","parents":["appDataFolder"]}]}"#)
                }
                ("POST", "/drive/v3/files") => {
                    fp_bg.fetch_add(1, Ordering::SeqCst);
                    MockResp::json(200, r#"{"id":"fld-dup","name":"ExistingFolder"}"#)
                }
                ("POST", "/upload/drive/v3/files") => {
                    up_post_bg.fetch_add(1, Ordering::SeqCst);
                    MockResp::json(200, r#"{"id":"f-dup","md5Checksum":"mdup"}"#)
                }
                ("PATCH", "/upload/drive/v3/files/f-new") => {
                    up_patch_bg.fetch_add(1, Ordering::SeqCst);
                    MockResp::json(200, r#"{"id":"f-new","md5Checksum":"mpatch"}"#)
                }
                ("DELETE", p) if p.starts_with("/drive/v3/files/") => {
                    d_bg.lock().unwrap().push(p.trim_start_matches("/drive/v3/files/").to_string());
                    MockResp::empty(204)
                }
                _ => MockResp::json(404, "{}"),
            }
        });

        let client = test_client("gd-twins", GoogleDriveConfig { client_id: "cid".into(), use_app_data: true, ..Default::default() }, "tok-ok", &server);
        let fld = client.create_child_folder("0ATeam", "ExistingFolder").unwrap();
        assert_eq!(fld.id, "fld-existing");
        assert_eq!(folder_posts.load(Ordering::SeqCst), 0);

        let etag = client.put_object("twin.md", b"updated").unwrap();
        assert_eq!(etag.as_deref(), Some("mpatch"));
        assert_eq!((file_posts.load(Ordering::SeqCst), file_patches.load(Ordering::SeqCst)), (0, 1));

        let listed = client.list_objects().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].etag, "m2");

        client.delete_object("twin.md").unwrap();
        let mut del = deleted.lock().unwrap().clone();
        del.sort();
        assert_eq!(del, vec!["f-new".to_string(), "f-old".to_string()]);
    }

    #[test]
    fn list_dirs_shallow_batches_parents_populates_cache_and_marks_missing_dirs() {
        let queries = Arc::new(Mutex::new(Vec::<String>::new()));
        let q_bg = queries.clone();
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            if req.method == "GET" && req.path() == "/drive/v3/files" {
                q_bg.lock().unwrap().push(dq.clone());
                if dq.contains("'root' in parents") && dq.contains("OhMyNotes") {
                    return MockResp::json(200, r#"{"files":[{"id":"root-omn","name":"OhMyNotes","mimeType":"application/vnd.google-apps.folder"}]}"#);
                }
                if dq.contains("'root-omn' in parents") && dq.contains("name = 'missing-sub'") {
                    return MockResp::json(200, r#"{"files":[]}"#);
                }
                if dq.contains("'root-omn' in parents") {
                    return MockResp::json(
                        200,
                        r#"{"files":[
                            {"id":"f-root","name":"index.md","mimeType":"text/markdown","size":"5","modifiedTime":"2026-12-16T10:00:00Z","md5Checksum":"11111111111111111111111111111111","parents":["root-omn"]},
                            {"id":"d-work","name":"work","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]},
                            {"id":"d-life","name":"life","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}
                        ]}"#,
                    );
                }
                if dq.contains("'d-work' in parents") && dq.contains("'d-life' in parents") {
                    return MockResp::json(
                        200,
                        r#"{"files":[
                            {"id":"f-w1","name":"a.md","mimeType":"text/markdown","size":"3","modifiedTime":"2026-12-16T11:00:00Z","md5Checksum":"22222222222222222222222222222222","parents":["d-work"]},
                            {"id":"f-l1","name":"b.md","mimeType":"text/markdown","size":"4","modifiedTime":"2026-12-16T12:00:00Z","md5Checksum":"33333333333333333333333333333333","parents":["d-life"]}
                        ]}"#,
                    );
                }
                return MockResp::json(200, r#"{"files":[]}"#);
            }
            MockResp::json(404, "{}")
        });

        let client = test_client("gd-shallow", GoogleDriveConfig { client_id: "cid".into(), ..Default::default() }, "tok-ok", &server);
        assert!(client.supports_shallow_dir_listing());

        let root_listing = client.list_dir_shallow("").unwrap().unwrap();
        assert!(root_listing.dir_exists);
        assert_eq!(root_listing.files.len(), 1);
        assert_eq!(root_listing.files[0].key, "index.md");
        assert_eq!(root_listing.subdirs, vec!["life".to_string(), "work".to_string()]);

        let before = queries.lock().unwrap().len();
        let batch = client
            .list_dirs_shallow(&["work".into(), "life".into(), "missing-sub".into()])
            .unwrap();
        assert!(batch["work"].dir_exists && batch["work"].files[0].key == "work/a.md");
        assert!(batch["life"].dir_exists && batch["life"].files[0].key == "life/b.md");
        assert!(!batch["missing-sub"].dir_exists && batch["missing-sub"].files.is_empty());
        assert_eq!(queries.lock().unwrap().len() - before, 2);
    }

    #[test]
    fn gdrive_file_resumable_upload_and_streaming_download_round_trip() {
        let assembled = Arc::new(Mutex::new(Vec::<u8>::new()));
        let chunk_count = Arc::new(AtomicUsize::new(0));
        let (a_bg, c_bg) = (assembled.clone(), chunk_count.clone());
        let port_cell: Arc<Mutex<u16>> = Arc::new(Mutex::new(0));
        let p_bg = port_cell.clone();
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/files") if dq.contains("'root' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"root-omn","name":"OhMyNotes","mimeType":"application/vnd.google-apps.folder"}]}"#)
                }
                ("GET", "/drive/v3/files") => MockResp::json(200, r#"{"files":[]}"#),
                ("POST", "/upload/drive/v3/files") if dq.contains("uploadType=resumable") => {
                    let port = *p_bg.lock().unwrap();
                    MockResp::empty(200).with_header("Location", format!("http://127.0.0.1:{port}/resumable/sess-1"))
                }
                ("PUT", "/resumable/sess-1") => {
                    let n = c_bg.fetch_add(1, Ordering::SeqCst) + 1;
                    let mut buf = a_bg.lock().unwrap();
                    buf.extend_from_slice(&req.body);
                    let total = req
                        .header("content-range")
                        .and_then(|v| v.rsplit_once('/'))
                        .and_then(|(_, t)| t.parse::<usize>().ok())
                        .unwrap_or(0);
                    if buf.len() < total {
                        MockResp::empty(308)
                    } else {
                        let md5 = md5_hex(&buf);
                        let sz = buf.len();
                        let json = format!(r#"{{"id":"f-big","size":"{sz}","md5Checksum":"{md5}"}}"#);
                        assert!(n >= 2);
                        MockResp::json(200, json)
                    }
                }
                ("GET", "/drive/v3/files/f-big") if dq.contains("alt=media") => {
                    MockResp::bytes(200, a_bg.lock().unwrap().clone())
                }
                _ => MockResp::json(404, "{}"),
            }
        });
        *port_cell.lock().unwrap() = server.port;

        let client = test_client("gd-big", GoogleDriveConfig { client_id: "cid".into(), ..Default::default() }, "tok-ok", &server);
        let dir = std::env::temp_dir().join(format!("omn-gd-big-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("video.bin");
        let dst = dir.join("video-dl.bin");
        let payload: Vec<u8> = (0..(5 * 1024 * 1024 + 123_456)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &payload).unwrap();

        let etag = client.put_object_from_file("video.bin", &src, None).unwrap();
        assert_eq!(etag.as_deref(), Some(md5_hex(&payload).as_str()));
        assert_eq!(chunk_count.load(Ordering::SeqCst), 2);
        assert_eq!(assembled.lock().unwrap().len(), payload.len());

        let dl_sz = client.get_object_to_file("video.bin", &dst).unwrap();
        assert_eq!(dl_sz, payload.len() as u64);
        assert_eq!(std::fs::read(&dst).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gdrive_delta_snapshot_and_changes_list_handles_upsert_delete_and_410_reset() {
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/changes/startPageToken") => {
                    MockResp::json(200, r#"{"startPageToken":"tok-10"}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"root-omn","name":"OhMyNotes","mimeType":"application/vnd.google-apps.folder"}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root-omn' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"f-1","name":"a.md","mimeType":"text/markdown","size":"5","md5Checksum":"m1","parents":["root-omn"]}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-sub' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"f-2","name":"b.md","mimeType":"text/markdown","size":"7","md5Checksum":"m2","parents":["d-sub"]}]}"#)
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-10") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-11","changes":[
                            {"fileId":"d-sub","removed":false,"file":{"id":"d-sub","name":"sub","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}},
                            {"fileId":"f-2","removed":false,"file":{"id":"f-2","name":"b.md","mimeType":"text/markdown","size":"7","md5Checksum":"m2","parents":["d-sub"]}},
                            {"fileId":"f-1","removed":true}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-11") => {
                    MockResp::json(410, r#"{"error":{"message":"gone"}}"#)
                }
                _ => MockResp::json(404, "{}"),
            }
        });

        let client = test_client("gd-delta", GoogleDriveConfig { client_id: "cid".into(), ..Default::default() }, "tok-ok", &server);
        let tok = client.begin_delta_snapshot().unwrap().unwrap();
        assert_eq!(tok, "tok-10");
        let objs = client.list_objects().unwrap();
        assert_eq!(objs.len(), 1);
        let cursor = client.finish_delta_snapshot(&tok).unwrap().unwrap();

        let DeltaListing::Changes { changes, cursor: c2 } = client.list_changes(Some(&cursor)).unwrap() else {
            panic!("expected Changes");
        };
        assert_eq!(
            changes.iter().filter(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "sub/b.md" && o.etag == "m2")).count(),
            1
        );
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Delete(k) if k == "a.md")));

        assert!(matches!(client.list_changes(Some(&c2)).unwrap(), DeltaListing::Reset));
    }

    #[test]
    fn gdrive_snapshot_survives_mid_sync_delete_dedups_changes_clears_moved_folder_cache_and_checks_if_match() {
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/changes/startPageToken") => {
                    MockResp::json(200, r#"{"startPageToken":"tok-20"}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"root-omn","name":"OhMyNotes","mimeType":"application/vnd.google-apps.folder"}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root-omn' in parents") => {
                    MockResp::json(200, r#"{"files":[
                        {"id":"f-1","name":"a.md","mimeType":"text/markdown","size":"5","md5Checksum":"m1","parents":["root-omn"]},
                        {"id":"d-moved","name":"moved","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}
                    ]}"#)
                }
                ("DELETE", "/drive/v3/files/f-1") => MockResp::empty(204),
                ("GET", "/drive/v3/files/f-1") => {
                    MockResp::json(200, r#"{"id":"f-1","size":"5","md5Checksum":"m-changed","trashed":false}"#)
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-20") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-21","changes":[
                            {"fileId":"f-1","removed":true},
                            {"fileId":"f-ghost","removed":false,"file":{"id":"f-ghost","name":"ghost.md","mimeType":"text/markdown","size":"3","md5Checksum":"mg","parents":["root-omn"]}},
                            {"fileId":"f-ghost","removed":true},
                            {"fileId":"d-moved","removed":false,"file":{"id":"d-moved","name":"moved","mimeType":"application/vnd.google-apps.folder","parents":["outside-parent"]}}
                        ]}"#,
                    )
                }
                _ => MockResp::json(404, "{}"),
            }
        });

        let client = test_client("gd-snap-fix", GoogleDriveConfig { client_id: "cid".into(), ..Default::default() }, "tok-ok", &server);
        let tok = client.begin_delta_snapshot().unwrap().unwrap();
        let listed = client.list_dirs_shallow(&[String::new()]).unwrap();
        assert_eq!(listed[""].files.len(), 1);
        assert!(client.put_object_with_mtime_if_match("a.md", b"local", None, Some("m1")).unwrap_err().contains(PRECONDITION_FAILED_MARKER));
        assert!(client.delete_object_if_match("a.md", Some("m1")).unwrap_err().contains(PRECONDITION_FAILED_MARKER));
        client.delete_object("a.md").unwrap();
        let cursor = client.finish_delta_snapshot(&tok).unwrap().unwrap();

        let DeltaListing::Changes { changes, .. } = client.list_changes(Some(&cursor)).unwrap() else {
            panic!("expected Changes");
        };
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Delete(k) if k == "a.md")));
        assert!(!changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "ghost.md")));
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::DeletePrefix(p) if p == "moved/")));
        assert!(!client.cache().folder_ids.contains_key("moved"));
    }

    #[test]
    fn gdrive_delta_external_folder_moved_into_root_discovers_preexisting_children_without_duplicating_pending_files() {
        let requests = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let reqs_bg = requests.clone();
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            reqs_bg.lock().unwrap().push((req.path().to_string(), dq.clone()));
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/changes/startPageToken") => {
                    MockResp::json(200, r#"{"startPageToken":"tok-100"}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"root-omn","name":"OhMyNotes","mimeType":"application/vnd.google-apps.folder"}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root-omn' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"f-1","name":"a.md","mimeType":"text/markdown","size":"5","md5Checksum":"m1","parents":["root-omn"]}]}"#)
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-100") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-101","changes":[
                            {"fileId":"d-ext","removed":false,"file":{"id":"d-ext","name":"imported","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}},
                            {"fileId":"f-mod","removed":false,"file":{"id":"f-mod","name":"edited.md","mimeType":"text/markdown","size":"9","md5Checksum":"m-mod","parents":["d-nested"]}}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-ext' in parents") => {
                    MockResp::json(
                        200,
                        r#"{"files":[
                            {"id":"f-pre1","name":"old.md","mimeType":"text/markdown","size":"4","md5Checksum":"m-pre1","parents":["d-ext"]},
                            {"id":"d-nested","name":"nested","mimeType":"application/vnd.google-apps.folder","parents":["d-ext"]}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-nested' in parents") => {
                    MockResp::json(
                        200,
                        r#"{"files":[
                            {"id":"f-pre2","name":"deep.md","mimeType":"text/markdown","size":"6","md5Checksum":"m-pre2","parents":["d-nested"]},
                            {"id":"f-mod","name":"edited.md","mimeType":"text/markdown","size":"9","md5Checksum":"m-mod","parents":["d-nested"]}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-101") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-102","changes":[
                            {"fileId":"f-pre1","removed":true},
                            {"fileId":"f-pre2","removed":false,"file":{"id":"f-pre2","name":"deep.md","mimeType":"text/markdown","size":"12","md5Checksum":"m-pre2-v2","parents":["d-nested"]}}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-102") => {
                    MockResp::json(200, r#"{"newStartPageToken":"tok-103","changes":[]}"#)
                }
                _ => MockResp::json(404, "{}"),
            }
        });

        let client = test_client("gd-ext-move", GoogleDriveConfig { client_id: "cid".into(), ..Default::default() }, "tok-ok", &server);
        let tok = client.begin_delta_snapshot().unwrap().unwrap();
        let objs = client.list_objects().unwrap();
        assert_eq!(objs.len(), 1);
        let cursor = client.finish_delta_snapshot(&tok).unwrap().unwrap();

        let DeltaListing::Changes { changes, cursor: c2 } = client.list_changes(Some(&cursor)).unwrap() else {
            panic!("expected Changes");
        };
        assert_eq!(
            changes.iter().filter(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "imported/old.md" && o.etag == "m-pre1" && o.size == 4)).count(),
            1
        );
        assert_eq!(
            changes.iter().filter(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "imported/nested/deep.md" && o.etag == "m-pre2" && o.size == 6)).count(),
            1
        );
        assert_eq!(
            changes.iter().filter(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "imported/nested/edited.md" && o.etag == "m-mod" && o.size == 9)).count(),
            1,
            "pending file also visible in BFS must be emitted exactly once"
        );
        {
            let cache = client.cache();
            assert_eq!(cache.folder_ids.get("imported").map(String::as_str), Some("d-ext"));
            assert_eq!(cache.folder_ids.get("imported/nested").map(String::as_str), Some("d-nested"));
            assert_eq!(cache.file_ids.get("imported/old.md").map(Vec::as_slice), Some(&["f-pre1".to_string()][..]));
            assert_eq!(cache.file_ids.get("imported/nested/deep.md").map(Vec::as_slice), Some(&["f-pre2".to_string()][..]));
            assert_eq!(cache.file_ids.get("imported/nested/edited.md").map(Vec::as_slice), Some(&["f-mod".to_string()][..]));
        }

        requests.lock().unwrap().clear();
        let DeltaListing::Changes { changes: changes2, cursor: c3 } = client.list_changes(Some(&c2)).unwrap() else {
            panic!("expected Changes");
        };
        assert_eq!(requests.lock().unwrap().len(), 1, "repeat sync without newly entered folders must use 1 API call");
        assert_eq!(requests.lock().unwrap()[0].0, "/drive/v3/changes");
        assert!(changes2.iter().any(|c| matches!(c, DeltaChange::Delete(k) if k == "imported/old.md")));
        assert!(changes2.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "imported/nested/deep.md" && o.etag == "m-pre2-v2" && o.size == 12)));

        requests.lock().unwrap().clear();
        let DeltaListing::Changes { changes: changes3, .. } = client.list_changes(Some(&c3)).unwrap() else {
            panic!("expected Changes");
        };
        assert_eq!(requests.lock().unwrap().len(), 1);
        assert!(changes3.is_empty());
    }

    #[test]
    fn gdrive_delta_reset_clears_stale_cache_and_handles_tracked_folder_moved_into_external_folder() {
        let renamed_mode = Arc::new(AtomicBool::new(false));
        let rm_bg = renamed_mode.clone();
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/changes/startPageToken") => {
                    MockResp::json(200, r#"{"startPageToken":"tok-r1"}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"root-omn","name":"OhMyNotes","mimeType":"application/vnd.google-apps.folder"}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root-omn' in parents") && dq.contains("name = 'work'") => {
                    if rm_bg.load(Ordering::SeqCst) {
                        MockResp::json(200, r#"{"files":[]}"#)
                    } else {
                        MockResp::json(200, r#"{"files":[{"id":"d-work","name":"work","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}]}"#)
                    }
                }
                ("GET", "/drive/v3/files") if dq.contains("'root-omn' in parents") && dq.contains("name = 'archive'") => {
                    MockResp::json(200, r#"{"files":[{"id":"d-work","name":"archive","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'root-omn' in parents") => {
                    if rm_bg.load(Ordering::SeqCst) {
                        MockResp::json(200, r#"{"files":[{"id":"d-work","name":"archive","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}]}"#)
                    } else {
                        MockResp::json(200, r#"{"files":[{"id":"d-work","name":"work","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}]}"#)
                    }
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-work' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"f-w1","name":"a.md","mimeType":"text/markdown","size":"5","md5Checksum":"mw1","parents":["d-work"]}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-ext' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"d-nested","name":"nested","mimeType":"application/vnd.google-apps.folder","parents":["d-ext"]}]}"#)
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-nested' in parents") => {
                    MockResp::json(200, r#"{"files":[{"id":"d-work","name":"work","mimeType":"application/vnd.google-apps.folder","parents":["d-nested"]}]}"#)
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-r1") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-r2","changes":[
                            {"fileId":"d-work","removed":false,"file":{"id":"d-work","name":"archive","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-r2") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-r3","changes":[
                            {"fileId":"d-ext","removed":false,"file":{"id":"d-ext","name":"imported","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}}
                        ]}"#,
                    )
                }
                _ => MockResp::json(404, "{}"),
            }
        });

        let client = test_client("gd-reset-cache", GoogleDriveConfig { client_id: "cid".into(), ..Default::default() }, "tok-ok", &server);
        let tok = client.begin_delta_snapshot().unwrap().unwrap();
        let objs = client.list_objects().unwrap();
        assert_eq!(objs.len(), 1);
        assert_eq!(objs[0].key, "work/a.md");
        let cursor = client.finish_delta_snapshot(&tok).unwrap().unwrap();
        assert_eq!(client.cache().folder_ids.get("work").map(String::as_str), Some("d-work"));

        renamed_mode.store(true, Ordering::SeqCst);
        assert!(matches!(client.list_changes(Some(&cursor)).unwrap(), DeltaListing::Reset));
        assert!(client.cache().folder_ids.is_empty(), "Reset must clear stale folder_ids");
        assert!(client.cache().file_ids.is_empty(), "Reset must clear stale file_ids");

        let fallback = client.list_dirs_shallow(&["archive".into(), "work".into()]).unwrap();
        assert!(!fallback["work"].dir_exists, "renamed folder must not reappear via stale cache");
        assert!(fallback["archive"].dir_exists);
        assert_eq!(fallback["archive"].files.len(), 1);
        assert_eq!(fallback["archive"].files[0].key, "archive/a.md");

        let nested_cursor = serde_json::to_string(&GDriveDeltaCursor {
            v: 1,
            page_token: "tok-r2".into(),
            root_id: "root-omn".into(),
            folders: BTreeMap::from([("root-omn".into(), String::new()), ("d-work".into(), "work".into())]),
            files: BTreeMap::from([("f-w1".into(), "work/a.md".into())]),
        })
        .unwrap();
        assert!(matches!(client.list_changes(Some(&nested_cursor)).unwrap(), DeltaListing::Reset));
        assert!(client.cache().folder_ids.is_empty());
        assert!(client.cache().file_ids.is_empty());
    }

    #[test]
    fn gdrive_delta_handles_duplicate_sibling_folders_same_path_replacement_skipped_dirs_and_rename_recreate() {
        let queries = Arc::new(Mutex::new(Vec::<String>::new()));
        let q_bg = queries.clone();
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            if req.path() == "/drive/v3/files" {
                q_bg.lock().unwrap().push(dq.clone());
            }
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-c1") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-c2","changes":[
                            {"fileId":"d-ext1","removed":false,"file":{"id":"d-ext1","name":"dup","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}},
                            {"fileId":"d-ext2","removed":false,"file":{"id":"d-ext2","name":"dup","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}},
                            {"fileId":"d-new-sub","removed":false,"file":{"id":"d-new-sub","name":"sub","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}},
                            {"fileId":"d-old-sub","removed":false,"file":{"id":"d-old-sub","name":"sub","mimeType":"application/vnd.google-apps.folder","parents":["outside"]}},
                            {"fileId":"d-git","removed":false,"file":{"id":"d-git","name":".git","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}},
                            {"fileId":"f-new-a","removed":false,"file":{"id":"f-new-a","name":"a.md","mimeType":"text/markdown","size":"8","md5Checksum":"m-new-a","parents":["root-omn"]}},
                            {"fileId":"f-old-a","removed":false,"file":{"id":"f-old-a","name":"b.md","mimeType":"text/markdown","size":"5","md5Checksum":"m-old-a","parents":["root-omn"]}}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-ext1' in parents") && dq.contains("'d-ext2' in parents") && dq.contains("'d-new-sub' in parents") => {
                    assert!(!dq.contains("'d-git' in parents"), "skipped .git folder must not be queried");
                    MockResp::json(
                        200,
                        r#"{"files":[
                            {"id":"f-dup1","name":"from1.md","mimeType":"text/markdown","size":"4","md5Checksum":"m-d1","parents":["d-ext1"]},
                            {"id":"f-dup2","name":"from2.md","mimeType":"text/markdown","size":"5","md5Checksum":"m-d2","parents":["d-ext2"]},
                            {"id":"f-sub-new","name":"new.md","mimeType":"text/markdown","size":"6","md5Checksum":"m-sn","parents":["d-new-sub"]}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/changes") if dq.contains("pageToken=tok-c2") => {
                    MockResp::json(
                        200,
                        r#"{"newStartPageToken":"tok-c3","changes":[
                            {"fileId":"d-git","removed":false,"file":{"id":"d-git","name":"git-docs","mimeType":"application/vnd.google-apps.folder","parents":["root-omn"]}}
                        ]}"#,
                    )
                }
                ("GET", "/drive/v3/files") if dq.contains("'d-git' in parents") => {
                    MockResp::json(
                        200,
                        r#"{"files":[{"id":"f-gd","name":"readme.md","mimeType":"text/markdown","size":"7","md5Checksum":"m-gd","parents":["d-git"]}]}"#,
                    )
                }
                _ => MockResp::json(404, "{}"),
            }
        });

        let client = test_client("gd-edge", GoogleDriveConfig { client_id: "cid".into(), ..Default::default() }, "tok-ok", &server);
        let init_cursor = serde_json::to_string(&GDriveDeltaCursor {
            v: 1,
            page_token: "tok-c1".into(),
            root_id: "root-omn".into(),
            folders: BTreeMap::from([
                ("root-omn".into(), String::new()),
                ("d-old-sub".into(), "sub".into()),
            ]),
            files: BTreeMap::from([
                ("f-sub-old".into(), "sub/old.md".into()),
                ("f-old-a".into(), "a.md".into()),
            ]),
        })
        .unwrap();

        let DeltaListing::Changes { changes, cursor: c2 } = client.list_changes(Some(&init_cursor)).unwrap() else {
            panic!("expected Changes");
        };
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "dup/from1.md" && o.etag == "m-d1")));
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "dup/from2.md" && o.etag == "m-d2")));

        let del_sub_idx = changes.iter().position(|c| matches!(c, DeltaChange::DeletePrefix(p) if p == "sub/")).unwrap();
        let ups_sub_idx = changes.iter().position(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "sub/new.md" && o.etag == "m-sn")).unwrap();
        assert!(del_sub_idx < ups_sub_idx, "DeletePrefix must precede replacement folder Upsert");

        let del_a_idx = changes.iter().position(|c| matches!(c, DeltaChange::Delete(k) if k == "a.md")).unwrap();
        let ups_a_idx = changes.iter().position(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "a.md" && o.etag == "m-new-a")).unwrap();
        assert!(del_a_idx < ups_a_idx, "Delete of renamed file must precede Upsert of replacement at same path");
        assert!(changes.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "b.md" && o.etag == "m-old-a")));

        let state2: GDriveDeltaCursor = serde_json::from_str(&c2).unwrap();
        assert_eq!(state2.folders.get("d-new-sub").map(String::as_str), Some("sub"));
        assert!(!state2.folders.contains_key("d-old-sub"));
        assert!(!state2.folders.contains_key("d-git"));
        assert_eq!(state2.files.get("f-sub-new").map(String::as_str), Some("sub/new.md"));
        assert!(!state2.files.contains_key("f-sub-old"));
        {
            let cache = client.cache();
            assert_eq!(cache.folder_ids.get("sub").map(String::as_str), Some("d-new-sub"));
            assert_eq!(cache.file_ids.get("sub/new.md").map(Vec::as_slice), Some(&["f-sub-new".to_string()][..]));
            assert!(!cache.file_ids.contains_key("sub/old.md"));
        }

        let DeltaListing::Changes { changes: changes2, .. } = client.list_changes(Some(&c2)).unwrap() else {
            panic!("expected Changes when .git renamed to git-docs");
        };
        assert!(changes2.iter().any(|c| matches!(c, DeltaChange::Upsert(o) if o.key == "git-docs/readme.md" && o.etag == "m-gd")));
    }

    #[test]
    fn gdrive_delta_external_folder_move_works_end_to_end_with_encrypted_backend() {
        use super::super::crypt::{EncryptedBackend, KdfParams};
        use super::super::storage_sync::{
            BackendConfig, EncryptionConfig, EncryptionMode, GlobalSyncSettings, SyncProfile,
            sync_profile_with_backend,
        };

        #[derive(Clone)]
        struct Node {
            id: String,
            name: String,
            mime_type: String,
            parent: String,
            bytes: Vec<u8>,
            md5: String,
        }

        #[derive(Default)]
        struct DriveMem {
            nodes: HashMap<String, Node>,
            next_id: usize,
            change_log: Vec<(usize, String, bool)>,
            changes_requests: usize,
            total_requests: usize,
        }

        impl DriveMem {
            fn new() -> Self {
                let mut m = Self::default();
                m.nodes.insert(
                    "root-omn".into(),
                    Node {
                        id: "root-omn".into(),
                        name: "OhMyNotes".into(),
                        mime_type: FOLDER_MIME.into(),
                        parent: "root".into(),
                        bytes: Vec::new(),
                        md5: String::new(),
                    },
                );
                m
            }

            fn node_json(n: &Node) -> serde_json::Value {
                if n.mime_type == FOLDER_MIME {
                    serde_json::json!({
                        "id": n.id,
                        "name": n.name,
                        "mimeType": n.mime_type,
                        "parents": [n.parent],
                        "trashed": false
                    })
                } else {
                    serde_json::json!({
                        "id": n.id,
                        "name": n.name,
                        "mimeType": n.mime_type,
                        "size": n.bytes.len().to_string(),
                        "md5Checksum": n.md5,
                        "parents": [n.parent],
                        "trashed": false
                    })
                }
            }
        }

        let mem = Arc::new(Mutex::new(DriveMem::new()));
        let mem_bg = mem.clone();
        let server = MockServer::start(move |req| {
            let dq = percent_decode(&req.query().replace('+', " "));
            mem_bg.lock().unwrap().total_requests += 1;
            match (req.method.as_str(), req.path()) {
                ("GET", "/drive/v3/changes/startPageToken") => {
                    let g = mem_bg.lock().unwrap();
                    MockResp::json(200, format!(r#"{{"startPageToken":"{}"}}"#, g.change_log.len() + 1))
                }
                ("GET", "/drive/v3/changes") => {
                    let mut g = mem_bg.lock().unwrap();
                    g.changes_requests += 1;
                    let since = dq
                        .split('&')
                        .find_map(|p| p.strip_prefix("pageToken="))
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1);
                    let mut out = Vec::new();
                    for (seq, fid, removed) in &g.change_log {
                        if *seq >= since {
                            if *removed {
                                out.push(serde_json::json!({"fileId": fid, "removed": true}));
                            } else if let Some(n) = g.nodes.get(fid) {
                                out.push(serde_json::json!({"fileId": fid, "removed": false, "file": DriveMem::node_json(n)}));
                            }
                        }
                    }
                    let next_tok = g.change_log.len() + 1;
                    MockResp::json(
                        200,
                        serde_json::json!({"newStartPageToken": next_tok.to_string(), "changes": out}).to_string(),
                    )
                }
                ("GET", "/drive/v3/files") => {
                    let g = mem_bg.lock().unwrap();
                    let name_filter = dq.split("name = '").nth(1).and_then(|r| r.split('\'').next());
                    let only_folder = dq.contains(&format!("mimeType = '{FOLDER_MIME}'"));
                    let only_file = dq.contains(&format!("mimeType != '{FOLDER_MIME}'"));
                    let mut parents: Vec<&str> = Vec::new();
                    let mut rest = dq.as_str();
                    while let Some(idx) = rest.find("' in parents") {
                        let before = &rest[..idx];
                        if let Some(start) = before.rfind('\'') {
                            parents.push(&before[start + 1..]);
                        }
                        rest = &rest[idx + "' in parents".len()..];
                    }
                    let items: Vec<serde_json::Value> = g
                        .nodes
                        .values()
                        .filter(|n| {
                            (parents.is_empty() || parents.contains(&n.parent.as_str()))
                                && name_filter.is_none_or(|nf| n.name == nf)
                                && (!only_folder || n.mime_type == FOLDER_MIME)
                                && (!only_file || n.mime_type != FOLDER_MIME)
                        })
                        .map(DriveMem::node_json)
                        .collect();
                    MockResp::json(200, serde_json::json!({"files": items}).to_string())
                }
                ("POST", "/drive/v3/files") => {
                    let meta: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                    let name = meta["name"].as_str().unwrap().to_string();
                    let parent = meta["parents"][0].as_str().unwrap().to_string();
                    let mut g = mem_bg.lock().unwrap();
                    g.next_id += 1;
                    let id = format!("d-{}", g.next_id);
                    let node = Node {
                        id: id.clone(),
                        name,
                        mime_type: FOLDER_MIME.into(),
                        parent,
                        bytes: Vec::new(),
                        md5: String::new(),
                    };
                    g.nodes.insert(id.clone(), node);
                    let seq = g.change_log.len() + 1;
                    g.change_log.push((seq, id.clone(), false));
                    MockResp::json(200, serde_json::json!({"id": id}).to_string())
                }
                ("POST", "/upload/drive/v3/files") => {
                    let ct = req.header("content-type").unwrap();
                    let marker = format!("--{}", ct.split("boundary=").nth(1).unwrap()).into_bytes();
                    let pos: Vec<usize> = req.body.windows(marker.len()).enumerate().filter(|(_, w)| *w == marker.as_slice()).map(|(i, _)| i).collect();
                    let part1 = &req.body[pos[0] + marker.len()..pos[1]];
                    let hdr1_end = part1.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    let meta: serde_json::Value = serde_json::from_slice(&part1[hdr1_end..part1.len() - 2]).unwrap();
                    let payload = multipart_payload(&req.body, ct);
                    let md5 = md5_hex(&payload);
                    let sz = payload.len();
                    let mut g = mem_bg.lock().unwrap();
                    g.next_id += 1;
                    let id = format!("f-{}", g.next_id);
                    g.nodes.insert(
                        id.clone(),
                        Node {
                            id: id.clone(),
                            name: meta["name"].as_str().unwrap().to_string(),
                            mime_type: "application/octet-stream".into(),
                            parent: meta["parents"][0].as_str().unwrap().to_string(),
                            bytes: payload,
                            md5: md5.clone(),
                        },
                    );
                    let seq = g.change_log.len() + 1;
                    g.change_log.push((seq, id.clone(), false));
                    MockResp::json(200, serde_json::json!({"id": id, "size": sz.to_string(), "md5Checksum": md5}).to_string())
                }
                ("GET", p) if p.starts_with("/drive/v3/files/") && dq.contains("alt=media") => {
                    let id = p.trim_start_matches("/drive/v3/files/");
                    let g = mem_bg.lock().unwrap();
                    g.nodes.get(id).map_or_else(|| MockResp::json(404, "{}"), |n| MockResp::bytes(200, n.bytes.clone()))
                }
                _ => MockResp::json(404, "{}"),
            }
        });

        let root_tmp = std::env::temp_dir().join(format!("omn-gd-e2ee-delta-{}", uuid::Uuid::new_v4()));
        let lib_dir = root_tmp.join("vault");
        let state_dir = root_tmp.join("state");
        std::fs::create_dir_all(lib_dir.join("notes")).unwrap();
        std::fs::write(lib_dir.join("notes/secret.md"), b"hello encrypted world").unwrap();

        let cfg = GoogleDriveConfig { client_id: "cid".into(), ..Default::default() };
        let profile = SyncProfile {
            id: "gd-e2ee".into(),
            name: "GDrive E2EE".into(),
            enabled: true,
            backend: BackendConfig::GoogleDrive(cfg.clone()),
        };
        let settings = GlobalSyncSettings {
            encryption: EncryptionConfig { mode: EncryptionMode::OmnE2ee, encrypt_filenames: true },
            ..Default::default()
        };

        let client = test_client("gd-e2ee", cfg, "tok-ok", &server);
        let backend = EncryptedBackend::with_params(client, "gdrive-e2ee-pass", true, KdfParams::fast_for_test()).unwrap();

        let out1 = sync_profile_with_backend(&lib_dir, &state_dir, &profile, &settings, &backend, true).unwrap();
        assert_eq!(out1.summary.uploaded, 1);

        let folder_id = {
            let mut g = mem.lock().unwrap();
            let fid = g
                .nodes
                .values()
                .find(|n| n.mime_type == FOLDER_MIME && n.parent == "root-omn")
                .unwrap()
                .id
                .clone();
            g.nodes.get_mut(&fid).unwrap().parent = "external-parent".into();
            let seq = g.change_log.len() + 1;
            g.change_log.push((seq, fid.clone(), false));
            fid
        };

        let out2 = sync_profile_with_backend(&lib_dir, &state_dir, &profile, &settings, &backend, true).unwrap();
        assert_eq!(out2.summary.deleted_local, 1);
        assert!(!lib_dir.join("notes/secret.md").exists());

        {
            let mut g = mem.lock().unwrap();
            g.nodes.get_mut(&folder_id).unwrap().parent = "root-omn".into();
            let seq = g.change_log.len() + 1;
            g.change_log.push((seq, folder_id, false));
        }

        let out3 = sync_profile_with_backend(&lib_dir, &state_dir, &profile, &settings, &backend, true).unwrap();
        assert_eq!(out3.summary.downloaded, 1);
        assert_eq!(std::fs::read(lib_dir.join("notes/secret.md")).unwrap(), b"hello encrypted world");

        {
            let mut g = mem.lock().unwrap();
            g.changes_requests = 0;
            g.total_requests = 0;
        }
        let out4 = sync_profile_with_backend(&lib_dir, &state_dir, &profile, &settings, &backend, true).unwrap();
        assert_eq!(out4.summary.uploaded + out4.summary.downloaded + out4.summary.deleted_local + out4.summary.deleted_remote, 0);
        assert_eq!(mem.lock().unwrap().changes_requests, 1);
        assert_eq!(mem.lock().unwrap().total_requests, 1);

        let _ = std::fs::remove_dir_all(&root_tmp);
    }
}
