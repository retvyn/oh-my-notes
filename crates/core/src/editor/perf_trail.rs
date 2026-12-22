use crate::editor::core::{Path, Seg, TITLE, block_at, block_at_mut};
use crate::markdown_split::{OutlineRow, clamp_outline_width};
use crate::model::{Block, BlockId, BlockKind, Document, RichText};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

const MAX_TRAIL_IDS: usize = 64;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct EditTrail(Option<(u64, u64, Vec<BlockId>)>);

impl Clone for EditTrail {
    fn clone(&self) -> Self { EditTrail(None) }
}

impl EditTrail {
    pub fn clear(&mut self) { self.0 = None; }

    pub fn note_text(&mut self, from: u64, to: u64, id: BlockId) {
        self.0 = match self.0.take() {
            Some((start, end, mut ids)) if end == from && (ids.contains(&id) || ids.len() < MAX_TRAIL_IDS) => {
                if !ids.contains(&id) { ids.push(id); }
                Some((start, to, ids))
            }
            _ => Some((from, to, vec![id])),
        };
    }

    pub fn text_edits_since(&self, since: u64, current_gen: u64) -> Option<&[BlockId]> {
        if since == current_gen { return Some(&[]); }
        match &self.0 {
            Some((from, to, ids)) if *to == current_gen && *from <= since && since < *to => Some(ids),
            _ => None,
        }
    }

    pub fn covered_between(&self, since: u64, at: u64) -> Option<&[BlockId]> {
        if at == since { return Some(&[]); }
        match &self.0 {
            Some((from, to, ids)) if at > since && *to == at && *from <= since => Some(ids),
            _ => None,
        }
    }
}

pub fn each_block(blocks: &[Block], f: &mut dyn FnMut(&Block)) {
    for b in blocks {
        f(b);
        each_block(&b.children, f);
        if let BlockKind::Table(t) = &b.kind {
            t.rows.iter().flatten().for_each(|cell| each_block(&cell.blocks, f));
        }
    }
}

pub fn each_block_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut Block)) {
    for b in blocks {
        f(b);
        each_block_mut(&mut b.children, f);
        if let BlockKind::Table(t) = &mut b.kind {
            t.rows.iter_mut().flatten().for_each(|cell| each_block_mut(&mut cell.blocks, f));
        }
    }
}

pub fn block_bytes(b: &Block) -> usize {
    let mut n = 0;
    each_block(std::slice::from_ref(b), &mut |b| {
        n += std::mem::size_of::<Block>()
            + b.text.text.len()
            + b.text.runs.len() * std::mem::size_of::<crate::model::Run>();
        if let BlockKind::Raw { xml, .. } = &b.kind {
            n += xml.len();
        }
    });
    n
}

pub fn head_of(d: &Document) -> Document {
    Document {
        title: d.title.clone(),
        icon: d.icon.clone(),
        cover: d.cover.clone(),
        props: d.props.clone(),
        comments: d.comments.clone(),
        blocks: vec![],
    }
}

#[derive(Clone, Default)]
pub struct Kept {
    pub head: Document,
    pub blocks: Vec<Arc<Block>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Same {
    pub a: usize,
    pub n: usize,
    pub w: usize,
    pub mid: Vec<Option<usize>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub ids: Vec<BlockId>,
    pub gone: Vec<BlockId>,
    pub shape: bool,
    pub moved: Vec<BlockId>,
    pub headings: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralHint {
    pub from: u64,
    pub to: u64,
    pub touched_tops: Vec<BlockId>,
    pub before: usize,
    pub after: usize,
}

impl StructuralHint {
    pub fn capture(
        blocks: &[Block],
        ids: &[BlockId],
        span: Option<usize>,
        path_of: impl Fn(BlockId) -> Option<Path>,
        from: u64,
    ) -> Self {
        let len = blocks.len();
        let ks: Vec<usize> = ids
            .iter()
            .filter_map(|id| match *id {
                TITLE => Some(0),
                id => match path_of(id)?.first() {
                    Some(Seg::Child(k)) => Some(*k),
                    _ => None,
                },
            })
            .filter(|k| *k < len)
            .collect();
        let (lo, hi) = match (ks.iter().min(), ks.iter().max()) {
            (Some(a), Some(b)) => (a.saturating_sub(span.unwrap_or(0)), (b + span.unwrap_or(0) + 1).min(len)),
            _ => (0, len),
        };
        let touched_tops: Vec<BlockId> = match span {
            None => ks.iter().map(|k| blocks[*k].id).collect(),
            Some(_) => blocks[lo..hi].iter().map(|b| b.id).collect(),
        };
        StructuralHint { from, to: from, touched_tops, before: lo, after: len - hi }
    }

    pub fn finish(&mut self, to: u64) { self.to = to; }

    pub fn refresh_range(&self, current_len: usize) -> Option<Range<usize>> {
        if self.after <= current_len && self.before <= current_len - self.after {
            Some(self.before..current_len - self.after)
        } else {
            None
        }
    }
}

pub fn same_blocks(now: &[Block], was: &[Arc<Block>], only: Option<(&[BlockId], usize, usize)>) -> Same {
    let same = |i: usize, j: usize| {
        now[i].id == was[j].id && (only.is_some_and(|o| !o.0.contains(&was[j].id)) || now[i] == *was[j])
    };
    let (mut a, mut n, mut w) = (0, now.len(), was.len());
    if let Some((_, before, after)) = only
        && before + after <= w
        && before + after <= n
        && (before == 0 || now[before - 1].id == was[before - 1].id)
        && (after == 0 || now[n - after].id == was[w - after].id)
    {
        (a, n, w) = (before, n - after, w - after);
    }
    while a < n && a < w && same(a, a) { a += 1; }
    while n > a && w > a && same(n - 1, w - 1) { n -= 1; w -= 1; }
    let mut mid = vec![None; n - a];
    if n > a && w > a {
        let ids: HashMap<BlockId, usize> = (a..w).map(|j| (was[j].id, j)).collect();
        for (i, o) in (a..n).zip(mid.iter_mut()) {
            if let Some(&j) = ids.get(&now[i].id)
                && (only.is_some_and(|o| !o.0.contains(&now[i].id)) || now[i] == *was[j])
            {
                *o = Some(j);
            }
        }
    }
    Same { a, n, w, mid }
}

impl Kept {
    pub fn of(doc: &Document, like: Option<&Kept>, same: Option<&Same>) -> (Kept, usize) {
        let mut bytes = doc.title.text.len() + doc.blocks.len() * std::mem::size_of::<usize>();
        let mut copy = |b: &Block| {
            bytes += block_bytes(b);
            Arc::new(b.clone())
        };
        let blocks = match like {
            None => doc.blocks.iter().map(copy).collect(),
            Some(k) => {
                let found;
                let Same { a, n, w, mid } = match same {
                    Some(s) => s,
                    None => {
                        found = same_blocks(&doc.blocks, &k.blocks, None);
                        &found
                    }
                };
                let mut out = Vec::with_capacity(doc.blocks.len());
                out.extend_from_slice(&k.blocks[..*a]);
                out.extend(doc.blocks[*a..*n].iter().zip(mid).map(|(b, j)| j.map_or_else(|| copy(b), |j| k.blocks[j].clone())));
                out.extend_from_slice(&k.blocks[*w..]);
                out
            }
        };
        (Kept { head: head_of(doc), blocks }, bytes)
    }

    pub fn to_doc(&self) -> Document {
        Document { blocks: self.blocks.iter().map(|b| (**b).clone()).collect(), ..head_of(&self.head) }
    }

    pub fn trade(&self, mut now: Document) -> (Document, Kept, usize) {
        let Same { a, n, w, mid } = same_blocks(&now.blocks, &self.blocks, None);
        let middle: Vec<Block> = now.blocks.drain(a..n).collect();
        let mut folded = FxHashMap::default();
        for (b, j) in middle.iter().zip(&mid) {
            if j.is_none() {
                each_block(std::slice::from_ref(b), &mut |b| { folded.insert(b.id, b.folded); });
            }
        }
        let mut bytes = now.title.text.len() + (now.blocks.len() + middle.len()) * std::mem::size_of::<usize>();
        let mut staying: Vec<Option<Block>> = vec![None; w - a];
        let mut kept = Vec::with_capacity(now.blocks.len() + middle.len());
        kept.extend_from_slice(&self.blocks[..a]);
        for (b, j) in middle.into_iter().zip(mid) {
            kept.push(match j {
                Some(j) => {
                    staying[j - a] = Some(b);
                    self.blocks[j].clone()
                }
                None => {
                    bytes += block_bytes(&b);
                    Arc::new(b)
                }
            });
        }
        kept.extend_from_slice(&self.blocks[w..]);
        let back = self.blocks[a..w].iter().zip(staying).map(|(k, b)| {
            b.unwrap_or_else(|| {
                let mut b = (**k).clone();
                each_block_mut(std::slice::from_mut(&mut b), &mut |b| if let Some(f) = folded.get(&b.id) { b.folded = *f; });
                b
            })
        });
        now.blocks.splice(a..a, back);
        let h = &self.head;
        let doc = Document {
            title: h.title.clone(),
            icon: now.icon.clone(),
            cover: h.cover.clone(),
            props: h.props.clone(),
            comments: now.comments.clone(),
            blocks: std::mem::take(&mut now.blocks),
        };
        (doc, Kept { head: now, blocks: kept }, bytes)
    }

    pub fn each(&self, f: &mut dyn FnMut(&Block)) {
        for b in &self.blocks { each_block(std::slice::from_ref(&**b), f); }
    }
}

pub fn diff_documents(now: &Document, was: &Kept, hint: Option<&StructuralHint>) -> Option<(Same, Changes)> {
    let h = &was.head;
    if !(h.icon == now.icon && h.cover == now.cover && h.props == now.props && h.comments == now.comments) {
        return None;
    }
    let only = hint.map(|h| (&h.touched_tops[..], h.before, h.after));
    let same = same_blocks(&now.blocks, &was.blocks, only);
    let mut c = Changes { shape: true, ..Default::default() };
    if h.title != now.title { c.ids.push(TITLE); }
    let mut here = FxHashSet::default();
    let mut last = None;
    let mut moved = false;
    for (b, j) in now.blocks[same.a..same.n].iter().zip(&same.mid) {
        match j {
            None => each_block(std::slice::from_ref(b), &mut |b| {
                c.ids.push(b.id);
                here.insert(b.id);
                c.headings |= matches!(b.kind, BlockKind::Heading { .. });
            }),
            Some(j) => {
                moved |= last.is_some_and(|l| l > *j);
                last = Some(*j);
            }
        }
    }
    if moved {
        let mut order = vec![];
        for (b, _) in now.blocks[same.a..same.n].iter().zip(&same.mid).filter(|(_, j)| j.is_some()) {
            each_block(std::slice::from_ref(b), &mut |b| {
                c.moved.push(b.id);
                if matches!(b.kind, BlockKind::Heading { .. }) { order.push(b.id); }
            });
        }
        let kept: HashSet<usize> = same.mid.iter().flatten().copied().collect();
        let mut was_headings = vec![];
        for j in (same.a..same.w).filter(|j| kept.contains(j)) {
            each_block(std::slice::from_ref(&*was.blocks[j]), &mut |b| {
                if matches!(b.kind, BlockKind::Heading { .. }) { was_headings.push(b.id); }
            });
        }
        c.headings |= order != was_headings;
    }
    let kept: HashSet<usize> = same.mid.iter().flatten().copied().collect();
    for j in (same.a..same.w).filter(|j| !kept.contains(j)) {
        each_block(std::slice::from_ref(&*was.blocks[j]), &mut |b| {
            if !here.contains(&b.id) { c.gone.push(b.id); }
            c.headings |= matches!(b.kind, BlockKind::Heading { .. });
        });
    }
    Some((same, c))
}

pub fn changes_since<'a>(
    now: &'a Document,
    generation: u64,
    since: u64,
    trail: &EditTrail,
    latest_kept: Option<(u64, &Kept)>,
    hint: Option<&StructuralHint>,
    block_of: impl Fn(BlockId) -> Option<&'a Block>,
) -> Option<Changes> {
    if let Some(ids) = trail.text_edits_since(since, generation) {
        return Some(Changes { ids: ids.to_vec(), ..Default::default() });
    }
    let (at, kept) = latest_kept?;
    let typed = trail.covered_between(since, at)?;
    let valid_hint = hint.filter(|h| h.from == at && h.to == generation);
    let (_, mut c) = diff_documents(now, kept, valid_hint)?;
    for id in typed {
        if !c.ids.contains(id) { c.ids.push(*id); }
        c.headings |= block_of(*id).is_some_and(|b| matches!(b.kind, BlockKind::Heading { .. }));
    }
    Some(c)
}

#[derive(Clone, Default)]
pub struct Places {
    at: HashMap<BlockId, u32>,
    steps: Vec<(u32, Seg, BlockId)>,
}

#[derive(Clone)]
pub enum InlinePath {
    Stack([Seg; 16], usize),
    Heap(Path),
}

impl InlinePath {
    #[inline]
    pub fn as_slice(&self) -> &[Seg] {
        match self {
            InlinePath::Stack(buf, len) => &buf[..*len],
            InlinePath::Heap(v) => v.as_slice(),
        }
    }

    #[inline]
    pub fn into_vec(self) -> Path {
        match self {
            InlinePath::Stack(buf, len) => buf[..len].to_vec(),
            InlinePath::Heap(v) => v,
        }
    }
}

impl Places {
    fn walk(&mut self, blocks: &[Block], up: u32, seg: &dyn Fn(usize) -> Seg, fresh: bool) {
        for (i, b) in blocks.iter().enumerate() {
            self.steps.push((up, seg(i), b.id));
            let me = self.steps.len() as u32;
            self.walk(&b.children, me, &Seg::Child, fresh);
            if let BlockKind::Table(t) = &b.kind {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        self.walk(&cell.blocks, me, &move |k| Seg::Cell(r, c, k), fresh);
                    }
                }
            }
            if fresh { self.at.insert(b.id, me - 1); } else { self.at.entry(b.id).or_insert(me - 1); }
        }
    }

    pub fn fill(&mut self, blocks: &[Block]) {
        self.at.clear();
        self.steps.clear();
        self.walk(blocks, 0, &Seg::Child, false);
    }

    pub fn refresh(&mut self, blocks: &[Block], range: Range<usize>) {
        if self.at.is_empty() { return; }
        if self.steps.len() > 2 * self.at.len() + 4096 {
            self.at.clear();
            self.steps.clear();
            return;
        }
        let k = range.start;
        self.walk(&blocks[range], 0, &move |i| Seg::Child(k + i), true);
    }

    pub fn find_inline(&self, blocks: &[Block], id: BlockId) -> Option<InlinePath> {
        let mut i = *self.at.get(&id)? as usize;
        let mut stack = [Seg::Child(0); 16];
        let mut len = 0usize;
        let mut heap: Option<Path> = None;
        let top;
        loop {
            let (up, s, b) = self.steps[i];
            if let Some(v) = &mut heap {
                v.push(s);
            } else if len < stack.len() {
                stack[len] = s;
                len += 1;
            } else {
                let mut v = Vec::with_capacity(32);
                v.extend_from_slice(&stack[..len]);
                v.push(s);
                heap = Some(v);
            }
            if up == 0 {
                top = b;
                break;
            }
            i = up as usize - 1;
        }
        let mut path = match heap {
            Some(mut v) => { v.reverse(); InlinePath::Heap(v) }
            None => { stack[..len].reverse(); InlinePath::Stack(stack, len) }
        };
        if block_at(blocks, path.as_slice()).is_some_and(|b| b.id == id) {
            return Some(path);
        }
        let Some(Seg::Child(idx)) = path.as_slice().first().copied() else { return None };
        let j = (1..=64)
            .flat_map(|d| [idx.checked_sub(d), Some(idx + d)])
            .flatten()
            .find(|j| blocks.get(*j).is_some_and(|b| b.id == top))?;
        match &mut path {
            InlinePath::Stack(buf, _) => buf[0] = Seg::Child(j),
            InlinePath::Heap(v) => v[0] = Seg::Child(j),
        }
        block_at(blocks, path.as_slice()).is_some_and(|b| b.id == id).then_some(path)
    }

    pub fn find(&self, blocks: &[Block], id: BlockId) -> Option<Path> {
        self.find_inline(blocks, id).map(InlinePath::into_vec)
    }

    pub fn get(&self, id: BlockId) -> Option<(Path, BlockId)> {
        let mut i = *self.at.get(&id)? as usize;
        let mut p = vec![];
        loop {
            let (up, s, b) = self.steps[i];
            p.push(s);
            if up == 0 {
                p.reverse();
                return Some((p, b));
            }
            i = up as usize - 1;
        }
    }
}

pub struct DocCopy {
    base: CopyBase,
    texts: Vec<(Option<Path>, BlockId, RichText)>,
}

enum CopyBase {
    Own(Document),
    Shared(Arc<Kept>),
}

impl DocCopy {
    pub fn from_owned(doc: Document, texts: Vec<(Option<Path>, BlockId, RichText)>) -> Self {
        DocCopy { base: CopyBase::Own(doc), texts }
    }

    pub fn from_kept(kept: Arc<Kept>, texts: Vec<(Option<Path>, BlockId, RichText)>) -> Self {
        DocCopy { base: CopyBase::Shared(kept), texts }
    }

    pub fn make(self) -> Option<Document> {
        let mut doc = match self.base {
            CopyBase::Own(d) => d,
            CopyBase::Shared(k) => k.to_doc(),
        };
        for (p, id, text) in self.texts {
            match p {
                None => doc.title = text,
                Some(p) => {
                    let b = block_at_mut(&mut doc.blocks, &p).filter(|b| b.id == id)?;
                    b.text = text;
                }
            }
        }
        Some(doc)
    }
}

pub struct SlowCopy {
    generation: u64,
    next: usize,
    doc: Document,
}

pub enum Copying {
    Done(DocCopy),
    More(SlowCopy),
    Changed(Document),
}

impl SlowCopy {
    pub fn start(doc: &Document, generation: u64) -> Self {
        SlowCopy {
            generation,
            next: 0,
            doc: Document {
                title: doc.title.clone(),
                icon: doc.icon.clone(),
                cover: doc.cover.clone(),
                props: doc.props.clone(),
                comments: doc.comments.clone(),
                blocks: Vec::with_capacity(doc.blocks.len()),
            },
        }
    }

    pub fn into_doc(self) -> Document { self.doc }

    pub fn generation(&self) -> u64 { self.generation }

    pub fn copy_some(
        mut self,
        doc: &Document,
        generation: u64,
        trail: &EditTrail,
        path_of: impl Fn(BlockId) -> Option<Path>,
        budget: Duration,
    ) -> Copying {
        if trail.text_edits_since(self.generation, generation).is_none() || doc.blocks.len() < self.next {
            return Copying::Changed(self.doc);
        }
        let start = Instant::now();
        while let Some(b) = doc.blocks.get(self.next) {
            self.doc.blocks.push(b.clone());
            self.next += 1;
            if start.elapsed() >= budget { break; }
        }
        if self.next < doc.blocks.len() { return Copying::More(self); }
        let mut own = Some((self.generation, self.doc));
        match plan_copy(doc, generation, trail, &mut own, None, path_of, false) {
            Some(copy) if own.is_none() => Copying::Done(copy),
            _ => Copying::Changed(own.map(|o| o.1).unwrap_or_default()),
        }
    }
}

pub fn texts_since(
    doc: &Document,
    generation: u64,
    since: u64,
    trail: &EditTrail,
    path_of: impl Fn(BlockId) -> Option<Path>,
) -> Option<Vec<(Option<Path>, BlockId, RichText)>> {
    trail
        .text_edits_since(since, generation)?
        .iter()
        .map(|&id| {
            if id == TITLE { return Some((None, id, doc.title.clone())); }
            let p = path_of(id)?;
            let t = block_at(&doc.blocks, &p)?.text.clone();
            Some((Some(p), id, t))
        })
        .collect()
}

pub fn plan_copy(
    doc: &Document,
    generation: u64,
    trail: &EditTrail,
    own: &mut Option<(u64, Document)>,
    latest_kept: Option<(u64, Arc<Kept>)>,
    path_of: impl Fn(BlockId) -> Option<Path>,
    whole: bool,
) -> Option<DocCopy> {
    if let Some((g, _)) = own
        && let Some(texts) = texts_since(doc, generation, *g, trail, &path_of)
        && let Some((_, d)) = own.take()
    {
        return Some(DocCopy::from_owned(d, texts));
    }
    if let Some((g, kept)) = latest_kept
        && let Some(texts) = texts_since(doc, generation, g, trail, &path_of)
    {
        return Some(DocCopy::from_kept(kept, texts));
    }
    whole.then(|| DocCopy::from_owned(doc.clone(), vec![]))
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowItem {
    Header,
    Block { path: Vec<usize>, gap: f32 },
    Below,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpliceSpan {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

fn visible_with_gaps(list: &[Block], margins: &dyn Fn(&Block) -> (f32, f32)) -> Vec<(usize, f32)> {
    let mut out = vec![];
    let mut hide_below: Option<u8> = None;
    let mut prev: Option<f32> = None;
    for (i, b) in list.iter().enumerate() {
        if let Some(level) = hide_below {
            match b.kind {
                BlockKind::Heading { level: l, .. } if l <= level => hide_below = None,
                _ => continue,
            }
        }
        if let BlockKind::Heading { level, .. } = b.kind && b.folded {
            hide_below = Some(level);
        }
        let (mt, mb) = margins(b);
        let gap = prev.map(|p| p.max(mt)).unwrap_or(0.0);
        prev = Some(mb);
        out.push((i, gap));
    }
    out
}

fn push_rows(
    list: &[Block],
    path: &mut Vec<usize>,
    lead: f32,
    margins: &dyn Fn(&Block) -> (f32, f32),
    flattens: &dyn Fn(&Block) -> bool,
    row_key: &dyn Fn(f32, usize, &Block) -> u64,
    items: &mut Vec<RowItem>,
    keys: &mut Vec<u64>,
) {
    for (n, (ix, gap)) in visible_with_gaps(list, margins).into_iter().enumerate() {
        let gap = gap + if n == 0 { lead } else { 0.0 };
        path.push(ix);
        items.push(RowItem::Block { path: path.clone(), gap });
        keys.push(row_key(gap, path.len(), &list[ix]));
        if flattens(&list[ix]) {
            push_rows(&list[ix].children, path, 8.0, margins, flattens, row_key, items, keys);
        }
        path.pop();
    }
}

pub fn list_rows(
    blocks: &[Block],
    head_key: u64,
    tail_key: u64,
    margins: &dyn Fn(&Block) -> (f32, f32),
    flattens: &dyn Fn(&Block) -> bool,
    row_key: &dyn Fn(f32, usize, &Block) -> u64,
) -> (Vec<RowItem>, Vec<u64>) {
    let mut items = vec![RowItem::Header];
    let mut keys = vec![head_key];
    push_rows(blocks, &mut vec![], 0.0, margins, flattens, row_key, &mut items, &mut keys);
    items.push(RowItem::Below);
    keys.push(tail_key);
    (items, keys)
}

#[allow(clippy::too_many_arguments)]
pub fn splice_rows(
    blocks: &[Block],
    items: &mut Vec<RowItem>,
    base: &mut Vec<u64>,
    tops: &mut Vec<BlockId>,
    c: &Changes,
    head_key: u64,
    tail_key: u64,
    path_of: &dyn Fn(BlockId) -> Option<Path>,
    margins: &dyn Fn(&Block) -> (f32, f32),
    flattens: &dyn Fn(&Block) -> bool,
    row_key: &dyn Fn(f32, usize, &Block) -> u64,
) -> Option<SpliceSpan> {
    let (n, w) = (blocks.len(), tops.len());
    if items.len() != base.len() || items.len() < 2 { return None; }
    let told: FxHashSet<BlockId> = c.ids.iter().chain(&c.moved).copied().filter(|id| *id != TITLE).collect();
    let gone: FxHashSet<BlockId> = c.gone.iter().copied().collect();
    let (mut p, mut was_end, mut end) = (usize::MAX, 0, 0);
    for (i, id) in tops.iter().enumerate() {
        if told.contains(id) || gone.contains(id) {
            p = p.min(i);
            was_end = i + 1;
        }
    }
    for id in &told {
        let Some(Seg::Child(i)) = path_of(*id).and_then(|p| p.first().copied()) else { continue };
        p = p.min(i);
        end = end.max(i + 1);
    }
    if p == usize::MAX { return None; }
    let same = (n - end.max(p)).min(w - was_end.max(p));
    let q = n - same;
    let delta = n as isize - w as isize;
    let mut hide: Option<u8> = None;
    let mut stop = u8::MAX;
    for b in blocks[..p].iter().rev() {
        if let BlockKind::Heading { level, .. } = b.kind && level < stop {
            if b.folded { hide = Some(level); }
            stop = level;
            if stop <= 1 { break; }
        }
    }
    let rows_from = |ix: usize| {
        1 + items[1..items.len() - 1].partition_point(|i| matches!(i, RowItem::Block { path, .. } if path[0] < ix))
    };
    let ia = rows_from(p);
    let mut prev = items[1..ia]
        .iter()
        .rev()
        .find_map(|i| match i {
            RowItem::Block { path, .. } if path.len() == 1 => Some(margins(&blocks[path[0]]).1),
            _ => None,
        });
    let (mut new, mut keys) = (vec![], vec![]);
    let mut ix = p;
    while ix < n {
        let b = &blocks[ix];
        ix += 1;
        if let Some(level) = hide {
            match b.kind {
                BlockKind::Heading { level: l, .. } if l <= level => hide = None,
                _ => continue,
            }
        }
        if let BlockKind::Heading { level, .. } = b.kind && b.folded { hide = Some(level); }
        let (mt, mb) = margins(b);
        let gap = prev.map(|p| p.max(mt)).unwrap_or(0.0);
        prev = Some(mb);
        new.push(RowItem::Block { path: vec![ix - 1], gap });
        keys.push(row_key(gap, 1, b));
        if flattens(b) {
            push_rows(&b.children, &mut vec![ix - 1], 8.0, margins, flattens, row_key, &mut new, &mut keys);
        }
        if ix > q { break; }
    }
    let was = (ix as isize - delta) as usize;
    let ib = rows_from(was);
    let after = items.split_off(ib);
    items.truncate(ia);
    let made = new.len();
    items.extend(new);
    let from = items.len();
    items.extend(after);
    if delta != 0 {
        items[from..].iter_mut().for_each(|i| {
            if let RowItem::Block { path, .. } = i {
                path[0] = (path[0] as isize + delta) as usize;
            }
        });
    }
    base[0] = head_key;
    *base.last_mut().unwrap() = tail_key;
    base.splice(ia..ib, keys);
    tops.splice(p..was, blocks[p..ix].iter().map(|b| b.id));
    Some(SpliceSpan { start: ia, old_end: ib, new_end: ia + made })
}

pub fn settle_outline_items(entries: &mut [(BlockId, usize)], blocks: &[Block], items: &[RowItem], span: SpliceSpan) -> bool {
    let id_of = |i: usize| match items.get(i) {
        Some(RowItem::Block { path, .. }) => path[1..].iter().try_fold(blocks.get(path[0])?, |b, k| b.children.get(*k)).map(|b| b.id),
        _ => None,
    };
    let mut j = span.start;
    entries.iter_mut().all(|(id, item)| {
        if *item >= span.old_end {
            *item = *item + span.new_end - span.old_end;
            return true;
        }
        if *item < span.start { return true; }
        while j < span.new_end && id_of(j) != Some(*id) { j += 1; }
        if j == span.new_end { return false; }
        *item = j;
        true
    })
}

#[derive(Default)]
pub struct OutlineWidthCache {
    family: String,
    widths: FxHashMap<(String, u32), f32>,
}

impl OutlineWidthCache {
    pub fn len(&self) -> usize { self.widths.len() }

    pub fn is_empty(&self) -> bool { self.widths.is_empty() }

    pub fn clear(&mut self) { self.widths.clear(); }

    #[allow(clippy::too_many_arguments)]
    pub fn measure_widest<'a>(
        &mut self,
        family: &str,
        rows: &[OutlineRow<'a>],
        indent: f32,
        padding: f32,
        min_w: f32,
        max_w: f32,
        step: f32,
        mut measure: impl FnMut(&str, f32) -> f32,
    ) -> f32 {
        let mut was = std::mem::take(&mut self.widths);
        if self.family != family {
            was.clear();
            self.family = family.to_string();
        }
        let mut now = FxHashMap::default();
        let mut order: Vec<(f32, &OutlineRow<'a>)> = rows.iter().map(|r| (r.upper_bound(indent), r)).collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut widest = 0.0f32;
        for (most, row) in order {
            if most <= widest || clamp_outline_width(widest + padding, min_w, max_w, step) >= max_w {
                break;
            }
            let w = match row.premeasured {
                Some(w) => w,
                None => {
                    let key = (row.text.to_string(), row.font_size.to_bits());
                    let w = was.get(&key).or_else(|| now.get(&key)).copied().unwrap_or_else(|| measure(row.text, row.font_size));
                    now.insert(key, w);
                    w
                }
            };
            widest = widest.max(indent * row.level.saturating_sub(1) as f32 + w);
        }
        self.widths = now;
        clamp_outline_width(widest + padding, min_w, max_w, step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::core::find_path;
    use std::hash::{Hash, Hasher};

    fn make_doc(blocks: Vec<Block>) -> Document {
        Document { title: RichText::plain("Title"), blocks, ..Default::default() }
    }

    fn margins(b: &Block) -> (f32, f32) {
        match b.kind {
            BlockKind::Heading { level, .. } => (16.0 + (7 - level.min(6)) as f32, 8.0),
            BlockKind::Code { .. } | BlockKind::Callout { .. } => (16.0, 16.0),
            _ => (6.0, 6.0),
        }
    }

    fn flattens(b: &Block) -> bool {
        matches!(b.kind, BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. }) && !b.children.is_empty()
    }

    fn hash_row(gap: f32, depth: usize, b: &Block) -> u64 {
        let mut h = rustc_hash::FxHasher::default();
        gap.to_bits().hash(&mut h);
        depth.hash(&mut h);
        b.id.hash(&mut h);
        b.text.text.hash(&mut h);
        b.folded.hash(&mut h);
        h.finish()
    }

    #[test]
    fn edit_trail_tracks_text_edits_and_resets_on_clone_or_gap() {
        let mut t = EditTrail::default();
        assert_eq!(t.text_edits_since(0, 0), Some(&[][..]));
        t.note_text(0, 1, BlockId(10));
        t.note_text(1, 2, BlockId(20));
        t.note_text(2, 3, BlockId(10));
        assert_eq!(t.text_edits_since(0, 3), Some(&[BlockId(10), BlockId(20)][..]));
        assert_eq!(t.text_edits_since(2, 3), Some(&[BlockId(10), BlockId(20)][..]));
        assert_eq!(t.text_edits_since(0, 4), None);
        assert_eq!(t.covered_between(0, 3), Some(&[BlockId(10), BlockId(20)][..]));
        assert_eq!(t.clone().text_edits_since(0, 3), None);
    }

    #[test]
    fn doc_copy_and_slow_copy_reconstruct_exact_document() {
        let mut doc = make_doc(vec![Block::text("one"), Block::text("two"), Block::text("three")]);
        let (b0, b1) = (doc.blocks[0].id, doc.blocks[1].id);
        let (kept0, _) = Kept::of(&doc, None, None);
        let kept0 = Arc::new(kept0);
        let mut trail = EditTrail::default();
        doc.title = RichText::plain("Updated");
        trail.note_text(0, 1, TITLE);
        doc.blocks[1].text = RichText::plain("two edited");
        trail.note_text(1, 2, b1);

        let mut own = None;
        let copy = plan_copy(&doc, 2, &trail, &mut own, Some((0, kept0.clone())), |id| find_path(&doc.blocks, id), false).unwrap();
        assert_eq!(copy.make().as_ref(), Some(&doc));

        let mut slow = SlowCopy::start(&doc, 2);
        doc.blocks[0].text = RichText::plain("one edited");
        trail.note_text(2, 3, b0);
        loop {
            match slow.copy_some(&doc, 3, &trail, |id| find_path(&doc.blocks, id), Duration::ZERO) {
                Copying::More(s) => slow = s,
                Copying::Done(c) => {
                    assert_eq!(c.make().as_ref(), Some(&doc));
                    break;
                }
                Copying::Changed(_) => panic!("unexpected structural change"),
            }
        }

        let slow2 = SlowCopy::start(&doc, 3);
        assert!(matches!(slow2.copy_some(&doc, 4, &trail, |id| find_path(&doc.blocks, id), Duration::ZERO), Copying::Changed(_)));
    }

    #[test]
    fn places_memo_finds_shifted_and_refreshed_blocks() {
        let mut blocks = vec![Block::text("a"), Block::text("b"), Block::text("c")];
        let mut list = Block::new(BlockKind::Bullet, RichText::plain("item"));
        let child = Block::text("child");
        let child_id = child.id;
        list.children.push(child);
        blocks.push(list);
        let c_id = blocks[2].id;

        let mut places = Places::default();
        places.fill(&blocks);
        assert_eq!(places.find(&blocks, child_id), find_path(&blocks, child_id));

        let inserted = Block::text("inserted");
        let inserted_id = inserted.id;
        blocks.insert(1, inserted);
        places.refresh(&blocks, 1..2);
        assert_eq!(places.find(&blocks, inserted_id), find_path(&blocks, inserted_id));
        assert_eq!(places.find(&blocks, c_id), find_path(&blocks, c_id));
        assert_eq!(places.find(&blocks, child_id), find_path(&blocks, child_id));
    }

    #[test]
    fn kept_shares_unchanged_blocks_and_trade_preserves_folding() {
        let mut h = Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("H1"));
        h.folded = false;
        let p1 = Block::text("p1");
        let p2 = Block::text("p2");
        let d0 = make_doc(vec![h, p1, p2]);
        let (k0, _) = Kept::of(&d0, None, None);

        let mut d1 = d0.clone();
        d1.blocks[1].text = RichText::plain("p1 changed");
        let (k1, _) = Kept::of(&d1, Some(&k0), None);
        assert!(Arc::ptr_eq(&k0.blocks[0], &k1.blocks[0]));
        assert!(!Arc::ptr_eq(&k0.blocks[1], &k1.blocks[1]));
        assert!(Arc::ptr_eq(&k0.blocks[2], &k1.blocks[2]));

        d1.blocks[0].folded = true;
        let (restored, _, _) = k0.trade(d1);
        assert_eq!(restored.blocks[1].text.text, "p1");
        assert!(restored.blocks[0].folded);
    }

    #[test]
    fn hinted_diff_matches_full_diff_for_insert_delete_move_and_headings() {
        let b0 = Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("H1"));
        let b1 = Block::text("one");
        let b2 = Block::text("two");
        let b3 = Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("H2"));
        let b4 = Block::text("three");
        let d0 = make_doc(vec![b0, b1, b2, b3, b4]);
        let (k0, _) = Kept::of(&d0, None, None);

        let mut d1 = d0.clone();
        let mut hint = StructuralHint::capture(&d0.blocks, &[d0.blocks[1].id], Some(1), |id| find_path(&d0.blocks, id), 0);
        d1.blocks.insert(2, Block::text("inserted"));
        hint.finish(1);
        let (_, ch_hinted) = diff_documents(&d1, &k0, Some(&hint)).unwrap();
        let (_, ch_full) = diff_documents(&d1, &k0, None).unwrap();
        assert_eq!(ch_hinted, ch_full);
        assert!(!ch_hinted.headings && ch_hinted.ids.len() == 1 && ch_hinted.gone.is_empty());

        let mut d2 = d0.clone();
        let mut hint2 = StructuralHint::capture(&d0.blocks, &[d0.blocks[0].id, d0.blocks[3].id], None, |id| find_path(&d0.blocks, id), 0);
        d2.blocks.swap(0, 3);
        hint2.finish(1);
        let (_, ch_move_hinted) = diff_documents(&d2, &k0, Some(&hint2)).unwrap();
        let (_, ch_move_full) = diff_documents(&d2, &k0, None).unwrap();
        assert_eq!(ch_move_hinted, ch_move_full);
        assert!(ch_move_hinted.headings && !ch_move_hinted.moved.is_empty());

        let mut d3 = d0.clone();
        let mut trail = EditTrail::default();
        let edited_id = d3.blocks[1].id;
        d3.blocks[1].text = RichText::plain("typed");
        trail.note_text(0, 1, edited_id);
        let (k1, _) = Kept::of(&d3, Some(&k0), None);
        let mut hint3 = StructuralHint::capture(&d3.blocks, &[d3.blocks[4].id], Some(1), |id| find_path(&d3.blocks, id), 1);
        d3.blocks.push(Block::text("tail"));
        hint3.finish(2);
        let combined = changes_since(&d3, 2, 0, &trail, Some((1, &k1)), Some(&hint3), |id| {
            find_path(&d3.blocks, id).and_then(|p| block_at(&d3.blocks, &p))
        }).unwrap();
        assert!(combined.ids.contains(&edited_id) && combined.ids.contains(&d3.blocks.last().unwrap().id));
    }

    #[test]
    fn row_splice_matches_full_rebuild_across_randomized_edits() {
        let mut rng: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |n: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng % n.max(1) as u64) as usize
        };

        let mut h1 = Block::new(BlockKind::Heading { level: 1, seq_auto: false }, RichText::plain("Intro"));
        let mut h2 = Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("Folded"));
        h2.folded = true;
        h1.folded = false;
        let mut list = Block::new(BlockKind::Bullet, RichText::plain("L1"));
        list.children.push(Block::new(BlockKind::Bullet, RichText::plain("L1.1")));
        let mut blocks = vec![
            h1,
            Block::text("p0"),
            h2,
            Block::text("hidden-1"),
            Block::text("hidden-2"),
            Block::new(BlockKind::Heading { level: 2, seq_auto: false }, RichText::plain("After")),
            list,
            Block::text("p1"),
            Block::text("p2"),
            Block::text("p3"),
        ];
        let mut doc = make_doc(blocks.split_off(0));
        let (mut items, mut base) = list_rows(&doc.blocks, 11, 22, &margins, &flattens, &hash_row);
        let mut tops: Vec<BlockId> = doc.blocks.iter().map(|b| b.id).collect();
        let mut spliced_count = 0usize;

        for step in 0..120 {
            let (kept, _) = Kept::of(&doc, None, None);
            let non_headings: Vec<usize> = doc.blocks.iter().enumerate().filter(|(_, b)| !matches!(b.kind, BlockKind::Heading { .. })).map(|(i, _)| i).collect();
            if non_headings.len() < 3 { break; }
            let idx = non_headings[next(non_headings.len())];
            match next(4) {
                0 => {
                    let mut b = Block::text(&format!("ins-{step}"));
                    if next(2) == 0 {
                        b.kind = BlockKind::Bullet;
                        b.children.push(Block::new(BlockKind::Bullet, RichText::plain("nested")));
                    }
                    doc.blocks.insert(idx, b);
                }
                1 => {
                    doc.blocks.remove(idx);
                }
                2 => {
                    let other = non_headings[next(non_headings.len())];
                    if idx != other {
                        let b = doc.blocks.remove(idx);
                        let target = if other > idx { other - 1 } else { other };
                        doc.blocks.insert(target, b);
                    }
                }
                _ => {
                    doc.blocks[idx].text = RichText::plain(format!("mod-{step}"));
                }
            }
            let (_, ch) = diff_documents(&doc, &kept, None).unwrap();
            let (want_items, want_keys) = list_rows(&doc.blocks, 11, 22, &margins, &flattens, &hash_row);
            if !ch.headings {
                let before_outline: Vec<(BlockId, usize)> = items.iter().enumerate().filter_map(|(ix, it)| {
                    let RowItem::Block { path, .. } = it else { return None };
                    if path.len() != 1 { return None }
                    let old_id = tops[path[0]];
                    doc.blocks.iter().find(|b| b.id == old_id && matches!(b.kind, BlockKind::Heading { .. })).map(|b| (b.id, ix))
                }).collect();
                let mut settled = before_outline.clone();
                if let Some(span) = splice_rows(
                    &doc.blocks,
                    &mut items,
                    &mut base,
                    &mut tops,
                    &ch,
                    11,
                    22,
                    &|id| find_path(&doc.blocks, id),
                    &margins,
                    &flattens,
                    &hash_row,
                ) {
                    spliced_count += 1;
                    assert_eq!(items, want_items, "step {step} items mismatch after {ch:?}");
                    assert_eq!(base, want_keys, "step {step} keys mismatch after {ch:?}");
                    assert_eq!(tops, doc.blocks.iter().map(|b| b.id).collect::<Vec<_>>());
                    assert!(settle_outline_items(&mut settled, &doc.blocks, &items, span));
                    let expected_outline: Vec<(BlockId, usize)> = want_items.iter().enumerate().filter_map(|(ix, it)| {
                        let RowItem::Block { path, .. } = it else { return None };
                        if path.len() != 1 { return None }
                        let b = &doc.blocks[path[0]];
                        matches!(b.kind, BlockKind::Heading { .. }).then_some((b.id, ix))
                    }).collect();
                    assert_eq!(settled, expected_outline, "step {step} outline settle mismatch");
                }
            }
            (items, base) = (want_items, want_keys);
            tops = doc.blocks.iter().map(|b| b.id).collect();
        }
        assert!(spliced_count > 60, "expected many spliced edits, got {spliced_count}");
    }

    #[test]
    fn outline_width_cache_reuses_measurements_and_resets_on_family_change() {
        let mut cache = OutlineWidthCache::default();
        let rows = [
            OutlineRow { id: BlockId(1), text: "Short", level: 1, font_size: 13.0, premeasured: None },
            OutlineRow { id: BlockId(2), text: "A much longer heading label", level: 2, font_size: 13.0, premeasured: None },
            OutlineRow { id: BlockId(3), text: "Mid heading", level: 1, font_size: 13.0, premeasured: None },
        ];
        let mut calls = 0usize;
        let w1 = cache.measure_widest("Inter", &rows, 12.0, 33.0, 120.0, 260.0, 16.0, |t, _| {
            calls += 1;
            t.chars().count() as f32 * 7.0
        });
        assert!((1..=2).contains(&calls));
        let calls_after_first = calls;
        let w2 = cache.measure_widest("Inter", &rows, 12.0, 33.0, 120.0, 260.0, 16.0, |t, _| {
            calls += 1;
            t.chars().count() as f32 * 7.0
        });
        assert_eq!(w1, w2);
        assert_eq!(calls, calls_after_first);
        let w3 = cache.measure_widest("SF Pro", &rows, 12.0, 33.0, 120.0, 260.0, 16.0, |t, _| {
            calls += 1;
            t.chars().count() as f32 * 7.0
        });
        assert_eq!(w1, w3);
        assert!(calls > calls_after_first);
    }
}
