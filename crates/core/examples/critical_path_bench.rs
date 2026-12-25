use fdl_core::doc_crypto::{self, DocContext, KdfParams};
use fdl_core::editor::core::{Core, Pos, Selection};
use fdl_core::editor::vim::{VimKey, VimMode, VimState};
use fdl_core::markdown;
use fdl_core::model::{Block, BlockKind, Document, Marks, RichText};
use fdl_core::spreadsheet;
use fdl_core::store::Store;
use fdl_core::table::{self, Base, Doc as TableDoc, Value};
use fdl_core::zip_io;
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct CountingAlloc;

static TRACK: AtomicBool = AtomicBool::new(false);
static ALLOC_OPS: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            ALLOC_OPS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

struct Stats {
    us_p50: f64,
    us_p95: f64,
    alloc_p50: u64,
    bytes_p50: u64,
}

fn measure<F: FnMut(usize)>(iters: usize, warmup: usize, mut f: F) -> Stats {
    for i in 0..warmup {
        f(i);
    }
    let mut us = Vec::with_capacity(iters);
    let mut ops = Vec::with_capacity(iters);
    let mut bytes = Vec::with_capacity(iters);
    for i in 0..iters {
        ALLOC_OPS.store(0, Ordering::Relaxed);
        ALLOC_BYTES.store(0, Ordering::Relaxed);
        let t0 = Instant::now();
        TRACK.store(true, Ordering::Relaxed);
        f(warmup + i);
        TRACK.store(false, Ordering::Relaxed);
        let dt = t0.elapsed().as_secs_f64() * 1e6;
        us.push(dt);
        ops.push(ALLOC_OPS.load(Ordering::Relaxed));
        bytes.push(ALLOC_BYTES.load(Ordering::Relaxed));
    }
    us.sort_by(f64::total_cmp);
    ops.sort_unstable();
    bytes.sort_unstable();
    let idx = |q: f64| ((us.len().saturating_sub(1) as f64) * q).round() as usize;
    Stats {
        us_p50: us[idx(0.50)],
        us_p95: us[idx(0.95)],
        alloc_p50: ops[idx(0.50)],
        bytes_p50: bytes[idx(0.50)],
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let p = std::env::temp_dir().join(format!("omn-cbench-{tag}-{}-{ns}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    p
}

fn synthetic_large_doc(blocks_target: usize) -> Document {
    let mut blocks = Vec::with_capacity(blocks_target);
    let para = "产品知识库系统在大型文档编辑与长文本排版场景下需要保持稳定帧率。This paragraph mixes English text and 中文内容 to exercise ASCII and Unicode paths in search, navigation, and RichText.";
    for i in 0..blocks_target {
        if i % 13 == 0 {
            blocks.push(Block::new(
                BlockKind::Heading { level: if i % 26 == 0 { 1 } else { 2 }, seq_auto: false },
                RichText::plain(format!("Section {i} 章节标题")),
            ));
        } else if i % 13 == 12 {
            blocks.push(Block::new(
                BlockKind::code("Rust"),
                RichText::plain(format!("fn sec_{i}(n: usize) -> usize {{ n + {i} }}")),
            ));
        } else {
            let mut rt = RichText::default();
            let s = format!("{para} [B{i}]");
            if i % 4 == 0 {
                let mut split = s.len() / 2;
                while !s.is_char_boundary(split) { split -= 1; }
                rt.push(&s[..split], Marks::default());
                rt.push(&s[split..], Marks { bold: true, ..Marks::default() });
            } else {
                rt = RichText::plain(s);
            }
            let kind = match i % 13 {
                3 => BlockKind::Bullet,
                7 => BlockKind::Ordered { seq: None },
                _ => BlockKind::Text,
            };
            blocks.push(Block::new(kind, rt));
        }
    }
    Document { title: RichText::plain("Critical Path Benchmark Doc"), blocks, ..Default::default() }
}

fn make_xlsx(rows: usize) -> Vec<u8> {
    let mut sheet = String::with_capacity(rows * 96);
    sheet.push_str(r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#);
    for r in 1..=rows {
        sheet.push_str(&format!(
            r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>Item {r}</t></is></c><c r="B{r}"><v>{r}</v></c><c r="C{r}" t="inlineStr"><is><t>Status {r}</t></is></c><c r="D{r}"><v>{}.5</v></c></row>"#,
            r * 3
        ));
    }
    sheet.push_str("</sheetData></worksheet>");
    zip_io::pack_bytes(|z| {
        z.add_bytes("[Content_Types].xml", br#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#, 0)?;
        z.add_bytes("xl/workbook.xml", br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#, 0)?;
        z.add_bytes("xl/_rels/workbook.xml.rels", br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#, 0)?;
        z.add_bytes("xl/worksheets/sheet1.xml", sheet.as_bytes(), 0)?;
        Ok(())
    }).unwrap()
}

fn main() {
    let json = std::env::args().any(|a| a == "--json");
    let mut results: Vec<(&str, Stats)> = Vec::new();

    let dir_store = temp_dir("store");
    for i in 0..800usize {
        fs::write(
            dir_store.join(format!("note-{i:04}.md")),
            format!("# Note {i}\n\nBody paragraph for note {i} mentioning benchmark target {}.\n", i % 17),
        ).unwrap();
    }
    let mut store = Store::open_library(dir_store.clone()).unwrap();
    let entries = store.list();
    let sample_ids: Vec<String> = entries.iter().take(200).map(|e| e.id.clone()).collect();
    let st = measure(10, 2, |_| {
        let mut locked = 0usize;
        for id in &sample_ids {
            if store.lock_of(id).is_some() {
                locked += 1;
            }
        }
        std::hint::black_box(locked);
    });
    results.push(("store_lock_of_200x800", st));

    let edit_path = dir_store.join("note-0001.md");
    let st = measure(8, 2, |iter| {
        fs::write(&edit_path, format!("# Note 1\n\nUpdated body iteration {iter} with extra words {iter}.\n")).unwrap();
        let list = store.list();
        std::hint::black_box(list.len());
    });
    results.push(("store_relist_1edit_800", st));

    let st = measure(15, 2, |_| {
        let mut m = fdl_core::find::PlainMatcher::new("target 7");
        let mut hits = 0usize;
        for e in &entries {
            if m.contains_str(&e.body) { hits += 1; }
        }
        std::hint::black_box(hits);
    });
    results.push(("search_lower_800", st));

    let st = measure(15, 2, |_| {
        let mut m = fdl_core::find::PlainMatcher::new("target 7");
        let mut hits = 0usize;
        for e in entries.iter().take(100) {
            if m.contains_str(&e.body) { hits += 1; }
        }
        std::hint::black_box(hits);
    });
    results.push(("search_disk_load_100", st));
    let _ = fs::remove_dir_all(&dir_store);

    let dir_crypto = temp_dir("crypto");
    let big_plain = vec![b'A'; 4 * 1024 * 1024];
    let ctx = DocContext::new("doc-big", "Big.md", "md");
    let params = KdfParams { m_kib: 16_384, t_cost: 2, p_cost: 1 };
    let (sealed, _) = doc_crypto::encrypt_bytes(&big_plain, "bench-pass-123", &ctx, params).unwrap();
    let sealed_path = dir_crypto.join("Big.md");
    fs::write(&sealed_path, &sealed).unwrap();
    let st = measure(15, 2, |_| {
        let info = doc_crypto::inspect_file(&sealed_path).unwrap().unwrap();
        std::hint::black_box(info.doc_id.len());
    });
    results.push(("crypto_inspect_file_4mb", st));
    let _ = fs::remove_dir_all(&dir_crypto);

    let doc_5k = synthetic_large_doc(4_000);
    let st = measure(5, 1, |_| {
        let l = markdown::losses(&doc_5k);
        std::hint::black_box(l.len());
    });
    results.push(("markdown_losses_4k", st));

    let doc_1k = synthetic_large_doc(1_000);
    let orig_md = markdown::write_file_with(&doc_1k, "", &markdown::Options::default()).text;
    let mut edited_doc = markdown::parse_file(&orig_md, "Critical Path Benchmark Doc", None);
    if let Some(b) = edited_doc.blocks.get_mut(10) {
        b.text = RichText::plain("Edited single paragraph with *emphasis* and `code` inside benchmark.");
    }
    let st = measure(6, 1, |_| {
        let opts = markdown::Options { original: Some(&orig_md), ..Default::default() };
        let out = markdown::write_file_with(&edited_doc, "", &opts);
        std::hint::black_box(out.text.len());
    });
    results.push(("markdown_save_1edit_1k", st));

    let st = measure(30, 3, |_| {
        let core = Core::new(doc_5k.clone());
        std::hint::black_box(core.sel.head.block.0);
    });
    results.push(("editor_core_new_4k", st));

    let mut core = Core::new(doc_5k.clone());
    let first_id = doc_5k.blocks[1].id;
    core.sel = Selection::caret(Pos::new(first_id, 0));
    let mut vim = VimState::default();
    let st = measure(30, 3, |_| {
        for _ in 0..40 {
            vim.handle_key(&mut core, VimKey::char('l'));
        }
        for _ in 0..40 {
            vim.handle_key(&mut core, VimKey::char('h'));
        }
    });
    results.push(("editor_vim_motion_80x4k", st));

    let mut core_vim = Core::new(doc_5k.clone());
    core_vim.sel = Selection::caret(Pos::new(first_id, 0));
    let mut vim2 = VimState::default();
    vim2.mode = VimMode::Normal;
    let st = measure(15, 2, |_| {
        vim2.handle_key(&mut core_vim, VimKey::char('i'));
        for _ in 0..5 {
            core_vim.insert_text("a");
        }
        vim2.enter_normal(&mut core_vim);
        core_vim.undo();
    });
    results.push(("editor_vim_insert_4k", st));

    let dir_sql = temp_dir("sqlite");
    let db_path = dir_sql.join("bench.sqlite");
    let base = Base::blank(1_700_000_000_000);
    let tid = base.tables[0].id;
    let fid = base.tables[0].fields[0].id;
    let vid = base.tables[0].views[0].id;
    let mut tdoc = TableDoc::new(base);
    let rids = tdoc.add_records(tid, None, 1_500, &[]);
    for (i, &rid) in rids.iter().enumerate().take(400) {
        let xml = format!("<doc><title></title><p>Body note for row {i} in benchmark table</p></doc>");
        tdoc.set_record_body(tid, rid, Some(&xml));
    }
    table::sqlite::create(&db_path, &tdoc.base).unwrap();
    tdoc.dirty = Default::default();
    let target_rid = rids[500];
    let st = measure(12, 2, |iter| {
        tdoc.set_cells(tid, vec![(target_rid, fid, Value::Text(format!("val-{iter}")))]);
        table::sqlite::save(&db_path, &tdoc.base, &tdoc.dirty).unwrap();
        tdoc.dirty = Default::default();
    });
    results.push(("sqlite_1cell_save_1500", st));

    let st = measure(25, 3, |iter| {
        tdoc.edit_view_joined(tid, vid, |v| {
            v.opts.widths.insert(fid, 120.0 + (iter % 20) as f32);
        });
    });
    results.push(("sqlite_view_resize_1500", st));
    let _ = fs::remove_dir_all(&dir_sql);

    let xlsx_bytes = make_xlsx(20_000);
    let st = measure(10, 2, |_| {
        let wb = spreadsheet::parse_bytes("bench.xlsx", &xlsx_bytes).unwrap();
        std::hint::black_box(wb.sheets[0].rows.len());
    });
    results.push(("xlsx_preview_20k_rows", st));

    if json {
        print!("{{\"benchmarks\":{{");
        for (i, (name, s)) in results.iter().enumerate() {
            if i > 0 { print!(","); }
            print!(
                "\"{name}\":{{\"us_p50\":{:.2},\"us_p95\":{:.2},\"alloc_p50\":{},\"bytes_p50\":{}}}",
                s.us_p50, s.us_p95, s.alloc_p50, s.bytes_p50
            );
        }
        println!("}}}}");
    } else {
        println!("{:<26} {:>12} {:>12} {:>10} {:>12}", "benchmark", "p50 us", "p95 us", "alloc p50", "bytes p50");
        for (name, s) in &results {
            println!("{:<26} {:>12.2} {:>12.2} {:>10} {:>12}", name, s.us_p50, s.us_p95, s.alloc_p50, s.bytes_p50);
        }
    }
}
