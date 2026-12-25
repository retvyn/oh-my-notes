use fdl_core::model::{Block, BlockId, BlockKind, Document, InlineDocLink, InlineKind, Marks, RichText};
use serde_json::{Value, json};

use crate::fail::{R, fail};

pub use fdl_core::block_ref::{Item, cell_blocks, fingerprint, items, kind_name, pin, pin_of, text_of};

pub fn id_of(id: BlockId) -> String { format!("b{}", id.0) }

pub fn path_of(doc: &Document, id: BlockId) -> Option<Vec<usize>> {
    items(doc).into_iter().find(|it| it.block.id == id).map(|it| it.path)
}

pub fn find(doc: &Document, id: BlockId) -> Option<&Block> {
    items(doc).into_iter().find(|it| it.block.id == id).map(|it| it.block)
}

pub fn parse_kind(s: &str) -> Option<BlockKind> {
    Some(match s {
        "text" | "p" => BlockKind::Text,
        "bullet" => BlockKind::Bullet,
        "ordered" => BlockKind::Ordered { seq: None },
        "todo" => BlockKind::Todo { done: false },
        "quote" => BlockKind::Quote,
        "code" => BlockKind::Code { lang: String::new(), caption: None, wrap: false, show_code: false, raw: false, lines: true },
        h if h.len() == 2 && h.starts_with('h') => match h[1..].parse::<u8>() { Ok(l @ 1..=9) => BlockKind::Heading { level: l, seq_auto: false }, _ => return None },
        _ => return None,
    })
}

pub fn wiki_links(doc: &Document) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for it in items(doc) {
        for (_, m) in it.block.text.spans() {
            if let Some(w) = m.link.as_deref().and_then(|l| l.strip_prefix("ohmynote-wiki:")) {
                let target = w.split('|').next().unwrap_or(w).split('#').next().unwrap_or(w).trim().to_string();
                if !out.iter().any(|(t, _)| t == &target) { out.push((target, text_of(it.block))); }
            }
        }
    }
    out
}

pub fn heading_level(b: &Block) -> Option<u8> { if let BlockKind::Heading { level, .. } = b.kind { Some(level) } else { None } }

pub fn block_json(it: &Item) -> Value {
    let b = it.block;
    let mut v = json!({ "ref": pin(it), "id": id_of(b.id), "kind": kind_name(&b.kind), "depth": it.path.len() - 1, "text": text_of(b) });
    match &b.kind {
        BlockKind::Heading { level, seq_auto } => { v["level"] = json!(level); v["seq_auto"] = json!(seq_auto); }
        BlockKind::Todo { done } => { v["done"] = json!(done); }
        BlockKind::Code { lang, .. } if !lang.is_empty() => { v["lang"] = json!(lang); }
        BlockKind::Image { src, .. } => { v["src"] = json!(src); }
        BlockKind::DataTable(t) => { v["src"] = json!(t.src); }
        BlockKind::Table(t) if !t.nowrap.is_empty() => { v["nowrap"] = json!((0..t.ncols()).filter(|&c| t.nowrap(c)).map(|c| c + 1).collect::<Vec<_>>()); }
        _ => {}
    }
    if !b.children.is_empty() { v["children"] = json!(b.children.len()); }
    v
}

pub fn cell_block_json(table_it: &Item, b: &Block, depth: usize, row: usize, col: usize) -> Value {
    let table_pin = pin(table_it);
    let mut v = json!({
        "ref": table_pin,
        "table": table_pin,
        "row": row + 1,
        "col": col + 1,
        "id": id_of(b.id),
        "kind": kind_name(&b.kind),
        "depth": depth,
        "text": text_of(b),
    });
    if let BlockKind::Todo { done } = b.kind {
        v["done"] = json!(done);
    }
    v
}

pub fn resolve(doc: &Document, anchor: &str) -> R<BlockId> {
    let a = anchor.trim();
    let all = items(doc);
    if let Some(n) = a.strip_prefix('b').and_then(|n| n.parse::<u64>().ok()) {
        return all.iter().find(|it| it.block.id.0 == n).map(|it| it.block.id)
            .ok_or_else(|| fail("stale_ref", format!("block {a} is not in this document (ids last only for one `omn run`)")).hint("re-read the document with `omn outline` or `omn blocks` (or blocks()/outline() in `omn run`) for current refs, then re-apply the edit"));
    }
    let bare = a.trim_start_matches('#');
    let (at, fp) = match bare.split_once('~') { Some((p, f)) => (p, Some(f)), None => (bare, None) };
    if !at.is_empty() && at.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
        let path: Vec<usize> = at.split('.').map(|p| p.parse::<usize>().unwrap_or(0)).collect();
        if path.contains(&0) { return Err(fail("bad_ref", format!("{a}: refs count from 1")).hint("#1 is the first block")); }
        let path: Vec<usize> = path.iter().map(|i| i - 1).collect();
        let here = all.iter().find(|it| it.path == path);
        let Some(fp) = fp else {
            return here.map(|it| it.block.id)
                .ok_or_else(|| fail("stale_ref", format!("no block at {a} ({} top-level blocks)", doc.blocks.len())).hint("the document may have changed; re-read it with `omn outline` or `omn blocks` for current refs, then re-apply the edit"));
        };
        if let Some(it) = here.filter(|it| fingerprint(it.block) == fp) { return Ok(it.block.id); }
        let same: Vec<&Item> = all.iter().filter(|it| fingerprint(it.block) == fp).collect();
        if same.len() == 1 { return Ok(same[0].block.id); }
        let stale = fail("stale_ref", match (same.len(), here) {
            (0, Some(it)) => format!("the block at #{at} is no longer the one you read (now: {} {:?})", kind_name(&it.block.kind), clip(&text_of(it.block), 60)),
            (0, None) => format!("no block at #{at} any more, and none like the one you read"),
            (n, _) => format!("{n} blocks match {a}, none at #{at}"),
        });
        return Err(stale.hint("the document changed since you read it: re-read it with `omn outline` or `omn blocks` for current refs, then re-apply the edit"));
    }
    let heads: Vec<&Item> = all.iter().filter(|it| heading_level(it.block).is_some()).collect();
    if let Some(it) = heads.iter().find(|it| text_of(it.block).trim() == bare) { return Ok(it.block.id); }
    let low = bare.to_lowercase();
    let hits: Vec<&&Item> = heads.iter().filter(|it| text_of(it.block).to_lowercase().contains(&low)).collect();
    match hits.len() {
        1 => Ok(hits[0].block.id),
        0 => Err(fail("bad_ref", format!("no block or heading matches {a:?}")).hint("use a ref like #3 or #2.1 from `omn outline`, or a heading's text")),
        _ => Err(fail("ambiguous_ref", format!("{} headings contain {a:?}: {}", hits.len(), hits.iter().map(|it| format!("{} {}", pin(it), text_of(it.block))).collect::<Vec<_>>().join("; "))).hint("use one of the refs")),
    }
}

pub fn clip(s: &str, n: usize) -> String { let s = s.replace('\n', " "); if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s } }

pub fn section(doc: &Document, id: BlockId) -> Vec<BlockId> {
    match path_of(doc, id) { Some(path) => section_at(doc, &path).iter().map(|b| b.id).collect(), None => vec![id] }
}

pub fn section_at<'a>(doc: &'a Document, path: &[usize]) -> &'a [Block] {
    let mut list = &doc.blocks;
    for &i in &path[..path.len() - 1] { list = &list[i].children; }
    let i = path[path.len() - 1];
    let Some(level) = heading_level(&list[i]) else { return &list[i..=i] };
    let end = list[i + 1..].iter().position(|b| heading_level(b).is_some_and(|l| l <= level)).map_or(list.len(), |n| i + 1 + n);
    &list[i..end]
}

pub fn from_markdown(md: &str) -> Vec<Block> {
    let off = fdl_core::paste::Off { file: true, ..Default::default() };
    fdl_core::paste::markdown_to_blocks(md, off)
}

pub fn inline_text(s: &str, code: bool) -> RichText { if code { RichText::plain(s) } else { fdl_core::paste::md_inline(s) } }

pub fn each_block(list: &mut [Block], f: &mut dyn FnMut(&mut Block)) {
    for b in list {
        f(b);
        if let BlockKind::Table(t) = &mut b.kind { for cell in t.rows.iter_mut().flatten() { each_block(&mut cell.blocks, f); } }
        each_block(&mut b.children, f);
    }
}

fn mention(id: String, title: String) -> Marks {
    Marks { inline: Some(fdl_core::docxml::to_inline(InlineKind::DocLink(InlineDocLink { id, title }))), ..Default::default() }
}

pub fn link_mentions(list: &mut [Block], convert: bool, find: &dyn Fn(&str) -> Option<(String, String)>) -> Vec<String> {
    let mut missing = vec![];
    each_block(list, &mut |b| {
        if matches!(b.kind, BlockKind::Code { .. }) || !b.text.runs.iter().any(|r| r.marks.link.is_some()) { return; }
        let mut out = RichText::default();
        let mut last: Option<&str> = None;
        for (r, m) in b.text.spans() {
            let seg = &b.text.text[r];
            let target = m.link.as_deref().and_then(|l| match l.strip_prefix("ohmynote-wiki:") {
                Some(w) => Some((w.split('|').next().unwrap_or(w).trim().to_string(), true)),
                None if !l.contains("://") && !l.starts_with(['#', '?']) && !l.starts_with("mailto:") => Some((fdl_core::markdown::percent_decode(l.trim_start_matches("./")), false)),
                None => None,
            });
            let Some((t, wiki)) = target else { last = None; out.push(seg, m.clone()); continue };
            match find(&t) {
                Some(_) if !convert => out.push(seg, m.clone()),
                Some(_) if last == m.link.as_deref() => {}
                Some((id, title)) => out.push("\u{fffc}", mention(id, title)),
                None => { if wiki && !missing.contains(&t) { missing.push(t); } out.push(seg, m.clone()); }
            }
            last = m.link.as_deref();
        }
        b.text = out;
    });
    missing
}

pub fn mentions_as_wiki(list: &mut [Block], name: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let mut names = vec![];
    each_block(list, &mut |b| {
        if !b.text.text.contains('\u{fffc}') { return; }
        let mut out = RichText::default();
        for (r, m) in b.text.spans() {
            match m.inline.as_ref().and_then(|i| i.doc_link()) {
                Some(l) => for _ in b.text.text[r].chars() {
                    out.push(&format!("\u{e000}{}\u{e001}", names.len()), Marks::default());
                    names.push(name(&l.id).unwrap_or_else(|| l.title.clone()));
                },
                None => out.push(&b.text.text[r], m.clone()),
            }
        }
        b.text = out;
    });
    names
}

pub fn wiki_back(md: &str, names: &[String]) -> String {
    if names.is_empty() { return md.to_string(); }
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(a) = rest.find('\u{e000}') {
        out.push_str(&rest[..a]);
        let after = &rest[a + '\u{e000}'.len_utf8()..];
        match after.find('\u{e001}').and_then(|e| after[..e].parse::<usize>().ok().map(|k| (k, e))) {
            Some((k, e)) if k < names.len() => { out.push_str(&format!("[[{}]]", names[k])); rest = &after[e + '\u{e001}'.len_utf8()..]; }
            _ => { out.push('\u{e000}'); rest = after; }
        }
    }
    out.push_str(rest);
    out
}
