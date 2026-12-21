use fdl_core::remote::cloud::api::{self, Library, NewLibrary, SignedIn};
use fdl_core::remote::cloud::{OhMyNotesCloud, Session};
use fdl_core::remote::engine::{self, Dir, Folder, KeepBoth, Options, State};
use fdl_core::remote::{Error, Http, Request, Response, Result, SyncRemote, UreqHttp, blob_sha};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn base() -> String { fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_BASE", "OH_MY_NOTE_CLOUD_BASE").expect("OH_MY_NOTES_CLOUD_BASE") }
fn secret() -> String { fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_TEST_SECRET", "OH_MY_NOTE_CLOUD_TEST_SECRET").expect("OH_MY_NOTES_CLOUD_TEST_SECRET") }

fn curl() -> Arc<dyn Http + Send + Sync> { Arc::new(UreqHttp::new(None)) }

fn unique(what: &str) -> String { format!("{what}-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]) }

fn call(http: &dyn Http, token: Option<&str>, method: &str, path: &str, body: Option<serde_json::Value>) -> Response {
    let mut headers = vec![("Oh-My-Note-Protocol".into(), "1".into()), ("Content-Type".into(), "application/json".into())];
    if let Some(t) = token { headers.push(("Authorization".into(), format!("Bearer {t}"))) }
    http.send(Request { method: method.into(), url: format!("{}{path}", base()), headers, body: body.map(|b| b.to_string().into_bytes()) }).unwrap()
}

struct Account { token: String }

fn sign_in(email: &str) -> Account {
    let r = call(&*curl(), None, "POST", "/v1/auth/google", Some(serde_json::json!({
        "id_token": format!("test:{}:{email}", secret()), "device_id": "e2e", "device_name": "e2e", "platform": "cli",
    })));
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let s: SignedIn = serde_json::from_slice(&r.body).unwrap();
    Account { token: s.token }
}

impl Account {
    fn library(&self) -> String {
        let r = call(&*curl(), Some(&self.token), "POST", "/v1/libraries", Some(serde_json::to_value(NewLibrary { name: unique("e2e"), format: api::FORMAT, ..Default::default() }).unwrap()));
        assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
        serde_json::from_slice::<Library>(&r.body).unwrap().id
    }
    fn remote(&self, lib: &str, device: &str, http: Arc<dyn Http + Send + Sync>) -> OhMyNotesCloud {
        let s = Session { base: base(), token: self.token.clone(), device_id: format!("dev-{device}"), device_name: device.into(), app: "0.0.0/e2e".into() };
        OhMyNotesCloud::new(http, s, lib)
    }
}

fn temp(what: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("ohmynotes-cloud-e2e-{}", unique(what)));
    std::fs::create_dir_all(&p).unwrap();
    p
}

struct Dev { root: PathBuf, state: PathBuf, remote: OhMyNotesCloud }

impl Drop for Dev {
    fn drop(&mut self) { for d in [&self.root, &self.state] { let _ = std::fs::remove_dir_all(d); } }
}

impl Dev {
    fn new(acct: &Account, lib: &str, name: &str) -> Dev { Dev::with(acct, lib, name, curl()) }
    fn with(acct: &Account, lib: &str, name: &str, http: Arc<dyn Http + Send + Sync>) -> Dev {
        Dev { root: temp(name), state: temp(&format!("{name}-state")), remote: acct.remote(lib, name, http) }
    }
    fn write(&self, p: &str, s: &[u8]) { Dir(self.root.clone()).write(p, s).unwrap() }
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let f = Dir(self.root.clone());
        f.list().unwrap().into_iter().filter(|l| engine::marked_folder(&l.path).is_none()).map(|l| (l.path.clone(), f.read(&l.path).unwrap())).collect()
    }
    fn sync(&self) -> Result<engine::Outcome> { self.sync_first(engine::First::Merge) }
    fn sync_first(&self, first: engine::First) -> Result<engine::Outcome> {
        if !self.state.join("github.json").exists() { State::new("", "main").save(&self.state).unwrap() }
        let copy = |p: &str| format!("{p}.conflict");
        let msg = |paths: &[String]| engine::titles(paths).join(", ");
        let mut o = Options::new(&copy, &msg);
        o.merger = &KeepBoth;
        o.first = first;
        o.retries = 10;
        o.too_large = api::MAX_FILE_BYTES;
        engine::sync(&Dir(self.root.clone()), &self.remote, &self.state, &o)
    }
}

#[test]
#[ignore]
fn two_devices_sync() {
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("two")));
    let lib = acct.library();
    let (a, b) = (Dev::new(&acct, &lib, "Mac"), Dev::new(&acct, &lib, "PC"));
    a.write("周报.md", b"a1");
    a.write("项目/计划.md", b"p1");
    a.write(".assets/图.png", &[0, 1, 2, 255]);
    assert_eq!(a.sync().unwrap().uploaded.len(), 3);
    assert_eq!(b.sync().unwrap().downloaded.len(), 3);
    assert_eq!(a.files(), b.files());
    a.write("周报.md", b"a2");
    b.write("新.md", b"n");
    std::fs::remove_file(b.root.join("项目/计划.md")).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    a.sync().unwrap();
    assert_eq!(a.files(), b.files());
    assert_eq!(a.files().keys().cloned().collect::<Vec<_>>(), [".assets/图.png", "周报.md", "新.md"]);
    assert!(a.root.join("项目").is_dir() && b.root.join("项目").is_dir());
    a.write("周报.md", b"mine");
    b.write("周报.md", b"yours");
    a.sync().unwrap();
    assert_eq!(b.sync().unwrap().conflicts.len(), 1);
    a.sync().unwrap();
    assert_eq!(a.files()["周报.md"], b"yours");
    assert_eq!(b.files()["周报.md.conflict"], b"mine");
}

#[test]
#[ignore]
fn attachments_and_empty_folders_come_along() {
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("vault")));
    let lib = acct.library();
    let (a, b) = (Dev::new(&acct, &lib, "Mac"), Dev::new(&acct, &lib, "CLI"));
    let png = [0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 255];
    a.write("Notes/Page.md", b"![](../attachments/a%20b.png) ![[shot.png]]");
    a.write("attachments/a b.png", &png);
    a.write("attachments/shot.png", &png[2..]);
    a.write("attachments/paper.pdf", b"%PDF-1.4");
    a.write("node_modules/x/readme.md", b"no");
    std::fs::create_dir_all(a.root.join("空的")).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    assert_eq!(b.files(), a.files().into_iter().filter(|(p, _)| !p.starts_with("node_modules/")).collect::<BTreeMap<_, _>>());
    assert_eq!(b.files()["attachments/a b.png"], png);
    assert!(b.root.join("空的").is_dir() && !b.root.join("node_modules").exists());
    std::fs::remove_dir(a.root.join("空的")).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    assert!(!b.root.join("空的").exists());
    let r = call(&*curl(), Some(&acct.token), "GET", "/v1/sessions", None);
    assert_eq!(r.status, 200);
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let seen = v["sessions"].as_array().unwrap().iter().filter_map(|s| s["last_seen"].as_i64()).max().unwrap();
    assert!(now - seen < 120_000, "last seen {} s ago", (now - seen) / 1000);
}

#[test]
#[ignore]
fn a_marker_put_there_first_doesnt_stop_the_first_upload() {
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("marker")));
    let lib = acct.library();
    let web = Dev::new(&acct, &lib, "Chrome on macOS");
    web.remote.commit("main", None, &[(".ohmynote/format.json".into(), Some(br#"{"format":6,"id":"web"}"#.to_vec()))], "").unwrap();
    let mac = Dev::new(&acct, &lib, "MacBook Pro");
    mac.write(".ohmynote/format.json", br#"{"format":6,"id":"mac"}"#);
    mac.write("周报.md", b"a1");
    mac.write("项目/计划.xml", b"p1");
    mac.write(".assets/图.png", &[0, 1, 2, 255]);
    let o = mac.sync_first(engine::First::Ask).unwrap();
    assert!(!o.needs_choice && o.commit.is_some(), "{o:?}");
    let phone = Dev::new(&acct, &lib, "iPhone");
    phone.sync().unwrap();
    assert_eq!(phone.files().keys().filter(|p| !p.starts_with(".ohmynote/")).cloned().collect::<Vec<_>>(), [".assets/图.png", "周报.md", "项目/计划.xml"]);
    let lib2 = acct.library();
    let web2 = Dev::new(&acct, &lib2, "Chrome on macOS");
    web2.write(".ohmynote/format.json", br#"{"format":6,"id":"web2"}"#);
    assert!(web2.sync().unwrap().commit.is_none());
    assert_eq!(web2.remote.head("main").unwrap(), None);
}

#[test]
#[ignore]
fn a_slow_flaky_link_still_gets_there() {
    let Some(proxy) = fdl_core::app_dirs::env_var("OH_MY_NOTES_SLOW_PROXY", "OH_MY_NOTE_SLOW_PROXY") else { return };
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("slow")));
    let lib = acct.library();
    let slow = || Arc::new(UreqHttp::new(Some(&proxy))) as Arc<dyn Http + Send + Sync>;
    let (a, b) = (Dev::with(&acct, &lib, "Mac", slow()), Dev::with(&acct, &lib, "iPhone", slow()));
    let pic = |i: usize| -> Vec<u8> { (0..150 * 1024).map(|j| ((i * 7919 + j * 31) % 251) as u8).collect() };
    for i in 0..40 { a.write(&format!(".assets/p{i:02}.png"), &pic(i)) }
    for i in 0..20 { a.write(&format!("文档{i:02}.md"), format!("第 {i} 篇").as_bytes()) }
    let until = |d: &Dev, what: &str| {
        let t = std::time::Instant::now();
        for n in 1..=40 {
            match d.sync() {
                Ok(_) => { eprintln!("{what}: done after {n} tries, {} s", t.elapsed().as_secs()); return }
                Err(e) => { eprintln!("{what}: try {n} failed after {} s: {e}", t.elapsed().as_secs()); std::thread::sleep(std::time::Duration::from_secs(2)) }
            }
        }
        panic!("{what} never finished");
    };
    until(&a, "upload");
    until(&b, "download");
    assert_eq!(a.files().into_iter().filter(|(p, _)| !p.starts_with(".ohmynote/")).collect::<BTreeMap<_, _>>(), b.files().into_iter().filter(|(p, _)| !p.starts_with(".ohmynote/")).collect::<BTreeMap<_, _>>());
}

#[test]
#[ignore]
fn a_pause_on_a_slow_link_takes_hold_within_a_second() {
    let Some(proxy) = fdl_core::app_dirs::env_var("OH_MY_NOTES_SLOW_PROXY", "OH_MY_NOTE_SLOW_PROXY") else { return };
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("pause")));
    let lib = acct.library();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut a = Dev::with(&acct, &lib, "Windows", Arc::new(UreqHttp::new(Some(&proxy))));
    a.remote = acct.remote(&lib, "Windows", Arc::new(UreqHttp::new(Some(&proxy)))).with_stop(Some(stop.clone()));
    for i in 0..20 { a.write(&format!(".assets/p{i:02}.png"), &(0..150 * 1024).map(|j| ((i * 131 + j * 7) % 251) as u8).collect::<Vec<u8>>()) }
    let pressed = Arc::new(Mutex::new(None));
    let (s, p) = (stop.clone(), pressed.clone());
    std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(20)); *p.lock().unwrap() = Some(std::time::Instant::now()); s.store(true, Ordering::SeqCst) });
    let r = a.sync();
    let after = pressed.lock().unwrap().expect("still uploading after 20 s").elapsed();
    eprintln!("paused after {} ms: {r:?}", after.as_millis());
    assert!(r.is_err() && after < std::time::Duration::from_secs(1), "{} ms", after.as_millis());
    stop.store(false, Ordering::SeqCst);
    assert!((0..20).any(|_| a.sync().is_ok()), "never finished after the pause");
}

#[test]
#[ignore]
fn concurrent_devices_converge() {
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("race")));
    let lib = acct.library();
    let devs: Vec<Dev> = (0..3).map(|i| Dev::new(&acct, &lib, &format!("d{i}"))).collect();
    std::thread::scope(|s| {
        for (i, d) in devs.iter().enumerate() {
            s.spawn(move || for round in 0..4 {
                d.write(&format!("d{i}/r{round}.md"), format!("{i}-{round}").as_bytes());
                d.write("shared.md", format!("{i}-{round}").as_bytes());
                loop {
                    match d.sync() {
                        Ok(_) => break,
                        Err(Error::RateLimited { .. }) => std::thread::sleep(std::time::Duration::from_secs(2)),
                        Err(e) => panic!("{e}"),
                    }
                }
            });
        }
    });
    for d in &devs { d.sync().unwrap(); }
    for d in &devs { d.sync().unwrap(); }
    let synced = |d: &Dev| -> BTreeMap<String, Vec<u8>> { d.files().into_iter().filter(|(p, _)| !p.ends_with(".conflict")).collect() };
    let f0 = synced(&devs[0]);
    for d in &devs[1..] { assert_eq!(synced(d), f0) }
    let all: Vec<Vec<u8>> = devs.iter().flat_map(|d| d.files().into_iter().filter(|(p, _)| p.starts_with("shared.md")).map(|(_, b)| b)).collect();
    for i in 0..3 { assert!(all.contains(&format!("{i}-3").into_bytes()), "device {i}'s last write") }
    for i in 0..3 { for r in 0..4 { assert!(f0.contains_key(&format!("d{i}/r{r}.md")), "d{i}/r{r}") } }
}

struct Flaky { inner: UreqHttp, left: AtomicUsize, puts: AtomicUsize }
impl Http for Flaky {
    fn send(&self, req: Request) -> Result<Response> {
        if self.left.load(Ordering::SeqCst) == 0 { return Err(Error::Offline("unplugged".into())) }
        self.left.fetch_sub(1, Ordering::SeqCst);
        if req.url.ends_with("/objects/upload") || req.url.ends_with("/commit") { self.puts.fetch_add(1, Ordering::SeqCst); }
        if std::env::var_os("E2E_TRACE").is_some() { eprintln!("{} {}", req.method, req.url) }
        self.inner.send(req)
    }
}

#[test]
#[ignore]
fn an_interrupted_upload_resumes_without_starting_over() {
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("resume")));
    let lib = acct.library();
    let flaky = Arc::new(Flaky { inner: UreqHttp::new(None), left: AtomicUsize::new(usize::MAX), puts: AtomicUsize::new(0) });
    let a = Dev::with(&acct, &lib, "Mac", flaky.clone());
    for i in 0..100 { a.write(&format!("f{i:03}.md"), format!("file {i}").as_bytes()); }
    flaky.left.store(3, Ordering::SeqCst);
    assert!(matches!(a.sync(), Err(Error::Offline(_))));
    assert_eq!(flaky.puts.load(Ordering::SeqCst), 1);
    flaky.left.store(usize::MAX, Ordering::SeqCst);
    a.sync().unwrap();
    assert_eq!(flaky.puts.load(Ordering::SeqCst), 3, "uploaded again what was there");
    let b = Dev::new(&acct, &lib, "PC");
    b.sync().unwrap();
    assert_eq!(a.files(), b.files());
}

#[test]
#[ignore]
fn big_files_go_in_chunks() {
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("big")));
    let lib = acct.library();
    let a = Dev::new(&acct, &lib, "Mac");
    let big: Vec<u8> = (0..40u32 * 1024 * 1024 + 7).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    a.write(".assets/视频.mov", &big);
    a.sync().unwrap();
    let b = Dev::new(&acct, &lib, "PC");
    b.sync().unwrap();
    let got = &b.files()[".assets/视频.mov"];
    assert_eq!(got.len(), big.len());
    assert_eq!(blob_sha(got), blob_sha(&big));
}

#[test]
#[ignore]
fn a_full_account_says_so() {
    let acct = sign_in(&format!("quota-2000+{}@test.ohmynotes.example", unique("q")));
    let lib = acct.library();
    let a = Dev::new(&acct, &lib, "Mac");
    a.write("small.md", b"fits");
    a.sync().unwrap();
    a.write("large.md", &vec![b'x'; 5000]);
    let r = a.sync();
    assert!(matches!(r, Err(Error::Quota(_))), "expected quota, got {r:?}");
    let b = Dev::new(&acct, &lib, "PC");
    b.sync().unwrap();
    assert_eq!(b.files().keys().collect::<Vec<_>>(), ["small.md"]);
}

#[test]
#[ignore]
fn accounts_are_apart() {
    let a = sign_in(&format!("{}@test.ohmynotes.example", unique("alice")));
    let e = sign_in(&format!("{}@test.ohmynotes.example", unique("eve")));
    let lib = a.library();
    let d = Dev::new(&a, &lib, "Mac");
    d.write("secret.md", b"only alice");
    d.sync().unwrap();
    let eve = e.remote(&lib, "Eve", curl());
    assert!(matches!(eve.head("main"), Err(Error::NotFound(_))));
    assert!(matches!(eve.blob(&blob_sha(b"only alice")), Err(Error::NotFound(_))));
    let r = call(&*curl(), Some(&e.token), "GET", "/v1/libraries", None);
    assert!(!String::from_utf8_lossy(&r.body).contains(&lib));
    assert_eq!(call(&*curl(), Some("qs_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), "GET", "/v1/me", None).status, 401);
    assert_eq!(call(&*curl(), Some(&e.token), "POST", "/v1/auth/logout", None).status, 200);
    assert_eq!(call(&*curl(), Some(&e.token), "GET", "/v1/me", None).status, 401);
}

#[test]
#[ignore]
fn timings() {
    let acct = sign_in(&format!("{}@test.ohmynotes.example", unique("time")));
    let lib = acct.library();
    let a = Dev::new(&acct, &lib, "Mac");
    let times = Mutex::new(vec![]);
    for i in 0..5 {
        a.write("x.md", format!("{i}").as_bytes());
        let t = std::time::Instant::now();
        a.sync().unwrap();
        times.lock().unwrap().push(t.elapsed().as_millis());
    }
    let t = std::time::Instant::now();
    a.sync().unwrap();
    eprintln!("edit-and-sync ms: {:?}; nothing-to-do sync: {} ms", times.lock().unwrap(), t.elapsed().as_millis());
}

mod e2ee_staging {
    use super::{base, curl, secret};
    use fdl_core::remote::cloud::api;
    use fdl_core::remote::cloud::e2ee::account::{self as acc, DeviceKeys, PairUi};
    use fdl_core::remote::cloud::e2ee::{keys::Header, recovery::RecoveryKey};
    use fdl_core::remote::cloud::local::{self, Home, Keys, Link, Run};
    use fdl_core::remote::engine::{Dir, Folder};
    use fdl_core::remote::{Error, Http, Request, Response, Result, UreqHttp};
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn unique(what: &str) -> String { format!("{what}{}", &uuid::Uuid::new_v4().simple().to_string()[..10]) }
    fn temp(what: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ohmynotes-e2ee-staging-{what}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn n(primary: &str, legacy: &str, default: usize) -> usize { fdl_core::app_dirs::env_var(primary, legacy).and_then(|v| v.parse().ok()).unwrap_or(default) }

    struct Pc { home: Home, root: PathBuf }
    impl Pc {
        fn new(email: &str, name: &str) -> Pc {
            let home = Home::at(&temp(&format!("{name}-home")), &base());
            local::sign_in(&home, curl(), &format!("test:{}:{email}", secret()), "cli").unwrap();
            Pc { home, root: temp(name) }
        }
        fn run(&self) -> Run<'_> {
            Run { home: &self.home, http: curl(), token: self.home.token().unwrap(), user: self.home.load().user.unwrap().id, device: self.home.device().unwrap(), stop: None, app: local::app_header("e2e") }
        }
        fn api(&self) -> local::Api { self.run().api() }
        fn on(&self, key: &str, lib: &str) -> Link { local::turn_on(&self.home, &self.api(), key, &self.root, "Notes", Some(&format!("+{lib}"))).unwrap() }
        fn sync(&self, key: &str) -> std::result::Result<(), Error> {
            let link = self.home.load().link(key).cloned().unwrap();
            local::sync_folder(&self.run(), &link, &|| false, &|_, _, _, _| {}).map(|_| ())
        }
        fn write(&self, p: &str, s: &str) { Dir(self.root.clone()).write(p, s.as_bytes()).unwrap() }
        fn files(&self) -> BTreeMap<String, String> {
            let f = Dir(self.root.clone());
            f.list().unwrap().into_iter().filter(|l| !l.path.starts_with(".ohmynote")).map(|l| (l.path.clone(), String::from_utf8_lossy(&f.read(&l.path).unwrap()).into_owned())).collect()
        }
    }

    struct Yes(Mutex<Option<String>>);
    impl PairUi for Yes {
        fn show(&self, _: &str) {}
        fn confirm(&self, digits: &str) -> bool { *self.0.lock().unwrap() = Some(digits.into()); true }
    }

    fn dump(pc: &Pc, lib: &str) -> Vec<u8> {
        let token = pc.home.token().unwrap();
        let get = |path: &str| {
            let headers = vec![("Oh-My-Note-Protocol".into(), api::PROTOCOL.to_string()), ("Authorization".into(), format!("Bearer {token}"))];
            let r = curl().send(Request { method: "GET".into(), url: format!("{}{path}", base()), headers, body: None }).unwrap();
            assert!((200..300).contains(&r.status), "{path}: {}", r.status);
            r.body
        };
        let mut out = get(&format!("/v1/libraries/{lib}/log?limit=1000"));
        out.extend(get("/v1/libraries"));
        let log = pc.api().log(lib, 1000).unwrap();
        let mut todo: Vec<String> = log.commits.iter().map(|c| c.commit.clone()).collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !seen.insert(id.clone()) { continue }
            let b = get(&format!("/v1/objects/{id}"));
            let h = Header::parse(&b).unwrap_or_else(|e| panic!("{id} is not sealed: {e:?}"));
            todo.extend(h.refs);
            out.extend(b);
        }
        out
    }

    fn holds(hay: &[u8], s: &str) -> bool {
        use base64::Engine;
        let utf16: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let b64 = base64::engine::general_purpose::STANDARD.encode(s.as_bytes());
        [s.as_bytes().to_vec(), utf16, b64.trim_end_matches('=').as_bytes().to_vec()].iter().any(|n| hay.windows(n.len()).any(|w| w == n.as_slice()))
    }

    #[test]
    #[ignore]
    fn encrypted_sync_end_to_end() {
        let email = format!("{}@test.ohmynotes.example", unique("e2ee-"));
        let (secret_text, secret_name, secret_dir, folder_name) = (unique("绝密正文"), unique("秘密文件"), unique("计划"), unique("机密库"));
        let (later_text, plain_text) = (unique("撤销后写的"), unique("明文迁移"));
        let mac_name = fdl_core::store::device().label();
        if let Some(p) = fdl_core::app_dirs::env_var("OH_MY_NOTES_E2E_MARKERS", "OH_MY_NOTE_E2E_MARKERS") {
            std::fs::write(p, [&secret_text, &secret_name, &secret_dir, &folder_name, &later_text, &plain_text].map(|s| s.as_str()).join("\n")).unwrap();
        }
        let a = Pc::new(&email, "Mac");
        let dev = |p: &Pc| p.home.device().unwrap();
        assert_eq!(a.home.ensure_keys(&a.api(), &dev(&a)).unwrap(), Keys::Ready);
        let u = a.home.unlocked(&a.api()).unwrap().unwrap();
        let (lib, _) = a.api().create_encrypted(&u.lock().unwrap(), &folder_name).unwrap();
        a.write(&format!("{secret_dir}/{secret_name}.md"), &secret_text);
        a.write("b.md", "second");
        a.on("k", &lib.id);
        a.sync("k").unwrap();
        assert!(a.home.is_encrypted(&lib.id));

        let b = Pc::new(&email, "PC");
        assert_eq!(b.home.ensure_keys(&b.api(), &dev(&b)).unwrap(), Keys::NeedsDevice);
        b.on("k", &lib.id);
        assert!(matches!(b.sync("k"), Err(Error::Locked(_))));
        let rk = RecoveryKey::parse(&a.home.new_recovery_code(&a.api()).unwrap()).unwrap();
        let ub = acc::recover(&b.api(), &rk, DeviceKeys::generate(&dev(&b).id), "PC").unwrap();
        b.home.keep_unlocked(ub);
        b.sync("k").unwrap();
        assert_eq!(a.files(), b.files());

        let c = Pc::new(&email, "iPad");
        assert_eq!(c.home.ensure_keys(&c.api(), &dev(&c)).unwrap(), Keys::NeedsDevice);
        let (capi, cid) = (c.api(), dev(&c).id);
        let cui = Arc::new(Yes(Default::default()));
        let cui2 = cui.clone();
        let asking = std::thread::spawn(move || acc::request(&capi, DeviceKeys::generate(&cid), "iPad", &*cui2));
        let id = loop {
            if let Some(id) = a.home.join_requests(&a.api()).into_iter().next() { break id }
            std::thread::sleep(Duration::from_millis(300));
        };
        let aui = Yes(Default::default());
        acc::allow(&a.api(), &mut u.lock().unwrap(), &id, &aui).unwrap();
        a.home.note_trusted(&u.lock().unwrap());
        let uc = asking.join().unwrap().unwrap();
        assert_eq!(*aui.0.lock().unwrap(), *cui.0.lock().unwrap());
        let c_id = uc.device.id.clone();
        c.home.keep_unlocked(uc);
        c.on("k", &lib.id);
        c.sync("k").unwrap();
        assert_eq!(a.files(), c.files());

        u.lock().unwrap().revoke(&a.api(), &c_id).unwrap();
        a.home.note_trusted(&u.lock().unwrap());
        a.write("after.md", &later_text);
        a.sync("k").unwrap();
        assert!(c.sync("k").is_err() && !c.files().contains_key("after.md"));
        let c2 = Home::at(&c.home.data, &base());
        assert!(c2.unlocked(&c.api()).is_err());
        b.sync("k").unwrap();
        assert_eq!(b.files()["after.md"], later_text);

        let q = Pc::new(&email, "Old");
        let plain = q.api().create("明文库").unwrap();
        q.write("p.md", &plain_text);
        local::turn_on(&q.home, &q.api(), "p", &q.root, "Plain", Some(&format!("+{}", plain.id))).unwrap();
        q.sync("p").unwrap();
        q.write("p.md", &format!("{plain_text} 2"));
        q.sync("p").unwrap();
        let before = q.api().log(&plain.id, 100).unwrap().commits.len();
        let p = Pc { home: Home::at(&a.home.data, &base()), root: temp("plain-on-a") };
        local::turn_on(&p.home, &p.api(), "p", &p.root, "Plain", Some(&format!("+{}", plain.id))).unwrap();
        p.sync("p").unwrap();
        assert!(p.home.is_encrypted(&plain.id));
        assert_eq!(p.api().log(&plain.id, 100).unwrap().commits.len(), before);
        assert_eq!(p.files()["p.md"], format!("{plain_text} 2"));
        p.write("p.md", &format!("{plain_text} 3"));
        p.sync("p").unwrap();
        assert!(q.sync("p").is_err());

        let mut all = dump(&a, &lib.id);
        all.extend(dump(&a, &plain.id));
        let commits: Vec<u8> = serde_json::to_vec(&a.api().log(&lib.id, 1000).unwrap().commits.iter().map(|c| (&c.device_name, &c.message)).collect::<Vec<_>>()).unwrap();
        assert!(!holds(&commits, &mac_name));
        for s in [&secret_text, &secret_name, &secret_dir, &folder_name, &mac_name, &later_text, &plain_text] {
            assert!(!holds(&all, s), "{s} is on the service");
        }
    }

    #[derive(Default)]
    struct Stats(Mutex<BTreeMap<String, (u64, Duration, Duration, usize)>>);
    struct Timed { inner: UreqHttp, stats: Arc<Stats>, on: Arc<AtomicBool> }
    fn endpoint(r: &Request) -> String {
        let path = r.url.split("://").nth(1).and_then(|s| s.find('/').map(|i| s[i..].to_string())).unwrap_or_default();
        let path = path.split('?').next().unwrap_or("").split('/').map(|p| if p.len() >= 20 || p.starts_with("l_") { ":id" } else { p }).collect::<Vec<_>>().join("/");
        format!("{} {path}", r.method)
    }
    impl Timed {
        fn note<T>(&self, e: String, size: usize, t: Instant, r: Result<T>) -> Result<T> {
            let d = t.elapsed();
            if self.on.load(std::sync::atomic::Ordering::SeqCst) {
                let mut s = self.stats.0.lock().unwrap();
                let x = s.entry(e).or_default();
                x.0 += 1; x.1 += d;
                if d > x.2 { x.2 = d; x.3 = size }
            }
            r
        }
    }
    impl Http for Timed {
        fn send(&self, req: Request) -> Result<Response> { let (e, sz, t) = (endpoint(&req), req.body.as_ref().map_or(0, |b| b.len()), Instant::now()); self.note(e, sz, t, self.inner.send(req)) }
        fn send_counted(&self, req: Request, sent: &dyn Fn(u64)) -> Result<Response> { let (e, sz, t) = (endpoint(&req), req.body.as_ref().map_or(0, |b| b.len()), Instant::now()); self.note(e, sz, t, self.inner.send_counted(req, sent)) }
        fn send_until(&self, req: Request, sent: &dyn Fn(u64), stop: &Arc<AtomicBool>) -> Result<Response> { let (e, sz, t) = (endpoint(&req), req.body.as_ref().map_or(0, |b| b.len()), Instant::now()); self.note(e, sz, t, self.inner.send_until(req, sent, stop)) }
    }

    #[test]
    #[ignore]
    fn a_big_library_is_encrypted() {
        let (commits, pictures, kb) = (n("OH_MY_NOTES_BIG_COMMITS", "OH_MY_NOTE_BIG_COMMITS", 3000), n("OH_MY_NOTES_BIG_PICTURES", "OH_MY_NOTE_BIG_PICTURES", 300), n("OH_MY_NOTES_BIG_PICTURE_KB", "OH_MY_NOTE_BIG_PICTURE_KB", 1024));
        let stats = Arc::new(Stats::default());
        let on = Arc::new(AtomicBool::new(true));
        let http: Arc<dyn Http + Send + Sync> = Arc::new(Timed { inner: UreqHttp::new(None), stats: stats.clone(), on: on.clone() });
        let email = format!("quota-20000000000+big{}@test.ohmynotes.example", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let home = Home::at(&temp("big-home"), &base());
        local::sign_in(&home, http.clone(), &format!("test:{}:{email}", secret()), "cli").unwrap();
        let root = temp("big-folder");
        let run = || Run { home: &home, http: http.clone(), token: home.token().unwrap(), user: home.load().user.unwrap().id, device: home.device().unwrap(), stop: None, app: local::app_header("e2e") };
        let api = run().api();
        let lib = api.create("Big").unwrap();
        let link = local::turn_on(&home, &api, "k", &root, "Big", Some(&format!("+{}", lib.id))).unwrap();
        let dir = Dir(root.clone());
        let sync = || local::sync_folder(&run(), &home.load().link("k").cloned().unwrap(), &|| false, &|_, _, _, _| {}).map(|_| ());
        let mut seed = 0x9e3779b97f4a7c15u64;
        let mut noise = |len: usize| -> Vec<u8> { (0..len).map(|_| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed as u8 }).collect() };
        for i in 0..commits {
            if i < pictures { dir.write(&format!("pictures/p{i:04}.jpg"), &noise(kb * 1024)).unwrap() }
            dir.write(&format!("notes/n{:02}.md", i % 40), format!("# Note {}\n\nedit {i}\n", i % 40).as_bytes()).unwrap();
            let mut tries = 0;
            while let Err(e) = sync() { tries += 1; assert!(tries < 5, "commit {i}: {e}"); std::thread::sleep(Duration::from_secs(2)) }
        }
        if let Some(f) = fdl_core::app_dirs::env_var("OH_MY_NOTES_BIG_WAIT_FILE", "OH_MY_NOTE_BIG_WAIT_FILE") { while !std::path::Path::new(&f).exists() { std::thread::sleep(Duration::from_secs(10)) } }
        stats.0.lock().unwrap().clear();
        assert_eq!(home.ensure_keys(&api, &home.device().unwrap()).unwrap(), Keys::Ready);
        local::encrypt_folder(&run(), &link, "Big", &|_, _| {}).unwrap();
        assert!(api.libraries().unwrap().iter().any(|l| l.id == lib.id && l.encrypted()));
        sync().unwrap();
        on.store(false, std::sync::atomic::Ordering::SeqCst);
        let _ = api.delete_account(&email);
    }
}

mod live_staging {
    use fdl_core::remote::cloud::api::Live;
    use fdl_core::remote::cloud::live;
    use fdl_core::remote::cloud::local::{self, Home, Run};
    use std::time::{Duration, Instant};

    fn temp(what: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("omn-live-e2e-{what}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn now_secs() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() }

    #[test]
    #[ignore]
    fn another_device_moving_the_head_is_pushed_live() {
        let base = local::api_base();
        assert!(base.contains("staging"), "set OH_MY_NOTES_CLOUD_API to staging");
        let secret = fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_TEST_SECRET", "OH_MY_NOTE_CLOUD_TEST_SECRET").expect("OH_MY_NOTES_CLOUD_TEST_SECRET");
        let email = format!("live-{}@test.ohmynotes.example", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let token = format!("test:{secret}:{email}");
        let (a, b) = (Home::at(&temp("a"), &base), Home::at(&temp("b"), &base));
        let http = local::http_for(&base, None);
        let ua = local::sign_in(&a, http.clone(), &token, "cli").unwrap();
        local::sign_in(&b, http.clone(), &token, "cli").unwrap();
        let root = temp("folder");
        std::fs::write(root.join("x.md"), "1").unwrap();
        let link = local::turn_on(&a, &a.api(http.clone(), "cli"), "k", &root, "Live", None).unwrap();
        let mut feed = live::connect(&base, &b.token().unwrap(), "0.0.0/e2e", &link.library).unwrap();
        let first = Instant::now();
        loop {
            if let Some(Live::Head { .. }) = feed.read().unwrap() { break }
            assert!(first.elapsed() < Duration::from_secs(15), "no head on connect");
        }
        let run = Run { home: &a, http: http.clone(), token: a.token().unwrap(), user: ua.id, device: a.device().unwrap(), stop: None, app: "0.0.0/e2e".into() };
        let (_, out) = local::sync_folder(&run, &link, &|| false, &|_, _, _, _| {}).unwrap();
        let pushed = out.commit.unwrap();
        let t = Instant::now();
        loop {
            if let Some(Live::Head { commit, .. }) = feed.read().unwrap() && commit.as_deref() == Some(pushed.as_str()) { break }
            assert!(t.elapsed() < Duration::from_secs(15), "the move wasn't pushed");
            feed.ping().unwrap();
        }
        local::sign_out(&a, http.clone(), "cli").unwrap();
        local::sign_out(&b, http, "cli").unwrap();
        assert!(a.token().is_none());
    }

    #[test]
    #[ignore]
    fn latency_of_an_edit_reaching_another_device() {
        let base = local::api_base();
        assert!(base.contains("staging"), "set OH_MY_NOTES_CLOUD_API to staging");
        let secret = fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_TEST_SECRET", "OH_MY_NOTE_CLOUD_TEST_SECRET").expect("OH_MY_NOTES_CLOUD_TEST_SECRET");
        let email = format!("lat-{}@test.ohmynotes.example", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let token = format!("test:{secret}:{email}");
        let (a, b) = (Home::at(&temp("a"), &base), Home::at(&temp("b"), &base));
        let http = local::http_for(&base, None);
        let ua = local::sign_in(&a, http.clone(), &token, "cli").unwrap();
        let ub = local::sign_in(&b, http.clone(), &token, "cli").unwrap();
        let (ra, rb) = (temp("fa"), temp("fb"));
        for i in 0..30 { std::fs::write(ra.join(format!("n{i}.md")), format!("# {i}\n\nv0\n")).unwrap(); }
        let la = local::turn_on(&a, &a.api(http.clone(), "cli"), "k", &ra, "Lat", None).unwrap();
        let run_a = Run { home: &a, http: http.clone(), token: a.token().unwrap(), user: ua.id, device: a.device().unwrap(), stop: None, app: "0.0.0/e2e".into() };
        local::sync_folder(&run_a, &la, &|| false, &|_, _, _, _| {}).unwrap();
        let lb = local::turn_on(&b, &b.api(http.clone(), "cli"), "k", &rb, "Lat", Some(&la.library)).unwrap();
        let run_b = Run { home: &b, http: http.clone(), token: b.token().unwrap(), user: ub.id, device: b.device().unwrap(), stop: None, app: "0.0.0/e2e".into() };
        local::sync_folder(&run_b, &lb, &|| false, &|_, _, _, _| {}).unwrap();
        let mut feed = live::connect(&base, &b.token().unwrap(), "0.0.0/e2e", &lb.library).unwrap();
        for round in 1..=4 {
            std::fs::write(ra.join("n3.md"), format!("# 3\n\nv{round}\n")).unwrap();
            let (_, out) = local::sync_edit(&run_a, &la, &|| false, &|_, _, _, _| {}).unwrap();
            let pushed = out.commit.unwrap();
            let t1 = Instant::now();
            loop {
                if let Some(Live::Head { commit, .. }) = feed.read().unwrap() && commit.as_deref() == Some(pushed.as_str()) { break }
                assert!(t1.elapsed() < Duration::from_secs(15), "the move wasn't pushed");
            }
            local::sync_folder(&run_b, &lb, &|| false, &|_, _, _, _| {}).unwrap();
            assert_eq!(std::fs::read_to_string(rb.join("n3.md")).unwrap(), format!("# 3\n\nv{round}\n"));
            std::thread::sleep(Duration::from_secs(2));
        }
        local::sign_out(&a, http.clone(), "cli").unwrap();
        local::sign_out(&b, http, "cli").unwrap();
        for d in [&ra, &rb] { let _ = std::fs::remove_dir_all(d); }
    }

    #[test]
    #[ignore]
    fn rows_written_per_commit() {
        let base = local::api_base();
        assert!(base.contains("staging"), "set OH_MY_NOTES_CLOUD_API to staging");
        let secret = fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_TEST_SECRET", "OH_MY_NOTE_CLOUD_TEST_SECRET").expect("OH_MY_NOTES_CLOUD_TEST_SECRET");
        let n: usize = fdl_core::app_dirs::env_var("OH_MY_NOTES_ROWS_COMMITS", "OH_MY_NOTE_ROWS_COMMITS").and_then(|s| s.parse().ok()).unwrap_or(60);
        let email = format!("rows-{}@test.ohmynotes.example", &uuid::Uuid::new_v4().simple().to_string()[..12]);
        let a = Home::at(&temp("rows"), &base);
        let http = local::http_for(&base, None);
        let ua = local::sign_in(&a, http.clone(), &format!("test:{secret}:{email}"), "cli").unwrap();
        let ra = temp("frows");
        for i in 0..30 { std::fs::write(ra.join(format!("n{i}.md")), format!("# {i}\n\nv0\n")).unwrap(); }
        let la = local::turn_on(&a, &a.api(http.clone(), "cli"), "k", &ra, "Rows", None).unwrap();
        let run = Run { home: &a, http: http.clone(), token: a.token().unwrap(), user: ua.id, device: a.device().unwrap(), stop: None, app: "0.0.0/e2e".into() };
        local::sync_folder(&run, &la, &|| false, &|_, _, _, _| {}).unwrap();
        std::thread::sleep(Duration::from_secs(61 - (now_secs() % 60)));
        for i in 1..=n {
            std::fs::write(ra.join("n3.md"), format!("# 3\n\nv{i}\n")).unwrap();
            let (_, out) = local::sync_edit(&run, &la, &|| false, &|_, _, _, _| {}).unwrap();
            assert!(out.commit.is_some());
            std::thread::sleep(Duration::from_millis(700));
        }
        std::thread::sleep(Duration::from_secs(61 - (now_secs() % 60)));
        local::sign_out(&a, http, "cli").unwrap();
        let _ = std::fs::remove_dir_all(&ra);
    }
}
