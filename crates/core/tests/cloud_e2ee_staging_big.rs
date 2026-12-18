use fdl_core::remote::cloud::local::{self, Home, Keys, Run};
use fdl_core::remote::engine::{Dir, Folder};
use fdl_core::remote::{Http, Request, Response, Result, UreqHttp};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn base() -> String { fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_BASE", "OH_MY_NOTE_CLOUD_BASE").expect("OH_MY_NOTES_CLOUD_BASE") }
fn secret() -> String { fdl_core::app_dirs::env_var("OH_MY_NOTES_CLOUD_TEST_SECRET", "OH_MY_NOTE_CLOUD_TEST_SECRET").expect("OH_MY_NOTES_CLOUD_TEST_SECRET") }
fn n(primary: &str, legacy: &str, default: usize) -> usize { fdl_core::app_dirs::env_var(primary, legacy).and_then(|v| v.parse().ok()).unwrap_or(default) }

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
            if d > Duration::from_secs(10) { eprintln!("  slow: {e} {:.1}s ({size} bytes){}", d.as_secs_f64(), if r.is_err() { " FAILED" } else { "" }) }
            let mut s = self.stats.0.lock().unwrap();
            let x = s.entry(e).or_default();
            x.0 += 1; x.1 += d;
            if d > x.2 { x.2 = d; x.3 = size }
        }
        r
    }
}

impl Http for Timed {
    fn send(&self, req: Request) -> Result<Response> {
        let (e, size, t) = (endpoint(&req), req.body.as_ref().map_or(0, |b| b.len()), Instant::now());
        let r = self.inner.send(req);
        self.note(e, size, t, r)
    }
    fn send_counted(&self, req: Request, sent: &dyn Fn(u64)) -> Result<Response> {
        let (e, size, t) = (endpoint(&req), req.body.as_ref().map_or(0, |b| b.len()), Instant::now());
        let r = self.inner.send_counted(req, sent);
        self.note(e, size, t, r)
    }
    fn send_until(&self, req: Request, sent: &dyn Fn(u64), stop: &Arc<AtomicBool>) -> Result<Response> {
        let (e, size, t) = (endpoint(&req), req.body.as_ref().map_or(0, |b| b.len()), Instant::now());
        let r = self.inner.send_until(req, sent, stop);
        self.note(e, size, t, r)
    }
}

fn temp(what: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("ohmynotes-e2ee-big-{what}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn report(stats: &Stats, title: &str) {
    let s = stats.0.lock().unwrap();
    eprintln!("== {title}: requests by endpoint (count, total, average, slowest)");
    let mut rows: Vec<_> = s.iter().collect();
    rows.sort_by_key(|(_, v)| std::cmp::Reverse(v.1));
    for (k, (c, total, max, size)) in rows { eprintln!("  {k:<44} {c:>7} {:>9.1}s {:>7.3}s {:>7.2}s ({size} bytes)", total.as_secs_f64(), total.as_secs_f64() / *c as f64, max.as_secs_f64()) }
}

#[test]
#[ignore]
fn a_big_library_is_encrypted() {
    let (commits, pictures, kb) = (n("OH_MY_NOTES_BIG_COMMITS", "OH_MY_NOTE_BIG_COMMITS", 3000), n("OH_MY_NOTES_BIG_PICTURES", "OH_MY_NOTE_BIG_PICTURES", 300), n("OH_MY_NOTES_BIG_PICTURE_KB", "OH_MY_NOTE_BIG_PICTURE_KB", 1024));
    let stats = Arc::new(Stats::default());
    let on = Arc::new(AtomicBool::new(true));
    let http: Arc<dyn Http + Send + Sync> = Arc::new(Timed { inner: UreqHttp::new(None), stats: stats.clone(), on: on.clone() });
    let email = format!("quota-20000000000+big{}@test.ohmynotes.example", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let home = Home::at(&temp("home"), &base());
    local::sign_in(&home, http.clone(), &format!("test:{}:{email}", secret()), "cli").unwrap();
    let root = temp("folder");
    let run = || Run { home: &home, http: http.clone(), token: home.token().unwrap(), user: home.load().user.unwrap().id, device: home.device().unwrap(), stop: None, app: local::app_header("e2e") };
    let api = run().api();
    let lib = api.create("Big").unwrap();
    let link = local::turn_on(&home, &api, "k", &root, "Big", Some(&format!("+{}", lib.id))).unwrap();
    let dir = Dir(root.clone());
    let sync = || local::sync_folder(&run(), &home.load().link("k").cloned().unwrap(), &|| false, &|_, _, _, _| {}).map(|_| ());

    let t0 = Instant::now();
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut noise = |len: usize| -> Vec<u8> { (0..len).map(|_| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed as u8 }).collect() };
    for i in 0..commits {
        if i < pictures { dir.write(&format!("pictures/p{i:04}.jpg"), &noise(kb * 1024)).unwrap() }
        dir.write(&format!("notes/n{:02}.md", i % 40), format!("# Note {}\n\nedit {i}\n", i % 40).as_bytes()).unwrap();
        let mut tries = 0;
        while let Err(e) = sync() { tries += 1; assert!(tries < 5, "commit {i}: {e}"); std::thread::sleep(Duration::from_secs(2)) }
        if i % 100 == 99 { eprintln!("{} commits, {:.0}s", i + 1, t0.elapsed().as_secs_f64()) }
    }
    eprintln!("history made: {commits} commits, {pictures} pictures of {kb} KB, {:.0}s", t0.elapsed().as_secs_f64());
    report(&stats, "making the history");

    if let Some(f) = fdl_core::app_dirs::env_var("OH_MY_NOTES_BIG_WAIT_FILE", "OH_MY_NOTE_BIG_WAIT_FILE") { while !std::path::Path::new(&f).exists() { std::thread::sleep(Duration::from_secs(10)) } }
    stats.0.lock().unwrap().clear();
    assert_eq!(home.ensure_keys(&api, &home.device().unwrap()).unwrap(), Keys::Ready);
    let t1 = Instant::now();
    let last = Mutex::new(Instant::now());
    let r = local::encrypt_folder(&run(), &link, "Big", &|d, t| {
        let mut l = last.lock().unwrap();
        if l.elapsed() > Duration::from_secs(30) || d == t { eprintln!("  encrypting {d}/{t}, {:.0}s", t1.elapsed().as_secs_f64()); *l = Instant::now() }
    });
    eprintln!("migration: {r:?} in {:.0}s", t1.elapsed().as_secs_f64());
    report(&stats, "the migration");
    r.unwrap();
    assert!(api.libraries().unwrap().iter().any(|l| l.id == lib.id && l.encrypted()));
    sync().unwrap();
    on.store(false, std::sync::atomic::Ordering::SeqCst);
    let _ = api.delete_account(&email);
}
