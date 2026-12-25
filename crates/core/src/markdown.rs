use crate::vfs::{PathExt as _, KindExt as _};
use crate::model::*;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Options<'a> {
    pub library_dir: Option<&'a std::path::Path>,
    pub sub_pages: &'a [String],
    pub assets: Option<&'a str>,
    pub in_place: bool,
    pub base: Option<&'a Path>,
    pub name: Option<&'a str>,
    pub copied: Option<&'a std::collections::HashMap<PathBuf, String>>,
    pub original: Option<&'a str>,
    pub absolute: bool,
    pub wiki: Option<(&'a Path, Option<&'a Path>)>,
    pub dir: Option<&'a Path>,
    pub file: bool,
    pub mentions: Option<&'a dyn Fn(&str) -> Option<String>>,
    pub attach: Option<&'a Attach>,
    pub refs: Option<&'a std::collections::HashMap<String, String>>,
    pub out_dir: Option<&'a Path>,
}

pub struct Attach {
    pub vault: PathBuf,
    folder: String,
    wiki: bool,
    format: String,
    lines: bool,
}

impl Attach {
    pub fn of(vault: &Path) -> Attach {
        let set = |k: &str| obsidian_setting(vault, k);
        Attach {
            vault: vault.to_path_buf(),
            folder: set("attachmentFolderPath").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
            wiki: !set("useMarkdownLinks").and_then(|v| v.as_bool()).unwrap_or(false),
            format: set("newLinkFormat").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "shortest".into()),
            lines: !set("strictLineBreaks").and_then(|v| v.as_bool()).unwrap_or(false),
        }
    }

    pub fn folder(&self, dir: &Path) -> PathBuf {
        let f = self.folder.trim().trim_end_matches('/');
        match f.strip_prefix("./") {
            Some(sub) => dir.join(sub),
            None if f == "." => dir.to_path_buf(),
            None => self.vault.join(f.trim_start_matches('/')),
        }
    }

    fn picture(&self, rel: &str, dir: &Path, width: Option<f32>) -> String {
        let abs = crate::paths::resolve(rel, dir);
        let in_vault = abs.strip_prefix(&self.vault).ok().map(|r| r.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
        let path = match (self.format.as_str(), in_vault) {
            ("relative", _) | (_, None) => rel.to_string(),
            ("absolute", Some(v)) => v,
            (_, Some(v)) => {
                let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let others = vault_names(&self.vault).get(&name.to_lowercase()).is_some_and(|all| all.iter().any(|p| p != &abs));
                if others { v } else { name }
            }
        };
        let size = width.map(|w| format!("|{}", w.round())).unwrap_or_default();
        if self.wiki { format!("![[{path}{size}]]") } else { format!("![{size}]({})", path.replace(' ', "%20").replace('(', "%28").replace(')', "%29")) }
    }
}

fn own_name(stem: &str, image: bool) -> Option<String> {
    let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    match stem.split_at_checked(9) {
        Some((head, rest)) if head.ends_with('-') && hex(head) && !rest.is_empty() && !(stem.len() == 36 && hex(stem)) => Some(rest.to_string()),
        _ if image => None,
        _ => Some(stem.to_string()),
    }
}

fn pasted_name(src: &Path) -> String {
    let secs = crate::vfs::metadata(src).ok().and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok()).map_or_else(crate::time::now, |d| d.as_secs());
    let (y, mo, d, h, mi) = crate::time::civil(secs);
    let sec = (secs as i64 + crate::time::local_offset()).rem_euclid(60);
    format!("Pasted image {y:04}{mo:02}{d:02}{h:02}{mi:02}{sec:02}")
}

pub struct Export {
    pub missing: usize,
    pub text: String,
    pub files: Vec<(PathBuf, String)>,
    pub generated: Vec<(String, String)>,
}

#[cfg(test)]
pub fn to_markdown(doc: &Document) -> String {
    export(doc, &Options { assets: Some("assets"), ..Default::default() }).text
}

pub fn export(doc: &Document, opts: &Options) -> Export {
    let mut w = Writer { opts, files: vec![], generated: vec![], missing: 0, nest: None };
    let pieces = w.pieces(&doc.blocks);
    let title = doc.title.text.trim();
    let has_title = !title.is_empty() && !opts.in_place;
    let cap: usize = pieces.iter().map(|p| p.sep.len() + p.text.len()).sum::<usize>() + if has_title { title.len() + 8 } else { 0 } + 1;
    let mut out = String::with_capacity(cap);
    if has_title {
        out.push_str("# ");
        escape_in_into(title, 0..title.len(), &mut out);
        out.push_str("\n\n");
    }
    for p in &pieces {
        out.push_str(p.sep);
        out.push_str(&p.text);
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    Export { text: not_front_matter(out), files: w.files, generated: w.generated, missing: w.missing }
}

fn not_front_matter(text: String) -> String {
    match text.strip_prefix("---\n").filter(|_| !front_matter(&text).0.is_empty()) {
        Some(rest) => format!("***\n{rest}"),
        None => text,
    }
}

pub const EXPORT_ASSETS: &str = "assets";

pub fn export_to(doc: &Document, path: &Path, sub_pages: &[String], all: bool, library: &Path) -> anyhow::Result<usize> {
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut out = export(doc, &Options { sub_pages, assets: all.then_some(EXPORT_ASSETS), library_dir: Some(library), out_dir: Some(&dir), ..Default::default() });
    if let Some(yaml) = doc.props.as_deref().filter(|y| !crate::props::parse(y).is_empty()) { out.text = format!("{}{}", framed_front(yaml, ""), out.text); }
    let mut missing = out.missing;
    crate::vfs::write(path, &out.text)?;
    for (rel, text) in &out.generated {
        let to = dir.join(rel);
        if let Some(p) = to.parent() { crate::vfs::create_dir_all(p)?; }
        crate::vfs::write(&to, text)?;
    }
    for (src, rel) in &out.files {
        let to = dir.join(rel);
        if let Some(p) = to.parent() { crate::vfs::create_dir_all(p)?; }
        let copied = crate::store::export_path_in(library, &src.to_string_lossy()).ok_or_else(|| anyhow::anyhow!("Asset outside library"))
            .and_then(|p| crate::store::read_bounded(&p, crate::store::EXPORT_FILE_LIMIT))
            .and_then(|bytes| Ok(crate::vfs::write(&to, bytes)?));
        if copied.is_err() { missing += 1; }
    }
    Ok(missing)
}

pub fn keepable(blocks: Vec<Block>) -> Vec<Block> {
    let mut out = vec![];
    for mut b in blocks {
        if b.as_image_row().is_some() || b.as_embed().is_some() {
            out.push(b);
            continue;
        }
        match &mut b.kind {
            BlockKind::Callout { .. } | BlockKind::Grid | BlockKind::Column { .. } => {
                if !b.text.text.is_empty() { out.push(Block { kind: BlockKind::Text, children: vec![], ..b.clone() }); }
                out.extend(keepable(b.children));
                continue;
            }
            BlockKind::File(_) | BlockKind::Board(_) | BlockKind::DataTable(_) | BlockKind::Countdown(_) | BlockKind::SubPageList | BlockKind::Raw { .. } => continue,
            BlockKind::Table(t) => for c in t.rows.iter_mut().flatten() { c.blocks = keepable(std::mem::take(&mut c.blocks)); },
            _ => {}
        }
        let objects: Vec<std::ops::Range<usize>> = b.text.spans()
            .filter(|(_, m)| m.inline.as_ref().is_some_and(|o| matches!(o.kind, InlineKind::Reminder(_) | InlineKind::Button(_) | InlineKind::File(_))))
            .map(|(r, _)| r).collect();
        for r in objects.into_iter().rev() { b.text.replace(r, &RichText::default()); }
        b.children = keepable(std::mem::take(&mut b.children));
        out.push(b);
    }
    out
}

pub fn clipboard(title: Option<&str>, blocks: &[Block], library_dir: &Path) -> String {
    let opts = Options { in_place: true, absolute: true, library_dir: Some(library_dir), ..Default::default() };
    let mut w = Writer { opts: &opts, files: vec![], generated: vec![], missing: 0, nest: None };
    let mut out = title.map(str::trim).filter(|t| !t.is_empty()).map(|t| format!("# {}\n\n", escape(t))).unwrap_or_default();
    out.push_str(&w.blocks(blocks));
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    not_front_matter(out)
}

struct Piece {
    sep: &'static str,
    text: String,
    para: bool,
    list: bool,
    nest: Option<Box<(String, Vec<Piece>)>>,
    html: bool,
    picture: bool,
}

struct Writer<'a> {
    missing: usize,
    opts: &'a Options<'a>,
    files: Vec<(PathBuf, String)>,
    generated: Vec<(String, String)>,
    nest: Option<(String, Vec<Piece>)>,
}

impl Writer<'_> {
    fn blocks(&mut self, bs: &[Block]) -> String {
        joined_raw(&self.pieces(bs))
    }

    fn callout_body(&mut self, bs: &[Block]) -> String {
        let pieces = self.pieces(bs);
        let quoted = |p: &Piece| p.para && (p.text.starts_with('>') || p.text.starts_with("\\>"));
        let mut out = String::new();
        for (i, p) in pieces.iter().enumerate() {
            out.push_str(if i > 0 && quoted(p) && quoted(&pieces[i - 1]) { "\n" } else { p.sep });
            out.push_str(&p.text);
        }
        out
    }

    fn lines(&self, pieces: &mut [Piece]) {
        for i in 1..pieces.len() {
            if self.soft(&pieces[i - 1], &pieces[i]) { pieces[i].sep = "\n" }
        }
    }

    fn soft(&self, a: &Piece, b: &Piece) -> bool {
        if !(self.opts.file && self.opts.attach.is_some_and(|x| x.lines) && a.para && b.para && !a.text.contains('\n') && !b.text.contains('\n')) { return false }
        let plain = |s: &str| s.chars().next().is_some_and(char::is_alphanumeric) && !s.ends_with(' ') && s.chars().all(|c| c.is_alphanumeric() || !c.is_ascii() || " ,.;:!?()'\"%/-+=#@".contains(c));
        if plain(&a.text) && plain(&b.text) { return true }
        let read = |s: String| -> Vec<String> {
            let mut bs = crate::paste::markdown_to_blocks(&s, crate::paste::Off { file: true, alt: true, ..Default::default() });
            decode_annotation_spans(&mut bs);
            let mut w = Writer { opts: self.opts, files: vec![], generated: vec![], missing: 0, nest: None };
            w.pieces(&bs).into_iter().map(|p| p.text).collect()
        };
        read(format!("{}\n{}\n", a.text, b.text)) == [a.text.clone(), b.text.clone()]
    }

    fn probe(&mut self, bs: &[Block]) -> Vec<Piece> {
        let (files, generated, missing, nest) = (self.files.len(), self.generated.len(), self.missing, self.nest.take());
        let out = self.pieces(bs);
        self.files.truncate(files);
        self.generated.truncate(generated);
        (self.missing, self.nest) = (missing, nest);
        out
    }

    fn pieces<'b>(&mut self, bs: &'b [Block]) -> Vec<Piece> {
        let mut out: Vec<Piece> = Vec::with_capacity(bs.len());
        let mut prev_list = false;
        let mut prev: Option<&'b BlockKind> = None;
        let mut seq = 0u32;
        fn flat<'a>(bs: &'a [Block], out: &mut Vec<&'a Block>) {
            for b in bs {
                if b.kind == BlockKind::Grid && b.as_image_row().is_none() {
                    b.children.iter().for_each(|c| flat(&c.children, out));
                } else {
                    out.push(b);
                }
            }
        }
        let mut flat_blocks = Vec::new();
        let has_grid = bs.iter().any(|b| b.kind == BlockKind::Grid && b.as_image_row().is_none());
        if has_grid {
            flat_blocks.reserve(bs.len());
            flat(bs, &mut flat_blocks);
        }
        let mut push_one = |b: &'b Block| {
            let list = b.kind.is_list();
            let dash = |k: &BlockKind| matches!(k, BlockKind::Bullet | BlockKind::Todo { .. });
            let same = prev.is_some_and(|p| std::mem::discriminant(p) == std::mem::discriminant(&b.kind) || dash(p) && dash(&b.kind)) && !matches!(b.kind, BlockKind::Ordered { seq: Some(_) });
            let n = match &b.kind {
                BlockKind::Ordered { seq: Some(n) } => *n,
                BlockKind::Ordered { seq: None } => if prev_list && seq > 0 { seq + 1 } else { 1 },
                _ => 0,
            };
            self.nest = None;
            let s = self.block(b, n);
            let nest = self.nest.take();
            if s.is_empty() && !list {
                return;
            }
            let s = match s.strip_prefix(' ') {
                Some(rest) if prev_list && !list && b.kind == BlockKind::Text => if self.opts.file { format!("&#32;{rest}") } else { rest.trim_start_matches(' ').to_string() },
                _ => s,
            };
            (prev, seq) = (Some(&b.kind), n);
            let sep = if out.is_empty() { "" } else if list && prev_list && same { "\n" } else { "\n\n" };
            let nest = nest.filter(|(head, kids)| s.strip_prefix(head.as_str()).and_then(|r| r.strip_prefix('\n')) == Some(indent(&joined_raw(kids), "    ").as_str())).map(Box::new);
            let html = (matches!(b.kind, BlockKind::Code { raw: true, .. }) && crate::paste::reads_as_html_block(&b.text.text))
                || (b.kind == BlockKind::Grid && b.as_image_row().is_some());
            out.push(Piece { sep, text: s, para: b.kind == BlockKind::Text && b.children.is_empty(), list, nest, html, picture: matches!(b.kind, BlockKind::Image { .. }) });
            prev_list = list;
        };
        if has_grid {
            for b in flat_blocks {
                push_one(b);
            }
        } else {
            for b in bs {
                push_one(b);
            }
        }
        out
    }

    fn text_head(&mut self, b: &Block) -> (String, Option<Vec<Piece>>) {
        let item = self.opts.file && b.text.is_empty() && matches!(b.kind, BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. });
        let mut kids = (item && !b.children.is_empty()).then(|| self.pieces(&b.children));
        let picture = kids
            .as_mut()
            .filter(|ps| ps.first().is_some_and(|p| p.picture && !p.text.is_empty() && !p.text.contains('\n')))
            .map(|ps| {
                let p = ps.remove(0);
                if let Some(next) = ps.first_mut() { next.sep = ""; }
                p.text
            });
        if let Some(p) = picture {
            return (p, kids);
        }
        let lone = (b.kind == BlockKind::Text && b.align == Align::Center && !b.text.text.is_empty() && b.text.text.chars().nth(1).is_none())
            .then(|| b.text.spans().next().and_then(|(_, m)| m.inline.as_ref().and_then(Inline::equation).map(str::to_string))).flatten()
            .filter(|src| !src.trim().is_empty());
        let text = match lone {
            Some(src) => format!("$$\n{src}\n$$"),
            None => {
                let mut one_line: std::borrow::Cow<'_, RichText> = std::borrow::Cow::Borrowed(&b.text);
                if self.opts.file
                    && b.text.text.chars().nth(1).is_some()
                    && b.text.runs.iter().any(|r| r.marks.inline.as_ref().and_then(Inline::equation).is_some_and(|s| s.contains('\n')))
                {
                    let eqs: Vec<_> = b.text.spans().filter_map(|(r, m)| m.inline.as_ref().and_then(Inline::equation).filter(|s| s.contains('\n')).map(|s| (r, s.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")))).collect();
                    let owned = one_line.to_mut();
                    for (r, src) in eqs { owned.update_marks(r, |m| m.inline = Some(crate::docxml::to_inline(InlineKind::Equation(src.clone())))) }
                }
                let text = if b.is_toc() { b.text.text.clone() } else { inline(one_line.as_ref(), &mut |k| self.object_link(k)) };
                if !self.opts.file { text } else if b.kind == BlockKind::Text && b.text.is_empty() { BLANK.into() } else if text == BLANK { format!("\\{BLANK}") } else { hold_end(text) }
            }
        };
        let text = if self.opts.file { hold_lead(text, b.kind != BlockKind::Text) } else { text };
        let text = if matches!(b.kind, BlockKind::Text | BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. }) { hold_start(text) } else { text };
        let text = if b.kind == BlockKind::Text && {
            let t = text.trim_start_matches(' ');
            t.starts_with('<') || text.starts_with("import") || text.starts_with("export")
        } {
            crate::paste::hold_html_start(&text).unwrap_or(text)
        } else {
            text
        };
        (text, kids)
    }

    fn block(&mut self, b: &Block, seq: u32) -> String {
        let nested = |w: &mut Self, head: String, kids: Option<Vec<Piece>>| -> String {
            let pieces = match kids {
                Some(ps) => ps,
                None if b.children.is_empty() => return head,
                None => w.pieces(&b.children),
            };
            let kids = joined_raw(&pieces);
            if kids.is_empty() {
                return head;
            }
            let s = format!("{head}\n{}", indent(&kids, "    "));
            w.nest = Some((head, pieces));
            s
        };
        match &b.kind {
            BlockKind::Text => {
                let (text, kids) = self.text_head(b);
                nested(self, text, kids)
            }
            BlockKind::Heading { level, .. } => {
                let (mut text, kids) = self.text_head(b);
                let words = text.trim_end_matches('#').len();
                if words < text.len() && (words == 0 || text[..words].ends_with([' ', '\t'])) { text.insert(words, '\\') }
                let hashes = &"######"[..(*level).clamp(1, 6) as usize];
                let mut head = String::with_capacity(hashes.len() + 1 + text.len());
                head.push_str(hashes);
                head.push(' ');
                head.push_str(&text);
                nested(self, head, kids)
            }
            BlockKind::Bullet => {
                let (text, kids) = self.text_head(b);
                let mut head = String::with_capacity(2 + text.len());
                head.push_str("- ");
                head.push_str(&text);
                nested(self, head, kids)
            }
            BlockKind::Ordered { .. } => {
                let (text, kids) = self.text_head(b);
                nested(self, format!("{seq}. {text}"), kids)
            }
            BlockKind::Todo { done } => {
                let (text, kids) = self.text_head(b);
                let mut head = String::with_capacity(6 + text.len());
                head.push_str(if *done { "- [x] " } else { "- [ ] " });
                head.push_str(&text);
                nested(self, head, kids)
            }
            BlockKind::Code { raw: true, .. } if crate::paste::reads_as_html_block(&b.text.text) => b.text.text.clone(),
            BlockKind::Code { lang, .. } => {
                let lang = if lang.eq_ignore_ascii_case("plain text") { String::new() }
                    else if crate::lang::LANGS.iter().any(|(n, ..)| n == lang) { lang.to_lowercase().replace(' ', "") } else { lang.clone() };
                let fence = if b.text.text.contains("```") { "````" } else { "```" };
                format!("{fence}{lang}\n{}\n{fence}", b.text.text)
            }
            BlockKind::Quote => indent(&self.blocks(&b.children), "> "),
            BlockKind::Callout { md: Some(ty), .. } => {
                let first = b.children.iter().position(|c| !self.probe(std::slice::from_ref(c)).is_empty());
                let (title, body) = match first.map(|k| (k, &b.children[k])) {
                    Some((k, t)) if callout_title(t) => {
                        let mut t = t.text.clone();
                        let n = t.len();
                        t.update_marks(0..n, |m| m.bold = false);
                        let rest: Vec<Block> = b.children.iter().enumerate().filter(|&(i, _)| i != k).map(|(_, c)| c.clone()).collect();
                        (format!(" {}", inline(&t, &mut |k| self.object_link(k)).trim()), rest)
                    }
                    _ => (String::new(), b.children.clone()),
                };
                let body = self.callout_body(&body);
                let body = if body.trim() == BLANK { String::new() } else { body };
                let (ty, fold) = match ty.strip_suffix(['+', '-']) { Some(t) => (t, &ty[t.len()..]), None => (ty.as_str(), "") };
                let head = format!("[!{ty}]{fold}{title}");
                indent(&if body.is_empty() { head } else { format!("{head}\n{body}") }, "> ")
            }
            BlockKind::Callout { emoji, .. } => {
                let body = self.blocks(&b.children);
                indent(&format!("{emoji} {body}"), "> ")
            }
            BlockKind::Divider => "---".into(),
            BlockKind::Image { src, caption, width, .. } if self.opts.in_place && b.align == Align::Center && self.opts.base.is_none() && caption.as_deref().is_none_or(str::is_empty)
                && let (Some(a), Some(dir)) = (self.opts.attach, self.opts.dir)
                && let rel = self.keep(src, true) && !rel.contains("://") && !Path::new(&rel).fs_is_absolute() && !rel.starts_with("data:") => {
                a.picture(&rel, dir, *width)
            }
            BlockKind::Image { src, caption, width: Some(w), .. } if self.opts.in_place && b.align == Align::Center && self.opts.original.is_some_and(pipe_widths) => {
                format!("![{}|{}]({})", escape(caption.as_deref().unwrap_or_default()), w.round(), link_target(&self.keep(src, true)))
            }
            BlockKind::Image { src, caption, width, share, .. } if self.opts.in_place && (width.is_some() || share.is_some() || matches!(b.align, Align::Left | Align::Right)) => {
                let attr = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
                let alt = caption.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(|c| format!(" alt=\"{}\"", attr(c))).unwrap_or_default();
                let width = match (share, width) { (Some(r), _) => format!(" width=\"{}%\"", (r * 100.).round()), (None, Some(w)) => format!(" width=\"{}\"", w.round()), (None, None) => String::new() };
                let side = match b.align { Align::Left => " align=\"left\"", Align::Right => " align=\"right\"", _ => "" };
                format!("<img src=\"{}\"{alt}{width}{side}>", attr(&self.keep(src, true)))
            }
            BlockKind::Image { src, caption, .. } if self.opts.in_place => {
                format!("![{}]({})", escape(caption.as_deref().unwrap_or_default()), link_target(&self.keep(src, true)))
            }
            BlockKind::Image { src, caption, .. } => match self.opts.assets {
                Some(dir) => {
                    let alt = caption.clone().unwrap_or_default();
                    format!("![{}]({})", escape(&alt), link_target(&self.image(src, dir)))
                }
                None => String::new(),
            },
            BlockKind::Table(t) => table(t, self.opts.file, &mut |k| self.object_link(k)),
            BlockKind::Grid => match b.as_image_row() {
                Some(row) => self.image_row_html(&row),
                None => self.blocks(&b.children),
            },
            BlockKind::Column { .. } => self.blocks(&b.children),
            BlockKind::Countdown(_) => String::new(),
            BlockKind::Board(bd) => match self.opts.assets.filter(|_| !self.opts.in_place) {
                Some(dir) => {
                    let root = self.opts.library_dir.map(Path::to_path_buf).unwrap_or_else(crate::store::Store::active_dir);
                    let (svg_text, json) = (bd.svg_in(&root), bd.file_json_in(&root));
                    let mut n = self.generated.len() / 2 + 1;
                    let (svg, file) = loop {
                        let (svg, file) = (format!("{dir}/board-{n}.svg"), format!("{dir}/board-{n}.excalidraw"));
                        if !self.taken(&svg, Some(svg_text.as_bytes()), None) && !self.taken(&file, Some(json.as_bytes()), None) { break (svg, file) }
                        n += 1;
                    };
                    self.generated.push((svg.clone(), svg_text));
                    self.generated.push((file.clone(), json));
                    format!("[![]({})]({})", link_target(&svg), link_target(&file))
                }
                None => bd.plain_text().lines().map(escape).collect::<Vec<_>>().join("<br>"),
            },
            BlockKind::DataTable(t) => crate::table::block_markdown(&self.opts.library_dir.map(Path::to_path_buf).unwrap_or_else(crate::store::Store::active_dir), t),
            BlockKind::File(f) => self.file_link(f).map(|url| format!("[{}]({url})", escape(&f.name))).unwrap_or_else(|| escape(&f.name)),
            BlockKind::SubPageList => {
                self.opts.sub_pages.iter().map(|t| format!("- {}", escape(&crate::model::display_title(t)))).collect::<Vec<_>>().join("\n")
            }
            BlockKind::Raw { xml, .. } => {
                if let Some(embed) = b.as_embed() {
                    embed.to_markdown()
                } else {
                    match crate::docxml::raw_summary(xml) {
                        (text, Some(link)) if crate::paste::link_ok(&link) => {
                            let mut t = RichText::default();
                            t.push(if text.is_empty() { &link } else { &text }, Marks { link: Some(link.clone()), ..Default::default() });
                            inline(&t, &mut |_| None)
                        }
                        (text, _) => escape(&text).replace('\n', "<br>"),
                    }
                }
            }
        }
    }

    fn image_row_html(&mut self, row: &ImageRow) -> String {
        let attr = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
        let mut out = String::from("<div class=\"image-row\" style=\"display:flex;gap:8px;align-items:flex-start\">");
        for (item, ratio) in row.items.iter().zip(&row.ratios) {
            let src = if self.opts.in_place {
                self.keep(&item.src, true)
            } else if let Some(dir) = self.opts.assets {
                self.image(&item.src, dir)
            } else {
                item.src.clone()
            };
            let ratio_clean = (ratio * 10000.).round() / 10000.;
            out.push_str("<img src=\"");
            out.push_str(&attr(&src));
            out.push('"');
            if let Some(c) = item.caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                out.push_str(" alt=\"");
                out.push_str(&attr(c));
                out.push('"');
            }
            if let Some(w) = item.width.filter(|w| w.is_finite() && *w > 0.) {
                out.push_str(&format!(" width=\"{}\"", w.round()));
            }
            if let Some(h) = item.height.filter(|h| h.is_finite() && *h > 0.) {
                out.push_str(&format!(" height=\"{}\"", h.round()));
            }
            match item.align {
                Align::Left => out.push_str(" align=\"left\""),
                Align::Right => out.push_str(" align=\"right\""),
                Align::Justify => out.push_str(" align=\"justify\""),
                Align::Center => {}
            }
            if let Some(crop) = item.crop {
                let c = crop.map(|v| (v * 10000.).round() / 10000.);
                out.push_str(&format!(" data-crop=\"{},{},{},{}\"", c[0], c[1], c[2], c[3]));
            }
            out.push_str(&format!(" data-ratio=\"{ratio_clean}\" style=\"flex:{ratio_clean} 1 0;min-width:0;max-width:100%\"/>"));
        }
        out.push_str("</div>");
        out
    }

    fn object_link(&mut self, k: &InlineKind) -> Option<String> {
        match k {
            InlineKind::File(f) => self.file_link(f),
            InlineKind::DocLink(l) => self.opts.mentions.and_then(|m| m(&l.id)),
            _ => None,
        }
    }

    fn file_link(&mut self, file: &FileBlock) -> Option<String> {
        if self.opts.in_place {
            return (!file.src.is_empty()).then(|| link_target(&self.keep(&file.src, false)));
        }
        let dir = self.opts.assets.filter(|_| file.src_kind == "path")?;
        let link = self.image(&file.src, dir);
        (!link.is_empty()).then(|| link.replace(' ', "%20").replace(')', "%29").replace('(', "%28"))
    }

    fn keep(&mut self, src: &str, image: bool) -> String {
        if src.contains("://") && !src.starts_with("file://") || src.starts_with("data:") {
            return src.to_string();
        }
        if self.opts.base.is_none() && self.opts.dir.is_none() && !self.opts.absolute { return src.to_string() }
        let url = file_url(src);
        let raw = url.as_deref().unwrap_or(Path::new(src));
        let root = self.opts.library_dir.map(Path::to_path_buf).unwrap_or_else(crate::store::Store::active_dir);
        let abs = if raw.fs_is_absolute() { raw.to_path_buf() } else { root.join(raw) };
        let Some(base) = self.opts.base.or(self.opts.dir) else { return abs.to_string_lossy().into_owned() };
        if let Some(a) = self.opts.attach.filter(|_| self.opts.base.is_none())
            && abs.starts_with(crate::store::Store::assets_in(&root)) && abs.fs_is_file() {
            return self.attached(a, &abs, base, image);
        }
        if let Ok(rel) = abs.strip_prefix(base) {
            return rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        }
        let assets = crate::store::Store::assets_in(&root);
        match self.opts.name.filter(|_| self.opts.base.is_some() && abs.starts_with(&assets) && abs.fs_is_file()) {
            Some(name) => self.beside(&abs, base, name, image),
            None => crate::paths::portable(&abs, base).unwrap_or_else(|| abs.to_string_lossy().into_owned()),
        }
    }

    fn beside(&mut self, src: &Path, base: &Path, name: &str, image: bool) -> String {
        if let Some(rel) = self.opts.copied.and_then(|c| c.get(src)).or_else(|| self.files.iter().find(|(p, _)| p == src).map(|(_, r)| r)) {
            return rel.clone();
        }
        let dir = format!("{}.assets", name.replace('/', "_"));
        let ext = src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let own = own_name(&stem, image);
        let taken = |rel: &str, files: &[(PathBuf, String)]| base.join(rel).fs_exists() || files.iter().any(|(_, r)| r == rel);
        let mut n = 1;
        let rel = loop {
            let file = match (&own, n) {
                (None, _) => format!("{name}-{n}{ext}"),
                (Some(own), 1) => format!("{own}{ext}"),
                (Some(own), _) => format!("{own}-{n}{ext}"),
            };
            let rel = format!("{dir}/{file}");
            if !taken(&rel, &self.files) { break rel; }
            n += 1;
        };
        self.files.push((src.to_path_buf(), rel.clone()));
        rel
    }

    fn attached(&mut self, a: &Attach, src: &Path, dir: &Path, image: bool) -> String {
        if let Some(rel) = self.opts.copied.and_then(|c| c.get(src)).or_else(|| self.files.iter().find(|(p, _)| p == src).map(|(_, r)| r)) {
            return rel.clone();
        }
        let folder = a.folder(dir);
        let ext = src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let first = own_name(&stem, image).unwrap_or_else(|| pasted_name(src));
        let mut n = 0;
        let rel = loop {
            let to = folder.join(if n == 0 { format!("{first}{ext}") } else { format!("{first} {n}{ext}") });
            let rel = crate::paths::portable(&to, dir).unwrap_or_else(|| to.to_string_lossy().into_owned());
            if !to.fs_exists() && !self.files.iter().any(|(_, r)| *r == rel) { break rel; }
            n += 1;
        };
        self.files.push((src.to_path_buf(), rel.clone()));
        rel
    }

    fn image(&mut self, src: &str, dir: &str) -> String {
        if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("data:image/") {
            return src.to_string();
        }
        let Some(path) = crate::store::export_path_in(self.opts.library_dir.unwrap_or(&crate::store::Store::active_dir()), src) else { self.missing += 1; return String::new() };
        if let Some((_, rel)) = self.files.iter().find(|(p, _)| *p == path) {
            return rel.clone();
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("image").to_string();
        let ext = path.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
        let mut rel = format!("{dir}/{stem}{ext}");
        let mut n = 1;
        while self.taken(&rel, None, Some(&path)) {
            n += 1;
            rel = format!("{dir}/{stem} ({n}){ext}");
        }
        self.files.push((path, rel.clone()));
        rel
    }

    fn taken(&self, rel: &str, bytes: Option<&[u8]>, src: Option<&Path>) -> bool {
        if self.files.iter().any(|(_, r)| r == rel) || self.generated.iter().any(|(r, _)| r == rel) { return true }
        let Some(at) = self.opts.out_dir.map(|d| d.join(rel)).filter(|p| p.fs_exists()) else { return false };
        let theirs = crate::vfs::read(&at).ok();
        let ours = bytes.map(<[u8]>::to_vec).or_else(|| src.and_then(|s| crate::store::read_bounded(s, crate::store::EXPORT_FILE_LIMIT).ok()));
        theirs.is_none() || theirs != ours
    }
}

pub fn table_widths(blocks: &[Block]) -> Vec<Vec<f32>> {
    fn walk(blocks: &[Block], out: &mut Vec<Vec<f32>>) {
        for b in blocks {
            if let BlockKind::Table(t) = &b.kind {
                let own = crate::paste::pipe_table_widths(&t.rows, t.col_widths.len());
                out.push(if t.col_widths == own { vec![] } else { t.col_widths.clone() });
            }
            walk(&b.children, out);
        }
    }
    let mut out = vec![];
    walk(blocks, &mut out);
    if out.iter().all(Vec::is_empty) { out.clear(); }
    out
}

pub fn apply_table_widths(blocks: &mut [Block], widths: &[Vec<f32>]) {
    fn walk(blocks: &mut [Block], widths: &[Vec<f32>], n: &mut usize) {
        for b in blocks {
            if let BlockKind::Table(t) = &mut b.kind {
                if let Some(w) = widths.get(*n).filter(|w| !w.is_empty() && w.len() == t.col_widths.len() && w.iter().all(|x| x.is_finite() && *x > 0.)) {
                    t.col_widths = w.iter().map(|x| x.max(Table::MIN_WIDTH)).collect();
                }
                *n += 1;
            }
            walk(&mut b.children, widths, n);
        }
    }
    walk(blocks, widths, &mut 0);
}

pub fn table_nowrap(blocks: &[Block]) -> Vec<Vec<bool>> {
    fn walk(blocks: &[Block], out: &mut Vec<Vec<bool>>) {
        for b in blocks {
            if let BlockKind::Table(t) = &b.kind { out.push(t.nowrap.clone()); }
            walk(&b.children, out);
        }
    }
    let mut out = vec![];
    walk(blocks, &mut out);
    if out.iter().all(Vec::is_empty) { out.clear(); }
    out
}

pub fn apply_table_nowrap(blocks: &mut [Block], nowrap: &[Vec<bool>]) {
    fn walk(blocks: &mut [Block], nowrap: &[Vec<bool>], n: &mut usize) {
        for b in blocks {
            if let BlockKind::Table(t) = &mut b.kind {
                if let Some(w) = nowrap.get(*n).filter(|w| w.len() == t.ncols()) {
                    t.set_nowrap((0..w.len()).filter(|&c| w[c]), true);
                }
                *n += 1;
            }
            walk(&mut b.children, nowrap, n);
        }
    }
    walk(blocks, nowrap, &mut 0);
}

pub fn table_merges(blocks: &[Block]) -> (Vec<Vec<[u32; 4]>>, Vec<u32>) {
    fn walk(blocks: &[Block], out: &mut (Vec<Vec<[u32; 4]>>, Vec<u32>)) {
        for b in blocks {
            if let BlockKind::Table(t) = &b.kind {
                out.0.push(t.cells().filter(|(_, _, c)| c.rowspan > 1 || c.colspan > 1).map(|(r, col, c)| [r as u32, col as u32, c.rowspan, c.colspan]).collect());
                out.1.push(table_key(t));
            }
            walk(&b.children, out);
        }
    }
    let mut out = (vec![], vec![]);
    walk(blocks, &mut out);
    if out.0.iter().all(Vec::is_empty) { out = (vec![], vec![]); }
    out
}

fn table_key(t: &Table) -> u32 {
    fn eat(h: &mut u32, bytes: &[u8]) { for &x in bytes { *h ^= x as u32; *h = h.wrapping_mul(0x0100_0193); } }
    fn words(bs: &[Block], out: &mut String) { for b in bs { out.extend(b.text.text.chars().filter(|c| !c.is_whitespace())); words(&b.children, out); } }
    let mut h = 0x811c_9dc5;
    eat(&mut h, &(t.rows.len() as u32).to_le_bytes());
    eat(&mut h, &(t.ncols() as u32).to_le_bytes());
    for row in &t.rows {
        for cell in row {
            let mut s = String::new();
            if !cell.is_covered() { words(&cell.blocks, &mut s); }
            eat(&mut h, s.as_bytes());
            eat(&mut h, &[0x1f]);
        }
    }
    h
}

pub fn apply_table_merges(blocks: &mut [Block], merges: &[Vec<[u32; 4]>], keys: &[u32]) {
    if keys.len() != merges.len() { return }
    fn walk(blocks: &mut [Block], merges: &[Vec<[u32; 4]>], keys: &[u32], n: &mut usize) {
        for b in blocks {
            if let BlockKind::Table(t) = &mut b.kind {
                let mine = keys.get(*n).is_some_and(|k| *k == table_key(t));
                for &[r, c, rs, cs] in merges.get(*n).filter(|_| mine).map(Vec::as_slice).unwrap_or(&[]) {
                    let (r, c, rs, cs) = (r as usize, c as usize, rs.max(1) as usize, cs.max(1) as usize);
                    if r + rs > t.rows.len() || c + cs > t.ncols() || rs * cs < 2 { continue }
                    let fits = (r..r + rs).all(|row| (c..c + cs).all(|col| {
                        let cell = &t.rows[row][col];
                        !cell.is_covered() && cell.rowspan == 1 && cell.colspan == 1
                            && ((row, col) == (r, c) || cell.blocks.iter().all(|b| b.text.is_empty() && b.children.is_empty() && b.kind.has_text()))
                    }));
                    if fits { t.merge(CellRange { top: r, left: c, bottom: r + rs - 1, right: c + cs - 1 }); }
                }
                *n += 1;
            }
            walk(&mut b.children, merges, keys, n);
        }
    }
    walk(blocks, merges, keys, &mut 0);
}

pub fn folds(blocks: &[Block]) -> Vec<String> {
    let mut out = vec![];
    fold_keys(blocks, &mut std::collections::HashMap::new(), &mut |b, key| if b.folded { out.push(key) });
    out
}

pub fn apply_folds(blocks: &mut [Block], folds: &[String]) {
    fn walk(blocks: &mut [Block], seen: &mut std::collections::HashMap<String, usize>, folds: &std::collections::HashSet<&str>) {
        for b in blocks {
            if let Some(key) = fold_key(b, seen) && folds.contains(key.as_str()) && fold_holds(b) { b.folded = true; }
            walk(&mut b.children, seen, folds);
        }
    }
    walk(blocks, &mut std::collections::HashMap::new(), &folds.iter().map(String::as_str).collect());
}

pub fn wraps(blocks: &[Block]) -> Vec<String> {
    let mut out = vec![];
    fold_keys(blocks, &mut std::collections::HashMap::new(), &mut |b, key| if matches!(b.kind, BlockKind::Code { wrap: true, .. }) { out.push(key) });
    out
}

pub fn unwraps(blocks: &[Block]) -> Vec<String> {
    let mut out = vec![];
    fold_keys(blocks, &mut std::collections::HashMap::new(), &mut |b, key| if matches!(b.kind, BlockKind::Code { wrap: false, .. }) { out.push(key) });
    out
}

pub fn wrap_marks(blocks: &[Block]) -> (Vec<String>, Vec<String>) {
    if crate::model::code_wrap() { (vec![], unwraps(blocks)) } else { (wraps(blocks), vec![]) }
}

pub fn apply_wraps(blocks: &mut [Block], wraps: &[String]) { set_wraps(blocks, wraps, true) }

pub fn apply_unwraps(blocks: &mut [Block], unwraps: &[String]) { set_wraps(blocks, unwraps, false) }

fn set_wraps(blocks: &mut [Block], keys: &[String], on: bool) {
    fn walk(blocks: &mut [Block], seen: &mut std::collections::HashMap<String, usize>, keys: &std::collections::HashSet<&str>, on: bool) {
        for b in blocks {
            if let Some(key) = fold_key(b, seen) && keys.contains(key.as_str()) && let BlockKind::Code { wrap, .. } = &mut b.kind { *wrap = on; }
            walk(&mut b.children, seen, keys, on);
        }
    }
    walk(blocks, &mut std::collections::HashMap::new(), &keys.iter().map(String::as_str).collect(), on);
}

pub fn code_captions(blocks: &[Block]) -> Vec<(String, String)> {
    let mut out = vec![];
    fold_keys(blocks, &mut std::collections::HashMap::new(), &mut |b, key| if let BlockKind::Code { caption: Some(c), .. } = &b.kind && !c.trim().is_empty() { out.push((key, c.clone())) });
    out
}

pub fn apply_code_captions(blocks: &mut [Block], captions: &[(String, String)]) {
    fn walk(blocks: &mut [Block], seen: &mut std::collections::HashMap<String, usize>, names: &std::collections::HashMap<&str, &str>) {
        for b in blocks {
            if let Some(key) = fold_key(b, seen) && let Some(name) = names.get(key.as_str()).filter(|n| !n.trim().is_empty()) && let BlockKind::Code { caption, .. } = &mut b.kind { *caption = Some(name.to_string()); }
            walk(&mut b.children, seen, names);
        }
    }
    walk(blocks, &mut std::collections::HashMap::new(), &captions.iter().map(|(k, c)| (k.as_str(), c.as_str())).collect());
}

fn fold_keys(blocks: &[Block], seen: &mut std::collections::HashMap<String, usize>, f: &mut impl FnMut(&Block, String)) {
    for b in blocks {
        if let Some(key) = fold_key(b, seen) { f(b, key); }
        fold_keys(&b.children, seen, f);
    }
}

fn fold_key(b: &Block, seen: &mut std::collections::HashMap<String, usize>) -> Option<String> {
    let kind = match b.kind {
        BlockKind::Heading { .. } => "h",
        BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => "l",
        BlockKind::Text => "p",
        BlockKind::Code { .. } => "c",
        _ => return None,
    };
    let digest = sha1_smol::Sha1::from(format!("{kind}\n{}", b.text.text)).digest().bytes();
    let base: String = digest[..8].iter().map(|x| format!("{x:02x}")).collect();
    let n = seen.entry(base.clone()).or_insert(0);
    *n += 1;
    Some(if *n == 1 { base } else { format!("{base}#{}", *n - 1) })
}

fn fold_holds(b: &Block) -> bool {
    matches!(b.kind, BlockKind::Heading { .. } | BlockKind::Code { .. }) || !b.children.is_empty()
}

fn stale(b: &Block, opts: &Options, absolute: bool) -> bool {
    let root = opts.library_dir.map(Path::to_path_buf).unwrap_or_else(crate::store::Store::active_dir);
    let here = |src: &str| !src.contains("://") && !src.starts_with("data:") && {
        let p = Path::new(src);
        if p.fs_is_absolute() != absolute { false }
        else if absolute { crate::paths::portable_in(&PathBuf::from(percent_decode(src)), &root).is_some() } else { crate::paths::resolve(&percent_decode(src), &root).fs_is_file() }
    };
    matches!(&b.kind, BlockKind::Image { src, .. } if here(src)) || b.children.iter().any(|c| stale(c, opts, absolute))
        || matches!(&b.kind, BlockKind::Table(t) if t.rows.iter().flatten().any(|c| c.blocks.iter().any(|c| stale(c, opts, absolute))))
}

pub fn resolve_present(blocks: &mut [Block], dir: &Path) {
    for b in blocks.iter_mut() {
        resolve_present(&mut b.children, dir);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() { resolve_present(&mut cell.blocks, dir); }
        }
        let BlockKind::Image { src, .. } = &mut b.kind else { continue };
        if src.contains("://") || src.starts_with("data:") || Path::new(src.as_str()).fs_is_absolute() { continue }
        let path = from_dir(dir, src);
        if path.fs_is_file() { *src = path.to_string_lossy().into_owned(); }
    }
}

fn callout_title(b: &Block) -> bool {
    b.kind == BlockKind::Text && b.children.is_empty() && !b.text.text.trim().is_empty() && !b.text.text.contains('\n') && b.text.spans().all(|(_, m)| m.bold)
}

fn pipe_widths(text: &str) -> bool {
    static PIPE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"!\[[^\]\n]*\|\d+(?:x\d+)?\]\(").unwrap());
    PIPE.is_match(text)
}

fn from_dir(dir: &Path, src: &str) -> PathBuf {
    found_source(src, |s| {
        let s = percent_decode(s);
        let path = crate::paths::lexical(&dir.join(&s));
        if s.contains('\\') && !path.fs_exists() { crate::paths::resolve(&s, dir) } else { path }
    })
}

fn link_target(s: &str) -> String {
    s.replace(' ', "%20").replace('(', "%28").replace(')', "%29")
}

pub fn front_matter(text: &str) -> (&str, &str) {
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else { return ("", text) };
    let mut at = text.len() - rest.len();
    for line in rest.split_inclusive('\n') {
        at += line.len();
        if line.trim_end() == "---" {
            let tail = &text[at..];
            let blank = tail.len() - tail.trim_start_matches(['\n', '\r']).len();
            return (&text[..at + blank], &text[at + blank..]);
        }
    }
    ("", text)
}

pub fn front_yaml(front: &str) -> &str {
    let Some(rest) = front.strip_prefix("---\n").or_else(|| front.strip_prefix("---\r\n")) else { return "" };
    let body = rest.trim_end_matches(['\n', '\r']);
    match body.rfind('\n') { Some(i) if body[i + 1..].trim_end() == "---" => &rest[..i + 1], _ if body.trim_end() == "---" => "", _ => rest }
}

pub fn framed_front(yaml: &str, disk: &str) -> String {
    if front_yaml(disk) == yaml && !disk.is_empty() { return disk.to_string() }
    if crate::props::is_empty(yaml) { return String::new() }
    let nl = if disk.contains("\r\n") || disk.is_empty() && yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let tail = disk.trim_end_matches(['\n', '\r']);
    let blank = if disk.is_empty() { "" } else { &disk[tail.len()..] };
    let blank = blank.strip_prefix(nl).unwrap_or(blank);
    let sep = if yaml.ends_with('\n') { "" } else { nl };
    format!("---{nl}{yaml}{sep}---{nl}{blank}")
}

pub fn front_matter_times(front: &str) -> (Option<u64>, Option<u64>) {
    const MADE: [&str; 5] = ["created", "createdat", "datecreated", "creationdate", "date"];
    const CHANGED: [&str; 8] = ["updated", "modified", "lastmod", "updatedat", "lastmodified", "lastmodifiedat", "datemodified", "dateupdated"];
    let fields: Vec<(String, &str)> = front.lines().skip(1).filter(|l| !l.starts_with([' ', '\t', '#', '-'])).filter_map(|l| {
        let (k, v) = l.split_once(':')?;
        let key: String = k.trim().trim_matches(['"', '\'']).chars().filter(|c| !matches!(c, '-' | '_' | ' ')).flat_map(char::to_lowercase).collect();
        let v = v.trim();
        let v = if v.starts_with(['"', '\'']) { v } else { v.split(" #").next().unwrap_or(v).trim() };
        Some((key, v))
    }).collect();
    let first = |keys: &[&str]| keys.iter().find_map(|k| fields.iter().filter(|(f, _)| f == k).find_map(|(_, v)| crate::time::parse_date(v)));
    (first(&MADE), first(&CHANGED))
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

pub fn heading_slug(text: &str) -> String {
    text.trim().chars().filter_map(|c| match c {
        ' ' => Some('-'),
        c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
        _ => None,
    }).flat_map(char::to_lowercase).collect()
}

pub fn heading_anchors(doc: &Document) -> Vec<(BlockId, String, String)> {
    let mut out: Vec<(BlockId, String, String)> = vec![];
    let mut seen = std::collections::HashMap::<String, usize>::new();
    doc.for_each_block(|b| {
        if !matches!(b.kind, BlockKind::Heading { .. }) { return; }
        let text: String = b.text.text.chars().filter(|c| *c != '\u{FFFC}').collect::<String>().trim().to_string();
        let base = heading_slug(&text);
        let n = seen.entry(base.clone()).or_insert(0);
        let slug = if *n == 0 { base.clone() } else { format!("{base}-{n}") };
        *n += 1;
        out.push((b.id, text, slug));
    });
    out
}

pub fn find_heading(doc: &Document, anchor: &str) -> Option<BlockId> {
    let key = percent_decode(anchor.trim_start_matches('#')).trim().to_lowercase();
    if key.is_empty() { return None; }
    let all = heading_anchors(doc);
    all.iter().find(|h| h.2 == key)
        .or_else(|| all.iter().find(|h| { let t = h.1.to_lowercase(); t == key || t.replace(' ', "-") == key }))
        .map(|h| h.0)
}

pub fn resolve_images(blocks: &mut [Block], base: &Path) {
    for b in blocks.iter_mut() {
        resolve_images(&mut b.children, base);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                resolve_images(&mut cell.blocks, base);
            }
        }
        let BlockKind::Image { src, .. } = &mut b.kind else { continue };
        if src.contains("://") && !src.starts_with("file://") || src.starts_with("data:") {
            continue;
        }
        let path = match file_url(src) {
            Some(p) => p,
            None => from_dir(base, src),
        };
        *src = path.to_string_lossy().to_string();
    }
}

pub fn found_source(src: &str, path: impl Fn(&str) -> PathBuf) -> PathBuf {
    let p = path(src);
    match src.find(['?', '#']).map(|i| &src[..i]).filter(|s| !s.is_empty()) {
        Some(s) if !p.fs_exists() && path(s).fs_exists() => path(s),
        _ => p,
    }
}

pub fn file_url(src: &str) -> Option<PathBuf> {
    let rest = src.strip_prefix("file://")?;
    Some(found_source(rest, |s| {
        let d = percent_decode(s);
        let drive = cfg!(windows) && d.starts_with('/') && d.as_bytes().get(2) == Some(&b':');
        PathBuf::from(if drive { &d[1..] } else { &d[..] })
    }))
}

const PICTURES: [&str; 6] = ["jpeg", "jpg", "png", "gif", "webp", "bmp"];
pub const EMBED_DOCS: [&str; 6] = ["md", "markdown", "mdown", "mdx", "xml", "excalidraw"];

pub fn is_embed_doc_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EMBED_DOCS.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn resolve_embed_target(raw: &str, page_dir: &Path, root: Option<&Path>) -> Option<PathBuf> {
    let inner = raw.trim().strip_prefix("![[").and_then(|r| r.strip_suffix("]]")).unwrap_or(raw.trim());
    let unsplit = inner.split_once('|').map_or(inner, |(t, _)| t).trim();
    let (split_name, _) = wiki_parts(inner);
    let mut name_attempts = Vec::with_capacity(2);
    if !unsplit.is_empty() && !unsplit.contains("]]") && !inner.contains('^') {
        name_attempts.push(unsplit);
    }
    if !split_name.is_empty() && !split_name.contains("]]") && !inner.contains('^') && split_name != unsplit {
        name_attempts.push(split_name);
    }
    if name_attempts.is_empty() {
        return None;
    }
    let vault = page_dir.ancestors().find(|d| d.join(".obsidian").fs_is_dir()).or(root);
    let safe_in_vault = |p: &Path| -> bool {
        if let Some(v) = vault {
            let norm = |path: &Path| {
                let mut stack = vec![];
                for c in path.components() {
                    match c {
                        std::path::Component::CurDir => {}
                        std::path::Component::ParentDir => { stack.pop(); }
                        other => stack.push(other.as_os_str().to_os_string()),
                    }
                }
                stack
            };
            let vn = norm(v);
            let pn = norm(p);
            pn.len() >= vn.len() && pn[..vn.len()] == vn[..]
        } else {
            true
        }
    };
    for name in name_attempts {
        let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        if PICTURES.contains(&ext.as_str()) {
            continue;
        }
        let explicit_doc = EMBED_DOCS.contains(&ext.as_str());
        let candidates: Vec<String> = if explicit_doc {
            vec![name.to_string()]
        } else if ext.is_empty() || !name.ends_with(&format!(".{ext}")) {
            vec![format!("{name}.md"), format!("{name}.xml"), format!("{name}.excalidraw"), format!("{name}.markdown")]
        } else {
            vec![format!("{name}.md"), format!("{name}.xml"), format!("{name}.excalidraw")]
        };
        for cand in &candidates {
            let trimmed = cand.trim_start_matches('/');
            for dir in [Some(page_dir), vault].into_iter().flatten() {
                let p = dir.join(trimmed);
                if p.fs_is_file() && is_embed_doc_path(&p) && safe_in_vault(&p) {
                    return Some(p);
                }
            }
        }
        if let Some(v) = vault {
            let dummy = page_dir.join("__embed__.md");
            if let Some(found) = resolve_wiki(name, &dummy, v)
                && is_embed_doc_path(&found)
                && safe_in_vault(&found)
            {
                return Some(found);
            }
        }
    }
    None
}

pub fn wiki_embeds_resolve(blocks: &mut [Block], page_dir: &Path, root: Option<&Path>) {
    for b in blocks.iter_mut() {
        wiki_embeds_resolve(&mut b.children, page_dir, root);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                wiki_embeds_resolve(&mut cell.blocks, page_dir, root);
            }
        }
        if !matches!(b.kind, BlockKind::Text) {
            continue;
        }
        let trimmed = b.text.text.trim();
        let Some(inner) = trimmed.strip_prefix("![[").and_then(|r| r.strip_suffix("]]")) else {
            continue;
        };
        if inner.contains("]]") {
            continue;
        }
        let Some(path) = resolve_embed_target(trimmed, page_dir, root) else {
            continue;
        };
        let alias = inner
            .split_once('|')
            .map(|(_, a)| a.trim())
            .filter(|a| !a.is_empty());
        let title = alias
            .map(str::to_string)
            .or_else(|| path.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).map(str::to_string))
            .unwrap_or_default();
        let portable = root
            .and_then(|v| crate::paths::portable_in(&path, v))
            .or_else(|| crate::paths::portable_in(&path, page_dir))
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let mut embed = EmbedBlock::new(portable, EmbedView::Preview)
            .with_raw_wiki(trimmed.to_string());
        if !title.is_empty() {
            embed = embed.with_title(title);
        }
        b.set_embed(embed);
    }
}

pub fn wiki_images(blocks: &mut [Block], page_dir: &Path, root: Option<&Path>) {
    let vault = page_dir.ancestors().find(|d| d.join(".obsidian").fs_is_dir()).or(root);
    let attachments = vault.and_then(|v| {
        let f = obsidian_setting(v, "attachmentFolderPath")?;
        let f = f.as_str()?.trim_end_matches('/');
        Some(match f.strip_prefix("./") { Some(r) => page_dir.join(r), None if f == "." => page_dir.to_path_buf(), None => v.join(f.trim_start_matches('/')) })
    });
    let mut by_name: Option<std::sync::Arc<Names>> = None;
    wiki_walk(blocks, &mut |name| {
        let p = Path::new(name);
        let found = [Some(page_dir), attachments.as_deref(), vault].into_iter().flatten().map(|d| d.join(p)).find(|p| p.fs_is_file());
        found.or_else(|| {
            let v = vault?;
            let key = p.file_name()?.to_string_lossy().to_lowercase();
            let names = by_name.get_or_insert_with(|| vault_names(v));
            match names.get(&key) {
                Some(all) => shortest(all),
                None => shortest(hidden_names(v).get(&key)?),
            }
        })
    });
    wiki_embeds_resolve(blocks, page_dir, root);
}

fn shortest(all: &[PathBuf]) -> Option<PathBuf> {
    let depth = |p: &PathBuf| p.components().count();
    let min = all.iter().map(depth).min()?;
    let mut at = all.iter().filter(|p| depth(p) == min);
    match (at.next(), at.next()) { (Some(one), None) => Some(one.clone()), _ => None }
}

fn wiki_walk(blocks: &mut [Block], find: &mut dyn FnMut(&str) -> Option<PathBuf>) {
    for b in blocks.iter_mut() {
        wiki_walk(&mut b.children, find);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() { wiki_walk(&mut cell.blocks, find); }
        }
        if !matches!(b.kind, BlockKind::Text) { continue; }
        let Some(inner) = b.text.text.trim().strip_prefix("![[").and_then(|r| r.strip_suffix("]]")) else { continue };
        let (name, size) = inner.split_once('|').map_or((inner, None), |(n, s)| (n, Some(s)));
        let name = name.trim();
        if name.is_empty() || name.contains(['#', '^']) || name.contains("]]") { continue; }
        let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        if !PICTURES.contains(&ext.as_str()) { continue; }
        let Some(path) = find(name) else { continue };
        let width = size.and_then(|s| s.trim().split('x').next()?.trim().parse::<f32>().ok()).filter(|w| *w > 0.);
        b.kind = BlockKind::Image { src_kind: "src".into(), src: path.to_string_lossy().into_owned(), width, height: None, caption: None, crop: None, share: None };
        b.text = RichText::default();
        b.align = Align::Center;
    }
}

pub fn obsidian_setting(vault: &Path, key: &str) -> Option<serde_json::Value> {
    let app: serde_json::Value = serde_json::from_slice(&crate::vfs::read(vault.join(".obsidian").join("app.json")).ok()?).ok()?;
    app.get(key).cloned()
}

pub fn markdown_by_default(dir: &Path) -> bool {
    if dir.ancestors().any(|d| d.join(".obsidian").fs_is_dir()) { return true }
    let (mut md, mut xml) = (0, 0);
    for e in crate::vfs::read_dir(dir).into_iter().flatten().flatten() {
        match e.path().extension().and_then(|x| x.to_str()).map(str::to_ascii_lowercase).as_deref() { Some("md" | "markdown" | "mdown" | "mdx") => md += 1, Some("xml") => xml += 1, _ => {} }
    }
    md > xml
}

static EMBED_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"!\[\[([^\[\]\r\n]+)\]\]").unwrap());

fn walk_words(blocks: &mut [Block], f: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    let mut changed = false;
    for b in blocks.iter_mut() {
        changed |= walk_words(&mut b.children, f);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() { changed |= walk_words(&mut cell.blocks, f); }
        }
        if matches!(b.kind, BlockKind::Code { .. }) || !b.text.text.contains("![[") { continue; }
        let mut fresh = RichText::default();
        let mut any = false;
        for (r, m) in b.text.spans() {
            let words = &b.text.text[r];
            let new = if m.code || m.link.is_some() || m.inline.is_some() { None } else { f(words) };
            match new {
                Some(new) => { any = true; fresh.push(&new, m.clone()); }
                None => fresh.push(words, m.clone()),
            }
        }
        if any { b.text = fresh; changed = true; }
    }
    changed
}

pub fn wiki_embeds(blocks: &[Block]) -> Vec<String> {
    fn walk(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            walk(&b.children, out);
            if let BlockKind::Table(t) = &b.kind { for cell in t.rows.iter().flatten() { walk(&cell.blocks, out); } }
            if let Some(embed) = b.as_embed() {
                if let Some(raw) = embed.raw_wiki.as_deref()
                    && let Some(inner) = raw.trim().strip_prefix("![[").and_then(|r| r.strip_suffix("]]"))
                {
                    out.push(inner.to_string());
                } else {
                    out.push(embed.target);
                }
                continue;
            }
            if matches!(b.kind, BlockKind::Code { .. }) || !b.text.text.contains("![[") { continue; }
            for (r, _) in b.text.spans().filter(|(_, m)| !m.code && m.link.is_none() && m.inline.is_none()) {
                out.extend(EMBED_RE.captures_iter(&b.text.text[r]).map(|c| c[1].to_string()));
            }
        }
    }
    let mut out = vec![];
    walk(blocks, &mut out);
    out
}

pub fn retarget_embeds(blocks: &mut [Block], to: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    fn walk_embed_blocks(blocks: &mut [Block], to: &mut dyn FnMut(&str) -> Option<String>) -> bool {
        let mut changed = false;
        for b in blocks.iter_mut() {
            changed |= walk_embed_blocks(&mut b.children, to);
            if let BlockKind::Table(t) = &mut b.kind {
                for cell in t.rows.iter_mut().flatten() {
                    changed |= walk_embed_blocks(&mut cell.blocks, to);
                }
            }
            let Some(mut embed) = b.as_embed() else { continue };
            let raw_full = embed.raw_wiki.clone().unwrap_or_else(|| format!("![[{}]]", embed.target));
            let Some(inner) = raw_full.trim().strip_prefix("![[").and_then(|r| r.strip_suffix("]]")) else { continue };
            let cut = inner.find(['#', '|']).unwrap_or(inner.len());
            if let Some(new_name) = to(&inner[..cut]) {
                let updated_wiki = format!("![[{new_name}{}]]", &inner[cut..]);
                let ext = Path::new(&embed.target).extension().and_then(|e| e.to_str()).map(str::to_string);
                let file_name = if Path::new(&new_name).extension().is_some() {
                    new_name.clone()
                } else if let Some(ext) = ext {
                    format!("{new_name}.{ext}")
                } else {
                    new_name.clone()
                };
                let has_dir = new_name.contains('/') || new_name.contains('\\');
                if has_dir {
                    embed.target = file_name;
                } else if let Some(parent) = Path::new(&embed.target).parent() {
                    let next_path = if parent.as_os_str().is_empty() {
                        PathBuf::from(&file_name)
                    } else {
                        parent.join(Path::new(&file_name).file_name().unwrap_or_else(|| std::ffi::OsStr::new(&file_name)))
                    };
                    embed.target = next_path.to_string_lossy().into_owned();
                }
                embed.title = Path::new(&new_name).file_stem().and_then(|s| s.to_str()).map(str::to_string).or(Some(new_name));
                embed.raw_wiki = Some(updated_wiki);
                b.set_embed(embed);
                changed = true;
            }
        }
        changed
    }
    let a = walk_embed_blocks(blocks, to);
    let b = walk_words(blocks, &mut |w| {
        let mut hit = false;
        let out = EMBED_RE.replace_all(w, |c: &regex::Captures| {
            let raw = &c[1];
            let cut = raw.find(['#', '|']).unwrap_or(raw.len());
            match to(&raw[..cut]) { Some(t) => { hit = true; format!("![[{t}{}]]", &raw[cut..]) } None => c[0].to_string() }
        }).into_owned();
        hit.then_some(out)
    });
    a || b
}

pub fn retarget_wiki(blocks: &mut [Block], to: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    let mut changed = false;
    for b in blocks.iter_mut() {
        changed |= retarget_wiki(&mut b.children, to);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() { changed |= retarget_wiki(&mut cell.blocks, to); }
        }
        if !b.text.spans().any(|(_, m)| m.link.as_deref().is_some_and(|l| l.starts_with("ohmynote-wiki:"))) { continue }
        let mut fresh = RichText::default();
        for (r, m) in b.text.spans() {
            let shown = &b.text.text[r];
            let new = m.link.as_deref().and_then(|l| l.strip_prefix("ohmynote-wiki:")).and_then(|raw| {
                let cut = raw.find(['#', '|']).unwrap_or(raw.len());
                to(&raw[..cut]).map(|target| (format!("{target}{}", &raw[cut..]), raw))
            });
            match new {
                Some((raw2, raw)) => {
                    changed = true;
                    let mut m = m.clone();
                    m.link = Some(format!("ohmynote-wiki:{raw2}"));
                    fresh.push(if !raw.contains('|') && shown == raw { &raw2 } else { shown }, m);
                }
                None => fresh.push(shown, m.clone()),
            }
        }
        b.text = fresh;
    }
    changed
}

pub fn wiki_parts(raw: &str) -> (&str, &str) {
    let target = raw.split('|').next().unwrap_or(raw);
    let (name, anchor) = target.split_once('#').unwrap_or((target, ""));
    let heading = anchor.rsplit('#').next().unwrap_or("").trim();
    (name.trim(), if heading.starts_with('^') { "" } else { heading })
}

pub fn wiki_vault(from: &Path, library: Option<&Path>, mounts: &[PathBuf]) -> PathBuf {
    let dir = from.parent().unwrap_or(from);
    if let Some(v) = dir.ancestors().find(|d| d.join(".obsidian").fs_is_dir()) { return v.to_path_buf(); }
    if let Some(m) = mounts.iter().filter(|m| from.starts_with(m)).max_by_key(|m| m.components().count()) { return m.clone(); }
    if let Some(lib) = library && let Ok(rel) = from.strip_prefix(lib) {
        let mut parts = rel.components();
        return match (parts.next(), parts.next()) { (Some(top), Some(_)) => lib.join(top), _ => lib.to_path_buf() };
    }
    dir.to_path_buf()
}

pub fn resolve_wiki(name: &str, from: &Path, vault: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let name = name.trim().trim_start_matches('/');
    if name.is_empty() { return Some(from.to_path_buf()); }
    let dir = from.parent()?;
    let mut wanted = vec![format!("{name}.md"), format!("{name}.xml"), format!("{name}.excalidraw")];
    if Path::new(name).extension().is_some() { wanted.push(name.to_string()); }
    let norm = |p: &Path| {
        let mut out: Vec<String> = vec![];
        for c in p.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => { out.pop(); }
                c => out.push(c.as_os_str().to_string_lossy().to_lowercase()),
            }
        }
        out
    };
    for hidden in [false, true] {
        let names = walk_names(vault, hidden);
        for w in &wanted {
            let mut keys = vec![w.clone()];
            let base = Path::new(w).file_name()?.to_string_lossy().into_owned();
            let (stem, ext_dot) = [".md", ".xml", ".excalidraw"]
                .iter()
                .find_map(|ext| base.strip_suffix(ext).map(|s| (s, *ext)))
                .unwrap_or((base.as_str(), ""));
            let safe = format!("{}{}", crate::store::file_name_for(stem), ext_dot);
            if safe != base { keys.push(Path::new(w).with_file_name(safe).to_string_lossy().into_owned()); }
            for key in keys {
                let relative = key.starts_with("./") || key.starts_with("../");
                let tail = if relative { norm(&dir.join(&key)) } else { norm(Path::new(&key)) };
                let Some(last) = tail.last() else { continue };
                let found = names.get(last).into_iter().flatten().filter(|p| {
                    let rel = if relative { norm(p) } else { norm(p.strip_prefix(vault).unwrap_or(p)) };
                    if relative { rel == tail } else { rel.len() >= tail.len() && rel[rel.len() - tail.len()..] == tail[..] }
                });
                if let Some(p) = found.min_by_key(|p| (p.parent() != Some(dir), p.components().count(), p.as_os_str().len(), p.as_path())) { return Some(p.clone()); }
            }
        }
    }
    None
}

type Names = std::collections::HashMap<String, Vec<PathBuf>>;

fn vault_names(vault: &Path) -> std::sync::Arc<Names> {
    static LAST: std::sync::Mutex<Option<(PathBuf, web_time::Instant, std::sync::Arc<Names>)>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((v, t, n)) = &*last && v == vault && t.elapsed().as_secs() < 60 { return n.clone(); }
    let n = std::sync::Arc::new(walk_names(vault, false));
    *last = Some((vault.to_path_buf(), web_time::Instant::now(), n.clone()));
    n
}

fn hidden_names(vault: &Path) -> std::sync::Arc<Names> {
    static LAST: std::sync::Mutex<Option<(PathBuf, web_time::Instant, std::sync::Arc<Names>)>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((v, t, n)) = &*last && v == vault && t.elapsed().as_secs() < 60 { return n.clone(); }
    let n = std::sync::Arc::new(walk_names(vault, true));
    *last = Some((vault.to_path_buf(), web_time::Instant::now(), n.clone()));
    n
}

const INTERNAL_FOLDERS: [&str; 5] = [".obsidian", ".trash", ".git", ".ohmynote", ".assets"];

fn walk_names(vault: &Path, hidden: bool) -> Names {
    let (mut out, mut stack, mut seen) = (Names::new(), vec![(vault.to_path_buf(), false)], 0);
    while let Some((d, inside)) = stack.pop() {
        let Ok(rd) = crate::vfs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 50_000 { return out; }
            let name = e.file_name().to_string_lossy().into_owned();
            let dotted = name.starts_with('.');
            let Ok(kind) = e.file_type() else { continue };
            if kind.fs_is_dir() {
                let enter = inside || if dotted { hidden && !INTERNAL_FOLDERS.contains(&name.to_ascii_lowercase().as_str()) } else { !hidden };
                if enter { stack.push((e.path(), inside || dotted)); }
            } else if kind.fs_is_file() && !dotted {
                out.entry(name.to_lowercase()).or_default().push(e.path());
            }
        }
    }
    out
}

fn group_line(b: &Block, span: (usize, usize)) -> bool {
    b.kind == BlockKind::Text && !b.text.is_empty() && span.1 == span.0 + 1
        && !b.text.text.contains('\n') && !b.text.text.ends_with('\\')
}

fn file_blocks(body: &str) -> (Vec<Block>, Vec<(usize, usize)>) {
    let (blocks, spans) = crate::paste::markdown_to_blocks_with_lines(body, crate::paste::Off { file: true, alt: true, ..Default::default() });
    if blocks.len() < 4 || spans.len() != blocks.len() { return (blocks, spans) }
    let words = |i: usize| group_line(&blocks[i], spans[i]);
    let pair = |i: usize| spans[i].1 == spans[i + 1].0 && words(i) && words(i + 1);
    let mut gaps = (2..blocks.len() - 1).filter(|&i| spans[i - 1].1 < spans[i].0 && pair(i - 2) && pair(i)).peekable();
    if gaps.peek().is_none() { return (blocks, spans) }
    let norm = body.contains('\r').then(|| body.replace("\r\n", "\n").replace('\r', "\n"));
    let lines: Vec<_> = norm.as_deref().unwrap_or(body).split('\n').collect();
    let mut extra = vec![0; blocks.len()];
    for i in gaps {
        if crate::paste::pipe_table(&[lines[spans[i - 1].0], lines[spans[i].0]]).is_some() { continue }
        let gap = &lines[spans[i - 1].1..spans[i].0];
        if gap.iter().all(|l| l.trim().is_empty()) { extra[i] = gap.len().min(8); }
    }
    let mut out = Vec::with_capacity(blocks.len());
    let mut ranges = Vec::with_capacity(blocks.len());
    for ((b, span), n) in blocks.into_iter().zip(spans).zip(extra) {
        for line in span.0 - n..span.0 {
            out.push(Block::text(""));
            ranges.push((line, line + 1));
        }
        out.push(b);
        ranges.push(span);
    }
    (out, ranges)
}

fn grouped_lines(body: &str, opts: &Options) -> Option<String> {
    if !body.contains(BLANK) || opts.attach.is_some_and(|a| !a.lines) { return None }
    if opts.original.is_some_and(|o| o.lines().any(|l| l.trim() == BLANK)) { return None }
    let fresh = opts.original.is_none_or(|o| front_matter(o.trim_start_matches('\u{feff}')).1.trim().is_empty());
    let (blocks, spans) = crate::paste::markdown_to_blocks_with_lines(body, crate::paste::Off { file: true, alt: true, ..Default::default() });
    if blocks.len() < 5 || blocks.len() != spans.len() { return None }
    let lines: Vec<_> = body.split_inclusive('\n').collect();
    if lines.iter().any(|l| l.strip_suffix("\r\n").unwrap_or(l).contains('\r')) { return None }
    let plain = |i: usize| group_line(&blocks[i], spans[i]);
    let mut remove = vec![false; lines.len()];
    let mut changed = false;
    let spacer = |i: usize| blocks[i].kind == BlockKind::Text && blocks[i].text.is_empty() && lines[spans[i].0].trim_end() == BLANK;
    let mut i = 2;
    while i + 2 < blocks.len() {
        if !spacer(i) { i += 1; continue }
        let start = i;
        while i < blocks.len() && spacer(i) { i += 1; }
        if i + 1 >= blocks.len() { break }
        if ![start - 2, start - 1, i, i + 1].into_iter().all(plain) { continue }
        if !fresh && (spans[start - 2].1 != spans[start - 1].0 || spans[i].1 != spans[i + 1].0) { continue }
        let mut a = start - 2;
        let mut b = i + 1;
        if fresh {
            while a > 0 && plain(a - 1) { a -= 1; }
            while b + 1 < blocks.len() && plain(b + 1) { b += 1; }
        }
        for j in a..b {
            for k in spans[j].1..spans[j + 1].0 {
                if lines[k].trim().is_empty() { remove[k] = true; }
            }
        }
        for span in &spans[start..i] { remove[span.0] = true; }
        changed = true;
    }
    if !changed { return None }
    let mut out = String::with_capacity(body.len());
    for (line, strip) in lines.into_iter().zip(remove) {
        if !strip { out.push_str(line); }
        else if let Some(rest) = line.strip_prefix(BLANK) { out.push_str(rest); }
    }
    Some(out)
}

pub fn parse_file_with_gaps(text: &str, title: &str, base: Option<&Path>) -> (Document, Vec<usize>) {
    let text = text.trim_start_matches('\u{feff}');
    let (front, body) = front_matter(text);
    let norm: std::borrow::Cow<'_, str> = if body.contains('\r') {
        std::borrow::Cow::Owned(body.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(body)
    };
    let (mut blocks, spans) = file_blocks(&norm);
    decode_annotation_spans(&mut blocks);
    let lines: Vec<&str> = norm.trim_end_matches('\n').split('\n').collect();
    let gaps = spans.iter().enumerate().map(|(ix, &(start, _))| {
        if ix == 0 { return 0 }
        let prev_end = spans[ix - 1].1;
        lines.get(prev_end..start).unwrap_or(&[]).iter().filter(|l| l.trim().is_empty()).count()
    }).collect();
    if let Some(dir) = base {
        resolve_images(&mut blocks, dir);
    }
    if blocks.is_empty() {
        blocks.push(Block::text(""));
    }
    (Document { title: RichText::plain(title), icon: None, cover: None, blocks, props: Some(front_yaml(front).to_string()), comments: vec![] }, gaps)
}

pub fn parse_file(text: &str, title: &str, base: Option<&Path>) -> Document {
    let text = text.trim_start_matches('\u{feff}');
    let (front, body) = front_matter(text);
    let mut blocks = file_blocks(body).0;
    decode_annotation_spans(&mut blocks);
    if let Some(dir) = base {
        resolve_images(&mut blocks, dir);
    }
    if blocks.is_empty() {
        blocks.push(Block::text(""));
    }
    Document { title: RichText::plain(title), icon: None, cover: None, blocks, props: Some(front_yaml(front).to_string()), comments: vec![] }
}

pub fn write_file(doc: &Document, front: &str, base: Option<&Path>) -> String {
    write_file_with(doc, front, &Options { in_place: true, base, ..Default::default() }).text
}

pub fn write_file_with(doc: &Document, front: &str, opts: &Options) -> Export {
    let refs = opts.original.filter(|o| o.contains("]:")).map(|o| crate::paste::link_defs(&o.lines().collect::<Vec<_>>())).filter(|d| !d.is_empty());
    let opts = Options { in_place: true, file: true, library_dir: opts.library_dir, base: opts.base, name: opts.name, copied: opts.copied, original: opts.original, wiki: opts.wiki, dir: opts.dir, mentions: opts.mentions, attach: opts.attach, refs: refs.as_ref(), ..Default::default() };
    let mut w = Writer { opts: &opts, files: vec![], generated: vec![], missing: 0, nest: None };
    let _bare = BareHtml::set(opts.original.is_none());
    let mut pieces = w.pieces(&doc.blocks);
    w.lines(&mut pieces);
    let blank = |p: &Piece| p.text.lines().all(|l| l.trim() == BLANK);
    let own = opts.original.map_or(0, |o| front_matter(o.trim_start_matches('\u{feff}')).1.lines().map(str::trim).filter(|l| !l.is_empty()).rev().take_while(|l| *l == BLANK).count());
    while pieces.iter().rev().take_while(|p| blank(p)).count() > own { pieces.pop(); }
    let canonical = joined(&pieces);
    let body = match opts.original {
        Some(original) => preserve_best(original, &pieces, &canonical, &opts),
        None => canonical.clone(),
    };
    let body = grouped_lines(&body, &opts).filter(|s| reads_as(s, &canonical, &opts)).unwrap_or(body);
    let body = if front.is_empty() { not_front_matter(body) } else { body };
    let text = if body.trim().is_empty() { front.to_string() } else if front.is_empty() || front.ends_with('\n') { format!("{front}{body}") } else { format!("{front}\n{body}") };
    Export { text, files: w.files, generated: vec![], missing: 0 }
}

struct PreparedBody<'a> {
    norm: &'a str,
    line_ranges: Vec<(usize, usize)>,
    old: Vec<(String, (usize, usize), bool)>,
    matched: Vec<Option<usize>>,
    at: Vec<Option<usize>>,
}

impl<'a> PreparedBody<'a> {
    fn new(norm: &'a str, pieces: &[Piece], opts: &Options) -> Option<Self> {
        let (mut blocks, mut spans) = file_blocks(norm);
        decode_annotation_spans(&mut blocks);
        if blocks.len() != spans.len() { return None; }
        let mut line_ranges = Vec::new();
        let mut start = 0usize;
        for (idx, b) in norm.bytes().enumerate() {
            if b == b'\n' {
                line_ranges.push((start, idx));
                start = idx + 1;
            }
        }
        line_ranges.push((start, norm.len()));
        let last = line_ranges.len() - norm.ends_with('\n') as usize;
        for (a, b) in &mut spans { (*a, *b) = ((*a).min(last), (*b).min(last)); }
        let absolute: Vec<bool> = blocks.iter().map(|b| opts.dir.is_some() && stale(b, opts, true)).collect();
        if let Some(dir) = opts.base { resolve_images(&mut blocks, dir); }
        if let Some(dir) = opts.dir { resolve_present(&mut blocks, dir); }
        if let Some((dir, vault)) = opts.wiki { wiki_images(&mut blocks, dir, vault); }
        let mut old: Vec<(String, (usize, usize), bool)> = Vec::with_capacity(blocks.len());
        {
            let mut w = Writer { opts, files: vec![], generated: vec![], missing: 0, nest: None };
            let mut prev_list = false;
            let mut seq = 0u32;
            for ((b, span), absolute) in blocks.iter().zip(&spans).zip(absolute) {
                let list = b.kind.is_list();
                match &b.kind {
                    BlockKind::Ordered { seq: Some(n) } => seq = *n,
                    BlockKind::Ordered { seq: None } => seq = if prev_list && seq > 0 { seq + 1 } else { 1 },
                    _ => seq = 0,
                }
                let s = w.block(b, seq);
                if s.is_empty() && !list { continue; }
                let s = match s.strip_prefix(' ') { Some(rest) if prev_list && !list && opts.file && b.kind == BlockKind::Text => format!("&#32;{rest}"), _ => s };
                let s = if absolute || (opts.dir.is_some() && stale(b, opts, false)) { format!("{s}\u{0}") } else { s };
                old.push((s, *span, b.kind == BlockKind::Text && b.children.is_empty()));
                prev_list = list;
            }
        }
        let old_refs: Vec<&str> = old.iter().map(|o| o.0.as_str()).collect();
        let new_refs: Vec<&str> = pieces.iter().map(|p| p.text.as_str()).collect();
        let matched = match_pieces(&old_refs, &new_refs);
        let mut used = vec![false; old.len()];
        for &m in &matched {
            if let Some(k) = m {
                used[k] = true;
            }
        }
        let mut at: Vec<Option<usize>> = vec![None; pieces.len()];
        for j in 0..pieces.len() {
            at[j] = matched[j].or_else(|| {
                let next = if j == 0 { 0 } else { at[j - 1]? + 1 };
                (next < old.len() && !used[next]).then_some(next)
            });
        }
        Some(Self { norm, line_ranges, old, matched, at })
    }

    fn slice_lines(&self, (a, b): (usize, usize)) -> &'a str {
        if a >= b { return ""; }
        &self.norm[self.line_ranges[a].0..self.line_ranges[b - 1].1]
    }

    fn line_str(&self, idx: usize) -> &'a str {
        let (s, e) = self.line_ranges[idx];
        &self.norm[s..e]
    }

    fn push_gap(&self, out: &mut String, a: usize, b: usize) {
        out.push('\n');
        if a < b {
            out.push_str(self.slice_lines((a, b)));
            out.push('\n');
        }
    }

    fn render(&self, pieces: &[Piece], opts: &Options, strict: bool, least: bool) -> String {
        let tight_at = |k: usize| k > 0 && k < self.old.len() && self.old[k - 1].2 && self.old[k].2 && self.old[k - 1].1.1 == self.old[k].1.0;
        let mut out = String::with_capacity(self.norm.len() + 64);
        let soft_writer = Writer { opts, files: vec![], generated: vec![], missing: 0, nest: None };
        let breaks = |k: usize| tight_at(k + 1) && { let t = self.slice_lines(self.old[k].1); crate::paste::escaped(t.as_bytes(), t.len()) };
        let mut hold_next = String::new();
        for (j, p) in pieces.iter().enumerate() {
            let m = self.matched[j];
            let end = out.len();
            let sep = if !strict && j > 0 && p.para && pieces[j - 1].para && p.sep == "\n\n"
                && (self.at[j].is_some_and(tight_at) || self.at[j - 1].is_some_and(|k| tight_at(k + 1) || (k + 1 == self.old.len() && tight_at(k)))) { "\n" } else { p.sep };
            match (j, self.at[j]) {
                (0, Some(0)) => {
                    let lead_end = self.old[0].1.0;
                    if lead_end > 0 {
                        out.push_str(self.slice_lines((0, lead_end)));
                        out.push('\n');
                    }
                }
                (0, _) => {}
                (_, Some(k)) if k > 0 && self.at[j - 1] == Some(k - 1) => {
                    let (ga, gb) = (self.old[k - 1].1.1, self.old[k].1.0);
                    let (line_count, tight) = (1 + (gb - ga), sep == "\n");
                    let edited = m.is_none() || self.matched[j - 1].is_none();
                    let lists = pieces[j - 1].list && p.list;
                    let soft = soft_writer.soft(&pieces[j - 1], p);
                    let html = pieces[j - 1].html || p.html;
                    let keep = if soft || html && !strict { true } else if strict { (line_count == 1) == tight } else { !edited || ((!tight || lists) && line_count >= 2) };
                    if keep {
                        self.push_gap(&mut out, ga, gb);
                    } else {
                        out.push_str(sep);
                    }
                }
                _ => out.push_str(sep),
            }
            let hold = std::mem::take(&mut hold_next);
            if p.para && &out[end..] == "\n" { out.insert_str(end, &hold); }
            match m {
                Some(k) if breaks(k) => {
                    let t = self.slice_lines(self.old[k].1);
                    let words = t[..t.len() - 1].trim_end();
                    out.push_str(words);
                    hold_next = t[words.len()..].to_string();
                }
                Some(k) if strict && p.text == BLANK && self.line_str(self.old[k].1.0).trim().is_empty() => out.push_str(BLANK),
                Some(k) => out.push_str(self.slice_lines(self.old[k].1)),
                None => {
                    let was = self.at[j].map(|k| self.slice_lines(self.old[k].1)).unwrap_or("");
                    let edited = |text: &str, was: &str| if least { least_escaped(&as_written(text, was, opts), text, was, opts) } else { text.to_string() };
                    match p.nest.as_deref().and_then(|(head, kids)| nested_kept(head, kids, was, self.at[j].map(|k| self.old[k].0.as_str()), opts, strict, least, &edited)) {
                        Some(s) => out.push_str(&s),
                        None => out.push_str(&edited(&p.text, was)),
                    }
                    if p.para && self.at[j].is_some_and(breaks) { hold_next.push('\\'); }
                }
            }
            if p.para && hold_next.is_empty() && crate::paste::escaped(out.as_bytes(), out.len()) { hold_next.push('\\'); }
        }
        match (self.at.last().copied().flatten(), self.old.last()) {
            (Some(k), Some((_, (_, end), _))) if k + 1 == self.old.len() => {
                out.push('\n');
                out.push_str(self.slice_lines((*end, self.line_ranges.len())));
                if !out.ends_with('\n') { out.push('\n'); }
            }
            _ if out.is_empty() => {}
            _ => {
                let n = out.trim_end().len();
                out.truncate(n);
                out.push('\n');
            }
        }
        if !self.norm.trim().is_empty() && !self.norm.ends_with('\n') && out.ends_with('\n') && !out.ends_with("\n\n") { out.pop(); }
        out
    }
}

fn joined_window(pieces: &[Piece]) -> String {
    let cap: usize = pieces.iter().enumerate().map(|(i, p)| if i == 0 { 0 } else { p.sep.len() } + p.text.len()).sum();
    let mut out = String::with_capacity(cap + 1);
    for (i, p) in pieces.iter().enumerate() {
        if i > 0 { out.push_str(p.sep); }
        out.push_str(&p.text);
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    out
}

fn restore_link_defs(mut out: String, norm: &str, link_defs: &[&str], all_blank_or_def: bool) -> String {
    if link_defs.is_empty() { return out; }
    let kept: std::collections::HashSet<&str> = out.lines().collect();
    let lost: Vec<&str> = link_defs.iter().copied().filter(|l| !kept.contains(l)).collect();
    if !lost.is_empty() && out.trim().is_empty() && all_blank_or_def {
        out = norm.trim_start_matches('\n').to_string();
    } else if !lost.is_empty() {
        let n = out.trim_end().len();
        out.truncate(n);
        out = format!("{out}{}{}\n", if out.is_empty() { "" } else { "\n\n" }, lost.join("\n"));
        if !norm.ends_with('\n') && norm.trim_end().ends_with(lost[lost.len() - 1]) { out.pop(); }
    }
    out
}

fn preserve_norm_attempts(norm: &str, pieces: &[Piece], canonical: &str, opts: &Options) -> (Option<String>, String) {
    let Some(prepared) = PreparedBody::new(norm, pieces, opts) else {
        let fallback = canonical.to_string();
        let ok = reads_as(&fallback, canonical, opts).then(|| fallback.clone());
        return (ok, fallback);
    };
    let norm_lines: Vec<&str> = if norm.contains("]:") { norm.lines().collect() } else { Vec::new() };
    let link_defs: Vec<&str> = if norm_lines.is_empty() {
        Vec::new()
    } else {
        crate::paste::unfenced(&norm_lines).filter(|l| crate::paste::link_def(l).is_some()).collect()
    };
    let all_blank_or_def = !link_defs.is_empty() && norm_lines.iter().all(|l| l.trim().is_empty() || crate::paste::link_def(l).is_some());
    let mut tried: Vec<String> = Vec::with_capacity(4);
    let mut first_body: Option<String> = None;
    for (strict, least) in [(false, true), (true, true), (false, false), (true, false)] {
        let out = restore_link_defs(prepared.render(pieces, opts, strict, least), norm, &link_defs, all_blank_or_def);
        if first_body.is_none() {
            first_body = Some(out.clone());
        }
        if tried.iter().any(|prev| prev == &out) {
            continue;
        }
        if reads_as(&out, canonical, opts) {
            return (Some(out), first_body.unwrap_or_default());
        }
        tried.push(out);
    }
    (None, first_body.unwrap_or_default())
}

fn try_preserve_window(norm: &str, pieces: &[Piece], canonical: &str, opts: &Options) -> Option<String> {
    if opts.dir.is_some()
        || opts.wiki.is_some()
        || opts.refs.is_some()
        || opts.attach.is_some_and(|a| a.lines)
        || norm.contains("]:")
        || canonical.contains("]:")
        || norm.contains(BLANK)
        || canonical.contains(BLANK)
        || norm.contains('\r')
        || pieces.is_empty()
    {
        return None;
    }
    let mut starts = Vec::with_capacity(pieces.len());
    let mut ends = Vec::with_capacity(pieces.len());
    let mut pos = 0usize;
    for p in pieces {
        pos += p.sep.len();
        starts.push(pos);
        pos += p.text.len();
        ends.push(pos);
    }
    if ends.last().copied().unwrap_or(0) + 1 != canonical.len() {
        return None;
    }
    let canon_body = &canonical[..canonical.len() - 1];
    let norm_body = norm.strip_suffix('\n').unwrap_or(norm);
    if norm_body == canon_body {
        return Some(norm.to_string());
    }
    if pieces.len() < 24 {
        return None;
    }
    let nb = norm_body.as_bytes();
    let cb = canon_body.as_bytes();
    let min_len = nb.len().min(cb.len());
    let pref = nb.iter().zip(cb).position(|(a, b)| a != b).unwrap_or(min_len);
    let max_suff = min_len - pref;
    let suff = nb.iter().rev().zip(cb.iter().rev()).take(max_suff).position(|(a, b)| a != b).unwrap_or(max_suff);

    let safe_outside = |p: &Piece| !p.html && !p.text.contains("````") && !p.text.contains("~~~") && !p.text.contains("$$");
    let clean_cut = |p: &Piece| {
        p.para
            && !p.html
            && !p.list
            && !p.text.is_empty()
            && !p.text.contains('\n')
            && !p.text.ends_with('\\')
            && !p.text.starts_with(['>', '#', ' ', '\t', '|', '-', '+', '*', '<', '`', '~', '$'])
    };

    let mut cut_lo = 0usize;
    for i in 0..pieces.len() {
        if !safe_outside(&pieces[i]) || ends[i] > pref {
            break;
        }
        if i >= 3
            && pieces[i - 1].sep == "\n\n"
            && pieces[i].sep == "\n\n"
            && pieces.get(i + 1).is_none_or(|p| p.sep == "\n\n")
            && clean_cut(&pieces[i - 2])
            && clean_cut(&pieces[i - 1])
            && clean_cut(&pieces[i])
        {
            cut_lo = i;
        }
    }

    let mut cut_hi = pieces.len();
    for i in (cut_lo + 1..pieces.len()).rev() {
        if !safe_outside(&pieces[i]) {
            break;
        }
        if cb.len() - starts[i - 1] > suff {
            break;
        }
        if i + 3 <= pieces.len()
            && pieces[i - 1].sep == "\n\n"
            && pieces[i].sep == "\n\n"
            && pieces[i + 1].sep == "\n\n"
            && clean_cut(&pieces[i - 1])
            && clean_cut(&pieces[i])
            && clean_cut(&pieces[i + 1])
        {
            cut_hi = i;
        }
    }

    if cut_lo >= cut_hi || cut_lo + (pieces.len() - cut_hi) < 16 {
        return None;
    }

    let win_start = if cut_lo > 0 { starts[cut_lo] } else { 0 };
    let win_pieces = &pieces[cut_lo..cut_hi];
    let win_canonical = joined_window(win_pieces);
    if cut_hi < pieces.len() {
        let norm_cut_hi_sep = norm_body.len().checked_sub(cb.len() - ends[cut_hi - 1])?;
        if win_start >= norm_cut_hi_sep || norm.as_bytes().get(norm_cut_hi_sep) != Some(&b'\n') {
            return None;
        }
        let win_norm = &norm[win_start..norm_cut_hi_sep + 1];
        let (Some(win_out), _) = preserve_norm_attempts(win_norm, win_pieces, &win_canonical, opts) else {
            return None;
        };
        if !win_out.ends_with('\n') || win_out.ends_with("\n\n") {
            return None;
        }
        let mut out = String::with_capacity(win_start + win_out.len() + (norm.len() - norm_cut_hi_sep));
        out.push_str(&norm[..win_start]);
        out.push_str(&win_out[..win_out.len() - 1]);
        out.push_str(&norm[norm_cut_hi_sep..]);
        Some(out)
    } else {
        let win_norm = &norm[win_start..];
        let (Some(win_out), _) = preserve_norm_attempts(win_norm, win_pieces, &win_canonical, opts) else {
            return None;
        };
        let mut out = String::with_capacity(win_start + win_out.len());
        out.push_str(&norm[..win_start]);
        out.push_str(&win_out);
        Some(out)
    }
}

fn preserve_best(original: &str, pieces: &[Piece], canonical: &str, opts: &Options) -> String {
    let (_, orig_body) = front_matter(original.trim_start_matches('\u{feff}'));
    let crlf = orig_body.contains("\r\n");
    let norm: std::borrow::Cow<'_, str> = if crlf {
        std::borrow::Cow::Owned(orig_body.replace("\r\n", "\n"))
    } else {
        std::borrow::Cow::Borrowed(orig_body)
    };
    if let Some(fast) = try_preserve_window(&norm, pieces, canonical, opts) {
        return if crlf { fast.replace('\n', "\r\n") } else { fast };
    }
    let (found, first_body) = preserve_norm_attempts(&norm, pieces, canonical, opts);
    if let Some(body) = found {
        return if crlf { body.replace('\n', "\r\n") } else { body };
    }
    if reads_as(canonical, canonical, opts) {
        canonical.to_string()
    } else if crlf {
        first_body.replace('\n', "\r\n")
    } else {
        first_body
    }
}

fn preserve_body(norm: &str, pieces: &[Piece], opts: &Options, strict: bool, least: bool) -> String {
    match PreparedBody::new(norm, pieces, opts) {
        Some(prepared) => prepared.render(pieces, opts, strict, least),
        None => joined(pieces),
    }
}

#[allow(clippy::too_many_arguments)]
fn nested_kept(head: &str, kids: &[Piece], was: &str, was_written: Option<&str>, opts: &Options, strict: bool, least: bool, edited: &dyn Fn(&str, &str) -> String) -> Option<String> {
    let (was_head, rest) = was.split_once('\n')?;
    if head.contains('\n') || rest.trim().is_empty() { return None; }
    let first = rest.lines().find(|l| !l.trim().is_empty())?;
    let prefix = &first[..first.len() - first.trim_start().len()];
    if prefix.is_empty() || !rest.lines().all(|l| l.trim().is_empty() || l.starts_with(prefix)) { return None; }
    let inner: String = rest.lines().map(|l| l.strip_prefix(prefix).unwrap_or("")).collect::<Vec<_>>().join("\n");
    let kids = preserve_body(&inner, kids, opts, strict, least);
    let kids = kids.trim_end_matches('\n').lines().map(|l| if l.is_empty() { String::new() } else { format!("{prefix}{l}") }).collect::<Vec<_>>().join("\n");
    let head = if was_written.and_then(|w| w.lines().next()) == Some(head) { was_head.to_string() } else { edited(head, was_head) };
    Some(format!("{head}\n{kids}"))
}

fn as_written(text: &str, was: &str, opts: &Options) -> String {
    if was.is_empty() { return text.to_string(); }
    let canonical = format!("{}\n", text.trim_end());
    let mut out = text.to_string();
    let try_it = |out: &mut String, next: String| if reads_as(&next, &canonical, opts) { *out = next };
    let was_t = was.trim_start();
    let (new_lines, was_lines): (Vec<&str>, Vec<&str>) = (out.lines().collect(), was.lines().collect());
    if new_lines.len() == was_lines.len() {
        let marker = |l: &str| -> Option<(usize, usize)> {
            let t = l.trim_start();
            let at = l.len() - t.len();
            let n = t.bytes().take_while(u8::is_ascii_digit).count();
            let len = if t.starts_with(['-', '*', '+']) { 1 } else if (1..=9).contains(&n) && t[n..].starts_with(['.', ')']) { n + 1 } else { return None };
            t[len..].starts_with([' ', '\t']).then_some((at, len))
        };
        let next = new_lines.iter().zip(&was_lines).map(|(l, w)| match (marker(l), marker(w)) {
            (Some((a, n)), Some((b, m))) => {
                let mut line = format!("{}{}{}", &l[..a], &w[b..b + m], &l[a + n..]);
                let box_at = a + m + 1;
                if line.get(box_at..box_at + 3) == Some("[x]") && w.get(b + m + 1..b + m + 4) == Some("[X]") { line.replace_range(box_at..box_at + 3, "[X]"); }
                line
            }
            _ => l.to_string(),
        }).collect::<Vec<_>>().join("\n");
        try_it(&mut out, next);
    }
    let blank_quote = |l: &str| !l.is_empty() && l.trim_end().chars().all(|c| c == '>' || c == ' ');
    if was_t.starts_with('>') && !was.lines().any(blank_quote) && out.lines().any(blank_quote) {
        let next = out.lines().filter(|l| !blank_quote(l)).collect::<Vec<_>>().join("\n");
        try_it(&mut out, next);
    }
    if let (Some(row), Some(was_row)) = (out.lines().nth(1), was.lines().nth(1)) && out.starts_with('|') && was_t.starts_with('|') {
        let aligns = |r: &str| -> Option<Vec<u8>> {
            let cells: Vec<&str> = r.trim().trim_matches('|').split('|').map(str::trim).collect();
            let rule = |c: &&str| !c.is_empty() && c.trim_matches(':').chars().all(|x| x == '-');
            cells.iter().all(rule).then(|| cells.iter().map(|c| match (c.starts_with(':'), c.ends_with(':')) { (true, true) => 2, (false, true) => 1, _ => 0 }).collect())
        };
        if aligns(row).is_some() && aligns(row) == aligns(was_row) && row != was_row {
            let next = out.replacen(row, was_row, 1);
            try_it(&mut out, next);
        }
    }
    if was.lines().any(|l| l.starts_with('\t')) && !was.lines().any(|l| l.starts_with("    ")) {
        let next = out.lines().map(|l| { let n = (l.len() - l.trim_start_matches(' ').len()) / 4; format!("{}{}", "\t".repeat(n), &l[n * 4..]) }).collect::<Vec<_>>().join("\n");
        try_it(&mut out, next);
    }
    if let (Some(first), Some(was_first)) = (out.lines().next().filter(|l| l.starts_with("```")), was_t.lines().next()) {
        let label = first.trim_start_matches('`');
        let was_label = was_first.trim_start_matches(['`', '~']).split_whitespace().next().unwrap_or("");
        let mut next = out.clone();
        if !label.is_empty() && label != was_label && crate::lang::from_token(label) == crate::lang::from_token(was_label) {
            next = next.replacen(first, &format!("{}{was_label}", &first[..first.len() - label.len()]), 1);
        }
        if was_first.starts_with("~~~") && !out.contains("~~~") && next.ends_with("```") {
            let ticks = first.len() - label.len();
            next = format!("{}{}{}", "~".repeat(ticks), &next[ticks..next.len() - ticks], "~".repeat(ticks));
        }
        try_it(&mut out, next);
    }
    if let Some(refs) = opts.refs {
        for (raw, text, url) in crate::paste::with_refs(refs, || crate::paste::ref_links(was)) {
            let head = format!("[{text}](");
            let Some(at) = out.find(&head) else { continue };
            let Some(end) = out[at + head.len()..].find(')').map(|e| at + head.len() + e + 1) else { continue };
            if !out[at + head.len()..end - 1].trim_matches(['<', '>']).contains(url.as_str()) { continue }
            let next = format!("{}{raw}{}", &out[..at], &out[end..]);
            try_it(&mut out, next);
        }
    }
    out
}

fn least_escaped(text: &str, canonical: &str, was: &str, opts: &Options) -> String {
    let escapes = |s: &str| -> Vec<usize> {
        let mut at = vec![];
        let mut it = s.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            if c == '\\' && it.peek().is_some_and(|(_, n)| n.is_ascii_punctuation()) { at.push(i); it.next(); }
        }
        at
    };
    let key = |s: &str, i: usize| { let mut e = (i + 12).min(s.len()); while !s.is_char_boundary(e) { e -= 1; } s[i..e].to_string() };
    let written: Vec<String> = escapes(was).into_iter().map(|i| key(was, i)).collect();
    let at: Vec<usize> = escapes(text).into_iter().filter(|&i| !written.iter().any(|k| text[i..].starts_with(k.as_str()))).collect();
    if at.is_empty() { return text.to_string(); }
    let canonical = format!("{}\n", canonical.trim_end());
    let without = |drop: &[usize]| -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for &i in drop { out.push_str(&text[last..i]); last = i + 1; }
        out.push_str(&text[last..]);
        out
    };
    let ok = |drop: &[usize]| reads_as(&without(drop), &canonical, opts);
    if ok(&at) { return without(&at); }
    let mut drop: Vec<usize> = vec![];
    for &i in at.iter().take(64) {
        drop.push(i);
        if !ok(&drop) { drop.pop(); }
    }
    without(&drop)
}

fn joined_raw(pieces: &[Piece]) -> String {
    let cap: usize = pieces.iter().map(|p| p.sep.len() + p.text.len()).sum();
    let mut out = String::with_capacity(cap);
    for p in pieces {
        out.push_str(p.sep);
        out.push_str(&p.text);
    }
    out
}

fn joined(pieces: &[Piece]) -> String {
    let mut out = joined_raw(pieces);
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    out
}

fn reads_as(body: &str, canonical: &str, opts: &Options) -> bool {
    let read = || file_blocks(body).0;
    let mut blocks = match opts.refs { Some(r) => crate::paste::with_refs(r, read), None => read() };
    decode_annotation_spans(&mut blocks);
    if let Some(dir) = opts.base { resolve_images(&mut blocks, dir); }
    if let Some(dir) = opts.dir { resolve_present(&mut blocks, dir); }
    if let Some((dir, vault)) = opts.wiki { wiki_images(&mut blocks, dir, vault); }
    let mut w = Writer { opts, files: vec![], generated: vec![], missing: 0, nest: None };
    let mut pieces = w.pieces(&blocks);
    w.lines(&mut pieces);
    joined(&pieces) == canonical
}

fn match_pieces(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let mut out = vec![None; new.len()];
    let mut a = 0;
    while a < old.len() && a < new.len() && old[a] == new[a] { out[a] = Some(a); a += 1; }
    let (mut eo, mut en) = (old.len(), new.len());
    while eo > a && en > a && old[eo - 1] == new[en - 1] { eo -= 1; en -= 1; out[en] = Some(eo); }
    let (o, n) = (&old[a..eo], &new[a..en]);
    if o.is_empty() || n.is_empty() || o.len() * n.len() > 4_000_000 { return out; }
    let mut ids: rustc_hash::FxHashMap<&str, u32> = rustc_hash::FxHashMap::with_capacity_and_hasher(o.len() + n.len(), Default::default());
    let mut next_id = 0u32;
    let oa: Vec<u32> = o.iter().map(|&s| *ids.entry(s).or_insert_with(|| { let id = next_id; next_id += 1; id })).collect();
    let na: Vec<u32> = n.iter().map(|&s| *ids.entry(s).or_insert_with(|| { let id = next_id; next_id += 1; id })).collect();
    let n_len = oa.len();
    let m_len = na.len();
    let max_d = (n_len + m_len).min(1024);
    let offset = max_d as isize;
    let mut v = vec![0usize; 2 * max_d + 1];
    let mut trace: Vec<Vec<usize>> = Vec::new();
    let mut found_d = None;
    'myers: for d in 0..=max_d {
        let mut snap = Vec::with_capacity(d + 1);
        let mut k = -(d as isize);
        while k <= d as isize {
            let x = if k == -(d as isize) || (k != d as isize && v[(k - 1 + offset) as usize] < v[(k + 1 + offset) as usize]) {
                v[(k + 1 + offset) as usize]
            } else {
                v[(k - 1 + offset) as usize] + 1
            };
            let mut x = x;
            let mut y = (x as isize - k) as usize;
            while x < n_len && y < m_len && oa[x] == na[y] {
                x += 1;
                y += 1;
            }
            v[(k + offset) as usize] = x;
            snap.push(x);
            if x >= n_len && y >= m_len {
                trace.push(snap);
                found_d = Some(d);
                break 'myers;
            }
            k += 2;
        }
        trace.push(snap);
    }
    if let Some(d_end) = found_d {
        let mut x = n_len;
        let mut y = m_len;
        for d in (1..=d_end).rev() {
            let k = x as isize - y as isize;
            let prev = &trace[d - 1];
            let prev_at = |pk: isize| prev[((pk + (d as isize - 1)) / 2) as usize];
            let prev_k = if k == -(d as isize) || (k != d as isize && prev_at(k - 1) < prev_at(k + 1)) {
                k + 1
            } else {
                k - 1
            };
            let prev_x = prev_at(prev_k);
            let prev_y = (prev_x as isize - prev_k) as usize;
            while x > prev_x && y > prev_y {
                x -= 1;
                y -= 1;
                out[a + y] = Some(a + x);
            }
            x = prev_x;
            y = prev_y;
        }
        while x > 0 && y > 0 {
            x -= 1;
            y -= 1;
            out[a + y] = Some(a + x);
        }
        return out;
    }
    let w = m_len + 1;
    let mut lcs = vec![0u32; (n_len + 1) * w];
    for i in (0..n_len).rev() {
        for j in (0..m_len).rev() {
            lcs[i * w + j] = if oa[i] == na[j] { lcs[(i + 1) * w + j + 1] + 1 } else { lcs[(i + 1) * w + j].max(lcs[i * w + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n_len && j < m_len {
        if oa[i] == na[j] { out[a + j] = Some(a + i); i += 1; j += 1; }
        else if lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] { i += 1; }
        else { j += 1; }
    }
    out
}

fn table(t: &Table, file: bool, files: &mut impl FnMut(&InlineKind) -> Option<String>) -> String {
    let cols = t.rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let mut cell = |c: &TableCell| {
        let s = if c.blocks.iter().any(|b| matches!(b.kind, BlockKind::Todo { .. })) {
            let mut lines = vec![];
            for b in &c.blocks {
                let mut at = 0;
                for (n, line) in b.text.text.split('\n').enumerate() {
                    let s = inline(&b.text.slice(at..at + line.len()), files);
                    at += line.len() + 1;
                    lines.push(match b.kind {
                        BlockKind::Todo { done } if n == 0 => format!("{}{}{s}", if done { "[x]" } else { "[ ]" }, if s.is_empty() { "" } else { " " }),
                        _ => s,
                    });
                }
            }
            lines.join("<br>").replace('|', "\\|")
        } else {
            let mut text = RichText::default();
            for b in c.blocks.iter().filter(|b| !inline(&b.text, files).is_empty()) {
                if !text.is_empty() { text.push("\n", Marks::default()) }
                text.append(&b.text);
            }
            inline(&text, files).replace('|', "\\|")
        };
        if file { hold_end(hold_lead(s, true)) } else { s }
    };
    let mut row = |r: &Vec<TableCell>| {
        let mut cells: Vec<String> = r.iter().map(&mut cell).collect();
        cells.resize(cols, String::new());
        format!("| {} |", cells.join(" | "))
    };
    let sep = |c: usize| {
        let of = |r: &Vec<TableCell>| r.get(c).and_then(|x| x.blocks.first()).map(|b| b.align);
        let n = |a| t.rows.iter().filter(|r| of(r) == Some(a)).count();
        let head = t.rows.first().and_then(of).unwrap_or_default();
        let a = [Align::Left, Align::Center, Align::Right].into_iter().fold(head, |best, a| if n(a) > n(best) { a } else { best });
        match a {
            Align::Left => " --- |",
            Align::Center => " :---: |",
            Align::Right => " ---: |",
            Align::Justify => " --- |",
        }
    };
    let mut lines = vec![];
    let mut rows = t.rows.iter();
    match rows.next() {
        Some(r) => lines.push(row(r)),
        None => lines.push(row(&vec![])),
    }
    lines.push(format!("|{}", (0..cols).map(sep).collect::<String>()));
    lines.extend(rows.map(row));
    let body = lines.join("\n");
    match t.caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => {
            static MATH: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$[^$\r\n]+\$").unwrap());
            let (mut out, mut end) = (String::new(), 0);
            for m in MATH.find_iter(c) {
                out.push_str(&escape(&c[end..m.start()]));
                out.push_str(m.as_str());
                end = m.end();
            }
            out.push_str(&escape(&c[end..]));
            format!("{}\n\n{body}", hold_start(out))
        }
        None => body,
    }
}

fn indent(s: &str, prefix: &str) -> String {
    s.lines()
        .map(|l| if l.is_empty() && prefix.trim().is_empty() { String::new() } else { format!("{prefix}{l}").trim_end().to_string() })
        .collect::<Vec<_>>()
        .join("\n")
}

pub const BLANK: &str = "&nbsp;";

fn hold_end(s: String) -> String {
    match s.chars().next_back().filter(|c| c.is_whitespace()) {
        Some(c) => format!("{}&#{};", &s[..s.len() - c.len_utf8()], c as u32),
        None => s,
    }
}

fn hold_lead(s: String, all: bool) -> String {
    let n = s.len() - if all { s.trim_start() } else { s.trim_start_matches([' ', '\t']) }.len();
    if n == 0 || !all && !s[..n].contains('\t') { return s }
    format!("{}{}", s[..n].chars().map(|c| format!("&#{};", c as u32)).collect::<String>(), &s[n..])
}

fn hold_start(s: String) -> String {
    let Some(&b0) = s.as_bytes().first() else { return s };
    if (b0 < 0x80 && !matches!(b0, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C | b'#' | b'>' | b'-' | b'+' | b'0'..=b'9'))
        || (b0 >= 0x80 && !matches!(b0, 0xC2 | 0xE1 | 0xE2 | 0xE3))
    {
        return s;
    }
    let lead = s.len() - s.trim_start().len();
    if lead > 0 { return format!("{}{}", &s[..lead], hold_start(s[lead..].to_string())) }
    let rest = |n: usize| s[n..].chars().next().is_none_or(|c| c == ' ' || c == '\t');
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    let at = if hashes > 0 && rest(hashes) || s.starts_with('>')
        || (s.starts_with('-') || s.starts_with('+')) && (rest(1) || s.trim_end().chars().all(|c| c == '-' || c == ' ')) { Some(0) }
        else if (1..=9).contains(&digits) && matches!(s.as_bytes().get(digits), Some(b'.' | b')')) && rest(digits + 1) { Some(digits) }
        else { None };
    match at { Some(i) => format!("{}\\{}", &s[..i], &s[i..]), None => s }
}

thread_local! {
    static BARE_HTML: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

struct BareHtml(bool);
impl BareHtml { fn set(on: bool) -> Self { BareHtml(BARE_HTML.with(|b| b.replace(on))) } }
impl Drop for BareHtml { fn drop(&mut self) { BARE_HTML.with(|b| b.set(self.0)) } }

fn html_mark(tag: &str) -> bool {
    let name: String = tag.trim_start_matches(['<', '/']).chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    name == "u" || name == "br" || (name == "span" && tag.contains("data-mark="))
}

const ESC_CLASS: [u8; 256] = {
    let mut t = [0u8; 256];
    t[b'\\' as usize] = 1;
    t[b'*' as usize] = 1;
    t[b'_' as usize] = 1;
    t[b'`' as usize] = 1;
    t[b'[' as usize] = 1;
    t[b']' as usize] = 1;
    t[b'~' as usize] = 1;
    t[b'<' as usize] = 2;
    t[b'&' as usize] = 2;
    t[b'$' as usize] = 2;
    t
};

fn escape(s: &str) -> String {
    escape_in(s, 0..s.len())
}

fn escape_in(line: &str, r: std::ops::Range<usize>) -> String {
    let mut out = String::with_capacity(r.len());
    escape_in_into(line, r, &mut out);
    out
}

fn escape_in_into(line: &str, r: std::ops::Range<usize>, out: &mut String) {
    let bytes = line.as_bytes();
    let mut chunk = r.start;
    let mut i = r.start;
    while i < r.end {
        let cls = ESC_CLASS[bytes[i] as usize];
        if cls == 0 {
            i += 1;
            continue;
        }
        let escape_it = if cls == 1 {
            true
        } else {
            match bytes[i] {
                b'<' => !(BARE_HTML.with(std::cell::Cell::get)
                    && crate::paste::inline_html(&line[i..]).is_some_and(|n| i + n <= r.end && !html_mark(&line[i..i + n]))),
                b'&' => crate::paste::char_ref(&line[i..]).is_some(),
                b'$' => {
                    let opens = |at: usize| {
                        (at == r.start || crate::paste::math_boundary(line[..at].chars().last()))
                            && !line[at + 1..].starts_with(' ')
                            && bytes[at + 1..].contains(&b'$')
                    };
                    let money = || {
                        line[i + 1..].starts_with(|c: char| c.is_ascii_digit())
                            && line[i + 1..].find('$').map(|k| i + 1 + k).is_some_and(|j| {
                                j < r.end
                                    && !opens(j)
                                    && !line[..j].ends_with('$')
                                    && crate::paste::math_at(line[..i].chars().last(), &line[i..]).is_none()
                            })
                    };
                    opens(i) && !money() || line[..i].ends_with('$')
                }
                _ => unreachable!(),
            }
        };
        if escape_it {
            out.push_str(&line[chunk..i]);
            out.push('\\');
            chunk = i;
        }
        i += 1;
    }
    out.push_str(&line[chunk..r.end]);
}

pub fn annotation_hex(a: &Annotation) -> String {
    let c = crate::palette::text_color(a.resolved_color()).unwrap_or(crate::palette::Rgba { r: 0x24, g: 0x5b, b: 0xdb, a: 1.0 });
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

pub fn annotation_css_with_hex(kind: AnnotationKind, hex: &str) -> String {
    match kind {
        AnnotationKind::Circle => format!("border:1.5px solid {hex};border-radius:999px;padding:0 4px"),
        AnnotationKind::Wavy => format!("text-decoration:underline wavy {hex}"),
        AnnotationKind::Highlight => format!("background-color:{hex}4d;border-radius:3px;padding:0 2px"),
        AnnotationKind::Underline => format!("text-decoration:underline {hex}"),
        AnnotationKind::Line => format!("border-bottom:2px solid {hex}"),
        AnnotationKind::Dotted => format!("text-decoration:underline dotted {hex}"),
        AnnotationKind::Double => format!("text-decoration:underline double {hex}"),
        AnnotationKind::Strike => format!("text-decoration:line-through {hex}"),
        AnnotationKind::Cross => format!("text-decoration:line-through {hex}"),
        AnnotationKind::Arrow => format!("border-bottom:2px solid {hex}"),
        AnnotationKind::Bracket => format!("border-left:2px solid {hex};border-right:2px solid {hex};padding:0 4px"),
        AnnotationKind::Box => format!("border:1.5px solid {hex};border-radius:3px;padding:0 3px"),
    }
}

pub fn annotation_css(a: &Annotation) -> String {
    annotation_css_with_hex(a.kind, &annotation_hex(a))
}

pub fn annotation_span_open(a: &Annotation) -> String {
    let mut open = format!("<span style=\"{}\" data-mark=\"{}\"", annotation_css(a), a.kind.as_str());
    if let Some(c) = &a.color {
        let esc = c.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
        open.push_str(&format!(" data-mark-color=\"{esc}\""));
    }
    open.push('>');
    open
}

fn unescape_html_attr(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

pub fn parse_annotation_span_tag(tag: &str) -> Option<Annotation> {
    let rest = tag.strip_prefix("<span").or_else(|| tag.strip_prefix("<SPAN"))?;
    if !rest.starts_with(char::is_whitespace) { return None }
    let rest = rest.trim_end_matches('>').trim_end_matches('/');
    let bytes = rest.as_bytes();
    let mut i = 0;
    let mut mark: Option<AnnotationKind> = None;
    let mut color: Option<String> = None;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        let ks = i;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b':')) { i += 1; }
        if i == ks { i += 1; continue; }
        let key = &rest[ks..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        let val = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
            if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                let q = bytes[i];
                i += 1;
                let vs = i;
                while i < bytes.len() && bytes[i] != q { i += 1; }
                let v = &rest[vs..i];
                if i < bytes.len() { i += 1; }
                Some(v)
            } else {
                let vs = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() { i += 1; }
                Some(&rest[vs..i])
            }
        } else {
            None
        };
        if let Some(v) = val {
            if key.eq_ignore_ascii_case("data-mark") {
                mark = AnnotationKind::parse(v.trim());
            } else if key.eq_ignore_ascii_case("data-mark-color") {
                let c = unescape_html_attr(v.trim());
                if !c.is_empty() { color = Some(c); }
            }
        }
    }
    mark.map(|kind| Annotation::new(kind, color))
}

fn span_is_plain(t: &RichText, r: std::ops::Range<usize>) -> bool {
    t.spans().filter(|(sr, _)| sr.start < r.end && sr.end > r.start).all(|(_, m)| !m.code && m.inline.is_none())
}

fn find_span_close(t: &RichText, from: usize) -> Option<(usize, usize)> {
    let s = &t.text;
    let mut i = from;
    let mut depth = 0usize;
    while i < s.len() {
        let rel = s[i..].find('<')?;
        let at = i + rel;
        if let Some(n) = crate::paste::inline_html(&s[at..]) {
            let tag = &s[at..at + n];
            if span_is_plain(t, at..at + n) {
                if let Some(rest) = tag.strip_prefix("</") {
                    let name = rest.trim_start().split(|c: char| !c.is_ascii_alphanumeric() && c != '-').next().unwrap_or("");
                    if name.eq_ignore_ascii_case("span") {
                        if depth == 0 { return Some((at, at + n)); }
                        depth -= 1;
                    }
                } else if !tag.ends_with("/>") {
                    let name = tag[1..].split(|c: char| !c.is_ascii_alphanumeric() && c != '-').next().unwrap_or("");
                    if name.eq_ignore_ascii_case("span") { depth += 1; }
                }
            }
            i = at + n;
        } else {
            i = at + 1;
        }
    }
    None
}

fn decode_rich_annotations(t: &mut RichText) {
    if !t.text.contains("data-mark=") { return }
    let mut cursor = 0;
    while cursor < t.text.len() {
        let Some(rel) = t.text[cursor..].find('<') else { return };
        let at = cursor + rel;
        let Some(open_len) = crate::paste::inline_html(&t.text[at..]) else {
            cursor = at + 1;
            continue;
        };
        if span_is_plain(t, at..at + open_len)
            && let Some(ann) = parse_annotation_span_tag(&t.text[at..at + open_len])
            && let Some((close_s, close_e)) = find_span_close(t, at + open_len)
        {
            let mut out = t.slice(0..at);
            let mut inner = t.slice(at + open_len..close_s);
            decode_rich_annotations(&mut inner);
            let len = inner.len();
            inner.update_marks(0..len, |m| {
                if m.annotation.is_none() { m.annotation = Some(ann.clone()); }
            });
            out.append(&inner);
            let mut tail = t.slice(close_e..t.len());
            decode_rich_annotations(&mut tail);
            out.append(&tail);
            *t = out;
            return;
        }
        cursor = at + open_len;
    }
}

fn decode_annotation_spans(blocks: &mut [Block]) {
    for b in blocks {
        if let Some(row) = parse_image_row_html_block(b) {
            *b = Block::image_row(row);
            continue;
        }
        if !matches!(b.kind, BlockKind::Code { .. }) {
            decode_rich_annotations(&mut b.text);
        }
        if let BlockKind::Table(tbl) = &mut b.kind {
            for row in &mut tbl.rows {
                for cell in row {
                    decode_annotation_spans(&mut cell.blocks);
                }
            }
        }
        decode_annotation_spans(&mut b.children);
    }
}

fn html_unescape_attr(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn extract_html_attr(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let lower = tag.to_ascii_lowercase();
    let mut pos = 0;
    while pos < bytes.len() {
        let rel = lower[pos..].find(name)?;
        let start = pos + rel;
        let before_ok = start == 0 || bytes[start - 1].is_ascii_whitespace();
        let after = start + name.len();
        if !before_ok || after >= bytes.len() {
            pos = after;
            continue;
        }
        let mut i = after;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            pos = after;
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            let s = i + 1;
            let e = tag[s..].find(q as char)? + s;
            &tag[s..e]
        } else {
            let s = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/' {
                i += 1;
            }
            &tag[s..i]
        };
        return Some(html_unescape_attr(val));
    }
    None
}

fn parse_image_row_html_block(b: &Block) -> Option<ImageRow> {
    if !matches!(b.kind, BlockKind::Code { raw: true, .. } | BlockKind::Text) {
        return None;
    }
    let raw = b.text.text.trim();
    let lower = raw.to_ascii_lowercase();
    if !lower.starts_with("<div") || !lower.ends_with("</div>") {
        return None;
    }
    let open_end = raw.find('>')?;
    if open_end + 1 > raw.len().saturating_sub(6) {
        return None;
    }
    let open_tag = &raw[..=open_end];
    let class_attr = extract_html_attr(open_tag, "class")?;
    if !class_attr.split_whitespace().any(|c| c == "image-row") {
        return None;
    }
    let body = &raw[open_end + 1..raw.len() - 6];
    let mut items = vec![];
    let mut ratios = vec![];
    let mut scan = body;
    while let Some(idx) = scan.to_ascii_lowercase().find("<img") {
        let rest = &scan[idx..];
        let end = rest.find('>')?;
        let tag = &rest[..=end];
        scan = &rest[end + 1..];
        let Some(src) = extract_html_attr(tag, "src").filter(|s| !s.is_empty()) else { continue };
        let caption = extract_html_attr(tag, "alt")
            .or_else(|| extract_html_attr(tag, "caption"))
            .filter(|s| !s.is_empty());
        let width = extract_html_attr(tag, "width").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.);
        let height = extract_html_attr(tag, "height").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.);
        let align = match extract_html_attr(tag, "align").as_deref() {
            Some(a) if a.eq_ignore_ascii_case("left") => Align::Left,
            Some(a) if a.eq_ignore_ascii_case("right") => Align::Right,
            Some(a) if a.eq_ignore_ascii_case("justify") => Align::Justify,
            _ => Align::Center,
        };
        let crop = extract_html_attr(tag, "data-crop").and_then(|s| {
            let parts: Vec<f32> = s.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            (parts.len() == 4 && parts.iter().all(|v| v.is_finite())).then(|| [parts[0], parts[1], parts[2], parts[3]])
        });
        let ratio = extract_html_attr(tag, "data-ratio")
            .and_then(|v| v.parse::<f32>().ok())
            .or_else(|| {
                let st = extract_html_attr(tag, "style")?;
                let flex = st.split(';').find_map(|d| {
                    let (k, v) = d.split_once(':')?;
                    k.trim().eq_ignore_ascii_case("flex").then(|| v.trim())
                })?;
                flex.split_whitespace().next()?.parse::<f32>().ok()
            })
            .filter(|r| r.is_finite() && *r > 0.)
            .unwrap_or(1.);
        items.push(ImageItem {
            src_kind: "src".into(),
            src,
            width,
            height,
            caption,
            crop,
            share: None,
            align,
        });
        ratios.push(ratio);
    }
    ImageRow::new(items, ratios)
}

#[derive(PartialEq, Clone, Default)]
struct Md {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    code: bool,
    link: Option<String>,
    annotation: Option<Annotation>,
    math: bool,
}

fn inline(t: &RichText, files: &mut impl FnMut(&InlineKind) -> Option<String>) -> String {
    if t.text.is_empty() {
        return String::new();
    }
    if t.runs.len() == 1 {
        let m = &t.runs[0].marks;
        if !m.bold && !m.italic && !m.strike && !m.underline && !m.code && m.link.is_none() && m.annotation.is_none() && m.inline.is_none() {
            let s = &t.text;
            let bytes = s.as_bytes();
            let mut has_esc = false;
            let mut has_nl = false;
            for &b in bytes {
                if ESC_CLASS[b as usize] != 0 {
                    has_esc = true;
                } else if b == b'\n' {
                    has_nl = true;
                }
            }
            if !has_esc && !has_nl {
                return s.clone();
            }
            let body = s.trim();
            if body.is_empty() {
                return if has_nl { s.replace('\n', "<br>") } else { s.clone() };
            }
            if !body.contains("![") && !body.contains("[^") {
                let lead_len = s.len() - s.trim_start().len();
                let trail_start = s.trim_end().len();
                let mut out = String::with_capacity(s.len() + 8);
                out.push_str(&s[..lead_len]);
                escape_in_into(s, lead_len..trail_start, &mut out);
                out.push_str(&s[trail_start..]);
                return if has_nl { out.replace('\n', "<br>") } else { out };
            }
        }
    }
    let mut runs: Vec<(Md, String)> = Vec::with_capacity(t.runs.len());
    let mut display_math = false;
    for (r, m) in t.spans() {
        let mut button = None;
        let s = match m.inline.as_ref().and_then(Inline::equation) {
            Some(src) if src.contains('\n') => {
                display_math = true;
                t.text[r].chars().map(|_| format!("$$\n{src}\n$$")).collect()
            }
            Some(src) if src.trim().is_empty() => String::new(),
            Some(src) => t.text[r].chars().map(|_| format!("${}$", src.trim())).collect(),
            None => match &m.inline {
                Some(Inline { kind: InlineKind::Footnote(id), .. }) => t.text[r].chars().map(|_| format!("[^{id}]")).collect(),
                Some(Inline { kind: InlineKind::File(f), .. }) => t.text[r].chars().map(|_| f.name.clone()).collect(),
                Some(obj) => {
                    let (text, link) = crate::docxml::raw_summary(&obj.xml);
                    button = link.filter(|l| matches!(obj.kind, InlineKind::Button(_)) && crate::paste::link_ok(l));
                    t.text[r].chars().map(|_| text.clone()).collect()
                }
                None => t.text[r].to_string(),
            },
        };
        let file_link = m.inline.as_ref().and_then(|obj| match &obj.kind { InlineKind::File(_) | InlineKind::DocLink(_) => files(&obj.kind), _ => None });
        let md = Md {
            bold: m.bold,
            italic: m.italic,
            strike: m.strike,
            underline: m.underline,
            code: m.code,
            link: file_link.or(button).or_else(|| m.link.clone().filter(|url| crate::paste::link_ok(url) || crate::paste::relative_link(url) || url.starts_with("ohmynote-wiki:") || crate::paste::outside_link(url))),
            annotation: m.annotation.clone(),
            math: m.inline.as_ref().and_then(Inline::equation).is_some(),
        };
        match runs.last_mut() {
            Some((last, text)) if *last == md && !md.math => text.push_str(&s),
            _ => runs.push((md, s)),
        }
    }
    let line: std::borrow::Cow<'_, str> = if runs.len() == 1 {
        std::borrow::Cow::Borrowed(runs[0].1.as_str())
    } else {
        let cap: usize = runs.iter().map(|(_, s)| s.len()).sum();
        let mut buf = String::with_capacity(cap);
        for (_, s) in &runs {
            buf.push_str(s);
        }
        std::borrow::Cow::Owned(buf)
    };
    let mut out = String::with_capacity(line.len());
    let mut held_next = 0;
    let mut last_at = 0;
    let mut last_mark_open: Option<String> = None;
    let mut off = 0;
    for (m, s) in &runs {
        let at = off;
        off += s.len();
        let mut held = std::mem::take(&mut held_next);
        let from = std::mem::replace(&mut last_at, usize::MAX);
        if s.is_empty() {
            continue;
        }
        let bang = |out: &mut String| if out.ends_with('!') && out.bytes().rev().skip(1).take_while(|&c| c == b'\\').count() % 2 == 0 { out.insert(out.len() - 1, '\\') };
        if let Some(raw) = m.link.as_deref().and_then(|l| l.strip_prefix("ohmynote-wiki:")) {
            let (target, label) = raw.split_once('|').unwrap_or((raw, raw));
            let wiki = if s == label { format!("[[{raw}]]") } else { format!("[[{target}|{s}]]") };
            let mark_open = m.annotation.as_ref().map(annotation_span_open);
            if let Some(open) = &mark_open {
                let base = out.len() - held;
                if last_mark_open.as_deref() == Some(open.as_str()) && out[..base].ends_with("</span>") {
                    let gap = out[base..].to_string();
                    out.truncate(base - 7);
                    out.push_str(&gap);
                    bang(&mut out);
                    out.push_str(&wiki);
                    out.push_str("</span>");
                } else {
                    out.push_str(open);
                    out.push_str(&wiki);
                    out.push_str("</span>");
                }
            } else {
                bang(&mut out);
                out.push_str(&wiki);
            }
            last_mark_open = mark_open;
            continue;
        }
        let own = m.code && !s.trim().is_empty();
        let body = if own { s.as_str() } else { s.trim() };
        let mut lead = if own { "" } else { &s[..s.len() - s.trim_start().len()] };
        let trail = if own { "" } else { &s[s.trim_end().len()..] };
        if m.math {
            let mark_open = (!s.contains('\n')).then(|| m.annotation.as_ref().map(annotation_span_open)).flatten();
            if let Some(open) = &mark_open {
                let base = out.len() - held;
                if last_mark_open.as_deref() == Some(open.as_str()) && out[..base].ends_with("</span>") {
                    let gap = out[base..].to_string();
                    out.truncate(base - 7);
                    out.push_str(&gap);
                    out.push_str(s);
                    out.push_str("</span>");
                } else {
                    out.push_str(open);
                    out.push_str(s);
                    out.push_str("</span>");
                }
            } else {
                let _ = run_on(&mut out, from, s, "");
                out.push_str(s);
            }
            last_mark_open = mark_open;
            continue;
        }
        if body.is_empty() {
            let mark_open = m.annotation.as_ref().map(annotation_span_open);
            if mark_open != last_mark_open {
                last_mark_open = None;
            }
            out.push_str(s);
            if m.bold || m.italic || m.strike || m.underline || m.annotation.is_some() { held_next = held + s.len() }
            continue;
        }
        let bare = m.link.as_ref().map(|url| url.replace("%28", "(").replace("%29", ")")).is_some_and(|url| !m.code && !body.contains(char::is_whitespace)
            && (url == body && (body.starts_with("https://") || body.starts_with("http://")) || body.starts_with("www.") && url == format!("https://{body}")));
        let mut wrapped = false;
        let mut x = if bare {
            body.to_string()
        } else if m.code {
            let longest = body.split(|c| c != '`').map(str::len).max().unwrap_or(0);
            let tick = "`".repeat(longest + 1);
            let pad = if body.starts_with('`') || body.ends_with('`') || body.starts_with(' ') && body.ends_with(' ') { " " } else { "" };
            format!("{tick}{pad}{body}{pad}{tick}")
        } else if body.contains("![") || body.contains("[^") {
            static EMBED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"!\[\[[^\[\]\r\n]+\]\]|!\[[^\[\]\r\n]*\]\((?:<[^<>\r\n]*>[^()\r\n]*|[^()\r\n]+)\)|\[\^[^\[\]\^\\\s]+\]").unwrap());
            let mut escaped = String::with_capacity(body.len());
            let mut end = 0;
            for span in EMBED.find_iter(body).filter(|m| !(m.as_str().starts_with("[^") && body[m.end()..].starts_with('('))) {
                escape_in_into(&line, at + lead.len() + end..at + lead.len() + span.start(), &mut escaped);
                wrapped |= run_on(&mut escaped, 0, span.as_str(), "").is_some();
                escaped.push_str(span.as_str());
                end = span.end();
            }
            escape_in_into(&line, at + lead.len() + end..at + lead.len() + body.len(), &mut escaped);
            escaped
        } else {
            escape_in(&line, at + lead.len()..at + lead.len() + body.len())
        };
        if m.underline {
            x = format!("<u>{x}</u>");
        }
        if m.strike {
            x = format!("~~{x}~~");
        }
        if m.italic {
            x = format!("*{x}*");
        }
        if m.bold {
            x = format!("**{x}**");
        }
        if let Some(url) = m.link.as_ref().filter(|_| !bare) {
            x = format!("[{x}]({})", link_target(url));
            if lead.is_empty() { bang(&mut out) }
        }
        let mark_open = m.annotation.as_ref().map(annotation_span_open);
        if let Some(open) = &mark_open {
            x = format!("{open}{x}</span>");
        }
        loop {
            let base = out.len() - held;
            let close = |out: &mut String, n: usize| { let gap = format!("{}{lead}", &out[base..]); out.truncate(base - n); out.push_str(&gap); gap.len() };
            if let Some(open) = &mark_open
                && last_mark_open.as_deref() == Some(open.as_str())
                && x.starts_with(open.as_str())
                && out[..base].ends_with("</span>")
            {
                held = close(&mut out, 7);
                lead = "";
                x.drain(..open.len());
                continue;
            }
            if let Some(c) = x.chars().next().filter(|c| matches!(c, '*' | '~')) {
                let (mut a, b) = (base - out[..base].trim_end_matches(c).len(), x.len() - x.trim_start_matches(c).len());
                if out[..base - a].bytes().rev().take_while(|&c| c == b'\\').count() % 2 == 1 { a -= 1 }
                if a == b && (c == '*' && a <= 3 || c == '~' && a == 2) {
                    held = close(&mut out, a);
                    lead = "";
                    x.drain(..b);
                    continue;
                }
            } else if x.starts_with("<u>") && out[..base].ends_with("</u>") && out[..base - 4].bytes().rev().take_while(|&c| c == b'\\').count() % 2 == 0 {
                held = close(&mut out, 4);
                lead = "";
                x.drain(..3);
                continue;
            }
            break;
        }
        let from = run_on(&mut out, from, lead, &x).unwrap_or(from);
        if !(m.code || m.link.is_some() && !bare || wrapped) { last_at = from.min(out.len()) }
        out.push_str(lead);
        out.push_str(&x);
        out.push_str(trail);
        held_next = trail.len();
        last_mark_open = mark_open;
    }
    if display_math {
        return out.replace("$$<br>", "$$\n").replace("<br>$$", "\n$$");
    }
    if out.as_bytes().contains(&b'\n') {
        out.replace('\n', "<br>")
    } else {
        out
    }
}

fn run_on(out: &mut String, from: usize, next_a: &str, next_b: &str) -> Option<usize> {
    if from >= out.len() {
        return None;
    }
    let start = out.trim_end_matches(|c: char| !c.is_whitespace()).len().max(from);
    let tail = out.get(start..)?;
    if !tail.as_bytes().contains(&b'.') {
        return None;
    }
    let bytes = out.as_bytes();
    let (p, n) = tail.char_indices().map(|(p, _)| start + p)
        .filter(|&p| matches!(bytes[p], b'h' | b'H' | b'w' | b'W') && !out[..p].ends_with(char::is_alphanumeric))
        .find_map(|p| crate::paste::bare_url(&out[p..]).filter(|&n| out[p + n..].chars().all(|c| ".,;:!?)]}*_~".contains(c))).map(|n| (p, n)))?;
    if crate::paste::bare_url(&format!("{}{next_a}{next_b}", &out[p..])) == Some(n) { return None }
    let rest = out.split_off(p + n);
    let url = out.split_off(p);
    let href = if url.starts_with("www.") { format!("https://{url}") } else { url.clone() };
    if out.ends_with('!') && out.bytes().rev().skip(1).take_while(|&c| c == b'\\').count() % 2 == 0 { out.insert(out.len() - 1, '\\') }
    out.push_str(&format!("[{}]({})", escape(&url), link_target(&href)));
    let end = out.len();
    out.push_str(&rest);
    Some(end)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Loss { IconCover, Colors, LineBreaks, Align, Indent, HeadingNumbers, DeepHeadings, CodeOptions, Callout, Grid, Table, ImageSize, Files, Objects, Board, DataTable, Countdown, SubPages, Unknown,
    FrontMatter }

const ALL_LOSSES: [Loss; 20] = [
    Loss::IconCover, Loss::Colors, Loss::LineBreaks, Loss::Align, Loss::Indent,
    Loss::HeadingNumbers, Loss::DeepHeadings, Loss::CodeOptions, Loss::Callout,
    Loss::Grid, Loss::Table, Loss::ImageSize, Loss::Files, Loss::Objects,
    Loss::Board, Loss::DataTable, Loss::Countdown, Loss::SubPages, Loss::Unknown,
    Loss::FrontMatter,
];

fn loss_bit(l: Loss) -> u32 {
    1u32 << (l as u32)
}

pub fn losses(doc: &Document) -> Vec<Loss> {
    let mut mask = 0u32;
    if doc.icon.is_some() || doc.cover.is_some() { mask |= loss_bit(Loss::IconCover); }
    lost_in(&doc.blocks, false, &mut mask);
    ALL_LOSSES.into_iter().filter(|&l| mask & loss_bit(l) != 0).collect()
}

fn round_trips(b: &Block) -> bool {
    let mut d = Document { title: RichText::plain("t"), icon: None, cover: None, blocks: vec![b.clone()], props: None, comments: vec![] };
    crate::comments::strip(&mut d, |_| true);
    let xml = |d: &Document| crate::docxml::serialize(d).replace(" href=", " src=").replace("<img path=", "<img src=");
    xml(&parse_file(&write_file(&d, "", None), "t", None)) == xml(&d)
}

fn block_direct_losses(b: &Block, cell: bool) -> u32 {
    let mut mask = 0u32;
    if b.bg.is_some() { mask |= loss_bit(Loss::Colors); }
    let image = matches!(b.kind, BlockKind::Image { .. });
    if !cell && if image { b.align == Align::Justify } else { b.align != Align::Left } { mask |= loss_bit(Loss::Align); }
    if cell && b.align == Align::Justify { mask |= loss_bit(Loss::Align); }
    match &b.kind {
        BlockKind::Text if !b.children.is_empty() => mask |= loss_bit(Loss::Indent),
        BlockKind::Heading { level, seq_auto } => {
            if *seq_auto { mask |= loss_bit(Loss::HeadingNumbers); }
            if *level > 6 { mask |= loss_bit(Loss::DeepHeadings); }
            if !b.children.is_empty() { mask |= loss_bit(Loss::Indent); }
        }
        BlockKind::Code { caption, wrap, show_code, lines, .. } if caption.is_some() || *wrap != crate::model::code_wrap() || *show_code || !*lines => mask |= loss_bit(Loss::CodeOptions),
        BlockKind::Callout { .. } => mask |= loss_bit(Loss::Callout),
        BlockKind::Grid | BlockKind::Column { .. } => mask |= loss_bit(Loss::Grid),
        BlockKind::Table(t) => {
            let todo = |c: &TableCell| c.blocks.iter().any(|b| matches!(b.kind, BlockKind::Todo { .. }));
            let rich = |c: &TableCell| c.colspan > 1 || c.rowspan > 1 || c.bg.is_some() || c.valign.is_some()
                || !todo(c) && c.blocks.iter().filter(|b| !b.text.text.trim().is_empty() || !matches!(b.kind, BlockKind::Text)).count() > 1
                || c.blocks.iter().any(|b| !matches!(b.kind, BlockKind::Text | BlockKind::Todo { .. }) || !b.children.is_empty());
            if t.header_rows != 1 || t.header_col || t.rows.iter().flatten().any(rich) { mask |= loss_bit(Loss::Table); }
        }
        BlockKind::Image { width, height, crop, .. } if width.is_some() || height.is_some() || crop.is_some() => mask |= loss_bit(Loss::ImageSize),
        BlockKind::File(_) => mask |= loss_bit(Loss::Files),
        BlockKind::Board(_) => mask |= loss_bit(Loss::Board),
        BlockKind::DataTable(_) => mask |= loss_bit(Loss::DataTable),
        BlockKind::Countdown(_) => mask |= loss_bit(Loss::Countdown),
        BlockKind::SubPageList => mask |= loss_bit(Loss::SubPages),
        BlockKind::Raw { .. } => mask |= loss_bit(Loss::Unknown),
        _ => {}
    }
    if !matches!(b.kind, BlockKind::Code { .. }) {
        if b.text.text.as_bytes().contains(&b'\n') { mask |= loss_bit(Loss::LineBreaks); }
        for r in &b.text.runs {
            let m = &r.marks;
            if m.text_color.is_some() || m.bg_color.is_some() { mask |= loss_bit(Loss::Colors); }
            match m.inline.as_ref().map(|i| &i.kind) {
                None | Some(InlineKind::Equation(_)) => {}
                Some(InlineKind::File(_)) => { mask |= loss_bit(Loss::Files); }
                Some(_) => { mask |= loss_bit(Loss::Objects); }
            }
        }
    }
    mask
}

fn has_new_candidate(b: &Block, cell: bool, seen: u32) -> bool {
    if block_direct_losses(b, cell) & !seen != 0 {
        return true;
    }
    if let BlockKind::Table(t) = &b.kind
        && t.rows.iter().flatten().any(|c| c.blocks.iter().any(|cb| has_new_candidate(cb, true, seen)))
    {
        return true;
    }
    b.children.iter().any(|ch| has_new_candidate(ch, cell, seen))
}

fn lost_in(bs: &[Block], cell: bool, out: &mut u32) {
    for b in bs {
        if !cell {
            if !has_new_candidate(b, false, *out) { continue; }
            if round_trips(b) { continue; }
        }
        *out |= block_direct_losses(b, cell);
        if let BlockKind::Table(t) = &b.kind {
            for c in t.rows.iter().flatten() { lost_in(&c.blocks, true, out); }
        }
        lost_in(&b.children, cell, out);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_toc_line_is_told_and_kept() {
        let md = "# A\n\n[TOC]\n\n## B\n\n[toc]\n\nsee \\[TOC\\] here\n\n`[TOC]`\n\n- \\[TOC\\]\n";
        let mut doc = parse_file(md, "t", None);
        let tocs = doc.blocks.iter().filter(|b| b.is_toc()).map(|b| b.text.text.clone()).collect::<Vec<_>>();
        assert_eq!(tocs, ["[TOC]", "[toc]"]);
        assert_eq!(write_file(&doc, "", None), md);
        doc.blocks.last_mut().unwrap().text = RichText::plain("x");
        assert!(write_file(&doc, "", None).starts_with("# A\n\n[TOC]\n\n## B\n\n[toc]\n\n"), "{}", write_file(&doc, "", None));
        assert!(to_markdown(&doc).contains("\n\n[TOC]\n\n"), "{}", to_markdown(&doc));
    }

    #[test]
    fn a_toc_line_is_a_plain_line_of_its_own() {
        use super::*;
        for t in ["[TOC]", "[toc]", "[Toc]", " [TOC] "] { assert!(Block::text(t).is_toc(), "{t}") }
        for t in ["", "TOC", "[TOC", "[ TOC ]", "[TOC].", "[TOC][TOC]", "[TOC]\n[TOC]", "［TOC］"] { assert!(!Block::text(t).is_toc(), "{t}") }
        let mut bold = RichText::default();
        bold.push("[TOC]", Marks { bold: true, ..Default::default() });
        assert!(!Block::new(BlockKind::Text, bold).is_toc());
        assert!(!Block::new(BlockKind::Quote, RichText::plain("[TOC]")).is_toc());
        assert!(!Block::text("[TOC]").with_children(vec![Block::text("x")]).is_toc());
        let doc = Document { blocks: vec![Block::text("[TOC]")], ..Default::default() };
        assert!(crate::docxml::parse(&crate::docxml::serialize(&doc)).unwrap().blocks[0].is_toc());
        for md in ["[TOC]\n", "[TOC]\r\n\r\n# A\r\n"] {
            let d = parse_file(md, "t", None);
            assert!(d.blocks[0].is_toc(), "{md:?}");
            assert_eq!(write_file_with(&d, "", &Options { original: Some(md), ..Default::default() }).text, md);
        }
    }

    #[test]
    fn blank_lines_and_spaces_read_back_as_typed() {
        use super::*;
        let doc = |t: &[&str]| Document { blocks: t.iter().map(|t| Block::text(t)).collect(), ..Default::default() };
        let texts = |d: &Document| d.blocks.iter().map(|b| b.text.text.clone()).collect::<Vec<_>>();
        let page = ["", "a", "", "", "", "   ", "   lead", "mid   space   ", "\u{a0}", "\t", "x\ny", "x\n\ny", "x   \ny", "&nbsp;", "&#32; and &#x20;", "<br>", "z"];
        let md = write_file(&doc(&page), "", None);
        assert_eq!(md, "&nbsp;\n\na\n\n&nbsp;\n\n&nbsp;\n\n&nbsp;\n\n  &#32;\n\n   lead\n\nmid   space  &#32;\n\n&#160;\n\n&#9;\n\nx<br>y\n\nx<br><br>y\n\nx   <br>y\n\n\\&nbsp;\n\n\\&#32; and \\&#x20;\n\n\\<br>\n\nz\n");
        assert_eq!(texts(&parse_file(&md, "t", None)), page);
        assert_eq!(write_file_with(&parse_file(&md, "t", None), "", &Options { original: Some(&md), ..Default::default() }).text, md);
        assert_eq!(write_file(&doc(&["a", "", "b", "", ""]), "", None), "a\n\n&nbsp;\n\nb\n");
        assert_eq!(write_file(&doc(&["", ""]), "", None), "");
        let nested = Document { blocks: vec![Block::text("a"), Block::text("").with_children(vec![Block::text("")])], ..Default::default() };
        assert_eq!(write_file(&nested, "", None), "a\n");
        let mut q = Block::new(BlockKind::Quote, RichText::default());
        q.children = doc(&["a", "", "b  "]).blocks;
        let md = write_file(&Document { blocks: vec![q.clone()], ..Default::default() }, "", None);
        assert_eq!(parse_file(&md, "t", None).blocks[0].children.iter().map(|b| b.text.text.as_str()).collect::<Vec<_>>(), ["a", "", "b  "], "{md}");
        assert_eq!(texts(&parse_file("a\n\n&nbsp;\n\nb\n", "t", None)), ["a", "", "b"]);
        assert_eq!(clipboard(None, &doc(&["a", "", "b "]).blocks, Path::new("/")), "a\n\nb\n");
    }
    #[test]
    fn a_backslash_at_a_lines_end_is_a_break() {
        use super::*;
        let texts = |d: &Document| d.blocks.iter().map(|b| b.text.text.clone()).collect::<Vec<_>>();
        let src = "one\\\ntwo \\\nthree\n\nend\\\n\nkept\\\\\nlast\n";
        assert_eq!(texts(&parse_file(src, "t", None)), ["one", "two", "three", "end\\", "kept\\", "last"]);
        let save = |edit: &dyn Fn(&mut Document)| { let mut d = parse_file(src, "t", None); edit(&mut d); write_file_with(&d, "", &Options { original: Some(src), ..Default::default() }).text };
        assert_eq!(save(&|_| {}), src);
        assert_eq!(save(&|d| d.blocks[5].text = RichText::plain("new")), src.replace("last", "new"));
        assert_eq!(save(&|d| d.blocks[0].text = RichText::plain("ONE")), src.replace("one", "ONE"));
        for (src, left) in [("one \\\ntwo\n", "one\n"), ("one\\\ntwo\n\n- item  \n", "one\n\n- item  \n")] {
            let mut d = parse_file(src, "t", None);
            d.blocks.remove(1);
            assert_eq!(write_file_with(&d, "", &Options { original: Some(src), ..Default::default() }).text, left, "the line under it gone");
        }
        assert_eq!(save(&|d| { d.blocks.remove(2); }), src.replace("three\n\n", ""), "the next paragraph takes its place");
        assert_eq!(save(&|d| { d.blocks.remove(1); }), src.replace("two \\\n", ""), "the one between gone");
        let more = save(&|d| d.blocks.insert(4, Block::text("new")));
        assert_eq!(texts(&parse_file(&more, "t", None)), ["one", "two", "three", "end\\", "new", "kept\\", "last"], "{more}");
        assert!(more.starts_with("one\\\ntwo \\\nthree\n\n") && more.ends_with("kept\\\\\nlast\n"), "{more}");
        assert_eq!(texts(&parse_file("in C:\\dir\\\n- item\n", "t", None)), ["in C:\\dir\\", "item"], "a list ends the paragraph");
        let d = Document { blocks: vec![Block::text("C:\\dir\\"), Block::text("next")], ..Default::default() };
        for vault in [None, Some(Attach::of(Path::new("/no-such-vault")))] {
            let md = write_file_with(&d, "", &Options { attach: vault.as_ref(), ..Default::default() }).text;
            assert_eq!(texts(&parse_file(&md, "t", None)), ["C:\\dir\\", "next"], "{md}");
        }
    }
    #[test]
    fn consecutive_blank_lines_and_group_gaps_survive() {
        use super::*;
        let texts = |d: &Document| d.blocks.iter().map(|b| b.text.text.clone()).collect::<Vec<_>>();
        let sample = "Oh My Notes\n\n\n\n\n\nFast, local notes that live on your computer.\n";
        let doc = parse_file(sample, "sample", None);
        assert_eq!(texts(&doc), ["Oh My Notes", "", "", "", "", "Fast, local notes that live on your computer."]);
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(sample), ..Default::default() }).text, sample);
        let mut edited = doc.clone();
        edited.blocks[5].text = RichText::plain("Fast, local notes.");
        let saved = write_file_with(&edited, "", &Options { original: Some(sample), ..Default::default() }).text;
        assert_eq!(saved, "Oh My Notes\n\n\n\n\n\nFast, local notes.\n");
        assert!(!saved.contains("&nbsp;"), "{saved}");

        let obs = "## Addresses\n\nExample Street 1\n1000 Lisbon\n\nLand registry: 1234\nMeter: PT 0000 1111\n\nOther Road 22\n4000 Porto\n\n\nThird Avenue 3\nSpringfield\n";
        let (obs_doc, gaps) = parse_file_with_gaps(obs, "addresses", None);
        assert_eq!(
            texts(&obs_doc),
            ["Addresses", "Example Street 1", "1000 Lisbon", "", "Land registry: 1234", "Meter: PT 0000 1111", "", "Other Road 22", "4000 Porto", "", "Third Avenue 3", "Springfield"]
        );
        assert_eq!(write_file_with(&obs_doc, "", &Options { original: Some(obs), ..Default::default() }).text, obs);
        assert_eq!(gaps[2], 0);
        assert_eq!(gaps[5], 0);
        assert_eq!(gaps[8], 0);
        assert_eq!(gaps[11], 0);

        let fresh_groups = Document {
            blocks: ["Example Street 1", "1000 Lisbon", "", "Land registry: 1234", "Meter: PT 0000 1111"]
                .into_iter()
                .map(Block::text)
                .collect(),
            ..Default::default()
        };
        let vault = Attach::of(Path::new("/no-such-vault"));
        let saved_fresh = write_file_with(&fresh_groups, "", &Options { attach: Some(&vault), ..Default::default() }).text;
        assert_eq!(saved_fresh, "Example Street 1\n1000 Lisbon\n\nLand registry: 1234\nMeter: PT 0000 1111\n");
        assert!(!saved_fresh.contains("&nbsp;"), "{saved_fresh}");
        assert_eq!(texts(&parse_file(&saved_fresh, "fresh", None)), ["Example Street 1", "1000 Lisbon", "", "Land registry: 1234", "Meter: PT 0000 1111"]);
    }
    #[test]
    fn paragraphs_in_an_obsidian_vault_are_lines() {
        use super::*;
        let vault = Attach::of(Path::new("/no-such-vault"));
        let opts = |original| Options { original, attach: Some(&vault), ..Default::default() };
        let doc = |t: &[&str]| Document { blocks: t.iter().map(|t| Block::text(t)).collect(), ..Default::default() };
        let texts = |d: &Document| d.blocks.iter().map(|b| b.text.text.clone()).collect::<Vec<_>>();
        assert_eq!(write_file_with(&doc(&["1", "2", "", "3", "x\ny"]), "", &opts(None)).text, "1\n2\n&nbsp;\n3\nx<br>y\n");
        assert_eq!(write_file(&doc(&["1", "2"]), "", None), "1\n\n2\n");
        let strict = Attach { lines: false, ..Attach::of(Path::new("/no-such-vault")) };
        assert_eq!(write_file_with(&doc(&["1", "2"]), "", &Options { attach: Some(&strict), ..Default::default() }).text, "1\n\n2\n");
        let ob = "# 标题\n\n第一段。\n\n第二段。\n\n- a\n- b\n\n最后一段\n";
        let save = |edit: &dyn Fn(&mut Document)| { let mut d = parse_file(ob, "t", None); edit(&mut d); write_file_with(&d, "", &opts(Some(ob))).text };
        assert_eq!(save(&|_| {}), ob);
        assert_eq!(save(&|d| for (i, t) in ["1", "2", "3"].iter().enumerate() { d.blocks.insert(1 + i, Block::text(t)) }), "# 标题\n\n1\n2\n3\n第一段。\n\n第二段。\n\n- a\n- b\n\n最后一段\n");
        assert_eq!(save(&|d| d.blocks[1].text = RichText::plain("第一段改了。")), "# 标题\n\n第一段改了。\n\n第二段。\n\n- a\n- b\n\n最后一段\n");
        assert_eq!(save(&|d| d.blocks.insert(2, Block::text(""))), "# 标题\n\n第一段。\n&nbsp;\n第二段。\n\n- a\n- b\n\n最后一段\n");
        assert_eq!(save(&|d| d.blocks.push(Block::text("新的一行"))), "# 标题\n\n第一段。\n\n第二段。\n\n- a\n- b\n\n最后一段\n新的一行\n");
        let words = ["===", "---", "- - -", "***", "___", "```", "~~~", "    four", "\tTab", "   three", "| a | b |", "|---|---|", "<div>", "</div>", "$$", "* star", "+ plus",
            "1. one", "1) one", "# h", "> q", "[^1]: note", "[x]: http://a.b", "&nbsp;", "<br>", "a  ", "\\", ":::", "- [ ] todo", "<!-- c -->", "![[p.png]]", "", " ", "\u{a0}", "x $$", "$x$", "x `code", "**bold", "x <b>", "</b> y", "a | b", "-|-", ":-", "x\\", "Setext", "中文段落", "[[链接]]", "#tag", "%%c%%", "x ==hi", "Words, then (more): yes!", "50% = 1/2 + x-y", "a # b", "x - y"];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rand = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
        for _ in 0..3000 {
            let page: Vec<&str> = (0..2 + rand(4)).map(|_| words[rand(words.len())]).collect();
            let mut page = page;
            while page.len() > 1 && page.last().is_some_and(|t| t.is_empty()) { page.pop(); }
            let md = write_file_with(&doc(&page), "", &opts(None)).text;
            let back = parse_file(&md, "t", None);
            assert_eq!(texts(&back), page, "{md:?}");
            assert_eq!(write_file_with(&back, "", &Options { original: Some(&md), attach: Some(&vault), ..Default::default() }).text, md);
        }
    }
    #[test]
    fn front_matter_says_when_a_page_was_made_and_changed() {
        use super::front_matter_times as times;
        let t = |s| crate::time::parse_date(s);
        assert_eq!(times("---\ncreated: 2024-03-05\nupdated: 2024-03-06T10:00:00Z\n---\n"), (t("2024-03-05"), t("2024-03-06T10:00:00Z")));
        assert_eq!(times("---\ntitle: x\ndate: 2024-03-05T14:30:00+08:00\nlastmod: 2024-04-01\n---\n"), (t("2024-03-05T14:30:00+08:00"), t("2024-04-01")));
        assert_eq!(times("---\nCreatedAt: \"2024-03-05\"\nUpdated_At: '2024-03-07'\n---\n"), (t("2024-03-05"), t("2024-03-07")));
        assert_eq!(times("---\ndate created: 2024-03-05\ndate modified: 2024-03-08 # by Linter\n---\n"), (t("2024-03-05"), t("2024-03-08")));
        assert_eq!(times("---\nlast_modified_at: 2024-03-09\n---\n"), (None, t("2024-03-09")));
        assert_eq!(times("---\ndate: 2020-01-01\ncreated: 2024-03-05\n---\n").0, t("2024-03-05"));
        assert_eq!(times("---\ncreated: last spring\ndate: 2024-03-05\n---\n").0, t("2024-03-05"));
        assert_eq!(times("---\ncreated: last spring\nmodified: {{date}}\n---\n"), (None, None));
        assert_eq!(times("---\nmeta:\n  created: 2024-03-05\n# date: 2024-03-05\ntags:\n- date: 2024-03-05\n---\n"), (None, None));
        assert_eq!(times(""), (None, None));
    }

    use super::*;

    #[test]
    fn losses_are_what_markdown_drops() {
        let fixture = crate::vfs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/all-blocks.xml")).unwrap();
        let extra = "<title>t</title>\n<table>\n  <thead>\n    <tr><th><p>A</p></th><th><p>B</p></th></tr>\n  </thead>\n  <tbody>\n    <tr><td><p>1 <b>x</b></p></td><td><p>2 <latex>y</latex></p></td></tr>\n  </tbody>\n</table>\n\
            <img src=\"https://x/y.png\" caption=\"c\"/>\n<img src=\"https://x/y.png\" align=\"left\"/>\n<img src=\"https://x/y.png\" width=\"20\"/>\n<p>a <a href=\"https://q.com\">q</a> <latex>a\\b</latex> <code>c</code></p>\n<p>a<u>u</u></p>\n<p><span text-color=\"red\">r</span></p>\n\
            <p><source path=\".assets/a.pdf\" name=\"a.pdf\"/></p>\n<figure><source path=\".assets/a.pdf\" name=\"a.pdf\"/></figure>\n<p>x<time date=\"1700000000000\"/></p>\n<p>x<cite type=\"user\" user-id=\"ou_1\"/></p>\n<p>x<button action=\"OpenLink\" href=\"https://a.b\">去</button></p>\n\
            <pre lang=\"go\" wrap=\"true\"><code>x</code></pre>\n<blockquote>\n  <p>q<span background-color=\"light-yellow\">h</span></p>\n</blockquote>\n<ul>\n  <li>a\n    <p>b\n      <p>c</p>\n    </p>\n  </li>\n</ul>\n<countdown duration=\"60\" start-time=\"0\"/>\n<sub-page-list/>\n<callout emoji=\"🐱\" background-color=\"light-purple\" border-color=\"purple\"><p>猫</p></callout>\n<img src=\"https://x/y.png\" width=\"20\" crop=\"0.1,0.1,0.9,0.9\"/>\n<p>纯文本 <b>粗</b> <em>斜</em> <del>删</del></p>\n";
        let blocks: Vec<Block> = [fixture.as_str(), extra].iter().flat_map(|x| crate::docxml::parse(x).unwrap().blocks).collect();
        let norm = |d: &Document| {
            let mut x = crate::docxml::serialize(d);
            for (re, to) in [(r"<p>[ \t]+", "<p>"), (r"[ \t]+</p>", "</p>"), (r"(?m)^\s*<p></p>\n", ""), (r" href=", " src="), (r"<img path=", "<img src="), (r#" folded="true""#, ""), (r"<colgroup>.*?</colgroup>\n\s*", "")] {
                x = regex::Regex::new(re).unwrap().replace_all(&x, to).into_owned();
            }
            x
        };
        let mut seen = std::collections::BTreeSet::new();
        for b in blocks {
            let mut d = Document { title: RichText::plain("t"), icon: None, cover: None, blocks: vec![b], props: None, comments: vec![] };
            crate::comments::strip(&mut d, |_| true);
            let back = parse_file(&write_file(&d, "", None), "t", None);
            let lost = losses(&d);
            assert_eq!(norm(&d) != norm(&back), !lost.is_empty(), "{lost:?}\n{}\nread back as\n{}", norm(&d), norm(&back));
            seen.extend(lost);
        }
        assert_eq!(seen.len(), Loss::Unknown as usize, "{seen:?}");
        let doc = crate::docxml::parse(&fixture).unwrap();
        assert!(losses(&doc).contains(&Loss::IconCover));
    }

    #[test]
    fn inline_attachments_export_links_and_copies_including_tables() {
        let root = crate::vfs::TestDir::new("omn-export");
        crate::vfs::create_dir_all(root.join("assets")).unwrap();
        crate::vfs::write(root.join("assets/report (1).pdf"), b"pdf").unwrap();
        let file = FileBlock { src_kind: "path".into(), src: "assets/report (1).pdf".into(), name: "Report [1]".into(), view: FileView::Card };
        let mut text = RichText::plain("before ");
        text.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::File(file))), ..Default::default() });
        text.push(" after", Marks::default());
        let mut table = Table { col_widths: vec![], header_rows: 0, header_col: false, caption: None, rows: vec![vec![TableCell::empty()]], nowrap: vec![] };
        table.rows[0][0].blocks = vec![Block::new(BlockKind::Text, text.clone())];
        let doc = Document { blocks: vec![Block::new(BlockKind::Text, text), Block::new(BlockKind::Table(table), RichText::default())], ..Default::default() };
        let out = export(&doc, &Options { assets: Some("out.assets"), library_dir: Some(&root), ..Default::default() });
        assert_eq!(out.files.len(), 1);
        assert_eq!(out.missing, 0);
        assert_eq!(out.text.matches("[Report \\[1\\]](out.assets/report%20%281%29.pdf)").count(), 2);
        let plain = export(&doc, &Options { library_dir: Some(&root), ..Default::default() });
        assert!(plain.files.is_empty());
        assert!(!plain.text.contains("out.assets"));
        crate::vfs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn exports_put_pictures_in_assets_beside_the_file() {
        let root = crate::vfs::TestDir::new("omn-export-assets");
        let out = root.join("out");
        crate::vfs::create_dir_all(root.join(".assets")).unwrap();
        crate::vfs::create_dir_all(&out).unwrap();
        crate::vfs::write(root.join(".assets/6191bdf9-map.png"), b"map").unwrap();
        let doc = Document { blocks: vec![Block::new(BlockKind::Image { src_kind: "path".into(), src: ".assets/6191bdf9-map.png".into(), width: None, height: None, caption: None, crop: None, share: None }, RichText::default())], ..Default::default() };
        assert_eq!(export_to(&doc, &out.join("A.md"), &[], true, &root).unwrap(), 0);
        assert!(crate::vfs::read_to_string(out.join("A.md")).unwrap().contains("](assets/6191bdf9-map.png)"));
        assert_eq!(crate::vfs::read(out.join("assets/6191bdf9-map.png")).unwrap(), b"map");
        export_to(&doc, &out.join("B.md"), &[], true, &root).unwrap();
        assert!(crate::vfs::read_to_string(out.join("B.md")).unwrap().contains("](assets/6191bdf9-map.png)"));
        crate::vfs::write(out.join("assets/6191bdf9-map.png"), b"someone else's").unwrap();
        export_to(&doc, &out.join("C.md"), &[], true, &root).unwrap();
        assert!(crate::vfs::read_to_string(out.join("C.md")).unwrap().contains("](assets/6191bdf9-map%20%282%29.png)"), "{}", crate::vfs::read_to_string(out.join("C.md")).unwrap());
        assert_eq!(crate::vfs::read(out.join("assets/6191bdf9-map.png")).unwrap(), b"someone else's");
        assert_eq!(crate::vfs::read(out.join("assets/6191bdf9-map (2).png")).unwrap(), b"map");
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn footnotes_are_written_back_as_they_are() {
        let src = "正文有脚注[^1]，还有一个[^note-2]。\n\n[^1]: 第一条说明\n\n[^note-2]: Another *one*\n";
        let doc = parse_file(src, "t", None);
        let notes: Vec<&str> = doc.blocks[0].text.spans().filter_map(|(_, m)| m.inline.as_ref()?.footnote()).collect();
        assert_eq!(notes, ["1", "note-2"]);
        assert_eq!(crate::paste::footnote_def(&doc.blocks[1].text.text), Some("1"));
        assert_eq!(doc.blocks[2].text.text, "[^note-2]: Another one");
        assert_eq!(write_file(&doc, "", None), src);
        let out = write_file_with(&parse_file(src, "t", None), "", &Options { original: Some(src), ..Default::default() }).text;
        assert_eq!(out, src);
        let mut doc = parse_file(src, "t", None);
        for b in &mut doc.blocks { b.text.push(" x", Marks::default()); }
        let out = write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text;
        assert_eq!(out, "正文有脚注[^1]，还有一个[^note-2]。 x\n\n[^1]: 第一条说明 x\n\n[^note-2]: Another *one* x\n");
        for t in ["[^a b]", "[^1](https://x.y)", "a [b] c"] {
            let d = parse_file(t, "t", None);
            assert!(d.blocks[0].text.spans().all(|(_, m)| m.inline.is_none()), "{t}");
        }
        assert_eq!(write_file(&parse_file("\\[^a b\\] \\[^1\\](x)\n", "t", None), "", None), "\\[^a b\\] \\[^1\\](x)\n");
        let mut t = RichText::plain("a");
        t.push(crate::editor::core::EQUATION, Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote("1".into()))), ..Default::default() });
        assert_eq!(to_markdown(&Document { blocks: vec![Block::new(BlockKind::Text, t)], ..Default::default() }), "a[^1]\n");
    }

    #[test]
    fn reference_links() {
        let link = |b: &Block| -> Vec<(String, String)> { b.text.spans().filter_map(|(r, m)| Some((b.text.text[r].to_string(), m.link.clone()?))).collect() };
        let src = "See the [syntax][df-links], the [Docs][] and [Home] or [home].\n\n---\n\n[df-links]: https://daringfireball.net/projects/markdown/syntax#link\n[docs]: <https://docs.example.com/a> \"The docs\"\n  [HOME]: https://example.com \u{27}Home\u{27}\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.blocks.len(), 2, "{:?}", doc.blocks);
        assert_eq!(doc.blocks[0].text.text, "See the syntax, the Docs and Home or home.");
        assert_eq!(link(&doc.blocks[0]), [
            ("syntax".into(), "https://daringfireball.net/projects/markdown/syntax#link".into()),
            ("Docs".into(), "https://docs.example.com/a".into()),
            ("Home".into(), "https://example.com".into()),
            ("home".into(), "https://example.com".into()),
        ]);
        assert_eq!(doc.blocks[1].kind, BlockKind::Divider);
        let opts = Options { original: Some(src), ..Default::default() };
        assert_eq!(write_file_with(&doc, "", &opts).text, src);
        let mut edited = doc.clone();
        edited.blocks[0].text.push(" x", Marks::default());
        let out = write_file_with(&edited, "", &opts).text;
        assert_eq!(out, src.replacen("[home].", "[home]. x", 1), "edited, its links as written");
        assert_eq!(parse_file(&out, "t", None).blocks.iter().map(&link).collect::<Vec<_>>(), edited.blocks.iter().map(&link).collect::<Vec<_>>());
        let mut more = doc.clone();
        more.blocks.push(Block::text("added"));
        let out = write_file_with(&more, "", &opts).text;
        assert!(out.starts_with("See the [syntax][df-links]") && out.contains("[docs]: <https://docs.example.com/a>") && out.contains("added"), "{out}");
        assert_eq!(parse_file(&out, "t", None).blocks.len(), 3, "{out}");
        let pic = parse_file("![A cat][cat]\n\n[cat]: cat.png\n", "t", None);
        assert!(matches!(&pic.blocks[0].kind, BlockKind::Image { src, .. } if src == "cat.png"), "{:?}", pic.blocks);
        assert_eq!(pic.blocks.len(), 1);
        for (t, words) in [
            ("[a][b] and [c]\n", vec!["[a][b] and [c]"]),
            ("x[^1]\n\n[^1]: note\n", vec!["x\u{fffc}", "[^1]: note"]),
            ("`[a]`\n\n[a]: https://a.b\n", vec!["[a]"]),
            ("[a]\n\n```\n[a]: https://a.b\n```\n", vec!["[a]", "[a]: https://a.b"]),
            ("[a]\n\n    [a]: https://a.b\n", vec!["[a]", "    [a]: https://a.b"]),
            ("[a]\n\n[a]: javascript:alert(1)\n", vec!["[a]", "[a]: javascript:alert(1)"]),
            ("[a]\n\n[a]: https://a.b trailing\n", vec!["[a]", "[a]: https://a.b trailing"]),
        ] {
            let d = parse_file(t, "t", None);
            assert_eq!(d.blocks.iter().map(|b| b.text.text.as_str()).collect::<Vec<_>>(), words, "{t}");
            assert!(d.blocks.iter().all(|b| link(b).is_empty()), "{t}");
            assert_eq!(write_file_with(&d, "", &Options { original: Some(t), ..Default::default() }).text, t);
        }
        let pasted = crate::paste::markdown_to_blocks("Read [this][1].\n\n[1]: https://a.b/c\n", Default::default());
        assert_eq!(link(&pasted[0]), [("this".into(), "https://a.b/c".into())]);
        assert!(pasted.iter().all(|b| !b.text.text.contains("https://a.b/c")), "{pasted:?}");
        assert_eq!(to_markdown(&parse_file(src, "t", None)).lines().find(|l| l.starts_with("See")), Some("See the [syntax](https://daringfireball.net/projects/markdown/syntax#link), the [Docs](https://docs.example.com/a) and [Home](https://example.com) or [home](https://example.com)."));
    }

    #[test]
    fn obsidian_picture_queries_and_widths() {
        let root = crate::vfs::TestDir::new("fdl-query");
        let dir = root.join("matplotlib讲义/images");
        crate::vfs::create_dir_all(&dir).unwrap();
        crate::vfs::write(dir.join("fig1_charts.png"), b"png").unwrap();
        let file = dir.join("fig1_charts.png");
        let url = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, file.to_string_lossy().replace('\\', "/").replace("讲义", "%E8%AE%B2%E4%B9%89"));
        let src = format!("![图 1-1 六种常用图表|1260]({url}?lastModify=1795682442)\n\n![b|300x200](matplotlib%E8%AE%B2%E4%B9%89/images/fig1_charts.png?v=2#x)\n\n![a|b](x.png)\n");
        let pics = |d: &Document| d.blocks.iter().filter_map(|b| match &b.kind { BlockKind::Image { src, width, caption, .. } => Some((src.clone(), *width, caption.clone())), _ => None }).collect::<Vec<_>>();
        let mut here = parse_file(&src, "t", None);
        resolve_present(&mut here.blocks, &root);
        let p = pics(&here);
        assert_eq!(file_url(&p[0].0), Some(file.clone()));
        assert_eq!((p[0].1, p[0].2.as_deref()), (Some(1260.), Some("图 1-1 六种常用图表")));
        assert_eq!(PathBuf::from(&p[1].0), file);
        assert_eq!((p[1].1, p[1].2.as_deref()), (Some(300.), Some("b")));
        assert_eq!((p[2].1, p[2].2.as_deref()), (None, Some("a|b")), "not a size");
        let imported = pics(&parse_file(&src, "t", Some(&root)));
        assert_eq!(PathBuf::from(&imported[0].0), file);
        assert_eq!(PathBuf::from(&imported[1].0), file);
        let opts = Options { original: Some(&src), dir: Some(&root), library_dir: Some(&root), ..Default::default() };
        assert_eq!(write_file_with(&here, "", &opts).text, src);
        let mut d = here.clone();
        if let BlockKind::Image { width, .. } = &mut d.blocks[1].kind { *width = Some(480.) }
        let out = write_file_with(&d, "", &opts).text;
        let first = &src[..src.find("\n\n").unwrap()];
        assert_eq!(out, format!("{first}\n\n![b|480](matplotlib讲义/images/fig1_charts.png)\n\n![a|b](x.png)\n"));
        let plain = "![b](matplotlib%E8%AE%B2%E4%B9%89/images/fig1_charts.png)\n";
        let mut d = parse_file(plain, "t", None);
        resolve_present(&mut d.blocks, &root);
        if let BlockKind::Image { width, .. } = &mut d.blocks[0].kind { *width = Some(480.) }
        let out = write_file_with(&d, "", &Options { original: Some(plain), dir: Some(&root), library_dir: Some(&root), ..Default::default() }).text;
        assert_eq!(out, "<img src=\"matplotlib讲义/images/fig1_charts.png\" alt=\"b\" width=\"480\">\n");
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn callouts_in_a_markdown_file_round_trip() {
        let src = "> [!tip] 小技巧 *斜*\n> 正文第一行\n> - 列表\n\n> [!NOTE]- 折叠的\n> 内容\n\n> [!custom-type]\n> 未知类型\n\n> [!warning]+\n\n> 普通引用\n";
        let doc = parse_file(src, "t", None);
        let kinds: Vec<(Option<&str>, &str, Option<&str>)> = doc.blocks.iter().map(|b| match &b.kind {
            BlockKind::Callout { md, emoji, border, .. } => (md.as_deref(), emoji.as_str(), border.as_ref().map(|c| c.0.as_str())),
            _ => (None, "quote", None),
        }).collect();
        assert_eq!(kinds, [(Some("tip"), "💡", Some("green")), (Some("NOTE-"), "ℹ️", Some("blue")), (Some("custom-type"), "💡", Some("orange")), (Some("warning+"), "⚠️", Some("yellow")), (None, "quote", None)]);
        let tip = &doc.blocks[0].children;
        assert_eq!(tip[0].text.text, "小技巧 斜");
        assert!(tip[0].text.spans().all(|(_, m)| m.bold));
        assert_eq!((tip[1].text.text.as_str(), &tip[2].kind), ("正文第一行", &BlockKind::Bullet));
        assert_eq!(preserved(src, |_| {}), src);
        let out = preserved(src, |d| d.blocks[0].children[1].text = RichText::plain("改过"));
        assert_eq!(out, src.replace("正文第一行", "改过"));
        let out = preserved(src, |d| { d.blocks[1].children[1].text = RichText::plain("新"); d.blocks[2].children.push(Block::text("加")); d.blocks[3].children[0].text = RichText::plain("x"); });
        assert_eq!(out, "> [!tip] 小技巧 *斜*\n> 正文第一行\n> - 列表\n\n> [!NOTE]- 折叠的\n> 新\n\n> [!custom-type]\n> 未知类型\n> 加\n\n> [!warning]+\n> x\n\n> 普通引用\n");
        let back = crate::docxml::parse(&crate::docxml::serialize(&doc)).unwrap();
        assert_eq!(write_file(&back, "", None), write_file(&doc, "", None));
    }

    #[test]
    fn inline_equations_are_not_escaped() {
        let text = "a $X_t + \\alpha*b*$ z\n";
        let mut out = text.to_string();
        for _ in 0..3 { out = write_file(&parse_file(&out, "t", None), "", None); }
        assert_eq!(out, text);
    }

    #[test]
    fn clipboard_keeps_structure_equations_and_local_paths() {
        let root = crate::vfs::temp_dir().join("ohmynotes-clip-root");
        let mut eq = RichText::plain("e: ");
        eq.push("\u{fffc}", Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation("X_t".into()))), ..Default::default() });
        let blocks = vec![
            Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("小节")),
            Block::new(BlockKind::Todo { done: true }, RichText::plain("done")),
            Block::new(BlockKind::Text, eq),
            { let mut b = Block::new(BlockKind::Image { src_kind: "path".into(), src: ".assets/a b.png".into(), width: None, height: None, caption: None, crop: None, share: None }, RichText::default()); b.align = Align::Center; b },
        ];
        let md = clipboard(Some("T"), &blocks, &root);
        let img = root.join(".assets/a b.png").to_string_lossy().replace(' ', "%20");
        assert!(md.starts_with("# T\n\n## 小节\n\n- [x] done\n\ne: $X_t$\n\n![]("), "{md}");
        assert!(md.contains(&img), "{md}");
        assert!(!clipboard(None, &blocks[..1], &root).contains("# T"));
    }

    #[test]
    fn exports_common_blocks() {
        let mut bold = RichText::plain("a ");
        bold.push("bold ", Marks { bold: true, ..Default::default() });
        bold.push("link", Marks { link: Some("https://x.y".into()), ..Default::default() });
        let doc = Document {
            title: RichText::plain("标题"),
            blocks: vec![
                Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("小节")),
                Block::new(BlockKind::Text, bold),
                Block::new(BlockKind::Ordered { seq: None }, RichText::plain("one"))
                    .with_children(vec![Block::new(BlockKind::Bullet, RichText::plain("sub"))]),
                Block::new(BlockKind::Ordered { seq: None }, RichText::plain("two")),
                Block::new(BlockKind::Todo { done: true }, RichText::plain("done")),
                Block::new(BlockKind::Code { lang: "Rust".into(), caption: None, wrap: false, show_code: false, raw: false, lines: true }, RichText::plain("fn main() {}")),
                Block::new(BlockKind::Quote, RichText::default()).with_children(vec![Block::text("q")]),
                Block::new(BlockKind::Divider, RichText::default()),
            ],
            ..Default::default()
        };
        let md = to_markdown(&doc);
        assert_eq!(
            md,
            "# 标题\n\n## 小节\n\na **bold** [link](https://x.y)\n\n1. one\n    - sub\n2. two\n\n- [x] done\n\n```rust\nfn main() {}\n```\n\n> q\n\n---\n"
        );
    }

    #[test]
    fn markdown_files_round_trip() {
        let src = "---\ntitle: x\n---\n\n# Heading\n\nSome **bold**, *italic*, `code` and [a link](https://x.y).\n\n- one\n    - nested\n- two\n\n1. first\n2. second\n\n- [ ] todo\n- [x] done\n\n> quoted\n\n```rust\nfn main() {}\n```\n\n![alt](img/a%20b.png)\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n---\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let doc = parse_file(src, "page", Some(base));
        assert_eq!(doc.title.text, "page");
        assert!(doc.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, .. } if Path::new(src) == base.join("img").join("a b.png"))));
        let out = write_file(&doc, front_matter(src).0, Some(base));
        assert_eq!(out, src);
        assert_eq!(write_file(&parse_file(&out, "page", Some(base)), front_matter(&out).0, Some(base)), out);
    }

    #[test]
    fn mermaid_fences_round_trip() {
        let src = "---\ntitle: x\n---\n\n```mermaid\nflowchart LR\n    A[开始] --> B{判断}\n```\n";
        let mut doc = parse_file(src, "page", None);
        let [b] = doc.blocks.as_mut_slice() else { panic!("{:?}", doc.blocks) };
        assert!(matches!(&b.kind, BlockKind::Code { lang, show_code: false, .. } if lang == "Mermaid"), "{:?}", b.kind);
        assert_eq!(write_file(&doc, front_matter(src).0, None), src);
        if let BlockKind::Code { show_code, .. } = &mut doc.blocks[0].kind { *show_code = true; }
        assert_eq!(write_file(&doc, front_matter(src).0, None), src);
        let doc = crate::docxml::parse(&crate::docxml::serialize(&doc)).unwrap();
        assert!(matches!(&doc.blocks[0].kind, BlockKind::Code { lang, show_code: true, .. } if lang == "Mermaid"));
    }

    #[test]
    fn underline_round_trips() {
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let src = "Plain <u>under</u>, **<u>bold</u>**, *<u>it</u>*, ***<u>both</u>***, [<u>link</u>](https://x.y) and <u>a</u> **<u>b</u>** [<u>c</u>](https://x.y).\n\nOld \\<u>text\\</u> and `<u>code</u>`.\n\n```\n<u>fence</u>\n```\n";
        let doc = parse_file(src, "page", Some(base));
        let t = &doc.blocks[0].text;
        let under: String = t.spans().filter(|(_, m)| m.underline).map(|(r, _)| &t.text[r]).collect();
        assert_eq!(under, "underbolditbothlinkabc");
        assert!(t.spans().any(|(r, m)| m.underline && m.bold && m.italic && &t.text[r] == "both"));
        assert!(t.spans().any(|(r, m)| m.underline && m.link.as_deref() == Some("https://x.y") && &t.text[r] == "link"));
        let t = &doc.blocks[1].text;
        assert!(t.text.contains("<u>text</u>") && t.text.contains("<u>code</u>") && t.spans().all(|(_, m)| !m.underline), "{t:?}");
        assert!(doc.blocks[2].text.text.contains("<u>fence</u>"));
        assert_eq!(write_file(&doc, front_matter(src).0, Some(base)), src);
        let fresh = to_markdown(&Document { blocks: doc.blocks.clone(), ..Default::default() });
        assert!(fresh.starts_with(src.lines().next().unwrap()) && fresh.contains("Old \\<u>text\\</u>"), "{fresh}");
        let again = to_markdown(&Document { blocks: parse_file(&fresh, "page", Some(base)).blocks, ..Default::default() });
        assert_eq!(again, fresh);
        let copied = clipboard(None, &doc.blocks[..1], base);
        assert_eq!(copied.trim_end(), src.lines().next().unwrap());
        assert!(crate::docxml::serialize(&doc).contains("<u>under</u>"));
        let doc = parse_file("<u>a **b** [c](https://x.y)</u>\n", "page", None);
        let t = &doc.blocks[0].text;
        assert!(t.spans().all(|(_, m)| m.underline) && t.spans().any(|(r, m)| m.bold && &t.text[r] == "b"), "{t:?}");
        assert_eq!(to_markdown(&Document { blocks: doc.blocks.clone(), ..Default::default() }), "<u>a</u> **<u>b</u>** [<u>c</u>](https://x.y)\n");
    }

    #[test]
    fn keepable_leaves_out_what_markdown_drops() {
        let xml = "<title>T</title>\n<p>交付 <time expire-time=\"1761200000000\" notify-time=\"1761199700000\" should-notify=\"false\">x</time> 前</p>\n<callout emoji=\"💡\">\n  <p>提示</p>\n</callout>\n<grid>\n  <column width-ratio=\"0.5\">\n    <p>左</p>\n  </column>\n  <column width-ratio=\"0.5\">\n    <blockquote>\n      <p>右引</p>\n    </blockquote>\n  </column>\n</grid>\n<countdown duration=\"60000\" start-time=\"0\" notify=\"false\" color=\"blue\" timing=\"false\"/>\n<p>公式 <latex>x^2</latex></p>\n";
        let doc = crate::docxml::parse(xml).unwrap();
        assert!(doc.blocks.iter().any(|b| matches!(b.kind, BlockKind::Countdown(_))), "{:?}", doc.blocks);
        let kept = keepable(doc.blocks);
        let out = crate::docxml::serialize(&Document { blocks: kept.clone(), ..Default::default() });
        assert!(!out.contains("<time") && !out.contains("<callout") && !out.contains("<grid") && !out.contains("<countdown"), "{out}");
        assert!(out.contains("<p>交付  前</p>") && out.contains("<p>提示</p>") && out.contains("<p>左</p>") && out.contains("<blockquote>") && out.contains("<latex>x^2</latex>"), "{out}");
        let md = write_file(&Document { blocks: kept.clone(), ..Default::default() }, "", None);
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)).matches("<p>").count(), out.matches("<p>").count(), "{md}");
    }

    #[test]
    fn display_math_round_trips() {
        let src = "---\ntitle: x\n---\n\n$$\nV &= I R \\\\\nQ_c &= 2I - I^2\n$$\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let doc = parse_file(src, "page", Some(base));
        assert_eq!(write_file(&doc, front_matter(src).0, Some(base)), src);
    }

    #[test]
    fn inline_math_after_cjk_round_trips() {
        let xml = "<title>T</title><h1>这是一号标题 <latex> 4^3 </latex></h1><h2>这是<latex>3^2</latex>标题</h2><p>价格$5和$6</p>";
        let doc = crate::docxml::parse(xml).unwrap();
        let md = write_file(&doc, "", None);
        let back = crate::docxml::serialize(&parse_file(&md, "T", None));
        assert!(back.contains("<h1>这是一号标题 <latex>4^3</latex></h1>"), "{md}\n{back}");
        assert!(back.contains("<h2>这是<latex>3^2</latex>标题</h2>"), "{md}\n{back}");
        assert!(back.contains("<p>价格$5和$6</p>"), "{md}\n{back}");
        assert_eq!(write_file(&parse_file(&md, "T", None), "", None), md);
    }

    #[test]
    fn display_math_export_keeps_surrounding_text() {
        let mut text = RichText::plain("before ");
        text.push(crate::editor::core::EQUATION, Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation("V = I R\nQ = I^2".into()))), ..Default::default() });
        text.push(" after", Marks::default());
        let doc = Document { blocks: vec![Block::new(BlockKind::Text, text)], ..Default::default() };
        assert_eq!(to_markdown(&doc), "before $$\nV = I R\nQ = I^2\n$$ after\n");
    }

    #[test]
    fn an_edit_under_a_list_item_changes_its_own_line_only() {
        let file = "# 学习\n\n1. 第一步\n\n    先装好。\n\n    ```python\n    # 注释\n    print(1)\n\n    print(2)\n    ```\n\n2. 第二步\n\n    1. 整数\n\n        说明\n\n        ```python\n        x = 1\n\n        y = 2\n        ```\n\n    2. 字符串\n\n3. 三\n\n   三的说明\n\n- 点\n\n\t点的说明\n\n## 后面\n\n结尾。\n";
        fn count(bs: &[Block]) -> usize { bs.iter().map(|b| 1 + count(&b.children)).sum() }
        fn nth<'a>(bs: &'a mut [Block], n: &mut usize) -> Option<&'a mut Block> {
            for b in bs { if *n == 0 { return Some(b) } *n -= 1; if let Some(x) = nth(&mut b.children, n) { return Some(x) } }
            None
        }
        for crlf in [false, true] {
            let file = if crlf { file.replace('\n', "\r\n") } else { file.to_string() };
            for i in 0..count(&parse_file(&file, "t", Some(Path::new("/notes"))).blocks) {
                let out = preserved(&file, |d| {
                    let b = nth(&mut d.blocks, &mut i.clone()).unwrap();
                    b.text = RichText::plain(format!("{}z", b.text.plain_text()));
                });
                let (was, now): (Vec<&str>, Vec<&str>) = (file.lines().collect(), out.lines().collect());
                let changed: Vec<_> = was.iter().zip(&now).filter(|(a, b)| a != b).collect();
                assert!(now.len() == was.len() && changed.len() == 1, "block {i}:\n{out}");
            }
        }
    }

    fn preserved(original: &str, edit: impl FnOnce(&mut Document)) -> String {
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let mut doc = parse_file(original, "t", Some(base));
        edit(&mut doc);
        let out = write_file_with(&doc, front_matter(original).0, &Options { base: Some(base), original: Some(original), ..Default::default() }).text;
        let canon = |d: &Document| write_file(d, "", Some(base));
        assert_eq!(canon(&parse_file(&out, "t", Some(base))), canon(&doc), "{out}");
        out
    }

    #[test]
    fn html_images() {
        let src = "a\n\n<img src=\"img/a%20b.png\" width=\"240\">\n\n<img src=\"https://file.oss/image.png\" alt=\"\" width=\"auto\" height=\"auto\" >\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let imgs: Vec<_> = parse_file(src, "t", Some(base)).blocks.into_iter().filter_map(|b| match b.kind {
            BlockKind::Image { src, width, .. } => Some((PathBuf::from(src), width)),
            _ => None,
        }).collect();
        assert_eq!(imgs, [(base.join("img").join("a b.png"), Some(240.)), (PathBuf::from("https://file.oss/image.png"), None)]);
        assert_eq!(preserved(src, |_| {}), src);
    }

    #[test]
    fn saving_keeps_untouched_lines() {
        let src = "---\na: 1\n---\n* apple\n+ pear\n\n\nTitle\n\nfirst<br>second\n__bold__ text\n\n1. one\n1. two\n\n```\ncode\n```\n";
        assert_eq!(preserved(src, |_| {}), src);
        let out = preserved(src, |d| {
            let b = d.blocks.iter_mut().find(|b| b.text.text == "Title").unwrap();
            b.text = RichText::plain("New title");
        });
        assert_eq!(out, src.replace("Title", "New title"));
        let out = preserved(src, |d| {
            d.blocks.retain(|b| b.text.text != "Title");
            d.blocks.push(Block::text("added"));
        });
        assert_eq!(out, "---\na: 1\n---\n* apple\n+ pear\n\nfirst<br>second\n__bold__ text\n\n1. one\n1. two\n\n```\ncode\n```\n\nadded\n");
        let out = preserved(src, |d| {
            let i = d.blocks.iter().position(|b| b.text.text == "Title").unwrap();
            let b = d.blocks.remove(i);
            d.blocks.insert(0, b);
        });
        assert!(out.starts_with("---\na: 1\n---\nTitle\n\n* apple\n+ pear\n"), "{out}");
        assert_eq!(preserved("a\nb\nc\n", |d| d.blocks[1].text = RichText::plain("B")), "a\nB\nc\n");
        assert_eq!(preserved("a\nb\n", |d| d.blocks.insert(1, Block::text("new"))), "a\nnew\nb\n");
        assert_eq!(preserved("a\nb\n", |d| d.blocks.push(Block::text("new"))), "a\nb\nnew\n");
        assert_eq!(preserved("a\nb\n", |d| d.blocks.insert(0, Block::text("new"))), "new\n\na\nb\n");
        assert_eq!(preserved("a\n\nb\n", |d| d.blocks.insert(1, Block::text("new"))), "a\n\nnew\n\nb\n");
        assert_eq!(preserved("a\n\nb\n", |d| d.blocks[1].text = RichText::plain("B")), "a\n\nB\n");
        assert_eq!(preserved("a\nb\n", |d| d.blocks.insert(1, Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("h")))), "a\n\n## h\n\nb\n");
        assert!(out.contains("first<br>second\n__bold__ text"));
        let out = preserved("- a\n- b\n", |d| d.blocks[1].kind = BlockKind::Text);
        assert_eq!(out, "- a\n\nb\n");
        let crlf = src.replace('\n', "\r\n");
        assert_eq!(preserved(&crlf, |_| {}), crlf);
    }

    #[test]
    fn edited_blocks_keep_what_the_reader_takes_as_words() {
        let typed = |src: &str| {
            let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
            let mut doc = parse_file(src, "t", Some(base));
            let b = doc.blocks.iter_mut().rev().find(|b| b.kind.has_text() && !b.text.is_empty()).unwrap();
            b.text.push(" Z", Marks::default());
            write_file_with(&doc, front_matter(src).0, &Options { base: Some(base), original: Some(src), ..Default::default() }).text
        };
        for src in ["- [/] half", "- [-] cancelled", "a #my_tag b", "text^[inline note] more", "x<sup>2</sup> <mark>hi</mark> <span style=\"color:red\">r</span>",
            "<div class=\"x\">", "<!-- c -->", "[a][r]", "<https://a.b>", "line one\\", "==hi== %%note%% ^abc123", "Key:: value", "snake_case and 2*3"] {
            assert_eq!(typed(&format!("{src}\n")), format!("{src} Z\n"), "{src}");
        }
        assert_eq!(typed("say \\<b>hi\\</b>\n"), "say \\<b>hi\\</b> Z\n");
        assert_eq!(typed("see https://a.b/c_d x\n"), "see https://a.b/c_d x Z\n");
        assert_eq!(typed("see www.a.bc x\n"), "see www.a.bc x Z\n");
        assert_eq!(typed("a ~x~ b\n"), "a ~x~ b Z\n");
        assert!(crate::paste::markdown_to_blocks("a ~x~ b", crate::paste::Off::default())[0].text.runs.iter().any(|r| r.marks.underline));
        assert_eq!(preserved("```dataview\nLIST\n```\n", |d| d.blocks[0].text = RichText::plain("TABLE x")), "```dataview\nTABLE x\n```\n");
        assert_eq!(preserved("```DataviewJS\ndv\n```\n", |d| d.blocks[0].text = RichText::plain("dv.x")), "```DataviewJS\ndv.x\n```\n");
        assert_eq!(preserved("```js\nx\n```\n", |d| d.blocks[0].text = RichText::plain("y")), "```js\ny\n```\n");
    }

    #[test]
    fn edited_blocks_keep_how_the_file_wrote_them() {
        let typed = |src: &str| preserved(src, |d| {
            fn first(bs: &mut [Block]) -> Option<&mut Block> { bs.iter_mut().find_map(|b| if b.kind.has_text() && !b.text.is_empty() { Some(b) } else { first(&mut b.children) }) }
            let b = first(&mut d.blocks).unwrap();
            let m = b.text.spans().last().map(|(_, m)| m.clone()).unwrap_or_default();
            b.text.push(" Z", m);
        });
        assert_eq!(typed("* a\n* b\n"), "* a Z\n* b\n");
        assert_eq!(typed("+ a\n"), "+ a Z\n");
        assert_eq!(typed("1) one\n2) two\n"), "1) one Z\n2) two\n");
        assert_eq!(typed("- [X] done\n"), "- [X] done Z\n");
        assert_eq!(typed("- a\n\t- b\n\t\t- c\n"), "- a Z\n\t- b\n\t\t- c\n");
        assert_eq!(typed("~~~py\nx\n~~~\n"), "~~~py\nx Z\n~~~\n");
        assert_eq!(typed("- [/] half\n- [ ] open\n"), "- [/] half Z\n- [ ] open\n");
        assert_eq!(preserved("- [/] half\n- [ ] open\n", |d| d.blocks[1].text.push(" Z", Marks::default())), "- [/] half\n- [ ] open Z\n");
        assert_eq!(typed("> [!note] Outer\n> > [!tip] Inner\n> > inner body\n"), "> [!note] Outer Z\n> > [!tip] Inner\n> > inner body\n");
        assert_eq!(preserved("> [!note] Outer\n> > [!tip] Inner\n> > inner body\n", |d| d.blocks[0].children[1].children[1].text.push(" Z", Marks::default())), "> [!note] Outer\n> > [!tip] Inner\n> > inner body Z\n");
        assert!(matches!(parse_file("> [!note] Outer\n> > [!tip] Inner\n", "t", None).blocks[0].children[1].kind, BlockKind::Callout { .. }));
        assert_eq!(typed("####### seven\n"), "####### seven Z\n");
        let eq = |d: &mut Document| { let b = &mut d.blocks[1]; let m = Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation("x^2".into()))), ..Default::default() }; b.text = RichText::default(); b.text.push(crate::editor::core::EQUATION, m); };
        assert_eq!(preserved("a\n\n$$\nx\n$$\n", eq), "a\n\n$$\nx^2\n$$\n");
        assert_eq!(parse_file("####### seven\n", "t", None).blocks[0].kind, BlockKind::Text);
    }

    #[test]
    fn words_that_open_like_a_block_stay_words() {
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        for t in ["# not a heading", "## two", "#", "1. not a list", "12) nor this", "- nor", "+ nor", "> not a quote", "---", "--"] {
            let doc = Document { blocks: vec![Block::text(t), Block::new(BlockKind::Bullet, RichText::plain(t))], ..Default::default() };
            let out = write_file(&doc, "", Some(base));
            let back = parse_file(&out, "t", Some(base));
            assert_eq!(back.blocks.iter().map(|b| (b.kind.clone(), b.text.text.clone())).collect::<Vec<_>>(),
                [(BlockKind::Text, t.to_string()), (BlockKind::Bullet, t.to_string())], "{out}");
        }
        assert_eq!(write_file(&Document { blocks: vec![Block::text("#tag 2. x")], ..Default::default() }, "", Some(base)), "#tag 2. x\n");
        assert_eq!(preserved("1\\. not a list\n", |d| d.blocks[0].text.push(" Z", Marks::default())), "1\\. not a list Z\n");
        assert_eq!(preserved("\\# not a heading\n", |d| d.blocks[0].text.push(" Z", Marks::default())), "\\# not a heading Z\n");
    }

    #[test]
    fn untouched_lines_outlive_what_the_writer_cannot_say() {
        let src = "- [ ] todo\n\n~x~ ~~y~~\n\n\n* star\n    indented\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let mut doc = parse_file(src, "t", Some(base));
        let i = doc.blocks.iter().position(|b| b.text.text == "star").unwrap();
        doc.blocks[i].text.push(" Z", Marks::default());
        let out = write_file_with(&doc, "", &Options { base: Some(base), original: Some(src), ..Default::default() }).text;
        assert!(out.starts_with("- [ ] todo\n\n~x~ ~~y~~\n\n\n"), "{out}");
    }

    #[test]
    fn random_edits_keep_files_readable() {
        let parts = ["* star", "- dash", "+ plus", "1. one", "3) three", "- [ ] todo", "- [x] done", "# Head", "Setext\n===", "para <b>html</b>", "__under__ bold",
            "> quote\n> more", "```\nfence\n\nblank\n```", "---", "| a | b |\n| - | - |\n| 1 | 2 |", "![alt](x.png)", "text\nlazy"];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rand = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
        for _ in 0..400 {
            let mut src = String::new();
            for _ in 0..1 + rand(8) {
                src.push_str(parts[rand(parts.len())]);
                src.push_str(["\n", "\n\n", "\n\n\n"][rand(3)]);
            }
            assert_eq!(preserved(&src, |_| {}).trim_end(), src.trim_end(), "untouched");
            preserved(&src, |d| {
                for _ in 0..1 + rand(3) {
                    let n = d.blocks.len();
                    match rand(4) {
                        0 if n > 1 => { d.blocks.remove(rand(n)); }
                        1 => d.blocks.insert(rand(n + 1), Block::text("new")),
                        2 => { let i = rand(n); if d.blocks[i].kind.has_text() { d.blocks[i].text = RichText::plain("edited"); } }
                        _ => { let i = rand(n); if d.blocks[i].kind.has_text() && !matches!(d.blocks[i].kind, BlockKind::Code { .. }) && d.blocks[i].children.is_empty() && d.blocks[i].text.text.trim() == d.blocks[i].text.text { d.blocks[i].kind = [BlockKind::Text, BlockKind::Bullet, BlockKind::Ordered { seq: None }][rand(3)].clone(); } }
                    }
                }
            });
        }
    }

    #[test]
    fn emphasis_stays_open_across_spaces_after_an_address() {
        for md in ["- [x] ***<u>)\thttp://a.b/</u>***\n", "*http://a.b/c?d=1&e=2\t\\`*\n", "###### **http://a.b/c?d=1&e=2+ \u{200b}**\n", "~~#\u{a0}http://a.b/~~\n", "**a** b **c**\n"] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    #[test]
    fn a_paragraph_less_in_than_an_items_words_is_not_the_items() {
        let doc = parse_file("- [ ] \n    -\n\n    [x](y.md)\n\n é\n", "t", None);
        assert_eq!(crate::docxml::serialize(&doc), "<title>t</title>\n<checkbox done=\"false\">\n  <ul>\n    <li></li>\n  </ul>\n  <p><a href=\"y.md\">x</a></p>\n</checkbox>\n<p> é</p>\n");
        let kids = |md: &str| parse_file(md, "t", None).blocks[0].children.len();
        assert_eq!((kids("1. a\n\n  b\n"), kids("1. a\n\n   b\n"), kids("- a\n\n  b\n")), (0, 1, 1));
    }

    #[test]
    fn an_obsidian_callouts_empty_body_and_title_read_back() {
        let doc = crate::docxml::parse("<title></title><callout emoji=\"💡\" md-type=\"note+\"><datatable src=\"a.sqlite\" height=\"258\"/><p></p></callout><callout emoji=\"💡\" md-type=\"warning-\"><p><b> -</b></p></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "> [!note]+\n\n> [!warning]- -\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        let doc = crate::docxml::parse("<title></title><callout emoji=\"💡\" md-type=\"warning-\"><datatable src=\"a.sqlite\" height=\"258\"/><p><a href=\"https://a.com/\"><b>'</b></a></p></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "> [!warning]- ['](https://a.com/)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn an_exported_paragraph_after_a_list_starts_with_no_space() {
        let doc = crate::docxml::parse("<title></title><checkbox done=\"false\">a</checkbox><p>  <b>^</b>x</p>").unwrap();
        assert_eq!(export(&doc, &Options::default()).text, "- [ ] a\n\n**^**x\n");
    }

    #[test]
    fn words_after_front_matter_ending_the_file_start_a_line() {
        let src = "---\na: 1\n---";
        let mut doc = parse_file(src, "t", None);
        doc.blocks = vec![Block::new(BlockKind::Text, RichText::plain("改"))];
        let out = write_file_with(&doc, front_matter(src).0, &Options { original: Some(src), ..Default::default() }).text;
        assert_eq!(out, "---\na: 1\n---\n改\n");
        assert_eq!(front_matter(&out).0, "---\na: 1\n---\n");
    }

    #[test]
    fn a_callouts_bold_first_line_with_an_object_is_its_title() {
        let doc = crate::docxml::parse("<title></title><callout emoji=\"📌\" md-type=\"tip\"><p><b><cite type=\"doc\" doc-id=\"doc-1\" file-type=\"docx\">`</cite> <latex>x</latex></b></p></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "> [!tip] \\` $x$\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn a_dollar_after_an_equation_is_escaped() {
        let doc = crate::docxml::parse("<title></title><p><latex>E=mc^2</latex>$ a</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "$E=mc^2$\\$ a\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
    }

    #[test]
    fn code_after_an_escaped_backtick_is_passed_over() {
        for md in ["- *<u>\\`</u>`中文*`*\n", "*\\`x^2`]*`*\n"] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    #[test]
    fn codes_spaces_at_its_ends_are_its_own() {
        let doc = crate::docxml::parse("<title></title><p>a<code> ``a</code>b <b><code> x </code></b> <code>y </code></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "a``` ``a```b **`  x  `** `y `\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        let src = "` ``a`b`` a_b_c\n";
        assert_eq!(write_file_with(&parse_file(src, "t", None), "", &Options { original: Some(src), ..Default::default() }).text, src);
    }

    #[test]
    fn an_equation_in_a_line_of_words_opens_no_display_one() {
        let doc = parse_file("$$y$$  &amp;  $$y$$\n", "t", None);
        assert_eq!(crate::docxml::serialize(&doc).matches("<latex>y</latex>").count(), 2);
        let src = "$$y$$ 红\n\n* a\n\n> b $$y$$\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text, src);
    }

    #[test]
    fn an_equation_of_several_lines_among_words_is_written_on_one() {
        let src = "a\n\n$$\n\\frac{a}{b}\n+ c\n$$\n";
        let mut doc = parse_file(src, "t", None);
        doc.blocks[1].text.push(" 改", Marks::default());
        let out = write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text;
        assert_eq!(out, "a\n\n$\\frac{a}{b} + c$ 改\n");
        assert_eq!(write_file(&parse_file(&out, "t", None), "", None), out);
    }

    #[test]
    fn a_paragraph_with_spaces_under_a_list_is_kept() {
        let src = "\t* a\n\n    code line\n    b\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text, src);
    }

    #[test]
    fn a_files_own_last_empty_paragraph_stays() {
        let src = "a\n\n\t&nbsp;\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text, src);
        let mut more = doc.clone();
        more.blocks.push(Block::new(BlockKind::Text, RichText::default()));
        assert_eq!(write_file_with(&more, "", &Options { original: Some(src), ..Default::default() }).text, src);
        assert_eq!(write_file(&more, "", None), "a\n");
        let src = "---\na: 1\n---\n \n";
        assert_eq!(write_file_with(&parse_file(src, "t", None), "---\na: 1\n---\n", &Options { original: Some(src), ..Default::default() }).text, "---\na: 1\n---\n");
    }

    #[test]
    fn a_cells_paragraphs_are_written_as_one() {
        let doc = crate::docxml::parse("<title></title><table><tr><td><p><b>$</b></p><p>$</p><p></p><p>a</p></td></tr></table><p>$\u{a0}!<a href=\"#标题\">é*1.$</a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "| **\\$**<br>$<br>a |\n| --- |\n\n\\$\u{a0}\\![é\\*1.$](#标题)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn a_dollar_before_a_line_break_is_escaped() {
        let mut t = RichText::plain("$\n");
        t.push("$", Marks { bold: true, ..Default::default() });
        let mut table = crate::docxml::parse("<title></title><table><tr><td><p></p></td></tr></table>").unwrap();
        let BlockKind::Table(tb) = &mut table.blocks[0].kind else { panic!() };
        tb.rows[0][0].blocks[0].text = t;
        let md = write_file(&table, "", None);
        assert_eq!(md, "| \\$<br>**$** |\n| --- |\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn an_empty_equation_is_written_as_nothing() {
        let doc = crate::docxml::parse("<title></title><p>a<latex/><a href=\"https://a.com/\"><b><em>$</em></b></a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "a[***$***](https://a.com/)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        let doc = crate::docxml::parse("<title></title><p align=\"center\"><latex/></p><p>b</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert!(!md.contains('$'), "{md}");
    }

    #[test]
    fn a_pictures_caption_may_hold_brackets() {
        let doc = crate::docxml::parse("<title></title><img path=\"/lib/.assets/a b.png\" caption=\"]((\" align=\"center\"/>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "![\\]((](/lib/.assets/a%20b.png)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn an_empty_item_after_one_with_children_stays_an_item() {
        let doc = crate::docxml::parse("<title></title><ul><li><p></p><p></p></li><li></li></ul>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- \n    &nbsp;\n-\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert_eq!(parse_file("a\n-\n", "", None).blocks[1].kind, BlockKind::Text);
    }

    #[test]
    fn emphasised_spaces_alone_stay_inside() {
        let doc = crate::docxml::parse("<title></title><p><em><code>&lt;</code>  http://a.b/</em> <b>a</b><span text-color=\"red\"><b> </b></span><b>b</b> <b>c</b> <i>d</i></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "*`<`  http://a.b/* **a b** **c** *d*\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn a_headings_closing_hashes_are_its_words() {
        let doc = crate::docxml::parse("<title></title><h5>#</h5><h2>a #</h2><h3>C#</h3><h1>a ##</h1>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "##### \\#\n\n## a \\#\n\n### C#\n\n# a \\##\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
    }

    #[test]
    fn an_underline_ending_in_a_backslash_stays_open() {
        for md in ["<u>\\\\http://a.b/</u>\n", "<u>a\\\\</u> b\n"] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    #[test]
    fn a_link_button_is_written_as_a_link() {
        let doc = crate::docxml::parse("<title></title><p><button action=\"OpenLink\" src=\"https://x.cn/?a=1&amp;b\" background-color=\"light-blue\">é'*</button><em>h</em> <button action=\"FollowPage\">跟</button></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "[é'\\*](https://x.cn/?a=1&b)*h* 跟\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn words_like_an_equation_stay_words() {
        let doc = crate::docxml::parse("<title></title><ol><li><em>$http://a.b/c?d=1&amp;e=2]1.$</em> $x$ costs $5 and $$y$$</li></ol>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "1. *\\$http://a.b/c?d=1&e=2\\]1.$* \\$x$ costs \\$5 and \\$\\$y$\\$\n");
        let doc = crate::docxml::parse("<title></title><p>costs $5</p>").unwrap();
        assert_eq!(write_file(&doc, "", None), "costs $5\n");
        let doc = crate::docxml::parse("<title></title><p>costs $5 and $10</p>").unwrap();
        assert_eq!(write_file(&doc, "", None), "costs $5 and $10\n");
        assert!(!crate::docxml::serialize(&parse_file("costs $5 and $10\n", "", None)).contains("<latex"));
        let doc = crate::docxml::parse("<title></title><ol><li><a href=\"mailto:a@b.c\"><b><del>$é$</del></b></a><code>é</code></li></ol>").unwrap();
        assert_eq!(write_file(&doc, "", None), "1. [**~~\\$é$~~**](mailto:a@b.c)`é`\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert!(!crate::docxml::serialize(&parse_file(&md, "", None)).contains("<latex"));
    }

    #[test]
    fn spaces_kept_outside_markers_count_only_for_the_next_run() {
        let mut t = RichText::default();
        t.push("a\u{a0}", Marks { bold: true, ..Default::default() });
        t.push("页", Marks { link: Some("ohmynote-wiki:页".into()), ..Default::default() });
        t.push("\u{a0}", Marks { bold: true, ..Default::default() });
        t.push("b", Marks { bold: true, ..Default::default() });
        let doc = Document { blocks: vec![Block::new(BlockKind::Text, t)], ..Default::default() };
        assert_eq!(write_file(&doc, "", None), "**a**\u{a0}[[页]]\u{a0}**b**\n");
    }

    #[test]
    fn a_pictures_alt_is_written_trimmed() {
        let doc = crate::docxml::parse("<title></title><img href=\"pics/a.jpg\" width=\"330\" caption=\"  =$\"/><img href=\"pics/a.jpg\" width=\"330\" caption=\" \"/>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "<img src=\"pics/a.jpg\" alt=\"=$\" width=\"330\">\n\n<img src=\"pics/a.jpg\" width=\"330\">\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn emphasis_around_code_with_its_marker_reads_back() {
        let doc = crate::docxml::parse("<title></title><ul><li><em><u><code>*</code></u></em> <b><code>a**b</code></b> <del><code>~~</code></del></li></ul>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- *<u>`*`</u>* **`a**b`** ~~`~~`~~\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
    }

    #[test]
    fn emphasis_ending_in_an_escaped_star_stays_open() {
        for md in ["*\\*http://a.b/*\n", "**a\\*b** c\n", "~~a\\~http://a.b/~~\n"] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    #[test]
    fn a_links_code_may_hold_a_bracket() {
        let doc = crate::docxml::parse("<title></title><ul><li><a href=\"#标题\"><b><code>]</code></b></a> <a href=\"https://a.b\"><code>a]`b</code>c</a></li></ul>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- [**`]`**](#标题) [``a]`b``](https://a.b)[c](https://a.b)\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        assert_eq!(crate::docxml::serialize(&parse_file("[a`](https://a.b) `b]\n", "", None)), "<title></title>\n<p>[a<code>](https://a.b) </code>b]</p>\n");
    }

    #[test]
    fn an_address_the_words_after_would_run_into_is_a_link() {
        let doc = crate::docxml::parse("<title></title><p><a href=\"http://a.b/c?d=1&amp;e=2#\">http://a.b/c?d=1&amp;e=2#</a><b>$</b> x <a href=\"http://a.b/c\">http://a.b/c</a><em>Z</em> <a href=\"http://a.b/d\">http://a.b/d</a>, <a href=\"http://a.b/e_f\">http://a.b/e_f</a> y</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "[http://a.b/c?d=1&e=2#](http://a.b/c?d=1&e=2#)**$** x [http://a.b/c](http://a.b/c)*Z* http://a.b/d, http://a.b/e_f y\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        for (xml, md) in [("http://a.b/c?d=1&amp;e=2#<b>$</b>", "[http://a.b/c?d=1&e=2#](http://a.b/c?d=1&e=2#)**$**\n"), ("see www.a.bc<em>x</em> y", "see [www.a.bc](https://www.a.bc)*x* y\n"),
            ("http://a.b/c?d=1&amp;e=2<a href=\"https://a.com\"><code>=</code></a>", "[http://a.b/c?d=1&e=2](http://a.b/c?d=1&e=2)[`=`](https://a.com)\n"), ("http://a.b/c <b>x</b>", "http://a.b/c **x**\n"),
            ("<em>http://a.b/c^|<del>-</del></em>", "*[http://a.b/c^|](http://a.b/c^|)~~-~~*\n"), ("http://a.b/c2a<footnote-ref id=\"note\"/>", "[http://a.b/c2a](http://a.b/c2a)[^note]\n"),
            ("http://a.b/c2a<footnote-ref id=\"1\"/><b>x</b>", "[http://a.b/c2a](http://a.b/c2a)[^1]**x**\n"),
            ("http://a.b/c21.<latex>a&lt;b &amp; c</latex>", "[http://a.b/c21](http://a.b/c21).$a<b & c$\n"),
            ("http://a.b/c?d=1&amp;e=2)<a href=\"../工作/周报.xml\"><u>=</u></a>", "[http://a.b/c?d=1&e=2](http://a.b/c?d=1&e=2))[<u>=</u>](../工作/周报.xml)\n"),
            ("<a href=\"https://a.com/?x=1&amp;y=2\">.</a>http://a.b/c?d=1&amp;e=2&amp;<a href=\"https://a.com/\"><b>x</b></a>", "[.](https://a.com/?x=1&y=2)[http://a.b/c?d=1&e=2&](http://a.b/c?d=1&e=2&)[**x**](https://a.com/)\n"),
            ("http://a.b/c?d=1&amp;e=2<b>1.http://a.b/</b>", "[http://a.b/c?d=1&e=2](http://a.b/c?d=1&e=2)**1.http://a.b/**\n"), ("!http://a.b/c<em><del>|</del></em>", "\\![http://a.b/c](http://a.b/c)*~~|~~*\n"),
            ("<em>http://a.b/c)|</em>(", "*[http://a.b/c)|](http://a.b/c%29|)*(\n")] {
            let once = write_file(&crate::docxml::parse(&format!("<title></title><p>{xml}</p>")).unwrap(), "", None);
            assert_eq!(once, md);
            assert_eq!(write_file(&parse_file(&once, "", None), "", None), md);
        }
    }

    #[test]
    fn children_written_as_nothing_add_no_line() {
        let doc = crate::docxml::parse("<title></title><checkbox done=\"true\">a<sheet token=\"shtabc\"/></checkbox><ol><li seq=\"9\"><sheet token=\"shtabc\"/></li></ol><hr/>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- [x] a\n\n9. \n\n---\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn a_link_after_an_exclamation_mark_stays_a_link() {
        let doc = crate::docxml::parse("<title></title><p>Wow!<a href=\"https://a.com\">x</a> !<a href=\"#标题\"><b>!</b></a> \\!<a href=\"https://b.com\">y</a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "Wow\\![x](https://a.com) \\![**!**](#标题) \\\\\\![y](https://b.com)\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        let mut t = RichText::plain("a!");
        t.push("页", Marks { link: Some("ohmynote-wiki:页".into()), ..Default::default() });
        let doc = Document { blocks: vec![Block::new(BlockKind::Text, t)], ..Default::default() };
        assert_eq!(write_file(&doc, "", None), "a\\![[页]]\n");
    }

    #[test]
    fn quotes_and_callouts_nest_in_a_file() {
        let doc = crate::docxml::parse("<title></title><blockquote><blockquote><p>a</p></blockquote></blockquote><blockquote><blockquote><p></p></blockquote><p>b</p></blockquote><callout emoji=\"💡\" background-color=\"light-orange\" border-color=\"orange\"><p>x</p><blockquote><p>q</p></blockquote><callout emoji=\"📌\" background-color=\"light-orange\" border-color=\"orange\"><p>y</p></callout></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "> > a\n\n> > &nbsp;\n>\n> b\n\n> 💡 x\n>\n> > q\n>\n> > 📌 y\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        assert_eq!(crate::paste::markdown_to_blocks("> > a\n", Default::default())[0].children[0].kind, BlockKind::Text);
    }

    #[test]
    fn a_grid_is_written_with_the_blocks_around_it() {
        let doc = crate::docxml::parse("<title></title><checkbox done=\"false\">a</checkbox><grid><column width-ratio=\"0.5\"><checkbox done=\"true\">b</checkbox></column><column width-ratio=\"0.5\"><ol><li>c</li></ol></column></grid><ol><li>d</li></ol>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- [ ] a\n- [x] b\n\n1. c\n2. d\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn a_tables_caption_is_escaped_as_words() {
        let doc = |c: &str| crate::docxml::parse(&format!("<title></title><table caption=\"{c}\"><tr><td><p></p></td></tr></table>")).unwrap();
        let md = write_file(&doc("_= *a* # $x_1^2$ [b]"), "", None);
        assert_eq!(md, "\\_= \\*a\\* # $x_1^2$ \\[b\\]\n\n|  |\n| --- |\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert!(write_file(&doc("# x"), "", None).starts_with("\\# x\n"));
    }

    #[test]
    fn underlines_stay_open_inside_emphasis() {
        let doc = crate::docxml::parse("<title></title><p><em><u>http://a.b/c?</u></em> <u>http://a.b/c?d=1\u{a0}x</u> <u>a </u>b</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "*<u>http://a.b/c?</u>* <u>http://a.b/c?d=1\u{a0}x</u> <u>a</u> b\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn words_like_a_block_after_spaces_stay_words() {
        let doc = crate::docxml::parse("<title></title><p> # x</p><p>    - y</p><p>  &gt; z</p><p> 1. w</p><p> #</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, " \\# x\n\n    \\- y\n\n  \\> z\n\n 1\\. w\n\n \\#\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        let doc = crate::docxml::parse("<title></title><p>\u{a0}&gt;</p>").unwrap();
        assert_eq!(write_file(&doc, "", None), "\u{a0}\\>\n");
    }

    #[test]
    fn inline_code_with_backticks_reads_back() {
        let doc = crate::docxml::parse("<title></title><p><code>`</code></p><p><code>``x</code> and <code>a```b</code></p><p><code>x`</code></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "`` ` ``\n\n``` ``x ``` and ````a```b````\n\n`` x` ``\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        assert_eq!(parse_file("```rust\nx\n```\n", "", None).blocks[0].kind, BlockKind::Code { lang: "Rust".into(), caption: None, wrap: false, show_code: false, raw: false, lines: true });
    }

    #[test]
    fn spaces_around_a_cells_words_stay() {
        let doc = crate::docxml::parse("<title></title><table><tbody><tr><td><p> </p></td><td><h4>\u{a0}</h4></td><td><p> x  y </p></td></tr></tbody></table>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "| &#32; | &#160; | &#32;x  y&#32; |\n| --- | --- | --- |\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert_eq!(export(&doc, &Options::default()).text, "|   | \u{a0} |  x  y  |\n| --- | --- | --- |\n");
    }

    #[test]
    fn a_paragraph_starting_with_a_space_under_a_list_stays_apart() {
        let doc = crate::docxml::parse("<title></title><ul><li></li></ul><p> x</p><ol><li>a</li></ol><p>  b</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- \n\n&#32;x\n\n1. a\n\n&#32; b\n");
        let back = parse_file(&md, "", None);
        assert_eq!(write_file(&back, "", None), md);
        assert_eq!(back.blocks.iter().map(|b| b.text.text.as_str()).collect::<Vec<_>>(), ["", " x", "a", "  b"]);
    }

    #[test]
    fn a_bracket_in_a_links_words_reads_back() {
        let doc = crate::docxml::parse("<title></title><p><a href=\"https://a.com/?x=1&amp;y=2\">]</a> <a href=\"../a.md\">a [b] c\\</a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "[\\]](https://a.com/?x=1&y=2) [a \\[b\\] c\\\\](../a.md)\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
    }

    #[test]
    fn a_code_block_in_an_item_keeps_its_blank_lines() {
        let doc = crate::docxml::parse("<title></title><ul><li>a<pre lang=\"bash\"><code>x\n\n\ny\n\nz</code></pre><p>b</p></li></ul><p>c</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- a\n    ```bash\n    x\n\n\n    y\n\n    z\n    ```\n\n    b\n\nc\n");
        let back = parse_file(&md, "", None);
        assert_eq!(crate::docxml::serialize(&back), crate::docxml::serialize(&doc));
    }

    #[test]
    fn a_block_written_as_nothing_leaves_its_list_alone() {
        let doc = crate::docxml::parse("<title></title><checkbox done=\"true\">a</checkbox><countdown duration=\"60\" start-time=\"0\" notify=\"true\" color=\"#FF8800\" timing=\"duration\"/><ul><li>b</li></ul><ol><li>c</li></ol><sub-page-list/><ol><li>d</li></ol>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- [x] a\n- b\n\n1. c\n2. d\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn emphasis_next_to_the_same_emphasis_reads_back() {
        let doc = crate::docxml::parse("<title></title><p><b>d</b><b><u>中</u></b> <em>a</em><em><del>b</del></em> <del>x</del><del><u>y</u></del> <b>p</b><em>q</em></p>\
            <p><em><u>*</u></em> <b>*</b>|<b>\\</b><b><em>*</em></b></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "**d<u>中</u>** *a~~b~~* ~~x<u>y</u>~~ **p***q*\n\n*<u>\\*</u>* **\\***|**\\\\*****\\****\n");
        assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc));
        let doc = crate::docxml::parse("<title></title><p><u>http://a.b/c?</u> <b><em>http://a.b/c?d=1*</em></b> <b><em>a</em></b><b><em><u>b</u></em></b></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "<u>http://a.b/c?</u> ***http://a.b/c?d=1\\**** ***a<u>b</u>***\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn a_bookmark_is_written_as_its_link_would_be() {
        let doc = crate::docxml::parse("<title></title><bookmark href=\"https://e.com/?a&amp;b\"/><bookmark href=\"https://e.com/x y\" title=\"书 [签]\"/>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "https://e.com/?a&b\n\n[https://e.com/x y](https://e.com/x%20y)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    #[test]
    fn addresses_in_text_read_back_alike() {
        let doc = crate::docxml::parse("<title></title><p>http://a.b/c?d=1&amp;e=2~ x</p><p><b>http://a.b/</b> and <a href=\"https://a.b/c\"><em>https://a.b/c</em></a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "http://a.b/c?d=1&e=2\\~ x\n\n**http://a.b/** and *https://a.b/c*\n");
        let back = parse_file(&md, "", None);
        assert_eq!(back.blocks[0].text.runs.iter().map(|r| r.marks.link.as_deref()).collect::<Vec<_>>(), [Some("http://a.b/c?d=1&e=2"), None]);
        assert_eq!(back.blocks[0].text.text, "http://a.b/c?d=1&e=2~ x");
        assert_eq!(back.blocks[1].text.runs[0].marks.link.as_deref(), Some("http://a.b/"));
        assert_eq!(write_file(&back, "", None), md);
    }

    #[test]
    fn leading_spaces_and_tabs_stay() {
        let doc = crate::docxml::parse("<title></title><p>\t&amp;</p><p>a\t\tb</p><p>   lead</p><h2> 中</h2><h3>\u{a0}-</h3><ul><li>  </li><li>\t a</li></ul><checkbox done=\"false\">  x</checkbox><blockquote><p>\tq</p></blockquote>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "&#9;&\n\na\t\tb\n\n   lead\n\n## &#32;中\n\n### &#160;-\n\n- &#32;&#32;\n- &#9;&#32;a\n- [ ] &#32;&#32;x\n\n> &#9;q\n");
        let back = parse_file(&md, "", None);
        assert_eq!(crate::docxml::serialize(&back), crate::docxml::serialize(&doc));
        assert_eq!(write_file_with(&back, "", &Options { original: Some(&md), ..Default::default() }).text, md);
    }

    #[test]
    fn an_empty_item_last_stays_an_item() {
        for x in ["<ol><li></li></ol>", "<ul><li></li></ul>", "<checkbox done=\"true\"></checkbox>", "<checkbox done=\"false\"></checkbox>", "<p>a</p><ul><li>b</li><li></li></ul>"] {
            let doc = crate::docxml::parse(&format!("<title></title>{x}")).unwrap();
            let md = write_file(&doc, "", None);
            assert_eq!(crate::docxml::serialize(&parse_file(&md, "", None)), crate::docxml::serialize(&doc), "{md}");
        }
        let kinds = |md: &str| parse_file(md, "", None).blocks.iter().map(|b| b.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds("-\n\n*\n\n2)\n"), [BlockKind::Bullet, BlockKind::Bullet, BlockKind::Ordered { seq: Some(2) }]);
        assert_eq!(kinds("a\n-\n\n[x]\n"), [BlockKind::Text, BlockKind::Text, BlockKind::Text]);
    }

    #[test]
    fn an_empty_heading_stays_a_heading() {
        let doc = crate::docxml::parse("<title></title><h3></h3><p>###</p><p>#</p><h1>x</h1>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "### \n\n\\###\n\n\\#\n\n# x\n");
        let back = parse_file(&md, "", None);
        assert_eq!(crate::docxml::serialize(&back), crate::docxml::serialize(&doc));
        assert!(matches!(parse_file("#\n\n###### \n", "", None).blocks.iter().map(|b| b.kind.clone()).collect::<Vec<_>>()[..],
            [BlockKind::Heading { level: 1, .. }, BlockKind::Heading { level: 6, .. }]));
        assert_eq!(parse_file("＃\n", "", None).blocks[0].kind, BlockKind::Text);
    }

    #[test]
    fn a_divider_first_is_not_front_matter() {
        let doc = crate::docxml::parse("<title></title><hr/><p>a</p><hr/><p>b</p>").unwrap();
        let file = write_file(&doc, "", None);
        for text in [export(&doc, &Options::default()).text, clipboard(None, &doc.blocks, Path::new("/")), file.clone()] {
            assert!(text.starts_with("***\n"), "{text}");
            assert_eq!(write_file(&parse_file(&text, "", None), "", None), file);
        }
        assert!(write_file(&doc, "---\nx: 1\n---\n", None).starts_with("---\nx: 1\n---\n---\n"));
    }

    #[test]
    fn front_matter_frames_its_properties() {
        for f in ["---\na: 1\n---\n\n", "---\na: 1\n---\n", "---\r\na: 1\r\n---\r\n", "---\n---\n", "---\na: 1\n# c\n---"] {
            assert_eq!(framed_front(front_yaml(f), f), f);
        }
        assert_eq!(front_yaml("---\na: 1\nb: 2\n---\n\n"), "a: 1\nb: 2\n");
        assert_eq!(framed_front("a: 2\n", "---\na: 1\n---\n\n"), "---\na: 2\n---\n\n");
        assert_eq!(framed_front("a: 2\r\n", "---\r\na: 1\r\n---\r\n"), "---\r\na: 2\r\n---\r\n");
        assert_eq!(framed_front("a: 2\n", ""), "---\na: 2\n---\n");
        assert_eq!(framed_front("", "---\na: 1\n---\n\n"), "");
        let src = "---\ntags: [a]\n---\n\nbody\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.props.as_deref(), Some("tags: [a]\n"));
        assert_eq!(write_file(&doc, &framed_front(doc.props.as_deref().unwrap(), front_matter(src).0), None), src);
    }

    #[test]
    fn front_matter_needs_a_closing_line() {
        assert_eq!(front_matter("---\na: 1\n---\n\nbody"), ("---\na: 1\n---\n\n", "body"));
        assert_eq!(front_matter("---\nno end"), ("", "---\nno end"));
        assert_eq!(front_matter("body"), ("", "body"));
    }

    #[test]
    fn exports_tables() {
        let cell = |s: &str| TableCell { blocks: vec![Block::text(s)], ..TableCell::empty() };
        let t = Table { col_widths: vec![], header_rows: 1, header_col: false, caption: None, rows: vec![vec![cell("a"), cell("b|c")], vec![cell("1")]], nowrap: vec![] };
        assert_eq!(table(&t, false, &mut |_| None), "| a | b\\|c |\n| --- | --- |\n| 1 |  |");
        let mut captioned = t.clone();
        captioned.caption = Some("材料 $x^2$".into());
        assert_eq!(table(&captioned, false, &mut |_| None), "材料 $x^2$\n\n| a | b\\|c |\n| --- | --- |\n| 1 |  |");
        let src = "| a | b | c |\n| :--- | :---: | ---: |\n| 1 | 2 | 3 |";
        let doc = parse_file(src, "t", None);
        assert_eq!(write_file(&doc, "", None).trim_end(), "| a | b | c |\n| --- | :---: | ---: |\n| 1 | 2 | 3 |");
    }

    #[test]
    fn justified_table_cells_lose_their_alignment() {
        let cell = |s: &str, align: Align| {
            let mut b = Block::new(BlockKind::Text, RichText::plain(s));
            b.align = align;
            TableCell { blocks: vec![b], ..TableCell::empty() }
        };
        let t = Table { col_widths: vec![], header_rows: 1, header_col: false, caption: None, rows: vec![vec![cell("h", Align::Left)], vec![cell("1", Align::Justify)]], nowrap: vec![] };
        let doc = Document { title: RichText::plain("t"), blocks: vec![Block::new(BlockKind::Table(t), RichText::default())], ..Default::default() };
        assert_eq!(write_file(&doc, "", None).trim_end(), "| h |\n| --- |\n| 1 |");
        assert!(losses(&doc).contains(&Loss::Align), "{:?}", losses(&doc));
    }

    #[test]
    fn wiki_embeds_become_pictures_when_the_file_is_there() {
        let root = crate::vfs::TestDir::new("fdl-embed");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", "files", "deep/er"] { crate::vfs::create_dir_all(root.join(d)).unwrap(); }
        crate::vfs::write(root.join(".obsidian/app.json"), r#"{"attachmentFolderPath":"files"}"#).unwrap();
        for f in ["notes/p 1.png", "files/att.png", "deep/er/far.png", "drawing.svg", "notes/twice.png", "files/twice.png"] { crate::vfs::write(root.join(f), b"png").unwrap(); }
        let src = "4、\n\n![[p 1.png]]\n\n![[p 1.png|300x200]]\n\n![[att.png]]\n\n![[far.png]]\n\n![[missing.png]]\n\n![[page#heading]]\n\n![[drawing.svg]]\n\n![[deep/er/far.png]]\n";
        let mut doc = parse_file(src, "page", Some(&notes));
        wiki_images(&mut doc.blocks, &notes, None);
        let pics: Vec<(PathBuf, Option<f32>)> = doc.blocks.iter().filter_map(|b| match &b.kind {
            BlockKind::Image { src, width, .. } => Some((PathBuf::from(src), *width)),
            _ => None,
        }).collect();
        let p1 = notes.join("p 1.png");
        assert_eq!(pics, vec![(p1.clone(), None), (p1, Some(300.)), (root.join("files/att.png"), None), (root.join("deep/er/far.png"), None), (root.join("deep/er/far.png"), None)]);
        let texts: Vec<&str> = doc.blocks.iter().map(|b| b.text.text.as_str()).filter(|t| !t.is_empty()).collect();
        assert_eq!(texts, vec!["4、", "![[missing.png]]", "![[page#heading]]", "![[drawing.svg]]"]);
        let mut blocks = crate::paste::markdown_to_blocks("![[att.png]]\n", crate::paste::Off { file: true, ..Default::default() });
        wiki_images(&mut blocks, &notes, None);
        assert!(matches!(&blocks[0].kind, BlockKind::Image { src, .. } if Path::new(src) == root.join("files/att.png")), "{blocks:?}");
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn wiki_embeds_take_the_shortest_path_of_a_shared_name() {
        let root = crate::vfs::TestDir::new("fdl-shortest");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", "a/b/c", "d", "e"] { crate::vfs::create_dir_all(root.join(d)).unwrap(); }
        for f in ["a/b/c/pic.png", "d/pic.png", "d/tie.png", "e/tie.png"] { crate::vfs::write(root.join(f), b"png").unwrap(); }
        let mut doc = parse_file("![[pic.png]]\n\n![[tie.png]]\n", "page", Some(&notes));
        wiki_images(&mut doc.blocks, &notes, None);
        assert!(matches!(&doc.blocks[0].kind, BlockKind::Image { src, .. } if Path::new(src) == root.join("d/pic.png")), "{:?}", doc.blocks[0]);
        assert_eq!(doc.blocks[1].text.text, "![[tie.png]]");
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn wiki_embeds_round_trip_in_place() {
        let root = crate::vfs::TestDir::new("fdl-embed-rt");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", "files"] { crate::vfs::create_dir_all(root.join(d)).unwrap(); }
        crate::vfs::write(root.join(".obsidian/app.json"), r#"{"attachmentFolderPath":"files"}"#).unwrap();
        crate::vfs::write(root.join("files/a.png"), b"png").unwrap();
        let src = "intro\n\n![[a.png|300]]\n\n![[a.png]]\n\n![[Note]]\n\nend\n";
        let opts = |o| Options { wiki: Some((notes.as_path(), None)), original: Some(o), dir: Some(&notes), ..Default::default() };
        let read = |text: &str| { let mut d = parse_file(text, "t", None); resolve_present(&mut d.blocks, &notes); wiki_images(&mut d.blocks, &notes, None); d };
        let mut doc = read(src);
        assert_eq!(doc.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Image { .. })).count(), 2);
        assert_eq!(write_file_with(&doc, "", &opts(src)).text, src);
        doc.blocks[0] = Block::text("first");
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert_eq!(out, src.replace("intro", "first"));
        assert_eq!(write_file_with(&read(&out), "", &opts(&out)).text, out);
        crate::vfs::write(root.join("files/b.png"), b"png").unwrap();
        if let BlockKind::Image { src, .. } = &mut doc.blocks[2].kind { *src = root.join("files").join("b.png").to_string_lossy().into_owned(); }
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert_eq!(out, src.replace("intro", "first").replace("![[a.png]]", "![](../files/b.png)"));
        assert_relative(&out);
        let again = read(&out);
        assert!(matches!(&again.blocks[2].kind, BlockKind::Image { src, .. } if Path::new(src) == root.join("files").join("b.png")), "{:?}", again.blocks[2]);
        if let BlockKind::Image { width, .. } = &mut doc.blocks[1].kind { *width = Some(120.); }
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert!(out.contains("<img src=\"../files/a.png\" width=\"120\">"), "{out}");
        assert_relative(&out);
        let a = root.join("files").join("a.png");
        assert!(read(&out).blocks.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, width: Some(w), .. } if Path::new(src) == a && *w == 120.)));
        doc.blocks[1].align = Align::Right;
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert!(out.contains("<img src=\"../files/a.png\" width=\"120\" align=\"right\">"), "{out}");
        assert!(read(&out).blocks.iter().any(|b| b.align == Align::Right && matches!(&b.kind, BlockKind::Image { width: Some(w), .. } if *w == 120.)));
        if let BlockKind::Image { width, .. } = &mut doc.blocks[1].kind { *width = None; }
        doc.blocks[1].align = Align::Left;
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert!(out.contains("<img src=\"../files/a.png\" align=\"left\">"), "{out}");
        let again = read(&out);
        assert!(again.blocks.iter().any(|b| b.align == Align::Left && matches!(&b.kind, BlockKind::Image { src, width: None, .. } if Path::new(src) == a)), "{:?}", again.blocks);
        assert!(!crate::markdown::losses(&doc).contains(&Loss::Align));
        doc.blocks[1].align = Align::Center;
        assert!(!write_file_with(&doc, "", &opts(src)).text.contains("<img"));
        let out = write_file_with(&read(src), "", &Options { dir: Some(&notes), ..Default::default() }).text;
        assert!(out.contains("<img src=\"../files/a.png\" width=\"300\">") && out.contains("![](../files/a.png)"), "{out}");
        assert_relative(&out);
        let _ = crate::vfs::remove_dir_all(&root);
    }

    fn assert_relative(out: &str) {
        let srcs = out.lines().filter_map(|l| l.split_once("](").map(|(_, r)| r.trim_end_matches(')')).or_else(|| l.split_once("src=\"").map(|(_, r)| r.split('"').next().unwrap())));
        for s in srcs {
            let drive = s.as_bytes().get(1) == Some(&b':') && s.as_bytes()[0].is_ascii_alphabetic();
            assert!(!drive && !s.starts_with('/') && !s.starts_with('\\') && !s.contains('\\'), "{s} in {out}");
        }
    }

    #[test]
    fn in_place_pictures_are_relative_to_the_file() {
        let root = crate::vfs::TestDir::new("fdl-relative");
        let notes = root.join("notes");
        for d in ["notes/pics", "files", "far/away"] { crate::vfs::create_dir_all(root.join(d)).unwrap(); }
        for f in ["notes/pics/a.png", "files/b.png", "far/away/c.png"] { crate::vfs::write(root.join(f), b"png").unwrap(); }
        let pic = |p: PathBuf, w: Option<f32>| { let mut b = Block::new(BlockKind::Image { src_kind: "src".into(), src: p.to_string_lossy().into_owned(), width: w, height: None, caption: None, crop: None, share: None }, RichText::default()); b.align = Align::Center; b };
        let doc = Document { blocks: vec![pic(notes.join("pics").join("a.png"), None), pic(root.join("files").join("b.png"), Some(50.)), pic(root.join("far").join("away").join("c.png"), None)], ..Default::default() };
        let want = "![](pics/a.png)\n\n<img src=\"../files/b.png\" width=\"50\">\n\n![](../far/away/c.png)\n";
        assert_eq!(write_file_with(&doc, "", &Options { dir: Some(&notes), ..Default::default() }).text, want);
        assert_eq!(write_file(&doc, "", Some(&notes)), want);
        assert_relative(want);
        let mut back = parse_file(want, "t", None);
        resolve_present(&mut back.blocks, &notes);
        let srcs: Vec<_> = back.blocks.iter().filter_map(|b| match &b.kind { BlockKind::Image { src, .. } => Some(PathBuf::from(src)), _ => None }).collect();
        assert_eq!(srcs, [notes.join("pics/a.png"), root.join("files/b.png"), root.join("far/away/c.png")]);
        let local = parse_file("![](../files/b.png)\n", "t", Some(&notes));
        assert_eq!(write_file(&local, "", Some(&notes)), "![](../files/b.png)\n");
        assert!(srcs.iter().all(|p| p.fs_is_file()));
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn windows_separators_in_a_picture_reach_the_file() {
        let root = crate::vfs::TestDir::new("fdl-backslash");
        crate::vfs::create_dir_all(root.join("pics/sub")).unwrap();
        for f in ["pics/a.png", "pics/sub/b c.png"] { crate::vfs::write(root.join(f), b"png").unwrap(); }
        let text = "![](pics\\a.png)\n\n![](pics\\sub/b%20c.png)\n\n![](.\\pics\\a.png)\n";
        let want = [root.join("pics/a.png"), root.join("pics/sub/b c.png"), root.join("pics/a.png")];
        let srcs = |d: &Document| d.blocks.iter().filter_map(|b| match &b.kind { BlockKind::Image { src, .. } => Some(PathBuf::from(src)), _ => None }).collect::<Vec<_>>();
        let mut here = parse_file(text, "t", None);
        resolve_present(&mut here.blocks, &root);
        assert_eq!(srcs(&here), want);
        assert_eq!(srcs(&parse_file(text, "t", Some(&root))), want);
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn wiki_embeds_reach_pictures_in_a_hidden_attachment_folder() {
        let root = crate::vfs::TestDir::new("fdl-hidden");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", ".attachments/sub", "normal", ".cache", ".backups", ".ohmynote", ".git"] {
            crate::vfs::create_dir_all(root.join(d)).unwrap();
        }
        for f in [".attachments/hidden.png", ".attachments/sub/deep.png", "normal/visible.png", ".cache/visible.png",
            ".cache/twice.png", ".backups/twice.png", ".ohmynote/omn.png", ".git/ignored.png", ".obsidian/app.png"] {
            crate::vfs::write(root.join(f), b"png").unwrap();
        }
        let src = "![[hidden.png]]\n\n![[deep.png]]\n\n![[visible.png]]\n\n![[twice.png]]\n\n![[omn.png]]\n\n![[ignored.png]]\n\n![[app.png]]\n";
        let mut doc = parse_file(src, "page", Some(&notes));
        wiki_images(&mut doc.blocks, &notes, None);
        let pics: Vec<PathBuf> = doc.blocks.iter().filter_map(|b| match &b.kind {
            BlockKind::Image { src, .. } => Some(PathBuf::from(src)),
            _ => None,
        }).collect();
        assert_eq!(pics, vec![root.join(".attachments/hidden.png"), root.join(".attachments/sub/deep.png"), root.join("normal/visible.png")]);
        let texts: Vec<&str> = doc.blocks.iter().map(|b| b.text.text.as_str()).filter(|t| !t.is_empty()).collect();
        assert_eq!(texts, vec!["![[twice.png]]", "![[omn.png]]", "![[ignored.png]]", "![[app.png]]"]);
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn local_and_app_links_round_trip() {
        let src = "[报告](file:///Users/a/%E6%8A%A5%E5%91%8A%20v2.pdf) [夹](/Users/a/项目) [盘](file:///C:/a/b.docx) [聊](whatsapp://send?phone=1) [库](obsidian://open?vault=a&file=b) [电话](tel:+861380000)\n";
        let doc = parse_file(src, "page", None);
        let links: Vec<String> = doc.blocks[0].text.spans().filter_map(|(_, m)| m.link.clone()).collect();
        assert_eq!(links, ["file:///Users/a/%E6%8A%A5%E5%91%8A%20v2.pdf", "/Users/a/项目", "file:///C:/a/b.docx", "whatsapp://send?phone=1", "obsidian://open?vault=a&file=b", "tel:+861380000"]);
        assert_eq!(write_file(&doc, "", None), src);
        let doc = parse_file("[x](javascript:alert(1)) [y](ms-msdt:/id)\n", "page", None);
        assert!(doc.blocks[0].text.spans().all(|(_, m)| m.link.is_none()));
        let xml = crate::docxml::serialize(&parse_file(src, "x", None));
        assert!(xml.contains("whatsapp://send?phone=1") && xml.contains("file:///C:/a/b.docx"), "{xml}");
    }

    #[test]
    fn wiki_links_read_as_links_and_write_back() {
        let src = "See [[Page]], [[Other Note|the alias]] and [[Deep/Path/Note#Some Heading]].\n\n- [[a#^block]] and `[[code]]`\n\n> [[Quoted]]\n\n| a | b |\n| --- | --- |\n| [[Page\\|alias]] | [[Plain]] |\n\n![[embed]] text\n";
        let doc = parse_file(src, "page", None);
        let links: Vec<(String, String)> = doc.blocks.iter().flat_map(|b| {
            let mut texts = vec![&b.text];
            texts.extend(b.children.iter().map(|c| &c.text));
            if let BlockKind::Table(t) = &b.kind { texts.extend(t.rows.iter().flatten().flat_map(|c| c.blocks.iter().map(|b| &b.text))); }
            texts.into_iter().flat_map(|t| t.spans().filter_map(|(r, m)| Some((t.text[r].to_string(), m.link.clone()?))).collect::<Vec<_>>()).collect::<Vec<_>>()
        }).collect();
        assert_eq!(links, [("Page", "Page"), ("the alias", "Other Note|the alias"), ("Deep/Path/Note#Some Heading", "Deep/Path/Note#Some Heading"), ("a#^block", "a#^block"), ("Quoted", "Quoted"), ("alias", "Page|alias"), ("Plain", "Plain")]
            .map(|(t, l)| (t.to_string(), format!("ohmynote-wiki:{l}"))));
        assert_eq!(write_file(&doc, "", None), src);
        let mut doc = parse_file("[[Page]] and [[Note|old]]\n", "page", None);
        let t = &mut doc.blocks[0].text;
        let text = t.text.replacen("old", "new label", 1);
        let marks: Vec<_> = t.spans().map(|(r, m)| (r, m.clone())).collect();
        let mut fresh = RichText::plain("");
        for (r, m) in marks { let s = &t.text[r]; fresh.push(if s == "old" { "new label" } else { s }, m); }
        assert_eq!(fresh.text, text);
        doc.blocks[0].text = fresh;
        assert_eq!(write_file(&doc, "", None), "[[Page]] and [[Note|new label]]\n");
        let xml = crate::docxml::serialize(&parse_file("[[Page#H|alias]]\n", "x", None));
        let back = crate::docxml::parse(&xml).unwrap();
        assert_eq!(to_markdown(&back), "# x\n\n[[Page#H|alias]]\n");
    }

    #[test]
    fn heading_anchors_and_links() {
        assert_eq!(heading_slug("Hello, World!"), "hello-world");
        assert_eq!(heading_slug(" 第 3 节：安装 "), "第-3-节安装");
        assert_eq!(heading_slug("a_b-C"), "a_b-c");
        let src = "# 概述\n\n## Getting Started\n\n## 概述\n\n见[安装](#getting-started)和[第二个](#%E6%A6%82%E8%BF%B0-1)\n";
        let doc = parse_file(src, "t", None);
        let anchors: Vec<String> = heading_anchors(&doc).into_iter().map(|h| h.2).collect();
        assert_eq!(anchors, ["概述", "getting-started", "概述-1"]);
        let ids: Vec<BlockId> = heading_anchors(&doc).into_iter().map(|h| h.0).collect();
        assert_eq!(find_heading(&doc, "#getting-started"), Some(ids[1]));
        assert_eq!(find_heading(&doc, "#Getting Started"), Some(ids[1]));
        assert_eq!(find_heading(&doc, "#%E6%A6%82%E8%BF%B0-1"), Some(ids[2]));
        assert_eq!(find_heading(&doc, "概述"), Some(ids[0]));
        assert_eq!(find_heading(&doc, "#nope"), None);
        assert_eq!(find_heading(&doc, "#"), None);
        let link = doc.blocks.iter().flat_map(|b| b.text.spans()).find_map(|(_, m)| m.link.clone());
        assert_eq!(link.as_deref(), Some("#getting-started"));
        let out = write_file(&doc, "", None);
        assert!(out.contains("[安装](#getting-started)") && out.contains("[第二个](#%E6%A6%82%E8%BF%B0-1)"), "{out}");
        assert_eq!(write_file(&parse_file(&out, "t", None), "", None), out);
    }

    #[test]
    fn wiki_parts_split_page_heading_and_alias() {
        assert_eq!(wiki_parts("Page"), ("Page", ""));
        assert_eq!(wiki_parts("Page|alias"), ("Page", ""));
        assert_eq!(wiki_parts("Page#Heading|alias"), ("Page", "Heading"));
        assert_eq!(wiki_parts("Page#Outer#Inner"), ("Page", "Inner"));
        assert_eq!(wiki_parts("Page#^block1"), ("Page", ""));
        assert_eq!(wiki_parts("#Here"), ("", "Here"));
        assert_eq!(wiki_parts("a/b/Page "), ("a/b/Page", ""));
    }

    #[test]
    fn wiki_links_resolve_like_obsidian() {
        let v = crate::vfs::TestDir::new("fdl-wiki");
        for f in ["Top.md", "notes/Page.md", "notes/deep/Page.md", "other/Same.md", "notes/Same.md", "x/y/Same.md", "a/b/Only Here.md",
            "Note v1.2.md", "files/report.pdf", "Ratio：Odds.md", ".trash/Gone.md", "notes/Here.md", ".attachments/hidden.pdf"] {
            let p = v.join(f);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(&p, b"x").unwrap();
        }
        let from = v.join("notes/Here.md");
        let r = |name: &str| resolve_wiki(name, &from, &v).map(|p| p.strip_prefix(&v).unwrap().to_string_lossy().replace('\\', "/"));
        assert_eq!(r("Top").as_deref(), Some("Top.md"));
        assert_eq!(r("top").as_deref(), Some("Top.md"));
        assert_eq!(r("Page").as_deref(), Some("notes/Page.md"));
        assert_eq!(r("deep/Page").as_deref(), Some("notes/deep/Page.md"));
        assert_eq!(r("Same").as_deref(), Some("notes/Same.md"));
        assert_eq!(r("y/same").as_deref(), Some("x/y/Same.md"));
        assert_eq!(r("only here").as_deref(), Some("a/b/Only Here.md"));
        assert_eq!(r("/a/b/Only Here").as_deref(), Some("a/b/Only Here.md"));
        assert_eq!(r("Note v1.2").as_deref(), Some("Note v1.2.md"));
        assert_eq!(r("report.pdf").as_deref(), Some("files/report.pdf"));
        assert_eq!(r("Ratio:Odds").as_deref(), Some("Ratio：Odds.md"));
        assert_eq!(r("").as_deref(), Some("notes/Here.md"));
        assert_eq!(r("Missing"), None);
        assert_eq!(r("Gone"), None);
        assert_eq!(r("z/Same"), None);
        assert_eq!(r("../Top").as_deref(), Some("Top.md"));
        assert_eq!(r("./deep/page").as_deref(), Some("notes/deep/Page.md"));
        assert_eq!(r("../Page"), None);
        assert_eq!(r("hidden.pdf").as_deref(), Some(".attachments/hidden.pdf"));
        let from = v.join("a/b/Only Here.md");
        assert_eq!(resolve_wiki("Same", &from, &v), Some(v.join("notes/Same.md")));
        assert_eq!(resolve_wiki("Page", &from, &v), Some(v.join("notes/Page.md")));
        let _ = crate::vfs::remove_dir_all(&v);
    }

    #[test]
    fn attachments_follow_the_vaults_settings() {
        let v = crate::vfs::TestDir::new("fdl-attach");
        let dir = v.join("notes");
        for d in [".obsidian", "notes", "a", "b"] { crate::vfs::create_dir_all(v.join(d)).unwrap(); }
        let set = |json: &str| { crate::vfs::write(v.join(".obsidian/app.json"), json).unwrap(); Attach::of(&v) };
        for (json, at) in [("{}", v.to_path_buf()), (r#"{"attachmentFolderPath":"/"}"#, v.to_path_buf()), (r#"{"attachmentFolderPath":"./"}"#, dir.clone()),
            (r#"{"attachmentFolderPath":"./img"}"#, dir.join("img")), (r#"{"attachmentFolderPath":"files/pics/"}"#, v.join("files/pics"))] {
            assert_eq!(set(json).folder(&dir), at, "{json}");
        }
        crate::vfs::write(v.join("a/x.png"), "x").unwrap();
        crate::vfs::write(v.join("a/y y.png"), "y").unwrap();
        crate::vfs::write(v.join("b/y y.png"), "y").unwrap();
        let a = set("{}");
        assert_eq!(a.picture("../a/x.png", &dir, None), "![[x.png]]");
        assert_eq!(a.picture("../a/y y.png", &dir, Some(300.)), "![[a/y y.png|300]]");
        assert_eq!(set(r#"{"newLinkFormat":"absolute"}"#).picture("../a/x.png", &dir, None), "![[a/x.png]]");
        let md = set(r#"{"newLinkFormat":"relative","useMarkdownLinks":true}"#);
        assert_eq!(md.picture("../a/y y.png", &dir, None), "![](../a/y%20y.png)");
        assert_eq!(md.picture("../a/x.png", &dir, Some(200.)), "![|200](../a/x.png)");
        let _ = crate::vfs::remove_dir_all(&v);
    }

    #[test]
    fn new_documents_are_markdown_where_markdown_lives() {
        let t = crate::vfs::TestDir::new("fdl-md-default");
        for d in ["vault/.obsidian", "vault/sub", "mixed", "docs", "empty"] { crate::vfs::create_dir_all(t.join(d)).unwrap(); }
        for f in ["mixed/a.md", "mixed/b.md", "mixed/c.xml", "docs/a.xml", "docs/b.md", "docs/c.xml"] { crate::vfs::write(t.join(f), "x").unwrap(); }
        assert!(markdown_by_default(&t.join("vault")) && markdown_by_default(&t.join("vault/sub")) && markdown_by_default(&t.join("mixed")));
        assert!(!markdown_by_default(&t.join("docs")) && !markdown_by_default(&t.join("empty")));
        let _ = crate::vfs::remove_dir_all(&t);
    }

    #[test]
    fn wiki_vault_is_the_nearest_sensible_root() {
        let t = crate::vfs::TestDir::new("fdl-vault");
        for d in ["obs/.obsidian", "obs/sub", "lib/Vault/notes", "mnt/a", "loose"] { crate::vfs::create_dir_all(t.join(d)).unwrap(); }
        let lib = t.join("lib");
        let mounts = [t.join("mnt")];
        assert_eq!(wiki_vault(&t.join("obs/sub/x.md"), Some(&lib), &mounts), t.join("obs"));
        assert_eq!(wiki_vault(&t.join("mnt/a/x.md"), Some(&lib), &mounts), t.join("mnt"));
        assert_eq!(wiki_vault(&t.join("lib/Vault/notes/x.md"), Some(&lib), &mounts), t.join("lib/Vault"));
        assert_eq!(wiki_vault(&t.join("lib/x.md"), Some(&lib), &mounts), lib);
        assert_eq!(wiki_vault(&t.join("loose/x.md"), Some(&lib), &mounts), t.join("loose"));
        let _ = crate::vfs::remove_dir_all(&t);
    }

    #[test]
    fn annotations_round_trip_losslessly_in_markdown() {
        for kind in AnnotationKind::ALL {
            let mut b = Block::text("");
            b.text.push("pre ", Marks::default());
            let ann = Annotation::new(kind, Some("red".into()));
            b.text.push("bold", Marks { bold: true, annotation: Some(ann.clone()), ..Default::default() });
            b.text.push(" mid", Marks { annotation: Some(ann.clone()), ..Default::default() });
            b.text.push(" post", Marks::default());
            let doc = Document { title: RichText::plain("t"), blocks: vec![b], ..Default::default() };
            let md = write_file(&doc, "", None);
            assert!(md.contains(&format!("data-mark=\"{}\"", kind.as_str())), "{md}");
            assert!(md.contains("data-mark-color=\"red\""), "{md}");
            assert_eq!(md.matches("data-mark=").count(), 1, "adjacent runs should coalesce: {md}");
            let back = parse_file(&md, "t", None);
            assert_eq!(crate::docxml::serialize(&back), crate::docxml::serialize(&doc), "kind={kind:?}\nmd={md}");
            assert!(losses(&doc).is_empty(), "kind={kind:?} losses={:?}", losses(&doc));
        }
        let default_circle = "<title>t</title>\n<p><span annotation=\"circle\">圈出</span></p>\n";
        let d = crate::docxml::parse(default_circle).unwrap();
        let md = write_file(&d, "", None);
        assert!(md.contains("data-mark=\"circle\"") && !md.contains("data-mark-color="), "{md}");
        let back = parse_file(&md, "t", None);
        assert_eq!(crate::docxml::serialize(&back), default_circle);
    }
}

#[cfg(test)]
mod html_blocks {
    use super::*;

    const README: &str = "# T\n\n<div align=\"center\">\n  <img src=\"logo.png\" width=\"100\">\n  <h1>Hi</h1>\n</div>\n\nText with <br> and <kbd>Ctrl</kbd>, a<sub>2</sub>, <a href=\"x\">a</a> and <!-- c -->.\n\n<details>\n<summary>More</summary>\n\nInside **bold**.\n\n</details>\n\n<p align=\"center\">\n  <b>centred</b>\n</p>\n\n<!--\nseveral\n\nlines\n-->\n\n<script>\nlet a = 1;\n\nlet b = 2;\n</script>\n\n- item\n    <div>in an item</div>\n";
    const MDX: &str = "---\ntitle: Quickstart\n---\n\nimport { Card } from '/snippets/card.mdx'\nimport Note from \"./note\";\nexport const meta = { a: 1 }\n\n# Start\n\n<CardGroup cols={2}>\n  <Card title=\"A\" icon=\"rocket\" />\n  <Card title=\"B\" />\n</CardGroup>\n\n<Note>\nA note with *words*.\n</Note>\n\n<>\nfragment\n</>\n";

    fn raw(doc: &Document) -> Vec<String> {
        let mut out = vec![];
        fn walk(bs: &[Block], out: &mut Vec<String>) { for b in bs { if let BlockKind::Code { raw: true, .. } = b.kind { out.push(b.text.text.clone()) } walk(&b.children, out) } }
        walk(&doc.blocks, &mut out);
        out
    }

    #[test]
    fn html_blocks_and_jsx_come_back_byte_for_byte() {
        for src in [README, MDX] {
            let (front, _) = front_matter(src);
            let doc = parse_file(src, "t", None);
            assert_eq!(write_file(&doc, front, None), src, "written anew");
            assert_eq!(write_file_with(&doc, front, &Options { original: Some(src), ..Default::default() }).text, src, "saved over itself");
        }
        let readme = parse_file(README, "t", None);
        assert_eq!(raw(&readme), ["<div align=\"center\">\n  <img src=\"logo.png\" width=\"100\">\n  <h1>Hi</h1>\n</div>", "<details>\n<summary>More</summary>", "</details>",
            "<p align=\"center\">\n  <b>centred</b>\n</p>", "<!--\nseveral\n\nlines\n-->", "<script>\nlet a = 1;\n\nlet b = 2;\n</script>", "<div>in an item</div>"]);
        assert!(readme.blocks.iter().any(|b| b.kind == BlockKind::Text && b.text.text == "Inside bold."));
        let mdx = parse_file(MDX, "t", None);
        assert_eq!(raw(&mdx).len(), 4);
        assert!(matches!(&mdx.blocks[0].kind, BlockKind::Code { lang, raw: true, .. } if lang == "JavaScript"));
        assert!(matches!(&mdx.blocks[2].kind, BlockKind::Code { lang, raw: true, .. } if lang == "HTML"));
        let mut doc = mdx.clone();
        doc.blocks[2].text = RichText::plain("<CardGroup cols={3}>\n  <Card title=\"A\" />\n</CardGroup>");
        let out = write_file_with(&doc, front_matter(MDX).0, &Options { original: Some(MDX), ..Default::default() }).text;
        assert_eq!(out, MDX.replace("cols={2}>\n  <Card title=\"A\" icon=\"rocket\" />\n  <Card title=\"B\" />", "cols={3}>\n  <Card title=\"A\" />"));
        doc.blocks[2].text = RichText::plain("plain words");
        assert!(write_file(&doc, "", None).contains("```html\nplain words\n```"));
        assert!(matches!(parse_file("<img src=\"a.png\" width=\"200\">\n", "t", None).blocks[0].kind, BlockKind::Image { .. }));
    }

    #[test]
    fn words_with_tags_in_them_are_no_html_block() {
        for src in ["<span>a</span> and more", "a line\n<span>", "    <div>", "<kbd>Ctrl</kbd>+C", "import the notes", "export your notes", "<https://a.b>"] {
            assert!(raw(&parse_file(src, "t", None)).is_empty(), "{src}");
        }
        assert_eq!(raw(&parse_file("words\n<div>\n", "t", None)), ["<div>"], "a block tag interrupts a paragraph");
        assert_eq!(raw(&parse_file("<span>\n", "t", None)), ["<span>"], "a lone tag after nothing");
    }

    #[test]
    fn tags_among_words_are_not_escaped_and_typed_ones_stay_words() {
        let p = |s: &str| Document { blocks: vec![Block::text(s)], ..Default::default() };
        let out = write_file(&p("press <kbd>Ctrl</kbd>, H<sub>2</sub>O, <a href=\"x\">a</a>, <!-- c -->"), "", None);
        assert_eq!(out, "press <kbd>Ctrl</kbd>, H<sub>2</sub>O, <a href=\"x\">a</a>, <!-- c -->\n");
        for typed in ["<div>", "<details>", "<Note>", "<!-- c -->", "<img src=\"a.png\">", "<span>", "import x from 'y'", "export const a = 1", "<u>x</u>", "a <br> b", "1 < 2 > 0", "<https://a.b>"] {
            let out = write_file(&p(typed), "", None);
            let back = parse_file(&out, "t", None);
            assert_eq!((back.blocks.len(), &back.blocks[0].kind, back.blocks[0].text.text.as_str()), (1, &BlockKind::Text, typed), "{typed} as {out}");
        }
    }

    #[test]
    fn an_edited_html_block_keeps_its_spacing_to_a_paragraph() {
        let src = "Intro words\n<details>\n<summary>More</summary>\n\nHidden details.\n</details>\n\nEnd\n";
        let save = |edit: &dyn Fn(&mut Block) -> bool| {
            let mut doc = parse_file(src, "t", None);
            for b in &mut doc.blocks { if edit(b) { b.text.push(" Z", Marks::default()) } }
            write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text
        };
        let raw = |b: &Block| matches!(b.kind, BlockKind::Code { raw: true, .. });
        assert_eq!(save(&|_| true), "Intro words Z\n<details>\n<summary>More</summary> Z\n\nHidden details. Z\n</details> Z\n\nEnd Z\n");
        assert_eq!(save(&|b| raw(b)), "Intro words\n<details>\n<summary>More</summary> Z\n\nHidden details.\n</details> Z\n\nEnd\n");
        assert_eq!(save(&|b| !raw(b)), "Intro words Z\n<details>\n<summary>More</summary>\n\nHidden details. Z\n</details>\n\nEnd Z\n");
    }

    #[test]
    fn the_raw_flag_round_trips_through_docxml() {
        let doc = parse_file(MDX, "t", None);
        let xml = crate::docxml::serialize(&doc);
        assert!(xml.contains("<pre lang=\"html\" md-raw=\"true\">"), "{xml}");
        let kinds = |bs: &[Block]| bs.iter().map(|b| (b.kind.clone(), b.text.text.clone())).collect::<Vec<_>>();
        assert_eq!(kinds(&crate::docxml::parse(&xml).unwrap().blocks), kinds(&doc.blocks));
    }

    #[test]
    fn chinese_bold_in_markdown_edits_and_round_trips() {
        use crate::editor::core::{Core, Pos, Selection};
        let mut c = Core::new(parse_file("", "t", None));
        let b = c.doc.blocks[0].id;
        c.sel = Selection::caret(Pos::new(b, 0));
        for ch in "**中文**，".chars() {
            c.insert_text(&ch.to_string());
            c.markdown_inline_shortcut();
        }
        let t = c.text_of(b).unwrap();
        assert_eq!(t.text, "中文，");
        assert!(t.marks_at(1).bold && !t.marks_at(t.len()).bold, "{:?}", t.runs);
        let saved = write_file(&c.doc, "", None);
        assert_eq!(saved, "**中文**，\n");
        let back = parse_file(&saved, "t", None);
        assert_eq!(back.blocks[0].text.text, "中文，");
        assert!(back.blocks[0].text.marks_at(1).bold && !back.blocks[0].text.marks_at(back.blocks[0].text.len()).bold);

        let mut c = Core::new(parse_file("普通中文123abc", "t", None));
        let b = c.doc.blocks[0].id;
        c.sel = Selection { anchor: Pos::new(b, "普通".len()), head: Pos::new(b, "普通中文123abc".len()) };
        c.toggle_mark(|m| m.bold, |m, v| m.bold = v);
        let saved = write_file(&c.doc, "", None);
        assert_eq!(saved, "普通**中文123abc**\n");
        let back = parse_file(&saved, "t", None);
        assert_eq!(back.blocks[0].text.text, "普通中文123abc");
        assert!(!back.blocks[0].text.marks_at("普通".len()).bold && back.blocks[0].text.marks_at(back.blocks[0].text.len()).bold);
    }

    #[test]
    fn angle_bracket_paths_with_spaces_parse_resolve_and_round_trip() {
        let src = "[Local document](<./My Documents/example.md>)\n\n![Image](<./My Images/example.png>)\n\n![With parens](<./My Images/a (1).png> \"Title )\")\n\nSee ![Inline](<./My Images/a (1).png>) here.\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.blocks[0].text.text, "Local document");
        assert_eq!(doc.blocks[0].text.runs[0].marks.link.as_deref(), Some("./My Documents/example.md"));
        assert!(matches!(&doc.blocks[1].kind, BlockKind::Image { src, caption, .. } if src == "./My Images/example.png" && caption.as_deref() == Some("Image")));
        assert!(matches!(&doc.blocks[2].kind, BlockKind::Image { src, caption, .. } if src == "./My Images/a (1).png" && caption.as_deref() == Some("With parens")));
        assert_eq!(doc.blocks[3].text.text, "See ![Inline](<./My Images/a (1).png>) here.");
        assert!(doc.blocks[3].text.runs.iter().all(|r| r.marks.link.is_none()));
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text, src);
        let md = write_file(&doc, "", None);
        assert_eq!(md, "[Local document](./My%20Documents/example.md)\n\n![Image](./My%20Images/example.png)\n\n![With parens](./My%20Images/a%20%281%29.png)\n\nSee ![Inline](<./My Images/a (1).png>) here.\n");
        assert_eq!(write_file(&parse_file(&md, "t", None), "", None), md);
        let root = std::env::temp_dir().join(format!("oh-my-notes-angle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("My Images")).unwrap();
        let img = root.join("My Images/example.png");
        std::fs::write(&img, b"png").unwrap();
        let resolved = parse_file("![Image](<./My Images/example.png>)\n", "t", Some(&root));
        assert!(matches!(&resolved.blocks[0].kind, BlockKind::Image { src, .. } if Path::new(src) == img));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_list_items_sole_image_round_trips() {
        for md in ["- ![湖边](assets/a.jpg)\n- next\n", "1. ![](b.png)\n2. two\n", "- [ ] ![x](d.png)\n    under\n", "- <img src=\"e.png\" width=\"300\">\n"] {
            let d = parse_file(md, "t", None);
            assert!(matches!(d.blocks[0].children.first().map(|b| &b.kind), Some(BlockKind::Image { .. })), "{md}: {:?}", d.blocks[0]);
            assert_eq!(write_file(&d, "", None), md, "{md}");
        }
        let md = "- ![a|300](c.png)\n";
        assert_eq!(write_file_with(&parse_file(md, "t", None), "", &Options { original: Some(md), ..Default::default() }).text, md);
        let sheet = Block::new(BlockKind::Raw { tag: "sheet".into(), xml: "<sheet token=\"s\"/>".into() }, RichText::default());
        let picture = Block::new(BlockKind::Image { src_kind: "path".into(), src: "p.png".into(), width: None, height: None, caption: None, crop: None, share: None }, RichText::default());
        let item = Block::new(BlockKind::Bullet, RichText::default()).with_children(vec![Block::new(BlockKind::Quote, RichText::default()).with_children(vec![sheet]), picture.clone()]);
        let once = write_file(&Document { blocks: vec![item], ..Default::default() }, "", None);
        assert!(once.starts_with("- <img src=\"p.png\"") && once.lines().count() == 1, "{once}");
        assert_eq!(write_file(&parse_file(&once, "t", None), "", None), once);
        let column = Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default()).with_children(vec![picture]);
        let code = Block::new(BlockKind::Code { lang: "Rust".into(), caption: None, wrap: false, show_code: true, raw: false, lines: true }, RichText::plain("x"));
        let item = Block::new(BlockKind::Ordered { seq: None }, RichText::default()).with_children(vec![Block::new(BlockKind::Grid, RichText::default()).with_children(vec![column]), code]);
        let once = write_file(&Document { blocks: vec![item], ..Default::default() }, "", None);
        assert!(once.starts_with("1. <img src=\"p.png\"") && once.contains("\n    ```rust\n"), "{once}");
        assert_eq!(write_file(&parse_file(&once, "t", None), "", None), once);
    }

    #[test]
    fn a_fence_left_open_and_link_definitions_alone_keep_the_file() {
        for md in [
            "[r]: https://e.com/7\n\n[s]: https://e.com/6 \"t\"\n",
            "[r]: https://e.com/7\n\n\n[s]: https://e.com/6",
            "```\n",
            "a\n\n```\n",
            "a\n\n```c\nx\n",
            "```\nx\n\n",
            "a\n\n```\nx",
            "<div>\nh\n</div>\n```c\nx\n\n```\n",
            "a\n\n~~~\nb\n",
        ] {
            let saved = write_file_with(&parse_file(md, "t", None), "", &Options { original: Some(md), ..Default::default() }).text;
            assert_eq!(saved, md, "{md:?}");
        }
    }

    #[test]
    fn a_cells_todos_round_trip() {
        let doc = crate::docxml::parse(
            "<title></title><table><thead><tr><th><p>Task</p></th><th><p>[ ] words</p></th></tr></thead>\
             <tbody><tr><td><checkbox done=\"false\">open</checkbox><checkbox done=\"true\">done</checkbox><p>a note</p><p></p></td><td><checkbox done=\"true\"></checkbox></td></tr></tbody></table>",
        ).unwrap();
        assert!(losses(&doc).is_empty(), "{:?}", losses(&doc));
        let md = write_file(&doc, "", None);
        assert_eq!(md, "| Task | \\[ \\] words |\n| --- | --- |\n| [ ] open<br>[x] done<br>a note<br> | [x] |\n");
        let back = parse_file(&md, "", None);
        let cells = |d: &Document| {
            let BlockKind::Table(t) = &d.blocks[0].kind else { panic!() };
            t.rows.iter().flatten().map(|c| c.blocks.iter().map(|b| (b.kind.clone(), b.text.text.clone())).collect::<Vec<_>>()).collect::<Vec<_>>()
        };
        assert_eq!(cells(&back), cells(&doc));
        assert_eq!(write_file(&back, "", None), md);
        let mut first_empty = doc.clone();
        let BlockKind::Table(t) = &mut first_empty.blocks[0].kind else { panic!() };
        t.rows[1][0].blocks[0].text = RichText::plain("\nnext");
        let md = write_file(&first_empty, "", None);
        assert!(md.contains("| [ ]<br>next<br>[x] done"), "{md}");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert!(losses(&first_empty).contains(&Loss::LineBreaks) && !losses(&first_empty).contains(&Loss::Table));
    }

    #[test]
    fn markdown_edge_cases_round_trip() {
        for md in ["- [ ]\n", "- [x]\n", "- [ ]\n- [x] done\n"] {
            let doc = parse_file(md, "t", None);
            assert!(matches!(doc.blocks[0].kind, BlockKind::Todo { .. }), "{md}: {:?}", doc.blocks);
            let out = write_file(&doc, "", None);
            let reparsed = parse_file(&out, "t", None);
            assert_eq!(
                reparsed.blocks.iter().map(|b| (b.kind.clone(), b.text.text.clone())).collect::<Vec<_>>(),
                doc.blocks.iter().map(|b| (b.kind.clone(), b.text.text.clone())).collect::<Vec<_>>(),
                "{md} -> {out:?}"
            );
        }
        for literal in ["[a]", "\\[a\\]", "- not a bullet", "> not a quote", "# not a heading"] {
            let doc = Document { blocks: vec![Block::text(literal)], ..Default::default() };
            let md = write_file(&doc, "", None);
            let back = parse_file(&md, "t", None);
            assert_eq!(back.blocks.len(), 1, "{literal} -> {md:?}");
            assert_eq!(back.blocks[0].kind, BlockKind::Text, "{literal} -> {md:?}");
            assert_eq!(back.blocks[0].text.text, literal, "{literal} -> {md:?}");
        }
        for src in [
            "<details>\n<summary>Closed</summary>\n\nBody\n</details>\n",
            "<details open>\n<summary>Open</summary>\n\nBody\n</details>\n",
        ] {
            let doc = parse_file(src, "t", None);
            let saved = write_file_with(&doc, "", &Options { original: Some(src), ..Default::default() }).text;
            assert_eq!(saved, src);
        }
    }

    #[test]
    fn parse_file_with_gaps_and_mutation_edges() {
        let md = "line one\nline two\n\npara three\r\n\r\npara four\n";
        let (doc, gaps) = parse_file_with_gaps(md, "t", None);
        let doc2 = parse_file(md, "t", None);
        assert_eq!(doc.blocks.iter().map(|b| &b.text.text).collect::<Vec<_>>(), doc2.blocks.iter().map(|b| &b.text.text).collect::<Vec<_>>());
        assert_eq!(gaps, vec![0, 0, 1, 1]);

        let mut tdoc = parse_file("| A | B |\n| - | - |\n| 1 |  |\n", "t", None);
        let orig_widths = match &tdoc.blocks[0].kind { BlockKind::Table(t) => t.col_widths.clone(), _ => unreachable!() };
        apply_table_widths(&mut tdoc.blocks, &[vec![f32::NAN, 120.]]);
        assert_eq!(match &tdoc.blocks[0].kind { BlockKind::Table(t) => t.col_widths.clone(), _ => unreachable!() }, orig_widths);
        apply_table_widths(&mut tdoc.blocks, &[vec![0., 120.]]);
        assert_eq!(match &tdoc.blocks[0].kind { BlockKind::Table(t) => t.col_widths.clone(), _ => unreachable!() }, orig_widths);
        apply_table_widths(&mut tdoc.blocks, &[vec![-10., 120.]]);
        assert_eq!(match &tdoc.blocks[0].kind { BlockKind::Table(t) => t.col_widths.clone(), _ => unreachable!() }, orig_widths);
        apply_table_widths(&mut tdoc.blocks, &[vec![10., 180.]]);
        assert_eq!(match &tdoc.blocks[0].kind { BlockKind::Table(t) => t.col_widths.clone(), _ => unreachable!() }, vec![Table::MIN_WIDTH, 180.]);

        let mut merged_doc = parse_file("| A | B |\n| - | - |\n| 1 |  |\n", "t", None);
        if let BlockKind::Table(t) = &mut merged_doc.blocks[0].kind {
            t.merge(CellRange::span((1, 0), (1, 1)));
        }
        let (merges, keys) = table_merges(&merged_doc.blocks);
        let mut wrong_key_doc = parse_file("| A | B |\n| - | - |\n| 1 |  |\n", "t", None);
        apply_table_merges(&mut wrong_key_doc.blocks, &merges, &[keys[0] ^ 1]);
        if let BlockKind::Table(t) = &wrong_key_doc.blocks[0].kind {
            assert_eq!(t.rows[1][0].colspan, 1);
        }
        let mut nonempty_doc = parse_file("| A | B |\n| - | - |\n| 1 | keep |\n", "t", None);
        let nonempty_key = match &nonempty_doc.blocks[0].kind { BlockKind::Table(t) => table_key(t), _ => unreachable!() };
        apply_table_merges(&mut nonempty_doc.blocks, &merges, &[nonempty_key]);
        if let BlockKind::Table(t) = &nonempty_doc.blocks[0].kind {
            assert_eq!(t.rows[1][0].colspan, 1);
            assert_eq!(t.rows[1][1].blocks[0].text.text, "keep");
        }
        let mut match_doc = parse_file("| A | B |\n| - | - |\n| 1 |  |\n", "t", None);
        apply_table_merges(&mut match_doc.blocks, &merges, &keys);
        if let BlockKind::Table(t) = &match_doc.blocks[0].kind {
            assert_eq!(t.rows[1][0].colspan, 2);
        }

        assert_eq!(percent_decode("%E4%B8%AD%20x"), "中 x");
        assert_eq!(percent_decode("%FF%FE"), "%FF%FE");
        assert_eq!(percent_decode("abc%2"), "abc%2");
        assert_eq!(percent_decode("abc%"), "abc%");

        let dir = std::env::temp_dir().join(format!("omn-md-m20-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("pic.png");
        std::fs::write(&img, b"x").unwrap();
        assert_eq!(found_source("pic.png?v=1", |s| dir.join(s)), img);
        assert_eq!(found_source("pic.png#light", |s| dir.join(s)), img);
        assert_eq!(found_source("?onlyquery", |s| dir.join(s)), dir.join("?onlyquery"));
        let _ = std::fs::remove_dir_all(&dir);

        let orig = "plain *a* and 1-2\n";
        let mut d = parse_file(orig, "t", None);
        d.blocks[0].text = RichText::plain("*literal* and a_b");
        let saved = write_file_with(&d, "", &Options { original: Some(orig), ..Default::default() }).text;
        assert_eq!(parse_file(&saved, "t", None).blocks[0].text.text, "*literal* and a_b");
        assert!(saved.contains("\\*") && saved.contains("a_b") && !saved.contains("a\\_b"), "{saved}");
    }

    #[test]
    fn annotations_preserve_inline_math_wiki_and_separate_across_unmarked_space() {
        let circle = Annotation::new(AnnotationKind::Circle, Some("blue".into()));
        let highlight = Annotation::new(AnnotationKind::Highlight, None);

        let mut math_rt = RichText::default();
        math_rt.push("See ", Marks::default());
        math_rt.push(
            crate::editor::core::EQUATION,
            Marks {
                inline: Some(crate::docxml::to_inline(InlineKind::Equation("E=mc^2".into()))),
                annotation: Some(circle.clone()),
                ..Default::default()
            },
        );
        math_rt.push(" and ", Marks::default());
        math_rt.push(
            "Notes",
            Marks {
                link: Some("ohmynote-wiki:Target|Notes".into()),
                annotation: Some(highlight.clone()),
                ..Default::default()
            },
        );
        let doc1 = Document { title: RichText::plain("t"), blocks: vec![Block::new(BlockKind::Text, math_rt)], ..Default::default() };
        let md1 = write_file(&doc1, "", None);
        assert!(md1.contains(&format!("{}$E=mc^2$</span>", annotation_span_open(&circle))), "{md1}");
        assert!(md1.contains(&format!("{}[[Target|Notes]]</span>", annotation_span_open(&highlight))), "{md1}");
        let back1 = parse_file(&md1, "t", None);
        let eq_run = back1.blocks[0].text.spans().find(|(_, m)| m.inline.as_ref().and_then(Inline::equation) == Some("E=mc^2")).unwrap().1;
        assert_eq!(eq_run.annotation.as_ref(), Some(&circle));
        let wiki_run = back1.blocks[0].text.spans().find(|(_, m)| m.link.as_deref() == Some("ohmynote-wiki:Target|Notes")).unwrap().1;
        assert_eq!(wiki_run.annotation.as_ref(), Some(&highlight));

        let mut sep_rt = RichText::default();
        sep_rt.push("foo", Marks { bold: true, annotation: Some(circle.clone()), ..Default::default() });
        sep_rt.push(" ", Marks { bold: true, ..Default::default() });
        sep_rt.push("bar", Marks { bold: true, annotation: Some(circle.clone()), ..Default::default() });
        let doc2 = Document { title: RichText::plain("t"), blocks: vec![Block::new(BlockKind::Text, sep_rt)], ..Default::default() };
        let md2 = write_file(&doc2, "", None);
        assert_eq!(md2.matches("data-mark=\"circle\"").count(), 2, "{md2}");
        let back2 = parse_file(&md2, "t", None);
        let ann_parts: Vec<(String, Option<Annotation>)> = back2.blocks[0]
            .text
            .spans()
            .map(|(r, m)| (back2.blocks[0].text.text[r].to_string(), m.annotation.clone()))
            .collect();
        assert_eq!(ann_parts, vec![("foo".into(), Some(circle.clone())), (" ".into(), None), ("bar".into(), Some(circle.clone()))]);

        let mut merged_rt = RichText::default();
        merged_rt.push("foo", Marks { bold: true, annotation: Some(circle.clone()), ..Default::default() });
        merged_rt.push(" ", Marks { annotation: Some(circle.clone()), ..Default::default() });
        merged_rt.push("bar", Marks { bold: true, annotation: Some(circle.clone()), ..Default::default() });
        let doc3 = Document { title: RichText::plain("t"), blocks: vec![Block::new(BlockKind::Text, merged_rt)], ..Default::default() };
        let md3 = write_file(&doc3, "", None);
        assert_eq!(md3.matches("data-mark=\"circle\"").count(), 1, "{md3}");
    }

    #[test]
    fn wiki_document_embeds_resolve_md_xml_and_excalidraw_and_round_trip() {
        let root = crate::vfs::TestDir::new("fdl-doc-embeds");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", "boards", "docs"] {
            crate::vfs::create_dir_all(root.join(d)).unwrap();
        }
        crate::vfs::write(root.join("notes/Plan.md"), "# Plan\n\nBody\n").unwrap();
        crate::vfs::write(root.join("docs/Spec.xml"), "<title>Spec</title>\n<p>Hello</p>\n").unwrap();
        crate::vfs::write(root.join("boards/Arch.excalidraw"), r#"{"type":"excalidraw","elements":[]}"#).unwrap();

        let src = "Intro\n\n![[Plan]]\n\n![[Spec]]\n\n![[Arch]]\n\n![[Arch.excalidraw]]\n\n![[MissingDoc]]\n";
        let mut doc = parse_file(src, "Host", Some(&notes));
        wiki_images(&mut doc.blocks, &notes, Some(&root));
        assert_eq!(doc.blocks.len(), 6);
        let e1 = doc.blocks[1].as_embed().expect("md embed");
        assert!(e1.target.ends_with("Plan.md"), "{}", e1.target);
        assert_eq!(e1.raw_wiki.as_deref(), Some("![[Plan]]"));
        let e2 = doc.blocks[2].as_embed().expect("xml embed");
        assert!(e2.target.ends_with("Spec.xml"), "{}", e2.target);
        assert_eq!(e2.raw_wiki.as_deref(), Some("![[Spec]]"));
        let e3 = doc.blocks[3].as_embed().expect("excalidraw extensionless embed");
        assert!(e3.target.ends_with("Arch.excalidraw"), "{}", e3.target);
        let e4 = doc.blocks[4].as_embed().expect("excalidraw explicit ext embed");
        assert!(e4.target.ends_with("Arch.excalidraw"), "{}", e4.target);
        assert!(doc.blocks[5].as_embed().is_none());
        assert_eq!(doc.blocks[5].text.text, "![[MissingDoc]]");

        let opts = Options { wiki: Some((notes.as_path(), Some(root.path()))), original: Some(src), dir: Some(&notes), ..Default::default() };
        let written = write_file_with(&doc, "", &opts).text;
        assert_eq!(written, src);

        let all = wiki_embeds(&doc.blocks);
        assert!(all.contains(&"Plan".to_string()) && all.contains(&"Spec".to_string()) && all.contains(&"Arch".to_string()));
        assert!(retarget_embeds(&mut doc.blocks, &mut |name| (name == "Plan").then(|| "Roadmap".to_string())));
        assert_eq!(doc.blocks[1].as_embed().unwrap().to_markdown(), "![[Roadmap]]");
        let _ = crate::vfs::remove_dir_all(&root);
    }

    #[test]
    fn image_row_round_trips_through_markdown_flex_html() {
        let items = vec![
            ImageItem { src_kind: "src".into(), src: "imgs/one.png".into(), width: Some(320.), height: None, caption: Some("First".into()), crop: None, share: None, align: Align::Left },
            ImageItem { src_kind: "src".into(), src: "imgs/two.png".into(), width: None, height: None, caption: Some("Second".into()), crop: None, share: None, align: Align::Center },
            ImageItem { src_kind: "src".into(), src: "imgs/three.png".into(), width: None, height: None, caption: None, crop: None, share: None, align: Align::Right },
        ];
        let row = ImageRow::new(items, vec![0.25, 0.5, 0.25]).unwrap();
        let doc = Document { title: RichText::plain("Gallery"), blocks: vec![Block::text("Before"), Block::image_row(row), Block::text("After")], ..Default::default() };
        let md = write_file(&doc, "", None);
        assert!(md.contains("<div class=\"image-row\""), "{md}");
        assert!(md.contains("imgs/one.png") && md.contains("imgs/two.png") && md.contains("imgs/three.png"), "{md}");
        let back = parse_file(&md, "Gallery", None);
        assert_eq!(back.blocks.len(), 3);
        let parsed = back.blocks[1].as_image_row().expect("parsed image row");
        assert_eq!(parsed.items.len(), 3);
        assert!((parsed.ratios[0] - 0.25).abs() < 1e-4);
        assert!((parsed.ratios[1] - 0.5).abs() < 1e-4);
        assert!((parsed.ratios[2] - 0.25).abs() < 1e-4);
        assert_eq!(parsed.items[0].caption.as_deref(), Some("First"));
        assert_eq!(parsed.items[0].width, Some(320.));
        assert_eq!(parsed.items[0].align, Align::Left);
        assert_eq!(parsed.items[2].align, Align::Right);
        assert_eq!(write_file(&back, "", None), md);

        let malformed = parse_file("<div class=\"image-row\" a=\"</div>\n", "Bad", None);
        assert!(malformed.blocks.iter().all(|b| b.as_image_row().is_none()));
        let empty_row = parse_file("<div class=\"image-row\"></div>\n", "Empty", None);
        assert!(empty_row.blocks.iter().all(|b| b.as_image_row().is_none()));
    }

    #[test]
    fn losses_skips_round_trip_on_plain_blocks_and_keeps_exact_results() {
        let mut blocks: Vec<Block> = (0..4000).map(|i| Block::text(&format!("Paragraph {i} with plain text"))).collect();
        let plain_doc = Document { title: RichText::plain("Plain"), blocks: blocks.clone(), ..Default::default() };
        assert!(losses(&plain_doc).is_empty());

        blocks[2000] = Block::text("line1\nline2");
        let rt_doc = Document { title: RichText::plain("RT"), blocks: blocks.clone(), ..Default::default() };
        assert!(losses(&rt_doc).is_empty());

        let mut colored = Block::text("tinted");
        colored.bg = Some(ColorName("yellow".into()));
        blocks[3500] = colored;
        let loss_doc = Document { title: RichText::plain("Loss"), blocks, ..Default::default() };
        assert_eq!(losses(&loss_doc), vec![Loss::Colors]);
    }

    #[test]
    fn write_file_with_windowed_single_edit_on_1k_blocks_matches_exact_output() {
        let orig: String = (0..1000).map(|i| format!("Paragraph {i} body content")).collect::<Vec<_>>().join("\n\n") + "\n";
        let mut doc = parse_file(&orig, "Big", None);
        assert_eq!(doc.blocks.len(), 1000);
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(&orig), ..Default::default() }).text, orig);

        doc.blocks[500].text = RichText::plain("Paragraph 500 EDITED");
        let expected = orig.replace("Paragraph 500 body content", "Paragraph 500 EDITED");
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(&orig), ..Default::default() }).text, expected);

        let crlf_orig = orig.replace('\n', "\r\n");
        let crlf_expected = expected.replace('\n', "\r\n");
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(&crlf_orig), ..Default::default() }).text, crlf_expected);

        let no_nl_orig = orig.strip_suffix('\n').unwrap();
        let no_nl_expected = expected.strip_suffix('\n').unwrap();
        assert_eq!(write_file_with(&doc, "", &Options { original: Some(no_nl_orig), ..Default::default() }).text, no_nl_expected);

        let mut head_doc = parse_file(&orig, "Big", None);
        head_doc.blocks[0].text = RichText::plain("Paragraph 0 EDITED");
        assert_eq!(
            write_file_with(&head_doc, "", &Options { original: Some(&orig), ..Default::default() }).text,
            orig.replace("Paragraph 0 body content", "Paragraph 0 EDITED"),
        );

        let mut tail_doc = parse_file(&orig, "Big", None);
        tail_doc.blocks[999].text = RichText::plain("Paragraph 999 EDITED");
        assert_eq!(
            write_file_with(&tail_doc, "", &Options { original: Some(&orig), ..Default::default() }).text,
            orig.replace("Paragraph 999 body content", "Paragraph 999 EDITED"),
        );
    }
}
