use fdl_core::docxml;
use fdl_core::editor::core::{Core, Pos, Selection};
use fdl_core::find::PlainMatcher;
use fdl_core::model::{Block, BlockKind, Document, Marks, RichText};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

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
        let a = ALLOC_OPS.load(Ordering::Relaxed);
        let b = ALLOC_BYTES.load(Ordering::Relaxed);
        us.push(dt);
        ops.push(a);
        bytes.push(b);
    }
    Stats::from_samples(&mut us, &mut ops, &mut bytes)
}

struct Stats {
    us_p50: f64,
    us_p95: f64,
    us_mean: f64,
    alloc_p50: u64,
    alloc_p95: u64,
    bytes_p50: u64,
    bytes_p95: u64,
}

impl Stats {
    fn from_samples(us: &mut [f64], ops: &mut [u64], bytes: &mut [u64]) -> Self {
        us.sort_by(f64::total_cmp);
        ops.sort_unstable();
        bytes.sort_unstable();
        let idx = |n: usize, q: f64| ((n.saturating_sub(1) as f64) * q).round() as usize;
        let n = us.len().max(1);
        Stats {
            us_p50: us[idx(n, 0.50)],
            us_p95: us[idx(n, 0.95)],
            us_mean: us.iter().sum::<f64>() / n as f64,
            alloc_p50: ops[idx(n, 0.50)],
            alloc_p95: ops[idx(n, 0.95)],
            bytes_p50: bytes[idx(n, 0.50)],
            bytes_p95: bytes[idx(n, 0.95)],
        }
    }
}

fn synthetic_large_doc(target_chars: usize) -> Document {
    let mut blocks = Vec::new();
    let mut chars = 0usize;
    let mut sec = 0usize;
    let para_a = "产品知识库系统在大型文档编辑与长文本排版场景下需要保持稳定帧率与极低内存分配。This paragraph mixes English text and 中文内容 to exercise both ASCII and Unicode paths in search, grapheme navigation, and RichText run coalescing.";
    let para_b = "在实际协作中，研发团队需要频繁在合订本中进行正文输入、退格删除、连续中文输入法候选切换以及全文查找高亮。Continuous typing, backspace, IME composition, and find matching must remain O(1) or O(visible) regardless of document length.";
    while chars < target_chars {
        sec += 1;
        let h_text = format!("第 {sec} 章：产品知识库与高性能编辑架构概览 Section {sec}");
        chars += h_text.chars().count();
        blocks.push(Block::new(BlockKind::Heading { level: if sec % 5 == 1 { 1 } else { 2 }, seq_auto: false }, RichText::plain(h_text)));
        for k in 0..12 {
            if chars >= target_chars {
                break;
            }
            let body = if k % 2 == 0 {
                format!("{para_a} [S{sec}-P{k}]")
            } else {
                format!("{para_b} [S{sec}-P{k}]")
            };
            chars += body.chars().count();
            let mut rt = RichText::default();
            if k % 4 == 0 {
                let mid = body.len() / 2;
                let mut split = mid;
                while !body.is_char_boundary(split) { split -= 1; }
                rt.push(&body[..split], Marks::default());
                rt.push(&body[split..], Marks { bold: true, ..Marks::default() });
            } else {
                rt = RichText::plain(body);
            }
            let kind = match k {
                3 => BlockKind::Bullet,
                7 => BlockKind::Ordered { seq: None },
                11 => BlockKind::code("Rust"),
                _ => BlockKind::Text,
            };
            let b = if matches!(kind, BlockKind::Code { .. }) {
                let code = format!("fn section_{sec}(n: usize) -> usize {{\n    let text = \"product knowledge\";\n    n + text.len()\n}}");
                Block::new(kind, RichText::plain(code))
            } else {
                Block::new(kind, rt)
            };
            blocks.push(b);
        }
    }
    Document {
        title: RichText::plain("产品知识库 · 合订本（100 万字合成基准）"),
        blocks,
        ..Default::default()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    let path = args.iter().find(|a| !a.starts_with("--"));
    let doc = if let Some(p) = path {
        let xml = std::fs::read_to_string(p).expect("read docxml");
        docxml::parse(&xml).expect("parse docxml")
    } else {
        synthetic_large_doc(1_000_000)
    };
    let mut block_count = 0usize;
    let mut byte_count = doc.title.text.len();
    doc.for_each_block(|b| {
        block_count += 1;
        byte_count += b.text.text.len();
    });

    let mut core = Core::new(doc);
    let units = core.units();
    let head_id = units.iter().skip(1).find(|u| u.text).expect("head text block").id;
    let tail_id = units.iter().rev().find(|u| u.text).expect("tail text block").id;

    let mut results: Vec<(&str, Stats)> = Vec::new();

    core.sel = Selection::caret(Pos::new(head_id, core.len_of(head_id)));
    core.break_coalescing();
    let st = measure(200, 10, |_| {
        core.insert_text("a");
    });
    results.push(("insert_head", st));

    let st = measure(200, 10, |_| {
        core.backspace();
    });
    results.push(("backspace_head", st));

    core.sel = Selection::caret(Pos::new(tail_id, core.len_of(tail_id)));
    core.break_coalescing();
    let st = measure(200, 10, |_| {
        core.insert_text("x");
    });
    results.push(("insert_tail", st));

    let st = measure(200, 10, |_| {
        core.backspace();
    });
    results.push(("backspace_tail", st));

    let ime_off = core.len_of(head_id);
    core.sel = Selection::caret(Pos::new(head_id, ime_off));
    const PREEDIT: &[&str] = &["n", "ni", "nih", "niha", "nihao", "你好", "nihaoa", "你好啊"];
    let st = measure(120, 8, |i| {
        let range = core
            .composition_range()
            .map(|(_, r)| r)
            .unwrap_or(ime_off..ime_off);
        core.preview_composition(head_id, range, PREEDIT[i % PREEDIT.len()], None);
    });
    core.commit_composition("你好啊");
    results.push(("ime_preedit", st));

    let mut hits = Vec::new();
    let mut hit_count_ascii = 0usize;
    let st = measure(30, 3, |_| {
        let mut m = PlainMatcher::new("text");
        let mut count = 0usize;
        core.for_each_visible_text_block(|_, _, t| {
            hits.clear();
            m.find_into(t, 10_000, &mut hits);
            count += hits.len();
            true
        });
        hit_count_ascii = count;
    });
    results.push(("find_plain_ascii", st));

    let mut hit_count_cjk = 0usize;
    let st = measure(30, 3, |_| {
        let mut m = PlainMatcher::new("产品知识");
        let mut count = 0usize;
        core.for_each_visible_text_block(|_, _, t| {
            hits.clear();
            m.find_into(t, 10_000, &mut hits);
            count += hits.len();
            true
        });
        hit_count_cjk = count;
    });
    results.push(("find_plain_cjk", st));

    core.sel = Selection::caret(Pos::new(head_id, core.len_of(head_id)));
    let st = measure(60, 5, |_| {
        core.break_coalescing();
        core.insert_text("z");
        assert!(core.undo());
        assert!(core.redo());
    });
    results.push(("undo_redo_text", st));

    if json {
        print!("{{\"blocks\":{block_count},\"bytes\":{byte_count},\"ascii_hits\":{hit_count_ascii},\"cjk_hits\":{hit_count_cjk},\"benchmarks\":{{");
        for (idx, (name, s)) in results.iter().enumerate() {
            if idx > 0 { print!(","); }
            print!(
                "\"{name}\":{{\"us_p50\":{:.2},\"us_p95\":{:.2},\"us_mean\":{:.2},\"alloc_p50\":{},\"alloc_p95\":{},\"bytes_p50\":{},\"bytes_p95\":{}}}",
                s.us_p50, s.us_p95, s.us_mean, s.alloc_p50, s.alloc_p95, s.bytes_p50, s.bytes_p95
            );
        }
        println!("}}}}");
    } else {
        println!("fdl_core perf bench: {block_count} blocks, {:.2} MB text (ascii hits={hit_count_ascii}, cjk hits={hit_count_cjk})", byte_count as f64 / (1024.0 * 1024.0));
        println!("{:<18} {:>10} {:>10} {:>10} {:>10} {:>10} {:>12} {:>12}", "benchmark", "p50 us", "p95 us", "mean us", "alloc p50", "alloc p95", "bytes p50", "bytes p95");
        for (name, s) in &results {
            println!(
                "{:<18} {:>10.2} {:>10.2} {:>10.2} {:>10} {:>10} {:>12} {:>12}",
                name, s.us_p50, s.us_p95, s.us_mean, s.alloc_p50, s.alloc_p95, s.bytes_p50, s.bytes_p95
            );
        }
    }
}
