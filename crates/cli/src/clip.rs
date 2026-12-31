use std::path::Path;

use fdl_core::clipper::{self, ClipError, ClipMode, ClipOptions, ClippedNote};
use fdl_core::model::{Block, BlockKind};
use serde_json::json;

use crate::fail::{R, fail};
use crate::session::Session;
use crate::{Args, Input};

pub fn clip(s: &mut Session, a: &Args, input: &mut Input, out: &mut String) -> R<()> {
    let url = a.nth(0, "a URL (https://…)")?.trim();
    let mode = match a.get("mode") {
        None => ClipMode::Article,
        Some(m) => ClipMode::parse(m).ok_or_else(|| fail("bad_args", format!("--mode {m:?}: expected article, full or bookmark")))?,
    };
    let (top, folder) = s.landing(a.get("in"))?;
    let markdown = resolve_markdown(s, &top, folder.as_deref(), a)?;
    let tags: Vec<String> = a
        .all("tag")
        .iter()
        .flat_map(|t| t.split(','))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    let opts = ClipOptions {
        mode,
        title_override: a.get("title").map(str::to_string),
        tags,
        localize_images: !a.has("no-images"),
        allow_private: false,
    };
    let mut note = match a.get("html") {
        Some("-") => {
            let html = input.text()?;
            clipper::clip_html(&html, url, &opts).map_err(map_clip_err)?
        }
        Some(file) => {
            let bytes = fdl_core::store::read_bounded(Path::new(file), clipper::fetch::MAX_HTML_BYTES)
                .map_err(|e| fail("io", format!("{file}: {e}")))?;
            let html = clipper::extract::decode_html(&bytes, None);
            clipper::clip_html(&html, url, &opts).map_err(map_clip_err)?
        }
        None => clipper::clip_url(url, &opts, None).map_err(map_clip_err)?,
    };

    let json_out = a.has("json");
    let dry = a.has("dry-run");
    if dry {
        return write_dry_run(s, &top, folder.as_deref(), markdown, &note, json_out, out);
    }

    let top_dir = s.top_dir(&top);
    let report = clipper::localize_clipped_images(&mut note, &top_dir, &opts, None);
    let id = clipper::save_clipped_note(s.lib(&top)?, &note.doc, folder.as_deref(), markdown)
        .map_err(|e| fail("io", format!("{e:#}")))?;
    s.refresh();
    let path = s
        .entry_by_id(&id)
        .map(|e| s.label(e))
        .unwrap_or_else(|| preview_path(s, &top, folder.as_deref(), &note.doc.title.text, markdown));
    let kind = if markdown { "md" } else { "doc" };
    if json_out {
        let mut payload = json!({
            "path": path,
            "id": id,
            "title": note.doc.title.text,
            "source": note.meta.canonical_url,
            "mode": note.mode.as_str(),
            "kind": kind,
            "blocks": note.doc.blocks.len(),
            "images_saved": report.saved,
            "images_failed": report.failed,
            "images_skipped": report.skipped,
            "committed": true,
        });
        if a.has("open") {
            let mut open_session = Session::open(a.get("library"))?;
            let mut how = crate::parse(vec!["--".into(), path])?;
            how.flags.push("json".into());
            let mut open_out = String::new();
            crate::app_control::open(&mut open_session, &how, &mut open_out)?;
            merge_open_json(&mut payload, &open_out);
        }
        *out += &format!("{payload}\n");
    } else {
        *out += &format!("clipped {} ({})\n", path, note.meta.canonical_url);
        if report.saved > 0 || report.failed > 0 || report.skipped > 0 {
            *out += &format!("images: {} saved, {} remote fallback, {} skipped\n", report.saved, report.failed, report.skipped);
        }
        if a.has("open") {
            let mut open_session = Session::open(a.get("library"))?;
            let how = crate::parse(vec!["--".into(), path])?;
            crate::app_control::open(&mut open_session, &how, out)?;
        }
    }
    Ok(())
}

fn merge_open_json(payload: &mut serde_json::Value, open_out: &str) {
    if let (Some(dst), Ok(serde_json::Value::Object(src))) = (payload.as_object_mut(), serde_json::from_str::<serde_json::Value>(open_out)) {
        for (k, v) in src {
            dst.insert(k, v);
        }
    }
}

fn resolve_markdown(s: &Session, top: &str, folder: Option<&str>, a: &Args) -> R<bool> {
    match a.get("kind") {
        Some("md" | "markdown") => Ok(true),
        Some("doc") => Ok(false),
        Some(k) => Err(fail("bad_args", format!("--kind {k:?}: expected doc or md"))),
        None if a.has("markdown") => Ok(true),
        None => {
            let rel = s.folder_rel(folder);
            let dir = if rel.is_empty() { s.top_dir(top) } else { s.top_dir(top).join(rel) };
            Ok(fdl_core::markdown::markdown_by_default(&dir))
        }
    }
}

fn preview_path(s: &Session, top: &str, folder: Option<&str>, title: &str, markdown: bool) -> String {
    let base = s.folder_rel(folder);
    let ext = if markdown { "md" } else { "xml" };
    let file = format!("{}.{ext}", fdl_core::store::file_name_for(title));
    let rel = if base.is_empty() { file } else { format!("{base}/{file}") };
    s.full_path(top, &rel)
}

fn write_dry_run(s: &Session, top: &str, folder: Option<&str>, markdown: bool, note: &ClippedNote, json_out: bool, out: &mut String) -> R<()> {
    let path = preview_path(s, top, folder, &note.doc.title.text, markdown);
    let kind = if markdown { "md" } else { "doc" };
    let image_count = count_images(&note.doc.blocks);
    if json_out {
        *out += &format!(
            "{}\n",
            json!({
                "path": path,
                "title": note.doc.title.text,
                "source": note.meta.canonical_url,
                "author": note.meta.author,
                "site": note.meta.site_name,
                "published": note.meta.published,
                "mode": note.mode.as_str(),
                "kind": kind,
                "blocks": note.doc.blocks.len(),
                "images": image_count,
                "dry_run": true,
                "committed": false,
            })
        );
    } else {
        *out += &format!("would clip {} ({}, {} blocks, {} images; dry run: nothing written)\n", path, note.mode.as_str(), note.doc.blocks.len(), image_count);
    }
    Ok(())
}

fn count_images(blocks: &[Block]) -> usize {
    let mut n = 0;
    for b in blocks {
        if matches!(b.kind, BlockKind::Image { .. }) {
            n += 1;
        }
        n += count_images(&b.children);
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                n += count_images(&cell.blocks);
            }
        }
    }
    n
}

fn map_clip_err(e: ClipError) -> crate::fail::Fail {
    match e {
        ClipError::InvalidUrl(m) => fail("bad_args", m),
        ClipError::BlockedUrl(m) => fail("blocked", m),
        other => fail("fetch", other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use crate::{Input, execute};
    use fdl_core::store::Store;

    fn make_lib(name: &str) -> fdl_core::vfs::TestDir {
        let dir = fdl_core::vfs::TestDir::new(name);
        std::fs::create_dir_all(&dir).unwrap();
        let _ = Store::open_at(dir.to_path_buf()).unwrap();
        dir
    }

    const HTML: &str = r#"<!doctype html><html><head>
      <title>CLI Clipper Post - Example</title>
      <meta property="og:site_name" content="Example">
      <meta name="author" content="Linus">
      <meta name="description" content="Concise summary of the clipped page.">
    </head><body>
      <nav><a href="/">Home</a></nav>
      <article><h1>CLI Clipper Post</h1><p>This article body has plenty of real prose content so the readability algorithm extracts it cleanly into blocks.</p><p>Second paragraph with <a href="/docs/ref">relative link</a>.</p></article>
    </body></html>"#;

    #[test]
    fn clips_html_from_stdin_in_all_modes_and_dry_run() {
        let lib = make_lib("omn-cli-clip");
        let lib_str = lib.to_string_lossy().into_owned();

        let mut dry_out = String::new();
        execute(
            vec!["--library".into(), lib_str.clone(), "--json".into(), "clip".into(), "https://example.com/post".into(), "--html".into(), "-".into(), "--dry-run".into()],
            Input::buffered(Some(HTML.into())),
            &mut dry_out,
        ).unwrap();
        let dry_v: serde_json::Value = serde_json::from_str(&dry_out).unwrap();
        assert_eq!(dry_v["dry_run"], true);
        assert_eq!(dry_v["committed"], false);
        assert_eq!(dry_v["title"], "CLI Clipper Post");
        assert!(Store::open_at(lib.to_path_buf()).unwrap().list().is_empty());

        let mut out = String::new();
        execute(
            vec![
                "--library".into(), lib_str.clone(), "--json".into(),
                "clip".into(), "https://example.com/post".into(),
                "--html".into(), "-".into(),
                "--tag".into(), "reading,web".into(),
                "--kind".into(), "md".into(),
                "--no-images".into(),
            ],
            Input::buffered(Some(HTML.into())),
            &mut out,
        ).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["committed"], true);
        assert_eq!(v["kind"], "md");
        assert_eq!(v["mode"], "article");
        let md = std::fs::read_to_string(lib.join(v["path"].as_str().unwrap())).unwrap();
        assert!(md.contains("source: https://example.com/post"), "{md}");
        assert!(md.contains("author: Linus"), "{md}");
        assert!(md.contains("  - reading\n  - web\n"), "{md}");
        assert!(md.contains("https://example.com/docs/ref"), "{md}");

        let mut bm_out = String::new();
        execute(
            vec![
                "--library".into(), lib_str.clone(), "--json".into(),
                "clip".into(), "https://example.com/bm".into(),
                "--html".into(), "-".into(),
                "--mode".into(), "bookmark".into(),
                "--title".into(), "Custom Bookmark".into(),
                "--kind".into(), "doc".into(),
                "--no-images".into(),
            ],
            Input::buffered(Some(HTML.into())),
            &mut bm_out,
        ).unwrap();
        let bv: serde_json::Value = serde_json::from_str(&bm_out).unwrap();
        assert_eq!(bv["title"], "Custom Bookmark");
        assert_eq!(bv["kind"], "doc");
        assert_eq!(bv["mode"], "bookmark");

        let mut full_out = String::new();
        execute(
            vec![
                "--library".into(), lib_str.clone(), "--json".into(),
                "clip".into(), "https://example.com/sel".into(),
                "--html".into(), "-".into(),
                "--mode".into(), "full".into(),
                "--no-images".into(),
            ],
            Input::buffered(Some("<p>Selected <b>snippet</b></p>".into())),
            &mut full_out,
        ).unwrap();
        let fv: serde_json::Value = serde_json::from_str(&full_out).unwrap();
        assert_eq!(fv["mode"], "full");

        let mut sandbox_out = String::new();
        let sandbox_err = execute(
            vec!["--library".into(), lib_str, "run".into(), "-e".into(), "lib.call('clip', { url: 'https://example.com' })".into()],
            Input::buffered(None),
            &mut sandbox_out,
        );
        assert!(sandbox_err.is_err());

        let dash_args = crate::parse(vec!["--".into(), "--dash-title.md".into()]).unwrap();
        assert_eq!(dash_args.pos, vec!["--dash-title.md"]);
        let mut merged = serde_json::json!({ "path": "--dash-title.md", "committed": true });
        super::merge_open_json(&mut merged, r#"{"open":"--dash-title","url":"ohmynotes://open?doc=1","launched":true}"#);
        assert_eq!(merged["committed"], true);
        assert_eq!(merged["launched"], true);
        assert_eq!(merged["url"], "ohmynotes://open?doc=1");

        let _ = std::fs::remove_dir_all(&lib);
    }
}
