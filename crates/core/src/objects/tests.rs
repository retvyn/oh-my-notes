use super::*;
use crate::remote::cloud::object::{encode_tree, object_sha};

struct Dir(crate::vfs::TestDir);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = crate::vfs::TestDir::new(&format!("omn-objects-{name}"));
        std::fs::create_dir_all(d.join(".ohmynote")).unwrap();
        Dir(d)
    }
    fn store(&self, device: &str) -> Objects { Objects::at(&self.0, &self.0.join(".ohmynote"), device, &format!("{device}'s Mac")) }
    fn write(&self, rel: &str, s: &str) { let p = self.0.join(rel); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, s).unwrap() }
}
impl Objects {
    fn files_at(&self, commit: &str) -> Vec<String> {
        let mut out = vec![];
        crate::remote::cloud::object::walk(&self.commit(commit).unwrap().tree, "", &|s: &str| self.tree(s).map_err(|e| crate::remote::Error::Other(e.to_string())), &mut out).unwrap();
        out.into_iter().map(|(p, _)| p).collect()
    }
}
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

const MIN: u64 = 60_000;

#[test]
fn objects_are_the_clouds_and_checked_when_read() {
    let d = Dir::new("put");
    let o = d.store("a");
    let sha = o.put(Kind::Blob, b"hello").unwrap();
    assert_eq!(sha, crate::sync_base::blob_sha(b"hello"));
    assert_eq!(o.get(&sha), Some((Kind::Blob, b"hello".to_vec())));
    let t = encode_tree(&[Item::file("a.md", sha.clone(), 5, None)]);
    assert_eq!(o.put(Kind::Tree, &t).unwrap(), object_sha(Kind::Tree, &t));
    let p = d.0.join(".ohmynote/objects").join(&sha[..2]).join(&sha[2..]);
    std::fs::write(&p, miniz_oxide::deflate::compress_to_vec_zlib(b"blob 5\0hellO", 6)).unwrap();
    assert_eq!(o.get(&sha), None);
    assert!(o.get("nope").is_none());
}

#[test]
fn saves_of_a_stretch_are_one_commit_and_the_next_stretch_another() {
    let d = Dir::new("record");
    let o = d.store("a");
    d.write("a.md", "one");
    d.write("dir/b.md", "bee");
    o.note(["a.md", "dir/b.md", ".ohmynote/objects/xx", ".ohmynote/history/x/1.xml"]).unwrap();
    assert_eq!(o.head_file(None).pending.len(), 2);
    assert_eq!(o.commit_pending(&|_| "".into(), 500).unwrap(), None);
    let base = o.baseline(&[], 0).unwrap().unwrap();
    assert_eq!(o.baseline(&[], 0).unwrap(), None);
    let first = o.commit_pending(&|_| "".into(), 1000).unwrap().unwrap();
    assert!(o.head_file(None).pending.is_empty());
    assert_eq!(o.commit_pending(&|_| "".into(), 2000).unwrap(), None);
    d.write("a.md", "two");
    o.note(["a.md"]).unwrap();
    let amended = o.commit_pending(&|_| "".into(), 1000 + MIN).unwrap().unwrap();
    assert_ne!(amended, first);
    let c = o.commit(&amended).unwrap();
    assert_eq!((c.parent.clone(), c.time), (Some(base), 1000));
    assert_eq!(o.log().len(), 2);
    d.write("a.md", "three");
    o.note(["a.md"]).unwrap();
    let next = o.commit_pending(&|_| "".into(), 1000 + 10 * MIN).unwrap().unwrap();
    assert_eq!(o.commit(&next).unwrap().parent.as_deref(), Some(amended.as_str()));
    d.write("a.md", "four");
    o.note(["a.md"]).unwrap();
    let agent = o.commit_pending(&|_| "Oh-My-Note-By: Codex\tr1\ta.md\n".into(), 1000 + 11 * MIN).unwrap().unwrap();
    assert_eq!(o.commit(&agent).unwrap().parent.as_deref(), Some(next.as_str()));
    o.seal().unwrap();
    d.write("a.md", "five");
    o.note(["a.md"]).unwrap();
    let sealed = o.commit_pending(&|_| "Oh-My-Note-By: Codex\tr1\ta.md\n".into(), 1000 + 12 * MIN).unwrap().unwrap();
    assert_eq!(o.commit(&sealed).unwrap().parent.as_deref(), Some(agent.as_str()));
    o.note(["a.md"]).unwrap();
    assert_eq!(o.commit_pending(&|_| "x".into(), 1000 + 30 * MIN).unwrap(), None);
    assert_eq!(o.log().len(), 5);
}

#[test]
fn an_agents_round_is_one_commit_whatever_files_it_writes() {
    let d = Dir::new("agent");
    let o = d.store("a");
    o.baseline(&[], 0).unwrap();
    let by = |ps: &[String]| format!("Oh-My-Note-By: Codex\tr1\t{}\n", ps.join("\t"));
    d.write("a.md", "a");
    o.note(["a.md"]).unwrap();
    let c1 = o.commit_pending(&by, MIN).unwrap().unwrap();
    d.write("b.md", "b");
    o.note(["b.md"]).unwrap();
    let c2 = o.commit_pending(&by, 2 * MIN).unwrap().unwrap();
    let c = o.commit(&c2).unwrap();
    assert_eq!(c.parent, o.commit(&c1).unwrap().parent);
    assert_eq!(c.message, "Oh-My-Note-By: Codex\tr1\ta.md\tb.md\n");
}

#[test]
fn the_baseline_names_files_by_id_and_keeps_contents_once_they_change() {
    let d = Dir::new("baseline");
    let o = d.store("a");
    d.write("a.md", "old");
    let sha = crate::sync_base::blob_sha(b"old");
    let base = o.baseline(&[("a.md".into(), sha.clone(), 3), (".ohmynote/objects/x".into(), "f".repeat(40), 1)], 0).unwrap().unwrap();
    assert_eq!(o.files_at(&base), ["a.md"]);
    assert!(!o.has(&sha));
    o.keep(b"old").unwrap();
    d.write("a.md", "new");
    o.note(["a.md"]).unwrap();
    o.commit_pending(&|_| "".into(), MIN).unwrap().unwrap();
    assert_eq!(o.blob(&sha, None).as_deref(), Some(&b"old"[..]));
    let b = d.store("b");
    assert_eq!(b.baseline(&[], 0).unwrap(), None);
    d.write("b.md", "b");
    b.note(["b.md"]).unwrap();
    let cb = b.commit_pending(&|_| "".into(), 2 * MIN).unwrap().unwrap();
    assert_eq!(b.commit(&cb).unwrap().parent, o.head());
    assert_eq!(b.files_at(&cb), ["a.md", "b.md"]);
}

#[test]
fn removals_folders_and_big_files() {
    let d = Dir::new("remove");
    let o = d.store("a");
    o.baseline(&[], 0).unwrap();
    d.write("x/y/z.md", "deep");
    d.write("big.bin", &"b".repeat((BLOB_LIMIT + 1) as usize));
    o.note(["x/y/z.md", "big.bin"]).unwrap();
    let c1 = o.commit_pending(&|_| "".into(), 0).unwrap().unwrap();
    let big = crate::sync_base::blob_sha(&std::fs::read(d.0.join("big.bin")).unwrap());
    assert!(!o.has(&big));
    assert!(o.blob(&big, Some("big.bin")).is_some());
    std::fs::remove_dir_all(d.0.join("x")).unwrap();
    o.note(["x/y/z.md"]).unwrap();
    let c2 = o.commit_pending(&|_| "".into(), 10 * MIN).unwrap().unwrap();
    let tree = o.commit(&c2).unwrap().tree;
    assert!(o.item_at(&tree, "x/y/z.md").is_none());
    assert_eq!(o.tree(&tree).unwrap().iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["big.bin"]);
    assert!(o.item_at(&o.commit(&c1).unwrap().tree, "x/y/z.md").is_some());
}

#[test]
fn every_devices_line_reads_as_one_history() {
    let d = Dir::new("devices");
    let (a, b) = (d.store("a"), d.store("b"));
    let base = a.baseline(&[], 0).unwrap().unwrap();
    d.write("a.md", "from a");
    a.note(["a.md"]).unwrap();
    let ca = a.commit_pending(&|_| "".into(), 1000).unwrap().unwrap();
    d.write("b.md", "from b");
    b.note(["b.md"]).unwrap();
    let cb = b.commit_pending(&|_| "".into(), 2000).unwrap().unwrap();
    a.name(&ca, Some("初稿")).unwrap();
    let log: Vec<String> = a.log().into_iter().map(|(s, _)| s).collect();
    assert_eq!(log, [base.clone(), ca.clone(), cb.clone()]);
    assert_eq!(b.names().get(&ca).map(String::as_str), Some("初稿"));
    assert_eq!(a.heads().iter().map(|(id, h)| (id.as_str(), h.head.clone())).collect::<Vec<_>>(), [("a", Some(ca)), ("b", Some(cb))]);
    let missing = "0".repeat(40);
    std::fs::write(d.0.join(".ohmynote/objects/heads/c.json"), format!("{{\"head\":\"{missing}\"}}")).unwrap();
    assert_eq!(a.log().len(), 3);
}

#[test]
fn commits_in_one_millisecond_keep_their_order() {
    let d = Dir::new("same-ms");
    let o = d.store("a");
    let mut line = vec![o.baseline(&[], 0).unwrap().unwrap()];
    for i in 0..5 {
        d.write("a.md", &format!("v{i}"));
        o.note(["a.md"]).unwrap();
        line.push(o.commit_pending(&|_| "".into(), 0).unwrap().unwrap());
        o.seal().unwrap();
    }
    assert_eq!(o.log().into_iter().map(|(s, _)| s).collect::<Vec<_>>(), line);
}

#[test]
fn the_history_reads_as_a_past() {
    use crate::git_export::Source;
    use crate::history_ops::Past;
    let d = Dir::new("past");
    let o = d.store("a");
    let base = o.baseline(&[], 0).unwrap().unwrap();
    d.write("a.md", "v1");
    o.note(["a.md"]).unwrap();
    let c1 = o.commit_pending(&|_| "".into(), 1).unwrap().unwrap();
    d.write("b.md", "other");
    o.note(["b.md"]).unwrap();
    let c2 = o.commit_pending(&|_| "".into(), 10 * MIN).unwrap().unwrap();
    d.write("a.md", "v2");
    o.note(["a.md"]).unwrap();
    let c3 = o.commit_pending(&|_| "Oh-My-Note-By: Claude Code\tr\ta.md\n".into(), 20 * MIN).unwrap().unwrap();
    std::fs::remove_file(d.0.join("a.md")).unwrap();
    o.note(["a.md"]).unwrap();
    let c4 = o.commit_pending(&|_| "".into(), 30 * MIN).unwrap().unwrap();
    let cs = o.commits().unwrap();
    assert_eq!(cs.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), [base, c1.clone(), c2.clone(), c3.clone(), c4.clone()]);
    assert_eq!(cs[3].author, "Claude Code");
    assert_eq!(o.files(&c2).unwrap().keys().cloned().collect::<Vec<_>>(), ["a.md", "b.md"]);
    assert_eq!(Past::changed(&o, Some(&c2), &c3).unwrap(), ["a.md"]);
    assert_eq!(Past::changed(&o, None, &c2).unwrap(), ["a.md", "b.md"]);
    let v = o.versions("a.md").unwrap();
    assert_eq!(v.iter().map(|v| v.commit.clone()).collect::<Vec<_>>(), [c4.clone(), c3.clone(), c1.clone()]);
    assert_eq!(v[0].sha, None);
    let v2 = v[1].sha.clone().unwrap();
    assert_eq!(Past::blob(&o, &v2).unwrap().as_deref(), Some(&b"v2"[..]));
    assert_eq!(o.blob_at(&c2, "a.md").unwrap(), v[2].sha);
    assert_eq!(o.blobs(&[v2.clone(), "f".repeat(40)]).unwrap().len(), 1);
}

#[test]
#[ignore]
fn baseline_of_a_big_folder() {
    let Some(root) = crate::app_dirs::env_var("OH_MY_NOTES_OBJECTS_BENCH", "OH_MY_NOTE_OBJECTS_BENCH") else { return };
    let root = PathBuf::from(root);
    let d = Dir::new("bench");
    let o = Objects::at(&root, &d.0.join(".ohmynote"), "bench", "bench");
    super::live::background();
    let t = std::time::Instant::now();
    let files = super::live::scan(&root, &|| false).unwrap();
    let scanned = t.elapsed();
    o.baseline(&files, 0).unwrap();
    eprintln!("{} files: scan {scanned:?}, baseline {:?}, store {} bytes", files.len(), t.elapsed() - scanned, usage(&d.0.join(".ohmynote")));
}

#[test]
fn a_sync_drives_copy_of_an_object_reads_and_is_cleared() {
    let d = Dir::new("copies");
    let o = d.store("a");
    o.baseline(&[], 0).unwrap();
    d.write("a.md", "one");
    o.note(["a.md"]).unwrap();
    let c = o.commit_pending(&|_| "".into(), MIN).unwrap().unwrap();
    let sha = crate::sync_base::blob_sha(b"one");
    let p = d.0.join(".ohmynote/objects").join(&sha[..2]).join(&sha[2..]);
    let copy = p.with_file_name(format!("{} 2", &sha[2..]));
    std::fs::rename(&p, &copy).unwrap();
    assert_eq!(o.blob(&sha, None).as_deref(), Some(&b"one"[..]));
    assert!(o.readable(&sha, "elsewhere.md"));
    std::fs::copy(&copy, &p).unwrap();
    o.prune(0, 10 * MIN).unwrap();
    assert!(p.exists() && !copy.exists());
    assert_eq!(o.versions_of("a.md")[0].commit, c);
}

#[test]
fn object_prune_keeps_everything_when_unlimited_and_prunes_by_age_when_configured() {
    let d = Dir::new("retention");
    let o = d.store("a");
    let day = crate::versions::DAY_MS;
    let now = 1_700_000_000_000 + 60 * day;
    o.baseline(&[], now - 50 * day).unwrap();
    let mut commits = vec![];
    for (i, age) in [45u64, 35, 20, 5, 1].into_iter().enumerate() {
        d.write("a.md", &format!("v{i}"));
        o.note(["a.md"]).unwrap();
        let c = o.commit_pending(&|_| "".into(), now - age * day).unwrap().unwrap();
        o.seal().unwrap();
        commits.push(c);
    }
    o.name(&commits[1], Some("milestone")).unwrap();
    assert_eq!(o.prune(0, now).unwrap(), 0);
    assert_eq!(o.versions_of("a.md").iter().filter(|v| o.readable(v.sha.as_deref().unwrap(), &v.path)).count(), 5);
    assert!(o.prune(7, now).unwrap() > 0);
    let kept: Vec<String> = o.versions_of("a.md").into_iter()
        .filter_map(|v| o.blob(v.sha.as_deref()?, Some(&v.path)).map(|b| String::from_utf8(b).unwrap()))
        .collect();
    assert_eq!(kept, ["v4", "v3", "v1"]);
}
