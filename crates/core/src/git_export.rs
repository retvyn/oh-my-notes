use anyhow::{Context, Result, bail};
use gix::ObjectId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub time_ms: u64,
    pub author: String,
    pub device: String,
    pub device_name: String,
    pub message: String,
}

pub trait Source {
    fn commits(&self) -> Result<Vec<Commit>>;
    fn files(&self, commit: &str) -> Result<BTreeMap<String, String>>;
    fn blobs(&self, shas: &[String]) -> Result<HashMap<String, Vec<u8>>>;
}

pub struct Options {
    pub branch: String,
    pub checkout: bool,
    pub max_file: Option<u64>,
}

impl Default for Options {
    fn default() -> Self { Options { branch: "main".into(), checkout: true, max_file: None } }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub added: usize,
    pub incomplete: Vec<String>,
    pub too_big: Vec<(String, u64)>,
    pub head: Option<String>,
    pub kept: Vec<String>,
}

pub const TRAILER: &str = "Oh-My-Note-Commit: ";

#[derive(Debug)]
pub struct OtherHistory { pub last: String }
impl std::fmt::Display for OtherHistory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "目标是另一段历史导出的（这段历史里没有 {}）", &self.last[..12.min(self.last.len())]) }
}
impl std::error::Error for OtherHistory {}

pub fn source_of(message: &str) -> Option<&str> { message.lines().rev().find_map(|l| l.strip_prefix(TRAILER)).map(str::trim) }

pub fn export(src: &dyn Source, dest: &Path, o: &Options) -> Result<Outcome> {
    let branch = format!("refs/heads/{}", o.branch);
    let mut repo = open_or_init(dest, o.checkout, &branch)?;
    repo.committer_or_set_fallback("Oh My Notes", "export@ohmynotes.example").context("Git 仓库没有提交者")?;
    let tip = repo.find_reference(branch.as_str()).ok().and_then(|r| r.into_fully_peeled_id().ok()).map(|i| i.detach());
    let commits = src.commits()?;
    let start = match tip {
        None => 0,
        Some(t) => {
            let c = repo.find_commit(t)?;
            let msg = c.message_raw_sloppy().to_string();
            let Some(last) = source_of(&msg) else { bail!("{} 的 {} 分支不是 Oh My Notes 导出的", dest.display(), o.branch) };
            match commits.iter().position(|c| c.id == last) {
                Some(i) => i + 1,
                None => return Err(OtherHistory { last: last.to_string() }.into()),
            }
        }
    };
    let mut out = Outcome { head: tip.map(|t| t.to_string()), ..Outcome::default() };
    let before = match tip { Some(t) => flatten(&repo, repo.find_commit(t)?.tree_id()?.detach())?, None => BTreeMap::new() };
    let mut parent = tip;
    let mut last_files = before.clone();
    for c in &commits[start..] {
        let files = src.files(&c.id)?;
        let mut blobs: BTreeMap<String, ObjectId> = BTreeMap::new();
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        let mut want = vec![];
        for (p, sha) in &files {
            if let Some(d) = p.strip_suffix('/') { dirs.insert(d.to_string()); continue }
            let id = ObjectId::from_hex(sha.as_bytes()).with_context(|| format!("{p}: 坏的 blob id {sha}"))?;
            if !repo.has_object(id) { want.push(sha.clone()) }
            blobs.insert(p.clone(), id);
        }
        want.sort();
        want.dedup();
        let got = if want.is_empty() { HashMap::new() } else { src.blobs(&want)? };
        if want.iter().any(|s| !got.contains_key(s)) { out.incomplete.push(c.id.clone()); continue }
        for s in &want {
            let id = repo.write_blob(&got[s])?.detach();
            if id.to_hex() != s.as_str() { bail!("blob {s} 的内容对不上（算出 {id}）") }
        }
        if let Some(max) = o.max_file {
            out.too_big.clear();
            blobs.retain(|p, id| {
                let size = repo.find_header(*id).map(|h| h.size()).unwrap_or(0);
                if size > max { out.too_big.push((p.clone(), size)); false } else { true }
            });
        }
        for d in &dirs {
            let prefix = format!("{d}/");
            if !blobs.keys().any(|p| p.starts_with(&prefix)) { blobs.insert(format!("{d}/.gitkeep"), repo.write_blob(b"")?.detach()); }
        }
        let tree = write_tree(&repo, &blobs)?;
        let who = if c.author.is_empty() { c.device_name.clone() } else { c.author.clone() };
        let device = if c.device_name.is_empty() { "Oh My Notes".to_string() } else { c.device_name.clone() };
        let mail = format!("{}@devices.ohmynotes.example", if c.device.is_empty() { "unknown" } else { c.device.as_str() });
        let time = gix::date::Time { seconds: (c.time_ms / 1000) as i64, offset: 0 };
        let body = c.message.trim_end();
        let message = format!("{}\n\n{TRAILER}{}\n", if body.is_empty() { "Oh My Notes" } else { body }, c.id);
        let commit = gix::objs::Commit {
            tree,
            parents: parent.into_iter().collect(),
            author: gix::actor::Signature { name: who.into(), email: mail.clone().into(), time },
            committer: gix::actor::Signature { name: device.into(), email: mail.into(), time },
            encoding: None,
            message: message.into(),
            extra_headers: vec![],
        };
        let id = repo.write_object(&commit)?.detach();
        parent = Some(id);
        last_files = blobs;
        out.added += 1;
    }
    if let Some(p) = parent && Some(p) != tip {
        let previous = match tip { Some(t) => gix::refs::transaction::PreviousValue::MustExistAndMatch(gix::refs::Target::Object(t)), None => gix::refs::transaction::PreviousValue::MustNotExist };
        repo.reference(branch.as_str(), p, previous, "omn export --git")?;
        out.head = Some(p.to_string());
        if o.checkout { out.kept = check_out(&repo, dest, &before, &last_files, p)?; }
    }
    Ok(out)
}

fn open_or_init(dest: &Path, worktree: bool, branch: &str) -> Result<gix::Repository> {
    let dot = if worktree { dest.join(".git") } else { dest.to_path_buf() };
    if dot.join("HEAD").exists() { return gix::open(&dot).with_context(|| format!("打开 {} 失败", dot.display())) }
    if let Ok(mut rd) = std::fs::read_dir(dest) && rd.next().is_some() { bail!("{} 不是空文件夹", dest.display()) }
    std::fs::create_dir_all(dest)?;
    let repo = if worktree { gix::init(dest) } else { gix::init_bare(dest) }.with_context(|| format!("建 Git 仓库 {} 失败", dest.display()))?;
    std::fs::write(repo.path().join("HEAD"), format!("ref: {branch}\n"))?;
    gix::open(repo.path()).context("重新打开 Git 仓库失败")
}

pub fn write_tree(repo: &gix::Repository, files: &BTreeMap<String, ObjectId>) -> Result<ObjectId> {
    let mut here = gix::objs::Tree::empty();
    let mut sub: BTreeMap<&str, BTreeMap<String, ObjectId>> = BTreeMap::new();
    for (p, id) in files {
        match p.split_once('/') {
            Some((d, rest)) => { sub.entry(d).or_default().insert(rest.to_string(), *id); }
            None => here.entries.push(gix::objs::tree::Entry { mode: gix::objs::tree::EntryKind::Blob.into(), filename: p.as_str().into(), oid: *id }),
        }
    }
    for (d, f) in sub { let id = write_tree(repo, &f)?; here.entries.push(gix::objs::tree::Entry { mode: gix::objs::tree::EntryKind::Tree.into(), filename: d.into(), oid: id }) }
    here.entries.sort();
    Ok(repo.write_object(&here)?.detach())
}

fn flatten(repo: &gix::Repository, t: ObjectId) -> Result<BTreeMap<String, ObjectId>> {
    fn go(repo: &gix::Repository, t: ObjectId, rel: &str, out: &mut BTreeMap<String, ObjectId>) -> Result<()> {
        let tree = repo.find_tree(t)?;
        for e in tree.decode()?.entries.iter() {
            let path = if rel.is_empty() { e.filename.to_string() } else { format!("{rel}/{}", e.filename) };
            if e.mode.is_tree() { go(repo, e.oid.to_owned(), &path, out)? } else if e.mode.is_blob() { out.insert(path, e.oid.to_owned()); }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    go(repo, t, "", &mut out)?;
    Ok(out)
}

fn check_out(repo: &gix::Repository, dest: &Path, old: &BTreeMap<String, ObjectId>, new: &BTreeMap<String, ObjectId>, commit: ObjectId) -> Result<Vec<String>> {
    let mut kept = vec![];
    let paths: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for p in paths {
        let (a, b) = (old.get(p), new.get(p));
        if a == b { continue }
        let file = dest.join(p);
        let disk = std::fs::read(&file).ok().and_then(|bytes| ObjectId::from_hex(crate::sync_base::blob_sha(&bytes).as_bytes()).ok());
        if disk.as_ref() != a && disk.as_ref() != b { kept.push(p.clone()); continue }
        match b {
            Some(id) => {
                if let Some(d) = file.parent() { std::fs::create_dir_all(d)?; }
                std::fs::write(&file, &repo.find_object(*id)?.data)?;
            }
            None => { let _ = std::fs::remove_file(&file); }
        }
    }
    let tree = repo.find_commit(commit)?.tree_id()?.detach();
    let mut index = repo.index_from_tree(&tree)?;
    index.write(Default::default(), Default::default())?;
    Ok(kept)
}

#[cfg(test)]
pub(crate) mod tests;
