use std::path::Path;
use std::sync::Arc;

use fdl_core::doc_stats;
use fdl_core::docxml;
use fdl_core::markdown;
use fdl_core::model::{
    Align, Annotation, AnnotationKind, Block, BlockKind, ButtonAction, ColorName, Countdown,
    Cover, Document, FileBlock, FileView, Inline, InlineButton, InlineDocLink, InlineKind,
    InlineReminder, Marks, RichText, Table, TableCell,
};
use fdl_core::store::{DocKind, Entry, Store, image_path_in};
use fdl_core::table::TableRef;
use fdl_core::whiteboard::Board;

use crate::schema::{
    BacklinkDto, CoverDto, RichBlockDto, RichDocumentDto, RichInlineDto, RichMarksDto,
    RichOutlineItemDto, RichRunDto, RichTableCellDto, RichTableDto, SaveRichDocumentInput,
};

pub fn encode_url_path(rel: &str) -> String {
    let mut out = String::with_capacity(rel.len() + 16);
    for (idx, seg) in rel.split('/').enumerate() {
        if idx > 0 {
            out.push('/');
        }
        for b in seg.as_bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(*b as char);
                }
                _ => {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

pub fn resolve_media_url(top_dir: &Path, src: &str) -> Option<String> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(name) = trimmed.strip_prefix("preset:") {
        let clean: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if !clean.is_empty() {
            return Some(format!("/covers/{clean}.jpg"));
        }
        return None;
    }
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("/covers/")
        || trimmed.starts_with("/library/")
    {
        return Some(trimmed.to_string());
    }
    let resolved = image_path_in(top_dir, trimmed)?;
    if !resolved.is_file() {
        return None;
    }
    let rel = resolved.strip_prefix(top_dir).ok()?;
    let rel_str = rel
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    if rel_str.is_empty() {
        None
    } else {
        Some(format!("/library/{}", encode_url_path(&rel_str)))
    }
}

pub fn quick_extract_cover_url(store: &Store, entry: &Entry) -> Option<String> {
    if entry.meta.folder.is_some() || entry.meta.kind != DocKind::Doc || entry.meta.markdown {
        return None;
    }
    let path = store.file_path(&entry.id)?;
    let mut f = std::fs::File::open(path).ok()?;
    use std::io::Read;
    let mut buf = [0u8; 512];
    let n = f.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]);
    let idx = head.find("cover=\"")?;
    let rest = &head[idx + 7..];
    let end = rest.find('"')?;
    let raw = rest[..end].replace("&amp;", "&");
    resolve_media_url(store.top_dir(), &raw)
}

fn align_to_str(a: Align) -> Option<String> {
    match a {
        Align::Left => None,
        Align::Center => Some("center".to_string()),
        Align::Right => Some("right".to_string()),
        Align::Justify => Some("justify".to_string()),
    }
}

fn str_to_align(s: Option<&str>) -> Align {
    match s {
        Some("center") => Align::Center,
        Some("right") => Align::Right,
        Some("justify") => Align::Justify,
        _ => Align::Left,
    }
}

fn inline_to_dto(inline: &Inline) -> RichInlineDto {
    match &inline.kind {
        InlineKind::Equation(src) => RichInlineDto {
            kind: "equation".to_string(),
            text: Some(src.clone()),
            target_id: None,
            href: None,
            color: None,
            raw_xml: Some(inline.xml.clone()),
        },
        InlineKind::DocLink(l) => RichInlineDto {
            kind: "docLink".to_string(),
            text: Some(l.title.clone()),
            target_id: Some(l.id.clone()),
            href: None,
            color: None,
            raw_xml: Some(inline.xml.clone()),
        },
        InlineKind::Reminder(r) => RichInlineDto {
            kind: "reminder".to_string(),
            text: Some(r.label(" ")),
            target_id: None,
            href: None,
            color: None,
            raw_xml: Some(inline.xml.clone()),
        },
        InlineKind::Button(b) => RichInlineDto {
            kind: "button".to_string(),
            text: Some(b.text.clone()),
            target_id: None,
            href: Some(b.src.clone()),
            color: Some(b.color.clone()),
            raw_xml: Some(inline.xml.clone()),
        },
        InlineKind::File(f) => RichInlineDto {
            kind: "file".to_string(),
            text: Some(f.name.clone()),
            target_id: None,
            href: Some(f.src.clone()),
            color: None,
            raw_xml: Some(inline.xml.clone()),
        },
        InlineKind::Footnote(id) => RichInlineDto {
            kind: "footnote".to_string(),
            text: Some(id.clone()),
            target_id: Some(id.clone()),
            href: None,
            color: None,
            raw_xml: Some(inline.xml.clone()),
        },
        InlineKind::Other { tag } => RichInlineDto {
            kind: tag.clone(),
            text: None,
            target_id: None,
            href: None,
            color: None,
            raw_xml: Some(inline.xml.clone()),
        },
    }
}

fn dto_to_inline(dto: &RichInlineDto) -> Inline {
    let xml = dto.raw_xml.clone().unwrap_or_default();
    let kind = match dto.kind.as_str() {
        "equation" => InlineKind::Equation(dto.text.clone().unwrap_or_default()),
        "docLink" => InlineKind::DocLink(InlineDocLink {
            id: dto.target_id.clone().unwrap_or_default(),
            title: dto.text.clone().unwrap_or_default(),
        }),
        "reminder" => InlineKind::Reminder(InlineReminder {
            expire: 0,
            notify: 0,
            should_notify: false,
            whole_day: true,
        }),
        "button" => InlineKind::Button(InlineButton {
            text: dto.text.clone().unwrap_or_else(|| "Button".to_string()),
            action: ButtonAction::OpenLink,
            src: dto.href.clone().unwrap_or_default(),
            color: dto
                .color
                .clone()
                .unwrap_or_else(|| fdl_core::model::BUTTON_DEFAULT_COLOR.to_string()),
        }),
        "file" => InlineKind::File(FileBlock {
            src_kind: "src".to_string(),
            src: dto.href.clone().unwrap_or_default(),
            name: dto.text.clone().unwrap_or_default(),
            view: FileView::Card,
        }),
        "footnote" => InlineKind::Footnote(dto.text.clone().unwrap_or_default()),
        other => InlineKind::Other {
            tag: other.to_string(),
        },
    };
    let final_xml = if !xml.is_empty() {
        xml
    } else if let InlineKind::Equation(ref eq) = kind {
        format!("<equation>{}</equation>", eq.replace('&', "&amp;").replace('<', "&lt;"))
    } else {
        String::new()
    };
    Inline {
        kind,
        xml: final_xml,
    }
}

fn richtext_to_runs(rt: &RichText) -> Vec<RichRunDto> {
    if rt.text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(rt.runs.len().max(1));
    for (range, m) in rt.spans() {
        let seg = &rt.text[range];
        if seg.is_empty() {
            continue;
        }
        let marks = RichMarksDto {
            bold: m.bold,
            italic: m.italic,
            underline: m.underline,
            strike: m.strike,
            code: m.code,
            link: m.link.clone(),
            text_color: m.text_color.as_ref().map(|c| c.0.clone()),
            bg_color: m.bg_color.as_ref().map(|c| c.0.clone()),
            annotation_kind: m.annotation.as_ref().map(|a| a.kind.as_str().to_string()),
            annotation_color: m.annotation.as_ref().and_then(|a| a.color.clone()),
            inline: m.inline.as_ref().map(inline_to_dto),
        };
        out.push(RichRunDto {
            text: seg.to_string(),
            marks,
        });
    }
    out
}

fn runs_to_richtext(runs: &[RichRunDto]) -> RichText {
    let mut rt = RichText::default();
    for run in runs {
        let annotation = run
            .marks
            .annotation_kind
            .as_deref()
            .and_then(AnnotationKind::parse)
            .map(|k| Annotation::new(k, run.marks.annotation_color.clone()));
        let inline = run.marks.inline.as_ref().map(dto_to_inline);
        let marks = Marks {
            bold: run.marks.bold,
            italic: run.marks.italic,
            underline: run.marks.underline,
            strike: run.marks.strike,
            code: run.marks.code,
            link: run.marks.link.clone().filter(|s| !s.trim().is_empty()),
            text_color: run
                .marks
                .text_color
                .clone()
                .filter(|s| !s.trim().is_empty())
                .map(ColorName),
            bg_color: run
                .marks
                .bg_color
                .clone()
                .filter(|s| !s.trim().is_empty())
                .map(ColorName),
            annotation,
            inline: inline.clone(),
            comments: Vec::new(),
        };
        let text = if inline.is_some() && run.text.is_empty() {
            "\u{fffc}"
        } else {
            run.text.as_str()
        };
        rt.push(text, marks);
    }
    rt
}

fn block_to_dto(
    top_dir: &Path,
    b: &Block,
    outline: &mut Vec<RichOutlineItemDto>,
    seq_id: &mut usize,
) -> RichBlockDto {
    *seq_id += 1;
    let id = format!("b-{}", b.id.0);
    let runs = richtext_to_runs(&b.text);
    let children: Vec<RichBlockDto> = b
        .children
        .iter()
        .map(|c| block_to_dto(top_dir, c, outline, seq_id))
        .collect();

    let mut dto = RichBlockDto {
        id: id.clone(),
        kind: "text".to_string(),
        runs,
        align: align_to_str(b.align),
        bg: b.bg.as_ref().map(|c| c.0.clone()),
        folded: b.folded,
        children,
        level: None,
        seq: None,
        done: None,
        lang: None,
        caption: None,
        wrap: None,
        lines: None,
        emoji: None,
        border: None,
        text_color: None,
        src: None,
        src_kind: None,
        resolved_url: None,
        width: None,
        height: None,
        ratio: None,
        table: None,
        file_name: None,
        board_svg: None,
        board_scene_json: None,
        countdown_date: None,
        countdown_color: None,
        countdown_duration: None,
        countdown_start: None,
        raw_tag: None,
        raw_xml: None,
    };

    match &b.kind {
        BlockKind::Text => {
            dto.kind = "text".to_string();
        }
        BlockKind::Heading { level, .. } => {
            dto.kind = "heading".to_string();
            dto.level = Some(*level);
            let plain = b.text.plain_text();
            if !plain.trim().is_empty() {
                outline.push(RichOutlineItemDto {
                    block_id: id,
                    level: *level,
                    text: plain.trim().to_string(),
                });
            }
        }
        BlockKind::Bullet => {
            dto.kind = "bullet".to_string();
        }
        BlockKind::Ordered { seq } => {
            dto.kind = "ordered".to_string();
            dto.seq = *seq;
        }
        BlockKind::Todo { done } => {
            dto.kind = "todo".to_string();
            dto.done = Some(*done);
        }
        BlockKind::Code {
            lang,
            caption,
            wrap,
            lines,
            ..
        } => {
            dto.kind = "code".to_string();
            dto.lang = Some(lang.clone());
            dto.caption = caption.clone();
            dto.wrap = Some(*wrap);
            dto.lines = Some(*lines);
        }
        BlockKind::Quote => {
            dto.kind = "quote".to_string();
        }
        BlockKind::Callout {
            emoji,
            bg,
            border,
            text_color,
            ..
        } => {
            dto.kind = "callout".to_string();
            dto.emoji = Some(emoji.clone());
            dto.bg = bg.as_ref().map(|c| c.0.clone());
            dto.border = border.as_ref().map(|c| c.0.clone());
            dto.text_color = text_color.as_ref().map(|c| c.0.clone());
        }
        BlockKind::Divider => {
            dto.kind = "divider".to_string();
        }
        BlockKind::Image {
            src_kind,
            src,
            width,
            height,
            caption,
            ..
        } => {
            dto.kind = "image".to_string();
            dto.src_kind = Some(src_kind.clone());
            dto.src = Some(src.clone());
            dto.resolved_url = resolve_media_url(top_dir, src);
            dto.width = *width;
            dto.height = *height;
            dto.caption = caption.clone();
        }
        BlockKind::Table(t) => {
            dto.kind = "table".to_string();
            let rows = t
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| {
                            let cell_blocks = cell
                                .blocks
                                .iter()
                                .map(|cb| block_to_dto(top_dir, cb, outline, seq_id))
                                .collect();
                            RichTableCellDto {
                                blocks: cell_blocks,
                                bg: cell.bg.as_ref().map(|c| c.0.clone()),
                                colspan: cell.colspan,
                                rowspan: cell.rowspan,
                                covered: cell.is_covered(),
                            }
                        })
                        .collect()
                })
                .collect();
            dto.table = Some(RichTableDto {
                col_widths: t.col_widths.clone(),
                header_rows: t.header_rows,
                header_col: t.header_col,
                caption: t.caption.clone(),
                rows,
            });
        }
        BlockKind::Grid => {
            dto.kind = "grid".to_string();
        }
        BlockKind::Column { ratio } => {
            dto.kind = "column".to_string();
            dto.ratio = Some(*ratio);
        }
        BlockKind::SubPageList => {
            dto.kind = "subPageList".to_string();
        }
        BlockKind::Countdown(cd) => {
            dto.kind = "countdown".to_string();
            dto.countdown_date = Some(cd.date.clone());
            dto.countdown_color = Some(cd.color.clone());
            dto.countdown_duration = Some(cd.duration);
            dto.countdown_start = Some(cd.start);
        }
        BlockKind::File(fb) => {
            dto.kind = "file".to_string();
            dto.src = Some(fb.src.clone());
            dto.src_kind = Some(fb.src_kind.clone());
            dto.file_name = Some(fb.name.clone());
            dto.resolved_url = resolve_media_url(top_dir, &fb.src);
        }
        BlockKind::Board(bd) => {
            dto.kind = "board".to_string();
            dto.height = Some(bd.height);
            dto.board_svg = Some(bd.svg_in(top_dir));
            dto.board_scene_json = Some(bd.scene_json());
        }
        BlockKind::DataTable(tr) => {
            dto.kind = "dataTable".to_string();
            dto.src = Some(tr.src.clone());
        }
        BlockKind::Raw { tag, xml } => {
            dto.kind = "raw".to_string();
            dto.raw_tag = Some(tag.clone());
            dto.raw_xml = Some(xml.clone());
        }
    }
    dto
}

fn dto_to_block(dto: &RichBlockDto) -> Block {
    let text = runs_to_richtext(&dto.runs);
    let children: Vec<Block> = dto.children.iter().map(dto_to_block).collect();
    let kind = match dto.kind.as_str() {
        "heading" => BlockKind::Heading {
            level: dto.level.unwrap_or(1).clamp(1, 6),
            seq_auto: false,
        },
        "bullet" => BlockKind::Bullet,
        "ordered" => BlockKind::Ordered { seq: dto.seq },
        "todo" => BlockKind::Todo {
            done: dto.done.unwrap_or(false),
        },
        "code" => BlockKind::Code {
            lang: dto.lang.clone().unwrap_or_default(),
            caption: dto.caption.clone(),
            wrap: dto.wrap.unwrap_or(false),
            show_code: false,
            raw: false,
            lines: dto.lines.unwrap_or(true),
        },
        "quote" => BlockKind::Quote,
        "callout" => BlockKind::Callout {
            emoji: dto.emoji.clone().unwrap_or_else(|| "💡".to_string()),
            bg: dto.bg.clone().filter(|s| !s.is_empty()).map(ColorName),
            border: dto.border.clone().filter(|s| !s.is_empty()).map(ColorName),
            text_color: dto
                .text_color
                .clone()
                .filter(|s| !s.is_empty())
                .map(ColorName),
            md: None,
        },
        "divider" => BlockKind::Divider,
        "image" => BlockKind::Image {
            src_kind: dto
                .src_kind
                .clone()
                .unwrap_or_else(|| "src".to_string()),
            src: dto.src.clone().unwrap_or_default(),
            width: dto.width,
            height: dto.height,
            caption: dto.caption.clone(),
            crop: None,
            share: None,
        },
        "table" => {
            let mut table = if let Some(td) = &dto.table {
                let rows = td
                    .rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| {
                                if cell.covered {
                                    TableCell::covered()
                                } else {
                                    let blocks: Vec<Block> = if cell.blocks.is_empty() {
                                        vec![Block::text("")]
                                    } else {
                                        cell.blocks.iter().map(dto_to_block).collect()
                                    };
                                    TableCell {
                                        blocks,
                                        bg: cell.bg.clone().map(ColorName),
                                        valign: None,
                                        colspan: cell.colspan.max(1),
                                        rowspan: cell.rowspan.max(1),
                                    }
                                }
                            })
                            .collect()
                    })
                    .collect();
                Table {
                    col_widths: td.col_widths.clone(),
                    header_rows: td.header_rows,
                    header_col: td.header_col,
                    caption: td.caption.clone(),
                    rows,
                    nowrap: Vec::new(),
                }
            } else {
                Table {
                    col_widths: vec![120., 120.],
                    header_rows: 1,
                    header_col: false,
                    caption: None,
                    rows: vec![
                        vec![TableCell::empty(), TableCell::empty()],
                        vec![TableCell::empty(), TableCell::empty()],
                    ],
                    nowrap: Vec::new(),
                }
            };
            table.repair();
            BlockKind::Table(table)
        }
        "grid" => BlockKind::Grid,
        "column" => BlockKind::Column {
            ratio: dto.ratio.unwrap_or(0.5),
        },
        "subPageList" => BlockKind::SubPageList,
        "countdown" => BlockKind::Countdown(Countdown {
            duration: dto.countdown_duration.unwrap_or(0.),
            start: dto.countdown_start.unwrap_or(0),
            notify: true,
            color: dto
                .countdown_color
                .clone()
                .unwrap_or_else(|| fdl_core::model::COUNTDOWN_COLORS[1].to_string()),
            by_date: dto
                .countdown_date
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
            dhms: [0; 4],
            date: dto.countdown_date.clone().unwrap_or_default(),
            time: String::new(),
        }),
        "file" => BlockKind::File(FileBlock {
            src_kind: dto
                .src_kind
                .clone()
                .unwrap_or_else(|| "src".to_string()),
            src: dto.src.clone().unwrap_or_default(),
            name: dto.file_name.clone().unwrap_or_default(),
            view: FileView::Card,
        }),
        "board" => {
            let h = dto.height.unwrap_or(fdl_core::whiteboard::DEFAULT_HEIGHT);
            let bd = dto
                .board_scene_json
                .as_deref()
                .and_then(|s| Board::from_scene(s, h))
                .unwrap_or_default();
            BlockKind::Board(Arc::new(bd))
        }
        "dataTable" => BlockKind::DataTable(TableRef::new(dto.src.clone().unwrap_or_default())),
        "raw" => BlockKind::Raw {
            tag: dto.raw_tag.clone().unwrap_or_else(|| "div".to_string()),
            xml: dto.raw_xml.clone().unwrap_or_default(),
        },
        _ => BlockKind::Text,
    };

    let mut block = Block::new(kind, text);
    block.align = str_to_align(dto.align.as_deref());
    if !matches!(block.kind, BlockKind::Callout { .. }) {
        block.bg = dto.bg.clone().filter(|s| !s.is_empty()).map(ColorName);
    }
    block.folded = dto.folded;
    block.children = if matches!(block.kind, BlockKind::Quote | BlockKind::Callout { .. })
        && children.is_empty()
    {
        if !block.text.is_empty() {
            let moved = std::mem::take(&mut block.text);
            vec![Block::new(BlockKind::Text, moved)]
        } else {
            vec![Block::text("")]
        }
    } else {
        children
    };
    block
}

pub fn document_to_rich_dto(
    store: &Store,
    all_entries: &[Entry],
    entry: &Entry,
    doc: &Document,
) -> RichDocumentDto {
    let locked = store.is_locked(&entry.id);
    let read_only = entry.meta.read_only_file() || locked;
    let mut outline = Vec::new();
    let mut seq = 0usize;
    let blocks: Vec<RichBlockDto> = doc
        .blocks
        .iter()
        .map(|b| block_to_dto(store.top_dir(), b, &mut outline, &mut seq))
        .collect();

    let cover = doc.cover.as_ref().map(|c| CoverDto {
        src: c.src.clone(),
        x: c.x,
        y: c.y,
        resolved_url: resolve_media_url(store.top_dir(), &c.src),
    });

    let opts = markdown::Options {
        library_dir: Some(store.top_dir()),
        ..Default::default()
    };
    let markdown_body = if entry.meta.kind == DocKind::Doc && !entry.meta.read_only_file() {
        markdown::write_file_with(doc, "", &opts).text
    } else {
        doc.plain_text()
    };

    let stats_text = doc_stats::doc_text(doc);
    let word_count = doc_stats::word_count(&stats_text);
    let char_count = doc_stats::char_count(&stats_text);

    let title = if doc.title.text.trim().is_empty() {
        entry.title.clone()
    } else {
        doc.title.text.clone()
    };

    let backlinks = collect_backlinks(all_entries, &entry.id);
    let tags = doc.tags();

    RichDocumentDto {
        id: entry.id.clone(),
        title,
        icon: doc.icon.clone().or_else(|| entry.icon.clone()),
        cover,
        kind: match entry.meta.kind {
            DocKind::Doc => "doc".to_string(),
            DocKind::Board => "board".to_string(),
            DocKind::Table => "table".to_string(),
        },
        markdown: entry.meta.markdown,
        read_only,
        locked,
        pinned: entry.meta.pinned,
        parent_id: entry.meta.parent.clone(),
        rel: entry.meta.rel.clone(),
        created: doc_stats::created(entry.meta.created, doc.props.as_deref()),
        modified: entry.meta.modified,
        props: doc.props.clone(),
        tags,
        blocks,
        outline,
        backlinks,
        markdown_body,
        word_count,
        char_count,
    }
}

pub fn apply_rich_input(existing: &Document, input: &SaveRichDocumentInput) -> Document {
    let mut updated = existing.clone();
    updated.title = RichText::plain(input.title.trim());
    updated.icon = input.icon.clone().filter(|s| !s.trim().is_empty());
    updated.cover = input.cover.as_ref().and_then(|c| {
        let src = c.src.trim();
        if src.is_empty() {
            None
        } else {
            Some(Cover {
                src: src.to_string(),
                x: c.x,
                y: c.y,
            })
        }
    });
    let blocks: Vec<Block> = input.blocks.iter().map(dto_to_block).collect();
    updated.blocks = if blocks.is_empty() {
        vec![Block::text("")]
    } else {
        blocks
    };
    updated
}

pub fn collect_backlinks(all: &[Entry], target_id: &str) -> Vec<BacklinkDto> {
    let mut out = Vec::new();
    for e in all {
        if e.id == target_id || e.meta.folder.is_some() {
            continue;
        }
        if let Some(link) = e.links.iter().find(|l| l.target == target_id) {
            let line_text: String = link.line.iter().map(|(s, _)| s.as_str()).collect();
            let snippet = if line_text.trim().is_empty() {
                e.body.chars().take(100).collect()
            } else {
                line_text.trim().chars().take(120).collect()
            };
            out.push(BacklinkDto {
                id: e.id.clone(),
                title: e.title.clone(),
                icon: e.icon.clone(),
                kind: match e.meta.kind {
                    DocKind::Doc => "doc".to_string(),
                    DocKind::Board => "board".to_string(),
                    DocKind::Table => "table".to_string(),
                },
                snippet,
            });
        }
    }
    out
}

pub fn showcase_xml_document_localized(chinese: bool) -> Document {
    if chinese {
        let mut callout_rt = RichText::default();
        callout_rt.push("欢迎来到你的 ", Marks::default());
        callout_rt.push(
            "本地优先 · 灵感工作室",
            Marks {
                bold: true,
                ..Default::default()
            },
        );
        callout_rt.push(
            "。所有富文本文档、无限画板与多视图数据库均以与桌面端 Oh My Notes 完全一致的开放格式安全保存在本机。",
            Marks::default(),
        );

        let mut intro_rt = RichText::default();
        intro_rt.push("随心排版：", Marks::default());
        intro_rt.push("粗体", Marks { bold: true, ..Default::default() });
        intro_rt.push("、", Marks::default());
        intro_rt.push("斜体", Marks { italic: true, ..Default::default() });
        intro_rt.push("、", Marks::default());
        intro_rt.push("下划线", Marks { underline: true, ..Default::default() });
        intro_rt.push("、", Marks::default());
        intro_rt.push("行内代码", Marks { code: true, ..Default::default() });
        intro_rt.push("，以及 ", Marks::default());
        intro_rt.push(
            "彩色墨水",
            Marks {
                text_color: Some(ColorName("blue".to_string())),
                ..Default::default()
            },
        );
        intro_rt.push(" 与 ", Marks::default());
        intro_rt.push(
            "荧光高亮",
            Marks {
                bg_color: Some(ColorName("light-yellow".to_string())),
                ..Default::default()
            },
        );
        intro_rt.push("。轻触 ", Marks::default());
        intro_rt.push("+", Marks { bold: true, ..Default::default() });
        intro_rt.push(" 或输入 ", Marks::default());
        intro_rt.push("/", Marks { code: true, ..Default::default() });
        intro_rt.push(" 即可在触屏上流畅插入任意内容块。", Marks::default());

        let cell = |txt: &str, bold: bool| TableCell {
            blocks: vec![Block::new(
                BlockKind::Text,
                if bold {
                    let mut rt = RichText::default();
                    rt.push(txt, Marks { bold: true, ..Default::default() });
                    rt
                } else {
                    RichText::plain(txt)
                },
            )],
            bg: None,
            valign: None,
            colspan: 1,
            rowspan: 1,
        };

        let mut table = Table {
            col_widths: vec![170., 130., 180.],
            header_rows: 1,
            header_col: false,
            caption: None,
            rows: vec![
                vec![cell("工作区", true), cell("文件格式", true), cell("移动端能力", true)],
                vec![cell("富文本工作室", false), cell(".xml / .md", false), cell("无损所见即所得 · 封面与大纲", false)],
                vec![cell("无限画板", false), cell(".excalidraw", false), cell("触控矢量绘制 · 自由缩放", false)],
                vec![cell("多维数据库", false), cell(".sqlite", false), cell("表格 · 看板 · 卡片视图", false)],
            ],
            nowrap: Vec::new(),
        };
        table.repair();

        let mermaid_src = "flowchart LR\n    A[触控工作室] --> B[Rust fdl_core]\n    B --> C[富文本 XML / MD]\n    B --> D[矢量画板]\n    B --> E[SQLite 数据库]";

        let mut doc = Document {
            title: RichText::plain("Oh My Notes 灵感工作室"),
            icon: Some("✦".to_string()),
            cover: Some(Cover {
                src: "preset:landscape-3".to_string(),
                x: 0.,
                y: 0.05,
            }),
            blocks: vec![
                Block::new(
                    BlockKind::Callout {
                        emoji: "🌿".to_string(),
                        bg: Some(ColorName("light-green".to_string())),
                        border: Some(ColorName("green".to_string())),
                        text_color: None,
                        md: None,
                    },
                    RichText::default(),
                )
                .with_children(vec![Block::new(BlockKind::Text, callout_rt)]),
                Block::new(
                    BlockKind::Heading { level: 1, seq_auto: false },
                    RichText::plain("为深度思考而打造的移动纸墨"),
                ),
                Block::new(BlockKind::Text, intro_rt),
                Block::new(
                    BlockKind::Todo { done: true },
                    RichText::plain("完整支持 .xml 与 .md 双格式无损所见即所得编辑"),
                ),
                Block::new(
                    BlockKind::Todo { done: false },
                    RichText::plain("试着更换顶部精选封面，或在右侧检视器切换五种画布氛围"),
                ),
                Block::new(
                    BlockKind::Todo { done: false },
                    RichText::plain("打开「灵感画板」自由绘草图，或在「项目看板」体验多维数据库"),
                ),
                Block::new(
                    BlockKind::Heading { level: 2, seq_auto: false },
                    RichText::plain("本地离线架构一览"),
                ),
                Block::new(BlockKind::code("Mermaid"), RichText::plain(mermaid_src)),
                Block::new(
                    BlockKind::Heading { level: 2, seq_auto: false },
                    RichText::plain("核心能力矩阵"),
                ),
                Block::new(BlockKind::Table(table), RichText::default()),
                Block::new(BlockKind::Quote, RichText::default()).with_children(vec![Block::text(
                    "优秀的工具会在思考展开时隐入背景，只留下纸张、墨迹与清澈的秩序。",
                )]),
            ],
            props: None,
            comments: Vec::new(),
        };
        let serialized = docxml::serialize(&doc);
        return docxml::parse(&serialized).unwrap_or_else(|_| {
            doc.blocks.push(Block::text(""));
            doc
        });
    }
    showcase_xml_document()
}

pub fn showcase_xml_document() -> Document {
    let mut callout_rt = RichText::default();
    callout_rt.push("Welcome to your ", Marks::default());
    callout_rt.push(
        "local-first tactile studio",
        Marks {
            bold: true,
            ..Default::default()
        },
    );
    callout_rt.push(
        " on Android. Every document, whiteboard, and multi-view database lives right on your device in the exact same format as desktop Oh My Notes.",
        Marks::default(),
    );

    let mut intro_rt = RichText::default();
    intro_rt.push("Write freely with rich ", Marks::default());
    intro_rt.push(
        "bold",
        Marks {
            bold: true,
            ..Default::default()
        },
    );
    intro_rt.push(", ", Marks::default());
    intro_rt.push(
        "italic",
        Marks {
            italic: true,
            ..Default::default()
        },
    );
    intro_rt.push(", ", Marks::default());
    intro_rt.push(
        "underline",
        Marks {
            underline: true,
            ..Default::default()
        },
    );
    intro_rt.push(", ", Marks::default());
    intro_rt.push(
        "inline code",
        Marks {
            code: true,
            ..Default::default()
        },
    );
    intro_rt.push(", and ", Marks::default());
    intro_rt.push(
        "expressive",
        Marks {
            text_color: Some(ColorName("blue".to_string())),
            ..Default::default()
        },
    );
    intro_rt.push(" ", Marks::default());
    intro_rt.push(
        "highlights",
        Marks {
            bg_color: Some(ColorName("light-yellow".to_string())),
            ..Default::default()
        },
    );
    intro_rt.push(". Tap ", Marks::default());
    intro_rt.push(
        "+",
        Marks {
            bold: true,
            ..Default::default()
        },
    );
    intro_rt.push(" or type ", Marks::default());
    intro_rt.push(
        "/",
        Marks {
            code: true,
            ..Default::default()
        },
    );
    intro_rt.push(" anywhere to insert blocks effortlessly on touchscreens.", Marks::default());

    let cell = |txt: &str, bold: bool| TableCell {
        blocks: vec![Block::new(
            BlockKind::Text,
            if bold {
                let mut rt = RichText::default();
                rt.push(
                    txt,
                    Marks {
                        bold: true,
                        ..Default::default()
                    },
                );
                rt
            } else {
                RichText::plain(txt)
            },
        )],
        bg: None,
        valign: None,
        colspan: 1,
        rowspan: 1,
    };

    let mut table = Table {
        col_widths: vec![180., 140., 160.],
        header_rows: 1,
        header_col: false,
        caption: None,
        rows: vec![
            vec![
                cell("Surface", true),
                cell("Format", true),
                cell("Capability", true),
            ],
            vec![
                cell("Rich Document Studio", false),
                cell(".xml / .md", false),
                cell("Full WYSIWYG + Covers", false),
            ],
            vec![
                cell("Infinite Whiteboard", false),
                cell(".excalidraw", false),
                cell("Touch Canvas + SVG", false),
            ],
            vec![
                cell("Multi-View Database", false),
                cell(".sqlite", false),
                cell("Grid, Kanban & Cards", false),
            ],
        ],
        nowrap: Vec::new(),
    };
    table.repair();

    let mermaid_src = "flowchart LR\n    A[Touch Studio] --> B[Rust fdl_core]\n    B --> C[Rich XML & MD]\n    B --> D[Excalidraw Board]\n    B --> E[SQLite Database]";

    let mut doc = Document {
        title: RichText::plain("Oh My Notes Studio"),
        icon: Some("✦".to_string()),
        cover: Some(Cover {
            src: "preset:landscape-3".to_string(),
            x: 0.,
            y: 0.05,
        }),
        blocks: vec![
            Block::new(
                BlockKind::Callout {
                    emoji: "🌿".to_string(),
                    bg: Some(ColorName("light-green".to_string())),
                    border: Some(ColorName("green".to_string())),
                    text_color: None,
                    md: None,
                },
                RichText::default(),
            )
            .with_children(vec![Block::new(BlockKind::Text, callout_rt)]),
            Block::new(
                BlockKind::Heading {
                    level: 1,
                    seq_auto: false,
                },
                RichText::plain("Crafted for Deep Thinking"),
            ),
            Block::new(BlockKind::Text, intro_rt),
            Block::new(
                BlockKind::Todo { done: true },
                RichText::plain("Lossless WYSIWYG editing for both rich .xml and .md notes"),
            ),
            Block::new(
                BlockKind::Todo { done: false },
                RichText::plain("Try changing the Cover banner or switching to Meadow Horizon canvas"),
            ),
            Block::new(
                BlockKind::Todo { done: false },
                RichText::plain("Open Studio Canvas (Whiteboard) and Project Tracker (Database)"),
            ),
            Block::new(
                BlockKind::Heading {
                    level: 2,
                    seq_auto: false,
                },
                RichText::plain("Architecture at a Glance"),
            ),
            Block::new(BlockKind::code("Mermaid"), RichText::plain(mermaid_src)),
            Block::new(
                BlockKind::Heading {
                    level: 2,
                    seq_auto: false,
                },
                RichText::plain("Studio Capabilities"),
            ),
            Block::new(BlockKind::Table(table), RichText::default()),
            Block::new(BlockKind::Quote, RichText::default()).with_children(vec![Block::text(
                "Good tools disappear beneath your thoughts, leaving only paper, ink, and clarity.",
            )]),
        ],
        props: None,
        comments: Vec::new(),
    };
    let serialized = docxml::serialize(&doc);
    docxml::parse(&serialized).unwrap_or_else(|_| {
        doc.blocks.push(Block::text(""));
        doc
    })
}

pub fn starter_board_scene() -> Board {
    starter_board_scene_localized(false)
}

pub fn starter_board_scene_localized(chinese: bool) -> Board {
    let (left_label, right_label) = if chinese {
        ("捕捉灵感", "整理与交付")
    } else {
        ("Capture Ideas", "Structure & Ship")
    };
    let scene = format!(
        r##"{{
      "elements": [
        {{
          "id": "card-1",
          "type": "rectangle",
          "x": 80,
          "y": 90,
          "width": 220,
          "height": 110,
          "angle": 0,
          "strokeColor": "#1f2225",
          "backgroundColor": "#ecf1fa",
          "fillStyle": "solid",
          "strokeWidth": 2,
          "strokeStyle": "solid",
          "roughness": 1,
          "opacity": 100,
          "roundness": {{ "type": 3 }},
          "seed": 101,
          "version": 1,
          "versionNonce": 101,
          "isDeleted": false
        }},
        {{
          "id": "txt-1",
          "type": "text",
          "x": 124,
          "y": 130,
          "width": 150,
          "height": 28,
          "angle": 0,
          "strokeColor": "#1f2225",
          "backgroundColor": "transparent",
          "fillStyle": "solid",
          "strokeWidth": 1,
          "strokeStyle": "solid",
          "roughness": 0,
          "opacity": 100,
          "text": "{left_label}",
          "originalText": "{left_label}",
          "fontSize": 22,
          "fontFamily": 1,
          "textAlign": "left",
          "verticalAlign": "top",
          "seed": 102,
          "version": 1,
          "versionNonce": 102,
          "isDeleted": false
        }},
        {{
          "id": "arr-1",
          "type": "arrow",
          "x": 310,
          "y": 145,
          "width": 110,
          "height": 0,
          "angle": 0,
          "strokeColor": "#246b4f",
          "backgroundColor": "transparent",
          "fillStyle": "solid",
          "strokeWidth": 2,
          "strokeStyle": "solid",
          "roughness": 1,
          "opacity": 100,
          "points": [[0, 0], [110, 0]],
          "endArrowhead": "arrow",
          "seed": 103,
          "version": 1,
          "versionNonce": 103,
          "isDeleted": false
        }},
        {{
          "id": "card-2",
          "type": "rectangle",
          "x": 430,
          "y": 90,
          "width": 230,
          "height": 110,
          "angle": 0,
          "strokeColor": "#1f2225",
          "backgroundColor": "#ecf8f4",
          "fillStyle": "solid",
          "strokeWidth": 2,
          "strokeStyle": "solid",
          "roughness": 1,
          "opacity": 100,
          "roundness": {{ "type": 3 }},
          "seed": 104,
          "version": 1,
          "versionNonce": 104,
          "isDeleted": false
        }},
        {{
          "id": "txt-2",
          "type": "text",
          "x": 472,
          "y": 130,
          "width": 170,
          "height": 28,
          "angle": 0,
          "strokeColor": "#1f2225",
          "backgroundColor": "transparent",
          "fillStyle": "solid",
          "strokeWidth": 1,
          "strokeStyle": "solid",
          "roughness": 0,
          "opacity": 100,
          "text": "{right_label}",
          "originalText": "{right_label}",
          "fontSize": 22,
          "fontFamily": 1,
          "textAlign": "left",
          "verticalAlign": "top",
          "seed": 105,
          "version": 1,
          "versionNonce": 105,
          "isDeleted": false
        }}
      ],
      "appState": {{ "viewBackgroundColor": "#faf9f5" }},
      "files": {{}}
    }}"##
    );
    Board::from_scene(&scene, fdl_core::whiteboard::DEFAULT_HEIGHT).unwrap_or_default()
}
