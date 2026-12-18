use super::api::{Library, Session, SignInMethod, Usage};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudStatus {
    pub account: AccountState,
    pub usage: Option<Usage>,
    pub folders: Vec<FolderSync>,
    pub elsewhere: Vec<Library>,
    #[serde(default)]
    pub paired: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pending: std::collections::BTreeMap<String, Vec<super::conflict::Pending>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<Session>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in_error: Option<String>,
    #[serde(default)]
    pub deleted: Vec<super::api::DeletedLibrary>,
    #[serde(default)]
    pub export: Option<super::api::Export>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_ins: Vec<SignInMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<OwnServer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<Setup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceView>,
    #[serde(default, skip_serializing_if = "E2ee::is_off")]
    pub e2ee: E2ee,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync_off: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2ee {
    pub on: bool,
    #[serde(default)]
    pub waiting: bool,
    #[serde(default)]
    pub encrypted: Vec<String>,
    #[serde(default)]
    pub devices: Vec<E2eeDevice>,
    #[serde(default)]
    pub joins: Vec<E2eeJoin>,
    #[serde(default)]
    pub pairing: Option<Pairing>,
    #[serde(default)]
    pub recovery: bool,
    #[serde(default)]
    pub remind: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    #[serde(default)]
    pub needs_app: bool,
    #[serde(default)]
    pub password: bool,
    #[serde(default)]
    pub recovering: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recover_error: Option<String>,
}

impl E2ee {
    pub fn is_off(&self) -> bool { !self.on }
}

fn is_zero(n: &u64) -> bool { *n == 0 }

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeDevice {
    pub id: String,
    pub name: String,
    pub here: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub via: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub since: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2eeJoin { pub id: String, pub since: u64 }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pairing {
    Allowing { digits: Option<String> },
    Asking { digits: Option<String> },
    Showing { code: String, digits: Option<String> },
    Done(String),
    Stopped(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceView {
    #[serde(default)]
    pub space: Option<super::api::Space>,
    #[serde(default)]
    pub busy: Option<String>,
    #[serde(default)]
    pub open: Option<SpaceOpen>,
    #[serde(default)]
    pub unused: std::collections::BTreeMap<String, (String, Vec<(String, u64)>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceOpen {
    pub library: String,
    #[serde(default)]
    pub list: super::api::SpaceList,
    #[serde(default)]
    pub kind: Option<super::api::SpaceType>,
    #[serde(default)]
    pub sort: super::api::SpaceSort,
    #[serde(default)]
    pub items: Vec<super::api::SpaceFile>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub users: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub here: std::collections::BTreeSet<String>,
    #[serde(default)]
    pub unsupported: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnServer {
    pub base: String,
    #[serde(default)]
    pub info: Option<super::api::ServerInfo>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloudflare: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Setup {
    Choose,
    Offer { link: String },
    Token { china: bool, #[serde(default, skip_serializing_if = "Option::is_none")] recover: Option<String> },
    Address { base: String, #[serde(default)] cloudflare: bool },
    Deploying { step: usize, of: usize },
    Connecting,
    Failed { message: String },
    Keep { link: String, app_link: String },
    Link { link: String, app_link: String, expires: Option<u64>, key: bool },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AccountState {
    #[default]
    SignedOut,
    SigningIn,
    SignedIn { email: String, name: String, picture: Option<String> },
    Expired { email: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderSync {
    pub key: String,
    pub name: String,
    pub library: Option<String>,
    pub state: SyncState,
    pub conflicts: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SyncState {
    #[default]
    Off,
    Synced { at: u64 },
    Syncing { phase: Phase, done: u64, total: u64, bytes: Option<(u64, u64)> },
    Offline,
    Paused { done: u64, total: u64 },
    Attention(Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase { Checking, Uploading, Downloading, FirstUpload, FirstDownload, Encrypting }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Reason {
    QuotaFull,
    TooLarge { files: Vec<(String, u64)> },
    BadNames { files: Vec<String> },
    Missing { files: Vec<(String, crate::remote::engine::Why)> },
    SignIn,
    Upgrade,
    FirstChoice,
    LibraryGone,
    OtherSync,
    LocalOnly,
    Locked,
    Local { message: String },
    Other { message: String },
}
