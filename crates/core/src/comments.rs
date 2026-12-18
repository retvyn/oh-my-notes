use std::collections::{HashMap, HashSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::model::{Block, BlockId, BlockKind, Document, RichText};

#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: String,
    pub quote: String,
    pub whole: bool,
    pub solved: Option<Solved>,
    pub replies: Vec<Reply>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solved {
    pub by: String,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: String,
    pub author: String,
    pub at: u64,
    pub edited: Option<u64>,
    pub text: RichText,
    pub reactions: Vec<(String, String)>,
}

impl Thread {
    pub fn new(quote: String, whole: bool, author: &str, text: RichText) -> Thread {
        Thread { id: new_id('c'), quote, whole, solved: None, replies: vec![Reply::new(author, text)] }
    }
    pub fn author(&self) -> &str { self.replies.first().map_or("", |r| r.author.as_str()) }
    pub fn at(&self) -> u64 { self.replies.first().map_or(0, |r| r.at) }
    pub fn touched(&self) -> u64 {
        self.replies.iter().map(|r| r.edited.unwrap_or(r.at)).chain(self.solved.as_ref().map(|s| s.at)).max().unwrap_or(0)
    }
    pub fn reply(&self, id: &str) -> Option<&Reply> { self.replies.iter().find(|r| r.id == id) }
}

impl Reply {
    pub fn new(author: &str, text: RichText) -> Reply {
        Reply { id: new_id('r'), author: author.to_string(), at: crate::time::now_ms(), edited: None, text, reactions: vec![] }
    }

    pub fn toggle_reaction(&mut self, who: &str, emoji: &str) {
        match self.reactions.iter().position(|(e, w)| e == emoji && w == who) {
            Some(i) => { self.reactions.remove(i); }
            None => self.reactions.push((emoji.to_string(), who.to_string())),
        }
    }
}

pub fn reactions_of(r: &Reply) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = vec![];
    for (e, w) in &r.reactions {
        match out.iter_mut().find(|(x, _)| x == e) { Some((_, ws)) => ws.push(w.clone()), None => out.push((e.clone(), vec![w.clone()])) }
    }
    out
}

pub fn valid_reaction(e: &str) -> bool { !e.is_empty() && e.len() <= 16 && !e.contains(|c: char| c.is_ascii() || c.is_whitespace()) }

fn system_author_from(get: impl Fn(&str) -> Option<String>) -> String {
    ["USER", "USERNAME", "LOGNAME"].iter().filter_map(|k| get(k)).find(|v| !v.trim().is_empty()).unwrap_or_else(|| "Me".to_string())
}

pub fn system_author() -> String {
    system_author_from(|k| std::env::var(k).ok())
}

pub fn new_id(prefix: char) -> String {
    let mut n = uuid::Uuid::new_v4().as_u128();
    let mut s = String::with_capacity(13);
    s.push(prefix);
    for _ in 0..12 {
        s.push(char::from_digit((n % 36) as u32, 36).unwrap_or('0'));
        n /= 36;
    }
    s
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn iso(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3600, rem % 3600 / 60, rem % 60, ms % 1000)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub fn parse_iso(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<u64>() { return Some(n) }
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' { return None }
    let num = |r: Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 { return None }
    let rest = &s[19..];
    let (frac, zone) = match rest.strip_prefix('.') {
        Some(r) => { let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len()); (&r[..n], &r[n..]) }
        None => ("", rest),
    };
    let ms = if frac.is_empty() { 0 } else { format!("{frac:0<3}")[..3].parse::<i64>().ok()? };
    let off = match zone {
        "Z" | "" => 0,
        z if z.len() == 6 && (z.starts_with('+') || z.starts_with('-')) => {
            let v = z[1..3].parse::<i64>().ok()? * 3600 + z[4..6].parse::<i64>().ok()? * 60;
            if z.starts_with('-') { -v } else { v }
        }
        _ => return None,
    };
    let t = crate::time::days_from_civil(y, mo as u32, d as u32) * 86_400 + h * 3600 + mi * 60 + sec - off;
    u64::try_from(t * 1000 + ms).ok()
}

pub fn whole_block(kind: &BlockKind) -> bool {
    matches!(kind, BlockKind::Code { .. } | BlockKind::Image { .. } | BlockKind::File(_) | BlockKind::Board(_)
        | BlockKind::DataTable(_) | BlockKind::Table(_) | BlockKind::Divider | BlockKind::Countdown(_))
}

pub fn refit(b: &mut Block, ids: &[String]) {
    if ids.is_empty() { return }
    let n = b.text.len();
    if marks_text(&b.kind) && n > 0 {
        b.comments.clear();
        b.text.update_marks(0..n, |m| ids.iter().for_each(|id| add_id(&mut m.comments, id)));
    } else {
        if b.text.runs.iter().any(|r| !r.marks.comments.is_empty()) { b.text.update_marks(0..n, |m| m.comments.clear()) }
        ids.iter().for_each(|id| add_id(&mut b.comments, id));
    }
}

pub fn ids_on(b: &Block) -> Vec<String> {
    let mut v = b.comments.clone();
    for r in &b.text.runs { r.marks.comments.iter().for_each(|id| add_id(&mut v, id)) }
    v
}

pub fn marks_text(kind: &BlockKind) -> bool { kind.has_text() && !matches!(kind, BlockKind::Code { .. }) }

pub fn add_id(ids: &mut Vec<String>, id: &str) {
    if let Err(i) = ids.binary_search_by(|x| x.as_str().cmp(id)) { ids.insert(i, id.to_string()) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub id: String,
    pub block: BlockId,
    pub range: Option<Range<usize>>,
}

pub fn spans(doc: &Document) -> Vec<Span> {
    let mut out = vec![];
    doc.for_each_block(|b| {
        for id in &b.comments { out.push(Span { id: id.clone(), block: b.id, range: None }) }
        if b.text.runs.iter().all(|r| r.marks.comments.is_empty()) { return }
        let mut open: Vec<(String, Range<usize>)> = vec![];
        for (r, m) in b.text.spans() {
            for (id, range) in std::mem::take(&mut open) {
                if m.comments.contains(&id) { open.push((id, range.start..r.end)) } else { out.push(Span { id, block: b.id, range: Some(range) }) }
            }
            for id in &m.comments {
                if !open.iter().any(|(o, _)| o == id) { open.push((id.clone(), r.clone())) }
            }
        }
        out.extend(open.into_iter().map(|(id, range)| Span { id, block: b.id, range: Some(range) }));
    });
    out
}

pub fn anchored(doc: &Document) -> HashSet<String> {
    let mut out = HashSet::new();
    doc.for_each_block(|b| {
        out.extend(b.comments.iter().cloned());
        for r in &b.text.runs { out.extend(r.marks.comments.iter().cloned()) }
    });
    out
}

pub fn anchor_texts(doc: &Document) -> HashMap<String, String> {
    let by_block: HashMap<BlockId, &Block> = all_blocks(doc).into_iter().map(|b| (b.id, b)).collect();
    let mut out: HashMap<String, String> = HashMap::new();
    for s in spans(doc) {
        let Some(b) = by_block.get(&s.block) else { continue };
        let part = match &s.range {
            Some(r) => b.text.slice(r.clone()).plain_text(),
            None => block_label(b),
        };
        let e = out.entry(s.id).or_default();
        if !e.is_empty() { e.push('\n') }
        e.push_str(&part);
    }
    out
}

fn all_blocks(doc: &Document) -> Vec<&Block> {
    fn walk<'a>(blocks: &'a [Block], out: &mut Vec<&'a Block>) {
        for b in blocks {
            out.push(b);
            walk(&b.children, out);
            if let BlockKind::Table(t) = &b.kind { t.rows.iter().flatten().for_each(|c| walk(&c.blocks, out)) }
        }
    }
    let mut out = vec![];
    walk(&doc.blocks, &mut out);
    out
}

pub fn block_label(b: &Block) -> String {
    let short = |s: &str| s.lines().next().unwrap_or("").chars().take(80).collect::<String>();
    match &b.kind {
        BlockKind::Code { .. } => short(&b.text.text),
        BlockKind::Image { caption, src, .. } => caption.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| file_name(src)),
        BlockKind::File(f) => f.name.clone(),
        BlockKind::Board(_) => "画板".into(),
        BlockKind::DataTable(_) => "数据表".into(),
        BlockKind::Table(_) => "表格".into(),
        BlockKind::Divider => "分割线".into(),
        BlockKind::Countdown(_) => "倒计时".into(),
        _ => short(&b.text.plain_text()),
    }
}

fn file_name(src: &str) -> String { src.rsplit(['/', '\\']).next().unwrap_or(src).to_string() }

pub fn refresh_quotes(doc: &mut Document) {
    if doc.comments.is_empty() { return }
    let texts = anchor_texts(doc);
    for t in &mut doc.comments {
        if let Some(q) = texts.get(&t.id) && !q.is_empty() && *q != t.quote { t.quote = q.clone() }
    }
}

pub fn strip(doc: &mut Document, drop: impl Fn(&str) -> bool) {
    doc.for_each_block_mut(|b| strip_block(b, &drop));
    if doc.title.runs.iter().any(|r| r.marks.comments.iter().any(|id| drop(id))) {
        let n = doc.title.len();
        doc.title.update_marks(0..n, |m| m.comments.retain(|id| !drop(id)));
    }
}

pub fn strip_blocks(blocks: &mut [Block], drop: &dyn Fn(&str) -> bool) {
    for b in blocks {
        strip_block(b, drop);
        strip_blocks(&mut b.children, drop);
        if let BlockKind::Table(t) = &mut b.kind {
            t.rows.iter_mut().flatten().for_each(|c| strip_blocks(&mut c.blocks, drop));
        }
    }
}

fn strip_block(b: &mut Block, drop: &dyn Fn(&str) -> bool) {
    b.comments.retain(|id| !drop(id));
    if b.text.runs.iter().any(|r| r.marks.comments.iter().any(|id| drop(id))) {
        let n = b.text.len();
        b.text.update_marks(0..n, |m| m.comments.retain(|id| !drop(id)));
    }
}

pub fn detached(doc: &Document) -> HashSet<String> {
    if doc.comments.is_empty() { return HashSet::new(); }
    let a = anchored(doc);
    doc.comments.iter().filter(|t| !t.whole && !a.contains(&t.id)).map(|t| t.id.clone()).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub exact: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    #[serde(default)]
    pub block: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_block: bool,
}

const CONTEXT: usize = 32;

struct Flat {
    text: String,
    units: Vec<(BlockId, usize)>,
}

impl Flat {
    fn of(doc: &Document) -> Flat {
        let mut f = Flat { text: String::new(), units: vec![] };
        doc.for_each_block(|b| {
            if !marks_text(&b.kind) { return }
            if !f.units.is_empty() { f.text.push('\n') }
            f.units.push((b.id, f.text.len()));
            f.text.push_str(&b.text.text);
        });
        f
    }
    fn unit_at(&self, at: usize) -> usize { self.units.partition_point(|u| u.1 <= at).saturating_sub(1) }
    fn parts(&self, doc_lens: &HashMap<BlockId, usize>, range: Range<usize>) -> Vec<(BlockId, Range<usize>)> {
        let mut out = vec![];
        for &(id, start) in &self.units {
            let len = doc_lens.get(&id).copied().unwrap_or(0);
            let (s, e) = (range.start.max(start), range.end.min(start + len));
            if s < e { out.push((id, s - start..e - start)) }
        }
        out
    }
}

fn tail_chars(s: &str, n: usize) -> &str {
    let k = s.char_indices().rev().nth(n.saturating_sub(1)).map_or(0, |(i, _)| i);
    if n == 0 { "" } else { &s[k..] }
}
fn head_chars(s: &str, n: usize) -> &str { &s[..s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)] }

fn fingerprint(b: &Block) -> String {
    let kind = match &b.kind {
        BlockKind::Code { .. } => "code",
        BlockKind::Image { .. } => "image",
        BlockKind::File(_) => "file",
        BlockKind::Board(_) => "board",
        BlockKind::DataTable(_) => "datatable",
        BlockKind::Table(_) => "table",
        BlockKind::Divider => "divider",
        BlockKind::Countdown(_) => "countdown",
        _ => "block",
    };
    let body = match &b.kind {
        BlockKind::Image { src, .. } => file_name(src),
        BlockKind::File(f) => f.name.clone(),
        BlockKind::DataTable(t) => file_name(&t.src),
        _ => head_chars(&b.text.text, 200).to_string(),
    };
    format!("{kind}:{body}")
}

pub fn extract(doc: &Document) -> Vec<(String, Quote)> {
    let flat = Flat::of(doc);
    let unit_of: HashMap<BlockId, usize> = flat.units.iter().enumerate().map(|(i, u)| (u.0, i)).collect();
    let mut ranges: Vec<(String, Range<usize>)> = vec![];
    let mut wholes: Vec<(String, Quote)> = vec![];
    let mut index = 0usize;
    doc.for_each_block(|b| {
        for id in &b.comments {
            if !wholes.iter().any(|(w, _)| w == id) {
                wholes.push((id.clone(), Quote { exact: fingerprint(b), block: index, whole_block: true, ..Default::default() }));
            }
        }
        index += 1;
    });
    for s in spans(doc) {
        let (Some(r), Some(&u)) = (s.range, unit_of.get(&s.block)) else { continue };
        let base = flat.units[u].1;
        let r = base + r.start..base + r.end;
        match ranges.iter_mut().find(|(id, _)| *id == s.id) {
            Some((_, have)) => *have = have.start.min(r.start)..have.end.max(r.end),
            None => ranges.push((s.id, r)),
        }
    }
    let mut out = wholes;
    for (id, r) in ranges {
        if out.iter().any(|(w, _)| *w == id) { continue }
        out.push((id, Quote {
            exact: flat.text[r.clone()].to_string(),
            prefix: tail_chars(&flat.text[..r.start], CONTEXT).to_string(),
            suffix: head_chars(&flat.text[r.end..], CONTEXT).to_string(),
            block: flat.unit_at(r.start),
            whole_block: false,
        }));
    }
    out
}

fn common(a: &str, b: &str, back: bool) -> usize {
    if back { a.chars().rev().zip(b.chars().rev()).take_while(|(x, y)| x == y).count() } else { a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count() }
}

pub fn apply(doc: &mut Document, quotes: &[(String, Quote)]) -> HashSet<String> {
    let mut done = HashSet::new();
    if quotes.is_empty() { return done }
    let flat = Flat::of(doc);
    let mut lens: HashMap<BlockId, usize> = HashMap::new();
    let mut blocks: Vec<(BlockId, String)> = vec![];
    doc.for_each_block(|b| {
        lens.insert(b.id, b.text.len());
        blocks.push((b.id, if whole_block(&b.kind) { fingerprint(b) } else { String::new() }));
    });
    let mut marks: Vec<(BlockId, Option<Range<usize>>, String)> = vec![];
    for (id, q) in quotes {
        if q.exact.is_empty() || !valid_id(id) { continue }
        if q.whole_block {
            let best = blocks.iter().enumerate().filter(|(_, (_, fp))| *fp == q.exact).min_by_key(|(i, _)| i.abs_diff(q.block));
            if let Some((_, (b, _))) = best { marks.push((*b, None, id.clone())); done.insert(id.clone()); }
            continue;
        }
        let mut best: Option<(i64, usize)> = None;
        for (at, _) in flat.text.match_indices(q.exact.as_str()) {
            let before = common(&flat.text[..at], &q.prefix, true) as i64;
            let after = common(&flat.text[at + q.exact.len()..], &q.suffix, false) as i64;
            let score = (before + after) * 1000 - flat.unit_at(at).abs_diff(q.block) as i64;
            if best.is_none_or(|(s, _)| score > s) { best = Some((score, at)) }
        }
        let Some((_, at)) = best else { continue };
        for (b, r) in flat.parts(&lens, at..at + q.exact.len()) { marks.push((b, Some(r), id.clone())) }
        done.insert(id.clone());
    }
    doc.for_each_block_mut(|b| {
        for (bid, r, id) in &marks {
            if *bid != b.id { continue }
            match r {
                None => add_id(&mut b.comments, id),
                Some(r) => b.text.update_marks(r.clone(), |m| add_id(&mut m.comments, id)),
            }
        }
    });
    done
}

pub fn merge3(base: &[Thread], ours: &[Thread], theirs: &[Thread]) -> Vec<Thread> {
    let find = |v: &[Thread], id: &str| v.iter().find(|t| t.id == id).cloned();
    let mut ids: Vec<&str> = ours.iter().map(|t| t.id.as_str()).collect();
    for t in theirs { if !ids.contains(&t.id.as_str()) { ids.push(&t.id) } }
    let mut out = vec![];
    for id in ids {
        let (b, o, t) = (find(base, id), find(ours, id), find(theirs, id));
        let kept = match (b, o, t) {
            (b, Some(o), None) => if b.as_ref() == Some(&o) { None } else { Some(o) },
            (b, None, Some(t)) => if b.as_ref() == Some(&t) { None } else { Some(t) },
            (b, Some(o), Some(t)) => Some(merge_thread(b.as_ref(), o, t)),
            (_, None, None) => None,
        };
        out.extend(kept);
    }
    out.sort_by_key(Thread::at);
    out
}

fn merge_set<T: PartialEq + Clone>(base: &[T], ours: &[T], theirs: &[T]) -> Vec<T> {
    let mut out: Vec<T> = ours.iter().filter(|x| !base.contains(x) || theirs.contains(x)).cloned().collect();
    for x in theirs { if !base.contains(x) && !out.contains(x) { out.push(x.clone()) } }
    out
}

fn pick<T: PartialEq + Clone>(b: Option<&T>, o: &T, t: &T) -> T {
    if Some(o) == b { t.clone() } else { o.clone() }
}

fn merge_thread(b: Option<&Thread>, o: Thread, t: Thread) -> Thread {
    let replies = {
        let br: &[Reply] = b.map_or(&[], |b| &b.replies);
        let find = |v: &[Reply], id: &str| v.iter().find(|r| r.id == id).cloned();
        let mut ids: Vec<&str> = o.replies.iter().map(|r| r.id.as_str()).collect();
        for r in &t.replies { if !ids.contains(&r.id.as_str()) { ids.push(&r.id) } }
        let mut out: Vec<Reply> = ids.into_iter().filter_map(|id| match (find(br, id), find(&o.replies, id), find(&t.replies, id)) {
            (b, Some(o), None) => (b.as_ref() != Some(&o)).then_some(o),
            (b, None, Some(t)) => (b.as_ref() != Some(&t)).then_some(t),
            (b, Some(o), Some(t)) => {
                let reactions = merge_set(b.as_ref().map_or(&[][..], |b| &b.reactions), &o.reactions, &t.reactions);
                let mut r = if b.as_ref() == Some(&o) { t } else if b.as_ref() == Some(&t) || o.edited >= t.edited { o } else { t };
                r.reactions = reactions;
                Some(r)
            }
            (_, None, None) => None,
        }).collect();
        out.sort_by_key(|r| r.at);
        out
    };
    Thread {
        quote: pick(b.map(|b| &b.quote), &o.quote, &t.quote),
        whole: o.whole,
        solved: pick(b.map(|b| &b.solved), &o.solved, &t.solved),
        replies,
        id: o.id,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sidecar {
    pub v: u32,
    #[serde(default)]
    pub threads: Vec<SideThread>,
}

pub type Stamped<T> = (T, u64);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SideThread {
    pub id: String,
    #[serde(default)]
    pub whole: bool,
    pub quote: Stamped<String>,
    #[serde(default)]
    pub anchor: Option<Stamped<Option<Quote>>>,
    #[serde(default)]
    pub solved: Option<Stamped<Option<SideSolved>>>,
    #[serde(default)]
    pub deleted: Option<Stamped<bool>>,
    #[serde(default)]
    pub replies: Vec<SideReply>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SideSolved {
    pub by: String,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SideReply {
    pub id: String,
    pub author: String,
    pub at: u64,
    pub text: Stamped<String>,
    #[serde(default)]
    pub edited: Option<u64>,
    #[serde(default)]
    pub deleted: Option<Stamped<bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactions: Option<Stamped<Vec<(String, String)>>>,
}

fn later<T: Clone>(a: &Option<Stamped<T>>, b: &Option<Stamped<T>>) -> Option<Stamped<T>> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if y.1 > x.1 { y.clone() } else { x.clone() }),
        (x, None) => x.clone(),
        (None, y) => y.clone(),
    }
}

impl Sidecar {
    pub fn merged(files: &[Sidecar]) -> Sidecar {
        let mut out = Sidecar { v: 1, threads: vec![] };
        for f in files {
            for t in &f.threads {
                let Some(have) = out.threads.iter_mut().find(|h| h.id == t.id) else { out.threads.push(t.clone()); continue };
                if t.quote.1 > have.quote.1 { have.quote = t.quote.clone() }
                have.anchor = later(&have.anchor, &t.anchor);
                have.solved = later(&have.solved, &t.solved);
                have.deleted = later(&have.deleted, &t.deleted);
                have.whole |= t.whole;
                for r in &t.replies {
                    let Some(hr) = have.replies.iter_mut().find(|h| h.id == r.id) else { have.replies.push(r.clone()); continue };
                    if r.text.1 > hr.text.1 { hr.text = r.text.clone(); hr.edited = r.edited }
                    hr.deleted = later(&hr.deleted, &r.deleted);
                    hr.reactions = later(&hr.reactions, &r.reactions);
                }
                have.replies.sort_by_key(|r| r.at);
            }
        }
        out.threads.sort_by_key(|t| t.replies.first().map_or(0, |r| r.at));
        out
    }

    pub fn threads(&self) -> (Vec<Thread>, Vec<(String, Quote)>) {
        let mut threads = vec![];
        let mut anchors = vec![];
        for t in &self.threads {
            if t.deleted.as_ref().is_some_and(|d| d.0) { continue }
            let replies: Vec<Reply> = t.replies.iter().filter(|r| !r.deleted.as_ref().is_some_and(|d| d.0)).map(|r| Reply {
                id: r.id.clone(), author: r.author.clone(), at: r.at, edited: r.edited,
                text: crate::docxml::parse_inline(&r.text.0),
                reactions: r.reactions.as_ref().map(|x| x.0.clone()).unwrap_or_default(),
            }).collect();
            if replies.is_empty() { continue }
            if let Some((Some(q), _)) = &t.anchor { anchors.push((t.id.clone(), q.clone())) }
            threads.push(Thread {
                id: t.id.clone(), quote: t.quote.0.clone(), whole: t.whole,
                solved: t.solved.as_ref().and_then(|s| s.0.as_ref()).map(|s| Solved { by: s.by.clone(), at: s.at }),
                replies,
            });
        }
        (threads, anchors)
    }

    pub fn after(seen: &Sidecar, doc: &Document, now: u64) -> Sidecar {
        let quotes: HashMap<String, Quote> = extract(doc).into_iter().collect();
        let mut out = Sidecar { v: 1, threads: vec![] };
        let stamp = |old: Option<u64>, same: bool| if same { old.unwrap_or(now) } else { now };
        for t in &doc.comments {
            let old = seen.threads.iter().find(|s| s.id == t.id);
            let anchor = quotes.get(&t.id).cloned();
            let solved = t.solved.as_ref().map(|s| SideSolved { by: s.by.clone(), at: s.at });
            let replies = t.replies.iter().map(|r| {
                let text = crate::docxml::inline_xml(&r.text);
                let o = old.and_then(|o| o.replies.iter().find(|x| x.id == r.id));
                SideReply {
                    id: r.id.clone(), author: r.author.clone(), at: r.at, edited: r.edited,
                    text: (text.clone(), stamp(o.map(|o| o.text.1), o.is_some_and(|o| o.text.0 == text))),
                    deleted: None,
                    reactions: {
                        let was = o.and_then(|o| o.reactions.as_ref());
                        (!r.reactions.is_empty() || was.is_some()).then(|| (r.reactions.clone(), stamp(was.map(|w| w.1), was.is_some_and(|w| w.0 == r.reactions))))
                    },
                }
            });
            let mut replies: Vec<SideReply> = replies.collect();
            if let Some(o) = old {
                for r in &o.replies {
                    if !t.replies.iter().any(|x| x.id == r.id) {
                        let gone = r.deleted.as_ref().is_some_and(|d| d.0);
                        replies.push(SideReply { deleted: Some((true, if gone { r.deleted.as_ref().map_or(now, |d| d.1) } else { now })), ..r.clone() });
                    }
                }
            }
            replies.sort_by_key(|r| r.at);
            out.threads.push(SideThread {
                id: t.id.clone(), whole: t.whole,
                quote: (t.quote.clone(), stamp(old.map(|o| o.quote.1), old.is_some_and(|o| o.quote.0 == t.quote))),
                anchor: Some((anchor.clone(), stamp(old.and_then(|o| o.anchor.as_ref().map(|a| a.1)), old.and_then(|o| o.anchor.as_ref()).is_some_and(|a| a.0 == anchor)))),
                solved: Some((solved.clone(), stamp(old.and_then(|o| o.solved.as_ref().map(|a| a.1)), old.and_then(|o| o.solved.as_ref()).map_or(solved.is_none(), |a| a.0 == solved)))),
                deleted: None,
                replies,
            });
        }
        for s in &seen.threads {
            if doc.comments.iter().any(|t| t.id == s.id) { continue }
            let gone = s.deleted.as_ref().filter(|d| d.0).map_or(now, |d| d.1);
            out.threads.push(SideThread { deleted: Some((true, gone)), ..s.clone() });
        }
        out
    }

    pub fn is_empty(&self) -> bool { self.threads.is_empty() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Marks;

    fn para(s: &str) -> Block { Block::text(s) }

    fn mark(doc: &mut Document, block: usize, r: Range<usize>, id: &str) {
        doc.blocks[block].text.update_marks(r, |m| add_id(&mut m.comments, id));
    }

    #[test]
    fn iso_round_trips() {
        for ms in [0, 1_765_000_000_123, 951_782_400_000, 4_102_444_799_999] {
            assert_eq!(parse_iso(&iso(ms)), Some(ms), "{}", iso(ms));
        }
        assert_eq!(iso(1_765_015_200_000), "2025-12-06T10:00:00.000Z");
        assert_eq!(parse_iso("2025-12-06T18:00:00+08:00"), Some(1_765_015_200_000));
        assert_eq!(parse_iso("nope"), None);
    }

    #[test]
    fn ids_are_distinct_and_valid() {
        let a = new_id('c');
        assert_eq!(a.len(), 13);
        assert!(valid_id(&a) && a != new_id('c'));
        assert!(!valid_id("a b") && !valid_id(""));
    }

    #[test]
    fn spans_follow_marks_across_runs_and_blocks() {
        let mut doc = Document { blocks: vec![para("hello world"), para("second line")], ..Default::default() };
        mark(&mut doc, 0, 6..11, "c1");
        doc.blocks[0].text.update_marks(8..11, |m| m.bold = true);
        mark(&mut doc, 1, 0..6, "c1");
        mark(&mut doc, 1, 3..6, "c2");
        let s = spans(&doc);
        assert_eq!(s.iter().filter(|s| s.id == "c1").map(|s| s.range.clone().unwrap()).collect::<Vec<_>>(), [6..11, 0..6]);
        assert_eq!(anchor_texts(&doc)["c1"], "world\nsecond");
        assert_eq!(anchor_texts(&doc)["c2"], "ond");
    }

    #[test]
    fn quotes_find_their_words_again() {
        let mut doc = Document { blocks: vec![para("the cat sat on the mat"), para("the cat ran")], ..Default::default() };
        mark(&mut doc, 1, 4..7, "c1");
        mark(&mut doc, 0, 0..3, "c2");
        let q = extract(&doc);
        let mut plain = doc.clone();
        strip(&mut plain, |_| true);
        assert!(anchored(&plain).is_empty());
        plain.blocks.insert(0, para("a new first line with the cat"));
        let got = apply(&mut plain, &q);
        assert_eq!(got.len(), 2);
        let t = anchor_texts(&plain);
        assert_eq!((t["c1"].as_str(), t["c2"].as_str()), ("cat", "the"));
        let s = spans(&plain);
        let c1 = s.iter().find(|s| s.id == "c1").unwrap();
        assert_eq!((c1.block, c1.range.clone()), (plain.blocks[2].id, Some(4..7)), "the cat that ran, not the first one");
        let mut gone = Document { blocks: vec![para("nothing here")], ..Default::default() };
        assert!(apply(&mut gone, &q).is_empty());
    }

    #[test]
    fn strip_and_refresh() {
        let mut doc = Document { blocks: vec![para("abc def")], ..Default::default() };
        doc.comments.push(Thread::new("abc".into(), false, "me", RichText::plain("x")));
        let id = doc.comments[0].id.clone();
        mark(&mut doc, 0, 0..3, &id);
        doc.blocks[0].text.replace(1..2, &RichText { text: "ZZ".into(), runs: vec![crate::model::Run { len: 2, marks: Marks { comments: vec![id.clone()], ..Default::default() } }] });
        refresh_quotes(&mut doc);
        assert_eq!(doc.comments[0].quote, "aZZc");
        strip(&mut doc, |i| i == id);
        assert_eq!(doc.blocks[0].text.runs.len(), 1);
        assert_eq!(detached(&doc).len(), 1);
    }

    fn th(id: &str, replies: &[(&str, u64)]) -> Thread {
        Thread { id: id.into(), quote: "q".into(), whole: false, solved: None,
            replies: replies.iter().map(|(r, at)| Reply { id: (*r).into(), author: "a".into(), at: *at, edited: None, text: RichText::plain(*r), reactions: vec![] }).collect() }
    }

    #[test]
    fn reactions_merge_as_sets() {
        let mut b = th("c1", &[("r1", 1)]);
        b.replies[0].reactions = vec![("👍".into(), "a".into())];
        let (mut o, mut t) = (b.clone(), b.clone());
        o.replies[0].toggle_reaction("b", "🎉");
        t.replies[0].toggle_reaction("a", "👍");
        t.replies[0].toggle_reaction("c", "👍");
        let m = merge3(&[b], &[o], &[t]);
        assert_eq!(m[0].replies[0].reactions, vec![("🎉".to_string(), "b".to_string()), ("👍".into(), "c".into())]);
        assert_eq!(reactions_of(&m[0].replies[0]), vec![("🎉".to_string(), vec!["b".to_string()]), ("👍".into(), vec!["c".into()])]);
    }

    #[test]
    fn threads_merge_three_ways() {
        let base = vec![th("c1", &[("r1", 1)]), th("c2", &[("r2", 2)])];
        let mut ours = base.clone();
        ours[0].replies.push(th("x", &[("r3", 3)]).replies.remove(0));
        ours.push(th("c3", &[("r5", 5)]));
        let mut theirs = base.clone();
        theirs[0].replies.push(th("x", &[("r4", 4)]).replies.remove(0));
        theirs[0].solved = Some(Solved { by: "b".into(), at: 9 });
        theirs.remove(1);
        let m = merge3(&base, &ours, &theirs);
        assert_eq!(m.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["c1", "c3"]);
        assert_eq!(m[0].replies.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r1", "r3", "r4"]);
        assert!(m[0].solved.is_some());
        let mut replied = base.clone();
        replied[1].replies.push(th("x", &[("r6", 6)]).replies.remove(0));
        assert_eq!(merge3(&base, &replied, &theirs).len(), 2);
    }

    #[test]
    fn sidecars_merge_by_stamp_and_keep_tombstones() {
        let mut doc = Document { blocks: vec![para("one two three")], ..Default::default() };
        doc.comments.push(Thread::new("two".into(), false, "me", RichText::plain("hi")));
        let id = doc.comments[0].id.clone();
        mark(&mut doc, 0, 4..7, &id);
        let a = Sidecar::after(&Sidecar::default(), &doc, 10);
        let mut other = doc.clone();
        other.comments[0].replies.push(Reply::new("you", RichText::plain("yo")));
        let b = Sidecar::after(&a, &other, 20);
        let mut mine = doc.clone();
        mine.comments[0].solved = Some(Solved { by: "me".into(), at: 30 });
        let a2 = Sidecar::after(&a, &mine, 30);
        let m = Sidecar::merged(&[a2.clone(), b.clone()]);
        let (threads, anchors) = m.threads();
        assert_eq!(threads[0].replies.len(), 2);
        assert!(threads[0].solved.is_some());
        assert_eq!(anchors[0].1.exact, "two");
        let mut none = doc.clone();
        none.comments.clear();
        let gone = Sidecar::after(&m, &none, 40);
        assert!(Sidecar::merged(&[gone, b]).threads().0.is_empty());
    }

    #[test]
    fn sidecar_keeps_reactions() {
        let mut doc = Document { blocks: vec![para("one two")], ..Default::default() };
        doc.comments.push(Thread::new("two".into(), false, "me", RichText::plain("hi")));
        let id = doc.comments[0].id.clone();
        mark(&mut doc, 0, 4..7, &id);
        let plain = Sidecar::after(&Sidecar::default(), &doc, 10);
        assert!(!serde_json::to_string(&plain).unwrap().contains("reactions"));
        doc.comments[0].replies[0].toggle_reaction("Claude", "👍");
        let a = Sidecar::after(&plain, &doc, 20);
        let json = serde_json::to_string(&a).unwrap();
        let back: Sidecar = serde_json::from_str(&json).unwrap();
        assert_eq!(back.threads().0[0].replies[0].reactions, vec![("👍".to_string(), "Claude".to_string())]);
        let mut other = doc.clone();
        other.comments[0].replies[0].toggle_reaction("Claude", "👍");
        let b = Sidecar::after(&a, &other, 30);
        assert!(Sidecar::merged(&[a.clone(), b]).threads().0[0].replies[0].reactions.is_empty());
        let old = json.replace(r#","reactions":[[["👍","Claude"]],20]"#, "");
        assert!(!old.contains("reactions"));
        assert_eq!(serde_json::from_str::<Sidecar>(&old).unwrap().threads().0[0].replies.len(), 1);
    }

    #[test]
    fn system_author_uses_env_and_neutral_fallback() {
        assert_eq!(system_author_from(|_| None), "Me");
        assert_eq!(system_author_from(|_| Some("   ".into())), "Me");
        assert_eq!(system_author_from(|k| (k == "USER").then(|| "alice".into())), "alice");
        assert_eq!(system_author_from(|k| (k == "USERNAME").then(|| "bob".into())), "bob");
    }
}
