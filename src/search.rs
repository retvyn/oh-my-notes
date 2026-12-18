use crate::app::Workspace;
use crate::settings::display_title;
use crate::store::Entry;
use crate::design::{Button, ButtonSize, Dialog, Pointer as _, Segment, Segmented, Separator, scrim};
use crate::theme::{self, Theme};
use crate::ui::{ROW_RADIUS, TipExt, TipSide, format_visit, icon, ui_runs, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

const RECENT: usize = 20;
const TAGS_SHOWN: usize = 12;
const ROW_TAGS: usize = 3;
const SUMMARY_CHARS: usize = 160;
const SUMMARY_SEP: &str = "\u{a0}\u{a0}\u{a0}";
const INFO_W: f32 = 474.;
const MORE: usize = 3;
const LINE_CHARS: usize = 120;

fn search_summary_lh() -> f32 { crate::design::text::secondary_line() }
fn search_extra_h() -> f32 { crate::design::geo().badge_h.max(search_summary_lh()) }
fn search_row_h() -> f32 { 16. + crate::design::text::primary_line() + 2. + search_extra_h() }
fn search_more_h() -> f32 { search_summary_lh() + 10. }

pub(crate) fn find_ci(hay: &str, needle_lower: &str) -> Option<Range<usize>> {
    if needle_lower.is_empty() {
        return None;
    }
    find_folded(hay, &hay.to_lowercase(), needle_lower)
}

fn find_folded(hay: &str, lower: &str, needle_lower: &str) -> Option<Range<usize>> {
    if lower.len() == hay.len() {
        let i = lower.find(needle_lower)?;
        (hay.is_char_boundary(i) && hay.is_char_boundary(i + needle_lower.len())).then(|| i..i + needle_lower.len())
    } else {
        let i = hay.find(needle_lower)?;
        Some(i..i + needle_lower.len())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SearchOptions {
    pub case: bool,
    pub word: bool,
    pub title_only: bool,
    pub here: bool,
}

impl SearchOptions {
    pub(crate) fn has_active_filter(self) -> bool {
        self.case || self.word || self.title_only || self.here
    }

    pub(crate) fn reset_for_open(&mut self) {
        self.title_only = false;
    }
}

fn wordy(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && !matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0x20000..=0x2fa1f)
}

fn whole(hay: &str, m: &Range<usize>, q: &str) -> bool {
    let joins = |inner: Option<char>, outer: Option<char>| inner.is_some_and(wordy) && outer.is_some_and(wordy);
    !joins(q.chars().next(), hay[..m.start].chars().next_back()) && !joins(q.chars().next_back(), hay[m.end..].chars().next())
}

fn find_opt(hay: &str, lower: &str, q: &str, o: SearchOptions, mut from: usize) -> Option<Range<usize>> {
    if q.is_empty() {
        return None;
    }
    loop {
        let r = if o.case {
            hay[from..].find(q).map(|i| i..i + q.len())
        } else if lower.len() == hay.len() && lower.is_char_boundary(from) {
            find_folded(&hay[from..], &lower[from..], q)
        } else {
            find_ci(&hay[from..], q)
        }?;
        let m = from + r.start..from + r.end;
        if !o.word || whole(hay, &m, q) {
            return Some(m);
        }
        from = m.start + hay[m.start..].chars().next().map_or(1, char::len_utf8);
    }
}

fn terms(q: &str) -> Vec<&str> {
    let mut ts: Vec<&str> = vec![];
    for t in q.split_whitespace() { if tag_term(t).is_none() && prop_filter(t).is_none() && !ts.contains(&t) { ts.push(t) } }
    ts
}

fn tag_term(t: &str) -> Option<&str> {
    t.strip_prefix("tag:").or_else(|| t.strip_prefix('#')).map(|g| g.trim_start_matches('#')).filter(|g| !g.is_empty())
}

fn tag_prefix(raw: &str) -> Option<&str> {
    if raw.ends_with(char::is_whitespace) { return None }
    let last = raw.rsplit(char::is_whitespace).next()?;
    last.strip_prefix("tag:").or_else(|| last.strip_prefix('#'))
}

fn tag_counts<'a>(tags: impl Iterator<Item = &'a [String]>) -> Vec<(String, usize)> {
    let mut by: std::collections::HashMap<String, (String, usize)> = std::collections::HashMap::new();
    for ts in tags { for t in ts { by.entry(t.to_lowercase()).or_insert_with(|| (t.clone(), 0)).1 += 1 } }
    let mut v: Vec<(String, usize)> = by.into_values().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    v
}

fn tag_matches(counts: &[(String, usize)], p: &str) -> Vec<(String, usize)> {
    let p = p.to_lowercase();
    let (mut a, mut b) = (vec![], vec![]);
    for (t, n) in counts {
        let l = t.to_lowercase();
        if l == p { continue }
        if l.starts_with(&p) { a.push((t.clone(), *n)) } else if l.contains(&p) { b.push((t.clone(), *n)) }
    }
    a.extend(b);
    a
}

fn complete_tag(raw: &str, t: &str) -> String {
    let cut = raw.rfind(char::is_whitespace).map_or(0, |i| i + raw[i..].chars().next().map_or(1, char::len_utf8));
    format!("{}tag:{t} ", &raw[..cut])
}

#[derive(Clone, Debug, PartialEq)]
struct TagChip { tag: String, label: String, n: usize, nested: bool }

fn tag_level<'a>(tags: impl Iterator<Item = &'a [String]>, parent: Option<&str>) -> Vec<TagChip> {
    let parent = parent.map(str::to_lowercase);
    let mut by: std::collections::HashMap<String, TagChip> = std::collections::HashMap::new();
    for ts in tags {
        let mut seen: Vec<String> = vec![];
        for t in ts {
            let rest = match &parent {
                None => t.as_str(),
                Some(p) => match t.get(p.len()..).filter(|_| t.get(..p.len()).is_some_and(|h| h.to_lowercase() == *p)).and_then(|r| r.strip_prefix('/')) { Some(r) => r, None => continue },
            };
            let (label, deeper) = match rest.split_once('/') { Some((a, _)) => (a, true), None => (rest, false) };
            if label.is_empty() { continue }
            let tag = format!("{}{label}", t.get(..t.len() - rest.len()).unwrap_or(""));
            let key = tag.to_lowercase();
            let c = by.entry(key.clone()).or_insert_with(|| TagChip { tag, label: label.to_string(), n: 0, nested: false });
            c.nested |= deeper;
            if !seen.contains(&key) { c.n += 1; seen.push(key) }
        }
    }
    let mut v: Vec<TagChip> = by.into_values().collect();
    v.sort_by(|a, b| b.n.cmp(&a.n).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase())));
    v
}

fn last_tag(raw: &str) -> Option<&str> {
    if !raw.ends_with(char::is_whitespace) { return None }
    tag_term(raw.split_whitespace().next_back()?)
}

fn swap_last_tag(raw: &str, t: &str) -> String {
    let head = raw.trim_end();
    let head = head.rfind(char::is_whitespace).map_or("", |i| &head[..i]).trim_end();
    match (head.is_empty(), t.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("tag:{t} "),
        (false, true) => format!("{head} "),
        (false, false) => format!("{head} tag:{t} "),
    }
}

fn has_tag(tags: &[String], t: &str) -> bool {
    tags.iter().any(|g| { let g = g.to_lowercase(); g == t || g.strip_prefix(t).is_some_and(|r| r.starts_with('/')) })
}

thread_local! {
    static PROP_KEYS: std::cell::RefCell<std::rc::Rc<Vec<String>>> = std::cell::RefCell::new(Default::default());
}

fn prop_filter(word: &str) -> Option<(&str, &str)> {
    let (key, value) = word.split_once(':')?;
    if key.is_empty() || value.is_empty() || value.starts_with("//") { return None }
    PROP_KEYS.with(|k| k.borrow().binary_search(&key.to_lowercase()).is_ok()).then_some((key, value))
}

fn prop_filters(q: &str) -> Vec<(String, String)> {
    q.split_whitespace().filter(|w| tag_term(w).is_none()).filter_map(prop_filter).map(|(key, value)| (key.to_lowercase(), value.to_lowercase())).collect()
}

fn fold_props(src: &str) -> Vec<(String, Vec<String>)> {
    fdl_core::props::parse(src)
        .into_iter()
        .map(|p| (p.key.to_lowercase(), p.value.items().into_iter().chain(std::iter::once(p.value.display())).map(|t| t.to_lowercase()).collect()))
        .collect()
}

fn props_match(fields: &[(String, Vec<String>)], filters: &[(String, String)]) -> bool {
    filters.iter().all(|(key, value)| {
        fields.iter().filter(|(k, _)| k == key).any(|(_, texts)| texts.iter().any(|t| t.contains(value.as_str())))
    })
}

fn find_any(hay: &str, lower: &str, q: &str, o: SearchOptions, from: usize) -> Option<Range<usize>> {
    terms(q).into_iter().filter_map(|t| find_opt(hay, lower, t, o, from)).min_by_key(|m| (m.start, std::cmp::Reverse(m.end)))
}

fn has_all(hay: &str, lower: &str, q: &str, o: SearchOptions) -> bool {
    let ts = terms(q);
    !ts.is_empty() && ts.into_iter().all(|t| find_opt(hay, lower, t, o, 0).is_some())
}

fn find_all(hay: &str, q: &str, o: SearchOptions) -> Vec<Range<usize>> {
    let lower = if o.case { String::new() } else { hay.to_lowercase() };
    let mut out = vec![];
    let mut at = 0;
    while let Some(m) = find_any(hay, &lower, q, o, at) {
        at = m.end;
        out.push(m);
    }
    out
}

fn more_hits(body: &str, lower: &str, q: &str, o: SearchOptions) -> Vec<usize> {
    let mut out = vec![];
    let Some(mut m) = find_any(body, lower, q, o, 0) else { return out };
    while out.len() < MORE {
        let Some(nl) = body[m.end..].find('\n') else { break };
        let Some(next) = find_any(body, lower, q, o, m.end + nl + 1) else { break };
        out.push(next.start);
        m = next;
    }
    out
}

fn hit_line(body: &str, at: usize, q: &str, o: SearchOptions) -> (String, Vec<Range<usize>>) {
    let start = body[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = body[at..].find('\n').map_or(body.len(), |i| at + i);
    let before: Vec<usize> = body[start..at].char_indices().map(|(i, _)| start + i).collect();
    let cut = if before.len() > 16 { before[before.len() - 16] } else { start };
    let mut text = String::from(if cut > start { "…" } else { "" });
    text.extend(body[cut..end].trim_end().chars().take(LINE_CHARS));
    let hits = find_all(&text, q, o);
    (text, hits)
}

pub(crate) fn hit_anchor(body: &str, at: usize, q: &str, o: SearchOptions) -> Option<(String, String, usize)> {
    let lower = if o.case { String::new() } else { body.to_lowercase() };
    let m = find_any(body, &lower, q, o, at)?;
    let term = body[m.clone()].to_lowercase();
    let start = body[..m.start].rfind('\n').map_or(0, |i| i + 1);
    let end = body[m.start..].find('\n').map_or(body.len(), |i| m.start + i);
    let line = &body[start..end];
    let count = |s: &str| fdl_core::find::find_in(&fdl_core::model::RichText::plain(s), &term).len();
    let nth = body[..start].split('\n').filter(|l| *l == line).map(count).sum::<usize>() + count(&line[..m.start - start]);
    Some((term, line.to_string(), nth))
}

pub(crate) fn snippet(body: &str, q: &str, o: SearchOptions) -> Option<(String, Vec<Range<usize>>)> {
    if q.is_empty() || o.title_only {
        return None;
    }
    snippet_folded(body, &if o.case { String::new() } else { body.to_lowercase() }, q, o)
}

fn snippet_folded(body: &str, lower: &str, q: &str, o: SearchOptions) -> Option<(String, Vec<Range<usize>>)> {
    let text = snippet_text(body, lower, q, o)?;
    let hits = find_all(&text, q, o);
    Some((text, hits))
}

fn snippet_text(body: &str, lower: &str, q: &str, o: SearchOptions) -> Option<String> {
    if q.is_empty() || o.title_only {
        return None;
    }
    let m = find_any(body, lower, q, o, 0)?;
    let line_start = body[..m.start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let before: Vec<(usize, char)> = body[line_start..m.start].char_indices().collect();
    let cut = if before.len() > 16 { line_start + before[before.len() - 16].0 } else { line_start };
    let mut text = String::from(if cut > line_start { "…" } else { "" });
    let mut chars = 0;
    for line in body[cut..].lines().map(str::trim_end).filter(|l| !l.trim().is_empty()) {
        if !text.is_empty() && text != "…" {
            text.push_str(SUMMARY_SEP);
        }
        for ch in line.chars() {
            text.push(ch);
            chars += 1;
            if chars >= SUMMARY_CHARS {
                break;
            }
        }
        if chars >= SUMMARY_CHARS {
            break;
        }
    }
    Some(text)
}

pub(crate) fn summary_text(text: String, mut hits: Vec<Range<usize>>, width: f32, window: &Window) -> StyledText {
    let style = summary_style(window);
    let lines = |s: &str| summary_lines(s, &style, &[], width, window);
    let text = if lines(&text) <= 2 {
        text
    } else {
        let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        let (mut lo, mut hi) = (0, ends.len());
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if lines(&format!("{}…", &text[..ends[mid]])) <= 2 { lo = mid } else { hi = mid }
        }
        let cut = ends[lo];
        hits.retain(|r| r.end <= cut);
        format!("{}…", &text[..cut])
    };
    let runs = ui_runs(&text, &style, &hits, crate::design::color::foreground());
    StyledText::new(text).with_runs(runs)
}

fn summary_style(window: &Window) -> TextStyle {
    let mut style = window.text_style();
    style.font_family = theme::ui_family().into();
    style.font_size = px(theme::ui_font_small()).into();
    style.color = Theme::text_caption();
    style
}

fn summary_lines(s: &str, style: &TextStyle, hits: &[Range<usize>], width: f32, window: &Window) -> usize {
    window
        .text_system()
        .shape_text(s.to_string().into(), px(theme::ui_font_small()), &ui_runs(s, style, hits, crate::design::color::foreground()), Some(px(width)), None)
        .map(|ls| ls.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>())
        .unwrap_or(1)
}

fn same(a: &Arc<str>, b: &Arc<str>) -> bool { Arc::ptr_eq(a, b) || a == b }

fn same_props(a: &Option<Arc<str>>, b: &Option<Arc<str>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (None, None) => true,
        _ => false,
    }
}

struct Folded {
    id: String,
    title: String,
    body: Arc<str>,
    title_l: Option<String>,
    body_l: Option<Box<str>>,
    spelling: Option<fdl_core::spell::Spelling>,
    tags: Vec<String>,
    aliases: Vec<String>,
    props_src: Option<Arc<str>>,
    props: Arc<[(String, Vec<String>)]>,
}

impl Folded {
    fn new(e: &Entry) -> Self {
        let title_l = e.title.to_lowercase();
        let body_l = e.body.to_lowercase();
        Folded {
            id: e.id.clone(),
            title: e.title.clone(),
            body: e.body.clone(),
            title_l: (title_l != e.title).then_some(title_l),
            body_l: (*body_l != *e.body).then(|| body_l.into()),
            spelling: fdl_core::spell::spelling(&e.title),
            tags: e.tags.clone(),
            aliases: e.aliases.clone(),
            props_src: e.props.clone(),
            props: e.props.as_deref().map(fold_props).unwrap_or_default().into(),
        }
    }
    fn title_l(&self) -> &str { self.title_l.as_deref().unwrap_or(&self.title) }
    fn body_l(&self) -> &str { self.body_l.as_deref().unwrap_or(&self.body) }
    fn holds(&self, e: &Entry) -> bool {
        self.id == e.id && self.title == e.title && self.tags == e.tags && self.aliases == e.aliases && same(&self.body, &e.body) && same_props(&self.props_src, &e.props)
    }
}

#[derive(Default)]
pub(crate) struct SearchCache {
    docs: Vec<Folded>,
    generation: u64,
    hits: Option<Hits>,
    pub(crate) options: SearchOptions,
    ascii: Option<(&'static str, u32, [f32; 128])>,
    prop_keys: std::rc::Rc<Vec<String>>,
}

struct Hits {
    generation: u64,
    q: String,
    options: SearchOptions,
    rows: Vec<usize>,
    items: Vec<(usize, Option<usize>)>,
    twins: Vec<bool>,
    heights: Option<(&'static str, u32, Vec<f32>)>,
}

impl SearchCache {
    fn sync(&mut self, entries: &[Entry]) {
        if self.docs.len() == entries.len() && self.docs.iter().zip(entries).all(|(d, e)| d.holds(e)) {
            for (d, e) in self.docs.iter_mut().zip(entries) { d.body = e.body.clone(); d.props_src = e.props.clone(); }
            return;
        }
        let mut old: HashMap<String, Folded> = std::mem::take(&mut self.docs).into_iter().map(|d| (d.id.clone(), d)).collect();
        self.docs = entries
            .iter()
            .map(|e| match old.remove(&e.id) {
                Some(d) if d.holds(e) => Folded { body: e.body.clone(), props_src: e.props.clone(), ..d },
                _ => Folded::new(e),
            })
            .collect();
        let mut keys: Vec<String> = self.docs.iter().flat_map(|d| d.props.iter().map(|(k, _)| k.clone())).collect();
        keys.sort_unstable();
        keys.dedup();
        self.prop_keys = keys.into();
        self.generation += 1;
    }

    fn rows(&mut self, entries: &[Entry], q: &str, twins: Vec<bool>) -> &mut Hits {
        self.sync(entries);
        PROP_KEYS.with(|k| *k.borrow_mut() = self.prop_keys.clone());
        let o = self.options;
        if !matches!(&self.hits, Some(h) if h.generation == self.generation && h.q == q && h.options == o && h.twins == twins) {
            let filters = prop_filters(q);
            let plain = SearchOptions { here: false, ..o } == SearchOptions::default();
            let ts = terms(q);
            let tags: Vec<String> = q.split_whitespace().filter_map(tag_term).map(str::to_lowercase).collect();
            let hit = |text: &str, lower: &str, t: &str| if plain { lower.contains(t) } else { find_opt(text, lower, t, o, 0).is_some() };
            let (mut rows, mut body) = (vec![], vec![]);
            let mut in_title = vec![false; ts.len()];
            for (i, d) in self.docs.iter().enumerate() {
                if entries[i].note.is_some() || twins[i] { continue; }
                if !tags.iter().all(|t| has_tag(&d.tags, t)) { continue; }
                if !filters.is_empty() && !props_match(&d.props, &filters) { continue; }
                if ts.is_empty() { rows.push(i); continue; }
                for (k, t) in ts.iter().enumerate() { in_title[k] = hit(&d.title, d.title_l(), t) || !o.case && t.len() > 1 && d.spelling.as_ref().is_some_and(|s| s.finds(t))
                    || d.aliases.iter().any(|a| hit(a, &a.to_lowercase(), t)) }
                if in_title.iter().all(|&b| b) {
                    rows.push(i)
                } else if !o.title_only && ts.iter().zip(&in_title).all(|(t, &b)| b || hit(&d.body, d.body_l(), t)) {
                    body.push(i)
                }
            }
            rows.extend(body);
            let mut items = Vec::with_capacity(rows.len());
            for &i in &rows {
                items.push((i, None));
                if !o.title_only { let d = &self.docs[i]; items.extend(more_hits(&d.body, d.body_l(), q, o).into_iter().map(|at| (i, Some(at)))) }
            }
            self.hits = Some(Hits { generation: self.generation, q: q.into(), options: o, rows, items, twins, heights: None });
        }
        self.hits.as_mut().unwrap()
    }

    fn has_unfiltered_hit(&mut self, entries: &[Entry], q: &str, base_twins: &[bool]) -> bool {
        if !self.options.has_active_filter() || q.is_empty() { return false }
        self.sync(entries);
        PROP_KEYS.with(|k| *k.borrow_mut() = self.prop_keys.clone());
        let q = q.to_lowercase();
        let filters = prop_filters(&q);
        let ts = terms(&q);
        let tags: Vec<String> = q.split_whitespace().filter_map(tag_term).map(str::to_lowercase).collect();
        self.docs.iter().enumerate().any(|(i, d)| {
            if entries[i].note.is_some() || base_twins.get(i).copied().unwrap_or(false) { return false }
            if !tags.iter().all(|t| has_tag(&d.tags, t)) { return false }
            if !filters.is_empty() && !props_match(&d.props, &filters) { return false }
            if ts.is_empty() { return true }
            ts.iter().all(|t| {
                d.title_l().contains(t)
                    || (t.len() > 1 && d.spelling.as_ref().is_some_and(|s| s.finds(t)))
                    || d.aliases.iter().any(|a| a.to_lowercase().contains(t))
                    || d.body_l().contains(t)
            })
        })
    }
}

fn min_width(ascii: &mut Option<(&'static str, u32, [f32; 128])>, s: &str, style: &TextStyle, window: &Window) -> f32 {
    let family = theme::ui_family();
    let sz = theme::ui_font_small();
    let bits = sz.to_bits();
    if ascii.as_ref().is_none_or(|(f, b, _)| *f != family || *b != bits) {
        let ts = window.text_system();
        let font = ts.resolve_font(&style.font());
        *ascii = Some((family, bits, std::array::from_fn(|c| match c as u8 {
            b' '..=b'~' => ts.advance(font, px(sz), c as u8 as char).map(|s| f32::from(s.width)).unwrap_or(0.),
            _ => 0.,
        })));
    }
    let adv = &ascii.as_ref().unwrap().2;
    s.chars()
        .map(|c| match c as u32 {
            c @ 0..128 => adv[c as usize] * 0.9,
            0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7a3 => sz * 0.8,
            _ => 0.,
        })
        .sum()
}

fn body_hit(e: &Entry, q: &str, o: SearchOptions) -> bool {
    !q.is_empty() && !o.title_only && !has_all(&e.title, &if o.case { String::new() } else { e.title.to_lowercase() }, q, o)
}

pub(crate) fn file_glyph(m: &crate::store::Meta) -> &'static str {
    match m.kind {
        crate::store::DocKind::Board => "board",
        crate::store::DocKind::Table => "doc-table",
        _ if m.markdown => "doc-md",
        _ => "doc",
    }
}

pub(crate) fn entry_icon(e: &Entry) -> Div {
    match &e.icon {
        _ if e.meta.named_by_file() => doc_icon_named(file_glyph(&e.meta)),
        None if (e.meta.folder.is_some() && e.note.is_none()) || crate::shared_store::top_of_row(&e.id).is_some() => doc_icon_named("folder"),
        Some(em) => div().flex_none().size(px(24.)).mr(px(10.)).flex().items_center().justify_center().text_size(px(20.)).child(em.clone()),
        None => doc_icon(),
    }
}

pub(crate) fn doc_icon() -> Div { doc_icon_named("doc") }

pub(crate) fn doc_icon_named(name: &str) -> Div {
    div()
        .flex_none()
        .size(px(24.))
        .mr(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .child(icon(name, 18., Theme::icon()))
}

fn option_toggle(id: &'static str, glyph: &'static str, underline: bool, on: bool, tip: &'static str) -> Button {
    let b = if on { Button::primary(id) } else { Button::ghost(id) };
    b.sized(ButtonSize::Xs).selected(on).w(px(24.)).font_weight(FontWeight::SEMIBOLD)
        .when(underline, |d| d.underline()).label(glyph).tip_label(tip.into(), TipSide::Below)
}

fn extra_segment(glyph: Option<&'static str>, text: String) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .children(glyph.map(|g| icon(g, 12., Theme::icon_muted()).mr(px(4.))))
        .child(ui_text(text))
}

fn row_tags(tags: &[String]) -> (Vec<&str>, usize) {
    let mut all: Vec<&String> = vec![];
    for t in tags { if !all.iter().any(|s| s.to_lowercase() == t.to_lowercase()) { all.push(t) } }
    let rest = all.len().saturating_sub(ROW_TAGS);
    (all.into_iter().take(ROW_TAGS).map(String::as_str).collect(), rest)
}

pub(crate) fn extra_line(e: &Entry, path: String) -> Div {
    let g = crate::design::geo();
    let h = search_extra_h();
    let when = if e.meta.modified > 0 { Some(e.meta.modified) } else if e.meta.opened > 0 { Some(e.meta.opened) } else { None };
    let extra = (!path.is_empty()).then(|| extra_segment(Some("folder"), path).flex_shrink_1().min_w_0().overflow_hidden());
    div()
        .mt(px(2.))
        .h(px(h))
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(g.text_xs))
        .line_height(px(h))
        .text_color(Theme::text_caption())
        .children((!e.tags.is_empty()).then(|| {
            let (shown, rest) = row_tags(&e.tags);
            div().flex_none().flex().items_center().gap(px(4.)).mr(px(6.))
                .children(shown.into_iter().map(|t| crate::design::Badge::chip(format!("#{t}"), crate::editor::props::slot(t)).max_w(px(120.))))
                .children((rest > 0).then(|| div().flex_none().child(format!("+{rest}"))))
        }))
        .children(extra)
        .child(div().flex_1().min_w(px(8.)))
        .children(when.map(|t| div().flex_none().text_color(Theme::text_placeholder()).child(ui_text(format_visit(t)))))
}

pub(crate) fn result_info(e: &Entry, path: String, q: &str, o: SearchOptions, summary: Option<(String, Vec<Range<usize>>)>, width: f32, window: &Window) -> Div {
    let g = crate::design::geo();
    let title = display_title(&e.title);
    let title_hits = find_all(&title, q, o);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .text_size(px(g.text))
                .line_height(px(crate::design::text::primary_line()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Theme::text())
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(ui_text(title).hits(title_hits, crate::design::color::foreground())),
        )
        .children(summary.map(|(text, hits)| div().text_size(px(g.text_xs)).line_height(px(search_summary_lh())).child(summary_text(text, hits, width, window))))
        .child(extra_line(e, path))
}

pub(crate) fn sync_entry_from_doc(entry: &mut Entry, doc: &fdl_core::model::Document) {
    entry.title = doc.title.text.clone();
    entry.body = doc.plain_text().into();
    entry.tags = doc.tags();
    entry.aliases = doc.aliases();
    entry.props = doc.props.as_deref().map(Into::into);
}

impl Workspace {
    pub(crate) fn sync_open_search_entry(&mut self, cx: &App) {
        let mut dirty: Vec<(String, Entity<crate::editor::view::Editor>)> = vec![];
        if self.unsaved && let (Some(id), Some(ed)) = (&self.current, &self.editor) {
            dirty.push((id.clone(), ed.clone()));
        }
        for s in self.tabs.panes.iter().flat_map(|p| p.tabs.iter()).filter_map(|t| t.state.as_ref()) {
            if s.unsaved && let (Some(id), Some(ed)) = (&s.current, &s.editor)
                && !dirty.iter().any(|(seen, _)| seen == id)
            {
                dirty.push((id.clone(), ed.clone()));
            }
        }
        if dirty.is_empty() { return }
        let entries = self.entries.edit();
        for (id, ed) in dirty {
            let doc = &ed.read(cx).core.doc;
            if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
                sync_entry_from_doc(entry, doc);
            }
        }
    }

    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) { return }
        self.sync_open_search_entry(cx);
        self.search_cache.borrow_mut().options.reset_for_open();
        self.search_open = true;
        self.search_sel = Some(0);
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        let search = self.search.clone();
        search.update(cx, |s, cx| {
            let sz = theme::ui_font() + 2.;
            s.size = sz;
            s.line_height = (sz * 1.46).round();
            s.set_text("", cx)
        });
        window.focus(&search.focus_handle(cx), cx);
        self.search_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.search_open {
            return;
        }
        self.search_open = false;
        if let Some(ed) = &self.editor {
            { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(crate) fn default_search_sel(&self, cx: &App) -> Option<usize> {
        (!self.search_results(cx).is_empty()).then_some(0)
    }

    pub(crate) fn pick_search(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (q, o) = (self.search_query(cx), self.search_options());
        let Some(&(i, at)) = self.search_items(&q).get(row) else { return };
        let e = &self.entries[i];
        let id = e.id.clone();
        let top = e.top.clone();
        let at = at.or_else(|| body_hit(e, &q, o).then_some(0));
        let anchor = at.and_then(|at| hit_anchor(&e.body, at, &q, o));
        self.close_search(window, cx);
        if !top.is_empty() && self.resolved_active_space().is_some_and(|s| s.1 != top) {
            self.activate_space_only(&top, cx);
        }
        self.record_space_last_doc(&id);
        self.open(&id, window, cx);
        if let Some(ed) = &self.editor {
            if let Some((term, line, nth)) = anchor && self.current.as_deref() == Some(id.as_str()) {
                ed.update(cx, |e, cx| e.reveal_body_hit(&term, Some((&line, nth)), window, cx));
            }
            { let f = ed.read(cx).focus.clone(); window.focus(&f, cx); }
        }
    }

    pub(crate) fn move_search_sel(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.search_items(&self.search_query(cx)).len();
        if n == 0 { self.search_sel = None; return; }
        let next = match self.search_sel {
            Some(i) => (i as isize + delta).rem_euclid(n as isize) as usize,
            None if delta > 0 => 0,
            None => n - 1,
        };
        self.search_sel = Some(next);
        let title = usize::from(self.search_query(cx).is_empty());
        self.search_scroll.scroll_to_item(next + title);
        cx.notify();
    }

    pub fn search_results(&self, cx: &App) -> Vec<&Entry> {
        self.search_rows(&self.search_query(cx)).into_iter().map(|i| &self.entries[i]).collect()
    }

    fn search_query(&self, cx: &App) -> String {
        if self.search_cache.borrow().options.case { self.search.read(cx).text.trim().to_string() } else { self.query(cx) }
    }

    fn search_options(&self) -> SearchOptions {
        self.search_cache.borrow().options
    }

    fn toggle_search_option(&mut self, flip: fn(&mut SearchOptions), window: &mut Window, cx: &mut Context<Self>) {
        flip(&mut self.search_cache.borrow_mut().options);
        self.search_sel = self.default_search_sel(cx);
        self.search_scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.search.focus_handle(cx), cx);
        cx.notify();
    }

    fn search_mask(&self) -> Vec<bool> {
        let top = self.store.active_top().unwrap_or_default();
        let mut mask = self.store.twins(&self.entries, &top);
        if self.search_options().here && self.search_scopes().is_some() {
            for (m, e) in mask.iter_mut().zip(&self.entries) { *m |= e.top != top; }
        }
        mask
    }

    fn search_scopes(&self) -> Option<String> {
        let tops = self.store.shown_tops();
        if tops.len() < 2 { return None }
        let top = self.store.active_top()?;
        tops.into_iter().find(|t| t.0 == top).map(|t| t.1)
    }

    fn search_rows(&self, q: &str) -> Vec<usize> {
        let twins = self.search_mask();
        if q.is_empty() {
            let mut recent: Vec<usize> = (0..self.entries.len()).filter(|&i| self.entries[i].note.is_none() && !self.entries[i].meta.attachment() && !twins[i]).collect();
            recent.sort_by_key(|&i| std::cmp::Reverse(self.entries[i].meta.opened.max(self.entries[i].meta.modified)));
            recent.truncate(RECENT);
            return recent;
        }
        self.search_cache.borrow_mut().rows(&self.entries, q, twins).rows.clone()
    }

    fn search_items(&self, q: &str) -> Vec<(usize, Option<usize>)> {
        if q.is_empty() { return self.search_rows(q).into_iter().map(|i| (i, None)).collect() }
        let twins = self.search_mask();
        self.search_cache.borrow_mut().rows(&self.entries, q, twins).items.clone()
    }

    fn search_heights(&self, q: &str, window: &Window) -> Vec<f32> {
        let twins = self.search_mask();
        let bits = theme::ui_font().to_bits();
        let mut cache = self.search_cache.borrow_mut();
        let cache = &mut *cache;
        if let Some((font, b, h)) = &cache.rows(&self.entries, q, twins).heights && *font == theme::ui_family() && *b == bits {
            return h.clone();
        }
        let SearchCache { docs, hits, ascii, options, .. } = cache;
        let o = *options;
        let hits = hits.as_mut().unwrap();
        let style = summary_style(window);
        let (row_h, more_h, sum_lh) = (search_row_h(), search_more_h(), search_summary_lh());
        let mut heights = Vec::with_capacity(hits.items.len());
        for &(i, at) in &hits.items {
            let d = &docs[i];
            if at.is_some() { heights.push(more_h); continue }
            heights.push(match snippet_text(&d.body, d.body_l(), q, o) {
                None => row_h,
                Some(text) if min_width(ascii, &text, &style, window) > INFO_W + 12. => row_h + sum_lh * 2.,
                Some(text) if summary_lines(&text, &style, &[], INFO_W, window) > 2 => row_h + sum_lh * 2.,
                Some(text) => {
                    let hits = find_all(&text, q, o);
                    row_h + sum_lh * summary_lines(&text, &style, &hits, INFO_W, window) as f32
                }
            });
        }
        hits.heights = Some((theme::ui_family(), bits, heights.clone()));
        heights
    }

    fn search_row(&self, i: usize, ix: usize, q: &str, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let e = &self.entries[i];
        let o = self.search_options();
        let summary = match self.search_cache.borrow().docs.get(i) {
            Some(d) if d.holds(e) && !o.title_only => snippet_folded(&d.body, d.body_l(), q, o),
            _ => snippet(&e.body, q, o),
        };
        let row = ix;
        div()
            .id(("search-hit", ix))
            .flex_none()
            .pt(px(8.))
            .pr(px(8.))
            .pb(px(8.))
            .pl(px(12.))
            .flex()
            .items_center()
            .rounded(px(ROW_RADIUS))
            .cursor_default()
            .when(self.search_sel == Some(row), |d| d.bg(Theme::fill_hover()))
            .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                if *hovered && w.search_sel != Some(row) {
                    w.search_sel = Some(row);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |w, _, window, cx| w.pick_search(row, window, cx)))
            .child(entry_icon(e))
            .child(result_info(e, crate::entries::path_line(&self.entries.folder_path(&e.id)), q, o, summary, INFO_W, window))
    }

    fn search_more_row(&self, i: usize, at: usize, ix: usize, q: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let (text, hits) = hit_line(&self.entries[i].body, at, q, self.search_options());
        div()
            .id(("search-more", ix))
            .flex_none()
            .h(px(search_more_h()))
            .pr(px(8.))
            .pl(px(46.))
            .flex()
            .items_center()
            .rounded(px(ROW_RADIUS))
            .cursor_default()
            .when(self.search_sel == Some(ix), |d| d.bg(Theme::fill_hover()))
            .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                if *hovered && w.search_sel != Some(ix) {
                    w.search_sel = Some(ix);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |w, _, window, cx| w.pick_search(ix, window, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(theme::ui_font_small()))
                    .line_height(px(search_summary_lh()))
                    .text_color(Theme::text_caption())
                    .child(ui_text(text).hits(hits, crate::design::color::foreground())),
            )
    }

    fn search_tags(&self, cx: &App) -> Option<(Option<String>, Vec<TagChip>)> {
        let raw = self.search.read(cx).text.clone();
        let twins = self.search_mask();
        let pages = || self.entries.iter().zip(&twins).filter(|(e, t)| !**t && e.note.is_none()).map(|(e, _)| e.tags.as_slice());
        let (under, list): (Option<String>, Vec<TagChip>) = if raw.trim().is_empty() {
            (None, tag_level(pages(), None))
        } else if let Some(t) = last_tag(&raw) {
            let list = tag_level(pages(), Some(t));
            if list.is_empty() { return None }
            let shown = list[0].tag.get(..t.len()).unwrap_or(t).to_string();
            (Some(shown), list)
        } else {
            let list = tag_matches(&tag_counts(pages()), tag_prefix(&raw)?).into_iter().map(|(t, n)| TagChip { label: t.clone(), tag: t, n, nested: false }).collect();
            (None, list)
        };
        let list: Vec<TagChip> = list.into_iter().take(TAGS_SHOWN).collect();
        (!list.is_empty()).then_some((under, list))
    }

    fn search_pick_chip(&mut self, t: &str, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.search.read(cx).text.clone();
        if last_tag(&raw).is_some() && tag_prefix(&raw).is_none() { self.search_set(&swap_last_tag(&raw, t), window, cx) } else { self.search_take_tag(t, window, cx) }
    }

    fn search_tag_up(&mut self, t: &str, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.search.read(cx).text.clone();
        self.search_set(&swap_last_tag(&raw, t), window, cx);
    }

    fn search_set(&mut self, next: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_text(next, cx));
        window.focus(&self.search.focus_handle(cx), cx);
        self.search_sel = self.default_search_sel(cx);
        self.search_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(crate) fn search_take_tag(&mut self, t: &str, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.search.read(cx).text.clone();
        let next = if tag_prefix(&raw).is_some() { complete_tag(&raw, t) } else if raw.trim().is_empty() { format!("tag:{t} ") } else { format!("{} tag:{t} ", raw.trim_end()) };
        self.search.update(cx, |s, cx| s.set_text(&next, cx));
        window.focus(&self.search.focus_handle(cx), cx);
        self.search_sel = self.default_search_sel(cx);
        self.search_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub(crate) fn search_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if tag_prefix(&self.search.read(cx).text).is_none() { return }
        if let Some((_, list)) = self.search_tags(cx) && let Some(c) = list.first() { let t = c.tag.clone(); self.search_take_tag(&t, window, cx) }
    }

    fn search_tag_section(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (under, list) = self.search_tags(cx)?;
        let g = crate::design::geo();
        let lh = crate::design::text::secondary_line();
        let mut chips = div().flex_1().min_w_0().flex().items_center().gap(px(6.)).overflow_hidden();
        for (i, c) in list.into_iter().enumerate() {
            let tag = c.tag.clone();
            let shown = if under.is_some() { c.label.clone() } else { format!("#{}", c.tag) };
            chips = chips.child(div().id(("search-tag", i)).flex_none().flex().items_center().gap(px(4.)).cursor_control()
                .on_mouse_down(MouseButton::Left, cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.search_pick_chip(&tag, window, cx) }))
                .child(crate::design::Badge::chip(shown, crate::editor::props::slot(&c.tag)))
                .child(div().text_size(px((g.text_xs - 1.).max(10.))).text_color(Theme::text_caption()).child(c.n.to_string()))
                .when(c.nested, |d| d.child(icon("chevron-right", 10., Theme::text_caption()).ml(px(-2.)))));
        }
        let caption = |id: ElementId, text: String, live: bool, to: String| div().id(id).flex_none().text_size(px(g.text_xs)).line_height(px(lh))
            .text_color(if live { Theme::text_caption() } else { crate::design::color::foreground() })
            .when(live, |d| d.cursor_control().hover(|d| d.text_color(crate::design::color::foreground()))
                .on_mouse_down(MouseButton::Left, cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.search_tag_up(&to, window, cx) })))
            .child(text);
        let mut path = div().flex_none().flex().items_center().gap(px(4.));
        match &under {
            None => path = path.child(div().flex_none().text_size(px(g.text_xs)).line_height(px(lh)).text_color(Theme::text_caption()).child(crate::settings::tr("标签", "Tags"))),
            Some(u) => {
                path = path.child(caption("search-tag-root".into(), crate::settings::tr("标签", "Tags").into(), true, String::new()));
                let parts: Vec<&str> = u.split('/').collect();
                for (k, part) in parts.iter().enumerate() {
                    let to = parts[..=k].join("/");
                    path = path.child(icon("chevron-right", 10., Theme::text_caption()))
                        .child(caption(("search-tag-up", k).into(), part.to_string(), k + 1 < parts.len(), to));
                }
            }
        }
        Some(div().flex_none().h(px(36. + (theme::ui_font() - 13.).max(0.) * 2.)).px(px(12.)).flex().items_center().gap(px(10.)).child(path).child(chips))
    }

    pub(crate) fn render_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.search_open {
            return None;
        }
        let q = self.search_query(cx);
        let o = self.search_options();
        let has_text = !self.search.read(cx).text.is_empty();
        let results = self.search_items(&q);
        let tags = self.search_tag_section(cx).map(|d| d.border_b_1().border_color(Theme::line_divider()));
        let g = crate::design::geo();
        let sec_lh = crate::design::text::secondary_line();
        let grow = (theme::ui_font() - 13.).max(0.) * 2.;
        let vh = f32::from(window.viewport_size().height);
        let dialog_h = 630f32.min(vh - 120.).max(200.);
        let footer_h = if self.search_scopes().is_some() { 44. + grow } else { 36. + grow };

        let input = div()
            .flex_none()
            .h(px(46. + grow))
            .pl(px(12.))
            .pr(px(8.))
            .flex()
            .items_center()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(16.))
                    .ml(px(4.))
                    .mr(px(10.))
                    .child(icon("search", 17.5, Theme::icon_muted()).absolute().top(px(-0.75)).left(px(-0.75))),
            )
            .child(div().flex_1().min_w_0().pl(px(2.)).flex().child(self.search.clone()))
            .when(has_text, |d| {
                d.child(Button::ghost("search-clear").icon("search-clear").sized(ButtonSize::Xs).ml(px(8.)).on_click(cx.listener(
                    |w, _, window, cx| {
                        w.search.update(cx, |s, cx| s.set_text("", cx));
                        window.focus(&w.search.focus_handle(cx), cx);
                        w.search_sel = Some(0);
                        w.search_scroll.set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    },
                )))
            })
            .child(div().flex_none().ml(px(8.)).flex().items_center().gap(px(2.))
                .child(option_toggle("search-case", "Aa", false, o.case, crate::settings::tr("区分大小写", "Match case"))
                    .on_click(cx.listener(|w, _, window, cx| w.toggle_search_option(|o| o.case = !o.case, window, cx))))
                .child(option_toggle("search-word", "ab", true, o.word, crate::settings::tr("全词匹配", "Match whole word"))
                    .on_click(cx.listener(|w, _, window, cx| w.toggle_search_option(|o| o.word = !o.word, window, cx))))
                .child(option_toggle("search-title", "T", false, o.title_only, crate::settings::tr("只搜标题", "Titles only"))
                    .on_click(cx.listener(|w, _, window, cx| w.toggle_search_option(|o| o.title_only = !o.title_only, window, cx)))));

        let mut list = div()
            .id("search-results")
            .flex_1()
            .min_h_0()
            .pt(px(4.))
            .px(px(6.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.search_scroll);
        list = self.folder_page.search_scrollbar.make_room(list, 6.);
        if q.is_empty() && !results.is_empty() {
            list = list.child(
                div()
                    .flex_none()
                    .h(px(36.))
                    .pt(px(2.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .text_size(px(g.text_xs))
                    .line_height(px(sec_lh))
                    .text_color(Theme::text_caption())
                    .child(crate::settings::tr("最近浏览", "Recently viewed")),
            );
        }
        if results.is_empty() && !q.is_empty() {
            let base_twins = self.store.twins(&self.entries, &self.store.active_top().unwrap_or_default());
            let hidden = self.search_cache.borrow_mut().has_unfiltered_hit(&self.entries, &q, &base_twins);
            let msg = if hidden && o.title_only {
                crate::settings::tr("当前仅搜索标题，正文中存在匹配结果", "Titles only is on — matches exist in document bodies")
            } else if hidden {
                crate::settings::tr("当前筛选条件隐藏了匹配结果", "Active search filters hid matching results")
            } else if o.title_only {
                crate::settings::tr("未在标题中找到匹配的结果（当前仅搜索标题）", "No matching titles found (Titles only is on)")
            } else {
                crate::settings::text("没有找到匹配的结果，尝试其他关键词进行搜索")
            };
            list = list.child(
                div()
                    .flex_none()
                    .m(px(8.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().text_size(px(g.text_xs)).line_height(px(sec_lh)).text_color(Theme::text_caption()).child(msg))
                    .when(hidden || o.title_only, |d| {
                        let label = if o.title_only {
                            crate::settings::tr("搜索全部内容", "Search body too")
                        } else {
                            crate::settings::tr("清除筛选", "Clear filters")
                        };
                        d.child(Button::outline("search-clear-filters").sized(ButtonSize::Xs).label(label).on_click(cx.listener(|w, _, window, cx| {
                            w.toggle_search_option(|o| *o = SearchOptions::default(), window, cx);
                        })))
                    }),
            );
        }
        if q.is_empty() {
            for (ix, &(i, _)) in results.iter().enumerate() {
                list = list.child(self.search_row(i, ix, &q, window, cx).into_any_element());
            }
        } else {
            let heights = self.search_heights(&q, window);
            let view = dialog_h - 46. - 1. - footer_h;
            let top = -f32::from(self.search_scroll.offset().y);
            let (mut y, mut sel) = (4., None);
            if let Some(s) = self.search_sel.filter(|&s| s < heights.len()) {
                let (y0, y1) = (4. + heights[..s].iter().sum::<f32>(), 4. + heights[..=s].iter().sum::<f32>());
                if y0 < top || y1 > top + view { sel = Some((y0 - view, y1 + view)) }
            }
            for (ix, (&(i, at), &h)) in results.iter().zip(&heights).enumerate() {
                let near = |(a, b): (f32, f32)| y + h > a && y < b;
                list = if near((top - 100., top + view + 100.)) || sel.is_some_and(near) {
                    match at {
                        Some(at) => list.child(self.search_more_row(i, at, ix, &q, cx).into_any_element()),
                        None => list.child(self.search_row(i, ix, &q, window, cx).into_any_element()),
                    }
                } else {
                    list.child(div().flex_none().h(px(h)).into_any_element())
                };
                y += h;
            }
        }

        let footer = div()
            .flex_none()
            .h(px(footer_h))
            .pl(px(14.))
            .pr(px(8.))
            .flex()
            .items_center()
            .rounded_b(px(crate::design::geo().dialog_r))
            .border_t_1()
            .border_color(Theme::line_divider())
            .bg(Theme::bg_overlay())
            .text_size(px(g.text_xs))
            .line_height(px(sec_lh))
            .text_color(Theme::text_caption())
            .whitespace_nowrap()
            .overflow_hidden()
            .child(div().flex_1().min_w_0().overflow_hidden().child(ui_text(crate::settings::tr("支持 ↑↓ 键选择、Enter 键打开", "Use ↑↓ to select, Enter to open"))))
            .children(self.search_scopes().map(|name| {
                let here = o.here;
                Segmented::new().named("search-scope").flex_none()
                    .child(Segment::new(("search-scope", 0usize), crate::settings::tr("全部文件夹", "All folders")).selected(!here)
                        .on_click(cx.listener(|w, _, window, cx| if w.search_options().here { w.toggle_search_option(|o| o.here = false, window, cx) })))
                    .child(Segment::new(("search-scope", 1usize), name).selected(here)
                        .on_click(cx.listener(|w, _, window, cx| if !w.search_options().here { w.toggle_search_option(|o| o.here = true, window, cx) })))
            }));

        let modal = Dialog::new("search-dialog")
            .w(px(540.))
            .h(px(dialog_h))
            .p_0()
            .gap_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(input)
            .child(Separator::new())
            .children(tags)
            .child(div().flex_1().min_h_0().relative().flex().flex_col().child(list).child(self.folder_page.search_scrollbar.render(&self.search_scroll)))
            .child(footer);

        Some(
            deferred(
                scrim()
                    .id("search-mask")
                    .on_mouse_down(MouseButton::Left, cx.listener(|w, _, window, cx| w.close_search(window, cx)))
                    .child(modal),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchCache, SearchOptions, TagChip, body_hit, find_all, hit_anchor, hit_line, last_tag, more_hits, snippet, complete_tag, row_tags, swap_last_tag, tag_counts, tag_level, tag_matches, tag_prefix, terms};
    use crate::store::Entry;

    fn entry(id: &str, title: &str, body: &str) -> Entry {
        Entry { id: id.into(), meta: Default::default(), title: title.into(), icon: None, body: body.into(), props: None, reminders: vec![], links: vec![], note: None, top: String::new(), tags: vec![], aliases: vec![] }
    }

    fn page(id: &str, title: &str, body: &str, props: &str) -> Entry {
        Entry { props: Some(props.into()), ..entry(id, title, body) }
    }

    fn reference(entries: &[Entry], q: &str) -> Vec<usize> {
        let mut hits: Vec<(u8, usize)> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                if e.title.to_lowercase().contains(q) { Some((0, i)) } else if e.body.to_lowercase().contains(q) { Some((1, i)) } else { None }
            })
            .collect();
        hits.sort_by_key(|(rank, _)| *rank);
        hits.into_iter().map(|(_, i)| i).collect()
    }

    #[test]
    fn chinese_titles_are_found_by_pinyin() {
        let entries = vec![entry("a", "读书笔记", ""), entry("b", "Notes", "dsbj"), entry("c", "笔记 2026", "")];
        let mut cache = SearchCache::default();
        let rows = |cache: &mut SearchCache, q: &str| cache.rows(&entries, q, vec![false; 3]).rows.clone();
        assert_eq!(rows(&mut cache, "dsbj"), [0, 1]);
        assert_eq!(rows(&mut cache, "biji"), [0, 2]);
        assert_eq!(rows(&mut cache, "bj 2026"), [2]);
        assert_eq!(rows(&mut cache, "d"), [1]);
    }

    #[test]
    fn hits_rank_titles_first_in_list_order() {
        let entries = vec![
            entry("a", "Notes", "the Apple pie"),
            entry("b", "APPLE harvest", ""),
            entry("c", "Ärger", "ÄPFEL und apple"),
            entry("d", "plain", "nothing"),
            entry("e", "Apple again", "apple"),
            entry("f", "苹果", "Apple 苹果"),
        ];
        let mut cache = SearchCache::default();
        for q in ["apple", "äp", "ä", "苹果", "e", "zzz"] {
            assert_eq!(cache.rows(&entries, q, vec![false; entries.len()]).rows, reference(&entries, q), "{q}");
        }
        assert_eq!(cache.rows(&entries, "apple", vec![false; entries.len()]).rows, [1, 4, 0, 2, 5]);
        let twins = vec![false, false, false, false, true, false];
        assert_eq!(cache.rows(&entries, "apple", twins).rows, [1, 0, 2, 5]);
        assert_eq!(cache.rows(&entries, "apple", vec![false; entries.len()]).rows, [1, 4, 0, 2, 5]);
    }

    #[test]
    fn tags_complete() {
        let counts = tag_counts([vec!["读书".to_string(), "科幻".into()], vec!["读书/笔记".into(), "Read".into()], vec!["读书".into(), "read".into()]].iter().map(|v| v.as_slice()));
        assert_eq!(counts.iter().find(|(t, _)| t == "读书").unwrap().1, 2);
        assert_eq!(counts.last().unwrap().1, 1);
        assert_eq!(counts.iter().find(|(t, _)| t.eq_ignore_ascii_case("read")).unwrap().1, 2);
        assert_eq!(tag_prefix("科幻 #读"), Some("读"));
        assert_eq!(tag_prefix("tag:"), Some(""));
        assert_eq!(tag_prefix("#读 "), None);
        assert_eq!(tag_prefix("读"), None);
        assert_eq!(tag_matches(&counts, "读").iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["读书", "读书/笔记"]);
        assert_eq!(tag_matches(&counts, "笔记")[0].0, "读书/笔记");
        assert_eq!(complete_tag("小说 #读", "读书"), "小说 tag:读书 ");
        assert_eq!(complete_tag("tag:科", "科幻"), "tag:科幻 ");
    }

    #[test]
    fn rows_list_their_tags() {
        let all = |ts: &[&str]| ts.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(row_tags(&all(&[])), (vec![], 0));
        assert_eq!(row_tags(&all(&["life/work", "life"])), (vec!["life/work", "life"], 0));
        assert_eq!(row_tags(&all(&["Life", "life", "LIFE"])), (vec!["Life"], 0));
        assert_eq!(row_tags(&all(&["a", "b", "c", "d", "e"])), (vec!["a", "b", "c"], 2));
    }

    #[test]
    fn nested_tags_show_by_level() {
        let pages = [vec!["读书/科幻".to_string(), "读书/历史/宋".into()], vec!["读书".into(), "工作".into()], vec!["读书/科幻/三体".into()], vec!["工作/周报".into()]];
        let top = tag_level(pages.iter().map(|v| v.as_slice()), None);
        let row = |c: &TagChip| (c.tag.clone(), c.label.clone(), c.n, c.nested);
        assert_eq!(top.iter().map(row).collect::<Vec<_>>(), [("读书".into(), "读书".into(), 3, true), ("工作".into(), "工作".into(), 2, true)]);
        let under = tag_level(pages.iter().map(|v| v.as_slice()), Some("读书"));
        assert_eq!(under.iter().map(row).collect::<Vec<_>>(), [("读书/科幻".into(), "科幻".into(), 2, true), ("读书/历史".into(), "历史".into(), 1, true)]);
        assert_eq!(tag_level(pages.iter().map(|v| v.as_slice()), Some("读书/科幻"))[0].tag, "读书/科幻/三体");
        assert!(tag_level(pages.iter().map(|v| v.as_slice()), Some("读")).is_empty());
        let cased = [vec!["Read/SF".to_string()], vec!["read/sf".into()]];
        assert_eq!(tag_level(cased.iter().map(|v| v.as_slice()), Some("READ")).iter().map(row).collect::<Vec<_>>(), [("Read/SF".into(), "SF".into(), 2, false)]);
        assert_eq!(last_tag("小说 tag:读书 "), Some("读书"));
        assert_eq!(last_tag("tag:读书"), None);
        assert_eq!(last_tag("读书 "), None);
        assert_eq!(swap_last_tag("小说 tag:读书 ", "读书/科幻"), "小说 tag:读书/科幻 ");
        assert_eq!(swap_last_tag("#读书/科幻 ", "读书"), "tag:读书 ");
        assert_eq!(swap_last_tag("小说 tag:读书 ", ""), "小说 ");
        assert_eq!(swap_last_tag("tag:读书 ", ""), "");
    }

    #[test]
    fn tags_filter_and_aliases_find() {
        let mut entries = vec![entry("a", "三体", "科幻小说"), entry("b", "笔记", "读书 心得"), entry("c", "其他", "读书")];
        entries[0].tags = vec!["读书/科幻".into()];
        entries[1].tags = vec!["读书".into()];
        entries[0].aliases = vec!["Three Body".into()];
        let mut cache = SearchCache::default();
        let none = vec![false; 3];
        assert_eq!(cache.rows(&entries, "tag:读书", none.clone()).rows, [0, 1]);
        assert_eq!(cache.rows(&entries, "#读书/科幻", none.clone()).rows, [0]);
        assert_eq!(cache.rows(&entries, "#读书 心得", none.clone()).rows, [1]);
        assert_eq!(cache.rows(&entries, "three", none.clone()).rows, [0]);
        assert_eq!(cache.rows(&entries, "tag:无", none).rows, Vec::<usize>::new());
    }

    #[test]
    fn hits_follow_library_changes() {
        let mut entries = vec![entry("a", "One", "alpha"), entry("b", "Two", "beta")];
        let mut cache = SearchCache::default();
        assert_eq!(cache.rows(&entries, "beta", vec![false; entries.len()]).rows, [1]);
        cache.rows(&entries, "beta", vec![false; entries.len()]).heights = Some(("", 13f32.to_bits(), vec![58.]));
        let generation = cache.generation;
        let fresh: Vec<Entry> = entries.iter().map(|e| entry(&e.id, &e.title, e.body.as_ref())).collect();
        assert!(cache.rows(&fresh, "beta", vec![false; fresh.len()]).heights.is_some());
        assert_eq!(cache.generation, generation);
        entries[0].body = "alpha beta".into();
        assert_eq!(cache.rows(&entries, "beta", vec![false; entries.len()]).rows, [0, 1]);
        assert!(cache.rows(&entries, "beta", vec![false; entries.len()]).heights.is_none());
        entries[1].title = "Beta".into();
        assert_eq!(cache.rows(&entries, "beta", vec![false; entries.len()]).rows, [1, 0]);
        entries.insert(0, entry("c", "Gamma", "BETA"));
        assert_eq!(cache.rows(&entries, "beta", vec![false; entries.len()]).rows, [2, 0, 1]);
        entries.remove(2);
        assert_eq!(cache.rows(&entries, "beta", vec![false; entries.len()]).rows, [0, 1]);
        assert_eq!(cache.rows(&entries, "gamma", vec![false; entries.len()]).rows, [0]);
        entries.reverse();
        assert_eq!(cache.rows(&entries, "gamma", vec![false; entries.len()]).rows, [1]);
        assert_eq!(cache.rows(&[], "gamma", vec![]).rows, Vec::<usize>::new());
    }

    #[test]
    fn body_hits_open_at_the_hit() {
        assert!(!body_hit(&entry("a", "APPLE harvest", "apple"), "apple", SearchOptions::default()));
        assert!(body_hit(&entry("b", "Notes", "the Apple pie"), "apple", SearchOptions::default()));
        assert!(!body_hit(&entry("c", "Notes", "x"), "", SearchOptions::default()));
    }

    #[test]
    fn snippet_context() {
        let d = SearchOptions::default();
        let (s, r) = snippet("first line\nsome long prefix text before the Needle here\nnext", "needle", d).unwrap();
        assert_eq!(&s[r[0].clone()], "Needle");
        assert!(s.starts_with('…'));
        assert!(s.ends_with("\u{a0}\u{a0}\u{a0}next"));
        let (s, r) = snippet("中文内容测试内容", "内容", d).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(&s[r[1].clone()], "内容");
        assert!(snippet("abc", "x", d).is_none());
    }

    const CASE: SearchOptions = SearchOptions { case: true, word: false, title_only: false, here: false };
    const WORD: SearchOptions = SearchOptions { case: false, word: true, title_only: false, here: false };
    const TITLE: SearchOptions = SearchOptions { case: false, word: false, title_only: true, here: false };

    #[test]
    fn match_case_and_whole_word() {
        let all = |hay: &str, q: &str, o| find_all(hay, q, o).into_iter().map(|r| hay[r].to_string()).collect::<Vec<_>>();
        assert_eq!(all("Apple apple APPLE", "apple", SearchOptions::default()), ["Apple", "apple", "APPLE"]);
        assert_eq!(all("Apple apple APPLE", "Apple", CASE), ["Apple"]);
        assert_eq!(all("pineapple apples apple_pie (apple) 吃apple了 Apple.", "apple", WORD), ["apple", "apple", "Apple"]);
        let both = SearchOptions { case: true, word: true, title_only: false, here: false };
        assert_eq!(all("Apple apple Apples", "Apple", both), ["Apple"]);
        assert_eq!(all("a.b a.bc xa.b", "a.b", WORD), ["a.b"]);
        assert_eq!(all("中文内容测试内容", "内容", WORD), ["内容", "内容"]);
        assert_eq!(all("İstanbul istanbul", "istanbul", WORD).len(), 1);
    }

    #[test]
    fn options_filter_and_rank_hits() {
        let entries = vec![
            entry("a", "Rust notes", "trust the borrow checker"),
            entry("b", "Plans", "learn rust this year"),
            entry("c", "rusty tools", "RUST"),
            entry("d", "Other", "Rust"),
        ];
        let mut cache = SearchCache::default();
        assert_eq!(cache.rows(&entries, "rust", vec![false; entries.len()]).rows, [0, 2, 1, 3]);
        cache.options = WORD;
        assert_eq!(cache.rows(&entries, "rust", vec![false; entries.len()]).rows, [0, 1, 2, 3]);
        cache.options = CASE;
        assert_eq!(cache.rows(&entries, "Rust", vec![false; entries.len()]).rows, [0, 3]);
        assert_eq!(cache.rows(&entries, "rust", vec![false; entries.len()]).rows, [2, 0, 1]);
        cache.options = TITLE;
        assert_eq!(cache.rows(&entries, "rust", vec![false; entries.len()]).rows, [0, 2]);
        assert!(snippet("learn rust", "rust", TITLE).is_none());
        cache.options = SearchOptions { case: true, word: true, title_only: true, here: false };
        assert_eq!(cache.rows(&entries, "Rust", vec![false; entries.len()]).rows, [0]);
        cache.options = SearchOptions::default();
        assert_eq!(cache.rows(&entries, "rust", vec![false; entries.len()]).rows, [0, 2, 1, 3]);
    }

    #[test]
    fn every_term_is_found_somewhere() {
        let entries = vec![
            entry("a", "Rust notes", "the borrow checker"),
            entry("b", "Plans", "learn rust, then write notes"),
            entry("c", "rust", "nothing else"),
            entry("d", "笔记", "搜索功能的说明"),
            entry("e", "Notes and Rust", ""),
        ];
        let mut cache = SearchCache::default();
        let rows = |cache: &mut SearchCache, q: &str| cache.rows(&entries, q, vec![false; entries.len()]).rows.clone();
        assert_eq!(rows(&mut cache, "rust notes"), [0, 4, 1]);
        assert_eq!(rows(&mut cache, "notes  rust notes"), [0, 4, 1]);
        assert_eq!(rows(&mut cache, "rust borrow"), [0]);
        assert_eq!(rows(&mut cache, "rust missing"), Vec::<usize>::new());
        assert_eq!(rows(&mut cache, "搜索功能"), [3]);
        assert_eq!(rows(&mut cache, "笔记 说明"), [3]);
        assert!(body_hit(&entries[0], "rust borrow", SearchOptions::default()));
        assert!(!body_hit(&entries[4], "rust notes", SearchOptions::default()));
        cache.options = TITLE;
        assert_eq!(rows(&mut cache, "rust notes"), [0, 4]);
        let (s, r) = snippet("x\nlearn rust, then write notes", "notes rust", SearchOptions::default()).unwrap();
        assert_eq!(r.iter().map(|r| &s[r.clone()]).collect::<Vec<_>>(), ["rust", "notes"]);
    }

    #[test]
    fn further_hits_are_listed_and_found_again() {
        let d = SearchOptions::default();
        let body = "an apple here, apple there\nno fruit\nApple pie\npear\nbig apple\napple\napple again";
        let more = more_hits(body, &body.to_lowercase(), "apple", d);
        assert_eq!(more.iter().map(|&at| &body[at..at + 5]).collect::<Vec<_>>(), ["Apple", "apple", "apple"]);
        let (text, hits) = hit_line(body, more[1], "apple", d);
        assert_eq!((text.as_str(), hits.len(), hits[0].clone()), ("big apple", 1, 4..9));
        let long = format!("{}apple", "字".repeat(30));
        let (text, hits) = hit_line(&long, long.find("apple").unwrap(), "apple", d);
        assert!(text.starts_with('…') && text.chars().count() == 22 && hits.len() == 1);
        assert!(more_hits("apple apple", "apple apple", "apple", d).is_empty());
        assert_eq!(more_hits("rust\nnone\nnotes", "rust\nnone\nnotes", "notes rust", d), [10]);
        let body = "Apple pie\nan apple, apple\nAPPLE PIE\nan apple, apple";
        assert_eq!(hit_anchor(body, 0, "apple", d), Some(("apple".into(), "Apple pie".into(), 0)));
        assert_eq!(hit_anchor(body, 20, "apple", d), Some(("apple".into(), "an apple, apple".into(), 1)));
        assert_eq!(hit_anchor(body, 26, "pie", d), Some(("pie".into(), "APPLE PIE".into(), 0)));
        assert_eq!(hit_anchor(body, 46, "apple", d), Some(("apple".into(), "an apple, apple".into(), 3)));
    }

    #[test]
    fn key_value_words_filter_by_property() {
        let entries = vec![
            page("a", "周会", "the weekly sync", "tags:\n  - work/team\n  - rust\n状态: 在读\n"),
            page("b", "读书", "a book about rust", "tags:\n  - life\n状态: 在读\n"),
            page("c", "Groceries", "milk", "tags: [life]\n"),
            entry("d", "Plain", "nothing here"),
        ];
        let mut cache = SearchCache::default();
        let rows = |cache: &mut SearchCache, q: &str| cache.rows(&entries, q, vec![false; entries.len()]).rows.clone();
        assert_eq!(rows(&mut cache, "tags:work"), [0]);
        assert_eq!(rows(&mut cache, "TAGS:rust"), [0]);
        assert_eq!(rows(&mut cache, "tags:rust weekly"), [0]);
        assert_eq!(rows(&mut cache, "tags:rust milk"), Vec::<usize>::new());
        assert_eq!(rows(&mut cache, "状态:在读"), [0, 1]);
        assert_eq!(rows(&mut cache, "状态:在读 tags:life"), [1]);
        assert_eq!(rows(&mut cache, "tags:life"), [1, 2]);
        assert_eq!(rows(&mut cache, "tags:nothing"), Vec::<usize>::new());
        assert_eq!(rows(&mut cache, "tag:life"), Vec::<usize>::new());
        assert_eq!(terms("at 10:30 TODO:fix"), ["at", "10:30", "TODO:fix"]);
        assert_eq!(rows(&mut cache, "10:30"), Vec::<usize>::new());
        assert_eq!(terms("see https://a.b/x now"), ["see", "https://a.b/x", "now"]);
        assert_eq!(rows(&mut cache, "https://a.b"), Vec::<usize>::new());
    }

    #[test]
    fn title_only_resets_on_open_and_detects_hidden_body_hits() {
        let mut entries = vec![entry("a", "2026日记", "今天要努力成为更好的人")];
        let mut cache = SearchCache::default();
        cache.options.title_only = true;
        let none = vec![false; entries.len()];
        assert!(cache.rows(&entries, "成为更好的人", none.clone()).rows.is_empty());
        assert!(cache.has_unfiltered_hit(&entries, "成为更好的人", &none));
        cache.options.reset_for_open();
        assert!(!cache.options.title_only);
        assert_eq!(cache.rows(&entries, "成为更好的人", none.clone()).rows, [0]);
        entries[0].body = "刚刚输入的未保存正文".into();
        assert_eq!(cache.rows(&entries, "未保存正文", none).rows, [0]);
    }

    #[test]
    fn unsaved_active_editor_edits_are_immediately_searchable() {
        let mut entries = vec![entry("a", "旧标题", "旧正文内容")];
        let mut cache = SearchCache::default();
        let none = vec![false; entries.len()];
        assert!(cache.rows(&entries, "成为更好的人", none.clone()).rows.is_empty());

        let mut core = fdl_core::editor::core::Core::new(crate::docxml::parse("<title>新标题</title><p>旧正文内容</p>").unwrap());
        let b = core.doc.blocks[0].id;
        core.sel = fdl_core::editor::core::Selection::caret(fdl_core::editor::core::Pos::new(b, core.len_of(b)));
        core.insert_text("，成为更好的人");
        core.set_props("tags:\n  - 成长\n".into());

        super::sync_entry_from_doc(&mut entries[0], &core.doc);
        assert_eq!(cache.rows(&entries, "成为更好的人", none.clone()).rows, [0]);
        assert_eq!(cache.rows(&entries, "tag:成长", none.clone()).rows, [0]);
        assert_eq!(cache.rows(&entries, "新标题", none).rows, [0]);
    }
}
