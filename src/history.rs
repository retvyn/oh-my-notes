use crate::app::{Workspace, HEADER_H};
use crate::editor::core::Core;
use crate::input::{TextField, TextFieldEvent};
use crate::theme::{self, Theme};
use crate::ui::{TitleBarExt, format_date};
use crate::design::{Badge, Button, ButtonSize, Pointer, Segment, Segmented, Switch, color, geo, menu as dmenu};
use fdl_core::changes::Change;
use fdl_core::model::BlockId;
use fdl_core::versions::Version;
use fdl_core::remote::cloud::api::FileVersion;
use fdl_core::remote::storage_sync::{RemoteHistorySource, RemoteHistoryVersion};
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};

pub type Past = std::sync::Arc<fdl_core::history_ops::Hist>;

pub const DRAWER_W: f32 = 300.;

pub struct HistoryView {
    pub id: String,
    pub versions: Vec<Version>,
    pub selected: Option<String>,
    pub marks: bool,
    pub change_blocks: Vec<BlockId>,
    pub change_index: usize,
    pub named_only: bool,
    pub delta: HashMap<String, (usize, usize)>,
    pub error: Option<String>,
    pub list_scroll: ScrollHandle,
    pub cloud: Vec<FileVersion>,
    pub cloud_from: Option<(String, String)>,
    pub storage: Vec<RemoteHistoryVersion>,
    pub storage_from: Option<(Option<String>, String, std::path::PathBuf, String)>,
    pub storage_offline: Option<String>,
    pub storage_preview_bytes: Option<Vec<u8>>,
    pub storage_loading: bool,
    pub storage_preview_loading: bool,
    pub preview_seq: u64,
    pub past: Option<Past>,
    pub authors: HashMap<String, (String, Option<String>)>,
    pub expanded: HashSet<String>,
    pub blocked: Option<(bool, String)>,
    pub folder: Option<Folder>,
    pub pending: Option<String>,
}

pub struct Folder {
    pub key: String,
    pub root: std::path::PathBuf,
    pub name: String,
    pub read: bool,
    pub changes: Vec<FolderChange>,
    pub selected: Option<String>,
    pub busy: bool,
}

pub struct FolderChange { pub index: usize, pub commit: String, pub ms: u64, pub who: String, pub round: Option<String>, pub files: Vec<String> }

const CLOUD: &str = "cloud:";
const STORAGE: &str = "storage:";

fn cloud_commit(name: &str) -> Option<&str> { name.strip_prefix(CLOUD) }
fn storage_id(name: &str) -> Option<&str> { name.strip_prefix(STORAGE) }

#[derive(Clone, Copy)]
enum Row<'a> { Local(&'a Version), Cloud(&'a FileVersion), Storage(&'a RemoteHistoryVersion) }
impl Row<'_> {
    fn ms(&self) -> u64 {
        match self {
            Row::Local(v) => v.ms,
            Row::Cloud(v) => v.time,
            Row::Storage(v) => v.ms,
        }
    }
    fn name(&self) -> String {
        match self {
            Row::Local(v) => v.name.clone(),
            Row::Cloud(v) => format!("{CLOUD}{}", v.commit),
            Row::Storage(v) => format!("{STORAGE}{}", v.id),
        }
    }
}

pub struct Preview {
    pub core: Core,
    pub reading: bool,
    pub name: String,
}

pub struct VersionRename {
    pub name: String,
    pub field: Entity<TextField>,
    _subs: Vec<Subscription>,
}

pub(crate) fn folder_history_offered(key: &str, cx: &App) -> bool {
    cx.has_global::<crate::cloud::Cloud>() && crate::cloud::Cloud::folder(key, cx).is_some()
}

impl Workspace {
    pub(crate) fn folder_history(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_folder_history(key, window, cx);
    }
}

pub(crate) fn day_key(secs: u64) -> (i64, u32, u32) {
    let (y, m, d, _, _) = crate::time::civil(secs);
    (y, m, d)
}

pub(crate) fn day_label(secs: u64) -> SharedString {
    let now = crate::time::now();
    let day = day_key(secs);
    if day == day_key(now) {
        crate::settings::tr("今天", "Today").into()
    } else if day == day_key(now.saturating_sub(86_400)) {
        crate::settings::tr("昨天", "Yesterday").into()
    } else {
        format_date(secs).into()
    }
}

pub(crate) fn hhmm(secs: u64) -> String {
    let (_, _, _, h, mi) = crate::time::civil(secs);
    format!("{h:02}:{mi:02}")
}

fn delta_text(name: &str, delta: &HashMap<String, (usize, usize)>) -> String {
    let text = match delta.get(name).copied() {
        None => crate::settings::tr("最早的一份", "Earliest").to_string(),
        Some((0, 0)) => crate::settings::tr("与上一份同行数", "Same length").to_string(),
        Some((a, 0)) => crate::localized_format!("+{} 行", "+{} lines", a),
        Some((0, r)) => crate::localized_format!("−{} 行", "−{} lines", r),
        Some((a, r)) => crate::localized_format!("+{} 行 −{} 行", "+{} −{} lines", a, r),
    };
    match delta.get(name).copied() { Some((a, r)) if crate::settings::english() && a.max(r) == 1 && a + r <= 1 => text.replace(" lines", " line"), _ => text }
}

fn same_save(v: &Version, c: &FileVersion) -> bool { v.size == c.size && v.ms.abs_diff(c.time) <= 10_000 }

fn same_storage_version(v: &Version, s: &RemoteHistoryVersion) -> bool {
    match &s.source {
        RemoteHistorySource::ObjectBlob { commit, .. } if !commit.is_empty() && v.name.contains(commit.as_str()) => true,
        RemoteHistorySource::LegacySnapshot { rel } if rel.ends_with(&format!("/{}", v.name)) => true,
        _ => v.size == s.size && v.ms.abs_diff(s.ms) <= 10_000,
    }
}

fn storage_rename_key(s: &RemoteHistoryVersion, versions: &[Version]) -> Option<String> {
    match &s.source {
        RemoteHistorySource::ObjectBlob { commit, path, .. } if !commit.is_empty() => {
            let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("xml");
            Some(format!("{}-{commit}.{ext}", s.ms))
        }
        RemoteHistorySource::LegacySnapshot { .. } => {
            versions.iter().find(|v| same_storage_version(v, s)).map(|v| v.name.clone())
        }
        _ => None,
    }
}

fn selection_ready(h: &HistoryView, preview_name: Option<&str>, is_table: bool) -> bool {
    let Some(sel) = h.selected.as_deref() else { return false };
    if h.error.is_some() || h.storage_preview_loading {
        return false;
    }
    if cloud_commit(sel).is_some() {
        return preview_name == Some(sel);
    }
    if storage_id(sel).is_some() {
        return preview_name == Some(sel) && (!is_table || h.storage_preview_bytes.is_some());
    }
    preview_name == Some(sel)
}

fn merged<'a>(
    versions: &'a [Version],
    cloud: &'a [FileVersion],
    storage: &'a [RemoteHistoryVersion],
) -> (Vec<&'a Version>, Vec<&'a FileVersion>, Vec<&'a RemoteHistoryVersion>) {
    let same = same_save;
    let locals: Vec<&Version> = versions
        .iter()
        .filter(|v| {
            !storage.iter().any(|s| same_storage_version(v, s))
                && (v.label.is_some() || !cloud.iter().any(|c| same(v, c)))
        })
        .collect();
    let clouds: Vec<&FileVersion> = cloud
        .iter()
        .filter(|c| !versions.iter().any(|v| v.label.is_some() && same(v, c)))
        .collect();
    let storages: Vec<&RemoteHistoryVersion> = storage.iter().collect();
    (locals, clouds, storages)
}

impl Workspace {
    pub fn open_history(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.flush(cx);
        let versions = self.store.versions(id);
        let mut delta = HashMap::new();
        for (i, v) in versions.iter().enumerate() {
            let Some(older) = versions.get(i + 1) else { continue };
            if let Ok(lines) = self.store.version_diff(id, &v.name, Some(&older.name)) {
                delta.insert(v.name.clone(), fdl_core::diff::counts(&lines));
            }
        }
        let first = versions.first().map(|v| v.name.clone());
        self.history = Some(HistoryView {
            id: id.to_string(),
            versions,
            selected: None,
            marks: true,
            change_blocks: vec![],
            change_index: 0,
            named_only: false,
            delta,
            error: None,
            list_scroll: ScrollHandle::new(),
            cloud: vec![],
            cloud_from: None,
            storage: vec![],
            storage_from: None,
            storage_offline: None,
            storage_preview_bytes: None,
            storage_loading: false,
            storage_preview_loading: false,
            preview_seq: 0,
            past: None,
            authors: HashMap::new(),
            expanded: HashSet::new(),
            blocked: None,
            folder: None,
            pending: None,
        });
        self.read_cloud_versions(id, window, cx);
        self.read_storage_versions(id, window, cx);
        self.doc_menu = false;
        self.doc_sub = None;
        self.mark_history_drawer(true, cx);
        match first {
            Some(name) => self.preview_version(&name, window, cx),
            None => {
                self.preview = None;
                window.focus(&self.focus, cx);
                cx.notify();
            }
        }
    }

    pub fn preview_version(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let Some(h) = self.history.as_ref() else { return };
        if let Some(commit) = cloud_commit(name) { return self.preview_cloud(commit.to_string(), window, cx) }
        if let Some(sid) = storage_id(name) { return self.preview_storage(sid.to_string(), window, cx) }
        let id = h.id.clone();
        let marks_on = h.marks;
        let Some(index) = h.versions.iter().position(|v| v.name == name) else { return };
        let previous = h.versions.get(index + 1).map(|v| v.name.clone());
        let doc = match self.store.version_document(&id, name) {
            Ok(d) => d,
            Err(e) => return self.set_history_error(e.to_string(), cx),
        };
        let changes: Vec<(BlockId, Change)> = match previous.filter(|_| marks_on) {
            Some(prev) => self.store.version_document(&id, &prev).ok()
                .map(|older| fdl_core::changes::block_changes(&older, &doc))
                .unwrap_or_default(),
            None => vec![],
        };
        let change_blocks: Vec<BlockId> = changes.iter().map(|(id, _)| *id).collect();
        let first_change = change_blocks.first().copied();
        let marks: HashMap<BlockId, Change> = changes.into_iter().collect();
        if self.preview.is_none()
            && let Some(ed) = &self.editor
        {
            let e = ed.read(cx);
            self.preview = Some(Preview { core: e.core.clone(), reading: e.read_only, name: name.to_string() });
        }
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                if e.table_file { e.reset_tables(); }
                e.receive_document(&Core::new(doc), cx);
                e.set_read_only(true, cx);
                e.set_preview(true, cx);
                e.diff_marks = (!marks.is_empty()).then_some(marks);
                e.diff_focus = first_change;
                match first_change {
                    Some(b) => e.scroll_to_block(b, cx),
                    None => {
                        e.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
                        cx.notify();
                    }
                }
            });
        }
        if let Some(p) = self.preview.as_mut() { p.name = name.to_string() }
        if let Some(h) = self.history.as_mut() {
            h.selected = Some(name.to_string());
            h.change_blocks = change_blocks;
            h.change_index = 0;
            h.error = None;
            h.storage_preview_loading = false;
            h.storage_preview_bytes = None;
            h.preview_seq = h.preview_seq.wrapping_add(1);
        }
        cx.notify();
    }

    pub fn exit_preview(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.preview.take() else { return };
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                if e.table_file { e.reset_tables(); }
                e.receive_document(&p.core, cx);
                e.diff_marks = None;
                e.diff_focus = None;
                e.set_preview(false, cx);
                e.set_read_only(p.reading, cx);
                cx.notify();
            });
        }
        if let Some(h) = self.history.as_mut() {
            h.selected = None;
            h.change_blocks.clear();
            h.change_index = 0;
            h.storage_preview_loading = false;
            h.storage_preview_bytes = None;
            h.preview_seq = h.preview_seq.wrapping_add(1);
        }
        cx.notify();
    }

    pub fn close_history(&mut self, cx: &mut Context<Self>) {
        self.exit_preview(cx);
        self.history = None;
        self.version_rename = None;
        self.mark_history_drawer(false, cx);
        cx.notify();
    }

    pub(crate) fn is_doc_history(&self) -> bool {
        self.history.as_ref().is_some_and(|h| h.folder.is_none())
    }

    fn mark_history_drawer(&self, on: bool, cx: &mut Context<Self>) {
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.history_drawer = on;
                cx.notify();
            });
        }
    }

    pub fn toggle_history_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.history.as_mut() else { return };
        h.marks = !h.marks;
        let on = h.marks;
        let Some(name) = h.selected.clone() else { cx.notify(); return };
        if !on {
            h.change_blocks.clear();
            h.change_index = 0;
            h.preview_seq = h.preview_seq.wrapping_add(1);
            h.storage_preview_loading = false;
            if let Some(ed) = &self.editor {
                ed.update(cx, |e, cx| {
                    e.diff_marks = None;
                    e.diff_focus = None;
                    cx.notify();
                });
            }
            cx.notify();
            return;
        }
        if let Some(commit) = cloud_commit(&name) {
            return self.preview_cloud(commit.to_string(), window, cx);
        }
        if let Some(sid) = storage_id(&name) {
            return self.preview_storage(sid.to_string(), window, cx);
        }
        let (id, versions) = (h.id.clone(), h.versions.clone());
        let previous = versions.iter().position(|v| v.name == name).and_then(|i| versions.get(i + 1).map(|v| v.name.clone()));
        let shown = self.editor.as_ref().map(|ed| ed.read(cx).core.doc.clone());
        let changes: Vec<(BlockId, Change)> = match (previous, shown) {
            (Some(prev), Some(shown)) => self.store.version_document(&id, &prev).ok()
                .map(|older| fdl_core::changes::block_changes(&older, &shown))
                .unwrap_or_default(),
            _ => vec![],
        };
        let change_blocks: Vec<BlockId> = changes.iter().map(|(id, _)| *id).collect();
        let first_change = change_blocks.first().copied();
        let marks: HashMap<BlockId, Change> = changes.into_iter().collect();
        if let Some(h) = self.history.as_mut() {
            h.change_blocks = change_blocks;
            h.change_index = 0;
        }
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.diff_marks = (!marks.is_empty()).then_some(marks);
                e.diff_focus = first_change;
                if let Some(b) = first_change { e.scroll_to_block(b, cx); } else { cx.notify(); }
            });
        }
        cx.notify();
    }

    pub fn step_history_change(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(h) = self.history.as_mut() else { return };
        if !h.marks || h.change_blocks.is_empty() { return }
        let last = h.change_blocks.len().saturating_sub(1) as isize;
        let next = (h.change_index as isize + delta).clamp(0, last) as usize;
        h.change_index = next;
        let target = h.change_blocks[next];
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.diff_focus = Some(target);
                e.scroll_to_block(target, cx);
            });
        }
        cx.notify();
    }

    pub fn toggle_history_named(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = self.history.as_mut() { h.named_only = !h.named_only }
        cx.notify();
    }

    pub fn save_version_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flush(cx) { return }
        let Some(h) = self.history.as_ref() else { return };
        let id = h.id.clone();
        match self.store.save_version_now(&id) {
            Ok(true) => self.show_toast_kind(crate::editor_ui::ToastKind::Success, crate::settings::tr("已保存当前版本", "Saved a version"), cx),
            Ok(false) => self.show_toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::tr("与最新版本相同", "Same as the newest version"), cx),
            Err(e) => return self.set_history_error(e.to_string(), cx),
        }
        self.refresh_history(window, cx);
    }

    fn refresh_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(h) = self.history.as_ref() else { return };
        let id = h.id.clone();
        let keep = h.selected.clone();
        let versions = self.store.versions(&id);
        let mut delta = HashMap::new();
        for (i, v) in versions.iter().enumerate() {
            let Some(older) = versions.get(i + 1) else { continue };
            if let Ok(lines) = self.store.version_diff(&id, &v.name, Some(&older.name)) {
                delta.insert(v.name.clone(), fdl_core::diff::counts(&lines));
            }
        }
        let was_previewing = self.preview.is_some();
        let target = keep
            .and_then(|k| {
                if let Some(sid) = storage_id(&k) {
                    h.storage.iter().any(|sv| sv.id == sid).then_some(k)
                } else if let Some(c) = cloud_commit(&k) {
                    h.cloud.iter().any(|cv| cv.commit == c).then_some(k)
                } else {
                    versions.iter().find(|v| v.name == k).map(|lv| {
                        h.storage
                            .iter()
                            .find(|sv| same_storage_version(lv, sv))
                            .map(|sv| format!("{STORAGE}{}", sv.id))
                            .unwrap_or(k)
                    })
                }
            })
            .or_else(|| {
                if !was_previewing {
                    return None;
                }
                if let Some(first_local) = versions.first() {
                    Some(
                        h.storage
                            .iter()
                            .find(|sv| same_storage_version(first_local, sv))
                            .map(|sv| format!("{STORAGE}{}", sv.id))
                            .unwrap_or_else(|| first_local.name.clone()),
                    )
                } else {
                    h.storage.first().map(|sv| format!("{STORAGE}{}", sv.id))
                }
            });
        if let Some(h) = self.history.as_mut() {
            h.versions = versions;
            h.delta = delta;
            h.error = None;
        }
        match target {
            Some(name) => self.preview_version(&name, window, cx),
            None => {
                if was_previewing { self.exit_preview(cx) }
                if let Some(h) = self.history.as_mut() { h.selected = None }
                cx.notify();
            }
        }
    }

    fn is_table(&self, id: &str) -> bool { self.entries.iter().any(|e| e.id == id && e.meta.kind == crate::store::DocKind::Table) }

    fn preview_ready(&self) -> bool {
        let Some(h) = self.history.as_ref() else { return false };
        selection_ready(h, self.preview.as_ref().map(|p| p.name.as_str()), self.is_table(&h.id))
    }

    pub fn restore_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview_ready() { return }
        let Some((id, name)) = self.history.as_ref().and_then(|h| h.selected.clone().map(|n| (h.id.clone(), n))) else { return };
        if self.store.is_locked(&id) {
            return self.set_history_error(crate::settings::tr("文档已锁定，请先解锁后再还原", "Document is locked; unlock it before restoring").to_string(), cx);
        }
        if cloud_commit(&name).is_some() { return self.restore_cloud(window, cx) }
        if storage_id(&name).is_some() { return self.restore_storage(window, cx) }
        self.restore_to(&id, &name, window, cx);
    }

    fn restore_to(&mut self, id: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.is_table(id);
        if table { if let Some(ed) = self.editor.clone() { ed.update(cx, |e, cx| e.commit_tables(cx)); } crate::table::flush_all(cx); }
        let doc = match self.store.restore_version(id, name) {
            Ok(d) => d,
            Err(e) => return self.set_history_error(e.to_string(), cx),
        };
        self.put_back(id, doc, crate::settings::tr("已恢复到所选版本", "Restored that version"), window, cx);
    }

    fn put_back(&mut self, id: &str, doc: crate::model::Document, done: &str, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.is_table(id);
        self.exit_preview(cx);
        self.history = None;
        if self.store.save(id, &doc).is_err() {
            self.show_toast_with(crate::design::Toast::new(crate::editor_ui::ToastKind::Error, crate::settings::tr("恢复失败", "Restore failed"))
                .description(crate::settings::tr("当前版本保持原样", "The current version stays as it was")), cx);
            return;
        }
        if table && let Some(p) = self.store.file_path(id) { crate::table::reload(&p, cx); }
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| { if e.table_file { e.reset_tables(); } e.receive_document(&Core::new(doc), cx) });
        }
        self.unsaved = false;
        self.status = crate::app::SaveStatus::Saved;
        self.sync_document(window, cx);
        self.entries.set(self.store.list());
        self.sort();
        self.show_toast_kind(crate::editor_ui::ToastKind::Success, done, cx);
    }

    pub fn version_as_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview_ready() { return }
        let Some((id, name)) = self.history.as_ref().and_then(|h| h.selected.clone().map(|n| (h.id.clone(), n))) else { return };
        if let Some(sid) = storage_id(&name) {
            if self.is_table(&id) { return }
            let Some(mut doc) = self.preview.as_ref().and(self.editor.as_ref()).map(|ed| ed.read(cx).core.doc.clone()) else { return };
            let meta = self.history.as_ref().and_then(|h| h.storage.iter().find(|v| v.id == sid)).map(|v| (v.label.clone(), v.ms));
            let (label, ms) = meta.unwrap_or_default();
            let tag = label.unwrap_or_else(|| match ms { 0 => String::new(), ms => hhmm(ms / 1000) });
            let base = crate::settings::display_title(&doc.title.text);
            let title = if tag.is_empty() { base.to_string() } else { crate::localized_format!("{}（{}）", "{} ({})", base, tag) };
            doc.title = crate::model::RichText::plain(title);
            match self.store.create_from(&doc) {
                Ok(new) => {
                    self.entries.set(self.store.list());
                    self.sort();
                    self.reveal_and_scroll_in_tree(&new, window, cx);
                    self.close_history(cx);
                    self.open(&new, window, cx);
                }
                Err(e) => self.set_history_error(e.to_string(), cx),
            }
            return;
        }
        let meta = self.history.as_ref().and_then(|h| h.versions.iter().find(|v| v.name == name)).map(|v| (v.label.clone(), v.ms));
        if self.is_table(&id) {
            let (label, ms) = meta.unwrap_or_default();
            let tag = label.unwrap_or_else(|| match ms { 0 => String::new(), ms => hhmm(ms / 1000) });
            let base = self.entries.iter().find(|e| e.id == id).map(|e| crate::settings::display_title(&e.title).to_string()).unwrap_or_default();
            let title = if tag.is_empty() { base } else { crate::localized_format!("{}（{}）", "{} ({})", base, tag) };
            match self.store.copy_table_version(&id, &name, &title) {
                Ok(new) => {
                    self.entries.set(self.store.list());
                    self.sort();
                    self.close_history(cx);
                    self.open(&new, window, cx);
                }
                Err(e) => self.set_history_error(e.to_string(), cx),
            }
            return;
        }
        match self.store.version_document(&id, &name) {
            Ok(mut doc) => {
                let (label, ms) = meta.unwrap_or_default();
                let tag = label.unwrap_or_else(|| match ms { 0 => String::new(), ms => hhmm(ms / 1000) });
                let base = crate::settings::display_title(&doc.title.text);
                let title = if tag.is_empty() { base.to_string() } else { crate::localized_format!("{}（{}）", "{} ({})", base, tag) };
                doc.title = crate::model::RichText::plain(title);
                match self.store.create_from(&doc) {
                    Ok(new) => {
                        self.entries.set(self.store.list());
                        self.sort();
                        self.reveal_and_scroll_in_tree(&new, window, cx);
                        self.close_history(cx);
                        self.open(&new, window, cx);
                    }
                    Err(e) => self.set_history_error(e.to_string(), cx),
                }
            }
            Err(e) => self.set_history_error(e.to_string(), cx),
        }
    }

    pub fn start_version_rename(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(label) = self.history.as_ref().and_then(|h| {
            h.versions
                .iter()
                .find(|v| v.name == name)
                .map(|v| v.label.clone().unwrap_or_default())
                .or_else(|| {
                    h.storage
                        .iter()
                        .find(|sv| storage_rename_key(sv, &h.versions).as_deref() == Some(name))
                        .map(|sv| sv.label.clone().unwrap_or_default())
                })
        }) else { return };
        let field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("给这个版本起个名字", "Name this version"), cx);
            f.set_text(&label, cx);
            f.select_all_text(cx);
            f
        });
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        let subs = vec![
            cx.subscribe_in(&field, window, |w, _, ev: &TextFieldEvent, window, cx| match ev {
                TextFieldEvent::Submit => w.finish_version_rename(true, window, cx),
                TextFieldEvent::Cancel => w.finish_version_rename(false, window, cx),
                _ => {}
            }),
            cx.on_blur(&focus, window, |w, window, cx| w.finish_version_rename(true, window, cx)),
        ];
        self.version_rename = Some(VersionRename { name: name.to_string(), field, _subs: subs });
        cx.notify();
    }

    pub(crate) fn finish_version_rename(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.version_rename.take() else { return };
        if !save {
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        let Some(h) = self.history.as_ref() else { return };
        let id = h.id.clone();
        let text = r.field.read(cx).text.clone();
        let label = (!text.trim().is_empty()).then(|| text.trim().to_string());
        if self.store.set_version_label(&id, &r.name, label.as_deref()).is_err() {
            return self.set_history_error(crate::settings::tr("重命名失败", "Could not rename").to_string(), cx);
        }
        if let Some(h) = self.history.as_mut() {
            if let Some(v) = h.versions.iter_mut().find(|v| v.name == r.name) {
                v.label = label.clone();
            }
            let versions_snapshot = h.versions.clone();
            for sv in &mut h.storage {
                if storage_rename_key(sv, &versions_snapshot).as_deref() == Some(r.name.as_str()) {
                    sv.label = label.clone();
                }
            }
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn set_history_error(&mut self, msg: String, cx: &mut Context<Self>) {
        if let Some(h) = self.history.as_mut() { h.error = Some(msg) }
        cx.notify();
    }

    pub(crate) fn render_doc_history_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("history-view")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.render_history_top_bar(cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .children(self.editor.clone())
                            .children(self.editor.is_none().then(|| self.opening_placeholder(cx)).flatten()),
                    ),
            )
            .children(self.render_doc_history_drawer(window, cx))
            .into_any_element()
    }

    fn render_history_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let h = self.history.as_ref();
        let can_restore = self.preview_ready() && h.is_some_and(|h| !self.store.is_locked(&h.id));
        let changes_len = h.filter(|h| h.marks).map_or(0, |h| h.change_blocks.len());
        let change_ix = h.map_or(0, |h| h.change_index);
        let g = geo();
        div()
            .id("history-top-bar")
            .flex_none()
            .h(px(HEADER_H))
            .pl(if self.tabs.corner.get() { px(theme::traffic_lights_w() + 8.) } else { px(12.) })
            .pr(px(16.))
            .border_b_1()
            .border_color(color::border())
            .flex()
            .items_center()
            .gap(px(12.))
            .title_bar()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(
                        Button::ghost("history-back")
                            .sized(ButtonSize::Sm)
                            .icon("arrow-left")
                            .label(crate::settings::tr("返回文档", "Back to document"))
                            .no_drag()
                            .children(crate::devtools::anchor_probe("history-back"))
                            .on_click(cx.listener(|w, _, _, cx| w.close_history(cx))),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(
                        Button::primary("history-restore")
                            .sized(ButtonSize::Sm)
                            .label(crate::settings::tr("还原此历史记录", "Restore this version"))
                            .disabled(!can_restore)
                            .no_drag()
                            .children(crate::devtools::anchor_probe("history-restore"))
                            .when(can_restore, |b| b.on_click(cx.listener(|w, _, window, cx| w.restore_selected(window, cx)))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .when(changes_len > 0, |d| {
                        let cur = (change_ix + 1).min(changes_len);
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(g.text_xs))
                                .text_color(color::muted_foreground())
                                .whitespace_nowrap()
                                .mr(px(2.))
                                .child(crate::localized_format!("编辑记录 {}/{}", "Edit {}/{}", cur, changes_len)),
                        )
                        .child(
                            Button::outline("history-prev-change")
                                .sized(ButtonSize::Xs)
                                .label(crate::settings::tr("上一项", "Previous"))
                                .disabled(change_ix == 0)
                                .no_drag()
                                .children(crate::devtools::anchor_probe("history-prev-change"))
                                .on_click(cx.listener(|w, _, _, cx| w.step_history_change(-1, cx))),
                        )
                        .child(
                            Button::outline("history-next-change")
                                .sized(ButtonSize::Xs)
                                .label(crate::settings::tr("下一项", "Next"))
                                .disabled(change_ix + 1 >= changes_len)
                                .no_drag()
                                .children(crate::devtools::anchor_probe("history-next-change"))
                                .on_click(cx.listener(|w, _, _, cx| w.step_history_change(1, cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(crate) fn render_history(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let h = self.history.as_ref()?;
        if h.folder.is_some() { return self.render_folder_history(window, cx) }
        None
    }

    fn render_doc_history_drawer(&self, _window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let h = self.history.as_ref()?;
        if h.folder.is_some() { return None }
        let selected = h.selected.clone();
        let renaming = self.version_rename.as_ref().map(|r| (r.name.clone(), r.field.clone()));
        let (locals, clouds, storages) = merged(&h.versions, &h.cloud, &h.storage);
        let all = locals.len() + clouds.len() + storages.len();
        let visible_locals: Vec<&Version> = locals.iter().copied().filter(|v| !h.named_only || v.label.is_some()).collect();
        let visible_storages: Vec<&RemoteHistoryVersion> = storages.iter().copied().filter(|v| !h.named_only || v.label.is_some()).collect();
        let mut rows: Vec<AnyElement> = vec![];
        let mut day: Option<(i64, u32, u32)> = None;
        let mut listed: Vec<Row> = visible_locals
            .into_iter()
            .map(Row::Local)
            .chain(clouds.into_iter().filter(|_| !h.named_only).map(Row::Cloud))
            .chain(visible_storages.into_iter().map(Row::Storage))
            .collect();
        listed.sort_by_key(|r| std::cmp::Reverse(r.ms()));
        let round = |r: &Row| match r { Row::Cloud(c) => h.authors.get(&c.commit).and_then(|a| a.1.clone()), _ => None };
        let rounds: Vec<Option<String>> = listed.iter().map(round).collect();
        let run = |i: usize| (i..rounds.len()).take_while(|&j| rounds[j].is_some() && rounds[j] == rounds[i]).count();
        for (i, r) in listed.iter().enumerate() {
            let member = rounds[i].is_some() && i > 0 && rounds[i - 1] == rounds[i];
            if member && !rounds[i].as_ref().is_some_and(|b| h.expanded.contains(b)) { continue }
            let key = day_key(r.ms() / 1000);
            if day != Some(key) {
                day = Some(key);
                rows.push(
                    div().flex_none().h(px(30.)).px(px(14.)).flex().items_end().pb(px(4.))
                        .text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(color::muted_foreground()).child(day_label(r.ms() / 1000)).into_any_element(),
                );
            }
            let v = match r {
                Row::Local(v) => *v,
                Row::Storage(sv) => {
                    let name = r.name();
                    let on = selected.as_deref() == Some(name.as_str());
                    let is_latest = i == 0 && !h.named_only;
                    let group = format!("hrow-{i}");
                    let rename_key = storage_rename_key(sv, &h.versions);
                    let editing = rename_key.as_deref().is_some_and(|rk| renaming.as_ref().is_some_and(|(n, _)| n == rk));
                    let field = rename_key.as_deref().and_then(|rk| renaming.as_ref().filter(|(n, _)| n == rk).map(|(_, f)| f.clone()));
                    let sub = if sv.local_available {
                        crate::localized_format!("{} · 本地已保留", "{} · Kept locally", sv.backend_name)
                    } else {
                        crate::localized_format!("{} · 存储后端", "{} · Storage backend", sv.backend_name)
                    };
                    let row_h = if sv.label.is_some() { 54. } else { 44. };
                    let label = sv.label.clone();
                    rows.push(
                        div().id(("history-row", i)).group(group.clone()).flex_none().mx(px(dmenu::PAD + 4.))
                            .h(px(row_h)).px(px(10.))
                            .flex().flex_row().items_center().gap(px(10.)).rounded(px(crate::design::G.menu_row_r))
                            .when(on, |d| d.bg(color::accent()))
                            .when(!editing && !on, |d| d.hover(|s| s.bg(color::muted())))
                            .when(!editing, |d| d.cursor_default().on_click(cx.listener(move |w: &mut Workspace, _, window, cx| w.preview_version(&name, window, cx))))
                            .when(editing, |d| d.bg(color::muted()))
                            .child(match field {
                                Some(field) => div().flex_1().min_w_0().child(field).into_any_element(),
                                None => div().flex_1().min_w_0().flex().flex_col().justify_center().gap(px(1.))
                                    .child(
                                        div().flex().items_center().gap(px(6.))
                                            .child(div().flex_none().text_size(px(13.)).line_height(px(18.)).text_color(color::foreground())
                                                .when(on, |d| d.font_weight(FontWeight::MEDIUM)).child(hhmm(sv.ms / 1000)))
                                            .when_some(label.clone(), |d, l| d.child(div().min_w_0().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(color::foreground())
                                                .overflow_hidden().whitespace_nowrap().text_ellipsis().child(l)))
                                            .when(is_latest && label.is_none(), |d| d.child(Badge::new(crate::settings::tr("最近更新", "Latest")))),
                                    )
                                    .child(
                                        div().flex().items_center().gap(px(5.)).text_size(px(12.)).line_height(px(16.)).text_color(color::muted_foreground())
                                            .child(crate::design::icon("cloud", 11., color::muted_foreground()))
                                            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(sub)),
                                    )
                                    .into_any_element(),
                            })
                            .when(!editing, |d| d.when_some(rename_key, |d, rk| {
                                d.child(
                                    Button::ghost(("history-rename", i)).sized(ButtonSize::Xs).icon("pen-line")
                                        .invisible().group_hover(group.clone(), |s| s.visible())
                                        .on_click(cx.listener(move |w: &mut Workspace, _, window, cx| w.start_version_rename(&rk, window, cx))),
                                )
                            }))
                            .into_any_element(),
                    );
                    continue;
                }
                Row::Cloud(c) => {
                    let name = r.name();
                    let on = selected.as_deref() == Some(name.as_str());
                    let who = h.authors.get(&c.commit).map(|a| writers_named(&a.0)).unwrap_or_else(|| if c.device_name == fdl_core::store::device().label() { crate::settings::tr("你", "You").to_string() } else { crate::localized_format!("云端 · {}", "Cloud · {}", c.device_name).to_string() });
                    let n = if member { 1 } else { run(i) };
                    let head = rounds[i].clone().filter(|_| n > 1);
                    let open = head.as_ref().is_some_and(|b| h.expanded.contains(b));
                    let text = match &head { Some(_) => crate::localized_format!("{}的一轮 · {} 次保存", "{}’s round · {} saves", spaced(who.split(" · ").next().unwrap_or(&who)), n), None => who };
                    let toggle = head.clone();
                    rows.push(
                        cloud_row(("history-row", i), hhmm(c.time / 1000), text, on, member, head.is_some().then_some(open))
                            .on_click(cx.listener(move |w: &mut Workspace, _, window, cx| {
                                if let (Some(b), Some(h)) = (&toggle, w.history.as_mut()) && !h.expanded.remove(b) { h.expanded.insert(b.clone()); }
                                w.preview_version(&name, window, cx)
                            }))
                            .into_any_element(),
                    );
                    continue;
                }
            };
            let name = v.name.clone();
            let on = selected.as_deref() == Some(name.as_str());
            let is_latest = i == 0 && !h.named_only;
            let group = format!("hrow-{i}");
            let delta = delta_text(&name, &h.delta);
            let label = v.label.clone();
            let editing = renaming.as_ref().is_some_and(|(n, _)| n == &name);
            let field = renaming.as_ref().filter(|(n, _)| n == &name).map(|(_, f)| f.clone());
            let click_name = name.clone();
            let row_h = if label.is_some() { 54. } else { 44. };
            rows.push(
                div().id(("history-row", i)).group(group.clone()).flex_none().mx(px(dmenu::PAD + 4.))
                    .h(px(row_h)).px(px(10.))
                    .flex().flex_row().items_center().gap(px(10.)).rounded(px(crate::design::G.menu_row_r))
                    .when(on, |d| d.bg(color::accent()))
                    .when(!editing && !on, |d| d.hover(|s| s.bg(color::muted())))
                    .when(!editing, |d| d.cursor_default().on_click(cx.listener(move |w: &mut Workspace, _, window, cx| w.preview_version(&click_name, window, cx))))
                    .when(editing, |d| d.bg(color::muted()))
                    .child(match field {
                        Some(field) => div().flex_1().min_w_0().child(field).into_any_element(),
                        None => div().flex_1().min_w_0().flex().flex_col().justify_center().gap(px(1.))
                            .child(
                                div().flex().items_center().gap(px(6.))
                                    .child(div().flex_none().text_size(px(13.)).line_height(px(18.)).text_color(color::foreground())
                                        .when(on, |d| d.font_weight(FontWeight::MEDIUM)).child(hhmm(v.ms / 1000)))
                                    .when_some(label.clone(), |d, l| d.child(div().min_w_0().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(color::foreground())
                                        .overflow_hidden().whitespace_nowrap().text_ellipsis().child(l)))
                                    .when(is_latest && label.is_none(), |d| d.child(Badge::new(crate::settings::tr("最近更新", "Latest")))),
                            )
                            .child(div().text_size(px(12.)).line_height(px(16.)).text_color(color::muted_foreground())
                                .overflow_hidden().whitespace_nowrap().text_ellipsis().child(crate::localized_format!("你 · {}", "You · {}", delta)))
                            .into_any_element(),
                    })
                    .when(!editing, |d| d.child(
                        Button::ghost(("history-rename", i)).sized(ButtonSize::Xs).icon("pen-line")
                            .invisible().group_hover(group.clone(), |s| s.visible())
                            .on_click(cx.listener(move |w: &mut Workspace, _, window, cx| w.start_version_rename(&name, window, cx))),
                    ))
                    .into_any_element(),
            );
        }
        let count = locals.iter().filter(|v| v.label.is_some()).count() + storages.iter().filter(|v| v.label.is_some()).count();
        let has_sel = selected.is_some();
        let has_marks = selected_has_marks(h);
        let marks_on = h.marks && has_marks;
        let tab = |id: &'static str, text: String, on: bool| Segment::new(id, text).selected(on);
        let cloud_sel = selected.as_deref().is_some_and(|s| cloud_commit(s).is_some());
        let storage_sel = selected.as_deref().is_some_and(|s| storage_id(s).is_some());
        let can_copy_sel = self.preview_ready() && !cloud_sel && !(storage_sel && self.is_table(&h.id));
        let round_sel = cloud_sel && selected.as_deref().and_then(cloud_commit).and_then(|commit| h.cloud.iter().find(|c| c.commit == commit))
            .and_then(|c| h.authors.get(&c.commit)).is_some_and(|a| a.1.is_some());
        let g = geo();
        let header = div()
            .flex_none()
            .h(px(HEADER_H))
            .pl(px(16.))
            .pr(px(crate::ui::header_right_inset().max(14.)))
            .border_b_1()
            .border_color(color::border())
            .flex()
            .items_center()
            .title_bar()
            .child(div().flex_1().text_size(px(15.)).line_height(px(22.)).font_weight(FontWeight::SEMIBOLD).text_color(color::foreground()).child(crate::settings::tr("历史记录", "Version history")));
        let controls = div()
            .flex_none()
            .px(px(12.))
            .pt(px(10.))
            .pb(px(6.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(Segmented::new().named("history-tabs")
                .child(tab("history-all", crate::localized_format!("全部 {}", "All {}", all), !h.named_only)
                    .on_click(cx.listener(|w, _, _, cx| if w.history.as_ref().is_some_and(|h| h.named_only) { w.toggle_history_named(cx) })))
                .child(tab("history-named", crate::localized_format!("已命名 {}", "Named {}", count), h.named_only)
                    .on_click(cx.listener(|w, _, _, cx| if w.history.as_ref().is_some_and(|h| !h.named_only) { w.toggle_history_named(cx) }))))
            .when(cloud_sel || self.store.keeps_history() || has_sel, |d| {
                d.child(
                    div().flex().flex_wrap().items_center().gap(px(6.))
                        .when(cloud_sel && round_sel, |d| d.child(
                            Button::outline("history-undo-round").sized(ButtonSize::Xs).disabled(h.past.is_none()).label(crate::settings::tr("撤回这一轮", "Undo this round"))
                                .on_click(cx.listener(|w, _, window, cx| w.undo_cloud(true, false, window, cx))),
                        ))
                        .when(cloud_sel, |d| d.child(
                            Button::outline("history-undo-change").sized(ButtonSize::Xs).disabled(h.past.is_none()).label(crate::settings::tr("撤回这次改动", "Undo this change"))
                                .on_click(cx.listener(|w, _, window, cx| w.undo_cloud(false, false, window, cx))),
                        ))
                        .when(!cloud_sel && self.store.keeps_history(), |d| d.child(
                            Button::outline("history-snapshot").sized(ButtonSize::Xs).label(crate::settings::tr("保存当前版本", "Save a version"))
                                .on_click(cx.listener(|w, _, window, cx| w.save_version_now(window, cx))),
                        ))
                        .when(can_copy_sel, |d| d.child(
                            Button::ghost("history-copy").sized(ButtonSize::Xs).label(crate::settings::tr("另存副本", "Save as copy"))
                                .on_click(cx.listener(|w, _, window, cx| w.version_as_copy(window, cx))),
                        )),
                )
            });
        let empty = |title: &'static str, hint: &'static str| div().flex_1().flex().flex_col().items_center().justify_center().gap(px(6.)).px(px(28.)).pb(px(40.))
            .child(crate::ui::icon("restore", 28., color::muted_foreground()))
            .child(div().mt(px(4.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(color::foreground()).child(title))
            .child(div().text_size(px(12.)).line_height(px(18.)).text_color(color::muted_foreground()).text_center().child(hint));
        let list = if listed.is_empty() {
            if h.storage_loading {
                div().flex_1().flex().flex_col().items_center().justify_center().gap(px(8.)).px(px(28.)).pb(px(40.))
                    .child(crate::design::Spinner::new(16.).id("history-storage-loading-spin"))
                    .child(div().text_size(px(12.)).line_height(px(18.)).text_color(color::muted_foreground()).text_center()
                        .child(crate::settings::tr("正在读取存储后端历史版本…", "Loading storage backend history…")))
            } else if h.versions.is_empty() && h.storage.is_empty() {
                empty(crate::settings::tr("还没有历史版本", "No versions yet"), crate::settings::tr("编辑时会自动保存历史记录，默认永久保留；保存时长可在 设置 › 编辑 里调整。", "Versions are saved automatically as you edit and kept forever by default. Adjust retention in Settings › Editing."))
            } else {
                empty(crate::settings::tr("还没有命名版本", "Nothing named yet"), crate::settings::tr("把鼠标移到某一版上，点铅笔给它起个名字。", "Hover a version and click the pencil to name it."))
            }.into_any_element()
        } else {
            crate::design::scroll::make_room(div().id("history-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&h.list_scroll).flex().flex_col().pb(px(8.)), "history-list", dmenu::PAD).children(rows).child(crate::design::scroll::bar_corners("history-list", &h.list_scroll, 0., crate::design::scroll::WINDOW_R)).into_any_element()
        };
        let footer = div()
            .id("history-marks")
            .flex_none()
            .h(px(46.))
            .px(px(16.))
            .border_t_1()
            .border_color(color::border())
            .flex()
            .items_center()
            .justify_between()
            .when(has_marks, |d| {
                d.cursor_control()
                    .on_click(cx.listener(|w, _, window, cx| w.toggle_history_marks(window, cx)))
            })
            .children(crate::devtools::anchor_probe("history-marks"))
            .child(
                div()
                    .text_size(px(g.text))
                    .text_color(if has_marks { color::foreground() } else { color::disabled() })
                    .child(crate::settings::tr("显示更改", "Show changes")),
            )
            .child(Switch::new(marks_on).keyed("history-marks-switch").disabled(!has_marks));
        Some(
            div()
                .id("history-drawer")
                .flex_none()
                .w(px(DRAWER_W))
                .h_full()
                .border_l_1()
                .border_color(color::border())
                .bg(Theme::note_surface())
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(header)
                .child(controls)
                .children(h.storage_preview_loading.then(|| {
                    div().flex_none().mx(px(12.)).mb(px(6.)).flex().items_center().gap(px(6.))
                        .text_size(px(12.)).line_height(px(18.)).text_color(color::muted_foreground())
                        .child(crate::design::Spinner::new(12.).id("history-storage-preview-spin"))
                        .child(crate::settings::tr("正在加载所选版本…", "Loading selected version…"))
                        .into_any_element()
                }))
                .children(h.storage_offline.clone().map(|msg| {
                    div().flex_none().mx(px(12.)).mb(px(6.))
                        .child(crate::design::Notice::new(msg).plain())
                        .into_any_element()
                }))
                .children(h.error.clone().map(|e| div().flex_none().mx(px(12.)).mb(px(6.)).child(if h.blocked.is_some() {
                    crate::design::Notice::new(crate::settings::tr("之后对这几段的修改会丢掉，历史里还能找回", "Later edits to these blocks are dropped; they stay in the history")).title(e).plain()
                        .action(Button::outline("history-undo-anyway").sized(ButtonSize::Tool).label(crate::settings::tr("仍然撤回", "Undo anyway"))
                            .on_click(cx.listener(|w, _, window, cx| w.undo_anyway(window, cx))))
                        .into_any_element()
                } else {
                    div().text_size(px(12.)).line_height(px(18.)).text_color(color::destructive()).child(e).into_any_element()
                })))
                .child(list)
                .child(footer)
                .into_any_element(),
        )
    }
}

fn selected_has_marks(h: &HistoryView) -> bool {
    let Some(sel) = h.selected.as_deref() else { return false };
    if let Some(commit) = cloud_commit(sel) {
        h.cloud.iter().position(|c| c.commit == commit).is_some_and(|i| i + 1 < h.cloud.len())
    } else if let Some(sid) = storage_id(sel) {
        h.storage.iter().position(|v| v.id == sid).is_some_and(|i| i + 1 < h.storage.len())
    } else {
        h.versions.iter().position(|v| v.name == sel).is_some_and(|i| i + 1 < h.versions.len())
    }
}

pub(crate) fn cloud_row(id: impl Into<ElementId>, time: String, text: String, on: bool, member: bool, chevron: Option<bool>) -> Stateful<Div> {
    div().id(id).flex_none().mx(px(dmenu::PAD)).h(px(36.)).px(px(8.)).when(member, |d| d.pl(px(24.)))
        .flex().flex_row().items_center().gap(px(10.)).rounded(px(crate::design::G.menu_row_r))
        .when(on, |d| d.bg(crate::design::color::accent()))
        .when(!on, |d| d.hover(|s| s.bg(Theme::fill_hover())))
        .cursor_default()
        .child(div().flex_none().w(px(40.)).text_size(px(13.)).text_color(crate::design::color::foreground()).when(on, |d| d.font_weight(FontWeight::MEDIUM)).child(time))
        .child(div().flex_1().min_w_0().flex().items_center().gap(px(6.)).text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption())
            .child(crate::design::icon("cloud", 12., Theme::text_caption()))
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text)))
        .when_some(chevron, |d, open| d.child(crate::design::icon(if open { "chevron-down" } else { "chevron-right" }, 12., Theme::text_caption())))
}

pub(crate) fn change_row(id: impl Into<ElementId>, time: String, who: String, what: String, on: bool) -> Stateful<Div> {
    div().id(id).flex_none().mx(px(dmenu::PAD)).h(px(48.)).px(px(8.))
        .flex().flex_row().items_center().gap(px(10.)).rounded(px(crate::design::G.menu_row_r))
        .when(on, |d| d.bg(crate::design::color::accent()))
        .when(!on, |d| d.hover(|s| s.bg(Theme::fill_hover())))
        .cursor_default()
        .child(div().flex_none().w(px(40.)).text_size(px(13.)).text_color(crate::design::color::foreground()).when(on, |d| d.font_weight(FontWeight::MEDIUM)).child(time))
        .child(div().flex_1().min_w_0().flex().flex_col().justify_center()
            .child(div().text_size(px(13.)).line_height(px(20.)).text_color(Theme::text()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(who))
            .child(div().text_size(px(12.)).line_height(px(18.)).text_color(Theme::text_caption()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(what)))
}

pub(crate) fn change_file_row(id: impl Into<ElementId>, path: &str) -> Stateful<Div> {
    div().id(id).flex_none().mx(px(dmenu::PAD)).h(px(30.)).pl(px(58.)).pr(px(8.))
        .flex().items_center().gap(px(6.)).rounded(px(crate::design::G.menu_row_r)).hover(|s| s.bg(Theme::fill_hover())).cursor_default()
        .child(crate::design::icon("file-text", 12., Theme::text_caption()))
        .child(div().min_w_0().text_size(px(12.)).text_color(Theme::text_caption()).overflow_hidden().whitespace_nowrap().text_ellipsis().child(path.trim_end_matches(".xml").to_string()))
}

impl Workspace {
    fn read_cloud_versions(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_global::<crate::cloud::Cloud>() { return }
        let Some(key) = self.store.top_of(id) else { return };
        if crate::cloud::Cloud::folder(&key, cx).is_none() { return }
        let (Some(file), Some(dir)) = (self.store.file_path(id), self.store.top_keys_dirs().into_iter().find(|(k, _)| *k == key).map(|(_, d)| d)) else { return };
        let Some(rel) = file.strip_prefix(&dir).ok().map(|r| r.to_string_lossy().replace('\\', "/")) else { return };
        if let Some(h) = self.history.as_mut() { h.cloud_from = Some((key.clone(), rel.clone())); }
        let task = crate::cloud::Cloud::history(&key, &rel, cx);
        let want = id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let r = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                let Some(h) = w.history.as_mut().filter(|h| h.id == want) else { return };
                match r {
                    Ok(list) => h.cloud = list.into_iter().filter(|v| v.sha.is_some()).collect(),
                    Err(e) => h.error = Some(crate::localized_format!("读不到云端版本：{}", "Couldn’t read the cloud versions: {}", e)),
                }
                let merged_away = h.selected.as_deref().filter(|s| cloud_commit(s).is_none())
                    .and_then(|s| h.versions.iter().find(|v| v.name == s && v.label.is_none()))
                    .and_then(|v| h.cloud.iter().find(|c| same_save(v, c)));
                let shown = h.pending.take().and_then(|c| h.cloud.iter().find(|v| v.commit == c)).or(merged_away).map(|v| v.commit.clone());
                if let Some(commit) = shown { w.preview_cloud(commit, window, cx) }
                cx.notify();
            });
        }).detach();
        self.read_past(id, &key, dir, rel, window, cx);
    }

    fn read_past(&mut self, id: &str, key: &str, root: std::path::PathBuf, rel: String, window: &mut Window, cx: &mut Context<Self>) {
        let task = crate::cloud::Cloud::folder_history(key, root, cx);
        let want = id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(past) = task.await else { return };
            let _ = this.update(cx, |w, cx| {
                let Some(h) = w.history.as_mut().filter(|h| h.id == want) else { return };
                use fdl_core::history_ops as ops;
                h.authors = past.commits.iter().map(|c| {
                    let round = ops::batches(c).into_iter().find(|b| b.2.iter().any(|p| p == &rel || ops::under(&rel, p))).map(|b| b.1);
                    (c.id.clone(), (here(c, ops::who_of(c, &rel)), round))
                }).collect();
                h.past = Some(std::sync::Arc::new(past));
                cx.notify();
            });
        }).detach();
    }

    pub fn open_history_at(&mut self, id: &str, commit: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_history(id, window, cx);
        if let Some(h) = self.history.as_mut() { h.pending = Some(commit.to_string()) }
    }

    fn preview_cloud(&mut self, commit: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, rel)) = self.history.as_ref().and_then(|h| h.cloud_from.clone()) else { return };
        let name = format!("{CLOUD}{commit}");
        let Some((doc_id, seq, sha, older)) = self.history.as_mut().and_then(|h| {
            h.selected = Some(name.clone()); h.error = None; h.blocked = None; h.storage_preview_loading = false; h.storage_preview_bytes = None;
            h.preview_seq = h.preview_seq.wrapping_add(1);
            let i = h.cloud.iter().position(|c| c.commit == commit)?;
            Some((h.id.clone(), h.preview_seq, h.cloud[i].sha.clone()?, h.cloud.get(i + 1).and_then(|c| c.sha.clone()).filter(|_| h.marks)))
        }) else { return };
        let task = crate::cloud::Cloud::version(&key, &sha, cx);
        let before = older.map(|o| crate::cloud::Cloud::version(&key, &o, cx));
        cx.spawn_in(window, async move |this, cx| {
            let r = task.await;
            let older = match before { Some(t) => t.await.ok(), None => None };
            let _ = this.update(cx, |w, cx| {
                if w.history.as_ref().is_none_or(|h| h.id != doc_id || h.preview_seq != seq || h.selected.as_deref() != Some(name.as_str())) { return }
                let kind = fdl_core::merge_file::Kind::of_name(&rel);
                let doc = r.ok().and_then(|b| fdl_core::merge_file::parse_doc(&b, kind));
                let Some(doc) = doc else { return w.set_history_error(crate::settings::tr("这个版本打不开", "This version can’t be opened").to_string(), cx) };
                let changes: Vec<(BlockId, Change)> = older.and_then(|b| fdl_core::merge_file::parse_doc(&b, kind))
                    .map(|o| fdl_core::changes::block_changes(&o, &doc)).unwrap_or_default();
                let change_blocks: Vec<BlockId> = changes.iter().map(|(id, _)| *id).collect();
                let first_change = change_blocks.first().copied();
                let marks: HashMap<BlockId, Change> = changes.into_iter().collect();
                if w.preview.is_none() && let Some(ed) = &w.editor {
                    let e = ed.read(cx);
                    w.preview = Some(Preview { core: e.core.clone(), reading: e.read_only, name: name.clone() });
                }
                if let Some(ed) = &w.editor {
                    ed.update(cx, |e, cx| {
                        e.receive_document(&Core::new(doc), cx);
                        e.set_read_only(true, cx);
                        e.set_preview(true, cx);
                        e.diff_marks = (!marks.is_empty()).then_some(marks);
                        e.diff_focus = first_change;
                        match first_change {
                            Some(b) => e.scroll_to_block(b, cx),
                            None => {
                                e.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
                                cx.notify();
                            }
                        }
                    });
                }
                if let Some(p) = w.preview.as_mut() { p.name = name.clone() }
                if let Some(h) = w.history.as_mut() {
                    h.change_blocks = change_blocks;
                    h.change_index = 0;
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn read_storage_versions(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::cloud::ui::storage::prefer_remote_history(cx)
            || !crate::cloud::ui::storage::has_enabled_storage_backends(cx)
        {
            return;
        }
        if (self.store.is_encrypted(id) || self.store.enclosing_vault(id).is_some()) && !self.store.is_unlocked(id) {
            return;
        }
        let key = self.store.top_of(id);
        let (space_name, dir) = if let Some(k) = key.as_deref()
            && let Some((_, name, path, _)) = self.store.top_folders().into_iter().find(|(tk, _, _, err)| tk == k && err.is_none())
        {
            (name, path)
        } else if let Some((_, name, path)) = self.store.primary_top() {
            (name, path)
        } else {
            return;
        };
        let Some(file) = self.store.file_path(id) else { return };
        let Some(rel) = file.strip_prefix(&dir).ok().map(|r| r.to_string_lossy().replace('\\', "/")) else { return };
        if let Some(h) = self.history.as_mut() {
            h.storage_from = Some((key.clone(), space_name.clone(), dir.clone(), rel.clone()));
            h.storage_offline = None;
            h.storage_loading = true;
        }
        let task = crate::cloud::ui::storage::load_storage_history(key, space_name, dir, id.to_string(), rel, cx);
        let want = id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let r = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                let Some(h) = w.history.as_mut().filter(|h| h.id == want) else { return };
                h.storage_loading = false;
                match r {
                    Ok(mut list) => {
                        for sv in &mut list {
                            if sv.label.is_none()
                                && let Some(lv) = h.versions.iter().find(|v| v.label.is_some() && same_storage_version(v, sv))
                            {
                                sv.label = lv.label.clone();
                            }
                        }
                        h.storage = list;
                        h.storage_offline = None;
                        let promoted = h
                            .selected
                            .as_deref()
                            .filter(|s| cloud_commit(s).is_none() && storage_id(s).is_none())
                            .and_then(|s| h.versions.iter().find(|v| v.name == s))
                            .and_then(|v| h.storage.iter().find(|sv| same_storage_version(v, sv)))
                            .or_else(|| if h.selected.is_none() { h.storage.first() } else { None })
                            .map(|sv| sv.id.clone());
                        if let Some(sid) = promoted {
                            w.preview_storage(sid, window, cx);
                        }
                    }
                    Err(_) => {
                        h.storage_offline = Some(
                            crate::settings::tr(
                                "无法连接存储后端，已显示本地保留的历史版本",
                                "Storage backend unreachable — showing locally kept versions",
                            )
                            .to_string(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview_storage(&mut self, sid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((space_id, space_name, dir, rel)) = self.history.as_ref().and_then(|h| h.storage_from.clone()) else { return };
        let name = format!("{STORAGE}{sid}");
        let Some((doc_id, seq, version, older)) = self.history.as_mut().and_then(|h| {
            h.selected = Some(name.clone());
            h.error = None;
            h.blocked = None;
            h.storage_preview_bytes = None;
            h.storage_preview_loading = true;
            h.preview_seq = h.preview_seq.wrapping_add(1);
            let i = h.storage.iter().position(|v| v.id == sid)?;
            Some((h.id.clone(), h.preview_seq, h.storage[i].clone(), h.storage.get(i + 1).cloned().filter(|_| h.marks)))
        }) else { return };
        let is_table = self.is_table(&doc_id);
        let task = crate::cloud::ui::storage::fetch_storage_history_bytes(
            space_id.clone(),
            space_name.clone(),
            dir.clone(),
            version,
            cx,
        );
        let before = (!is_table)
            .then_some(older)
            .flatten()
            .map(|o| crate::cloud::ui::storage::fetch_storage_history_bytes(space_id, space_name, dir, o, cx));
        cx.spawn_in(window, async move |this, cx| {
            let r = task.await;
            let older = match before { Some(t) => t.await.ok(), None => None };
            let _ = this.update(cx, |w, cx| {
                if w.history.as_ref().is_none_or(|h| h.id != doc_id || h.preview_seq != seq || h.selected.as_deref() != Some(name.as_str())) { return }
                if let Some(h) = w.history.as_mut() {
                    h.storage_preview_loading = false;
                }
                let bytes = match r {
                    Ok(b) => b,
                    Err(e) => {
                        return w.set_history_error(
                            crate::localized_format!("无法读取存储后端版本：{}", "Couldn’t load storage backend version: {}", e),
                            cx,
                        );
                    }
                };
                if fdl_core::doc_crypto::is_encrypted_bytes(&bytes) {
                    return w.set_history_error(
                        crate::settings::tr("此历史版本为加密密文，无法以明文查看", "This version is encrypted and cannot be previewed in plain text").to_string(),
                        cx,
                    );
                }
                let (doc, changes) = if is_table {
                    let preview_dir = std::env::temp_dir().join("oh-my-notes-storage-preview");
                    let _ = std::fs::create_dir_all(&preview_dir);
                    if let Ok(rd) = std::fs::read_dir(&preview_dir) {
                        let day = std::time::Duration::from_secs(86_400);
                        for f in rd.flatten() {
                            if f.metadata().ok().and_then(|m| m.modified().ok()).and_then(|m| m.elapsed().ok()).is_some_and(|e| e > day) {
                                let _ = std::fs::remove_file(f.path());
                            }
                        }
                    }
                    use sha2::Digest as _;
                    let digest = sha2::Sha256::digest(&bytes);
                    let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
                    let preview_path = preview_dir.join(format!("{hash}.sqlite"));
                    if !preview_path.is_file() && fdl_core::remote::write_atomic(&preview_path, &bytes).is_err() {
                        return w.set_history_error(crate::settings::tr("这个版本打不开", "This version can’t be opened").to_string(), cx);
                    }
                    let title = w
                        .entries
                        .iter()
                        .find(|e| e.id == doc_id)
                        .map(|e| e.title.clone())
                        .unwrap_or_default();
                    let doc = fdl_core::table::file_doc(&title, &preview_path.to_string_lossy());
                    (doc, Vec::new())
                } else {
                    let kind = fdl_core::merge_file::Kind::of_name(&rel);
                    let Some(doc) = fdl_core::merge_file::parse_doc(&bytes, kind) else {
                        return w.set_history_error(crate::settings::tr("这个版本打不开", "This version can’t be opened").to_string(), cx);
                    };
                    let changes: Vec<(BlockId, Change)> = older
                        .filter(|b| !fdl_core::doc_crypto::is_encrypted_bytes(b))
                        .and_then(|b| fdl_core::merge_file::parse_doc(&b, kind))
                        .map(|o| fdl_core::changes::block_changes(&o, &doc))
                        .unwrap_or_default();
                    (doc, changes)
                };
                let change_blocks: Vec<BlockId> = changes.iter().map(|(id, _)| *id).collect();
                let first_change = change_blocks.first().copied();
                let marks: HashMap<BlockId, Change> = changes.into_iter().collect();
                if w.preview.is_none() && let Some(ed) = &w.editor {
                    let e = ed.read(cx);
                    w.preview = Some(Preview { core: e.core.clone(), reading: e.read_only, name: name.clone() });
                }
                if let Some(ed) = &w.editor {
                    ed.update(cx, |e, cx| {
                        if e.table_file { e.reset_tables(); }
                        e.receive_document(&Core::new(doc), cx);
                        e.set_read_only(true, cx);
                        e.set_preview(true, cx);
                        e.diff_marks = (!marks.is_empty()).then_some(marks);
                        e.diff_focus = first_change;
                        match first_change {
                            Some(b) => e.scroll_to_block(b, cx),
                            None => {
                                e.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
                                cx.notify();
                            }
                        }
                    });
                }
                if let Some(p) = w.preview.as_mut() { p.name = name.clone() }
                if let Some(h) = w.history.as_mut() {
                    h.change_blocks = change_blocks;
                    h.change_index = 0;
                    h.storage_preview_bytes = is_table.then_some(bytes);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn restore_storage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview_ready() { return }
        let Some(id) = self.history.as_ref().map(|h| h.id.clone()) else { return };
        if self.store.is_locked(&id) {
            return self.set_history_error(crate::settings::tr("文档已锁定，请先解锁后再还原", "Document is locked; unlock it before restoring").to_string(), cx);
        }
        if self.is_table(&id) {
            let Some(path) = self.store.file_path(&id) else { return };
            if fdl_core::lock::lock_flag(&path) {
                return self.set_history_error(crate::settings::tr("文档已锁定，请先解锁后再还原", "Document is locked; unlock it before restoring").to_string(), cx);
            }
            let Some(bytes) = self.history.as_ref().and_then(|h| h.storage_preview_bytes.clone()) else { return };
            if let Some(ed) = self.editor.clone() {
                ed.update(cx, |e, cx| e.commit_tables(cx));
            }
            crate::table::flush_all(cx);
            let _ = self.store.save_version_now(&id);
            if fdl_core::remote::write_atomic(&path, &bytes).is_err() {
                self.show_toast_with(
                    crate::design::Toast::new(crate::editor_ui::ToastKind::Error, crate::settings::tr("恢复失败", "Restore failed"))
                        .description(crate::settings::tr("当前版本保持原样", "The current version stays as it was")),
                    cx,
                );
                return;
            }
            crate::table::reload(&path, cx);
            let title = self.entries.iter().find(|e| e.id == id).map(|e| e.title.clone()).unwrap_or_default();
            let doc = fdl_core::table::file_doc(&title, &path.to_string_lossy());
            self.exit_preview(cx);
            self.history = None;
            self.mark_history_drawer(false, cx);
            if let Some(ed) = &self.editor {
                ed.update(cx, |e, cx| {
                    if e.table_file { e.reset_tables(); }
                    e.receive_document(&Core::new(doc), cx);
                });
            }
            self.unsaved = false;
            self.status = crate::app::SaveStatus::Saved;
            self.sync_document(window, cx);
            self.entries.set(self.store.list());
            self.sort();
            self.show_toast_kind(crate::editor_ui::ToastKind::Success, crate::settings::tr("已恢复到所选版本", "Restored that version"), cx);
            return;
        }
        self.restore_cloud(window, cx);
    }

    fn restore_cloud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview_ready() { return }
        let Some(doc) = self.preview.as_ref().and(self.editor.as_ref()).map(|ed| ed.read(cx).core.doc.clone()) else { return };
        self.close_history(cx);
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| { e.core.replace_document(doc); e.changed(window, cx); });
        }
        self.show_toast_kind(crate::editor_ui::ToastKind::Success, crate::settings::tr("已恢复到所选版本", "Restored that version"), cx);
    }

    pub fn undo_cloud(&mut self, round: bool, take: bool, window: &mut Window, cx: &mut Context<Self>) {
        use fdl_core::history_ops as ops;
        let Some(h) = self.history.as_ref() else { return };
        let (Some(past), Some((_, rel)), Some(at)) = (h.past.clone(), h.cloud_from.clone(), h.selected.as_deref().and_then(cloud_commit)) else { return };
        let Some(v) = h.cloud.iter().find(|c| c.commit == at) else { return };
        let commit = v.commit.clone();
        let author = h.authors.get(&commit).cloned();
        let undo = match (round, author.as_ref().and_then(|a| a.1.clone())) {
            (true, Some(b)) => ops::Undo::Batch(b),
            (true, None) => return,
            _ => match past.commits.iter().position(|c| c.id == commit) { Some(i) => ops::Undo::Change(i), None => return },
        };
        let want = h.id.clone();
        self.exit_preview(cx);
        self.flush(cx);
        let task = cx.background_executor().spawn({ let rel = rel.clone(); async move { past.revert(&undo, &|p| p == rel, &|_| take) } });
        cx.spawn_in(window, async move |this, cx| {
            let r = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                if w.history.as_ref().map(|h| h.id.as_str()) != Some(want.as_str()) { return }
                let r = match r { Ok(r) => r, Err(e) => return w.set_history_error(e.to_string(), cx) };
                if !r.left.is_empty() {
                    if let Some(h) = w.history.as_mut() { h.blocked = Some((round, commit)); }
                    return w.set_history_error(crate::settings::tr("之后又改过同一段，没能自动撤回", "Edited again since; couldn’t undo it on its own").to_string(), cx);
                }
                let Some((_, bytes)) = r.writes.into_iter().find(|(p, _)| *p == rel) else {
                    return w.show_toast_kind(crate::editor_ui::ToastKind::Info, crate::settings::tr("这一页已经是撤回后的样子", "This page already reads as it did before"), cx);
                };
                let Some(doc) = bytes.and_then(|b| fdl_core::merge_file::parse_doc(&b, fdl_core::merge_file::Kind::of_name(&rel))) else {
                    return w.set_history_error(crate::settings::tr("这一页是那次新建的，撤回会把它删掉；要删请在文档菜单里删", "This page was made then; undoing would delete it — delete it from the page’s menu").to_string(), cx);
                };
                w.close_history(cx);
                if let Some(ed) = w.editor.clone() { ed.update(cx, |e, cx| { e.core.replace_document(doc); e.changed(window, cx); }); }
                let who = author.map(|a| writers_named(&a.0)).unwrap_or_default();
                let msg = if round { crate::localized_format!("已撤回{}的这一轮", "Undid {}’s round", spaced(who.split(" · ").next().unwrap_or(&who))) } else { crate::settings::tr("已撤回这次改动", "Undid this change").to_string() };
                w.show_toast_kind(crate::editor_ui::ToastKind::Success, &msg, cx);
            });
        }).detach();
    }

    pub fn undo_anyway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((round, commit)) = self.history.as_mut().and_then(|h| h.blocked.take()) else { return };
        if let Some(h) = self.history.as_mut() { h.selected = Some(format!("{CLOUD}{commit}")); h.error = None; }
        self.undo_cloud(round, true, window, cx);
    }
}

pub(crate) fn spaced(name: &str) -> String {
    if crate::settings::english() { return name.to_string() }
    let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    format!("{}{name}{}", if latin(name.chars().next()) { " " } else { "" }, if latin(name.chars().last()) { " " } else { "" })
}

pub(crate) fn here(c: &fdl_core::git_export::Commit, who: String) -> String {
    let d = fdl_core::store::device();
    if c.device != d.id && c.device_name != d.label() { return who }
    match who.rsplit_once(" · ") { Some((ws, _)) => ws.to_string(), None => "你".into() }
}

pub(crate) fn writers_named(who: &str) -> String {
    let word = |w: &str| match w {
        "你" => crate::settings::tr("你", "You").to_string(),
        "命令行" => crate::settings::tr("命令行", "Command line").to_string(),
        "同步" => crate::settings::tr("同步", "Sync").to_string(),
        "另一个程序" | "其他程序" => crate::settings::tr("其他程序", "Another app").to_string(),
        w => w.to_string(),
    };
    match who.split_once(" · ") {
        Some((ws, device)) => format!("{} · {device}", ws.split('、').map(word).collect::<Vec<_>>().join(crate::settings::tr("、", ", "))),
        None => who.split('、').map(word).collect::<Vec<_>>().join(crate::settings::tr("、", ", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::{HistoryView, selected_has_marks};
    use fdl_core::versions::Version;
    use gpui::ScrollHandle;
    use std::collections::{HashMap, HashSet};

    #[test]
    fn selected_has_marks_requires_older_version() {
        let mut h = HistoryView {
            id: "doc".into(),
            versions: vec![
                Version { name: "v2".into(), ms: 2000, size: 20, label: None },
                Version { name: "v1".into(), ms: 1000, size: 10, label: None },
            ],
            selected: Some("v2".into()),
            marks: true,
            change_blocks: vec![],
            change_index: 0,
            named_only: false,
            delta: HashMap::new(),
            error: None,
            list_scroll: ScrollHandle::new(),
            cloud: vec![],
            cloud_from: None,
            storage: vec![],
            storage_from: None,
            storage_offline: None,
            storage_preview_bytes: None,
            storage_loading: false,
            storage_preview_loading: false,
            preview_seq: 0,
            past: None,
            authors: HashMap::new(),
            expanded: HashSet::new(),
            blocked: None,
            folder: None,
            pending: None,
        };
        assert!(selected_has_marks(&h));
        h.selected = Some("v1".into());
        assert!(!selected_has_marks(&h));
        h.selected = None;
        assert!(!selected_has_marks(&h));
    }

    #[test]
    fn storage_history_merge_prioritizes_remote_keeps_offline_locals_and_tracks_marks() {
        use super::{STORAGE, merged, selection_ready};
        use fdl_core::remote::storage_sync::{RemoteHistorySource, RemoteHistoryVersion};

        let local_versions = vec![
            Version { name: "3000-localonly.xml".into(), ms: 3000, size: 30, label: None },
            Version { name: "2000-commit2.xml".into(), ms: 2000, size: 20, label: Some("Draft".into()) },
            Version { name: "1000-commit1.xml".into(), ms: 1000, size: 10, label: None },
        ];
        let storage_versions = vec![
            RemoteHistoryVersion {
                id: "obj:commit2:sha2".into(),
                ms: 2000,
                size: 20,
                label: Some("Draft".into()),
                backend_id: "bk1".into(),
                backend_name: "R2".into(),
                device_name: "Mac".into(),
                source: RemoteHistorySource::ObjectBlob { commit: "commit2".into(), sha: "sha2".into(), path: "a.xml".into() },
                local_available: true,
            },
            RemoteHistoryVersion {
                id: "obj:commit1:sha1".into(),
                ms: 1000,
                size: 10,
                label: None,
                backend_id: "bk1".into(),
                backend_name: "R2".into(),
                device_name: "Mac".into(),
                source: RemoteHistorySource::ObjectBlob { commit: "commit1".into(), sha: "sha1".into(), path: "a.xml".into() },
                local_available: false,
            },
        ];

        let (locals, _clouds, storages) = merged(&local_versions, &[], &storage_versions);
        assert_eq!(locals.len(), 1);
        assert_eq!(locals[0].name, "3000-localonly.xml");
        assert_eq!(storages.len(), 2);

        let (off_locals, _, off_storages) = merged(&local_versions, &[], &[]);
        assert_eq!(off_locals.len(), 3);
        assert!(off_storages.is_empty());

        let sel_name = format!("{STORAGE}obj:commit2:sha2");
        let mut h = HistoryView {
            id: "doc".into(),
            versions: local_versions,
            selected: Some(sel_name.clone()),
            marks: true,
            change_blocks: vec![],
            change_index: 0,
            named_only: false,
            delta: HashMap::new(),
            error: None,
            list_scroll: ScrollHandle::new(),
            cloud: vec![],
            cloud_from: None,
            storage: storage_versions,
            storage_from: None,
            storage_offline: None,
            storage_preview_bytes: None,
            storage_loading: false,
            storage_preview_loading: true,
            preview_seq: 0,
            past: None,
            authors: HashMap::new(),
            expanded: HashSet::new(),
            blocked: None,
            folder: None,
            pending: None,
        };
        assert!(selected_has_marks(&h));
        assert!(!selection_ready(&h, Some("3000-localonly.xml"), false));
        assert!(!selection_ready(&h, Some(&sel_name), false));
        h.storage_preview_loading = false;
        assert!(!selection_ready(&h, Some("3000-localonly.xml"), false));
        assert!(selection_ready(&h, Some(&sel_name), false));
        assert!(!selection_ready(&h, Some(&sel_name), true));
        h.storage_preview_bytes = Some(vec![1, 2, 3]);
        assert!(selection_ready(&h, Some(&sel_name), true));
        h.error = Some("failed".into());
        assert!(!selection_ready(&h, Some(&sel_name), false));
        h.error = None;
        h.selected = Some(format!("{STORAGE}obj:commit1:sha1"));
        assert!(!selected_has_marks(&h));
    }
}
