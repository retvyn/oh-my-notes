use crate::vfs::PathExt;
use std::path::{Component, Path, PathBuf};

pub fn portable(path: &Path, from: &Path) -> Option<String> {
    if !path.fs_is_absolute() || !from.fs_is_absolute() { return None }
    let (a, b) = (lexical(path), lexical(from));
    let (a, b): (Vec<Component>, Vec<Component>) = (a.components().collect(), b.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| same_part(x, y)).count();
    if same == 0 { return None }
    let up = b.len() - same;
    let down = a[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let parts: Vec<String> = std::iter::repeat_n("..".to_string(), up).chain(down).collect();
    Some(if parts.is_empty() { ".".into() } else { parts.join("/") })
}

pub fn portable_in(path: &Path, dir: &Path) -> Option<String> {
    portable(path, dir).filter(|p| p != "." && !p.starts_with("../") && p != "..")
}

pub fn resolve(written: &str, from: &Path) -> PathBuf {
    if is_absolute_anywhere(written) { return PathBuf::from(written) }
    lexical(&parts(written).fold(from.to_path_buf(), |p, s| p.join(s)))
}

pub fn is_absolute_anywhere(written: &str) -> bool {
    let b = written.as_bytes();
    written.starts_with('/') || written.starts_with('\\') || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\'))
}

pub fn parts(written: &str) -> impl Iterator<Item = &str> {
    written.split(['/', '\\']).filter(|s| !s.is_empty() && *s != ".")
}

pub fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => { if !matches!(out.components().next_back(), Some(Component::Normal(_))) || !out.pop() { out.push(".."); } }
            c => out.push(c),
        }
    }
    out
}

fn same_part(a: &Component, b: &Component) -> bool {
    match (a, b) {
        (Component::Prefix(x), Component::Prefix(y)) => x.as_os_str().eq_ignore_ascii_case(y.as_os_str()),
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(rest: &str) -> PathBuf {
        let base = if cfg!(windows) { PathBuf::from("C:\\lib") } else { PathBuf::from("/lib") };
        parts(rest).fold(base, |p, s| p.join(s))
    }

    #[test]
    fn written_paths_are_relative_with_slashes() {
        let lib = here("");
        assert_eq!(portable(&here(".assets/a b.png"), &lib).as_deref(), Some(".assets/a b.png"));
        assert_eq!(portable(&here(".assets/files/u/说明.pdf"), &lib).as_deref(), Some(".assets/files/u/说明.pdf"));
        assert_eq!(portable(&here(".assets/x.png"), &here("工作/周报")).as_deref(), Some("../../.assets/x.png"));
        assert_eq!(portable(&here("工作/./pics/../图.png"), &here("工作")).as_deref(), Some("图.png"));
        assert_eq!(portable(&lib, &lib).as_deref(), Some("."));
        assert_eq!(portable_in(&here(".assets/x.png"), &lib).as_deref(), Some(".assets/x.png"));
        assert_eq!(portable_in(&here("../elsewhere/x.png"), &lib), None);
        assert_eq!(portable_in(&lib, &lib), None);
        assert_eq!(portable(Path::new("relative/x.png"), &lib), None);
        if cfg!(windows) {
            assert_eq!(portable(Path::new("D:\\other\\x.png"), &lib), None);
            assert_eq!(portable(Path::new("c:\\lib\\.assets\\x.png"), &lib).as_deref(), Some(".assets/x.png"));
        }
    }

    #[test]
    fn written_paths_read_back_with_either_separator() {
        let lib = here("");
        for w in [".assets/a b.png", ".assets\\a b.png", "./.assets/a b.png"] { assert_eq!(resolve(w, &lib), here(".assets/a b.png"), "{w}"); }
        assert_eq!(resolve("../.assets/x.png", &here("工作")), here(".assets/x.png"));
        for w in ["/Users/me/Oh My Notes/.assets/x.png", "C:\\Users\\me\\Oh My Notes\\.assets\\x.png", "C:/x.png", "\\\\server\\share\\x.png"] {
            assert!(is_absolute_anywhere(w), "{w}");
            assert_eq!(resolve(w, &lib), PathBuf::from(w));
        }
        for w in [".assets/x.png", "x.png", "C:x.png", "http://a/b.png"] { assert!(!is_absolute_anywhere(w) || w.starts_with("http"), "{w}"); }
        assert_eq!(parts("C:\\Users\\me/.assets//x.png").collect::<Vec<_>>(), ["C:", "Users", "me", ".assets", "x.png"]);
        for p in [here(".assets/x.png"), here("a/b/c.pdf")] { assert_eq!(resolve(&portable(&p, &here("a")).unwrap(), &here("a")), p); }
    }
}

pub fn rehome(path: PathBuf) -> PathBuf {
    if !cfg!(target_os = "ios") { return path }
    rehome_onto(path, &std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default())
}

fn rehome_onto(path: PathBuf, home: &Path) -> PathBuf {
    const MARK: &str = "/Containers/Data/Application/";
    let (Some(p), Some(h)) = (path.to_str(), home.to_str()) else { return path };
    let (Some(i), Some(_)) = (p.find(MARK), h.find(MARK)) else { return path };
    let after = &p[i + MARK.len()..];
    let rest = after.find('/').map(|j| &after[j + 1..]).unwrap_or("");
    let moved = if rest.is_empty() { home.to_path_buf() } else { home.join(rest) };
    if moved.as_path() == path.as_path() { path } else { moved }
}

#[cfg(test)]
mod rehome_tests {
    use super::*;
    #[test]
    fn rehome_moves_into_this_container() {
        let home = Path::new("/Users/a/Library/Developer/CoreSimulator/Devices/D/data/Containers/Data/Application/NEW");
        assert_eq!(rehome_onto(PathBuf::from("/Users/a/Library/Developer/CoreSimulator/Devices/D/data/Containers/Data/Application/OLD/Documents/notes"), home), home.join("Documents/notes"));
        assert_eq!(rehome_onto(PathBuf::from("/private/var/mobile/Containers/Data/Application/OLD/Documents"), Path::new("/private/var/mobile/Containers/Data/Application/NEW")), PathBuf::from("/private/var/mobile/Containers/Data/Application/NEW/Documents"));
        assert_eq!(rehome_onto(PathBuf::from("/Users/a/notes"), home), PathBuf::from("/Users/a/notes"), "outside a container: as it is");
        assert_eq!(rehome_onto(PathBuf::from("/x/Containers/Data/Application/OLD/Documents"), Path::new("/Users/a")), PathBuf::from("/x/Containers/Data/Application/OLD/Documents"), "not running in one: as it is");
    }
}
