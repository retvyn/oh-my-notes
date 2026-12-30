use crate::model::*;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

pub fn html_to_blocks(html: &str) -> Vec<Block> {
    let Ok(dom) = html5ever::parse_document(RcDom::default(), Default::default()).from_utf8().read_from(&mut html.as_bytes()) else {
        return vec![];
    };
    let _guard = crate::clipper::url::DomGuard(dom.document.clone());
    crate::clipper::url::prune_deep_dom(&dom.document, crate::clipper::url::MAX_DOM_DEPTH);
    let root = find(&dom.document, "body").unwrap_or_else(|| dom.document.clone());
    dom_to_blocks(&root, has_class(&dom.document, "lark-doc"))
}

pub fn html_code_lang(html: &str) -> Option<String> {
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).from_utf8().read_from(&mut html.as_bytes()).ok()?;
    let _guard = crate::clipper::url::DomGuard(dom.document.clone());
    crate::clipper::url::prune_deep_dom(&dom.document, crate::clipper::url::MAX_DOM_DEPTH);
    let root = find(&dom.document, "body").unwrap_or_else(|| dom.document.clone());
    let target = find(&root, "pre").or_else(|| find(&root, "code"))?;
    let raw = code_lang(&target).or_else(|| find(&target, "code").and_then(|c| code_lang(&c)))?;
    let resolved = match crate::lang::exact(&raw)? {
        "Shell" => "Bash",
        other => other,
    };
    (resolved != crate::lang::PLAIN).then(|| resolved.to_string())
}

pub(crate) fn dom_to_blocks(root: &Handle, is_lark: bool) -> Vec<Block> {
    let mut out = vec![];
    let mut all_sizes = Sizes::default();
    sized_text(root, None, &mut all_sizes, false);
    let mut prose_sizes = Sizes::default();
    sized_text(root, None, &mut prose_sizes, true);
    let body = if prose_sizes.chars() > 0 { prose_sizes.most() } else { all_sizes.most() };
    BODY.with(|b| b.set((body, all_sizes.chars())));
    container(root, &Ctx::default(), &mut out);
    join_split_tables(&mut out);
    if !is_lark {
        reparse_markdown(&mut out);
    }
    out
}

pub(crate) fn dom_nodes_to_blocks(nodes: &[Handle], is_lark: bool) -> Vec<Block> {
    let mut out = vec![];
    let mut all_sizes = Sizes::default();
    let mut prose_sizes = Sizes::default();
    for n in nodes {
        sized_text(n, None, &mut all_sizes, false);
        sized_text(n, None, &mut prose_sizes, true);
    }
    let body = if prose_sizes.chars() > 0 { prose_sizes.most() } else { all_sizes.most() };
    BODY.with(|b| b.set((body, all_sizes.chars())));
    let ctx = Ctx::default();
    let mut para = RichText::default();
    for n in nodes {
        node(n, &ctx, &mut out, &mut para);
    }
    flush(&mut para, &ctx, &mut out);
    join_split_tables(&mut out);
    if !is_lark {
        reparse_markdown(&mut out);
    }
    out
}

fn join_split_tables(out: &mut Vec<Block>) {
    let mut i = 0;
    while i + 1 < out.len() {
        let joins = match (&out[i].kind, &out[i + 1].kind) {
            (BlockKind::Table(a), BlockKind::Table(b)) => !a.rows.is_empty() && a.header_rows == a.rows.len() && b.header_rows == 0 && a.rows[0].len() == b.rows.first().map_or(0, Vec::len),
            _ => false,
        };
        if joins {
            let BlockKind::Table(b) = out.remove(i + 1).kind else { unreachable!() };
            if let BlockKind::Table(a) = &mut out[i].kind { a.rows.extend(b.rows); a.repair(); }
        } else { i += 1; }
    }
    out.iter_mut().for_each(|b| join_split_tables(&mut b.children));
}

fn has_class(n: &Handle, class: &str) -> bool {
    has_own_class(n, class) || n.children.borrow().iter().any(|c| has_class(c, class))
}

fn has_own_class(n: &Handle, class: &str) -> bool {
    attr(n, "class").is_some_and(|c| c.split_whitespace().any(|c| c == class))
}

fn callout(n: &Handle, ctx: &Ctx) -> Block {
    let st = style(n);
    let get = |k: &str| st.iter().find(|(p, _)| p == k).and_then(|(_, v)| parse_color(v));
    let near = |c: (u8, u8, u8, f32), names: &mut dyn Iterator<Item = &str>, f: fn(&str) -> Option<crate::palette::Rgba>| {
        names
            .filter_map(|n| Some((n, f(n)?)))
            .min_by_key(|(_, p)| {
                let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
                d(c.0, p.r) + d(c.1, p.g) + d(c.2, p.b)
            })
            .map(|(n, _)| ColorName(n.into()))
    };
    let bg = get("background-color").and_then(|c| near(c, &mut crate::palette::CALLOUT_BG_COLORS.iter().flatten().copied(), crate::palette::callout_bg));
    let border = get("border-color").and_then(|c| near(c, &mut crate::palette::HUES.iter().copied(), crate::palette::callout_border));
    let emoji = n
        .parent
        .take()
        .and_then(|w| {
            let p = w.upgrade();
            n.parent.set(Some(w));
            p
        })
        .and_then(|p| attr(&p, "data-emoji-id"))
        .and_then(|id| crate::emoji::by_id(&id))
        .unwrap_or("💡");
    let mut kids = vec![];
    container(n, ctx, &mut kids);
    if kids.is_empty() {
        kids.push(Block::text(""));
    }
    Block::new(BlockKind::Callout { emoji: emoji.into(), bg, border, text_color: None, md: None }, RichText::default()).with_children(kids)
}

fn reparse_markdown(blocks: &mut [Block]) {
    for b in blocks {
        reparse_markdown(&mut b.children);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                reparse_markdown(&mut cell.blocks);
            }
        }
        if !b.kind.has_text() || matches!(b.kind, BlockKind::Code { .. }) {
            continue;
        }
        let mut out = RichText::default();
        for (r, m) in b.text.spans() {
            if *m == Marks::default() {
                out.append(&md_inline(&b.text.text[r]));
            } else {
                out.append(&b.text.slice(r));
            }
        }
        b.text = out;
    }
}

const SKIP: &[&str] = &[
    "head", "title", "meta", "link", "style", "script", "noscript", "template", "iframe", "object", "embed", "video", "audio",
    "canvas", "svg", "math", "button", "select", "option", "textarea", "input", "map", "area", "source", "track",
];

const BLOCK: &[&str] = &[
    "p", "div", "section", "article", "header", "footer", "main", "aside", "nav", "figure", "figcaption", "center", "address",
    "dl", "dt", "dd", "form", "fieldset", "legend", "details", "summary", "hgroup", "html", "body", "tbody", "thead", "tfoot", "tr",
    "td", "th", "caption",
];

#[derive(Clone, Default)]
struct Ctx {
    marks: Marks,
    align: Option<Align>,
    font: Option<f32>,
    in_table: bool,
}

const DEFAULT_PX: f32 = 16.;

thread_local! {
    static BODY: std::cell::Cell<(f32, usize)> = const { std::cell::Cell::new((DEFAULT_PX, 0)) };
}

#[derive(Default)]
struct Sizes(std::collections::HashMap<u32, (usize, usize)>);

impl Sizes {
    fn add(&mut self, px: Option<f32>, chars: usize) {
        if chars == 0 { return; }
        let entry = self.0.entry((px.unwrap_or(DEFAULT_PX) * 4.).round() as u32).or_default();
        entry.0 += chars;
        if px.is_some() {
            entry.1 += chars;
        }
    }
    fn most_entry(&self) -> Option<(f32, usize, usize)> {
        self.0
            .iter()
            .max_by_key(|(k, (total, _))| (*total, std::cmp::Reverse(**k)))
            .map(|(k, &(total, explicit))| (*k as f32 / 4., total, explicit))
    }
    fn most(&self) -> f32 {
        self.most_entry().map_or(DEFAULT_PX, |(px, _, _)| px)
    }
    fn chars(&self) -> usize { self.0.values().map(|(total, _)| *total).sum() }
}

fn sized_text(n: &Handle, font: Option<f32>, out: &mut Sizes, prose_only: bool) {
    match &n.data {
        NodeData::Text { contents } => out.add(font, contents.borrow().chars().filter(|c| !c.is_whitespace()).count()),
        NodeData::Element { .. } => {
            let t = tag(n).unwrap_or_default();
            let st = style(n);
            if SKIP.contains(&t.as_str()) || hidden(&st) { return; }
            if prose_only && matches!(t.as_str(), "pre" | "code" | "small" | "sup" | "sub" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                return;
            }
            let font = font_size(&st, font).or(font).or_else(|| tag_size(&t));
            for c in n.children.borrow().iter() { sized_text(c, font, out, prose_only); }
        }
        _ => n.children.borrow().iter().for_each(|c| sized_text(c, font, out, prose_only)),
    }
}

fn tag_size(t: &str) -> Option<f32> {
    Some(DEFAULT_PX * match t { "h1" => 2., "h2" => 1.5, "h3" => 1.17, "small" => 0.83, _ => return None })
}

fn heading_for_size(n: &Handle, font: Option<f32>) -> Option<u8> {
    let mut s = Sizes::default();
    sized_text(n, font, &mut s, false);
    if s.chars() == 0 || s.chars() > 120 { return None; }
    let (px, _, explicit) = s.most_entry()?;
    if explicit == 0 { return None; }
    let (body, all) = BODY.with(|b| b.get());
    let r = px / if s.chars() >= all { DEFAULT_PX } else { body };
    if r >= 1.75 { Some(1) } else if r >= 1.4 { Some(2) } else if r >= 1.2 { Some(3) } else { None }
}

fn tag(n: &Handle) -> Option<String> {
    match &n.data {
        NodeData::Element { name, .. } => Some(name.local.to_string().to_ascii_lowercase()),
        _ => None,
    }
}

fn attr(n: &Handle, key: &str) -> Option<String> {
    match &n.data {
        NodeData::Element { attrs, .. } => attrs.borrow().iter().find(|a| &*a.name.local == key).map(|a| a.value.to_string()),
        _ => None,
    }
}

fn find(n: &Handle, name: &str) -> Option<Handle> {
    let mut stack = vec![n.clone()];
    while let Some(cur) = stack.pop() {
        if tag(&cur).as_deref() == Some(name) {
            return Some(cur);
        }
        let kids = cur.children.borrow();
        for c in kids.iter().rev() {
            stack.push(c.clone());
        }
    }
    None
}

fn all_in_code(n: &Handle) -> bool {
    let mut code = false;
    let mut stack: Vec<Handle> = n.children.borrow().iter().rev().cloned().collect();
    while let Some(c) = stack.pop() {
        match &c.data {
            NodeData::Text { contents } => {
                if !contents.borrow().trim().is_empty() {
                    return false;
                }
            }
            NodeData::Element { .. } if tag(&c).as_deref() == Some("code") => {
                code = true;
            }
            NodeData::Element { .. } => {
                let kids = c.children.borrow();
                for ch in kids.iter().rev() {
                    stack.push(ch.clone());
                }
            }
            _ => {}
        }
    }
    code
}

fn editor_code(st: &[(String, String)]) -> bool {
    st.iter().any(|(k, v)| k == "white-space" && v == "pre") && mono(st)
}

fn mono(st: &[(String, String)]) -> bool {
    const FACES: [&str; 12] = ["monospace", "menlo", "consolas", "monaco", "courier", "sf mono", "jetbrains mono", "fira code", "cascadia", "roboto mono", "source code", "ubuntu mono"];
    st.iter().any(|(k, v)| (k == "font-family" || k == "font") && FACES.iter().any(|m| v.contains(m)))
}

fn code_pre(pre: &Handle) -> bool {
    code_lang(pre).is_some()
        || all_in_code(pre)
        || mono(&style(pre))
        || find(pre, "code").is_some_and(|c| code_lang(&c).is_some())
        || has_code_class(pre)
}

fn has_code_class(pre: &Handle) -> bool {
    let check = |n: &Handle| {
        attr(n, "class").is_some_and(|cls| {
            cls.split_whitespace().any(|c| {
                matches!(c, "hljs" | "shiki" | "prism-code" | "prismjs" | "code-block" | "prettyprint")
                    || c.starts_with("brush:")
            })
        })
    };
    if check(pre) {
        return true;
    }
    let parent = pre.parent.take();
    let hit = parent.as_ref().and_then(|w| w.upgrade()).is_some_and(|p| check(&p));
    pre.parent.set(parent);
    hit
}

fn contains_node(root: &Handle, target: &Handle) -> bool {
    if std::rc::Rc::ptr_eq(root, target) {
        return true;
    }
    root.children.borrow().iter().any(|c| contains_node(c, target))
}

fn is_code_gutter(n: &Handle) -> bool {
    let class = attr(n, "class").unwrap_or_default().to_ascii_lowercase();
    class.split_whitespace().any(|c| {
        c.contains("gutter")
            || c.contains("lineno")
            || c.contains("line-num")
            || c.contains("line_num")
            || c.contains("linenum")
            || c.contains("hljs-ln")
            || c == "ln"
    }) || attr(n, "data-line-number").is_some()
}

fn is_code_chrome_phrase(s: &str) -> bool {
    let t = s.trim().trim_matches(|c: char| matches!(c, '|' | '·' | '•' | '/' | '-' | ':' | '：' | '｜'));
    if t.is_empty() {
        return true;
    }
    matches!(
        t.to_ascii_lowercase().as_str(),
        "copy" | "copied" | "copied!" | "copy code" | "copy snippet" | "copy raw"
            | "raw" | "plain" | "plain text" | "plaintext" | "text" | "code" | "code block"
            | "wrap" | "unwrap" | "word wrap" | "line wrap" | "toggle wrap"
            | "collapse" | "expand" | "fold" | "unfold"
            | "run" | "execute" | "download" | "preview" | "source" | "diagram"
            | "terminal" | "shell" | "console" | "output" | "edit" | "share"
            | "zoom" | "fullscreen" | "line numbers"
            | "复制" | "已复制" | "复制代码" | "拷贝" | "拷贝代码"
            | "代码" | "代码块" | "纯文本"
            | "自动换行" | "取消换行" | "换行"
            | "折叠" | "展开" | "收起"
            | "运行" | "执行" | "下载" | "预览" | "源码"
            | "显示图表" | "隐藏图表" | "行号" | "显示行号" | "隐藏行号" | "全屏"
    )
}

fn code_box(n: &Handle) -> Option<(Handle, Option<String>)> {
    let pre = find(n, "pre")?;
    let pre_is_code = code_pre(&pre);
    let pre_lang = code_lang(&pre)
        .or_else(|| find(&pre, "code").and_then(|c| code_lang(&c)))
        .map(|l| crate::lang::resolve(&l));

    struct Outside {
        rejected: bool,
        has_chrome_ui: bool,
        has_inner_box_chrome: bool,
        has_outer_text_beside_inner: bool,
        segments: Vec<(String, bool)>,
        button_words: Vec<String>,
    }

    fn has_direct_non_gutter_chrome(n: &Handle, pre: &Handle, in_gutter: bool) -> bool {
        for c in n.children.borrow().iter() {
            if std::rc::Rc::ptr_eq(c, pre) {
                continue;
            }
            match &c.data {
                NodeData::Text { contents } if !in_gutter => {
                    let t = contents.borrow();
                    let t = t.trim();
                    if !t.is_empty() && !t.split_whitespace().all(|w| w.chars().all(|ch| ch.is_ascii_digit())) {
                        return true;
                    }
                }
                NodeData::Element { .. } => {
                    let t = tag(c).unwrap_or_default();
                    let st = style(c);
                    if hidden(&st) || (SKIP.contains(&t.as_str()) && t != "button") {
                        continue;
                    }
                    if t == "button" || attr(c, "role").is_some_and(|r| r.eq_ignore_ascii_case("button")) {
                        return true;
                    }
                    if has_direct_non_gutter_chrome(c, pre, in_gutter || is_code_gutter(c)) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn walk(n: &Handle, root: &Handle, pre: &Handle, in_button: bool, in_gutter: bool, in_inner: bool, out: &mut Outside) {
        for c in n.children.borrow().iter() {
            if out.rejected || std::rc::Rc::ptr_eq(c, pre) {
                continue;
            }
            match &c.data {
                NodeData::Text { contents } => {
                    let s = contents.borrow();
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if !in_inner {
                        out.has_outer_text_beside_inner = true;
                    }
                    if in_button {
                        out.button_words.push(trimmed.to_string());
                    } else {
                        out.segments.push((trimmed.to_string(), in_gutter));
                    }
                }
                NodeData::Element { .. } => {
                    let t = tag(c).unwrap_or_default();
                    let st = style(c);
                    if hidden(&st) {
                        continue;
                    }
                    let is_btn = t == "button" || attr(c, "role").is_some_and(|r| r.eq_ignore_ascii_case("button"));
                    if is_btn {
                        out.has_chrome_ui = true;
                        walk(c, root, pre, true, in_gutter, in_inner, out);
                        continue;
                    }
                    if SKIP.contains(&t.as_str()) {
                        continue;
                    }
                    if !in_button
                        && matches!(
                            t.as_str(),
                            "p" | "pre" | "table" | "ul" | "ol" | "li" | "img" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                                | "blockquote" | "hr" | "article" | "main" | "form" | "a" | "b" | "strong" | "i" | "em"
                                | "u" | "s" | "del" | "ins" | "mark" | "code" | "kbd" | "q" | "sub" | "sup"
                        )
                    {
                        out.rejected = true;
                        return;
                    }
                    let is_inner_box = !in_inner
                        && !std::rc::Rc::ptr_eq(c, root)
                        && matches!(t.as_str(), "div" | "section" | "figure")
                        && contains_node(c, pre)
                        && has_direct_non_gutter_chrome(c, pre, is_code_gutter(c));
                    if is_inner_box {
                        out.has_inner_box_chrome = true;
                    }
                    walk(c, root, pre, in_button, in_gutter || is_code_gutter(c), in_inner || is_inner_box, out);
                }
                _ => {}
            }
        }
    }

    let mut out = Outside {
        rejected: false,
        has_chrome_ui: false,
        has_inner_box_chrome: false,
        has_outer_text_beside_inner: false,
        segments: vec![],
        button_words: vec![],
    };
    walk(n, n, &pre, false, is_code_gutter(n), false, &mut out);
    if out.rejected || (out.has_inner_box_chrome && out.has_outer_text_beside_inner) {
        return None;
    }

    let mut lang: Option<String> = None;
    let mut single_char_langs: Vec<(String, &'static str)> = vec![];
    let mut nums: Vec<u32> = vec![];
    let mut num_in_gutter = false;

    let accept_lang = |raw: &str, resolved: &'static str, lang: &mut Option<String>, single_char_langs: &mut Vec<(String, &'static str)>| -> bool {
        if let Some(pl) = pre_lang && crate::lang::resolve(resolved) != pl {
            return false;
        }
        if let Some(prev) = lang.as_deref() && crate::lang::resolve(prev) != crate::lang::resolve(resolved) {
            return false;
        }
        if raw.chars().count() == 1 {
            single_char_langs.push((raw.to_string(), resolved));
        }
        *lang = Some(resolved.to_string());
        true
    };

    for (seg, in_gutter) in &out.segments {
        if is_code_chrome_phrase(seg) {
            out.has_chrome_ui = true;
            continue;
        }
        let tokens: Vec<&str> = seg.split(|c: char| c.is_whitespace() || matches!(c, '|' | '·' | '•' | '｜')).filter(|s| !s.is_empty()).collect();
        if !tokens.is_empty() && tokens.iter().all(|t| t.chars().all(|c| c.is_ascii_digit())) {
            for t in tokens {
                let Ok(v) = t.parse::<u32>() else { return None };
                nums.push(v);
            }
            num_in_gutter |= *in_gutter;
            continue;
        }
        if let Some(l) = crate::lang::exact(seg) {
            if !accept_lang(seg, l, &mut lang, &mut single_char_langs) {
                return None;
            }
            continue;
        }
        if tokens.is_empty() {
            continue;
        }
        let mut i = 0;
        while i < tokens.len() {
            if i + 1 < tokens.len() {
                let pair = format!("{} {}", tokens[i], tokens[i + 1]);
                if is_code_chrome_phrase(&pair) {
                    out.has_chrome_ui = true;
                    i += 2;
                    continue;
                }
                if let Some(l) = crate::lang::exact(&pair) {
                    if !accept_lang(&pair, l, &mut lang, &mut single_char_langs) {
                        return None;
                    }
                    i += 2;
                    continue;
                }
            }
            let tok = tokens[i];
            if is_code_chrome_phrase(tok) {
                out.has_chrome_ui = true;
            } else {
                let l = crate::lang::exact(tok)?;
                if !accept_lang(tok, l, &mut lang, &mut single_char_langs) {
                    return None;
                }
            }
            i += 1;
        }
    }

    if !nums.is_empty() {
        let sequential = nums.len() >= 2 && nums[0] == 1 && nums.windows(2).all(|w| w[1] == w[0] + 1);
        if !num_in_gutter && !sequential {
            return None;
        }
    }
    for (raw, resolved) in &single_char_langs {
        let canonical_upper = matches!(raw.as_str(), "C" | "R" | "D");
        let matches_pre = pre_lang.is_some_and(|pl| pl == crate::lang::resolve(resolved));
        if !canonical_upper && !matches_pre && !out.has_chrome_ui {
            return None;
        }
    }
    if lang.is_none() {
        lang = out
            .button_words
            .iter()
            .flat_map(|s| s.split_whitespace())
            .find_map(crate::lang::exact)
            .map(str::to_string);
    }
    if !pre_is_code && !out.has_chrome_ui {
        return None;
    }
    Some((pre, lang))
}

fn style(n: &Handle) -> Vec<(String, String)> {
    attr(n, "style")
        .unwrap_or_default()
        .split(';')
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()))
        })
        .collect()
}

fn font_size(st: &[(String, String)], parent: Option<f32>) -> Option<f32> {
    let v = st.iter().find(|(k, _)| k == "font-size")?.1.trim_end_matches("!important").trim();
    let num = |s: &str| s.trim().parse::<f32>().ok().filter(|n| n.is_finite() && *n > 0.);
    let around = parent.unwrap_or(DEFAULT_PX);
    let px = if let Some(n) = v.strip_suffix("px") { num(n)? }
        else if let Some(n) = v.strip_suffix("pt") { num(n)? * 4. / 3. }
        else if let Some(n) = v.strip_suffix("rem") { num(n)? * DEFAULT_PX }
        else if let Some(n) = v.strip_suffix("em") { num(n)? * around }
        else if let Some(n) = v.strip_suffix('%') { num(n)? / 100. * around }
        else {
            DEFAULT_PX * match v {
                "xx-small" => 0.6, "x-small" => 0.75, "small" => 0.89, "medium" => 1., "large" => 1.2,
                "x-large" => 1.5, "xx-large" => 2., "xxx-large" => 3., "smaller" => around / DEFAULT_PX * 0.83, "larger" => around / DEFAULT_PX * 1.2,
                _ => return None,
            }
        };
    Some(px.clamp(1., 400.))
}

fn hidden(st: &[(String, String)]) -> bool {
    st.iter().any(|(k, v)| (k == "display" && v.starts_with("none")) || (k == "visibility" && v == "hidden") || (k == "mso-list" && v == "ignore"))
}

fn word_list_level(st: &[(String, String)]) -> Option<usize> {
    let v = &st.iter().find(|(k, _)| k == "mso-list")?.1;
    v.split_whitespace().find_map(|w| w.strip_prefix("level")?.parse().ok()).filter(|&l| l >= 1)
}

fn word_marker(n: &Handle) -> Option<String> {
    if style(n).iter().any(|(k, v)| k == "mso-list" && v == "ignore") {
        let mut s = String::new();
        raw_text(n, &mut s);
        return Some(s.trim().to_string());
    }
    n.children.borrow().iter().find_map(word_marker)
}

fn align_of(n: &Handle, st: &[(String, String)]) -> Option<Align> {
    let v = st.iter().find(|(k, _)| k == "text-align").map(|(_, v)| v.clone()).or_else(|| attr(n, "align"))?;
    match v.trim().to_ascii_lowercase().as_str() {
        "center" | "-webkit-center" => Some(Align::Center),
        "right" | "end" | "-webkit-right" => Some(Align::Right),
        "left" | "start" | "justify" => Some(Align::Left),
        _ => None,
    }
}

fn inline_ctx(n: &Handle, t: &str, st: &[(String, String)], ctx: &Ctx) -> Ctx {
    let mut c = ctx.clone();
    c.font = font_size(st, ctx.font).or(ctx.font);
    let m = &mut c.marks;
    let mut mark_kind = None;
    match t {
        "b" | "strong" => m.bold = true,
        "i" | "em" | "cite" | "dfn" | "var" => m.italic = true,
        "u" | "ins" => m.underline = true,
        "s" | "strike" | "del" => m.strike = true,
        "code" | "kbd" | "samp" | "tt" => m.code = true,
        "span" => {
            if mono(st) { m.code = true; }
            if let Some(mark) = attr(n, "data-mark") {
                let mut tag = format!("<span data-mark=\"{}\"", mark.replace('"', "&quot;"));
                if let Some(col) = attr(n, "data-mark-color") {
                    tag.push_str(&format!(" data-mark-color=\"{}\"", col.replace('"', "&quot;")));
                }
                tag.push('>');
                if let Some(ann) = crate::markdown::parse_annotation_span_tag(&tag) {
                    mark_kind = Some(ann.kind);
                    m.annotation = Some(ann);
                }
            }
        }
        "a" => {
            if let Some(h) = attr(n, "href").map(|h| h.trim().to_string()).filter(|h| link_ok(h)) {
                m.link = Some(h);
            }
        }
        _ => {}
    }
    for (k, v) in st {
        match k.as_str() {
            "font-weight" => {
                m.bold = match v.as_str() {
                    "bold" | "bolder" => true,
                    "normal" | "lighter" => false,
                    n => n.parse::<u32>().map_or(m.bold, |w| w >= 600),
                }
            }
            "font-style" => m.italic = v.starts_with("italic") || v.starts_with("oblique"),
            "text-decoration" | "text-decoration-line" if mark_kind.is_none() => {
                m.underline |= v.contains("underline");
                m.strike |= v.contains("line-through");
            }
            "color" => {
                if let Some(n) = parse_color(v).and_then(|c| palette_text(c).or_else(|| custom_text(c))) {
                    m.text_color = n;
                }
            }
            "background-color" | "background" if mark_kind != Some(AnnotationKind::Highlight) => {
                if let Some(n) = parse_color(v).and_then(|c| palette_bg(c).or_else(|| custom_bg(c))) {
                    m.bg_color = n;
                }
            }
            _ => {}
        }
    }
    if m.code {
        m.bg_color = None;
    }
    c
}

fn parse_color(v: &str) -> Option<(u8, u8, u8, f32)> {
    let v = v.trim().trim_end_matches("!important").trim();
    if let Some(h) = v.strip_prefix('#') {
        let x = |s: &str| u8::from_str_radix(s, 16).ok();
        return match h.len() {
            3 => {
                let d: Vec<u8> = h.chars().map(|c| x(&c.to_string()).map(|n| n * 17)).collect::<Option<_>>()?;
                Some((d[0], d[1], d[2], 1.))
            }
            6 => Some((x(&h[0..2])?, x(&h[2..4])?, x(&h[4..6])?, 1.)),
            _ => None,
        };
    }
    let inner = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb("))?.strip_suffix(')')?;
    let parts: Vec<&str> = inner.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
    let n = |i: usize| parts.get(i)?.trim().parse::<f32>().ok();
    Some((n(0)? as u8, n(1)? as u8, n(2)? as u8, parts.get(3).map_or(Some(1.), |_| n(3))?))
}

fn same(a: (u8, u8, u8, f32), b: (u8, u8, u8, f32)) -> bool {
    a.0 == b.0 && a.1 == b.1 && a.2 == b.2 && (a.3 - b.3).abs() < 0.02
}

fn palette_text(c: (u8, u8, u8, f32)) -> Option<Option<ColorName>> {
    crate::palette::FONT_COLORS
        .iter()
        .find(|(_, v)| same(c, ((v >> 16) as u8, (v >> 8) as u8, *v as u8, 1.)))
        .map(|(n, _)| n.map(|n| ColorName(n.into())))
}

fn sat_light(c: (u8, u8, u8, f32)) -> ((u8, u8, u8), f32, f32) {
    let over = |x: u8| (x as f32 * c.3 + 255. * (1. - c.3)).round() as u8;
    let (r, g, b) = (over(c.0), over(c.1), over(c.2));
    let (mx, mn) = (r.max(g).max(b) as f32 / 255., r.min(g).min(b) as f32 / 255.);
    let l = (mx + mn) / 2.;
    let s = if mx == mn { 0. } else { (mx - mn) / (1. - (2. * l - 1.).abs()) };
    ((r, g, b), s, l)
}

fn custom_text(c: (u8, u8, u8, f32)) -> Option<Option<ColorName>> {
    let ((r, g, b), s, l) = sat_light(c);
    (c.3 >= 0.5 && s >= 0.25 && l <= 0.8).then(|| Some(ColorName(crate::palette::custom_name(r, g, b))))
}

fn custom_bg(c: (u8, u8, u8, f32)) -> Option<Option<ColorName>> {
    let ((r, g, b), s, l) = sat_light(c);
    (s >= 0.3 && (0.3..0.97).contains(&l)).then(|| Some(ColorName(crate::palette::custom_name(r, g, b))))
}

fn palette_bg(c: (u8, u8, u8, f32)) -> Option<Option<ColorName>> {
    if c.3 == 0. {
        return Some(None);
    }
    crate::palette::BG_COLORS
        .iter()
        .flatten()
        .find(|n| crate::palette::bg_color(n).is_some_and(|p| same(c, (p.r, p.g, p.b, p.a))))
        .map(|n| Some(ColorName(n.to_string())))
}

pub fn link_ok(h: &str) -> bool {
    let l = h.to_ascii_lowercase();
    ["http://", "https://", "mailto:", "ftp://"].iter().any(|p| l.starts_with(p))
}

pub const REFUSED_SCHEMES: [&str; 18] = ["javascript", "vbscript", "livescript", "data", "blob", "about", "jar", "view-source", "chrome", "chrome-extension",
    "ms-msdt", "search-ms", "search", "ms-officecmd", "ms-cxh", "ms-cxh-full", "shell", "res"];

pub fn scheme_of(s: &str) -> Option<&str> {
    let (scheme, _) = s.split_once(':')?;
    let mut c = scheme.chars();
    (c.next().is_some_and(|c| c.is_ascii_alphabetic()) && c.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))).then_some(scheme)
}

pub fn windows_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

pub fn path_link(s: &str) -> bool {
    let s = s.trim();
    !s.chars().any(char::is_control) && (s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("file://")) && s.len() > 7
        || s == "~" || s.starts_with("~/") || s.starts_with('/') && !s.starts_with("//") || windows_drive(s) || s.starts_with("\\\\"))
}

pub fn app_link(s: &str) -> Option<String> {
    let s = s.trim();
    let scheme = scheme_of(s)?;
    let rest = &s[scheme.len() + 1..];
    let lower = scheme.to_ascii_lowercase();
    if scheme.len() < 2 || scheme.contains('.') || ["localhost", "file", "http", "https", "mailto"].contains(&lower.as_str()) { return None }
    if rest.split('/').next().is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) { return None }
    (!rest.is_empty() && !rest.chars().any(|c| c.is_control() || c.is_whitespace())).then_some(lower)
}

pub fn outside_link(s: &str) -> bool {
    path_link(s) || app_link(s).is_some_and(|scheme| !REFUSED_SCHEMES.contains(&scheme.as_str()))
}

pub fn relative_link(s: &str) -> bool {
    !s.is_empty() && !s.contains([':', '\\']) && !s.starts_with('/') && !s.chars().any(char::is_control)
        && (s.starts_with(['.', '#']) || s.contains('/') || s.split('#').next().and_then(|p| std::path::Path::new(p).extension()).is_some())
}

enum WalkStep {
    Node(Handle, Ctx),
    CloseSupSub(Marks),
    Flush(Ctx),
    FinishHeading { level: u8, align: Option<Align>, prev_out: Vec<Block> },
    FinishQuote { prev_out: Vec<Block> },
    FinishBlock {
        node: Handle,
        tag: String,
        before: usize,
        parent_font: Option<f32>,
        bctx: Ctx,
    },
}

fn container(n: &Handle, ctx: &Ctx, out: &mut Vec<Block>) {
    let mut para = RichText::default();
    let kids: Vec<Handle> = n.children.borrow().clone();
    walk_nodes(kids, ctx, out, &mut para);
    flush(&mut para, ctx, out);
}

fn node(n: &Handle, ctx: &Ctx, out: &mut Vec<Block>, para: &mut RichText) {
    walk_nodes(vec![n.clone()], ctx, out, para);
}

fn walk_nodes(initial: Vec<Handle>, init_ctx: &Ctx, out: &mut Vec<Block>, para: &mut RichText) {
    let mut stack: Vec<WalkStep> = Vec::with_capacity(initial.len());
    for h in initial.into_iter().rev() {
        stack.push(WalkStep::Node(h, init_ctx.clone()));
    }
    while let Some(step) = stack.pop() {
        match step {
            WalkStep::CloseSupSub(marks) => {
                para.push(")", marks);
            }
            WalkStep::Flush(ctx) => {
                flush(para, &ctx, out);
            }
            WalkStep::FinishHeading { level, align, prev_out } => {
                let kids = std::mem::replace(out, prev_out);
                let mut headed = false;
                for mut k in kids {
                    if !headed && matches!(k.kind, BlockKind::Text | BlockKind::Heading { .. }) {
                        if k.text.is_empty() && k.children.is_empty() {
                            continue;
                        }
                        k.kind = BlockKind::Heading { level, seq_auto: false };
                        if k.align == Align::Left {
                            k.align = align.unwrap_or_default();
                        }
                        out.push(k);
                        headed = true;
                        continue;
                    }
                    out.push(k);
                }
            }
            WalkStep::FinishQuote { prev_out } => {
                let kids = std::mem::replace(out, prev_out);
                if !kids.is_empty() {
                    out.push(Block::new(BlockKind::Quote, RichText::default()).with_children(kids));
                }
            }
            WalkStep::FinishBlock { node: n, tag: t, before, parent_font, bctx } => {
                if !bctx.in_table && out.len() == before + 1 && let Some(level) = heading_for_size(&n, parent_font) {
                    for b in &mut out[before..] {
                        if matches!(b.kind, BlockKind::Text) && b.children.is_empty() {
                            b.kind = BlockKind::Heading { level, seq_auto: false };
                        }
                    }
                }
                let stray = n.children.borrow().is_empty() && prev_element(&n).is_some_and(|p| tag(&p).as_deref() == Some("div") && { let mut txt = String::new(); raw_text(&p, &mut txt); txt.trim().is_empty() } && find(&p, "img").is_none());
                if out.len() == before && t == "p" && !stray {
                    let mut b = Block::text("");
                    b.align = bctx.align.unwrap_or_default();
                    out.push(b);
                }
            }
            WalkStep::Node(n, ctx) => match &n.data {
                NodeData::Text { contents } => push_text(para, &contents.borrow(), &ctx.marks),
                NodeData::Element { .. } => {
                    let t = tag(&n).unwrap_or_default();
                    let st = style(&n);
                    if let Some((src, display)) = tex(&n, &t) {
                        let mut eq = RichText::default();
                        eq.push(crate::editor::core::EQUATION, Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(src))), ..ctx.marks.clone() });
                        if display {
                            flush(para, &ctx, out);
                            let mut b = Block::new(BlockKind::Text, eq);
                            b.align = Align::Center;
                            out.push(b);
                        } else {
                            para.append(&eq);
                        }
                        continue;
                    }
                    if SKIP.contains(&t.as_str()) || hidden(&st) {
                        continue;
                    }
                    let mut bctx = ctx.clone();
                    if let Some(a) = align_of(&n, &st) {
                        bctx.align = Some(a);
                    }
                    bctx.font = font_size(&st, ctx.font).or(ctx.font);
                    match t.as_str() {
                        "br" => {
                            trim_end_spaces(para);
                            para.push("\n", ctx.marks.clone());
                        }
                        "sup" | "sub" if { let mut txt = String::new(); raw_text(&n, &mut txt); txt.trim().is_empty() } => {}
                        "sup" | "sub" => {
                            let c = inline_ctx(&n, &t, &st, &ctx);
                            para.push("(", c.marks.clone());
                            stack.push(WalkStep::CloseSupSub(c.marks.clone()));
                            let kids = n.children.borrow();
                            for ch in kids.iter().rev() {
                                stack.push(WalkStep::Node(ch.clone(), c.clone()));
                            }
                        }
                        "img" => {
                            flush(para, &ctx, out);
                            out.extend(image(&n));
                        }
                        "hr" => {
                            flush(para, &ctx, out);
                            out.push(Block::new(BlockKind::Divider, RichText::default()));
                        }
                        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                            flush(para, &ctx, out);
                            let level = t[1..].parse().unwrap_or(1);
                            let inner_ctx = Ctx { font: None, ..bctx.clone() };
                            let prev_out = std::mem::take(out);
                            stack.push(WalkStep::FinishHeading { level, align: bctx.align, prev_out });
                            stack.push(WalkStep::Flush(inner_ctx.clone()));
                            let kids = n.children.borrow();
                            for ch in kids.iter().rev() {
                                stack.push(WalkStep::Node(ch.clone(), inner_ctx.clone()));
                            }
                        }
                        "ul" | "ol" | "menu" => {
                            flush(para, &ctx, out);
                            list(&n, &bctx, out, t == "ol");
                        }
                        "li" => {
                            flush(para, &ctx, out);
                            out.push(item(&n, &bctx, false, None));
                        }
                        "blockquote" => {
                            flush(para, &ctx, out);
                            let prev_out = std::mem::take(out);
                            stack.push(WalkStep::FinishQuote { prev_out });
                            stack.push(WalkStep::Flush(bctx.clone()));
                            let kids = n.children.borrow();
                            for ch in kids.iter().rev() {
                                stack.push(WalkStep::Node(ch.clone(), bctx.clone()));
                            }
                        }
                        "pre" if code_pre(&n) => {
                            flush(para, &ctx, out);
                            out.push(code(&n, None));
                        }
                        "pre" => {
                            flush(para, &ctx, out);
                            let mut text = String::new();
                            raw_text(&n, &mut text);
                            for line in text.replace("\r\n", "\n").trim_end_matches('\n').split('\n') {
                                let mut b = Block::new(BlockKind::Text, RichText::default());
                                b.text.push(&line.replace('\t', " "), ctx.marks.clone());
                                b.align = bctx.align.unwrap_or_default();
                                out.push(b);
                            }
                        }
                        "div" if editor_code(&st) => {
                            flush(para, &ctx, out);
                            out.push(code(&n, None));
                        }
                        "figure" if let Some(b) = figure(&n) => {
                            flush(para, &ctx, out);
                            out.push(b);
                        }
                        "div" | "section" | "figure" if let Some((pre, lang)) = code_box(&n) => {
                            flush(para, &ctx, out);
                            out.push(code(&pre, lang));
                        }
                        "table" => {
                            flush(para, &ctx, out);
                            out.extend(table(&n, &bctx));
                        }
                        _ if t == "p" && word_list_level(&st).is_some() => {
                            flush(para, &ctx, out);
                            let ordered = word_marker(&n).is_some_and(|m| m.ends_with(['.', ')', '、', '）']));
                            let b = item(&n, &bctx, ordered, None);
                            let (mut depth, mut list) = (0, &*out);
                            while depth + 1 < word_list_level(&st).unwrap_or(1)
                                && let Some(l) = list.last().filter(|l| matches!(l.kind, BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. }))
                            {
                                (depth, list) = (depth + 1, &l.children);
                            }
                            let mut list = &mut *out;
                            for _ in 0..depth {
                                list = &mut list.last_mut().unwrap().children;
                            }
                            list.push(b);
                        }
                        _ if has_own_class(&n, "markdown-alert") && let Some(b) = html_alert(&n, &bctx) => {
                            flush(para, &ctx, out);
                            out.push(b);
                        }
                        _ if has_own_class(&n, "callout-block") => {
                            flush(para, &ctx, out);
                            out.push(callout(&n, &bctx));
                        }
                        _ if BLOCK.contains(&t.as_str()) && !st.iter().any(|(k, v)| k == "display" && v.starts_with("inline")) => {
                            flush(para, &ctx, out);
                            let before = out.len();
                            if matches!(t.as_str(), "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" | "caption") {
                                bctx.in_table = true;
                            }
                            let parent_font = ctx.font;
                            stack.push(WalkStep::FinishBlock {
                                node: n.clone(),
                                tag: t,
                                before,
                                parent_font,
                                bctx: bctx.clone(),
                            });
                            stack.push(WalkStep::Flush(bctx.clone()));
                            let kids = n.children.borrow();
                            for ch in kids.iter().rev() {
                                stack.push(WalkStep::Node(ch.clone(), bctx.clone()));
                            }
                        }
                        _ => {
                            let c = inline_ctx(&n, &t, &st, &ctx);
                            let kids = n.children.borrow();
                            for ch in kids.iter().rev() {
                                stack.push(WalkStep::Node(ch.clone(), c.clone()));
                            }
                        }
                    }
                }
                _ => {
                    let kids = n.children.borrow();
                    for ch in kids.iter().rev() {
                        stack.push(WalkStep::Node(ch.clone(), ctx.clone()));
                    }
                }
            },
        }
    }
}

fn tex(n: &Handle, t: &str) -> Option<(String, bool)> {
    let class = attr(n, "class").unwrap_or_default();
    let classes = || class.split_whitespace();
    let block_class = || classes().any(|c| matches!(c, "katex-display" | "math-display" | "math-block" | "MathJax_Display" | "math-display-block"));
    let src = if let Some(v) = ["data-math", "data-latex", "data-tex", "data-formula"].iter().find_map(|k| attr(n, k)) {
        v
    } else if t == "script" {
        let ty = attr(n, "type")?;
        if !ty.starts_with("math/tex") { return None }
        let mut s = String::new();
        for c in n.children.borrow().iter() { raw_text(c, &mut s); }
        return Some((markdown_equation_source(s.trim()), ty.contains("mode=display"))).filter(|(s, _)| !s.is_empty());
    } else if t == "math" || t == "mjx-container" || classes().any(|c| matches!(c, "katex" | "katex-display" | "MathJax" | "MathJax_SVG" | "MathJax_CHTML")) {
        fn annotation(n: &Handle) -> Option<String> {
            if tag(n).as_deref() == Some("annotation") && attr(n, "encoding").is_some_and(|e| e.to_ascii_lowercase().contains("tex")) {
                let mut s = String::new();
                raw_text(n, &mut s);
                return Some(s);
            }
            n.children.borrow().iter().find_map(annotation)
        }
        match annotation(n) {
            Some(a) => a,
            None => {
                let m = if t == "math" { Some(n.clone()) } else { find(n, "math") };
                mathml_tex(&m?)?
            }
        }
    } else {
        return None;
    };
    let src = src.trim().to_string();
    if src.is_empty() { return None }
    let display = block_class()
        || attr(n, "display").is_some_and(|d| d == "block" || d == "true")
        || find_class(n, "katex-display")
        || matches!(t, "div" | "p");
    Some((markdown_equation_source(&src), display))
}

fn mathml_tex(n: &Handle) -> Option<String> {
    fn text(n: &Handle) -> String {
        let mut s = String::new();
        raw_text(n, &mut s);
        s.trim().to_string()
    }
    fn sym(c: char) -> Option<&'static str> {
        Some(match c {
            'α' => "\\alpha", 'β' => "\\beta", 'γ' => "\\gamma", 'δ' => "\\delta", 'ε' | 'ϵ' => "\\epsilon", 'ζ' => "\\zeta", 'η' => "\\eta",
            'θ' => "\\theta", 'ι' => "\\iota", 'κ' => "\\kappa", 'λ' => "\\lambda", 'μ' => "\\mu", 'ν' => "\\nu", 'ξ' => "\\xi", 'π' => "\\pi",
            'ρ' => "\\rho", 'σ' => "\\sigma", 'τ' => "\\tau", 'υ' => "\\upsilon", 'φ' | 'ϕ' => "\\phi", 'χ' => "\\chi", 'ψ' => "\\psi", 'ω' => "\\omega",
            'Γ' => "\\Gamma", 'Δ' => "\\Delta", 'Θ' => "\\Theta", 'Λ' => "\\Lambda", 'Ξ' => "\\Xi", 'Π' => "\\Pi", 'Σ' => "\\Sigma", 'Φ' => "\\Phi",
            'Ψ' => "\\Psi", 'Ω' => "\\Omega", '≤' => "\\le", '≥' => "\\ge", '≠' => "\\neq", '≈' => "\\approx", '≡' => "\\equiv", '×' => "\\times",
            '÷' => "\\div", '·' | '⋅' => "\\cdot", '±' => "\\pm", '∓' => "\\mp", '→' => "\\to", '←' => "\\leftarrow", '⇒' => "\\Rightarrow",
            '⇔' => "\\Leftrightarrow", '∞' => "\\infty", '∑' => "\\sum", '∏' => "\\prod", '∫' => "\\int", '∮' => "\\oint", '∂' => "\\partial",
            '∇' => "\\nabla", '√' => "\\surd", '∈' => "\\in", '∉' => "\\notin", '⊂' => "\\subset", '⊆' => "\\subseteq", '∪' => "\\cup",
            '∩' => "\\cap", '∅' => "\\emptyset", '∀' => "\\forall", '∃' => "\\exists", '¬' => "\\neg", '∧' => "\\wedge", '∨' => "\\vee",
            '⌊' => "\\lfloor", '⌋' => "\\rfloor", '⌈' => "\\lceil", '⌉' => "\\rceil", '⟨' => "\\langle", '⟩' => "\\rangle", '…' => "\\ldots",
            '⋯' => "\\cdots", '∘' => "\\circ", '∝' => "\\propto", '∼' => "\\sim", '′' => "'", '{' => "\\{", '}' => "\\}", '%' => "\\%",
            '#' => "\\#", '&' => "\\&", '_' => "\\_", '\u{2061}' | '\u{2062}' | '\u{2063}' | '\u{200b}' => "",
            _ => return None,
        })
    }
    fn chars(s: &str, out: &mut String) {
        for c in s.chars() {
            match sym(c) {
                Some(cmd) => { out.push_str(cmd); if cmd.starts_with('\\') && cmd[1..].chars().all(|c| c.is_ascii_alphabetic()) && !cmd.is_empty() { out.push(' ') } }
                None => out.push(c),
            }
        }
    }
    const FUNCS: [&str; 24] = ["sin", "cos", "tan", "cot", "sec", "csc", "log", "ln", "lg", "exp", "lim", "max", "min", "sup", "inf", "det", "arg", "deg", "gcd", "sinh", "cosh", "tanh", "arcsin", "arccos"];
    fn kids(n: &Handle) -> Vec<Handle> { n.children.borrow().iter().filter(|c| matches!(c.data, NodeData::Element { .. })).cloned().collect() }
    fn group(n: &Handle) -> String {
        let s = walk(n);
        let s = s.trim();
        if s.chars().count() == 1 || (s.starts_with('\\') && s[1..].chars().all(|c| c.is_ascii_alphabetic())) { s.to_string() } else { format!("{{{s}}}") }
    }
    fn walk(n: &Handle) -> String {
        let k = kids(n);
        let arg = |i: usize| k.get(i).map(group).unwrap_or_default();
        let mut out = String::new();
        match tag(n).as_deref().unwrap_or("") {
            "mi" => {
                let t = text(n);
                if FUNCS.contains(&t.as_str()) { out.push_str(&format!("\\{t} ")) }
                else if t.chars().count() > 1 && t.chars().all(|c| c.is_alphabetic()) && attr(n, "mathvariant").as_deref() == Some("normal") { out.push_str(&format!("\\mathrm{{{t}}}")) }
                else { chars(&t, &mut out) }
            }
            "mn" => out.push_str(&text(n)),
            "mo" => chars(&text(n), &mut out),
            "mtext" => { let t = text(n); if !t.is_empty() { out.push_str(&format!("\\text{{{t}}}")) } }
            "mspace" => out.push(' '),
            "annotation" | "annotation-xml" | "mphantom" => {}
            "msub" => out.push_str(&format!("{}_{}", arg(0), arg(1))),
            "msup" => out.push_str(&format!("{}^{}", arg(0), arg(1))),
            "msubsup" | "munderover" => out.push_str(&format!("{}_{}^{}", arg(0), arg(1), arg(2))),
            "munder" => {
                let base = arg(0);
                if base.starts_with("\\sum") || base.starts_with("\\prod") || base.starts_with("\\lim") || base.starts_with("\\max") || base.starts_with("\\min") { out.push_str(&format!("{}_{}", base.trim_end(), arg(1))) }
                else { out.push_str(&format!("\\underset{{{}}}{{{}}}", walk(&k[1]).trim(), walk(&k[0]).trim())) }
            }
            "mover" if k.len() == 2 => {
                let accent = match text(&k[1]).as_str() { "^" | "ˆ" => Some("hat"), "¯" | "‾" | "―" => Some("bar"), "~" | "˜" => Some("tilde"), "→" | "⃗" => Some("vec"), "˙" => Some("dot"), "¨" => Some("ddot"), _ => None };
                match accent {
                    Some(a) => out.push_str(&format!("\\{a}{{{}}}", walk(&k[0]).trim())),
                    None => out.push_str(&format!("\\overset{{{}}}{{{}}}", walk(&k[1]).trim(), walk(&k[0]).trim())),
                }
            }
            "mfrac" => out.push_str(&format!("\\frac{{{}}}{{{}}}", k.first().map(walk).unwrap_or_default().trim(), k.get(1).map(walk).unwrap_or_default().trim())),
            "msqrt" => out.push_str(&format!("\\sqrt{{{}}}", k.iter().map(walk).collect::<String>().trim())),
            "mroot" => out.push_str(&format!("\\sqrt[{}]{{{}}}", k.get(1).map(walk).unwrap_or_default().trim(), k.first().map(walk).unwrap_or_default().trim())),
            "mtable" => {
                let rows: Vec<String> = k.iter().map(|r| kids(r).iter().map(|c| walk(c).trim().to_string()).collect::<Vec<_>>().join(" & ")).collect();
                out.push_str(&format!("\\begin{{matrix}} {} \\end{{matrix}}", rows.join(" \\\\ ")));
            }
            _ => for c in &k { out.push_str(&walk(c)) },
        }
        out
    }
    let s = walk(n);
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

fn find_class(n: &Handle, class: &str) -> bool {
    n.children.borrow().iter().any(|c| has_own_class(c, class) || find_class(c, class))
}

fn push_text(para: &mut RichText, s: &str, marks: &Marks) {
    let mut t = String::with_capacity(s.len());
    let mut space = para.text.is_empty() || para.text.ends_with([' ', '\n']);
    for c in s.chars().filter(|c| !matches!(c, '\u{200b}' | '\u{feff}' | '\u{2060}')) {
        if c.is_ascii_whitespace() {
            if !space {
                t.push(' ');
                space = true;
            }
        } else {
            t.push(if c == '\u{a0}' { ' ' } else { c });
            space = false;
        }
    }
    if !t.is_empty() {
        para.push(&t, marks.clone());
    }
}

fn trim_end_spaces(t: &mut RichText) {
    let end = t.text.trim_end_matches(' ').len();
    if end < t.text.len() {
        *t = t.slice(0..end);
    }
}

fn flush(para: &mut RichText, ctx: &Ctx, out: &mut Vec<Block>) {
    let t = std::mem::take(para);
    let start = t.text.len() - t.text.trim_start_matches([' ', '\n']).len();
    let end = t.text.trim_end_matches([' ', '\n']).len();
    if end <= start {
        return;
    }
    let t = t.slice(start..end);
    let mut at = 0;
    for line in t.text.split('\n') {
        let mut b = Block::new(BlockKind::Text, t.slice(at..at + line.len()));
        b.align = ctx.align.unwrap_or_default();
        out.push(b);
        at += line.len() + 1;
    }
}

fn list(n: &Handle, ctx: &Ctx, out: &mut Vec<Block>, ordered: bool) {
    let start: Option<u32> = attr(n, "start").and_then(|s| s.trim().parse().ok()).filter(|&s| s != 1);
    let mut items: Vec<Block> = vec![];
    for c in n.children.borrow().iter() {
        match tag(c).as_deref() {
            Some("li") => {
                let seq = if items.is_empty() { start } else { None };
                items.push(item(c, ctx, ordered, seq));
            }
            Some(t @ ("ul" | "ol")) => {
                let mut kids = vec![];
                list(c, ctx, &mut kids, t == "ol");
                match items.last_mut() {
                    Some(last) => last.children.extend(kids),
                    None => items.extend(kids),
                }
            }
            Some(_) => {
                let mut kids = vec![];
                container(c, ctx, &mut kids);
                items.extend(kids);
            }
            None => {}
        }
    }
    out.extend(items);
}

fn item(li: &Handle, ctx: &Ctx, ordered: bool, seq: Option<u32>) -> Block {
    let kind = match checkbox(li) {
        Some(done) => BlockKind::Todo { done },
        None if ordered => BlockKind::Ordered { seq: attr(li, "value").and_then(|v| v.trim().parse().ok()).or(seq) },
        None => BlockKind::Bullet,
    };
    let mut kids = vec![];
    container(li, ctx, &mut kids);
    if let Some(BlockKind::Heading { level, .. }) = kids.first().map(|b| b.kind.clone()) && !matches!(kind, BlockKind::Todo { .. }) {
        let mut h = kids.remove(0);
        h.kind = BlockKind::Heading { level, seq_auto: ordered };
        h.children.extend(kids);
        return h;
    }
    let text = match kids.first() {
        Some(b) if matches!(b.kind, BlockKind::Text) && b.children.is_empty() => kids.remove(0).text,
        _ => RichText::default(),
    };
    Block::new(kind, text).with_children(kids)
}

fn checkbox(li: &Handle) -> Option<bool> {
    match attr(li, "data-list").as_deref() {
        Some("done") => return Some(true),
        Some("check" | "undone" | "todo") => return Some(false),
        _ => {}
    }
    fn walk(n: &Handle) -> Option<bool> {
        for c in n.children.borrow().iter() {
            match tag(c).as_deref() {
                Some("ul" | "ol") => {}
                Some("input") if attr(c, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) => {
                    return Some(attr(c, "checked").is_some());
                }
                Some(_) => {
                    if let Some(v) = walk(c) {
                        return Some(v);
                    }
                }
                None => {}
            }
        }
        None
    }
    walk(li)
}

fn raw_text(n: &Handle, out: &mut String) {
    enum Step {
        Node(Handle),
        BlockEnd,
    }
    let mut stack = vec![Step::Node(n.clone())];
    while let Some(step) = stack.pop() {
        match step {
            Step::BlockEnd => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Step::Node(cur) => match &cur.data {
                NodeData::Text { contents } => out.push_str(&contents.borrow().replace('\u{a0}', " ")),
                NodeData::Element { .. } => match tag(&cur).as_deref() {
                    Some("br") => out.push('\n'),
                    Some(t) if SKIP.contains(&t) => {}
                    Some(t) => {
                        let block = matches!(t, "div" | "p" | "li" | "tr");
                        if block && !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        if block {
                            stack.push(Step::BlockEnd);
                        }
                        let kids = cur.children.borrow();
                        for c in kids.iter().rev() {
                            stack.push(Step::Node(c.clone()));
                        }
                    }
                    None => {}
                },
                NodeData::Comment { contents } => {
                    let trimmed = contents.trim_start();
                    if trimmed.starts_with("?php") || trimmed.starts_with("?=") {
                        out.push('<');
                        out.push_str(contents);
                        out.push('>');
                    }
                }
                _ => {
                    let kids = cur.children.borrow();
                    for c in kids.iter().rev() {
                        stack.push(Step::Node(c.clone()));
                    }
                }
            },
        }
    }
}

fn code(pre: &Handle, label: Option<String>) -> Block {
    let inner = (tag(pre).as_deref() == Some("pre")).then(|| find(pre, "code")).flatten().filter(|c| !std::rc::Rc::ptr_eq(c, pre));
    let body = inner.as_ref().filter(|_| !all_in_code(pre)).unwrap_or(pre);
    let mut text = String::new();
    raw_text(body, &mut text);
    let text = text.replace("\r\n", "\n");
    let text = text.trim_end_matches(['\n', ' ', '\t']);
    let text = text[..text.len() - text.trim_start_matches(['\n', ' ', '\t']).len()].rfind('\n').map_or(text, |i| &text[i + 1..]).to_string();
    let lang = code_lang(pre).or_else(|| inner.as_ref().and_then(code_lang)).or(label);
    let lang = lang.map_or(crate::lang::from_token(""), |l| crate::lang::resolve(&l).to_string());
    Block::new(BlockKind::code(lang), RichText::plain(text))
}

fn prev_element(n: &Handle) -> Option<Handle> {
    let parent = n.parent.take();
    let p = parent.as_ref().and_then(|w| w.upgrade());
    n.parent.set(parent);
    let kids = p?.children.borrow().clone();
    let at = kids.iter().position(|c| std::rc::Rc::ptr_eq(c, n))?;
    kids[..at].iter().rev().find(|c| match &c.data {
        NodeData::Text { contents } => !contents.borrow().trim().is_empty(),
        NodeData::Comment { .. } => false,
        _ => true,
    }).filter(|c| matches!(c.data, NodeData::Element { .. })).cloned()
}

fn code_lang(pre: &Handle) -> Option<String> {
    let mut nodes = vec![pre.clone()];
    nodes.extend(pre.children.borrow().iter().filter(|c| tag(c).as_deref() == Some("code")).cloned());
    if let Some(p) = pre.parent.take() {
        if let Some(p) = p.upgrade() {
            nodes.push(p);
        }
        pre.parent.set(Some(p));
    }
    for n in &nodes {
        for key in ["data-lark-language", "data-lang", "data-language"] {
            if let Some(v) = attr(n, key).filter(|v| !v.trim().is_empty()) {
                return Some(v);
            }
        }
        let classes = attr(n, "class").unwrap_or_default();
        let classes: Vec<&str> = classes.split_whitespace().collect();
        if classes.contains(&"hljs")
            && let Some(l) = classes.iter().find(|c| **c != "hljs" && !c.starts_with("hljs-"))
        {
            return Some(l.to_string());
        }
        for (i, c) in classes.iter().enumerate() {
            if let Some(l) = c.strip_prefix("brush:") {
                let l = l.trim_end_matches(';');
                if !l.is_empty() {
                    return Some(l.to_string());
                }
                if let Some(next) = classes.get(i + 1).map(|s| s.trim_end_matches(';')).filter(|s| !s.is_empty()) {
                    return Some(next.to_string());
                }
            }
            for p in ["language-", "lang-", "highlight-source-", "highlight-text-html-", "highlight-text-", "data-lark-language-"] {
                if let Some(l) = c.strip_prefix(p).filter(|l| !l.is_empty()) {
                    return Some(l.to_string());
                }
            }
        }
    }
    None
}

const LAZY_SRC: [&str; 8] = ["data-src", "data-original", "data-actualsrc", "data-original-src", "data-lazy-src", "data-lazyload", "data-url", "data-echo"];

fn web_url(s: &str) -> Option<String> {
    let s = s.trim();
    let s = match s.strip_prefix("//") { Some(r) => format!("https://{r}"), None => s.to_string() };
    let l = s.to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://")).then_some(s)
}

fn image_src(n: &Handle) -> Option<String> {
    if let Some(u) = LAZY_SRC.iter().find_map(|k| attr(n, k).and_then(|v| web_url(&v))) { return Some(u) }
    let src = attr(n, "src").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let placeholder = src.as_deref().is_none_or(|s| { let l = s.to_ascii_lowercase(); l.starts_with("data:image/svg") || l.starts_with("data:image/gif") });
    let set = || attr(n, "srcset").or_else(|| attr(n, "data-srcset")).and_then(|v| {
        crate::clipper::url::srcset_candidates(&v)
            .into_iter()
            .filter_map(|(u, _)| web_url(u))
            .next_back()
    });
    match src {
        Some(_) if placeholder => set().or(src),
        Some(s) => Some(web_url(&s).unwrap_or(s)),
        None => set(),
    }
}

thread_local! {
    static PAGE_DIR: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub fn html_to_blocks_in(html: &str, dir: Option<&std::path::Path>) -> Vec<Block> {
    PAGE_DIR.with(|d| *d.borrow_mut() = Some(dir.map(std::path::Path::to_path_buf).unwrap_or_default()));
    let out = html_to_blocks(html);
    PAGE_DIR.with(|d| *d.borrow_mut() = None);
    out
}

fn figure(n: &Handle) -> Option<Block> {
    let (img, cap) = (find(n, "img")?, find(n, "figcaption")?);
    let mut all = String::new();
    raw_text(n, &mut all);
    let mut text = String::new();
    raw_text(&cap, &mut text);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let one = n.children.borrow().iter().map(|c| count(c, "img")).sum::<usize>() == 1;
    if !one || text.is_empty() || all.split_whitespace().collect::<Vec<_>>().join(" ") != text { return None }
    let mut b = image(&img)?;
    if let BlockKind::Image { caption, .. } = &mut b.kind { *caption = Some(text) }
    Some(b)
}

fn count(n: &Handle, name: &str) -> usize {
    usize::from(tag(n).as_deref() == Some(name)) + n.children.borrow().iter().map(|c| count(c, name)).sum::<usize>()
}

fn image(n: &Handle) -> Option<Block> {
    let src = image_src(n)?;
    let l = src.to_ascii_lowercase();
    let page = PAGE_DIR.with(|d| d.borrow().clone());
    let src = if l.starts_with("http://") || l.starts_with("https://") || l.starts_with("data:image/") {
        src
    } else if let Some(p) = src.strip_prefix("file://") {
        percent_decode(p)
    } else {
        let dir = page.as_ref().filter(|d| !d.as_os_str().is_empty() && !src.contains(':') && !src.starts_with('/'))?;
        dir.join(percent_decode(src.split(['?', '#']).next().unwrap_or(&src))).to_string_lossy().into_owned()
    };
    let caption = page.and_then(|_| attr(n, "alt")).map(|a| a.trim().to_string()).filter(|a| !a.is_empty());
    let mut b = Block::new(
        BlockKind::Image { src_kind: "src".into(), src, width: None, height: None, caption, crop: None, share: None },
        RichText::default(),
    );
    b.align = Align::Center;
    Some(b)
}

pub fn percent_decode_str(s: &str) -> String { percent_decode(s) }

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && s.is_char_boundary(i + 3)
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn width_px(n: &Handle) -> Option<f32> {
    let st = style(n);
    let v = st.iter().find(|(k, _)| k == "width").map(|(_, v)| v.clone()).or_else(|| attr(n, "width"))?;
    let v = v.trim();
    v.strip_suffix("px").unwrap_or(v).trim().parse::<f32>().ok().filter(|w| *w > 0.)
}

fn col_widths(table: &Handle, trs: &[(Handle, bool)], ncols: usize) -> Vec<f32> {
    let mut w: Vec<Option<f32>> = vec![None; ncols];
    let mut cols = vec![];
    for c in table.children.borrow().iter() {
        match tag(c).as_deref() {
            Some("colgroup") => cols.extend(c.children.borrow().iter().filter(|x| tag(x).as_deref() == Some("col")).cloned()),
            Some("col") => cols.push(c.clone()),
            _ => {}
        }
    }
    let mut i = 0;
    for col in &cols {
        let span: usize = attr(col, "span").and_then(|s| s.parse().ok()).unwrap_or(1);
        for _ in 0..span {
            if let Some(x) = w.get_mut(i) {
                *x = width_px(col);
            }
            i += 1;
        }
    }
    if let Some((tr, _)) = trs.first() {
        let mut c = 0;
        for td in tr.children.borrow().iter().filter(|x| matches!(tag(x).as_deref(), Some("td" | "th"))) {
            let span: usize = attr(td, "colspan").and_then(|s| s.trim().parse().ok()).unwrap_or(1).max(1);
            if span == 1
                && let Some(x) = w.get_mut(c)
                && x.is_none()
            {
                *x = width_px(td);
            }
            c += span;
        }
    }
    w.into_iter().map(|x| x.map_or(Table::DEFAULT_WIDTH, |x| x.round().max(Table::MIN_WIDTH))).collect()
}

fn table(n: &Handle, ctx: &Ctx) -> Option<Block> {
    fn rows_of(n: &Handle, out: &mut Vec<(Handle, bool)>, head: bool) {
        for c in n.children.borrow().iter() {
            match tag(c).as_deref() {
                Some("thead") => rows_of(c, out, true),
                Some("tbody" | "tfoot") => rows_of(c, out, head),
                Some("tr") => out.push((c.clone(), head)),
                _ => {}
            }
        }
    }
    let mut trs = vec![];
    rows_of(n, &mut trs, false);
    let mut rows: Vec<Vec<TableCell>> = vec![];
    let mut taken: Vec<Vec<bool>> = vec![];
    let mut all_th = vec![];
    for (r, (tr, _)) in trs.iter().enumerate() {
        if rows.len() <= r {
            rows.resize_with(r + 1, Vec::new);
            taken.resize_with(r + 1, Vec::new);
        }
        let mut c = 0;
        let mut th = true;
        for td in tr.children.borrow().iter() {
            let t = tag(td).unwrap_or_default();
            if t != "td" && t != "th" {
                continue;
            }
            th &= t == "th";
            while taken[r].get(c).copied().unwrap_or(false) {
                c += 1;
            }
            let colspan: usize = attr(td, "colspan").and_then(|v| v.trim().parse().ok()).unwrap_or(1).clamp(1, 64);
            let rowspan: usize = attr(td, "rowspan").and_then(|v| v.trim().parse().ok()).unwrap_or(1).clamp(1, trs.len() - r);
            for rr in r..r + rowspan {
                if rows.len() <= rr {
                    rows.resize_with(rr + 1, Vec::new);
                    taken.resize_with(rr + 1, Vec::new);
                }
                if taken[rr].len() < c + colspan {
                    taken[rr].resize(c + colspan, false);
                }
                if rows[rr].len() < c + colspan {
                    rows[rr].resize_with(c + colspan, TableCell::covered);
                }
                for cc in c..c + colspan {
                    taken[rr][cc] = true;
                }
            }
            let td_st = style(td);
            let cell_ctx = Ctx {
                align: align_of(td, &td_st).or(ctx.align),
                font: font_size(&td_st, ctx.font).or(ctx.font),
                in_table: true,
                ..Ctx::default()
            };
            let mut blocks = vec![];
            container(td, &cell_ctx, &mut blocks);
            blocks.retain(|b| !matches!(b.kind, BlockKind::Table(_)));
            if blocks.is_empty() {
                blocks.push(Block::text(""));
            }
            rows[r][c] = TableCell { blocks, colspan: colspan as u32, rowspan: rowspan as u32, ..TableCell::empty() };
            c += colspan;
        }
        all_th.push(th && c > 0);
    }
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if ncols == 0 {
        return None;
    }
    for (r, row) in rows.iter_mut().enumerate() {
        row.resize_with(ncols, TableCell::covered);
        for (c, cell) in row.iter_mut().enumerate() {
            if cell.is_covered() && !taken[r].get(c).copied().unwrap_or(false) {
                *cell = TableCell::empty();
            }
        }
    }
    let head = trs.iter().take_while(|(_, h)| *h).count();
    let header_rows = if head > 0 { head } else { usize::from(all_th.first().copied().unwrap_or(false)) };
    let mut t = Table { col_widths: col_widths(n, &trs, ncols), header_rows, header_col: false, caption: None, rows, nowrap: vec![] };
    t.repair();
    Some(Block::new(BlockKind::Table(t), RichText::default()))
}

pub fn terminal_text(s: &str) -> Option<String> {
    let clean = strip_ansi(s);
    let lines: Vec<String> = clean.split('\n').map(|l| l.replace('\t', "    ").trim_end().to_string()).collect();
    let body: Vec<usize> = (0..lines.len()).filter(|&i| !lines[i].trim().is_empty()).collect();
    let ind = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let dot = |l: &str| ["• ", "◦ ", "▪ ", "‣ "].iter().any(|m| l.trim_start().starts_with(m));
    let marker = |l: &str| ["⏺ ", "● ", "• "].iter().find(|m| l.starts_with(**m)).map(|m| m.len());
    let lead = body.first().and_then(|&i| marker(&lines[i])).filter(|_| body.len() > 1 && body[1..].iter().all(|&i| ind(&lines[i]) >= 2));
    let common = body.iter().map(|&i| if lead.is_some() && i == body[0] { 2 } else { ind(&lines[i]) }).min().unwrap_or(0);
    let source = lines.iter().any(|l| l.trim_start().starts_with("```") || l.trim_start().starts_with("~~~"));
    let drawn = !source && (lead.is_some() || body.iter().any(|&i| box_rule(&lines[i]).is_some()) || (common >= 2 && body.iter().any(|&i| dot(&lines[i]))));
    if !drawn { return (clean != s).then_some(clean); }
    let lines: Vec<String> = lines.iter().enumerate().map(|(i, l)| {
        let l = match lead { Some(n) if Some(&i) == body.first() => format!("  {}", &l[n..]), _ => l.clone() };
        let l = if l.trim().is_empty() { String::new() } else { l[common.min(ind(&l))..].to_string() };
        let n = ind(&l);
        match ["• ", "◦ ", "▪ ", "‣ "].iter().find(|m| l[n..].starts_with(**m)) { Some(m) => format!("{}- {}", &l[..n], &l[n + m.len()..]), None => l }
    }).collect();
    let mut out: Vec<String> = vec![];
    let (mut i, mut code_open) = (0, false);
    while i < lines.len() {
        if lines[i].is_empty() { i += 1; continue; }
        let mut j = i;
        while j < lines.len() && !lines[j].is_empty() { j += 1; }
        let group = &lines[i..j];
        if !out.is_empty() { out.push(String::new()); }
        if let Some(t) = drawn_table(group) { out.extend(t); }
        else if looks_code(group) {
            let n = group.iter().map(|l| ind(l)).min().unwrap_or(0);
            if code_open { out.pop(); out.pop(); out.push(String::new()); } else { out.push("```".into()); }
            out.extend(group.iter().map(|l| l[n..].to_string())); out.push("```".into());
            i = j; code_open = true; continue;
        } else { out.extend(unwrap_lines(group)); }
        code_open = false;
        i = j;
    }
    Some(out.join("\n"))
}

fn strip_ansi(s: &str) -> String {
    if !s.contains('\u{1b}') { return s.to_string(); }
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' { out.push(c); continue; }
        match it.next() {
            Some('[') => { for c in it.by_ref() { if ('@'..='~').contains(&c) { break; } } }
            Some(']') => { while let Some(c) = it.next() { match c { '\u{7}' => break, '\u{1b}' => { it.next(); break } _ => {} } } }
            _ => {}
        }
    }
    out
}

const BOX: &str = "─━═│┃║┌┐└┘├┤┬┴┼╭╮╰╯┏┓┗┛┣┫┳┻╋╔╗╚╝╠╣╦╩╬╞╡╪╒╕╘╛";
fn box_rule(l: &str) -> Option<Vec<(usize, usize)>> {
    if l.chars().filter(|c| BOX.contains(*c)).count() < 3 || !l.chars().all(|c| c == ' ' || BOX.contains(c)) { return None; }
    let mut runs = vec![]; let mut start = None;
    for (x, c) in l.chars().chain([' ']).enumerate() {
        let h = "─━═".contains(c);
        match (h, start) { (true, None) => start = Some(x), (false, Some(s)) => { runs.push((s, x)); start = None } _ => {} }
    }
    Some(runs)
}

fn drawn_table(group: &[String]) -> Option<Vec<String>> {
    use unicode_width::UnicodeWidthChar;
    let rule = group.iter().position(|l| box_rule(l).is_some())?;
    let bars = group.iter().any(|l| box_rule(l).is_none() && l.contains(['│', '┃', '║']));
    let cols: Vec<(usize, usize)> = box_rule(&group[rule])?;
    if !bars && cols.len() < 2 { return None; }
    let mut rows: Vec<Vec<&String>> = vec![vec![]];
    for l in group { if box_rule(l).is_some() { if !rows.last().unwrap().is_empty() { rows.push(vec![]) } } else { rows.last_mut().unwrap().push(l) } }
    rows.retain(|r| !r.is_empty());
    let cells_of = |l: &str| -> Vec<String> {
        if bars { return l.trim().trim_matches(['│', '┃', '║']).split(['│', '┃', '║']).map(|c| c.trim().to_string()).collect(); }
        let mut cells = vec![String::new(); cols.len()];
        let mut x = 0;
        for c in l.chars() {
            let k = cols.iter().rposition(|&(s, _)| s <= x).unwrap_or(0);
            cells[k].push(c);
            x += c.width().unwrap_or(0);
        }
        cells.iter().map(|c| c.trim().to_string()).collect()
    };
    let mut table: Vec<Vec<String>> = vec![];
    for r in rows {
        let mut row: Vec<String> = vec![];
        for l in r {
            for (k, c) in cells_of(l).into_iter().enumerate() {
                if k >= row.len() { row.push(c) } else if !c.is_empty() { let joined = join_wrapped(&row[k], &c); row[k] = joined; }
            }
        }
        table.push(row);
    }
    let n = table.iter().map(Vec::len).max()?;
    if table.len() < 2 || n < 2 { return None; }
    let line = |r: &[String]| format!("| {} |", (0..n).map(|k| r.get(k).map_or("", |c| c.as_str()).replace('|', "\\|")).collect::<Vec<_>>().join(" | "));
    let mut out = vec![line(&table[0]), format!("|{}", " --- |".repeat(n))];
    out.extend(table[1..].iter().map(|r| line(r)));
    Some(out)
}

fn looks_code(group: &[String]) -> bool {
    const LEADS: &[&str] = &["fn ", "pub ", "let ", "use ", "impl ", "struct ", "enum ", "match ", "if ", "} else", "for ", "while ", "return", "def ", "class ", "import ", "from ", "const ", "var ", "function ", "async ", "await ", "export ", "#include", "int ", "void ", "package ", "func ", "$ ", ">>> ", "//", "# ", "SELECT ", "try", "except", "catch", "<?php", "<?=", "?>", "echo ", "namespace "];
    if group.len() < 2 || md_block_start(group[0].trim_start()) { return false; }
    let code = group.iter().filter(|l| {
        let t = l.trim();
        t.ends_with(['{', '}', ';', '[', ']']) || t.starts_with(['}', ')', ']', '@']) || LEADS.iter().any(|k| t.starts_with(k)) || t.contains(" = ") || t.contains("=>") || t.contains("->") || t.contains("::") || t.contains("();")
    }).count();
    code * 5 >= group.len() * 3
}

fn heading_line(t: &str) -> bool {
    let hashes = t.chars().take_while(|&c| c == '#' || c == '＃').count();
    let hlen: usize = t.chars().take(hashes).map(char::len_utf8).sum();
    (1..=9).contains(&hashes) && (t[hlen..].starts_with([' ', '\t']) || (t.len() == hashes && !t.contains('＃')))
}

fn md_block_start(t: &str) -> bool {
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    t.starts_with(['-', '*', '+']) && t[1..].starts_with(' ')
        || t.starts_with(['#', '＃'])
        || t.starts_with('>')
        || t.starts_with('|')
        || t.starts_with("```")
        || divider(t)
        || box_rule(t).is_some()
        || digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
}

fn unwrap_lines(group: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for l in group {
        let cur = l.trim_start();
        match out.last_mut() {
            Some(last)
                if !md_block_start(cur)
                    && !heading_line(last.trim_start())
                    && !divider(last.trim())
                    && box_rule(last).is_none() =>
            {
                let joined = join_wrapped(last, cur);
                *last = joined;
            }
            _ => out.push(l.clone()),
        }
    }
    out
}

pub fn normalize_paste_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace(['\r', '\u{000b}', '\u{0085}', '\u{2028}', '\u{2029}'], "\n")
}

fn join_wrapped(a: &str, b: &str) -> String {
    let wide = |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0xAC00..=0xD7AF);
    let punct = |c: char| matches!(c as u32, 0x3000..=0x303F | 0xFF00..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65) || "“”‘’…—".contains(c);
    match (a.chars().last(), b.chars().next()) {
        (Some(x), Some(y)) if wide(x) && wide(y) || punct(x) || punct(y) => format!("{a}{b}"),
        (Some(_), Some(_)) => format!("{a} {b}"),
        _ => format!("{a}{b}"),
    }
}

pub fn markdown_to_blocks(text: &str, off: Off) -> Vec<Block> {
    let text = if off.file { text.replace("\r\n", "\n").replace('\r', "\n") } else { normalize_paste_newlines(text) };
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let _file = FileRules::set(off.file);
    let _refs = Refs::set(defs_with_outer(&lines));
    md_blocks(&lines, off, None)
}

thread_local! { static REFS: std::cell::RefCell<std::collections::HashMap<String, String>> = std::cell::RefCell::new(Default::default()); }
struct Refs(std::collections::HashMap<String, String>);
impl Refs {
    fn set(defs: std::collections::HashMap<String, String>) -> Self { Refs(REFS.with(|r| r.replace(defs))) }
}
impl Drop for Refs { fn drop(&mut self) { REFS.with(|r| *r.borrow_mut() = std::mem::take(&mut self.0)) } }

fn defs_with_outer(lines: &[&str]) -> std::collections::HashMap<String, String> {
    let mut defs = link_defs(lines);
    REFS.with(|r| for (k, v) in r.borrow().iter() { defs.entry(k.clone()).or_insert_with(|| v.clone()); });
    defs
}

pub fn with_refs<T>(defs: &std::collections::HashMap<String, String>, f: impl FnOnce() -> T) -> T {
    let _refs = Refs::set(defs.clone());
    f()
}

pub fn ref_links(s: &str) -> Vec<(String, String, String)> {
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('`') { i = code_span_end(s.as_bytes(), i).max(i + 1); continue }
        if rest.starts_with('[') && !escaped(s.as_bytes(), i) {
            if let Some((_, _, used)) = link_at(rest) { i += used; continue }
            if let Some((text, url, used)) = ref_link_at(rest) { out.push((rest[..used].to_string(), text.to_string(), url)); i += used; continue }
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    out
}

pub fn link_defs(lines: &[&str]) -> std::collections::HashMap<String, String> {
    let mut defs = std::collections::HashMap::new();
    for l in unfenced(lines) {
        if let Some((label, url)) = link_def(l) { defs.entry(label).or_insert_with(|| url.to_string()); }
    }
    defs
}

pub fn unfenced<'a>(lines: &'a [&'a str]) -> impl Iterator<Item = &'a str> + 'a {
    let mut fenced: Option<(char, usize)> = None;
    lines.iter().copied().filter(move |l| match (fenced, fence(l)) {
        (None, Some((c, n, _))) => { fenced = Some((c, n)); false }
        (Some((c, n)), Some((c2, n2, rest))) if c == c2 && n2 >= n && rest.is_empty() => { fenced = None; false }
        (Some(_), _) => false,
        _ => true,
    })
}

pub fn ref_label(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn ref_label_at(s: &str) -> Option<(&str, usize)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'[') { return None }
    let mut k = 1;
    while k < b.len() {
        match b[k] {
            b'\\' => k += 1,
            b'[' => return None,
            b']' => break,
            _ => {}
        }
        k += 1;
    }
    let label = s.get(1..k).filter(|_| k < b.len())?;
    (!label.trim().is_empty() && !label.starts_with('^') && label.len() < 1000).then_some((label, k + 1))
}

pub fn link_def(line: &str) -> Option<(String, &str)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 { return None }
    let (label, n) = ref_label_at(t)?;
    let rest = t[n..].strip_prefix(':')?.trim_start();
    let (url, used) = link_dest(rest)?;
    let after = &rest[used..];
    let title = after.trim();
    let titled = title.is_empty() || (after.starts_with(char::is_whitespace) && link_title(title) == Some(title.len()));
    (titled && !url.is_empty() && (link_ok(url) || relative_link(url) || url.starts_with("www.") || outside_link(url))).then(|| (ref_label(label), url))
}

fn ref_link_at(s: &str) -> Option<(&str, String, usize)> {
    if REFS.with(|r| r.borrow().is_empty()) { return None }
    let find = |label: &str| REFS.with(|r| r.borrow().get(&ref_label(label)).cloned());
    let b = s.as_bytes();
    let (mut depth, mut k, mut close) = (0, 0, None);
    while k < b.len() {
        let c = b[k];
        k += 1;
        match c {
            b'[' | b']' if escaped(b, k - 1) => {}
            b'`' if !escaped(b, k - 1) => k = code_span_end(b, k - 1),
            b'[' => depth += 1,
            b']' => { depth -= 1; if depth == 0 { close = Some(k - 1); break } }
            _ => {}
        }
    }
    let close = close?;
    let text = &s[1..close];
    let after = &s[close + 1..];
    if let Some((label, n)) = ref_label_at(after) {
        return find(label).map(|url| (text, url, close + 1 + n));
    }
    let (label, n) = ref_label_at(s).filter(|(_, n)| *n == close + 1)?;
    let n = if after.starts_with("[]") { n + 2 } else { n };
    find(label).map(|url| (label, url, n))
}

thread_local! { static FILE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
struct FileRules(bool);
impl FileRules {
    fn set(on: bool) -> Self { FileRules(FILE.with(|f| f.replace(on))) }
}
impl Drop for FileRules { fn drop(&mut self) { FILE.with(|f| f.set(self.0)) } }

pub fn markdown_to_blocks_with_lines(text: &str, off: Off) -> (Vec<Block>, Vec<(usize, usize)>) {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let mut spans = vec![];
    let _file = FileRules::set(off.file);
    let _refs = Refs::set(defs_with_outer(&lines));
    let blocks = md_blocks(&lines, off, Some(&mut spans));
    (blocks, spans)
}

pub fn markdown_inline_lines(text: &str) -> Vec<Block> {
    let text = normalize_paste_newlines(text);
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        if let Some((b, n)) = display_math(&lines[i..]) {
            if i == 0 {
                out.push(Block::text(""));
            }
            out.push(b);
            i += n;
        } else {
            if !lines[i].trim().is_empty() || i == 0 {
                out.push(Block::new(BlockKind::Text, md_inline(&tabs(lines[i]))));
            }
            i += 1;
        }
    }
    out
}

pub fn has_math(text: &str) -> bool {
    let text = normalize_paste_newlines(text);
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let mut in_fence = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some((open, n, _)) = in_fence {
            if let Some((close, n2, rest)) = fence(line) && close == open && n2 >= n && rest.is_empty() {
                in_fence = None;
            }
            continue;
        }
        if let Some((open, n, _)) = fence(line) {
            in_fence = Some((open, n, ""));
            continue;
        }
        let math = (line.trim_start().starts_with("$$") && display_math(&lines[i..]).is_some())
            || md_inline(&tabs(line)).runs.iter().any(|r| r.marks.inline.is_some());
        if math {
            return true;
        }
    }
    false
}

fn tabs(s: &str) -> String {
    if !s.contains('\t') { return s.to_string() }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c != '\t' {
            out.push(c);
        } else if !out.ends_with('\t') {
            out.push('\t');
        }
    }
    out.replace('\t', " ")
}

#[derive(Clone, Copy, Default)]
pub struct Off {
    pub bullet: bool,
    pub ordered: bool,
    pub todo: bool,
    pub quote: bool,
    pub code_divider: bool,
    pub file: bool,
    pub alt: bool,
}

fn indent_of(line: &str) -> usize {
    let mut n = 0;
    for c in line.chars() {
        match c {
            ' ' => n += 1,
            '\t' => n += 4 - n % 4,
            _ => break,
        }
    }
    n
}

fn dedent(line: &str, n: usize) -> &str {
    let mut col = 0;
    for (i, c) in line.char_indices() {
        if col >= n {
            return &line[i..];
        }
        match c {
            ' ' => col += 1,
            '\t' => col += 4 - col % 4,
            _ => return &line[i..],
        }
    }
    ""
}

enum Marker {
    Bullet,
    Ordered(u32),
}

fn list_item(line: &str) -> Option<(Marker, usize, &str)> {
    let ind = indent_of(line);
    let rest = line.trim_start_matches([' ', '\t']);
    let skip = line.len() - rest.len();
    let (marker, mlen, tight) = if let Some(c) = rest.chars().next().filter(|c| matches!(c, '-' | '*' | '+' | '－' | '＊')) {
        (Marker::Bullet, c.len_utf8(), false)
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        let tail = &rest[digits..];
        let d = tail.chars().next().filter(|c| matches!(c, '.' | ')' | '。' | '．'))?;
        let next = tail[d.len_utf8()..].chars().next();
        let tight = matches!(d, '。' | '．') && digits <= 2 && next.is_some_and(|c| !c.is_whitespace() && !c.is_ascii_digit());
        (Marker::Ordered(rest[..digits].parse().ok()?), digits + d.len_utf8(), tight)
    };
    let after = &rest[mlen..];
    let content = if tight { after } else { after.strip_prefix([' ', '\t'])? };
    if divider(rest) {
        return None;
    }
    let _ = skip;
    Some((marker, ind + mlen + usize::from(!tight), content))
}

fn empty_item(line: &str) -> Option<(Marker, usize, &str)> {
    let rest = line.trim_start_matches([' ', '\t']);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let marker = match rest.trim_end() {
        "-" | "*" | "+" => Marker::Bullet,
        m if (1..=9).contains(&digits) && matches!(&m[digits..], "." | ")") => Marker::Ordered(m[..digits].parse().ok()?),
        _ => return None,
    };
    Some((marker, indent_of(line) + rest.trim_end().len() + 1, ""))
}

fn divider(line: &str) -> bool {
    let mut chars = line.trim().chars().filter(|c| *c != ' ');
    let Some(first) = chars.next() else { return false };
    if !matches!(first, '-' | '*' | '_') { return false }
    let mut n = 1;
    for c in chars {
        if c != first || n == 5 { return false }
        n += 1;
    }
    n == 3 || (first == '-' && n > 3)
}

fn fence(line: &str) -> Option<(char, usize, &str)> {
    let t = line.trim_start();
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|&x| x == c).count();
    (n >= 3 && !(c == '`' && t[n..].contains('`'))).then(|| (c, n, t[n..].trim()))
}

fn display_math(lines: &[&str]) -> Option<(Block, usize)> {
    let first = lines.first()?.trim();
    if !first.starts_with("$$") {
        return None;
    }
    let single = first.len() > 4 && first.ends_with("$$");
    if first[2..first.len() - if single { 2 } else { 0 }].contains("$$") { return None }
    let (mut src, end) = if single {
        (first[2..first.len() - 2].to_string(), 1)
    } else {
        let first = first[2..].to_string();
        let end = lines.iter().skip(1).position(|l| {
            let l = l.trim();
            l.ends_with("$$") && !l[..l.len() - 2].contains("$$")
        })? + 1;
        let mut parts = vec![first];
        parts.extend(lines[1..end].iter().map(|l| tabs(l)));
        let closing = lines[end].trim();
        let last = closing.strip_suffix("$$").unwrap_or("");
        if !last.is_empty() {
            parts.push(tabs(last));
        }
        (parts.join("\n"), end + 1)
    };
    src = markdown_equation_source(src.trim());
    if src.is_empty() {
        return None;
    }
    let mut text = RichText::default();
    text.push(crate::editor::core::EQUATION, Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(src.to_string()))), ..Marks::default() });
    let mut b = Block::new(BlockKind::Text, text);
    b.align = Align::Center;
    Some((b, end))
}

fn lazy_line(l: &str) -> bool {
    let b = l.trim();
    !b.is_empty() && list_item(l).is_none() && empty_item(l).is_none() && fence(l).is_none() && !divider(b)
        && !b.starts_with(['#', '＃', '|', '｜', '$']) && quote_line(b).is_none() && b != crate::markdown::BLANK && todo_prefix(b).is_none()
}

fn todo_prefix(s: &str) -> Option<(bool, &str)> {
    for (p, done) in [("[ ] ", false), ("[] ", false), ("【】 ", false), ("[x] ", true), ("[X] ", true), ("【x】 ", true)] {
        if let Some(r) = s.strip_prefix(p) {
            return Some((done, r));
        }
    }
    None
}

fn item_todo(s: &str) -> Option<(bool, &str)> {
    todo_prefix(s).or_else(|| match s.trim_end() { "[ ]" => Some((false, "")), "[x]" | "[X]" => Some((true, "")), _ => None })
}

fn md_blocks(lines: &[&str], off: Off, mut spans: Option<&mut Vec<(usize, usize)>>) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    let mut i = 0;
    let mut last_list = false;
    let mut mark = (0, 0);
    loop {
        if let Some(s) = spans.as_deref_mut() && out.len() > mark.0 { s.push((mark.1, i)); }
        mark = (out.len(), i);
        if i >= lines.len() { break; }
        let line = lines[i];
        if line.trim().is_empty() {
            if off.file {
                let mut j = i;
                while j < lines.len() && lines[j].trim().is_empty() { j += 1; }
                if j - i >= 2
                    && out.last().is_some_and(|b| b.kind == BlockKind::Text && b.children.is_empty() && !b.text.is_empty())
                    && next_is_plain_text(lines, j, off)
                {
                    for k in i..j - 1 {
                        out.push(Block::text(""));
                        if let Some(s) = spans.as_deref_mut() { s.push((k, k + 1)); }
                    }
                    mark = (out.len(), j);
                }
                last_list = false;
                i = j;
                continue;
            }
            i += 1;
            continue;
        }
        let ind = indent_of(line);
        let body = line.trim();
        if body == crate::markdown::BLANK {
            out.push(Block::text(""));
            last_list = false;
            i += 1;
            continue;
        }
        if let Some((label, _)) = link_def(line) && REFS.with(|r| r.borrow().contains_key(&label)) {
            last_list = false;
            i += 1;
            continue;
        }
        if let Some((b, n)) = display_math(&lines[i..]) {
            out.push(b);
            i += n;
            last_list = false;
            continue;
        }
        let closes = |fc: char, n: usize| lines[i + 1..].iter().any(|l| fence(l).is_some_and(|(c2, n2, rest)| c2 == fc && n2 >= n && rest.is_empty()));
        if let Some((fc, n, info)) = fence(line).filter(|&(fc, n, _)| !off.code_divider && (off.file || closes(fc, n))) {
            let mut code = vec![];
            let mut j = i + 1;
            while j < lines.len() {
                if let Some((c2, n2, rest)) = fence(lines[j])
                    && c2 == fc
                    && n2 >= n
                    && rest.is_empty()
                {
                    break;
                }
                code.push(dedent(lines[j], ind));
                j += 1;
            }
            let word = info.split_whitespace().next().unwrap_or("");
            let lang = if off.file { crate::lang::from_token(word) } else { crate::lang::resolve(word).to_string() };
            out.push(Block::new(BlockKind::code(lang), RichText::plain(code.join("\n"))));
            i = j + 1;
            last_list = false;
            continue;
        }
        let para = i > 0 && !lines[i - 1].trim().is_empty() && !lines[i - 1].trim_start().starts_with('#');
        if off.file && let Some(n) = html_block_len(&lines[i..], para).filter(|&n| !(n == 1 && html_image_line(body).is_some())) {
            let lang = if esm_line(body) { "JavaScript" } else { "HTML" };
            let text = lines[i..i + n].join("\n");
            out.push(Block::new(BlockKind::Code { lang: lang.into(), caption: None, wrap: crate::model::code_wrap(), show_code: false, raw: true, lines: true }, RichText::plain(text)));
            i += n;
            last_list = false;
            continue;
        }
        let after_block = i == 0 || last_list || lines[i - 1].trim().is_empty() || list_item(lines[i - 1]).is_some() || empty_item(lines[i - 1]).is_some();
        if let Some((marker, col, content)) = list_item(line).or_else(|| empty_item(line).filter(|_| after_block)).filter(|(m, _, c)| {
            let todo = item_todo(c).is_some();
            !(todo && off.todo || !todo && matches!(m, Marker::Bullet) && off.bullet || !todo && matches!(m, Marker::Ordered(_)) && off.ordered)
        }) {
            let mut j = i + 1;
            let mut sub: Vec<&str> = vec![];
            let mut lazy: Vec<&str> = vec![];
            if !off.file {
                let n = lines[j..].iter().take_while(|l| lazy_line(l) && indent_of(l) <= ind).count();
                let on = lines.get(j + n).and_then(|l| list_item(l)).is_some_and(|(m, _, _)| std::mem::discriminant(&m) == std::mem::discriminant(&marker));
                if n > 0 && on {
                    lazy.extend(lines[j..j + n].iter().map(|l| l.trim()));
                    j += n;
                }
            }
            while j < lines.len() {
                let l = lines[j];
                if l.trim().is_empty() {
                    if lines[j..].iter().find(|n| !n.trim().is_empty()).is_some_and(|n| indent_of(n) > ind && indent_of(n) >= col.min(ind + 4)) {
                        sub.push(l);
                        j += 1;
                        continue;
                    }
                    break;
                }
                if indent_of(l) <= ind {
                    break;
                }
                sub.push(l);
                j += 1;
            }
            let base = sub.iter().filter(|l| !l.trim().is_empty()).map(|l| indent_of(l)).min().unwrap_or(col).min(col.max(4));
            let sub: Vec<&str> = sub.into_iter().map(|l| dedent(l, base)).collect();
            let (kind, text) = match item_todo(content) {
                Some((done, rest)) => (BlockKind::Todo { done }, rest),
                None => match marker {
                    Marker::Bullet => (BlockKind::Bullet, content),
                    Marker::Ordered(n) => {
                        let after = matches!(out.last().map(|b| &b.kind), Some(BlockKind::Ordered { .. }));
                        let cont = last_list && after;
                        (BlockKind::Ordered { seq: (!cont && (n != 1 || after)).then_some(n) }, content)
                    }
                },
            };
            let sole = off.file.then(|| image_line(text.trim()).map(|(a, s)| { let (a, w) = alt_width(a); (md_inline(a).text, s.to_string(), w, None, None) }).or_else(|| html_image_line(text.trim()))).flatten();
            let mut children = match sole.clone() {
                Some((alt, src, width, share, side)) => {
                    let caption = (off.alt && !alt.is_empty()).then_some(alt);
                    let mut img = Block::new(BlockKind::Image { src_kind: "src".into(), src, width, height: None, caption, crop: None, share }, RichText::default());
                    img.align = side.unwrap_or(crate::model::Align::Center);
                    vec![img]
                }
                None => vec![],
            };
            children.extend(lazy.iter().map(|l| Block::new(BlockKind::Text, md_inline(&tabs(l)))));
            children.extend(md_blocks(&sub, off, None));
            let words = if sole.is_some() { "" } else { text.trim() };
            out.push(Block::new(kind, md_inline(words)).with_children(children));
            last_list = true;
            i = j;
            continue;
        }
        last_list = false;
        if let Some((done, rest)) = todo_prefix(body).filter(|_| !off.todo) {
            out.push(Block::new(BlockKind::Todo { done }, md_inline(rest.trim())));
            i += 1;
            continue;
        }
        let hashes = body.chars().take_while(|&c| c == '#' || c == '＃').count();
        let hlen: usize = body.chars().take(hashes).map(char::len_utf8).sum();
        let empty = body.len() == hashes && !body.contains('＃');
        if (1..=if off.file { 6 } else { 9 }).contains(&hashes) && (body[hlen..].starts_with([' ', '\t']) || empty) {
            let t = body[hlen..].trim();
            let words = t.trim_end_matches(['#', '＃']);
            let t = if words.len() < t.len() && (words.is_empty() || words.ends_with([' ', '\t'])) { words.trim_end() } else { t };
            let rt = md_inline(t);
            if !off.file && rt.text.contains('\n') {
                let mut at = 0;
                let mut headed = false;
                for part in rt.text.split('\n') {
                    let slice = rt.slice(at..at + part.len());
                    at += part.len() + 1;
                    if !headed {
                        out.push(Block::new(BlockKind::Heading { level: hashes as u8, seq_auto: false }, slice));
                        headed = true;
                    } else if !slice.text.trim().is_empty() {
                        out.push(Block::new(BlockKind::Text, slice));
                    }
                }
            } else {
                out.push(Block::new(BlockKind::Heading { level: hashes as u8, seq_auto: false }, rt));
            }
            i += 1;
            continue;
        }
        if divider(body) && !off.code_divider {
            out.push(Block::new(BlockKind::Divider, RichText::default()));
            i += 1;
            continue;
        }
        if quote_line(body).is_some() && !off.quote {
            let mut sub = vec![];
            while i < lines.len() {
                let Some(r) = quote_line(lines[i].trim()) else {
                    let l = lines[i];
                    let lazy = off.file && sub.last().is_some_and(|s: &&str| !s.trim().is_empty()) && !l.trim().is_empty() && list_item(l).is_none()
                        && fence(l).is_none() && !divider(l) && !l.trim_start().starts_with(['#', '|']) && indent_of(l) < 4;
                    if !lazy { break }
                    sub.push(l.trim());
                    i += 1;
                    continue;
                };
                sub.push(r);
                i += 1;
            }
            if let Some(b) = md_callout(&sub, off) { out.push(b); continue; }
            let kids = md_blocks(&sub, Off { quote: !off.file, ..off }, None);
            if !kids.is_empty() {
                out.push(Block::new(BlockKind::Quote, RichText::default()).with_children(kids));
            }
            continue;
        }
        if let Some((t, n)) = pipe_table(&lines[i..]) {
            out.push(t);
            i += n;
            continue;
        }
        if off.file && let Some((alt, src, width, share, side)) = image_line(body).map(|(a, s)| { let (a, w) = alt_width(a); (md_inline(a).text, s.to_string(), w, None, None) }).or_else(|| html_image_line(body)).or_else(|| ref_image_line(body).map(|(a, s, w)| (a, s, w, None, None))) {
            let caption = (off.alt && !alt.is_empty()).then_some(alt);
            let mut b = Block::new(
                BlockKind::Image { src_kind: "src".into(), src, width, height: None, caption, crop: None, share },
                RichText::default(),
            );
            b.align = side.unwrap_or(crate::model::Align::Center);
            out.push(b);
            i += 1;
            continue;
        }
        let line = line.trim_end();
        let goes_on = |l: &&str| matches!(&md_blocks(&[*l], off, None)[..], [b] if b.kind == BlockKind::Text);
        let line = if off.file && escaped(line.as_bytes(), line.len()) && lines.get(i + 1).is_some_and(goes_on) { line[..line.len() - 1].trim_end() } else { line };
        out.push(Block::new(BlockKind::Text, md_inline(&if off.file { line.to_string() } else { tabs(line) })));
        i += 1;
    }
    out
}

fn next_is_plain_text(lines: &[&str], j: usize, off: Off) -> bool {
    let Some(&line) = lines.get(j) else { return false };
    let body = line.trim();
    if body.is_empty() || body == crate::markdown::BLANK { return false }
    if let Some((label, _)) = link_def(line) && REFS.with(|r| r.borrow().contains_key(&label)) { return false }
    if display_math(&lines[j..]).is_some() || (!off.code_divider && fence(line).is_some()) { return false }
    if html_block_len(&lines[j..], false).is_some_and(|n| !(n == 1 && html_image_line(body).is_some())) { return false }
    if list_item(line).is_some() || empty_item(line).is_some() || (!off.todo && todo_prefix(body).is_some()) { return false }
    let hashes = body.chars().take_while(|&c| c == '#' || c == '＃').count();
    let hlen: usize = body.chars().take(hashes).map(char::len_utf8).sum();
    let empty_h = body.len() == hashes && !body.contains('＃');
    if (1..=6).contains(&hashes) && (body[hlen..].starts_with([' ', '\t']) || empty_h) { return false }
    if (!off.code_divider && divider(body)) || (!off.quote && quote_line(body).is_some()) || pipe_table(&lines[j..]).is_some() { return false }
    if image_line(body).is_some() || html_image_line(body).is_some() || ref_image_line(body).is_some() { return false }
    true
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum HtmlEnd { At(&'static str), Blank }

const HTML_BLOCK_TAGS: &[&str] = &["address", "article", "aside", "base", "basefont", "blockquote", "body", "caption", "center", "col", "colgroup", "dd",
    "details", "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4",
    "h5", "h6", "head", "header", "hr", "html", "iframe", "legend", "li", "link", "main", "menu", "menuitem", "nav", "noframes", "ol", "optgroup",
    "option", "p", "param", "search", "section", "summary", "table", "tbody", "td", "tfoot", "th", "thead", "title", "tr", "track", "ul"];

fn html_block_start(line: &str, para: bool) -> Option<HtmlEnd> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 { return None }
    let lower = t.get(..t.len().min(12)).map(str::to_ascii_lowercase).unwrap_or_default();
    if line.len() == t.len() && esm_line(t) { return Some(HtmlEnd::Blank) }
    if !t.starts_with('<') { return None }
    let after = |n: usize| t[n..].chars().next().is_none_or(|c| c.is_whitespace() || c == '>');
    for (open, close) in [("<script", "</script>"), ("<pre", "</pre>"), ("<style", "</style>"), ("<textarea", "</textarea>")] {
        if lower.starts_with(open) && after(open.len()) { return Some(HtmlEnd::At(close)) }
    }
    if t.starts_with("<!--") { return Some(HtmlEnd::At("-->")) }
    if t.starts_with("<?") { return Some(HtmlEnd::At("?>")) }
    if t.starts_with("<![CDATA[") { return Some(HtmlEnd::At("]]>")) }
    if t.starts_with("<!") && t[2..].starts_with(|c: char| c.is_ascii_alphabetic()) { return Some(HtmlEnd::At(">")) }
    let name_at = if t.starts_with("</") { 2 } else { 1 };
    let name: String = t[name_at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let ends = |rest: &str| rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace()) || rest.starts_with('>') || rest.starts_with("/>");
    if !name.is_empty() && HTML_BLOCK_TAGS.contains(&name.to_ascii_lowercase().as_str()) && ends(&t[name_at + name.len()..]) { return Some(HtmlEnd::Blank) }
    if t[name_at..].starts_with(|c: char| c.is_ascii_uppercase()) || t.starts_with("<>") || t.starts_with("</>") { return Some(HtmlEnd::Blank) }
    let n = inline_html(t).filter(|_| !para && !t.starts_with("<!"))?;
    let raw = ["script", "style", "pre", "textarea"].contains(&name.to_ascii_lowercase().as_str());
    (t[n..].trim().is_empty() && !raw).then_some(HtmlEnd::Blank)
}

fn esm_line(t: &str) -> bool {
    static ESM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(
        r#"^(?:import\s+(?:[\w$*{},\s]+?\s+from\s+)?(?:'[^'
]+'|"[^"
]+")\s*;?\s*$|export\s+(?:default|const|let|var|function|class|async)|export\s*[{*])"#).unwrap());
    ESM.is_match(t)
}

fn html_block_len(lines: &[&str], para: bool) -> Option<usize> {
    match html_block_start(lines.first()?, para)? {
        HtmlEnd::At(end) => {
            let found = lines.iter().position(|l| l.to_ascii_lowercase().contains(end));
            Some(found.map_or(lines.len(), |k| k + 1))
        }
        HtmlEnd::Blank => Some(lines.iter().position(|l| l.trim().is_empty()).unwrap_or(lines.len())),
    }
}

pub fn reads_as_html_block(text: &str) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();
    !text.trim().is_empty() && html_block_len(&lines, false) == Some(lines.len()) && !(lines.len() == 1 && html_image_line(text.trim()).is_some())
}

pub fn hold_html_start(line: &str) -> Option<String> {
    let t = line.trim_start_matches(' ');
    let lead = line.len() - t.len();
    if html_block_start(line, false).is_none() && html_image_line(t.trim_end()).is_none() { return None }
    if t.starts_with('<') { return Some(format!("{}\\{t}", &line[..lead])) }
    let c = t.chars().next()?;
    Some(format!("{}&#{};{}", &line[..lead], c as u32, &t[c.len_utf8()..]))
}

pub fn inline_html(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.first() != Some(&b'<') { return None }
    if let Some(r) = s.strip_prefix("<!--") { return r.find("-->").map(|k| 4 + k + 3).filter(|_| !r.starts_with('>') && !r.starts_with("->")) }
    let name = |k: usize| -> usize {
        if !b.get(k).is_some_and(u8::is_ascii_alphabetic) { return 0 }
        b[k..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'-').count()
    };
    if s.starts_with("</") {
        let n = name(2);
        if n == 0 { return None }
        let mut k = 2 + n;
        while b.get(k).is_some_and(u8::is_ascii_whitespace) { k += 1 }
        return (b.get(k) == Some(&b'>')).then_some(k + 1);
    }
    let n = name(1);
    if n == 0 { return None }
    let mut k = 1 + n;
    loop {
        let ws = b[k..].iter().take_while(|c| c.is_ascii_whitespace()).count();
        let at = k + ws;
        match b.get(at) {
            Some(b'>') => return Some(at + 1),
            Some(b'/') if b.get(at + 1) == Some(&b'>') => return Some(at + 2),
            Some(c) if ws > 0 && (c.is_ascii_alphabetic() || *c == b'_' || *c == b':') => {
                k = at + b[at..].iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b':' | b'-')).count();
                let ws2 = b[k..].iter().take_while(|c| c.is_ascii_whitespace()).count();
                if b.get(k + ws2) == Some(&b'=') {
                    k += ws2 + 1;
                    k += b[k..].iter().take_while(|c| c.is_ascii_whitespace()).count();
                    match b.get(k) {
                        Some(&q @ (b'"' | b'\'')) => k += 1 + b[k + 1..].iter().position(|&c| c == q)? + 1,
                        Some(_) => {
                            let v = b[k..].iter().take_while(|c| !c.is_ascii_whitespace() && !matches!(c, b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')).count();
                            if v == 0 { return None }
                            k += v;
                        }
                        None => return None,
                    }
                }
            }
            _ => return None,
        }
    }
}

fn ref_image_line(s: &str) -> Option<(String, String, Option<f32>)> {
    let r = s.strip_prefix('!')?;
    let (alt, src, _) = ref_link_at(r).filter(|l| l.2 == r.len())?;
    let (alt, width) = alt_width(alt);
    Some((md_inline(alt).text, src, width))
}

fn image_line(s: &str) -> Option<(&str, &str)> {
    let rest = s.strip_prefix("![")?;
    let at = rest.match_indices("](").map(|(k, _)| k).find(|&k| !escaped(rest.as_bytes(), k))?;
    let (alt, tail) = (&rest[..at], &rest[at + 1..]);
    let (src, used) = link_parens(tail)?;
    (!src.is_empty() && used == tail.len()).then_some((alt, src))
}

pub fn alt_width(alt: &str) -> (&str, Option<f32>) {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some((a, size)) = alt.rsplit_once('|') else { return (alt, None) };
    let (w, h) = size.split_once('x').map_or((size, None), |(w, h)| (w, Some(h)));
    if !digits(w) || h.is_some_and(|h| !digits(h)) { return (alt, None) }
    (a.trim_end(), w.parse::<f32>().ok().filter(|w| *w > 0.))
}

fn html_image_line(s: &str) -> Option<(String, String, Option<f32>, Option<f32>, Option<crate::model::Align>)> {
    if !s.get(..4)?.eq_ignore_ascii_case("<img") || !s.ends_with('>') { return None; }
    let dom = html5ever::parse_document(RcDom::default(), Default::default()).from_utf8().read_from(&mut s.as_bytes()).ok()?;
    let body = find(&dom.document, "body")?;
    let kids = body.children.borrow();
    let [img] = &kids[..] else { return None };
    if tag(img).as_deref() != Some("img") { return None; }
    let src = attr(img, "src")?.trim().to_string();
    use crate::model::Align;
    let side = attr(img, "align").and_then(|a| match a.trim().to_ascii_lowercase().as_str() { "left" => Some(Align::Left), "right" => Some(Align::Right), "center" | "middle" => Some(Align::Center), _ => None });
    (!src.is_empty()).then(|| (attr(img, "alt").unwrap_or_default().trim().to_string(), src, width_px(img), width_share(img), side))
}

fn width_share(n: &Handle) -> Option<f32> {
    let v = attr(n, "width")?;
    v.trim().strip_suffix('%')?.trim().parse::<f32>().ok().map(|p| p / 100.).filter(|r| *r > 0. && *r <= 1.)
}

fn alert_style(ty: &str) -> (&'static str, &'static str) {
    match ty.to_ascii_lowercase().as_str() {
        "note" | "info" | "todo" => ("ℹ️", "blue"),
        "abstract" | "summary" | "tldr" | "example" => ("📝", "purple"),
        "tip" | "hint" => ("💡", "green"),
        "success" | "check" | "done" => ("✅", "green"),
        "important" => ("❗", "purple"),
        "question" | "help" | "faq" => ("❓", "yellow"),
        "warning" | "attention" => ("⚠️", "yellow"),
        "caution" | "danger" | "error" | "failure" | "fail" | "missing" | "bug" => ("🚫", "red"),
        "quote" | "cite" => ("💬", "gray"),
        _ => ("💡", "orange"),
    }
}

fn html_alert(n: &Handle, ctx: &Ctx) -> Option<Block> {
    let class = attr(n, "class")?;
    let ty = class.split_whitespace().find_map(|c| c.strip_prefix("markdown-alert-")).filter(|t| *t != "title")?;
    let (emoji, hue) = alert_style(ty);
    let mut kids = vec![];
    let mut para = RichText::default();
    for c in n.children.borrow().iter() {
        if has_own_class(c, "markdown-alert-title") { continue }
        node(c, ctx, &mut kids, &mut para);
    }
    flush(&mut para, ctx, &mut kids);
    if kids.is_empty() { kids.push(Block::text("")); }
    let kind = BlockKind::Callout { emoji: emoji.into(), bg: Some(ColorName(format!("light-{hue}"))), border: Some(ColorName(hue.into())), text_color: None, md: None };
    Some(Block::new(kind, RichText::default()).with_children(kids))
}

fn md_callout(lines: &[&str], off: Off) -> Option<Block> {
    let first = lines.first()?.trim_start();
    let (emoji, hue, title, rest, md) = if let Some(r) = first.strip_prefix("[!") {
        let (ty, after) = r.split_once(']')?;
        if ty.is_empty() || ty.ends_with('-') || !ty.chars().all(|c| c.is_ascii_alphabetic() || c == '-') { return None; }
        let (emoji, hue) = alert_style(ty);
        let fold = after.chars().next().filter(|c| matches!(c, '+' | '-'));
        let title = after[fold.map_or(0, char::len_utf8)..].trim();
        (emoji.to_string(), hue, (!title.is_empty()).then(|| title.to_string()), lines[1..].to_vec(), Some(format!("{ty}{}", fold.map(String::from).unwrap_or_default())))
    } else {
        let (e, body) = first.split_once(' ')?;
        if !crate::emoji::is_emoji(e) { return None; }
        let mut rest = lines.to_vec();
        rest[0] = body;
        (e.to_string(), "orange", None, rest, None)
    };
    let mut kids = md_blocks(&rest, Off { quote: !off.file, ..off }, None);
    if let Some(t) = title {
        let mut t = md_inline(&t);
        let n = t.len();
        t.update_marks(0..n, |m| m.bold = true);
        kids.insert(0, Block::new(BlockKind::Text, t));
    }
    if kids.is_empty() { kids.push(Block::text("")); }
    let kind = BlockKind::Callout { emoji, bg: Some(ColorName(format!("light-{hue}"))), border: Some(ColorName(hue.into())), text_color: None, md };
    Some(Block::new(kind, RichText::default()).with_children(kids))
}

fn quote_line(s: &str) -> Option<&str> {
    if s == ">" {
        return Some("");
    }
    if let Some(r) = s.strip_prefix(['>', '\u{ff1e}']) {
        return Some(r.strip_prefix(' ').unwrap_or(r));
    }
    s.strip_prefix("》 ")
}

fn table_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix(['|', '\u{ff5c}']).unwrap_or(t);
    let t = t.strip_suffix(['|', '\u{ff5c}']).filter(|x| !x.ends_with('\\')).unwrap_or(t);
    let mut cells = vec![];
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') || chars.peek() == Some(&'\u{ff5c}') => {
                cur.push('|');
                chars.next();
            }
            '|' | '\u{ff5c}' => cells.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn table_cells_math(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix(['|', '\u{ff5c}']).unwrap_or(t);
    let t = t.strip_suffix(['|', '\u{ff5c}']).filter(|x| !x.ends_with('\\')).unwrap_or(t);
    let mut cells = vec![];
    let mut cur = String::new();
    let mut i = 0;
    while i < t.len() {
        let rest = &t[i..];
        let c = rest.chars().next().unwrap();
        let prev = t[..i].chars().next_back();
        if c == '\\' && let Some(next) = rest[1..].chars().next().filter(|&n| n == '|' || n == '\u{ff5c}') {
            cur.push('|');
            i += 1 + next.len_utf8();
            continue;
        }
        if c == '$' && let Some((n, end)) = math_at(prev, rest) {
            let span = &rest[..n * 2 + end];
            let mut sc = span.chars().peekable();
            while let Some(ch) = sc.next() {
                if ch == '\\' && matches!(sc.peek(), Some('|' | '\u{ff5c}')) {
                    cur.push('|');
                    sc.next();
                } else {
                    cur.push(ch);
                }
            }
            i += span.len();
            continue;
        }
        if c == '|' || c == '\u{ff5c}' {
            cells.push(std::mem::take(&mut cur).trim().to_string());
            i += c.len_utf8();
            continue;
        }
        cur.push(c);
        i += c.len_utf8();
    }
    cells.push(cur.trim().to_string());
    cells
}

fn table_row_cells(line: &str, ncols: usize) -> Vec<String> {
    let plain = table_cells(line);
    if plain.len() <= ncols {
        return plain;
    }
    let math = table_cells_math(line);
    if math.len() == ncols { math } else { plain }
}

pub(crate) fn pipe_table(lines: &[&str]) -> Option<(Block, usize)> {
    let head = lines.first()?;
    let sep = lines.get(1)?;
    if !head.contains(['|', '\u{ff5c}']) {
        return None;
    }
    let seps = table_cells(sep);
    let ok = |c: &String| {
        let c = c.trim_matches([':', '\u{ff1a}']);
        !c.is_empty() && c.chars().all(|x| x == '-' || x == '\u{ff0d}')
    };
    if !seps.iter().all(ok) || !sep.contains(['-', '\u{ff0d}']) {
        return None;
    }
    let header = table_row_cells(head, seps.len());
    let ncols = header.len();
    if ncols != seps.len() {
        return None;
    }
    let aligns: Vec<Align> = seps
        .iter()
        .map(|c| match (c.starts_with([':', '\u{ff1a}']), c.ends_with([':', '\u{ff1a}'])) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        })
        .collect();
    let mut n = 2;
    let mut rows = vec![header];
    while let Some(l) = lines.get(n) {
        if l.trim().is_empty() || !l.contains(['|', '\u{ff5c}']) {
            break;
        }
        rows.push(table_row_cells(l, ncols));
        n += 1;
    }
    let rows: Vec<Vec<TableCell>> = rows
        .into_iter()
        .map(|r| {
            (0..ncols)
                .map(|c| {
                    let mut blocks = cell_blocks(r.get(c).map_or("", String::as_str));
                    for b in &mut blocks { b.align = aligns[c]; }
                    TableCell { blocks, ..TableCell::empty() }
                })
                .collect()
        })
        .collect();
    let col_widths = pipe_table_widths(&rows, ncols);
    let mut t = Table { col_widths, header_rows: 1, header_col: false, caption: None, rows, nowrap: vec![] };
    t.repair();
    Some((Block::new(BlockKind::Table(t), RichText::default()), n))
}

fn cell_blocks(raw: &str) -> Vec<Block> {
    let mut lines = vec![];
    let (mut start, mut i) = (0, 0);
    while let Some(c) = raw[i..].chars().next() {
        let rest = &raw[i..];
        if c == '\\' && rest[1..].chars().next().is_some_and(|n| n.is_ascii_punctuation()) { i += 2; continue; }
        if c == '`' {
            let n = rest.bytes().take_while(|&b| b == b'`').count();
            i += find_run(&rest[n..], &rest[..n], b'`').map_or(n, |end| 2 * n + end);
            continue;
        }
        if let Some(t) = ["<br>", "<br/>", "<br />"].into_iter().find(|t| rest.get(..t.len()).is_some_and(|r| r.eq_ignore_ascii_case(t))) {
            lines.push(&raw[start..i]);
            i += t.len();
            start = i;
            continue;
        }
        i += c.len_utf8();
    }
    lines.push(&raw[start..]);
    fn todo(l: &str) -> Option<(bool, &str)> {
        let (done, rest) = match l.get(..3)? { "[ ]" => (false, &l[3..]), "[x]" | "[X]" => (true, &l[3..]), _ => return None };
        (rest.is_empty() || rest.starts_with(' ')).then(|| (done, rest.strip_prefix(' ').unwrap_or(rest)))
    }
    if !lines.iter().any(|l| todo(l).is_some()) { return vec![Block::new(BlockKind::Text, md_inline(raw))] }
    lines.into_iter().map(|l| match todo(l) {
        Some((done, rest)) => Block::new(BlockKind::Todo { done }, md_inline(rest)),
        None => Block::new(BlockKind::Text, md_inline(l)),
    }).collect()
}

pub fn rich_paste(html: Option<Vec<Block>>, text: Option<&str>, has_image: bool) -> Option<Vec<Block>> {
    let pictures = |b: &[Block]| b.iter().all(|b| matches!(b.kind, BlockKind::Image { .. }));
    let lost_math = |b: &[Block]| text.is_some_and(|t| tsv_table(t).is_none() && has_math_outside_code(t, b)) && !has_equation(b);
    match html {
        Some(b) if !b.is_empty() && !(has_image && pictures(&b)) && !lost_math(&b) => Some(b),
        _ if has_image => text.and_then(tsv_table).map(|t| vec![t]),
        _ => None,
    }
}

fn norm_code_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collect_html_code(blocks: &[Block], code_lines: &mut std::collections::HashSet<String>, inline_codes: &mut Vec<String>) {
    for b in blocks {
        if matches!(b.kind, BlockKind::Code { .. }) {
            for line in normalize_paste_newlines(&b.text.text).split('\n') {
                let norm = norm_code_line(line);
                if !norm.is_empty() {
                    code_lines.insert(norm);
                }
            }
        } else if b.kind.has_text() {
            for (r, m) in b.text.spans() {
                if m.code {
                    let s = &b.text.text[r];
                    if s.contains('$') {
                        inline_codes.push(s.to_string());
                    }
                }
            }
        }
        collect_html_code(&b.children, code_lines, inline_codes);
        if let BlockKind::Table(t) = &b.kind {
            for cell in t.rows.iter().flatten() {
                collect_html_code(&cell.blocks, code_lines, inline_codes);
            }
        }
    }
}

fn has_math_outside_code(text: &str, blocks: &[Block]) -> bool {
    let mut code_lines = std::collections::HashSet::new();
    let mut inline_codes = vec![];
    collect_html_code(blocks, &mut code_lines, &mut inline_codes);
    if code_lines.is_empty() && inline_codes.is_empty() {
        return has_math(text);
    }
    let mut dollar_code_lines: Vec<&str> = code_lines.iter().map(String::as_str).filter(|l| l.len() >= 2 && l.contains('$')).collect();
    dollar_code_lines.sort_by_key(|s| std::cmp::Reverse(s.len()));
    inline_codes.sort_by_key(|s| std::cmp::Reverse(s.len()));
    inline_codes.dedup();
    let text = normalize_paste_newlines(text);
    let mut filtered = Vec::new();
    for line in text.split('\n') {
        let norm = norm_code_line(line);
        let is_code_line = !norm.is_empty() && {
            code_lines.contains(&norm)
                || norm
                    .split_once(' ')
                    .is_some_and(|(num, rest)| num.bytes().all(|b| b.is_ascii_digit()) && code_lines.contains(rest))
        };
        if is_code_line {
            filtered.push(String::new());
            continue;
        }
        if !line.contains('$') || (inline_codes.is_empty() && dollar_code_lines.is_empty()) {
            filtered.push(line.to_string());
            continue;
        }
        let mut s = line.to_string();
        for code in &inline_codes {
            if s.contains(code.as_str()) {
                s = s.replace(code.as_str(), " ");
            }
        }
        if s.contains('$') && !dollar_code_lines.is_empty() {
            let mut ns = norm_code_line(&s);
            let mut stripped = false;
            for cl in &dollar_code_lines {
                if ns.contains(*cl) {
                    ns = ns.replace(*cl, " ");
                    stripped = true;
                }
            }
            if stripped {
                s = ns;
            }
        }
        filtered.push(s);
    }
    has_math(&filtered.join("\n"))
}

fn has_equation(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| {
        b.text.runs.iter().any(|r| r.marks.inline.as_ref().and_then(Inline::equation).is_some())
            || has_equation(&b.children)
            || matches!(&b.kind, BlockKind::Table(t) if t.rows.iter().flatten().any(|c| has_equation(&c.blocks)))
    })
}

pub fn tsv_table(text: &str) -> Option<Block> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.strip_suffix('\n').unwrap_or(&text);
    if !text.contains('\t') {
        return None;
    }
    let (mut rows, mut row, mut cell) = (vec![], vec![], String::new());
    let mut chars = text.chars().peekable();
    let mut start = true;
    while let Some(c) = chars.next() {
        match c {
            '"' if start => {
                while let Some(c) = chars.next() {
                    match c {
                        '"' if chars.peek() == Some(&'"') => { chars.next(); cell.push('"'); }
                        '"' => break,
                        c => cell.push(c),
                    }
                }
                start = false;
            }
            '\t' => { row.push(std::mem::take(&mut cell)); start = true; }
            '\n' => { row.push(std::mem::take(&mut cell)); rows.push(std::mem::take(&mut row)); start = true; }
            c => { cell.push(c); start = false; }
        }
    }
    row.push(cell);
    rows.push(row);
    let ncols = rows.iter().map(Vec::len).max()?;
    if ncols < 2 {
        return None;
    }
    let rows: Vec<Vec<TableCell>> = rows
        .into_iter()
        .map(|r| (0..ncols).map(|c| {
            let lines = r.get(c).map_or("", String::as_str).split('\n').map(|l| Block::new(BlockKind::Text, RichText::plain(l))).collect();
            TableCell { blocks: lines, ..TableCell::empty() }
        }).collect())
        .collect();
    let col_widths = pipe_table_widths(&rows, ncols);
    let mut t = Table { col_widths, header_rows: 0, header_col: false, caption: None, rows, nowrap: vec![] };
    t.repair();
    Some(Block::new(BlockKind::Table(t), RichText::default()))
}

pub(crate) fn pipe_table_widths(rows: &[Vec<TableCell>], ncols: usize) -> Vec<f32> {
    use unicode_width::UnicodeWidthStr;
    let mut widths = vec![Table::MIN_WIDTH; ncols];
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            for b in &cell.blocks {
                let text = b.text.plain_text();
                let units = text.lines().map(UnicodeWidthStr::width).max().unwrap_or(0);
                widths[c] = widths[c].max((units as f32 * 8. + 24.).clamp(Table::MIN_WIDTH, 480.));
            }
        }
    }
    let total: f32 = widths.iter().sum();
    let budget = 720f32.max(ncols as f32 * Table::DEFAULT_WIDTH);
    if total > budget {
        let min = ncols as f32 * Table::MIN_WIDTH;
        let scale = (budget - min) / (total - min);
        widths.iter_mut().for_each(|w| *w = (Table::MIN_WIDTH + (*w - Table::MIN_WIDTH) * scale).floor());
    }
    widths
}

fn is_boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace() || "，。；：！？、）】》”’".contains(c))
}

pub(crate) fn math_at(prev: Option<char>, rest: &str) -> Option<(usize, usize)> {
    if !math_boundary(prev) { return None }
    for delim in ["$$", "$"] {
        if !rest.starts_with(delim) || rest[delim.len()..].starts_with('$') {
            continue;
        }
        let body = &rest[delim.len()..];
        let Some(end) = body.match_indices(delim).map(|(k, _)| k).find(|&k| !escaped(body.as_bytes(), k)) else { continue };
        let inner = &body[..end];
        let after = body[end + delim.len()..].chars().next();
        let digit = delim == "$" && is_money(inner);
        let trailing_space = delim == "$" && inner.ends_with(char::is_whitespace);
        let after_ident_underscore = after == Some('_')
            && body[end + delim.len() + 1..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if digit || trailing_space || after_ident_underscore || inner.trim().is_empty() || inner.starts_with(char::is_whitespace) || !math_boundary(after) || after == Some('$') {
            continue;
        }
        return Some((delim.len(), end));
    }
    None
}

pub(crate) fn math_boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace() || c.is_ascii_punctuation() || !c.is_ascii())
}

fn is_latex_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "alpha" | "beta" | "gamma" | "delta" | "epsilon" | "varepsilon" | "zeta" | "eta" | "theta" | "vartheta"
            | "iota" | "kappa" | "lambda" | "mu" | "nu" | "xi" | "pi" | "varpi" | "rho" | "varrho"
            | "sigma" | "varsigma" | "tau" | "upsilon" | "phi" | "varphi" | "chi" | "psi" | "omega"
            | "Gamma" | "Delta" | "Theta" | "Lambda" | "Xi" | "Pi" | "Sigma" | "Upsilon" | "Phi" | "Psi" | "Omega"
            | "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" | "sqrt" | "root" | "over"
            | "atop" | "choose" | "begin" | "end" | "left" | "right" | "middle" | "big" | "Big" | "bigg" | "Bigg"
            | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl" | "biggr" | "Biggl" | "Biggr"
            | "langle" | "rangle" | "lfloor" | "rfloor" | "lceil" | "rceil" | "lvert" | "rvert" | "lVert" | "rVert"
            | "vert" | "Vert" | "backslash" | "substack" | "stackrel" | "overset" | "underset" | "limits" | "nolimits"
            | "tag" | "notag" | "nonumber" | "label" | "ref" | "eqref" | "phantom" | "hphantom" | "vphantom" | "smash"
            | "cancel" | "bcancel" | "xcancel" | "sout" | "boxed" | "color" | "textcolor" | "colorbox" | "fcolorbox"
            | "rule" | "raisebox"
            | "sum" | "prod" | "coprod" | "int" | "iint" | "iiint" | "oint" | "oiint" | "bigcup" | "bigcap"
            | "bigsqcup" | "bigvee" | "bigwedge" | "bigoplus" | "bigotimes" | "bigodot" | "biguplus"
            | "lim" | "limsup" | "liminf" | "sup" | "inf" | "max" | "min" | "arg" | "argmax" | "argmin"
            | "det" | "dim" | "exp" | "gcd" | "hom" | "ker" | "lg" | "ln" | "log" | "Pr" | "deg"
            | "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan"
            | "sinh" | "cosh" | "tanh" | "coth"
            | "partial" | "nabla" | "infty" | "forall" | "exists" | "nexists" | "emptyset" | "varnothing"
            | "aleph" | "hbar" | "ell" | "wp" | "Re" | "Im" | "imath" | "jmath" | "top" | "bot" | "neg" | "lnot"
            | "flat" | "natural" | "sharp" | "angle" | "measuredangle" | "triangle" | "square" | "Diamond" | "lozenge"
            | "star" | "dagger" | "ddagger" | "copyright" | "pounds" | "degree"
            | "times" | "div" | "cdot" | "cdots" | "ldots" | "vdots" | "ddots" | "dots" | "pm" | "mp"
            | "ast" | "circ" | "bullet" | "oplus" | "ominus" | "otimes" | "oslash" | "odot"
            | "cap" | "cup" | "sqcap" | "sqcup" | "vee" | "wedge" | "setminus" | "wr" | "diamond"
            | "bigtriangleup" | "bigtriangledown" | "triangleleft" | "triangleright" | "lhd" | "rhd" | "unlhd" | "unrhd"
            | "amalg" | "bmod" | "pmod" | "pod" | "mod"
            | "leq" | "le" | "geq" | "ge" | "neq" | "ne" | "equiv" | "approx" | "cong" | "sim" | "simeq" | "asymp"
            | "propto" | "ll" | "gg" | "subset" | "supset" | "subseteq" | "supseteq" | "nsubseteq" | "nsupseteq"
            | "subsetneq" | "supsetneq" | "sqsubset" | "sqsupset" | "sqsubseteq" | "sqsupseteq"
            | "in" | "ni" | "notin" | "owns" | "mid" | "nmid" | "parallel" | "nparallel" | "perp"
            | "vdash" | "dashv" | "models" | "vDash" | "Vdash" | "prec" | "succ" | "preceq" | "succeq"
            | "bowtie" | "Join" | "smile" | "frown" | "doteq" | "triangleq" | "coloneqq" | "eqqcolon"
            | "iff" | "implies" | "impliedby" | "land" | "lor" | "not"
            | "to" | "gets" | "rightarrow" | "leftarrow" | "leftrightarrow" | "Rightarrow" | "Leftarrow" | "Leftrightarrow"
            | "longrightarrow" | "longleftarrow" | "longleftrightarrow" | "Longrightarrow" | "Longleftarrow" | "Longleftrightarrow"
            | "uparrow" | "downarrow" | "updownarrow" | "Uparrow" | "Downarrow" | "Updownarrow"
            | "mapsto" | "longmapsto" | "hookrightarrow" | "hookleftarrow" | "nearrow" | "searrow" | "swarrow" | "nwarrow"
            | "rightharpoonup" | "rightharpoondown" | "leftharpoonup" | "leftharpoondown" | "rightleftharpoons"
            | "xrightarrow" | "xleftarrow" | "xleftrightarrow"
            | "text" | "textrm" | "textbf" | "textit" | "texttt" | "textsf" | "textsc" | "textnormal" | "mbox" | "hbox"
            | "mathrm" | "mathbf" | "mathit" | "mathsf" | "mathtt" | "mathbb" | "mathcal" | "mathfrak" | "mathscr"
            | "boldsymbol" | "bm" | "rm" | "bf" | "it" | "sf" | "tt" | "cal" | "frak" | "Bbb" | "operatorname"
            | "hat" | "widehat" | "check" | "tilde" | "widetilde" | "acute" | "grave" | "dot" | "ddot" | "breve"
            | "bar" | "vec" | "overline" | "underline" | "overbrace" | "underbrace"
            | "overleftarrow" | "overrightarrow" | "overleftrightarrow" | "underleftarrow" | "underrightarrow" | "underleftrightarrow"
            | "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle"
            | "tiny" | "scriptsize" | "footnotesize" | "small" | "normalsize" | "large" | "Large" | "LARGE" | "huge" | "Huge"
            | "quad" | "qquad" | "enspace" | "thinspace" | "medspace" | "thickspace" | "negthinspace"
            | "hspace" | "vspace" | "kern" | "mkern" | "hline" | "hdashline" | "cline" | "multicolumn" | "arraystretch"
            | "newline" | "cr"
    )
}

pub fn markdown_equation_source(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let mut run = 1;
            while i + run < bytes.len() && bytes[i + run] == b'\\' {
                run += 1;
            }
            if run == 1 && bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
                return src.to_string();
            }
            i += run;
        } else {
            i += 1;
        }
    }
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if bytes[i] == b'\\' {
            let mut run = 1;
            while i + run < bytes.len() && bytes[i + run] == b'\\' {
                run += 1;
            }
            if run == 2 {
                let mut cmd_end = i + 2;
                while cmd_end < bytes.len() && bytes[cmd_end].is_ascii_alphabetic() {
                    cmd_end += 1;
                }
                if cmd_end > i + 2 && is_latex_command(&src[i + 2..cmd_end]) {
                    out.push('\\');
                } else {
                    out.push_str(&src[i..i + run]);
                }
            } else {
                out.push_str(&src[i..i + run]);
            }
            i += run;
        } else {
            let c = src[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

pub fn is_money(inner: &str) -> bool {
    inner.starts_with(|c: char| c.is_ascii_digit()) && !is_numeric_math(inner) && inner.ends_with(char::is_whitespace)
}

pub fn is_numeric_math(src: &str) -> bool {
    src.contains('\\') || src.contains('=') || src.contains('+') || src.contains('/') || src.contains("×") || src.contains("÷")
}

pub(crate) fn char_ref(s: &str) -> Option<(char, usize)> {
    let body = s.strip_prefix("&#")?;
    let (hex, digits) = match body.strip_prefix(['x', 'X']) { Some(h) => (true, h), None => (false, body) };
    let n = digits.bytes().take_while(|b| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }).count();
    if n == 0 || n > if hex { 6 } else { 7 } || digits.as_bytes().get(n) != Some(&b';') { return None; }
    let ch = char::from_u32(u32::from_str_radix(&digits[..n], if hex { 16 } else { 10 }).ok()?).filter(|&c| c != '\0')?;
    Some((ch, s.len() - digits.len() + n + 1))
}

pub fn md_inline(s: &str) -> RichText {
    let mut out = RichText::default();
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut RichText| {
        if !plain.is_empty() {
            out.push(plain, Marks::default());
            plain.clear();
        }
    };
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        let prev = s[..i].chars().next_back();
        if c == '\\' && let Some(next) = rest[1..].chars().next().filter(char::is_ascii_punctuation) {
            plain.push(next);
            i += 1 + next.len_utf8();
            continue;
        }
        if c == '<' && let Some(t) = ["<br>", "<br/>", "<br />"].into_iter().find(|t| rest.get(..t.len()).is_some_and(|r| r.eq_ignore_ascii_case(t))) {
            plain.push('\n');
            i += t.len();
            continue;
        }
        if c == '&' && let Some((ch, n)) = char_ref(rest) {
            plain.push(ch);
            i += n;
            continue;
        }
        if c == '`' {
            let n = rest.bytes().take_while(|&b| b == b'`').count();
            let delim = &rest[..n];
            if let Some(end) = find_run(&rest[n..], delim, b'`') {
                let inner = &rest[n..n + end];
                let inner = if inner.len() > 2 && inner.starts_with(' ') && inner.ends_with(' ') { &inner[1..inner.len() - 1] } else { inner };
                if !inner.is_empty() {
                    flush(&mut plain, &mut out);
                    out.push(inner, Marks { code: true, ..Marks::default() });
                    i += n + end + n;
                    continue;
                }
            }
            plain.push_str(delim);
            i += n;
            continue;
        }
        if c == '$' && let Some((n, end)) = math_at(prev, rest) {
            flush(&mut plain, &mut out);
            out.push(crate::editor::core::EQUATION, Marks { inline: Some(crate::docxml::to_inline(InlineKind::Equation(markdown_equation_source(&rest[n..n + end])))), ..Marks::default() });
            i += n * 2 + end;
            continue;
        }
        if let Some(body) = rest.strip_prefix("![[") && let Some((inner, _)) = body.split_once("]]")
            && !inner.contains(['[', ']', '\n']) {
            let end = inner.len() + 5;
            plain.push_str(&rest[..end]);
            i += end;
            continue;
        }
        if c == '[' && prev != Some('!') && let Some((id, n)) = footnote_ref(rest) && !(i == 0 && rest[n..].starts_with(':')) && !rest[n..].starts_with('(') {
            flush(&mut plain, &mut out);
            out.push(crate::editor::core::EQUATION, Marks { inline: Some(crate::docxml::to_inline(InlineKind::Footnote(id.to_string()))), ..Marks::default() });
            i += n;
            continue;
        }
        if c == '[' && prev != Some('!') && let Some((inside, _)) = rest.strip_prefix("[[").and_then(|s| s.split_once("]]"))
            && !inside.contains(['[', ']', '\n']) {
            let (target, label) = inside.split_once('|').unwrap_or((inside, inside));
            if !target.trim().is_empty() && !label.is_empty() {
                flush(&mut plain, &mut out);
                out.push(label, Marks { link: Some(format!("ohmynote-wiki:{inside}")), ..Default::default() });
                i += inside.len() + 4;
                continue;
            }
        }
        if c == '!' && rest.starts_with("![") && let Some(used) = link_at(&rest[1..]).map(|l| l.2).or_else(|| ref_link_at(&rest[1..]).map(|l| l.2)) {
            plain.push_str(&rest[..used + 1]);
            i += used + 1;
            continue;
        }
        if c == '[' {
            let open = 0;
            if let Some((label, url, used)) = link_at(&rest[open..]) {
                flush(&mut plain, &mut out);
                let mut t = md_inline(label);
                if t.is_empty() {
                    t = RichText::plain(url);
                }
                let len = t.len();
                t.update_marks(0..len, |m| m.link = Some(url.to_string()));
                out.append(&t);
                i += open + used;
                continue;
            }
            if let Some((label, url, used)) = ref_link_at(rest) {
                flush(&mut plain, &mut out);
                let mut t = md_inline(label);
                if t.is_empty() { t = RichText::plain(&url); }
                let len = t.len();
                t.update_marks(0..len, |m| m.link = Some(url.clone()));
                out.append(&t);
                i += used;
                continue;
            }
        }
        if c == '\u{3010}' && let Some((label, url, used)) = cjk_link_at(rest) {
            flush(&mut plain, &mut out);
            let mut t = md_inline(label);
            if t.is_empty() {
                t = RichText::plain(url);
            }
            let len = t.len();
            t.update_marks(0..len, |m| m.link = Some(url.to_string()));
            out.append(&t);
            i += used;
            continue;
        }
        if (c == 'h' || c == 'w') && !prev.is_some_and(|p| p.is_alphanumeric())
            && let Some(n) = bare_url(rest) {
            let url = &rest[..n];
            flush(&mut plain, &mut out);
            let href = if url.starts_with("www.") { format!("https://{url}") } else { url.to_string() };
            out.push(url, Marks { link: Some(href), ..Marks::default() });
            i += n;
            continue;
        }
        if let Some(body) = rest.strip_prefix("<u>") && let Some(end) = find_u_close(body).filter(|&e| e > 0) {
            flush(&mut plain, &mut out);
            let mut t = md_inline(&body[..end]);
            let len = t.len();
            t.update_marks(0..len, |m| m.underline = true);
            out.append(&t);
            i += 3 + end + 4;
            continue;
        }
        if c == '＊' {
            let n = rest.chars().take_while(|&x| x == '＊').count();
            let run = &rest[..n * 3];
            if n <= 3 && let Some(end) = find_wide_run(&rest[run.len()..], run) {
                let inner = &rest[run.len()..run.len() + end];
                if !inner.starts_with(char::is_whitespace) && !inner.ends_with(char::is_whitespace) {
                    flush(&mut plain, &mut out);
                    let mut t = md_inline(inner);
                    let len = t.len();
                    t.update_marks(0..len, |m| { m.bold |= n != 1; m.italic |= n != 2; });
                    out.append(&t);
                    i += run.len() * 2 + end;
                    continue;
                }
            }
            plain.push_str(run);
            i += run.len();
            continue;
        }
        if matches!(c, '*' | '_' | '~') {
            let n = rest.bytes().take_while(|&b| b == c as u8).count();
            let run = &rest[..n];
            let rule: Option<fn(&mut Marks)> = match (c, n) {
                ('*' | '_', 3) => Some(|m| {
                    m.bold = true;
                    m.italic = true
                }),
                ('*' | '_', 2) => Some(|m| m.bold = true),
                ('*' | '_', 1) => Some(|m| m.italic = true),
                ('~', 2) => Some(|m| m.strike = true),
                ('~', 1) if !FILE.with(|f| f.get()) => Some(|m| m.underline = true),
                _ => None,
            };
            let bounded = c == '_' || (c == '~' && n == 1);
            if let Some(set) = rule
                && (!bounded || is_boundary(prev))
                && let Some(end) = if bounded { find_run(&rest[n..], run, c as u8) } else { find_closer(&rest[n..], run, c as u8) }
            {
                let inner = &rest[n..n + end];
                let after = rest[n + end + n..].chars().next();
                if !inner.starts_with(char::is_whitespace) && !inner.ends_with(char::is_whitespace) && (!bounded || is_boundary(after)) {
                    flush(&mut plain, &mut out);
                    let mut t = md_inline(inner);
                    let len = t.len();
                    t.update_marks(0..len, set);
                    out.append(&t);
                    i += n + end + n;
                    continue;
                }
            }
            plain.push_str(run);
            i += n;
            continue;
        }
        plain.push(c);
        i += c.len_utf8();
    }
    flush(&mut plain, &mut out);
    out
}

pub fn footnote_ref(s: &str) -> Option<(&str, usize)> {
    let body = s.strip_prefix("[^")?;
    let end = body.find(']')?;
    let id = &body[..end];
    (!id.is_empty() && !id.contains(|c: char| c.is_whitespace() || matches!(c, '[' | '^' | '\\'))).then_some((id, end + 3))
}

pub fn footnote_def(s: &str) -> Option<&str> {
    footnote_ref(s).filter(|(_, n)| s[*n..].starts_with(':')).map(|(id, _)| id)
}

fn find_u_close(s: &str) -> Option<usize> {
    let mut depth = 0;
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('\\') && rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) { i += 2; continue; }
        if rest.starts_with('`') {
            let n = rest.bytes().take_while(|&b| b == b'`').count();
            i += find_run(&rest[n..], &rest[..n], b'`').map_or(n, |end| n + end + n);
            continue;
        }
        if rest.starts_with("<u>") { depth += 1; i += 3; continue; }
        if rest.starts_with("</u>") {
            if depth == 0 { return Some(i); }
            depth -= 1;
            i += 4;
            continue;
        }
        i += rest.chars().next().unwrap().len_utf8();
    }
    None
}

fn find_wide_run(s: &str, delim: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(k) = s[from..].find(delim) {
        let at = from + k;
        if at > 0 && !s[..at].ends_with('＊') && !s[at + delim.len()..].starts_with('＊') { return Some(at); }
        from = at + delim.len();
    }
    None
}

fn find_run(s: &str, delim: &str, ch: u8) -> Option<usize> {
    let b = s.as_bytes();
    let mut from = 0;
    while let Some(at) = next_delim(s, from, delim) {
        let literal = |i: usize| ch != b'`' && escaped(b, i);
        if literal(at) { from = at + 1; continue }
        let before_ok = at == 0 || b[at - 1] != ch || literal(at - 1);
        let after_ok = b.get(at + delim.len()) != Some(&ch);
        if at > 0 && before_ok && after_ok {
            return Some(at);
        }
        from = at + delim.len().max(1);
        while b.get(from) == Some(&ch) {
            from += 1;
        }
    }
    None
}

fn next_delim(s: &str, mut from: usize, delim: &str) -> Option<usize> {
    let b = s.as_bytes();
    loop {
        let at = from + s.get(from..)?.find(delim)?;
        let tick = if delim.starts_with('`') { None } else { s[from..at].match_indices('`').map(|(k, _)| from + k).find(|&k| !escaped(b, k)) };
        let Some(k) = tick else { return Some(at) };
        from = code_span_end(b, k);
    }
}

fn code_span_end(b: &[u8], at: usize) -> usize {
    let run = |at: usize| b[at..].iter().take_while(|&&x| x == b'`').count();
    let n = run(at);
    let mut j = at + n;
    while j < b.len() {
        if b[j] != b'`' { j += 1; continue }
        let m = run(j);
        if m == n { return j + m }
        j += m;
    }
    at + n
}

pub(crate) fn escaped(b: &[u8], at: usize) -> bool {
    b[..at].iter().rev().take_while(|&&c| c == b'\\').count() % 2 == 1
}

fn find_closer(s: &str, delim: &str, ch: u8) -> Option<usize> {
    let b = s.as_bytes();
    let n = delim.len();
    let mut from = 0;
    while let Some(at) = next_delim(s, from, delim) {
        if escaped(b, at) { from = at + 1; continue }
        let len = b[at..].iter().take_while(|&&x| x == ch).count();
        if at > 0 && (b[at - 1] != ch || escaped(b, at - 1)) {
            if len == n { return Some(at); }
            let opens = s[at + len..].chars().next().is_some_and(|c| !c.is_whitespace());
            if (1..=3).contains(&(len - n)) && opens && (!(n + len).is_multiple_of(3) || n.is_multiple_of(3) && len.is_multiple_of(3)) { return Some(at); }
        }
        from = at + len.max(1);
    }
    None
}

fn link_dest(s: &str) -> Option<(&str, usize)> {
    let b = s.as_bytes();
    if b.first() == Some(&b'<') {
        let mut k = 1;
        while k < b.len() {
            match b[k] {
                b'\n' | b'\r' => return None,
                b'<' if !escaped(b, k) => return None,
                b'>' if !escaped(b, k) => return Some((&s[1..k], k + 1)),
                _ => k += 1,
            }
        }
        return None;
    }
    let (mut k, mut depth) = (0, 0usize);
    while k < b.len() {
        let c = b[k];
        if c <= 0x20 || c == 0x7f { break }
        match c {
            b'(' if !escaped(b, k) => depth += 1,
            b')' if !escaped(b, k) => {
                if depth == 0 { break }
                depth -= 1;
            }
            _ => {}
        }
        k += 1;
    }
    (depth == 0).then_some((&s[..k], k))
}

fn link_title(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let close = match *b.first()? { b'"' => b'"', b'\'' => b'\'', b'(' => b')', _ => return None };
    let mut k = 1;
    while k < b.len() {
        let c = b[k];
        if c == close && !escaped(b, k) { return Some(k + 1) }
        if close == b')' && c == b'(' && !escaped(b, k) { return None }
        k += 1;
    }
    None
}

fn link_parens(s: &str) -> Option<(&str, usize)> {
    let rest = s.strip_prefix('(')?.trim_start_matches([' ', '\t']);
    let (dest, n) = link_dest(rest)?;
    let tail = &rest[n..];
    let after_ws = tail.trim_start_matches([' ', '\t']);
    let close = if let Some(r) = after_ws.strip_prefix(')') {
        r
    } else if after_ws.len() < tail.len() {
        let t = link_title(after_ws)?;
        after_ws[t..].trim_start_matches([' ', '\t']).strip_prefix(')')?
    } else {
        return None;
    };
    Some((dest, s.len() - close.len()))
}

fn link_at(s: &str) -> Option<(&str, &str, usize)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'[') {
        return None;
    }
    let mut depth = 0;
    let mut close = None;
    let mut k = 0;
    while k < b.len() {
        let c = b[k];
        k += 1;
        match c {
            b'[' | b']' if escaped(b, k - 1) => {}
            b'`' if !escaped(b, k - 1) => k = code_span_end(b, k - 1),
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k - 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let (url, used) = link_parens(&s[close + 1..])?;
    if url.is_empty() || !(link_ok(url) || relative_link(url) || url.starts_with("www.") || outside_link(url)) {
        return None;
    }
    Some((&s[1..close], url, close + 1 + used))
}

pub(crate) fn bare_url(s: &str) -> Option<usize> {
    let l = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    if !(l.starts_with("https://") || l.starts_with("http://") || l.starts_with("www.")) { return None }
    let escape = |k: usize| s[k..].starts_with('\\') && s[k + 1..].starts_with(|c: char| c.is_ascii_punctuation());
    let end = s.char_indices().find(|&(k, c)| c.is_whitespace() || "<>\"'`".contains(c) || !c.is_ascii() || escape(k)).map_or(s.len(), |(k, _)| k);
    let url = s[..end].trim_end_matches(|c: char| ".,;:!?)]}*_~".contains(c));
    let host = url.splitn(2, "://").last().unwrap_or("");
    (host.len() > 3 && host.contains('.')).then_some(url.len())
}

fn cjk_link_at(s: &str) -> Option<(&str, &str, usize)> {
    let (label, tail) = s.strip_prefix('\u{3010}')?.split_once('\u{3011}')?;
    let (inner, close_ch) = tail
        .strip_prefix('(')
        .map(|inner| (inner, ')'))
        .or_else(|| tail.strip_prefix('\u{ff08}').map(|inner| (inner, '\u{ff09}')))?;
    let end = inner.find(close_ch)?;
    let url = inner[..end].trim();
    let used = s.len() - inner.len() + end + close_ch.len_utf8();
    (!url.is_empty() && (link_ok(url) || url.starts_with("www."))).then_some((label, url, used))
}

#[cfg(test)]
mod tests {
    use super::html_to_blocks;
    use crate::docxml;
    use crate::model::{Block, BlockKind, Document, Table};

    fn table_of(b: &[Block]) -> Option<&Table> {
        match b { [one] => match &one.kind { BlockKind::Table(t) => Some(t), _ => None }, _ => None }
    }
    fn cell_text(t: &Table, r: usize, c: usize) -> String {
        t.rows[r][c].blocks.iter().map(|b| b.text.text.clone()).collect::<Vec<_>>().join("\n")
    }
    fn xml(html: &str) -> String { docxml::serialize(&Document { blocks: html_to_blocks(html), ..Default::default() }) }
    fn kinds(b: &[Block]) -> Vec<bool> { b.iter().map(|b| matches!(b.kind, BlockKind::Code { .. })).collect() }
    fn markdown_table(text: &str) -> Table {
        let mut blocks = super::markdown_to_blocks(text, super::Off::default());
        let BlockKind::Table(t) = blocks.remove(0).kind else { panic!("expected table") };
        t
    }

    #[test]
    #[ignore]
    fn paste_dump() {
        let dir = std::env::var("PASTE_DUMP").expect("PASTE_DUMP");
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html" || e == "md")).collect();
        files.sort();
        for f in files {
            let src = std::fs::read_to_string(&f).unwrap();
            let x = if f.extension().is_some_and(|e| e == "md") {
                docxml::serialize(&Document { blocks: super::markdown_to_blocks(&src, Default::default()), ..Default::default() })
            } else { xml(&src) };
            std::fs::write(f.with_extension(if f.extension().is_some_and(|e| e == "md") { "md.xml" } else { "xml" }), &x).unwrap();
            println!("== {}\n{x}", f.display());
        }
    }

    #[test]
    fn html_paste_blocks_apps_tables_and_annotations() {
        use crate::model::{Annotation, AnnotationKind, Marks};
        let x = xml("<meta charset='utf-8'><h2>Title</h2><p>a <b>bold</b> and <a href=\"https://x.y/\">link</a></p><ul><li>one<ul><li>sub</li></ul></li><li><input type=checkbox checked> done</li></ul><ol start=3><li>three</li></ol><blockquote><p>q</p></blockquote><hr><pre><code class=\"language-rust\">fn x() {}\n</code></pre>");
        for need in ["<h2>Title</h2>", "<p>a <b>bold</b> and <a href=\"https://x.y/\">link</a></p>", "<li>one", "sub", "<checkbox done=\"true\">done</checkbox>", "<li seq=\"3\">three</li>", "<blockquote>", "<hr/>", "lang=\"rust\"", "<code>fn x() {}</code></pre>"] {
            assert!(x.contains(need), "{need} in {x}");
        }
        let feishu = xml("<ul class=\"list-done1\"><li data-list=\"done\"><div>t</div></li></ul><div class=\"zoneType-calloutBlock\"><div class=\"callout-container\" data-emoji-id=\"chestnut\"><div class=\"callout-block\" style=\"background-color:rgb(255,245,235);border-color:rgb(254,212,164);\"><div>c</div></div></div></div>");
        assert!(feishu.contains("<checkbox done=\"true\">t</checkbox>") && feishu.contains("<callout emoji=\"🌰\" background-color=\"light-orange\" border-color=\"orange\">"));
        let fnum = xml("<ol><li><h3>一H3标题加序号</h3></li><li><div>有序列表</div></li><li><h3>二H3标题加序号</h3></li></ol><ul><li><h2>要点</h2></li></ul>");
        assert!(fnum.contains("<h3 seq=\"auto\">一H3标题加序号</h3>\n<ol>\n  <li>有序列表</li>\n</ol>\n<h3 seq=\"auto\">二H3标题加序号</h3>") && fnum.contains("<h2>要点</h2>") && !fnum.contains("<li></li>"));
        assert!(xml("<b style=\"font-weight:normal;\" id=\"docs-internal-guid-1\"><p dir=\"ltr\"><span style=\"font-weight:700\">B</span><span> plain</span></p></b>").contains("<p><b>B</b> plain</p>"));
        assert!(xml("<div>\n  line one <br>\n  line   two\n</div><p></p><div>x</div>").contains("<p>line one</p>\n<p>line two</p>\n<p></p>\n<p>x</p>"));
        assert_eq!(xml("<p>主要事务如下：<source-footnote><sup class=\"superscript\" data-turn-source-index=\"1\"><!----></sup></source-footnote><sources-carousel-inline><source-inline-chip><button><span>中国新闻网</span></button></source-inline-chip></sources-carousel-inline></p><p>x<sup>2</sup></p>"), "<title></title>\n<p>主要事务如下：</p>\n<p>x(2)</p>\n");
        assert_eq!(xml("<div>모든 클래스는 <div style=\"display: inline\"><span style=\"font-family: SFMono-Regular, Menlo, monospace\">Throwable</span></div>을 상속한다.</div><div>\u{200b}</div><div>끝</div>"), "<title></title>\n<p>모든 클래스는 <code>Throwable</code>을 상속한다.</p>\n<p>끝</p>\n");

        let word = xml("<h1><span lang=EN-US>Heading one<o:p></o:p></span></h1><p class=MsoNormal><b><span lang=EN-US>bold</span></b><span lang=EN-US> and <i>italic</i> <u>under</u><o:p></o:p></span></p><p class=MsoListParagraphCxSpFirst style='margin-left:18.0pt;text-indent:-18.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span lang=EN-US style='font-family:Symbol'><span style='mso-list:Ignore'>·<span>&nbsp;</span></span></span><![endif]><span lang=EN-US>One<o:p></o:p></span></p><p class=MsoListParagraphCxSpLast style='margin-left:54.0pt;text-indent:-18.0pt;mso-list:l0 level2 lfo1'><![if !supportLists]><span><span style='mso-list:Ignore'>o<span>&nbsp;</span></span></span><![endif]><span lang=EN-US>Sub<o:p></o:p></span></p><p class=MsoListParagraph style='text-indent:-18.0pt;mso-list:l1 level1 lfo2'><!--[if !supportLists]--><span lang=EN-US><span style='mso-list:Ignore'>1.<span>&nbsp;</span></span></span><!--[endif]--><span>第一项<o:p></o:p></span></p><table class=MsoTableGrid border=1><tr><td><p class=MsoNormal>a</p></td><td><p class=MsoNormal><b>b</b></p></td></tr></table>");
        assert!(word.contains("<h1>Heading one</h1>") && word.contains("<ul>\n  <li>One\n    <ul>\n      <li>Sub</li>\n    </ul>\n  </li>\n</ul>") && word.contains("<ol>\n  <li>第一项</li>\n</ol>") && word.contains("<td><p><b>b</b></p></td>") && !word.contains('·'));

        let colors = xml("<p><span style=\"color: rgb(216, 57, 49)\">红</span><span style=\"color:#FF00AA\">品红</span><span style=\"color:#333\">灰</span><span style=\"background-color: rgb(255, 200, 0)\">黄底</span><span style=\"background-color: #fafafa\">白底</span></p>");
        assert!(colors.contains("<span text-color=\"red\">红</span><span text-color=\"#ff00aa\">品红</span>灰<span background-color=\"#ffc800\">黄底</span>白底"));
        let body = "正文的字。".repeat(30);
        assert!(xml(&format!("<p style=\"font-size: 32px\">大标题</p><p><span style=\"font-size: 1.5em\">小节</span></p><section style=\"font-size: 15px\"><p><span style=\"font-size: 19px\">小小节</span></p><p>{body}</p><p>{body}</p></section>")).contains("<h1>大标题</h1>"));
        assert!(!xml(&format!("<div style=\"font-size: 21px\"><p>{body}</p><p>短的一段</p></div>")).contains("<h"));
        let tbl = xml("<table><tr><th>a</th><th>b</th></tr><tr><td colspan=2>c</td></tr></table>");
        assert!(tbl.contains("<table") && tbl.contains("colspan=\"2\""));

        let wps = "<html><body><table><tr><!--StartFragment--><td>能力</td><td>常用中间件</td></tr><tr><td>CI/CD</td><td>12</td><!--EndFragment--></tr></table></body></html>";
        let wps_blocks = html_to_blocks(wps);
        let wt = table_of(&wps_blocks).unwrap();
        assert_eq!((wt.rows.len(), wt.rows[0].len(), cell_text(wt, 0, 1), cell_text(wt, 1, 1)), (2, 2, "常用中间件".into(), "12".into()));

        for kind in AnnotationKind::ALL {
            let mut b = Block::text("");
            let ann = Annotation::new(kind, Some("blue".into()));
            b.text.push("pre ", Marks::default());
            b.text.push("target", Marks { bold: true, annotation: Some(ann.clone()), ..Default::default() });
            b.text.push(" post", Marks::default());
            let back = html_to_blocks(&crate::clip_html::blocks_to_html(&[b], std::path::Path::new("")));
            let (_, m) = back[0].text.spans().find(|(r, _)| &back[0].text.text[r.clone()] == "target").unwrap();
            assert!(m.annotation.as_ref() == Some(&ann) && m.bold && !m.underline && !m.strike && m.bg_color.is_none(), "{kind:?}");
        }
    }

    #[test]
    fn lazy_images_srcset_and_rich_paste_tsv_arbitration() {
        let srcs = |html: &str| html_to_blocks(html).into_iter().filter_map(|b| match b.kind { BlockKind::Image { src, .. } => Some(src), _ => None }).collect::<Vec<_>>();
        let page = concat!(
            r#"<p>a</p><img src="https://mmbiz.qpic.cn/1.png" data-src="https://mmbiz.qpic.cn/1.png">"#,
            r#"<img src="data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%3E%3C/svg%3E" data-src="https://mmbiz.qpic.cn/2.png?wx_fmt=png">"#,
            r#"<img src="data:image/svg+xml;utf8,&lt;svg/&gt;" data-actualsrc="https://pic1.zhimg.com/3.jpg" data-original="https://pic1.zhimg.com/3_r.jpg">"#,
            r#"<img data-original="//pic2.zhimg.com/4.jpg">"#,
            r#"<img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" srcset="https://x.y/5-400.jpg 400w, https://x.y/5-800.jpg 800w">"#,
            r#"<img src="//cdn.x.y/6.png"><img src="data:image/png;base64,iVBORw0KGgo=">"#,
            r#"<img srcset="https://cdn.example.com/w_400,f_auto/a.jpg 400w, https://cdn.example.com/w_800,f_auto,q_80/b.jpg 800w">"#,
        );
        assert_eq!(srcs(page), [
            "https://mmbiz.qpic.cn/1.png", "https://mmbiz.qpic.cn/2.png?wx_fmt=png", "https://pic1.zhimg.com/3_r.jpg",
            "https://pic2.zhimg.com/4.jpg", "https://x.y/5-800.jpg", "https://cdn.x.y/6.png", "data:image/png;base64,iVBORw0KGgo=",
            "https://cdn.example.com/w_800,f_auto,q_80/b.jpg",
        ]);
        let html = Some(html_to_blocks("<table><tr><td>a</td><td>b</td></tr></table>"));
        assert!(table_of(&super::rich_paste(html, Some("a\tb\n"), true).unwrap()).is_some());
        let tsv = "能力\t常用中间件\r\nCI/CD\t\"Jenkins\nGitLab \"\"CI\"\"\"\r\n";
        for h in [None, Some(vec![]), Some(html_to_blocks("<img src=\"cells.png\">"))] {
            let b = super::rich_paste(h, Some(tsv), true).unwrap();
            let t = table_of(&b).unwrap();
            assert_eq!((t.rows.len(), t.rows[0].len(), cell_text(t, 1, 1)), (2, 2, "Jenkins\nGitLab \"CI\"".into()));
        }
        assert!(super::rich_paste(None, None, true).is_none() && super::rich_paste(None, Some("Screenshot.png"), true).is_none());
        assert!(super::rich_paste(Some(html_to_blocks("<img src=\"https://x.y/a.png\">")), Some("https://x.y/a.png"), true).is_none());
        assert!(super::rich_paste(None, Some("a\tb"), false).is_none() && super::tsv_table("one column\nonly").is_none());
    }

    #[test]
    fn markdown_blocks_inline_callouts_dividers_and_cjk_punctuation() {
        let md = |s: &str| docxml::serialize(&Document { blocks: super::markdown_to_blocks(s, Default::default()), ..Default::default() });
        let x = md("# H1\n\nSome **bold** and *it* and ~u~ and `c` [l](https://a.b/c)\n- a\n  - b\n- [x] t\n3. three\n4. four\n> q\n\n---\n```rust\nfn main() {}\n```\n| A | B |\n|---|:-:|\n| 1 | 2 |\n");
        for need in ["<h1>H1</h1>", "<b>bold</b>", "<em>it</em>", "<u>u</u>", "<code>c</code>", "<a href=\"https://a.b/c\">l</a>", "<checkbox done=\"true\">t</checkbox>", "<li seq=\"3\">three</li>", "<blockquote>", "<hr/>", "fn main() {}", "<table"] {
            assert!(x.contains(need), "{need}");
        }
        assert!(md("> [!WARNING]\n> Pass a pointer.\n").contains("md-type=\"WARNING\"") && md("> [!tip]- Folded title\n> body\n").contains("emoji=\"💡\"") && md("> 🌰 nut\n").contains("emoji=\"🌰\""));
        for q in ["> just a quote\n", "> [!] x\n", "> [!a b] x\n", "> :) hi\n"] { assert!(md(q).contains("<blockquote>"), "{q}"); }
        assert!(docxml::serialize(&Document { blocks: super::markdown_to_blocks("> [!NOTE]+\n> x\n", super::Off { file: true, alt: true, ..Default::default() }), ..Default::default() }).contains("md-type=\"NOTE+\""));

        assert_eq!(md("## 标题\n\n段落一\n\n\n段落二\n\n1. 一\n\n2. 二\n   - 子\n\n\n\n3. 三\n"), "<title></title>\n<h2>标题</h2>\n<p>段落一</p>\n<p>段落二</p>\n<ol>\n  <li>一</li>\n  <li>二\n    <ul>\n      <li>子</li>\n    </ul>\n  </li>\n  <li>三</li>\n</ol>\n");
        assert_eq!(md("1. 温杯\n先淋湿滤纸。\n2. 焖蒸\n\n总结"), "<title></title>\n<ol>\n  <li>温杯\n    <p>先淋湿滤纸。</p>\n  </li>\n  <li>焖蒸</li>\n</ol>\n<p>总结</p>\n");

        let under = |s: &str| { let t = super::md_inline(s); t.spans().filter(|(_, m)| m.underline).map(|(r, _)| t.text[r].to_string()).collect::<Vec<_>>().join("|") };
        assert_eq!((under("a <u>b</u> c"), under("<u>a <u>b</u> c</u>"), under("<u>a `</u>` b</u>")), ("b".into(), "a b c".into(), "a |</u>| b".into()));
        for s in ["a <u>b", "<u></u>", "\\<u>b\\</u>", "<U>b</U>", "`<u>b</u>`"] { assert_eq!(under(s), "", "{s}"); }
        assert_eq!((super::md_inline("**\\***|").text, super::md_inline("*a\\*b*").text, super::md_inline("中文，_强调_，后续").text), ("*|".into(), "a*b".into(), "中文，强调，后续".into()));
        assert!(super::md_inline("a_b_c snake_case_name ** x** costs $5 and $6").runs.iter().all(|r| !r.marks.bold && !r.marks.italic));

        let cjk = super::markdown_to_blocks("＃ 一级标题\n－ 无序列表\n1．有序列表\n＞ 引用\n｜列一｜列二｜\n｜：－：｜：－：｜\n中文，＊强调＊，后续\n＊＊加粗＊＊\n【链接】（https://example.com）\n＊ 项目", Default::default());
        assert!(matches!(cjk[0].kind, BlockKind::Heading { level: 1, .. }) && matches!(cjk[4].kind, BlockKind::Table(_)) && cjk[5].text.text == "中文，强调，后续" && cjk[7].text.runs.iter().any(|r| r.marks.link.is_some()));
        let lit = super::markdown_to_blocks("价格＊2\n选项一｜选项二\n3．14 是圆周率\n—— 鲁迅\n＃标题没有空格", Default::default());
        assert!(lit.iter().all(|b| matches!(b.kind, BlockKind::Text)));
        assert!(super::divider("---") && super::divider("- - -") && !super::divider("------") && !super::divider("--") && crate::emoji::is_emoji("💡") && !crate::emoji::is_emoji("x"));
    }

    #[test]
    fn markdown_images_links_and_table_width_safety() {
        let off = super::Off { file: true, alt: true, ..Default::default() };
        let b = super::markdown_to_blocks("- ![宝宝湖边](assets/[微信]小考拉/a.jpg)\n", off);
        assert!(matches!(b[0].kind, BlockKind::Bullet) && b[0].text.text.is_empty() && matches!(&b[0].children[0].kind, BlockKind::Image { src, .. } if src == "assets/[微信]小考拉/a.jpg"));
        assert!(super::markdown_to_blocks("- ![alt](src.jpg)\n", super::Off::default())[0].children.is_empty());
        let img = |line: &str| match super::markdown_to_blocks(line, off).as_slice() {
            [b] => match &b.kind { BlockKind::Image { src, width, caption, .. } => Some((src.clone(), *width, caption.clone())), _ => None },
            _ => None,
        };
        assert_eq!(img(r#"<IMG SRC='img/a b.png' alt="Cat" width="300" />"#), Some(("img/a b.png".into(), Some(300.), Some("Cat".into()))));
        assert_eq!(img(r#"<img src="a.png" style="width: 120px" height="50%">"#), Some(("a.png".into(), Some(120.), None)));
        assert_eq!(img(r#"<img src="a.png"> and text"#), None);

        assert_eq!(super::image_line("![Pic]( <./My Images/a (1).png> \"Title )\" )"), Some(("Pic", "./My Images/a (1).png")));
        assert_eq!(super::image_line("![a](<./My <Images/a.png>)"), None);
        assert_eq!(super::link_at("[Local](<./My Docs/a (1).md> \"T\") tail"), Some(("Local", "./My Docs/a (1).md", 33)));
        assert_eq!(super::link_at("[Rust](https://en.wikipedia.org/wiki/Rust_(programming_language))"), Some(("Rust", "https://en.wikipedia.org/wiki/Rust_(programming_language)", 65)));
        assert_eq!(super::link_def("[doc]: <./My Documents/example.md> \"Title\""), Some(("doc".into(), "./My Documents/example.md")));

        let t = markdown_table("| ID | Status | Description |\n| --: | :--: | --- |\n| 1 | OK | A longer description should get more room than a short identifier or status. |\n| 2 | Done | Short |\n");
        assert!(t.col_widths[0] < t.col_widths[1] && t.col_widths[2] > 200. && t.col_widths.iter().sum::<f32>() <= 720. && t.header_rows == 1);
        let cjk = markdown_table("| aaaaaa | 中文内容测试 |\n| --- | --- |\n| aaaaaa | 中文内容测试 |\n");
        assert!(cjk.col_widths[1] > cjk.col_widths[0]);
        let long = "description ".repeat(1000);
        for n in [3, 20] {
            let mt = markdown_table(&format!("|{}|\n|{}|\n|{}|\n", vec!["x"; n].join("|"), vec!["---"; n].join("|"), vec![long.as_str(); n].join("|")));
            assert!(mt.col_widths.iter().all(|w| w.is_finite() && *w >= Table::MIN_WIDTH && *w <= 480.));
        }
    }

    #[test]
    fn math_latex_katex_mathml_and_currency_safety() {
        for (src, eq) in [("$$V = I R$$", "V = I R"), ("$$\nV &= I R \\\\\nQ_c &= 2I\n$$", "V &= I R \\\\\nQ_c &= 2I"), ("$$\\begin{pmatrix} a & b \\\\c & d \\end{pmatrix}$$", "\\begin{pmatrix} a & b \\\\c & d \\end{pmatrix}"), ("$$a\\\\xy$$", "a\\\\xy"), ("$$\\\\frac{a}{b}$$", "\\frac{a}{b}")] {
            let b = super::markdown_to_blocks(src, Default::default());
            assert_eq!(b[0].text.spans().next().unwrap().1.inline.as_ref().unwrap().equation(), Some(eq), "{src}");
        }
        assert!(super::has_math("$$\nx\n$$") && super::has_math("存储。$1{,}000 / 30 = 33{,}000{,}000$。") && super::has_math("```rust\n$1 / 2 = 3$\n```\n$1 / 2 = 3$"));
        for no in ["$$\nx", "costs $5", "```\n$1 / 2 = 3$\n```", "```math\n$1 / 2 = 3$\n```math", "$a = $_GET['x'];", "$a.$_POST['b'];"] {
            assert!(!super::has_math(no), "{no}");
        }
        let eqs = |s: &str| super::md_inline(s).spans().filter_map(|(_, m)| m.inline.as_ref().and_then(|i| i.equation().map(str::to_string))).collect::<Vec<_>>();
        assert_eq!(eqs("存储。$10 亿页 \\\\times 500k = 500 TB$。"), vec!["10 亿页 \\times 500k = 500 TB"]);
        assert_eq!(eqs("收敛半径为 $2$。在 $x = 2$ 处"), vec!["2", "x = 2"]);
        assert!(eqs("costs $5 and $10").is_empty() && eqs("from $5 to $10, or $20/$30").is_empty());

        let k = |tex: &str| format!("<span class=\"katex\"><span class=\"katex-mathml\"><math><semantics><mrow><mi>x</mi></mrow><annotation encoding=\"application/x-tex\">{tex}</annotation></semantics></math></span><span class=\"katex-html\">x</span></span>");
        assert_eq!(xml(&format!("<p>面积 {} 平方米</p><span class=\"katex-display\">{}</span>", k("a^2"), k("E = mc^2"))), "<title></title>\n<p>面积 <latex>a^2</latex> 平方米</p>\n<p align=\"center\"><latex>E = mc^2</latex></p>\n");
        assert_eq!(xml("<p><span class=\"katex\"><math><mrow><mi>A</mi><mo>=</mo><mi>P</mi><mo>×</mo><msup><mrow><mo>(</mo><mn>1</mn><mo>+</mo><mi>r</mi><mo>)</mo></mrow><mi>n</mi></msup><mo>,</mo><mfrac><mi>a</mi><msqrt><mi>b</mi></msqrt></mfrac><mo>≤</mo><mi>α</mi></mrow></math></span></p>"), "<title></title>\n<p><latex>A=P\\times {(1+r)}^n,\\frac{a}{\\sqrt{b}}\\le \\alpha</latex></p>\n");
        let kh = "<p>设 <span class=\"katex\"><math><semantics><mi>x</mi><annotation encoding=\"application/x-tex\">x</annotation></semantics></math></span></p><ul><li>a</li></ul>";
        assert!(matches!(super::rich_paste(Some(html_to_blocks(kh)), Some("设 $x$\n- a"), false).unwrap()[1].kind, BlockKind::Bullet));
        assert!(super::rich_paste(Some(html_to_blocks("<p>设 x</p>")), Some("设 $x$"), false).is_none());
    }

    #[test]
    fn code_paste_terminal_and_heading_table_isolation_safety() {
        assert_eq!(kinds(&super::markdown_to_blocks("说明：\n```\n正文\n    缩进\n", super::Off::default())), [false, false, false, false]);
        assert_eq!(kinds(&html_to_blocks("<pre>普通文字\n第二行</pre>")), [false, false]);
        assert_eq!(kinds(&html_to_blocks("<pre><code>let x = 1;</code></pre>")), [true]);
        let vscode = "<div style=\"font-family: Menlo, monospace;white-space: pre;\"><div><span>fn</span><span> main() {</span></div><div><span>    run();</span></div><div><span>}</span></div></div>";
        let vb = html_to_blocks(vscode);
        assert!(kinds(&vb) == [true] && vb[0].text.text == "fn main() {\n    run();\n}");

        let php_html = "<p>PHP 示例：</p><pre><code class=\"language-php\">&lt;?php\n$id = $_GET['id'];\n$url = \"https://example.com/${id}\";\n?&gt;</code></pre>";
        let php_text = "PHP 示例：\n<?php\n$id = $_GET['id'];\n$url = \"https://example.com/${id}\";\n?>";
        let pasted = super::rich_paste(Some(html_to_blocks(php_html)), Some(php_text), false).unwrap();
        assert!(kinds(&pasted) == [false, true] && matches!(&pasted[1].kind, BlockKind::Code { lang, .. } if lang == "PHP"));
        assert_eq!(html_to_blocks("<pre><code class=\"language-php\"><?php echo 1; ?></code></pre>")[0].text.text, "<?php echo 1; ?>");
        assert_eq!((super::html_code_lang("<pre><code class=\"language-shell\">echo hi</code></pre>").as_deref(), super::html_code_lang("<pre><code class=\"language-log\">ok</code></pre>"), super::html_code_lang("<pre><code class=\"hljs line\">x</code></pre>")), (Some("Bash"), None, None));

        for (html, want_text, want_lang, want_code) in [
            ("<div><div>短文本</div><pre><code class=\"language-rust\">fn main() {}</code></pre></div>", "短文本", "Rust", "fn main() {}"),
            ("<div class=\"markdown\"><span>看下面代码：</span><div class=\"code-card\"><div class=\"hdr\"><span>python</span><button>Copy</button></div><pre><code>print(1)</code></pre></div></div>", "看下面代码：", "Python", "print(1)"),
            ("<div class=\"lark-doc\"><div>第一行说明</div><div class=\"code-wrap\"><div><span>Go</span><span>复制</span></div><pre data-lark-language=\"go\"><code>package main</code></pre></div></div>", "第一行说明", "Go", "package main"),
        ] {
            let b = html_to_blocks(html);
            assert!(kinds(&b) == [false, true] && b[0].text.text == want_text && b[1].text.text == want_code && matches!(&b[1].kind, BlockKind::Code { lang, .. } if lang == want_lang), "{html}");
        }

        let cc = "⏺ 改好了。粘贴进来的内容现在保留\n  原来的结构。\n\n  ┌──────┬──────┐\n  │ 来源 │ 结果 │\n  ├──────┼──────┤\n  │ 网页 │ 干净 │\n  └──────┴──────┘\n\n  fn main() {\n      run();\n  }";
        assert_eq!(super::terminal_text(cc).unwrap(), "改好了。粘贴进来的内容现在保留原来的结构。\n\n| 来源 | 结果 |\n| --- | --- |\n| 网页 | 干净 |\n\n```\nfn main() {\n    run();\n}\n```");
        assert_eq!(super::terminal_text("\u{1b}[1;32mok\u{1b}[0m done\n  next").unwrap(), "ok done\n  next");
        assert_eq!(super::terminal_text("第一行\n第二行"), None);

        for html in ["<h2>二级标题<p>第一段</p><p>第二段</p>", "<h2>二级标题<div>第一段</div><div>第二段</div></h2>", "<h2>二级标题<br>第一段<br>第二段</h2>"] {
            let b = html_to_blocks(html);
            assert!(b.len() == 3 && matches!(b[0].kind, BlockKind::Heading { level: 2, .. }) && matches!(b[1].kind, BlockKind::Text) && matches!(b[2].kind, BlockKind::Text), "{html}");
        }
        for sep in ['\u{2028}', '\u{2029}', '\u{000b}', '\u{0085}'] {
            let b = super::markdown_to_blocks(&format!("## 标题{sep}第一段{sep}第二段"), Default::default());
            assert!(b.len() == 3 && matches!(b[0].kind, BlockKind::Heading { level: 2, .. }) && matches!(b[1].kind, BlockKind::Text));
        }
        let th = html_to_blocks("<h2>接口说明</h2><table><tr><td style=\"font-size:10pt\"><p style=\"font-size:16px\">字段</p></td></tr><tr><td style=\"font-size:10pt\"><div>大量表格正文内容</div></td></tr></table>");
        let tbl = th.iter().find_map(|b| match &b.kind { BlockKind::Table(t) => Some(t), _ => None }).unwrap();
        assert!(tbl.cells().all(|(_, _, c)| c.blocks.iter().all(|blk| matches!(blk.kind, BlockKind::Text))));
    }

    #[test]
    fn pasted_pipe_table_parses_inline_tex_in_cells() {
        let md = "| 表达式 | 说明 | 绝对值 |\n| --- | --- | --- |\n| $E = mc^2$ | 质能方程 $\\frac{1}{2}mv^2$ | $|x|$ |\n| $$a + b$$ | 金额 $5 | $10 |\n";
        let blocks = super::markdown_to_blocks(md, super::Off::default());
        assert_eq!(blocks.len(), 1);
        let BlockKind::Table(t) = &blocks[0].kind else { panic!("expected table, got {:?}", blocks[0].kind) };
        assert_eq!(t.rows.len(), 3);
        assert_eq!(t.ncols(), 3);
        let eqs = |r: usize, c: usize| -> Vec<String> {
            t.rows[r][c].blocks[0]
                .text
                .spans()
                .filter_map(|(_, m)| m.inline.as_ref().and_then(crate::model::Inline::equation).map(str::to_string))
                .collect()
        };
        assert_eq!(eqs(1, 0), vec!["E = mc^2"]);
        assert_eq!(eqs(1, 1), vec!["\\frac{1}{2}mv^2"]);
        assert_eq!(eqs(1, 2), vec!["|x|"]);
        assert_eq!(eqs(2, 0), vec!["a + b"]);
        assert!(eqs(2, 1).is_empty(), "currency must stay plain text");
        assert_eq!(t.rows[2][1].blocks[0].text.text, "金额 $5");
        assert_eq!(t.rows[2][2].blocks[0].text.text, "$10");
    }
}
