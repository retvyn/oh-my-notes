use fdl_core::vfs::PathExt as _;
use crate::app::Workspace;
use crate::settings::tr;
use crate::ui::ToastKind;
use gpui::*;
use std::path::PathBuf;

pub const MARKDOWN_EXTS: [&str; 4] = ["md", "markdown", "mdown", "mdx"];

pub fn is_markdown_path(p: &std::path::Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| MARKDOWN_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn opens_here(p: &std::path::Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).and_then(fdl_core::shown::kind_of_name).is_some_and(|(kind, markdown)| kind.is_doc() && markdown)
}

pub fn is_openable_local(p: &std::path::Path) -> bool {
    is_markdown_path(p) || crate::export_formats::is_mdz_path(p)
}

fn pick(cx: &mut App) -> impl std::future::Future<Output = Option<Vec<PathBuf>>> + use<> {
    let picked = crate::devtools::take_pick();
    let extensions = Some(MARKDOWN_EXTS.iter().copied().chain(std::iter::once("mdz")).map(SharedString::from).collect());
    let prompt = picked.is_none().then(|| cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some(tr("打开", "Open").into()), extensions }));
    async move {
        match prompt {
            Some(p) => p.await.ok().and_then(Result::ok).flatten(),
            None => picked,
        }
    }
}

impl Workspace {
    pub fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        let paths = pick(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = paths.await else { return };
            let _ = this.update_in(cx, |w, window, cx| w.open_paths(&paths, Landing::Tab, window, cx));
        })
        .detach();
    }

    pub fn open_paths(&mut self, paths: &[PathBuf], to: Landing, window: &mut Window, cx: &mut Context<Self>) {
        let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().cloned().partition(|p| p.fs_is_dir());
        let (mdz, files): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| crate::export_formats::is_mdz_path(p));
        let (md, other): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| is_markdown_path(p));
        if !other.is_empty() { self.import_paths(&other, None, true, window, cx); }
        if !dirs.is_empty() { self.add_folders(&dirs, window, cx); }
        let mut opened = vec![];
        for p in &mdz {
            if let Some(existing) = self.mdz.doc_id_for_archive(p) {
                if !opened.contains(&existing) { opened.push(existing); }
            } else if let Some((id, session)) = self.open_mdz_path(p, window, cx) {
                self.mdz.insert(id.clone(), session);
                if !opened.contains(&id) { opened.push(id); }
            }
        }
        for p in &md {
            match self.store.open_local(p) {
                Ok(id) => if !opened.contains(&id) { opened.push(id) },
                Err(e) => self.show_toast_with(crate::design::Toast::new(ToastKind::Error, tr("打开文件失败", "Opening the file failed")).description(crate::settings::diagnostic(&e.to_string())), cx),
            }
        }
        self.entries.set(self.store.list());
        self.sort();
        if !opened.is_empty() {
            let here = window.window_handle();
            cx.defer(move |cx| for id in opened { show_opened(id, here, to, cx) });
        }
        cx.notify();
    }

    pub(crate) fn open_attachment(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        match self.store.open_local(path) {
            Ok(id) => {
                self.entries.set(self.store.list());
                self.sort();
                let here = window.window_handle();
                cx.defer(move |cx| show_opened(id, here, Landing::Tab, cx));
            }
            Err(e) => self.show_toast_with(crate::design::Toast::new(ToastKind::Error, tr("打开文件失败", "Opening the file failed")).description(crate::settings::diagnostic(&e.to_string())), cx),
        }
        cx.notify();
    }

    pub(crate) fn open_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        use fdl_core::app_url::Target;
        crate::logging::write(&format!("link {url}"));
        let missing = |w: &mut Self, msg: &str, cx: &mut Context<Self>| { w.show_toast_kind(ToastKind::Error, msg, cx); cx.notify(); };
        match Target::parse(url) {
            Err(e) => missing(self, &crate::localized_format!("无法打开链接：{}", "Could not open the link: {}", e), cx),
            Ok(Target::Doc { doc, block, comment, element, .. }) => {
                let Some(top) = self.entries.iter().find(|e| e.id == doc && e.meta.folder.is_none()).map(|e| e.top.clone()) else {
                    return missing(self, tr("找不到这篇文档：它可能已被移走或删除，或者所在的文件夹不在侧栏里", "Document not found: it may have been moved or deleted, or its folder isn't in the sidebar"), cx);
                };
                if !top.is_empty() && self.store.active_space().as_deref() != Some(top.as_str()) {
                    self.activate_space_only(&top, cx);
                }
                if !self.try_open(&doc, window, cx) { return }
                if let Some(c) = comment {
                    let found = self.editor.clone().is_some_and(|ed| ed.update(cx, |e, cx| e.show_comment_link(&c, cx)));
                    if !found { missing(self, tr("已打开文档，但找不到那条评论：它可能已被删除", "Opened the document, but the comment wasn't found: it may have been deleted"), cx) }
                    return;
                }
                if let Some(element) = element {
                    let found = self.editor.clone().is_some_and(|ed| ed.update(cx, |e, cx| e.show_board_element(block.as_deref(), &element, window, cx)));
                    if !found { missing(self, tr("已打开文档，但找不到链接的对象：它可能已被删除", "Opened the document, but the linked object wasn't found: it may have been deleted"), cx) }
                    return;
                }
                let Some(block) = block else { return };
                let found = self.editor.clone().and_then(|ed| ed.update(cx, |e, cx| {
                    let id = fdl_core::block_ref::locate(&e.core.doc, &block)?;
                    e.scroll_to_block(id, cx);
                    e.core.select_block(id);
                    Some(())
                }));
                if found.is_none() { missing(self, tr("已打开文档，但找不到那个块：文档可能已经改过", "Opened the document, but the block wasn't found: the document may have changed"), cx) }
            }
            Ok(Target::Folder { top, folder }) => {
                if !self.store.shown_tops().iter().any(|r| r.0 == top) { return missing(self, tr("找不到这个文件夹：它不在侧栏里", "Folder not found: it isn't in the sidebar"), cx) }
                let id = match folder {
                    Some(id) if self.entries.iter().any(|e| e.id == id && e.meta.folder.is_some() && e.top == top) => id,
                    Some(_) => return missing(self, tr("找不到这个文件夹：它可能已被移走或删除", "Folder not found: it may have been moved or deleted"), cx),
                    None => crate::shared_store::top_row(&top),
                };
                if self.store.active_space().as_deref() != Some(top.as_str()) {
                    self.activate_space_only(&top, cx);
                }
                self.open_folder(&id, window, cx);
            }
            Ok(Target::Trash) => self.show_view(crate::app::View::Trash, cx),
            Ok(Target::Sync { connect }) => {
                if let Some(link) = connect { crate::cloud::Cloud::offer(&link, cx) }
                self.open_settings(crate::settings::Page::Sync, cx);
            }
            Ok(Target::Clip { url, mode, title, folder, source_clipboard }) => {
                self.open_web_clipper_from_url(url, mode, title, folder, source_clipboard, window, cx);
            }
            Ok(Target::App) => {}
        }
    }

    pub(crate) fn alias_file(&self, name: &str, vault: &std::path::Path) -> Option<std::path::PathBuf> {
        let name = name.trim().to_lowercase();
        if name.is_empty() { return None }
        self.entries.iter().filter(|e| e.aliases.iter().any(|a| a.to_lowercase() == name))
            .filter_map(|e| self.store.file_path(&e.id)).filter(|p| p.starts_with(vault))
            .min_by_key(|p| (p.components().count(), p.as_os_str().len()))
    }

    pub(crate) fn open_relative(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.current.as_deref().and_then(|id| self.store.file_path(id)) else { return };
        let url = &self.follow_moved_links(cx).and_then(|m| m.get(url).cloned()).unwrap_or_else(|| url.to_string());
        let wiki = url.strip_prefix("ohmynote-wiki:");
        let (path, anchor) = match wiki {
            Some(raw) => {
                let (name, anchor) = crate::markdown::wiki_parts(raw);
                let vault = crate::markdown::wiki_vault(&source, self.store.folder_dir(None).as_deref(), &self.store.top_dirs());
                let found = crate::markdown::resolve_wiki(name, &source, &vault).or_else(|| self.alias_file(name, &vault));
                (found.unwrap_or_default(), anchor.to_string())
            }
            None => {
                let (name, anchor) = url.split_once('#').unwrap_or((url, ""));
                let name = crate::markdown::percent_decode(name);
                let Some(dir) = source.parent() else { return };
                (if name.is_empty() { source.clone() } else { dir.join(&name) }, crate::markdown::percent_decode(anchor))
            }
        };
        self.open_local_path(&path, &anchor, window, cx);
    }

}

fn is_link(s: &str) -> bool { s.split_once("://").is_some_and(|(scheme, _)| fdl_core::app_url::is_scheme(scheme)) }

pub(crate) fn runs_program(p: &std::path::Path) -> bool {
    const RUN: &[&str] = &["app", "command", "tool", "terminal", "sh", "bash", "zsh", "csh", "fish", "py", "pyw", "pl", "rb", "php", "js", "jse",
        "scpt", "applescript", "workflow", "action", "pkg", "mpkg", "dmg", "jar", "exe", "com", "bat", "cmd", "msi", "msix", "ps1", "vbs", "vbe",
        "wsf", "wsh", "scr", "pif", "hta", "cpl", "reg", "lnk", "desktop", "appimage", "run", "url", "webloc", "inetloc", "fileloc",
        "prefpane", "mobileconfig", "msp", "psm1", "appref-ms", "jnlp"];
    p.extension().and_then(|e| e.to_str()).is_none_or(|e| RUN.contains(&e.to_ascii_lowercase().as_str()))
}

#[derive(Clone, Default)]
pub struct Incoming(std::rc::Rc<std::cell::RefCell<(Vec<PathBuf>, Vec<String>)>>);

impl Incoming {
    pub fn from_args() -> Self {
        let me = Self::default();
        me.push_args(std::env::args_os().skip(1).filter_map(|a| a.into_string().ok()).collect());
        me
    }

    fn push_args(&self, args: Vec<String>) {
        let (links, paths): (Vec<String>, Vec<String>) = args.into_iter().partition(|a| is_link(a) || a.starts_with("file://"));
        self.push_urls(links);
        self.0.borrow_mut().0.extend(paths.into_iter().map(PathBuf::from).filter(|p| (is_openable_local(p) && p.fs_is_file()) || p.fs_is_dir()));
    }

    #[cfg(windows)]
    pub fn handoff(&self) -> Vec<String> {
        let q = self.0.borrow();
        q.0.iter().filter_map(|p| std::path::absolute(p).ok()?.into_os_string().into_string().ok()).chain(q.1.iter().cloned()).collect()
    }

    pub fn push_urls(&self, urls: Vec<String>) {
        if urls.is_empty() { return }
        let (links, files): (Vec<String>, Vec<String>) = urls.into_iter().partition(|u| is_link(u));
        let paths = files.iter().filter_map(|u| {
            let raw = u.strip_prefix("file://")?;
            let mut decoded = crate::markdown::percent_decode(raw.trim_end_matches('/'));
            if decoded.starts_with('/') && decoded.as_bytes().get(2) == Some(&b':') {
                decoded.remove(0);
            }
            Some(PathBuf::from(decoded))
        });
        let mut q = self.0.borrow_mut();
        q.0.extend(paths.filter(|p| is_openable_local(p) || p.fs_is_dir()));
        q.1.extend(links);
        drop(q);
        arrived();
    }

    pub fn deliver(self, cx: &mut App) {
        DELIVERING.with(|d| *d.borrow_mut() = Some(self.clone()));
        let born = web_time::Instant::now();
        let cold = std::rc::Rc::new(std::cell::Cell::new(false));
        cx.spawn(async move |cx| loop {
            #[cfg(windows)]
            {
                let (show, args): (Vec<String>, Vec<String>) = crate::single_instance::take().into_iter().filter(|a| a != crate::single_instance::HERE).partition(|a| a == crate::single_instance::SHOW);
                self.push_args(args);
                if !show.is_empty() { cx.update(show_app); }
            }
            let waiting = { let q = self.0.borrow(); !q.0.is_empty() || !q.1.is_empty() };
            if waiting {
                cx.update(|cx| {
                    let target = front_window(cx);
                    let Some(target) = target else { cold.set(true); request_main_window(cx); return };
                    main_window_registered();
                    let _ = target.update(cx, |w, window, cx| {
                        if w.starting() { cold.set(true); return }
                        bring_forward(window, cx);
                        let paths = std::mem::take(&mut self.0.borrow_mut().0);
                        let here = cold.replace(false) || born.elapsed() < std::time::Duration::from_secs(3);
                        if !paths.is_empty() { w.open_paths(&paths, if here { Landing::Here } else { Landing::Window }, window, cx); }
                        for link in std::mem::take(&mut self.0.borrow_mut().1) { w.open_link(&link, window, cx); }
                    });
                });
            }
            let waiting = { let q = self.0.borrow(); !q.0.is_empty() || !q.1.is_empty() };
            if waiting { cx.background_executor().timer(std::time::Duration::from_millis(250)).await; } else { next_arrival().await; }
        })
        .detach();
    }
}

pub(crate) fn front_window(cx: &mut App) -> Option<WindowHandle<Workspace>> {
    let stack = cx.window_stack().unwrap_or_else(|| cx.windows());
    let order: Vec<WindowHandle<Workspace>> = cx.active_window().into_iter().chain(stack).filter_map(|w| w.downcast::<Workspace>()).collect();
    order.iter().copied().find(|h| h.read_with(cx, |w, _| w.frame != crate::quick_note::Frame::Quick).unwrap_or(false)).or_else(|| order.first().copied())
}

static OPENING_MAIN_WINDOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn main_window_registered() {
    OPENING_MAIN_WINDOW.store(false, std::sync::atomic::Ordering::Release);
}

fn try_begin_main_window_open() -> bool {
    OPENING_MAIN_WINDOW
        .compare_exchange(false, true, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire)
        .is_ok()
}

fn request_main_window(cx: &mut App) {
    if !try_begin_main_window_open() {
        return;
    }
    crate::open_main_window(crate::devtools::scripted(), None, cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
        cx.update(|cx| {
            if front_window(cx).is_none() {
                main_window_registered();
            }
        });
    })
    .detach();
}

pub(crate) fn show_app(cx: &mut App) {
    let Some(w) = front_window(cx) else { return request_main_window(cx) };
    main_window_registered();
    let _ = w.update(cx, |_, window, cx| bring_forward(window, cx));
}

fn bring_forward(window: &mut Window, cx: &mut App) {
    if crate::devtools::scripted() { return }
    cx.activate(true);
    window.activate_window();
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Landing {
    Tab,
    Window,
    Here,
}

fn show_opened(id: String, here: AnyWindowHandle, to: Landing, cx: &mut App) {
    let windows: Vec<WindowHandle<Workspace>> = std::iter::once(here).chain(cx.windows()).filter_map(|w| w.downcast::<Workspace>()).collect();
    for h in windows {
        let shown = h.update(cx, |w, window, cx| {
            let Some(tab) = w.tab_showing(&id) else { return false };
            w.activate_tab(tab, window, cx);
            w.focus_page(window, cx);
            bring_forward(window, cx);
            true
        });
        if shown.unwrap_or(false) { return }
    }
    let Some(h) = here.downcast::<Workspace>() else { return };
    let _ = h.update(cx, |w, window, cx| match to {
        Landing::Tab => { w.open_in_new_tab(&id, true, window, cx); bring_forward(window, cx); }
        Landing::Here => { if w.try_open(&id, window, cx) { w.focus_page(window, cx); } bring_forward(window, cx); }
        Landing::Window => cx.defer(move |cx| { let opener = main_opener(here, cx); crate::quick_note::open_document(Some(id), opener, cx) }),
    });
}

fn main_opener(here: AnyWindowHandle, cx: &mut App) -> Option<crate::quick_note::Opener> {
    let stack = cx.window_stack().unwrap_or_else(|| cx.windows());
    std::iter::once(here).chain(stack).filter_map(|w| w.downcast::<Workspace>())
        .find_map(|h| h.update(cx, |w, window, _| w.opener(window)).ok().flatten())
}

thread_local! { static DELIVERING: std::cell::RefCell<Option<Incoming>> = const { std::cell::RefCell::new(None) }; }

#[cfg(feature = "devtools")]
pub(crate) fn hand_over(urls: Vec<String>) { DELIVERING.with(|d| if let Some(i) = &*d.borrow() { i.push_urls(urls) }) }

static ARRIVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WAITER: std::sync::Mutex<Option<std::task::Waker>> = std::sync::Mutex::new(None);
pub(crate) fn arrived() {
    ARRIVED.store(true, std::sync::atomic::Ordering::Release);
    if let Some(w) = WAITER.lock().ok().and_then(|mut w| w.take()) { w.wake(); }
}
fn next_arrival() -> impl std::future::Future<Output = ()> {
    use std::sync::atomic::Ordering;
    std::future::poll_fn(|cx| {
        if ARRIVED.swap(false, Ordering::AcqRel) { return std::task::Poll::Ready(()) }
        if let Ok(mut w) = WAITER.lock() { *w = Some(cx.waker().clone()); }
        if ARRIVED.swap(false, Ordering::AcqRel) { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn programs_only_show() {
        for p in ["a/报告.pdf", "幻灯片.PPTX", "页.html", "表.xlsx"] { assert!(!super::runs_program(std::path::Path::new(p)), "{p}"); }
        for p in ["安装.pkg", "x.command", "run.SH", "a.app", "setup.exe", "无扩展名"] { assert!(super::runs_program(std::path::Path::new(p)), "{p}"); }
    }

    #[test]
    fn every_language_says_why_a_link_did_not_open() {
        const TEXTS: [&str; 5] = ["无法打开链接：{}", "找不到这篇文档：它可能已被移走或删除，或者所在的文件夹不在侧栏里", "已打开文档，但找不到那个块：文档可能已经改过", "找不到这个文件夹：它不在侧栏里", "找不到这个文件夹：它可能已被移走或删除"];
        for l in crate::settings::Lang::ALL.into_iter().filter(|l| !matches!(l, crate::settings::Lang::Zh | crate::settings::Lang::En)) {
            for k in TEXTS { assert!(crate::l10n::get(l, k).is_some(), "{l:?}: {k}"); }
        }
    }

    #[test]
    fn markdown_opens_here() {
        for p in ["a/会议记录.md", ".assets/files/x/notes.MD", "b.markdown", "c.mdown"] { assert!(super::opens_here(std::path::Path::new(p)), "{p}"); }
        for p in ["报告.pdf", "页.xml", "图.excalidraw", "表.sqlite", "幻灯片.pptx", "a.txt", ".md", "无扩展名"] { assert!(!super::opens_here(std::path::Path::new(p)), "{p}"); }
        for (ext, _, markdown) in fdl_core::shown::LIBRARY_FILES { assert_eq!(super::opens_here(std::path::Path::new(&format!("x.{ext}"))), markdown, "{ext}"); }
    }

    #[test]
    fn app_links_accept_both_current_and_legacy_schemes() {
        assert!(super::is_link("ohmynotes://clip?url=https%3A%2F%2Fexample.com"));
        assert!(super::is_link("ohmynote://clip?url=https%3A%2F%2Fexample.com"));
        assert!(super::is_link("OhMyNotes://open?doc=1"));
        assert!(!super::is_link("https://example.com"));
        assert!(!super::is_link("file:///tmp/a.md"));
    }

    #[test]
    fn opening_main_window_guard_blocks_duplicate_cold_start_spawns() {
        super::main_window_registered();
        assert!(super::try_begin_main_window_open());
        assert!(!super::try_begin_main_window_open());
        super::main_window_registered();
        assert!(super::try_begin_main_window_open());
        super::main_window_registered();
    }
}
