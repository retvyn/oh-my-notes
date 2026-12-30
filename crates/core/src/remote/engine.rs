use super::{Error, Result, Sha, SyncRemote, blob_sha, safe_path};
use crate::merge_file::{FileMerge, Kind, merge_file};
use crate::vfs::{self, KindExt, PathExt};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const TOO_LARGE: u64 = 100 * 1024 * 1024;
pub const LARGE: u64 = 50 * 1024 * 1024;
pub const BATCH_SMALL: u64 = 8 << 20;
#[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
pub const BATCH_BYTES: u64 = 32 << 20;
#[cfg(not(any(target_family = "wasm", target_os = "ios", target_os = "android")))]
pub const BATCH_COUNT: usize = 8 * 32;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub const BATCH_BYTES: u64 = 16 << 20;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub const BATCH_COUNT: usize = 200;
#[cfg(target_family = "wasm")]
pub const BATCH_BYTES: u64 = 12 << 20;
#[cfg(target_family = "wasm")]
pub const BATCH_COUNT: usize = 6 * 32;

pub fn placeholder(path: &str) -> Option<String> {
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(d, n)| (d, n));
    let real = name.strip_prefix('.')?.strip_suffix(".icloud").filter(|r| !r.is_empty())?;
    Some(if dir.is_empty() { real.to_string() } else { format!("{dir}/{real}") })
}

fn stub_of(path: &str) -> String {
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(d, n)| (d, n));
    if dir.is_empty() { format!(".{name}.icloud") } else { format!("{dir}/.{name}.icloud") }
}

pub fn synced(path: &str) -> bool {
    if placeholder(path).is_some() { return false }
    if let Some(dir) = marked_folder(path) { return !dir.split('/').any(|p| p.starts_with('.') || crate::shown::skips_name(p)) }
    let parts: Vec<&str> = path.split('/').collect();
    let name = parts[parts.len() - 1];
    if matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") || [".lock", ".tmp", ".sqlite-journal"].iter().any(|s| name.ends_with(s)) { return false }
    match parts[..] {
        [".gitignore"] => true,
        [".ohmynote", "format.json"] => true,
        [".ohmynote", "meta", file] => file.ends_with(".json"),
        [".ohmynote", "meta", dev, file] => !dev.ends_with(".tmp") && file.ends_with(".json"),
        [".ohmynote", "comments", dev, file] => !dev.ends_with(".tmp") && file.ends_with(".json"),
        [".ohmynote", "trash", "index.json" | "index.json.v5"] => false,
        [".ohmynote", "trash" | "themes", _, ..] => true,
        [".ohmynote", ..] => false,
        [".assets", "thumbs", ..] => false,
        [".assets", _, ..] => true,
        [.., ".obsidian", "app.json"] => !parts[..parts.len() - 2].iter().any(|p| p.starts_with('.') || crate::shown::skips_name(p)),
        [.., ".omn-vault.json"] => !parts[..parts.len() - 1].iter().any(|p| p.starts_with('.') || crate::shown::skips_name(p)),
        _ => !parts.iter().any(|p| p.starts_with('.') || crate::shown::skips_name(p)) && (is_document(name) || crate::shown::is_attachment(name)),
    }
}

pub const FOLDER_MARK: &str = ".ohmynote-folder";

pub fn take_order(path: &str) -> (bool, bool, bool) { (marked_folder(path).is_some(), !path.starts_with(".ohmynote/"), attachment(path)) }

pub fn marked_folder(path: &str) -> Option<&str> { path.strip_suffix(FOLDER_MARK)?.strip_suffix('/').filter(|d| !d.is_empty()) }

fn litter(name: &str) -> bool { matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini") }

fn own_only(path: &str) -> bool { path == FORMAT_FILE || path.starts_with(".ohmynote/meta/") }

pub const FORMAT_FILE: &str = ".ohmynote/format.json";

pub fn merges_itself(path: &str) -> bool { path == FORMAT_FILE }

fn merge_format(ours: &[u8], theirs: &[u8]) -> Vec<u8> {
    use serde_json::Value;
    let (Ok(Value::Object(o)), Ok(Value::Object(mut t))) = (serde_json::from_slice::<Value>(ours), serde_json::from_slice::<Value>(theirs)) else { return theirs.to_vec() };
    let format = |m: &serde_json::Map<String, Value>| m.get("format").and_then(Value::as_u64).unwrap_or(0);
    if format(&o) <= format(&t) { return theirs.to_vec() }
    t.insert("format".into(), format(&o).into());
    if t.get("id").and_then(Value::as_str).is_none_or(str::is_empty) && let Some(id) = o.get("id") { t.insert("id".into(), id.clone()); }
    serde_json::to_vec_pretty(&Value::Object(t)).unwrap_or_else(|_| theirs.to_vec())
}

fn skipped_dir(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    match parts[..] {
        [".ohmynote", "meta", dev, ..] if dev.ends_with(".tmp") => true,
        [".ohmynote"] | [".assets"] | [".ohmynote", "meta" | "trash" | "themes" | "comments", ..] => false,
        [".assets", "thumbs", ..] => true,
        [".assets", ..] => false,
        [.., ".obsidian"] => parts[..parts.len() - 1].iter().any(|p| p.starts_with('.') || crate::shown::skips_name(p)),
        _ => parts.iter().any(|p| p.starts_with('.') || crate::shown::skips_name(p)),
    }
}

pub fn attachment(path: &str) -> bool { path.starts_with(".assets/") || crate::shown::is_attachment(path.rsplit('/').next().unwrap_or(path)) }

fn is_document(name: &str) -> bool { crate::shown::kind_of_name(name).is_some() }

pub fn titles(paths: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in paths {
        let name = p.rsplit('/').next().unwrap_or(p);
        if p.split('/').any(|s| s.starts_with('.')) || !is_document(name) { continue }
        let title = name.rsplit_once('.').map_or(name, |(t, _)| t).to_string();
        if !out.contains(&title) { out.push(title) }
    }
    out
}

const GITIGNORE: &[&str] = &[
    ".ohmynote/.lock", ".ohmynote/index.json", ".ohmynote/index.json.bak", ".ohmynote/*.corrupt-*", ".ohmynote/settings.json",
    ".ohmynote/history/", ".ohmynote/history-trash/", ".ohmynote/before-folders-*/", ".ohmynote/trash/index.json", ".ohmynote/trash/index.json.v5", ".assets/thumbs/",
    ".ohmynote/meta/*.json.single", ".ohmynote/meta/*.tmp/", ".ohmynote/moving/", ".ohmynote/removed-assets/", ".ohmynote/migration.json", ".ohmynote/migration.json.rejected",
    "*.sqlite-journal", "*.tmp", ".DS_Store", "Thumbs.db",
];

pub fn omn_gitignore() -> String {
    let rules = GITIGNORE.iter().filter_map(|r| r.strip_prefix(".ohmynote/").or((!r.contains('/')).then_some(*r)));
    format!("# Oh My Notes：本机文件，不进 git\n{}\n", rules.collect::<Vec<_>>().join("\n"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    pub path: String,
    pub size: u64,
    pub modified: u128,
}

pub trait Folder {
    fn list(&self) -> Result<Vec<Local>>;
    fn read(&self, path: &str) -> Result<Vec<u8>>;
    fn write(&self, path: &str, bytes: &[u8]) -> Result<()>;
    fn remove(&self, path: &str) -> Result<()>;
    fn exists(&self, path: &str) -> bool;
    fn root(&self) -> Option<&Path> { None }
    fn write_batched(&self, path: &str, bytes: &[u8]) -> Result<()> { self.write(path, bytes) }
    fn settle(&self, _paths: &[String]) -> Result<()> { Ok(()) }
    fn write_parts(&self, path: &str, fill: &mut dyn FnMut(&mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>) -> Result<()> {
        let mut all = vec![];
        fill(&mut |b| { all.extend_from_slice(b); Ok(()) })?;
        self.write(path, &all)
    }
}

pub struct Dir(pub PathBuf);

fn local(path: &Path, e: std::io::Error) -> Error { Error::Local(format!("{}: {e}", path.display())) }

impl Dir {
    fn make_folder(&self, path: &str, bytes: &[u8]) -> Result<bool> {
        let Some(d) = marked_folder(path).filter(|_| bytes.is_empty()) else { return Ok(false) };
        let d = self.0.join(d);
        vfs::create_dir_all(&d).map_err(|e| local(&d, e))?;
        Ok(true)
    }

    fn unstub(&self, path: &str) {
        let stub = self.0.join(stub_of(path));
        if stub.fs_is_file() { let _ = vfs::remove_file(&stub); }
    }
}

impl Folder for Dir {
    fn root(&self) -> Option<&Path> { Some(&self.0) }
    fn list(&self) -> Result<Vec<Local>> {
        fn walk(root: &Path, rel: &str, out: &mut Vec<Local>) -> Result<()> {
            let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
            let mut empty = !rel.is_empty();
            for e in vfs::read_dir(&dir).map_err(|e| local(&dir, e))? {
                let e = e.map_err(|e| local(&dir, e))?;
                if !e.file_name().to_str().is_some_and(litter) { empty = false }
                let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
                let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                let kind = e.file_type().map_err(|e| local(&dir, e))?;
                if kind.is_symlink() { continue }
                if kind.fs_is_dir() {
                    if !skipped_dir(&path) { walk(root, &path, out)? }
                } else if let Ok(m) = e.metadata() {
                    let modified = m.modified().ok().and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                    out.push(Local { path, size: m.len(), modified });
                }
            }
            if empty { out.push(Local { path: format!("{rel}/{FOLDER_MARK}"), size: 0, modified: 0 }) }
            Ok(())
        }
        let mut out = vec![];
        walk(&self.0, "", &mut out)?;
        Ok(out)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>> {
        let p = self.0.join(path);
        if let Some(d) = marked_folder(path) && !p.fs_exists() && self.0.join(d).fs_is_dir() { return Ok(vec![]) }
        vfs::read(&p).map_err(|e| local(&p, e))
    }

    fn write(&self, path: &str, bytes: &[u8]) -> Result<()> {
        if self.make_folder(path, bytes)? { return Ok(()) }
        let p = self.0.join(path);
        if crate::lock::lock_flag(&p) { return Err(Error::Local(format!("{}: file is locked", p.display()))); }
        if let Some(dir) = p.parent() { vfs::create_dir_all(dir).map_err(|e| local(dir, e))? }
        self.unstub(path);
        crate::store::write_atomic(&p, bytes).map_err(|e| Error::Local(format!("{}: {e}", p.display())))
    }

    fn write_batched(&self, path: &str, bytes: &[u8]) -> Result<()> {
        if self.make_folder(path, bytes)? { return Ok(()) }
        let p = self.0.join(path);
        if crate::lock::lock_flag(&p) { return Err(Error::Local(format!("{}: file is locked", p.display()))); }
        if let Some(dir) = p.parent() { vfs::create_dir_all(dir).map_err(|e| local(dir, e))? }
        self.unstub(path);
        crate::store::write_atomic_with(&p, bytes, false, crate::store::Flush::Ordered).map_err(|e| Error::Local(format!("{}: {e}", p.display())))
    }

    #[cfg(not(unix))]
    fn settle(&self, _paths: &[String]) -> Result<()> { Ok(()) }
    #[cfg(unix)]
    fn settle(&self, paths: &[String]) -> Result<()> {
        let dirs: BTreeSet<PathBuf> = paths.iter().filter_map(|p| self.0.join(p).parent().map(Path::to_path_buf)).filter(|d| d.fs_is_dir()).collect();
        let sync = |d: &Path, flush| vfs::File::open(d).and_then(|f| crate::store::sync_file(&f, flush)).map_err(|e| local(d, e));
        for d in &dirs { sync(d, crate::store::Flush::Ordered)? }
        sync(&self.0, crate::store::Flush::Full)
    }

    fn write_parts(&self, path: &str, fill: &mut dyn FnMut(&mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>) -> Result<()> {
        if marked_folder(path).is_some() {
            let mut all = vec![];
            fill(&mut |b| { all.extend_from_slice(b); Ok(()) })?;
            return self.write(path, &all)
        }
        let p = self.0.join(path);
        if crate::lock::lock_flag(&p) { return Err(Error::Local(format!("{}: file is locked", p.display()))); }
        if let Some(dir) = p.parent() { vfs::create_dir_all(dir).map_err(|e| local(dir, e))? }
        self.unstub(path);
        let mut failed = None;
        let r = crate::store::write_atomic_stream(&p, &mut |w| {
            match fill(&mut |b| w.write_all(b).map_err(|e| local(&p, e))) {
                Ok(()) => Ok(()),
                Err(e) => { failed = Some(e); Err(std::io::Error::other("stopped")) }
            }
        });
        if let Some(e) = failed { return Err(e) }
        r.map_err(|e| Error::Local(format!("{}: {e}", p.display())))
    }

    fn remove(&self, path: &str) -> Result<()> {
        let p = self.0.join(path);
        if crate::lock::lock_flag(&p) {
            return Err(Error::Local(format!("{}: file is locked", p.display())));
        }
        if let Some(d) = marked_folder(path) && !p.fs_exists() {
            let d = self.0.join(d);
            let left: Vec<_> = vfs::read_dir(&d).into_iter().flatten().flatten().collect();
            if !left.iter().all(|e| e.file_name().to_str().is_some_and(litter)) { return Ok(()) }
            for e in left { let _ = vfs::remove_file(e.path()); }
        }
        self.unstub(path);
        match vfs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(local(&p, e)),
            _ => {}
        }
        let mut dir = p.parent();
        while let Some(d) = dir && d != self.0 && vfs::remove_dir(d).is_ok() { dir = d.parent() }
        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        self.0.join(path).fs_exists() || self.0.join(stub_of(path)).fs_is_file() || marked_folder(path).is_some_and(|d| self.0.join(d).fs_is_dir())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub commit: Option<Sha>,
    #[serde(default)]
    pub files: BTreeMap<String, Sha>,
    #[serde(default)]
    pub held: BTreeSet<String>,
    #[serde(default)]
    pub seen: BTreeMap<String, Seen>,
    #[serde(default)]
    pub mine: BTreeMap<String, (Option<Sha>, Sha)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub writing: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sending: Vec<Sending>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offline_since: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub missing: BTreeMap<String, Missing>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub strikes: BTreeMap<String, u32>,
}

fn is_zero(n: &u64) -> bool { *n == 0 }

pub const STRIKES: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    pub sha: Sha,
    pub why: Why,
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub at: u64,
}

impl Missing {
    pub fn due(&self, now: u64) -> bool { now >= self.at + (60_000u64 << self.tries.min(6)).min(3_600_000) }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "message")]
pub enum Why {
    Gone,
    Unwritable(String),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sending {
    #[serde(default)]
    pub commit: Option<Sha>,
    #[serde(default)]
    pub parent: Option<Sha>,
    #[serde(default)]
    pub files: BTreeMap<String, Option<Sha>>,
}

pub const KEPT_MINE: &str = "Oh-My-Note-Kept-Mine: ";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen { pub size: u64, pub modified: u128, pub sha: Sha }

const STATE: &str = "github.json";
const BASES: &str = "base";

impl State {
    pub fn new(repo: &str, branch: &str) -> Self { State { repo: repo.into(), branch: branch.into(), ..Default::default() } }

    pub fn load(dir: &Path) -> Result<State> {
        let p = dir.join(STATE);
        match vfs::read(&p) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| Error::Local(format!("{}: {e}", p.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(local(&p, e)),
        }
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        vfs::create_dir_all(dir).map_err(|e| local(dir, e))?;
        let p = dir.join(STATE);
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| Error::Local(e.to_string()))?;
        if vfs::read(&p).is_ok_and(|b| b == bytes) { return Ok(()) }
        crate::store::write_atomic(&p, &bytes).map_err(|e| Error::Local(format!("{}: {e}", p.display())))
    }
}

pub enum Merged {
    Clean(Vec<u8>),
    Conflict { merged: Vec<u8>, theirs: Vec<u8>, regions: usize, places: Vec<crate::merge::Conflict> },
}

pub struct Found<'a> {
    pub path: &'a str,
    pub merged: &'a [u8],
    pub theirs: &'a [u8],
    pub places: &'a [crate::merge::Conflict],
    pub reverse: bool,
    pub commit: Option<&'a str>,
}

pub trait Merger {
    fn mergeable(&self, path: &str) -> bool;
    fn merge(&self, path: &str, base: Option<&[u8]>, ours: &[u8], theirs: &[u8]) -> Merged;
}

pub struct KeepBoth;

impl Merger for KeepBoth {
    fn mergeable(&self, _: &str) -> bool { false }
    fn merge(&self, _: &str, _: Option<&[u8]>, ours: &[u8], theirs: &[u8]) -> Merged {
        if ours == theirs { Merged::Clean(ours.to_vec()) } else { Merged::Conflict { merged: ours.to_vec(), theirs: theirs.to_vec(), regions: 1, places: vec![] } }
    }
}

pub struct DocMerger;

impl Merger for DocMerger {
    fn mergeable(&self, path: &str) -> bool { Kind::of_name(path) != Kind::Other }
    fn merge(&self, path: &str, base: Option<&[u8]>, ours: &[u8], theirs: &[u8]) -> Merged {
        let kind = Kind::of_name(path);
        if kind == Kind::Other { return KeepBoth.merge(path, base, ours, theirs) }
        match merge_file(base, ours, theirs, kind) {
            FileMerge::Clean(b) => Merged::Clean(b),
            FileMerge::Conflicts { merged, regions, theirs } => Merged::Conflict { merged, theirs, regions: regions.len().max(1), places: regions },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum First {
    Ask,
    Merge,
}

pub struct Options<'a> {
    pub merger: &'a dyn Merger,
    pub conflict_copy: &'a dyn Fn(&str) -> String,
    pub message: &'a dyn Fn(&[String]) -> String,
    pub first: First,
    pub retries: usize,
    pub too_large: u64,
    pub large: u64,
    pub record_conflict: Option<&'a dyn Fn(&Found) -> Result<()>>,
    pub on_file: Option<&'a dyn Fn(u64, u64)>,
    pub stop: Option<&'a dyn Fn() -> bool>,
    pub on_sent: Option<&'a dyn Fn(super::Sent)>,
    pub own: Option<&'a str>,
    pub other: Option<&'a dyn Fn(Option<&str>) -> Option<Other>>,
    pub both_kept: Option<&'a dyn Fn(&str) -> String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Other {
    pub time: u64,
    pub same_machine: bool,
}

pub const OFFLINE_MS: u64 = 5 * 60_000;
pub const MANY_BLOCKS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side { Ours, Theirs }

fn later(other: Option<Other>, ours_ms: u64, offline: bool, many: impl FnOnce() -> bool) -> Option<Side> {
    let other = other.unwrap_or_default();
    if !other.same_machine && offline && many() { return None }
    Some(if ours_ms >= other.time { Side::Ours } else { Side::Theirs })
}

fn both_many(path: &str, base: Option<&[u8]>, ours: &[u8], theirs: &[u8]) -> bool {
    let kind = Kind::of_name(path);
    let parse = |b: &[u8]| crate::merge_file::parse_doc(b, kind);
    match (base.and_then(parse), parse(ours), parse(theirs)) {
        (Some(b), Some(o), Some(t)) => crate::merge::changed(&b, &o) >= MANY_BLOCKS && crate::merge::changed(&b, &t) >= MANY_BLOCKS,
        _ => true,
    }
}

impl<'a> Options<'a> {
    pub fn new(conflict_copy: &'a dyn Fn(&str) -> String, message: &'a dyn Fn(&[String]) -> String) -> Self {
        Options { merger: &DocMerger, conflict_copy, message, first: First::Ask, retries: 3, too_large: TOO_LARGE, large: LARGE, record_conflict: None, on_file: None, stop: None, on_sent: None, own: None, other: None, both_kept: None }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub uploaded: Vec<String>,
    pub downloaded: Vec<String>,
    pub merged: Vec<String>,
    pub conflicts: Vec<(String, String, usize)>,
    pub too_large: Vec<(String, u64)>,
    pub large: Vec<(String, u64)>,
    pub skipped: Vec<String>,
    pub commit: Option<Sha>,
    pub needs_choice: bool,
    pub stopped: bool,
    pub missing: Vec<(String, Why)>,
}

pub fn sync(folder: &dyn Folder, remote: &dyn SyncRemote, dir: &Path, o: &Options) -> Result<Outcome> {
    crate::writers::unrecorded(|| sync_inner(folder, remote, dir, o))
}

fn sync_inner(folder: &dyn Folder, remote: &dyn SyncRemote, dir: &Path, o: &Options) -> Result<Outcome> {
    let mut state = State::load(dir)?;
    let mut out = Outcome::default();
    for _ in 0..=o.retries {
        match round(folder, remote, dir, &mut state, o, &mut out) {
            Err(Error::Rejected) => continue,
            Err(Error::Offline(m)) => {
                if let Ok(mut s) = State::load(dir) && s.offline_since == 0 { s.offline_since = crate::time::now_ms(); let _ = s.save(dir); }
                return Err(Error::Offline(m))
            }
            r => {
                r?;
                if state.offline_since != 0 { state.offline_since = 0; state.save(dir)?; }
                for list in [&mut out.uploaded, &mut out.downloaded, &mut out.merged] { list.sort(); list.dedup() }
                return Ok(out);
            }
        }
    }
    Err(Error::Rejected)
}

fn per_file(e: &Error) -> bool {
    match e { Error::Offline(m) => m != super::PAUSED, Error::NotFound(_) | Error::Local(_) | Error::Other(_) => true, _ => false }
}

enum Act { Take(Option<Sha>), Push, Merge(Sha) }

fn round(folder: &dyn Folder, remote: &dyn SyncRemote, dir: &Path, state: &mut State, o: &Options, out: &mut Outcome) -> Result<()> {
    let started = crate::time::now_ms();
    let mut times = HashMap::new();
    let mut ours = scan_timed(folder, state, &mut times)?;
    let scanned_disk = ours.clone();
    let initial_writing = state.writing.clone();
    for p in &state.writing { ours.remove(p); }
    let head = remote.head(&state.branch)?;
    if head.is_none() { state.commit = None; state.files.clear(); state.sending.clear(); state.missing.clear(); state.strikes.clear() }
    if let Some(h) = &head && !state.sending.is_empty() {
        let mut landed = None;
        for (i, s) in state.sending.iter().enumerate().rev() {
            let Some(c) = s.commit.as_deref().filter(|c| s.parent == state.commit && s.parent.as_deref() != Some(*c)) else { continue };
            if c == h || remote.descends(h, c, state.commit.as_deref())? { landed = Some(i); break }
        }
        if let Some(i) = landed {
            let s = state.sending.remove(i);
            for (p, sha) in s.files {
                match sha {
                    Some(sha) => { let before = state.files.insert(p.clone(), sha.clone()); if o.record_conflict.is_some() { state.mine.insert(p, (before, sha)); } }
                    None => { state.files.remove(&p); state.mine.remove(&p); }
                }
            }
            state.commit = s.commit;
            state.sending.clear();
            state.save(dir)?;
        }
    }
    let base = state.files.clone();
    let seen_there = {
        let mut t = base.clone();
        for (p, m) in &state.missing {
            if m.sha.is_empty() {
                t.remove(p);
            } else {
                t.insert(p.clone(), m.sha.clone());
            }
        }
        t
    };
    let mut known: HashMap<Sha, Vec<u8>> = HashMap::new();
    let mut sizes: HashMap<Sha, u64> = HashMap::new();
    let mut theirs: BTreeMap<String, Sha> = BTreeMap::new();
    match (&state.commit, &head) {
        (_, None) => {}
        (None, Some(h)) => {
            let tree = remote.tree(h)?;
            if !ours.is_empty() && o.first == First::Ask && tree.iter().any(|e| synced(&e.path) && !own_only(&e.path)) { out.needs_choice = true; return Ok(()) }
            for e in tree {
                if !synced(&e.path) { continue }
                sizes.insert(e.sha.clone(), e.size);
                theirs.insert(e.path, e.sha);
            }
        }
        (Some(c), Some(h)) if c == h => theirs = seen_there,
        (Some(c), Some(h)) => {
            theirs = seen_there;
            match remote.changed(c, h) {
                Ok(changes) => for ch in changes {
                    if let Some(p) = &ch.previous { theirs.remove(p); }
                    match ch.sha { Some(s) => { theirs.insert(ch.path, s); } None => { theirs.remove(&ch.path); } }
                },
                Err(Error::NotFound(_)) => theirs = remote.tree(h)?.into_iter().map(|e| (e.path, e.sha)).collect(),
                Err(e) => return Err(e),
            }
        }
    }
    theirs.retain(|p, _| synced(p));
    out.skipped = theirs.keys().filter(|p| !safe_path(p)).cloned().collect();
    theirs.retain(|p, _| safe_path(p));
    let mut base = base;
    for s in &state.sending {
        for (p, sha) in &s.files {
            if theirs.get(p) != sha.as_ref() { continue }
            match sha { Some(x) => { base.insert(p.clone(), x.clone()); } None => { base.remove(p); } }
        }
    }
    let (mut ours, mut base) = (ours, base);
    let bad: Vec<String> = ours.keys().filter(|p| !safe_path(p)).cloned().collect();
    ours.retain(|p, _| safe_path(p));
    out.skipped.extend(bad);
    let remote_files = theirs.clone();
    let now = crate::time::now_ms();
    state.missing.retain(|p, m| {
        if m.sha.is_empty() {
            !remote_files.contains_key(p) && ours.contains_key(p)
        } else {
            remote_files.get(p) == Some(&m.sha) && !ours.contains_key(p)
        }
    });
    state.strikes.retain(|p, _| remote_files.contains_key(p));
    for (p, m) in &state.missing {
        if m.sha.is_empty() {
            let unlocked = folder.root().is_some_and(|r| !crate::lock::lock_flag(&r.join(p)));
            if !m.due(now) && !unlocked
                && let Some(prev_sha) = base.get(p)
            {
                theirs.insert(p.clone(), prev_sha.clone());
            }
        } else if !m.due(now) {
            theirs.remove(p);
        }
    }
    let remote_moves = follow_moves(folder, &mut base, &mut ours, &mut theirs, out)?;

    let first = state.commit.is_none();
    let paths: BTreeSet<&String> = base.keys().chain(ours.keys()).chain(theirs.keys()).collect();
    let own = |p: &str| o.own.is_some_and(|id| !id.is_empty() && (p.strip_prefix(".ohmynote/meta/").and_then(|r| r.strip_prefix(id)).is_some_and(|r| r.starts_with('/') || r == ".json")
        || p.strip_prefix(".ohmynote/comments/").and_then(|r| r.strip_prefix(id)).is_some_and(|r| r.starts_with('/'))));
    let mut acts = vec![];
    for p in paths {
        let (b, l, r) = (base.get(p), ours.get(p), theirs.get(p));
        let act = if l == r { continue }
            else if l == b || (b.is_none() && r.is_some() && p == FORMAT_FILE) { Act::Take(r.cloned()) }
            else if r == b || (l.is_some() && own(p)) { Act::Push }
            else {
                match (l, r) {
                    (None, Some(_)) => Act::Take(r.cloned()),
                    (Some(_), None) => Act::Push,
                    (Some(_), Some(r)) => Act::Merge(r.clone()),
                    (None, None) => continue,
                }
            };
        acts.push((p.clone(), act));
    }
    acts.sort_by_key(|(p, _)| take_order(p));
    let waited = |since: u64| since != 0 && started.saturating_sub(since) >= OFFLINE_MS;
    let offline = waited(state.offline_since) || ours.iter().filter(|(p, s)| base.get(*p) != Some(*s)).filter_map(|(p, _)| times.get(p)).min().is_some_and(|&t| waited(t));
    let maker = std::cell::OnceCell::new();

    let mut batches: HashMap<usize, (Vec<Sha>, Vec<String>)> = HashMap::new();
    {
        let (mut start, mut cur, mut paths, mut size, mut queued) = (0, Vec::<Sha>::new(), Vec::<String>::new(), 0u64, HashSet::new());
        let picture = attachment;
        for (i, (p, act)) in acts.iter().enumerate() {
            let Act::Take(Some(sha)) = act else { continue };
            let Some(&n) = sizes.get(sha) else { continue };
            if n > BATCH_SMALL || !queued.insert(sha.clone()) { continue }
            let turn = paths.last().is_some_and(|q: &String| picture(q) != picture(p));
            if !cur.is_empty() && (turn || cur.len() == BATCH_COUNT || size + n > BATCH_BYTES) { batches.insert(start, (std::mem::take(&mut cur), std::mem::take(&mut paths))); size = 0 }
            if cur.is_empty() { start = i }
            cur.push(sha.clone());
            paths.push(p.clone());
            size += n;
        }
        if !cur.is_empty() { batches.insert(start, (cur, paths)); }
    }
    let settle = |state: &mut State| -> Result<()> {
        if state.writing.is_empty() { return Ok(()) }
        folder.settle(&state.writing.iter().cloned().collect::<Vec<_>>())?;
        state.writing.clear();
        state.save(dir)
    };
    let fetch = |sha: &str, known: &mut HashMap<Sha, Vec<u8>>| -> Result<Vec<u8>> {
        match known.remove(sha) { Some(b) => Ok(b), None => remote.blob(sha) }
    };
    let local_changed_since_scan = |path: &str, scanned: Option<&Sha>| -> Option<Vec<u8>> {
        if marked_folder(path).is_some() || !folder.exists(path) {
            return None;
        }
        let cur = folder.read(path).ok()?;
        let cur_sha = blob_sha(&cur);
        (scanned != Some(&cur_sha)).then_some(cur)
    };
    let mut push: BTreeMap<String, Option<Vec<u8>>> = BTreeMap::new();
    let mut taken_copies = HashSet::new();
    let mut kept: Vec<String> = vec![];
    let overwritten = std::cell::OnceCell::new();
    let (mut written, mut written_bytes) = (0u64, 0u64);
    for (i, (p, act)) in acts.into_iter().enumerate() {
        if written > 0 && known.is_empty() && matches!(act, Act::Take(Some(_))) && o.stop.is_some_and(|f| f()) {
            settle(state)?;
            out.stopped = true;
            return Ok(())
        }
        if let Some((shas, paths)) = batches.remove(&i) {
            settle(state)?;
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| remote.blobs(&shas))).unwrap_or_else(|_| Err(Error::Other("a batch panicked".into()))) {
                Ok(b) => known.extend(b),
                Err(e) if !per_file(&e) => return Err(e),
                Err(_) => {}
            }
            if let Some(next) = batches.keys().filter(|&&k| k > i).min() { remote.prefetch(&batches[next].0) }
            state.writing = paths.into_iter().collect();
            state.save(dir)?;
        }
        let mut diverted_merge: Option<(Sha, Vec<u8>, Vec<u8>)> = None;
        match act {
            Act::Take(Some(sha)) => {
                written += 1;
                written_bytes += sizes.get(&sha).copied().unwrap_or(0);
                if let Some(f) = o.on_file { f(written, written_bytes) }
                let scanned_sha = if initial_writing.contains(&p) { scanned_disk.get(&p) } else { ours.get(&p) };
                let pre_changed = local_changed_since_scan(&p, scanned_sha);
                if let Some(mine) = pre_changed {
                    let other = fetch(&sha, &mut known)?;
                    if mine == other {
                        state.strikes.remove(&p);
                        state.missing.remove(&p);
                        keep_base(dir, o, &p, &sha, &other);
                        continue;
                    }
                    diverted_merge = Some((sha.clone(), mine, other));
                } else {
                    let can_stream = !known.contains_key(&sha)
                        && marked_folder(&p).is_none()
                        && !o.merger.mergeable(&p)
                        && !(o.record_conflict.is_some() && state.mine.contains_key(&p));
                    if can_stream {
                        if let Some(root) = folder.root() {
                            let dest = root.join(&p);
                            if crate::lock::lock_flag(&dest) {
                                let tries = state.missing.get(&p).map_or(0, |m| m.tries) + 1;
                                state.strikes.remove(&p);
                                state.missing.insert(p, Missing { sha, why: Why::Unwritable(format!("{}: file is locked", dest.display())), tries, at: crate::time::now_ms() });
                                continue;
                            }
                            let mut stage_path = dest.with_file_name(format!(
                                ".{}.sync-stage-{}-{}.tmp",
                                dest.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
                                std::process::id(),
                                crate::time::now_ms()
                            ));
                            if let Some(parent) = dest.parent() && let Err(e) = vfs::create_dir_all(parent) {
                                let tries = state.missing.get(&p).map_or(0, |m| m.tries) + 1;
                                state.strikes.remove(&p);
                                state.missing.insert(p, Missing { sha, why: Why::Unwritable(format!("{}: {e}", parent.display())), tries, at: crate::time::now_ms() });
                                continue;
                            }
                            let stream_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                                let mut f = vfs::File::create(&stage_path).map_err(|e| local(&stage_path, e))?;
                                remote.blob_parts(&sha, &mut |chunk| {
                                    use std::io::Write;
                                    f.write_all(chunk).map_err(|e| local(&stage_path, e))
                                })?;
                                use std::io::Write;
                                f.flush().map_err(|e| local(&stage_path, e))?;
                                crate::store::sync_file(&f, crate::store::Flush::Ordered).map_err(|e| local(&stage_path, e))?;
                                Ok(())
                            }));
                            let why = match stream_res {
                                Ok(Ok(())) => {
                                    if let Some(mine) = local_changed_since_scan(&p, scanned_sha) {
                                        let other = vfs::read(&stage_path).map_err(|e| local(&stage_path, e))?;
                                        let _ = vfs::remove_file(&stage_path);
                                        if mine == other {
                                            state.strikes.remove(&p);
                                            state.missing.remove(&p);
                                            continue;
                                        }
                                        diverted_merge = Some((sha.clone(), mine, other));
                                        None
                                    } else {
                                        let stub = root.join(stub_of(&p));
                                        let _ = vfs::remove_file(&stub);
                                        match vfs::rename(&stage_path, &dest) {
                                            Ok(()) => {
                                                state.strikes.remove(&p);
                                                state.missing.remove(&p);
                                                out.downloaded.push(p);
                                                continue;
                                            }
                                            Err(e) => {
                                                let _ = vfs::remove_file(&stage_path);
                                                Some(Why::Unwritable(format!("{}: {e}", dest.display())))
                                            }
                                        }
                                    }
                                }
                                Ok(Err(Error::NotFound(_))) => {
                                    let _ = vfs::remove_file(&stage_path);
                                    Some(Why::Gone)
                                }
                                Ok(Err(Error::Local(m))) => {
                                    let _ = vfs::remove_file(&stage_path);
                                    Some(Why::Unwritable(m))
                                }
                                Ok(Err(e @ (Error::Other(_) | Error::Offline(_)))) if per_file(&e) && !o.stop.is_some_and(|f| f()) => {
                                    let _ = vfs::remove_file(&stage_path);
                                    let n = state.strikes.entry(p.clone()).or_default();
                                    *n += 1;
                                    if *n < STRIKES && !state.missing.contains_key(&p) { state.save(dir)?; return Err(e) }
                                    let (Error::Other(m) | Error::Offline(m)) = e else { unreachable!() };
                                    Some(Why::Failed(m))
                                }
                                Ok(Err(e)) => {
                                    let _ = vfs::remove_file(&stage_path);
                                    return Err(e);
                                }
                                Err(panic) => {
                                    let _ = vfs::remove_file(&stage_path);
                                    Some(Why::Failed(format!("panic: {}", panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default())))
                                }
                            };
                            stage_path.clear();
                            if let Some(why) = why {
                                let tries = state.missing.get(&p).map_or(0, |m| m.tries) + 1;
                                state.strikes.remove(&p);
                                state.missing.insert(p, Missing { sha, why, tries, at: crate::time::now_ms() });
                                continue;
                            }
                        } else {
                            let mut collected = Vec::new();
                            let stream_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
                                remote.blob_parts(&sha, &mut |chunk| {
                                    collected.extend_from_slice(chunk);
                                    Ok(())
                                })
                            }));
                            let why = match stream_res {
                                Ok(Ok(())) => {
                                    if let Some(mine) = local_changed_since_scan(&p, scanned_sha) {
                                        if mine == collected {
                                            state.strikes.remove(&p);
                                            state.missing.remove(&p);
                                            continue;
                                        }
                                        diverted_merge = Some((sha.clone(), mine, collected));
                                        None
                                    } else {
                                        match folder.write(&p, &collected) {
                                            Ok(()) => {
                                                state.strikes.remove(&p);
                                                state.missing.remove(&p);
                                                out.downloaded.push(p);
                                                continue;
                                            }
                                            Err(Error::Local(m)) => Some(Why::Unwritable(m)),
                                            Err(e) => return Err(e),
                                        }
                                    }
                                }
                                Ok(Err(Error::NotFound(_))) => Some(Why::Gone),
                                Ok(Err(Error::Local(m))) => Some(Why::Unwritable(m)),
                                Ok(Err(e @ (Error::Other(_) | Error::Offline(_)))) if per_file(&e) && !o.stop.is_some_and(|f| f()) => {
                                    let n = state.strikes.entry(p.clone()).or_default();
                                    *n += 1;
                                    if *n < STRIKES && !state.missing.contains_key(&p) { state.save(dir)?; return Err(e) }
                                    let (Error::Other(m) | Error::Offline(m)) = e else { unreachable!() };
                                    Some(Why::Failed(m))
                                }
                                Ok(Err(e)) => return Err(e),
                                Err(panic) => Some(Why::Failed(format!("panic: {}", panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default()))),
                            };
                            if let Some(why) = why {
                                let tries = state.missing.get(&p).map_or(0, |m| m.tries) + 1;
                                state.strikes.remove(&p);
                                state.missing.insert(p, Missing { sha, why, tries, at: crate::time::now_ms() });
                                continue;
                            }
                        }
                    } else {
                        let took = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Option<(Vec<u8>, Vec<u8>)>> {
                            let batched = known.contains_key(&sha) && state.writing.contains(&p);
                            let bytes = fetch(&sha, &mut known)?;
                            if let Some(mine) = local_changed_since_scan(&p, scanned_sha) {
                                if mine == bytes {
                                    keep_base(dir, o, &p, &sha, &bytes);
                                    return Ok(None);
                                }
                                return Ok(Some((mine, bytes)));
                            }
                            if let Some(root) = folder.root() && o.merger.mergeable(&p) && crate::objects::recording(root) && let Ok(here) = folder.read(&p) && here != bytes { crate::objects::before_sync(root, &p, &here) }
                            if batched { folder.write_batched(&p, &bytes)?; keep_base_batched(dir, o, &p, &sha, &bytes) } else { folder.write(&p, &bytes)?; keep_base(dir, o, &p, &sha, &bytes) }
                            if let (Some(record), Some((before, pushed))) = (o.record_conflict, state.mine.remove(&p))
                                && base.get(&p) == Some(&pushed) && !merges_itself(&p) && overwritten.get_or_init(|| kept_mine(remote, state.commit.as_deref(), head.as_deref())).contains(&p) {
                                let ours = base_blob(dir, remote, &pushed)?;
                                let before = match &before { Some(b) if o.merger.mergeable(&p) => Some(base_blob(dir, remote, b)?), _ => None };
                                let (merged, places) = match o.merger.merge(&p, before.as_deref(), &bytes, &ours) {
                                    Merged::Conflict { merged, places, .. } => (merged, places),
                                    Merged::Clean(_) => (vec![], vec![]),
                                };
                                if !merged.is_empty() { record(&Found { path: &p, merged: &merged, theirs: &ours, places: &places, reverse: true, commit: head.as_deref() })? }
                            }
                            Ok(None)
                        }));
                        let why = match took {
                            Ok(Ok(Some((mine, other)))) => {
                                state.writing.remove(&p);
                                diverted_merge = Some((sha.clone(), mine, other));
                                None
                            }
                            Ok(Ok(None)) => { state.strikes.remove(&p); state.missing.remove(&p); out.downloaded.push(p); continue }
                            Ok(Err(Error::NotFound(_))) => Some(Why::Gone),
                            Ok(Err(Error::Local(m))) => Some(Why::Unwritable(m)),
                            Ok(Err(e @ (Error::Other(_) | Error::Offline(_)))) if per_file(&e) && !o.stop.is_some_and(|f| f()) => {
                                let n = state.strikes.entry(p.clone()).or_default();
                                *n += 1;
                                if *n < STRIKES && !state.missing.contains_key(&p) { state.save(dir)?; return Err(e) }
                                let (Error::Other(m) | Error::Offline(m)) = e else { unreachable!() };
                                Some(Why::Failed(m))
                            }
                            Ok(Err(e)) => return Err(e),
                            Err(panic) => Some(Why::Failed(format!("panic: {}", panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default()))),
                        };
                        if let Some(why) = why {
                            let tries = state.missing.get(&p).map_or(0, |m| m.tries) + 1;
                            state.strikes.remove(&p);
                            state.missing.insert(p, Missing { sha, why, tries, at: crate::time::now_ms() });
                            continue;
                        }
                    }
                }
            }
            Act::Take(None) => {
                let scanned_sha = if initial_writing.contains(&p) { scanned_disk.get(&p) } else { ours.get(&p) };
                if let Some(cur) = local_changed_since_scan(&p, scanned_sha) {
                    state.missing.remove(&p);
                    push.insert(p, Some(cur));
                    continue;
                }
                match folder.remove(&p) {
                    Ok(()) => {
                        state.missing.remove(&p);
                        out.downloaded.push(p);
                        continue;
                    }
                    Err(Error::Local(msg)) => {
                        let tries = state.missing.get(&p).map_or(0, |m| m.tries) + 1;
                        state.missing.insert(p, Missing { sha: String::new(), why: Why::Unwritable(msg), tries, at: crate::time::now_ms() });
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            Act::Push => { let bytes = if ours.contains_key(&p) { Some(folder.read(&p)?) } else { None }; push.insert(p, bytes); continue; }
            Act::Merge(sha) => {
                let mine = folder.read(&p)?;
                let other = fetch(&sha, &mut known)?;
                diverted_merge = Some((sha.clone(), mine, other));
            }
        }
        if let Some((sha, mine, other)) = diverted_merge {
            keep_base(dir, o, &p, &sha, &other);
            let is_vault_manifest = p == crate::doc_crypto::FOLDER_MANIFEST_FILE
                || p.ends_with(&format!("/{}", crate::doc_crypto::FOLDER_MANIFEST_FILE));
            let write_or_record = |folder: &dyn Folder, path: &str, bytes: &[u8], state: &mut State, sha: &str| -> Result<bool> {
                match folder.write(path, bytes) {
                    Ok(()) => Ok(true),
                    Err(Error::Local(msg)) => {
                        let tries = state.missing.get(path).map_or(0, |m| m.tries) + 1;
                        state.missing.insert(path.to_string(), Missing { sha: sha.to_string(), why: Why::Unwritable(msg), tries, at: crate::time::now_ms() });
                        Ok(false)
                    }
                    Err(e) => Err(e),
                }
            };
            if is_vault_manifest {
                let copy = free_name(folder, &(o.conflict_copy)(&p), &taken_copies);
                state.held.insert(copy.clone());
                state.save(dir)?;
                if write_or_record(folder, &copy, &other, state, &sha)? {
                    taken_copies.insert(copy.clone());
                    out.conflicts.push((p, copy, 0));
                } else {
                    state.held.remove(&copy);
                }
                continue;
            }
            if let Some(name) = o.both_kept && first && !base.contains_key(&p) && !p.starts_with(".ohmynote/") && !merges_itself(&p) {
                let copy = free_name(folder, &name(&p), &taken_copies);
                if !write_or_record(folder, &copy, &mine, state, &sha)? { continue; }
                if !write_or_record(folder, &p, &other, state, &sha)? { continue; }
                taken_copies.insert(copy.clone());
                push.insert(copy.clone(), Some(mine));
                out.merged.push(p);
                continue;
            }
            if merges_itself(&p) {
                let m = merge_format(&mine, &other);
                if m != mine && !write_or_record(folder, &p, &m, state, &sha)? { continue; }
                if m != other { push.insert(p.clone(), Some(m)); }
                out.merged.push(p);
                continue;
            }
            let b = match base.get(&p) { Some(s) if o.merger.mergeable(&p) => Some(base_blob(dir, remote, s)?), _ => None };
            match o.merger.merge(&p, b.as_deref(), &mine, &other) {
                Merged::Clean(m) => {
                    if m != mine && !write_or_record(folder, &p, &m, state, &sha)? { continue; }
                    if m != other { push.insert(p.clone(), Some(m)); }
                    out.merged.push(p);
                }
                Merged::Conflict { merged: m, theirs: t, regions, places } if let Some(f) = o.other
                    && !crate::doc_crypto::is_encrypted_bytes(&mine)
                    && !crate::doc_crypto::is_encrypted_bytes(&other)
                    && folder.root().is_some_and(|r| crate::objects::recording(r) && crate::objects::recorded(&p))
                    && let Some(side) = later(*maker.get_or_init(|| f(head.as_deref())), times.get(&p).copied().unwrap_or(started), offline, || both_many(&p, b.as_deref(), &mine, &other)) => {
                    let _ = (regions, places);
                    let m = match side {
                        Side::Ours => { if let Some(root) = folder.root() { crate::objects::lost_to_sync(root, &p, &t, &mine) } m }
                        Side::Theirs => {
                            if let Some(root) = folder.root() { crate::objects::before_sync(root, &p, &mine) }
                            match o.merger.merge(&p, b.as_deref(), &other, &mine) { Merged::Clean(x) => x, Merged::Conflict { merged, .. } => merged }
                        }
                    };
                    if m != mine && !write_or_record(folder, &p, &m, state, &sha)? { continue; }
                    if m != other { push.insert(p.clone(), Some(m)); }
                    out.merged.push(p);
                }
                Merged::Conflict { merged: m, theirs: t, regions, places } => {
                    if m != mine && !write_or_record(folder, &p, &m, state, &sha)? { continue; }
                    let copy = match o.record_conflict {
                        Some(record) if !crate::doc_crypto::is_encrypted_bytes(&mine) && !crate::doc_crypto::is_encrypted_bytes(&t) => { record(&Found { path: &p, merged: &m, theirs: &t, places: &places, reverse: false, commit: head.as_deref() })?; kept.push(p.clone()); String::new() }
                        _ => {
                            let copy = free_name(folder, &(o.conflict_copy)(&p), &taken_copies);
                            state.held.insert(copy.clone());
                            state.save(dir)?;
                            folder.write(&copy, &t)?;
                            taken_copies.insert(copy.clone());
                            copy
                        }
                    };
                    if m != other { push.insert(p.clone(), Some(m)); }
                    out.conflicts.push((p, copy, regions));
                }
            }
        }
    }

    settle(state)?;

    for (from, to) in remote_moves {
        push.insert(from, None);
        if folder.exists(&to) { push.insert(to.clone(), Some(folder.read(&to)?)); }
    }

    state.commit = head.clone();
    state.files = remote_files;
    for (p, m) in &state.missing {
        if m.sha.is_empty() {
            if let Some(prev_sha) = base.get(p) {
                state.files.insert(p.clone(), prev_sha.clone());
            }
        } else {
            state.files.remove(p);
        }
    }
    out.missing = state.missing.iter().map(|(p, m)| (p.clone(), m.why.clone())).collect();
    let mut changes = vec![];
    for (p, bytes) in push {
        let size = bytes.as_ref().map_or(0, |b| b.len() as u64);
        if size > o.too_large { out.too_large.push((p, size)); continue }
        if size > o.large { out.large.push((p.clone(), size)) }
        changes.push((p, bytes));
    }
    out.too_large.dedup();
    out.large.dedup();
    if changes.is_empty() || head.is_none() && changes.iter().all(|(p, _)| own_only(p)) { state.sending.clear(); return finish(dir, state) }
    state.sending.retain(|s| s.parent == head);
    state.sending.push(Sending { commit: None, parent: head.clone(), files: changes.iter().map(|(p, b)| (p.clone(), b.as_deref().map(blob_sha))).collect() });
    if state.sending.len() > 8 { state.sending.remove(0); }
    let many = changes.len() > 1;
    for (p, b) in &changes { if let Some(b) = b { if many { keep_base_batched(dir, o, p, &blob_sha(b), b) } else { keep_base(dir, o, p, &blob_sha(b), b) } } }
    state.save(dir)?;
    let paths: Vec<String> = changes.iter().map(|(p, _)| p.clone()).collect();
    let mut message = (o.message)(&paths);
    let kept: Vec<&String> = kept.iter().filter(|k| paths.contains(k)).collect();
    if o.record_conflict.is_some() && !kept.is_empty() {
        message += "\n";
        for k in kept { message += &format!("\n{KEPT_MINE}{k}") }
    }
    let by = folder.root().map(|r| crate::writers::trailer_for(r, &paths)).unwrap_or_default();
    if !by.is_empty() { message = format!("{}\n\n{}", message.trim_end(), by.trim_end()); }
    let sent = match o.on_sent { Some(f) => remote.commit_sent(&state.branch, head.as_deref(), &changes, &message, f), None => remote.commit(&state.branch, head.as_deref(), &changes, &message) };
    let commit = match sent {
        Ok(c) => c,
        Err(e) => {
            if e == Error::Rejected { state.sending.pop(); } else if let Some(s) = state.sending.last_mut() { s.commit = remote.tried(); }
            let _ = state.save(dir);
            return Err(e)
        }
    };
    state.sending.clear();
    for (p, bytes) in changes {
        match bytes {
            Some(b) => {
                let sha = blob_sha(&b);
                if !many { keep_base(dir, o, &p, &sha, &b) }
                let before = state.files.insert(p.clone(), sha.clone());
                if o.record_conflict.is_some() { state.mine.insert(p, (before, sha)); }
            }
            None => { state.files.remove(&p); state.mine.remove(&p); }
        }
    }
    state.commit = Some(commit.clone());
    out.commit = Some(commit);
    if !by.is_empty() && let Some(r) = folder.root() { crate::writers::committed(r, &paths, started); }
    out.uploaded.extend(paths);
    finish(dir, state)
}

fn kept_mine(remote: &dyn SyncRemote, from: Option<&str>, to: Option<&str>) -> HashSet<String> {
    let (Some(from), Some(to)) = (from, to) else { return HashSet::new() };
    remote.messages(from, to).unwrap_or_default().iter()
        .flat_map(|m| m.lines().filter_map(|l| l.strip_prefix(KEPT_MINE)).map(str::to_string).collect::<Vec<_>>())
        .collect()
}

fn finish(dir: &Path, state: &State) -> Result<()> {
    state.save(dir)?;
    let mut wanted: HashSet<&str> = state.files.values().map(String::as_str).collect();
    for (before, pushed) in state.mine.values() { wanted.extend(before.as_deref()); wanted.insert(pushed); }
    if let Ok(rd) = vfs::read_dir(dir.join(BASES)) {
        for e in rd.flatten() {
            if !e.file_name().to_str().is_some_and(|n| wanted.contains(n)) { let _ = vfs::remove_file(e.path()); }
        }
    }
    Ok(())
}

fn moves(base: &BTreeMap<String, Sha>, side: &BTreeMap<String, Sha>) -> BTreeMap<String, String> {
    let mut gone: HashMap<&Sha, Vec<&String>> = HashMap::new();
    let mut new: HashMap<&Sha, Vec<&String>> = HashMap::new();
    for (p, s) in base { if !side.contains_key(p) { gone.entry(s).or_default().push(p) } }
    for (p, s) in side { if !base.contains_key(p) { new.entry(s).or_default().push(p) } }
    gone.iter().filter_map(|(s, from)| match (from.as_slice(), new.get(s)?.as_slice()) { ([f], [t]) => Some(((*f).clone(), (*t).clone())), _ => None }).collect()
}

fn folder_moves(base: &BTreeMap<String, Sha>, side: &BTreeMap<String, Sha>, moved: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for (from, to) in moved {
        let (f, t): (Vec<&str>, Vec<&str>) = (from.split('/').collect(), to.split('/').collect());
        let k = f.iter().rev().zip(t.iter().rev()).take_while(|(a, b)| a == b).count();
        if k == 0 || k >= f.len() || k >= t.len() { continue }
        let (d, d2) = (f[..f.len() - k].join("/"), t[..t.len() - k].join("/"));
        if out.iter().any(|(a, _)| *a == d) { continue }
        let pre = format!("{d}/");
        let whole = base.keys().filter(|p| p.starts_with(&pre)).all(|p| moved.get(p).is_some_and(|q| *q == format!("{d2}/{}", &p[pre.len()..])));
        if whole && !side.keys().any(|p| p.starts_with(&pre)) { out.push((d, d2)) }
    }
    out
}

fn follow_moves(folder: &dyn Folder, base: &mut BTreeMap<String, Sha>, ours: &mut BTreeMap<String, Sha>, theirs: &mut BTreeMap<String, Sha>, out: &mut Outcome) -> Result<Vec<(String, String)>> {
    let (mine, other) = (moves(base, ours), moves(base, theirs));
    let (mine_dirs, other_dirs) = (folder_moves(base, ours, &mine), folder_moves(base, theirs, &other));
    let mut remote = vec![];
    let mut local = vec![];
    for (from, to) in &other {
        if mine.contains_key(from) || ours.contains_key(to) { continue }
        if let Some(l) = ours.get(from) && Some(l) != base.get(from) { local.push((from.clone(), to.clone())) }
    }
    for (d, d2) in &other_dirs {
        let pre = format!("{d}/");
        for p in ours.keys().filter(|p| p.starts_with(&pre) && !base.contains_key(*p) && !theirs.contains_key(*p)) {
            let to = format!("{d2}/{}", &p[pre.len()..]);
            if !ours.contains_key(&to) && !theirs.contains_key(&to) { local.push((p.clone(), to)) }
        }
    }
    for (from, to) in local {
        let Ok(bytes) = folder.read(&from) else { continue };
        if crate::doc_crypto::is_encrypted_bytes(&bytes) {
            continue;
        }
        if folder.root().is_some_and(|r| crate::lock::lock_flag(&r.join(&from))) {
            continue;
        }
        let Some(sha) = ours.remove(&from) else { continue };
        if folder.write(&to, &bytes).is_err() || folder.remove(&from).is_err() {
            ours.insert(from, sha);
            continue;
        }
        ours.insert(to.clone(), sha);
        if let Some(b) = base.remove(&from) { base.insert(to.clone(), b); }
        out.downloaded.extend([from, to]);
    }
    for (from, to) in &mine {
        if theirs.contains_key(to) { continue }
        let at = match other.get(from) { Some(t) if t != to && !ours.contains_key(t) => t.clone(), Some(_) => continue, None => from.clone() };
        let Some(r) = theirs.get(&at) else { continue };
        if at == *from && Some(r) == base.get(from) { continue }
        let r = r.clone();
        theirs.remove(&at);
        theirs.insert(to.clone(), r);
        if let Some(b) = base.remove(from) { base.insert(to.clone(), b); }
        remote.push((at, to.clone()));
    }
    for (d, d2) in &mine_dirs {
        let pre = format!("{d}/");
        let added: Vec<String> = theirs.keys().filter(|p| p.starts_with(&pre) && !base.contains_key(*p) && !ours.contains_key(*p)).cloned().collect();
        for p in added {
            let to = format!("{d2}/{}", &p[pre.len()..]);
            if ours.contains_key(&to) || theirs.contains_key(&to) { continue }
            let r = theirs.remove(&p).expect("listed");
            theirs.insert(to.clone(), r);
            remote.push((p, to));
        }
    }
    Ok(remote)
}

fn scan_timed(folder: &dyn Folder, state: &mut State, times: &mut HashMap<String, u64>) -> Result<BTreeMap<String, Sha>> {
    let files = folder.list()?;
    let present: HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    state.held.retain(|p| present.contains(p.as_str()));
    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut out = BTreeMap::new();
    let mut seen = BTreeMap::new();
    for real in files.iter().filter_map(|f| placeholder(&f.path)) {
        if present.contains(real.as_str()) || !synced(&real) { continue }
        if let Some(sha) = state.files.get(&real) { out.insert(real, sha.clone()); }
    }
    for f in files {
        if !synced(&f.path) || state.held.contains(&f.path) { continue }
        let sha = match state.seen.get(&f.path) {
            Some(s) if f.modified != 0 && s.size == f.size && s.modified == f.modified => s.sha.clone(),
            _ => blob_sha(&folder.read(&f.path)?),
        };
        if f.modified != 0 && now.saturating_sub(f.modified) > 2_000_000_000 {
            seen.insert(f.path.clone(), Seen { size: f.size, modified: f.modified, sha: sha.clone() });
        }
        if f.modified != 0 { times.insert(f.path.clone(), (f.modified / 1_000_000) as u64); }
        out.insert(f.path, sha);
    }
    state.seen = seen;
    Ok(out)
}

fn base_blob(dir: &Path, remote: &dyn SyncRemote, sha: &str) -> Result<Vec<u8>> {
    if let Ok(b) = vfs::read(dir.join(BASES).join(sha)) && blob_sha(&b) == sha { return Ok(b) }
    remote.blob(sha)
}

fn keep_base_batched(dir: &Path, o: &Options, path: &str, sha: &str, bytes: &[u8]) {
    if !o.merger.mergeable(path) { return }
    let d = dir.join(BASES);
    if vfs::create_dir_all(&d).is_ok() && !d.join(sha).fs_is_file() { let _ = crate::store::write_atomic_with(&d.join(sha), bytes, false, crate::store::Flush::Ordered); }
}

fn keep_base(dir: &Path, o: &Options, path: &str, sha: &str, bytes: &[u8]) {
    if !o.merger.mergeable(path) { return }
    let d = dir.join(BASES);
    if vfs::create_dir_all(&d).is_ok() && !d.join(sha).fs_is_file() { let _ = crate::store::write_atomic(&d.join(sha), bytes); }
}

fn free_name(folder: &dyn Folder, name: &str, taken: &HashSet<String>) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !s.ends_with('/') && !e.contains('/') => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let free = |n: &str| !folder.exists(n) && !taken.contains(n);
    if free(name) { return name.to_string() }
    (2..).map(|i| format!("{stem} ({i}){ext}")).find(|n| free(n)).expect("a free name")
}

#[cfg(test)]
mod tests;
