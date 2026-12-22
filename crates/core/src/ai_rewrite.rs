use crate::diff::{self as line_diff, Kind as LineKind};
use crate::editor::core::{Core, DropPlace, Pos, Selection, TITLE};
use crate::model::{Block, BlockId};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use zeroize::Zeroize;

#[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
const KEYCHAIN_SERVICE: &str = "omn-ai-rewrite";

pub const DEFAULT_TIMEOUT_SECS: u64 = 60;
pub const DEFAULT_MAX_TOKENS: u32 = 2048;
pub const MAX_REDIRECTS: usize = 3;
pub const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ERROR_BYTES: u64 = 8 * 1024;
const MAX_SSE_LINE_BYTES: usize = 512 * 1024;
const MAX_CONTEXT_CHARS: usize = 500;
const MAX_DIFF_TOKENS: usize = 4096;
const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiProtocol {
    OpenAi,
    Anthropic,
    Gemini,
}

impl AiProtocol {
    pub const ALL: [AiProtocol; 3] = [AiProtocol::OpenAi, AiProtocol::Anthropic, AiProtocol::Gemini];

    pub fn label(self) -> &'static str {
        match self {
            AiProtocol::OpenAi => "OpenAI",
            AiProtocol::Anthropic => "Anthropic",
            AiProtocol::Gemini => "Gemini",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            AiProtocol::OpenAi => "https://api.openai.com/v1",
            AiProtocol::Anthropic => "https://api.anthropic.com",
            AiProtocol::Gemini => "https://generativelanguage.googleapis.com/v1beta",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            AiProtocol::OpenAi => "gpt-4o-mini",
            AiProtocol::Anthropic => "claude-sonnet-4-20250514",
            AiProtocol::Gemini => "gemini-2.5-flash",
        }
    }
}

fn default_profile_id() -> String {
    "openai".into()
}
fn default_profile_name() -> String {
    "OpenAI".into()
}
fn default_profile_protocol() -> AiProtocol {
    AiProtocol::OpenAi
}
fn default_profile_base_url() -> String {
    AiProtocol::OpenAi.default_base_url().into()
}
fn default_profile_model() -> String {
    AiProtocol::OpenAi.default_model().into()
}
fn default_profile_enabled() -> bool {
    true
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProfile {
    #[serde(default = "default_profile_id")]
    pub id: String,
    #[serde(default = "default_profile_name")]
    pub name: String,
    #[serde(default = "default_profile_protocol")]
    pub protocol: AiProtocol,
    #[serde(default = "default_profile_base_url")]
    pub base_url: String,
    #[serde(default = "default_profile_model")]
    pub model: String,
    #[serde(default, skip_serializing)]
    pub api_key: String,
    #[serde(default = "default_profile_enabled")]
    pub enabled: bool,
}

impl Default for AiProfile {
    fn default() -> Self {
        Self::preset_openai()
    }
}

impl Drop for AiProfile {
    fn drop(&mut self) {
        self.api_key.zeroize();
    }
}

impl fmt::Debug for AiProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key_view = if self.api_key.is_empty() { "<empty>" } else { "[REDACTED]" };
        f.debug_struct("AiProfile")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &key_view)
            .field("enabled", &self.enabled)
            .finish()
    }
}

impl AiProfile {
    pub fn preset_openai() -> Self {
        AiProfile {
            id: "openai".into(),
            name: "OpenAI".into(),
            protocol: AiProtocol::OpenAi,
            base_url: AiProtocol::OpenAi.default_base_url().into(),
            model: AiProtocol::OpenAi.default_model().into(),
            api_key: String::new(),
            enabled: true,
        }
    }

    pub fn preset_anthropic() -> Self {
        AiProfile {
            id: "anthropic".into(),
            name: "Anthropic Claude".into(),
            protocol: AiProtocol::Anthropic,
            base_url: AiProtocol::Anthropic.default_base_url().into(),
            model: AiProtocol::Anthropic.default_model().into(),
            api_key: String::new(),
            enabled: true,
        }
    }

    pub fn preset_gemini() -> Self {
        AiProfile {
            id: "gemini".into(),
            name: "Google Gemini".into(),
            protocol: AiProtocol::Gemini,
            base_url: AiProtocol::Gemini.default_base_url().into(),
            model: AiProtocol::Gemini.default_model().into(),
            api_key: String::new(),
            enabled: true,
        }
    }

    pub fn preset_deepseek() -> Self {
        AiProfile {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            protocol: AiProtocol::OpenAi,
            base_url: "https://api.deepseek.com/v1".into(),
            model: "deepseek-chat".into(),
            api_key: String::new(),
            enabled: true,
        }
    }

    pub fn preset_ollama() -> Self {
        AiProfile {
            id: "ollama".into(),
            name: "Ollama (Local)".into(),
            protocol: AiProtocol::OpenAi,
            base_url: "http://localhost:11434/v1".into(),
            model: "qwen2.5:7b".into(),
            api_key: String::new(),
            enabled: true,
        }
    }

    pub fn preset_lm_studio() -> Self {
        AiProfile {
            id: "lm-studio".into(),
            name: "LM Studio (Local)".into(),
            protocol: AiProtocol::OpenAi,
            base_url: "http://127.0.0.1:1234/v1".into(),
            model: "local-model".into(),
            api_key: String::new(),
            enabled: true,
        }
    }

    pub fn with_api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = key.into();
        self
    }

    pub fn is_local_endpoint(&self) -> bool {
        validate_endpoint_url(&self.base_url).is_ok_and(|u| u.is_loopback)
    }

    pub fn requires_api_key(&self) -> bool {
        !self.is_local_endpoint()
    }

    pub fn validate(&self) -> Result<ValidatedUrl, AiError> {
        let url = validate_endpoint_url(&self.base_url)?;
        if self.model.trim().is_empty() {
            return Err(AiError::InvalidConfig("model name must not be empty".into()));
        }
        if self.requires_api_key() && self.api_key.trim().is_empty() {
            return Err(AiError::MissingApiKey);
        }
        Ok(url)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub enabled: bool,
    pub active_profile_id: Option<String>,
    pub profiles: Vec<AiProfile>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub timeout_secs: u64,
}

impl Default for AiConfig {
    fn default() -> Self {
        AiConfig {
            enabled: false,
            active_profile_id: None,
            profiles: Vec::new(),
            temperature: Some(0.3),
            max_tokens: Some(DEFAULT_MAX_TOKENS),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

impl AiConfig {
    pub fn active_profile(&self) -> Option<&AiProfile> {
        if !self.enabled {
            return None;
        }
        if let Some(id) = &self.active_profile_id
            && let Some(p) = self.profiles.iter().find(|p| p.id == *id && p.enabled)
        {
            return Some(p);
        }
        self.profiles.iter().find(|p| p.enabled)
    }

    pub fn selected_profile(&self) -> Option<&AiProfile> {
        if let Some(id) = &self.active_profile_id
            && let Some(p) = self.profiles.iter().find(|p| p.id == *id)
        {
            return Some(p);
        }
        self.profiles.first()
    }

    pub fn selected_profile_mut(&mut self) -> Option<&mut AiProfile> {
        let idx = self
            .active_profile_id
            .as_ref()
            .and_then(|id| self.profiles.iter().position(|p| p.id == *id))
            .or_else(|| (!self.profiles.is_empty()).then_some(0))?;
        self.profiles.get_mut(idx)
    }

    pub fn add_profile(&mut self, mut profile: AiProfile) -> String {
        let base = if profile.id.trim().is_empty() { "profile".to_string() } else { profile.id.clone() };
        let mut id = base.clone();
        let mut n = 2usize;
        while self.profiles.iter().any(|p| p.id == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        profile.id = id.clone();
        self.profiles.push(profile);
        self.active_profile_id = Some(id.clone());
        id
    }

    pub fn remove_profile(&mut self, id: &str) -> bool {
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        if self.active_profile_id.as_deref() == Some(id) {
            self.active_profile_id = self.profiles.first().map(|p| p.id.clone());
        }
        self.profiles.len() != before
    }

    pub fn is_ready(&self) -> bool {
        self.active_profile().is_some_and(|p| p.validate().is_ok())
    }
}

pub struct AiConfigStore {
    pub config_dir: PathBuf,
    pub secret_dir: PathBuf,
    pub keychain: bool,
}

impl AiConfigStore {
    pub fn default_store() -> Self {
        AiConfigStore {
            config_dir: crate::app_dirs::config_root().join("settings"),
            secret_dir: crate::app_dirs::local_root().join("ai"),
            keychain: !cfg!(test),
        }
    }

    pub fn in_dir(dir: &Path, keychain: bool) -> Self {
        AiConfigStore {
            config_dir: dir.join("settings"),
            secret_dir: dir.join("ai"),
            keychain,
        }
    }

    fn config_path(&self) -> PathBuf {
        self.config_dir.join("ai_rewrite.json")
    }

    fn key_file(&self, profile_id: &str) -> PathBuf {
        self.secret_dir.join("keys").join(crate::sync_base::blob_sha(profile_id.as_bytes()))
    }

    #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
    fn keychain_entry(&self, profile_id: &str) -> Option<keyring::Entry> {
        if self.keychain {
            keyring::Entry::new(KEYCHAIN_SERVICE, profile_id).ok()
        } else {
            None
        }
    }

    #[cfg(any(target_family = "wasm", target_os = "ios", target_os = "android"))]
    fn keychain_entry(&self, _profile_id: &str) -> Option<NoKeychain> {
        None
    }

    pub fn load_api_key(&self, profile_id: &str) -> String {
        if let Some(entry) = self.keychain_entry(profile_id)
            && let Ok(secret) = entry.get_password()
            && !secret.is_empty()
        {
            return secret;
        }
        crate::vfs::read_to_string(self.key_file(profile_id))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_default()
    }

    pub fn save_api_key(&self, profile_id: &str, api_key: &str) -> anyhow::Result<()> {
        let trimmed = api_key.trim();
        if trimmed.is_empty() {
            self.delete_api_key(profile_id);
            return Ok(());
        }
        if let Some(entry) = self.keychain_entry(profile_id)
            && entry.set_password(trimmed).is_ok()
        {
            let _ = crate::vfs::remove_file(self.key_file(profile_id));
            return Ok(());
        }
        let path = self.key_file(profile_id);
        if let Some(parent) = path.parent() {
            crate::vfs::create_dir_all(parent)?;
        }
        crate::store::write_atomic(&path, trimmed.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn delete_api_key(&self, profile_id: &str) {
        if let Some(entry) = self.keychain_entry(profile_id) {
            let _ = entry.delete_credential();
        }
        let _ = crate::vfs::remove_file(self.key_file(profile_id));
    }

    pub fn load(&self) -> AiConfig {
        let mut cfg: AiConfig = crate::vfs::read(self.config_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        for profile in &mut cfg.profiles {
            if profile.api_key.is_empty() {
                profile.api_key = self.load_api_key(&profile.id);
            }
        }
        cfg
    }

    pub fn save(&self, cfg: &AiConfig) -> anyhow::Result<()> {
        crate::vfs::create_dir_all(&self.config_dir)?;
        let bytes = serde_json::to_vec_pretty(cfg)?;
        crate::store::write_atomic(&self.config_path(), &bytes)?;
        for profile in &cfg.profiles {
            self.save_api_key(&profile.id, &profile.api_key)?;
        }
        Ok(())
    }
}

#[cfg(any(target_family = "wasm", target_os = "ios", target_os = "android"))]
struct NoKeychain;
#[cfg(any(target_family = "wasm", target_os = "ios", target_os = "android"))]
impl NoKeychain {
    fn get_password(&self) -> anyhow::Result<String> {
        anyhow::bail!("no keychain")
    }
    fn set_password(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no keychain")
    }
    fn delete_credential(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiError {
    Disabled,
    NoProfile,
    MissingApiKey,
    EmptySelection,
    EmptyInstruction,
    InvalidConfig(String),
    InsecureUrl(String),
    RedirectRejected(String),
    Auth(String),
    RateLimited(String),
    Http { status: u16, message: String },
    Network(String),
    Parse(String),
    ResponseTooLarge,
    Cancelled,
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AiError::Disabled => write!(f, "AI rewrite is disabled in settings"),
            AiError::NoProfile => write!(f, "No enabled AI provider profile configured"),
            AiError::MissingApiKey => write!(f, "API key is required for this provider"),
            AiError::EmptySelection => write!(f, "Select text before running AI rewrite"),
            AiError::EmptyInstruction => write!(f, "Enter an instruction before running AI rewrite"),
            AiError::InvalidConfig(m) => write!(f, "Invalid AI configuration: {m}"),
            AiError::InsecureUrl(m) => write!(f, "Blocked insecure endpoint URL: {m}"),
            AiError::RedirectRejected(m) => write!(f, "Blocked unsafe redirect: {m}"),
            AiError::Auth(m) => write!(f, "Authentication failed: {m}"),
            AiError::RateLimited(m) => write!(f, "Rate limited: {m}"),
            AiError::Http { status, message } => write!(f, "HTTP {status}: {message}"),
            AiError::Network(m) => write!(f, "Network error: {m}"),
            AiError::Parse(m) => write!(f, "Stream parse error: {m}"),
            AiError::ResponseTooLarge => write!(f, "AI response exceeded safety size limit"),
            AiError::Cancelled => write!(f, "Request cancelled"),
        }
    }
}

impl std::error::Error for AiError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedUrl {
    pub normalized: String,
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub path: String,
    pub is_https: bool,
    pub is_loopback: bool,
}

impl ValidatedUrl {
    pub fn origin_key(&self) -> String {
        let default_port = if self.is_https { 443 } else { 80 };
        format!("{}://{}:{}", self.scheme, self.host, self.port.unwrap_or(default_port))
    }
}

fn is_loopback_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" {
        return true;
    }
    if let Ok(ip) = lower.parse::<Ipv4Addr>() {
        return ip.is_loopback();
    }
    let bare = lower.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(&lower);
    if let Ok(ip) = bare.parse::<Ipv6Addr>() {
        return ip.is_loopback();
    }
    false
}

fn is_blocked_ssrf_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if let Ok(ip) = lower.parse::<Ipv4Addr>() {
        return ip.is_unspecified() || ip.is_link_local() || ip.is_broadcast() || ip.is_multicast();
    }
    let bare = lower.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(&lower);
    if let Ok(ip) = bare.parse::<Ipv6Addr>() {
        if ip.is_unspecified() || ip.is_multicast() {
            return true;
        }
        let segs = ip.segments();
        let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
        let is_aws_meta = segs[0] == 0xfd00 && segs[1] == 0x0ec2 && segs[7] == 0x0254;
        if let Some(v4) = ip.to_ipv4_mapped()
            && (v4.is_unspecified() || v4.is_link_local() || v4.is_broadcast() || v4.is_multicast())
        {
            return true;
        }
        return is_link_local || is_aws_meta;
    }
    false
}

fn parse_authority(authority: &str) -> Result<(String, Option<u16>), AiError> {
    if authority.is_empty() {
        return Err(AiError::InsecureUrl("missing host".into()));
    }
    if authority.contains('@') {
        return Err(AiError::InsecureUrl("credentials in URL authority are not allowed".into()));
    }
    if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            return Err(AiError::InsecureUrl("unterminated IPv6 host".into()));
        };
        let host = &authority[..=end];
        let bare = &authority[1..end];
        if bare.parse::<Ipv6Addr>().is_err() {
            return Err(AiError::InsecureUrl("invalid IPv6 address".into()));
        }
        let rest = &authority[end + 1..];
        let port = if rest.is_empty() {
            None
        } else if let Some(p) = rest.strip_prefix(':') {
            let parsed = p.parse::<u16>().map_err(|_| AiError::InsecureUrl("invalid port".into()))?;
            if parsed == 0 {
                return Err(AiError::InsecureUrl("port 0 is not allowed".into()));
            }
            Some(parsed)
        } else {
            return Err(AiError::InsecureUrl("malformed host authority".into()));
        };
        return Ok((host.to_ascii_lowercase(), port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => {
            if h.contains(':') {
                return Err(AiError::InsecureUrl("IPv6 literals must be bracketed".into()));
            }
            let parsed = p.parse::<u16>().map_err(|_| AiError::InsecureUrl("invalid port".into()))?;
            if parsed == 0 {
                return Err(AiError::InsecureUrl("port 0 is not allowed".into()));
            }
            (h, Some(parsed))
        }
        None => (authority, None),
    };
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err(AiError::InsecureUrl("invalid host name".into()));
    }
    Ok((host.to_ascii_lowercase(), port))
}

pub fn validate_endpoint_url(raw: &str) -> Result<ValidatedUrl, AiError> {
    validate_url_internal(raw, false)
}

fn validate_url_internal(raw: &str, allow_query: bool) -> Result<ValidatedUrl, AiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AiError::InsecureUrl("URL must not be empty".into()));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AiError::InsecureUrl("URL contains whitespace or control characters".into()));
    }
    if trimmed.contains('#') {
        return Err(AiError::InsecureUrl("URL fragments are not allowed".into()));
    }
    if !allow_query && trimmed.contains('?') {
        return Err(AiError::InsecureUrl("base URL must not contain query parameters".into()));
    }
    let Some((raw_scheme, rest)) = trimmed.split_once("://") else {
        return Err(AiError::InsecureUrl("URL must specify https:// or local http:// scheme".into()));
    };
    let scheme = raw_scheme.to_ascii_lowercase();
    let is_https = match scheme.as_str() {
        "https" => true,
        "http" => false,
        _ => return Err(AiError::InsecureUrl(format!("unsupported scheme '{scheme}'"))),
    };
    let split_idx = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..split_idx];
    let tail = &rest[split_idx..];
    if tail.contains('\\') {
        return Err(AiError::InsecureUrl("backslashes are not allowed in URL".into()));
    }
    let (host, port) = parse_authority(authority)?;
    if is_blocked_ssrf_host(&host) {
        return Err(AiError::InsecureUrl(format!("host '{host}' is blocked")));
    }
    let is_loopback = is_loopback_host(&host);
    if !is_https && !is_loopback {
        return Err(AiError::InsecureUrl(format!(
            "plain HTTP is only allowed for localhost/127.0.0.1/[::1], got '{host}'"
        )));
    }
    let (path_part, query_part) = match tail.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (tail, None),
    };
    let clean_path = if path_part.is_empty() || path_part == "/" {
        String::new()
    } else {
        path_part.trim_end_matches('/').to_string()
    };
    let port_str = port.map(|p| format!(":{p}")).unwrap_or_default();
    let normalized = match query_part {
        Some(q) => format!("{scheme}://{host}{port_str}{clean_path}?{q}"),
        None => format!("{scheme}://{host}{port_str}{clean_path}"),
    };
    Ok(ValidatedUrl {
        normalized,
        scheme,
        host,
        port,
        path: clean_path,
        is_https,
        is_loopback,
    })
}

pub fn validate_redirect(from: &ValidatedUrl, location: &str) -> Result<ValidatedUrl, AiError> {
    let loc = location.trim();
    if loc.is_empty() {
        return Err(AiError::RedirectRejected("empty redirect location".into()));
    }
    let resolved = if loc.starts_with('/') && !loc.starts_with("//") {
        let port_str = from.port.map(|p| format!(":{p}")).unwrap_or_default();
        format!("{}://{}{}{}", from.scheme, from.host, port_str, loc)
    } else {
        loc.to_string()
    };
    let next = validate_url_internal(&resolved, true).map_err(|e| AiError::RedirectRejected(e.to_string()))?;
    if from.is_https && !next.is_https {
        return Err(AiError::RedirectRejected("HTTPS to HTTP downgrade is forbidden".into()));
    }
    if !from.is_loopback && next.is_loopback {
        return Err(AiError::RedirectRejected("remote endpoint cannot redirect to loopback".into()));
    }
    Ok(next)
}

pub fn build_endpoint_url(profile: &AiProfile, stream: bool) -> Result<ValidatedUrl, AiError> {
    let base = validate_endpoint_url(&profile.base_url)?;
    let model = profile.model.trim();
    if model.is_empty() {
        return Err(AiError::InvalidConfig("model name must not be empty".into()));
    }
    let root = base.normalized.trim_end_matches('/');
    let full = match profile.protocol {
        AiProtocol::OpenAi => {
            if root.ends_with("/chat/completions") {
                root.to_string()
            } else if root.ends_with("/v1") {
                format!("{root}/chat/completions")
            } else {
                format!("{root}/v1/chat/completions")
            }
        }
        AiProtocol::Anthropic => {
            if root.ends_with("/messages") {
                root.to_string()
            } else if root.ends_with("/v1") {
                format!("{root}/messages")
            } else {
                format!("{root}/v1/messages")
            }
        }
        AiProtocol::Gemini => {
            if root.contains(":generateContent") || root.contains(":streamGenerateContent") {
                root.to_string()
            } else {
                let clean_model = model.strip_prefix("models/").unwrap_or(model);
                if clean_model.contains(['/', '?', '#', ' ', '\\']) {
                    return Err(AiError::InvalidConfig("model name contains invalid path characters".into()));
                }
                let action = if stream { "streamGenerateContent?alt=sse" } else { "generateContent" };
                if root.ends_with("/v1beta") || root.ends_with("/v1") {
                    format!("{root}/models/{clean_model}:{action}")
                } else {
                    format!("{root}/v1beta/models/{clean_model}:{action}")
                }
            }
        }
    };
    validate_url_internal(&full, true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tone {
    Professional,
    Casual,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TranslateTarget {
    AutoZhEn,
    Chinese,
    English,
    Japanese,
    Korean,
    Custom(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RewriteAction {
    Polish,
    FixGrammar,
    Concise,
    Expand,
    Summarize,
    Translate(TranslateTarget),
    ChangeTone(Tone),
    Custom(String),
}

impl RewriteAction {
    pub fn quick_presets() -> Vec<RewriteAction> {
        vec![
            RewriteAction::Polish,
            RewriteAction::FixGrammar,
            RewriteAction::Concise,
            RewriteAction::Expand,
            RewriteAction::Summarize,
            RewriteAction::Translate(TranslateTarget::AutoZhEn),
            RewriteAction::ChangeTone(Tone::Professional),
            RewriteAction::ChangeTone(Tone::Casual),
        ]
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            RewriteAction::Polish => "润色优化",
            RewriteAction::FixGrammar => "纠错校对",
            RewriteAction::Concise => "精简提炼",
            RewriteAction::Expand => "扩写丰富",
            RewriteAction::Summarize => "总结要点",
            RewriteAction::Translate(TranslateTarget::AutoZhEn) => "中↔英翻译",
            RewriteAction::Translate(TranslateTarget::Chinese) => "译为中文",
            RewriteAction::Translate(TranslateTarget::English) => "译为英文",
            RewriteAction::Translate(TranslateTarget::Japanese) => "译为日文",
            RewriteAction::Translate(TranslateTarget::Korean) => "译为韩文",
            RewriteAction::Translate(TranslateTarget::Custom(_)) => "翻译",
            RewriteAction::ChangeTone(Tone::Professional) => "专业语气",
            RewriteAction::ChangeTone(Tone::Casual) => "轻松语气",
            RewriteAction::Custom(_) => "自定义指令",
        }
    }

    pub fn label_en(&self) -> &'static str {
        match self {
            RewriteAction::Polish => "Polish",
            RewriteAction::FixGrammar => "Fix Grammar",
            RewriteAction::Concise => "Concise",
            RewriteAction::Expand => "Expand",
            RewriteAction::Summarize => "Summarize",
            RewriteAction::Translate(TranslateTarget::AutoZhEn) => "Translate ZH↔EN",
            RewriteAction::Translate(TranslateTarget::Chinese) => "To Chinese",
            RewriteAction::Translate(TranslateTarget::English) => "To English",
            RewriteAction::Translate(TranslateTarget::Japanese) => "To Japanese",
            RewriteAction::Translate(TranslateTarget::Korean) => "To Korean",
            RewriteAction::Translate(TranslateTarget::Custom(_)) => "Translate",
            RewriteAction::ChangeTone(Tone::Professional) => "Professional",
            RewriteAction::ChangeTone(Tone::Casual) => "Casual",
            RewriteAction::Custom(_) => "Custom",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteRequest {
    pub selection: String,
    pub action: RewriteAction,
    pub context_before: Option<String>,
    pub context_after: Option<String>,
    pub preserve_markdown: bool,
}

impl RewriteRequest {
    pub fn new(selection: impl Into<String>, action: RewriteAction) -> Self {
        RewriteRequest {
            selection: selection.into(),
            action,
            context_before: None,
            context_after: None,
            preserve_markdown: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptMessages {
    pub system: String,
    pub user: String,
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{3134F}'
    )
}

fn contains_majority_cjk(text: &str) -> bool {
    let mut cjk = 0usize;
    let mut latin = 0usize;
    for c in text.chars() {
        if is_cjk_char(c) {
            cjk += 1;
        } else if c.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    cjk > 0 && cjk * 3 >= latin
}

fn truncate_tail_chars(s: &str, max_chars: usize) -> &str {
    let count = s.chars().count();
    if count <= max_chars {
        return s;
    }
    let skip = count - max_chars;
    s.char_indices().nth(skip).map_or("", |(idx, _)| &s[idx..])
}

fn truncate_head_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

pub fn build_prompt(req: &RewriteRequest) -> Result<PromptMessages, AiError> {
    if req.selection.trim().is_empty() {
        return Err(AiError::EmptySelection);
    }
    let directive = match &req.action {
        RewriteAction::Polish => {
            "Polish and improve the writing for clarity, flow, and natural phrasing while preserving the original meaning and language.".to_string()
        }
        RewriteAction::FixGrammar => {
            "Fix spelling, grammar, punctuation, and awkward phrasing with minimal changes to tone, structure, and meaning.".to_string()
        }
        RewriteAction::Concise => {
            "Make the text significantly more concise and direct while retaining all essential information and original language.".to_string()
        }
        RewriteAction::Expand => {
            "Expand and enrich the text with helpful clarity, supporting detail, and smooth transitions while staying faithful to the original intent and language.".to_string()
        }
        RewriteAction::Summarize => {
            "Summarize the key points clearly and concisely in the same language as the input.".to_string()
        }
        RewriteAction::Translate(target) => match target {
            TranslateTarget::AutoZhEn => {
                if contains_majority_cjk(&req.selection) {
                    "Translate the text into natural, idiomatic English.".to_string()
                } else {
                    "Translate the text into natural, idiomatic Simplified Chinese.".to_string()
                }
            }
            TranslateTarget::Chinese => "Translate the text into natural, idiomatic Simplified Chinese.".to_string(),
            TranslateTarget::English => "Translate the text into natural, idiomatic English.".to_string(),
            TranslateTarget::Japanese => "Translate the text into natural, idiomatic Japanese.".to_string(),
            TranslateTarget::Korean => "Translate the text into natural, idiomatic Korean.".to_string(),
            TranslateTarget::Custom(lang) => {
                let l = lang.trim();
                if l.is_empty() {
                    return Err(AiError::EmptyInstruction);
                }
                format!("Translate the text into natural, idiomatic {l}.")
            }
        },
        RewriteAction::ChangeTone(Tone::Professional) => {
            "Rewrite the text in a clear, polished, professional tone while keeping the same meaning and language.".to_string()
        }
        RewriteAction::ChangeTone(Tone::Casual) => {
            "Rewrite the text in a friendly, relaxed, conversational tone while keeping the same meaning and language.".to_string()
        }
        RewriteAction::Custom(instr) => {
            let trimmed = instr.trim();
            if trimmed.is_empty() {
                return Err(AiError::EmptyInstruction);
            }
            format!("Follow this user instruction strictly: {trimmed}")
        }
    };

    let markdown_rule = if req.preserve_markdown {
        "Preserve existing Markdown formatting, links, inline code, and math expressions unless the instruction asks to change structure."
    } else {
        "Return clean plain text without adding Markdown syntax."
    };

    let system = format!(
        "You are an inline writing assistant inside a local-first notes editor. \
         Output ONLY the rewritten replacement for the content inside <selection>...</selection>. \
         Do not include greetings, explanations, quotes, or wrapping code fences around your answer. \
         Never repeat content from <context_before> or <context_after>. {markdown_rule}"
    );

    let mut user = format!("Task: {directive}\n");
    if let Some(before) = req.context_before.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let clip = truncate_tail_chars(before, MAX_CONTEXT_CHARS);
        user.push_str("\n<context_before>\n");
        user.push_str(clip);
        user.push_str("\n</context_before>\n");
    }
    user.push_str("\n<selection>\n");
    user.push_str(&req.selection);
    user.push_str("\n</selection>\n");
    if let Some(after) = req.context_after.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let clip = truncate_head_chars(after, MAX_CONTEXT_CHARS);
        user.push_str("\n<context_after>\n");
        user.push_str(clip);
        user.push_str("\n</context_after>\n");
    }

    Ok(PromptMessages { system, user })
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreparedHttpRequest {
    pub url: ValidatedUrl,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub fn build_provider_request(
    profile: &AiProfile,
    config: &AiConfig,
    messages: &PromptMessages,
    stream: bool,
) -> Result<PreparedHttpRequest, AiError> {
    profile.validate()?;
    let url = build_endpoint_url(profile, stream)?;
    let temp = config.temperature.map(|t| t.clamp(0.0, 2.0));
    let max_tokens = config.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS).clamp(1, 32768);
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if stream {
        headers.push(("Accept".to_string(), "text/event-stream".to_string()));
    }
    let body_value = match profile.protocol {
        AiProtocol::OpenAi => {
            if !profile.api_key.trim().is_empty() {
                headers.push(("Authorization".into(), format!("Bearer {}", profile.api_key.trim())));
            }
            let mut obj = serde_json::json!({
                "model": profile.model.trim(),
                "stream": stream,
                "messages": [
                    { "role": "system", "content": messages.system },
                    { "role": "user", "content": messages.user }
                ]
            });
            if let Some(t) = temp {
                obj["temperature"] = serde_json::json!(t);
            }
            if let Some(mt) = config.max_tokens {
                obj["max_tokens"] = serde_json::json!(mt.clamp(1, 32768));
            }
            obj
        }
        AiProtocol::Anthropic => {
            if !profile.api_key.trim().is_empty() {
                headers.push(("x-api-key".into(), profile.api_key.trim().to_string()));
            }
            headers.push(("anthropic-version".into(), ANTHROPIC_VERSION.into()));
            let mut obj = serde_json::json!({
                "model": profile.model.trim(),
                "max_tokens": max_tokens,
                "stream": stream,
                "system": messages.system,
                "messages": [
                    { "role": "user", "content": messages.user }
                ]
            });
            if let Some(t) = temp {
                obj["temperature"] = serde_json::json!(t.clamp(0.0, 1.0));
            }
            obj
        }
        AiProtocol::Gemini => {
            if !profile.api_key.trim().is_empty() {
                headers.push(("x-goog-api-key".into(), profile.api_key.trim().to_string()));
            }
            let mut gen_cfg = serde_json::Map::new();
            if let Some(t) = temp {
                gen_cfg.insert("temperature".into(), serde_json::json!(t));
            }
            gen_cfg.insert("maxOutputTokens".into(), serde_json::json!(max_tokens));
            serde_json::json!({
                "systemInstruction": {
                    "parts": [{ "text": messages.system }]
                },
                "contents": [
                    {
                        "role": "user",
                        "parts": [{ "text": messages.user }]
                    }
                ],
                "generationConfig": serde_json::Value::Object(gen_cfg)
            })
        }
    };
    let body = serde_json::to_vec(&body_value).map_err(|e| AiError::Parse(e.to_string()))?;
    Ok(PreparedHttpRequest { url, headers, body })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SseEvent {
    Delta(String),
    Done,
    Ignore,
    Error(String),
}

pub fn parse_openai_sse_data(data: &str) -> Result<SseEvent, AiError> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(SseEvent::Ignore);
    }
    if trimmed == "[DONE]" {
        return Ok(SseEvent::Done);
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| AiError::Parse(e.to_string()))?;
    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| err.to_string());
        return Ok(SseEvent::Error(msg));
    }
    if let Some(choice) = val.get("choices").and_then(|c| c.get(0)) {
        if let Some(text) = choice.get("delta").and_then(|d| d.get("content")).and_then(|c| c.as_str())
            && !text.is_empty()
        {
            return Ok(SseEvent::Delta(text.to_string()));
        }
        if let Some(text) = choice.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_str())
            && !text.is_empty()
        {
            return Ok(SseEvent::Delta(text.to_string()));
        }
        if let Some(text) = choice.get("text").and_then(|c| c.as_str())
            && !text.is_empty()
        {
            return Ok(SseEvent::Delta(text.to_string()));
        }
    }
    Ok(SseEvent::Ignore)
}

pub fn parse_anthropic_sse_data(event_name: Option<&str>, data: &str) -> Result<SseEvent, AiError> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(SseEvent::Ignore);
    }
    if event_name == Some("message_stop") {
        return Ok(SseEvent::Done);
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| AiError::Parse(e.to_string()))?;
    let ty = val.get("type").and_then(|v| v.as_str()).or(event_name);
    match ty {
        Some("content_block_delta") => {
            if let Some(delta) = val.get("delta") {
                let kind = delta.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if (kind == "text_delta" || kind.is_empty())
                    && let Some(text) = delta.get("text").and_then(|v| v.as_str())
                    && !text.is_empty()
                {
                    return Ok(SseEvent::Delta(text.to_string()));
                }
            }
            Ok(SseEvent::Ignore)
        }
        Some("message_stop") => Ok(SseEvent::Done),
        Some("error") => {
            let msg = val
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| trimmed.to_string());
            Ok(SseEvent::Error(msg))
        }
        Some("message") => {
            if let Some(parts) = val.get("content").and_then(|c| c.as_array()) {
                let mut combined = String::new();
                for part in parts {
                    if part.get("type").and_then(|v| v.as_str()) == Some("text")
                        && let Some(t) = part.get("text").and_then(|v| v.as_str())
                    {
                        combined.push_str(t);
                    }
                }
                if !combined.is_empty() {
                    return Ok(SseEvent::Delta(combined));
                }
            }
            Ok(SseEvent::Ignore)
        }
        _ => Ok(SseEvent::Ignore),
    }
}

fn extract_gemini_text(val: &serde_json::Value) -> Result<Option<String>, String> {
    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| err.to_string());
        return Err(msg);
    }
    if let Some(parts) = val
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
    {
        let mut combined = String::new();
        for part in parts {
            if part.get("thought").and_then(|v| v.as_bool()) == Some(true) {
                continue;
            }
            if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                combined.push_str(text);
            }
        }
        if !combined.is_empty() {
            return Ok(Some(combined));
        }
    }
    Ok(None)
}

pub fn parse_gemini_sse_data(data: &str) -> Result<SseEvent, AiError> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(SseEvent::Ignore);
    }
    if trimmed == "[DONE]" {
        return Ok(SseEvent::Done);
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| AiError::Parse(e.to_string()))?;
    if let Some(arr) = val.as_array() {
        let mut combined = String::new();
        for item in arr {
            match extract_gemini_text(item) {
                Ok(Some(t)) => combined.push_str(&t),
                Ok(None) => {}
                Err(msg) => return Ok(SseEvent::Error(msg)),
            }
        }
        return Ok(if combined.is_empty() { SseEvent::Ignore } else { SseEvent::Delta(combined) });
    }
    match extract_gemini_text(&val) {
        Ok(Some(t)) => Ok(SseEvent::Delta(t)),
        Ok(None) => Ok(SseEvent::Ignore),
        Err(msg) => Ok(SseEvent::Error(msg)),
    }
}

pub fn parse_protocol_sse(protocol: AiProtocol, event_name: Option<&str>, data: &str) -> Result<SseEvent, AiError> {
    match protocol {
        AiProtocol::OpenAi => parse_openai_sse_data(data),
        AiProtocol::Anthropic => parse_anthropic_sse_data(event_name, data),
        AiProtocol::Gemini => parse_gemini_sse_data(data),
    }
}

fn read_bounded_line<R: BufRead>(reader: &mut R, buf: &mut Vec<u8>, max_bytes: usize) -> Result<usize, AiError> {
    buf.clear();
    let mut total = 0usize;
    loop {
        let available = match reader.fill_buf() {
            Ok(slice) => slice,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(AiError::Network(e.to_string())),
        };
        if available.is_empty() {
            return Ok(total);
        }
        let newline = available.iter().position(|&b| b == b'\n');
        let take = newline.map_or(available.len(), |i| i + 1);
        if total + take > max_bytes {
            return Err(AiError::ResponseTooLarge);
        }
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        total += take;
        if newline.is_some() {
            return Ok(total);
        }
    }
}

pub fn consume_sse_stream<R: BufRead>(
    protocol: AiProtocol,
    mut reader: R,
    cancel: &AtomicBool,
    on_delta: &mut dyn FnMut(&str),
) -> Result<String, AiError> {
    let mut full = String::new();
    let mut line_buf = Vec::with_capacity(1024);
    let mut event_name: Option<String> = None;
    let mut data_lines: Vec<String> = Vec::new();
    let mut non_sse_buf = String::new();
    let mut saw_sse_field = false;
    let mut total_bytes: u64 = 0;

    let flush_event = |ev: &mut Option<String>, data: &mut Vec<String>, out: &mut String, cb: &mut dyn FnMut(&str)| -> Result<bool, AiError> {
        if data.is_empty() {
            *ev = None;
            return Ok(false);
        }
        let payload = data.join("\n");
        data.clear();
        let name = ev.take();
        match parse_protocol_sse(protocol, name.as_deref(), &payload) {
            Ok(SseEvent::Delta(chunk)) => {
                out.push_str(&chunk);
                cb(&chunk);
                Ok(false)
            }
            Ok(SseEvent::Done) => Ok(true),
            Ok(SseEvent::Ignore) => Ok(false),
            Ok(SseEvent::Error(msg)) => Err(AiError::Http { status: 200, message: msg }),
            Err(_) if !out.is_empty() => Ok(false),
            Err(err) => Err(err),
        }
    };

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let n = read_bounded_line(&mut reader, &mut line_buf, MAX_SSE_LINE_BYTES)?;
        if n == 0 {
            break;
        }
        total_bytes = total_bytes.saturating_add(n as u64);
        if total_bytes > MAX_RESPONSE_BYTES {
            return Err(AiError::ResponseTooLarge);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let raw_line = String::from_utf8_lossy(&line_buf);
        let line = raw_line.trim_end_matches(['\r', '\n']);

        if line.is_empty() {
            if flush_event(&mut event_name, &mut data_lines, &mut full, on_delta)? {
                return Ok(full);
            }
            continue;
        }
        if line.starts_with(':') {
            saw_sse_field = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("event:") {
            saw_sse_field = true;
            event_name = Some(rest.trim().to_string());
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            saw_sse_field = true;
            let value = rest.strip_prefix(' ').unwrap_or(rest);
            data_lines.push(value.to_string());
            continue;
        }
        if line.starts_with("id:") || line.starts_with("retry:") {
            saw_sse_field = true;
            continue;
        }
        if !saw_sse_field {
            non_sse_buf.push_str(line);
            non_sse_buf.push('\n');
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    if !data_lines.is_empty() {
        let _ = flush_event(&mut event_name, &mut data_lines, &mut full, on_delta)?;
        return Ok(full);
    }
    if !saw_sse_field && !non_sse_buf.trim().is_empty() {
        match parse_protocol_sse(protocol, None, non_sse_buf.trim())? {
            SseEvent::Delta(chunk) => {
                full.push_str(&chunk);
                on_delta(&chunk);
            }
            SseEvent::Error(msg) => return Err(AiError::Http { status: 200, message: msg }),
            SseEvent::Done | SseEvent::Ignore => {}
        }
    }
    Ok(full)
}

fn redact_secret(mut msg: String, secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.len() >= 4 && msg.contains(trimmed) {
        msg = msg.replace(trimmed, "[REDACTED]");
    }
    msg
}

fn extract_http_error_message(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "empty error response".into();
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(m) = val.get("error").and_then(|e| e.get("message")).and_then(|v| v.as_str()) {
            return m.to_string();
        }
        if let Some(m) = val.get("message").and_then(|v| v.as_str()) {
            return m.to_string();
        }
        if let Some(m) = val.get("detail").and_then(|v| v.as_str()) {
            return m.to_string();
        }
    }
    truncate_head_chars(trimmed, 300).to_string()
}

fn is_sensitive_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("x-api-key")
        || name.eq_ignore_ascii_case("x-goog-api-key")
}

pub type CancelToken = Arc<AtomicBool>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    Delta(String),
    Done { full_text: String },
    Cancelled,
    Error(AiError),
}

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
fn build_ureq_agent(url: &ValidatedUrl, timeout_secs: u64, proxy_url: Option<&str>) -> Result<ureq::Agent, AiError> {
    let timeout = timeout_secs.clamp(5, 600);
    let global = timeout.saturating_mul(3).max(180);
    let proxy = match proxy_url {
        Some(p) if !url.is_loopback => Some(ureq::Proxy::new(p).map_err(|e| AiError::Network(e.to_string()))?),
        _ => None,
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(!url.is_loopback)
        .max_redirects(0)
        .proxy(proxy)
        .timeout_connect(Some(std::time::Duration::from_secs(10)))
        .timeout_per_read(Some(std::time::Duration::from_secs(timeout.min(30))))
        .timeout_per_write(Some(std::time::Duration::from_secs(30)))
        .timeout_global(Some(std::time::Duration::from_secs(global)))
        .user_agent(concat!("Oh My Notes/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    Ok(agent)
}

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
pub fn stream_rewrite(
    config: &AiConfig,
    req: &RewriteRequest,
    cancel: &AtomicBool,
    on_delta: &mut dyn FnMut(&str),
) -> Result<String, AiError> {
    if !config.enabled {
        return Err(AiError::Disabled);
    }
    let profile = config.active_profile().ok_or(AiError::NoProfile)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    let messages = build_prompt(req)?;
    let prepared = build_provider_request(profile, config, &messages, true)?;
    let initial_origin = prepared.url.origin_key();
    let mut current_url = prepared.url.clone();
    let mut redirects = 0usize;

    let proxy_ways: Vec<Option<String>> = if current_url.is_loopback {
        vec![None]
    } else {
        crate::remote::proxy::route().ways()
    };

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let same_origin = current_url.origin_key() == initial_origin;
        let mut last_net_err: Option<AiError> = None;
        let mut response_opt = None;

        for way in &proxy_ways {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            let agent = match build_ureq_agent(&current_url, config.timeout_secs, way.as_deref()) {
                Ok(a) => a,
                Err(e) => {
                    last_net_err = Some(e);
                    continue;
                }
            };
            let mut builder = ureq::http::Request::builder()
                .method("POST")
                .uri(&current_url.normalized);
            for (k, v) in &prepared.headers {
                if !same_origin && is_sensitive_header(k) {
                    continue;
                }
                builder = builder.header(k, v);
            }
            let http_req = builder
                .body(prepared.body.as_slice())
                .map_err(|e| AiError::Network(redact_secret(e.to_string(), &profile.api_key)))?;
            match agent.run(http_req) {
                Ok(resp) => {
                    response_opt = Some(resp);
                    break;
                }
                Err(e) => {
                    last_net_err = Some(AiError::Network(redact_secret(e.to_string(), &profile.api_key)));
                }
            }
        }

        let mut resp = match response_opt {
            Some(r) => r,
            None => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(AiError::Cancelled);
                }
                return Err(last_net_err.unwrap_or_else(|| AiError::Network("connection failed".into())));
            }
        };

        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if redirects >= MAX_REDIRECTS {
                return Err(AiError::RedirectRejected(format!("exceeded max redirects ({MAX_REDIRECTS})")));
            }
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| AiError::RedirectRejected("redirect missing Location header".into()))?;
            current_url = validate_redirect(&current_url, loc)?;
            redirects += 1;
            continue;
        }

        if !(200..300).contains(&status) {
            let mut err_buf = Vec::new();
            let _ = resp
                .body_mut()
                .with_config()
                .limit(MAX_ERROR_BYTES)
                .reader()
                .read_to_end(&mut err_buf);
            let msg = redact_secret(extract_http_error_message(&err_buf), &profile.api_key);
            return Err(match status {
                401 | 403 => AiError::Auth(msg),
                429 => AiError::RateLimited(msg),
                _ => AiError::Http { status, message: msg },
            });
        }

        let reader = BufReader::new(resp.body_mut().with_config().limit(MAX_RESPONSE_BYTES).reader());
        return consume_sse_stream(profile.protocol, reader, cancel, on_delta)
            .map_err(|e| sanitize_error(e, &profile.api_key));
    }
}

#[cfg(any(target_family = "wasm", target_os = "ios"))]
pub fn stream_rewrite(
    config: &AiConfig,
    req: &RewriteRequest,
    cancel: &AtomicBool,
    _on_delta: &mut dyn FnMut(&str),
) -> Result<String, AiError> {
    if !config.enabled {
        return Err(AiError::Disabled);
    }
    let profile = config.active_profile().ok_or(AiError::NoProfile)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    let messages = build_prompt(req)?;
    let _ = build_provider_request(profile, config, &messages, true)?;
    Err(AiError::Network("HTTP client unavailable on this target".into()))
}

fn sanitize_error(err: AiError, secret: &str) -> AiError {
    match err {
        AiError::Auth(m) => AiError::Auth(redact_secret(m, secret)),
        AiError::RateLimited(m) => AiError::RateLimited(redact_secret(m, secret)),
        AiError::Http { status, message } => AiError::Http {
            status,
            message: redact_secret(message, secret),
        },
        AiError::Network(m) => AiError::Network(redact_secret(m, secret)),
        AiError::Parse(m) => AiError::Parse(redact_secret(m, secret)),
        other => other,
    }
}

pub fn spawn_rewrite(config: AiConfig, req: RewriteRequest) -> (mpsc::Receiver<StreamEvent>, CancelToken) {
    let (tx, rx) = mpsc::channel();
    let err_tx = tx.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let spawned = std::thread::Builder::new().name("ai-rewrite".into()).spawn(move || {
        let mut on_delta = |chunk: &str| {
            if !flag.load(Ordering::Relaxed) && tx.send(StreamEvent::Delta(chunk.to_string())).is_err() {
                flag.store(true, Ordering::Relaxed);
            }
        };
        let event = match stream_rewrite(&config, &req, &flag, &mut on_delta) {
            Ok(full_text) => {
                if flag.load(Ordering::Relaxed) {
                    StreamEvent::Cancelled
                } else {
                    StreamEvent::Done { full_text }
                }
            }
            Err(AiError::Cancelled) => StreamEvent::Cancelled,
            Err(err) => StreamEvent::Error(err),
        };
        let _ = tx.send(event);
    });
    if let Err(e) = spawned {
        let _ = err_tx.send(StreamEvent::Error(AiError::Network(e.to_string())));
    }
    (rx, cancel)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSeg {
    Equal(String),
    Delete(String),
    Insert(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffStats {
    pub equal_chars: usize,
    pub deleted_chars: usize,
    pub inserted_chars: usize,
}

fn tokenize_for_diff(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = match text[i..].chars().next() {
            Some(c) => c,
            None => break,
        };
        if ch == '\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            tokens.push(&text[i..i + 2]);
            i += 2;
            continue;
        }
        if ch == '\n' || ch == '\r' {
            tokens.push(&text[i..i + ch.len_utf8()]);
            i += ch.len_utf8();
            continue;
        }
        if ch == ' ' || ch == '\t' {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let next = text[i..].chars().next().unwrap_or('\0');
                if next == ' ' || next == '\t' {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            tokens.push(&text[start..i]);
            continue;
        }
        if is_cjk_char(ch) {
            let end = i + ch.len_utf8();
            tokens.push(&text[i..end]);
            i = end;
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' {
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let next = text[i..].chars().next().unwrap_or('\0');
                if !is_cjk_char(next) && (next.is_alphanumeric() || next == '_' || next == '\'') {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            tokens.push(&text[start..i]);
            continue;
        }
        let end = i + ch.len_utf8();
        tokens.push(&text[i..end]);
        i = end;
    }
    tokens
}

fn push_seg(out: &mut Vec<DiffSeg>, kind: u8, s: &str) {
    if s.is_empty() {
        return;
    }
    match (out.last_mut(), kind) {
        (Some(DiffSeg::Equal(prev)), 0) => prev.push_str(s),
        (Some(DiffSeg::Delete(prev)), 1) => prev.push_str(s),
        (Some(DiffSeg::Insert(prev)), 2) => prev.push_str(s),
        (_, 0) => out.push(DiffSeg::Equal(s.to_string())),
        (_, 1) => out.push(DiffSeg::Delete(s.to_string())),
        _ => out.push(DiffSeg::Insert(s.to_string())),
    }
}

fn myers_tokens(a: &[u32], b: &[u32]) -> Vec<(u8, usize)> {
    let (n, m) = (a.len(), b.len());
    let max_d = n + m;
    let off = max_d as isize;
    let mut v = vec![0i32; 2 * max_d + 1];
    let mut trace: Vec<i32> = Vec::with_capacity(64);
    let mut trace_off: Vec<usize> = Vec::with_capacity(16);

    let mut x0 = 0usize;
    while x0 < n && x0 < m && a[x0] == b[x0] {
        x0 += 1;
    }
    v[max_d] = x0 as i32;
    let mut found_d = 0usize;
    if x0 < n || x0 < m {
        trace_off.push(0);
        trace.push(x0 as i32);
        'search: for d in 1..=max_d {
            let di = d as isize;
            let mut k = -di;
            while k <= di {
                let ki = (off + k) as usize;
                let mut x = if k == -di || (k != di && v[ki - 1] < v[ki + 1]) {
                    v[ki + 1] as usize
                } else {
                    (v[ki - 1] + 1) as usize
                };
                let mut y = (x as isize - k) as usize;
                while x < n && y < m && a[x] == b[y] {
                    x += 1;
                    y += 1;
                }
                v[ki] = x as i32;
                if x >= n && y >= m {
                    found_d = d;
                    break 'search;
                }
                k += 2;
            }
            trace_off.push(trace.len());
            trace.extend_from_slice(&v[(off - di) as usize..=(off + di) as usize]);
        }
    }

    let mut rev_ops: Vec<(u8, usize)> = Vec::with_capacity(n + m);
    let (mut x, mut y) = (n, m);
    for d in (1..=found_d).rev() {
        let di = d as isize;
        let prev_di = di - 1;
        let prev = &trace[trace_off[d - 1]..trace_off[d - 1] + 2 * (d - 1) + 1];
        let k = x as isize - y as isize;
        let prev_k = if k == -di
            || (k != di && prev[(k - 1 + prev_di) as usize] < prev[(k + 1 + prev_di) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = prev[(prev_k + prev_di) as usize] as usize;
        let prev_y = (prev_x as isize - prev_k) as usize;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            rev_ops.push((0, x));
        }
        if x > prev_x {
            x -= 1;
            rev_ops.push((1, x));
        } else {
            y -= 1;
            rev_ops.push((2, y));
        }
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        rev_ops.push((0, x));
    }
    rev_ops.reverse();
    rev_ops
}

pub fn inline_diff(old: &str, new: &str) -> Vec<DiffSeg> {
    if old == new {
        return if old.is_empty() { vec![] } else { vec![DiffSeg::Equal(old.to_string())] };
    }
    let a = tokenize_for_diff(old);
    let b = tokenize_for_diff(new);
    if a.len() + b.len() > MAX_DIFF_TOKENS {
        let lines = line_diff::diff(old, new, true);
        let mut out = Vec::with_capacity(lines.len());
        for (idx, line) in lines.iter().enumerate() {
            let mut text = line.text.clone();
            if idx + 1 < lines.len() {
                text.push('\n');
            }
            let kind = match line.kind {
                LineKind::Same => 0,
                LineKind::Removed => 1,
                LineKind::Added => 2,
            };
            push_seg(&mut out, kind, &text);
        }
        return out;
    }

    let (n, m) = (a.len(), b.len());
    let mut pref = 0usize;
    let min_len = n.min(m);
    while pref < min_len && a[pref] == b[pref] {
        pref += 1;
    }
    let (mut end_a, mut end_b) = (n, m);
    while end_a > pref && end_b > pref && a[end_a - 1] == b[end_b - 1] {
        end_a -= 1;
        end_b -= 1;
    }

    let ma = &a[pref..end_a];
    let mb = &b[pref..end_b];
    let mut out = Vec::new();
    for &t in &a[..pref] {
        push_seg(&mut out, 0, t);
    }
    if ma.is_empty() || mb.is_empty() {
        for &t in ma {
            push_seg(&mut out, 1, t);
        }
        for &t in mb {
            push_seg(&mut out, 2, t);
        }
    } else {
        let mut ids: FxHashMap<&str, u32> = FxHashMap::with_capacity_and_hasher(ma.len() + mb.len(), Default::default());
        let mut next_id = 0u32;
        let mut ia = Vec::with_capacity(ma.len());
        for &t in ma {
            let id = *ids.entry(t).or_insert_with(|| {
                let v = next_id;
                next_id += 1;
                v
            });
            ia.push(id);
        }
        let mut ib = Vec::with_capacity(mb.len());
        for &t in mb {
            let id = *ids.entry(t).or_insert_with(|| {
                let v = next_id;
                next_id += 1;
                v
            });
            ib.push(id);
        }
        for (kind, idx) in myers_tokens(&ia, &ib) {
            let text = match kind {
                0 | 1 => ma[idx],
                _ => mb[idx],
            };
            push_seg(&mut out, kind, text);
        }
    }
    for &t in &a[end_a..] {
        push_seg(&mut out, 0, t);
    }
    out
}

pub fn diff_stats(segs: &[DiffSeg]) -> DiffStats {
    let mut stats = DiffStats::default();
    for seg in segs {
        match seg {
            DiffSeg::Equal(s) => stats.equal_chars += s.chars().count(),
            DiffSeg::Delete(s) => stats.deleted_chars += s.chars().count(),
            DiffSeg::Insert(s) => stats.inserted_chars += s.chars().count(),
        }
    }
    stats
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteTarget {
    pub sel: Selection,
    pub block_sel: Option<Vec<BlockId>>,
    pub original_text: String,
    pub context_before: Option<String>,
    pub context_after: Option<String>,
    pub doc_generation: u64,
}

pub fn capture_target(core: &Core) -> Option<RewriteTarget> {
    let block_sel = core.in_block_mode().then(|| core.block_sel_ids());
    let mut sel = core.sel;
    let original_text = if let Some(ids) = &block_sel {
        let mut parts = Vec::new();
        for id in core.text_blocks_in(ids) {
            if let Some(t) = core.text_of(id) {
                parts.push(t.plain_text());
            }
        }
        parts.join("\n")
    } else if core.sel.is_collapsed() && core.sel.head.block != TITLE {
        if let Some(t) = core.text_of(core.sel.head.block) {
            let plain = t.plain_text();
            if !plain.trim().is_empty() {
                sel = Selection {
                    anchor: Pos::new(core.sel.head.block, 0),
                    head: Pos::new(core.sel.head.block, t.len()),
                };
            }
            plain
        } else {
            String::new()
        }
    } else {
        core.selected_text()
    };
    if original_text.trim().is_empty() {
        return None;
    }
    let (s, e) = if sel == core.sel {
        core.ordered()
    } else {
        (sel.anchor, sel.head)
    };
    let context_before = core
        .text_of(s.block)
        .map(|t| t.slice(0..s.offset.min(t.len())).plain_text())
        .filter(|s| !s.trim().is_empty());
    let context_after = core
        .text_of(e.block)
        .map(|t| t.slice(e.offset.min(t.len())..t.len()).plain_text())
        .filter(|s| !s.trim().is_empty());
    Some(RewriteTarget {
        sel,
        block_sel,
        original_text,
        context_before,
        context_after,
        doc_generation: core.generation,
    })
}

fn clamp_pos(core: &Core, p: Pos) -> Option<Pos> {
    let t = core.text_of(p.block)?;
    let off = t.text.floor_char_boundary(p.offset.min(t.len()));
    Some(Pos::new(p.block, off))
}

pub fn apply_replace(core: &mut Core, target: &RewriteTarget, proposal: &str) -> bool {
    if proposal.is_empty() {
        return false;
    }
    if let Some(ids) = &target.block_sel {
        let valid: Vec<BlockId> = ids.iter().copied().filter(|id| core.path(*id).is_some()).collect();
        if valid.len() != ids.len() {
            return false;
        }
        if core.generation != target.doc_generation {
            let mut parts = Vec::new();
            for id in core.text_blocks_in(&valid) {
                if let Some(t) = core.text_of(id) {
                    parts.push(t.plain_text());
                }
            }
            if parts.join("\n") != target.original_text {
                return false;
            }
        }
        if let (Some(&first), Some(&last)) = (valid.first(), valid.last()) {
            core.begin_group();
            core.select_range(first, last);
            core.extra_sels.clear();
            core.paste_over_block_sel();
            core.paste_markdown(proposal);
            core.end_group();
            return true;
        }
        return false;
    }
    let (Some(anchor), Some(head)) = (clamp_pos(core, target.sel.anchor), clamp_pos(core, target.sel.head)) else {
        return false;
    };
    if core.generation != target.doc_generation {
        let prev_sel = core.sel;
        let prev_bs = core.block_sel;
        core.block_sel = None;
        core.sel = Selection { anchor, head };
        let current = core.selected_text();
        core.sel = prev_sel;
        core.block_sel = prev_bs;
        if current != target.original_text {
            return false;
        }
    }
    core.block_sel = None;
    core.extra_sels.clear();
    core.sel = Selection { anchor, head };
    core.paste_markdown(proposal);
    true
}

pub fn apply_insert_below(core: &mut Core, target: &RewriteTarget, proposal: &str) -> bool {
    let normalized = crate::paste::normalize_paste_newlines(proposal);
    if normalized.is_empty() {
        return false;
    }
    let anchor_block = if let Some(ids) = &target.block_sel {
        ids.iter().rev().copied().find(|id| core.path(*id).is_some())
    } else {
        let (_, end) = if core.sel == target.sel {
            core.ordered()
        } else {
            let prev = core.sel;
            if let (Some(a), Some(h)) = (clamp_pos(core, target.sel.anchor), clamp_pos(core, target.sel.head)) {
                core.sel = Selection { anchor: a, head: h };
                let ordered = core.ordered();
                core.sel = prev;
                ordered
            } else {
                return false;
            }
        };
        Some(end.block)
    };
    let Some(target_block) = anchor_block else {
        return false;
    };
    if target_block == TITLE {
        let blocks = markdown_blocks_or_text(&normalized);
        if let Some(first) = core.doc.blocks.first().map(|b| b.id) {
            core.insert_blocks_at(blocks, first, DropPlace::Before);
            return true;
        }
        let end_off = core.text_of(TITLE).map_or(0, |t| t.len());
        core.sel = Selection::caret(Pos::new(TITLE, end_off));
        core.paste_markdown(&format!("\n{normalized}"));
        return true;
    }
    if core.is_code(target_block) {
        let end_off = core.text_of(target_block).map_or(0, |t| t.len());
        core.block_sel = None;
        core.sel = Selection::caret(Pos::new(target_block, end_off));
        core.paste_text(&format!("\n{normalized}"));
        return true;
    }
    if core.path(target_block).is_none() {
        return false;
    }
    let blocks = markdown_blocks_or_text(&normalized);
    let last_id = blocks.last().map(|b| b.id);
    core.insert_blocks_at(blocks, target_block, DropPlace::After);
    if let Some(id) = last_id
        && let Some(t) = core.text_of(id)
    {
        core.sel = Selection::caret(Pos::new(id, t.len()));
    }
    true
}

fn markdown_blocks_or_text(text: &str) -> Vec<Block> {
    let blocks = crate::paste::markdown_to_blocks(text, crate::paste::Off::default());
    if blocks.is_empty() {
        text.split('\n').map(Block::text).collect()
    } else {
        blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Document;
    use std::io::{Cursor, Write};
    use std::net::TcpListener;

    #[test]
    fn disabled_by_default_and_never_calls_network() {
        let cfg = AiConfig::default();
        assert!(!cfg.enabled);
        assert!(cfg.active_profile().is_none());
        assert!(!cfg.is_ready());
        let req = RewriteRequest::new("hello world", RewriteAction::Polish);
        let cancel = AtomicBool::new(false);
        let err = stream_rewrite(&cfg, &req, &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(err, AiError::Disabled);
    }

    #[test]
    fn url_validation_allows_https_and_loopback_http_only() {
        assert!(validate_endpoint_url("https://api.openai.com/v1").is_ok());
        assert!(validate_endpoint_url("https://api.anthropic.com").is_ok());
        assert!(validate_endpoint_url("https://generativelanguage.googleapis.com/v1beta").is_ok());
        assert!(validate_endpoint_url("https://openrouter.ai/api/v1/").is_ok());

        let local_name = validate_endpoint_url("http://localhost:11434/v1").unwrap();
        assert!(local_name.is_loopback && !local_name.is_https);
        let local_v4 = validate_endpoint_url("http://127.0.0.1:1234/v1").unwrap();
        assert!(local_v4.is_loopback && !local_v4.is_https);
        let local_v6 = validate_endpoint_url("http://[::1]:11434").unwrap();
        assert!(local_v6.is_loopback && !local_v6.is_https);

        assert!(matches!(validate_endpoint_url("http://api.openai.com/v1"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("http://192.168.1.5:11434"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("http://10.0.0.1:8080"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("http://localhost.evil.com/v1"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("http://169.254.169.254/latest/meta-data"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("https://169.254.169.254/v1"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("https://0.0.0.0/v1"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("file:///etc/passwd"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("ftp://example.com/v1"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("https://user:pass@api.openai.com/v1"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("https://api.openai.com/v1?key=123"), Err(AiError::InsecureUrl(_))));
        assert!(matches!(validate_endpoint_url("https://api.openai.com/v1#frag"), Err(AiError::InsecureUrl(_))));
    }

    #[test]
    fn redirect_validation_blocks_downgrade_and_ssrf() {
        let https = validate_endpoint_url("https://api.openai.com/v1").unwrap();
        assert!(validate_redirect(&https, "https://api.openai.com/v2/chat/completions").is_ok());
        assert!(validate_redirect(&https, "/v2/chat/completions").is_ok());
        assert!(matches!(
            validate_redirect(&https, "http://api.openai.com/v1"),
            Err(AiError::RedirectRejected(_))
        ));
        assert!(matches!(
            validate_redirect(&https, "http://127.0.0.1:11434/v1"),
            Err(AiError::RedirectRejected(_))
        ));
        assert!(matches!(
            validate_redirect(&https, "https://127.0.0.1/v1"),
            Err(AiError::RedirectRejected(_))
        ));
        assert!(matches!(
            validate_redirect(&https, "https://169.254.169.254/latest"),
            Err(AiError::RedirectRejected(_))
        ));
    }

    #[test]
    fn api_key_is_redacted_in_debug_and_not_serialized_in_config_json() {
        let profile = AiProfile::preset_openai().with_api_key("sk-super-secret-value-12345");
        let dbg = format!("{profile:?}");
        assert!(!dbg.contains("sk-super-secret-value-12345"), "leaked secret in Debug: {dbg}");
        assert!(dbg.contains("[REDACTED]"));

        let json = serde_json::to_string(&profile).unwrap();
        assert!(!json.contains("sk-super-secret-value-12345"), "leaked secret in JSON: {json}");

        let dir = crate::vfs::TestDir::new("omn-ai-store");
        let store = AiConfigStore::in_dir(&dir, false);
        let mut cfg = AiConfig {
            enabled: true,
            ..AiConfig::default()
        };
        cfg.add_profile(profile);
        store.save(&cfg).unwrap();

        let raw_cfg = std::fs::read_to_string(dir.join("settings/ai_rewrite.json")).unwrap();
        assert!(!raw_cfg.contains("sk-super-secret-value-12345"));

        let loaded = store.load();
        assert!(loaded.enabled);
        assert_eq!(loaded.active_profile().unwrap().api_key, "sk-super-secret-value-12345");
    }

    #[test]
    fn endpoint_urls_and_headers_match_each_provider_protocol() {
        let cfg = AiConfig {
            enabled: true,
            ..AiConfig::default()
        };
        let prompt = build_prompt(&RewriteRequest::new("hello", RewriteAction::Polish)).unwrap();

        let openai = AiProfile::preset_openai().with_api_key("sk-test");
        let req = build_provider_request(&openai, &cfg, &prompt, true).unwrap();
        assert_eq!(req.url.normalized, "https://api.openai.com/v1/chat/completions");
        assert!(req.headers.iter().any(|(k, v)| k == "Authorization" && v == "Bearer sk-test"));

        let ollama = AiProfile::preset_ollama();
        let req = build_provider_request(&ollama, &cfg, &prompt, true).unwrap();
        assert_eq!(req.url.normalized, "http://localhost:11434/v1/chat/completions");
        assert!(!req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")));

        let anthropic = AiProfile::preset_anthropic().with_api_key("sk-ant-test");
        let req = build_provider_request(&anthropic, &cfg, &prompt, true).unwrap();
        assert_eq!(req.url.normalized, "https://api.anthropic.com/v1/messages");
        assert!(req.headers.iter().any(|(k, v)| k == "x-api-key" && v == "sk-ant-test"));
        assert!(req.headers.iter().any(|(k, v)| k == "anthropic-version" && v == ANTHROPIC_VERSION));

        let gemini = AiProfile::preset_gemini().with_api_key("AIza-test-key");
        let req = build_provider_request(&gemini, &cfg, &prompt, true).unwrap();
        assert_eq!(
            req.url.normalized,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
        assert!(!req.url.normalized.contains("AIza-test-key"), "API key must not be in URL query");
        assert!(req.headers.iter().any(|(k, v)| k == "x-goog-api-key" && v == "AIza-test-key"));
    }

    #[test]
    fn prompt_construction_covers_presets_translation_and_validation() {
        assert_eq!(
            build_prompt(&RewriteRequest::new("   ", RewriteAction::Polish)).unwrap_err(),
            AiError::EmptySelection
        );
        assert_eq!(
            build_prompt(&RewriteRequest::new("text", RewriteAction::Custom("  ".into()))).unwrap_err(),
            AiError::EmptyInstruction
        );

        let zh_to_en = build_prompt(&RewriteRequest::new(
            "今天天气很好，我们去散步吧。",
            RewriteAction::Translate(TranslateTarget::AutoZhEn),
        ))
        .unwrap();
        assert!(zh_to_en.user.contains("English"));
        assert!(zh_to_en.user.contains("<selection>"));

        let en_to_zh = build_prompt(&RewriteRequest::new(
            "Local-first notes keep your data on disk.",
            RewriteAction::Translate(TranslateTarget::AutoZhEn),
        ))
        .unwrap();
        assert!(en_to_zh.user.contains("Simplified Chinese"));

        let mut custom = RewriteRequest::new("Draft text", RewriteAction::Custom("Make it a haiku".into()));
        custom.context_before = Some("Before paragraph".into());
        custom.context_after = Some("After paragraph".into());
        let msgs = build_prompt(&custom).unwrap();
        assert!(msgs.user.contains("Make it a haiku"));
        assert!(msgs.user.contains("<context_before>"));
        assert!(msgs.user.contains("<context_after>"));
        assert!(msgs.system.contains("ONLY the rewritten replacement"));

        for preset in RewriteAction::quick_presets() {
            let p = build_prompt(&RewriteRequest::new("Sample text", preset)).unwrap();
            assert!(!p.system.is_empty() && !p.user.is_empty());
        }
    }

    #[test]
    fn sse_parser_handles_openai_stream() {
        let stream = concat!(
            ": keep-alive\n\n",
            "data: {\"id\":\"1\",\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
            "data: {\"id\":\"1\",\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
            "data: {\"id\":\"1\",\"choices\":[{\"delta\":{\"content\":\"世界!\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let cancel = AtomicBool::new(false);
        let mut chunks = Vec::new();
        let full = consume_sse_stream(
            AiProtocol::OpenAi,
            Cursor::new(stream.as_bytes()),
            &cancel,
            &mut |c| chunks.push(c.to_string()),
        )
        .unwrap();
        assert_eq!(chunks, vec!["Hello ", "世界!"]);
        assert_eq!(full, "Hello 世界!");
    }

    #[test]
    fn sse_parser_handles_anthropic_stream() {
        let stream = concat!(
            "event: message_start\r\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\"}}\r\n\r\n",
            "event: content_block_delta\r\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Concise \"}}\r\n\r\n",
            "event: ping\r\n",
            "data: {\"type\":\"ping\"}\r\n\r\n",
            "event: content_block_delta\r\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"output.\"}}\r\n\r\n",
            "event: message_stop\r\n",
            "data: {\"type\":\"message_stop\"}\r\n\r\n"
        );
        let cancel = AtomicBool::new(false);
        let mut chunks = Vec::new();
        let full = consume_sse_stream(
            AiProtocol::Anthropic,
            Cursor::new(stream.as_bytes()),
            &cancel,
            &mut |c| chunks.push(c.to_string()),
        )
        .unwrap();
        assert_eq!(chunks, vec!["Concise ", "output."]);
        assert_eq!(full, "Concise output.");
    }

    #[test]
    fn sse_parser_handles_gemini_stream_and_skips_thought_parts() {
        let stream = concat!(
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"internal reasoning\"},{\"text\":\"Clean \"}]}}]}\n\n",
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"result\"}]}}]}\n\n"
        );
        let cancel = AtomicBool::new(false);
        let mut chunks = Vec::new();
        let full = consume_sse_stream(
            AiProtocol::Gemini,
            Cursor::new(stream.as_bytes()),
            &cancel,
            &mut |c| chunks.push(c.to_string()),
        )
        .unwrap();
        assert_eq!(chunks, vec!["Clean ", "result"]);
        assert_eq!(full, "Clean result");
    }

    #[test]
    fn sse_stream_cancellation_aborts_mid_stream() {
        let stream = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"first \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"second \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"third\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let cancel = AtomicBool::new(false);
        let mut chunks = Vec::new();
        let res = consume_sse_stream(
            AiProtocol::OpenAi,
            Cursor::new(stream.as_bytes()),
            &cancel,
            &mut |c| {
                chunks.push(c.to_string());
                cancel.store(true, Ordering::Relaxed);
            },
        );
        assert_eq!(res, Err(AiError::Cancelled));
        assert_eq!(chunks, vec!["first "]);
    }

    #[test]
    fn local_loopback_streaming_and_cancellation_end_to_end() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                let mut req_buf = [0u8; 4096];
                let _ = sock.read(&mut req_buf);
                let body = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Refined \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"prose.\"}}]}\n\n",
                    "data: [DONE]\n\n"
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
            }
        });

        let mut cfg = AiConfig {
            enabled: true,
            ..AiConfig::default()
        };
        let mut profile = AiProfile::preset_ollama();
        profile.base_url = format!("http://127.0.0.1:{port}/v1");
        cfg.add_profile(profile);

        let (rx, _cancel) = spawn_rewrite(cfg, RewriteRequest::new("rough prose", RewriteAction::Polish));
        let mut deltas = Vec::new();
        let mut done_text = None;
        for ev in rx {
            match ev {
                StreamEvent::Delta(d) => deltas.push(d),
                StreamEvent::Done { full_text } => done_text = Some(full_text),
                StreamEvent::Cancelled => panic!("unexpected cancel"),
                StreamEvent::Error(e) => panic!("unexpected error: {e}"),
            }
        }
        server.join().unwrap();
        assert_eq!(deltas, vec!["Refined ", "prose."]);
        assert_eq!(done_text.as_deref(), Some("Refined prose."));
    }

    #[test]
    fn inline_diff_handles_english_and_cjk_cleanly() {
        let segs = inline_diff("The quick brown fox", "The fast brown cat");
        assert_eq!(
            segs,
            vec![
                DiffSeg::Equal("The ".into()),
                DiffSeg::Delete("quick".into()),
                DiffSeg::Insert("fast".into()),
                DiffSeg::Equal(" brown ".into()),
                DiffSeg::Delete("fox".into()),
                DiffSeg::Insert("cat".into()),
            ]
        );
        let stats = diff_stats(&segs);
        assert_eq!(stats.deleted_chars, 8);
        assert_eq!(stats.inserted_chars, 7);

        let zh = inline_diff("应用内原位改写功能", "应用内实时原地改写功能");
        let rec_old: String = zh
            .iter()
            .filter_map(|s| match s {
                DiffSeg::Equal(t) | DiffSeg::Delete(t) => Some(t.as_str()),
                DiffSeg::Insert(_) => None,
            })
            .collect();
        let rec_new: String = zh
            .iter()
            .filter_map(|s| match s {
                DiffSeg::Equal(t) | DiffSeg::Insert(t) => Some(t.as_str()),
                DiffSeg::Delete(_) => None,
            })
            .collect();
        assert_eq!(rec_old, "应用内原位改写功能");
        assert_eq!(rec_new, "应用内实时原地改写功能");
        assert!(zh.iter().any(|s| matches!(s, DiffSeg::Delete(t) if t == "位")));
        assert!(zh.iter().any(|s| matches!(s, DiffSeg::Insert(t) if t.contains("地"))));
    }

    #[test]
    fn apply_replace_and_insert_below_each_take_one_undo_step() {
        let mut doc = Document::default();
        doc.blocks = vec![Block::text("Original sentence here.")];
        let b0 = doc.blocks[0].id;
        let mut core = Core::new(doc);
        core.sel = Selection {
            anchor: Pos::new(b0, 0),
            head: Pos::new(b0, "Original sentence here.".len()),
        };

        let target = capture_target(&core).unwrap();
        assert_eq!(target.original_text, "Original sentence here.");

        assert!(apply_replace(&mut core, &target, "Polished sentence here."));
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Polished sentence here.");
        assert!(core.undo());
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Original sentence here.");
        assert!(!core.undo(), "replace must consume exactly one undo step");

        assert!(apply_insert_below(&mut core, &target, "Inserted summary below."));
        assert_eq!(core.doc.blocks.len(), 2);
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Original sentence here.");
        assert_eq!(core.doc.blocks[1].text.plain_text(), "Inserted summary below.");
        assert!(core.undo());
        assert_eq!(core.doc.blocks.len(), 1);
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Original sentence here.");
        assert!(!core.undo(), "insert below must consume exactly one undo step");
    }

    #[test]
    fn non_sse_json_fallback_works_for_all_protocols() {
        let cancel = AtomicBool::new(false);

        let openai_json = r#"{"choices":[{"message":{"content":"OpenAI plain"}}]}"#;
        let out = consume_sse_stream(AiProtocol::OpenAi, Cursor::new(openai_json.as_bytes()), &cancel, &mut |_| {}).unwrap();
        assert_eq!(out, "OpenAI plain");

        let anthropic_json = r#"{"type":"message","content":[{"type":"text","text":"Anthropic "},{"type":"text","text":"plain"}]}"#;
        let out = consume_sse_stream(AiProtocol::Anthropic, Cursor::new(anthropic_json.as_bytes()), &cancel, &mut |_| {}).unwrap();
        assert_eq!(out, "Anthropic plain");

        let gemini_json = r#"{"candidates":[{"content":{"parts":[{"text":"Gemini plain"}]}}]}"#;
        let out = consume_sse_stream(AiProtocol::Gemini, Cursor::new(gemini_json.as_bytes()), &cancel, &mut |_| {}).unwrap();
        assert_eq!(out, "Gemini plain");
    }

    #[test]
    fn http_error_redacts_api_key_and_maps_auth_status() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let secret = "sk-secret-token-9999";
        let secret_copy = secret.to_string();
        let server = std::thread::spawn(move || {
            if let Ok((mut sock, _)) = listener.accept() {
                let mut req_buf = [0u8; 4096];
                let _ = sock.read(&mut req_buf);
                let body = format!("{{\"error\":{{\"message\":\"Invalid key {secret_copy}\"}}}}");
                let resp = format!(
                    "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
            }
        });

        let mut cfg = AiConfig {
            enabled: true,
            ..AiConfig::default()
        };
        let mut profile = AiProfile::preset_ollama().with_api_key(secret);
        profile.base_url = format!("http://127.0.0.1:{port}/v1");
        cfg.add_profile(profile);

        let cancel = AtomicBool::new(false);
        let err = stream_rewrite(&cfg, &RewriteRequest::new("hello", RewriteAction::Polish), &cancel, &mut |_| {}).unwrap_err();
        server.join().unwrap();
        match err {
            AiError::Auth(msg) => {
                assert!(!msg.contains(secret), "secret leaked in error message: {msg}");
                assert!(msg.contains("[REDACTED]"));
            }
            other => panic!("expected Auth error, got {other:?}"),
        }
    }

    #[test]
    fn large_text_diff_falls_back_to_line_diff_without_panicking() {
        let old = (0..3000).map(|i| format!("word{i}")).collect::<Vec<_>>().join(" ");
        let new = format!("{old} extra_tail");
        let segs = inline_diff(&old, &new);
        assert!(!segs.is_empty());
        assert!(segs.iter().any(|s| matches!(s, DiffSeg::Insert(t) if t.contains("extra_tail"))));
    }

    #[test]
    fn redirect_loop_aborts_at_max_redirects() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..=MAX_REDIRECTS {
                if let Ok((mut sock, _)) = listener.accept() {
                    let mut req_buf = [0u8; 4096];
                    let _ = sock.read(&mut req_buf);
                    let resp = "HTTP/1.1 307 Temporary Redirect\r\nLocation: /v1/chat/completions\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes());
                }
            }
        });

        let mut cfg = AiConfig {
            enabled: true,
            ..AiConfig::default()
        };
        let mut profile = AiProfile::preset_ollama();
        profile.base_url = format!("http://127.0.0.1:{port}/v1");
        cfg.add_profile(profile);

        let cancel = AtomicBool::new(false);
        let err = stream_rewrite(&cfg, &RewriteRequest::new("hello", RewriteAction::Polish), &cancel, &mut |_| {}).unwrap_err();
        server.join().unwrap();
        assert!(matches!(err, AiError::RedirectRejected(_)), "expected RedirectRejected, got {err:?}");
    }

    #[test]
    fn multi_block_replace_takes_one_undo_step() {
        let mut doc = Document::default();
        doc.blocks = vec![Block::text("First paragraph."), Block::text("Second paragraph.")];
        let (b0, b1) = (doc.blocks[0].id, doc.blocks[1].id);
        let mut core = Core::new(doc);
        core.sel = Selection {
            anchor: Pos::new(b0, 0),
            head: Pos::new(b1, "Second paragraph.".len()),
        };

        let target = capture_target(&core).unwrap();
        assert_eq!(target.original_text, "First paragraph.\nSecond paragraph.");
        assert!(apply_replace(&mut core, &target, "Merged concise summary."));
        assert_eq!(core.doc.blocks.len(), 1);
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Merged concise summary.");
        assert!(core.undo());
        assert_eq!(core.doc.blocks.len(), 2);
        assert_eq!(core.doc.blocks[0].text.plain_text(), "First paragraph.");
        assert_eq!(core.doc.blocks[1].text.plain_text(), "Second paragraph.");
        assert!(!core.undo());
    }

    #[test]
    fn collapsed_caret_and_block_sel_capture_and_replace() {
        let mut doc = Document::default();
        doc.title = crate::model::RichText::plain("Doc Title");
        doc.blocks = vec![Block::text("First paragraph."), Block::text("Second paragraph.")];
        let (b0, b1) = (doc.blocks[0].id, doc.blocks[1].id);
        let mut core = Core::new(doc);

        core.sel = Selection::caret(Pos::new(crate::editor::core::TITLE, 0));
        assert!(capture_target(&core).is_none());

        core.sel = Selection::caret(Pos::new(b0, 3));
        let target = capture_target(&core).expect("collapsed caret in paragraph captures block");
        assert_eq!(target.original_text, "First paragraph.");
        assert!(apply_replace(&mut core, &target, "Updated first."));
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Updated first.");

        core.block_sel = Some(crate::editor::core::BlockSel { anchor: b0, head: b1 });
        let bs_target = capture_target(&core).expect("block_sel captures all selected text blocks");
        assert_eq!(bs_target.original_text, "Updated first.\nSecond paragraph.");
        assert!(apply_replace(&mut core, &bs_target, "Replaced both blocks."));
        assert_eq!(core.doc.blocks.len(), 1);
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Replaced both blocks.");
        assert!(core.undo(), "block-mode replace should undo in a single step");
        assert_eq!(core.doc.blocks.len(), 2);
        assert_eq!(core.doc.blocks[0].text.plain_text(), "Updated first.");
        assert_eq!(core.doc.blocks[1].text.plain_text(), "Second paragraph.");

        let stale_target = capture_target(&core).unwrap();
        core.sel = Selection::caret(Pos::new(b0, 0));
        core.insert_text("MUTATED ");
        assert!(
            !apply_replace(&mut core, &stale_target, "Stale proposal"),
            "apply_replace must reject stale target after document changed"
        );
        assert!(core.doc.blocks[0].text.plain_text().starts_with("MUTATED "));

        core.sel = Selection { anchor: Pos::new(b0, 0), head: Pos::new(b0, 7) };
        let mc_target = capture_target(&core).unwrap();
        core.add_cursor(Pos::new(b1, 0));
        assert!(apply_replace(&mut core, &mc_target, "CLEAN"));
        assert!(!core.has_extra_cursors(), "apply_replace must clear extra cursors");
        assert_eq!(core.doc.blocks[1].text.plain_text(), "Second paragraph.");
    }
}
