use crate::app::{View, Workspace};
use crate::design::{
    Badge, Button, ButtonSize, Checkbox, Dialog, Notice, Pointer as _, Spinner, color, geo, icon, scrim,
};
use crate::settings::{
    caption, format_dir_display, group, prefs, row, settings_primary_lh, settings_primary_px,
    settings_secondary_lh, settings_secondary_px, sync_drive_label, tr,
};
use crate::shared_store::SharedStore;
use crate::theme;
use crate::ui::{TipExt as _, ToastKind};
use fdl_core::local_backup::{
    BackupSpaceInput, BackupTrigger, LocalBackupEntry, LocalRestoreOptions,
};
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use std::time::Duration;

pub const INTERVAL_HOURS: [u32; 7] = [0, 1, 6, 12, 24, 72, 168];
pub const MAX_COUNTS: [u32; 8] = [0, 3, 5, 10, 20, 30, 50, 100];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BusyKind {
    ManualBackup,
    AutoBackup,
    Restore,
    Delete,
}

struct LocalBackupGlobal {
    busy: Option<BusyKind>,
    auto_gen: u64,
    backoff_until: u64,
}

impl Global for LocalBackupGlobal {}

pub enum ManagerAction {
    ConfirmRestore {
        entry: LocalBackupEntry,
        restore_config: bool,
    },
    ConfirmDelete {
        entry: LocalBackupEntry,
    },
}

pub struct BackupManagerDialog {
    pub dir: PathBuf,
    pub entries: Vec<LocalBackupEntry>,
    pub loading: bool,
    pub error: Option<String>,
    pub pending: Option<ManagerAction>,
    pub scroll: ScrollHandle,
    load_gen: u64,
}

impl BackupManagerDialog {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            entries: Vec::new(),
            loading: true,
            error: None,
            pending: None,
            scroll: ScrollHandle::new(),
            load_gen: 0,
        }
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(LocalBackupGlobal {
        busy: None,
        auto_gen: 0,
        backoff_until: 0,
    });
    reschedule(cx);
}

fn ensure_global(cx: &mut App) {
    if !cx.has_global::<LocalBackupGlobal>() {
        init(cx);
    }
}

fn current_busy(cx: &App) -> Option<BusyKind> {
    cx.try_global::<LocalBackupGlobal>().and_then(|g| g.busy)
}

fn set_busy(kind: Option<BusyKind>, cx: &mut App) {
    ensure_global(cx);
    cx.update_global::<LocalBackupGlobal, _>(|g, _| g.busy = kind);
    notify_all_workspaces(cx);
}

fn notify_all_workspaces(cx: &mut App) {
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>() {
            let _ = h.update(cx, |_, _, cx| cx.notify());
        }
    }
}

fn refresh_open_managers(cx: &mut App) {
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>() {
            let _ = h.update(cx, |ws, _, cx| {
                if ws.local_backup_mgr.is_some() {
                    ws.refresh_local_backup_list(cx);
                } else {
                    cx.notify();
                }
            });
        }
    }
}

pub fn is_auto_backup_due(dir: &str, interval_hours: u32, last_at: u64, now: u64) -> bool {
    if dir.trim().is_empty() || interval_hours == 0 {
        return false;
    }
    let interval_secs = u64::from(interval_hours) * 3600;
    now.saturating_sub(last_at) >= interval_secs
}

pub fn interval_index(hours: u32) -> usize {
    INTERVAL_HOURS
        .iter()
        .position(|&h| h == hours)
        .unwrap_or(0)
}

pub fn max_count_index(count: u32) -> usize {
    MAX_COUNTS.iter().position(|&c| c == count).unwrap_or(0)
}

pub fn max_count_option(count: u32) -> Option<usize> {
    (count > 0).then_some(count as usize)
}

fn interval_label(hours: u32) -> &'static str {
    match hours {
        0 => tr("关闭", "Off"),
        1 => tr("1 小时", "1 hour"),
        6 => tr("6 小时", "6 hours"),
        12 => tr("12 小时", "12 hours"),
        24 => tr("24 小时", "24 hours"),
        72 => tr("3 天", "3 days"),
        168 => tr("7 天", "7 days"),
        _ => tr("关闭", "Off"),
    }
}

fn format_backup_datetime(secs: u64) -> String {
    if secs == 0 {
        return "—".to_string();
    }
    let (y, m, d, h, mi) = fdl_core::time::civil(secs);
    let s = ((secs as i64 + fdl_core::time::local_offset()).rem_euclid(60)) as u32;
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

fn collect_spaces_from_store(store: &SharedStore) -> Vec<BackupSpaceInput> {
    store
        .top_spaces()
        .into_iter()
        .filter(|(_, _, path, err, _)| err.is_none() && path.is_dir())
        .map(|(key, name, path, _, _)| BackupSpaceInput { key, name, path })
        .collect()
}

fn flush_all_workspaces(cx: &mut App) -> bool {
    crate::table::flush_all(cx);
    let mut workspaces: Vec<Entity<Workspace>> = Vec::new();
    for w in cx.windows() {
        if let Some(h) = w.downcast::<Workspace>()
            && let Ok(ws) = h.update(cx, |_, _, cx| cx.entity())
        {
            workspaces.push(ws);
        }
    }
    let mut ok = true;
    for ws in &workspaces {
        ok &= ws.update(cx, |ws, cx| ws.flush_all_unsaved(cx));
    }
    if ok {
        for ws in &workspaces {
            ws.update(cx, |ws, cx| ws.settle_tree_writes(cx));
        }
        if let Some(store) = cx.try_global::<SharedStore>() {
            let _ = store.flush_view_state();
        }
    }
    ok
}

pub fn reschedule(cx: &mut App) {
    ensure_global(cx);
    let epoch = cx.update_global::<LocalBackupGlobal, _>(|g, _| {
        g.auto_gen = g.auto_gen.wrapping_add(1);
        g.backoff_until = 0;
        g.auto_gen
    });
    if cfg!(test) || crate::selftest::active() {
        return;
    }
    let p = prefs();
    if p.local_backup_dir.trim().is_empty() || p.local_backup_interval_hours == 0 {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(15)).await;
        loop {
            let keep_going = cx.update(|cx| {
                let Some(g) = cx.try_global::<LocalBackupGlobal>() else {
                    return false;
                };
                if g.auto_gen != epoch {
                    return false;
                }
                let p = prefs();
                if p.local_backup_dir.trim().is_empty() || p.local_backup_interval_hours == 0 {
                    return false;
                }
                let now = fdl_core::time::now();
                if g.busy.is_some() || now < g.backoff_until {
                    return true;
                }
                if is_auto_backup_due(
                    &p.local_backup_dir,
                    p.local_backup_interval_hours,
                    p.local_backup_last_at,
                    now,
                ) {
                    start_auto_backup(cx);
                }
                true
            });
            if !keep_going {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(60)).await;
        }
    })
    .detach();
}

fn start_auto_backup(cx: &mut App) {
    ensure_global(cx);
    if current_busy(cx).is_some() {
        return;
    }
    let Some(store) = cx.try_global::<SharedStore>().cloned() else {
        return;
    };
    if store.loading() || store.file_task_busy() {
        return;
    }
    let p = prefs();
    let dir_str = p.local_backup_dir.trim().to_string();
    if dir_str.is_empty() || p.local_backup_interval_hours == 0 {
        return;
    }
    if !flush_all_workspaces(cx) {
        cx.update_global::<LocalBackupGlobal, _>(|g, _| {
            g.backoff_until = fdl_core::time::now() + 120;
        });
        return;
    }
    let spaces = collect_spaces_from_store(&store);
    let backup_dir = PathBuf::from(dir_str);
    let max_count = max_count_option(p.local_backup_max_count);
    set_busy(Some(BusyKind::AutoBackup), cx);

    cx.spawn(async move |cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                fdl_core::local_backup::create_backup(
                    &backup_dir,
                    &spaces,
                    BackupTrigger::Auto,
                    max_count,
                    env!("CARGO_PKG_VERSION"),
                )
            })
            .await;
        cx.update(|cx| {
            set_busy(None, cx);
            match res {
                Ok(report) => {
                    let mut next = prefs();
                    next.local_backup_last_at = report.created_at;
                    match crate::settings::save(&next) {
                        Ok(()) => {
                            cx.update_global::<LocalBackupGlobal, _>(|g, _| g.backoff_until = 0);
                        }
                        Err(err) => {
                            cx.update_global::<LocalBackupGlobal, _>(|g, _| {
                                g.backoff_until = fdl_core::time::now() + 300;
                            });
                            crate::logging::write(&format!(
                                "local auto backup failed to save last_at pref: {err:#}"
                            ));
                        }
                    }
                    crate::logging::write(&format!(
                        "local auto backup created: {} ({} spaces, {} files, pruned {})",
                        report.file_name,
                        report.space_count,
                        report.file_count,
                        report.pruned_files.len()
                    ));
                    refresh_open_managers(cx);
                }
                Err(err) => {
                    cx.update_global::<LocalBackupGlobal, _>(|g, _| {
                        g.backoff_until = fdl_core::time::now() + 300;
                    });
                    crate::logging::write(&format!("local auto backup failed: {err:#}"));
                    notify_all_workspaces(cx);
                }
            }
        });
    })
    .detach();
}

fn pick_backup_dir(cx: &mut App) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    let picked = crate::devtools::take_pick().and_then(|v| v.into_iter().next());
    let prompt = picked.is_none().then(|| {
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("选择本地备份目录", "Choose Local Backup Directory").into()),
            extensions: None,
        })
    });
    async move {
        match prompt {
            Some(p) => p
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|v| v.into_iter().next()),
            None => picked,
        }
    }
}

impl Workspace {
    pub(crate) fn pick_local_backup_dir(
        &mut self,
        backup_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if current_busy(cx).is_some() {
            return;
        }
        let path_fut = pick_backup_dir(cx);
        cx.spawn_in(window, async move |this, cx| {
            let picked = path_fut.await;
            let _ = this.update_in(cx, |w, window, cx| match picked {
                Some(dir) => {
                    let picked_canon = fdl_core::top_folders::plain(
                        dir.canonicalize().unwrap_or_else(|_| dir.clone()),
                    );
                    let same_as_space = w.store.top_folders().into_iter().any(|(_, _, sp, _)| {
                        fdl_core::top_folders::plain(
                            sp.canonicalize().unwrap_or(sp),
                        ) == picked_canon
                    });
                    if same_as_space {
                        w.show_toast_kind(
                            ToastKind::Error,
                            tr(
                                "备份目录不能与笔记空间根目录相同，请选择独立目录或子文件夹",
                                "Backup folder cannot be the same as a note space root; choose a separate folder or subfolder",
                            ),
                            cx,
                        );
                        return;
                    }
                    let dir_str = dir.to_string_lossy().into_owned();
                    w.set_pref(|p| p.local_backup_dir = dir_str, cx);
                    reschedule(cx);
                    if let Some(mgr) = w.local_backup_mgr.as_mut() {
                        mgr.dir = dir;
                        mgr.pending = None;
                        w.refresh_local_backup_list(cx);
                    }
                    if backup_after {
                        w.trigger_manual_local_backup(window, cx);
                    }
                }
                None if backup_after => {
                    w.show_toast_kind(
                        ToastKind::Info,
                        tr("请先选择备份目录", "Please choose a backup directory first"),
                        cx,
                    );
                }
                None => {}
            });
        })
        .detach();
    }

    pub(crate) fn clear_local_backup_dir(&mut self, cx: &mut Context<Self>) {
        if current_busy(cx).is_some() {
            return;
        }
        self.set_pref(
            |p| {
                p.local_backup_dir.clear();
            },
            cx,
        );
        self.local_backup_mgr = None;
        reschedule(cx);
        cx.notify();
    }

    pub(crate) fn trigger_manual_local_backup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.still_loading(cx) || self.store.file_task_busy() || current_busy(cx).is_some() {
            return;
        }
        let p = prefs();
        let dir_str = p.local_backup_dir.trim().to_string();
        if dir_str.is_empty() {
            self.pick_local_backup_dir(true, window, cx);
            return;
        }
        if !self.flush_all_unsaved(cx) {
            self.show_toast_kind(
                ToastKind::Error,
                tr(
                    "还有未保存的文档，请先保存后再执行备份",
                    "Unsaved changes remain; save them before backing up",
                ),
                cx,
            );
            return;
        }
        let peers = Self::other_workspaces(cx);
        for peer in &peers {
            if !peer.update(cx, |w, cx| w.flush_all_unsaved(cx)) {
                self.show_toast_kind(
                    ToastKind::Error,
                    tr(
                        "其他窗口还有未保存的文档，请先保存后再执行备份",
                        "Another window has unsaved changes; save them before backing up",
                    ),
                    cx,
                );
                return;
            }
        }
        self.settle_tree_writes(cx);
        for peer in &peers {
            peer.update(cx, |w, cx| w.settle_tree_writes(cx));
        }
        let _ = self.store.flush_view_state();

        let spaces = collect_spaces_from_store(&self.store);
        let backup_dir = PathBuf::from(dir_str);
        let max_count = max_count_option(p.local_backup_max_count);
        set_busy(Some(BusyKind::ManualBackup), cx);
        let busy_toast = tr("正在执行本地备份…", "Creating local backup…");
        self.show_toast_kind(ToastKind::Info, busy_toast, cx);

        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    fdl_core::local_backup::create_backup(
                        &backup_dir,
                        &spaces,
                        BackupTrigger::Manual,
                        max_count,
                        env!("CARGO_PKG_VERSION"),
                    )
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                set_busy(None, cx);
                w.dismiss_progress(busy_toast, cx);
                match done {
                    Ok(report) => {
                        w.set_pref(|p| p.local_backup_last_at = report.created_at, cx);
                        let summary = if report.pruned_files.is_empty() {
                            crate::localized_format!(
                                "{} 个空间 · {} 个文件 · {}",
                                "{} spaces · {} files · {}",
                                report.space_count,
                                report.file_count,
                                crate::cloud::ui::size(report.archive_bytes)
                            )
                        } else {
                            crate::localized_format!(
                                "{} 个空间 · {} 个文件 · 已自动清理 {} 份旧备份",
                                "{} spaces · {} files · pruned {} old backup(s)",
                                report.space_count,
                                report.file_count,
                                report.pruned_files.len()
                            )
                        };
                        let mut toast = crate::design::Toast::new(
                            ToastKind::Success,
                            crate::localized_format!(
                                "已完成本地备份「{}」",
                                "Local backup saved to “{}”",
                                report.file_name
                            ),
                        )
                        .description(summary);
                        if crate::local_folders::can_reveal() {
                            let zip = report.path.clone();
                            toast = toast.action(crate::local_folders::show_in_files(), move |_, cx| {
                                cx.reveal_path(&zip)
                            });
                        }
                        w.show_toast_with(toast, cx);
                        refresh_open_managers(cx);
                    }
                    Err(err) => {
                        let msg = crate::localized_format!(
                            "本地备份失败：{}",
                            "Local backup failed: {}",
                            crate::settings::diagnostic(&err.to_string())
                        );
                        w.show_toast_kind(ToastKind::Error, &msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_local_backup_manager(&mut self, cx: &mut Context<Self>) {
        if current_busy(cx).is_some() {
            return;
        }
        let dir_str = prefs().local_backup_dir.trim().to_string();
        if dir_str.is_empty() {
            self.show_toast_kind(
                ToastKind::Info,
                tr("请先选择备份目录", "Please choose a backup directory first"),
                cx,
            );
            return;
        }
        self.pref_menu = None;
        self.local_backup_mgr = Some(BackupManagerDialog::new(PathBuf::from(dir_str)));
        self.refresh_local_backup_list(cx);
        cx.notify();
    }

    pub(crate) fn close_local_backup_manager_escape(&mut self, cx: &mut Context<Self>) {
        if let Some(mgr) = self.local_backup_mgr.as_mut()
            && mgr.pending.take().is_some()
        {
            cx.notify();
            return;
        }
        self.local_backup_mgr = None;
        cx.notify();
    }

    pub(crate) fn refresh_local_backup_list(&mut self, cx: &mut Context<Self>) {
        let Some(mgr) = self.local_backup_mgr.as_mut() else {
            return;
        };
        mgr.load_gen = mgr.load_gen.wrapping_add(1);
        let load_gen = mgr.load_gen;
        mgr.loading = true;
        mgr.error = None;
        let dir = mgr.dir.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fdl_core::local_backup::list_backups(&dir) })
                .await;
            let _ = this.update(cx, |w, cx| {
                let Some(mgr) = w.local_backup_mgr.as_mut() else {
                    return;
                };
                if mgr.load_gen != load_gen {
                    return;
                }
                mgr.loading = false;
                match res {
                    Ok(entries) => {
                        mgr.entries = entries;
                        mgr.error = None;
                    }
                    Err(err) => {
                        mgr.entries.clear();
                        mgr.error = Some(crate::settings::diagnostic(&err.to_string()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn confirm_local_backup_delete(&mut self, cx: &mut Context<Self>) {
        if current_busy(cx).is_some() {
            return;
        }
        let Some((dir, file_name)) = self.local_backup_mgr.as_mut().and_then(|mgr| {
            match mgr.pending.take() {
                Some(ManagerAction::ConfirmDelete { entry }) => {
                    Some((mgr.dir.clone(), entry.file_name))
                }
                other => {
                    mgr.pending = other;
                    None
                }
            }
        }) else {
            return;
        };
        set_busy(Some(BusyKind::Delete), cx);
        let name_for_bg = file_name.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fdl_core::local_backup::delete_backup(&dir, &name_for_bg) })
                .await;
            let _ = this.update(cx, |w, cx| {
                set_busy(None, cx);
                match res {
                    Ok(()) => {
                        w.show_toast_kind(
                            ToastKind::Success,
                            &crate::localized_format!(
                                "已删除备份「{}」",
                                "Deleted backup “{}”",
                                file_name
                            ),
                            cx,
                        );
                        w.refresh_local_backup_list(cx);
                    }
                    Err(err) => {
                        let msg = crate::localized_format!(
                            "删除备份失败：{}",
                            "Deleting backup failed: {}",
                            crate::settings::diagnostic(&err.to_string())
                        );
                        w.show_toast_kind(ToastKind::Error, &msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn confirm_local_backup_restore(&mut self, cx: &mut Context<Self>) {
        if self.still_loading(cx) || self.store.file_task_busy() || current_busy(cx).is_some() {
            return;
        }
        let Some((dir, entry, restore_config)) = self.local_backup_mgr.as_mut().and_then(|mgr| {
            match mgr.pending.take() {
                Some(ManagerAction::ConfirmRestore {
                    entry,
                    restore_config,
                }) => Some((mgr.dir.clone(), entry, restore_config)),
                other => {
                    mgr.pending = other;
                    None
                }
            }
        }) else {
            return;
        };

        if !self.flush_all_unsaved(cx) {
            if let Some(mgr) = self.local_backup_mgr.as_mut() {
                mgr.pending = Some(ManagerAction::ConfirmRestore {
                    entry,
                    restore_config,
                });
            }
            self.show_toast_kind(
                ToastKind::Error,
                tr(
                    "还有未保存的文档，请先保存后再恢复备份",
                    "Unsaved changes remain; save them before restoring",
                ),
                cx,
            );
            cx.notify();
            return;
        }
        let peers = Self::other_workspaces(cx);
        for peer in &peers {
            if !peer.update(cx, |w, cx| w.flush_all_unsaved(cx)) {
                if let Some(mgr) = self.local_backup_mgr.as_mut() {
                    mgr.pending = Some(ManagerAction::ConfirmRestore {
                        entry,
                        restore_config,
                    });
                }
                self.show_toast_kind(
                    ToastKind::Error,
                    tr(
                        "其他窗口还有未保存的文档，请先保存后再恢复备份",
                        "Another window has unsaved changes; save them before restoring",
                    ),
                    cx,
                );
                cx.notify();
                return;
            }
        }
        self.settle_tree_writes(cx);
        for peer in &peers {
            peer.update(cx, |w, cx| w.settle_tree_writes(cx));
        }
        let _ = self.store.flush_view_state();

        let Some(task_guard) = self.store.begin_file_task() else {
            if let Some(mgr) = self.local_backup_mgr.as_mut() {
                mgr.pending = Some(ManagerAction::ConfirmRestore {
                    entry,
                    restore_config,
                });
            }
            cx.notify();
            return;
        };

        self.local_backup_mgr = None;
        set_busy(Some(BusyKind::Restore), cx);
        let busy_toast = tr("正在恢复本地备份…", "Restoring local backup…");
        self.show_toast_kind(ToastKind::Info, busy_toast, cx);

        let current_spaces = collect_spaces_from_store(&self.store);
        for (_, _, path, _) in self.store.top_folders() {
            crate::disk_watch::let_go(&path);
        }
        let archive_path = entry.path.clone();
        let file_name = entry.file_name.clone();
        let opts = LocalRestoreOptions {
            restore_config,
            create_safety_backup: true,
        };
        let mut guard_opt = Some(task_guard);

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    fdl_core::local_backup::restore_backup(
                        &archive_path,
                        &current_spaces,
                        Some(&dir),
                        opts,
                        env!("CARGO_PKG_VERSION"),
                    )
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                set_busy(None, cx);
                w.dismiss_progress(busy_toast, cx);
                match res {
                    Ok(report) => {
                        if restore_config && report.config_files_restored > 0 {
                            let old = prefs();
                            crate::settings::load();
                            let p = prefs();
                            crate::themes::load(
                                &p.theme_id(),
                                crate::themes::all_loaded(),
                                || cx.text_system().all_font_names(),
                            );
                            crate::settings::check_fonts(cx);
                            crate::shortcuts::init(cx);
                            crate::editor::emoji::reload();
                            crate::spelling::bump();
                            crate::board::library::reload(cx);
                            crate::settings::apply_reloaded(w, &old, cx);
                        }
                        if let Err(err) = w.store.reload_after_restore(report.folders_restored) {
                            crate::logging::write(&format!(
                                "reload stores after local backup restore failed: {err:#}"
                            ));
                        }
                        if !report.folders_restored && !w.store.is_fixed() {
                            let open_canons: std::collections::HashSet<PathBuf> = w
                                .store
                                .top_folders()
                                .into_iter()
                                .map(|(_, _, p, _)| {
                                    fdl_core::top_folders::plain(p.canonicalize().unwrap_or(p))
                                })
                                .collect();
                            for sp in &report.spaces {
                                if sp.restored_path.is_dir() {
                                    let canon = fdl_core::top_folders::plain(
                                        sp.restored_path
                                            .canonicalize()
                                            .unwrap_or_else(|_| sp.restored_path.clone()),
                                    );
                                    if !open_canons.contains(&canon) {
                                        let _ = w.store.add_folder(&sp.restored_path);
                                    }
                                }
                            }
                        }
                        w.reset_after_local_backup_restore(cx);
                        for peer in Self::other_workspaces(cx) {
                            peer.update(cx, |pw, cx| pw.reset_after_local_backup_restore(cx));
                        }
                        let _ = w.store.list();
                        w.tops_changed(cx);
                        drop(guard_opt.take());
                        reschedule(cx);

                        let mut toast = crate::design::Toast::new(
                            ToastKind::Success,
                            crate::localized_format!(
                                "已从「{}」恢复数据",
                                "Restored from “{}”",
                                file_name
                            ),
                        );
                        let desc = if let Some(safety_name) = report
                            .safety_backup_path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                        {
                            crate::localized_format!(
                                "已恢复 {} 个空间（{} 个文件），恢复前已自动安全备份到「{}」",
                                "Restored {} spaces ({} files); safety backup saved to “{}”",
                                report.spaces.len(),
                                report.total_files,
                                safety_name
                            )
                        } else {
                            crate::localized_format!(
                                "已恢复 {} 个空间（{} 个文件）",
                                "Restored {} spaces ({} files)",
                                report.spaces.len(),
                                report.total_files
                            )
                        };
                        toast = toast.description(desc);
                        w.show_toast_with(toast, cx);
                        cx.notify();
                    }
                    Err(err) => {
                        crate::disk_watch::look_again();
                        drop(guard_opt.take());
                        let msg = crate::localized_format!(
                            "恢复本地备份失败：{}",
                            "Restoring local backup failed: {}",
                            crate::settings::diagnostic(&err.to_string())
                        );
                        w.show_toast_kind(ToastKind::Error, &msg, cx);
                        cx.notify();
                    }
                }
            });
            drop(guard_opt.take());
        })
        .detach();
        cx.notify();
    }

    fn reset_after_local_backup_restore(&mut self, cx: &mut Context<Self>) {
        self.current = None;
        self.editor = None;
        self.editor_sub = None;
        self.unsaved = false;
        self.save_task = None;
        self.dirty_since = None;
        self.status = crate::app::SaveStatus::Idle;
        self.history = None;
        self.preview = None;
        self.version_rename = None;
        self.conflicts_for = None;
        self.folder_current = None;
        self.preloaded = None;
        self.opening = None;
        self.downloading = None;
        if self.view != View::Settings {
            self.view = View::Default;
        } else {
            self.settings_from = View::Default;
        }
        self.clear_all_tabs_for_restore();
        *self.search_cache.borrow_mut() = Default::default();
        self.history_retention_days = self.store.history_retention_days();
        cx.notify();
    }

    pub(crate) fn local_backup_section(&self, cx: &mut Context<Self>) -> Div {
        let g = geo();
        let p = prefs();
        let dir_str = p.local_backup_dir.trim().to_string();
        let has_dir = !dir_str.is_empty();
        let dir_path = PathBuf::from(&dir_str);
        let busy = current_busy(cx);
        let is_busy = busy.is_some();
        let is_backing_up = matches!(busy, Some(BusyKind::ManualBackup | BusyKind::AutoBackup));

        let drive_badge = has_dir
            .then(|| sync_drive_label(&dir_path))
            .flatten();
        let dir_desc: Option<SharedString> = if !has_dir {
            Some(
                tr(
                    "可指向 iCloud Drive、本地挂载 OneDrive、NAS 或外接硬盘目录。",
                    "Point to iCloud Drive, locally mounted OneDrive, NAS, or an external drive.",
                )
                .into(),
            )
        } else {
            drive_badge.map(|drive| {
                crate::localized_format!(
                    "已指向 {} 本地目录，备份完成后将由网盘客户端自动同步。",
                    "Pointed at a local {} folder; your drive client will sync completed backups automatically.",
                    drive
                )
                .into()
            })
        };

        let path_pill: AnyElement = if has_dir {
            let short = format_dir_display(&dir_path);
            let full = dir_str.clone();
            let reveal_path = dir_path.clone();
            div()
                .id("local-backup-dir-pill")
                .h(px(g.button_sm_h))
                .max_w(px(210.))
                .px(px(10.))
                .rounded(px(g.field_sm_r))
                .border_1()
                .border_color(color::border())
                .bg(color::muted())
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_control()
                .hover(|s| s.border_color(color::ring()))
                .tip(&full, None)
                .child(icon("folder", 14., color::muted_foreground()))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(settings_secondary_px()))
                        .text_color(color::foreground())
                        .child(crate::ui::ui_text(short)),
                )
                .on_click(cx.listener(move |w, _, _, cx| w.reveal_data_dir(&reveal_path, cx)))
                .into_any_element()
        } else {
            div()
                .h(px(g.button_sm_h))
                .px(px(10.))
                .rounded(px(g.field_sm_r))
                .border_1()
                .border_color(color::border())
                .bg(color::muted_half())
                .flex()
                .items_center()
                .text_size(px(settings_secondary_px()))
                .text_color(color::muted_foreground())
                .child(tr("未设置", "Not set"))
                .into_any_element()
        };

        let dir_controls = div()
            .flex_none()
            .max_w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(path_pill)
            .child(
                Button::outline("local-backup-browse")
                    .sized(ButtonSize::Sm)
                    .icon("folder-open")
                    .label(tr("浏览", "Browse"))
                    .disabled(is_busy)
                    .on_click(cx.listener(|w, _, window, cx| w.pick_local_backup_dir(false, window, cx))),
            )
            .child(
                Button::destructive("local-backup-clear")
                    .sized(ButtonSize::Sm)
                    .icon("bin")
                    .label(tr("清除", "Clear"))
                    .disabled(!has_dir || is_busy)
                    .on_click(cx.listener(|w, _, _, cx| w.clear_local_backup_dir(cx))),
            );

        let action_desc: SharedString = if p.local_backup_last_at > 0 {
            crate::localized_format!(
                "包含全部笔记空间与非敏感应用配置 · 上次备份：{}",
                "Includes all note spaces and app settings · Last backup: {}",
                crate::ui::format_time(p.local_backup_last_at)
            )
            .into()
        } else {
            tr(
                "包含全部笔记空间与非敏感应用配置；恢复前会自动备份当前数据。",
                "Includes all note spaces and app settings; creates a safety backup before restoring.",
            )
            .into()
        };

        let action_controls = div()
            .flex_none()
            .max_w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .when(is_backing_up, |d| {
                d.child(Spinner::new(14.).id("local-backup-spin"))
            })
            .child(
                Button::outline("local-backup-now")
                    .sized(ButtonSize::Sm)
                    .icon("box")
                    .label(if is_backing_up {
                        tr("正在备份…", "Backing up…")
                    } else {
                        tr("本地备份", "Back up now")
                    })
                    .disabled(is_busy)
                    .on_click(cx.listener(|w, _, window, cx| w.trigger_manual_local_backup(window, cx))),
            )
            .child(
                Button::outline("local-backup-manage")
                    .sized(ButtonSize::Sm)
                    .icon("folder")
                    .label(tr("备份文件管理", "Manage backups"))
                    .disabled(is_busy)
                    .on_click(cx.listener(|w, _, _, cx| w.open_local_backup_manager(cx))),
            );

        let interval_labels: Vec<&'static str> =
            INTERVAL_HOURS.iter().map(|&h| interval_label(h)).collect();
        let interval_sel = interval_index(p.local_backup_interval_hours);
        let interval_select = self.select(
            "local-backup-interval",
            interval_labels,
            interval_sel,
            |w, i, cx| {
                let hours = INTERVAL_HOURS.get(i).copied().unwrap_or(0);
                w.set_pref(|p| p.local_backup_interval_hours = hours, cx);
                reschedule(cx);
            },
            cx,
        );

        let max_labels: Vec<SharedString> = MAX_COUNTS
            .iter()
            .map(|&n| {
                if n == 0 {
                    tr("无限制", "Unlimited").into()
                } else {
                    n.to_string().into()
                }
            })
            .collect();
        let max_sel = max_count_index(p.local_backup_max_count);
        let max_select = self.select(
            "local-backup-max-count",
            max_labels,
            max_sel,
            |w, i, cx| {
                let count = MAX_COUNTS.get(i).copied().unwrap_or(0);
                w.set_pref(|p| p.local_backup_max_count = count, cx);
            },
            cx,
        );

        let rows = vec![
            row(tr("备份目录", "Backup directory"), dir_desc, dir_controls).into_any_element(),
            row(
                tr("数据备份与恢复", "Backup & restore"),
                Some(action_desc),
                action_controls,
            )
            .into_any_element(),
            row(
                tr("自动备份", "Auto backup"),
                Some(
                    tr(
                        "按设定间隔在后台自动执行本地备份。",
                        "Automatically back up locally in the background on a schedule.",
                    )
                    .into(),
                ),
                interval_select,
            )
            .into_any_element(),
            row(
                tr("最大备份数", "Max backups"),
                Some(
                    tr(
                        "自动或手动备份超过上限时自动删除最旧的备份，无限制时不删除。",
                        "Deletes the oldest backup when the limit is exceeded; keeps all when unlimited.",
                    )
                    .into(),
                ),
                max_select,
            )
            .into_any_element(),
        ];

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(g.label_gap))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(caption(tr("本地备份", "Local backup")))
                    .child(
                        div()
                            .px(px(4.))
                            .text_size(px(settings_secondary_px()))
                            .line_height(px(settings_secondary_lh()))
                            .text_color(color::muted_foreground())
                            .child(crate::ui::ui_para(SharedString::from(tr(
                                "将所有笔记空间与应用配置打包备份到指定目录（支持 iCloud Drive、本地挂载 OneDrive 等网盘目录）。",
                                "Pack all note spaces and app settings into a local folder (supports iCloud Drive, locally mounted OneDrive, and other local cloud drives).",
                            )))),
                    ),
            )
            .child(group("local-backup-card", None, rows))
    }

    pub(crate) fn render_local_backup_manager(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mgr = self.local_backup_mgr.as_ref()?;
        let g = geo();
        let busy = current_busy(cx).is_some();
        let max_count = prefs().local_backup_max_count;
        let ws_esc = cx.entity().downgrade();

        match &mgr.pending {
            Some(ManagerAction::ConfirmRestore {
                entry,
                restore_config,
            }) => {
                let restore_config = *restore_config;
                let ws_enter = ws_esc.clone();
                let time_str = format_backup_datetime(entry.created_at);
                let size_str = crate::cloud::ui::size(entry.archive_bytes);
                let trigger_badge = match entry.trigger {
                    Some(BackupTrigger::Manual) => tr("手动", "Manual"),
                    Some(BackupTrigger::Auto) => tr("自动", "Auto"),
                    None => tr("未知", "Unknown"),
                };
                let stats = crate::localized_format!(
                    "{} 个空间 · {} 个文件 · {}",
                    "{} spaces · {} files · {}",
                    entry.space_count,
                    entry.file_count,
                    size_str
                );
                let dialog = Dialog::new("local-backup-restore-confirm")
                    .keys(
                        &self.dialog_focus,
                        move |_, cx| {
                            let _ = ws_esc.update(cx, |w, cx| w.close_local_backup_manager_escape(cx));
                        },
                        Some(move |_: &mut Window, cx: &mut App| {
                            let _ = ws_enter.update(cx, |w, cx| w.confirm_local_backup_restore(cx));
                        }),
                    )
                    .w(px(520.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .closable(cx.listener(|w, _, _, cx| {
                        w.local_backup_mgr = None;
                        cx.notify();
                    }))
                    .title(tr("恢复本地备份", "Restore Local Backup"))
                    .description(tr(
                        "将使用所选备份覆盖对应的笔记空间。恢复前会自动将当前数据安全备份，避免意外丢失。",
                        "Selected backup will overwrite matching note spaces. A safety backup of your current data will be created automatically first.",
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w_full()
                                    .p(px(12.))
                                    .rounded(px(g.field_r))
                                    .border_1()
                                    .border_color(color::border())
                                    .bg(color::muted_half())
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_size(px(settings_primary_px()))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .font_features(crate::design::text::tabular_nums())
                                                    .text_color(color::foreground())
                                                    .child(time_str),
                                            )
                                            .child(Badge::new(trigger_badge)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(settings_secondary_px()))
                                            .text_color(color::muted_foreground())
                                            .child(stats),
                                    )
                                    .when(!entry.space_names.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.))
                                                .children(entry.space_names.iter().cloned().map(Badge::new)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(g.text_xs))
                                            .text_color(color::muted_foreground())
                                            .truncate()
                                            .child(crate::ui::ui_text(entry.file_name.clone())),
                                    ),
                            )
                            .when(entry.has_config, |d| {
                                d.child(
                                    div()
                                        .id("local-backup-restore-config-opt")
                                        .w_full()
                                        .px(px(12.))
                                        .py(px(10.))
                                        .rounded(px(g.field_r))
                                        .border_1()
                                        .border_color(if restore_config {
                                            color::primary()
                                        } else {
                                            color::border()
                                        })
                                        .when(restore_config, |d| d.bg(color::accent()))
                                        .cursor_control()
                                        .hover(|s| s.border_color(color::ring()))
                                        .flex()
                                        .items_start()
                                        .gap(px(10.))
                                        .child(div().pt(px(2.)).child(Checkbox::new(restore_config)))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.))
                                                .child(
                                                    div()
                                                        .text_size(px(theme::ui_font()))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(color::foreground())
                                                        .child(tr("同时恢复应用配置", "Also restore app settings")),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(theme::ui_font_small()))
                                                        .line_height(px(theme::ui_font_small() + 5.))
                                                        .text_color(color::muted_foreground())
                                                        .child(tr(
                                                            "恢复偏好设置、主题、快捷键和空间列表；不会覆盖同步凭据，并在需要时保留当前备份目录。",
                                                            "Restores preferences, themes, shortcuts, and spaces; sync credentials are never overwritten and your current backup folder is preserved if needed.",
                                                        )),
                                                ),
                                        )
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            if let Some(mgr) = w.local_backup_mgr.as_mut()
                                                && let Some(ManagerAction::ConfirmRestore {
                                                    restore_config,
                                                    ..
                                                }) = mgr.pending.as_mut()
                                            {
                                                *restore_config = !*restore_config;
                                                cx.notify();
                                            }
                                        })),
                                )
                            }),
                    )
                    .footer(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::outline("local-backup-restore-back")
                                    .label(tr("返回", "Back"))
                                    .min_w(px(80.))
                                    .on_click(cx.listener(|w, _, _, cx| {
                                        if let Some(mgr) = w.local_backup_mgr.as_mut() {
                                            mgr.pending = None;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::primary("local-backup-restore-ok")
                                    .label(tr("确认恢复", "Confirm Restore"))
                                    .min_w(px(104.))
                                    .disabled(busy)
                                    .autofocus()
                                    .on_click(cx.listener(|w, _, _, cx| {
                                        w.confirm_local_backup_restore(cx)
                                    })),
                            ),
                    );
                return Some(
                    deferred(
                        scrim()
                            .id("local-backup-manager-mask")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|w, _, _, cx| {
                                    cx.stop_propagation();
                                    w.close_local_backup_manager_escape(cx);
                                }),
                            )
                            .child(dialog),
                    )
                    .with_priority(3)
                    .into_any_element(),
                );
            }
            Some(ManagerAction::ConfirmDelete { entry }) => {
                let ws_enter = ws_esc.clone();
                let time_str = format_backup_datetime(entry.created_at);
                let size_str = crate::cloud::ui::size(entry.archive_bytes);
                let dialog = Dialog::new("local-backup-delete-confirm")
                    .keys(
                        &self.dialog_focus,
                        move |_, cx| {
                            let _ = ws_esc.update(cx, |w, cx| w.close_local_backup_manager_escape(cx));
                        },
                        Some(move |_: &mut Window, cx: &mut App| {
                            let _ = ws_enter.update(cx, |w, cx| w.confirm_local_backup_delete(cx));
                        }),
                    )
                    .w(px(460.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .closable(cx.listener(|w, _, _, cx| {
                        w.local_backup_mgr = None;
                        cx.notify();
                    }))
                    .title(tr("删除备份文件", "Delete Backup"))
                    .description(crate::localized_format!(
                        "确定要永久删除备份「{}」吗？删除后无法撤销。",
                        "Permanently delete backup “{}”? This cannot be undone.",
                        entry.file_name
                    ))
                    .child(
                        div()
                            .w_full()
                            .p(px(12.))
                            .rounded(px(g.field_r))
                            .border_1()
                            .border_color(color::border())
                            .bg(color::muted_half())
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(settings_primary_px()))
                                    .font_weight(FontWeight::MEDIUM)
                                    .font_features(crate::design::text::tabular_nums())
                                    .text_color(color::foreground())
                                    .child(format!("{time_str} · {size_str}")),
                            )
                            .when(entry.valid, |d| {
                                d.child(
                                    div()
                                        .text_size(px(settings_secondary_px()))
                                        .text_color(color::muted_foreground())
                                        .child(crate::localized_format!(
                                            "{} 个空间 · {} 个文件",
                                            "{} spaces · {} files",
                                            entry.space_count,
                                            entry.file_count
                                        )),
                                )
                            }),
                    )
                    .footer(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                Button::outline("local-backup-delete-back")
                                    .label(tr("返回", "Back"))
                                    .min_w(px(80.))
                                    .on_click(cx.listener(|w, _, _, cx| {
                                        if let Some(mgr) = w.local_backup_mgr.as_mut() {
                                            mgr.pending = None;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::destructive("local-backup-delete-ok")
                                    .label(tr("确认删除", "Delete"))
                                    .min_w(px(96.))
                                    .disabled(busy)
                                    .autofocus()
                                    .on_click(cx.listener(|w, _, _, cx| {
                                        w.confirm_local_backup_delete(cx)
                                    })),
                            ),
                    );
                return Some(
                    deferred(
                        scrim()
                            .id("local-backup-manager-mask")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|w, _, _, cx| {
                                    cx.stop_propagation();
                                    w.close_local_backup_manager_escape(cx);
                                }),
                            )
                            .child(dialog),
                    )
                    .with_priority(3)
                    .into_any_element(),
                );
            }
            None => {}
        }

        let dir_short = format_dir_display(&mgr.dir);
        let dir_full = mgr.dir.to_string_lossy().into_owned();
        let dir_reveal = mgr.dir.clone();
        let count_text = if max_count > 0 {
            crate::localized_format!(
                "共 {} 份（上限 {}）",
                "{} backups (max {})",
                mgr.entries.len(),
                max_count
            )
        } else {
            crate::localized_count!(
                mgr.entries.len(),
                "共 {} 份",
                "{} backup",
                "{} backups",
                mgr.entries.len()
            )
        };

        let toolbar = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("local-backup-mgr-dir")
                            .min_w_0()
                            .max_w(px(240.))
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(g.field_sm_r))
                            .bg(color::muted())
                            .border_1()
                            .border_color(color::border())
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .tip(&dir_full, None)
                            .child(icon("folder", 13., color::muted_foreground()))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(g.text_xs))
                                    .text_color(color::foreground())
                                    .child(crate::ui::ui_text(dir_short)),
                            ),
                    )
                    .when(!mgr.loading && mgr.error.is_none(), |d| {
                        d.child(Badge::new(count_text))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        Button::ghost("local-backup-mgr-refresh")
                            .sized(ButtonSize::Sm)
                            .icon("sync-ring")
                            .tip(tr("刷新", "Refresh"), None)
                            .disabled(mgr.loading || busy)
                            .on_click(cx.listener(|w, _, _, cx| w.refresh_local_backup_list(cx))),
                    )
                    .child(
                        Button::outline("local-backup-mgr-open-dir")
                            .sized(ButtonSize::Sm)
                            .icon("folder-open")
                            .label(tr("打开目录", "Open folder"))
                            .on_click(cx.listener(move |w, _, _, cx| {
                                w.reveal_data_dir(&dir_reveal, cx)
                            })),
                    )
                    .child(
                        Button::primary("local-backup-mgr-backup-now")
                            .sized(ButtonSize::Sm)
                            .icon("box")
                            .label(tr("立即备份", "Back up now"))
                            .disabled(busy)
                            .on_click(cx.listener(|w, _, window, cx| {
                                w.trigger_manual_local_backup(window, cx)
                            })),
                    ),
            );

        let body: AnyElement = if mgr.loading {
            div()
                .w_full()
                .h(px(160.))
                .rounded(px(g.field_r))
                .border_1()
                .border_color(color::border())
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(settings_secondary_px()))
                .text_color(color::muted_foreground())
                .child(Spinner::new(14.).id("local-backup-mgr-spin"))
                .child(tr("正在读取备份列表…", "Loading backups…"))
                .into_any_element()
        } else if let Some(err) = &mgr.error {
            Notice::new(err.clone())
                .title(tr("读取备份目录失败", "Couldn't read backup folder"))
                .action(
                    Button::outline("local-backup-mgr-retry")
                        .sized(ButtonSize::Sm)
                        .label(tr("重试", "Retry"))
                        .on_click(cx.listener(|w, _, _, cx| w.refresh_local_backup_list(cx))),
                )
                .into_any_element()
        } else if mgr.entries.is_empty() {
            div()
                .w_full()
                .h(px(160.))
                .px(px(20.))
                .rounded(px(g.field_r))
                .border_1()
                .border_color(color::border())
                .bg(color::muted_half())
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(icon("box", 24., color::muted_foreground()))
                .child(
                    div()
                        .text_size(px(settings_primary_px()))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color::foreground())
                        .child(tr("还没有备份文件", "No backups yet")),
                )
                .child(
                    div()
                        .text_size(px(settings_secondary_px()))
                        .text_color(color::muted_foreground())
                        .child(tr(
                            "点击上方「立即备份」即可在当前目录生成第一份完整备份。",
                            "Click “Back up now” above to create your first full backup in this folder.",
                        )),
                )
                .into_any_element()
        } else {
            let n = mgr.entries.len();
            let mut list_content = div().w_full().flex().flex_col();
            for (idx, entry) in mgr.entries.iter().enumerate() {
                let time_str = format_backup_datetime(entry.created_at);
                let size_str = crate::cloud::ui::size(entry.archive_bytes);
                let detail_line = if entry.valid {
                    let base = crate::localized_format!(
                        "{} 个空间 · {} 个文件",
                        "{} spaces · {} files",
                        entry.space_count,
                        entry.file_count
                    );
                    if entry.space_names.is_empty() {
                        base
                    } else {
                        format!("{base} · {}", entry.space_names.join(", "))
                    }
                } else {
                    entry
                        .error
                        .clone()
                        .unwrap_or_else(|| tr("备份文件已损坏或格式不受支持", "Corrupted or unsupported backup file").to_string())
                };

                let entry_restore = entry.clone();
                let entry_delete = entry.clone();
                let reveal_file = entry.path.clone();

                let badge_el: AnyElement = if !entry.valid {
                    div()
                        .h(px(g.badge_h))
                        .px(px(g.badge_px))
                        .rounded(px(g.badge_r))
                        .bg(color::destructive_soft())
                        .flex()
                        .items_center()
                        .text_size(px(g.text_xs))
                        .text_color(color::destructive())
                        .child(tr("文件异常", "Invalid"))
                        .into_any_element()
                } else {
                    let lbl = match entry.trigger {
                        Some(BackupTrigger::Manual) => tr("手动", "Manual"),
                        Some(BackupTrigger::Auto) => tr("自动", "Auto"),
                        None => tr("备份", "Backup"),
                    };
                    Badge::new(lbl).into_any_element()
                };

                let row_el = div()
                    .w_full()
                    .px(px(14.))
                    .py(px(11.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(settings_primary_px()))
                                            .line_height(px(settings_primary_lh()))
                                            .font_weight(FontWeight::MEDIUM)
                                            .font_features(crate::design::text::tabular_nums())
                                            .text_color(color::foreground())
                                            .child(time_str),
                                    )
                                    .child(badge_el)
                                    .child(
                                        div()
                                            .text_size(px(g.text_xs))
                                            .font_features(crate::design::text::tabular_nums())
                                            .text_color(color::muted_foreground())
                                            .child(size_str),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(settings_secondary_px()))
                                    .line_height(px(settings_secondary_lh()))
                                    .text_color(if entry.valid {
                                        color::muted_foreground()
                                    } else {
                                        color::destructive()
                                    })
                                    .child(crate::ui::ui_text(detail_line)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(g.text_xs))
                                    .text_color(color::muted_foreground())
                                    .child(crate::ui::ui_text(entry.file_name.clone())),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                Button::outline(SharedString::from(format!(
                                    "local-backup-row-restore-{idx}"
                                )))
                                .sized(ButtonSize::Sm)
                                .icon("restore")
                                .label(tr("恢复", "Restore"))
                                .disabled(!entry.valid || busy)
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    if let Some(mgr) = w.local_backup_mgr.as_mut() {
                                        mgr.pending = Some(ManagerAction::ConfirmRestore {
                                            entry: entry_restore.clone(),
                                            restore_config: true,
                                        });
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(
                                Button::ghost(SharedString::from(format!(
                                    "local-backup-row-reveal-{idx}"
                                )))
                                .sized(ButtonSize::Sm)
                                .icon("folder-open")
                                .tip(crate::local_folders::show_in_files(), None)
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    w.reveal_data_dir(&reveal_file, cx)
                                })),
                            )
                            .child(
                                Button::destructive(SharedString::from(format!(
                                    "local-backup-row-delete-{idx}"
                                )))
                                .sized(ButtonSize::Sm)
                                .icon("bin")
                                .label(tr("删除", "Delete"))
                                .disabled(busy)
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    if let Some(mgr) = w.local_backup_mgr.as_mut() {
                                        mgr.pending = Some(ManagerAction::ConfirmDelete {
                                            entry: entry_delete.clone(),
                                        });
                                        cx.notify();
                                    }
                                })),
                            ),
                    );
                list_content = list_content.child(row_el);
                if idx + 1 < n {
                    list_content = list_content.child(crate::design::Separator::new());
                }
            }

            div()
                .relative()
                .w_full()
                .rounded(px(g.field_r))
                .border_1()
                .border_color(color::border())
                .bg(color::card())
                .overflow_hidden()
                .child(
                    div()
                        .id("local-backup-mgr-scroll")
                        .w_full()
                        .max_h(px(360.))
                        .overflow_y_scroll()
                        .track_scroll(&mgr.scroll)
                        .child(list_content),
                )
                .child(crate::design::scroll::bar(
                    "local-backup-mgr-scroll",
                    &mgr.scroll,
                    g.field_r,
                ))
                .into_any_element()
        };

        let dialog = Dialog::new("local-backup-manager-dialog")
            .keys(
                &self.dialog_focus,
                move |_, cx| {
                    let _ = ws_esc.update(cx, |w, cx| w.close_local_backup_manager_escape(cx));
                },
                None::<fn(&mut Window, &mut App)>,
            )
            .w(px(640.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(cx.listener(|w, _, _, cx| {
                w.local_backup_mgr = None;
                cx.notify();
            }))
            .title(tr("备份文件管理", "Manage Backups"))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(toolbar)
                    .child(body),
            )
            .footer(
                div().flex().justify_end().child(
                    Button::outline("local-backup-mgr-close")
                        .label(tr("关闭", "Close"))
                        .min_w(px(80.))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.local_backup_mgr = None;
                            cx.notify();
                        })),
                ),
            );

        Some(
            deferred(
                scrim()
                    .id("local-backup-manager-mask")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, _, cx| {
                            cx.stop_propagation();
                            w.local_backup_mgr = None;
                            cx.notify();
                        }),
                    )
                    .child(dialog),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{interval_index, is_auto_backup_due, max_count_index, max_count_option};

    #[test]
    fn auto_backup_due_checks_dir_interval_and_elapsed_time() {
        assert!(!is_auto_backup_due("", 1, 0, 10_000));
        assert!(!is_auto_backup_due("   ", 24, 0, 100_000));
        assert!(!is_auto_backup_due("/tmp/backups", 0, 0, 100_000));
        assert!(is_auto_backup_due("/tmp/backups", 1, 0, 3_600));
        assert!(!is_auto_backup_due("/tmp/backups", 1, 10_000, 13_599));
        assert!(is_auto_backup_due("/tmp/backups", 1, 10_000, 13_600));
        assert!(is_auto_backup_due("/tmp/backups", 24, 1_000, 1_000 + 86_400));
        assert!(!is_auto_backup_due("/tmp/backups", 24, 20_000, 10_000));
    }

    #[test]
    fn dropdown_indices_and_max_count_option_map_cleanly() {
        assert_eq!(interval_index(0), 0);
        assert_eq!(interval_index(1), 1);
        assert_eq!(interval_index(6), 2);
        assert_eq!(interval_index(12), 3);
        assert_eq!(interval_index(24), 4);
        assert_eq!(interval_index(72), 5);
        assert_eq!(interval_index(168), 6);
        assert_eq!(interval_index(999), 0);

        assert_eq!(max_count_index(0), 0);
        assert_eq!(max_count_index(3), 1);
        assert_eq!(max_count_index(10), 3);
        assert_eq!(max_count_index(100), 7);
        assert_eq!(max_count_index(42), 0);

        assert_eq!(max_count_option(0), None);
        assert_eq!(max_count_option(5), Some(5));
    }

    #[test]
    fn preferences_default_and_backward_compat_deserialization() {
        let legacy: crate::settings::Preferences =
            serde_json::from_str(r#"{"language":"zh","vim":true}"#).unwrap();
        assert_eq!(legacy.local_backup_dir, "");
        assert_eq!(legacy.local_backup_interval_hours, 0);
        assert_eq!(legacy.local_backup_max_count, 0);
        assert_eq!(legacy.local_backup_last_at, 0);
        assert_eq!(max_count_option(legacy.local_backup_max_count), None);
    }
}
