use super::storage_sync::{
    DropboxConfig, GoogleDriveConfig, HttpPool, HttpResp, OAuthTokenSet, OneDriveConfig, SecretStore, form_encode, percent_decode,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_DROPBOX_REDIRECT_PORT: u16 = 53682;
pub const GOOGLE_DRIVE_SCOPE_FULL: &str = "https://www.googleapis.com/auth/drive";
pub const GOOGLE_DRIVE_SCOPE_APPDATA: &str = "https://www.googleapis.com/auth/drive.appdata";
const EXPIRY_SKEW_SECS: u64 = 60;
const MAX_CALLBACK_BYTES: usize = 16 * 1024;
const MAX_TRANSIENT_RETRIES: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OAuthProvider {
    GoogleDrive,
    OneDrive,
    Dropbox,
}

impl OAuthProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GoogleDrive => "google_drive",
            Self::OneDrive => "one_drive",
            Self::Dropbox => "dropbox",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::GoogleDrive => "Google Drive",
            Self::OneDrive => "OneDrive",
            Self::Dropbox => "Dropbox",
        }
    }

    pub fn authorize_endpoint(self, tenant: Option<&str>) -> String {
        match self {
            Self::GoogleDrive => "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
            Self::OneDrive => format!("https://login.microsoftonline.com/{}/oauth2/v2.0/authorize", effective_tenant(tenant)),
            Self::Dropbox => "https://www.dropbox.com/oauth2/authorize".to_string(),
        }
    }

    pub fn token_endpoint(self, tenant: Option<&str>) -> String {
        match self {
            Self::GoogleDrive => "https://oauth2.googleapis.com/token".to_string(),
            Self::OneDrive => format!("https://login.microsoftonline.com/{}/oauth2/v2.0/token", effective_tenant(tenant)),
            Self::Dropbox => "https://api.dropboxapi.com/oauth2/token".to_string(),
        }
    }

    pub fn default_scopes(self, app_folder: bool) -> Vec<String> {
        match self {
            Self::GoogleDrive => {
                if app_folder {
                    vec![GOOGLE_DRIVE_SCOPE_APPDATA.to_string()]
                } else {
                    vec![GOOGLE_DRIVE_SCOPE_FULL.to_string()]
                }
            }
            Self::OneDrive => {
                if app_folder {
                    vec!["offline_access".to_string(), "Files.ReadWrite.AppFolder".to_string()]
                } else {
                    vec!["offline_access".to_string(), "Files.ReadWrite".to_string()]
                }
            }
            Self::Dropbox => Vec::new(),
        }
    }
}

pub fn google_drive_token_has_full_scope(scope: &str) -> bool {
    scope.split_whitespace().any(|s| s == GOOGLE_DRIVE_SCOPE_FULL)
}

pub fn google_drive_token_has_appdata_scope(scope: &str) -> bool {
    scope.split_whitespace().any(|s| s == GOOGLE_DRIVE_SCOPE_APPDATA)
}

fn effective_tenant(tenant: Option<&str>) -> &str {
    match tenant.map(str::trim) {
        Some(t) if !t.is_empty() => t,
        _ => "common",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OAuthAppConfig {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub tenant: Option<String>,
    pub redirect_port: Option<u16>,
    pub scopes: Vec<String>,
}

impl OAuthAppConfig {
    pub fn for_google_drive(cfg: &GoogleDriveConfig, client_secret: Option<String>) -> Self {
        Self {
            client_id: cfg.effective_client_id(),
            client_secret: client_secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            tenant: None,
            redirect_port: None,
            scopes: OAuthProvider::GoogleDrive.default_scopes(cfg.use_app_data),
        }
    }

    pub fn for_onedrive(cfg: &OneDriveConfig) -> Self {
        Self {
            client_id: cfg.effective_client_id(),
            client_secret: None,
            tenant: Some(cfg.effective_tenant()),
            redirect_port: None,
            scopes: OAuthProvider::OneDrive.default_scopes(cfg.use_app_folder),
        }
    }

    pub fn for_dropbox(cfg: &DropboxConfig, client_secret: Option<String>) -> Self {
        let port = if cfg.redirect_port == 0 { DEFAULT_DROPBOX_REDIRECT_PORT } else { cfg.redirect_port };
        Self {
            client_id: cfg.effective_client_id(),
            client_secret: client_secret.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            tenant: None,
            redirect_port: Some(port),
            scopes: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
    pub method: &'static str,
}

pub fn pkce_s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn generate_pkce() -> Result<PkcePair, String> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(|e| format!("generate PKCE verifier failed: {e}"))?;
    let verifier = URL_SAFE_NO_PAD.encode(raw);
    let challenge = pkce_s256_challenge(&verifier);
    Ok(PkcePair { verifier, challenge, method: "S256" })
}

pub fn generate_state() -> Result<String, String> {
    let mut raw = [0u8; 24];
    getrandom::fill(&mut raw).map_err(|e| format!("generate OAuth state failed: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(raw))
}

pub fn build_authorize_url(
    provider: OAuthProvider,
    app: &OAuthAppConfig,
    redirect_uri: Option<&str>,
    state: &str,
    code_challenge: &str,
) -> Result<String, String> {
    let client_id = app.client_id.trim();
    if client_id.is_empty() {
        return Err(format!("{} client ID must not be empty", provider.display_name()));
    }
    let scopes: Vec<String> = if app.scopes.is_empty() {
        match provider {
            OAuthProvider::GoogleDrive => provider.default_scopes(false),
            OAuthProvider::OneDrive => provider.default_scopes(true),
            OAuthProvider::Dropbox => Vec::new(),
        }
    } else {
        app.scopes.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
    };
    let scope_joined = scopes.join(" ");
    let mut params: Vec<(&str, &str)> = vec![
        ("response_type", "code"),
        ("client_id", client_id),
    ];
    if let Some(uri) = redirect_uri.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("redirect_uri", uri));
    }
    if !scope_joined.is_empty() {
        params.push(("scope", scope_joined.as_str()));
    }
    if !state.is_empty() {
        params.push(("state", state));
    }
    if !code_challenge.is_empty() {
        params.push(("code_challenge", code_challenge));
        params.push(("code_challenge_method", "S256"));
    }
    match provider {
        OAuthProvider::GoogleDrive => {
            params.push(("access_type", "offline"));
            params.push(("prompt", "consent"));
        }
        OAuthProvider::OneDrive => {
            params.push(("response_mode", "query"));
        }
        OAuthProvider::Dropbox => {
            params.push(("token_access_type", "offline"));
        }
    }
    let endpoint = provider.authorize_endpoint(app.tenant.as_deref());
    Ok(format!("{endpoint}?{}", form_encode(&params)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManualAuthSession {
    pub authorize_url: String,
    pub state: String,
    pub code_verifier: String,
}

pub fn build_manual_authorize_url(provider: OAuthProvider, app: &OAuthAppConfig) -> Result<ManualAuthSession, String> {
    let pkce = generate_pkce()?;
    let state = generate_state()?;
    let authorize_url = build_authorize_url(provider, app, None, &state, &pkce.challenge)?;
    Ok(ManualAuthSession {
        authorize_url,
        state,
        code_verifier: pkce.verifier,
    })
}

pub struct LoopbackSession {
    pub authorize_url: String,
    pub redirect_uri: String,
    pub state: String,
    pub code_verifier: String,
    pub port: u16,
    provider: OAuthProvider,
    listener: TcpListener,
}

pub fn start_loopback_session(provider: OAuthProvider, app: &OAuthAppConfig) -> Result<LoopbackSession, String> {
    if app.client_id.trim().is_empty() {
        return Err(format!("{} client ID must not be empty", provider.display_name()));
    }
    let bind_port = match provider {
        OAuthProvider::GoogleDrive | OAuthProvider::OneDrive => app.redirect_port.unwrap_or(0),
        OAuthProvider::Dropbox => app.redirect_port.unwrap_or(DEFAULT_DROPBOX_REDIRECT_PORT),
    };
    let listener = TcpListener::bind(("127.0.0.1", bind_port)).map_err(|e| {
        if provider == OAuthProvider::Dropbox {
            format!("bind Dropbox loopback port {bind_port} failed ({e}); try manual authorization code flow or change redirect port")
        } else {
            format!("bind OAuth loopback listener on port {bind_port} failed: {e}")
        }
    })?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("read OAuth loopback port failed: {e}"))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("configure OAuth loopback listener failed: {e}"))?;
    let redirect_uri = match provider {
        OAuthProvider::OneDrive => format!("http://localhost:{port}/callback"),
        OAuthProvider::GoogleDrive | OAuthProvider::Dropbox => format!("http://127.0.0.1:{port}/callback"),
    };
    let pkce = generate_pkce()?;
    let state = generate_state()?;
    let authorize_url = build_authorize_url(provider, app, Some(&redirect_uri), &state, &pkce.challenge)?;
    Ok(LoopbackSession {
        authorize_url,
        redirect_uri,
        state,
        code_verifier: pkce.verifier,
        port,
        provider,
        listener,
    })
}

impl LoopbackSession {
    pub fn wait_for_code(&self, timeout_secs: u64, cancel: &AtomicBool) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(format!("{} sign-in cancelled", self.provider.display_name()));
            }
            if Instant::now() >= deadline {
                return Err(format!("{} sign-in timed out waiting for browser callback", self.provider.display_name()));
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(res) = handle_callback_connection(stream, self.provider, &self.state) {
                        return res;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(30));
                }
                Err(e) => {
                    return Err(format!("OAuth loopback accept failed: {e}"));
                }
            }
        }
    }
}

fn handle_callback_connection(mut stream: TcpStream, provider: OAuthProvider, expected_state: &str) -> Option<Result<String, String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let raw = match read_http_head(&mut stream) {
        Ok(b) if !b.is_empty() => b,
        _ => return None,
    };
    let req_text = String::from_utf8_lossy(&raw);
    let first_line = req_text.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if !method.eq_ignore_ascii_case("GET") {
        let _ = write_http_response(&mut stream, "405 Method Not Allowed", "text/plain; charset=utf-8", "Method Not Allowed");
        return None;
    }
    let (path, query_str) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    if path != "/callback" && path != "/callback/" {
        let _ = write_http_response(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "Not Found");
        return None;
    }

    let params = parse_query(query_str);
    let name = provider.display_name();
    if let Some(err) = params.get("error").filter(|s| !s.trim().is_empty()) {
        let desc = params.get("error_description").map_or("", |s| s.trim());
        let msg = if desc.is_empty() {
            format!("{name} authorization failed: {err}")
        } else {
            format!("{name} authorization failed ({err}): {desc}")
        };
        let html = render_callback_html(false, name, &msg);
        let _ = write_http_response(&mut stream, "400 Bad Request", "text/html; charset=utf-8", &html);
        return Some(Err(msg));
    }

    let got_state = params.get("state").map_or("", String::as_str);
    if !constant_time_eq(got_state.as_bytes(), expected_state.as_bytes()) {
        let msg = format!("{name} authorization state mismatch; please try connecting again");
        let html = render_callback_html(false, name, &msg);
        let _ = write_http_response(&mut stream, "400 Bad Request", "text/html; charset=utf-8", &html);
        return Some(Err(msg));
    }

    let code = params.get("code").map_or("", |s| s.trim());
    if code.is_empty() {
        let msg = format!("{name} callback did not include an authorization code");
        let html = render_callback_html(false, name, &msg);
        let _ = write_http_response(&mut stream, "400 Bad Request", "text/html; charset=utf-8", &html);
        return Some(Err(msg));
    }

    let html = render_callback_html(true, name, "You can close this browser tab and return to Oh My Notes.");
    let _ = write_http_response(&mut stream, "200 OK", "text/html; charset=utf-8", &html);
    Some(Ok(code.to_string()))
}

fn read_http_head(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(1024);
    let mut buf = [0u8; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(MAX_CALLBACK_BYTES.saturating_sub(out.len()));
                out.extend_from_slice(&buf[..take]);
                if out.windows(4).any(|w| w == b"\r\n\r\n") || out.len() >= MAX_CALLBACK_BYTES {
                    break;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

fn write_http_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn parse_query(raw: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() { continue; }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        let dk = percent_decode(&k.replace('+', " "));
        let dv = percent_decode(&v.replace('+', " "));
        out.insert(dk, dv);
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() { return false; }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_callback_html(ok: bool, provider_name: &str, detail: &str) -> String {
    let title = if ok {
        format!("Connected to {provider_name}")
    } else {
        format!("{provider_name} sign-in failed")
    };
    let badge = if ok { "&#10003;" } else { "&#10007;" };
    let accent = if ok { "#16a34a" } else { "#dc2626" };
    let safe_title = escape_html(&title);
    let safe_detail = escape_html(detail);
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{safe_title} — Oh My Notes</title><style>body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;background:#f8fafc;color:#0f172a}}@media(prefers-color-scheme:dark){{body{{background:#0b0f17;color:#e2e8f0}}.card{{background:#111827;border-color:#1f2937}}p{{color:#94a3b8}}}}.card{{max-width:420px;margin:24px;padding:28px 32px;border-radius:14px;background:#fff;border:1px solid #e2e8f0;box-shadow:0 8px 30px rgba(15,23,42,.08);text-align:center}}.badge{{width:44px;height:44px;margin:0 auto 14px;border-radius:999px;display:flex;align-items:center;justify-content:center;font-size:22px;font-weight:700;color:#fff;background:{accent}}}h1{{margin:0 0 8px;font-size:18px;font-weight:600}}p{{margin:0;font-size:14px;line-height:1.5;color:#475569}}</style></head><body><main class=\"card\"><div class=\"badge\">{badge}</div><h1>{safe_title}</h1><p>{safe_detail}</p></main></body></html>"
    )
}

#[derive(Deserialize)]
struct TokenEndpointResponse {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    token_type: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

pub fn exchange_code(
    provider: OAuthProvider,
    app: &OAuthAppConfig,
    code: &str,
    code_verifier: &str,
    redirect_uri: Option<&str>,
) -> Result<OAuthTokenSet, String> {
    let endpoint = provider.token_endpoint(app.tenant.as_deref());
    exchange_code_with_endpoint(&HttpPool::new(), &endpoint, app, code, code_verifier, redirect_uri)
}

pub(crate) fn exchange_code_with_endpoint(
    http: &HttpPool,
    endpoint: &str,
    app: &OAuthAppConfig,
    code: &str,
    code_verifier: &str,
    redirect_uri: Option<&str>,
) -> Result<OAuthTokenSet, String> {
    let client_id = app.client_id.trim();
    if client_id.is_empty() {
        return Err("OAuth client ID must not be empty".to_string());
    }
    let code = code.trim();
    if code.is_empty() {
        return Err("OAuth authorization code must not be empty".to_string());
    }
    let mut pairs: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", client_id),
    ];
    let verifier = code_verifier.trim();
    if !verifier.is_empty() {
        pairs.push(("code_verifier", verifier));
    }
    if let Some(uri) = redirect_uri.map(str::trim).filter(|s| !s.is_empty()) {
        pairs.push(("redirect_uri", uri));
    }
    if let Some(secret) = app.client_secret.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        pairs.push(("client_secret", secret));
    }
    let body = form_encode(&pairs);
    let resp = http.send(
        "POST",
        endpoint,
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "application/json"),
        ],
        Some(body.as_bytes()),
    )?;
    parse_token_response("OAuth token exchange", &resp, None)
}

pub fn refresh_token(
    provider: OAuthProvider,
    app: &OAuthAppConfig,
    current_refresh_token: &str,
) -> Result<OAuthTokenSet, String> {
    let endpoint = provider.token_endpoint(app.tenant.as_deref());
    refresh_token_with_endpoint(&HttpPool::new(), &endpoint, app, current_refresh_token, None)
}

pub(crate) fn refresh_token_with_endpoint(
    http: &HttpPool,
    endpoint: &str,
    app: &OAuthAppConfig,
    current_refresh_token: &str,
    existing_scope: Option<&str>,
) -> Result<OAuthTokenSet, String> {
    let client_id = app.client_id.trim();
    if client_id.is_empty() {
        return Err("OAuth client ID must not be empty".to_string());
    }
    let rt = current_refresh_token.trim();
    if rt.is_empty() {
        return Err("OAuth refresh token is empty; sign in again".to_string());
    }
    let mut pairs: Vec<(&str, &str)> = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", rt),
        ("client_id", client_id),
    ];
    if let Some(secret) = app.client_secret.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        pairs.push(("client_secret", secret));
    }
    let body = form_encode(&pairs);
    let resp = http.send(
        "POST",
        endpoint,
        &[
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "application/json"),
        ],
        Some(body.as_bytes()),
    )?;
    let mut next = parse_token_response("OAuth token refresh", &resp, Some(rt))?;
    if next.scope.trim().is_empty()
        && let Some(prev_scope) = existing_scope
    {
        next.scope = prev_scope.to_string();
    }
    Ok(next)
}

fn parse_token_response(action: &str, resp: &HttpResp, fallback_refresh: Option<&str>) -> Result<OAuthTokenSet, String> {
    let parsed = serde_json::from_slice::<TokenEndpointResponse>(&resp.body).ok();
    if !(200..300).contains(&resp.status) {
        if let Some(p) = parsed
            && !p.error.trim().is_empty()
        {
            let desc = p.error_description.trim();
            if desc.is_empty() {
                return Err(format!("{action} authentication failed (HTTP {} {}): re-authorize if this persists", resp.status, p.error.trim()));
            }
            return Err(format!("{action} authentication failed (HTTP {} {}): {desc}", resp.status, p.error.trim()));
        }
        return Err(format!("{action} authentication failed (HTTP {})", resp.status));
    }
    let p = parsed.ok_or_else(|| format!("{action} returned invalid JSON"))?;
    if !p.error.trim().is_empty() {
        let desc = p.error_description.trim();
        return Err(if desc.is_empty() {
            format!("{action} failed: {}", p.error.trim())
        } else {
            format!("{action} failed ({}): {desc}", p.error.trim())
        });
    }
    let access_token = p.access_token.trim().to_string();
    if access_token.is_empty() {
        return Err(format!("{action} response missing access_token"));
    }
    let refresh_token = if !p.refresh_token.trim().is_empty() {
        p.refresh_token.trim().to_string()
    } else {
        fallback_refresh.unwrap_or("").trim().to_string()
    };
    let expires_at = match p.expires_in {
        Some(secs) if secs > 0 => crate::time::now().saturating_add(secs),
        _ => 0,
    };
    let token_type = if p.token_type.trim().is_empty() {
        "Bearer".to_string()
    } else {
        p.token_type.trim().to_string()
    };
    Ok(OAuthTokenSet {
        access_token,
        refresh_token,
        expires_at,
        token_type,
        scope: p.scope.trim().to_string(),
    })
}

#[derive(Clone)]
pub struct TokenManager {
    backend_id: String,
    provider: OAuthProvider,
    app: OAuthAppConfig,
    token_endpoint: String,
    secrets: SecretStore,
    http: HttpPool,
    cached: Arc<Mutex<Option<OAuthTokenSet>>>,
}

impl TokenManager {
    pub fn new(
        backend_id: impl Into<String>,
        provider: OAuthProvider,
        app: OAuthAppConfig,
        secrets: SecretStore,
    ) -> Self {
        let token_endpoint = provider.token_endpoint(app.tenant.as_deref());
        Self {
            backend_id: backend_id.into(),
            provider,
            app,
            token_endpoint,
            secrets,
            http: HttpPool::new(),
            cached: Arc::new(Mutex::new(None)),
        }
    }

    pub fn with_token_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.token_endpoint = endpoint.into();
        self
    }

    pub fn backend_id(&self) -> &str {
        &self.backend_id
    }

    pub fn provider(&self) -> OAuthProvider {
        self.provider
    }

    pub fn current_tokens(&self) -> Result<Option<OAuthTokenSet>, String> {
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = self.secrets.get_oauth_tokens(&self.backend_id)?;
        }
        Ok(guard.clone())
    }

    pub fn store_tokens(&self, tokens: OAuthTokenSet) -> Result<(), String> {
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        self.secrets.set_oauth_tokens(&self.backend_id, &tokens)?;
        *guard = if tokens.is_empty() { None } else { Some(tokens) };
        Ok(())
    }

    pub fn clear_tokens(&self) -> Result<(), String> {
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        self.secrets.set_oauth_tokens(&self.backend_id, &OAuthTokenSet::default())?;
        *guard = None;
        Ok(())
    }

    pub fn bearer_token(&self) -> Result<String, String> {
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = self.secrets.get_oauth_tokens(&self.backend_id)?;
        }
        let current = match guard.clone() {
            Some(t) if !t.is_empty() => t,
            _ => {
                return Err(format!(
                    "{} is not signed in; connect your account in sync settings",
                    self.provider.display_name()
                ));
            }
        };
        let now = crate::time::now();
        if !current.is_expired(now, EXPIRY_SKEW_SECS) {
            return Ok(current.access_token);
        }
        if current.refresh_token.trim().is_empty() {
            return Err(format!(
                "{} OAuth access token expired and no refresh token is available; sign in again",
                self.provider.display_name()
            ));
        }
        let refreshed = refresh_token_with_endpoint(
            &self.http,
            &self.token_endpoint,
            &self.app,
            &current.refresh_token,
            Some(&current.scope),
        )?;
        self.secrets.set_oauth_tokens(&self.backend_id, &refreshed)?;
        let token = refreshed.access_token.clone();
        *guard = Some(refreshed);
        Ok(token)
    }

    pub fn force_refresh(&self) -> Result<String, String> {
        self.force_refresh_inner(None)
    }

    pub(crate) fn force_refresh_after(&self, rejected_token: &str) -> Result<String, String> {
        self.force_refresh_inner(Some(rejected_token))
    }

    fn force_refresh_inner(&self, rejected_token: Option<&str>) -> Result<String, String> {
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = self.secrets.get_oauth_tokens(&self.backend_id)?;
        }
        let current = match guard.clone() {
            Some(t) if !t.is_empty() => t,
            _ => {
                return Err(format!(
                    "{} is not signed in; connect your account in sync settings",
                    self.provider.display_name()
                ));
            }
        };
        if let Some(old) = rejected_token
            && current.access_token != old
            && !current.is_expired(crate::time::now(), EXPIRY_SKEW_SECS)
        {
            return Ok(current.access_token);
        }
        if current.refresh_token.trim().is_empty() {
            return Err(format!(
                "{} session rejected (HTTP 401) and no refresh token is available; sign in again",
                self.provider.display_name()
            ));
        }
        let refreshed = refresh_token_with_endpoint(
            &self.http,
            &self.token_endpoint,
            &self.app,
            &current.refresh_token,
            Some(&current.scope),
        )?;
        self.secrets.set_oauth_tokens(&self.backend_id, &refreshed)?;
        let token = refreshed.access_token.clone();
        *guard = Some(refreshed);
        Ok(token)
    }
}

pub(crate) fn send_authed<F>(tokens: &TokenManager, mut send: F) -> Result<HttpResp, String>
where
    F: FnMut(&str) -> Result<HttpResp, String>,
{
    let mut bearer = tokens.bearer_token()?;
    let mut refreshed = false;
    let mut retries = 0u32;
    loop {
        let resp = send(&bearer)?;
        if resp.status == 401 && !refreshed {
            refreshed = true;
            bearer = tokens.force_refresh_after(&bearer)?;
            continue;
        }
        if matches!(resp.status, 429 | 503) && retries < MAX_TRANSIENT_RETRIES {
            std::thread::sleep(retry_delay(&resp, retries));
            retries += 1;
            continue;
        }
        return Ok(resp);
    }
}

pub(crate) fn retry_transient<F>(mut send: F) -> Result<HttpResp, String>
where
    F: FnMut() -> Result<HttpResp, String>,
{
    let mut retries = 0u32;
    loop {
        let resp = send()?;
        if matches!(resp.status, 429 | 503) && retries < MAX_TRANSIENT_RETRIES {
            std::thread::sleep(retry_delay(&resp, retries));
            retries += 1;
            continue;
        }
        return Ok(resp);
    }
}

fn retry_delay(resp: &HttpResp, attempt: u32) -> Duration {
    if cfg!(test) {
        return Duration::from_millis(5u64 << attempt.min(3));
    }
    if let Some(raw) = resp.header("retry-after")
        && let Ok(secs) = raw.trim().parse::<u64>()
    {
        return Duration::from_secs(secs.clamp(1, 10));
    }
    Duration::from_millis(250u64 << attempt.min(4))
}

#[cfg(test)]
pub(crate) mod mock_http {
    use std::io::{ErrorKind, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::JoinHandle;
    use std::time::Duration;

    pub(crate) struct MockReq {
        pub method: String,
        pub target: String,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl MockReq {
        pub(crate) fn path(&self) -> &str {
            self.target.split_once('?').map_or(self.target.as_str(), |(p, _)| p)
        }

        pub(crate) fn query(&self) -> &str {
            self.target.split_once('?').map_or("", |(_, q)| q)
        }

        pub(crate) fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }
    }

    pub(crate) struct MockResp {
        pub status: u16,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl MockResp {
        pub(crate) fn json(status: u16, body: impl Into<String>) -> Self {
            Self {
                status,
                headers: vec![("Content-Type".into(), "application/json".into())],
                body: body.into().into_bytes(),
            }
        }

        pub(crate) fn bytes(status: u16, body: Vec<u8>) -> Self {
            Self {
                status,
                headers: vec![("Content-Type".into(), "application/octet-stream".into())],
                body,
            }
        }

        pub(crate) fn empty(status: u16) -> Self {
            Self {
                status,
                headers: Vec::new(),
                body: Vec::new(),
            }
        }

        pub(crate) fn with_header(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
            self.headers.push((k.into(), v.into()));
            self
        }
    }

    pub(crate) struct MockServer {
        pub port: u16,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    }

    impl MockServer {
        pub(crate) fn start<F>(handler: F) -> Self
        where
            F: Fn(MockReq) -> MockResp + Send + 'static,
        {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = stop.clone();
            let handle = std::thread::spawn(move || {
                while !stop_bg.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            if stop_bg.load(Ordering::SeqCst) {
                                break;
                            }
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            if let Some(req) = read_mock_req(&mut stream) {
                                let resp = handler(req);
                                let _ = write_mock_resp(&mut stream, &resp);
                            }
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                port,
                stop,
                handle: Some(handle),
            }
        }

        pub(crate) fn base_url(&self) -> String {
            format!("http://127.0.0.1:{}", self.port)
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    fn read_mock_req(stream: &mut TcpStream) -> Option<MockReq> {
        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        let mut header_end = None;
        while header_end.is_none() {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    header_end = raw.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
        let h_end = header_end?;
        let head = String::from_utf8_lossy(&raw[..h_end]);
        let mut lines = head.split("\r\n");
        let first = lines.next()?;
        let mut parts = first.split_whitespace();
        let method = parts.next()?.to_string();
        let target = parts.next()?.to_string();
        let mut headers = Vec::new();
        let mut content_len = 0usize;
        for line in lines {
            if line.is_empty() { break; }
            if let Some((k, v)) = line.split_once(':') {
                let k_trim = k.trim().to_string();
                let v_trim = v.trim().to_string();
                if k_trim.eq_ignore_ascii_case("content-length") {
                    content_len = v_trim.parse().unwrap_or(0);
                }
                headers.push((k_trim, v_trim));
            }
        }
        let mut body = raw[h_end..].to_vec();
        while body.len() < content_len {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => body.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        body.truncate(content_len);
        Some(MockReq { method, target, headers, body })
    }

    fn write_mock_resp(stream: &mut TcpStream, resp: &MockResp) -> std::io::Result<()> {
        let reason = match resp.status {
            200 => "OK",
            201 => "Created",
            202 => "Accepted",
            204 => "No Content",
            302 => "Found",
            308 => "Permanent Redirect",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            409 => "Conflict",
            429 => "Too Many Requests",
            503 => "Service Unavailable",
            _ => "Status",
        };
        let mut head = format!("HTTP/1.1 {} {reason}\r\n", resp.status);
        for (k, v) in &resp.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", resp.body.len()));
        stream.write_all(head.as_bytes())?;
        if !resp.body.is_empty() {
            stream.write_all(&resp.body)?;
        }
        stream.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::mock_http::{MockResp, MockServer};
    use super::*;

    fn send_raw_get(port: u16, path_and_query: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let req = format!("GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn pkce_s256_matches_rfc7636_appendix_b_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(pkce_s256_challenge(verifier), expected);

        let pair = generate_pkce().unwrap();
        assert_eq!(pair.method, "S256");
        assert_eq!(pair.verifier.len(), 43);
        assert_eq!(pair.challenge, pkce_s256_challenge(&pair.verifier));
        assert_ne!(pair.verifier, generate_pkce().unwrap().verifier);
    }

    #[test]
    fn authorize_url_includes_provider_specific_params() {
        let g_app = OAuthAppConfig {
            client_id: "gid-123".into(),
            scopes: vec!["https://www.googleapis.com/auth/drive.file".into()],
            ..Default::default()
        };
        let g_url = build_authorize_url(
            OAuthProvider::GoogleDrive,
            &g_app,
            Some("http://127.0.0.1:41234/callback"),
            "st-1",
            "ch-1",
        )
        .unwrap();
        assert!(g_url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(g_url.contains("access_type=offline"));
        assert!(g_url.contains("prompt=consent"));
        assert!(g_url.contains("code_challenge=ch-1"));
        assert!(g_url.contains("code_challenge_method=S256"));

        let od_app = OAuthAppConfig {
            client_id: "od-456".into(),
            tenant: Some("consumers".into()),
            scopes: vec!["offline_access".into(), "Files.ReadWrite.AppFolder".into()],
            ..Default::default()
        };
        let od_url = build_authorize_url(
            OAuthProvider::OneDrive,
            &od_app,
            Some("http://localhost:41235/callback"),
            "st-2",
            "ch-2",
        )
        .unwrap();
        assert!(od_url.starts_with("https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize?"));
        assert!(od_url.contains("response_mode=query"));

        let dbx_app = OAuthAppConfig {
            client_id: "dbx-789".into(),
            ..Default::default()
        };
        let manual = build_manual_authorize_url(OAuthProvider::Dropbox, &dbx_app).unwrap();
        assert!(manual.authorize_url.starts_with("https://www.dropbox.com/oauth2/authorize?"));
        assert!(manual.authorize_url.contains("token_access_type=offline"));
        assert!(!manual.authorize_url.contains("redirect_uri="));
        assert!(!manual.code_verifier.is_empty());
    }

    #[test]
    fn loopback_roundtrip_accepts_valid_code_and_ignores_favicon() {
        let app = OAuthAppConfig {
            client_id: "client-g".into(),
            ..Default::default()
        };
        let session = start_loopback_session(OAuthProvider::GoogleDrive, &app).unwrap();
        assert!(session.redirect_uri.starts_with("http://127.0.0.1:"));
        let port = session.port;
        let state = session.state.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();

        let t = std::thread::spawn(move || {
            let fav = send_raw_get(port, "/favicon.ico");
            assert!(fav.starts_with("HTTP/1.1 404"));
            let ok = send_raw_get(port, &format!("/callback?code=auth-code-99&state={state}"));
            assert!(ok.starts_with("HTTP/1.1 200"));
            assert!(ok.contains("Connected to Google Drive"));
        });
        let code = session.wait_for_code(5, &cancel_bg).unwrap();
        t.join().unwrap();
        assert_eq!(code, "auth-code-99");
    }

    #[test]
    fn loopback_rejects_state_mismatch_and_provider_error_and_cancel() {
        let app = OAuthAppConfig {
            client_id: "client-od".into(),
            ..Default::default()
        };
        let s1 = start_loopback_session(OAuthProvider::OneDrive, &app).unwrap();
        assert!(s1.redirect_uri.starts_with("http://localhost:"));
        let port1 = s1.port;
        let t1 = std::thread::spawn(move || {
            let resp = send_raw_get(port1, "/callback?code=abc&state=wrong-state");
            assert!(resp.starts_with("HTTP/1.1 400"));
        });
        let err1 = s1.wait_for_code(5, &AtomicBool::new(false)).unwrap_err();
        t1.join().unwrap();
        assert!(err1.contains("state mismatch"), "{err1}");

        let s2 = start_loopback_session(
            OAuthProvider::Dropbox,
            &OAuthAppConfig {
                client_id: "client-dbx".into(),
                redirect_port: Some(0),
                ..Default::default()
            },
        )
        .unwrap();
        let port2 = s2.port;
        let t2 = std::thread::spawn(move || {
            let resp = send_raw_get(port2, "/callback?error=access_denied&error_description=User+cancelled");
            assert!(resp.starts_with("HTTP/1.1 400"));
        });
        let err2 = s2.wait_for_code(5, &AtomicBool::new(false)).unwrap_err();
        t2.join().unwrap();
        assert!(err2.contains("access_denied") && err2.contains("User cancelled"), "{err2}");

        let s3 = start_loopback_session(OAuthProvider::GoogleDrive, &app).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let t3 = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            cancel_bg.store(true, Ordering::SeqCst);
        });
        let err3 = s3.wait_for_code(5, &cancel).unwrap_err();
        t3.join().unwrap();
        assert!(err3.contains("cancelled"), "{err3}");
    }

    #[test]
    fn token_manager_refreshes_expired_token_and_persists_rotated_refresh_token() {
        let server = MockServer::start(|req| {
            let body = String::from_utf8_lossy(&req.body);
            assert_eq!(req.method, "POST");
            assert_eq!(req.path(), "/token");
            assert!(body.contains("grant_type=refresh_token"), "{body}");
            assert!(body.contains("refresh_token=rt-old"), "{body}");
            assert!(body.contains("client_id=cid-1"), "{body}");
            MockResp::json(
                200,
                r#"{"access_token":"at-new","refresh_token":"rt-rotated","expires_in":3600,"token_type":"Bearer"}"#,
            )
        });

        let secrets = SecretStore::memory();
        secrets
            .set_oauth_tokens(
                "bk-1",
                &OAuthTokenSet {
                    access_token: "at-expired".into(),
                    refresh_token: "rt-old".into(),
                    expires_at: 1,
                    token_type: "Bearer".into(),
                    scope: "Files.ReadWrite.AppFolder".into(),
                },
            )
            .unwrap();
        let mgr = TokenManager::new(
            "bk-1",
            OAuthProvider::OneDrive,
            OAuthAppConfig {
                client_id: "cid-1".into(),
                ..Default::default()
            },
            secrets.clone(),
        )
        .with_token_endpoint(format!("{}/token", server.base_url()));

        let tok = mgr.bearer_token().unwrap();
        assert_eq!(tok, "at-new");

        let persisted = secrets.get_oauth_tokens("bk-1").unwrap().unwrap();
        assert_eq!(persisted.access_token, "at-new");
        assert_eq!(persisted.refresh_token, "rt-rotated");
        assert_eq!(persisted.scope, "Files.ReadWrite.AppFolder");
        assert!(persisted.expires_at > crate::time::now());
    }

    #[test]
    fn exchange_code_roundtrip_against_local_token_endpoint() {
        let server = MockServer::start(|req| {
            let body = String::from_utf8_lossy(&req.body);
            assert_eq!(req.method, "POST");
            assert_eq!(req.path(), "/token");
            assert!(body.contains("grant_type=authorization_code"), "{body}");
            assert!(body.contains("code=code-123"), "{body}");
            assert!(body.contains("code_verifier=ver-456"), "{body}");
            assert!(body.contains("client_secret=sec-789"), "{body}");
            MockResp::json(
                200,
                r#"{"access_token":"at-fresh","refresh_token":"rt-fresh","expires_in":7200,"token_type":"Bearer","scope":"drive.file"}"#,
            )
        });

        let app = OAuthAppConfig {
            client_id: "cid-g".into(),
            client_secret: Some("sec-789".into()),
            ..Default::default()
        };
        let tokens = exchange_code_with_endpoint(
            &HttpPool::new(),
            &format!("{}/token", server.base_url()),
            &app,
            "code-123",
            "ver-456",
            Some("http://127.0.0.1:12345/callback"),
        )
        .unwrap();
        assert_eq!(tokens.access_token, "at-fresh");
        assert_eq!(tokens.refresh_token, "rt-fresh");
        assert_eq!(tokens.scope, "drive.file");
        assert!(tokens.expires_at > crate::time::now());
    }

    #[test]
    fn google_drive_default_scopes_use_full_drive_and_appdata_appropriately() {
        assert_eq!(
            OAuthProvider::GoogleDrive.default_scopes(false),
            vec![GOOGLE_DRIVE_SCOPE_FULL.to_string()]
        );
        assert_eq!(
            OAuthProvider::GoogleDrive.default_scopes(true),
            vec![GOOGLE_DRIVE_SCOPE_APPDATA.to_string()]
        );

        let my_cfg = GoogleDriveConfig {
            client_id: "user-client-id".into(),
            use_app_data: false,
            ..Default::default()
        };
        let app_full = OAuthAppConfig::for_google_drive(&my_cfg, Some("user-secret".into()));
        assert_eq!(app_full.client_id, "user-client-id");
        assert_eq!(app_full.client_secret.as_deref(), Some("user-secret"));
        assert_eq!(app_full.scopes, vec![GOOGLE_DRIVE_SCOPE_FULL.to_string()]);
        let url_full = build_authorize_url(
            OAuthProvider::GoogleDrive,
            &app_full,
            Some("http://127.0.0.1:41234/callback"),
            "st",
            "ch",
        )
        .unwrap();
        assert!(url_full.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive&"), "{url_full}");

        let appdata_cfg = GoogleDriveConfig {
            client_id: "user-client-id".into(),
            use_app_data: true,
            ..Default::default()
        };
        let app_hidden = OAuthAppConfig::for_google_drive(&appdata_cfg, None);
        assert_eq!(app_hidden.scopes, vec![GOOGLE_DRIVE_SCOPE_APPDATA.to_string()]);

        assert!(google_drive_token_has_full_scope("https://www.googleapis.com/auth/drive"));
        assert!(google_drive_token_has_full_scope("email https://www.googleapis.com/auth/drive openid"));
        assert!(!google_drive_token_has_full_scope("https://www.googleapis.com/auth/drive.file"));
        assert!(!google_drive_token_has_full_scope("https://www.googleapis.com/auth/drive.appdata"));
        assert!(google_drive_token_has_appdata_scope("https://www.googleapis.com/auth/drive.appdata"));
        assert!(!google_drive_token_has_appdata_scope("https://www.googleapis.com/auth/drive"));
    }
}
