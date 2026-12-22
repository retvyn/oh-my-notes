use super::*;
use fdl_core::remote::cloud::FakeCloud;

fn temp(what: &str) -> fdl_core::vfs::TestDir { fdl_core::vfs::TestDir::new(&format!("ohmynotes-cloud-rt-{what}")).canonical() }

fn wind_down(rx: Receiver<Event>) {
    let end = Instant::now() + Duration::from_secs(10);
    while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) { if let Event::Flush(ack) = e { let _ = ack.send(()); } }
}

fn until(rx: &Receiver<Event>, secs: u64, want: impl Fn(&str, &SyncState) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        match e {
            Event::Flush(ack) => { let _ = ack.send(()); }
            Event::Folder(k, s) if want(&k, &s) => return true,
            _ => {}
        }
    }
    false
}

fn synced(k: &str, s: &SyncState) -> bool { k == "k" && matches!(s, SyncState::Synced { .. }) }

#[test]
fn a_folder_syncs_at_start_after_edits_and_when_asked() {
    let cloud = Arc::new(FakeCloud::new());
    let home_dir = temp("home");
    let home = Home::at(&home_dir, "https://api.fake.test");
    local::sign_in(&home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let root = temp("folder");
    std::fs::write(root.join("a.md"), "one").unwrap();
    let api = home.api(cloud.clone(), "macos");
    let link = local::turn_on(&home, &api, "k", &root, "Notes", None).unwrap();
    let (tx, rx) = channel();
    let ctx = Ctx { home: home.clone(), http: cloud.clone(), token: home.token().unwrap(), user: home.load().user.unwrap().id, device: Device { id: "d".into(), name: "Mac".into() }, events: tx };
    let w = Worker::start(ctx, link.clone());
    assert!(until(&rx, 20, synced), "synced at start");
    let other_dir = temp("other");
    let other = Home::at(&other_dir, "https://api.fake.test");
    local::sign_in(&other, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let elsewhere = temp("elsewhere");
    let run = Run { home: &other, http: cloud.clone(), token: other.token().unwrap(), user: other.load().user.unwrap().id, device: Device { id: "e".into(), name: "PC".into() }, stop: None, app: "t".into() };
    let theirs = Link { path: elsewhere.to_path_buf(), ..link.clone() };
    local::sync_folder(&run, &theirs, &|| false, &|_, _, _, _| {}).unwrap();
    assert_eq!(std::fs::read_to_string(elsewhere.join("a.md")).unwrap(), "one");
    std::thread::sleep(Duration::from_millis(100));
    std::fs::write(root.join("b.md"), "two").unwrap();
    assert!(until(&rx, 30, synced), "synced after the edit");
    local::sync_folder(&run, &theirs, &|| false, &|_, _, _, _| {}).unwrap();
    assert_eq!(std::fs::read_to_string(elsewhere.join("b.md")).unwrap(), "two");
    std::fs::write(elsewhere.join("c.md"), "three").unwrap();
    local::sync_folder(&run, &theirs, &|| false, &|_, _, _, _| {}).unwrap();
    let _ = w.tx.send(Cmd::Pull);
    assert!(until(&rx, 20, synced));
    assert_eq!(std::fs::read_to_string(root.join("c.md")).unwrap(), "three");
    cloud.set_offline(true);
    let _ = w.tx.send(Cmd::Now);
    assert!(until(&rx, 20, |_, s| *s == SyncState::Offline));
    cloud.set_offline(false);
    assert!(until(&rx, 30, synced), "back after the retry");
    cloud.fail_next("unauthorized");
    let _ = w.tx.send(Cmd::Now);
    assert!(until(&rx, 20, |_, s| *s == SyncState::Attention(fdl_core::remote::cloud::status::Reason::SignIn)));
    drop(w);
    wind_down(rx);
}

struct NoFolders { cloud: Arc<FakeCloud>, fail: std::sync::Mutex<u32> }

impl Http for NoFolders {
    fn send(&self, req: fdl_core::remote::Request) -> fdl_core::remote::Result<fdl_core::remote::Response> {
        if req.method == "GET" && req.url.ends_with("/v1/libraries") {
            let mut n = self.fail.lock().unwrap();
            if *n > 0 { *n -= 1; return Err(Error::Offline("dropped".into())) }
        }
        self.cloud.send(req)
    }
}

#[test]
fn the_accounts_folders_show_after_signing_in_even_when_the_first_look_misses_them() {
    let cloud = Arc::new(FakeCloud::new());
    let first_dir = temp("first");
    let first = Home::at(&first_dir, "https://api.fake.test");
    local::sign_in(&first, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let root = temp("notes");
    std::fs::write(root.join("a.md"), "one").unwrap();
    let lib = local::turn_on(&first, &first.api(cloud.clone(), "macos"), "k", &root, "Notes", None).unwrap().library;
    let home_dir = temp("second");
    let home = Home::at(&home_dir, "https://api.fake.test");
    let http = Arc::new(NoFolders { cloud: cloud.clone(), fail: std::sync::Mutex::new(2) });
    local::sign_in(&home, http.clone(), "fake:a@example.com", "macos").unwrap();
    let (mut rt, rx) = Runtime::with(home.clone(), http);
    rt.token = home.token();
    let take = |rt: &mut Runtime| loop {
        if let Event::Account { token, usage, sign_ins, libraries, sessions, deleted, export } = rx.recv_timeout(Duration::from_secs(10)).expect("an answer") {
            rt.took_account(token.as_deref(), usage, sign_ins, libraries, sessions, deleted, export);
            return
        }
    };
    rt.refresh_account(true);
    take(&mut rt);
    assert!(rt.libraries.is_empty());
    let start = Instant::now();
    while rt.libraries.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20), "the folders never came");
        std::thread::sleep(Duration::from_millis(25));
        if rt.account_retry.is_some_and(|(at, _)| Instant::now() >= at) { rt.retry_account(); take(&mut rt) }
    }
    assert_eq!(rt.libraries.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), [lib.as_str()]);
    assert!(rt.account_retry.is_none());
    rt.token = Some("qs_someoneelse".into());
    rt.took_account(home.token().as_deref(), None, None, Some(vec![]), None, None, None);
    assert_eq!(rt.libraries.len(), 1);
}

struct Slow(Arc<FakeCloud>);

impl Http for Slow {
    fn send(&self, req: fdl_core::remote::Request) -> fdl_core::remote::Result<fdl_core::remote::Response> {
        std::thread::sleep(Duration::from_millis(40));
        self.0.send(req)
    }
}

#[test]
fn a_folder_stopped_in_the_middle_of_a_run_is_not_paused() {
    let cloud = Arc::new(FakeCloud::new());
    let home_dir = temp("home");
    let home = Home::at(&home_dir, "https://api.fake.test");
    local::sign_in(&home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let first_dir = temp("first");
    let first = Home::at(&first_dir, "https://api.fake.test");
    local::sign_in(&first, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let theirs = temp("theirs");
    for i in 0..40 { std::fs::write(theirs.join(format!("{i}.md")), format!("page {i}")).unwrap(); }
    let lib = local::turn_on(&first, &first.api(cloud.clone(), "macos"), "f", &theirs, "Notes", None).unwrap();
    let run = Run { home: &first, http: cloud.clone(), token: first.token().unwrap(), user: first.load().user.unwrap().id, device: Device { id: "e".into(), name: "PC".into() }, stop: None, app: "t".into() };
    local::sync_folder(&run, &lib, &|| false, &|_, _, _, _| {}).unwrap();
    let root = temp("folder");
    let link = local::turn_on(&home, &home.api(cloud.clone(), "macos"), "k", &root, "Notes", Some(&lib.library)).unwrap();
    let (tx, rx) = channel();
    let http: Arc<dyn Http + Send + Sync> = Arc::new(Slow(cloud.clone()));
    let ctx = Ctx { home: home.clone(), http, token: home.token().unwrap(), user: home.load().user.unwrap().id, device: Device { id: "d".into(), name: "Mac".into() }, events: tx };
    let w = Worker::start(ctx, link);
    let start = Instant::now();
    while !w.busy.load(Ordering::SeqCst) { assert!(start.elapsed() < Duration::from_secs(10), "never started"); std::thread::sleep(Duration::from_millis(20)) }
    std::thread::sleep(Duration::from_millis(80));
    drop(w);
    wind_down(rx);
    assert!(!home.load().link("k").unwrap().paused);
}

#[test]
fn a_save_in_omn_is_pushed_at_once() {
    let cloud = Arc::new(FakeCloud::new());
    let home_dir = temp("home");
    let home = Home::at(&home_dir, "https://api.fake.test");
    local::sign_in(&home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let root = temp("folder");
    std::fs::write(root.join("a.md"), "one").unwrap();
    let api = home.api(cloud.clone(), "macos");
    local::turn_on(&home, &api, "k", &root, "Notes", None).unwrap();
    let (rt, rx) = Runtime::with(home.clone(), cloud.clone());
    let mut rt = rt;
    rt.token = home.token();
    rt.device = Some(Device { id: "d".into(), name: "Mac".into() });
    rt.reconcile();
    assert!(until(&rx, 20, synced), "synced at start");
    std::thread::sleep(Duration::from_millis(100));
    while rx.try_recv().is_ok() {}
    let file = root.join("b.md");
    std::fs::write(&file, "two").unwrap();
    let t = Instant::now();
    rt.saved(&file);
    assert!(until(&rx, 5, synced));
    assert!(t.elapsed() < IDLE_WAIT, "pushed in {:?}", t.elapsed());
    assert!(cloud.requests().iter().any(|(_, p)| p.ends_with("/commit")));
    let n = cloud.requests().len();
    std::thread::sleep(IDLE_WAIT + Duration::from_millis(200));
    assert_eq!(cloud.requests().len(), n, "{:?}", &cloud.requests()[n..]);
    assert!(!rt.watched(&file));
    rt.workers["k"].others.store(true, Ordering::SeqCst);
    assert!(rt.watched(&file) && !rt.watched(&root.join(".ohmynote/x.json")) && !rt.watched(&temp("elsewhere").join("c.md")));
    rt.stop_all();
    drop(rt);
    wind_down(rx);
}

#[test]
fn looks_taken_on_their_own_dont_pile_up_offline() {
    let busy: Arc<AtomicBool> = Default::default();
    let started = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let (release, wait) = channel::<()>();
    let wait = Arc::new(Mutex::new(wait));
    for _ in 0..50 {
        let (s, w) = (started.clone(), wait.clone());
        background_once(&busy, "test-look", move || { s.fetch_add(1, Ordering::SeqCst); let _ = w.lock().unwrap().recv(); });
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(started.load(Ordering::SeqCst), 1, "one look at a time");
    release.send(()).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while busy.load(Ordering::SeqCst) { assert!(Instant::now() < end); std::thread::sleep(Duration::from_millis(10)) }
    let s = started.clone();
    background_once(&busy, "test-look", move || { s.fetch_add(1, Ordering::SeqCst); });
    let end = Instant::now() + Duration::from_secs(5);
    while started.load(Ordering::SeqCst) < 2 { assert!(Instant::now() < end, "the next look goes once the last is done"); std::thread::sleep(Duration::from_millis(10)) }
    assert_eq!([1, 2, 3, 6, 7, 30].map(|n| net_backoff(n).as_secs()), [5, 10, 20, 160, 300, 300]);
}

struct Down { ms: u64, now: std::sync::atomic::AtomicU32, most: std::sync::atomic::AtomicU32 }

impl Http for Down {
    fn send(&self, _: fdl_core::remote::Request) -> fdl_core::remote::Result<fdl_core::remote::Response> {
        let n = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(n, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(self.ms));
        self.now.fetch_sub(1, Ordering::SeqCst);
        Err(Error::Offline("down".into()))
    }
}

#[test]
fn the_account_is_looked_at_once_at_a_time_offline() {
    let cloud = Arc::new(FakeCloud::new());
    let home_dir = temp("down");
    let home = Home::at(&home_dir, "https://api.fake.test");
    local::sign_in(&home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let down = Arc::new(Down { ms: 300, now: Default::default(), most: Default::default() });
    let (mut rt, rx) = Runtime::with(home.clone(), down.clone());
    rt.token = home.token();
    for _ in 0..20 { rt.refresh_account(true); std::thread::sleep(Duration::from_millis(5)) }
    let mut answers = 0;
    while let Ok(e) = rx.recv_timeout(Duration::from_secs(2)) {
        if let Event::Account { token, usage, sign_ins, libraries, sessions, deleted, export } = e {
            answers += 1;
            rt.took_account(token.as_deref(), usage, sign_ins, libraries, sessions, deleted, export);
        }
    }
    assert_eq!(answers, 1, "one look while it was under way");
    assert_eq!(down.most.load(Ordering::SeqCst), 1, "one request at a time");
    let mut waits = vec![];
    assert!(rt.account_retry.is_some(), "asked again later");
    for _ in 0..8 {
        rt.took_account(rt.token.clone().as_deref(), None, None, None, None, None, None);
        let (at, _) = rt.account_retry.expect("asked again later");
        waits.push(at.saturating_duration_since(Instant::now()).as_secs_f32().round() as u64);
    }
    assert_eq!(waits, [10, 20, 40, 80, 160, 300, 300, 300]);
    net_ok();
}
