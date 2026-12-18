use super::super::{Error, Result, Sha, blob_sha};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const OBJECT_VERSION: u32 = 1;
pub const CHUNK_THRESHOLD: u64 = 32 * 1024 * 1024;
pub const CHUNK_SIZE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Blob, Tree, Commit, Chunks }

impl Kind {
    pub fn name(self) -> &'static str {
        match self { Kind::Blob => "blob", Kind::Tree => "tree", Kind::Commit => "commit", Kind::Chunks => "chunks" }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s { "blob" => Kind::Blob, "tree" => Kind::Tree, "commit" => Kind::Commit, "chunks" => Kind::Chunks, _ => return None })
    }
}

pub fn object_sha(kind: Kind, bytes: &[u8]) -> Sha {
    let mut h = sha1_smol::Sha1::new();
    h.update(format!("{} {}\0", kind.name(), bytes.len()).as_bytes());
    h.update(bytes);
    h.digest().to_string()
}

pub fn is_sha(s: &str) -> bool { s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind { File, Dir }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    pub kind: ItemKind,
    pub sha: Sha,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunks: Option<Sha>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Sha>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e: Option<u32>,
}

impl Item {
    pub fn file(name: &str, sha: Sha, size: u64, chunks: Option<Sha>) -> Item { Item { name: name.into(), kind: ItemKind::File, sha, size: Some(size), chunks, id: None, e: None } }
    pub fn dir(name: &str, sha: Sha) -> Item { Item { name: name.into(), kind: ItemKind::Dir, sha, size: None, chunks: None, id: None, e: None } }
    pub fn stored(&self) -> (&str, Kind) {
        match (&self.chunks, &self.id, self.kind) {
            (Some(c), _, _) => (c, Kind::Chunks),
            (None, Some(i), ItemKind::File) => (i, Kind::Blob),
            (None, _, ItemKind::File) => (&self.sha, Kind::Blob),
            (None, _, ItemKind::Dir) => (&self.sha, Kind::Tree),
        }
    }
}

pub fn encode_tree(items: &[Item]) -> Vec<u8> {
    let mut v: Vec<&Item> = items.iter().collect();
    v.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    serde_json::to_vec(&v).expect("a tree encodes")
}

pub fn valid_name(n: &str) -> bool { !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\0']) }

pub fn decode_tree(bytes: &[u8]) -> Result<Vec<Item>> {
    let items: Vec<Item> = serde_json::from_slice(bytes).map_err(|e| Error::Other(format!("bad tree: {e}")))?;
    let mut last: Option<&str> = None;
    for it in &items {
        let ok = valid_name(&it.name) && is_sha(&it.sha) && it.chunks.as_deref().is_none_or(is_sha) && it.id.as_deref().is_none_or(is_sha)
            && (it.kind == ItemKind::File || it.id.is_none())
            && (it.kind == ItemKind::File) == it.size.is_some() && (it.kind == ItemKind::File || it.chunks.is_none())
            && last.is_none_or(|l| l.as_bytes() < it.name.as_bytes());
        if !ok { return Err(Error::Other(format!("bad tree item {:?}", it.name))) }
        last = Some(&it.name);
    }
    Ok(items)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub v: u32,
    pub tree: Sha,
    pub parent: Option<Sha>,
    pub device: String,
    pub device_name: String,
    pub time: u64,
    pub message: String,
    pub enc: String,
    pub format: u32,
    pub app: String,
}

impl Commit {
    pub fn encode(&self) -> Vec<u8> { serde_json::to_vec(self).expect("a commit encodes") }
    pub fn decode(bytes: &[u8]) -> Result<Commit> {
        let c: Commit = serde_json::from_slice(bytes).map_err(|e| Error::Other(format!("bad commit: {e}")))?;
        if !is_sha(&c.tree) || c.parent.as_deref().is_some_and(|p| !is_sha(p)) { return Err(Error::Other("bad commit ids".into())) }
        Ok(c)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunks {
    pub size: u64,
    pub sha: Sha,
    pub chunks: Vec<Sha>,
}

impl Chunks {
    pub fn encode(&self) -> Vec<u8> { serde_json::to_vec(self).expect("a chunk list encodes") }
    pub fn decode(bytes: &[u8]) -> Result<Chunks> {
        let c: Chunks = serde_json::from_slice(bytes).map_err(|e| Error::Other(format!("bad chunk list: {e}")))?;
        if !is_sha(&c.sha) || !c.chunks.iter().all(|s| is_sha(s)) { return Err(Error::Other("bad chunk list ids".into())) }
        Ok(c)
    }
}

#[derive(Clone, Default)]
pub enum Codec {
    #[default]
    Plain,
    Sealed(std::sync::Arc<crate::remote::cloud::e2ee::vault::Vault>),
}

pub const ENCRYPTED: &str = "this folder is end-to-end encrypted";

impl Codec {
    pub fn sealed(&self) -> bool { matches!(self, Codec::Sealed(_)) }
    pub fn epoch(&self) -> Option<u32> { match self { Codec::Plain => None, Codec::Sealed(v) => Some(v.current) } }

    pub fn seal<'a>(&self, kind: Kind, plain: std::borrow::Cow<'a, [u8]>, refs: &[Sha]) -> (Sha, std::borrow::Cow<'a, [u8]>) {
        match self {
            Codec::Plain => (object_sha(kind, &plain), plain),
            Codec::Sealed(v) => { let (id, env) = v.now().seal_object(kind, &plain, refs); (id, env.into()) }
        }
    }

    pub fn open(&self, id: &str, kind: Kind, stored: Vec<u8>) -> Result<Vec<u8>> {
        match self {
            Codec::Plain if object_sha(kind, &stored) == id => Ok(stored),
            Codec::Plain if stored.starts_with(crate::remote::cloud::e2ee::keys::MAGIC) => Err(Error::Other(ENCRYPTED.into())),
            Codec::Plain => Err(Error::Other(format!("object {id} came back different"))),
            Codec::Sealed(v) => {
                let o = v.open(id, &stored).map_err(|e| Error::Other(format!("object {id}: {e}")))?;
                if o.kind != kind { return Err(Error::Other(format!("object {id} is a {}, not a {}", o.kind.name(), kind.name()))) }
                Ok(o.plain.to_vec())
            }
        }
    }

    pub fn chunk_threshold(&self) -> u64 { if self.sealed() { crate::remote::cloud::e2ee::keys::CHUNK as u64 } else { CHUNK_THRESHOLD } }
    pub fn chunk_size(&self) -> u64 { if self.sealed() { crate::remote::cloud::e2ee::keys::CHUNK as u64 } else { CHUNK_SIZE } }
}

pub fn file_objects_in<'a>(codec: &Codec, name: &str, bytes: &'a [u8]) -> (Item, Vec<(Sha, Kind, std::borrow::Cow<'a, [u8]>)>) {
    if !codec.sealed() { return file_objects(name, bytes) }
    let sha = blob_sha(bytes);
    let e = codec.epoch();
    if (bytes.len() as u64) <= codec.chunk_threshold() {
        let (id, env) = codec.seal(Kind::Blob, bytes.into(), &[]);
        let item = Item { id: Some(id.clone()), e, ..Item::file(name, sha, bytes.len() as u64, None) };
        return (item, vec![(id, Kind::Blob, env)]);
    }
    let mut out = vec![];
    let mut list = Chunks { size: bytes.len() as u64, sha: sha.clone(), chunks: vec![] };
    for part in bytes.chunks(codec.chunk_size() as usize) {
        let (id, env) = codec.seal(Kind::Blob, part.into(), &[]);
        list.chunks.push(id.clone());
        out.push((id, Kind::Blob, env));
    }
    let (ls, env) = codec.seal(Kind::Chunks, list.encode().into(), &list.chunks);
    out.push((ls.clone(), Kind::Chunks, env));
    (Item { e, ..Item::file(name, sha, bytes.len() as u64, Some(ls)) }, out)
}

pub fn file_objects<'a>(name: &str, bytes: &'a [u8]) -> (Item, Vec<(Sha, Kind, std::borrow::Cow<'a, [u8]>)>) {
    let sha = blob_sha(bytes);
    if (bytes.len() as u64) <= CHUNK_THRESHOLD {
        return (Item::file(name, sha.clone(), bytes.len() as u64, None), vec![(sha, Kind::Blob, bytes.into())]);
    }
    let mut out = vec![];
    let mut list = Chunks { size: bytes.len() as u64, sha: sha.clone(), chunks: vec![] };
    for part in bytes.chunks(CHUNK_SIZE as usize) {
        let s = blob_sha(part);
        list.chunks.push(s.clone());
        out.push((s, Kind::Blob, part.into()));
    }
    let enc = list.encode();
    let ls = object_sha(Kind::Chunks, &enc);
    out.push((ls.clone(), Kind::Chunks, enc.into()));
    (Item::file(name, sha, bytes.len() as u64, Some(ls)), out)
}

pub type FetchTree<'a> = dyn Fn(&str) -> Result<Vec<Item>> + 'a;

#[derive(Default)]
pub struct Node { items: BTreeMap<String, Slot> }

enum Slot { File(Item), Dir(Item), Open(Node) }

impl Node {
    pub fn open(sha: Option<&str>, fetch: &FetchTree) -> Result<Node> {
        let mut n = Node::default();
        if let Some(s) = sha {
            for it in fetch(s)? {
                let slot = match it.kind { ItemKind::File => Slot::File(it.clone()), ItemKind::Dir => Slot::Dir(it.clone()) };
                n.items.insert(it.name, slot);
            }
        }
        Ok(n)
    }

    pub fn set(&mut self, path: &str, item: Option<Item>, fetch: &FetchTree) -> Result<()> {
        match path.split_once('/') {
            None => match item {
                Some(mut it) => { it.name = path.into(); self.items.insert(path.into(), Slot::File(it)); }
                None => { self.items.remove(path); }
            },
            Some((head, rest)) => {
                let mut sub = match self.items.remove(head) {
                    Some(Slot::Open(n)) => n,
                    Some(Slot::Dir(d)) => Node::open(Some(&d.sha), fetch)?,
                    Some(Slot::File(f)) if item.is_none() => { self.items.insert(head.into(), Slot::File(f)); return Ok(()) }
                    None if item.is_none() => return Ok(()),
                    Some(Slot::File(_)) | None => Node::default(),
                };
                sub.set(rest, item, fetch)?;
                if !sub.items.is_empty() { self.items.insert(head.into(), Slot::Open(sub)); }
            }
        }
        Ok(())
    }

    pub fn write(&self, out: &mut Vec<(Sha, Vec<u8>)>) -> Sha { self.write_in(&Codec::Plain, out) }

    pub fn write_in(&self, codec: &Codec, out: &mut Vec<(Sha, Vec<u8>)>) -> Sha {
        let items: Vec<Item> = self.items.iter().map(|(name, slot)| match slot {
            Slot::File(it) => it.clone(),
            Slot::Dir(d) => Item { name: name.clone(), ..d.clone() },
            Slot::Open(n) => Item { e: codec.epoch(), ..Item::dir(name, n.write_in(codec, out)) },
        }).collect();
        let bytes = encode_tree(&items);
        let refs = items.iter().map(|i| i.stored().0.to_string()).collect::<Vec<_>>();
        let (sha, stored) = codec.seal(Kind::Tree, bytes.into(), &refs);
        out.push((sha.clone(), stored.into_owned()));
        sha
    }
}

pub fn walk(sha: &str, prefix: &str, fetch: &FetchTree, out: &mut Vec<(String, Item)>) -> Result<()> {
    for it in fetch(sha)? {
        let path = join(prefix, &it.name);
        match it.kind {
            ItemKind::File => out.push((path, it)),
            ItemKind::Dir => walk(&it.sha, &path, fetch, out)?,
        }
    }
    Ok(())
}

pub fn diff(a: Option<&str>, b: Option<&str>, prefix: &str, fetch: &FetchTree, out: &mut Vec<(String, Option<Item>, Option<Item>)>) -> Result<()> {
    if a == b { return Ok(()) }
    let load = |s: Option<&str>| -> Result<BTreeMap<String, Item>> {
        Ok(match s { Some(s) => fetch(s)?.into_iter().map(|i| (i.name.clone(), i)).collect(), None => BTreeMap::new() })
    };
    let (la, lb) = (load(a)?, load(b)?);
    let names: std::collections::BTreeSet<&String> = la.keys().chain(lb.keys()).collect();
    for name in names {
        let (x, y) = (la.get(name), lb.get(name));
        if x.map(|i| (&i.sha, i.kind)) == y.map(|i| (&i.sha, i.kind)) { continue }
        let path = join(prefix, name);
        let dir = |i: Option<&Item>| i.filter(|i| i.kind == ItemKind::Dir).map(|i| i.sha.clone());
        let file = |i: Option<&Item>| i.filter(|i| i.kind == ItemKind::File).cloned();
        diff(dir(x).as_deref(), dir(y).as_deref(), &path, fetch, out)?;
        let (fx, fy) = (file(x), file(y));
        if fx.is_some() || fy.is_some() { out.push((path, fx, fy)) }
    }
    Ok(())
}

fn join(prefix: &str, name: &str) -> String { if prefix.is_empty() { name.into() } else { format!("{prefix}/{name}") } }

pub fn introduced(new_tree: &str, old_tree: Option<&str>, fetch: &FetchTree, out: &mut Vec<(Sha, Kind)>) -> Result<()> {
    if Some(new_tree) == old_tree { return Ok(()) }
    out.push((new_tree.into(), Kind::Tree));
    let old: BTreeMap<String, Item> = match old_tree { Some(s) => fetch(s)?.into_iter().map(|i| (i.name.clone(), i)).collect(), None => BTreeMap::new() };
    for it in fetch(new_tree)? {
        let before = old.get(&it.name);
        if before == Some(&it) { continue }
        match it.kind {
            ItemKind::Dir => introduced(&it.sha, before.filter(|b| b.kind == ItemKind::Dir).map(|b| b.sha.as_str()), fetch, out)?,
            ItemKind::File => { let (s, k) = it.stored(); out.push((s.into(), k)) }
        }
    }
    Ok(())
}
