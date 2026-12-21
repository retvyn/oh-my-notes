use crate::model::{Marks, RichText};
use std::ops::Range;

#[inline]
pub fn is_han(c: char) -> bool {
    let u = c as u32;
    u >= 0x3400
        && matches!(
            u,
            0x3400..=0x4DBF
                | 0x4E00..=0x9FFF
                | 0xF900..=0xFAFF
                | 0x20000..=0x2A6DF
                | 0x2A700..=0x2EBEF
                | 0x2F800..=0x2FA1F
                | 0x30000..=0x323AF
        )
}

fn might_have_address(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'@' => return true,
            b':' => {
                if b.get(i + 1) == Some(&b'/') && b.get(i + 2) == Some(&b'/') {
                    return true;
                }
                if i >= 6 && b[i - 6..i].eq_ignore_ascii_case(b"mailto") {
                    return true;
                }
            }
            b'.' if i >= 3 && b[i - 3..i].eq_ignore_ascii_case(b"www") => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

fn addresses(s: &str) -> Vec<Range<usize>> {
    if !might_have_address(s) {
        return vec![];
    }
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:(?-u:\b)[a-z][a-z0-9+.-]*://|(?-u:\b)www\.|(?-u:\b)mailto:)\S+|[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").unwrap()
    });
    RE.find_iter(s).map(|m| m.range()).collect()
}

pub fn gaps(s: &str, joined: impl Fn(usize, usize) -> bool) -> Vec<usize> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    if len < 4 {
        return vec![];
    }
    let mut out = vec![];
    let mut urls: Option<Vec<Range<usize>>> = None;
    let mut url_idx = 0usize;
    let mut check_and_push = |a: usize, b: usize| {
        let u = urls.get_or_insert_with(|| addresses(s));
        while url_idx < u.len() && u[url_idx].end <= b {
            url_idx += 1;
        }
        if url_idx < u.len() && u[url_idx].start <= a && b < u[url_idx].end {
            return;
        }
        if !joined(a, b) {
            out.push(b);
        }
    };

    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b < 0x80 {
            i += 1;
            continue;
        }
        if i > 0
            && b >= 0xE3
            && bytes[i - 1].is_ascii_alphanumeric()
            && let Some(c) = s[i..].chars().next()
            && is_han(c)
        {
            check_and_push(i - 1, i);
        }
        while i < len && bytes[i] >= 0x80 {
            i += 1;
        }
        if i < len
            && bytes[i].is_ascii_alphanumeric()
            && let Some(p) = s[..i].chars().next_back()
            && is_han(p)
        {
            check_and_push(i - p.len_utf8(), i);
        }
    }
    out
}

#[cfg(test)]
fn spaced(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let mut at = 0;
    for g in gaps(s, |_, _| false) {
        out.push_str(&s[at..g]);
        out.push(' ');
        at = g;
    }
    out.push_str(&s[at..]);
    out
}

pub fn text_gaps(t: &RichText) -> Vec<usize> {
    if t.runs.is_empty() || t.text.len() < 4 {
        return vec![];
    }
    if t.runs.len() == 1 {
        let m = &t.runs[0].marks;
        if m.inline.is_some() || m.code || m.link.is_some() {
            return vec![];
        }
        return gaps(&t.text, |_, _| false);
    }
    if !t.runs.iter().any(|r| r.marks.inline.is_some() || r.marks.code || r.marks.link.is_some()) {
        return gaps(&t.text, |_, _| false);
    }
    let runs: Vec<(Range<usize>, &Marks)> = t.spans().collect();
    let at = |i: usize| runs.partition_point(|(r, _)| r.end <= i).min(runs.len().saturating_sub(1));
    gaps(&t.text, |a, b| {
        let (Some((_, x)), Some((_, y))) = (runs.get(at(a)), runs.get(at(b))) else { return false };
        x.inline.is_some() || y.inline.is_some() || x.code && y.code || x.link.is_some() && x.link == y.link
    })
}

pub fn insert_spaces(t: &mut RichText, gaps: &[usize]) {
    if gaps.is_empty() {
        return;
    }
    if gaps.len() == 1 || !gaps.windows(2).all(|w| w[0] < w[1]) {
        for &g in gaps.iter().rev() {
            let m = t.marks_at(g);
            t.insert_plain(g, " ", Marks { code: false, link: None, inline: None, ..m });
        }
        return;
    }
    if t.runs.len() == 1 {
        let m = &t.runs[0].marks;
        if !m.code && m.link.is_none() && m.annotation.is_none() && m.inline.is_none() && m.comments.is_empty() {
            let mut text = String::with_capacity(t.text.len() + gaps.len());
            let mut cursor = 0usize;
            for &g in gaps {
                let g = t.text.floor_char_boundary(g.min(t.text.len()));
                if g > cursor {
                    text.push_str(&t.text[cursor..g]);
                    cursor = g;
                }
                text.push(' ');
            }
            text.push_str(&t.text[cursor..]);
            t.runs[0].len = text.len();
            t.text = text;
            return;
        }
    }
    let mut out = RichText {
        text: String::with_capacity(t.text.len() + gaps.len()),
        runs: Vec::with_capacity(t.runs.len() + gaps.len()),
    };
    let mut run_idx = 0usize;
    let mut run_start = 0usize;
    let mut cursor = 0usize;
    let push_slice = |out: &mut RichText, t: &RichText, run_idx: &mut usize, run_start: &mut usize, from: usize, to: usize| {
        let mut pos = from;
        while pos < to && *run_idx < t.runs.len() {
            let run_end = *run_start + t.runs[*run_idx].len;
            if run_end <= pos {
                *run_start = run_end;
                *run_idx += 1;
                continue;
            }
            let take_end = to.min(run_end);
            out.push(&t.text[pos..take_end], t.runs[*run_idx].marks.clone());
            pos = take_end;
            if pos == run_end {
                *run_start = run_end;
                *run_idx += 1;
            }
        }
    };
    for &g in gaps {
        let g = t.text.floor_char_boundary(g.min(t.text.len()));
        if g > cursor {
            push_slice(&mut out, t, &mut run_idx, &mut run_start, cursor, g);
            cursor = g;
        }
        let m = t.marks_at(g);
        out.push(" ", Marks { code: false, link: None, inline: None, ..m });
    }
    if cursor < t.text.len() {
        push_slice(&mut out, t, &mut run_idx, &mut run_start, cursor, t.text.len());
    }
    *t = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_between_han_and_latin() {
        for (a, b) in [
            ("用iPhone拍了3张照片", "用 iPhone 拍了 3 张照片"),
            ("Oh My Notes是一个编辑器", "Oh My Notes 是一个编辑器"),
            ("已经 有空格 a 中", "已经 有空格 a 中"),
            ("你好，world！", "你好，world！"),
            ("（A）中", "（A）中"),
            ("100%的人", "100%的人"),
            ("C++语言", "C++语言"),
            ("ひらがなabc", "ひらがなabc"),
            ("한국어abc", "한국어abc"),
            ("漢字abc", "漢字 abc"),
            ("𠀀a", "𠀀 a"),
            ("见https://例子.com/路径abc", "见 https://例子.com/路径abc"),
            ("看www.a.com/文章", "看 www.a.com/文章"),
            ("写信给me@a.com", "写信给 me@a.com"),
            ("", ""),
        ] {
            assert_eq!(spaced(a), b, "{a}");
        }
        assert_eq!(spaced(&spaced("中a文b")), "中 a 文 b");
    }

    #[test]
    fn rich_text_keeps_code_links_and_objects() {
        let mut t = RichText::plain("在");
        t.push("code中文", Marks { code: true, ..Default::default() });
        t.push("里", Marks::default());
        t.push("链接a", Marks { link: Some("https://a.b".into()), ..Default::default() });
        t.push("b", Marks { bold: true, ..Default::default() });
        t.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(crate::model::InlineKind::Equation("x".into()))), ..Default::default() });
        t.push("中", Marks::default());
        let g = text_gaps(&t);
        assert_eq!(g, vec!["在".len()]);
        insert_spaces(&mut t, &g);
        assert_eq!(t.text, "在 code中文里链接ab\u{fffc}中");
        assert!(!t.spans().next().unwrap().1.code);
        assert_eq!(t.spans().next().unwrap().0, 0.."在 ".len());
    }

    #[test]
    fn insert_spaces_multi_gap_matches_reverse_insert() {
        let mut a = RichText::default();
        a.push("用iPhone拍了3张", Marks { bold: true, ..Default::default() });
        a.push("照片在MacBook上编辑Rust代码", Marks::default());
        let mut b = a.clone();
        let g = text_gaps(&a);
        assert!(g.len() > 4);
        insert_spaces(&mut a, &g);
        for &pos in g.iter().rev() {
            let m = b.marks_at(pos);
            b.insert_plain(pos, " ", Marks { code: false, link: None, inline: None, ..m });
        }
        assert_eq!(a, b);
    }
}
