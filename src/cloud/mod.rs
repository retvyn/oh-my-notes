mod desktop;
mod runtime;
mod twins;
pub(crate) mod e2ee;
use desktop as backend;

pub mod ui;

use fdl_core::remote::cloud::api::{FileVersion, Library, Usage};
use fdl_core::remote::cloud::conflict::Conflict;
use fdl_core::remote::cloud::status::*;
use gpui::{App, AppContext as _, BorrowAppContext as _, Global, Task};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum E2eeAct {
    Allow(String),
    Answer(bool),
    Cancel,
    Retry,
    Remove(String),
    Dismiss,
    Recover(String),
    Ignore(String),
    RecoverPassword(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Keep { Mine, Theirs, Both }

pub struct Cloud {
    status: CloudStatus,
    fake: bool,
    conflicts: HashMap<String, Vec<fdl_core::remote::cloud::conflict::Pending>>,
    conflicted: std::collections::HashSet<PathBuf>,
    view: ui::page::View,
    pairs: (String, std::collections::BTreeMap<String, String>),
}

impl Global for Cloud {}

pub fn init(cx: &mut App) {
    let fake = fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_FAKE", "OH_MY_NOTE_CLOUD_FAKE");
    let status = fake.as_deref().map(fake_status).unwrap_or_default();
    cx.set_global(Cloud { status, fake: fake.is_some(), conflicts: HashMap::new(), conflicted: Default::default(), view: Default::default(), pairs: Default::default() });
    if fake.is_none() {
        backend::init(cx);
        ui::storage::init(cx);
    }
}

pub fn selfhost_entries() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| fdl_core::app_dirs::env_var("OH_MY_NOTES_SELFHOST", "OH_MY_NOTE_SELFHOST").is_none_or(|v| v != "0"))
}

macro_rules! real {
    ($cx:expr, $body:expr) => {{
        if !$cx.global::<Cloud>().fake { $body; }
    }};
}

#[allow(dead_code)]
impl Cloud {
    pub fn status(cx: &App) -> &CloudStatus { &cx.global::<Cloud>().status }

    pub fn view(cx: &App) -> ui::page::View { cx.global::<Cloud>().view }
    pub fn set_view(cx: &mut App, f: impl FnOnce(&mut ui::page::View)) { cx.update_global::<Cloud, _>(|c, _| f(&mut c.view)) }

    pub fn folder<'a>(key: &str, cx: &'a App) -> Option<&'a FolderSync> { Self::status(cx).folders.iter().find(|f| f.key == key && f.library.is_some()) }

    pub fn is_fake(cx: &App) -> bool { cx.global::<Cloud>().fake }
    pub fn lend_fake(tops: &[(String, String, PathBuf, Option<String>)], cx: &mut App) {
        let c = cx.global::<Cloud>();
        if !c.fake || c.status.folders.iter().zip(tops).all(|(f, t)| f.key == t.0) { return }
        let tops: Vec<(String, String)> = tops.iter().map(|t| (t.0.clone(), t.1.clone())).collect();
        Self::set(cx, |s| for (f, t) in s.folders.iter_mut().zip(&tops) {
            let old = f.library.take();
            (f.key, f.name) = t.clone();
            let enc = old.as_ref().is_some_and(|l| s.e2ee.encrypted.contains(l));
            f.library = old.map(|_| format!("lib-{}", f.key));
            if enc { s.e2ee.encrypted.push(format!("lib-{}", f.key)) }
        });
    }

    fn set(cx: &mut App, f: impl FnOnce(&mut CloudStatus)) { cx.update_global::<Cloud, _>(|c, _| f(&mut c.status)) }

    pub fn ready(cx: &App) -> bool {
        if cx.global::<Cloud>().fake { return true }
        desktop::ready(cx)
    }
    pub fn sign_out(cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| { *s = CloudStatus { folders: s.folders.iter().cloned().map(|mut f| { f.library = None; f.state = SyncState::Off; f }).collect(), setup: Some(Setup::Choose), ..Default::default() } }); return }
        real!(cx, backend::sign_out(cx));
    }
    pub fn e2ee(act: E2eeAct, cx: &mut App) {
        if cx.global::<Cloud>().fake {
            Self::set(cx, |s| match act {
                E2eeAct::Allow(_) => s.e2ee.pairing = Some(Pairing::Allowing { digits: Some("4729".into()) }),
                E2eeAct::Answer(_) | E2eeAct::Cancel | E2eeAct::Retry => { s.e2ee.pairing = None; s.e2ee.joins.clear() }
                E2eeAct::Remove(id) => s.e2ee.devices.retain(|d| d.id != id),
                E2eeAct::Dismiss => s.e2ee.remind = false,
                E2eeAct::Ignore(id) => s.e2ee.joins.retain(|j| j.id != id),
                E2eeAct::Recover(_) | E2eeAct::RecoverPassword(_) => { s.e2ee.waiting = false; s.e2ee.pairing = None }
            });
            return
        }
        real!(cx, backend::e2ee(act, cx));
    }
    pub fn set_recovery_password(password: Option<String>, cx: &mut App) -> Task<Result<(), String>> {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.e2ee.password = password.is_some()); return Task::ready(Ok(())) }
        backend::set_recovery_password(password, cx)
    }
    pub fn export_recovery(cx: &mut App) {
        let show = |code: String, cx: &mut App| if let Some(h) = cx.windows().into_iter().find_map(|w| w.downcast::<crate::app::Workspace>()) {
            let _ = h.update(cx, |w, _, cx| { w.confirm = Some(crate::app::Confirm::Space(ui::space::Ask::Recovery { code })); cx.notify() });
        };
        if cx.global::<Cloud>().fake { return show("Q7T2-9KXM-4HDR-PZ8C-W3NB-6FJV-E5AG".into(), cx) }
        let task = backend::new_recovery_code(cx);
        cx.spawn(async move |cx| {
            let r = task.await;
            cx.update(|cx| match r {
                Ok(code) => show(code, cx),
                Err(e) => backend::failed(crate::localized_format!("没能导出恢复码：{}", "Couldn’t export a recovery code: {}", e), cx),
            })
        }).detach();
    }

    pub fn revoke_session(id: &str, cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.devices.retain(|d| d.id != id)); return }
        real!(cx, backend::revoke_session(id, cx));
    }

    pub fn set_sync(on: bool, cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.sync_off = !on); return }
        real!(cx, desktop::set_sync(on, cx));
    }

    pub fn set_folder(key: &str, on: bool, cx: &mut App) {
        if cx.global::<Cloud>().fake {
            let key = key.to_string();
            Self::set(cx, |s| if let Some(f) = s.folders.iter_mut().find(|f| f.key == key) {
                f.library = on.then(|| format!("fake-{key}"));
                f.state = if on { SyncState::Syncing { phase: Phase::FirstUpload, done: 0, total: 1, bytes: None } } else { SyncState::Off };
            });
            return
        }
        real!(cx, backend::set_folder(key, on, None, cx));
    }
    pub fn join(key: &str, library: &str, cx: &mut App) {
        if cx.global::<Cloud>().fake { return Self::set_folder(key, true, cx) }
        real!(cx, backend::set_folder(key, true, Some(library.to_string()), cx));
    }
    pub fn separate(key: &str, cx: &mut App) {
        if cx.global::<Cloud>().fake { return }
        real!(cx, backend::separate(key, cx));
    }
    pub fn sync_log(key: &str, cx: &App) -> String {
        let c = cx.global::<Cloud>();
        let f = c.status.folders.iter().find(|f| f.key == key);
        let mut out = format!("Oh My Notes {} · {} {} · {}\n", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH, fdl_core::time::now_ms());
        if let Some(f) = f { out += &format!("folder: {} ({})\nstate: {:?}\n", f.name, f.key, f.state); }
        if c.fake { return out }
        out += &backend::sync_log(key, cx);
        out
    }
    pub fn sync_now(key: Option<&str>, cx: &mut App) { real!(cx, backend::sync_now(key, cx)); }
    pub fn pause(key: &str, paused: bool, cx: &mut App) { real!(cx, backend::pause(key, paused, cx)); }
    pub fn download(library: &str, into: PathBuf, cx: &mut App) { real!(cx, backend::download(library, into, cx)); }
    pub fn restore(library: &str, cx: &mut App) { real!(cx, backend::restore(library, cx)); }
    pub fn start_export(history: bool, cx: &mut App) { real!(cx, backend::start_export(history, cx)); }
    pub fn download_export(id: &str, cx: &mut App) { real!(cx, backend::download_export(id, cx)); }
    pub fn load_space(cx: &mut App) { real!(cx, backend::load_space(cx)); }
    pub fn clear_history(library: &str, cx: &mut App) { real!(cx, backend::clear_history(library, cx)); }
    pub fn purge_library(library: &str, cx: &mut App) { real!(cx, backend::purge_library(library, cx)); }
    pub fn clear_space(library: &str, what: fdl_core::remote::cloud::api::ClearHistory, cx: &mut App) { real!(cx, backend::clear_space(library, what, cx)); }
    pub fn space_list(library: &str, list: fdl_core::remote::cloud::api::SpaceList, kind: Option<fdl_core::remote::cloud::api::SpaceType>, sort: fdl_core::remote::cloud::api::SpaceSort, all: bool, cx: &mut App) {
        real!(cx, backend::space_list(library, list, kind, sort, all, cx));
    }
    pub fn close_space_list(cx: &mut App) { real!(cx, backend::close_space_list(cx)); }
    pub fn note_unused(library: &str, key: &str, files: Vec<(String, u64)>, cx: &mut App) { real!(cx, backend::note_unused(library, key, files, cx)); }
    pub fn remove_library(library: &str, cx: &mut App) { real!(cx, backend::remove_library(library, cx)); }
    pub fn restore_file(library: &str, path: &str, cx: &mut App) -> Task<anyhow::Result<()>> {
        if cx.global::<Cloud>().fake { return Task::ready(Ok(())) }
        backend::restore_file(library, path, cx)
    }
    pub fn remove_from_cloud(key: &str, cx: &mut App) {
        if cx.global::<Cloud>().fake { return Self::set_folder(key, false, cx) }
        real!(cx, backend::remove_from_cloud(key, cx));
    }
    pub fn merge_first(key: &str, cx: &mut App) { real!(cx, backend::merge_first(key, cx)); }
    pub fn moved(key: &str, path: &std::path::Path, cx: &mut App) { real!(cx, backend::moved(key, path, cx)); }
    pub fn focused(cx: &mut App) { real!(cx, backend::focused(cx)); }
    pub fn check_joins(cx: &mut App) { real!(cx, backend::check_joins(cx)); }
    pub fn saved(file: &Path, cx: &mut App) {
        if cx.has_global::<Cloud>() {
            real!(cx, backend::saved(file, cx));
            real!(cx, ui::storage::notify_saved(file, cx));
        }
    }
    pub fn watched(file: &Path, cx: &mut App) -> bool { cx.has_global::<Cloud>() && !cx.global::<Cloud>().fake && backend::watched(file, cx) }

    pub fn has_conflict(file: &Path, cx: &App) -> bool { cx.try_global::<Cloud>().is_some_and(|c| c.conflicted.contains(file)) }
    pub fn conflict_under(dir: &Path, cx: &App) -> bool { cx.try_global::<Cloud>().is_some_and(|c| c.conflicted.iter().any(|f| f.starts_with(dir))) }
    pub fn any_conflict(cx: &App) -> bool { cx.try_global::<Cloud>().is_some_and(|c| !c.conflicted.is_empty()) }

    pub fn conflicts(key: &str, path: &str) -> Vec<(PathBuf, Conflict)> { backend::conflicts(key, path) }
    pub fn resolve(record: &Path, keep: Keep, cx: &mut App) {
        real!(cx, if let Err(e) = backend::resolve(record, keep, cx) { crate::logging::write(&format!("cloud: resolving a conflict: {e:#}")) });
    }

    pub fn history(key: &str, path: &str, cx: &mut App) -> Task<anyhow::Result<Vec<FileVersion>>> {
        if !cx.global::<Cloud>().fake { return backend::history(key, path, cx) }
        let _ = (key, path);
        cx.background_spawn(async { Ok(vec![]) })
    }
    pub fn folder_history(key: &str, root: PathBuf, cx: &mut App) -> Task<anyhow::Result<fdl_core::history_ops::Hist>> {
        if !cx.global::<Cloud>().fake { return backend::folder_history(key, root, cx) }
        let _ = (key, root);
        cx.background_spawn(async { Err(anyhow::anyhow!("no history here")) })
    }

    pub fn mirror_place(cx: &mut App) -> Option<fdl_core::mirror::Place> {
        if cx.global::<Cloud>().fake { return None }
        backend::mirror_place(cx)
    }
    pub fn synced_commit(key: &str, cx: &mut App) -> Option<String> { backend::synced_commit(key, cx) }
    pub fn mirror_push(key: &str, root: PathBuf, force: bool, cx: &mut App) -> Task<anyhow::Result<fdl_core::mirror::Report>> {
        backend::mirror_push(key, root, force, cx)
    }

    pub fn version(key: &str, sha: &str, cx: &mut App) -> Task<anyhow::Result<Vec<u8>>> {
        if !cx.global::<Cloud>().fake { return backend::version(key, sha, cx) }
        let _ = (key, sha);
        cx.background_spawn(async { Ok(vec![]) })
    }
    pub fn version_at(key: &str, commit: &str, path: &str, cx: &mut App) -> Task<anyhow::Result<Vec<u8>>> {
        if !cx.global::<Cloud>().fake { return backend::version_at(key, commit, path, cx) }
        let _ = (key, commit, path);
        cx.background_spawn(async { Ok(vec![]) })
    }

    pub fn reconnect(base: &str, cx: &mut App) {
        if cx.global::<Cloud>().fake { let base = base.to_string(); Self::set(cx, |s| s.setup = Some(Setup::Address { base: base.clone(), cloudflare: false })); return }
        real!(cx, backend::reconnect(base, cx));
    }
    pub fn use_own(cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.setup = Some(Setup::Choose)); return }
        real!(cx, backend::use_own(cx));
    }
    pub fn offer(link: &str, cx: &mut App) {
        if !selfhost_entries() { return }
        let link = link.to_string();
        Self::set(cx, |s| s.setup = Some(Setup::Offer { link: link.clone() }));
        real!(cx, backend::offer(link, cx));
    }
    pub fn await_token(cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.setup = Some(Setup::Token { china: false, recover: None })); return }
        real!(cx, backend::await_token(None, cx));
    }
    pub fn recover(token: Option<&str>, base: &str, cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.setup = Some(Setup::Connecting)); return }
        real!(cx, backend::recover(token, base, cx));
    }
    pub fn connect(text: &str, cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.setup = Some(Setup::Connecting)); return }
        real!(cx, backend::connect(text, cx));
    }
    pub fn deploy(token: &str, domain: Option<String>, cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.setup = Some(Setup::Deploying { step: 2, of: 6 })); return }
        real!(cx, backend::deploy(token, domain, cx));
    }
    pub fn pair_device(cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.setup = Some(Setup::Link { link: "https://sync.example.workers.dev/pair#qp_fake000000000000000000000".into(), app_link: "ohmynotes://open?view=sync&connect=https%3A%2F%2Fsync.example.workers.dev%2Fpair%23qp_fake000000000000000000000".into(), expires: Some(fdl_core::remote::cloud::now() + 600_000), key: false })); return }
        real!(cx, backend::pair_device(cx));
    }
    pub fn rotate_key(cx: &mut App) { real!(cx, backend::rotate_key(cx)); }
    pub fn upgrade_server(cx: &mut App) {
        real!(cx, backend::upgrade_server(cx));
    }
    pub fn dismiss_setup(cx: &mut App) {
        if cx.global::<Cloud>().fake { Self::set(cx, |s| s.setup = None); return }
        real!(cx, backend::dismiss_setup(cx));
    }

    pub fn sample(state: &str) -> CloudStatus { fake_status(state) }
}

fn fake_status(state: &str) -> CloudStatus {
    let account = AccountState::SignedIn { email: String::new(), name: "Oh My Notes".into(), picture: None };
    let usage = Some(Usage { current: 312 << 20, history: 41 << 20, quota: 4 << 30, pending: 0 });
    let server = Some(OwnServer { base: "https://sync.example.workers.dev".into(), info: Some(fdl_core::remote::cloud::api::ServerInfo { version: env!("CARGO_PKG_VERSION").into(), storage: "do".into(), region: "apac".into(), key: "set".into(), quota: 4 << 30 }), cloudflare: true });
    let folder = |key: &str, name: &str, state: SyncState, on: bool| FolderSync { key: key.into(), name: name.into(), library: on.then(|| format!("lib-{key}")), state, conflicts: 0 };
    let now = fdl_core::remote::cloud::now();
    let device = |id: &str, kind: &str, name: &str, version: &str, last_seen: u64, current: bool| fdl_core::remote::cloud::api::Session { id: id.into(), kind: kind.into(), device_name: name.into(), platform: String::new(), app_version: version.into(), created: last_seen, last_seen, current };
    let elsewhere = vec![Library { id: "lib-x".into(), name: "Work".into(), format: 6, head: None, created: now, updated: now - 3_600_000, bytes: 120 << 20, files: 860 , ..Default::default() }];
    match state {
        "signed-out" => CloudStatus { setup: Some(Setup::Choose), ..Default::default() },
        "sync-off" => CloudStatus { sync_off: true, ..Default::default() },
        "sync-off-in" => { let mut s = fake_status("synced"); s.sync_off = true; for f in &mut s.folders { (f.library, f.state) = (None, SyncState::Off) } s.elsewhere.clear(); s }
        "syncing" => CloudStatus { account, usage, server, folders: vec![
            folder("k1", "Oh My Notes", SyncState::Syncing { phase: Phase::FirstUpload, done: 312, total: 2048, bytes: None }, true),
            folder("k2", "Notes", SyncState::Synced { at: now - 120_000 }, true),
        ], elsewhere,
            export: Some(fdl_core::remote::cloud::api::Export { id: "x2".into(), status: "running".into(), history: true, created: now - 20_000, ready: None, expires: None, bytes: 0, files: 0, url: None }),
            ..Default::default() },
        "attention" => CloudStatus { account, usage, server, folders: vec![
            folder("k1", "Oh My Notes", SyncState::Attention(Reason::TooLarge { files: vec![("videos/demo.mov".into(), 3 << 30)] }), true),
            folder("k2", "Notes", SyncState::Attention(Reason::FirstChoice), true),
            folder("k3", "Archive", SyncState::Off, false),
        ], elsewhere, ..Default::default() },
        "missing" => CloudStatus { account, usage, server, folders: vec![
            folder("k1", "Oh My Notes", SyncState::Attention(Reason::Missing { files: vec![("pictures/IMG_0745.heic".into(), fdl_core::remote::engine::Why::Failed("timed out".into()))] }), true),
            folder("k2", "Notes", SyncState::Synced { at: now - 120_000 }, true),
        ], elsewhere, ..Default::default() },
        "e2ee-several" => {
            let mut s = fake_status("synced");
            s.e2ee.joins = vec![fake_join("p1", 2), fake_join("p2", 1)];
            s
        }
        "e2ee" | "e2ee-allowing" | "e2ee-qr" => {
            let mut s = fake_status("synced");
            s.e2ee.joins = vec![fake_join("p1", 2)];
            s.e2ee.pairing = match state { "e2ee-allowing" => Some(Pairing::Allowing { digits: Some("4729".into()) }), "e2ee-qr" => Some(Pairing::Showing { code: "ohmynotes://pair?p=demo&k=0123456789abcdef".into(), digits: None }), _ => None };
            if state == "e2ee" { s.e2ee.devices.truncate(1); s.e2ee.remind = true }
            s
        }
        "e2ee-browser" | "e2ee-first" => {
            let mut s = fake_status("synced");
            s.e2ee = fdl_core::remote::cloud::status::E2ee { on: true, waiting: true, encrypted: vec!["lib-k1".into()], needs_app: state == "e2ee-first",
                request: (state == "e2ee-browser").then(|| "p_3k9x2m7q".into()), pairing: (state == "e2ee-browser").then_some(Pairing::Asking { digits: None }), ..Default::default() };
            s
        }
        "e2ee-waiting" | "e2ee-asking" => {
            let mut s = fake_status("synced");
            s.e2ee = fdl_core::remote::cloud::status::E2ee { on: true, waiting: true, encrypted: vec!["lib-k1".into()], pairing: Some(Pairing::Asking { digits: (state == "e2ee-asking").then(|| "4729".into()) }), ..Default::default() };
            s.elsewhere = ["lib-x1", "lib-x2"].map(|id| fdl_core::remote::cloud::api::Library { id: id.into(), enc: Some(fdl_core::remote::cloud::api::ENC_E2EE.into()), meta: Some("sealed".into()), files: 12, bytes: 3 << 20, ..Default::default() }).to_vec();
            s
        }
        "offline" => CloudStatus { account, usage, server, folders: vec![folder("k1", "Oh My Notes", SyncState::Offline, true)], elsewhere: vec![], ..Default::default() },
        "full" => {
            use fdl_core::remote::cloud::api::{Ages, Amount, Duplicates, Kept, Kinds, LibrarySpace, Sized, Space, SpaceFile, Types};
            let am = |mb: u64, files: u64| Amount { bytes: mb << 20, files };
            let notes = LibrarySpace { id: "lib-k1".into(), name: "Oh My Notes".into(), deleted: None, current: am(1900, 1331),
                kinds: Kinds { documents: am(1, 8), attachments: am(1897, 655), trash: am(2, 602), other: Amount { bytes: 40 << 10, files: 66 } },
                history: am(148, 37),
                largest: vec![Sized { path: ".assets/旅行视频.mov".into(), size: 210 << 20 }, Sized { path: ".assets/IMG_2041.HEIC".into(), size: 18 << 20 }, Sized { path: ".assets/扫描件.pdf".into(), size: 12 << 20 }],
                largest_history: vec![Kept { path: ".assets/旧封面.png".into(), bytes: 96 << 20, versions: 1, deleted: true }, Kept { path: "周报.md".into(), bytes: 2 << 20, versions: 14, deleted: false }],
                types: Types { known: true, documents: am(1, 8), pictures: am(1610, 540), files: am(287, 115), tables: Amount { bytes: 300 << 10, files: 3 }, internal: Amount { bytes: 40 << 10, files: 66 }, trash: am(2, 602) },
                history_deleted: am(97, 3), history_internal: Amount { bytes: 12 << 10, files: 9 }, history_age: Ages { d7: 140 << 20, d30: 112 << 20, d90: 20 << 20 },
                duplicates: Duplicates { groups: 2, files: 5, bytes: 24 << 20 } };
            let old = LibrarySpace { id: "lib-old".into(), name: "Old drafts".into(), deleted: Some(now - 2 * 86_400_000), current: am(3, 214), ..Default::default() };
            let usage = Usage { current: 1100 << 20, history: 660 << 20, quota: 2 << 30, pending: 650 << 20 };
            let file = |path: &str, mb: f64, versions: u64, history: u64| SpaceFile { path: path.into(), size: (mb * 1048576.) as u64, sha: Some("s".into()), time: now - 3 * 86_400_000, versions, history_bytes: history, deleted: false, copies: 1, group: None };
            let open = fdl_core::remote::cloud::status::SpaceOpen { library: "lib-k1".into(), total: 655,
                items: vec![file(".assets/9a1c04e2-旅行视频.mov", 210., 1, 0), file(".assets/IMG_2041.HEIC", 18.4, 2, 16 << 20), file(".assets/files/7c21e9/扫描件.pdf", 12.3, 1, 0), file(".assets/6191bdf9-研究地图.png", 4.3, 3, 9 << 20)],
                users: [(".assets/IMG_2041.HEIC".to_string(), vec!["旅行/京都.md".to_string()]), (".assets/files/7c21e9/扫描件.pdf".to_string(), vec!["合同.xml".to_string()]), (".assets/6191bdf9-研究地图.png".to_string(), vec!["研究地图.xml".to_string(), "周报.md".to_string()])].into(),
                ..Default::default() };
            let unused = [("lib-k1".to_string(), ("k1".to_string(), vec![("旧封面.png".to_string(), 6 << 20), ("截图 3.png".to_string(), 2 << 20)]))].into();
            CloudStatus { account, usage: Some(usage), server, folders: vec![folder("k1", "Oh My Notes", SyncState::Attention(Reason::QuotaFull), true)], elsewhere: vec![],
                space: Some(SpaceView { space: Some(Space { usage, libraries: vec![notes], deleted: vec![old] }), open: Some(open), unused, ..Default::default() }), ..Default::default() }
        }
        _ => CloudStatus { account, usage, server, folders: vec![
            folder("k1", "Oh My Notes", SyncState::Synced { at: now - 120_000 }, true),
            folder("k2", "Notes", SyncState::Off, false),
        ], elsewhere, devices: vec![
            device("d1", "app", "Han’s MacBook Pro", "0.2.1", now - 60_000, true),
            device("d2", "app", "Office PC", "0.2.1", now - 26 * 3_600_000, false),
            device("d3", "web", "Chrome on macOS", "", now - 3 * 86_400_000, false),
        ],
            deleted: vec![fdl_core::remote::cloud::api::DeletedLibrary {
                library: Library { id: "lib-old".into(), name: "Old drafts".into(), format: 6, head: None, created: now - 90 * 86_400_000, updated: now - 3 * 86_400_000, bytes: 3 << 20, files: 214 , ..Default::default() },
                deleted: now - 2 * 86_400_000, purge_at: now + 28 * 86_400_000 }],
            export: Some(fdl_core::remote::cloud::api::Export { id: "x1".into(), status: "ready".into(), history: false, created: now - 600_000, ready: Some(now - 300_000), expires: Some(now + 86_400_000 - 300_000), bytes: 48 << 20, files: 2310, url: None }),
            e2ee: fdl_core::remote::cloud::status::E2ee { on: true, encrypted: vec!["lib-k1".into()], recovery: true,
                devices: vec![E2eeDevice { id: "e1".into(), name: "Han’s MacBook Pro".into(), here: true, since: 1_765_000_000_000, ..Default::default() }, E2eeDevice { id: "e2".into(), name: "Han’s iPhone".into(), via: "recovery".into(), since: 1_765_100_000_000, ..Default::default() },
                    E2eeDevice { id: "e3".into(), name: "Han’s MacBook Pro".into(), since: 1_765_200_000_000, ..Default::default() }], ..Default::default() },
            ..Default::default() },
    }
}

pub fn locked(l: &fdl_core::remote::cloud::api::Library) -> bool { l.encrypted() && l.name.is_empty() }

pub(crate) fn default_place(name: &str, cx: &App) -> PathBuf {
    let docs = dirs::document_dir().or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents"))).unwrap_or_default();
    let clean: String = name.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c }).collect();
    let clean = if clean.trim().is_empty() { "Oh My Notes".to_string() } else { clean.trim().to_string() };
    let first = docs.join(&clean);
    let synced = |p: &std::path::Path| {
        let store = cx.global::<crate::shared_store::SharedStore>();
        Cloud::status(cx).folders.iter().any(|f| f.library.is_some() && store.top_keys_dirs().iter().any(|(k, d)| *k == f.key && d == p))
    };
    if first.is_dir() && !synced(&first) && crate::guides::pristine(&first) {
        match crate::guides::put_away(&first) {
            Ok(()) => return first,
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {}
            Err(e) => crate::logging::write(&format!("cloud: {}: {e}", first.display())),
        }
    }
    (1..).map(|n| docs.join(if n == 1 { clean.clone() } else { format!("{clean} ({n})") }))
        .find(|p| !p.exists() || std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_none())).unwrap()
}

pub fn failed(m: String, cx: &mut App) { backend::failed(m, cx) }

fn fake_join(id: &str, minutes: u64) -> fdl_core::remote::cloud::status::E2eeJoin {
    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    fdl_core::remote::cloud::status::E2eeJoin { id: id.into(), since: now.saturating_sub(minutes * 60_000) }
}
