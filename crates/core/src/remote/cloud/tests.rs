use super::api::{self, Head};
use super::object::{self, Chunks, Commit, Item, Kind, Node};
use super::*;
use crate::remote::engine::{self, Dir, Folder, KeepBoth, Options, State};
use crate::remote::{Error, SyncRemote, blob_sha};
use crate::vfs;
use std::collections::BTreeMap;
use std::sync::Arc;

const SHARED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cloud/shared");

#[test]
fn limits_match_the_shared_protocol() {
    let p: serde_json::Value = serde_json::from_slice(&std::fs::read(format!("{SHARED}/protocol.json")).unwrap()).unwrap();
    let n = |k: &str| p[k].as_u64().unwrap_or_else(|| panic!("{k}"));
    assert_eq!(n("protocol"), api::PROTOCOL as u64);
    assert_eq!(n("object_version"), object::OBJECT_VERSION as u64);
    assert_eq!(n("format"), api::FORMAT as u64);
    assert_eq!(n("chunk_threshold"), object::CHUNK_THRESHOLD);
    assert_eq!(n("chunk_size"), object::CHUNK_SIZE);
    assert_eq!(n("max_request_bytes"), api::MAX_REQUEST_BYTES);
    assert_eq!(n("max_file_bytes"), api::MAX_FILE_BYTES);
    assert_eq!(n("quota_bytes"), api::QUOTA_BYTES);
    assert_eq!(n("max_files_per_library"), api::MAX_FILES_PER_LIBRARY);
    assert_eq!(n("max_shas_per_request"), api::MAX_SHAS_PER_REQUEST as u64);
    assert_eq!(n("max_batch_bytes"), api::MAX_BATCH_BYTES);
    assert_eq!(n("max_upload_objects"), api::MAX_UPLOAD_OBJECTS as u64);
    assert_eq!(n("max_inline_bytes"), api::MAX_INLINE_BYTES);
    assert_eq!(n("requests_per_minute"), api::REQUESTS_PER_MINUTE as u64);
    assert_eq!(n("upload_bytes_per_hour"), api::UPLOAD_BYTES_PER_HOUR);
    assert_eq!(n("commits_per_window"), api::COMMITS_PER_WINDOW as u64);
    assert_eq!(n("commit_window_seconds"), api::COMMIT_WINDOW_SECONDS as u64);
    assert_eq!(n("auth_per_ip_per_minute"), api::AUTH_PER_IP_PER_MINUTE as u64);
    let errors: BTreeMap<String, u16> = serde_json::from_value(p["errors"].clone()).unwrap();
    assert_eq!(errors, api::ERRORS.iter().map(|(c, s)| (c.to_string(), *s)).collect());
    let headers: BTreeMap<String, String> = serde_json::from_value(p["headers"].clone()).unwrap();
    assert_eq!(headers["protocol"], api::H_PROTOCOL);
    assert_eq!(headers["app"], api::H_APP);
    assert_eq!(headers["object"], api::H_OBJECT);
}

fn vector_objects() -> Vec<(&'static str, Kind, Vec<u8>)> {
    let tree = object::encode_tree(&[
        Item::file("周报.xml", blob_sha("<doc/>".as_bytes()), 6, None),
        Item::dir(".assets", object::object_sha(Kind::Tree, b"[]")),
        Item::file("big.bin", blob_sha(b"x"), 40 << 20, Some(object::object_sha(Kind::Chunks, b"{}"))),
        Item::file("a \"q\"\n.md", blob_sha(b""), 0, None),
    ]);
    let commit = Commit {
        v: 1, tree: object::object_sha(Kind::Tree, &tree), parent: None, device: "d1".into(), device_name: "Mac \u{1f600}".into(),
        time: 1764000000000, message: "周报 (Mac)".into(), enc: "none".into(), format: 6, app: "0.2.1/macos".into(),
    };
    let chunks = Chunks { size: 3, sha: blob_sha(b"abc"), chunks: vec![blob_sha(b"ab"), blob_sha(b"c")] };
    vec![("blob", Kind::Blob, "中文\n".as_bytes().to_vec()), ("tree", Kind::Tree, tree), ("commit", Kind::Commit, commit.encode()), ("chunks", Kind::Chunks, chunks.encode())]
}

#[test]
fn objects_match_the_shared_vectors() {
    let path = format!("{SHARED}/vectors.json");
    let got: serde_json::Map<String, serde_json::Value> = vector_objects().into_iter().map(|(name, kind, bytes)| {
        (name.to_string(), serde_json::json!({ "kind": kind.name(), "text": String::from_utf8(bytes.clone()).unwrap(), "sha": object::object_sha(kind, &bytes) }))
    }).collect();
    let mut got = serde_json::Value::Object(got);
    let blob = "中文\n".as_bytes();
    let framed = api::encode_framed(&api::Push { expect: None, commit: object::object_sha(Kind::Commit, &vector_objects()[2].2) }, &[(&blob_sha(blob), Kind::Blob, blob)]);
    got["push"] = serde_json::json!({ "text": String::from_utf8(framed).unwrap() });
    if crate::app_dirs::env_os_any("OH_MY_NOTES_WRITE_VECTORS", "OH_MY_NOTE_WRITE_VECTORS").is_some() { std::fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap() }
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(v, got);
}

#[test]
fn object_ids_and_trees_sort_validate_and_diff() {
    assert_eq!(object::object_sha(Kind::Blob, b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
    assert_eq!(object::object_sha(Kind::Blob, b"x"), blob_sha(b"x"));
    assert!(object::is_sha(&blob_sha(b"")) && !object::is_sha("ABC") && !object::is_sha(&"g".repeat(40)));

    let a = object::encode_tree(&[Item::file("b", blob_sha(b"b"), 1, None), Item::file("a", blob_sha(b"a"), 1, None)]);
    let b = object::encode_tree(&[Item::file("a", blob_sha(b"a"), 1, None), Item::file("b", blob_sha(b"b"), 1, None)]);
    assert_eq!((a.as_slice(), object::decode_tree(&a).unwrap()[0].name.as_str()), (b.as_slice(), "a"));
    for bad in [
        r#"[{"name":"b","kind":"file","sha":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","size":0},{"name":"a","kind":"file","sha":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","size":0}]"#,
        r#"[{"name":"a/b","kind":"file","sha":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","size":0}]"#,
        r#"[{"name":"..","kind":"dir","sha":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"}]"#,
        r#"[{"name":"a","kind":"file","sha":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"}]"#,
        r#"[{"name":"a","kind":"dir","sha":"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391","size":1}]"#,
        r#"[{"name":"a","kind":"file","sha":"nope","size":1}]"#,
    ] { assert!(object::decode_tree(bad.as_bytes()).is_err(), "{bad}") }

    let t = Trees::default();
    let r1 = t.build(None, &[("a/b/c.xml", Some("1")), ("a/d.xml", Some("2")), ("e.md", Some("3"))]);
    assert_eq!(t.files(&r1), ["a/b/c.xml", "a/d.xml", "e.md"]);
    let before = t.0.borrow().len();
    let r2 = t.build(Some(&r1), &[("a/d.xml", Some("2b"))]);
    assert_eq!(t.0.borrow().len(), before + 2);
    let mut d = vec![];
    object::diff(Some(&r1), Some(&r2), "", &|s| t.fetch(s), &mut d).unwrap();
    assert_eq!(d.iter().map(|(p, x, y)| (p.as_str(), x.is_some(), y.is_some())).collect::<Vec<_>>(), [("a/d.xml", true, true)]);
    let r3 = t.build(Some(&r2), &[("a/b/c.xml", None), ("x/y.md", Some("4")), ("e.md/f.md", Some("5")), ("nope/z", None)]);
    assert_eq!(t.files(&r3), ["a/d.xml", "e.md/f.md", "x/y.md"]);
    let mut d = vec![];
    object::diff(Some(&r2), Some(&r3), "", &|s| t.fetch(s), &mut d).unwrap();
    let mut got: Vec<_> = d.iter().map(|(p, x, y)| (p.as_str(), x.is_some(), y.is_some())).collect();
    got.sort();
    assert_eq!(got, [("a/b/c.xml", true, false), ("e.md", true, false), ("e.md/f.md", false, true), ("x/y.md", false, true)]);
    let mut need = vec![];
    object::introduced(&r3, Some(&r2), &|s| t.fetch(s), &mut need).unwrap();
    let blobs: Vec<_> = need.iter().filter(|(_, k)| *k == Kind::Blob).map(|(s, _)| s.clone()).collect();
    assert!(blobs.len() == 2 && blobs.contains(&blob_sha(b"4")) && blobs.contains(&blob_sha(b"5")));
    assert_eq!(need.iter().filter(|(_, k)| *k == Kind::Tree).count(), 4);
}

#[derive(Default)]
struct Trees(std::cell::RefCell<BTreeMap<String, Vec<u8>>>);
impl Trees {
    fn fetch(&self, s: &str) -> crate::remote::Result<Vec<Item>> { object::decode_tree(self.0.borrow().get(s).ok_or(Error::NotFound(s.into()))?) }
    fn build(&self, base: Option<&str>, edits: &[(&str, Option<&str>)]) -> String {
        let f = |s: &str| self.fetch(s);
        let mut n = Node::open(base, &f).unwrap();
        for (p, c) in edits { n.set(p, c.map(|c| Item::file("", blob_sha(c.as_bytes()), c.len() as u64, None)), &f).unwrap() }
        let mut out = vec![];
        let root = n.write(&mut out);
        self.0.borrow_mut().extend(out);
        root
    }
    fn files(&self, root: &str) -> Vec<String> {
        let mut out = vec![];
        object::walk(root, "", &|s| self.fetch(s), &mut out).unwrap();
        out.into_iter().map(|(p, _)| p).collect()
    }
}

#[test]
fn chunked_large_files_split_upload_diff_and_download() {
    let small = vec![7u8; 64];
    let (it, objs) = object::file_objects("s", &small);
    assert!(it.chunks.is_none() && objs.len() == 1 && objs[0].0 == blob_sha(&small));
    let big: Vec<u8> = (0..object::CHUNK_THRESHOLD as usize + 5).map(|i| (i % 251) as u8).collect();
    let big_sha = blob_sha(&big);
    let (it, objs) = object::file_objects("b", &big);
    assert_eq!((it.sha.as_str(), it.size), (big_sha.as_str(), Some(big.len() as u64)));
    let list = Chunks::decode(&objs.last().unwrap().2).unwrap();
    assert_eq!((it.chunks.as_deref(), list.chunks.len()), (Some(objs.last().unwrap().0.as_str()), 5));
    let joined: Vec<u8> = objs[..5].iter().flat_map(|(_, _, b)| b.iter().copied()).collect();
    assert_eq!(joined, big);

    let (cloud, token, lib) = setup();
    let a = device(&cloud, &token, &lib, "Mac");
    let c1 = a.commit("main", None, &[change("x.md", Some("x"))], "m").unwrap();
    let c2 = a.commit("main", Some(&c1), &[("视频.mov".into(), Some(big.clone())), change("y.md", Some("y"))], "big").unwrap();
    let b = device(&cloud, &token, &lib, "PC");
    assert_eq!(b.changed(&c1, &c2).unwrap().len(), 2);
    let n = cloud.requests().len();
    assert_eq!(b.blob(&blob_sha(b"y")).unwrap(), b"y");
    assert_eq!(cloud.requests().len(), n);
    assert_eq!(b.tree(&c2).unwrap().iter().find(|e| e.path == "视频.mov").unwrap().sha, big_sha);
    assert_eq!(b.blob(&big_sha).unwrap(), big);
    assert!(cloud.requests()[n..].iter().all(|(_, p)| p.starts_with("/v1/objects/")));
    assert_eq!(b.snapshot(&c2).unwrap().into_iter().find(|(p, _)| p == "视频.mov").unwrap().1, big);
    assert!(matches!(b.changed(&blob_sha(b"no such commit"), &c2), Err(Error::NotFound(_))));
}

fn device(cloud: &Arc<FakeCloud>, token: &str, lib: &str, name: &str) -> OhMyNotesCloud {
    let s = Session { base: "https://api.test".into(), token: token.into(), device_id: format!("dev-{name}"), device_name: name.into(), app: "0.0.0/test".into() };
    OhMyNotesCloud::new(cloud.clone(), s, lib)
}

fn setup() -> (Arc<FakeCloud>, String, String) {
    let cloud = Arc::new(FakeCloud::new());
    let token = cloud.sign_in("a@example.com");
    let lib = cloud.create_library(&token, "Oh My Notes");
    (cloud, token, lib)
}

fn change(p: &str, c: Option<&str>) -> (String, Option<Vec<u8>>) { (p.into(), c.map(|c| c.as_bytes().to_vec())) }

fn paths(r: &[(String, String)]) -> Vec<String> { r.iter().map(|(_, p)| p.clone()).collect() }

#[test]
fn commits_deltas_batching_fed_changes_and_legacy_fallback() {
    let (cloud, token, lib) = setup();
    let a = device(&cloud, &token, &lib, "Mac");
    assert_eq!(a.head("main").unwrap(), None);
    let c1 = a.commit("main", None, &[change("周报.xml", Some("<a/>")), change("d/x.md", Some("x"))], "m1").unwrap();
    assert_eq!(a.head("main").unwrap().as_deref(), Some(c1.as_str()));
    let b = device(&cloud, &token, &lib, "PC");
    assert_eq!(b.snapshot(&c1).unwrap(), [("d/x.md".into(), b"x".to_vec()), ("周报.xml".into(), b"<a/>".to_vec())]);
    let c2 = b.commit("main", Some(&c1), &[change("d/x.md", None), change("新.md", Some("n"))], "m2").unwrap();
    let mut got: Vec<_> = a.changed(&c1, &c2).unwrap().into_iter().map(|c| (c.path, c.status)).collect();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    use crate::remote::Status;
    assert_eq!(got, [("d/x.md".to_string(), Status::Removed), ("新.md".to_string(), Status::Added)]);
    assert_eq!(a.blob(&blob_sha(b"n")).unwrap(), b"n");
    assert_eq!(a.commit("main", Some(&c1), &[change("z.md", Some("z"))], "stale"), Err(Error::Rejected));
    let n = cloud.requests().len();
    a.commit("main", Some(&c2), &[change("周报.xml", Some("<a/>")), change("t.md", Some("x"))], "same blobs").unwrap();
    assert_eq!(paths(&cloud.requests()[n..]), [format!("/v1/libraries/{lib}/commit")]);

    let (cloud, token, lib) = setup();
    let files: Vec<_> = (0..60).map(|i| change(&format!("f{i}.md"), Some(&format!("{i}")))).collect();
    let c = device(&cloud, &token, &lib, "Mac").commit("main", None, &files, "many").unwrap();
    assert_eq!(paths(&cloud.requests()), ["/v1/objects/missing".to_string(), "/v1/objects/upload".into(), format!("/v1/libraries/{lib}/commit")]);
    assert_eq!(device(&cloud, &token, &lib, "PC").snapshot(&c).unwrap().len(), 60);

    let (cloud, token, lib) = setup();
    let (a, b) = (Dev::new(&cloud, &token, &lib, "Mac"), Dev::new(&cloud, &token, &lib, "PC"));
    for i in 0..10 { a.write(&format!("d/{i}.md"), &format!("v0 {i}")); }
    a.sync().unwrap();
    b.sync().unwrap();
    a.write("d/3.md", "v1");
    let n = cloud.requests().len();
    a.sync_assuming().unwrap();
    assert_eq!(paths(&cloud.requests()[n..]), [format!("/v1/libraries/{lib}/commit")]);
    let n = cloud.requests().len();
    assert_eq!(b.sync_since().unwrap().downloaded, ["d/3.md"]);
    assert_eq!(paths(&cloud.requests()[n..]), [format!("/v1/libraries/{lib}/changes")]);
    let n = cloud.requests().len();
    b.sync_since().unwrap();
    assert_eq!(cloud.requests().len() - n, 1);
    b.write("d/4.md", "from b");
    b.sync_since().unwrap();
    a.write("d/5.md", "from a");
    let n = cloud.requests().len();
    a.sync_assuming().unwrap();
    assert_eq!(paths(&cloud.requests()[n..]), [format!("/v1/libraries/{lib}/commit"), format!("/v1/libraries/{lib}/changes"), format!("/v1/libraries/{lib}/commit")]);
    b.sync_since().unwrap();
    assert_eq!(a.files(), b.files());

    let from = State::load(&b.state).unwrap().commit;
    a.write("d/1.md", "two");
    a.write("new.md", "n");
    a.sync_assuming().unwrap();
    let q = serde_json::to_vec(&api::ChangesFrom { from: from.clone(), to: None, budget: None }).unwrap();
    let r = crate::remote::Http::send(&*cloud, crate::remote::Request { method: "POST".into(), url: format!("https://api.test/v1/libraries/{lib}/changes"), headers: vec![("Authorization".into(), format!("Bearer {token}")), (api::H_PROTOCOL.into(), api::PROTOCOL.to_string())], body: Some(q) }).unwrap();
    let (c, objs): (api::Changes, Vec<(String, Kind, Vec<u8>)>) = api::decode_framed(&r.body).unwrap();
    let objs: Vec<(&str, Kind, &[u8])> = objs.iter().map(|(s, k, b)| (s.as_str(), *k, b.as_slice())).collect();
    let body = api::encode_framed(&api::Fed { from: from.clone(), changes: c.clone() }, &objs);
    super::client::fed("https://api.test", "another", &body).unwrap();
    super::client::fed("https://api.test", &lib, &api::encode_framed(&api::Fed { from: Some("0".repeat(40)), changes: c.clone() }, &objs)).unwrap();
    assert_eq!(super::client::fed("https://api.test", &lib, &body).unwrap(), c.head);
    let n = cloud.requests().len();
    let mut dl = b.sync_since().unwrap().downloaded;
    dl.sort();
    assert_eq!((dl, cloud.requests()[n..].is_empty(), b.files() == a.files()), (vec!["d/1.md".to_string(), "new.md".to_string()], true, true));

    let legacy = Arc::new(FakeCloud::new());
    legacy.set_legacy(true);
    let lt = legacy.sign_in("old@example.com");
    let lib2 = legacy.create_library(&lt, "Mac");
    let la = OhMyNotesCloud::new(legacy.clone(), Session { base: "https://old.test".into(), token: lt.clone(), device_id: "dev-Mac".into(), device_name: "Mac".into(), app: "0.0.0/test".into() }, &lib2);
    let lc1 = la.commit("main", None, &[change("x.md", Some("1"))], "m").unwrap();
    let lc2 = la.commit("main", Some(&lc1), &[change("x.md", Some("2"))], "m").unwrap();
    assert_eq!(la.head_since(Some(&lc1)).unwrap().as_deref(), Some(lc2.as_str()));
    assert_eq!(la.changed(&lc1, &lc2).unwrap()[0].sha.as_deref(), Some(blob_sha(b"2").as_str()));
    let r = paths(&legacy.requests());
    assert!(r.iter().filter(|p| p.ends_with("/commit") || p.ends_with("/changes")).count() == 1 && r.iter().any(|p| p.ends_with("/objects/upload")) && r.iter().any(|p| p.ends_with("/head")));
    let lb = OhMyNotesCloud::new(legacy.clone(), Session { base: "https://old2.test".into(), token: lt, device_id: "dev-PC".into(), device_name: "PC".into(), app: "0.0.0/test".into() }, la.library());
    assert_eq!(lb.changed(&lc1, &lc2).unwrap()[0].sha.as_deref(), Some(blob_sha(b"2").as_str()));
    assert_eq!(lb.head_since(Some(&lc1)).unwrap().as_deref(), Some(lc2.as_str()));
    assert_eq!(paths(&legacy.requests()).iter().filter(|p| p.ends_with("/changes")).count(), 1);
}

#[test]
fn service_rules_error_classification_history_and_sessions() {
    let (cloud, token, lib) = setup();
    let a = device(&cloud, &token, &lib, "Mac");
    let other = cloud.sign_in("b@example.com");
    let c = a.commit("main", None, &[change("x.md", Some("secret"))], "m").unwrap();
    let b = device(&cloud, &other, &lib, "Eve");
    assert!(matches!(b.head("main"), Err(Error::NotFound(_))) && matches!(b.blob(&blob_sha(b"secret")), Err(Error::NotFound(_))));
    assert!(matches!(device(&cloud, "nope", &lib, "x").head("main"), Err(Error::Auth(_))));
    cloud.set_quota(cloud.used(&token) + 10);
    assert!(matches!(a.commit("main", Some(&c), &[change("y.md", Some(&"y".repeat(100)))], "m"), Err(Error::Quota(_))));
    assert_eq!(a.head("main").unwrap().as_deref(), Some(c.as_str()));
    cloud.set_quota(api::QUOTA_BYTES);
    cloud.fail_next("upgrade_required");
    assert_eq!(a.head("main"), Err(Error::Upgrade));
    cloud.fail_next("rate_limited");
    assert!(matches!(a.head("main"), Err(Error::RateLimited { reset: Some(_) })));
    cloud.set_offline(true);
    assert!(matches!(a.head("main"), Err(Error::Offline(_))));
    cloud.set_offline(false);
    let fake_commit = Commit { v: 1, tree: blob_sha(b"no such tree"), parent: Some(c.clone()), device: "d".into(), device_name: "d".into(), time: 0, message: String::new(), enc: "none".into(), format: 6, app: String::new() };
    let bytes = fake_commit.encode();
    let sha = object::object_sha(Kind::Commit, &bytes);
    let send = |method: &str, path: &str, body: Vec<u8>, kind: Option<&str>| {
        let mut headers = vec![("Authorization".into(), format!("Bearer {token}")), ("Oh-My-Note-Protocol".into(), "1".into())];
        if let Some(k) = kind { headers.push(("Oh-My-Note-Object".into(), k.into())) }
        crate::remote::Http::send(&*cloud, crate::remote::Request { method: method.into(), url: format!("https://api.test{path}"), headers, body: Some(body) }).unwrap()
    };
    assert_eq!(send("PUT", &format!("/v1/objects/{sha}"), bytes, Some("commit")).status, 200);
    assert_eq!(send("PUT", &format!("/v1/objects/{}", blob_sha(b"x")), b"not x".to_vec(), Some("blob")).status, 400);
    let r = send("POST", &format!("/v1/libraries/{lib}/head"), serde_json::to_vec(&api::MoveHead { expect: Some(c.clone()), commit: sha }).unwrap(), None);
    assert!(r.status == 409 && String::from_utf8_lossy(&r.body).contains("missing_objects"));
    let h: Head = a.head_seq().unwrap();
    assert_eq!((h.commit.as_deref(), h.seq), (Some(c.as_str()), 1));

    assert_eq!(api::error_from(403, br#"{"error":{"code":"closed_beta","message":"anything"}}"#, 0), Error::Auth(api::CLOSED_BETA.into()));
    assert!(matches!(api::error_from(403, br#"{"error":{"code":"forbidden","message":"no"}}"#, 0), Error::Auth(m) if m == "no"));
    for status in [500, 502, 503, 504] {
        assert!(matches!(api::error_from(status, br#"{"error":{"code":"internal","message":"x"}}"#, 0), Error::Offline(_)));
        assert!(matches!(local::folder_state(&status::SyncState::Synced { at: 1 }, &Err(api::error_from(status, b"", 0))), status::SyncState::Offline));
    }
    for status in [401, 403] {
        assert!(matches!(api::error_from(status, br#"{"error":{"code":"unauthorized","message":"signed out"}}"#, 0), Error::Auth(_)));
        assert!(matches!(api::error_from(status, b"<html>Access denied</html>", 0), Error::Offline(_)));
        assert!(matches!(api::error_from(status, b"", 0), Error::Offline(_)));
    }

    struct Canned(std::sync::Mutex<Vec<crate::remote::Request>>);
    impl crate::remote::Http for Canned {
        fn send(&self, req: crate::remote::Request) -> crate::remote::Result<crate::remote::Response> {
            let body: &[u8] = if req.url.ends_with("/history") { br#"{"versions":[]}"# }
                else if req.method == "GET" { br#"{"sessions":[{"id":"0123456789abcdef","kind":"app","device_name":"Mac","platform":"macos","app_version":"0.2.1","created":1,"last_seen":2,"current":true}]}"# }
                else { br#"{"revoked":1,"current":false}"# };
            self.0.lock().unwrap().push(req);
            Ok(crate::remote::Response { status: 200, headers: vec![], body: body.to_vec() })
        }
    }
    let http = Arc::new(Canned(Default::default()));
    let api = local::Api { http: http.clone(), base: "https://api.test".into(), token: Some("qs_x".into()), app: "t".into() };
    assert_eq!(api.history("l_1", "工作/周报 2026.xml").unwrap(), vec![]);
    let hreq = http.0.lock().unwrap().pop().unwrap();
    assert_eq!((hreq.method.as_str(), hreq.url.as_str(), serde_json::from_slice::<serde_json::Value>(&hreq.body.unwrap()).unwrap()),
        ("POST", "https://api.test/v1/libraries/l_1/history", serde_json::json!({ "path": "工作/周报 2026.xml" })));
    let s = api.sessions().unwrap();
    assert_eq!((s.len(), s[0].id.as_str(), s[0].current), (1, "0123456789abcdef", true));
    assert_eq!(api.revoke(Some("fedcba9876543210")).unwrap(), api::Revoked { revoked: 1, current: false });
    api.revoke(None).unwrap();
    let seen: Vec<(String, String)> = http.0.lock().unwrap().iter().map(|r| (r.method.clone(), r.url.clone())).collect();
    assert_eq!(seen, [("GET", "https://api.test/v1/sessions"), ("DELETE", "https://api.test/v1/sessions/fedcba9876543210"), ("DELETE", "https://api.test/v1/sessions")].map(|(m, u)| (m.to_string(), u.to_string())));
}

struct Dev { root: vfs::TestDir, state: vfs::TestDir, remote: OhMyNotesCloud }

fn temp(what: &str) -> vfs::TestDir { vfs::TestDir::new(&format!("ohmynotes-cloud-{what}")) }

impl Dev {
    fn new(cloud: &Arc<FakeCloud>, token: &str, lib: &str, name: &str) -> Dev { Dev { root: temp(name), state: temp(&format!("{name}-state")), remote: device(cloud, token, lib, name) } }
    fn write(&self, p: &str, s: &str) { Dir(self.root.to_path_buf()).write(p, s.as_bytes()).unwrap() }
    fn files(&self) -> BTreeMap<String, String> {
        let f = Dir(self.root.to_path_buf());
        f.list().unwrap().into_iter().filter(|l| engine::marked_folder(&l.path).is_none()).map(|l| (l.path.clone(), String::from_utf8(f.read(&l.path).unwrap()).unwrap())).collect()
    }
    fn sync_assuming(&self) -> crate::remote::Result<engine::Outcome> {
        self.remote.prime_head(State::load(&self.state).unwrap().commit);
        self.sync()
    }
    fn sync_since(&self) -> crate::remote::Result<engine::Outcome> {
        let h = self.remote.head_since(State::load(&self.state).unwrap().commit.as_deref())?;
        self.remote.prime_head(h);
        self.sync()
    }
    fn sync(&self) -> crate::remote::Result<engine::Outcome> {
        if !self.state.join("github.json").exists() { State::new("", "main").save(&self.state).unwrap() }
        let copy = |p: &str| format!("{p}.conflict");
        let msg = |paths: &[String]| engine::titles(paths).join(", ");
        let mut o = Options::new(&copy, &msg);
        o.merger = &KeepBoth;
        o.first = engine::First::Merge;
        engine::sync(&Dir(self.root.to_path_buf()), &self.remote, &self.state, &o)
    }
}

#[test]
fn two_device_cloud_sync_handles_races_offline_and_conflicts() {
    let (cloud, token, lib) = setup();
    let (a, b) = (Dev::new(&cloud, &token, &lib, "Mac"), Dev::new(&cloud, &token, &lib, "PC"));
    a.write("周报.md", "a1");
    a.write("项目/计划.md", "p1");
    assert_eq!(a.sync().unwrap().uploaded, ["周报.md", "项目/计划.md"]);
    assert_eq!(b.sync().unwrap().downloaded, ["周报.md", "项目/计划.md"]);
    a.write("周报.md", "a2");
    b.write("新.md", "n");
    vfs::remove_file(b.root.join("项目/计划.md")).unwrap();
    a.sync().unwrap();
    let out = b.sync().unwrap();
    assert_eq!((out.downloaded, out.uploaded), (vec!["周报.md".to_string()], vec!["新.md".to_string(), "项目/.ohmynote-folder".to_string(), "项目/计划.md".to_string()]));
    a.sync().unwrap();
    assert!(a.files() == b.files() && a.root.join("项目").is_dir());
    a.write("周报.md", "mine");
    b.write("周报.md", "yours");
    a.sync().unwrap();
    assert_eq!(b.sync().unwrap().conflicts.len(), 1);
    a.sync().unwrap();
    assert_eq!((a.files()["周报.md"].as_str(), a.files().get("周报.md.conflict"), b.files()["周报.md.conflict"].as_str()), ("yours", None, "mine"));

    cloud.set_offline(true);
    a.write("周报.md", "offline edit");
    assert!(matches!(a.sync(), Err(Error::Offline(_))));
    cloud.set_offline(false);
    a.sync().unwrap();
    b.sync().unwrap();
    assert_eq!(b.files()["周报.md"], "offline edit");

    let (cloud, token, lib) = setup();
    let (a, b) = (Dev::new(&cloud, &token, &lib, "Mac"), Dev::new(&cloud, &token, &lib, "PC"));
    a.write("x.md", "x");
    a.sync().unwrap();
    b.sync().unwrap();
    b.write("from-b.md", "b");
    a.write("from-a.md", "a");
    let (c2, t2, l2, br, bs) = (cloud.clone(), token.clone(), lib.clone(), b.root.to_path_buf(), b.state.to_path_buf());
    cloud.before_next_move(move || { Dev { root: vfs::TestDir::alias(br), state: vfs::TestDir::alias(bs), remote: device(&c2, &t2, &l2, "PC") }.sync().unwrap(); });
    assert_eq!(a.sync().unwrap().downloaded, ["from-b.md"]);
    b.sync().unwrap();
    assert_eq!((a.files(), a.files().len()), (b.files(), 3));
    let log: api::Log = serde_json::from_slice(&crate::remote::Http::send(&*cloud, crate::remote::Request {
        method: "GET".into(), url: format!("https://api.test/v1/libraries/{lib}/log"),
        headers: vec![("Authorization".into(), format!("Bearer {token}")), ("Oh-My-Note-Protocol".into(), "1".into())], body: None,
    }).unwrap().body).unwrap();
    assert_eq!((log.commits.len(), log.commits[0].device_name.as_str()), (3, "Mac"));
}

#[test]
fn status_serialization_conflict_records_and_lost_commit_replies() {
    use status::*;
    let s = CloudStatus {
        account: AccountState::SignedIn { email: "a@example.com".into(), name: "A".into(), picture: None },
        usage: Some(api::Usage { current: 1, history: 2, quota: 3, pending: 1 }),
        folders: vec![
            FolderSync { key: "k1".into(), name: "Oh My Notes".into(), library: Some("lib1".into()), state: SyncState::Syncing { phase: Phase::FirstUpload, done: 3, total: 9, bytes: None }, conflicts: 0 },
            FolderSync { key: "k2".into(), name: "工作".into(), library: Some("lib2".into()), state: SyncState::Attention(Reason::TooLarge { files: vec![("a.mov".into(), 2 << 30)] }), conflicts: 1 },
            FolderSync { key: "k3".into(), name: "x".into(), library: None, state: SyncState::Off, conflicts: 0 },
        ],
        elsewhere: vec![],
        paired: [("k3".to_string(), "lib4".to_string())].into(),
        pending: [("k2".to_string(), vec![conflict::Pending { record: "r.json".into(), path: "周报.xml".into(), device: "iPad".into(), time: 7, places: 2, reverse: false, outside: false, gone: true }])].into(),
        devices: vec![],
        sign_in_error: None,
        deleted: vec![api::DeletedLibrary { library: api::Library { id: "lib3".into(), name: "old".into(), format: 6, head: None, created: 1, updated: 2, bytes: 3, files: 4, ..Default::default() }, deleted: 5, purge_at: 6 }],
        export: Some(api::Export { id: "x".into(), status: "ready".into(), history: true, created: 1, ready: Some(2), expires: Some(3), bytes: 4, files: 5, url: None }),
        sign_ins: vec![api::SignInMethod { provider: "google".into(), email: "a@example.com".into() }, api::SignInMethod { provider: "apple".into(), email: "a@privaterelay.appleid.com".into() }],
        adding: None,
        server: Some(OwnServer { base: "https://sync.example.workers.dev".into(), info: None, cloudflare: false }),
        setup: Some(Setup::Link { link: "https://sync.example.workers.dev/pair#qp_x".into(), app_link: "ohmynotes://open?view=sync".into(), expires: Some(9), key: false }),
        known: vec!["https://sync.example.com".into()],
        sync_off: true,
        space: None,
        e2ee: E2ee { on: true, waiting: false, encrypted: vec!["lib1".into()], devices: vec![E2eeDevice { id: "d1".into(), name: "Mac".into(), here: true, via: "recovery".into(), since: 7 }], joins: vec![E2eeJoin { id: "p1".into(), since: 1 }], password: true,
            pairing: Some(Pairing::Allowing { digits: Some("4729".into()) }), recovery: true, remind: false, request: Some("p2".into()), needs_app: false, recovering: true, recover_error: Some("x".into()) },
    };
    let j = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<CloudStatus>(&j).unwrap(), s);
    assert!(!serde_json::to_string(&CloudStatus::default()).unwrap().contains("e2ee") && !j.contains("adding") && !j.contains("sign_in_error"));
    assert!(j.contains(r#""state":"attention","reason":"too_large""#) && j.contains(r#""setup":{"kind":"link","#));
    let j2 = serde_json::to_string(&CloudStatus { server: None, setup: None, ..s }).unwrap();
    assert!(!j2.contains("server") && !j2.contains("setup"));
    let code = api::GoogleCode { code: "c".into(), code_verifier: "v".into(), redirect_uri: "http://127.0.0.1:5".into(), nonce: "n".into() };
    let both = serde_json::json!({ "provider": "google", "code": "c", "code_verifier": "v", "redirect_uri": "http://127.0.0.1:5", "nonce": "n" });
    assert_eq!(serde_json::to_value(api::LinkSignIn::Apple { identity_token: "t".into(), authorization_code: String::new(), nonce: "n".into(), name: None }).unwrap(), serde_json::json!({ "provider": "apple", "identity_token": "t", "nonce": "n" }));
    assert_eq!(serde_json::to_value(api::LinkSignIn::Google { id_token: "g".into(), code: None }).unwrap(), serde_json::json!({ "provider": "google", "id_token": "g" }));
    assert_eq!(serde_json::to_value(api::LinkSignIn::Google { id_token: String::new(), code: Some(code.clone()) }).unwrap(), both);
    assert_eq!(serde_json::from_value::<api::LinkSignIn>(both).unwrap(), api::LinkSignIn::Google { id_token: String::new(), code: Some(code.clone()) });
    assert_eq!(serde_json::to_value(&api::GoogleSignIn { id_token: String::new(), code: Some(code), device_id: "d".into(), device_name: "n".into(), platform: "windows".into() }).unwrap(),
        serde_json::json!({ "code": "c", "code_verifier": "v", "redirect_uri": "http://127.0.0.1:5", "nonce": "n", "device_id": "d", "device_name": "n", "platform": "windows" }));
    assert!(serde_json::from_str::<api::Me>(r#"{"user":{"id":"u","email":"a@b","name":"","plan":"free"},"usage":{"current":0,"history":0,"quota":1},"limits":{"max_file_bytes":1,"max_files_per_library":1,"upload_bytes_per_hour":1}}"#).unwrap().sign_ins.is_empty());

    assert!(conflict::same_computer("sida-m5-pro", "sida-m5-pro", false) && !conflict::same_computer("Chrome on macOS", "Chrome on macOS", true) && !conflict::same_computer("", "", false) && !conflict::same_computer("PC", "Mac", false));

    let data = temp("appdata");
    let c = conflict::Conflict { path: "周报.xml".into(), theirs: vec![0, 1, 255], theirs_device: "PC".into(), theirs_device_id: String::new(), regions: vec![], time: 5, reverse: false, outside: false, unkept: false };
    let f = conflict::save(&data, "k2", &c).unwrap();
    assert_eq!((conflict::count(&data, "k2"), conflict::load(&data, "k2", "周报.xml")), (1, vec![(f, c)]));
    conflict::rename(&data, "k2", "周报.xml", "a/周报.xml").unwrap();
    let (f, _) = conflict::load(&data, "k2", "a/周报.xml").pop().unwrap();
    conflict::resolve(&f).unwrap();
    assert_eq!(conflict::count(&data, "k2"), 0);

    let data = temp("own-records");
    let home = local::Home::at(&data, "https://api.test");
    home.update(|c| c.device_id = "me-1".into()).unwrap();
    let mk = |path: &str, id: &str, time| conflict::Conflict { path: path.into(), theirs: b"{}".to_vec(), theirs_device: "Chrome on macOS".into(), theirs_device_id: id.into(), regions: vec![], time, reverse: false, outside: false, unkept: false };
    for (p, id, t) in [(".ohmynote/format.json", "", 1), (".ohmynote/meta/me-1/0e.json", "", 2), ("段落.xml", "me-1", 3), (".ohmynote/meta/other/0e.json", "other", 4), ("段落.xml", "other", 5), ("周报.xml", "", 6)] {
        conflict::save(&data, "k", &mk(p, id, t)).unwrap();
    }
    assert_eq!(conflict::all(&data, "k").into_iter().map(|(_, c)| (c.path, c.time)).collect::<Vec<_>>(), [(".ohmynote/meta/other/0e.json".to_string(), 4), ("段落.xml".into(), 5), ("周报.xml".into(), 6)]);

    let page_data = temp("own-records-page");
    std::fs::write(page_data.join("device.json"), br#"{"id":"web-1","name":"Chrome on macOS","platform":"web"}"#).unwrap();
    for (p, id, t) in [(".ohmynote/meta/web-1/0e.json", "", 1), ("段落.xml", "web-1", 2), ("段落.xml", "other", 3)] { conflict::save(&page_data, "k", &mk(p, id, t)).unwrap(); }
    assert_eq!(conflict::all(&page_data, "k").into_iter().map(|(_, c)| c.time).collect::<Vec<_>>(), [3]);

    let (pdata, root) = (temp("pending-data"), temp("pending-root"));
    vfs::create_dir_all(root.join("新")).unwrap();
    std::fs::write(root.join("新/周报.md"), "mine\n").unwrap();
    std::fs::write(root.join("留着.md"), "mine\n").unwrap();
    let mk2 = |path: &str, time| conflict::Conflict { path: path.into(), theirs: b"theirs\n".to_vec(), theirs_device: "iPhone".into(), theirs_device_id: String::new(), regions: vec![], time, reverse: false, outside: false, unkept: false };
    for (p, t) in [("旧/周报.md", 1), ("删掉的.md", 2), ("删掉的2.md", 3), ("留着.md", 4)] { conflict::save(&pdata, "k", &mk2(p, t)).unwrap(); }
    let p = conflict::pending(&pdata, "k", &root);
    assert_eq!(p.iter().map(|x| (x.path.as_str(), x.gone)).collect::<Vec<_>>(), [("新/周报.md", false), ("删掉的.md", true), ("删掉的2.md", true), ("留着.md", false)]);
    conflict::settle(&root, &p[1].record, conflict::Pick::Theirs).unwrap();
    conflict::settle(&root, &p[2].record, conflict::Pick::Mine).unwrap();
    conflict::settle(&root, &p[3].record, conflict::Pick::Theirs).unwrap();
    assert_eq!((std::fs::read_to_string(root.join("删掉的.md")).unwrap(), root.join("删掉的2.md").exists(), std::fs::read_to_string(root.join("留着.md")).unwrap()), ("theirs\n".into(), false, "theirs\n".into()));
    assert_eq!(conflict::pending(&pdata, "k", &root).into_iter().map(|x| x.path).collect::<Vec<_>>(), ["新/周报.md"]);

    let (cloud, token, lib) = setup();
    let (a, b) = (Dev::new(&cloud, &token, &lib, "Mac"), Dev::new(&cloud, &token, &lib, "PC"));
    let rdata = temp("records");
    let sync = |d: &Dev| {
        if !d.state.join("github.json").exists() { State::new("", "main").save(&d.state).unwrap() }
        let copy = |p: &str| format!("{p}.conflict");
        let msg = |paths: &[String]| engine::titles(paths).join(", ");
        let key = if std::ptr::eq(d, &a) { "ka" } else { "k" };
        let record = |f: &engine::Found| conflict::save(&rdata, key, &conflict::Conflict { reverse: f.reverse, ..conflict::from_found(f.path, f.merged, f.theirs, f.places, "Mac", 1) }).map(|_| ());
        let mut o = Options::new(&copy, &msg);
        o.record_conflict = Some(&record);
        engine::sync(&Dir(d.root.to_path_buf()), &d.remote, &d.state, &o).unwrap()
    };
    a.write("周报.xml", &xml(&["one", "two", "three"]));
    sync(&a); sync(&b);
    a.write("周报.xml", &xml(&["one", "two (Mac)", "three", "four"]));
    b.write("周报.xml", &xml(&["zero", "one", "two (PC)", "three"]));
    sync(&a);
    assert_eq!(sync(&b).conflicts.len(), 1);
    let cur = b.files()["周报.xml"].clone();
    assert_eq!(cur, xml(&["zero", "one", "two (PC)", "three", "four"]));
    let rec = &conflict::load(&rdata, "k", "周报.xml")[0].1;
    assert_eq!(conflict::apply(cur.as_bytes(), rec, conflict::Pick::Mine), None);
    assert_eq!(String::from_utf8(conflict::apply(cur.as_bytes(), rec, conflict::Pick::Theirs).unwrap()).unwrap(), xml(&["zero", "one", "two (Mac)", "three", "four"]));
    assert_eq!(String::from_utf8(conflict::apply(cur.as_bytes(), rec, conflict::Pick::Both).unwrap()).unwrap(), xml(&["zero", "one", "two (PC)", "two (Mac)", "three", "four"]));
    assert_eq!(String::from_utf8(conflict::apply(xml(&["new first", "zero", "one", "two (PC)", "three", "four"]).as_bytes(), rec, conflict::Pick::Theirs).unwrap()).unwrap(), xml(&["new first", "zero", "one", "two (Mac)", "three", "four"]));
    assert_eq!(String::from_utf8(conflict::apply(xml(&["gone"]).as_bytes(), rec, conflict::Pick::Theirs).unwrap()).unwrap(), xml(&["gone", "two (Mac)"]));
    sync(&a);
    let mut arecs = conflict::load(&rdata, "ka", "周报.xml");
    assert!(arecs.len() == 1 && arecs[0].1.reverse);
    conflict::resolve(&arecs.remove(0).0).unwrap();
    b.write("周报.xml", &xml(&["zero", "one", "two (PC) again", "three", "four"]));
    sync(&b); sync(&a);
    assert_eq!(conflict::count(&rdata, "ka"), 0);

    for case in 0..3 {
        let (cloud, token, lib) = setup();
        let lossy = Arc::new(Lossy { cloud: cloud.clone(), lose: Default::default(), twice: Default::default(), head_down: Default::default() });
        let s = Session { base: "https://api.test".into(), token: token.clone(), device_id: "chrome".into(), device_name: "Chrome on macOS".into(), app: "0.0.0/test".into() };
        let a = Dev { root: temp("lossy"), state: temp("lossy-state"), remote: OhMyNotesCloud::new(lossy.clone(), s, &lib) };
        let found = std::cell::RefCell::new(vec![]);
        let sync = |big: bool| {
            if !a.state.join("github.json").exists() { State::new("", "main").save(&a.state).unwrap() }
            let copy = |p: &str| format!("{p}.conflict");
            let msg = |paths: &[String]| engine::titles(paths).join(", ");
            let record = |f: &engine::Found| { found.borrow_mut().push(f.path.to_string()); Ok(()) };
            let sent = |_: crate::remote::Sent| {};
            let mut o = Options::new(&copy, &msg);
            o.first = engine::First::Merge;
            o.record_conflict = Some(&record);
            o.own = Some("chrome");
            if big { o.on_sent = Some(&sent) }
            a.remote.prime_head(State::load(&a.state).unwrap().commit);
            engine::sync(&Dir(a.root.to_path_buf()), &a.remote, &a.state, &o)
        };
        let shard = ".ohmynote/meta/chrome/0e.json";
        a.write("段落.xml", &xml(&["一", "二"]));
        a.write(shard, "1");
        sync(false).unwrap();
        a.write("段落.xml", &xml(&["一 a1", "二"]));
        a.write(shard, "2");
        match case { 0 => *lossy.lose.lock().unwrap() = 1, 1 => { *lossy.lose.lock().unwrap() = 1; *lossy.head_down.lock().unwrap() = true } _ => *lossy.twice.lock().unwrap() = 1 }
        let first = sync(case == 2);
        if case == 1 { assert!(matches!(first, Err(Error::Offline(_)))) } else { first.unwrap(); }
        *lossy.head_down.lock().unwrap() = false;
        a.write("段落.xml", &xml(&["一 a1 a2", "二"]));
        a.write(shard, "3");
        assert!(sync(false).unwrap().conflicts.is_empty() && found.borrow().is_empty());
        let b = Dev::new(&cloud, &token, &lib, "PC");
        b.sync().unwrap();
        assert_eq!(b.files()["段落.xml"], xml(&["一 a1 a2", "二"]));
    }
}

fn xml(ps: &[&str]) -> String { format!("<title>t</title>\n{}", ps.iter().map(|p| format!("<p>{p}</p>\n")).collect::<String>()) }

struct Lossy { cloud: Arc<FakeCloud>, lose: std::sync::Mutex<usize>, twice: std::sync::Mutex<usize>, head_down: std::sync::Mutex<bool> }

impl crate::remote::Http for Lossy {
    fn send(&self, req: crate::remote::Request) -> crate::remote::Result<crate::remote::Response> {
        let commit = req.url.ends_with("/commit");
        if req.url.ends_with("/head") && req.method == "GET" && *self.head_down.lock().unwrap() { return Err(Error::Offline("no network".into())) }
        if commit && std::mem::take(&mut *self.twice.lock().unwrap()) > 0 { let _ = self.cloud.send(req.clone())?; }
        let r = self.cloud.send(req)?;
        let mut lose = self.lose.lock().unwrap();
        if commit && *lose > 0 && r.status == 200 {
            *lose -= 1;
            return Ok(crate::remote::Response { status: 502, headers: vec![], body: b"<html>502 Bad Gateway</html>".to_vec() });
        }
        Ok(r)
    }
}

#[test]
#[ignore]
fn print_requests_per_sync() {
    let (cloud, token, lib) = setup();
    let (a, b) = (Dev::new(&cloud, &token, &lib, "Mac"), Dev::new(&cloud, &token, &lib, "PC"));
    for i in 0..30 { a.write(&format!("d/{i}.xml"), &xml(&["one", "two"])); }
    a.sync().unwrap(); b.sync().unwrap();
    let n = cloud.requests().len();
    a.write("d/3.xml", &xml(&["one", "two!"]));
    a.sync().unwrap();
    let m = cloud.requests().len();
    eprintln!("A edit+sync: {:#?}", &cloud.requests()[n..m]);
    b.sync().unwrap();
    eprintln!("B pull: {:#?}", &cloud.requests()[m..]);
    let k = cloud.requests().len();
    b.sync().unwrap();
    eprintln!("B idle: {:#?}", &cloud.requests()[k..]);
}

fn setup_sealed() -> (Arc<FakeCloud>, String, String) {
    let cloud = Arc::new(FakeCloud::new());
    let token = cloud.sign_in("a@example.com");
    let lib = cloud.create_encrypted_library(&token);
    (cloud, token, lib)
}

fn vaults(lib: &str) -> (Arc<e2ee::vault::Vault>, Arc<e2ee::vault::Vault>, ed25519_dalek::SigningKey, ed25519_dalek::SigningKey) {
    let key = *e2ee::keys::new_library_key();
    let (sa, sb) = (ed25519_dalek::SigningKey::from_bytes(&e2ee::random()), ed25519_dalek::SigningKey::from_bytes(&e2ee::random()));
    let hex = |k: &ed25519_dalek::SigningKey| k.verifying_key().as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
    let signers = [(hex(&sa), true), (hex(&sb), true)];
    let v = |s: &ed25519_dalek::SigningKey| Arc::new(e2ee::vault::Vault::new(lib, &[(1, key)], s.clone()).unwrap().with_signer_keys(&signers));
    (v(&sa), v(&sb), sa, sb)
}

impl Dev {
    fn sealed(cloud: &Arc<FakeCloud>, token: &str, lib: &str, name: &str, vault: &Arc<e2ee::vault::Vault>) -> Dev {
        Dev { root: temp(name), state: temp(&format!("{name}-state")), remote: device(cloud, token, lib, name).with_vault(vault.clone()) }
    }
}

#[test]
fn encrypted_sync_hides_plaintext_rejects_tamper_and_enforces_revocation() {
    use base64::Engine;
    let (cloud, token, lib) = setup_sealed();
    let (va, vb, _, _) = vaults(&lib);
    let (a, b) = (Dev::sealed(&cloud, &token, &lib, "Sida-MacBook-秘", &va), Dev::sealed(&cloud, &token, &lib, "Office-PC-秘", &vb));
    let secrets = ["绝密内容-alpha-7c1f", "机密计划-文件名", "项目X-目录", "blockid-5f0e9a2d", "Sida-MacBook-秘", "Office-PC-秘", "beta-contents-9d2e"];
    let big = "beta-contents-9d2e ".repeat(4_000);
    a.write("项目X-目录/机密计划-文件名.md", "<title>绝密内容-alpha-7c1f</title>\n<p id=\"blockid-5f0e9a2d\">x</p>\n");
    a.write("big.md", &big);
    assert_eq!(a.sync().unwrap().uploaded, ["big.md", "项目X-目录/机密计划-文件名.md"]);
    let first = State::load(&a.state).unwrap().commit;
    assert_eq!(b.sync().unwrap().downloaded, ["big.md", "项目X-目录/机密计划-文件名.md"]);
    a.write("项目X-目录/机密计划-文件名.md", "<title>绝密内容-alpha-7c1f</title>\n<p id=\"blockid-5f0e9a2d\">y</p>\n");
    b.write("新.md", "n");
    a.sync().unwrap();
    let out = b.sync_since().unwrap();
    assert_eq!((out.downloaded, out.uploaded), (vec!["项目X-目录/机密计划-文件名.md".to_string()], vec!["新.md".to_string()]));
    a.sync().unwrap();
    assert_eq!(a.files(), b.files());
    assert!(Dev::new(&cloud, &token, &lib, "Old").sync().is_err());

    let stored = cloud.stored();
    for s in secrets {
        let utf16: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        for form in [s.as_bytes().to_vec(), utf16, base64::engine::general_purpose::STANDARD.encode(s).into_bytes()] {
            assert!(!stored.windows(form.len()).any(|w| w == form.as_slice()), "{s} leaked");
        }
    }
    assert!(!stored.windows(40).any(|w| w == blob_sha(big.as_bytes()).as_bytes()));

    let head = State::load(&a.state).unwrap().commit.unwrap();
    cloud.set_head(&lib, first.as_deref());
    assert!(format!("{:?}", a.sync().unwrap_err()).contains("older version") && b.sync().is_err());
    cloud.set_head(&lib, Some(&head));
    let c = Dev::sealed(&cloud, &token, &lib, "New", &va);
    c.sync().unwrap();
    assert_eq!(c.files(), a.files());
    for (blob, _) in cloud.object_ids().into_iter().filter(|(_, k)| *k == Kind::Blob) { cloud.tamper(&blob) }
    assert!(Dev::sealed(&cloud, &token, &lib, "Newer", &va).sync().is_err());

    let (cloud, token, lib) = setup_sealed();
    let (sa, sb) = (ed25519_dalek::SigningKey::from_bytes(&e2ee::random()), ed25519_dalek::SigningKey::from_bytes(&e2ee::random()));
    let hex = |k: &ed25519_dalek::SigningKey| k.verifying_key().as_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
    let both = [(hex(&sa), true), (hex(&sb), true)];
    let removed = [(hex(&sa), true), (hex(&sb), false)];
    let a0 = Dev::sealed(&cloud, &token, &lib, "Mac", &Arc::new(e2ee::vault::Vault::new(&lib, &[(1, [7; 32])], sa.clone()).unwrap().with_signer_keys(&both)));
    a0.write("x.md", "1");
    a0.sync().unwrap();
    let b = Dev::sealed(&cloud, &token, &lib, "PC", &Arc::new(e2ee::vault::Vault::new(&lib, &[(1, [7; 32])], sb.clone()).unwrap().with_signer_keys(&both)));
    b.sync().unwrap();
    b.write("before.md", "valid before removal");
    b.sync().unwrap();
    let va = Arc::new(e2ee::vault::Vault::new(&lib, &[(1, [7; 32]), (2, [8; 32])], sa).unwrap().with_signer_keys(&removed));
    let a = Dev { root: vfs::TestDir::alias(a0.root.to_path_buf()), state: vfs::TestDir::alias(a0.state.to_path_buf()), remote: device(&cloud, &token, &lib, "Mac").with_vault(va.clone()) };
    a.sync().unwrap();
    assert_eq!(a.files()["before.md"], "valid before removal");
    a.write("x.md", "2");
    a.sync().unwrap();
    assert_eq!(a.files()["x.md"], "2");
    let base = State::load(&a.state).unwrap().commit;
    let mut vb = e2ee::vault::Vault::new(&lib, &[(1, [7; 32]), (2, [8; 32])], sb).unwrap().with_signer_keys(&removed);
    vb.current = 1;
    let b_removed = Dev::sealed(&cloud, &token, &lib, "PC2", &Arc::new(vb));
    let late = b_removed.remote.commit("main", base.as_deref(), &[("late.md".into(), Some(b"from removed".to_vec()))], "x").unwrap();
    a.write("z.md", "mine");
    a.sync().unwrap();
    assert!(!a.files().contains_key("late.md") && a.files()["z.md"] == "mine");
    assert!(a.remote.descends(&State::load(&a.state).unwrap().commit.unwrap(), &late, None).unwrap());
    let phone = Dev::sealed(&cloud, &token, &lib, "Phone", &va);
    phone.sync().unwrap();
    assert!(!phone.files().contains_key("late.md") && phone.files()["z.md"] == "mine");
}

#[test]
fn encrypted_vectors_open_and_hold_no_plaintext() {
    use base64::Engine;
    let path = format!("{SHARED}/e2ee-library.json");
    let b64 = base64::engine::general_purpose::STANDARD;
    let secrets = ["绝密内容-alpha-7c1f", "机密计划-文件名", "项目X-目录", "blockid-5f0e9a2d", "Sida-MacBook-秘", "commit-message-秘"];
    if crate::app_dirs::env_os_any("OH_MY_NOTES_WRITE_E2EE_VECTORS", "OH_MY_NOTE_WRITE_E2EE_VECTORS").is_some() {
        let (cloud, token, lib) = setup_sealed();
        let lib_name = "lib-e2ee-vectors";
        let vault = Arc::new(e2ee::vault::Vault::new(lib_name, &[(1, [0x42; 32])], ed25519_dalek::SigningKey::from_bytes(&[0x24; 32])).unwrap());
        let a = device(&cloud, &token, &lib, "Sida-MacBook-秘").with_vault(vault);
        let mut seen = std::collections::HashSet::new();
        let mut commits = vec![];
        let steps: [Vec<(String, Option<Vec<u8>>)>; 2] = [
            vec![change("项目X-目录/机密计划-文件名.md", Some("<title>绝密内容-alpha-7c1f</title>\n<p id=\"blockid-5f0e9a2d\">x</p>\n")), change("项目X-目录/第二.md", Some("beta 绝密内容-alpha-7c1f"))],
            vec![change("项目X-目录/机密计划-文件名.md", Some("<title>绝密内容-alpha-7c1f</title>\n<p id=\"blockid-5f0e9a2d\">y</p>\n"))],
        ];
        let mut parent: Option<String> = None;
        for ch in steps {
            let c = a.commit("main", parent.as_deref(), &ch, "commit-message-秘").unwrap();
            let id = a.stored_id(&c);
            let mut objects = vec![];
            for (s, k) in cloud.object_ids() { if seen.insert(s.clone()) { objects.push(serde_json::json!([s, k.name(), b64.encode(cloud.object(&s).unwrap().1)])) } }
            objects.sort_by_key(|o| o[1] == "commit");
            commits.push(serde_json::json!({ "commit": id, "parent": parent.as_ref().map(|p| a.stored_id(p)), "objects": objects }));
            parent = Some(c);
        }
        let out = serde_json::json!({ "library": lib_name, "epoch": 1, "key": e2ee::hex(&[0x42; 32]), "secrets": secrets, "commits": commits });
        std::fs::write(&path, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
    }
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let key: [u8; 32] = e2ee::unhex(v["key"].as_str().unwrap()).unwrap().try_into().unwrap();
    let lk = e2ee::keys::LibraryKey::derive(&key, v["library"].as_str().unwrap(), 1);
    let mut all = vec![];
    for c in v["commits"].as_array().unwrap() {
        for o in c["objects"].as_array().unwrap() {
            let bytes = b64.decode(o[2].as_str().unwrap()).unwrap();
            let opened = lk.open_object(o[0].as_str().unwrap(), &bytes).unwrap();
            assert_eq!(opened.kind.name(), o[1].as_str().unwrap());
            all.extend(bytes);
        }
    }
    for s in secrets { assert!(!all.windows(s.len()).any(|w| w == s.as_bytes()), "{s}") }
}

fn key_api(cloud: &Arc<FakeCloud>, token: &str) -> local::Api { local::Api { http: cloud.clone(), base: "https://api.test".into(), token: Some(token.into()), app: "0.0.0/test".into() } }

struct Screen { shown: std::sync::Mutex<Option<String>>, digits: std::sync::Mutex<Option<String>>, agree: bool }
impl Screen {
    fn new(agree: bool) -> Arc<Screen> { Arc::new(Screen { shown: Default::default(), digits: Default::default(), agree }) }
    fn code(&self) -> String { loop { if let Some(c) = self.shown.lock().unwrap().clone() { return c } std::thread::sleep(std::time::Duration::from_millis(20)) } }
}
impl e2ee::account::PairUi for Screen {
    fn show(&self, code: &str) { *self.shown.lock().unwrap() = Some(code.into()) }
    fn confirm(&self, digits: &str) -> bool { *self.digits.lock().unwrap() = Some(digits.into()); self.agree }
}

fn pair(cloud: &Arc<FakeCloud>, token: &str, holder: &mut e2ee::account::Unlocked, id: &str, qr: bool) -> e2ee::account::Unlocked {
    use e2ee::account::{DeviceKeys, Hold, Join, hold, join};
    let (sh, sn) = (Screen::new(true), Screen::new(true));
    let email = cloud.inner_email(token);
    let (c2, t2, sh2, sn2, id2) = (cloud.clone(), cloud.sign_in(&email), sh.clone(), sn.clone(), id.to_string());
    let newcomer = std::thread::spawn(move || {
        let code = sh2.code();
        join(&key_api(&c2, &t2), DeviceKeys::generate(&id2), "New device", if qr { Join::Qr(code) } else { Join::Code(code) }, &*sn2)
    });
    let added = hold(&key_api(cloud, token), holder, if qr { Hold::Qr } else { Hold::Code }, &*sh).unwrap();
    let joined = newcomer.join().unwrap().unwrap();
    assert_eq!(added, id);
    assert_eq!(sh.digits.lock().unwrap().clone(), sn.digits.lock().unwrap().clone(), "both screens show the same digits");
    joined
}

#[test]
fn e2ee_account_pairing_recovery_password_forged_box_and_revocation() {
    use e2ee::account::{DeviceKeys, Hold, Join, hold, join, recover, recover_with_password, setup, unlock};
    let cloud = Arc::new(FakeCloud::new());
    let token = cloud.sign_in("keys@example.com");
    let api = key_api(&cloud, &token);
    let (mut a, rk) = setup(&api, DeviceKeys::generate("dev-Mac"), "Mac").unwrap();
    assert!(setup(&api, DeviceKeys::generate("dev-2"), "Again").is_err());
    assert_eq!((a.device_name("dev-Mac").as_deref(), a.members.devices["dev-Mac"].via, a.has_password()), (Some("Mac"), "device", false));
    assert_eq!(unlock(&api, DeviceKeys::decode(&a.device.encode()).unwrap(), &a.trusted()).unwrap().epoch(), 1);

    let (lib, va) = api.create_encrypted(&a, "机密计划").unwrap();
    assert!(lib.name.is_empty() && a.open_name(&va, lib.meta.as_deref().unwrap()).unwrap() == "机密计划");
    let dev_a = Dev::sealed(&cloud, &token, &lib.id, "Mac", &Arc::new(va));
    dev_a.write("x.md", "from A");
    dev_a.sync().unwrap();

    let mut b = pair(&cloud, &token, &mut a, "dev-PC", true);
    let c = pair(&cloud, &token, &mut a, "dev-Phone", false);
    assert_eq!(b.device_name("dev-PC").as_deref(), Some("New device"));
    let dev_b = Dev::sealed(&cloud, &token, &lib.id, "PC", &Arc::new(b.vault(&api, &lib.id).unwrap()));
    assert_eq!(dev_b.sync().unwrap().downloaded, ["x.md"]);
    let dev_c = Dev::sealed(&cloud, &token, &lib.id, "Phone", &Arc::new(c.vault(&api, &lib.id).unwrap()));
    dev_c.sync().unwrap();
    assert_eq!(dev_c.files()["x.md"], "from A");

    let (sh, sn) = (Screen::new(false), Screen::new(true));
    let (c2, t2, sh2, sn2) = (cloud.clone(), token.clone(), sh.clone(), sn.clone());
    let mitm = std::thread::spawn(move || join(&key_api(&c2, &t2), DeviceKeys::generate("dev-X"), "X", Join::Code(sh2.code()), &*sn2));
    assert!(hold(&api, &mut a, Hold::Code, &*sh).is_err() && mitm.join().unwrap().is_err());
    assert!(!a.members.devices.contains_key("dev-X"));

    let words = rk.code().unwrap().to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l");
    let d = recover(&api, &e2ee::recovery::RecoveryKey::parse(&words).unwrap(), DeviceKeys::generate("dev-Restored"), "Restored").unwrap();
    let dev_d = Dev::sealed(&cloud, &token, &lib.id, "Restored", &Arc::new(d.vault(&api, &lib.id).unwrap()));
    dev_d.sync().unwrap();
    assert_eq!(dev_d.files()["x.md"], "from A");
    assert!(recover(&api, &e2ee::recovery::RecoveryKey::generate(), DeviceKeys::generate("dev-X"), "X").is_err());

    assert!(recover_with_password(&api, "a long enough password", DeviceKeys::generate("dev-X"), "X").is_err());
    assert!(a.set_password(&api, Some("short")).is_err());
    a.set_password(&api, Some("correct horse battery staple")).unwrap();
    assert!(a.has_password() && recover_with_password(&api, "correct horse battery stapler", DeviceKeys::generate("dev-X"), "X").is_err());
    let pw_dev = recover_with_password(&api, "correct horse battery staple", DeviceKeys::generate("dev-Pw"), "Pw").unwrap();
    assert_eq!(pw_dev.epoch(), a.epoch());
    a.refresh(&api).unwrap();
    assert_eq!(a.members.devices["dev-Pw"].via, "password");
    a.set_password(&api, None).unwrap();
    assert!(!a.has_password() && recover_with_password(&api, "correct horse battery staple", DeviceKeys::generate("dev-Y"), "Y").is_err());

    a.revoke(&api, "dev-Phone").unwrap();
    assert_eq!(a.epoch(), 2);
    let va2 = Arc::new(a.vault(&api, &lib.id).unwrap());
    assert_eq!(va2.current, 2);
    let dev_a = Dev { remote: device(&cloud, &token, &lib.id, "Mac").with_vault(va2), ..dev_a };
    dev_a.write("x.md", "after C left");
    dev_a.sync().unwrap();
    b.refresh(&api).unwrap();
    let dev_b = Dev { remote: device(&cloud, &token, &lib.id, "PC").with_vault(Arc::new(b.vault(&api, &lib.id).unwrap())), ..dev_b };
    dev_b.sync().unwrap();
    assert_eq!(dev_b.files()["x.md"], "after C left");
    assert!(unlock(&api, DeviceKeys::decode(&c.device.encode()).unwrap(), &c.trusted()).is_err() && c.vault(&api, &lib.id).is_err() && dev_c.sync().is_err());
    let base = State::load(&dev_a.state).unwrap().commit;
    let _ = dev_c.remote.commit("main", base.as_deref(), &[("y.md".into(), Some(b"c".to_vec()))], "x");
    assert!(dev_b.sync().is_err() || !dev_b.files().contains_key("y.md"));

    let evil_token = cloud.sign_in("evil@example.com");
    let evil_api = key_api(&cloud, &evil_token);
    let dk = DeviceKeys::generate("dev-Mac");
    let pk = dk.public();
    let (ea, _) = setup(&evil_api, dk, "Mac").unwrap();
    let forged = api::KeyBox { epoch: 1, recipient: pk.fingerprint(), sealed: e2ee::b64::enc(&e2ee::xwing::seal_to(&pk, "root 1", &[9u8; 32])) };
    e2ee::account::KeyService::put_key_boxes(&evil_api, &[forged], &[]).unwrap();
    assert!(unlock(&evil_api, DeviceKeys::decode(&ea.device.encode()).unwrap(), &ea.trusted()).err().unwrap().0.contains("isn't the one the device log names"));
}
