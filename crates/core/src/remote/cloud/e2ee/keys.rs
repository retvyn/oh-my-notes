use super::super::object::Kind;
use super::{Error, Result, Secret, fail, hex, hkdf, open, seal};
use hmac::{Hmac, Mac};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 4] = b"QX1\0";
pub const ENC: &str = "x1";
pub const ID_BYTES: usize = 20;
pub const CHUNK: usize = 1024 * 1024;

fn kind_byte(k: Kind) -> u8 { match k { Kind::Blob => 1, Kind::Tree => 2, Kind::Commit => 3, Kind::Chunks => 4 } }
fn byte_kind(b: u8) -> Option<Kind> { Some(match b { 1 => Kind::Blob, 2 => Kind::Tree, 3 => Kind::Commit, 4 => Kind::Chunks, _ => return None }) }

pub struct LibraryKey {
    library: String,
    pub epoch: u32,
    id: Secret,
    object: Secret,
    node: Secret,
    meta: Secret,
    history: Secret,
}

impl LibraryKey {
    pub fn derive(key: &[u8; 32], library: &str, epoch: u32) -> LibraryKey {
        let sub = |what: &str| hkdf::<32>(key, library.as_bytes(), format!("ohmynote/e2ee/1/{what}/{epoch}").as_bytes());
        LibraryKey { library: library.into(), epoch, id: sub("id"), object: sub("object"), node: sub("node"), meta: sub("meta"), history: sub("history") }
    }

    fn mac(key: &[u8; 32], parts: &[&[u8]]) -> String {
        let mut m = <Hmac<sha2::Sha256> as Mac>::new_from_slice(key).expect("HMAC takes any key");
        for p in parts { m.update(&(p.len() as u64).to_le_bytes()); m.update(p) }
        hex(&m.finalize().into_bytes()[..ID_BYTES])
    }

    pub fn object_id(&self, kind: Kind, plain: &[u8]) -> String { Self::mac(&self.id, &[kind.name().as_bytes(), plain]) }

    pub fn path_tag(&self, path: &str) -> String { Self::mac(&self.history, &[b"path", path.as_bytes()]) }

    fn object_key(&self, kind: Kind) -> &[u8; 32] { if kind == Kind::Blob { &self.object } else { &self.node } }

    fn aad(&self, id: &str, kind: Kind, refs: &[String]) -> Vec<u8> {
        let mut a = Vec::with_capacity(64 + refs.len() * ID_BYTES);
        a.extend_from_slice(b"QX1");
        for p in [self.library.as_bytes(), id.as_bytes()] { a.extend_from_slice(&(p.len() as u64).to_le_bytes()); a.extend_from_slice(p) }
        a.push(kind_byte(kind));
        a.extend_from_slice(&self.epoch.to_le_bytes());
        for r in refs { a.extend_from_slice(r.as_bytes()) }
        a
    }

    pub fn seal_object(&self, kind: Kind, plain: &[u8], refs: &[String]) -> (String, Vec<u8>) {
        let id = self.object_id(kind, plain);
        let body = seal(self.object_key(kind), &self.aad(&id, kind, refs), &pad(plain));
        let mut out = Vec::with_capacity(11 + refs.len() * ID_BYTES + body.len());
        out.extend_from_slice(MAGIC);
        out.push(kind_byte(kind));
        out.extend_from_slice(&self.epoch.to_be_bytes());
        out.extend_from_slice(&(refs.len() as u16).to_be_bytes());
        for r in refs { out.extend_from_slice(&super::unhex(r).expect("an object id")) }
        out.extend_from_slice(&body);
        (id, out)
    }

    pub fn open_object(&self, id: &str, bytes: &[u8]) -> Result<Opened> {
        let h = Header::parse(bytes)?;
        if h.epoch != self.epoch { return fail("an object of another epoch") }
        let plain = unpad(open(self.object_key(h.kind), &self.aad(id, h.kind, &h.refs), &bytes[h.body..])?)?;
        if self.object_id(h.kind, &plain) != id { return fail("an object that isn't what its id says") }
        Ok(Opened { kind: h.kind, refs: h.refs, plain })
    }

    pub fn seal_meta(&self, plain: &[u8]) -> Vec<u8> { seal(&self.meta, &self.small_aad(b"meta"), &pad(plain)) }
    pub fn open_meta(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> { unpad(open(&self.meta, &self.small_aad(b"meta"), sealed)?) }

    pub fn seal_row(&self, tag: &str, commit: &str, plain: &[u8]) -> Vec<u8> {
        seal(&self.history, &self.small_aad(format!("row {tag} {commit}").as_bytes()), &pad(plain))
    }
    pub fn open_row(&self, tag: &str, commit: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        unpad(open(&self.history, &self.small_aad(format!("row {tag} {commit}").as_bytes()), sealed)?)
    }

    fn small_aad(&self, what: &[u8]) -> Vec<u8> {
        let mut a = b"QX1 ".to_vec();
        a.extend_from_slice(what);
        a.push(0);
        a.extend_from_slice(self.library.as_bytes());
        a.extend_from_slice(&self.epoch.to_le_bytes());
        a
    }
}

pub struct Opened {
    pub kind: Kind,
    pub refs: Vec<String>,
    pub plain: Zeroizing<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: Kind,
    pub epoch: u32,
    pub refs: Vec<String>,
    pub body: usize,
}

impl Header {
    pub fn parse(b: &[u8]) -> Result<Header> {
        if b.len() < 11 || &b[..4] != MAGIC { return fail("not an encrypted object") }
        let kind = byte_kind(b[4]).ok_or_else(|| Error("an unknown kind".into()))?;
        let epoch = u32::from_be_bytes(b[5..9].try_into().expect("4 bytes"));
        let n = u16::from_be_bytes([b[9], b[10]]) as usize;
        let body = 11 + n * ID_BYTES;
        if b.len() < body + 24 + 16 { return fail("an encrypted object cut short") }
        let refs = (0..n).map(|i| hex(&b[11 + i * ID_BYTES..11 + (i + 1) * ID_BYTES])).collect();
        Ok(Header { kind, epoch, refs, body })
    }
}

pub fn padme(n: usize) -> usize {
    if n < 2 { return n }
    let e = usize::BITS - 1 - n.leading_zeros();
    let s = u32::BITS - e.leading_zeros();
    let mask = (1usize << (e - s)) - 1;
    (n + mask) & !mask
}

pub fn pad(plain: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut v = Zeroizing::new(Vec::with_capacity(padme(plain.len() + 1)));
    v.extend_from_slice(plain);
    v.push(0x80);
    v.resize(padme(plain.len() + 1), 0);
    v
}

pub fn unpad(mut v: Zeroizing<Vec<u8>>) -> Result<Zeroizing<Vec<u8>>> {
    let Some(end) = v.iter().rposition(|&b| b != 0) else { return fail("bad padding") };
    if v[end] != 0x80 { return fail("bad padding") }
    v.truncate(end);
    Ok(v)
}

pub fn new_library_key() -> Secret { super::secret() }

pub fn wrap_library_key(ark: &[u8; 32], library: &str, epoch: u32, key: &[u8; 32]) -> Vec<u8> {
    seal(ark, format!("QX1 library key {library} {epoch}").as_bytes(), key)
}

pub fn unwrap_library_key(ark: &[u8; 32], library: &str, epoch: u32, sealed: &[u8]) -> Result<Secret> {
    let k = open(ark, format!("QX1 library key {library} {epoch}").as_bytes(), sealed)?;
    let k: [u8; 32] = k.as_slice().try_into().map_err(|_| Error("a library key of the wrong size".into()))?;
    Ok(Zeroizing::new(k))
}
