use super::*;

const ILLEGAL: [(char, char); 9] = [('/', '／'), ('\\', '＼'), (':', '：'), ('*', '＊'), ('?', '？'), ('"', '＂'), ('<', '＜'), ('>', '＞'), ('|', '｜')];
const NAME_BYTES: usize = 120;

pub fn file_name_for(title: &str) -> String {
    let mut s: String = title.chars().map(|c| match ILLEGAL.iter().find(|(a, _)| *a == c) {
        Some((_, b)) => *b,
        None if c.is_control() => ' ',
        None => c,
    }).collect();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    let mut s = if s.is_empty() { crate::model::untitled().to_string() } else { s.to_string() };
    if s.len() > NAME_BYTES {
        let mut end = NAME_BYTES;
        while !s.is_char_boundary(end) { end -= 1; }
        s.truncate(end);
        s = s.trim_end_matches(['.', ' ']).to_string();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit() && stem.as_bytes()[3] != b'0');
    if reserved { s.insert(stem.len(), '_'); }
    s
}

pub(super) fn name_fits(stem: &str, base: &str) -> bool {
    let number = |n: &str| !n.starts_with('0') && n.parse::<u32>().is_ok_and(|n| n >= 2);
    stem == base || stem.strip_prefix(base).and_then(|r| r.strip_prefix(' '))
        .is_some_and(|r| number(r) || r.strip_prefix('(').and_then(|r| r.strip_suffix(')')).is_some_and(number))
}

pub(super) fn numbered(base: &str, n: u32) -> String { format!("{base} ({n})") }

pub(super) fn unnumbered(stem: &str) -> &str {
    match stem.rsplit_once(' ') {
        Some((head, n)) if !head.is_empty() && name_fits(stem, head) && !n.is_empty() => head,
        _ => stem,
    }
}

pub(super) fn parent_rel(rel: &str) -> &str { rel.rsplit_once('/').map_or("", |(d, _)| d) }
pub(super) fn base_name(rel: &str) -> &str { rel.rsplit_once('/').map_or(rel, |(_, n)| n) }
pub(super) fn stem_of(name: &str) -> &str { name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or(name, |(s, _)| s) }
pub(super) fn join_rel(dir: &str, name: &str) -> String { if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") } }

pub fn relative(from: &str, to: &str) -> String {
    let a: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    let b: Vec<&str> = to.split('/').filter(|s| !s.is_empty()).collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<&str> = std::iter::repeat_n("..", a.len() - common).collect();
    parts.extend(&b[common..]);
    parts.join("/")
}

pub fn resolve(from: &str, href: &str) -> Option<String> {
    if href.is_empty() || href.starts_with('/') || href.starts_with('\\') || href.contains("://") || href.starts_with('#') { return None; }
    let href = href.split(['#', '?']).next().unwrap_or("");
    let mut parts: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    for p in href.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => { parts.pop()?; }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub fn file_link(url: &str) -> bool {
    !url.starts_with(['#', '?']) && !url.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("www.")) && crate::paste::relative_link(url)
}

pub fn link_path(from: &str, href: &str) -> Option<String> {
    if !file_link(href) { return None; }
    let path = crate::markdown::percent_decode(href.split(['#', '?']).next().unwrap_or(""));
    let mut parts: Vec<&str> = from.split('/').filter(|s| !s.is_empty()).collect();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => { parts.pop(); }
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(super) fn rebase_link(from: &str, to: &str, href: &str, moved: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let path = link_path(from, href)?;
    let target = moved(&path).unwrap_or(path);
    let at = href.find(['#', '?']).unwrap_or(href.len());
    let mut new = relative(to, &target);
    if new.is_empty() { return None; }
    if href.starts_with("./") && !new.starts_with("../") { new.insert_str(0, "./"); }
    if href[..at].contains('%') { new = new.replace('%', "%25").replace(' ', "%20").replace('(', "%28").replace(')', "%29"); }
    new.push_str(&href[at..]);
    (new != href).then_some(new)
}

#[derive(Default)]
pub(super) struct Scan {
    pub dirs: Vec<String>,
    pub docs: Vec<String>,
    pub pending: Vec<String>,
    pub partial: bool,
    pub empty: Vec<String>,
    pub skipped: Vec<String>,
    pub left: Vec<String>,
    pub pictured: Vec<(String, Vec<String>)>,
}

impl Scan {
    pub fn hider(&self) -> impl Fn(&str) -> bool + '_ {
        let skipped: HashSet<&str> = self.skipped.iter().map(String::as_str).collect();
        let empty: HashSet<&str> = self.empty.iter().map(String::as_str).collect();
        let left: HashSet<&str> = self.left.iter().map(String::as_str).collect();
        move |key: &str| {
            let rel = key.trim_end_matches('/');
            let mut up = rel;
            while let Some((dir, _)) = up.rsplit_once('/') { if skipped.contains(dir) { return true } up = dir; }
            if key.ends_with('/') { skipped.contains(rel) || empty.contains(rel) } else { left.contains(rel) }
        }
    }
}

pub(super) fn scan(root: &Path, ours: &mut dyn FnMut(&str, &Path, DocKind, bool) -> bool) -> Scan {
    scan_observing(root, ours, &mut |_| {})
}

pub(super) fn scan_observing(root: &Path, ours: &mut dyn FnMut(&str, &Path, DocKind, bool) -> bool, observe: &mut impl FnMut(&Path)) -> Scan {
    fn walk(root: &Path, rel: &str, rules: &mut Vec<crate::shown::Ignore>, ours: &mut dyn FnMut(&str, &Path, DocKind, bool) -> bool, out: &mut Scan, observe: &mut impl FnMut(&Path)) -> (bool, bool) {
        let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
        observe(&dir);
        let Ok(rd) = crate::vfs::read_dir(&dir) else { out.partial = true; return (false, false) };
        let mut entries = vec![];
        for e in rd {
            let Ok(e) = e else { out.partial = true; continue };
            let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
            let Ok(kind) = e.file_type() else { out.partial = true; continue };
            entries.push((name, kind));
        }
        let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
        let git = entries.iter().any(|(n, k)| n == ".git" && (k.fs_is_dir() || k.fs_is_file()));
        let ignore = entries.iter().any(|(n, k)| n == ".gitignore" && k.fs_is_file());
        if git && let Some(x) = crate::shown::exclude_of(&dir.join(".git")) { observe(&x); }
        if ignore { observe(&dir.join(".gitignore")); }
        let pushed = crate::shown::Ignore::read(&dir, rel, git, ignore);
        let n_rules = pushed.len();
        rules.extend(pushed);
        let (mut shows, mut pictured, mut pics) = (false, false, vec![]);
        for (name, kind) in entries {
            if let Some(real) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) {
                let child = join_rel(rel, real);
                if crate::store::DocKind::of_name(real).is_some() && !crate::shown::ignored(rules, &child, false) { out.pending.push(child); shows = true; }
                continue;
            }
            if name.starts_with('.') { continue; }
            let child = join_rel(rel, &name);
            if kind.fs_is_dir() {
                if crate::shown::skips_folder(&dir.join(&name), &name, base_name(rel), &names) || crate::shown::ignored(rules, &child, true) { out.skipped.push(child); continue; }
                match walk(root, &child, rules, ours, out, observe) {
                    (true, _) => { out.dirs.push(child); shows = true; }
                    (false, p) => { pictured |= p; out.empty.push(child); }
                }
            } else if kind.fs_is_file() && let Some((k, md)) = crate::store::DocKind::of_name(&name) && !stem_of(&name).is_empty() {
                if crate::shown::ignored(rules, &child, false) || !ours(&child, &dir.join(&name), k, md) { out.left.push(child); }
                else { out.docs.push(child); shows = true; }
            } else if kind.fs_is_file() && crate::shown::is_picture(&name) && !crate::shown::ignored(rules, &child, false) { pics.push(child); }
        }
        rules.truncate(rules.len() - n_rules);
        pictured |= !pics.is_empty();
        if !shows && pictured && !rel.is_empty() { out.pictured.push((rel.to_string(), pics)); }
        (shows || (!rel.is_empty() && names.iter().all(|n| n.starts_with('.') && !n.ends_with(".icloud"))), pictured)
    }
    let mut out = Scan::default();
    walk(root, "", &mut vec![], ours, &mut out, observe);
    out
}

pub(super) fn download(path: &Path) {
    static ASKED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut asked = ASKED.lock().unwrap();
    if asked.iter().any(|p| p == path) { return; }
    asked.push(path.to_path_buf());
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/brctl").arg("download").arg(path).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}

pub(super) fn placeholder(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}.icloud")))
}

pub(super) fn each_inline(doc: &mut Document, f: &mut dyn FnMut(&mut crate::model::Inline)) {
    fn walk(blocks: &mut [crate::model::Block], f: &mut dyn FnMut(&mut crate::model::Inline)) {
        for b in blocks {
            for r in &mut b.text.runs { if let Some(i) = r.marks.inline.as_mut() { f(i); } }
            walk(&mut b.children, f);
            if let crate::model::BlockKind::Table(t) = &mut b.kind {
                for row in &mut t.rows { for cell in row { walk(&mut cell.blocks, f); } }
            }
        }
    }
    walk(&mut doc.blocks, f);
}

pub(super) fn each_inline_ref(doc: &Document, f: &mut dyn FnMut(&crate::model::Inline)) {
    fn walk(blocks: &[crate::model::Block], f: &mut dyn FnMut(&crate::model::Inline)) {
        for b in blocks {
            for r in &b.text.runs { if let Some(i) = r.marks.inline.as_ref() { f(i); } }
            walk(&b.children, f);
            if let crate::model::BlockKind::Table(t) = &b.kind {
                for row in &t.rows { for cell in row { walk(&cell.blocks, f); } }
            }
        }
    }
    walk(&doc.blocks, f);
}

pub(super) fn hide_assets_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if in_tag && rest.starts_with("=\"assets/") {
            out.push_str("=\".assets/");
            rest = &rest["=\"assets/".len()..];
            continue;
        }
        match c { '<' => in_tag = true, '>' => in_tag = false, _ => {} }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub(super) fn hide_assets_md(text: &str) -> String {
    text.replace("](assets/", "](.assets/").replace("src=\"assets/", "src=\".assets/").replace("](<assets/", "](<.assets/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_file_names() {
        assert_eq!(file_name_for("周报"), "周报");
        assert_eq!(file_name_for("a/b\\c:d*e?f\"g<h>i|j"), "a／b＼c：d＊e？f＂g＜h＞i｜j");
        assert_eq!(file_name_for("  ..隐藏. "), "隐藏");
        assert_eq!(file_name_for(""), crate::model::UNTITLED);
        assert_eq!(file_name_for("..."), crate::model::UNTITLED);
        assert_eq!(file_name_for("一\n二\t三"), "一 二 三");
        assert_eq!(file_name_for("con"), "con_");
        assert_eq!(file_name_for("COM3.txt"), "COM3_.txt");
        assert_eq!(file_name_for("COM0"), "COM0");
        assert_eq!(file_name_for("console"), "console");
        let long = file_name_for(&"字".repeat(100));
        assert!(long.len() <= 120 && long.chars().all(|c| c == '字'));
    }

    #[test]
    fn numbered_names() {
        assert!(name_fits("周报", "周报") && name_fits("周报 2", "周报") && name_fits("周报 12", "周报"));
        assert!(name_fits("周报 (2)", "周报") && name_fits("周报 (12)", "周报"));
        assert!(!name_fits("周报 (1)", "周报") && !name_fits("周报 (02)", "周报") && !name_fits("周报 (2", "周报") && !name_fits("周报 2)", "周报") && !name_fits("周报(2)", "周报"));
        assert_eq!((unnumbered("周报 (2)"), unnumbered("周报 2"), unnumbered("周报 (x)"), unnumbered("(2)")), ("周报", "周报", "周报 (x)", "(2)"));
        assert!(!name_fits("周报 1", "周报") && !name_fits("周报 02", "周报") && !name_fits("周报2", "周报") && !name_fits("周", "周报"));
        assert_eq!(unnumbered("周报 3"), "周报");
        assert_eq!(unnumbered("周报"), "周报");
        assert_eq!(unnumbered("Q 1"), "Q 1");
    }

    #[test]
    fn relative_paths() {
        assert_eq!(relative("", "a.xml"), "a.xml");
        assert_eq!(relative("工作", "工作/周报.xml"), "周报.xml");
        assert_eq!(relative("工作/子", "随手记.md"), "../../随手记.md");
        assert_eq!(relative("工作/子", "工作/其他/b.xml"), "../其他/b.xml");
        for (from, to) in [("", "a/b.xml"), ("a/b", "a/c/d.xml"), ("x", "y.md")] {
            assert_eq!(resolve(from, &relative(from, to)).as_deref(), Some(to));
        }
        assert_eq!(resolve("", "../a.xml"), None);
        assert_eq!(resolve("a", "https://x/y"), None);
        assert_eq!(resolve("a", "./b/../c.xml#x"), Some("a/c.xml".into()));
    }

    #[test]
    fn assets_hidden_only_in_tags() {
        let x = "<title cover=\"assets/c.png\">T</title>\n<p>=\"assets/x\"</p>\n<img src=\"assets/i.png\"/>";
        assert_eq!(hide_assets_xml(x), "<title cover=\".assets/c.png\">T</title>\n<p>=\"assets/x\"</p>\n<img src=\".assets/i.png\"/>");
    }
}
