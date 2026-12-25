use rustc_hash::FxHashMap;
use std::borrow::Cow;
use std::hash::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Same, Added, Removed }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub text: String,
}

const MAX_LINES: usize = 1200;
const TRUNCATED_LINE: &str = "… 仅显示前 1200 行 / only the first 1200 lines";

pub fn readable(text: &str, markdown: bool) -> String {
    if markdown { return text.to_string() }
    crate::docxml::parse(text).map_or_else(|_| text.to_string(), |d| d.plain_text())
}

fn readable_cow(text: &str, markdown: bool) -> Cow<'_, str> {
    if markdown { return Cow::Borrowed(text); }
    match crate::docxml::parse(text) {
        Ok(d) => Cow::Owned(d.plain_text()),
        Err(_) => Cow::Borrowed(text),
    }
}

fn split_lines(body: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = body.lines().take(MAX_LINES + 1).collect();
    if lines.len() > MAX_LINES {
        lines.truncate(MAX_LINES);
        lines.push(TRUNCATED_LINE);
    }
    lines
}

fn myers_ops(a: &[u32], b: &[u32]) -> Vec<(Kind, usize)> {
    let (n, m) = (a.len(), b.len());
    let max_d = n + m;
    let off = max_d as isize;
    let mut v = vec![0i32; 2 * max_d + 1];
    let mut trace: Vec<i32> = Vec::with_capacity(64);
    let mut trace_off: Vec<usize> = Vec::with_capacity(16);

    let mut x0 = 0usize;
    while x0 < n && x0 < m && a[x0] == b[x0] {
        x0 += 1;
    }
    v[max_d] = x0 as i32;
    let mut found_d = 0usize;
    if x0 < n || x0 < m {
        trace_off.push(0);
        trace.push(x0 as i32);
        'search: for d in 1..=max_d {
            let di = d as isize;
            let mut k = -di;
            while k <= di {
                let ki = (off + k) as usize;
                let mut x = if k == -di || (k != di && v[ki - 1] < v[ki + 1]) {
                    v[ki + 1] as usize
                } else {
                    (v[ki - 1] + 1) as usize
                };
                let mut y = (x as isize - k) as usize;
                while x < n && y < m && a[x] == b[y] {
                    x += 1;
                    y += 1;
                }
                v[ki] = x as i32;
                if x >= n && y >= m {
                    found_d = d;
                    break 'search;
                }
                k += 2;
            }
            trace_off.push(trace.len());
            trace.extend_from_slice(&v[(off - di) as usize..=(off + di) as usize]);
        }
    }

    let mut rev_ops: Vec<(Kind, usize)> = Vec::with_capacity(n + m);
    let (mut x, mut y) = (n, m);
    for d in (1..=found_d).rev() {
        let di = d as isize;
        let prev_di = di - 1;
        let prev = &trace[trace_off[d - 1]..trace_off[d - 1] + 2 * (d - 1) + 1];
        let k = x as isize - y as isize;
        let prev_k = if k == -di
            || (k != di && prev[(k - 1 + prev_di) as usize] < prev[(k + 1 + prev_di) as usize])
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = prev[(prev_k + prev_di) as usize] as usize;
        let prev_y = (prev_x as isize - prev_k) as usize;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            rev_ops.push((Kind::Same, x));
        }
        if x > prev_x {
            x -= 1;
            rev_ops.push((Kind::Removed, x));
        } else {
            y -= 1;
            rev_ops.push((Kind::Added, y));
        }
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        rev_ops.push((Kind::Same, x));
    }
    rev_ops.reverse();
    rev_ops
}

pub fn myers_slices<T: Eq + Hash>(a: &[T], b: &[T]) -> Vec<(Kind, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut pref = 0usize;
    let min_len = n.min(m);
    while pref < min_len && a[pref] == b[pref] {
        pref += 1;
    }
    let (mut end_a, mut end_b) = (n, m);
    while end_a > pref && end_b > pref && a[end_a - 1] == b[end_b - 1] {
        end_a -= 1;
        end_b -= 1;
    }

    let ma = &a[pref..end_a];
    let mb = &b[pref..end_b];
    if ma.is_empty() || mb.is_empty() {
        let mut out = Vec::with_capacity(n + m - pref - (n - end_a));
        for i in 0..pref { out.push((Kind::Same, i)); }
        for i in pref..end_a { out.push((Kind::Removed, i)); }
        for i in pref..end_b { out.push((Kind::Added, i)); }
        for i in end_a..n { out.push((Kind::Same, i)); }
        return out;
    }

    fn intern_slice<'a, T: Eq + Hash>(
        slice: &'a [T],
        ids: &mut FxHashMap<&'a T, u32>,
        next_id: &mut u32,
    ) -> Vec<u32> {
        let mut out = Vec::with_capacity(slice.len());
        for item in slice {
            let id = *ids.entry(item).or_insert_with(|| {
                let v = *next_id;
                *next_id += 1;
                v
            });
            out.push(id);
        }
        out
    }
    let mut ids: FxHashMap<&T, u32> = FxHashMap::with_capacity_and_hasher(ma.len() + mb.len(), Default::default());
    let mut next_id = 0u32;
    let ia = intern_slice(ma, &mut ids, &mut next_id);
    let ib = intern_slice(mb, &mut ids, &mut next_id);

    let ops = myers_ops(&ia, &ib);
    let mut out = Vec::with_capacity(pref + ops.len() + (n - end_a));
    for i in 0..pref { out.push((Kind::Same, i)); }
    for (kind, idx) in ops { out.push((kind, pref + idx)); }
    for i in end_a..n { out.push((Kind::Same, i)); }
    out
}

pub fn diff(old: &str, new: &str, markdown: bool) -> Vec<Line> {
    let body_a = readable_cow(old, markdown);
    let body_b = readable_cow(new, markdown);
    let a = split_lines(&body_a);
    let b = split_lines(&body_b);
    myers_slices(&a, &b)
        .into_iter()
        .map(|(kind, idx)| Line {
            kind,
            text: match kind {
                Kind::Same | Kind::Removed => a[idx],
                Kind::Added => b[idx],
            }
            .to_string(),
        })
        .collect()
}

pub fn counts(lines: &[Line]) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for l in lines {
        match l.kind {
            Kind::Added => added += 1,
            Kind::Removed => removed += 1,
            Kind::Same => {}
        }
    }
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_removed_and_unchanged_lines() {
        let d = diff("one\ntwo\nthree", "one\nTWO\nthree\nfour", true);
        assert_eq!(counts(&d), (2, 1));
        assert_eq!(d[0], Line { kind: Kind::Same, text: "one".into() });
        assert_eq!(d[1], Line { kind: Kind::Removed, text: "two".into() });
        assert_eq!(d[2], Line { kind: Kind::Added, text: "TWO".into() });
        assert_eq!(d[3], Line { kind: Kind::Same, text: "three".into() });
        assert_eq!(d[4], Line { kind: Kind::Added, text: "four".into() });
    }

    #[test]
    fn identical_documents_have_no_changes() {
        let d = diff("<p>a</p>", "<p>a</p>", false);
        assert_eq!(counts(&d), (0, 0));
        assert!(d.iter().all(|l| l.kind == Kind::Same));
    }

    #[test]
    fn xml_markup_is_not_compared() {
        let a = "<title>x</title><p>first</p>";
        let b = "<title>x</title><p>second</p>";
        let d = diff(a, b, false);
        assert_eq!(counts(&d), (1, 1));
        assert!(d.iter().any(|l| l.text == "first" && l.kind == Kind::Removed));
        assert!(d.iter().any(|l| l.text == "second" && l.kind == Kind::Added));
    }

    #[test]
    fn long_documents_are_truncated() {
        let many = (0..MAX_LINES + 100).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let d = diff(&many, "", true);
        assert!(d.len() <= MAX_LINES + 1);
    }

    #[test]
    fn myers_matches_lcs_minimality_and_reconstructs() {
        let alphabet = ["alpha", "beta", "gamma", "delta", "eps"];
        let mut seed: u64 = 0x517c_c1b7_2722_0a95;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..200 {
            let n = (next() as usize) % 24;
            let m = (next() as usize) % 24;
            let a_lines: Vec<&str> = (0..n).map(|_| alphabet[(next() as usize) % alphabet.len()]).collect();
            let b_lines: Vec<&str> = (0..m).map(|_| alphabet[(next() as usize) % alphabet.len()]).collect();
            let a = a_lines.join("\n");
            let b = b_lines.join("\n");
            let out = diff(&a, &b, true);
            let rec_a: Vec<&str> = out.iter().filter(|l| l.kind != Kind::Added).map(|l| l.text.as_str()).collect();
            let rec_b: Vec<&str> = out.iter().filter(|l| l.kind != Kind::Removed).map(|l| l.text.as_str()).collect();
            assert_eq!(rec_a, a_lines, "case {case} old reconstruction");
            assert_eq!(rec_b, b_lines, "case {case} new reconstruction");
            let w = m + 1;
            let mut dp = vec![0usize; (n + 1) * w];
            for i in (0..n).rev() {
                for j in (0..m).rev() {
                    dp[i * w + j] = if a_lines[i] == b_lines[j] {
                        dp[(i + 1) * w + j + 1] + 1
                    } else {
                        dp[(i + 1) * w + j].max(dp[i * w + j + 1])
                    };
                }
            }
            let lcs = dp[0];
            let (added, removed) = counts(&out);
            assert_eq!(added + removed, n + m - 2 * lcs, "case {case} non-minimal edit script");
        }
    }
}
