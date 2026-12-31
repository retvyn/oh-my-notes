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
            return Some(if clean.starts_with("studio-") {
                format!("/canvases/{clean}.webp")
            } else {
                format!("/covers/{clean}.jpg")
            });
        }
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    if lower.starts_with("data:image/png;")
        || lower.starts_with("data:image/jpeg;")
        || lower.starts_with("data:image/jpg;")
        || lower.starts_with("data:image/webp;")
        || lower.starts_with("data:image/gif;")
    {
        return Some(trimmed.to_string());
    }
    if lower.starts_with("data:") {
        return None;
    }
    if (trimmed.starts_with("/covers/")
        || trimmed.starts_with("/canvases/")
        || trimmed.starts_with("/library/"))
        && !trimmed.contains("..")
        && !trimmed.contains('\\')
    {
        return Some(trimmed.to_string());
    }
    let resolved = image_path_in(top_dir, trimmed)?;
    if !resolved.is_file() {
        return None;
    }
    let canon_top = std::fs::canonicalize(top_dir).ok()?;
    let canon_target = std::fs::canonicalize(&resolved).ok()?;
    if !canon_target.starts_with(&canon_top) {
        return None;
    }
    let rel = canon_target.strip_prefix(&canon_top).ok()?;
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
    let mut buf = [0u8; 4096];
    let n = f.read(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]);
    let title_start = head.find("<title")?;
    let after_title = &head[title_start..];
    let tag_end = after_title.find('>')?;
    let title_tag = &after_title[..tag_end];
    let idx = title_tag.find("cover=\"")?;
    let rest = &title_tag[idx + 7..];
    let end = rest.find('"')?;
    let raw = rest[..end].replace("&amp;", "&").replace("&quot;", "\"");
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

fn parse_raw_inline(raw_xml: Option<&str>) -> Option<Inline> {
    let raw = raw_xml?.trim();
    if raw.is_empty() {
        return None;
    }
    docxml::parse_inline(raw)
        .runs
        .into_iter()
        .find_map(|r| r.marks.inline)
}

fn inline_to_dto(inline: &Inline) -> RichInlineDto {
    match &inline.kind {
        InlineKind::Equation(src) => RichInlineDto {
            kind: "equation".to_string(),
            text: Some(src.clone()),
            raw_xml: Some(inline.xml.clone()),
            ..Default::default()
        },
        InlineKind::DocLink(l) => RichInlineDto {
            kind: "docLink".to_string(),
            text: Some(l.title.clone()),
            target_id: Some(l.id.clone()),
            raw_xml: Some(inline.xml.clone()),
            ..Default::default()
        },
        InlineKind::Reminder(r) => RichInlineDto {
            kind: "reminder".to_string(),
            text: Some(r.label(" ")),
            expire: Some(r.expire),
            notify: Some(r.notify),
            should_notify: Some(r.should_notify),
            whole_day: Some(r.whole_day),
            raw_xml: Some(inline.xml.clone()),
            ..Default::default()
        },
        InlineKind::Button(b) => RichInlineDto {
            kind: "button".to_string(),
            text: Some(b.text.clone()),
            href: Some(b.src.clone()),
            color: Some(b.color.clone()),
            raw_xml: Some(inline.xml.clone()),
            ..Default::default()
        },
        InlineKind::File(f) => RichInlineDto {
            kind: "file".to_string(),
            text: Some(f.name.clone()),
            href: Some(f.src.clone()),
            raw_xml: Some(inline.xml.clone()),
            ..Default::default()
        },
        InlineKind::Footnote(id) => RichInlineDto {
            kind: "footnote".to_string(),
            text: Some(id.clone()),
            target_id: Some(id.clone()),
            raw_xml: Some(inline.xml.clone()),
            ..Default::default()
        },
        InlineKind::Other { tag } => RichInlineDto {
            kind: tag.clone(),
            raw_xml: Some(inline.xml.clone()),
            ..Default::default()
        },
    }
}

fn dto_to_inline(dto: &RichInlineDto) -> Inline {
    match dto.kind.as_str() {
        "equation" => {
            let eq = match &dto.text {
                Some(s) => s.clone(),
                None => match parse_raw_inline(dto.raw_xml.as_deref()) {
                    Some(inline) if matches!(inline.kind, InlineKind::Equation(_)) => {
                        return inline;
                    }
                    _ => String::new(),
                },
            };
            docxml::to_inline(InlineKind::Equation(eq))
        }
        "docLink" => {
            let id = dto.target_id.clone().unwrap_or_default();
            let title = dto.text.clone().unwrap_or_default();
            if let Some(parsed) = parse_raw_inline(dto.raw_xml.as_deref())
                && let InlineKind::DocLink(ref l) = parsed.kind
                && l.id == id
                && l.title == title
            {
                return parsed;
            }
            docxml::to_inline(InlineKind::DocLink(InlineDocLink { id, title }))
        }
        "reminder" => {
            if let Some(expire) = dto.expire {
                return docxml::to_inline(InlineKind::Reminder(InlineReminder {
                    expire,
                    notify: dto.notify.unwrap_or(expire),
                    should_notify: dto.should_notify.unwrap_or(true),
                    whole_day: dto.whole_day.unwrap_or(false),
                }));
            }
            if let Some(parsed) = parse_raw_inline(dto.raw_xml.as_deref())
                && matches!(parsed.kind, InlineKind::Reminder(_))
            {
                return parsed;
            }
            docxml::to_inline(InlineKind::Reminder(InlineReminder {
                expire: 0,
                notify: 0,
                should_notify: false,
                whole_day: true,
            }))
        }
        "button" => {
            let action = parse_raw_inline(dto.raw_xml.as_deref())
                .and_then(|i| match i.kind {
                    InlineKind::Button(b) => Some(b.action),
                    _ => None,
                })
                .unwrap_or(ButtonAction::OpenLink);
            docxml::to_inline(InlineKind::Button(InlineButton {
                text: dto.text.clone().unwrap_or_else(|| "Button".to_string()),
                action,
                src: dto.href.clone().unwrap_or_default(),
                color: dto
                    .color
                    .clone()
                    .unwrap_or_else(|| fdl_core::model::BUTTON_DEFAULT_COLOR.to_string()),
            }))
        }
        "file" => {
            let src = dto.href.clone().unwrap_or_default();
            let name = dto.text.clone().unwrap_or_default();
            if let Some(parsed) = parse_raw_inline(dto.raw_xml.as_deref())
                && let InlineKind::File(ref f) = parsed.kind
                && f.src == src
                && f.name == name
            {
                return parsed;
            }
            docxml::to_inline(InlineKind::File(FileBlock {
                src_kind: "src".to_string(),
                src,
                name,
                view: FileView::Card,
            }))
        }
        "footnote" => {
            let id = dto
                .target_id
                .clone()
                .or_else(|| dto.text.clone())
                .unwrap_or_default();
            docxml::to_inline(InlineKind::Footnote(id))
        }
        other => {
            if let Some(raw) = dto.raw_xml.as_deref().filter(|s| !s.is_empty()) {
                Inline {
                    kind: InlineKind::Other {
                        tag: other.to_string(),
                    },
                    xml: raw.to_string(),
                }
            } else {
                docxml::to_inline(InlineKind::Other {
                    tag: other.to_string(),
                })
            }
        }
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
            comments: m.comments.clone(),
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
            comments: run.marks.comments.clone(),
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
        comments: b.comments.clone(),
        ..Default::default()
    };

    match &b.kind {
        BlockKind::Text => {
            dto.kind = "text".to_string();
        }
        BlockKind::Heading { level, seq_auto } => {
            dto.kind = "heading".to_string();
            dto.level = Some(*level);
            dto.seq_auto = (*seq_auto).then_some(true);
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
            level: dto.level.unwrap_or(1).clamp(1, 9),
            seq_auto: dto.seq_auto.unwrap_or(false),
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
    block.comments = dto.comments.clone();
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

fn flatten_existing_blocks<'a>(blocks: &'a [Block], out: &mut Vec<&'a Block>) {
    for b in blocks {
        out.push(b);
        flatten_existing_blocks(&b.children, out);
        if let BlockKind::Table(t) = &b.kind {
            for row in &t.rows {
                for cell in row {
                    flatten_existing_blocks(&cell.blocks, out);
                }
            }
        }
    }
}

fn preserve_desktop_block_fields(
    blocks: &mut [Block],
    existing: &[&Block],
    used: &mut [bool],
) {
    for b in blocks {
        match &mut b.kind {
            BlockKind::DataTable(tr) => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i]
                        && matches!(&e.kind, BlockKind::DataTable(et) if et.src == tr.src)
                }) {
                    used[i] = true;
                    if let BlockKind::DataTable(et) = &orig.kind {
                        tr.doc_id = et.doc_id.clone();
                        tr.table = et.table.clone();
                        tr.view = et.view.clone();
                        tr.height = et.height;
                        tr.width = et.width;
                    }
                }
            }
            BlockKind::File(fb) => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i] && matches!(&e.kind, BlockKind::File(ef) if ef.src == fb.src)
                }) {
                    used[i] = true;
                    if let BlockKind::File(ef) = &orig.kind {
                        fb.view = ef.view;
                    }
                }
            }
            BlockKind::Countdown(cd) => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i]
                        && matches!(
                            &e.kind,
                            BlockKind::Countdown(ec)
                                if ec.date == cd.date && ec.start == cd.start
                        )
                }).or_else(|| {
                    existing.iter().enumerate().find(|(i, e)| {
                        !used[*i] && matches!(&e.kind, BlockKind::Countdown(_))
                    })
                }) {
                    used[i] = true;
                    if let BlockKind::Countdown(ec) = &orig.kind {
                        cd.notify = ec.notify;
                        cd.dhms = ec.dhms;
                        cd.time = ec.time.clone();
                    }
                }
            }
            BlockKind::Image {
                src, crop, share, ..
            } => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i] && matches!(&e.kind, BlockKind::Image { src: es, .. } if es == src)
                }) {
                    used[i] = true;
                    if let BlockKind::Image {
                        crop: ec,
                        share: es,
                        ..
                    } = &orig.kind
                    {
                        *crop = *ec;
                        *share = *es;
                    }
                }
            }
            BlockKind::Code {
                lang,
                show_code,
                raw,
                ..
            } => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i]
                        && matches!(&e.kind, BlockKind::Code { lang: el, .. } if el == lang && e.text.text == b.text.text)
                }).or_else(|| {
                    existing.iter().enumerate().find(|(i, e)| {
                        !used[*i] && matches!(&e.kind, BlockKind::Code { lang: el, .. } if el == lang)
                    })
                }) {
                    used[i] = true;
                    if let BlockKind::Code {
                        show_code: es,
                        raw: er,
                        ..
                    } = &orig.kind
                    {
                        *show_code = *es;
                        *raw = *er;
                    }
                }
            }
            BlockKind::Callout { emoji, md, .. } => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i] && matches!(&e.kind, BlockKind::Callout { emoji: ee, .. } if ee == emoji)
                }).or_else(|| {
                    existing.iter().enumerate().find(|(i, e)| {
                        !used[*i] && matches!(&e.kind, BlockKind::Callout { .. })
                    })
                }) {
                    used[i] = true;
                    if let BlockKind::Callout { md: emd, .. } = &orig.kind {
                        *md = emd.clone();
                    }
                }
            }
            BlockKind::Table(t) => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i] && matches!(&e.kind, BlockKind::Table(_))
                }) {
                    used[i] = true;
                    if let BlockKind::Table(et) = &orig.kind {
                        if t.nowrap.is_empty() && !et.nowrap.is_empty() {
                            t.nowrap = et.nowrap.clone();
                            t.nowrap.resize(t.col_widths.len(), false);
                        }
                        for (r_idx, row) in t.rows.iter_mut().enumerate() {
                            for (c_idx, cell) in row.iter_mut().enumerate() {
                                if cell.valign.is_none()
                                    && let Some(orig_cell) =
                                        et.rows.get(r_idx).and_then(|er| er.get(c_idx))
                                {
                                    cell.valign = orig_cell.valign.clone();
                                }
                            }
                        }
                    }
                }
                for row in &mut t.rows {
                    for cell in row {
                        preserve_desktop_block_fields(&mut cell.blocks, existing, used);
                    }
                }
            }
            BlockKind::Board(bd) => {
                if let Some((i, orig)) = existing.iter().enumerate().find(|(i, e)| {
                    !used[*i] && matches!(&e.kind, BlockKind::Board(_))
                }) {
                    used[i] = true;
                    if bd.elements.is_empty()
                        && let BlockKind::Board(obd) = &orig.kind
                        && !obd.elements.is_empty()
                    {
                        *bd = Arc::clone(obd);
                    }
                }
            }
            _ => {}
        }
        if !b.children.is_empty() {
            preserve_desktop_block_fields(&mut b.children, existing, used);
        }
    }
}

pub fn apply_rich_input(existing: &Document, input: &SaveRichDocumentInput) -> Document {
    let mut updated = existing.clone();
    let incoming_title = input.title.trim();
    if existing.title.text.trim() == incoming_title {
        updated.title = existing.title.clone();
    } else {
        updated.title = RichText::plain(incoming_title);
    }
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
    let mut existing_flat = Vec::new();
    flatten_existing_blocks(&existing.blocks, &mut existing_flat);
    let mut used = vec![false; existing_flat.len()];
    let mut blocks: Vec<Block> = input.blocks.iter().map(dto_to_block).collect();
    preserve_desktop_block_fields(&mut blocks, &existing_flat, &mut used);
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

struct ShowcaseCopy {
    title: &'static str,
    callout_pre: &'static str,
    callout_bold: &'static str,
    callout_post: &'static str,
    h1: &'static str,
    intro: [&'static str; 15],
    todos: [(bool, &'static str); 3],
    h2_arch: &'static str,
    mermaid: &'static str,
    h2_caps: &'static str,
    col_widths: [f32; 3],
    table_rows: [[&'static str; 3]; 4],
    quote: &'static str,
}

const SHOWCASE_ZH: ShowcaseCopy = ShowcaseCopy {
    title: "Oh My Notes 灵感工作室",
    callout_pre: "欢迎来到你的 ",
    callout_bold: "本地优先 · 灵感工作室",
    callout_post: "。所有富文本文档、无限画板与多视图数据库均以与桌面端 Oh My Notes 完全一致的开放格式安全保存在本机。",
    h1: "为深度思考而打造的移动纸墨",
    intro: [
        "随心排版：",
        "粗体",
        "、",
        "斜体",
        "、",
        "下划线",
        "、",
        "行内代码",
        "，以及 ",
        "彩色墨水",
        " 与 ",
        "荧光高亮",
        "。轻触 ",
        " 或输入 ",
        " 即可在触屏上流畅插入任意内容块。",
    ],
    todos: [
        (true, "完整支持 .xml 与 .md 双格式无损所见即所得编辑"),
        (false, "试着更换顶部精选封面，或在右侧检视器切换五种画布氛围"),
        (false, "打开「灵感画板」自由绘草图，或在「项目看板」体验多维数据库"),
    ],
    h2_arch: "本地离线架构一览",
    mermaid: "flowchart LR\n    A[触控工作室] --> B[Rust fdl_core]\n    B --> C[富文本 XML / MD]\n    B --> D[矢量画板]\n    B --> E[SQLite 数据库]",
    h2_caps: "核心能力矩阵",
    col_widths: [170., 130., 180.],
    table_rows: [
        ["工作区", "文件格式", "移动端能力"],
        ["富文本工作室", ".xml / .md", "无损所见即所得 · 封面与大纲"],
        ["无限画板", ".excalidraw", "触控矢量绘制 · 自由缩放"],
        ["多维数据库", ".sqlite", "表格 · 看板 · 卡片视图"],
    ],
    quote: "优秀的工具会在思考展开时隐入背景，只留下纸张、墨迹与清澈的秩序。",
};

const SHOWCASE_EN: ShowcaseCopy = ShowcaseCopy {
    title: "Oh My Notes Studio",
    callout_pre: "Welcome to your ",
    callout_bold: "local-first tactile studio",
    callout_post: " on Android. Every document, whiteboard, and multi-view database lives right on your device in the exact same format as desktop Oh My Notes.",
    h1: "Crafted for Deep Thinking",
    intro: [
        "Write freely with rich ",
        "bold",
        ", ",
        "italic",
        ", ",
        "underline",
        ", ",
        "inline code",
        ", and ",
        "expressive",
        " ",
        "highlights",
        ". Tap ",
        " or type ",
        " anywhere to insert blocks effortlessly on touchscreens.",
    ],
    todos: [
        (true, "Lossless WYSIWYG editing for both rich .xml and .md notes"),
        (false, "Try changing the Cover banner or switching to Meadow Horizon canvas"),
        (false, "Open Studio Canvas (Whiteboard) and Project Tracker (Database)"),
    ],
    h2_arch: "Architecture at a Glance",
    mermaid: "flowchart LR\n    A[Touch Studio] --> B[Rust fdl_core]\n    B --> C[Rich XML & MD]\n    B --> D[Excalidraw Board]\n    B --> E[SQLite Database]",
    h2_caps: "Studio Capabilities",
    col_widths: [180., 140., 160.],
    table_rows: [
        ["Surface", "Format", "Capability"],
        ["Rich Document Studio", ".xml / .md", "Full WYSIWYG + Covers"],
        ["Infinite Whiteboard", ".excalidraw", "Touch Canvas + SVG"],
        ["Multi-View Database", ".sqlite", "Grid, Kanban & Cards"],
    ],
    quote: "Good tools disappear beneath your thoughts, leaving only paper, ink, and clarity.",
};

pub fn showcase_xml_document_localized(chinese: bool) -> Document {
    let c = if chinese { &SHOWCASE_ZH } else { &SHOWCASE_EN };
    let bold_marks = Marks {
        bold: true,
        ..Default::default()
    };
    let mut callout_rt = RichText::default();
    callout_rt.push(c.callout_pre, Marks::default());
    callout_rt.push(c.callout_bold, bold_marks.clone());
    callout_rt.push(c.callout_post, Marks::default());

    let mut intro_rt = RichText::default();
    intro_rt.push(c.intro[0], Marks::default());
    intro_rt.push(c.intro[1], bold_marks.clone());
    intro_rt.push(c.intro[2], Marks::default());
    intro_rt.push(c.intro[3], Marks { italic: true, ..Default::default() });
    intro_rt.push(c.intro[4], Marks::default());
    intro_rt.push(c.intro[5], Marks { underline: true, ..Default::default() });
    intro_rt.push(c.intro[6], Marks::default());
    intro_rt.push(c.intro[7], Marks { code: true, ..Default::default() });
    intro_rt.push(c.intro[8], Marks::default());
    intro_rt.push(
        c.intro[9],
        Marks {
            text_color: Some(ColorName("blue".to_string())),
            ..Default::default()
        },
    );
    intro_rt.push(c.intro[10], Marks::default());
    intro_rt.push(
        c.intro[11],
        Marks {
            bg_color: Some(ColorName("light-yellow".to_string())),
            ..Default::default()
        },
    );
    intro_rt.push(c.intro[12], Marks::default());
    intro_rt.push("+", bold_marks);
    intro_rt.push(c.intro[13], Marks::default());
    intro_rt.push("/", Marks { code: true, ..Default::default() });
    intro_rt.push(c.intro[14], Marks::default());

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

    let rows = c
        .table_rows
        .iter()
        .enumerate()
        .map(|(row_idx, cols)| {
            cols.iter()
                .map(|txt| cell(txt, row_idx == 0))
                .collect::<Vec<_>>()
        })
        .collect();

    let mut table = Table {
        col_widths: c.col_widths.to_vec(),
        header_rows: 1,
        header_col: false,
        caption: None,
        rows,
        nowrap: Vec::new(),
    };
    table.repair();

    let mut blocks = vec![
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
            RichText::plain(c.h1),
        ),
        Block::new(BlockKind::Text, intro_rt),
    ];
    for (done, label) in c.todos {
        blocks.push(Block::new(BlockKind::Todo { done }, RichText::plain(label)));
    }
    blocks.extend([
        Block::new(
            BlockKind::Heading { level: 2, seq_auto: false },
            RichText::plain(c.h2_arch),
        ),
        Block::new(BlockKind::code("Mermaid"), RichText::plain(c.mermaid)),
        Block::new(
            BlockKind::Heading { level: 2, seq_auto: false },
            RichText::plain(c.h2_caps),
        ),
        Block::new(BlockKind::Table(table), RichText::default()),
        Block::new(BlockKind::Quote, RichText::default())
            .with_children(vec![Block::text(c.quote)]),
    ]);

    let mut doc = Document {
        title: RichText::plain(c.title),
        icon: Some("✦".to_string()),
        cover: Some(Cover {
            src: "preset:landscape-3".to_string(),
            x: 0.,
            y: 0.05,
        }),
        blocks,
        props: None,
        comments: Vec::new(),
    };
    let serialized = docxml::serialize(&doc);
    docxml::parse(&serialized).unwrap_or_else(|_| {
        doc.blocks.push(Block::text(""));
        doc
    })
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
