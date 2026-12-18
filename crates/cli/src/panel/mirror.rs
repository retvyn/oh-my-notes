use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

const INLINE_MAX: u64 = 512 * 1024;
const REMOTE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "heic", "ico", "svg", "pdf", "mp3", "mp4", "m4a", "mov", "wav", "ogg", "webm", "avi", "mkv", "flac",
    "zip", "gz", "tgz", "tar", "7z", "rar", "xz", "bz2", "dmg", "sqlite", "sqlite3", "db", "qmdb", "ttf", "otf", "woff", "woff2"];
const LEASE: Duration = Duration::from_secs(30);
const WHOLE: Duration = Duration::from_secs(30);
const TOLD: Duration = Duration::from_secs(1);

pub struct Mount { pub virt: String, pub real: PathBuf, pub rw: bool, kind: MountKind, canon: PathBuf }
#[derive(Clone, Copy, PartialEq)]
enum MountKind { Top, Local, Settings }

#[derive(Clone, PartialEq)]
struct Seen { dir: bool, token: String, size: u64, mtime: u64 }

#[derive(Default)]
struct State {
    seen: BTreeMap<String, Seen>,
    seq: u64,
    changed: HashMap<String, (u64, Option<String>)>,
}

#[derive(Default)]
struct Dirty { paths: BTreeSet<String>, all: bool, marks: HashMap<u64, bool> }

const MARK: &str = ".panel-mark-";

fn mark_name(pid: u32, n: u64) -> String { format!("{MARK}{pid}-{n}") }

fn own_mark(name: &str) -> Option<u64> { name.strip_prefix(MARK)?.strip_prefix(&format!("{}-", std::process::id()))?.parse().ok() }

pub struct Mirror {
    pub mounts: Vec<Mount>,
    keys: Vec<String>,
    owners: Vec<(String, Vec<String>)>,
    state: Mutex<State>,
    dirty: Arc<Mutex<Dirty>>,
    marked: Arc<Condvar>,
    in_order: bool,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    whole_at: Mutex<Instant>,
    moved: Condvar,
    locks: Mutex<HashMap<(String, String), (fs::File, Instant)>>,
}

pub enum Fail { Forbidden, NotFound, Conflict(String), Bad(String), Io(String) }

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Fail { if e.kind() == std::io::ErrorKind::NotFound { Fail::NotFound } else { Fail::Io(e.to_string()) } }
}

pub fn virt_of(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) { format!("/{}", s.replace('\\', "/")) } else { s.into_owned() }
}

fn one_queue(mounts: &[Mount]) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mut disks = mounts.iter().filter_map(|m| fs::metadata(&m.real).ok()).map(|m| m.dev());
        let first = disks.next();
        disks.all(|d| Some(d) == first)
    }
    #[cfg(not(unix))]
    { let _ = mounts; false }
}

fn token_of(m: &fs::Metadata) -> String {
    let ns = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    format!("{ns}-{}", m.len())
}

fn seen_of(m: &fs::Metadata) -> Seen {
    let mtime = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
    if m.is_dir() { Seen { dir: true, token: String::new(), size: 0, mtime } } else { Seen { dir: false, token: token_of(m), size: m.len(), mtime } }
}

fn token_now(real: &Path) -> String {
    match fs::symlink_metadata(real) { Ok(m) if m.is_dir() => String::new(), Ok(m) => token_of(&m), Err(_) => "-".into() }
}

fn inline(virt: &str, size: u64) -> bool {
    let ext = virt.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    size <= INLINE_MAX && !REMOTE_EXT.contains(&ext.as_str()) && !virt.contains("/.ohmynote/history/") && !virt.contains("/.ohmynote/trash/")
}

impl Mirror {
    pub fn new(tops: &[(String, PathBuf)], local: PathBuf, settings: PathBuf) -> Mirror {
        let mount = |virt: String, real: PathBuf, rw: bool, kind: MountKind| Mount { canon: fs::canonicalize(&real).unwrap_or_else(|_| real.clone()), virt, real, rw, kind };
        let mut mounts: Vec<Mount> = tops.iter().map(|(_, p)| mount(virt_of(p), p.clone(), true, MountKind::Top)).collect();
        mounts.push(mount("/tmp/oh-my-notes".into(), local, true, MountKind::Local));
        mounts.push(mount("/ohmynotes-settings".into(), settings, false, MountKind::Settings));
        let (mut keys, mut owners) = (vec![], vec![]);
        for (k, p) in tops {
            let mut mine = vec![k.clone(), fdl_core::store::library_key(p)];
            let id = fs::read(p.join(fdl_core::store::INTERNAL).join("format.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|v| v["id"].as_str().map(str::to_string));
            mine.extend(id.filter(|s| !s.is_empty()));
            keys.extend(mine.iter().cloned());
            owners.push((virt_of(p), mine));
        }
        if let Some(l) = mounts.iter().find(|m| m.kind == MountKind::Local) { let _ = fs::create_dir_all(l.real.join("locks")); }
        let in_order = one_queue(&mounts);
        let m = Mirror { mounts, keys, owners, state: Mutex::new(State::default()), dirty: Arc::default(), marked: Arc::default(), in_order, watcher: Mutex::new(None), whole_at: Mutex::new(Instant::now()), moved: Condvar::new(), locks: Mutex::new(HashMap::new()) };
        *m.watcher.lock().unwrap_or_else(|e| e.into_inner()) = m.watch();
        { let mut st = m.st(); m.apply(&mut st, None, None); }
        m
    }

    fn watch(&self) -> Option<notify::RecommendedWatcher> {
        use notify::Watcher;
        let roots: Vec<(PathBuf, PathBuf, String)> = self.mounts.iter().map(|m| (m.canon.clone(), m.real.clone(), m.virt.clone())).collect();
        let (dirty, marked) = (self.dirty.clone(), self.marked.clone());
        let mut w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
            let mut d = dirty.lock().unwrap_or_else(|e| e.into_inner());
            let e = match r { Ok(e) => e, Err(_) => { d.all = true; return } };
            if matches!(e.kind, notify::EventKind::Access(k) if k != notify::event::AccessKind::Close(notify::event::AccessMode::Write)) { return }
            if e.need_rescan() { d.all = true; return }
            for p in &e.paths {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()).filter(|n| n.starts_with(MARK)) {
                    if let Some(m) = own_mark(name).and_then(|n| d.marks.get_mut(&n)) { *m = true; marked.notify_all(); }
                    continue
                }
                let hit = roots.iter().filter_map(|(c, r, v)| p.strip_prefix(c).or_else(|_| p.strip_prefix(r)).ok().map(|rest| (c.as_os_str().len(), v, rest))).max_by_key(|h| h.0);
                let Some((_, v, rest)) = hit else { continue };
                let rest = rest.to_string_lossy().replace('\\', "/");
                d.paths.insert(if rest.is_empty() { v.clone() } else { format!("{v}/{rest}") });
            }
        }).ok()?;
        for m in &self.mounts { if m.real.is_dir() && w.watch(&m.real, notify::RecursiveMode::Recursive).is_err() { return None } }
        Some(w)
    }

    fn told(&self) -> bool {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let Some(l) = self.mounts.iter().find(|m| m.kind == MountKind::Local) else { return false };
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let mark = l.real.join("locks").join(mark_name(std::process::id(), n));
        let dirty = || self.dirty.lock().unwrap_or_else(|e| e.into_inner());
        dirty().marks.insert(n, false);
        let made = fs::write(&mark, "").is_ok();
        let mut d = dirty();
        if made { d = self.marked.wait_timeout_while(d, TOLD, |d| !d.all && d.marks.get(&n) == Some(&false)).unwrap_or_else(|e| e.into_inner()).0; }
        let told = d.marks.remove(&n) == Some(true);
        drop(d);
        let _ = fs::remove_file(&mark);
        told
    }

    fn st(&self) -> MutexGuard<'_, State> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }

    pub fn cursor(&self) -> u64 { self.st().seq }

    pub fn resolve(&self, p: &str) -> Result<(&Mount, PathBuf), Fail> {
        if !p.starts_with('/') || p.split(['/', '\\']).any(|s| s == "..") || p.contains('\0') { return Err(Fail::Forbidden); }
        let p = p.trim_end_matches('/');
        let m = self.mounts.iter().filter(|m| p == m.virt || p.strip_prefix(m.virt.as_str()).is_some_and(|r| r.starts_with('/'))).max_by_key(|m| m.virt.len()).ok_or(Fail::Forbidden)?;
        let rest = p[m.virt.len()..].trim_start_matches('/');
        Ok((m, if rest.is_empty() { m.real.clone() } else { m.real.join(rest) }))
    }

    fn writable(&self, p: &str) -> Result<PathBuf, Fail> {
        let (m, real) = self.resolve(p)?;
        if !m.rw { return Err(Fail::Forbidden); }
        Ok(real)
    }

    fn listed(&self, m: &Mount, rel: &str, name: &str, dir: bool, beside: &[String]) -> bool {
        match m.kind {
            MountKind::Top => !dir || name == fdl_core::store::INTERNAL || !fdl_core::shown::skips_dir(name, rel.rsplit('/').nth(1).unwrap_or(""), beside),
            MountKind::Local => match rel.split_once('/') {
                None => !dir || name == "libraries" || name == "locks",
                Some((top, rest)) => (top == "libraries" || top == "locks") && !rest.contains('/') && self.keys.iter().any(|k| rest.starts_with(&format!("{k}."))),
            },
            MountKind::Settings => true,
        }
    }

    fn walk(&self, m: &Mount, real: &Path, virt: &str, rel: &str, out: &mut BTreeMap<String, Seen>) {
        let Ok(rd) = fs::read_dir(real) else { return };
        let all: Vec<(String, fs::DirEntry, fs::FileType)> = rd.flatten().filter_map(|e| { let t = e.file_type().ok()?; Some((e.file_name().into_string().ok()?, e, t)) }).collect();
        let names: Vec<String> = all.iter().map(|(n, ..)| n.clone()).collect();
        for (name, e, t) in all {
            if t.is_symlink() { continue; }
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if !self.listed(m, &r, &name, t.is_dir(), &names) { continue; }
            let Ok(md) = e.metadata() else { continue };
            let v = format!("{virt}/{name}");
            out.insert(v.clone(), seen_of(&md));
            if md.is_dir() { self.walk(m, &real.join(&name), &v, &r, out); }
        }
    }

    fn scan(&self, under: Option<&str>) -> BTreeMap<String, Seen> {
        let mut out = BTreeMap::new();
        for m in &self.mounts {
            let (real, virt, rel) = match under {
                None => (m.real.clone(), m.virt.clone(), String::new()),
                Some(p) => match self.resolve(p) {
                    Ok((mm, real)) if std::ptr::eq(mm, m) => {
                        let rel = p.trim_end_matches('/')[m.virt.len()..].trim_start_matches('/').to_string();
                        let Ok(md) = fs::symlink_metadata(&real) else { continue };
                        if !rel.is_empty() {
                            let name = rel.rsplit('/').next().unwrap_or("");
                            let beside: Vec<String> = real.parent().and_then(|d| fs::read_dir(d).ok()).map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
                            if md.file_type().is_symlink() || !self.listed(m, &rel, name, md.is_dir(), &beside) { continue; }
                        }
                        out.insert(p.trim_end_matches('/').to_string(), seen_of(&md));
                        if !md.is_dir() { continue; }
                        (real, p.trim_end_matches('/').to_string(), rel)
                    }
                    _ => continue,
                },
            };
            if under.is_none() { if let Ok(md) = fs::metadata(&real) { out.insert(virt.clone(), seen_of(&md)); } else { continue; } }
            self.walk(m, &real, &virt, &rel, &mut out);
        }
        out
    }

    fn apply(&self, st: &mut State, under: Option<&str>, client: Option<&str>) {
        let now = self.scan(under);
        self.diff(st, under, now, client);
    }

    fn diff(&self, st: &mut State, under: Option<&str>, now: BTreeMap<String, Seen>, client: Option<&str>) {
        let inside = |k: &str| under.is_none_or(|u| { let u = u.trim_end_matches('/'); k == u || k.strip_prefix(u).is_some_and(|r| r.starts_with('/')) });
        let from = under.map_or(String::new(), |u| u.trim_end_matches('/').to_string());
        let gone: Vec<String> = st.seen.range(from.clone()..).map(|(k, _)| k).take_while(|k| k.starts_with(&from)).filter(|k| inside(k) && !now.contains_key(*k)).cloned().collect();
        let mut moved = !gone.is_empty();
        for k in gone { st.seen.remove(&k); st.seq += 1; let s = st.seq; st.changed.insert(k, (s, client.map(str::to_string))); }
        for (k, v) in now {
            if st.seen.get(&k) == Some(&v) { continue; }
            st.seq += 1;
            let s = st.seq;
            st.changed.insert(k.clone(), (s, client.map(str::to_string)));
            st.seen.insert(k, v);
            moved = true;
        }
        if moved { self.moved.notify_all(); }
    }

    fn settle(&self, st: &mut State) {
        let paths = std::mem::take(&mut self.dirty.lock().unwrap_or_else(|e| e.into_inner()).paths);
        for p in paths { self.refresh(st, &p); }
    }

    fn refresh(&self, st: &mut State, p: &str) {
        let p = p.trim_end_matches('/');
        let root = self.mounts.iter().any(|m| m.virt == p);
        if !root && !p.rsplit_once('/').is_some_and(|(up, _)| st.seen.get(up).is_some_and(|s| s.dir)) { return }
        let Ok((_, real)) = self.resolve(p) else { return };
        if !root && let Some((up, _)) = p.rsplit_once('/') { self.restat(st, up); }
        let dir_now = fs::symlink_metadata(&real).is_ok_and(|m| m.is_dir());
        if !(dir_now && st.seen.get(p).is_some_and(|s| s.dir)) { return self.apply(st, Some(p), None) }
        let names: BTreeSet<String> = fs::read_dir(&real).map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
        let pre = format!("{p}/");
        let known: BTreeSet<String> = st.seen.range(pre.clone()..).take_while(|(k, _)| k.starts_with(&pre)).filter(|(k, _)| !k[pre.len()..].contains('/')).map(|(k, _)| k[pre.len()..].to_string()).collect();
        for n in known.symmetric_difference(&names) { self.apply(st, Some(&format!("{pre}{n}")), None); }
        self.restat(st, p);
    }

    fn restat(&self, st: &mut State, p: &str) {
        if !st.seen.get(p).is_some_and(|s| s.dir) { return }
        let Ok((_, real)) = self.resolve(p) else { return };
        if let Ok(md) = fs::metadata(&real) && md.is_dir() && st.seen.get(p) != Some(&seen_of(&md)) {
            st.seq += 1;
            let n = st.seq;
            st.changed.insert(p.to_string(), (n, None));
            st.seen.insert(p.to_string(), seen_of(&md));
            self.moved.notify_all();
        }
    }

    pub fn rescan(&self) {
        let watched = self.watcher.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let lost = std::mem::take(&mut self.dirty.lock().unwrap_or_else(|e| e.into_inner()).all);
        if !watched || lost || self.whole_at.lock().unwrap_or_else(|e| e.into_inner()).elapsed() >= WHOLE {
            for tries in 1.. {
                let seq = self.st().seq;
                self.dirty.lock().unwrap_or_else(|e| e.into_inner()).paths.clear();
                let now = self.scan(None);
                let mut st = self.st();
                if st.seq != seq && tries < 3 { continue }
                let now = if st.seq != seq { self.scan(None) } else { now };
                self.diff(&mut st, None, now, None);
                break;
            }
            *self.whole_at.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        } else {
            let mut st = self.st();
            self.settle(&mut st);
        }
        let mut locks = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        locks.retain(|_, (f, at)| { let keep = at.elapsed() < LEASE; if !keep { let _ = f.unlock(); } keep });
    }

    fn records(&self, paths: Vec<(String, Option<Seen>)>) -> Vec<u8> {
        let wanted: Vec<usize> = paths.iter().enumerate().filter(|(_, (p, s))| s.as_ref().is_some_and(|s| !s.dir && inline(p, s.size))).map(|(i, _)| i).collect();
        let read = |i: &usize| self.resolve(&paths[*i].0).ok().and_then(|(_, real)| fs::read(real).ok());
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8).min(wanted.len() / 64 + 1);
        let mut bytes: HashMap<usize, Option<Vec<u8>>> = HashMap::with_capacity(wanted.len());
        if threads <= 1 { bytes.extend(wanted.iter().map(|i| (*i, read(i)))); } else {
            let chunk = wanted.len().div_ceil(threads);
            std::thread::scope(|sc| {
                let parts: Vec<_> = wanted.chunks(chunk).map(|c| sc.spawn(move || c.iter().map(|i| (*i, read(i))).collect::<Vec<_>>())).collect();
                for h in parts { if let Ok(v) = h.join() { bytes.extend(v); } }
            });
        }
        let mut out = vec![];
        for (i, (p, s)) in paths.into_iter().enumerate() {
            let put = |out: &mut Vec<u8>, kind: u8, token: &str, size: u64, mtime: u64| {
                out.push(kind);
                out.extend((p.len() as u32).to_le_bytes()); out.extend(p.as_bytes());
                out.extend((token.len() as u32).to_le_bytes()); out.extend(token.as_bytes());
                out.extend(size.to_le_bytes()); out.extend(mtime.to_le_bytes());
            };
            match s {
                None => put(&mut out, 3, "", 0, 0),
                Some(s) if s.dir => put(&mut out, 0, "", 0, s.mtime),
                Some(s) if inline(&p, s.size) => match bytes.remove(&i).flatten() {
                    Some(b) => { put(&mut out, 1, &s.token, b.len() as u64, s.mtime); out.extend(b); }
                    None => put(&mut out, 3, "", 0, 0),
                },
                Some(s) => put(&mut out, 2, &s.token, s.size, s.mtime),
            }
        }
        out
    }

    pub fn snapshot(&self) -> (Vec<u8>, u64) {
        let (list, seq) = { let st = self.st(); (st.seen.iter().map(|(k, v)| (k.clone(), Some(v.clone()))).collect(), st.seq) };
        (self.records(list), seq)
    }

    fn since(st: &State, client: &str, n: u64) -> Vec<(String, Option<Seen>)> {
        let mut v: Vec<(String, Option<Seen>)> = st.changed.iter().filter(|(_, (s, by))| *s > n && by.as_deref() != Some(client)).map(|(k, _)| (k.clone(), st.seen.get(k).cloned())).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    pub fn changes(&self, client: &str, n: u64, wait: Duration) -> (Vec<u8>, u64) {
        let until = Instant::now() + wait;
        let mut st = self.st();
        loop {
            let list = Self::since(&st, client, n);
            let left = until.saturating_duration_since(Instant::now());
            if !list.is_empty() || left.is_zero() { let seq = st.seq; drop(st); return (self.records(list), seq); }
            st = self.moved.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn check(real: &Path, base: Option<&str>) -> Result<(), Fail> {
        let base = base.ok_or_else(|| Fail::Bad("base: the version token last seen".into()))?;
        let now = token_now(real);
        if base != "*" && base != now { return Err(Fail::Conflict(now)); }
        Ok(())
    }

    fn write(&self, client: &str, at: &[&str], f: impl FnOnce() -> Result<(), Fail>) -> Result<(), Fail> {
        let mut st = self.st();
        f()?;
        for p in at {
            self.apply(&mut st, Some(p), Some(client));
            let up = p.trim_end_matches('/').rsplit_once('/').map(|(u, _)| u.to_string()).filter(|u| st.seen.contains_key(u));
            if let Some(up) = up && let Ok((_, real)) = self.resolve(&up) && let Ok(md) = fs::metadata(real) && st.seen.get(&up) != Some(&seen_of(&md)) {
                st.seq += 1;
                let n = st.seq;
                st.changed.insert(up.clone(), (n, Some(client.to_string())));
                st.seen.insert(up, seen_of(&md));
            }
        }
        Ok(())
    }

    pub fn put(&self, client: &str, p: &str, base: Option<&str>, bytes: &[u8]) -> Result<String, Fail> {
        let real = self.writable(p)?;
        self.write(client, &[p], || {
            Self::check(&real, base)?;
            let dir = real.parent().ok_or(Fail::Forbidden)?;
            if !dir.is_dir() { return Err(Fail::NotFound); }
            let tmp = dir.join(format!(".{}.omn-put-{}", real.file_name().unwrap_or_default().to_string_lossy(), uuid::Uuid::new_v4().simple()));
            let r = fs::File::create(&tmp).and_then(|mut f| { f.write_all(bytes)?; f.sync_all() }).and_then(|_| fs::rename(&tmp, &real));
            if r.is_err() { let _ = fs::remove_file(&tmp); }
            Ok(r?)
        })?;
        Ok(token_now(&real))
    }

    pub fn mkdir(&self, client: &str, p: &str) -> Result<(), Fail> {
        let real = self.writable(p)?;
        self.write(client, &[p], || match fs::create_dir(&real) { Err(_) if real.is_dir() => Ok(()), r => Ok(r?) })
    }

    pub fn remove(&self, client: &str, p: &str, base: Option<&str>) -> Result<(), Fail> {
        let real = self.writable(p)?;
        self.write(client, &[p], || { Self::check(&real, base)?; Ok(fs::remove_file(&real)?) })
    }

    pub fn rmdir(&self, client: &str, p: &str, all: bool) -> Result<(), Fail> {
        let real = self.writable(p)?;
        if self.mounts.iter().any(|m| m.real == real) { return Err(Fail::Forbidden); }
        self.write(client, &[p], || Ok(if all { fs::remove_dir_all(&real) } else { fs::remove_dir(&real) }?))
    }

    pub fn rename(&self, client: &str, from: &str, to: &str, base: Option<&str>) -> Result<String, Fail> {
        let (a, b) = (self.writable(from)?, self.writable(to)?);
        if self.mounts.iter().any(|m| m.real == a || m.real == b) { return Err(Fail::Forbidden); }
        self.write(client, &[from, to], || {
            if fs::symlink_metadata(&a).is_err() { return Err(Fail::NotFound); }
            Self::check(&b, base)?;
            Ok(fs::rename(&a, &b)?)
        })?;
        Ok(token_now(&b))
    }

    pub fn real(&self, p: &str) -> Result<PathBuf, Fail> { Ok(self.resolve(p)?.1) }

    pub fn change<R>(&self, client: &str, p: &str, f: impl FnOnce(&Path) -> Result<R, Fail>) -> Result<(R, Vec<u8>), Fail> {
        let real = self.writable(p)?;
        let mut out = None;
        self.write(client, &[p], || { out = Some(f(&real)?); Ok(()) })?;
        let p = p.trim_end_matches('/').to_string();
        let seen = self.st().seen.get(&p).cloned();
        let rec = if seen.is_some() { self.records(vec![(p, seen)]) } else { vec![] };
        Ok((out.ok_or_else(|| Fail::Io("no answer".into()))?, rec))
    }

    pub fn read(&self, p: &str) -> Result<Vec<u8>, Fail> {
        let (_, real) = self.resolve(p)?;
        Ok(fs::read(real)?)
    }

    pub fn lock(&self, client: &str, p: &str, since: u64, wait: Duration) -> Result<Option<(Vec<u8>, u64)>, Fail> {
        let real = self.writable(p)?;
        let key = (client.to_string(), p.to_string());
        let held = { let mut l = self.locks.lock().unwrap_or_else(|e| e.into_inner()); l.get_mut(&key).map(|(_, at)| *at = Instant::now()).is_some() };
        if !held {
            if let Some(d) = real.parent() { fs::create_dir_all(d)?; }
            let f = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&real)?;
            let until = Instant::now() + wait;
            loop {
                match f.try_lock() {
                    Ok(()) => break,
                    Err(fs::TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(15)),
                    Err(fs::TryLockError::WouldBlock) => return Ok(None),
                    Err(fs::TryLockError::Error(e)) => return Err(e.into()),
                }
            }
            self.locks.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (f, Instant::now()));
        }
        let mut watched = self.watcher.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if watched && self.in_order { watched = self.told() } else if watched { std::thread::sleep(Duration::from_millis(25)); }
        let mut st = self.st();
        if watched && !self.dirty.lock().unwrap_or_else(|e| e.into_inner()).all {
            self.settle(&mut st);
            let name = p.rsplit('/').next().unwrap_or("");
            for (top, names) in &self.owners {
                if names.iter().any(|k| name.starts_with(&format!("{k}."))) { self.apply(&mut st, Some(&format!("{top}/{}", fdl_core::store::INTERNAL)), None); }
            }
        } else {
            { let mut d = self.dirty.lock().unwrap_or_else(|e| e.into_inner()); (d.paths, d.all) = (BTreeSet::new(), false); }
            self.apply(&mut st, None, None);
        }
        let list = Self::since(&st, client, since);
        let seq = st.seq;
        drop(st);
        Ok(Some((self.records(list), seq)))
    }

    pub fn unlock(&self, client: &str, p: &str) {
        if let Some((f, _)) = self.locks.lock().unwrap_or_else(|e| e.into_inner()).remove(&(client.to_string(), p.to_string())) { let _ = f.unlock(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(b: &[u8]) -> Vec<(u8, String)> {
        let (mut at, mut out) = (0, vec![]);
        let u32_at = |at: &mut usize| { let n = u32::from_le_bytes(b[*at..*at + 4].try_into().unwrap()) as usize; *at += 4; n };
        while at < b.len() {
            let kind = b[at]; at += 1;
            let n = u32_at(&mut at); let p = String::from_utf8(b[at..at + n].to_vec()).unwrap(); at += n;
            let n = u32_at(&mut at); at += n;
            let size = u64::from_le_bytes(b[at..at + 8].try_into().unwrap()); at += 16;
            if kind == 1 { at += size as usize; }
            out.push((kind, p));
        }
        out
    }

    fn seen_after(m: &Mirror, since: u64, want: impl Fn(&[(u8, String)]) -> bool) -> (Vec<(u8, String)>, u64) {
        let mut all = vec![];
        for _ in 0..200 {
            m.rescan();
            let (b, n) = m.changes("x", since, Duration::from_millis(50));
            all = paths(&b);
            if want(&all) { return (all, n) }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("not seen: {all:?}")
    }

    #[test]
    fn watched_changes_reach_clients() {
        let d = fdl_core::vfs::TestDir::new("omn-mirror-test");
        let top = d.join("top");
        fs::create_dir_all(top.join("old")).unwrap();
        fs::write(top.join("a.md"), "a").unwrap();
        fs::write(top.join("old/b.md"), "b").unwrap();
        let m = Mirror::new(&[("k".into(), top.clone())], d.join("local"), d.join("settings"));
        let v = |rel: &str| format!("{}/{rel}", virt_of(&top));
        let (snap, start) = m.snapshot();
        assert!(paths(&snap).contains(&(1, v("old/b.md"))));
        fs::write(top.join("a.md"), "changed").unwrap();
        fs::write(top.join("c.md"), "c").unwrap();
        fs::create_dir_all(top.join("new/deep")).unwrap();
        fs::write(top.join("new/deep/d.md"), "d").unwrap();
        fs::create_dir_all(top.join("node_modules/x")).unwrap();
        fs::write(top.join("node_modules/x/e.md"), "e").unwrap();
        fs::remove_dir_all(top.join("old")).unwrap();
        let want = [(1, v("a.md")), (1, v("c.md")), (0, v("new")), (0, v("new/deep")), (1, v("new/deep/d.md")), (3, v("old")), (3, v("old/b.md"))];
        let (got, _) = seen_after(&m, start, |got| want.iter().all(|w| got.contains(w)));
        assert!(!got.iter().any(|(_, p)| p.contains("node_modules/x")), "{got:?}");
        let (_, n) = m.changes("x", 0, Duration::ZERO);
        assert!(m.put("x", &v("c.md"), Some("*"), b"mine").is_ok());
        std::thread::sleep(Duration::from_millis(200));
        m.rescan();
        let (b, _) = m.changes("x", n, Duration::from_millis(100));
        assert!(paths(&b).iter().all(|(_, p)| p != &v("c.md")), "{:?}", paths(&b));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_lock_sees_what_came_before_it() {
        let d = fdl_core::vfs::TestDir::new("omn-mirror-lock");
        let top = d.join("top");
        for i in 0..20 { fs::create_dir_all(top.join(format!("f{i}"))).unwrap(); }
        let m = Mirror::new(&[("k".into(), top.clone())], d.join("local"), d.join("settings"));
        let mut since = m.cursor();
        for r in 0..200 {
            let rel = format!("f{}/n{}.md", r * 7 % 20, r % 50);
            fs::write(top.join(&rel), format!("text {r}")).unwrap();
            let Ok(Some((b, n))) = m.lock("x", "/tmp/oh-my-notes/locks/other.lock", since, Duration::ZERO) else { panic!("no lock") };
            let got = paths(&b);
            assert!(got.contains(&(1, format!("{}/{rel}", virt_of(&top)))), "{r}: {got:?}");
            assert!(!got.iter().any(|(_, p)| p.contains(MARK)), "{got:?}");
            since = n;
            m.unlock("x", "/tmp/oh-my-notes/locks/other.lock");
        }
        assert!(!paths(&m.snapshot().0).iter().any(|(_, p)| p.contains(MARK)));
        assert!(fs::read_dir(d.join("local/locks")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(MARK)));
    }

    #[test]
    fn a_silent_watcher_costs_a_whole_look() {
        let d = fdl_core::vfs::TestDir::new("omn-mirror-silent");
        let top = d.join("top");
        fs::create_dir_all(&top).unwrap();
        let m = Mirror::new(&[("k".into(), top.clone())], d.join("local"), d.join("settings"));
        if !m.in_order { return; }
        *m.watcher.lock().unwrap() = notify::recommended_watcher(|_: notify::Result<notify::Event>| {}).ok();
        fs::write(top.join("a.md"), "a").unwrap();
        let Ok(Some((b, _))) = m.lock("x", "/tmp/oh-my-notes/locks/other.lock", 0, Duration::ZERO) else { panic!("no lock") };
        assert!(paths(&b).contains(&(1, format!("{}/a.md", virt_of(&top)))));
    }

    #[test]
    fn only_its_own_marks_count() {
        let me = std::process::id();
        assert_eq!(own_mark(&mark_name(me, 7)), Some(7));
        assert_eq!(own_mark(&mark_name(me + 1, 7)), None);
        assert_eq!((own_mark(&format!("{MARK}{me}1-7")), own_mark("k.lock")), (None, None));
    }
}
