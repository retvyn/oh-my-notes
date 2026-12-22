use crate::model::*;
use crate::palette::Rgba;
use crate::vfs::PathExt as _;
use anyhow::{Context as _, Result};
use base64::Engine as _;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
const CONTENT_WIDTH_TWIPS: u32 = 9026;
const MAX_IMAGE_EMU_W: u64 = 5_486_400;
const MAX_IMAGE_EMU_H: u64 = 7_315_200;
const EMU_PER_PX: u64 = 9525;
const MAX_MATH_DEPTH: usize = 32;

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const M_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

const REL_OFFICE_DOC: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const REL_CORE_PROPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const REL_EXT_PROPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
const REL_STYLES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
const REL_NUMBERING: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
const REL_SETTINGS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";
const REL_FOOTNOTES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
const REL_HYPERLINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const REL_IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";

pub type ImageTranscoder<'a> = &'a dyn Fn(&[u8], &str) -> Option<(Vec<u8>, u32, u32)>;

#[derive(Clone, Default)]
pub struct DocxOptions<'a> {
    pub library_dir: Option<&'a Path>,
    pub base_dir: Option<&'a Path>,
    pub sub_pages: &'a [String],
    pub author: Option<&'a str>,
    pub transcode_to_png: Option<ImageTranscoder<'a>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocxReport {
    pub bytes_written: usize,
    pub embedded_images: usize,
    pub missing_assets: Vec<String>,
}

pub fn export_docx_bytes(doc: &Document, opts: &DocxOptions) -> Result<(Vec<u8>, DocxReport)> {
    let now = crate::time::now();
    let built = build_package(doc, opts, now)?;
    let bytes = crate::zip_io::pack_bytes(|z| {
        for (name, data) in &built.entries {
            z.add_bytes(name, data, now)?;
        }
        Ok(())
    })?;
    let report = DocxReport {
        bytes_written: bytes.len(),
        embedded_images: built.embedded_images,
        missing_assets: built.missing_assets,
    };
    Ok((bytes, report))
}

#[cfg(not(target_family = "wasm"))]
pub fn export_docx_to(doc: &Document, out: &Path, opts: &DocxOptions) -> Result<DocxReport> {
    let now = crate::time::now();
    let built = build_package(doc, opts, now)?;
    let written = crate::zip_io::write_atomic(out, ".omn-docx-", ".tmp", |z| {
        for (name, data) in &built.entries {
            z.add_bytes(name, data, now)?;
        }
        Ok(())
    })
    .with_context(|| format!("导出 Word 文档失败：{}", out.display()))?;
    Ok(DocxReport {
        bytes_written: written as usize,
        embedded_images: built.embedded_images,
        missing_assets: built.missing_assets,
    })
}

struct BuiltPackage {
    entries: Vec<(String, Vec<u8>)>,
    embedded_images: usize,
    missing_assets: Vec<String>,
}

#[derive(Clone)]
struct RelEntry {
    id: String,
    rel_type: &'static str,
    target: String,
    external: bool,
}

#[derive(Clone)]
struct MediaEntry {
    archive_path: String,
    ext: &'static str,
    mime: &'static str,
    bytes: Vec<u8>,
}

#[derive(Clone)]
struct FootnoteDef {
    num_id: u32,
    body: RichText,
}

#[derive(Clone)]
struct OrderedInstance {
    num_id: u32,
    start_overrides: BTreeMap<usize, u32>,
}

fn build_package(doc: &Document, opts: &DocxOptions, now: u64) -> Result<BuiltPackage> {
    let mut b = DocxBuilder::new(doc, opts);
    let document_xml = b.render_document(doc);
    let has_footnotes = !b.footnotes.is_empty();

    let mut rels = vec![
        RelEntry { id: "rId1".into(), rel_type: REL_STYLES, target: "styles.xml".into(), external: false },
        RelEntry { id: "rId2".into(), rel_type: REL_NUMBERING, target: "numbering.xml".into(), external: false },
        RelEntry { id: "rId3".into(), rel_type: REL_SETTINGS, target: "settings.xml".into(), external: false },
    ];
    if has_footnotes {
        rels.push(RelEntry { id: "rId4".into(), rel_type: REL_FOOTNOTES, target: "footnotes.xml".into(), external: false });
    }
    rels.extend(b.extra_rels.iter().cloned());

    let mut media_exts: BTreeMap<&'static str, &'static str> = BTreeMap::new();
    for m in &b.media {
        media_exts.insert(m.ext, m.mime);
    }

    let content_types = build_content_types(&media_exts, has_footnotes);
    let root_rels = build_root_rels();
    let doc_rels = build_rels_xml(&rels);
    let styles_xml = build_styles_xml();
    let numbering_xml = build_numbering_xml(&b.ordered_instances);
    let settings_xml = build_settings_xml();
    let title = display_title(&doc.title.text);
    let author = opts.author.unwrap_or("Oh My Notes");
    let core_xml = build_core_props_xml(&title, author, now);
    let app_xml = build_app_props_xml();

    let mut entries = vec![
        ("[Content_Types].xml".into(), content_types.into_bytes()),
        ("_rels/.rels".into(), root_rels.into_bytes()),
        ("docProps/core.xml".into(), core_xml.into_bytes()),
        ("docProps/app.xml".into(), app_xml.into_bytes()),
        ("word/document.xml".into(), document_xml.into_bytes()),
        ("word/styles.xml".into(), styles_xml.into_bytes()),
        ("word/numbering.xml".into(), numbering_xml.into_bytes()),
        ("word/settings.xml".into(), settings_xml.into_bytes()),
        ("word/_rels/document.xml.rels".into(), doc_rels.into_bytes()),
    ];

    if has_footnotes {
        let footnotes_xml = b.render_footnotes_xml();
        entries.push(("word/footnotes.xml".into(), footnotes_xml.into_bytes()));
        if !b.footnote_rels.is_empty() {
            let fn_rels = build_rels_xml(&b.footnote_rels);
            entries.push(("word/_rels/footnotes.xml.rels".into(), fn_rels.into_bytes()));
        }
    }

    for m in &b.media {
        entries.push((m.archive_path.clone(), m.bytes.clone()));
    }

    Ok(BuiltPackage {
        entries,
        embedded_images: b.media.len(),
        missing_assets: b.missing_assets.into_iter().collect(),
    })
}

struct DocxBuilder<'a> {
    opts: &'a DocxOptions<'a>,
    headings: rustc_hash::FxHashMap<BlockId, String>,
    toc_entries: Vec<(u8, String)>,
    next_rel_num: u32,
    next_doc_pr_id: u32,
    extra_rels: Vec<RelEntry>,
    hyperlink_rels: HashMap<String, String>,
    in_footnotes: bool,
    next_fn_rel_num: u32,
    footnote_rels: Vec<RelEntry>,
    footnote_hyperlink_rels: HashMap<String, String>,
    media: Vec<MediaEntry>,
    media_cache: HashMap<String, (String, u32, u32)>,
    missing_assets: BTreeSet<String>,
    ordered_instances: Vec<OrderedInstance>,
    next_num_id: u32,
    footnotes: Vec<FootnoteDef>,
    footnote_map: HashMap<String, u32>,
    emitted_footnote_ids: HashSet<u32>,
    consumed_footnote_blocks: HashSet<BlockId>,
}

impl<'a> DocxBuilder<'a> {
    fn new(doc: &Document, opts: &'a DocxOptions<'a>) -> Self {
        let headings = crate::editor::core::heading_orders(&doc.blocks);
        let mut toc_entries = Vec::new();
        collect_toc(&doc.blocks, &mut toc_entries);
        let (footnotes, footnote_map, consumed_footnote_blocks) = collect_footnotes(doc);
        let next_rel_num = if footnotes.is_empty() { 4 } else { 5 };
        Self {
            opts,
            headings,
            toc_entries,
            next_rel_num,
            next_doc_pr_id: 1,
            extra_rels: Vec::new(),
            hyperlink_rels: HashMap::new(),
            in_footnotes: false,
            next_fn_rel_num: 1,
            footnote_rels: Vec::new(),
            footnote_hyperlink_rels: HashMap::new(),
            media: Vec::new(),
            media_cache: HashMap::new(),
            missing_assets: BTreeSet::new(),
            ordered_instances: Vec::new(),
            next_num_id: 2,
            footnotes,
            footnote_map,
            emitted_footnote_ids: HashSet::new(),
            consumed_footnote_blocks,
        }
    }

    fn alloc_rel(&mut self, rel_type: &'static str, target: String, external: bool) -> String {
        let id = format!("rId{}", self.next_rel_num);
        self.next_rel_num += 1;
        self.extra_rels.push(RelEntry { id: id.clone(), rel_type, target, external });
        id
    }

    fn hyperlink_rel(&mut self, url: &str) -> String {
        if self.in_footnotes {
            if let Some(id) = self.footnote_hyperlink_rels.get(url) {
                return id.clone();
            }
            let id = format!("rId{}", self.next_fn_rel_num);
            self.next_fn_rel_num += 1;
            self.footnote_rels.push(RelEntry {
                id: id.clone(),
                rel_type: REL_HYPERLINK,
                target: url.to_string(),
                external: true,
            });
            self.footnote_hyperlink_rels.insert(url.to_string(), id.clone());
            return id;
        }
        if let Some(id) = self.hyperlink_rels.get(url) {
            return id.clone();
        }
        let id = self.alloc_rel(REL_HYPERLINK, url.to_string(), true);
        self.hyperlink_rels.insert(url.to_string(), id.clone());
        id
    }

    fn alloc_ordered_num(&mut self, depth: usize, start: u32) -> u32 {
        let num_id = self.next_num_id;
        self.next_num_id += 1;
        let mut start_overrides = BTreeMap::new();
        start_overrides.insert(depth.min(8), start.max(1));
        self.ordered_instances.push(OrderedInstance { num_id, start_overrides });
        num_id
    }

    fn alloc_doc_pr(&mut self) -> u32 {
        let id = self.next_doc_pr_id;
        self.next_doc_pr_id += 1;
        id
    }

    fn embed_image(&mut self, src: &str) -> Option<(String, u32, u32)> {
        if let Some(cached) = self.media_cache.get(src) {
            return Some(cached.clone());
        }
        let allow_svg = self.opts.transcode_to_png.is_some();
        let Some(mut loaded) = resolve_image(src, self.opts.library_dir, self.opts.base_dir, allow_svg) else {
            self.missing_assets.insert(src.to_string());
            return None;
        };
        if matches!(loaded.ext, "webp" | "svg") {
            if let Some(transcode) = self.opts.transcode_to_png
                && let Some((png_bytes, w, h)) = transcode(&loaded.bytes, loaded.ext)
            {
                loaded.bytes = png_bytes;
                loaded.ext = "png";
                loaded.mime = "image/png";
                if w > 0 && h > 0 {
                    loaded.width_px = w;
                    loaded.height_px = h;
                }
            } else if loaded.ext == "svg" {
                self.missing_assets.insert(src.to_string());
                return None;
            }
        }
        let idx = self.media.len() + 1;
        let rel_target = format!("media/image{idx}.{}", loaded.ext);
        let archive_path = format!("word/{rel_target}");
        let rel_id = self.alloc_rel(REL_IMAGE, rel_target, false);
        self.media.push(MediaEntry {
            archive_path,
            ext: loaded.ext,
            mime: loaded.mime,
            bytes: loaded.bytes,
        });
        let info = (rel_id, loaded.width_px, loaded.height_px);
        self.media_cache.insert(src.to_string(), info.clone());
        Some(info)
    }

    fn render_document(&mut self, doc: &Document) -> String {
        let mut out = String::with_capacity(8192);
        let _ = write!(
            out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
            <w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:wp=\"{WP_NS}\" xmlns:a=\"{A_NS}\" xmlns:pic=\"{PIC_NS}\" xmlns:m=\"{M_NS}\">\
            <w:body>"
        );

        if let Some(cover) = &doc.cover
            && let Some((rel_id, nw, nh)) = self.embed_image(&cover.src)
        {
            self.write_image_paragraph(&rel_id, nw, nh, Some(600.), None, Align::Center, &mut out);
        }

        let title_str = display_title(&doc.title.text);
        let full_title = match doc.icon.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(icon) => format!("{icon} {title_str}"),
            None => title_str,
        };
        if !full_title.is_empty() {
            out.push_str("<w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr>");
            self.write_plain_run(&full_title, &RunOverride::default(), &mut out);
            out.push_str("</w:p>");
        }

        self.write_blocks(&doc.blocks, 0, 0, None, &mut out);

        out.push_str(
            "<w:sectPr>\
                <w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
                <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>\
            </w:sectPr>\
            </w:body></w:document>",
        );
        out
    }

    fn render_footnotes_xml(&mut self) -> String {
        let mut out = String::with_capacity(1024);
        let _ = write!(
            out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
            <w:footnotes xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\" xmlns:m=\"{M_NS}\">\
            <w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>\
            <w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"
        );
        let defs = self.footnotes.clone();
        self.in_footnotes = true;
        for def in &defs {
            let _ = write!(
                out,
                "<w:footnote w:id=\"{}\"><w:p><w:pPr><w:pStyle w:val=\"FootnoteText\"/></w:pPr>\
                <w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r>\
                <w:r><w:t xml:space=\"preserve\"> </w:t></w:r>",
                def.num_id
            );
            self.write_richtext(&def.body, &RunOverride::default(), &mut out);
            out.push_str("</w:p></w:footnote>");
        }
        self.in_footnotes = false;
        out.push_str("</w:footnotes>");
        out
    }

    fn write_blocks(
        &mut self,
        list: &[Block],
        depth: usize,
        quote_depth: usize,
        default_text_hex: Option<&str>,
        out: &mut String,
    ) {
        let mut active_ordered_num: Option<u32> = None;
        for (idx, b) in list.iter().enumerate() {
            if self.consumed_footnote_blocks.contains(&b.id) {
                active_ordered_num = None;
                continue;
            }
            let ordered_num = match b.kind {
                BlockKind::Ordered { seq } => {
                    let num_id = match (active_ordered_num, seq) {
                        (Some(existing), None) => existing,
                        (_, start) => {
                            let n = start.unwrap_or_else(|| crate::editor::core::ordered_number(list, idx).max(1));
                            let allocated = self.alloc_ordered_num(depth, n);
                            active_ordered_num = Some(allocated);
                            allocated
                        }
                    };
                    Some(num_id)
                }
                _ => {
                    active_ordered_num = None;
                    None
                }
            };
            self.write_block(b, depth, quote_depth, ordered_num, default_text_hex, out);
        }
    }

    fn write_block(
        &mut self,
        b: &Block,
        depth: usize,
        quote_depth: usize,
        ordered_num: Option<u32>,
        default_text_hex: Option<&str>,
        out: &mut String,
    ) {
        let block_fill = b.bg.as_ref().filter(|_| b.kind.takes_bg()).and_then(|c| block_bg_hex(&c.0));
        let run_ov = RunOverride {
            default_color: default_text_hex.map(str::to_string),
            ..Default::default()
        };

        match &b.kind {
            BlockKind::Text => {
                if let Some(src) = lone_equation(&b.text) {
                    out.push_str("<w:p><w:pPr>");
                    write_p_props(None, None, quote_depth, depth, block_fill.as_deref(), Align::Center, false, out);
                    out.push_str("</w:pPr><m:oMathPara><m:oMath>");
                    latex_to_omml(&src, out);
                    out.push_str("</m:oMath></m:oMathPara></w:p>");
                } else if b.is_toc() && !self.toc_entries.is_empty() {
                    let entries = self.toc_entries.clone();
                    for (lvl, text) in entries {
                        let indent = (lvl.saturating_sub(1) as u32) * 320;
                        let _ = write!(
                            out,
                            "<w:p><w:pPr><w:spacing w:before=\"40\" w:after=\"40\"/><w:ind w:left=\"{indent}\"/></w:pPr>"
                        );
                        self.write_plain_run(&text, &run_ov, out);
                        out.push_str("</w:p>");
                    }
                } else {
                    out.push_str("<w:p><w:pPr>");
                    write_p_props(None, None, quote_depth, depth, block_fill.as_deref(), b.align, false, out);
                    out.push_str("</w:pPr>");
                    self.write_richtext(&b.text, &run_ov, out);
                    out.push_str("</w:p>");
                }
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, quote_depth, default_text_hex, out);
                }
            }
            BlockKind::Heading { level, .. } => {
                let lvl = (*level).clamp(1, 6);
                let style = format!("Heading{lvl}");
                out.push_str("<w:p><w:pPr>");
                write_p_props(Some(&style), None, quote_depth, depth, block_fill.as_deref(), b.align, true, out);
                out.push_str("</w:pPr>");
                if let Some(num) = self.headings.get(&b.id).cloned() {
                    let prefix = format!("{num} ");
                    let ov = RunOverride {
                        default_color: Some("737477".into()),
                        ..Default::default()
                    };
                    self.write_plain_run(&prefix, &ov, out);
                }
                self.write_richtext(&b.text, &run_ov, out);
                out.push_str("</w:p>");
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, quote_depth, default_text_hex, out);
                }
            }
            BlockKind::Bullet => {
                out.push_str("<w:p><w:pPr>");
                write_p_props(Some("ListParagraph"), Some((1, depth.min(8))), quote_depth, 0, block_fill.as_deref(), b.align, false, out);
                out.push_str("</w:pPr>");
                self.write_richtext(&b.text, &run_ov, out);
                out.push_str("</w:p>");
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, quote_depth, default_text_hex, out);
                }
            }
            BlockKind::Ordered { .. } => {
                let num_id = ordered_num.unwrap_or_else(|| self.alloc_ordered_num(depth, 1));
                out.push_str("<w:p><w:pPr>");
                write_p_props(Some("ListParagraph"), Some((num_id, depth.min(8))), quote_depth, 0, block_fill.as_deref(), b.align, false, out);
                out.push_str("</w:pPr>");
                self.write_richtext(&b.text, &run_ov, out);
                out.push_str("</w:p>");
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, quote_depth, default_text_hex, out);
                }
            }
            BlockKind::Todo { done } => {
                let left = (depth as u32 + 1) * 360 + (quote_depth as u32) * 360;
                out.push_str("<w:p><w:pPr>");
                out.push_str("<w:pStyle w:val=\"ListParagraph\"/>");
                if quote_depth > 0 {
                    out.push_str("<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"8\" w:color=\"9BA1A6\"/></w:pBdr>");
                }
                if let Some(fill) = &block_fill {
                    let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
                }
                let _ = write!(out, "<w:ind w:left=\"{left}\" w:hanging=\"280\"/>");
                write_jc(b.align, out);
                out.push_str("</w:pPr>");
                let box_char = if *done { "☑ " } else { "☐ " };
                let box_ov = RunOverride {
                    default_color: Some(if *done { "3A85F7" } else { "646A73" }.into()),
                    ..Default::default()
                };
                self.write_plain_run(box_char, &box_ov, out);
                let text_ov = if *done {
                    RunOverride {
                        default_color: Some("8F959E".into()),
                        force_strike: true,
                        ..Default::default()
                    }
                } else {
                    run_ov
                };
                self.write_richtext(&b.text, &text_ov, out);
                out.push_str("</w:p>");
                if !b.children.is_empty() {
                    self.write_blocks(&b.children, depth + 1, quote_depth, default_text_hex, out);
                }
            }
            BlockKind::Quote => {
                if b.children.is_empty() {
                    out.push_str("<w:p><w:pPr>");
                    write_p_props(Some("Quote"), None, quote_depth + 1, depth, block_fill.as_deref(), b.align, false, out);
                    out.push_str("</w:pPr>");
                    self.write_richtext(&b.text, &run_ov, out);
                    out.push_str("</w:p>");
                } else {
                    self.write_blocks(&b.children, depth, quote_depth + 1, default_text_hex, out);
                }
            }
            BlockKind::Callout { emoji, bg, border, text_color, .. } => {
                let fill = bg.as_ref().and_then(|c| callout_bg_hex(&c.0)).unwrap_or_else(|| "FFF5EB".into());
                let line = border.as_ref().and_then(|c| callout_border_hex(&c.0)).unwrap_or_else(|| "FED4A4".into());
                let tc = text_color.as_ref().and_then(|c| text_hex(&c.0));
                let _ = write!(
                    out,
                    "<w:tbl><w:tblPr>\
                    <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
                    <w:tblBorders>\
                        <w:top w:val=\"single\" w:sz=\"6\" w:space=\"0\" w:color=\"{line}\"/>\
                        <w:left w:val=\"single\" w:sz=\"24\" w:space=\"0\" w:color=\"{line}\"/>\
                        <w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"0\" w:color=\"{line}\"/>\
                        <w:right w:val=\"single\" w:sz=\"6\" w:space=\"0\" w:color=\"{line}\"/>\
                    </w:tblBorders>\
                    <w:tblCellMar><w:top w:w=\"140\" w:type=\"dxa\"/><w:left w:w=\"180\" w:type=\"dxa\"/><w:bottom w:w=\"140\" w:type=\"dxa\"/><w:right w:w=\"180\" w:type=\"dxa\"/></w:tblCellMar>\
                    </w:tblPr>\
                    <w:tblGrid><w:gridCol w:w=\"{CONTENT_WIDTH_TWIPS}\"/></w:tblGrid>\
                    <w:tr><w:tc><w:tcPr><w:tcW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/></w:tcPr>"
                );
                let emoji_trimmed = emoji.trim();
                if !emoji_trimmed.is_empty() && b.children.is_empty() {
                    out.push_str("<w:p>");
                    self.write_plain_run(emoji_trimmed, &RunOverride { default_color: tc.clone(), ..Default::default() }, out);
                    out.push_str("</w:p>");
                } else {
                    if !emoji_trimmed.is_empty() {
                        out.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"60\"/></w:pPr>");
                        self.write_plain_run(emoji_trimmed, &RunOverride { default_color: tc.clone(), force_bold: true, ..Default::default() }, out);
                        out.push_str("</w:p>");
                    }
                    self.write_blocks(&b.children, 0, 0, tc.as_deref(), out);
                    ensure_cell_has_paragraph(out);
                }
                out.push_str("</w:tc></w:tr></w:tbl>");
                out.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"80\"/></w:pPr></w:p>");
            }
            BlockKind::Code { lang, caption, .. } => {
                let _ = write!(
                    out,
                    "<w:tbl><w:tblPr>\
                    <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
                    <w:tblBorders>\
                        <w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E2E3E3\"/>\
                        <w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E2E3E3\"/>\
                        <w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E2E3E3\"/>\
                        <w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"E2E3E3\"/>\
                    </w:tblBorders>\
                    <w:tblCellMar><w:top w:w=\"120\" w:type=\"dxa\"/><w:left w:w=\"160\" w:type=\"dxa\"/><w:bottom w:w=\"120\" w:type=\"dxa\"/><w:right w:w=\"160\" w:type=\"dxa\"/></w:tblCellMar>\
                    </w:tblPr>\
                    <w:tblGrid><w:gridCol w:w=\"{CONTENT_WIDTH_TWIPS}\"/></w:tblGrid>\
                    <w:tr><w:tc><w:tcPr><w:tcW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F5F6F7\"/></w:tcPr>"
                );
                let lang_trimmed = lang.trim();
                if !lang_trimmed.is_empty() && !lang_trimmed.eq_ignore_ascii_case(crate::lang::PLAIN) {
                    out.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"60\"/></w:pPr>");
                    self.write_plain_run(
                        lang_trimmed,
                        &RunOverride {
                            default_color: Some("737477".into()),
                            size_half_pts: Some(16),
                            ..Default::default()
                        },
                        out,
                    );
                    out.push_str("</w:p>");
                }
                let code_ov = RunOverride {
                    default_color: Some("24292F".into()),
                    force_mono: true,
                    size_half_pts: Some(19),
                    ..Default::default()
                };
                let lines: Vec<&str> = b.text.text.split('\n').collect();
                for line in lines {
                    out.push_str("<w:p><w:pPr><w:pStyle w:val=\"CodeBlock\"/><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>");
                    if !line.is_empty() {
                        self.write_plain_run(line, &code_ov, out);
                    }
                    out.push_str("</w:p>");
                }
                out.push_str("</w:tc></w:tr></w:tbl>");
                if let Some(cap) = caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                    out.push_str("<w:p><w:pPr><w:spacing w:before=\"60\" w:after=\"120\"/><w:jc w:val=\"center\"/></w:pPr>");
                    self.write_plain_run(cap, &RunOverride { default_color: Some("7E8287".into()), size_half_pts: Some(18), force_italic: true, ..Default::default() }, out);
                    out.push_str("</w:p>");
                } else {
                    out.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"80\"/></w:pPr></w:p>");
                }
            }
            BlockKind::Divider => {
                out.push_str(
                    "<w:p><w:pPr>\
                    <w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"D0D3D6\"/></w:pBdr>\
                    <w:spacing w:before=\"120\" w:after=\"120\"/>\
                    </w:pPr></w:p>",
                );
            }
            BlockKind::Image { src, width, height, caption, .. } => {
                if let Some((rel_id, nw, nh)) = self.embed_image(src) {
                    self.write_image_paragraph(&rel_id, nw, nh, *width, *height, b.align, out);
                } else {
                    let fallback = caption
                        .as_deref()
                        .map(str::trim)
                        .filter(|c| !c.is_empty())
                        .map(|c| format!("[图片: {c}]"))
                        .unwrap_or_else(|| format!("[图片不可用: {src}]"));
                    out.push_str("<w:p><w:pPr>");
                    write_p_props(None, None, quote_depth, depth, Some("F5F6F7"), b.align, false, out);
                    out.push_str("</w:pPr>");
                    self.write_plain_run(&fallback, &RunOverride { default_color: Some("7E8287".into()), force_italic: true, ..Default::default() }, out);
                    out.push_str("</w:p>");
                }
                if let Some(cap) = caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                    out.push_str("<w:p><w:pPr><w:spacing w:before=\"40\" w:after=\"120\"/><w:jc w:val=\"center\"/></w:pPr>");
                    self.write_plain_run(cap, &RunOverride { default_color: Some("7E8287".into()), size_half_pts: Some(18), force_italic: true, ..Default::default() }, out);
                    out.push_str("</w:p>");
                }
            }
            BlockKind::Table(t) => self.write_table(t, out),
            BlockKind::Grid => self.write_grid(&b.children, default_text_hex, out),
            BlockKind::Column { .. } => self.write_blocks(&b.children, depth, quote_depth, default_text_hex, out),
            BlockKind::File(f) => {
                out.push_str("<w:p><w:pPr>");
                write_p_props(None, None, quote_depth, depth, Some("F5F6F7"), b.align, false, out);
                out.push_str("</w:pPr>");
                let label = format!("📎 {}", f.name);
                self.write_plain_run(&label, &run_ov, out);
                out.push_str("</w:p>");
            }
            BlockKind::DataTable(t) => {
                let root = self.opts.library_dir.map(Path::to_path_buf).unwrap_or_else(crate::store::Store::active_dir);
                let grid = crate::table::block_grid(&root, t);
                if !grid.is_empty() {
                    let ncols = grid.iter().map(Vec::len).max().unwrap_or(1).max(1);
                    let rows = grid
                        .into_iter()
                        .map(|r| {
                            let mut cells: Vec<TableCell> = r
                                .into_iter()
                                .map(|s| TableCell { blocks: vec![Block::text(&s)], ..TableCell::empty() })
                                .collect();
                            cells.resize_with(ncols, TableCell::empty);
                            cells
                        })
                        .collect();
                    let synthetic = Table {
                        col_widths: vec![Table::DEFAULT_WIDTH; ncols],
                        header_rows: 1,
                        header_col: false,
                        caption: None,
                        rows,
                        nowrap: vec![],
                    };
                    self.write_table(&synthetic, out);
                }
            }
            BlockKind::Board(bd) => {
                let text = bd.plain_text();
                if !text.trim().is_empty() {
                    out.push_str("<w:p><w:pPr>");
                    write_p_props(None, None, quote_depth, depth, Some("F5F6F7"), b.align, false, out);
                    out.push_str("</w:pPr>");
                    self.write_plain_run(&text, &run_ov, out);
                    out.push_str("</w:p>");
                }
            }
            BlockKind::Countdown(c) => {
                let label = if c.by_date && !c.date.is_empty() {
                    if c.time.is_empty() { format!("⏱ {}", c.date) } else { format!("⏱ {} {}", c.date, c.time) }
                } else {
                    format!("⏱ {}d {}h {}m {}s", c.dhms[0], c.dhms[1], c.dhms[2], c.dhms[3])
                };
                out.push_str("<w:p><w:pPr>");
                write_p_props(None, None, quote_depth, depth, None, Align::Center, false, out);
                out.push_str("</w:pPr>");
                self.write_plain_run(&label, &run_ov, out);
                out.push_str("</w:p>");
            }
            BlockKind::SubPageList => {
                for title in self.opts.sub_pages {
                    out.push_str("<w:p><w:pPr>");
                    write_p_props(Some("ListParagraph"), Some((1, depth.min(8))), quote_depth, 0, None, Align::Left, false, out);
                    out.push_str("</w:pPr>");
                    let label = format!("📄 {}", display_title(title));
                    self.write_plain_run(&label, &run_ov, out);
                    out.push_str("</w:p>");
                }
            }
            BlockKind::Raw { xml, .. } => match crate::docxml::raw_summary(xml) {
                (text, Some(link)) if crate::paste::link_ok(&link) => {
                    let label = if text.is_empty() { link.as_str() } else { text.as_str() };
                    out.push_str("<w:p>");
                    let rel_id = self.hyperlink_rel(&link);
                    let _ = write!(out, "<w:hyperlink r:id=\"{rel_id}\" w:history=\"1\">");
                    self.write_plain_run(label, &RunOverride { is_hyperlink: true, ..Default::default() }, out);
                    out.push_str("</w:hyperlink></w:p>");
                }
                (text, _) if !text.trim().is_empty() => {
                    out.push_str("<w:p>");
                    self.write_plain_run(&text, &RunOverride { default_color: Some("737477".into()), ..Default::default() }, out);
                    out.push_str("</w:p>");
                }
                _ => {
                    if let Some(embed) = crate::docxml::parse_embed_xml(xml) {
                        let label = embed.display_title();
                        if !label.is_empty() {
                            out.push_str("<w:p>");
                            self.write_plain_run(&label, &RunOverride { default_color: Some("737477".into()), ..Default::default() }, out);
                            out.push_str("</w:p>");
                        }
                    }
                }
            },
        }
    }

    fn write_grid(&mut self, columns: &[Block], default_text_hex: Option<&str>, out: &mut String) {
        if columns.is_empty() {
            return;
        }
        let total_ratio: f32 = columns
            .iter()
            .map(|c| if let BlockKind::Column { ratio } = c.kind { ratio.max(0.05) } else { 1. })
            .sum::<f32>()
            .max(0.05);
        let widths: Vec<u32> = columns
            .iter()
            .map(|c| {
                let r = if let BlockKind::Column { ratio } = c.kind { ratio.max(0.05) } else { 1. };
                ((CONTENT_WIDTH_TWIPS as f32) * (r / total_ratio)).round().max(600.) as u32
            })
            .collect();
        let _ = write!(
            out,
            "<w:tbl><w:tblPr>\
            <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
            <w:tblBorders>\
                <w:top w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
                <w:left w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
                <w:bottom w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
                <w:right w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
                <w:insideH w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
                <w:insideV w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>\
            </w:tblBorders>\
            <w:tblLayout w:type=\"fixed\"/>\
            <w:tblCellMar><w:top w:w=\"40\" w:type=\"dxa\"/><w:left w:w=\"80\" w:type=\"dxa\"/><w:bottom w:w=\"40\" w:type=\"dxa\"/><w:right w:w=\"80\" w:type=\"dxa\"/></w:tblCellMar>\
            </w:tblPr><w:tblGrid>"
        );
        for w in &widths {
            let _ = write!(out, "<w:gridCol w:w=\"{w}\"/>");
        }
        out.push_str("</w:tblGrid><w:tr>");
        for (col, w) in columns.iter().zip(&widths) {
            let _ = write!(out, "<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr>");
            if col.children.is_empty() {
                out.push_str("<w:p/>");
            } else {
                self.write_blocks(&col.children, 0, 0, default_text_hex, out);
                ensure_cell_has_paragraph(out);
            }
            out.push_str("</w:tc>");
        }
        out.push_str("</w:tr></w:tbl>");
    }

    fn write_table(&mut self, t: &Table, out: &mut String) {
        if t.rows.is_empty() {
            return;
        }
        let ncols = t.ncols().max(t.rows.iter().map(Vec::len).max().unwrap_or(1)).max(1);
        let raw_widths: Vec<f32> = if t.col_widths.len() == ncols {
            t.col_widths.iter().map(|w| w.max(Table::MIN_WIDTH)).collect()
        } else {
            vec![Table::DEFAULT_WIDTH; ncols]
        };
        let sum_w: f32 = raw_widths.iter().sum::<f32>().max(1.);
        let col_twips: Vec<u32> = raw_widths
            .iter()
            .map(|w| ((CONTENT_WIDTH_TWIPS as f32) * (*w / sum_w)).round().max(400.) as u32)
            .collect();

        if let Some(cap) = t.caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            out.push_str("<w:p><w:pPr><w:spacing w:before=\"120\" w:after=\"60\"/><w:jc w:val=\"center\"/></w:pPr>");
            self.write_plain_run(cap, &RunOverride { default_color: Some("646A73".into()), force_bold: true, size_half_pts: Some(20), ..Default::default() }, out);
            out.push_str("</w:p>");
        }

        let _ = write!(
            out,
            "<w:tbl><w:tblPr>\
            <w:tblW w:w=\"{CONTENT_WIDTH_TWIPS}\" w:type=\"dxa\"/>\
            <w:tblBorders>\
                <w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D0D3D6\"/>\
                <w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D0D3D6\"/>\
                <w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D0D3D6\"/>\
                <w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D0D3D6\"/>\
                <w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D0D3D6\"/>\
                <w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"D0D3D6\"/>\
            </w:tblBorders>\
            <w:tblLayout w:type=\"fixed\"/>\
            <w:tblCellMar><w:top w:w=\"90\" w:type=\"dxa\"/><w:left w:w=\"120\" w:type=\"dxa\"/><w:bottom w:w=\"90\" w:type=\"dxa\"/><w:right w:w=\"120\" w:type=\"dxa\"/></w:tblCellMar>\
            </w:tblPr><w:tblGrid>"
        );
        for w in &col_twips {
            let _ = write!(out, "<w:gridCol w:w=\"{w}\"/>");
        }
        out.push_str("</w:tblGrid>");

        for (r, row) in t.rows.iter().enumerate() {
            out.push_str("<w:tr>");
            if r < t.header_rows {
                out.push_str("<w:trPr><w:tblHeader/></w:trPr>");
            }
            for c in 0..row.len().min(ncols) {
                let cell = &row[c];
                if cell.is_covered() {
                    let (or, oc) = t.origin(r, c);
                    if or < r && oc == c {
                        let origin = &t.rows[or][oc];
                        let cs = (origin.colspan.max(1) as usize).min(ncols - c);
                        let span_w: u32 = col_twips[c..c + cs].iter().sum();
                        let _ = write!(out, "<w:tc><w:tcPr><w:tcW w:w=\"{span_w}\" w:type=\"dxa\"/>");
                        if cs > 1 {
                            let _ = write!(out, "<w:gridSpan w:val=\"{cs}\"/>");
                        }
                        out.push_str("<w:vMerge/>");
                        let is_head = r < t.header_rows || (t.header_col && c == 0);
                        let fill = origin
                            .bg
                            .as_ref()
                            .and_then(|bg| block_bg_hex(&bg.0))
                            .or_else(|| is_head.then(|| "F2F3F5".into()));
                        if let Some(fill) = fill {
                            let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
                        }
                        out.push_str("</w:tcPr><w:p/></w:tc>");
                    }
                    continue;
                }

                let cs = (cell.colspan.max(1) as usize).min(ncols - c);
                let rs = cell.rowspan.max(1);
                let span_w: u32 = col_twips[c..c + cs].iter().sum();
                let is_head = r < t.header_rows || (t.header_col && c == 0);
                let _ = write!(out, "<w:tc><w:tcPr><w:tcW w:w=\"{span_w}\" w:type=\"dxa\"/>");
                if cs > 1 {
                    let _ = write!(out, "<w:gridSpan w:val=\"{cs}\"/>");
                }
                if rs > 1 {
                    out.push_str("<w:vMerge w:val=\"restart\"/>");
                }
                let fill = cell
                    .bg
                    .as_ref()
                    .and_then(|bg| block_bg_hex(&bg.0))
                    .or_else(|| is_head.then(|| "F2F3F5".into()));
                if let Some(fill) = fill {
                    let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
                }
                if let Some(v) = cell.valign.as_deref() {
                    let mapped = match v {
                        "top" => Some("top"),
                        "center" | "middle" => Some("center"),
                        "bottom" => Some("bottom"),
                        _ => None,
                    };
                    if let Some(val) = mapped {
                        let _ = write!(out, "<w:vAlign w:val=\"{val}\"/>");
                    }
                }
                out.push_str("</w:tcPr>");

                if cell.blocks.is_empty() {
                    out.push_str("<w:p/>");
                } else {
                    self.write_blocks(&cell.blocks, 0, 0, None, out);
                    ensure_cell_has_paragraph(out);
                }
                out.push_str("</w:tc>");
            }
            for c in row.len()..ncols {
                let w = col_twips[c];
                let _ = write!(out, "<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/></w:tcPr><w:p/></w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl><w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"80\"/></w:pPr></w:p>");
    }

    fn write_image_paragraph(
        &mut self,
        rel_id: &str,
        natural_w: u32,
        natural_h: u32,
        wanted_w: Option<f32>,
        wanted_h: Option<f32>,
        align: Align,
        out: &mut String,
    ) {
        let (cx, cy) = compute_image_emus(natural_w, natural_h, wanted_w, wanted_h);
        let doc_pr_id = self.alloc_doc_pr();
        let pic_id = self.alloc_doc_pr();
        out.push_str("<w:p><w:pPr>");
        write_p_props(None, None, 0, 0, None, align, false, out);
        out.push_str("</w:pPr><w:r><w:drawing>");
        let _ = write!(
            out,
            "<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
                <wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
                <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>\
                <wp:docPr id=\"{doc_pr_id}\" name=\"Picture {doc_pr_id}\"/>\
                <wp:cNvGraphicFramePr><a:graphicFrameLocks xmlns:a=\"{A_NS}\" noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
                <a:graphic xmlns:a=\"{A_NS}\">\
                    <a:graphicData uri=\"{PIC_NS}\">\
                        <pic:pic xmlns:pic=\"{PIC_NS}\">\
                            <pic:nvPicPr>\
                                <pic:cNvPr id=\"{pic_id}\" name=\"Image {pic_id}\"/>\
                                <pic:cNvPicPr/>\
                            </pic:nvPicPr>\
                            <pic:blipFill>\
                                <a:blip r:embed=\"{rel_id}\"/>\
                                <a:stretch><a:fillRect/></a:stretch>\
                            </pic:blipFill>\
                            <pic:spPr>\
                                <a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
                                <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
                            </pic:spPr>\
                        </pic:pic>\
                    </a:graphicData>\
                </a:graphic>\
            </wp:inline>"
        );
        out.push_str("</w:drawing></w:r></w:p>");
    }

    fn write_richtext(&mut self, rt: &RichText, ov: &RunOverride, out: &mut String) {
        for (range, marks) in rt.spans() {
            let slice = &rt.text[range];
            if slice.is_empty() {
                continue;
            }
            if let Some(inline) = &marks.inline {
                let count = slice.chars().count().max(1);
                for _ in 0..count {
                    match &inline.kind {
                        InlineKind::Equation(src) => {
                            out.push_str("<m:oMath>");
                            latex_to_omml(src, out);
                            out.push_str("</m:oMath>");
                        }
                        InlineKind::Footnote(id) => {
                            if !self.in_footnotes
                                && let Some(&num_id) = self.footnote_map.get(id)
                                && self.emitted_footnote_ids.insert(num_id)
                            {
                                let _ = write!(
                                    out,
                                    "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{num_id}\"/></w:r>"
                                );
                            } else {
                                let label = format!("[{id}]");
                                let mut sup_ov = ov.clone();
                                sup_ov.superscript = true;
                                self.write_styled_run(&label, marks, &sup_ov, out);
                            }
                        }
                        InlineKind::File(f) => {
                            self.write_styled_run(&f.name, marks, ov, out);
                        }
                        InlineKind::Button(btn) => {
                            if btn.action == ButtonAction::OpenLink && crate::paste::link_ok(&btn.src) {
                                let rel_id = self.hyperlink_rel(&btn.src);
                                let _ = write!(out, "<w:hyperlink r:id=\"{rel_id}\" w:history=\"1\">");
                                self.write_styled_run(&btn.text, marks, &RunOverride { is_hyperlink: true, ..ov.clone() }, out);
                                out.push_str("</w:hyperlink>");
                            } else {
                                self.write_styled_run(&btn.text, marks, ov, out);
                            }
                        }
                        InlineKind::Reminder(rem) => {
                            let text = rem.label(" ");
                            self.write_styled_run(&text, marks, ov, out);
                        }
                        InlineKind::DocLink(dl) => {
                            let text = if dl.title.is_empty() { dl.id.clone() } else { dl.title.clone() };
                            self.write_styled_run(&text, marks, &RunOverride { default_color: Some("0F5492".into()), ..ov.clone() }, out);
                        }
                        InlineKind::Other { .. } => {
                            let (text, link) = crate::docxml::raw_summary(&inline.xml);
                            if let Some(url) = link.filter(|u| crate::paste::link_ok(u)) {
                                let label = if text.is_empty() { url.as_str() } else { text.as_str() };
                                let rel_id = self.hyperlink_rel(&url);
                                let _ = write!(out, "<w:hyperlink r:id=\"{rel_id}\" w:history=\"1\">");
                                self.write_styled_run(label, marks, &RunOverride { is_hyperlink: true, ..ov.clone() }, out);
                                out.push_str("</w:hyperlink>");
                            } else if !text.is_empty() {
                                self.write_styled_run(&text, marks, ov, out);
                            }
                        }
                    }
                }
                continue;
            }

            let safe_link = marks.link.as_deref().filter(|u| crate::paste::link_ok(u));
            if let Some(url) = safe_link {
                let rel_id = self.hyperlink_rel(url);
                let _ = write!(out, "<w:hyperlink r:id=\"{rel_id}\" w:history=\"1\">");
                self.write_styled_run(slice, marks, &RunOverride { is_hyperlink: true, ..ov.clone() }, out);
                out.push_str("</w:hyperlink>");
            } else {
                self.write_styled_run(slice, marks, ov, out);
            }
        }
    }

    fn write_plain_run(&self, text: &str, ov: &RunOverride, out: &mut String) {
        self.write_styled_run(text, &Marks::default(), ov, out);
    }

    fn write_styled_run(&self, raw: &str, marks: &Marks, ov: &RunOverride, out: &mut String) {
        let cleaned = sanitize_xml(raw);
        if cleaned.is_empty() {
            return;
        }
        let bold = marks.bold || ov.force_bold;
        let italic = marks.italic || ov.force_italic;
        let strike = marks.strike
            || ov.force_strike
            || marks.annotation.as_ref().is_some_and(|a| matches!(a.kind, AnnotationKind::Strike | AnnotationKind::Cross));
        let mono = marks.code || ov.force_mono;
        let color = marks
            .text_color
            .as_ref()
            .and_then(|c| text_hex(&c.0))
            .or_else(|| ov.default_color.clone())
            .or_else(|| ov.is_hyperlink.then(|| "0F5492".into()));
        let bg_fill = marks
            .bg_color
            .as_ref()
            .and_then(|c| bg_hex(&c.0))
            .or_else(|| {
                marks
                    .annotation
                    .as_ref()
                    .filter(|a| a.kind == AnnotationKind::Highlight)
                    .and_then(|a| bg_hex(a.resolved_color()))
            })
            .or_else(|| marks.code.then(|| "F2F3F5".into()));
        let underline = if ov.is_hyperlink {
            Some(("single", None))
        } else if let Some(a) = &marks.annotation {
            let ac = text_hex(a.resolved_color());
            match a.kind {
                AnnotationKind::Wavy => Some(("wave", ac)),
                AnnotationKind::Double => Some(("double", ac)),
                AnnotationKind::Dotted => Some(("dotted", ac)),
                AnnotationKind::Underline | AnnotationKind::Line => Some(("single", ac)),
                _ if marks.underline => Some(("single", None)),
                _ => None,
            }
        } else if marks.underline {
            Some(("single", None))
        } else {
            None
        };

        out.push_str("<w:r>");
        let has_rpr = ov.is_hyperlink
            || mono
            || bold
            || italic
            || strike
            || color.is_some()
            || ov.size_half_pts.is_some()
            || underline.is_some()
            || bg_fill.is_some()
            || ov.superscript;
        if has_rpr {
            out.push_str("<w:rPr>");
            if ov.is_hyperlink {
                out.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
            } else if marks.code {
                out.push_str("<w:rStyle w:val=\"InlineCode\"/>");
            }
            if mono {
                out.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/>");
            }
            if bold {
                out.push_str("<w:b/><w:bCs/>");
            }
            if italic {
                out.push_str("<w:i/><w:iCs/>");
            }
            if strike {
                out.push_str("<w:strike/>");
            }
            if let Some(hex) = &color {
                let _ = write!(out, "<w:color w:val=\"{hex}\"/>");
            }
            if let Some(sz) = ov.size_half_pts {
                let _ = write!(out, "<w:sz w:val=\"{sz}\"/><w:szCs w:val=\"{sz}\"/>");
            }
            if let Some((val, ucolor)) = underline {
                match ucolor {
                    Some(c) => {
                        let _ = write!(out, "<w:u w:val=\"{val}\" w:color=\"{c}\"/>");
                    }
                    None => {
                        let _ = write!(out, "<w:u w:val=\"{val}\"/>");
                    }
                }
            }
            if let Some(fill) = &bg_fill {
                let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
            }
            if ov.superscript {
                out.push_str("<w:vertAlign w:val=\"superscript\"/>");
            }
            out.push_str("</w:rPr>");
        }

        let mut parts = cleaned.split('\n');
        if let Some(first) = parts.next() {
            write_wt(first, out);
            for next in parts {
                out.push_str("<w:br/>");
                write_wt(next, out);
            }
        }
        out.push_str("</w:r>");
    }
}

#[derive(Clone, Default)]
struct RunOverride {
    default_color: Option<String>,
    force_bold: bool,
    force_italic: bool,
    force_strike: bool,
    force_mono: bool,
    size_half_pts: Option<u32>,
    is_hyperlink: bool,
    superscript: bool,
}

fn write_wt(s: &str, out: &mut String) {
    if s.is_empty() {
        return;
    }
    let preserve = s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) || s.contains("  ");
    if preserve {
        out.push_str("<w:t xml:space=\"preserve\">");
    } else {
        out.push_str("<w:t>");
    }
    xml_esc_into(s, out);
    out.push_str("</w:t>");
}

fn write_p_props(
    style: Option<&str>,
    num: Option<(u32, usize)>,
    quote_depth: usize,
    indent_depth: usize,
    bg_fill: Option<&str>,
    align: Align,
    keep_next: bool,
    out: &mut String,
) {
    if let Some(st) = style {
        let _ = write!(out, "<w:pStyle w:val=\"{st}\"/>");
    }
    if keep_next {
        out.push_str("<w:keepNext/>");
    }
    if let Some((num_id, ilvl)) = num {
        let _ = write!(out, "<w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>");
    }
    if quote_depth > 0 {
        out.push_str("<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"8\" w:color=\"9BA1A6\"/></w:pBdr>");
    }
    if let Some(fill) = bg_fill {
        let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>");
    }
    let total_indent = (quote_depth as u32) * 360 + (indent_depth as u32) * 360;
    if total_indent > 0 && num.is_none() {
        let _ = write!(out, "<w:ind w:left=\"{total_indent}\"/>");
    }
    write_jc(align, out);
}

fn write_jc(align: Align, out: &mut String) {
    match align {
        Align::Left => {}
        Align::Center => out.push_str("<w:jc w:val=\"center\"/>"),
        Align::Right => out.push_str("<w:jc w:val=\"right\"/>"),
        Align::Justify => out.push_str("<w:jc w:val=\"both\"/>"),
    }
}

fn ensure_cell_has_paragraph(out: &mut String) {
    if !out.ends_with("</w:p>") && !out.ends_with("<w:p/>") {
        out.push_str("<w:p/>");
    }
}

fn lone_equation(t: &RichText) -> Option<String> {
    match t.runs.as_slice() {
        [run] if t.text == "\u{fffc}" => run.marks.inline.as_ref().and_then(Inline::equation).map(str::to_string),
        _ => None,
    }
}

fn collect_toc(blocks: &[Block], out: &mut Vec<(u8, String)>) {
    for b in blocks {
        if let BlockKind::Heading { level, .. } = b.kind {
            let text = b.text.plain_text().trim().to_string();
            if !text.is_empty() {
                out.push((level.clamp(1, 6), text));
            }
        }
        collect_toc(&b.children, out);
    }
}

fn collect_footnotes(doc: &Document) -> (Vec<FootnoteDef>, HashMap<String, u32>, HashSet<BlockId>) {
    let mut referenced = Vec::new();
    let mut ref_set = HashSet::new();
    doc.for_each_block(|b| {
        for (_, m) in b.text.spans() {
            if let Some(id) = m.inline.as_ref().and_then(Inline::footnote)
                && ref_set.insert(id.to_string())
            {
                referenced.push(id.to_string());
            }
        }
    });
    if referenced.is_empty() {
        return (Vec::new(), HashMap::new(), HashSet::new());
    }
    let mut def_blocks: HashMap<String, (BlockId, RichText)> = HashMap::new();
    doc.for_each_block(|b| {
        if matches!(b.kind, BlockKind::Text)
            && let Some(id) = crate::paste::footnote_def(&b.text.text)
            && !def_blocks.contains_key(id)
        {
            let prefix_len = id.len() + 4;
            let mut body_start = prefix_len.min(b.text.len());
            while body_start < b.text.len() && b.text.text.as_bytes()[body_start] == b' ' {
                body_start += 1;
            }
            let body = b.text.slice(body_start..b.text.len());
            def_blocks.insert(id.to_string(), (b.id, body));
        }
    });
    let mut defs = Vec::new();
    let mut map = HashMap::new();
    let mut consumed = HashSet::new();
    let mut next_id = 1u32;
    for id in referenced {
        if let Some((block_id, body)) = def_blocks.remove(&id) {
            map.insert(id, next_id);
            consumed.insert(block_id);
            defs.push(FootnoteDef { num_id: next_id, body });
            next_id += 1;
        }
    }
    (defs, map, consumed)
}

fn build_content_types(media_exts: &BTreeMap<&'static str, &'static str>, has_footnotes: bool) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    );
    for (ext, mime) in media_exts {
        let _ = write!(out, "<Default Extension=\"{ext}\" ContentType=\"{mime}\"/>");
    }
    out.push_str(
        "<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
        <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
        <Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
        <Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
        <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
        <Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>",
    );
    if has_footnotes {
        out.push_str("<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>");
    }
    out.push_str("</Types>");
    out
}

fn build_root_rels() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"{REL_OFFICE_DOC}\" Target=\"word/document.xml\"/>\
        <Relationship Id=\"rId2\" Type=\"{REL_CORE_PROPS}\" Target=\"docProps/core.xml\"/>\
        <Relationship Id=\"rId3\" Type=\"{REL_EXT_PROPS}\" Target=\"docProps/app.xml\"/>\
        </Relationships>"
    )
}

fn build_rels_xml(rels: &[RelEntry]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for r in rels {
        let _ = write!(out, "<Relationship Id=\"{}\" Type=\"{}\" Target=\"", r.id, r.rel_type);
        xml_esc_into(&sanitize_xml(&r.target), &mut out);
        if r.external {
            out.push_str("\" TargetMode=\"External\"/>");
        } else {
            out.push_str("\"/>");
        }
    }
    out.push_str("</Relationships>");
    out
}

fn build_styles_xml() -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:styles xmlns:w=\"{W_NS}\">\
        <w:docDefaults>\
            <w:rPrDefault><w:rPr>\
                <w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"PingFang SC\" w:cs=\"Calibri\"/>\
                <w:color w:val=\"1F2329\"/>\
                <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/>\
            </w:rPr></w:rPrDefault>\
            <w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
        </w:docDefaults>\
        <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
            <w:name w:val=\"Normal\"/>\
        </w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Title\">\
            <w:name w:val=\"Title\"/>\
            <w:basedOn w:val=\"Normal\"/>\
            <w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"8\" w:color=\"E5E6EB\"/></w:pBdr><w:spacing w:before=\"0\" w:after=\"240\"/></w:pPr>\
            <w:rPr><w:b/><w:bCs/><w:color w:val=\"1F2329\"/><w:sz w:val=\"44\"/><w:szCs w:val=\"44\"/></w:rPr>\
        </w:style>"
    );
    let headings = [
        (1, 36, 360, 140),
        (2, 32, 300, 120),
        (3, 28, 240, 100),
        (4, 24, 200, 80),
        (5, 22, 160, 80),
        (6, 20, 140, 80),
    ];
    for (lvl, sz, before, after) in headings {
        let outline = lvl - 1;
        let _ = write!(
            out,
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{lvl}\">\
                <w:name w:val=\"heading {lvl}\"/>\
                <w:basedOn w:val=\"Normal\"/>\
                <w:next w:val=\"Normal\"/>\
                <w:pPr><w:keepNext/><w:spacing w:before=\"{before}\" w:after=\"{after}\"/><w:outlineLvl w:val=\"{outline}\"/></w:pPr>\
                <w:rPr><w:b/><w:bCs/><w:color w:val=\"1F2329\"/><w:sz w:val=\"{sz}\"/><w:szCs w:val=\"{sz}\"/></w:rPr>\
            </w:style>"
        );
    }
    out.push_str(
        "<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\">\
            <w:name w:val=\"List Paragraph\"/>\
            <w:basedOn w:val=\"Normal\"/>\
            <w:pPr><w:spacing w:before=\"40\" w:after=\"60\"/></w:pPr>\
        </w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Quote\">\
            <w:name w:val=\"Quote\"/>\
            <w:basedOn w:val=\"Normal\"/>\
            <w:pPr><w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"8\" w:color=\"9BA1A6\"/></w:pBdr><w:ind w:left=\"360\"/></w:pPr>\
            <w:rPr><w:color w:val=\"4C4D50\"/></w:rPr>\
        </w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"CodeBlock\">\
            <w:name w:val=\"Code Block\"/>\
            <w:basedOn w:val=\"Normal\"/>\
            <w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:eastAsia=\"Microsoft YaHei\" w:cs=\"Consolas\"/><w:sz w:val=\"19\"/><w:szCs w:val=\"19\"/></w:rPr>\
        </w:style>\
        <w:style w:type=\"character\" w:styleId=\"InlineCode\">\
            <w:name w:val=\"Inline Code\"/>\
            <w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:eastAsia=\"Microsoft YaHei\" w:cs=\"Consolas\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F2F3F5\"/></w:rPr>\
        </w:style>\
        <w:style w:type=\"character\" w:styleId=\"Hyperlink\">\
            <w:name w:val=\"Hyperlink\"/>\
            <w:rPr><w:color w:val=\"0F5492\"/><w:u w:val=\"single\"/></w:rPr>\
        </w:style>\
        <w:style w:type=\"character\" w:styleId=\"FootnoteReference\">\
            <w:name w:val=\"footnote reference\"/>\
            <w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr>\
        </w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"FootnoteText\">\
            <w:name w:val=\"footnote text\"/>\
            <w:basedOn w:val=\"Normal\"/>\
            <w:rPr><w:sz w:val=\"18\"/><w:szCs w:val=\"18\"/></w:rPr>\
        </w:style>\
        </w:styles>",
    );
    out
}

fn build_numbering_xml(ordered_instances: &[OrderedInstance]) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:numbering xmlns:w=\"{W_NS}\">\
        <w:abstractNum w:abstractNumId=\"0\">"
    );
    let bullets = ["•", "◦", "▪"];
    for lvl in 0..9 {
        let left = (lvl + 1) * 360;
        let glyph = bullets[lvl % bullets.len()];
        let _ = write!(
            out,
            "<w:lvl w:ilvl=\"{lvl}\">\
                <w:start w:val=\"1\"/>\
                <w:numFmt w:val=\"bullet\"/>\
                <w:lvlText w:val=\"{glyph}\"/>\
                <w:lvlJc w:val=\"left\"/>\
                <w:pPr><w:ind w:left=\"{left}\" w:hanging=\"240\"/></w:pPr>\
            </w:lvl>"
        );
    }
    out.push_str("</w:abstractNum><w:abstractNum w:abstractNumId=\"1\">");
    let fmts = ["decimal", "lowerLetter", "lowerRoman"];
    for lvl in 0..9 {
        let left = (lvl + 1) * 360;
        let fmt = fmts[lvl % fmts.len()];
        let lvl_num = lvl + 1;
        let _ = write!(
            out,
            "<w:lvl w:ilvl=\"{lvl}\">\
                <w:start w:val=\"1\"/>\
                <w:numFmt w:val=\"{fmt}\"/>\
                <w:lvlText w:val=\"%{lvl_num}.\"/>\
                <w:lvlJc w:val=\"left\"/>\
                <w:pPr><w:ind w:left=\"{left}\" w:hanging=\"280\"/></w:pPr>\
            </w:lvl>"
        );
    }
    out.push_str("</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");
    for inst in ordered_instances {
        let _ = write!(out, "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/>", inst.num_id);
        for (ilvl, start) in &inst.start_overrides {
            let _ = write!(out, "<w:lvlOverride w:ilvl=\"{ilvl}\"><w:startOverride w:val=\"{start}\"/></w:lvlOverride>");
        }
        out.push_str("</w:num>");
    }
    out.push_str("</w:numbering>");
    out
}

fn build_settings_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:settings xmlns:w=\"{W_NS}\">\
        <w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat>\
        <w:themeFontLang w:val=\"en-US\" w:eastAsia=\"zh-CN\"/>\
        <w:updateFields w:val=\"true\"/>\
        </w:settings>"
    )
}

fn build_core_props_xml(title: &str, author: &str, now: u64) -> String {
    let ts = iso_utc(now);
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
        xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
        xmlns:dcterms=\"http://purl.org/dc/terms/\" \
        xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
    );
    out.push_str("<dc:title>");
    xml_esc_into(&sanitize_xml(title), &mut out);
    out.push_str("</dc:title><dc:creator>");
    xml_esc_into(&sanitize_xml(author), &mut out);
    let _ = write!(
        out,
        "</dc:creator>\
        <dcterms:created xsi:type=\"dcterms:W3CDTF\">{ts}</dcterms:created>\
        <dcterms:modified xsi:type=\"dcterms:W3CDTF\">{ts}</dcterms:modified>\
        </cp:coreProperties>"
    );
    out
}

fn build_app_props_xml() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
    <Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">\
    <Application>Oh My Notes</Application>\
    </Properties>"
        .to_string()
}

pub(crate) fn iso_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let h = rem / 3600;
    let mi = (rem % 3600) / 60;
    let s = rem % 60;
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

pub(crate) fn sanitize_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let ok = matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}') && c != '\u{FFFC}';
        if ok {
            out.push(c);
        }
    }
    out
}

pub(crate) fn xml_esc_into(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
}

fn rgba_to_hex(c: Rgba) -> String {
    let a = c.a.clamp(0., 1.);
    let blend = |ch: u8| ((f32::from(ch) * a) + 255. * (1. - a)).round().clamp(0., 255.) as u8;
    format!("{:02X}{:02X}{:02X}", blend(c.r), blend(c.g), blend(c.b))
}

fn text_hex(name: &str) -> Option<String> {
    crate::palette::text_color(name).map(rgba_to_hex)
}

fn bg_hex(name: &str) -> Option<String> {
    crate::palette::bg_color(name).map(rgba_to_hex)
}

fn block_bg_hex(name: &str) -> Option<String> {
    crate::palette::block_bg(name).map(rgba_to_hex)
}

fn callout_bg_hex(name: &str) -> Option<String> {
    crate::palette::callout_bg(name).map(rgba_to_hex)
}

fn callout_border_hex(name: &str) -> Option<String> {
    crate::palette::callout_border(name).map(rgba_to_hex)
}

pub(crate) struct LoadedImage {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
    pub mime: &'static str,
    pub width_px: u32,
    pub height_px: u32,
}

pub(crate) fn resolve_image(
    src: &str,
    library_dir: Option<&Path>,
    base_dir: Option<&Path>,
    allow_svg: bool,
) -> Option<LoadedImage> {
    let src = src.trim();
    if src.is_empty() {
        return None;
    }
    if let Some(rest) = src.strip_prefix("data:image/") {
        let (head, payload) = rest.split_once(',')?;
        if !head.ends_with(";base64") {
            return None;
        }
        let payload = payload.trim();
        if payload.len() as u64 / 4 * 3 > MAX_IMAGE_BYTES {
            return None;
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(payload).ok()?;
        if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_BYTES {
            return None;
        }
        let (ext, mime) = detect_image_format(&bytes, Some(head.trim_end_matches(";base64")), allow_svg)?;
        let (width_px, height_px) = sniff_dimensions(&bytes, ext).unwrap_or((480, 320));
        return Some(LoadedImage { bytes, ext, mime, width_px, height_px });
    }
    if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("data:") {
        return None;
    }
    let path = locate_local_file(src, library_dir, base_dir)?;
    let bytes = crate::store::read_bounded(&path, MAX_IMAGE_BYTES).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let ext_hint = path.extension().and_then(|e| e.to_str());
    let (ext, mime) = detect_image_format(&bytes, ext_hint, allow_svg)?;
    let (width_px, height_px) = sniff_dimensions(&bytes, ext).unwrap_or((480, 320));
    Some(LoadedImage { bytes, ext, mime, width_px, height_px })
}

fn path_within_roots(cand: &Path, library_dir: Option<&Path>, base_dir: Option<&Path>) -> bool {
    let Ok(canon) = cand.fs_canonicalize() else {
        return false;
    };
    let check_root = |root: &Path| root.fs_canonicalize().ok().is_some_and(|r| canon.starts_with(&r));
    if library_dir.is_none() && base_dir.is_none() {
        return false;
    }
    library_dir.is_some_and(check_root) || base_dir.is_some_and(check_root)
}

pub(crate) fn locate_local_file(src: &str, library_dir: Option<&Path>, base_dir: Option<&Path>) -> Option<PathBuf> {
    let src = src.trim();
    if src.is_empty() || src.starts_with("data:") || src.starts_with('#') || src.starts_with("mailto:") {
        return None;
    }
    if let Some(p) = crate::markdown::file_url(src) {
        return (p.fs_is_file() && path_within_roots(&p, library_dir, base_dir)).then_some(p);
    }
    if src.contains("://") {
        return None;
    }
    let decoded = crate::markdown::percent_decode(src);
    if let Some(base) = base_dir {
        for cand in [crate::paths::resolve(src, base), crate::paths::resolve(&decoded, base)] {
            if cand.fs_is_file() && path_within_roots(&cand, library_dir, base_dir) {
                return Some(cand);
            }
        }
    }
    if let Some(lib) = library_dir {
        if let Some(p) = crate::store::export_path_in(lib, src).or_else(|| crate::store::export_path_in(lib, &decoded))
            && path_within_roots(&p, library_dir, base_dir)
        {
            return Some(p);
        }
        if let Some(p) = crate::store::image_path_in(lib, src)
            .filter(|p| p.fs_is_file())
            .or_else(|| crate::store::image_path_in(lib, &decoded).filter(|p| p.fs_is_file()))
            && path_within_roots(&p, library_dir, base_dir)
        {
            return Some(p);
        }
        for cand in [crate::paths::resolve(src, lib), crate::paths::resolve(&decoded, lib)] {
            if cand.fs_is_file() && path_within_roots(&cand, library_dir, base_dir) {
                return Some(cand);
            }
        }
    }
    let direct = PathBuf::from(src);
    if direct.fs_is_absolute() && direct.fs_is_file() && path_within_roots(&direct, library_dir, base_dir) {
        return Some(direct);
    }
    let direct_dec = PathBuf::from(&decoded);
    if direct_dec.fs_is_absolute() && direct_dec.fs_is_file() && path_within_roots(&direct_dec, library_dir, base_dir) {
        return Some(direct_dec);
    }
    None
}

pub(crate) fn detect_image_format(bytes: &[u8], hint: Option<&str>, allow_svg: bool) -> Option<(&'static str, &'static str)> {
    if let Some(ext) = crate::data_images::sniff(bytes) {
        let mime = match ext {
            "png" => "image/png",
            "jpg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            _ => "application/octet-stream",
        };
        return Some((ext, mime));
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let trimmed = head.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg")) {
        return allow_svg.then_some(("svg", "image/svg+xml"));
    }
    match hint.map(|h| h.to_ascii_lowercase()).as_deref() {
        Some("png" | "image/png") => Some(("png", "image/png")),
        Some("jpg" | "jpeg" | "image/jpeg" | "image/jpg") => Some(("jpg", "image/jpeg")),
        Some("gif" | "image/gif") => Some(("gif", "image/gif")),
        Some("webp" | "image/webp") => Some(("webp", "image/webp")),
        Some("bmp" | "image/bmp") => Some(("bmp", "image/bmp")),
        Some("svg" | "svg+xml" | "image/svg+xml") if allow_svg => Some(("svg", "image/svg+xml")),
        _ => None,
    }
}

pub fn sniff_dimensions(b: &[u8], ext: &str) -> Option<(u32, u32)> {
    match ext {
        "png" if b.len() >= 24 && &b[0..8] == b"\x89PNG\r\n\x1a\n" && &b[12..16] == b"IHDR" => {
            let w = u32::from_be_bytes(b[16..20].try_into().ok()?);
            let h = u32::from_be_bytes(b[20..24].try_into().ok()?);
            (w > 0 && h > 0).then_some((w, h))
        }
        "gif" if b.len() >= 10 && (&b[0..6] == b"GIF87a" || &b[0..6] == b"GIF89a") => {
            let w = u32::from(u16::from_le_bytes(b[6..8].try_into().ok()?));
            let h = u32::from(u16::from_le_bytes(b[8..10].try_into().ok()?));
            (w > 0 && h > 0).then_some((w, h))
        }
        "bmp" if b.len() >= 26 && &b[0..2] == b"BM" => {
            let w = i32::from_le_bytes(b[18..22].try_into().ok()?).unsigned_abs();
            let h = i32::from_le_bytes(b[22..26].try_into().ok()?).unsigned_abs();
            (w > 0 && h > 0).then_some((w, h))
        }
        "jpg" => sniff_jpeg_dimensions(b),
        "webp" => sniff_webp_dimensions(b),
        _ => None,
    }
}

fn sniff_jpeg_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 < b.len() {
        while i < b.len() && b[i] != 0xFF {
            i += 1;
        }
        while i < b.len() && b[i] == 0xFF {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let marker = b[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        if i + 2 > b.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > b.len() {
            break;
        }
        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof && seg_len >= 7 && i + 7 <= b.len() {
            let h = u32::from(u16::from_be_bytes([b[i + 3], b[i + 4]]));
            let w = u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]]));
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += seg_len;
    }
    None
}

fn sniff_webp_dimensions(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 30 || &b[0..4] != b"RIFF" || &b[8..12] != b"WEBP" {
        return None;
    }
    match &b[12..16] {
        b"VP8X" if b.len() >= 30 => {
            let w = 1 + (u32::from(b[24]) | (u32::from(b[25]) << 8) | (u32::from(b[26]) << 16));
            let h = 1 + (u32::from(b[27]) | (u32::from(b[28]) << 8) | (u32::from(b[29]) << 16));
            Some((w, h))
        }
        b"VP8L" if b.len() >= 25 && b[20] == 0x2F => {
            let bits = u32::from_le_bytes(b[21..25].try_into().ok()?);
            let w = 1 + (bits & 0x3FFF);
            let h = 1 + ((bits >> 14) & 0x3FFF);
            Some((w, h))
        }
        b"VP8 " if b.len() >= 30 && b[23] == 0x9D && b[24] == 0x01 && b[25] == 0x2A => {
            let w = u32::from(u16::from_le_bytes([b[26], b[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([b[28], b[29]]) & 0x3FFF);
            (w > 0 && h > 0).then_some((w, h))
        }
        _ => None,
    }
}

fn compute_image_emus(natural_w: u32, natural_h: u32, wanted_w: Option<f32>, wanted_h: Option<f32>) -> (u64, u64) {
    let nw = f64::from(natural_w.max(1));
    let nh = f64::from(natural_h.max(1));
    let (w_px, h_px) = match (wanted_w.filter(|v| *v > 0.), wanted_h.filter(|v| *v > 0.)) {
        (Some(w), Some(h)) => (f64::from(w), f64::from(h)),
        (Some(w), None) => (f64::from(w), f64::from(w) * nh / nw),
        (None, Some(h)) => (f64::from(h) * nw / nh, f64::from(h)),
        (None, None) => (nw, nh),
    };
    let mut cx = (w_px * EMU_PER_PX as f64).round().max(EMU_PER_PX as f64) as u64;
    let mut cy = (h_px * EMU_PER_PX as f64).round().max(EMU_PER_PX as f64) as u64;
    if cx > MAX_IMAGE_EMU_W {
        let scale = MAX_IMAGE_EMU_W as f64 / cx as f64;
        cx = MAX_IMAGE_EMU_W;
        cy = ((cy as f64) * scale).round().max(EMU_PER_PX as f64) as u64;
    }
    if cy > MAX_IMAGE_EMU_H {
        let scale = MAX_IMAGE_EMU_H as f64 / cy as f64;
        cy = MAX_IMAGE_EMU_H;
        cx = ((cx as f64) * scale).round().max(EMU_PER_PX as f64) as u64;
    }
    (cx, cy)
}

pub(crate) fn strip_math_delimiters(src: &str) -> &str {
    let s = src.trim();
    if let Some(inner) = s.strip_prefix("$$").and_then(|r| r.strip_suffix("$$")) {
        return inner.trim();
    }
    if let Some(inner) = s.strip_prefix("\\[").and_then(|r| r.strip_suffix("\\]")) {
        return inner.trim();
    }
    if let Some(inner) = s.strip_prefix("\\(").and_then(|r| r.strip_suffix("\\)")) {
        return inner.trim();
    }
    if let Some(inner) = s.strip_prefix('$').and_then(|r| r.strip_suffix('$')) {
        return inner.trim();
    }
    s
}

pub(crate) fn latex_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" | "vartheta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" | "varpi" => "π",
        "rho" | "varrho" => "ρ",
        "sigma" | "varsigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "infty" => "∞",
        "pm" => "±",
        "mp" => "∓",
        "times" => "×",
        "div" => "÷",
        "cdot" => "·",
        "cdots" => "⋯",
        "ldots" | "dots" => "…",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "le" | "leq" => "≤",
        "ge" | "geq" => "≥",
        "ne" | "neq" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "simeq" => "≃",
        "cong" => "≅",
        "propto" => "∝",
        "to" | "rightarrow" => "→",
        "leftarrow" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "emptyset" | "varnothing" => "∅",
        "forall" => "∀",
        "exists" => "∃",
        "neg" | "lnot" => "¬",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "partial" => "∂",
        "nabla" => "∇",
        "degree" => "°",
        "circ" => "∘",
        "angle" => "∠",
        "perp" => "⊥",
        "parallel" => "∥",
        "triangle" => "△",
        "therefore" => "∴",
        "because" => "∵",
        "hbar" => "ℏ",
        "ell" => "ℓ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "aleph" => "ℵ",
        "prime" => "′",
        "star" => "⋆",
        "ast" => "∗",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "quad" => "  ",
        "qquad" => "    ",
        "," | ";" | ":" | " " => " ",
        "!" => "",
        "{" => "{",
        "}" => "}",
        "%" => "%",
        "_" => "_",
        "&" => "&",
        "#" => "#",
        "$" => "$",
        "\\" => " ",
        _ => return None,
    })
}

#[derive(Clone, Debug)]
pub(crate) enum MathNode {
    Text(String, bool),
    Group(Vec<MathNode>),
    Frac(Vec<MathNode>, Vec<MathNode>),
    Sqrt(Option<Vec<MathNode>>, Vec<MathNode>),
    Script {
        base: Box<MathNode>,
        sub: Option<Vec<MathNode>>,
        sup: Option<Vec<MathNode>>,
    },
    Delim(String, Vec<MathNode>, String),
}

pub(crate) fn parse_latex_math(raw: &str) -> Vec<MathNode> {
    let cleaned = sanitize_xml(strip_math_delimiters(raw));
    let chars: Vec<char> = cleaned.chars().collect();
    let mut pos = 0;
    parse_math_seq(&chars, &mut pos, None, 0)
}

fn parse_math_seq(chars: &[char], pos: &mut usize, stop: Option<char>, depth: usize) -> Vec<MathNode> {
    if depth >= MAX_MATH_DEPTH {
        let rest: String = chars[*pos..].iter().collect();
        *pos = chars.len();
        return if rest.is_empty() { vec![] } else { vec![MathNode::Text(rest, false)] };
    }
    let mut nodes = Vec::new();
    while *pos < chars.len() {
        let ch = chars[*pos];
        if Some(ch) == stop {
            *pos += 1;
            break;
        }
        if ch.is_whitespace() {
            *pos += 1;
            continue;
        }
        if ch == '^' || ch == '_' {
            *pos += 1;
            let arg = parse_math_atom(chars, pos, depth + 1);
            let base = nodes.pop().unwrap_or_else(|| MathNode::Text(String::new(), false));
            let merged = match base {
                MathNode::Script { base: inner, mut sub, mut sup } => {
                    if ch == '_' && sub.is_none() {
                        sub = Some(arg);
                        MathNode::Script { base: inner, sub, sup }
                    } else if ch == '^' && sup.is_none() {
                        sup = Some(arg);
                        MathNode::Script { base: inner, sub, sup }
                    } else {
                        MathNode::Script {
                            base: Box::new(MathNode::Script { base: inner, sub, sup }),
                            sub: (ch == '_').then_some(arg.clone()),
                            sup: (ch == '^').then_some(arg),
                        }
                    }
                }
                other => MathNode::Script {
                    base: Box::new(other),
                    sub: (ch == '_').then_some(arg.clone()),
                    sup: (ch == '^').then_some(arg),
                },
            };
            nodes.push(merged);
            continue;
        }
        if ch == '\\' {
            let saved = *pos;
            let cmd = read_latex_cmd(chars, pos);
            if cmd == "right" {
                *pos = saved;
                break;
            }
            if cmd == "left" {
                let open = read_delim(chars, pos);
                let inner = parse_math_seq(chars, pos, None, depth + 1);
                let close = if *pos < chars.len() && chars[*pos] == '\\' {
                    let check = *pos;
                    let c = read_latex_cmd(chars, pos);
                    if c == "right" {
                        read_delim(chars, pos)
                    } else {
                        *pos = check;
                        String::new()
                    }
                } else {
                    String::new()
                };
                nodes.push(MathNode::Delim(open, inner, close));
                continue;
            }
            nodes.push(parse_cmd_node(&cmd, chars, pos, depth + 1));
            continue;
        }
        if ch == '{' {
            *pos += 1;
            let inner = parse_math_seq(chars, pos, Some('}'), depth + 1);
            nodes.push(MathNode::Group(inner));
            continue;
        }
        let start = *pos;
        *pos += 1;
        let s: String = chars[start..*pos].iter().collect();
        nodes.push(MathNode::Text(s, false));
    }
    nodes
}

fn parse_math_atom(chars: &[char], pos: &mut usize, depth: usize) -> Vec<MathNode> {
    while *pos < chars.len() && chars[*pos].is_whitespace() {
        *pos += 1;
    }
    if *pos >= chars.len() {
        return Vec::new();
    }
    if depth >= MAX_MATH_DEPTH {
        let ch = chars[*pos];
        *pos += 1;
        return vec![MathNode::Text(ch.to_string(), false)];
    }
    match chars[*pos] {
        '{' => {
            *pos += 1;
            parse_math_seq(chars, pos, Some('}'), depth + 1)
        }
        '\\' => {
            let cmd = read_latex_cmd(chars, pos);
            vec![parse_cmd_node(&cmd, chars, pos, depth + 1)]
        }
        ch => {
            *pos += 1;
            vec![MathNode::Text(ch.to_string(), false)]
        }
    }
}

fn read_latex_cmd(chars: &[char], pos: &mut usize) -> String {
    if *pos >= chars.len() || chars[*pos] != '\\' {
        return String::new();
    }
    *pos += 1;
    if *pos >= chars.len() {
        return String::new();
    }
    if !chars[*pos].is_ascii_alphabetic() {
        let ch = chars[*pos];
        *pos += 1;
        return ch.to_string();
    }
    let start = *pos;
    while *pos < chars.len() && chars[*pos].is_ascii_alphabetic() {
        *pos += 1;
    }
    chars[start..*pos].iter().collect()
}

fn read_delim(chars: &[char], pos: &mut usize) -> String {
    while *pos < chars.len() && chars[*pos].is_whitespace() {
        *pos += 1;
    }
    if *pos >= chars.len() {
        return String::new();
    }
    if chars[*pos] == '.' {
        *pos += 1;
        return String::new();
    }
    if chars[*pos] == '\\' {
        let cmd = read_latex_cmd(chars, pos);
        return latex_symbol(&cmd).unwrap_or(&cmd).to_string();
    }
    let ch = chars[*pos];
    *pos += 1;
    ch.to_string()
}

fn parse_cmd_node(cmd: &str, chars: &[char], pos: &mut usize, depth: usize) -> MathNode {
    match cmd {
        "frac" | "dfrac" | "tfrac" => {
            let num = parse_math_atom(chars, pos, depth + 1);
            let den = parse_math_atom(chars, pos, depth + 1);
            MathNode::Frac(num, den)
        }
        "sqrt" => {
            while *pos < chars.len() && chars[*pos].is_whitespace() {
                *pos += 1;
            }
            let deg = if *pos < chars.len() && chars[*pos] == '[' {
                *pos += 1;
                Some(parse_math_seq(chars, pos, Some(']'), depth + 1))
            } else {
                None
            };
            let body = parse_math_atom(chars, pos, depth + 1);
            MathNode::Sqrt(deg, body)
        }
        "text" | "mathrm" | "textrm" | "textbf" | "mathbf" | "operatorname" => {
            let inner = parse_math_atom(chars, pos, depth + 1);
            let text = flatten_math_text(&inner);
            MathNode::Text(text, true)
        }
        "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "log" | "ln" | "exp" | "lim" | "max" | "min" | "sup" | "inf" | "det" | "gcd" | "arg" => {
            MathNode::Text(cmd.to_string(), true)
        }
        _ => {
            if let Some(sym) = latex_symbol(cmd) {
                MathNode::Text(sym.to_string(), false)
            } else {
                MathNode::Text(format!("\\{cmd}"), true)
            }
        }
    }
}

fn flatten_math_text(nodes: &[MathNode]) -> String {
    let mut out = String::new();
    for n in nodes {
        match n {
            MathNode::Text(s, _) => out.push_str(s),
            MathNode::Group(g) => out.push_str(&flatten_math_text(g)),
            MathNode::Frac(a, b) => {
                out.push_str(&flatten_math_text(a));
                out.push('/');
                out.push_str(&flatten_math_text(b));
            }
            MathNode::Sqrt(_, b) => {
                out.push('√');
                out.push_str(&flatten_math_text(b));
            }
            MathNode::Script { base, sub, sup } => {
                out.push_str(&flatten_math_text(std::slice::from_ref(base.as_ref())));
                if let Some(s) = sub {
                    out.push('_');
                    out.push_str(&flatten_math_text(s));
                }
                if let Some(s) = sup {
                    out.push('^');
                    out.push_str(&flatten_math_text(s));
                }
            }
            MathNode::Delim(o, inner, c) => {
                out.push_str(o);
                out.push_str(&flatten_math_text(inner));
                out.push_str(c);
            }
        }
    }
    out
}

fn latex_to_omml(raw: &str, out: &mut String) {
    let nodes = parse_latex_math(raw);
    if nodes.is_empty() {
        let cleaned = sanitize_xml(strip_math_delimiters(raw));
        emit_omml_run(&cleaned, true, out);
    } else {
        emit_omml_nodes(&nodes, out);
    }
}

fn emit_omml_base(base: &MathNode, out: &mut String) {
    let before = out.len();
    emit_omml_node(base, out);
    if out.len() == before {
        out.push_str("<m:r><m:t xml:space=\"preserve\"> </m:t></m:r>");
    }
}

fn emit_omml_nodes(nodes: &[MathNode], out: &mut String) {
    for n in nodes {
        emit_omml_node(n, out);
    }
}

fn emit_omml_arg(nodes: &[MathNode], out: &mut String) {
    if nodes.is_empty() {
        out.push_str("<m:r><m:t xml:space=\"preserve\"> </m:t></m:r>");
    } else {
        emit_omml_nodes(nodes, out);
    }
}

fn emit_omml_node(node: &MathNode, out: &mut String) {
    match node {
        MathNode::Text(s, normal) => emit_omml_run(s, *normal, out),
        MathNode::Group(g) => emit_omml_nodes(g, out),
        MathNode::Frac(num, den) => {
            out.push_str("<m:f><m:num>");
            emit_omml_arg(num, out);
            out.push_str("</m:num><m:den>");
            emit_omml_arg(den, out);
            out.push_str("</m:den></m:f>");
        }
        MathNode::Sqrt(deg, body) => {
            out.push_str("<m:rad>");
            match deg {
                Some(d) => {
                    out.push_str("<m:deg>");
                    emit_omml_arg(d, out);
                    out.push_str("</m:deg>");
                }
                None => out.push_str("<m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/>"),
            }
            out.push_str("<m:e>");
            emit_omml_arg(body, out);
            out.push_str("</m:e></m:rad>");
        }
        MathNode::Script { base, sub, sup } => match (sub, sup) {
            (Some(sb), Some(sp)) => {
                out.push_str("<m:sSubSup><m:e>");
                emit_omml_base(base, out);
                out.push_str("</m:e><m:sub>");
                emit_omml_arg(sb, out);
                out.push_str("</m:sub><m:sup>");
                emit_omml_arg(sp, out);
                out.push_str("</m:sup></m:sSubSup>");
            }
            (Some(sb), None) => {
                out.push_str("<m:sSub><m:e>");
                emit_omml_base(base, out);
                out.push_str("</m:e><m:sub>");
                emit_omml_arg(sb, out);
                out.push_str("</m:sub></m:sSub>");
            }
            (None, Some(sp)) => {
                out.push_str("<m:sSup><m:e>");
                emit_omml_base(base, out);
                out.push_str("</m:e><m:sup>");
                emit_omml_arg(sp, out);
                out.push_str("</m:sup></m:sSup>");
            }
            (None, None) => emit_omml_node(base, out),
        },
        MathNode::Delim(open, inner, close) => {
            out.push_str("<m:d><m:dPr><m:begChr m:val=\"");
            xml_esc_into(open, out);
            out.push_str("\"/><m:endChr m:val=\"");
            xml_esc_into(close, out);
            out.push_str("\"/></m:dPr><m:e>");
            emit_omml_arg(inner, out);
            out.push_str("</m:e></m:d>");
        }
    }
}

fn emit_omml_run(text: &str, normal: bool, out: &mut String) {
    if text.is_empty() {
        return;
    }
    out.push_str("<m:r>");
    if normal {
        out.push_str("<m:rPr><m:nor/></m:rPr>");
    }
    out.push_str("<m:t xml:space=\"preserve\">");
    xml_esc_into(text, out);
    out.push_str("</m:t></m:r>");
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
        let mut depth = 0usize;
        loop {
            match reader.read_event() {
                Ok(Event::Start(_)) => depth += 1,
                Ok(Event::End(_)) => {
                    assert!(depth > 0, "{name}: unbalanced closing tag");
                    depth -= 1;
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => panic!("{name}: invalid XML at {}: {e}\n{text}", reader.error_position()),
            }
        }
        assert_eq!(depth, 0, "{name}: unclosed XML elements");
    }

    fn tiny_png() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&160u32.to_be_bytes());
        v.extend_from_slice(&90u32.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0]);
        v.extend_from_slice(&[0u8; 4]);
        v
    }

    #[test]
    fn docx_full_document_structure_xml_validity_and_media() {
        let dir = crate::vfs::TestDir::new("omn-docx-test");
        let assets = dir.join(".assets");
        std::fs::create_dir_all(&assets).unwrap();
        let png_path = assets.join("chart.png");
        std::fs::write(&png_path, tiny_png()).unwrap();

        let mut rich = RichText::plain("Normal ");
        rich.push("Bold", Marks { bold: true, ..Default::default() });
        rich.push(" Italic", Marks { italic: true, underline: true, strike: true, ..Default::default() });
        rich.push(" code", Marks { code: true, ..Default::default() });
        rich.push(" Colored", Marks { text_color: Some(ColorName("red".into())), bg_color: Some(ColorName("light-yellow".into())), ..Default::default() });
        rich.push(" Link", Marks { link: Some("https://example.com/a&b=1".into()), ..Default::default() });
        rich.push(" BadLink", Marks { link: Some("javascript:alert(1)".into()), ..Default::default() });
        rich.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(r"\frac{\alpha^2 + 1}{\sqrt{x_i}}".into()))), ..Default::default() });
        rich.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote("1".into()))), ..Default::default() });
        rich.push(" repeat", Marks::default());
        rich.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote("1".into()))), ..Default::default() });

        let mut para = Block::new(BlockKind::Text, rich);
        para.align = Align::Justify;

        let mut nested_bullet = Block::new(BlockKind::Bullet, RichText::plain("Parent bullet"));
        nested_bullet.children.push(Block::new(BlockKind::Bullet, RichText::plain("Child bullet")));

        let ordered_1 = Block::new(BlockKind::Ordered { seq: Some(3) }, RichText::plain("Third"));
        let ordered_2 = Block::new(BlockKind::Ordered { seq: None }, RichText::plain("Fourth"));

        let todo_done = Block::new(BlockKind::Todo { done: true }, RichText::plain("Completed task"));
        let todo_open = Block::new(BlockKind::Todo { done: false }, RichText::plain("Open task"));

        let quote = Block::new(BlockKind::Quote, RichText::default())
            .with_children(vec![Block::text("Quoted wisdom")]);

        let callout = Block::new(
            BlockKind::Callout {
                emoji: "💡".into(),
                bg: Some(ColorName("light-blue".into())),
                border: Some(ColorName("blue".into())),
                text_color: None,
                md: None,
            },
            RichText::default(),
        )
        .with_children(vec![Block::text("Important callout note")]);

        let code = Block::new(
            BlockKind::Code { lang: "Rust".into(), caption: Some("Listing 1".into()), wrap: true, show_code: true, raw: false, lines: true },
            RichText::plain("fn main() {\n    println!(\"hi <world> & friends\");\n}"),
        );

        let mut table = Table {
            col_widths: vec![120., 180., 140.],
            header_rows: 1,
            header_col: false,
            caption: Some("Summary Table".into()),
            rows: vec![
                vec![
                    TableCell { blocks: vec![Block::text("H1")], bg: None, valign: Some("center".into()), colspan: 2, rowspan: 1 },
                    TableCell::covered(),
                    TableCell { blocks: vec![Block::text("H3")], bg: Some(ColorName("light-green".into())), valign: None, colspan: 1, rowspan: 2 },
                ],
                vec![
                    TableCell { blocks: vec![Block::text("R1C1")], ..TableCell::empty() },
                    TableCell { blocks: vec![Block::text("R1C2")], ..TableCell::empty() },
                    TableCell::covered(),
                ],
            ],
            nowrap: vec![],
        };
        table.repair();

        let display_eq = Block::new(
            BlockKind::Text,
            RichText {
                text: "\u{fffc}".into(),
                runs: vec![Run {
                    len: "\u{fffc}".len(),
                    marks: Marks {
                        inline: Some(crate::docxml::to_inline(InlineKind::Equation(r"\sum_{k=1}^{\infty} \frac{1}{k^2}".into()))),
                        ..Default::default()
                    },
                }],
            },
        );

        let img_local = Block::new(
            BlockKind::Image {
                src_kind: "src".into(),
                src: ".assets/chart.png".into(),
                width: Some(320.),
                height: None,
                caption: Some("Figure 1".into()),
                crop: None,
                share: None,
            },
            RichText::default(),
        );
        let img_missing = Block::new(
            BlockKind::Image {
                src_kind: "src".into(),
                src: ".assets/missing.png".into(),
                width: None,
                height: None,
                caption: None,
                crop: None,
                share: None,
            },
            RichText::default(),
        );

        let mut fn_body = RichText::plain("[^1]: Footnote explanation with ");
        fn_body.push("reference link", Marks { link: Some("https://docs.example.org/fn".into()), ..Default::default() });
        fn_body.push(" ", Marks::default());
        fn_body.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote("1".into()))), ..Default::default() });
        fn_body.push(".", Marks::default());
        let fn_def = Block::new(BlockKind::Text, fn_body);
        let ctrl_text = Block::text("Control\x00Char\x07Safe");

        let mut blocks = vec![
            Block::new(BlockKind::Heading { level: 1, seq_auto: true }, RichText::plain("Intro")),
            Block::new(BlockKind::Heading { level: 2, seq_auto: true }, RichText::plain("Details")),
            Block::new(BlockKind::Heading { level: 6, seq_auto: false }, RichText::plain("Deep")),
            para,
            nested_bullet,
            ordered_1,
            ordered_2,
            todo_done,
            todo_open,
            quote,
            callout,
            code,
            Block::new(BlockKind::Table(table), RichText::default()),
            Block::new(BlockKind::Divider, RichText::default()),
            display_eq,
            img_local,
            img_missing,
            fn_def,
            ctrl_text,
        ];
        blocks.push(Block::new(BlockKind::SubPageList, RichText::default()));

        let doc = Document {
            title: RichText::plain("Design & Spec <v1>"),
            icon: Some("📘".into()),
            cover: None,
            blocks,
            props: None,
            comments: vec![],
        };

        let opts = DocxOptions {
            library_dir: Some(&dir),
            base_dir: Some(&dir),
            sub_pages: &["Subpage A".into()],
            author: Some("Tester"),
            ..Default::default()
        };
        let (bytes, report) = export_docx_bytes(&doc, &opts).unwrap();
        assert_eq!(report.embedded_images, 1);
        assert_eq!(report.missing_assets, vec![".assets/missing.png".to_string()]);
        assert_eq!(report.bytes_written, bytes.len());

        let mut arc = ZipArchive::open(std::io::Cursor::new(bytes.as_slice()), bytes.len() as u64).unwrap();
        let names: Vec<String> = arc.entries.iter().map(|e| e.name.clone()).collect();
        for required in [
            "[Content_Types].xml",
            "_rels/.rels",
            "docProps/core.xml",
            "docProps/app.xml",
            "word/document.xml",
            "word/styles.xml",
            "word/numbering.xml",
            "word/settings.xml",
            "word/footnotes.xml",
            "word/_rels/document.xml.rels",
            "word/_rels/footnotes.xml.rels",
            "word/media/image1.png",
        ] {
            assert!(names.contains(&required.to_string()), "missing {required} in {names:?}");
        }

        let mut xml_map = HashMap::new();
        for entry in arc.entries.clone() {
            let data = arc.read_entry_bytes(&entry, 10_000_000).unwrap();
            if entry.name.ends_with(".xml") || entry.name.ends_with(".rels") {
                assert_valid_xml(&entry.name, &data);
                xml_map.insert(entry.name, String::from_utf8(data).unwrap());
            } else if entry.name == "word/media/image1.png" {
                assert_eq!(data, tiny_png());
            }
        }

        let doc_xml = &xml_map["word/document.xml"];
        assert!(doc_xml.contains("Design &amp; Spec &lt;v1&gt;"));
        assert!(doc_xml.contains("w:val=\"Heading1\"") && doc_xml.contains("w:val=\"Heading6\""));
        assert!(doc_xml.contains("w:jc w:val=\"both\""));
        assert!(doc_xml.contains("w:gridSpan w:val=\"2\""));
        assert!(doc_xml.contains("w:vMerge w:val=\"restart\"") && doc_xml.contains("<w:vMerge/>"));
        assert!(doc_xml.contains("<w:tblHeader/>"));
        assert!(doc_xml.contains("Important callout note") && doc_xml.contains("💡"));
        assert!(doc_xml.contains("Listing 1") && doc_xml.contains("hi &lt;world&gt; &amp; friends"));
        assert!(doc_xml.contains("<m:oMathPara>") && doc_xml.contains("<m:f>") && doc_xml.contains("<m:rad>") && doc_xml.contains("<m:sSup>"));
        assert!(doc_xml.contains("☑ ") && doc_xml.contains("☐ "));
        assert!(doc_xml.contains("<w:drawing>") && doc_xml.contains("r:embed="));
        assert_eq!(doc_xml.matches("<w:footnoteReference w:id=\"1\"/>").count(), 1);
        assert!(doc_xml.contains("[1]"));
        assert!(!doc_xml.contains("javascript:alert(1)"));
        assert!(doc_xml.contains("ControlCharSafe"));

        let rels_xml = &xml_map["word/_rels/document.xml.rels"];
        assert!(rels_xml.contains("Target=\"https://example.com/a&amp;b=1\" TargetMode=\"External\""));
        assert!(rels_xml.contains("Target=\"media/image1.png\""));
        assert!(rels_xml.contains("Target=\"footnotes.xml\""));
        assert!(!rels_xml.contains("https://docs.example.org/fn"));

        let fn_rels_xml = &xml_map["word/_rels/footnotes.xml.rels"];
        assert!(fn_rels_xml.contains("Id=\"rId1\"") && fn_rels_xml.contains("Target=\"https://docs.example.org/fn\" TargetMode=\"External\""));

        let fn_xml = &xml_map["word/footnotes.xml"];
        assert!(fn_xml.contains("Footnote explanation with ") && fn_xml.contains("<w:hyperlink r:id=\"rId1\""));
        assert!(!fn_xml.contains("<w:footnoteReference"));

        let num_xml = &xml_map["word/numbering.xml"];
        assert!(num_xml.contains("<w:startOverride w:val=\"3\"/>"));

        let out_file = dir.join("out.docx");
        let file_rep = export_docx_to(&doc, &out_file, &opts).unwrap();
        assert_eq!(file_rep.embedded_images, 1);
        assert!(out_file.is_file());
    }

    #[test]
    fn docx_image_dimension_sniffing_handles_png_gif_bmp_and_malformed() {
        assert_eq!(sniff_dimensions(&tiny_png(), "png"), Some((160, 90)));
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&320u16.to_le_bytes());
        gif.extend_from_slice(&240u16.to_le_bytes());
        assert_eq!(sniff_dimensions(&gif, "gif"), Some((320, 240)));
        assert_eq!(sniff_dimensions(b"not-a-jpeg", "jpg"), None);
        assert_eq!(sniff_dimensions(b"bad", "webp"), None);
    }

    #[test]
    fn docx_handles_data_uri_grid_annotations_edge_math_and_empty_doc() {
        let data_uri = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(tiny_png())
        );
        let mut ann = RichText::default();
        ann.push("wavy", Marks { annotation: Some(Annotation::new(AnnotationKind::Wavy, Some("purple".into()))), ..Default::default() });
        ann.push(" hi", Marks { annotation: Some(Annotation::new(AnnotationKind::Highlight, Some("yellow".into()))), ..Default::default() });
        ann.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(r"\left(\frac{a}{b}\right)^2^3 + \sqrt[3]{x} + \frac{}{}".into()))), ..Default::default() });
        let deep = format!("{}{}", "{".repeat(64), "x".repeat(4));
        ann.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(deep))), ..Default::default() });

        let grid = Block::new(BlockKind::Grid, RichText::default()).with_children(vec![
            Block::new(BlockKind::Column { ratio: 0.4 }, RichText::default()).with_children(vec![Block::text("Left col")]),
            Block::new(BlockKind::Column { ratio: 0.6 }, RichText::default()).with_children(vec![Block::text("Right col")]),
        ]);
        let doc = Document {
            title: RichText::plain("Edge Cases"),
            cover: Some(Cover { src: data_uri.clone(), x: 0.5, y: 0.5 }),
            blocks: vec![
                Block::new(BlockKind::Text, ann),
                grid,
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: data_uri,
                        width: None,
                        height: None,
                        caption: None,
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
            ],
            ..Default::default()
        };
        let (bytes, rep) = export_docx_bytes(&doc, &DocxOptions::default()).unwrap();
        assert_eq!(rep.embedded_images, 1);
        assert!(rep.missing_assets.is_empty());
        let mut arc = ZipArchive::open(std::io::Cursor::new(bytes.as_slice()), bytes.len() as u64).unwrap();
        for e in arc.entries.clone() {
            let data = arc.read_entry_bytes(&e, 10_000_000).unwrap();
            if e.name.ends_with(".xml") || e.name.ends_with(".rels") {
                assert_valid_xml(&e.name, &data);
            }
        }
        let doc_entry = arc.entries.iter().find(|e| e.name == "word/document.xml").unwrap().clone();
        let xml = String::from_utf8(arc.read_entry_bytes(&doc_entry, 10_000_000).unwrap()).unwrap();
        assert!(xml.contains("w:val=\"wave\"") && xml.contains("Left col") && xml.contains("Right col") && xml.contains("<m:d>"));

        let (empty_bytes, _) = export_docx_bytes(&Document::default(), &DocxOptions::default()).unwrap();
        let mut empty_arc = ZipArchive::open(std::io::Cursor::new(empty_bytes.as_slice()), empty_bytes.len() as u64).unwrap();
        for e in empty_arc.entries.clone() {
            let data = empty_arc.read_entry_bytes(&e, 10_000_000).unwrap();
            if e.name.ends_with(".xml") || e.name.ends_with(".rels") {
                assert_valid_xml(&e.name, &data);
            }
        }

        let svg_dir = crate::vfs::TestDir::new("omn-docx-svg");
        let svg_path = svg_dir.join("vector.svg");
        std::fs::write(&svg_path, b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"></svg>").unwrap();
        let svg_doc = Document {
            title: RichText::plain("Svg Fallback"),
            blocks: vec![Block::new(
                BlockKind::Image {
                    src_kind: "src".into(),
                    src: "vector.svg".into(),
                    width: None,
                    height: None,
                    caption: Some("Vector".into()),
                    crop: None,
                    share: None,
                },
                RichText::default(),
            )],
            ..Default::default()
        };
        let (svg_bytes, svg_rep) = export_docx_bytes(&svg_doc, &DocxOptions { base_dir: Some(&svg_dir), ..Default::default() }).unwrap();
        assert_eq!(svg_rep.embedded_images, 0);
        assert_eq!(svg_rep.missing_assets, vec!["vector.svg".to_string()]);
        let svg_arc = ZipArchive::open(std::io::Cursor::new(svg_bytes.as_slice()), svg_bytes.len() as u64).unwrap();
        assert!(!svg_arc.entries.iter().any(|e| e.name.ends_with(".svg")));
    }

    #[test]
    fn docx_export_blocks_outside_root_and_file_uri_image_exfiltration() {
        let secret_dir = crate::vfs::TestDir::new("omn-docx-secret");
        let vault_dir = crate::vfs::TestDir::new("omn-docx-vault");
        let secret_png = secret_dir.join("secret.png");
        let png = tiny_png();
        std::fs::write(&secret_png, &png).unwrap();

        let file_uri = format!("file://{}", secret_png.display());
        let traversal = format!("../{}/secret.png", secret_dir.path().file_name().unwrap().to_string_lossy());
        let doc = Document {
            title: RichText::plain("Security"),
            blocks: vec![
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: file_uri.clone(),
                        width: None,
                        height: None,
                        caption: None,
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
                Block::new(
                    BlockKind::Image {
                        src_kind: "src".into(),
                        src: traversal.clone(),
                        width: None,
                        height: None,
                        caption: None,
                        crop: None,
                        share: None,
                    },
                    RichText::default(),
                ),
            ],
            ..Default::default()
        };
        let (_bytes, rep) = export_docx_bytes(
            &doc,
            &DocxOptions {
                library_dir: Some(vault_dir.path()),
                base_dir: Some(vault_dir.path()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(rep.embedded_images, 0);
        assert!(rep.missing_assets.contains(&file_uri));
        assert!(rep.missing_assets.contains(&traversal));
    }

    #[test]
    fn docx_export_sanitizes_math_and_pads_ragged_tables() {
        let ragged = Table {
            col_widths: vec![120., 120., 120.],
            header_rows: 0,
            header_col: false,
            caption: None,
            rows: vec![
                vec![
                    TableCell { blocks: vec![Block::text("A")], ..TableCell::empty() },
                    TableCell { blocks: vec![Block::text("B")], ..TableCell::empty() },
                    TableCell { blocks: vec![Block::text("C")], ..TableCell::empty() },
                ],
                vec![TableCell { blocks: vec![Block::text("Only1")], ..TableCell::empty() }],
            ],
            nowrap: vec![],
        };
        let eq_block = Block::new(
            BlockKind::Text,
            RichText {
                text: "\u{fffc}".into(),
                runs: vec![Run {
                    len: "\u{fffc}".len(),
                    marks: Marks {
                        inline: Some(crate::docxml::to_inline(InlineKind::Equation(
                            "x\x00 + \\frac{}{y} + \\sqrt{}".into(),
                        ))),
                        ..Default::default()
                    },
                }],
            },
        );
        let doc = Document {
            title: RichText::plain("Math & Ragged"),
            blocks: vec![eq_block, Block::new(BlockKind::Table(ragged), RichText::default())],
            ..Default::default()
        };
        let (bytes, _) = export_docx_bytes(&doc, &DocxOptions::default()).unwrap();
        let mut arc = ZipArchive::open(std::io::Cursor::new(bytes.as_slice()), bytes.len() as u64).unwrap();
        for e in arc.entries.clone() {
            let data = arc.read_entry_bytes(&e, 10_000_000).unwrap();
            if e.name.ends_with(".xml") || e.name.ends_with(".rels") {
                assert_valid_xml(&e.name, &data);
            }
        }
        let doc_entry = arc.entries.iter().find(|e| e.name == "word/document.xml").unwrap().clone();
        let xml = String::from_utf8(arc.read_entry_bytes(&doc_entry, 10_000_000).unwrap()).unwrap();
        assert!(!xml.contains('\x00'));
        assert!(!xml.contains("<m:e></m:e>"), "empty <m:e> should contain placeholder run: {xml}");
        assert_eq!(xml.matches("<w:tc>").count(), 6, "ragged row must be padded to 3 cells");
    }
}
