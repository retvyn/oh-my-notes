use crate::docx_export::{
    MathNode, iso_utc, parse_latex_math, resolve_image, sanitize_xml, strip_math_delimiters, xml_esc_into,
};
use crate::model::*;
use crate::palette::Rgba;
use anyhow::{Context as _, Result};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

const EPUB_MIMETYPE: &[u8] = b"application/epub+zip";

const EPUB_CSS: &str = r#"body {
  font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Noto Serif CJK SC", Georgia, serif;
  line-height: 1.7;
  margin: 1.2em 1.4em;
  word-wrap: break-word;
}
h1.book-title {
  font-size: 1.9em;
  line-height: 1.3;
  margin: 0 0 0.9em 0;
  padding-bottom: 0.45em;
  border-bottom: 1px solid #d8dce0;
}
h1, h2, h3, h4, h5, h6 {
  line-height: 1.35;
  margin-top: 1.5em;
  margin-bottom: 0.55em;
  page-break-after: avoid;
}
h1 { font-size: 1.55em; }
h2 { font-size: 1.35em; }
h3 { font-size: 1.18em; }
h4 { font-size: 1.06em; }
h5, h6 { font-size: 1em; }
.heading-num { color: #6b7280; margin-right: 0.35em; }
p { margin: 0.7em 0; }
ul, ol { margin: 0.65em 0; padding-left: 1.6em; }
li { margin: 0.3em 0; }
li.todo { list-style-type: none; margin-left: -1.2em; }
.todo-box { display: inline-block; width: 1.2em; color: #3a85f7; }
.todo-done { color: #7a808a; text-decoration: line-through; }
blockquote {
  margin: 0.9em 0;
  padding: 0.2em 0 0.2em 1em;
  border-left: 3px solid #9ba1a6;
  color: #4c4d50;
}
.callout {
  margin: 1em 0;
  padding: 0.75em 1em;
  border: 1px solid #fed4a4;
  border-left-width: 4px;
  border-radius: 6px;
  background-color: #fff5eb;
  page-break-inside: avoid;
}
.callout-head { font-weight: 600; margin-bottom: 0.35em; }
.callout > :last-child { margin-bottom: 0; }
pre {
  margin: 1em 0;
  padding: 0.75em 1em;
  background-color: #f6f7f9;
  border: 1px solid #e2e4e8;
  border-radius: 6px;
  font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
  font-size: 0.88em;
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-word;
  overflow-x: auto;
  page-break-inside: avoid;
}
.code-lang {
  font-size: 0.78em;
  color: #6b7280;
  margin-bottom: 0.35em;
  font-family: -apple-system, BlinkMacSystemFont, sans-serif;
}
code {
  font-family: ui-monospace, "SF Mono", Menlo, Consolas, monospace;
  font-size: 0.88em;
  background-color: #f2f3f5;
  padding: 0.1em 0.3em;
  border-radius: 3px;
}
pre code { background: none; padding: 0; font-size: 1em; }
hr { border: none; border-top: 1px solid #d0d3d6; margin: 1.4em 0; }
figure { margin: 1em 0; text-align: center; page-break-inside: avoid; }
figure img, img { max-width: 100%; height: auto; border-radius: 4px; }
figcaption, .caption { font-size: 0.86em; color: #6b7280; text-align: center; margin-top: 0.4em; }
.cover { margin: 0 0 1.2em 0; text-align: center; }
.cover img { max-width: 100%; height: auto; border-radius: 6px; }
table {
  border-collapse: collapse;
  width: 100%;
  margin: 1em 0;
  font-size: 0.92em;
}
th, td {
  border: 1px solid #d0d3d6;
  padding: 0.45em 0.6em;
  vertical-align: top;
  text-align: left;
}
th { background-color: #f2f3f5; font-weight: 600; }
td p, th p { margin: 0.2em 0; }
a { color: #0f5492; text-decoration: underline; }
.math-block { margin: 1em 0; text-align: center; overflow-x: auto; }
.block-bg { padding: 0.45em 0.65em; border-radius: 4px; margin: 0.5em 0; }
.note-box {
  margin: 0.8em 0;
  padding: 0.5em 0.75em;
  background-color: #f5f6f7;
  border-radius: 4px;
  color: #646a73;
  font-size: 0.92em;
}
.footnotes { margin-top: 2em; font-size: 0.88em; }
.footnotes ol { padding-left: 1.4em; }
.noteref { text-decoration: none; }
.fn-back { margin-left: 0.35em; text-decoration: none; }
nav#toc ol { list-style-type: none; padding-left: 1.2em; }
nav#toc > ol { padding-left: 0; }
nav#toc li { margin: 0.35em 0; }
"#;

#[derive(Clone, Debug)]
pub struct EpubOptions<'a> {
    pub library_dir: Option<&'a Path>,
    pub base_dir: Option<&'a Path>,
    pub sub_pages: &'a [String],
    pub author: Option<&'a str>,
    pub language: Option<&'a str>,
    pub identifier: Option<&'a str>,
    pub split_chapters: bool,
}

impl Default for EpubOptions<'_> {
    fn default() -> Self {
        Self {
            library_dir: None,
            base_dir: None,
            sub_pages: &[],
            author: None,
            language: None,
            identifier: None,
            split_chapters: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EpubReport {
    pub bytes_written: usize,
    pub chapters: usize,
    pub toc_entries: usize,
    pub embedded_images: usize,
    pub missing_assets: Vec<String>,
}

pub fn export_epub_bytes(doc: &Document, opts: &EpubOptions) -> Result<(Vec<u8>, EpubReport)> {
    let now = crate::time::now();
    let built = build_epub(doc, opts, now)?;
    let bytes = crate::zip_io::pack_bytes(|z| {
        z.add_stored_bytes("mimetype", EPUB_MIMETYPE, now)?;
        for (name, data) in &built.entries {
            z.add_bytes(name, data, now)?;
        }
        Ok(())
    })?;
    let report = EpubReport {
        bytes_written: bytes.len(),
        chapters: built.chapters,
        toc_entries: built.toc_entries,
        embedded_images: built.embedded_images,
        missing_assets: built.missing_assets,
    };
    Ok((bytes, report))
}

#[cfg(not(target_family = "wasm"))]
pub fn export_epub_to(doc: &Document, out: &Path, opts: &EpubOptions) -> Result<EpubReport> {
    let now = crate::time::now();
    let built = build_epub(doc, opts, now)?;
    let written = crate::zip_io::write_atomic(out, ".omn-epub-", ".tmp", |z| {
        z.add_stored_bytes("mimetype", EPUB_MIMETYPE, now)?;
        for (name, data) in &built.entries {
            z.add_bytes(name, data, now)?;
        }
        Ok(())
    })
    .with_context(|| format!("导出 EPUB 电子书失败：{}", out.display()))?;
    Ok(EpubReport {
        bytes_written: written as usize,
        chapters: built.chapters,
        toc_entries: built.toc_entries,
        embedded_images: built.embedded_images,
        missing_assets: built.missing_assets,
    })
}

struct BuiltEpub {
    entries: Vec<(String, Vec<u8>)>,
    chapters: usize,
    toc_entries: usize,
    embedded_images: usize,
    missing_assets: Vec<String>,
}

#[derive(Clone)]
struct MediaItem {
    id: String,
    href: String,
    mime: &'static str,
    bytes: Vec<u8>,
    is_cover: bool,
}

#[derive(Clone)]
struct TocItem {
    level: u8,
    title: String,
    href: String,
}

struct ChapterOut {
    id: String,
    href: String,
    xhtml: String,
    has_math: bool,
}

struct EpubBuilder<'a> {
    opts: &'a EpubOptions<'a>,
    lang: String,
    book_title: String,
    heading_orders: rustc_hash::FxHashMap<BlockId, String>,
    heading_targets: HashMap<BlockId, (String, String)>,
    slug_targets: HashMap<String, String>,
    toc: Vec<TocItem>,
    media: Vec<MediaItem>,
    media_cache: HashMap<String, String>,
    missing_assets: BTreeSet<String>,
    footnote_defs: HashMap<String, (BlockId, RichText)>,
    consumed_fn_blocks: HashSet<BlockId>,
    chapter_fn_refs: Vec<(String, u32)>,
    chapter_fn_seen: HashMap<String, u32>,
    chapter_fn_ref_count: HashMap<String, usize>,
    in_footnotes: bool,
    chapter_has_math: bool,
    current_chapter_href: String,
}

fn build_epub(doc: &Document, opts: &EpubOptions, now: u64) -> Result<BuiltEpub> {
    let book_title = display_title(&doc.title.text);
    let lang = opts
        .language
        .map(str::to_string)
        .unwrap_or_else(|| detect_language(doc, &book_title));
    let author = opts.author.unwrap_or("Oh My Notes");
    let identifier = opts
        .identifier
        .map(str::to_string)
        .unwrap_or_else(|| format!("urn:uuid:{}", uuid::Uuid::new_v4()));

    let slices = partition_chapters(&doc.blocks, opts.split_chapters);
    let (footnote_defs, consumed_fn_blocks) = collect_footnote_defs(doc);

    let mut builder = EpubBuilder {
        opts,
        lang: lang.clone(),
        book_title: book_title.clone(),
        heading_orders: crate::editor::core::heading_orders(&doc.blocks),
        heading_targets: HashMap::new(),
        slug_targets: HashMap::new(),
        toc: Vec::new(),
        media: Vec::new(),
        media_cache: HashMap::new(),
        missing_assets: BTreeSet::new(),
        footnote_defs,
        consumed_fn_blocks,
        chapter_fn_refs: Vec::new(),
        chapter_fn_seen: HashMap::new(),
        chapter_fn_ref_count: HashMap::new(),
        in_footnotes: false,
        chapter_has_math: false,
        current_chapter_href: String::new(),
    };

    let mut heading_counter = 1usize;
    for (ci, slice) in slices.iter().enumerate() {
        let href = format!("chapter-{}.xhtml", ci + 1);
        builder.index_headings(slice, &href, &mut heading_counter);
    }

    let cover_href = doc.cover.as_ref().and_then(|c| builder.embed_image(&c.src, true));

    let mut chapters = Vec::with_capacity(slices.len());
    for (ci, slice) in slices.iter().enumerate() {
        let id = format!("ch-{}", ci + 1);
        let href = format!("chapter-{}.xhtml", ci + 1);
        let ch_title = if ci == 0 {
            book_title.clone()
        } else {
            slice
                .first()
                .map(|b| b.text.plain_text().trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Chapter {}", ci + 1))
        };
        let xhtml = builder.render_chapter(
            doc,
            slice,
            &href,
            &ch_title,
            ci == 0,
            if ci == 0 { cover_href.as_deref() } else { None },
        );
        chapters.push(ChapterOut {
            id,
            href,
            xhtml,
            has_math: builder.chapter_has_math,
        });
    }

    let toc_items = if builder.toc.is_empty() {
        vec![TocItem {
            level: 1,
            title: book_title.clone(),
            href: chapters
                .first()
                .map(|c| c.href.clone())
                .unwrap_or_else(|| "chapter-1.xhtml".into()),
        }]
    } else {
        builder.toc.clone()
    };

    let container_xml = build_container_xml();
    let opf_xml = build_opf_xml(&identifier, &book_title, author, &lang, now, &chapters, &builder.media);
    let nav_xhtml = build_nav_xhtml(&book_title, &lang, &toc_items);
    let ncx_xml = build_ncx_xml(&identifier, &book_title, &toc_items);

    let mut entries = vec![
        ("META-INF/container.xml".into(), container_xml.into_bytes()),
        ("OEBPS/content.opf".into(), opf_xml.into_bytes()),
        ("OEBPS/nav.xhtml".into(), nav_xhtml.into_bytes()),
        ("OEBPS/toc.ncx".into(), ncx_xml.into_bytes()),
        ("OEBPS/style.css".into(), EPUB_CSS.as_bytes().to_vec()),
    ];
    for ch in &chapters {
        entries.push((format!("OEBPS/{}", ch.href), ch.xhtml.as_bytes().to_vec()));
    }
    for m in &builder.media {
        entries.push((format!("OEBPS/{}", m.href), m.bytes.clone()));
    }

    Ok(BuiltEpub {
        entries,
        chapters: chapters.len(),
        toc_entries: toc_items.len(),
        embedded_images: builder.media.len(),
        missing_assets: builder.missing_assets.into_iter().collect(),
    })
}

fn partition_chapters(blocks: &[Block], split: bool) -> Vec<&[Block]> {
    if !split {
        return vec![blocks];
    }
    let h1_positions: Vec<usize> = blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| matches!(b.kind, BlockKind::Heading { level: 1, .. }).then_some(i))
        .collect();
    if h1_positions.len() < 2 {
        return vec![blocks];
    }
    let mut slices = Vec::new();
    let mut start = 0usize;
    for &pos in &h1_positions {
        if pos > start {
            slices.push(&blocks[start..pos]);
        }
        start = pos;
    }
    if start < blocks.len() {
        slices.push(&blocks[start..]);
    }
    if slices.is_empty() {
        vec![blocks]
    } else {
        slices
    }
}

fn detect_language(doc: &Document, title: &str) -> String {
    let has_cjk = |s: &str| {
        s.chars().any(|c| matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{3040}'..='\u{30FF}' | '\u{AC00}'..='\u{D7AF}'))
    };
    if has_cjk(title) || has_cjk(&doc.plain_text()) {
        "zh-CN".into()
    } else {
        "en".into()
    }
}

fn collect_footnote_defs(doc: &Document) -> (HashMap<String, (BlockId, RichText)>, HashSet<BlockId>) {
    let mut referenced = HashSet::new();
    doc.for_each_block(|b| {
        for (_, m) in b.text.spans() {
            if let Some(id) = m.inline.as_ref().and_then(Inline::footnote) {
                referenced.insert(id.to_string());
            }
        }
    });
    if referenced.is_empty() {
        return (HashMap::new(), HashSet::new());
    }
    let mut defs = HashMap::new();
    let mut consumed = HashSet::new();
    doc.for_each_block(|b| {
        if matches!(b.kind, BlockKind::Text)
            && let Some(id) = crate::paste::footnote_def(&b.text.text)
            && referenced.contains(id)
            && !defs.contains_key(id)
        {
            let prefix_len = id.len() + 4;
            let mut body_start = prefix_len.min(b.text.len());
            while body_start < b.text.len() && b.text.text.as_bytes()[body_start] == b' ' {
                body_start += 1;
            }
            let body = b.text.slice(body_start..b.text.len());
            defs.insert(id.to_string(), (b.id, body));
            consumed.insert(b.id);
        }
    });
    (defs, consumed)
}

impl EpubBuilder<'_> {
    fn index_headings(&mut self, blocks: &[Block], chapter_href: &str, counter: &mut usize) {
        for b in blocks {
            if let BlockKind::Heading { level, .. } = b.kind {
                let id_attr = format!("h-{}", *counter);
                *counter += 1;
                let plain = b.text.plain_text().trim().to_string();
                let title = if plain.is_empty() { format!("Section {}", *counter - 1) } else { plain };
                let full_href = format!("{chapter_href}#{id_attr}");
                self.heading_targets.insert(b.id, (id_attr, chapter_href.to_string()));
                let slug = crate::markdown::heading_slug(&title);
                if !slug.is_empty() {
                    self.slug_targets.entry(slug).or_insert_with(|| full_href.clone());
                }
                self.toc.push(TocItem {
                    level: level.clamp(1, 6),
                    title,
                    href: full_href,
                });
            }
            self.index_headings(&b.children, chapter_href, counter);
            if let BlockKind::Table(t) = &b.kind {
                for cell in t.rows.iter().flatten() {
                    self.index_headings(&cell.blocks, chapter_href, counter);
                }
            }
        }
    }

    fn embed_image(&mut self, src: &str, is_cover: bool) -> Option<String> {
        if !is_cover
            && let Some(href) = self.media_cache.get(src)
        {
            return Some(href.clone());
        }
        let Some(loaded) = resolve_image(src, self.opts.library_dir, self.opts.base_dir, true) else {
            self.missing_assets.insert(src.to_string());
            return None;
        };
        let (id, href) = if is_cover {
            ("cover-img".into(), format!("images/cover.{}", loaded.ext))
        } else {
            let n = self.media.len() + 1;
            (format!("img-{n}"), format!("images/img-{n}.{}", loaded.ext))
        };
        self.media.push(MediaItem {
            id,
            href: href.clone(),
            mime: loaded.mime,
            bytes: loaded.bytes,
            is_cover,
        });
        if !is_cover {
            self.media_cache.insert(src.to_string(), href.clone());
        }
        Some(href)
    }

    fn render_chapter(
        &mut self,
        doc: &Document,
        blocks: &[Block],
        href: &str,
        title: &str,
        is_first: bool,
        cover_href: Option<&str>,
    ) -> String {
        self.chapter_fn_refs.clear();
        self.chapter_fn_seen.clear();
        self.chapter_fn_ref_count.clear();
        self.chapter_has_math = false;
        self.current_chapter_href = href.to_string();

        let mut body = String::with_capacity(4096);
        if is_first {
            if let Some(chref) = cover_href {
                let _ = write!(body, "<div class=\"cover\"><img src=\"{}\" alt=\"Cover\"/></div>", esc(chref));
            }
            let title_text = match doc.icon.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(icon) => format!("{icon} {}", self.book_title),
                None => self.book_title.clone(),
            };
            let _ = write!(body, "<h1 class=\"book-title\">{}</h1>", esc(&title_text));
        }

        self.write_blocks(blocks, 0, &mut body);

        if !self.chapter_fn_refs.is_empty() {
            body.push_str("<section class=\"footnotes\" epub:type=\"footnotes\"><hr/><ol>");
            let refs = self.chapter_fn_refs.clone();
            self.in_footnotes = true;
            for (fn_id, num) in refs {
                if let Some((_, rt)) = self.footnote_defs.get(&fn_id).cloned() {
                    let _ = write!(body, "<li id=\"fn-{num}\" epub:type=\"footnote\"><p>");
                    self.write_inline(&rt, &mut body);
                    let _ = write!(body, " <a class=\"fn-back\" href=\"#fnref-{num}\">↩</a></p></li>");
                }
            }
            self.in_footnotes = false;
            body.push_str("</ol></section>");
        }

        let mut out = String::with_capacity(body.len() + 512);
        let _ = write!(
            out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
            <!DOCTYPE html>\n\
            <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\" lang=\"{lang}\">\n\
            <head>\n\
              <meta charset=\"utf-8\"/>\n\
              <title>{title}</title>\n\
              <link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>\n\
            </head>\n\
            <body>\n{body}\n</body>\n</html>\n",
            lang = esc(&self.lang),
            title = esc(title),
        );
        out
    }

    fn write_blocks(&mut self, list: &[Block], depth: usize, out: &mut String) {
        let mut i = 0usize;
        while i < list.len() {
            if self.consumed_fn_blocks.contains(&list[i].id) {
                i += 1;
                continue;
            }
            match list[i].kind {
                BlockKind::Bullet | BlockKind::Todo { .. } => {
                    out.push_str("<ul>");
                    while let Some(b) = list
                        .get(i)
                        .filter(|b| !self.consumed_fn_blocks.contains(&b.id) && matches!(b.kind, BlockKind::Bullet | BlockKind::Todo { .. }))
                    {
                        self.write_list_item(b, depth, out);
                        i += 1;
                    }
                    out.push_str("</ul>");
                }
                BlockKind::Ordered { seq } => {
                    match seq.filter(|&n| n != 1) {
                        Some(start) => {
                            let _ = write!(out, "<ol start=\"{start}\">");
                        }
                        None => out.push_str("<ol>"),
                    }
                    let run_start = i;
                    while let Some(b) = list
                        .get(i)
                        .filter(|b| !self.consumed_fn_blocks.contains(&b.id) && matches!(b.kind, BlockKind::Ordered { .. }))
                    {
                        if i > run_start
                            && let BlockKind::Ordered { seq: Some(n) } = b.kind
                        {
                            out.push_str("</ol>");
                            if n != 1 {
                                let _ = write!(out, "<ol start=\"{n}\">");
                            } else {
                                out.push_str("<ol>");
                            }
                        }
                        self.write_list_item(b, depth, out);
                        i += 1;
                    }
                    out.push_str("</ol>");
                }
                _ => {
                    self.write_block(&list[i], depth, out);
                    i += 1;
                }
            }
        }
    }

    fn write_list_item(&mut self, b: &Block, depth: usize, out: &mut String) {
        let align_attr = align_style(b.align);
        match b.kind {
            BlockKind::Todo { done } => {
                let _ = write!(out, "<li class=\"todo\"{align_attr}>");
                let box_char = if done { "☑" } else { "☐" };
                let _ = write!(out, "<span class=\"todo-box\">{box_char}</span>");
                if done {
                    out.push_str("<span class=\"todo-done\">");
                    self.write_inline(&b.text, out);
                    out.push_str("</span>");
                } else {
                    self.write_inline(&b.text, out);
                }
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, out);
                }
                out.push_str("</li>");
            }
            _ => {
                let _ = write!(out, "<li{align_attr}>");
                self.write_inline(&b.text, out);
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, out);
                }
                out.push_str("</li>");
            }
        }
    }

    fn write_block(&mut self, b: &Block, depth: usize, out: &mut String) {
        let wrap_bg = b
            .bg
            .as_ref()
            .filter(|_| b.kind.takes_bg())
            .and_then(|c| crate::palette::block_bg(&c.0));
        if let Some(fill) = wrap_bg {
            let _ = write!(out, "<div class=\"block-bg\" style=\"background-color:{}\">", rgba_css(fill));
        }

        let align_attr = align_style(b.align);
        match &b.kind {
            BlockKind::Text => {
                if let Some(src) = lone_equation(&b.text) {
                    self.chapter_has_math = true;
                    out.push_str("<div class=\"math-block\">");
                    latex_to_mathml(&src, true, out);
                    out.push_str("</div>");
                } else if b.is_toc() && !self.toc.is_empty() {
                    out.push_str("<div class=\"inline-toc\">");
                    let items = self.toc.clone();
                    emit_toc_ol(&items, out);
                    out.push_str("</div>");
                } else {
                    let _ = write!(out, "<p{align_attr}>");
                    self.write_inline(&b.text, out);
                    out.push_str("</p>");
                }
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, out);
                }
            }
            BlockKind::Heading { level, .. } => {
                let n = (*level).clamp(1, 6);
                let id_attr = self
                    .heading_targets
                    .get(&b.id)
                    .map(|(id, _)| format!(" id=\"{}\"", esc(id)))
                    .unwrap_or_default();
                let num_span = self
                    .heading_orders
                    .get(&b.id)
                    .map(|ord| format!("<span class=\"heading-num\">{}</span>", esc(ord)))
                    .unwrap_or_default();
                let _ = write!(out, "<h{n}{id_attr}{align_attr}>{num_span}");
                self.write_inline(&b.text, out);
                let _ = write!(out, "</h{n}>");
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, out);
                }
            }
            BlockKind::Quote => {
                out.push_str("<blockquote>");
                if b.children.is_empty() {
                    out.push_str("<p>");
                    self.write_inline(&b.text, out);
                    out.push_str("</p>");
                } else {
                    self.write_blocks(&b.children, depth + 1, out);
                }
                out.push_str("</blockquote>");
            }
            BlockKind::Callout { emoji, bg, border, text_color, .. } => {
                let fill = bg
                    .as_ref()
                    .and_then(|c| crate::palette::callout_bg(&c.0))
                    .unwrap_or(crate::palette::hex(0xfff5eb));
                let line = border
                    .as_ref()
                    .and_then(|c| crate::palette::callout_border(&c.0))
                    .unwrap_or(crate::palette::hex(0xfed4a4));
                let color_css = text_color
                    .as_ref()
                    .and_then(|c| crate::palette::text_color(&c.0))
                    .map(|c| format!("color:{};", rgba_css(c)))
                    .unwrap_or_default();
                let _ = write!(
                    out,
                    "<div class=\"callout\" style=\"background-color:{};border-color:{};{color_css}\">",
                    rgba_css(fill),
                    rgba_css(line)
                );
                let em = emoji.trim();
                if !em.is_empty() {
                    let _ = write!(out, "<div class=\"callout-head\">{}</div>", esc(em));
                }
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, out);
                }
                out.push_str("</div>");
            }
            BlockKind::Code { lang, caption, .. } => {
                let l = lang.trim();
                let show_lang = !l.is_empty() && !l.eq_ignore_ascii_case(crate::lang::PLAIN);
                if show_lang {
                    let _ = write!(out, "<div class=\"code-block\"><div class=\"code-lang\">{}</div>", esc(l));
                }
                out.push_str("<pre><code>");
                xml_esc_into(&sanitize_xml(&b.text.text), out);
                out.push_str("</code></pre>");
                if show_lang {
                    out.push_str("</div>");
                }
                if let Some(cap) = caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                    let _ = write!(out, "<p class=\"caption\">{}</p>", esc(cap));
                }
            }
            BlockKind::Divider => out.push_str("<hr/>"),
            BlockKind::Image { src, width, caption, .. } => {
                let cap_clean = caption.as_deref().map(str::trim).filter(|c| !c.is_empty());
                let alt = cap_clean.unwrap_or("Image");
                if let Some(href) = self.embed_image(src, false) {
                    let w_style = width
                        .filter(|w| *w > 0.)
                        .map(|w| format!(" style=\"width:{}px;max-width:100%\"", w.round()))
                        .unwrap_or_default();
                    let _ = write!(out, "<figure{align_attr}><img src=\"{}\" alt=\"{}\"{w_style}/>", esc(&href), esc(alt));
                    if let Some(c) = cap_clean {
                        let _ = write!(out, "<figcaption>{}</figcaption>", esc(c));
                    }
                    out.push_str("</figure>");
                } else {
                    let label = cap_clean.unwrap_or(src);
                    let _ = write!(out, "<div class=\"note-box\">[Image unavailable: {}]</div>", esc(label));
                }
            }
            BlockKind::Table(t) => self.write_table(t, out),
            BlockKind::Grid | BlockKind::Column { .. } => self.write_blocks(&b.children, depth, out),
            BlockKind::File(f) => {
                let _ = write!(out, "<div class=\"note-box\">📎 {}</div>", esc(&f.name));
            }
            BlockKind::DataTable(t) => {
                let root = self.opts.library_dir.map(Path::to_path_buf).unwrap_or_else(crate::store::Store::active_dir);
                let grid = crate::table::block_grid(&root, t);
                if !grid.is_empty() {
                    out.push_str("<table>");
                    for (ri, row) in grid.iter().enumerate() {
                        if ri == 0 {
                            out.push_str("<thead>");
                        } else if ri == 1 {
                            out.push_str("<tbody>");
                        }
                        out.push_str("<tr>");
                        let tag = if ri == 0 { "th" } else { "td" };
                        for cell in row {
                            let _ = write!(out, "<{tag}>{}</{tag}>", esc(cell));
                        }
                        out.push_str("</tr>");
                        if ri == 0 {
                            out.push_str("</thead>");
                        }
                    }
                    if grid.len() > 1 {
                        out.push_str("</tbody>");
                    }
                    out.push_str("</table>");
                }
            }
            BlockKind::Board(bd) => {
                let text = bd.plain_text();
                if !text.trim().is_empty() {
                    let _ = write!(out, "<div class=\"note-box\">{}</div>", esc(&text).replace('\n', "<br/>"));
                }
            }
            BlockKind::Countdown(c) => {
                let label = if c.by_date && !c.date.is_empty() {
                    if c.time.is_empty() { format!("⏱ {}", c.date) } else { format!("⏱ {} {}", c.date, c.time) }
                } else {
                    format!("⏱ {}d {}h {}m {}s", c.dhms[0], c.dhms[1], c.dhms[2], c.dhms[3])
                };
                let _ = write!(out, "<div class=\"note-box\">{}</div>", esc(&label));
            }
            BlockKind::SubPageList => {
                if !self.opts.sub_pages.is_empty() {
                    out.push_str("<ul>");
                    for title in self.opts.sub_pages {
                        let _ = write!(out, "<li>📄 {}</li>", esc(&display_title(title)));
                    }
                    out.push_str("</ul>");
                }
            }
            BlockKind::Raw { xml, .. } => match crate::docxml::raw_summary(xml) {
                (text, Some(link)) if crate::paste::link_ok(&link) => {
                    let label = if text.is_empty() { link.as_str() } else { text.as_str() };
                    let _ = write!(out, "<div class=\"note-box\"><a href=\"{}\">{}</a></div>", esc(&link), esc(label));
                }
                (text, _) if !text.trim().is_empty() => {
                    let _ = write!(out, "<div class=\"note-box\">{}</div>", esc(&text).replace('\n', "<br/>"));
                }
                _ => {
                    if let Some(embed) = crate::docxml::parse_embed_xml(xml) {
                        let label = embed.display_title();
                        if !label.is_empty() {
                            let _ = write!(out, "<div class=\"note-box\">{}</div>", esc(&label));
                        }
                    }
                }
            },
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
                self.write_blocks(std::slice::from_ref(b), depth, out);
            }
        }

        if wrap_bg.is_some() {
            out.push_str("</div>");
        }
    }

    fn write_table(&mut self, t: &Table, out: &mut String) {
        if t.rows.is_empty() {
            return;
        }
        out.push_str("<table>");
        if let Some(cap) = t.caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            let _ = write!(out, "<caption>{}</caption>", esc(cap));
        }
        let header_rows = t.header_rows.min(t.rows.len());
        let header_crosses = (0..header_rows).any(|r| {
            t.rows[r]
                .iter()
                .any(|c| !c.is_covered() && r + (c.rowspan.max(1) as usize) > header_rows)
        });
        if header_rows > 0 && !header_crosses {
            out.push_str("<thead>");
            for r in 0..header_rows {
                self.write_table_row(t, r, out);
            }
            out.push_str("</thead>");
            if header_rows < t.rows.len() {
                out.push_str("<tbody>");
                for r in header_rows..t.rows.len() {
                    self.write_table_row(t, r, out);
                }
                out.push_str("</tbody>");
            }
        } else {
            out.push_str("<tbody>");
            for r in 0..t.rows.len() {
                self.write_table_row(t, r, out);
            }
            out.push_str("</tbody>");
        }
        out.push_str("</table>");
    }

    fn write_table_row(&mut self, t: &Table, r: usize, out: &mut String) {
        out.push_str("<tr>");
        for (c, cell) in t.rows[r].iter().enumerate() {
            if cell.is_covered() {
                continue;
            }
            let head = r < t.header_rows || (t.header_col && c == 0);
            let tag = if head { "th" } else { "td" };
            let mut attrs = String::new();
            if cell.colspan > 1 {
                let _ = write!(attrs, " colspan=\"{}\"", cell.colspan);
            }
            if cell.rowspan > 1 {
                let _ = write!(attrs, " rowspan=\"{}\"", cell.rowspan);
            }
            let mut style = String::new();
            if let Some(bg) = cell.bg.as_ref().and_then(|b| crate::palette::block_bg(&b.0)) {
                let _ = write!(style, "background-color:{};", rgba_css(bg));
            }
            if let Some(v) = cell.valign.as_deref() {
                let mapped = match v {
                    "top" => Some("top"),
                    "center" | "middle" => Some("middle"),
                    "bottom" => Some("bottom"),
                    _ => None,
                };
                if let Some(val) = mapped {
                    let _ = write!(style, "vertical-align:{val};");
                }
            }
            if !style.is_empty() {
                let _ = write!(attrs, " style=\"{style}\"");
            }
            let _ = write!(out, "<{tag}{attrs}>");
            self.write_blocks(&cell.blocks, 0, out);
            let _ = write!(out, "</{tag}>");
        }
        out.push_str("</tr>");
    }

    fn write_inline(&mut self, rt: &RichText, out: &mut String) {
        let mut any = false;
        for (range, m) in rt.spans() {
            let slice = &rt.text[range];
            if slice.is_empty() {
                continue;
            }
            let mut frag = String::new();
            let mut has_anchor = false;
            if let Some(inline) = &m.inline {
                let count = slice.chars().count().max(1);
                for _ in 0..count {
                    match &inline.kind {
                        InlineKind::Equation(src) => {
                            self.chapter_has_math = true;
                            latex_to_mathml(src, false, &mut frag);
                        }
                        InlineKind::Footnote(id) => {
                            if !self.in_footnotes && self.footnote_defs.contains_key(id) {
                                let num = match self.chapter_fn_seen.get(id).copied() {
                                    Some(n) => n,
                                    None => {
                                        let n = (self.chapter_fn_refs.len() + 1) as u32;
                                        self.chapter_fn_seen.insert(id.clone(), n);
                                        self.chapter_fn_refs.push((id.clone(), n));
                                        n
                                    }
                                };
                                let occurrence = self.chapter_fn_ref_count.entry(id.clone()).or_insert(0);
                                *occurrence += 1;
                                let ref_id = if *occurrence == 1 {
                                    format!("fnref-{num}")
                                } else {
                                    format!("fnref-{num}-{occurrence}")
                                };
                                let _ = write!(
                                    frag,
                                    "<a class=\"noteref\" epub:type=\"noteref\" href=\"#fn-{num}\" id=\"{ref_id}\"><sup>{}</sup></a>",
                                    esc(id)
                                );
                                has_anchor = true;
                            } else {
                                let _ = write!(frag, "<sup>[{}]</sup>", esc(id));
                            }
                        }
                        InlineKind::File(f) => frag.push_str(&esc(&f.name)),
                        InlineKind::Button(btn) => {
                            if btn.action == ButtonAction::OpenLink && crate::paste::link_ok(&btn.src) {
                                let _ = write!(frag, "<a href=\"{}\">{}</a>", esc(&btn.src), esc(&btn.text));
                                has_anchor = true;
                            } else {
                                frag.push_str(&esc(&btn.text));
                            }
                        }
                        InlineKind::Reminder(rem) => frag.push_str(&esc(&rem.label(" "))),
                        InlineKind::DocLink(dl) => {
                            let label = if dl.title.is_empty() { &dl.id } else { &dl.title };
                            frag.push_str(&esc(label));
                        }
                        InlineKind::Other { .. } => {
                            let (text, link) = crate::docxml::raw_summary(&inline.xml);
                            if let Some(url) = link.filter(|u| crate::paste::link_ok(u)) {
                                let label = if text.is_empty() { url.as_str() } else { text.as_str() };
                                let _ = write!(frag, "<a href=\"{}\">{}</a>", esc(&url), esc(label));
                                has_anchor = true;
                            } else {
                                frag.push_str(&esc(&text));
                            }
                        }
                    }
                }
            } else {
                let clean = sanitize_xml(slice);
                let mut parts = clean.split('\n');
                if let Some(first) = parts.next() {
                    xml_esc_into(first, &mut frag);
                    for next in parts {
                        frag.push_str("<br/>");
                        xml_esc_into(next, &mut frag);
                    }
                }
            }

            if frag.is_empty() {
                continue;
            }
            any = true;
            if m.code {
                frag = format!("<code>{frag}</code>");
            }
            let mut style = String::new();
            if let Some(c) = m.text_color.as_ref().and_then(|c| crate::palette::text_color(&c.0)) {
                let _ = write!(style, "color:{};", rgba_css(c));
            }
            if let Some(c) = m.bg_color.as_ref().and_then(|c| crate::palette::bg_color(&c.0)) {
                let _ = write!(style, "background-color:{};", rgba_css(c));
            }
            if let Some(a) = &m.annotation {
                let hex = crate::markdown::annotation_hex(a);
                let _ = write!(style, "{};", crate::markdown::annotation_css_with_hex(a.kind, &hex));
            }
            if !style.is_empty() {
                frag = format!("<span style=\"{}\">{frag}</span>", esc(&style));
            }
            if m.underline {
                frag = format!("<u>{frag}</u>");
            }
            if m.strike {
                frag = format!("<s>{frag}</s>");
            }
            if m.italic {
                frag = format!("<em>{frag}</em>");
            }
            if m.bold {
                frag = format!("<strong>{frag}</strong>");
            }
            if !has_anchor
                && let Some(url) = m.link.as_deref()
            {
                if let Some(slug) = url.strip_prefix('#') {
                    let target = self
                        .slug_targets
                        .get(&crate::markdown::heading_slug(slug))
                        .cloned();
                    if let Some(href) = target {
                        let rel = href
                            .strip_prefix(&self.current_chapter_href)
                            .unwrap_or(&href);
                        frag = format!("<a href=\"{}\">{frag}</a>", esc(rel));
                    }
                } else if crate::paste::link_ok(url) {
                    frag = format!("<a href=\"{}\">{frag}</a>", esc(url));
                }
            }
            out.push_str(&frag);
        }
        if !any {
            out.push_str("&#160;");
        }
    }
}

fn build_container_xml() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
    <container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n\
      <rootfiles>\n\
        <rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>\n\
      </rootfiles>\n\
    </container>\n"
        .to_string()
}

fn build_opf_xml(
    identifier: &str,
    title: &str,
    author: &str,
    lang: &str,
    now: u64,
    chapters: &[ChapterOut],
    media: &[MediaItem],
) -> String {
    let modified = iso_utc(now);
    let has_cover = media.iter().any(|m| m.is_cover);
    let mut out = String::with_capacity(2048);
    let _ = write!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"book-id\" xml:lang=\"{lang}\">\n\
          <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
            <dc:identifier id=\"book-id\">{id}</dc:identifier>\n\
            <dc:title>{title}</dc:title>\n\
            <dc:language>{lang}</dc:language>\n\
            <dc:creator>{author}</dc:creator>\n\
            <meta property=\"dcterms:modified\">{modified}</meta>\n",
        lang = esc(lang),
        id = esc(identifier),
        title = esc(title),
        author = esc(author),
    );
    if has_cover {
        out.push_str("    <meta name=\"cover\" content=\"cover-img\"/>\n");
    }
    out.push_str(
        "  </metadata>\n\
          <manifest>\n\
            <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
            <item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>\n\
            <item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n",
    );
    for ch in chapters {
        let props = if ch.has_math { " properties=\"mathml\"" } else { "" };
        let _ = writeln!(
            out,
            "    <item id=\"{}\" href=\"{}\" media-type=\"application/xhtml+xml\"{props}/>",
            esc(&ch.id),
            esc(&ch.href)
        );
    }
    for m in media {
        let props = if m.is_cover { " properties=\"cover-image\"" } else { "" };
        let _ = writeln!(
            out,
            "    <item id=\"{}\" href=\"{}\" media-type=\"{}\"{props}/>",
            esc(&m.id),
            esc(&m.href),
            m.mime
        );
    }
    out.push_str("  </manifest>\n  <spine toc=\"ncx\">\n");
    for ch in chapters {
        let _ = writeln!(out, "    <itemref idref=\"{}\"/>", esc(&ch.id));
    }
    out.push_str("  </spine>\n</package>\n");
    out
}

struct TocNode {
    level: u8,
    title: String,
    href: String,
    children: Vec<TocNode>,
}

fn build_toc_tree(items: &[TocItem]) -> Vec<TocNode> {
    let mut roots: Vec<TocNode> = Vec::new();
    for item in items {
        insert_toc_node(
            &mut roots,
            TocNode {
                level: item.level,
                title: item.title.clone(),
                href: item.href.clone(),
                children: Vec::new(),
            },
        );
    }
    roots
}

fn insert_toc_node(list: &mut Vec<TocNode>, node: TocNode) {
    if let Some(last) = list.last_mut()
        && last.level < node.level
    {
        insert_toc_node(&mut last.children, node);
        return;
    }
    list.push(node);
}

fn emit_toc_ol(items: &[TocItem], out: &mut String) {
    fn render_nodes(nodes: &[TocNode], out: &mut String) {
        if nodes.is_empty() {
            return;
        }
        out.push_str("<ol>");
        for n in nodes {
            let _ = write!(out, "<li><a href=\"{}\">{}</a>", esc(&n.href), esc(&n.title));
            if !n.children.is_empty() {
                render_nodes(&n.children, out);
            }
            out.push_str("</li>");
        }
        out.push_str("</ol>");
    }
    let tree = build_toc_tree(items);
    render_nodes(&tree, out);
}

fn build_nav_xhtml(title: &str, lang: &str, toc: &[TocItem]) -> String {
    let mut ol = String::new();
    emit_toc_ol(toc, &mut ol);
    let toc_heading = if lang.starts_with("zh") { "目录" } else { "Table of Contents" };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <!DOCTYPE html>\n\
        <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{lang}\" lang=\"{lang}\">\n\
        <head>\n\
          <meta charset=\"utf-8\"/>\n\
          <title>{title}</title>\n\
          <link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>\n\
        </head>\n\
        <body>\n\
          <nav epub:type=\"toc\" id=\"toc\">\n\
            <h1>{toc_heading}</h1>\n\
            {ol}\n\
          </nav>\n\
        </body>\n\
        </html>\n",
        lang = esc(lang),
        title = esc(title),
        toc_heading = esc(toc_heading),
    )
}

fn build_ncx_xml(identifier: &str, title: &str, toc: &[TocItem]) -> String {
    fn emit_points(nodes: &[TocNode], order: &mut usize, out: &mut String) {
        for n in nodes {
            let idx = *order;
            *order += 1;
            let _ = write!(
                out,
                "<navPoint id=\"navPoint-{idx}\" playOrder=\"{idx}\">\
                <navLabel><text>{}</text></navLabel>\
                <content src=\"{}\"/>",
                esc(&n.title),
                esc(&n.href)
            );
            emit_points(&n.children, order, out);
            out.push_str("</navPoint>");
        }
    }
    fn max_depth(nodes: &[TocNode]) -> usize {
        nodes.iter().map(|n| 1 + max_depth(&n.children)).max().unwrap_or(0)
    }
    let tree = build_toc_tree(toc);
    let depth = max_depth(&tree).max(1);
    let mut nav_map = String::new();
    let mut order = 1usize;
    emit_points(&tree, &mut order, &mut nav_map);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">\n\
          <head>\n\
            <meta name=\"dtb:uid\" content=\"{id}\"/>\n\
            <meta name=\"dtb:depth\" content=\"{depth}\"/>\n\
            <meta name=\"dtb:totalPageCount\" content=\"0\"/>\n\
            <meta name=\"dtb:maxPageNumber\" content=\"0\"/>\n\
          </head>\n\
          <docTitle><text>{title}</text></docTitle>\n\
          <navMap>{nav_map}</navMap>\n\
        </ncx>\n",
        id = esc(identifier),
        title = esc(title),
    )
}

fn lone_equation(t: &RichText) -> Option<String> {
    match t.runs.as_slice() {
        [run] if t.text == "\u{fffc}" => run.marks.inline.as_ref().and_then(Inline::equation).map(str::to_string),
        _ => None,
    }
}

fn align_style(align: Align) -> &'static str {
    match align {
        Align::Left => "",
        Align::Center => " style=\"text-align:center\"",
        Align::Right => " style=\"text-align:right\"",
        Align::Justify => " style=\"text-align:justify\"",
    }
}

fn rgba_css(c: Rgba) -> String {
    if c.a >= 0.999 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!("rgba({},{},{},{:.3})", c.r, c.g, c.b, c.a.clamp(0., 1.))
    }
}

fn esc(s: &str) -> String {
    let clean = sanitize_xml(s);
    let mut out = String::with_capacity(clean.len());
    xml_esc_into(&clean, &mut out);
    out
}

fn latex_to_mathml(raw: &str, block: bool, out: &mut String) {
    let display = if block { "block" } else { "inline" };
    let _ = write!(out, "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"{display}\">");
    let nodes = parse_latex_math(raw);
    if nodes.is_empty() {
        let _ = write!(out, "<mtext>{}</mtext>", esc(strip_math_delimiters(raw)));
    } else {
        emit_mathml_nodes(&nodes, out);
    }
    out.push_str("</math>");
}

fn emit_mathml_nodes(nodes: &[MathNode], out: &mut String) {
    for n in nodes {
        emit_mathml_node(n, out);
    }
}

fn emit_mathml_single(node: &MathNode, out: &mut String) {
    let before = out.len();
    emit_mathml_node(node, out);
    if out.len() == before {
        out.push_str("<mrow/>");
    }
}

fn emit_mathml_row(nodes: &[MathNode], out: &mut String) {
    if nodes.is_empty() {
        out.push_str("<mrow/>");
    } else if nodes.len() == 1 {
        emit_mathml_single(&nodes[0], out);
    } else {
        out.push_str("<mrow>");
        emit_mathml_nodes(nodes, out);
        out.push_str("</mrow>");
    }
}

fn emit_mathml_node(node: &MathNode, out: &mut String) {
    match node {
        MathNode::Text(s, normal) => {
            if s.is_empty() {
                return;
            }
            if *normal {
                let _ = write!(out, "<mtext>{}</mtext>", esc(s));
            } else if s.chars().all(|c| c.is_ascii_digit() || c == '.') {
                let _ = write!(out, "<mn>{}</mn>", esc(s));
            } else if s.chars().all(|c| c.is_alphabetic()) {
                let _ = write!(out, "<mi>{}</mi>", esc(s));
            } else {
                let _ = write!(out, "<mo>{}</mo>", esc(s));
            }
        }
        MathNode::Group(g) => emit_mathml_row(g, out),
        MathNode::Frac(num, den) => {
            out.push_str("<mfrac>");
            emit_mathml_row(num, out);
            emit_mathml_row(den, out);
            out.push_str("</mfrac>");
        }
        MathNode::Sqrt(deg, body) => match deg {
            Some(d) => {
                out.push_str("<mroot>");
                emit_mathml_row(body, out);
                emit_mathml_row(d, out);
                out.push_str("</mroot>");
            }
            None => {
                out.push_str("<msqrt>");
                emit_mathml_nodes(body, out);
                out.push_str("</msqrt>");
            }
        },
        MathNode::Script { base, sub, sup } => match (sub, sup) {
            (Some(sb), Some(sp)) => {
                out.push_str("<msubsup>");
                emit_mathml_single(base, out);
                emit_mathml_row(sb, out);
                emit_mathml_row(sp, out);
                out.push_str("</msubsup>");
            }
            (Some(sb), None) => {
                out.push_str("<msub>");
                emit_mathml_single(base, out);
                emit_mathml_row(sb, out);
                out.push_str("</msub>");
            }
            (None, Some(sp)) => {
                out.push_str("<msup>");
                emit_mathml_single(base, out);
                emit_mathml_row(sp, out);
                out.push_str("</msup>");
            }
            (None, None) => emit_mathml_node(base, out),
        },
        MathNode::Delim(open, inner, close) => {
            out.push_str("<mrow>");
            if !open.is_empty() {
                let _ = write!(out, "<mo>{}</mo>", esc(open));
            }
            emit_mathml_nodes(inner, out);
            if !close.is_empty() {
                let _ = write!(out, "<mo>{}</mo>", esc(close));
            }
            out.push_str("</mrow>");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_io::ZipArchive;
    use quick_xml::Reader;
    use quick_xml::events::Event;

    fn assert_valid_xml(name: &str, data: &[u8]) {
        let text = std::str::from_utf8(data).unwrap_or_else(|e| panic!("{name}: non-UTF-8: {e}"));
        let mut reader = Reader::from_str(text);
        let mut stack: Vec<(String, usize)> = Vec::new();
        let mut a_depth = 0usize;
        let mut seen_ids = HashSet::new();
        let check_xhtml = name.ends_with(".xhtml");
        let mut inspect_attrs = |e: &quick_xml::events::BytesStart<'_>| {
            if !check_xhtml {
                return;
            }
            for attr in e.attributes().flatten() {
                if attr.key.as_ref() == b"id" {
                    let val = String::from_utf8_lossy(&attr.value).into_owned();
                    assert!(seen_ids.insert(val.clone()), "{name}: duplicate XML id={val:?}");
                }
            }
        };
        loop {
            match reader.read_event() {
                Ok(Event::Start(ref e)) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.1 += 1;
                    }
                    let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    if check_xhtml && tag == "a" {
                        a_depth += 1;
                        assert!(a_depth <= 1, "{name}: nested <a> element detected");
                    }
                    inspect_attrs(e);
                    stack.push((tag, 0));
                }
                Ok(Event::Empty(ref e)) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.1 += 1;
                    }
                    inspect_attrs(e);
                }
                Ok(Event::End(ref e)) => {
                    let (tag, children) = stack.pop().unwrap_or_else(|| panic!("{name}: unbalanced closing tag"));
                    let close = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    assert_eq!(tag, close, "{name}: mismatched tag");
                    if check_xhtml && tag == "a" {
                        a_depth -= 1;
                    }
                    match tag.as_str() {
                        "mfrac" | "mroot" | "msup" | "msub" => {
                            assert_eq!(children, 2, "{name}: <{tag}> requires 2 children, got {children}");
                        }
                        "msubsup" => {
                            assert_eq!(children, 3, "{name}: <msubsup> requires 3 children, got {children}");
                        }
                        _ => {}
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("{name}: invalid XML at {}: {e}\n{text}", reader.error_position()),
            }
        }
        assert!(stack.is_empty(), "{name}: unclosed XML elements");
    }

    fn tiny_png() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&120u32.to_be_bytes());
        v.extend_from_slice(&80u32.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0]);
        v.extend_from_slice(&[0u8; 4]);
        v
    }

    #[test]
    fn epub3_mimetype_position_uncompressed_toc_images_footnotes_and_xml_validity() {
        let dir = crate::vfs::TestDir::new("omn-epub-test");
        let assets = dir.join(".assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("cover.png"), tiny_png()).unwrap();
        std::fs::write(assets.join("diagram.png"), tiny_png()).unwrap();

        let mut p1 = RichText::plain("Hello ");
        p1.push("EPUB", Marks { bold: true, italic: true, link: Some("https://example.org".into()), ..Default::default() });
        p1.push(" ", Marks::default());
        p1.push("unsafe", Marks { link: Some("javascript:alert(1)".into()), ..Default::default() });
        p1.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote("n1".into()))), ..Default::default() });
        p1.push(" again", Marks::default());
        p1.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote("n1".into()))), ..Default::default() });
        p1.push(" ", Marks::default());
        p1.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(r"E = mc^2".into()))), ..Default::default() });

        let mut tbl = Table {
            col_widths: vec![100., 100.],
            header_rows: 1,
            header_col: false,
            caption: Some("Data".into()),
            rows: vec![
                vec![
                    TableCell { blocks: vec![Block::text("Key")], ..TableCell::empty() },
                    TableCell { blocks: vec![Block::text("Value")], ..TableCell::empty() },
                ],
                vec![
                    TableCell { blocks: vec![Block::text("A")], ..TableCell::empty() },
                    TableCell { blocks: vec![Block::text("1")], ..TableCell::empty() },
                ],
            ],
            nowrap: vec![],
        };
        tbl.repair();

        let callout = Block::new(
            BlockKind::Callout {
                emoji: "✨".into(),
                bg: Some(ColorName("light-green".into())),
                border: Some(ColorName("green".into())),
                text_color: None,
                md: None,
            },
            RichText::default(),
        )
        .with_children(vec![Block::text("Callout body")]);

        let doc = Document {
            title: RichText::plain("我的电子书 & Notes"),
            icon: Some("📚".into()),
            cover: Some(Cover { src: ".assets/cover.png".into(), x: 0.5, y: 0.5 }),
            blocks: vec![
                Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("第一章")),
                Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("第一节")),
                Block::new(BlockKind::Text, p1),
                callout,
                Block::new(BlockKind::code("Rust"), RichText::plain("let x = 1 < 2 && 3 > 1;")),
                Block::new(BlockKind::Table(tbl), RichText::default()),
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: ".assets/diagram.png".into(),
                        width: Some(240.),
                        height: None,
                        caption: Some("架构图".into()),
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
                Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("第二章")),
                Block::new(BlockKind::Todo { done: true }, RichText::plain("已完成")),
                Block::new(BlockKind::Todo { done: false }, RichText::plain("待办项")),
                Block::text("[^n1]: 第一条脚注说明。"),
            ],
            props: None,
            comments: vec![],
        };

        let opts = EpubOptions {
            library_dir: Some(&dir),
            base_dir: Some(&dir),
            author: Some("Author Name"),
            identifier: Some("urn:uuid:11111111-2222-3333-4444-555555555555"),
            ..Default::default()
        };

        let (bytes, report) = export_epub_bytes(&doc, &opts).unwrap();
        assert_eq!(report.chapters, 2);
        assert_eq!(report.toc_entries, 3);
        assert_eq!(report.embedded_images, 2);
        assert!(report.missing_assets.is_empty());

        let mut arc = ZipArchive::open(std::io::Cursor::new(bytes.as_slice()), bytes.len() as u64).unwrap();
        let first = &arc.entries[0].clone();
        assert_eq!(first.name, "mimetype");
        assert_eq!(first.method, 0);
        assert_eq!(first.local_header_offset, 0);
        assert_eq!(arc.read_entry_bytes(first, 1024).unwrap(), b"application/epub+zip");
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..58], b"application/epub+zip");

        let mut files = HashMap::new();
        for e in arc.entries.clone() {
            let data = arc.read_entry_bytes(&e, 10_000_000).unwrap();
            if e.name.ends_with(".xml") || e.name.ends_with(".xhtml") || e.name.ends_with(".opf") || e.name.ends_with(".ncx") {
                assert_valid_xml(&e.name, &data);
                files.insert(e.name, String::from_utf8(data).unwrap());
            }
        }

        assert!(files.contains_key("META-INF/container.xml"));
        assert!(files["META-INF/container.xml"].contains("OEBPS/content.opf"));

        let opf = &files["OEBPS/content.opf"];
        assert!(opf.contains("version=\"3.0\""));
        assert!(opf.contains("<dc:language>zh-CN</dc:language>"));
        assert!(opf.contains("properties=\"nav\""));
        assert!(opf.contains("properties=\"cover-image\""));
        assert!(opf.contains("properties=\"mathml\""));
        assert!(opf.contains("href=\"images/img-2.png\""));
        assert!(opf.contains("<itemref idref=\"ch-1\"/>") && opf.contains("<itemref idref=\"ch-2\"/>"));

        let nav = &files["OEBPS/nav.xhtml"];
        assert!(nav.contains("epub:type=\"toc\""));
        assert!(nav.contains("href=\"chapter-1.xhtml#h-1\""));
        assert!(nav.contains("href=\"chapter-1.xhtml#h-2\""));
        assert!(nav.contains("href=\"chapter-2.xhtml#h-3\""));

        let ch1 = &files["OEBPS/chapter-1.xhtml"];
        assert!(ch1.contains("id=\"h-1\"") && ch1.contains("id=\"h-2\""));
        assert!(ch1.contains("images/cover.png") && ch1.contains("images/img-2.png"));
        assert!(ch1.contains("epub:type=\"noteref\"") && ch1.contains("第一条脚注说明。"));
        assert!(ch1.contains("id=\"fnref-1\"") && ch1.contains("id=\"fnref-1-2\""));
        assert!(ch1.contains("<math ") && ch1.contains("<msup>"));
        assert!(ch1.contains("Callout body"));
        assert!(ch1.contains("https://example.org"));
        assert!(!ch1.contains("javascript:alert(1)"));

        let ch2 = &files["OEBPS/chapter-2.xhtml"];
        assert!(ch2.contains("id=\"h-3\""));
        assert!(ch2.contains("☑") && ch2.contains("☐"));

        let out_file = dir.join("book.epub");
        let rep2 = export_epub_to(&doc, &out_file, &opts).unwrap();
        assert_eq!(rep2.chapters, 2);
        assert!(out_file.is_file());
    }

    #[test]
    fn epub3_without_headings_still_produces_valid_nonempty_nav_toc() {
        let doc = Document {
            title: RichText::plain("Plain Note"),
            blocks: vec![Block::text("Just a single paragraph.")],
            ..Default::default()
        };
        let (bytes, report) = export_epub_bytes(&doc, &EpubOptions::default()).unwrap();
        assert_eq!(report.chapters, 1);
        assert_eq!(report.toc_entries, 1);
        let mut arc = ZipArchive::open(std::io::Cursor::new(bytes.as_slice()), bytes.len() as u64).unwrap();
        for e in arc.entries.clone() {
            let data = arc.read_entry_bytes(&e, 10_000_000).unwrap();
            if e.name.ends_with(".xml") || e.name.ends_with(".xhtml") || e.name.ends_with(".opf") || e.name.ends_with(".ncx") {
                assert_valid_xml(&e.name, &data);
            }
        }
        let nav_entry = arc.entries.iter().find(|e| e.name == "OEBPS/nav.xhtml").unwrap().clone();
        let nav = String::from_utf8(arc.read_entry_bytes(&nav_entry, 1_000_000).unwrap()).unwrap();
        assert!(nav.contains("href=\"chapter-1.xhtml\""));
        assert!(nav.contains("Plain Note"));
    }

    #[test]
    fn epub3_irregular_heading_nesting_code_structure_and_toc_link_targets() {
        let mut link_rt = RichText::default();
        link_rt.push("Jump to Deep", Marks { link: Some("#deep-section".into()), ..Default::default() });
        let mut tbl = Table {
            col_widths: vec![100., 100.],
            header_rows: 1,
            header_col: false,
            caption: None,
            rows: vec![
                vec![
                    TableCell { blocks: vec![Block::text("SpanHeader")], bg: None, valign: None, colspan: 1, rowspan: 2 },
                    TableCell { blocks: vec![Block::text("TopRight")], bg: None, valign: None, colspan: 1, rowspan: 1 },
                ],
                vec![
                    TableCell::covered(),
                    TableCell { blocks: vec![Block::text("BotRight")], bg: None, valign: None, colspan: 1, rowspan: 1 },
                ],
            ],
            nowrap: vec![],
        };
        tbl.repair();

        let doc = Document {
            title: RichText::plain("Nested Headings"),
            blocks: vec![
                Block::new(BlockKind::Heading { level: 3, seq_auto: false }, RichText::plain("Opening H3")),
                Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("Main H1")),
                Block::new(BlockKind::Heading { level: 4, seq_auto: false }, RichText::plain("Deep Section")),
                Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("Sibling H2")),
                Block::new(BlockKind::Text, link_rt),
                Block::new(BlockKind::Ordered { seq: Some(5) }, RichText::plain("Five")),
                Block::new(BlockKind::Ordered { seq: Some(1) }, RichText::plain("Restart One")),
                Block::new(BlockKind::code("Python"), RichText::plain("print(1)")),
                Block::new(BlockKind::Table(tbl), RichText::default()),
            ],
            ..Default::default()
        };
        let opts = EpubOptions { split_chapters: false, ..Default::default() };
        let (bytes, rep) = export_epub_bytes(&doc, &opts).unwrap();
        assert_eq!(rep.chapters, 1);
        assert_eq!(rep.toc_entries, 4);

        let mut arc = ZipArchive::open(std::io::Cursor::new(bytes.as_slice()), bytes.len() as u64).unwrap();
        let mut files = HashMap::new();
        for e in arc.entries.clone() {
            let data = arc.read_entry_bytes(&e, 10_000_000).unwrap();
            if e.name.ends_with(".xml") || e.name.ends_with(".xhtml") || e.name.ends_with(".opf") || e.name.ends_with(".ncx") {
                assert_valid_xml(&e.name, &data);
                files.insert(e.name, String::from_utf8(data).unwrap());
            }
        }
        let nav = &files["OEBPS/nav.xhtml"];
        let ch1 = &files["OEBPS/chapter-1.xhtml"];
        for id in ["h-1", "h-2", "h-3", "h-4"] {
            assert!(nav.contains(&format!("href=\"chapter-1.xhtml#{id}\"")), "nav missing {id}");
            assert!(ch1.contains(&format!("id=\"{id}\"")), "chapter missing {id}");
        }
        assert!(ch1.contains("href=\"#h-3\""));
        assert!(ch1.contains("<ol start=\"5\">") && ch1.contains("</ol><ol>"));
        assert!(ch1.contains("<div class=\"code-block\"><div class=\"code-lang\">Python</div><pre><code>print(1)</code></pre></div>"));
        assert!(!ch1.contains("<thead>"), "rowspan crossing header must not emit invalid thead boundary");
        assert!(files["OEBPS/toc.ncx"].contains("<meta name=\"dtb:depth\" content=\"2\"/>"));
    }

    #[test]
    fn epub3_mathml_arity_no_nested_anchors_nested_footnotes_svg_and_flat_ncx_depth() {
        let dir = crate::vfs::TestDir::new("omn-epub-spec-edge");
        std::fs::write(dir.join("vec.svg"), b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"></svg>").unwrap();

        let mut rt = RichText::default();
        rt.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(r"^2 + \frac{\text{}}{x} + \sqrt[\text{}]{} + _{i}^{}".into()))), ..Default::default() });
        rt.push(" ", Marks::default());
        rt.push("\u{fffc}", Marks {
            link: Some("https://outer.example.com".into()),
            inline: Some(crate::docxml::to_inline(InlineKind::Footnote("a".into()))),
            ..Default::default()
        });
        rt.push(" ", Marks::default());
        rt.push("\u{fffc}", Marks {
            link: Some("https://outer.example.com".into()),
            inline: Some(crate::docxml::to_inline(InlineKind::Button(InlineButton {
                text: "Open".into(),
                action: ButtonAction::OpenLink,
                src: "https://inner.example.com".into(),
                color: BUTTON_DEFAULT_COLOR.into(),
            }))),
            ..Default::default()
        });

        let mut fn_a = RichText::plain("[^a]: Footnote A citing ");
        fn_a.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote("b".into()))), ..Default::default() });
        let fn_b = Block::text("[^b]: Footnote B body.");

        let doc = Document {
            title: RichText::plain("Spec Edge"),
            blocks: vec![
                Block::new(BlockKind::Text, rt),
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: "vec.svg".into(),
                        width: None,
                        height: None,
                        caption: Some("Vector".into()),
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
                Block::new(BlockKind::Text, fn_a),
                fn_b,
            ],
            ..Default::default()
        };

        let (bytes, rep) = export_epub_bytes(&doc, &EpubOptions { base_dir: Some(&dir), ..Default::default() }).unwrap();
        assert_eq!(rep.embedded_images, 1);
        let mut arc = ZipArchive::open(std::io::Cursor::new(bytes.as_slice()), bytes.len() as u64).unwrap();
        let mut files = HashMap::new();
        for e in arc.entries.clone() {
            let data = arc.read_entry_bytes(&e, 10_000_000).unwrap();
            if e.name.ends_with(".xml") || e.name.ends_with(".xhtml") || e.name.ends_with(".opf") || e.name.ends_with(".ncx") {
                assert_valid_xml(&e.name, &data);
                files.insert(e.name, String::from_utf8(data).unwrap());
            }
        }
        assert!(files["OEBPS/content.opf"].contains("media-type=\"image/svg+xml\""));
        assert!(files["OEBPS/toc.ncx"].contains("<meta name=\"dtb:depth\" content=\"1\"/>"));
        let ch1 = &files["OEBPS/chapter-1.xhtml"];
        assert!(ch1.contains("<sup>[b]</sup>") && !ch1.contains("href=\"#fn-2\""));
        assert!(ch1.contains("https://inner.example.com") && !ch1.contains("https://outer.example.com"));
    }
}
