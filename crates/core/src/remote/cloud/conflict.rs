use super::super::{Error, Result};
use crate::merge::Conflict as Place;
use crate::merge_file::{self, Kind};
use crate::model::{Block, Document};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub path: String,
    #[serde(with = "b64")]
    pub theirs: Vec<u8>,
    pub theirs_device: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub theirs_device_id: String,
    pub regions: Vec<Region>,
    pub time: u64,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unkept: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    pub parent: Vec<usize>,
    pub start: usize,
    pub len: usize,
    pub ours: String,
    pub theirs: String,
    #[serde(default)]
    pub head: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick { Mine, Theirs, Both }

fn fragment(blocks: &[Block]) -> String {
    crate::docxml::serialize(&Document { title: Default::default(), icon: None, cover: None, blocks: blocks.to_vec(), props: None, comments: vec![] })
}

pub fn from_found(path: &str, merged: &[u8], theirs: &[u8], places: &[Place], device: &str, time: u64) -> Conflict {
    let doc = merge_file::parse_doc(merged, Kind::of_name(path));
    let regions = places.iter().filter_map(|p| match p {
        Place::Blocks { parent, start, len, theirs } => {
            let list = siblings(doc.as_ref()?, parent)?;
            let ours = list.get(*start..*start + *len)?;
            Some(Region { parent: parent.clone(), start: *start, len: *len, ours: fragment(ours), theirs: fragment(theirs), head: false })
        }
        _ => Some(Region { parent: vec![], start: 0, len: 0, ours: String::new(), theirs: String::new(), head: true }),
    }).collect();
    Conflict { path: path.into(), theirs: theirs.to_vec(), theirs_device: device.into(), theirs_device_id: String::new(), regions, time, reverse: false, outside: false, unkept: false }
}

fn siblings<'a>(doc: &'a Document, parent: &[usize]) -> Option<&'a Vec<Block>> {
    let mut list = &doc.blocks;
    for &i in parent { list = &list.get(i)?.children }
    Some(list)
}

fn siblings_mut<'a>(doc: &'a mut Document, parent: &[usize]) -> Option<&'a mut Vec<Block>> {
    let mut list = &mut doc.blocks;
    for &i in parent { list = &mut list.get_mut(i)?.children }
    Some(list)
}

fn blocks_of(xml: &str) -> Vec<Block> { if xml.is_empty() { vec![] } else { crate::docxml::parse(xml).map(|d| d.blocks).unwrap_or_default() } }

pub fn apply(current: &[u8], c: &Conflict, pick: Pick) -> Option<Vec<u8>> {
    if pick == Pick::Mine { return None }
    if crate::doc_crypto::is_encrypted_bytes(current) || crate::doc_crypto::is_encrypted_bytes(&c.theirs) {
        return (pick == Pick::Theirs && crate::doc_crypto::is_encrypted_bytes(&c.theirs)).then(|| c.theirs.clone());
    }
    let kind = Kind::of_name(&c.path);
    let whole = c.regions.is_empty() || c.regions.iter().all(|r| r.head);
    if whole && pick == Pick::Theirs { return Some(c.theirs.clone()) }
    let mut doc = merge_file::parse_doc(current, kind)?;
    if whole {
        doc.blocks.extend(merge_file::parse_doc(&c.theirs, kind)?.blocks);
    } else {
        let mut regions: Vec<&Region> = c.regions.iter().filter(|r| !r.head).collect();
        regions.sort_by(|a, b| [&b.parent[..], &[b.start]].concat().cmp(&[&a.parent[..], &[a.start]].concat()));
        let mut changed = false;
        for r in regions {
            let Some(list) = siblings_mut(&mut doc, &r.parent) else { continue };
            let key = |bs: &[Block]| fragment(bs);
            let at = if list.get(r.start..r.start + r.len).is_some_and(|bs| key(bs) == r.ours) { Some(r.start) }
                else if r.len == 0 { Some(r.start.min(list.len())) }
                else { (0..=list.len().saturating_sub(r.len)).filter(|&i| key(&list[i..i + r.len]) == r.ours).min_by_key(|&i| i.abs_diff(r.start)) };
            let theirs = blocks_of(&r.theirs);
            let Some(at) = at else { if theirs.is_empty() { continue } let at = r.start.min(list.len()); list.splice(at..at, theirs); changed = true; continue };
            match pick {
                Pick::Theirs => { list.splice(at..at + r.len, theirs); }
                _ => { let end = at + r.len; list.splice(end..end, theirs); }
            }
            changed = true;
        }
        if !changed { return None }
    }
    Some(merge_file::write_doc(&doc, std::str::from_utf8(current).unwrap_or(""), kind).into_bytes())
}

pub fn settled(c: &Conflict, current: &[u8]) -> bool {
    if !c.reverse { return false }
    let regions: Vec<&Region> = c.regions.iter().filter(|r| !r.head).collect();
    if regions.is_empty() { return current == c.theirs.as_slice() }
    let Some(doc) = merge_file::parse_doc(current, Kind::of_name(&c.path)) else { return false };
    fn holds(list: &[Block], run: &str, n: usize) -> bool {
        (n <= list.len() && (0..=list.len() - n).any(|i| fragment(&list[i..i + n]) == run)) || list.iter().any(|b| holds(&b.children, run, n))
    }
    regions.iter().all(|r| {
        let lost = blocks_of(&r.theirs);
        !lost.is_empty() && holds(&doc.blocks, &fragment(&lost), lost.len())
    })
}

pub fn dir(app_data: &Path, root_key: &str) -> PathBuf { app_data.join("roots").join(root_key).join("conflicts") }

fn path_id(path: &str) -> String { let mut h = sha1_smol::Sha1::new(); h.update(path.as_bytes()); h.digest().to_string()[..16].to_string() }

fn record_id(c: &Conflict) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update((c.path.len() as u64).to_le_bytes());
    h.update(c.path.as_bytes());
    h.update((c.theirs_device_id.len() as u64).to_le_bytes());
    h.update(c.theirs_device_id.as_bytes());
    h.update([u8::from(c.reverse), u8::from(c.outside), u8::from(c.unkept)]);
    h.update((c.regions.len() as u64).to_le_bytes());
    for r in &c.regions {
        h.update((r.parent.len() as u64).to_le_bytes());
        for &idx in &r.parent { h.update((idx as u64).to_le_bytes()); }
        h.update((r.start as u64).to_le_bytes());
        h.update((r.len as u64).to_le_bytes());
        h.update((r.ours.len() as u64).to_le_bytes());
        h.update(r.ours.as_bytes());
        h.update((r.theirs.len() as u64).to_le_bytes());
        h.update(r.theirs.as_bytes());
        h.update([u8::from(r.head)]);
    }
    h.update((c.theirs.len() as u64).to_le_bytes());
    h.update(&c.theirs);
    let digest = h.finalize();
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] { use std::fmt::Write; let _ = write!(hex, "{b:02x}"); }
    hex
}

pub fn save(app_data: &Path, root_key: &str, c: &Conflict) -> Result<PathBuf> {
    let d = dir(app_data, root_key).join(path_id(&c.path));
    crate::vfs::create_dir_all(&d).map_err(|e| Error::Local(format!("{}: {e}", d.display())))?;
    let p = d.join(format!("{}.json", record_id(c)));
    let bytes = serde_json::to_vec_pretty(c).map_err(|e| Error::Local(e.to_string()))?;
    crate::store::write_atomic(&p, &bytes).map_err(|e| Error::Local(format!("{}: {e}", p.display())))?;
    Ok(p)
}

fn own_ids(app_data: &Path) -> Vec<String> {
    #[derive(Deserialize)]
    struct Config { #[serde(default, alias = "id")] device_id: String }
    let read = |p: PathBuf| serde_json::from_slice::<Config>(&crate::vfs::read(p).ok()?).ok();
    crate::vfs::read_dir(app_data.join("cloud")).into_iter().flatten().flatten().filter_map(|e| read(e.path().join("config.json")))
        .chain(read(app_data.join("device.json")))
        .map(|c| c.device_id).filter(|id| !id.is_empty()).collect()
}

fn moot(c: &Conflict, own: &[String]) -> bool {
    let own_meta = |id: &String| c.path.strip_prefix(".ohmynote/meta/").and_then(|r| r.strip_prefix(id.as_str())).is_some_and(|r| r.starts_with('/') || r == ".json")
        || c.path.strip_prefix(".ohmynote/comments/").and_then(|r| r.strip_prefix(id.as_str())).is_some_and(|r| r.starts_with('/'));
    crate::remote::engine::merges_itself(&c.path) || own.contains(&c.theirs_device_id) || own.iter().any(own_meta)
        || (!c.outside && !c.unkept && same_computer(&c.theirs_device, &crate::store::device().label(), cfg!(target_family = "wasm")))
}

pub fn same_computer(theirs: &str, ours: &str, browser: bool) -> bool { !browser && !theirs.is_empty() && theirs == ours }

fn read_dir_records(d: &Path, own: &[String]) -> Vec<(PathBuf, Conflict)> {
    crate::vfs::read_dir(d).into_iter().flatten().flatten()
        .filter_map(|e| { let p = e.path(); let c: Conflict = serde_json::from_slice(&crate::vfs::read(&p).ok()?).ok()?; Some((p, c)) })
        .filter(|(p, c)| !moot(c, own) || resolve(p).is_err())
        .collect()
}

pub fn load(app_data: &Path, root_key: &str, path: &str) -> Vec<(PathBuf, Conflict)> {
    let mut out = read_dir_records(&dir(app_data, root_key).join(path_id(path)), &own_ids(app_data));
    out.retain(|(_, c)| c.path == path);
    out.sort_by_key(|(_, c)| c.time);
    out
}

pub fn all(app_data: &Path, root_key: &str) -> Vec<(PathBuf, Conflict)> {
    let own = own_ids(app_data);
    let mut out: Vec<_> = crate::vfs::read_dir(dir(app_data, root_key)).into_iter().flatten().flatten().flat_map(|e| read_dir_records(&e.path(), &own)).collect();
    out.sort_by_key(|(_, c)| c.time);
    out
}

pub fn count(app_data: &Path, root_key: &str) -> usize { all(app_data, root_key).len() }

pub fn rename(app_data: &Path, root_key: &str, from: &str, to: &str) -> Result<()> {
    for (f, mut c) in load(app_data, root_key, from) { c.path = to.into(); save(app_data, root_key, &c)?; resolve(&f)? }
    Ok(())
}

pub fn resolve(file: &Path) -> Result<()> {
    match crate::vfs::remove_file(file) {
        Ok(()) => { if let Some(d) = file.parent() { let _ = crate::vfs::remove_dir(d); } Ok(()) }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::Local(format!("{}: {e}", file.display()))),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub record: PathBuf,
    pub path: String,
    pub device: String,
    pub time: u64,
    pub places: usize,
    pub reverse: bool,
    pub outside: bool,
    pub gone: bool,
}

pub fn pending(app_data: &Path, root_key: &str, root: &Path) -> Vec<Pending> {
    use crate::remote::engine::{Dir, Folder};
    let folder = Dir(root.to_path_buf());
    let mut files: Option<Vec<String>> = None;
    all(app_data, root_key).into_iter().map(|(mut record, c)| {
        let mut path = c.path.clone();
        let mut gone = !folder.exists(&path);
        if gone {
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            let files = files.get_or_insert_with(|| folder.list().map(|l| l.into_iter().map(|f| f.path).collect()).unwrap_or_default());
            let same: Vec<&String> = files.iter().filter(|f| !f.starts_with(".ohmynote/") && f.rsplit('/').next() == Some(name.as_str())).collect();
            if let [to] = same[..] {
                let moved = Conflict { path: to.clone(), ..c.clone() };
                if let Ok(p) = save(app_data, root_key, &moved) { let _ = resolve(&record); record = p; path = to.clone(); gone = false; }
            }
        }
        Pending { record, path, device: c.theirs_device.clone(), time: c.time, places: c.regions.len().max(1), reverse: c.reverse, outside: c.outside, gone }
    }).collect()
}

pub fn settle(root: &Path, record: &Path, pick: Pick) -> Result<()> {
    use crate::remote::engine::{Dir, Folder};
    let bytes = crate::vfs::read(record).map_err(|e| Error::Local(format!("{}: {e}", record.display())))?;
    let c: Conflict = serde_json::from_slice(&bytes).map_err(|e| Error::Local(format!("{}: {e}", record.display())))?;
    let folder = Dir(root.to_path_buf());
    if !folder.exists(&c.path) {
        if pick != Pick::Mine { folder.write(&c.path, &c.theirs)? }
    } else {
        let current = folder.read(&c.path)?;
        if let Some(b) = apply(&current, &c, pick) { folder.write(&c.path, &b)? }
    }
    resolve(record)
}

mod b64 {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(b)) }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_is_idempotent_across_retry_timestamps() {
        let dir = crate::vfs::TestDir::new("omn-conflict-idemp");
        let mut c = Conflict {
            path: "notes/a.md".into(),
            theirs: b"remote version".to_vec(),
            theirs_device: "iPad".into(),
            theirs_device_id: "dev-2".into(),
            regions: vec![],
            time: 100,
            reverse: false,
            outside: false,
            unkept: false,
        };
        let p1 = save(&dir, "rk", &c).unwrap();
        c.time = 200;
        let p2 = save(&dir, "rk", &c).unwrap();
        assert_eq!(p1, p2);
        assert_eq!(count(&dir, "rk"), 1);
        let loaded = load(&dir, "rk", "notes/a.md");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].1.time, 200);
        let _ = crate::vfs::remove_dir_all(&dir);
    }
}
