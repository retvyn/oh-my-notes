use super::*;
use crate::remote::cloud::FakeCloud;
use crate::remote::cloud::status::{Phase, Reason, SyncState};
use crate::vfs;
use std::cell::RefCell;
use std::collections::BTreeMap;

const BASE: &str = "https://api.fake.test";

fn temp(what: &str) -> vfs::TestDir { vfs::TestDir::new(&format!("ohmynotes-cloud-local-{what}")) }

struct Pc { home: Home, cloud: Arc<FakeCloud>, root: vfs::TestDir, name: String, id: String, _home: vfs::TestDir }

impl Pc {
    fn new(cloud: &Arc<FakeCloud>, name: &str) -> Pc { Pc::with_id(cloud, name, &format!("id-{name}")) }
    fn with_id(cloud: &Arc<FakeCloud>, name: &str, id: &str) -> Pc {
        let hd = temp(&format!("{name}-home"));
        let pc = Pc { home: Home::at(&hd, BASE), _home: hd, cloud: cloud.clone(), root: temp(name), name: name.into(), id: id.into() };
        sign_in(&pc.home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
        pc
    }
    fn age(&self, p: &str, secs: u64) {
        let f = std::fs::File::options().write(true).open(self.root.join(p)).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs)).unwrap();
    }
    fn run(&self) -> Run<'_> {
        let c = self.home.load();
        Run { home: &self.home, http: self.cloud.clone(), token: self.home.token().unwrap(), user: c.user.unwrap().id, device: Device { id: self.id.clone(), name: self.name.clone() }, stop: None, app: app_header("test") }
    }
    fn api(&self) -> Api { self.home.api(self.cloud.clone(), "macos") }
    fn link(&self) -> Link { self.home.load().link("k").cloned().unwrap() }
    fn on(&self, join: Option<&str>) -> Link { turn_on(&self.home, &self.api(), "k", &self.root, "Notes", join).unwrap() }
    fn sync(&self) -> Result<(Done, Outcome)> { sync_folder(&self.run(), &self.link(), &|| false, &|_, _, _, _| {}) }
    fn edit(&self) -> Result<(Done, Outcome)> { sync_edit(&self.run(), &self.link(), &|| false, &|_, _, _, _| {}) }
    fn state(&self) -> SyncState { folder_state(&SyncState::Off, &self.sync()) }
    fn write(&self, p: &str, s: &str) { Dir(self.root.to_path_buf()).write(p, s.as_bytes()).unwrap() }
    fn files_raw(&self) -> BTreeMap<String, Vec<u8>> {
        let f = Dir(self.root.to_path_buf());
        f.list().unwrap().into_iter().filter(|l| engine::marked_folder(&l.path).is_none()).map(|l| (l.path.clone(), f.read(&l.path).unwrap())).collect()
    }
    fn files(&self) -> BTreeMap<String, String> {
        let f = Dir(self.root.to_path_buf());
        f.list().unwrap().into_iter().filter(|l| engine::marked_folder(&l.path).is_none()).map(|l| (l.path.clone(), String::from_utf8(f.read(&l.path).unwrap()).unwrap())).collect()
    }
}

fn synced(s: &SyncState) -> bool { matches!(s, SyncState::Synced { .. }) }
fn xml(ps: &[&str]) -> String { format!("<title>t</title>\n{}", ps.iter().map(|p| format!("<p>{p}</p>\n")).collect::<String>()) }

fn history(root: &Path, path: &str) -> Vec<String> {
    let d = crate::store::device();
    let o = crate::objects::Objects::at(root, &root.join(crate::store::INTERNAL), &d.id, &d.label());
    o.versions_of(path).into_iter().filter_map(|v| o.blob(v.sha.as_deref()?, Some(path))).map(|b| String::from_utf8_lossy(&b).into_owned()).collect()
}

struct Flaky { cloud: Arc<FakeCloud>, cut: HashSet<String>, asked: std::sync::Mutex<Vec<Vec<String>>>, slow: usize }

impl Http for Flaky {
    fn send(&self, req: Request) -> Result<crate::remote::Response> {
        if req.url.ends_with("/v1/objects/batch") {
            let shas: api::Shas = serde_json::from_slice(req.body.as_deref().unwrap()).unwrap();
            if shas.shas.iter().any(|s| self.cut.contains(s)) { return Err(Error::Offline("cut".into())) }
            if shas.shas.len() > self.slow { return Err(Error::Offline("timed out".into())) }
            self.asked.lock().unwrap().push(shas.shas);
        } else if self.cut.iter().any(|s| req.url.ends_with(&format!("/v1/objects/{s}"))) { return Err(Error::Offline("cut".into())) }
        self.cloud.send(req)
    }
}

struct Cut { dir: Dir, n: usize, calls: std::cell::Cell<usize> }

impl Folder for Cut {
    fn list(&self) -> Result<Vec<Local>> { self.dir.list() }
    fn read(&self, p: &str) -> Result<Vec<u8>> { self.dir.read(p) }
    fn write(&self, p: &str, b: &[u8]) -> Result<()> { self.dir.write(p, b) }
    fn remove(&self, p: &str) -> Result<()> { self.dir.remove(p) }
    fn exists(&self, p: &str) -> bool { self.dir.exists(p) }
    fn write_batched(&self, p: &str, b: &[u8]) -> Result<()> { self.dir.write_batched(p, b) }
    fn settle(&self, paths: &[String]) -> Result<()> {
        self.calls.set(self.calls.get() + 1);
        if self.calls.get() >= self.n { return Err(Error::Local("power cut".into())) }
        self.dir.settle(paths)
    }
}

struct Pausing { cloud: Arc<FakeCloud>, stop: Arc<std::sync::atomic::AtomicBool>, route: &'static str, at: usize, n: std::sync::atomic::AtomicUsize, uploaded: std::sync::Mutex<Vec<String>>, pressed: std::sync::Mutex<Option<std::time::Instant>> }

impl Pausing {
    fn new(cloud: &Arc<FakeCloud>, route: &'static str, at: usize) -> Arc<Pausing> {
        Arc::new(Pausing { cloud: cloud.clone(), stop: Arc::default(), route, at, n: Default::default(), uploaded: Default::default(), pressed: Default::default() })
    }
}

impl Http for Pausing {
    fn send(&self, req: Request) -> Result<crate::remote::Response> { self.cloud.send(req) }
    fn send_until(&self, req: Request, _sent: &dyn Fn(u64), stop: &Arc<std::sync::atomic::AtomicBool>) -> Result<crate::remote::Response> {
        use std::sync::atomic::Ordering::SeqCst;
        if req.url.ends_with(self.route) && self.n.fetch_add(1, SeqCst) == self.at { *self.pressed.lock().unwrap() = Some(std::time::Instant::now()); self.stop.store(true, SeqCst) }
        if stop.load(SeqCst) { return Err(Error::Offline(crate::remote::PAUSED.into())) }
        if req.url.ends_with("/v1/objects/upload") { self.uploaded.lock().unwrap().extend(api::decode_batch(req.body.as_deref().unwrap()).unwrap().into_iter().map(|(s, _, _)| s)) }
        self.cloud.send(req)
    }
}

struct Crowd { cloud: Arc<FakeCloud>, route: &'static str, fail: usize, n: std::sync::atomic::AtomicUsize, now: std::sync::atomic::AtomicUsize, most: std::sync::atomic::AtomicUsize, log: std::sync::Mutex<Vec<String>> }

impl Crowd {
    fn new(cloud: &Arc<FakeCloud>, route: &'static str, fail: usize) -> Arc<Crowd> {
        Arc::new(Crowd { cloud: cloud.clone(), route, fail, n: Default::default(), now: Default::default(), most: Default::default(), log: Default::default() })
    }
    fn most(&self) -> usize { self.most.load(std::sync::atomic::Ordering::SeqCst) }
    fn log(&self) -> Vec<String> { self.log.lock().unwrap().clone() }
}

impl Http for Crowd {
    fn send(&self, req: Request) -> Result<crate::remote::Response> {
        use std::sync::atomic::Ordering::SeqCst;
        let route = req.url.rsplit_once("/v1/").map_or(req.url.clone(), |(_, r)| r.to_string());
        if req.url.ends_with(self.route) {
            let k = self.n.fetch_add(1, SeqCst) + 1;
            self.most.fetch_max(self.now.fetch_add(1, SeqCst) + 1, SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(8));
            self.now.fetch_sub(1, SeqCst);
            if k == self.fail { return Err(Error::Offline("dropped".into())) }
        }
        let r = self.cloud.send(req);
        self.log.lock().unwrap().push(route);
        r
    }
}

struct OldService { cleared: std::sync::Mutex<Vec<Option<Vec<u8>>>> }

impl Http for OldService {
    fn send(&self, req: Request) -> Result<crate::remote::Response> {
        let ok = |b: &str| Ok(crate::remote::Response { status: 200, headers: vec![], body: b.as_bytes().to_vec() });
        let space = r#"{"usage":{"current":10,"history":5,"quota":100},"libraries":[{"id":"l","name":"Notes","current":{"bytes":10,"files":1},"kinds":{"documents":{"bytes":10,"files":1},"attachments":{"bytes":0,"files":0},"trash":{"bytes":0,"files":0},"other":{"bytes":0,"files":0}},"history":{"bytes":5,"files":2}}]}"#;
        let path = req.url.split("://").nth(1).and_then(|u| u.find('/').map(|i| &u[i..])).unwrap_or("").split('?').next().unwrap_or("").to_string();
        match (req.method.as_str(), path.as_str()) {
            ("GET", "/v1/me/space") => ok(space),
            ("POST", "/v1/libraries/l/history/clear") => { self.cleared.lock().unwrap().push(req.body.clone()); ok(space) }
            (m, p) => Ok(crate::remote::Response { status: 404, headers: vec![], body: format!(r#"{{"error":{{"code":"not_found","message":"no route {m} {p}"}}}}"#).into_bytes() }),
        }
    }
}

struct MapEscrow(std::sync::Mutex<BTreeMap<String, String>>);
impl Escrow for MapEscrow {
    fn get(&self, service: &str, account: &str) -> Option<String> { self.0.lock().unwrap().get(&format!("{service} {account}")).cloned() }
    fn put(&self, service: &str, account: &str, text: &str) -> bool { self.0.lock().unwrap().insert(format!("{service} {account}"), text.into()); true }
}

fn cloud_log_genesis_count(pc: &Pc) -> usize {
    crate::remote::cloud::e2ee::account::KeyService::key_log(&pc.api(), 0).unwrap().iter().filter(|(_, b)| b.contains("genesis")).count()
}

#[test]
fn session_switch_offline_errors_old_service_and_edit_head() {
    assert_eq!(host("https://staging.api.ohmynotes.example"), "staging.api.ohmynotes.example");
    assert_eq!(host("http://127.0.0.1:8787/"), "127.0.0.1_8787");
    assert_eq!(web_base("https://api.ohmynotes.example"), "https://app.ohmynotes.example");
    assert_eq!(web_base("https://staging.api.ohmynotes.example"), "https://staging.app.ohmynotes.example");
    assert_eq!(query("周 a/b?c"), "%E5%91%A8%20a/b%3Fc");

    let old = Arc::new(OldService { cleared: Default::default() });
    let old_api = Api { http: old.clone(), base: "https://old.test".into(), token: Some("t".into()), app: "test".into() };
    assert!(!old_api.space().unwrap().libraries[0].types.known);
    assert!(api::unsupported(&old_api.space_files("l", api::SpaceList::Files, None, api::SpaceSort::Size, 0, 8).unwrap_err()));
    for what in [api::ClearHistory { deleted: true, ..Default::default() }, api::ClearHistory { before: Some(1), ..Default::default() }, api::ClearHistory { paths: vec!["a.md".into()], ..Default::default() }] {
        assert!(api::unsupported(&old_api.clear("l", &what).unwrap_err()));
    }
    assert!(old.cleared.lock().unwrap().is_empty());
    old_api.clear_history("l").unwrap();
    assert_eq!(*old.cleared.lock().unwrap(), vec![None]);

    let cloud = Arc::new(FakeCloud::new());
    let (a, b) = (Pc::new(&cloud, "Mac"), Pc::new(&cloud, "PC"));
    let cfg = a.home.load();
    assert_eq!(cfg.user.as_ref().unwrap().email, "a@example.com");
    assert!(!cfg.device_id.is_empty() && a.home.token().is_some());
    assert_eq!(a.api().me().unwrap().user.email, "a@example.com");
    assert!(!switched_off(&a.home.data));
    a.write("周报.md", "a1");
    a.write(".assets/图.png", "png");
    let lib = a.on(None).library;
    assert!(synced(&a.state()));

    set_switch(&a.home.data, false).unwrap();
    assert!(switched_off(&a.home.data));
    assert!(a.home.load().user.is_some() && a.home.load().link("k").is_some() && a.home.token().is_some());
    set_switch(&a.home.data, false).unwrap();
    set_switch(&a.home.data, true).unwrap();
    set_switch(&a.home.data, true).unwrap();
    assert!(!switched_off(&a.home.data));

    b.on(Some(&lib));
    assert!(synced(&b.state()));
    assert_eq!(a.files(), b.files());
    b.write("新.md", "n");
    cloud.set_offline(true);
    let r = b.sync();
    assert_eq!(folder_state(&SyncState::Synced { at: 1 }, &r), SyncState::Offline);
    assert!(retry_at(&r.unwrap_err(), 0).is_some());
    cloud.set_offline(false);
    assert!(synced(&b.state()) && synced(&a.state()));
    assert_eq!(a.files()["新.md"], "n");

    a.write("周报.md", "a2");
    let n = cloud.requests().len();
    a.edit().unwrap();
    assert_eq!(cloud.requests()[n..].iter().map(|(_, p)| p.as_str()).collect::<Vec<_>>(), [format!("/v1/libraries/{lib}/commit")]);
    b.sync().unwrap();
    b.write("y.md", "from b");
    b.edit().unwrap();
    assert_eq!(a.edit().unwrap().1.downloaded, ["y.md"]);
    b.write("z.md", "from b");
    b.edit().unwrap();
    a.write("w.md", "from a");
    let out = a.edit().unwrap().1;
    assert_eq!((out.downloaded, out.uploaded), (vec!["z.md".to_string()], vec!["w.md".to_string()]));
    b.sync().unwrap();
    assert_eq!(a.files(), b.files());

    cloud.set_quota(cloud.used(&a.home.token().unwrap()) + 10);
    a.write("large.md", &"x".repeat(5000));
    assert_eq!(a.state(), SyncState::Attention(Reason::QuotaFull));
    cloud.set_quota(api::QUOTA_BYTES);
    cloud.fail_next("unauthorized");
    let r = a.sync();
    assert_eq!(folder_state(&SyncState::Off, &r), SyncState::Attention(Reason::SignIn));
    assert_eq!(retry_at(&r.unwrap_err(), 0), None);
    assert!(synced(&a.state()));
    cloud.fail_next("rate_limited");
    let r = a.sync();
    let prev = SyncState::Synced { at: 5 };
    assert_eq!(folder_state(&prev, &r), prev);
    assert!(retry_at(&r.unwrap_err(), 0).unwrap() > now());

    let l = turn_off(&b.home, "k").unwrap().unwrap();
    assert_eq!(l.library, lib);
    assert!(b.home.load().link("k").is_none() && !b.home.state_dir("k").exists() && b.root.join("新.md").exists());

    vfs::create_dir_all(b.home.data.join("sync/k")).unwrap();
    vfs::write(b.home.data.join("sync/k/github.json"), b"{}").unwrap();
    assert!(b.home.other_sync("k"));
    assert!(matches!(turn_on(&b.home, &b.api(), "k", &b.root, "Notes", None), Err(Error::Local(_))));

    let token = a.home.token().unwrap();
    set_switch(&a.home.data, false).unwrap();
    sign_out(&a.home, cloud.clone(), "macos").unwrap();
    assert!(!switched_off(&a.home.data));
    assert!(a.home.token().is_none() && a.home.load().user.is_none() && a.home.load().folders.is_empty());
    let gone = Api { http: cloud.clone(), base: BASE.into(), token: Some(token), app: "x".into() };
    assert!(matches!(gone.me(), Err(Error::Auth(_))));
    set_switch(&a.home.data, false).unwrap();
    sign_in(&a.home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    assert!(!switched_off(&a.home.data));
}

#[test]
fn library_matching_rejoin_merge_and_undo() {
    let t = temp("alike");
    let f = Dir(t.to_path_buf());
    for i in 0..10 { f.write(&format!("{i}.md"), format!("n{i}").as_bytes()).unwrap() }
    let own = f.list().unwrap();
    let own_ref: Vec<&Local> = own.iter().collect();
    let entry = |i: usize, s: &str| Entry { path: format!("{i}.md"), sha: crate::sync_base::blob_sha(s.as_bytes()), size: s.len() as u64 };
    let tree = |same: usize, extra: usize| (0..same).map(|i| entry(i, &format!("n{i}"))).chain((same..10).map(|i| entry(i, "zz"))).chain((10..10 + extra).map(|i| entry(i, "e"))).collect::<Vec<_>>();
    assert!(alike(&t, &own_ref, &tree(6, 0)));
    assert!(!alike(&t, &own_ref, &tree(5, 0)));
    assert!(!alike(&t, &own_ref, &tree(6, 5)));
    assert!(alike(&t, &own_ref, &tree(10, 6)));

    let cloud = Arc::new(FakeCloud::new());
    let (a, b) = (Pc::new(&cloud, "Mac"), Pc::new(&cloud, "PC"));
    a.write(".ohmynote/format.json", r#"{"format":6,"id":"f-1"}"#);
    for i in 0..5 { a.write(&format!("n{i}.md"), &format!("note {i}")) }
    let lib = a.on(None).library;
    assert!(synced(&a.state()));

    b.write(".ohmynote/format.json", "{}");
    let bl = b.on(None);
    assert_eq!((bl.library.as_str(), bl.merge), (lib.as_str(), true));
    assert!(synced(&b.state()));
    assert_eq!(b.files()["n0.md"], "note 0");
    assert_eq!(b.api().libraries().unwrap().len(), 1);

    turn_off(&a.home, "k").unwrap();
    a.write("n0.md", "note 0 updated");
    a.write("new.md", "n");
    let al = a.on(None);
    assert_eq!((al.library.as_str(), al.merge), (lib.as_str(), true));
    assert!(synced(&a.state()));
    assert_eq!(a.api().libraries().unwrap().len(), 1);

    sign_out(&a.home, cloud.clone(), "macos").unwrap();
    assert!(a.home.load().former.is_empty());
    sign_in(&a.home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
    let al2 = a.on(None);
    assert_eq!((al2.library.as_str(), al2.merge), (lib.as_str(), true));
    assert!(synced(&a.state()));

    let free = a.api().libraries().unwrap();
    let free_ref: Vec<&Library> = free.iter().collect();
    let ask = |pc: &Pc| pair(&pc.api(), &[("k".into(), pc.root.to_path_buf(), "Notes".into())], &free_ref).remove("k");
    let same = Pc::new(&cloud, "Preview");
    same.write(".ohmynote/format.json", r#"{"format":6,"id":"f-1"}"#);
    same.write("only-here.md", "x");
    assert_eq!(ask(&same), Some(lib.clone()));
    let copy = Pc::new(&cloud, "Air");
    for i in 0..5 { copy.write(&format!("n{i}.md"), &format!("note {i}")) }
    copy.write("n0.md", "note 0 updated");
    copy.write("new.md", "n");
    assert_eq!(ask(&copy), Some(lib.clone()));
    let other = Pc::new(&cloud, "Other");
    for i in 0..5 { other.write(&format!("o{i}.md"), "x") }
    assert_eq!(ask(&other), None);
    let two = pair(&a.api(), &[("copy".into(), copy.root.to_path_buf(), "Notes".into()), ("same".into(), same.root.to_path_buf(), "Notes".into())], &free_ref);
    assert_eq!((two.get("same"), two.get("copy")), (Some(&lib), None));

    assert_eq!(same.on(None).library, lib);
    assert!(synced(&same.state()));
    assert!(same.files().contains_key("n1.md") && same.files().contains_key("only-here.md"));
    assert_eq!(copy.on(None).library, lib);
    let dl = other.on(None).library;
    assert_ne!(dl, lib);
    let names: Vec<String> = a.api().libraries().unwrap().into_iter().map(|l| l.name).collect();
    assert!(names.contains(&"Notes".to_string()) && names.contains(&"Notes (2)".to_string()), "{names:?}");
    turn_off(&same.home, "k").unwrap();
    let apart = same.on(Some(""));
    assert!(apart.library != lib && apart.library != dl && !apart.merge);
    assert!(a.api().libraries().unwrap().iter().any(|l| l.name == "Notes (3)"));
    turn_off(&a.home, "k").unwrap();
    a.api().remove(&lib).unwrap();
    assert_ne!(a.on(None).library, lib);

    let cloud2 = Arc::new(FakeCloud::new());
    let (m1, m2, m3) = (Pc::new(&cloud2, "Mac"), Pc::new(&cloud2, "PC"), Pc::new(&cloud2, "Ask"));
    m1.write("a.md", "from a");
    m1.write("same.md", "alike");
    m1.write("both.md", "the Mac's");
    let mlib = m1.on(None).library;
    m1.sync().unwrap();

    m3.write("b.md", "from ask");
    m3.on(Some(&mlib));
    assert_eq!(folder_state(&SyncState::Off, &m3.sync()), SyncState::Attention(Reason::FirstChoice));
    assert_eq!(m3.files().len(), 1);
    m3.home.update(|c| c.link_mut("k").unwrap().merge = true).unwrap();
    assert!(synced(&m3.state()));
    m1.sync().unwrap();
    assert_eq!(m1.files().len(), 4);

    m2.write("c.md", "from b");
    m2.write("same.md", "alike");
    m2.write("both.md", "the PC's");
    assert_ne!(m2.on(None).library, mlib);
    m2.sync().unwrap();
    let before = m2.files();
    let (link, shot) = merge_into(&m2.home, &m2.api(), "k", &m2.root, "Notes", &mlib).unwrap();
    assert_eq!((link.library.as_str(), link.merge), (mlib.as_str(), true));
    assert!(synced(&m2.state()));
    m1.sync().unwrap();
    let want: BTreeMap<String, String> = [("a.md", "from a"), ("b.md", "from ask"), ("c.md", "from b"), ("same.md", "alike"), ("both.md", "the Mac's"), ("both (PC).md", "the PC's")]
        .into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    assert_eq!(m2.files(), want);
    assert_eq!(m1.files(), want);
    let aside = temp("aside");
    undo_merge(&m2.home, "k", &m2.root, &shot, |p| std::fs::rename(p, aside.join("Notes"))).unwrap();
    assert!(m2.home.load().link("k").is_none());
    assert_eq!(m2.files(), before);
    assert!(aside.join("Notes/both (PC).md").exists());
}

#[test]
fn conflicts_history_and_same_host_devices() {
    let cloud = Arc::new(FakeCloud::new());
    let (a, b) = (Pc::new(&cloud, "Mac"), Pc::new(&cloud, "PC"));
    a.write("周报.xml", &xml(&["one", "two", "three", "four"]));
    let lib = a.on(None).library;
    a.sync().unwrap();
    b.on(Some(&lib));
    b.sync().unwrap();
    assert!(!crate::objects::recording(&b.root));

    a.write("周报.xml", &xml(&["one", "two (Mac)", "three (Mac)", "four (Mac)"]));
    b.write("周报.xml", &xml(&["one", "two (PC)", "three (PC)", "four (PC)"]));
    b.age("周报.xml", 600);
    a.sync().unwrap();
    let (_, out) = b.sync().unwrap();
    assert_eq!((out.conflicts.len(), b.files().len(), b.home.conflicts("k")), (1, 1, 1));
    assert_eq!(conflict::load(&b.home.data, "k", "周报.xml")[0].1.theirs_device, "Mac");
    assert!(b.files()["周报.xml"].contains("two (PC)"));
    a.sync().unwrap();
    assert_eq!((a.files(), a.home.conflicts("k")), (b.files(), 1));
    let recs = conflict::load(&a.home.data, "k", "周报.xml");
    assert!(recs[0].1.reverse && recs[0].1.theirs_device == "PC", "{:?}", recs[0].1);

    let (f, c) = conflict::load(&b.home.data, "k", "周报.xml").remove(0);
    let both = conflict::apply(b.files()["周报.xml"].as_bytes(), &c, conflict::Pick::Both).unwrap();
    Dir(b.root.to_path_buf()).write("周报.xml", &both).unwrap();
    conflict::resolve(&f).unwrap();
    b.sync().unwrap();
    a.sync().unwrap();
    assert!(a.files()["周报.xml"].contains("two (Mac)") && a.files()["周报.xml"].contains("two (PC)"));
    assert_eq!((a.home.conflicts("k"), b.home.conflicts("k")), (0, 0));

    a.write("周报.xml", &xml(&["one", "2 (Mac)", "3 (Mac)", "4 (Mac)"]));
    b.write("周报.xml", &xml(&["one", "2 (PC)", "3 (PC)", "4 (PC)"]));
    b.age("周报.xml", 600);
    a.sync().unwrap();
    b.sync().unwrap();
    let (f, _) = conflict::load(&b.home.data, "k", "周报.xml").remove(0);
    conflict::resolve(&f).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    let recs = conflict::load(&a.home.data, "k", "周报.xml");
    assert!(recs.len() == 1 && recs[0].1.reverse, "{recs:?}");
    conflict::resolve(&recs[0].0).unwrap();

    b.write("小.xml", &xml(&["one", "two"]));
    b.sync().unwrap();
    a.sync().unwrap();
    b.write("小.xml", &xml(&["one", "two (PC, offline)"]));
    b.age("小.xml", 60);
    a.write("小.xml", &xml(&["one", "two (Mac)"]));
    a.sync().unwrap();
    let (_, out) = b.sync().unwrap();
    assert_eq!((out.conflicts.len(), b.home.conflicts("k")), (1, 1));
    assert!(b.files()["小.xml"].contains("two (PC, offline)"));

    crate::objects::enable(&b.root, Some(crate::objects::Setup { retention_days: 0, pages: Default::default() }));
    a.write("在线.xml", &xml(&["one", "two"]));
    a.sync().unwrap();
    b.sync().unwrap();
    b.write("在线.xml", &xml(&["one", "two (PC)"]));
    b.age("在线.xml", 60);
    a.write("在线.xml", &xml(&["one", "two (Mac)"]));
    a.sync().unwrap();
    let (_, out) = b.sync().unwrap();
    assert!(out.conflicts.is_empty() && b.files()["在线.xml"].contains("two (Mac)") && !b.files()["在线.xml"].contains("two (PC)"));
    assert!(history(&b.root, "在线.xml").iter().any(|t| t.contains("two (PC)")));
    a.sync().unwrap();
    a.write("在线.xml", &xml(&["one", "two (Mac 2)"]));
    a.sync().unwrap();
    b.write("在线.xml", &xml(&["one", "two (PC 2)"]));
    assert!(b.sync().unwrap().1.conflicts.is_empty());
    assert!(history(&b.root, "在线.xml").iter().any(|t| t.contains("two (Mac 2)")));
    a.sync().unwrap();
    assert!(a.files()["在线.xml"].contains("two (PC 2)"));
    a.write("在线.xml", &xml(&["one", "two (Mac 3)"]));
    b.write("在线.xml", &xml(&["one", "two (PC 3)"]));
    b.age("在线.xml", 600);
    a.sync().unwrap();
    assert!(b.sync().unwrap().1.conflicts.is_empty() && b.files()["在线.xml"].contains("two (Mac 3)"));

    let cloud2 = Arc::new(FakeCloud::new());
    let (h1, h2) = (Pc::with_id(&cloud2, "sida-m5-pro", "app"), Pc::with_id(&cloud2, "sida-m5-pro", "cli"));
    h1.write("周报.xml", &xml(&["one", "two", "three", "four"]));
    let hlib = h1.on(None).library;
    h1.sync().unwrap();
    h2.on(Some(&hlib));
    h2.sync().unwrap();
    h2.write("周报.xml", &xml(&["one", "two (cli)", "three", "four"]));
    h2.age("周报.xml", 60);
    h1.write("周报.xml", &xml(&["one", "two (app)", "three", "four"]));
    h1.sync().unwrap();
    let (_, out) = h2.sync().unwrap();
    let cur = h2.files()["周报.xml"].clone();
    let rec: Vec<String> = conflict::all(&h2.home.data, "k").into_iter().map(|(_, c)| String::from_utf8_lossy(&c.theirs).into_owned()).collect();
    assert!(cur.contains("two (cli)") && rec.iter().any(|t| t.contains("two (app)")) || cur.contains("two (app)") && rec.iter().any(|t| t.contains("two (cli)")), "{out:?}\n{cur}\n{rec:?}");
    for (p, _) in conflict::all(&h2.home.data, "k") { conflict::resolve(&p).unwrap(); }
    h1.sync().unwrap();
    for (p, _) in conflict::all(&h1.home.data, "k") { conflict::resolve(&p).unwrap(); }

    crate::objects::enable(&h2.root, Some(crate::objects::Setup { retention_days: 0, pages: Default::default() }));
    h2.write("周报.xml", &xml(&["one", "two (b)", "three (b)", "four (b)"]));
    h2.age("周报.xml", 600);
    h1.write("周报.xml", &xml(&["one", "two (a)", "three (a)", "four (a)"]));
    h1.sync().unwrap();
    let (_, out) = h2.sync().unwrap();
    assert!(out.conflicts.is_empty() && h2.home.conflicts("k") == 0 && h2.files()["周报.xml"].contains("two (a)"));
    h1.sync().unwrap();
    assert_eq!((h1.files(), h1.home.conflicts("k")), (h2.files(), 0));
}

#[test]
fn borrowed_assets_obsidian_vault_and_empty_folders() {
    let own = temp("own");
    Dir(own.to_path_buf()).write("n.md", b"![](/Users/x/Oh My Notes/.assets/p.png)").unwrap();
    assert!(crate::store::Store::borrowed_assets_at(&own).unwrap().is_empty() && !own.join(".assets").exists());

    let cloud = Arc::new(FakeCloud::new());
    let (mut a, b) = (Pc::new(&cloud, "Mac"), Pc::new(&cloud, "PC"));
    let outer = a.root.to_path_buf();
    Dir(outer.clone()).write(".ohmynote/format.json", b"{\"format\":6}").unwrap();
    for f in [".assets/a b.png", ".assets/unused.png", ".assets/files/u1/说明.pdf"] { Dir(outer.clone()).write(f, f.as_bytes()).unwrap() }
    let _outer = std::mem::replace(&mut a.root, vfs::TestDir::alias(outer.join("Han Meimei")));
    a.write(".ohmynote/format.json", "{\"format\":6}");
    a.write("Signals & Clocks/Clock.md", "![](/Users/x/Documents/Oh My Notes/.assets/a%20b.png)\n\n[说明](../../.assets/files/u1/说明.pdf)\n");
    let here = a.files();
    let lib = a.on(None).library;
    assert!(synced(&a.state()));
    b.on(Some(&lib));
    assert!(synced(&b.state()));
    let got = b.files();
    assert_eq!(got.get(".assets/a b.png").map(String::as_str), Some(".assets/a b.png"));
    assert_eq!(got.get(".assets/files/u1/说明.pdf").map(String::as_str), Some(".assets/files/u1/说明.pdf"));
    assert!(!got.contains_key(".assets/unused.png"));
    assert_eq!(got["Signals & Clocks/Clock.md"], here["Signals & Clocks/Clock.md"]);
    let (_, out) = a.sync().unwrap();
    assert!(out.uploaded.is_empty() && out.downloaded.is_empty());
    Dir(outer.clone()).write(".assets/a b.png", b"redrawn").unwrap();
    assert!(synced(&a.state()) && synced(&b.state()) && b.files()[".assets/a b.png"] == "redrawn" && a.files() == here);
    b.write("Signals & Clocks/Clock.md", "![](/Users/x/Documents/Oh My Notes/.assets/a%20b.png)\n\n[说明](../../.assets/files/u1/说明.pdf)\n\nmore\n");
    assert!(synced(&b.state()) && synced(&a.state()) && a.files()["Signals & Clocks/Clock.md"].ends_with("more\n"));
    assert!(!a.root.join(".assets/a b.png").exists() && !a.root.join(".assets/files").exists());
    vfs::remove_file(b.root.join(".assets/files/u1/说明.pdf")).unwrap();
    assert!(synced(&b.state()) && synced(&a.state()) && synced(&a.state()) && synced(&b.state()));
    assert!(outer.join(".assets/files/u1/说明.pdf").exists() && b.files().contains_key(".assets/files/u1/说明.pdf"));
    vfs::remove_file(outer.join(".assets/a b.png")).unwrap();
    assert!(synced(&a.state()) && synced(&b.state()) && !b.files().contains_key(".assets/a b.png") && outer.join(".assets/unused.png").exists());

    let cloud2 = Arc::new(FakeCloud::new());
    let (va, vb) = (Pc::new(&cloud2, "VMac"), Pc::new(&cloud2, "VPC"));
    let png: Vec<u8> = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0u8, 1, 2, 255, 254]].concat();
    va.write(".obsidian/app.json", r#"{"attachmentFolderPath":"attachments"}"#);
    va.write(".obsidian/workspace.json", "{}");
    va.write(".obsidian/plugins/p/main.js", "x");
    va.write("Notes/Page.md", "# Page\n\n![](../attachments/a%20b.png)\n\n![[shot.png]]\n");
    Dir(va.root.to_path_buf()).write("attachments/a b.png", &png).unwrap();
    Dir(va.root.to_path_buf()).write("attachments/shot.png", &png[..6]).unwrap();
    va.write("attachments/paper.pdf", "%PDF-1.4");
    va.write("Notes/old.markdown", "old");
    va.write("node_modules/x/logo.png", "no");
    va.write("tools/run.sh", "no");
    for d in ["空", "项目/子文件夹", ".hidden", "node_modules"] { vfs::create_dir_all(va.root.join(d)).unwrap() }
    va.write("项目/.DS_Store", "finder");
    let vlib = va.on(None).library;
    assert!(synced(&va.state()));
    vb.on(Some(&vlib));
    assert!(synced(&vb.state()));
    let vgot = vb.files_raw();
    assert_eq!(vgot["attachments/a b.png"], png);
    assert_eq!(vgot["attachments/shot.png"], png[..6]);
    for p in ["attachments/paper.pdf", "Notes/old.markdown", ".obsidian/app.json", "Notes/Page.md"] { assert!(vgot.contains_key(p), "{p}") }
    for p in [".obsidian/workspace.json", ".obsidian/plugins/p/main.js", "node_modules/x/logo.png", "tools/run.sh"] { assert!(!vgot.contains_key(p), "{p}") }
    let mut s = crate::store::Store::open_at(vb.root.to_path_buf()).unwrap();
    let page = s.list().into_iter().find(|e| e.meta.rel == "Notes/Page.md").expect("listed").id;
    let srcs = s.load(&page).unwrap().asset_sources();
    assert_eq!(srcs.len(), 2, "{srcs:?}");
    for src in &srcs { assert!(crate::paths::resolve(src, &vb.root.join("Notes")).is_file(), "{src}"); }
    drop(s);
    va.write("attachments/new.webp", "webp");
    assert!(synced(&va.state()) && synced(&vb.state()) && vb.files_raw()["attachments/new.webp"] == b"webp");

    for d in ["空", "项目/子文件夹"] { assert!(vb.root.join(d).is_dir(), "{d}") }
    for d in [".hidden", "node_modules"] { assert!(!vb.root.join(d).exists(), "{d}") }
    assert!(!vb.root.join("空").join(engine::FOLDER_MARK).exists() && !va.root.join("空").join(engine::FOLDER_MARK).exists());
    assert_eq!(vfs::read_dir(vb.root.join("空")).unwrap().count(), 0);
    va.write("空/页.md", "p");
    assert!(synced(&va.state()) && synced(&vb.state()) && vb.files_raw()["空/页.md"] == b"p");
    vfs::remove_file(va.root.join("空/页.md")).unwrap();
    assert!(synced(&va.state()) && synced(&vb.state()) && vb.root.join("空").is_dir() && !vb.root.join("空/页.md").exists());
    vfs::write(vb.root.join("空/.DS_Store"), "finder").unwrap();
    vfs::remove_dir_all(va.root.join("空")).unwrap();
    assert!(synced(&va.state()) && synced(&vb.state()) && !vb.root.join("空").exists());
    vfs::create_dir_all(vb.root.join("新文件夹")).unwrap();
    assert!(synced(&vb.state()) && synced(&va.state()) && va.root.join("新文件夹").is_dir());
    vfs::remove_dir_all(va.root.join("项目")).unwrap();
    assert!(synced(&va.state()) && synced(&vb.state()) && !vb.root.join("项目").exists());
}

#[test]
fn self_hosted_connections_pairing_and_sync() {
    let key = "qk_abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstu";
    let want = Connection { base: "https://sync.example.workers.dev".into(), secret: key.into() };
    for s in [
        format!("https://sync.example.workers.dev/pair#{key}"),
        format!("  https://Sync.example.workers.dev/pair/#{key}\n"),
        format!("sync.example.workers.dev/pair#{key}"),
        format!("https://sync.example.workers.dev {key}"),
        want.app_link(),
        want.link(),
        want.app_link().replacen("ohmynotes://", "ohmynote://", 1),
    ] { assert_eq!(Connection::parse(&s), Some(want.clone()), "{s}"); }
    assert!(want.app_link().starts_with("ohmynotes://open?view=sync&connect=https%3A%2F%2F"));
    assert_eq!(Connection::parse("http://localhost:8787/pair#qk_local_dev_key_000000").map(|c| c.base), Some("http://localhost:8787".into()));
    for bad in ["http://evil.example/pair#qk_aaaaaaaaaaaaaaaaaaaa", "https://x.example/pair#short", "https://x.example/pair#qk_aaaaaaaa<script>aaaaaaa", "javascript:alert(1)#qk_aaaaaaaaaaaaaaaaaaaa", "https://x.example", "", "a b c"] {
        assert_eq!(Connection::parse(bad), None, "{bad}");
    }
    assert!(!format!("{want:?}").contains(key));
    for (s, base) in [("https://sync.example.workers.dev", "https://sync.example.workers.dev"), (" sync.example.workers.dev/ ", "https://sync.example.workers.dev"), ("https://sync.example.com/pair", "https://sync.example.com"), ("https://sync.example.com/pair#", "https://sync.example.com")] {
        assert_eq!(Connection::address_only(s).as_deref(), Some(base), "{s}");
    }
    for not in ["", "hello", "a b.example", "https://api.ohmynotes.example", "https://x.example/pair#short", &want.link(), "javascript:alert(1)"] {
        assert_eq!(Connection::address_only(not), None, "{not}");
    }

    let data = temp("known");
    assert!(known_servers(&data).is_empty() && selected(&data).is_none());
    for h in ["sync.example.workers.dev", "sync.example.com", "api.ohmynotes.example"] {
        let d = data.join("cloud").join(h);
        vfs::create_dir_all(&d).unwrap();
        vfs::write(d.join("config.json"), b"{}").unwrap();
    }
    let k = known_servers(&data);
    assert_eq!(k.len(), 2);
    assert!(k.contains(&"https://sync.example.workers.dev".to_string()) && k.contains(&"https://sync.example.com".to_string()));
    select(&data, Some("https://sync.example.com/")).unwrap();
    assert_eq!(selected(&data).as_deref(), Some("https://sync.example.com"));
    select(&data, None).unwrap();
    select(&data, None).unwrap();
    assert_eq!((selected(&data), last_own(&data).as_deref()), (None, Some("https://sync.example.com")));
    assert_eq!(known_servers(&data)[0], "https://sync.example.com");
    assert!(is_official("https://api.ohmynotes.example") && is_official("https://staging.api.ohmynotes.example") && !is_official("https://sync.example.workers.dev"));
    assert!(Home::at(&data, "https://sync.example.workers.dev").self_hosted());

    let cloud = Arc::new(FakeCloud::self_hosted("qk_the_server_key_000000000000"));
    let c = Connection::parse(&format!("{BASE}/pair#qk_the_server_key_000000000000")).unwrap();
    let hd_a = temp("self-a");
    let a = Pc { home: Home::at(&hd_a, BASE), _home: hd_a, cloud: cloud.clone(), root: temp("self-a-root"), name: "a".into(), id: "id-a".into() };
    assert_eq!(connect_in(&a.home, cloud.clone(), &c, "macos").unwrap().plan, "self");
    assert!(a.home.token().is_some());

    let hd_b = temp("self-b");
    let b = Pc { home: Home::at(&hd_b, BASE), _home: hd_b, cloud: cloud.clone(), root: temp("self-b-root"), name: "b".into(), id: "id-b".into() };
    let wrong = Connection { base: BASE.into(), secret: "qk_not_it_0000000000000000".into() };
    assert!(matches!(connect_in(&b.home, cloud.clone(), &wrong, "macos"), Err(Error::Auth(_))) && b.home.token().is_none());
    let code = a.api().pair_code().unwrap();
    assert_eq!(Connection::parse(&code.link).unwrap().secret, code.code);
    connect_in(&b.home, cloud.clone(), &Connection { base: BASE.into(), secret: code.code.clone() }, "ios").unwrap();
    let c3_dir = temp("self-c");
    let c3 = Home::at(&c3_dir, BASE);
    assert!(connect_in(&c3, cloud.clone(), &Connection { base: BASE.into(), secret: code.code }, "ios").is_err());
    let rotated = a.api().rotate_key().unwrap();
    assert!(connect_in(&c3, cloud.clone(), &c, "ios").is_err());
    connect_in(&c3, cloud.clone(), &Connection { base: BASE.into(), secret: rotated.key }, "ios").unwrap();
    assert!(b.home.api(cloud.clone(), "ios").me().is_ok());
    let official = Arc::new(FakeCloud::new());
    assert!(connect_in(&Home::at(&temp("self-d"), BASE), official, &c, "macos").is_err());

    a.write("note.md", "hello from a");
    let lib = a.on(None).library;
    assert!(synced(&a.state()));
    b.on(Some(&lib));
    assert!(synced(&b.state()) && b.files().get("note.md").map(String::as_str) == Some("hello from a"));
    b.write("note.md", "edited on b");
    assert!(synced(&b.state()) && synced(&a.state()) && a.files().get("note.md").map(String::as_str) == Some("edited on b"));
}

#[test]
fn first_upload_batches_live_changes_pause_and_bases() {
    use std::sync::atomic::Ordering::SeqCst;
    let cloud = Arc::new(FakeCloud::new());
    let a = Pc::new(&cloud, "Mac");
    for i in 0..10 { a.write(&format!("n{i}.md"), &"x".repeat(1000 + i)); }
    a.on(None);
    let seen = RefCell::new(vec![]);
    let r = sync_folder(&a.run(), &a.link(), &|| false, &|p, d, t, bytes| if p == Phase::FirstUpload { seen.borrow_mut().push((d, t, bytes)) });
    assert!(synced(&folder_state(&SyncState::Off, &r)));
    let s = seen.borrow();
    assert_eq!((s.first().map(|x| (x.0, x.1)), s.last().map(|x| x.0)), (Some((0, 10)), Some(10)));
    assert!(s.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].2.unwrap().0 <= w[1].2.unwrap().0));
    assert!(s.iter().filter(|x| x.0 > 0 && x.0 < 10).count() >= 3);

    let cloud2 = Arc::new(FakeCloud::new());
    let (u1, u2) = (Pc::new(&cloud2, "Mac"), Pc::new(&cloud2, "PC"));
    for i in 0..120 { u1.write(&format!("d{}/f{i:04}.md", i / 10), &format!("# 第 {i} 篇\n\n第一段\n\n第二段\n")); }
    let lib2 = u1.on(None).library;
    let seen2 = RefCell::new(vec![]);
    let stop = std::cell::Cell::new(false);
    let r = sync_folder(&u1.run(), &u1.link(), &|| stop.get(), &|p, d, t, _| if p == Phase::FirstUpload { seen2.borrow_mut().push((d, t)); if d >= 50 { stop.set(true) } });
    assert_eq!(folder_state(&SyncState::Off, &r), SyncState::Paused { done: 50, total: 120 });
    let steady = |v: &[(u64, u64)], total: u64| v.first() == Some(&(0, total)) && v.windows(2).all(|w| w[0].0 <= w[1].0) && v.iter().all(|x| x.1 == total) && v.iter().any(|x| x.0 > 0 && x.0 < 50);
    assert!(steady(&seen2.borrow(), 120) && seen2.borrow().contains(&(50, 120)));
    seen2.borrow_mut().clear();
    let r = sync_folder(&u1.run(), &u1.link(), &|| false, &|p, d, t, _| if p == Phase::FirstUpload { seen2.borrow_mut().push((d, t)) });
    assert!(synced(&folder_state(&SyncState::Off, &r)));
    assert!(steady(&seen2.borrow(), 70) && seen2.borrow().contains(&(50, 70)) && seen2.borrow().last() == Some(&(70, 70)));
    let bases = u1.home.state_dir("k").join("base");
    for (p, text) in u1.files() { assert!(bases.join(crate::remote::blob_sha(text.as_bytes())).fs_is_file(), "no base for {p}") }
    u2.on(Some(&lib2));
    assert!(synced(&u2.state()) && u2.files().len() == 120);
    u1.write("d0/f0007.md", "# 第 7 篇\n\n第一段，Mac 改的\n\n第二段\n");
    u2.write("d0/f0007.md", "# 第 7 篇\n\n第一段\n\n第二段，PC 改的\n");
    assert!(synced(&u2.state()) && synced(&u1.state()));
    assert_eq!(u1.files()["d0/f0007.md"], "# 第 7 篇\n\n第一段，Mac 改的\n\n第二段，PC 改的\n");

    let cloud3 = Arc::new(FakeCloud::new());
    let (l1, l2) = (Pc::new(&cloud3, "Windows"), Pc::new(&cloud3, "Mac"));
    for i in 0..150 { l1.write(&format!("笔记{i:03}.md"), &format!("第 {i} 篇 {}", "字".repeat(200))) }
    let lib3 = l1.on(None).library;
    let http = Pausing::new(&cloud3, "/v1/objects/upload", 1);
    let pstop = http.stop.clone();
    let r = sync_folder(&Run { http: http.clone(), stop: Some(pstop.clone()), ..l1.run() }, &l1.link(), &|| pstop.load(SeqCst), &|_, _, _, _| {});
    let t = http.pressed.lock().unwrap().expect("pressed");
    assert!(matches!(r, Ok((Done::Paused { done: 50, total: 150 }, _))) && t.elapsed() < std::time::Duration::from_secs(1));
    let before: HashSet<String> = http.uploaded.lock().unwrap().iter().cloned().collect();
    assert!(!before.is_empty());
    let again = Pausing::new(&cloud3, "/v1/objects/upload", usize::MAX);
    let r = sync_folder(&Run { http: again.clone(), stop: Some(again.stop.clone()), ..l1.run() }, &l1.link(), &|| false, &|_, _, _, _| {});
    assert!(synced(&folder_state(&SyncState::Off, &r)));
    assert!(again.uploaded.lock().unwrap().iter().all(|s| !before.contains(s)));
    l2.on(Some(&lib3));
    assert!(synced(&l2.state()) && l1.files() == l2.files());

    let cloud4 = Arc::new(FakeCloud::new());
    let (m1, m2) = (Pc::new(&cloud4, "Win"), Pc::new(&cloud4, "Mac"));
    for i in 0..150 { m1.write(&format!("笔记{i:03}.md"), &format!("第 {i} 篇")) }
    let lib4 = m1.on(None).library;
    let seen4 = RefCell::new(vec![]);
    let changed = std::cell::Cell::new(false);
    let r = sync_folder(&m1.run(), &m1.link(), &|| false, &|p, d, t, bytes| if p == Phase::FirstUpload {
        seen4.borrow_mut().push((d, t, bytes));
        if d >= 50 && !changed.replace(true) {
            for i in 100..110 { vfs::remove_file(m1.root.join(format!("笔记{i:03}.md"))).unwrap() }
            m1.write("笔记000.md", "改过");
            for i in 0..5 { m1.write(&format!("新{i}.md"), "新") }
        }
    });
    assert!(synced(&folder_state(&SyncState::Off, &r)));
    let seen4 = seen4.into_inner();
    assert_eq!((seen4.first().map(|s| s.1), seen4.last().map(|s| (s.0, s.1))), (Some(150), Some((145, 145))));
    let parts: Vec<f64> = seen4.iter().filter_map(|(_, _, b)| b.map(|(x, y)| x as f64 / y.max(1) as f64)).collect();
    assert!(parts.windows(2).all(|w| w[1] >= w[0]));
    m2.on(Some(&lib4));
    assert!(synced(&m2.state()) && m1.files() == m2.files());
    assert_eq!(m2.files().get("笔记000.md").map(String::as_str), Some("改过"));
    assert!(!m2.files().contains_key("笔记105.md") && m2.files().contains_key("新4.md"));
}

#[test]
fn parallel_upload_drop_and_relogin_resume() {
    let shared_root = temp("par-up-src");
    let dir = Dir(shared_root.to_path_buf());
    for i in 0..45 { dir.write(&format!("n{i:02}.md"), format!("{i:02}").repeat(450 * 1024).as_bytes()).unwrap(); }
    let make = |cloud: &Arc<FakeCloud>, name: &str| {
        let hd = temp(&format!("{name}-home"));
        let pc = Pc { home: Home::at(&hd, BASE), _home: hd, cloud: cloud.clone(), root: vfs::TestDir::alias(shared_root.to_path_buf()), name: name.into(), id: format!("id-{name}") };
        sign_in(&pc.home, cloud.clone(), "fake:a@example.com", "macos").unwrap();
        pc
    };

    let c1 = Arc::new(FakeCloud::new());
    let (a1, b1) = (make(&c1, "Mac1"), Pc::new(&c1, "PC1"));
    let lib1 = a1.on(None).library;
    let crowd = Crowd::new(&c1, "/v1/objects/upload", 0);
    let seen = RefCell::new(vec![]);
    let r = sync_folder(&Run { http: crowd.clone(), ..a1.run() }, &a1.link(), &|| false, &|p, d, t, b| if p == Phase::FirstUpload { seen.borrow_mut().push((d, t, b.unwrap().0)) });
    assert!(synced(&folder_state(&SyncState::Off, &r)), "{r:?}");
    let log = crowd.log();
    let ups = log.iter().filter(|r| r.as_str() == "objects/upload").count();
    assert!(ups >= 8 && crowd.most() > 1 && crowd.most() <= super::super::client::UPLOAD_PARALLEL, "ups={ups} most={}", crowd.most());
    let commit = log.iter().rposition(|r| r.ends_with("/commit")).expect("commit");
    assert!(log.iter().rposition(|r| r == "objects/upload").unwrap() < commit);
    let s = seen.borrow();
    assert!(s.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].2 <= w[1].2) && s.last().map(|x| (x.0, x.1)) == Some((45, 45)));
    b1.on(Some(&lib1));
    assert!(synced(&b1.state()) && b1.files() == a1.files());

    let c2 = Arc::new(FakeCloud::new());
    let (a2, b2) = (make(&c2, "Mac2"), Pc::new(&c2, "PC2"));
    let lib2 = a2.on(None).library;
    let drop2 = Crowd::new(&c2, "/v1/objects/upload", 3);
    assert!(matches!(sync_folder(&Run { http: drop2.clone(), ..a2.run() }, &a2.link(), &|| false, &|_, _, _, _| {}), Err(Error::Offline(_))));
    let log2 = drop2.log();
    assert!(!log2.iter().any(|r| r.ends_with("/commit")));
    let sent2 = log2.iter().filter(|r| r.as_str() == "objects/upload").count();
    assert!(sent2 < 12, "{sent2}");
    let again2 = Crowd::new(&c2, "/v1/objects/upload", 0);
    let r = sync_folder(&Run { http: again2.clone(), ..a2.run() }, &a2.link(), &|| false, &|_, _, _, _| {});
    assert!(synced(&folder_state(&SyncState::Off, &r)));
    assert!(again2.log().iter().filter(|r| r.as_str() == "objects/upload").count() < 12 + 1 - sent2.min(12));
    b2.on(Some(&lib2));
    assert!(synced(&b2.state()) && b2.files() == a2.files());

    let c3 = Arc::new(FakeCloud::new());
    let (a3, b3) = (make(&c3, "Mac3"), Pc::new(&c3, "PC3"));
    let lib3 = a3.on(None).library;
    let drop3 = Crowd::new(&c3, "/v1/objects/upload", 3);
    assert!(matches!(sync_folder(&Run { http: drop3.clone(), ..a3.run() }, &a3.link(), &|| false, &|_, _, _, _| {}), Err(Error::Offline(_))));
    let sent3 = drop3.log().iter().filter(|r| r.as_str() == "objects/upload").count();
    sign_out(&a3.home, c3.clone(), "macos").unwrap();
    sign_in(&a3.home, c3.clone(), "fake:a@example.com", "macos").unwrap();
    assert_eq!((a3.on(None).library.as_str(), a3.api().libraries().unwrap().len()), (lib3.as_str(), 1));
    let again3 = Crowd::new(&c3, "/v1/objects/upload", 0);
    let r = sync_folder(&Run { http: again3.clone(), ..a3.run() }, &a3.link(), &|| false, &|_, _, _, _| {});
    assert!(synced(&folder_state(&SyncState::Off, &r)));
    assert!(again3.log().iter().filter(|r| r.as_str() == "objects/upload").count() < 12 + 1 - sent3.min(12));
    b3.on(Some(&lib3));
    assert!(synced(&b3.state()) && b3.files() == a3.files());
}

#[test]
fn first_download_batches_cut_power_cut_slow_link_and_chunked_export() {
    let cloud = Arc::new(FakeCloud::new());
    let a = Pc::new(&cloud, "Mac");
    let n = crate::remote::engine::BATCH_COUNT + 50;
    let pic = |i: usize| { let mut v = vec![i as u8; 40 * 1024]; v[0] = 0x89; v[1] = (i >> 8) as u8; v };
    let f = Dir(a.root.to_path_buf());
    for i in 0..n { f.write(&format!(".assets/p{i:03}.png"), &pic(i)).unwrap() }
    let lib = a.on(None).library;
    assert!(synced(&a.state()));
    let join = |name: &str| {
        let b = Pc::new(&cloud, name);
        b.write(".ohmynote/format.json", "{}");
        b.home.update(|c| c.folders.push(Link { key: "k".into(), path: b.root.to_path_buf(), library: lib.clone(), merge: true, paused: false, apart: false })).unwrap();
        b
    };

    let b_cut = join("Cut");
    let flaky_cut = Arc::new(Flaky { cloud: cloud.clone(), cut: HashSet::new(), asked: Default::default(), slow: usize::MAX });
    let run_cut = Run { http: flaky_cut.clone(), ..b_cut.run() };
    let cut = Cut { dir: Dir(b_cut.root.to_path_buf()), n: 2, calls: Default::default() };
    assert!(sync_in(&run_cut, &b_cut.link(), &cut, false, &|| false, &|_, _, _, _| {}).is_err());
    let writing = State::load(&b_cut.home.state_dir("k")).unwrap().writing;
    let second: HashSet<String> = writing.iter().map(|p| crate::remote::blob_sha(&vfs::read(a.root.join(p)).unwrap())).collect();
    let first: HashSet<String> = flaky_cut.asked.lock().unwrap().iter().flatten().filter(|s| !second.contains(*s)).cloned().collect();
    assert!(writing.len() > 1 && !first.is_empty());
    let mut lost = writing.iter();
    let (gone, torn) = (lost.next().unwrap().clone(), lost.next().unwrap().clone());
    vfs::remove_file(b_cut.root.join(&gone)).unwrap();
    vfs::write(b_cut.root.join(&torn), b"\x89half").unwrap();
    flaky_cut.asked.lock().unwrap().clear();
    let r = sync_in(&run_cut, &b_cut.link(), &Dir(b_cut.root.to_path_buf()), false, &|| false, &|_, _, _, _| {});
    assert!(synced(&folder_state(&SyncState::Off, &r)), "{r:?}");
    let again_set: HashSet<String> = flaky_cut.asked.lock().unwrap().iter().flatten().cloned().collect();
    assert!(second.is_subset(&again_set) && first.is_disjoint(&again_set));
    assert!(State::load(&b_cut.home.state_dir("k")).unwrap().writing.is_empty());
    let all_cut = b_cut.files_raw();
    for i in 0..n { assert_eq!(all_cut[&format!(".assets/p{i:03}.png")], pic(i)) }
    assert!(!all_cut.keys().any(|p| p.ends_with(".tmp")));

    for i in 0..30 { a.write(&format!("文档{i:02}.md"), &format!("第 {i} 篇")) }
    assert!(synced(&a.state()));

    let b_slow = join("Slow");
    let slow = Arc::new(Flaky { cloud: cloud.clone(), cut: HashSet::new(), asked: Default::default(), slow: 3 });
    let r = sync_folder(&Run { http: slow.clone(), ..b_slow.run() }, &b_slow.link(), &|| false, &|_, _, _, _| {});
    assert!(synced(&folder_state(&SyncState::Off, &r)), "{r:?}");
    assert_eq!(b_slow.files_raw().keys().filter(|p| p.ends_with(".png")).count(), n);
    let asked_slow = slow.asked.lock().unwrap();
    assert!(!asked_slow.is_empty() && asked_slow.iter().all(|s| s.len() <= 3));

    let big: Vec<u8> = (0..36 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    f.write(".assets/录像.mov", &big).unwrap();
    assert!(synced(&a.state()));

    let b_net = join("Net");
    let cut_shas = (n - 50..n).map(|i| crate::remote::blob_sha(&pic(i))).collect();
    let flaky = Arc::new(Flaky { cloud: cloud.clone(), cut: cut_shas, asked: Default::default(), slow: usize::MAX });
    let seen = RefCell::new(vec![]);
    let r = sync_folder(&Run { http: flaky.clone(), ..b_net.run() }, &b_net.link(), &|| false, &|p, d, t, _| if p == Phase::FirstDownload { seen.borrow_mut().push((d, t)) });
    assert_eq!(folder_state(&SyncState::Syncing { phase: Phase::FirstDownload, done: 0, total: 0, bytes: None }, &r), SyncState::Offline);
    let partial = b_net.files_raw();
    let pics = partial.keys().filter(|p| p.ends_with(".png")).count();
    assert!(pics > 0 && pics < n, "{pics}");
    for (p, bytes) in &partial { if let Some(i) = p.strip_prefix(".assets/p").and_then(|s| s.strip_suffix(".png")) { assert_eq!(bytes, &pic(i.parse().unwrap())) } }
    let total = n + 32;
    assert_eq!((partial.keys().filter(|p| p.ends_with(".md")).count(), seen.borrow().first().map(|s| s.1)), (30, Some(total as u64)));
    assert!(flaky.asked.lock().unwrap().iter().all(|s| s.len() * 40 * 1024 <= api::MAX_BATCH_BYTES as usize));
    let had: HashSet<String> = partial.iter().filter(|(p, _)| *p != ".ohmynote/format.json").map(|(_, b)| crate::remote::blob_sha(b)).collect();
    let again = Arc::new(Flaky { cloud: cloud.clone(), cut: HashSet::new(), asked: Default::default(), slow: usize::MAX });
    seen.borrow_mut().clear();
    let r = sync_folder(&Run { http: again.clone(), ..b_net.run() }, &b_net.link(), &|| false, &|p, d, t, _| if p == Phase::FirstDownload { seen.borrow_mut().push((d, t)) });
    assert!(synced(&folder_state(&SyncState::Off, &r)), "{r:?}");
    assert!(again.asked.lock().unwrap().iter().flatten().all(|s| !had.contains(s)));
    assert_eq!(seen.borrow().last(), Some(&(total as u64, total as u64)));
    let all = b_net.files_raw();
    assert_eq!((all[".assets/录像.mov"].as_slice(), all.keys().filter(|p| p.ends_with(".png")).count(), all["文档07.md"].as_slice()), (big.as_slice(), n, "第 7 篇".as_bytes()));
    assert!(!all.keys().any(|p| p.ends_with(".tmp")));

    let dest = temp("export");
    assert_eq!(download_to(&a.run(), &lib, None, &dest).unwrap(), total);
    assert_eq!(vfs::read(dest.join(".assets/录像.mov")).unwrap(), big);
    assert_eq!(vfs::read_to_string(dest.join("文档07.md")).unwrap(), "第 7 篇");
}

#[test]
fn first_download_parallel_pause_and_pipelined() {
    use std::sync::atomic::Ordering::SeqCst;
    let cloud = Arc::new(FakeCloud::new());
    let a = Pc::new(&cloud, "Mac");
    let pic = |i: usize| { let mut v = vec![i as u8; 100 * 1024]; v[0] = 0x89; v[1] = (i >> 8) as u8; v };
    let f = Dir(a.root.to_path_buf());
    for i in 0..300 { f.write(&format!(".assets/p{i:03}.png"), &pic(i)).unwrap() }
    a.write("周报.md", "a");
    let lib = a.on(None).library;
    assert!(synced(&a.state()));
    let join = |c: &Arc<FakeCloud>, l: &str, name: &str| {
        let b = Pc::new(c, name);
        b.write(".ohmynote/format.json", "{}");
        b.home.update(|cfg| cfg.folders.push(Link { key: "k".into(), path: b.root.to_path_buf(), library: l.into(), merge: true, paused: false, apart: false })).unwrap();
        b
    };

    let b1 = join(&cloud, &lib, "Par");
    let crowd = Crowd::new(&cloud, "/v1/objects/batch", 0);
    let r = sync_folder(&Run { http: crowd.clone(), ..b1.run() }, &b1.link(), &|| false, &|_, _, _, _| {});
    assert!(synced(&folder_state(&SyncState::Off, &r)), "{r:?}");
    assert_eq!(b1.files_raw().keys().filter(|p| p.ends_with(".png")).count(), 300);
    let most = crowd.most();
    assert!(most > 4.min(super::super::client::PARALLEL - 1) && most <= super::super::client::PARALLEL, "{most}");

    let b2 = join(&cloud, &lib, "Pause");
    let http = Pausing::new(&cloud, "/v1/objects/batch", 1);
    let stop = http.stop.clone();
    let r = sync_folder(&Run { http: http.clone(), stop: Some(stop.clone()), ..b2.run() }, &b2.link(), &|| stop.load(SeqCst), &|_, _, _, _| {});
    assert!(matches!(r, Ok((Done::Paused { .. }, _))), "{r:?}");
    assert!(b2.files_raw().keys().filter(|p| p.ends_with(".png")).count() < 300);
    b2.write("路上写的.md", "新");
    let again = Pausing::new(&cloud, "/v1/objects/batch", usize::MAX);
    let r = sync_folder(&Run { http: again.clone(), stop: Some(again.stop.clone()), ..b2.run() }, &b2.link(), &|| false, &|_, _, _, _| {});
    assert!(synced(&folder_state(&SyncState::Off, &r)), "{r:?}");
    assert_eq!(b2.files_raw().keys().filter(|p| p.ends_with(".png")).count(), 300);
    assert!(synced(&a.state()));
    assert_eq!(a.files_raw().get("路上写的.md").map(Vec::as_slice), Some("新".as_bytes()));

    struct Asked { cloud: Arc<FakeCloud>, shas: std::sync::Mutex<Vec<String>>, drop: usize, n: std::sync::atomic::AtomicUsize }
    impl Http for Asked {
        fn send(&self, req: Request) -> Result<crate::remote::Response> {
            if req.url.ends_with("/v1/objects/batch") {
                let k = self.n.fetch_add(1, SeqCst) + 1;
                if k == self.drop { return Err(Error::Offline("dropped".into())) }
                let v: serde_json::Value = serde_json::from_slice(req.body.as_deref().unwrap_or_default()).unwrap();
                self.shas.lock().unwrap().extend(v["shas"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()));
            }
            self.cloud.send(req)
        }
    }
    let cloud2 = Arc::new(FakeCloud::new());
    let p_a = Pc::new(&cloud2, "PipeMac");
    let n = crate::remote::engine::BATCH_COUNT * 2 + 40;
    let pf = Dir(p_a.root.to_path_buf());
    for i in 0..n { pf.write(&format!("n{i:04}.md"), format!("第 {i} 篇").as_bytes()).unwrap() }
    let plib = p_a.on(None).library;
    assert!(synced(&p_a.state()));
    for (idx, drop) in [0, super::super::client::PARALLEL + 2].into_iter().enumerate() {
        let p_b = join(&cloud2, &plib, &format!("Pipe{idx}"));
        let asked = Arc::new(Asked { cloud: cloud2.clone(), shas: Default::default(), drop, n: Default::default() });
        let r = sync_folder(&Run { http: asked.clone(), ..p_b.run() }, &p_b.link(), &|| false, &|_, _, _, _| {});
        assert!(synced(&folder_state(&SyncState::Off, &r)), "drop {drop}: {r:?}");
        assert_eq!(p_b.files_raw().keys().filter(|p| p.ends_with(".md")).count(), n);
        let shas = asked.shas.lock().unwrap().clone();
        let once: HashSet<_> = shas.iter().collect();
        assert!(once.len() == shas.len() && shas.len() >= n, "drop {drop}: {}/{}", once.len(), shas.len());
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 >> 12; self.0 ^= self.0 << 25; self.0 ^= self.0 >> 27; self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) }
    fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
}

struct Chaos { cloud: Arc<FakeCloud>, rng: std::sync::Mutex<Rng>, calm: std::sync::atomic::AtomicBool, stop: Arc<std::sync::atomic::AtomicBool> }

impl Http for Chaos {
    fn send(&self, req: Request) -> Result<crate::remote::Response> {
        use std::sync::atomic::Ordering::SeqCst;
        if !self.calm.load(SeqCst) {
            match self.rng.lock().unwrap().below(100) {
                0..4 => return Err(Error::Offline("lost on the way".into())),
                4..7 => { let _ = self.cloud.send(req); return Err(Error::Offline("answer lost".into())) }
                7..9 => return Ok(crate::remote::Response { status: 500, headers: vec![], body: br#"{"error":{"code":"internal","message":"chaos"}}"#.to_vec() }),
                9..11 => { self.stop.store(true, SeqCst); return Err(Error::Offline(crate::remote::PAUSED.into())) }
                _ => {}
            }
        }
        self.cloud.send(req)
    }
    fn send_until(&self, req: Request, _sent: &dyn Fn(u64), stop: &Arc<std::sync::atomic::AtomicBool>) -> Result<crate::remote::Response> {
        if stop.load(std::sync::atomic::Ordering::SeqCst) { return Err(Error::Offline(crate::remote::PAUSED.into())) }
        self.send(req)
    }
}

fn seeds() -> u64 { std::env::var("FDL_FUZZ_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(2) }

#[test]
fn devices_converge_through_a_bad_network() {
    use std::sync::atomic::Ordering::SeqCst;
    for seed in 1..=seeds() {
        let cloud = Arc::new(FakeCloud::new());
        let pcs = [Pc::new(&cloud, "Mac"), Pc::new(&cloud, "Windows"), Pc::new(&cloud, "iPhone")];
        let nets: Vec<Arc<Chaos>> = (0..3).map(|i| Arc::new(Chaos { cloud: cloud.clone(), rng: std::sync::Mutex::new(Rng(seed * 7919 + i)), calm: Default::default(), stop: Arc::default() })).collect();
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        for i in 0..30 { pcs[0].write(&format!("初始{i:02}.md"), &format!("{seed}-{i}")) }
        let lib = pcs[0].on(None).library;
        assert!(synced(&pcs[0].state()), "seed {seed}");
        for p in &pcs[1..] { p.on(Some(&lib)); p.home.update(|c| if let Some(l) = c.link_mut("k") { l.merge = true }).unwrap(); }
        let sync = |i: usize| {
            let net = &nets[i];
            let run = Run { http: net.clone(), stop: Some(net.stop.clone()), ..pcs[i].run() };
            let r = sync_folder(&run, &pcs[i].link(), &|| net.stop.load(SeqCst), &|_, _, _, _| {});
            if matches!(r, Ok((Done::Paused { .. }, _))) { net.stop.store(false, SeqCst) }
            r
        };
        for step in 0..50 {
            let i = rng.below(3);
            let p = &pcs[i];
            let names: Vec<String> = p.files_raw().into_keys().filter(|n| !n.starts_with('.')).collect();
            match rng.below(10) {
                0 | 1 => p.write(&format!("新{step}-{i}.md"), &format!("{seed} {step}")),
                2 | 3 if !names.is_empty() => { let n = &names[rng.below(names.len())]; p.write(n, &format!("改 {seed} {step} {i}")) }
                4 if !names.is_empty() => { let n = &names[rng.below(names.len())]; let _ = vfs::remove_file(p.root.join(n)); }
                5 if !names.is_empty() => { let n = &names[rng.below(names.len())]; let _ = vfs::rename(p.root.join(n), p.root.join(format!("移{step}-{n}"))); }
                6 => Dir(p.root.to_path_buf()).write(&format!(".assets/图{step}.png"), &[0x89, step as u8, i as u8, rng.below(256) as u8]).unwrap(),
                _ => { let _ = sync(i); }
            }
        }
        for n in &nets { n.calm.store(true, SeqCst); n.stop.store(false, SeqCst) }
        for (i, p) in pcs.iter().enumerate() { p.write(&format!("最后-{i}.md"), &format!("{seed} last {i}")) }
        for _ in 0..4 { for i in 0..3 { assert!(sync(i).is_ok(), "seed {seed}"); } }
        let all = |p: &Pc| p.files_raw().into_iter().filter(|(n, _)| !n.starts_with(".ohmynote/")).collect::<BTreeMap<_, _>>();
        let first = all(&pcs[0]);
        for p in &pcs[1..] { assert_eq!(all(p), first, "seed {seed}: {}", p.name) }
        for i in 0..3 { assert_eq!(first.get(&format!("最后-{i}.md")), Some(&format!("{seed} last {i}").into_bytes())) }
    }
}

#[test]
fn e2ee_sync_escrow_pairing_tamper_and_anchor() {
    use crate::remote::cloud::api::{BoxAt, KeyBox, LibraryKey};
    use crate::remote::cloud::e2ee::Result as R;
    use crate::remote::cloud::e2ee::account::{self as acc, Asked, Asking, DeviceKeys, KeyService, PairUi, recover, setup};

    let c0 = Arc::new(FakeCloud::new());
    let (m0, p0) = (Pc::new(&c0, "EncMac"), Pc::new(&c0, "EncPC"));
    assert!(m0.home.unlocked(&m0.api()).unwrap().is_none());
    let (u, rk) = setup(&m0.api(), DeviceKeys::generate(&m0.id), "EncMac").unwrap();
    let u = m0.home.keep_unlocked(u);
    let (lib0, _) = m0.api().create_encrypted(&u.lock().unwrap(), "机密笔记").unwrap();
    m0.home.update(|c| c.encrypted.insert(lib0.id.clone())).unwrap();
    m0.write("计划X/秘密文件.md", "绝密内容-alpha-7c1f");
    m0.write("b.md", "second");
    m0.on(Some(&lib0.id));
    assert!(synced(&m0.state()) && m0.home.floor(&lib0.id).is_some());
    p0.on(Some(&format!("+{}", lib0.id)));
    assert!(p0.home.is_encrypted(&lib0.id));
    assert!(matches!(p0.sync(), Err(Error::Locked(m)) if m == LOCKED));
    p0.home.keep_unlocked(recover(&p0.api(), &rk, DeviceKeys::generate(&p0.id), "EncPC").unwrap());
    assert!(synced(&p0.state()) && m0.files() == p0.files());
    p0.write("b.md", "edited on PC");
    assert!(synced(&p0.state()) && m0.sync().is_ok() && m0.files()["b.md"] == "edited on PC");
    assert!(Home::at(&m0.home.data, BASE).unlocked(&m0.api()).unwrap().is_some());
    let stored = c0.stored();
    for s in ["绝密内容-alpha-7c1f", "秘密文件", "计划X", "机密笔记", "edited on PC"] {
        assert!(!stored.windows(s.len()).any(|w| w == s.as_bytes()), "{s} leaked");
    }

    set_escrow(Box::new(MapEscrow(Default::default())));
    let cloud = Arc::new(FakeCloud::new());
    cloud.set_e2ee("default");
    let at = |c: &Arc<FakeCloud>, name: &str, base: &str, email: &str| {
        let hd = temp(&format!("{name}-home"));
        let pc = Pc { home: Home::at(&hd, base), _home: hd, cloud: c.clone(), root: temp(name), name: name.into(), id: format!("id-{name}") };
        sign_in(&pc.home, c.clone(), email, "macos").unwrap();
        pc
    };
    let dev = |p: &Pc| Device { id: p.id.clone(), name: p.name.clone() };
    let (a, b, c) = (
        at(&cloud, "Mac", "https://escrow-a.fake.test", "fake:a@example.com"),
        at(&cloud, "iPhone", "https://escrow-a.fake.test", "fake:a@example.com"),
        at(&cloud, "PC", "https://escrow-c.fake.test", "fake:a@example.com"),
    );
    assert_eq!(a.home.ensure_keys(&a.api(), &dev(&a)).unwrap(), Keys::Ready);
    a.write("计划.md", "只给自己看-91ac");
    let lib = a.on(None).library;
    assert!(a.home.is_encrypted(&lib) && synced(&a.state()) && a.home.escrowed());
    assert_eq!(b.home.ensure_keys(&b.api(), &dev(&b)).unwrap(), Keys::Ready);
    a.home.refresh_keys(&a.api()).unwrap();
    assert_eq!(a.home.unlocked(&a.api()).unwrap().unwrap().lock().unwrap().members.devices[&b.id].via, "escrow");
    b.on(Some(&format!("+{lib}")));
    assert!(synced(&b.state()) && b.files()["计划.md"] == "只给自己看-91ac");

    assert_eq!(c.home.ensure_keys(&c.api(), &dev(&c)).unwrap(), Keys::NeedsDevice);
    struct Yes(std::sync::Mutex<Option<String>>);
    impl PairUi for Yes {
        fn show(&self, _: &str) {}
        fn confirm(&self, digits: &str) -> bool { *self.0.lock().unwrap() = Some(digits.into()); true }
    }
    let (capi, cname, cid) = (c.api(), c.name.clone(), c.id.clone());
    let cui = Arc::new(Yes(Default::default()));
    let cui2 = cui.clone();
    let asking = std::thread::spawn(move || acc::request(&capi, DeviceKeys::generate(&cid), &cname, &*cui2));
    let id = loop { if let Some(id) = a.home.join_requests(&a.api()).into_iter().next() { break id } std::thread::sleep(std::time::Duration::from_millis(5)) };
    let aui = Yes(Default::default());
    let u = a.home.unlocked(&a.api()).unwrap().unwrap();
    let added = acc::allow(&a.api(), &mut u.lock().unwrap(), &id, &aui).unwrap();
    a.home.note_trusted(&u.lock().unwrap());
    let uc = asking.join().unwrap().unwrap();
    assert_eq!((added, aui.0.lock().unwrap().clone()), (c.id.clone(), cui.0.lock().unwrap().clone()));
    c.home.keep_unlocked(uc);
    let first = a.home.new_recovery_code(&a.api()).unwrap();
    let second = c.home.new_recovery_code(&c.api()).unwrap();
    assert_ne!(first, second);
    let d = at(&cloud, "Spare", "https://escrow-d.fake.test", "fake:a@example.com");
    assert!(recover(&d.api(), &crate::remote::cloud::e2ee::recovery::RecoveryKey::parse(&first).unwrap(), DeviceKeys::generate("id-Spare"), "Spare").is_err());
    assert!(recover(&d.api(), &crate::remote::cloud::e2ee::recovery::RecoveryKey::parse(&second).unwrap(), DeviceKeys::generate("id-Spare"), "Spare").is_ok());
    c.on(Some(&format!("+{lib}")));
    assert!(synced(&c.state()) && c.files()["计划.md"] == "只给自己看-91ac");

    let cloud_s = Arc::new(FakeCloud::new());
    cloud_s.set_e2ee("default");
    let (sa, sw) = (
        at(&cloud_s, "StepMac", "https://step-mac.fake.test", "fake:s@example.com"),
        at(&cloud_s, "StepWeb", "https://step-web.fake.test", "fake:s@example.com"),
    );
    assert_eq!((sa.home.ensure_keys(&sa.api(), &dev(&sa)).unwrap(), sw.home.ensure_keys(&sw.api(), &dev(&sw)).unwrap()), (Keys::Ready, Keys::NeedsDevice));
    sa.write("计划.md", "网页也能看-3f2e");
    let slib = sa.on(None).library;
    assert!(synced(&sa.state()));
    let request = || loop { if let Some(id) = sa.home.join_requests(&sa.api()).into_iter().next() { break id } std::thread::sleep(std::time::Duration::from_millis(5)) };
    let holder = |id: String| {
        let (api, home) = (sa.api(), Home::at(&sa.home.data, &sa.home.base));
        std::thread::spawn(move || {
            let ui = Yes(Default::default());
            let u = home.unlocked(&api).unwrap().unwrap();
            let r = acc::allow(&api, &mut u.lock().unwrap(), &id, &ui);
            (r.map_err(|e| e.0), ui.0.lock().unwrap().clone())
        })
    };
    let run_ask = |svc: &dyn KeyService, ask: &mut Asking| -> std::result::Result<(acc::Unlocked, String), String> {
        let mut shown = String::new();
        loop {
            match ask.step(svc).map_err(|e| e.0)? {
                Asked::Digits(d) => { shown = d; ask.confirm(svc, true).map_err(|e| e.0)? }
                Asked::Waiting => std::thread::sleep(std::time::Duration::from_millis(5)),
                Asked::Done(u) => return Ok((u, shown)),
            }
        }
    };

    let mut ask = Asking::start(&sw.api(), DeviceKeys::generate(&sw.id), &sw.name).unwrap();
    assert_eq!(request(), ask.id());
    sa.api().pair_post(ask.id(), "h:no:").unwrap();
    assert!(run_ask(&sw.api(), &mut ask).err().unwrap().contains("stopped"));
    assert!(ask.step(&sw.api()).is_err());

    struct Tamper(Api, bool);
    impl KeyService for Tamper {
        fn key_log(&self, after: u64) -> R<Vec<(u64, String)>> { self.0.key_log(after) }
        fn append_key(&self, seq: u64, body: &str) -> R<()> { self.0.append_key(seq, body) }
        fn key_boxes(&self) -> R<Vec<KeyBox>> { self.0.key_boxes() }
        fn put_key_boxes(&self, put: &[KeyBox], remove: &[BoxAt]) -> R<()> { self.0.put_key_boxes(put, remove) }
        fn library_keys(&self, library: &str) -> R<Vec<LibraryKey>> { self.0.library_keys(library) }
        fn put_library_keys(&self, library: &str, keys: &[LibraryKey]) -> R<()> { self.0.put_library_keys(library, keys) }
        fn pair_open(&self) -> R<String> { self.0.pair_open() }
        fn pair_list(&self) -> R<Vec<String>> { self.0.pair_list() }
        fn pair_post(&self, id: &str, body: &str) -> R<()> {
            let Some(r) = body.strip_prefix("n:reveal:").filter(|_| self.1) else { return self.0.pair_post(id, body) };
            let mut n = crate::remote::cloud::e2ee::b64::dec(r).unwrap();
            n[0] ^= 1;
            self.0.pair_post(id, &format!("n:reveal:{}", crate::remote::cloud::e2ee::b64::enc(&n)))
        }
        fn pair_read(&self, id: &str, after: u64) -> R<Vec<(u64, String)>> {
            let b64 = crate::remote::cloud::e2ee::b64::enc;
            Ok(self.0.pair_read(id, after)?.into_iter().map(|(n, b)| match b.strip_prefix("h:key:").filter(|_| !self.1) {
                Some(k) => (n, format!("h:key:{}", b64(&crate::remote::cloud::e2ee::b64::dec(k).unwrap()[..16]))),
                None => (n, b),
            }).collect())
        }
        fn pair_close(&self, id: &str) -> R<()> { self.0.pair_close(id) }
        fn encrypted_libraries(&self) -> R<Vec<String>> { self.0.encrypted_libraries() }
    }
    let t1 = Tamper(sw.api(), true);
    let mut ask = Asking::start(&t1, DeviceKeys::generate(&sw.id), &sw.name).unwrap();
    let h = holder(request());
    let err = run_ask(&t1, &mut ask).err().unwrap();
    let (held, digits) = h.join().unwrap();
    assert!(held.as_ref().is_err_and(|e| e.contains("committed to")) && digits.is_none());
    assert!(err.contains("no such pairing") || err.contains("stopped"));
    assert!(!sa.home.unlocked(&sa.api()).unwrap().unwrap().lock().unwrap().members.devices.contains_key(&sw.id));

    let t2 = Tamper(sw.api(), false);
    let mut ask = Asking::start(&t2, DeviceKeys::generate(&sw.id), &sw.name).unwrap();
    let h = holder(request());
    assert!(run_ask(&t2, &mut ask).is_err());
    let (held, digits) = h.join().unwrap();
    assert!(held.as_ref().is_err_and(|e| e.contains("stopped") || e.contains("no such pairing")) && digits.is_none());

    let mut ask = Asking::start(&sw.api(), DeviceKeys::generate(&sw.id), &sw.name).unwrap();
    let h = holder(request());
    let (u, shown) = run_ask(&sw.api(), &mut ask).unwrap();
    let (added, theirs) = h.join().unwrap();
    assert_eq!((added.unwrap(), Some(shown)), (sw.id.clone(), theirs));
    sw.home.keep_unlocked(u);
    sw.on(Some(&format!("+{slib}")));
    assert!(synced(&sw.state()) && sw.files()["计划.md"] == "网页也能看-3f2e");

    let cloud_a = Arc::new(FakeCloud::new());
    cloud_a.set_e2ee("default");
    let aa = at(&cloud_a, "Anchor", "https://anchor.fake.test", "fake:a@example.com");
    assert_eq!(aa.home.ensure_keys(&aa.api(), &dev(&aa)).unwrap(), Keys::Ready);
    let dk = aa.home.device_keys().unwrap();
    aa.home.keep(&KeptKeys { device: dk.encode().to_string(), trusted: None }).unwrap();
    let aa = Pc { home: Home::at(&aa.home.data, "https://anchor.fake.test"), ..aa };
    assert!(matches!(aa.home.unlocked(&aa.api()), Err(Error::Locked(m)) if m == LOST));
    let k = aa.home.ensure_keys(&aa.api(), &dev(&aa)).unwrap();
    assert!(k == Keys::NeedsDevice || k == Keys::Ready);
    assert!(aa.home.device_keys().is_none_or(|n| n.sign_hex() != dk.sign_hex()));
    assert_eq!(cloud_log_genesis_count(&aa), 1);
}

#[test]
fn e2ee_migration_resume_and_downgrade_protection() {
    use crate::remote::cloud::e2ee::account::{DeviceKeys, recover, setup};
    let dev = |p: &Pc| Device { id: p.id.clone(), name: p.name.clone() };

    let c1 = Arc::new(FakeCloud::new());
    let (a, b) = (Pc::new(&c1, "Mac"), Pc::new(&c1, "PC"));
    a.write("a.md", "one");
    let lib = a.on(None).library;
    assert!(synced(&a.state()));
    assert!(!migration_due(&a.home, &a.api(), &a.link()));
    a.write("a.md", "two");
    a.write("计划/b.md", "b");
    assert!(synced(&a.state()));
    b.write(".ohmynote/format.json", "{}");
    b.on(Some(&format!("+{lib}")));
    assert!(synced(&b.state()));
    c1.set_e2ee("default");
    let a = Pc { home: Home::at(&a.home.data, BASE), ..a };
    assert!(!migration_due(&a.home, &a.api(), &a.link()));
    let (u, rk) = setup(&a.api(), DeviceKeys::generate(&a.id), "Mac").unwrap();
    a.home.keep_unlocked(u);
    b.home.keep_unlocked(recover(&b.api(), &rk, DeviceKeys::generate(&b.id), "PC").unwrap());
    assert!(migration_due(&a.home, &a.api(), &a.link()));

    let before = a.api().log(&lib, 100).unwrap().commits.len();
    let steps = std::cell::Cell::new((0, 0));
    encrypt_folder(&a.run(), &a.link(), "Notes", &|d, t| steps.set((d, t))).unwrap();
    assert!(a.home.is_encrypted(&lib) && !migration_due(&a.home, &a.api(), &a.link()));
    assert_eq!(steps.get(), (before as u64, before as u64));
    let l = a.api().libraries().unwrap().into_iter().find(|l| l.id == lib).unwrap();
    assert!(l.encrypted() && l.name.is_empty());
    assert_eq!(a.api().log(&lib, 100).unwrap().commits.len(), before);
    a.write("a.md", "three");
    assert!(a.sync().is_ok() && b.sync().is_ok() && b.home.is_encrypted(&lib) && a.files() == b.files() && b.files()["a.md"] == "three");
    b.write("计划/b.md", "from PC");
    assert!(b.sync().is_ok() && a.sync().is_ok() && a.files()["计划/b.md"] == "from PC");

    let c2 = Arc::new(FakeCloud::new());
    let r = Pc::new(&c2, "ResumeMac");
    r.write("a.md", "one");
    let rlib = r.on(None).library;
    for i in 0..8 { r.write(&format!("n{}.md", i % 3), &format!("edit {i}")); assert!(synced(&r.state())) }
    c2.set_e2ee("default");
    let r = Pc { home: Home::at(&r.home.data, BASE), ..r };
    assert_eq!(r.home.ensure_keys(&r.api(), &dev(&r)).unwrap(), Keys::Ready);
    let total = r.api().log(&rlib, 100).unwrap().commits.len() as u64;
    let res = encrypt_folder(&r.run(), &r.link(), "Notes", &|d, t| if d == t && d > 0 { c2.set_offline(true) });
    assert!(matches!(res, Err(Error::Offline(_))) && !r.home.is_encrypted(&rlib));
    assert!(r.home.state_dir(&r.link().key).join("encrypting.json").fs_is_file());
    c2.set_offline(false);
    let n = c2.requests().len();
    let seen = std::cell::Cell::new(0);
    encrypt_folder(&r.run(), &r.link(), "Notes", &|d, _| seen.set(d)).unwrap();
    assert_eq!(seen.get(), total);
    let again: Vec<_> = c2.requests()[n..].to_vec();
    assert!(!again.iter().any(|(m, p)| m == "POST" && p == "/v1/objects/upload") && again.len() < 12);
    assert!(r.home.is_encrypted(&rlib) && !r.home.state_dir(&r.link().key).join("encrypting.json").fs_is_file());
    r.write("a.md", "after");
    assert!(synced(&r.state()) && r.api().libraries().unwrap().iter().any(|l| l.id == rlib && l.encrypted()));

    let c3 = Arc::new(FakeCloud::new());
    c3.set_e2ee("default");
    let dg = Pc::new(&c3, "DownMac");
    assert_eq!(dg.home.ensure_keys(&dg.api(), &dev(&dg)).unwrap(), Keys::Ready);
    c3.set_e2ee("off");
    let dg = Pc { home: Home::at(&dg.home.data, BASE), ..dg };
    assert_eq!(dg.home.e2ee_mode(&dg.api()), "default");
    let dlib = dg.api().create("看起来是明文的空库").unwrap();
    dg.write("秘密.md", "不该明文上传-5d2e");
    dg.on(Some(&format!("+{}", dlib.id)));
    assert!(synced(&dg.state()) && dg.home.is_encrypted(&dlib.id));
    assert!(dg.api().libraries().unwrap().into_iter().find(|l| l.id == dlib.id).unwrap().encrypted());
    let stored = c3.stored();
    for s in ["不该明文上传-5d2e", "秘密"] { assert!(!stored.windows(s.len()).any(|w| w == s.as_bytes()), "{s} leaked") }

    let commits = dg.api().libraries().unwrap().into_iter().find(|l| l.id == dlib.id).unwrap().head;
    dg.home.update(|c| c.encrypted.remove(&dlib.id)).unwrap();
    c3.hide_enc(true);
    let jroot = temp("joined-lied-to");
    let jlink = turn_on(&dg.home, &dg.api(), "j", &jroot, "Notes", Some(&dlib.id)).unwrap();
    assert!(synced(&folder_state(&SyncState::Off, &sync_folder(&dg.run(), &jlink, &|| false, &|_, _, _, _| {}))));
    assert!(dg.home.is_encrypted(&dlib.id));
    assert_eq!(std::fs::read_to_string(jroot.join("秘密.md")).unwrap(), "不该明文上传-5d2e");
    assert_eq!(dg.api().libraries().unwrap().into_iter().find(|l| l.id == dlib.id).unwrap().head, commits);

    for (mark_local, tag) in [(false, "迁移后-8e2f"), (true, "迁移后-6d0e")] {
        let cs = Arc::new(FakeCloud::new());
        let pc = Pc::new(&cs, if mark_local { "StuckMac" } else { "CutMac" });
        pc.write("a.md", "迁移前-3c1d");
        let slib = pc.on(None).library;
        assert!(synced(&pc.state()));
        cs.set_e2ee("default");
        let pc = Pc { home: Home::at(&pc.home.data, BASE), ..pc };
        pc.home.ensure_keys(&pc.api(), &dev(&pc)).unwrap();
        { let u = pc.home.unlocked(&pc.api()).unwrap().unwrap(); u.lock().unwrap().new_library(&pc.api(), &slib).unwrap(); }
        if mark_local { pc.home.update(|c| c.encrypted.insert(slib.clone())).unwrap(); }
        pc.write("a.md", tag);
        let res = sync_folder(&pc.run(), &pc.link(), &|| false, &|_, _, _, _| {});
        assert!(synced(&folder_state(&SyncState::Off, &res)));
        assert!(pc.api().libraries().unwrap().into_iter().find(|l| l.id == slib).unwrap().encrypted() && pc.home.is_encrypted(&slib));
        let st = cs.stored();
        assert!(!st.windows(tag.len()).any(|w| w == tag.as_bytes()), "{tag} leaked");
    }
}
