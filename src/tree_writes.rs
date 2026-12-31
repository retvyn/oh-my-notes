use crate::{app::Workspace, store::{Entry, FileDelta, Store}, ui::ToastKind};
use gpui::*;
use std::{collections::VecDeque, time::Duration};

#[derive(Clone)]
pub(crate) struct PendingMove { pub id: String, pub parent: Option<String>, pub before: Option<String>, pub history: u64,
    pub joined: bool }

#[derive(Clone)]
pub(crate) struct PendingRename {
    pub id: String,
    pub title: String,
    pub gesture: Option<RenameGesture>,
}

#[derive(Clone)]
pub(crate) struct RenameGesture { pub row: String, pub was: String, pub history: u64 }

#[derive(Clone)]
pub(crate) enum TreeWrite { Move(PendingMove), Rename(PendingRename) }

impl TreeWrite {
    fn id(&self) -> &str { match self { TreeWrite::Move(m) => &m.id, TreeWrite::Rename(r) => &r.id } }
    fn history(&self) -> u64 { match self { TreeWrite::Move(m) => m.history, TreeWrite::Rename(r) => r.gesture.as_ref().map_or(0, |g| g.history) } }
}

type Later = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Default)]
pub(crate) struct TreeWrites {
    pending: VecDeque<TreeWrite>,
    saving: bool,
    epoch: u64,
    after: VecDeque<Later>,
    in_flight: Option<std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>>,
}

struct InFlightGuard(std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut done = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        *done = true;
        self.0.1.notify_all();
    }
}

struct Written { result: anyhow::Result<()>, entries: Option<Vec<Entry>>, changes: Vec<FileDelta>, writer: Store, warnings: Vec<String> }

struct Crossed { result: anyhow::Result<()>, lists: Vec<(String, u64, Store, Vec<Entry>)>, changes: Vec<FileDelta>, warnings: Vec<String> }

fn move_failed(e: &anyhow::Error) -> String { crate::localized_format!("移动失败：{}", "Moving the document failed: {}", crate::settings::diagnostic(&e.to_string())) }
fn rename_failed(e: &anyhow::Error) -> String { crate::localized_format!("重命名失败：{}", "Renaming failed: {}", crate::settings::diagnostic(&e.to_string())) }
fn name_not_followed(e: &anyhow::Error) -> String { crate::localized_format!("按标题重命名文件失败：{}", "Renaming the file after its title failed: {}", crate::settings::diagnostic(&e.to_string())) }

impl Workspace {
    pub(crate) fn tree_writes_pending(&self) -> bool { self.tree_writes.saving || !self.tree_writes.pending.is_empty() }

    pub(crate) fn awaits_tree_write(&self, id: &str) -> bool {
        if self.tree_writes.pending.is_empty() { return false; }
        let moved: Vec<String> = self.tree_writes.pending.iter().map(|w| self.row_of(w.id())).collect();
        let mut at = Some(self.row_of(id));
        while let Some(row) = at {
            if moved.contains(&row) { return true; }
            at = self.entries.iter().find(|e| e.id == row).and_then(|e| e.meta.parent.clone());
        }
        false
    }

    pub(crate) fn after_tree_writes(&mut self, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> bool {
        if !self.tree_writes_pending() { return false; }
        self.tree_writes.after.push_back(Box::new(then));
        true
    }

    fn run_after_tree_writes(&mut self, cx: &mut Context<Self>) {
        if self.tree_writes_pending() || self.tree_writes.after.is_empty() { return; }
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |w, cx| {
                    if w.tree_writes_pending() { return; }
                    if let Some(then) = w.tree_writes.after.pop_front() { then(w, window, cx); }
                    w.run_after_tree_writes(cx);
                    cx.notify();
                });
            });
        }).detach();
    }

    pub(crate) fn queue_tree_write(&mut self, write: TreeWrite, cx: &mut Context<Self>) {
        if let TreeWrite::Rename(PendingRename { id, gesture: None, .. }) = &write {
            let first = usize::from(self.tree_writes.saving);
            let mut i = 0;
            self.tree_writes.pending.retain(|w| { i += 1; i <= first || !matches!(w, TreeWrite::Rename(r) if r.gesture.is_none() && r.id == *id) });
        }
        self.tree_writes.pending.push_back(write);
        self.save_next_tree_write(cx);
        if self.editor.as_ref().is_some_and(|e| e.read(cx).table_file) && self.current.clone().is_some_and(|c| self.awaits_tree_write(&c)) { self.settle_tree_writes(cx); }
    }

    pub(crate) fn rename_ahead(&mut self, row: &str, id: &str, title: &str, cx: &mut Context<Self>) {
        let Some(old) = self.entries.iter().find(|e| e.id == id).cloned() else { return };
        let mut rename = PendingRename { id: id.to_string(), title: title.to_string(), gesture: None };
        self.apply_tree_rename(&rename);
        let new = self.entries.iter().find(|e| e.id == id).cloned();
        if let Some(e) = &new && !e.top.is_empty() {
            let _ = self.store.update_favorite_meta(&e.top, id, e.title.clone(), e.icon.clone());
        }
        let history = self.remember_title(old.clone(), new, crate::settings::tr("重命名", "Rename"));
        rename.gesture = Some(RenameGesture { row: row.to_string(), was: old.title.trim().to_string(), history });
        if self.current.as_deref() == Some(id) && let Some(ed) = &self.editor { ed.update(cx, |e, cx| e.receive_file_title(title, cx)); }
        self.queue_tree_write(TreeWrite::Rename(rename), cx);
        self.sort();
    }

    pub(crate) fn reapply_pending_tree_writes(&mut self) {
        for write in self.tree_writes.pending.clone() {
            match &write { TreeWrite::Move(m) => self.apply_tree_move(m), TreeWrite::Rename(r) => self.apply_tree_rename(r) }
        }
    }

    pub(crate) fn apply_tree_move(&mut self, movement: &PendingMove) {
        if let Some((_, to)) = self.store.crossing(&movement.id, movement.parent.as_deref()) {
            let moved = crate::tree::Tree::new(&self.entries).subtree(&movement.id);
            for e in self.entries.edit().iter_mut().filter(|e| moved.contains(&e.id)) { e.top = to.clone(); }
        }
        let tree = crate::tree::Tree::new(&self.entries);
        let mut siblings: Vec<String> = tree.children(movement.parent.as_deref()).iter()
            .filter(|e| e.id != movement.id).map(|e| e.id.clone()).collect();
        let pos = movement.before.as_ref().and_then(|id| siblings.iter().position(|key| key == id)).unwrap_or(siblings.len());
        siblings.insert(pos, movement.id.clone());
        for e in self.entries.edit().iter_mut() {
            if e.id == movement.id { e.meta.parent = movement.parent.clone(); }
            if let Some(i) = siblings.iter().position(|id| *id == e.id) {
                if movement.parent.is_none() { e.meta.top_order = Some(i as u64 + 1); }
                else { e.meta.order = i as u64 + 1; e.meta.top_order = None; }
            }
        }
    }

    fn apply_tree_rename(&mut self, r: &PendingRename) {
        if r.gesture.is_none() && self.current.as_deref() == Some(r.id.as_str()) { return; }
        let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == r.id) else { return };
        if e.title != r.title { e.meta.modified = e.meta.modified.max(crate::time::now()); }
        e.title = r.title.clone();
        if e.meta.folder.is_some() { e.meta.folder = Some(r.title.clone()); }
    }

    fn write_tree(store: &mut Store, write: &TreeWrite, parent: Option<&str>, before: Option<&str>) -> anyhow::Result<()> {
        match write {
            TreeWrite::Move(m) => store.move_in_tree(&m.id, parent, before),
            TreeWrite::Rename(r) if r.gesture.is_some() => store.rename(&r.id, &r.title).map(|_| ()),
            TreeWrite::Rename(r) => store.follow_name(&r.id, &r.title),
        }
    }

    fn tree_write_place(&self, write: &TreeWrite) -> anyhow::Result<(Option<String>, Option<String>)> {
        let TreeWrite::Move(m) = write else { return Ok((None, None)) };
        if self.store.crossing(&m.id, m.parent.as_deref()).is_none() { self.store.same_top(&m.id, m.parent.as_deref())?; }
        Ok((self.store.real_parent(m.parent.as_deref()).map(str::to_string), self.store.real_parent(m.before.as_deref()).map(str::to_string)))
    }

    fn save_next_tree_write(&mut self, cx: &mut Context<Self>) {
        if self.tree_writes.saving { return; }
        let Some(write) = self.tree_writes.pending.front().cloned() else { return self.run_after_tree_writes(cx) };
        if let TreeWrite::Move(m) = &write && let Some((from, to)) = self.store.crossing(&m.id, m.parent.as_deref()) { return self.save_cross_write(m.clone(), from, to, cx); }
        let Some((key, n, mut writer)) = self.store.tree_writer_at(write.id()) else { self.tree_writes.pending.pop_front(); return self.save_next_tree_write(cx); };
        self.tree_writes.saving = true;
        let done_signal = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        self.tree_writes.in_flight = Some(done_signal.clone());
        let (epoch, window, place) = (self.tree_writes.epoch, self.window, self.tree_write_place(&write));
        let job = write.clone();
        let task = cx.background_executor().spawn(async move {
            let _guard = InFlightGuard(done_signal);
            #[cfg(feature = "devtools")]
            if let Some(ms) = std::env::var("FDL_TREE_WRITE_DELAY").ok().and_then(|v| v.parse().ok()) { std::thread::sleep(Duration::from_millis(ms)); }
            let journal = writer.track_file_changes();
            let at = |w: &Store| w.file_path(job.id()).or_else(|| w.folder_dir(Some(job.id())));
            let was = at(&writer);
            let result = place.and_then(|(parent, before)| Self::write_tree(&mut writer, &job, parent.as_deref(), before.as_deref()));
            let entries = (result.is_err() || matches!(job, TreeWrite::Rename(_)) || at(&writer) != was).then(|| writer.list());
            let warnings = writer.take_warnings();
            Written { result, entries, changes: journal.take(), writer, warnings }
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |w, cx| {
                    if w.tree_writes.epoch != epoch { return; }
                    w.tree_writes.pending.pop_front();
                    w.tree_writes.saving = false;
                    w.tree_writes.in_flight = None;
                    w.tree_write_done(&key, n, write, done, window, cx);
                    w.save_next_tree_write(cx);
                    cx.notify();
                });
            });
        }).detach();
    }

    fn save_cross_write(&mut self, m: PendingMove, from: String, to: String, cx: &mut Context<Self>) {
        let mut writers = self.store.writers(&[from.clone(), to.clone()]);
        if writers.len() != 2 { self.tree_writes.pending.pop_front(); return self.save_next_tree_write(cx); }
        self.tree_writes.saving = true;
        let done_signal = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        self.tree_writes.in_flight = Some(done_signal.clone());
        let (epoch, window) = (self.tree_writes.epoch, self.window);
        let (parent, before) = (self.store.real_parent(m.parent.as_deref()).map(str::to_string), self.store.real_parent(m.before.as_deref()).map(str::to_string));
        let id = m.id.clone();
        let task = cx.background_executor().spawn(async move {
            let _guard = InFlightGuard(done_signal);
            #[cfg(feature = "devtools")]
            if let Some(ms) = std::env::var("FDL_TREE_WRITE_DELAY").ok().and_then(|v| v.parse().ok()) { std::thread::sleep(Duration::from_millis(ms)); }
            let (mut b, mut a) = (writers.pop().unwrap(), writers.pop().unwrap());
            let journal = b.2.track_file_changes();
            let result = a.2.move_across(&mut b.2, &id, parent.as_deref(), crate::store::Place::Before(before));
            let mut warnings = vec![];
            let lists = [a, b].into_iter().map(|(k, n, mut w, )| { let e = w.list(); warnings.extend(w.take_warnings()); (k, n, w, e) }).collect();
            Crossed { result, lists, changes: journal.take(), warnings }
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = window.update(cx, |_, _, cx| {
                let _ = this.update(cx, |w, cx| {
                    if w.tree_writes.epoch != epoch { return; }
                    w.tree_writes.pending.pop_front();
                    w.tree_writes.saving = false;
                    w.tree_writes.in_flight = None;
                    w.cross_write_done(&m, &from, &to, done, cx);
                    w.save_next_tree_write(cx);
                    cx.notify();
                });
            });
        }).detach();
    }

    fn cross_write_done(&mut self, m: &PendingMove, from: &str, to: &str, done: Crossed, cx: &mut Context<Self>) {
        let Crossed { result, lists, changes, warnings } = done;
        for warning in warnings { crate::logging::write(&warning); }
        for (key, n, writer, entries) in lists { self.entries.set(self.store.adopt_written(&key, n, writer, entries)); }
        self.tops_moved(cx);
        self.store.moved_across();
        match result {
            Ok(()) => {
                let moved = crate::tree::Tree::new(&self.entries).subtree(&m.id);
                self.store.rebind_favorites(from, to, &moved);
                self.cross_tree_history(m.history, from, to, &m.id, changes);
                self.moved_open_document(&m.id, from, to);
                self.show_toast(crate::settings::text("移动成功"), cx);
            }
            Err(e) => {
                self.forget_file_change(m.history);
                self.reapply_pending_tree_writes();
                if !self.handle_lock_error(&e, &m.id, false, cx) && !self.handle_crypto_error(&e, cx) {
                    self.show_toast_kind(ToastKind::Error, &move_failed(&e), cx);
                }
            }
        }
        self.sort();
        self.sync_sub_pages(cx);
    }

    pub(crate) fn moved_open_document(&mut self, id: &str, from: &str, to: &str) {
        let Some(open) = self.current.clone() else { return };
        if !crate::tree::Tree::new(&self.entries).subtree(id).contains(&self.row_of(&open)) { return; }
        self.store.hand_loaded(from, to, &open, self.unsaved);
    }

    fn tree_write_done(&mut self, key: &str, n: u64, write: TreeWrite, done: Written, window: &mut Window, cx: &mut Context<Self>) {
        let Written { result, entries, changes, writer, warnings } = done;
        for warning in warnings { crate::logging::write(&warning); }
        match (&write, result) {
            (TreeWrite::Move(m), Ok(())) => {
                self.tree_move_written(m, changes);
                if let Some(entries) = entries { self.entries.set(self.store.adopt_written(key, n, writer, entries)); self.sort(); self.sync_sub_pages(cx); self.tops_moved(cx); }
                self.show_toast(crate::settings::text("移动成功"), cx);
            }
            (TreeWrite::Move(m), Err(e)) => {
                self.forget_file_change(m.history);
                if let Some(restored) = entries.map(|r| self.store.merge_entries(key, r)) {
                    for entry in self.entries.edit().iter_mut() {
                        if let Some(saved) = restored.iter().find(|e| e.id == entry.id) {
                            entry.meta.parent = saved.meta.parent.clone();
                            entry.meta.order = saved.meta.order;
                            entry.meta.top_order = saved.meta.top_order;
                        }
                    }
                }
                self.reapply_pending_tree_writes();
                self.sync_sub_pages(cx);
                if !self.handle_lock_error(&e, &m.id, false, cx) && !self.handle_crypto_error(&e, cx) {
                    self.show_toast_kind(ToastKind::Error, &move_failed(&e), cx);
                }
            }
            (TreeWrite::Rename(r), result) => {
                if let Some(entries) = entries { self.entries.set(self.store.adopt_written(key, n, writer, entries)); self.tops_moved(cx); }
                let open = self.current.as_deref() == Some(r.id.as_str());
                match (&r.gesture, result) {
                    (Some(g), Ok(())) => {
                        self.confirm_tree_history(g.history, changes);
                        if open { let _ = self.store.accept_file_title(&r.id, &r.title); }
                        if let Some(e) = self.entries.iter().find(|e| e.id == r.id) && !e.top.is_empty() {
                            let _ = self.store.update_favorite_meta(&e.top, &r.id, e.title.clone(), e.icon.clone());
                        }
                    }
                    (Some(g), Err(e)) => {
                        self.forget_file_change(g.history);
                        self.rename_undone(r, g, cx);
                        if let Some(entry) = self.entries.iter().find(|e| e.id == r.id) && !entry.top.is_empty() {
                            let _ = self.store.update_favorite_meta(&entry.top, &r.id, g.was.clone(), entry.icon.clone());
                        }
                        let again = self.tree_writes.pending.iter().any(|w| matches!(w, TreeWrite::Rename(next) if next.id == r.id && next.gesture.is_some()));
                        if !again && self.rename.is_none() && self.entries.iter().any(|e| e.id == g.row) {
                            self.start_rename(&g.row, window, cx);
                            if let Some(field) = self.rename.as_ref().map(|n| n.field.clone()) { field.update(cx, |f, cx| { f.set_text(&r.title, cx); f.select_all_text(cx); }); }
                        }
                        self.show_toast_kind(ToastKind::Error, &rename_failed(&e), cx);
                    }
                    (None, Ok(())) => {}
                    (None, Err(e)) => self.show_toast_kind(ToastKind::Error, &name_not_followed(&e), cx),
                }
                self.sort();
                self.sync_sub_pages(cx);
            }
        }
    }

    fn tree_move_written(&mut self, m: &PendingMove, changes: Vec<FileDelta>) {
        if m.joined { self.join_tree_history(m.history, changes) } else { self.confirm_tree_history(m.history, changes) }
    }

    fn rename_undone(&mut self, r: &PendingRename, g: &RenameGesture, cx: &mut Context<Self>) {
        if self.current.as_deref() == Some(r.id.as_str()) && let Some(ed) = &self.editor { ed.update(cx, |e, cx| e.receive_file_title(&g.was, cx)); }
    }

    pub(crate) fn settle_tree_writes(&mut self, cx: &mut Context<Self>) {
        if !self.tree_writes_pending() { return; }
        let was_saving = self.tree_writes.saving;
        if let Some(sig) = self.tree_writes.in_flight.take() {
            let mut guard = sig.0.lock().unwrap_or_else(|e| e.into_inner());
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while !*guard {
                let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else { break };
                let (next, res) = sig.1.wait_timeout(guard, rem).unwrap_or_else(|e| e.into_inner());
                guard = next;
                if res.timed_out() { break; }
            }
        }
        self.tree_writes.epoch += 1;
        self.tree_writes.saving = false;
        let mut remaining = std::mem::take(&mut self.tree_writes.pending);
        if was_saving {
            remaining.pop_front();
            self.entries.set(self.store.list());
        }
        for write in remaining {
            let journal = self.store.track_file_changes();
            if let TreeWrite::Move(m) = &write && let Some((from, to)) = self.store.crossing(&m.id, m.parent.as_deref()) {
                let moved = crate::tree::Tree::new(&self.entries).subtree(&m.id);
                let (parent, before) = (self.store.real_parent(m.parent.as_deref()).map(str::to_string), self.store.real_parent(m.before.as_deref()).map(str::to_string));
                let mut result = self.store.move_across(&from, &to, &m.id, parent.as_deref(), crate::store::Place::Before(before));
                if result.is_err() { self.store.list(); if self.store.top_of(&m.id).as_deref() == Some(to.as_str()) { result = Ok(()); } }
                let changes = journal.take();
                match result {
                    Ok(()) => {
                        self.store.rebind_favorites(&from, &to, &moved);
                        if !changes.is_empty() { self.cross_tree_history(m.history, &from, &to, &m.id, changes); }
                        self.moved_open_document(&m.id, &from, &to);
                    }
                    Err(e) => { self.forget_file_change(m.history); self.show_toast_kind(ToastKind::Error, &move_failed(&e), cx); }
                }
                continue;
            }
            let result = self.tree_write_place(&write).and_then(|(parent, before)| self.store.with(Some(write.id()), |s| Self::write_tree(s, &write, parent.as_deref(), before.as_deref())));
            let changes = journal.take();
            match (result, &write) {
                (Ok(()), TreeWrite::Move(m)) => if !changes.is_empty() { self.tree_move_written(m, changes); },
                (Ok(()), TreeWrite::Rename(_)) => if !changes.is_empty() { self.confirm_tree_history(write.history(), changes); },
                (Err(e), TreeWrite::Rename(r)) => {
                    self.forget_file_change(write.history());
                    if let Some(g) = &r.gesture { self.rename_undone(r, g, cx); }
                    self.show_toast_kind(ToastKind::Error, &if r.gesture.is_some() { rename_failed(&e) } else { name_not_followed(&e) }, cx);
                }
                (Err(e), TreeWrite::Move(_)) => { self.forget_file_change(write.history()); self.show_toast_kind(ToastKind::Error, &move_failed(&e), cx); }
            }
        }
        self.entries.set(self.store.list());
        self.sort();
        self.sync_sub_pages(cx);
        self.run_after_tree_writes(cx);
        cx.notify();
    }

    pub(crate) async fn tree_writes_landed(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) {
        while this.update(cx, |w, _| w.store.file_task_busy() || w.tree_writes_pending()).unwrap_or(false) {
            cx.background_executor().timer(Duration::from_millis(50)).await;
        }
    }
}
