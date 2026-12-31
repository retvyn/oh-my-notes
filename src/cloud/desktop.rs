use super::runtime::{self, Event, Runtime};
use super::{Cloud, Keep};
use fdl_core::remote::cloud::api::{self, FileVersion};
use fdl_core::remote::cloud::conflict::{self, Conflict, Pick};
use fdl_core::remote::cloud::local::{self, Home, Link};
use fdl_core::remote::cloud::status::*;
use fdl_core::remote::{Error, SyncRemote};
use gpui::{App, AppContext as _, BorrowAppContext as _, Global, Task};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const TURN: Duration = Duration::from_millis(200);
#[cfg_attr(any(target_os = "ios", target_os = "android"), allow(dead_code))]
const BEAT: Duration = Duration::from_secs(2);

struct Rt(Runtime);
impl Global for Rt {}

#[derive(Clone, Default)]
struct InFlight(Arc<std::sync::Mutex<std::collections::HashSet<String>>>);
impl Global for InFlight {}

struct InFlightGuard {
    set: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    key: String,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.set.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.key);
    }
}

impl InFlight {
    fn try_acquire(&self, key: impl Into<String>) -> Option<InFlightGuard> {
        let key = key.into();
        let mut set = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !set.insert(key.clone()) { return None }
        Some(InFlightGuard { set: self.0.clone(), key })
    }
}

fn acquire_in_flight(key: impl Into<String>, cx: &mut App) -> Option<InFlightGuard> {
    cx.default_global::<InFlight>().try_acquire(key)
}

fn the(cx: &mut App) -> Option<&mut Runtime> { if cx.has_global::<Rt>() { Some(&mut cx.global_mut::<Rt>().0) } else { None } }

fn cloud_configured(home: &Home) -> bool {
    home.self_hosted() || !local::known_servers(&home.data).is_empty()
}

#[cfg(any(test, target_os = "ios", target_os = "android"))]
fn should_poll_tick(has_events: bool, ticks: u32) -> bool {
    has_events || ticks.is_multiple_of(10)
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn spawn_event_relay<T: Send + 'static>(rx: std::sync::mpsc::Receiver<T>, beat: Duration) -> (Arc<async_lock::Semaphore>, std::sync::mpsc::Receiver<T>) {
    let sem = Arc::new(async_lock::Semaphore::new(0));
    let (tx, events) = std::sync::mpsc::channel::<T>();
    let wake = sem.clone();
    let _ = std::thread::Builder::new().name("cloud-events".into()).spawn(move || loop {
        match rx.recv_timeout(beat) {
            Ok(e) => if tx.send(e).is_err() { break },
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        wake.add_permits(1);
    });
    (sem, events)
}

pub fn init(cx: &mut App) {
    fdl_core::remote::proxy::set_override(Some(crate::settings::prefs().sync_proxy.clone()));
    if cloud_configured(&Home::new()) {
        ensure_started(cx);
    } else {
        cx.update_global::<Cloud, _>(|c, _| c.status.sync_off = true);
        if cx.has_global::<crate::shared_store::SharedStore>() { rebuild(cx) }
    }
}

fn ensure_started(cx: &mut App) {
    if cx.has_global::<Rt>() { return }
    let (rt, rx) = Runtime::start();
    cx.set_global(Rt(rt));
    if cx.has_global::<crate::shared_store::SharedStore>() { rebuild(cx) }
    cx.background_spawn(async { fdl_core::remote::proxy::route() }).detach();
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let woken: Option<Arc<async_lock::Semaphore>> = None;
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let (woken, rx) = {
        let (sem, events) = spawn_event_relay(rx, BEAT);
        (Some(sem), events)
    };
    cx.spawn(async move |cx| {
        let (mut ticks, mut beats) = (0u32, 0u32);
        let (mut beat_at, mut last) = (web_time::Instant::now(), web_time::Instant::now());
        loop {
            match &woken {
                Some(sem) => {
                    sem.acquire().await.forget();
                    while let Some(g) = sem.try_acquire() { g.forget() }
                    let since = last.elapsed();
                    if since < TURN { cx.background_executor().timer(TURN - since).await; }
                }
                None => cx.background_executor().timer(TURN).await,
            }
            last = web_time::Instant::now();
            let events: Vec<Event> = rx.try_iter().collect();
            ticks = ticks.wrapping_add(1);
            let beat = if woken.is_some() { beat_at.elapsed() >= BEAT } else { ticks.is_multiple_of(10) };
            if beat { beat_at = last; beats = beats.wrapping_add(1); }
            #[cfg(any(target_os = "ios", target_os = "android"))]
            if !should_poll_tick(!events.is_empty(), ticks) { continue }
            cx.update(|cx| {
                if !cx.has_global::<Rt>() { return }
                let changed = !events.is_empty();
                for e in events { apply(e, cx) }
                if beat { adopt_downloads(cx); rebuild(cx); twins(cx) } else if changed { rebuild(cx) }
                if let Some(rt) = the(cx) { rt.retry_account() }
                if let Some(rt) = the(cx) && rt.e2ee.due_reask() && let Some(w) = rt.e2ee_with() {
                    rt.e2ee.start(super::e2ee::Start::Ask, w);
                }
                if let Some(rt) = the(cx) && rt.e2ee.joins_due() && let Some(w) = rt.e2ee_with() {
                    rt.e2ee.last_joins = Some(std::time::Instant::now());
                    super::e2ee::look_for_joins(w);
                }
                if beat && beats.is_multiple_of(300) && let Some(rt) = the(cx) { rt.refresh_account(true) }
                else if beat && beats.is_multiple_of(2) && let Some(rt) = the(cx) && rt.export.as_ref().is_some_and(|x| x.status == "running") { rt.refresh_account(true) }
            });
        }
    }).detach();
    cx.on_app_quit(|cx| { if let Some(rt) = the(cx) { rt.quit() } async {} }).detach();
}

fn apply(e: Event, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    match e {
        Event::Boot(token, device, cloudflare) => { rt.token = token; rt.cloudflare = cloudflare; rt.device = Some(device); if rt.token.is_some() { rt.recall_seen() } rt.reconcile(); rt.refresh_account(true) }
        Event::Folder(key, s) => {
            if rt.home.load().link(&key).is_none() && !matches!(s, SyncState::Attention(_)) { rt.states.remove(&key); return }
            let settled = !matches!(s, SyncState::Syncing { .. });
            let first = matches!(rt.states.get(&key), Some(SyncState::Syncing { phase: Phase::FirstUpload | Phase::FirstDownload, .. }));
            rt.states.insert(key.clone(), s);
            if settled && first { rt.refresh_account(true) }
            if matches!(rt.states.get(&key), Some(SyncState::Attention(Reason::Locked))) && rt.e2ee.on() { rt.refresh_account(true) }
            let synced = matches!(rt.states.get(&key), Some(SyncState::Synced { .. }));
            if settled { recount(&key, cx) }
            if synced { crate::mirror_settings::synced(&key, cx) }
        }
        Event::Expired => {
            let _ = rt.home.update(|c| c.expired = true);
            rt.stop_all();
        }
        Event::Account { token, usage, sign_ins, libraries, sessions, deleted, export } => rt.took_account(token.as_deref(), usage, sign_ins, libraries, sessions, deleted, export),
        Event::Space { base, token, space: s } => {
            if rt.home.base != base || rt.token.as_deref() != Some(token.as_str()) {
                return;
            }
            rt.usage = Some(s.usage);
            rt.deleted.retain(|d| s.deleted.iter().any(|x| x.id == d.library.id));
            let was = rt.space.take().unwrap_or_default();
            let reopen = was.open.as_ref().filter(|o| !o.unsupported && s.libraries.iter().any(|l| l.id == o.library && l.types.known)).map(|o| (o.library.clone(), o.list, o.kind, o.sort, o.all));
            let open = was.open.filter(|o| s.libraries.iter().any(|l| l.id == o.library));
            rt.space = Some(SpaceView { space: Some(s), busy: None, open, unused: was.unused });
            if let Some((lib, list, kind, sort, all)) = reopen { space_list(&lib, list, kind, sort, all, cx) }
        }
        Event::RemovedFromCloud { key, result } => {
            match result {
                Ok(()) => {
                    rt.stop(&key);
                    rt.states.insert(key, SyncState::Off);
                    rt.refresh_account(true);
                }
                Err(e) => {
                    let prev = rt.states.get(&key).cloned().unwrap_or(SyncState::Off);
                    rt.states.insert(key, local::folder_state(&prev, &Err(e)));
                    rt.reconcile();
                }
            }
        }
        Event::ExportLink(Ok(url)) => {
            let expected_prefix = format!("{}/v1/exports/", rt.home.base.trim_end_matches('/'));
            let safe_scheme = url.starts_with("https://")
                || (rt.home.base.starts_with("http://") && url.starts_with("http://"));
            let valid = safe_scheme && url.starts_with(&expected_prefix) && !url.chars().any(char::is_control);
            if !valid {
                toast(cx, crate::design::ToastTone::Error, crate::settings::tr("导出的下载链接无效，已拒绝打开", "Invalid export download link refused").into());
                return;
            }
            if crate::devtools::scripted() { eprintln!("devtools: open {url}") } else { cx.open_url(&url) }
            if let Some(rt) = the(cx) { rt.refresh_account(true) }
        }
        Event::ExportLink(Err(m)) | Event::Failed(m) => toast(cx, crate::design::ToastTone::Error, m),
        Event::Restored(lib) => if let Some(rt) = the(cx) {
            let keys: Vec<String> = rt.home.load().folders.iter().filter(|l| l.library == lib).map(|l| l.key.clone()).collect();
            for k in keys { rt.states.insert(k.clone(), SyncState::Syncing { phase: Phase::Checking, done: 0, total: 0, bytes: None }); rt.sync_now(Some(&k)) }
            rt.refresh_account(true);
        },
        Event::Revoked(r) => {
            if let Err(e) = r { runtime::log(&format!("cloud: sign a device out: {e}")) }
            rt.refresh_account(true)
        }
        Event::Linked(key, r) => {
            rt.linking.remove(&key);
            match r {
                Ok(link) => {
                    let name = link.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let said = match rt.libraries.iter().find(|l| l.id == link.library) {
                        Some(l) if link.merge => Some(crate::localized_format!("已接上云端的「{}」，两边的文件合到了一起", "Connected to “{}” in the cloud; the files on both sides are together now", l.name)),
                        None if rt.libraries.iter().any(|l| l.name == name) => Some(crate::localized_format!("云端已有另一个「{}」，这个文件夹作为「{}」上传", "The cloud has another “{}”, so this folder goes up as “{}”", name, local::fresh_name(&name, &rt.libraries))),
                        _ => None,
                    };
                    rt.reconcile(); rt.refresh_account(true);
                    if let Some(m) = said { toast(cx, crate::design::ToastTone::Success, m) }
                }
                Err(e) => { let s = local::folder_state(&SyncState::Off, &Err(e)); rt.states.insert(key, s); }
            }
        }
        Event::Flush(ack) => { flush_windows(true, cx); let _ = ack.send(()); }
        Event::Server(info) => { rt.server = Some(info); rt.remember_seen() }
        Event::Setup(Some(Setup::Token { china, .. })) => if let Some(Setup::Token { china: c, .. }) = &mut rt.setup { *c = china },
        Event::Setup(s) => rt.setup = s,
        Event::Connected(base, keep) => {
            rt.switch(&base);
            rt.setup = keep.and_then(|l| local::Connection::parse(&l)).map(|c| Setup::Keep { link: c.link(), app_link: c.app_link() });
            toast(cx, crate::design::ToastTone::Success, crate::localized_format!("已连接到 {}，现在可以打开文件夹的同步了。", "Connected to {}. You can turn sync on for your folders now.", local::host(&base).replace('_', ":")));
        }
        Event::E2ee(n) => {
            let with = rt.e2ee_with();
            let after = rt.e2ee.took(n, with);
            rt.remember_seen();
            if after.refresh { rt.refresh_account(true) }
            if after.sync { rt.sync_now(None) }
            if let Some(m) = after.toast { toast(cx, crate::design::ToastTone::Success, m) }
        }
    }
}

pub(super) fn toast(cx: &mut App, tone: crate::design::ToastTone, m: String) {
    static LAST: std::sync::Mutex<Option<(String, std::time::Instant)>> = std::sync::Mutex::new(None);
    if let Ok(mut last) = LAST.lock() {
        if last.as_ref().is_some_and(|(t, at)| *t == m && at.elapsed() < std::time::Duration::from_secs(60)) { return }
        *last = Some((m.clone(), std::time::Instant::now()));
    }
    if let Some(w) = cx.windows().into_iter().find(|w| w.downcast::<crate::app::Workspace>().is_some()) {
        crate::design::toast::show(w, crate::design::Toast::new(tone, m), cx);
    }
}

pub fn flush_windows(in_use: bool, cx: &mut App) {
    for h in cx.windows().into_iter().filter_map(|w| w.downcast::<crate::app::Workspace>()) {
        let _ = h.update(cx, |w, _, cx| if !w.store.file_task_busy() && !w.tree_writes_pending() { if in_use { w.flush_in_use(cx); } else { w.flush(cx); } });
    }
}

fn adopt_downloads(cx: &mut App) {
    let store = cx.global::<crate::shared_store::SharedStore>().clone();
    let Some(rt) = the(cx) else { return };
    let mut adopted = false;
    let home = rt.home.clone();
    let mut linked = vec![];
    rt.joining.retain(|(path, lib)| {
        let Some(key) = store.folder_of_path(path) else { return true };
        let link = Link { key: key.clone(), path: path.clone(), library: lib.clone(), merge: true, paused: false, apart: false };
        if let Err(e) = home.update(|c| { c.folders.retain(|x| x.key != key); c.former.remove(&key); c.folders.push(link) }) { runtime::log(&format!("cloud: {e}")); return true }
        linked.push(key);
        adopted = true;
        false
    });
    for key in linked { rt.states.insert(key, SyncState::Syncing { phase: Phase::FirstDownload, done: 0, total: 0, bytes: None }); }
    if adopted { rt.reconcile(); rt.refresh_account(true) }
}

pub fn rebuild(cx: &mut App) {
    if !cx.has_global::<crate::shared_store::SharedStore>() { return }
    let tops = cx.global::<crate::shared_store::SharedStore>().shown_tops();
    let conflicts = cx.global::<Cloud>().conflicts.clone();
    let (pair_seen, pairs) = cx.global::<Cloud>().pairs.clone();
    let Some(rt) = the(cx) else {
        let folders = tops.iter().map(|(key, name, _, _)| FolderSync {
            key: key.clone(),
            name: name.clone(),
            library: None,
            state: SyncState::Off,
            conflicts: conflicts.get(key).map_or(0, Vec::len),
        }).collect();
        let status = CloudStatus { folders, sync_off: true, ..Default::default() };
        if cx.global::<Cloud>().status != status { cx.update_global::<Cloud, _>(|c, _| c.status = status); }
        return;
    };
    let c = rt.home.load();
    let own = rt.home.self_hosted();
    let account = match &c.user {
        _ if !own => AccountState::SignedOut,
        Some(u) if c.expired => AccountState::Expired { email: u.email.clone() },
        Some(u) if rt.token.is_some() => AccountState::SignedIn { email: u.email.clone(), name: u.name.clone(), picture: u.picture.as_deref().map(|p| runtime::avatar_path(&rt.home, p)).filter(|p| p.exists()).map(|p| p.to_string_lossy().into_owned()) },
        _ => AccountState::SignedOut,
    };
    crate::profile::set_account(match &account { AccountState::SignedIn { name, picture, .. } => Some((name.clone(), picture.clone())), _ => None });
    let signed_in = matches!(account, AccountState::SignedIn { .. } | AccountState::Expired { .. });
    let off = signed_in && rt.off;
    let folders = tops.iter().map(|(key, name, path, _)| {
        let link = c.link(key).filter(|_| !off);
        let linking = link.is_none() && rt.linking.contains(key);
        let joining = link.is_none().then(|| rt.joining.iter().find(|(p, _)| p == path || (p.canonicalize().ok().is_some_and(|c| path.canonicalize().ok() == Some(c)))).map(|(_, l)| l.clone())).flatten();
        let state = match link {
            None if joining.is_some() => SyncState::Syncing { phase: Phase::FirstDownload, done: 0, total: 0, bytes: None },
            None if linking => rt.states.get(key).cloned().unwrap_or(SyncState::Syncing { phase: Phase::FirstUpload, done: 0, total: 0, bytes: None }),
            None => rt.states.get(key).filter(|s| matches!(s, SyncState::Attention(_))).cloned().unwrap_or_default(),
            Some(_) if c.expired => SyncState::Attention(Reason::SignIn),
            Some(_) if rt.is_paused(key) => match rt.states.get(key) { Some(s @ SyncState::Paused { .. }) => s.clone(), _ => SyncState::Paused { done: 0, total: 0 } },
            Some(_) => rt.states.get(key).cloned().unwrap_or(SyncState::Syncing { phase: Phase::Checking, done: 0, total: 0, bytes: None }),
        };
        FolderSync { key: key.clone(), name: name.clone(), library: link.map(|l| l.library.clone()).or(joining).or_else(|| linking.then(String::new)), state, conflicts: conflicts.get(key).map_or(0, Vec::len) }
    }).collect();
    let free: Vec<api::Library> = if signed_in && !off { rt.libraries.iter().filter(|l| !c.folders.iter().any(|x| x.library == l.id) && !rt.joining.iter().any(|(_, j)| *j == l.id)).cloned().collect() } else { vec![] };
    let unsynced: Vec<(String, PathBuf, String)> = tops.iter().filter(|(key, ..)| c.link(key).is_none() && !rt.linking.contains(key)).map(|(k, n, p, _)| (k.clone(), p.clone(), n.clone())).collect();
    let seen = format!("{:?}{:?}", unsynced.iter().map(|u| &u.0).collect::<Vec<_>>(), free.iter().map(|l| (&l.id, &l.head)).collect::<Vec<_>>());
    let paired: std::collections::BTreeMap<String, String> = pairs.into_iter().filter(|(k, l)| unsynced.iter().any(|u| &u.0 == k) && free.iter().any(|f| &f.id == l)).collect();
    let elsewhere = free.iter().filter(|l| !paired.values().any(|p| *p == l.id)).cloned().collect();
    let ask = (signed_in && seen != pair_seen && !unsynced.is_empty() && !free.is_empty()).then(|| (rt.home.clone(), rt.http.clone(), rt.token.clone()));
    let sign_in_error = None;
    let devices = if signed_in { rt.sessions.clone() } else { vec![] };
    let (deleted, export) = if signed_in { (rt.deleted.clone(), rt.export.clone()) } else { (vec![], None) };
    let (sign_ins, adding) = (vec![], None);
    let server = own.then(|| OwnServer { base: rt.home.base.clone(), info: rt.server.clone(), cloudflare: rt.cloudflare });
    let space = if signed_in { rt.space.clone() } else { None };
    let pending = conflicts.iter().filter(|(_, l)| !l.is_empty()).map(|(k, l)| (k.clone(), l.clone())).collect();
    let e2ee = if signed_in { rt.e2ee.status(&rt.libraries, &c.encrypted) } else { Default::default() };
    let known: Vec<String> = if server.is_some() && signed_in { vec![] } else { rt.known.iter().filter(|b| server.as_ref().is_none_or(|s| &s.base != *b)).cloned().collect() };
    let mut status = CloudStatus { pending, account, usage: if signed_in { rt.usage } else { None }, folders, elsewhere, paired, devices, sign_in_error, deleted, export, sign_ins, adding, server, setup: rt.setup.clone(), space, e2ee, known, sync_off: false };
    status.sync_off = match status.account {
        AccountState::SignedIn { .. } | AccountState::Expired { .. } => off,
        AccountState::SigningIn => false,
        AccountState::SignedOut => !rt.wanting && !super::ui::own::choosing(&status) && (!own || c.folders.is_empty()),
    };
    if cx.global::<Cloud>().status != status { cx.update_global::<Cloud, _>(|c, _| c.status = status); }
    if let Some((home, http, Some(token))) = ask {
        cx.update_global::<Cloud, _>(|c, _| c.pairs.0 = seen.clone());
        cx.spawn(async move |cx| {
            let found = cx.background_spawn(async move {
                let mut api = home.api(http, local::platform());
                api.token = Some(token);
                local::pair(&api, &unsynced, &free.iter().collect::<Vec<_>>())
            }).await;
            cx.update(|cx| {
                if cx.global::<Cloud>().pairs.0 != seen { return }
                cx.update_global::<Cloud, _>(|c, _| c.pairs.1 = found.into_iter().collect());
                rebuild(cx);
            });
        }).detach();
    }
}

fn changed(cx: &mut App) { rebuild(cx) }

pub fn set_sync(on: bool, cx: &mut App) {
    if on { ensure_started(cx) }
    let Some(rt) = the(cx) else { return };
    if !rt.home.self_hosted() || rt.token.is_none() {
        if on {
            if !rt.home.self_hosted() && let Some(b) = local::last_own(&rt.home.data).filter(|b| Home::for_base(b).token().is_some()) {
                return use_server(&b, cx);
            }
            rt.wanting = true;
            if rt.setup.is_none() { rt.setup = Some(Setup::Choose) }
        } else {
            if matches!(rt.setup, Some(Setup::Choose | Setup::Token { .. } | Setup::Address { .. } | Setup::Failed { .. })) { rt.setup = None }
            rt.wanting = false;
        }
        return changed(cx)
    }
    if let Err(e) = local::set_switch(&rt.home.data, on) { runtime::log(&format!("cloud: the sync switch: {e}")) }
    switched(on, cx)
}

fn switched(on: bool, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    rt.off = !on;
    runtime::log(&format!("cloud: sync switched {}", if on { "on" } else { "off" }));
    if on { rt.reconcile(); rt.refresh_account(true) } else { rt.stop_all(); rt.states.clear() }
    changed(cx)
}

pub fn sign_out(cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    rt.stop_all();
    rt.states.clear();
    rt.libraries.clear();
    rt.usage = None;
    rt.sign_ins.clear();
    rt.sessions.clear(); rt.deleted.clear(); rt.export = None;
    rt.e2ee.reset();
    rt.forget_seen();
    let _ = local::set_switch(&rt.home.data, true);
    (rt.off, rt.wanting) = (false, true);
    rt.token = None;
    let (home, http) = (rt.home.clone(), rt.http.clone());
    let _ = home.update(|c| { c.user = None; c.expired = false; c.folders.clear(); c.former.clear() });
    runtime::background("cloud-sign-out", move || {
        if let Err(e) = local::sign_out(&home, http, local::platform()) { runtime::log(&format!("cloud: sign out: {e}")) }
    });
    if rt.home.self_hosted() {
        let _ = local::select(&rt.home.data, None);
        rt.switch(&local::official_base());
    }
    rt.setup = Some(Setup::Choose);
    changed(cx)
}

pub fn e2ee(act: super::E2eeAct, cx: &mut App) {
    use super::E2eeAct as A;
    let Some(rt) = the(cx) else { return };
    let Some(w) = rt.e2ee_with() else { return };
    match act {
        A::Allow(id) => rt.e2ee.start(super::e2ee::Start::Allow(id), w),
        A::Answer(yes) => rt.e2ee.answer(yes),
        A::Cancel => rt.e2ee.cancel(),
        A::Retry => rt.e2ee.retry(w),
        A::Recover(words) => rt.e2ee.start(super::e2ee::Start::Recover(words), w),
        A::RecoverPassword(pw) => rt.e2ee.start(super::e2ee::Start::Password(pw), w),
        A::Remove(id) => super::e2ee::revoke(w, id),
        A::Ignore(id) => rt.e2ee.ignore(id),
        A::Dismiss => { let home = rt.home.clone(); rt.e2ee.dismiss(&home) }
    }
    changed(cx)
}

pub fn new_recovery_code(cx: &mut App) -> Task<Result<String, String>> {
    let Some(rt) = the(cx) else { return Task::ready(Err(String::new())) };
    let (home, http, token) = (rt.home.clone(), rt.http.clone(), rt.token.clone());
    cx.background_spawn(async move {
        let mut api = home.api(http, local::platform());
        api.token = token;
        home.new_recovery_code(&api).map_err(|e| { runtime::log(&format!("cloud: a new recovery code: {e}")); e.to_string() })
    })
}

pub fn set_recovery_password(password: Option<String>, cx: &mut App) -> Task<Result<(), String>> {
    let Some(w) = the(cx).and_then(|rt| rt.e2ee_with()) else { return Task::ready(Err(String::new())) };
    cx.background_spawn(async move {
        let api = w.api();
        w.home.set_recovery_password(&api, password.as_deref()).map_err(|e| { runtime::log(&format!("cloud: the recovery password: {e}")); e.to_string() })?;
        if let Some(l) = super::e2ee::look(&w.home, &api) { let _ = w.tx.send(runtime::Event::E2ee(super::e2ee::News::Look(l))); }
        Ok(())
    })
}

pub fn failed(m: String, cx: &mut App) { toast(cx, crate::design::ToastTone::Error, m) }

pub fn revoke_session(id: &str, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    rt.sessions.retain(|s| s.id != id);
    let (home, http, tx, id) = (rt.home.clone(), rt.http.clone(), rt.events.clone(), id.to_string());
    runtime::background("cloud-revoke", move || {
        let mut api = home.api(http, local::platform());
        api.token = Some(token);
        let _ = tx.send(Event::Revoked(api.revoke(Some(&id)).map(|_| ()).map_err(|e| e.to_string())));
    });
    changed(cx)
}

fn top_path(key: &str, cx: &App) -> Option<PathBuf> { cx.global::<crate::shared_store::SharedStore>().top_path(key) }

pub fn set_folder(key: &str, on: bool, join: Option<String>, cx: &mut App) {
    let path = top_path(key, cx);
    let Some(rt) = the(cx) else { return };
    if on {
        let (Some(path), Some(token)) = (path, rt.token.clone()) else { return };
        if rt.linking.contains(key) { return }
        if rt.home.other_sync(key) { rt.states.insert(key.into(), SyncState::Attention(Reason::OtherSync)); return changed(cx) }
        rt.states.insert(key.into(), SyncState::Syncing { phase: Phase::FirstUpload, done: 0, total: 0, bytes: None });
        rt.linking.insert(key.into());
        runtime::link(rt.home.clone(), rt.http.clone(), token, key.into(), path, join, rt.events.clone());
    } else {
        if rt.linking.contains(key) { return }
        rt.stop(key);
        let home = rt.home.clone();
        let _ = home.update(|c| { c.unlink(key); });
        let key = key.to_string();
        runtime::background("cloud-off", move || { let _ = local::turn_off(&home, &key); home.set_last_state(&key, &SyncState::Off); });
    }
    changed(cx)
}

pub fn separate(key: &str, cx: &mut App) {
    let path = top_path(key, cx);
    let Some(rt) = the(cx) else { return };
    let (Some(path), Some(token)) = (path, rt.token.clone()) else { return };
    if rt.linking.contains(key) || rt.home.load().link(key).is_none() { return }
    rt.stop(key);
    rt.states.insert(key.into(), SyncState::Syncing { phase: Phase::FirstUpload, done: 0, total: 0, bytes: None });
    rt.linking.insert(key.into());
    let (home, http, tx, key) = (rt.home.clone(), rt.http.clone(), rt.events.clone(), key.to_string());
    runtime::background("cloud-separate", move || {
        let _ = local::turn_off(&home, &key);
        let mut api = home.api(http, local::platform());
        api.token = Some(token);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Oh My Notes".into());
        let r = local::turn_on(&home, &api, &key, &path, &name, Some(""));
        let _ = tx.send(Event::Linked(key, r));
    });
    changed(cx)
}

pub fn sync_log(key: &str, cx: &App) -> String {
    if !cx.has_global::<Rt>() { return String::new() }
    let rt = &cx.global::<Rt>().0;
    let mut out = match &rt.server {
        Some(s) if rt.home.self_hosted() => format!("server: self-hosted {} ({}, {})\n", s.version, s.storage, s.region),
        _ => "server: self-hosted\n".to_string(),
    };
    match fdl_core::remote::engine::State::load(&rt.home.state_dir(key)) {
        Ok(st) => {
            out += &format!("commit: {}\nfiles: {}\nwriting: {}\nsending: {}\noffline since: {}\n", st.commit.as_deref().map_or("none", |c| &c[..c.len().min(12)]), st.files.len(), st.writing.len(), st.sending.len(), st.offline_since);
            for (p, m) in &st.missing { out += &format!("missing: {p} · {:?} · tries {} · at {}\n", m.why, m.tries, m.at) }
            for (p, n) in &st.strikes { out += &format!("failing: {p} · {n} rounds\n") }
        }
        Err(e) => out += &format!("state: {e}\n"),
    }
    out += "\nlog:\n";
    let home = dirs::home_dir().map(|h| h.display().to_string()).filter(|h| h.len() > 1);
    let log = std::fs::read_to_string(crate::logging::path()).unwrap_or_default();
    let lines: Vec<&str> = log.lines().filter(|l| l.contains("cloud") || l.contains("sync") || l.starts_with("PANIC") || l.contains("start Oh My Notes") || l.contains("start Oh My Note")).collect();
    for l in &lines[lines.len().saturating_sub(200)..] {
        out += &match &home { Some(h) => l.replace(h.as_str(), "~"), None => l.to_string() };
        out.push('\n');
    }
    out
}

pub fn sync_now(key: Option<&str>, cx: &mut App) { if let Some(rt) = the(cx) { rt.sync_now(key) } }
pub fn pause(key: &str, paused: bool, cx: &mut App) {
    if let Some(rt) = the(cx) {
        rt.pause(key, paused);
        if paused && let Some(SyncState::Syncing { done, total, .. }) = rt.states.get(key).cloned() { rt.states.insert(key.into(), SyncState::Paused { done, total }); }
    }
    changed(cx)
}
pub fn saved(file: &Path, cx: &mut App) { if let Some(rt) = the(cx) { rt.saved(file) } }
pub fn watched(file: &Path, cx: &mut App) -> bool { the(cx).is_some_and(|rt| rt.watched(file)) }
pub fn focused(cx: &mut App) {
    if !cx.has_global::<Rt>() && cloud_configured(&Home::new()) { ensure_started(cx) }
    if let Some(rt) = the(cx) && rt.token.is_some() && local::switched_off(&rt.home.data) != rt.off { switched(!rt.off, cx) }
    if let Some(rt) = the(cx) && !rt.off {
        rt.pull_on_focus();
        rt.refresh_account(false);
        if rt.e2ee.joins_focus_due() && let Some(w) = rt.e2ee_with() {
            rt.e2ee.last_joins = Some(std::time::Instant::now());
            super::e2ee::look_for_joins(w);
        }
    }
}

pub fn check_joins(cx: &mut App) {
    if let Some(rt) = the(cx) && rt.e2ee.joins_focus_due() && let Some(w) = rt.e2ee_with() {
        rt.e2ee.last_joins = Some(std::time::Instant::now());
        super::e2ee::look_for_joins(w);
    }
}

pub fn download(library: &str, into: PathBuf, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    if rt.token.is_none() || rt.joining.iter().any(|(_, l)| l == library) || rt.home.load().folders.iter().any(|l| l.library == library) { return }
    if let Err(e) = std::fs::create_dir_all(&into) { runtime::log(&format!("cloud: {}: {e}", into.display())); return }
    rt.joining.push((into.clone(), library.into()));
    cx.defer(move |cx| if let Some(h) = cx.windows().into_iter().find_map(|w| w.downcast::<crate::app::Workspace>()) {
        let _ = h.update(cx, |w, window, cx| w.add_download_folder(&into, window, cx));
    });
    adopt_downloads(cx);
    changed(cx)
}

pub fn remove_from_cloud(key: &str, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(link) = rt.home.load().link(key).cloned() else { return };
    let Some(token) = rt.token.clone() else { return };
    let (home, http, tx) = (rt.home.clone(), rt.http.clone(), rt.events.clone());
    runtime::background("cloud-remove", move || {
        let mut api = home.api(http, local::platform());
        api.token = Some(token);
        match api.remove(&link.library) {
            Ok(()) => {
                let _ = local::turn_off(&home, &link.key);
                let _ = home.update(|c| { c.former.remove(&link.key); });
                home.set_last_state(&link.key, &SyncState::Off);
                let _ = tx.send(Event::RemovedFromCloud { key: link.key.clone(), result: Ok(()) });
            }
            Err(e) => {
                let _ = tx.send(Event::RemovedFromCloud { key: link.key.clone(), result: Err(e) });
            }
        }
    });
    changed(cx)
}

pub fn load_space(cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    if rt.space.is_none() { rt.space = Some(SpaceView::default()) }
    let (base, tok) = (rt.home.base.clone(), token.clone());
    runtime::account_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-space", move |api| {
        Ok(Some(Event::Space { base, token: tok, space: api.space()? }))
    });
    changed(cx)
}

pub fn clear_history(library: &str, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let id = library.to_string();
    rt.space.get_or_insert_default().busy = Some(id.clone());
    runtime::space_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-clear-history", move |api| api.clear_history(&id));
    changed(cx)
}

pub fn clear_space(library: &str, what: api::ClearHistory, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let id = library.to_string();
    rt.space.get_or_insert_default().busy = Some(id.clone());
    runtime::space_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-clear-history", move |api| api.clear(&id, &what));
    changed(cx)
}

pub const FIRST_ROWS: u64 = 8;
pub const PAGE_ROWS: u64 = 50;

pub fn space_list(library: &str, list: api::SpaceList, kind: Option<api::SpaceType>, sort: api::SpaceSort, all: bool, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let v = rt.space.get_or_insert_default();
    let same = v.open.as_ref().is_some_and(|o| o.library == library && o.list == list && o.kind == kind && o.sort == sort);
    let offset = if same && all && v.open.as_ref().is_some_and(|o| o.all) { v.open.as_ref().map_or(0, |o| o.items.len() as u64) } else { 0 };
    let limit = if all { PAGE_ROWS } else { FIRST_ROWS };
    let root = rt.home.load().folders.iter().find(|l| l.library == library).map(|l| l.path.clone());
    let keep = if same && offset > 0 { v.open.take() } else { None };
    v.open = Some(SpaceOpen { library: library.into(), list, kind, sort, all, loading: true, root: root.as_ref().map(|p| p.display().to_string()), ..keep.unwrap_or_default() });
    let (home, http, lib, which) = (rt.home.clone(), rt.http.clone(), library.to_string(), library.to_string());
    changed(cx);
    cx.spawn(async move |cx| {
        let got = cx.background_spawn(async move {
            let mut api = home.api(http, local::platform());
            api.token = Some(token);
            let page = api.space_files(&lib, list, kind, sort, offset, limit)?;
            let (users, here) = match &root {
                Some(r) => {
                    let paths: Vec<String> = page.items.iter().map(|i| i.path.clone()).collect();
                    let here = paths.iter().filter(|p| r.join(p).is_file()).cloned().collect::<std::collections::BTreeSet<_>>();
                    let users = if list == api::SpaceList::History { Default::default() } else { fdl_core::asset_users::asset_users(r, &paths) };
                    (users, here)
                }
                None => Default::default(),
            };
            Ok::<_, Error>((page, users, here))
        }).await;
        cx.update(|cx| {
            let Some(rt) = the(cx) else { return };
            let Some(o) = rt.space.as_mut().and_then(|v| v.open.as_mut()).filter(|o| o.library == which && o.list == list && o.kind == kind && o.sort == sort) else { return };
            match got {
                Ok((page, users, here)) => {
                    if offset == 0 { o.items.clear(); o.users.clear(); o.here.clear(); }
                    o.items.extend(page.items);
                    o.total = page.total;
                    o.users.extend(users);
                    o.here.extend(here);
                    o.loading = false;
                }
                Err(e) if api::unsupported(&e) => { o.loading = false; o.unsupported = true; crate::logging::write(&format!("cloud: space list: {e}")); }
                Err(e) => { o.loading = false; crate::logging::write(&format!("cloud: space list: {e}")); toast(cx, crate::design::ToastTone::Error, super::ui::error_text(&e)); }
            }
            changed(cx);
        });
    }).detach();
}

pub fn close_space_list(cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    if let Some(v) = rt.space.as_mut() { v.open = None }
    changed(cx)
}

pub fn note_unused(library: &str, key: &str, files: Vec<(String, u64)>, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let v = rt.space.get_or_insert_default();
    if files.is_empty() { v.unused.remove(library); } else { v.unused.insert(library.into(), (key.into(), files)); }
    changed(cx)
}

pub fn remove_library(library: &str, cx: &mut App) {
    let Some(guard) = acquire_in_flight(format!("remove:{library}"), cx) else { return };
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let id = library.to_string();
    rt.libraries.retain(|l| l.id != id);
    rt.space.get_or_insert_default().busy = Some(id.clone());
    runtime::space_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-remove", move |api| {
        let _guard = guard;
        api.remove(&id)?;
        api.space()
    });
    rt.refresh_account(true);
    changed(cx)
}

pub fn restore_file(library: &str, path: &str, cx: &mut App) -> Task<anyhow::Result<()>> {
    let key = the(cx).and_then(|rt| rt.home.load().folders.iter().find(|l| l.library == library).map(|l| (l.key.clone(), l.path.clone())));
    let Some((key, root)) = key else { return Task::ready(Err(anyhow::anyhow!("this folder isn't on this device"))) };
    let versions = history(&key, path, cx);
    let (path, k) = (path.to_string(), key.clone());
    cx.spawn(async move |cx| {
        let v = versions.await?;
        let last = v.into_iter().find(|v| v.sha.is_some()).ok_or_else(|| anyhow::anyhow!("no version of {path} is kept"))?;
        let bytes = cx.update(|cx| version_at(&k, &last.commit, &path, cx)).await?;
        let to = root.join(&path);
        if fdl_core::lock::lock_flag(&to) { anyhow::bail!("{path} is locked") }
        if to.exists() { anyhow::bail!("{path} is there already") }
        if let Some(d) = to.parent() { std::fs::create_dir_all(d)? }
        fdl_core::remote::write_atomic(&to, &bytes)?;
        cx.update(|cx| sync_now(Some(&k), cx));
        Ok(())
    })
}

pub fn purge_library(library: &str, cx: &mut App) {
    let Some(guard) = acquire_in_flight(format!("purge:{library}"), cx) else { return };
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let id = library.to_string();
    rt.deleted.retain(|d| d.library.id != id);
    rt.space.get_or_insert_default().busy = Some(id.clone());
    runtime::space_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-purge", move |api| {
        let _guard = guard;
        api.purge(&id)
    });
    changed(cx)
}

pub fn restore(library: &str, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let id = library.to_string();
    rt.deleted.retain(|d| d.library.id != id);
    runtime::account_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-restore", move |api| { api.undelete(&id)?; Ok(Some(Event::Restored(id))) });
    changed(cx)
}

pub fn start_export(history: bool, cx: &mut App) {
    let Some(guard) = acquire_in_flight("export", cx) else { return };
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let tx = rt.events.clone();
    runtime::account_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-export", move |api| {
        let _guard = guard;
        let x = api.start_export(history)?;
        let _ = tx.send(Event::Account { token: None, usage: None, sign_ins: None, libraries: None, sessions: None, deleted: None, export: Some(Some(x)) });
        Ok(None)
    });
    changed(cx)
}

pub fn download_export(id: &str, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    let id = id.to_string();
    runtime::account_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-export-link", move |api| {
        let x = api.export(&id)?;
        Ok(Some(Event::ExportLink(x.url.ok_or_else(|| crate::settings::tr("这份导出已经过期，请重新导出。", "This export has expired; make a new one.").to_string()))))
    });
}

pub fn moved(key: &str, path: &Path, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let path = path.to_path_buf();
    let Some(library) = rt.home.update(|c| c.link_mut(key).map(|l| { l.path = path.clone(); l.library.clone() })).ok().flatten() else { return };
    rt.stop(key);
    rt.reconcile();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(token) = rt.token.clone() && !name.is_empty() && rt.libraries.iter().find(|l| l.id == library).is_none_or(|l| l.name != name) {
        let home = rt.home.clone();
        runtime::account_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-rename", move |api| { local::rename_library(&home, api, &library, &name)?; Ok(None) });
        rt.refresh_account(true);
    }
    changed(cx)
}

#[derive(Default)]
struct Twins(std::collections::HashSet<String>);
impl Global for Twins {}

fn twins(cx: &mut App) {
    let store = cx.global::<crate::shared_store::SharedStore>().clone();
    let Some(rt) = the(cx) else { return };
    if rt.token.is_none() { return }
    let c = rt.home.load();
    let names: std::collections::HashMap<String, String> = rt.libraries.iter().map(|l| (l.id.clone(), l.name.clone())).collect();
    let synced: Vec<Link> = c.folders.iter().filter(|l| matches!(rt.states.get(&l.key), Some(SyncState::Synced { .. }))).cloned().collect();
    let seen = &mut cx.default_global::<Twins>().0;
    let pairs = super::twins::pairs(&c.folders, &synced, &names, seen);
    for (link, base, other) in pairs {
        let (cloud, o, store) = (link.path.clone(), other.clone(), store.clone());
        let task = cx.background_spawn(async move { super::twins::compare(&o, &cloud) });
        cx.spawn(async move |cx| {
            let twin = task.await;
            cx.update(|cx| merge_twin(&link, &base, &other, twin, &store, cx));
        }).detach();
    }
}

fn merge_twin(link: &Link, base: &str, other: &Path, twin: super::twins::Twin, store: &crate::shared_store::SharedStore, cx: &mut App) {
    use super::twins::{Twin, set_told, told};
    let differs = match twin {
        Twin::Same => {
            runtime::log(&format!("cloud: {} holds nothing {} lacks; put away for the cloud's to take its name", other.display(), link.path.display()));
            if let Some(rt) = the(cx) { rt.stop(&link.key) }
            let other_key = store.folder_of_path(other);
            match crate::guides::put_away(other) {
                Ok(()) => {
                    if let Some(k) = &other_key { let _ = store.remove_folder(k); }
                    let Some(h) = cx.windows().into_iter().find_map(|w| w.downcast::<crate::app::Workspace>()) else { if let Some(rt) = the(cx) { rt.reconcile() } return };
                    let (key, name) = (link.key.clone(), base.to_string());
                    let _ = h.update(cx, |w, window, cx| { w.tops_changed(cx); w.rename_folder_top(&key, &name, window, cx) });
                    if let Some(rt) = the(cx) { rt.reconcile() }
                    return
                }
                Err(e) => {
                    runtime::log(&format!("cloud: {}: {e}", other.display()));
                    if let Some(rt) = the(cx) { rt.reconcile() }
                    return
                }
            }
        }
        Twin::Differs(d) => d,
    };
    runtime::log(&format!("cloud: {} and {} both kept: {} differ ({})", other.display(), link.path.display(), differs.len(), differs.iter().take(5).cloned().collect::<Vec<_>>().join(", ")));
    if told(other, &link.path, &differs) { return }
    set_told(other, &link.path, &differs);
    let cloud_name = link.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let first = differs.first().cloned().unwrap_or_default();
    let title = crate::localized_format!("「{}」和「{}」都保留了", "Kept both “{}” and “{}”", base, cloud_name);
    let what = if differs.len() == 1 { crate::localized_format!("（{}）", " ({})", first) } else { crate::localized_format!("（{} 等，共 {} 项）", " ({} among {} items)", first, differs.len()) };
    let body = crate::localized_format!(
        "「{}」是云端的，在各设备间同步；「{}」只在这台设备上，里面有云端没有的内容{}。需要的内容可以挪进「{}」，再把「{}」移除。",
        "“{}” is the cloud’s, synced across your devices; “{}” is only on this device and holds things the cloud’s doesn’t{}. Move what you need into “{}”, then remove “{}”.",
        cloud_name, base, what, cloud_name, base);
    if let Some(w) = cx.windows().into_iter().find(|w| w.downcast::<crate::app::Workspace>().is_some()) {
        crate::design::toast::show(w, crate::design::Toast::new(crate::design::ToastTone::Info, title).description(body).close_button(), cx);
    }
}

pub fn merge_first(key: &str, cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let _ = rt.home.update(|c| if let Some(l) = c.link_mut(key) { l.merge = true });
    rt.states.insert(key.into(), SyncState::Syncing { phase: Phase::Checking, done: 0, total: 0, bytes: None });
    rt.sync_now(Some(key));
    changed(cx)
}

fn recount(key: &str, cx: &mut App) {
    let list = top_path(key, cx).map(|root| conflict::pending(&Home::new().data, key, &root)).unwrap_or_default();
    let c = cx.global_mut::<Cloud>();
    if list.is_empty() { c.conflicts.remove(key); } else { c.conflicts.insert(key.into(), list); }
    let tops = cx.global::<crate::shared_store::SharedStore>().shown_tops();
    let files = cx.global::<Cloud>().conflicts.iter().flat_map(|(k, l)| { let root = tops.iter().find(|t| &t.0 == k).map(|t| t.2.clone()); l.iter().filter_map(move |p| root.as_ref().map(|r| r.join(&p.path))) }).collect();
    cx.global_mut::<Cloud>().conflicted = files;
}

pub fn conflicts(key: &str, path: &str) -> Vec<(PathBuf, Conflict)> { conflict::load(&Home::new().data, key, path) }

fn record_key(record: &Path) -> Option<String> { record.parent()?.parent()?.parent()?.file_name()?.to_str().map(str::to_string) }

pub fn resolve(record: &Path, keep: Keep, cx: &mut App) -> anyhow::Result<()> {
    let key = record_key(record).ok_or_else(|| anyhow::anyhow!("not a conflict record: {}", record.display()))?;
    let root = top_path(&key, cx).ok_or_else(|| anyhow::anyhow!("folder {key} isn't open"))?;
    let pick = match keep { Keep::Mine => Pick::Mine, Keep::Theirs => Pick::Theirs, Keep::Both => Pick::Both };
    flush_windows(false, cx);
    conflict::settle(&root, record, pick)?;
    recount(&key, cx);
    if let Some(rt) = the(cx) { rt.sync_now(Some(&key)) }
    changed(cx);
    Ok(())
}

fn run_for(key: &str, cx: &mut App) -> anyhow::Result<(runtime::Ctx, String)> {
    let rt = the(cx).ok_or_else(|| anyhow::anyhow!("cloud sync isn't running"))?;
    let ctx = rt.ctx().ok_or_else(|| anyhow::anyhow!("not signed in"))?;
    let lib = rt.home.load().link(key).map(|l| l.library.clone()).ok_or_else(|| anyhow::anyhow!("this folder doesn't sync"))?;
    Ok((ctx, lib))
}

pub fn history(key: &str, path: &str, cx: &mut App) -> Task<anyhow::Result<Vec<FileVersion>>> {
    let r = run_for(key, cx);
    let path = path.to_string();
    cx.background_spawn(async move {
        let (ctx, lib) = r?;
        let mut api = ctx.home.api(ctx.http.clone(), local::platform());
        api.token = Some(ctx.token.clone());
        if ctx.home.is_encrypted(&lib) {
            let src = fdl_core::remote::cloud::history::CloudHistory::new(&ctx.run(), api, &lib, None)?;
            return fdl_core::history_ops::Past::versions(&src, &path).map_err(|e| anyhow::anyhow!("{e}"))
        }
        api.history(&lib, &path).map_err(|e| anyhow::anyhow!("{e}"))
    })
}

pub fn version(key: &str, sha: &str, cx: &mut App) -> Task<anyhow::Result<Vec<u8>>> {
    let r = run_for(key, cx);
    let sha = sha.to_string();
    cx.background_spawn(async move {
        let (ctx, lib) = r?;
        ctx_remote(&ctx, &lib).blob(&sha).map_err(|e| anyhow::anyhow!("{e}"))
    })
}

fn version_at(key: &str, commit: &str, path: &str, cx: &mut App) -> Task<anyhow::Result<Vec<u8>>> {
    let r = run_for(key, cx);
    let (commit, path) = (commit.to_string(), path.to_string());
    cx.background_spawn(async move {
        let (ctx, lib) = r?;
        let remote = ctx_remote(&ctx, &lib);
        let (_, it) = remote.files(&commit).map_err(|e| anyhow::anyhow!("{e}"))?.into_iter().find(|(p, _)| *p == path).ok_or_else(|| anyhow::anyhow!("{path} isn't in that version"))?;
        remote.blob(&it.sha).map_err(|e: Error| anyhow::anyhow!("{e}"))
    })
}

pub fn folder_history(key: &str, root: PathBuf, cx: &mut App) -> Task<anyhow::Result<fdl_core::history_ops::Hist>> {
    let r = run_for(key, cx);
    cx.background_spawn(async move {
        let (ctx, lib) = r?;
        let mut api = ctx.home.api(ctx.http.clone(), local::platform());
        api.token = Some(ctx.token.clone());
        let src = fdl_core::remote::cloud::history::CloudHistory::new(&ctx.run(), api, &lib, Some(root.clone()))?;
        fdl_core::history_ops::Hist::open(Box::new(src), root)
    })
}

pub fn mirror_place(cx: &mut App) -> Option<fdl_core::mirror::Place> {
    let rt = the(cx)?;
    rt.ctx().map(|c| fdl_core::mirror::place_in(&c.home.dir(), c.home.keychain()))
}

pub fn synced_commit(key: &str, cx: &mut App) -> Option<String> {
    let rt = the(cx)?;
    fdl_core::remote::engine::State::load(&rt.home.state_dir(key)).ok()?.commit
}

pub fn mirror_push(key: &str, root: PathBuf, force: bool, cx: &mut App) -> Task<anyhow::Result<fdl_core::mirror::Report>> {
    let r = run_for(key, cx);
    let key = key.to_string();
    cx.background_spawn(async move {
        let (ctx, lib) = r?;
        let place = fdl_core::mirror::place_in(&ctx.home.dir(), ctx.home.keychain());
        let m = place.get(&key).ok_or_else(|| anyhow::anyhow!("no mirror"))?;
        let mut api = ctx.home.api(ctx.http.clone(), local::platform());
        api.token = Some(ctx.token.clone());
        let src = fdl_core::remote::cloud::history::CloudHistory::new(&ctx.run(), api, &lib, Some(root))?;
        let http = local::http_for(&m.url, None);
        place.run(&key, &src, &*http, force)
    })
}

fn ctx_remote(ctx: &runtime::Ctx, lib: &str) -> fdl_core::remote::cloud::OhMyNotesCloud {
    let s = fdl_core::remote::cloud::Session { base: ctx.home.base.clone(), token: ctx.token.clone(), device_id: ctx.device.id.clone(), device_name: ctx.device.name.clone(), app: local::app_header(local::platform()) };
    fdl_core::remote::cloud::OhMyNotesCloud::new(ctx.http.clone(), s, lib).with_cache(ctx.home.objects(&ctx.user))
}

fn setup(s: Option<Setup>, cx: &mut App) {
    if s.is_some() { ensure_started(cx) }
    if let Some(rt) = the(cx) { rt.setup = s }
    changed(cx)
}

fn setup_failed(m: impl Into<String>) -> Event { Event::Setup(Some(Setup::Failed { message: m.into() })) }

pub fn connect(text: &str, cx: &mut App) {
    let Some(c) = local::Connection::parse(text) else {
        if let Some(base) = local::Connection::address_only(text) {
            let cloudflare = Home::for_base(&base).cloudflare_token().is_some();
            return setup(Some(Setup::Address { base, cloudflare }), cx);
        }
        return setup(Some(Setup::Failed { message: super::ui::own::not_a_link().into() }), cx);
    };
    ensure_started(cx);
    let Some(guard) = acquire_in_flight("setup", cx) else { return };
    let Some(rt) = the(cx) else { return };
    let (http, tx) = (rt.http_to(&c.base), rt.events.clone());
    rt.setup = Some(Setup::Connecting);
    runtime::background("cloud-connect", move || {
        let _guard = guard;
        let home = Home::for_base(&c.base);
        let r = local::connect_in(&home, http, &c, local::platform()).and_then(|_| local::select(&home.data, Some(&c.base)));
        let _ = tx.send(match r { Ok(()) => Event::Connected(c.base.clone(), None), Err(e) => setup_failed(connect_error(&e, &c.base)) });
    });
    changed(cx)
}

fn connect_error(e: &Error, base: &str) -> String {
    match e {
        Error::Auth(_) => crate::settings::tr("密钥或配对码不对：可能已经更换了密钥，或者配对码用过、过期了。在已连接的设备上点「添加设备」拿一个新的。", "The key or code didn’t work: the key may have been replaced, or the code used or expired. Get a new one with Add Device on a connected device.").into(),
        Error::Offline(m) => super::ui::page::own_unreachable_text(&super::ui::own::host(base), m),
        e => e.to_string(),
    }
}

pub fn deploy(token: &str, domain: Option<String>, cx: &mut App) {
    use fdl_core::remote::cloud::deploy::{self, Options, Step};
    let token = token.trim().to_string();
    if token.is_empty() { return }
    ensure_started(cx);
    let Some(guard) = acquire_in_flight("setup", cx) else { return };
    let Some(rt) = the(cx) else { return };
    let (http, tx) = (rt.http_to(deploy::API), rt.events.clone());
    let proxy_http = rt.http.clone();
    rt.setup = Some(Setup::Deploying { step: 0, of: Step::ALL.len() });
    let version = env!("CARGO_PKG_VERSION").to_string();
    runtime::background("cloud-deploy", move || {
        let _guard = guard;
        let mut o = Options::new(&version);
        o.domain = domain.filter(|d| !d.trim().is_empty());
        let step_tx = tx.clone();
        let step = move |s: Step| { let i = Step::ALL.iter().position(|x| *x == s).unwrap_or(0); let _ = step_tx.send(Event::Setup(Some(Setup::Deploying { step: i, of: Step::ALL.len() }))); };
        let d = match deploy::deploy(&*http, &token, &o, &step) { Ok(d) => d, Err(e) => { runtime::log(&format!("cloud: deploy: {e}")); let _ = tx.send(setup_failed(e.to_string())); return } };
        let home = Home::for_base(&d.connection.base);
        let r = local::connect_in(&home, proxy_http, &d.connection, local::platform()).and_then(|_| local::select(&home.data, Some(&d.connection.base)));
        if let Err(e) = home.set_cloudflare_token(&token) { runtime::log(&format!("cloud: keep the Cloudflare token: {e}")) }
        let _ = home.update(|c| c.worker = Some(d.name.clone()));
        let _ = tx.send(match r { Ok(()) => Event::Connected(d.connection.base.clone(), Some(d.connection.link())), Err(e) => setup_failed(crate::localized_format!("{}\n服务器已经部署好了，稍后可以在「连接已有的服务器」里用这个链接连接（别给别人）：{}", "{}\nThe server is up; connect to it later under Connect to a server you have, with this link (keep it to yourself): {}", connect_error(&e, &d.connection.base), d.connection.link())) });
    });
    changed(cx)
}

pub fn recover(token: Option<&str>, base: &str, cx: &mut App) {
    use fdl_core::remote::cloud::deploy;
    let base = base.trim_end_matches('/').to_string();
    let home = Home::for_base(&base);
    let Some(token) = token.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).or_else(|| home.cloudflare_token()) else { return await_token(Some(base), cx) };
    ensure_started(cx);
    let Some(guard) = acquire_in_flight("setup", cx) else { return };
    let Some(rt) = the(cx) else { return };
    let (http, own, tx) = (rt.http_to(deploy::API), rt.http_to(&base), rt.events.clone());
    rt.setup = Some(Setup::Connecting);
    runtime::background("cloud-recover", move || {
        let _guard = guard;
        let c = match deploy::recover(&*http, &token, &base) { Ok(c) => c, Err(e) => { runtime::log(&format!("cloud: recover {base}: {e}")); let _ = tx.send(setup_failed(recover_error(&e))); return } };
        if let Err(e) = home.set_cloudflare_token(&token) { runtime::log(&format!("cloud: keep the Cloudflare token: {e}")) }
        let r = local::connect_in(&home, own, &c, local::platform()).and_then(|_| local::select(&home.data, Some(&c.base)));
        let _ = tx.send(match r { Ok(()) => Event::Connected(c.base.clone(), Some(c.link())), Err(e) => setup_failed(crate::localized_format!("{}\n新的钥匙已经生成，稍后可以用这条链接连接（别给别人）：{}", "{}\nThe new key is made; connect later with this link (keep it to yourself): {}", connect_error(&e, &c.base), c.link())) });
    });
    changed(cx)
}

fn recover_error(e: &Error) -> String {
    match e {
        Error::Auth(_) => crate::settings::tr("Cloudflare 没有接受这个令牌。点「重新打开 Cloudflare」再做一个。", "Cloudflare didn’t accept that token. Choose Open Cloudflare Again and make another.").into(),
        Error::NotFound(_) => crate::settings::tr("在这个令牌能访问的 Cloudflare 账号里，没找到这个地址的服务器。登录部署这台服务器的那个 Cloudflare 账号，再做一个令牌。", "No server at this address in the Cloudflare account this token reaches. Sign in to the Cloudflare account you deployed it with, and make another token.").into(),
        e => e.to_string(),
    }
}

pub fn pair_device(cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    runtime::account_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-pair", move |api| {
        let p = api.pair_code()?;
        let app_link = local::Connection::parse(&p.link).map(|c| c.app_link()).unwrap_or_else(|| p.link.clone());
        Ok(Some(Event::Setup(Some(Setup::Link { link: p.link, app_link, expires: Some(p.expires), key: false }))))
    });
}

pub fn rotate_key(cx: &mut App) {
    let Some(rt) = the(cx) else { return };
    let Some(token) = rt.token.clone() else { return };
    runtime::account_action(rt.home.clone(), rt.http.clone(), token, rt.events.clone(), "cloud-rotate-key", move |api| {
        let k = api.rotate_key()?;
        let app_link = local::Connection::parse(&k.link).map(|c| c.app_link()).unwrap_or_else(|| k.link.clone());
        Ok(Some(Event::Setup(Some(Setup::Link { link: k.link, app_link, expires: None, key: true }))))
    });
}

pub fn upgrade_server(cx: &mut App) {
    use fdl_core::remote::cloud::deploy;
    let Some(rt) = the(cx) else { return };
    let home = rt.home.clone();
    let Some(token) = home.cloudflare_token() else { return toast(cx, crate::design::ToastTone::Error, crate::settings::tr("这台电脑没有保存 Cloudflare 令牌。在部署它的电脑上升级，或者用命令行 omn sync upgrade-server。", "This computer has no Cloudflare token saved. Upgrade from the computer that deployed it, or with omn sync upgrade-server.").into()) };
    let Some(name) = deploy::worker_name(&home.base).or_else(|| home.load().worker.clone()) else { return };
    let (http, own, tx) = (rt.http_to(deploy::API), rt.http.clone(), rt.events.clone());
    runtime::background("cloud-upgrade", move || {
        match deploy::upgrade(&*http, &token, None, &name, env!("CARGO_PKG_VERSION")) {
            Ok(()) => {
                for _ in 0..20 {
                    if let Ok(s) = home.api(own.clone(), local::platform()).status() && let Some(info) = s.server && info.version == env!("CARGO_PKG_VERSION") { let _ = tx.send(Event::Server(info)); return }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            Err(e) => { let _ = tx.send(Event::Failed(e.to_string())); }
        }
    });
}

pub fn use_server(base: &str, cx: &mut App) {
    ensure_started(cx);
    let Some(rt) = the(cx) else { return };
    if let Err(e) = local::select(&rt.home.data, Some(base)) { return toast(cx, crate::design::ToastTone::Error, e.to_string()) }
    rt.switch(base);
    rt.setup = None;
    changed(cx)
}

pub fn reconnect(base: &str, cx: &mut App) {
    ensure_started(cx);
    let home = Home::for_base(base);
    if home.token().is_some() { return use_server(base, cx) }
    let cloudflare = home.cloudflare_token().is_some();
    setup(Some(Setup::Address { base: base.to_string(), cloudflare }), cx)
}

pub fn use_own(cx: &mut App) {
    ensure_started(cx);
    let Some(rt) = the(cx) else { return };
    if rt.home.self_hosted() { return }
    match local::last_own(&rt.home.data).filter(|b| Home::for_base(b).token().is_some()) {
        Some(b) => use_server(&b, cx),
        None => setup(Some(Setup::Choose), cx),
    }
}

pub fn await_token(recover: Option<String>, cx: &mut App) {
    ensure_started(cx);
    let Some(rt) = the(cx) else { return };
    let (http, tx) = (rt.http_to("https://www.cloudflare.com"), rt.events.clone());
    let finding = recover.is_some();
    rt.setup = Some(Setup::Token { china: false, recover });
    if finding {
        let url = fdl_core::remote::cloud::deploy::token_page();
        if crate::devtools::scripted() { eprintln!("devtools: open {url}") } else { cx.open_url(&url) }
        super::ui::own::watch(cx);
        return changed(cx);
    }
    runtime::background("cloud-country", move || {
        if fdl_core::remote::cloud::deploy::country_here(&*http).as_deref() == Some("CN") { let _ = tx.send(Event::Setup(Some(Setup::Token { china: true, recover: None }))); }
    });
    changed(cx)
}

pub fn offer(link: String, cx: &mut App) { setup(Some(Setup::Offer { link }), cx) }

pub fn dismiss_setup(cx: &mut App) { setup(None, cx) }

#[cfg(test)]
mod tests {
    use super::{cloud_configured, should_poll_tick};
    use fdl_core::remote::cloud::api::User;
    use fdl_core::remote::cloud::local::{self, Home, Link};
    use std::path::PathBuf;

    #[test]
    fn local_only_home_skips_cloud_startup_until_configured() {
        let dir = fdl_core::vfs::TestDir::new("omn-cloud-lazy");
        std::fs::create_dir_all(&dir).unwrap();
        let home = Home::at(&dir, local::DEFAULT_API);
        assert!(!cloud_configured(&home));

        let own = Home::at(&dir, "https://sync.selfhosted.example");
        assert!(cloud_configured(&own));

        let mut cfg = home.load();
        cfg.user = Some(User { id: "u1".into(), email: "a@b.c".into(), name: "A".into(), picture: None, plan: "free".into() });
        home.save(&cfg).unwrap();
        assert!(!cloud_configured(&home));

        cfg.user = None;
        cfg.folders.push(Link { key: "k".into(), path: PathBuf::from("/tmp/f"), library: "lib".into(), merge: false, paused: false, apart: false });
        home.save(&cfg).unwrap();
        assert!(!cloud_configured(&home));

        cfg.folders.clear();
        home.save(&cfg).unwrap();
        assert!(!cloud_configured(&home));

        local::select(&dir, Some("https://sync.selfhosted.example")).unwrap();
        local::select(&dir, None).unwrap();
        assert!(cloud_configured(&home));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn desktop_poller_skips_idle_ticks_between_periodic_intervals() {
        assert!(!should_poll_tick(false, 1));
        assert!(!should_poll_tick(false, 9));
        assert!(should_poll_tick(false, 10));
        assert!(should_poll_tick(true, 1));
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    #[test]
    fn event_relay_wakes_immediately_on_event_and_on_beat_when_idle() {
        use std::time::{Duration, Instant};
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let (sem, out) = super::spawn_event_relay(rx, Duration::from_millis(200));
        let start = Instant::now();
        tx.send(42).unwrap();
        let wake_deadline = start + Duration::from_millis(150);
        loop {
            if let Some(g) = sem.try_acquire() { g.forget(); break }
            assert!(Instant::now() < wake_deadline, "semaphore permit not signaled on event");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(out.try_recv(), Ok(42), "event must be queued before permit wakes consumer");
        assert!(start.elapsed() < Duration::from_millis(150));
        let idle_start = Instant::now();
        let deadline = idle_start + Duration::from_secs(2);
        loop {
            if let Some(g) = sem.try_acquire() { g.forget(); break }
            assert!(Instant::now() < deadline, "beat never signaled");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(idle_start.elapsed() >= Duration::from_millis(150), "beat fired too early: {:?}", idle_start.elapsed());
        drop(tx);
    }

    #[test]
    fn in_flight_guard_blocks_double_trigger_and_releases_on_drop() {
        let inflight = super::InFlight::default();
        let g1 = inflight.try_acquire("setup").expect("first acquire");
        assert!(inflight.try_acquire("setup").is_none());
        let g2 = inflight.try_acquire("export").expect("distinct key");
        drop(g1);
        assert!(inflight.try_acquire("setup").is_some());
        drop(g2);
    }
}
