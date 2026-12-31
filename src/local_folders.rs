use crate::app::{RowMenu, View, Workspace};
use crate::theme::Theme;
use crate::settings::tr;
use crate::ui::ToastKind;
use fdl_core::top_folders::{AddError, RenameError};
use fdl_core::shown::Survey;
use fdl_core::vault::{SwitchMode, VaultError, VaultTarget};
use gpui::{prelude::FluentBuilder, *};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(crate) struct SwitchPrompt {
    pub old_key: Option<String>,
    pub target: VaultTarget,
}

pub(crate) fn vault_error_message(err: &VaultError) -> String {
    match err {
        VaultError::SameDirectory => tr("当前已在使用这个目录", "Already using this directory").to_string(),
        VaultError::NotDirectory => tr("所选路径不是可用的文件夹", "The chosen path is not an available folder").to_string(),
        VaultError::TooBroad => tr("请选择专门存放笔记的子文件夹，不要选择磁盘根目录、主目录、桌面或下载目录", "Choose a dedicated notes subfolder instead of a drive root, home folder, Desktop, or Downloads").to_string(),
        VaultError::SystemFolder => tr("不能使用系统文件夹作为笔记文件夹", "System folders cannot be used as a note folder").to_string(),
        VaultError::NotWritable { denied: true, .. } if cfg!(target_os = "windows") => tr("无法写入该文件夹。可能是 Windows 安全中心的「受控文件夹访问」或权限限制，请选择其他位置或放行 Oh My Notes", "Cannot write to this folder. Check Windows Controlled folder access or permissions, or choose another location").to_string(),
        VaultError::NotWritable { denied: true, .. } => tr("没有这个文件夹的写入权限，请选择其他位置", "No write permission for this folder; choose another location").to_string(),
        VaultError::NotWritable { detail, .. } => crate::localized_format!("目标文件夹不可写入：{}", "Target folder is not writable: {}", crate::settings::diagnostic(detail)),
        VaultError::NewerFormat => tr("这个文档库由更新版本的 Oh My Notes 创建，请升级后再打开", "This library was created by a newer version of Oh My Notes; update before opening it").to_string(),
        VaultError::CorruptFormat(e) => crate::localized_format!("文档库格式文件 format.json 已损坏：{}", "Library format.json is corrupted: {}", crate::settings::diagnostic(e)),
        VaultError::NestedMigration => tr("不能把笔记文件夹迁移到原目录内部或包含原目录的上级目录", "Cannot move a note folder into a subfolder or parent folder of itself").to_string(),
        VaultError::TargetNotEmpty => tr("迁移或复制只能选择空文件夹", "Move or copy requires an empty destination folder").to_string(),
        VaultError::Io(e) => crate::localized_format!("迁移笔记文件夹失败：{}", "Moving note folder failed: {}", crate::settings::diagnostic(e)),
    }
}

pub(crate) fn can_reveal() -> bool { true }

pub(crate) fn show_in_files() -> &'static str {
    if cfg!(target_os = "macos") { tr("在访达中显示", "Show in Finder") } else { tr("在文件资源管理器中显示", "Show in File Explorer") }
}

pub(crate) fn library_failed(at: PathBuf, err: &anyhow::Error) -> crate::app::Confirm {
    let denied = err.chain().any(|e| e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied));
    crate::app::Confirm::LibraryFailed { at, why: crate::settings::diagnostic(&format!("{err:#}")), denied }
}

fn pick(cx: &mut App) -> impl std::future::Future<Output = Option<Vec<PathBuf>>> + use<> {
    let picked = crate::devtools::take_pick();
    let prompt = picked.is_none().then(|| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: Some(tr("添加到侧栏", "Add to Sidebar").into()), extensions: None }));
    async move {
        match prompt {
            Some(p) => p.await.ok().and_then(Result::ok).flatten(),
            None => picked,
        }
    }
}

impl Workspace {
    pub fn open_folder_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        if self.still_loading(cx) { return }
        let paths = pick(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(paths) = paths.await else { return };
            let _ = this.update_in(cx, |w, window, cx| w.add_folders(&paths, window, cx));
        })
        .detach();
    }

    pub(crate) fn pick_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = crate::devtools::take_pick();
        let prompt = picked.is_none().then(|| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(tr("在这里创建文档库", "Create Library Here").into()), extensions: None }));
        let chinese = crate::settings::prefs().lang() == crate::settings::Lang::Zh;
        cx.spawn_in(window, async move |this, cx| {
            let picked = match prompt { Some(p) => p.await.ok().and_then(Result::ok).flatten(), None => picked };
            let Some(dir) = picked.and_then(|d| d.into_iter().next()) else { return };
            let empty = std::fs::read_dir(&dir).map(|mut r| r.next().is_none()).unwrap_or(false);
            let lib = if empty || crate::store::Store::is_library(&dir) || dir.file_name().is_some_and(|n| n == crate::store::DEFAULT_NAME || n == crate::store::LEGACY_DEFAULT_NAME) { dir } else { dir.join(crate::store::DEFAULT_NAME) };
            let at = lib.clone();
            let made = cx.background_spawn(async move { crate::guides::initialize(&at, chinese).and_then(|_| crate::store::Store::remember_dir(at)) }).await;
            let _ = this.update_in(cx, |w, window, cx| match made {
                Ok(()) => w.add_folders(&[lib], window, cx),
                Err(err) => { w.confirm = Some(library_failed(lib, &err)); cx.notify(); }
            });
        })
        .detach();
    }

    pub(crate) fn reveal_data_dir(&mut self, path: &Path, cx: &mut Context<Self>) {
        if crate::devtools::scripted() {
            eprintln!("devtools: reveal {}", path.display());
        } else if can_reveal() {
            cx.reveal_path(path);
        }
    }

    pub(crate) fn pick_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        if self.still_loading(cx) || self.store.file_task_busy() { return }
        if self.store.is_fixed() {
            self.show_toast_kind(ToastKind::Info, tr("当前笔记文件夹由环境变量固定，无法更改", "The note folder is fixed by an environment variable and cannot be changed"), cx);
            return;
        }
        let picked = crate::devtools::take_pick().and_then(|p| p.into_iter().next());
        let docs = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
        let prompt = picked.is_none().then(|| cx.prompt_for_new_path(&docs, Some(crate::store::DEFAULT_NAME)));
        cx.spawn_in(window, async move |this, cx| {
            let chosen = match prompt {
                Some(p) => p.await.ok().and_then(Result::ok).flatten(),
                None => picked,
            };
            let Some(dir) = chosen else { return };
            let created = cx.background_spawn(async move {
                if !dir.exists() { std::fs::create_dir_all(&dir)?; }
                Ok::<PathBuf, std::io::Error>(dir)
            }).await;
            let _ = this.update_in(cx, |w, window, cx| match created {
                Ok(dir) => w.add_folders(&[dir], window, cx),
                Err(err) => w.show_toast_kind(ToastKind::Error, &crate::localized_format!("创建笔记文件夹失败：{}", "Creating note folder failed: {}", crate::settings::diagnostic(&err.to_string())), cx),
            });
        })
        .detach();
    }

    pub(crate) fn set_default_folder(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.still_loading(cx) || self.store.file_task_busy() { return }
        if self.store.is_fixed() {
            self.show_toast_kind(ToastKind::Info, tr("当前笔记文件夹由环境变量固定，无法更改", "The note folder is fixed by an environment variable and cannot be changed"), cx);
            return;
        }
        match self.store.set_default_top(key) {
            Ok(true) => {
                self.entries.set(self.store.list());
                self.trash = self.store.list_trash();
                self.sort();
                self.sync_peers(cx, &self.entries.shared(), Some(&self.trash));
                let msg = crate::localized_format!("已将「{}」设为默认空间", "Set “{}” as default space", self.folder_name(key));
                self.show_toast_kind(ToastKind::Success, &msg, cx);
                cx.notify();
            }
            Ok(false) => {}
            Err(e) => self.show_toast_kind(ToastKind::Error, &crate::settings::diagnostic(&e.to_string()), cx),
        }
    }

    pub(crate) fn retry_missing_folder(&mut self, key: &str, cx: &mut Context<Self>) {
        self.store.retry_folder(key);
        self.entries.set(self.store.list());
        self.trash = self.store.list_trash();
        self.sort();
        self.sync_peers(cx, &self.entries.shared(), Some(&self.trash));
        cx.notify();
    }

    pub(crate) fn pick_relocate_folder(
        &mut self,
        key: Option<String>,
        cx: &mut Context<Self>,
        on_ready: impl FnOnce(&mut Self, SwitchPrompt, &mut Context<Self>) + 'static,
    ) {
        if self.still_loading(cx) || self.store.file_task_busy() { return }
        if self.store.is_fixed() {
            self.show_toast_kind(ToastKind::Info, tr("当前笔记文件夹由环境变量固定，无法更改", "The note folder is fixed by an environment variable and cannot be changed"), cx);
            return;
        }
        let primary = self.store.primary_top();
        let old_key = key.or_else(|| primary.as_ref().map(|p| p.0.clone()));
        let old_path = old_key.as_deref().and_then(|k| self.store.top_path(k)).or_else(|| primary.map(|p| p.2));
        let picked = crate::devtools::take_pick();
        let prompt = picked.is_none().then(|| cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("选择目标文件夹", "Choose Destination Folder").into()),
            extensions: None,
        }));
        cx.spawn(async move |this, cx| {
            let chosen = match prompt { Some(p) => p.await.ok().and_then(Result::ok).flatten(), None => picked };
            let Some(dir) = chosen.and_then(|d| d.into_iter().next()) else { return };
            let cur = old_path.clone();
            let inspected = cx.background_spawn(async move { fdl_core::vault::inspect_target(cur.as_deref(), &dir) }).await;
            let _ = this.update(cx, |w, cx| match inspected {
                Ok(target) => on_ready(w, SwitchPrompt { old_key, target }, cx),
                Err(VaultError::SameDirectory) => w.show_toast_kind(ToastKind::Info, &vault_error_message(&VaultError::SameDirectory), cx),
                Err(err) => w.show_toast_kind(ToastKind::Error, &vault_error_message(&err), cx),
            });
        })
        .detach();
    }

    pub(crate) fn relocate_folder(
        &mut self,
        old_key: Option<String>,
        target: PathBuf,
        mode: SwitchMode,
        cx: &mut Context<Self>,
    ) {
        if self.still_loading(cx) || self.store.file_task_busy() { return }
        if self.store.is_fixed() {
            self.show_toast_kind(ToastKind::Info, tr("当前笔记文件夹由环境变量固定，无法更改", "The note folder is fixed by an environment variable and cannot be changed"), cx);
            return;
        }
        let (retry_key, retry_target) = (old_key.clone(), target.clone());
        if !self.save_before(cx, move |w, _, cx| w.relocate_folder(retry_key, retry_target, mode, cx)) { return }
        if !self.flush_all_unsaved(cx) {
            self.show_toast_kind(ToastKind::Error, tr("还有未保存的文档，请先保存后再迁移文件夹", "Unsaved changes remain; save them before moving the folder"), cx);
            return;
        }
        let peers = Self::other_workspaces(cx);
        for peer in &peers {
            if !peer.update(cx, |w, cx| w.flush_all_unsaved(cx)) {
                self.show_toast_kind(ToastKind::Error, tr("其他窗口还有未保存的文档，请先保存后再迁移文件夹", "Another window has unsaved changes; save them before moving the folder"), cx);
                return;
            }
        }
        self.settle_tree_writes(cx);
        for peer in &peers { peer.update(cx, |w, cx| w.settle_tree_writes(cx)); }
        let _ = self.store.flush_view_state();
        let Some(task_guard) = self.store.begin_file_task() else { return };

        match mode {
            SwitchMode::DirectOpen => {
                if let Err(err) = fdl_core::vault::migrate_vault(None, &target, SwitchMode::DirectOpen) {
                    self.show_toast_kind(ToastKind::Error, &vault_error_message(&err), cx);
                    return;
                }
                let replacing = old_key.as_deref()
                    .filter(|ok| self.store.folder_of_path(&target).is_none() && self.store.top_path(ok).is_some())
                    .map(str::to_string);
                if let Some(ref ok) = replacing {
                    self.detach_replaced_vault(ok, &peers, cx);
                }
                let res = match old_key.as_deref() {
                    Some(ok) => self.store.relocate_folder_dir(ok, &target),
                    None => self.store.switch_primary_dir(None, &target),
                };
                match res {
                    Ok((new_key, existing)) => {
                        if !existing && let Some(ref ok) = old_key && ok != &new_key && replacing.as_deref() != Some(ok.as_str()) {
                            self.detach_replaced_vault(ok, &peers, cx);
                        }
                        drop(task_guard);
                        self.finish_vault_switch(&new_key, existing, false, cx);
                    }
                    Err(e) => self.add_failed(e, cx),
                }
            }
            SwitchMode::Copy => {
                let Some(from) = old_key.as_deref().and_then(|k| self.store.top_path(k)) else {
                    drop(task_guard);
                    self.relocate_folder(old_key, target, SwitchMode::DirectOpen, cx);
                    return;
                };
                let dst = target.clone();
                let copy_task = cx.background_executor().spawn(async move {
                    fdl_core::vault::migrate_vault(Some(&from), &dst, SwitchMode::Copy)
                });
                let mut task_guard_opt = Some(task_guard);
                cx.spawn(async move |this, cx| {
                    let res = copy_task.await;
                    let applied = this.update(cx, |w, cx| match &res {
                        Err(err) => {
                            drop(task_guard_opt.take());
                            w.show_toast_kind(ToastKind::Error, &vault_error_message(err), cx);
                        }
                        Ok(_) => {
                            let peers = Self::other_workspaces(cx);
                            let replacing = old_key.as_deref()
                                .filter(|ok| w.store.folder_of_path(&target).is_none() && w.store.top_path(ok).is_some())
                                .map(str::to_string);
                            if let Some(ref ok) = replacing {
                                w.detach_replaced_vault(ok, &peers, cx);
                            }
                            let swapped = match old_key.as_deref() {
                                Some(ok) => w.store.relocate_folder_dir(ok, &target),
                                None => w.store.switch_primary_dir(None, &target),
                            };
                            match swapped {
                                Ok((new_key, existing)) => {
                                    if !existing && let Some(ref ok) = old_key && ok != &new_key && replacing.as_deref() != Some(ok.as_str()) {
                                        w.detach_replaced_vault(ok, &peers, cx);
                                    }
                                    drop(task_guard_opt.take());
                                    w.finish_vault_switch(&new_key, existing, false, cx);
                                }
                                Err(e) => {
                                    drop(task_guard_opt.take());
                                    w.add_failed(e, cx);
                                }
                            }
                        }
                    });
                    if applied.is_err() {
                        drop(task_guard_opt.take());
                        if res.is_ok() {
                            cx.update(|cx| {
                                if let Some(store) = cx.try_global::<crate::shared_store::SharedStore>().cloned() {
                                    let _ = match old_key.as_deref() {
                                        Some(ok) => store.relocate_folder_dir(ok, &target),
                                        None => store.switch_primary_dir(None, &target),
                                    };
                                }
                            });
                        }
                    }
                })
                .detach();
            }
            SwitchMode::Move => {
                let Some(key) = old_key.clone() else {
                    drop(task_guard);
                    self.relocate_folder(None, target, SwitchMode::DirectOpen, cx);
                    return;
                };
                let Some(from) = self.store.top_path(&key) else {
                    drop(task_guard);
                    self.relocate_folder(old_key, target, SwitchMode::DirectOpen, cx);
                    return;
                };
                let from_canon = fdl_core::vault::canonical(&from);
                let affected: Vec<String> = self.store.top_folders().into_iter()
                    .filter(|(k, _, p, _)| k == &key || fdl_core::vault::canonical(p).starts_with(&from_canon))
                    .map(|(k, ..)| k)
                    .collect();
                let mut paused_cloud = vec![];
                if cx.try_global::<crate::cloud::Cloud>().is_some() {
                    for k in &affected {
                        if crate::cloud::Cloud::folder(k, cx).is_some() {
                            crate::cloud::Cloud::pause(k, true, cx);
                            paused_cloud.push(k.clone());
                        }
                    }
                }
                self.clear_folder_tabs(&affected, cx);
                for peer in &peers { peer.update(cx, |w, cx| w.clear_folder_tabs(&affected, cx)); }
                let Some(detached) = self.store.detach_for_move(&key) else {
                    for k in &paused_cloud { crate::cloud::Cloud::pause(k, false, cx); }
                    return;
                };
                let old_dir = detached.old_path.clone();
                let dst = target.clone();
                let move_task = cx.background_executor().spawn(async move {
                    fdl_core::vault::migrate_vault(Some(&old_dir), &dst, SwitchMode::Move)
                });
                let mut detached_opt = Some(detached);
                let mut task_guard_opt = Some(task_guard);
                cx.spawn(async move |this, cx| {
                    let res = move_task.await;
                    let updated = this.update(cx, |w, cx| {
                        let Some(detached) = detached_opt.take() else { return };
                        match res {
                            Ok(ref report) => match w.store.finish_relocate(detached, &target) {
                                Ok(relocated_key) => {
                                    if cx.try_global::<crate::cloud::Cloud>().is_some() {
                                        for k in &affected {
                                            if let Some(np) = w.store.top_path(k) { crate::cloud::Cloud::moved(k, &np, cx); }
                                        }
                                        for k in &paused_cloud { crate::cloud::Cloud::pause(k, false, cx); }
                                    }
                                    drop(task_guard_opt.take());
                                    w.finish_vault_switch(&relocated_key, false, report.leftover_source, cx);
                                }
                                Err(e) => {
                                    for k in &paused_cloud { crate::cloud::Cloud::pause(k, false, cx); }
                                    drop(task_guard_opt.take());
                                    w.entries.set(w.store.list());
                                    w.trash = w.store.list_trash();
                                    w.sort();
                                    w.sync_peers(cx, &w.entries.shared(), Some(&w.trash));
                                    w.show_toast_kind(ToastKind::Error, &crate::settings::diagnostic(&e.to_string()), cx);
                                    cx.notify();
                                }
                            },
                            Err(ref err) => {
                                w.store.restore_after_failed_move(detached);
                                for k in &paused_cloud { crate::cloud::Cloud::pause(k, false, cx); }
                                drop(task_guard_opt.take());
                                w.entries.set(w.store.list());
                                w.trash = w.store.list_trash();
                                w.sort();
                                w.sync_peers(cx, &w.entries.shared(), Some(&w.trash));
                                w.show_toast_kind(ToastKind::Error, &vault_error_message(err), cx);
                                cx.notify();
                            }
                        }
                    });
                    if updated.is_err() && let Some(detached) = detached_opt.take() {
                        cx.update(|cx| {
                            if let Some(store) = cx.try_global::<crate::shared_store::SharedStore>().cloned() {
                                if res.is_ok() {
                                    let _ = store.finish_relocate(detached, &target);
                                } else {
                                    store.restore_after_failed_move(detached);
                                }
                            }
                            for k in &paused_cloud { crate::cloud::Cloud::pause(k, false, cx); }
                            drop(task_guard_opt.take());
                        });
                    }
                })
                .detach();
            }
        }
    }

    fn detach_replaced_vault(&mut self, old_key: &str, peers: &[Entity<Self>], cx: &mut Context<Self>) {
        let keys = vec![old_key.to_string()];
        self.clear_folder_tabs(&keys, cx);
        for peer in peers { peer.update(cx, |w, cx| w.clear_folder_tabs(&keys, cx)); }
        if cx.try_global::<crate::cloud::Cloud>().is_some() && crate::cloud::Cloud::folder(old_key, cx).is_some_and(|f| f.library.is_some()) {
            crate::cloud::Cloud::set_folder(old_key, false, cx);
        }
    }

    fn finish_vault_switch(&mut self, key: &str, promoted: bool, leftover_source: bool, cx: &mut Context<Self>) {
        self.folded_tops.remove(key);
        let _ = self.store.set_active_top(key);
        let _ = self.store.set_active_space(Some(key.to_string()));
        *self.search_cache.borrow_mut() = Default::default();
        self.history_retention_days = self.store.history_retention_days();
        let qf = crate::settings::prefs().quick_note_folder;
        if !qf.is_empty() && self.store.top_path(&qf).is_none() {
            self.set_pref(|p| p.quick_note_folder.clear(), cx);
        }
        let entries = if promoted {
            let list = self.store.list();
            let _ = self.store.prune_favorites();
            list
        } else {
            match crate::loading::begin_added(&mut self.store, key, cx) {
                Some(list) => { let _ = self.store.prune_favorites(); list }
                None => self.store.list(),
            }
        };
        self.entries.set(entries);
        self.trash = self.store.list_trash();
        self.sort();
        self.left_tops(cx);
        for peer in Self::other_workspaces(cx) {
            peer.update(cx, |w, cx| {
                *w.search_cache.borrow_mut() = Default::default();
                w.history_retention_days = w.store.history_retention_days();
                w.left_tops(cx);
            });
        }
        self.sync_peers(cx, &self.entries.shared(), Some(&self.trash));
        cx.defer(crate::settings::top_switched);
        self.show_store_warnings_from(&self.store.take_warnings(), cx);
        let name = self.folder_name(key);
        let msg = if leftover_source {
            crate::localized_format!("已将笔记文件夹迁移到「{}」（原目录未完全删除，可手动清理）", "Moved note folder to “{}” (original folder could not be fully removed)", name)
        } else {
            crate::localized_format!("已将笔记文件夹迁移到「{}」", "Moved note folder to “{}”", name)
        };
        self.show_toast_kind(ToastKind::Success, &msg, cx);
        self.sync_active_space_theme(cx);
    }

    pub(crate) fn add_folder_label() -> &'static str { tr("添加空间…", "Add Space…") }

    pub(crate) fn add_folders(&mut self, dirs: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let mut refused = None;
        let dirs: Vec<PathBuf> = dirs.iter().filter(|d| match self.store.check_folder(d) { Err(e @ (AddError::TooBroad | AddError::System)) => { refused = Some(e); false } _ => true }).cloned().collect();
        if let Some(e) = refused { self.add_failed(e, cx); }
        let task = cx.background_executor().spawn(async move {
            dirs.into_iter().map(|d| { let s = if d.join(crate::store::INTERNAL).exists() { Survey::Plain } else { fdl_core::shown::survey(&d) }; (d, s) }).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let looked = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                let (plain, ask): (Vec<_>, Vec<_>) = looked.into_iter().partition(|(_, s)| *s == Survey::Plain);
                w.add_folders_now(&plain.into_iter().map(|(d, _)| d).collect::<Vec<_>>(), window, cx);
                if !ask.is_empty() { w.confirm = Some(crate::app::Confirm::AddFolder(ask)); cx.notify(); }
            });
        }).detach();
    }

    pub(crate) fn add_asked_folder(&mut self, mut ask: Vec<(PathBuf, Survey)>, window: &mut Window, cx: &mut Context<Self>) {
        if ask.is_empty() { return }
        let (dir, _) = ask.remove(0);
        self.add_folders_now(&[dir], window, cx);
        if !ask.is_empty() { self.confirm = Some(crate::app::Confirm::AddFolder(ask)); }
    }

    fn add_folders_now(&mut self, dirs: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        for d in dirs {
            match self.store.add_folder(d) {
                Ok(key) => {
                    self.folder_added(&key, window, cx);
                    let msg = crate::localized_format!("已原位打开「{}」", "Opened “{}” in place", self.folder_name(&key));
                    self.show_toast(&msg, cx);
                }
                Err(e) => self.add_failed(e, cx),
            }
        }
    }

    pub(crate) fn add_download_folder(&mut self, dir: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        match self.store.add_folder(dir) {
            Ok(key) => self.folder_added(&key, window, cx),
            Err(e) => self.add_failed(e, cx),
        }
    }

    fn folder_added(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.folded_tops.remove(key);
        let _ = self.store.set_active_space(Some(key.to_string()));
        if self.store.set_active_top(key) { cx.defer(crate::settings::top_switched); }
        if let Some(entries) = crate::loading::begin_added(&mut self.store, key, cx) {
            self.entries.set(entries);
            self.sort();
        }
        if matches!(self.view, View::Doc | View::Folder) {
            self.dismiss_active_view(window, cx);
        }
        self.show_store_warnings_from(&self.store.take_warnings(), cx);
        self.sync_active_space_theme(cx);
    }

    fn add_failed(&mut self, e: AddError, cx: &mut Context<Self>) {
        match e {
            AddError::Open(key) => { self.folded_tops.remove(&key); cx.notify(); }
            AddError::TooBroad => self.show_toast_kind(ToastKind::Error, tr("请分别添加文稿、桌面等文件夹", "Add Documents, Desktop and other folders one at a time"), cx),
            AddError::System => self.show_toast_kind(ToastKind::Error, tr("请添加存放笔记的文件夹", "Add the folder your notes are in"), cx),
            AddError::Other(e) => self.show_toast_with(crate::design::Toast::new(ToastKind::Error, tr("添加空间失败", "Adding the space failed")).description(crate::settings::diagnostic(&e)), cx),
        }
    }

    fn leave_folder(&mut self, key: &str, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> bool {
        let inside = |w: &Self, id: &Option<String>| id.as_deref().is_some_and(|id| w.store.top_of(id).as_deref() == Some(key));
        if inside(self, &self.current) {
            if !self.save_before(cx, then) { return false; }
            self.current = None;
            self.editor = None;
            self.editor_sub = None;
            if self.view == View::Doc { self.view = View::Default; }
        }
        if inside(self, &self.folder_current) {
            self.folder_current = None;
            if self.view == View::Folder { self.view = View::Default; }
        }
        cx.notify();
        true
    }

    pub(crate) fn remove_folder(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.store.file_task_busy() {
            self.show_toast_kind(ToastKind::Info, tr("正在处理其他文件任务，请稍候", "Another file task is running; please wait"), cx);
            return;
        }
        let retry = key.to_string();
        if !self.leave_folder(key, cx, move |w, window, cx| w.remove_folder(&retry, window, cx)) { return; }
        self.settle_tree_writes(cx);
        self.clear_folder_tabs(&[key.to_string()], cx);
        for peer in Self::other_workspaces(cx) {
            let k = key.to_string();
            peer.update(cx, |pw, cx| {
                pw.settle_tree_writes(cx);
                pw.clear_folder_tabs(std::slice::from_ref(&k), cx);
                if pw.current.as_ref().is_some_and(|id| pw.store.top_of(id).as_deref() == Some(k.as_str())) {
                    pw.editor = None;
                    pw.editor_sub = None;
                    pw.current = None;
                    pw.unsaved = false;
                    pw.view = View::Default;
                }
                if pw.folder_current.as_ref().is_some_and(|id| id == &crate::shared_store::top_row(&k) || pw.store.top_of(id).as_deref() == Some(k.as_str())) {
                    pw.folder_current = None;
                    if pw.view == View::Folder { pw.view = View::Default; }
                }
            });
        }
        let _ = window;
        match self.store.remove_folder(key) {
            Ok(()) => if cx.try_global::<crate::cloud::Cloud>().is_some() && crate::cloud::Cloud::folder(key, cx).is_some_and(|f| f.library.is_some()) { crate::cloud::Cloud::set_folder(key, false, cx) },
            Err(e) => self.show_toast_kind(ToastKind::Error, &crate::settings::diagnostic(&e.to_string()), cx),
        }
        cx.defer(crate::settings::top_switched);
        let listed = self.store.list();
        self.entries.set(listed);
        self.trash = self.store.list_trash();
        self.sort();
        self.sync_active_space_theme(cx);
        for peer in Self::other_workspaces(cx) {
            peer.update(cx, |pw, cx| {
                let entries = pw.store.list();
                pw.folders_relisted(entries, cx);
                pw.sync_active_space_theme(cx);
            });
        }
    }

    pub(crate) fn remove_from_cloud(&mut self, key: &str, cx: &mut Context<Self>) {
        crate::cloud::Cloud::remove_from_cloud(key, cx);
    }

    fn folders_relisted(&mut self, entries: crate::shared_store::Rows, cx: &mut Context<Self>) {
        self.entries.set(entries);
        self.trash = self.store.list_trash();
        self.sort();
        cx.notify();
    }

    pub(crate) fn rename_folder_top(&mut self, key: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (k, n) = (key.to_string(), name.to_string());
        if !self.save_before(cx, move |w, window, cx| w.rename_folder_top(&k, &n, window, cx)) { return; }
        self.flush_view_state();
        self.settle_tree_writes(cx);
        for peer in Self::other_workspaces(cx) { peer.update(cx, |w, cx| w.settle_tree_writes(cx)); }
        match self.store.rename_folder_top(key, name) {
            Ok(path) => {
                crate::cloud::Cloud::moved(key, &path, cx);
                self.top_renamed(key, cx);
                let me = window.window_handle().window_id();
                for h in cx.windows().into_iter().filter(|w| w.window_id() != me).filter_map(|w| w.downcast::<Workspace>()) {
                    let _ = h.update(cx, |ws, _, cx| ws.top_renamed(key, cx));
                }
            }
            Err(e) => {
                let msg = match e {
                    RenameError::Taken(n) => crate::localized_format!("已经有一个叫「{}」的文件夹", "There is already a folder named “{}”", n),
                    RenameError::Empty => tr("请输入文件夹名", "Enter a folder name").to_string(),
                    RenameError::Denied => tr("改名需要这个文件夹的写入权限", "Renaming needs write access to this folder").to_string(),
                    RenameError::Unavailable | RenameError::Fixed => tr("这个文件夹的名字是固定的", "This folder's name is fixed").to_string(),
                    RenameError::Other(e) => crate::localized_format!("文件夹改名失败：{}", "Renaming the folder failed: {}", crate::settings::diagnostic(&e)),
                };
                self.show_toast_kind(ToastKind::Error, &msg, cx);
                let row = crate::shared_store::top_row(key);
                if self.rename.is_none() && self.entries.iter().any(|e| e.id == row) {
                    self.start_rename(&row, window, cx);
                    if let Some(field) = self.rename.as_ref().map(|r| r.field.clone()) { field.update(cx, |f, cx| { f.set_text(name, cx); f.select_all_text(cx); }); }
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn tops_changed(&mut self, cx: &mut Context<Self>) {
        self.left_tops(cx);
        for peer in Self::other_workspaces(cx) { peer.update(cx, |w, cx| w.left_tops(cx)); }
        cx.defer(crate::settings::top_switched);
    }

    fn left_tops(&mut self, cx: &mut Context<Self>) {
        let gone = |w: &Self, id: &Option<String>| id.as_deref().is_some_and(|id| w.store.top_of(id).is_none_or(|k| w.store.top_path(&k).is_none()));
        if gone(self, &self.current) { self.current = None; self.editor = None; self.editor_sub = None; self.unsaved = false; self.save_task = None; if self.view == View::Doc { self.view = View::Default; } }
        if gone(self, &self.folder_current) { self.folder_current = None; if self.view == View::Folder { self.view = View::Default; } }
        self.clear_gone_parked_tabs();
        self.entries.set(self.store.listed_rows());
        self.trash = self.store.list_trash();
        self.sort();
        cx.notify();
    }

    pub(crate) fn tops_moved(&mut self, cx: &mut Context<Self>) {
        for k in self.store.take_moved() {
            self.top_renamed(&k, cx);
            for peer in Self::other_workspaces(cx) { peer.update(cx, |w, cx| w.top_renamed(&k, cx)); }
        }
    }

    pub(crate) fn top_renamed(&mut self, key: &str, cx: &mut Context<Self>) {
        let row = crate::shared_store::top_row(key);
        if let Some(name) = self.store.top_folders().into_iter().find(|r| r.0 == key).map(|r| r.1) && let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == row) {
            e.meta.folder = Some(name.clone());
            e.title = name;
        }
        self.sort();
        if !self.store.file_task_busy() && !self.store.loading() { self.relist(vec![key.to_string()], cx); }
        cx.notify();
    }

    pub(crate) fn top_row_menu(&self, key: &str, m: RowMenu, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row = |id: &'static str, glyph: &'static str, label: &'static str| crate::design::MenuItem::new(id).icon(glyph).label(label);
        let pos = m.pos;
        let open = self.store.top_folders().into_iter().find(|r| r.0 == key);
        let (name, path, missing) = open.map(|r| (r.1, r.2, r.3.is_some())).unwrap_or_default();
        let (doc, folder, rename, k1, k2, k3, top_row, win, cm) = (m.id.clone(), m.id.clone(), m.id.clone(), key.to_string(), key.to_string(), key.to_string(), m.id.clone(), m.id.clone(), m.id.clone());
        let k_edit = key.to_string();
        let edit_lookup = self.folder_drag.space_pill_bounds.clone();
        let show_inline_rename = self.active_space_tree_scope().as_deref() != Some(key);
        let k4 = key.to_string();
        let k5 = key.to_string();
        let (k6, top6) = (key.to_string(), m.id.clone());
        let open_inside = self.entries.iter().any(|e| e.top == key && e.id != m.id && self.expanded.contains(&e.id));
        let zip_dir = path.clone();
        let page = m.from.as_deref() == Some(crate::folder_page::header::TB_MORE);
        let sub = crate::folder_page::row_sort_sub();
        let mut menu = crate::design::Popover::new("top-row-menu").menu().w(px(crate::design::menu_w::SM))
            .on_mouse_down_out(cx.listener(|w, ev: &MouseDownEvent, _, cx| { if crate::folder_page::in_sort_sub(ev.position) { return } w.row_menu = None; cx.notify(); }))
            .on_mouse_move(self.sort_sub_shut(sub.clone(), cx))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| { w.row_menu = None; cx.notify(); }));
        if missing {
            menu = menu.child(row("rr-retry", "folder", tr("重新查找", "Look again")).on_click(cx.listener(move |w, _, _, cx| {
                w.row_menu = None;
                w.store.retry_folder(&k1);
                w.entries.set(w.store.list());
                w.sort();
                cx.notify();
            })));
        } else {
            let create = m.from.is_none();
            let top_lock = self.store.top_locked(key).then_some(fdl_core::lock::LockedBy::Top);
            let lock_key = key.to_string();
            let lock_ws = cx.entity().downgrade();
            let crypto_items = self.crypto_menu_items(crate::crypto_ui::CryptoTarget::Folder { id: m.id.clone(), name: name.clone() }, cx);
            menu = menu
                .child(row("rr-customize", "palette", tr("自定义空间", "Customize Space")).on_click(cx.listener(move |w, _, window, cx| {
                    w.row_menu = None;
                    let b = edit_lookup.borrow().get("__switcher__").copied()
                        .unwrap_or_else(|| Bounds::new(pos, size(px(160.), px(28.))));
                    w.open_space_editor(&k_edit, b, window, cx);
                })))
                .when(create, |menu| menu
                .child(row("rr-new-doc", "doc", tr("新建文档", "New document")).on_click(cx.listener(move |w, _, window, cx| { w.row_menu = None; let md = w.quick_markdown(Some(&doc)); w.create_doc(md, Some(doc.clone()), window, cx); })))
                .child(row("rr-new-folder", "folder", tr("新建文件夹", "New folder")).on_click(cx.listener(move |w, _, window, cx| { w.row_menu = None; w.new_folder(Some(folder.clone()), window, cx); }))))
                .child(row("rr-batch", "batch", crate::settings::text("批量管理")).on_click(cx.listener(move |w, _, _, cx| {
                    w.row_menu = None;
                    w.batch = Some(vec![]);
                    w.folder_page.view_menu = false;
                    if page { w.batch_top = None } else { w.batch_top = Some(k3.clone()); w.expanded.insert(top_row.clone()); }
                    cx.notify();
                })))
                .when(open_inside, |m| m.child(row("rr-collapse", "chevrons-down-up", tr("全部折叠", "Collapse all")).on_click(cx.listener(move |w, _, _, cx| {
                    w.row_menu = None;
                    let inside: Vec<String> = w.entries.iter().filter(|e| e.top == k6 && e.id != top6).map(|e| e.id.clone()).collect();
                    for id in inside { w.expanded.remove(&id); }
                    cx.notify();
                }))))
                .child(row("rr-window", "copy", crate::settings::text("在新窗口中打开")).on_click(cx.listener(move |w, _, window, cx| w.open_in_new_window(win.clone(), window, cx))))
                .child(row("rr-comments", "comment", tr("查看评论", "Comments")).on_click(cx.listener(move |w, _, window, cx| w.open_comments_page(Some(cm.clone()), window, cx))))
                .child(row("rr-assets", "image", tr("图片与附件", "Pictures & files")).on_click(cx.listener(move |w, _, window, cx| w.open_assets_page(k5.clone(), window, cx))))
                .when(crate::history::folder_history_offered(key, cx), |m| m.child(row("rr-history", "restore", tr("版本历史", "Version history"))
                    .on_click(cx.listener(move |w, _, window, cx| { w.row_menu = None; w.folder_history(&k4, window, cx) }))))
                .when(show_inline_rename && self.store.can_rename_folder_top(key), |m| m.child(row("rr-rename", "pen-line", tr("重命名", "Rename")).description(tr("改的是磁盘上的文件夹", "Renames the folder on disk")).on_click(cx.listener(move |w, _, window, cx| { w.row_menu = None; w.start_rename(&rename.clone(), window, cx); }))))
                .when(show_inline_rename && self.store.folder_top_keeps_name(key), |m| m.child(row("rr-rename", "pen-line", tr("重命名", "Rename")).disabled(true).description(tr("这个文件夹保持原名", "This folder keeps its name"))))
                .when(!page, |d| d.child(self.folder_sort_row("rr-sort", crate::settings::text("排序"), m.sub && !missing, sub.clone(), cx)))
                .when(can_reveal(), |m| m.child(row("rr-reveal", "folder", show_in_files()).on_click(cx.listener(move |w, _, _, cx| { w.row_menu = None; cx.reveal_path(&path); cx.notify(); }))))
                .when(crate::folder_zip::offered(), |m| m.child(row("rr-zip", "export", crate::folder_zip::label()).on_click(cx.listener(move |w, _, window, cx| w.export_folder_zip(zip_dir.clone(), window, cx)))))
                .children(crate::copy_path::items(&m.id, false, cx))
                .child(crate::design::MenuSeparator::new())
                .child(crate::lock_ui::build_folder_lock_menu_item("rr-lock", top_lock.as_ref(), true, move |on, _, cx| {
                    let _ = lock_ws.update(cx, |w, cx| { w.row_menu = None; w.toggle_top_lock(&lock_key, on, cx); });
                }))
                .children(crypto_items)
                .child(crate::design::MenuSeparator::new());
            if let Some(synced) = cx.try_global::<crate::cloud::Cloud>().map(|_| crate::cloud::Cloud::folder(key, cx).is_some()) {
                use crate::cloud::ui::Act;
                let (k, n) = (key.to_string(), name.clone());
                let on = self.cloud_on(cx);
                menu = if synced {
                    menu.child(row("rr-sync-off", "cloud-slash", tr("停止同步（本机文件保留）", "Stop syncing (files stay on this computer)")).on_click(crate::cloud::ui::send(&on, Act::Toggle(k.clone(), false))))
                        .child(row("rr-sync-remove", "bin", tr("从云端删除…", "Remove from the cloud…")).destructive(true).on_click(crate::cloud::ui::send(&on, Act::RemoveFromCloud(k, n))))
                } else {
                    menu.child(row("rr-sync-on", "cloud", tr("同步到云端", "Sync to the cloud")).on_click(crate::cloud::ui::send(&on, Act::Toggle(k, true))))
                };
            }
        }
        let synced_rows = !missing && cx.try_global::<crate::cloud::Cloud>().is_some();
        menu = menu.when(synced_rows, |m| m.child(crate::design::MenuSeparator::new()));
        menu = menu.child(row("rr-remove", "x", tr("从侧栏移除", "Remove from sidebar")).on_click(cx.listener(move |w, _, _, cx| {
            w.row_menu = None;
            w.confirm = Some(crate::app::Confirm::RemoveFolder(k2.clone(), name.clone()));
            cx.notify();
        })));
        let mut out = vec![deferred(anchored().anchor(m.corner).position(pos).snap_to_window_with_margin(crate::design::menu::margin()).child(menu.fit(crate::design::room(pos, m.corner)))).with_priority(2).into_any_element()];
        out.extend(self.folder_sort_sub(&m.id, m.sub && !missing, sub, cx));
        out
    }

    pub(crate) fn empty_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, label: &'static str| crate::design::MenuItem::new(id).label(label);
        div().flex().flex_col().gap(px(2.)).px(px(4.)).pt(px(12.))
            .child(div().px(px(8.)).pb(px(6.)).text_size(px(crate::theme::ui_font())).line_height(px(crate::theme::ui_font() + 7.)).text_color(Theme::text_caption())
                .child(tr("还没有添加任何空间。每个空间对应电脑上的一个本地文件夹。", "No spaces added yet. Each space is a local folder on your computer.")))
            .child(button("empty-open", Self::add_folder_label()).on_click(cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx))))
    }

    pub(crate) fn empty_main(&self, cx: &mut Context<Self>) -> Div {
        let waiting = crate::cloud::ui::e2ee::waiting_note(&crate::cloud::Cloud::status(cx).e2ee).map(|n| div().w(px(440.)).max_w_full().mb(px(32.)).child(n
            .action(crate::design::Button::outline("empty-e2ee-sync").sized(crate::design::ButtonSize::Sm).label(tr("打开同步设置", "Open Sync Settings"))
                .on_click(cx.listener(|w, _, _, cx| w.open_settings(crate::settings::Page::Sync, cx))))));
        if !self.store.shown_tops().is_empty() {
            return div().flex_1().flex().flex_col().items_center().justify_center().pb(px(64.)).px(px(16.)).children(waiting);
        }
        div().flex_1().flex().flex_col().items_center().justify_center().pb(px(64.)).px(px(16.)).children(waiting)
            .child(img(crate::trash::illus_for("illus/empty-list.svg")).size(px(120.)))
            .child(div().mt(px(16.)).text_size(px(crate::theme::ui_font())).line_height(px((crate::theme::ui_font() * 1.46).round())).text_color(Theme::text_caption()).child(tr("还没有添加任何空间。每个空间对应电脑上的一个本地文件夹。", "No spaces added yet. Each space is a local folder on your computer.")))
            .child(div().mt(px(20.)).flex().gap(px(8.))
                .child(crate::design::Button::primary("empty-main-open").label(Self::add_folder_label()).on_click(cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx)))))
    }

    pub(crate) fn front_top_name(&self) -> String {
        let tops = self.store.top_spaces();
        let key = if tops.len() == 1 { Some(tops[0].0.clone()) } else { self.store.active_top() };
        key.and_then(|k| tops.into_iter().find(|r| r.0 == k)).map(|r| r.1).unwrap_or_else(|| tr("我的文档", "My documents").to_string())
    }

    pub(crate) fn folder_name(&self, key: &str) -> String {
        self.store.top_spaces().into_iter().find(|r| r.0 == key).map(|r| r.1).unwrap_or_default()
    }

}

pub(crate) fn follow_folder_list(cx: &mut App) {
    let mut watch = crate::disk_watch::Watch::default();
    let mut retry = false;
    cx.spawn(async move |cx| loop {
        if let Some(dir) = fdl_core::top_folders::TopFolders::list_file().parent() { watch.follow(vec![crate::disk_watch::Target { path: dir.to_path_buf(), deep: false }]); }
        watch.wait((retry || !watch.covers()).then_some(std::time::Duration::from_secs(2)), cx.background_executor()).await;
        retry = false;
        let Some(now) = cx.background_executor().spawn(async { fdl_core::top_folders::TopFolders::listed_now() }).await else { continue };
        cx.update(|cx| {
            let _s = crate::devtools::span("folders-json");
            let mut store = cx.global::<crate::shared_store::SharedStore>().clone();
            if store.file_task_busy() || store.loading() { retry = true; return }
            let (added, removed) = store.changed_elsewhere(&now);
            if added.is_empty() && removed.is_empty() { return }
            let windows: Vec<WindowHandle<Workspace>> = cx.windows().into_iter().filter_map(|w| w.downcast::<Workspace>()).collect();
            crate::logging::write(&format!("folders.json changed elsewhere: {} added, {} removed", added.len(), removed.len()));
            let mut stayed = std::collections::HashSet::new();
            let mut gone = false;
            for k in &removed {
                let left: Vec<bool> = windows.iter().map(|h| h.update(cx, |w, _, cx| w.leave_folder(k, cx, |_, _, _| {})).unwrap_or(true)).collect();
                if !left.iter().all(|l| *l) { crate::logging::write(&format!("folders.json: {k} waits for a window ({left:?})")); stayed.insert(k.clone()); retry = true; continue }
                for h in &windows { let _ = h.update(cx, |w, _, cx| w.clear_folder_tabs(std::slice::from_ref(k), cx)); }
                store.drop_folder_quiet(k);
                gone = true;
            }
            let added: Vec<_> = added.into_iter().filter(|e| !stayed.contains(&e.key)).collect();
            let added = store.adopt_folders(added);
            if gone {
                let entries = store.list();
                for h in &windows { let _ = h.update(cx, |w, _, cx| w.folders_relisted(entries.clone(), cx)); }
            }
            for k in added {
                if let Some(entries) = crate::loading::begin_added(&mut store, &k, cx) {
                    for h in &windows { let _ = h.update(cx, |w, _, cx| w.folders_relisted(entries.clone(), cx)); }
                }
            }
            crate::settings::top_switched(cx);
        });
    }).detach();
}

#[cfg(test)]
mod tests {
    const TEXTS: [&str; 4] = ["添加「{}」？", "这个文件夹里有 {} 多个文件。", "Oh My Notes 只显示其中的 Markdown 文件和 Oh My Notes 文档，不进入依赖、构建产物和 .gitignore 忽略的文件夹；添加后，文件夹里会多一个隐藏的 .ohmynote 文件夹。", "添加"];

    #[test]
    fn every_language_asks_before_adding_a_big_folder() {
        for l in crate::settings::Lang::ALL.into_iter().filter(|l| !matches!(l, crate::settings::Lang::Zh | crate::settings::Lang::En)) {
            for k in TEXTS { assert!(crate::l10n::get(l, k).is_some(), "{l:?}: {k}"); }
        }
    }
}
