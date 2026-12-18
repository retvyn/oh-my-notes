use crate::editor::core::{Core, EditKind, TITLE};
use crate::model::*;
use regex::Regex;
use std::ops::Range;

pub const MAX_HITS: usize = 10_000;

pub fn compile(q: &str) -> Result<Option<Regex>, regex::Error> {
    if q.is_empty() {
        return Ok(None);
    }
    regex::RegexBuilder::new(q).case_insensitive(true).multi_line(true).size_limit(1 << 22).build().map(Some)
}

pub fn find_re_into(text: &RichText, re: &Regex, limit: usize, out: &mut Vec<Range<usize>>) {
    if limit == 0 || text.text.is_empty() { return; }
    let has_inline = text.text.contains('\u{fffc}');
    let raw: Vec<Range<usize>> = if has_inline {
        text.spans().filter(|(_, m)| m.inline.is_some()).map(|(r, _)| r).collect()
    } else {
        vec![]
    };
    let mut taken = 0;
    for m in re.find_iter(&text.text) {
        let r = m.range();
        if r.is_empty() { continue; }
        if !raw.is_empty() && raw.iter().any(|o| o.start < r.end && r.start < o.end) { continue; }
        out.push(r);
        taken += 1;
        if taken >= limit { break; }
    }
}

fn fold_char(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

fn kmp_failure<T: Eq>(pat: &[T]) -> Vec<usize> {
    let mut fail = vec![0; pat.len()];
    let mut k = 0;
    for i in 1..pat.len() {
        while k > 0 && pat[i] != pat[k] { k = fail[k - 1]; }
        if pat[i] == pat[k] { k += 1; }
        fail[i] = k;
    }
    fail
}

pub struct PlainMatcher {
    ascii: Option<(Vec<u8>, Vec<usize>)>,
    pat: Vec<char>,
    fail: Vec<usize>,
    starts: Vec<usize>,
    raw_scratch: Vec<Range<usize>>,
}

impl PlainMatcher {
    pub fn new(q: &str) -> Self {
        if !q.is_empty() && q.is_ascii() {
            let needle: Vec<u8> = q.bytes().map(|b| b.to_ascii_lowercase()).collect();
            let afail = kmp_failure(&needle);
            return Self { ascii: Some((needle, afail)), pat: vec![], fail: vec![], starts: vec![], raw_scratch: vec![] };
        }
        let pat: Vec<char> = q.chars().map(fold_char).collect();
        let fail = kmp_failure(&pat);
        let starts = vec![0; pat.len()];
        Self { ascii: None, pat, fail, starts, raw_scratch: vec![] }
    }

    pub fn is_empty(&self) -> bool { self.pat.is_empty() && self.ascii.is_none() }

    pub fn find_into(&mut self, text: &RichText, limit: usize, out: &mut Vec<Range<usize>>) {
        if self.is_empty() || limit == 0 || text.text.is_empty() { return; }
        let has_inline = text.text.contains('\u{fffc}');
        self.raw_scratch.clear();
        if has_inline {
            self.raw_scratch.extend(text.spans().filter(|(_, m)| m.inline.is_some()).map(|(r, _)| r));
        }
        let mut taken = 0;
        if let Some((needle, afail)) = &self.ascii
            && (text.text.is_ascii()
                || (!needle.contains(&b'i') && !needle.contains(&b'k'))
                || !text.text.contains(['\u{0130}', '\u{212A}']))
        {
            let bytes = text.text.as_bytes();
            let nlen = needle.len();
            if bytes.len() < nlen { return; }
            let f0 = needle[0];
            let f1 = f0.to_ascii_uppercase();
            let mut matched = 0usize;
            let mut i = 0usize;
            while i < bytes.len() {
                if matched == 0 {
                    while i < bytes.len() && bytes[i] != f0 && bytes[i] != f1 {
                        i += 1;
                    }
                    if i >= bytes.len() { break; }
                    if nlen == 1 {
                        let start = i;
                        let end = i + 1;
                        if self.raw_scratch.is_empty() || !self.raw_scratch.iter().any(|r| r.start < end && start < r.end) {
                            out.push(start..end);
                            taken += 1;
                            if taken >= limit { return; }
                        }
                        i += 1;
                        continue;
                    }
                    matched = 1;
                    i += 1;
                    continue;
                }
                let lb = bytes[i].to_ascii_lowercase();
                while matched > 0 && lb != needle[matched] { matched = afail[matched - 1]; }
                if lb == needle[matched] {
                    matched += 1;
                    if matched == nlen {
                        let start = i + 1 - nlen;
                        let end = i + 1;
                        if self.raw_scratch.is_empty() || !self.raw_scratch.iter().any(|r| r.start < end && start < r.end) {
                            out.push(start..end);
                            taken += 1;
                            if taken >= limit { return; }
                            matched = 0;
                        } else {
                            matched = afail[matched - 1];
                        }
                    }
                }
                i += 1;
            }
            return;
        }
        if self.pat.is_empty()
            && let Some((needle, afail)) = &self.ascii
        {
            self.pat.extend(needle.iter().map(|&b| b as char));
            self.fail = afail.clone();
            self.starts.resize(self.pat.len(), 0);
        }
        let plen = self.pat.len();
        let mut matched = 0usize;
        for (idx, (byte_pos, c)) in text.text.char_indices().enumerate() {
            self.starts[idx % plen] = byte_pos;
            let fc = fold_char(c);
            while matched > 0 && fc != self.pat[matched] { matched = self.fail[matched - 1]; }
            if fc == self.pat[matched] {
                matched += 1;
                if matched == plen {
                    let start = self.starts[(idx + 1 - plen) % plen];
                    let end = byte_pos + c.len_utf8();
                    if self.raw_scratch.is_empty() || !self.raw_scratch.iter().any(|r| r.start < end && start < r.end) {
                        out.push(start..end);
                        taken += 1;
                        if taken >= limit { return; }
                        matched = 0;
                    } else {
                        matched = self.fail[matched - 1];
                    }
                }
            }
        }
    }
}

pub fn expand_all(text: &str, re: &Regex, hits: &[Range<usize>], with: &str) -> Vec<String> {
    let mut caps = re.captures_iter(text).peekable();
    hits.iter()
        .map(|r| {
            while caps.peek().is_some_and(|c| c.get(0).is_some_and(|m| m.start() < r.start)) {
                caps.next();
            }
            let mut out = String::new();
            match caps.peek() {
                Some(c) if c.get(0).map(|m| m.range()) == Some(r.clone()) => c.expand(with, &mut out),
                _ => out.push_str(with),
            }
            out
        })
        .collect()
}

pub fn replace_in(t: &mut RichText, r: Range<usize>, with: &str, plain: bool) {
    let mut marks = t.slice(r.clone()).runs.first().map(|run| run.marks.clone()).unwrap_or_default();
    marks.inline = None;
    if plain {
        marks = Marks::default();
    }
    t.replace_plain(r, with, marks);
}

pub fn find_in(text: &RichText, q: &str) -> Vec<Range<usize>> {
    let mut m = PlainMatcher::new(q);
    let mut out = vec![];
    m.find_into(text, usize::MAX, &mut out);
    out
}

pub fn replace_all(core: &mut Core, q: &str, with: &str, regex: bool) -> Result<usize, regex::Error> {
    let re = if regex { compile(q)? } else { None };
    if q.is_empty() { return Ok(0); }
    let mut matcher = (!regex).then(|| PlainMatcher::new(q));
    let mut edits = vec![];
    let mut hits = vec![];
    core.for_each_visible_text_block(|_, id, t| {
        if edits.len() > MAX_HITS { return false; }
        hits.clear();
        let rem = MAX_HITS + 1 - edits.len();
        match (&re, &mut matcher) {
            (Some(re), _) => find_re_into(t, re, rem, &mut hits),
            (None, Some(m)) => m.find_into(t, rem, &mut hits),
            _ => {}
        }
        if !hits.is_empty() {
            let texts = match &re {
                Some(re) => expand_all(&t.text, re, &hits, with),
                None => hits.iter().map(|_| with.to_string()).collect(),
            };
            edits.extend(hits.iter().cloned().zip(texts).map(|(r, s)| (id, r, s)));
        }
        edits.len() <= MAX_HITS
    });
    edits.truncate(MAX_HITS);
    if edits.is_empty() { return Ok(0); }
    core.checkpoint(EditKind::Other);
    let n = edits.len();
    for (id, r, s) in edits.into_iter().rev() {
        if let Some(t) = core.text_mut(id) { replace_in(t, r, &s, id == TITLE); }
    }
    core.fix_selection();
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{InlineKind, Marks};

    #[test]
    fn plain_matcher_handles_ascii_cjk_unicode_and_inline_objects() {
        let mut rt = RichText::default();
        rt.push("AbC abc aBc ", Marks::default());
        let mut im = Marks::default();
        im.inline = Some(crate::docxml::to_inline(InlineKind::Equation("abc".into())));
        rt.push("\u{fffc}", im);
        rt.push(" 产品知识 ABC 产品知识库", Marks::default());

        let mut m = PlainMatcher::new("abc");
        let mut hits = vec![];
        m.find_into(&rt, 100, &mut hits);
        let found: Vec<&str> = hits.iter().map(|r| &rt.text[r.clone()]).collect();
        assert_eq!(found, vec!["AbC", "abc", "aBc", "ABC"]);

        let mut limited = vec![];
        m.find_into(&rt, 2, &mut limited);
        assert_eq!(limited.len(), 2);

        let mut m_cjk = PlainMatcher::new("产品知识");
        let mut cjk_hits = vec![];
        m_cjk.find_into(&rt, 100, &mut cjk_hits);
        let cjk_found: Vec<&str> = cjk_hits.iter().map(|r| &rt.text[r.clone()]).collect();
        assert_eq!(cjk_found, vec!["产品知识", "产品知识"]);

        let rep = RichText::plain("aaaa");
        let mut m_rep = PlainMatcher::new("aa");
        let mut rep_hits = vec![];
        m_rep.find_into(&rep, 100, &mut rep_hits);
        assert_eq!(rep_hits, vec![0..2, 2..4]);

        let uni = RichText::plain("Über Ωmega über 中文TEXT段落 İstanbul Kelvin");
        let mut m_uni = PlainMatcher::new("über");
        let mut uni_hits = vec![];
        m_uni.find_into(&uni, 100, &mut uni_hits);
        let uni_found: Vec<&str> = uni_hits.iter().map(|r| &uni.text[r.clone()]).collect();
        assert_eq!(uni_found, vec!["Über", "über"]);
        assert_eq!(find_in(&uni, "text").iter().map(|r| &uni.text[r.clone()]).collect::<Vec<_>>(), vec!["TEXT"]);
        assert_eq!(find_in(&uni, "istanbul").iter().map(|r| &uni.text[r.clone()]).collect::<Vec<_>>(), vec!["İstanbul"]);
        assert_eq!(find_in(&uni, "kelvin").iter().map(|r| &uni.text[r.clone()]).collect::<Vec<_>>(), vec!["Kelvin"]);
        for c in '\u{80}'..=char::MAX {
            if fold_char(c).is_ascii() {
                assert!(matches!(c, '\u{0130}' | '\u{212A}'), "unexpected char folding to ASCII: U+{:04X}", c as u32);
            }
        }
    }

    fn naive_find(text: &RichText, q: &str, limit: usize) -> Vec<Range<usize>> {
        let pat: Vec<char> = q.chars().map(fold_char).collect();
        if pat.is_empty() || limit == 0 || text.text.is_empty() {
            return vec![];
        }
        let raw: Vec<Range<usize>> = text.spans().filter(|(_, m)| m.inline.is_some()).map(|(r, _)| r).collect();
        let chars: Vec<(usize, char)> = text.text.char_indices().map(|(i, c)| (i, fold_char(c))).collect();
        let mut out = vec![];
        let mut i = 0usize;
        while i + pat.len() <= chars.len() {
            if (0..pat.len()).all(|k| chars[i + k].1 == pat[k]) {
                let start = chars[i].0;
                let end = chars.get(i + pat.len()).map_or(text.text.len(), |(o, _)| *o);
                if !raw.iter().any(|r| r.start < end && start < r.end) {
                    out.push(start..end);
                    if out.len() >= limit {
                        break;
                    }
                    i += pat.len();
                    continue;
                }
            }
            i += 1;
        }
        out
    }

    #[test]
    fn plain_matcher_differential_property_matches_naive_oracle() {
        let mut im = Marks::default();
        im.inline = Some(crate::docxml::to_inline(InlineKind::Equation("x".into())));

        let edge_cases: &[(&str, &str, &[usize])] = &[
            ("aabaaab ababababab aab", "abab", &[0, 1, 2, 10]),
            ("aabaaab aabaab", "aab", &[1, 2, 10]),
            ("aaaaa", "a", &[0, 1, 2, 10]),
            ("中中中中中产中产中", "中中", &[0, 1, 2, 10]),
            ("中产中产中中产中产", "中产中", &[1, 2, 10]),
            ("Über ÜBER über", "über", &[1, 2, 10]),
            ("İstanbul istanbul Kelvin kelvin", "istanbul", &[1, 2, 10]),
            ("İstanbul istanbul Kelvin kelvin", "kelvin", &[1, 2, 10]),
            ("a\u{fffc}aba\u{fffc}ab abab", "ab", &[1, 2, 10]),
        ];
        for &(hay, q, limits) in edge_cases {
            let mut rt = RichText::default();
            for part in hay.split('\u{fffc}') {
                if !rt.is_empty() {
                    rt.push("\u{fffc}", im.clone());
                }
                rt.push(part, Marks::default());
            }
            for &lim in limits {
                let mut m = PlainMatcher::new(q);
                let mut got = vec![];
                m.find_into(&rt, lim, &mut got);
                assert_eq!(got, naive_find(&rt, q, lim), "hay={hay:?} q={q:?} lim={lim}");
            }
        }

        let mut rt_overlap = RichText::default();
        rt_overlap.push("a", Marks::default());
        rt_overlap.push("\u{fffc}", im.clone());
        rt_overlap.push("a\u{fffc}a", Marks::default());
        for &q in &["a\u{fffc}a", "\u{fffc}a", "a\u{fffc}"] {
            let mut m = PlainMatcher::new(q);
            let mut got = vec![];
            m.find_into(&rt_overlap, 10, &mut got);
            assert_eq!(got, naive_find(&rt_overlap, q, 10), "overlap q={q:?}");
        }

        let alphabet = ["a", "A", "b", "B", "i", "I", "k", "K", "中", "产", "Ü", "ü", "İ", "K", "\u{fffc}"];
        let queries = [
            "", "a", "ab", "abab", "aab", "aa", "ik", "ki", "i", "k",
            "中", "中中", "中产中", "a中", "ü", "a\u{fffc}", "\u{fffc}a", "a\u{fffc}a",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..200 {
            let len = (next() as usize) % 48;
            let mut rt = RichText::default();
            for _ in 0..len {
                let tok = alphabet[(next() as usize) % alphabet.len()];
                if tok == "\u{fffc}" && (next() & 1) == 0 {
                    rt.push(tok, im.clone());
                } else {
                    rt.push(tok, Marks::default());
                }
            }
            for &q in &queries {
                let mut m = PlainMatcher::new(q);
                for &lim in &[0usize, 1, 2, 5, usize::MAX] {
                    let mut got = vec![];
                    m.find_into(&rt, lim, &mut got);
                    let want = naive_find(&rt, q, lim);
                    assert_eq!(got, want, "case={case} q={q:?} lim={lim} text={:?}", rt.text);
                }
            }
        }
    }
}
