use crate::store::DocKind;
use crate::vfs::PathExt as _;
use std::path::Path;

pub const LIBRARY_FILES: [(&str, DocKind, bool); 10] = [
    ("xml", DocKind::Doc, false),
    ("md", DocKind::Doc, true), ("markdown", DocKind::Doc, true), ("mdown", DocKind::Doc, true),
    ("mdx", DocKind::Doc, true),
    ("html", DocKind::Doc, false), ("htm", DocKind::Doc, false),
    ("base", DocKind::Doc, false),
    ("excalidraw", DocKind::Board, false),
    ("sqlite", DocKind::Table, false),
];

pub const ATTACHMENTS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "pdf"];

pub fn is_attachment(name: &str) -> bool {
    name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).is_some_and(|(_, ext)| ATTACHMENTS.iter().any(|p| p.eq_ignore_ascii_case(ext)))
}

pub const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

pub fn is_picture(name: &str) -> bool {
    name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).is_some_and(|(_, ext)| PICTURES.iter().any(|p| p.eq_ignore_ascii_case(ext)))
}

pub fn kind_of_name(name: &str) -> Option<(DocKind, bool)> {
    let ext = name.rsplit_once('.').filter(|(s, _)| !s.is_empty())?.1;
    LIBRARY_FILES.iter().find(|(e, ..)| e.eq_ignore_ascii_case(ext)).map(|&(_, k, md)| (k, md))
}

const SKIP: &[&str] = &[
    ".git", ".hg", ".svn",
    "node_modules", "bower_components", "jspm_packages", ".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache", ".vite", ".angular", ".nyc_output", "storybook-static",
    "CMakeFiles",
    "__pycache__", ".venv", "venv", ".tox", ".nox", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".ipynb_checkpoints", ".eggs", "site-packages",
    ".gradle", ".idea", "DerivedData", "Pods", "Carthage", ".build", "xcuserdata",
    ".dart_tool", ".pub-cache", "elm-stuff", ".terraform", ".bundle", ".cache", ".sass-cache", ".docusaurus", ".expo", ".serverless",
    ".Trash", ".Trashes", ".Spotlight-V100", ".fseventsd", "$RECYCLE.BIN", "System Volume Information",
];

const BESIDE: &[(&str, &[&str])] = &[
    ("target", &["Cargo.toml", "pom.xml", "build.sbt"]),
    ("build", &["package.json", "build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts", "CMakeLists.txt", "setup.py", "pyproject.toml", "pubspec.yaml", "Package.swift", "*.xcodeproj", "meson.build"]),
    ("out", &["package.json", "tsconfig.json", "build.gradle", "build.gradle.kts", "CMakeLists.txt", "*.xcodeproj", "*.iml"]),
    ("dist", &["package.json", "tsconfig.json", "pyproject.toml", "setup.py", "setup.cfg"]),
    ("env", &["pyproject.toml", "setup.py", "setup.cfg", "requirements.txt", "Pipfile"]),
    ("vendor", &["go.mod", "composer.json", "Gemfile", "Cargo.toml"]),
    ("coverage", &["package.json", "pyproject.toml", "setup.py", "Cargo.toml", "go.mod"]),
];

pub fn skips_name(name: &str) -> bool { SKIP.contains(&name) || name.starts_with("cmake-build-") || name.ends_with(".egg-info") }

pub fn skips_dir(name: &str, parent: &str, beside: &[String]) -> bool {
    skips_name(name)
        || (name == "Caches" && parent == "Library")
        || BESIDE.iter().any(|(n, marks)| *n == name && beside.iter().any(|b| marks.iter().any(|m| match m.strip_prefix('*') { Some(ext) => b.ends_with(ext) && b.len() > ext.len(), None => b == m })))
}

pub fn cache_dir(path: &Path) -> bool { path.join("CACHEDIR.TAG").fs_is_file() }

pub fn skips_folder(path: &Path, name: &str, parent: &str, beside: &[String]) -> bool { skips_dir(name, parent, beside) || cache_dir(path) }

pub struct Ignore { base: String, rules: Vec<Rule> }
struct Rule { pat: Vec<char>, neg: bool, dir_only: bool, anchored: bool }

impl Ignore {
    pub fn parse(base: &str, text: &str) -> Self {
        let rules = text.lines().filter_map(|l| {
            let mut l = l.trim_end_matches('\r');
            while l.ends_with(' ') && !l.ends_with("\\ ") { l = &l[..l.len() - 1]; }
            if l.is_empty() || l.starts_with('#') { return None }
            let (neg, l) = match l.strip_prefix('!') { Some(r) => (true, r), None => (false, l.strip_prefix('\\').filter(|r| r.starts_with(['#', '!'])).unwrap_or(l)) };
            let (dir_only, l) = match l.strip_suffix('/') { Some(r) => (true, r), None => (false, l) };
            let anchored = l.contains('/');
            let l = l.strip_prefix('/').unwrap_or(l);
            (!l.is_empty()).then(|| Rule { pat: l.chars().collect(), neg, dir_only, anchored })
        }).collect();
        Ignore { base: base.to_string(), rules }
    }

    pub fn read(dir: &Path, rel: &str, has_git: bool, has_ignore: bool) -> Vec<Ignore> {
        let mut out = vec![];
        let mut add = |p: std::path::PathBuf| if let Ok(t) = crate::vfs::read_to_string(p) { out.push(Ignore::parse(rel, &t)) };
        if has_git && let Some(x) = exclude_of(&dir.join(".git")) { add(x); }
        if has_ignore { add(dir.join(".gitignore")); }
        out
    }

    fn says(&self, rel: &str, dir: bool) -> Option<bool> {
        let path = if self.base.is_empty() { rel } else { rel.strip_prefix(self.base.as_str())?.strip_prefix('/')? };
        let path: Vec<char> = path.chars().collect();
        let name_at = path.iter().rposition(|c| *c == '/').map_or(0, |i| i + 1);
        self.rules.iter().rev().find(|r| (dir || !r.dir_only) && glob(&r.pat, if r.anchored { &path } else { &path[name_at..] })).map(|r| !r.neg)
    }
}

pub fn exclude_of(dot_git: &Path) -> Option<std::path::PathBuf> {
    if dot_git.fs_is_dir() { return Some(dot_git.join("info").join("exclude")) }
    let text = crate::vfs::read_to_string(dot_git).ok()?;
    let gitdir = crate::paths::resolve(text.lines().next()?.strip_prefix("gitdir:")?.trim(), dot_git.parent()?);
    let common = crate::vfs::read_to_string(gitdir.join("commondir")).ok().map(|c| crate::paths::resolve(c.trim(), &gitdir)).unwrap_or(gitdir);
    Some(common.join("info").join("exclude"))
}

pub fn ignored(stack: &[Ignore], rel: &str, dir: bool) -> bool {
    stack.iter().rev().find_map(|i| i.says(rel, dir)).unwrap_or(false)
}

fn glob(p: &[char], s: &[char]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some('*') if p.get(1) == Some(&'*') => {
            let rest = &p[2..];
            if let Some(after) = rest.strip_prefix(&['/']) && glob(after, s) { return true }
            (0..=s.len()).any(|i| glob(rest, &s[i..]))
        }
        Some('*') => {
            for i in 0..=s.len() {
                if glob(&p[1..], &s[i..]) { return true }
                if s.get(i) == Some(&'/') { break }
            }
            false
        }
        Some('?') => s.first().is_some_and(|c| *c != '/') && glob(&p[1..], &s[1..]),
        Some('[') => {
            let Some(&c) = s.first().filter(|c| **c != '/') else { return false };
            let neg = matches!(p.get(1), Some('!' | '^'));
            let mut i = if neg { 2 } else { 1 };
            let mut hit = false;
            let mut first = true;
            while i < p.len() && (first || p[i] != ']') {
                first = false;
                if p.get(i + 1) == Some(&'-') && p.get(i + 2).is_some_and(|e| *e != ']') { hit |= p[i] <= c && c <= p[i + 2]; i += 3; }
                else { hit |= p[i] == c; i += 1; }
            }
            if i >= p.len() { return c == '[' && glob(&p[1..], &s[1..]) }
            hit != neg && glob(&p[i + 1..], &s[1..])
        }
        Some('\\') if p.len() > 1 => s.first() == Some(&p[1]) && glob(&p[2..], &s[1..]),
        Some(c) => s.first() == Some(c) && glob(&p[1..], &s[1..]),
    }
}

pub fn ours(path: &Path, kind: DocKind, markdown: bool) -> bool {
    if markdown || kind == DocKind::Board || crate::vfs::is_dataless(path) { return true }
    if kind == DocKind::Doc && path.file_name().is_some_and(|n| crate::store::read_only_name(&n.to_string_lossy())) { return true }
    match kind {
        DocKind::Doc => {
            use std::io::Read;
            let Ok(mut f) = crate::vfs::File::open(path) else { return false };
            let mut head = [0u8; 1024];
            let mut n = 0;
            while n < head.len() { match f.read(&mut head[n..]) { Ok(0) | Err(_) => break, Ok(k) => n += k } }
            docxml_head(&head[..n])
        }
        DocKind::Table => crate::table::sqlite::is_table_file(path),
        _ => true,
    }
}

pub fn docxml_head(head: &[u8]) -> bool {
    let mut s = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    loop {
        let start = s.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(s.len());
        s = &s[start..];
        if s.is_empty() { return true }
        let skip = |s: &[u8], open: &[u8], close: &[u8]| s.strip_prefix(open).and_then(|r| r.windows(close.len()).position(|w| w == close).map(|i| i + open.len() + close.len()));
        if let Some(n) = skip(s, b"<?", b"?>").or_else(|| skip(s, b"<!--", b"-->")) { s = &s[n..]; continue }
        let Some(rest) = s.strip_prefix(b"<") else { return false };
        let end = rest.iter().position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))).unwrap_or(rest.len());
        let name = std::str::from_utf8(&rest[..end]).unwrap_or("");
        return name == "title" || crate::docxml::is_block_tag(name) || matches!(name, "document" | "doc" | "fragment" | "button");
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Survey {
    Plain,
    Big,
}

pub const SURVEY_LIMIT: usize = 20_000;

pub fn survey(dir: &Path) -> Survey {
    let mut count = 0;
    let mut queue = std::collections::VecDeque::from([dir.to_path_buf()]);
    while let Some(d) = queue.pop_front() {
        let list: Vec<(String, bool)> = crate::vfs::read_dir(&d).map(|rd| rd.flatten().filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.file_type().ok()?.is_dir()))).collect()).unwrap_or_default();
        let beside: Vec<String> = list.iter().map(|(n, _)| n.clone()).collect();
        let parent = d.file_name().and_then(|n| n.to_str()).unwrap_or("");
        for (n, is_dir) in &list {
            if *is_dir && (n.starts_with('.') || skips_folder(&d.join(n), n, parent, &beside)) { continue }
            count += 1;
            if count > SURVEY_LIMIT { return Survey::Big }
            if *is_dir { queue.push_back(d.join(n)); }
        }
    }
    Survey::Plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn own_names_are_skipped_anywhere() {
        for n in ["node_modules", "__pycache__", ".git", "Pods", "DerivedData", ".venv", "venv", "site-packages", ".next", "CMakeFiles", "storybook-static", "$RECYCLE.BIN"] {
            assert!(skips_dir(n, "notes", &[]), "{n}");
        }
        assert!(skips_dir("cmake-build-debug", "proj", &[]) && skips_dir("cmake-build-release", "", &[]));
        assert!(skips_dir("mypkg.egg-info", "proj", &[]) && !skips_dir("egg-info notes", "proj", &[]));
        assert!(skips_dir("Caches", "Library", &[]) && !skips_dir("Caches", "Notes", &[]));
        for n in ["Notes", "docs", "src", "项目", "Inbox"] { assert!(!skips_dir(n, "", &names(&["package.json", "Cargo.toml"])), "{n}"); }
    }

    #[test]
    fn common_names_only_beside_their_project_file() {
        for (dir, mark) in [("target", "Cargo.toml"), ("target", "pom.xml"), ("build", "package.json"), ("build", "build.gradle.kts"), ("build", "CMakeLists.txt"), ("out", "tsconfig.json"),
            ("dist", "pyproject.toml"), ("env", "requirements.txt"), ("vendor", "go.mod"), ("vendor", "Gemfile"), ("coverage", "package.json")] {
            assert!(skips_dir(dir, "proj", &names(&["README.md", mark])), "{dir} beside {mark}");
            assert!(!skips_dir(dir, "proj", &names(&["README.md", "notes.md"])), "{dir} alone");
        }
        assert!(skips_dir("build", "App", &names(&["App.xcodeproj"])) && skips_dir("out", "m", &names(&["m.iml"])));
        assert!(!skips_dir("vendor", "p", &names(&["package.json"])) && !skips_dir("env", "p", &names(&["Cargo.toml"])));
        assert!(!skips_dir("build", "p", &names(&[".xcodeproj"])));
    }

    #[test]
    fn gitignore_rules() {
        let g = [Ignore::parse("", "# build output\n/dist\n*.log\ntmp/\n!keep.log\ndocs/**/draft-*.md\n\\#hash\n**/gen\nlogs/*.md\n")];
        let ig = |p: &str, dir: bool| ignored(&g, p, dir);
        assert!(ig("dist", true) && !ig("sub/dist", true), "anchored to its folder");
        assert!(ig("a.log", false) && ig("deep/b.log", false) && !ig("keep.log", false) && !ig("deep/keep.log", false));
        assert!(ig("tmp", true) && ig("x/tmp", true) && !ig("tmp", false), "folders only");
        assert!(ig("docs/draft-1.md", false) && ig("docs/a/b/draft-2.md", false) && !ig("docs/final.md", false));
        assert!(ig("#hash", false) && ig("gen", true) && ig("a/b/gen", true));
        assert!(ig("logs/today.md", false) && !ig("logs/old/today.md", false), "* stays within a folder");
        let g = [Ignore::parse("", "[abc]?.md\n[!x]y.md\n")];
        assert!(ignored(&g, "a1.md", false) && !ignored(&g, "d1.md", false) && ignored(&g, "zy.md", false) && !ignored(&g, "xy.md", false));
    }

    #[test]
    fn deeper_gitignores_have_the_last_word() {
        let stack = [Ignore::parse("", "*.md\n"), Ignore::parse("notes", "!*.md\nprivate.md\n")];
        assert!(ignored(&stack, "README.md", false) && ignored(&stack, "src/a.md", false));
        assert!(!ignored(&stack, "notes/a.md", false) && !ignored(&stack, "notes/sub/b.md", false));
        assert!(ignored(&stack, "notes/private.md", false));
        let stack = [Ignore::parse("", "secret/\n"), Ignore::parse("", "!secret/\n")];
        assert!(!ignored(&stack, "secret", true));
    }

    #[test]
    fn xml_files_by_their_first_element() {
        for ok in ["<title>周报</title>\n<p>x</p>", "\u{feff}<title icon=\"📘\">a</title>", "<?xml version=\"1.0\"?>\n<!-- made by hand -->\n<p>x</p>", "<h1>a</h1>", "<document><title>a</title></document>", "", "  \n"] {
            assert!(docxml_head(ok.as_bytes()), "{ok:?}");
        }
        for not in ["<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<project xmlns=\"http://maven.apache.org/POM/4.0.0\">", "<LinearLayout android:id=\"@+id/x\">", "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\">\n<plist>", "<manifest>", "plain text", "<?xml version=\"1.0\""] {
            assert!(!docxml_head(not.as_bytes()), "{not:?}");
        }
    }

    #[test]
    fn a_folder_is_looked_at_before_it_is_added() {
        let d = crate::vfs::TestDir::new("fdl-survey");
        let w = |rel: &str| { let p = d.join(rel); crate::vfs::create_dir_all(p.parent().unwrap()).unwrap(); crate::vfs::write(p, "x").unwrap(); };
        w("notes/a.md");
        w("notes/b/c.md");
        assert_eq!(survey(&d.join("notes")), Survey::Plain);
        w("repos/one/Cargo.toml");
        w("repos/one/README.md");
        w("app/.git/HEAD");
        w("app/App.xcodeproj/project.pbxproj");
        for j in 0..SURVEY_LIMIT + 1 { w(&format!("repos/one/target/{}/{j}.o", j / 1000)); }
        assert_eq!(survey(&d.join("repos")), Survey::Plain, "a folder of projects");
        assert_eq!(survey(&d.join("app")), Survey::Plain);
        for i in 0..SURVEY_LIMIT / 1000 + 1 { for j in 0..1000 { w(&format!("big/{i}/{j}.txt")); } }
        assert_eq!(survey(&d.join("big")), Survey::Big);
        let _ = crate::vfs::remove_dir_all(&d);
    }

    #[test]
    fn the_one_list_of_extensions() {
        assert_eq!(kind_of_name("周报.XML"), Some((DocKind::Doc, false)));
        assert_eq!(kind_of_name("a.Markdown"), Some((DocKind::Doc, true)));
        assert_eq!(kind_of_name("b.excalidraw"), Some((DocKind::Board, false)));
        assert_eq!(kind_of_name("c.sqlite"), Some((DocKind::Table, false)));
        for n in ["main.rs", ".md", "x.txt", "pic.png", "noext"] { assert_eq!(kind_of_name(n), None, "{n}"); }
    }

    #[test]
    fn cachedir_tag_is_skipped_in_skips_folder_and_survey() {
        let d = crate::vfs::TestDir::new("fdl-cachedir");
        let w = |rel: &str, text: &str| {
            let p = d.join(rel);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(p, text).unwrap();
        };
        w("plain/a.md", "hi");
        w("custom-build/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n");
        for j in 0..SURVEY_LIMIT + 1 {
            w(&format!("custom-build/{}/{j}.o", j / 1000), "x");
        }
        assert!(cache_dir(&d.join("custom-build")));
        assert!(!cache_dir(&d.join("plain")));
        assert!(skips_folder(&d.join("custom-build"), "custom-build", "", &[]));
        assert!(!skips_folder(&d.join("plain"), "plain", "", &[]));
        assert_eq!(survey(&d), Survey::Plain);
        w("repo/.git/info/exclude", "gen/\n");
        w("repo/.git/worktrees/wt/commondir", "../..\n");
        w("wt/.git", &format!("gitdir: {}\n", d.join("repo/.git/worktrees/wt").display()));
        let rules = Ignore::read(&d.join("wt"), "wt", true, false);
        assert!(ignored(&rules, "wt/gen", true) && !ignored(&rules, "wt/src", true));
        let _ = crate::vfs::remove_dir_all(&d);
    }
}
