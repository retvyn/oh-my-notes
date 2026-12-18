use fdl_core::vfs::PathExt as _;
use std::path::Path;
use fdl_core::vfs as fs;

use fdl_core::guides::files;
#[cfg(test)]
use fdl_core::guides::{FILES, zh};

pub(crate) fn seeded(root: &Path) -> std::io::Result<bool> {
    if root.join(".guides-pending").fs_exists() { return Ok(false); }
    let internal_dir = root.join(crate::store::INTERNAL);
    let internal = internal_dir.fs_is_dir() && fs::read_dir(&internal_dir)?.any(|e| e.map_or(true, |e| e.file_name() != ".lock"));
    Ok(internal || fs::read_dir(root)?.any(|e| e.map_or(true, |e| { let n = e.file_name().to_string_lossy().into_owned(); !n.starts_with('.') || n == crate::store::ASSETS })))
}

pub(crate) fn pristine(root: &Path) -> bool {
    let mut bundle: std::collections::HashMap<&str, Vec<std::borrow::Cow<'static, [u8]>>> = Default::default();
    for (n, b) in import_files(false).into_iter().chain(import_files(true)) { bundle.entry(n).or_default().push(b) }
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, std::path::PathBuf)>) -> std::io::Result<()> {
        for e in fs::read_dir(dir)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if r == crate::store::INTERNAL || r == ".assets/thumbs" || matches!(name.as_str(), ".DS_Store" | "Thumbs.db" | "desktop.ini") { continue }
            if e.path().fs_is_dir() { walk(&e.path(), &r, out)? } else { out.push((r, e.path())) }
        }
        Ok(())
    }
    let trash = root.join(crate::store::INTERNAL).join("trash");
    if trash.fs_is_dir() && fs::read_dir(&trash).map_or(true, |mut d| d.next().is_some()) { return false }
    let mut found = vec![];
    if walk(root, "", &mut found).is_err() || found.is_empty() { return false }
    found.iter().all(|(rel, path)| bundle.get(rel.as_str()).is_some_and(|v| fs::read(path).is_ok_and(|b| v.iter().any(|g| **g == *b))))
}

pub(crate) fn put_away(root: &Path) -> std::io::Result<()> {
    crate::disk_watch::let_go(root);
    let moved = put_away_now(root);
    crate::disk_watch::look_again();
    moved
}

fn put_away_now(root: &Path) -> std::io::Result<()> {
    if let Some(dir) = fdl_core::app_dirs::env_os("OH_MY_NOTES_REMOVED_DIR", "OH_MY_NOTE_REMOVED_DIR") { return move_into(root, Path::new(&dir)) }
    #[cfg(target_os = "macos")]
    {
        use objc::runtime::{BOOL, NO, Object};
        use objc::{class, msg_send, sel, sel_impl};
        let path = root.to_string_lossy().into_owned();
        let ok: BOOL = unsafe {
            let ns: *mut Object = msg_send![class!(NSString), alloc];
            let ns: *mut Object = msg_send![ns, initWithBytes:path.as_ptr() length:path.len() encoding:4usize];
            let url: *mut Object = msg_send![class!(NSURL), fileURLWithPath:ns];
            let fm: *mut Object = msg_send![class!(NSFileManager), defaultManager];
            let ok: BOOL = msg_send![fm, trashItemAtURL:url resultingItemURL:std::ptr::null_mut::<*mut Object>() error:std::ptr::null_mut::<*mut Object>()];
            let _: () = msg_send![ns, release];
            ok
        };
        if ok == NO || root.fs_exists() { return Err(std::io::Error::other("not moved to the Trash")) }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    { move_into(root, &fdl_core::app_dirs::local_root().join("removed")) }
}

fn move_into(root: &Path, dir: &Path) -> std::io::Result<()> {
    let (y, mo, d, h, mi) = fdl_core::time::civil(fdl_core::time::now());
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    fs::create_dir_all(dir)?;
    let to = (1..).map(|n| dir.join(if n == 1 { format!("{y:04}-{mo:02}-{d:02} {h:02}{mi:02} {name}") } else { format!("{y:04}-{mo:02}-{d:02} {h:02}{mi:02} {name} ({n})") })).find(|p| !p.exists()).unwrap();
    fs::rename(root, to)
}

const BUNDLED_DEVICE: &str = "guides";

fn is_doc(name: &str) -> bool { !name.starts_with('.') && name.ends_with(".xml") }
#[cfg(test)]
fn is_page(name: &str) -> bool { !name.starts_with('.') && fdl_core::store::DocKind::of_name(name).is_some() }

const WINDOWS_TEXT: &[(&str, &str)] = &[
    ("every document is a file on your Mac", "every document is a file on your computer"),
    ("Back up the whole folder with Time Machine or copy it to another Mac.", "Back up the whole folder with your backup tool or copy it to another computer."),
    ("On macOS, <code>⌘ ⌃ ⇧ 4</code> captures a selection to the clipboard.", "<code>Win+Shift+S</code> captures a selection to the clipboard."),
    ("Drag an image from Finder into the document.", "Drag an image from File Explorer into the document."),
    ("In the Finder, use Open With › Oh My Notes:", "In File Explorer, use Open with › Oh My Notes:"),
    ("show the file in the Finder,", "show the file in File Explorer,"),
    ("what you see in the Finder is what the sidebar shows.", "what you see in File Explorer is what the sidebar shows."),
    ("you put into the folder in the Finder show up", "you put into the folder in File Explorer show up"),
    ("a file in its app and a folder in the Finder;", "a file in its app and a folder in File Explorer;"),
    ("a project banner from your Mac.", "a project banner from your computer."),
    ("<h2>Move to another Mac</h2><ol><li>Quit Oh My Notes on the old Mac with", "<h2>Move to another computer</h2><ol><li>Quit Oh My Notes on the old computer with"),
    ("Copy the complete documents folder into Documents on the new Mac.", "Copy the complete documents folder into Documents on the new computer."),
    ("Press a new combination containing Command, Control or Option.", "Press a new combination containing Ctrl or Alt."),
    ("Hold <code>⌥</code> while clicking the arrow to do the same for every folder inside.", "Hold <code>Alt</code> while clicking the arrow to do the same for every folder inside."),
    ("<code>⌃ ⌘ D</code>", "<code>Ctrl+Shift+D</code>"),
    ("<code>⌃ ⌘ T</code>", "<code>Alt+Shift+T</code>"),
    ("<code>⌘ .</code>", "<code>Ctrl+Shift+Enter</code>"),
    ("Press <code>⌘ ↑</code> (Go › Enclosing Folder) to go up to the folder a document is in, or from a folder page to the folder above it, as in the Finder; while you type in a document, <code>⌘ ↑</code> moves to its start instead.",
     "Press <code>Alt+↑</code> (Go › Enclosing Folder) to go up to the folder a document is in, or from a folder page to the folder above it, as in File Explorer."),
    ("<code>⌘ ↑</code></p></td><td><p>Enclosing folder", "<code>Alt+↑</code></p></td><td><p>Enclosing folder"),
    ("<p>A global shortcut can open a small note window while you are using another app. Write the thought down, then close the window; it is saved with your documents.</p><ul><li>The global shortcut is on from the start: <code>⌥ Space</code>. If another app already uses it, choose another combination in Settings › Shortcuts, such as <code>⌥ ⇧ Space</code>, or clear it there to turn it off. Registration failures are shown in settings.</li>",
     "<p>A note window is a small window of its own for writing a thought down. Close it when you are done; the note is saved with your documents.</p><ul>"),
];

const WINDOWS_TEXT_ZH: &[(&str, &str)] = &[
    ("每篇文档都是 Mac 上的一个文件", "每篇文档都是电脑上的一个文件"),
    ("用时间机器备份整个文件夹，或者把它拷到另一台 Mac 上即可。", "用你的备份工具备份整个文件夹，或者把它拷到另一台电脑上即可。"),
    ("在 macOS 上，按 <code>⌘ ⌃ ⇧ 4</code> 可以把框选的区域截图到剪贴板。", "按 <code>Win+Shift+S</code> 可以把框选的区域截图到剪贴板。"),
    ("从访达把图片拖进文档。", "从文件资源管理器把图片拖进文档。"),
    ("在访达中，也可以用“打开方式 › Oh My Notes”打开：", "在文件资源管理器中，也可以用“打开方式 › Oh My Notes”打开："),
    ("在访达中显示该文件，", "在文件资源管理器中显示该文件，"),
    ("你在访达里看到的，就是侧栏里显示的。", "你在文件资源管理器里看到的，就是侧栏里显示的。"),
    ("文件夹在访达里打开；", "文件夹在文件资源管理器里打开；"),
    ("在访达中放进这个文件夹", "在文件资源管理器中放进这个文件夹"),
    ("可以使用 Mac 里的照片、插画或项目横幅。", "可以使用电脑里的照片、插画或项目横幅。"),
    ("<h2>迁移到另一台 Mac</h2><ol><li>在旧 Mac 上按", "<h2>迁移到另一台电脑</h2><ol><li>在旧电脑上按"),
    ("把完整的文档文件夹拷贝到新 Mac 的“文稿”文件夹中。", "把完整的文档文件夹复制到新电脑的“文档”文件夹中。"),
    ("只要“文稿”文件夹在时间机器的备份范围内，它也会一并受到保护。", "只要“文档”文件夹在你的备份范围内，它也会一并受到保护。"),
    ("按下新的组合键，需包含 Command、Control 或 Option。", "按下新的组合键，需包含 Ctrl 或 Alt。"),
    ("按住 <code>⌥</code> 点击箭头，可以一并展开或收起里面的所有文件夹。", "按住 <code>Alt</code> 点击箭头，可以一并展开或收起里面的所有文件夹。"),
    ("按 <code>⌘ ↑</code>（前往 › 上层文件夹）回到文档所在的文件夹，在文件夹页里按就回到上一层，和访达一样；在文档里打字时，<code>⌘ ↑</code> 仍是移到文首。",
     "按 <code>Alt+↑</code>（前往 › 上层文件夹）回到文档所在的文件夹，在文件夹页里按就回到上一层，和文件资源管理器一样。"),
    ("<code>⌘ ↑</code></p></td><td><p>上层文件夹", "<code>Alt+↑</code></p></td><td><p>上层文件夹"),
    ("<p>使用全局快捷键，即使正在用别的应用，也能随时打开一个小笔记窗口。记下想法后关闭窗口即可，笔记会和你的文档保存在一起。</p><ul><li>全局快捷键默认就开着：<code>⌥ Space</code>。如果已被其他应用占用，可以在 设置 › 快捷键 中换一个组合，比如 <code>⌥ ⇧ Space</code>；不需要时也可以在那里清除。注册失败时，设置中会显示提示。</li>", "<p>笔记窗口是一个独立的小窗口，用来随手记下想法。写完关闭即可，笔记会和你的文档保存在一起。</p><ul>"),
];

pub fn for_windows(xml: &str) -> String {
    let text = WINDOWS_TEXT.iter().chain(WINDOWS_TEXT_ZH).fold(xml.to_string(), |s, (mac, win)| s.replace(mac, win));
    crate::shortcuts::windows_keys(&text)
}

fn for_system(xml: &str) -> Option<String> {
    cfg!(target_os = "windows").then(|| for_windows(xml))
}

pub fn import_files(chinese: bool) -> Vec<(&'static str, std::borrow::Cow<'static, [u8]>)> {
    files(chinese).into_iter().map(|(n, b)| match std::str::from_utf8(b).ok().filter(|_| is_doc(n)).and_then(for_system) {
        Some(xml) => (n, std::borrow::Cow::Owned(xml.into_bytes())),
        None => (n, std::borrow::Cow::Borrowed(b)),
    }).collect()
}

pub fn initialize(root: &Path, chinese: bool) -> anyhow::Result<()> { seed(root, chinese) }

fn seed(root: &Path, chinese: bool) -> anyhow::Result<()> {
    fs::create_dir_all(root)?;
    if seeded(root)? { return Ok(()); }
    let internal_dir = root.join(crate::store::INTERNAL);
    fs::create_dir_all(&internal_dir)?;
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(internal_dir.join(".lock"))?;
    lock.lock()?;
    if seeded(root)? { return Ok(()); }
    let pending = root.join(".guides-pending");
    fs::create_dir_all(&pending)?;
    for (name, bytes) in files(chinese) {
        let path = pending.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        match std::str::from_utf8(bytes).ok().filter(|_| is_doc(name)).and_then(for_system) {
            Some(xml) => fs::write(path, xml)?,
            None => fs::write(path, bytes)?,
        }
    }
    let meta = pending.join(crate::store::INTERNAL).join("meta");
    let me = crate::store::device();
    if meta.join(&me.id).fs_exists() { fs::remove_dir_all(meta.join(&me.id))?; }
    fs::rename(meta.join(BUNDLED_DEVICE), meta.join(&me.id))?;
    fs::write(meta.join(&me.id).join("device.json"), serde_json::to_vec_pretty(&me)?)?;
    let format = pending.join(crate::store::INTERNAL).join("format.json");
    let mut marker: serde_json::Value = serde_json::from_slice(&fs::read(&format)?)?;
    marker["id"] = uuid::Uuid::new_v4().to_string().into();
    fs::write(&format, serde_json::to_vec_pretty(&marker)?)?;
    let mut names: Vec<_> = fs::read_dir(&pending)?.collect::<Result<Vec<_>, _>>()?.into_iter().map(|e| e.file_name()).collect();
    names.sort_by_key(|n| *n == *crate::store::INTERNAL);
    for name in names {
        if name == *crate::store::INTERNAL {
            let mut inner: Vec<_> = fs::read_dir(pending.join(&name))?.collect::<Result<Vec<_>, _>>()?.into_iter().map(|e| e.file_name()).collect();
            inner.sort_by_key(|n| n == "format.json");
            for n in inner {
                let dest = internal_dir.join(&n);
                if !dest.fs_exists() { fs::rename(pending.join(&name).join(&n), dest)?; }
            }
            continue;
        }
        let dest = root.join(&name);
        if !dest.fs_exists() { fs::rename(pending.join(&name), dest)?; }
    }
    fs::remove_dir_all(pending)?;
    FRESH.lock().unwrap_or_else(|e| e.into_inner()).push(root.to_path_buf());
    Ok(())
}

static FRESH: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn fresh() -> Vec<std::path::PathBuf> {
    let mut f = FRESH.lock().unwrap_or_else(|e| e.into_inner());
    if f.is_empty() { return vec![] }
    std::mem::take(&mut *f)
}

pub(crate) fn keep_fresh(root: std::path::PathBuf) { FRESH.lock().unwrap_or_else(|e| e.into_inner()).push(root) }

#[cfg(test)]
mod tests {
    use fdl_core::vfs::PathExt as _;
    fn docs(root: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in fdl_core::vfs::read_dir(root).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with('.') { continue; }
            if p.fs_is_dir() { out.extend(docs(&p)); } else if super::is_doc(&name) { out.push(p); }
        }
        out
    }

    #[test]
    fn only_the_guides_as_seeded_are_pristine() {
        for chinese in [false, true] {
            let root = fdl_core::vfs::TestDir::new("qmd-pristine");
            super::initialize(&root, chinese).unwrap();
            assert!(super::pristine(&root), "seeded");
            fdl_core::vfs::create_dir_all(root.join(".assets/thumbs/ab")).unwrap();
            fdl_core::vfs::write(root.join(".assets/thumbs/ab/x.png"), b"thumb").unwrap();
            fdl_core::vfs::write(root.join(".DS_Store"), b"finder").unwrap();
            assert!(super::pristine(&root), "caches");
            let doc = docs(&root)[0].clone();
            let was = fdl_core::vfs::read_to_string(&doc).unwrap();
            let at = was.find("</title>").unwrap();
            fdl_core::vfs::write(&doc, format!("{}x{}", &was[..at], &was[at..])).unwrap();
            assert!(!super::pristine(&root), "edited");
            fdl_core::vfs::write(&doc, &was).unwrap();
            assert!(super::pristine(&root));
            fdl_core::vfs::write(root.join("我的笔记.md"), "mine").unwrap();
            assert!(!super::pristine(&root), "added");
            fdl_core::vfs::remove_file(root.join("我的笔记.md")).unwrap();
            fdl_core::vfs::create_dir_all(root.join(".ohmynote/trash/x")).unwrap();
            assert!(!super::pristine(&root), "trash");
            fdl_core::vfs::remove_dir_all(&root).unwrap();
        }
        let empty = fdl_core::vfs::TestDir::new("qmd-pristine");
        fdl_core::vfs::create_dir_all(&empty).unwrap();
        assert!(!super::pristine(&empty), "an empty folder isn't the guides");
        fdl_core::vfs::remove_dir_all(&empty).unwrap();
    }

    #[test]
    fn existing_library_is_never_reseeded() {
        let root = fdl_core::vfs::TestDir::new("qmd-guides");
        super::initialize(&root, false).unwrap();
        let all = docs(&root);
        let first = all[0].clone();
        fdl_core::vfs::write(&first, "<title>mine</title>").unwrap();
        super::initialize(&root, false).unwrap();
        assert_eq!(fdl_core::vfs::read_to_string(&first).unwrap(), "<title>mine</title>");
        for e in fdl_core::vfs::read_dir(&root).unwrap() {
            let p = e.unwrap().path();
            if p.file_name().unwrap().to_string_lossy().starts_with('.') { continue; }
            if p.fs_is_dir() { fdl_core::vfs::remove_dir_all(p).unwrap(); } else { fdl_core::vfs::remove_file(p).unwrap(); }
        }
        super::initialize(&root, false).unwrap();
        assert_eq!(docs(&root).len(), 0);
        fdl_core::vfs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn guides_are_in_the_current_format() {
        for files in [super::FILES, super::zh::FILES] {
            let (_, marker) = files.iter().find(|(n, _)| *n == ".ohmynote/format.json").unwrap();
            let marker: serde_json::Value = serde_json::from_slice(marker).unwrap();
            assert_eq!(marker["format"], fdl_core::store::FORMAT, "rebuild the guides with shared-mock/guides/build.py");
            assert!(marker.get("id").is_none(), "each library gets its own id when seeded");
            let meta: Vec<&str> = files.iter().map(|(n, _)| *n).filter(|n| n.starts_with(".ohmynote/") && *n != ".ohmynote/format.json").collect();
            assert!(meta.iter().all(|n| n.starts_with(&format!(".ohmynote/meta/{}/", super::BUNDLED_DEVICE))), "{meta:?}");
            assert!(meta.len() > 1);
        }
    }

    #[test]
    fn seeded_library_opens_with_its_folders_and_links() {
        for chinese in [false, true] { seeded_library_opens(chinese); }
    }

    fn seeded_library_opens(chinese: bool) {
        let root = fdl_core::vfs::TestDir::new("qmd-guides-open");
        super::seed(&root, chinese).unwrap();
        let internal_dir = root.join(crate::store::INTERNAL);
        let me = crate::store::device().id;
        assert_eq!(fdl_core::vfs::read_dir(internal_dir.join("meta")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>(), std::slice::from_ref(&me));
        let shared = || (tree(&internal_dir.join("meta")), fdl_core::vfs::read(internal_dir.join("format.json")).unwrap());
        let before = shared();
        let mut store = crate::store::Store::open_at(root.to_path_buf()).unwrap();
        let list = store.list();
        assert!(store.warnings.is_empty(), "{:?}", store.warnings);
        assert!(shared() == before, "opening the seeded library rewrote its metadata");
        assert_eq!(store.devices().iter().map(|d| d.device.id.clone()).collect::<Vec<_>>(), [me]);
        let top: Vec<_> = { let mut v: Vec<_> = list.iter().filter(|e| e.meta.parent.is_none()).collect(); v.sort_by_key(|e| e.meta.top_order); v.into_iter().map(|e| e.title.clone()).collect() };
        assert_eq!(top[0], if chinese { "欢迎使用 Oh My Notes" } else { "Welcome to Oh My Notes" }, "{top:?}");
        let docs: Vec<_> = list.iter().filter(|e| e.meta.folder.is_none()).collect();
        assert_eq!(docs.len(), super::files(chinese).iter().filter(|(n, _)| super::is_page(n)).count());
        use fdl_core::store::DocKind;
        assert!(docs.iter().any(|e| e.meta.markdown) && docs.iter().any(|e| e.meta.kind == DocKind::Board) && docs.iter().any(|e| e.meta.kind == DocKind::Table));
        assert!(list.iter().filter(|e| e.meta.folder.is_some()).count() >= 2);
        assert!(docs.iter().any(|e| e.meta.parent.is_some()));
        let ids: std::collections::HashSet<&str> = list.iter().map(|e| e.id.as_str()).collect();
        let links: Vec<_> = docs.iter().flat_map(|e| e.links.iter()).collect();
        assert!(!links.is_empty());
        for l in links { assert!(ids.contains(l.target.as_str()), "unresolved link {}", l.target); }
        use fdl_core::table::{field, FieldType, Value};
        let mut notes = 0;
        for e in docs.iter().filter(|e| e.meta.kind == DocKind::Table) {
            let base = fdl_core::table::sqlite::load(&store.file_path(&e.id).unwrap()).unwrap();
            for t in &base.tables { for f in t.fields.iter().filter(|f| f.ty == FieldType::Note) { for r in &t.records {
                let Value::Text(href) = r.get(f.id) else { continue };
                let rel = field::note_rel(&e.meta.rel, href);
                assert!(docs.iter().any(|d| Some(&d.meta.rel) == rel.as_ref() && d.meta.kind == DocKind::Doc), "{}: {href} is no guide", e.meta.rel);
                notes += 1;
            } } }
        }
        assert!(notes >= 10, "{notes} 笔记 cells");
        for e in docs.iter().filter(|e| !e.meta.named_by_file()) {
            let name = store.file_path(&e.id).unwrap().file_stem().unwrap().to_string_lossy().into_owned();
            assert_eq!(name, crate::store::file_name_for(&e.title), "build.py names {} differently", e.title);
        }
        assert!(!root.join("docs").fs_exists() && !root.join("index.json").fs_exists());
        fdl_core::objects::settle(&root);
        fdl_core::vfs::remove_dir_all(&root).unwrap();
    }

    fn tree(dir: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut out = std::collections::BTreeMap::new();
        for e in fdl_core::vfs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.fs_is_dir() { out.extend(tree(&p)); } else if p.file_name().unwrap() != ".lock" { out.insert(p.clone(), fdl_core::vfs::read(&p).unwrap()); }
        }
        out
    }

    #[test]
    fn windows_guides_use_windows_keys() {
        for (chinese, table) in [(false, super::WINDOWS_TEXT), (true, super::WINDOWS_TEXT_ZH)] {
            let files = super::files(chinese);
            let docs: Vec<&str> = files.iter().filter(|(n, _)| super::is_doc(n)).map(|(_, b)| std::str::from_utf8(b).unwrap()).collect();
            for (mac, _) in table { assert!(docs.iter().any(|d| d.contains(mac)), "stale WINDOWS_TEXT entry: {mac}"); }
            let all: String = docs.iter().map(|d| super::for_windows(d)).collect();
            assert!(all.contains("<code>Ctrl+B</code>") && all.contains("<code>Ctrl+Alt+1</code>") && all.contains("<code>Ctrl+Shift+C</code>"));
            let mac = |l: &&str| l.contains(['⌘', '⌥', '⇧', '⌃']);
            assert!(!all.lines().any(|l| mac(&l)), "{}", all.lines().find(mac).unwrap_or_default());
            for finder in ["Finder", "访达"] { assert!(!all.contains(finder), "{}", all.lines().find(|l| l.contains(finder)).unwrap_or_default()); }
        }
    }

    #[test]
    fn chinese_guides_match_the_english_ones() {
        let index = |files: &[(&str, &[u8])]| -> Vec<(String, String)> {
            let mut v = vec![];
            for (_, json) in files.iter().filter(|(n, _)| n.starts_with(".ohmynote/meta/") && !n.ends_with("/device.json")) {
                let shard: serde_json::Value = serde_json::from_slice(json).unwrap();
                for (id, fields) in shard["items"].as_object().unwrap() {
                    let f: serde_json::Map<_, _> = fields.as_object().unwrap().iter().filter(|(k, _)| !matches!(k.as_str(), "created" | "modified" | "path")).map(|(k, w)| (k.clone(), w[0].clone())).collect();
                    v.push((id.clone(), serde_json::Value::from(f).to_string()));
                }
            }
            v
        };
        let fields = |v: Vec<(String, String)>| { let mut f: Vec<String> = v.into_iter().map(|(_, f)| f).collect(); f.sort(); f };
        assert_eq!(fields(index(super::zh::FILES)), fields(index(super::FILES)));
        let en: std::collections::HashSet<String> = index(super::FILES).into_iter().map(|(id, _)| id).collect();
        assert!(index(super::zh::FILES).iter().all(|(id, _)| !en.contains(id)), "the Chinese guides' ids are their own");
        let names = |files: &[(&str, &[u8])]| files.iter().filter(|(n, _)| super::is_doc(n)).count();
        assert_eq!(names(super::zh::FILES), names(super::FILES));
        assert!(super::zh::FILES.iter().all(|(n, _)| !n.starts_with(".assets/")));
        let assets: std::collections::HashSet<&str> = super::FILES.iter().map(|(n, _)| *n).filter(|n| n.starts_with(".assets/")).collect();
        for (n, b) in super::zh::FILES.iter().filter(|(n, _)| super::is_doc(n)) {
            let xml = std::str::from_utf8(b).unwrap();
            for part in xml.split("=\".assets/").skip(1) {
                let path = format!(".assets/{}", &part[..part.find('"').unwrap()]);
                assert!(assets.contains(path.as_str()), "{n}: {path} is not in the English library");
            }
        }
    }

    #[test]
    fn simultaneous_first_launches() {
        let root = fdl_core::vfs::TestDir::new("fdl-guides");
        let runs: Vec<_> = (0..4).map(|_| { let root = root.to_path_buf(); std::thread::spawn(move || super::initialize(&root, false)) }).collect();
        for r in runs { r.join().unwrap().unwrap(); }
        let count = super::FILES.iter().filter(|(n, _)| super::is_doc(n)).count();
        assert!(count > 0);
        assert_eq!(docs(&root).len(), count);
        assert!(!root.join(".guides-pending").fs_exists());
        for p in docs(&root) { fdl_core::vfs::remove_file(p).unwrap(); }
        super::initialize(&root, false).unwrap();
        assert_eq!(docs(&root).len(), 0);
        let _ = fdl_core::vfs::remove_dir_all(&root);
    }
}
