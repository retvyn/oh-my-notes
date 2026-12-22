use super::runtime::{Event, background, log};
use fdl_core::remote::cloud::api::Library;
use fdl_core::remote::cloud::e2ee::account::{self as acc, DeviceKeys, PairUi, Unlocked};
use fdl_core::remote::cloud::local::{self, Api, Device, Home, Keys};
use fdl_core::remote::cloud::status::{E2ee, E2eeDevice, E2eeJoin, Pairing};
use fdl_core::remote::Http;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CONFIRM_WAIT: Duration = Duration::from_secs(180);
pub const JOINS_EVERY: Duration = Duration::from_secs(10);
pub const JOINS_BEHIND: Duration = Duration::from_secs(30);
pub const JOINS_FOCUS_GAP: Duration = Duration::from_secs(2);
const REASK_BACKOFF: [Duration; 5] = [Duration::from_secs(3), Duration::from_secs(5), Duration::from_secs(10), Duration::from_secs(15), Duration::from_secs(30)];
const IMMEDIATE_REASK_AFTER: Duration = Duration::from_secs(10);
fn reminded_file(home: &Home) -> std::path::PathBuf { home.data.join("cloud").join(format!("e2ee-reminded-{}", fdl_core::remote::cloud::local::host(&home.base))) }

#[derive(Clone, Debug, Default)]
pub struct Look { pub on: bool, pub waiting: bool, pub devices: Vec<E2eeDevice>, pub recovery: bool, pub escrowed: bool, pub reminded: bool, pub joins: Vec<E2eeJoin>, pub password: bool }

const HAVE_KEYS: &str = "this device has the keys already";

#[derive(Debug)]
pub enum News {
    Look(Look),
    Joins(Vec<E2eeJoin>),
    Pairing(u64, Pairing),
    Ended(u64, Result<String, String>),
}

pub fn look(home: &Home, api: &Api) -> Option<Look> {
    let d = home.device().ok()?;
    let reminded = reminded_file(home).exists();
    match home.ensure_keys(api, &d) {
        Ok(Keys::Off) => Some(Look::default()),
        Ok(Keys::NeedsDevice) => Some(Look { on: true, waiting: true, reminded, ..Default::default() }),
        Ok(Keys::Ready) => {
            let (devices, password) = home.unlocked(api).ok().flatten().map(|u| { let u = u.lock().unwrap_or_else(|e| e.into_inner()); (devices(&u), u.has_password()) }).unwrap_or_default();
            Some(Look { on: true, waiting: false, devices, recovery: true, escrowed: home.escrowed(), reminded, joins: joins(home, api), password })
        }
        Err(e) => { log(&format!("cloud: end-to-end keys: {e}")); None }
    }
}

pub fn joins(home: &Home, api: &Api) -> Vec<E2eeJoin> { home.join_requests_at(api).into_iter().map(|(id, since)| E2eeJoin { id, since }).collect() }

fn devices(u: &Unlocked) -> Vec<E2eeDevice> {
    let mut out: Vec<E2eeDevice> = u.members.devices.iter().filter(|(_, d)| d.revoked.is_none())
        .map(|(id, d)| E2eeDevice { id: id.clone(), name: u.device_name(id).unwrap_or_default(), here: *id == u.device.id, via: if d.via == "device" { String::new() } else { d.via.to_string() }, since: d.time }).collect();
    out.sort_by_key(|d| !d.here);
    out
}

fn fresh(home: &Home, api: &Api) -> Result<Unlocked, String> {
    let dk = home.device_keys().ok_or_else(|| "this device doesn't have the keys".to_string())?;
    let t = home.trusted().ok_or_else(|| "this device lost track of the device list".to_string())?;
    acc::unlock(api, dk, &t).map_err(|e| e.0)
}

use super::ui::e2ee::stopped_text;

struct Ui { tx: Sender<Event>, turn: u64, stop: Arc<AtomicBool>, answer: Option<Mutex<Receiver<bool>>>, kind: Kind }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind { Allow, Ask, Recover }

fn is_expired(e: &str) -> bool {
    e.contains("ran out of time") || e.contains("no such pairing") || e.contains("ran out") || e.starts_with("not found: ")
}

impl PairUi for Ui {
    fn show(&self, _: &str) {}
    fn confirm(&self, digits: &str) -> bool {
        let digits = Some(digits.to_string());
        let p = match self.kind {
            Kind::Allow => Pairing::Allowing { digits },
            Kind::Ask | Kind::Recover => Pairing::Asking { digits },
        };
        let _ = self.tx.send(Event::E2ee(News::Pairing(self.turn, p)));
        let Some(rx) = &self.answer else { return true };
        let rx = rx.lock().unwrap_or_else(|e| e.into_inner());
        let start = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(400)) {
                Ok(yes) => return yes,
                Err(RecvTimeoutError::Timeout) if !self.cancelled() && start.elapsed() < CONFIRM_WAIT => {}
                Err(_) => return false,
            }
        }
    }
    fn cancelled(&self) -> bool { self.stop.load(Ordering::SeqCst) }
    fn pace(&self) -> Option<Duration> {
        if cfg!(test) { return Some(Duration::from_millis(50)) }
        Some(if FRONT.load(Ordering::Relaxed) { Duration::from_millis(2500) } else { Duration::from_secs(10) })
    }
}

pub static FRONT: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Debug)]
pub enum Start { Allow(String), Ask, Recover(String), Password(String) }

#[derive(Default)]
pub struct State {
    look: Look,
    pairing: Option<Pairing>,
    turn: u64,
    running: Option<(Kind, Arc<AtomicBool>)>,
    answer: Option<Sender<bool>>,
    ask_started: Option<Instant>,
    reask_at: Option<Instant>,
    ask_failures: u32,
    told: HashSet<String>,
    ignored: HashSet<String>,
    pub last_joins: Option<Instant>,
    looked: bool,
    recover: Option<u64>,
    recover_error: Option<String>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Seen { #[serde(default)] pub on: bool, #[serde(default)] pub devices: Vec<E2eeDevice>, #[serde(default)] pub recovery: bool, #[serde(default)] pub escrowed: bool, #[serde(default)] pub reminded: bool, #[serde(default)] pub password: bool }

impl State {
    pub fn seen(&self) -> Option<Seen> {
        let l = &self.look;
        self.looked.then(|| Seen { on: l.on, devices: l.devices.clone(), recovery: l.recovery, escrowed: l.escrowed, reminded: l.reminded, password: l.password })
    }
    pub fn recall(&mut self, s: Seen) {
        if self.looked { return }
        self.look = Look { on: s.on, devices: s.devices, recovery: s.recovery, escrowed: s.escrowed, reminded: s.reminded, password: s.password, ..Default::default() };
    }
}

pub struct With { pub home: Home, pub http: Arc<dyn Http + Send + Sync>, pub token: String, pub device: Device, pub tx: Sender<Event> }

impl With {
    pub fn api(&self) -> Api { let mut api = self.home.api(self.http.clone(), local::platform()); api.token = Some(self.token.clone()); api }
}

#[derive(Default)]
pub struct After { pub toast: Option<String>, pub refresh: bool, pub sync: bool }

impl State {
    pub fn status(&self, libraries: &[Library], known: &std::collections::BTreeSet<String>) -> E2ee {
        let l = &self.look;
        if !l.on { return E2ee::default() }
        E2ee {
            on: true,
            waiting: l.waiting,
            encrypted: libraries.iter().filter(|x| x.encrypted() || known.contains(&x.id)).map(|x| x.id.clone()).chain(known.iter().filter(|k| !libraries.iter().any(|x| &x.id == *k)).cloned()).collect(),
            devices: l.devices.clone(),
            joins: l.joins.iter().filter(|j| !self.ignored.contains(&j.id)).cloned().collect(),
            pairing: self.pairing.clone(),
            recovery: l.recovery,
            remind: l.recovery && !l.escrowed && !l.reminded && l.devices.len() == 1,
            password: l.password,
            recovering: self.recover.is_some_and(|t| t == self.turn && self.running.as_ref().is_some_and(|(_, stop)| !stop.load(Ordering::SeqCst))),
            recover_error: self.recover_error.clone(),
            ..Default::default()
        }
    }

    pub fn on(&self) -> bool { self.look.on && !self.look.waiting }
    pub fn running(&self) -> bool { self.running.is_some() }

    pub fn joins_due(&self) -> bool { self.joins_due_for(FRONT.load(Ordering::Relaxed)) }

    fn joins_due_for(&self, in_front: bool) -> bool {
        if !self.on() { return false }
        let every = if in_front { JOINS_EVERY } else { JOINS_BEHIND };
        self.last_joins.is_none_or(|t| t.elapsed() >= every)
    }

    pub fn joins_focus_due(&self) -> bool {
        self.on() && self.last_joins.is_none_or(|t| t.elapsed() >= JOINS_FOCUS_GAP)
    }

    pub fn due_reask(&self) -> bool {
        self.look.waiting && !self.running() && self.reask_at.is_some_and(|at| Instant::now() >= at)
    }

    pub fn reset(&mut self) { self.cancel(); *self = State::default() }

    pub fn took(&mut self, n: News, with: Option<With>) -> After {
        let mut after = After::default();
        match n {
            News::Look(l) => {
                let fresh: Vec<String> = l.joins.iter().filter(|j| !self.told.contains(&j.id)).map(|j| j.id.clone()).collect();
                if !fresh.is_empty() && !self.running() {
                    after.toast = Some(crate::settings::tr("有一台新设备请求打开你同步的文件夹，可以在 设置 › 同步 里允许。", "A new device is asking to open your synced folders. You can allow it in Settings › Sync.").into());
                }
                self.told.extend(fresh);
                if !l.waiting {
                    self.reask_at = None;
                    self.ask_failures = 0;
                    if matches!(self.running, Some((Kind::Ask, _))) { self.cancel() }
                }
                self.look = l;
                self.looked = true;
                if self.look.waiting && !self.running() && self.reask_at.is_none_or(|at| Instant::now() >= at) && let Some(w) = with { self.start(Start::Ask, w) }
            }
            News::Joins(j) => {
                let fresh: Vec<String> = j.iter().filter(|x| !self.told.contains(&x.id)).map(|x| x.id.clone()).collect();
                if !fresh.is_empty() && !self.running() {
                    after.toast = Some(crate::settings::tr("有一台新设备请求打开你同步的文件夹，可以在 设置 › 同步 里允许。", "A new device is asking to open your synced folders. You can allow it in Settings › Sync.").into());
                }
                self.told.extend(fresh);
                self.look.joins = j;
            }
            News::Pairing(g, p) => if g == self.turn && self.running() {
                if matches!(p, Pairing::Asking { digits: Some(_) }) { self.ask_failures = 0 }
                self.pairing = Some(p);
            },
            News::Ended(g, r) => {
                if g != self.turn { return after }
                if self.recover.take() == Some(g) { self.recover_error = r.as_ref().err().map(|e| stopped_text(e)) }
                let kind = self.running.take().map(|(k, stop)| (k, stop.load(Ordering::SeqCst)));
                self.answer = None;
                match (kind, r) {
                    (None, _) | (Some((_, true)), _) => self.pairing = None,
                    (Some((Kind::Ask | Kind::Recover, _)), Err(e)) if e == HAVE_KEYS => {
                        self.pairing = None;
                        self.look.waiting = false;
                        self.reask_at = None;
                        self.ask_failures = 0;
                    }
                    (Some((Kind::Ask | Kind::Recover, _)), Ok(_)) => {
                        self.pairing = None;
                        self.look.waiting = false;
                        self.reask_at = None;
                        self.ask_failures = 0;
                        after.toast = Some(crate::settings::tr("现在可以打开同步的文件夹了。", "Your synced folders can be opened here now.").into());
                        after.refresh = true;
                        after.sync = true;
                    }
                    (Some(_), Ok(name)) => {
                        self.pairing = None;
                        after.toast = Some(if name.is_empty() { crate::settings::tr("已允许新设备打开同步的文件夹。", "The new device can open your synced folders now.").to_string() }
                            else { crate::localized_format!("已允许「{}」打开同步的文件夹。", "“{}” can open your synced folders now.", name) });
                        after.refresh = true;
                    }
                    (Some((Kind::Ask, _)), Err(e)) => {
                        if !e.contains("ran out of time") { log(&format!("cloud: end-to-end pairing: {e}")) }
                        let expired_after_wait = is_expired(&e) && self.ask_started.is_some_and(|t| t.elapsed() >= IMMEDIATE_REASK_AFTER);
                        if self.look.waiting {
                            self.pairing = Some(Pairing::Asking { digits: None });
                            if expired_after_wait {
                                self.ask_failures = 0;
                                if let Some(w) = with { self.start(Start::Ask, w) } else { self.reask_at = Some(Instant::now()) }
                            } else {
                                let delay = REASK_BACKOFF[(self.ask_failures as usize).min(REASK_BACKOFF.len() - 1)];
                                self.ask_failures = self.ask_failures.saturating_add(1);
                                self.reask_at = Some(Instant::now() + delay);
                            }
                        } else {
                            self.pairing = None;
                            self.reask_at = None;
                        }
                    }
                    (Some((Kind::Recover, _)), Err(e)) => {
                        log(&format!("cloud: end-to-end pairing: {e}"));
                        if self.look.waiting {
                            self.pairing = Some(Pairing::Asking { digits: None });
                            if let Some(w) = with { self.start(Start::Ask, w) } else { self.reask_at = Some(Instant::now()) }
                        } else {
                            self.pairing = None;
                        }
                    }
                    (Some(_), Err(e)) => {
                        log(&format!("cloud: end-to-end pairing: {e}"));
                        self.pairing = Some(Pairing::Stopped(stopped_text(&e)));
                    }
                }
            }
        }
        after
    }

    pub fn start(&mut self, what: Start, w: With) {
        if matches!(self.running, Some((Kind::Ask, _))) && !matches!(what, Start::Ask) { self.cancel(); self.running = None }
        if self.running() { return }
        let kind = match what {
            Start::Allow(_) => Kind::Allow,
            Start::Ask => Kind::Ask,
            Start::Recover(_) | Start::Password(_) => Kind::Recover,
        };
        self.turn += 1;
        let turn = self.turn;
        self.recover = matches!(what, Start::Recover(_) | Start::Password(_)).then_some(turn);
        if self.recover.is_some() { self.recover_error = None }
        let stop = Arc::new(AtomicBool::new(false));
        let (atx, arx) = channel();
        let needs_answer = kind == Kind::Allow;
        self.answer = needs_answer.then_some(atx);
        self.running = Some((kind, stop.clone()));
        if kind == Kind::Ask { self.ask_started = Some(Instant::now()); self.reask_at = None }
        self.pairing = Some(match kind {
            Kind::Allow => Pairing::Allowing { digits: None },
            Kind::Ask | Kind::Recover => Pairing::Asking { digits: None },
        });
        let ui = Ui { tx: w.tx.clone(), turn, stop, answer: needs_answer.then(|| Mutex::new(arx)), kind };
        background("cloud-e2ee-pair", move || {
            let api = w.api();
            let r = (|| match what {
                Start::Allow(id) => {
                    let asking = acc::pending(&api).map_err(|e| e.0)?;
                    if !asking.contains(&id) { return Err("not asking: the code is no longer valid".to_string()) }
                    if asking.len() > 1 { return Err("several asking".to_string()) }
                    let mut u = fresh(&w.home, &api)?;
                    let new = acc::allow(&api, &mut u, &id, &ui).map_err(|e| e.0)?;
                    let name = u.device_name(&new).unwrap_or_default();
                    w.home.keep_unlocked(u);
                    Ok(name)
                }
                Start::Ask if w.home.device_keys().is_some() => Err(HAVE_KEYS.to_string()),
                Start::Recover(text) => {
                    let rk = fdl_core::remote::cloud::e2ee::recovery::RecoveryKey::parse(&text).map_err(|e| format!("recovery: {}", e.0))?;
                    let u = acc::recover(&api, &rk, DeviceKeys::generate(&w.device.id), &w.device.name).map_err(|e| format!("recovery: {}", e.0))?;
                    w.home.keep_unlocked(u);
                    Ok(String::new())
                }
                Start::Password(pw) => {
                    w.home.recover_with_password(&api, &w.device, &pw).map_err(|e| format!("password: {e}"))?;
                    Ok(String::new())
                }
                Start::Ask => {
                    let dk = DeviceKeys::generate(&w.device.id);
                    let u = acc::request(&api, dk, &w.device.name, &ui).map_err(|e| e.0)?;
                    w.home.keep_unlocked(u);
                    Ok(String::new())
                }
            })();
            let _ = w.tx.send(Event::E2ee(News::Ended(turn, r)));
        });
    }

    pub fn answer(&mut self, yes: bool) { if let Some(a) = self.answer.take() { let _ = a.send(yes); } }

    pub fn cancel(&mut self) {
        if let Some((_, stop)) = &self.running { stop.store(true, Ordering::SeqCst) }
        self.answer(false);
        self.pairing = None;
    }

    pub fn retry(&mut self, w: With) {
        self.cancel();
        self.running = None;
        self.reask_at = None;
        self.ask_failures = 0;
        self.start(Start::Ask, w);
    }

    pub fn ignore(&mut self, id: String) { self.ignored.insert(id); }

    pub fn dismiss(&mut self, home: &Home) {
        let f = reminded_file(home);
        if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
        let _ = std::fs::write(&f, b"");
        self.look.reminded = true;
    }
}

pub fn revoke(w: With, device: String) {
    background("cloud-e2ee-revoke", move || {
        let api = w.api();
        let r = fresh(&w.home, &api).and_then(|mut u| { u.revoke(&api, &device).map_err(|e| e.0)?; w.home.keep_unlocked(u); Ok(()) });
        match r {
            Ok(()) => if let Some(l) = look(&w.home, &api) { let _ = w.tx.send(Event::E2ee(News::Look(l))); },
            Err(e) => { log(&format!("cloud: removing a device: {e}")); let _ = w.tx.send(Event::Failed(crate::localized_format!("没能移除这台设备：{}", "Couldn’t remove the device: {}", e))); }
        }
    });
}

pub fn look_for_joins(w: With) {
    static BUSY: std::sync::LazyLock<Arc<AtomicBool>> = std::sync::LazyLock::new(Default::default);
    if super::runtime::net_waiting() { return }
    super::runtime::background_once(&BUSY, "cloud-e2ee-joins", move || { let api = w.api(); let _ = w.tx.send(Event::E2ee(News::Joins(joins(&w.home, &api)))); });
}

#[cfg(test)]
mod tests {
    use super::*;
    use fdl_core::remote::cloud::FakeCloud;
    use fdl_core::remote::cloud::e2ee::account::KeyService;
    use fdl_core::remote::cloud::status::{FolderSync, Reason, SyncState};

    fn waiting_state() -> State {
        let mut s = State::default();
        s.look = Look { on: true, waiting: true, ..Default::default() };
        s.turn = 1;
        s.running = Some((Kind::Ask, Arc::new(AtomicBool::new(false))));
        s.pairing = Some(Pairing::Asking { digits: None });
        s
    }

    #[test]
    fn expired_ask_reasks_immediately_instead_of_stopping() {
        let mut s = waiting_state();
        s.ask_started = Some(Instant::now() - IMMEDIATE_REASK_AFTER - Duration::from_secs(1));
        s.took(News::Ended(1, Err("not found: no such pairing, or it ran out".into())), None);
        assert_eq!(s.pairing, Some(Pairing::Asking { digits: None }));
        assert!(s.due_reask(), "expired request should be due to re-ask right away");
        assert_eq!(s.status(&[], &Default::default()).pairing, Some(Pairing::Asking { digits: None }));
    }

    #[test]
    fn refused_ask_schedules_reask_and_stays_asking() {
        let mut s = waiting_state();
        s.ask_started = Some(Instant::now());
        s.took(News::Ended(1, Err("the other device stopped the pairing (the digits didn't match, or it was cancelled)".into())), None);
        assert_eq!(s.pairing, Some(Pairing::Asking { digits: None }));
        assert!(s.reask_at.is_some(), "refused request should schedule an automatic re-ask");
        assert!(!s.due_reask(), "quick failure backs off before re-asking");
    }

    #[test]
    fn joins_polling_is_fast_in_front_and_on_focus() {
        let mut s = State::default();
        s.look = Look { on: true, waiting: false, ..Default::default() };
        assert!(s.joins_due_for(true));
        assert!(s.joins_focus_due());
        s.last_joins = Some(Instant::now());
        assert!(!s.joins_due_for(true));
        assert!(!s.joins_focus_due());
        s.last_joins = Some(Instant::now() - JOINS_FOCUS_GAP - Duration::from_millis(50));
        assert!(s.joins_focus_due());
        assert!(!s.joins_due_for(true));
        s.last_joins = Some(Instant::now() - JOINS_EVERY - Duration::from_millis(50));
        assert!(s.joins_due_for(true));
        assert!(!s.joins_due_for(false));
    }

    #[test]
    fn locked_folder_copy_reassures_local_files_are_safe() {
        let f = FolderSync { key: "k".into(), name: "Notes".into(), library: Some("lib".into()), state: SyncState::Attention(Reason::Locked), conflicts: 0 };
        let line = crate::cloud::ui::state_line(&f);
        assert!(line.contains("本机文件") || line.to_lowercase().contains("local files"), "state_line: {line}");
        let (msg, _) = crate::cloud::ui::reason(&f, &Reason::Locked, None);
        assert!(msg.contains("本机文件") || msg.to_lowercase().contains("local files"), "reason: {msg}");
    }

    #[test]
    fn expired_join_request_reasks_and_pairs_with_existing_device() {
        FRONT.store(true, Ordering::Relaxed);
        let cloud = Arc::new(FakeCloud::new());
        cloud.set_e2ee("default");
        let dir_a = fdl_core::vfs::TestDir::new("ohmynotes-e2ee-a").canonical();
        let dir_b = fdl_core::vfs::TestDir::new("ohmynotes-e2ee-b").canonical();
        let home_a = Home::at(&dir_a, "https://api.fake.test");
        let home_b = Home::at(&dir_b, "https://api.fake.test");
        local::sign_in(&home_a, cloud.clone(), "fake:e2ee@example.com", "macos").unwrap();
        local::sign_in(&home_b, cloud.clone(), "fake:e2ee@example.com", "macos").unwrap();
        let api_a = home_a.api(cloud.clone(), "macos");
        let api_b = home_b.api(cloud.clone(), "macos");
        let look_a = look(&home_a, &api_a).expect("look A");
        assert!(look_a.on && !look_a.waiting);
        let look_b = look(&home_b, &api_b).expect("look B");
        assert!(look_b.on && look_b.waiting);
        let (tx_a, rx_a) = channel();
        let (tx_b, rx_b) = channel();
        let mk_with = |home: &Home, tx: &Sender<Event>| With {
            home: home.clone(),
            http: cloud.clone(),
            token: home.token().unwrap(),
            device: home.device().unwrap(),
            tx: tx.clone(),
        };
        let mut state_a = State::default();
        state_a.took(News::Look(look_a), Some(mk_with(&home_a, &tx_a)));
        let mut state_b = State::default();
        state_b.took(News::Look(look_b), Some(mk_with(&home_b, &tx_b)));
        let deadline = Instant::now() + Duration::from_secs(10);
        let id1 = loop {
            let js = joins(&home_a, &api_a);
            if let Some(j) = js.first() { break j.id.clone() }
            assert!(Instant::now() < deadline, "first join request never appeared");
            std::thread::sleep(Duration::from_millis(50));
        };
        state_b.ask_started = Some(Instant::now() - IMMEDIATE_REASK_AFTER - Duration::from_secs(1));
        api_b.pair_close(&id1).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let id2 = loop {
            while let Ok(Event::E2ee(n)) = rx_b.try_recv() {
                state_b.took(n, Some(mk_with(&home_b, &tx_b)));
            }
            if state_b.due_reask() { state_b.start(Start::Ask, mk_with(&home_b, &tx_b)); }
            assert_eq!(state_b.pairing, Some(Pairing::Asking { digits: None }));
            let js = joins(&home_a, &api_a);
            if let Some(j) = js.iter().find(|j| j.id != id1) { break j.id.clone() }
            assert!(Instant::now() < deadline, "device B never re-asked after expiry");
            std::thread::sleep(Duration::from_millis(50));
        };
        state_a.took(News::Joins(joins(&home_a, &api_a)), Some(mk_with(&home_a, &tx_a)));
        assert_eq!(state_a.status(&[], &Default::default()).joins.len(), 1);
        state_a.start(Start::Allow(id2), mk_with(&home_a, &tx_a));
        let deadline = Instant::now() + Duration::from_secs(15);
        let (mut digits_a, mut digits_b) = (None, None);
        let mut answered = false;
        while state_b.look.waiting {
            assert!(Instant::now() < deadline, "pairing did not finish (A={:?}, B={:?})", state_a.pairing, state_b.pairing);
            while let Ok(Event::E2ee(n)) = rx_a.try_recv() {
                state_a.took(n, Some(mk_with(&home_a, &tx_a)));
            }
            while let Ok(Event::E2ee(n)) = rx_b.try_recv() {
                state_b.took(n, Some(mk_with(&home_b, &tx_b)));
            }
            if let Some(Pairing::Allowing { digits: Some(d) }) = &state_a.pairing { digits_a = Some(d.clone()); }
            if let Some(Pairing::Asking { digits: Some(d) }) = &state_b.pairing { digits_b = Some(d.clone()); }
            if !answered && digits_a.is_some() && digits_b.is_some() {
                assert_eq!(digits_a, digits_b);
                assert_eq!(digits_a.as_deref().unwrap().len(), 4);
                state_a.answer(true);
                answered = true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(answered, "both devices should have displayed matching digits");
        assert!(home_b.device_keys().is_some(), "device B should have received the keys");
        state_a.cancel();
        state_b.cancel();
    }
}
