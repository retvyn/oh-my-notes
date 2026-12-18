use fdl_core::remote::UreqHttp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

const BASE: &str = "";
const KEY: &str = match option_env!("OH_MY_NOTES_UPDATE_PUBKEY") { Some(k) => k, None => match option_env!("OH_MY_NOTE_UPDATE_PUBKEY") { Some(k) => k, None => "" } };
const AT_ONCE: usize = 4;
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

pub fn channel() -> String { format!("a{}-f{}", super::API, fdl_core::store::FORMAT) }

fn root() -> PathBuf { fdl_core::store::local_data_dir().join("web-panel") }

pub fn whole(dir: &Path) -> bool { dir.join("oh_my_notes.js").is_file() && dir.join("oh_my_notes_bg.wasm").is_file() }

fn comment(ch: &str) -> String { format!("oh-my-notes-web-panel {ch}") }

fn verified(list: &[u8], sig: &str, ch: &str) -> bool {
    let Ok(key) = minisign_verify::PublicKey::decode(KEY.trim()).or_else(|_| minisign_verify::PublicKey::from_base64(KEY.trim())) else { return false };
    minisign_verify::Signature::decode(sig).is_ok_and(|s| s.trusted_comment() == comment(ch) && key.verify(list, &s, false).is_ok())
}

fn local() -> Option<PathBuf> {
    let (root, ch) = (root(), channel());
    let list = std::fs::read(root.join(format!("{ch}.json"))).ok()?;
    let sig = std::fs::read_to_string(root.join(format!("{ch}.json.minisig"))).ok()?;
    if !verified(&list, &sig, &ch) { return None }
    let dir = root.join(list_of(&list, &ch).ok()?.build);
    whole(&dir).then_some(dir)
}

#[derive(Clone, Default)]
enum Phase { #[default] Idle, Fetching, Ready(PathBuf), Failed(String) }

#[derive(Default)]
struct Progress { phase: Phase, got: Vec<u64>, total: u64, files: usize, done: usize, started: Option<Instant>, checked: bool }

static STATE: Mutex<Progress> = Mutex::new(Progress { phase: Phase::Idle, got: vec![], total: 0, files: 0, done: 0, started: None, checked: false });
static SETTLED: Condvar = Condvar::new();

fn state() -> std::sync::MutexGuard<'static, Progress> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn ready() -> Option<PathBuf> {
    let mut s = state();
    if let Phase::Ready(d) = &s.phase { return Some(d.clone()) }
    if matches!(s.phase, Phase::Fetching) { return None }
    let dir = local()?;
    let _ = std::fs::write(dir.join(".used"), b"");
    s.phase = Phase::Ready(dir.clone());
    Some(dir)
}

pub fn start() {
    if let Some(serving) = ready() {
        let mut s = state();
        if std::mem::replace(&mut s.checked, true) { return }
        drop(s);
        std::thread::spawn(move || {
            match fetch_now(false) {
                Ok(d) if d != serving => eprintln!("omn: the panel's web build {} is here, for the next panel", d.display()),
                Ok(_) => {}
                Err(e) => eprintln!("omn: looking for a newer web build for the panel: {e}"),
            }
            prune(&serving);
        });
        return;
    }
    let mut s = state();
    if matches!(s.phase, Phase::Fetching) { return }
    *s = Progress { phase: Phase::Fetching, started: Some(Instant::now()), checked: true, ..Progress::default() };
    drop(s);
    std::thread::spawn(|| {
        let r = fetch_now(true);
        if let Err(e) = &r { eprintln!("omn: the panel's web build: {e}") }
        if let Ok(d) = &r { let _ = std::fs::write(d.join(".used"), b""); prune(d); }
        let mut s = state();
        s.phase = match r { Ok(d) => Phase::Ready(d), Err(e) => Phase::Failed(e) };
        SETTLED.notify_all();
    });
}

fn prune(serving: &Path) {
    let Ok(dirs) = std::fs::read_dir(root()) else { return };
    let newest = local();
    for d in dirs.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        if d == serving || Some(&d) == newest.as_ref() { continue }
        let used = std::fs::metadata(d.join(".used")).or_else(|_| std::fs::metadata(&d)).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        if SystemTime::now().duration_since(used).is_ok_and(|a| a > KEEP) { let _ = std::fs::remove_dir_all(&d); }
    }
}

pub fn fetch(tick: &dyn Fn(&Value)) -> Result<PathBuf, String> {
    if let Some(here) = ready() {
        state().checked = true;
        return Ok(match fetch_now(false) { Ok(d) => { prune(&d); d } Err(e) => { eprintln!("omn: looking for a newer web build: {e}"); here } });
    }
    start();
    let mut s = state();
    loop {
        match &s.phase {
            Phase::Ready(d) => return Ok(d.clone()),
            Phase::Failed(e) => return Err(e.clone()),
            _ => {}
        }
        drop(s);
        tick(&status());
        s = SETTLED.wait_timeout(state(), Duration::from_millis(500)).unwrap_or_else(|e| e.into_inner()).0;
    }
}

pub fn status() -> Value {
    if ready().is_some() { return json!({ "state": "ready" }) }
    let s = state();
    match &s.phase {
        Phase::Failed(e) => json!({ "state": "failed", "error": e }),
        Phase::Idle => json!({ "state": "idle" }),
        _ => {
            let got: u64 = s.got.iter().sum();
            let secs = s.started.map_or(0., |t| t.elapsed().as_secs_f64());
            let eta = (s.total > got && got > 0 && secs > 1.).then(|| ((s.total - got) as f64 * secs / got as f64).ceil());
            json!({ "state": "fetching", "got": got, "total": s.total, "files": s.files, "done": s.done, "eta": eta })
        }
    }
}

struct Item { file: String, sum: String, size: u64, br: Option<u64> }

struct List { build: String, items: Vec<Item> }

fn fetch_now(shown: bool) -> Result<PathBuf, String> {
    let (root, ch) = (root(), channel());
    let base = fdl_core::app_dirs::env_var("OH_MY_NOTES_WEB_URL", "OH_MY_NOTE_WEB_URL").unwrap_or_else(|| BASE.into());
    if base.is_empty() { return Err("web panel download URL is not configured".into()) }
    let base = if base.ends_with('/') { base } else { base + "/" };
    let http = if base.starts_with("http://127.0.0.1:") || base.starts_with("http://localhost:") { UreqHttp::local() } else { UreqHttp::new(None) };
    let get = |name: &str, got: &dyn Fn(u64)| -> Result<Vec<u8>, String> {
        let r = http.get_counted(&format!("{base}{name}"), got).map_err(|e| format!("{name}: {e}"))?;
        if r.status != 200 { return Err(format!("{name}: HTTP {}", r.status)) }
        Ok(r.body)
    };
    let name = format!("{ch}.json");
    let (list, sig) = std::thread::scope(|sc| {
        let sig = sc.spawn(|| get(&format!("{name}.minisig"), &|_| {}));
        (get(&name, &|_| {}), sig.join().unwrap_or_else(|_| Err("signature: the fetch stopped".into())))
    });
    let (list, sig) = (list?, String::from_utf8(sig?).map_err(|_| "signature: not text".to_string())?);
    if !verified(&list, &sig, &ch) { return Err(format!("{name}: the signature doesn't match")) }
    let List { build, mut items } = list_of(&list, &ch)?;
    let dir = root.join(&build);
    let keep = || -> Result<(), String> {
        let tmp = root.join(format!("{name}.part-{}", std::process::id()));
        let w = |to: &Path, b: &[u8]| std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, to)).map_err(|e| format!("{}: {e}", to.display()));
        w(&root.join(format!("{name}.minisig")), sig.as_bytes())?;
        w(&root.join(&name), &list)
    };
    if whole(&dir) { keep()?; return Ok(dir) }
    items.sort_by_key(|i| std::cmp::Reverse(i.br.unwrap_or(i.size)));
    if shown {
        let mut s = state();
        s.files = items.len();
        s.got = vec![0; items.len()];
        s.total = if items.iter().all(|i| i.size > 0) { items.iter().map(|i| i.br.unwrap_or(i.size)).sum() } else { 0 };
    }
    let part = root.join(format!("{build}.part-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&part);
    let next = Arc::new(Mutex::new(0usize));
    let one = |n: usize| -> Result<(), String> {
        let it = &items[n];
        let counted = |b: u64| { if shown && let Some(g) = state().got.get_mut(n) { *g = b } };
        let file = format!("{build}/{}", it.file);
        let bytes = match it.br {
            Some(_) => match get(&format!("{file}.br"), &counted) {
                Ok(packed) => {
                    let mut out = Vec::with_capacity(it.size as usize);
                    brotli_decompressor::Decompressor::new(&packed[..], 64 * 1024).read_to_end(&mut out).map_err(|e| format!("{file}.br: {e}"))?;
                    out
                }
                Err(_) => get(&file, &counted)?,
            },
            None => get(&file, &counted)?,
        };
        if hex(&Sha256::digest(&bytes)) != it.sum { return Err(format!("{file}: not the file the list names")) }
        let to = part.join(&it.file);
        if let Some(d) = to.parent() { std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))? }
        std::fs::write(&to, bytes).map_err(|e| format!("{}: {e}", to.display()))?;
        if shown { state().done += 1; }
        Ok(())
    };
    let failed: Mutex<Option<String>> = Mutex::new(None);
    let count = items.len();
    std::thread::scope(|sc| for _ in 0..AT_ONCE.min(count) {
        let (next, failed, one) = (next.clone(), &failed, &one);
        sc.spawn(move || loop {
            if failed.lock().unwrap_or_else(|e| e.into_inner()).is_some() { return }
            let n = { let mut x = next.lock().unwrap_or_else(|e| e.into_inner()); let n = *x; *x += 1; n };
            if n >= count { return }
            if let Err(e) = one(n) { failed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e); return }
        });
    });
    let r = match failed.into_inner().unwrap_or_else(|e| e.into_inner()) {
        Some(e) => Err(e),
        None if !whole(&part) => Err(format!("{build}: no oh_my_notes.js / oh_my_notes_bg.wasm")),
        None if whole(&dir) => { let _ = std::fs::remove_dir_all(&part); Ok(()) }
        None => { let _ = std::fs::remove_dir_all(&dir); std::fs::rename(&part, &dir).map_err(|e| format!("{}: {e}", dir.display())) }
    };
    if r.is_err() { let _ = std::fs::remove_dir_all(&part); }
    r.and_then(|_| keep()).map(|_| dir)
}

fn list_of(list: &[u8], ch: &str) -> Result<List, String> {
    let v: Value = serde_json::from_slice(list).map_err(|e| format!("list: {e}"))?;
    if v.get("channel").and_then(Value::as_str) != Some(ch) { return Err(format!("list: not for {ch}")) }
    let build = v.get("build").and_then(Value::as_str).filter(|b| !b.is_empty() && !b.starts_with('.') && b.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)))
        .ok_or("list: build")?.to_string();
    Ok(List { build, items: items_of(&v)? })
}

fn items_of(v: &Value) -> Result<Vec<Item>, String> {
    let files = v.get("files").and_then(Value::as_object).ok_or("list: no files")?;
    let n = |k: &str, f: &str| v.get(k).and_then(|m| m.get(f)).and_then(Value::as_u64);
    files.iter().map(|(k, h)| {
        let safe = !k.is_empty() && !k.starts_with('/') && k.split(['/', '\\']).all(|s| !s.is_empty() && s != ".." && s != "." && !s.contains(':'));
        let h = h.as_str().filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or(format!("list: {k}"))?;
        if safe { Ok(Item { file: k.clone(), sum: h.to_ascii_lowercase(), size: n("sizes", k).unwrap_or(0), br: n("br", k) }) } else { Err(format!("list: {k}")) }
    }).collect()
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_only_files_inside() {
        let h = "a".repeat(64);
        let list = |files: &str, more: &str| format!(r#"{{"channel":"a1-f6","build":"0.2.13-1a2b3c4d",{more}"files":{{{files}}}}}"#);
        let l = list_of(list(&format!(r#""oh_my_notes.js":"{h}","fonts/Inter.ttf":"{h}""#), r#""sizes":{"oh_my_notes.js":10},"br":{"oh_my_notes.js":4},"#).as_bytes(), "a1-f6").unwrap();
        assert_eq!((l.build.as_str(), l.items.len()), ("0.2.13-1a2b3c4d", 2));
        let js = l.items.iter().find(|i| i.file == "oh_my_notes.js").unwrap();
        assert_eq!((js.size, js.br), (10, Some(4)));
        assert_eq!(l.items.iter().find(|i| i.file == "fonts/Inter.ttf").unwrap().br, None);
        for bad in ["../x", "/etc/x", "fonts//x", "C:x", "./x"] {
            assert!(list_of(list(&format!(r#""{bad}":"{h}""#), "").as_bytes(), "a1-f6").is_err(), "{bad}");
        }
        assert!(list_of(list(r#""oh_my_notes.js":"short""#, "").as_bytes(), "a1-f6").is_err());
        assert!(list_of(list(&format!(r#""oh_my_notes.js":"{h}""#), "").as_bytes(), "a2-f6").is_err());
        for build in ["../x", "", ".x", "a/b"] {
            let l = format!(r#"{{"channel":"a1-f6","build":"{build}","files":{{}}}}"#);
            assert!(list_of(l.as_bytes(), "a1-f6").is_err(), "{build}");
        }
    }

    #[test]
    fn a_list_signed_for_another_channel_is_refused() {
        assert!(!verified(b"{}", "untrusted comment: x\nRWQ\ntrusted comment: oh-my-notes-web-panel a1-f6\nx\n", "a1-f6"));
        assert_eq!(comment("a1-f6"), "oh-my-notes-web-panel a1-f6");
        assert!(channel().starts_with(&format!("a{}-f", super::super::API)));
    }
}
