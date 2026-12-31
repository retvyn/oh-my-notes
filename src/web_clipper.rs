use crate::app::Workspace;
use crate::design::{
    self, Align, Button, Dialog, Field, FieldSize, IconMorph, Label, MenuItem, MenuSeparator,
    Pointer, Popover, Segment, Segmented, Spinner, Switch, color, concentric, geo, hang, icon,
    room, scrim, space, text,
};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::{display_title, tr};
use crate::ui::{ToastKind, ui_text};
use fdl_core::clipper::{ClipError, ClipMode, ClipOptions, ClippedNote};
use gpui::{prelude::FluentBuilder, *};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static NEXT_CLIP_INSTANCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClipId {
    pub instance: u64,
    pub seq: u64,
}

#[derive(Clone, Debug)]
struct ClipTarget {
    dest: Option<String>,
    top_key: String,
    vault_root: PathBuf,
}

const DIALOG_W: f32 = 448.;
const PRIMARY_BTN_W: f32 = 104.;
const ERROR_SLOT_H: f32 = space::S5;
const MAX_URL_LEN: usize = 2048;
const MAX_MENU_H: f32 = 280.;
const MAX_INDENT_DEPTH: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DestOption {
    pub id: String,
    pub name: String,
    pub rel_path: String,
    pub full_path: String,
    pub depth: usize,
    pub is_space: bool,
    pub is_note_folder: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ClipFormState {
    pub instance_id: u64,
    pub mode: ClipMode,
    pub dest: Option<String>,
    pub localize_images: bool,
    pub title_override: Option<String>,
    pub source_clipboard: bool,
    pub initial_url: Option<String>,
    pub busy: bool,
    pub saving: bool,
    pub waiting_save: bool,
    pub error: Option<String>,
    pub cancel: Option<Arc<AtomicBool>>,
    pub seq: u64,
}

impl ClipFormState {
    pub(crate) fn manual(default_dest: Option<String>, clipboard_url: Option<String>) -> Self {
        Self {
            instance_id: NEXT_CLIP_INSTANCE.fetch_add(1, Ordering::Relaxed),
            mode: ClipMode::Article,
            dest: default_dest,
            localize_images: true,
            title_override: None,
            source_clipboard: false,
            initial_url: clipboard_url,
            busy: false,
            saving: false,
            waiting_save: false,
            error: None,
            cancel: None,
            seq: 0,
        }
    }

    pub(crate) fn from_target(
        url: String,
        mode: Option<ClipMode>,
        title: Option<String>,
        folder: Option<String>,
        source_clipboard: bool,
        default_dest: Option<String>,
        options: &[DestOption],
    ) -> Self {
        let dest = folder
            .as_deref()
            .and_then(|hint| resolve_folder_hint(hint, options))
            .or(default_dest);
        Self {
            instance_id: NEXT_CLIP_INSTANCE.fetch_add(1, Ordering::Relaxed),
            mode: mode.unwrap_or(ClipMode::Article),
            dest,
            localize_images: true,
            title_override: title,
            source_clipboard,
            initial_url: Some(url),
            busy: false,
            saving: false,
            waiting_save: false,
            error: None,
            cancel: None,
            seq: 0,
        }
    }

    pub(crate) fn on_url_edited(&mut self, current_url: &str) {
        self.error = None;
        if self.initial_url.as_deref().map(str::trim) != Some(current_url.trim()) {
            self.source_clipboard = false;
            self.title_override = None;
        }
    }

    pub(crate) fn active_id(&self) -> ClipId {
        ClipId { instance: self.instance_id, seq: self.seq }
    }

    pub(crate) fn matches_id(&self, id: ClipId) -> bool {
        self.instance_id == id.instance && self.seq == id.seq
    }

    pub(crate) fn begin_clip(&mut self) -> (u64, Arc<AtomicBool>) {
        self.abort();
        self.seq = self.seq.wrapping_add(1);
        let flag = Arc::new(AtomicBool::new(false));
        self.cancel = Some(flag.clone());
        self.busy = true;
        self.saving = false;
        self.waiting_save = false;
        self.error = None;
        (self.seq, flag)
    }

    pub(crate) fn abort(&mut self) {
        if let Some(flag) = self.cancel.take() {
            flag.store(true, Ordering::SeqCst);
        }
        self.busy = false;
        self.saving = false;
        self.waiting_save = false;
    }

    pub(crate) fn finish_error(&mut self, seq: u64, msg: String) -> bool {
        if self.seq != seq {
            return false;
        }
        self.busy = false;
        self.saving = false;
        self.waiting_save = false;
        self.cancel = None;
        self.error = Some(msg);
        true
    }

    pub(crate) fn finish_error_id(&mut self, id: ClipId, msg: String) -> bool {
        self.matches_id(id) && self.finish_error(id.seq, msg)
    }

    pub(crate) fn recover_from_save_cancel(&mut self) -> bool {
        if !self.waiting_save {
            return false;
        }
        self.busy = false;
        self.saving = false;
        self.waiting_save = false;
        self.cancel = None;
        true
    }

    pub(crate) fn clip_options(&self) -> ClipOptions {
        ClipOptions {
            mode: self.mode,
            title_override: self.title_override.clone(),
            tags: Vec::new(),
            localize_images: self.localize_images,
            allow_private: false,
        }
    }
}

pub struct WebClipper {
    pub(crate) state: ClipFormState,
    pub(crate) url: Entity<TextField>,
    pub(crate) folder_menu: bool,
    pub(crate) dest_anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    _subs: Vec<Subscription>,
}

impl Drop for WebClipper {
    fn drop(&mut self) {
        self.state.abort();
    }
}

pub(crate) fn extract_clipboard_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URL_LEN || trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    fdl_core::clipper::url::parse_http_url(trimmed).ok()?;
    Some(trimmed.to_string())
}

pub(crate) fn resolve_folder_hint(hint: &str, options: &[DestOption]) -> Option<String> {
    let norm = hint.trim().replace('\\', "/");
    let norm = norm.trim_matches('/');
    if norm.is_empty() {
        return None;
    }
    options
        .iter()
        .find(|o| o.id == norm)
        .or_else(|| options.iter().find(|o| !o.full_path.is_empty() && o.full_path.eq_ignore_ascii_case(norm)))
        .or_else(|| options.iter().find(|o| !o.rel_path.is_empty() && o.rel_path.eq_ignore_ascii_case(norm)))
        .or_else(|| options.iter().find(|o| o.name.eq_ignore_ascii_case(norm)))
        .map(|o| o.id.clone())
}

fn mode_icon(mode: ClipMode) -> &'static str {
    match mode {
        ClipMode::Article => "file-text",
        ClipMode::FullPage => "layers",
        ClipMode::Bookmark => "bookmark",
    }
}

fn format_clip_error(err: &ClipError) -> String {
    match err {
        ClipError::InvalidUrl(_) => tr("请输入有效的 http:// 或 https:// 网址", "Enter a valid http:// or https:// URL").to_string(),
        ClipError::BlockedUrl(_) => tr("不允许剪藏本机或内网地址", "Local and private network URLs are blocked").to_string(),
        ClipError::HttpStatus(code, _) => crate::localized_format!("网页返回 HTTP {}", "Page returned HTTP {}", code),
        ClipError::UnsupportedContent(_) => tr("该链接不是可剪藏的网页内容", "This URL is not a clippable web page").to_string(),
        ClipError::TooLarge(limit) => crate::localized_format!("网页超过 {} MB 大小限制", "Page exceeds the {} MB limit", limit / (1024 * 1024)),
        ClipError::Network(_) => tr("无法访问该网页，请检查网络或地址", "Could not reach this page; check the network or URL").to_string(),
        ClipError::Cancelled => String::new(),
    }
}

fn read_clipboard_text(cx: &App) -> Option<String> {
    let fake = crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().clone();
    match fake {
        Some(f) => Some(f.text),
        None => cx.read_from_clipboard().and_then(|i| i.text()),
    }
}

fn read_clipboard_html(cx: &App) -> Option<String> {
    let fake = crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().clone();
    match fake {
        Some(f) => f.html.filter(|h| !h.trim().is_empty()),
        None => {
            let item = cx.read_from_clipboard();
            crate::clipboard::clipboard_html(item.as_ref())
        }
    }
}

fn build_dest_options(store: &crate::shared_store::SharedStore, entries: &[crate::store::Entry]) -> Vec<DestOption> {
    let spaces: Vec<(String, String)> = store
        .top_spaces()
        .into_iter()
        .filter(|(_, _, _, err, _)| err.is_none())
        .map(|(k, n, _, _, _)| (k, n))
        .collect();
    let tree = crate::tree::Tree::new(entries);
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    for (entry, depth) in tree.rows(|_| true) {
        if entry.meta.folder.is_none() {
            continue;
        }
        let is_space = crate::shared_store::top_of_row(&entry.id).is_some();
        let name = if is_space {
            spaces
                .iter()
                .find(|(k, _)| k == &entry.top)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| display_title(&entry.title))
        } else {
            display_title(&entry.title)
        };
        stack.truncate(depth);
        stack.push(name.clone());
        let rel_path = if depth == 0 { String::new() } else { stack[1..].join("/") };
        let full_path = stack.join("/");
        out.push(DestOption {
            id: entry.id.clone(),
            name,
            rel_path,
            full_path,
            depth,
            is_space,
            is_note_folder: entry.note.is_some(),
        });
    }
    out
}

fn dest_display_label(dest: Option<&str>, options: &[DestOption], fallback: String, multi_space: bool) -> String {
    let Some(id) = dest else { return fallback };
    let Some(opt) = options.iter().find(|o| o.id == id) else { return fallback };
    if opt.is_space {
        opt.name.clone()
    } else if multi_space {
        opt.full_path.replace('/', " / ")
    } else if !opt.rel_path.is_empty() {
        opt.rel_path.replace('/', " / ")
    } else {
        opt.name.clone()
    }
}

impl Workspace {
    fn clear_menus_for_clipper(&mut self, cx: &mut Context<Self>) {
        self.doc_menu = false;
        self.doc_sub = None;
        self.row_menu = None;
        self.create_menu = None;
        self.mode_menu = false;
        self.export_md = None;
        self.import_apps = None;
        self.doc_info = None;
        self.move_dlg = None;
        self.vault_switch = None;
        self.app_import = None;
        self.local_backup_mgr = None;
        self.comments_page = None;
        self.assets_page = None;
        crate::cloud::ui::storage::close_folder_browser(cx);
    }

    pub(crate) fn recover_clipper_after_save_cancel(&mut self) {
        if let Some(c) = self.web_clipper.as_mut() {
            c.state.recover_from_save_cancel();
        }
    }

    pub(crate) fn open_web_clipper(&mut self, parent: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) {
            return;
        }
        self.clear_menus_for_clipper(cx);
        let default_dest = parent.or_else(|| self.creation_parent()).or_else(|| self.default_folder());
        let clipboard_url = read_clipboard_text(cx).as_deref().and_then(extract_clipboard_url);
        let state = ClipFormState::manual(default_dest, clipboard_url);
        self.install_web_clipper(state, window, cx);
    }

    pub(crate) fn open_web_clipper_from_url(
        &mut self,
        url: String,
        mode: Option<ClipMode>,
        title: Option<String>,
        folder: Option<String>,
        source_clipboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.still_loading(cx) {
            return;
        }
        self.clear_menus_for_clipper(cx);
        let options = build_dest_options(&self.store, &self.entries);
        let default_dest = self.creation_parent().or_else(|| self.default_folder());
        let state = ClipFormState::from_target(url, mode, title, folder, source_clipboard, default_dest, &options);
        self.install_web_clipper(state, window, cx);
    }

    fn install_web_clipper(&mut self, state: ClipFormState, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cur) = &self.web_clipper
            && (cur.state.saving || cur.state.busy)
            && let Some(incoming) = state.initial_url.as_deref().map(str::trim).filter(|u| !u.is_empty())
        {
            let active_url = cur.url.read(cx).text.trim();
            if active_url == incoming || cur.state.initial_url.as_deref().map(str::trim) == Some(incoming) {
                return;
            }
        }
        let keep_focus = self.web_clipper.is_some() || self.dialog_focus.is_open();
        self.web_clipper = None;
        let initial = state.initial_url.clone();
        let url = cx.new(|cx| {
            let mut f = TextField::new("https://…", cx);
            f.max_len = Some(MAX_URL_LEN);
            f.color = color::foreground();
            f.placeholder_color = color::placeholder();
            if let Some(text) = &initial {
                f.set_text(text, cx);
                f.select_all_text(cx);
            }
            f
        });
        let subs = vec![cx.subscribe_in(&url, window, |w, f, ev: &TextFieldEvent, window, cx| match ev {
            TextFieldEvent::Changed => {
                let text = f.read(cx).text.clone();
                if let Some(c) = w.web_clipper.as_mut()
                    && !c.state.busy
                {
                    c.state.on_url_edited(&text);
                    cx.notify();
                }
            }
            TextFieldEvent::Submit => w.submit_web_clipper(window, cx),
            TextFieldEvent::Cancel => w.web_clipper_escape(cx),
            _ => {}
        })];
        if keep_focus {
            let fh = url.focus_handle(cx);
            window.focus(&fh, cx);
        }
        self.web_clipper = Some(WebClipper {
            state,
            url,
            folder_menu: false,
            dest_anchor: Rc::new(Cell::new(None)),
            _subs: subs,
        });
        cx.notify();
    }

    pub(crate) fn close_web_clipper(&mut self, cx: &mut Context<Self>) {
        if let Some(mut c) = self.web_clipper.take() {
            c.state.abort();
            cx.notify();
        }
    }

    pub(crate) fn web_clipper_escape(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.web_clipper.as_mut()
            && c.folder_menu
        {
            c.folder_menu = false;
            cx.notify();
            return;
        }
        self.close_web_clipper(cx);
    }

    fn set_clip_error(&mut self, msg: String, cx: &mut Context<Self>) {
        if let Some(c) = self.web_clipper.as_mut() {
            c.folder_menu = false;
            c.state.busy = false;
            c.state.saving = false;
            c.state.waiting_save = false;
            c.state.cancel = None;
            c.state.error = Some(msg);
        }
        cx.notify();
    }

    fn set_clip_error_for(&mut self, clip_id: ClipId, msg: String, cx: &mut Context<Self>) {
        if let Some(c) = self.web_clipper.as_mut()
            && c.state.finish_error_id(clip_id, msg)
        {
            c.folder_menu = false;
            cx.notify();
        }
    }

    fn submit_web_clipper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((raw_url, dest, source_clipboard, busy)) = self.web_clipper.as_ref().map(|c| {
            (c.url.read(cx).text.trim().to_string(), c.state.dest.clone(), c.state.source_clipboard, c.state.busy)
        }) else {
            return;
        };
        if busy {
            return;
        }
        let parsed = match fdl_core::clipper::url::parse_http_url(&raw_url) {
            Ok(p) => p,
            Err(err) => return self.set_clip_error(format_clip_error(&ClipError::InvalidUrl(err)), cx),
        };
        let Some(top_key) = dest.as_deref().and_then(|d| self.store.top_of(d)).or_else(|| self.store.active_top()) else {
            return self.set_clip_error(crate::shared_store::no_folder().to_string(), cx);
        };
        let Some(vault_root) = self.store.top_path(&top_key) else {
            return self.set_clip_error(crate::shared_store::no_folder().to_string(), cx);
        };
        let clip_html_input = if source_clipboard {
            match read_clipboard_html(cx) {
                Some(html) if html.len() as u64 > fdl_core::clipper::fetch::MAX_HTML_BYTES => {
                    return self.set_clip_error(format_clip_error(&ClipError::TooLarge(fdl_core::clipper::fetch::MAX_HTML_BYTES)), cx);
                }
                Some(html) => Some(html),
                None => {
                    if let Some(c) = self.web_clipper.as_mut() {
                        c.state.source_clipboard = false;
                    }
                    return self.set_clip_error(tr("剪贴板中没有可剪藏的网页内容", "Clipboard has no web content to clip").to_string(), cx);
                }
            }
        } else {
            None
        };
        let Some(c) = self.web_clipper.as_mut() else { return };
        c.folder_menu = false;
        let (_, cancel) = c.state.begin_clip();
        let clip_id = c.state.active_id();
        let opts = c.state.clip_options();
        window.focus(&self.dialog_focus.handle, cx);
        let target = ClipTarget { dest, top_key, vault_root: vault_root.clone() };
        let url = parsed.to_url();
        let cancel_bg = cancel.clone();
        let fetch_task = cx.background_executor().spawn(async move {
            let mut note = match clip_html_input {
                Some(html) => fdl_core::clipper::clip_html(&html, &url, &opts)?,
                None => fdl_core::clipper::clip_url(&url, &opts, Some(&cancel_bg))?,
            };
            if cancel_bg.load(Ordering::SeqCst) {
                return Err(ClipError::Cancelled);
            }
            if opts.localize_images {
                fdl_core::clipper::localize_clipped_images(&mut note, &vault_root, &opts, Some(&cancel_bg));
            }
            if cancel_bg.load(Ordering::SeqCst) {
                return Err(ClipError::Cancelled);
            }
            Ok(note)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = fetch_task.await;
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let _ = this.update_in(cx, |w, window, cx| {
                if !w.web_clipper.as_ref().is_some_and(|c| c.state.matches_id(clip_id)) {
                    return;
                }
                match res {
                    Ok(note) => w.commit_clipped_note(note, target, clip_id, cancel.clone(), window, cx),
                    Err(ClipError::Cancelled) => {}
                    Err(err) => w.set_clip_error_for(clip_id, format_clip_error(&err), cx),
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn commit_clipped_note(
        &mut self,
        note: ClippedNote,
        target: ClipTarget,
        clip_id: ClipId,
        cancel: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cancel.load(Ordering::SeqCst) || !self.web_clipper.as_ref().is_some_and(|c| c.state.matches_id(clip_id)) {
            return;
        }
        if let Some(c) = self.web_clipper.as_mut() {
            c.state.waiting_save = false;
        }
        if self.store.file_task_busy() || self.file_history.busy {
            return self.set_clip_error_for(clip_id, tr("当前有正在进行的文件操作，请稍后再试", "Another file operation is in progress; try again shortly").to_string(), cx);
        }
        if self.tree_writes_pending() {
            let held = Rc::new(RefCell::new(Some(note)));
            let target_later = target.clone();
            let cancel_later = cancel.clone();
            self.after_tree_writes(move |w, window, cx| {
                if let Some(note) = held.borrow_mut().take() {
                    w.commit_clipped_note(note, target_later, clip_id, cancel_later.clone(), window, cx);
                }
            });
            return;
        }
        let held = Rc::new(RefCell::new(Some(note)));
        let (again, retry_target, retry_cancel) = (held.clone(), target.clone(), cancel.clone());
        if !self.save_before(cx, move |w, window, cx| {
            if let Some(note) = again.borrow_mut().take() {
                w.commit_clipped_note(note, retry_target.clone(), clip_id, retry_cancel.clone(), window, cx);
            }
        }) {
            if matches!(self.confirm, Some(crate::app::Confirm::SaveFailed)) {
                if let Some(c) = self.web_clipper.as_mut()
                    && c.state.matches_id(clip_id)
                {
                    c.state.waiting_save = true;
                }
            } else {
                self.set_clip_error_for(clip_id, tr("当前有正在进行的文件操作，请稍后再试", "Another file operation is in progress; try again shortly").to_string(), cx);
            }
            return;
        }
        let Some(note) = held.borrow_mut().take() else { return };
        let vault_ok = self.store.top_path(&target.top_key).as_ref() == Some(&target.vault_root)
            && target.dest.as_deref().is_none_or(|d| self.store.top_of(d).as_deref() == Some(target.top_key.as_str()));
        if !vault_ok {
            return self.set_clip_error_for(clip_id, crate::shared_store::no_folder().to_string(), cx);
        }
        let dest_key = target.dest.clone().unwrap_or_else(|| crate::shared_store::top_row(&target.top_key));
        let Some((key, mut writer)) = self.store.tree_writer(Some(&dest_key)).filter(|(k, _)| *k == target.top_key) else {
            return self.set_clip_error_for(clip_id, crate::shared_store::no_folder().to_string(), cx);
        };
        let Some(task_guard) = self.store.begin_file_task() else {
            return self.set_clip_error_for(clip_id, tr("当前有正在进行的文件操作，请稍后再试", "Another file operation is in progress; try again shortly").to_string(), cx);
        };
        if let Some(c) = self.web_clipper.as_mut()
            && c.state.matches_id(clip_id)
        {
            c.state.saving = true;
        }
        let markdown = self.quick_markdown(Some(&dest_key));
        let parent = self.store.real_parent(Some(&dest_key)).map(str::to_string);
        let place = match target.dest.as_deref() {
            Some(d) => self.place_name(Some(d)),
            None => {
                let n = self.folder_name(&target.top_key);
                if n.is_empty() { self.place_name(None) } else { n }
            }
        };
        let report = note.images;
        let title = display_title(&note.doc.title.text);
        let cancel_write = cancel.clone();
        let write_task = cx.background_executor().spawn(async move {
            if cancel_write.load(Ordering::SeqCst) {
                return None;
            }
            let journal = writer.track_file_changes();
            let saved = fdl_core::clipper::save_clipped_note(&mut writer, &note.doc, parent.as_deref(), markdown);
            let changes = journal.take();
            Some((saved, changes, crate::transfer::Listed::of(key, writer)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = write_task.await;
            drop(task_guard);
            let Some((saved, changes, listed)) = done else {
                return;
            };
            let cancelled = cancel.load(Ordering::SeqCst);
            let _ = this.update_in(cx, |w, window, cx| {
                w.take_import(listed, cx);
                match saved {
                    Ok(id) => {
                        w.remember_file_changes(changes, tr("剪藏网页", "Clip web page"));
                        if cancelled {
                            cx.notify();
                            return;
                        }
                        if w.web_clipper.as_ref().is_some_and(|c| c.state.matches_id(clip_id)) {
                            w.web_clipper = None;
                        }
                        if let Some(top) = w.entries.iter().find(|e| e.id == id).map(|e| e.top.clone())
                            && !top.is_empty()
                            && w.store.active_space().as_deref() != Some(top.as_str())
                        {
                            w.activate_space_only(&top, cx);
                        }
                        w.reveal_and_scroll_in_tree(&id, window, cx);
                        w.open(&id, window, cx);
                        let mut toast = design::Toast::new(
                            ToastKind::Success,
                            crate::localized_format!("已剪藏「{}」到「{}」", "Clipped “{}” into “{}”", title, place),
                        );
                        if report.failed > 0 {
                            let desc = crate::localized_count!(
                                report.failed,
                                "{} 张图片下载失败，已保留原链接",
                                "{} image failed to download and kept its remote link",
                                "{} images failed to download and kept their remote links",
                                report.failed
                            );
                            toast = toast.description(desc);
                        }
                        w.show_toast_with(toast, cx);
                    }
                    Err(err) => {
                        let msg = crate::settings::diagnostic(&err.to_string());
                        if let Some(c) = w.web_clipper.as_mut()
                            && c.state.finish_error_id(clip_id, msg.clone())
                        {
                        } else {
                            w.show_toast_kind(ToastKind::Error, &msg, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_web_clipper(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dlg = self.web_clipper.as_ref()?;
        let fh = dlg.url.read(cx).focus_handle(cx);
        design::focus::autofocus(&fh);
        let options = build_dest_options(&self.store, &self.entries);
        let multi_space = options.iter().filter(|o| o.is_space).count() > 1;
        let active_top_row = self.store.active_top().map(|k| crate::shared_store::top_row(&k));
        let effective_dest = dlg.state.dest.as_deref().or(active_top_row.as_deref());
        let dest_label = dest_display_label(effective_dest, &options, self.place_name(effective_dest), multi_space);

        let body = self.render_clip_body(dlg, &dest_label, window, cx);
        let footer = self.render_clip_footer(dlg, cx);
        let ws_esc = cx.entity().downgrade();
        let ws_enter = ws_esc.clone();
        let dialog = Dialog::new("web-clipper-dialog")
            .keys(
                &self.dialog_focus,
                move |_, cx| {
                    let _ = ws_esc.update(cx, |w, cx| w.web_clipper_escape(cx));
                },
                Some(move |window: &mut Window, cx: &mut App| {
                    let _ = ws_enter.update(cx, |w, cx| w.submit_web_clipper(window, cx));
                }),
            )
            .relative()
            .w(px(DIALOG_W))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .title(tr("剪藏网页", "Clip Web Page"))
            .closable(cx.listener(|w, _, _, cx| w.close_web_clipper(cx)))
            .child(body)
            .footer(footer);

        let popover = dlg.folder_menu.then(|| self.render_clip_dest_popover(dlg, effective_dest, &options, cx)).flatten();
        let layer = div()
            .absolute()
            .inset_0()
            .child(
                deferred(
                    scrim()
                        .id("web-clipper-mask")
                        .on_mouse_down(MouseButton::Left, cx.listener(|w, _, _, cx| w.close_web_clipper(cx)))
                        .child(dialog),
                )
                .with_priority(3),
            )
            .children(popover);
        Some(layer.into_any_element())
    }

    fn render_clip_body(&self, dlg: &WebClipper, dest_label: &str, window: &Window, cx: &mut Context<Self>) -> Div {
        let g = geo();
        let busy = dlg.state.busy;
        let url_focused = dlg.url.read(cx).is_focused(window);
        let has_error = dlg.state.error.is_some();
        let src_icon = if dlg.state.source_clipboard { "copy" } else { "globe" };

        let url_focus = dlg.url.focus_handle(cx);
        let url_body: AnyElement = if busy {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(dlg.url.read(cx).text.clone())
                .into_any_element()
        } else {
            div().flex_1().min_w_0().child(dlg.url.clone()).into_any_element()
        };
        let url_field = Field::new("web-clipper-url")
            .focused(!busy && url_focused)
            .invalid(has_error)
            .disabled(busy)
            .relative()
            .when(!busy, |d| d.on_mouse_down(MouseButton::Left, move |_, window, cx| window.focus(&url_focus, cx)))
            .child(IconMorph::new("web-clipper-src-icon", src_icon, 16., color::muted_foreground()))
            .child(url_body)
            .when(busy, |d| d.child(div().absolute().inset_0().occlude()));

        let mode_bar = Segmented::new()
            .named("web-clipper-mode")
            .w_full()
            .child(
                Segment::new("web-clipper-mode-article", tr("正文", "Article"))
                    .icon("file-text")
                    .selected(dlg.state.mode == ClipMode::Article)
                    .disabled(busy)
                    .on_click(cx.listener(|w, _, _, cx| {
                        if let Some(c) = w.web_clipper.as_mut() {
                            c.state.mode = ClipMode::Article;
                            cx.notify();
                        }
                    })),
            )
            .child(
                Segment::new("web-clipper-mode-full", tr("完整页面", "Full Page"))
                    .icon("layers")
                    .selected(dlg.state.mode == ClipMode::FullPage)
                    .disabled(busy)
                    .on_click(cx.listener(|w, _, _, cx| {
                        if let Some(c) = w.web_clipper.as_mut() {
                            c.state.mode = ClipMode::FullPage;
                            cx.notify();
                        }
                    })),
            )
            .child(
                Segment::new("web-clipper-mode-bookmark", tr("书签", "Bookmark"))
                    .icon("bookmark")
                    .selected(dlg.state.mode == ClipMode::Bookmark)
                    .disabled(busy)
                    .on_click(cx.listener(|w, _, _, cx| {
                        if let Some(c) = w.web_clipper.as_mut() {
                            c.state.mode = ClipMode::Bookmark;
                            cx.notify();
                        }
                    })),
            );

        let anchor_cell = dlg.dest_anchor.clone();
        let dest_field = Field::select_value("web-clipper-dest", dest_label.to_string())
            .sized(FieldSize::Default)
            .w_full()
            .open(dlg.folder_menu)
            .disabled(busy)
            .relative()
            .child(canvas(move |b, _, _| anchor_cell.set(Some(b)), |_, _, _, _| {}).absolute().inset_0())
            .when(!busy, |d| {
                d.on_click(cx.listener(|w, _, _, cx| {
                    if let Some(c) = w.web_clipper.as_mut() {
                        c.folder_menu = !c.folder_menu;
                        cx.notify();
                    }
                }))
            });

        let switch_r = concentric(g.dialog_r, space::S2);
        let switch_row = design::focus::focusable(
            div()
                .id("web-clipper-localize")
                .h(px(space::S8))
                .mx(px(-space::S2))
                .px(px(space::S2))
                .rounded(px(switch_r))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(space::S3))
                .when(!busy, |d| d.cursor_control().hover(|s| s.bg(color::accent_hover())))
                .when(busy, |d| d.opacity(0.5))
                .child(Label::new(tr("本地保存图片", "Save images locally")))
                .child(Switch::new(dlg.state.localize_images).keyed("web-clipper-localize-sw").disabled(busy)),
            switch_r,
        )
        .disabled(busy)
        .on_click(cx.listener(|w, _, _, cx| {
            if let Some(c) = w.web_clipper.as_mut()
                && !c.state.busy
            {
                c.state.localize_images = !c.state.localize_images;
                cx.notify();
            }
        }));

        let error_slot = div()
            .h(px(ERROR_SLOT_H))
            .w_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .text_size(px(g.text_xs))
            .line_height(px(text::xs_line()))
            .font_features(text::tabular_nums())
            .text_color(color::destructive())
            .when_some(dlg.state.error.clone(), |d, err| {
                d.child(div().w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().child(ui_text(err).optical()))
            });

        let group = |label: &'static str, control: AnyElement| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(space::S2))
                .child(Label::new(label))
                .child(control)
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(space::S4))
            .child(group(tr("网址", "URL"), url_field.into_any_element()))
            .child(group(tr("模式", "Mode"), mode_bar.into_any_element()))
            .child(group(tr("位置", "Location"), dest_field.into_any_element()))
            .child(switch_row)
            .child(error_slot)
    }

    fn render_clip_dest_popover(
        &self,
        dlg: &WebClipper,
        effective_dest: Option<&str>,
        options: &[DestOption],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if options.is_empty() {
            return None;
        }
        let anchor = dlg.dest_anchor.get()?;
        let row_count = options.len().max(1);
        let sep_count = options.iter().skip(1).filter(|o| o.is_space).count();
        let est_h = (2. * design::menu::PAD
            + row_count as f32 * design::menu::ROW_H
            + sep_count as f32 * design::menu::SEP_H)
            .min(MAX_MENU_H);
        let (pos, corner) = hang(anchor, Align::Start, Some(est_h));
        let max_h = room(pos, corner).min(MAX_MENU_H);

        let ws_close = cx.entity().downgrade();
        let mut menu = Popover::new("web-clipper-dest-menu")
            .menu()
            .w(anchor.size.width)
            .fit(max_h)
            .keyboard(move |_, cx| {
                let _ = ws_close.update(cx, |w, cx| {
                    if let Some(c) = w.web_clipper.as_mut() {
                        c.folder_menu = false;
                        cx.notify();
                    }
                });
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        for (i, opt) in options.iter().enumerate() {
            if i > 0 && opt.is_space {
                menu = menu.child(MenuSeparator::new());
            }
            let selected = effective_dest == Some(opt.id.as_str());
            let pick = opt.id.clone();
            let indent = opt.depth.min(MAX_INDENT_DEPTH) as f32 * space::S4;
            let glyph = if opt.is_note_folder { "file-text" } else { "folder" };
            let leading = div()
                .flex_none()
                .pl(px(indent))
                .flex()
                .items_center()
                .child(icon(glyph, 16., color::muted_foreground()));
            menu = menu.child(
                MenuItem::new(("web-clipper-dest-opt", i))
                    .leading(leading)
                    .label(opt.name.clone())
                    .checked(selected)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(c) = w.web_clipper.as_mut() {
                            c.state.dest = Some(pick.clone());
                            c.folder_menu = false;
                            cx.notify();
                        }
                    })),
            );
        }

        Some(
            deferred(
                div()
                    .id("web-clipper-dest-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(MouseButton::Left, cx.listener(|w, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(c) = w.web_clipper.as_mut() {
                            c.folder_menu = false;
                            cx.notify();
                        }
                    }))
                    .child(
                        anchored()
                            .anchor(corner)
                            .position(pos)
                            .snap_to_window_with_margin(design::menu::margin())
                            .child(menu),
                    ),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    fn render_clip_footer(&self, dlg: &WebClipper, cx: &mut Context<Self>) -> Div {
        let busy = dlg.state.busy;
        let url_empty = dlg.url.read(cx).text.trim().is_empty();
        let fg = color::primary_foreground();
        let action_icon: AnyElement = if busy {
            Spinner::new(16.).id("web-clipper-busy").color(fg).into_any_element()
        } else {
            IconMorph::new("web-clipper-go-icon", mode_icon(dlg.state.mode), 16., fg).into_any_element()
        };

        div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(space::S2))
            .child(
                Button::outline("web-clipper-cancel")
                    .label(tr("取消", "Cancel"))
                    .min_w(px(80.))
                    .on_click(cx.listener(|w, _, _, cx| w.close_web_clipper(cx))),
            )
            .child(
                Button::primary("web-clipper-ok")
                    .w(px(PRIMARY_BTN_W))
                    .disabled(busy || url_empty)
                    .child(action_icon)
                    .child(ui_text(tr("剪藏", "Clip")).optical())
                    .on_click(cx.listener(|w, _, window, cx| w.submit_web_clipper(window, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{ClipFormState, DestOption, dest_display_label, extract_clipboard_url, resolve_folder_hint};
    use fdl_core::clipper::ClipMode;
    use std::sync::atomic::Ordering;

    fn sample_options() -> Vec<DestOption> {
        vec![
            DestOption {
                id: "__top__:personal".into(),
                name: "Personal".into(),
                rel_path: String::new(),
                full_path: "Personal".into(),
                depth: 0,
                is_space: true,
                is_note_folder: false,
            },
            DestOption {
                id: "f-read".into(),
                name: "Reading".into(),
                rel_path: "Reading".into(),
                full_path: "Personal/Reading".into(),
                depth: 1,
                is_space: false,
                is_note_folder: false,
            },
            DestOption {
                id: "f-tech".into(),
                name: "Tech".into(),
                rel_path: "Reading/Tech".into(),
                full_path: "Personal/Reading/Tech".into(),
                depth: 2,
                is_space: false,
                is_note_folder: false,
            },
        ]
    }

    #[test]
    fn clipboard_url_extraction_accepts_only_single_line_http_urls() {
        assert_eq!(
            extract_clipboard_url("https://example.com/posts/1?q=rust#top"),
            Some("https://example.com/posts/1?q=rust#top".into())
        );
        assert_eq!(
            extract_clipboard_url("  http://example.org/a/b  \n"),
            Some("http://example.org/a/b".into())
        );
        assert_eq!(extract_clipboard_url(""), None);
        assert_eq!(extract_clipboard_url("   \n\t "), None);
        assert_eq!(extract_clipboard_url("https://a.com\nhttps://b.com"), None);
        assert_eq!(extract_clipboard_url("https://a.com\r\nhttps://b.com"), None);
        assert_eq!(extract_clipboard_url("Read https://a.com now"), None);
        assert_eq!(extract_clipboard_url("file:///etc/passwd"), None);
        assert_eq!(extract_clipboard_url("javascript:alert(1)"), None);
        assert_eq!(extract_clipboard_url("data:text/html,<h1>x</h1>"), None);
        assert_eq!(extract_clipboard_url("ohmynotes://clip?url=https://a.com"), None);
        assert_eq!(extract_clipboard_url("https://user:pass@example.com/"), None);
        assert_eq!(extract_clipboard_url(&format!("https://example.com/{}", "a".repeat(2100))), None);
    }

    #[test]
    fn target_clip_prefill_and_state_transitions_work_cleanly() {
        let opts = sample_options();
        let mut st = ClipFormState::from_target(
            "https://example.com/deep".into(),
            Some(ClipMode::FullPage),
            Some("Saved Title".into()),
            Some("Reading/Tech".into()),
            true,
            Some("__top__:personal".into()),
            &opts,
        );
        assert_eq!(st.mode, ClipMode::FullPage);
        assert_eq!(st.dest.as_deref(), Some("f-tech"));
        assert!(st.source_clipboard);
        assert!(st.localize_images);
        assert_eq!(st.title_override.as_deref(), Some("Saved Title"));
        assert!(!st.busy);

        let (seq1, flag1) = st.begin_clip();
        assert_eq!(seq1, 1);
        assert!(st.busy);
        assert!(!flag1.load(Ordering::SeqCst));

        st.abort();
        assert!(!st.busy);
        assert!(flag1.load(Ordering::SeqCst));
        assert!(st.cancel.is_none());

        let (seq2, flag2) = st.begin_clip();
        assert_eq!(seq2, 2);
        assert!(!flag2.load(Ordering::SeqCst));
        assert!(!st.finish_error(seq1, "stale".into()));
        assert!(st.busy);
        assert!(st.error.is_none());
        assert!(st.finish_error(seq2, "HTTP 404".into()));
        assert!(!st.busy);
        assert_eq!(st.error.as_deref(), Some("HTTP 404"));

        st.on_url_edited("https://example.com/deep");
        assert!(st.error.is_none());
        assert!(st.source_clipboard);
        assert_eq!(st.title_override.as_deref(), Some("Saved Title"));

        st.on_url_edited("https://other.example/new");
        assert!(!st.source_clipboard);
        assert!(st.title_override.is_none());
    }

    #[test]
    fn folder_hint_resolution_matches_id_path_and_name_with_default_fallback() {
        let opts = sample_options();
        assert_eq!(resolve_folder_hint("f-read", &opts).as_deref(), Some("f-read"));
        assert_eq!(resolve_folder_hint("reading/tech", &opts).as_deref(), Some("f-tech"));
        assert_eq!(resolve_folder_hint("Personal\\Reading\\Tech", &opts).as_deref(), Some("f-tech"));
        assert_eq!(resolve_folder_hint("Reading", &opts).as_deref(), Some("f-read"));
        assert_eq!(resolve_folder_hint("missing/path", &opts), None);
        assert_eq!(resolve_folder_hint("   ", &opts), None);

        let fallback = ClipFormState::from_target(
            "https://example.com/".into(),
            None,
            None,
            Some("does-not-exist".into()),
            false,
            Some("f-read".into()),
            &opts,
        );
        assert_eq!(fallback.mode, ClipMode::Article);
        assert_eq!(fallback.dest.as_deref(), Some("f-read"));
        assert!(!fallback.source_clipboard);
        let clip_opts = fallback.clip_options();
        assert_eq!(clip_opts.mode, ClipMode::Article);
        assert!(clip_opts.localize_images);
        assert!(!clip_opts.allow_private);
        assert_eq!(dest_display_label(Some("f-tech"), &opts, "Fallback".into(), false), "Reading / Tech");
        assert_eq!(dest_display_label(Some("f-tech"), &opts, "Fallback".into(), true), "Personal / Reading / Tech");
        assert_eq!(dest_display_label(Some("__top__:personal"), &opts, "Fallback".into(), true), "Personal");

        let mut first = ClipFormState::manual(None, Some("https://a.example/".into()));
        let mut second = ClipFormState::manual(None, Some("https://b.example/".into()));
        first.begin_clip();
        second.begin_clip();
        let id1 = first.active_id();
        let id2 = second.active_id();
        assert_ne!(id1, id2);
        assert!(!second.matches_id(id1));
        assert!(!second.finish_error_id(id1, "stale".into()));
        assert!(second.busy);
        second.waiting_save = true;
        assert!(second.recover_from_save_cancel());
        assert!(!second.busy && !second.waiting_save);
    }
}
