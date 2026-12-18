use crate::app::Workspace;
use crate::design::{Badge, Button, Checkbox, Dialog, Pointer, color, geo, scrim};
use crate::settings::tr;
use crate::theme;
use crate::ui::ToastKind;
use fdl_core::app_backup::{BundleSummary, ImportOptions};
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;

pub struct ImportDialog {
    pub path: PathBuf,
    pub summary: BundleSummary,
    pub include_folders: bool,
}

fn downloads_dir() -> PathBuf {
    dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default()
}

fn save_bundle_path(cx: &mut App) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    let picked = crate::devtools::take_pick().and_then(|p| p.into_iter().next());
    let name = fdl_core::app_backup::default_export_filename();
    let dir = downloads_dir();
    let prompt = picked.is_none().then(|| cx.prompt_for_new_path(&dir, Some(&name)));
    async move {
        match prompt {
            Some(p) => p.await.ok().and_then(Result::ok).flatten(),
            None => picked,
        }
    }
}

fn open_bundle_path(cx: &mut App) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    let picked = crate::devtools::take_pick().and_then(|p| p.into_iter().next());
    let prompt = picked.is_none().then(|| cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(tr("导入应用数据", "Import App Data").into()),
        extensions: Some(vec!["zip".into()]),
    }));
    async move {
        match prompt {
            Some(p) => p.await.ok().and_then(Result::ok).flatten().and_then(|v| v.into_iter().next()),
            None => picked,
        }
    }
}

impl Workspace {
    pub(crate) fn export_app_data_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) || self.store.file_task_busy() { return }
        let path = save_bundle_path(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(mut out) = path.await else { return };
            if out.extension().is_none_or(|e| !e.eq_ignore_ascii_case("zip")) { out.set_extension("zip"); }
            let busy = tr("正在导出应用数据…", "Exporting app data…");
            let _ = this.update(cx, |w, cx| w.show_toast_kind(ToastKind::Info, busy, cx));
            let target = out.clone();
            let done = cx.background_spawn(async move { fdl_core::app_backup::export_bundle(&target, env!("CARGO_PKG_VERSION")) }).await;
            let _ = this.update(cx, |w, cx| {
                w.dismiss_progress(busy, cx);
                match done {
                    Ok(report) => {
                        let file = report.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let count = report.files;
                        let mut t = crate::design::Toast::new(
                            ToastKind::Success,
                            crate::localized_format!("已导出应用数据到「{}」", "Exported app data to “{}”", file),
                        ).description(crate::localized_count!(
                            count,
                            "已打包 {} 个配置文件，不包含笔记内容和同步凭据",
                            "Packed {} configuration file (notes and sync credentials excluded)",
                            "Packed {} configuration files (notes and sync credentials excluded)",
                            count
                        ));
                        if crate::local_folders::can_reveal() {
                            let zip = report.path.clone();
                            t = t.action(crate::local_folders::show_in_files(), move |_, cx| cx.reveal_path(&zip));
                        }
                        w.show_toast_with(t, cx);
                    }
                    Err(err) => {
                        let msg = crate::localized_format!("导出应用数据失败：{}", "Exporting app data failed: {}", crate::settings::diagnostic(&err.to_string()));
                        w.show_toast_kind(ToastKind::Error, &msg, cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn import_app_data_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) || self.store.file_task_busy() { return }
        let path = open_bundle_path(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(file) = path.await else { return };
            let probe = file.clone();
            let inspected = cx.background_spawn(async move { fdl_core::app_backup::inspect_bundle(&probe) }).await;
            let _ = this.update(cx, |w, cx| match inspected {
                Ok(summary) => {
                    let include_folders = summary.folder_count > 0 && summary.missing_folders == 0;
                    w.app_import = Some(ImportDialog { path: file, summary, include_folders });
                    cx.notify();
                }
                Err(err) => {
                    let msg = crate::localized_format!("无法读取备份文件：{}", "Couldn't read backup file: {}", crate::settings::diagnostic(&err.to_string()));
                    w.show_toast_kind(ToastKind::Error, &msg, cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn confirm_app_data_import(&mut self, cx: &mut Context<Self>) {
        if self.still_loading(cx) || self.store.file_task_busy() { return }
        let Some(dlg) = self.app_import.take() else { return };
        let restore_folders = dlg.include_folders && dlg.summary.folder_count > 0 && !self.store.is_fixed();
        if restore_folders {
            if !self.flush_all_unsaved(cx) {
                self.app_import = Some(dlg);
                self.show_toast_kind(ToastKind::Error, tr("还有未保存的文档，请先保存后再恢复文件夹列表", "Unsaved changes remain; save them before restoring the folder list"), cx);
                cx.notify();
                return;
            }
            let peers = Self::other_workspaces(cx);
            for peer in &peers {
                if !peer.update(cx, |w, cx| w.flush_all_unsaved(cx)) {
                    self.app_import = Some(dlg);
                    self.show_toast_kind(ToastKind::Error, tr("其他窗口还有未保存的文档，请先保存后再恢复文件夹列表", "Another window has unsaved changes; save them before restoring the folder list"), cx);
                    cx.notify();
                    return;
                }
            }
            self.settle_tree_writes(cx);
            for peer in &peers { peer.update(cx, |w, cx| w.settle_tree_writes(cx)); }
            let _ = self.store.flush_view_state();
        }
        let task_guard = if restore_folders {
            let Some(g) = self.store.begin_file_task() else {
                self.app_import = Some(dlg);
                cx.notify();
                return;
            };
            Some(g)
        } else { None };
        let busy = tr("正在导入应用数据…", "Importing app data…");
        self.show_toast_kind(ToastKind::Info, busy, cx);
        let path = dlg.path.clone();
        let opts = ImportOptions { include_folders: restore_folders };
        let mut task_guard_opt = task_guard;
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move {
                fdl_core::app_backup::import_bundle(&path, opts, env!("CARGO_PKG_VERSION"))
            }).await;
            let _ = this.update(cx, |w, cx| {
                w.dismiss_progress(busy, cx);
                match res {
                    Ok(report) => {
                        let old = crate::settings::prefs();
                        crate::settings::load();
                        let p = crate::settings::prefs();
                        crate::themes::load(&p.theme_id(), crate::themes::all_loaded(), || cx.text_system().all_font_names());
                        crate::settings::check_fonts(cx);
                        crate::shortcuts::init(cx);
                        crate::editor::emoji::reload();
                        crate::spelling::bump();
                        crate::board::library::reload(cx);
                        crate::settings::apply_reloaded(w, &old, cx);
                        if report.folders_restored && !w.store.is_fixed() && let Ok(true) = w.store.reload_folders_from_disk() {
                            let _ = w.store.list();
                            *w.search_cache.borrow_mut() = Default::default();
                            w.history_retention_days = w.store.history_retention_days();
                            for peer in Self::other_workspaces(cx) {
                                peer.update(cx, |pw, _| {
                                    *pw.search_cache.borrow_mut() = Default::default();
                                    pw.history_retention_days = pw.store.history_retention_days();
                                });
                            }
                            w.tops_changed(cx);
                        }
                        drop(task_guard_opt.take());
                        let mut t = crate::design::Toast::new(
                            ToastKind::Success,
                            tr("已导入应用数据", "Imported app data"),
                        );
                        if let Some(bak) = report.backup_path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()) {
                            t = t.description(crate::localized_format!("导入前已自动备份当前配置到「{}」", "Backed up current settings to “{}” first", bak));
                        }
                        w.show_toast_with(t, cx);
                        cx.notify();
                    }
                    Err(err) => {
                        drop(task_guard_opt.take());
                        let msg = crate::localized_format!("导入应用数据失败：{}", "Importing app data failed: {}", crate::settings::diagnostic(&err.to_string()));
                        w.show_toast_kind(ToastKind::Error, &msg, cx);
                        cx.notify();
                    }
                }
            });
            drop(task_guard_opt.take());
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_app_import_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dlg = self.app_import.as_ref()?;
        let g = geo();
        let file = dlg.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let s = &dlg.summary;
        let mut tags: Vec<SharedString> = vec![];
        if s.has_preferences { tags.push(tr("偏好设置", "Preferences").into()); }
        if s.has_shortcuts { tags.push(tr("快捷键", "Shortcuts").into()); }
        if s.theme_count > 0 {
            let n = s.theme_count;
            tags.push(crate::localized_count!(n, "{} 个主题", "{} theme", "{} themes", n).into());
        }
        if s.has_spelling_words { tags.push(tr("词典", "Dictionary").into()); }
        if s.has_emoji { tags.push(tr("常用表情与高亮块", "Emoji & callouts").into()); }
        if s.has_board_library { tags.push(tr("画板素材库", "Board library").into()); }
        if s.has_layout || s.has_folder_views { tags.push(tr("窗口与侧栏状态", "Window & layout state").into()); }
        if s.has_avatar { tags.push(tr("个人资料", "Profile").into()); }
        if s.folder_count > 0 {
            let n = s.folder_count;
            tags.push(crate::localized_count!(n, "{} 个文件夹配置", "{} folder entry", "{} folder entries", n).into());
        }
        let date_str = (s.exported_at > 0).then(|| {
            let (y, m, d, ..) = fdl_core::time::civil(s.exported_at);
            format!("{y:04}-{m:02}-{d:02}")
        });
        let meta_desc = match (!s.app_version.is_empty(), date_str) {
            (true, Some(at)) => crate::localized_format!("备份文件「{}」（v{}，{}）。导入前会自动备份你当前的设置。", "Backup “{}” (v{}, {}). Your current settings will be backed up automatically before applying.", file, s.app_version, at),
            _ => crate::localized_format!("备份文件「{}」。导入前会自动备份你当前的设置。", "Backup “{}”. Your current settings will be backed up automatically before applying.", file),
        };
        let can_restore_folders = s.folder_count > 0 && !self.store.is_fixed();
        let include_folders = dlg.include_folders;
        let folder_count = s.folder_count;
        let ws_esc = cx.entity().downgrade();
        let ws_enter = ws_esc.clone();
        let dialog = Dialog::new("app-import-dialog")
            .keys(
                &self.dialog_focus,
                move |_, cx| { let _ = ws_esc.update(cx, |w, cx| { w.app_import = None; cx.notify(); }); },
                Some(move |_: &mut Window, cx: &mut App| { let _ = ws_enter.update(cx, |w, cx| w.confirm_app_data_import(cx)); }),
            )
            .w(px(480.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(cx.listener(|w, _, _, cx| { w.app_import = None; cx.notify(); }))
            .title(tr("导入应用数据", "Import App Data"))
            .description(meta_desc)
            .child(div().flex().flex_col().gap(px(12.))
                .child(div().flex().flex_col().gap(px(6.))
                    .child(div().text_size(px(theme::ui_font_small())).font_weight(FontWeight::MEDIUM).text_color(color::muted_foreground())
                        .child(tr("备份包含以下配置项：", "Included in this backup:")))
                    .child(div().flex().flex_wrap().gap(px(6.)).children(tags.into_iter().map(Badge::new))))
                .when(can_restore_folders, |d| {
                    let detail = crate::localized_count!(
                        folder_count,
                        "包含 {} 个空间路径与外观样式；仅在目录路径一致的电脑上建议勾选。",
                        "Includes {} space path and appearance settings; recommended only when paths match on this computer.",
                        "Includes {} space paths and appearance settings; recommended only when paths match on this computer.",
                        folder_count
                    );
                    d.child(div().id("app-import-folders-opt").w_full().px(px(12.)).py(px(10.)).rounded(px(g.field_r)).border_1()
                        .border_color(if include_folders { color::primary() } else { color::border() })
                        .when(include_folders, |d| d.bg(color::accent()))
                        .cursor_control().hover(|s| s.border_color(color::ring()))
                        .flex().items_start().gap(px(10.))
                        .child(div().pt(px(2.)).child(Checkbox::new(include_folders)))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                            .child(div().text_size(px(theme::ui_font())).font_weight(FontWeight::MEDIUM).text_color(color::foreground())
                                .child(tr("同时恢复空间列表与样式设置", "Also restore spaces & appearance")))
                            .child(div().text_size(px(theme::ui_font_small())).line_height(px(theme::ui_font_small() + 5.)).text_color(color::muted_foreground())
                                .child(detail)))
                        .on_click(cx.listener(|w, _, _, cx| {
                            if let Some(d) = w.app_import.as_mut() { d.include_folders = !d.include_folders; cx.notify(); }
                        })))
                })
                .child(div().text_size(px(theme::ui_font_small())).line_height(px(theme::ui_font_small() + 5.)).text_color(color::muted_foreground())
                    .child(tr("不会修改你的笔记内容，也不会导入或覆盖同步账号与密钥。", "Your note files are untouched, and sync credentials or encryption keys are never imported."))))
            .footer(div().flex().justify_end().gap(px(8.))
                .child(Button::outline("app-import-cancel").label(tr("取消", "Cancel")).min_w(px(80.)).on_click(cx.listener(|w, _, _, cx| { w.app_import = None; cx.notify(); })))
                .child(Button::primary("app-import-ok").label(tr("导入并应用", "Import & Apply")).min_w(px(104.)).autofocus().on_click(cx.listener(|w, _, _, cx| w.confirm_app_data_import(cx)))));
        Some(deferred(scrim().id("app-import-mask")
            .on_mouse_down(MouseButton::Left, cx.listener(|w, _, _, cx| { cx.stop_propagation(); w.app_import = None; cx.notify(); }))
            .child(dialog)).with_priority(3).into_any_element())
    }
}
