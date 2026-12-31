use crate::model::*;
use anyhow::{Result, anyhow};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::borrow::Cow;
use std::fmt::Write as _;

#[derive(Clone, Debug)]
enum Node<'a> {
    El(Element<'a>),
    Text(Cow<'a, str>),
}

#[derive(Clone, Debug)]
struct Element<'a> {
    start: BytesStart<'a>,
    children: Vec<Node<'a>>,
}

impl<'a> Element<'a> {
    #[inline]
    fn name(&self) -> &str {
        std::str::from_utf8(self.start.name().into_inner()).unwrap_or("")
    }

    #[inline]
    fn has_attrs(&self) -> bool {
        self.start.len() > self.start.name().as_ref().len()
    }

    fn attr(&self, k: &str) -> Option<Cow<'_, str>> {
        if !self.has_attrs() {
            return None;
        }
        let kb = k.as_bytes();
        for a in self.start.attributes().flatten() {
            if a.key.as_ref() == kb {
                return a.unescape_value().ok();
            }
        }
        None
    }
}

fn validate_attrs(e: &BytesStart<'_>) -> Result<()> {
    if e.len() > e.name().as_ref().len() {
        for a in e.attributes() {
            let a = a?;
            let _ = a.unescape_value()?;
        }
    }
    Ok(())
}

const MAX_XML_DEPTH: usize = 128;
const MAX_TABLE_SPAN: usize = 256;
const MAX_TABLE_COLS: usize = 512;

fn parse_dom<'a>(xml: &'a str) -> Result<Vec<Node<'a>>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Element<'a>> = Vec::with_capacity(16);
    stack.push(Element { start: BytesStart::new("#root"), children: Vec::with_capacity((xml.len() / 128).min(8192)) });
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                if stack.len() > MAX_XML_DEPTH {
                    return Err(anyhow!("xml nesting depth exceeds limit ({MAX_XML_DEPTH})"));
                }
                validate_attrs(&e)?;
                stack.push(Element { start: e, children: Vec::new() });
            }
            Event::Empty(e) => {
                validate_attrs(&e)?;
                let el = Element { start: e, children: Vec::new() };
                stack.last_mut().unwrap().children.push(Node::El(el));
            }
            Event::End(_) => {
                if stack.len() <= 1 {
                    return Err(anyhow!("unbalanced xml"));
                }
                let el = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(Node::El(el));
            }
            Event::Text(t) => {
                let skip_ws = stack.len() == 1
                    || (stack.len() == 2 && matches!(stack[1].name(), "document" | "doc" | "fragment"));
                let s = match t.into_inner() {
                    Cow::Borrowed(b) => {
                        if skip_ws && b.iter().all(u8::is_ascii_whitespace) {
                            continue;
                        }
                        let raw = std::str::from_utf8(b)?;
                        if b.contains(&b'&') {
                            quick_xml::escape::unescape(raw)?
                        } else {
                            Cow::Borrowed(raw)
                        }
                    }
                    Cow::Owned(b) => {
                        if skip_ws && b.iter().all(u8::is_ascii_whitespace) {
                            continue;
                        }
                        let raw = String::from_utf8(b)?;
                        if raw.as_bytes().contains(&b'&') {
                            Cow::Owned(quick_xml::escape::unescape(&raw)?.into_owned())
                        } else {
                            Cow::Owned(raw)
                        }
                    }
                };
                stack.last_mut().unwrap().children.push(Node::Text(s));
            }
            Event::CData(t) => {
                let s = match t.into_inner() {
                    Cow::Borrowed(b) => match std::str::from_utf8(b) {
                        Ok(s) => Cow::Borrowed(s),
                        Err(_) => Cow::Owned(String::from_utf8_lossy(b).into_owned()),
                    },
                    Cow::Owned(b) => match String::from_utf8(b) {
                        Ok(s) => Cow::Owned(s),
                        Err(e) => Cow::Owned(String::from_utf8_lossy(e.as_bytes()).into_owned()),
                    },
                };
                stack.last_mut().unwrap().children.push(Node::Text(s));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(anyhow!("unclosed element <{}>", stack.last().unwrap().name()));
    }
    Ok(stack.pop().unwrap().children)
}

pub fn parse(xml: &str) -> Result<Document> {
    let mut top = parse_dom(xml)?;
    loop {
        let mut el_idx = None;
        let mut el_count = 0usize;
        let mut has_text = false;
        for (i, n) in top.iter().enumerate() {
            match n {
                Node::El(_) => {
                    el_count += 1;
                    el_idx = Some(i);
                }
                Node::Text(t) if !t.trim().is_empty() => {
                    has_text = true;
                    break;
                }
                _ => {}
            }
        }
        if !has_text
            && el_count == 1
            && let Some(idx) = el_idx
            && let Node::El(e) = &top[idx]
            && matches!(e.name(), "document" | "doc" | "fragment")
        {
            let Node::El(e) = top.swap_remove(idx) else { unreachable!() };
            top = e.children;
        } else {
            break;
        }
    }
    let mut doc = Document { blocks: Vec::with_capacity(top.len()), ..Default::default() };
    for n in &top {
        if let Node::El(e) = n
            && e.name() == "title"
        {
            doc.title = inline_text(&e.children);
            doc.icon = e.attr("icon").filter(|v| !v.is_empty()).map(Cow::into_owned);
            doc.cover = e.attr("cover").filter(|v| !v.is_empty()).map(|src| Cover {
                src: src.into_owned(),
                x: e.attr("cover-x").and_then(|v| v.parse().ok()).unwrap_or(0.),
                y: e.attr("cover-y").and_then(|v| v.parse().ok()).unwrap_or(0.),
            });
            continue;
        }
        if let Node::El(e) = n && e.name() == "properties" {
            doc.props = Some(props_yaml(e));
            continue;
        }
        if let Node::El(e) = n && e.name() == "comments" {
            doc.comments.extend(comments_of(e));
            continue;
        }
        parse_block_node(n, &mut doc.blocks);
    }
    if doc.blocks.is_empty() {
        doc.blocks.push(Block::text(""));
    }
    if xml.contains("comment-ids") {
        let known: std::collections::HashSet<String> = doc.comments.iter().map(|t| t.id.clone()).collect();
        let a = crate::comments::anchored(&doc);
        if a.iter().any(|id| !known.contains(id)) { crate::comments::strip(&mut doc, |id| !known.contains(id)); }
    }
    Ok(doc)
}

fn comments_of(e: &Element<'_>) -> Vec<crate::comments::Thread> {
    use crate::comments::{Reply, Solved, Thread, parse_iso, valid_id};
    let mut out: Vec<Thread> = vec![];
    for c in e.children.iter().filter_map(|n| if let Node::El(c) = n && c.name() == "comment" { Some(c) } else { None }) {
        let Some(id) = c.attr("id").filter(|id| valid_id(id) && !out.iter().any(|t| t.id == *id)) else { continue };
        let mut replies: Vec<Reply> = c.children.iter().filter_map(|n| if let Node::El(r) = n && r.name() == "reply" { Some(r) } else { None }).map(|r| Reply {
            id: r.attr("id").filter(|i| valid_id(i)).map_or_else(|| crate::comments::new_id('r'), Cow::into_owned),
            author: r.attr("author").map(Cow::into_owned).unwrap_or_default(),
            at: r.attr("at").and_then(|v| parse_iso(&v)).unwrap_or(0),
            edited: r.attr("edited").and_then(|v| parse_iso(&v)),
            text: inline_text(&r.children),
            reactions: vec![],
        }).collect();
        for x in c.children.iter().filter_map(|n| if let Node::El(x) = n && x.name() == "reaction" { Some(x) } else { None }) {
            let (Some(rid), Some(em), Some(by)) = (x.attr("reply"), x.attr("emoji").filter(|e| crate::comments::valid_reaction(e)), x.attr("by")) else { continue };
            if let Some(r) = replies.iter_mut().find(|r| r.id == *rid) && !r.reactions.iter().any(|(a, b)| a == em.as_ref() && b == by.as_ref()) {
                r.reactions.push((em.into_owned(), by.into_owned()));
            }
        }
        if replies.is_empty() { continue }
        out.push(Thread {
            id: id.into_owned(),
            quote: c.attr("quote").map(Cow::into_owned).unwrap_or_default(),
            whole: c.attr("whole").as_deref() == Some("true"),
            solved: c.attr("solved-at").and_then(|v| parse_iso(&v)).map(|at| Solved { by: c.attr("solved-by").map(Cow::into_owned).unwrap_or_default(), at }),
            replies,
        });
    }
    out
}

fn write_comments(threads: &[crate::comments::Thread], s: &mut String) {
    use crate::comments::iso;
    if threads.is_empty() { return }
    s.push_str("<comments>\n");
    for t in threads {
        s.push_str("  <comment id=\"");
        write_esc_attr(s, &t.id, false);
        s.push('"');
        if !t.quote.is_empty() {
            s.push_str(" quote=\"");
            write_esc_quote_attr(s, &t.quote);
            s.push('"');
        }
        if t.whole { s.push_str(" whole=\"true\""); }
        if let Some(sv) = &t.solved {
            s.push_str(" solved-by=\"");
            write_esc_attr(s, &sv.by, false);
            s.push_str("\" solved-at=\"");
            s.push_str(&iso(sv.at));
            s.push('"');
        }
        s.push_str(">\n");
        for r in &t.replies {
            s.push_str("    <reply id=\"");
            write_esc_attr(s, &r.id, false);
            s.push_str("\" author=\"");
            write_esc_attr(s, &r.author, false);
            s.push_str("\" at=\"");
            s.push_str(&iso(r.at));
            s.push('"');
            if let Some(e) = r.edited {
                s.push_str(" edited=\"");
                s.push_str(&iso(e));
                s.push('"');
            }
            s.push('>');
            write_inline(&r.text, s, false);
            s.push_str("</reply>\n");
        }
        for r in &t.replies {
            for (e, by) in &r.reactions {
                s.push_str("    <reaction reply=\"");
                write_esc_attr(s, &r.id, false);
                s.push_str("\" emoji=\"");
                write_esc_attr(s, e, false);
                s.push_str("\" by=\"");
                write_esc_attr(s, by, false);
                s.push_str("\"/>\n");
            }
        }
        s.push_str("  </comment>\n");
    }
    s.push_str("</comments>\n");
}

fn write_esc_quote_attr(out: &mut String, s: &str) {
    let bytes = s.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let rep = match b {
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'&' => "&amp;",
            b'"' => "&quot;",
            b'\n' => "&#10;",
            b'\r' => "&#13;",
            b'\t' => "&#9;",
            _ => continue,
        };
        if i > last { out.push_str(&s[last..i]); }
        out.push_str(rep);
        last = i + 1;
    }
    if last < bytes.len() { out.push_str(&s[last..]); }
}

pub fn inline_xml(t: &RichText) -> String {
    let mut s = String::with_capacity(t.text.len() + 16);
    write_inline(t, &mut s, IN_CELL.get());
    s
}

pub fn parse_inline(xml: &str) -> RichText {
    let wrapped = format!("<x>{xml}</x>");
    match parse_dom(&wrapped) {
        Ok(nodes) => match nodes.first() { Some(Node::El(e)) => inline_text(&e.children), _ => RichText::plain(xml) },
        Err(_) => RichText::plain(xml),
    }
}

fn ids_attr(e: &Element<'_>) -> Vec<String> {
    let Some(raw) = e.attr("comment-ids") else { return vec![] };
    let mut v: Vec<String> = raw.split_whitespace().filter(|i| crate::comments::valid_id(i)).map(str::to_string).collect();
    v.sort();
    v.dedup();
    v
}

fn write_cm_attr(s: &mut String, b: &Block, in_cell: bool) {
    if b.comments.is_empty() || matches!(b.kind, BlockKind::Raw { .. }) { return; }
    s.push_str(" comment-ids=\"");
    for (i, id) in b.comments.iter().enumerate() {
        if i > 0 { s.push(' '); }
        write_esc_attr(s, id, in_cell);
    }
    s.push('"');
}

fn props_yaml(e: &Element<'_>) -> String {
    use crate::props::Value;
    let text = |n: &[Node<'_>]| {
        let mut out = String::new();
        for c in n {
            if let Node::Text(t) = c { out.push_str(t); }
        }
        out
    };
    let mut yaml = String::new();
    for p in e.children.iter().filter_map(|n| match n { Node::El(p) if p.name() == "property" => Some(p), _ => None }) {
        let key = p.attr("name");
        let Some(key) = key.as_deref().filter(|k| !k.is_empty()) else { continue };
        let t = text(&p.children);
        let ty = p.attr("type");
        let value = match ty.as_deref().unwrap_or("text") {
            "list" => Value::List(p.children.iter().filter_map(|n| match n { Node::El(i) if i.name() == "item" => Some(text(&i.children)), _ => None }).collect()),
            "number" => Value::Number(t),
            "checkbox" => Value::Checkbox(t.trim() == "true"),
            "date" => Value::Date(t),
            "datetime" => Value::DateTime(t),
            "yaml" => { yaml.push_str(t.trim_end_matches('\n')); yaml.push('\n'); continue }
            _ => Value::Text(t),
        };
        yaml = crate::props::set(&yaml, key, &value);
    }
    yaml
}

fn write_props(yaml: &str, s: &mut String) {
    use crate::props::Value;
    let props = crate::props::parse(yaml);
    if props.is_empty() { return }
    s.push_str("<properties>\n");
    for p in &props {
        indent(s, 1, false);
        s.push_str("<property name=\"");
        write_esc_attr(s, &p.key, false);
        s.push('"');
        match &p.value {
            Value::Text(t) => {
                s.push('>');
                write_esc(s, t, false);
            }
            Value::List(v) => {
                s.push_str(" type=\"list\">");
                for item in v {
                    s.push_str("<item>");
                    write_esc(s, item, false);
                    s.push_str("</item>");
                }
            }
            Value::Number(t) => {
                s.push_str(" type=\"number\">");
                write_esc(s, t, false);
            }
            Value::Checkbox(b) => {
                s.push_str(" type=\"checkbox\">");
                s.push_str(if *b { "true" } else { "false" });
            }
            Value::Date(t) => {
                s.push_str(" type=\"date\">");
                write_esc(s, t, false);
            }
            Value::DateTime(t) => {
                s.push_str(" type=\"datetime\">");
                write_esc(s, t, false);
            }
            Value::Raw(t) => {
                s.push_str(" type=\"yaml\">");
                write_esc(s, t, true);
            }
        }
        s.push_str("</property>\n");
    }
    s.push_str("</properties>\n");
}

pub(crate) fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "h7" | "h8" | "h9" | "ul" | "ol" | "li"
            | "checkbox" | "blockquote" | "hr" | "pre" | "img" | "image-row" | "table" | "grid" | "column"
            | "callout" | "whiteboard" | "source" | "figure" | "sheet" | "task" | "chat_card"
            | "bookmark" | "html5-block" | "okr" | "sub-page-list" | "countdown" | "datatable"
    )
}

fn is_inline_object(name: &str) -> bool {
    name == "button"
}

fn parse_align(e: &Element<'_>) -> Align {
    match e.attr("align").as_deref() {
        Some("center") => Align::Center,
        Some("right") => Align::Right,
        Some("justify") => Align::Justify,
        _ => Align::Left,
    }
}

fn parse_block_node(n: &Node<'_>, out: &mut Vec<Block>) {
    match n {
        Node::Text(t) => {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                out.push(Block::text(trimmed));
            }
        }
        Node::El(e) => parse_block(e, out),
    }
}

fn parse_blocks(children: &[Node<'_>]) -> Vec<Block> {
    let mut out = vec![];
    let mut pending_start: Option<usize> = None;
    let flush = |slice: &[Node<'_>], out: &mut Vec<Block>| {
        if slice.iter().any(|n| match n {
            Node::Text(t) => !t.trim().is_empty(),
            Node::El(_) => true,
        }) {
            let mut b = Block::new(BlockKind::Text, inline_text(slice));
            trim_rich(&mut b.text);
            out.push(b);
        }
    };
    for (i, n) in children.iter().enumerate() {
        match n {
            Node::El(e) if is_block_tag(e.name()) || e.name() == "title" => {
                if let Some(s) = pending_start.take() {
                    flush(&children[s..i], &mut out);
                }
                parse_block(e, &mut out);
            }
            _ => {
                pending_start.get_or_insert(i);
            }
        }
    }
    if let Some(s) = pending_start {
        flush(&children[s..], &mut out);
    }
    out
}

fn parse_block(e: &Element<'_>, out: &mut Vec<Block>) {
    let name = e.name();
    if name == "whiteboard" && e.attr("type").as_deref() == Some("excalidraw") {
        let mut json = String::new();
        for n in &e.children {
            if let Node::Text(t) = n { json.push_str(t); }
        }
        let height = e.attr("height").and_then(|v| v.parse::<f32>().ok()).filter(|h| h.is_finite() && *h > 0.).unwrap_or(crate::whiteboard::DEFAULT_HEIGHT);
        if let Some(bd) = crate::whiteboard::Board::from_scene(&json, height) {
            let mut b = Block::new(BlockKind::Board(std::sync::Arc::new(bd)), RichText::default());
            b.comments = ids_attr(e);
            out.push(b);
            return;
        }
    }
    if name == "datatable" && let Some(src) = e.attr("src").filter(|s| !s.is_empty()) {
        let height = e.attr("height").and_then(|v| v.parse::<f32>().ok()).filter(|h| h.is_finite() && *h > 0.).unwrap_or(crate::table::DEFAULT_HEIGHT);
        let named = |k: &str| e.attr(k).filter(|v| !v.is_empty()).map(Cow::into_owned);
        let width = e.attr("width").and_then(|v| v.parse::<f32>().ok()).filter(|w| w.is_finite() && *w > 0.);
        let mut b = Block::new(BlockKind::DataTable(crate::table::TableRef { doc_id: named("doc-id"), src: src.into_owned(), table: named("table"), view: named("view"), height, width }), RichText::default());
        b.comments = ids_attr(e);
        out.push(b);
        return;
    }
    let mut block = match name {
        "p" => {
            let (text, nested) = parse_inline_and_blocks(&e.children);
            Block::new(BlockKind::Text, text).with_children(nested)
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "h7" | "h8" | "h9" => {
            let level = name.as_bytes()[1] - b'0';
            let (text, nested) = parse_inline_and_blocks(&e.children);
            Block::new(BlockKind::Heading { level, seq_auto: e.attr("seq").as_deref() == Some("auto") }, text)
                .with_children(nested)
        }
        "ul" | "ol" => {
            let ordered = name == "ol";
            for c in &e.children {
                if let Node::El(li) = c {
                    if li.name() == "li" {
                        out.push(parse_li(li, ordered));
                    } else {
                        parse_block(li, out);
                    }
                }
            }
            return;
        }
        "li" => {
            out.push(parse_li(e, false));
            return;
        }
        "checkbox" => {
            let (text, nested) = parse_inline_and_blocks(&e.children);
            Block::new(BlockKind::Todo { done: e.attr("done").as_deref() == Some("true") }, text)
                .with_children(nested)
        }
        "blockquote" => Block::new(BlockKind::Quote, RichText::default()).with_children(non_empty(parse_blocks(&e.children))),
        "hr" => Block::new(BlockKind::Divider, RichText::default()),
        "sub-page-list" => Block::new(BlockKind::SubPageList, RichText::default()),
        "countdown" => {
            let d = Countdown::default();
            let num = |k: &str| e.attr(k).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            let cd = Countdown {
                duration: e.attr("duration").and_then(|v| v.parse().ok()).unwrap_or(0.),
                start: e.attr("start-time").and_then(|v| v.parse().ok()).unwrap_or(0),
                notify: e.attr("notify").as_deref() != Some("false"),
                color: e.attr("color").filter(|c| COUNTDOWN_COLORS.iter().any(|k| k.eq_ignore_ascii_case(c))).map(|c| c.to_ascii_uppercase()).unwrap_or(d.color),
                by_date: e.attr("timing").as_deref() == Some("date"),
                dhms: [num("days"), num("hours"), num("minutes"), num("seconds")],
                date: e.attr("date").map(Cow::into_owned).unwrap_or_default(),
                time: e.attr("time").map(Cow::into_owned).unwrap_or_default(),
            };
            Block::new(BlockKind::Countdown(cd), RichText::default())
        }
        "pre" => {
            let code_el = e.children.iter().find_map(|n| match n {
                Node::El(c) if c.name() == "code" => Some(c),
                _ => None,
            });
            let text = match code_el {
                Some(c) => code_text(&c.children),
                None => code_text(&e.children),
            };
            Block::new(
                BlockKind::Code {
                    lang: crate::lang::from_token(e.attr("lang").as_deref().unwrap_or("")),
                    caption: e.attr("caption").map(Cow::into_owned),
                    wrap: e.attr("wrap").as_deref() == Some("true"),
                    show_code: e.attr("view").as_deref() == Some("code"),
                    raw: e.attr("md-raw").as_deref() == Some("true"),
                    lines: e.attr("line-numbers").as_deref() != Some("false"),
                },
                RichText::plain(text),
            )
        }
        "img" => parse_img_el(e),
        "image-row" => {
            let (items, ratios) = parse_image_row_children(e);
            if items.is_empty() {
                return;
            }
            if items.len() == 1 {
                out.push(items.into_iter().next().unwrap().into_block());
                return;
            }
            let mut idx = 0;
            while idx < items.len() {
                let end = (idx + MAX_IMAGE_ROW_COLS).min(items.len());
                let slice_items = items[idx..end].to_vec();
                let slice_ratios = ratios[idx..end].to_vec();
                if slice_items.len() == 1 {
                    out.push(slice_items.into_iter().next().unwrap().into_block());
                } else if let Some(row) = ImageRow::new(slice_items, slice_ratios) {
                    let mut b = Block::image_row(row);
                    b.comments = ids_attr(e);
                    out.push(b);
                }
                idx = end;
            }
            return;
        }
        "callout" => Block::new(
            BlockKind::Callout {
                emoji: e.attr("emoji").map(Cow::into_owned).unwrap_or_else(|| "💡".to_string()),
                bg: e.attr("background-color").map(|s| ColorName(s.into_owned())),
                border: e.attr("border-color").map(|s| ColorName(s.into_owned())),
                text_color: e.attr("text-color").map(|s| ColorName(s.into_owned())),
                md: e.attr("md-type").filter(|t| !t.is_empty()).map(Cow::into_owned),
            },
            RichText::default(),
        )
        .with_children(non_empty(parse_blocks(&e.children))),
        "grid" => {
            let cols: Vec<Block> = e
                .children
                .iter()
                .filter_map(|n| match n {
                    Node::El(c) if c.name() == "column" => Some(c),
                    _ => None,
                })
                .map(|c| {
                    let ratio = c.attr("width-ratio").and_then(|v| v.parse().ok()).unwrap_or(0.5);
                    let mut b = Block::new(BlockKind::Column { ratio }, RichText::default())
                        .with_children(non_empty(parse_blocks(&c.children)));
                    b.comments = ids_attr(c);
                    b
                })
                .collect();
            Block::new(BlockKind::Grid, RichText::default()).with_children(cols)
        }
        "table" => Block::new(BlockKind::Table(parse_table(e)), RichText::default()),
        "source" => Block::new(BlockKind::File(file_of(e, FileView::Card)), RichText::default()),
        "figure" => {
            if let Some(src) = figure_source(e) {
                let view = if e.attr("view-type").is_some_and(|v| v.eq_ignore_ascii_case("preview")) { FileView::Preview } else { FileView::Card };
                Block::new(BlockKind::File(file_of(src, view)), RichText::default())
            } else if let Some(embed) = embed_of_figure(e) {
                Block::embed(embed)
            } else {
                Block::new(BlockKind::Raw { tag: name.to_string(), xml: serialize_el(e) }, RichText::default())
            }
        }
        _ if is_inline_object(name) => {
            let mut rt = RichText::default();
            walk_inline_el(e, &Marks::default(), &mut rt);
            Block::new(BlockKind::Text, rt)
        }
        _ => Block::new(BlockKind::Raw { tag: name.to_string(), xml: serialize_el(e) }, RichText::default()),
    };
    if e.has_attrs() {
        block.align = parse_align(e);
        if name == "img" && e.attr("align").is_none() {
            block.align = Align::Center;
        }
        block.folded = e.attr("folded").as_deref() == Some("true");
        block.bg = parse_bg(e, &block.kind);
        if !matches!(block.kind, BlockKind::Raw { .. }) { block.comments = ids_attr(e); }
    } else if name == "img" {
        block.align = Align::Center;
    }
    out.push(block);
}

fn non_empty(mut v: Vec<Block>) -> Vec<Block> {
    if v.is_empty() {
        v.push(Block::text(""));
    }
    v
}

fn parse_li(li: &Element<'_>, ordered: bool) -> Block {
    let (mut text, mut nested) = parse_inline_and_blocks(&li.children);
    if text.is_empty()
        && let Some(first) = nested.first()
        && matches!(first.kind, BlockKind::Text)
    {
        let first = nested.remove(0);
        text = first.text;
        nested.splice(0..0, first.children);
    }
    let kind = if ordered {
        let seq = li.attr("seq").and_then(|s| s.parse().ok());
        BlockKind::Ordered { seq }
    } else {
        BlockKind::Bullet
    };
    let mut b = Block::new(kind, text);
    if li.has_attrs() {
        b.align = parse_align(li);
        b.folded = li.attr("folded").as_deref() == Some("true");
        b.bg = parse_bg(li, &b.kind);
        b.comments = ids_attr(li);
    }
    b.children = nested;
    b
}

fn parse_bg(e: &Element<'_>, kind: &BlockKind) -> Option<ColorName> {
    if !kind.takes_bg() { return None; }
    e.attr("background-color").map(|s| ColorName(s.into_owned()))
}

fn parse_inline_and_blocks(children: &[Node<'_>]) -> (RichText, Vec<Block>) {
    if let [Node::Text(t)] = children {
        let s: &str = t;
        if s.is_empty() {
            return (RichText::default(), vec![]);
        }
        if !s.as_bytes().iter().any(|&b| b == b'\n' || b == b'\r') {
            return (RichText::plain(s), vec![]);
        }
        return (RichText::plain(s.replace(['\n', '\r'], "")), vec![]);
    }
    let is_block = |n: Option<&Node<'_>>| matches!(n, Some(Node::El(e)) if is_block_tag(e.name()) && e.name() != "source");
    let mut text = RichText::default();
    let mut blocks = vec![];
    let default_marks = Marks::default();
    for (i, n) in children.iter().enumerate() {
        match n {
            Node::El(e) if is_block(Some(n)) => parse_block(e, &mut blocks),
            Node::Text(t) if is_block(children.get(i + 1)) => {
                push_inline_text(t.trim_end_matches([' ', '\t']), &default_marks, &mut text);
            }
            Node::Text(t) if !blocks.is_empty() && t.trim().is_empty() => {}
            Node::Text(t) => push_inline_text(t, &default_marks, &mut text),
            Node::El(e) => walk_inline_el(e, &default_marks, &mut text),
        }
    }
    (text, blocks)
}

fn parse_table(e: &Element<'_>) -> Table {
    let mut col_widths = vec![];
    let mut nowrap = vec![];
    let mut rows: Vec<Vec<TableCell>> = vec![];
    let mut header_rows;
    fn rows_of<'a>(e: &'a Element<'a>, out: &mut Vec<(&'a Element<'a>, bool)>, head: bool) {
        for n in &e.children {
            if let Node::El(c) = n {
                match c.name() {
                    "thead" => rows_of(c, out, true),
                    "tbody" | "tfoot" => rows_of(c, out, false),
                    "tr" => out.push((c, head)),
                    _ => {}
                }
            }
        }
    }
    for n in &e.children {
        if let Node::El(c) = n
            && c.name() == "colgroup"
        {
            for col in &c.children {
                if let Node::El(col) = col {
                    let w = col.attr("width").and_then(|v| v.trim_end_matches("px").parse().ok()).unwrap_or(100.0);
                    let span: usize = col.attr("span").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, MAX_TABLE_SPAN);
                    let nw = col.attr("wrap").as_deref() == Some("false");
                    let remaining = MAX_TABLE_COLS.saturating_sub(col_widths.len());
                    for _ in 0..span.min(remaining) {
                        col_widths.push(w);
                        nowrap.push(nw);
                    }
                }
            }
        }
    }
    let mut trs = vec![];
    rows_of(e, &mut trs, false);
    let mut taken: Vec<Vec<bool>> = vec![];
    let mut kinds: Vec<(bool, bool, Option<bool>, bool)> = vec![];
    for (r, (tr, head)) in trs.iter().enumerate() {
        if rows.len() <= r {
            rows.resize_with(r + 1, Vec::new);
            taken.resize_with(r + 1, Vec::new);
        }
        let (mut all_th, mut any, mut cells) = (true, false, 0);
        let mut first_th = if taken[r].first().copied().unwrap_or(false) { None } else { Some(false) };
        let mut first_col = false;
        let mut c = 0;
        for n in &tr.children {
            if let Node::El(td) = n
                && (td.name() == "td" || td.name() == "th")
            {
                while taken[r].get(c).copied().unwrap_or(false) {
                    c += 1;
                }
                if c >= MAX_TABLE_COLS {
                    continue;
                }
                let is_th = td.name() == "th";
                if c == 0 {
                    first_th = Some(is_th);
                    first_col = true;
                }
                all_th &= is_th;
                any = true;
                cells += 1;
                let colspan: usize = td
                    .attr("colspan")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1)
                    .clamp(1, MAX_TABLE_SPAN)
                    .min(MAX_TABLE_COLS - c);
                let rowspan: usize = td.attr("rowspan").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, trs.len() - r);
                for rr in r..r + rowspan {
                    if rows.len() <= rr {
                        taken.resize_with(rr + 1, Vec::new);
                        rows.resize_with(rr + 1, Vec::new);
                    }
                    for cc in c..c + colspan {
                        if taken[rr].len() <= cc {
                            taken[rr].resize(cc + 1, false);
                        }
                        taken[rr][cc] = true;
                        if rows[rr].len() <= cc {
                            rows[rr].resize_with(cc + 1, TableCell::covered);
                        }
                    }
                }
                rows[r][c] = TableCell {
                    blocks: non_empty(parse_blocks(&td.children)),
                    bg: td.attr("background-color").map(|s| ColorName(s.into_owned())),
                    valign: td.attr("vertical-align").filter(|v| matches!(v.as_ref(), "top" | "center" | "middle" | "bottom")).map(Cow::into_owned),
                    colspan: colspan as u32,
                    rowspan: rowspan as u32,
                };
                c += colspan;
            }
        }
        kinds.push((*head, any && all_th, first_th, cells == 1 && first_col));
    }
    header_rows = kinds.iter().take_while(|k| k.0).count();
    if header_rows == 0 && kinds.first().is_some_and(|k| k.1 && !(k.3 && kinds.iter().all(|k| k.2 != Some(false)))) {
        header_rows = 1;
    }
    let body = &kinds[header_rows.min(kinds.len())..];
    let header_col = body.iter().any(|k| k.2 == Some(true)) && body.iter().all(|k| k.2 != Some(false));
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    while col_widths.len() < ncols {
        col_widths.push(Table::DEFAULT_WIDTH);
    }
    for (r, row) in rows.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            if cell.is_covered() && !taken[r].get(c).copied().unwrap_or(false) {
                *cell = TableCell::empty();
            }
        }
    }
    let mut t = Table { col_widths, header_rows, header_col, caption: e.attr("caption").filter(|c| !c.is_empty()).map(Cow::into_owned), rows, nowrap };
    t.repair();
    t
}

fn figure_source<'a>(e: &'a Element<'a>) -> Option<&'a Element<'a>> {
    e.children.iter().find_map(|n| match n {
        Node::El(c) if c.name() == "source" => Some(c),
        _ => None,
    })
}

fn figure_doc_cite<'a>(e: &'a Element<'a>) -> Option<&'a Element<'a>> {
    e.children.iter().find_map(|n| match n {
        Node::El(c) if c.name() == "cite" && c.attr("type").as_deref() == Some("doc") => Some(c),
        _ => None,
    })
}

fn embed_of_figure(e: &Element<'_>) -> Option<EmbedBlock> {
    let cite = figure_doc_cite(e)?;
    let target = cite
        .attr("href")
        .or_else(|| cite.attr("target"))
        .or_else(|| cite.attr("doc-id"))
        .or_else(|| cite.attr("path"))?
        .into_owned();
    if target.trim().is_empty() {
        return None;
    }
    let view = e.attr("view-type").as_deref().map(EmbedView::parse).unwrap_or(EmbedView::Card);
    let height = e
        .attr("height")
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|h| h.is_finite() && *h > 0.)
        .map(|h| h.clamp(EMBED_MIN_HEIGHT, EMBED_MAX_HEIGHT));
    let raw_wiki = cite.attr("wiki").filter(|w| !w.trim().is_empty()).map(Cow::into_owned);
    let title_text = code_text(&cite.children);
    let title = (!title_text.trim().is_empty()).then_some(title_text);
    Some(EmbedBlock { target, view, height, title, raw_wiki })
}

pub fn serialize_embed_xml(embed: &EmbedBlock) -> String {
    let mut s = String::new();
    s.push_str("<figure view-type=\"");
    s.push_str(embed.view.as_str());
    s.push('"');
    if let Some(h) = embed.height.filter(|h| h.is_finite() && *h > 0.) {
        s.push_str(" height=\"");
        write_num(&mut s, h.clamp(EMBED_MIN_HEIGHT, EMBED_MAX_HEIGHT));
        s.push('"');
    }
    s.push_str("><cite type=\"doc\" href=\"");
    write_esc_attr(&mut s, &embed.target, false);
    s.push('"');
    if let Some(w) = embed.raw_wiki.as_deref().filter(|w| !w.trim().is_empty()) {
        s.push_str(" wiki=\"");
        write_esc_attr(&mut s, w, false);
        s.push('"');
    }
    if let Some(t) = embed.title.as_deref().filter(|t| !t.trim().is_empty()) {
        s.push('>');
        write_esc(&mut s, t, false);
        s.push_str("</cite></figure>");
    } else {
        s.push_str("/></figure>");
    }
    s
}

pub fn parse_embed_xml(xml: &str) -> Option<EmbedBlock> {
    let nodes = parse_dom(xml).ok()?;
    let fig = nodes.iter().find_map(|n| match n {
        Node::El(e) if e.name() == "figure" => Some(e),
        _ => None,
    })?;
    embed_of_figure(fig)
}

fn parse_img_el(e: &Element<'_>) -> Block {
    let (kind, src) = ["path", "href", "src"]
        .iter()
        .find_map(|k| e.attr(k).map(|v| ((*k).to_string(), v.into_owned())))
        .unwrap_or(("src".into(), String::new()));
    let mut b = Block::new(
        BlockKind::Image {
            src_kind: kind,
            src,
            width: e.attr("width").and_then(|v| v.parse::<f32>().ok()),
            height: e.attr("height").and_then(|v| v.parse::<f32>().ok()),
            caption: e.attr("caption").filter(|c| !c.is_empty()).map(Cow::into_owned),
            crop: e.attr("crop").and_then(|v| parse_crop(&v)),
            share: e.attr("width-ratio").and_then(|v| v.parse::<f32>().ok()).filter(|r| *r > 0. && *r <= 1.),
        },
        RichText::default(),
    );
    b.align = if e.attr("align").is_none() { Align::Center } else { parse_align(e) };
    b
}

fn parse_image_row_children(e: &Element<'_>) -> (Vec<ImageItem>, Vec<f32>) {
    let mut items = vec![];
    let mut ratios = vec![];
    for child in &e.children {
        let Node::El(c) = child else { continue };
        match c.name() {
            "img" => {
                let ratio = c.attr("ratio").or_else(|| c.attr("width-ratio")).and_then(|v| v.parse::<f32>().ok()).filter(|r| r.is_finite() && *r > 0.).unwrap_or(1.);
                let mut b = parse_img_el(c);
                if let BlockKind::Image { share, .. } = &mut b.kind && c.attr("ratio").is_none() {
                    *share = None;
                }
                if let Some(item) = ImageItem::from_block(&b) {
                    items.push(item);
                    ratios.push(ratio);
                }
            }
            "column" => {
                let ratio = c.attr("width-ratio").or_else(|| c.attr("ratio")).and_then(|v| v.parse::<f32>().ok()).filter(|r| r.is_finite() && *r > 0.).unwrap_or(1.);
                if let Some(img_el) = c.children.iter().find_map(|n| match n {
                    Node::El(el) if el.name() == "img" => Some(el),
                    _ => None,
                }) && let Some(item) = ImageItem::from_block(&parse_img_el(img_el)) {
                    items.push(item);
                    ratios.push(ratio);
                }
            }
            _ => {}
        }
    }
    (items, ratios)
}

pub fn serialize_image_row_xml(row: &ImageRow) -> String {
    let mut normalized = row.clone();
    normalized.normalize_ratios();
    let mut s = String::from("<image-row>\n");
    for (item, ratio) in normalized.items.iter().zip(&normalized.ratios) {
        s.push_str("  <img ");
        s.push_str(&item.src_kind);
        s.push_str("=\"");
        write_esc_attr(&mut s, &item.src, false);
        s.push('"');
        let _ = write!(s, " ratio=\"{}\"", (ratio * 10000.).round() / 10000.);
        if let Some(w) = item.width {
            s.push_str(" width=\"");
            write_num(&mut s, w);
            s.push('"');
        }
        if let Some(h) = item.height {
            s.push_str(" height=\"");
            write_num(&mut s, h);
            s.push('"');
        }
        if let Some(c) = item.caption.as_ref().filter(|c| !c.is_empty()) {
            s.push_str(" caption=\"");
            write_esc_attr(&mut s, c, false);
            s.push('"');
        }
        if let Some(c) = item.crop {
            s.push_str(" crop=\"");
            for (i, x) in c.iter().enumerate() {
                if i > 0 { s.push(','); }
                let _ = write!(s, "{}", (x * 10000.).round() / 10000.);
            }
            s.push('"');
        }
        s.push_str(match item.align {
            Align::Left => " align=\"left\"",
            Align::Center => " align=\"center\"",
            Align::Right => " align=\"right\"",
            Align::Justify => " align=\"justify\"",
        });
        s.push_str("/>\n");
    }
    s.push_str("</image-row>\n");
    s
}

pub fn parse_image_row_xml(xml: &str) -> Option<ImageRow> {
    let nodes = parse_dom(xml).ok()?;
    let el = nodes.iter().find_map(|n| match n {
        Node::El(e) if e.name() == "image-row" => Some(e),
        _ => None,
    })?;
    let (items, ratios) = parse_image_row_children(el);
    ImageRow::new(items, ratios)
}

fn file_of(e: &Element<'_>, view: FileView) -> FileBlock {
    let (src_kind, src) = ["path", "token"]
        .iter()
        .find_map(|k| e.attr(k).map(|v| ((*k).to_string(), v.into_owned())))
        .unwrap_or(("path".into(), String::new()));
    let name = e.attr("name").map(Cow::into_owned).unwrap_or_else(|| {
        if src_kind == "path" { src.rsplit('/').next().unwrap_or_default().to_string() } else { String::new() }
    });
    FileBlock { src_kind, src, name, view }
}

fn write_source_xml(s: &mut String, f: &FileBlock, in_cell: bool) {
    let kind = if f.src_kind == "token" { "token" } else { "path" };
    s.push_str("<source ");
    s.push_str(kind);
    s.push_str("=\"");
    write_esc_attr(s, &f.src, in_cell);
    s.push_str("\" name=\"");
    write_esc_attr(s, &f.name, in_cell);
    s.push_str("\"/>");
}

fn source_xml(f: &FileBlock) -> String {
    let mut s = String::with_capacity(f.src.len() + f.name.len() + 24);
    write_source_xml(&mut s, f, IN_CELL.get());
    s
}

pub fn to_inline(kind: InlineKind) -> Inline {
    let xml = match &kind {
        InlineKind::Equation(src) => {
            let mut s = String::with_capacity(src.len() + 16);
            s.push_str("<latex>");
            write_esc(&mut s, src, false);
            s.push_str("</latex>");
            s
        }
        InlineKind::File(f) => source_xml(f),
        InlineKind::Button(b) => {
            let mut xml = String::with_capacity(b.text.len() + b.src.len() + 48);
            xml.push_str("<button action=\"");
            xml.push_str(b.action.name());
            xml.push('"');
            if b.action == ButtonAction::OpenLink && !b.src.is_empty() {
                xml.push_str(" src=\"");
                write_esc_attr(&mut xml, &b.src, false);
                xml.push('"');
            }
            if !b.color.is_empty() {
                xml.push_str(" background-color=\"");
                write_esc_attr(&mut xml, &b.color, false);
                xml.push('"');
            }
            xml.push('>');
            write_esc(&mut xml, &b.text, false);
            xml.push_str("</button>");
            xml
        }
        InlineKind::Reminder(r) => {
            let mut xml = String::with_capacity(96);
            let _ = write!(xml, "<time expire-time=\"{}\" notify-time=\"{}\" should-notify=\"{}\"", r.expire, r.notify, r.should_notify);
            if r.whole_day {
                xml.push_str(" is-whole-day=\"true\"");
            }
            xml.push('>');
            write_esc(&mut xml, &r.label(" "), false);
            xml.push_str("</time>");
            xml
        }
        InlineKind::DocLink(l) => {
            let mut xml = String::with_capacity(l.id.len() + l.title.len() + 48);
            xml.push_str("<cite type=\"doc\" doc-id=\"");
            write_esc_attr(&mut xml, &l.id, false);
            xml.push_str("\" file-type=\"docx\">");
            write_esc(&mut xml, &l.title, false);
            xml.push_str("</cite>");
            xml
        }
        InlineKind::Footnote(id) => {
            let mut xml = String::with_capacity(id.len() + 24);
            xml.push_str("<footnote-ref id=\"");
            write_esc_attr(&mut xml, id, false);
            xml.push_str("\"/>");
            xml
        }
        InlineKind::Other { tag } => format!("<{tag}/>"),
    };
    match parse_dom(&xml).ok().and_then(|n| n.into_iter().next()) {
        Some(Node::El(e)) => inline_of(&e),
        _ => Inline { kind, xml },
    }
}

pub fn doc_link_href_xml(href: &str, title: &str) -> String {
    let mut s = String::with_capacity(href.len() + title.len() + 48);
    s.push_str("<cite type=\"doc\" href=\"");
    write_esc_attr(&mut s, href, false);
    s.push_str("\" file-type=\"docx\">");
    write_esc(&mut s, title, false);
    s.push_str("</cite>");
    s
}

pub fn doc_link_href(xml: &str) -> Option<String> {
    match parse_dom(xml).ok()?.into_iter().next()? {
        Node::El(e) if e.name() == "cite" && e.attr("doc-id").is_none() => e.attr("href").map(Cow::into_owned),
        _ => None,
    }
}

fn inline_of(e: &Element<'_>) -> Inline {
    let name = e.name();
    let kind = match name {
        "latex" => Some(InlineKind::Equation(code_text(&e.children))),
        "source" => Some(InlineKind::File(file_of(e, FileView::Card))),
        "button" => {
            let action = match e.attr("action").as_deref() {
                Some("DuplicatePage") => ButtonAction::DuplicatePage,
                Some("FollowPage") => ButtonAction::FollowPage,
                _ => ButtonAction::OpenLink,
            };
            Some(InlineKind::Button(InlineButton {
                text: inline_text(&e.children).plain_text(),
                action,
                src: e.attr("src").map(Cow::into_owned).unwrap_or_default(),
                color: e.attr("background-color").map(Cow::into_owned).unwrap_or_else(|| BUTTON_DEFAULT_COLOR.to_string()),
            }))
        }
        "time" => reminder_of(e).map(InlineKind::Reminder),
        "cite" if e.attr("type").as_deref() == Some("doc") => {
            e.attr("doc-id").or_else(|| e.attr("href")).map(|id| InlineKind::DocLink(InlineDocLink { id: id.into_owned(), title: code_text(&e.children) }))
        }
        "footnote-ref" => e.attr("id").filter(|id| !id.is_empty()).map(|id| InlineKind::Footnote(id.into_owned())),
        _ => None,
    };
    Inline { kind: kind.unwrap_or_else(|| InlineKind::Other { tag: name.to_string() }), xml: serialize_el(e) }
}

fn reminder_of(e: &Element<'_>) -> Option<InlineReminder> {
    let expire: i64 = e.attr("expire-time")?.trim().parse().ok()?;
    let notify = e.attr("notify-time").and_then(|v| v.trim().parse().ok()).unwrap_or(expire);
    let whole_day = match e.attr("is-whole-day") {
        Some(v) => v == "true",
        None => {
            let (_, _, _, h, mi) = crate::time::civil(expire.max(0) as u64 / 1000);
            (h, mi) == (23, 59)
        }
    };
    Some(InlineReminder { expire, notify, should_notify: e.attr("should-notify").as_deref() != Some("false"), whole_day })
}

pub fn raw_summary(xml: &str) -> (String, Option<String>) {
    let Ok(nodes) = parse_dom(xml) else { return (String::new(), None) };
    let link = nodes.iter().find_map(|n| match n {
        Node::El(e) => ["href", "url", "src", "link"]
            .iter()
            .find_map(|k| e.attr(k))
            .map(Cow::into_owned)
            .or_else(|| figure_doc_cite(e).and_then(|c| c.attr("href").map(Cow::into_owned))),
        Node::Text(_) => None,
    });
    (code_text(&nodes).trim().to_string(), link)
}

fn push_code_text(nodes: &[Node<'_>], s: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => s.push_str(t),
            Node::El(e) if e.name() == "br" => s.push('\n'),
            Node::El(e) => push_code_text(&e.children, s),
        }
    }
}

fn code_text(nodes: &[Node<'_>]) -> String {
    let mut s = String::new();
    push_code_text(nodes, &mut s);
    s
}

#[inline]
fn push_rich_ref(out: &mut RichText, s: &str, marks: &Marks) {
    if s.is_empty() { return; }
    out.text.push_str(s);
    match out.runs.last_mut() {
        Some(last) if last.marks == *marks => last.len += s.len(),
        _ => out.runs.push(Run { len: s.len(), marks: marks.clone() }),
    }
}

fn push_inline_text(t: &str, marks: &Marks, out: &mut RichText) {
    if t.is_empty() { return; }
    if !t.as_bytes().iter().any(|&b| b == b'\n' || b == b'\r') {
        push_rich_ref(out, t, marks);
        return;
    }
    let ws = |c: char| c.is_ascii_whitespace();
    let body_end = t.trim_end_matches(ws).len();
    let t = &t[..t[body_end..].find('\n').map_or(t.len(), |k| body_end + k)];
    let body_start = t.len() - t.trim_start_matches(ws).len();
    let t = &t[t[..body_start].rfind('\n').map_or(0, |k| k + 1)..];
    if t.is_empty() { return; }
    if !t.as_bytes().iter().any(|&b| b == b'\n' || b == b'\r') {
        push_rich_ref(out, t, marks);
    } else {
        let mut clean = String::with_capacity(t.len());
        for part in t.split(['\n', '\r']) {
            clean.push_str(part);
        }
        push_rich_ref(out, &clean, marks);
    }
}

fn inline_text(nodes: &[Node<'_>]) -> RichText {
    let mut out = RichText::default();
    walk_inline(nodes, &Marks::default(), &mut out);
    out
}

fn walk_inline_el(e: &Element<'_>, marks: &Marks, out: &mut RichText) {
    let name = e.name();
    if name == "br" {
        push_rich_ref(out, "\n", marks);
        return;
    }
    let mut m = marks.clone();
    match name {
        "b" | "strong" => m.bold = true,
        "em" | "i" => m.italic = true,
        "u" => m.underline = true,
        "del" | "s" => m.strike = true,
        "code" => m.code = true,
        "a" if e.attr("type").as_deref() != Some("url-preview") => {
            m.link = e.attr("href").map(Cow::into_owned);
        }
        "span" => {
            if let Some(c) = e.attr("text-color") {
                m.text_color = Some(ColorName(c.into_owned()));
            }
            if let Some(c) = e.attr("background-color") {
                m.bg_color = Some(ColorName(c.into_owned()));
            }
            if let Some(kind) = e.attr("annotation").and_then(|v| AnnotationKind::parse(&v)) {
                let color = e.attr("annotation-color").filter(|s| !s.is_empty()).map(Cow::into_owned);
                m.annotation = Some(Annotation::new(kind, color));
            }
            for id in ids_attr(e) { crate::comments::add_id(&mut m.comments, &id); }
        }
        _ => {
            m.inline = Some(inline_of(e));
            out.push("\u{fffc}", m);
            return;
        }
    }
    walk_inline(&e.children, &m, out);
}

fn walk_inline(nodes: &[Node<'_>], marks: &Marks, out: &mut RichText) {
    for n in nodes {
        match n {
            Node::Text(t) => push_inline_text(t, marks, out),
            Node::El(e) => walk_inline_el(e, marks, out),
        }
    }
}

fn trim_rich(t: &mut RichText) {
    let start = t.text.len() - t.text.trim_start_matches([' ', '\t']).len();
    let end = t.text.trim_end_matches([' ', '\t']).len();
    if start > 0 || end < t.text.len() {
        *t = t.slice(start..end.max(start));
    }
}

pub fn serialize(doc: &Document) -> String {
    let mut cap = doc.title.text.len() + 64;
    doc.for_each_block(|b| cap += b.text.text.len() + 32);
    let mut s = String::with_capacity(cap);
    s.push_str("<title");
    if let Some(icon) = &doc.icon {
        s.push_str(" icon=\"");
        write_esc_attr(&mut s, icon, false);
        s.push('"');
    }
    if let Some(c) = &doc.cover {
        s.push_str(" cover=\"");
        write_esc_attr(&mut s, &c.src, false);
        s.push('"');
        if c.x != 0. {
            let _ = write!(s, " cover-x=\"{}\"", c.x);
        }
        if c.y != 0. {
            let _ = write!(s, " cover-y=\"{}\"", c.y);
        }
    }
    s.push('>');
    write_inline(&doc.title, &mut s, false);
    s.push_str("</title>\n");
    if let Some(yaml) = &doc.props { write_props(yaml, &mut s); }
    write_blocks(&doc.blocks, &mut s, 0, false);
    write_comments(&doc.comments, &mut s);
    s
}

thread_local! {
    static IN_CELL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
fn write_esc(o: &mut String, s: &str, in_cell: bool) {
    let bytes = s.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let rep = match b {
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'&' => "&amp;",
            b'\n' if in_cell => "&#10;",
            _ => continue,
        };
        if i > last { o.push_str(&s[last..i]); }
        o.push_str(rep);
        last = i + 1;
    }
    if last < bytes.len() { o.push_str(&s[last..]); }
}

#[inline]
fn write_esc_attr(o: &mut String, s: &str, in_cell: bool) {
    let bytes = s.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let rep = match b {
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'&' => "&amp;",
            b'"' => "&quot;",
            b'\n' if in_cell => "&#10;",
            _ => continue,
        };
        if i > last { o.push_str(&s[last..i]); }
        o.push_str(rep);
        last = i + 1;
    }
    if last < bytes.len() { o.push_str(&s[last..]); }
}

pub(crate) fn esc_attr(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    write_esc_attr(&mut o, s, IN_CELL.get());
    o
}

fn align_attr(a: Align) -> &'static str {
    match a {
        Align::Left => "",
        Align::Center => " align=\"center\"",
        Align::Right => " align=\"right\"",
        Align::Justify => " align=\"justify\"",
    }
}

#[inline]
fn write_bg_attr(s: &mut String, b: &Block, in_cell: bool) {
    if let Some(c) = &b.bg && b.kind.takes_bg() {
        s.push_str(" background-color=\"");
        write_esc_attr(s, &c.0, in_cell);
        s.push('"');
    }
}

#[inline]
fn write_al(s: &mut String, b: &Block, in_cell: bool) {
    s.push_str(align_attr(b.align));
    write_bg_attr(s, b, in_cell);
    write_cm_attr(s, b, in_cell);
}

#[inline]
fn indent(s: &mut String, depth: usize, in_cell: bool) {
    if in_cell || depth == 0 {
        return;
    }
    const SPACES: &str = "                                ";
    let mut rem = depth * 2;
    while rem > 0 {
        let n = rem.min(SPACES.len());
        s.push_str(&SPACES[..n]);
        rem -= n;
    }
}

fn write_blocks(blocks: &[Block], s: &mut String, depth: usize, in_cell: bool) {
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        match &b.kind {
            BlockKind::Bullet | BlockKind::Ordered { .. } => {
                let ordered = matches!(b.kind, BlockKind::Ordered { .. });
                let (open_tag, close_tag) = if ordered { ("<ol>\n", "</ol>\n") } else { ("<ul>\n", "</ul>\n") };
                indent(s, depth, in_cell);
                s.push_str(open_tag);
                while i < blocks.len() && matches!(blocks[i].kind, BlockKind::Ordered { .. }) == ordered && blocks[i].kind.is_list() && !matches!(blocks[i].kind, BlockKind::Todo { .. }) {
                    let li = &blocks[i];
                    indent(s, depth + 1, in_cell);
                    s.push_str("<li");
                    if let BlockKind::Ordered { seq: Some(n) } = li.kind {
                        let _ = write!(s, " seq=\"{n}\"");
                    }
                    s.push_str(align_attr(li.align));
                    write_bg_attr(s, li, in_cell);
                    s.push_str(folded_attr(li.folded));
                    write_cm_attr(s, li, in_cell);
                    s.push('>');
                    write_inline(&li.text, s, in_cell);
                    if li.text.is_empty() && li.children.first().is_some_and(|c| matches!(c.kind, BlockKind::Text)) {
                        s.push_str("<p></p>");
                    }
                    if !li.children.is_empty() {
                        s.push('\n');
                        write_blocks(&li.children, s, depth + 2, in_cell);
                        indent(s, depth + 1, in_cell);
                    }
                    s.push_str("</li>\n");
                    i += 1;
                }
                indent(s, depth, in_cell);
                s.push_str(close_tag);
                continue;
            }
            _ => write_block(b, s, depth, in_cell),
        }
        i += 1;
    }
}

fn folded_attr(folded: bool) -> &'static str {
    if folded { " folded=\"true\"" } else { "" }
}

fn write_text_with_children(b: &Block, close: &str, s: &mut String, depth: usize, in_cell: bool) {
    write_inline(&b.text, s, in_cell);
    if !b.children.is_empty() {
        s.push('\n');
        write_blocks(&b.children, s, depth + 1, in_cell);
        indent(s, depth, in_cell);
    }
    s.push_str(close);
    s.push('\n');
}

fn write_block(b: &Block, s: &mut String, depth: usize, in_cell: bool) {
    indent(s, depth, in_cell);
    let fo = folded_attr(b.folded && b.kind.has_text());
    match &b.kind {
        BlockKind::Text => {
            s.push_str("<p");
            write_al(s, b, in_cell);
            s.push_str(fo);
            s.push('>');
            write_text_with_children(b, "</p>", s, depth, in_cell);
        }
        BlockKind::Heading { level, seq_auto } => {
            s.push_str("<h");
            s.push((b'0' + *level) as char);
            if *seq_auto { s.push_str(" seq=\"auto\""); }
            write_al(s, b, in_cell);
            s.push_str(fo);
            s.push('>');
            write_inline(&b.text, s, in_cell);
            if !b.children.is_empty() {
                s.push('\n');
                write_blocks(&b.children, s, depth + 1, in_cell);
                indent(s, depth, in_cell);
            }
            s.push_str("</h");
            s.push((b'0' + *level) as char);
            s.push_str(">\n");
        }
        BlockKind::Todo { done } => {
            s.push_str(if *done { "<checkbox done=\"true\"" } else { "<checkbox done=\"false\"" });
            write_al(s, b, in_cell);
            s.push_str(fo);
            s.push('>');
            write_text_with_children(b, "</checkbox>", s, depth, in_cell);
        }
        BlockKind::Bullet | BlockKind::Ordered { .. } => unreachable!("handled by write_blocks"),
        BlockKind::Code { lang, caption, wrap, show_code, raw, lines } => {
            s.push_str("<pre lang=\"");
            write_esc_attr(s, &crate::lang::to_token(lang), in_cell);
            s.push('"');
            if let Some(c) = caption {
                s.push_str(" caption=\"");
                write_esc_attr(s, c, in_cell);
                s.push('"');
            }
            if *wrap { s.push_str(" wrap=\"true\""); }
            if *show_code { s.push_str(" view=\"code\""); }
            if *raw { s.push_str(" md-raw=\"true\""); }
            if !*lines { s.push_str(" line-numbers=\"false\""); }
            s.push_str(fo);
            write_cm_attr(s, b, in_cell);
            s.push_str("><code>");
            write_esc(s, &b.text.text, in_cell);
            s.push_str("</code></pre>\n");
        }
        BlockKind::Quote => {
            s.push_str("<blockquote");
            write_bg_attr(s, b, in_cell);
            write_cm_attr(s, b, in_cell);
            s.push_str(">\n");
            write_blocks(&b.children, s, depth + 1, in_cell);
            indent(s, depth, in_cell);
            s.push_str("</blockquote>\n");
        }
        BlockKind::Callout { emoji, bg, border, text_color, md } => {
            s.push_str("<callout emoji=\"");
            write_esc_attr(s, emoji, in_cell);
            s.push('"');
            if let Some(c) = bg {
                s.push_str(" background-color=\"");
                write_esc_attr(s, &c.0, in_cell);
                s.push('"');
            }
            if let Some(c) = border {
                s.push_str(" border-color=\"");
                write_esc_attr(s, &c.0, in_cell);
                s.push('"');
            }
            if let Some(c) = text_color {
                s.push_str(" text-color=\"");
                write_esc_attr(s, &c.0, in_cell);
                s.push('"');
            }
            if let Some(t) = md {
                s.push_str(" md-type=\"");
                write_esc_attr(s, t, in_cell);
                s.push('"');
            }
            write_cm_attr(s, b, in_cell);
            s.push_str(">\n");
            write_blocks(&b.children, s, depth + 1, in_cell);
            indent(s, depth, in_cell);
            s.push_str("</callout>\n");
        }
        BlockKind::Divider => {
            s.push_str("<hr");
            write_cm_attr(s, b, in_cell);
            s.push_str("/>\n");
        }
        BlockKind::SubPageList => {
            s.push_str("<sub-page-list");
            write_cm_attr(s, b, in_cell);
            s.push_str("/>\n");
        }
        BlockKind::Countdown(c) => {
            s.push_str("<countdown duration=\"");
            write_num(s, c.duration as f32);
            let _ = write!(s, "\" start-time=\"{}\" notify=\"{}\" color=\"", c.start, c.notify);
            write_esc_attr(s, &c.color, in_cell);
            s.push_str(if c.by_date { "\" timing=\"date\"" } else { "\" timing=\"duration\"" });
            if c.dhms != [0; 4] {
                let [d, h, m, sec] = c.dhms;
                let _ = write!(s, " days=\"{d}\" hours=\"{h}\" minutes=\"{m}\" seconds=\"{sec}\"");
            }
            if !c.date.is_empty() {
                s.push_str(" date=\"");
                write_esc_attr(s, &c.date, in_cell);
                s.push_str("\" time=\"");
                write_esc_attr(s, &c.time, in_cell);
                s.push('"');
            }
            write_cm_attr(s, b, in_cell);
            s.push_str("/>\n");
        }
        BlockKind::File(f) => {
            s.push_str(if f.view == FileView::Preview { "<figure view-type=\"Preview\"" } else { "<figure view-type=\"Card\"" });
            write_al(s, b, in_cell);
            s.push('>');
            write_source_xml(s, f, in_cell);
            s.push_str("</figure>\n");
        }
        BlockKind::Image { src_kind, src, width, height, caption, crop, share } => {
            s.push_str("<img ");
            s.push_str(src_kind);
            s.push_str("=\"");
            write_esc_attr(s, src, in_cell);
            s.push('"');
            if let Some(w) = width {
                s.push_str(" width=\"");
                write_num(s, *w);
                s.push('"');
            }
            if let Some(h) = height {
                s.push_str(" height=\"");
                write_num(s, *h);
                s.push('"');
            }
            if let Some(r) = share {
                let _ = write!(s, " width-ratio=\"{}\"", (r * 10000.).round() / 10000.);
            }
            if let Some(c) = caption.as_ref().filter(|c| !c.is_empty()) {
                s.push_str(" caption=\"");
                write_esc_attr(s, c, in_cell);
                s.push('"');
            }
            if let Some(c) = crop {
                s.push_str(" crop=\"");
                for (i, x) in c.iter().enumerate() {
                    if i > 0 { s.push(','); }
                    let _ = write!(s, "{}", (x * 10000.).round() / 10000.);
                }
                s.push('"');
            }
            s.push_str(match b.align {
                Align::Left => " align=\"left\"",
                Align::Center => " align=\"center\"",
                Align::Right => " align=\"right\"",
                Align::Justify => " align=\"justify\"",
            });
            write_cm_attr(s, b, in_cell);
            s.push_str("/>\n");
        }
        BlockKind::Table(t) => write_table(t, s, depth, b, in_cell),
        BlockKind::Grid => {
            s.push_str("<grid");
            write_cm_attr(s, b, in_cell);
            s.push_str(">\n");
            for col in &b.children {
                let ratio = if let BlockKind::Column { ratio } = col.kind { ratio } else { 0.5 };
                indent(s, depth + 1, in_cell);
                s.push_str("<column width-ratio=\"");
                write_num(s, ratio);
                s.push('"');
                write_cm_attr(s, col, in_cell);
                s.push_str(">\n");
                write_blocks(&col.children, s, depth + 2, in_cell);
                indent(s, depth + 1, in_cell);
                s.push_str("</column>\n");
            }
            indent(s, depth, in_cell);
            s.push_str("</grid>\n");
        }
        BlockKind::Column { ratio } => {
            s.push_str("<column width-ratio=\"");
            write_num(s, *ratio);
            s.push('"');
            write_cm_attr(s, b, in_cell);
            s.push_str(">\n");
            write_blocks(&b.children, s, depth + 1, in_cell);
            indent(s, depth, in_cell);
            s.push_str("</column>\n");
        }
        BlockKind::Board(bd) => {
            s.push_str("<whiteboard type=\"excalidraw\" height=\"");
            write_num(s, bd.height);
            s.push('"');
            write_cm_attr(s, b, in_cell);
            s.push('>');
            write_esc(s, &bd.scene_json(), in_cell);
            s.push_str("</whiteboard>\n");
        }
        BlockKind::DataTable(t) => {
            s.push_str("<datatable");
            if let Some(id) = &t.doc_id {
                s.push_str(" doc-id=\"");
                write_esc_attr(s, id, in_cell);
                s.push('"');
            }
            s.push_str(" src=\"");
            write_esc_attr(s, &t.src, in_cell);
            s.push('"');
            if let Some(n) = &t.table {
                s.push_str(" table=\"");
                write_esc_attr(s, n, in_cell);
                s.push('"');
            }
            if let Some(n) = &t.view {
                s.push_str(" view=\"");
                write_esc_attr(s, n, in_cell);
                s.push('"');
            }
            s.push_str(" height=\"");
            write_num(s, t.height);
            s.push('"');
            if let Some(w) = t.width {
                s.push_str(" width=\"");
                write_num(s, w);
                s.push('"');
            }
            write_cm_attr(s, b, in_cell);
            s.push_str("/>\n");
        }
        BlockKind::Raw { xml, .. } => {
            if in_cell && xml.as_bytes().contains(&b'\n') {
                for (i, part) in xml.split('\n').enumerate() {
                    if i > 0 { s.push_str("&#10;"); }
                    s.push_str(part);
                }
            } else {
                s.push_str(xml);
            }
            s.push('\n');
        }
    }
}

fn parse_crop(v: &str) -> Option<[f32; 4]> {
    let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    let c: [f32; 4] = n.try_into().ok()?;
    let ok = c.iter().all(|x| (0. ..=1.).contains(x)) && c[0] < c[2] && c[1] < c[3];
    (ok && c != [0., 0., 1., 1.]).then_some(c)
}

#[inline]
fn write_num(s: &mut String, v: f32) {
    if v.fract() == 0.0 {
        let _ = write!(s, "{}", v as i64);
    } else {
        let _ = write!(s, "{}", (v * 1000.0).round() / 1000.0);
    }
}

fn write_table(t: &Table, s: &mut String, depth: usize, block: &Block, in_cell: bool) {
    s.push_str("<table");
    if let Some(c) = &t.caption {
        s.push_str(" caption=\"");
        write_esc_attr(s, c, in_cell);
        s.push('"');
    }
    write_cm_attr(s, block, in_cell);
    s.push_str(">\n");
    indent(s, depth + 1, in_cell);
    s.push_str("<colgroup>");
    for (c, w) in t.col_widths.iter().enumerate() {
        s.push_str("<col width=\"");
        write_num(s, *w);
        s.push('"');
        if t.nowrap(c) { s.push_str(" wrap=\"false\""); }
        s.push_str("/>");
    }
    s.push_str("</colgroup>\n");
    let mut cell_buf = String::new();
    let mut write_rows = |rows: &[Vec<TableCell>], head: bool, s: &mut String| {
        for row in rows {
            indent(s, depth + 2, in_cell);
            s.push_str("<tr>");
            for (c, cell) in row.iter().enumerate() {
                if cell.is_covered() {
                    continue;
                }
                let tag = if head || (c == 0 && t.header_col) { "th" } else { "td" };
                s.push('<');
                s.push_str(tag);
                if let Some(c) = &cell.bg {
                    s.push_str(" background-color=\"");
                    write_esc_attr(s, &c.0, in_cell);
                    s.push('"');
                }
                if let Some(v) = &cell.valign {
                    s.push_str(" vertical-align=\"");
                    write_esc_attr(s, v, in_cell);
                    s.push('"');
                }
                if cell.colspan > 1 {
                    let _ = write!(s, " colspan=\"{}\"", cell.colspan);
                }
                if cell.rowspan > 1 {
                    let _ = write!(s, " rowspan=\"{}\"", cell.rowspan);
                }
                s.push('>');
                cell_buf.clear();
                let outer = IN_CELL.replace(true);
                write_blocks(&cell.blocks, &mut cell_buf, 0, true);
                IN_CELL.set(outer);
                for part in cell_buf.split('\n') {
                    s.push_str(part);
                }
                s.push_str("</");
                s.push_str(tag);
                s.push('>');
            }
            s.push_str("</tr>\n");
        }
    };
    let h = t.header_rows.min(t.rows.len());
    if h > 0 {
        indent(s, depth + 1, in_cell);
        s.push_str("<thead>\n");
        write_rows(&t.rows[..h], true, s);
        indent(s, depth + 1, in_cell);
        s.push_str("</thead>\n");
    }
    indent(s, depth + 1, in_cell);
    s.push_str("<tbody>\n");
    write_rows(&t.rows[h..], false, s);
    indent(s, depth + 1, in_cell);
    s.push_str("</tbody>\n");
    indent(s, depth, in_cell);
    s.push_str("</table>\n");
}

fn fill_wrappers(m: &Marks, in_cell: bool, w: &mut Vec<(Cow<'static, str>, &'static str)>) {
    w.clear();
    if !m.comments.is_empty() {
        let mut open = String::from("<span comment-ids=\"");
        for (i, id) in m.comments.iter().enumerate() {
            if i > 0 { open.push(' '); }
            write_esc_attr(&mut open, id, in_cell);
        }
        open.push_str("\">");
        w.push((Cow::Owned(open), "</span>"));
    }
    if let Some(a) = &m.annotation {
        let mut open = String::from("<span annotation=\"");
        open.push_str(a.kind.as_str());
        open.push('"');
        if let Some(c) = &a.color {
            open.push_str(" annotation-color=\"");
            write_esc_attr(&mut open, c, in_cell);
            open.push('"');
        }
        open.push('>');
        w.push((Cow::Owned(open), "</span>"));
    }
    if m.text_color.is_some() || m.bg_color.is_some() {
        let mut open = String::from("<span");
        if let Some(c) = &m.text_color {
            open.push_str(" text-color=\"");
            write_esc_attr(&mut open, &c.0, in_cell);
            open.push('"');
        }
        if let Some(c) = &m.bg_color {
            open.push_str(" background-color=\"");
            write_esc_attr(&mut open, &c.0, in_cell);
            open.push('"');
        }
        open.push('>');
        w.push((Cow::Owned(open), "</span>"));
    }
    if let Some(href) = &m.link {
        let mut open = String::with_capacity(href.len() + 12);
        open.push_str("<a href=\"");
        write_esc_attr(&mut open, href, in_cell);
        open.push_str("\">");
        w.push((Cow::Owned(open), "</a>"));
    }
    if m.bold { w.push((Cow::Borrowed("<b>"), "</b>")); }
    if m.italic { w.push((Cow::Borrowed("<em>"), "</em>")); }
    if m.underline { w.push((Cow::Borrowed("<u>"), "</u>")); }
    if m.strike { w.push((Cow::Borrowed("<del>"), "</del>")); }
    if m.code { w.push((Cow::Borrowed("<code>"), "</code>")); }
}

fn marks_plain(m: &Marks) -> bool {
    !m.bold && !m.italic && !m.underline && !m.strike && !m.code
        && m.link.is_none() && m.text_color.is_none() && m.bg_color.is_none()
        && m.annotation.is_none() && m.inline.is_none() && m.comments.is_empty()
}

fn write_text_lines(text: &str, s: &mut String, in_cell: bool) {
    if !text.as_bytes().contains(&b'\n') {
        write_esc(s, text, in_cell);
        return;
    }
    let mut first = true;
    for part in text.split('\n') {
        if !first {
            s.push_str("<br/>");
        }
        first = false;
        write_esc(s, part, in_cell);
    }
}

fn write_inline(t: &RichText, s: &mut String, in_cell: bool) {
    if t.runs.is_empty() {
        return;
    }
    if t.runs.len() == 1 && marks_plain(&t.runs[0].marks) {
        write_text_lines(&t.text, s, in_cell);
        return;
    }
    let mut stack: Vec<(Cow<'static, str>, &'static str)> = Vec::new();
    let mut want: Vec<(Cow<'static, str>, &'static str)> = Vec::new();
    for (range, m) in t.spans() {
        fill_wrappers(m, in_cell, &mut want);
        let keep = stack.iter().zip(&want).take_while(|(a, b)| a == b).count();
        while stack.len() > keep {
            s.push_str(stack.pop().unwrap().1);
        }
        for w in &want[keep..] {
            s.push_str(&w.0);
            stack.push(w.clone());
        }
        if let Some(obj) = &m.inline {
            for _ in t.text[range].chars() {
                s.push_str(&obj.xml);
            }
            continue;
        }
        write_text_lines(&t.text[range], s, in_cell);
    }
    while let Some((_, close)) = stack.pop() {
        s.push_str(close);
    }
}

fn write_el(e: &Element<'_>, s: &mut String) {
    let name = e.name();
    s.push('<');
    s.push_str(name);
    if e.has_attrs() {
        for a in e.start.attributes().flatten() {
            let k = std::str::from_utf8(a.key.as_ref()).unwrap_or("");
            let v = a.unescape_value().unwrap_or(Cow::Borrowed(""));
            s.push(' ');
            s.push_str(k);
            s.push_str("=\"");
            write_esc_attr(s, &v, false);
            s.push('"');
        }
    }
    if e.children.is_empty() {
        s.push_str("/>");
        return;
    }
    s.push('>');
    for c in &e.children {
        match c {
            Node::Text(t) => write_esc(s, t, false),
            Node::El(c) => write_el(c, s),
        }
    }
    s.push_str("</");
    s.push_str(name);
    s.push('>');
}

fn serialize_el(e: &Element<'_>) -> String {
    let mut s = String::new();
    write_el(e, &mut s);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_keep_awkward_words() {
        use crate::props::{self, Value};
        let mut yaml = String::new();
        for (k, v) in [("多行", "a\nb"), ("空格", "  pad  "), ("符号", "<&>\"'"), ("制表", "a\tb"), ("空", ""), ("链接", "[[某篇]]")] { yaml = props::set(&yaml, k, &Value::Text(v.into())); }
        yaml = props::set(&yaml, "tags", &Value::List(vec!["a, b".into(), " c ".into()]));
        yaml.push_str("nested:\n  x: 1\n\n  y: 2\n");
        let doc = Document { props: Some(yaml.clone()), ..Default::default() };
        let back = parse(&serialize(&doc)).unwrap();
        let values = |y: &str| props::parse(y).into_iter().map(|p| (p.key, p.value)).collect::<Vec<_>>();
        assert_eq!(values(back.props.as_deref().unwrap()), values(&yaml), "{}", serialize(&doc));
    }

    const SAMPLE: &str = r#"<title>示例 <b>文档</b></title>
<h1 seq="auto">一级标题</h1>
<p>普通 <b>加粗</b> <em>斜体</em> <span text-color="red" background-color="light-yellow">彩色</span> <a href="https://a.com/?x=1&amp;y=2">链接</a> <code>code</code><br/>第二行</p>
<ul>
  <li>一<ul><li>一.一</li></ul></li>
  <li>二</li>
</ul>
<ol><li seq="3">三</li><li>四</li></ol>
<checkbox done="true">完成</checkbox>
<blockquote><p>引用</p></blockquote>
<pre lang="rust" caption="例"><code>fn main() {
    println!("&lt;hi&gt;");
}</code></pre>
<hr/>
<callout emoji="💡" background-color="light-orange" border-color="orange"><p>提示</p></callout>
<grid><column width-ratio="0.5"><p>左</p></column><column width-ratio="0.5"><p>右</p></column></grid>
<table><colgroup><col width="120"/><col width="80"/></colgroup><thead><tr><th background-color="light-gray"><p>A</p></th><th><p>B</p></th></tr></thead><tbody><tr><td><p>1</p></td><td><p>2</p></td></tr></tbody></table>
<img href="https://x/y.png" width="300" caption="图"/>
<whiteboard type="blank"></whiteboard>
<p>公式 <latex>E=mc^2</latex> 与 <cite type="user" user-id="ou_1"/></p>
"#;

    #[test]
    fn icon_and_cover_round_trip() {
        let x = "<title icon=\"🐱\" cover=\"/a/b &amp; c.jpg\" cover-y=\"0.125\">T</title>\n<p>x</p>\n";
        let doc = parse(x).unwrap();
        assert_eq!(doc.icon.as_deref(), Some("🐱"));
        assert_eq!(doc.cover, Some(Cover { src: "/a/b & c.jpg".into(), x: 0., y: 0.125 }));
        assert_eq!(serialize(&doc), x);
        assert_eq!(serialize(&parse("<title>T</title>").unwrap()), "<title>T</title>\n<p></p>\n");
    }

    #[test]
    fn parse_sample() {
        let doc = parse(SAMPLE).unwrap();
        assert_eq!(doc.title.text, "示例 文档");
        let kinds: Vec<String> = doc.blocks.iter().map(|b| format!("{:?}", std::mem::discriminant(&b.kind))).collect();
        assert_eq!(doc.blocks.len(), 16, "{kinds:?}");
        let p = &doc.blocks[1];
        assert_eq!(p.text.text, "普通 加粗 斜体 彩色 链接 code\n第二行");
        assert!(matches!(doc.blocks[2].kind, BlockKind::Bullet));
        assert_eq!(doc.blocks[2].children.len(), 1);
        assert!(matches!(doc.blocks[4].kind, BlockKind::Ordered { seq: Some(3) }));
        assert!(matches!(doc.blocks[6].kind, BlockKind::Todo { done: true }));
        if let BlockKind::Code { lang, .. } = &doc.blocks[8].kind {
            assert_eq!(lang, "Rust");
        }
        assert!(doc.blocks[8].text.text.contains("println!(\"<hi>\");"));
        if let BlockKind::Table(t) = &doc.blocks[12].kind {
            assert_eq!(t.header_rows, 1);
            assert_eq!(t.col_widths, vec![120.0, 80.0]);
        } else {
            panic!("table expected");
        }
    }

    #[test]
    fn nested_text_children_and_folds_round_trip() {
        let src = "<title>T</title><p folded=\"true\">p<p>child</p></p><h2>h<ul><li>x</li></ul></h2><ul><li folded=\"true\">a<ul><li>b</li></ul></li></ul><checkbox done=\"false\" folded=\"true\">t<p>c</p></checkbox>";
        let doc = parse(src).unwrap();
        assert_eq!(doc.blocks.len(), 4);
        assert!(doc.blocks.iter().all(|b| !b.children.is_empty()));
        assert_eq!(doc.blocks.iter().map(|b| b.folded).collect::<Vec<_>>(), vec![true, false, true, true]);
        let xml = serialize(&doc);
        assert!(xml.contains("<p folded=\"true\">p\n  <p>child</p>\n</p>") || xml.contains("<p folded=\"true\">p<p>child</p></p>"), "{xml}");
        assert_eq!(serialize(&parse(&xml).unwrap()), xml);
    }

    #[test]
    fn block_background_round_trips() {
        let src = "<title>T</title><p background-color=\"light-blue\">p</p><ul><li background-color=\"light-red\">a</li></ul><blockquote background-color=\"light-gray\"><p>q</p></blockquote><hr background-color=\"light-red\"/>";
        let doc = parse(src).unwrap();
        let bgs: Vec<_> = doc.blocks.iter().map(|b| b.bg.as_ref().map(|c| c.0.clone())).collect();
        assert_eq!(bgs, vec![Some("light-blue".into()), Some("light-red".into()), Some("light-gray".into()), None]);
        let xml = serialize(&doc);
        assert!(xml.contains("<p background-color=\"light-blue\">p</p>"), "{xml}");
        assert!(xml.contains("<blockquote background-color=\"light-gray\">"), "{xml}");
        assert_eq!(serialize(&parse(&xml).unwrap()), xml);
    }

    #[test]
    #[ignore]
    fn parse_and_serialize_speed() {
        let path = std::env::var("FDL_PERF_DOC").expect("FDL_PERF_DOC");
        let xml = crate::vfs::read_to_string(path).unwrap();
        let t = web_time::Instant::now();
        let doc = parse(&xml).unwrap();
        let parsed = t.elapsed();
        let t = web_time::Instant::now();
        let out = serialize(&doc);
        let serialized = t.elapsed();
        let t = web_time::Instant::now();
        let copy = doc.clone();
        let cloned = t.elapsed();
        eprintln!("{} bytes: parse {parsed:?}, serialize {serialized:?}, clone {cloned:?}", out.len());
        drop(copy);
    }

    #[test]
    fn cell_content_keeps_its_newlines() {
        let src = "<title>T</title><table><colgroup><col width=\"100\"/></colgroup><tbody><tr><td><pre lang=\"rust\"><code>fn a() {\n    1\n}</code></pre><p>x<br/>y</p><chat_card id=\"c\">a\nb</chat_card></td></tr></tbody></table><pre lang=\"rust\"><code>top\nlevel</code></pre>";
        let doc = parse(src).unwrap();
        let xml = serialize(&doc);
        let doc2 = parse(&xml).unwrap();
        let BlockKind::Table(t) = &doc2.blocks[0].kind else { panic!("{xml}") };
        let cell = &t.rows[0][0].blocks;
        assert_eq!(cell[0].text.text, "fn a() {\n    1\n}", "{xml}");
        assert_eq!(cell[1].text.text, "x\ny", "{xml}");
        assert!(matches!(&cell[2].kind, BlockKind::Raw { xml, .. } if xml.contains("a\nb")), "{xml}");
        assert!(xml.contains("<code>top\nlevel</code>"), "{xml}");
        assert_eq!(serialize(&doc2), xml);
    }

    #[test]
    fn round_trip_is_stable() {
        let doc = parse(SAMPLE).unwrap();
        let xml = serialize(&doc);
        let doc2 = parse(&xml).unwrap();
        let xml2 = serialize(&doc2);
        assert_eq!(xml, xml2);
        assert_eq!(doc.plain_text(), doc2.plain_text());
        assert!(xml.contains("<latex>E=mc^2</latex>"));
        assert!(xml.contains("<cite type=\"user\" user-id=\"ou_1\"/>"));
        assert!(xml.contains("<whiteboard type=\"blank\"/>"));
        assert!(xml.contains("<span text-color=\"red\" background-color=\"light-yellow\">彩色</span>"));
    }

    fn reread(o: &Inline) -> InlineKind {
        let doc = parse(&format!("<title>T</title><p>{}</p>", o.xml)).unwrap();
        doc.blocks[0].text.runs[0].marks.inline.clone().unwrap().kind
    }

    #[test]
    fn equations_are_single_objects() {
        let doc = parse("<title>T</title><p>a<latex>x&lt;1</latex><latex>x&lt;1</latex>b</p>").unwrap();
        let t = &doc.blocks[0].text;
        assert_eq!(t.text, "a\u{fffc}\u{fffc}b");
        let (_, m) = t.spans().nth(1).unwrap();
        assert_eq!(m.inline.as_ref().unwrap().equation(), Some("x<1"));
        assert!(serialize(&doc).contains("a<latex>x&lt;1</latex><latex>x&lt;1</latex>b"));
        assert_eq!(reread(&to_inline(InlineKind::Equation("a&b<c>".into()))), InlineKind::Equation("a&b<c>".into()));
        assert_eq!(doc.plain_text(), "ax<1x<1b");
    }

    #[test]
    fn buttons_are_inline_objects() {
        let doc = parse("<title>T</title><p>a<button action=\"OpenLink\" src=\"https://x.cn/?a=1&amp;b\" background-color=\"deep-red\">去 &lt;看&gt;</button>b</p><button action=\"DuplicatePage\">复制</button>").unwrap();
        assert_eq!(doc.blocks.len(), 2);
        let t = &doc.blocks[0].text;
        assert_eq!(t.text, "a\u{fffc}b");
        let (_, m) = t.spans().nth(1).unwrap();
        let b = m.inline.as_ref().unwrap().button().unwrap().clone();
        assert_eq!((b.text.as_str(), b.action, b.src.as_str(), b.color.as_str()), ("去 <看>", ButtonAction::OpenLink, "https://x.cn/?a=1&b", "deep-red"));
        assert_eq!(reread(&to_inline(InlineKind::Button(b.clone()))), InlineKind::Button(b));
        let (_, m) = doc.blocks[1].text.spans().next().unwrap();
        assert_eq!(m.inline.as_ref().unwrap().button().unwrap().action, ButtonAction::DuplicatePage);
        let xml = serialize(&doc);
        assert_eq!(serialize(&parse(&xml).unwrap()), xml);
    }

    #[test]
    fn doc_links_round_trip() {
        let doc = parse("<title>T</title><p>见 <cite type=\"doc\" doc-id=\"abc\" file-type=\"docx\">A &amp; B</cite></p>").unwrap();
        let (_, m) = doc.blocks[0].text.spans().find(|(_, m)| m.inline.is_some()).unwrap();
        let l = m.inline.as_ref().unwrap().doc_link().unwrap().clone();
        assert_eq!(l, InlineDocLink { id: "abc".into(), title: "A & B".into() });
        assert_eq!(reread(&to_inline(InlineKind::DocLink(l.clone()))), InlineKind::DocLink(l));
        assert!(serialize(&doc).contains("<cite type=\"doc\" doc-id=\"abc\" file-type=\"docx\">A &amp; B</cite>"));
        let x = format!("<title>T</title>\n<p>见 {}</p>\n", doc_link_href_xml("../工作/周 报.xml", "A & B"));
        let doc = parse(&x).unwrap();
        let (_, m) = doc.blocks[0].text.spans().find(|(_, m)| m.inline.is_some()).unwrap();
        assert_eq!(m.inline.as_ref().unwrap().doc_link().unwrap().id, "../工作/周 报.xml");
        assert_eq!(doc_link_href(&m.inline.as_ref().unwrap().xml).as_deref(), Some("../工作/周 报.xml"));
        assert_eq!(serialize(&doc), x);
    }

    #[test]
    fn heading_links_round_trip() {
        let x = "<title>T</title>\n<h2>第 3 节</h2>\n<p>见<a href=\"#第-3-节\">第 3 节</a></p>\n";
        let doc = parse(x).unwrap();
        let link = doc.blocks[1].text.spans().find_map(|(_, m)| m.link.clone());
        assert_eq!(link.as_deref(), Some("#第-3-节"));
        assert_eq!(crate::markdown::find_heading(&doc, "#第-3-节"), Some(doc.blocks[0].id));
        assert_eq!(serialize(&doc), x);
    }

    #[test]
    fn code_line_numbers_round_trip() {
        let x = "<title>T</title>\n<pre lang=\"rust\" line-numbers=\"false\"><code>a</code></pre>\n<pre lang=\"rust\"><code>b</code></pre>\n";
        let doc = parse(x).unwrap();
        let lines: Vec<bool> = doc.blocks.iter().map(|b| matches!(b.kind, BlockKind::Code { lines: true, .. })).collect();
        assert_eq!(lines, vec![false, true]);
        assert_eq!(serialize(&parse(&serialize(&doc)).unwrap()), serialize(&doc));
        assert!(serialize(&doc).contains("<pre lang=\"rust\" line-numbers=\"false\"><code>a</code></pre>"));
    }

    #[test]
    fn reminders_round_trip() {
        let doc = parse("<title>T</title><p>交付 <time expire-time=\"1761200000000\" notify-time=\"1761199700000\" should-notify=\"false\">x</time> 前</p>").unwrap();
        let (_, m) = doc.blocks[0].text.spans().find(|(_, m)| m.inline.is_some()).unwrap();
        let r = *m.inline.as_ref().unwrap().reminder().unwrap();
        assert_eq!((r.expire, r.notify, r.should_notify), (1761200000000, 1761199700000, false));
        assert_eq!(reread(&to_inline(InlineKind::Reminder(r))), InlineKind::Reminder(r));
        let w = to_inline(InlineKind::Reminder(InlineReminder { whole_day: true, should_notify: true, ..r }));
        assert!(w.xml.contains("is-whole-day=\"true\""));
        assert_eq!(reread(&w), w.kind);
        let xml = serialize(&doc);
        assert_eq!(serialize(&parse(&xml).unwrap()), xml);
    }

    #[test]
    fn adjacent_runs_share_wrappers() {
        let xml = "<title>T</title><p><span text-color=\"red\">a <b>b</b> <a href=\"https://x\">c</a></span><b>d<em>e</em></b></p>";
        let out = serialize(&parse(xml).unwrap());
        assert!(out.contains("<p><span text-color=\"red\">a <b>b</b> <a href=\"https://x\">c</a></span><b>d<em>e</em></b></p>"), "{out}");
    }

    #[test]
    fn table_spans_and_header_column() {
        let x = "<title>T</title>\n<table>\n  <colgroup><col width=\"120\"/><col width=\"100\"/><col width=\"100\"/></colgroup>\n  <thead>\n    <tr><th colspan=\"2\"><p>a</p></th><th><p>c</p></th></tr>\n  </thead>\n  <tbody>\n    <tr><th rowspan=\"2\"><p>d</p></th><td><p>e</p></td><td><p>f</p></td></tr>\n    <tr><td><p>h</p></td><td><p>i</p></td></tr>\n  </tbody>\n</table>\n";
        let doc = parse(x).unwrap();
        let BlockKind::Table(t) = &doc.blocks[0].kind else { panic!() };
        assert_eq!((t.header_rows, t.header_col, t.ncols()), (1, true, 3));
        assert!(t.rows[0][1].is_covered() && t.rows[2][0].is_covered());
        assert_eq!(t.rows[2][1].blocks[0].text.text, "h");
        let out = serialize(&doc);
        assert!(out.contains("<tr><th rowspan=\"2\"><p>d</p></th><td><p>e</p></td><td><p>f</p></td></tr>"), "{out}");
        assert!(out.contains("<tr><th colspan=\"2\"><p>a</p></th><th><p>c</p></th></tr>"), "{out}");
        let again = parse(&out).unwrap();
        let BlockKind::Table(t2) = &again.blocks[0].kind else { panic!() };
        assert_eq!((t2.header_rows, t2.header_col, t2.rows.len()), (1, true, 3));
    }

    #[test]
    fn a_header_column_alone_is_not_read_as_a_header_row() {
        for x in [
            "<title>T</title>\n<table>\n  <colgroup><col width=\"100\"/></colgroup>\n  <tbody>\n    <tr><th><p>a</p></th></tr>\n    <tr><th><p>b</p></th></tr>\n  </tbody>\n</table>\n",
            "<title>T</title>\n<table>\n  <colgroup><col width=\"100\"/><col width=\"100\"/></colgroup>\n  <tbody>\n    <tr><th colspan=\"2\"><p>a</p></th></tr>\n    <tr><th><p>b</p></th><td><p>c</p></td></tr>\n  </tbody>\n</table>\n",
        ] {
            let doc = parse(x).unwrap();
            let BlockKind::Table(t) = &doc.blocks[0].kind else { panic!() };
            assert_eq!((t.header_rows, t.header_col), (0, true), "{x}");
            assert_eq!(serialize(&doc), x);
        }
        for (x, want) in [("<title>T</title><table><tr><th><p>h</p></th></tr><tr><td><p>b</p></td></tr></table>", (1, false)),
            ("<title>T</title><table><tr><th><p>h</p></th><th><p>i</p></th></tr><tr><th><p>b</p></th><td><p>c</p></td></tr></table>", (1, true))] {
            let BlockKind::Table(t) = &parse(x).unwrap().blocks[0].kind else { panic!() };
            assert_eq!((t.header_rows, t.header_col), want, "{x}");
        }
    }

    #[test]
    fn table_caption_round_trips() {
        let x = "<title>T</title>\n<table caption=\"轴承材料 &amp; 性能\">\n  <colgroup><col width=\"120\"/></colgroup>\n  <tbody>\n    <tr><td><p>a</p></td></tr>\n  </tbody>\n</table>\n";
        let doc = parse(x).unwrap();
        let BlockKind::Table(t) = &doc.blocks[0].kind else { panic!() };
        assert_eq!(t.caption.as_deref(), Some("轴承材料 & 性能"));
        let out = serialize(&doc);
        assert!(out.contains("<table caption=\"轴承材料 &amp; 性能\">"), "{out}");
        let again = parse(&out).unwrap();
        let BlockKind::Table(t2) = &again.blocks[0].kind else { panic!() };
        assert_eq!(t2.caption.as_deref(), Some("轴承材料 & 性能"));
        let plain = parse("<title>T</title><table><tbody><tr><td><p>a</p></td></tr></tbody></table>").unwrap();
        assert!(!serialize(&plain).contains("caption="));
        let blank = parse("<title>T</title><table caption=\"\"><tbody><tr><td><p>a</p></td></tr></tbody></table>").unwrap();
        let BlockKind::Table(t3) = &blank.blocks[0].kind else { panic!() };
        assert_eq!(t3.caption, None);
        assert!(!serialize(&blank).contains("caption="));
    }

    #[test]
    fn files_round_trip() {
        let x = "<title>T</title>\n<figure view-type=\"Preview\" align=\"center\"><source path=\"/a/报告 &amp; 1.docx\" name=\"报告 &amp; 1.docx\"/></figure>\n<figure view-type=\"Card\"><source token=\"boxcnX\" name=\"b.zip\"/></figure>\n<p>见 <source path=\"/a/c.pdf\" name=\"c.pdf\"/> 附件</p>\n";
        let doc = parse(x).unwrap();
        let BlockKind::File(f) = &doc.blocks[0].kind else { panic!("file expected") };
        assert_eq!((f.src.as_str(), f.name.as_str(), f.view), ("/a/报告 & 1.docx", "报告 & 1.docx", FileView::Preview));
        assert_eq!(doc.blocks[0].align, Align::Center);
        let BlockKind::File(f) = &doc.blocks[1].kind else { panic!("file expected") };
        assert_eq!((f.src_kind.as_str(), f.view), ("token", FileView::Card));
        let (_, m) = doc.blocks[2].text.spans().find(|(_, m)| m.inline.is_some()).unwrap();
        assert_eq!(m.inline.as_ref().unwrap().file().unwrap().name, "c.pdf");
        assert_eq!(serialize(&doc), x);
        let doc = parse("<title>T</title><source path=\"/x/y.mp4\"/>").unwrap();
        let BlockKind::File(f) = &doc.blocks[0].kind else { panic!("file expected") };
        assert_eq!((f.name.as_str(), f.view), ("y.mp4", FileView::Card));
    }

    #[test]
    fn marks_on_an_inline_object_are_written() {
        let x = "<title></title>\n<p><b>a<latex>x^2</latex></b><a href=\"https://a.com\"><span text-color=\"red\"><footnote-ref id=\"1\"/></span></a></p>\n";
        let doc = parse(x).unwrap();
        let ms: Vec<_> = doc.blocks[0].text.runs.iter().map(|r| (r.marks.bold, r.marks.link.is_some(), r.marks.inline.is_some())).collect();
        assert_eq!(ms, [(true, false, false), (true, false, true), (false, true, true)]);
        assert_eq!(serialize(&doc), x.replace("<a href=\"https://a.com\"><span text-color=\"red\">", "<span text-color=\"red\"><a href=\"https://a.com\">").replace("</span></a>", "</a></span>"));
    }

    #[test]
    fn a_header_cell_merged_into_the_body_is_not_a_header_column() {
        let x = "<title></title><table><thead><tr><th rowspan=\"2\"><p>a</p></th><th><p>b</p></th></tr></thead><tbody><tr><td><p>c</p></td></tr><tr><td><p>d</p></td><td><p>e</p></td></tr></tbody></table>";
        let BlockKind::Table(t) = &parse(x).unwrap().blocks[0].kind else { panic!() };
        assert_eq!((t.header_rows, t.header_col), (1, false));
        let with_col = x.replace("<td><p>d", "<th><p>d").replace("d</p></td>", "d</p></th>");
        let BlockKind::Table(t) = &parse(&with_col).unwrap().blocks[0].kind else { panic!() };
        assert_eq!((t.header_rows, t.header_col), (1, true));
    }

    #[test]
    fn unknown_vertical_align_is_not_read() {
        let cell = |v: &str| {
            let doc = parse(&format!("<title>T</title><table><tbody><tr><td vertical-align=\"{v}\"><p>x</p></td></tr></tbody></table>")).unwrap();
            let BlockKind::Table(t) = &doc.blocks[0].kind else { panic!("table expected") };
            t.rows[0][0].valign.clone()
        };
        for v in ["top", "center", "middle", "bottom"] { assert_eq!(cell(v).as_deref(), Some(v)); }
        for v in ["x;background:url(//e.x)", "middle&quot; onclick=&quot;x", "Middle", ""] { assert_eq!(cell(v), None, "{v}"); }
    }

    #[test]
    fn justify_alignment_round_trips_and_unknown_values_read_as_left() {
        let doc = parse("<title>T</title><p align=\"justify\">两端对齐</p>").unwrap();
        assert_eq!(doc.blocks[0].align, Align::Justify);
        let out = serialize(&doc);
        assert!(out.contains("<p align=\"justify\">"), "{out}");
        let unknown = parse("<title>T</title><p align=\"middle\">两端对齐</p>").unwrap();
        assert_eq!(unknown.blocks[0].align, Align::Left);
        assert!(!serialize(&unknown).contains("middle"));
    }

    #[test]
    fn fixture_round_trips() {
        let x = include_str!("../tests/fixtures/all-blocks.xml");
        let doc = parse(x).unwrap();
        assert_eq!(serialize(&doc), x);
        assert!(doc.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Board(bd) if bd.elements.len() == 3 && bd.height == 360.)));
        assert!(doc.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Raw { tag, .. } if tag == "whiteboard")), "a 飞书 board stays as it came");
        assert!(doc.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Code { .. }) && b.folded && b.text.text == "被折叠的代码"));
        let mermaid: Vec<bool> = doc.blocks.iter().filter_map(|b| match &b.kind { BlockKind::Code { lang, show_code, .. } if lang == "Mermaid" => Some(*show_code), _ => None }).collect();
        assert_eq!(mermaid, [false, true], "Mermaid blocks: the diagram by default, `view=\"code\"` for the source");
        assert!(doc.blocks.iter().any(|b| b.text.spans().any(|(_, m)| m.inline.as_ref().and_then(|i| i.footnote()) == Some("1"))), "a footnote reference");
        let text = doc.plain_text();
        for s in ["被折叠的段落", "尾随空格 \n", "\n \n", "fn main() {\n    println!(\"<hi> & 'q'\");\n\n}", "a = 1\nb = 2", "\\frac{1}{2}", "空项下的段落", "画板 <&>"] {
            assert!(text.contains(s), "{s:?} missing from {text:?}");
        }
    }

    #[test]
    fn fixture_covers_every_block_and_inline_kind() {
        let doc = parse(include_str!("../tests/fixtures/all-blocks.xml")).unwrap();
        let mut blocks = std::collections::HashSet::new();
        let mut inlines = std::collections::HashSet::new();
        fn walk(bs: &[Block], blocks: &mut std::collections::HashSet<&'static str>, inlines: &mut std::collections::HashSet<&'static str>) {
            for b in bs {
                let bk = match &b.kind {
                    BlockKind::Text => "Text",
                    BlockKind::Heading { .. } => "Heading",
                    BlockKind::Bullet => "Bullet",
                    BlockKind::Ordered { .. } => "Ordered",
                    BlockKind::Todo { .. } => "Todo",
                    BlockKind::Code { .. } => "Code",
                    BlockKind::Quote => "Quote",
                    BlockKind::Callout { .. } => "Callout",
                    BlockKind::Divider => "Divider",
                    BlockKind::Image { .. } => "Image",
                    BlockKind::Table(_) => "Table",
                    BlockKind::Grid => "Grid",
                    BlockKind::Column { .. } => "Column",
                    BlockKind::SubPageList => "SubPageList",
                    BlockKind::Countdown(_) => "Countdown",
                    BlockKind::File(_) => "File",
                    BlockKind::Board(_) => "Board",
                    BlockKind::DataTable(_) => "DataTable",
                    BlockKind::Raw { .. } => "Raw",
                };
                blocks.insert(bk);
                for (_, m) in b.text.spans() {
                    if let Some(obj) = &m.inline {
                        let ik = match &obj.kind {
                            InlineKind::Equation(_) => "Equation",
                            InlineKind::File(_) => "File",
                            InlineKind::Button(_) => "Button",
                            InlineKind::Reminder(_) => "Reminder",
                            InlineKind::DocLink(_) => "DocLink",
                            InlineKind::Footnote(_) => "Footnote",
                            InlineKind::Other { .. } => "Other",
                        };
                        inlines.insert(ik);
                    }
                }
                walk(&b.children, blocks, inlines);
                if let BlockKind::Table(t) = &b.kind {
                    for cell in t.rows.iter().flatten() {
                        if !cell.is_covered() {
                            walk(&cell.blocks, blocks, inlines);
                        }
                    }
                }
            }
        }
        walk(&doc.blocks, &mut blocks, &mut inlines);
        assert_eq!(blocks.len(), 19, "missing BlockKind variants in all-blocks.xml: {blocks:?}");
        assert_eq!(inlines.len(), 7, "missing InlineKind variants in all-blocks.xml: {inlines:?}");
    }

    #[test]
    fn indented_cells_from_older_versions() {
        let doc = parse("<table><tbody><tr><td><ul>  <li>a    <p>b</p>  </li></ul><p>c  <p>d</p></p></td></tr></tbody></table>").unwrap();
        let x = serialize(&doc);
        assert!(x.contains("<td><ul><li>a<p>b</p></li></ul><p>c<p>d</p></p></td>"), "{x}");
    }

    #[test]
    fn annotations_round_trip_in_docxml() {
        for kind in AnnotationKind::ALL {
            let src = format!("<title>T</title>\n<p>a <span annotation=\"{}\" annotation-color=\"red\"><b>hi</b> there</span> b</p>\n", kind.as_str());
            let d = parse(&src).unwrap();
            let xml = serialize(&d);
            assert_eq!(xml, src, "kind={kind:?}");
            let d2 = parse(&xml).unwrap();
            assert_eq!(serialize(&d2), src);
        }
        let plain = "<title>T</title>\n<p><span annotation=\"circle\">重点</span></p>\n";
        let d = parse(plain).unwrap();
        assert_eq!(serialize(&d), plain);
        let ann = d.blocks[0].text.runs[0].marks.annotation.as_ref().unwrap();
        assert_eq!(ann.kind, AnnotationKind::Circle);
        assert_eq!(ann.color, None);
        assert_eq!(ann.resolved_color(), "blue");
    }

    #[test]
    fn embed_doc_figure_round_trips_in_docxml() {
        let src = "<title>Host</title>\n<figure view-type=\"Preview\" height=\"420\"><cite type=\"doc\" href=\"notes/plan.md\" wiki=\"![[plan]]\">Q4 Plan &amp; Goals</cite></figure>\n<figure view-type=\"Card\"><cite type=\"doc\" href=\"boards/arch.excalidraw\"/></figure>\n";
        let doc = parse(src).unwrap();
        assert_eq!(doc.blocks.len(), 2);
        let first = doc.blocks[0].as_embed().expect("preview embed");
        assert_eq!(first.target, "notes/plan.md");
        assert_eq!(first.view, EmbedView::Preview);
        assert_eq!(first.height, Some(420.));
        assert_eq!(first.title.as_deref(), Some("Q4 Plan & Goals"));
        assert_eq!(first.raw_wiki.as_deref(), Some("![[plan]]"));
        let second = doc.blocks[1].as_embed().expect("card embed");
        assert_eq!(second.target, "boards/arch.excalidraw");
        assert_eq!(second.view, EmbedView::Card);
        assert_eq!(second.height, None);
        assert_eq!(second.title, None);
        let out = serialize(&doc);
        assert_eq!(out, src);
        let again = parse(&out).unwrap();
        assert_eq!(again.blocks[0].as_embed(), Some(first));
        assert_eq!(again.blocks[1].as_embed(), Some(second));
        let (summary_text, summary_link) = raw_summary(&serialize_embed_xml(&doc.blocks[0].as_embed().unwrap()));
        assert_eq!(summary_text, "Q4 Plan & Goals");
        assert_eq!(summary_link.as_deref(), Some("notes/plan.md"));

        let empty_cite = parse("<title>T</title>\n<figure><cite type=\"doc\"/></figure>\n<figure view-type=\"Card\"><cite type=\"doc\" href=\"   \"/></figure>\n").unwrap();
        assert_eq!(empty_cite.blocks.len(), 2);
        assert!(empty_cite.blocks.iter().all(|b| matches!(b.kind, BlockKind::Raw { .. }) && b.as_embed().is_none()));
    }

    #[test]
    fn image_row_round_trips_in_docxml() {
        let items = vec![
            ImageItem { src_kind: "src".into(), src: ".assets/a.png".into(), width: Some(300.), height: None, caption: Some("One".into()), crop: None, share: None, align: Align::Left },
            ImageItem { src_kind: "src".into(), src: ".assets/b.png".into(), width: None, height: None, caption: Some("Two & More".into()), crop: Some([0.1, 0.1, 0.9, 0.9]), share: None, align: Align::Center },
            ImageItem { src_kind: "src".into(), src: ".assets/c.png".into(), width: None, height: Some(200.), caption: None, crop: None, share: None, align: Align::Right },
        ];
        let row = ImageRow::new(items, vec![0.2, 0.5, 0.3]).unwrap();
        let xml = serialize_image_row_xml(&row);
        assert!(xml.starts_with("<image-row>\n"), "{xml}");
        let parsed_row = parse_image_row_xml(&xml).expect("parse image-row xml");
        assert_eq!(parsed_row.items.len(), 3);
        assert!((parsed_row.ratios[0] - 0.2).abs() < 1e-4);
        assert!((parsed_row.ratios[1] - 0.5).abs() < 1e-4);
        assert!((parsed_row.ratios[2] - 0.3).abs() < 1e-4);
        assert_eq!(parsed_row.items[0].caption.as_deref(), Some("One"));
        assert_eq!(parsed_row.items[1].caption.as_deref(), Some("Two & More"));
        assert_eq!(parsed_row.items[1].crop, Some([0.1, 0.1, 0.9, 0.9]));
        assert_eq!(parsed_row.items[2].align, Align::Right);

        let full = format!("<title>Gallery</title>\n{xml}");
        let doc = parse(&full).unwrap();
        assert_eq!(doc.blocks.len(), 1);
        let row2 = doc.blocks[0].as_image_row().expect("doc image row");
        assert_eq!(row2.items.len(), 3);
        let re = parse(&serialize(&doc)).unwrap();
        assert_eq!(re.blocks[0].as_image_row().unwrap().items.len(), 3);

        let solo = parse("<title>Solo</title>\n<image-row><img src=\"only.png\"/></image-row>\n").unwrap();
        assert!(matches!(&solo.blocks[0].kind, BlockKind::Image { src, .. } if src == "only.png"));

        let six = "<title>Six</title>\n<image-row><img src=\"1.png\"/><img src=\"2.png\"/><img src=\"3.png\"/><img src=\"4.png\"/><img src=\"5.png\"/><img src=\"6.png\"/></image-row>\n";
        let doc6 = parse(six).unwrap();
        assert_eq!(doc6.blocks.len(), 2);
        assert_eq!(doc6.blocks[0].as_image_row().unwrap().items.len(), 5);
        assert!(matches!(&doc6.blocks[1].kind, BlockKind::Image { src, .. } if src == "6.png"));
    }

    #[test]
    fn parse_caps_extreme_xml_depth_and_table_spans() {
        let mut deep = String::from("<title>Deep</title>\n");
        for _ in 0..200 {
            deep.push_str("<quote>");
        }
        deep.push_str("<p>leaf</p>");
        for _ in 0..200 {
            deep.push_str("</quote>");
        }
        assert!(parse(&deep).is_err());

        let bomb = "<title>Bomb</title>\n<table><colgroup><col span=\"999999999\" width=\"100\"/></colgroup><tr><td colspan=\"999999\"><p>a</p></td></tr></table>\n";
        let doc = parse(bomb).unwrap();
        if let BlockKind::Table(t) = &doc.blocks[0].kind {
            assert!(t.col_widths.len() <= MAX_TABLE_COLS);
            assert!((t.rows[0][0].colspan as usize) <= MAX_TABLE_SPAN);
        } else {
            panic!("expected table block");
        }
    }

    #[test]
    #[ignore]
    fn library_round_trips() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in crate::vfs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) { continue; }
                if path.is_dir() { walk(&path, out); } else if path.extension().is_some_and(|x| x == "xml") { out.push(path); }
            }
        }
        let dir = std::env::var("FDL_ROUNDTRIP_DIR").expect("FDL_ROUNDTRIP_DIR");
        let mut files = vec![];
        walk(std::path::Path::new(&dir), &mut files);
        assert!(!files.is_empty(), "no documents under {dir}");
        for path in files {
            let src = crate::vfs::read_to_string(&path).unwrap();
            let doc = parse(&src).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let x = serialize(&doc);
            let again = parse(&x).unwrap();
            assert_eq!(serialize(&again), x, "{} is not stable", path.display());
            assert_eq!(again.plain_text(), doc.plain_text(), "{} lost text", path.display());
        }
    }
}
