use fdl_core::docxml;
use fdl_core::model::*;
use fdl_core::paste::html_to_blocks_in;
use fdl_core::siyuan::zip;
use fdl_core::store::Store;
use fdl_core::table::{self, Base, FieldType};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/compat/notion");

fn unpack_fixture(zip_name: &str, tag: &str) -> fdl_core::vfs::TestDir {
    let dir = fdl_core::vfs::TestDir::new(&format!("fdl-compat-notion-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = std::fs::read(Path::new(FIXTURE).join(zip_name)).unwrap();
    zip::unpack(&bytes, &dir).unwrap();
    dir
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

fn walk_blocks<'a>(blocks: &'a [Block], out: &mut Vec<&'a Block>) {
    for b in blocks {
        out.push(b);
        walk_blocks(&b.children, out);
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                if !cell.is_covered() {
                    walk_blocks(&cell.blocks, out);
                }
            }
        }
    }
}

fn md_pages(s: &mut Store) -> Vec<(String, PathBuf)> {
    let mut out: Vec<_> = s.list().into_iter()
        .filter_map(|e| s.file_path(&e.id).filter(|p| p.extension().is_some_and(|x| x == "md")).map(|p| (e.id, p)))
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

fn html_pages(s: &mut Store) -> Vec<(String, PathBuf)> {
    let mut out: Vec<_> = s.list().into_iter()
        .filter_map(|e| s.file_path(&e.id).filter(|p| p.extension().is_some_and(|x| x == "html")).map(|p| (e.id, p)))
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

#[test]
fn notion_markdown_csv_export_opens_parses_and_saves_unchanged_without_diff() {
    let dir = unpack_fixture("export-markdown-csv.zip", "md");
    let before = files(&dir);
    assert_eq!(before.keys().filter(|k| k.ends_with(".md")).count(), 9);
    assert_eq!(before.keys().filter(|k| k.ends_with(".csv")).count(), 4);
    assert!(before.keys().any(|k| k.ends_with("/omn-test.png")));

    let mut s = Store::open_at(dir.to_path_buf()).unwrap();
    let pages = md_pages(&mut s);
    assert_eq!(pages.len(), 9, "{pages:?}");

    let mut saw_root = false;
    let mut saw_han_row = false;
    let mut saw_sub_sub = false;
    for (id, path) in &pages {
        let name = path.file_name().unwrap().to_string_lossy();
        let doc = s.load_for_edit(id, false).unwrap();
        let plain = doc.plain_text();
        let mut all = vec![];
        walk_blocks(&doc.blocks, &mut all);

        if name.starts_with("Oh My Note compat test") {
            saw_root = true;
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Heading { level: 1, .. }) && b.text.text.contains("一级标题")));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Heading { level: 2, .. }) && b.text.text.contains("二级标题")));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Heading { level: 3, .. }) && b.text.text.contains("三级标题")));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.bold)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.italic)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.strike)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.code)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.link.as_deref() == Some("https://example.com/"))));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Bullet)
                && b.children.iter().any(|c| matches!(c.kind, BlockKind::Bullet)
                    && c.children.iter().any(|g| matches!(g.kind, BlockKind::Bullet) && g.text.text.contains("Cherry")))));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Ordered { .. }) && b.text.text.contains("Step one")));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Todo { done: true }) && b.text.text.contains("Done task")));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Todo { done: false }) && b.text.text.contains("Open task")));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Quote)));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Divider)));
            assert!(all.iter().any(|b| matches!(&b.kind, BlockKind::Code { lang, .. } if lang.eq_ignore_ascii_case("python")) && b.text.text.contains("def greet")));
            assert!(all.iter().any(|b| matches!(&b.kind, BlockKind::Code { lang, .. } if lang.eq_ignore_ascii_case("mermaid")) && b.text.text.contains("graph TD")));
            assert!(all.iter().any(|b| matches!(&b.kind, BlockKind::Table(t) if t.rows.len() == 3 && t.ncols() == 3)));
            for needle in ["韩梅梅", "Li Lei", "同步块 Synced block", "提示 Tip", "a^2+b^2=c^2", "E = mc^2", "Shanghai", "omn-test.png"] {
                assert!(plain.contains(needle), "{needle:?} missing from root markdown");
            }
            let png = before.iter().find(|(k, _)| k.ends_with("/omn-test.png")).unwrap().1;
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        } else if name.starts_with("韩梅梅 Han Meimei") {
            saw_han_row = true;
            assert!(plain.contains("这是数据库行「韩梅梅」页面里的正文"), "{plain}");
        } else if name.starts_with("孙页面 Sub-subpage") {
            saw_sub_sub = true;
            assert!(plain.contains("嵌套两层的虚构页面"), "{plain}");
        }
        s.save(id, &doc).unwrap();
    }
    assert!(saw_root && saw_han_row && saw_sub_sub);
    drop(s);

    let after = files(&dir);
    assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>());
    for (k, v) in &before {
        assert_eq!(after[k], *v, "{k} changed after unchanged save");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn notion_csv_databases_parse_and_import_cleanly() {
    for (zip_name, expected_csvs) in [("export-markdown-csv.zip", 4usize), ("export-html.zip", 2usize)] {
        let dir = unpack_fixture(zip_name, if expected_csvs == 4 { "csv-md" } else { "csv-html" });
        let all = files(&dir);
        let csvs: Vec<(&String, &Vec<u8>)> = all.iter().filter(|(k, _)| k.ends_with(".csv")).collect();
        assert_eq!(csvs.len(), expected_csvs, "{zip_name}");

        let mut base = Base::default();
        let mut saw_people = 0usize;
        let mut saw_cities = 0usize;
        for (rel, bytes) in csvs {
            let text = String::from_utf8(bytes.clone()).unwrap();
            let rows = table::csv::parse(&text, ',');
            if rel.contains("人物 People") {
                saw_people += 1;
                assert_eq!(rows.len(), 5, "{rel}: {rows:?}");
                assert_eq!(rows[0].len(), 11, "{rel}: {:?}", rows[0]);
                assert_eq!(rows[0][0], "Name");
                let multi_col = rows[0].iter().position(|h| h == "Multi-select").unwrap();
                let formula_col = rows[0].iter().position(|h| h == "Formula").unwrap();
                let date_col = rows[0].iter().position(|h| h == "Date").unwrap();
                let han = rows.iter().find(|r| r[0] == "韩梅梅 Han Meimei").unwrap();
                assert_eq!(han[multi_col], "写作, 阅读");
                assert_eq!(han[date_col], "December 1, 2026");
                assert_eq!(han[formula_col], "24");

                let imported = table::csv::import(&mut base, rel, &text);
                assert_eq!(imported.fields.len(), 11);
                assert_eq!(imported.records.len(), 4);
                let num_field = imported.fields.iter().find(|f| f.name == "Number").unwrap();
                assert_eq!(num_field.ty, FieldType::Number);
                let formula_field = imported.fields.iter().find(|f| f.name == "Formula").unwrap();
                assert_eq!(formula_field.ty, FieldType::Number);
                let url_field = imported.fields.iter().find(|f| f.name == "URL").unwrap();
                assert_eq!(url_field.ty, FieldType::Url);
                let check_field = imported.fields.iter().find(|f| f.name == "Checkbox").unwrap();
                assert_eq!(check_field.name, "Checkbox");
                base.tables.push(imported);
            } else if rel.contains("城市 Cities") {
                saw_cities += 1;
                assert_eq!(rows, vec![vec!["Name"], vec!["北京 Beijing"], vec!["上海 Shanghai"]]);
                let imported = table::csv::import(&mut base, rel, &text);
                assert_eq!(imported.fields.len(), 1);
                assert_eq!(imported.records.len(), 2);
                base.tables.push(imported);
            }
        }
        assert!(saw_people >= 1 && saw_cities >= 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn notion_html_export_opens_read_only_and_converts_via_html_paste() {
    let dir = unpack_fixture("export-html.zip", "html");
    let before = files(&dir);
    assert_eq!(before.keys().filter(|k| k.ends_with(".html")).count(), 9);
    assert!(before.keys().any(|k| k.ends_with("/omn-test.png")));

    let mut s = Store::open_at(dir.to_path_buf()).unwrap();
    let pages = html_pages(&mut s);
    assert_eq!(pages.len(), 9, "{pages:?}");

    let mut saw_root = false;
    for (id, path) in &pages {
        assert!(s.is_html(id) && s.is_read_only_file(id), "{}", path.display());
        let html = std::fs::read_to_string(path).unwrap();
        let blocks = html_to_blocks_in(&html, path.parent());
        assert!(!blocks.is_empty(), "{}", path.display());
        let doc = Document { title: RichText::plain(path.file_stem().unwrap().to_string_lossy()), blocks, ..Default::default() };
        let xml = docxml::serialize(&doc);
        let round = docxml::parse(&xml).unwrap();
        assert_eq!(docxml::serialize(&round), xml, "unstable docxml round-trip for {}", path.display());

        let name = path.file_name().unwrap().to_string_lossy();
        if name.starts_with("Oh My Note compat test") {
            saw_root = true;
            let mut all = vec![];
            walk_blocks(&doc.blocks, &mut all);
            let plain = doc.plain_text();
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Heading { .. }) && b.text.text.contains("一级标题")));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Heading { .. }) && b.text.text.contains("二级标题")));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Heading { .. }) && b.text.text.contains("三级标题")));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.bold)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.italic)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.strike)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.code)));
            assert!(all.iter().any(|b| b.text.runs.iter().any(|r| r.marks.link.as_deref() == Some("https://example.com/"))));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Bullet)));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Ordered { .. })));
            assert!(all.iter().any(|b| matches!(b.kind, BlockKind::Quote)));
            assert!(all.iter().any(|b| matches!(&b.kind, BlockKind::Code { .. }) && b.text.text.contains("def greet")));
            assert!(all.iter().any(|b| matches!(&b.kind, BlockKind::Code { .. }) && b.text.text.contains("graph TD")));
            assert!(all.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, .. } if src.contains("omn-test.png"))));
            assert!(all.iter().any(|b| matches!(&b.kind, BlockKind::Table(_))));
            for needle in ["韩梅梅", "Li Lei", "同步块 Synced block", "左栏 Left column", "右栏 Right column", "提示 Tip", "95", "88"] {
                assert!(plain.contains(needle), "{needle:?} missing from root html");
            }
        }
    }
    assert!(saw_root);
    let _ = std::fs::remove_dir_all(&dir);
}
