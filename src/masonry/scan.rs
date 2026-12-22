use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const LIMIT: usize = 20_000;

pub(crate) struct Pic {
    pub path: Arc<Path>,
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub modified: u64,
    pub created: u64,
}

impl Pic {
    pub fn ratio(&self) -> f32 { if self.w == 0 || self.h == 0 { 1. } else { self.w as f32 / self.h as f32 } }
}

pub(crate) fn is_picture(name: &str) -> bool { fdl_core::shown::is_picture(name) }

pub(crate) fn scan(dir: &Path, deep: bool) -> Vec<Pic> {
    let mut out = vec![];
    walk(dir, deep, 0, &mut out);
    out
}

fn walk(dir: &Path, deep: bool, depth: usize, out: &mut Vec<Pic>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let items: Vec<(String, std::fs::DirEntry)> = rd.flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e))).collect();
    let names: Vec<String> = items.iter().map(|(n, _)| n.clone()).collect();
    let parent = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let mut subdirs = vec![];
    for (name, e) in &items {
        if name.starts_with('.') || out.len() >= LIMIT { continue }
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if deep && depth < 12 && !fdl_core::shown::skips_folder(&e.path(), name, parent, &names) { subdirs.push(e.path()); }
        } else if is_picture(name) && let Ok(meta) = e.metadata() {
            let path = e.path();
            let (w, h) = size_of(&path, &meta).unwrap_or((0, 0));
            let secs = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            let modified = secs(meta.modified());
            out.push(Pic { path: Arc::from(path.as_path()), name: name.clone(), w, h, modified, created: secs(meta.created()).min(modified.max(1)) });
        }
    }
    for d in subdirs { walk(&d, deep, depth + 1, out); }
}

pub(crate) fn natural(a: &str, b: &str) -> std::cmp::Ordering { fdl_core::natural::cmp(a, b) }

static SIZES: Mutex<Option<HashMap<PathBuf, (u64, Option<std::time::SystemTime>, (u32, u32))>>> = Mutex::new(None);

fn size_of(path: &Path, meta: &std::fs::Metadata) -> Option<(u32, u32)> {
    let stamp = (meta.len(), meta.modified().ok());
    if let Some((_, _, s)) = SIZES.lock().ok()?.get_or_insert_with(HashMap::new).get(path).filter(|(l, t, _)| (*l, *t) == stamp) { return Some(*s) }
    let size = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.into_dimensions().ok()?;
    SIZES.lock().ok()?.get_or_insert_with(HashMap::new).insert(path.to_path_buf(), (stamp.0, stamp.1, size));
    Some(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_by_extension_in_any_case() {
        assert!(is_picture("a.JPG") && is_picture("b.webp") && is_picture("c.png"));
        assert!(!is_picture(".png") && !is_picture("a.pdf") && !is_picture("png"));
    }

    #[test]
    fn names_sort_as_read() {
        let mut v = vec!["img 10.png", "IMG 9.png", "a.png", "img 9.png", "img 010.png"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["a.png", "IMG 9.png", "img 9.png", "img 010.png", "img 10.png"]);
    }

    #[test]
    fn scans_pictures_and_their_sizes() {
        let dir = fdl_core::vfs::TestDir::new("omn-masonry-scan");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::create_dir_all(dir.join("cache-dir")).unwrap();
        std::fs::write(dir.join("cache-dir/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n").unwrap();
        let png = |p: &Path, w: u32, h: u32| image::RgbaImage::new(w, h).save(p).unwrap();
        png(&dir.join("wide.png"), 30, 10);
        png(&dir.join("sub/tall.png"), 10, 40);
        png(&dir.join(".hidden/x.png"), 5, 5);
        png(&dir.join("cache-dir/cached.png"), 12, 12);
        std::fs::write(dir.join("note.md"), "# hi").unwrap();
        let top = scan(&dir, false);
        assert_eq!(top.len(), 1);
        assert_eq!((top[0].w, top[0].h), (30, 10));
        let mut all: Vec<_> = scan(&dir, true).into_iter().map(|p| p.name).collect();
        all.sort();
        assert_eq!(all, ["tall.png", "wide.png"]);
        assert_eq!(scan(&dir.join("sub"), false)[0].ratio(), 0.25);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
