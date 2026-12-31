use fdl_core::remote::cloud::api::{self, DeletedLibrary, Export, Library, Usage};
use fdl_core::remote::cloud::live;
use fdl_core::remote::cloud::local::{self, Device, Done, Home, Link, Run};
use fdl_core::remote::cloud::status::{Phase, SyncState};
use fdl_core::remote::engine;
use fdl_core::remote::{Error, Http};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const IDLE_WAIT: Duration = if cfg!(test) { Duration::from_millis(250) } else { Duration::from_millis(1500) };
const MOST: Duration = Duration::from_secs(30);
const FULL_SCAN: Duration = Duration::from_secs(3600);
const POLL: Duration = Duration::from_secs(60);
const LIVE_MAX_BACKOFF: Duration = Duration::from_secs(300);
const PING: Duration = Duration::from_secs(45);
const FOCUS_PULL: Duration = Duration::from_secs(30);
const OWN_WRITE: Duration = Duration::from_secs(5);
const EDITING: Duration = Duration::from_secs(300);
const WARM: Duration = Duration::from_secs(30);
static NAMES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (String, String)>>> = std::sync::LazyLock::new(Default::default);
pub const QUIT_WAIT: Duration = Duration::from_secs(5);

pub enum Event {
    Boot(Option<String>, Device, bool),
    Folder(String, SyncState),
    Expired,
    Account { token: Option<String>, usage: Option<Usage>, sign_ins: Option<Vec<api::SignInMethod>>, libraries: Option<Vec<Library>>, sessions: Option<Vec<api::Session>>, deleted: Option<Vec<DeletedLibrary>>, export: Option<Option<Export>> },
    Revoked(Result<(), String>),
    Space { base: String, token: String, space: api::Space },
    RemovedFromCloud { key: String, result: Result<(), Error> },
    ExportLink(Result<String, String>),
    Restored(String),
    Failed(String),
    Linked(String, Result<Link, Error>),
    Flush(Sender<()>),
    Server(api::ServerInfo),
    Setup(Option<fdl_core::remote::cloud::status::Setup>),
    Connected(String, Option<String>),
    E2ee(super::e2ee::News),
}

enum Cmd { Dirty(Vec<String>), Saved(Vec<String>), Pull, Now, Pause(bool), Stop }

struct Worker {
    tx: Sender<Cmd>,
    stop: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    others: Arc<AtomicBool>,
    path: PathBuf,
    _watcher: Option<notify::RecommendedWatcher>,
}

impl Drop for Worker {
    fn drop(&mut self) { self.stop.store(true, Ordering::SeqCst); let _ = self.tx.send(Cmd::Stop); }
}

#[derive(Clone)]
pub struct Ctx {
    pub home: Home,
    pub http: Arc<dyn Http + Send + Sync>,
    pub token: String,
    pub user: String,
    pub device: Device,
    pub events: Sender<Event>,
}

impl Ctx {
    pub fn run(&self) -> Run<'_> {
        Run { home: &self.home, http: self.http.clone(), token: self.token.clone(), user: self.user.clone(), device: self.device.clone(), stop: None, app: local::app_header(local::platform()) }
    }
}

pub struct Runtime {
    pub home: Home,
    pub http: Arc<dyn Http + Send + Sync>,
    pub events: Sender<Event>,
    pub token: Option<String>,
    pub device: Option<Device>,
    workers: HashMap<String, Worker>,
    pub states: HashMap<String, SyncState>,
    pub usage: Option<Usage>,
    pub libraries: Vec<Library>,
    pub sessions: Vec<api::Session>,
    pub deleted: Vec<DeletedLibrary>,
    pub export: Option<Export>,
    pub space: Option<fdl_core::remote::cloud::status::SpaceView>,
    pub sign_ins: Vec<api::SignInMethod>,
    pub joining: Vec<(PathBuf, String)>,
    pub linking: std::collections::HashSet<String>,
    last_account: Option<Instant>,
    account_retry: Option<(Instant, u32)>,
    account_busy: Arc<AtomicBool>,
    last_focus_pull: Option<Instant>,
    pub server: Option<api::ServerInfo>,
    pub setup: Option<fdl_core::remote::cloud::status::Setup>,
    pub known: Vec<String>,
    pub cloudflare: bool,
    pub e2ee: super::e2ee::State,
    pub off: bool,
    pub wanting: bool,
}

impl Runtime {
    pub fn start() -> (Runtime, Receiver<Event>) {
        let home = Home::new();
        let (mut rt, rx) = Runtime::with(home.clone(), http_for(&home.base, None));
        rt.known = local::known_servers(&home.data);
        rt.off = local::switched_off(&home.data);
        if home.self_hosted() { boot(home, rt.events.clone()); }
        (rt, rx)
    }

    fn with(home: Home, http: Arc<dyn Http + Send + Sync>) -> (Runtime, Receiver<Event>) {
        let (tx, rx) = channel();
        let rt = Runtime {
            http, home, events: tx, token: None, device: None, workers: HashMap::new(), states: HashMap::new(),
            usage: None, libraries: vec![], sessions: vec![], deleted: vec![], export: None, space: None, sign_ins: vec![], joining: vec![], linking: Default::default(), last_account: None, account_retry: None, account_busy: Default::default(), last_focus_pull: None, e2ee: Default::default(), off: false, wanting: false,
            server: None, setup: None, known: vec![], cloudflare: false,
        };
        (rt, rx)
    }

    pub fn switch(&mut self, base: &str) {
        self.stop_all();
        self.home = Home::for_base(base);
        self.http = http_for(base, None);
        (self.token, self.device, self.usage, self.export, self.last_account, self.server) = (None, None, None, None, None, None);
        self.account_retry = None;
        self.e2ee = Default::default();
        self.known = local::known_servers(&self.home.data);
        self.cloudflare = false;
        self.states.clear(); self.libraries.clear(); self.sessions.clear(); self.deleted.clear(); self.sign_ins.clear(); self.joining.clear(); self.linking.clear();
        if self.home.self_hosted() { boot(self.home.clone(), self.events.clone()); }
    }

    pub fn http_to(&self, base: &str) -> Arc<dyn Http + Send + Sync> { http_for(base, None) }

    pub fn e2ee_with(&self) -> Option<super::e2ee::With> {
        Some(super::e2ee::With { home: self.home.clone(), http: self.http.clone(), token: self.token.clone()?, device: self.device.clone()?, tx: self.events.clone() })
    }

    pub fn ctx(&self) -> Option<Ctx> {
        let c = self.home.load();
        if c.expired { return None }
        Some(Ctx { home: self.home.clone(), http: self.http.clone(), token: self.token.clone()?, user: c.user?.id, device: self.device.clone()?, events: self.events.clone() })
    }

    pub fn reconcile(&mut self) {
        if self.off || !self.home.self_hosted() { self.workers.clear(); return }
        let links = self.home.load().folders;
        self.workers.retain(|k, _| links.iter().any(|l| &l.key == k));
        let Some(ctx) = self.ctx() else { self.workers.clear(); return };
        for l in links {
            if self.workers.contains_key(&l.key) { continue }
            self.states.entry(l.key.clone()).or_insert_with(|| SyncState::Syncing { phase: Phase::Checking, done: 0, total: 0, bytes: None });
            self.workers.insert(l.key.clone(), Worker::start(ctx.clone(), l));
        }
    }

    pub fn stop_all(&mut self) { self.workers.clear() }
    pub fn stop(&mut self, key: &str) { self.workers.remove(key); self.states.remove(key); }

    fn send(&self, key: Option<&str>, cmd: impl Fn() -> Cmd) {
        for (k, w) in &self.workers { if key.is_none_or(|x| x == k) { let _ = w.tx.send(cmd()); } }
    }
    pub fn sync_now(&self, key: Option<&str>) { self.send(key, || Cmd::Now) }

    fn holding(&self, file: &Path) -> Option<(&Worker, String)> {
        self.workers.values().filter_map(|w| Some((w, file.strip_prefix(&w.path).ok()?.to_string_lossy().replace('\\', "/")))).find(|(_, rel)| !rel.is_empty() && engine::synced(rel))
    }
    pub fn saved(&self, file: &Path) {
        if let Some((w, rel)) = self.holding(file) && !w.paused.load(Ordering::SeqCst) { let _ = w.tx.send(Cmd::Saved(vec![rel])); }
    }
    pub fn watched(&self, file: &Path) -> bool { self.holding(file).is_some_and(|(w, _)| w.others.load(Ordering::SeqCst) && !w.paused.load(Ordering::SeqCst)) }
    pub fn pull_all(&self) { self.send(None, || Cmd::Pull) }
    pub fn pull_on_focus(&mut self) {
        if self.last_focus_pull.is_some_and(|t| t.elapsed() < FOCUS_PULL) { return }
        self.last_focus_pull = Some(Instant::now());
        self.pull_all();
    }
    pub fn pause(&self, key: &str, paused: bool) {
        if let Some(w) = self.workers.get(key) { w.paused.store(paused, Ordering::SeqCst) }
        self.send(Some(key), || Cmd::Pause(paused))
    }

    pub fn refresh_account(&mut self, force: bool) {
        if !force && self.last_account.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) { return }
        if self.off || !self.home.self_hosted() { return }
        let Some(token) = self.token.clone() else { return };
        self.last_account = Some(Instant::now());
        let (home, http, tx) = (self.home.clone(), self.http.clone(), self.events.clone());
        background_once(&self.account_busy, "cloud-account", move || {
            let mut api = home.api(http, local::platform());
            api.token = Some(token.clone());
            let me = api.me();
            if matches!(me, Err(Error::Auth(_))) { let _ = tx.send(Event::Expired); return }
            if matches!(me, Err(Error::Offline(_))) {
                net_failed();
                let _ = tx.send(Event::Account { token: Some(token), usage: None, sign_ins: None, libraries: None, sessions: None, deleted: None, export: None });
                return
            }
            net_ok();
            if let Some(url) = home.load().user.and_then(|u| u.picture) { fetch_avatar(&home, &*api.http, &url) }
            if let Some(l) = super::e2ee::look(&home, &api) { let _ = tx.send(Event::E2ee(super::e2ee::News::Look(l))); }
            let (usage, sign_ins) = me.ok().map(|m| (m.usage, m.sign_ins)).unzip();
            if home.self_hosted() && let Some(info) = api.status().ok().and_then(|s| s.server) { let _ = tx.send(Event::Server(info)); }
            let mut libraries = api.libraries().map_err(|e| log(&format!("cloud: the account's folders: {e}"))).ok();
            if let Some(libs) = &mut libraries { home.open_names(&api, libs, &mut NAMES.lock().unwrap_or_else(|e| e.into_inner())) }
            let _ = tx.send(Event::Account { token: api.token.clone(), usage, sign_ins, libraries, sessions: api.sessions().ok(), deleted: api.deleted().ok(), export: api.exports().ok().map(|e| e.into_iter().next()) });
        });
    }

    pub fn took_account(&mut self, token: Option<&str>, usage: Option<Usage>, sign_ins: Option<Vec<api::SignInMethod>>, libraries: Option<Vec<Library>>, sessions: Option<Vec<api::Session>>, deleted: Option<Vec<DeletedLibrary>>, export: Option<Option<Export>>) {
        if token.is_some_and(|t| self.token.as_deref() != Some(t)) { return }
        if token.is_some() {
            self.account_retry = match (&libraries, self.account_retry) {
                (Some(_), _) => None,
                (None, n) => {
                    let n = n.map_or(0, |(_, n)| n + 1);
                    let wait = if usage.is_none() { net_backoff(n + 1) } else { ACCOUNT_RETRY[(n as usize).min(ACCOUNT_RETRY.len() - 1)] };
                    Some((Instant::now() + wait, n))
                }
            };
        }
        if usage.is_some() && self.home.load().expired {
            log("cloud: the session works after all: no longer marked run out");
            let _ = self.home.update(|c| c.expired = false);
            self.reconcile();
        }
        if usage.is_some() { self.usage = usage }
        if let Some(s) = sign_ins { self.sign_ins = s }
        if let Some(s) = sessions { self.sessions = s }
        if let Some(l) = libraries { self.libraries = l }
        if let Some(d) = deleted { self.deleted = d }
        if let Some(x) = export { self.export = x }
        if token.is_some() { self.remember_seen() }
    }

    pub fn remember_seen(&self) {
        let Some(user) = self.home.load().user.map(|u| u.id) else { return };
        let seen = Seen { user, usage: self.usage, libraries: self.libraries.clone(), sessions: self.sessions.clone(), deleted: self.deleted.clone(), export: self.export.clone(),
            sign_ins: self.sign_ins.clone(), server: self.server.clone(), e2ee: self.e2ee.seen() };
        if let Ok(b) = serde_json::to_vec(&seen) { let p = seen_file(&self.home); let tmp = p.with_extension("json.tmp"); if std::fs::write(&tmp, &b).is_ok() { let _ = std::fs::rename(&tmp, &p); } }
    }

    pub fn recall_seen(&mut self) {
        let Some(user) = self.home.load().user.map(|u| u.id) else { return };
        let Some(seen) = std::fs::read(seen_file(&self.home)).ok().and_then(|b| serde_json::from_slice::<Seen>(&b).ok()).filter(|s| s.user == user) else { return };
        if self.usage.is_none() { self.usage = seen.usage }
        if self.libraries.is_empty() { self.libraries = seen.libraries }
        if self.sessions.is_empty() { self.sessions = seen.sessions }
        if self.deleted.is_empty() { self.deleted = seen.deleted }
        if self.export.is_none() { self.export = seen.export }
        if self.sign_ins.is_empty() { self.sign_ins = seen.sign_ins }
        if self.server.is_none() { self.server = seen.server }
        if let Some(e) = seen.e2ee { self.e2ee.recall(e) }
    }

    pub fn forget_seen(&self) { let _ = std::fs::remove_file(seen_file(&self.home)); }

    pub fn retry_account(&mut self) {
        if self.token.is_some() && self.account_retry.is_some_and(|(at, _)| Instant::now() >= at) { self.refresh_account(true) }
    }

    pub fn quit(&mut self) {
        let busy: Vec<Arc<AtomicBool>> = self.workers.values().map(|w| w.busy.clone()).collect();
        for w in self.workers.values() { w.stop.store(true, Ordering::SeqCst); let _ = w.tx.send(Cmd::Stop); }
        let until = Instant::now() + if crate::update::restarting() { Duration::ZERO } else { QUIT_WAIT };
        while busy.iter().any(|b| b.load(Ordering::SeqCst)) && Instant::now() < until { std::thread::sleep(Duration::from_millis(50)) }
        self.workers.clear();
    }

    pub fn is_paused(&self, key: &str) -> bool { self.workers.get(key).is_some_and(|w| w.paused.load(Ordering::SeqCst)) }
}

fn boot(home: Home, tx: Sender<Event>) {
    std::thread::Builder::new().name("cloud-boot".into()).spawn(move || {
        let t = Instant::now();
        let mut waits = [2u64, 5, 10, 20, 30, 60, 60, 120].into_iter();
        let token = loop {
            match home.read_token() {
                Ok(t) => break t,
                Err(e) => match waits.next() {
                    Some(s) => { log(&format!("cloud: the keychain isn't readable yet ({e}); again in {s} s")); std::thread::sleep(Duration::from_secs(s)) }
                    None => { log(&format!("cloud: the keychain still isn't readable ({e})")); break None }
                },
            }
        };
        if t.elapsed() > Duration::from_secs(1) { log(&format!("cloud: reading the session took {:.1} s", t.elapsed().as_secs_f32())) }
        let cloudflare = home.self_hosted() && home.cloudflare_token().is_some();
        match home.device() { Ok(d) => { let _ = tx.send(Event::Boot(token, d, cloudflare)); } Err(e) => log(&format!("cloud: no device id: {e}")) }
    }).ok();
}

const ACCOUNT_RETRY: [Duration; 5] = if cfg!(test) {
    [Duration::from_millis(40), Duration::from_millis(80), Duration::from_millis(150), Duration::from_millis(250), Duration::from_millis(400)]
} else {
    [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30), Duration::from_secs(60)]
};

pub fn background(name: &str, f: impl FnOnce() + Send + 'static) { let _ = std::thread::Builder::new().name(name.into()).spawn(f); }

pub fn background_once(busy: &Arc<AtomicBool>, name: &str, f: impl FnOnce() + Send + 'static) {
    if busy.swap(true, Ordering::SeqCst) { return }
    struct Done(Arc<AtomicBool>);
    impl Drop for Done { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst) } }
    let done = Done(busy.clone());
    let spawned = std::thread::Builder::new().name(name.into()).spawn(move || { let _done = done; f() });
    if spawned.is_err() { busy.store(false, Ordering::SeqCst) }
}

static NET: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));

pub fn net_backoff(n: u32) -> Duration { Duration::from_secs((5u64 << n.saturating_sub(1).min(6)).min(300)) }

pub fn net_failed() {
    let mut n = NET.lock().unwrap_or_else(|e| e.into_inner());
    n.0 = n.0.saturating_add(1);
    n.1 = Some(Instant::now() + net_backoff(n.0));
}

pub fn net_ok() { *NET.lock().unwrap_or_else(|e| e.into_inner()) = (0, None) }

pub fn net_waiting() -> bool { NET.lock().unwrap_or_else(|e| e.into_inner()).1.is_some_and(|t| Instant::now() < t) }

pub fn log(s: &str) { crate::logging::write(s) }

fn seen_file(home: &Home) -> PathBuf { home.data.join("cloud").join(format!("seen-{}.json", local::host(&home.base))) }

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Seen {
    user: String,
    #[serde(default)] usage: Option<Usage>,
    #[serde(default)] libraries: Vec<Library>,
    #[serde(default)] sessions: Vec<api::Session>,
    #[serde(default)] deleted: Vec<DeletedLibrary>,
    #[serde(default)] export: Option<Export>,
    #[serde(default)] sign_ins: Vec<api::SignInMethod>,
    #[serde(default)] server: Option<api::ServerInfo>,
    #[serde(default)] e2ee: Option<super::e2ee::Seen>,
}

impl Worker {
    fn start(ctx: Ctx, link: Link) -> Worker {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let busy = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(link.paused));
        let others = Arc::new(AtomicBool::new(false));
        let path = link.path.clone();
        let watcher = watch(&link.path, tx.clone());
        if watcher.is_none() { log(&format!("cloud: can't watch {}; syncing on the clock", link.path.display())) }
        {
            let (ctx, lib, tx, stop, others) = (ctx.clone(), link.library.clone(), tx.clone(), stop.clone(), others.clone());
            background("cloud-live", move || live_loop(&ctx, &lib, &tx, &stop, &others));
        }
        {
            let (busy, paused, stop) = (busy.clone(), paused.clone(), stop.clone());
            background("cloud-sync", move || sync_loop(ctx, link, rx, busy, paused, stop));
        }
        Worker { tx, stop, busy, paused, others, path, _watcher: watcher }
    }
}

fn watch(root: &Path, tx: Sender<Cmd>) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let base = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let plain = root.to_path_buf();
    let mut w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
        let paths = match r {
            Ok(e) if e.need_rescan() => vec![],
            Ok(e) if matches!(e.kind, notify::EventKind::Access(k) if k != notify::event::AccessKind::Close(notify::event::AccessMode::Write)) => return,
            Ok(e) => {
                let rel: Vec<String> = e.paths.iter().filter_map(|p| p.strip_prefix(&base).or_else(|_| p.strip_prefix(&plain)).ok()).map(|p| p.to_string_lossy().replace('\\', "/")).filter(|p| !p.is_empty() && engine::synced(p)).collect();
                if rel.is_empty() { return }
                rel
            }
            Err(_) => vec![],
        };
        let _ = tx.send(Cmd::Dirty(paths));
    }).ok()?;
    w.watch(root, notify::RecursiveMode::Recursive).ok()?;
    Some(w)
}

fn live_loop(ctx: &Ctx, library: &str, tx: &Sender<Cmd>, stop: &AtomicBool, others: &AtomicBool) {
    let mut backoff = Duration::from_secs(1);
    let app = local::app_header(local::platform());
    let mut polled = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        match live::connect(&ctx.home.base, &ctx.token, &app, library) {
            Ok(mut feed) => {
                backoff = Duration::from_secs(1);
                let mut pinged = Instant::now();
                loop {
                    if stop.load(Ordering::SeqCst) { feed.close(); return }
                    match feed.read() {
                        Ok(Some(fdl_core::remote::cloud::api::Live::Head { .. })) => { let _ = tx.send(Cmd::Pull); }
                        Ok(Some(fdl_core::remote::cloud::api::Live::Peers { devices })) => others.store(devices > 0, Ordering::SeqCst),
                        Ok(_) => {}
                        Err(_) => break,
                    }
                    if pinged.elapsed() > PING { if feed.ping().is_err() { break } pinged = Instant::now() }
                }
            }
            Err(Error::Auth(_) | Error::NotFound(_) | Error::Upgrade) => return,
            Err(_) => {}
        }
        others.store(false, Ordering::SeqCst);
        let until = Instant::now() + backoff;
        while Instant::now() < until && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(250));
            if polled.elapsed() >= POLL { if !net_waiting() { let _ = tx.send(Cmd::Pull); } polled = Instant::now() }
        }
        backoff = (backoff * 2).min(LIVE_MAX_BACKOFF);
    }
}

fn flush(events: &Sender<Event>) {
    let (tx, rx) = channel();
    if events.send(Event::Flush(tx)).is_ok() { let _ = rx.recv_timeout(Duration::from_secs(2)); }
}

fn sync_loop(ctx: Ctx, link: Link, rx: Receiver<Cmd>, busy: Arc<AtomicBool>, paused: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    let key = link.key.clone();
    let report = |s: SyncState| { let _ = ctx.events.send(Event::Folder(key.clone(), s)); };
    let mut due = !paused.load(Ordering::SeqCst);
    let (mut first_change, mut last_change): (Option<Instant>, Option<Instant>) = (None, None);
    let mut retry: Option<Instant> = None;
    let mut failures = 0u32;
    let mut blocked = false;
    let mut down = false;
    let mut scanned = Instant::now();
    let mut state = ctx.home.last_state(&key).unwrap_or_default();
    let mut own: HashMap<String, (Instant, Option<(std::time::SystemTime, u64)>)> = HashMap::new();
    let stamp = |p: &str| std::fs::metadata(link.path.join(p)).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
    let mut saved_now = false;
    let (mut last_saved, mut warmed): (Option<Instant>, Instant) = (None, Instant::now());
    if paused.load(Ordering::SeqCst) { report(match state { SyncState::Paused { .. } => state.clone(), _ => SyncState::Paused { done: 0, total: 0 } }) }
    loop {
        if stop.load(Ordering::SeqCst) { return }
        let now = Instant::now();
        let editing = last_saved.is_some_and(|t| t.elapsed() < EDITING) && !paused.load(Ordering::SeqCst);
        let mut wake = [Some(scanned + FULL_SCAN), retry, last_change.map(|t| t + IDLE_WAIT), first_change.map(|t| t + MOST), editing.then_some(warmed + WARM)].into_iter().flatten().min().unwrap_or(now + FULL_SCAN);
        if due || saved_now { wake = now }
        match rx.recv_timeout(wake.saturating_duration_since(now)) {
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Cmd::Dirty(paths)) => {
                own.retain(|_, (t, _)| t.elapsed() < OWN_WRITE);
                if !paths.is_empty() && paths.iter().all(|p| own.get(p).is_some_and(|(_, s)| *s == stamp(p))) { continue }
                let t = Instant::now();
                first_change.get_or_insert(t);
                last_change = Some(t);
            }
            Ok(Cmd::Saved(paths)) => {
                let t = Instant::now();
                own.retain(|_, (w, _)| w.elapsed() < OWN_WRITE);
                for p in paths { let st = stamp(&p); own.insert(p, (t, st)); }
                first_change.get_or_insert(t);
                last_change = Some(t);
                (saved_now, last_saved) = (true, Some(t));
            }
            Ok(Cmd::Pull) => due = true,
            Ok(Cmd::Now) => { due = true; blocked = false; failures = 0 }
            Ok(Cmd::Pause(p)) => {
                paused.store(p, Ordering::SeqCst);
                let _ = ctx.home.update(|c| if let Some(l) = c.link_mut(&key) { l.paused = p });
                if p { if let SyncState::Syncing { done, total, .. } = state { state = SyncState::Paused { done, total }; report(state.clone()) } } else { due = true }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if stop.load(Ordering::SeqCst) { return }
        let now = Instant::now();
        let settled = last_change.is_some_and(|t| now >= t + IDLE_WAIT) || first_change.is_some_and(|t| now >= t + MOST);
        let go = due || saved_now || settled || retry.is_some_and(|t| now >= t) || now >= scanned + FULL_SCAN;
        if !go && editing && now >= warmed + WARM && !blocked && !down {
            let _ = ctx.http.send(fdl_core::remote::Request { method: "GET".into(), url: format!("{}/v1/status", ctx.home.base), headers: vec![], body: None });
            warmed = Instant::now();
            continue
        }
        if !go || paused.load(Ordering::SeqCst) || (blocked && !due) { continue }
        let changed = first_change.is_some();
        let edit = changed && !due;
        (due, saved_now, first_change, last_change, retry) = (false, false, None, None, None);
        scanned = now;
        flush(&ctx.events);
        busy.store(true, Ordering::SeqCst);
        if changed { report(SyncState::Syncing { phase: Phase::Uploading, done: 0, total: 0, bytes: None }) }
        let link = ctx.home.load().link(&key).cloned().unwrap_or_else(|| link.clone());
        let last = Mutex::new(Instant::now() - Duration::from_secs(1));
        let progress = |p: Phase, done: u64, total: u64, bytes: Option<(u64, u64)>| {
            if total == 0 || !matches!(p, Phase::FirstUpload | Phase::FirstDownload) || paused.load(Ordering::SeqCst) { return }
            let mut l = last.lock().unwrap();
            if l.elapsed() < Duration::from_millis(100) && done < total { return }
            *l = Instant::now();
            report(SyncState::Syncing { phase: p, done, total, bytes });
        };
        let sync = if edit { local::sync_edit } else { local::sync_folder };
        let mut r = sync(&Run { stop: Some(paused.clone()), ..ctx.run() }, &link, &|| paused.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst), &progress);
        if matches!(r, Ok((Done::Synced, _))) && !paused.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) && local::migration_due(&ctx.home, &ctx.run().api(), &link) {
            let name = link.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let m = local::encrypt_folder(&Run { stop: Some(paused.clone()), ..ctx.run() }, &link, &name, &|done, total| report(SyncState::Syncing { phase: Phase::Encrypting, done, total, bytes: None }));
            if let Err(e) = m {
                log(&format!("cloud: {} not encrypted yet: {e}", link.path.display()));
                retry = Some(Instant::now() + Duration::from_secs(600));
                r = Err(e);
            }
        }
        busy.store(false, Ordering::SeqCst);
        warmed = Instant::now();
        if let Ok((_, o)) = &r {
            let t = Instant::now();
            for p in o.downloaded.iter().chain(&o.merged).chain(o.conflicts.iter().map(|c| &c.0)) { own.insert(p.clone(), (t, stamp(p))); }
        }
        if let Ok((Done::Paused { .. }, _)) = &r { if stop.load(Ordering::SeqCst) { return } paused.store(true, Ordering::SeqCst); let _ = ctx.home.update(|c| if let Some(l) = c.link_mut(&key) { l.paused = true }); }
        if let Ok((_, o)) = &r && (!o.downloaded.is_empty() || !o.uploaded.is_empty() || !o.missing.is_empty() || !o.conflicts.is_empty()) {
            log(&format!("cloud: {} synced: {} down, {} up, {} merged, {} conflicts, {} not downloaded", link.path.display(), o.downloaded.len(), o.uploaded.len(), o.merged.len(), o.conflicts.len(), o.missing.len()));
            for (p, w) in &o.missing { log(&format!("cloud: {} not downloaded: {p} ({w:?})", link.path.display())) }
        }
        down = matches!(r, Err(Error::Offline(_)));
        if down { net_failed() } else if r.is_ok() { net_ok() }
        match &r {
            Ok(_) => { failures = 0; blocked = false }
            Err(e) => {
                failures += 1;
                if matches!(e, Error::Auth(_)) { let _ = ctx.events.send(Event::Expired); }
                match local::retry_at(e, failures) {
                    Some(at) => {
                        let wait = Duration::from_millis(at.saturating_sub(fdl_core::remote::cloud::now()));
                        retry = Some(Instant::now() + if cfg!(test) { wait.min(Duration::from_millis(250)) } else { wait });
                    }
                    None => blocked = true,
                }
                log(&format!("cloud: {} didn't sync: {e}", link.path.display()));
            }
        }
        let next = local::folder_state(&state, &r);
        let next = match (&r, &next) { (Err(Error::Other(_)), _) if failures < 3 => state.clone(), _ => next };
        state = next;
        ctx.home.set_last_state(&key, &state);
        report(state.clone());
    }
}

fn http_for(base: &str, proxy: Option<&str>) -> Arc<dyn Http + Send + Sync> {
    local::http_for(base, proxy)
}

pub fn account_action(home: Home, http: Arc<dyn Http + Send + Sync>, token: String, tx: Sender<Event>, name: &'static str, f: impl FnOnce(&local::Api) -> Result<Option<Event>, Error> + Send + 'static) {
    background(name, move || {
        let mut api = home.api(http, local::platform());
        api.token = Some(token);
        match f(&api) {
            Ok(Some(e)) => { let _ = tx.send(e); }
            Ok(None) => {}
            Err(e) => { log(&format!("cloud: {name}: {e}")); let _ = tx.send(Event::Failed(super::ui::error_text(&e))); }
        }
    });
}

pub fn space_action(home: Home, http: Arc<dyn Http + Send + Sync>, token: String, tx: Sender<Event>, name: &'static str, f: impl FnOnce(&local::Api) -> Result<api::Space, Error> + Send + 'static) {
    background(name, move || {
        let base = home.base.clone();
        let mut api = home.api(http, local::platform());
        api.token = Some(token.clone());
        match f(&api) {
            Ok(space) => { let _ = tx.send(Event::Space { base: base.clone(), token: token.clone(), space }); }
            Err(e) => {
                log(&format!("cloud: {name}: {e}"));
                let _ = tx.send(Event::Failed(super::ui::error_text(&e)));
                if let Ok(space) = api.space() { let _ = tx.send(Event::Space { base, token, space }); }
                return
            }
        }
        for wait in [4, 15, 45] {
            std::thread::sleep(Duration::from_secs(wait));
            if let Ok(space) = api.space() { let _ = tx.send(Event::Space { base: base.clone(), token: token.clone(), space }); }
        }
    });
}

pub fn avatar_path(home: &Home, url: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    home.data.join("cloud-avatar").join(format!("{:016x}", h.finish()))
}

fn fetch_avatar(home: &Home, http: &(dyn Http + Send + Sync), url: &str) {
    let path = avatar_path(home, url);
    if path.exists() || !url.starts_with("https://") { return }
    let req = fdl_core::remote::Request { method: "GET".into(), url: url.into(), headers: vec![], body: None };
    match http.send(req) {
        Ok(r) if r.status == 200 && !r.body.is_empty() => {
            if let Some(dir) = path.parent() { let _ = std::fs::remove_dir_all(dir); let _ = std::fs::create_dir_all(dir); }
            let tmp = path.with_extension("part");
            if std::fs::write(&tmp, &r.body).is_ok() { let _ = std::fs::rename(&tmp, &path); }
        }
        Ok(r) => log(&format!("cloud: avatar: HTTP {}", r.status)),
        Err(e) => log(&format!("cloud: avatar: {e}")),
    }
}

pub fn link(home: Home, http: Arc<dyn Http + Send + Sync>, token: String, key: String, path: PathBuf, join: Option<String>, tx: Sender<Event>) {
    background("cloud-link", move || {
        let mut api = home.api(http, local::platform());
        api.token = Some(token);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Oh My Notes".into());
        let r = local::turn_on(&home, &api, &key, &path, &name, join.as_deref());
        let _ = tx.send(Event::Linked(key, r));
    });
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
