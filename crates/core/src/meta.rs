use super::*;
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) const PURGED_KEPT_MS: u64 = 30 * DAY_MS;
pub(super) const ACTIVE_MS: u64 = 90 * DAY_MS;
pub(super) const DAY_MS: u64 = 86_400_000;
pub(super) const SHARDS: u8 = 64;

pub(super) const META: &str = "meta";
pub(super) const FOLDER_ITEM: &str = "_root";
pub(super) const KNOWN: &[&str] = &["path", "created", "modified", "pinned", "starred", "pin_order", "folder_pinned", "order", "root_order", "width", "catalogue_closed", "reading", "locked", "info", "refs_hidden", "kept", "table_widths", "table_nowrap", "table_merges", "table_merge_keys", "folds", "wraps", "unwraps", "code_captions"];

type Fields = BTreeMap<String, (Value, u64)>;

pub(super) fn now_ms() -> u64 {
    #[cfg(test)]
    if let Some(t) = CLOCK.with(|c| c.get()) { return t }
    crate::time::now_ms()
}
#[cfg(test)]
thread_local!(pub(super) static CLOCK: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) });

pub(super) fn shard_of(id: &str) -> u8 { sha1_smol::Sha1::from(id.as_bytes()).digest().bytes()[0] & (SHARDS - 1) }

fn shard_name(n: u8) -> String { format!("{n:02x}.json") }

#[derive(PartialEq)]
enum Kind {
    Whole,
    Shard(Option<u8>),
    Device,
}

fn kind_of(rel: &str) -> Kind {
    let Some((_, name)) = rel.split_once('/') else { return Kind::Whole };
    if name == "device.json" { return Kind::Device }
    let n = name.get(..2).filter(|_| !name[2..].starts_with(|c: char| c.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok());
    Kind::Shard(n.filter(|n| *n < SHARDS))
}

#[derive(Default, Serialize, Deserialize)]
struct ShardFile {
    v: u32,
    #[serde(default)]
    items: BTreeMap<String, Fields>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub platform: String,
}

#[derive(Default, Serialize, Deserialize)]
struct DeviceFile {
    v: u32,
    device: Device,
    #[serde(default)]
    items: BTreeMap<String, Fields>,
}

#[derive(Clone, Debug)]
pub(super) struct Won { pub v: Value, pub ts: u64, pub dev: String }

#[derive(Clone, Debug, Default)]
pub(super) struct Merged { pub items: BTreeMap<String, BTreeMap<String, Won>>, pub max: u64, files: Option<Files>, pub read: u64, last: BTreeMap<String, (String, u64)>, held: BTreeSet<(String, String)> }

static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(super) type Files = Vec<(String, Seen)>;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stat { pub len: u64, pub modified: Option<web_time::SystemTime>, pub written: u64, pub changed: Option<web_time::SystemTime>, pub dataless: bool }

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen { pub stat: Stat, pub contents: Option<u64> }

const TICK: std::time::Duration = std::time::Duration::from_secs(2);

pub(super) fn stat(p: &Path, m: Option<&crate::vfs::Metadata>) -> Stat {
    let dataless = crate::vfs::is_dataless(p);
    #[cfg(unix)]
    let changed = m.map(|m| { use std::os::unix::fs::MetadataExt; let (s, n) = (m.ctime(), m.ctime_nsec()); let d = std::time::Duration::new(s.unsigned_abs(), n as u32);
        if s < 0 { web_time::SystemTime::UNIX_EPOCH - d } else { web_time::SystemTime::UNIX_EPOCH + d } });
    #[cfg(not(unix))]
    let changed = None;
    Stat { len: m.map_or(0, |m| m.len()), modified: m.and_then(|m| m.modified().ok()), written: written(p, m, dataless), changed, dataless }
}

pub(super) fn racy(stat: &Stat, at: web_time::SystemTime) -> bool {
    !stat.dataless && stat.changed.is_some_and(|c| c + TICK > at)
}

pub(super) fn seen(p: &Path, stat: Stat, at: web_time::SystemTime) -> Seen {
    let contents = racy(&stat, at).then(|| contents(p));
    Seen { stat, contents }
}

fn contents(p: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    crate::vfs::read(p).ok().hash(&mut h);
    h.finish()
}

pub(super) fn unchanged(last: &Seen, now: &Stat, read: impl FnOnce() -> u64) -> bool {
    last.stat == *now && last.contents.is_none_or(|h| read() == h)
}

pub(super) fn seen_now(p: &Path) -> Option<Seen> {
    let at = web_time::SystemTime::now();
    let m = crate::vfs::metadata(p).ok()?;
    Some(seen(p, stat(p, Some(&m)), at))
}

pub(super) fn still(p: &Path, last: &Option<Seen>) -> bool {
    match (last, crate::vfs::metadata(p).ok()) {
        (Some(last), Some(m)) => unchanged(last, &stat(p, Some(&m)), || contents(p)),
        (l, m) => l.is_none() && m.is_none(),
    }
}

pub(super) fn files(root: &Path) -> Files {
    let at = web_time::SystemTime::now();
    listing(root).0.into_iter().map(|(rel, p)| { let m = crate::vfs::metadata(&p).ok(); (rel, seen(&p, stat(&p, m.as_ref()), at)) }).collect()
}

fn listing(root: &Path) -> (Vec<(String, PathBuf)>, BTreeSet<String>) {
    let (mut out, mut dirs) = (vec![], BTreeSet::new());
    let Ok(rd) = crate::vfs::read_dir(dir(root)) else { return (out, dirs) };
    let json = |p: &Path| p.extension().is_some_and(|x| x == "json");
    for p in rd.flatten().map(|e| e.path()) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if json(&p) { out.push((name, p)); continue }
        if name.ends_with(".tmp") || !p.fs_is_dir() { continue }
        if let Ok(rd) = crate::vfs::read_dir(&p) {
            for q in rd.flatten().map(|e| e.path()).filter(|q| json(q)) {
                out.push((format!("{name}/{}", q.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()), q));
            }
        }
        dirs.insert(name);
    }
    out.sort();
    (out, dirs)
}

fn same_files(root: &Path, was: &Files, now: &Files, skip: Option<&str>) -> bool {
    let keep = |f: &'_ Files| f.iter().filter(|(n, _)| Some(n.as_str()) != skip).cloned().collect::<Vec<_>>();
    let (was, now) = (keep(was), keep(now));
    was.len() == now.len() && was.iter().zip(&now).all(|((a, last), (b, seen))| a == b && unchanged(last, &seen.stat, || seen.contents.unwrap_or_else(|| contents(&dir(root).join(b)))))
}

#[cfg(test)]
pub(super) fn seen_as_changed(root: &Path, merged: &mut Merged) {
    for (n, last) in merged.files.iter_mut().flatten() { if let Some(c) = last.stat.changed { *last = seen(&dir(root).join(n), last.stat.clone(), c); } }
}

#[cfg(test)]
pub(super) fn change_times_held(root: &Path, merged: &mut Merged) {
    if !cfg!(unix) { return }
    let now = files(root);
    for ((_, last), (_, seen)) in merged.files.iter_mut().flatten().zip(now) { last.stat = seen.stat; }
}

pub(super) fn written(p: &Path, m: Option<&crate::vfs::Metadata>, dataless: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    #[cfg(unix)]
    { let _ = (p, dataless); use std::os::unix::fs::MetadataExt; if let Some(m) = m { (m.ino(), m.ctime(), m.ctime_nsec()).hash(&mut h); } }
    #[cfg(all(not(unix), not(target_family = "wasm")))]
    { let _ = m; if !dataless && let Ok(b) = crate::vfs::read(p) { b.hash(&mut h); } }
    #[cfg(target_family = "wasm")]
    { let _ = (p, m, dataless); 0u8.hash(&mut h); }
    h.finish()
}

pub(super) fn refresh(root: &Path, me: &str, merged: &mut Merged, warnings: &mut Vec<String>) -> bool {
    let now = files(root);
    if merged.files.as_ref().is_some_and(|was| same_files(root, was, &now, None)) { merged.files = Some(now); return false }
    match merged.files.as_ref().and_then(|was| changed_shards(root, was, &now)) {
        Some(shards) => {
            merged.items.retain(|id, _| !shards.contains(&shard_of(id)));
            merged.held.retain(|(id, _)| !shards.contains(&shard_of(id)));
            merged.last.retain(|rel, _| !matches!(kind_of(rel), Kind::Shard(Some(n)) if shards.contains(&n)));
            for (rel, ..) in &now {
                if let Kind::Shard(Some(n)) = kind_of(rel) && shards.contains(&n) { read_shard(root, me, rel, merged, warnings); }
            }
        }
        None => *merged = load(root, me, warnings),
    }
    merged.files = Some(now);
    merged.read = READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    true
}

fn changed_shards(root: &Path, was: &Files, now: &Files) -> Option<BTreeSet<u8>> {
    if was.iter().chain(now).any(|e| kind_of(&e.0) == Kind::Whole) { return None }
    let (a, b): (BTreeMap<&str, &Seen>, BTreeMap<&str, &Seen>) = (was.iter().map(|(n, s)| (n.as_str(), s)).collect(), now.iter().map(|(n, s)| (n.as_str(), s)).collect());
    let same = |n: &str| match (a.get(n), b.get(n)) {
        (Some(last), Some(seen)) => unchanged(last, &seen.stat, || seen.contents.unwrap_or_else(|| contents(&dir(root).join(n)))),
        _ => false,
    };
    let mut out = BTreeSet::new();
    for name in a.keys().chain(b.keys()).filter(|n| !same(n)) {
        match kind_of(name) { Kind::Shard(Some(n)) => { out.insert(n); } Kind::Device => {} _ => return None }
    }
    Some(out)
}

pub(super) fn cached(root: &Path, me: &str, last: &Merged, warnings: &mut Vec<String>) -> Merged {
    let mut merged = last.clone();
    refresh(root, me, &mut merged, warnings);
    merged
}

fn holds(field: &str, o: &Won, w: &Won) -> bool {
    let made = |x: &Won| x.v.as_u64().filter(|n| *n > 0);
    if field == "created" && let (Some(a), Some(b)) = (made(o), made(w)) && a != b { return a < b }
    (o.ts, &o.dev) >= (w.ts, &w.dev)
}

impl Merged {
    fn put(&mut self, item: &str, field: &str, w: Won) {
        self.max = self.max.max(w.ts);
        let slot = self.items.entry(item.to_string()).or_default();
        let (wins, loser) = match slot.get(field) {
            Some(o) if holds(field, o, &w) => (false, (o.dev != w.dev && !w.v.is_null()).then_some(())),
            Some(o) => (true, (o.dev != w.dev && !o.v.is_null()).then_some(())),
            None => (true, None),
        };
        if loser.is_some() { self.held.insert((item.to_string(), field.to_string())); }
        if wins { slot.insert(field.to_string(), w); }
    }

    pub fn get(&self, item: &str, field: &str) -> Option<&Value> { self.items.get(item)?.get(field).map(|w| &w.v).filter(|v| !v.is_null()) }

    fn take(&mut self, rel: &str, dev: &str, items: BTreeMap<String, Fields>) {
        let mut last = 0;
        for (item, fields) in items {
            for (k, (v, ts)) in fields { last = last.max(ts); self.put(&item, &k, Won { v, ts, dev: dev.to_string() }); }
        }
        self.last.insert(rel.to_string(), (dev.to_string(), last));
    }

    fn last_by_device(&self) -> BTreeMap<String, u64> {
        let mut out: BTreeMap<String, u64> = BTreeMap::new();
        for (dev, t) in self.last.values() { let e = out.entry(dev.clone()).or_default(); *e = (*e).max(*t); }
        out
    }

    pub fn disk_index(&self) -> DiskIndex {
        let mut by_path: BTreeMap<String, Vec<&String>> = BTreeMap::new();
        for (id, fields) in &self.items {
            if id == FOLDER_ITEM || tomb(fields).is_some() { continue; }
            if let Some(Value::String(p)) = fields.get("path").map(|w| &w.v) && !p.is_empty() { by_path.entry(p.clone()).or_default().push(id); }
        }
        let mut objs = vec![];
        for (path, mut ids) in by_path {
            let first = |id: &String| self.items[id].values().map(|w| w.ts).min().unwrap_or(0);
            ids.sort_by(|a, b| (first(a), *a).cmp(&(first(b), *b)));
            let mut fields: BTreeMap<&str, &Won> = BTreeMap::new();
            for id in &ids {
                for (k, w) in &self.items[*id] {
                    if k == "path" { continue; }
                    match fields.get(k.as_str()) { Some(o) if holds(k, o, w) => {} _ => { fields.insert(k, w); } }
                }
            }
            let mut obj = serde_json::Map::new();
            for (k, w) in fields { if KNOWN.contains(&k) && !w.v.is_null() { obj.insert(k.to_string(), w.v.clone()); } }
            obj.insert("id".into(), Value::String(ids[0].clone()));
            objs.push((path, obj));
        }
        to_ranks(&mut objs);
        let mut disk = DiskIndex::new();
        for (path, obj) in objs {
            if let Ok(a) = serde_json::from_value::<Attached>(Value::Object(obj)) { disk.insert(path, a); }
        }
        disk
    }

    pub fn keys(&self) -> HashMap<String, String> {
        self.items.iter().filter_map(|(id, f)| {
            let path = f.get("path")?.v.as_str()?;
            Some((id.clone(), f.get(place_field(path).0)?.v.as_str()?.to_string()))
        }).collect()
    }

    pub fn trash(&self) -> BTreeMap<String, Value> {
        self.items.iter().filter(|(_, f)| !f.get("purged").is_some_and(|w| !w.v.is_null()))
            .filter_map(|(id, f)| Some((id.clone(), f.get("trashed").map(|w| &w.v).filter(|v| !v.is_null())?.clone()))).collect()
    }

    pub fn gone_from(&self, since: u64) -> HashMap<String, String> {
        let mut out: HashMap<String, (u64, String)> = HashMap::new();
        for (id, f) in &self.items {
            let Some(t) = tomb(f).filter(|t| t.ts >= since && f.get("trashed").is_none_or(|w| w.v.is_null())) else { continue };
            let Some(from) = t.v.get("from").and_then(Value::as_str) else { continue };
            if out.get(from).is_none_or(|o| o.0 < t.ts) { out.insert(from.to_string(), (t.ts, id.clone())); }
        }
        out.into_iter().map(|(k, (_, id))| (k, id)).collect()
    }

    pub fn root_object(&self, prefix: &str) -> Value {
        let mut obj = serde_json::Map::new();
        if let Some(fields) = self.items.get(FOLDER_ITEM) {
            for (k, w) in fields { if let Some(k) = k.strip_prefix(prefix) && !w.v.is_null() { obj.insert(k.to_string(), w.v.clone()); } }
        }
        Value::Object(obj)
    }
}

fn tomb(fields: &BTreeMap<String, Won>) -> Option<&Won> {
    let t = ["purged", "gone"].iter().filter_map(|k| fields.get(*k)).filter(|w| !w.v.is_null()).max_by(|a, b| (a.ts, &a.dev).cmp(&(b.ts, &b.dev)))?;
    fields.get("path").is_none_or(|p| p.v.is_null() || (p.ts, &p.dev) < (t.ts, &t.dev)).then_some(t)
}

fn place_field(path: &str) -> (&'static str, &'static str) {
    if path.trim_end_matches('/').contains('/') { ("order", "root_order") } else { ("root_order", "order") }
}

pub(super) fn parent_of(path: &str) -> &str { path.trim_end_matches('/').rsplit_once('/').map_or("", |p| p.0) }

fn to_ranks(objs: &mut [(String, serde_json::Map<String, Value>)]) {
    let mut groups: BTreeMap<String, Vec<(String, String, usize)>> = BTreeMap::new();
    for (n, (path, obj)) in objs.iter().enumerate() {
        let (field, _) = place_field(path);
        if let Some(Value::String(key)) = obj.get(field) {
            let id = obj.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            groups.entry(parent_of(path).to_string()).or_default().push((key.clone(), id, n));
        }
    }
    for mut g in groups.into_values() {
        g.sort();
        for (rank, (_, _, n)) in g.into_iter().enumerate() {
            let (field, other) = place_field(&objs[n].0);
            let obj = &mut objs[n].1;
            obj.insert(field.into(), Value::from(rank as u64 + 1));
            if obj.get(other).is_some_and(Value::is_string) { obj.remove(other); }
        }
    }
}

pub(super) fn keys_of(fields: &HashMap<String, BTreeMap<String, Value>>) -> HashMap<String, String> {
    fields.iter().filter_map(|(id, f)| {
        let path = f.get("path")?.as_str()?;
        Some((id.clone(), f.get(place_field(path).0)?.as_str()?.to_string()))
    }).collect()
}

pub(super) fn to_keys(fields: &mut HashMap<String, BTreeMap<String, Value>>, keys: &HashMap<String, String>) {
    use crate::board::fractional_index::{generate_n_keys_between, validate_order_key};
    let mut groups: BTreeMap<String, Vec<(u64, String)>> = BTreeMap::new();
    for (id, f) in fields.iter_mut() {
        let Some(path) = f.get("path").and_then(Value::as_str).map(str::to_string) else { continue };
        let field = place_field(&path).0;
        let rank = f.get(field).and_then(Value::as_u64).unwrap_or(0);
        f.remove(field);
        if rank > 0 { groups.entry(parent_of(&path).to_string()).or_default().push((rank, id.clone())); }
    }
    for (_, mut g) in groups {
        g.sort();
        let ids: Vec<&String> = g.iter().map(|(_, id)| id).collect();
        let old: Vec<Option<&str>> = ids.iter().map(|id| keys.get(*id).map(String::as_str).filter(|k| validate_order_key(k).is_ok())).collect();
        let keep = longest_run(&ids, &old);
        let mut new: Vec<Option<String>> = old.iter().zip(&keep).map(|(k, keep)| if *keep { k.map(str::to_string) } else { None }).collect();
        let filled = (|| -> Option<()> {
            let mut i = 0;
            while i < new.len() {
                if new[i].is_some() { i += 1; continue; }
                let end = (i..new.len()).find(|&j| new[j].is_some()).unwrap_or(new.len());
                let (a, b) = (i.checked_sub(1).and_then(|p| new[p].clone()), new.get(end).cloned().flatten());
                if a.is_some() && a == b { return None; }
                let made = generate_n_keys_between(a.as_deref(), b.as_deref(), end - i).ok()?;
                for (j, k) in made.into_iter().enumerate() { new[i + j] = Some(k); }
                i = end;
            }
            Some(())
        })();
        if filled.is_none() { new = generate_n_keys_between(None, None, ids.len()).unwrap_or_default().into_iter().map(Some).collect(); }
        for (id, key) in ids.iter().zip(new) {
            let f = fields.get_mut(*id).unwrap();
            let path = f.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
            if let Some(key) = key { f.insert(place_field(&path).0.into(), Value::String(key)); }
        }
    }
}

fn longest_run(ids: &[&String], old: &[Option<&str>]) -> Vec<bool> {
    let at: Vec<usize> = (0..old.len()).filter(|&i| old[i].is_some()).collect();
    let less = |a: usize, b: usize| (old[a], ids[a]) < (old[b], ids[b]);
    let (mut tails, mut prev): (Vec<usize>, Vec<Option<usize>>) = (vec![], vec![None; old.len()]);
    for &i in &at {
        let l = tails.partition_point(|&t| less(t, i));
        prev[i] = l.checked_sub(1).map(|p| tails[p]);
        if l == tails.len() { tails.push(i) } else { tails[l] = i }
    }
    let mut keep = vec![false; old.len()];
    let mut cur = tails.last().copied();
    while let Some(i) = cur { keep[i] = true; cur = prev[i]; }
    keep
}

pub(super) fn fields_of(key: &str, a: &Attached) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if let Ok(Value::Object(obj)) = serde_json::to_value(a) {
        for (k, v) in obj { if k != "id" { out.insert(k, v); } }
    }
    out.insert("path".into(), Value::String(key.to_string()));
    out
}

pub(super) fn by_id(disk: &DiskIndex) -> HashMap<String, BTreeMap<String, Value>> {
    disk.iter().map(|(k, a)| (a.id.clone(), fields_of(k, a))).collect()
}

pub(super) fn diff(before: &HashMap<String, BTreeMap<String, Value>>, after: &HashMap<String, BTreeMap<String, Value>>) -> Vec<(String, String, Value)> {
    let mut out = vec![];
    for (id, want) in after {
        let was = before.get(id);
        for k in KNOWN {
            let old = was.and_then(|w| w.get(*k)).filter(|v| !v.is_null());
            let new = want.get(*k).filter(|v| !v.is_null());
            if old != new { out.push((id.clone(), k.to_string(), new.cloned().unwrap_or(Value::Null))); }
        }
    }
    for id in before.keys() { if !after.contains_key(id) { out.push((id.clone(), "path".into(), Value::Null)); } }
    out.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    out
}

pub(super) fn dir(root: &Path) -> PathBuf { root.join(INTERNAL).join(META) }

pub(super) fn load(root: &Path, me: &str, warnings: &mut Vec<String>) -> Merged { load_shards(root, me, None, warnings) }

pub(super) fn load_item(root: &Path, me: &str, item: &str, warnings: &mut Vec<String>) -> Merged { load_shards(root, me, Some(shard_of(item)), warnings) }

fn load_shards(root: &Path, me: &str, only: Option<u8>, warnings: &mut Vec<String>) -> Merged {
    let mut merged = Merged::default();
    let (files, dirs) = listing(root);
    for (rel, p) in files {
        match kind_of(&rel) {
            Kind::Device => {}
            Kind::Shard(Some(n)) if only.is_some_and(|o| o != n) => {}
            Kind::Shard(_) => read_shard(root, me, &rel, &mut merged, warnings),
            Kind::Whole => {
                let stem = rel.trim_end_matches(".json").to_string();
                if dirs.contains(&stem) { continue }
                let f: DeviceFile = if stem == me {
                    let n = warnings.len();
                    let f = load_json(&p, "文档索引", warnings);
                    if warnings.len() > n && !p.fs_exists() { let _ = save_json(&p, &f); }
                    if !crate::vfs::is_dataless(&p) { unhold(&p); }
                    f
                } else if hold_dataless(&p) {
                    warnings.push(not_downloaded(&rel));
                    continue;
                } else {
                    match crate::vfs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()) { Some(f) => f, None => continue }
                };
                let dev = if f.device.id.is_empty() { stem } else { f.device.id.clone() };
                if dirs.contains(&dev) { continue }
                merged.take(&rel, &dev, f.items);
            }
        }
    }
    merged
}

fn read_shard(root: &Path, me: &str, rel: &str, merged: &mut Merged, warnings: &mut Vec<String>) {
    let p = dir(root).join(rel);
    let dev = rel.split_once('/').map_or(rel, |d| d.0);
    let f: ShardFile = if dev == me {
        let n = warnings.len();
        let f = load_json(&p, "文档索引", warnings);
        if warnings.len() > n && !p.fs_exists() && let Ok(b) = serde_json::to_vec_pretty(&f) { let _ = put_shard(&p, &b); }
        if !crate::vfs::is_dataless(&p) { unhold(&p); }
        f
    } else if hold_dataless(&p) {
        warnings.push(not_downloaded(rel));
        return;
    } else {
        match crate::vfs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()) { Some(f) => f, None => return }
    };
    merged.take(rel, dev, f.items);
}

pub(super) fn stamp(clock: &std::cell::Cell<u64>, seen: u64) -> u64 {
    let t = now_ms().max(clock.get().max(seen) + 1);
    clock.set(t);
    t
}

pub(super) fn commit(root: &Path, me: &Device, clock: &std::cell::Cell<u64>, changes: Vec<(String, String, Value)>, warnings: &mut Vec<String>) -> Result<Merged> {
    let mut merged = Merged::default();
    commit_over(root, me, clock, &mut merged, changes, warnings)?;
    Ok(merged)
}

pub(super) fn commit_over(root: &Path, me: &Device, clock: &std::cell::Cell<u64>, merged: &mut Merged, changes: Vec<(String, String, Value)>, warnings: &mut Vec<String>) -> Result<()> {
    let away = own_in_cloud(root, &me.id);
    if !away.is_empty() && fetch(&away) { merged.files = None; }
    let device = dir(root).join(&me.id).join("device.json");
    if in_cloud(&device) { ask_download(&device); }
    refresh(root, &me.id, merged, warnings);
    let shards: BTreeSet<u8> = changes.iter().map(|c| shard_of(&c.0)).collect();
    if !changes.is_empty() {
        let ts = stamp(clock, merged.max);
        for (item, field, v) in changes { merged.put(&item, &field, Won { v, ts, dev: me.id.clone() }); }
    }
    write_own(root, me, merged, Some(&shards)).inspect_err(|_| merged.files = None)
}

pub(super) fn own_in_cloud(root: &Path, me: &str) -> Vec<PathBuf> {
    let d = dir(root);
    let real = |p: PathBuf| -> Option<PathBuf> {
        let name = p.file_name()?.to_str()?;
        let real = match name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) { Some(r) => p.with_file_name(r), None => p.clone() };
        let rn = real.file_name()?.to_str()?;
        (rn.ends_with(".json") && rn != "device.json" && in_cloud(&real)).then_some(real)
    };
    let mut out: Vec<PathBuf> = crate::vfs::read_dir(d.join(me)).map(|rd| rd.flatten().filter_map(|e| real(e.path())).collect()).unwrap_or_default();
    let whole = d.join(format!("{me}.json"));
    if in_cloud(&whole) { out.push(whole); }
    out.sort();
    out.dedup();
    out
}

fn sharded(root: &Path, me: &str) -> bool {
    if dir(root).join(me).fs_is_dir() { return true }
    let format = Store::format_at(root);
    !dir(root).join(format!("{me}.json")).fs_exists() && (format == 0 || format >= 6)
}

fn write_own(root: &Path, me: &Device, merged: &mut Merged, shards: Option<&BTreeSet<u8>>) -> Result<()> {
    if !sharded(root, &me.id) { return write_whole(root, me, merged) }
    let all: BTreeSet<u8> = (0..SHARDS).collect();
    let shards = shards.unwrap_or(&all);
    clean(root, &me.id, merged, shards);
    let mut out: BTreeMap<u8, BTreeMap<String, Fields>> = shards.iter().map(|n| (*n, BTreeMap::new())).collect();
    for (item, fields) in &merged.items {
        if !fields.values().any(|w| w.dev == me.id) { continue }
        let Some(slot) = out.get_mut(&shard_of(item)) else { continue };
        for (k, w) in fields { if w.dev == me.id { slot.entry(item.clone()).or_default().insert(k.clone(), (w.v.clone(), w.ts)); } }
    }
    let own = dir(root).join(&me.id);
    if !own.fs_is_dir() && out.values().all(BTreeMap::is_empty) { return Ok(()) }
    crate::vfs::create_dir_all(&own)?;
    let mut wrote = vec!["device.json".to_string()];
    let device = own.join("device.json");
    let mut written = if in_cloud(&device) { 0 } else { put_shard(&device, &serde_json::to_vec_pretty(me)?)? as usize };
    for (n, items) in out {
        let (name, p) = (shard_name(n), own.join(shard_name(n)));
        let rel = format!("{}/{name}", me.id);
        if items.is_empty() {
            if p.fs_exists() { crate::vfs::remove_file(&p)?; }
            merged.last.remove(&rel);
        } else {
            let last = items.values().flat_map(|f| f.values().map(|x| x.1)).max().unwrap_or(0);
            written += put_shard(&p, &serde_json::to_vec_pretty(&ShardFile { v: 1, items })?)? as usize;
            merged.last.insert(rel, (me.id.clone(), last));
        }
        wrote.push(name);
    }
    #[cfg(unix)]
    sync_file(&crate::vfs::File::open(&own)?, if written > 2 { Flush::Full } else { Flush::Ordered })?;
    #[cfg(not(unix))]
    let _ = written;
    if let Some(files) = merged.files.as_mut() {
        for name in wrote {
            let rel = format!("{}/{name}", me.id);
            files.retain(|e| e.0 != rel);
            if let Some(seen) = seen_now(&own.join(&name)) { files.push((rel, seen)); }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
    }
    Ok(())
}

fn put_shard(path: &Path, bytes: &[u8]) -> Result<bool> {
    if hold_dataless(path) || placeholder_only(path) { return Err(not_written(path)) }
    match crate::vfs::read(path) {
        Ok(old) if old == bytes => return Ok(false),
        Ok(old) => { let _ = write_cache(&with_suffix(path, ".bak"), &old); }
        Err(_) => {}
    }
    write_atomic_with(path, bytes, false, Flush::Ordered)?;
    Ok(true)
}

#[cfg(test)]
thread_local! { static CRASH_AFTER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) }; }
#[cfg(test)]
pub(crate) fn set_crash_after(n: Option<usize>) { CRASH_AFTER.with(|c| c.set(n)); }
#[cfg(test)]
pub(crate) fn crash_point() -> bool {
    CRASH_AFTER.with(|c| match c.get() { Some(0) => true, Some(n) => { c.set(Some(n - 1)); false } None => false })
}

fn write_whole(root: &Path, me: &Device, merged: &mut Merged) -> Result<()> {
    let mut items: BTreeMap<String, Fields> = BTreeMap::new();
    let expired = now_ms().saturating_sub(PURGED_KEPT_MS);
    for fields in merged.items.values_mut() {
        if fields.get("purged").is_some_and(|w| w.dev == me.id && !w.v.is_null() && w.ts < expired) { fields.retain(|_, w| w.dev != me.id); }
    }
    merged.items.retain(|_, f| !f.is_empty());
    for (item, fields) in &merged.items {
        for (k, w) in fields { if w.dev == me.id { items.entry(item.clone()).or_default().insert(k.clone(), (w.v.clone(), w.ts)); } }
    }
    crate::vfs::create_dir_all(dir(root))?;
    let own = format!("{}.json", me.id);
    save_json(&dir(root).join(&own), &DeviceFile { v: 1, device: me.clone(), items })?;
    let now = files(root);
    merged.files = merged.files.as_ref().filter(|was| same_files(root, was, &now, Some(&own))).map(|_| now);
    Ok(())
}

pub(super) fn has_user_data(fields: &BTreeMap<String, Value>) -> bool { fields.values().any(|v| !v.is_null()) }

fn clean(root: &Path, me: &str, merged: &mut Merged, shards: &BTreeSet<u8>) {
    let now = now_ms();
    let (old, active) = (now.saturating_sub(PURGED_KEPT_MS), now.saturating_sub(ACTIVE_MS));
    let last = merged.last_by_device();
    let seen_by_all = |t: &Won| t.ts < old && last.iter().all(|(d, l)| d == me || *d == t.dev || *l < active || *l > t.ts);
    let Merged { items, held, .. } = merged;
    for (id, fields) in items.iter_mut() {
        if id == FOLDER_ITEM || !fields.values().any(|w| w.dev == me) || !shards.contains(&shard_of(id)) { continue }
        let values: BTreeMap<String, Value> = fields.iter().map(|(k, w)| (k.clone(), w.v.clone())).collect();
        let drop = match tomb(fields) {
            Some(t) => seen_by_all(t),
            None if !has_user_data(&values) => fields.values().max_by(|a, b| (a.ts, &a.dev).cmp(&(b.ts, &b.dev))).is_some_and(seen_by_all),
            None => fields.values().all(|w| w.ts < old) && fields.get("trashed").is_none_or(|w| w.v.is_null()) && !here(root, fields.get("path")),
        };
        let holds_down = fields.iter().any(|(k, w)| w.dev == me && held.contains(&(id.clone(), k.clone())));
        if drop && !holds_down { fields.retain(|_, w| w.dev != me); }
    }
    items.retain(|_, f| !f.is_empty());
}

fn here(root: &Path, path: Option<&Won>) -> bool {
    let Some(rel) = path.and_then(|w| w.v.as_str()).filter(|s| !s.is_empty()) else { return false };
    let p = root.join(rel.trim_end_matches('/'));
    p.fs_exists() || layout::placeholder(&p).is_some_and(|q| q.fs_exists())
}

pub(super) fn clean_all(root: &Path, me: &Device, warnings: &mut Vec<String>) -> Result<()> {
    if !dir(root).join(&me.id).fs_is_dir() { return Ok(()) }
    let mut merged = load(root, &me.id, warnings);
    write_own(root, me, &mut merged, None)
}

pub(super) fn needs_shards(root: &Path, me: &str) -> bool { dir(root).join(format!("{me}.json")).fs_exists() }

pub(super) fn to_shards(root: &Path, me: &Device, warnings: &mut Vec<String>) -> Result<bool> {
    let d = dir(root);
    let whole = d.join(format!("{}.json", me.id));
    let (own, tmp) = (d.join(&me.id), d.join(format!("{}.tmp", me.id)));
    let remove = || -> Result<bool> {
        let bak = with_suffix(&whole, ".bak");
        if bak.fs_exists() { crate::vfs::remove_file(&bak)?; }
        if !whole.fs_exists() { return Ok(false) }
        crate::vfs::remove_file(&whole)?;
        Ok(true)
    };
    if tmp.fs_exists() { crate::vfs::remove_dir_all(&tmp)?; }
    if own.fs_is_dir() { return remove() }
    if crate::vfs::is_dataless(&whole) { return Ok(false) }
    let Ok(bytes) = crate::vfs::read(&whole) else { return Ok(false) };
    let keep = d.join(format!("{}.json.single", me.id));
    if crate::vfs::read(&keep).ok().as_deref() != Some(&bytes[..]) { write_atomic(&keep, &bytes)?; }
    let f: DeviceFile = load_json(&whole, "文档索引", warnings);
    let mut shards: BTreeMap<u8, BTreeMap<String, Fields>> = BTreeMap::new();
    for (item, fields) in f.items { shards.entry(shard_of(&item)).or_default().insert(item, fields); }
    crate::vfs::create_dir_all(&tmp)?;
    write_atomic_with(&tmp.join("device.json"), &serde_json::to_vec_pretty(me)?, false, Flush::Ordered)?;
    for (n, items) in shards { write_atomic_with(&tmp.join(shard_name(n)), &serde_json::to_vec_pretty(&ShardFile { v: 1, items })?, false, Flush::Ordered)?; }
    #[cfg(unix)]
    sync_file(&crate::vfs::File::open(&tmp)?, Flush::Ordered)?;
    crate::vfs::rename(&tmp, &own)?;
    #[cfg(unix)]
    crate::vfs::sync_all(&crate::vfs::File::open(&d)?)?;
    remove()
}

pub(super) fn tend_single(root: &Path, me: &str, here: &mut Here) -> Result<()> {
    let keep = dir(root).join(format!("{me}.json.single"));
    if !keep.fs_exists() { here.converted = 0; return Ok(()) }
    if here.converted == 0 { here.converted = now_ms(); return Ok(()) }
    if now_ms().saturating_sub(here.converted) >= PURGED_KEPT_MS { crate::vfs::remove_file(&keep)?; here.converted = 0; }
    Ok(())
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Here {
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub seen: HashMap<String, String>,
    #[serde(default)]
    pub cleaned: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub converted: u64,
}

impl Here {
    fn path(root: &Path, key: &str, me: &str) -> PathBuf { local_base(root).join("libraries").join(format!("{key}.{me}.meta.json")) }
    pub fn read(root: &Path, key: &str, me: &str) -> Here { reread(&Self::path(root, key, me)).unwrap_or_default() }
    pub fn save(&self, root: &Path, key: &str, me: &str) -> Result<()> {
        let p = Self::path(root, key, me);
        if let Some(d) = p.parent() { crate::vfs::create_dir_all(d)?; }
        write_cache(&p, &serde_json::to_vec(self)?)
    }
}

pub fn origins(root: &Path) -> HashMap<String, String> {
    load(root, &device().id, &mut vec![]).items.iter().filter_map(|(id, f)| Some((id.clone(), f.get("created")?.dev.clone()))).collect()
}

pub fn device() -> Device {
    static DEVICE: std::sync::OnceLock<Device> = std::sync::OnceLock::new();
    let mut d = DEVICE.get_or_init(|| {
        let path = local_base(Path::new("")).join("device.json");
        let mut d: Device = reread(&path).unwrap_or_default();
        if d.id.is_empty() {
            d.id = uuid::Uuid::new_v4().to_string();
            if let Some(p) = path.parent() { let _ = crate::vfs::create_dir_all(p); }
            let _ = write_atomic(&path, &serde_json::to_vec_pretty(&d).unwrap_or_default());
        }
        d.platform = if cfg!(target_family = "wasm") { "web".into() } else { std::env::consts::OS.to_string() };
        if d.name.is_empty() { d.name = whoami_host(); }
        d
    }).clone();
    let named = NAME.read().unwrap_or_else(|e| e.into_inner());
    if !named.is_empty() { d.name = named.clone(); }
    let on = PLATFORM.read().unwrap_or_else(|e| e.into_inner());
    if !on.is_empty() { d.platform = on.clone(); }
    d
}

pub fn set_device_platform(os: &str) { *PLATFORM.write().unwrap_or_else(|e| e.into_inner()) = os.trim().to_string(); }
static PLATFORM: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
pub fn set_device_name(name: &str) { *NAME.write().unwrap_or_else(|e| e.into_inner()) = name.trim().to_string(); }
static NAME: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

fn whoami_host() -> String {
    let env = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    if !env.trim().is_empty() || cfg!(target_family = "wasm") { return env.trim().to_string() }
    #[cfg(target_os = "macos")]
    for args in [["--get", "ComputerName"], ["--get", "LocalHostName"]] {
        let out = std::process::Command::new("/usr/sbin/scutil").args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        if let Ok(o) = out && o.status.success() && let Ok(s) = String::from_utf8(o.stdout) && !s.trim().is_empty() { return s.trim().to_string() }
    }
    ["/proc/sys/kernel/hostname", "/etc/hostname"].iter().find_map(|f| std::fs::read_to_string(f).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())).unwrap_or_default()
}

impl Device {
    pub fn label(&self) -> String {
        if !self.name.trim().is_empty() { return self.name.trim().to_string() }
        let platform = match self.platform.as_str() {
            "macos" => "macOS", "ios" => "iOS", "web" => "Web", "windows" => "Windows", "linux" => "Linux", "android" => "Android",
            "" => "?", p => p,
        };
        format!("{platform} {}", self.id.chars().take(4).collect::<String>())
    }
}

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub device: Device,
    pub last: u64,
}

pub(super) fn devices(root: &Path) -> Vec<DeviceInfo> {
    let mut by_id: BTreeMap<String, DeviceInfo> = BTreeMap::new();
    for (_, f) in device_files(root) {
        let last = f.items.values().flat_map(|fields| fields.values().map(|(_, ts)| *ts)).max().unwrap_or(0);
        let e = by_id.entry(f.device.id.clone()).or_insert(DeviceInfo { device: f.device.clone(), last: 0 });
        if last >= e.last { *e = DeviceInfo { device: f.device, last }; }
    }
    let mut out: Vec<DeviceInfo> = by_id.into_values().collect();
    out.sort_by(|a, b| (b.last, &a.device.id).cmp(&(a.last, &b.device.id)));
    out
}

fn device_files(root: &Path) -> Vec<(PathBuf, DeviceFile)> {
    let (files, dirs) = listing(root);
    let mut out: Vec<(PathBuf, DeviceFile)> = vec![];
    for dev in &dirs {
        let mut f: DeviceFile = reread(&dir(root).join(dev).join("device.json")).map(|device| DeviceFile { device, ..Default::default() }).unwrap_or_default();
        f.device.id = dev.clone();
        for (_, p) in files.iter().filter(|(rel, _)| rel.split_once('/').is_some_and(|(d, _)| d == dev) && matches!(kind_of(rel), Kind::Shard(_))) {
            if crate::vfs::is_dataless(p) { continue }
            let Some(s) = crate::vfs::read(p).ok().and_then(|b| serde_json::from_slice::<ShardFile>(&b).ok()) else { continue };
            f.items.extend(s.items);
        }
        out.push((dir(root).join(dev), f));
    }
    for (rel, p) in files.iter().filter(|(rel, _)| kind_of(rel) == Kind::Whole && !dirs.contains(rel.trim_end_matches(".json"))) {
        if crate::vfs::is_dataless(p) { continue }
        let Some(mut f) = crate::vfs::read(p).ok().and_then(|b| serde_json::from_slice::<DeviceFile>(&b).ok()) else { continue };
        if f.device.id.is_empty() { f.device.id = rel.trim_end_matches(".json").to_string(); }
        if !dirs.contains(&f.device.id) { out.push((p.clone(), f)); }
    }
    out
}

pub(super) fn retire(root: &Path, me: &Device, gone: &str, warnings: &mut Vec<String>) -> Result<Merged> {
    anyhow::ensure!(gone != me.id, "不能移除当前设备");
    let all = load(root, &me.id, warnings);
    let files = device_files(root);
    anyhow::ensure!(files.iter().any(|(_, f)| f.device.id == gone), "没有这台设备");
    let mine = own_items(root, &me.id, warnings);
    let mut rest = Merged { last: all.last.iter().filter(|(_, (d, _))| d != gone).map(|(k, v)| (k.clone(), v.clone())).collect(), ..Default::default() };
    for (dev, items) in files.iter().filter(|(p, f)| f.device.id != gone && !is_own(root, &me.id, p)).map(|(_, f)| (&f.device.id, &f.items)).chain([(&me.id, &mine)]) {
        for (item, fields) in items {
            for (k, (v, ts)) in fields { rest.put(item, k, Won { v: v.clone(), ts: *ts, dev: dev.clone() }); }
        }
    }
    for (item, fields) in &all.items {
        for (k, w) in fields.iter().filter(|(_, w)| w.dev == gone) {
            let slot = rest.items.entry(item.clone()).or_default();
            let ts = match slot.get(k) { Some(o) if o.dev != me.id && (o.ts, &o.dev) >= (w.ts, &me.id) => o.ts + 1, _ => w.ts };
            rest.max = rest.max.max(ts);
            slot.insert(k.clone(), Won { v: w.v.clone(), ts, dev: me.id.clone() });
        }
    }
    write_own(root, me, &mut rest, None)?;
    for (p, f) in files {
        if f.device.id != gone { continue }
        if p.fs_is_dir() { crate::vfs::remove_dir_all(&p)?; } else { crate::vfs::remove_file(&p)?; }
    }
    Ok(rest)
}

fn is_own(root: &Path, me: &str, p: &Path) -> bool { *p == dir(root).join(me) || *p == dir(root).join(format!("{me}.json")) }

fn own_items(root: &Path, me: &str, warnings: &mut Vec<String>) -> BTreeMap<String, Fields> {
    let own = dir(root).join(me);
    if !own.fs_is_dir() { return load_json::<DeviceFile>(&dir(root).join(format!("{me}.json")), "文档索引", warnings).items }
    let mut items = BTreeMap::new();
    for n in 0..SHARDS {
        let p = own.join(shard_name(n));
        if p.fs_exists() { items.extend(load_json::<ShardFile>(&p, "文档索引", warnings).items); }
    }
    items
}

pub(super) fn path_id(key: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let nfc: String = key.nfc().collect();
    let digest = sha1_smol::Sha1::from(nfc.as_bytes()).digest().bytes();
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    uuid::Builder::from_sha1_bytes(b).into_uuid().to_string()
}

pub(super) fn upgrade(root: &Path, me: &Device, warnings: &mut Vec<String>) -> Result<()> {
    let internal = root.join(INTERNAL);
    let disk: DiskIndex = load_json(&internal.join("index.json"), "文档索引", warnings);
    let mut changes = vec![];
    let mut ids = HashSet::new();
    for (key, a) in &disk {
        let id = if a.id.is_empty() || ids.contains(&a.id) { path_id(key) } else { a.id.clone() };
        ids.insert(id.clone());
        for (k, v) in fields_of(key, a) { changes.push((id.clone(), k, v)); }
    }
    let settings: Value = reread(&internal.join("settings.json")).unwrap_or(Value::Null);
    for k in ["history_limit", "history_retention_days", "local_history", "trash_days"] { if let Some(n) = settings.get(k).filter(|v| !v.is_null()) { changes.push((FOLDER_ITEM.into(), k.into(), n.clone())); } }
    if let Some(Value::Object(look)) = settings.get("look") {
        for (k, v) in look { changes.push((FOLDER_ITEM.into(), format!("look.{k}"), v.clone())); }
    }
    if let Some(Value::Object(tops)) = settings.get("scroll_top") {
        for (id, v) in tops { if ids.contains(id) { changes.push((id.clone(), "scroll".into(), v.clone())); } }
    }
    let _ = crate::vfs::remove_file(dir(root).join(format!("{}.json", me.id)));
    commit(root, me, &std::cell::Cell::new(0), changes, warnings)?;
    let marker = internal.join("format.json");
    let id = reread::<FormatMarker>(&marker).map(|m| m.id).unwrap_or_default();
    write_atomic(&marker, &serde_json::to_vec_pretty(&FormatMarker { format: 5, id: if id.is_empty() { uuid::Uuid::new_v4().to_string() } else { id } })?)?;
    if internal.join("index.json").fs_exists() { let _ = crate::vfs::rename(internal.join("index.json"), internal.join("index.json.v4")); }
    Ok(())
}

pub(super) fn trashed_value(t: &Trashed) -> Value {
    let folder = t.meta.folder.is_some();
    let mut fields = fields_of("", &Attached::of("", &t.meta));
    fields.remove("path");
    let mut v = serde_json::json!({ "from": if folder { format!("{}/", t.meta.rel) } else { t.meta.rel.clone() }, "at": t.deleted, "meta": fields });
    if let Some(p) = &t.meta.parent { v["parent"] = Value::String(p.clone()); }
    if let Some(r) = &t.root { v["root"] = Value::String(r.clone()); }
    v
}

pub(super) fn trashed_of(v: &Value) -> Option<Trashed> {
    let from = v.get("from")?.as_str()?;
    let mut obj = v.get("meta").and_then(Value::as_object).cloned().unwrap_or_default();
    obj.insert("id".into(), Value::String(String::new()));
    let mut meta = serde_json::from_value::<Attached>(Value::Object(obj)).ok()?.meta();
    meta.rel = from.trim_end_matches('/').to_string();
    if from.ends_with('/') { meta.folder = Some(String::new()); }
    let mut one = HashMap::from([(String::new(), meta)]);
    derive_tree(&mut one);
    let mut meta = one.remove("").unwrap_or_default();
    meta.parent = v.get("parent").and_then(Value::as_str).map(str::to_string);
    Some(Trashed { meta, deleted: v.get("at")?.as_u64()?, root: v.get("root").and_then(Value::as_str).map(str::to_string) })
}

pub(super) fn upgrade6(root: &Path, me: &Device, warnings: &mut Vec<String>) -> Result<()> {
    let internal = root.join(INTERNAL);
    let merged = load(root, &me.id, warnings);
    let read = by_id(&merged.disk_index());
    let raw: HashMap<String, BTreeMap<String, Value>> = merged.items.iter().map(|(id, f)| (id.clone(), f.iter().filter(|(_, w)| !w.v.is_null()).map(|(k, w)| (k.clone(), w.v.clone())).collect())).collect();
    let mut keyed = read.clone();
    to_keys(&mut keyed, &keys_of(&raw));
    let mut changes = vec![];
    for (id, f) in &keyed {
        for k in ["order", "root_order"] {
            let (was, now) = (raw.get(id).and_then(|r| r.get(k)), f.get(k));
            if was != now { changes.push((id.clone(), k.to_string(), now.cloned().unwrap_or(Value::Null))); }
        }
    }
    let index = internal.join("trash").join("index.json");
    let trash: HashMap<String, Trashed> = load_json(&index, "回收站索引", warnings);
    for (id, t) in &trash {
        let v = trashed_value(t);
        if raw.get(id).and_then(|r| r.get("trashed")) != Some(&v) { changes.push((id.clone(), "trashed".into(), v)); }
    }
    changes.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    commit(root, me, &std::cell::Cell::new(0), changes, warnings)?;
    let marker = internal.join("format.json");
    let id = reread::<FormatMarker>(&marker).map(|m| m.id).unwrap_or_default();
    write_atomic(&marker, &serde_json::to_vec_pretty(&FormatMarker { format: 6, id: if id.is_empty() { uuid::Uuid::new_v4().to_string() } else { id } })?)?;
    if index.fs_exists() { crate::vfs::rename(&index, internal.join("trash").join("index.json.v5"))?; }
    Ok(())
}
