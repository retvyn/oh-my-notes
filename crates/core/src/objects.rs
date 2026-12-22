use crate::remote::Sha;
use crate::remote::cloud::object::{Commit, Item, ItemKind, Kind, Node, OBJECT_VERSION, decode_tree, object_sha};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const DIR: &str = "objects";
pub const BLOB_LIMIT: u64 = 20 << 20;
pub const WINDOW_MS: u64 = 5 * 60_000;
pub const COMMIT_EVERY_MS: u64 = 60_000;
pub const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_millis(200);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Sha>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pending: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<Sha, String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<Sha>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub saved: BTreeSet<String>,
}

pub fn version_key(commit: &str, path: &str) -> String { format!("{commit}:{path}") }

pub const MOVED: &str = "Oh-My-Note-Moved: ";
pub const IMPORTED: &str = "Oh-My-Note-Import: ";

pub fn moves_of(message: &str) -> Vec<(String, String)> {
    message.lines().filter_map(|l| l.strip_prefix(MOVED)?.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

pub fn moved_back(path: &str, moves: &[(String, String)]) -> String {
    for (a, b) in moves.iter().rev() {
        if path == b { return a.clone() }
        if let Some(rest) = path.strip_prefix(b.as_str()).and_then(|r| r.strip_prefix('/')) { return format!("{a}/{rest}") }
    }
    path.to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub commit: Sha,
    pub time: u64,
    pub path: String,
    pub sha: Option<Sha>,
    pub size: u64,
    pub device_name: String,
}

pub struct Snap { pub key: String, pub ms: u64, pub rel: String, pub file: PathBuf, pub label: Option<String> }

fn is_zero(n: &u64) -> bool { *n == 0 }

fn writers_of(message: &str) -> BTreeSet<(String, String)> { crate::writers::parse(message).into_iter().map(|(w, b, _)| (w, b)).collect() }

#[derive(Clone)]
enum Cached { Tree(Vec<Item>), Commit(Box<Commit>) }
static CACHE: std::sync::Mutex<Option<std::collections::HashMap<Sha, Cached>>> = std::sync::Mutex::new(None);
const CACHE_MAX: usize = 20_000;
fn cached(sha: &str) -> Option<Cached> { CACHE.lock().unwrap().as_ref()?.get(sha).cloned() }
fn cache(sha: &str, c: Cached) {
    let mut m = CACHE.lock().unwrap();
    let m = m.get_or_insert_with(Default::default);
    if m.len() >= CACHE_MAX { m.clear() }
    m.insert(sha.to_string(), c);
}

pub struct Objects { dir: PathBuf, root: PathBuf, device: String, device_name: String }

pub const BASELINE: &str = "Oh-My-Note-Baseline";

pub fn recorded(rel: &str) -> bool { !(rel.is_empty() || rel == ".ohmynote" || rel.starts_with(".ohmynote/")) }

impl Objects {
    pub fn at(root: &Path, omn_dir: &Path, device: &str, device_name: &str) -> Objects {
        Objects { dir: omn_dir.join(DIR), root: root.to_path_buf(), device: device.into(), device_name: device_name.into() }
    }

    fn path(&self, sha: &str) -> PathBuf { self.dir.join(&sha[..2]).join(&sha[2..]) }

    pub fn has(&self, sha: &str) -> bool { sha.len() == 40 && crate::vfs::metadata(self.path(sha)).is_ok() }

    pub fn put(&self, kind: Kind, bytes: &[u8]) -> Result<Sha> {
        let sha = object_sha(kind, bytes);
        if self.has(&sha) { return Ok(sha) }
        let mut raw = format!("{} {}\0", kind.name(), bytes.len()).into_bytes();
        raw.extend_from_slice(bytes);
        let p = self.path(&sha);
        crate::vfs::create_dir_all(p.parent().unwrap())?;
        crate::store::write_atomic(&p, &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6))?;
        Ok(sha)
    }

    pub fn get(&self, sha: &str) -> Option<(Kind, Vec<u8>)> {
        if sha.len() != 40 { return None }
        let p = self.path(sha);
        let bytes = crate::vfs::read(&p).ok().or_else(|| (2..5).find_map(|n| crate::vfs::read(p.with_file_name(format!("{} {n}", &sha[2..]))).ok()))?;
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&bytes).ok()?;
        let nul = raw.iter().position(|&b| b == 0)?;
        let (kind, len) = std::str::from_utf8(&raw[..nul]).ok()?.split_once(' ')?;
        let (kind, bytes) = (Kind::parse(kind)?, raw[nul + 1..].to_vec());
        (len.parse::<usize>().ok()? == bytes.len() && object_sha(kind, &bytes) == sha).then_some((kind, bytes))
    }

    pub fn tree(&self, sha: &str) -> Result<Vec<Item>> {
        if let Some(Cached::Tree(t)) = cached(sha) { return Ok(t) }
        match self.get(sha) {
            Some((Kind::Tree, b)) => { let t = decode_tree(&b).map_err(|e| anyhow::anyhow!("{e}"))?; cache(sha, Cached::Tree(t.clone())); Ok(t) }
            _ => anyhow::bail!("历史里缺少目录 {}", &sha[..sha.len().min(12)]),
        }
    }

    pub fn commit(&self, sha: &str) -> Option<Commit> {
        if let Some(Cached::Commit(c)) = cached(sha) { return Some(*c) }
        let c = match self.get(sha) { Some((Kind::Commit, b)) => Commit::decode(&b).ok()?, _ => return None };
        cache(sha, Cached::Commit(Box::new(c.clone())));
        Some(c)
    }

    fn head_path(&self, device: &str) -> PathBuf { self.dir.join("heads").join(format!("{device}.json")) }

    pub fn head_file(&self, device: Option<&str>) -> HeadFile {
        crate::vfs::read(self.head_path(device.unwrap_or(&self.device))).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn locked<R>(&self, f: impl FnOnce() -> Result<R>) -> Result<R> {
        thread_local! { static HELD: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) }; }
        if HELD.with(|h| h.borrow().contains(&self.dir)) { return f() }
        struct Back(PathBuf);
        impl Drop for Back { fn drop(&mut self) { HELD.with(|h| h.borrow_mut().retain(|d| d != &self.0)) } }
        HELD.with(|h| h.borrow_mut().push(self.dir.clone()));
        let _back = Back(self.dir.clone());
        #[cfg(not(target_family = "wasm"))]
        let _lock = {
            let p = crate::store::local_data_dir().join("locks").join(format!("objects-{}.lock", &crate::sync_base::blob_sha(self.dir.to_string_lossy().as_bytes())[..16]));
            crate::vfs::create_dir_all(p.parent().unwrap())?;
            let f = crate::vfs::OpenOptions::new().create(true).truncate(false).write(true).open(&p)?;
            f.lock()?;
            f
        };
        anyhow::ensure!(crate::vfs::PathExt::fs_is_dir(self.root.as_path()), "{} is gone", self.root.display());
        f()
    }

    fn save_head(&self, h: &HeadFile) -> Result<()> {
        let p = self.head_path(&self.device);
        let bytes = serde_json::to_vec_pretty(h)?;
        if crate::vfs::read(&p).is_ok_and(|b| b == bytes) { return Ok(()) }
        crate::vfs::create_dir_all(p.parent().unwrap())?;
        crate::store::write_atomic(&p, &bytes)
    }

    pub fn head(&self) -> Option<Sha> { self.head_file(None).head }

    pub fn note<S: AsRef<str>>(&self, paths: impl IntoIterator<Item = S>) -> Result<()> {
        let paths: Vec<String> = paths.into_iter().map(|p| p.as_ref().to_string()).filter(|p| recorded(p)).collect();
        if paths.is_empty() { return Ok(()) }
        self.locked(|| {
            let mut h = self.head_file(None);
            let n = h.pending.len();
            h.pending.extend(paths);
            if h.pending.len() == n { return Ok(()) }
            self.save_head(&h)
        })
    }

    pub fn note_moves(&self, moves: &[(String, String)]) -> Result<()> {
        let moves: Vec<_> = moves.iter().filter(|(a, b)| recorded(a) && recorded(b)).cloned().collect();
        if moves.is_empty() { return Ok(()) }
        self.locked(|| { let mut h = self.head_file(None); h.moves.extend(moves); self.save_head(&h) })
    }

    pub fn due(&self, now_ms: u64) -> bool { now_ms.saturating_sub(self.head_file(None).at) >= COMMIT_EVERY_MS }

    pub fn empty(&self) -> bool { self.heads().iter().all(|(_, h)| h.head.is_none()) }

    pub fn baseline(&self, files: &[(String, Sha, u64)], now_ms: u64) -> Result<Option<Sha>> {
        self.locked(|| {
            if !self.empty() { return Ok(None) }
            let fetch = |s: &str| self.tree(s).map_err(|e| crate::remote::Error::Other(e.to_string()));
            let mut node = Node::default();
            for (rel, sha, size) in files.iter().filter(|f| recorded(&f.0)) { node.set(rel, Some(Item::file("", sha.clone(), *size, None)), &fetch).map_err(|e| anyhow::anyhow!("{e}"))?; }
            let mut trees = vec![];
            let tree = node.write(&mut trees);
            for (_, b) in &trees { self.put(Kind::Tree, b)?; }
            let mut h = self.head_file(None);
            let sha = self.put(Kind::Commit, &self.make(tree, None, now_ms, BASELINE).encode())?;
            (h.head, h.open) = (Some(sha.clone()), false);
            self.save_head(&h)?;
            Ok(Some(sha))
        })
    }

    pub fn keep(&self, previous: &[u8]) -> Result<()> {
        if previous.len() as u64 > BLOB_LIMIT { return Ok(()) }
        self.put(Kind::Blob, previous).map(|_| ())
    }

    fn make(&self, tree: Sha, parent: Option<Sha>, time: u64, message: &str) -> Commit {
        Commit { v: OBJECT_VERSION, tree, parent, device: self.device.clone(), device_name: self.device_name.clone(), time, message: message.into(), enc: "none".into(), format: crate::store::FORMAT, app: format!("{}/{}", env!("CARGO_PKG_VERSION"), std::env::consts::OS) }
    }

    fn newest_head(&self) -> Option<Sha> {
        self.heads().into_iter().filter_map(|(_, h)| h.head).filter_map(|s| self.commit(&s).map(|c| (c.time, s))).max().map(|(_, s)| s)
    }

    pub fn commit_pending(&self, message: &dyn Fn(&[String]) -> String, now_ms: u64) -> Result<Option<Sha>> {
        self.locked(|| {
            let h = self.head_file(None);
            if h.pending.is_empty() || self.empty() { return Ok(None) }
            let mut changes = vec![];
            #[cfg_attr(target_family = "wasm", allow(unused_mut))]
            let mut waiting = BTreeSet::new();
            for rel in &h.pending {
                let p = self.root.join(rel);
                #[cfg(not(target_family = "wasm"))]
                if crate::store::in_cloud(&p) { waiting.insert(rel.clone()); continue }
                match crate::vfs::metadata(&p) {
                    Ok(m) if m.is_file() => changes.push((rel.clone(), Some(crate::vfs::read(&p).with_context(|| format!("读 {rel} 失败"))?))),
                    Ok(_) => {}
                    Err(_) => changes.push((rel.clone(), None)),
                }
            }
            let r = self.record_locked(&changes, message, now_ms)?;
            if !waiting.is_empty() { let mut h = self.head_file(None); h.pending.extend(waiting); self.save_head(&h)?; }
            Ok(r)
        })
    }

    pub fn record(&self, changes: &[(String, Option<Vec<u8>>)], message: &dyn Fn(&[String]) -> String, now_ms: u64) -> Result<Option<Sha>> {
        self.locked(|| self.record_locked(changes, message, now_ms))
    }

    fn record_locked(&self, changes: &[(String, Option<Vec<u8>>)], message: &dyn Fn(&[String]) -> String, now_ms: u64) -> Result<Option<Sha>> {
        let mut h = self.head_file(None);
        let base = h.head.clone().or_else(|| self.newest_head());
        let head = base.as_ref().and_then(|s| self.commit(s).map(|c| (s.clone(), c)));
        let fetch = |s: &str| self.tree(s).map_err(|e| crate::remote::Error::Other(e.to_string()));
        let mut node = Node::open(head.as_ref().map(|(_, c)| c.tree.as_str()), &fetch).map_err(|e| anyhow::anyhow!("{e}"))?;
        for (rel, bytes) in changes {
            if !recorded(rel) { continue }
            let item = match bytes {
                Some(b) => {
                    let sha = if b.len() as u64 <= BLOB_LIMIT { self.put(Kind::Blob, b)? } else { crate::sync_base::blob_sha(b) };
                    Some(Item::file("", sha, b.len() as u64, None))
                }
                None => None,
            };
            node.set(rel, item, &fetch).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        let mut trees = vec![];
        let tree = node.write(&mut trees);
        for (_, b) in &trees { self.put(Kind::Tree, b)?; }
        let mut pending_changed = false;
        for (rel, _) in changes { pending_changed |= h.pending.remove(rel); }
        if head.as_ref().is_some_and(|(_, c)| c.tree == tree) {
            let moves_changed = !h.moves.is_empty();
            h.moves.clear();
            if pending_changed || moves_changed {
                self.save_head(&h)?;
            }
            return Ok(None);
        }
        let changed = |from: Option<&str>| -> Result<Vec<String>> {
            let mut out = vec![];
            crate::remote::cloud::object::diff(from, Some(&tree), "", &fetch, &mut out).map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(out.into_iter().map(|(p, _, _)| p).collect())
        };
        let mine = h.head.is_some() && h.open;
        let amend = match &head {
            Some((_, c)) if mine && c.device == self.device && c.message != BASELINE && now_ms.saturating_sub(c.time) < WINDOW_MS => {
                let from = c.parent.as_ref().and_then(|p| self.commit(p)).map(|p| p.tree);
                let m = message(&changed(from.as_deref())?);
                (writers_of(&m) == writers_of(&c.message)).then(|| (c.parent.clone(), c.time, m))
            }
            _ => None,
        };
        let (parent, time, mut m, mut moves) = match amend {
            Some((p, t, m)) => (p, t, m, head.as_ref().map(|(_, c)| moves_of(&c.message)).unwrap_or_default()),
            None => (head.as_ref().map(|(s, _)| s.clone()), now_ms, message(&changed(head.as_ref().map(|(_, c)| c.tree.as_str()))?), vec![]),
        };
        moves.append(&mut h.moves);
        for (a, b) in &moves { m.push_str(&format!("{MOVED}{a}\t{b}\n")) }
        let sha = self.put(Kind::Commit, &self.make(tree, parent, time, &m).encode())?;
        (h.head, h.open, h.at) = (Some(sha.clone()), true, now_ms);
        self.save_head(&h)?;
        Ok(Some(sha))
    }

    pub fn seal(&self) -> Result<()> {
        self.locked(|| {
            let mut h = self.head_file(None);
            if !h.open { return Ok(()) }
            h.open = false;
            self.save_head(&h)
        })
    }

    pub fn name(&self, commit: &str, name: Option<&str>) -> Result<()> {
        self.locked(|| {
            let mut h = self.head_file(None);
            match name { Some(n) => { h.names.insert(commit.into(), n.into()); } None => { h.names.remove(commit); } }
            if h.head.as_deref() == Some(commit) { h.open = false }
            self.save_head(&h)
        })
    }

    pub fn heads(&self) -> Vec<(String, HeadFile)> {
        let Ok(rd) = crate::vfs::read_dir(self.dir.join("heads")) else { return vec![] };
        let mut out: Vec<(String, HeadFile)> = rd.flatten().filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let id = n.strip_suffix(".json")?.to_string();
            let h = serde_json::from_slice(&crate::vfs::read(e.path()).ok()?).ok()?;
            Some((id, h))
        }).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    pub fn names(&self) -> BTreeMap<Sha, String> { self.heads().into_iter().flat_map(|(_, h)| h.names).collect() }

    pub fn log(&self) -> Vec<(Sha, Commit)> {
        let mut seen = HashSet::new();
        let mut out = vec![];
        for at in self.heads().into_iter().flat_map(|(_, h)| [h.head, h.import]) {
            let mut at = at;
            while let Some(s) = at {
                if !seen.insert(s.clone()) { break }
                let Some(c) = self.commit(&s) else { break };
                at = c.parent.clone();
                out.push((s, c));
            }
        }
        let parent: HashMap<&Sha, Option<&Sha>> = out.iter().map(|(s, c)| (s, c.parent.as_ref())).collect();
        let mut depth: HashMap<Sha, usize> = HashMap::new();
        for (s, _) in &out {
            let mut up = vec![];
            let mut at = Some(s);
            let mut d = 0;
            while let Some(x) = at {
                if let Some(&k) = depth.get(x) { d = k + 1; break }
                up.push(x);
                at = parent.get(x).copied().flatten();
            }
            for x in up.into_iter().rev() { depth.insert(x.clone(), d); d += 1 }
        }
        out.sort_by(|a, b| a.1.time.cmp(&b.1.time).then(depth[&a.0].cmp(&depth[&b.0])).then(a.0.cmp(&b.0)));
        out
    }

    #[cfg(not(target_family = "wasm"))]
    fn fetch(&self) -> impl Fn(&str) -> crate::remote::Result<Vec<Item>> + '_ { |s: &str| self.tree(s).map_err(|e| crate::remote::Error::Other(e.to_string())) }

    pub fn item_at(&self, tree: &str, path: &str) -> Option<Item> {
        let mut t = tree.to_string();
        let parts: Vec<&str> = path.split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            let it = self.tree(&t).ok()?.into_iter().find(|it| it.name == *part)?;
            if i + 1 == parts.len() { return (it.kind == ItemKind::File).then_some(it) }
            if it.kind != ItemKind::Dir { return None }
            t = it.sha;
        }
        None
    }

    pub fn versions_of(&self, path: &str) -> Vec<Seen> {
        let mut out: Vec<Seen> = vec![];
        let hidden = self.hidden();
        let mut p = moved_back(path, &self.head_file(None).moves);
        let mut seen = HashSet::new();
        for (id, c) in self.log().into_iter().rev() {
            let now = self.item_at(&c.tree, &p);
            let back = moved_back(&p, &moves_of(&c.message));
            let before = c.parent.as_ref().and_then(|s| self.commit(s)).and_then(|pc| self.item_at(&pc.tree, &back));
            if now.as_ref().map(|i| &i.sha) != before.as_ref().map(|i| &i.sha) && !hidden.contains(&version_key(&id, &p)) && seen.insert((c.time, now.as_ref().map(|i| i.sha.clone()))) {
                out.push(Seen { commit: id, time: c.time, path: p.clone(), size: now.as_ref().and_then(|i| i.size).unwrap_or(0), sha: now.map(|i| i.sha), device_name: c.device_name });
            }
            p = back;
        }
        out
    }

    pub fn readable(&self, sha: &str, path: &str) -> bool {
        self.has(sha) || (2..5).any(|n| crate::vfs::metadata(self.path(sha).with_file_name(format!("{} {n}", &sha[2..]))).is_ok())
            || crate::vfs::read(self.root.join(path)).is_ok_and(|b| crate::sync_base::blob_sha(&b) == sha)
    }

    pub fn imported(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        for (_, h) in self.heads() {
            let mut at = h.import;
            while let Some(s) = at {
                let Some(c) = self.commit(&s) else { break };
                if let Some(k) = c.message.strip_prefix(IMPORTED) && !out.insert(k.trim_end().to_string()) { break }
                at = c.parent;
            }
        }
        out
    }

    pub fn import(&self, snaps: &mut [Snap]) -> Result<usize> {
        let done = self.imported();
        snaps.sort_by(|a, b| a.ms.cmp(&b.ms).then(a.key.cmp(&b.key)));
        self.locked(|| {
            let mut h = self.head_file(None);
            let fetch = |s: &str| self.tree(s).map_err(|e| crate::remote::Error::Other(e.to_string()));
            let mut n = 0;
            for s in snaps.iter().filter(|s| !done.contains(&s.key) && recorded(&s.rel)) {
                let Ok(bytes) = crate::vfs::read(&s.file) else { continue };
                if bytes.len() as u64 > BLOB_LIMIT { continue }
                let tree = h.import.as_ref().and_then(|c| self.commit(c)).map(|c| c.tree);
                let mut node = Node::open(tree.as_deref(), &fetch).map_err(|e| anyhow::anyhow!("{e}"))?;
                let sha = self.put(Kind::Blob, &bytes)?;
                node.set(&s.rel, Some(Item::file("", sha, bytes.len() as u64, None)), &fetch).map_err(|e| anyhow::anyhow!("{e}"))?;
                let mut trees = vec![];
                let tree = node.write(&mut trees);
                for (_, b) in &trees { self.put(Kind::Tree, b)?; }
                let c = Commit { v: OBJECT_VERSION, tree, parent: h.import.clone(), device: "import".into(), device_name: String::new(), time: s.ms, message: format!("{IMPORTED}{}\n", s.key), enc: "none".into(), format: 0, app: String::new() };
                let id = self.put(Kind::Commit, &c.encode())?;
                if let Some(l) = &s.label { h.names.insert(id.clone(), l.clone()); }
                h.import = Some(id);
                n += 1;
                if n % 200 == 0 { self.save_head(&h)?; }
            }
            if n > 0 { self.save_head(&h)?; }
            Ok(n)
        })
    }

    pub fn prune(&self, retention_days: u32, now_ms: u64) -> Result<u64> {
        let mut freed = 0;
        if let Some(cutoff) = crate::versions::retention_cutoff_ms(now_ms, retention_days) {
            let fetch = |s: &str| self.tree(s).map_err(|e| crate::remote::Error::Other(e.to_string()));
            let heads = self.heads();
            let hidden = self.hidden();
            let mut fixed: HashSet<Sha> = HashSet::new();
            for c in heads.iter().filter_map(|(_, h)| h.head.clone()).chain(heads.iter().flat_map(|(_, h)| h.names.keys().cloned())) {
                let Some(c) = self.commit(&c) else { continue };
                let mut items = vec![];
                let _ = crate::remote::cloud::object::walk(&c.tree, "", &fetch, &mut items);
                fixed.extend(items.into_iter().map(|(_, i)| i.sha));
            }
            for p in heads.iter().flat_map(|(_, h)| h.pending.iter()) {
                if let Ok(b) = crate::vfs::read(self.root.join(p)) { fixed.insert(crate::sync_base::blob_sha(&b)); }
            }
            let mut by_path: BTreeMap<String, Vec<(u64, Sha)>> = BTreeMap::new();
            for (id, c) in self.log() {
                let parent = c.parent.as_ref().and_then(|s| self.commit(s)).map(|p| p.tree);
                let mut out = vec![];
                if crate::remote::cloud::object::diff(parent.as_deref(), Some(&c.tree), "", &fetch, &mut out).is_err() { continue }
                for (p, _, new) in out {
                    if let Some(i) = new && !hidden.contains(&version_key(&id, &p)) { by_path.entry(p).or_default().push((c.time, i.sha)) }
                }
            }
            let mut kept: HashSet<Sha> = HashSet::new();
            for vs in by_path.values_mut() {
                vs.sort_by_key(|v| std::cmp::Reverse(v.0));
                for (i, (t, s)) in vs.iter().enumerate() {
                    if i == 0 || *t >= cutoff { kept.insert(s.clone()); }
                }
            }
            let size = |s: &str| crate::vfs::metadata(self.path(s)).map_or(0, |m| m.len());
            let mut blobs: HashSet<Sha> = HashSet::new();
            for vs in by_path.values() { blobs.extend(vs.iter().map(|(_, s)| s.clone())); }
            for (id, c) in self.log() {
                let parent = c.parent.as_ref().and_then(|s| self.commit(s)).map(|p| p.tree);
                let mut out = vec![];
                if crate::remote::cloud::object::diff(parent.as_deref(), Some(&c.tree), "", &fetch, &mut out).is_ok() {
                    for (p, _, new) in out { if let Some(i) = new && hidden.contains(&version_key(&id, &p)) { blobs.insert(i.sha); } }
                }
            }
            for s in blobs {
                if kept.contains(&s) || fixed.contains(&s) || !self.has(&s) { continue }
                freed += size(&s);
                let _ = crate::vfs::remove_file(self.path(&s));
            }
        }
        if let Ok(rd) = crate::vfs::read_dir(&self.dir) {
            for d in rd.flatten().filter(|d| d.file_name().len() == 2) {
                let Ok(files) = crate::vfs::read_dir(d.path()) else { continue };
                for f in files.flatten() {
                    let n = f.file_name().to_string_lossy().into_owned();
                    if let Some((name, _)) = n.split_once(' ') && name.len() == 38 && crate::vfs::metadata(d.path().join(name)).is_ok() {
                        freed += f.metadata().map_or(0, |m| m.len());
                        let _ = crate::vfs::remove_file(f.path());
                    }
                }
            }
        }
        Ok(freed)
    }

    pub fn mark_saved(&self, path: &str) -> Result<bool> {
        let Some(v) = self.versions_of(path).into_iter().next().filter(|v| v.sha.is_some()) else { return Ok(false) };
        let key = version_key(&v.commit, &v.path);
        if self.saved().contains(&key) { return Ok(false) }
        self.locked(|| { let mut h = self.head_file(None); h.saved.insert(key); self.save_head(&h)?; Ok(true) })
    }

    pub fn saved(&self) -> HashSet<String> { self.heads().into_iter().flat_map(|(_, h)| h.saved).collect() }

    pub fn hidden(&self) -> HashSet<String> { self.heads().into_iter().flat_map(|(_, h)| h.hidden).collect() }

    pub fn blob(&self, sha: &str, path: Option<&str>) -> Option<Vec<u8>> {
        if let Some((Kind::Blob, b)) = self.get(sha) { return Some(b) }
        let b = crate::vfs::read(self.root.join(path?)).ok()?;
        (crate::sync_base::blob_sha(&b) == sha).then_some(b)
    }
}

#[cfg(not(target_family = "wasm"))]
mod live {
    use super::*;
    use crate::provenance::ActorKind;
    use std::sync::Mutex;

    static ON: Mutex<Vec<(PathBuf, u32, u64)>> = Mutex::new(Vec::new());
    const PRUNE_EVERY_MS: u64 = 60 * 60_000;

    fn store(root: &Path) -> Objects {
        let d = crate::store::device();
        Objects::at(root, &root.join(crate::store::INTERNAL), &d.id, &d.label())
    }

    fn on(root: &Path) -> bool { ON.lock().unwrap().iter().any(|r| r.0 == root) }
    static RUNNING: Mutex<Vec<(PathBuf, std::thread::JoinHandle<()>)>> = Mutex::new(Vec::new());

    pub fn settle(root: &Path) {
        let mine: Vec<_> = { let mut r = RUNNING.lock().unwrap(); let (m, rest): (Vec<_>, Vec<_>) = r.drain(..).partition(|(p, _)| p.starts_with(root)); *r = rest; m };
        for (_, h) in mine { let _ = h.join(); }
    }

    static ASKED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    pub fn asked(root: &Path) -> bool { ASKED.lock().unwrap().iter().any(|r| r == root) }

    pub fn recording(root: &Path) -> bool { on(root) }

    fn reclaim(root: &Path) {
        let Some(retention_days) = ON.lock().unwrap().iter().find(|r| r.0 == root).map(|r| r.1) else { return };
        let _ = store(root).prune(retention_days, crate::time::now_ms());
    }

    pub fn wanted() -> bool {
        #[cfg(test)]
        if SNAPSHOTS.with(|s| s.get()) { return false }
        crate::app_dirs::env_var("OH_MY_NOTES_OBJECTS", "OH_MY_NOTE_OBJECTS").is_none_or(|v| v != "0")
    }

    #[cfg(test)]
    thread_local! { static SNAPSHOTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

    #[cfg(test)]
    pub fn snapshots<R>(f: impl FnOnce() -> R) -> R {
        SNAPSHOTS.with(|s| s.set(true));
        struct Back;
        impl Drop for Back { fn drop(&mut self) { SNAPSHOTS.with(|s| s.set(false)) } }
        let _back = Back;
        f()
    }

    pub fn enable(root: &Path, setup: Option<Setup>) {
        if !wanted() { return }
        { let mut a = ASKED.lock().unwrap(); if !a.iter().any(|r| r == root) { a.push(root.to_path_buf()) } }
        let mut roots = ON.lock().unwrap();
        let had = roots.iter().position(|r| r.0 == root);
        let setup = match (had, setup) {
            (None, Some(s)) => { roots.push((root.to_path_buf(), s.retention_days, crate::time::now_ms())); s }
            (Some(i), Some(s)) => { roots[i].1 = s.retention_days; return }
            (Some(i), None) => { roots.remove(i); return }
            (None, None) => return,
        };
        drop(roots);
        if crate::provenance::actor().kind != ActorKind::App { return }
        let root = root.to_path_buf();
        let root_key = root.clone();
        let start = move || {
            background();
            let o = store(&root);
            if o.empty() && let Some(files) = scan(&root, &|| !self::on(&root)) { let _ = o.baseline(&files, crate::time::now_ms()); }
            if !self::on(&root) { return }
            let _ = o.import(&mut snaps(&root, &setup.pages));
            let _ = o.commit_pending(&|ps| crate::writers::trailer_for(&root, ps), crate::time::now_ms());
            reclaim(&root);
        };
        if cfg!(test) { start() } else if let Ok(h) = std::thread::Builder::new().name("objects-baseline".into()).spawn(start) { let mut r = RUNNING.lock().unwrap(); r.retain(|(_, h)| !h.is_finished()); r.push((root_key, h)); }
    }

    fn snaps(root: &Path, pages: &std::collections::HashMap<String, String>) -> Vec<Snap> {
        let internal_dir = root.join(crate::store::INTERNAL);
        let Ok(rd) = crate::vfs::read_dir(internal_dir.join("history")) else { return vec![] };
        let mut out = vec![];
        for d in rd.flatten() {
            let id = d.file_name().to_string_lossy().into_owned();
            let Some(rel) = pages.get(&id) else { continue };
            for v in crate::versions::list(&internal_dir, &id, false) {
                let Ok(file) = crate::versions::path(&internal_dir, &id, &v.name, false) else { continue };
                out.push(Snap { key: format!("{id}/{}", v.name), ms: v.ms, rel: rel.clone(), file, label: v.label });
            }
        }
        out
    }

    pub(super) fn background() {
        #[cfg(target_os = "macos")]
        unsafe {
            unsafe extern "C" { fn pthread_set_qos_class_self_np(qos: u32, relative: i32) -> i32; }
            const QOS_CLASS_BACKGROUND: u32 = 0x09;
            pthread_set_qos_class_self_np(QOS_CLASS_BACKGROUND, 0);
        }
    }

    type Scanned = BTreeMap<String, (u64, u128, Sha)>;

    fn scanned_path(root: &Path) -> PathBuf {
        crate::store::local_data_dir().join("objects-scan").join(format!("{}.json", &crate::sync_base::blob_sha(root.to_string_lossy().as_bytes())[..16]))
    }

    pub(super) fn scan(root: &Path, stop: &dyn Fn() -> bool) -> Option<Vec<(String, Sha, u64)>> {
        let dir = crate::remote::engine::Dir(root.to_path_buf());
        let list = crate::remote::engine::Folder::list(&dir).unwrap_or_default();
        let at = scanned_path(root);
        let mut done: Scanned = crate::vfs::read(&at).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let save = |done: &Scanned| { if let Some(p) = at.parent() { let _ = crate::vfs::create_dir_all(p); } let _ = crate::store::write_atomic(&at, &serde_json::to_vec(done).unwrap_or_default()); };
        let mut out = vec![];
        let mut read = 0usize;
        for l in list.into_iter().filter(|l| crate::remote::engine::synced(&l.path)) {
            if let Some((size, modified, sha)) = done.get(&l.path) && *size == l.size && *modified == l.modified && l.modified != 0 {
                out.push((l.path, sha.clone(), *size));
                continue
            }
            let p = root.join(&l.path);
            if crate::store::in_cloud(&p) { continue }
            if stop() { save(&done); return None }
            let Ok(b) = crate::vfs::read(&p) else { continue };
            let sha = crate::sync_base::blob_sha(&b);
            done.insert(l.path.clone(), (l.size, l.modified, sha.clone()));
            out.push((l.path, sha, b.len() as u64));
            read += 1;
            std::thread::yield_now();
            if read.is_multiple_of(200) { save(&done); if !cfg!(test) { std::thread::sleep(std::time::Duration::from_millis(5)) } }
        }
        let _ = crate::vfs::remove_file(&at);
        Some(out)
    }

    pub fn flushed(root: &Path, paths: &[String], moves: &[(String, String)], synced: &[String], actor: ActorKind, message: &dyn Fn(&[String]) -> String) {
        if !on(root) { return }
        let o = store(root);
        let now = crate::time::now_ms();
        let prune = {
            let mut roots = ON.lock().unwrap();
            roots.iter_mut().find(|r| r.0 == root).is_some_and(|r| { let due = now.saturating_sub(r.2) >= PRUNE_EVERY_MS; if due { r.2 = now } due })
        };
        if prune && !cfg!(test) { let root = root.to_path_buf(); let _ = std::thread::Builder::new().name("objects-prune".into()).spawn(move || { background(); reclaim(&root) }); }
        let r = (|| -> Result<()> {
            if !synced.is_empty() {
                o.commit_pending(message, now)?;
                o.note(synced)?;
                o.commit_pending(&|_| SYNC.into(), now)?;
                o.seal()?;
            }
            if paths.is_empty() { return Ok(()) }
            o.note_moves(moves)?;
            o.note(paths)?;
            if actor.is_agent() || o.due(now) { o.commit_pending(message, now)?; }
            Ok(())
        })();
        let _ = r;
    }

    pub fn close(root: &Path) {
        if !on(root) { return }
        let root = root.to_path_buf();
        let key = root.clone();
        let run = move || { let _ = store(&root).commit_pending(&|ps| crate::writers::trailer_for(&root, ps), crate::time::now_ms()); };
        if cfg!(test) { return run() }
        let (tx, rx) = std::sync::mpsc::channel();
        let Ok(h) = std::thread::Builder::new().name("objects-close".into()).spawn(move || { run(); let _ = tx.send(()); }) else { return };
        if rx.recv_timeout(CLOSE_WAIT).is_err() { RUNNING.lock().unwrap().push((key, h)); }
    }

    pub fn before_sync(root: &Path, path: &str, here: &[u8]) {
        if !on(root) || !recorded(path) { return }
        let o = store(root);
        let by = |ps: &[String]| crate::writers::trailer_for(root, ps);
        let _ = o.locked(|| { o.commit_pending(&by, crate::time::now_ms())?; o.record(&[(path.to_string(), Some(here.to_vec()))], &by, crate::time::now_ms())?; o.seal() });
    }

    pub fn lost_to_sync(root: &Path, path: &str, theirs: &[u8], here: &[u8]) {
        if !on(root) || !recorded(path) { return }
        let o = store(root);
        let by = |ps: &[String]| crate::writers::trailer_for(root, ps);
        let now = crate::time::now_ms();
        let _ = o.locked(|| {
            o.commit_pending(&by, now)?;
            o.seal()?;
            o.record(&[(path.to_string(), Some(theirs.to_vec()))], &|_| SYNC.into(), now)?;
            o.seal()?;
            o.record(&[(path.to_string(), Some(here.to_vec()))], &by, now + 1)?;
            o.seal()
        });
    }

    pub fn keep(root: &Path, previous: &[u8]) {
        if on(root) { let _ = store(root).keep(previous); }
    }
}
#[cfg(not(target_family = "wasm"))]
pub use live::{asked, before_sync, close, enable, flushed, keep, lost_to_sync, recording, settle, wanted};
#[cfg(all(test, not(target_family = "wasm")))]
pub use live::snapshots;

pub struct Setup { pub retention_days: u32, pub pages: std::collections::HashMap<String, String> }
#[cfg(target_family = "wasm")]
pub fn enable(_root: &Path, _setup: Option<Setup>) {}
#[cfg(target_family = "wasm")]
pub fn wanted() -> bool { false }
#[cfg(target_family = "wasm")]
pub fn recording(_root: &Path) -> bool { false }
#[cfg(target_family = "wasm")]
pub fn asked(_root: &Path) -> bool { true }
#[cfg(target_family = "wasm")]
pub fn settle(_root: &Path) {}
#[cfg(target_family = "wasm")]
pub fn before_sync(_root: &Path, _path: &str, _here: &[u8]) {}
#[cfg(target_family = "wasm")]
pub fn lost_to_sync(_root: &Path, _path: &str, _theirs: &[u8], _here: &[u8]) {}
#[cfg(target_family = "wasm")]
pub fn close(_root: &Path) {}
#[cfg(target_family = "wasm")]
pub fn keep(_root: &Path, _previous: &[u8]) {}

pub fn usage(omn_dir: &Path) -> u64 {
    fn walk(p: &Path) -> u64 {
        let Ok(rd) = crate::vfs::read_dir(p) else { return 0 };
        rd.flatten().map(|e| match e.file_type() { Ok(t) if t.is_dir() => walk(&e.path()), _ => e.metadata().map_or(0, |m| m.len()) }).sum()
    }
    walk(&omn_dir.join(DIR))
}

pub fn clear(omn_dir: &Path) -> Result<()> {
    match crate::vfs::remove_dir_all(omn_dir.join(DIR)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).context("清除本机历史失败"),
        _ => Ok(()),
    }
}

pub const SYNC: &str = "Oh-My-Note-Sync";

#[cfg(not(target_family = "wasm"))]
mod past {
    use super::*;
    use crate::git_export::{Commit as Point, Source};
    use crate::history_ops::Past;
    use crate::remote::cloud::api::FileVersion;
    use std::collections::HashMap;

    impl Source for Objects {
        fn commits(&self) -> Result<Vec<Point>> {
            Ok(self.log().into_iter().map(|(id, c)| Point {
                author: crate::writers::parse(&c.message).first().map(|l| l.0.clone()).unwrap_or_default(),
                id, time_ms: c.time, device: c.device, device_name: c.device_name, message: c.message,
            }).collect())
        }
        fn files(&self, commit: &str) -> Result<BTreeMap<String, String>> {
            let c = self.commit(commit).with_context(|| format!("历史里缺少提交 {}", &commit[..commit.len().min(12)]))?;
            let mut items = vec![];
            crate::remote::cloud::object::walk(&c.tree, "", &self.fetch(), &mut items).map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(items.into_iter().map(|(p, it)| (p, it.sha)).collect())
        }
        fn blobs(&self, shas: &[String]) -> Result<HashMap<String, Vec<u8>>> {
            Ok(shas.iter().filter_map(|s| Some((s.clone(), self.blob(s, None)?))).collect())
        }
    }

    impl Past for Objects {
        fn changed(&self, a: Option<&str>, b: &str) -> Result<Vec<String>> {
            let tree = |s: &str| self.commit(s).map(|c| c.tree).with_context(|| format!("历史里缺少提交 {}", &s[..s.len().min(12)]));
            let (ta, tb) = (a.map(tree).transpose()?, tree(b)?);
            let mut out = vec![];
            crate::remote::cloud::object::diff(ta.as_deref(), Some(&tb), "", &self.fetch(), &mut out).map_err(|e| anyhow::anyhow!("{e}"))?;
            let mut paths: Vec<String> = out.into_iter().map(|(p, _, _)| p).collect();
            paths.sort();
            paths.dedup();
            Ok(paths)
        }
        fn blob_at(&self, commit: &str, path: &str) -> Result<Option<String>> {
            let c = self.commit(commit).with_context(|| format!("历史里缺少提交 {}", &commit[..commit.len().min(12)]))?;
            Ok(self.item_at(&c.tree, path).map(|it| it.sha))
        }
        fn versions(&self, path: &str) -> Result<Vec<FileVersion>> {
            Ok(self.versions_of(path).into_iter().map(|v| FileVersion { commit: v.commit, sha: v.sha, size: v.size, time: v.time, device_name: v.device_name }).collect())
        }
        fn blob(&self, sha: &str) -> Result<Option<Vec<u8>>> { Ok(Objects::blob(self, sha, None)) }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod head_write_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_save_that_changed_nothing_leaves_the_head_file_alone() {
        use std::os::unix::fs::MetadataExt;
        let dir = crate::vfs::TestDir::new("omn-objects-idle");
        let root = dir.to_path_buf();
        let omn = root.join(crate::store::INTERNAL);
        let o = Objects::at(&root, &omn, "a", "Mac");
        std::fs::write(root.join("a.md"), "one").unwrap();
        o.baseline(&[], 0).unwrap();
        o.note(["a.md"]).unwrap();
        o.commit_pending(&|_| String::new(), 1000).unwrap().unwrap();
        let head = o.head_path("a");
        let ino = std::fs::metadata(&head).unwrap().ino();

        assert_eq!(o.record(&[("a.md".into(), Some(b"one".to_vec()))], &|_| String::new(), 2000).unwrap(), None);
        assert_eq!(std::fs::metadata(&head).unwrap().ino(), ino, "the head file was written over");

        o.note(["a.md"]).unwrap();
        let ino_pending = std::fs::metadata(&head).unwrap().ino();
        assert_ne!(ino_pending, ino);
        assert_eq!(o.record(&[("a.md".into(), Some(b"one".to_vec()))], &|_| String::new(), 2500).unwrap(), None);
        let ino_cleared = std::fs::metadata(&head).unwrap().ino();
        assert_ne!(ino_cleared, ino_pending, "clearing pending must update head file");
        assert!(o.head_file(None).pending.is_empty());

        std::fs::write(root.join("a.md"), "two").unwrap();
        o.note(["a.md"]).unwrap();
        assert!(o.commit_pending(&|_| String::new(), 3000).unwrap().is_some());
        assert_ne!(std::fs::metadata(&head).unwrap().ino(), ino_cleared);
    }
}

#[cfg(test)]
mod tests;
