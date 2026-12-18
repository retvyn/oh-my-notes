use fdl_core::model::*;
use fdl_core::store::Store;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/compat/obsidian");

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() { copy(&src, &dst) } else { std::fs::copy(&src, &dst).unwrap(); }
    }
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if rel == ".ohmynote" { continue }
            if p.is_dir() { walk(root, &p, out) } else { out.insert(rel, std::fs::read(&p).unwrap()); }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn vault(name: &str) -> fdl_core::vfs::TestDir {
    let dir = fdl_core::vfs::TestDir::new(&format!("fdl-compat-obsidian-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&Path::new(FIXTURE).join("vault"), &dir);
    dir
}

fn pages(s: &mut Store) -> Vec<(String, PathBuf)> {
    let mut out: Vec<_> = s.list().into_iter().filter_map(|e| s.file_path(&e.id).filter(|p| p.extension().is_some_and(|x| x == "md")).map(|p| (e.id, p))).collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

#[test]
fn opening_and_saving_unchanged_pages_changes_no_byte() {
    let dir = vault("untouched");
    let before = files(&dir);
    let mut s = Store::open_at(dir.to_path_buf()).unwrap();
    let pages = pages(&mut s);
    assert_eq!(pages.len(), 9, "{pages:?}");
    for (id, _) in &pages {
        let doc = s.load_for_edit(id, false).unwrap();
        s.save(id, &doc).unwrap();
    }
    drop(s);
    let after = files(&dir);
    assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>());
    for (k, v) in &before { assert!(after[k] == *v, "{k} changed:\n{}", String::from_utf8_lossy(&after[k])); }
    let mut top: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect();
    top.sort();
    assert_eq!(top, [".obsidian", ".ohmynote"]);
    let _ = std::fs::remove_dir_all(&dir);
}

fn type_everywhere(bs: &mut [Block]) {
    for b in bs {
        type_everywhere(&mut b.children);
        if let BlockKind::Table(t) = &mut b.kind { for c in t.rows.iter_mut().flatten() { type_everywhere(&mut c.blocks); } }
        if !b.kind.has_text() || b.text.is_empty() || b.text.text.chars().count() == 1 && b.text.runs.iter().any(|r| r.marks.inline.is_some()) { continue }
        let m = b.text.spans().last().map(|(_, m)| Marks { link: None, code: false, inline: None, ..m.clone() }).unwrap_or_default();
        b.text.push(" Z", m);
    }
}

#[test]
fn an_edit_to_every_block_changes_only_what_the_matrix_lists() {
    let dir = vault("edited");
    let before = files(&dir);
    let mut s = Store::open_at(dir.to_path_buf()).unwrap();
    for (id, _) in pages(&mut s) {
        let mut doc = s.load_for_edit(&id, false).unwrap();
        type_everywhere(&mut doc.blocks);
        s.save(&id, &doc).unwrap();
    }
    drop(s);
    let after = files(&dir);
    let obsidian_before: BTreeMap<_, _> = before.iter().filter(|(k, _)| k.starts_with(".obsidian/")).collect();
    let obsidian_after: BTreeMap<_, _> = after.iter().filter(|(k, _)| k.starts_with(".obsidian/")).collect();
    assert!(!obsidian_before.is_empty(), "fixture must include .obsidian/ files");
    assert_eq!(obsidian_before, obsidian_after, ".obsidian/ files must stay byte-identical after edit and save");
    let expected = Path::new(FIXTURE).join("expected");
    let bless = std::env::var_os("FDL_BLESS").is_some();
    for (k, v) in &after {
        if !k.ends_with(".md") { assert!(before.get(k) == Some(v), "{k} changed"); continue }
        let want = expected.join(k);
        if bless { std::fs::create_dir_all(want.parent().unwrap()).unwrap(); std::fs::write(&want, v).unwrap(); continue }
        let want = std::fs::read(&want).unwrap_or_else(|_| panic!("no expected/{k}: run with FDL_BLESS=1"));
        assert!(*v == want, "{k}:\n{}", String::from_utf8_lossy(v));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
