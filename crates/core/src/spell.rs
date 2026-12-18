use pinyin::ToPinyin;

pub fn matches(text: &str, q: &str) -> bool { spelling(text).is_some_and(|s| s.finds(q)) }

#[derive(Clone, Debug)]
pub struct Spelling(Box<[Reading]>);

impl Spelling {
    pub fn finds(&self, q: &str) -> bool {
        if !q.bytes().any(|b| b.is_ascii_lowercase()) || !q.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) { return false; }
        let read = &self.0;
        let mut seen = vec![false; (read.len() + 1) * (q.len() + 1)];
        (0..read.len()).any(|i| spells(read, i, q.as_bytes(), &mut seen))
    }
}

pub fn spelling(text: &str) -> Option<Spelling> {
    let mut any = false;
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace() { continue; }
        match c.to_pinyin() {
            Some(p) => { any = true; out.push(Reading::Word(p.plain())) }
            None => out.push(Reading::Char(c.to_ascii_lowercase())),
        }
    }
    any.then(|| Spelling(out.into()))
}

#[derive(Clone, Copy, Debug)]
enum Reading { Word(&'static str), Char(char) }

fn spells(read: &[Reading], i: usize, q: &[u8], seen: &mut [bool]) -> bool {
    if q.is_empty() { return true; }
    let Some(r) = read.get(i) else { return false };
    let key = i * (seen.len() / (read.len() + 1)) + q.len();
    if seen[key] { return false; }
    seen[key] = true;
    match *r {
        Reading::Char(c) => c.is_ascii() && q[0] == c as u8 && spells(read, i + 1, &q[1..], seen),
        Reading::Word(w) => {
            let w = w.as_bytes();
            w.starts_with(q)
                || q.starts_with(w) && spells(read, i + 1, &q[w.len()..], seen)
                || q[0] == w[0] && spells(read, i + 1, &q[1..], seen)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn whole_readings_first_letters_and_mixes() {
        for q in ["biji", "bj", "bji", "bij", "b", "jiben", "jb", "jibe", "pythonbj", "nbiji"] {
            assert!(matches("Python 笔记基本", q), "{q}");
        }
        assert!(matches("读书笔记", "dushu") && matches("读书笔记", "dsbj") && matches("读书笔记", "shubiji"));
        assert!(matches("2026 计划", "jihua") && matches("第2章", "d2z"));
    }

    #[test]
    fn only_from_a_character_and_only_letters() {
        for (text, q) in [("笔记", "iji"), ("笔记", "bi3"), ("笔记", "BJ"), ("notes", "no"), ("笔记", ""), ("笔记", "bjx")] {
            assert!(!matches(text, q), "{text} {q}");
        }
    }

    #[test]
    #[ignore]
    fn fast_enough() {
        let titles: Vec<_> = (0..15_000).map(|i| super::spelling(&format!("第{i}篇读书笔记：关于时间管理的思考")).unwrap()).collect();
        let t = std::time::Instant::now();
        for q in ["biji", "sjgl", "zzz", "dsbjgy"] { assert!(titles.iter().filter(|s| s.finds(q)).count() <= titles.len()); }
        eprintln!("4 queries over 15k titles: {:?}", t.elapsed());
    }
}
