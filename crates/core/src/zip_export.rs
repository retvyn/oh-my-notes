use crate::store::DocKind;
use crate::vfs::{KindExt as _, PathExt as _};
use anyhow::{Context as _, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub name: String, pub data: Data }

#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    File(PathBuf),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub root: String,
    pub entries: Vec<Entry>,
    pub copied: usize,
    pub missing: Vec<String>,
}

fn litter(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini" | "Icon\r" | ".localized") || name.starts_with("._") || name.starts_with(".~lock.")
        || name.ends_with(".icloud") && name.starts_with('.')
        || [".sqlite-journal", ".sqlite-wal", ".sqlite-shm"].iter().any(|s| name.ends_with(s))
}

fn skipped_dir(name: &str) -> bool {
    matches!(name, ".ohmynote" | ".assets" | ".git" | ".hg" | ".svn" | ".Trash" | ".Trashes" | ".fseventsd" | ".Spotlight-V100" | ".TemporaryItems")
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = crate::vfs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
        let Ok(t) = e.file_type() else { continue };
        if t.is_symlink() { continue }
        if t.fs_is_dir() {
            if !skipped_dir(&name) { walk(root, &e.path(), out) }
        } else if t.fs_is_file() && !litter(&name) && let Ok(rel) = e.path().strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"))
        }
    }
}

fn tops(top: &Path, dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = dir.ancestors().take_while(|d| d.starts_with(top) && *d != top)
        .filter(|d| d.join(crate::store::INTERNAL).join("format.json").fs_is_file()).map(Path::to_path_buf).collect();
    out.push(top.to_path_buf());
    out
}

fn find(src: &str, from: &[PathBuf], top: &Path) -> Option<PathBuf> {
    let src = src.trim();
    if src.is_empty() || src.starts_with("data:") || src.starts_with('#') { return None }
    if let Some(p) = crate::markdown::file_url(src) { return p.fs_is_file().then_some(p) }
    if src.contains("://") || src.starts_with("mailto:") { return None }
    if crate::paths::is_absolute_anywhere(src) {
        let p = PathBuf::from(src);
        if p.fs_is_absolute() && p.fs_is_file() { return Some(p) }
        return from.iter().chain(std::iter::once(&top.to_path_buf())).find_map(|t| crate::store::export_path_in(t, src));
    }
    let decoded = crate::markdown::percent_decode(src);
    from.iter().flat_map(|d| [crate::paths::resolve(src, d), crate::paths::resolve(&decoded, d)]).find(|p| p.fs_is_file())
}

fn is_file_ref(src: &str) -> bool {
    let s = src.trim();
    !(s.is_empty() || s.starts_with("data:") || s.starts_with('#') || s.starts_with("mailto:") || (s.contains("://") && !s.starts_with("file://")))
}

struct Planner {
    folder: PathBuf,
    top: PathBuf,
    taken: BTreeSet<String>,
    own: BTreeSet<String>,
    copies: BTreeMap<PathBuf, String>,
    tables: Vec<(String, PathBuf)>,
    missing: BTreeSet<String>,
}

impl Planner {
    fn place(&mut self, abs: &Path) -> Option<String> {
        let abs = abs.fs_canonicalize().ok()?;
        if let Ok(rel) = abs.strip_prefix(&self.folder) {
            let rel = rel.to_string_lossy().replace('\\', "/");
            if self.own.contains(&rel) { return Some(rel) }
        }
        if let Some(n) = self.copies.get(&abs) { return Some(n.clone()) }
        let parts: Vec<String> = abs.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let tail = parts.iter().rposition(|p| p == ".assets" || p == "assets").filter(|&i| i + 1 < parts.len())
            .map(|i| parts[i + 1..].join("/")).unwrap_or_else(|| parts.last().cloned().unwrap_or_default());
        let mut name = format!("assets/{tail}");
        let mut n = 2;
        while self.taken.contains(&name) {
            let (dir, file) = tail.rsplit_once('/').map_or(("", tail.as_str()), |(d, f)| (d, f));
            let (stem, ext) = file.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or((file, String::new()), |(s, e)| (s, format!(".{e}")));
            name = format!("assets/{}{stem} ({n}){ext}", if dir.is_empty() { String::new() } else { format!("{dir}/") });
            n += 1;
        }
        self.taken.insert(name.clone());
        self.copies.insert(abs.clone(), name.clone());
        if abs.extension().is_some_and(|e| e.eq_ignore_ascii_case("sqlite")) { self.tables.push((name.clone(), abs)) }
        Some(name)
    }

    fn library_src(&mut self, src: &str, doc: &str) -> Option<String> {
        if !is_file_ref(src) { return None }
        let dir = self.folder.join(doc).parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder.clone());
        let tops = tops(&self.top, &dir);
        let Some(abs) = find(src, &tops, &self.top) else { self.missing.insert(src.to_string()); return None };
        self.place(&abs).filter(|n| n != src)
    }

    fn markdown_src(&mut self, src: &str, doc: &str) -> Option<String> {
        if !is_file_ref(src) { return None }
        let dir = self.folder.join(doc).parent().map(Path::to_path_buf).unwrap_or_else(|| self.folder.clone());
        let mut from = vec![dir.clone()];
        from.extend(tops(&self.top, &dir));
        let Some(abs) = find(src, &from, &self.top) else { self.missing.insert(src.to_string()); return None };
        let name = self.place(&abs)?;
        let rel = crate::paths::portable(&self.folder.join(&name), &dir)?;
        (crate::paths::resolve(&crate::markdown::percent_decode(src), &dir) != crate::paths::resolve(&rel, &dir)).then_some(rel)
    }
}

pub fn plan(top: &Path, folder: &Path) -> Result<Plan> {
    let top = top.fs_canonicalize().with_context(|| format!("{}", top.display()))?;
    let folder = folder.fs_canonicalize().with_context(|| format!("{}", folder.display()))?;
    anyhow::ensure!(folder.fs_is_dir(), "not a folder: {}", folder.display());
    let top = if folder.starts_with(&top) { top } else { folder.clone() };
    let mut files = vec![];
    walk(&folder, &folder, &mut files);
    let own: BTreeSet<String> = files.iter().cloned().collect();
    let mut p = Planner { taken: own.clone(), own, folder: folder.clone(), top, copies: BTreeMap::new(), tables: vec![], missing: BTreeSet::new() };
    let mut entries = vec![];
    for rel in &files {
        let abs = folder.join(rel);
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let data = match crate::shown::kind_of_name(name) {
            Some((DocKind::Doc, true)) => markdown(&mut p, &abs, rel),
            Some((DocKind::Doc, false)) if name.to_ascii_lowercase().ends_with(".xml") => docxml(&mut p, &abs, rel),
            Some((DocKind::Board, _)) => board(&mut p, &abs, rel),
            Some((DocKind::Table, _)) => table(&mut p, &abs, rel),
            _ => None,
        };
        entries.push(Entry { name: rel.clone(), data: data.unwrap_or(Data::File(abs)) });
    }
    let mut done = BTreeSet::new();
    while let Some((name, abs)) = p.tables.pop() {
        if !done.insert(name.clone()) { continue }
        let data = table(&mut p, &abs, &name).unwrap_or(Data::File(abs));
        entries.push(Entry { name, data });
    }
    let copied = p.copies.len();
    for (abs, name) in &p.copies {
        if !done.contains(name) { entries.push(Entry { name: name.clone(), data: Data::File(abs.clone()) }) }
    }
    let root = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Oh My Notes".into());
    Ok(Plan { root, entries, copied, missing: p.missing.into_iter().collect() })
}

fn read_text(abs: &Path) -> Option<String> { crate::vfs::read(abs).ok().and_then(|b| String::from_utf8(b).ok()) }

fn docxml(p: &mut Planner, abs: &Path, rel: &str) -> Option<Data> {
    let text = read_text(abs)?;
    let mut doc = crate::docxml::parse(&text).ok()?;
    let mut changed = false;
    doc.map_sources(|s| { let n = p.library_src(s, rel); changed |= n.is_some(); n });
    fn walk(blocks: &mut [crate::model::Block], f: &mut dyn FnMut(&str) -> Option<String>, changed: &mut bool) {
        use crate::model::BlockKind;
        for b in blocks {
            match &mut b.kind {
                BlockKind::Board(bd) => {
                    let news: Vec<(String, String)> = bd.files.iter().filter_map(|(k, fl)| fl.path.as_deref().and_then(&mut *f).map(|n| (k.clone(), n))).collect();
                    if !news.is_empty() {
                        let bd = std::sync::Arc::make_mut(bd);
                        for (k, n) in news { if let Some(fl) = bd.files.get_mut(&k) { fl.path = Some(n) } }
                        *changed = true;
                    }
                }
                BlockKind::DataTable(t) => if let Some(n) = f(&t.src) { t.src = n; *changed = true },
                BlockKind::Table(t) => for cell in t.rows.iter_mut().flatten() { walk(&mut cell.blocks, f, changed) },
                _ => {}
            }
            walk(&mut b.children, f, changed);
        }
    }
    walk(&mut doc.blocks, &mut |s| p.library_src(s, rel), &mut changed);
    changed.then(|| Data::Bytes(crate::docxml::serialize(&doc).into_bytes()))
}

fn markdown(p: &mut Planner, abs: &Path, rel: &str) -> Option<Data> {
    let text = read_text(abs)?;
    let out = markdown_text(p, &text, rel);
    (out != text).then(|| Data::Bytes(out.into_bytes()))
}

fn markdown_text(p: &mut Planner, text: &str, rel: &str) -> String {
    static LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"(!?)\[(?:[^\]\\]|\\.)*\]\(\s*(<[^>\n]*>|[^)\s]+(?:\([^)\s]*\)[^)\s]*)*)"#).unwrap());
    static IMG: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"<img\s[^>]*?\bsrc\s*=\s*["']([^"']+)["']"#).unwrap());
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<String> = None;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        let mark: String = t.chars().take_while(|&c| c == '`' || c == '~').collect();
        if let Some(f) = &fence {
            if mark.len() >= f.len() && mark.starts_with(&f[..1]) && t[mark.len()..].trim().is_empty() { fence = None }
            out.push_str(line);
            continue;
        }
        if mark.len() >= 3 && (mark.chars().all(|c| c == '`') || mark.chars().all(|c| c == '~')) { fence = Some(mark); out.push_str(line); continue }
        let mut edits: Vec<(std::ops::Range<usize>, String)> = vec![];
        for c in LINK.captures_iter(line) {
            let m = c.get(2).unwrap();
            let raw = m.as_str();
            let dest = raw.strip_prefix('<').and_then(|d| d.strip_suffix('>')).unwrap_or(raw);
            let image = !c[1].is_empty();
            if !image && (crate::shown::kind_of_name(&crate::markdown::percent_decode(dest)).is_some() || dest.ends_with('/')) { continue }
            if let Some(new) = p.markdown_src(dest, rel) { edits.push((m.range(), encode(&new))) }
        }
        for c in IMG.captures_iter(line) {
            let m = c.get(1).unwrap();
            if let Some(new) = p.markdown_src(m.as_str(), rel) { edits.push((m.range(), encode(&new).replace('"', "%22"))) }
        }
        edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut line = line.to_string();
        for (r, new) in edits { line.replace_range(r, &new) }
        out.push_str(&line);
    }
    out
}

fn encode(path: &str) -> String {
    let mut s = String::with_capacity(path.len());
    for c in path.chars() {
        match c { '%' => s.push_str("%25"), ' ' => s.push_str("%20"), '(' => s.push_str("%28"), ')' => s.push_str("%29"), '<' => s.push_str("%3C"), '>' => s.push_str("%3E"), c => s.push(c) }
    }
    s
}

fn board(p: &mut Planner, abs: &Path, rel: &str) -> Option<Data> {
    let text = read_text(abs)?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut out = text.clone();
    for f in v.get("files").and_then(|f| f.as_object()).into_iter().flat_map(|m| m.values()) {
        let Some(src) = f.get("path").and_then(|s| s.as_str()) else { continue };
        let Some(new) = p.library_src(src, rel) else { continue };
        let (old, new) = (serde_json::to_string(src).ok()?, serde_json::to_string(&new).ok()?);
        let re = regex::Regex::new(&format!(r#""path"\s*:\s*{}"#, regex::escape(&old))).ok()?;
        out = re.replace_all(&out, |_: &regex::Captures| format!("\"path\":{new}")).into_owned();
    }
    (out != text).then(|| Data::Bytes(out.into_bytes()))
}

fn table(p: &mut Planner, abs: &Path, rel: &str) -> Option<Data> {
    let text = crate::table::sqlite::all_text(abs).ok()?;
    let re = regex::Regex::new(r#""path"\s*:\s*("(?:[^"\\]|\\.)*")"#).ok()?;
    let mut swaps = vec![];
    for c in re.captures_iter(&text) {
        let Ok(src) = serde_json::from_str::<String>(&c[1]) else { continue };
        if let Some(new) = p.library_src(&src, rel) && !swaps.iter().any(|(o, _)| *o == src) { swaps.push((src, new)) }
    }
    if swaps.is_empty() { return None }
    let tmp = crate::vfs::temp_dir().join(format!("omn-zip-{}-{}.sqlite", crate::vfs::process_id(), uuid::Uuid::new_v4()));
    let snap = (|| -> Result<Vec<u8>> {
        let conn = rusqlite::Connection::open_with_flags(abs, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy().as_ref()])?;
        drop(conn);
        for (old, new) in &swaps {
            let (o, n) = (serde_json::to_string(old)?, serde_json::to_string(new)?);
            crate::table::sqlite::replace_text(&tmp, &o, &n)?;
        }
        Ok(std::fs::read(&tmp)?)
    })();
    let _ = std::fs::remove_file(&tmp);
    snap.ok().map(Data::Bytes)
}

#[derive(Clone, Debug)]
pub struct Exported { pub zip: PathBuf, pub files: usize, pub copied: usize, pub missing: Vec<String> }

pub fn export(top: &Path, folder: &Path, out: &Path) -> Result<Exported> {
    let plan = plan(top, folder)?;
    write_zip(&plan, out)?;
    Ok(Exported { zip: out.to_path_buf(), files: plan.entries.len(), copied: plan.copied, missing: plan.missing })
}

pub fn write_zip(plan: &Plan, out: &Path) -> Result<()> {
    let now = crate::time::now();
    let mut dirs = BTreeSet::new();
    dirs.insert(String::new());
    for e in &plan.entries {
        let mut at = String::new();
        for part in e.name.split('/').collect::<Vec<_>>().split_last().map(|(_, d)| d).unwrap_or(&[]) {
            at = if at.is_empty() { (*part).to_string() } else { format!("{at}/{part}") };
            dirs.insert(at.clone());
        }
    }
    crate::zip_io::write_atomic(out, ".omn-zip-", ".part", |z| {
        for d in &dirs {
            let name = if d.is_empty() { format!("{}/", plan.root) } else { format!("{}/{d}/", plan.root) };
            z.add_dir(&name, now)?;
        }
        for e in &plan.entries {
            let name = format!("{}/{}", plan.root, e.name);
            match &e.data {
                Data::File(p) => {
                    let meta = std::fs::metadata(p).with_context(|| format!("{}", p.display()))?;
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(now, |d| d.as_secs());
                    z.add_file(&name, p, meta.len(), modified)?;
                }
                Data::Bytes(b) => z.add_bytes(&name, b, now)?,
            }
        }
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests;
