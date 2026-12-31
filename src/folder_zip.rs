use crate::app::Workspace;
use crate::settings::tr;
use crate::ui::ToastKind;
use gpui::*;
use std::path::PathBuf;

pub(crate) fn offered() -> bool { true }

pub(crate) fn label() -> &'static str { tr("导出为压缩包…", "Export as .zip…") }

fn save_path(name: &str, cx: &mut App) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    let picked = crate::devtools::take_pick().and_then(|p| p.into_iter().next());
    let downloads = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
    let prompt = picked.is_none().then(|| cx.prompt_for_new_path(&downloads, Some(name)));
    async move {
        match prompt {
            Some(p) => p.await.ok().and_then(Result::ok).flatten(),
            None => picked,
        }
    }
}

impl Workspace {
    pub(crate) fn export_folder_zip(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.flush(cx);
        self.settle_tree_writes(cx);
        cx.notify();
        let top = self.store.folder_of_path(&dir).and_then(|k| self.store.top_path(&k)).unwrap_or_else(|| dir.clone());
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Oh My Notes".into());
        let path = save_path(&format!("{name}.zip"), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(mut out) = path.await else { return };
            if out.extension().is_none_or(|e| !e.eq_ignore_ascii_case("zip")) { out.set_extension("zip"); }
            let busy = tr("正在导出压缩包…", "Exporting .zip…");
            let _ = this.update(cx, |w, cx| w.show_toast_kind(ToastKind::Info, busy, cx));
            let done = cx.background_spawn(async move { fdl_core::zip_export::export(&top, &dir, &out) }).await;
            let _ = this.update(cx, |w, cx| {
                w.dismiss_progress(busy, cx);
                match done {
                    Ok(e) => {
                        let file = e.zip.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let mut t = crate::design::Toast::new(ToastKind::Success, crate::localized_format!("已导出到「{}」", "Exported to “{}”", file));
                        let missing = e.missing.len();
                        if missing > 0 {
                            t = t.description(crate::localized_count!(missing, "{missing} 个图片或附件没有找到", "{missing} picture or attachment wasn't found", "{missing} pictures or attachments weren't found"));
                        }
                        if crate::local_folders::can_reveal() {
                            let zip = e.zip.clone();
                            t = t.action(crate::local_folders::show_in_files(), move |_, cx| cx.reveal_path(&zip));
                        }
                        w.show_toast_with(t, cx);
                    }
                    Err(err) => {
                        log::warn!("export as zip: {err:#}");
                        let msg = crate::localized_format!("导出失败：{}", "Export failed: {}", crate::settings::diagnostic(&err.to_string()));
                        w.show_toast_kind(ToastKind::Error, &msg, cx);
                    }
                }
            });
        })
        .detach();
    }
}
