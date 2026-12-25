use crate::settings::Lang;

#[macro_export]
macro_rules! localized_count {
    ($n:expr, $zh:literal, $one:literal, $other:literal $(, $arg:expr)* $(,)?) => {
        if $n == 1 { $crate::localized_format!($zh, $one $(, $arg)*) } else { $crate::localized_format!($zh, $other $(, $arg)*) }
    };
}
use std::collections::HashMap;

include!(concat!(env!("OUT_DIR"), "/l10n_table.rs"));

fn lang_col(lang: Lang) -> Option<usize> {
    match lang {
        Lang::ZhTw => Some(0),
        Lang::Ja => Some(1),
        Lang::Ko => Some(2),
        Lang::Fr => Some(3),
        Lang::Es => Some(4),
        Lang::Ar => Some(5),
        Lang::Tr => Some(6),
        Lang::Vi => Some(7),
        Lang::Zh | Lang::En => None,
    }
}

const fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h
}

fn unpack_bytes(packed: u32) -> &'static [u8] {
    let off = (packed >> 11) as usize;
    let len = (packed & 0x7ff) as usize;
    &POOL[off..off + len]
}

fn unpack(packed: u32) -> Option<&'static str> {
    if packed == 0 { return None; }
    std::str::from_utf8(unpack_bytes(packed)).ok()
}

#[cfg(test)]
fn strings(lang: Lang) -> Vec<(&'static str, &'static str)> {
    let Some(col) = lang_col(lang) else { return Vec::new(); };
    KEYS.iter().zip(VALS.iter()).filter_map(|(&k, row)| Some((unpack(k)?, unpack(row[col])?))).collect()
}

pub fn get(lang: Lang, zh: &str) -> Option<&'static str> {
    let col = lang_col(lang)?;
    let key = zh.as_bytes();
    let mask = BUCKETS.len() - 1;
    let mut slot = (fnv1a(key) as usize) & mask;
    loop {
        let row = BUCKETS[slot];
        if row == u16::MAX { return None; }
        let idx = row as usize;
        if unpack_bytes(KEYS[idx]) == key {
            return unpack(VALS[idx][col]);
        }
        slot = (slot + 1) & mask;
    }
}

pub fn refill(lang: Lang, template: &str, text: &str) -> Option<String> {
    let target = get(lang, template)?;
    fill(lang, target, &read_back(template, text)?)
}

pub fn refill_any(lang: Lang, text: &str) -> Option<String> {
    let col = lang_col(lang)?;
    for &row in TEMPLATES {
        let Some(target) = unpack(VALS[row as usize][col]) else { continue };
        let Some(zh) = unpack(KEYS[row as usize]) else { continue };
        let prefix = zh.split(['{', '}']).next().unwrap_or("");
        if !text.starts_with(prefix) { continue; }
        if let Some(values) = read_back(zh, text) && let Some(out) = fill(lang, target, &values) {
            return Some(out);
        }
    }
    None
}

#[derive(Debug, PartialEq)]
enum Piece { Lit(String), Arg(String), Plural(String, String) }

fn pieces(template: &str) -> Option<Vec<Piece>> {
    let (mut out, mut lit, mut next) = (Vec::new(), String::new(), 0);
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => { chars.next(); lit.push('{'); }
            '}' if chars.peek() == Some(&'}') => { chars.next(); lit.push('}'); }
            '{' => {
                let mut inner = String::new();
                loop { match chars.next()? { '}' => break, c => inner.push(c) } }
                let (head, forms) = match inner.split_once('|') { Some((h, f)) => (h, Some(f)), None => (inner.as_str(), None) };
                let name = head.split(':').next().unwrap_or("").trim();
                let key = if name.is_empty() { next += 1; (next - 1).to_string() } else { name.to_string() };
                if !lit.is_empty() { out.push(Piece::Lit(std::mem::take(&mut lit))); }
                out.push(match forms { Some(f) => Piece::Plural(key, f.to_string()), None => Piece::Arg(key) });
            }
            c => lit.push(c),
        }
    }
    if !lit.is_empty() { out.push(Piece::Lit(lit)); }
    Some(out)
}

fn read_back(template: &str, text: &str) -> Option<HashMap<String, String>> {
    let pieces = pieces(template)?;
    let (mut values, mut rest, mut i) = (HashMap::new(), text, 0);
    while i < pieces.len() {
        match &pieces[i] {
            Piece::Lit(s) => rest = rest.strip_prefix(s.as_str())?,
            Piece::Arg(key) | Piece::Plural(key, _) => {
                let value = match pieces.get(i + 1) {
                    None => std::mem::take(&mut rest),
                    Some(Piece::Lit(s)) if i + 2 == pieces.len() => { let v = rest.strip_suffix(s.as_str())?; rest = ""; v }
                    Some(Piece::Lit(s)) => { let (v, next) = rest.split_once(s.as_str())?; rest = next; v }
                    Some(Piece::Arg(_) | Piece::Plural(..)) => return None,
                };
                if values.insert(key.clone(), value.to_string()).is_some_and(|old| old != value) { return None; }
                i += 1;
            }
        }
        i += 1;
    }
    rest.is_empty().then_some(values)
}

fn fill(lang: Lang, target: &str, values: &HashMap<String, String>) -> Option<String> {
    pieces(target)?.into_iter().map(|p| match p {
        Piece::Lit(s) => Some(s),
        Piece::Arg(key) => values.get(&key).cloned(),
        Piece::Plural(key, forms) => values.get(&key).map(|v| plural(lang, &forms, v)),
    }).collect()
}

fn plural(lang: Lang, forms: &str, value: &str) -> String {
    use icu_plurals::{PluralCategory, PluralRules};
    thread_local! {
        static RULES: Vec<Option<PluralRules>> = Lang::ALL.iter().map(|l| {
            let locale = icu_locale_core::Locale::try_from_str(l.code()).ok()?;
            PluralRules::try_new_cardinal(locale.into()).ok()
        }).collect();
    }
    let i = Lang::ALL.iter().position(|l| *l == lang);
    let category = value.trim().parse::<u64>().ok().and_then(|n| RULES.with(|r| Some(r[i?].as_ref()?.category_for(n))));
    let mut other = None;
    for form in forms.split('|') {
        let Some((name, text)) = form.split_once(':') else { continue };
        let name = PluralCategory::get_for_cldr_string(name.trim());
        if name.is_some() && name == category { return text.replace('#', value); }
        if name == Some(PluralCategory::Other) { other = Some(text); }
    }
    other.unwrap_or(value).replace('#', value)
}

#[cfg(test)]
mod tests {
    use fdl_core::vfs::PathExt as _;
    use super::*;

    #[test]
    fn values_are_read_back_into_the_translation() {
        let values = read_back("{vy}年 {vm}月", "2026年 11月").unwrap();
        assert_eq!(fill(Lang::Ko, "{vy}년 {vm}월", &values).as_deref(), Some("2026년 11월"));
        let values = read_back("无法清理过期回收站文档 {}：{}", "无法清理过期回收站文档 笔记：甲.xml：Permission denied").unwrap();
        assert_eq!(fill(Lang::Ko, "{1} — {0}", &values).as_deref(), Some("甲.xml：Permission denied — 笔记"), "middle literals split at their first match");
        let values = read_back("已删除「{}」", "已删除「a」b」").unwrap();
        assert_eq!(values["0"], "a」b", "the last literal is matched from the end");
        assert_eq!(read_back("{h:02}:{mi:02}", "09:05").unwrap()["mi"], "05");
        assert!(read_back("{a}{b}", "12").is_none(), "adjacent placeholders are ambiguous");
        assert!(read_back("已选 {n} 项", "Selected: 3").is_none());
        assert!(fill(Lang::Ko, "{missing}", &values).is_none());
        assert_eq!(pieces("{{x}} {}").unwrap(), vec![Piece::Lit("{x} ".into()), Piece::Arg("0".into())]);
    }

    #[test]
    fn counts_pick_their_plural_form() {
        let forms = "{n|one:ملف واحد|two:ملفان|few:# ملفات|many:# ملفًا|other:# ملف}";
        let say = |n: &str| fill(Lang::Ar, forms, &HashMap::from([("n".to_string(), n.to_string())])).unwrap();
        assert_eq!([say("1"), say("2"), say("3"), say("10"), say("11"), say("99"), say("100"), say("102"), say("103")],
            ["ملف واحد", "ملفان", "3 ملفات", "10 ملفات", "11 ملفًا", "99 ملفًا", "100 ملف", "102 ملف", "103 ملفات"]);
        assert_eq!(say("0"), "0 ملف", "no zero form: other");
        assert_eq!(say("x"), "x ملف", "not a number: other");
        assert_eq!(refill(Lang::Ar, "{} 分钟前", "2 分钟前").as_deref(), Some("قبل دقيقتين"));
        assert_eq!(refill(Lang::Ar, "文件夹里有 {} 个文件，一次最多导入 {} 个", "文件夹里有 5 个文件，一次最多导入 500 个").as_deref(),
            Some("يحتوي المجلد على 5 ملفات، ويمكن استيراد 500 كحد أقصى في المرة الواحدة"), "positions count past a plural");
        assert_eq!(refill(Lang::Ar, "已选 {n} 条记录", "已选 2 条记录").as_deref(), Some("سجلان محددان"), "a named count");
        assert_eq!(refill(Lang::Ko, "符合以下{}条件", "符合以下\u{1}条件").as_deref(), Some("다음 조건을 \u{1} 충족"));
    }

    #[test]
    fn plural_forms_are_well_formed() {
        for lang in Lang::ALL {
            for (_, tr) in strings(lang) {
                for p in pieces(tr).unwrap() {
                    let Piece::Plural(_, forms) = p else { continue };
                    let names: Vec<_> = forms.split('|').map(|f| f.split_once(':').unwrap_or_else(|| panic!("{lang:?} {tr:?}: form without a category")).0).collect();
                    for n in &names { assert!(icu_plurals::PluralCategory::get_for_cldr_string(n).is_some(), "{lang:?} {tr:?}: unknown category {n:?}"); }
                    assert!(names.contains(&"other"), "{lang:?} {tr:?} lacks other");
                }
            }
        }
    }

    #[test]
    fn translations_only_use_their_templates_placeholders() {
        for lang in Lang::ALL {
            for (zh, tr) in strings(lang) {
                let keys = |s: &str| -> Vec<String> { pieces(s).unwrap_or_else(|| panic!("bad template {s:?}")).into_iter().filter_map(|p| match p { Piece::Arg(k) | Piece::Plural(k, _) => Some(k), Piece::Lit(_) => None }).collect() };
                let have = keys(zh);
                for key in keys(tr) { assert!(have.contains(&key), "{lang:?} {tr:?} uses {{{key}}}, which {zh:?} lacks"); }
            }
        }
    }

    #[test]
    fn every_key_is_in_the_source() {
        fn walk(dir: &std::path::Path, out: &mut String) {
            for entry in fdl_core::vfs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.fs_is_dir() { if path.file_name().is_some_and(|n| n != "l10n") { walk(&path, out); } }
                else if path.extension().is_some_and(|e| e == "rs") { out.push_str(&fdl_core::vfs::read_to_string(path).unwrap()); }
            }
        }
        let mut source = String::new();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        walk(&root.join("src"), &mut source);
        walk(&root.join("crates/core/src"), &mut source);
        for lang in Lang::ALL {
            let stale: Vec<_> = strings(lang).iter().map(|(zh, _)| *zh).filter(|zh| !source.contains(&format!("\"{}\"", zh.escape_debug()))).collect();
            assert!(stale.is_empty(), "{lang:?} keys not found in the source: {stale:#?}");
        }
        for lang in Lang::ALL {
            let mut seen = std::collections::HashSet::new();
            for (zh, tr) in strings(lang) {
                assert!(seen.insert(zh), "{lang:?} has {zh:?} twice");
                assert!(!tr.trim().is_empty(), "{lang:?} has empty translation for {zh:?}");
            }
        }
    }

    fn has_cjk(s: &str) -> bool {
        s.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'))
    }

    fn unescape_lit(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') if chars.peek() == Some(&'{') => {
                    chars.next();
                    let mut hex = String::new();
                    for h in chars.by_ref() {
                        if h == '}' { break }
                        hex.push(h);
                    }
                    if let Ok(code) = u32::from_str_radix(&hex, 16) && let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                }
                Some(other) => out.push(other),
                None => break,
            }
        }
        out
    }

    fn without_test_mods(text: &str) -> String {
        let re = regex::Regex::new(r"(?m)^\s*#\[cfg\((?:all\()?test\b[^\]]*\]\s*mod\s+\w+\s*\{").unwrap();
        let mut cur = text.to_string();
        while let Some(m) = re.find(&cur) {
            let bytes = cur.as_bytes();
            let (mut depth, mut i, mut in_str) = (1usize, m.end(), false);
            while depth > 0 && i < bytes.len() {
                let b = bytes[i];
                if in_str {
                    if b == b'\\' { i += 1; } else if b == b'"' { in_str = false; }
                } else if b == b'"' {
                    in_str = true;
                } else if b == b'{' {
                    depth += 1;
                } else if b == b'}' {
                    depth -= 1;
                }
                i += 1;
            }
            let newlines = cur[m.start()..i].bytes().filter(|&b| b == b'\n').count();
            cur.replace_range(m.start()..i, &"\n".repeat(newlines));
        }
        cur
    }

    fn collect_source_keys(root: &std::path::Path) -> std::collections::BTreeSet<String> {
        const LIT: &str = r#""((?:[^"\\]|\\.)*)""#;
        let re_table = regex::Regex::new(&format!(r"{LIT}\s*=>\s*{LIT}")).unwrap();
        let re_tr = regex::Regex::new(&format!(r"\btr\(\s*{LIT}\s*,\s*{LIT}")).unwrap();
        let re_fmt = regex::Regex::new(&format!(r"localized_format!\(\s*{LIT}\s*,\s*{LIT}")).unwrap();
        let re_pair = regex::Regex::new(&format!(r#"\(\s*(?:[^(),"]+,\s*)?{LIT}\s*,\s*{LIT}\s*[,)]"#)).unwrap();
        let mut keys = std::collections::BTreeSet::new();
        fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
            for entry in fdl_core::vfs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.fs_is_dir() {
                    if path.file_name().is_some_and(|n| n != "l10n") { walk(&path, files); }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    files.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(&root.join("src"), &mut files);
        files.sort();
        for path in files {
            let text = without_test_mods(&fdl_core::vfs::read_to_string(path).unwrap());
            for re in [&re_table, &re_tr, &re_fmt] {
                for cap in re.captures_iter(&text) {
                    let zh = unescape_lit(&cap[1]);
                    if has_cjk(&zh) { keys.insert(zh); }
                }
            }
            for cap in re_pair.captures_iter(&text) {
                let (zh, en) = (unescape_lit(&cap[1]), unescape_lit(&cap[2]));
                if has_cjk(&zh) && !has_cjk(&en) { keys.insert(zh); }
            }
        }
        keys
    }

    #[test]
    fn missing_translations_do_not_regress() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let source_keys = collect_source_keys(root);
        assert!(source_keys.len() >= 1000, "unexpectedly few l10n source keys: {}", source_keys.len());
        for lang in Lang::ALL {
            let max_missing = match lang {
                Lang::Zh | Lang::En => continue,
                Lang::Vi => 73,
                Lang::ZhTw | Lang::Ja | Lang::Ko | Lang::Es | Lang::Fr | Lang::Ar | Lang::Tr => 115,
            };
            let have: std::collections::HashSet<&str> = strings(lang).iter().map(|(zh, _)| *zh).collect();
            let missing: Vec<&String> = source_keys.iter().filter(|k| !have.contains(k.as_str())).collect();
            assert!(
                missing.len() <= max_missing,
                "{lang:?} regressed to {} missing translations (baseline <= {max_missing}); translate new UI strings or update baseline:\n{missing:#?}",
                missing.len()
            );
        }
    }
}
