use super::api::{self, FileVersion, Libraries, Library, Log, Me, NewLibrary, SignedIn, User};
use super::conflict;
use super::status::{Phase, Reason, SyncState};
use super::{OhMyNotesCloud, Session, now};
use super::super::engine::{self, Dir, First, Folder, Local, Options, Outcome, State};
use super::super::{Entry, Error, Http, Request, Result, SyncRemote, safe_path};
#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
use super::super::UreqHttp;
use crate::vfs::PathExt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const DEFAULT_API: &str = "";
pub const BATCH_FILES: usize = if cfg!(test) { 50 } else { 500 };
pub const BATCH_BYTES: u64 = 200 * 1024 * 1024;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
const KEYCHAIN_SERVICE: &str = "app.ohmynotes.cloud";
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
const LEGACY_KEYCHAIN_SERVICE: &str = "app.ohmynote.cloud";
pub const LOCKED: &str = "this folder is end-to-end encrypted: unlock it on this device (pair it with another device, or enter the recovery key)";
const PAIR_MS: u64 = 10 * 60_000;
fn write_private(p: &Path, b: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let tmp = p.with_extension("tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e| local(&tmp, e))?;
        f.write_all(b).and_then(|_| f.sync_all()).map_err(|e| local(&tmp, e))?;
        std::fs::rename(&tmp, p).map_err(|e| local(p, e))
    }
    #[cfg(not(unix))]
    { crate::store::write_atomic(p, b).map_err(|e| local(p, e)) }
}

const LOST: &str = "this device lost track of the device list: let it in again from another device";

pub fn official_base() -> String {
    let clean = |s: &str| Some(s.trim().trim_end_matches('/').to_string()).filter(|s| !s.is_empty());
    crate::app_dirs::env_var("OH_MY_NOTES_CLOUD_API", "OH_MY_NOTE_CLOUD_API")
        .and_then(|s| clean(&s))
        .or_else(|| option_env!("OH_MY_NOTES_CLOUD_API").or(option_env!("OH_MY_NOTE_CLOUD_API")).and_then(clean))
        .unwrap_or_else(|| DEFAULT_API.into())
}

pub fn api_base() -> String { selected(&data_dir().0).unwrap_or_else(official_base) }

fn data_dir() -> (PathBuf, bool) {
    match crate::app_dirs::env_os("OH_MY_NOTES_CLOUD_HOME", "OH_MY_NOTE_CLOUD_HOME") {
        Some(d) => (PathBuf::from(d), false),
        None => (crate::store::local_data_dir(), !cfg!(test) && crate::app_dirs::home_env().is_none() && crate::app_dirs::portable().is_none()),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Chosen { #[serde(default)] base: String, #[serde(default, skip_serializing_if = "Option::is_none")] own: Option<String> }

fn chosen_file(data: &Path) -> PathBuf { data.join("cloud").join("server.json") }

fn chosen(data: &Path) -> Chosen { crate::vfs::read(chosen_file(data)).ok().and_then(|b| serde_json::from_slice::<Chosen>(&b).ok()).unwrap_or_default() }

pub fn selected(data: &Path) -> Option<String> { Some(chosen(data).base).filter(|b| !b.is_empty()) }

pub fn last_own(data: &Path) -> Option<String> { let c = chosen(data); Some(c.base).filter(|b| !b.is_empty()).or(c.own) }

pub fn select(data: &Path, base: Option<&str>) -> Result<()> {
    let p = chosen_file(data);
    let own = base.map(|b| b.trim_end_matches('/').to_string()).or_else(|| last_own(data));
    let c = Chosen { base: base.map(|b| b.trim_end_matches('/').to_string()).unwrap_or_default(), own };
    if c == Chosen::default() { return match crate::vfs::remove_file(&p) { Ok(()) => Ok(()), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()), Err(e) => Err(local(&p, e)) } }
    if let Some(d) = p.parent() { crate::vfs::create_dir_all(d).map_err(|e| local(d, e))? }
    crate::store::write_atomic(&p, &serde_json::to_vec_pretty(&c).expect("encodes")).map_err(|e| local(&p, e))
}

pub fn switch_file(data: &Path) -> PathBuf { data.join("cloud").join("sync-off") }
pub fn switched_off(data: &Path) -> bool { switch_file(data).exists() }
pub fn set_switch(data: &Path, on: bool) -> std::io::Result<()> {
    let f = switch_file(data);
    if on { return match crate::vfs::remove_file(&f) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) } }
    if let Some(d) = f.parent() { crate::vfs::create_dir_all(d)? }
    crate::vfs::write(f, b"off\n")
}

pub fn known_servers(data: &Path) -> Vec<String> {
    let mut out: Vec<String> = last_own(data).into_iter().collect();
    let mut rest: Vec<(_, String)> = crate::vfs::read_dir(data.join("cloud")).map(|d| d.flatten().filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let cfg = e.path().join("config.json");
        let at = crate::vfs::metadata(&cfg).ok()?.modified().ok()?;
        let local = name.starts_with("localhost") || name.starts_with("127.0.0.1");
        let base = format!("{}://{}", if local { "http" } else { "https" }, name.replace('_', ":"));
        (!is_official(&base) && name.contains('.')).then_some((at, base))
    }).collect()).unwrap_or_default();
    rest.sort_by_key(|x| std::cmp::Reverse(x.0));
    for (_, b) in rest { if !out.contains(&b) { out.push(b) } }
    out
}

pub fn is_official(base: &str) -> bool { base.trim().is_empty() || base == official_base() || host(base).ends_with("ohmynotes.example") }

#[derive(Clone, PartialEq, Eq)]
pub struct Connection { pub base: String, pub secret: String }

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Connection({}, …)", self.base) }
}

impl Connection {
    pub fn parse(s: &str) -> Option<Connection> {
        let s = s.trim();
        if let Some((scheme, rest)) = s.split_once("://") && crate::app_url::is_scheme(scheme) {
            let q = rest.split_once('?')?.1;
            let v = q.split('&').find_map(|p| p.strip_prefix("connect="))?;
            return Connection::parse(&unquery(v)?);
        }
        let (addr, secret) = match s.split_once('#') {
            Some((a, k)) => (a.trim(), k.trim()),
            None => { let mut w = s.split_whitespace(); let a = w.next()?; let k = w.next()?; if w.next().is_some() { return None } (a, k) }
        };
        let base = server_base(addr)?;
        let ok = (16..=200).contains(&secret.len()) && secret.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.~".contains(&c));
        ok.then(|| Connection { base, secret: secret.into() })
    }

    pub fn address_only(s: &str) -> Option<String> {
        let s = s.trim();
        if s.is_empty() || s.contains(char::is_whitespace) || Connection::parse(s).is_some() || s.contains('#') && !s.ends_with('#') { return None }
        let base = server_base(s)?;
        let name = host(&base);
        (name.contains('.') || name.starts_with("localhost")).then_some(base).filter(|b| !is_official(b))
    }

    pub fn link(&self) -> String { format!("{}/pair#{}", self.base, self.secret) }
    pub fn app_link(&self) -> String { format!("{}://open?view=sync&connect={}", crate::app_url::SCHEME, query(&self.link()).replace('/', "%2F")) }
}

pub fn qr(text: &str) -> Vec<Vec<bool>> {
    let Ok(c) = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M) else { return vec![] };
    let w = c.width();
    let dark = c.to_colors();
    (0..w).map(|y| (0..w).map(|x| dark[y * w + x] == qrcode::Color::Dark).collect()).collect()
}

pub fn qr_text(text: &str) -> String {
    let m = qr(text);
    let n = m.len() as i64;
    let at = |x: i64, y: i64| x >= 0 && y >= 0 && x < n && y < n && m[y as usize][x as usize];
    let mut out = String::new();
    let mut y = -2;
    while y < n + 2 {
        for x in -2..n + 2 { out.push(match (at(x, y), at(x, y + 1)) { (false, false) => '█', (true, false) => '▄', (false, true) => '▀', (true, true) => ' ' }) }
        out.push('\n');
        y += 2;
    }
    out
}

pub fn server_base(addr: &str) -> Option<String> {
    let addr = addr.trim().trim_end_matches('/');
    let (scheme, rest) = match addr.split_once("://") { Some((s, r)) => (s.to_ascii_lowercase(), r), None => ("https".into(), addr) };
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    let name = host.rsplit_once(':').map_or(host.as_str(), |(h, p)| if p.bytes().all(|c| c.is_ascii_digit()) { h } else { host.as_str() });
    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-.[]:".contains(&c)) { return None }
    let local = matches!(name, "localhost" | "127.0.0.1" | "[::1]");
    match scheme.as_str() { "https" => Some(format!("https://{host}")), "http" if local => Some(format!("http://{host}")), _ => None }
}

fn unquery(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => { out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?); i += 3 }
            b'+' => { out.push(b' '); i += 1 }
            c => { out.push(c); i += 1 }
        }
    }
    String::from_utf8(out).ok()
}

pub fn host(base: &str) -> String {
    let h = base.split_once("://").map_or(base, |(_, r)| r);
    h.split('/').next().unwrap_or(h).replace(':', "_")
}

pub fn web_base(base: &str) -> String {
    if base.contains("://api.") || base.contains(".api.") { base.replacen("api.", "app.", 1) } else { base.to_string() }
}

pub fn platform() -> &'static str {
    if cfg!(target_family = "wasm") { return "web" }
    match std::env::consts::OS { "macos" => "macos", "windows" => "windows", "ios" => "ios", "android" => "android", _ => "linux" }
}

pub fn app_header(platform: &str) -> String { format!("{}/{platform}", env!("CARGO_PKG_VERSION")) }

#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
pub fn http_for(base: &str, proxy: Option<&str>) -> Arc<dyn Http + Send + Sync> {
    if base.starts_with("http://") { Arc::new(UreqHttp::local()) } else { Arc::new(UreqHttp::new(proxy)) }
}

fn local(p: &Path, e: impl std::fmt::Display) -> Error { Error::Local(format!("{}: {e}", p.display())) }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub key: String,
    pub path: PathBuf,
    pub library: String,
    #[serde(default)]
    pub merge: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub user: Option<User>,
    #[serde(default)]
    pub expired: bool,
    #[serde(default)]
    pub folders: Vec<Link>,
    #[serde(default)]
    pub former: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub encrypted: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
}

impl Config {
    pub fn link(&self, key: &str) -> Option<&Link> { self.folders.iter().find(|l| l.key == key) }
    pub fn unlink(&mut self, key: &str) -> Option<Link> {
        let l = self.link(key).cloned();
        self.folders.retain(|x| x.key != key);
        if let Some(l) = &l { self.former.insert(key.into(), l.library.clone()); }
        l
    }
    pub fn link_mut(&mut self, key: &str) -> Option<&mut Link> { self.folders.iter_mut().find(|l| l.key == key) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device { pub id: String, pub name: String }

#[derive(Clone, Debug)]
pub struct Home {
    pub data: PathBuf,
    pub base: String,
    keychain: bool,
    pub ahead: super::Ahead,
    keys: KeyCache,
    mode: Arc<std::sync::OnceLock<String>>,
}

#[derive(Clone, Default)]
pub struct KeyCache(Arc<std::sync::Mutex<Option<Arc<std::sync::Mutex<Unlocked>>>>>);
impl std::fmt::Debug for KeyCache { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("KeyCache") } }

use super::e2ee::account::{DeviceKeys, Unlocked};
use super::e2ee::recovery::RecoveryKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys { Off, Ready, NeedsDevice }

pub trait Escrow: Send + Sync {
    fn get(&self, service: &str, account: &str) -> Option<String>;
    fn put(&self, service: &str, account: &str, text: &str) -> bool;
    fn available(&self) -> bool { true }
}

static ESCROW: std::sync::OnceLock<Box<dyn Escrow>> = std::sync::OnceLock::new();

pub fn set_escrow(e: Box<dyn Escrow>) { let _ = ESCROW.set(e); }

fn escrow() -> Option<&'static dyn Escrow> {
    #[cfg(target_os = "ios")]
    { let _ = ESCROW.set(Box::new(ICloudKeychain)); }
    if cfg!(test) || crate::app_dirs::home_env().is_some() || crate::app_dirs::env_os("OH_MY_NOTES_CLOUD_HOME", "OH_MY_NOTE_CLOUD_HOME").is_some() { return ESCROW.get().map(|b| &**b).filter(|_| cfg!(test)) }
    ESCROW.get().map(|b| &**b).filter(|e| e.available())
}

#[cfg(target_os = "ios")]
struct ICloudKeychain;
#[cfg(target_os = "ios")]
impl ICloudKeychain {
    fn entry_in(svc: &str, service: &str, account: &str) -> Option<keyring_core::Entry> {
        static STORE: std::sync::OnceLock<Option<Arc<keyring_core::CredentialStore>>> = std::sync::OnceLock::new();
        let store = STORE.get_or_init(|| {
            let c = std::collections::HashMap::from([("cloud-sync", "true")]);
            apple_native_keyring_store::protected::Store::new_with_configuration(&c).ok().map(|s| s as Arc<keyring_core::CredentialStore>)
        });
        keyring_core::Entry::new_in_store(store.as_ref()?, svc, &format!("{}/{account}/e2ee-escrow", host(service))).ok()
    }
}
#[cfg(target_os = "ios")]
impl Escrow for ICloudKeychain {
    fn get(&self, service: &str, account: &str) -> Option<String> {
        Self::entry_in(KEYCHAIN_SERVICE, service, account)
            .and_then(|e| e.get_password().ok())
            .filter(|t| !t.is_empty())
            .or_else(|| Self::entry_in(LEGACY_KEYCHAIN_SERVICE, service, account).and_then(|e| e.get_password().ok()).filter(|t| !t.is_empty()))
    }
    fn put(&self, service: &str, account: &str, text: &str) -> bool { Self::entry_in(KEYCHAIN_SERVICE, service, account).is_some_and(|e| e.set_password(text).is_ok()) }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct KeptKeys { device: String, trusted: Option<(u64, String)> }

impl Home {
    pub fn new() -> Home { Home::for_base(&api_base()) }

    pub fn for_base(base: &str) -> Home { let (data, keychain) = data_dir(); Home { data, base: base.into(), keychain, ahead: Default::default(), keys: Default::default(), mode: Default::default() } }

    pub fn self_hosted(&self) -> bool { !is_official(&self.base) }

    pub fn at(data: &Path, base: &str) -> Home { Home { data: data.into(), base: base.into(), keychain: false, ahead: Default::default(), keys: Default::default(), mode: Default::default() } }

    pub fn dir(&self) -> PathBuf {
        let h = host(&self.base);
        self.data.join("cloud").join(if h.is_empty() { "unconfigured" } else { &h })
    }
    pub fn keychain(&self) -> bool { self.keychain }
    fn config_file(&self) -> PathBuf { self.dir().join("config.json") }
    pub fn state_dir(&self, key: &str) -> PathBuf { self.dir().join("folders").join(key) }
    pub fn objects(&self, user: &str) -> PathBuf { self.dir().join("objects").join(user) }

    pub fn load(&self) -> Config {
        let mut c: Config = crate::vfs::read(self.config_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for l in &mut c.folders { l.path = crate::paths::rehome(std::mem::take(&mut l.path)) }
        c
    }

    pub fn save(&self, c: &Config) -> Result<()> {
        let p = self.config_file();
        if let Some(d) = p.parent() { crate::vfs::create_dir_all(d).map_err(|e| local(d, e))? }
        crate::store::write_atomic(&p, &serde_json::to_vec_pretty(c).expect("config encodes")).map_err(|e| local(&p, e))
    }

    pub fn update<T>(&self, f: impl FnOnce(&mut Config) -> T) -> Result<T> {
        let _l = self.lock_file("config.lock", true)?;
        let mut c = self.load();
        let r = f(&mut c);
        self.save(&c)?;
        Ok(r)
    }

    fn lock_file(&self, name: &str, wait: bool) -> Result<Option<crate::vfs::File>> {
        let p = self.dir().join(name);
        if let Some(d) = p.parent() { crate::vfs::create_dir_all(d).map_err(|e| local(d, e))? }
        let f = crate::vfs::OpenOptions::new().create(true).truncate(false).write(true).open(&p).map_err(|e| local(&p, e))?;
        if wait { f.lock().map_err(|e| local(&p, e))?; return Ok(Some(f)) }
        match f.try_lock() { Ok(()) => Ok(Some(f)), Err(std::fs::TryLockError::WouldBlock) => Ok(None), Err(std::fs::TryLockError::Error(e)) => Err(local(&p, e)) }
    }

    pub fn folder_lock(&self, key: &str, wait: bool) -> Result<Option<crate::vfs::File>> { self.lock_file(&format!("folders/{key}.lock"), wait) }

    pub fn device(&self) -> Result<Device> {
        let d = crate::store::device();
        let own = self.keychain || (!cfg!(test) && self.data == crate::store::local_data_dir());
        let id = self.update(|c| {
            if c.device_id.is_empty() { c.device_id = if own { d.id.clone() } else { uuid::Uuid::new_v4().to_string() } }
            c.device_id.clone()
        })?;
        Ok(Device { id, name: d.label() })
    }

    fn token_file(&self) -> PathBuf { self.dir().join("session") }

    fn entry(&self) -> Option<KeychainEntry> { self.entry_for(&host(&self.base)) }
    fn legacy_entry(&self) -> Option<KeychainEntry> { self.legacy_entry_for(&host(&self.base)) }

    #[cfg(target_os = "ios")]
    fn entry_in(&self, svc: &str, account: &str) -> Option<keyring_core::Entry> {
        static STORE: std::sync::OnceLock<Option<Arc<keyring_core::CredentialStore>>> = std::sync::OnceLock::new();
        if !self.keychain { return None }
        let store = STORE.get_or_init(|| apple_native_keyring_store::protected::Store::new().ok().map(|s| s as Arc<keyring_core::CredentialStore>));
        keyring_core::Entry::new_in_store(store.as_ref()?, svc, account).ok()
    }
    #[cfg(target_os = "ios")]
    fn entry_for(&self, account: &str) -> Option<keyring_core::Entry> { self.entry_in(KEYCHAIN_SERVICE, account) }
    #[cfg(target_os = "ios")]
    fn legacy_entry_for(&self, account: &str) -> Option<keyring_core::Entry> { self.entry_in(LEGACY_KEYCHAIN_SERVICE, account) }
    #[cfg(target_os = "android")]
    fn entry_for(&self, _account: &str) -> Option<NoKeychain> { None }
    #[cfg(target_os = "android")]
    fn legacy_entry_for(&self, _account: &str) -> Option<NoKeychain> { None }
    #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
    fn entry_for(&self, account: &str) -> Option<keyring::Entry> { if self.keychain { keyring::Entry::new(KEYCHAIN_SERVICE, account).ok() } else { None } }
    #[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
    fn legacy_entry_for(&self, account: &str) -> Option<keyring::Entry> { if self.keychain { keyring::Entry::new(LEGACY_KEYCHAIN_SERVICE, account).ok() } else { None } }
    #[cfg(target_family = "wasm")]
    fn entry_for(&self, account: &str) -> Option<WebKeychain> { (account.ends_with("/e2ee") && WEB_KEEP.with(|k| k.borrow().is_some())).then(|| WebKeychain(account.into())) }
    #[cfg(target_family = "wasm")]
    fn legacy_entry_for(&self, _account: &str) -> Option<WebKeychain> { None }

    #[cfg(not(target_family = "wasm"))]
    pub fn cloudflare_token(&self) -> Option<String> {
        let acct = format!("cloudflare@{}", host(&self.base));
        if let Some(e) = self.entry_for(&acct) && let Ok(t) = e.get_password() && !t.is_empty() { return Some(t) }
        if let Some(e) = self.legacy_entry_for(&acct) && let Ok(t) = e.get_password() && !t.is_empty() { return Some(t) }
        crate::vfs::read_to_string(self.dir().join("cloudflare")).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn set_cloudflare_token(&self, token: &str) -> Result<()> {
        if let Some(e) = self.entry_for(&format!("cloudflare@{}", host(&self.base))) && e.set_password(token).is_ok() { return Ok(()) }
        let p = self.dir().join("cloudflare");
        if let Some(d) = p.parent() { crate::vfs::create_dir_all(d).map_err(|e| local(d, e))? }
        crate::store::write_atomic(&p, token.as_bytes()).map_err(|e| local(&p, e))?;
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)); }
        Ok(())
    }

    pub fn read_token(&self) -> std::result::Result<Option<String>, String> {
        let file = || crate::vfs::read_to_string(self.token_file()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        if let Some(e) = self.entry() {
            match e.get_password() {
                Ok(t) if !t.is_empty() => return Ok(Some(t)),
                Ok(_) => {}
                Err(e) => { let what = format!("{e:?}"); if what != "NoEntry" && what != "()" { return file().map(Some).ok_or(what) } }
            }
        }
        if let Some(e) = self.legacy_entry() {
            match e.get_password() {
                Ok(t) if !t.is_empty() => return Ok(Some(t)),
                Ok(_) => {}
                Err(e) => { let what = format!("{e:?}"); if what != "NoEntry" && what != "()" { return file().map(Some).ok_or(what) } }
            }
        }
        Ok(file())
    }

    pub fn token(&self) -> Option<String> {
        if let Some(e) = self.entry() && let Ok(t) = e.get_password() && !t.is_empty() { return Some(t) }
        if let Some(e) = self.legacy_entry() && let Ok(t) = e.get_password() && !t.is_empty() { return Some(t) }
        crate::vfs::read_to_string(self.token_file()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    }

    pub fn set_token(&self, token: &str) -> Result<()> {
        if let Some(e) = self.entry() && e.set_password(token).is_ok() { let _ = crate::vfs::remove_file(self.token_file()); return Ok(()) }
        let p = self.token_file();
        if let Some(d) = p.parent() { crate::vfs::create_dir_all(d).map_err(|e| local(d, e))? }
        write_private(&p, token.as_bytes())
    }

    pub fn forget_token(&self) {
        if let Some(e) = self.entry() { let _ = e.delete_credential(); }
        if let Some(e) = self.legacy_entry() { let _ = e.delete_credential(); }
        let _ = crate::vfs::remove_file(self.token_file());
    }

    fn account_id(&self) -> String { self.load().user.map(|u| u.id).unwrap_or_default() }
    fn device_keys_file(&self) -> PathBuf { self.dir().join("e2ee").join(self.account_id()).join("device") }
    fn floor_file(&self, library: &str) -> PathBuf { self.dir().join("e2ee").join("floors").join(format!("{library}.json")) }
    fn keys_entry(&self) -> Option<KeychainEntry> { self.entry_for(&format!("{}/{}/e2ee", host(&self.base), self.account_id())) }
    fn legacy_keys_entry(&self) -> Option<KeychainEntry> { self.legacy_entry_for(&format!("{}/{}/e2ee", host(&self.base), self.account_id())) }

    fn kept(&self) -> Option<KeptKeys> {
        let text = zeroize::Zeroizing::new(self.keys_entry().and_then(|e| e.get_password().ok()).filter(|t| !t.is_empty())
            .or_else(|| self.legacy_keys_entry().and_then(|e| e.get_password().ok()).filter(|t| !t.is_empty()))
            .or_else(|| crate::vfs::read_to_string(self.device_keys_file()).ok())?);
        serde_json::from_str(&text).ok()
    }

    fn keep(&self, k: &KeptKeys) -> Result<()> {
        let text = zeroize::Zeroizing::new(serde_json::to_string(k).expect("encodes"));
        if let Some(e) = self.keys_entry() && e.set_password(&text).is_ok() { let _ = crate::vfs::remove_file(self.device_keys_file()); return Ok(()) }
        let p = self.device_keys_file();
        if let Some(d) = p.parent() { crate::vfs::create_dir_all(d).map_err(|e| local(d, e))? }
        write_private(&p, text.as_bytes())
    }

    pub fn device_keys(&self) -> Option<DeviceKeys> { self.kept().and_then(|k| DeviceKeys::decode(&zeroize::Zeroizing::new(k.device)).ok()) }

    pub fn set_device_keys(&self, k: &DeviceKeys, trusted: &(u64, String)) -> Result<()> {
        self.keep(&KeptKeys { device: k.encode().to_string(), trusted: Some(trusted.clone()) })
    }

    pub fn escrowed(&self) -> bool { escrow().is_some_and(|e| e.get(&self.base, &self.account_id()).is_some()) }

    pub fn new_recovery_code(&self, api: &Api) -> Result<String> {
        let u = self.unlocked(api)?.ok_or_else(|| Error::Locked(LOCKED.into()))?;
        let mut u = u.lock().unwrap();
        let rk = u.new_recovery_key(api).map_err(|e| Error::Locked(e.0))?;
        self.set_trusted(&u.trusted());
        Ok(rk.code().expect("a new key is made from a code"))
    }

    pub fn set_recovery_password(&self, api: &Api, password: Option<&str>) -> Result<()> {
        let u = self.unlocked(api)?.ok_or_else(|| Error::Locked(LOCKED.into()))?;
        let mut u = u.lock().unwrap();
        u.set_password(api, password).map_err(|e| Error::Locked(e.0))?;
        self.set_trusted(&u.trusted());
        Ok(())
    }

    pub fn recover_with_password(&self, api: &Api, device: &Device, password: &str) -> Result<()> {
        let u = super::e2ee::account::recover_with_password(api, password, DeviceKeys::generate(&device.id), &device.name).map_err(|e| Error::Locked(e.0))?;
        self.keep_unlocked(u);
        self.ensure_escrow(api);
        Ok(())
    }

    fn ensure_escrow(&self, api: &Api) {
        let Some(esc) = escrow() else { return };
        let Ok(Some(u)) = self.unlocked(api) else { return };
        let mut u = u.lock().unwrap();
        if u.members.escrow.as_ref().is_some_and(|r| !r.xwing.is_empty()) { return }
        let Ok(k) = u.new_escrow_key(api) else { return };
        self.set_trusted(&u.trusted());
        if !esc.put(&self.base, &self.account_id(), &zeroize::Zeroizing::new(super::e2ee::hex(k.bytes()))) { let _ = u.turn_off_escrow(api); self.set_trusted(&u.trusted()); }
    }

    pub fn forget_device_keys(&self) {
        if let Some(e) = self.keys_entry() { let _ = e.delete_credential(); }
        if let Some(e) = self.legacy_keys_entry() { let _ = e.delete_credential(); }
        let _ = crate::vfs::remove_file(self.device_keys_file());
        *self.keys.0.lock().unwrap() = None;
    }

    pub fn trusted(&self) -> Option<(u64, String)> { self.kept().and_then(|k| k.trusted) }
    fn set_trusted(&self, t: &(u64, String)) {
        let Some(mut k) = self.kept() else { return };
        if k.trusted.as_ref() == Some(t) { return }
        k.trusted = Some(t.clone());
        let _ = self.keep(&k);
    }

    pub fn unlocked(&self, api: &Api) -> Result<Option<Arc<std::sync::Mutex<Unlocked>>>> {
        if let Some(u) = self.keys.0.lock().unwrap().clone() { return Ok(Some(u)) }
        let Some(dk) = self.device_keys() else { return Ok(None) };
        let Some(t) = self.trusted() else { return Err(Error::Locked(LOST.into())) };
        let u = super::e2ee::account::unlock(api, dk, &t).map_err(|e| Error::Locked(e.0))?;
        Ok(Some(self.keep_unlocked(u)))
    }

    pub fn keep_unlocked(&self, u: Unlocked) -> Arc<std::sync::Mutex<Unlocked>> {
        if self.device_keys().is_some_and(|d| d.sign_hex() == u.device.sign_hex()) { self.set_trusted(&u.trusted()) } else { let _ = self.set_device_keys(&u.device, &u.trusted()); }
        let u = Arc::new(std::sync::Mutex::new(u));
        *self.keys.0.lock().unwrap() = Some(u.clone());
        u
    }

    pub fn refresh_keys(&self, api: &Api) -> Result<()> {
        let Some(u) = self.unlocked(api)? else { return Ok(()) };
        let r = { let mut u = u.lock().unwrap(); u.refresh(api).map(|_| u.trusted()).map_err(|e| Error::Locked(e.0)) };
        self.set_trusted(&self.removed(r)?);
        Ok(())
    }

    pub fn note_trusted(&self, u: &Unlocked) { self.set_trusted(&u.trusted()) }

    pub fn open_names(&self, api: &Api, libs: &mut [Library], known: &mut std::collections::HashMap<String, (String, String)>) {
        let mut u = None;
        for l in libs.iter_mut().filter(|l| l.encrypted() && l.name.is_empty()) {
            let Some(meta) = l.meta.clone() else { continue };
            if let Some((m, n)) = known.get(&l.id) && *m == meta { l.name = n.clone(); continue }
            if u.is_none() { match self.unlocked(api) { Ok(Some(x)) => u = Some(x), _ => return } }
            let Ok(v) = self.vault(api, &l.id) else { continue };
            let Some(u) = &u else { return };
            let Ok(n) = u.lock().unwrap().open_name(&v, &meta) else { continue };
            known.insert(l.id.clone(), (meta, n.clone()));
            l.name = n;
        }
    }

    pub fn vault(&self, api: &Api, library: &str) -> Result<Arc<super::e2ee::vault::Vault>> {
        let u = self.unlocked(api)?.ok_or_else(|| Error::Locked(LOCKED.into()))?;
        let mut u = u.lock().unwrap();
        let v = u.vault(api, library).or_else(|_| { u.refresh(api)?; self.set_trusted(&u.trusted()); u.vault(api, library) }).map_err(|e| Error::Locked(e.0));
        drop(u);
        Ok(Arc::new(self.removed(v)?))
    }

    fn removed<T>(&self, r: Result<T>) -> Result<T> {
        if let Err(Error::Locked(m)) = &r && m.starts_with(super::e2ee::account::REMOVED) { self.forget_device_keys() }
        r
    }

    pub fn floor(&self, library: &str) -> Option<(u64, String)> { crate::vfs::read(self.floor_file(library)).ok().and_then(|b| serde_json::from_slice(&b).ok()) }
    pub fn set_floor(&self, library: &str, f: &(u64, String)) {
        let p = self.floor_file(library);
        if let Some(d) = p.parent() && crate::vfs::create_dir_all(d).is_ok() { let _ = crate::store::write_atomic(&p, &serde_json::to_vec(f).expect("encodes")); }
    }

    pub fn is_encrypted(&self, library: &str) -> bool { self.load().encrypted.contains(library) }

    pub fn e2ee_mode(&self, api: &Api) -> String {
        match crate::app_dirs::env_var("OH_MY_NOTES_E2EE", "OH_MY_NOTE_E2EE").as_deref() { Some("1") => return "default".into(), Some("0") => return "off".into(), _ => {} }
        if self.device_keys().is_some() { return "default".into() }
        if let Some(m) = self.mode.get() { return m.clone() }
        match api.status() {
            Ok(s) => self.mode.get_or_init(|| s.e2ee.unwrap_or_else(|| "off".into())).clone(),
            Err(_) => "off".into(),
        }
    }

    pub fn ensure_keys(&self, api: &Api, device: &Device) -> Result<Keys> {
        use super::e2ee::account as acc;
        if self.e2ee_mode(api) == "off" { return Ok(Keys::Off) }
        if self.device_keys().is_some() {
            match self.unlocked(api) {
                Ok(_) => { self.ensure_escrow(api); return Ok(Keys::Ready) }
                Err(Error::Locked(m)) if m == LOST => self.forget_device_keys(),
                Err(Error::Locked(m)) if m.starts_with(super::e2ee::account::REMOVED) => self.forget_device_keys(),
                Err(e) => return Err(e),
            }
        }
        let err = |e: super::e2ee::Error| Error::Locked(e.0);
        let escrowed = escrow().and_then(|e| e.get(&self.base, &self.account_id()));
        if let Some(text) = &escrowed && let Some(k) = super::e2ee::unhex(text.trim()).ok().and_then(|b| <[u8; 32]>::try_from(b).ok()).map(RecoveryKey::from_bytes)
            && let Ok(u) = acc::recover(api, &k, DeviceKeys::generate(&device.id), &device.name) {
            self.keep_unlocked(u);
            self.ensure_escrow(api);
            return Ok(Keys::Ready)
        }
        if escrowed.is_none() && super::e2ee::account::KeyService::key_log(api, 0).map_err(err)?.is_empty() {
            match acc::setup(api, DeviceKeys::generate(&device.id), &device.name) {
                Ok((u, _)) => { self.keep_unlocked(u); self.ensure_escrow(api); return Ok(Keys::Ready) }
                Err(e) if !super::e2ee::account::KeyService::key_log(api, 0).map_err(err)?.is_empty() => { let _ = e; }
                Err(e) => return Err(err(e)),
            }
        }
        Ok(Keys::NeedsDevice)
    }

    pub fn join_requests(&self, api: &Api) -> Vec<String> {
        if self.device_keys().is_none() { return vec![] }
        super::e2ee::account::pending(api).unwrap_or_default()
    }

    pub fn join_requests_at(&self, api: &Api) -> Vec<(String, u64)> {
        let ids = self.join_requests(api);
        if ids.is_empty() { return vec![] }
        let opened = api.call::<api::PairBoxes>("GET", "/v1/keys/pair", None).map(|b| b.pairings).unwrap_or_default();
        ids.into_iter().map(|id| { let since = opened.iter().find(|p| p.id == id).map_or(0, |p| p.expires.saturating_sub(PAIR_MS)); (id, since) }).collect()
    }

    pub fn api(&self, http: Arc<dyn Http + Send + Sync>, platform: &str) -> Api { Api { http, base: self.base.clone(), token: self.token(), app: app_header(platform) } }

    pub fn last_state(&self, key: &str) -> Option<SyncState> {
        crate::vfs::read(self.state_dir(key).join("status.json")).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    pub fn set_last_state(&self, key: &str, s: &SyncState) {
        let d = self.state_dir(key);
        if crate::vfs::create_dir_all(&d).is_ok() { let _ = crate::store::write_atomic_with(&d.join("status.json"), &serde_json::to_vec(s).expect("status encodes"), false, crate::store::Flush::Ordered); }
    }

    pub fn other_sync(&self, key: &str) -> bool { crate::vfs::metadata(self.data.join("sync").join(key).join("github.json")).is_ok() }

    pub fn conflicts(&self, key: &str) -> usize { conflict::count(&self.data, key) }
}

impl Default for Home { fn default() -> Self { Home::new() } }

#[cfg(target_os = "ios")]
type KeychainEntry = keyring_core::Entry;
#[cfg(target_os = "android")]
type KeychainEntry = NoKeychain;
#[cfg(target_os = "android")]
struct NoKeychain;
#[cfg(target_os = "android")]
impl NoKeychain {
    fn get_password(&self) -> std::result::Result<String, ()> { Err(()) }
    fn set_password(&self, _: &str) -> std::result::Result<(), ()> { Err(()) }
    fn delete_credential(&self) -> std::result::Result<(), ()> { Ok(()) }
}
#[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
type KeychainEntry = keyring::Entry;
#[cfg(target_family = "wasm")]
type KeychainEntry = WebKeychain;

#[cfg(target_family = "wasm")]
pub struct WebKeychain(String);
#[cfg(target_family = "wasm")]
thread_local! {
    static WEB_KEYS: std::cell::RefCell<BTreeMap<String, zeroize::Zeroizing<String>>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    static WEB_KEEP: std::cell::RefCell<Option<Box<dyn Fn(&str, Option<&str>)>>> = const { std::cell::RefCell::new(None) };
}
#[cfg(target_family = "wasm")]
pub fn web_keychain_seed(account: &str, value: &str) { WEB_KEYS.with(|k| k.borrow_mut().insert(account.into(), zeroize::Zeroizing::new(value.into()))); }
#[cfg(target_family = "wasm")]
pub fn set_web_keychain(keep: Box<dyn Fn(&str, Option<&str>)>) { WEB_KEEP.with(|k| *k.borrow_mut() = Some(keep)); }
#[cfg(target_family = "wasm")]
impl WebKeychain {
    fn get_password(&self) -> std::result::Result<String, ()> { WEB_KEYS.with(|k| k.borrow().get(&self.0).map(|v| v.to_string())).ok_or(()) }
    fn set_password(&self, v: &str) -> std::result::Result<(), ()> {
        WEB_KEYS.with(|k| k.borrow_mut().insert(self.0.clone(), zeroize::Zeroizing::new(v.into())));
        WEB_KEEP.with(|k| if let Some(f) = &*k.borrow() { f(&self.0, Some(v)) });
        Ok(())
    }
    fn delete_credential(&self) -> std::result::Result<(), ()> {
        WEB_KEYS.with(|k| k.borrow_mut().remove(&self.0));
        WEB_KEEP.with(|k| if let Some(f) = &*k.borrow() { f(&self.0, None) });
        Ok(())
    }
}

impl super::e2ee::account::KeyService for Api {
    fn key_log(&self, after: u64) -> super::e2ee::Result<Vec<(u64, String)>> {
        let l: api::KeyLog = self.call("GET", &format!("/v1/keys/log?after={after}"), None).map_err(e2)?;
        Ok(l.records.into_iter().map(|r| (r.seq, r.body)).collect())
    }
    fn append_key(&self, seq: u64, body: &str) -> super::e2ee::Result<()> {
        self.call::<api::KeyLog>("POST", "/v1/keys/log", Some(serde_json::to_value(api::KeyRecord { seq, body: body.into() }).expect("encodes"))).map(|_| ()).map_err(e2)
    }
    fn key_boxes(&self) -> super::e2ee::Result<Vec<api::KeyBox>> { self.call::<api::KeyBoxes>("GET", "/v1/keys/boxes", None).map(|b| b.boxes).map_err(e2) }
    fn put_key_boxes(&self, put: &[api::KeyBox], remove: &[api::BoxAt]) -> super::e2ee::Result<()> {
        let b = api::PutKeyBoxes { boxes: put.to_vec(), remove: remove.to_vec() };
        self.call::<api::KeyBoxes>("PUT", "/v1/keys/boxes", Some(serde_json::to_value(b).expect("encodes"))).map(|_| ()).map_err(e2)
    }
    fn library_keys(&self, library: &str) -> super::e2ee::Result<Vec<api::LibraryKey>> {
        self.call::<api::LibraryKeys>("GET", &format!("/v1/libraries/{library}/keys"), None).map(|k| k.keys).map_err(e2)
    }
    fn put_library_keys(&self, library: &str, keys: &[api::LibraryKey]) -> super::e2ee::Result<()> {
        let b = api::LibraryKeys { keys: keys.to_vec() };
        self.call::<api::LibraryKeys>("PUT", &format!("/v1/libraries/{library}/keys"), Some(serde_json::to_value(b).expect("encodes"))).map(|_| ()).map_err(e2)
    }
    fn pair_open(&self) -> super::e2ee::Result<String> { self.call::<api::PairBox>("POST", "/v1/keys/pair", None).map(|b| b.id).map_err(e2) }
    fn pair_list(&self) -> super::e2ee::Result<Vec<String>> { self.call::<api::PairBoxes>("GET", "/v1/keys/pair", None).map(|b| b.pairings.into_iter().map(|p| p.id).collect()).map_err(e2) }
    fn pair_post(&self, id: &str, body: &str) -> super::e2ee::Result<()> {
        self.call::<api::PairMessages>("PUT", &format!("/v1/keys/pair/{id}"), Some(serde_json::json!({ "body": body }))).map(|_| ()).map_err(e2)
    }
    fn pair_read(&self, id: &str, after: u64) -> super::e2ee::Result<Vec<(u64, String)>> {
        self.call::<api::PairMessages>("GET", &format!("/v1/keys/pair/{id}?after={after}"), None).map(|m| m.messages.into_iter().map(|m| (m.n, m.body)).collect()).map_err(e2)
    }
    fn pair_close(&self, id: &str) -> super::e2ee::Result<()> { self.call::<serde_json::Value>("DELETE", &format!("/v1/keys/pair/{id}"), None).map(|_| ()).map_err(e2) }
    fn encrypted_libraries(&self) -> super::e2ee::Result<Vec<String>> {
        self.libraries().map(|l| l.into_iter().filter(|l| l.encrypted()).map(|l| l.id).collect()).map_err(e2)
    }
    fn sign_out_device(&self, device: &str) -> super::e2ee::Result<()> { self.revoke_device(device).map(|_| ()).map_err(e2) }
}

fn e2(e: Error) -> super::e2ee::Error { super::e2ee::Error(e.to_string()) }

impl Api {
    pub fn create_encrypted(&self, keys: &super::e2ee::account::Unlocked, name: &str) -> Result<(Library, super::e2ee::vault::Vault)> {
        let l: Library = self.call("POST", "/v1/libraries", Some(serde_json::to_value(NewLibrary { name: String::new(), format: api::FORMAT, enc: Some(api::ENC_E2EE.into()), ..Default::default() }).expect("encodes")))?;
        let v = keys.new_library(self, &l.id).map_err(|e| Error::Other(e.to_string()))?;
        let meta = keys.seal_name(&v, name);
        let l = self.call("PATCH", &format!("/v1/libraries/{}", l.id), Some(serde_json::to_value(api::RenameLibrary { name: String::new(), meta: Some(meta) }).expect("encodes")))?;
        Ok((l, v))
    }
}

pub struct Api { pub http: Arc<dyn Http + Send + Sync>, pub base: String, pub token: Option<String>, pub app: String }

pub fn query(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl Api {
    fn call<T: serde::de::DeserializeOwned>(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<T> {
        let mut headers = vec![(api::H_PROTOCOL.into(), api::PROTOCOL.to_string()), (api::H_APP.into(), self.app.clone())];
        if let Some(t) = &self.token && !t.is_empty() { headers.push(("Authorization".into(), format!("Bearer {t}"))) }
        if body.is_some() { headers.push(("Content-Type".into(), "application/json".into())) }
        let r = self.http.send(Request { method: method.into(), url: format!("{}{path}", self.base), headers, body: body.map(|b| b.to_string().into_bytes()) })?;
        if !(200..300).contains(&r.status) { return Err(api::error_from(r.status, &r.body, now() / 1000)) }
        let body = if r.body.is_empty() { b"null".to_vec() } else { r.body };
        serde_json::from_slice(&body).map_err(|e| Error::Other(format!("{path}: {e}")))
    }

    pub fn sign_in(&self, id_token: &str, device: &Device, platform: &str) -> Result<SignedIn> {
        let b = api::GoogleSignIn { id_token: id_token.into(), code: None, device_id: device.id.clone(), device_name: device.name.clone(), platform: platform.into() };
        self.call("POST", "/v1/auth/google", Some(serde_json::to_value(b).expect("encodes")))
    }
    pub fn sign_in_code(&self, code: &api::GoogleCode, device: &Device, platform: &str) -> Result<SignedIn> {
        let b = api::GoogleSignIn { id_token: String::new(), code: Some(code.clone()), device_id: device.id.clone(), device_name: device.name.clone(), platform: platform.into() };
        self.call("POST", "/v1/auth/google", Some(serde_json::to_value(b).expect("encodes")))
    }
    pub fn pair(&self, secret: &str, device: &Device, platform: &str) -> Result<SignedIn> {
        let b = api::PairSignIn { secret: secret.into(), device_id: device.id.clone(), device_name: device.name.clone(), platform: platform.into() };
        self.call("POST", "/v1/auth/pair", Some(serde_json::to_value(b).expect("encodes")))
    }
    pub fn pair_code(&self) -> Result<api::PairCode> { self.call("POST", "/v1/pair", None) }
    pub fn rotate_key(&self) -> Result<api::NewKey> { self.call("POST", "/v1/selfhost/key", None) }
    pub fn status(&self) -> Result<api::Status> { self.call("GET", "/v1/status", None) }
    pub fn logout(&self) -> Result<()> { self.call::<serde_json::Value>("POST", "/v1/auth/logout", None).map(|_| ()) }
    pub fn me(&self) -> Result<Me> { self.call("GET", "/v1/me", None) }
    pub fn link(&self, b: &api::LinkSignIn) -> Result<Vec<api::SignInMethod>> {
        self.call::<api::SignIns>("POST", "/v1/me/sign-ins", Some(serde_json::to_value(b).expect("encodes"))).map(|s| s.sign_ins)
    }
    pub fn unlink(&self, provider: &str) -> Result<Vec<api::SignInMethod>> { self.call::<api::SignIns>("DELETE", &format!("/v1/me/sign-ins/{provider}"), None).map(|s| s.sign_ins) }
    pub fn sessions(&self) -> Result<Vec<api::Session>> { self.call::<api::Sessions>("GET", "/v1/sessions", None).map(|s| s.sessions) }
    pub fn revoke(&self, id: Option<&str>) -> Result<api::Revoked> {
        self.call("DELETE", &id.map_or_else(|| "/v1/sessions".into(), |i| format!("/v1/sessions/{i}")), None)
    }
    pub fn revoke_device(&self, device: &str) -> Result<api::Revoked> { self.call("DELETE", &format!("/v1/sessions?device={device}"), None) }
    pub fn libraries(&self) -> Result<Vec<Library>> { self.call::<Libraries>("GET", "/v1/libraries", None).map(|l| l.libraries) }
    pub fn create(&self, name: &str) -> Result<Library> { self.call("POST", "/v1/libraries", Some(serde_json::to_value(NewLibrary { name: name.into(), format: api::FORMAT, ..Default::default() }).expect("encodes"))) }
    pub fn remove(&self, id: &str) -> Result<()> { self.call::<serde_json::Value>("DELETE", &format!("/v1/libraries/{id}"), None).map(|_| ()) }
    pub fn rename(&self, id: &str, name: &str) -> Result<Library> { self.call("PATCH", &format!("/v1/libraries/{id}"), Some(serde_json::to_value(api::RenameLibrary { name: name.into(), meta: None }).expect("encodes"))) }
    pub fn deleted(&self) -> Result<Vec<api::DeletedLibrary>> { self.call::<api::DeletedLibraries>("GET", "/v1/libraries?deleted=1", None).map(|l| l.libraries) }
    pub fn undelete(&self, id: &str) -> Result<Library> { self.call("POST", &format!("/v1/libraries/{id}/undelete"), None) }
    pub fn space(&self) -> Result<api::Space> { self.call("GET", "/v1/me/space", None) }
    pub fn clear_history(&self, id: &str) -> Result<api::Space> { self.clear(id, &api::ClearHistory::default()) }
    pub fn clear(&self, id: &str, what: &api::ClearHistory) -> Result<api::Space> {
        if !what.all() && !self.space()?.libraries.iter().any(|l| l.id == id && l.types.known) {
            return Err(Error::NotFound(format!("no route POST /v1/libraries/{id}/history/clear with a body")))
        }
        self.call("POST", &format!("/v1/libraries/{id}/history/clear"), (!what.all()).then(|| serde_json::to_value(what).expect("encodes")))
    }
    pub fn space_files(&self, id: &str, list: api::SpaceList, kind: Option<api::SpaceType>, sort: api::SpaceSort, offset: u64, limit: u64) -> Result<api::SpaceFiles> {
        self.call("GET", &format!("/v1/libraries/{id}/space/files?view={}&type={}&sort={}&offset={offset}&limit={limit}", list.key(), kind.map_or("all", |k| k.key()), sort.key()), None)
    }
    pub fn purge(&self, id: &str) -> Result<api::Space> { self.call("POST", &format!("/v1/libraries/{id}/purge"), None) }
    pub fn start_export(&self, history: bool) -> Result<api::Export> { self.call("POST", "/v1/me/export", Some(serde_json::to_value(api::NewExport { history }).expect("encodes"))) }
    pub fn exports(&self) -> Result<Vec<api::Export>> { self.call::<api::Exports>("GET", "/v1/me/export", None).map(|e| e.exports) }
    pub fn export(&self, id: &str) -> Result<api::Export> { self.call("GET", &format!("/v1/me/export/{id}"), None) }
    pub fn delete_account(&self, confirm: &str) -> Result<()> { self.call::<serde_json::Value>("DELETE", "/v1/me", Some(serde_json::to_value(api::DeleteAccount { confirm: confirm.into() }).expect("encodes"))).map(|_| ()) }
    pub fn history(&self, library: &str, path: &str) -> Result<Vec<FileVersion>> {
        self.call::<api::History>("POST", &format!("/v1/libraries/{library}/history"), Some(serde_json::json!({ "path": path }))).map(|h| h.versions)
    }
    pub fn log(&self, library: &str, limit: usize) -> Result<Log> { self.call("GET", &format!("/v1/libraries/{library}/log?limit={limit}"), None) }
    pub fn encrypt(&self, library: &str, b: &api::EncryptLibrary) -> Result<api::Head> {
        self.call("POST", &format!("/v1/libraries/{library}/encrypt"), Some(serde_json::to_value(b).expect("encodes")))
    }

    pub fn log_before(&self, library: &str, before: Option<u64>, limit: usize) -> Result<Log> {
        let b = before.map(|b| format!("&before={b}")).unwrap_or_default();
        self.call("GET", &format!("/v1/libraries/{library}/log?limit={limit}{b}"), None)
    }
}

pub fn sign_in(home: &Home, http: Arc<dyn Http + Send + Sync>, id_token: &str, platform: &str) -> Result<User> {
    let device = home.device()?;
    let s = home.api(http, platform).sign_in(id_token, &device, platform)?;
    keep(home, s)
}

pub fn sign_in_code(home: &Home, http: Arc<dyn Http + Send + Sync>, code: &api::GoogleCode, exchange: &dyn Fn() -> Result<String>, platform: &str) -> Result<User> {
    let device = home.device()?;
    let api = home.api(http, platform);
    let s = match api.sign_in_code(code, &device, platform) {
        Err(e) if traded_here(&e) => api.sign_in(&exchange()?, &device, platform)?,
        r => r?,
    };
    keep(home, s)
}

pub fn traded_here(e: &Error) -> bool { matches!(e, Error::Other(m) if m == "id_token" || m == "code") }

pub fn connect(http: Arc<dyn Http + Send + Sync>, c: &Connection, platform: &str) -> Result<(Home, User)> {
    let home = Home::for_base(&c.base);
    connect_in(&home, http, c, platform)?;
    select(&home.data, Some(&c.base))?;
    Ok((home.clone(), home.load().user.expect("just connected")))
}

pub fn connect_in(home: &Home, http: Arc<dyn Http + Send + Sync>, c: &Connection, platform: &str) -> Result<User> {
    let api = Api { http: http.clone(), base: c.base.clone(), token: None, app: app_header(platform) };
    let st = api.status().map_err(|e| match e { Error::Offline(m) => Error::Offline(m), _ => Error::Other(format!("{} isn't an Oh My Notes sync server", c.base)) })?;
    if !st.self_hosted() { return Err(Error::Other(format!("{} is Oh My Notes' own service: sign in instead", c.base))) }
    let device = home.device()?;
    let mut tries = 0;
    let s = loop {
        match api.pair(&c.secret, &device, platform) {
            Err(e) if !matches!(e, Error::Auth(_)) && tries < if cfg!(test) { 0 } else { 20 } => { tries += 1; std::thread::sleep(std::time::Duration::from_secs(3)) }
            r => break r?,
        }
    };
    keep(home, s)
}

fn keep(home: &Home, s: SignedIn) -> Result<User> {
    home.set_token(&s.token)?;
    let user = s.user.clone();
    home.update(|c| { c.user = Some(user); c.expired = false })?;
    let _ = set_switch(&home.data, true);
    Ok(s.user)
}

pub fn sign_out(home: &Home, http: Arc<dyn Http + Send + Sync>, platform: &str) -> Result<()> {
    let api = home.api(http, platform);
    if api.token.is_some() { let _ = api.logout(); }
    home.forget_token();
    let _ = set_switch(&home.data, true);
    home.update(|c| { c.user = None; c.expired = false; c.folders.clear(); c.former.clear() })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Synced,
    Paused { done: u64, total: u64 },
    NeedsChoice,
}

pub struct Run<'a> {
    pub home: &'a Home,
    pub http: Arc<dyn Http + Send + Sync>,
    pub token: String,
    pub user: String,
    pub device: Device,
    pub app: String,
    pub stop: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl Run<'_> {
    pub fn remote(&self, library: &str) -> Result<OhMyNotesCloud> {
        let s = Session { base: self.home.base.clone(), token: self.token.clone(), device_id: self.device.id.clone(), device_name: self.device.name.clone(), app: self.app.clone() };
        let c = OhMyNotesCloud::new(self.http.clone(), s, library).with_cache(self.home.objects(&self.user)).with_stop(self.stop.clone());
        let c = if self.home.is_encrypted(library) { c.with_vault(self.home.vault(&self.api(), library)?).with_floor(self.home.floor(library)) } else { c };
        Ok(if self.home.ahead.bytes() > 0 { c.with_ahead(self.home.ahead.clone()) } else { c })
    }
    pub fn api(&self) -> Api { Api { http: self.http.clone(), base: self.home.base.clone(), token: Some(self.token.clone()), app: self.app.clone() } }
}

struct Gate<'a> { inner: &'a dyn Folder, hidden: HashSet<String> }

const GATED: &str = "a held-back file changed remotely";

impl Folder for Gate<'_> {
    fn root(&self) -> Option<&Path> { self.inner.root() }
    fn list(&self) -> Result<Vec<Local>> { Ok(self.inner.list()?.into_iter().filter(|f| !self.hidden.contains(&f.path)).collect()) }
    fn read(&self, path: &str) -> Result<Vec<u8>> { self.inner.read(path) }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> { if self.hidden.contains(path) { return Err(Error::Other(GATED.into())) } self.inner.write(path, bytes) }
    fn remove(&self, path: &str) -> Result<()> { if self.hidden.contains(path) { return Err(Error::Other(GATED.into())) } self.inner.remove(path) }
    fn exists(&self, path: &str) -> bool { self.inner.exists(path) }
}

fn absorb(all: &mut Outcome, o: Outcome) {
    all.uploaded.extend(o.uploaded); all.downloaded.extend(o.downloaded); all.merged.extend(o.merged); all.conflicts.extend(o.conflicts);
    all.too_large.extend(o.too_large); all.large.extend(o.large); all.skipped = o.skipped; all.missing = o.missing;
    if o.commit.is_some() { all.commit = o.commit }
}

pub fn sync_folder(run: &Run, link: &Link, paused: &dyn Fn() -> bool, progress: &dyn Fn(Phase, u64, u64, Option<(u64, u64)>)) -> Result<(Done, Outcome)> {
    sync_in(run, link, &Dir(link.path.clone()), false, paused, progress)
}

pub fn sync_edit(run: &Run, link: &Link, paused: &dyn Fn() -> bool, progress: &dyn Fn(Phase, u64, u64, Option<(u64, u64)>)) -> Result<(Done, Outcome)> {
    sync_in(run, link, &Dir(link.path.clone()), true, paused, progress)
}

pub fn sync_in(run: &Run, link: &Link, folder: &dyn Folder, assume: bool, paused: &dyn Fn() -> bool, progress: &dyn Fn(Phase, u64, u64, Option<(u64, u64)>)) -> Result<(Done, Outcome)> {
    let at = std::cell::Cell::new((0u64, 0u64));
    let shown = std::cell::Cell::new((Phase::Checking, 0f64));
    let told = |p: Phase, done: u64, total: u64, bytes: Option<(u64, u64)>| {
        let first = matches!(p, Phase::FirstUpload | Phase::FirstDownload);
        if first { at.set((done, total)) }
        let bytes = bytes.map(|(b, all)| {
            if !first || all == 0 { return (b, all) }
            let (q, f) = shown.get();
            let f = if q == p { f.max(b as f64 / all as f64) } else { b as f64 / all as f64 };
            shown.set((p, f.min(1.)));
            (((f.min(1.)) * all as f64) as u64, all)
        });
        progress(p, done, total, bytes)
    };
    if !run.home.is_encrypted(&link.library) && run.home.device_keys().is_some() && run.home.e2ee_mode(&run.api()) == "default" {
        let l = run.api().libraries()?.into_iter().find(|l| l.id == link.library).ok_or_else(|| Error::NotFound("the folder's library is gone from the cloud".into()))?;
        let keyed = l.encrypted() || (super::e2ee::account::KeyService::library_keys(&run.api(), &link.library).is_ok_and(|k| !k.is_empty()) && !cut_short(run, &l));
        if keyed { run.home.update(|c| c.encrypted.insert(link.library.clone()))?; }
        else { encrypt_folder(run, link, &l.name, &|d, t| progress(Phase::Encrypting, d, t, None))?; }
    }
    let mut r = sync_inner(run, link, folder, assume, paused, &told);
    if let Err(e) = &r && encrypted_now(e) && !run.home.is_encrypted(&link.library)
        && run.api().libraries().ok().and_then(|ls| ls.into_iter().find(|l| l.id == link.library)).is_some_and(|l| l.encrypted()) {
        run.home.update(|c| c.encrypted.insert(link.library.clone()))?;
        r = sync_inner(run, link, folder, assume, paused, &told);
    }
    if r.is_err() && run.home.is_encrypted(&link.library)
        && let Some(l) = run.api().libraries().ok().and_then(|ls| ls.into_iter().find(|l| l.id == link.library)) && !l.encrypted() && cut_short(run, &l) {
        run.home.update(|c| c.encrypted.remove(&link.library))?;
        encrypt_folder(run, link, &l.name, &|d, t| progress(Phase::Encrypting, d, t, None))?;
        r = sync_inner(run, link, folder, assume, paused, &told);
    }
    if let Err(Error::Other(m)) = &r && (m.contains(super::e2ee::vault::UNKNOWN_SIGNER) || m.contains("no key for epoch")) && run.home.refresh_keys(&run.api()).is_ok() {
        r = sync_inner(run, link, folder, assume, paused, &told);
    }
    match r {
        Err(_) if paused() => { let (done, total) = at.get(); Ok((Done::Paused { done, total }, Outcome::default())) }
        r => { if r.is_ok() { settle_reversed(run, link, folder) } r }
    }
}

fn cut_short(run: &Run, l: &Library) -> bool {
    if run.home.floor(&l.id).is_some() { return false }
    let s = Session { base: run.home.base.clone(), token: run.token.clone(), device_id: run.device.id.clone(), device_name: run.device.name.clone(), app: run.app.clone() };
    let plain = OhMyNotesCloud::new(run.http.clone(), s, &l.id);
    plain.head_seq().ok().and_then(|h| h.commit).is_some_and(|h| plain.commit_obj(&h).is_ok())
}

fn encrypted_now(e: &Error) -> bool { matches!(e, Error::Other(m) if m.contains("end-to-end encrypted")) }

pub fn encrypt_new(home: &Home, api: &Api) -> bool {
    home.e2ee_mode(api) == "default" && home.device().ok().is_some_and(|d| home.ensure_keys(api, &d).is_ok_and(|k| k == Keys::Ready))
}

pub fn migration_due(home: &Home, api: &Api, link: &Link) -> bool {
    if home.is_encrypted(&link.library) || home.e2ee_mode(api) != "default" || home.unlocked(api).ok().flatten().is_none() { return false }
    api.libraries().ok().and_then(|ls| ls.into_iter().find(|l| l.id == link.library)).is_some_and(|l| !l.encrypted())
}

pub fn rename_library(home: &Home, api: &Api, id: &str, name: &str) -> Result<Library> {
    if !home.is_encrypted(id) { return api.rename(id, name) }
    let u = home.unlocked(api)?.ok_or_else(|| Error::Locked(LOCKED.into()))?;
    let v = home.vault(api, id)?;
    let meta = u.lock().unwrap().seal_name(&v, name);
    api.call("PATCH", &format!("/v1/libraries/{id}"), Some(serde_json::to_value(api::RenameLibrary { name: String::new(), meta: Some(meta) }).expect("encodes")))
}

pub fn create_library(home: &Home, api: &Api, name: &str) -> Result<Library> {
    if !encrypt_new(home, api) { return api.create(name) }
    let u = home.unlocked(api)?.ok_or_else(|| Error::Locked(LOCKED.into()))?;
    let (l, _) = api.create_encrypted(&u.lock().unwrap(), name)?;
    home.update(|c| c.encrypted.insert(l.id.clone()))?;
    Ok(l)
}

pub fn encrypt_folder(run: &Run, link: &Link, name: &str, progress: &dyn Fn(u64, u64)) -> Result<()> {
    let api = run.api();
    let u = run.home.unlocked(&api)?.ok_or_else(|| Error::Locked(LOCKED.into()))?;
    let lib = &link.library;
    if run.home.is_encrypted(lib) { return Ok(()) }
    let s = Session { base: run.home.base.clone(), token: run.token.clone(), device_id: run.device.id.clone(), device_name: run.device.name.clone(), app: run.app.clone() };
    let plain = OhMyNotesCloud::new(run.http.clone(), s.clone(), lib).with_cache(run.home.objects(&run.user));
    let (vault, keys) = {
        let u = u.lock().unwrap();
        let v = if super::e2ee::account::KeyService::library_keys(&api, lib).map_err(|e| Error::Other(e.0))?.is_empty() { u.new_library(&api, lib) } else { u.vault(&api, lib) };
        let v = Arc::new(v.map_err(|e| Error::Locked(e.0))?);
        let keys = super::e2ee::account::KeyService::library_keys(&api, lib).map_err(|e| Error::Other(e.0))?;
        (v, keys)
    };
    let meta = u.lock().unwrap().seal_name(&vault, name);
    let sealed = OhMyNotesCloud::new(run.http.clone(), s, lib).with_vault(vault);
    let dir = run.home.state_dir(&link.key);
    let saved = dir.join("encrypting.json");
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Saved { library: String, copied: Vec<(String, String)> }
    let mut copied: Vec<(String, String)> = crate::vfs::read(&saved).ok().and_then(|b| serde_json::from_slice::<Saved>(&b).ok()).filter(|s| s.library == *lib).map(|s| s.copied).unwrap_or_default();
    let keep = |copied: &[(String, String)]| -> Result<()> {
        crate::vfs::create_dir_all(&dir).map_err(|e| Error::Local(e.to_string()))?;
        crate::store::write_atomic(&saved, &serde_json::to_vec(&Saved { library: lib.clone(), copied: copied.to_vec() }).expect("encodes")).map_err(|e| Error::Local(e.to_string()))
    };
    let forget = || { let _ = crate::vfs::remove_file(&saved); };
    for _ in 0..5 {
        let mut log: Vec<api::LogEntry> = vec![];
        let mut before = None;
        loop {
            let page = api.log_before(lib, before, 500)?.commits;
            let Some(last) = page.last() else { break };
            before = Some(last.seq);
            log.extend(page);
        }
        log.reverse();
        if !copied.iter().zip(&log).all(|((p, _), e)| *p == e.commit) || copied.len() > log.len() { copied.clear() }
        let expect = log.last().map(|e| e.commit.clone());
        let total = log.len() as u64;
        let files_of = |c: &str| -> Result<std::collections::BTreeMap<String, (String, u64)>> { Ok(plain.files(c)?.into_iter().map(|(p, i)| (p, (i.sha, i.size.unwrap_or(0)))).collect()) };
        let mut prev_files = match copied.last() { Some((p, _)) => { plain.prefetch_commits(std::slice::from_ref(p)); files_of(p)? } None => Default::default() };
        progress(copied.len() as u64, total);
        const WINDOW: usize = 200;
        const GROUP: u64 = 16 * 1024 * 1024;
        let todo = log[copied.len()..].to_vec();
        for window in todo.chunks(WINDOW) {
            let ids: Vec<String> = window.iter().map(|e| e.commit.clone()).collect();
            plain.prefetch_commits(&ids);
            let mut lists = vec![];
            for e in window { lists.push(files_of(&e.commit)?) }
            let mut at = 0;
            while at < window.len() {
                let (mut end, mut bytes, mut want) = (at, 0u64, vec![]);
                let mut before = prev_files.clone();
                while end < window.len() && (end == at || bytes < GROUP) {
                    for (p, (sha, size)) in &lists[end] { if before.get(p).map(|x| &x.0) != Some(sha) { want.push(sha.clone()); bytes += size } }
                    before = lists[end].clone();
                    end += 1;
                }
                plain.prefetch_blobs(&want)?;
                let mut pending = vec![];
                let mut made = vec![];
                for (e, files) in window[at..end].iter().zip(&lists[at..end]) {
                    let c = plain.commit_obj(&e.commit)?;
                    let mut changes: Vec<(String, Option<Vec<u8>>)> = vec![];
                    for (p, (sha, _)) in files { if prev_files.get(p).map(|x| &x.0) != Some(sha) { changes.push((p.clone(), Some(plain.blob(sha)?))) } }
                    for p in prev_files.keys() { if !files.contains_key(p) { changes.push((p.clone(), None)) } }
                    let parent = made.last().map(|(_, s): &(String, String)| s.clone()).or_else(|| copied.last().map(|(_, s)| s.clone()));
                    let id = sealed.seal_copy_pending(parent.as_deref(), &c, &e.commit, &changes, &mut pending)?;
                    made.push((e.commit.clone(), id));
                    prev_files = files.clone();
                }
                sealed.upload_pending(&pending)?;
                plain.forget_blobs();
                copied.extend(made);
                keep(&copied)?;
                progress(copied.len() as u64, total);
                at = end;
            }
        }
        let by: std::collections::HashMap<&str, &str> = copied.iter().map(|(p, s)| (p.as_str(), s.as_str())).collect();
        let commits: Vec<String> = log.iter().filter_map(|e| by.get(e.commit.as_str()).map(|s| s.to_string())).collect();
        let times: Vec<u64> = log.iter().map(|e| e.time).collect();
        let body = api::EncryptLibrary { expect, commits, times, meta: meta.clone(), keys: keys.clone() };
        let mut r = api.encrypt(lib, &body);
        for wait in [2, 10, 30] {
            if !matches!(r, Err(Error::Offline(_))) { break }
            std::thread::sleep(std::time::Duration::from_secs(if cfg!(test) { 0 } else { wait }));
            r = api.encrypt(lib, &body);
        }
        match r {
            Ok(head) => {
                run.home.update(|c| c.encrypted.insert(lib.clone()))?;
                forget();
                if let Ok(mut st) = State::load(&dir) && let Some(c) = st.commit.clone() && let Some(s) = by.get(c.as_str()) { st.commit = Some(s.to_string()); st.save(&dir)?; }
                if let Some(h) = head.commit { run.home.set_floor(lib, &(copied.len() as u64, h)) }
                return Ok(())
            }
            Err(Error::Rejected) => continue,
            Err(Error::Offline(m)) => return Err(Error::Offline(m)),
            Err(e) => { forget(); return Err(e) }
        }
    }
    Err(Error::Rejected)
}

fn settle_reversed(run: &Run, link: &Link, folder: &dyn Folder) {
    for (f, c) in conflict::all(&run.home.data, &link.key) {
        if c.reverse && folder.read(&c.path).is_ok_and(|b| conflict::settled(&c, &b)) { let _ = conflict::resolve(&f); }
    }
}

fn sync_inner(run: &Run, link: &Link, folder: &dyn Folder, assume: bool, paused: &dyn Fn() -> bool, progress: &dyn Fn(Phase, u64, u64, Option<(u64, u64)>)) -> Result<(Done, Outcome)> {
    let _lock = run.home.folder_lock(&link.key, true)?;
    if !link.path.fs_is_dir() { return Err(Error::Local(format!("{} is not there", link.path.display()))) }
    let lent = Borrowing { inner: folder, extra: borrowed(&link.path, folder)? };
    let folder: &dyn Folder = if lent.extra.is_empty() { folder } else { &lent };
    let dir = run.home.state_dir(&link.key);
    let mut state = State::load(&dir)?;
    if state.repo != link.library { state = State::new(&link.library, "main"); state.save(&dir)? }
    let remote = run.remote(&link.library)?;
    if remote.sealed() && let Some(c) = state.commit.clone() && remote.commit_obj(&c).is_err()
        && let Some(h) = remote.head_seq()?.commit && let Some(s) = remote.find_migrated(&h, &c)? {
        state.commit = Some(s);
        state.save(&dir)?;
    }
    struct KeepFloor<'a>(&'a Home, &'a OhMyNotesCloud);
    impl Drop for KeepFloor<'_> { fn drop(&mut self) { if let Some(f) = self.1.floor() { self.0.set_floor(self.1.library(), &f) } } }
    let _floor = KeepFloor(run.home, &remote);
    let api = run.api();
    let theirs_device = std::cell::OnceCell::new();
    let record = |f: &engine::Found| {
        let (id, name): &(String, String) = theirs_device.get_or_init(|| f.commit.and_then(|c| remote.author(c).ok())
            .unwrap_or_else(|| (String::new(), api.log(&link.library, 1).ok().and_then(|l| l.commits.into_iter().next()).map(|c| c.device_name).unwrap_or_default())));
        if *id == run.device.id { return Ok(()) }
        let unkept = !f.reverse && !crate::objects::recording(&link.path);
        conflict::save(&run.home.data, &link.key, &conflict::Conflict { reverse: f.reverse, theirs_device_id: id.clone(), unkept, ..conflict::from_found(f.path, f.merged, f.theirs, f.places, name, now()) }).map(|_| ())
    };
    let copy = |p: &str| format!("{p}.conflict");
    let message = |paths: &[String]| engine::titles(paths).join("、");
    let window = std::cell::Cell::new((0u64, 0u64, 0u64, 0u64, 0u64));
    let on_sent = |s: crate::remote::Sent| {
        let (files, bytes, these, all_files, all_bytes) = window.get();
        let part = if s.bytes.1 == 0 { these } else { (these as u128 * s.bytes.0.min(s.bytes.1) as u128 / s.bytes.1 as u128) as u64 };
        progress(Phase::FirstUpload, (files + s.files.0).min(all_files), all_files, Some(((bytes + part).min(all_bytes), all_bytes)));
    };
    let other = |c: Option<&str>| c.and_then(|c| remote.commit_obj(c).ok()).map(|c| engine::Other { time: c.time, same_machine: c.device == run.device.id || conflict::same_computer(&c.device_name, &run.device.name, cfg!(target_family = "wasm")) });
    let mut o = Options::new(&copy, &message);
    o.record_conflict = Some(&record);
    o.other = Some(&other);
    let kept = |p: &str| {
        let who = if run.device.name.trim().is_empty() { "this device".to_string() } else { run.device.name.trim().replace(['/', '\\', ':'], " ") };
        match p.rsplit_once('.') { Some((s, e)) if !s.is_empty() && !s.ends_with('/') && !e.contains('/') => format!("{s} ({who}).{e}"), _ => format!("{p} ({who})") }
    };
    if link.apart { o.both_kept = Some(&kept); }
    let own = crate::store::device().id;
    o.own = Some(&own);
    o.first = if link.merge { First::Merge } else { First::Ask };
    o.retries = 5;
    o.too_large = api::MAX_FILE_BYTES;
    o.large = api::MAX_FILE_BYTES;

    progress(Phase::Checking, 0, 0, None);
    let mut pending: Vec<Local> = folder.list()?.into_iter().filter(|f| engine::synced(&f.path) && !state.files.contains_key(&f.path)).collect();
    pending.sort_by(|a, b| a.path.cmp(&b.path));
    let bytes: u64 = pending.iter().map(|f| f.size).sum();
    let small = pending.len() <= BATCH_FILES && bytes <= BATCH_BYTES;
    let assumed = assume && small && state.commit.is_some();
    let head = if assumed { state.commit.clone() } else { remote.head_since(state.commit.as_deref())? };
    remote.prime_head(head.clone());
    let first_total = match &head {
        Some(h) if state.commit.is_none() && (pending.is_empty() || link.merge) => {
            let tree: Vec<_> = remote.tree(h)?.into_iter().filter(|e| engine::synced(&e.path)).collect();
            let (total, all) = (tree.len() as u64, tree.iter().map(|e| e.size).sum::<u64>());
            progress(Phase::FirstDownload, (pending.len() as u64).min(total), total, Some((bytes.min(all), all)));
            Some((total, all))
        }
        _ => None,
    };
    let here = pending.len() as u64;
    let on_file = |n: u64, b: u64| if let Some((total, all)) = first_total { progress(Phase::FirstDownload, (here + n).min(total), total, Some(((bytes + b).min(all), all))) };
    if first_total.is_some() { o.on_file = Some(&on_file) }
    o.stop = Some(paused);
    let batched = !small && (head.is_none() || state.commit.is_some());
    let mut all = Outcome::default();
    if batched {
        let mut given: HashSet<String> = HashSet::new();
        let (mut done, mut sent) = (0u64, 0u64);
        o.on_sent = Some(&on_sent);
        progress(Phase::FirstUpload, 0, pending.len() as u64, Some((0, bytes)));
        loop {
            let st = State::load(&dir)?;
            let mut rest: Vec<Local> = folder.list()?.into_iter().filter(|f| engine::synced(&f.path) && !st.files.contains_key(&f.path) && !given.contains(&f.path)).collect();
            rest.sort_by(|a, b| a.path.cmp(&b.path));
            let (total, all_bytes) = (done + rest.len() as u64, sent + rest.iter().map(|f| f.size).sum::<u64>());
            if paused() { return Ok((Done::Paused { done, total }, all)) }
            if rest.is_empty() { break }
            let (mut n, mut size) = (0, 0u64);
            while n < rest.len() && n < BATCH_FILES && (n == 0 || size + rest[n].size <= BATCH_BYTES) { size += rest[n].size; n += 1 }
            let gate = Gate { inner: folder, hidden: rest[n..].iter().map(|f| f.path.clone()).collect() };
            window.set((done, sent, size, total, all_bytes));
            match engine::sync(&gate, &remote, &dir, &o) {
                Ok(out) if out.needs_choice => return Ok((Done::NeedsChoice, out)),
                Ok(out) => absorb(&mut all, out),
                Err(Error::Other(m)) if m == GATED => break,
                Err(e) => return Err(e),
            }
            given.extend(rest[..n].iter().map(|f| f.path.clone()));
            (done, sent) = (done + n as u64, sent + size);
            progress(Phase::FirstUpload, done, total, Some((sent, all_bytes)));
        }
        if !paused() {
            o.on_sent = None;
            let out = engine::sync(folder, &remote, &dir, &o)?;
            if out.needs_choice { return Ok((Done::NeedsChoice, out)) }
            absorb(&mut all, out);
            return Ok((Done::Synced, all))
        }
    }
    if state.commit.is_none() && first_total.is_none() && !pending.is_empty() {
        window.set((0, 0, bytes, here, bytes));
        o.on_sent = Some(&on_sent);
        progress(Phase::FirstUpload, 0, here, Some((0, bytes)));
    }
    let mut out = engine::sync(folder, &remote, &dir, &o)?;
    if out.stopped { return Ok((Done::Paused { done: here + out.downloaded.len() as u64, total: first_total.map_or(0, |t| t.0) }, out)) }
    if assumed && out.commit.is_none() && !out.needs_choice {
        let h = remote.head_since(State::load(&dir)?.commit.as_deref())?;
        remote.prime_head(h);
        out = engine::sync(folder, &remote, &dir, &o)?;
    }
    if out.needs_choice { return Ok((Done::NeedsChoice, out)) }
    absorb(&mut all, out);
    Ok((Done::Synced, all))
}

struct Borrowing<'a> { inner: &'a dyn Folder, extra: BTreeMap<String, PathBuf> }

impl Folder for Borrowing<'_> {
    fn root(&self) -> Option<&Path> { self.inner.root() }
    fn list(&self) -> Result<Vec<Local>> {
        let mut out = self.inner.list()?;
        let own: HashSet<String> = out.iter().map(|f| f.path.clone()).collect();
        for (path, from) in &self.extra {
            if own.contains(path) { continue }
            let Ok(m) = crate::vfs::metadata(from) else { continue };
            let modified = m.modified().ok().and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            out.push(Local { path: path.clone(), size: m.len(), modified });
        }
        Ok(out)
    }
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        match self.borrowed(path) {
            Some(from) => crate::vfs::read(from).map_err(|e| Error::Local(format!("{}: {e}", from.display()))),
            None => self.inner.read(path),
        }
    }
    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        if let Some(from) = self.borrowed(path) && crate::vfs::read(from).is_ok_and(|b| b == bytes) { return Ok(()) }
        self.inner.write(path, bytes)
    }
    fn remove(&self, path: &str) -> Result<()> {
        if self.borrowed(path).is_some() { return Ok(()) }
        self.inner.remove(path)
    }
    fn exists(&self, path: &str) -> bool { self.borrowed(path).is_some() || self.inner.exists(path) }
}

impl Borrowing<'_> {
    fn borrowed(&self, path: &str) -> Option<&PathBuf> {
        self.extra.get(path).filter(|from| !self.inner.exists(path) && from.fs_is_file())
    }
}

fn borrowed(root: &Path, folder: &dyn Folder) -> Result<BTreeMap<String, PathBuf>> {
    static LAST: std::sync::Mutex<Vec<(PathBuf, u64, BTreeMap<String, PathBuf>)>> = std::sync::Mutex::new(Vec::new());
    let library = |d: &Path| d.join(".ohmynote").join("format.json").fs_is_file();
    let outer: Vec<&Path> = root.ancestors().skip(1).filter(|d| library(d)).collect();
    if outer.is_empty() { return Ok(BTreeMap::new()) }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in folder.list()? { std::hash::Hash::hash(&(&f.path, f.size, f.modified), &mut h) }
    for d in &outer {
        let dir = crate::store::Store::assets_in(d);
        for f in Dir(dir).list().unwrap_or_default() { std::hash::Hash::hash(&(&f.path, f.size, f.modified), &mut h) }
    }
    let print = std::hash::Hasher::finish(&h);
    if let Some((_, _, b)) = LAST.lock().unwrap().iter().find(|(p, v, _)| p == root && *v == print) { return Ok(b.clone()) }
    let assets = crate::store::Store::assets_in(root);
    let base = crate::paths::portable_in(&assets, root).unwrap_or_else(|| ".assets".into());
    let found: BTreeMap<String, PathBuf> = crate::store::Store::borrowed_assets_at(root).map_err(|e| Error::Local(format!("{e:#}")))?
        .into_iter().map(|(n, from)| (format!("{base}/{n}"), from)).collect();
    let mut last = LAST.lock().unwrap();
    last.retain(|(p, _, _)| p != root);
    last.push((root.to_path_buf(), print, found.clone()));
    Ok(found)
}

pub fn folder_state(prev: &SyncState, r: &Result<(Done, Outcome)>) -> SyncState {
    match r {
        Ok((Done::Paused { done, total }, _)) => SyncState::Paused { done: *done, total: *total },
        Ok((Done::NeedsChoice, _)) => SyncState::Attention(Reason::FirstChoice),
        Ok((Done::Synced, o)) if !o.missing.is_empty() => SyncState::Attention(Reason::Missing { files: o.missing.iter().map(|(p, w)| (p.clone(), w.clone())).collect() }),
        Ok((Done::Synced, o)) if !o.too_large.is_empty() => SyncState::Attention(Reason::TooLarge { files: o.too_large.clone() }),
        Ok((Done::Synced, o)) if !o.skipped.is_empty() => SyncState::Attention(Reason::BadNames { files: o.skipped.clone() }),
        Ok((Done::Synced, _)) => SyncState::Synced { at: now() },
        Err(e) => match e {
            Error::Offline(_) => SyncState::Offline,
            Error::RateLimited { .. } | Error::Rejected => match prev { SyncState::Syncing { .. } | SyncState::Off => SyncState::Offline, p => p.clone() },
            Error::Quota(_) => SyncState::Attention(Reason::QuotaFull),
            Error::Upgrade => SyncState::Attention(Reason::Upgrade),
            Error::Auth(_) => SyncState::Attention(Reason::SignIn),
            Error::Locked(_) => SyncState::Attention(Reason::Locked),
            Error::NotFound(_) => SyncState::Attention(Reason::LibraryGone),
            Error::Local(m) => SyncState::Attention(Reason::Local { message: m.clone() }),
            Error::Other(m) => SyncState::Attention(Reason::Other { message: m.clone() }),
        },
    }
}

pub fn retry_at(e: &Error, failures: u32) -> Option<u64> {
    let backoff = |base: u64| now() + (base << failures.min(6)).min(300_000);
    match e {
        Error::RateLimited { reset: Some(t) } => Some((t * 1000).max(now() + 1000)),
        Error::RateLimited { reset: None } | Error::Rejected => Some(backoff(5_000)),
        Error::Offline(_) => Some(backoff(5_000)),
        Error::Other(_) => Some(backoff(10_000)),
        Error::Quota(_) => Some(now() + 600_000),
        Error::Auth(_) | Error::Locked(_) | Error::Upgrade | Error::NotFound(_) | Error::Local(_) => None,
    }
}

pub fn turn_on(home: &Home, api: &Api, key: &str, path: &Path, name: &str, join: Option<&str>) -> Result<Link> {
    if home.other_sync(key) { return Err(Error::Local("this folder already syncs with GitHub".into())) }
    let c = home.load();
    if let Some(l) = c.link(key) { return Ok(l.clone()) }
    let mut libraries = api.libraries()?;
    home.open_names(api, &mut libraries, &mut Default::default());
    let free = |l: &&Library| !c.folders.iter().any(|x| x.library == l.id);
    let last = State::load(&home.state_dir(key)).ok().map(|s| s.repo).filter(|r| !r.is_empty());
    let last = last.and_then(|r| libraries.iter().find(|l| l.id == r)).filter(free);
    let (library, merge) = match (join, c.former.get(key)) {
        (Some(""), _) => (create_library(home, api, &fresh_name(name, &libraries))?.id, false),
        (Some(id), _) => {
            let (id, merge) = id.strip_prefix('+').map_or((id, false), |i| (i, true));
            (libraries.iter().find(|l| l.id == id || l.name == id).ok_or_else(|| Error::NotFound(format!("no library {id}")))?.id.clone(), merge)
        }
        (None, Some(id)) if libraries.iter().any(|l| &l.id == id) => (id.clone(), true),
        (None, _) if let Some(l) = last => (l.id.clone(), true),
        (None, _) => match recognize(api, path, name, &libraries.iter().filter(free).collect::<Vec<_>>()) {
            Some(id) => (id, true),
            None => (create_library(home, api, &fresh_name(name, &libraries))?.id, false),
        },
    };
    if libraries.iter().any(|l| l.id == library && l.encrypted()) { home.update(|c| c.encrypted.insert(library.clone()))?; }
    let link = Link { key: key.into(), path: path.into(), library, merge, paused: false, apart: false };
    let l = link.clone();
    home.update(|c| { c.folders.retain(|x| x.key != key); c.former.remove(key); c.folders.push(l) })?;
    Ok(link)
}

pub fn recognize(api: &Api, path: &Path, name: &str, free: &[&Library]) -> Option<String> {
    pair(api, &[(String::new(), path.to_path_buf(), name.to_string())], free).remove("")
}

pub fn pair(api: &Api, folders: &[(String, std::path::PathBuf, String)], free: &[&Library]) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let mut taken: std::collections::HashSet<String> = Default::default();
    let id = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).ok().and_then(|v| v.get("id")?.as_str().map(str::to_string)).filter(|s| !s.is_empty());
    struct Here { key: String, path: std::path::PathBuf, name: String, files: Vec<engine::Local>, marker: Option<String> }
    let mut here: Vec<Here> = folders.iter().filter_map(|(key, path, name)| {
        let files: Vec<engine::Local> = crate::remote::engine::Dir(path.clone()).list().ok()?.into_iter().filter(|f| !f.path.starts_with(".ohmynote/")).collect();
        Some(Here { key: key.clone(), path: path.clone(), name: name.clone(), files, marker: crate::vfs::read(path.join(engine::FORMAT_FILE)).ok().and_then(|b| id(&b)) })
    }).collect();
    here.retain(|h| {
        if !h.files.is_empty() { return true }
        match free.iter().find(|l| l.name == h.name && !taken.contains(&l.id)) { Some(l) => { taken.insert(l.id.clone()); out.insert(h.key.clone(), l.id.clone()); false } None => true }
    });
    if here.is_empty() { return out }
    let mut order: Vec<&Library> = free.iter().copied().filter(|l| !taken.contains(&l.id) && here.iter().any(|h| h.name == l.name)).collect();
    order.extend(free.iter().copied().filter(|l| !taken.contains(&l.id) && !here.iter().any(|h| h.name == l.name)));
    let s = Session { base: api.base.clone(), token: api.token.clone().unwrap_or_default(), device_id: String::new(), device_name: String::new(), app: api.app.clone() };
    for l in order.into_iter().take(LOOK_AT) {
        if here.is_empty() { break }
        let Some(head) = &l.head else { continue };
        let remote = OhMyNotesCloud::new(api.http.clone(), s.clone(), &l.id);
        let Ok(tree) = remote.tree(head) else { continue };
        let marker = tree.iter().find(|e| e.path == engine::FORMAT_FILE).and_then(|e| remote.blob(&e.sha).ok()).and_then(|b| id(&b));
        let hit = here.iter().position(|h| h.marker.is_some() && h.marker == marker)
            .or_else(|| here.iter().position(|h| h.name == l.name && alike(&h.path, &h.files.iter().collect::<Vec<_>>(), &tree)));
        if let Some(i) = hit { let h = here.remove(i); out.insert(h.key, l.id.clone()); }
    }
    out
}

const LOOK_AT: usize = 12;

pub fn alike(path: &Path, own: &[&engine::Local], tree: &[Entry]) -> bool {
    let theirs: std::collections::HashMap<&str, &Entry> = tree.iter().filter(|e| !e.path.starts_with(".ohmynote/")).map(|e| (e.path.as_str(), e)).collect();
    let larger = own.len().max(theirs.len());
    if larger == 0 { return false }
    let same = own.iter().filter(|f| theirs.get(f.path.as_str()).is_some_and(|e| e.size == f.size
        && (f.size > 32 << 20 || crate::vfs::read(path.join(&f.path)).is_ok_and(|b| crate::sync_base::blob_sha(&b) == e.sha)))).count();
    same * 5 >= larger * 3 && same >= larger.min(3)
}

pub fn fresh_name(name: &str, libraries: &[Library]) -> String {
    if !libraries.iter().any(|l| l.name == name) { return name.into() }
    (2..).map(|n| format!("{name} ({n})")).find(|c| !libraries.iter().any(|l| &l.name == c)).unwrap_or_else(|| name.into())
}

pub fn merge_into(home: &Home, api: &Api, key: &str, path: &Path, name: &str, library: &str) -> Result<(Link, PathBuf)> {
    let shot = snapshot(home, path).map_err(|e| Error::Local(format!("couldn't keep a copy of {} first: {e}", path.display())))?;
    if home.load().link(key).is_some_and(|l| l.library != library) { turn_off(home, key)?; }
    let mut link = turn_on(home, api, key, path, name, Some(&format!("+{library}")))?;
    home.update(|c| if let Some(l) = c.link_mut(key) { l.apart = true })?;
    link.apart = true;
    Ok((link, shot))
}

pub fn snapshot(home: &Home, path: &Path) -> std::io::Result<PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "folder".into());
    let dir = home.data.join("before-merge");
    let stamp = now();
    let to = (0..).map(|i| dir.join(if i == 0 { format!("{stamp} {name}") } else { format!("{stamp}-{i} {name}") })).find(|p| !p.fs_exists()).expect("a free name");
    fn copy(from: &Path, to: &Path, rel: &str) -> std::io::Result<()> {
        crate::vfs::create_dir_all(to)?;
        for e in crate::vfs::read_dir(from)? {
            let e = e?;
            let n = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            if r == ".assets/thumbs" || n == ".DS_Store" { continue }
            let p = e.path();
            if e.file_type()?.is_symlink() { continue }
            if p.fs_is_dir() { copy(&p, &to.join(&n), &r)? } else { crate::vfs::copy(&p, to.join(&n))?; }
        }
        Ok(())
    }
    copy(path, &to, "").inspect_err(|_| { let _ = crate::vfs::remove_dir_all(&to); })?;
    Ok(to)
}

pub fn undo_merge(home: &Home, key: &str, path: &Path, shot: &Path, aside: impl FnOnce(&Path) -> std::io::Result<()>) -> Result<()> {
    if !shot.fs_is_dir() { return Err(Error::Local(format!("the copy taken before the merge is gone ({})", shot.display()))) }
    turn_off(home, key)?;
    let _ = home.update(|c| { c.former.remove(key); });
    aside(path).map_err(|e| Error::Local(format!("couldn't move {} aside: {e}", path.display())))?;
    if crate::vfs::rename(shot, path).is_err() {
        fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
            crate::vfs::create_dir_all(to)?;
            for e in crate::vfs::read_dir(from)? { let e = e?; let p = e.path(); if p.fs_is_dir() { copy(&p, &to.join(e.file_name()))? } else { crate::vfs::copy(&p, to.join(e.file_name()))?; } }
            Ok(())
        }
        copy(shot, path).map_err(|e| Error::Local(format!("couldn't put {} back: {e}", path.display())))?;
        let _ = crate::vfs::remove_dir_all(shot);
    }
    Ok(())
}

pub fn turn_off(home: &Home, key: &str) -> Result<Option<Link>> {
    let _lock = home.folder_lock(key, true)?;
    let link = home.update(|c| c.unlink(key))?;
    let _ = crate::vfs::remove_dir_all(home.state_dir(key));
    Ok(link)
}

pub fn download_to(run: &Run, library: &str, commit: Option<&str>, dest: &Path) -> Result<usize> {
    let remote = run.remote(library)?;
    let head = match commit { Some(c) => Some(c.to_string()), None => remote.head("main")? };
    let Some(head) = head else { return Ok(0) };
    let folder = Dir(dest.to_path_buf());
    let files: Vec<Entry> = remote.tree(&head)?.into_iter().filter(|e| safe_path(&e.path)).collect();
    let mut i = 0;
    while i < files.len() {
        let (mut j, mut size) = (i, 0u64);
        while j < files.len() && files[j].size <= 4 << 20 && j - i < 200 && (j == i || size + files[j].size <= 16 << 20) { size += files[j].size; j += 1 }
        if j == i {
            folder.write_parts(&files[i].path, &mut |put| remote.blob_parts(&files[i].sha, put))?;
            i += 1;
            continue;
        }
        let shas: Vec<String> = files[i..j].iter().map(|e| e.sha.clone()).collect();
        let got = remote.blobs(&shas)?;
        for e in &files[i..j] {
            match got.get(&e.sha) { Some(b) => folder.write(&e.path, b)?, None => folder.write(&e.path, &remote.blob(&e.sha)?)? }
        }
        i = j;
    }
    Ok(files.len())
}

pub fn version(run: &Run, library: &str, commit: &str, path: &str) -> Result<Vec<u8>> {
    let remote = run.remote(library)?;
    let (_, item) = remote.files(commit)?.into_iter().find(|(p, _)| p == path).ok_or_else(|| Error::NotFound(format!("{path} at {commit}")))?;
    remote.blob(&item.sha)
}

pub fn empty_dest(dest: &Path) -> Result<()> {
    match crate::vfs::read_dir(dest) {
        Ok(mut rd) => if rd.next().is_some() { return Err(Error::Local(format!("{} is not empty", dest.display()))) },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => crate::vfs::create_dir_all(dest).map_err(|e| local(dest, e))?,
        Err(e) => return Err(local(dest, e)),
    }
    Ok(())
}

#[cfg(test)]
#[path = "local_tests.rs"]
mod tests;
