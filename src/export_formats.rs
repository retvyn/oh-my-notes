use crate::app::Workspace;
use crate::model::Document;
use crate::settings::{diagnostic, display_title, tr};
use crate::ui::ToastKind;
use anyhow::Result;
use fdl_core::docx_export::{self, DocxOptions, DocxReport};
use fdl_core::epub_export::{self, EpubOptions, EpubReport};
use fdl_core::mdz::{self, ExternallyModified, MdzExportOptions, MdzReport, MdzSession};
use fdl_core::vfs::PathExt as _;
use gpui::{App, Context, Window};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const INTEGRATOR_HOOKUP: &str = r#"
1. src/main.rs:
   Add `mod export_formats;` alongside `mod transfer;`.

2. src/docmenu.rs (inside `Some(DocSub::Export)` popover around line 470):
   let (docx, epub, mdz) = (id.clone(), id.clone(), id.clone());
   .when(page == Page::Doc, |d| d
       .child(sub_item("dm-docx", "Word (.docx)").on_click(cx.listener(move |w, _, window, cx| w.export_docx(&docx, window, cx))))
       .child(sub_item("dm-epub", "EPUB (.epub)").on_click(cx.listener(move |w, _, window, cx| w.export_epub(&epub, window, cx))))
       .child(sub_item("dm-mdz", "Markdown Bundle (.mdz)").on_click(cx.listener(move |w, _, window, cx| w.export_mdz(&mdz, window, cx)))))

3. src/local_files.rs:
   - Include `"mdz"` in open file picker extensions and `Incoming::push_args` / `push_urls`.
   - In `Workspace::open_paths`, route `export_formats::is_mdz_path(p)` to `w.open_mdz_path(p, window, cx)` and register the returned `(doc_id, session)` in `MdzRegistry`.
   - On save of a doc_id present in `MdzRegistry`, call `export_formats::save_mdz_session` using `core.committed_doc()` and handle `ExternallyModified` via confirmation dialog.

4. src/transfer.rs:
   - Optional: re-export or expose `export_formats::{export_docx_file, export_epub_file, export_mdz_file}` for batch/CLI export flows.
"#;

pub fn is_mdz_path(path: &Path) -> bool {
    mdz::is_mdz_path(path)
}

pub fn export_docx_file(
    doc: &Document,
    dest: &Path,
    library_dir: &Path,
    base_dir: Option<&Path>,
    sub_pages: &[String],
) -> Result<DocxReport> {
    let opts = DocxOptions {
        library_dir: Some(library_dir),
        base_dir,
        sub_pages,
        author: None,
    };
    docx_export::export_docx_to(doc, dest, &opts)
}

pub fn export_epub_file(
    doc: &Document,
    dest: &Path,
    library_dir: &Path,
    base_dir: Option<&Path>,
    sub_pages: &[String],
) -> Result<EpubReport> {
    let opts = EpubOptions {
        library_dir: Some(library_dir),
        base_dir,
        sub_pages,
        ..Default::default()
    };
    epub_export::export_epub_to(doc, dest, &opts)
}

pub fn export_mdz_file(
    doc: &Document,
    dest: &Path,
    library_dir: &Path,
    base_dir: Option<&Path>,
    sub_pages: &[String],
) -> Result<MdzReport> {
    let opts = MdzExportOptions {
        library_dir: Some(library_dir),
        base_dir,
        sub_pages,
        entry_name: None,
    };
    mdz::export_mdz(doc, dest, &opts)
}

pub fn open_mdz_session(archive_path: &Path) -> Result<MdzSession> {
    mdz::open_mdz(archive_path)
}

pub fn save_mdz_session(
    session: &mut MdzSession,
    doc: &Document,
    library_dir: Option<&Path>,
) -> Result<MdzReport> {
    session.save_atomic(doc, library_dir)
}

pub fn save_mdz_session_force(
    session: &mut MdzSession,
    doc: &Document,
    library_dir: Option<&Path>,
) -> Result<MdzReport> {
    session.save_atomic_force(doc, library_dir)
}

pub fn is_external_modification_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<ExternallyModified>().is_some()
}

pub fn ensure_extension(mut path: PathBuf, ext: &str) -> (PathBuf, bool) {
    let has = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext));
    if has {
        return (path, false);
    }
    let mut os = path.into_os_string();
    os.push(".");
    os.push(ext);
    path = PathBuf::from(os);
    (path, true)
}

#[derive(Default)]
pub struct MdzRegistry {
    sessions: HashMap<String, MdzSession>,
}

impl MdzRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, doc_id: String, session: MdzSession) {
        self.sessions.insert(doc_id, session);
    }

    pub fn get(&self, doc_id: &str) -> Option<&MdzSession> {
        self.sessions.get(doc_id)
    }

    pub fn get_mut(&mut self, doc_id: &str) -> Option<&mut MdzSession> {
        self.sessions.get_mut(doc_id)
    }

    pub fn doc_id_for_archive(&self, archive_path: &Path) -> Option<&str> {
        let target = archive_path.fs_canonicalize().unwrap_or_else(|_| archive_path.to_path_buf());
        self.sessions.iter().find_map(|(id, sess)| {
            let p = sess
                .archive_path()
                .fs_canonicalize()
                .unwrap_or_else(|_| sess.archive_path().to_path_buf());
            (p == target).then_some(id.as_str())
        })
    }

    pub fn save_doc(&mut self, doc_id: &str, doc: &Document, library_dir: Option<&Path>) -> Option<Result<MdzReport>> {
        let session = self.sessions.get_mut(doc_id)?;
        Some(save_mdz_session(session, doc, library_dir))
    }

    pub fn save_doc_force(&mut self, doc_id: &str, doc: &Document, library_dir: Option<&Path>) -> Option<Result<MdzReport>> {
        let session = self.sessions.get_mut(doc_id)?;
        Some(save_mdz_session_force(session, doc, library_dir))
    }

    pub fn close_doc(&mut self, doc_id: &str) -> Result<()> {
        if let Some(session) = self.sessions.remove(doc_id) {
            session.close()?;
        }
        Ok(())
    }
}

fn downloads_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_default()
}

fn safe_file_stem(doc: &Document) -> String {
    display_title(&doc.title.text).replace(['/', ':', '\\'], "_")
}

fn pick_save_path(suggested_name: &str, cx: &mut App) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    let picked = crate::devtools::take_pick().and_then(|p| p.into_iter().next());
    let prompt = picked
        .is_none()
        .then(|| cx.prompt_for_new_path(&downloads_dir(), Some(suggested_name)));
    async move {
        match prompt {
            Some(p) => p.await.ok().and_then(Result::ok).flatten(),
            None => picked,
        }
    }
}

#[derive(Clone, Copy)]
enum ExportFormat {
    Docx,
    Epub,
    Mdz,
}

impl ExportFormat {
    fn ext(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Epub => "epub",
            Self::Mdz => "mdz",
        }
    }
}

impl Workspace {
    fn export_sub_pages(&self, id: &str) -> Vec<String> {
        crate::tree::Tree::new(&self.entries)
            .children(Some(id))
            .iter()
            .map(|e| e.title.clone())
            .collect()
    }

    pub fn export_docx(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.export_with_format(id, ExportFormat::Docx, window, cx);
    }

    pub fn export_epub(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.export_with_format(id, ExportFormat::Epub, window, cx);
    }

    pub fn export_mdz(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.export_with_format(id, ExportFormat::Mdz, window, cx);
    }

    fn export_with_format(&mut self, id: &str, fmt: ExportFormat, window: &mut Window, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        self.row_menu = None;
        let Some(doc) = self.doc_of(id, cx) else { return };
        let subs = self.export_sub_pages(id);
        let base_dir = self
            .store
            .file_path(id)
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let lib = self
            .store
            .top_of(id)
            .and_then(|k| self.store.top_path(&k))
            .unwrap_or_else(crate::store::Store::active_dir);
        let suggested = format!("{}.{}", safe_file_stem(&doc), fmt.ext());
        let path_fut = pick_save_path(&suggested, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(chosen) = path_fut.await else { return };
            let (dest, appended) = ensure_extension(chosen, fmt.ext());
            if appended && dest.fs_exists() {
                let msg = crate::localized_format!(
                    "已有同名文件：{}",
                    "A file with this name already exists: {}",
                    dest.display()
                );
                let _ = this.update(cx, |w, cx| w.show_toast_kind(ToastKind::Error, &msg, cx));
                return;
            }
            let dest_label = dest
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| dest.display().to_string());
            let result = cx
                .background_executor()
                .spawn(async move {
                    match fmt {
                        ExportFormat::Docx => export_docx_file(&doc, &dest, &lib, base_dir.as_deref(), &subs)
                            .map(|r| r.missing_assets.len()),
                        ExportFormat::Epub => export_epub_file(&doc, &dest, &lib, base_dir.as_deref(), &subs)
                            .map(|r| r.missing_assets.len()),
                        ExportFormat::Mdz => export_mdz_file(&doc, &dest, &lib, base_dir.as_deref(), &subs)
                            .map(|r| r.missing_assets.len()),
                    }
                })
                .await;
            let _ = this.update(cx, |w, cx| match result {
                Ok(0) => {
                    let msg = crate::localized_format!("已导出到 {}", "Exported to {}", dest_label);
                    w.show_toast(&msg, cx);
                }
                Ok(missing) => {
                    let msg = crate::localized_count!(
                        missing,
                        "已导出，{missing} 个图片或附件复制失败",
                        "Exported; {missing} image or attachment failed to copy",
                        "Exported; {missing} images or attachments failed to copy"
                    );
                    w.show_toast_kind(ToastKind::Error, &msg, cx);
                }
                Err(err) => {
                    w.show_toast_with(
                        crate::design::Toast::new(ToastKind::Error, crate::settings::text("导出失败，请重试"))
                            .description(diagnostic(&err.to_string())),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub fn open_mdz_path(&mut self, path: &Path, _window: &mut Window, cx: &mut Context<Self>) -> Option<(String, MdzSession)> {
        let session = match open_mdz_session(path) {
            Ok(s) => s,
            Err(err) => {
                self.show_toast_with(
                    crate::design::Toast::new(ToastKind::Error, tr("打开文件失败", "Opening the file failed"))
                        .description(diagnostic(&err.to_string())),
                    cx,
                );
                return None;
            }
        };
        let entry_path = session.entry_path();
        match self.store.open_local(&entry_path) {
            Ok(id) => {
                self.entries.set(self.store.list());
                self.sort();
                cx.notify();
                Some((id, session))
            }
            Err(err) => {
                let _ = session.close();
                self.show_toast_with(
                    crate::design::Toast::new(ToastKind::Error, tr("打开文件失败", "Opening the file failed"))
                        .description(diagnostic(&err.to_string())),
                    cx,
                );
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, RichText};

    #[test]
    fn bridge_exports_all_formats_and_roundtrips_mdz_registry() {
        let dir = fdl_core::vfs::TestDir::new("omn-export-bridge");
        let doc = Document {
            title: RichText::plain("Bridge Note"),
            blocks: vec![Block::text("Hello across formats")],
            ..Default::default()
        };

        let docx_path = dir.join("note.docx");
        let docx_rep = export_docx_file(&doc, &docx_path, &dir, Some(&dir), &[]).unwrap();
        assert!(docx_rep.bytes_written > 0 && docx_path.is_file());

        let epub_path = dir.join("note.epub");
        let epub_rep = export_epub_file(&doc, &epub_path, &dir, Some(&dir), &[]).unwrap();
        assert!(epub_rep.bytes_written > 0 && epub_path.is_file());

        let mdz_path = dir.join("note.mdz");
        let mdz_rep = export_mdz_file(&doc, &mdz_path, &dir, Some(&dir), &[]).unwrap();
        assert!(mdz_rep.bytes_written > 0 && mdz_path.is_file());
        assert!(is_mdz_path(&mdz_path));

        let session = open_mdz_session(&mdz_path).unwrap();
        let mut reg = MdzRegistry::new();
        reg.insert("doc-1".into(), session);
        assert_eq!(reg.doc_id_for_archive(&mdz_path), Some("doc-1"));

        let mut edited = reg.get("doc-1").unwrap().document().clone();
        edited.blocks.push(Block::text("Second line"));
        let saved = reg.save_doc("doc-1", &edited, Some(&dir)).unwrap().unwrap();
        assert!(saved.bytes_written > 0);
        reg.close_doc("doc-1").unwrap();

        let reopened = open_mdz_session(&mdz_path).unwrap();
        assert!(reopened.document().plain_text().contains("Second line"));
        reopened.close().unwrap();

        let (p1, added1) = ensure_extension(PathBuf::from("report"), "docx");
        assert_eq!((p1, added1), (PathBuf::from("report.docx"), true));
        let (p2, added2) = ensure_extension(PathBuf::from("report.DOCX"), "docx");
        assert_eq!((p2, added2), (PathBuf::from("report.DOCX"), false));
    }
}
