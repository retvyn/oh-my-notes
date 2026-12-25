use crate::model::{Block, BlockId, BlockKind};

pub const PROGRESSIVE_BYTES: usize = 4 << 20;
pub const FIRST_PART_BYTES: usize = 256 << 10;
pub const MAX_GLYPH_EM: f32 = 3.0;

pub fn split_point(text: &str) -> Option<usize> {
    if text.len() < PROGRESSIVE_BYTES { return None }
    split_point_at(text, FIRST_PART_BYTES)
}

fn has_ref_def(tail: &str) -> bool {
    let bytes = tail.as_bytes();
    let mut scan = 0usize;
    while let Some(rel) = tail[scan..].find("]:") {
        let pos = scan + rel;
        let ls = bytes[..pos].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let mut indent = 0usize;
        while ls + indent < pos && bytes[ls + indent] == b' ' {
            indent += 1;
        }
        if indent <= 3 && bytes.get(ls + indent) == Some(&b'[') {
            return true;
        }
        scan = match bytes[pos + 2..].iter().position(|&b| b == b'\n') {
            Some(nl) => pos + 2 + nl + 1,
            None => break,
        };
    }
    false
}

pub fn split_point_at(text: &str, min: usize) -> Option<usize> {
    if min >= text.len() { return None }
    let front = text.len() - crate::markdown::front_matter(text.trim_start_matches('\u{feff}')).1.len();
    let threshold = min.max(front);
    let (mut at, mut fence, mut math, mut blank, mut html, mut closed, mut found) = (0usize, None::<(u8, usize)>, false, true, false, false, None);
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let l = line.trim_end_matches(['\n', '\r']);
        let t = l.trim_start_matches(' ');
        let indent = l.len() - t.len();
        let tb = t.as_bytes();
        if indent <= 3 && tb.first() == Some(&b'[') && t.contains("]:") { return None }
        if let Some((c, n)) = fence {
            let run = tb.iter().take_while(|&&b| b == c).count();
            if run >= n && t[run..].trim().is_empty() { fence = None }
            blank = false;
            continue
        }
        if matches!(tb.first(), Some(b'`' | b'~')) {
            let c = tb[0];
            let run = tb.iter().take_while(|&&b| b == c).count();
            if run >= 3 {
                fence = Some((c, run));
                blank = false;
                continue
            }
        }
        if tb.starts_with(b"$$") {
            if !(t.len() > 2 && t.trim_end().ends_with("$$")) { math = !math }
            blank = false;
            continue
        }
        if math { continue }
        if t.is_empty() {
            blank = true;
            if closed { html = false }
            continue
        }
        if blank && !html && tb.first() == Some(&b'<') { (html, closed) = (true, false) }
        if html && tb.starts_with(b"</") { closed = true }
        if blank && !html && indent == 0 && start >= threshold && tb.first() == Some(&b'#') {
            let hashes = tb.iter().take_while(|&&b| b == b'#').count();
            if hashes <= 6 && tb.get(hashes) == Some(&b' ') {
                found = Some(start);
                break
            }
        }
        blank = false;
    }
    let found = found?;
    if has_ref_def(&text[at..]) { return None }
    Some(found)
}

fn zero_ids(blocks: &mut [Block]) {
    for b in blocks {
        b.id = BlockId(0);
        zero_ids(&mut b.children);
        if let BlockKind::Table(t) = &mut b.kind {
            for row in &mut t.rows {
                for cell in row {
                    zero_ids(&mut cell.blocks);
                }
            }
        }
    }
}

pub fn same_block_but_ids(a: &Block, b: &Block) -> bool {
    let blind = |x: &Block| {
        let mut x = x.clone();
        zero_ids(std::slice::from_mut(&mut x));
        x
    };
    blind(a) == blind(b)
}

pub fn blocks_prefix_matches(first: &[Block], whole: &[Block]) -> bool {
    first.len() <= whole.len() && first.iter().zip(whole).all(|(a, b)| same_block_but_ids(a, b))
}

#[derive(Clone, Debug)]
pub struct OutlineRow<'a> {
    pub id: BlockId,
    pub text: &'a str,
    pub level: u8,
    pub font_size: f32,
    pub premeasured: Option<f32>,
}

impl<'a> OutlineRow<'a> {
    pub fn upper_bound(&self, indent: f32) -> f32 {
        indent * self.level.saturating_sub(1) as f32 + self.premeasured.unwrap_or_else(|| MAX_GLYPH_EM * self.font_size * self.text.chars().count() as f32)
    }
}

pub fn clamp_outline_width(raw: f32, min_w: f32, max_w: f32, step: f32) -> f32 {
    let clamped = raw.clamp(min_w, max_w);
    if step <= 0.0 { return clamped }
    ((clamped / step).ceil() * step).min(max_w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::parse_file;

    #[test]
    fn first_part_reads_as_the_start_of_the_whole() {
        let chunk = "# Section\n\nSome *text* and a [link](https://x.y).\n\n- a\n- b\n\n  continued\n\n```rust\n# not a heading\n\nfn f() {}\n```\n\n$$\n\n# x\n$$\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<div>\n\n# in html\n</div>\n\n> quote\n> # quoted\n\n";
        let text = format!("---\ntitle: t\n---\n{}", chunk.repeat(200));
        for min in [0, 100, 1000, 5000, 20000] {
            let at = split_point_at(&text, min).expect("a place to split");
            assert!(at >= min && text[at..].starts_with("# Section\n"), "{min}: {:?}", &text[at..at + 20]);
            let (first, whole) = (parse_file(&text[..at], "t", None), parse_file(&text, "t", None));
            assert!(blocks_prefix_matches(&first.blocks, &whole.blocks), "{min}");
            assert_eq!(first.props, whole.props);
        }
        assert_eq!(split_point_at(&format!("{text}[ref]: https://x.y\n"), 100), None);
        assert_eq!(split_point_at(&format!("[^1]: note\n\n{text}"), 100), None);
        assert_eq!(split_point_at(&format!("```\n{}", "\n# in code\n".repeat(50)), 0), None);
        assert_eq!(split_point_at("~~~~\n```\n\n# still fenced\n```\n~~~~\n\n# Outside\n", 0), Some("~~~~\n```\n\n# still fenced\n```\n~~~~\n\n".len()));
        assert_eq!(split_point_at(&format!("$$\n{}", "\n# in math\n".repeat(50)), 0), None);
        assert_eq!(split_point_at(&text, text.len()), None);
    }

    #[test]
    fn split_point_enforces_size_and_first_part_thresholds() {
        let chunk = "# Heading\n\nParagraph text here.\n\n";
        let small = chunk.repeat(50);
        assert!(small.len() < PROGRESSIVE_BYTES);
        assert_eq!(split_point(&small), None);

        let large = chunk.repeat(PROGRESSIVE_BYTES / chunk.len() + 2);
        assert!(large.len() >= PROGRESSIVE_BYTES);
        let at = split_point(&large).expect("large markdown splits");
        assert!(at >= FIRST_PART_BYTES && at < large.len());
        assert!(large[at..].starts_with("# Heading\n"));

        let with_tail_def = format!("{large}\n[later]: https://example.com\n");
        assert_eq!(split_point(&with_tail_def), None);
        let with_indented_non_def = format!("{large}\n    [code]: not-a-ref\nprose ]: also not a ref ]: end\n");
        assert_eq!(split_point(&with_indented_non_def), Some(at));
        let with_three_space_def = format!("{large}\n   [spaced]: https://example.com\n");
        assert_eq!(split_point(&with_three_space_def), None);
    }

    #[test]
    fn outline_longest_rows_first_matches_full_scan_and_exits_early() {
        let short_titles: Vec<String> = (0..5000).map(|i| format!("H{i}")).collect();
        let long_title = "A very long heading title that clearly exceeds the outline maximum width limit";
        let mut rows: Vec<OutlineRow<'_>> = short_titles.iter().enumerate().map(|(i, s)| OutlineRow {
            id: BlockId(i as u64 + 1),
            text: s.as_str(),
            level: (i % 3 + 1) as u8,
            font_size: 13.0,
            premeasured: None,
        }).collect();
        rows.push(OutlineRow { id: BlockId(99999), text: long_title, level: 2, font_size: 13.0, premeasured: None });

        let mut cache = crate::editor::perf_trail::OutlineWidthCache::default();
        let mut measured = 0usize;
        let width = cache.measure_widest("Inter", &rows, 12.0, 33.0, 120.0, 260.0, 16.0, |t, _| {
            measured += 1;
            t.chars().count() as f32 * 7.5
        });
        assert!(measured < 10, "expected early exit, measured {measured} rows");
        assert_eq!(width, 260.0);

        let moderate = [
            OutlineRow { id: BlockId(1), text: "Short", level: 1, font_size: 13.0, premeasured: None },
            OutlineRow { id: BlockId(2), text: "Medium heading", level: 2, font_size: 13.0, premeasured: None },
            OutlineRow { id: BlockId(3), text: "Tiny", level: 1, font_size: 13.0, premeasured: None },
            OutlineRow { id: BlockId(4), text: "Rich", level: 3, font_size: 13.0, premeasured: Some(140.0) },
        ];
        let mut cache_mod = crate::editor::perf_trail::OutlineWidthCache::default();
        let mut count_mod = 0usize;
        let fast = cache_mod.measure_widest("Inter", &moderate, 12.0, 33.0, 120.0, 400.0, 16.0, |t, _| {
            count_mod += 1;
            t.chars().count() as f32 * 8.0
        });
        let exact = moderate.iter().map(|r| {
            12.0 * (r.level - 1) as f32 + r.premeasured.unwrap_or_else(|| r.text.chars().count() as f32 * 8.0)
        }).fold(0.0f32, f32::max);
        assert_eq!(fast, clamp_outline_width(exact + 33.0, 120.0, 400.0, 16.0));
        assert!(count_mod <= 2, "only rows whose upper bound can beat widest are measured: {count_mod}");
    }
}
